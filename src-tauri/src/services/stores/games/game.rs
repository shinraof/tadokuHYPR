use super::super::categories::Categories;
use super::character::Character;
use crate::prelude::Fetchable;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EmulatorPlatform {
    Psx,
    Ps2,
    Ps3,
    Psp,
    Switch,
    Pc98,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum LaunchTarget {
    #[default]
    Native,
    Prefix(String),
    Emulator(EmulatorPlatform),
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct GamescopeConfig {
    pub enabled: bool,
    pub parameters: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Pc98Overrides {
    pub model: String,
    pub base_clock: String,
    pub cpu_multiplier: String,
    pub ram_size: String,
    pub sound_board: String,
    pub gdc: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct GameLaunchConfig {
    pub target: LaunchTarget,
    pub env_vars: HashMap<String, String>,
    pub dll_overrides: HashMap<String, String>,
    pub args: String,
    pub pre_launch_args: String,
    pub gamescope: GamescopeConfig,
    pub umu_gameid: String,
    pub umu_store: String,
    pub disable_network: bool,
    pub pre_launch_script: String,
    pub pre_launch_script_wait: bool,
    pub exit_script: String,
    pub registry_key: String,
    pub pc98: Pc98Overrides,
    pub texthooker_override: Option<String>,
}

impl Default for GameLaunchConfig {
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
            pre_launch_script: String::new(),
            pre_launch_script_wait: false,
            exit_script: String::new(),
            registry_key: String::new(),
            pc98: Pc98Overrides::default(),
            texthooker_override: None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SavedataMode {
    #[default]
    Folders,
    Files,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct SavedataFolder {
    pub path: String,
    pub excluded: Vec<String>,
    pub source_id: String,
}

impl Default for SavedataFolder {
    fn default() -> Self {
        Self {
            path: String::new(),
            excluded: Vec::new(),
            source_id: String::from("primary"),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct SavedataFileGroup {
    pub root: String,
    pub files: Vec<String>,
    pub source_id: String,
}

impl Default for SavedataFileGroup {
    fn default() -> Self {
        Self {
            root: String::new(),
            files: Vec::new(),
            source_id: String::from("primary"),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct GameSavedataConfig {
    pub version: u32,
    pub mode: SavedataMode,
    pub folders: Vec<SavedataFolder>,
    pub file_groups: Vec<SavedataFileGroup>,
    pub gdrive_enabled: bool,
    pub gdrive_folder_name: Option<String>,
}

impl Default for GameSavedataConfig {
    fn default() -> Self {
        Self {
            version: 1,
            mode: SavedataMode::default(),
            folders: Vec::new(),
            file_groups: Vec::new(),
            gdrive_enabled: false,
            gdrive_folder_name: None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Default)]
pub struct Game {
    pub title: String,
    #[serde(default)]
    pub alt_title: Fetchable<String>,
    pub description: String,
    /// Is a local file path when loading games only, otherwise it's VNDB image URL
    pub image_url: String,
    pub exe_file_path: String,
    pub process_file_path: String,
    /// Play time in seconds
    #[serde(default)]
    pub playtime: u64,
    #[serde(default)]
    pub today_playtime: u64,
    pub last_played: Option<u64>,
    pub first_played: Option<u64>,
    pub last_play_date: Option<String>,
    #[serde(default)]
    pub is_pinned: bool,
    pub is_nsfw: bool,
    pub icon_url: Option<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub categories: Categories,
    // TODO: Make its own struct?
    pub characters: Option<Vec<Character>>,
    /// Cumulative characters read (from exSTATic)
    #[serde(default)]
    pub chars_read: u64,
    /// Total character count from Jiten API (pre-fetched at startup)
    #[serde(default)]
    pub jiten_char_count: Fetchable<u64>,
    #[serde(default)]
    pub launch_config: GameLaunchConfig,
    #[serde(default)]
    pub savedata: GameSavedataConfig,
}
