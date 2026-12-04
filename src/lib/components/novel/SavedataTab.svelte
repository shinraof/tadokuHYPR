<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { open } from '@tauri-apps/plugin-dialog';
  import { revealItemInDir } from '@tauri-apps/plugin-opener';
  import { toast } from 'svelte-sonner';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import InfoNote from '$lib/components/InfoNote.svelte';
  import { runtimeStore } from '$lib/stores/runtime.svelte';
  import type {
    DetectedSavedataCandidate,
    GameSavedataConfig,
    Novel,
    SavedataFileGroup,
    SavedataFolder,
    SavedataMode,
  } from '$lib/types';

  type Props = {
    novel: Novel;
  };

  let { novel }: Props = $props();

  let draft = $state<GameSavedataConfig | null>(null);
  let saving = $state(false);
  let detecting = $state(false);
  let detectedCandidates = $state<DetectedSavedataCandidate[]>([]);
  let exclusionInputs = $state<Record<number, string>>({});
  let resetManifestDialog = $state(false);

  function cloneSavedata(src?: GameSavedataConfig): GameSavedataConfig {
    return {
      version: src?.version ?? 1,
      mode: src?.mode ?? 'folders',
      folders: (src?.folders ?? []).map((f) => ({
        path: f.path,
        excluded: [...f.excluded],
        source_id: f.source_id || 'primary',
      })),
      file_groups: (src?.file_groups ?? []).map((g) => ({
        root: g.root,
        files: [...g.files],
        source_id: g.source_id || 'primary',
      })),
      gdrive_enabled: src?.gdrive_enabled ?? false,
      gdrive_folder_name: src?.gdrive_folder_name ?? null,
    };
  }

  const effective = $derived(draft ?? cloneSavedata(novel.savedata));
  const dirty = $derived(draft !== null);
  const syncingThis = $derived(runtimeStore.syncingGameId === novel.id);
  const lastSync = $derived(runtimeStore.lastSyncByGame[novel.id] ?? null);

  function ensureDraft(): GameSavedataConfig {
    if (!draft) {
      draft = cloneSavedata(novel.savedata);
    }
    return draft;
  }

  function nextSourceId(existingIds: string[]): string {
    if (!existingIds.includes('primary')) return 'primary';
    let idx = 2;
    while (existingIds.includes(`source_${idx}`)) {
      idx += 1;
    }
    return `source_${idx}`;
  }

  function setMode(mode: SavedataMode) {
    const d = ensureDraft();
    d.mode = mode;
    draft = { ...d };
  }

  function toggleGdriveEnabled() {
    const d = ensureDraft();
    d.gdrive_enabled = !d.gdrive_enabled;
    draft = { ...d };
  }

  function setFolderNameOverride(val: string) {
    const d = ensureDraft();
    d.gdrive_folder_name = val.trim() ? val : null;
    draft = { ...d };
  }

  function addSaveFolder(initialPath = '') {
    const d = ensureDraft();
    const sid = nextSourceId(d.folders.map((f) => f.source_id));
    const entry: SavedataFolder = {
      path: initialPath,
      excluded: [],
      source_id: sid,
    };
    d.folders = [...d.folders, entry];
    draft = { ...d };
  }

  function removeSaveFolder(idx: number) {
    const d = ensureDraft();
    d.folders = d.folders.filter((_, i) => i !== idx);
    draft = { ...d };
  }

  function updateFolderField(
    idx: number,
    patch: Partial<Pick<SavedataFolder, 'source_id' | 'path'>>,
  ) {
    const d = ensureDraft();
    d.folders = d.folders.map((f, i) => (i === idx ? { ...f, ...patch } : f));
    draft = { ...d };
  }

  async function browseFolder(idx: number) {
    const selected = await open({
      multiple: false,
      directory: true,
      title: 'Select Savedata Folder',
    });
    if (typeof selected === 'string' && selected) {
      updateFolderField(idx, { path: selected });
    }
  }

  function addExclusion(idx: number) {
    const raw = (exclusionInputs[idx] ?? '').trim();
    if (!raw) return;
    const d = ensureDraft();
    const clean = raw.replaceAll('\\', '/').replace(/^\/+|\/+$/g, '');
    if (!clean) return;
    d.folders = d.folders.map((f, i) => {
      if (i !== idx) return f;
      if (f.excluded.includes(clean)) return f;
      return { ...f, excluded: [...f.excluded, clean] };
    });
    exclusionInputs = { ...exclusionInputs, [idx]: '' };
    draft = { ...d };
  }

  function removeExclusion(folderIdx: number, rel: string) {
    const d = ensureDraft();
    d.folders = d.folders.map((f, i) =>
      i === folderIdx
        ? { ...f, excluded: f.excluded.filter((item) => item !== rel) }
        : f,
    );
    draft = { ...d };
  }

  function addFileGroup() {
    const d = ensureDraft();
    const sid = nextSourceId(d.file_groups.map((g) => g.source_id));
    const entry: SavedataFileGroup = {
      root: '',
      files: [],
      source_id: sid,
    };
    d.file_groups = [...d.file_groups, entry];
    draft = { ...d };
  }

  function removeFileGroup(idx: number) {
    const d = ensureDraft();
    d.file_groups = d.file_groups.filter((_, i) => i !== idx);
    draft = { ...d };
  }

  function updateGroupField(
    idx: number,
    patch: Partial<Pick<SavedataFileGroup, 'source_id' | 'root'>>,
  ) {
    const d = ensureDraft();
    d.file_groups = d.file_groups.map((g, i) =>
      i === idx ? { ...g, ...patch } : g,
    );
    draft = { ...d };
  }

  async function browseGroupRoot(idx: number) {
    const selected = await open({
      multiple: false,
      directory: true,
      title: 'Select Root Directory for Save Files',
    });
    if (typeof selected === 'string' && selected) {
      updateGroupField(idx, { root: selected });
    }
  }

  async function pickGroupFiles(idx: number) {
    const d = ensureDraft();
    const group = d.file_groups[idx];
    const rootClean = group.root.trim().replaceAll('\\', '/').replace(/\/+$/, '');
    if (!rootClean) {
      toast.error('Select the root directory first.');
      return;
    }

    const picked = await open({
      multiple: true,
      directory: false,
      defaultPath: group.root,
      title: 'Pick Save Files Inside Root',
    });

    const list = Array.isArray(picked)
      ? picked
      : typeof picked === 'string' && picked
        ? [picked]
        : [];
    if (list.length === 0) return;

    const added: string[] = [];
    for (const full of list) {
      const norm = full.replaceAll('\\', '/');
      const prefix = `${rootClean}/`;
      if (!norm.toLowerCase().startsWith(prefix.toLowerCase())) {
        toast.error(`Skipped '${full}': must be inside ${group.root}`);
        continue;
      }
      const rel = norm.slice(prefix.length);
      if (rel && !group.files.includes(rel)) {
        added.push(rel);
      }
    }

    if (added.length > 0) {
      d.file_groups = d.file_groups.map((g, i) =>
        i === idx ? { ...g, files: [...g.files, ...added] } : g,
      );
      draft = { ...d };
    }
  }

  function removeGroupFile(groupIdx: number, rel: string) {
    const d = ensureDraft();
    d.file_groups = d.file_groups.map((g, i) =>
      i === groupIdx
        ? { ...g, files: g.files.filter((f) => f !== rel) }
        : g,
    );
    draft = { ...d };
  }

  async function runAutoDetect() {
    detecting = true;
    const found = await runtimeStore.autoDetectGameSavedata(novel.id);
    detecting = false;
    detectedCandidates = found;
    if (found.length === 0) {
      toast.info('No savedata folders matched automatically for this game.');
    }
  }

  function applyCandidate(candidate: DetectedSavedataCandidate) {
    const d = ensureDraft();
    d.mode = 'folders';
    if (d.folders.some((f) => f.path === candidate.path)) {
      toast.info('That folder is already configured.');
      return;
    }
    if (d.folders.length === 1 && !d.folders[0].path.trim()) {
      updateFolderField(0, { path: candidate.path });
    } else {
      addSaveFolder(candidate.path);
    }
  }

  async function openPrimarySaveFolder() {
    const target =
      effective.mode === 'folders'
        ? effective.folders[0]?.path
        : effective.file_groups[0]?.root;
    if (!target?.trim()) {
      toast.error('No savedata folder configured yet.');
      return;
    }
    try {
      await revealItemInDir(target);
    } catch (error) {
      toast.error(`Failed to open save folder: ${error}`);
    }
  }

  async function saveChanges() {
    saving = true;
    try {
      await runtimeStore.updateGameSavedataConfig(novel.id, effective);
      draft = null;
    } finally {
      saving = false;
    }
  }

  async function handleSyncNow() {
    if (dirty) {
      await saveChanges();
    }
    await runtimeStore.syncGameSavedataInteractive(novel.id, false);
  }
