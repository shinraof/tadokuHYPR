use crate::prelude::Result;
use crate::services::launchers::{
    self, format_command_line, spawn_logged_process, LaunchLogManager,
};
use crate::services::runtime::prefixes;
use crate::services::runtime::runners::RunnerKind;
use crate::services::state::ManagedState;
use crate::services::stores::games::{Game, GamesStore, LaunchTarget};
use crate::services::stores::prefixes::{PrefixRecord, PrefixesStore};
use crate::services::stores::settings::TexthookerSettings;
use anyhow::{anyhow, Context};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tauri::{AppHandle, Manager};

const OVERLAY_AND_COMPOSITOR_KEYS: &[&str] = &[
    "MANGOHUD",
    "DXVK_HUD",
    "PROTON_ENABLE_WAYLAND",
    "PROTON_USE_WINED3D",
    "PROTON_LOG",
    "SDL_VIDEODRIVER",
    "GAMESCOPE_WIDTH",
    "GAMESCOPE_HEIGHT",
];

#[derive(Serialize, Debug, Clone)]
pub struct TexthookerLaunchResult {
    pub pid: u32,
    pub prefix_name: String,
    pub command_line: String,
    pub attached_target: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TexthookerLaunchPlan {
    pub argv: Vec<String>,
    pub working_dir: PathBuf,
    pub env: HashMap<String, String>,
    pub attached_target: Option<String>,
}

pub fn resolve_texthooker_path<'a>(
    game: &'a Game,
    settings: &'a TexthookerSettings,
) -> Option<&'a str> {
    if let Some(ref ov) = game.launch_config.texthooker_override {
        let trimmed = ov.trim();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }

    let global = settings.path.trim();
    if !global.is_empty() {
        return Some(global);
    }

    None
}

pub fn is_windows_executable(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "exe" | "bat" | "cmd" | "lnk")
}

pub fn is_textractor_path(path: &Path) -> bool {
    path.to_string_lossy()
        .to_ascii_lowercase()
        .contains("textractor")
}

