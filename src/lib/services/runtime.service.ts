import type {
  CodecInfo,
  CreatePrefixRequest,
  EditPrefixRequest,
  InstalledRunner,
  PrefixUtility,
  PrefixView,
  ResolvedRuntimePaths,
  RunnerRelease,
  RunnerSource,
  RuntimePaths,
  SystemDependencyStatus,
  WinetrickPreset,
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

export async function getCodecCatalog(): Promise<CodecInfo[]> {
  return invoke('get_codec_catalog');
}

export async function getWinetrickPresets(): Promise<WinetrickPreset[]> {
  return invoke('get_winetrick_presets');
}

export async function listPrefixes(): Promise<PrefixView[]> {
  return invoke('list_prefixes');
}

export async function createPrefix(
  request: CreatePrefixRequest,
  taskId: string,
): Promise<PrefixView> {
  return invoke('create_prefix', { request, taskId });
}

export async function editPrefix(
  request: EditPrefixRequest,
  taskId: string,
): Promise<PrefixView> {
  return invoke('edit_prefix', { request, taskId });
}

export async function renamePrefix(
  oldName: string,
  newName: string,
): Promise<PrefixView> {
  return invoke('rename_prefix', { oldName, newName });
}

export async function deletePrefix(name: string): Promise<void> {
  return invoke('delete_prefix', { name });
}

export async function runPrefixUtility(
  prefixName: string,
  utility: PrefixUtility,
): Promise<void> {
  return invoke('run_prefix_utility', { prefixName, utility });
}

export async function openPrefixTerminal(prefixName: string): Promise<void> {
  return invoke('open_prefix_terminal', { prefixName });
}