</script>

<div class="savedata-layout">
  <section class="card">
    <div class="card-header">
      <div>
        <h3>Google Drive Cloud Sync</h3>
        <p class="card-sub">
          Root folder: <code>{runtimeStore.gdriveAuth.root_folder}</code>
        </p>
      </div>

      <div class="status-badges">
        {#if !runtimeStore.savedataSettings.enabled}
          <button
            type="button"
            class="status-pill warn clickable"
            onclick={() => goto(resolve('/settings'))}
          >
            Global Sync Disabled · Open Settings
          </button>
        {:else if !runtimeStore.gdriveAuth.connected}
          <button
            type="button"
            class="status-pill warn clickable"
            onclick={() => goto(resolve('/settings'))}
          >
            Google Sign-In Required
          </button>
        {:else}
          <span class="status-pill ok">
            <i class="fa-solid fa-cloud"></i>
            {runtimeStore.gdriveAuth.account_email ?? 'Connected'}
          </span>
        {/if}
      </div>
    </div>

    <div class="switch-row">
      <button
        type="button"
        class="switch"
        class:active={effective.gdrive_enabled}
        aria-label="Enable Google Drive Sync for this game"
        onclick={toggleGdriveEnabled}
      >
        <span class="switch-thumb"></span>
      </button>
      <div class="switch-text">
        <span>Sync this game with Google Drive before launch &amp; after exit</span>
        {#if runtimeStore.savedataSettings.sync_all_by_default && !effective.gdrive_enabled}
          <small>
            Covered automatically by global "Sync all games by default" setting.
          </small>
        {/if}
      </div>
    </div>

    <div class="field-group">
      <label for="gdrive-folder-override">
        Google Drive Game Folder Override <span class="opt">(optional)</span>
      </label>
      <input
        id="gdrive-folder-override"
        type="text"
        value={effective.gdrive_folder_name ?? ''}
        placeholder={novel.title}
        oninput={(e) => setFolderNameOverride(e.currentTarget.value)}
      />
      <span class="hint">
        Leave empty to use <strong>{novel.title}</strong>, or enter an existing
        LVNM folder name to reuse existing cloud saves.
      </span>
    </div>

    <div class="toolbar-row">
      <button
        type="button"
        class="primary-btn"
        onclick={handleSyncNow}
        disabled={syncingThis ||
          !runtimeStore.savedataSettings.enabled ||
          !runtimeStore.gdriveAuth.connected}
      >
        <i
          class={syncingThis
            ? 'fa-solid fa-spinner fa-spin'
            : 'fa-solid fa-cloud-arrow-up'}
        ></i>
        {syncingThis ? 'Syncing…' : 'Sync Now'}
      </button>

      <button
        type="button"
        class="action-btn"
        onclick={runAutoDetect}
        disabled={detecting}
      >
        <i
          class={detecting
            ? 'fa-solid fa-spinner fa-spin'
            : 'fa-solid fa-wand-magic-sparkles'}
        ></i>
        Auto-Detect Saves
      </button>

      <button type="button" class="action-btn" onclick={openPrimarySaveFolder}>
        <i class="fa-solid fa-folder-open"></i>
        Open Folder
      </button>

      <button
        type="button"
        class="action-btn danger"
        onclick={() => (resetManifestDialog = true)}
      >
        <i class="fa-solid fa-rotate-left"></i>
        Reset Manifest
      </button>
    </div>

    {#if detectedCandidates.length > 0}
      <div class="candidates-box">
        <div class="candidates-title">Detected Save Locations (click to add)</div>
        {#each detectedCandidates as item (item.path)}
          <button
            type="button"
            class="candidate-btn"
            onclick={() => applyCandidate(item)}
          >
            <span class="cand-path">{item.path}</span>
            <span class="cand-meta">{item.reason} ({item.score}%)</span>
          </button>
        {/each}
      </div>
    {/if}

    {#if lastSync}
      <div class="sync-summary">
        <span>Last sync ({lastSync.synced_at}):</span>
        <span>{lastSync.uploaded.length} uploaded</span>
        <span>·</span>
        <span>{lastSync.downloaded.length} downloaded</span>
        <span>·</span>
        <span>{lastSync.skipped.length} unchanged</span>
        {#if lastSync.deferred_conflicts.length > 0}
          <span class="conflict-warn">
            · {lastSync.deferred_conflicts.length} conflict(s) pending
          </span>
        {/if}
      </div>
    {/if}
  </section>

  <section class="card">
    <div class="card-header">
      <div>
        <h3>Local Savedata Sources</h3>
        <p class="card-sub">
          Track whole folders (with exclusions) or specific files with multi-source
          IDs compatible with LVNM
        </p>
      </div>

      <div class="mode-toggle">
        <button
          type="button"
          class="mode-btn"
          class:active={effective.mode === 'folders'}
          onclick={() => setMode('folders')}
        >
          Folders
        </button>
        <button
          type="button"
          class="mode-btn"
          class:active={effective.mode === 'files'}
          onclick={() => setMode('files')}
        >
          Specific Files
        </button>
      </div>
    </div>

    {#if effective.mode === 'folders'}
      {#if effective.folders.length === 0}
        <InfoNote>
          No save folders configured yet. Click Auto-Detect Saves above or Add Save
          Folder below.
        </InfoNote>
      {:else}
        <div class="sources-list">
          {#each effective.folders as folder, idx (idx)}
            <div class="source-card">
              <div class="source-top">
                <div class="source-id-wrap">
                  <label for={`src-id-f-${idx}`}>Source ID</label>
                  <input
                    id={`src-id-f-${idx}`}
                    type="text"
                    value={folder.source_id}
                    placeholder="primary"
                    oninput={(e) =>
                      updateFolderField(idx, {
                        source_id: e.currentTarget.value,
                      })}
                  />
                </div>
                <button
                  type="button"
                  class="remove-btn"
                  onclick={() => removeSaveFolder(idx)}
                  title="Remove source"
                >
                  <i class="fa-regular fa-trash-can"></i>
                </button>
              </div>

              <div class="path-row">
                <input
                  type="text"
                  value={folder.path}
                  placeholder="/path/to/savedata"
                  oninput={(e) =>
                    updateFolderField(idx, { path: e.currentTarget.value })}
                />
                <button
                  type="button"
                  class="action-btn"
                  onclick={() => browseFolder(idx)}
                >
                  Browse…
                </button>
              </div>

              <div class="exclusions-block">
                <span class="excl-label">Excluded relative files:</span>
                {#if folder.excluded.length > 0}
                  <div class="chip-list">
                    {#each folder.excluded as rel (rel)}
                      <span class="chip">
                        {rel}
                        <button
                          type="button"
                          onclick={() => removeExclusion(idx, rel)}
                          aria-label={`Remove ${rel}`}
                        >
                          ×
                        </button>
                      </span>
                    {/each}
                  </div>
                {/if}
                <div class="excl-add-row">
                  <input
                    type="text"
                    placeholder="e.g. cache.tmp or sub/log.txt"
                    value={exclusionInputs[idx] ?? ''}
                    oninput={(e) =>
                      (exclusionInputs = {
                        ...exclusionInputs,
                        [idx]: e.currentTarget.value,
                      })}
                    onkeydown={(e) => e.key === 'Enter' && addExclusion(idx)}
                  />
                  <button
                    type="button"
                    class="action-btn"
                    onclick={() => addExclusion(idx)}
                  >
                    Exclude
                  </button>
                </div>
              </div>
            </div>
          {/each}
        </div>
      {/if}

      <button type="button" class="add-source-btn" onclick={() => addSaveFolder()}>
        <i class="fa-solid fa-plus"></i>
        Add Save Folder
      </button>
    {:else}
      {#if effective.file_groups.length === 0}
        <InfoNote>
          No specific file groups configured. Add a file group to pick individual
          save files relative to a folder.
        </InfoNote>
      {:else}
        <div class="sources-list">
          {#each effective.file_groups as group, idx (idx)}
            <div class="source-card">
              <div class="source-top">
                <div class="source-id-wrap">
                  <label for={`src-id-g-${idx}`}>Source ID</label>
                  <input
                    id={`src-id-g-${idx}`}
                    type="text"
                    value={group.source_id}
                    placeholder="primary"
                    oninput={(e) =>
                      updateGroupField(idx, {
                        source_id: e.currentTarget.value,
                      })}
                  />
                </div>
                <button
                  type="button"
                  class="remove-btn"
                  onclick={() => removeFileGroup(idx)}
                  title="Remove file group"
                >
                  <i class="fa-regular fa-trash-can"></i>
                </button>
              </div>

              <div class="path-row">
                <input
                  type="text"
                  value={group.root}
                  placeholder="Root folder containing save files"
                  oninput={(e) =>
                    updateGroupField(idx, { root: e.currentTarget.value })}
                />
                <button
                  type="button"
                  class="action-btn"
                  onclick={() => browseGroupRoot(idx)}
                >
                  Browse Root…
                </button>
              </div>

              <div class="exclusions-block">
                <div class="files-header">
                  <span class="excl-label">
                    Tracked files ({group.files.length})
                  </span>
                  <button
                    type="button"
                    class="action-btn"
                    onclick={() => pickGroupFiles(idx)}
                  >
                    <i class="fa-solid fa-plus"></i>
                    Pick Files…
                  </button>
                </div>
                {#if group.files.length > 0}
                  <div class="chip-list">
                    {#each group.files as rel (rel)}
                      <span class="chip">
                        {rel}
                        <button
                          type="button"
                          onclick={() => removeGroupFile(idx, rel)}
                          aria-label={`Remove ${rel}`}
                        >
                          ×
                        </button>
                      </span>
                    {/each}
                  </div>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}

      <button type="button" class="add-source-btn" onclick={addFileGroup}>
        <i class="fa-solid fa-plus"></i>
        Add File Group
      </button>
    {/if}

    <div class="save-bar">
      {#if dirty}
        <button
          type="button"
          class="action-btn"
          onclick={() => (draft = null)}
        >
          Discard Changes
        </button>
      {/if}
      <button
        type="button"
        class="primary-btn"
        onclick={saveChanges}
        disabled={saving || !dirty}
      >
        <i class="fa-solid fa-floppy-disk"></i>
        {saving ? 'Saving…' : 'Save Savedata Config'}
      </button>
    </div>
  </section>
</div>

<ConfirmDialog
  bind:isOpen={resetManifestDialog}
  title="Reset Sync Manifest"
  isDanger
  confirmText="Reset"
  onConfirm={() => runtimeStore.resetGameSyncManifest(novel.id)}
  message={`Reset the Google Drive sync manifest for <i class="danger-highlight">${novel.title}</i>? Next sync will treat existing files on both sides without history (safer if you reorganized folders).`}
/>

<style>
  .savedata-layout {
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
  }

  .card {
    background: var(--accent);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: var(--big-radius);
    padding: 1.25rem 1.5rem;
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .card-header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 1rem;
    flex-wrap: wrap;
    padding-bottom: 0.75rem;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
  }

  .card-header h3 {
    margin: 0;
    font-size: 1.1rem;
    color: var(--main-text);
  }

  .card-sub {
    margin: 0.2rem 0 0;
    font-size: 0.84rem;
    color: var(--secondary-text);
  }

  .status-badges {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .status-pill {
    font-size: 12px;
    font-weight: 600;
    padding: 0.3rem 0.65rem;
    border-radius: 999px;
    border: 1px solid transparent;
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
  }

  .status-pill.ok {
    background: rgba(158, 206, 106, 0.14);
    color: #9ece6a;
    border-color: rgba(158, 206, 106, 0.3);
  }

  .status-pill.warn {
    background: rgba(224, 175, 104, 0.14);
    color: #e0af68;
    border-color: rgba(224, 175, 104, 0.3);
  }

  .status-pill.clickable {
    cursor: pointer;
  }

  .switch-row {
    display: flex;
    align-items: center;
    gap: 0.85rem;
  }

  .switch-text {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
    font-size: 0.9rem;
    color: var(--main-text);
  }

  .switch-text small {
    color: var(--secondary-text);
    font-size: 0.78rem;
  }

  .switch {
    position: relative;
    width: 44px;
    height: 24px;
    border-radius: 999px;
    border: 0;
    background: rgba(255, 255, 255, 0.16);
    cursor: pointer;
    padding: 2px;
    transition: background-color 0.2s ease;
    flex-shrink: 0;
  }

  .switch.active {
    background: var(--primary);
  }

  .switch-thumb {
    display: block;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    background: #fff;
    transition: transform 0.2s ease;
  }

  .switch.active .switch-thumb {
    transform: translateX(20px);
  }

  .field-group {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .field-group label {
    font-size: 0.84rem;
    color: var(--secondary-text);
  }

  .opt {
    opacity: 0.65;
  }

  .field-group input,
  .path-row input,
  .excl-add-row input,
  .source-id-wrap input {
    background: var(--main-background);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: var(--small-radius);
    color: var(--main-text);
    padding: 0.5rem 0.7rem;
    font-size: 0.88rem;
    font-family: inherit;
    box-sizing: border-box;
  }

  .field-group input:focus,
  .path-row input:focus,
  .excl-add-row input:focus,
  .source-id-wrap input:focus {
    outline: none;
    border-color: var(--primary);
  }

  .hint {
    font-size: 0.78rem;
    color: var(--secondary-text);
  }

  .toolbar-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.6rem;
  }

  .primary-btn {
    border: 0;
    background: var(--primary);
    color: #fff;
    border-radius: var(--small-radius);
    padding: 0.52rem 0.95rem;
    font-size: 0.86rem;
    font-weight: 600;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
  }

  .primary-btn:hover:not(:disabled) {
    filter: brightness(1.08);
  }

  .primary-btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .action-btn {
    border: 1px solid rgba(255, 255, 255, 0.12);
    background: rgba(255, 255, 255, 0.05);
    color: var(--main-text);
    border-radius: var(--small-radius);
    padding: 0.48rem 0.8rem;
    font-size: 0.84rem;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
  }

  .action-btn:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.1);
  }

  .action-btn.danger {
    color: #f7768e;
    border-color: rgba(247, 118, 142, 0.25);
  }

  .candidates-box {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    padding: 0.75rem;
    border-radius: var(--small-radius);
    background: color-mix(in srgb, var(--main-background), transparent 35%);
  }

  .candidates-title {
    font-size: 12px;
    font-weight: 600;
    color: var(--secondary-text);
  }

  .candidate-btn {
    text-align: left;
    border: 1px solid rgba(255, 255, 255, 0.08);
    background: var(--main-background);
    color: var(--main-text);
    border-radius: var(--small-radius);
    padding: 0.5rem 0.7rem;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }

  .candidate-btn:hover {
    border-color: var(--primary);
  }

  .cand-path {
    font-family: monospace;
    font-size: 12px;
    word-break: break-all;
  }

  .cand-meta {
    font-size: 11px;
    color: var(--secondary-text);
  }

  .sync-summary {
    display: flex;
    flex-wrap: wrap;
    gap: 0.45rem;
    font-size: 12px;
    color: var(--secondary-text);
  }

  .conflict-warn {
    color: #e0af68;
    font-weight: 600;
  }

  .mode-toggle {
    display: flex;
    border-radius: var(--small-radius);
    overflow: hidden;
    border: 1px solid rgba(255, 255, 255, 0.1);
  }

  .mode-btn {
    border: 0;
    background: var(--main-background);
    color: var(--secondary-text);
    padding: 0.4rem 0.75rem;
    font-size: 0.82rem;
    cursor: pointer;
  }

  .mode-btn.active {
    background: var(--primary);
    color: #fff;
  }

  .sources-list {
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
  }

  .source-card {
    background: color-mix(in srgb, var(--main-background), transparent 20%);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: var(--small-radius);
    padding: 0.9rem;
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
  }

  .source-top {
    display: flex;
    justify-content: space-between;
    align-items: flex-end;
    gap: 0.75rem;
  }

  .source-id-wrap {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    width: 190px;
  }

  .source-id-wrap label {
    font-size: 11px;
    color: var(--secondary-text);
  }

  .remove-btn {
    border: 1px solid rgba(247, 118, 142, 0.25);
    background: transparent;
    color: #f7768e;
    border-radius: var(--small-radius);
    padding: 0.4rem 0.6rem;
    cursor: pointer;
  }

  .path-row,
  .excl-add-row {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .path-row input,
  .excl-add-row input {
    flex: 1;
  }

  .exclusions-block {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .files-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }

  .excl-label {
    font-size: 12px;
    color: var(--secondary-text);
  }

  .chip-list {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
  }

  .chip {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    font-family: monospace;
    font-size: 11px;
    padding: 0.2rem 0.5rem;
    border-radius: var(--small-radius);
    background: var(--accent);
    border: 1px solid rgba(255, 255, 255, 0.1);
  }

  .chip button {
    border: 0;
    background: transparent;
    color: var(--secondary-text);
    cursor: pointer;
    padding: 0;
    font-size: 13px;
  }

  .add-source-btn {
    border: 1px dashed rgba(255, 255, 255, 0.2);
    background: transparent;
    color: var(--main-text);
    border-radius: var(--small-radius);
    padding: 0.55rem;
    font-size: 0.86rem;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 0.45rem;
  }

  .add-source-btn:hover {
    border-color: var(--primary);
    color: var(--primary);
  }

  .save-bar {
    display: flex;
    justify-content: flex-end;
    gap: 0.6rem;
    padding-top: 0.5rem;
    border-top: 1px solid rgba(255, 255, 255, 0.08);
  }
</style>