pub fn parse_winedbg_process_pid(output: &str, target_exe_filename: &str) -> Option<u32> {
    let target_clean = Path::new(target_exe_filename.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(target_exe_filename.trim())
        .to_ascii_lowercase();
    if target_clean.is_empty() {
        return None;
    }

    let target_stem = Path::new(&target_clean)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(target_clean.as_str())
        .to_ascii_lowercase();

    let mut stem_fallback: Option<u32> = None;

    for raw_line in output.lines() {
        let line = raw_line.trim().trim_start_matches('>').trim();
        if line.is_empty() {
            continue;
        }
        let Some(hex_tok) = line.split_whitespace().next() else {
            continue;
        };
        let Ok(pid) = u32::from_str_radix(hex_tok, 16) else {
            continue;
        };

        let proc_name = if let (Some(start_q), Some(end_q)) = (line.find('\''), line.rfind('\'')) {
            if end_q > start_q {
                line[start_q + 1..end_q].trim().to_ascii_lowercase()
            } else {
                String::new()
            }
        } else {
            line.split_whitespace()
                .last()
                .unwrap_or("")
                .trim_matches(|c| c == '\'' || c == '"')
                .to_ascii_lowercase()
        };

        if proc_name.is_empty() {
            continue;
        }

        if proc_name == target_clean {
            return Some(pid);
        }

        if stem_fallback.is_none() {
            let proc_stem = Path::new(&proc_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(proc_name.as_str());
            if !target_stem.is_empty() && proc_stem.eq_ignore_ascii_case(&target_stem) {
                stem_fallback = Some(pid);
            }
        }
    }

    stem_fallback
}

fn prepend_wine_bin_to_path(env: &mut HashMap<String, String>, wine_bin: &Path) {
    let Some(bin_dir) = wine_bin.parent() else {
        return;
    };
    let bin_str = bin_dir.to_string_lossy();
    let existing = env.get("PATH").cloned().unwrap_or_default();
    if existing.is_empty() {
        env.insert("PATH".into(), bin_str.into_owned());
    } else if !existing.split(':').any(|seg| seg == bin_str.as_ref()) {
        env.insert("PATH".into(), format!("{}:{}", bin_str, existing));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_texthooker_plan_with_base(
    texthooker_path: &Path,
    target_exe_filename: Option<&str>,
    resolved_wine_pid: Option<u32>,
    prefix: &PrefixRecord,
    base_env: HashMap<String, String>,
    wine_bin: &Path,
    game_env_vars: &HashMap<String, String>,
    auto_attach_textractor: bool,
) -> Result<TexthookerLaunchPlan> {
    let mut env = base_env;

    for (k, v) in game_env_vars {
        let key = k.trim();
        if key.is_empty() {
            continue;
        }
        if OVERLAY_AND_COMPOSITOR_KEYS
            .iter()
            .any(|blocked| blocked.eq_ignore_ascii_case(key))
        {
            continue;
        }
        env.insert(key.to_string(), v.clone());
    }

    for blocked in OVERLAY_AND_COMPOSITOR_KEYS {
        env.remove(*blocked);
    }

    env.entry("LANG".into())
        .or_insert_with(|| "ja_JP.UTF-8".into());
    prepend_wine_bin_to_path(&mut env, wine_bin);

    if prefix.runner_type == RunnerKind::Proton {
        env.insert("PROTON_VERB".into(), "runinprefix".into());
    }

    let working_dir = texthooker_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(&prefix.path));

    let mut argv = if is_windows_executable(texthooker_path) {
        vec![
            wine_bin.to_string_lossy().into_owned(),
            texthooker_path.to_string_lossy().into_owned(),
        ]
    } else {
        vec![texthooker_path.to_string_lossy().into_owned()]
    };

    let mut attached_target = None;
    if is_textractor_path(texthooker_path) && auto_attach_textractor {
        if let Some(pid) = resolved_wine_pid {
            argv.push(format!("-p{}", pid));
            attached_target = Some(format!("PID {}", pid));
        } else if let Some(fname) = target_exe_filename.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push(format!("-p{}", fname));
            attached_target = Some(fname.to_string());
        }
    }

    Ok(TexthookerLaunchPlan {
        argv,
        working_dir,
        env,
        attached_target,
    })
}

async fn query_wine_pid_via_winedbg(
    wine_bin: &Path,
    base_env: &HashMap<String, String>,
    target_exe_filename: &str,
) -> Option<u32> {
    let mut env = base_env.clone();
    prepend_wine_bin_to_path(&mut env, wine_bin);

    let sibling_winedbg = wine_bin.parent().map(|d| d.join("winedbg"));
    let (prog, args): (PathBuf, Vec<&str>) = match sibling_winedbg {
        Some(ref p) if p.is_file() => (p.clone(), vec!["--command", "info process"]),
        _ => (
            wine_bin.to_path_buf(),
            vec!["winedbg", "--command", "info process"],
        ),
    };

    let mut cmd = tokio::process::Command::new(&prog);
    cmd.args(&args)
        .env_clear()
        .envs(&env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let output = tokio::time::timeout(Duration::from_secs(3), cmd.output())
        .await
        .ok()?
        .ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_winedbg_process_pid(&stdout, target_exe_filename)
}

pub async fn launch_texthooker(
    app_handle: &AppHandle,
    game_id: &str,
    prefix_override: Option<&str>,
) -> Result<TexthookerLaunchResult> {
    let store = GamesStore::new(app_handle)?;
    let game = store
        .get(game_id)
        .ok_or_else(|| anyhow!("Game '{}' not found.", game_id))?;

    let (texthooker_settings, active_prefix_from_state) = {
        let managed = app_handle.state::<ManagedState>();
        let lock = managed.lock()?;
        let active_prefix = lock
            .game
            .as_ref()
            .filter(|g| g.id == game_id)
            .and_then(|g| g.active_prefix_name.clone());
        (lock.settings.texthooker.clone(), active_prefix)
    };

    let raw_texthooker = resolve_texthooker_path(&game, &texthooker_settings).ok_or_else(|| {
        anyhow!("No texthooker executable is configured globally or overridden for this game.")
    })?;

    let (exe_path, lnk_args) = launchers::resolve_exe_and_lnk_args(raw_texthooker)?;
    if !exe_path.is_file() {
        anyhow::bail!(
            "Texthooker executable '{}' does not exist.",
            exe_path.display()
        );
    }

    let target_prefix_name = match prefix_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => p.to_string(),
        None => match active_prefix_from_state {
            Some(p) if !p.trim().is_empty() => p,
            _ => match &game.launch_config.target {
                LaunchTarget::Prefix(p) if !p.trim().is_empty() => p.clone(),
                _ => anyhow::bail!(
                    "Texthooker requires a Wine/Proton prefix (none assigned or active for '{}').",
                    game.title
                ),
            },
        },
    };

    let prefixes_store = PrefixesStore::new(app_handle)?;
    let prefix = prefixes_store
        .get(&target_prefix_name)?
        .ok_or_else(|| anyhow!("Prefix '{}' not found.", target_prefix_name))?;

    let (base_env, _runner_cmd, wine_bin) = prefixes::build_prefix_env(&prefix)?;

    let target_ref = if !game.process_file_path.trim().is_empty() {
        game.process_file_path.trim()
    } else {
        game.exe_file_path.trim()
    };
    let target_exe_filename = Path::new(target_ref)
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_string)
        .filter(|s| !s.is_empty());

    let resolved_pid = if is_textractor_path(&exe_path) && texthooker_settings.auto_attach_textractor
    {
        if let Some(ref fname) = target_exe_filename {
            query_wine_pid_via_winedbg(&wine_bin, &base_env, fname).await
        } else {
            None
        }
    } else {
        None
    };

    let mut plan = build_texthooker_plan_with_base(
        &exe_path,
        target_exe_filename.as_deref(),
        resolved_pid,
        &prefix,
        base_env,
        &wine_bin,
        &game.launch_config.env_vars,
        texthooker_settings.auto_attach_textractor,
    )?;

    if !lnk_args.is_empty() {
        let insert_idx = if plan.argv.len() >= 2 && is_windows_executable(&exe_path) {
            2
        } else {
            1
        };
        let mut combined = plan.argv[..insert_idx].to_vec();
        combined.extend(lnk_args);
        combined.extend_from_slice(&plan.argv[insert_idx..]);
        plan.argv = combined;
    }

    let command_line = format_command_line(&plan.argv);
    app_handle.state::<LaunchLogManager>().push(
        app_handle,
        game_id,
        "system",
        format!(
            "[texthooker] Launching in prefix '{}' ({}): {}",
            prefix.name,
            plan.attached_target
                .as_deref()
                .map(|t| format!("attach={}", t))
                .unwrap_or_else(|| "standalone".to_string()),
            command_line
        ),
    );

    let (pid, _exit_rx) = spawn_logged_process(
        app_handle,
        game_id,
        &plan.argv,
        &plan.working_dir,
        &plan.env,
        true,
    )
    .await
    .context("Failed to spawn texthooker process")?;

    Ok(TexthookerLaunchResult {
        pid,
        prefix_name: prefix.name,
        command_line,
        attached_target: plan.attached_target,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::stores::games::GameLaunchConfig;
    use crate::services::stores::prefixes::PrefixArch;

    #[test]
    fn parses_winedbg_info_process_hex_pids() {
        let output = r#"
 pid      threads  executable (all id:s are in hex)
 00000020 3        'start.exe'
 00000038 5        'services.exe'
>000001a4 12       'SiglusEngine.exe'
 000001e8 1        'Textractor.exe'
"#;
        assert_eq!(
            parse_winedbg_process_pid(output, "siglusengine.exe"),
            Some(0x1a4)
        );
        assert_eq!(parse_winedbg_process_pid(output, "SiglusEngine"), Some(0x1a4));
        assert_eq!(parse_winedbg_process_pid(output, "nonexistent.exe"), None);
    }

    #[test]
    fn resolves_override_over_global_texthooker_path() {
        let mut game = Game {
            launch_config: GameLaunchConfig {
                texthooker_override: Some("  /opt/LunaTranslator/LunaTranslator.exe  ".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        let settings = TexthookerSettings {
            enabled: true,
            path: "/opt/Textractor/Textractor.exe".into(),
            ..Default::default()
        };

        assert_eq!(
            resolve_texthooker_path(&game, &settings),
            Some("/opt/LunaTranslator/LunaTranslator.exe")
        );

        game.launch_config.texthooker_override = Some("   ".into());
        assert_eq!(
            resolve_texthooker_path(&game, &settings),
            Some("/opt/Textractor/Textractor.exe")
        );

        game.launch_config.texthooker_override = None;
        let empty_settings = TexthookerSettings::default();
        assert_eq!(resolve_texthooker_path(&game, &empty_settings), None);
    }

    #[test]
    fn builds_proton_textractor_plan_with_pid_and_fallback_and_strips_overlays() {
        let prefix = PrefixRecord {
            name: "ge-vn".into(),
            path: "/home/user/.local/share/tadoku/prefixes/ge-vn".into(),
            runner_path: "/home/user/.local/share/Steam/compatibilitytools.d/GE-Proton11-16".into(),
            runner_type: RunnerKind::Proton,
            arch: PrefixArch::Win64,
            ..Default::default()
        };
        let wine_bin = Path::new("/runners/GE-Proton11-16/files/bin/wine");
        let texthooker = Path::new("/opt/Textractor/x64/Textractor.exe");

        let base_env = HashMap::from([
            ("WINEPREFIX".into(), prefix.path.clone()),
            ("PROTONPATH".into(), prefix.runner_path.clone()),
            ("WINE".into(), wine_bin.to_string_lossy().into_owned()),
            ("PATH".into(), "/usr/bin".into()),
        ]);

        let game_env = HashMap::from([
            ("TZ".into(), "Asia/Tokyo".into()),
            ("MANGOHUD".into(), "1".into()),
            ("DXVK_HUD".into(), "full".into()),
            ("PROTON_ENABLE_WAYLAND".into(), "1".into()),
            ("PROTON_USE_WINED3D".into(), "1".into()),
            ("PROTON_LOG".into(), "1".into()),
            ("SDL_VIDEODRIVER".into(), "x11".into()),
        ]);

        // With resolved winedbg PID
        let plan_pid = build_texthooker_plan_with_base(
            texthooker,
            Some("game.exe"),
            Some(420),
            &prefix,
            base_env.clone(),
            wine_bin,
            &game_env,
            true,
        )
        .unwrap();

        assert_eq!(
            plan_pid.argv,
            vec![
                "/runners/GE-Proton11-16/files/bin/wine",
                "/opt/Textractor/x64/Textractor.exe",
                "-p420"
            ]
        );
        assert_eq!(plan_pid.attached_target.as_deref(), Some("PID 420"));
        assert_eq!(
            plan_pid.env.get("PROTON_VERB").map(String::as_str),
            Some("runinprefix")
        );
        assert_eq!(
            plan_pid.env.get("TZ").map(String::as_str),
            Some("Asia/Tokyo")
        );
        assert_eq!(
            plan_pid.env.get("LANG").map(String::as_str),
            Some("ja_JP.UTF-8")
        );
        assert!(plan_pid
            .env
            .get("PATH")
            .unwrap()
            .starts_with("/runners/GE-Proton11-16/files/bin:"));
        assert!(!plan_pid.env.contains_key("MANGOHUD"));
        assert!(!plan_pid.env.contains_key("DXVK_HUD"));
        assert!(!plan_pid.env.contains_key("PROTON_ENABLE_WAYLAND"));
        assert!(!plan_pid.env.contains_key("PROTON_USE_WINED3D"));
        assert!(!plan_pid.env.contains_key("PROTON_LOG"));
        assert!(!plan_pid.env.contains_key("SDL_VIDEODRIVER"));

        // Fallback to target exe filename when winedbg PID is None
        let plan_fname = build_texthooker_plan_with_base(
            texthooker,
            Some("game.exe"),
            None,
            &prefix,
            base_env,
            wine_bin,
            &game_env,
            true,
        )
        .unwrap();
        assert_eq!(plan_fname.argv.last().map(String::as_str), Some("-pgame.exe"));
        assert_eq!(plan_fname.attached_target.as_deref(), Some("game.exe"));
    }

    #[test]
    fn builds_native_linux_texthooker_plan_without_wine_wrapper() {
        let prefix = PrefixRecord {
            name: "wine-vn".into(),
            path: "/tmp/prefixes/wine-vn".into(),
            runner_path: "/tmp/runners/wine-9.0".into(),
            runner_type: RunnerKind::Wine,
            arch: PrefixArch::Win64,
            ..Default::default()
        };
        let wine_bin = Path::new("/tmp/runners/wine-9.0/bin/wine");
        let native_hook = Path::new("/opt/lunahook/lunahook-linux");

        let plan = build_texthooker_plan_with_base(
            native_hook,
            Some("game.exe"),
            None,
            &prefix,
            HashMap::from([("WINEPREFIX".into(), prefix.path.clone())]),
            wine_bin,
            &HashMap::new(),
            true,
        )
        .unwrap();

        assert_eq!(plan.argv, vec!["/opt/lunahook/lunahook-linux"]);
        assert!(plan.attached_target.is_none());
        assert!(!plan.env.contains_key("PROTON_VERB"));
    }
}
