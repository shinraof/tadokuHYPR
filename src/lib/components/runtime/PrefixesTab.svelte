<script lang="ts">
  import { onMount } from 'svelte';
  import { open, save } from '@tauri-apps/plugin-dialog';
  import { revealItemInDir } from '@tauri-apps/plugin-opener';
  import { toast } from 'svelte-sonner';
  import CloseIcon from '$lib/components/CloseIcon.svelte';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import Dialog from '$lib/components/Dialog.svelte';
  import InfoNote from '$lib/components/InfoNote.svelte';
  import ImportPrefixDialog from '$lib/components/runtime/ImportPrefixDialog.svelte';
  import { runtimeStore } from '$lib/stores/runtime.svelte';
  import type { PrefixArch, PrefixView } from '$lib/types';

  let searchQuery = $state('');
  let openToolsMenuFor = $state<string | null>(null);
  let importModalOpen = $state(false);

  // Create / Edit modal state
  let formModalOpen = $state(false);
  let formMode = $state<'create' | 'edit'>('create');
  let editingPrefix = $state<PrefixView | null>(null);

  let prefixName = $state('');
  let selectedRunnerPath = $state('');
  let prefixArch = $state<PrefixArch>('win64');
  let linkFonts = $state(false);
  let dpiScaled = $state(false);
  let waylandDriver = $state(false);
  let installDxvk = $state(true);
  let selectedCodecs = $state<Record<string, boolean>>({});
  let selectedWinetricks = $state<Record<string, boolean>>({});
  let customWinetricks = $state('');

  // Rename modal state
  let renameModalOpen = $state(false);
  let renameSource = $state<PrefixView | null>(null);
  let renameValue = $state('');
  let renaming = $state(false);

  // Delete confirmation state
  let deleteDialogOpen = $state(false);
  let deleteTarget = $state<PrefixView | null>(null);

  onMount(() => {
    void Promise.all([
      runtimeStore.refreshPrefixes(),
      runtimeStore.refreshInstalled(),
    ]);
  });

  const filteredPrefixes = $derived.by(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return runtimeStore.prefixes;
    return runtimeStore.prefixes.filter(
      (p) =>
        p.name.toLowerCase().includes(q) ||
        p.runner_name.toLowerCase().includes(q),
    );
  });

  const selectedRunner = $derived(
    runtimeStore.installedRunners.find((r) => r.path === selectedRunnerPath) ??
      null,
  );

  const selectedRunnerKind = $derived(
    selectedRunner?.kind ?? editingPrefix?.runner_type ?? 'wine',
  );

  const hasFontFolder = $derived(
    Boolean(runtimeStore.resolvedPaths?.font_folder?.trim()),
  );

  const canInstallDxvk = $derived(
    selectedRunnerKind === 'wine' &&
      (formMode === 'create'
        ? prefixArch === 'win64'
        : editingPrefix?.arch === 'win64'),
  );

  function openCreateModal() {
    formMode = 'create';
    editingPrefix = null;
    prefixName = '';
    selectedRunnerPath = runtimeStore.installedRunners[0]?.path ?? '';
    prefixArch = 'win64';
    linkFonts = hasFontFolder;
    dpiScaled = false;
    waylandDriver = false;
    installDxvk = true;
    selectedCodecs = {};
    selectedWinetricks = {};
    customWinetricks = '';
    formModalOpen = true;
  }

  function openEditModal(prefix: PrefixView) {
    formMode = 'edit';
    editingPrefix = prefix;
    prefixName = prefix.name;
    selectedRunnerPath = prefix.runner_path;
    prefixArch = prefix.arch;
    linkFonts = prefix.fonts_linked;
    dpiScaled = prefix.dpi_scaled;
    waylandDriver = prefix.wayland_driver;
    installDxvk = prefix.dxvk_installed;

    const codecMap: Record<string, boolean> = {};
    for (const c of prefix.codecs) codecMap[c] = true;
    selectedCodecs = codecMap;

    const trickMap: Record<string, boolean> = {};
    for (const t of prefix.winetricks) trickMap[t] = true;
    selectedWinetricks = trickMap;

    customWinetricks = '';
    formModalOpen = true;
  }

  function closeFormModal() {
    formModalOpen = false;
  }

  function toggleCodec(id: string) {
    selectedCodecs = { ...selectedCodecs, [id]: !selectedCodecs[id] };
  }

  function toggleWinetrick(id: string) {
    selectedWinetricks = {
      ...selectedWinetricks,
      [id]: !selectedWinetricks[id],
    };
  }

  function collectExtraVerbs(alreadyInstalled: string[]): string[] {
    const installedSet = new Set(alreadyInstalled);
    const fromPresets = Object.entries(selectedWinetricks)
      .filter(([id, checked]) => checked && !installedSet.has(id))
      .map(([id]) => id);
    const fromCustom = customWinetricks
      .split(/\s+/)
      .map((s) => s.trim())
      .filter((s) => s.length > 0 && !installedSet.has(s));
    return Array.from(new Set([...fromPresets, ...fromCustom]));
  }

  async function submitPrefixForm() {
    if (!selectedRunnerPath) {
      toast.error('Please select an installed runner first.');
      return;
    }

    if (formMode === 'create') {
      const trimmedName = prefixName.trim();
      if (!trimmedName) {
        toast.error('Please enter a prefix name.');
        return;
      }

      const codecs = Object.entries(selectedCodecs)
        .filter(([, checked]) => checked)
        .map(([id]) => id);
      const winetricks = collectExtraVerbs([]);

      formModalOpen = false;
      await runtimeStore.createPrefix({
        name: trimmedName,
        runner_path: selectedRunnerPath,
        arch: selectedRunnerKind === 'proton' ? 'win64' : prefixArch,
        codecs,
        winetricks,
        link_fonts: hasFontFolder && linkFonts,
        dpi_scaled: dpiScaled,
        wayland_driver: waylandDriver,
        install_dxvk: canInstallDxvk && installDxvk,
      });
    } else if (editingPrefix) {
      const installedCodecs = new Set(editingPrefix.codecs);
      const addCodecs = Object.entries(selectedCodecs)
        .filter(([id, checked]) => checked && !installedCodecs.has(id))
        .map(([id]) => id);
      const addWinetricks = collectExtraVerbs(editingPrefix.winetricks);

      const runnerChanged =
        selectedRunnerPath !== editingPrefix.runner_path
          ? selectedRunnerPath
          : null;
      const fontsReq =
        !editingPrefix.fonts_linked && hasFontFolder && linkFonts ? true : null;
      const dpiReq = dpiScaled !== editingPrefix.dpi_scaled ? dpiScaled : null;
      const waylandReq =
        waylandDriver !== editingPrefix.wayland_driver ? waylandDriver : null;
      const dxvkReq =
        !editingPrefix.dxvk_installed && canInstallDxvk && installDxvk
          ? true
          : null;

      formModalOpen = false;
      await runtimeStore.editPrefix({
        name: editingPrefix.name,
        runner_path: runnerChanged,
        add_codecs: addCodecs,
        add_winetricks: addWinetricks,
        link_fonts: fontsReq,
        dpi_scaled: dpiReq,
        wayland_driver: waylandReq,
        install_dxvk: dxvkReq,
      });
    }
  }

  function openRenameModal(prefix: PrefixView) {
    openToolsMenuFor = null;
    renameSource = prefix;
    renameValue = prefix.name;
    renameModalOpen = true;
  }

  async function submitRename() {
    if (!renameSource) return;
    const trimmed = renameValue.trim();
    if (!trimmed) {
      toast.error('Prefix name cannot be empty.');
      return;
    }
    if (trimmed === renameSource.name) {
      renameModalOpen = false;
      return;
    }
    renaming = true;
    const result = await runtimeStore.renamePrefix(renameSource.name, trimmed);
    renaming = false;
    if (result) {
      renameModalOpen = false;
      renameSource = null;
    }
  }

  function promptDelete(prefix: PrefixView) {
    openToolsMenuFor = null;
    deleteTarget = prefix;
    deleteDialogOpen = true;
  }

  async function confirmDelete() {
    if (!deleteTarget) return;
    await runtimeStore.deletePrefix(deleteTarget.name);
    deleteTarget = null;
  }

  async function runExeInPrefix(prefix: PrefixView) {
    openToolsMenuFor = null;
    const file = await open({
      multiple: false,
      directory: false,
      title: `Run executable in ${prefix.name}`,
      filters: [
        { name: 'Windows Executables', extensions: ['exe', 'msi', 'bat'] },
        { name: 'All Files', extensions: ['*'] },
      ],
    });
    if (typeof file === 'string' && file) {
      await runtimeStore.runPrefixUtility(prefix.name, {
        type: 'custom_exe',
        value: file,
      });
    }
  }

  async function browseDriveC(prefix: PrefixView) {
    openToolsMenuFor = null;
    try {
      await revealItemInDir(`${prefix.path}/drive_c`);
    } catch (error) {
      toast.error(`Failed to open prefix folder: ${error}`);
    }
  }

  async function exportPrefix(prefix: PrefixView) {
    openToolsMenuFor = null;
    const dest = await save({
      title: `Export Prefix: ${prefix.name}`,
      defaultPath: `${prefix.name}.prefix.json`,
      filters: [{ name: 'JSON Config', extensions: ['json'] }],
    });
    if (dest) {
      await runtimeStore.exportPrefixConfig(prefix.name, dest);
    }
  }

  function handleWindowClick(e: MouseEvent) {
    if (!openToolsMenuFor) return;
    const target = e.target as HTMLElement | null;
    if (!target?.closest('.tools-menu-wrap')) {
      openToolsMenuFor = null;
    }
  }
