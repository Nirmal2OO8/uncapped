use crate::crypto::{decrypt_body, encrypt_body};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use uuid::Uuid;

const NOTE_COLUMNS: &str = "id, title, body, pinned, locked, encrypted_body, encryption_salt, encryption_nonce, folder_id, created_at, modified_at, deleted";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub title: String,
    pub body: String,
    pub pinned: bool,
    pub locked: bool,
    pub folder_id: Option<String>,
    pub tags: Vec<String>,
    pub created_at: String,
    pub modified_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tag {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteTag {
    pub note_id: String,
    pub tag_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteRecord {
    pub id: String,
    pub title: String,
    pub body: String,
    pub pinned: bool,
    pub locked: bool,
    pub encrypted_body: Option<Vec<u8>>,
    pub encryption_salt: Option<Vec<u8>>,
    pub encryption_nonce: Option<Vec<u8>>,
    pub folder_id: Option<String>,
    pub created_at: String,
    pub modified_at: String,
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupData {
    pub notes: Vec<NoteRecord>,
    pub folders: Vec<Folder>,
    pub tags: Vec<Tag>,
    pub note_tags: Vec<NoteTag>,
}

pub struct Database {
    connection: Mutex<Connection>,
}

impl Database {
    pub fn connect(path: &Path) -> Result<Self, String> {
        let connection = Connection::open(path)
            .map_err(|error| format!("could not open notes database: {error}"))?;
        connection
            .execute_batch(
                "PRAGMA foreign_keys = ON;
                 PRAGMA journal_mode = WAL;
                 PRAGMA busy_timeout = 5000;
                 CREATE TABLE IF NOT EXISTS folders (
                     id TEXT PRIMARY KEY,
                     name TEXT NOT NULL,
                     parent_id TEXT REFERENCES folders(id) ON DELETE SET NULL
                 );
                 CREATE TABLE IF NOT EXISTS tags (
                     id TEXT PRIMARY KEY,
                     name TEXT NOT NULL UNIQUE
                 );
                 CREATE TABLE IF NOT EXISTS notes (
                     id TEXT PRIMARY KEY,
                     title TEXT NOT NULL DEFAULT '',
                     body TEXT NOT NULL DEFAULT '',
                     pinned INTEGER NOT NULL DEFAULT 0,
                     locked INTEGER NOT NULL DEFAULT 0,
                     encrypted_body BLOB,
                     encryption_salt BLOB,
                     encryption_nonce BLOB,
                     folder_id TEXT REFERENCES folders(id) ON DELETE SET NULL,
                     created_at TEXT NOT NULL,
                     modified_at TEXT NOT NULL,
                     deleted INTEGER NOT NULL DEFAULT 0
                 );
                 CREATE TABLE IF NOT EXISTS note_tags (
                     note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
                     tag_id TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
                     PRIMARY KEY (note_id, tag_id)
                 );
                 CREATE TABLE IF NOT EXISTS app_settings (
                     key TEXT PRIMARY KEY,
                     value TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS notes_list_index
                     ON notes(deleted, pinned, modified_at);
                 CREATE INDEX IF NOT EXISTS folders_parent_index
                     ON folders(parent_id);
                 CREATE INDEX IF NOT EXISTS note_tags_tag_index
                     ON note_tags(tag_id);",
            )
            .map_err(|error| format!("could not initialize notes database: {error}"))?;

        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>, String> {
        self.connection
            .lock()
            .map_err(|_| "notes database lock is unavailable".to_string())
    }

    pub fn list_notes(&self) -> Result<Vec<Note>, String> {
        let connection = self.connection()?;
        list_notes_with_deleted(&connection, false)
    }

    pub fn list_deleted_notes(&self) -> Result<Vec<Note>, String> {
        let connection = self.connection()?;
        list_notes_with_deleted(&connection, true)
    }

    pub fn create_note(
        &self,
        title: String,
        body: String,
        folder_id: Option<String>,
    ) -> Result<Note, String> {
        let connection = self.connection()?;
        let id = Uuid::new_v4().to_string();
        let now = now();
        connection
            .execute(
                "INSERT INTO notes
                 (id, title, body, pinned, locked, folder_id, created_at, modified_at, deleted)
                 VALUES (?1, ?2, ?3, 0, 0, ?4, ?5, ?5, 0)",
                params![&id, &title, &body, &folder_id, &now],
            )
            .map_err(|error| format!("could not create note: {error}"))?;
        note_by_id(&connection, &id)
    }

    pub fn update_note(
        &self,
        id: String,
        title: String,
        body: String,
        folder_id: Option<String>,
    ) -> Result<Note, String> {
        let connection = self.connection()?;
        let record = get_record(&connection, &id)?;
        if record.deleted {
            return Err("restore the note from trash before editing".to_string());
        }
        if record.locked {
            return Err("unlock the note before editing".to_string());
        }

        let now = now();
        connection
            .execute(
                "UPDATE notes
                 SET title = ?2, body = ?3, folder_id = ?4, modified_at = ?5
                 WHERE id = ?1",
                params![&id, &title, &body, &folder_id, &now],
            )
            .map_err(|error| format!("could not update note: {error}"))?;
        note_by_id(&connection, &id)
    }

    pub fn update_locked_note(
        &self,
        id: String,
        title: String,
        body: String,
        folder_id: Option<String>,
        password: String,
    ) -> Result<Note, String> {
        let connection = self.connection()?;
        let record = get_record(&connection, &id)?;
        if record.deleted || !record.locked {
            return Err("locked note not found".to_string());
        }
        let ciphertext = record
            .encrypted_body
            .as_deref()
            .ok_or_else(|| "locked note has no encrypted body".to_string())?;
        let salt = record
            .encryption_salt
            .as_deref()
            .ok_or_else(|| "locked note has no encryption salt".to_string())?;
        let nonce = record
            .encryption_nonce
            .as_deref()
            .ok_or_else(|| "locked note has no encryption nonce".to_string())?;
        decrypt_body(ciphertext, salt, nonce, &password)?;
        let encrypted = encrypt_body(&body, &password)?;
        let now = now();

        connection
            .execute(
                "UPDATE notes
                 SET title = ?2, folder_id = ?3, body = '', encrypted_body = ?4,
                     encryption_salt = ?5, encryption_nonce = ?6, modified_at = ?7
                 WHERE id = ?1",
                params![
                    &id,
                    &title,
                    &folder_id,
                    &encrypted.ciphertext,
                    &encrypted.salt,
                    &encrypted.nonce,
                    &now
                ],
            )
            .map_err(|error| format!("could not update locked note: {error}"))?;
        note_by_id(&connection, &id)
    }

    pub fn set_pinned(&self, id: String, pinned: bool) -> Result<Note, String> {
        let connection = self.connection()?;
        get_record(&connection, &id)?;
        let now = now();
        connection
            .execute(
                "UPDATE notes SET pinned = ?2, modified_at = ?3 WHERE id = ?1",
                params![&id, &pinned, &now],
            )
            .map_err(|error| format!("could not update pinned state: {error}"))?;
        note_by_id(&connection, &id)
    }

    pub fn set_deleted(&self, id: String, deleted: bool) -> Result<Note, String> {
        let connection = self.connection()?;
        get_record(&connection, &id)?;
        let now = now();
        connection
            .execute(
                "UPDATE notes SET deleted = ?2, modified_at = ?3 WHERE id = ?1",
                params![&id, &deleted, &now],
            )
            .map_err(|error| format!("could not update trash state: {error}"))?;
        note_by_id(&connection, &id)
    }

    pub fn create_folder(&self, name: String, parent_id: Option<String>) -> Result<Folder, String> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err("folder name cannot be empty".to_string());
        }
        let connection = self.connection()?;
        let folder = Folder {
            id: Uuid::new_v4().to_string(),
            name,
            parent_id,
        };
        connection
            .execute(
                "INSERT INTO folders (id, name, parent_id) VALUES (?1, ?2, ?3)",
                params![&folder.id, &folder.name, &folder.parent_id],
            )
            .map_err(|error| format!("could not create folder: {error}"))?;
        Ok(folder)
    }

    pub fn list_folders(&self) -> Result<Vec<Folder>, String> {
        let connection = self.connection()?;
        load_folders(&connection)
    }

    pub fn set_note_tags(&self, note_id: String, tag_names: Vec<String>) -> Result<Note, String> {
        {
            let mut connection = self.connection()?;
            let transaction = connection
                .transaction()
                .map_err(|error| format!("could not start tag update: {error}"))?;
            get_record(&transaction, &note_id)?;
            transaction
                .execute("DELETE FROM note_tags WHERE note_id = ?1", [&note_id])
                .map_err(|error| format!("could not clear note tags: {error}"))?;

            for raw_name in tag_names {
                let name = raw_name.trim();
                if name.is_empty() {
                    continue;
                }
                let existing = transaction
                    .query_row("SELECT id FROM tags WHERE name = ?1", [name], |row| {
                        row.get::<_, String>(0)
                    })
                    .optional()
                    .map_err(|error| format!("could not look up tag: {error}"))?;
                let tag_id = match existing {
                    Some(id) => id,
                    None => {
                        let id = Uuid::new_v4().to_string();
                        transaction
                            .execute(
                                "INSERT INTO tags (id, name) VALUES (?1, ?2)",
                                params![&id, name],
                            )
                            .map_err(|error| format!("could not create tag: {error}"))?;
                        id
                    }
                };
                transaction
                    .execute(
                        "INSERT OR IGNORE INTO note_tags (note_id, tag_id) VALUES (?1, ?2)",
                        params![&note_id, &tag_id],
                    )
                    .map_err(|error| format!("could not attach tag: {error}"))?;
            }
            transaction
                .commit()
                .map_err(|error| format!("could not save note tags: {error}"))?;
        }

        let connection = self.connection()?;
        note_by_id(&connection, &note_id)
    }

    pub fn lock_note(&self, id: String, password: String) -> Result<Note, String> {
        let connection = self.connection()?;
        let record = get_record(&connection, &id)?;
        if record.deleted {
            return Err("restore the note before locking it".to_string());
        }
        if record.locked {
            return Err("note is already locked".to_string());
        }
        let encrypted = encrypt_body(&record.body, &password)?;
        let now = now();
        connection
            .execute(
                "UPDATE notes
                 SET body = '', locked = 1, encrypted_body = ?2,
                     encryption_salt = ?3, encryption_nonce = ?4, modified_at = ?5
                 WHERE id = ?1",
                params![
                    &id,
                    &encrypted.ciphertext,
                    &encrypted.salt,
                    &encrypted.nonce,
                    &now
                ],
            )
            .map_err(|error| format!("could not lock note: {error}"))?;
        note_by_id(&connection, &id)
    }

    pub fn unlock_note(&self, id: String, password: String) -> Result<String, String> {
        let connection = self.connection()?;
        let record = get_record(&connection, &id)?;
        if !record.locked {
            return Err("note is not locked".to_string());
        }
        let ciphertext = record
            .encrypted_body
            .as_deref()
            .ok_or_else(|| "locked note has no encrypted body".to_string())?;
        let salt = record
            .encryption_salt
            .as_deref()
            .ok_or_else(|| "locked note has no encryption salt".to_string())?;
        let nonce = record
            .encryption_nonce
            .as_deref()
            .ok_or_else(|| "locked note has no encryption nonce".to_string())?;
        decrypt_body(ciphertext, salt, nonce, &password)
    }

    pub fn app_pin_hash(&self) -> Result<Option<String>, String> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'app_pin_hash'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| format!("could not read app lock settings: {error}"))
    }

    pub fn save_app_pin_hash(&self, hash: Option<String>) -> Result<(), String> {
        let connection = self.connection()?;
        match hash {
            Some(hash) => connection
                .execute(
                    "INSERT OR REPLACE INTO app_settings (key, value) VALUES ('app_pin_hash', ?1)",
                    [hash],
                )
                .map_err(|error| format!("could not save app lock settings: {error}"))?,
            None => connection
                .execute("DELETE FROM app_settings WHERE key = 'app_pin_hash'", [])
                .map_err(|error| format!("could not clear app lock settings: {error}"))?,
        };
        Ok(())
    }

    pub fn backup(&self) -> Result<BackupData, String> {
        let connection = self.connection()?;
        Ok(BackupData {
            notes: load_records(&connection, None)?,
            folders: load_folders(&connection)?,
            tags: load_tags(&connection)?,
            note_tags: load_note_tags(&connection)?,
        })
    }

    pub fn export_data(&self) -> Result<String, String> {
        let backup = self.backup()?;
        serde_json::to_string_pretty(&backup)
            .map_err(|error| format!("could not export notes: {error}"))
    }

    pub fn import_data(&self, data: String) -> Result<(), String> {
        let backup: BackupData = serde_json::from_str(&data)
            .map_err(|error| format!("invalid notes backup: {error}"))?;
        self.import_backup(&backup)
    }

    pub fn import_backup(&self, backup: &BackupData) -> Result<(), String> {
        let mut connection = self.connection()?;
        let transaction = connection
            .transaction()
            .map_err(|error| format!("could not start import: {error}"))?;
        transaction
            .execute_batch(
                "PRAGMA defer_foreign_keys = ON;
                 DELETE FROM note_tags;
                 DELETE FROM notes;
                 DELETE FROM folders;
                 DELETE FROM tags;",
            )
            .map_err(|error| format!("could not clear existing notes: {error}"))?;

        for folder in &backup.folders {
            transaction
                .execute(
                    "INSERT INTO folders (id, name, parent_id) VALUES (?1, ?2, ?3)",
                    params![&folder.id, &folder.name, &folder.parent_id],
                )
                .map_err(|error| format!("could not import folder {}: {error}", folder.id))?;
        }
        for tag in &backup.tags {
            transaction
                .execute(
                    "INSERT INTO tags (id, name) VALUES (?1, ?2)",
                    params![&tag.id, &tag.name],
                )
                .map_err(|error| format!("could not import tag {}: {error}", tag.id))?;
        }
        for note in &backup.notes {
            transaction
                .execute(
                    "INSERT INTO notes
                     (id, title, body, pinned, locked, encrypted_body, encryption_salt,
                      encryption_nonce, folder_id, created_at, modified_at, deleted)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    params![
                        &note.id,
                        &note.title,
                        &note.body,
                        &note.pinned,
                        &note.locked,
                        &note.encrypted_body,
                        &note.encryption_salt,
                        &note.encryption_nonce,
                        &note.folder_id,
                        &note.created_at,
                        &note.modified_at,
                        &note.deleted
                    ],
                )
                .map_err(|error| format!("could not import note {}: {error}", note.id))?;
        }
        for note_tag in &backup.note_tags {
            transaction
                .execute(
                    "INSERT INTO note_tags (note_id, tag_id) VALUES (?1, ?2)",
                    params![&note_tag.note_id, &note_tag.tag_id],
                )
                .map_err(|error| format!("could not import note tag link: {error}"))?;
        }
        transaction
            .commit()
            .map_err(|error| format!("could not finish import: {error}"))
    }
}

fn now() -> String {
    Utc::now().to_rfc3339()
}

fn row_to_record(row: &Row<'_>) -> rusqlite::Result<NoteRecord> {
    Ok(NoteRecord {
        id: row.get("id")?,
        title: row.get("title")?,
        body: row.get("body")?,
        pinned: row.get("pinned")?,
        locked: row.get("locked")?,
        encrypted_body: row.get("encrypted_body")?,
        encryption_salt: row.get("encryption_salt")?,
        encryption_nonce: row.get("encryption_nonce")?,
        folder_id: row.get("folder_id")?,
        created_at: row.get("created_at")?,
        modified_at: row.get("modified_at")?,
        deleted: row.get("deleted")?,
    })
}

fn get_record(connection: &Connection, id: &str) -> Result<NoteRecord, String> {
    connection
        .query_row(
            &format!("SELECT {NOTE_COLUMNS} FROM notes WHERE id = ?1"),
            [id],
            row_to_record,
        )
        .optional()
        .map_err(|error| format!("could not read note {id}: {error}"))?
        .ok_or_else(|| format!("note {id} not found"))
}

fn note_by_id(connection: &Connection, id: &str) -> Result<Note, String> {
    let record = get_record(connection, id)?;
    let tags = tags_for_note(connection, id)?;
    Ok(into_note(record, tags))
}

fn into_note(record: NoteRecord, tags: Vec<String>) -> Note {
    Note {
        id: record.id,
        title: record.title,
        body: record.body,
        pinned: record.pinned,
        locked: record.locked,
        folder_id: record.folder_id,
        tags,
        created_at: record.created_at,
        modified_at: record.modified_at,
    }
}

fn list_notes_with_deleted(connection: &Connection, deleted: bool) -> Result<Vec<Note>, String> {
    let records = load_records(connection, Some(deleted))?;
    let mut tag_map = load_tag_map(connection)?;
    Ok(records
        .into_iter()
        .map(|record| {
            let tags = tag_map.remove(&record.id).unwrap_or_default();
            into_note(record, tags)
        })
        .collect())
}

fn load_records(connection: &Connection, deleted: Option<bool>) -> Result<Vec<NoteRecord>, String> {
    let sql = match deleted {
        Some(_) => format!(
            "SELECT {NOTE_COLUMNS} FROM notes WHERE deleted = ?1 ORDER BY pinned DESC, modified_at DESC"
        ),
        None => format!(
            "SELECT {NOTE_COLUMNS} FROM notes ORDER BY pinned DESC, modified_at DESC"
        ),
    };
    let mut statement = connection
        .prepare(&sql)
        .map_err(|error| format!("could not prepare note query: {error}"))?;
    let records = match deleted {
        Some(value) => {
            let rows = statement
                .query_map([value as i64], row_to_record)
                .map_err(|error| format!("could not query notes: {error}"))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|error| format!("could not read notes: {error}"))?
        }
        None => {
            let rows = statement
                .query_map([], row_to_record)
                .map_err(|error| format!("could not query notes: {error}"))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|error| format!("could not read notes: {error}"))?
        }
    };
    Ok(records)
}

