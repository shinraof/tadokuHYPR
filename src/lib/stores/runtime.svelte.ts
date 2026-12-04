import { gamesStore } from '$lib/stores/games.svelte';
import * as runtimeService from '$lib/services/runtime.service';
import type {
  CodecInfo,
  ConfigImportPreview,
  CreatePrefixRequest,
  DetectedSavedataCandidate,
  DeviceCodeInfo,
  EditPrefixRequest,
  EmulatorsSettings,
  EnvPreset,
  ExportFormat,
  ExportSummary,
  GameSavedataConfig,
  GdriveAuthStatus,
  ImportGameConfigRequest,
  ImportGameConfigResult,
  ImportPrefixConfigRequest,
  InstalledRunner,
  Pc98BiosStatus,
  PrefixUtility,
  PrefixView,
  ResolvedRuntimePaths,
  RunnerRelease,
  RunnerSource,
  RuntimePaths,
  RuntimeTaskFinished,
  RuntimeTaskLog,
  RuntimeTaskProgress,
  RuntimeTaskStarted,
  SavedataSettings,
  SavedataSyncFinishedEvent,
  SavedataSyncResult,
  SyncConflict,
  SystemDependencyStatus,
  TexthookerLaunchResult,
  TexthookerSettings,
  WinetrickPreset,
} from '$lib/types';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { platform } from '@tauri-apps/plugin-os';
import { toast } from 'svelte-sonner';

export type SavedataSyncDialogPhase = 'syncing' | 'conflict' | 'error';
export type ConflictChoice = 'prefer_remote' | 'prefer_local' | 'skip' | 'cancel';

export interface SavedataSyncDialogState {
  gameId: string;
  title: string;
  phase: SavedataSyncDialogPhase;
  isPreLaunch: boolean;
  conflicts: SyncConflict[];
  errorMessage: string | null;
  resolveConflict?: (choice: ConflictChoice) => void;
  resolveError?: (launchAnyway: boolean) => void;
}

export interface ActiveRuntimeTask {
  taskId: string;
  title: string;
  steps: string[];
  stepIndex: number;
  stepLabel: string;
  percent: number;
  detail: string;
  running: boolean;
  success: boolean | null;
  error: string | null;
  logs: Array<{ level: string; line: string }>;
}

interface ReleaseCacheEntry {
  releases: RunnerRelease[];
  page: number;
  hasMore: boolean;
  includePrereleases: boolean;
}

class RuntimeStore {
  installedRunners: InstalledRunner[] = $state([]);
  loadingInstalled: boolean = $state(false);
  prefixes: PrefixView[] = $state([]);
  loadingPrefixes: boolean = $state(false);
  codecCatalog: CodecInfo[] = $state([]);
  winetrickPresets: WinetrickPreset[] = $state([]);
  envPresets: EnvPreset[] = $state([]);
  gamescopeDefaultParams: string = $state('');
  texthookerSettings: TexthookerSettings = $state({
    enabled: false,
    path: '',
    auto_launch: false,
    auto_launch_delay_secs: 3,
    auto_attach_textractor: true,
  });
  emulatorsSettings: EmulatorsSettings = $state({
    psx: { path: '', args: '' },
    ps2: { path: '', args: '' },
    ps3: { path: '', args: '' },
    psp: { path: '', args: '' },
    switch: { path: '', args: '' },
    pc98: { retroarch_path: '', core_path: '', system_path: '', args: '' },
  });
  pc98BiosStatus: Pc98BiosStatus | null = $state(null);
  dependencies: SystemDependencyStatus | null = $state(null);
  runtimePaths: RuntimePaths = $state({
    wine_runners_dir: '',
    proton_runners_dir: '',
    prefixes_dir: '',
    font_folder: '',
  });
  resolvedPaths: ResolvedRuntimePaths | null = $state(null);

  releasesBySource: Record<RunnerSource, ReleaseCacheEntry> = $state({
    proton_ge: {
      releases: [],
      page: 0,
      hasMore: true,
      includePrereleases: false,
    },
    proton_salkim: {
      releases: [],
      page: 0,
      hasMore: true,
      includePrereleases: false,
    },
    proton_cachyos: {
      releases: [],
      page: 0,
      hasMore: true,
      includePrereleases: false,
    },
    wine_kron4ek: {
      releases: [],
      page: 0,
      hasMore: true,
      includePrereleases: false,
    },
  });
  loadingReleases: Record<RunnerSource, boolean> = $state({
    proton_ge: false,
    proton_salkim: false,
    proton_cachyos: false,
    wine_kron4ek: false,
  });

