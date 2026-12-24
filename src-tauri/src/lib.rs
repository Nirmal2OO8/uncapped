mod crypto;
mod db;
mod sync;

use db::{Database, Folder, Note};
use sync::{SyncReport, SyncState, WebDAVSettings};
use tauri::Manager;

#[tauri::command]
fn list_notes(database: tauri::State<'_, Database>) -> Result<Vec<Note>, String> {
    database.list_notes()
}

#[tauri::command]
fn list_deleted_notes(database: tauri::State<'_, Database>) -> Result<Vec<Note>, String> {
    database.list_deleted_notes()
}

#[tauri::command]
fn create_note(
    database: tauri::State<'_, Database>,
    title: String,
    body: String,
    folder_id: Option<String>,
) -> Result<Note, String> {
    database.create_note(title, body, folder_id)
}

#[tauri::command]
fn update_note(
    database: tauri::State<'_, Database>,
    id: String,
    title: String,
    body: String,
    folder_id: Option<String>,
) -> Result<Note, String> {
    database.update_note(id, title, body, folder_id)
}

#[tauri::command]
fn update_locked_note(
    database: tauri::State<'_, Database>,
    id: String,
    title: String,
    body: String,
    folder_id: Option<String>,
    password: String,
) -> Result<Note, String> {
    database.update_locked_note(id, title, body, folder_id, password)
}

#[tauri::command]
fn set_pinned(
    database: tauri::State<'_, Database>,
    id: String,
    pinned: bool,
) -> Result<Note, String> {
    database.set_pinned(id, pinned)
}

#[tauri::command]
fn set_deleted(
    database: tauri::State<'_, Database>,
    id: String,
    deleted: bool,
) -> Result<Note, String> {
    database.set_deleted(id, deleted)
}

#[tauri::command]
fn create_folder(
    database: tauri::State<'_, Database>,
    name: String,
    parent_id: Option<String>,
) -> Result<Folder, String> {
    database.create_folder(name, parent_id)
}

#[tauri::command]
fn list_folders(database: tauri::State<'_, Database>) -> Result<Vec<Folder>, String> {
    database.list_folders()
}

#[tauri::command]
fn set_note_tags(
    database: tauri::State<'_, Database>,
    id: String,
    tag_names: Vec<String>,
) -> Result<Note, String> {
    database.set_note_tags(id, tag_names)
}

#[tauri::command]
fn lock_note(
    database: tauri::State<'_, Database>,
    id: String,
    password: String,
) -> Result<Note, String> {
    database.lock_note(id, password)
}

#[tauri::command]
fn unlock_note(
    database: tauri::State<'_, Database>,
    id: String,
    password: String,
) -> Result<String, String> {
    database.unlock_note(id, password)
}

#[tauri::command]
fn export_data(database: tauri::State<'_, Database>) -> Result<String, String> {
    database.export_data()
}

#[tauri::command]
fn import_data(database: tauri::State<'_, Database>, data: String) -> Result<(), String> {
    database.import_data(data)
}

#[tauri::command]
fn app_lock_enabled(database: tauri::State<'_, Database>) -> Result<bool, String> {
    Ok(database.app_pin_hash()?.is_some())
}

#[tauri::command]
fn enable_app_lock(database: tauri::State<'_, Database>, pin: String) -> Result<(), String> {
    if database.app_pin_hash()?.is_some() {
        return Err("app lock is already enabled".to_string());
    }
    let hash = crypto::hash_app_pin(&pin)?;
    database.save_app_pin_hash(Some(hash))
}

#[tauri::command]
fn disable_app_lock(database: tauri::State<'_, Database>, pin: String) -> Result<(), String> {
    let hash = database
        .app_pin_hash()?
        .ok_or_else(|| "app lock is not enabled".to_string())?;
    crypto::verify_app_pin(&pin, &hash)?;
    database.save_app_pin_hash(None)
}

#[tauri::command]
fn unlock_app(database: tauri::State<'_, Database>, pin: String) -> Result<(), String> {
    let hash = database
        .app_pin_hash()?
        .ok_or_else(|| "app lock is not enabled".to_string())?;
    crypto::verify_app_pin(&pin, &hash)
}

#[tauri::command]
fn get_sync_settings(sync_state: tauri::State<'_, SyncState>) -> Result<WebDAVSettings, String> {
    sync_state.settings()
}

#[tauri::command]
fn set_sync_settings(
    sync_state: tauri::State<'_, SyncState>,
    settings: WebDAVSettings,
) -> Result<(), String> {
    sync_state.set_settings(settings)
}

#[tauri::command]
fn sync_now(
    database: tauri::State<'_, Database>,
    sync_state: tauri::State<'_, SyncState>,
) -> Result<SyncReport, String> {
    sync::synchronize(&database, &sync_state)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let database =
                Database::connect(&data_dir.join("notes.db")).map_err(std::io::Error::other)?;
            let sync_state = SyncState::load(&data_dir).map_err(std::io::Error::other)?;
            app.manage(database);
            app.manage(sync_state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_notes,
            list_deleted_notes,
            create_note,
            update_note,
            update_locked_note,
            set_pinned,
            set_deleted,
            create_folder,
            list_folders,
            set_note_tags,
            lock_note,
            unlock_note,
            export_data,
            import_data,
            app_lock_enabled,
            enable_app_lock,
            disable_app_lock,
            unlock_app,
            get_sync_settings,
            set_sync_settings,
            sync_now,
        ])
        .run(tauri::generate_context!())
        .expect("error while running uncapped notes");
}
