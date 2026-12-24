use crate::db::{BackupData, Database, Folder, NoteRecord, NoteTag, Tag};
use automerge::{
    transaction::Transactable, AutoCommit, AutoSerde, ObjId, ObjType, ReadDoc, ScalarValue, Value,
    ROOT,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use reqwest::blocking::Client;
use reqwest::header::CONTENT_TYPE;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as JsonValue};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use url::Url;

const REMOTE_FILE: &str = "uncapped-notes.automerge";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WebDAVSettings {
    pub url: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct SyncReport {
    pub pulled: bool,
}

pub struct SyncState {
    engine: Mutex<SyncEngine>,
    settings: Mutex<WebDAVSettings>,
    settings_path: PathBuf,
    sync_in_progress: AtomicBool,
}

impl SyncState {
    pub fn load(data_dir: &Path) -> Result<Self, String> {
        let engine = SyncEngine::load(&data_dir.join("notes.automerge"))?;
        let settings_path = data_dir.join("sync-settings.json");
        let settings = load_settings(&settings_path)?;
        Ok(Self {
            engine: Mutex::new(engine),
            settings: Mutex::new(settings),
            settings_path,
            sync_in_progress: AtomicBool::new(false),
        })
    }

    pub fn engine(&self) -> Result<MutexGuard<'_, SyncEngine>, String> {
        self.engine
            .lock()
            .map_err(|_| "sync document lock is unavailable".to_string())
    }

    pub fn settings(&self) -> Result<WebDAVSettings, String> {
        self.settings
            .lock()
            .map(|settings| settings.clone())
            .map_err(|_| "sync settings lock is unavailable".to_string())
    }

    pub fn set_settings(&self, settings: WebDAVSettings) -> Result<(), String> {
        WebDAVClient::new(&settings)?;
        save_settings(&self.settings_path, &settings)?;
        let mut current = self
            .settings
            .lock()
            .map_err(|_| "sync settings lock is unavailable".to_string())?;
        *current = settings;
        Ok(())
    }
}

pub struct SyncEngine {
    path: PathBuf,
    document: AutoCommit,
    current: JsonValue,
}

impl SyncEngine {
    pub fn load(path: &Path) -> Result<Self, String> {
        let (document, current) = if path.exists() {
            let bytes =
                fs::read(path).map_err(|error| format!("could not read sync document: {error}"))?;
            let mut loaded = AutoCommit::load(&bytes)
                .map_err(|error| format!("could not load sync document: {error}"))?;
            let document = loaded.fork();
            let current = document_to_json(&document)?;
            (document, current)
        } else {
            (AutoCommit::new(), JsonValue::Null)
        };
        Ok(Self {
            path: path.to_path_buf(),
            document,
            current,
        })
    }

    pub fn record_local_change(&mut self, backup: &BackupData) -> Result<(), String> {
        let next = backup_to_sync(backup);
        if self.current.is_null() {
            let mut document = AutoCommit::new();
            write_root(&mut document, &next)?;
            self.document = document;
        } else {
            apply_diff(&mut self.document, &self.current, &next)?;
        }
        self.current = next;
        self.save()
    }

    pub fn current_json(&self) -> JsonValue {
        self.current.clone()
    }

    pub fn merge_remote(
        &self,
        bytes: &[u8],
    ) -> Result<(AutoCommit, JsonValue, BackupData), String> {
        let mut document = self.document.clone();
        let mut remote = AutoCommit::load(bytes)
            .map_err(|error| format!("could not load remote sync document: {error}"))?;
        document
            .merge(&mut remote)
            .map_err(|error| format!("could not merge remote changes: {error}"))?;
        let current = document_to_json(&document)?;
        let backup = sync_to_backup(&current)?;
        Ok((document, current, backup))
    }

    pub fn adopt_merged(&mut self, document: AutoCommit, current: JsonValue) -> Result<(), String> {
        self.document = document;
        self.current = current;
        self.save()
    }

    pub fn document_bytes(&mut self) -> Vec<u8> {
        self.document.save()
    }

