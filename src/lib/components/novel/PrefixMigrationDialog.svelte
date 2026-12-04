<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import { toast } from 'svelte-sonner';
  import CloseIcon from '$lib/components/CloseIcon.svelte';
  import InfoNote from '$lib/components/InfoNote.svelte';
  import * as runtimeService from '$lib/services/runtime.service';
  import { gamesStore } from '$lib/stores/games.svelte';
  import { runtimeStore } from '$lib/stores/runtime.svelte';
  import type {
    DetectedRegistryKey,
    Novel,
    PrefixMigrationResult,
  } from '$lib/types';

  type Props = {
    isOpen: boolean;
    novel: Novel;
    initialSourcePrefix?: string;
    initialTargetPrefix?: string;
    onMigrated?: () => void;
  };

  let {
    isOpen = $bindable(),
    novel,
    initialSourcePrefix = '',
    initialTargetPrefix = '',
    onMigrated,
  }: Props = $props();

  let sourceOverride = $state<string | null>(null);
  let targetOverride = $state<string | null>(null);
  let registryOverride = $state<string | null>(null);
  let copyRegistry = $state(true);
  let copySavedata = $state(true);
  let updateGameTarget = $state(true);
  let extraFolders = $state<string[]>([]);
  let detecting = $state(false);
  let detectedKeys = $state<DetectedRegistryKey[]>([]);
  let running = $state(false);
  let migrationResult = $state<PrefixMigrationResult | null>(null);

  const assignedPrefix = $derived(
    novel.launch_config?.target?.type === 'prefix'
      ? novel.launch_config.target.value
      : '',
  );

  const sourcePrefix = $derived.by(() => {
    if (sourceOverride !== null) return sourceOverride;
    if (initialSourcePrefix) return initialSourcePrefix;
    if (assignedPrefix) return assignedPrefix;
    return runtimeStore.prefixes[0]?.name ?? '';
  });

  const targetPrefix = $derived.by(() => {
    if (targetOverride !== null) return targetOverride;
    if (initialTargetPrefix && initialTargetPrefix !== sourcePrefix) {
      return initialTargetPrefix;
    }
    const alt = runtimeStore.prefixes.find((p) => p.name !== sourcePrefix);
    return alt?.name ?? '';
  });

  const registryKey = $derived(
    registryOverride ?? novel.launch_config?.registry_key ?? '',
  );

  const sourcePrefixObj = $derived(
    runtimeStore.prefixes.find((p) => p.name === sourcePrefix) ?? null,
  );

  const configuredSavedataCount = $derived.by(() => {
    const folders = novel.savedata?.folders?.length ?? 0;
    const groups = novel.savedata?.file_groups?.length ?? 0;
    return folders + groups;
  });

  function closeModal() {
    if (running) return;
    isOpen = false;
    sourceOverride = null;
    targetOverride = null;
    registryOverride = null;
    extraFolders = [];
    detectedKeys = [];
    migrationResult = null;
  }

  function handleBackdropClick(e: MouseEvent) {
    if ((e.target as HTMLElement)?.classList.contains('migration-backdrop')) {
      closeModal();
    }
  }

  async function detectRegistryKeys() {
    if (!sourcePrefix) {
      toast.error('Select a source prefix first.');
      return;
    }
    detecting = true;
    try {
      detectedKeys = await runtimeService.detectGameRegistryKeys(
        novel.id,
        sourcePrefix,
      );
      if (detectedKeys.length === 0) {
        toast.info(`No matching registry keys found inside '${sourcePrefix}'.`);
      } else if (!registryKey.trim()) {
        registryOverride = detectedKeys[0].key_path;
      }
    } catch (error) {
      console.error('Failed to auto-detect registry keys:', error);
      toast.error(`Registry detection failed: ${error}`);
    } finally {
      detecting = false;
    }
  }

  async function addExtraFolder() {
    const selected = await open({
      multiple: false,
      directory: true,
      defaultPath: sourcePrefixObj?.path || undefined,
      title: 'Select Savedata Folder Inside Source Prefix',
    });
    if (typeof selected === 'string' && selected) {
      if (!extraFolders.includes(selected)) {
        extraFolders = [...extraFolders, selected];
      }
    }
  }

  function removeExtraFolder(path: string) {
    extraFolders = extraFolders.filter((p) => p !== path);
  }

  async function runMigration() {
    if (!sourcePrefix || !targetPrefix) {
      toast.error('Select both source and target prefixes.');
      return;
    }
    if (sourcePrefix === targetPrefix) {
      toast.error('Source and target prefixes must be different.');
      return;
    }
    if (!copyRegistry && !copySavedata) {
      toast.error('Enable Registry Key copy, Savedata copy, or both.');
      return;
    }

    running = true;
    migrationResult = null;
    try {
      const res = await runtimeService.migrateGameBetweenPrefixes({
        game_id: novel.id,
        source_prefix: sourcePrefix,
        target_prefix: targetPrefix,
        copy_registry: copyRegistry,
        registry_key: registryKey.trim() || null,
        copy_savedata: copySavedata,
        extra_savedata_paths: extraFolders,
        update_game_target: updateGameTarget,
      });
      migrationResult = res;
      if (updateGameTarget) {
        await Promise.all([
          gamesStore.refresh(),
          runtimeStore.refreshPrefixes(),
        ]);
        onMigrated?.();
      }
      toast.success(
        `Copied ${res.files_copied} file(s)${res.registry_copied ? ' and registry subtree' : ''} to '${targetPrefix}'`,
      );
    } catch (error) {
      console.error('Prefix migration failed:', error);
      toast.error(`Migration failed: ${error}`);
    } finally {
      running = false;
    }
  }
