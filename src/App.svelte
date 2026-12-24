<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "./lib/Icon.svelte";
  import {
    createFolder,
    createNote,
    disableAppLock as disableAppLockCommand,
    enableAppLock as enableAppLockCommand,
    exportData,
    getAppLockEnabled,
    getSyncSettings,
    importData,
    listDeletedNotes,
    listFolders,
    listNotes,
    lockNote,
    setDeleted,
    setNoteTags,
    setPinned,
    setSyncSettings,
    syncNow as syncNowCommand,
    unlockApp as unlockAppCommand,
    unlockNote,
    updateLockedNote,
    updateNote,
  } from "./lib/api";
  import type { Folder, Note, SyncSettings } from "./lib/types";

  type EditorMode = "write" | "preview";
  type Block = { kind: "text" | "check"; text: string; checked: boolean; index: number };

  let notes = $state<Note[]>([]);
  let trash = $state<Note[]>([]);
  let folders = $state<Folder[]>([]);
  let selectedId = $state<string | null>(null);
  let folderFilter = $state<string | null>(null);
  let tagFilter = $state<string | null>(null);
  let showTrash = $state(false);
  let search = $state("");
  let title = $state("");
  let body = $state("");
  let folderId = $state<string | null>(null);
  let tags = $state<string[]>([]);
  let tagInput = $state("");
  let pinned = $state(false);
  let noteLocked = $state(false);
  let unlocked = $state(false);
  let unlockPassword = $state("");
  let unlockedPassword = $state("");
  let editorMode = $state<EditorMode>("write");
  let editorElement = $state<HTMLTextAreaElement>();
  let fileInput = $state<HTMLInputElement>();
  let status = $state("");
  let loading = $state(true);
  let appLocked = $state(false);
  let appLockEnabled = $state(false);
  let settingsOpen = $state(false);
  let syncUrl = $state("");
  let syncUsername = $state("");
  let syncPassword = $state("");
  let appPin = $state("");
  let syncing = $state(false);
  let logoClicks = $state(0);
  let sparkVisible = $state(false);
  let logoTimer: ReturnType<typeof setTimeout> | undefined;
  let sparkTimer: ReturnType<typeof setTimeout> | undefined;

  let selectedNote = $derived([...notes, ...trash].find((note) => note.id === selectedId) || null);
  let allTags = $derived(Array.from(new Set(notes.flatMap((note) => note.tags))).sort());
  let visibleNotes = $derived((showTrash ? trash : notes).filter((note) => {
    if (folderFilter && note.folder_id !== folderFilter) return false;
    if (tagFilter && !note.tags.includes(tagFilter)) return false;
    const query = search.trim().toLowerCase();
    return !query || note.title.toLowerCase().includes(query) || note.body.toLowerCase().includes(query);
  }));
  let listTitle = $derived(showTrash ? "Trash" : tagFilter ? `#${tagFilter}` : folders.find((folder) => folder.id === folderFilter)?.name || "Notes");

  onMount(() => {
    initialize();
  });

  function errorMessage(error: unknown) {
    return error instanceof Error ? error.message : String(error);
  }

  async function initialize() {
    try {
      appLockEnabled = await getAppLockEnabled();
      if (appLockEnabled) {
        appLocked = true;
        loading = false;
        return;
      }
      await loadAll();
      await loadSyncSettings();
    } catch (error) {
      status = errorMessage(error);
      loading = false;
    }
  }

  async function loadSyncSettings() {
    try {
      const settings: SyncSettings = await getSyncSettings();
      syncUrl = settings.url;
      syncUsername = settings.username;
      syncPassword = settings.password;
    } catch (error) {
      status = errorMessage(error);
    }
  }

  function handleGlobalKey(event: KeyboardEvent) {
    if (event.key === "Escape") {
      settingsOpen = false;
      return;
    }
    if (settingsOpen || appLocked) return;
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "n") {
      event.preventDefault();
      if (!appLocked) newNote();
    }
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
      event.preventDefault();
      if (!appLocked) saveNote();
    }
  }

  function handleAppUnlockKey(event: KeyboardEvent) {
    if (event.key === "Enter") unlockApp();
  }

  function celebrateLogo() {
    logoClicks += 1;
    if (logoClicks >= 3) {
      logoClicks = 0;
      sparkVisible = true;
      status = "You found the spark.";
      if (sparkTimer) clearTimeout(sparkTimer);
      sparkTimer = setTimeout(() => (sparkVisible = false), 2200);
    }
    if (logoTimer) clearTimeout(logoTimer);
    logoTimer = setTimeout(() => (logoClicks = 0), 1200);
  }

  async function openSettings() {
    settingsOpen = true;
    await loadSyncSettings();
  }

  async function saveSyncSettings() {
    if (!syncUrl.trim()) {
      status = "Enter a WebDAV URL first";
      return;
    }
    try {
      await setSyncSettings({ url: syncUrl, username: syncUsername, password: syncPassword });
      status = "Sync settings saved";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function runSync() {
    if (syncing) return;
    syncing = true;
    status = "Syncing…";
    try {
      const report = await syncNowCommand();
      await loadAll();
      status = report.pulled ? "Sync complete; changes pulled" : "Sync complete";
    } catch (error) {
      status = errorMessage(error);
    } finally {
      syncing = false;
    }
  }

  function lockApp() {
    appLocked = true;
    settingsOpen = false;
    notes = [];
    trash = [];
    folders = [];
    selectedId = null;
    title = "";
    body = "";
    tags = [];
    unlockedPassword = "";
    unlockPassword = "";
    appPin = "";
    status = "";
    sparkVisible = false;
    if (sparkTimer) clearTimeout(sparkTimer);
  }

  async function unlockApp() {
    if (!appPin) return;
    try {
      await unlockAppCommand(appPin);
      appPin = "";
      appLocked = false;
      await loadAll();
      await loadSyncSettings();
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function enableAppLock() {
    try {
      await enableAppLockCommand(appPin);
      appLockEnabled = true;
      appPin = "";
      status = "App lock enabled";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function disableAppLock() {
    try {
      await disableAppLockCommand(appPin);
      appLockEnabled = false;
      appPin = "";
      status = "App lock disabled";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function loadAll() {
    loading = true;
    try {
      const [noteList, deletedList, folderList] = await Promise.all([
        listNotes(),
        listDeletedNotes(),
        listFolders(),
      ]);
      notes = noteList;
      trash = deletedList;
      folders = folderList;
      if (selectedId && ![...notes, ...trash].some((note) => note.id === selectedId)) {
        selectedId = null;
      }
      status = "";
    } catch (error) {
      status = errorMessage(error);
    } finally {
      loading = false;
    }
  }

  function selectNote(note: Note) {
    selectedId = note.id;
    title = note.title;
    body = note.locked ? "" : note.body;
    folderId = note.folder_id;
    tags = [...note.tags];
    pinned = note.pinned;
    noteLocked = note.locked;
    unlocked = false;
    unlockPassword = "";
    unlockedPassword = "";
    editorMode = "write";
    status = "";
  }

  function applySaved(saved: Note) {
    notes = notes.map((note) => (note.id === saved.id ? saved : note));
    trash = trash.map((note) => (note.id === saved.id ? saved : note));
    selectedId = saved.id;
    title = saved.title;
    folderId = saved.folder_id;
    pinned = saved.pinned;
    tags = [...saved.tags];
    noteLocked = saved.locked;
  }

  function showNotes() {
    showTrash = false;
    folderFilter = null;
    tagFilter = null;
  }

  function showTrashView() {
    showTrash = true;
    folderFilter = null;
    tagFilter = null;
    selectedId = null;
  }

  function setFolderFilter(id: string | null) {
    showTrash = false;
    folderFilter = id;
    tagFilter = null;
  }

  function setTagFilter(tag: string) {
    showTrash = false;
    tagFilter = tag;
    folderFilter = null;
  }

  async function newNote() {
    try {
      const note = await createNote("Untitled", "", showTrash ? null : folderFilter);
      notes = [note, ...notes];
      showTrash = false;
      selectNote(note);
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function saveNote() {
    if (!selectedNote || showTrash || (noteLocked && !unlocked)) return;
    status = "Saving…";
    try {
      const saved = noteLocked
        ? await updateLockedNote(selectedNote.id, title, body, folderId, unlockedPassword)
        : await updateNote(selectedNote.id, title, body, folderId);
      applySaved(saved);
      status = "Saved";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function togglePin() {
    if (!selectedNote) return;
    try {
      const saved = await setPinned(selectedNote.id, !pinned);
      applySaved(saved);
      notes.sort((a, b) => Number(b.pinned) - Number(a.pinned) || b.modified_at.localeCompare(a.modified_at));
      status = saved.pinned ? "Pinned" : "Unpinned";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function deleteCurrent() {
    if (!selectedNote) return;
    try {
      const saved = await setDeleted(selectedNote.id, true);
      notes = notes.filter((note) => note.id !== saved.id);
      trash = [saved, ...trash];
      selectedId = null;
      status = "Moved to trash";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function restoreCurrent() {
    if (!selectedNote) return;
    try {
      const saved = await setDeleted(selectedNote.id, false);
      trash = trash.filter((note) => note.id !== saved.id);
      notes = [saved, ...notes];
      selectedId = null;
      status = "Restored";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function addFolder() {
    const name = window.prompt("Folder name");
    if (!name?.trim()) return;
    try {
      await createFolder(name, folderFilter);
      folders = await listFolders();
      status = "Folder created";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function saveTags(nextTags: string[]) {
    if (!selectedNote) return;
    try {
      const saved = await setNoteTags(selectedNote.id, nextTags);
      applySaved(saved);
      status = "Tags saved";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function addTag() {
    const name = tagInput.trim();
    if (!name || tags.includes(name)) {
      tagInput = "";
      return;
    }
    const nextTags = [...tags, name];
    tagInput = "";
    await saveTags(nextTags);
  }

  function removeTag(tag: string) {
    saveTags(tags.filter((item) => item !== tag));
  }

  function handleTagKey(event: KeyboardEvent) {
    if (event.key === "Enter") {
      event.preventDefault();
      addTag();
    }
  }

  async function lockCurrent() {
    if (!selectedNote) return;
    const password = window.prompt("Choose a password for this note");
    if (!password) return;
    try {
      const saved = await lockNote(selectedNote.id, password);
      notes = notes.map((note) => (note.id === saved.id ? saved : note));
      selectNote(saved);
      status = "Note locked";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function unlockCurrent() {
    if (!selectedNote || !unlockPassword) return;
    try {
      const decrypted = await unlockNote(selectedNote.id, unlockPassword);
      body = decrypted;
      unlockedPassword = unlockPassword;
      unlockPassword = "";
      unlocked = true;
      status = "Unlocked for editing";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  function handleUnlockKey(event: KeyboardEvent) {
    if (event.key === "Enter") unlockCurrent();
  }

  function parseBlocks(text: string): Block[] {
    return text.split("\n").map((line, index) => {
      const match = line.match(/^(\s*)- \[( |x)\]\s?(.*)$/);
      if (match) {
        return { kind: "check", text: match[3], checked: match[2] === "x", index };
      }
      return { kind: "text", text: line, checked: false, index };
    });
  }

  function toggleCheck(index: number) {
    const lines = body.split("\n");
    const match = lines[index]?.match(/^(\s*)- \[( |x)\] (.*)$/);
    if (!match) return;
    lines[index] = `${match[1]}- [${match[2] === "x" ? " " : "x"}] ${match[3]}`;
    body = lines.join("\n");
    saveNote();
  }

  function bulkPaste(event: ClipboardEvent) {
    if (!selectedNote || showTrash || (noteLocked && !unlocked) || !editorElement) return;
    const text = event.clipboardData?.getData("text") || "";
    const lines = text.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
    if (lines.length < 2 || !window.confirm("Convert pasted lines to checklist items?")) return;
    event.preventDefault();
    const checklist = lines
      .map((line) => `- [ ] ${line.replace(/^-\s*\[[ xX]\]\s*/, "")}`)
      .join("\n");
    const start = editorElement.selectionStart;
    const end = editorElement.selectionEnd;
    body = body.slice(0, start) + checklist + body.slice(end);
  }

  async function exportBackup() {
    try {
      const data = await exportData();
      const url = URL.createObjectURL(new Blob([data], { type: "application/json" }));
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = `uncapped-backup-${new Date().toISOString().slice(0, 10)}.json`;
      anchor.click();
      URL.revokeObjectURL(url);
      status = "Backup exported";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  async function importBackup(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    if (!window.confirm("Replace all current notes with this backup?")) return;
    try {
      await importData(await file.text());
      selectedId = null;
      await loadAll();
      status = "Backup imported";
    } catch (error) {
      status = errorMessage(error);
    }
  }

  function formatDate(value: string) {
    return new Date(value).toLocaleDateString(undefined, { month: "short", day: "numeric" });
  }
</script>

<svelte:window onkeydown={handleGlobalKey} />

{#if appLocked}
  <main class="lock-screen">
    <img class="pixel-logo" src="/logo.svg" alt="uncapped notes logo" />
    <h1>uncapped notes</h1>
    <p>Enter your app PIN to continue.</p>
    <input type="password" bind:value={appPin} onkeydown={handleAppUnlockKey} placeholder="App PIN" aria-label="App PIN" />
    <button class="save" onclick={unlockApp}>Unlock</button>
    {#if status}<p class="lock-status">{status}</p>{/if}
  </main>
{:else}
<main class="app-shell">
  <aside class="sidebar">
    <div class="brand">
      <button class="brand-logo-button" onclick={celebrateLogo} aria-label="uncapped notes logo">
        <img class="brand-mark" src="/logo.svg" alt="" />
      </button>
      <div><strong>uncapped</strong><small>personal notes</small></div>
    </div>

    <button class="new-note" onclick={newNote}><Icon name="plus" /> New note</button>

    <nav class="primary-nav" aria-label="Note views">
      <button class={!showTrash && !folderFilter && !tagFilter ? "active" : ""} onclick={showNotes}>
        <span>Notes</span><span class="count">{notes.length}</span>
      </button>
      <button class={showTrash ? "active" : ""} onclick={showTrashView}>
        <span>Trash</span><span class="count">{trash.length}</span>
      </button>
    </nav>

    <section class="sidebar-section">
      <h2>Folders <button onclick={addFolder} aria-label="Add folder">+</button></h2>
      <button class={folderFilter === null && !showTrash ? "active" : ""} onclick={() => setFolderFilter(null)}>All folders</button>
      {#each folders as folder (folder.id)}
        <button class={folderFilter === folder.id && !showTrash ? "active" : ""} onclick={() => setFolderFilter(folder.id)}>
          <Icon name="folder" />{folder.name}
        </button>
      {/each}
    </section>

    <section class="sidebar-section tags-section">
      <h2><Icon name="tag" /> Tags</h2>
      {#each allTags as tag (tag)}
        <button class={tagFilter === tag && !showTrash ? "active" : ""} onclick={() => setTagFilter(tag)}>#{tag}</button>
      {:else}
        <p class="muted">Tags appear here</p>
      {/each}
    </section>

    <div class="sidebar-footer">
      <button onclick={exportBackup}><Icon name="download" /> Export</button>
      <button onclick={() => fileInput?.click()}><Icon name="upload" /> Import</button>
      <button onclick={openSettings}>Settings</button>
      {#if appLockEnabled}<button onclick={lockApp}>Lock app</button>{/if}
    </div>
  </aside>

  <section class="note-list-pane">
    <header class="list-header">
      <div><p class="eyebrow">Library</p><h2>{listTitle}</h2></div>
      <span class="count">{visibleNotes.length}</span>
    </header>
    <input class="search" bind:value={search} placeholder="Search notes" aria-label="Search notes" />
    <div class="note-list">
      {#each visibleNotes as note (note.id)}
        <button class="note-card {selectedId === note.id ? 'selected' : ''}" onclick={() => selectNote(note)}>
          <div class="note-card-top">
            <strong>{note.title || "Untitled"}</strong>
            <span class="note-icons">
              {#if note.pinned}<Icon name="pin" />{/if}
              {#if note.locked}<Icon name="lock" />{/if}
            </span>
          </div>
          <p>{note.locked ? "Locked note" : note.body.replace(/\n/g, " ").slice(0, 90) || "No additional text"}</p>
          <time>{formatDate(note.modified_at)}</time>
        </button>
      {:else}
        <div class="empty-state">{loading ? "Loading notes…" : "No notes here."}</div>
      {/each}
    </div>
  </section>

  <section class="editor-pane">
    {#if selectedNote}
      <header class="editor-header">
        <div class="editor-actions">
          <button class={pinned ? "active" : ""} onclick={togglePin}><Icon name="pin" />{pinned ? "Pinned" : "Pin"}</button>
          {#if showTrash}
            <button onclick={restoreCurrent}><Icon name="restore" />Restore</button>
          {:else}
            {#if noteLocked}
              <span class="locked-badge"><Icon name="lock" />{unlocked ? "Unlocked" : "Locked"}</span>
            {:else}
              <button onclick={lockCurrent}><Icon name="lock" />Lock</button>
            {/if}
            <button class="danger" onclick={deleteCurrent}><Icon name="trash" />Trash</button>
          {/if}
        </div>
        <input class="title-input" bind:value={title} placeholder="Untitled" disabled={showTrash || (noteLocked && !unlocked)} />
        <div class="metadata">
          <select bind:value={folderId} disabled={showTrash || (noteLocked && !unlocked)} aria-label="Folder">
            <option value={null}>No folder</option>
            {#each folders as folder (folder.id)}<option value={folder.id}>{folder.name}</option>{/each}
          </select>
          <div class="tag-editor">
            {#each tags as tag (tag)}<button onclick={() => removeTag(tag)} disabled={showTrash || (noteLocked && !unlocked)}>#{tag} ×</button>{/each}
            <input bind:value={tagInput} onkeydown={handleTagKey} onblur={addTag} placeholder="Add tag" disabled={showTrash || (noteLocked && !unlocked)} />
          </div>
        </div>
      </header>

      {#if noteLocked && !unlocked}
        <div class="locked-panel">
          <Icon name="lock" />
          <h3>Locked note</h3>
          <p>Enter its password to decrypt this note.</p>
          <input type="password" bind:value={unlockPassword} onkeydown={handleUnlockKey} placeholder="Note password" />
          <button class="save" onclick={unlockCurrent}>Unlock</button>
        </div>
      {:else}
        <div class="editor-tabs">
          <button class={editorMode === "write" ? "active" : ""} onclick={() => (editorMode = "write")}>Write</button>
          <button class={editorMode === "preview" ? "active" : ""} onclick={() => (editorMode = "preview")}>Preview</button>
          <span>{body.length} chars</span>
        </div>
        {#if editorMode === "write"}
          <textarea bind:this={editorElement} bind:value={body} onpaste={bulkPaste} placeholder="Write Markdown…" disabled={showTrash}></textarea>
        {:else}
          <div class="markdown-preview">
            {#each parseBlocks(body) as block (block.index)}
              {#if block.kind === "check"}
                <label class={block.checked ? "checked" : ""}>
                  <input type="checkbox" checked={block.checked} onchange={() => toggleCheck(block.index)} disabled={showTrash} />
                  <span>{block.text}</span>
                </label>
              {:else}
                <p>{block.text || " "}</p>
              {/if}
            {/each}
          </div>
        {/if}
      {/if}

      <footer class="editor-footer">
        <button class="save" onclick={saveNote} disabled={showTrash || (noteLocked && !unlocked)}>Save note</button>
        <span class={status.toLowerCase().includes("could") || status.toLowerCase().includes("incorrect") ? "error" : ""}>{status}</span>
      </footer>
    {:else}
      <div class="editor-empty">
        <img class="pixel-logo" src="/logo.svg" alt="uncapped notes logo" />
        <h2>uncapped notes</h2>
        <p>Select a note or create a new one.</p>
        <button class="save" onclick={newNote}>New note</button>
      </div>
    {/if}
  </section>
</main>
{/if}

<input bind:this={fileInput} type="file" accept="application/json,.json" onchange={importBackup} hidden />

{#if settingsOpen && !appLocked}
  <div class="settings-backdrop">
    <div class="settings-panel" role="dialog" aria-modal="true" aria-labelledby="settings-title">
      <header class="settings-header">
        <h2 id="settings-title">Settings</h2>
        <button onclick={() => (settingsOpen = false)} aria-label="Close settings">×</button>
      </header>
      <label>WebDAV URL
        <input bind:value={syncUrl} placeholder="https://dav.example.com/notes" />
      </label>
      <div class="settings-row">
        <label>Username<input bind:value={syncUsername} autocomplete="username" /></label>
        <label>Password<input type="password" bind:value={syncPassword} autocomplete="current-password" /></label>
      </div>
      <div class="settings-actions">
        <button class="save" onclick={saveSyncSettings}>Save sync settings</button>
        <button onclick={runSync} disabled={syncing}>{syncing ? "Syncing…" : "Sync now"}</button>
      </div>
      <hr />
      <h3>App lock</h3>
      {#if appLockEnabled}
        <p>Lock now or disable with your current PIN.</p>
        <div class="settings-actions">
          <button onclick={lockApp}>Lock app now</button>
          <input type="password" bind:value={appPin} placeholder="Current PIN" />
          <button onclick={disableAppLock}>Disable</button>
        </div>
      {:else}
        <input type="password" bind:value={appPin} placeholder="New PIN (4+ digits)" />
        <button class="save" onclick={enableAppLock}>Enable app lock</button>
      {/if}
      <p class="muted">WebDAV credentials stay on this device. Note passwords are never stored.</p>
      {#if status}<p class="settings-status">{status}</p>{/if}
    </div>
  </div>
{/if}

{#if sparkVisible}
  <div class="toast spark-toast"><img src="/spark.svg" alt="" /> You found the spark.</div>
{:else if status && !selectedNote && !appLocked}
  <div class="toast">{status}</div>
{/if}
