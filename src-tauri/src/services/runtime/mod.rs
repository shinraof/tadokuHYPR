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

fn clean_env_from(mut env: HashMap<String, String>) -> HashMap<String, String> {
    let appdir = env
        .get("APPDIR")
        .map(|s| s.trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty());
    let appimage_gtk_theme = env.get("APPIMAGE_GTK_THEME").cloned();
    let is_flatpak = env.contains_key("FLATPAK_ID");

    for key in [
        "APPDIR",
        "APPIMAGE",
        "APPIMAGE_GTK_THEME",
        "ARGV0",
        "OWD",
        "DESKTOP_STARTUP_ID",
        "XDG_ACTIVATION_TOKEN",
    ] {
        env.remove(key);
    }

    if !is_flatpak {
        env.remove("LD_LIBRARY_PATH");
    }

    if let Some(appdir) = appdir {
        let appdir_prefix = format!("{}/", appdir);
        let is_in_appdir = |s: &str| s == appdir.as_str() || s.starts_with(appdir_prefix.as_str());

        if let Some(ld_preload) = env.get("LD_PRELOAD").cloned() {
            let trimmed = ld_preload.trim();
            if trimmed.starts_with("/usr/lib") && trimmed.ends_with("/libwayland-client.so.0") {
                env.remove("LD_PRELOAD");
            } else {
                let sep = if ld_preload.contains(':') { ':' } else { ' ' };
                let parts: Vec<&str> = if sep == ':' {
                    ld_preload.split(':').collect()
                } else {
                    ld_preload.split_whitespace().collect()
                };
                if parts.iter().any(|p| is_in_appdir(p.trim())) {
                    let filtered: Vec<&str> = parts
                        .into_iter()
                        .map(str::trim)
                        .filter(|p| !p.is_empty() && !is_in_appdir(p))
                        .collect();
                    if filtered.is_empty() {
                        env.remove("LD_PRELOAD");
                    } else {
                        env.insert("LD_PRELOAD".to_string(), filtered.join(&sep.to_string()));
                    }
                }
            }
        }

        if env.get("GDK_BACKEND").map(String::as_str) == Some("x11") {
            env.remove("GDK_BACKEND");
        }

        if let Some(gtk_theme) = env.get("GTK_THEME") {
            if gtk_theme.starts_with("Adwaita:")
                || appimage_gtk_theme.as_deref() == Some(gtk_theme.as_str())
            {
                env.remove("GTK_THEME");
            }
        }

        env.remove("GST_REGISTRY_REUSE_PLUGIN_SCANNER");

        for key in [
            "PATH",
            "XDG_DATA_DIRS",
            "XDG_CONFIG_DIRS",
            "GI_TYPELIB_PATH",
            "GIO_EXTRA_MODULES",
            "GTK_PATH",
            "GSETTINGS_SCHEMA_DIR",
            "GST_PLUGIN_PATH",
            "GST_PLUGIN_PATH_1_0",
            "GST_PLUGIN_SYSTEM_PATH",
            "GST_PLUGIN_SYSTEM_PATH_1_0",
            "GST_PLUGIN_SYSTEM_PATH_0_10",
            "QT_PLUGIN_PATH",
            "QML2_IMPORT_PATH",
            "PYTHONPATH",
            "PERLLIB",
            "LD_LIBRARY_PATH",
        ] {
            if let Some(val) = env.get(key).cloned() {
                let parts: Vec<&str> = val.split(':').collect();
                if parts.iter().any(|p| is_in_appdir(p)) {
                    let filtered: Vec<&str> = parts
                        .into_iter()
                        .filter(|p| !p.is_empty() && !is_in_appdir(p))
                        .collect();
                    if filtered.is_empty() {
                        env.remove(key);
                    } else {
                        env.insert(key.to_string(), filtered.join(":"));
                    }
                }
            }
        }

        env.retain(|_, v| !is_in_appdir(v));
    }

    env
}