</script>

{#if isOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="migration-backdrop" onmousedown={handleBackdropClick}>
    <div class="migration-modal">
      <header class="modal-header">
        <div class="header-title">
          <h3>Copy Savedata &amp; Registry Between Prefixes</h3>
          <span class="subtitle">{novel.title}</span>
        </div>
        <button
          type="button"
          class="close-btn"
          onclick={closeModal}
          disabled={running}
          aria-label="Close modal"
        >
          <CloseIcon style="font-size: 20px;" />
        </button>
      </header>

      <div class="modal-body">
        {#if runtimeStore.prefixes.length < 2}
          <InfoNote>
            You need at least two Wine/Proton prefixes to copy savedata or registry keys between them.
          </InfoNote>
        {:else}
          <div class="prefix-pair">
            <div class="field-group">
              <label for="mig-source">Source Prefix</label>
              <select
                id="mig-source"
                value={sourcePrefix}
                onchange={(e) => {
                  sourceOverride = e.currentTarget.value;
                  detectedKeys = [];
                  migrationResult = null;
                }}
                disabled={running}
              >
                {#each runtimeStore.prefixes as p (p.name)}
                  <option value={p.name}>
                    {p.name} ({p.runner_type === 'proton' ? 'Proton' : 'Wine'})
                  </option>
                {/each}
              </select>
            </div>

            <div class="arrow-col" aria-hidden="true">
              <i class="fa-solid fa-arrow-right"></i>
            </div>

            <div class="field-group">
              <label for="mig-target">Target Prefix</label>
              <select
                id="mig-target"
                value={targetPrefix}
                onchange={(e) => {
                  targetOverride = e.currentTarget.value;
                  migrationResult = null;
                }}
                disabled={running}
              >
                {#each runtimeStore.prefixes as p (p.name)}
                  <option value={p.name} disabled={p.name === sourcePrefix}>
                    {p.name} ({p.runner_type === 'proton' ? 'Proton' : 'Wine'})
                  </option>
                {/each}
              </select>
            </div>
          </div>

          <div class="option-card">
            <label class="checkbox-row">
              <input
                type="checkbox"
                bind:checked={copyRegistry}
                disabled={running}
              />
              <span>Copy Windows Registry Subtree</span>
            </label>

            {#if copyRegistry}
              <div class="reg-input-row">
                <input
                  type="text"
                  value={registryKey}
                  placeholder="HKCU\\Software\\Vendor\\Game"
                  oninput={(e) => (registryOverride = e.currentTarget.value)}
                  disabled={running}
                />
                <button
                  type="button"
                  class="btn secondary"
                  onclick={detectRegistryKeys}
                  disabled={running || detecting || !sourcePrefix}
                >
                  <i
                    class={detecting
                      ? 'fa-solid fa-spinner fa-spin'
                      : 'fa-solid fa-wand-magic-sparkles'}
                  ></i>
                  {detecting ? 'Scanning...' : 'Auto-Detect'}
                </button>
              </div>

              {#if detectedKeys.length > 0}
                <div class="detected-list">
                  {#each detectedKeys as item (item.key_path)}
                    <button
                      type="button"
                      class="detected-pill"
                      class:active={registryKey === item.key_path}
                      onclick={() => (registryOverride = item.key_path)}
                    >
                      <span class="pill-path">{item.key_path}</span>
                      <span class="pill-meta">
                        {item.score} pts · {item.reason}
                      </span>
                    </button>
                  {/each}
                </div>
              {/if}
            {/if}
          </div>

          <div class="option-card">
            <label class="checkbox-row">
              <input
                type="checkbox"
                bind:checked={copySavedata}
                disabled={running}
              />
              <span>Copy Prefix-Local Savedata</span>
            </label>

            {#if copySavedata}
              <p class="hint">
                Configured game savedata entries:
                <strong>{configuredSavedataCount}</strong>
                (paths outside the source prefix, such as the game install folder,
                are skipped automatically).
              </p>

              <div class="extra-actions">
                <button
                  type="button"
                  class="btn secondary"
                  onclick={addExtraFolder}
                  disabled={running}
                >
                  <i class="fa-solid fa-folder-plus"></i>
                  Add Folder Inside Source Prefix...
                </button>
              </div>

              {#if extraFolders.length > 0}
                <div class="extra-list">
                  {#each extraFolders as folder (folder)}
                    <div class="extra-chip">
                      <span title={folder}>{folder}</span>
                      <button
                        type="button"
                        class="chip-remove"
                        onclick={() => removeExtraFolder(folder)}
                        aria-label="Remove folder"
                        disabled={running}
                      >
                        <i class="fa-solid fa-xmark"></i>
                      </button>
                    </div>
                  {/each}
                </div>
              {/if}
            {/if}
          </div>

          <label class="checkbox-row">
            <input
              type="checkbox"
              bind:checked={updateGameTarget}
              disabled={running}
            />
            <span>Switch game's assigned prefix to '{targetPrefix}' after copying</span>
          </label>

          {#if migrationResult}
            <div class="result-box">
              <div class="result-stats">
                <span>
                  <i class="fa-solid fa-file-export"></i>
                  {migrationResult.files_copied} file(s) copied
                </span>
                <span>
                  <i class="fa-solid fa-database"></i>
                  Registry: {migrationResult.registry_copied ? 'Imported' : 'Not copied'}
                </span>
              </div>
              {#if migrationResult.dirs_mapped.length > 0}
                <ul class="result-list">
                  {#each migrationResult.dirs_mapped as mapping (mapping)}
                    <li>{mapping}</li>
                  {/each}
                </ul>
              {/if}
              {#if migrationResult.warnings.length > 0}
                <ul class="warning-list">
                  {#each migrationResult.warnings as warning (warning)}
                    <li>
                      <i class="fa-solid fa-triangle-exclamation"></i>
                      {warning}
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>
          {/if}
        {/if}
      </div>

      <footer class="modal-footer">
        <button
          type="button"
          class="btn secondary"
          onclick={closeModal}
          disabled={running}
        >
          Close
        </button>
        {#if runtimeStore.prefixes.length >= 2}
          <button
            type="button"
            class="btn primary"
            onclick={runMigration}
            disabled={running ||
              !sourcePrefix ||
              !targetPrefix ||
              sourcePrefix === targetPrefix ||
              (!copyRegistry && !copySavedata)}
          >
            <i
              class={running
                ? 'fa-solid fa-spinner fa-spin'
                : 'fa-solid fa-clone'}
            ></i>
            {running ? 'Copying...' : 'Copy to Target Prefix'}
          </button>
        {/if}
      </footer>
    </div>
  </div>
{/if}

<style>
  .migration-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1000;
    background: rgba(0, 0, 0, 0.7);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 1.5rem;
  }

  .migration-modal {
    width: 100%;
    max-width: 600px;
    max-height: 85vh;
    overflow-y: auto;
    background: var(--main-background);
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: var(--big-radius);
    box-shadow: 0 18px 48px rgba(0, 0, 0, 0.45);
    display: flex;
    flex-direction: column;
  }

  .modal-header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 1rem;
    padding: 1.15rem 1.4rem;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
  }

  .header-title h3 {
    margin: 0;
    font-size: 1.1rem;
    color: var(--main-text);
  }

  .subtitle {
    font-size: 0.82rem;
    color: var(--secondary-text);
    opacity: 0.8;
  }

  .close-btn {
    background: transparent;
    border: none;
    color: var(--secondary-text);
    cursor: pointer;
    padding: 0.25rem;
    border-radius: 6px;
  }

  .close-btn:hover:not(:disabled) {
    color: var(--main-text);
  }

  .modal-body {
    padding: 1.25rem 1.4rem;
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .prefix-pair {
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    gap: 0.75rem;
    align-items: end;
  }

  .arrow-col {
    padding-bottom: 0.65rem;
    color: var(--primary);
    font-size: 0.95rem;
  }

  .field-group {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .field-group label {
    font-size: 0.82rem;
    font-weight: 600;
    color: var(--secondary-text);
  }

  .field-group select,
  .reg-input-row input {
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: var(--small-radius);
    color: var(--main-text);
    padding: 0.5rem 0.65rem;
    font-size: 0.86rem;
  }

  .field-group select option {
    background: var(--accent);
    color: var(--main-text);
  }

  .option-card {
    background: var(--accent);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: var(--small-radius);
    padding: 0.85rem 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .checkbox-row {
    display: flex;
    align-items: center;
    gap: 0.55rem;
    font-size: 0.9rem;
    font-weight: 600;
    color: var(--main-text);
    cursor: pointer;
  }

  .reg-input-row {
    display: flex;
    gap: 0.5rem;
  }

  .reg-input-row input {
    flex: 1;
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
  }

  .detected-list {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    max-height: 160px;
    overflow-y: auto;
  }

  .detected-pill {
    text-align: left;
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: 6px;
    padding: 0.45rem 0.65rem;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
    color: var(--main-text);
  }

  .detected-pill.active,
  .detected-pill:hover {
    border-color: var(--primary);
    background: color-mix(in srgb, var(--primary) 12%, transparent);
  }

  .pill-path {
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
    font-size: 0.78rem;
    word-break: break-all;
  }

  .pill-meta {
    font-size: 0.72rem;
    color: var(--secondary-text);
    opacity: 0.85;
  }

  .hint {
    margin: 0;
    font-size: 0.8rem;
    color: var(--secondary-text);
    line-height: 1.4;
  }

  .extra-list {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .extra-chip {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: 6px;
    padding: 0.35rem 0.6rem;
    font-size: 0.78rem;
    color: var(--main-text);
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
  }

  .extra-chip span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .chip-remove {
    background: transparent;
    border: none;
    color: var(--secondary-text);
    cursor: pointer;
    padding: 0.1rem 0.25rem;
  }

  .chip-remove:hover {
    color: #f7768e;
  }

  .result-box {
    background: rgba(158, 206, 106, 0.08);
    border: 1px solid rgba(158, 206, 106, 0.3);
    border-radius: var(--small-radius);
    padding: 0.75rem 0.9rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    font-size: 0.82rem;
    color: var(--main-text);
  }

  .result-stats {
    display: flex;
    gap: 1.25rem;
    font-weight: 600;
  }

  .result-stats i {
    margin-right: 0.35rem;
    color: #9ece6a;
  }

  .result-list,
  .warning-list {
    margin: 0;
    padding-left: 1.1rem;
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
    font-size: 0.76rem;
    color: var(--secondary-text);
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
    word-break: break-all;
  }

  .warning-list {
    list-style: none;
    padding-left: 0;
    color: #e0af68;
    font-family: inherit;
  }

  .warning-list i {
    margin-right: 0.35rem;
  }

  .modal-footer {
    display: flex;
    justify-content: flex-end;
    gap: 0.75rem;
    padding: 1rem 1.4rem;
    border-top: 1px solid rgba(255, 255, 255, 0.08);
  }

  .btn {
    border: none;
    border-radius: var(--small-radius);
    padding: 0.5rem 0.95rem;
    font-size: 0.85rem;
    font-weight: 600;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    white-space: nowrap;
  }

  .btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .btn.primary {
    background: var(--primary);
    color: #fff;
  }

  .btn.secondary {
    background: rgba(255, 255, 255, 0.07);
    border: 1px solid rgba(255, 255, 255, 0.14);
    color: var(--main-text);
  }

  @media (max-width: 560px) {
    .prefix-pair {
      grid-template-columns: 1fr;
    }
    .arrow-col {
      display: none;
    }
  }
</style>