</script>

<svelte:window onclick={handleWindowClick} />

<div class="prefixes-layout">
  <section class="settings-section">
    <div class="section-header-row">
      <div class="section-header-text">
        <h2>Prefixes</h2>
        <p class="section-description">
          Manage isolated Wine &amp; Proton environments with video codecs and
          winetricks
        </p>
      </div>
      <div class="header-tools">
        <button
          class="action-btn"
          onclick={() => (importModalOpen = true)}
          disabled={Boolean(runtimeStore.activeTask?.running)}
        >
          <i class="fa-solid fa-file-import"></i>
          Import Prefix
        </button>
        <button
          class="primary-btn"
          onclick={openCreateModal}
          disabled={Boolean(runtimeStore.activeTask?.running)}
        >
          <i class="fa-solid fa-plus"></i>
          Create Prefix
        </button>
        <button
          class="icon-action-btn"
          onclick={() => runtimeStore.refreshPrefixes()}
          title="Refresh prefixes"
          aria-label="Refresh prefixes"
          disabled={runtimeStore.loadingPrefixes}
        >
          <i
            class="fa-solid fa-rotate-right"
            class:fa-spin={runtimeStore.loadingPrefixes}
          ></i>
        </button>
      </div>
    </div>

    <div class="search-box">
      <i class="fa-solid fa-magnifying-glass"></i>
      <input
        type="text"
        bind:value={searchQuery}
        placeholder="Filter prefixes by name or runner..."
      />
    </div>

    {#if filteredPrefixes.length === 0}
      <div class="empty-box">
        <i class="fa-solid fa-layer-group"></i>
        <p>
          {runtimeStore.prefixes.length === 0
            ? 'No prefixes configured yet.'
            : 'No prefixes match your filter.'}
        </p>
        <span>
          {runtimeStore.prefixes.length === 0
            ? 'Click Create Prefix to provision a Wine or Proton environment for your visual novels.'
            : 'Try clearing the search query.'}
        </span>
      </div>
    {:else}
      <div class="prefix-list">
        {#each filteredPrefixes as prefix (prefix.name)}
          <div class="prefix-card">
            <div class="prefix-main">
              <div class="prefix-title-row">
                <span class="prefix-name">{prefix.name}</span>
                <span class="badge kind-badge {prefix.runner_type}">
                  {prefix.runner_type === 'proton' ? 'Proton' : 'Wine'}
                </span>
                {#if prefix.arch === 'win32'}
                  <span class="badge arch-badge">Win32</span>
                {/if}
                {#if !prefix.runner_valid}
                  <span class="badge warn-badge">Runner Missing</span>
                {/if}
                {#if !prefix.exists_on_disk}
                  <span class="badge warn-badge">Folder Missing</span>
                {/if}
              </div>

              <div class="prefix-meta-line">
                <span>
                  <i class="fa-solid fa-microchip"></i>
                  {prefix.runner_name}
                </span>
                <span class="mono-path" title={prefix.path}>{prefix.path}</span>
              </div>

              <div class="prefix-pills">
                {#each prefix.codecs as codec (codec)}
                  <span class="pill codec-pill">{codec}</span>
                {/each}
                {#each prefix.winetricks as trick (trick)}
                  <span class="pill trick-pill">{trick}</span>
                {/each}
                {#if prefix.dxvk_installed}
                  <span class="pill tweak-pill">DXVK</span>
                {/if}
                {#if prefix.fonts_linked}
                  <span class="pill tweak-pill">Fonts</span>
                {/if}
                {#if prefix.dpi_scaled}
                  <span class="pill tweak-pill">HiDPI</span>
                {/if}
                {#if prefix.wayland_driver}
                  <span class="pill tweak-pill">Wayland</span>
                {/if}
              </div>

              {#if prefix.used_by_games.length > 0}
                <div class="games-usage">
                  <span class="usage-label">
                    Games ({prefix.used_by_games.length}):
                  </span>
                  {#each prefix.used_by_games as title (title)}
                    <span class="game-chip">{title}</span>
                  {/each}
                </div>
              {/if}
            </div>

            <div class="prefix-actions">
              <button
                class="action-btn"
                onclick={() => openEditModal(prefix)}
                disabled={Boolean(runtimeStore.activeTask?.running)}
              >
                <i class="fa-regular fa-pen-to-square"></i>
                Edit
              </button>

              <div class="tools-menu-wrap">
                <button
                  class="action-btn"
                  onclick={() =>
                    (openToolsMenuFor =
                      openToolsMenuFor === prefix.name ? null : prefix.name)}
                >
                  <i class="fa-solid fa-wrench"></i>
                  Tools
                </button>

                {#if openToolsMenuFor === prefix.name}
                  <div class="tools-menu">
                    <button
                      class="menu-item"
                      onclick={() => {
                        openToolsMenuFor = null;
                        void runtimeStore.runPrefixUtility(prefix.name, {
                          type: 'winecfg',
                        });
                      }}
                    >
                      <i class="fa-solid fa-sliders"></i>
                      winecfg
                    </button>
                    <button
                      class="menu-item"
                      onclick={() => {
                        openToolsMenuFor = null;
                        void runtimeStore.runPrefixUtility(prefix.name, {
                          type: 'regedit',
                        });
                      }}
                    >
                      <i class="fa-solid fa-database"></i>
                      regedit
                    </button>
                    <button
                      class="menu-item"
                      onclick={() => {
                        openToolsMenuFor = null;
                        void runtimeStore.runPrefixUtility(prefix.name, {
                          type: 'taskmgr',
                        });
                      }}
                    >
                      <i class="fa-solid fa-list-check"></i>
                      taskmgr
                    </button>
                    <button
                      class="menu-item"
                      onclick={() => runExeInPrefix(prefix)}
                    >
                      <i class="fa-regular fa-file-code"></i>
                      Run .exe…
                    </button>
                    <div class="menu-divider"></div>
                    <button
                      class="menu-item"
                      onclick={() => {
                        openToolsMenuFor = null;
                        void runtimeStore.openPrefixTerminal(prefix.name);
                      }}
                    >
                      <i class="fa-solid fa-terminal"></i>
                      Open Terminal
                    </button>
                    <button
                      class="menu-item"
                      onclick={() => browseDriveC(prefix)}
                    >
                      <i class="fa-solid fa-folder-open"></i>
                      Browse drive_c
                    </button>
                    <button
                      class="menu-item"
                      onclick={() => exportPrefix(prefix)}
                    >
                      <i class="fa-solid fa-file-export"></i>
                      Export Prefix Config…
                    </button>
                  </div>
                {/if}
              </div>

              <button
                class="icon-action-btn"
                onclick={() => openRenameModal(prefix)}
                title="Rename prefix"
                aria-label={`Rename ${prefix.name}`}
              >
                <i class="fa-solid fa-i-cursor"></i>
              </button>

              <button
                class="icon-action-btn danger"
                onclick={() => promptDelete(prefix)}
                title="Delete prefix"
                aria-label={`Delete ${prefix.name}`}
              >
                <i class="fa-regular fa-trash-can"></i>
              </button>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </section>
</div>

<!-- Create / Edit Prefix Modal -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<section
  class="modal"
  class:open={formModalOpen}
  onmousedown={(e) => {
    if ((e.target as HTMLElement)?.classList.contains('modal')) {
      closeFormModal();
    }
  }}
>
  {#if formModalOpen}
    <section class="modal__content">
      <header class="modal-header">
        <h3>
          {formMode === 'create'
            ? 'Create Prefix'
            : `Edit Prefix: ${editingPrefix?.name}`}
        </h3>
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <span class="close-btn" onclick={closeFormModal}>
          <CloseIcon style="font-size: 24px;" />
        </span>
      </header>

      <div class="modal-body">
        {#if formMode === 'create'}
          <div class="field-group">
            <label for="prefix-name-input">Prefix Name</label>
            <input
              id="prefix-name-input"
              type="text"
              bind:value={prefixName}
              placeholder="e.g. kirikiri-proton"
            />
            {#if runtimeStore.resolvedPaths}
              <span class="field-hint">
                Path: {runtimeStore.resolvedPaths.prefixes_dir}/{prefixName.trim() ||
                  '<name>'}
              </span>
            {/if}
          </div>
        {/if}

        <div class="field-group">
          <label for="prefix-runner-select">Runner</label>
          {#if runtimeStore.installedRunners.length === 0}
            <InfoNote>
              No local runners installed. Download Proton-GE, Salkim, CachyOS,
              or Wine in the Runners tab first.
            </InfoNote>
          {:else}
            <select id="prefix-runner-select" bind:value={selectedRunnerPath}>
              {#each runtimeStore.installedRunners as runner (runner.path)}
                <option value={runner.path}>
                  {runner.name} ({runner.kind === 'proton' ? 'Proton' : 'Wine'})
                </option>
              {/each}
            </select>
          {/if}
        </div>

        {#if formMode === 'create' && selectedRunnerKind === 'wine'}
          <div class="switch-row">
            <button
              class="switch"
              class:active={prefixArch === 'win32'}
              onclick={() =>
                (prefixArch = prefixArch === 'win32' ? 'win64' : 'win32')}
              aria-label="32-bit prefix"
            >
              <span class="switch-thumb"></span>
            </button>
            <div class="switch-text">
              <span class="switch-title">32-bit Prefix (WINEARCH=win32)</span>
              <span class="switch-sub">
                Only enable for legacy engines incompatible with WoW64/Win64
              </span>
            </div>
          </div>
        {/if}

        <div class="toggles-grid">
          {#if canInstallDxvk}
            <div class="switch-row">
              <button
                class="switch"
                class:active={installDxvk}
                disabled={formMode === 'edit' &&
                  Boolean(editingPrefix?.dxvk_installed)}
                onclick={() => (installDxvk = !installDxvk)}
                aria-label="Install DXVK"
              >
                <span class="switch-thumb"></span>
              </button>
              <div class="switch-text">
                <span class="switch-title">
                  Install DXVK
                  {#if formMode === 'edit' && editingPrefix?.dxvk_installed}
                    (Installed)
                  {/if}
                </span>
                <span class="switch-sub">
                  Direct3D 9/10/11 translation via Vulkan
                </span>
              </div>
            </div>
          {/if}

          <div class="switch-row">
            <button
              class="switch"
              class:active={linkFonts}
              disabled={!hasFontFolder ||
                (formMode === 'edit' && Boolean(editingPrefix?.fonts_linked))}
              onclick={() => (linkFonts = !linkFonts)}
              aria-label="Symlink system fonts"
            >
              <span class="switch-thumb"></span>
            </button>
            <div class="switch-text">
              <span class="switch-title">
                Symlink System Fonts
                {#if formMode === 'edit' && editingPrefix?.fonts_linked}
                  (Linked)
                {/if}
              </span>
              <span class="switch-sub">
                {hasFontFolder
                  ? 'Links your configured font folder into drive_c/windows/Fonts'
                  : 'Configure a System Fonts Folder in Settings first'}
              </span>
            </div>
          </div>

          <div class="switch-row">
            <button
              class="switch"
              class:active={dpiScaled}
              onclick={() => (dpiScaled = !dpiScaled)}
              aria-label="Auto HiDPI scaling"
            >
              <span class="switch-thumb"></span>
            </button>
            <div class="switch-text">
              <span class="switch-title">Auto HiDPI Scaling</span>
              <span class="switch-sub">
                Sets Wine LogPixels for 1440p (144) and 4K+ (168) displays
              </span>
            </div>
          </div>

          <div class="switch-row">
            <button
              class="switch"
              class:active={waylandDriver}
              onclick={() => (waylandDriver = !waylandDriver)}
              aria-label="Enable Wayland driver"
            >
              <span class="switch-thumb"></span>
            </button>
            <div class="switch-text">
              <span class="switch-title">Native Wayland Driver</span>
              <span class="switch-sub">
                Experimental — not generally recommended unless tested
              </span>
            </div>
          </div>
        </div>

        <div class="checklist-section">
          <h4>Video Codecs</h4>
          <div class="checklist-grid">
            {#each runtimeStore.codecCatalog as codec (codec.id)}
              {@const locked =
                formMode === 'edit' &&
                Boolean(editingPrefix?.codecs.includes(codec.id))}
              <label class="check-card" class:locked>
                <input
                  type="checkbox"
                  checked={Boolean(selectedCodecs[codec.id])}
                  disabled={locked}
                  onchange={() => toggleCodec(codec.id)}
                />
                <div class="check-meta">
                  <span class="check-title">
                    {codec.name}
                    {#if locked}
                      <span class="installed-tag">Installed</span>
                    {/if}
                  </span>
                  <span class="check-desc">{codec.description}</span>
                </div>
              </label>
            {/each}
          </div>
        </div>

        <div class="checklist-section">
          <h4>Winetricks</h4>
          <div class="checklist-grid">
            {#each runtimeStore.winetrickPresets as preset (preset.id)}
              {@const locked =
                formMode === 'edit' &&
                Boolean(editingPrefix?.winetricks.includes(preset.id))}
              <label class="check-card" class:locked>
                <input
                  type="checkbox"
                  checked={Boolean(selectedWinetricks[preset.id])}
                  disabled={locked}
                  onchange={() => toggleWinetrick(preset.id)}
                />
                <div class="check-meta">
                  <span class="check-title">
                    {preset.name}
                    {#if locked}
                      <span class="installed-tag">Installed</span>
                    {/if}
                  </span>
                  <span class="check-desc">{preset.description}</span>
                </div>
              </label>
            {/each}
          </div>

          <div class="field-group custom-tricks-group">
            <label for="custom-winetricks">
              Custom Winetricks Verbs (space-separated)
            </label>
            <input
              id="custom-winetricks"
              type="text"
              bind:value={customWinetricks}
              placeholder="e.g. gdiplus dotnet48"
            />
          </div>
        </div>
      </div>

      <footer class="modal-footer">
        <button class="action-btn" onclick={closeFormModal}>Cancel</button>
        <button
          class="primary-btn"
          onclick={submitPrefixForm}
          disabled={!selectedRunnerPath ||
            Boolean(runtimeStore.activeTask?.running)}
        >
          {formMode === 'create' ? 'Create Prefix' : 'Apply Changes'}
        </button>
      </footer>
    </section>
  {/if}
</section>

<!-- Rename Prefix Dialog -->
<Dialog
  show={renameModalOpen}
  close={() => {
    renameModalOpen = false;
    renameSource = null;
  }}
>
  {#snippet header()}
    Rename Prefix
  {/snippet}

  <div class="rename-form">
    <div class="field-group">
      <label for="rename-prefix-input">New Prefix Name</label>
      <input
        id="rename-prefix-input"
        type="text"
        bind:value={renameValue}
        onkeydown={(e) => e.key === 'Enter' && submitRename()}
      />
    </div>
    <div class="rename-actions">
      <button
        class="action-btn"
        onclick={() => {
          renameModalOpen = false;
          renameSource = null;
        }}
      >
        Cancel
      </button>
      <button
        class="primary-btn"
        onclick={submitRename}
        disabled={renaming || !renameValue.trim()}
      >
        {renaming ? 'Renaming...' : 'Rename'}
      </button>
    </div>
  </div>
</Dialog>

{#if deleteTarget}
  <ConfirmDialog
    bind:isOpen={deleteDialogOpen}
    title="Delete Prefix"
    isDanger
    confirmText="Delete"
    onConfirm={confirmDelete}
    message={deleteTarget.used_by_games.length > 0
      ? `Are you sure you want to permanently delete prefix <i class="danger-highlight">${deleteTarget.name}</i> and all files in its drive_c? It is currently used by: <b>${deleteTarget.used_by_games.join(', ')}</b>.`
      : `Are you sure you want to permanently delete prefix <i class="danger-highlight">${deleteTarget.name}</i> and all files in its drive_c?`}
  />
{/if}

<ImportPrefixDialog
  isOpen={importModalOpen}
  onClose={() => (importModalOpen = false)}
/>

<style>
  .prefixes-layout {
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

  .primary-btn {
    border: none;
    border-radius: var(--small-radius);
    background: var(--primary);
    color: #fff;
    padding: 0.5rem 0.95rem;
    font-size: 0.88rem;
    font-weight: 600;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    transition: filter 0.2s ease;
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
    border-radius: var(--small-radius);
    background: rgba(255, 255, 255, 0.04);
    color: var(--main-text);
    padding: 0.45rem 0.8rem;
    font-size: 0.84rem;
    font-weight: 500;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    transition: background-color 0.2s ease;
  }

  .action-btn:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.09);
  }

  .action-btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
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

  .icon-action-btn.danger {
    color: #f7768e;
  }

  .icon-action-btn.danger:hover {
    background: rgba(247, 118, 142, 0.15);
    border-color: rgba(247, 118, 142, 0.4);
  }

  .search-box {
    position: relative;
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

  .empty-box {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    padding: 2.25rem 1rem;
    gap: 0.45rem;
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
    max-width: 480px;
  }

  .prefix-list {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .prefix-card {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 1rem;
    padding: 1rem 1.15rem;
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 8px;
    flex-wrap: wrap;
  }

  .prefix-card:hover {
    border-color: rgba(255, 255, 255, 0.18);
  }

  .prefix-main {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    flex: 1;
    min-width: 260px;
  }

  .prefix-title-row {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .prefix-name {
    font-size: 1rem;
    font-weight: 600;
    color: var(--main-text);
  }

  .prefix-meta-line {
    display: flex;
    flex-wrap: wrap;
    gap: 0.75rem;
    font-size: 0.8rem;
    color: var(--secondary-text);
    align-items: center;
  }

  .prefix-meta-line i {
    margin-right: 0.3rem;
    opacity: 0.8;
  }

  .mono-path {
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', 'Courier New', monospace;
    font-size: 0.74rem;
    opacity: 0.75;
    word-break: break-all;
  }

  .prefix-pills,
  .games-usage {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
    align-items: center;
    margin-top: 0.15rem;
  }

  .badge {
    font-size: 0.72rem;
    font-weight: 600;
    padding: 0.12rem 0.5rem;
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

  .arch-badge {
    background: rgba(224, 175, 104, 0.16);
    color: #e0af68;
    border-color: rgba(224, 175, 104, 0.35);
  }

  .warn-badge {
    background: rgba(247, 118, 142, 0.16);
    color: #f7768e;
    border-color: rgba(247, 118, 142, 0.35);
  }

  .pill {
    font-size: 0.72rem;
    padding: 0.12rem 0.45rem;
    border-radius: 4px;
    border: 1px solid rgba(255, 255, 255, 0.1);
  }

  .codec-pill {
    background: rgba(158, 206, 106, 0.12);
    color: #9ece6a;
    border-color: rgba(158, 206, 106, 0.3);
  }

  .trick-pill {
    background: rgba(122, 162, 247, 0.12);
    color: #7aa2f7;
    border-color: rgba(122, 162, 247, 0.3);
  }

  .tweak-pill {
    background: rgba(255, 255, 255, 0.06);
    color: var(--main-text);
  }

  .usage-label {
    font-size: 0.76rem;
    color: var(--secondary-text);
  }

  .game-chip {
    background: rgba(255, 255, 255, 0.05);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: 4px;
    padding: 0.1rem 0.45rem;
    font-size: 0.74rem;
    color: var(--main-text);
  }

  .prefix-actions {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    flex-shrink: 0;
  }

  .tools-menu-wrap {
    position: relative;
  }

  .tools-menu {
    position: absolute;
    right: 0;
    top: calc(100% + 4px);
    min-width: 185px;
    background: var(--main-background);
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: var(--small-radius);
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.45);
    padding: 0.4rem;
    z-index: 20;
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }

  .menu-item {
    border: none;
    background: transparent;
    color: var(--main-text);
    padding: 0.5rem 0.65rem;
    border-radius: var(--small-radius);
    font-size: 0.84rem;
    display: flex;
    align-items: center;
    gap: 0.6rem;
    cursor: pointer;
    text-align: left;
  }

  .menu-item:hover {
    background: var(--accent);
  }

  .menu-item i {
    width: 14px;
    text-align: center;
    opacity: 0.8;
  }

  .menu-divider {
    height: 1px;
    background: rgba(255, 255, 255, 0.08);
    margin: 0.25rem 0;
  }

  /* Create/Edit Modal */
  .modal {
    position: fixed;
    inset: 0;
    z-index: 40;
    display: flex;
    justify-content: center;
    align-items: center;
    background: rgba(0, 0, 0, 0.65);
    opacity: 0;
    pointer-events: none;
    transition: opacity 0.2s ease-in-out;
  }

  .modal.open {
    opacity: 1;
    pointer-events: all;
  }

  .modal__content {
    background: var(--main-background);
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: var(--big-radius);
    width: 680px;
    max-width: 92%;
    max-height: 88vh;
    display: flex;
    flex-direction: column;
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.5);
  }

  .modal-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 1rem 1.25rem;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
  }

  .modal-header h3 {
    margin: 0;
    font-size: 1.2rem;
    color: var(--main-text);
  }

  .close-btn {
    color: var(--secondary-text);
    cursor: pointer;
  }

  .close-btn:hover {
    color: var(--main-text);
  }

  .modal-body {
    padding: 1.15rem 1.25rem;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 1.1rem;
  }

  .modal-footer {
    padding: 0.9rem 1.25rem;
    border-top: 1px solid rgba(255, 255, 255, 0.08);
    display: flex;
    justify-content: flex-end;
    gap: 0.65rem;
  }

  .field-group {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .field-group label {
    font-size: 0.85rem;
    font-weight: 600;
    color: var(--main-text);
  }

  .field-group input,
  .field-group select {
    background: var(--accent);
    border: 1.5px solid rgba(255, 255, 255, 0.12);
    border-radius: 8px;
    padding: 0.55rem 0.75rem;
    color: var(--main-text);
    font-size: 0.88rem;
  }

  .field-group input:focus,
  .field-group select:focus {
    outline: none;
    border-color: var(--primary);
  }

  .field-group select option {
    background: var(--accent);
    color: var(--main-text);
  }

  .field-hint {
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', 'Courier New', monospace;
    font-size: 0.74rem;
    color: var(--secondary-text);
    opacity: 0.8;
    word-break: break-all;
  }

  .toggles-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
    gap: 0.75rem;
  }

  .switch-row {
    display: flex;
    align-items: flex-start;
    gap: 0.7rem;
    padding: 0.65rem 0.75rem;
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 8px;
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
    flex-shrink: 0;
    margin-top: 2px;
  }

  .switch:disabled {
    opacity: 0.45;
    cursor: not-allowed;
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

  .switch-text {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }

  .switch-title {
    font-size: 0.85rem;
    font-weight: 600;
    color: var(--main-text);
  }

  .switch-sub {
    font-size: 0.74rem;
    color: var(--secondary-text);
    line-height: 1.3;
  }

  .checklist-section {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }

  .checklist-section h4 {
    margin: 0;
    font-size: 0.92rem;
    font-weight: 600;
    color: var(--main-text);
  }

  .checklist-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
    gap: 0.55rem;
  }

  .check-card {
    display: flex;
    align-items: flex-start;
    gap: 0.6rem;
    padding: 0.6rem 0.75rem;
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 8px;
    cursor: pointer;
    transition: border-color 0.2s ease;
  }

  .check-card:hover:not(.locked) {
    border-color: rgba(255, 255, 255, 0.2);
  }

  .check-card.locked {
    opacity: 0.7;
    cursor: default;
  }

  .check-card input[type='checkbox'] {
    margin-top: 3px;
    accent-color: var(--primary);
    flex-shrink: 0;
  }

  .check-meta {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }

  .check-title {
    font-size: 0.84rem;
    font-weight: 600;
    color: var(--main-text);
    display: flex;
    align-items: center;
    gap: 0.4rem;
  }

  .installed-tag {
    font-size: 0.68rem;
    padding: 0.05rem 0.35rem;
    border-radius: 4px;
    background: rgba(158, 206, 106, 0.16);
    color: #9ece6a;
  }

  .check-desc {
    font-size: 0.73rem;
    color: var(--secondary-text);
    line-height: 1.3;
  }

  .custom-tricks-group {
    margin-top: 0.25rem;
  }

  .rename-form {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .rename-actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.6rem;
  }
</style>
