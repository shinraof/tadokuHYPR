<script lang="ts">
  import { onMount } from 'svelte';
  import { revealItemInDir } from '@tauri-apps/plugin-opener';
  import { toast } from 'svelte-sonner';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import { runtimeStore } from '$lib/stores/runtime.svelte';
  import type {
    InstalledRunner,
    RunnerKind,
    RunnerRelease,
    RunnerSource,
  } from '$lib/types';

  const SOURCES: Array<{
    id: RunnerSource;
    label: string;
    subtitle: string;
  }> = [
    {
      id: 'proton_ge',
      label: 'Proton-GE',
      subtitle: 'GloriousEggroll/proton-ge-custom',
    },
    {
      id: 'proton_salkim',
      label: 'Proton-Salkim',
      subtitle: 'nanomatters/proton-salkim',
    },
    {
      id: 'proton_cachyos',
      label: 'Proton-CachyOS',
      subtitle: 'CachyOS/proton-cachyos',
    },
    {
      id: 'wine_kron4ek',
      label: 'Wine (Kron4ek)',
      subtitle: 'Kron4ek/Wine-Builds',
    },
  ];

  const SOURCE_BADGES: Record<RunnerSource, string> = {
    proton_ge: 'Proton-GE',
    proton_salkim: 'Proton-Salkim',
    proton_cachyos: 'Proton-CachyOS',
    wine_kron4ek: 'Wine Kron4ek',
  };

  let installedFilter = $state<'all' | RunnerKind>('all');
  let activeSource = $state<RunnerSource>('proton_ge');
  let releaseSearch = $state('');
  let includeCachyosNightlies = $state(false);
  let selectedVariants = $state<Record<string, string>>({});

  let deleteDialogOpen = $state(false);
  let deleteTarget = $state<InstalledRunner | null>(null);

  onMount(() => {
    void runtimeStore.refreshInstalled();
    if (runtimeStore.releasesBySource[activeSource].releases.length === 0) {
      void runtimeStore.fetchReleases(activeSource, 1, false, false);
    }
  });

  const filteredInstalled = $derived(
    runtimeStore.installedRunners.filter((runner) =>
      installedFilter === 'all' ? true : runner.kind === installedFilter,
    ),
  );

  const installedNames = $derived(
    new Set(runtimeStore.installedRunners.map((r) => r.name)),
  );

  const currentCache = $derived(runtimeStore.releasesBySource[activeSource]);
  const isLoadingSource = $derived(runtimeStore.loadingReleases[activeSource]);

  const filteredReleases = $derived.by(() => {
    const query = releaseSearch.trim().toLowerCase();
    const list = currentCache.releases;
    if (!query) return list;
    return list.filter(
      (r) =>
        r.tag.toLowerCase().includes(query) ||
        r.name.toLowerCase().includes(query),
    );
  });

  function selectSource(source: RunnerSource) {
    activeSource = source;
    const cache = runtimeStore.releasesBySource[source];
    const includePre =
      source === 'proton_cachyos' ? includeCachyosNightlies : false;
    if (
      cache.releases.length === 0 ||
      cache.includePrereleases !== includePre
    ) {
      void runtimeStore.fetchReleases(source, 1, includePre, false);
    }
  }

  function toggleCachyosNightlies() {
    includeCachyosNightlies = !includeCachyosNightlies;
    if (activeSource === 'proton_cachyos') {
      void runtimeStore.fetchReleases(
        'proton_cachyos',
        1,
        includeCachyosNightlies,
        false,
      );
    }
  }

  function refreshActiveSource() {
    const includePre =
      activeSource === 'proton_cachyos' ? includeCachyosNightlies : false;
    void runtimeStore.fetchReleases(activeSource, 1, includePre, false);
  }

  function loadMoreReleases() {
    const nextPage = currentCache.page + 1;
    const includePre =
      activeSource === 'proton_cachyos' ? includeCachyosNightlies : false;
    void runtimeStore.fetchReleases(activeSource, nextPage, includePre, true);
  }

  function defaultVariantId(release: RunnerRelease): string {
    if (release.source === 'proton_salkim') {
      const wow = release.variants.find((v) => v.id === 'x86_64_wow64');
      if (wow) return wow.id;
    }
    if (release.source === 'wine_kron4ek') {
      const wow = release.variants.find((v) => v.id === 'wow64');
      if (wow) return wow.id;
    }
    return release.variants[0]?.id ?? '';
  }

  function getSelectedVariantId(release: RunnerRelease): string {
    const key = `${release.source}:${release.tag}`;
    return selectedVariants[key] ?? defaultVariantId(release);
  }

  function setSelectedVariantId(release: RunnerRelease, variantId: string) {
    const key = `${release.source}:${release.tag}`;
    selectedVariants = { ...selectedVariants, [key]: variantId };
  }

  function isVariantInstalled(release: RunnerRelease, variantId: string): boolean {
    const variant = release.variants.find((v) => v.id === variantId);
    if (!variant) return false;
    const stem = variant.asset_name.replace(/\.tar\.(gz|xz)$/i, '');
    if (installedNames.has(stem)) return true;
    if (release.source === 'proton_ge' && installedNames.has(release.tag)) {
      return true;
    }
    return false;
  }

  function formatSizeMb(bytes: number): string {
    if (!bytes) return 'Unknown size';
    return `${(bytes / (1024 * 1024)).toFixed(0)} MB`;
  }

  function formatDate(iso: string): string {
    if (!iso) return '';
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return '';
    return d.toLocaleDateString(undefined, {
      year: 'numeric',
      month: 'short',
      day: 'numeric',
    });
  }

  function promptDelete(runner: InstalledRunner) {
    deleteTarget = runner;
    deleteDialogOpen = true;
  }

  async function confirmDelete() {
    if (!deleteTarget) return;
    await runtimeStore.deleteRunner(deleteTarget.path, deleteTarget.name);
    deleteTarget = null;
  }

  async function revealRunnerDir(path: string) {
    try {
      await revealItemInDir(path);
    } catch (error) {
      toast.error(`Failed to open runner directory: ${error}`);
    }
  }
