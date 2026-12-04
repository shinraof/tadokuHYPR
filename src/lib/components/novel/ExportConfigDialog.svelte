<script lang="ts">
  import { save } from '@tauri-apps/plugin-dialog';
  import Dialog from '$lib/components/Dialog.svelte';
  import InfoNote from '$lib/components/InfoNote.svelte';
  import { runtimeStore } from '$lib/stores/runtime.svelte';
  import type { ExportFormat, Novel } from '$lib/types';

  type Props = {
    isOpen: boolean;
    game: Novel | null;
    onClose: () => void;
  };

  let { isOpen, game, onClose }: Props = $props();

  let format = $state<ExportFormat>('tadoku_hypr');
  let exporting = $state(false);

  const prefixInfo = $derived.by(() => {
    if (game?.launch_config?.target?.type !== 'prefix') return null;
    const prefixName = game.launch_config.target.value;
    return runtimeStore.prefixes.find((p) => p.name === prefixName) ?? null;
  });

  const targetSummary = $derived.by(() => {
    const target = game?.launch_config?.target;
    if (!target || target.type === 'native') return 'Native executable';
    if (target.type === 'prefix') return `Prefix '${target.value}'`;
    return `Emulator (${target.value.toUpperCase()})`;
  });

  const envCount = $derived(
    Object.keys(game?.launch_config?.env_vars ?? {}).length,
  );
  const dllCount = $derived(
    Object.keys(game?.launch_config?.dll_overrides ?? {}).length,
  );

  function sanitizeFilename(name: string): string {
    const cleaned = name
      .trim()
      .replace(/[<>:"/\\|?*]+/g, '_')
      .replace(/\s+/g, '_');
    return cleaned || 'game_config';
  }

  async function handleExport() {
    if (!game) return;

    const defaultBase = sanitizeFilename(game.title);
    const destPath = await save({
      title: 'Export Game Config JSON',
      defaultPath: `${defaultBase}.json`,
      filters: [{ name: 'JSON Config', extensions: ['json'] }],
    });

    if (!destPath) return;

    exporting = true;
    const res = await runtimeStore.exportGameConfig(game.id, format, destPath);
    exporting = false;
    if (res) {
      onClose();
    }
  }
</script>

<Dialog show={isOpen && Boolean(game)} close={onClose}>
  {#snippet header()}
    Export Config
  {/snippet}

  {#if game}
    <div class="export-body">
      <div class="game-banner">
        <span class="game-title">{game.title}</span>
        <span class="game-target">{targetSummary}</span>
      </div>

      <div class="format-label">Export Format</div>
      <div class="mode-toggle">
        <button
          type="button"
          class="mode-btn"
          class:active={format === 'tadoku_hypr'}
          onclick={() => (format = 'tadoku_hypr')}
        >
          TadokuHYPR v1 (.json)
        </button>
        <button
          type="button"
          class="mode-btn"
          class:active={format === 'lvnm'}
          onclick={() => (format = 'lvnm')}
        >
          LVNM Compatible (.json)
        </button>
      </div>

      <div class="summary-card">
        <div class="summary-heading">Included in Export</div>
        <div class="pill-list">
          <span class="pill accent">Title &amp; VNDB Metadata</span>
          <span class="pill">{envCount} Env Var(s)</span>
          <span class="pill">{dllCount} DLL Override(s)</span>
          {#if game.launch_config?.gamescope?.enabled}
            <span class="pill">Gamescope</span>
          {/if}
          {#if game.launch_config?.args || game.launch_config?.pre_launch_args}
            <span class="pill">Launch Args</span>
          {/if}
          {#if prefixInfo}
            <span class="pill accent">
              Prefix: {prefixInfo.name} ({prefixInfo.runner_name})
            </span>
          {/if}
        </div>
      </div>

      <InfoNote>
        Personal fields (local executable path, pre/exit shell scripts, texthooker
        override, playtime stats, personal notes, and savedata paths) are automatically
        stripped for sharing safety.
      </InfoNote>

      <div class="footer-actions">
        <button type="button" class="cancel-btn" onclick={onClose}>
          Cancel
        </button>
        <button
          type="button"
          class="primary-btn"
          onclick={handleExport}
          disabled={exporting}
        >
          <i class={exporting ? 'fa-solid fa-spinner fa-spin' : 'fa-solid fa-file-export'}></i>
          Export JSON…
        </button>
      </div>
    </div>
  {/if}
</Dialog>

<style>
  .export-body {
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
    margin: 0.75rem 0.5rem 0.25rem;
  }

  .game-banner {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    padding: 0.65rem 0.75rem;
    border-radius: var(--small-radius);
    background: color-mix(in srgb, var(--accent), transparent 40%);
  }

  .game-title {
    font-size: 14px;
    font-weight: 600;
    color: var(--main-text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .game-target {
    font-size: 12px;
    color: var(--primary);
    white-space: nowrap;
  }

  .format-label {
    font-size: 12px;
    color: var(--secondary-text);
  }

  .mode-toggle {
    display: flex;
    border-radius: var(--small-radius);
    overflow: hidden;
    border: 1px solid rgba(255, 255, 255, 0.1);
  }

  .mode-btn {
    flex: 1;
    padding: 0.5rem 0.6rem;
    border: 0;
    background: var(--accent);
    color: var(--secondary-text);
    font-size: 13px;
    cursor: pointer;
    transition: background-color 0.2s ease, color 0.2s ease;
  }

  .mode-btn.active {
    background: var(--primary);
    color: #fff;
  }

  .summary-card {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
    padding: 0.7rem;
    border-radius: var(--small-radius);
    background: color-mix(in srgb, var(--accent), transparent 50%);
    border: 1px solid rgba(255, 255, 255, 0.06);
  }

  .summary-heading {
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
