export interface Novel extends Game {
  id: string;
}

type ColorSwatch = {
  color: string;
  index: number;
};

export type Fetchable<T> =
  | { type: 'notFetched' }
  | { type: 'notFound' }
  | { type: 'available'; value: T };

export interface GameDto {
  title: string;
  description: string;
  /** Is a local file path when loading games only, otherwise it's VNDB image URL.*/
  image_url: string;
  exe_file_path: string;
  process_file_path: string;
  is_nsfw: boolean;
  characters: Character[] | null;
  alt_title: string | null;
}

export interface Character {
  id: string;
  en_name: string;
  og_name: string | null;
  image_url: string | null;
}

export interface Game extends GameDto {
  alt_title: Fetchable<string>;
  /** Play time in seconds. */
  playtime: number;
  today_playtime: number;
  last_play_date: string | null;
  last_played: number | null;
  first_played: number | null;
  is_pinned: boolean;
  categories: string[];
  notes: string;
  icon_url: string | null;
  /** Cumulative characters read (from exSTATic) */
  chars_read: number;
  /** Total character count from Jiten API (pre-fetched at startup) */
  jiten_char_count: Fetchable<number>;
  launch_config?: GameLaunchConfig;
  savedata?: GameSavedataConfig;
}

export interface Options {
  include_characters: boolean;
}

export interface CurrentGame {
  id: string;
}

export interface ProcessItem {
  title: string;
  exe_path: string;
  icon: string | null;
}

export interface ThemeSettings {
  /** The theme ID (default, tokyo-night, etc) */
  theme: string;
  /** The custom accent color */
  accentColor: string;
  /** Whether to use custom color */
  useCustomColor: boolean;
}

export interface Theme {
  id: string;
  name: string;
  primary: string;
  accent: string;
  background: string;
}

export interface VndbResult {
  id: string;
  title: string;
  alttitle: string | null;
  image: {
    url: string;
    sexual: number;
  };
  description: string | null;
}

export type SortOrder = 'title' | 'last_played' | 'playtime';

export type DiscordPresenceMode = 'All' | 'None' | 'InGame';

export type PlaytimeMode = 'classic' | 'ex_static';

export type PlaytimeDisplayMode = 'all' | 'filtered';

export type Tab = {
  id: string;
  label: string;
  visible: boolean;
  disabled: boolean;
  loading: boolean;
};

export interface RuntimePaths {
  wine_runners_dir: string;
  proton_runners_dir: string;
  prefixes_dir: string;
  font_folder: string;
}

export interface ResolvedRuntimePaths {
  wine_runners_dir: string;
  proton_runners_dir: string;
  prefixes_dir: string;
  codecs_cache_dir: string;
  dxvk_cache_dir: string;
  font_folder: string;
}

export interface DependencyCheck {
  name: string;
  available: boolean;
  path: string | null;
  required_for: string;
}

export interface SystemDependencyStatus {
  dependencies: DependencyCheck[];
  is_linux: boolean;
  is_hyprland: boolean;
}

export type RunnerSource =
  | 'proton_ge'
  | 'proton_salkim'
  | 'proton_cachyos'
  | 'wine_kron4ek';

export type RunnerKind = 'proton' | 'wine';

export type ArchiveFormat = 'tar_gz' | 'tar_xz';

export interface RunnerAssetVariant {
  id: string;
  label: string;
  asset_name: string;
  download_url: string;
  size_bytes: number;
  format: ArchiveFormat;
  checksum_url: string | null;
  checksum_kind: 'sha512_file' | 'sha256_manifest' | null;
}

export interface RunnerRelease {
  source: RunnerSource;
  kind: RunnerKind;
  tag: string;
  name: string;
  published_at: string;
  prerelease: boolean;
  html_url: string;
  variants: RunnerAssetVariant[];
}

export interface InstalledRunner {
  name: string;
  path: string;
  kind: RunnerKind;
  source_hint: RunnerSource | null;
  is_wow64: boolean;
  used_by_prefixes: string[];
}

export interface RuntimeTaskStarted {
  task_id: string;
  title: string;
  steps: string[];
}

export interface RuntimeTaskProgress {
  task_id: string;
  step_index: number;
  step_label: string;
  percent: number;
  detail: string;
}

export interface RuntimeTaskLog {
  task_id: string;
  level: string;
  line: string;
}

export interface RuntimeTaskFinished {
  task_id: string;
  success: boolean;
  error: string | null;
}

export type EmulatorPlatform =
  | 'psx'
  | 'ps2'
  | 'ps3'
  | 'psp'
  | 'switch'
  | 'pc98';

export type LaunchTarget =
  | { type: 'native' }
  | { type: 'prefix'; value: string }
  | { type: 'emulator'; value: EmulatorPlatform };

