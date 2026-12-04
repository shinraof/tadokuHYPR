use crate::prelude::Result;
use anyhow::{anyhow, Context};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum EnvPresetScope {
    #[default]
    Both,
    Wine,
    Proton,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct EnvPreset {
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub scope: EnvPresetScope,
    #[serde(default)]
    pub builtin: bool,
}

pub fn builtin_env_presets() -> Vec<EnvPreset> {
    vec![
        EnvPreset {
            key: "LANG".into(),
            value: "ja_JP.UTF-8".into(),
            description: "Japanese UTF-8 locale (essential for Shift-JIS VNs)".into(),
            scope: EnvPresetScope::Both,
            builtin: true,
        },
        EnvPreset {
            key: "TZ".into(),
            value: "Asia/Tokyo".into(),
            description: "Japan Standard Time (fixes DRM and date checks in JP VNs)".into(),
            scope: EnvPresetScope::Both,
            builtin: true,
        },
        EnvPreset {
            key: "WINEDLLOVERRIDES".into(),
            value: "d3d11,d3d10,d3d9,dxgi=n,b".into(),
            description: "Prefer native DXVK DLLs for Direct3D 9-11".into(),
            scope: EnvPresetScope::Wine,
            builtin: true,
        },
        EnvPreset {
            key: "PROTON_USE_WINED3D".into(),
            value: "1".into(),
            description: "Fallback to OpenGL WineD3D instead of DXVK".into(),
            scope: EnvPresetScope::Proton,
            builtin: true,
        },
        EnvPreset {
            key: "PROTON_MEDIA_USE_GST".into(),
            value: "1".into(),
            description: "Use GStreamer for video playback (OP/ED movies)".into(),
            scope: EnvPresetScope::Proton,
            builtin: true,
        },
        EnvPreset {
            key: "WINEPULSE_FAST_POLLING".into(),
            value: "1".into(),
            description: "Lower audio latency and reduce voice crackling".into(),
            scope: EnvPresetScope::Proton,
            builtin: true,
        },
        EnvPreset {
            key: "PULSE_LATENCY_MSEC".into(),
            value: "120".into(),
            description: "Increase audio buffer to fix stuttering voices/BGM".into(),
            scope: EnvPresetScope::Both,
            builtin: true,
        },
        EnvPreset {
            key: "UMU_RUNTIME_UPDATE".into(),
            value: "0".into(),
            description: "Skip umu-launcher runtime update checks for faster launches".into(),
            scope: EnvPresetScope::Proton,
            builtin: true,
        },
        EnvPreset {
            key: "PROTON_ENABLE_WAYLAND".into(),
            value: "1".into(),
            description: "Enable native Proton Wayland driver (Hyprland)".into(),
            scope: EnvPresetScope::Proton,
            builtin: true,
        },
        EnvPreset {
            key: "SDL_VIDEODRIVER".into(),
            value: "x11".into(),
            description: "Force XWayland/X11 SDL backend if Wayland shows black screen".into(),
            scope: EnvPresetScope::Both,
            builtin: true,
        },
        EnvPreset {
            key: "WINEDEBUG".into(),
            value: "-all,err+all,fixme+all".into(),
            description: "Log Wine errors and fixmes for troubleshooting".into(),
            scope: EnvPresetScope::Both,
            builtin: true,
        },
        EnvPreset {
            key: "PROTON_LOG".into(),
            value: "1".into(),
            description: "Write Proton diagnostic log to home directory".into(),
            scope: EnvPresetScope::Proton,
            builtin: true,
        },
        EnvPreset {
            key: "MANGOHUD".into(),
            value: "1".into(),
            description: "Enable MangoHud FPS/frametime overlay".into(),
            scope: EnvPresetScope::Both,
            builtin: true,
        },
        EnvPreset {
            key: "DXVK_HUD".into(),
            value: "full".into(),
            description: "Show DXVK GPU/FPS HUD".into(),
            scope: EnvPresetScope::Both,
            builtin: true,
        },
    ]
}

fn validate_env_key(key: &str) -> Result<String> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Environment variable name cannot be empty.");
    }
    if trimmed.chars().any(char::is_whitespace) || trimmed.contains('=') || trimmed.contains('\0') {
        anyhow::bail!(
            "Environment variable name '{}' cannot contain whitespace or '='.",
            trimmed
        );
    }
    Ok(trimmed.to_string())
}

pub struct EnvPresetsStore {
    file_path: PathBuf,
}

impl EnvPresetsStore {
    pub fn new(app_handle: &AppHandle) -> Result<Self> {
        let base_app_path = app_handle
            .path()
            .app_local_data_dir()
            .context("Failed to resolve app_local_data_dir")?;
        Ok(Self::from_path(base_app_path.join("env_presets.json")))
    }

    pub fn from_path(file_path: PathBuf) -> Self {
        Self { file_path }
    }

    fn load_custom_map(&self) -> Result<HashMap<String, EnvPreset>> {
        if !self.file_path.exists() {
            return Ok(HashMap::new());
        }
        let content = fs::read_to_string(&self.file_path).with_context(|| {
            format!(
                "Failed to read environment presets at {}",
                self.file_path.display()
            )
        })?;
        if content.trim().is_empty() {
            return Ok(HashMap::new());
        }
        let map: HashMap<String, EnvPreset> = serde_json::from_str(&content).with_context(|| {
            format!(
                "Failed to parse environment presets at {}",
                self.file_path.display()
            )
        })?;
        Ok(map)
    }

