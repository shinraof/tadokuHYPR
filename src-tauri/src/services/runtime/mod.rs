pub mod codecs;
pub mod prefixes;
pub mod regedit;
pub mod runners;
pub mod tasks;
pub mod winetricks;

use crate::prelude::Result;
use crate::services::stores::settings::RuntimePaths;
use anyhow::Context;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

#[derive(Serialize, Debug, Clone)]
pub struct ResolvedRuntimePaths {
    pub wine_runners_dir: String,
    pub proton_runners_dir: String,
    pub prefixes_dir: String,
    pub codecs_cache_dir: String,
    pub dxvk_cache_dir: String,
    pub font_folder: String,
}

pub fn resolve_runtime_paths(
    app_handle: &AppHandle,
    configured: &RuntimePaths,
) -> Result<ResolvedRuntimePaths> {
    let app_data = app_handle
        .path()
        .app_local_data_dir()
        .context("Failed to resolve app_local_data_dir")?;

    let wine_runners_dir = if !configured.wine_runners_dir.trim().is_empty() {
        PathBuf::from(configured.wine_runners_dir.trim())
    } else {
        app_data.join("runners").join("wine")
    };

    let proton_runners_dir = if !configured.proton_runners_dir.trim().is_empty() {
        PathBuf::from(configured.proton_runners_dir.trim())
    } else if let Some(home) = dirs::home_dir() {
        home.join(".local")
            .join("share")
            .join("Steam")
            .join("compatibilitytools.d")
    } else {
        app_data.join("runners").join("proton")
    };

    let prefixes_dir = if !configured.prefixes_dir.trim().is_empty() {
        PathBuf::from(configured.prefixes_dir.trim())
    } else {
        app_data.join("prefixes")
    };

    let codecs_cache_dir = app_data.join("cache").join("codecs");
    let dxvk_cache_dir = app_data.join("cache").join("dxvk");

    Ok(ResolvedRuntimePaths {
        wine_runners_dir: wine_runners_dir.to_string_lossy().into_owned(),
        proton_runners_dir: proton_runners_dir.to_string_lossy().into_owned(),
        prefixes_dir: prefixes_dir.to_string_lossy().into_owned(),
        codecs_cache_dir: codecs_cache_dir.to_string_lossy().into_owned(),
        dxvk_cache_dir: dxvk_cache_dir.to_string_lossy().into_owned(),
        font_folder: configured.font_folder.trim().to_string(),
    })
}

#[allow(dead_code)]
pub fn clean_env() -> HashMap<String, String> {
    let mut env: HashMap<String, String> = std::env::vars().collect();
    for key in [
        "APPDIR",
        "APPIMAGE",
        "ARGV0",
        "OWD",
        "DESKTOP_STARTUP_ID",
        "XDG_ACTIVATION_TOKEN",
    ] {
        env.remove(key);
    }

    if std::env::var_os("FLATPAK_ID").is_none() {
        env.remove("LD_LIBRARY_PATH");
    }

    env
}

#[derive(Serialize, Debug, Clone)]
pub struct DependencyCheck {
    pub name: String,
    pub available: bool,
    pub path: Option<String>,
    pub required_for: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct SystemDependencyStatus {
    pub dependencies: Vec<DependencyCheck>,
    pub is_linux: bool,
    pub is_hyprland: bool,
}

#[cfg(target_os = "linux")]
pub fn find_in_path(binary: &str) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;

    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if let Ok(meta) = std::fs::metadata(&candidate) {
            if meta.is_file() && (meta.permissions().mode() & 0o111 != 0) {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    None
}

pub fn command_available_on_path(binary: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        find_in_path(binary).is_some()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = binary;
        false
    }
}

#[cfg(target_os = "linux")]
fn check_vulkan() -> (bool, Option<String>) {
    if let Some(path) = find_in_path("vulkaninfo") {
        return (true, Some(path));
    }

    for icd_dir in [
        "/usr/share/vulkan/icd.d",
        "/etc/vulkan/icd.d",
        "/usr/local/share/vulkan/icd.d",
    ] {
        if let Ok(entries) = std::fs::read_dir(icd_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("json") {
                    return (true, Some(icd_dir.to_string()));
                }
            }
        }
    }

    (false, None)
}

#[cfg(target_os = "linux")]
fn check_ja_locale() -> bool {
    let output = match std::process::Command::new("locale").arg("-a").output() {
        Ok(out) if out.status.success() => out,
        _ => return false,
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout.lines().any(|line| {
        let normalized = line.trim().to_ascii_lowercase().replace('-', "");
        normalized == "ja_jp.utf8"
    })
}

pub fn detect_system_dependencies() -> SystemDependencyStatus {
    #[cfg(target_os = "linux")]
    {
        let mut dependencies = Vec::new();

        let tools = [
            ("umu-run", "Running Proton-GE / Proton forks outside Steam"),
            ("winetricks", "Installing Windows runtime verbs"),
            ("cabextract", "Extracting cabinet archives for winetricks"),
            ("gamescope", "Gamescope micro-compositor wrapper"),
            ("firejail", "Per-game network isolation"),
            ("hyprctl", "Hyprland display & window integration"),
        ];

        for (bin, desc) in tools {
            let path = find_in_path(bin);
            dependencies.push(DependencyCheck {
                name: bin.to_string(),
                available: path.is_some(),
                path,
                required_for: desc.to_string(),
            });
        }

        let (vulkan_ok, vulkan_path) = check_vulkan();
        dependencies.push(DependencyCheck {
            name: "Vulkan".to_string(),
            available: vulkan_ok,
            path: vulkan_path,
            required_for: "DXVK / VKD3D GPU acceleration".to_string(),
        });

        let ja_ok = check_ja_locale();
        dependencies.push(DependencyCheck {
            name: "ja_JP.UTF-8 Locale".to_string(),
            available: ja_ok,
            path: if ja_ok {
                Some("ja_JP.UTF-8".to_string())
            } else {
                None
            },
            required_for: "Japanese text rendering & Shift-JIS games".to_string(),
        });

        let is_hyprland = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some();

        SystemDependencyStatus {
            dependencies,
            is_linux: true,
            is_hyprland,
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        SystemDependencyStatus {
            dependencies: Vec::new(),
            is_linux: false,
            is_hyprland: false,
        }
    }
}

#[allow(dead_code)]
pub fn is_dir_non_empty(path: &Path) -> bool {
    std::fs::read_dir(path)
        .map(|mut it| it.next().is_some())
        .unwrap_or(false)
}