  activeTask: ActiveRuntimeTask | null = $state(null);
  consoleOpen: boolean = $state(false);

  savedataSettings: SavedataSettings = $state({
    enabled: false,
    auto_detect: true,
    sync_all_by_default: false,
    gdrive_root_folder: 'TadokuHYPR',
    gdrive_client_id: '',
  });
  gdriveAuth: GdriveAuthStatus = $state({
    connected: false,
    has_client_id: false,
    has_client_secret: false,
    account_email: null,
    account_name: null,
    root_folder: 'TadokuHYPR',
  });
  syncingGameId: string | null = $state(null);
  lastSyncByGame: Record<string, SavedataSyncResult> = $state({});
  syncDialog: SavedataSyncDialogState | null = $state(null);

  #unlisteners: UnlistenFn[] = [];
  #initialized = false;

  async init(): Promise<void> {
    if (this.#initialized) {
      return;
    }
    this.#initialized = true;

    const taskUnlisteners = await Promise.all([
      listen<RuntimeTaskStarted>('runtime_task_started', (event) => {
        const p = event.payload;
        this.activeTask = {
          taskId: p.task_id,
          title: p.title,
          steps: p.steps,
          stepIndex: 0,
          stepLabel: p.steps[0] ?? 'Starting...',
          percent: 0,
          detail: '',
          running: true,
          success: null,
          error: null,
          logs: [],
        };
      }),
      listen<RuntimeTaskProgress>('runtime_task_progress', (event) => {
        const p = event.payload;
        if (!this.activeTask || this.activeTask.taskId !== p.task_id) return;
        this.activeTask = {
          ...this.activeTask,
          stepIndex: p.step_index,
          stepLabel: p.step_label,
          percent: p.percent,
          detail: p.detail,
        };
      }),
      listen<RuntimeTaskLog>('runtime_task_log', (event) => {
        const p = event.payload;
        if (!this.activeTask || this.activeTask.taskId !== p.task_id) return;
        this.activeTask = {
          ...this.activeTask,
          logs: [...this.activeTask.logs, { level: p.level, line: p.line }],
        };
      }),
      listen<RuntimeTaskFinished>('runtime_task_finished', (event) => {
        const p = event.payload;
        if (!this.activeTask || this.activeTask.taskId !== p.task_id) return;
        this.activeTask = {
          ...this.activeTask,
          running: false,
          success: p.success,
          error: p.error,
          percent: p.success ? 100 : this.activeTask.percent,
        };
        if (p.success && platform() === 'linux') {
          void Promise.all([
            this.refreshInstalled(),
            this.refreshPrefixes(),
          ]);
        }
      }),
      listen<SavedataSyncFinishedEvent>(
        'savedata_sync_finished',
        (event) => {
          const p = event.payload;
          if (p.error) {
            toast.error(`Cloud save sync failed (${p.title}): ${p.error}`);
            return;
          }
          if (p.result) {
            this.lastSyncByGame = {
              ...this.lastSyncByGame,
              [p.game_id]: p.result,
            };
            if (p.result.restored_savedata_config) {
              void gamesStore.refresh();
            }
            const totalChanges =
              p.result.uploaded.length +
              p.result.downloaded.length +
              p.result.deleted_local.length +
              p.result.deleted_remote.length;
            if (p.result.deferred_conflicts.length > 0) {
              toast.info(
                `Cloud sync finished for ${p.title} with ${p.result.deferred_conflicts.length} conflict(s) pending`,
              );
            } else if (totalChanges > 0) {
              toast.success(
                `Synced saves for ${p.title} (${p.result.uploaded.length}↑, ${p.result.downloaded.length}↓)`,
              );
            }
          }
        },
      ),
    ]);
    this.#unlisteners = [...taskUnlisteners];

    gamesStore.registerPreLaunchHook((gameId) => this.runPreLaunchSync(gameId));

    await Promise.all([
      this.refreshEmulatorsSettings(),
      this.refreshPc98BiosStatus(),
      this.refreshSavedataSettings(),
      this.refreshGdriveAuth(),
    ]);

    if (platform() !== 'linux') {
      return;
    }

    const unlistenTexthooker = await listen<{ game_id: string; error: string }>(
      'texthooker_error',
      (event) => {
        toast.error(`Texthooker auto-launch failed: ${event.payload.error}`);
      },
    );
    this.#unlisteners.push(unlistenTexthooker);

    const [, , , codecs, presets, envPresets, gamescopeParams, texthooker] =
      await Promise.all([
        this.refreshPaths(),
        this.refreshDependencies(),
        this.refreshInstalled(),
        runtimeService.getCodecCatalog().catch(() => [] as CodecInfo[]),
        runtimeService.getWinetrickPresets().catch(() => [] as WinetrickPreset[]),
        runtimeService.listEnvPresets().catch(() => [] as EnvPreset[]),
        runtimeService.getGamescopeDefaultParams().catch(() => ''),
        runtimeService.getTexthookerSettings().catch(
          (): TexthookerSettings => ({
            enabled: false,
            path: '',
            auto_launch: false,
            auto_launch_delay_secs: 3,
            auto_attach_textractor: true,
          }),
        ),
      ]);
    this.codecCatalog = codecs;
    this.winetrickPresets = presets;
    this.envPresets = envPresets;
    this.gamescopeDefaultParams = gamescopeParams;
    this.texthookerSettings = texthooker;
    await this.refreshPrefixes();
  }

