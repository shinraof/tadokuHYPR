use crate::prelude::Result;
use log::debug;
use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, RefreshKind, System};

#[derive(Serialize)]
pub struct ActiveWindow {
    pub title: String,
    pub exe_path: String,
    pub icon: Option<String>,
}

pub struct SystemService;

impl SystemService {
    pub fn get_active_windows() -> Result<Vec<ActiveWindow>> {
        debug!("Getting active windows list");

        #[cfg(windows)]
        {
            use log::info;

            let open_windows = x_win::get_open_windows()
                .map_err(|_| anyhow::anyhow!("Error occurred while getting open windows"))?;

            debug!("Found {} active windows", open_windows.len());

            let active_windows: Vec<ActiveWindow> = open_windows
                .iter()
                .map(|window| {
                    debug!("Processing window: {} ({})", window.title, window.info.path);
                    ActiveWindow {
                        icon: x_win::get_window_icon(window).map(|i| i.data).ok(),
                        title: window.title.clone(),
                        exe_path: window.info.path.clone(),
                    }
                })
                .collect();

            info!(
                "Successfully retrieved {} active windows",
                active_windows.len()
            );
            Ok(active_windows)
        }

        #[cfg(not(windows))]
        {
            debug!("get_active_windows called on non-Windows platform, returning empty list");
            Ok(Vec::new())
        }
    }

    /// Normalizes a Windows-style path (as reported by WinAPI calls like
    /// QueryFullProcessImageNameW when running under Wine, e.g.
    /// "Z:\run\media\myhdd\mygame\game.exe") into the Unix-style path it
    /// actually corresponds to on disk (e.g. "/run/media/myhdd/mygame/game.exe").
    #[cfg(not(windows))]
    pub fn normalize_wine_path(path: &str) -> String {
        let bytes = path.as_bytes();
        let path_without_drive =
            if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                &path[2..]
            } else {
                path
            };
        path_without_drive.replace('\\', "/")
    }

    #[cfg(not(windows))]
    fn is_wrapper_process(exe_name: &str, process_name: &str) -> bool {
        let exe_l = exe_name.to_ascii_lowercase();
        let proc_l = process_name.to_ascii_lowercase();

        let is_exact_wrapper = |s: &str| {
            matches!(
                s,
                "wine"
                    | "wine64"
                    | "wineserver"
                    | "sh"
                    | "bash"
                    | "zsh"
                    | "dash"
                    | "gamemoderun"
                    | "mangohud"
                    | "env"
                    | "bwrap"
                    | "flatpak"
                    | "umu-run"
                    | "proton"
                    | "python"
                    | "python3"
                    | "pressure-vessel-wrap"
                    | "pressure-vessel-adverb"
                    | "pv-adverb"
                    | "srt-bwrap"
                    | "firejail"
                    | "gamescope"
                    | "gamescopereaper"
                    | "reaper"
                    | "steam-runtime-launch-client"
                    | "wineboot"
                    | "services.exe"
                    | "explorer.exe"
                    | "winedevice.exe"
                    | "plugplay.exe"
                    | "rpcss.exe"
                    | "tabtip.exe"
            ) || s.starts_with("python")
                || s.starts_with("pressure-vessel")
        };

        is_exact_wrapper(&exe_l) || is_exact_wrapper(&proc_l)
    }

    #[cfg(target_os = "linux")]
    fn read_proc_wineprefix(pid: Pid) -> Option<String> {
        let environ_path = format!("/proc/{}/environ", pid.as_u32());
        let bytes = std::fs::read(environ_path).ok()?;
        for entry in bytes.split(|b| *b == 0) {
            if let Some(val) = entry.strip_prefix(b"WINEPREFIX=") {
                let s = String::from_utf8_lossy(val)
                    .trim_end_matches('/')
                    .to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }

    #[cfg(all(not(windows), not(target_os = "linux")))]
    fn read_proc_wineprefix(_pid: Pid) -> Option<String> {
        None
    }

    #[cfg(not(windows))]
    fn score_process(
        process: &sysinfo::Process,
        raw_needle: &str,
        norm_needle: &str,
        needle_lower: &str,
        target_basename_lower: Option<&str>,
        prefix_matches: bool,
    ) -> Option<ProcessMatchQuality> {
        let exe_path_str = process.exe().and_then(|p| p.to_str()).unwrap_or("");
        let exe_name = process
            .exe()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("");
        let process_name = process.name().to_str().unwrap_or("");

        // Exact match on executable path (highest priority)
        if !exe_path_str.is_empty()
            && (exe_path_str == raw_needle
                || exe_path_str == norm_needle
                || exe_path_str.to_lowercase() == *needle_lower)
        {
            return Some(ProcessMatchQuality::ExactExe);
        }

        // Check command line arguments
        let normalized_cmd = process
            .cmd()
            .iter()
            .filter_map(|s| s.to_str())
            .collect::<Vec<&str>>()
            .join(" ")
            .replace('\\', "/");

        let cmd_lower = normalized_cmd.to_lowercase();
        let exe_lower = exe_name.to_lowercase();
        let proc_lower = process_name.to_lowercase();

        let is_preloader = exe_lower.contains("preloader")
            || proc_lower.contains("preloader")
            || exe_path_str.to_lowercase().contains("preloader");

        let is_wrapper = Self::is_wrapper_process(exe_name, process_name);

        if normalized_cmd.contains(norm_needle) || cmd_lower.contains(needle_lower) {
            if is_preloader {
                return Some(ProcessMatchQuality::WinePreloader);
            }

            if !is_wrapper {
                return Some(ProcessMatchQuality::CmdFuzzy);
            }
        }

        if prefix_matches && (!is_wrapper || is_preloader) {
            if let Some(basename) = target_basename_lower {
                if !basename.is_empty()
                    && (cmd_lower.contains(basename)
                        || exe_lower.contains(basename)
                        || proc_lower.contains(basename))
                {
                    return Some(ProcessMatchQuality::PrefixBasename);
                }
            }
        }

        None
    }

    pub fn get_pid_from_process_path_scoped(
        process_file_path: &str,
        expected_wineprefix: Option<&str>,
    ) -> Option<Pid> {
        if process_file_path.trim().is_empty() {
            return None;
        }

        let s = System::new_with_specifics(
            RefreshKind::nothing().with_processes(ProcessRefreshKind::everything()),
        );

        #[cfg(windows)]
        {
            let _ = expected_wineprefix;
            s.processes().values().find_map(|p| {
                let exe = p.exe()?.to_str()?;
                if exe.eq_ignore_ascii_case(process_file_path) {
                    Some(p.pid())
                } else {
                    None
                }
            })
        }

        #[cfg(not(windows))]
        {
            let normalized_needle = Self::normalize_wine_path(process_file_path);
            let needle_lower = normalized_needle.to_lowercase();
            let target_basename_lower = std::path::Path::new(&normalized_needle)
                .file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_lowercase());
            let expected_prefix_norm = expected_wineprefix
                .map(|p| p.trim().trim_end_matches('/').to_string())
                .filter(|p| !p.is_empty());

            s.processes()
                .values()
                .filter_map(|process| {
                    let prefix_matches = match (&expected_prefix_norm, Self::read_proc_wineprefix(process.pid())) {
                        (Some(expected), Some(actual)) => actual == *expected,
                        _ => false,
                    };
                    let quality = Self::score_process(
                        process,
                        process_file_path,
                        &normalized_needle,
                        &needle_lower,
                        target_basename_lower.as_deref(),
                        prefix_matches,
                    )?;
                    Some(((prefix_matches, quality), process.pid()))
                })
                .max()
                .map(|(_, pid)| pid)
        }
    }

    /// Gets the PID of a saved game's process file path
    pub fn get_pid_from_process_path(process_file_path: &str) -> Option<Pid> {
        Self::get_pid_from_process_path_scoped(process_file_path, None)
    }
}