    fn save(&mut self) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("could not create sync directory: {error}"))?;
        }
        let bytes = self.document.save();
        let temporary = self.path.with_extension("tmp");
        fs::write(&temporary, bytes)
            .map_err(|error| format!("could not write sync document: {error}"))?;
        fs::rename(&temporary, &self.path)
            .map_err(|error| format!("could not replace sync document: {error}"))?;
        Ok(())
    }
}

pub fn synchronize(database: &Database, state: &SyncState) -> Result<SyncReport, String> {
    if state.sync_in_progress.swap(true, Ordering::AcqRel) {
        return Err("a sync is already running".to_string());
    }
    let _operation = SyncOperationGuard(&state.sync_in_progress);

    let backup = database.backup()?;
    state.engine()?.record_local_change(&backup)?;

    let settings = state.settings()?;
    let client = WebDAVClient::new(&settings)?;
    let remote = client.pull()?;
    let mut pulled = false;

    if let Some(bytes) = remote {
        let (document, current, merged_backup, changed) = {
            let engine = state.engine()?;
            let (document, current, merged_backup) = engine.merge_remote(&bytes)?;
            let changed = current != engine.current_json();
            (document, current, merged_backup, changed)
        };
        if changed {
            database.import_backup(&merged_backup)?;
            pulled = true;
        }
        state.engine()?.adopt_merged(document, current)?;
    }

    let bytes = state.engine()?.document_bytes();
    client.push(bytes)?;
    Ok(SyncReport { pulled })
}

struct SyncOperationGuard<'a>(&'a AtomicBool);

impl Drop for SyncOperationGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct WebDAVClient {
    client: Client,
    remote_url: Url,
    username: String,
    password: String,
}

impl WebDAVClient {
    fn new(settings: &WebDAVSettings) -> Result<Self, String> {
        if settings.url.trim().is_empty() {
            return Err("configure WebDAV sync first".to_string());
        }
        let mut base = Url::parse(settings.url.trim())
            .map_err(|error| format!("invalid WebDAV URL: {error}"))?;
        if !matches!(base.scheme(), "http" | "https") {
            return Err("WebDAV URL must use HTTP or HTTPS".to_string());
        }
        if !base.path().ends_with('/') {
            let path = format!("{}/", base.path());
            base.set_path(&path);
        }
        let remote_url = base
            .join(REMOTE_FILE)
            .map_err(|error| format!("could not build WebDAV file URL: {error}"))?;
        let client = Client::builder()
            .build()
            .map_err(|error| format!("could not create WebDAV client: {error}"))?;
        Ok(Self {
            client,
            remote_url,
            username: settings.username.clone(),
            password: settings.password.clone(),
        })
    }

    fn request(&self, method: Method) -> reqwest::blocking::RequestBuilder {
        self.client
            .request(method, self.remote_url.clone())
            .basic_auth(&self.username, Some(&self.password))
    }

    fn pull(&self) -> Result<Option<Vec<u8>>, String> {
        let response = self
            .request(Method::GET)
            .send()
            .map_err(|error| format!("WebDAV pull failed: {error}"))?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(format!("WebDAV pull returned {status}"));
        }
        let bytes = response
            .bytes()
            .map_err(|error| format!("could not read WebDAV response: {error}"))?;
        Ok(Some(bytes.to_vec()))
    }

    fn push(&self, bytes: Vec<u8>) -> Result<(), String> {
        let response = self
            .request(Method::PUT)
            .header(CONTENT_TYPE, "application/octet-stream")
            .body(bytes)
            .send()
            .map_err(|error| format!("WebDAV push failed: {error}"))?;
        if !response.status().is_success() {
            return Err(format!("WebDAV push returned {}", response.status()));
        }
        Ok(())
    }
}

fn load_settings(path: &Path) -> Result<WebDAVSettings, String> {
    if !path.exists() {
        return Ok(WebDAVSettings::default());
    }
    let data = fs::read_to_string(path)
        .map_err(|error| format!("could not read sync settings: {error}"))?;
    serde_json::from_str(&data).map_err(|error| format!("invalid sync settings: {error}"))
}