</script>

<div class="runners-layout">
  <section class="settings-section">
    <div class="section-header-row">
      <div class="section-header-text">
        <h2>Installed Runners</h2>
        <p class="section-description">
          Local Proton and Wine runners detected in your configured directories
        </p>
      </div>
      <div class="header-tools">
        <div class="filter-pills">
          <button
            class="pill-btn"
            class:active={installedFilter === 'all'}
            onclick={() => (installedFilter = 'all')}
          >
            All ({runtimeStore.installedRunners.length})
          </button>
          <button
            class="pill-btn"
            class:active={installedFilter === 'proton'}
            onclick={() => (installedFilter = 'proton')}
          >
            Proton
          </button>
          <button
            class="pill-btn"
            class:active={installedFilter === 'wine'}
            onclick={() => (installedFilter = 'wine')}
          >
            Wine
          </button>
        </div>
        <button
          class="icon-action-btn"
          onclick={() => runtimeStore.refreshInstalled()}
          title="Rescan local runners"
          aria-label="Rescan local runners"
          disabled={runtimeStore.loadingInstalled}
        >
          <i
            class="fa-solid fa-rotate-right"
            class:fa-spin={runtimeStore.loadingInstalled}
          ></i>
        </button>
      </div>
    </div>

    {#if filteredInstalled.length === 0}
      <div class="empty-box">
        <i class="fa-solid fa-box-open"></i>
        <p>No runners installed matching this filter.</p>
        <span>Download Proton-GE, Salkim, CachyOS, or Wine below.</span>
      </div>
    {:else}
      <div class="runner-list">
        {#each filteredInstalled as runner (runner.path)}
          <div class="runner-card">
            <div class="runner-info">
              <div class="runner-title-row">
                <span class="runner-name">{runner.name}</span>
                <span class="badge kind-badge {runner.kind}">
                  {runner.kind === 'proton' ? 'Proton' : 'Wine'}
                </span>
                {#if runner.source_hint}
                  <span class="badge source-badge">
                    {SOURCE_BADGES[runner.source_hint]}
                  </span>
                {/if}
                {#if runner.is_wow64}
                  <span class="badge wow64-badge">WoW64</span>
                {/if}
              </div>
              <div class="runner-path" title={runner.path}>{runner.path}</div>
              {#if runner.used_by_prefixes.length > 0}
                <div class="prefix-usage">
                  <span class="usage-label">Used by:</span>
                  {#each runner.used_by_prefixes as prefix (prefix)}
                    <span class="prefix-chip">{prefix}</span>
                  {/each}
                </div>
              {/if}
            </div>
            <div class="runner-actions">
              <button
                class="icon-action-btn"
                onclick={() => revealRunnerDir(runner.path)}
                title="Open in file manager"
                aria-label={`Open ${runner.name} directory`}
              >
                <i class="fa-solid fa-folder-open"></i>
              </button>
              <button
                class="icon-action-btn danger"
                onclick={() => promptDelete(runner)}
                title="Delete runner"
                aria-label={`Delete ${runner.name}`}
              >
                <i class="fa-regular fa-trash-can"></i>
              </button>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </section>

  <section class="settings-section">
    <div class="section-header-row">
      <div class="section-header-text">
        <h2>Download Runners</h2>
        <p class="section-description">
          Install Proton forks and Kron4ek Wine builds directly from GitHub
          releases
        </p>
      </div>
      {#if runtimeStore.activeTask}
        <button
          class="console-btn"
          onclick={() => (runtimeStore.consoleOpen = true)}
        >
          <i
            class={runtimeStore.activeTask.running
              ? 'fa-solid fa-spinner fa-spin'
              : 'fa-solid fa-terminal'}
          ></i>
          {runtimeStore.activeTask.running
            ? `Downloading (${runtimeStore.activeTask.percent}%)`
            : 'Task Console'}
        </button>
      {/if}
    </div>

    <div class="source-toggle">
      {#each SOURCES as src (src.id)}
        <button
          class="source-btn"
          class:active={activeSource === src.id}
          onclick={() => selectSource(src.id)}
        >
          <span class="source-label">{src.label}</span>
        </button>
      {/each}
    </div>

    <div class="release-toolbar">
      <div class="search-box">
        <i class="fa-solid fa-magnifying-glass"></i>
        <input
          type="text"
          bind:value={releaseSearch}
          placeholder="Filter by release tag..."
        />
      </div>

      {#if activeSource === 'proton_cachyos'}
        <label class="nightly-toggle">
          <button
            class="switch"
            class:active={includeCachyosNightlies}
            onclick={toggleCachyosNightlies}
            aria-label="Include nightly releases"
          >
            <span class="switch-thumb"></span>
          </button>
          <span>Include nightlies</span>
        </label>
      {/if}

      <button
        class="icon-action-btn"
        onclick={refreshActiveSource}
        title="Refresh releases"
        aria-label="Refresh releases"
        disabled={isLoadingSource}
      >
        <i class="fa-solid fa-rotate-right" class:fa-spin={isLoadingSource}></i>
      </button>
    </div>

    {#if isLoadingSource && currentCache.releases.length === 0}
      <div class="empty-box">
        <i class="fa-solid fa-spinner fa-spin"></i>
        <p>Fetching {SOURCE_BADGES[activeSource]} releases...</p>
      </div>
    {:else if filteredReleases.length === 0}
      <div class="empty-box">
        <i class="fa-solid fa-cloud-arrow-down"></i>
        <p>No matching releases found.</p>
        <span>Try clearing your search filter or refreshing.</span>
      </div>
    {:else}
      <div class="release-list">
        {#each filteredReleases as release (`${release.source}:${release.tag}`)}
          {@const selectedId = getSelectedVariantId(release)}
          {@const selectedVariant = release.variants.find(
            (v) => v.id === selectedId,
          )}
          {@const alreadyInstalled = isVariantInstalled(release, selectedId)}
          <div class="release-row">
            <div class="release-meta">
              <div class="release-title-row">
                <span class="release-tag">{release.tag}</span>
                {#if release.prerelease}
                  <span class="badge nightly-badge">Nightly</span>
                {/if}
                {#if alreadyInstalled}
                  <span class="badge installed-badge">Installed</span>
                {/if}
              </div>
              <div class="release-sub">
                {#if release.published_at}
                  <span>{formatDate(release.published_at)}</span>
                {/if}
                {#if selectedVariant}
                  <span>{formatSizeMb(selectedVariant.size_bytes)}</span>
                {/if}
              </div>
            </div>

            <div class="release-controls">
              {#if release.variants.length > 1}
                <select
                  class="variant-select"
                  value={selectedId}
                  onchange={(e) =>
                    setSelectedVariantId(
                      release,
                      (e.currentTarget as HTMLSelectElement).value,
                    )}
                >
                  {#each release.variants as variant (variant.id)}
                    <option value={variant.id}>
                      {variant.label} ({formatSizeMb(variant.size_bytes)})
                    </option>
                  {/each}
                </select>
              {:else if selectedVariant}
                <span class="single-variant-label">
                  {selectedVariant.label}
                </span>
              {/if}

              <button
                class="install-btn"
                class:reinstall={alreadyInstalled}
                disabled={Boolean(runtimeStore.activeTask?.running)}
                onclick={() =>
                  runtimeStore.downloadRunner(
                    release.source,
                    release.tag,
                    selectedId,
                  )}
              >
                <i
                  class={alreadyInstalled
                    ? 'fa-solid fa-rotate'
                    : 'fa-solid fa-download'}
                ></i>
                {alreadyInstalled ? 'Reinstall' : 'Install'}
              </button>
            </div>
          </div>
        {/each}
      </div>

      {#if currentCache.hasMore}
        <div class="load-more-row">
          <button
            class="load-more-btn"
            onclick={loadMoreReleases}
            disabled={isLoadingSource}
          >
            {#if isLoadingSource}
              <i class="fa-solid fa-spinner fa-spin"></i>
              Loading...
            {:else}
              Load Older Releases
            {/if}
          </button>
        </div>
      {/if}
    {/if}
  </section>
</div>

{#if deleteTarget}
  <ConfirmDialog
    bind:isOpen={deleteDialogOpen}
    title="Delete Runner"
    isDanger
    confirmText="Delete"
    onConfirm={confirmDelete}
    message={deleteTarget.used_by_prefixes.length > 0
      ? `Are you sure you want to delete <i class="danger-highlight">${deleteTarget.name}</i>? It is currently referenced by: <b>${deleteTarget.used_by_prefixes.join(', ')}</b>.`
      : `Are you sure you want to delete <i class="danger-highlight">${deleteTarget.name}</i>?`}
  />
{/if}

<style>
  .runners-layout {
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
  }

  .settings-section {
    background-color: var(--accent);
    border-radius: var(--big-radius);
    padding: 1.5rem 2rem;
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
    border: 1px solid rgba(255, 255, 255, 0.1);
    box-shadow:
      0 2px 8px rgba(0, 0, 0, 0.1),
      0 1px 2px rgba(0, 0, 0, 0.06);
  }

  .section-header-row {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 1rem;
    padding-bottom: 0.75rem;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
    flex-wrap: wrap;
  }

  .section-header-text {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .section-header-text h2 {
    font-size: 1.375rem;
    font-weight: 600;
    color: var(--main-text);
    margin: 0;
  }

  .section-description {
    font-size: 0.875rem;
    color: var(--secondary-text);
    opacity: 0.75;
    margin: 0;
  }

  .header-tools {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .filter-pills {
    display: flex;
    gap: 0.35rem;
    background: rgba(255, 255, 255, 0.03);
    padding: 0.25rem;
    border-radius: var(--small-radius);
    border: 1px solid rgba(255, 255, 255, 0.08);
  }

  .pill-btn {
    border: none;
    background: transparent;
    color: var(--secondary-text);
    padding: 0.35rem 0.75rem;
    border-radius: var(--small-radius);
    font-size: 0.82rem;
    font-weight: 500;
    cursor: pointer;
    transition: all 0.2s ease;
  }

  .pill-btn:hover {
    color: var(--main-text);
  }

  .pill-btn.active {
    background: var(--primary);
    color: #fff;
  }

  .icon-action-btn {
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.1);
    color: var(--main-text);
    width: 34px;
    height: 34px;
    border-radius: var(--small-radius);
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    transition:
      background-color 0.2s ease,
      border-color 0.2s ease,
      color 0.2s ease;
  }

  .icon-action-btn:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.09);
    border-color: rgba(255, 255, 255, 0.2);
  }

  .icon-action-btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .icon-action-btn.danger {
    color: #f7768e;
  }

  .icon-action-btn.danger:hover {
    background: rgba(247, 118, 142, 0.15);
    border-color: rgba(247, 118, 142, 0.4);
  }

  .empty-box {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    padding: 2rem 1rem;
    gap: 0.4rem;
    color: var(--secondary-text);
    text-align: center;
    background: rgba(255, 255, 255, 0.02);
    border-radius: var(--small-radius);
    border: 1px dashed rgba(255, 255, 255, 0.1);
  }

  .empty-box i {
    font-size: 1.75rem;
    opacity: 0.5;
    margin-bottom: 0.25rem;
  }

  .empty-box p {
    margin: 0;
    font-size: 0.95rem;
    color: var(--main-text);
    opacity: 0.85;
  }

  .empty-box span {
    font-size: 0.82rem;
    opacity: 0.75;
  }

  .runner-list,
  .release-list {
    display: flex;
    flex-direction: column;
    gap: 0.625rem;
  }

  .runner-card,
  .release-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
    padding: 0.875rem 1rem;
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 8px;
    transition:
      border-color 0.2s ease,
      background-color 0.2s ease;
  }

  .runner-card:hover,
  .release-row:hover {
    border-color: rgba(255, 255, 255, 0.18);
    background: rgba(255, 255, 255, 0.045);
  }

  .runner-info,
  .release-meta {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    min-width: 0;
    flex: 1;
  }

  .runner-title-row,
  .release-title-row {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .runner-name,
  .release-tag {
    font-weight: 600;
    font-size: 0.95rem;
    color: var(--main-text);
  }

  .runner-path {
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', 'Courier New', monospace;
    font-size: 0.76rem;
    color: var(--secondary-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .prefix-usage {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    flex-wrap: wrap;
    margin-top: 0.15rem;
  }

  .usage-label {
    font-size: 0.76rem;
    color: var(--secondary-text);
  }

  .prefix-chip {
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 4px;
    padding: 0.1rem 0.45rem;
    font-size: 0.74rem;
    color: var(--main-text);
  }

  .badge {
    font-size: 0.72rem;
    font-weight: 600;
    padding: 0.15rem 0.5rem;
    border-radius: 999px;
    border: 1px solid transparent;
  }

  .kind-badge.proton {
    background: color-mix(in srgb, var(--primary) 20%, transparent);
    color: var(--primary);
    border-color: color-mix(in srgb, var(--primary) 40%, transparent);
  }

  .kind-badge.wine {
    background: rgba(122, 162, 247, 0.16);
    color: #7aa2f7;
    border-color: rgba(122, 162, 247, 0.35);
  }

  .source-badge {
    background: rgba(255, 255, 255, 0.06);
    color: var(--secondary-text);
    border-color: rgba(255, 255, 255, 0.12);
  }

  .wow64-badge {
    background: rgba(224, 175, 104, 0.16);
    color: #e0af68;
    border-color: rgba(224, 175, 104, 0.35);
  }

  .nightly-badge {
    background: rgba(247, 118, 142, 0.15);
    color: #f7768e;
    border-color: rgba(247, 118, 142, 0.35);
  }

  .installed-badge {
    background: rgba(158, 206, 106, 0.16);
    color: #9ece6a;
    border-color: rgba(158, 206, 106, 0.35);
  }

  .runner-actions,
  .release-controls {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-shrink: 0;
  }

  .console-btn {
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid rgba(255, 255, 255, 0.15);
    color: var(--main-text);
    padding: 0.45rem 0.85rem;
    border-radius: var(--small-radius);
    font-size: 0.85rem;
    font-weight: 500;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    transition: background-color 0.2s ease;
  }

  .console-btn:hover {
    background: rgba(255, 255, 255, 0.12);
  }

  .source-toggle {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    border-radius: var(--small-radius);
    overflow: hidden;
    border: 1px solid rgba(255, 255, 255, 0.1);
  }

  .source-btn {
    border: none;
    border-right: 1px solid rgba(255, 255, 255, 0.08);
    background: rgba(255, 255, 255, 0.03);
    color: var(--secondary-text);
    padding: 0.6rem 0.5rem;
    font-size: 0.88rem;
    font-weight: 600;
    cursor: pointer;
    transition:
      background-color 0.2s ease,
      color 0.2s ease;
  }

  .source-btn:last-child {
    border-right: none;
  }

  .source-btn:hover:not(.active) {
    background: rgba(255, 255, 255, 0.07);
    color: var(--main-text);
  }

  .source-btn.active {
    background: var(--primary);
    color: #fff;
  }

  .release-toolbar {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .search-box {
    position: relative;
    flex: 1;
    min-width: 200px;
  }

  .search-box i {
    position: absolute;
    left: 0.75rem;
    top: 50%;
    transform: translateY(-50%);
    color: var(--secondary-text);
    font-size: 0.85rem;
    pointer-events: none;
  }

  .search-box input {
    width: 100%;
    background: rgba(255, 255, 255, 0.03);
    border: 1.5px solid rgba(255, 255, 255, 0.12);
    border-radius: 8px;
    padding: 0.5rem 0.75rem 0.5rem 2.2rem;
    color: var(--main-text);
    font-size: 0.875rem;
  }

  .search-box input:focus {
    outline: none;
    border-color: var(--primary);
  }

  .nightly-toggle {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.85rem;
    color: var(--main-text);
    cursor: pointer;
  }

  .switch {
    position: relative;
    width: 40px;
    height: 22px;
    background-color: color-mix(in srgb, var(--accent), white 10%);
    border-radius: 11px;
    padding: 0;
    border: 1.5px solid rgba(255, 255, 255, 0.15);
    cursor: pointer;
    transition: background-color 0.2s ease;
  }

  .switch.active {
    background: var(--primary);
    border-color: var(--primary);
  }

  .switch-thumb {
    position: absolute;
    top: 1.5px;
    left: 1.5px;
    width: 17px;
    height: 17px;
    background: #fff;
    border-radius: 50%;
    transition: transform 0.2s ease;
  }

  .switch.active .switch-thumb {
    transform: translateX(18px);
  }

  .release-sub {
    display: flex;
    gap: 0.75rem;
    font-size: 0.78rem;
    color: var(--secondary-text);
  }

  .variant-select {
    background-color: rgba(255, 255, 255, 0.04);
    border: 1.5px solid rgba(255, 255, 255, 0.12);
    border-radius: var(--small-radius);
    padding: 0.45rem 2rem 0.45rem 0.7rem;
    color: var(--main-text);
    font-size: 0.82rem;
    cursor: pointer;
    appearance: none;
    background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='14' height='14' viewBox='0 0 24 24' fill='none' stroke='rgba(255, 255, 255, 0.6)' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpolyline points='6 9 12 15 18 9'%3E%3C/polyline%3E%3C/svg%3E");
    background-repeat: no-repeat;
    background-position: right 0.55rem center;
  }

  .variant-select:focus {
    outline: none;
    border-color: var(--primary);
  }

  .variant-select option {
    background-color: var(--accent);
    color: var(--main-text);
  }

  .single-variant-label {
    font-size: 0.82rem;
    color: var(--secondary-text);
    padding: 0 0.4rem;
  }

  .install-btn {
    border: none;
    border-radius: var(--small-radius);
    background: var(--primary);
    color: #fff;
    padding: 0.5rem 0.9rem;
    font-size: 0.84rem;
    font-weight: 600;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    transition: filter 0.2s ease;
  }

  .install-btn.reinstall {
    background: rgba(255, 255, 255, 0.08);
    border: 1px solid rgba(255, 255, 255, 0.14);
    color: var(--main-text);
  }

  .install-btn:hover:not(:disabled) {
    filter: brightness(1.1);
  }

  .install-btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .load-more-row {
    display: flex;
    justify-content: center;
    padding-top: 0.5rem;
  }

  .load-more-btn {
    border: 1px solid rgba(255, 255, 255, 0.12);
    background: rgba(255, 255, 255, 0.04);
    color: var(--main-text);
    padding: 0.55rem 1.25rem;
    border-radius: var(--small-radius);
    font-size: 0.875rem;
    font-weight: 500;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
  }

  .load-more-btn:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.08);
  }

  .load-more-btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
</style>