  destroy(): void {
    for (const unlisten of this.#unlisteners) {
      unlisten();
    }
    this.#unlisteners = [];
    this.#initialized = false;
  }

  async refreshInstalled(): Promise<void> {
    if (platform() !== 'linux') return;
    this.loadingInstalled = true;
    try {
      this.installedRunners = await runtimeService.listInstalledRunners();
    } catch (error) {
      console.error('Failed to list installed runners:', error);
      toast.error(`Failed to list installed runners: ${error}`);
    } finally {
      this.loadingInstalled = false;
    }
  }

  async refreshDependencies(): Promise<void> {
    if (platform() !== 'linux') return;
    try {
      this.dependencies = await runtimeService.getSystemDependencies();
    } catch (error) {
      console.error('Failed to check system dependencies:', error);
      toast.error(`Failed to check system dependencies: ${error}`);
    }
  }

  async refreshPaths(): Promise<void> {
    if (platform() !== 'linux') return;
    try {
      const [paths, resolved] = await Promise.all([
        runtimeService.getRuntimePaths(),
        runtimeService.getResolvedRuntimePaths(),
      ]);
      this.runtimePaths = paths;
      this.resolvedPaths = resolved;
    } catch (error) {
      console.error('Failed to load runtime paths:', error);
      toast.error(`Failed to load runtime paths: ${error}`);
    }
  }

  async saveRuntimePaths(paths: RuntimePaths): Promise<void> {
    try {
      this.runtimePaths = paths;
      this.resolvedPaths = await runtimeService.setRuntimePaths(paths);
      await this.refreshInstalled();
      toast.success('Runtime paths saved');
    } catch (error) {
      console.error('Failed to save runtime paths:', error);
      toast.error(`Failed to save runtime paths: ${error}`);
      throw error;
    }
  }

  async fetchReleases(
    source: RunnerSource,
    page = 1,
    includePrereleases = false,
    append = false,
  ): Promise<void> {
    this.loadingReleases[source] = true;
    try {
      const fetched = await runtimeService.fetchRunnerReleases(
        source,
        page,
        includePrereleases,
      );
      const prev = append ? this.releasesBySource[source].releases : [];
      const seenTags = new Set(prev.map((r) => r.tag));
      const merged = [...prev, ...fetched.filter((r) => !seenTags.has(r.tag))];

      this.releasesBySource[source] = {
        releases: merged,
        page,
        hasMore: fetched.length > 0,
        includePrereleases,
      };
    } catch (error) {
      console.error(`Failed to fetch releases for ${source}:`, error);
      toast.error(`Failed to fetch releases: ${error}`);
    } finally {
      this.loadingReleases[source] = false;
    }
  }

