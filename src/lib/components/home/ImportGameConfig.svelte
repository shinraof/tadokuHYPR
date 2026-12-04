<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import { platform } from '@tauri-apps/plugin-os';
  import { toast } from 'svelte-sonner';
  import Checkbox from '$lib/components/Checkbox.svelte';
  import InfoNote from '$lib/components/InfoNote.svelte';
  import * as runtimeService from '$lib/services/runtime.service';
  import { gamesStore } from '$lib/stores/games.svelte';
  import { runtimeStore } from '$lib/stores/runtime.svelte';
  import { pickExecutable, pickImage } from '$lib/util';
  import type { ConfigImportPreview, Novel, RunnerSource } from '$lib/types';

  type Props = {
    closeModal: () => void;
    existingGame?: Novel;
  };

  let { closeModal, existingGame }: Props = $props();

  const isLinux = platform() === 'linux';

  const SOURCE_LABELS: Record<RunnerSource, string> = {
    proton_ge: 'Proton-GE',
    proton_salkim: 'Proton-Salkim',
    proton_cachyos: 'Proton-CachyOS',
    wine_kron4ek: 'Wine (Kron4ek)',
  };

  let selectedFilePath = $state('');
  let inspecting = $state(false);
  let preview = $state<ConfigImportPreview | null>(null);

  // Editable fields for new game imports
  let title = $state('');
  let altTitle = $state('');
  let description = $state('');
  let vndbId = $state('');
  let lookingUpVndb = $state(false);
  let isNsfw = $state(false);
  let exePath = $state('');
  let coverOverride = $state('');
  let includeCharacters = $state(false);
  let updateExisting = $state(true);

  // Prefix / launcher options
  let targetPrefixName = $state('');
  let reuseExistingPrefix = $state(true);
  let runnerPathOverride = $state('');
  let skipPrefixProvisioning = $state(false);
  let registerEnvPresets = $state(true);
  let submitting = $state(false);

  function normalizeVndbIdLocal(raw: string): string | null {
    const trimmed = raw.trim();
    if (!trimmed) return null;
    const stripped = trimmed
      .replace(/^https?:\/\/vndb\.org\//i, '')
      .replace(/^vndb\.org\//i, '')
      .split(/[/?#]/)[0]
      .toLowerCase();
    return /^v\d+$/.test(stripped) ? stripped : null;
  }

  const normalizedVndb = $derived(normalizeVndbIdLocal(vndbId));

  const matchedExistingId = $derived.by(() => {
    if (existingGame) return existingGame.id;
    if (normalizedVndb && gamesStore.getById(normalizedVndb)) {
      return normalizedVndb;
    }
    return preview?.existing_game_id ?? null;
  });

  const existingMatchedGame = $derived(
    matchedExistingId ? gamesStore.getById(matchedExistingId) : undefined,
  );

  const typedPrefixExists = $derived.by(() => {
    if (!isLinux) return false;
    const trimmed = targetPrefixName.trim();
    if (!trimmed) return false;
    return runtimeStore.prefixes.some((p) => p.name === trimmed);
  });

  const targetSummary = $derived.by(() => {
    const target = preview?.game?.launch_config.target;
    if (!target) return '';
    if (target.type === 'native') return 'Native';
    if (target.type === 'prefix') return `Prefix: ${target.value}`;
    return `Emulator: ${target.value.toUpperCase()}`;
  });

  const envEntries = $derived(
    Object.entries(preview?.game?.launch_config.env_vars ?? {}),
  );

  const dllEntries = $derived(
    Object.entries(preview?.game?.launch_config.dll_overrides ?? {}),
  );

  const pc98Summary = $derived.by(() => {
    const pc98 = preview?.game?.launch_config.pc98;
    if (!pc98) return [];
    const items: string[] = [];
    if (pc98.model) items.push(`Model: ${pc98.model}`);
    if (pc98.base_clock) items.push(`Clock: ${pc98.base_clock}`);
    if (pc98.cpu_multiplier) items.push(`Mult: x${pc98.cpu_multiplier}`);
    if (pc98.ram_size) items.push(`RAM: ${pc98.ram_size} MB`);
    if (pc98.sound_board) items.push(`Sound: ${pc98.sound_board}`);
    if (pc98.gdc) items.push(`GDC: ${pc98.gdc}`);
    return items;
  });

  const isPs3Target = $derived(
    preview?.game?.launch_config.target.type === 'emulator' &&
      preview.game.launch_config.target.value === 'ps3',
  );

  async function pickConfigJson() {
    const picked = await open({
      multiple: false,
      directory: false,
      title: 'Select TadokuHYPR or LVNM Config JSON',
      filters: [
        { name: 'JSON Config', extensions: ['json'] },
        { name: 'All Files', extensions: ['*'] },
      ],
    });

    if (typeof picked !== 'string' || !picked) return;

    selectedFilePath = picked;
    inspecting = true;
    const inspected = await runtimeStore.inspectConfigFile(picked);
    inspecting = false;

    if (!inspected) {
      preview = null;
      return;
    }

    preview = inspected;
    if (inspected.game) {
      title = inspected.game.title;
      altTitle = inspected.game.alt_title ?? '';
      description = inspected.game.description ?? '';
      vndbId = inspected.game.id ?? '';
      isNsfw = inspected.game.is_nsfw;
      coverOverride = inspected.game.cover_source_url ?? '';
      exePath = '';
      includeCharacters = false;
      updateExisting = Boolean(existingGame || inspected.existing_game_id);
    }

    targetPrefixName = inspected.prefix?.name ?? '';
    reuseExistingPrefix = true;
    runnerPathOverride = '';
    skipPrefixProvisioning = false;
  }

  async function handleVndbLookup() {
    const id = normalizeVndbIdLocal(vndbId);
    if (!id) {
      toast.error('Enter a valid VNDB ID like v12345.');
      return;
    }

    lookingUpVndb = true;
    try {
      const res = await runtimeService.fetchVnById(id);
      if (!res) {
        toast.info(`No VNDB entry found for ${id}.`);
        return;
      }
      vndbId = res.id;
      title = res.title;
      altTitle = res.alttitle ?? altTitle;
      if (res.description) {
        description = res.description;
      }
      if (res.image?.url) {
        coverOverride = res.image.url;
        isNsfw = res.image.sexual > 0.5;
      }
      toast.success(`Loaded VNDB metadata for ${res.title}`);
    } catch (error) {
      console.error('VNDB lookup failed:', error);
      toast.error(`VNDB lookup failed: ${error}`);
    } finally {
      lookingUpVndb = false;
    }
  }

  async function handlePickExe() {
    const file = await pickExecutable();
    if (file) {
      exePath = file;
    }
  }

  async function handlePickCover() {
    const img = await pickImage();
    if (img) {
      coverOverride = img;
    }
  }

  async function handleSubmit() {
    if (!preview || !preview.has_game || !selectedFilePath) {
      toast.error('Please select a valid game config JSON file first.');
      return;
    }

    const applyToId = existingGame
      ? existingGame.id
      : updateExisting && matchedExistingId
        ? matchedExistingId
        : null;

    if (!applyToId) {
      if (!title.trim()) {
        toast.error('Game title cannot be empty.');
        return;
      }
      if (!exePath.trim()) {
        toast.error(
          isPs3Target
            ? 'Please enter the PS3 Game ID (e.g. BLJM60525).'
            : 'Please select the game executable or ROM file.',
        );
        return;
      }
    }

    if (
      isLinux &&
      preview.prefix &&
      !skipPrefixProvisioning &&
      !typedPrefixExists &&
      preview.prefix_status.status === 'will_create' &&
      preview.prefix_status.runner_status.status === 'unresolvable' &&
      !runnerPathOverride.trim()
    ) {
      toast.error(
        'Runner could not be resolved automatically; select an installed runner override.',
      );
      return;
    }

    submitting = true;
    const req = {
      file_path: selectedFilePath,
      title: existingGame ? existingGame.title : title.trim(),
      alt_title: altTitle.trim() || null,
      description: description.trim() || null,
      vndb_id: normalizedVndb,
      is_nsfw: isNsfw,
      exe_file_path: existingGame ? existingGame.exe_file_path : exePath.trim(),
      process_file_path: null,
      cover_image_url_or_path: coverOverride.trim() || null,
      include_characters: !applyToId && Boolean(normalizedVndb) && includeCharacters,
      existing_game_id: applyToId,
      target_prefix_name: targetPrefixName.trim() || null,
      runner_path_override: runnerPathOverride.trim() || null,
      reuse_existing_prefix: reuseExistingPrefix,
      skip_prefix_provisioning: !isLinux || skipPrefixProvisioning,
      register_env_presets: isLinux && registerEnvPresets,
    };

    closeModal();
    await runtimeStore.importGameConfig(req);
    submitting = false;
  }
</script>

<div class="import-wrapper">
  <div class="file-picker-row">
    <button
      type="button"
      class="pick-btn"
      onclick={pickConfigJson}
      disabled={inspecting || submitting}
    >
      <i class={inspecting ? 'fa-solid fa-spinner fa-spin' : 'fa-solid fa-file-import'}></i>
      {selectedFilePath ? 'Change Config JSON…' : 'Select Config JSON…'}
    </button>

    {#if preview}
      <span class="format-badge">
        {preview.source_format === 'tadoku_v1_game'
          ? 'TadokuHYPR v1'
          : preview.source_format === 'lvnm_game'
            ? 'LVNM JSON'
            : 'Prefix Only'}
      </span>
    {/if}
  </div>

  {#if selectedFilePath}
    <div class="selected-path" title={selectedFilePath}>
      <i class="fa-regular fa-file-lines"></i>
      <span>{selectedFilePath}</span>
    </div>
  {/if}

  {#if preview && !preview.has_game}
    <InfoNote>
      This file is a standalone prefix configuration without a game entry. Use
      Runtime → Prefixes → Import Prefix to provision it.
    </InfoNote>
  {:else if preview && preview.has_game && preview.game}
    {#if existingGame}
      <InfoNote>
        Applying launch configuration{preview.prefix && isLinux ? ' and prefix setup' : ''} to
        <strong> {existingGame.title}</strong>. Your playtime, notes, cover, and executable
        path will be preserved.
      </InfoNote>
    {:else}
      <div class="section-card">
        <div class="card-title">Game Information</div>

        <label class="field-label" for="import-title">
          Title <span class="required">*</span>
        </label>
        <input
          id="import-title"
          class="text-input"
          type="text"
          bind:value={title}
          placeholder="Visual novel title"
        />

        <label class="field-label" for="import-vndb">
          VNDB ID <span class="optional">(optional)</span>
        </label>
        <div class="inline-row">
          <input
            id="import-vndb"
            class="text-input"
            type="text"
            bind:value={vndbId}
            placeholder="e.g. v12345"
          />
          <button
            type="button"
            class="secondary-btn"
            onclick={handleVndbLookup}
            disabled={lookingUpVndb || !normalizedVndb}
          >
            <i
              class={lookingUpVndb
                ? 'fa-solid fa-spinner fa-spin'
                : 'fa-solid fa-magnifying-glass'}
            ></i>
            Lookup VNDB
          </button>
        </div>

        {#if existingMatchedGame}
          <div class="existing-box">
            <InfoNote>
              Game '{existingMatchedGame.title}' ({existingMatchedGame.id}) is already in your
              library.
            </InfoNote>
            <Checkbox
              id="import-update-existing"
              label="Update existing game's launch config only (keep playtime & notes)"
              bind:checked={updateExisting}
            />
          </div>
        {/if}

        {#if !(existingMatchedGame && updateExisting)}
          <label class="field-label" for="import-exe">
            {isPs3Target ? 'PS3 Game ID *' : 'Executable / ROM Path *'}
          </label>
          {#if isPs3Target}
            <input
              id="import-exe"
              class="text-input"
              type="text"
              bind:value={exePath}
              placeholder="e.g. BLJM60525 or NPJB00123"
            />
          {:else}
            <div class="inline-row">
              <input
                id="import-exe"
                class="text-input"
                type="text"
                bind:value={exePath}
                placeholder="Path to game .exe or ROM"
              />
              <button type="button" class="secondary-btn" onclick={handlePickExe}>
                Browse…
              </button>
            </div>
          {/if}

          <div class="checkbox-row-wrap">
            <Checkbox
              id="import-nsfw"
              label="Mark as NSFW"
              bind:checked={isNsfw}
            />
            {#if normalizedVndb}
              <Checkbox
                id="import-chars"
                label="Download Characters from VNDB"
                bind:checked={includeCharacters}
              />
            {/if}
          </div>

          <button
            type="button"
            class="secondary-btn full-width"
            onclick={handlePickCover}
          >
            <i class="fa-solid fa-image"></i>
            {coverOverride ? 'Change Cover Image' : 'Select Local Cover (optional)'}
          </button>
          {#if coverOverride}
            <p class="tiny-hint" title={coverOverride}>{coverOverride}</p>
          {/if}
        {/if}
      </div>
    {/if}

    <div class="section-card">
      <div class="card-title">Launch Settings Preview</div>

      <div class="pill-list">
        <span class="pill accent">{targetSummary}</span>
        {#if preview.game.launch_config.gamescope.enabled}
          <span class="pill">
            Gamescope: {preview.game.launch_config.gamescope.parameters || 'default'}
          </span>
        {/if}
        {#if preview.game.launch_config.umu_gameid !== 'umu-default'}
          <span class="pill">UMU: {preview.game.launch_config.umu_gameid}</span>
        {/if}
        {#if preview.game.launch_config.umu_store !== 'none'}
          <span class="pill">Store: {preview.game.launch_config.umu_store}</span>
        {/if}
        {#if preview.game.launch_config.disable_network}
          <span class="pill">Offline Sandbox</span>
        {/if}
      </div>

      {#if envEntries.length > 0}
        <div class="kv-block">
          <span class="kv-label">Environment Variables</span>
          <div class="pill-list">
            {#each envEntries as [k, v] (k)}
              <span class="pill mono">{k}={v}</span>
            {/each}
          </div>
          {#if isLinux}
            <div class="preset-check">
              <Checkbox
                id="import-reg-presets"
                label="Save unknown env vars as reusable presets"
                bind:checked={registerEnvPresets}
              />
            </div>
          {/if}
        </div>
      {/if}

      {#if dllEntries.length > 0}
        <div class="kv-block">
          <span class="kv-label">DLL Overrides</span>
          <div class="pill-list">
            {#each dllEntries as [k, v] (k)}
              <span class="pill mono">{k}={v}</span>
            {/each}
          </div>
        </div>
      {/if}

      {#if preview.game.launch_config.args}
        <div class="kv-block">
          <span class="kv-label">Arguments</span>
          <span class="mono-text">{preview.game.launch_config.args}</span>
        </div>
      {/if}

      {#if preview.game.launch_config.pre_launch_args}
        <div class="kv-block">
          <span class="kv-label">Wrapper / Pre-launch Args</span>
          <span class="mono-text">{preview.game.launch_config.pre_launch_args}</span>
        </div>
      {/if}

      {#if pc98Summary.length > 0}
        <div class="kv-block">
          <span class="kv-label">PC-98 Overrides</span>
          <div class="pill-list">
            {#each pc98Summary as item (item)}
              <span class="pill">{item}</span>
            {/each}
          </div>
        </div>
      {/if}
    </div>

    {#if preview.prefix}
      <div class="section-card">
        <div class="card-title">Prefix &amp; Runner</div>

        {#if !isLinux}
          <InfoNote>
            Wine/Proton prefix provisioning is only supported on Linux. This game will import
            as Native{preview.game.launch_config.target.type === 'emulator'
              ? ` (${preview.game.launch_config.target.value.toUpperCase()})`
              : ''}.
          </InfoNote>
        {:else}
          <div class="pill-list">
            <span class="pill accent">
              {preview.prefix.runner_type === 'proton' ? 'Proton' : 'Wine'}
              ({preview.prefix.arch})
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

          <div class="skip-check">
            <Checkbox
              id="import-skip-prefix"
              label="Skip prefix creation (import game config as Native only)"
              bind:checked={skipPrefixProvisioning}
            />
          </div>

          {#if !skipPrefixProvisioning}
            <label class="field-label" for="import-prefix-name">
              Target Prefix Name
            </label>
            <input
              id="import-prefix-name"
              class="text-input"
              type="text"
              bind:value={targetPrefixName}
              placeholder="Prefix name"
            />

            {#if typedPrefixExists}
              <div class="status-banner ok">
                <i class="fa-solid fa-circle-check"></i>
                <span>Prefix '{targetPrefixName}' already exists locally.</span>
              </div>
              <Checkbox
                id="import-reuse-prefix"
                label="Reuse existing prefix without recreating"
                bind:checked={reuseExistingPrefix}
              />
            {:else if preview.prefix_status.status === 'will_create'}
              {@const rs = preview.prefix_status.runner_status}
              {#if rs.status === 'installed'}
                <div class="status-banner ok">
                  <i class="fa-solid fa-circle-check"></i>
                  <span>Runner '{rs.runner_name}' is already installed.</span>
                </div>
              {:else if rs.status === 'downloadable'}
                <div class="status-banner info">
                  <i class="fa-solid fa-cloud-arrow-down"></i>
                  <span>
                    Will download <strong>{rs.runner_name}</strong> from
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
                <p class="tiny-warn">{preview.prefix_status.fonts_warning}</p>
              {/if}

              <label class="field-label" for="import-runner-override">
                Runner Override <span class="optional">(optional)</span>
              </label>
              <select
                id="import-runner-override"
                class="text-input"
                bind:value={runnerPathOverride}
              >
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
            {/if}
          {/if}
        {/if}
      </div>
    {/if}

    {#if preview.warnings.length > 0}
      <div class="warnings-box">
        {#each preview.warnings as w (w)}
          <div class="warning-line">
            <i class="fa-solid fa-triangle-exclamation"></i>
            <span>{w}</span>
          </div>
        {/each}
      </div>
    {/if}

    <button
      type="button"
      class="save-button"
      onclick={handleSubmit}
      disabled={submitting || inspecting}
    >
      {existingGame || (existingMatchedGame && updateExisting)
        ? 'Apply Config'
        : 'Import & Provision'}
    </button>
  {/if}
</div>

<style>
  .import-wrapper {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    max-height: 68vh;
    overflow-y: auto;
    padding-right: 4px;
  }

  .file-picker-row {
    display: flex;
    align-items: center;
    gap: 0.65rem;
  }

  .pick-btn {
    flex: 1;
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
    transition: background-color 0.2s ease;
  }

  .pick-btn:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent), white 10%);
  }

  .format-badge {
    padding: 0.3rem 0.6rem;
    border-radius: var(--small-radius);
    background: color-mix(in srgb, var(--primary) 20%, var(--accent));
    color: var(--primary);
    font-size: 12px;
    font-weight: 600;
    white-space: nowrap;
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

  .section-card {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding: 0.75rem;
    border-radius: var(--small-radius);
    background: color-mix(in srgb, var(--accent), transparent 45%);
    border: 1px solid rgba(255, 255, 255, 0.06);
  }

  .card-title {
    font-size: 12px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--secondary-text);
  }

  .field-label {
    font-size: 12px;
    color: var(--secondary-text);
    margin-top: 2px;
  }

  .required {
    color: var(--primary);
  }

  .optional {
    opacity: 0.65;
  }

  .text-input {
    width: 100%;
    background: var(--main-background);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: var(--small-radius);
    padding: 0.45rem 0.65rem;
    color: var(--main-text);
    font-size: 13px;
    box-sizing: border-box;
    font-family: inherit;
  }

  .text-input:focus {
    outline: none;
    border-color: var(--primary);
  }

  .inline-row {
    display: flex;
    gap: 0.45rem;
    align-items: center;
  }

  .secondary-btn {
    border: 1px solid rgba(255, 255, 255, 0.1);
    background: var(--accent);
    color: var(--main-text);
    border-radius: var(--small-radius);
    padding: 0.45rem 0.7rem;
    font-size: 12px;
    cursor: pointer;
    white-space: nowrap;
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    justify-content: center;
  }

  .secondary-btn:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent), white 10%);
  }

  .secondary-btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .full-width {
    width: 100%;
  }

  .existing-box {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    margin-top: 0.25rem;
  }

  .checkbox-row-wrap {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    margin: 0.2rem 0;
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

  .pill.mono,
  .mono-text {
    font-family: monospace;
    font-size: 11px;
  }

  .kv-block {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .kv-label {
    font-size: 11px;
    color: var(--secondary-text);
  }

  .preset-check,
  .skip-check {
    margin-top: 0.2rem;
  }

  .status-banner {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.45rem 0.65rem;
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

  .tiny-hint {
    margin: 0;
    font-size: 11px;
    color: var(--secondary-text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tiny-warn {
    margin: 0;
    font-size: 11px;
    color: #e0af68;
  }

  .warnings-box {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    padding: 0.55rem 0.7rem;
    border-radius: var(--small-radius);
    background: rgba(224, 175, 104, 0.1);
    color: #e0af68;
    font-size: 12px;
  }

  .warning-line {
    display: flex;
    align-items: flex-start;
    gap: 0.45rem;
  }

  .save-button {
    border: 0;
    background: var(--primary);
    color: #fff;
    border-radius: var(--small-radius);
    padding: 0.6rem;
    font-size: 16px;
    font-weight: 600;
    cursor: pointer;
    transition: filter 0.2s ease;
  }

  .save-button:hover:not(:disabled) {
    filter: brightness(0.92);
  }

  .save-button:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
</style>