fn save_settings(path: &Path, settings: &WebDAVSettings) -> Result<(), String> {
    let data = serde_json::to_vec_pretty(settings)
        .map_err(|error| format!("could not encode sync settings: {error}"))?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| format!("could not open sync settings: {error}"))?;
    file.write_all(&data)
        .map_err(|error| format!("could not save sync settings: {error}"))
}

fn backup_to_sync(backup: &BackupData) -> JsonValue {
    let mut notes = Map::new();
    for note in &backup.notes {
        notes.insert(
            note.id.clone(),
            serde_json::json!({
                "title": note.title.clone(),
                "body": note.body.clone(),
                "pinned": note.pinned,
                "locked": note.locked,
                "encrypted_body": encode_optional_bytes(note.encrypted_body.as_deref()),
                "encryption_salt": encode_optional_bytes(note.encryption_salt.as_deref()),
                "encryption_nonce": encode_optional_bytes(note.encryption_nonce.as_deref()),
                "folder_id": note.folder_id.clone(),
                "created_at": note.created_at.clone(),
                "modified_at": note.modified_at.clone(),
                "deleted": note.deleted,
            }),
        );
    }

    let mut folders = Map::new();
    for folder in &backup.folders {
        folders.insert(
            folder.id.clone(),
            serde_json::json!({
                "name": folder.name.clone(),
                "parent_id": folder.parent_id.clone(),
            }),
        );
    }

    let mut tags = Map::new();
    for tag in &backup.tags {
        tags.insert(
            tag.id.clone(),
            serde_json::json!({ "name": tag.name.clone() }),
        );
    }

    let mut note_tags = Map::new();
    for link in &backup.note_tags {
        note_tags.insert(
            format!("{}|{}", link.note_id, link.tag_id),
            JsonValue::Bool(true),
        );
    }

    let mut root = Map::new();
    root.insert("notes".to_string(), JsonValue::Object(notes));
    root.insert("folders".to_string(), JsonValue::Object(folders));
    root.insert("tags".to_string(), JsonValue::Object(tags));
    root.insert("note_tags".to_string(), JsonValue::Object(note_tags));
    JsonValue::Object(root)
}

fn sync_to_backup(value: &JsonValue) -> Result<BackupData, String> {
    let root = as_object(value, "document")?;
    let notes_value = root
        .get("notes")
        .ok_or_else(|| "sync document has no notes map".to_string())?;
    let notes = as_object(notes_value, "notes")?;
    let mut note_records = Vec::new();
    for (id, value) in notes {
        let note = as_object(value, "note")?;
        note_records.push(NoteRecord {
            id: id.clone(),
            title: required_string(note, "title")?,
            body: required_string(note, "body")?,
            pinned: required_bool(note, "pinned")?,
            locked: required_bool(note, "locked")?,
            encrypted_body: decode_optional_bytes(note, "encrypted_body")?,
            encryption_salt: decode_optional_bytes(note, "encryption_salt")?,
            encryption_nonce: decode_optional_bytes(note, "encryption_nonce")?,
            folder_id: optional_string(note, "folder_id")?,
            created_at: required_string(note, "created_at")?,
            modified_at: required_string(note, "modified_at")?,
            deleted: required_bool(note, "deleted")?,
        });
    }

    let folders_value = root
        .get("folders")
        .ok_or_else(|| "sync document has no folders map".to_string())?;
    let folders = as_object(folders_value, "folders")?;
    let mut folder_records = Vec::new();
    for (id, value) in folders {
        let folder = as_object(value, "folder")?;
        folder_records.push(Folder {
            id: id.clone(),
            name: required_string(folder, "name")?,
            parent_id: optional_string(folder, "parent_id")?,
        });
    }

    let tags_value = root
        .get("tags")
        .ok_or_else(|| "sync document has no tags map".to_string())?;
    let tags = as_object(tags_value, "tags")?;
    let mut tag_records = Vec::new();
    for (id, value) in tags {
        let tag = as_object(value, "tag")?;
        tag_records.push(Tag {
            id: id.clone(),
            name: required_string(tag, "name")?,
        });
    }

    let note_tags_value = root
        .get("note_tags")
        .ok_or_else(|| "sync document has no note tags map".to_string())?;
    let note_tags = as_object(note_tags_value, "note tags")?;
    let mut links = Vec::new();
    for (key, value) in note_tags {
        if value.as_bool() != Some(true) {
            return Err("invalid note tag link in sync document".to_string());
        }
        let (note_id, tag_id) = key
            .split_once('|')
            .ok_or_else(|| "invalid note tag key in sync document".to_string())?;
        links.push(NoteTag {
            note_id: note_id.to_string(),
            tag_id: tag_id.to_string(),
        });
    }

    Ok(BackupData {
        notes: note_records,
        folders: folder_records,
        tags: tag_records,
        note_tags: links,
    })
}