  async downloadRunner(
    source: RunnerSource,
    tag: string,
    variantId: string,
  ): Promise<InstalledRunner | null> {
    if (this.activeTask?.running) {
      toast.info('A runtime task is already in progress.');
      this.consoleOpen = true;
      return null;
    }

    const taskId = crypto.randomUUID();
    this.activeTask = {
      taskId,
      title: `Installing ${tag}`,
      steps: [
        'Fetching release metadata',
        'Downloading archive',
        'Verifying checksum',
        'Extracting runner',
      ],
      stepIndex: 0,
      stepLabel: 'Preparing...',
      percent: 0,
      detail: '',
      running: true,
      success: null,
      error: null,
      logs: [],
    };
    this.consoleOpen = true;

    try {
      const installed = await runtimeService.downloadRunner(
        source,
        tag,
        variantId,
        taskId,
      );
      await this.refreshInstalled();
      toast.success(`Installed ${installed.name}`);
      return installed;
    } catch (error) {
      console.error('Failed to download runner:', error);
      const msg = String(error);
      if (msg.toLowerCase().includes('cancel')) {
        toast.info('Runner download cancelled');
      } else {
        toast.error(`Runner installation failed: ${msg}`);
      }
      return null;
    }
  }

  async deleteRunner(path: string, name: string): Promise<void> {
    try {
      await runtimeService.deleteRunner(path);
      await this.refreshInstalled();
      toast.success(`Deleted runner ${name}`);
    } catch (error) {
      console.error('Failed to delete runner:', error);
      toast.error(`Failed to delete runner: ${error}`);
    }
  }

  async cancelActiveTask(): Promise<void> {
    if (!this.activeTask?.running) return;
    try {
      await runtimeService.cancelRuntimeTask(this.activeTask.taskId);
    } catch (error) {
      console.error('Failed to cancel task:', error);
      toast.error(`Failed to cancel task: ${error}`);
    }
  }

  async refreshPrefixes(): Promise<void> {
    if (platform() !== 'linux') return;
    this.loadingPrefixes = true;
    try {
      this.prefixes = await runtimeService.listPrefixes();
    } catch (error) {
      console.error('Failed to list prefixes:', error);
      toast.error(`Failed to list prefixes: ${error}`);
    } finally {
      this.loadingPrefixes = false;
    }
  }

  async createPrefix(request: CreatePrefixRequest): Promise<PrefixView | null> {
    if (this.activeTask?.running) {
      toast.info('A runtime task is already in progress.');
      this.consoleOpen = true;
      return null;
    }

    const taskId = crypto.randomUUID();
    this.activeTask = {
      taskId,
      title: `Creating prefix: ${request.name}`,
      steps: ['Initializing prefix (wineboot)'],
      stepIndex: 0,
      stepLabel: 'Preparing...',
      percent: 0,
      detail: '',
      running: true,
      success: null,
      error: null,
      logs: [],
    };
    this.consoleOpen = true;

    try {
      const created = await runtimeService.createPrefix(request, taskId);
      await Promise.all([this.refreshPrefixes(), this.refreshInstalled()]);
      toast.success(`Prefix '${created.name}' ready`);
      return created;
    } catch (error) {
      console.error('Failed to create prefix:', error);
      const msg = String(error);
      if (msg.toLowerCase().includes('cancel')) {
        toast.info('Prefix creation cancelled');
      } else {
        toast.error(`Prefix creation failed: ${msg}`);
      }
      await Promise.all([this.refreshPrefixes(), this.refreshInstalled()]);
      return null;
    }
  }

  async editPrefix(request: EditPrefixRequest): Promise<PrefixView | null> {
    if (this.activeTask?.running) {
      toast.info('A runtime task is already in progress.');
      this.consoleOpen = true;
      return null;
    }

    const taskId = crypto.randomUUID();
    this.activeTask = {
      taskId,
      title: `Updating prefix: ${request.name}`,
      steps: ['Preparing prefix updates'],
      stepIndex: 0,
      stepLabel: 'Preparing...',
      percent: 0,
      detail: '',
      running: true,
      success: null,
      error: null,
      logs: [],
    };
    this.consoleOpen = true;

    try {
      const updated = await runtimeService.editPrefix(request, taskId);
      await Promise.all([this.refreshPrefixes(), this.refreshInstalled()]);
      toast.success(`Updated prefix '${updated.name}'`);
      return updated;
    } catch (error) {
      console.error('Failed to edit prefix:', error);
      const msg = String(error);
      if (msg.toLowerCase().includes('cancel')) {
        toast.info('Prefix update cancelled');
      } else {
        toast.error(`Prefix update failed: ${msg}`);
      }
      await Promise.all([this.refreshPrefixes(), this.refreshInstalled()]);
      return null;
    }
  }

