import type {
  CodecInfo,
  ConfigImportPreview,
  CreatePrefixRequest,
  DetectedRegistryKey,
  EditPrefixRequest,
  EmulatorsSettings,
  EnvPreset,
  ExportFormat,
  ExportSummary,
  GamescopeConfig,
  ImportGameConfigRequest,
  ImportGameConfigResult,
  ImportPrefixConfigRequest,
  InstalledRunner,
  LaunchCommandPreview,
  LaunchLogEntry,
  Pc98BiosStatus,
  PrefixMigrationRequest,
  PrefixMigrationResult,
  PrefixUtility,
  PrefixView,
  ResolvedRuntimePaths,
  RunnerRelease,
  RunnerSource,
  RuntimePaths,
  SystemDependencyStatus,
  TexthookerLaunchResult,
  TexthookerSettings,
  VndbLookupResult,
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

export async function testGameInPrefix(
  gameId: string,
  prefixName: string,
  envOverrides?: Record<string, string>,
  gamescopeOverride?: GamescopeConfig,
): Promise<void> {
  return invoke('test_game_in_prefix', {
    gameId,
    prefixName,
    envOverrides: envOverrides ?? null,
    gamescopeOverride: gamescopeOverride ?? null,
  });
}

export async function previewLaunchCommand(
  gameId: string,
  prefixOverride?: string | null,
  envOverrides?: Record<string, string>,
  gamescopeOverride?: GamescopeConfig,
): Promise<LaunchCommandPreview> {
  return invoke('preview_launch_command', {
    gameId,
    prefixOverride: prefixOverride ?? null,
    envOverrides: envOverrides ?? null,
    gamescopeOverride: gamescopeOverride ?? null,
  });
}

export async function getGameLaunchLogs(
  gameId: string,
): Promise<LaunchLogEntry[]> {
  return invoke('get_game_launch_logs', { gameId });
}

export async function clearGameLaunchLogs(gameId: string): Promise<void> {
  return invoke('clear_game_launch_logs', { gameId });
}

export async function listEnvPresets(): Promise<EnvPreset[]> {
  return invoke('list_env_presets');
}

export async function saveCustomEnvPreset(
  preset: EnvPreset,
): Promise<EnvPreset[]> {
  return invoke('save_custom_env_preset', { preset });
}

export async function deleteCustomEnvPreset(key: string): Promise<EnvPreset[]> {
  return invoke('delete_custom_env_preset', { key });
}

export async function getGamescopeDefaultParams(): Promise<string> {
  return invoke('get_gamescope_default_params');
}

export async function setGamescopeDefaultParams(params: string): Promise<void> {
  return invoke('set_gamescope_default_params', { params });
}

export async function detectGameRegistryKeys(
  gameId: string,
  prefixName?: string | null,
): Promise<DetectedRegistryKey[]> {
  return invoke('detect_game_registry_keys', {
    gameId,
    prefixName: prefixName ?? null,
  });
}

export async function migrateGameBetweenPrefixes(
  request: PrefixMigrationRequest,
): Promise<PrefixMigrationResult> {
  return invoke('migrate_game_between_prefixes', { request });
}

export async function getTexthookerSettings(): Promise<TexthookerSettings> {
  return invoke('get_texthooker_settings');
}

export async function setTexthookerSettings(
  texthooker: TexthookerSettings,
): Promise<void> {
  return invoke('set_texthooker_settings', { texthooker });
}

export async function launchTexthooker(
  gameId: string,
  prefixOverride?: string | null,
): Promise<TexthookerLaunchResult> {
  return invoke('launch_texthooker', {
    gameId,
    prefixOverride: prefixOverride ?? null,
  });
}

export async function getEmulatorsSettings(): Promise<EmulatorsSettings> {
  return invoke('get_emulators_settings');
}

export async function setEmulatorsSettings(
  emulators: EmulatorsSettings,
): Promise<void> {
  return invoke('set_emulators_settings', { emulators });
}

export async function getPc98BiosStatus(): Promise<Pc98BiosStatus> {
  return invoke('get_pc98_bios_status');
}

export async function exportGameConfig(
  gameId: string,
  format: ExportFormat,
  destPath: string,
): Promise<ExportSummary> {
  return invoke('export_game_config', { gameId, format, destPath });
}

export async function exportPrefixConfig(
  prefixName: string,
  destPath: string,
): Promise<ExportSummary> {
  return invoke('export_prefix_config', { prefixName, destPath });
}

export async function inspectConfigFile(
  filePath: string,
): Promise<ConfigImportPreview> {
  return invoke('inspect_config_file', { filePath });
}

export async function importGameConfig(
  request: ImportGameConfigRequest,
  taskId: string,
): Promise<ImportGameConfigResult> {
  return invoke('import_game_config', { request, taskId });
}

export async function importPrefixConfig(
  request: ImportPrefixConfigRequest,
  taskId: string,
): Promise<PrefixView> {
  return invoke('import_prefix_config', { request, taskId });
}

export async function fetchVnById(
  vnId: string,
): Promise<VndbLookupResult | null> {
  return invoke('fetch_vn_by_id', { vnId });
}