fn tags_for_note(connection: &Connection, note_id: &str) -> Result<Vec<String>, String> {
    let mut statement = connection
        .prepare(
            "SELECT t.name FROM note_tags nt
             JOIN tags t ON t.id = nt.tag_id
             WHERE nt.note_id = ?1 ORDER BY t.name",
        )
        .map_err(|error| format!("could not prepare tag query: {error}"))?;
    let rows = statement
        .query_map([note_id], |row| row.get::<_, String>(0))
        .map_err(|error| format!("could not query note tags: {error}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("could not read note tags: {error}"))
}

fn load_tag_map(connection: &Connection) -> Result<HashMap<String, Vec<String>>, String> {
    let mut statement = connection
        .prepare(
            "SELECT nt.note_id, t.name FROM note_tags nt
             JOIN tags t ON t.id = nt.tag_id ORDER BY t.name",
        )
        .map_err(|error| format!("could not prepare tag query: {error}"))?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| format!("could not query tags: {error}"))?;
    let mut tag_map: HashMap<String, Vec<String>> = HashMap::new();
    for row in rows {
        let (note_id, name) = row.map_err(|error| format!("could not read tag: {error}"))?;
        tag_map.entry(note_id).or_default().push(name);
    }
    Ok(tag_map)
}

fn load_folders(connection: &Connection) -> Result<Vec<Folder>, String> {
    let mut statement = connection
        .prepare("SELECT id, name, parent_id FROM folders ORDER BY name")
        .map_err(|error| format!("could not prepare folder query: {error}"))?;
    let rows = statement
        .query_map([], |row| {
            Ok(Folder {
                id: row.get(0)?,
                name: row.get(1)?,
                parent_id: row.get(2)?,
            })
        })
        .map_err(|error| format!("could not query folders: {error}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("could not read folders: {error}"))
}

fn load_tags(connection: &Connection) -> Result<Vec<Tag>, String> {
    let mut statement = connection
        .prepare("SELECT id, name FROM tags ORDER BY name")
        .map_err(|error| format!("could not prepare tag query: {error}"))?;
    let rows = statement
        .query_map([], |row| {
            Ok(Tag {
                id: row.get(0)?,
                name: row.get(1)?,
            })
        })
        .map_err(|error| format!("could not query tags: {error}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("could not read tags: {error}"))
}

fn load_note_tags(connection: &Connection) -> Result<Vec<NoteTag>, String> {
    let mut statement = connection
        .prepare("SELECT note_id, tag_id FROM note_tags")
        .map_err(|error| format!("could not prepare note tag query: {error}"))?;
    let rows = statement
        .query_map([], |row| {
            Ok(NoteTag {
                note_id: row.get(0)?,
                tag_id: row.get(1)?,
            })
        })
        .map_err(|error| format!("could not query note tags: {error}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("could not read note tags: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("uncapped-{label}-{}.db", Uuid::new_v4()))
    }

    fn remove_database(path: &Path) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn note_lifecycle_preserves_locked_content() {
        let path = temp_path("lifecycle");
        let database = Database::connect(&path).unwrap();
        let folder = database.create_folder("Work".to_string(), None).unwrap();
        let note = database
            .create_note(
                "Title".to_string(),
                "- [ ] one".to_string(),
                Some(folder.id.clone()),
            )
            .unwrap();
        let note = database
            .set_note_tags(
                note.id.clone(),
                vec!["rust".to_string(), "personal".to_string()],
            )
            .unwrap();
        assert_eq!(note.tags, vec!["personal".to_string(), "rust".to_string()]);
        let note = database.set_pinned(note.id.clone(), true).unwrap();
        assert!(note.pinned);

        let locked = database
            .lock_note(note.id.clone(), "secret".to_string())
            .unwrap();
        assert!(locked.locked);
        assert!(locked.body.is_empty());
        assert_eq!(
            database
                .unlock_note(note.id.clone(), "secret".to_string())
                .unwrap(),
            "- [ ] one"
        );
        assert!(database
            .unlock_note(note.id.clone(), "wrong".to_string())
            .is_err());

        database
            .update_locked_note(
                note.id.clone(),
                "Updated".to_string(),
                "- [x] one".to_string(),
                Some(folder.id),
                "secret".to_string(),
            )
            .unwrap();
        assert_eq!(
            database
                .unlock_note(note.id.clone(), "secret".to_string())
                .unwrap(),
            "- [x] one"
        );

        database.set_deleted(note.id.clone(), true).unwrap();
        assert!(database.list_notes().unwrap().is_empty());
        assert_eq!(database.list_deleted_notes().unwrap().len(), 1);

        drop(database);
        remove_database(&path);
    }

    #[test]
    fn backup_round_trip_restores_encrypted_notes() {
        let source_path = temp_path("backup-source");
        let restored_path = temp_path("backup-restored");
        let source = Database::connect(&source_path).unwrap();
        let note = source
            .create_note("Private".to_string(), "private body".to_string(), None)
            .unwrap();
        source
            .lock_note(note.id.clone(), "secret".to_string())
            .unwrap();
        let backup = source.export_data().unwrap();

        let restored = Database::connect(&restored_path).unwrap();
        restored.import_data(backup).unwrap();
        assert_eq!(restored.list_notes().unwrap().len(), 1);
        assert_eq!(
            restored.unlock_note(note.id, "secret".to_string()).unwrap(),
            "private body"
        );

        drop(source);
        drop(restored);
        remove_database(&source_path);
        remove_database(&restored_path);
    }
}