#[cfg(not(windows))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ProcessMatchQuality {
    /// Non-wrapper executable running inside matching WINEPREFIX containing target basename.
    PrefixBasename,
    /// Generic process whose command line contains the game path.
    CmdFuzzy,
    /// Wine preloader process (wine64-preloader / wine-preloader) executing the game.
    WinePreloader,
    /// Direct exact match on process executable path.
    ExactExe,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn normalizes_wine_paths_and_filters_wrappers() {
        assert_eq!(
            SystemService::normalize_wine_path(r"Z:\home\deck\Games\VN\game.exe"),
            "/home/deck/Games/VN/game.exe"
        );
        assert_eq!(
            SystemService::normalize_wine_path(r"C:\Program Files\Key\siglus.exe"),
            "/Program Files/Key/siglus.exe"
        );

        assert!(SystemService::is_wrapper_process("umu-run", "umu-run"));
        assert!(SystemService::is_wrapper_process("pressure-vessel-wrap", "pv"));
        assert!(SystemService::is_wrapper_process("python3.12", "python3"));
        assert!(SystemService::is_wrapper_process("gamescope", "gamescope"));
        assert!(SystemService::is_wrapper_process("firejail", "firejail"));
        assert!(SystemService::is_wrapper_process("services.exe", "services.exe"));

        assert!(!SystemService::is_wrapper_process("wine64-preloader", "game.exe"));
        assert!(!SystemService::is_wrapper_process("siglusengine.exe", "siglusengine.exe"));
    }
}