  async renamePrefix(
    oldName: string,
    newName: string,
  ): Promise<PrefixView | null> {
    try {
      const updated = await runtimeService.renamePrefix(oldName, newName);
      await Promise.all([
        this.refreshPrefixes(),
        this.refreshInstalled(),
        gamesStore.refresh(),
      ]);
      toast.success(`Renamed prefix '${oldName}' to '${newName}'`);
      return updated;
    } catch (error) {
      console.error('Failed to rename prefix:', error);
      toast.error(`Failed to rename prefix: ${error}`);
      return null;
    }
  }

  async deletePrefix(name: string): Promise<void> {
    try {
      await runtimeService.deletePrefix(name);
      await Promise.all([this.refreshPrefixes(), this.refreshInstalled()]);
      toast.success(`Deleted prefix '${name}'`);
    } catch (error) {
      console.error('Failed to delete prefix:', error);
      toast.error(`Failed to delete prefix: ${error}`);
    }
  }

  async runPrefixUtility(
    prefixName: string,
    utility: PrefixUtility,
  ): Promise<void> {
    try {
      await runtimeService.runPrefixUtility(prefixName, utility);
    } catch (error) {
      console.error('Failed to run prefix utility:', error);
      toast.error(`Failed to launch utility: ${error}`);
    }
  }

  async openPrefixTerminal(prefixName: string): Promise<void> {
    try {
      await runtimeService.openPrefixTerminal(prefixName);
    } catch (error) {
      console.error('Failed to open prefix terminal:', error);
      toast.error(`Failed to open terminal: ${error}`);
    }
  }

  async refreshEnvPresets(): Promise<void> {
    if (platform() !== 'linux') return;
    try {
      this.envPresets = await runtimeService.listEnvPresets();
    } catch (error) {
      console.error('Failed to load environment presets:', error);
      toast.error(`Failed to load environment presets: ${error}`);
    }
  }

  async saveCustomEnvPreset(preset: EnvPreset): Promise<void> {
    try {
      this.envPresets = await runtimeService.saveCustomEnvPreset(preset);
      toast.success(`Saved preset ${preset.key}`);
    } catch (error) {
      console.error('Failed to save custom preset:', error);
      toast.error(`Failed to save preset: ${error}`);
      throw error;
    }
  }

  async deleteCustomEnvPreset(key: string): Promise<void> {
    try {
      this.envPresets = await runtimeService.deleteCustomEnvPreset(key);
      toast.success(`Removed custom preset ${key}`);
    } catch (error) {
      console.error('Failed to delete custom preset:', error);
      toast.error(`Failed to delete preset: ${error}`);
      throw error;
    }
  }

  async setGamescopeDefaultParams(params: string): Promise<void> {
    try {
      const cleaned = params.trim();
      await runtimeService.setGamescopeDefaultParams(cleaned);
      this.gamescopeDefaultParams = cleaned;
      toast.success('Default Gamescope parameters saved');
    } catch (error) {
      console.error('Failed to save default gamescope parameters:', error);
      toast.error(`Failed to save Gamescope parameters: ${error}`);
      throw error;
    }
  }

  async refreshTexthookerSettings(): Promise<void> {
    if (platform() !== 'linux') return;
    try {
      this.texthookerSettings = await runtimeService.getTexthookerSettings();
    } catch (error) {
      console.error('Failed to load texthooker settings:', error);
      toast.error(`Failed to load texthooker settings: ${error}`);
    }
  }

  async saveTexthookerSettings(next: TexthookerSettings): Promise<void> {
    try {
      const cleaned: TexthookerSettings = {
        ...next,
        path: next.path.trim(),
        auto_launch_delay_secs: Math.max(
          0,
          Math.min(60, Math.floor(next.auto_launch_delay_secs || 0)),
        ),
      };
      await runtimeService.setTexthookerSettings(cleaned);
      this.texthookerSettings = cleaned;
      toast.success('Texthooker settings saved');
    } catch (error) {
      console.error('Failed to save texthooker settings:', error);
      toast.error(`Failed to save texthooker settings: ${error}`);
      throw error;
    }
  }

  async launchTexthooker(
    gameId: string,
    prefixOverride?: string | null,
  ): Promise<TexthookerLaunchResult | null> {
    if (platform() !== 'linux') return null;
    try {
      const res = await runtimeService.launchTexthooker(gameId, prefixOverride);
      const attachNote = res.attached_target
        ? ` (attach: ${res.attached_target})`
        : '';
      toast.success(
        `Texthooker launched in prefix '${res.prefix_name}'${attachNote}`,
      );
      return res;
    } catch (error) {
      console.error('Failed to launch texthooker:', error);
      toast.error(`Failed to launch texthooker: ${error}`);
      return null;
    }
  }