export interface GamescopeConfig {
  enabled: boolean;
  parameters: string;
}

export interface Pc98Overrides {
  model: string;
  base_clock: string;
  cpu_multiplier: string;
  ram_size: string;
  sound_board: string;
  gdc: string;
}

export interface GameLaunchConfig {
  target: LaunchTarget;
  env_vars: Record<string, string>;
  dll_overrides: Record<string, string>;
  args: string;
  pre_launch_args: string;
  gamescope: GamescopeConfig;
  umu_gameid: string;
  umu_store: string;
  disable_network: boolean;
  pre_launch_script: string;
  pre_launch_script_wait: boolean;
  exit_script: string;
  registry_key: string;
  pc98: Pc98Overrides;
  texthooker_override: string | null;
}

export type SavedataMode = 'folders' | 'files';

export interface SavedataFolder {
  path: string;
  excluded: string[];
  source_id: string;
}

export interface SavedataFileGroup {
  root: string;
  files: string[];
  source_id: string;
}

export interface GameSavedataConfig {
  version: number;
  mode: SavedataMode;
  folders: SavedataFolder[];
  file_groups: SavedataFileGroup[];
  gdrive_enabled: boolean;
  gdrive_folder_name: string | null;
}

export type PrefixArch = 'win64' | 'win32';

export interface PrefixView {
  name: string;
  path: string;
  runner_path: string;
  runner_type: RunnerKind;
  arch: PrefixArch;
  codecs: string[];
  winetricks: string[];
  fonts_linked: boolean;
  dpi_scaled: boolean;
  wayland_driver: boolean;
  dxvk_installed: boolean;
  updated_at: string;
  exists_on_disk: boolean;
  runner_name: string;
  runner_valid: boolean;
  used_by_games: string[];
}

export interface CodecInfo {
  id: string;
  name: string;
  description: string;
}

export interface WinetrickPreset {
  id: string;
  name: string;
  description: string;
}

export interface CreatePrefixRequest {
  name: string;
  runner_path: string;
  arch: PrefixArch;
  codecs: string[];
  winetricks: string[];
  link_fonts: boolean;
  dpi_scaled: boolean;
  wayland_driver: boolean;
  install_dxvk: boolean;
}

export interface EditPrefixRequest {
  name: string;
  runner_path: string | null;
  add_codecs: string[];
  add_winetricks: string[];
  link_fonts: boolean | null;
  dpi_scaled: boolean | null;
  wayland_driver: boolean | null;
  install_dxvk: boolean | null;
}

export type PrefixUtility =
  | { type: 'winecfg' }
  | { type: 'regedit' }
  | { type: 'taskmgr' }
  | { type: 'custom_exe'; value: string };

export type EnvPresetScope = 'both' | 'wine' | 'proton';

export interface EnvPreset {
  key: string;
  value: string;
  description: string;
  scope: EnvPresetScope;
  builtin: boolean;
}

export interface LaunchLogEntry {
  timestamp: string;
  stream: string;
  line: string;
}

export interface GameLaunchLogEvent extends LaunchLogEntry {
  game_id: string;
}

export interface LaunchCommandPreview {
  command_line: string;
  argv: string[];
  working_dir: string;
  effective_env: [string, string][];
  warnings: string[];
}

export interface DetectedRegistryKey {
  key_path: string;
  hive: string;
  score: number;
  reason: string;
}

export interface PrefixMigrationRequest {
  game_id: string;
  source_prefix: string;
  target_prefix: string;
  copy_registry: boolean;
  registry_key: string | null;
  copy_savedata: boolean;
  extra_savedata_paths: string[];
  update_game_target: boolean;
}

export interface PrefixMigrationResult {
  registry_copied: boolean;
  registry_key_used: string | null;
  files_copied: number;
  dirs_mapped: string[];
  warnings: string[];
}

export interface TexthookerSettings {
  enabled: boolean;
  path: string;
  auto_launch: boolean;
  auto_launch_delay_secs: number;
  auto_attach_textractor: boolean;
}

export interface TexthookerLaunchResult {
  pid: number;
  prefix_name: string;
  command_line: string;
  attached_target: string | null;
}

export interface EmulatorConfigEntry {
  path: string;
  args: string;
}

export interface Pc98EmulatorConfig {
  retroarch_path: string;
  core_path: string;
  system_path: string;
  args: string;
}

export interface EmulatorsSettings {
  psx: EmulatorConfigEntry;
  ps2: EmulatorConfigEntry;
  ps3: EmulatorConfigEntry;
  psp: EmulatorConfigEntry;
  switch: EmulatorConfigEntry;
  pc98: Pc98EmulatorConfig;
}

export interface Pc98BiosStatus {
  resolved_system_dir: string;
  np2kai_dir: string;
  found_files: string[];
  missing_files: string[];
}

