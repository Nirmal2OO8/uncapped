# uncapped notes

A local-first notes app for one person. Notes live in SQLite on your device. There are no accounts or analytics, and no server to keep running.

## Using it

Write plain Markdown. Folders and tags keep things in order, pinning keeps important notes at the top, and Trash lets you restore notes you deleted by mistake.

Checklists use `- [ ]` and `- [x]`. The boxes work in Preview. Pasting several lines offers to turn them into checklist items.

A note can have its own password. Argon2id derives the key and AES-256-GCM encrypts the body. Titles and tags stay readable.

Export writes one JSON file with notes, folders, tags, and trash. Locked notes remain encrypted in that file. Import restores the backup after you confirm.

## Sync and app lock

Open Settings to enter a WebDAV URL and credentials. Sync stores an Automerge document at `uncapped-notes.automerge` in that WebDAV location. It merges changes from other devices before updating local notes. WebDAV settings stay in a local settings file; note passwords are never stored.

The separate app lock uses a PIN. Enable it in Settings, or lock the app from the sidebar. Ctrl/Cmd+N creates a note and Ctrl/Cmd+S saves the current one.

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
cargo clippy --all-targets
```

## Builds

The manual **Build uncapped notes** GitHub Actions workflow builds a Windows MSI and an Android debug APK. It does not run on every push.

For a local Android build, install Java 21 and the Android SDK/NDK, then run:

```sh
npm run android:init
npm run tauri -- android build --target aarch64 --apk --debug --ci
```

A release Android APK still needs your signing keystore. The workflow does not include one, and the debug APK is not a release substitute.

## Lost passwords

There is no recovery mechanism. If you forget a locked note's password, its body cannot be recovered. That is deliberate.