  async refreshEmulatorsSettings(): Promise<void> {
    try {
      this.emulatorsSettings = await runtimeService.getEmulatorsSettings();
    } catch (error) {
      console.error('Failed to load emulator settings:', error);
      toast.error(`Failed to load emulator settings: ${error}`);
    }
  }

  async saveEmulatorsSettings(next: EmulatorsSettings): Promise<void> {
    try {
      await runtimeService.setEmulatorsSettings(next);
      this.emulatorsSettings = await runtimeService.getEmulatorsSettings();
      await this.refreshPc98BiosStatus();
      toast.success('Emulator settings saved');
    } catch (error) {
      console.error('Failed to save emulator settings:', error);
      toast.error(`Failed to save emulator settings: ${error}`);
      throw error;
    }
  }

  async refreshPc98BiosStatus(): Promise<void> {
    try {
      this.pc98BiosStatus = await runtimeService.getPc98BiosStatus();
    } catch (error) {
      console.error('Failed to inspect PC-98 BIOS status:', error);
    }
  }

  async exportGameConfig(
    gameId: string,
    format: ExportFormat,
    destPath: string,
  ): Promise<ExportSummary | null> {
    try {
      const summary = await runtimeService.exportGameConfig(
        gameId,
        format,
        destPath,
      );
      toast.success(`Exported config to ${summary.path}`);
      return summary;
    } catch (error) {
      console.error('Failed to export game config:', error);
      toast.error(`Failed to export config: ${error}`);
      return null;
    }
  }

  async exportPrefixConfig(
    prefixName: string,
    destPath: string,
  ): Promise<ExportSummary | null> {
    try {
      const summary = await runtimeService.exportPrefixConfig(
        prefixName,
        destPath,
      );
      toast.success(`Exported prefix '${prefixName}' to ${summary.path}`);
      return summary;
    } catch (error) {
      console.error('Failed to export prefix config:', error);
      toast.error(`Failed to export prefix config: ${error}`);
      return null;
    }
  }

  async inspectConfigFile(
    filePath: string,
  ): Promise<ConfigImportPreview | null> {
    try {
      return await runtimeService.inspectConfigFile(filePath);
    } catch (error) {
      console.error('Failed to inspect config file:', error);
      toast.error(`Invalid config file: ${error}`);
      return null;
    }
  }

  async importGameConfig(
    request: ImportGameConfigRequest,
  ): Promise<ImportGameConfigResult | null> {
    if (this.activeTask?.running) {
      toast.info('A runtime task is already in progress.');
      this.consoleOpen = true;
      return null;
    }

    const taskId = crypto.randomUUID();
    this.activeTask = {
      taskId,
      title: `Importing config: ${request.title || 'Game'}`,
      steps: ['Preparing import'],
      stepIndex: 0,
      stepLabel: 'Preparing...',
      percent: 0,
      detail: '',
      running: true,
      success: null,
      error: null,
      logs: [],
    };
    this.consoleOpen = true;

    try {
      const result = await runtimeService.importGameConfig(request, taskId);
      if (platform() === 'linux') {
        await Promise.all([
          gamesStore.refresh(),
          this.refreshPrefixes(),
          this.refreshInstalled(),
          this.refreshEnvPresets(),
        ]);
      } else {
        await gamesStore.refresh();
      }
      toast.success(
        request.existing_game_id
          ? `Applied config to '${result.title}'`
          : `Imported '${result.title}'`,
      );
      return result;
    } catch (error) {
      console.error('Failed to import game config:', error);
      const msg = String(error);
      if (msg.toLowerCase().includes('cancel')) {
        toast.info('Config import cancelled');
      } else {
        toast.error(`Config import failed: ${msg}`);
      }
      if (platform() === 'linux') {
        await Promise.all([this.refreshPrefixes(), this.refreshInstalled()]);
      }
      return null;
    }
  }