export type ExportFormat = 'tadoku_hypr' | 'lvnm';

export interface ExportSummary {
  path: string;
  format: ExportFormat;
  included_prefix: boolean;
}

export interface ExportedPrefixConfig {
  name: string;
  runner: string;
  runner_source: RunnerSource | null;
  runner_type: RunnerKind;
  arch: PrefixArch;
  codecs: string[];
  winetricks: string[];
  fonts_linked: boolean;
  dpi_scaled: boolean;
  wayland_driver: boolean;
  dxvk_installed: boolean;
}

export interface ExportedGameLaunchConfig {
  target: LaunchTarget;
  env_vars: Record<string, string>;
  dll_overrides: Record<string, string>;
  args: string;
  pre_launch_args: string;
  gamescope: GamescopeConfig;
  umu_gameid: string;
  umu_store: string;
  disable_network: boolean;
  registry_key: string;
  pc98: Pc98Overrides;
}

export interface ExportedGameMetadata {
  id: string | null;
  title: string;
  alt_title: string | null;
  description: string;
  is_nsfw: boolean;
  cover_source_url: string | null;
  launch_config: ExportedGameLaunchConfig;
}

export type ParsedConfigSource =
  | 'tadoku_v1_game'
  | 'tadoku_v1_prefix'
  | 'lvnm_game'
  | 'lvnm_prefix';

export type RunnerResolutionStatus =
  | {
      status: 'installed';
      runner_path: string;
      runner_name: string;
    }
  | {
      status: 'downloadable';
      source: RunnerSource;
      tag: string;
      variant_id: string;
      runner_name: string;
    }
  | {
      status: 'unresolvable';
      runner_name: string;
      reason: string;
    };

export type PrefixProvisionStatus =
  | { status: 'not_needed' }
  | { status: 'exists_locally'; prefix_name: string }
  | {
      status: 'will_create';
      prefix_name: string;
      runner_status: RunnerResolutionStatus;
      fonts_warning: string | null;
    };

export interface ConfigImportPreview {
  source_format: ParsedConfigSource;
  has_game: boolean;
  has_prefix: boolean;
  exported_at: string | null;
  game: ExportedGameMetadata | null;
  prefix: ExportedPrefixConfig | null;
  prefix_status: PrefixProvisionStatus;
  existing_game_id: string | null;
  warnings: string[];
}

export interface ImportGameConfigRequest {
  file_path: string;
  title: string;
  alt_title: string | null;
  description: string | null;
  vndb_id: string | null;
  is_nsfw: boolean;
  exe_file_path: string;
  process_file_path: string | null;
  cover_image_url_or_path: string | null;
  include_characters: boolean;
  existing_game_id: string | null;
  target_prefix_name: string | null;
  runner_path_override: string | null;
  reuse_existing_prefix: boolean;
  skip_prefix_provisioning: boolean;
  register_env_presets: boolean;
}

export interface ImportGameConfigResult {
  game_id: string;
  title: string;
  prefix_name: string | null;
  created_prefix: boolean;
  installed_runner: string | null;
  warnings: string[];
}

export interface ImportPrefixConfigRequest {
  file_path: string;
  prefix_name_override: string | null;
  runner_path_override: string | null;
}

export interface VndbLookupImage {
  url: string;
  sexual: number;
}

export interface VndbLookupResult {
  id: string;
  title: string;
  alttitle: string | null;
  image: VndbLookupImage | null;
  description: string | null;
}

export interface SavedataSettings {
  enabled: boolean;
  auto_detect: boolean;
  sync_all_by_default: boolean;
  gdrive_root_folder: string;
  gdrive_client_id: string;
}

export interface GdriveAuthStatus {
  connected: boolean;
  has_client_id: boolean;
  has_client_secret: boolean;
  account_email: string | null;
  account_name: string | null;
  root_folder: string;
}

export interface DeviceCodeInfo {
  device_code: string;
  user_code: string;
  verification_url: string;
  expires_in: number;
  interval: number;
}

export type ConflictResolution = 'defer' | 'prefer_local' | 'prefer_remote';

export interface SyncConflict {
  rel_path: string;
  local_mtime: number;
  remote_mtime: number;
}

export interface SavedataSyncResult {
  game_id: string;
  uploaded: string[];
  downloaded: string[];
  deleted_local: string[];
  deleted_remote: string[];
  skipped: string[];
  deferred_conflicts: SyncConflict[];
  restored_savedata_config: GameSavedataConfig | null;
  synced_at: string;
}

export interface DetectedSavedataCandidate {
  path: string;
  reason: string;
  score: number;
}

export interface SavedataSyncFinishedEvent {
  game_id: string;
  title: string;
  result: SavedataSyncResult | null;
  error: string | null;
}
