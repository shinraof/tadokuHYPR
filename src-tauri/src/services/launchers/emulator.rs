use crate::prelude::Result;
use crate::services::launchers::{
    format_command_line, parse_pre_launch_tokens, run_pre_launch_script,
    spawn_logged_process, split_args, LaunchCommandPreview, LaunchLogManager, LaunchOptions,
    LaunchedProcess,
};
use crate::services::runtime::{clean_env, command_available_on_path};
use crate::services::stores::games::{EmulatorPlatform, Game, Pc98Overrides};
use crate::services::stores::settings::Settings;
use anyhow::Context;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

const PC98_BIOS_FILES: &[&str] = &["font.bmp", "bios.rom", "itf.rom", "sound.rom"];
const PC98_FLOPPY_EXTS: &[&str] = &[
    "fdi", "hdm", "d88", "d98", "fdd", "flp", "xdf", "dup", "2hd", "tfd", "nfd",
];
const PC98_HDD_EXTS: &[&str] = &["hdi", "nhd", "thd", "hdd"];
const PC98_CD_EXTS: &[&str] = &["cue", "ccd", "iso", "mds", "chd"];

#[derive(Serialize, Debug, Clone)]
pub struct Pc98BiosStatus {
    pub resolved_system_dir: String,
    pub np2kai_dir: String,
    pub found_files: Vec<String>,
    pub missing_files: Vec<String>,
}

pub struct EmulatorLaunchPlan {
    pub argv: Vec<String>,
    pub emulator_exe: String,
    pub working_dir: PathBuf,
    pub env: HashMap<String, String>,
    pub display_env: Vec<(String, String)>,
    pub warnings: Vec<String>,
    pub graceful_shutdown: bool,
}

fn sanitize_game_id_for_path(game_id: &str) -> String {
    let cleaned: String = game_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "game".to_string()
    } else {
        cleaned
    }
}

pub fn resolve_pc98_system_dir(app_data_dir: &Path, configured_system_path: &str) -> PathBuf {
    let trimmed = configured_system_path.trim();
    if !trimmed.is_empty() {
        PathBuf::from(trimmed)
    } else {
        app_data_dir.join("emulators").join("pc98").join("system")
    }
}

fn dir_contains_case_insensitive(dir: &Path, target_name: &str) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(target_name)
        {
            return true;
        }
    }
    false
}

pub fn inspect_pc98_bios(
    app_handle: &AppHandle,
    configured_system_path: &str,
) -> Result<Pc98BiosStatus> {
    let app_data_dir = app_handle
        .path()
        .app_local_data_dir()
        .context("Failed to resolve app_local_data_dir")?;
    let system_dir = resolve_pc98_system_dir(&app_data_dir, configured_system_path);
    let np2kai_dir = system_dir.join("np2kai");

    let mut found_files = Vec::new();
    let mut missing_files = Vec::new();

    for name in PC98_BIOS_FILES {
        if dir_contains_case_insensitive(&np2kai_dir, name)
            || dir_contains_case_insensitive(&system_dir, name)
        {
            found_files.push((*name).to_string());
        } else {
            missing_files.push((*name).to_string());
        }
    }

    Ok(Pc98BiosStatus {
        resolved_system_dir: system_dir.to_string_lossy().into_owned(),
        np2kai_dir: np2kai_dir.to_string_lossy().into_owned(),
        found_files,
        missing_files,
    })
}

pub fn is_ps3_game_id(input: &str) -> bool {
    let bytes = input.trim().as_bytes();
    bytes.len() == 9
        && bytes[..4].iter().all(|b| b.is_ascii_uppercase())
        && bytes[4..].iter().all(|b| b.is_ascii_digit())
}

pub fn is_appimage_file(path: &Path) -> bool {
    if let Ok(mut file) = File::open(path) {
        let mut buf = [0u8; 16];
        if let Ok(n) = file.read(&mut buf) {
            if n >= 11 && &buf[0..4] == b"\x7fELF" {
                return &buf[8..11] == b"AI\x01" || &buf[8..11] == b"AI\x02";
            }
            return false;
        }
    }

    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("appimage"))
        .unwrap_or(false)
}

