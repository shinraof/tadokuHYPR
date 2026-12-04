<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import { toast } from 'svelte-sonner';
  import Dialog from '$lib/components/Dialog.svelte';
  import InfoNote from '$lib/components/InfoNote.svelte';
  import { runtimeStore } from '$lib/stores/runtime.svelte';
  import type { ConfigImportPreview, RunnerSource } from '$lib/types';

  type Props = {
    isOpen: boolean;
    onClose: () => void;
  };

  let { isOpen, onClose }: Props = $props();

  const SOURCE_LABELS: Record<RunnerSource, string> = {
    proton_ge: 'Proton-GE',
    proton_salkim: 'Proton-Salkim',
    proton_cachyos: 'Proton-CachyOS',
    wine_kron4ek: 'Wine (Kron4ek)',
  };

  let filePath = $state('');
  let inspecting = $state(false);
  let preview = $state<ConfigImportPreview | null>(null);
  let prefixNameOverride = $state('');
  let runnerPathOverride = $state('');
  let importing = $state(false);

  const nameConflict = $derived.by(() => {
    const trimmed = prefixNameOverride.trim();
    if (!trimmed) return false;
    return runtimeStore.prefixes.some((p) => p.name === trimmed);
  });

  async function selectPrefixJson() {
    const picked = await open({
      multiple: false,
      directory: false,
      title: 'Select Prefix or Game Config JSON',
      filters: [
        { name: 'JSON Config', extensions: ['json'] },
        { name: 'All Files', extensions: ['*'] },
      ],
    });
    if (typeof picked !== 'string' || !picked) return;

    filePath = picked;
    inspecting = true;
    const res = await runtimeStore.inspectConfigFile(picked);
    inspecting = false;
    preview = res;

    if (res?.prefix) {
      prefixNameOverride = res.prefix.name;
      runnerPathOverride = '';
    }
  }

  async function handleImport() {
    if (!preview?.prefix || !filePath) {
      toast.error('Please select a JSON config containing a prefix section.');
      return;
    }

    const trimmedName = prefixNameOverride.trim();
    if (!trimmedName) {
      toast.error('Prefix name cannot be empty.');
      return;
    }
    if (nameConflict) {
      toast.error(`A prefix named '${trimmedName}' already exists.`);
      return;
    }

    if (
      preview.prefix_status.status === 'will_create' &&
      preview.prefix_status.runner_status.status === 'unresolvable' &&
      !runnerPathOverride.trim()
    ) {
      toast.error('Select an installed runner override to import this prefix.');
      return;
    }

    importing = true;
    const req = {
      file_path: filePath,
      prefix_name_override: trimmedName,
      runner_path_override: runnerPathOverride.trim() || null,
    };
    onClose();
    await runtimeStore.importPrefixConfig(req);
    importing = false;
  }
</script>