fn as_object<'a>(
    value: &'a JsonValue,
    context: &str,
) -> Result<&'a Map<String, JsonValue>, String> {
    value
        .as_object()
        .ok_or_else(|| format!("invalid sync {context}"))
}

fn required_string(map: &Map<String, JsonValue>, key: &str) -> Result<String, String> {
    map.get(key)
        .and_then(JsonValue::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("sync field {key} must be a string"))
}

fn optional_string(map: &Map<String, JsonValue>, key: &str) -> Result<Option<String>, String> {
    match map.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::String(value)) => Ok(Some(value.clone())),
        _ => Err(format!("sync field {key} must be a string or null")),
    }
}

fn required_bool(map: &Map<String, JsonValue>, key: &str) -> Result<bool, String> {
    map.get(key)
        .and_then(JsonValue::as_bool)
        .ok_or_else(|| format!("sync field {key} must be a boolean"))
}

fn encode_optional_bytes(bytes: Option<&[u8]>) -> JsonValue {
    match bytes {
        Some(bytes) => JsonValue::String(BASE64.encode(bytes)),
        None => JsonValue::Null,
    }
}

fn decode_optional_bytes(
    map: &Map<String, JsonValue>,
    key: &str,
) -> Result<Option<Vec<u8>>, String> {
    optional_string(map, key)?
        .map(|value| {
            BASE64
                .decode(value)
                .map_err(|error| format!("invalid encrypted data in sync field {key}: {error}"))
        })
        .transpose()
}

fn document_to_json(document: &AutoCommit) -> Result<JsonValue, String> {
    serde_json::to_value(AutoSerde::from(document))
        .map_err(|error| format!("could not read sync document: {error}"))
}

fn write_root(document: &mut AutoCommit, value: &JsonValue) -> Result<(), String> {
    let root = as_object(value, "document")?;
    for (key, value) in root {
        put_json(document, &ROOT, key, value)?;
    }
    Ok(())
}

fn put_json(
    document: &mut AutoCommit,
    parent: &ObjId,
    key: &str,
    value: &JsonValue,
) -> Result<(), String> {
    if let JsonValue::Object(map) = value {
        let object = document
            .put_object(parent, key, ObjType::Map)
            .map_err(|error| format!("could not create sync map: {error}"))?;
        for (child_key, child_value) in map {
            put_json(document, &object, child_key, child_value)?;
        }
    } else {
        let scalar = json_to_scalar(value)?;
        document
            .put(parent, key, scalar)
            .map_err(|error| format!("could not write sync value: {error}"))?;
    }
    Ok(())
}

