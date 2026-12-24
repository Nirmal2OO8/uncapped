# uncapped notes

A local-first notes app for one person. Notes live in a SQLite database on your device. There are no accounts or analytics, and no server to keep running.

## Using it

Write plain Markdown. Folders and tags keep things in order, pinning keeps important notes at the top, and Trash lets you restore notes you deleted by mistake.

Checklists use the usual `- [ ]` and `- [x]` syntax. The boxes work in Preview. If you paste several lines at once, uncapped offers to turn each line into a checklist item.

A note can have its own password. Argon2id derives the key and AES-256-GCM encrypts the body. The title and tags stay readable.

Export writes one JSON file with notes, folders, tags, and trash. Locked notes remain encrypted in that file. Import restores the backup and replaces the current data after you confirm.

## Run it

```sh
npm install
npm run tauri dev
```

## Checks

```sh
npm run check
npm run build
cd src-tauri && cargo test
```

## Still to come

The current version is desktop-only for now. WebDAV sync, the app-level lock, and Windows/Android release builds are still to come.

## Lost passwords

There is no recovery mechanism. If you forget a locked note's password, its body cannot be recovered. That is deliberate.