pub fn fuse_available_on_linux() -> bool {
    #[cfg(target_os = "linux")]
    {
        Path::new("/dev/fuse").exists()
            && (command_available_on_path("fusermount")
                || command_available_on_path("fusermount3"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

fn tokenize_emulator_executable(raw_path: &str) -> Vec<String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if Path::new(trimmed).exists() {
        return vec![trimmed.to_string()];
    }
    split_args(trimmed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pc98MediaKind {
    Floppy,
    Hdd,
    Cd,
    M3u,
    Cmd,
    Other,
}

fn classify_pc98_media(path: &Path) -> Pc98MediaKind {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "cmd" {
        Pc98MediaKind::Cmd
    } else if ext == "m3u" {
        Pc98MediaKind::M3u
    } else if PC98_FLOPPY_EXTS.contains(&ext.as_str()) {
        Pc98MediaKind::Floppy
    } else if PC98_HDD_EXTS.contains(&ext.as_str()) {
        Pc98MediaKind::Hdd
    } else if PC98_CD_EXTS.contains(&ext.as_str()) {
        Pc98MediaKind::Cd
    } else {
        Pc98MediaKind::Other
    }
}

fn strip_parenthesized_disk_tag(lower_trimmed: &str, open: char, close: char) -> Option<(String, String)> {
    if !lower_trimmed.ends_with(close) {
        return None;
    }
    let open_idx = lower_trimmed.rfind(open)?;
    let inside = lower_trimmed[open_idx + 1..lower_trimmed.len() - 1].trim();
    let base = lower_trimmed[..open_idx]
        .trim_end_matches(|c: char| c.is_whitespace() || c == '_' || c == '-')
        .to_string();
    if base.is_empty() || inside.is_empty() {
        return None;
    }

    if inside.chars().all(|c| c.is_ascii_digit()) {
        return Some((base, inside.to_string()));
    }

    for kw in ["disk", "disc", "fd"] {
        if let Some(rest) = inside.strip_prefix(kw) {
            let ord = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '_' || c == '-');
            if !ord.is_empty()
                && (ord.chars().all(|c| c.is_ascii_digit())
                    || (ord.len() == 1 && ord.chars().all(|c| c.is_ascii_alphabetic())))
            {
                return Some((base, ord.to_string()));
            }
        }
    }

    None
}

pub fn normalize_floppy_group_stem(stem: &str) -> Option<(String, String)> {
    let trimmed = stem.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(res) = strip_parenthesized_disk_tag(&trimmed, '(', ')') {
        return Some(res);
    }
    if let Some(res) = strip_parenthesized_disk_tag(&trimmed, '[', ']') {
        return Some(res);
    }

    // Match explicit "disk 1" / "_disk_a" / " fd2" suffixes
    for kw in ["disk", "disc", "fd"] {
        if let Some(pos) = trimmed.rfind(kw) {
            let prefix = &trimmed[..pos];
            let suffix = trimmed[pos + kw.len()..]
                .trim_start_matches(|c: char| c.is_whitespace() || c == '_' || c == '-');
            let valid_boundary = prefix.is_empty()
                || prefix.ends_with(|c: char| c.is_whitespace() || c == '_' || c == '-');
            if valid_boundary
                && !prefix.trim_end_matches(|c: char| c.is_whitespace() || c == '_' || c == '-').is_empty()
                && !suffix.is_empty()
                && (suffix.chars().all(|c| c.is_ascii_digit())
                    || (suffix.len() == 1 && suffix.chars().all(|c| c.is_ascii_alphabetic())))
            {
                let base = prefix
                    .trim_end_matches(|c: char| c.is_whitespace() || c == '_' || c == '-')
                    .to_string();
                return Some((base, suffix.to_string()));
            }
        }
    }

    // Match trailing separator + digits or single letter (e.g. "_01", "-2", "_a")
    if let Some(sep_pos) = trimmed.rfind(['_', '-', ' ']) {
        let base = trimmed[..sep_pos]
            .trim_end_matches(|c: char| c.is_whitespace() || c == '_' || c == '-')
            .to_string();
        let tail = trimmed[sep_pos + 1..].trim();
        if !base.is_empty()
            && !tail.is_empty()
            && (tail.chars().all(|c| c.is_ascii_digit())
                || (tail.len() == 1 && tail.chars().all(|c| c.is_ascii_alphabetic())))
        {
            return Some((base, tail.to_string()));
        }
    }

    None
}

fn natural_order_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let a_num = a.parse::<u32>();
    let b_num = b.parse::<u32>();
    match (a_num, b_num) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        _ => a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()),
    }
}

fn format_np2kai_cmd_line(paths: &[PathBuf]) -> String {
    let quoted: Vec<String> = paths
        .iter()
        .map(|p| format!("\"{}\"", p.to_string_lossy()))
        .collect();
    format!("np2kai {}\n", quoted.join(" "))
}

fn scan_pc98_siblings(parent_dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>) {
    let mut floppies = Vec::new();
    let mut hdds = Vec::new();
    let mut cds = Vec::new();

    let Ok(entries) = fs::read_dir(parent_dir) else {
        return (floppies, hdds, cds);
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        match classify_pc98_media(&path) {
            Pc98MediaKind::Floppy => floppies.push(path),
            Pc98MediaKind::Hdd => hdds.push(path),
            Pc98MediaKind::Cd => cds.push(path),
            _ => {}
        }
    }

    let cmp_path = |a: &PathBuf, b: &PathBuf| {
        a.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase()
            .cmp(
                &b.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_lowercase(),
            )
    };
    floppies.sort_by(cmp_path);
    hdds.sort_by(cmp_path);
    cds.sort_by(cmp_path);
    (floppies, hdds, cds)
}

fn group_sibling_floppies(selected: &Path, all_floppies: &[PathBuf]) -> Vec<PathBuf> {
    let selected_stem = selected
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let Some((base_key, _)) = normalize_floppy_group_stem(selected_stem) else {
        return vec![selected.to_path_buf()];
    };

    let mut matched: Vec<(String, PathBuf)> = Vec::new();
    for path in all_floppies {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if let Some((b, ord)) = normalize_floppy_group_stem(stem) {
            if b == base_key {
                matched.push((ord, path.clone()));
            }
        }
    }

    if matched.is_empty() {
        return vec![selected.to_path_buf()];
    }

    matched.sort_by(|a, b| natural_order_cmp(&a.0, &b.0).then_with(|| a.1.cmp(&b.1)));
    matched.into_iter().map(|(_, p)| p).collect()
}

fn prepare_pc98_media_target_inner(
    game_path: &Path,
    config_dir: &Path,
    write_files: bool,
) -> Result<PathBuf> {
    if write_files {
        fs::create_dir_all(config_dir).with_context(|| {
            format!(
                "Failed creating PC-98 config dir {}",
                config_dir.display()
            )
        })?;
    }

    let kind = classify_pc98_media(game_path);
    match kind {
        Pc98MediaKind::Cmd | Pc98MediaKind::Other => Ok(game_path.to_path_buf()),
        Pc98MediaKind::M3u => {
            let Ok(content) = fs::read_to_string(game_path) else {
                return Ok(game_path.to_path_buf());
            };
            let base_dir = game_path.parent().unwrap_or_else(|| Path::new("."));
            let mut items: Vec<(Pc98MediaKind, PathBuf)> = Vec::new();
            let mut has_hdd = false;
            let mut has_cd = false;
            let mut has_floppy = false;
            let mut floppy_count = 0usize;

            for raw_line in content.lines() {
                let trimmed = raw_line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                let p = Path::new(trimmed);
                let resolved = if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    base_dir.join(p)
                };
                let mk = classify_pc98_media(&resolved);
                match mk {
                    Pc98MediaKind::Hdd => has_hdd = true,
                    Pc98MediaKind::Cd => has_cd = true,
                    Pc98MediaKind::Floppy => {
                        has_floppy = true;
                        floppy_count += 1;
                    }
                    _ => {}
                }
                items.push((mk, resolved));
            }

            let type_kinds = usize::from(has_hdd) + usize::from(has_cd) + usize::from(has_floppy);
            if type_kinds >= 2 || (!has_hdd && !has_cd && floppy_count == 2) {
                let cmd_path = config_dir.join("launch.cmd");
                if write_files {
                    let paths: Vec<PathBuf> = items.into_iter().map(|(_, p)| p).collect();
                    fs::write(&cmd_path, format_np2kai_cmd_line(&paths))?;
                }
                Ok(cmd_path)
            } else {
                Ok(game_path.to_path_buf())
            }
        }
        Pc98MediaKind::Hdd | Pc98MediaKind::Cd | Pc98MediaKind::Floppy => {
            let Some(parent) = game_path.parent() else {
                return Ok(game_path.to_path_buf());
            };
            let (floppies, hdds, cds) = scan_pc98_siblings(parent);
            let first_cd = cds.first().cloned();
            let first_hdd = hdds.first().cloned();

            match kind {
                Pc98MediaKind::Hdd => {
                    if let Some(cd) = first_cd {
                        let mut list = vec![game_path.to_path_buf(), cd];
                        if floppies.len() == 1 {
                            list.insert(0, floppies[0].clone());
                        }
                        let cmd_path = config_dir.join("launch.cmd");
                        if write_files {
                            fs::write(&cmd_path, format_np2kai_cmd_line(&list))?;
                        }
                        return Ok(cmd_path);
                    }
                    Ok(game_path.to_path_buf())
                }
                Pc98MediaKind::Cd => {
                    if let Some(hdd) = first_hdd {
                        let mut list = vec![hdd, game_path.to_path_buf()];
                        if floppies.len() == 1 {
                            list.insert(0, floppies[0].clone());
                        }
                        let cmd_path = config_dir.join("launch.cmd");
                        if write_files {
                            fs::write(&cmd_path, format_np2kai_cmd_line(&list))?;
                        }
                        return Ok(cmd_path);
                    }
                    if !floppies.is_empty() {
                        let grouped = group_sibling_floppies(&floppies[0], &floppies);
                        let mut list: Vec<PathBuf> = grouped.into_iter().take(2).collect();
                        list.push(game_path.to_path_buf());
                        let cmd_path = config_dir.join("launch.cmd");
                        if write_files {
                            fs::write(&cmd_path, format_np2kai_cmd_line(&list))?;
                        }
                        return Ok(cmd_path);
                    }
                    Ok(game_path.to_path_buf())
                }
                Pc98MediaKind::Floppy => {
                    let grouped = group_sibling_floppies(game_path, &floppies);
                    if let Some(cd) = first_cd {
                        let mut list: Vec<PathBuf> = grouped.into_iter().take(2).collect();
                        if let Some(hdd) = first_hdd {
                            list.push(hdd);
                        }
                        list.push(cd);
                        let cmd_path = config_dir.join("launch.cmd");
                        if write_files {
                            fs::write(&cmd_path, format_np2kai_cmd_line(&list))?;
                        }
                        return Ok(cmd_path);
                    }
                    if grouped.len() == 2 {
                        let cmd_path = config_dir.join("launch.cmd");
                        if write_files {
                            fs::write(&cmd_path, format_np2kai_cmd_line(&grouped))?;
                        }
                        return Ok(cmd_path);
                    }
                    if grouped.len() >= 3 {
                        let m3u_path = config_dir.join("launch.m3u");
                        if write_files {
                            let body = grouped
                                .iter()
                                .map(|p| p.to_string_lossy().into_owned())
                                .collect::<Vec<_>>()
                                .join("\n")
                                + "\n";
                            fs::write(&m3u_path, body)?;
                        }
                        return Ok(m3u_path);
                    }
                    Ok(game_path.to_path_buf())
                }
                _ => Ok(game_path.to_path_buf()),
            }
        }
    }
}