fn json_to_scalar(value: &JsonValue) -> Result<ScalarValue, String> {
    match value {
        JsonValue::Null => Ok(ScalarValue::Null),
        JsonValue::Bool(value) => Ok(ScalarValue::Boolean(*value)),
        JsonValue::Number(value) => {
            if let Some(value) = value.as_i64() {
                Ok(ScalarValue::Int(value))
            } else if let Some(value) = value.as_u64() {
                Ok(ScalarValue::Uint(value))
            } else if let Some(value) = value.as_f64() {
                Ok(ScalarValue::F64(value))
            } else {
                Err("invalid number in sync document".to_string())
            }
        }
        JsonValue::String(value) => Ok(ScalarValue::Str(value.as_str().into())),
        JsonValue::Array(_) | JsonValue::Object(_) => {
            Err("sync values must be scalar or map".to_string())
        }
    }
}

fn child_map(document: &mut AutoCommit, parent: &ObjId, key: &str) -> Result<ObjId, String> {
    match document
        .get(parent, key)
        .map_err(|error| format!("could not read sync map: {error}"))?
    {
        Some((Value::Object(ObjType::Map), id)) => Ok(id),
        _ => document
            .put_object(parent, key, ObjType::Map)
            .map_err(|error| format!("could not create sync map: {error}")),
    }
}

fn apply_diff(document: &mut AutoCommit, old: &JsonValue, new: &JsonValue) -> Result<(), String> {
    let old_root = as_object(old, "previous document")?;
    let new_root = as_object(new, "new document")?;
    for section in ["notes", "folders", "tags", "note_tags"] {
        let old_map = match old_root.get(section) {
            Some(value) => as_object(value, section)?.clone(),
            None => Map::new(),
        };
        let new_map = match new_root.get(section) {
            Some(value) => as_object(value, section)?.clone(),
            None => Map::new(),
        };
        let section_id = child_map(document, &ROOT, section)?;
        apply_map_diff(document, &section_id, &old_map, &new_map)?;
    }
    Ok(())
}

