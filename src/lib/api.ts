import { invoke } from "@tauri-apps/api/core";
import type { Folder, Note, SyncReport, SyncSettings } from "./types";

export const listNotes = () => invoke<Note[]>("list_notes");
export const listDeletedNotes = () => invoke<Note[]>("list_deleted_notes");
export const listFolders = () => invoke<Folder[]>("list_folders");
export const createNote = (title: string, body: string, folderId: string | null) =>
  invoke<Note>("create_note", { title, body, folderId });
export const updateNote = (id: string, title: string, body: string, folderId: string | null) =>
  invoke<Note>("update_note", { id, title, body, folderId });
export const updateLockedNote = (id: string, title: string, body: string, folderId: string | null, password: string) =>
  invoke<Note>("update_locked_note", { id, title, body, folderId, password });
export const setPinned = (id: string, pinned: boolean) =>
  invoke<Note>("set_pinned", { id, pinned });
export const setDeleted = (id: string, deleted: boolean) =>
  invoke<Note>("set_deleted", { id, deleted });
export const createFolder = (name: string, parentId: string | null) =>
  invoke<Folder>("create_folder", { name, parentId });
export const setNoteTags = (id: string, tagNames: string[]) =>
  invoke<Note>("set_note_tags", { id, tagNames });
export const lockNote = (id: string, password: string) =>
  invoke<Note>("lock_note", { id, password });
export const unlockNote = (id: string, password: string) =>
  invoke<string>("unlock_note", { id, password });
export const exportData = () => invoke<string>("export_data");
export const importData = (data: string) => invoke<void>("import_data", { data });
export const getAppLockEnabled = () => invoke<boolean>("app_lock_enabled");
export const enableAppLock = (pin: string) => invoke<void>("enable_app_lock", { pin });
export const disableAppLock = (pin: string) => invoke<void>("disable_app_lock", { pin });
export const unlockApp = (pin: string) => invoke<void>("unlock_app", { pin });
export const getSyncSettings = () => invoke<SyncSettings>("get_sync_settings");
export const setSyncSettings = (settings: SyncSettings) =>
  invoke<void>("set_sync_settings", { settings });
export const syncNow = () => invoke<SyncReport>("sync_now");
