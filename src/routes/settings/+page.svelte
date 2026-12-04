<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { SvelteMap } from 'svelte/reactivity';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { getVersion } from '@tauri-apps/api/app';
  import {
    THEMES,
    COLOR_SWATCHES,
    ANIMATION_DELAY_LONG_MS,
    ANIMATION_DELAY_SHORT_MS,
    DEFAULT_CATEGORIES,
  } from '$lib/constants';
  import type {
    ColorSwatch,
    DeviceCodeInfo,
    PlaytimeMode,
    PlaytimeDisplayMode,
    DiscordPresenceMode,
    RuntimePaths,
    Theme,
  } from '$lib/types';
  import { appLogDir } from '@tauri-apps/api/path';
  import { open } from '@tauri-apps/plugin-dialog';
  import { openUrl, revealItemInDir } from '@tauri-apps/plugin-opener';
  import { platform } from '@tauri-apps/plugin-os';
  import InfoNote from '$lib/components/InfoNote.svelte';
  import { runtimeStore } from '$lib/stores/runtime.svelte';
  import { toast } from 'svelte-sonner';

  const EXSTATIC_GITHUB_URL =
    'https://github.com/Eroge-Abyss/exSTATic-REMASTERED';

  let appVersion = $state<string>();
  let selectedTheme = $state<string>(settingsStore.themeSettings.theme);
  let customColor = $state<string>(settingsStore.themeSettings.accentColor);
  let useCustomColor = $state<boolean>(
    settingsStore.themeSettings.useCustomColor,
  );
  let themeMap = new SvelteMap<string, Theme>();

  const selectHandlers: Record<string, () => void> = {};

  let colorOptionsVisible = $state<boolean>(false);
  let selectedPresenceMode = $state<DiscordPresenceMode>(
    settingsStore.discordPresenceMode,
  );
  let playtimeMode = $state<PlaytimeMode>(settingsStore.playtimeMode);
  let playtimeDisplayMode = $state<PlaytimeDisplayMode>(
    settingsStore.playtimeDisplayMode,
  );

  let newCategoryName = $state('');

  async function addCategory() {
    const trimmed = newCategoryName.trim();
    if (!trimmed) return;
    if (settingsStore.categories.includes(trimmed)) {
      toast.error('Category already exists');
      return;
    }
    const updated = [...settingsStore.categories, trimmed];
    await settingsStore.setCategories(updated);
    newCategoryName = '';
    toast.success('Category added');
  }

  async function removeCategory(category: string) {
    const updated = settingsStore.categories.filter((c) => c !== category);
    await settingsStore.setCategories(updated);
    // Also remove from selected filters if it was there
    if (settingsStore.selectedCategories.includes(category)) {
      await settingsStore.setSelectedCategories(
        settingsStore.selectedCategories.filter((c) => c !== category),
      );
    }
    toast.success('Category removed');
  }

  async function resetCategories() {
    await settingsStore.setCategories([...DEFAULT_CATEGORIES]);
    toast.success('Categories reset to defaults');
  }

  $effect(() => {
    if (THEMES.length > 0) {
      const newMap = new SvelteMap<string, Theme>();
      THEMES.forEach((THEMES) => {
        newMap.set(THEMES.id, THEMES);
        selectHandlers[THEMES.id] = () => selectTheme(THEMES.id);
      });
      themeMap = newMap;
    }
  });

  $effect(() => {
    selectedTheme = settingsStore.themeSettings.theme;
    customColor = settingsStore.themeSettings.accentColor;
    useCustomColor = settingsStore.themeSettings.useCustomColor;
    colorOptionsVisible = useCustomColor;
    selectedPresenceMode = settingsStore.discordPresenceMode;
    playtimeDisplayMode = settingsStore.playtimeDisplayMode;
  });

  let previewColor = $derived(
    useCustomColor
      ? customColor
      : themeMap.get(selectedTheme)?.primary || THEMES[0]?.primary || '#1e88e5',
  );

  const isLinux = $derived(platform() === 'linux');
  let refreshingDeps = $state(false);
  let rootFolderDraft = $state<string | null>(null);
  const effectiveRootFolder = $derived(
    rootFolderDraft ?? runtimeStore.savedataSettings.gdrive_root_folder,
  );
  let clientIdDraft = $state<string | null>(null);
  const effectiveClientId = $derived(
    clientIdDraft ?? runtimeStore.savedataSettings.gdrive_client_id,
  );
  let clientSecretInput = $state('');
  let savingGdriveCreds = $state(false);
  let startingDeviceLogin = $state(false);
  let deviceCodeInfo = $state<DeviceCodeInfo | null>(null);
  let loginTaskId = $state<string | null>(null);

  onMount(async () => {
    appVersion = await getVersion();
    await Promise.all([
      runtimeStore.refreshSavedataSettings(),
      runtimeStore.refreshGdriveAuth(),
    ]);
    if (platform() === 'linux') {
      await Promise.all([
        runtimeStore.refreshPaths(),
        runtimeStore.refreshDependencies(),
        runtimeStore.refreshTexthookerSettings(),
      ]);
    }
  });

  onDestroy(() => {
    if (loginTaskId) {
      void runtimeStore.cancelGdriveDeviceLogin(loginTaskId);
    }
  });

  async function browseTexthookerExe(): Promise<void> {
    const selected = await open({
      multiple: false,
      directory: false,
      title: 'Select Texthooker Executable',
    });
    if (typeof selected === 'string' && selected) {
      await runtimeStore.saveTexthookerSettings({
        ...runtimeStore.texthookerSettings,
        path: selected,
      });
    }
  }

  async function browseRuntimeDir(
    field: keyof RuntimePaths,
    title: string,
  ): Promise<void> {
    const selected = await open({
      multiple: false,
      directory: true,
      title,
    });
    if (typeof selected === 'string' && selected) {
      await runtimeStore.saveRuntimePaths({
        ...runtimeStore.runtimePaths,
        [field]: selected,
      });
    }
  }

  async function resetRuntimeDir(field: keyof RuntimePaths): Promise<void> {
    await runtimeStore.saveRuntimePaths({
      ...runtimeStore.runtimePaths,
      [field]: '',
    });
  }

  async function updateRuntimeDir(
    field: keyof RuntimePaths,
    value: string,
  ): Promise<void> {
    await runtimeStore.saveRuntimePaths({
      ...runtimeStore.runtimePaths,
      [field]: value,
    });
  }

  async function refreshDependencies(): Promise<void> {
    refreshingDeps = true;
    await runtimeStore.refreshDependencies();
    refreshingDeps = false;
  }

  async function saveRootFolder(folderName: string): Promise<void> {
    await runtimeStore.saveSavedataSettings({
      ...runtimeStore.savedataSettings,
      gdrive_root_folder: folderName,
    });
    rootFolderDraft = null;
  }

  async function saveGdriveCredentials() {
    savingGdriveCreds = true;
    try {
      const status = await runtimeStore.saveGdriveCredentials(
        effectiveClientId.trim(),
        clientSecretInput.trim() ? clientSecretInput : null,
      );
      if (status) {
        clientIdDraft = null;
        clientSecretInput = '';
      }
      return status;
    } finally {
      savingGdriveCreds = false;
    }
  }

  async function startDeviceLogin(): Promise<void> {
    if (clientIdDraft !== null || clientSecretInput.trim() !== '') {
      const saved = await saveGdriveCredentials();
      if (!saved) return;
    }
    startingDeviceLogin = true;
    const info = await runtimeStore.startGdriveDeviceLogin();
    startingDeviceLogin = false;
    if (!info) return;

    deviceCodeInfo = info;
    const taskId = `gdrive-login-${Date.now()}`;
    loginTaskId = taskId;
    try {
      await runtimeStore.pollGdriveDeviceLogin(
        info.device_code,
        info.interval,
        info.expires_in,
        taskId,
      );
    } finally {
      deviceCodeInfo = null;
      loginTaskId = null;
    }
  }

  async function cancelDeviceLogin(): Promise<void> {
    if (loginTaskId) {
      await runtimeStore.cancelGdriveDeviceLogin(loginTaskId);
    }
    deviceCodeInfo = null;
    loginTaskId = null;
  }

  async function copyUserCode(code: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(code);
      toast.success('Verification code copied');
    } catch (error) {
      toast.error(`Failed to copy verification code: ${error}`);
    }
  }

  async function openVerificationUrl(url: string): Promise<void> {
    try {
      await openUrl(url);
    } catch (error) {
      toast.error(`Failed to open browser: ${error}`);
    }
  }

  function selectTheme(themeId: string): void {
    requestAnimationFrame(() => {
      selectedTheme = themeId;
      settingsStore.updateThemeSettings({ theme: themeId });
    });
  }

  function toggleCustomColor(): void {
    if (useCustomColor) {
      useCustomColor = false;
      settingsStore.updateThemeSettings({ useCustomColor: false });
      setTimeout(() => {
        colorOptionsVisible = false;
      }, ANIMATION_DELAY_LONG_MS);
    } else {
      useCustomColor = true;
      settingsStore.updateThemeSettings({ useCustomColor: true });
      setTimeout(() => {
        colorOptionsVisible = true;
      }, ANIMATION_DELAY_SHORT_MS);
    }
  }

  function selectColor(color: string): void {
    customColor = color;
    useCustomColor = true;
    colorOptionsVisible = true;
    settingsStore.updateThemeSettings({
      accentColor: color,
      useCustomColor: true,
    });
  }

  function handleColorInput(event: Event): void {
    const input = event.target as HTMLInputElement;
    customColor = input.value;
    useCustomColor = true;
    colorOptionsVisible = true;
    settingsStore.updateThemeSettings({
      accentColor: customColor,
      useCustomColor: true,
    });
  }

  async function resetSettings(): Promise<void> {
    try {
      await settingsStore.resetThemeSettings();

      selectedTheme = settingsStore.themeSettings.theme;
      customColor = settingsStore.themeSettings.accentColor;
      useCustomColor = settingsStore.themeSettings.useCustomColor;
      colorOptionsVisible = useCustomColor;

      await settingsStore.setShowRandomButton(true);
      await settingsStore.setDisablePresenceOnNsfw(true);
      await settingsStore.setDiscordPresenceMode('All');
      await settingsStore.setPlaytimeDisplayMode('all');
      await settingsStore.setMinimizeToTrayOnClose(true);

      toast.success('Settings reset successfully');
    } catch (error) {
      console.error('Error resetting settings:', error as Error);
      toast.error(`Failed to reset settings: ${error}`);
    }
  }

  async function openLogsDirectory(): Promise<void> {
    try {
      const logsDir = await appLogDir();
      await revealItemInDir(logsDir);
    } catch (error) {
      console.error('Error opening logs directory:', error as Error);
      toast.error(`Failed to open logs directory: ${error}`);
    }
  }

  let indexedColorSwatches = $derived<ColorSwatch[]>(
    COLOR_SWATCHES.map((color, index) => ({ color, index })),
  );