fn apply_map_diff(
    document: &mut AutoCommit,
    parent: &ObjId,
    old: &Map<String, JsonValue>,
    new: &Map<String, JsonValue>,
) -> Result<(), String> {
    for key in old.keys() {
        if !new.contains_key(key) {
            document
                .delete(parent, key)
                .map_err(|error| format!("could not delete sync field: {error}"))?;
        }
    }

    for (key, new_value) in new {
        match (old.get(key), new_value) {
            (Some(JsonValue::Object(old_map)), JsonValue::Object(new_map)) => {
                let child = child_map(document, parent, key)?;
                apply_map_diff(document, &child, old_map, new_map)?;
            }
            (Some(old_value), _) if old_value == new_value => {}
            _ => put_json(document, parent, key, new_value)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backup(title: &str, body: &str) -> BackupData {
        BackupData {
            notes: vec![NoteRecord {
                id: "note-1".to_string(),
                title: title.to_string(),
                body: body.to_string(),
                pinned: false,
                locked: false,
                encrypted_body: None,
                encryption_salt: None,
                encryption_nonce: None,
                folder_id: None,
                created_at: "2026-01-01T00:00:00Z".to_string(),
                modified_at: "2026-01-01T00:00:00Z".to_string(),
                deleted: false,
            }],
            folders: vec![],
            tags: vec![],
            note_tags: vec![],
        }
    }

    #[test]
    fn offline_devices_merge_field_changes() {
        let initial = backup("Initial", "Initial body");
        let initial_json = backup_to_sync(&initial);
        let mut first = AutoCommit::new();
        write_root(&mut first, &initial_json).unwrap();
        let mut second = first.fork();

        let mut first_edit = initial.clone();
        first_edit.notes[0].title = "First device".to_string();
        apply_diff(&mut first, &initial_json, &backup_to_sync(&first_edit)).unwrap();

        let mut second_edit = initial.clone();
        second_edit.notes[0].body = "Second device body".to_string();
        apply_diff(&mut second, &initial_json, &backup_to_sync(&second_edit)).unwrap();

        first.merge(&mut second).unwrap();
        let merged = sync_to_backup(&document_to_json(&first).unwrap()).unwrap();
        assert_eq!(merged.notes[0].title, "First device");
        assert_eq!(merged.notes[0].body, "Second device body");
    }

    #[test]
    fn sync_engines_merge_after_reconnect() {
        let directory =
            std::env::temp_dir().join(format!("uncapped-sync-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let first_path = directory.join("first.automerge");
        let second_path = directory.join("second.automerge");
        let initial = backup("Initial", "Initial body");
        let mut first = SyncEngine::load(&first_path).unwrap();
        first.record_local_change(&initial).unwrap();
        fs::write(&second_path, first.document_bytes()).unwrap();
        let mut second = SyncEngine::load(&second_path).unwrap();

        let mut first_edit = initial.clone();
        first_edit.notes[0].title = "First device".to_string();
        first.record_local_change(&first_edit).unwrap();
        let mut second_edit = initial.clone();
        second_edit.notes[0].body = "Second device body".to_string();
        second.record_local_change(&second_edit).unwrap();

        let first_bytes = first.document_bytes();
        let (document, current, _) = second.merge_remote(&first_bytes).unwrap();
        second.adopt_merged(document, current).unwrap();
        let second_bytes = second.document_bytes();
        let (document, current, merged) = first.merge_remote(&second_bytes).unwrap();
        first.adopt_merged(document, current).unwrap();

        assert_eq!(merged.notes[0].title, "First device");
        assert_eq!(merged.notes[0].body, "Second device body");
        drop(first);
        drop(second);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn encrypted_fields_survive_sync_conversion() {
        let mut data = backup("Locked", "");
        data.notes[0].locked = true;
        data.notes[0].encrypted_body = Some(vec![0, 1, 2, 255]);
        data.notes[0].encryption_salt = Some(vec![4, 5, 6]);
        data.notes[0].encryption_nonce = Some(vec![7, 8, 9]);
        let converted = sync_to_backup(&backup_to_sync(&data)).unwrap();
        assert_eq!(converted.notes[0].encrypted_body, Some(vec![0, 1, 2, 255]));
        assert_eq!(converted.notes[0].encryption_salt, Some(vec![4, 5, 6]));
        assert_eq!(converted.notes[0].encryption_nonce, Some(vec![7, 8, 9]));
    }

    #[test]
    fn webdav_client_pushes_and_pulls() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};
        use std::thread;
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let stored = Arc::new(Mutex::new(Vec::new()));
        let server_store = stored.clone();
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = Vec::new();
                let mut buffer = [0_u8; 1024];
                let header_end = loop {
                    let count = stream.read(&mut buffer).unwrap();
                    assert!(count > 0);
                    request.extend_from_slice(&buffer[..count]);
                    if let Some(position) =
                        request.windows(4).position(|window| window == b"\r\n\r\n")
                    {
                        break position + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&request[..header_end]).to_string();
                let content_length = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        if name.eq_ignore_ascii_case("content-length") {
                            value.trim().parse::<usize>().ok()
                        } else {
                            None
                        }
                    })
                    .unwrap_or(0);
                while request.len() < header_end + content_length {
                    let count = stream.read(&mut buffer).unwrap();
                    assert!(count > 0);
                    request.extend_from_slice(&buffer[..count]);
                }
                let method = headers.split_whitespace().next().unwrap();
                match method {
                    "PUT" => {
                        *server_store.lock().unwrap() =
                            request[header_end..header_end + content_length].to_vec();
                        stream
                            .write_all(
                                b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .unwrap();
                    }
                    "GET" => {
                        let body = server_store.lock().unwrap().clone();
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        stream.write_all(header.as_bytes()).unwrap();
                        stream.write_all(&body).unwrap();
                    }
                    other => panic!("unexpected WebDAV method: {other}"),
                }
            }
        });

        let settings = WebDAVSettings {
            url: format!("http://{address}/dav"),
            username: "test-user".to_string(),
            password: "test-password".to_string(),
        };
        let client = WebDAVClient::new(&settings).unwrap();
        client.push(b"automerge bytes".to_vec()).unwrap();
        assert_eq!(client.pull().unwrap(), Some(b"automerge bytes".to_vec()));
        server.join().unwrap();
    }
}
