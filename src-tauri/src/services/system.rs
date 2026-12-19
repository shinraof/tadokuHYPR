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
    fn is_wine_host_binary(name_lower: &str) -> bool {
        matches!(
            name_lower,
            "wine" | "wine64" | "wine-preloader" | "wine64-preloader"
        ) || name_lower.contains("preloader")
    }

    #[cfg(not(windows))]
    fn is_wine_system_daemon(name_lower: &str) -> bool {
        matches!(
            name_lower,
            "wineserver"
                | "wineboot"
                | "wineboot.exe"
                | "services.exe"
                | "explorer.exe"
                | "winedevice.exe"
                | "plugplay.exe"
                | "rpcss.exe"
                | "tabtip.exe"
                | "svchost.exe"
                | "conhost.exe"
                | "start.exe"
                | "mscorsvw.exe"
                | "rundll32.exe"
                | "winecfg.exe"
                | "regedit.exe"
        )
    }

    #[cfg(not(windows))]
    fn is_python_launcher_wrapper(
        exe_lower: &str,
        proc_lower: &str,
        cmd_lower: &str,
        is_wine_context: bool,
    ) -> bool {
        if !(exe_lower.starts_with("python") || proc_lower.starts_with("python")) {
            return false;
        }
        is_wine_context
            || cmd_lower.contains("umu-run")
            || cmd_lower.contains("umu_run")
            || cmd_lower.contains("umu-launcher")
            || cmd_lower.contains("/proton")
            || cmd_lower.contains("waitforexitandrun")
            || cmd_lower.contains("steam-runtime")
            || cmd_lower.contains(".exe")
    }

    #[cfg(not(windows))]
    fn is_non_wine_wrapper(
        exe_lower: &str,
        proc_lower: &str,
        cmd_lower: &str,
        is_wine_context: bool,
    ) -> bool {
        let is_exact_wrapper = |s: &str| {
            matches!(
                s,
                "sh" | "bash"
                    | "zsh"
                    | "dash"
                    | "gamemoderun"
                    | "mangohud"
                    | "env"
                    | "bwrap"
                    | "flatpak"
                    | "umu-run"
                    | "proton"
                    | "pressure-vessel-wrap"
                    | "pressure-vessel-adverb"
                    | "pv-adverb"
                    | "srt-bwrap"
                    | "firejail"
                    | "gamescope"
                    | "gamescopereaper"
                    | "reaper"
                    | "steam-runtime-launch-client"
            ) || s.starts_with("pressure-vessel")
        };

        is_exact_wrapper(exe_lower)
            || is_exact_wrapper(proc_lower)
            || Self::is_python_launcher_wrapper(exe_lower, proc_lower, cmd_lower, is_wine_context)
    }

    #[cfg(not(windows))]
    fn is_texthooker_process(name_lower: &str) -> bool {
        name_lower.contains("textractor")
            || name_lower.contains("lunatranslator")
            || name_lower.contains("ithvnr")
    }

    #[cfg(not(windows))]
    fn is_safe_game_dir(dir: &str) -> bool {
        let trimmed = dir.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return false;
        }
        if matches!(
            trimmed,
            "/" | "/bin"
                | "/sbin"
                | "/usr"
                | "/usr/bin"
                | "/usr/sbin"
                | "/usr/local"
                | "/usr/local/bin"
                | "/opt"
                | "/tmp"
                | "/var"
                | "/var/tmp"
                | "/home"
        ) {
            return false;
        }
        if let Ok(home) = std::env::var("HOME") {
            let home_trimmed = home.trim().trim_end_matches('/');
            if !home_trimmed.is_empty() && trimmed == home_trimmed {
                return false;
            }
        }
        trimmed.split('/').filter(|seg| !seg.is_empty()).count() >= 2
    }

    #[cfg(not(windows))]
    fn exe_is_inside_dir(exe_path_str: &str, dir: &str, dir_canon: Option<&str>) -> bool {
        let exe_trimmed = exe_path_str.trim();
        if exe_trimmed.is_empty() {
            return false;
        }
        for candidate in [Some(dir), dir_canon].into_iter().flatten() {
            let base = candidate.trim().trim_end_matches('/');
            if base.is_empty() {
                continue;
            }
            let prefix = format!("{}/", base);
            if exe_trimmed.starts_with(&prefix) {
                return true;
            }
        }
        false
    }

    #[cfg(all(test, not(windows)))]
    fn is_wrapper_process(
        exe_name: &str,
        process_name: &str,
        cmd: &str,
        is_wine_context: bool,
    ) -> bool {
        let exe_l = exe_name.to_ascii_lowercase();
        let proc_l = process_name.to_ascii_lowercase();
        let cmd_l = cmd.replace('\\', "/").to_ascii_lowercase();

        if Self::is_non_wine_wrapper(&exe_l, &proc_l, &cmd_l, is_wine_context)
            || Self::is_wine_system_daemon(&exe_l)
            || Self::is_wine_system_daemon(&proc_l)
        {
            return true;
        }

        // On modern Wine/Proton (9+/10+/WoW64), running Windows games have exe = wine/wine64
        // while comm is renamed to the .exe name; only treat wine/wine64 as a wrapper when
        // comm is also wine/wine64.
        Self::is_wine_host_binary(&exe_l) && matches!(proc_l.as_str(), "wine" | "wine64")
    }

    #[cfg(not(windows))]
    fn utf8_prefix_bytes(s: &str, max_bytes: usize) -> &str {
        if s.len() <= max_bytes {
            return s;
        }
        let mut end = max_bytes;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        &s[..end]
    }

    #[cfg(not(windows))]
    fn matches_basename(
        target_basename: &str,
        comm_prefix_15: &str,
        cmd_lower: &str,
        exe_lower: &str,
        proc_lower: &str,
    ) -> bool {
        if target_basename.is_empty() {
            return false;
        }
        cmd_lower.contains(target_basename)
            || exe_lower == target_basename
            || proc_lower == target_basename
            || (target_basename.len() > 15
                && !comm_prefix_15.is_empty()
                && proc_lower == comm_prefix_15)
    }

    #[cfg(not(windows))]
    fn build_needles_lower(process_file_path: &str) -> (Vec<String>, Option<String>, String) {
        let normalized_needle = Self::normalize_wine_path(process_file_path);
        let mut needles_lower = Vec::new();
        let mut push_unique = |s: String| {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                let lower = trimmed.replace('\\', "/").to_lowercase();
                if !needles_lower.contains(&lower) {
                    needles_lower.push(lower);
                }
            }
        };

        push_unique(process_file_path.to_string());
        push_unique(normalized_needle.clone());
        if let Ok(canon) = std::fs::canonicalize(&normalized_needle) {
            if let Some(canon_str) = canon.to_str() {
                push_unique(canon_str.to_string());
            }
        }

        let target_basename_lower = std::path::Path::new(&normalized_needle)
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_lowercase());
        let comm_prefix_15 = target_basename_lower
            .as_deref()
            .map(|b| Self::utf8_prefix_bytes(b, 15).to_string())
            .unwrap_or_default();

        (needles_lower, target_basename_lower, comm_prefix_15)
    }

    #[cfg(not(windows))]
    fn prefix_paths_match(expected: &str, expected_canon: Option<&str>, actual: &str) -> bool {
        let act = actual.trim().trim_end_matches('/');
        if act.is_empty() {
            return false;
        }
        let act_base = act.strip_suffix("/pfx").unwrap_or(act);

        for candidate in [Some(expected), expected_canon].into_iter().flatten() {
            let exp = candidate.trim().trim_end_matches('/');
            if exp.is_empty() {
                continue;
            }
            let exp_base = exp.strip_suffix("/pfx").unwrap_or(exp);
            if act == exp || act_base == exp_base {
                return true;
            }
        }
        false
    }

    #[cfg(target_os = "linux")]
    fn read_proc_prefix_candidates(pid: Pid) -> Vec<String> {
        let environ_path = format!("/proc/{}/environ", pid.as_u32());
        let Ok(bytes) = std::fs::read(environ_path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in bytes.split(|b| *b == 0) {
            let val = entry
                .strip_prefix(b"WINEPREFIX=")
                .or_else(|| entry.strip_prefix(b"STEAM_COMPAT_DATA_PATH="));
            if let Some(raw) = val {
                let s = String::from_utf8_lossy(raw)
                    .trim_end_matches('/')
                    .to_string();
                if !s.is_empty() && !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        out
    }

    #[cfg(all(not(windows), not(target_os = "linux")))]
    fn read_proc_prefix_candidates(_pid: Pid) -> Vec<String> {
        Vec::new()
    }

    #[cfg(not(windows))]
    fn cmd_first_arg_lower(cmd_args: &[String]) -> String {
        cmd_args
            .first()
            .map(|arg| {
                let norm = arg.replace('\\', "/");
                norm.rsplit('/')
                    .next()
                    .unwrap_or(&norm)
                    .to_ascii_lowercase()
            })
            .unwrap_or_default()
    }

    #[cfg(not(windows))]
    #[allow(clippy::too_many_arguments)]
    fn score_process_fields(
        exe_path_str: &str,
        exe_name: &str,
        process_name: &str,
        cmd_args: &[String],
        needles_lower: &[String],
        target_basename_lower: Option<&str>,
        comm_prefix_15: &str,
        prefix_matches: bool,
    ) -> Option<ProcessMatchQuality> {
        let exe_lower = exe_name.to_lowercase();
        let proc_lower = process_name.to_lowercase();
        let first_arg_lower = Self::cmd_first_arg_lower(cmd_args);
        let cmd_lower = cmd_args.join(" ").replace('\\', "/").to_lowercase();

        if Self::is_wine_system_daemon(&proc_lower)
            || Self::is_wine_system_daemon(&exe_lower)
            || Self::is_wine_system_daemon(&first_arg_lower)
        {
            return None;
        }

        if Self::is_non_wine_wrapper(&exe_lower, &proc_lower, &cmd_lower, prefix_matches) {
            return None;
        }

        let exe_path_lower = exe_path_str.replace('\\', "/").to_lowercase();
        if !exe_path_lower.is_empty() && needles_lower.iter().any(|n| exe_path_lower == *n) {
            return Some(ProcessMatchQuality::ExactExe);
        }

        let cmd_matches_full = needles_lower
            .iter()
            .any(|n| !n.is_empty() && cmd_lower.contains(n.as_str()));
        let basename_matches = target_basename_lower
            .map(|b| Self::matches_basename(b, comm_prefix_15, &cmd_lower, &exe_lower, &proc_lower))
            .unwrap_or(false);

        let is_wine_host = Self::is_wine_host_binary(&exe_lower);
        let is_transient_wine_cmd = is_wine_host
            && matches!(proc_lower.as_str(), "wine" | "wine64")
            && matches!(first_arg_lower.as_str(), "wine" | "wine64");

        if is_wine_host
            && !is_transient_wine_cmd
            && (cmd_matches_full || (prefix_matches && basename_matches))
        {
            return Some(ProcessMatchQuality::WineGameProcess);
        }

        if !is_wine_host && cmd_matches_full {
            return Some(ProcessMatchQuality::CmdFuzzy);
        }

        if prefix_matches && basename_matches && !is_transient_wine_cmd {
            return Some(ProcessMatchQuality::PrefixBasename);
        }

        if is_wine_host && !is_transient_wine_cmd && basename_matches {
            return Some(ProcessMatchQuality::WineBasename);
        }

        if is_transient_wine_cmd && (cmd_matches_full || basename_matches) {
            return Some(ProcessMatchQuality::WineLauncherCmd);
        }

        None
    }

    #[cfg(not(windows))]
    fn score_process(
        process: &sysinfo::Process,
        needles_lower: &[String],
        target_basename_lower: Option<&str>,
        comm_prefix_15: &str,
        prefix_matches: bool,
    ) -> Option<ProcessMatchQuality> {
        let exe_path_str = process.exe().and_then(|p| p.to_str()).unwrap_or("");
        let exe_name = process
            .exe()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("");
        let process_name = process.name().to_str().unwrap_or("");
        let cmd_args: Vec<String> = process
            .cmd()
            .iter()
            .filter_map(|s| s.to_str())
            .map(|s| s.to_string())
            .collect();

        Self::score_process_fields(
            exe_path_str,
            exe_name,
            process_name,
            &cmd_args,
            needles_lower,
            target_basename_lower,
            comm_prefix_15,
            prefix_matches,
        )
    }

    #[cfg(not(windows))]
    fn is_descendant_of(system: &System, mut pid: Pid, ancestor: Pid) -> bool {
        for _ in 0..16 {
            let Some(proc_info) = system.process(pid) else {
                return false;
            };
            let Some(parent) = proc_info.parent() else {
                return false;
            };
            if parent == ancestor {
                return true;
            }
            if parent == pid {
                return false;
            }
            pid = parent;
        }
        false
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
            let self_pid = std::process::id();
            let (needles_lower, target_basename_lower, comm_prefix_15) =
                Self::build_needles_lower(process_file_path);
            let expected_prefix_norm = expected_wineprefix
                .map(|p| p.trim().trim_end_matches('/').to_string())
                .filter(|p| !p.is_empty());
            let expected_prefix_canon = expected_prefix_norm.as_deref().and_then(|p| {
                std::fs::canonicalize(p)
                    .ok()
                    .and_then(|c| c.to_str().map(|s| s.trim_end_matches('/').to_string()))
            });

            s.processes()
                .values()
                .filter(|p| p.pid().as_u32() != self_pid)
                .filter_map(|process| {
                    let prefix_matches = match expected_prefix_norm.as_deref() {
                        Some(expected) => Self::read_proc_prefix_candidates(process.pid())
                            .iter()
                            .any(|actual| {
                                Self::prefix_paths_match(
                                    expected,
                                    expected_prefix_canon.as_deref(),
                                    actual,
                                )
                            }),
                        None => false,
                    };
                    let quality = Self::score_process(
                        process,
                        &needles_lower,
                        target_basename_lower.as_deref(),
                        &comm_prefix_15,
                        prefix_matches,
                    )?;
                    Some(((prefix_matches, quality), process.pid()))
                })
                .max()
                .map(|(_, pid)| pid)
        }
    }

    /// Fallback discovery when a stub launcher or Wine/Proton process does not match
    /// `process_file_path` directly: prefers non-wrapper/non-daemon descendants of
    /// `launcher_pid`, then any non-transient `.exe` Wine process in `expected_wineprefix`,
    /// then (in native mode only) a non-wrapper process whose executable lives inside `expected_game_dir`.
    pub fn find_fallback_game_pid(
        launcher_pid: Option<u32>,
        expected_wineprefix: Option<&str>,
        expected_game_dir: Option<&str>,
    ) -> Option<Pid> {
        #[cfg(windows)]
        {
            let _ = (launcher_pid, expected_wineprefix, expected_game_dir);
            None
        }

        #[cfg(not(windows))]
        {
            let s = System::new_with_specifics(
                RefreshKind::nothing().with_processes(ProcessRefreshKind::everything()),
            );
            let self_pid = std::process::id();
            let expected_prefix_norm = expected_wineprefix
                .map(|p| p.trim().trim_end_matches('/').to_string())
                .filter(|p| !p.is_empty());
            let is_wine_context = expected_prefix_norm.is_some();
            let expected_prefix_canon = expected_prefix_norm.as_deref().and_then(|p| {
                std::fs::canonicalize(p)
                    .ok()
                    .and_then(|c| c.to_str().map(|s| s.trim_end_matches('/').to_string()))
            });
            let safe_game_dir = if is_wine_context {
                None
            } else {
                expected_game_dir
                    .map(|d| d.trim().trim_end_matches('/').to_string())
                    .filter(|d| Self::is_safe_game_dir(d))
            };
            let safe_game_dir_canon = safe_game_dir.as_deref().and_then(|d| {
                std::fs::canonicalize(d)
                    .ok()
                    .and_then(|c| c.to_str().map(|s| s.trim_end_matches('/').to_string()))
            });
            let launcher_pid_t = launcher_pid.map(Pid::from_u32);

            let mut best_descendant: Option<((bool, bool, bool, bool), Pid)> = None;
            let mut best_prefix_exe: Option<Pid> = None;
            let mut best_game_dir_pid: Option<Pid> = None;

            for process in s.processes().values() {
                let pid = process.pid();
                let pid_u32 = pid.as_u32();
                if pid_u32 == self_pid || launcher_pid == Some(pid_u32) {
                    continue;
                }

                let exe_path_str = process.exe().and_then(|p| p.to_str()).unwrap_or("");
                let exe_name = process
                    .exe()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("");
                let exe_lower = exe_name.to_lowercase();
                let proc_lower = process.name().to_str().unwrap_or("").to_lowercase();
                let cmd_args: Vec<String> = process
                    .cmd()
                    .iter()
                    .filter_map(|arg| arg.to_str())
                    .map(|arg| arg.to_string())
                    .collect();
                let first_arg_lower = Self::cmd_first_arg_lower(&cmd_args);
                let cmd_lower = cmd_args.join(" ").replace('\\', "/").to_lowercase();

                if Self::is_non_wine_wrapper(&exe_lower, &proc_lower, &cmd_lower, is_wine_context)
                    || Self::is_wine_system_daemon(&proc_lower)
                    || Self::is_wine_system_daemon(&exe_lower)
                    || Self::is_wine_system_daemon(&first_arg_lower)
                    || Self::is_texthooker_process(&proc_lower)
                    || Self::is_texthooker_process(&cmd_lower)
                {
                    continue;
                }

                let is_wine_host = Self::is_wine_host_binary(&exe_lower);
                let is_transient_wine_cmd = is_wine_host
                    && matches!(proc_lower.as_str(), "wine" | "wine64")
                    && matches!(first_arg_lower.as_str(), "wine" | "wine64");
                if is_transient_wine_cmd {
                    continue;
                }

                let prefix_matches = match expected_prefix_norm.as_deref() {
                    Some(expected) => Self::read_proc_prefix_candidates(pid)
                        .iter()
                        .any(|actual| {
                            Self::prefix_paths_match(
                                expected,
                                expected_prefix_canon.as_deref(),
                                actual,
                            )
                        }),
                    None => false,
                };

                let in_game_dir = safe_game_dir
                    .as_deref()
                    .map(|d| Self::exe_is_inside_dir(exe_path_str, d, safe_game_dir_canon.as_deref()))
                    .unwrap_or(false);

                let has_exe_hint = proc_lower.ends_with(".exe")
                    || first_arg_lower.ends_with(".exe")
                    || cmd_lower.contains(".exe");

                if let Some(lpid) = launcher_pid_t {
                    if Self::is_descendant_of(&s, pid, lpid) {
                        let score = (has_exe_hint, prefix_matches, is_wine_host, in_game_dir);
                        if best_descendant
                            .map(|(best_s, _)| score > best_s)
                            .unwrap_or(true)
                        {
                            best_descendant = Some((score, pid));
                        }
                    }
                }

                if prefix_matches
                    && is_wine_host
                    && (proc_lower.ends_with(".exe") || first_arg_lower.ends_with(".exe"))
                    && best_prefix_exe.is_none()
                {
                    best_prefix_exe = Some(pid);
                }

                if !is_wine_context && in_game_dir && best_game_dir_pid.is_none() {
                    best_game_dir_pid = Some(pid);
                }
            }

            best_descendant
                .map(|(_, pid)| pid)
                .or(best_prefix_exe)
                .or(best_game_dir_pid)
        }
    }

    pub fn is_pid_wrapper(pid: u32, is_wine_context: bool) -> bool {
        #[cfg(windows)]
        {
            let _ = (pid, is_wine_context);
            false
        }

        #[cfg(not(windows))]
        {
            use sysinfo::ProcessesToUpdate;

            let target = Pid::from_u32(pid);
            let mut s = System::new_with_specifics(
                RefreshKind::nothing().with_processes(ProcessRefreshKind::everything()),
            );
            s.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[target]),
                true,
                ProcessRefreshKind::everything(),
            );
            let Some(process) = s.process(target) else {
                return false;
            };

            let exe_lower = process
                .exe()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_lowercase();
            let proc_lower = process.name().to_str().unwrap_or("").to_lowercase();
            let cmd_args: Vec<String> = process
                .cmd()
                .iter()
                .filter_map(|arg| arg.to_str())
                .map(|arg| arg.to_string())
                .collect();
            let first_arg_lower = Self::cmd_first_arg_lower(&cmd_args);
            let cmd_lower = cmd_args.join(" ").replace('\\', "/").to_lowercase();

            Self::is_non_wine_wrapper(&exe_lower, &proc_lower, &cmd_lower, is_wine_context)
                || Self::is_wine_system_daemon(&proc_lower)
                || Self::is_wine_system_daemon(&exe_lower)
                || Self::is_wine_system_daemon(&first_arg_lower)
                || (Self::is_wine_host_binary(&exe_lower)
                    && matches!(proc_lower.as_str(), "wine" | "wine64"))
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
    /// Transient outer `wine /path/game.exe` launcher invocation before game process rename.
    WineLauncherCmd,
    /// Non-transient Wine/Proton host process matching the target basename (or 15-byte comm).
    WineBasename,
    /// Non-wrapper executable running inside matching WINEPREFIX containing target basename.
    PrefixBasename,
    /// Generic non-Wine process whose command line contains the game path.
    CmdFuzzy,
    /// Modern Wine/Proton game process (exe = wine/wine64/preloader, comm = game.exe).
    WineGameProcess,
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

        assert!(SystemService::is_wrapper_process("umu-run", "umu-run", "umu-run game.exe", true));
        assert!(SystemService::is_wrapper_process(
            "pressure-vessel-wrap",
            "pv",
            "pressure-vessel-wrap",
            true
        ));
        assert!(SystemService::is_wrapper_process(
            "python3.12",
            "python3",
            "python3 /usr/bin/umu-run /mnt/games/VN/game.exe",
            false
        ));
        assert!(SystemService::is_wrapper_process(
            "python3.12",
            "python3",
            "python3 /mnt/games/MyVN/MyVN.py",
            true
        ));
        assert!(SystemService::is_wrapper_process("gamescope", "gamescope", "gamescope", false));
        assert!(SystemService::is_wrapper_process("firejail", "firejail", "firejail", false));
        assert!(SystemService::is_wrapper_process(
            "services.exe",
            "services.exe",
            "services.exe",
            true
        ));
        assert!(SystemService::is_wrapper_process("wine", "wine", "wine game.exe", true));
        assert!(SystemService::is_wrapper_process(
            "wine",
            "services.exe",
            "services.exe",
            true
        ));

        assert!(!SystemService::is_wrapper_process(
            "python",
            "python",
            "/mnt/games/MyVN/lib/py3-linux-x86_64/python /mnt/games/MyVN/MyVN.py",
            false
        ));
        assert!(!SystemService::is_wrapper_process(
            "wine64-preloader",
            "game.exe",
            r"Z:\mnt\games\VN\game.exe",
            true
        ));
        assert!(!SystemService::is_wrapper_process(
            "wine",
            "SiglusEngine.ex",
            r"Z:\mnt\games\VN\SiglusEngine.exe",
            true
        ));
        assert!(!SystemService::is_wrapper_process(
            "wine64",
            "game.exe",
            r"Z:\mnt\games\VN\game.exe",
            true
        ));
        assert!(!SystemService::is_wrapper_process(
            "siglusengine.exe",
            "siglusengine.exe",
            "siglusengine.exe",
            false
        ));
    }

    #[cfg(not(windows))]
    #[test]
    fn matches_modern_wine_and_truncated_comm_and_ranks_above_transient_wine() {
        let (needles, basename, comm15) =
            SystemService::build_needles_lower("/mnt/games/VN/SiglusEngine.exe");
        assert_eq!(basename.as_deref(), Some("siglusengine.exe"));
        assert_eq!(comm15, "siglusengine.ex");

        let running_game = SystemService::score_process_fields(
            "/opt/proton-cachyos/files/bin/wine",
            "wine",
            "SiglusEngine.ex",
            &[r"Z:\mnt\games\VN\SiglusEngine.exe".to_string()],
            &needles,
            basename.as_deref(),
            &comm15,
            true,
        );
        assert_eq!(running_game, Some(ProcessMatchQuality::WineGameProcess));

        let transient_outer = SystemService::score_process_fields(
            "/opt/proton-cachyos/files/bin/wine",
            "wine",
            "wine",
            &[
                "wine".to_string(),
                "/mnt/games/VN/SiglusEngine.exe".to_string(),
            ],
            &needles,
            basename.as_deref(),
            &comm15,
            true,
        );
        assert_eq!(transient_outer, Some(ProcessMatchQuality::WineLauncherCmd));
        assert!(running_game > transient_outer);

        let basename_only_wine = SystemService::score_process_fields(
            "/opt/proton-cachyos/files/bin/wine",
            "wine",
            "SiglusEngine.ex",
            &["SiglusEngine.exe".to_string()],
            &needles,
            basename.as_deref(),
            &comm15,
            false,
        );
        assert_eq!(basename_only_wine, Some(ProcessMatchQuality::WineBasename));
    }

    #[cfg(not(windows))]
    #[test]
    fn rejects_wine_daemons_and_non_wine_wrappers() {
        let (needles, basename, comm15) =
            SystemService::build_needles_lower("/mnt/games/VN/game.exe");

        for daemon in ["services.exe", "winedevice.exe", "explorer.exe", "tabtip.exe", "wineboot.exe"]
        {
            assert_eq!(
                SystemService::score_process_fields(
                    "/opt/proton/files/bin/wine",
                    "wine",
                    daemon,
                    &[daemon.to_string(), "/mnt/games/VN/game.exe".to_string()],
                    &needles,
                    basename.as_deref(),
                    &comm15,
                    true,
                ),
                None,
                "expected daemon '{}' to be rejected",
                daemon
            );
        }

        for wrapper in [
            "umu-run",
            "python3",
            "pressure-vessel-wrap",
            "gamescope",
            "firejail",
        ] {
            assert_eq!(
                SystemService::score_process_fields(
                    &format!("/usr/bin/{}", wrapper),
                    wrapper,
                    wrapper,
                    &[wrapper.to_string(), "/mnt/games/VN/game.exe".to_string()],
                    &needles,
                    basename.as_deref(),
                    &comm15,
                    true,
                ),
                None,
                "expected wrapper '{}' to be rejected",
                wrapper
            );
        }

        assert_eq!(
            SystemService::score_process_fields(
                "/usr/bin/python3",
                "python3",
                "python3",
                &[
                    "python3".to_string(),
                    "/usr/bin/umu-run".to_string(),
                    "/mnt/games/VN/game.exe".to_string(),
                ],
                &needles,
                basename.as_deref(),
                &comm15,
                false,
            ),
            None
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn matches_native_renpy_python_game_processes() {
        let (exe_needles, exe_basename, exe_comm15) =
            SystemService::build_needles_lower("/mnt/games/MyVN/lib/py3-linux-x86_64/python");
        let exact = SystemService::score_process_fields(
            "/mnt/games/MyVN/lib/py3-linux-x86_64/python",
            "python",
            "python",
            &[
                "/mnt/games/MyVN/lib/py3-linux-x86_64/python".to_string(),
                "/mnt/games/MyVN/MyVN.py".to_string(),
            ],
            &exe_needles,
            exe_basename.as_deref(),
            &exe_comm15,
            false,
        );
        assert_eq!(exact, Some(ProcessMatchQuality::ExactExe));

        let (script_needles, script_basename, script_comm15) =
            SystemService::build_needles_lower("/mnt/games/MyVN/MyVN.py");
        let fuzzy = SystemService::score_process_fields(
            "/mnt/games/MyVN/lib/py3-linux-x86_64/python",
            "python",
            "python",
            &[
                "/mnt/games/MyVN/lib/py3-linux-x86_64/python".to_string(),
                "/mnt/games/MyVN/MyVN.py".to_string(),
            ],
            &script_needles,
            script_basename.as_deref(),
            &script_comm15,
            false,
        );
        assert_eq!(fuzzy, Some(ProcessMatchQuality::CmdFuzzy));
    }

    #[cfg(not(windows))]
    #[test]
    fn validates_safe_game_dir_and_exe_containment() {
        for unsafe_dir in ["/", "/usr/bin", "/tmp", "/home", "/mnt", ""] {
            assert!(
                !SystemService::is_safe_game_dir(unsafe_dir),
                "expected '{unsafe_dir}' to be rejected"
            );
        }
        if let Ok(home) = std::env::var("HOME") {
            assert!(
                !SystemService::is_safe_game_dir(&home),
                "expected HOME '{home}' to be rejected"
            );
        }
        assert!(SystemService::is_safe_game_dir("/mnt/games/MyVN"));
        assert!(SystemService::is_safe_game_dir("/home/user/Games/MyVN/"));

        assert!(SystemService::exe_is_inside_dir(
            "/mnt/games/MyVN/lib/py3-linux-x86_64/MyVN",
            "/mnt/games/MyVN",
            None
        ));
        assert!(!SystemService::exe_is_inside_dir(
            "/mnt/games/MyVN2/game",
            "/mnt/games/MyVN",
            None
        ));
    }

    #[cfg(not(windows))]
    #[test]
    fn matches_prefix_exact_pfx_and_trailing_slashes() {
        assert!(SystemService::prefix_paths_match(
            "/home/user/prefixes/vn1",
            None,
            "/home/user/prefixes/vn1"
        ));
        assert!(SystemService::prefix_paths_match(
            "/home/user/prefixes/vn1/",
            None,
            "/home/user/prefixes/vn1/pfx"
        ));
        assert!(SystemService::prefix_paths_match(
            "/home/user/prefixes/vn1/pfx",
            None,
            "/home/user/prefixes/vn1"
        ));
        assert!(SystemService::prefix_paths_match(
            "/home/user/prefixes/link",
            Some("/mnt/data/prefixes/vn1"),
            "/mnt/data/prefixes/vn1/pfx/"
        ));
        assert!(!SystemService::prefix_paths_match(
            "/home/user/prefixes/vn1",
            None,
            "/home/user/prefixes/vn2"
        ));
    }

    #[cfg(not(windows))]
    #[test]
    fn matches_canonical_symlink_target_in_wine_cmdline() {
        let base = std::env::temp_dir().join(format!("tadoku-sys-test-{}", uuid::Uuid::new_v4()));
        let real_dir = base.join("real");
        let link_dir = base.join("link");
        std::fs::create_dir_all(&real_dir).unwrap();
        let real_exe = real_dir.join("game.exe");
        std::fs::write(&real_exe, b"").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();

        let link_exe = link_dir.join("game.exe");
        let (needles, basename, comm15) =
            SystemService::build_needles_lower(link_exe.to_str().unwrap());

        let wine_cmd = format!(r"Z:{}", real_exe.to_string_lossy().replace('/', r"\"));
        let quality = SystemService::score_process_fields(
            "/opt/proton/files/bin/wine",
            "wine",
            "game.exe",
            &[wine_cmd],
            &needles,
            basename.as_deref(),
            &comm15,
            true,
        );
        assert_eq!(quality, Some(ProcessMatchQuality::WineGameProcess));

        let _ = std::fs::remove_dir_all(&base);
    }
}