  async importPrefixConfig(
    request: ImportPrefixConfigRequest,
  ): Promise<PrefixView | null> {
    if (platform() !== 'linux') {
      toast.error('Importing prefixes is only supported on Linux.');
      return null;
    }
    if (this.activeTask?.running) {
      toast.info('A runtime task is already in progress.');
      this.consoleOpen = true;
      return null;
    }

    const taskId = crypto.randomUUID();
    this.activeTask = {
      taskId,
      title: `Importing prefix${request.prefix_name_override ? `: ${request.prefix_name_override}` : ''}`,
      steps: ['Preparing prefix import'],
      stepIndex: 0,
      stepLabel: 'Preparing...',
      percent: 0,
      detail: '',
      running: true,
      success: null,
      error: null,
      logs: [],
    };
    this.consoleOpen = true;

    try {
      const view = await runtimeService.importPrefixConfig(request, taskId);
      await Promise.all([this.refreshPrefixes(), this.refreshInstalled()]);
      toast.success(`Imported prefix '${view.name}'`);
      return view;
    } catch (error) {
      console.error('Failed to import prefix config:', error);
      const msg = String(error);
      if (msg.toLowerCase().includes('cancel')) {
        toast.info('Prefix import cancelled');
      } else {
        toast.error(`Prefix import failed: ${msg}`);
      }
      await Promise.all([this.refreshPrefixes(), this.refreshInstalled()]);
      return null;
    }
  }

  async refreshSavedataSettings(): Promise<void> {
    try {
      this.savedataSettings = await runtimeService.getSavedataSettings();
    } catch (error) {
      console.error('Failed to load savedata settings:', error);
    }
  }

  async saveSavedataSettings(next: SavedataSettings): Promise<void> {
    try {
      const saved = await runtimeService.setSavedataSettings(next);
      this.savedataSettings = saved;
      await this.refreshGdriveAuth();
      toast.success('Cloud savedata settings saved');
    } catch (error) {
      console.error('Failed to save savedata settings:', error);
      toast.error(`Failed to save savedata settings: ${error}`);
      throw error;
    }
  }

  async refreshGdriveAuth(): Promise<void> {
    try {
      this.gdriveAuth = await runtimeService.getGdriveAuthStatus();
    } catch (error) {
      console.error('Failed to read Google Drive auth status:', error);
    }
  }

  async saveGdriveCredentials(
    clientId: string,
    clientSecret: string | null,
  ): Promise<GdriveAuthStatus | null> {
    try {
      const status = await runtimeService.saveGdriveCredentials(
        clientId,
        clientSecret,
      );
      this.gdriveAuth = status;
      this.savedataSettings = {
        ...this.savedataSettings,
        gdrive_client_id: clientId.trim(),
      };
      toast.success('Google OAuth credentials saved');
      return status;
    } catch (error) {
      console.error('Failed to save Google credentials:', error);
      toast.error(`Failed to save credentials: ${error}`);
      return null;
    }
  }

  async startGdriveDeviceLogin(): Promise<DeviceCodeInfo | null> {
    try {
      return await runtimeService.startGdriveDeviceLogin();
    } catch (error) {
      console.error('Failed to start Google sign-in:', error);
      toast.error(`Google sign-in failed to start: ${error}`);
      return null;
    }
  }

  async pollGdriveDeviceLogin(
    deviceCode: string,
    intervalSecs: number,
    expiresInSecs: number,
    taskId: string,
  ): Promise<GdriveAuthStatus | null> {
    try {
      const status = await runtimeService.pollGdriveDeviceLogin(
        deviceCode,
        intervalSecs,
        expiresInSecs,
        taskId,
      );
      this.gdriveAuth = status;
      toast.success(
        status.account_email
          ? `Signed in to Google Drive as ${status.account_email}`
          : 'Signed in to Google Drive',
      );
      return status;
    } catch (error) {
      const msg = String(error);
      if (!msg.toLowerCase().includes('cancel')) {
        toast.error(`Google sign-in failed: ${msg}`);
      }
      return null;
    }
  }

  async cancelGdriveDeviceLogin(taskId: string): Promise<void> {
    try {
      await runtimeService.cancelRuntimeTask(taskId);
    } catch (error) {
      console.error('Failed cancelling device login:', error);
    }
  }

  async logoutGdrive(): Promise<void> {
    try {
      this.gdriveAuth = await runtimeService.logoutGdrive();
      toast.success('Signed out of Google Drive');
    } catch (error) {
      console.error('Failed to sign out of Google Drive:', error);
      toast.error(`Failed to sign out: ${error}`);
    }
  }

  async updateGameSavedataConfig(
    gameId: string,
    savedata: GameSavedataConfig,
  ): Promise<void> {
    try {
      await runtimeService.updateGameSavedataConfig(gameId, savedata);
      await gamesStore.refresh();
      toast.success('Savedata configuration saved');
    } catch (error) {
      console.error('Failed to save game savedata config:', error);
      toast.error(`Failed to save savedata config: ${error}`);
      throw error;
    }
  }