</script>

<div class="container">
  <div class="content">
    <div class="header">
      <div class="header-content">
        <h1>Settings</h1>
        <p>Customize your Tadoku experience</p>
      </div>
    </div>

    <div class="settings-section">
      <div class="section-header">
        <h2>Theme Selection</h2>
        <p class="section-description">Choose your preferred color theme</p>
      </div>
      <div class="theme-grid">
        {#each THEMES as theme (theme.id)}
          <button
            class="theme-item"
            class:active={selectedTheme === theme.id}
            style="--preview-primary: {theme.primary}; --preview-bg: {theme.background}; --preview-accent: {theme.accent};"
            onclick={() => selectTheme(theme.id)}
          >
            <div class="theme-preview">
              <div class="preview-sidebar"></div>
              <div class="preview-content">
                <div class="preview-card"></div>
                <div class="preview-card"></div>
              </div>
            </div>
            <div class="theme-name">{theme.name}</div>
          </button>
        {/each}
      </div>

      <div class="custom-color-section">
        <div class="switch-container">
          <!-- svelte-ignore a11y_consider_explicit_label -->
          <button
            class="switch"
            class:active={useCustomColor}
            onclick={toggleCustomColor}
          >
            <span class="switch-thumb"></span>
          </button>
          <span class="switch-label">Use custom accent color</span>
        </div>

        <div class="color-options" class:visible={colorOptionsVisible}>
          <div class="color-picker">
            <input
              type="color"
              bind:value={customColor}
              oninput={handleColorInput}
              disabled={!useCustomColor}
            />
            <span>{customColor}</span>
          </div>

          <div class="color-swatches">
            {#each indexedColorSwatches as { color, index } (color)}
              <button
                class="color-swatch"
                style="background-color: {color}; --index: {index};"
                class:active={customColor === color}
                onclick={() => selectColor(color)}
                aria-label={`Select color ${color}`}
              ></button>
            {/each}
          </div>
        </div>

        <div class="preview" class:visible={colorOptionsVisible}>
          <div class="preview-title">Preview</div>
          <div class="preview-button" style="background-color: {previewColor}">
            Button
          </div>
        </div>
      </div>
    </div>

    <div class="settings-section">
      <div class="section-header">
        <h2>Discord Presence</h2>
        <p class="section-description">
          Configure Discord Rich Presence settings
        </p>
      </div>
      <div class="select-container">
        <label for="presence-mode">Mode:</label>
        <select
          id="presence-mode"
          bind:value={selectedPresenceMode}
          onchange={() =>
            settingsStore.setDiscordPresenceMode(selectedPresenceMode)}
        >
          <option value="All">Show Presence for Everything</option>
          <option value="InGame">Show Presence for Games Only</option>
          <option value="None">Disable All Discord Presence</option>
        </select>
      </div>
      <div class="switch-container">
        <!-- svelte-ignore a11y_consider_explicit_label -->
        <button
          class="switch"
          class:active={settingsStore.disablePresenceOnNsfw}
          onclick={() =>
            settingsStore.setDisablePresenceOnNsfw(
              !settingsStore.disablePresenceOnNsfw,
            )}
        >
          <span class="switch-thumb"></span>
        </button>
        <span class="switch-label">Hide image and VNDB link for NSFW games</span
        >
      </div>
      <div class="switch-container">
        <!-- svelte-ignore a11y_consider_explicit_label -->
        <button
          class="switch"
          class:active={settingsStore.showCharsInPresence}
          onclick={() =>
            settingsStore.setShowCharsInPresence(
              !settingsStore.showCharsInPresence,
            )}
        >
          <span class="switch-thumb"></span>
        </button>
        <span class="switch-label">Show read characters in Discord status</span>
      </div>
    </div>

    <div class="settings-section">
      <div class="section-header">
        <h2>App Settings</h2>
        <p class="section-description">General application preferences</p>
      </div>
      <div class="switch-container">
        <!-- svelte-ignore a11y_consider_explicit_label -->
        <button
          class="switch"
          class:active={settingsStore.showRandomButton}
          onclick={() =>
            settingsStore.setShowRandomButton(!settingsStore.showRandomButton)}
        >
          <span class="switch-thumb"></span>
        </button>
        <span class="switch-label">Show random game button in Home page</span>
      </div>

      <div class="switch-container">
        <!-- svelte-ignore a11y_consider_explicit_label -->
        <button
          class="switch"
          class:active={settingsStore.minimizeToTrayOnClose}
          onclick={() =>
            settingsStore.setMinimizeToTrayOnClose(
              !settingsStore.minimizeToTrayOnClose,
            )}
        >
          <span class="switch-thumb"></span>
        </button>
        <span class="switch-label">Minimize to tray on close</span>
      </div>

      <div class="switch-container">
        <!-- svelte-ignore a11y_consider_explicit_label -->
        <button
          class="switch"
          class:active={settingsStore.useJpForTitleTime}
          onclick={() =>
            settingsStore.setUseJpForTitleTime(
              !settingsStore.useJpForTitleTime,
            )}
        >
          <span class="switch-thumb"></span>
        </button>
        <span class="switch-label"
          >Use Japanese for title, Discord presence and time display</span
        >
      </div>

      <div class="switch-container">
        <!-- svelte-ignore a11y_consider_explicit_label -->
        <button
          class="switch"
          class:active={settingsStore.hideNsfwImages}
          onclick={() =>
            settingsStore.setHideNsfwImages(!settingsStore.hideNsfwImages)}
        >
          <span class="switch-thumb"></span>
        </button>
        <span class="switch-label">Hide NSFW images in Home page</span>
      </div>

      <div class="switch-container">
        <!-- svelte-ignore a11y_consider_explicit_label -->
        <button
          class="switch"
          class:active={settingsStore.blurNsfwImages}
          onclick={() =>
            settingsStore.setBlurNsfwImages(!settingsStore.blurNsfwImages)}
        >
          <span class="switch-thumb"></span>
        </button>
        <span class="switch-label">Blur NSFW images (Take Care)</span>
      </div>

      <div class="category-management">
        <div class="category-header">
          <h3>Manage Categories</h3>
          <button class="reset-link" onclick={resetCategories}>
            Reset to defaults
          </button>
        </div>
        <div class="category-list">
          {#each settingsStore.categories as category (category)}
            <div class="category-item">
              <span>{category}</span>
              <button
                class="remove-category"
                onclick={() => removeCategory(category)}
                aria-label="Remove category"
              >
                <i class="fa-solid fa-xmark"></i>
              </button>
            </div>
          {/each}
        </div>
        <div class="add-category">
          <input
            type="text"
            placeholder="New category name..."
            bind:value={newCategoryName}
            onkeydown={(e) => e.key === 'Enter' && addCategory()}
          />
          <button
            class="add-button"
            onclick={addCategory}
            aria-label="Add category"
          >
            <i class="fa-solid fa-plus"></i>
          </button>
        </div>
      </div>

      <div class="playtime-group">
        <div class="select-container">
          <label for="playtime-display-mode">Total Playtime Display Mode:</label
          >
          <select
            id="playtime-display-mode"
            bind:value={playtimeDisplayMode}
            onchange={() =>
              settingsStore.setPlaytimeDisplayMode(playtimeDisplayMode)}
          >
            <option value="all">Total of All Games</option>
            <option value="filtered">Total of Currently Filtered Games</option>
          </select>
        </div>

        <div class="select-container">
          <label for="playtime-mode"
            >Playtime Recording Mode (relaunch game to take effect):</label
          >
          <select
            id="playtime-mode"
            bind:value={playtimeMode}
            onchange={() => settingsStore.setPlaytimeMode(playtimeMode)}
          >
            <option value="classic">Classic</option>
            <option value="ex_static">Pull Data from exSTATic</option>
          </select>
        </div>

        <InfoNote>
          You must use <a
            href={EXSTATIC_GITHUB_URL}
            target="_blank"
            rel="noopener noreferer">this</a
          > version of exSTATic for exSTATic mode to work.
        </InfoNote>
      </div>

      <div class="switch-container">
        <button
          class="reset-button"
          style="background-color: var(--primary);"
          onclick={openLogsDirectory}
        >
          <i class="fa-solid fa-folder-open"></i>
          Open Logs Directory
        </button>
      </div>
    </div>

    {#if isLinux}
      <div class="settings-section">
        <div class="section-header">
          <h2>Linux Runtime &amp; Paths</h2>
          <p class="section-description">
            Configure runner/prefix directories and inspect Linux VN runtime
            dependencies
          </p>
        </div>

        <div class="runtime-paths-list">
          <div class="runtime-path-item">
            <label for="wine-runners-dir">Wine Runners Directory</label>
            <div class="runtime-path-controls">
              <input
                id="wine-runners-dir"
                type="text"
                value={runtimeStore.runtimePaths.wine_runners_dir}
                placeholder={runtimeStore.resolvedPaths?.wine_runners_dir ||
                  'Default'}
                onchange={(e) =>
                  updateRuntimeDir('wine_runners_dir', e.currentTarget.value)}
              />
              <button
                class="path-btn"
                onclick={() =>
                  browseRuntimeDir(
                    'wine_runners_dir',
                    'Select Wine Runners Directory',
                  )}
              >
                Browse
              </button>
              {#if runtimeStore.runtimePaths.wine_runners_dir}
                <button
                  class="path-btn secondary"
                  onclick={() => resetRuntimeDir('wine_runners_dir')}
                >
                  Reset
                </button>
              {/if}
            </div>
            {#if runtimeStore.resolvedPaths}
              <span class="path-effective">
                Effective: {runtimeStore.resolvedPaths.wine_runners_dir}
              </span>
            {/if}
          </div>

          <div class="runtime-path-item">
            <label for="proton-runners-dir">Proton Runners Directory</label>
            <div class="runtime-path-controls">
              <input
                id="proton-runners-dir"
                type="text"
                value={runtimeStore.runtimePaths.proton_runners_dir}
                placeholder={runtimeStore.resolvedPaths?.proton_runners_dir ||
                  'Default'}
                onchange={(e) =>
                  updateRuntimeDir('proton_runners_dir', e.currentTarget.value)}
              />
              <button
                class="path-btn"
                onclick={() =>
                  browseRuntimeDir(
                    'proton_runners_dir',
                    'Select Proton Runners Directory',
                  )}
              >
                Browse
              </button>
              {#if runtimeStore.runtimePaths.proton_runners_dir}
                <button
                  class="path-btn secondary"
                  onclick={() => resetRuntimeDir('proton_runners_dir')}
                >
                  Reset
                </button>
              {/if}
            </div>
            {#if runtimeStore.resolvedPaths}
              <span class="path-effective">
                Effective: {runtimeStore.resolvedPaths.proton_runners_dir}
              </span>
            {/if}
          </div>

          <div class="runtime-path-item">
            <label for="prefixes-dir">Prefixes Directory</label>
            <div class="runtime-path-controls">
              <input
                id="prefixes-dir"
                type="text"
                value={runtimeStore.runtimePaths.prefixes_dir}
                placeholder={runtimeStore.resolvedPaths?.prefixes_dir ||
                  'Default'}
                onchange={(e) =>
                  updateRuntimeDir('prefixes_dir', e.currentTarget.value)}
              />
              <button
                class="path-btn"
                onclick={() =>
                  browseRuntimeDir('prefixes_dir', 'Select Prefixes Directory')}
              >
                Browse
              </button>
              {#if runtimeStore.runtimePaths.prefixes_dir}
                <button
                  class="path-btn secondary"
                  onclick={() => resetRuntimeDir('prefixes_dir')}
                >
                  Reset
                </button>
              {/if}
            </div>
            {#if runtimeStore.resolvedPaths}
              <span class="path-effective">
                Effective: {runtimeStore.resolvedPaths.prefixes_dir}
              </span>
            {/if}
          </div>

          <div class="runtime-path-item">
            <label for="font-folder">System Fonts Folder (for symlinking)</label
            >
            <div class="runtime-path-controls">
              <input
                id="font-folder"
                type="text"
                value={runtimeStore.runtimePaths.font_folder}
                placeholder="Not configured (optional)"
                onchange={(e) =>
                  updateRuntimeDir('font_folder', e.currentTarget.value)}
              />
              <button
                class="path-btn"
                onclick={() =>
                  browseRuntimeDir('font_folder', 'Select Japanese Font Folder')}
              >
                Browse
              </button>
              {#if runtimeStore.runtimePaths.font_folder}
                <button
                  class="path-btn secondary"
                  onclick={() => resetRuntimeDir('font_folder')}
                >
                  Reset
                </button>
              {/if}
            </div>
          </div>

          <div class="runtime-path-item">
            <label for="gamescope-default-params">
              Default Gamescope Parameters (used when game enables Gamescope with blank parameters)
            </label>
            <div class="runtime-path-controls">
              <input
                id="gamescope-default-params"
                type="text"
                value={runtimeStore.gamescopeDefaultParams}
                placeholder="-W 1920 -H 1080 -f --force-grab-cursor"
                onchange={(e) =>
                  runtimeStore.setGamescopeDefaultParams(e.currentTarget.value)}
              />
              {#if runtimeStore.gamescopeDefaultParams}
                <button
                  class="path-btn secondary"
                  onclick={() => runtimeStore.setGamescopeDefaultParams('')}
                >
                  Reset
                </button>
              {/if}
            </div>
          </div>
        </div>

        <div class="deps-block">
          <div class="deps-header">
            <div class="deps-title-wrap">
              <h3>System Dependencies</h3>
              {#if runtimeStore.dependencies?.is_hyprland}
                <span class="hypr-badge">Hyprland detected</span>
              {/if}
            </div>
            <button
              class="reset-link"
              onclick={refreshDependencies}
              disabled={refreshingDeps}
            >
              {refreshingDeps ? 'Checking...' : 'Refresh checks'}
            </button>
          </div>

          {#if runtimeStore.dependencies}
            <div class="deps-grid">
              {#each runtimeStore.dependencies.dependencies as dep (dep.name)}
                <div class="dep-card">
                  <div class="dep-top">
                    <span class="dep-name">{dep.name}</span>
                    <span
                      class="dep-status"
                      class:available={dep.available}
                      class:missing={!dep.available}
                    >
                      {dep.available ? 'Available' : 'Missing'}
                    </span>
                  </div>
                  <p class="dep-desc">{dep.required_for}</p>
                  {#if dep.path}
                    <span class="dep-path" title={dep.path}>{dep.path}</span>
                  {/if}
                </div>
              {/each}
            </div>
          {/if}
        </div>
      </div>

      <div class="settings-section">
        <div class="section-header">
          <h2>Texthooker Integration</h2>
          <p class="section-description">
            Inject Textractor, LunaTranslator, or a native texthooker into the
            exact same Wine/Proton prefix &amp; wineserver as your VN
          </p>
        </div>

        <div class="switch-container">
          <button
            class="switch"
            class:active={runtimeStore.texthookerSettings.enabled}
            aria-label="Enable Texthooker Integration"
            onclick={() =>
              runtimeStore.saveTexthookerSettings({
                ...runtimeStore.texthookerSettings,
                enabled: !runtimeStore.texthookerSettings.enabled,
              })}
          >
            <span class="switch-thumb"></span>
          </button>
          <span class="switch-label">Enable Texthooker quick launch triggers</span>
        </div>

        <div class="runtime-path-item">
          <label for="texthooker-exe-path">Default Texthooker Executable</label>
          <div class="runtime-path-controls">
            <input
              id="texthooker-exe-path"
              type="text"
              value={runtimeStore.texthookerSettings.path}
              placeholder="/path/to/Textractor.exe (or .bat / .lnk / native binary)"
              onchange={(e) =>
                runtimeStore.saveTexthookerSettings({
                  ...runtimeStore.texthookerSettings,
                  path: e.currentTarget.value,
                })}
            />
            <button class="path-btn" onclick={browseTexthookerExe}>
              Browse
            </button>
            {#if runtimeStore.texthookerSettings.path}
              <button
                class="path-btn secondary"
                onclick={() =>
                  runtimeStore.saveTexthookerSettings({
                    ...runtimeStore.texthookerSettings,
                    path: '',
                  })}
              >
                Clear
              </button>
            {/if}
          </div>
        </div>

        <div class="switch-container">
          <button
            class="switch"
            class:active={runtimeStore.texthookerSettings.auto_launch}
            aria-label="Auto-launch Texthooker with Prefix Games"
            onclick={() =>
              runtimeStore.saveTexthookerSettings({
                ...runtimeStore.texthookerSettings,
                auto_launch: !runtimeStore.texthookerSettings.auto_launch,
              })}
          >
            <span class="switch-thumb"></span>
          </button>
          <span class="switch-label">Auto-launch with Prefix games</span>
        </div>

        <div class="runtime-path-item">
          <label for="texthooker-delay-secs">Auto-Launch Delay (seconds)</label>
          <div class="runtime-path-controls">
            <input
              id="texthooker-delay-secs"
              class="delay-input"
              type="number"
              min="0"
              max="60"
              value={runtimeStore.texthookerSettings.auto_launch_delay_secs}
              onchange={(e) =>
                runtimeStore.saveTexthookerSettings({
                  ...runtimeStore.texthookerSettings,
                  auto_launch_delay_secs: Number(e.currentTarget.value) || 0,
                })}
            />
          </div>
        </div>

        <div class="switch-container">
          <button
            class="switch"
            class:active={runtimeStore.texthookerSettings.auto_attach_textractor}
            aria-label="Auto-attach Textractor process"
            onclick={() =>
              runtimeStore.saveTexthookerSettings({
                ...runtimeStore.texthookerSettings,
                auto_attach_textractor:
                  !runtimeStore.texthookerSettings.auto_attach_textractor,
              })}
          >
            <span class="switch-thumb"></span>
          </button>
          <span class="switch-label">
            Auto-attach Textractor (<code>-p&lt;PID|exe&gt;</code> via winedbg lookup)
          </span>
        </div>
      </div>
    {/if}

    <div class="settings-section">
      <div class="section-header">
        <div class="gdrive-header-row">
          <div>
            <h2>Cloud Savedata Sync (Google Drive)</h2>
            <p class="section-description">
              Sync visual novel savedata across devices using Google Drive
              (cross-platform)
            </p>
          </div>
          {#if runtimeStore.gdriveAuth.connected}
            <span class="gdrive-status-badge connected">
              <i class="fa-solid fa-cloud"></i>
              Connected{runtimeStore.gdriveAuth.account_email
                ? ` · ${runtimeStore.gdriveAuth.account_email}`
                : runtimeStore.gdriveAuth.account_name
                  ? ` · ${runtimeStore.gdriveAuth.account_name}`
                  : ''}
            </span>
          {:else}
            <span class="gdrive-status-badge disconnected">Not signed in</span>
          {/if}
        </div>
      </div>

      <div class="switch-container">
        <button
          type="button"
          class="switch"
          class:active={runtimeStore.savedataSettings.enabled}
          aria-label="Enable Google Drive savedata sync"
          onclick={() =>
            runtimeStore.saveSavedataSettings({
              ...runtimeStore.savedataSettings,
              enabled: !runtimeStore.savedataSettings.enabled,
            })}
        >
          <span class="switch-thumb"></span>
        </button>
        <span class="switch-label">Enable Google Drive savedata sync</span>
      </div>

      <div class="switch-container">
        <button
          type="button"
          class="switch"
          class:active={runtimeStore.savedataSettings.auto_detect}
          aria-label="Auto-detect savedata folders for games without configured paths"
          onclick={() =>
            runtimeStore.saveSavedataSettings({
              ...runtimeStore.savedataSettings,
              auto_detect: !runtimeStore.savedataSettings.auto_detect,
            })}
        >
          <span class="switch-thumb"></span>
        </button>
        <span class="switch-label">
          Auto-detect savedata folders for games without configured paths
        </span>
      </div>

      <div class="switch-container">
        <button
          type="button"
          class="switch"
          class:active={runtimeStore.savedataSettings.sync_all_by_default}
          aria-label="Sync all games by default"
          onclick={() =>
            runtimeStore.saveSavedataSettings({
              ...runtimeStore.savedataSettings,
              sync_all_by_default:
                !runtimeStore.savedataSettings.sync_all_by_default,
            })}
        >
          <span class="switch-thumb"></span>
        </button>
        <span class="switch-label">Sync all games by default</span>
      </div>

      <div class="runtime-path-item">
        <label for="gdrive-root-folder">Google Drive Root Folder</label>
        <div class="runtime-path-controls">
          <input
            id="gdrive-root-folder"
            type="text"
            value={effectiveRootFolder}
            placeholder="TadokuHYPR"
            oninput={(e) => (rootFolderDraft = e.currentTarget.value)}
            onchange={(e) => saveRootFolder(e.currentTarget.value)}
          />
          {#if rootFolderDraft !== null}
            <button
              type="button"
              class="path-btn"
              onclick={() => saveRootFolder(effectiveRootFolder)}
            >
              Save
            </button>
          {/if}
          <button
            type="button"
            class="path-btn secondary"
            disabled={runtimeStore.gdriveAuth.root_folder === 'TadokuHYPR' &&
              rootFolderDraft === null}
            onclick={() => saveRootFolder('TadokuHYPR')}
          >
            TadokuHYPR
          </button>
          <button
            type="button"
            class="path-btn secondary"
            disabled={runtimeStore.gdriveAuth.root_folder === 'LVNM' &&
              rootFolderDraft === null}
            onclick={() => saveRootFolder('LVNM')}
          >
            LVNM
          </button>
        </div>
        <span class="path-effective">
          Effective Drive root folder: {runtimeStore.gdriveAuth.root_folder} (set
          to LVNM to reuse existing LVNM cloud saves)
        </span>
      </div>

      <div class="gdrive-auth-block">
        <div class="runtime-path-item">
          <label for="gdrive-client-id">Google OAuth Client ID</label>
          <div class="runtime-path-controls">
            <input
              id="gdrive-client-id"
              type="text"
              value={effectiveClientId}
              placeholder="1234567890-xxxx.apps.googleusercontent.com"
              oninput={(e) => (clientIdDraft = e.currentTarget.value)}
            />
          </div>
        </div>

        <div class="runtime-path-item">
          <label for="gdrive-client-secret">Google OAuth Client Secret</label>
          <div class="runtime-path-controls">
            <input
              id="gdrive-client-secret"
              type="password"
              bind:value={clientSecretInput}
              placeholder={runtimeStore.gdriveAuth.has_client_secret
                ? 'Saved securely (leave blank to keep)'
                : 'Enter Google OAuth Client Secret'}
            />
            <button
              type="button"
              class="path-btn"
              onclick={saveGdriveCredentials}
              disabled={savingGdriveCreds ||
                (!effectiveClientId.trim() && !clientSecretInput.trim())}
            >
              {savingGdriveCreds ? 'Saving…' : 'Save Credentials'}
            </button>
          </div>
        </div>

        <InfoNote>
          Create a Google Cloud "TVs and Limited Input devices" OAuth client
          with the Google Drive API enabled (<code>drive.file</code> scope). The
          client secret is stored locally in <code>gdrive_auth.json</code> (with
          <code>0600</code> permissions on Linux) and is never included in config
          exports.
        </InfoNote>

        <div class="gdrive-account-block">
          {#if runtimeStore.gdriveAuth.connected}
            <div class="gdrive-connected-row">
              <div class="gdrive-account-meta">
                <i class="fa-solid fa-circle-check ok-icon"></i>
                <div>
                  <div class="gdrive-account-name">
                    {runtimeStore.gdriveAuth.account_name ||
                      runtimeStore.gdriveAuth.account_email ||
                      'Signed in to Google Drive'}
                  </div>
                  {#if runtimeStore.gdriveAuth.account_name && runtimeStore.gdriveAuth.account_email}
                    <div class="gdrive-account-email">
                      {runtimeStore.gdriveAuth.account_email}
                    </div>
                  {/if}
                </div>
              </div>
              <button
                type="button"
                class="path-btn secondary"
                onclick={() => runtimeStore.logoutGdrive()}
              >
                <i class="fa-solid fa-right-from-bracket"></i>
                Sign Out
              </button>
            </div>
          {:else if deviceCodeInfo}
            {@const pending = deviceCodeInfo}
            <div class="device-code-box">
              <div class="device-code-top">
                <span class="device-step-label">
                  Enter this verification code at Google:
                </span>
                <div class="device-code-actions">
                  <code class="device-user-code">{pending.user_code}</code>
                  <button
                    type="button"
                    class="path-btn secondary"
                    onclick={() => copyUserCode(pending.user_code)}
                  >
                    <i class="fa-regular fa-copy"></i>
                    Copy Code
                  </button>
                </div>
              </div>
              <div class="device-url-row">
                <span class="device-url">{pending.verification_url}</span>
                <button
                  type="button"
                  class="path-btn"
                  onclick={() => openVerificationUrl(pending.verification_url)}
                >
                  <i class="fa-solid fa-arrow-up-right-from-square"></i>
                  Open Verification Page
                </button>
              </div>
              <div class="device-footer-row">
                <span class="device-waiting">
                  <i class="fa-solid fa-spinner fa-spin"></i>
                  Waiting for Google authorization…
                </span>
                <button
                  type="button"
                  class="path-btn secondary"
                  onclick={cancelDeviceLogin}
                >
                  Cancel
                </button>
              </div>
            </div>
          {:else}
            <div class="gdrive-signin-row">
              <button
                type="button"
                class="path-btn"
                onclick={startDeviceLogin}
                disabled={startingDeviceLogin ||
                  savingGdriveCreds ||
                  !effectiveClientId.trim() ||
                  (!runtimeStore.gdriveAuth.has_client_secret &&
                    !clientSecretInput.trim())}
              >
                <i
                  class={startingDeviceLogin
                    ? 'fa-solid fa-spinner fa-spin'
                    : 'fa-solid fa-right-to-bracket'}
                ></i>
                {startingDeviceLogin
                  ? 'Starting sign-in…'
                  : 'Sign in with Google'}
              </button>
            </div>
          {/if}
        </div>
      </div>
    </div>

    <div class="settings-section danger-section">
      <div class="section-header">
        <h2>Reset Settings</h2>
        <p class="section-description">
          Restore all settings to their default values
        </p>
      </div>
      <button class="reset-button" onclick={resetSettings}>
        <i class="fa-solid fa-rotate-left"></i>
        Reset to Default Settings
      </button>
    </div>
    <div class="version-info">
      Tadoku v{appVersion}
    </div>
  </div>
</div>

<style>
  .version-info {
    display: flex;
    flex-direction: row-reverse;
    user-select: none;
    opacity: 0.4;
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', 'Courier New', monospace;
    font-size: 0.875rem;
    color: var(--secondary-text);
    padding: 0.5rem 0;
  }

  .playtime-group {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .category-management {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    padding-top: 1rem;
    border-top: 1px solid rgba(255, 255, 255, 0.08);
  }

  .category-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }

  .category-header h3 {
    font-size: 1rem;
    font-weight: 600;
    margin: 0;
    color: var(--main-text);
    opacity: 0.9;
  }

  .category-list {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }

  .category-item {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    background-color: rgba(255, 255, 255, 0.05);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: 6px;
    padding: 0.4rem 0.6rem;
    font-size: 0.875rem;
  }

  .remove-category {
    background: none;
    border: none;
    color: var(--main-text);
    opacity: 0.5;
    cursor: pointer;
    padding: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    transition:
      opacity 0.2s ease,
      color 0.2s ease;
  }

  .remove-category:hover {
    opacity: 1;
    color: #f7768e;
  }

  .add-category {
    display: flex;
    gap: 0.5rem;
  }

  .add-category input {
    flex: 1;
    background-color: rgba(255, 255, 255, 0.03);
    border: 1.5px solid rgba(255, 255, 255, 0.12);
    border-radius: 8px;
    padding: 0.5rem 0.75rem;
    color: var(--main-text);
    font-size: 0.875rem;
  }

  .add-category input:focus {
    outline: none;
    border-color: var(--primary);
  }

  .add-button {
    background-color: var(--primary);
    color: white;
    border: none;
    border-radius: 8px;
    padding: 0 1rem;
    cursor: pointer;
    transition: filter 0.2s ease;
  }

  .add-button:hover {
    filter: brightness(1.1);
  }

  .reset-link {
    background: none;
    border: none;
    color: var(--primary);
    font-size: 0.75rem;
    cursor: pointer;
    padding: 0;
    opacity: 0.8;
    text-decoration: underline;
  }

  .reset-link:hover {
    opacity: 1;
  }

  .select-container {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .select-container label {
    font-size: 0.875rem;
    font-weight: 500;
    color: var(--main-text);
    opacity: 0.9;
  }

  .select-container select {
    background-color: rgba(255, 255, 255, 0.03);
    border: 1.5px solid rgba(255, 255, 255, 0.12);
    border-radius: var(--big-radius);
    padding: 0.625rem 0.875rem;
    color: var(--main-text);
    font-size: 0.875rem;
    cursor: pointer;
    transition:
      border-color 0.2s ease,
      box-shadow 0.2s ease,
      background-color 0.2s ease;
    appearance: none;
    background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='16' height='16' viewBox='0 0 24 24' fill='none' stroke='rgba(255, 255, 255, 0.6)' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpolyline points='6 9 12 15 18 9'%3E%3C/polyline%3E%3C/svg%3E");
    background-repeat: no-repeat;
    background-position: right 0.75rem center;
    padding-right: 2.5rem;
  }

  .select-container select:hover {
    border-color: rgba(255, 255, 255, 0.25);
    background-color: rgba(255, 255, 255, 0.05);
  }

  .select-container select:focus {
    outline: none;
    border-color: var(--primary);
  }

  .select-container select option {
    background-color: var(--accent);
    color: var(--main-text);
  }

  .container {
    padding-bottom: 2rem;
    width: 100%;
    height: 100%;
    overflow-y: auto;
    box-sizing: border-box;
  }

  .content {
    display: flex;
    flex-direction: column;
    width: 100%;
    max-width: 1000px;
    margin: 0 auto;
    gap: 1rem;
    padding: 0 2rem;
  }

  .header {
    margin-bottom: 0.5rem;
  }

  .header-content {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .header h1 {
    font-size: 2.25rem;
    font-weight: 700;
    color: var(--main-text);
    letter-spacing: -0.02em;
  }

  .header p {
    color: var(--secondary-text);
    font-size: 1rem;
    opacity: 0.8;
  }

  .settings-section {
    background-color: var(--accent);
    border-radius: var(--big-radius);
    padding: 1.5rem 2rem;
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
    position: relative;
    overflow: hidden;
    box-shadow:
      0 2px 8px rgba(0, 0, 0, 0.1),
      0 1px 2px rgba(0, 0, 0, 0.06);
    border: 1px solid rgba(255, 255, 255, 0.1);
    transition:
      box-shadow 0.3s ease,
      transform 0.2s ease;
  }

  .settings-section:hover {
    box-shadow:
      0 4px 12px rgba(0, 0, 0, 0.15),
      0 2px 4px rgba(0, 0, 0, 0.08);
  }

  .danger-section {
    border: 1.5px solid rgba(239, 68, 68, 0.3);
    background: linear-gradient(
      135deg,
      color-mix(in srgb, var(--accent) 95%, #ef4444 5%) 0%,
      var(--accent) 100%
    );
  }

  .section-header {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    margin-bottom: 0.25rem;
    padding-bottom: 0.75rem;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
  }

  .section-header h2 {
    font-size: 1.375rem;
    font-weight: 600;
    color: var(--main-text);
    margin: 0;
    letter-spacing: -0.01em;
  }

  .section-description {
    font-size: 0.875rem;
    color: var(--secondary-text);
    opacity: 0.7;
    margin: 0;
  }

  .theme-grid {
    will-change: transform;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
    gap: 1.25rem;
    contain: layout style;
    padding: 0.5rem 0;
  }

  .theme-item {
    all: unset;
    box-sizing: border-box;
    background-color: rgba(255, 255, 255, 0.03);
    border-radius: 10px;
    padding: 1rem;
    cursor: pointer;
    transition: all 0.25s cubic-bezier(0.4, 0, 0.2, 1);
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    border: 2px solid rgba(255, 255, 255, 0.08);
    position: relative;
    overflow: hidden;
    contain: layout paint;
  }

  .theme-item:hover {
    background-color: rgba(255, 255, 255, 0.08);
    border-color: rgba(255, 255, 255, 0.2);
  }

  .theme-item.active {
    border-color: var(--primary);
    box-shadow: 0 0 0 2px var(--primary);
    background-color: rgba(255, 255, 255, 0.05);
  }

  .theme-preview {
    height: 90px;
    display: flex;
    background-color: var(--preview-bg);
    border-radius: 6px;
    overflow: hidden;
    box-shadow: inset 0 1px 3px rgba(0, 0, 0, 0.2);
  }

  .preview-sidebar {
    width: 10%;
    height: 100%;
    background-color: var(--preview-accent);
  }

  .preview-content {
    width: 90%;
    height: 100%;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .preview-card {
    height: 35%;
    background-color: var(--preview-accent);
    border-radius: var(--small-radius);
    position: relative;
  }

  .preview-card::before {
    content: '';
    position: absolute;
    bottom: 0;
    left: 0;
    height: 3px;
    width: 70%;
    background-color: var(--preview-primary);
    border-radius: 0 3px 3px 0;
  }

  .theme-name {
    font-size: 0.875rem;
    font-weight: 500;
    color: var(--main-text);
    text-align: center;
    opacity: 0.9;
  }
  .custom-color-section {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    margin-top: 0.25rem;
    padding-top: 0.75rem;
    border-top: 1px solid rgba(255, 255, 255, 0.06);
  }
  .custom-color-section:has(.color-options.visible) {
    gap: 0.75rem;
  }

  .custom-color-section:not(:has(.color-options.visible)) {
    /* new fancy selector */
    gap: 0;
  }
  .switch-container {
    display: flex;
    align-items: center;
    gap: 0.875rem;
    padding: 0.25rem 0;
  }

  .switch {
    position: relative;
    width: 44px;
    height: 24px;
    background-color: color-mix(in srgb, var(--accent), white 10%);
    border-radius: 12px;
    padding: 0;
    border: 1.5px solid rgba(255, 255, 255, 0.15);
    cursor: pointer;
    transition:
      background-color 0.25s cubic-bezier(0.4, 0, 0.2, 1),
      border-color 0.25s ease;
    flex-shrink: 0;
  }

  .switch:hover {
    background-color: color-mix(in srgb, var(--accent), white 15%);
    border-color: rgba(255, 255, 255, 0.2);
  }

  .switch-thumb {
    position: absolute;
    top: 1.5px;
    will-change: transform;
    left: 1.5px;
    width: 19px;
    height: 19px;
    background: linear-gradient(135deg, #ffffff 0%, #f5f5f5 100%);
    border-radius: 50%;
    box-shadow: 0 2px 4px rgba(0, 0, 0, 0.2);
    transition: transform 0.25s cubic-bezier(0.4, 0, 0.2, 1);
  }

  .switch.active {
    background: var(--primary);
    border-color: var(--primary);
  }

  .switch.active:hover {
    background: color-mix(in srgb, var(--primary) 90%, white 10%);
  }

  .switch.active .switch-thumb {
    transform: translateX(20px);
  }

  .switch-label {
    font-size: 0.9375rem;
    color: var(--main-text);
    opacity: 0.95;
    line-height: 1.5;
  }

  .color-options {
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
    max-height: 0;
    overflow: hidden;
    opacity: 0;
    transform: translateY(-10px);
    transition:
      max-height 0.3s ease,
      opacity 0.3s ease,
      transform 0.3s ease;
    pointer-events: none;
  }

  .color-options.visible {
    max-height: 300px;
    opacity: 1;
    transform: translateY(0);
    pointer-events: all;
  }

  .color-picker {
    display: flex;
    align-items: center;
    gap: 1rem;
  }

  .color-picker input {
    width: 54px;
    height: 54px;
    border: 2px solid rgba(255, 255, 255, 0.15);
    border-radius: 8px;
    cursor: pointer;
    background: none;
    transition: border-color 0.2s ease;
  }

  .color-picker input:hover {
    border-color: rgba(255, 255, 255, 0.3);
  }

  .color-picker span {
    color: var(--main-text);
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', 'Courier New', monospace;
    font-size: 0.9375rem;
    font-weight: 500;
    opacity: 0.9;
  }

  .color-swatches {
    display: flex;
    flex-wrap: wrap;
    gap: 0.875rem;
    padding: 0.25rem;
  }

  .color-swatch {
    all: unset;
    box-sizing: border-box;
    width: 36px;
    height: 36px;
    border-radius: 50%;
    cursor: pointer;
    transition: border-color 0.2s ease;
    border: 2.5px solid transparent;
    position: relative;
    overflow: hidden;
  }

  .color-swatch::after {
    content: '';
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    bottom: 0;
    background: linear-gradient(
      135deg,
      rgba(255, 255, 255, 0.15) 0%,
      transparent 50%
    );
    border-radius: 50%;
  }

  .color-swatch:hover {
    border-color: rgba(255, 255, 255, 0.3);
  }

  .color-swatch.active {
    border-color: white;
    box-shadow: 0 0 0 2px var(--accent);
  }

  .preview {
    margin-top: 0;
    display: flex;
    flex-direction: column;
    gap: 1rem;
    max-height: 0;
    overflow: hidden;
    opacity: 0;
    transform: translateY(-10px);
    transition:
      max-height 0.3s ease,
      opacity 0.3s ease,
      transform 0.3s ease,
      margin-top 0.3s ease;
    pointer-events: none;
  }

  .preview.visible {
    margin-top: 1rem;
    max-height: 200px;
    opacity: 1;
    transform: translateY(0);
    pointer-events: all;
  }

  .preview-title {
    font-size: 0.875rem;
    font-weight: 500;
    color: var(--secondary-text);
    opacity: 0.8;
  }

  .preview-button {
    padding: 0.625rem 1.25rem;
    border-radius: var(--small-radius);
    color: white;
    font-weight: 600;
    font-size: 0.9375rem;
    text-align: center;
    width: fit-content;
    border: 1px solid rgba(255, 255, 255, 0.15);
    box-shadow: 0 2px 4px rgba(0, 0, 0, 0.1);
    cursor: default;
    transition: opacity 0.2s ease;
  }

  .preview-button:hover {
    opacity: 0.85;
  }

  .reset-button {
    background-color: #ef4444;
    color: white;
    border: none;
    padding: 0.75rem 1.25rem;
    border-radius: var(--small-radius);
    font-weight: 600;
    font-size: 0.9375rem;
    cursor: pointer;
    width: fit-content;
    display: flex;
    align-items: center;
    gap: 0.625rem;
    transition: filter 0.2s ease;
  }

  .reset-button:hover {
    filter: brightness(0.9);
  }

  .runtime-paths-list {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .runtime-path-item {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .runtime-path-item label {
    font-size: 0.875rem;
    font-weight: 500;
    color: var(--main-text);
    opacity: 0.9;
  }

  .runtime-path-controls {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .runtime-path-controls input {
    flex: 1;
    background-color: rgba(255, 255, 255, 0.03);
    border: 1.5px solid rgba(255, 255, 255, 0.12);
    border-radius: 8px;
    padding: 0.5rem 0.75rem;
    color: var(--main-text);
    font-size: 0.85rem;
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', 'Courier New', monospace;
  }

  .runtime-path-controls input:focus {
    outline: none;
    border-color: var(--primary);
  }

  .path-btn {
    background: var(--primary);
    color: #fff;
    border: none;
    border-radius: 8px;
    padding: 0.52rem 0.9rem;
    font-size: 0.85rem;
    font-weight: 600;
    cursor: pointer;
    transition: filter 0.2s ease;
    white-space: nowrap;
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
  }

  .path-btn:hover:not(:disabled) {
    filter: brightness(1.08);
  }

  .path-btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .path-btn.secondary {
    background: rgba(255, 255, 255, 0.07);
    border: 1px solid rgba(255, 255, 255, 0.14);
    color: var(--main-text);
  }

  .path-effective {
    font-size: 0.76rem;
    color: var(--secondary-text);
    opacity: 0.75;
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', 'Courier New', monospace;
    word-break: break-all;
  }

  .deps-block {
    display: flex;
    flex-direction: column;
    gap: 0.875rem;
    padding-top: 1rem;
    border-top: 1px solid rgba(255, 255, 255, 0.08);
  }

  .deps-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
  }

  .deps-title-wrap {
    display: flex;
    align-items: center;
    gap: 0.6rem;
  }

  .deps-header h3 {
    font-size: 1rem;
    font-weight: 600;
    margin: 0;
    color: var(--main-text);
    opacity: 0.9;
  }

  .hypr-badge {
    font-size: 0.74rem;
    font-weight: 600;
    padding: 0.15rem 0.55rem;
    border-radius: 999px;
    background: color-mix(in srgb, var(--primary) 20%, transparent);
    color: var(--primary);
    border: 1px solid color-mix(in srgb, var(--primary) 40%, transparent);
  }

  .deps-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 0.75rem;
  }

  .dep-card {
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 8px;
    padding: 0.75rem 0.9rem;
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .dep-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
  }

  .dep-name {
    font-size: 0.88rem;
    font-weight: 600;
    color: var(--main-text);
  }

  .dep-status {
    font-size: 0.72rem;
    font-weight: 600;
    padding: 0.12rem 0.45rem;
    border-radius: 999px;
  }

  .dep-status.available {
    background: rgba(158, 206, 106, 0.16);
    color: #9ece6a;
    border: 1px solid rgba(158, 206, 106, 0.35);
  }

  .dep-status.missing {
    background: rgba(224, 175, 104, 0.16);
    color: #e0af68;
    border: 1px solid rgba(224, 175, 104, 0.35);
  }

  .dep-desc {
    margin: 0;
    font-size: 0.76rem;
    color: var(--secondary-text);
    line-height: 1.35;
  }

  .dep-path {
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', 'Courier New', monospace;
    font-size: 0.72rem;
    color: var(--secondary-text);
    opacity: 0.7;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .runtime-path-controls input.delay-input {
    flex: 0 0 110px;
  }

  .gdrive-header-row {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 1rem;
    flex-wrap: wrap;
  }

  .gdrive-status-badge {
    font-size: 0.78rem;
    font-weight: 600;
    padding: 0.25rem 0.7rem;
    border-radius: 999px;
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    white-space: nowrap;
  }

  .gdrive-status-badge.connected {
    background: rgba(158, 206, 106, 0.14);
    color: #9ece6a;
    border: 1px solid rgba(158, 206, 106, 0.32);
  }

  .gdrive-status-badge.disconnected {
    background: rgba(255, 255, 255, 0.06);
    color: var(--secondary-text);
    border: 1px solid rgba(255, 255, 255, 0.12);
  }

  .gdrive-auth-block {
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
    padding-top: 0.75rem;
    border-top: 1px solid rgba(255, 255, 255, 0.08);
  }

  .gdrive-account-block {
    padding-top: 0.35rem;
  }

  .gdrive-connected-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
    flex-wrap: wrap;
    padding: 0.75rem 0.95rem;
    border-radius: var(--small-radius);
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid rgba(255, 255, 255, 0.1);
  }

  .gdrive-account-meta {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }

  .ok-icon {
    color: #9ece6a;
    font-size: 1.15rem;
  }

  .gdrive-account-name {
    font-size: 0.92rem;
    font-weight: 600;
    color: var(--main-text);
  }

  .gdrive-account-email {
    font-size: 0.8rem;
    color: var(--secondary-text);
  }

  .device-code-box {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding: 0.9rem 1rem;
    border-radius: var(--small-radius);
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.12);
  }

  .device-code-top,
  .device-url-row,
  .device-footer-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .device-step-label {
    font-size: 0.86rem;
    color: var(--main-text);
  }

  .device-code-actions {
    display: flex;
    align-items: center;
    gap: 0.6rem;
  }

  .device-user-code {
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', 'Courier New', monospace;
    font-size: 1.15rem;
    font-weight: 700;
    letter-spacing: 0.08em;
    padding: 0.3rem 0.65rem;
    border-radius: 6px;
    background: rgba(0, 0, 0, 0.28);
    border: 1px solid rgba(255, 255, 255, 0.14);
    color: var(--main-text);
  }

  .device-url {
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', 'Courier New', monospace;
    font-size: 0.82rem;
    color: var(--secondary-text);
    word-break: break-all;
  }

  .device-waiting {
    font-size: 0.84rem;
    color: var(--secondary-text);
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
  }

  .gdrive-signin-row {
    display: flex;
    align-items: center;
  }
</style>
