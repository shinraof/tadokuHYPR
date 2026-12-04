<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { open } from '@tauri-apps/plugin-dialog';
  import { platform } from '@tauri-apps/plugin-os';
  import { toast } from 'svelte-sonner';
  import InfoNote from '$lib/components/InfoNote.svelte';
  import PrefixMigrationDialog from '$lib/components/novel/PrefixMigrationDialog.svelte';
  import * as runtimeService from '$lib/services/runtime.service';
  import { gamesStore } from '$lib/stores/games.svelte';
  import { runtimeStore } from '$lib/stores/runtime.svelte';
  import type {
    DetectedRegistryKey,
    EmulatorPlatform,
    EnvPresetScope,
    GameLaunchConfig,
    GameLaunchLogEvent,
    LaunchCommandPreview,
    LaunchLogEntry,
    Novel,
  } from '$lib/types';

  type Props = {
    novel: Novel;
    playing: boolean;
    onStopGame: () => void;
  };

  let { novel, playing, onStopGame }: Props = $props();

  const isLinux = platform() === 'linux';

  const EMULATOR_PLATFORMS: Array<{ value: EmulatorPlatform; label: string }> = [
    { value: 'psx', label: 'PlayStation (PSX / DuckStation)' },
    { value: 'ps2', label: 'PlayStation 2 (PS2 / PCSX2)' },
    { value: 'ps3', label: 'PlayStation 3 (PS3 / RPCS3)' },
    { value: 'psp', label: 'PlayStation Portable (PSP / PPSSPP)' },
    { value: 'switch', label: 'Nintendo Switch (Ryujinx / Eden)' },
    { value: 'pc98', label: 'NEC PC-98 (RetroArch + NP2kai)' },
  ];

  const PLATFORM_SHORT_LABELS: Record<EmulatorPlatform, string> = {
    psx: 'PSX',
    ps2: 'PS2',
    ps3: 'PS3',
    psp: 'PSP',
    switch: 'Switch',
    pc98: 'PC-98',
  };

  const PC98_MODELS = ['', 'PC-9801VM', 'PC-9801VX', 'PC-286'];
  const PC98_BASE_CLOCKS = ['', '1.9968MHz', '2.4576MHz'];
  const PC98_MULTIPLIERS = [
    '',
    '1',
    '2',
    '4',
    '6',
    '8',
    '10',
    '12',
    '16',
    '20',
    '24',
    '32',
    '40',
    '42',
  ];
  const PC98_RAMS = ['', '1', '3', '7', '15', '16', '31', '63', '127'];
  const PC98_SOUND_BOARDS = [
    '',
    'PC9801-26K',
    'PC9801-86',
    'PC9801-86+26K',
    'PC9801-118',
    'Speak Board',
    'Spark Board',
    'AMD-98',
    'None',
  ];
  const PC98_GDCS = ['', 'uPD7220', 'uPD7220 + PEGC'];

  const COMMON_DLLS = [
    'quartz',
    'wmvcore',
    'mfplat',
    'd3d9',
    'd3d11',
    'dxgi',
    'ole32',
    'winmm',
    'ucrtbase',
  ];

  const DLL_MODES: Array<{ value: string; label: string }> = [
    { value: 'n,b', label: 'Native, Builtin (n,b)' },
    { value: 'b,n', label: 'Builtin, Native (b,n)' },
    { value: 'n', label: 'Native only (n)' },
    { value: 'b', label: 'Builtin only (b)' },
    { value: 'd', label: 'Disabled (d)' },
  ];

  function cloneLaunchConfig(cfg?: GameLaunchConfig): GameLaunchConfig {
    return {
      target:
        cfg?.target?.type === 'prefix'
          ? { type: 'prefix', value: cfg.target.value }
          : cfg?.target?.type === 'emulator'
            ? { type: 'emulator', value: cfg.target.value }
            : { type: 'native' },
      env_vars: { ...(cfg?.env_vars ?? {}) },
      dll_overrides: { ...(cfg?.dll_overrides ?? {}) },
      args: cfg?.args ?? '',
      pre_launch_args: cfg?.pre_launch_args ?? '',
      gamescope: {
        enabled: cfg?.gamescope?.enabled ?? false,
        parameters: cfg?.gamescope?.parameters ?? '',
      },
      umu_gameid: cfg?.umu_gameid || 'umu-default',
      umu_store: cfg?.umu_store || 'none',
      disable_network: cfg?.disable_network ?? false,
      pre_launch_script: cfg?.pre_launch_script ?? '',
      pre_launch_script_wait: cfg?.pre_launch_script_wait ?? false,
      exit_script: cfg?.exit_script ?? '',
      registry_key: cfg?.registry_key ?? '',
      pc98: {
        model: cfg?.pc98?.model ?? '',
        base_clock: cfg?.pc98?.base_clock ?? '',
        cpu_multiplier: cfg?.pc98?.cpu_multiplier ?? '',
        ram_size: cfg?.pc98?.ram_size ?? '',
        sound_board: cfg?.pc98?.sound_board ?? '',
        gdc: cfg?.pc98?.gdc ?? '',
      },
      texthooker_override: cfg?.texthooker_override ?? null,
    };
  }

  let draftByGame = $state<{
    id: string;
    value: GameLaunchConfig;
    dirty: boolean;
  } | null>(null);

  const draft = $derived(
    draftByGame && draftByGame.id === novel.id
      ? draftByGame.value
      : cloneLaunchConfig(novel.launch_config),
  );

  const dirty = $derived(
    draftByGame !== null && draftByGame.id === novel.id && draftByGame.dirty,
  );

  function mutateDraft(updater: (next: GameLaunchConfig) => void) {
    const next = cloneLaunchConfig(draft);
    updater(next);
    draftByGame = { id: novel.id, value: next, dirty: true };
  }

  let saving = $state(false);
  let testingLaunch = $state(false);
  let testPrefixOverride = $state<string | null>(null);
  let ps3IdInput = $state<string | null>(null);
  let savingPs3Id = $state(false);

  const ps3GameIdValue = $derived(
    ps3IdInput ??
      (/^[A-Z]{4}\d{5}$/.test(novel.exe_file_path.trim())
        ? novel.exe_file_path.trim()
        : ''),
  );

  // Env adding & custom preset state
  let newEnvKey = $state('');
  let newEnvValue = $state('');
  let customPresetOpen = $state(false);
  let customPresetKey = $state('');
  let customPresetValue = $state('');
  let customPresetScope = $state<EnvPresetScope>('both');
  let customPresetDesc = $state('');
  let savingPreset = $state(false);

  // DLL override add state
  let newDllName = $state('');
  let newDllMode = $state('n,b');

  // Registry detection & migration modal state
  let detectingRegistry = $state(false);
  let detectedKeys = $state<DetectedRegistryKey[]>([]);
  let migrationOpen = $state(false);
  let migrationInitialSource = $state('');
  let migrationInitialTarget = $state('');

  // Command preview & launch logs state
  let previewLoading = $state(false);
  let commandPreview = $state<LaunchCommandPreview | null>(null);
  let launchLogs = $state<LaunchLogEntry[]>([]);
  let autoScrollLogs = $state(true);
  let logViewportEl = $state<HTMLDivElement | null>(null);
  let unlistenLog: UnlistenFn | null = null;

  const assignedPrefixName = $derived(
    draft.target.type === 'prefix' ? draft.target.value : '',
  );

  const assignedPrefix = $derived(
    runtimeStore.prefixes.find((p) => p.name === assignedPrefixName) ?? null,
  );

  const testPrefixName = $derived.by(() => {
    if (
      testPrefixOverride &&
      runtimeStore.prefixes.some((p) => p.name === testPrefixOverride)
    ) {
      return testPrefixOverride;
    }
    if (assignedPrefixName) return assignedPrefixName;
    return runtimeStore.prefixes[0]?.name ?? '';
  });

  const testPrefixObj = $derived(
    runtimeStore.prefixes.find((p) => p.name === testPrefixName) ?? null,
  );

  const showUmuFields = $derived(
    isLinux &&
      draft.target.type !== 'emulator' &&
      (assignedPrefix?.runner_type === 'proton' ||
        (draft.target.type !== 'prefix' &&
          testPrefixObj?.runner_type === 'proton')),
  );

  function isEmulatorConfigured(plat: EmulatorPlatform): boolean {
    const emu = runtimeStore.emulatorsSettings;
    if (plat === 'pc98') {
      return Boolean(
        emu.pc98.retroarch_path.trim() && emu.pc98.core_path.trim(),
      );
    }
    return Boolean(emu[plat].path.trim());
  }

  async function applyPs3GameId() {
    const cleaned = ps3GameIdValue.trim().toUpperCase();
    if (!/^[A-Z]{4}\d{5}$/.test(cleaned)) {
      toast.error('PS3 Game ID must match 4 letters + 5 digits (e.g. BLJM60405).');
      return;
    }
    savingPs3Id = true;
    try {
      await gamesStore.updateExePath(novel.id, cleaned);
      ps3IdInput = null;
      toast.success(`Set game target to RPCS3 Game ID '${cleaned}'`);
    } finally {
      savingPs3Id = false;
    }
  }

  const depAvailable = $derived.by(() => {
    const map: Record<string, boolean> = {};
    for (const dep of runtimeStore.dependencies?.dependencies ?? []) {
      map[dep.name] = dep.available;
    }
    return map;
  });

  const envEntries = $derived(
    Object.entries(draft.env_vars).sort(([a], [b]) => a.localeCompare(b)),
  );

  const dllEntries = $derived(
    Object.entries(draft.dll_overrides).sort(([a], [b]) => a.localeCompare(b)),
  );

  $effect(() => {
    const currentGameId = novel.id;
    let cancelled = false;

    void runtimeService
      .getGameLaunchLogs(currentGameId)
      .then((logs) => {
        if (!cancelled) {
          launchLogs = logs;
        }
      })
      .catch((error) => {
        console.error('Failed to load game launch logs:', error);
      });

    if (unlistenLog) {
      unlistenLog();
      unlistenLog = null;
    }

    void listen<GameLaunchLogEvent>('game_launch_log', (event) => {
      if (cancelled || event.payload.game_id !== currentGameId) return;
      const entry: LaunchLogEntry = {
        timestamp: event.payload.timestamp,
        stream: event.payload.stream,
        line: event.payload.line,
      };
      const next = [...launchLogs, entry];
      launchLogs = next.length > 1000 ? next.slice(next.length - 1000) : next;
      if (autoScrollLogs) {
        void tick().then(() => {
          if (logViewportEl) {
            logViewportEl.scrollTop = logViewportEl.scrollHeight;
          }
        });
      }
    }).then((fn) => {
      if (cancelled) {
        fn();
      } else {
        unlistenLog = fn;
      }
    });

    return () => {
      cancelled = true;
      if (unlistenLog) {
        unlistenLog();
        unlistenLog = null;
      }
    };
  });

  onDestroy(() => {
    if (unlistenLog) {
      unlistenLog();
      unlistenLog = null;
    }
  });

  async function saveLaunchConfig() {
    if (draft.target.type === 'prefix' && !draft.target.value.trim()) {
      toast.error('Select a Wine/Proton prefix or switch target to Native.');
      return;
    }
    saving = true;
    try {
      await gamesStore.updateLaunchConfig(novel.id, draft);
      draftByGame = null;
      toast.success('Launch configuration saved');
    } finally {
      saving = false;
    }
  }

  function revertDraft() {
    draftByGame = null;
    commandPreview = null;
  }

  function switchTargetKind(kind: 'native' | 'prefix' | 'emulator') {
    mutateDraft((cfg) => {
      if (kind === 'native') {
        cfg.target = { type: 'native' };
      } else if (kind === 'prefix') {
        const fallback =
          assignedPrefixName || runtimeStore.prefixes[0]?.name || '';
        cfg.target = { type: 'prefix', value: fallback };
      } else {
        const currentEmu =
          cfg.target.type === 'emulator' ? cfg.target.value : 'psx';
        cfg.target = { type: 'emulator', value: currentEmu };
      }
    });
  }

  async function testInSelectedPrefix() {
    if (!testPrefixName) {
      toast.error('Select a prefix to test.');
      return;
    }
    testingLaunch = true;
    try {
      await runtimeService.testGameInPrefix(
        novel.id,
        testPrefixName,
        draft.env_vars,
        draft.gamescope,
      );
      toast.success(`Launched test session in '${testPrefixName}'`);
    } catch (error) {
      console.error('Test launch failed:', error);
      toast.error(`Test launch failed: ${error}`);
    } finally {
      testingLaunch = false;
    }
  }

  function assignTestPrefixToGame() {
    if (!testPrefixName) return;
    mutateDraft((cfg) => {
      cfg.target = { type: 'prefix', value: testPrefixName };
    });
    toast.info(`Draft target updated to '${testPrefixName}'. Save to apply.`);
  }

  function openMigrationModal(source?: string, target?: string) {
    migrationInitialSource = source ?? assignedPrefixName;
    migrationInitialTarget = target ?? testPrefixName;
    migrationOpen = true;
  }

  function togglePresetEnv(key: string, value: string) {
    mutateDraft((cfg) => {
      if (Object.prototype.hasOwnProperty.call(cfg.env_vars, key)) {
        delete cfg.env_vars[key];
      } else {
        cfg.env_vars[key] = value;
      }
    });
  }

  function applyVnDefaults() {
    const isProton =
      assignedPrefix?.runner_type === 'proton' ||
      testPrefixObj?.runner_type === 'proton';
    mutateDraft((cfg) => {
      cfg.env_vars['LANG'] = cfg.env_vars['LANG'] || 'ja_JP.UTF-8';
      cfg.env_vars['TZ'] = cfg.env_vars['TZ'] || 'Asia/Tokyo';
      if (isProton) {
        cfg.env_vars['PROTON_MEDIA_USE_GST'] =
          cfg.env_vars['PROTON_MEDIA_USE_GST'] || '1';
        cfg.env_vars['UMU_RUNTIME_UPDATE'] =
          cfg.env_vars['UMU_RUNTIME_UPDATE'] || '0';
      }
    });
    toast.success('Applied recommended VN environment defaults to draft');
  }

  function updateEnvValue(key: string, value: string) {
    mutateDraft((cfg) => {
      cfg.env_vars[key] = value;
    });
  }

  function renameEnvKey(oldKey: string, nextKeyRaw: string) {
    const nextKey = nextKeyRaw.trim();
    if (!nextKey || nextKey === oldKey) return;
    if (/\s|=/.test(nextKey)) {
      toast.error('Variable name cannot contain spaces or "=".');
      return;
    }
    mutateDraft((cfg) => {
      const val = cfg.env_vars[oldKey] ?? '';
      delete cfg.env_vars[oldKey];
      cfg.env_vars[nextKey] = val;
    });
  }

  function removeEnvKey(key: string) {
    mutateDraft((cfg) => {
      delete cfg.env_vars[key];
    });
  }

  function addEnvVar() {
    const key = newEnvKey.trim();
    if (!key) {
      toast.error('Enter an environment variable name.');
      return;
    }
    if (/\s|=/.test(key)) {
      toast.error('Variable name cannot contain spaces or "=".');
      return;
    }
    mutateDraft((cfg) => {
      cfg.env_vars[key] = newEnvValue;
    });
    newEnvKey = '';
    newEnvValue = '';
  }

  async function saveCustomPreset() {
    const key = customPresetKey.trim();
    if (!key) {
      toast.error('Preset variable key is required.');
      return;
    }
    savingPreset = true;
    try {
      await runtimeStore.saveCustomEnvPreset({
        key,
        value: customPresetValue,
        scope: customPresetScope,
        description: customPresetDesc.trim(),
        builtin: false,
      });
      customPresetKey = '';
      customPresetValue = '';
      customPresetDesc = '';
      customPresetOpen = false;
    } finally {
      savingPreset = false;
    }
  }

  function toggleQuickDll(dll: string) {
    mutateDraft((cfg) => {
      if (Object.prototype.hasOwnProperty.call(cfg.dll_overrides, dll)) {
        delete cfg.dll_overrides[dll];
      } else {
        cfg.dll_overrides[dll] = 'n,b';
      }
    });
  }

  function addDllOverride() {
    const name = newDllName.trim();
    if (!name) {
      toast.error('Enter a DLL name (e.g. quartz or d3d11).');
      return;
    }
    mutateDraft((cfg) => {
      cfg.dll_overrides[name] = newDllMode;
    });
    newDllName = '';
  }

  function updateDllMode(dll: string, mode: string) {
    mutateDraft((cfg) => {
      cfg.dll_overrides[dll] = mode;
    });
  }

  function removeDll(dll: string) {
    mutateDraft((cfg) => {
      delete cfg.dll_overrides[dll];
    });
  }

  async function browseScript(field: 'pre_launch_script' | 'exit_script') {
    const selected = await open({
      multiple: false,
      directory: false,
      title:
        field === 'pre_launch_script'
          ? 'Select Pre-Launch Script'
          : 'Select Exit Script',
    });
    if (typeof selected === 'string' && selected) {
      mutateDraft((cfg) => {
        cfg[field] = selected;
      });
    }
  }

  async function browseTexthookerOverride() {
    const selected = await open({
      multiple: false,
      directory: false,
      title: 'Select Per-Game Texthooker Executable',
    });
    if (typeof selected === 'string' && selected) {
      mutateDraft((cfg) => {
        cfg.texthooker_override = selected;
      });
    }
  }

  async function autoDetectRegistry() {
    const targetPrefix = assignedPrefixName || testPrefixName;
    if (!targetPrefix) {
      toast.error('Assign or create a Wine/Proton prefix first.');
      return;
    }
    detectingRegistry = true;
    try {
      detectedKeys = await runtimeService.detectGameRegistryKeys(
        novel.id,
        targetPrefix,
      );
      if (detectedKeys.length === 0) {
        toast.info(`No matching registry keys found in '${targetPrefix}'.`);
      } else if (!draft.registry_key.trim()) {
        mutateDraft((cfg) => {
          cfg.registry_key = detectedKeys[0].key_path;
        });
      }
    } catch (error) {
      console.error('Registry auto-detection failed:', error);
      toast.error(`Registry auto-detection failed: ${error}`);
    } finally {
      detectingRegistry = false;
    }
  }

  async function loadCommandPreview() {
    previewLoading = true;
    try {
      const override =
        draft.target.type === 'prefix' ? draft.target.value : null;
      commandPreview = await runtimeService.previewLaunchCommand(
        novel.id,
        override,
        draft.env_vars,
        draft.gamescope,
      );
    } catch (error) {
      console.error('Command preview failed:', error);
      toast.error(`Command preview failed: ${error}`);
    } finally {
      previewLoading = false;
    }
  }

  async function clearLogs() {
    try {
      await runtimeService.clearGameLaunchLogs(novel.id);
      launchLogs = [];
    } catch (error) {
      console.error('Failed to clear logs:', error);
      toast.error(`Failed to clear logs: ${error}`);
    }
  }

  async function copyLogs() {
    const text = launchLogs
      .map((l) => `[${l.timestamp}] [${l.stream}] ${l.line}`)
      .join('\n');
    try {
      await navigator.clipboard.writeText(text);
      toast.success('Launch logs copied to clipboard');
    } catch {
      toast.error('Failed to copy logs to clipboard');
    }
  }
