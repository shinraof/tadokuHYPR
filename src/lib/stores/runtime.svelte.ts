import * as runtimeService from '$lib/services/runtime.service';
import type {
  InstalledRunner,
  ResolvedRuntimePaths,
  RunnerRelease,
  RunnerSource,
  RuntimePaths,
  RuntimeTaskFinished,
  RuntimeTaskLog,
  RuntimeTaskProgress,
  RuntimeTaskStarted,
  SystemDependencyStatus,
} from '$lib/types';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { platform } from '@tauri-apps/plugin-os';
import { toast } from 'svelte-sonner';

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

  #unlisteners: UnlistenFn[] = [];
  #initialized = false;

  async init(): Promise<void> {
    if (this.#initialized || platform() !== 'linux') {
      return;
    }
    this.#initialized = true;

    this.#unlisteners = await Promise.all([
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
        if (p.success) {
          void this.refreshInstalled();
        }
      }),
    ]);

    await Promise.all([
      this.refreshPaths(),
      this.refreshDependencies(),
      this.refreshInstalled(),
    ]);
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
}

export const runtimeStore = new RuntimeStore();