  async autoDetectGameSavedata(
    gameId: string,
  ): Promise<DetectedSavedataCandidate[]> {
    try {
      return await runtimeService.autoDetectGameSavedata(gameId);
    } catch (error) {
      console.error('Failed to auto-detect savedata:', error);
      toast.error(`Auto-detect failed: ${error}`);
      return [];
    }
  }

  async resetGameSyncManifest(gameId: string): Promise<void> {
    try {
      await runtimeService.resetGameSyncManifest(gameId);
      const next = { ...this.lastSyncByGame };
      delete next[gameId];
      this.lastSyncByGame = next;
      toast.success('Reset sync manifest for this game');
    } catch (error) {
      console.error('Failed resetting sync manifest:', error);
      toast.error(`Failed resetting manifest: ${error}`);
    }
  }

  async runPreLaunchSync(gameId: string): Promise<boolean> {
    if (!this.savedataSettings.enabled || !this.gdriveAuth.connected) {
      return true;
    }
    const game = gamesStore.getById(gameId);
    if (!game) return true;
    if (!game.savedata?.gdrive_enabled && !this.savedataSettings.sync_all_by_default) {
      return true;
    }
    return this.syncGameSavedataInteractive(gameId, true);
  }

  async syncGameSavedataInteractive(
    gameId: string,
    isPreLaunch = false,
  ): Promise<boolean> {
    const game = gamesStore.getById(gameId);
    const title = game?.title ?? gameId;

    this.syncingGameId = gameId;
    if (isPreLaunch) {
      this.syncDialog = {
        gameId,
        title,
        phase: 'syncing',
        isPreLaunch: true,
        conflicts: [],
        errorMessage: null,
      };
    }

    try {
      let result = await runtimeService.syncGameSavedata(gameId, 'defer');
      this.lastSyncByGame = { ...this.lastSyncByGame, [gameId]: result };
      if (result.restored_savedata_config) {
        await gamesStore.refresh();
      }

      if (result.deferred_conflicts.length > 0) {
        const choice = await new Promise<ConflictChoice>((resolve) => {
          this.syncDialog = {
            gameId,
            title,
            phase: 'conflict',
            isPreLaunch,
            conflicts: result.deferred_conflicts,
            errorMessage: null,
            resolveConflict: resolve,
          };
        });

        if (choice === 'cancel') {
          this.syncDialog = null;
          return false;
        }
        if (choice === 'prefer_remote' || choice === 'prefer_local') {
          this.syncDialog = {
            gameId,
            title,
            phase: 'syncing',
            isPreLaunch,
            conflicts: [],
            errorMessage: null,
          };
          result = await runtimeService.syncGameSavedata(gameId, choice);
          this.lastSyncByGame = { ...this.lastSyncByGame, [gameId]: result };
          if (result.restored_savedata_config) {
            await gamesStore.refresh();
          }
        }
      }

      this.syncDialog = null;

      const summaryParts: string[] = [];
      if (result.uploaded.length > 0) {
        summaryParts.push(`${result.uploaded.length} uploaded`);
      }
      if (result.downloaded.length > 0) {
        summaryParts.push(`${result.downloaded.length} downloaded`);
      }
      if (result.deleted_local.length + result.deleted_remote.length > 0) {
        summaryParts.push(
          `${result.deleted_local.length + result.deleted_remote.length} removed`,
        );
      }
      const msg =
        summaryParts.length > 0
          ? `Cloud sync complete for ${title}: ${summaryParts.join(', ')}`
          : `Cloud saves up to date for ${title}`;
      toast.success(msg);

      return true;
    } catch (error) {
      const msg = String(error);
      console.error('Savedata sync failed:', error);

      if (isPreLaunch) {
        const launchAnyway = await new Promise<boolean>((resolve) => {
          this.syncDialog = {
            gameId,
            title,
            phase: 'error',
            isPreLaunch: true,
            conflicts: [],
            errorMessage: msg,
            resolveError: resolve,
          };
        });
        this.syncDialog = null;
        return launchAnyway;
      }

      this.syncDialog = null;
      toast.error(`Cloud sync failed: ${msg}`);
      return false;
    } finally {
      if (this.syncingGameId === gameId) {
        this.syncingGameId = null;
      }
    }
  }
}

export const runtimeStore = new RuntimeStore();