</script>

<div class="launch-tab">
  <!-- Sticky Top Action Bar -->
  <div class="action-bar">
    <div class="status-pills">
      {#if draft.target.type === 'prefix'}
        <span class="target-badge prefix">
          <i class="fa-solid fa-layer-group"></i>
          Prefix: {draft.target.value || 'Unselected'}
        </span>
      {:else if draft.target.type === 'emulator'}
        <span class="target-badge emulator">
          <i class="fa-solid fa-gamepad"></i>
          Emulator: {PLATFORM_SHORT_LABELS[draft.target.value]}
        </span>
      {:else}
        <span class="target-badge native">
          <i class="fa-solid fa-terminal"></i>
          Native Execution
        </span>
      {/if}

      {#if dirty}
        <span class="dirty-badge">Unsaved changes</span>
      {/if}
    </div>

    <div class="bar-buttons">
      {#if dirty}
        <button
          type="button"
          class="btn secondary"
          onclick={revertDraft}
          disabled={saving}
        >
          Revert
        </button>
      {/if}
      <button
        type="button"
        class="btn primary"
        onclick={saveLaunchConfig}
        disabled={saving || !dirty}
      >
        <i class={saving ? 'fa-solid fa-spinner fa-spin' : 'fa-solid fa-floppy-disk'}></i>
        {saving ? 'Saving...' : 'Save Launch Config'}
      </button>
    </div>
  </div>

  <!-- Card 1: Runtime Target & Quick Prefix Tester -->
  <section class="launch-card">
    <div class="card-header">
      <div>
        <h3>Runtime Target</h3>
        <p class="card-desc">
          {isLinux
            ? 'Launch natively, inside a Wine/Proton prefix, or via a console/PC-98 emulator.'
            : 'Launch natively or via a console/PC-98 emulator.'}
        </p>
      </div>
      {#if isLinux && runtimeStore.prefixes.length === 0 && draft.target.type === 'prefix'}
        <button
          type="button"
          class="btn secondary"
          onclick={() => goto(resolve('/runtime'))}
        >
          <i class="fa-solid fa-plus"></i>
          Create Prefix
        </button>
      {/if}
    </div>

    <div class="target-toggle-row">
      <button
        type="button"
        class="segment-btn"
        class:active={draft.target.type === 'native'}
        onclick={() => switchTargetKind('native')}
      >
        <i class="fa-solid fa-desktop"></i>
        Native
      </button>
      {#if isLinux}
        <button
          type="button"
          class="segment-btn"
          class:active={draft.target.type === 'prefix'}
          onclick={() => switchTargetKind('prefix')}
        >
          <i class="fa-solid fa-layer-group"></i>
          Wine / Proton Prefix
        </button>
      {/if}
      <button
        type="button"
        class="segment-btn"
        class:active={draft.target.type === 'emulator'}
        onclick={() => switchTargetKind('emulator')}
      >
        <i class="fa-solid fa-gamepad"></i>
        Emulator
      </button>
    </div>

    {#if isLinux && draft.target.type === 'prefix'}
      {#if runtimeStore.prefixes.length === 0}
        <InfoNote>
          No Wine or Proton prefixes exist yet. Visit the Runtime page to download a runner and create a prefix.
        </InfoNote>
      {:else}
        <div class="field-row">
          <label for="assigned-prefix-select">Assigned Prefix</label>
          <div class="inline-field">
            <select
              id="assigned-prefix-select"
              value={assignedPrefixName}
              onchange={(e) => {
                const value = e.currentTarget.value;
                mutateDraft((cfg) => {
                  cfg.target = { type: 'prefix', value };
                });
              }}
            >
              {#if !assignedPrefixName}
                <option value="">Select a prefix...</option>
              {/if}
              {#each runtimeStore.prefixes as p (p.name)}
                <option value={p.name}>
                  {p.name} — {p.runner_name} ({p.runner_type === 'proton'
                    ? 'Proton'
                    : 'Wine'}, {p.arch})
                </option>
              {/each}
            </select>
            <button
              type="button"
              class="btn secondary"
              onclick={() => goto(resolve('/runtime'))}
            >
              Manage Prefixes
            </button>
          </div>
          {#if assignedPrefix && !assignedPrefix.runner_valid}
            <span class="warn-line">
              <i class="fa-solid fa-triangle-exclamation"></i>
              Runner '{assignedPrefix.runner_name}' is missing or invalid on disk.
            </span>
          {/if}
        </div>
      {/if}
    {:else if draft.target.type === 'emulator'}
      {@const selectedPlatform = draft.target.value}
      {@const configured = isEmulatorConfigured(selectedPlatform)}
      <div class="emu-config-panel">
        <div class="field-row">
          <label for="emu-platform-select">Emulator Platform</label>
          <div class="inline-field">
            <select
              id="emu-platform-select"
              value={selectedPlatform}
              onchange={(e) => {
                const plat = e.currentTarget.value as EmulatorPlatform;
                mutateDraft((cfg) => {
                  cfg.target = { type: 'emulator', value: plat };
                });
              }}
            >
              {#each EMULATOR_PLATFORMS as item (item.value)}
                <option value={item.value}>{item.label}</option>
              {/each}
            </select>
            {#if configured}
              <span class="ok-pill">Configured</span>
            {:else}
              <span class="warn-pill">Not configured</span>
            {/if}
            <button
              type="button"
              class="btn secondary"
              onclick={() => goto(resolve('/runtime'))}
            >
              Configure Emulators
            </button>
          </div>
        </div>

        {#if selectedPlatform === 'ps3'}
          <div class="subpanel">
            <div class="subpanel-head">
              <span class="subpanel-title">
                <i class="fa-solid fa-hashtag"></i>
                PS3 (RPCS3) Game ID Target
              </span>
              <span class="subpanel-hint">
                Enter a 9-character Game ID (e.g. BLJM60405) to launch installed
                PKG titles via <code>%RPCS3_GAMEID%</code>, or point Executable
                Path to <code>EBOOT.BIN</code>.
              </span>
            </div>
            <div class="inline-field">
              <input
                type="text"
                class="mono-input"
                placeholder="BLJM60405"
                maxlength={9}
                value={ps3GameIdValue}
                oninput={(e) => (ps3IdInput = e.currentTarget.value)}
              />
              <button
                type="button"
                class="btn secondary"
                disabled={savingPs3Id || !ps3GameIdValue.trim()}
                onclick={applyPs3GameId}
              >
                {savingPs3Id ? 'Saving...' : 'Set as Game Target'}
              </button>
            </div>
          </div>
        {:else if selectedPlatform === 'pc98'}
          <div class="subpanel">
            <div class="subpanel-head">
              <span class="subpanel-title">
                <i class="fa-solid fa-microchip"></i>
                PC-98 NP2kai Hardware Overrides
              </span>
              <span class="subpanel-hint">
                Per-game <code>retroarch-core-options.cfg</code> overrides for this
                title.
              </span>
            </div>

            {#if runtimeStore.pc98BiosStatus && runtimeStore.pc98BiosStatus.missing_files.length > 0}
              <span class="warn-line">
                <i class="fa-solid fa-triangle-exclamation"></i>
                Missing NP2kai BIOS/font files ({runtimeStore.pc98BiosStatus.missing_files.join(
                  ', ',
                )}) in {runtimeStore.pc98BiosStatus.np2kai_dir}
              </span>
            {/if}

            <div class="pc98-grid">
              <div class="field-row">
                <label for="pc98-model">PC-98 Model</label>
                <select
                  id="pc98-model"
                  value={draft.pc98.model}
                  onchange={(e) => {
                    const v = e.currentTarget.value;
                    mutateDraft((cfg) => {
                      cfg.pc98.model = v;
                    });
                  }}
                >
                  {#each PC98_MODELS as opt (opt)}
                    <option value={opt}>{opt || 'Core Default'}</option>
                  {/each}
                </select>
              </div>

              <div class="field-row">
                <label for="pc98-clk">Base Clock</label>
                <select
                  id="pc98-clk"
                  value={draft.pc98.base_clock}
                  onchange={(e) => {
                    const v = e.currentTarget.value;
                    mutateDraft((cfg) => {
                      cfg.pc98.base_clock = v;
                    });
                  }}
                >
                  {#each PC98_BASE_CLOCKS as opt (opt)}
                    <option value={opt}>{opt || 'Core Default'}</option>
                  {/each}
                </select>
              </div>

              <div class="field-row">
                <label for="pc98-mult">CPU Multiplier</label>
                <select
                  id="pc98-mult"
                  value={draft.pc98.cpu_multiplier}
                  onchange={(e) => {
                    const v = e.currentTarget.value;
                    mutateDraft((cfg) => {
                      cfg.pc98.cpu_multiplier = v;
                    });
                  }}
                >
                  {#each PC98_MULTIPLIERS as opt (opt)}
                    <option value={opt}>{opt ? `${opt}x` : 'Core Default'}</option>
                  {/each}
                </select>
              </div>

              <div class="field-row">
                <label for="pc98-ram">RAM Size (MB)</label>
                <select
                  id="pc98-ram"
                  value={draft.pc98.ram_size}
                  onchange={(e) => {
                    const v = e.currentTarget.value;
                    mutateDraft((cfg) => {
                      cfg.pc98.ram_size = v;
                    });
                  }}
                >
                  {#each PC98_RAMS as opt (opt)}
                    <option value={opt}>{opt ? `${opt} MB` : 'Core Default'}</option>
                  {/each}
                </select>
              </div>

              <div class="field-row">
                <label for="pc98-sound">Sound Board</label>
                <select
                  id="pc98-sound"
                  value={draft.pc98.sound_board}
                  onchange={(e) => {
                    const v = e.currentTarget.value;
                    mutateDraft((cfg) => {
                      cfg.pc98.sound_board = v;
                    });
                  }}
                >
                  {#each PC98_SOUND_BOARDS as opt (opt)}
                    <option value={opt}>{opt || 'Core Default'}</option>
                  {/each}
                </select>
              </div>

              <div class="field-row">
                <label for="pc98-gdc">GDC</label>
                <select
                  id="pc98-gdc"
                  value={draft.pc98.gdc}
                  onchange={(e) => {
                    const v = e.currentTarget.value;
                    mutateDraft((cfg) => {
                      cfg.pc98.gdc = v;
                    });
                  }}
                >
                  {#each PC98_GDCS as opt (opt)}
                    <option value={opt}>{opt || 'Core Default'}</option>
                  {/each}
                </select>
              </div>
            </div>
          </div>
        {/if}
      </div>
    {/if}

    <!-- Test in Prefix Sub-Panel (Linux Wine/Proton only) -->
    {#if isLinux && draft.target.type !== 'emulator'}
      <div class="subpanel">
        <div class="subpanel-head">
          <span class="subpanel-title">
            <i class="fa-solid fa-flask"></i>
            Test in Any Prefix
          </span>
          <span class="subpanel-hint">
            Launches with your current draft env &amp; Gamescope settings without
            overwriting saved config
          </span>
        </div>

        {#if runtimeStore.prefixes.length === 0}
          <p class="muted-empty">Create at least one prefix in Runtime to test.</p>
        {:else}
          <div class="test-row">
            <select
              aria-label="Test prefix"
              value={testPrefixName}
              onchange={(e) => (testPrefixOverride = e.currentTarget.value)}
            >
              {#each runtimeStore.prefixes as p (p.name)}
                <option value={p.name}>
                  {p.name} — {p.runner_name} ({p.runner_type === 'proton'
                    ? 'Proton'
                    : 'Wine'})
                </option>
              {/each}
            </select>

            {#if playing}
              <button
                type="button"
                class="btn danger"
                onclick={onStopGame}
              >
                <i class="fa-solid fa-stop"></i>
                Stop
              </button>
            {:else}
              <button
                type="button"
                class="btn primary"
                onclick={testInSelectedPrefix}
                disabled={testingLaunch || !testPrefixName}
              >
                <i
                  class={testingLaunch
                    ? 'fa-solid fa-spinner fa-spin'
                    : 'fa-solid fa-play'}
                ></i>
                Test Launch
              </button>
            {/if}

            <button
              type="button"
              class="btn secondary"
              onclick={assignTestPrefixToGame}
              disabled={!testPrefixName || testPrefixName === assignedPrefixName}
            >
              Use This Prefix
            </button>

            {#if runtimeStore.prefixes.length >= 2}
              <button
                type="button"
                class="btn secondary"
                onclick={() =>
                  openMigrationModal(assignedPrefixName, testPrefixName)}
              >
                <i class="fa-solid fa-clone"></i>
                Copy Savedata &amp; Registry...
              </button>
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  </section>

  <!-- Card 2: Environment Variables & DLL Overrides -->
  <section class="launch-card">
    <div class="card-header">
      <div>
        <h3>
          {isLinux && draft.target.type !== 'emulator'
            ? 'VN Environment Variables & DLL Overrides'
            : 'Environment Variables'}
        </h3>
        <p class="card-desc">
          {isLinux && draft.target.type !== 'emulator'
            ? 'Toggle visual novel compatibility presets, add custom variables, or configure WINEDLLOVERRIDES.'
            : 'Add custom environment variables passed to this game or emulator.'}
        </p>
      </div>
      {#if isLinux && draft.target.type !== 'emulator'}
        <div class="header-actions">
          <button
            type="button"
            class="btn secondary"
            onclick={applyVnDefaults}
          >
            <i class="fa-solid fa-wand-magic-sparkles"></i>
            Apply VN Defaults
          </button>
          <button
            type="button"
            class="btn secondary"
            onclick={() => (customPresetOpen = !customPresetOpen)}
          >
            <i class="fa-solid fa-plus"></i>
            Custom Preset
          </button>
        </div>
      {/if}
    </div>

    {#if isLinux && draft.target.type !== 'emulator'}
      {#if customPresetOpen}
        <div class="inline-form-box">
          <div class="preset-form-grid">
            <input
              type="text"
              placeholder="KEY (e.g. DXVK_ASYNC)"
              bind:value={customPresetKey}
            />
            <input
              type="text"
              placeholder="Value (e.g. 1)"
              bind:value={customPresetValue}
            />
            <select bind:value={customPresetScope}>
              <option value="both">Both</option>
              <option value="proton">Proton</option>
              <option value="wine">Wine</option>
            </select>
          </div>
          <div class="preset-form-bottom">
            <input
              type="text"
              placeholder="Description (optional)"
              bind:value={customPresetDesc}
            />
            <button
              type="button"
              class="btn primary"
              onclick={saveCustomPreset}
              disabled={savingPreset}
            >
              Save Preset
            </button>
            <button
              type="button"
              class="btn secondary"
              onclick={() => (customPresetOpen = false)}
            >
              Cancel
            </button>
          </div>
        </div>
      {/if}

      <div class="presets-chips">
        {#each runtimeStore.envPresets as preset (preset.key)}
          {@const active = Object.prototype.hasOwnProperty.call(
            draft.env_vars,
            preset.key,
          )}
          <div class="preset-chip-wrap" class:active>
            <button
              type="button"
              class="preset-chip"
              class:active
              title={`${preset.key}=${preset.value} — ${preset.description}`}
              onclick={() => togglePresetEnv(preset.key, preset.value)}
            >
              <span class="chip-key">{preset.key}={preset.value}</span>
              <span class="scope-tag">{preset.scope}</span>
            </button>
            {#if !preset.builtin}
              <button
                type="button"
                class="chip-delete"
                title="Delete custom preset"
                onclick={() => runtimeStore.deleteCustomEnvPreset(preset.key)}
                aria-label={`Delete custom preset ${preset.key}`}
              >
                <i class="fa-solid fa-xmark"></i>
              </button>
            {/if}
          </div>
        {/each}
      </div>
    {/if}

    <div class="kv-section">
      <h4>Active Environment Variables</h4>
      {#if envEntries.length > 0}
        <div class="kv-list">
          {#each envEntries as [key, val] (key)}
            <div class="kv-row">
              <input
                type="text"
                class="kv-key"
                value={key}
                onchange={(e) => renameEnvKey(key, e.currentTarget.value)}
              />
              <span class="eq">=</span>
              <input
                type="text"
                class="kv-val"
                value={val}
                oninput={(e) => updateEnvValue(key, e.currentTarget.value)}
              />
              <button
                type="button"
                class="icon-danger"
                onclick={() => removeEnvKey(key)}
                aria-label={`Remove ${key}`}
              >
                <i class="fa-solid fa-trash"></i>
              </button>
            </div>
          {/each}
        </div>
      {/if}

      <div class="kv-add-row">
        <input
          type="text"
          placeholder="Variable name"
          bind:value={newEnvKey}
        />
        <span class="eq">=</span>
        <input
          type="text"
          placeholder="Value"
          bind:value={newEnvValue}
        />
        <button type="button" class="btn secondary" onclick={addEnvVar}>
          Add
        </button>
      </div>
    </div>

    {#if isLinux && draft.target.type !== 'emulator'}
      <div class="kv-section dll-section">
        <h4>DLL Overrides (WINEDLLOVERRIDES)</h4>
        <div class="quick-dlls">
          {#each COMMON_DLLS as dll (dll)}
            {@const active = Object.prototype.hasOwnProperty.call(
              draft.dll_overrides,
              dll,
            )}
            <button
              type="button"
              class="dll-chip"
              class:active
              onclick={() => toggleQuickDll(dll)}
            >
              {dll}
            </button>
          {/each}
        </div>

        {#if dllEntries.length > 0}
          <div class="kv-list">
            {#each dllEntries as [dll, mode] (dll)}
              <div class="kv-row dll">
                <span class="dll-name">{dll}</span>
                <select
                  value={mode}
                  onchange={(e) => updateDllMode(dll, e.currentTarget.value)}
                >
                  {#each DLL_MODES as opt (opt.value)}
                    <option value={opt.value}>{opt.label}</option>
                  {/each}
                </select>
                <button
                  type="button"
                  class="icon-danger"
                  onclick={() => removeDll(dll)}
                  aria-label={`Remove DLL override ${dll}`}
                >
                  <i class="fa-solid fa-trash"></i>
                </button>
              </div>
            {/each}
          </div>
        {/if}

        <div class="kv-add-row">
          <input
            type="text"
            placeholder="DLL name (e.g. mfreadwrite)"
            bind:value={newDllName}
          />
          <select bind:value={newDllMode}>
            {#each DLL_MODES as opt (opt.value)}
              <option value={opt.value}>{opt.label}</option>
            {/each}
          </select>
          <button type="button" class="btn secondary" onclick={addDllOverride}>
            Add Override
          </button>
        </div>
      </div>
    {/if}
  </section>

  <!-- Card 3: Wrappers, Arguments & Scripts -->
  <section class="launch-card">
    <div class="card-header">
      <div>
        <h3>Wrappers, Arguments &amp; Scripts</h3>
        <p class="card-desc">
          {isLinux
            ? 'Configure Gamescope scaling, network sandboxing, launch arguments, and pre/post launch scripts.'
            : 'Configure launch arguments and pre/post launch scripts.'}
        </p>
      </div>
    </div>

    {#if isLinux}
      <div class="toggle-block">
        <label class="switch-row">
          <input
            type="checkbox"
            checked={draft.gamescope.enabled}
            onchange={(e) => {
              const checked = e.currentTarget.checked;
              mutateDraft((cfg) => {
                cfg.gamescope.enabled = checked;
              });
            }}
          />
          <span>Wrap with Gamescope</span>
          {#if depAvailable['gamescope'] === false}
            <span class="warn-pill">gamescope missing on PATH</span>
          {/if}
        </label>

        {#if draft.gamescope.enabled}
          <input
            type="text"
            class="mono-input"
            value={draft.gamescope.parameters}
            placeholder={runtimeStore.gamescopeDefaultParams
              ? `Using global default: ${runtimeStore.gamescopeDefaultParams}`
              : '-W 1920 -H 1080 -f --force-grab-cursor'}
            oninput={(e) => {
              const val = e.currentTarget.value;
              mutateDraft((cfg) => {
                cfg.gamescope.parameters = val;
              });
            }}
          />
        {/if}
      </div>

      <div class="toggle-block">
        <label class="switch-row">
          <input
            type="checkbox"
            checked={draft.disable_network}
            onchange={(e) => {
              const checked = e.currentTarget.checked;
              mutateDraft((cfg) => {
                cfg.disable_network = checked;
              });
            }}
          />
          <span>Disable Network Access (firejail --net=none)</span>
          {#if depAvailable['firejail'] === false}
            <span class="warn-pill">firejail missing on PATH</span>
          {/if}
        </label>
      </div>
    {/if}

    {#if showUmuFields}
      <div class="two-col">
        <div class="field-row">
          <label for="umu-gameid">UMU Game ID (GAMEID)</label>
          <input
            id="umu-gameid"
            type="text"
            class="mono-input"
            value={draft.umu_gameid}
            oninput={(e) => {
              const val = e.currentTarget.value;
              mutateDraft((cfg) => {
                cfg.umu_gameid = val;
              });
            }}
          />
        </div>
        <div class="field-row">
          <label for="umu-store">UMU Store (STORE)</label>
          <input
            id="umu-store"
            type="text"
            class="mono-input"
            value={draft.umu_store}
            oninput={(e) => {
              const val = e.currentTarget.value;
              mutateDraft((cfg) => {
                cfg.umu_store = val;
              });
            }}
          />
        </div>
      </div>
    {/if}

    <div class="two-col">
      <div class="field-row">
        <label for="pre-launch-args">Pre-Launch Wrapper / Env Tokens</label>
        <input
          id="pre-launch-args"
          type="text"
          class="mono-input"
          placeholder="e.g. DXVK_ASYNC=1 gamemoderun mangohud"
          value={draft.pre_launch_args}
          oninput={(e) => {
            const val = e.currentTarget.value;
            mutateDraft((cfg) => {
              cfg.pre_launch_args = val;
            });
          }}
        />
      </div>

      <div class="field-row">
        <label for="game-args">Game Launch Arguments</label>
        <input
          id="game-args"
          type="text"
          class="mono-input"
          placeholder="e.g. -fullscreen"
          value={draft.args}
          oninput={(e) => {
            const val = e.currentTarget.value;
            mutateDraft((cfg) => {
              cfg.args = val;
            });
          }}
        />
      </div>
    </div>

    <div class="field-row">
      <label for="pre-script">Pre-Launch Script</label>
      <div class="inline-field">
        <input
          id="pre-script"
          type="text"
          class="mono-input"
          placeholder="Shell command or script path..."
          value={draft.pre_launch_script}
          oninput={(e) => {
            const val = e.currentTarget.value;
            mutateDraft((cfg) => {
              cfg.pre_launch_script = val;
            });
          }}
        />
        <button
          type="button"
          class="btn secondary"
          onclick={() => browseScript('pre_launch_script')}
        >
          Browse
        </button>
      </div>
      <label class="switch-row small">
        <input
          type="checkbox"
          checked={draft.pre_launch_script_wait}
          onchange={(e) => {
            const checked = e.currentTarget.checked;
            mutateDraft((cfg) => {
              cfg.pre_launch_script_wait = checked;
            });
          }}
        />
        <span>Wait for pre-launch script to finish before starting game</span>
      </label>
    </div>

    <div class="field-row">
      <label for="exit-script">Exit Script (runs after session ends)</label>
      <div class="inline-field">
        <input
          id="exit-script"
          type="text"
          class="mono-input"
          placeholder="Shell command or script path..."
          value={draft.exit_script}
          oninput={(e) => {
            const val = e.currentTarget.value;
            mutateDraft((cfg) => {
              cfg.exit_script = val;
            });
          }}
        />
        <button
          type="button"
          class="btn secondary"
          onclick={() => browseScript('exit_script')}
        >
          Browse
        </button>
      </div>
    </div>

    {#if isLinux && draft.target.type !== 'emulator'}
      <div class="field-row">
        <label for="texthooker-override-input">
          Texthooker Override (runs inside this game's Wine/Proton prefix)
        </label>
        <div class="inline-field">
          <input
            id="texthooker-override-input"
            type="text"
            class="mono-input"
            placeholder={runtimeStore.texthookerSettings.path ||
              'Use global texthooker setting'}
            value={draft.texthooker_override ?? ''}
            oninput={(e) => {
              const val = e.currentTarget.value;
              mutateDraft((cfg) => {
                cfg.texthooker_override = val.trim() ? val : null;
              });
            }}
          />
          <button
            type="button"
            class="btn secondary"
            onclick={browseTexthookerOverride}
          >
            Browse
          </button>
          {#if draft.texthooker_override}
            <button
              type="button"
              class="btn secondary"
              onclick={() =>
                mutateDraft((cfg) => {
                  cfg.texthooker_override = null;
                })}
            >
              Clear
            </button>
          {/if}
          <button
            type="button"
            class="btn secondary"
            disabled={!(assignedPrefixName || testPrefixName) ||
              !(
                draft.texthooker_override || runtimeStore.texthookerSettings.path
              )}
            onclick={() =>
              runtimeStore.launchTexthooker(
                novel.id,
                assignedPrefixName || testPrefixName || null,
              )}
          >
            <i class="fa-solid fa-language"></i>
            Launch Texthooker
          </button>
        </div>
      </div>
    {/if}
  </section>

  <!-- Card 4: Registry Key & Prefix Migration (Linux Wine/Proton only) -->
  {#if isLinux && draft.target.type !== 'emulator'}
    <section class="launch-card">
      <div class="card-header">
        <div>
          <h3>Registry Key &amp; Prefix Migration</h3>
          <p class="card-desc">
            Detect or record this VN's Windows registry subtree so you can migrate
            settings &amp; savedata between Wine/Proton prefixes.
          </p>
        </div>
        {#if runtimeStore.prefixes.length >= 2}
          <button
            type="button"
            class="btn secondary"
            onclick={() =>
              openMigrationModal(assignedPrefixName, testPrefixName)}
          >
            <i class="fa-solid fa-clone"></i>
            Copy Savedata &amp; Registry...
          </button>
        {/if}
      </div>

      <div class="field-row">
        <label for="registry-key-input">Game Registry Key</label>
        <div class="inline-field">
          <input
            id="registry-key-input"
            type="text"
            class="mono-input"
            placeholder="HKCU\\Software\\Vendor\\Game"
            value={draft.registry_key}
            oninput={(e) => {
              const val = e.currentTarget.value;
              mutateDraft((cfg) => {
                cfg.registry_key = val;
              });
            }}
          />
          <button
            type="button"
            class="btn secondary"
            onclick={autoDetectRegistry}
            disabled={detectingRegistry}
          >
            <i
              class={detectingRegistry
                ? 'fa-solid fa-spinner fa-spin'
                : 'fa-solid fa-wand-magic-sparkles'}
            ></i>
            {detectingRegistry ? 'Scanning...' : 'Auto-Detect'}
          </button>
        </div>
      </div>

      {#if detectedKeys.length > 0}
        <div class="detected-grid">
          {#each detectedKeys as item (item.key_path)}
            <button
              type="button"
              class="detected-card"
              class:active={draft.registry_key === item.key_path}
              onclick={() =>
                mutateDraft((cfg) => {
                  cfg.registry_key = item.key_path;
                })}
            >
              <span class="det-key">{item.key_path}</span>
              <span class="det-meta">{item.score} pts · {item.reason}</span>
            </button>
          {/each}
        </div>
      {/if}
    </section>
  {/if}

  <!-- Card 5: Command Preview & Live Launch Log -->
  <section class="launch-card">
    <div class="card-header">
      <div>
        <h3>Command Preview &amp; Live Launch Log</h3>
        <p class="card-desc">
          Inspect the resolved command line and environment before launching, or
          tail live process output.
        </p>
      </div>
      <div class="header-actions">
        <button
          type="button"
          class="btn secondary"
          onclick={loadCommandPreview}
          disabled={previewLoading}
        >
          <i
            class={previewLoading
              ? 'fa-solid fa-spinner fa-spin'
              : 'fa-solid fa-terminal'}
          ></i>
          Preview Command
        </button>
      </div>
    </div>

    {#if commandPreview}
      <div class="preview-box">
        <div class="preview-meta">
          <span>
            <strong>Working Dir:</strong>
            <code>{commandPreview.working_dir}</code>
          </span>
        </div>
        <pre class="preview-cmd">{commandPreview.command_line}</pre>
        {#if commandPreview.warnings.length > 0}
          <div class="preview-warnings">
            {#each commandPreview.warnings as warning (warning)}
              <div>
                <i class="fa-solid fa-triangle-exclamation"></i>
                {warning}
              </div>
            {/each}
          </div>
        {/if}
        {#if commandPreview.effective_env.length > 0}
          <div class="preview-env-list">
            {#each commandPreview.effective_env as [k, v] (k)}
              <span class="env-pill">
                <strong>{k}</strong>={v}
              </span>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    <div class="log-controls">
      <label class="switch-row small">
        <input type="checkbox" bind:checked={autoScrollLogs} />
        <span>Auto-scroll logs</span>
      </label>
      <div class="log-actions">
        <button
          type="button"
          class="btn secondary small"
          onclick={copyLogs}
          disabled={launchLogs.length === 0}
        >
          Copy
        </button>
        <button
          type="button"
          class="btn secondary small"
          onclick={clearLogs}
          disabled={launchLogs.length === 0}
        >
          Clear
        </button>
      </div>
    </div>

    <div class="log-console" bind:this={logViewportEl}>
      {#if launchLogs.length === 0}
        <div class="log-empty">
          No launch logs recorded yet for this game. Start the game to capture
          output.
        </div>
      {:else}
        {#each launchLogs as entry, idx (`${entry.timestamp}-${idx}`)}
          <div class="log-line {entry.stream}">
            <span class="log-ts">[{entry.timestamp}]</span>
            <span class="log-tag">[{entry.stream}]</span>
            <span class="log-text">{entry.line}</span>
          </div>
        {/each}
      {/if}
    </div>
  </section>
</div>

{#if isLinux}
  <PrefixMigrationDialog
    bind:isOpen={migrationOpen}
    {novel}
    initialSourcePrefix={migrationInitialSource}
    initialTargetPrefix={migrationInitialTarget}
    onMigrated={() => {
      draftByGame = null;
    }}
  />
{/if}

<style>
  .launch-tab {
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
    padding-bottom: 2rem;
  }

  .action-bar {
    position: sticky;
    top: 0;
    z-index: 4;
    background: var(--accent);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: var(--big-radius);
    padding: 0.85rem 1.2rem;
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
    flex-wrap: wrap;
    box-shadow: 0 4px 16px rgba(0, 0, 0, 0.2);
  }

  .status-pills,
  .bar-buttons,
  .header-actions {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    flex-wrap: wrap;
  }

  .target-badge {
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    padding: 0.3rem 0.7rem;
    border-radius: 999px;
    font-size: 0.8rem;
    font-weight: 600;
  }

  .target-badge.prefix {
    background: color-mix(in srgb, var(--primary) 18%, transparent);
    color: var(--primary);
    border: 1px solid color-mix(in srgb, var(--primary) 40%, transparent);
  }

  .target-badge.native {
    background: rgba(255, 255, 255, 0.06);
    color: var(--secondary-text);
    border: 1px solid rgba(255, 255, 255, 0.14);
  }

  .dirty-badge {
    font-size: 0.76rem;
    font-weight: 600;
    padding: 0.22rem 0.55rem;
    border-radius: 999px;
    background: rgba(224, 175, 104, 0.18);
    color: #e0af68;
    border: 1px solid rgba(224, 175, 104, 0.35);
  }

  .launch-card {
    background: var(--accent);
    border: 1px solid rgba(255, 255, 255, 0.09);
    border-radius: var(--big-radius);
    padding: 1.25rem 1.4rem;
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
  }

  .card-header h3 {
    margin: 0 0 0.25rem 0;
    font-size: 1.08rem;
    color: var(--main-text);
  }

  .card-desc {
    margin: 0;
    font-size: 0.84rem;
    color: var(--secondary-text);
    opacity: 0.8;
  }

  .target-toggle-row {
    display: flex;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .segment-btn {
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.12);
    color: var(--secondary-text);
    padding: 0.55rem 0.95rem;
    border-radius: var(--small-radius);
    font-size: 0.88rem;
    font-weight: 600;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
  }

  .segment-btn.active {
    background: var(--primary);
    border-color: var(--primary);
    color: #fff;
  }

  .field-row {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .field-row label {
    font-size: 0.84rem;
    font-weight: 600;
    color: var(--secondary-text);
  }

  .inline-field {
    display: flex;
    gap: 0.55rem;
    align-items: center;
  }

  .inline-field input,
  .inline-field select,
  .test-row select,
  .mono-input,
  .kv-row input,
  .kv-row select,
  .kv-add-row input,
  .kv-add-row select,
  .inline-form-box input,
  .inline-form-box select {
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: var(--small-radius);
    color: var(--main-text);
    padding: 0.5rem 0.68rem;
    font-size: 0.86rem;
  }

  .inline-field input,
  .inline-field select,
  .test-row select {
    flex: 1;
  }

  select option {
    background: var(--accent);
    color: var(--main-text);
  }

  .mono-input,
  .kv-key,
  .kv-val,
  .dll-name {
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
  }

  .warn-line {
    color: #e0af68;
    font-size: 0.8rem;
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
  }

  .subpanel {
    background: rgba(0, 0, 0, 0.18);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: var(--small-radius);
    padding: 0.9rem 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.7rem;
  }

  .subpanel-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .subpanel-title {
    font-size: 0.88rem;
    font-weight: 600;
    color: var(--main-text);
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
  }

  .subpanel-hint,
  .muted-empty {
    margin: 0;
    font-size: 0.78rem;
    color: var(--secondary-text);
    opacity: 0.8;
  }

  .test-row {
    display: flex;
    gap: 0.55rem;
    align-items: center;
    flex-wrap: wrap;
  }

  .inline-form-box {
    background: rgba(0, 0, 0, 0.2);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: var(--small-radius);
    padding: 0.85rem;
    display: flex;
    flex-direction: column;
    gap: 0.55rem;
  }

  .preset-form-grid {
    display: grid;
    grid-template-columns: 1fr 1fr auto;
    gap: 0.5rem;
  }

  .preset-form-bottom {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .preset-form-bottom input {
    flex: 1;
  }

  .presets-chips,
  .quick-dlls {
    display: flex;
    flex-wrap: wrap;
    gap: 0.45rem;
  }

  .preset-chip-wrap {
    display: inline-flex;
    align-items: center;
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 999px;
    overflow: hidden;
  }

  .preset-chip-wrap.active {
    background: color-mix(in srgb, var(--primary) 18%, transparent);
    border-color: var(--primary);
  }

  .preset-chip {
    background: transparent;
    border: none;
    color: var(--main-text);
    padding: 0.3rem 0.65rem;
    font-size: 0.78rem;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
  }

  .chip-key {
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
  }

  .scope-tag {
    font-size: 0.68rem;
    text-transform: uppercase;
    padding: 0.08rem 0.35rem;
    border-radius: 4px;
    background: rgba(255, 255, 255, 0.08);
    color: var(--secondary-text);
  }

  .chip-delete {
    background: transparent;
    border: none;
    color: var(--secondary-text);
    cursor: pointer;
    padding: 0.3rem 0.55rem 0.3rem 0.1rem;
    font-size: 0.75rem;
  }

  .chip-delete:hover {
    color: #f7768e;
  }

  .kv-section {
    display: flex;
    flex-direction: column;
    gap: 0.55rem;
    padding-top: 0.5rem;
    border-top: 1px solid rgba(255, 255, 255, 0.06);
  }

  .kv-section h4 {
    margin: 0;
    font-size: 0.88rem;
    color: var(--main-text);
    opacity: 0.9;
  }

  .kv-list {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .kv-row,
  .kv-add-row {
    display: flex;
    align-items: center;
    gap: 0.45rem;
  }

  .kv-key,
  .kv-add-row input:first-child {
    width: 34%;
  }

  .kv-val,
  .kv-add-row input:nth-of-type(2) {
    flex: 1;
  }

  .kv-row.dll {
    display: grid;
    grid-template-columns: 1fr 220px auto;
  }

  .dll-name {
    font-size: 0.84rem;
    color: var(--main-text);
    padding: 0.35rem 0.5rem;
    background: rgba(255, 255, 255, 0.03);
    border-radius: var(--small-radius);
  }

  .dll-chip {
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.12);
    color: var(--secondary-text);
    border-radius: 6px;
    padding: 0.25rem 0.6rem;
    font-size: 0.78rem;
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
    cursor: pointer;
  }

  .dll-chip.active {
    background: color-mix(in srgb, var(--secondary) 22%, transparent);
    border-color: var(--secondary);
    color: var(--main-text);
  }

  .eq {
    color: var(--secondary-text);
    font-weight: 600;
  }

  .icon-danger {
    background: transparent;
    border: none;
    color: var(--secondary-text);
    cursor: pointer;
    padding: 0.4rem;
    border-radius: 6px;
  }

  .icon-danger:hover {
    color: #f7768e;
    background: rgba(247, 118, 142, 0.12);
  }

  .toggle-block {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .switch-row {
    display: inline-flex;
    align-items: center;
    gap: 0.55rem;
    font-size: 0.88rem;
    font-weight: 600;
    color: var(--main-text);
    cursor: pointer;
  }

  .switch-row.small {
    font-size: 0.8rem;
    font-weight: 500;
    color: var(--secondary-text);
  }

  .warn-pill {
    font-size: 0.72rem;
    padding: 0.14rem 0.45rem;
    border-radius: 999px;
    background: rgba(224, 175, 104, 0.18);
    color: #e0af68;
    border: 1px solid rgba(224, 175, 104, 0.35);
  }

  .two-col {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.85rem;
  }

  .detected-grid {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .detected-card {
    text-align: left;
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: 6px;
    padding: 0.5rem 0.75rem;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 0.18rem;
    color: var(--main-text);
  }

  .detected-card.active,
  .detected-card:hover {
    border-color: var(--primary);
    background: color-mix(in srgb, var(--primary) 12%, transparent);
  }

  .det-key {
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
    font-size: 0.8rem;
    word-break: break-all;
  }

  .det-meta {
    font-size: 0.74rem;
    color: var(--secondary-text);
  }

  .preview-box {
    background: rgba(0, 0, 0, 0.25);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: var(--small-radius);
    padding: 0.85rem 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }

  .preview-meta {
    font-size: 0.78rem;
    color: var(--secondary-text);
    word-break: break-all;
  }

  .preview-cmd {
    margin: 0;
    padding: 0.6rem 0.75rem;
    background: rgba(0, 0, 0, 0.35);
    border-radius: 6px;
    color: #9ece6a;
    font-size: 0.8rem;
    white-space: pre-wrap;
    word-break: break-all;
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
  }

  .preview-warnings {
    color: #e0af68;
    font-size: 0.78rem;
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
  }

  .preview-env-list {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
  }

  .env-pill {
    font-size: 0.73rem;
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
    padding: 0.18rem 0.5rem;
    background: rgba(255, 255, 255, 0.05);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: 4px;
    color: var(--secondary-text);
    word-break: break-all;
  }

  .log-controls {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
  }

  .log-actions {
    display: flex;
    gap: 0.45rem;
  }

  .log-console {
    background: rgba(0, 0, 0, 0.35);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: var(--small-radius);
    padding: 0.75rem;
    height: 220px;
    overflow-y: auto;
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
    font-size: 0.76rem;
    line-height: 1.45;
  }

  .log-empty {
    color: var(--secondary-text);
    opacity: 0.6;
    font-family: inherit;
  }

  .log-line {
    display: flex;
    gap: 0.45rem;
    word-break: break-all;
  }

  .log-line.stdout {
    color: var(--main-text);
  }

  .log-line.stderr {
    color: #f7768e;
  }

  .log-line.system {
    color: #7aa2f7;
  }

  .log-ts,
  .log-tag {
    opacity: 0.65;
    flex-shrink: 0;
  }

  .btn {
    border: none;
    border-radius: var(--small-radius);
    padding: 0.5rem 0.9rem;
    font-size: 0.85rem;
    font-weight: 600;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    white-space: nowrap;
  }

  .btn.small {
    padding: 0.32rem 0.65rem;
    font-size: 0.78rem;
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
    background: rgba(255, 255, 255, 0.08);
    border: 1px solid rgba(255, 255, 255, 0.14);
    color: var(--main-text);
  }

  .btn.danger {
    background: rgb(224, 90, 90);
    color: #fff;
  }

  .target-badge.emulator {
    background: color-mix(in srgb, var(--secondary) 18%, transparent);
    color: var(--secondary);
    border: 1px solid color-mix(in srgb, var(--secondary) 40%, transparent);
  }

  .emu-config-panel {
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
  }

  .pc98-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.75rem 0.9rem;
  }

  .pc98-grid select {
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: var(--small-radius);
    color: var(--main-text);
    padding: 0.48rem 0.65rem;
    font-size: 0.85rem;
  }

  .ok-pill {
    font-size: 0.72rem;
    padding: 0.16rem 0.5rem;
    border-radius: 999px;
    background: rgba(158, 206, 106, 0.16);
    color: #9ece6a;
    border: 1px solid rgba(158, 206, 106, 0.35);
    white-space: nowrap;
  }

  @media (max-width: 760px) {
    .two-col,
    .pc98-grid,
    .preset-form-grid {
      grid-template-columns: 1fr;
    }

    .kv-row.dll {
      grid-template-columns: 1fr;
    }
  }
</style>
