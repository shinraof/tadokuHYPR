<script lang="ts">
  import InfoNote from '$lib/components/InfoNote.svelte';
  import { runtimeStore } from '$lib/stores/runtime.svelte';

  const dialog = $derived(runtimeStore.syncDialog);

  function formatEpoch(secs: number): string {
    if (!Number.isFinite(secs) || secs <= 0) return 'Unknown';
    return new Date(secs * 1000).toLocaleString();
  }
</script>

{#if dialog}
  <div class="sync-backdrop" role="dialog" aria-modal="true">
    <div class="sync-modal">
      <header class="sync-header">
        <div class="sync-title-wrap">
          <i
            class={dialog.phase === 'syncing'
              ? 'fa-solid fa-cloud-arrow-up fa-pulse'
              : dialog.phase === 'conflict'
                ? 'fa-solid fa-triangle-exclamation warn-icon'
                : 'fa-solid fa-circle-xmark err-icon'}
          ></i>
          <div>
            <h3>
              {dialog.phase === 'syncing'
                ? 'Cloud Save Sync'
                : dialog.phase === 'conflict'
                  ? 'Save Conflict Detected'
                  : 'Cloud Sync Failed'}
            </h3>
            <span class="subtitle">{dialog.title}</span>
          </div>
        </div>
      </header>

      <div class="sync-body">
        {#if dialog.phase === 'syncing'}
          <div class="syncing-box">
            <i class="fa-solid fa-spinner fa-spin"></i>
            <span>Syncing savedata with Google Drive…</span>
          </div>
        {:else if dialog.phase === 'conflict'}
          <InfoNote>
            Your local save files appear newer than Google Drive, and this device
            has no prior sync manifest for them. Choose which copy to keep.
          </InfoNote>

          <div class="conflict-list">
            {#each dialog.conflicts as c (c.rel_path)}
              <div class="conflict-item">
                <div class="conflict-path">{c.rel_path}</div>
                <div class="conflict-times">
                  <span>Local: {formatEpoch(c.local_mtime)}</span>
                  <span>Cloud: {formatEpoch(c.remote_mtime)}</span>
                </div>
              </div>
            {/each}
          </div>

          <div class="action-col">
            <button
              type="button"
              class="btn primary"
              onclick={() => dialog.resolveConflict?.('prefer_remote')}
            >
              <i class="fa-solid fa-cloud-arrow-down"></i>
              Use Cloud Saves (Download)
            </button>
            <button
              type="button"
              class="btn secondary"
              onclick={() => dialog.resolveConflict?.('prefer_local')}
            >
              <i class="fa-solid fa-upload"></i>
              Keep Local Saves (Upload)
            </button>
            <button
              type="button"
              class="btn secondary"
              onclick={() => dialog.resolveConflict?.('skip')}
            >
              {dialog.isPreLaunch
                ? 'Launch Without Syncing Conflicts'
                : 'Skip Conflicting Files'}
            </button>
            <button
              type="button"
              class="btn ghost"
              onclick={() => dialog.resolveConflict?.('cancel')}
            >
              Cancel
            </button>
          </div>
        {:else}
          <div class="error-box">
            <p>{dialog.errorMessage || 'An unexpected error occurred.'}</p>
          </div>

          <div class="action-row">
            <button
              type="button"
              class="btn ghost"
              onclick={() => dialog.resolveError?.(false)}
            >
              Cancel Launch
            </button>
            <button
              type="button"
              class="btn primary"
              onclick={() => dialog.resolveError?.(true)}
            >
              Launch Anyway (Local Saves)
            </button>
          </div>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .sync-backdrop {
    position: fixed;
    inset: 0;
    z-index: 950;
    background: rgba(0, 0, 0, 0.65);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 1rem;
  }

  .sync-modal {
    width: 100%;
    max-width: 520px;
    background: var(--main-background);
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: var(--big-radius);
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.45);
    overflow: hidden;
  }

  .sync-header {
    padding: 1rem 1.25rem;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
    background: var(--accent);
  }

  .sync-title-wrap {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }

  .sync-title-wrap h3 {
    margin: 0;
    font-size: 16px;
    color: var(--main-text);
  }

  .subtitle {
    font-size: 12px;
    color: var(--secondary-text);
  }

  .warn-icon {
    color: #e0af68;
    font-size: 18px;
  }

  .err-icon {
    color: #f7768e;
    font-size: 18px;
  }

  .sync-body {
    padding: 1.15rem 1.25rem;
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
  }

  .syncing-box {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    padding: 0.85rem;
    border-radius: var(--small-radius);
    background: color-mix(in srgb, var(--accent), transparent 40%);
    color: var(--main-text);
    font-size: 14px;
  }

  .conflict-list {
    max-height: 220px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .conflict-item {
    padding: 0.55rem 0.75rem;
    border-radius: var(--small-radius);
    background: var(--accent);
    border: 1px solid rgba(255, 255, 255, 0.06);
  }

  .conflict-path {
    font-family: monospace;
    font-size: 12px;
    color: var(--main-text);
    word-break: break-all;
  }

  .conflict-times {
    display: flex;
    justify-content: space-between;
    gap: 0.5rem;
    margin-top: 0.25rem;
    font-size: 11px;
    color: var(--secondary-text);
  }

  .error-box {
    padding: 0.75rem;
    border-radius: var(--small-radius);
    background: rgba(247, 118, 142, 0.12);
    border: 1px solid rgba(247, 118, 142, 0.3);
    color: #f7768e;
    font-size: 13px;
  }

  .error-box p {
    margin: 0;
    word-break: break-word;
  }

  .action-col {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .action-row {
    display: flex;
    justify-content: flex-end;
    gap: 0.6rem;
  }

  .btn {
    border: 0;
    border-radius: var(--small-radius);
    padding: 0.55rem 0.9rem;
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 0.45rem;
  }

  .btn.primary {
    background: var(--primary);
    color: #fff;
  }

  .btn.secondary {
    background: var(--accent);
    color: var(--main-text);
    border: 1px solid rgba(255, 255, 255, 0.1);
  }

  .btn.ghost {
    background: transparent;
    color: var(--secondary-text);
    border: 1px solid rgba(255, 255, 255, 0.08);
  }

  .btn:hover {
    filter: brightness(1.08);
  }
</style>