<Dialog show={isOpen} close={onClose}>
  {#snippet header()}
    Import Prefix Config
  {/snippet}

  <div class="import-prefix-body">
    <button
      type="button"
      class="pick-btn"
      onclick={selectPrefixJson}
      disabled={inspecting || importing}
    >
      <i class={inspecting ? 'fa-solid fa-spinner fa-spin' : 'fa-solid fa-file-import'}></i>
      {filePath ? 'Change Config JSON…' : 'Select Prefix or Game JSON…'}
    </button>

    {#if filePath}
      <div class="selected-path" title={filePath}>
        <i class="fa-regular fa-file-lines"></i>
        <span>{filePath}</span>
      </div>
    {/if}

    {#if preview && !preview.prefix}
      <InfoNote>
        The selected JSON config does not contain a Wine/Proton prefix block.
      </InfoNote>
    {:else if preview && preview.prefix}
      <div class="spec-card">
        <div class="spec-title">Prefix Specifications</div>
        <div class="pill-list">
          <span class="pill accent">
            {preview.prefix.runner_type === 'proton' ? 'Proton' : 'Wine'} ({preview.prefix.arch})
          </span>
          {#if preview.prefix.runner}
            <span class="pill">Runner: {preview.prefix.runner}</span>
          {/if}
          {#each preview.prefix.codecs as codec (codec)}
            <span class="pill">{codec}</span>
          {/each}
          {#each preview.prefix.winetricks as trick (trick)}
            <span class="pill">{trick}</span>
          {/each}
          {#if preview.prefix.dxvk_installed}
            <span class="pill">DXVK</span>
          {/if}
          {#if preview.prefix.fonts_linked}
            <span class="pill">Fonts</span>
          {/if}
          {#if preview.prefix.dpi_scaled}
            <span class="pill">HiDPI</span>
          {/if}
          {#if preview.prefix.wayland_driver}
            <span class="pill">Wayland</span>
          {/if}
        </div>
      </div>

      <div class="field-group">
        <label for="imp-pref-name">Target Prefix Name</label>
        <input
          id="imp-pref-name"
          type="text"
          bind:value={prefixNameOverride}
          placeholder="Enter prefix name"
        />
        {#if nameConflict}
          <span class="field-error">
            Prefix '{prefixNameOverride.trim()}' already exists. Choose a different name.
          </span>
        {/if}
      </div>

      {#if preview.prefix_status.status === 'will_create'}
        {@const rs = preview.prefix_status.runner_status}
        {#if rs.status === 'installed'}
          <div class="status-banner ok">
            <i class="fa-solid fa-circle-check"></i>
            <span>Runner '{rs.runner_name}' is already installed locally.</span>
          </div>
        {:else if rs.status === 'downloadable'}
          <div class="status-banner info">
            <i class="fa-solid fa-cloud-arrow-down"></i>
            <span>
              Will auto-download <strong>{rs.runner_name}</strong> from
              {SOURCE_LABELS[rs.source]}
            </span>
          </div>
        {:else}
          <div class="status-banner warn">
            <i class="fa-solid fa-triangle-exclamation"></i>
            <span>{rs.reason}</span>
          </div>
        {/if}

        {#if preview.prefix_status.fonts_warning}
          <span class="field-warn">{preview.prefix_status.fonts_warning}</span>
        {/if}

        <div class="field-group">
          <label for="imp-pref-runner">Runner Override (optional)</label>
          <select id="imp-pref-runner" bind:value={runnerPathOverride}>
            <option value="">
              Auto ({rs.status === 'installed'
                ? `Use ${rs.runner_name}`
                : rs.status === 'downloadable'
                  ? `Download ${rs.runner_name}`
                  : 'Select installed runner'})
            </option>
            {#each runtimeStore.installedRunners as r (r.path)}
              <option value={r.path}>
                {r.name} ({r.kind === 'proton' ? 'Proton' : 'Wine'})
              </option>
            {/each}
          </select>
        </div>
      {/if}

      <div class="footer-actions">
        <button type="button" class="cancel-btn" onclick={onClose}>
          Cancel
        </button>
        <button
          type="button"
          class="primary-btn"
          onclick={handleImport}
          disabled={importing || inspecting || nameConflict}
        >
          <i class="fa-solid fa-wand-magic-sparkles"></i>
          Import &amp; Provision Prefix
        </button>
      </div>
    {/if}
  </div>
</Dialog>

<style>
  .import-prefix-body {
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
    margin: 0.75rem 0.5rem 0.25rem;
  }

  .pick-btn {
    width: 100%;
    border: 0;
    background: var(--accent);
    color: var(--main-text);
    border-radius: var(--small-radius);
    padding: 0.55rem 0.85rem;
    font-size: 14px;
    font-weight: 500;
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 0.5rem;
  }

  .pick-btn:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent), white 10%);
  }

  .selected-path {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    font-size: 12px;
    color: var(--secondary-text);
    background: color-mix(in srgb, var(--accent), transparent 35%);
    padding: 0.35rem 0.6rem;
    border-radius: var(--small-radius);
  }

  .selected-path span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .spec-card {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
    padding: 0.75rem;
    border-radius: var(--small-radius);
    background: color-mix(in srgb, var(--accent), transparent 45%);
    border: 1px solid rgba(255, 255, 255, 0.06);
  }

  .spec-title {
    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--secondary-text);
  }

  .pill-list {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
  }

  .pill {
    font-size: 11px;
    padding: 0.2rem 0.5rem;
    border-radius: var(--small-radius);
    background: var(--main-background);
    color: var(--main-text);
    border: 1px solid rgba(255, 255, 255, 0.08);
  }

  .pill.accent {
    border-color: color-mix(in srgb, var(--primary) 45%, transparent);
    color: var(--primary);
    font-weight: 600;
  }

  .field-group {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }

  .field-group label {
    font-size: 12px;
    color: var(--secondary-text);
  }

  .field-group input,
  .field-group select {
    width: 100%;
    background: var(--accent);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: var(--small-radius);
    padding: 0.5rem 0.65rem;
    color: var(--main-text);
    font-size: 13px;
    box-sizing: border-box;
    font-family: inherit;
  }

  .field-group input:focus,
  .field-group select:focus {
    outline: none;
    border-color: var(--primary);
  }

  .field-error {
    font-size: 12px;
    color: #f7768e;
  }

  .field-warn {
    font-size: 12px;
    color: #e0af68;
  }

  .status-banner {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.5rem 0.65rem;
    border-radius: var(--small-radius);
    font-size: 12px;
  }

  .status-banner.ok {
    background: rgba(158, 206, 106, 0.12);
    color: #9ece6a;
  }

  .status-banner.info {
    background: color-mix(in srgb, var(--primary) 16%, transparent);
    color: var(--main-text);
  }

  .status-banner.warn {
    background: rgba(224, 175, 104, 0.14);
    color: #e0af68;
  }

  .footer-actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.6rem;
    margin-top: 0.25rem;
  }

  .cancel-btn {
    border: 1px solid rgba(255, 255, 255, 0.1);
    background: transparent;
    color: var(--main-text);
    border-radius: var(--small-radius);
    padding: 0.5rem 0.9rem;
    font-size: 13px;
    cursor: pointer;
  }

  .cancel-btn:hover {
    background: var(--accent);
  }

  .primary-btn {
    border: 0;
    background: var(--primary);
    color: #fff;
    border-radius: var(--small-radius);
    padding: 0.5rem 1rem;
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
  }

  .primary-btn:hover:not(:disabled) {
    filter: brightness(0.92);
  }

  .primary-btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
</style>