#[allow(dead_code)]
pub fn prepare_pc98_media_target(game_path: &Path, config_dir: &Path) -> Result<PathBuf> {
    prepare_pc98_media_target_inner(game_path, config_dir, true)
}

pub fn write_pc98_retroarch_configs(
    config_dir: &Path,
    system_dir: &Path,
    save_dir: &Path,
    overrides: &Pc98Overrides,
) -> Result<PathBuf> {
    fs::create_dir_all(config_dir)?;
    fs::create_dir_all(system_dir.join("np2kai"))?;
    fs::create_dir_all(save_dir)?;

    let core_options_path = config_dir.join("retroarch-core-options.cfg");
    let mut opt_lines = Vec::new();
    let pairs = [
        ("np2kai_model", overrides.model.trim()),
        ("np2kai_clk_base", overrides.base_clock.trim()),
        ("np2kai_clk_mult", overrides.cpu_multiplier.trim()),
        ("np2kai_ExMemory", overrides.ram_size.trim()),
        ("np2kai_SNDboard", overrides.sound_board.trim()),
        ("np2kai_gdc", overrides.gdc.trim()),
    ];
    for (k, v) in pairs {
        if !v.is_empty() {
            opt_lines.push(format!("{} = \"{}\"", k, v));
        }
    }
    let opt_content = if opt_lines.is_empty() {
        String::new()
    } else {
        opt_lines.join("\n") + "\n"
    };
    fs::write(&core_options_path, opt_content)?;

    let retroarch_cfg_path = config_dir.join("retroarch.cfg");
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let cfg_content = format!(
        "system_directory = \"{}\"\nsavefile_directory = \"{}\"\nsavestate_directory = \"{}\"\ncore_options_path = \"{}\"\n",
        norm(system_dir),
        norm(save_dir),
        norm(save_dir),
        norm(&core_options_path),
    );
    fs::write(&retroarch_cfg_path, cfg_content)?;

    Ok(retroarch_cfg_path)
}

