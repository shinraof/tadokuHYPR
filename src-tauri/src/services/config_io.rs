use crate::prelude::{Fetchable, Result};
use crate::services::game_saver::{GameSaver, Options as GameSaveOptions};
use crate::services::runtime::prefixes::{self, CreatePrefixRequest, PrefixView};
use crate::services::runtime::runners::{
    self, RunnerDownloadSpec, RunnerKind, RunnerSource,
};
use crate::services::runtime::tasks::TaskEmitter;
use crate::services::runtime::{self, codecs, winetricks, ResolvedRuntimePaths};
use crate::services::state::ManagedState;
use crate::services::stores::env_presets::{EnvPreset, EnvPresetScope, EnvPresetsStore};
use crate::services::stores::games::{
    EmulatorPlatform, Game, GameLaunchConfig, GamesStore, GamescopeConfig, LaunchTarget,
    Pc98Overrides,
};
use crate::services::stores::prefixes::{
    now_timestamp, validate_prefix_name, PrefixArch, PrefixRecord, PrefixesStore,
};
use anyhow::{anyhow, Context};
use log::warn;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

pub const TADOKU_CONFIG_SCHEMA: &str = "tadoku-hypr/v1";

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    TadokuHypr,
    Lvnm,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ExportSummary {
    pub path: String,
    pub format: ExportFormat,
    pub included_prefix: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct ExportedPrefixConfig {
    pub name: String,
    pub runner: String,
    pub runner_source: Option<RunnerSource>,
    pub runner_type: RunnerKind,
    pub arch: PrefixArch,
    pub codecs: Vec<String>,
    pub winetricks: Vec<String>,
    pub fonts_linked: bool,
    pub dpi_scaled: bool,
    pub wayland_driver: bool,
    pub dxvk_installed: bool,
}

impl Default for RunnerKind {
    fn default() -> Self {
        Self::Wine
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct ExportedGameLaunchConfig {
    pub target: LaunchTarget,
    pub env_vars: HashMap<String, String>,
    pub dll_overrides: HashMap<String, String>,
    pub args: String,
    pub pre_launch_args: String,
    pub gamescope: GamescopeConfig,
    pub umu_gameid: String,
    pub umu_store: String,
    pub disable_network: bool,
    pub registry_key: String,
    pub pc98: Pc98Overrides,
}

impl Default for ExportedGameLaunchConfig {
    fn default() -> Self {
        Self {
            target: LaunchTarget::default(),
            env_vars: HashMap::new(),
            dll_overrides: HashMap::new(),
            args: String::new(),
            pre_launch_args: String::new(),
            gamescope: GamescopeConfig::default(),
            umu_gameid: String::from("umu-default"),
            umu_store: String::from("none"),
            disable_network: false,
            registry_key: String::new(),
            pc98: Pc98Overrides::default(),
        }
    }
}

impl From<&GameLaunchConfig> for ExportedGameLaunchConfig {
    fn from(cfg: &GameLaunchConfig) -> Self {
        let mut gamescope = cfg.gamescope.clone();
        if !gamescope.enabled {
            gamescope.parameters.clear();
        }
        Self {
            target: cfg.target.clone(),
            env_vars: cfg.env_vars.clone(),
            dll_overrides: cfg.dll_overrides.clone(),
            args: cfg.args.clone(),
            pre_launch_args: cfg.pre_launch_args.clone(),
            gamescope,
            umu_gameid: cfg.umu_gameid.clone(),
            umu_store: cfg.umu_store.clone(),
            disable_network: cfg.disable_network,
            registry_key: cfg.registry_key.clone(),
            pc98: cfg.pc98.clone(),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct ExportedGameMetadata {
    pub id: Option<String>,
    pub title: String,
    pub alt_title: Option<String>,
    pub description: String,
    pub is_nsfw: bool,
    pub cover_source_url: Option<String>,
    pub launch_config: ExportedGameLaunchConfig,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TadokuGameExportFile {
    pub schema: String,
    pub kind: String,
    pub exported_at: String,
    pub game: ExportedGameMetadata,
    pub prefix: Option<ExportedPrefixConfig>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TadokuPrefixExportFile {
    pub schema: String,
    pub kind: String,
    pub exported_at: String,
    pub prefix: ExportedPrefixConfig,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ParsedConfigSource {
    TadokuV1Game,
    TadokuV1Prefix,
    LvnmGame,
    LvnmPrefix,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RunnerResolutionStatus {
    Installed {
        runner_path: String,
        runner_name: String,
    },
    Downloadable {
        source: RunnerSource,
        tag: String,
        variant_id: String,
        runner_name: String,
    },
    Unresolvable {
        runner_name: String,
        reason: String,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PrefixProvisionStatus {
    NotNeeded,
    ExistsLocally {
        prefix_name: String,
    },
    WillCreate {
        prefix_name: String,
        runner_status: RunnerResolutionStatus,
        fonts_warning: Option<String>,
    },
}

#[derive(Serialize, Debug, Clone)]
pub struct ConfigImportPreview {
    pub source_format: ParsedConfigSource,
    pub has_game: bool,
    pub has_prefix: bool,
    pub exported_at: Option<String>,
    pub game: Option<ExportedGameMetadata>,
    pub prefix: Option<ExportedPrefixConfig>,
    pub prefix_status: PrefixProvisionStatus,
    pub existing_game_id: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ImportGameConfigRequest {
    pub file_path: String,
    pub title: String,
    pub alt_title: Option<String>,
    pub description: Option<String>,
    pub vndb_id: Option<String>,
    pub is_nsfw: bool,
    pub exe_file_path: String,
    pub process_file_path: Option<String>,
    pub cover_image_url_or_path: Option<String>,
    pub include_characters: bool,
    pub existing_game_id: Option<String>,
    pub target_prefix_name: Option<String>,
    pub runner_path_override: Option<String>,
    pub reuse_existing_prefix: bool,
    pub skip_prefix_provisioning: bool,
    pub register_env_presets: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct ImportGameConfigResult {
    pub game_id: String,
    pub title: String,
    pub prefix_name: Option<String>,
    pub created_prefix: bool,
    pub installed_runner: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ImportPrefixConfigRequest {
    pub file_path: String,
    pub prefix_name_override: Option<String>,
    pub runner_path_override: Option<String>,
}

pub fn normalize_vndb_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let stripped = trimmed
        .strip_prefix("https://vndb.org/")
        .or_else(|| trimmed.strip_prefix("http://vndb.org/"))
        .or_else(|| trimmed.strip_prefix("vndb.org/"))
        .unwrap_or(trimmed);

    let segment = stripped.split(['/', '?', '#']).next()?.trim();
    let lower = segment.to_ascii_lowercase();
    let digits = lower.strip_prefix('v')?;
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }

    Some(lower)
}

fn exported_prefix_from_record(record: &PrefixRecord) -> ExportedPrefixConfig {
    let runner = Path::new(&record.runner_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&record.runner_path)
        .to_string();

    let runner_source = runners::detect_source_hint(&runner, record.runner_type);

    ExportedPrefixConfig {
        name: record.name.clone(),
        runner,
        runner_source,
        runner_type: record.runner_type,
        arch: record.arch,
        codecs: record.codecs.clone(),
        winetricks: record.winetricks.clone(),
        fonts_linked: record.fonts_linked,
        dpi_scaled: record.dpi_scaled,
        wayland_driver: record.wayland_driver,
        dxvk_installed: record.dxvk_installed,
    }
}

fn remote_cover_url(raw_image_url: &str) -> Option<String> {
    let trimmed = raw_image_url.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn format_lvnm_target_prefix(target: &LaunchTarget) -> String {
    match target {
        LaunchTarget::Native => String::from("Native"),
        LaunchTarget::Prefix(name) => name.clone(),
        LaunchTarget::Emulator(platform) => match platform {
            EmulatorPlatform::Psx => String::from("PSX"),
            EmulatorPlatform::Ps2 => String::from("PS2"),
            EmulatorPlatform::Ps3 => String::from("PS3"),
            EmulatorPlatform::Psp => String::from("PSP"),
            EmulatorPlatform::Switch => String::from("Switch"),
            EmulatorPlatform::Pc98 => String::from("PC-98"),
        },
    }
}

pub fn build_tadoku_game_export(
    game_id: &str,
    game: &Game,
    prefix: Option<&PrefixRecord>,
) -> TadokuGameExportFile {
    let alt_title = match &game.alt_title {
        Fetchable::Available(val) if !val.trim().is_empty() => Some(val.clone()),
        _ => None,
    };

    TadokuGameExportFile {
        schema: TADOKU_CONFIG_SCHEMA.to_string(),
        kind: String::from("game"),
        exported_at: now_timestamp(),
        game: ExportedGameMetadata {
            id: normalize_vndb_id(game_id),
            title: game.title.clone(),
            alt_title,
            description: game.description.clone(),
            is_nsfw: game.is_nsfw,
            cover_source_url: remote_cover_url(&game.image_url),
            launch_config: ExportedGameLaunchConfig::from(&game.launch_config),
        },
        prefix: prefix.map(exported_prefix_from_record),
    }
}

pub fn build_lvnm_game_export(
    game_id: &str,
    game: &Game,
    prefix: Option<&PrefixRecord>,
) -> Value {
    let ogtitle = match &game.alt_title {
        Fetchable::Available(val) => val.clone(),
        _ => String::new(),
    };

    let vndb = normalize_vndb_id(game_id).unwrap_or_default();
    let gs_enabled = game.launch_config.gamescope.enabled;
    let gs_params = if gs_enabled {
        game.launch_config.gamescope.parameters.clone()
    } else {
        String::new()
    };

    let now = now_timestamp();
    let game_obj = json!({
        "name": game.title,
        "path": "",
        "prefix": format_lvnm_target_prefix(&game.launch_config.target),
        "vndb": vndb,
        "cover_path": "",
        "cover_source_url": remote_cover_url(&game.image_url).unwrap_or_default(),
        "layout_path": "",
        "last_played": "",
        "ogtitle": ogtitle,
        "envvar": game.launch_config.env_vars,
        "dlloverride": game.launch_config.dll_overrides,
        "gamescope": {
            "enabled": if gs_enabled { "true" } else { "false" },
            "parameters": gs_params,
        },
        "pre_launch_args": game.launch_config.pre_launch_args,
        "pre_launch_script": "",
        "pre_launch_script_wait": false,
        "exit_script": "",
        "arguments": game.launch_config.args,
        "umu-gameid": game.launch_config.umu_gameid,
        "umu-store": game.launch_config.umu_store,
        "disable_network": game.launch_config.disable_network,
        "registry_key": game.launch_config.registry_key,
        "update_date": now,
        "label": "",
    });

    let prefix_obj = if let Some(rec) = prefix {
        let ep = exported_prefix_from_record(rec);
        json!({
            "name": ep.name,
            "path": "",
            "runner": ep.runner,
            "type": match ep.runner_type {
                RunnerKind::Proton => "proton",
                RunnerKind::Wine => "wine",
            },
            "codecs": ep.codecs.join(" "),
            "winetricks": ep.winetricks.join(" "),
            "fonts": ep.fonts_linked,
            "dpi": ep.dpi_scaled,
            "wayland": ep.wayland_driver,
            "threetwop": ep.arch == PrefixArch::Win32,
            "dxvk": ep.dxvk_installed,
            "update_date": rec.updated_at,
        })
    } else {
        json!({})
    };

    json!({
        "game": game_obj,
        "prefix": prefix_obj,
    })
}

fn write_json_file<T: Serialize>(dest_path: &str, value: &T) -> Result<()> {
    let path = Path::new(dest_path);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).with_context(|| {
                format!("Failed to create export directory '{}'", parent.display())
            })?;
        }
    }
    let json_text =
        serde_json::to_string_pretty(value).context("Failed to serialize config JSON")?;
    fs::write(path, json_text)
        .with_context(|| format!("Failed to write export file '{}'", path.display()))?;
    Ok(())
}

pub fn export_game_config(
    app_handle: &AppHandle,
    game_id: &str,
    format: ExportFormat,
    dest_path: &str,
) -> Result<ExportSummary> {
    let games_store = GamesStore::new(app_handle)?;
    let game = games_store
        .get(game_id)
        .ok_or_else(|| anyhow!("Game '{}' not found.", game_id))?;

    let prefix_record = if let LaunchTarget::Prefix(ref prefix_name) = game.launch_config.target {
        PrefixesStore::new(app_handle)?.get(prefix_name)?
    } else {
        None
    };

    match format {
        ExportFormat::TadokuHypr => {
            let payload = build_tadoku_game_export(game_id, &game, prefix_record.as_ref());
            write_json_file(dest_path, &payload)?;
        }
        ExportFormat::Lvnm => {
            let payload = build_lvnm_game_export(game_id, &game, prefix_record.as_ref());
            write_json_file(dest_path, &payload)?;
        }
    }

    Ok(ExportSummary {
        path: dest_path.to_string(),
        format,
        included_prefix: prefix_record.is_some(),
    })
}

pub fn export_prefix_config(
    app_handle: &AppHandle,
    prefix_name: &str,
    dest_path: &str,
) -> Result<ExportSummary> {
    let record = PrefixesStore::new(app_handle)?
        .get(prefix_name)?
        .ok_or_else(|| anyhow!("Prefix '{}' not found.", prefix_name))?;

    let payload = TadokuPrefixExportFile {
        schema: TADOKU_CONFIG_SCHEMA.to_string(),
        kind: String::from("prefix"),
        exported_at: now_timestamp(),
        prefix: exported_prefix_from_record(&record),
    };

    write_json_file(dest_path, &payload)?;

    Ok(ExportSummary {
        path: dest_path.to_string(),
        format: ExportFormat::TadokuHypr,
        included_prefix: true,
    })
}

fn deserialize_bool_or_string<'de, D>(deserializer: D) -> std::result::Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    match val {
        Value::Bool(b) => Ok(b),
        Value::Number(n) => Ok(n.as_i64().unwrap_or(0) != 0),
        Value::String(s) => {
            let lower = s.trim().to_ascii_lowercase();
            Ok(matches!(lower.as_str(), "true" | "1" | "yes" | "on"))
        }
        Value::Null => Ok(false),
        other => Err(serde::de::Error::custom(format!(
            "Expected bool or bool string, found {}",
            other
        ))),
    }
}

fn deserialize_opt_bool_or_string<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<bool>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    match val {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(b)),
        Some(Value::Number(n)) => Ok(Some(n.as_i64().unwrap_or(0) != 0)),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                let lower = trimmed.to_ascii_lowercase();
                Ok(Some(matches!(lower.as_str(), "true" | "1" | "yes" | "on")))
            }
        }
        Some(other) => Err(serde::de::Error::custom(format!(
            "Expected optional bool or string, found {}",
            other
        ))),
    }
}

fn deserialize_string_or_vec<'de, D>(
    deserializer: D,
) -> std::result::Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    match val {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(s)) => Ok(s
            .split(|c: char| c.is_whitespace() || c == ',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(ToString::to_string)
            .collect()),
        Some(Value::Array(arr)) => Ok(arr
            .into_iter()
            .filter_map(|item| item.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect()),
        Some(other) => Err(serde::de::Error::custom(format!(
            "Expected string or array of strings, found {}",
            other
        ))),
    }
}

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
struct RawLvnmGamescope {
    #[serde(deserialize_with = "deserialize_bool_or_string")]
    enabled: bool,
    parameters: String,
}

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
struct RawLvnmGame {
    name: String,
    path: String,
    prefix: String,
    vndb: String,
    cover_source_url: String,
    cover_path: String,
    coverpath: String,
    layout_path: String,
    ogtitle: String,
    description: String,
    envvar: HashMap<String, String>,
    dlloverride: HashMap<String, String>,
    gamescope: RawLvnmGamescope,
    pre_launch_args: String,
    pre_launch_script: String,
    exit_script: String,
    arguments: String,
    args: String,
    #[serde(rename = "umu-gameid", alias = "umu_gameid")]
    umu_gameid: String,
    #[serde(rename = "umu-store", alias = "umu_store")]
    umu_store: String,
    #[serde(deserialize_with = "deserialize_bool_or_string")]
    disable_network: bool,
    registry_key: String,
    update_date: String,
    savedata_path: String,
}

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
struct RawLvnmPrefix {
    name: String,
    path: String,
    runner: String,
    #[serde(rename = "type")]
    runner_type: String,
    #[serde(deserialize_with = "deserialize_string_or_vec")]
    codecs: Vec<String>,
    #[serde(deserialize_with = "deserialize_string_or_vec")]
    winetricks: Vec<String>,
    #[serde(deserialize_with = "deserialize_bool_or_string")]
    fonts: bool,
    #[serde(deserialize_with = "deserialize_bool_or_string")]
    fonts_linked: bool,
    #[serde(deserialize_with = "deserialize_bool_or_string")]
    dpi: bool,
    #[serde(deserialize_with = "deserialize_bool_or_string")]
    dpi_scaled: bool,
    #[serde(deserialize_with = "deserialize_bool_or_string")]
    wayland: bool,
    #[serde(deserialize_with = "deserialize_bool_or_string")]
    wayland_driver: bool,
    #[serde(deserialize_with = "deserialize_bool_or_string")]
    threetwop: bool,
    arch: String,
    #[serde(deserialize_with = "deserialize_opt_bool_or_string")]
    dxvk: Option<bool>,
    #[serde(deserialize_with = "deserialize_opt_bool_or_string")]
    dxvk_installed: Option<bool>,
    update_date: String,
}

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
struct RawLvnmExportFile {
    game: Option<RawLvnmGame>,
    prefix: Option<RawLvnmPrefix>,
}

fn parse_lvnm_target(raw_prefix_field: &str, prefix_obj: Option<&ExportedPrefixConfig>) -> LaunchTarget {
    let trimmed = raw_prefix_field.trim();
    if trimmed.is_empty() {
        if let Some(p) = prefix_obj {
            if !p.name.trim().is_empty() {
                return LaunchTarget::Prefix(p.name.trim().to_string());
            }
        }
        return LaunchTarget::Native;
    }

    match trimmed.to_ascii_lowercase().as_str() {
        "native" | "windows" => LaunchTarget::Native,
        "psx" => LaunchTarget::Emulator(EmulatorPlatform::Psx),
        "ps2" => LaunchTarget::Emulator(EmulatorPlatform::Ps2),
        "ps3" => LaunchTarget::Emulator(EmulatorPlatform::Ps3),
        "psp" => LaunchTarget::Emulator(EmulatorPlatform::Psp),
        "switch" => LaunchTarget::Emulator(EmulatorPlatform::Switch),
        "pc-98" | "pc98" => LaunchTarget::Emulator(EmulatorPlatform::Pc98),
        _ => LaunchTarget::Prefix(trimmed.to_string()),
    }
}

fn sanitize_and_normalize_codecs(
    raw_codecs: &[String],
    warnings: &mut Vec<String>,
) -> Vec<String> {
    let known_ids: HashSet<String> = codecs::codec_catalog()
        .into_iter()
        .map(|c| c.id.to_ascii_lowercase())
        .collect();

    let mut valid = Vec::new();
    for raw in raw_codecs {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.is_empty() {
            continue;
        }
        if known_ids.contains(&lower) {
            valid.push(lower);
        } else {
            warnings.push(format!(
                "Ignored unknown video codec '{}' in imported config.",
                raw
            ));
        }
    }

    codecs::normalize_codec_verbs(&valid).unwrap_or(valid)
}

fn convert_lvnm_prefix(raw: RawLvnmPrefix, warnings: &mut Vec<String>) -> Option<ExportedPrefixConfig> {
    let name = raw.name.trim().to_string();
    let runner_raw = raw.runner.trim().to_string();
    if name.is_empty() && runner_raw.is_empty() {
        return None;
    }

    let runner = Path::new(&runner_raw)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&runner_raw)
        .trim()
        .to_string();

    let type_lower = raw.runner_type.trim().to_ascii_lowercase();
    let runner_type = if type_lower == "proton" {
        RunnerKind::Proton
    } else if type_lower == "wine" {
        RunnerKind::Wine
    } else if runner.to_ascii_lowercase().contains("proton") {
        RunnerKind::Proton
    } else {
        RunnerKind::Wine
    };

    let arch = if runner_type == RunnerKind::Proton {
        PrefixArch::Win64
    } else if raw.threetwop || raw.arch.trim().eq_ignore_ascii_case("win32") {
        PrefixArch::Win32
    } else {
        PrefixArch::Win64
    };

    let codecs = sanitize_and_normalize_codecs(&raw.codecs, warnings);
    let mut trick_tokens = Vec::new();
    for t in &raw.winetricks {
        if let Ok(parsed) = winetricks::parse_winetrick_verbs(&[t.clone()]) {
            trick_tokens.extend(parsed);
        }
    }
    trick_tokens.sort();
    trick_tokens.dedup();

    // LVNM auto-installs DXVK on all 64-bit Wine prefixes when dxvk flag is omitted.
    let dxvk_installed = raw
        .dxvk
        .or(raw.dxvk_installed)
        .unwrap_or(runner_type == RunnerKind::Wine && arch == PrefixArch::Win64);

    let runner_source = runners::detect_source_hint(&runner, runner_type);

    Some(ExportedPrefixConfig {
        name,
        runner,
        runner_source,
        runner_type,
        arch,
        codecs,
        winetricks: trick_tokens,
        fonts_linked: raw.fonts || raw.fonts_linked,
        dpi_scaled: raw.dpi || raw.dpi_scaled,
        wayland_driver: raw.wayland || raw.wayland_driver,
        dxvk_installed,
    })
}

pub fn parse_config_json(
    raw_json: &str,
) -> Result<(
    ParsedConfigSource,
    Option<String>,
    Option<ExportedGameMetadata>,
    Option<ExportedPrefixConfig>,
    Vec<String>,
)> {
    let value: Value =
        serde_json::from_str(raw_json).context("Invalid JSON in config file")?;
    let obj = value
        .as_object()
        .ok_or_else(|| anyhow!("Config JSON root must be a JSON object"))?;

    let mut warnings = Vec::new();

    if let Some(schema) = obj.get("schema").and_then(|v| v.as_str()) {
        if schema == TADOKU_CONFIG_SCHEMA {
            let kind = obj
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("game");
            if kind == "game" {
                let mut parsed: TadokuGameExportFile = serde_json::from_value(value.clone())
                    .context("Failed to parse TadokuHYPR v1 game config")?;
                parsed.game.id = parsed
                    .game
                    .id
                    .as_deref()
                    .and_then(normalize_vndb_id);
                if let Some(ref mut prefix) = parsed.prefix {
                    prefix.codecs = sanitize_and_normalize_codecs(&prefix.codecs, &mut warnings);
                    if prefix.runner_source.is_none() {
                        prefix.runner_source =
                            runners::detect_source_hint(&prefix.runner, prefix.runner_type);
                    }
                }
                return Ok((
                    ParsedConfigSource::TadokuV1Game,
                    Some(parsed.exported_at),
                    Some(parsed.game),
                    parsed.prefix,
                    warnings,
                ));
            } else if kind == "prefix" {
                let mut parsed: TadokuPrefixExportFile = serde_json::from_value(value.clone())
                    .context("Failed to parse TadokuHYPR v1 prefix config")?;
                parsed.prefix.codecs =
                    sanitize_and_normalize_codecs(&parsed.prefix.codecs, &mut warnings);
                if parsed.prefix.runner_source.is_none() {
                    parsed.prefix.runner_source = runners::detect_source_hint(
                        &parsed.prefix.runner,
                        parsed.prefix.runner_type,
                    );
                }
                return Ok((
                    ParsedConfigSource::TadokuV1Prefix,
                    Some(parsed.exported_at),
                    None,
                    Some(parsed.prefix),
                    warnings,
                ));
            } else {
                anyhow::bail!("Unsupported TadokuHYPR config kind '{}'", kind);
            }
        }
    }

    if obj.contains_key("game") {
        let parsed: RawLvnmExportFile = serde_json::from_value(value.clone())
            .context("Failed to parse LVNM game config JSON")?;
        let raw_game = parsed
            .game
            .ok_or_else(|| anyhow!("Missing 'game' object in config JSON"))?;

        if !raw_game.pre_launch_script.trim().is_empty()
            || !raw_game.exit_script.trim().is_empty()
        {
            warnings.push(String::from(
                "Ignored pre_launch_script / exit_script fields from config for security.",
            ));
        }
        if !raw_game.path.trim().is_empty() {
            warnings.push(String::from(
                "Ignored local 'path' from imported config; select your local executable.",
            ));
        }

        let prefix = parsed
            .prefix
            .and_then(|p| convert_lvnm_prefix(p, &mut warnings));
        let target = parse_lvnm_target(&raw_game.prefix, prefix.as_ref());

        let args = if !raw_game.arguments.trim().is_empty() {
            raw_game.arguments.clone()
        } else {
            raw_game.args.clone()
        };

        let cover_source_url = remote_cover_url(&raw_game.cover_source_url)
            .or_else(|| remote_cover_url(&raw_game.cover_path))
            .or_else(|| remote_cover_url(&raw_game.coverpath));

        let exported_at = if !raw_game.update_date.trim().is_empty() {
            Some(raw_game.update_date.trim().to_string())
        } else {
            prefix
                .as_ref()
                .and_then(|_| None)
        };

        let meta = ExportedGameMetadata {
            id: normalize_vndb_id(&raw_game.vndb),
            title: raw_game.name.trim().to_string(),
            alt_title: (!raw_game.ogtitle.trim().is_empty())
                .then(|| raw_game.ogtitle.trim().to_string()),
            description: raw_game.description.trim().to_string(),
            is_nsfw: false,
            cover_source_url,
            launch_config: ExportedGameLaunchConfig {
                target,
                env_vars: raw_game.envvar,
                dll_overrides: raw_game.dlloverride,
                args,
                pre_launch_args: raw_game.pre_launch_args,
                gamescope: GamescopeConfig {
                    enabled: raw_game.gamescope.enabled,
                    parameters: raw_game.gamescope.parameters,
                },
                umu_gameid: if raw_game.umu_gameid.trim().is_empty() {
                    String::from("umu-default")
                } else {
                    raw_game.umu_gameid.trim().to_string()
                },
                umu_store: if raw_game.umu_store.trim().is_empty() {
                    String::from("none")
                } else {
                    raw_game.umu_store.trim().to_string()
                },
                disable_network: raw_game.disable_network,
                registry_key: raw_game.registry_key,
                pc98: Pc98Overrides::default(),
            },
        };

        return Ok((
            ParsedConfigSource::LvnmGame,
            exported_at,
            Some(meta),
            prefix,
            warnings,
        ));
    }

    if obj.contains_key("runner") && obj.contains_key("type") && obj.contains_key("name") {
        let raw_prefix: RawLvnmPrefix = serde_json::from_value(value)
            .context("Failed to parse standalone LVNM prefix JSON")?;
        let exported_at = (!raw_prefix.update_date.trim().is_empty())
            .then(|| raw_prefix.update_date.trim().to_string());
        let prefix = convert_lvnm_prefix(raw_prefix, &mut warnings)
            .ok_or_else(|| anyhow!("Prefix JSON is missing required name or runner fields"))?;
        return Ok((
            ParsedConfigSource::LvnmPrefix,
            exported_at,
            None,
            Some(prefix),
            warnings,
        ));
    }

    anyhow::bail!("Unrecognized config JSON format. Expected TadokuHYPR v1 or LVNM game/prefix JSON.")
}

fn find_installed_runner_match(
    installed: &[runners::InstalledRunner],
    wanted_runner_name: &str,
) -> Option<runners::InstalledRunner> {
    let wanted_base = Path::new(wanted_runner_name.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(wanted_runner_name)
        .trim();
    if wanted_base.is_empty() {
        return None;
    }

    installed
        .iter()
        .find(|r| r.name.eq_ignore_ascii_case(wanted_base))
        .cloned()
}

fn inspect_runner_status_local(
    installed: &[runners::InstalledRunner],
    prefix: &ExportedPrefixConfig,
) -> RunnerResolutionStatus {
    if let Some(found) = find_installed_runner_match(installed, &prefix.runner) {
        return RunnerResolutionStatus::Installed {
            runner_path: found.path,
            runner_name: found.name,
        };
    }

    if let Some(spec) =
        runners::parse_runner_download_spec(&prefix.runner, prefix.runner_type, prefix.runner_source)
    {
        return RunnerResolutionStatus::Downloadable {
            source: spec.source,
            tag: spec.tag,
            variant_id: spec.variant_id,
            runner_name: prefix.runner.clone(),
        };
    }

    RunnerResolutionStatus::Unresolvable {
        runner_name: prefix.runner.clone(),
        reason: if prefix.runner.trim().is_empty() {
            String::from("Config does not specify a runner name; choose an installed runner manually.")
        } else {
            format!(
                "Could not map runner '{}' to a GitHub release source; select an installed runner.",
                prefix.runner
            )
        },
    }
}

pub fn inspect_config_file(app_handle: &AppHandle, file_path: &str) -> Result<ConfigImportPreview> {
    let raw_json = fs::read_to_string(file_path)
        .with_context(|| format!("Failed to read config file '{}'", file_path))?;

    let (source_format, exported_at, game, prefix, mut warnings) = parse_config_json(&raw_json)?;

    let existing_game_id = if let Some(ref meta) = game {
        if let Some(ref vndb_id) = meta.id {
            let store = GamesStore::new(app_handle)?;
            if store.get(vndb_id).is_some() {
                Some(vndb_id.clone())
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let prefix_status = if let Some(ref pref) = prefix {
        if !cfg!(target_os = "linux") {
            warnings.push(String::from(
                "Wine/Proton prefix provisioning is only available on Linux; prefix settings will be skipped on this platform.",
            ));
            PrefixProvisionStatus::NotNeeded
        } else {
            let prefixes_store = PrefixesStore::new(app_handle)?;
            if !pref.name.trim().is_empty() && prefixes_store.get(pref.name.trim())?.is_some() {
                PrefixProvisionStatus::ExistsLocally {
                    prefix_name: pref.name.trim().to_string(),
                }
            } else {
                let configured_paths = {
                    let state = app_handle.state::<ManagedState>();
                    let lock = state.lock()?;
                    lock.settings.runtime_paths.clone()
                };
                let resolved_paths = runtime::resolve_runtime_paths(app_handle, &configured_paths)?;
                let installed_runners =
                    runners::list_installed_runners(&resolved_paths, app_handle)
                        .unwrap_or_default();
                let runner_status = inspect_runner_status_local(&installed_runners, pref);

                let fonts_warning = if pref.fonts_linked
                    && (resolved_paths.font_folder.trim().is_empty()
                        || !Path::new(&resolved_paths.font_folder).is_dir())
                {
                    Some(String::from(
                        "Config requests font symlinking, but no valid Font Folder is configured in Settings (fonts step will be skipped).",
                    ))
                } else {
                    None
                };

                PrefixProvisionStatus::WillCreate {
                    prefix_name: pref.name.clone(),
                    runner_status,
                    fonts_warning,
                }
            }
        }
    } else {
        PrefixProvisionStatus::NotNeeded
    };

    Ok(ConfigImportPreview {
        source_format,
        has_game: game.is_some(),
        has_prefix: prefix.is_some(),
        exported_at,
        game,
        prefix,
        prefix_status,
        existing_game_id,
        warnings,
    })
}

async fn resolve_download_spec_for_prefix(
    pref: &ExportedPrefixConfig,
    runner_override_empty: bool,
    installed: &[runners::InstalledRunner],
) -> Option<RunnerDownloadSpec> {
    if !runner_override_empty {
        return None;
    }
    if find_installed_runner_match(installed, &pref.runner).is_some() {
        return None;
    }

    if let Some(spec) =
        runners::parse_runner_download_spec(&pref.runner, pref.runner_type, pref.runner_source)
    {
        return Some(spec);
    }

    runners::resolve_remote_runner_release(&pref.runner, pref.runner_type, pref.runner_source)
        .await
        .ok()
        .flatten()
}

fn prepare_create_prefix_request(
    pref: &ExportedPrefixConfig,
    prefix_name: &str,
    runner_path: &str,
    resolved_paths: &ResolvedRuntimePaths,
    warnings: &mut Vec<String>,
) -> CreatePrefixRequest {
    let mut link_fonts = pref.fonts_linked;
    if link_fonts
        && (resolved_paths.font_folder.trim().is_empty()
            || !Path::new(&resolved_paths.font_folder).is_dir())
    {
        warnings.push(String::from(
            "Skipped font symlinking because Font Folder is not configured in Settings.",
        ));
        link_fonts = false;
    }

    let runner_kind = prefixes::detect_runner_kind_from_path(Path::new(runner_path));
    let arch = if runner_kind == RunnerKind::Proton {
        PrefixArch::Win64
    } else {
        pref.arch
    };

    CreatePrefixRequest {
        name: prefix_name.to_string(),
        runner_path: runner_path.to_string(),
        arch,
        codecs: pref.codecs.clone(),
        winetricks: pref.winetricks.clone(),
        link_fonts,
        dpi_scaled: pref.dpi_scaled,
        wayland_driver: pref.wayland_driver,
        install_dxvk: pref.dxvk_installed && runner_kind == RunnerKind::Wine && arch == PrefixArch::Win64,
    }
}

async fn download_runner_with_fallback(
    app_handle: &AppHandle,
    resolved_paths: &ResolvedRuntimePaths,
    pref: &ExportedPrefixConfig,
    initial_spec: &RunnerDownloadSpec,
    task_id: &str,
    step_offset: usize,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<runners::InstalledRunner> {
    match runners::download_and_install_with_emitter(
        app_handle,
        resolved_paths,
        initial_spec.source,
        &initial_spec.tag,
        &initial_spec.variant_id,
        task_id,
        step_offset,
        cancel,
        emitter,
    )
    .await
    {
        Ok(installed) => Ok(installed),
        Err(first_err) => {
            if cancel.is_cancelled() {
                return Err(first_err);
            }
            emitter.log(
                "warn",
                format!(
                    "Direct runner lookup failed ({}); searching recent GitHub releases for '{}'...",
                    first_err, pref.runner
                ),
            );
            if let Ok(Some(exact_spec)) = runners::resolve_remote_runner_release(
                &pref.runner,
                pref.runner_type,
                pref.runner_source,
            )
            .await
            {
                if &exact_spec != initial_spec {
                    return runners::download_and_install_with_emitter(
                        app_handle,
                        resolved_paths,
                        exact_spec.source,
                        &exact_spec.tag,
                        &exact_spec.variant_id,
                        task_id,
                        step_offset,
                        cancel,
                        emitter,
                    )
                    .await;
                }
            }
            Err(first_err)
        }
    }
}

fn resolve_game_cover_value(
    app_handle: &AppHandle,
    raw_input: Option<&str>,
    meta_cover: Option<&str>,
) -> String {
    if let Some(raw) = raw_input {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return String::new();
        }
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            return trimmed.to_string();
        }
        // If frontend passes an already-stored filename or asset path under images/, keep filename only if it matches.
        if let Ok(base_dir) = app_handle.path().app_local_data_dir() {
            let images_dir = base_dir.join("images");
            let as_path = Path::new(trimmed);
            if as_path.starts_with(&images_dir) {
                if let Some(name) = as_path.file_name().and_then(|n| n.to_str()) {
                    return name.to_string();
                }
            }
        }
        return trimmed.to_string();
    }

    meta_cover.unwrap_or_default().trim().to_string()
}

pub async fn import_game_config(
    app_handle: &AppHandle,
    req: ImportGameConfigRequest,
    task_id: &str,
    cancel: CancellationToken,
) -> Result<ImportGameConfigResult> {
    let raw_json = fs::read_to_string(&req.file_path)
        .with_context(|| format!("Failed to read config file '{}'", req.file_path))?;
    let (_, _, meta_opt, prefix_opt, mut warnings) = parse_config_json(&raw_json)?;
    let meta = meta_opt.ok_or_else(|| {
        anyhow!("Selected JSON file does not contain a 'game' configuration block.")
    })?;

    let is_updating_existing = req
        .existing_game_id
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());

    if !is_updating_existing {
        if req.title.trim().is_empty() {
            anyhow::bail!("Game title cannot be empty.");
        }
        if req.exe_file_path.trim().is_empty() {
            anyhow::bail!("Please select a game executable or ROM/ID.");
        }
    }

    let configured_paths = {
        let state = app_handle.state::<ManagedState>();
        let lock = state.lock()?;
        lock.settings.runtime_paths.clone()
    };
    let resolved_paths = runtime::resolve_runtime_paths(app_handle, &configured_paths)?;

    let should_consider_prefix =
        cfg!(target_os = "linux") && !req.skip_prefix_provisioning && prefix_opt.is_some();

    let mut target_prefix_name: Option<String> = None;
    let mut prefix_already_exists = false;
    let mut runner_download_spec: Option<RunnerDownloadSpec> = None;
    let mut local_runner_path: Option<String> = None;
    let mut prefix_steps: Vec<&'static str> = Vec::new();
    let mut planned_create_req: Option<CreatePrefixRequest> = None;

    if should_consider_prefix {
        if let Some(ref pref) = prefix_opt {
            let chosen_name = req
                .target_prefix_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(pref.name.trim())
                .to_string();

            validate_prefix_name(&chosen_name)?;
            target_prefix_name = Some(chosen_name.clone());

            let prefixes_store = PrefixesStore::new(app_handle)?;
            if prefixes_store.get(&chosen_name)?.is_some() {
                if !req.reuse_existing_prefix {
                    anyhow::bail!(
                        "Prefix '{}' already exists. Choose a different prefix name or enable reusing it.",
                        chosen_name
                    );
                }
                prefix_already_exists = true;
            } else {
                let installed_runners =
                    runners::list_installed_runners(&resolved_paths, app_handle)
                        .unwrap_or_default();

                if let Some(ref override_path) = req.runner_path_override {
                    let trimmed = override_path.trim();
                    if !trimmed.is_empty() {
                        if !runners::is_runner_valid(Path::new(trimmed)) {
                            anyhow::bail!("Selected override runner '{}' is invalid.", trimmed);
                        }
                        local_runner_path = Some(trimmed.to_string());
                    }
                }

                if local_runner_path.is_none() {
                    if let Some(found) = find_installed_runner_match(&installed_runners, &pref.runner) {
                        local_runner_path = Some(found.path);
                    } else {
                        runner_download_spec = resolve_download_spec_for_prefix(
                            pref,
                            req.runner_path_override.as_deref().unwrap_or("").trim().is_empty(),
                            &installed_runners,
                        )
                        .await;
                        if runner_download_spec.is_none() {
                            anyhow::bail!(
                                "Runner '{}' is not installed and could not be resolved on GitHub. Install or select an override runner first.",
                                pref.runner
                            );
                        }
                    }
                }

                let preview_runner_kind = if let Some(ref spec) = runner_download_spec {
                    spec.source.kind()
                } else if let Some(ref p) = local_runner_path {
                    prefixes::detect_runner_kind_from_path(Path::new(p))
                } else {
                    pref.runner_type
                };

                let sample_req = prepare_create_prefix_request(
                    pref,
                    &chosen_name,
                    local_runner_path.as_deref().unwrap_or(&pref.runner),
                    &resolved_paths,
                    &mut warnings,
                );
                let codec_verbs = codecs::normalize_codec_verbs(&sample_req.codecs)?;
                let trick_verbs = winetricks::parse_winetrick_verbs(&sample_req.winetricks)?;
                prefix_steps = prefixes::prefix_creation_step_labels(
                    &sample_req,
                    preview_runner_kind,
                    sample_req.arch,
                    &codec_verbs,
                    &trick_verbs,
                );
                planned_create_req = Some(sample_req);
            }
        }
    }

    let mut steps: Vec<&str> = Vec::new();
    if runner_download_spec.is_some() {
        steps.extend([
            "Fetching release metadata",
            "Downloading archive",
            "Verifying checksum",
            "Extracting runner",
        ]);
    }
    steps.extend(prefix_steps.iter().copied());
    let final_step_label = if is_updating_existing {
        "Updating game launch config"
    } else {
        "Registering game"
    };
    steps.push(final_step_label);

    let emitter = TaskEmitter::new(app_handle, task_id);
    let task_title = if is_updating_existing {
        format!("Applying config: {}", meta.title)
    } else {
        format!("Importing game: {}", req.title.trim())
    };
    emitter.started(task_title, &steps);

    let total_steps = steps.len().max(1);
    let outcome: Result<ImportGameConfigResult> = async {
        let mut current_step = 0usize;
        let mut installed_runner_name: Option<String> = None;
        let mut created_prefix = false;

        if let Some(ref spec) = runner_download_spec {
            let pref = prefix_opt.as_ref().expect("prefix must exist");
            let installed = download_runner_with_fallback(
                app_handle,
                &resolved_paths,
                pref,
                spec,
                task_id,
                current_step,
                &cancel,
                &emitter,
            )
            .await?;
            installed_runner_name = Some(installed.name.clone());
            local_runner_path = Some(installed.path);
            current_step += 4;
        }

        if let (Some(mut create_req), Some(runner_path)) = (planned_create_req, local_runner_path) {
            create_req.runner_path = runner_path.clone();
            let runner_kind = prefixes::detect_runner_kind_from_path(Path::new(&runner_path));
            if runner_kind == RunnerKind::Proton {
                create_req.arch = PrefixArch::Win64;
                create_req.install_dxvk = false;
            }
            let view = prefixes::provision_prefix_with_emitter(
                app_handle,
                &resolved_paths,
                create_req,
                current_step,
                total_steps,
                &cancel,
                &emitter,
            )
            .await?;
            target_prefix_name = Some(view.record.name);
            created_prefix = true;
            current_step += prefix_steps.len();
        } else if prefix_already_exists {
            if let Some(ref name) = target_prefix_name {
                emitter.log("info", format!("Reusing existing prefix '{}'.", name));
            }
        }

        if cancel.is_cancelled() {
            anyhow::bail!("Cancelled by user");
        }

        // Final step: save or update game
        let final_idx = current_step.min(total_steps - 1);
        emitter.progress(final_idx, final_step_label, 90, "Saving configuration");

        for w in &warnings {
            emitter.log("warn", w);
        }

        if req.register_env_presets && !meta.launch_config.env_vars.is_empty() {
            if let Ok(preset_store) = EnvPresetsStore::new(app_handle) {
                let existing_keys: HashSet<String> = preset_store
                    .list_all()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| p.key)
                    .collect();
                for (k, v) in &meta.launch_config.env_vars {
                    if !existing_keys.contains(k) {
                        let _ = preset_store.save_custom(EnvPreset {
                            key: k.clone(),
                            value: v.clone(),
                            description: String::from("Imported from config"),
                            scope: EnvPresetScope::Both,
                            builtin: false,
                        });
                    }
                }
            }
        }

        let resolved_target = if !cfg!(target_os = "linux") || req.skip_prefix_provisioning {
            match meta.launch_config.target {
                LaunchTarget::Prefix(_) => LaunchTarget::Native,
                other => other,
            }
        } else if let Some(ref prefix_name) = target_prefix_name {
            LaunchTarget::Prefix(prefix_name.clone())
        } else {
            meta.launch_config.target.clone()
        };

        let result_game_id: String;
        let result_title: String;

        if let Some(existing_id) = req
            .existing_game_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let games_store = GamesStore::new(app_handle)?;
            let existing = games_store
                .get(existing_id)
                .ok_or_else(|| anyhow!("Existing game '{}' not found.", existing_id))?;
            result_title = existing.title.clone();
            result_game_id = existing_id.to_string();

            games_store.update_game(existing_id, |g| {
                g.launch_config.target = resolved_target;
                g.launch_config.env_vars = meta.launch_config.env_vars;
                g.launch_config.dll_overrides = meta.launch_config.dll_overrides;
                g.launch_config.args = meta.launch_config.args;
                g.launch_config.pre_launch_args = meta.launch_config.pre_launch_args;
                g.launch_config.gamescope = meta.launch_config.gamescope;
                g.launch_config.umu_gameid = meta.launch_config.umu_gameid;
                g.launch_config.umu_store = meta.launch_config.umu_store;
                g.launch_config.disable_network = meta.launch_config.disable_network;
                g.launch_config.registry_key = meta.launch_config.registry_key;
                g.launch_config.pc98 = meta.launch_config.pc98;
            })?;
            emitter.log("info", format!("Updated launch configuration for '{}'.", result_title));
        } else {
            let vndb_norm = req
                .vndb_id
                .as_deref()
                .and_then(normalize_vndb_id)
                .or_else(|| meta.id.clone());
            let game_id = vndb_norm.clone().unwrap_or_else(|| {
                let raw = uuid::Uuid::new_v4().simple().to_string();
                format!("l{}", &raw[..12])
            });

            let title = req.title.trim().to_string();
            let alt_title_opt = req
                .alt_title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .or_else(|| meta.alt_title.clone());

            let description = req
                .description
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| meta.description.clone());

            let exe_path = req.exe_file_path.trim().to_string();
            let proc_path = req
                .process_file_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| exe_path.clone());

            let image_url = resolve_game_cover_value(
                app_handle,
                req.cover_image_url_or_path.as_deref(),
                meta.cover_source_url.as_deref(),
            );

            let launch_config = GameLaunchConfig {
                target: resolved_target,
                env_vars: meta.launch_config.env_vars,
                dll_overrides: meta.launch_config.dll_overrides,
                args: meta.launch_config.args,
                pre_launch_args: meta.launch_config.pre_launch_args,
                gamescope: meta.launch_config.gamescope,
                umu_gameid: meta.launch_config.umu_gameid,
                umu_store: meta.launch_config.umu_store,
                disable_network: meta.launch_config.disable_network,
                pre_launch_script: String::new(),
                pre_launch_script_wait: false,
                exit_script: String::new(),
                registry_key: meta.launch_config.registry_key,
                pc98: meta.launch_config.pc98,
                texthooker_override: None,
            };

            let build_game = |img: String| Game {
                title: title.clone(),
                alt_title: match &alt_title_opt {
                    Some(v) => Fetchable::Available(v.clone()),
                    None => Fetchable::NotFound,
                },
                description: description.clone(),
                image_url: img,
                exe_file_path: exe_path.clone(),
                process_file_path: proc_path.clone(),
                is_nsfw: req.is_nsfw,
                launch_config: launch_config.clone(),
                ..Game::default()
            };

            let include_chars = req.include_characters && vndb_norm.is_some();
            let saver = GameSaver::new(app_handle);
            let save_res = saver
                .save(
                    game_id.clone(),
                    build_game(image_url.clone()),
                    GameSaveOptions {
                        include_characters: include_chars,
                    },
                )
                .await;

            if let Err(err) = save_res {
                if !image_url.is_empty()
                    && (image_url.starts_with("http://") || image_url.starts_with("https://"))
                {
                    let msg = format!(
                        "Could not download cover image ({}); saving game without cover.",
                        err
                    );
                    warn!("{}", msg);
                    emitter.log("warn", &msg);
                    warnings.push(msg);
                    saver
                        .save(
                            game_id.clone(),
                            build_game(String::new()),
                            GameSaveOptions {
                                include_characters: include_chars,
                            },
                        )
                        .await?;
                } else {
                    return Err(err);
                }
            }

            result_game_id = game_id;
            result_title = title;
            emitter.log("info", format!("Game '{}' registered successfully.", result_title));
        }

        emitter.progress(final_idx, final_step_label, 100, "Complete");

        Ok(ImportGameConfigResult {
            game_id: result_game_id,
            title: result_title,
            prefix_name: target_prefix_name,
            created_prefix,
            installed_runner: installed_runner_name,
            warnings,
        })
    }
    .await;

    match &outcome {
        Ok(_) => emitter.finished(true, None),
        Err(err) => {
            let msg = format!("{:#}", err);
            emitter.log("error", &msg);
            emitter.finished(false, Some(msg));
        }
    }

    outcome
}

pub async fn import_prefix_config(
    app_handle: &AppHandle,
    req: ImportPrefixConfigRequest,
    task_id: &str,
    cancel: CancellationToken,
) -> Result<PrefixView> {
    if !cfg!(target_os = "linux") {
        anyhow::bail!("Importing Wine/Proton prefixes is only supported on Linux.");
    }

    let raw_json = fs::read_to_string(&req.file_path)
        .with_context(|| format!("Failed to read config file '{}'", req.file_path))?;
    let (_, _, _, prefix_opt, mut warnings) = parse_config_json(&raw_json)?;
    let pref = prefix_opt.ok_or_else(|| {
        anyhow!("Selected JSON file does not contain a 'prefix' configuration block.")
    })?;

    let target_name = req
        .prefix_name_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(pref.name.trim())
        .to_string();

    validate_prefix_name(&target_name)?;
    let prefixes_store = PrefixesStore::new(app_handle)?;
    if prefixes_store.get(&target_name)?.is_some() {
        anyhow::bail!("A prefix named '{}' already exists.", target_name);
    }

    let configured_paths = {
        let state = app_handle.state::<ManagedState>();
        let lock = state.lock()?;
        lock.settings.runtime_paths.clone()
    };
    let resolved_paths = runtime::resolve_runtime_paths(app_handle, &configured_paths)?;
    let installed_runners =
        runners::list_installed_runners(&resolved_paths, app_handle).unwrap_or_default();

    let mut local_runner_path: Option<String> = None;
    let mut runner_download_spec: Option<RunnerDownloadSpec> = None;

    if let Some(ref override_path) = req.runner_path_override {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            if !runners::is_runner_valid(Path::new(trimmed)) {
                anyhow::bail!("Selected override runner '{}' is invalid.", trimmed);
            }
            local_runner_path = Some(trimmed.to_string());
        }
    }

    if local_runner_path.is_none() {
        if let Some(found) = find_installed_runner_match(&installed_runners, &pref.runner) {
            local_runner_path = Some(found.path);
        } else {
            runner_download_spec = resolve_download_spec_for_prefix(
                &pref,
                req.runner_path_override.as_deref().unwrap_or("").trim().is_empty(),
                &installed_runners,
            )
            .await;
            if runner_download_spec.is_none() {
                anyhow::bail!(
                    "Runner '{}' is not installed and could not be resolved on GitHub. Install or select an override runner.",
                    pref.runner
                );
            }
        }
    }

    let preview_runner_kind = if let Some(ref spec) = runner_download_spec {
        spec.source.kind()
    } else if let Some(ref p) = local_runner_path {
        prefixes::detect_runner_kind_from_path(Path::new(p))
    } else {
        pref.runner_type
    };

    let sample_req = prepare_create_prefix_request(
        &pref,
        &target_name,
        local_runner_path.as_deref().unwrap_or(&pref.runner),
        &resolved_paths,
        &mut warnings,
    );
    let codec_verbs = codecs::normalize_codec_verbs(&sample_req.codecs)?;
    let trick_verbs = winetricks::parse_winetrick_verbs(&sample_req.winetricks)?;
    let prefix_steps = prefixes::prefix_creation_step_labels(
        &sample_req,
        preview_runner_kind,
        sample_req.arch,
        &codec_verbs,
        &trick_verbs,
    );

    let mut steps: Vec<&str> = Vec::new();
    if runner_download_spec.is_some() {
        steps.extend([
            "Fetching release metadata",
            "Downloading archive",
            "Verifying checksum",
            "Extracting runner",
        ]);
    }
    steps.extend(prefix_steps.iter().copied());

    let total_steps = steps.len().max(1);
    let emitter = TaskEmitter::new(app_handle, task_id);
    emitter.started(format!("Importing prefix: {}", target_name), &steps);

    let outcome: Result<PrefixView> = async {
        let mut current_step = 0usize;
        if let Some(ref spec) = runner_download_spec {
            let installed = download_runner_with_fallback(
                app_handle,
                &resolved_paths,
                &pref,
                spec,
                task_id,
                current_step,
                &cancel,
                &emitter,
            )
            .await?;
            local_runner_path = Some(installed.path);
            current_step += 4;
        }

        for w in &warnings {
            emitter.log("warn", w);
        }

        let runner_path = local_runner_path
            .ok_or_else(|| anyhow!("No runner path resolved for prefix import"))?;
        let mut create_req = sample_req;
        create_req.runner_path = runner_path.clone();
        let runner_kind = prefixes::detect_runner_kind_from_path(Path::new(&runner_path));
        if runner_kind == RunnerKind::Proton {
            create_req.arch = PrefixArch::Win64;
            create_req.install_dxvk = false;
        }

        let view = prefixes::provision_prefix_with_emitter(
            app_handle,
            &resolved_paths,
            create_req,
            current_step,
            total_steps,
            &cancel,
            &emitter,
        )
        .await?;

        if let Some(last_label) = steps.last() {
            emitter.progress(total_steps - 1, *last_label, 100, "Complete");
        }
        Ok(view)
    }
    .await;

    match &outcome {
        Ok(_) => emitter.finished(true, None),
        Err(err) => {
            let msg = format!("{:#}", err);
            emitter.log("error", &msg);
            emitter.finished(false, Some(msg));
        }
    }

    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_vndb_ids() {
        assert_eq!(normalize_vndb_id("v12345").as_deref(), Some("v12345"));
        assert_eq!(normalize_vndb_id("V777").as_deref(), Some("v777"));
        assert_eq!(
            normalize_vndb_id("https://vndb.org/v42/chars#top").as_deref(),
            Some("v42")
        );
        assert_eq!(normalize_vndb_id("l123456"), None);
        assert_eq!(normalize_vndb_id(""), None);
    }

    #[test]
    fn parses_real_lvnm_game_presets() {
        let kirikiri = r#"{
            "game": {
                "name": "Kirikiri",
                "path": "/home/user/Games/foo/game.exe",
                "prefix": "proton1034wmp11quartz2",
                "vndb": "v17909",
                "coverpath": "",
                "last_played": "2026-04-24",
                "ogtitle": "元のタイトル",
                "envvar": { "LANG": "ja_JP.UTF-8" },
                "dlloverride": {},
                "gamescope": { "enabled": "false", "parameters": "" },
                "pre_launch_script": "echo bad",
                "exit_script": "echo worse",
                "umu-gameid": "umu-default",
                "umu-store": "none"
            },
            "prefix": {
                "name": "proton1034wmp11quartz2",
                "path": "/old/path",
                "runner": "GE-Proton10-34",
                "type": "proton",
                "codecs": "quartz2 wmp11",
                "winetricks": "",
                "fonts": true,
                "wayland": false,
                "dpi": false
            }
        }"#;

        let (src, _, game_opt, pref_opt, warnings) = parse_config_json(kirikiri).unwrap();
        assert_eq!(src, ParsedConfigSource::LvnmGame);
        let g = game_opt.unwrap();
        assert_eq!(g.id.as_deref(), Some("v17909"));
        assert_eq!(g.alt_title.as_deref(), Some("元のタイトル"));
        assert_eq!(
            g.launch_config.target,
            LaunchTarget::Prefix("proton1034wmp11quartz2".into())
        );
        assert!(!g.launch_config.gamescope.enabled);
        assert!(warnings.iter().any(|w| w.contains("pre_launch_script")));
        assert!(warnings.iter().any(|w| w.contains("Ignored local 'path'")));

        let p = pref_opt.unwrap();
        assert_eq!(p.runner, "GE-Proton10-34");
        assert_eq!(p.runner_type, RunnerKind::Proton);
        assert_eq!(p.codecs, vec!["quartz2", "wmp11"]);
        assert!(p.fonts_linked);
        assert!(!p.dxvk_installed);

        // Minori / Wine win32 / emulator target test
        let minori_bgi = r#"{
            "game": {
                "name": "BGI",
                "path": "",
                "prefix": "PC-98",
                "gamescope": { "enabled": "true", "parameters": "-W 1920 -H 1080" }
            },
            "prefix": {
                "name": "wine10.4wow64",
                "runner": "/opt/runners/wine-10.4-amd64-wow64",
                "type": "wine",
                "codecs": "",
                "winetricks": "vcrun2022 fakejapanese",
                "fonts": true,
                "threetwop": false
            }
        }"#;

        let (_, _, g2, p2, _) = parse_config_json(minori_bgi).unwrap();
        let g2 = g2.unwrap();
        assert_eq!(
            g2.launch_config.target,
            LaunchTarget::Emulator(EmulatorPlatform::Pc98)
        );
        assert!(g2.launch_config.gamescope.enabled);
        assert_eq!(g2.launch_config.gamescope.parameters, "-W 1920 -H 1080");
        let p2 = p2.unwrap();
        assert_eq!(p2.runner, "wine-10.4-amd64-wow64");
        assert_eq!(p2.runner_type, RunnerKind::Wine);
        assert_eq!(p2.arch, PrefixArch::Win64);
        assert!(p2.dxvk_installed); // Auto-enabled for LVNM Wine 64-bit when omitted
        assert_eq!(p2.winetricks, vec!["fakejapanese", "vcrun2022"]);
    }

    #[test]
    fn tadoku_v1_export_sanitizes_personal_fields_and_roundtrips() {
        let mut game = Game {
            title: "SubaHibi".into(),
            alt_title: Fetchable::Available("素晴らしき日々".into()),
            description: "Desc".into(),
            image_url: "https://t.vndb.org/cv/01/123.jpg".into(),
            exe_file_path: "/home/secret/game.exe".into(),
            process_file_path: "/home/secret/proc.exe".into(),
            playtime: 99999,
            today_playtime: 1200,
            notes: "personal secret notes".into(),
            is_nsfw: true,
            ..Game::default()
        };
        game.launch_config.target = LaunchTarget::Prefix("vn-proton".into());
        game.launch_config
            .env_vars
            .insert("LANG".into(), "ja_JP.UTF-8".into());
        game.launch_config.pre_launch_script = "/home/secret/hook.sh".into();
        game.launch_config.exit_script = "/home/secret/cleanup.sh".into();
        game.launch_config.texthooker_override = Some("/home/secret/Textractor.exe".into());
        game.launch_config.gamescope = GamescopeConfig {
            enabled: false,
            parameters: "-W 2560 -H 1440".into(),
        };

        let prefix = PrefixRecord {
            name: "vn-proton".into(),
            path: "/home/secret/.local/share/tadoku/prefixes/vn-proton".into(),
            runner_path: "/home/secret/runners/GE-Proton11-16".into(),
            runner_type: RunnerKind::Proton,
            arch: PrefixArch::Win64,
            codecs: vec!["wmp11".into(), "quartz2".into()],
            winetricks: vec![],
            fonts_linked: true,
            dpi_scaled: false,
            wayland_driver: true,
            dxvk_installed: false,
            updated_at: "2026-12-04 00:00:00".into(),
        };

        let exported = build_tadoku_game_export("v3144", &game, Some(&prefix));
        let json_str = serde_json::to_string_pretty(&exported).unwrap();

        assert!(!json_str.contains("/home/secret"));
        assert!(!json_str.contains("personal secret notes"));
        assert!(!json_str.contains("pre_launch_script"));
        assert!(!json_str.contains("exit_script"));
        assert!(!json_str.contains("texthooker_override"));
        assert!(json_str.contains("tadoku-hypr/v1"));

        let (src, _, parsed_game, parsed_prefix, _) = parse_config_json(&json_str).unwrap();
        assert_eq!(src, ParsedConfigSource::TadokuV1Game);
        let pg = parsed_game.unwrap();
        assert_eq!(pg.id.as_deref(), Some("v3144"));
        assert_eq!(pg.cover_source_url.as_deref(), Some("https://t.vndb.org/cv/01/123.jpg"));
        assert_eq!(pg.launch_config.gamescope.parameters, "");
        let pp = parsed_prefix.unwrap();
        assert_eq!(pp.runner, "GE-Proton11-16");
        assert_eq!(pp.runner_source, Some(RunnerSource::ProtonGe));
        assert!(pp.wayland_driver);
    }
}