    fn save_custom_map(&self, map: &HashMap<String, EnvPreset>) -> Result<()> {
        if let Some(parent) = self.file_path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("Failed to create store directory {}", parent.display())
            })?;
        }
        let json = serde_json::to_string_pretty(map)
            .context("Failed to serialize custom environment presets")?;
        let tmp_path = self.file_path.with_extension("json.tmp");
        fs::write(&tmp_path, json).with_context(|| {
            format!(
                "Failed to write temporary env_presets file {}",
                tmp_path.display()
            )
        })?;
        fs::rename(&tmp_path, &self.file_path).with_context(|| {
            format!(
                "Failed to commit env_presets store {}",
                self.file_path.display()
            )
        })?;
        Ok(())
    }

    pub fn list_all(&self) -> Result<Vec<EnvPreset>> {
        let custom_map = self.load_custom_map()?;
        let builtins = builtin_env_presets();
        let builtin_keys: HashSet<String> = builtins.iter().map(|b| b.key.clone()).collect();

        let mut result: Vec<EnvPreset> = builtins
            .into_iter()
            .map(|mut builtin| {
                if let Some(override_preset) = custom_map.get(&builtin.key) {
                    builtin.value = override_preset.value.clone();
                    if !override_preset.description.trim().is_empty() {
                        builtin.description = override_preset.description.clone();
                    }
                    builtin.scope = override_preset.scope;
                }
                builtin.builtin = true;
                builtin
            })
            .collect();

        let mut extra_customs: Vec<EnvPreset> = custom_map
            .into_values()
            .filter(|p| !builtin_keys.contains(&p.key))
            .map(|mut p| {
                p.builtin = false;
                p
            })
            .collect();

        extra_customs.sort_by(|a, b| a.key.to_ascii_lowercase().cmp(&b.key.to_ascii_lowercase()));
        result.extend(extra_customs);
        Ok(result)
    }

    pub fn save_custom(&self, mut preset: EnvPreset) -> Result<Vec<EnvPreset>> {
        let valid_key = validate_env_key(&preset.key)?;
        preset.key = valid_key.clone();
        preset.builtin = false;
        preset.description = preset.description.trim().to_string();

        let mut custom_map = self.load_custom_map()?;
        custom_map.insert(valid_key, preset);
        self.save_custom_map(&custom_map)?;
        self.list_all()
    }

    pub fn delete_custom(&self, key: &str) -> Result<Vec<EnvPreset>> {
        let trimmed = key.trim();
        let mut custom_map = self.load_custom_map()?;
        let builtin_keys: HashSet<String> =
            builtin_env_presets().into_iter().map(|b| b.key).collect();

        if custom_map.remove(trimmed).is_some() {
            self.save_custom_map(&custom_map)?;
            return self.list_all();
        }

        if builtin_keys.contains(trimmed) {
            anyhow::bail!("Built-in environment preset '{}' cannot be deleted.", trimmed);
        }

        Err(anyhow!("Custom environment preset '{}' not found.", trimmed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_have_expected_entries() {
        let builtins = builtin_env_presets();
        assert_eq!(builtins.len(), 14);
        assert!(builtins.iter().all(|b| b.builtin));
        assert!(builtins.iter().any(|b| b.key == "LANG" && b.value == "ja_JP.UTF-8"));
        assert!(builtins.iter().any(|b| b.key == "UMU_RUNTIME_UPDATE" && b.scope == EnvPresetScope::Proton));
    }

    #[test]
    fn custom_presets_save_override_and_delete() {
        let tmp_dir =
            std::env::temp_dir().join(format!("tadoku-env-presets-{}", uuid::Uuid::new_v4()));
        let store = EnvPresetsStore::from_path(tmp_dir.join("env_presets.json"));

        // Builtin-only delete fails
        assert!(store.delete_custom("LANG").is_err());

        // Save new custom preset
        let list = store
            .save_custom(EnvPreset {
                key: "DXVK_ASYNC".into(),
                value: "1".into(),
                description: "Async shader compilation".into(),
                scope: EnvPresetScope::Both,
                builtin: false,
            })
            .unwrap();
        assert_eq!(list.len(), 15);
        let added = list.iter().find(|p| p.key == "DXVK_ASYNC").unwrap();
        assert!(!added.builtin);
        assert_eq!(added.value, "1");

        // Reject invalid key
        assert!(store
            .save_custom(EnvPreset {
                key: "BAD KEY".into(),
                value: "1".into(),
                description: String::new(),
                scope: EnvPresetScope::Both,
                builtin: false,
            })
            .is_err());

        // Override built-in value preserves builtin=true and can be reverted via delete
        let overridden = store
            .save_custom(EnvPreset {
                key: "PULSE_LATENCY_MSEC".into(),
                value: "200".into(),
                description: "Higher buffer".into(),
                scope: EnvPresetScope::Both,
                builtin: false,
            })
            .unwrap();
        let pulse = overridden
            .iter()
            .find(|p| p.key == "PULSE_LATENCY_MSEC")
            .unwrap();
        assert!(pulse.builtin);
        assert_eq!(pulse.value, "200");

        let restored = store.delete_custom("PULSE_LATENCY_MSEC").unwrap();
        let pulse_default = restored
            .iter()
            .find(|p| p.key == "PULSE_LATENCY_MSEC")
            .unwrap();
        assert_eq!(pulse_default.value, "120");

        // Delete custom preset
        let final_list = store.delete_custom("DXVK_ASYNC").unwrap();
        assert_eq!(final_list.len(), 14);
        assert!(!final_list.iter().any(|p| p.key == "DXVK_ASYNC"));

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