#[allow(dead_code)]
pub fn clean_env() -> HashMap<String, String> {
    clean_env_from(std::env::vars().collect())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_env_strips_appimage_pollution_and_preserves_host_vars() {
        let appdir = "/tmp/.mount_TadokuXYZ";
        let input: HashMap<String, String> = [
            ("APPDIR", appdir),
            ("APPIMAGE", "/home/user/Tadoku.AppImage"),
            ("APPIMAGE_GTK_THEME", "Breeze:dark"),
            ("ARGV0", "/home/user/Tadoku.AppImage"),
            ("OWD", "/home/user"),
            ("DESKTOP_STARTUP_ID", "startup-123"),
            ("XDG_ACTIVATION_TOKEN", "token-456"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_TadokuXYZ/usr/lib:/usr/lib"),
            ("LD_PRELOAD", "/usr/lib/libwayland-client.so.0"),
            ("GDK_BACKEND", "x11"),
            ("GTK_THEME", "Adwaita:dark"),
            ("GTK_DATA_PREFIX", "/tmp/.mount_TadokuXYZ"),
            ("GTK_EXE_PREFIX", "/tmp/.mount_TadokuXYZ/usr"),
            ("GTK_IM_MODULE_FILE", "/tmp/.mount_TadokuXYZ/usr/lib/gtk-3.0/immodules.cache"),
            ("GDK_PIXBUF_MODULE_FILE", "/tmp/.mount_TadokuXYZ/usr/lib/gdk-pixbuf-2.0/loaders.cache"),
            ("GST_REGISTRY_REUSE_PLUGIN_SCANNER", "no"),
            ("GST_PLUGIN_SCANNER_1_0", "/tmp/.mount_TadokuXYZ/usr/lib/gstreamer-1.0/gst-plugin-scanner"),
            ("GST_PTP_HELPER_1_0", "/tmp/.mount_TadokuXYZ/usr/lib/gstreamer-1.0/gst-ptp-helper"),
            ("GST_PLUGIN_SCANNER_0_10", "/tmp/.mount_TadokuXYZ/usr/lib/gstreamer-0.10/gst-plugin-scanner"),
            ("GST_PTP_HELPER_0_10", "/tmp/.mount_TadokuXYZ/usr/lib/gstreamer-0.10/gst-ptp-helper"),
            ("XDG_DATA_DIRS", "/tmp/.mount_TadokuXYZ/usr/share:/usr/local/share:/usr/share"),
            ("GI_TYPELIB_PATH", "/tmp/.mount_TadokuXYZ/usr/lib/girepository-1.0"),
            ("PATH", "/tmp/.mount_TadokuXYZ/usr/bin:/usr/local/bin:/usr/bin"),
            ("WAYLAND_DISPLAY", "wayland-1"),
            ("DISPLAY", ":0"),
            ("HOME", "/home/user"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();

        let cleaned = clean_env_from(input);

        for removed in [
            "APPDIR",
            "APPIMAGE",
            "APPIMAGE_GTK_THEME",
            "ARGV0",
            "OWD",
            "DESKTOP_STARTUP_ID",
            "XDG_ACTIVATION_TOKEN",
            "LD_LIBRARY_PATH",
            "LD_PRELOAD",
            "GDK_BACKEND",
            "GTK_THEME",
            "GTK_DATA_PREFIX",
            "GTK_EXE_PREFIX",
            "GTK_IM_MODULE_FILE",
            "GDK_PIXBUF_MODULE_FILE",
            "GST_REGISTRY_REUSE_PLUGIN_SCANNER",
            "GST_PLUGIN_SCANNER_1_0",
            "GST_PTP_HELPER_1_0",
            "GST_PLUGIN_SCANNER_0_10",
            "GST_PTP_HELPER_0_10",
            "GI_TYPELIB_PATH",
        ] {
            assert!(!cleaned.contains_key(removed), "expected {removed} to be removed");
        }

        assert_eq!(
            cleaned.get("XDG_DATA_DIRS").map(String::as_str),
            Some("/usr/local/share:/usr/share")
        );
        assert_eq!(
            cleaned.get("PATH").map(String::as_str),
            Some("/usr/local/bin:/usr/bin")
        );
        assert_eq!(cleaned.get("WAYLAND_DISPLAY").map(String::as_str), Some("wayland-1"));
        assert_eq!(cleaned.get("DISPLAY").map(String::as_str), Some(":0"));
        assert_eq!(cleaned.get("HOME").map(String::as_str), Some("/home/user"));
    }

    #[test]
    fn clean_env_preserves_user_env_outside_appimage() {
        let input: HashMap<String, String> = [
            ("LD_PRELOAD", "/usr/lib/libgamemodeauto.so.0"),
            ("GDK_BACKEND", "wayland"),
            ("GTK_THEME", "Adwaita:dark"),
            ("WAYLAND_DISPLAY", "wayland-1"),
            ("LD_LIBRARY_PATH", "/opt/custom/lib"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();

        let cleaned = clean_env_from(input);

        assert_eq!(
            cleaned.get("LD_PRELOAD").map(String::as_str),
            Some("/usr/lib/libgamemodeauto.so.0")
        );
        assert_eq!(cleaned.get("GDK_BACKEND").map(String::as_str), Some("wayland"));
        assert_eq!(cleaned.get("GTK_THEME").map(String::as_str), Some("Adwaita:dark"));
        assert_eq!(cleaned.get("WAYLAND_DISPLAY").map(String::as_str), Some("wayland-1"));
        assert!(!cleaned.contains_key("LD_LIBRARY_PATH"));
    }
}