fn has_arg_flag(tokens: &[String], flag: &str) -> bool {
    tokens.iter().any(|t| t == flag)
}

pub fn build_emulator_launch_plan(
    app_data_dir: &Path,
    game_id: &str,
    game: &Game,
    platform: EmulatorPlatform,
    settings: &Settings,
    options: &LaunchOptions,
    write_pc98_files: bool,
) -> Result<EmulatorLaunchPlan> {
    let mut env = clean_env();
    let mut warnings = Vec::new();
    let mut display_keys: HashSet<String> = HashSet::new();

    let (pre_env, pre_cmd) = parse_pre_launch_tokens(&game.launch_config.pre_launch_args);
    for (k, v) in pre_env {
        display_keys.insert(k.clone());
        env.insert(k, v);
    }

    for (k, v) in &game.launch_config.env_vars {
        let trimmed = k.trim();
        if !trimmed.is_empty() {
            display_keys.insert(trimmed.to_string());
            env.insert(trimmed.to_string(), v.clone());
        }
    }

    if let Some(ref overrides) = options.env_overrides {
        for (k, v) in overrides {
            let trimmed = k.trim();
            if !trimmed.is_empty() {
                display_keys.insert(trimmed.to_string());
                env.insert(trimmed.to_string(), v.clone());
            }
        }
    }

    let mut argv = Vec::new();
    argv.extend(pre_cmd);

    let effective_gamescope = options
        .gamescope_override
        .as_ref()
        .unwrap_or(&game.launch_config.gamescope);

    #[cfg(target_os = "linux")]
    {
        if game.launch_config.disable_network {
            if !command_available_on_path("firejail") {
                warnings.push("'firejail' was not found on PATH.".to_string());
            }
            argv.push("firejail".into());
            argv.push("--noprofile".into());
            argv.push("--net=none".into());
            argv.push("--".into());
        }

        if effective_gamescope.enabled {
            if !command_available_on_path("gamescope") {
                warnings.push("'gamescope' was not found on PATH.".to_string());
            }
            argv.push("gamescope".into());
            let params_str = if !effective_gamescope.parameters.trim().is_empty() {
                effective_gamescope.parameters.as_str()
            } else {
                settings.gamescope_default_params.as_str()
            };
            argv.extend(split_args(params_str));
            argv.push("--".into());
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        if game.launch_config.disable_network {
            warnings.push("Network isolation (firejail) is only supported on Linux.".into());
        }
        if effective_gamescope.enabled {
            warnings.push("Gamescope is only supported on Linux.".into());
        }
    }

    let game_args = split_args(&game.launch_config.args);
    let mut graceful_shutdown = false;
    let mut emulator_exe = String::new();

    match platform {
        EmulatorPlatform::Psx
        | EmulatorPlatform::Ps2
        | EmulatorPlatform::Psp
        | EmulatorPlatform::Switch => {
            let (label, entry) = match platform {
                EmulatorPlatform::Psx => ("PSX", &settings.emulators.psx),
                EmulatorPlatform::Ps2 => ("PS2", &settings.emulators.ps2),
                EmulatorPlatform::Psp => ("PSP", &settings.emulators.psp),
                EmulatorPlatform::Switch => ("Switch", &settings.emulators.switch),
                _ => unreachable!(),
            };
            let exe_tokens = tokenize_emulator_executable(&entry.path);
            if exe_tokens.is_empty() {
                warnings.push(format!(
                    "{} emulator path is not configured in Runtime -> Emulators.",
                    label
                ));
                argv.push(format!("<configure-{}-emulator>", label.to_ascii_lowercase()));
            } else {
                emulator_exe = exe_tokens[0].clone();
                argv.extend(exe_tokens);
            }
            argv.extend(split_args(&entry.args));
            argv.extend(game_args);
            if !game.exe_file_path.trim().is_empty() {
                argv.push(game.exe_file_path.trim().to_string());
            }
        }
        EmulatorPlatform::Ps3 => {
            let entry = &settings.emulators.ps3;
            let exe_tokens = tokenize_emulator_executable(&entry.path);
            if exe_tokens.is_empty() {
                warnings.push(
                    "PS3 (RPCS3) emulator path is not configured in Runtime -> Emulators.".into(),
                );
                argv.push("<configure-ps3-emulator>".into());
            } else {
                emulator_exe = exe_tokens[0].clone();
                argv.extend(exe_tokens);
            }

            let global_args = split_args(&entry.args);
            if !has_arg_flag(&global_args, "--no-gui") && !has_arg_flag(&game_args, "--no-gui") {
                argv.push("--no-gui".into());
            }
            argv.extend(global_args);
            argv.extend(game_args);

            let trimmed_target = game.exe_file_path.trim();
            if is_ps3_game_id(trimmed_target) {
                argv.push(format!("%RPCS3_GAMEID%:{}", trimmed_target));
            } else if !trimmed_target.is_empty() {
                argv.push(trimmed_target.to_string());
            }
        }
        EmulatorPlatform::Pc98 => {
            graceful_shutdown = true;
            let pc98 = &settings.emulators.pc98;
            let ra_tokens = tokenize_emulator_executable(&pc98.retroarch_path);
            if ra_tokens.is_empty() {
                warnings.push(
                    "PC-98 RetroArch executable is not configured in Runtime -> Emulators.".into(),
                );
                argv.push("<configure-retroarch>".into());
            } else {
                emulator_exe = ra_tokens[0].clone();
                argv.extend(ra_tokens);
            }

            let core_trimmed = pc98.core_path.trim();
            if core_trimmed.is_empty() {
                warnings.push(
                    "PC-98 NP2kai core path is not configured in Runtime -> Emulators.".into(),
                );
            }
            argv.push("-L".into());
            argv.push(if core_trimmed.is_empty() {
                "<np2kai_libretro>".into()
            } else {
                core_trimmed.to_string()
            });

            let safe_gid = sanitize_game_id_for_path(game_id);
            let config_dir = app_data_dir
                .join("emulators")
                .join("pc98")
                .join("config")
                .join(&safe_gid);
            let save_dir = app_data_dir
                .join("emulators")
                .join("pc98")
                .join("saves")
                .join(&safe_gid);
            let system_dir = resolve_pc98_system_dir(app_data_dir, &pc98.system_path);

            let cfg_path = if write_pc98_files {
                write_pc98_retroarch_configs(
                    &config_dir,
                    &system_dir,
                    &save_dir,
                    &game.launch_config.pc98,
                )?
            } else {
                config_dir.join("retroarch.cfg")
            };

            argv.push("--appendconfig".into());
            argv.push(cfg_path.to_string_lossy().into_owned());
            argv.extend(split_args(&pc98.args));
            argv.extend(game_args);

            let game_media = Path::new(game.exe_file_path.trim());
            if !game.exe_file_path.trim().is_empty() {
                let prepared =
                    prepare_pc98_media_target_inner(game_media, &config_dir, write_pc98_files)?;
                argv.push(prepared.to_string_lossy().into_owned());
            }
        }
    }

    #[cfg(target_os = "linux")]
    if !emulator_exe.is_empty()
        && is_appimage_file(Path::new(&emulator_exe))
        && !fuse_available_on_linux()
        && !env.contains_key("APPIMAGE_EXTRACT_AND_RUN")
    {
        env.insert("APPIMAGE_EXTRACT_AND_RUN".into(), "1".into());
        display_keys.insert("APPIMAGE_EXTRACT_AND_RUN".into());
    }

    let trimmed_target = game.exe_file_path.trim();
    let working_dir = if !is_ps3_game_id(trimmed_target) && !trimmed_target.is_empty() {
        let candidate = Path::new(trimmed_target);
        if candidate.exists() {
            candidate
                .parent()
                .filter(|p| p.is_dir())
                .map(Path::to_path_buf)
        } else {
            None
        }
    } else {
        None
    }
    .or_else(|| {
        if !emulator_exe.is_empty() {
            Path::new(&emulator_exe)
                .parent()
                .filter(|p| p.is_dir())
                .map(Path::to_path_buf)
        } else {
            None
        }
    })
    .unwrap_or_else(|| app_data_dir.to_path_buf());

    let mut display_sorted: Vec<String> = display_keys.into_iter().collect();
    display_sorted.sort();
    let display_env = display_sorted
        .into_iter()
        .filter_map(|k| env.get(&k).map(|v| (k, v.clone())))
        .collect();

    Ok(EmulatorLaunchPlan {
        argv,
        emulator_exe,
        working_dir,
        env,
        display_env,
        warnings,
        graceful_shutdown,
    })
}

pub fn preview_emulator_launch(
    app_handle: &AppHandle,
    game_id: &str,
    game: &Game,
    platform: EmulatorPlatform,
    settings: &Settings,
    options: &LaunchOptions,
) -> Result<LaunchCommandPreview> {
    let app_data_dir = app_handle
        .path()
        .app_local_data_dir()
        .context("Failed to resolve app_local_data_dir")?;
    let plan = build_emulator_launch_plan(
        &app_data_dir,
        game_id,
        game,
        platform,
        settings,
        options,
        false,
    )?;

    Ok(LaunchCommandPreview {
        command_line: format_command_line(&plan.argv),
        argv: plan.argv,
        working_dir: plan.working_dir.to_string_lossy().into_owned(),
        effective_env: plan.display_env,
        warnings: plan.warnings,
    })
}

pub async fn launch_emulator_game(
    app_handle: &AppHandle,
    game_id: &str,
    game: &Game,
    platform: EmulatorPlatform,
    settings: &Settings,
    options: &LaunchOptions,
) -> Result<LaunchedProcess> {
    let app_data_dir = app_handle
        .path()
        .app_local_data_dir()
        .context("Failed to resolve app_local_data_dir")?;

    let plan = build_emulator_launch_plan(
        &app_data_dir,
        game_id,
        game,
        platform,
        settings,
        options,
        true,
    )?;

    if plan.emulator_exe.is_empty()
        || (platform == EmulatorPlatform::Pc98 && settings.emulators.pc98.core_path.trim().is_empty())
    {
        let msg = plan
            .warnings
            .into_iter()
            .next()
            .unwrap_or_else(|| "Emulator configuration is incomplete.".to_string());
        anyhow::bail!(msg);
    }

    #[cfg(target_os = "linux")]
    {
        let effective_gamescope = options
            .gamescope_override
            .as_ref()
            .unwrap_or(&game.launch_config.gamescope);
        if game.launch_config.disable_network && !command_available_on_path("firejail") {
            anyhow::bail!("Disable Network is enabled, but 'firejail' was not found on PATH.");
        }
        if effective_gamescope.enabled && !command_available_on_path("gamescope") {
            anyhow::bail!("Gamescope is enabled, but 'gamescope' was not found on PATH.");
        }
    }

    let cmd_line = format_command_line(&plan.argv);
    app_handle.state::<LaunchLogManager>().push(
        app_handle,
        game_id,
        "system",
        format!(
            "Launching '{}' via {:?} emulator: {}",
            game.title, platform, cmd_line
        ),
    );

    run_pre_launch_script(
        app_handle,
        game_id,
        &game.launch_config.pre_launch_script,
        game.launch_config.pre_launch_script_wait,
        &plan.working_dir,
        &plan.env,
    )
    .await?;

    let (child_pid, exit_rx) = spawn_logged_process(
        app_handle,
        game_id,
        &plan.argv,
        &plan.working_dir,
        &plan.env,
        true,
    )
    .await?;

    Ok(LaunchedProcess {
        launcher_pid: Some(child_pid),
        active_prefix_path: None,
        active_prefix_name: None,
        exit_script: if game.launch_config.exit_script.trim().is_empty() {
            None
        } else {
            Some(game.launch_config.exit_script.clone())
        },
        exit_script_cwd: Some(plan.working_dir.to_string_lossy().into_owned()),
        exit_rx: Some(exit_rx),
        override_process_path: Some(plan.emulator_exe),
        use_launcher_pid_fallback: true,
        graceful_shutdown: plan.graceful_shutdown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::stores::games::GameLaunchConfig;
    use crate::services::stores::settings::{EmulatorConfigEntry, EmulatorsSettings, Pc98EmulatorConfig};

    #[test]
    fn detects_ps3_game_ids() {
        assert!(is_ps3_game_id("BLJM60405"));
        assert!(is_ps3_game_id("  NPJB00123  "));
        assert!(!is_ps3_game_id("bljm60405"));
        assert!(!is_ps3_game_id("BLJ60405"));
        assert!(!is_ps3_game_id("BLJM604050"));
        assert!(!is_ps3_game_id("/games/ps3/EBOOT.BIN"));
    }

    #[test]
    fn builds_ps3_rpcs3_plan_with_nogui_and_gameid() {
        let tmp = std::env::temp_dir().join(format!("tadoku-ps3-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let game = Game {
            title: "Steins;Gate".into(),
            exe_file_path: "BLJM60405".into(),
            launch_config: GameLaunchConfig::default(),
            ..Default::default()
        };

        let settings = Settings {
            emulators: EmulatorsSettings {
                ps3: EmulatorConfigEntry {
                    path: "/opt/emulators/rpcs3".into(),
                    args: "--fullscreen".into(),
                },
                ..Default::default()
            },
            ..Default::default()
        };

        let plan = build_emulator_launch_plan(
            &tmp,
            "v2002",
            &game,
            EmulatorPlatform::Ps3,
            &settings,
            &LaunchOptions::default(),
            false,
        )
        .unwrap();

        assert_eq!(
            plan.argv,
            vec![
                "/opt/emulators/rpcs3",
                "--no-gui",
                "--fullscreen",
                "%RPCS3_GAMEID%:BLJM60405"
            ]
        );
        assert!(!plan.graceful_shutdown);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_elf_appimage_magic_bytes() {
        let tmp = std::env::temp_dir().join(format!("tadoku-ai-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let ai_path = tmp.join("pcsx2-binary");
        let mut magic_ai = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, 0, b'A', b'I', 0x02, 0];
        magic_ai.extend_from_slice(&[0; 16]);
        fs::write(&ai_path, magic_ai).unwrap();
        assert!(is_appimage_file(&ai_path));

        let non_ai_path = tmp.join("regular-elf");
        let mut magic_elf = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0];
        magic_elf.extend_from_slice(&[0; 16]);
        fs::write(&non_ai_path, magic_elf).unwrap();
        assert!(!is_appimage_file(&non_ai_path));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn groups_pc98_multi_floppy_hdd_cd_and_writes_retroarch_configs() {
        let tmp = std::env::temp_dir().join(format!("tadoku-pc98-{}", uuid::Uuid::new_v4()));
        let rom_dir = tmp.join("roms");
        let cfg_dir = tmp.join("cfg");
        let sys_dir = tmp.join("sys");
        let save_dir = tmp.join("saves");
        fs::create_dir_all(&rom_dir).unwrap();

        // Two floppies -> launch.cmd
        let d1 = rom_dir.join("Yu-No_Disk1.hdm");
        let d2 = rom_dir.join("Yu-No_Disk2.hdm");
        fs::write(&d1, b"").unwrap();
        fs::write(&d2, b"").unwrap();

        let target_2fd = prepare_pc98_media_target(&d1, &cfg_dir).unwrap();
        assert_eq!(target_2fd, cfg_dir.join("launch.cmd"));
        let cmd_text = fs::read_to_string(&target_2fd).unwrap();
        assert!(cmd_text.starts_with("np2kai "));
        assert!(cmd_text.contains("Yu-No_Disk1.hdm"));
        assert!(cmd_text.contains("Yu-No_Disk2.hdm"));

        // Three+ floppies -> launch.m3u
        let d3 = rom_dir.join("Yu-No_Disk3.hdm");
        fs::write(&d3, b"").unwrap();
        let target_3fd = prepare_pc98_media_target(&d1, &cfg_dir).unwrap();
        assert_eq!(target_3fd, cfg_dir.join("launch.m3u"));
        let m3u_text = fs::read_to_string(&target_3fd).unwrap();
        assert_eq!(m3u_text.lines().count(), 3);

        // HDD + CD -> launch.cmd with both
        let rom_hdd_dir = tmp.join("roms_hdd_cd");
        fs::create_dir_all(&rom_hdd_dir).unwrap();
        let hdd = rom_hdd_dir.join("game.hdi");
        let cd = rom_hdd_dir.join("game.cue");
        fs::write(&hdd, b"").unwrap();
        fs::write(&cd, b"").unwrap();
        let target_hdd_cd = prepare_pc98_media_target(&hdd, &cfg_dir).unwrap();
        assert_eq!(target_hdd_cd, cfg_dir.join("launch.cmd"));
        let cmd_hdd = fs::read_to_string(&target_hdd_cd).unwrap();
        assert!(cmd_hdd.contains("game.hdi") && cmd_hdd.contains("game.cue"));

        // RetroArch cfg + core options
        let overrides = Pc98Overrides {
            model: "PC-9801VX".into(),
            base_clock: "2.4576MHz".into(),
            cpu_multiplier: "8".into(),
            ram_size: "16".into(),
            sound_board: "PC9801-86".into(),
            gdc: "uPD7220".into(),
        };
        let ra_cfg = write_pc98_retroarch_configs(&cfg_dir, &sys_dir, &save_dir, &overrides).unwrap();
        assert!(ra_cfg.is_file());
        assert!(sys_dir.join("np2kai").is_dir());
        let ra_body = fs::read_to_string(&ra_cfg).unwrap();
        assert!(ra_body.contains("system_directory = "));
        assert!(ra_body.contains("core_options_path = "));
        let core_opts = fs::read_to_string(cfg_dir.join("retroarch-core-options.cfg")).unwrap();
        assert!(core_opts.contains("np2kai_model = \"PC-9801VX\""));
        assert!(core_opts.contains("np2kai_SNDboard = \"PC9801-86\""));

        // Verify plan builder
        let pc98_game = Game {
            title: "YU-NO".into(),
            exe_file_path: hdd.to_string_lossy().into_owned(),
            launch_config: GameLaunchConfig {
                pc98: overrides,
                ..Default::default()
            },
            ..Default::default()
        };
        let settings = Settings {
            emulators: EmulatorsSettings {
                pc98: Pc98EmulatorConfig {
                    retroarch_path: "/usr/bin/retroarch".into(),
                    core_path: "/usr/lib/libretro/np2kai_libretro.so".into(),
                    system_path: sys_dir.to_string_lossy().into_owned(),
                    args: "-f".into(),
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let plan = build_emulator_launch_plan(
            &tmp,
            "v37",
            &pc98_game,
            EmulatorPlatform::Pc98,
            &settings,
            &LaunchOptions::default(),
            true,
        )
        .unwrap();
        assert!(plan.graceful_shutdown);
        assert_eq!(plan.argv[0], "/usr/bin/retroarch");
        assert_eq!(plan.argv[1], "-L");
        assert_eq!(plan.argv[2], "/usr/lib/libretro/np2kai_libretro.so");
        assert_eq!(plan.argv[3], "--appendconfig");
        assert!(plan.argv.contains(&"-f".to_string()));

        let _ = fs::remove_dir_all(&tmp);
    }
}
