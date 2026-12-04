import type {
  InstalledRunner,
  ResolvedRuntimePaths,
  RunnerRelease,
  RunnerSource,
  RuntimePaths,
  SystemDependencyStatus,
} from '$lib/types';
import { invoke } from '@tauri-apps/api/core';

export async function getSystemDependencies(): Promise<SystemDependencyStatus> {
  return invoke('get_system_dependencies');
}

export async function getRuntimePaths(): Promise<RuntimePaths> {
  return invoke('get_runtime_paths');
}

export async function getResolvedRuntimePaths(): Promise<ResolvedRuntimePaths> {
  return invoke('get_resolved_runtime_paths');
}

export async function setRuntimePaths(
  paths: RuntimePaths,
): Promise<ResolvedRuntimePaths> {
  return invoke('set_runtime_paths', { paths });
}

export async function listInstalledRunners(): Promise<InstalledRunner[]> {
  return invoke('list_installed_runners');
}

export async function fetchRunnerReleases(
  source: RunnerSource,
  page = 1,
  includePrereleases = false,
): Promise<RunnerRelease[]> {
  return invoke('fetch_runner_releases', {
    source,
    page,
    includePrereleases,
  });
}

export async function downloadRunner(
  source: RunnerSource,
  tag: string,
  variantId: string,
  taskId: string,
): Promise<InstalledRunner> {
  return invoke('download_runner', {
    source,
    tag,
    variantId,
    taskId,
  });
}

export async function deleteRunner(runnerPath: string): Promise<void> {
  return invoke('delete_runner', { runnerPath });
}

export async function cancelRuntimeTask(taskId: string): Promise<boolean> {
  return invoke('cancel_runtime_task', { taskId });
}
