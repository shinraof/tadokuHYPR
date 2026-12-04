use crate::prelude::Result;
use crate::services::launchers::{
    format_command_line, parse_pre_launch_tokens, resolve_exe_and_lnk_args,
    run_pre_launch_script, spawn_logged_process, split_args, LaunchCommandPreview, LaunchLogManager,
    LaunchOptions, LaunchedProcess,
};
use crate::services::runtime::prefixes;
use crate::services::runtime::runners::RunnerKind;
use crate::services::runtime::{clean_env, command_available_on_path};
use crate::services::stores::games::Game;
use crate::services::stores::prefixes::PrefixRecord;
use crate::services::stores::settings::Settings;
use anyhow::Context;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Copy)]
pub struct AvailableWineTools {
    pub umu_run: bool,
    pub gamescope: bool,
    pub firejail: bool,
}

impl AvailableWineTools {
    pub fn detect() -> Self {
        Self {
            umu_run: command_available_on_path("umu-run"),
            gamescope: command_available_on_path("gamescope"),
            firejail: command_available_on_path("firejail"),
        }
    }
}

pub struct WineLaunchPlan {
    pub argv: Vec<String>,
    pub working_dir: PathBuf,
    pub env: HashMap<String, String>,
    pub display_env: Vec<(String, String)>,
    pub warnings: Vec<String>,
}

pub fn merge_dll_overrides(
    existing: Option<&str>,
    overrides: &HashMap<String, String>,
) -> String {
    let mut merged: BTreeMap<String, String> = BTreeMap::new();

    if let Some(raw) = existing {
        for part in raw.split(';') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((dll, mode)) = trimmed.split_once('=') {
                let d = dll.trim();
                let m = mode.trim();
                if !d.is_empty() {
                    merged.insert(d.to_string(), m.to_string());
                }
            } else {
                merged.insert(trimmed.to_string(), String::new());
            }
        }
    }

    for (dll, mode) in overrides {
        let d = dll.trim();
        let m = mode.trim();
        if !d.is_empty() && !m.is_empty() {
            merged.insert(d.to_string(), m.to_string());
        }
    }

    merged
        .into_iter()
        .map(|(d, m)| {
            if m.is_empty() {
                d
            } else {
                format!("{}={}", d, m)
            }
        })
        .collect::<Vec<_>>()
        .join(";")
}

pub fn build_wine_launch_plan_with_base(
    game: &Game,
    prefix: &PrefixRecord,
    base_env: HashMap<String, String>,
    runner_cmd: Vec<String>,
    settings: &Settings,
    options: &LaunchOptions,
    tools: AvailableWineTools,
) -> Result<WineLaunchPlan> {
    let (exe_path, lnk_args) = resolve_exe_and_lnk_args(&game.exe_file_path)?;
    let working_dir = exe_path
        .parent()
        .context("Failed to resolve executable parent directory")?
        .to_path_buf();

    let mut env = base_env;
    let mut warnings = Vec::new();
    let mut display_keys: HashSet<String> = HashSet::from([
        "WINEPREFIX".to_string(),
        "WINE".to_string(),
        "WINEARCH".to_string(),
        "PROTONPATH".to_string(),
        "GAMEID".to_string(),
        "STORE".to_string(),
        "WINEDLLOVERRIDES".to_string(),
    ]);

    if prefix.runner_type == RunnerKind::Proton {
        if !tools.umu_run {
            warnings.push("'umu-run' was not found on PATH (required for Proton runners).".into());
        }
        if !game.launch_config.umu_gameid.trim().is_empty() {
            env.insert(
                "GAMEID".into(),
                game.launch_config.umu_gameid.trim().to_string(),
            );
        }
        if !game.launch_config.umu_store.trim().is_empty() {
            env.insert(
                "STORE".into(),
                game.launch_config.umu_store.trim().to_string(),
            );
        }
    }

    let (pre_env, pre_cmd) = parse_pre_launch_tokens(&game.launch_config.pre_launch_args);
    for (k, v) in pre_env {
        display_keys.insert(k.clone());
        env.insert(k, v);
    }

    for (k, v) in &game.launch_config.env_vars {
        let trimmed_k = k.trim();
        if !trimmed_k.is_empty() {
            display_keys.insert(trimmed_k.to_string());
            env.insert(trimmed_k.to_string(), v.clone());
        }
    }

    if let Some(ref overrides) = options.env_overrides {
        for (k, v) in overrides {
            let trimmed_k = k.trim();
            if !trimmed_k.is_empty() {
                display_keys.insert(trimmed_k.to_string());
                env.insert(trimmed_k.to_string(), v.clone());
            }
        }
    }

    if !game.launch_config.dll_overrides.is_empty() {
        let merged = merge_dll_overrides(
            env.get("WINEDLLOVERRIDES").map(String::as_str),
            &game.launch_config.dll_overrides,
        );
        if !merged.is_empty() {
            env.insert("WINEDLLOVERRIDES".into(), merged);
            display_keys.insert("WINEDLLOVERRIDES".into());
        }
    }

    let mut argv = Vec::new();
    argv.extend(pre_cmd);

    if game.launch_config.disable_network {
        if !tools.firejail {
            warnings.push("'firejail' was not found on PATH.".into());
        }
        argv.push("firejail".into());
        argv.push("--noprofile".into());
        argv.push("--net=none".into());
        argv.push("--".into());
    }

    let effective_gamescope = options
        .gamescope_override
        .as_ref()
        .unwrap_or(&game.launch_config.gamescope);

    if effective_gamescope.enabled {
        if !tools.gamescope {
            warnings.push("'gamescope' was not found on PATH.".into());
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

    argv.extend(runner_cmd);
    argv.push(exe_path.to_string_lossy().into_owned());
    argv.extend(lnk_args);
    argv.extend(split_args(&game.launch_config.args));

    let mut display_sorted: Vec<String> = display_keys.into_iter().collect();
    display_sorted.sort();
    let display_env = display_sorted
        .into_iter()
        .filter_map(|k| env.get(&k).map(|v| (k, v.clone())))
        .collect();

    Ok(WineLaunchPlan {
        argv,
        working_dir,
        env,
        display_env,
        warnings,
    })
}

pub fn build_wine_launch_plan(
    game: &Game,
    prefix: &PrefixRecord,
    settings: &Settings,
    options: &LaunchOptions,
    check_runner_on_disk: bool,
) -> Result<WineLaunchPlan> {
    let tools = AvailableWineTools::detect();
    match prefixes::build_prefix_env(prefix) {
        Ok((base_env, runner_cmd, _wine_bin)) => build_wine_launch_plan_with_base(
            game,
            prefix,
            base_env,
            runner_cmd,
            settings,
            options,
            tools,
        ),
        Err(err) => {
            if check_runner_on_disk {
                return Err(err);
            }
            let mut env = clean_env();
            env.insert("WINEPREFIX".into(), prefix.path.clone());
            let runner_cmd = match prefix.runner_type {
                RunnerKind::Proton => {
                    env.insert("PROTONPATH".into(), prefix.runner_path.clone());
                    env.insert("GAMEID".into(), "umu-default".into());
                    env.insert("STORE".into(), "none".into());
                    vec!["umu-run".to_string()]
                }
                RunnerKind::Wine => vec![prefixes::resolve_wine_bin(
                    PathBuf::from(&prefix.runner_path).as_path(),
                    RunnerKind::Wine,
                )
                .to_string_lossy()
                .into_owned()],
            };
            let mut plan = build_wine_launch_plan_with_base(
                game,
                prefix,
                env,
                runner_cmd,
                settings,
                options,
                tools,
            )?;
            plan.warnings.insert(0, format!("{:#}", err));
            Ok(plan)
        }
    }
}

pub fn preview_wine_launch(
    game: &Game,
    prefix: &PrefixRecord,
    settings: &Settings,
    options: &LaunchOptions,
) -> Result<LaunchCommandPreview> {
    let plan = build_wine_launch_plan(game, prefix, settings, options, false)?;
    Ok(LaunchCommandPreview {
        command_line: format_command_line(&plan.argv),
        argv: plan.argv,
        working_dir: plan.working_dir.to_string_lossy().into_owned(),
        effective_env: plan.display_env,
        warnings: plan.warnings,
    })
}

pub async fn launch_wine_game(
    app_handle: &AppHandle,
    game_id: &str,
    game: &Game,
    prefix: &PrefixRecord,
    settings: &Settings,
    options: &LaunchOptions,
) -> Result<LaunchedProcess> {
    let plan = build_wine_launch_plan(game, prefix, settings, options, true)?;

    if prefix.runner_type == RunnerKind::Proton && !command_available_on_path("umu-run") {
        anyhow::bail!("'umu-run' was not found on PATH (required to launch Proton prefixes).");
    }

    let effective_gamescope = options
        .gamescope_override
        .as_ref()
        .unwrap_or(&game.launch_config.gamescope);
    if effective_gamescope.enabled && !command_available_on_path("gamescope") {
        anyhow::bail!("Gamescope is enabled, but 'gamescope' was not found on PATH.");
    }
    if game.launch_config.disable_network && !command_available_on_path("firejail") {
        anyhow::bail!("Disable Network is enabled, but 'firejail' was not found on PATH.");
    }

    let cmd_str = format_command_line(&plan.argv);
    app_handle.state::<LaunchLogManager>().push(
        app_handle,
        game_id,
        "system",
        format!(
            "Launching '{}' via prefix '{}' ({}{}): {}",
            game.title,
            prefix.name,
            match prefix.runner_type {
                RunnerKind::Proton => "Proton",
                RunnerKind::Wine => "Wine",
            },
            if options.is_test_launch { ", test mode" } else { "" },
            cmd_str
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
        active_prefix_path: Some(prefix.path.clone()),
        active_prefix_name: Some(prefix.name.clone()),
        exit_script: if game.launch_config.exit_script.trim().is_empty() {
            None
        } else {
            Some(game.launch_config.exit_script.clone())
        },
        exit_script_cwd: Some(plan.working_dir.to_string_lossy().into_owned()),
        exit_rx: Some(exit_rx),
        override_process_path: None,
        use_launcher_pid_fallback: false,
        graceful_shutdown: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::stores::games::{GameLaunchConfig, GamescopeConfig};
    use crate::services::stores::prefixes::PrefixArch;

    #[test]
    fn merges_dll_overrides_deterministically() {
        let mut overrides = HashMap::new();
        overrides.insert("d3d11".into(), "n,b".into());
        overrides.insert("quartz".into(), "n".into());

        let merged = merge_dll_overrides(Some("d3d11=b;winmm=n,b"), &overrides);
        assert_eq!(merged, "d3d11=n,b;quartz=n;winmm=n,b");
    }

    #[test]
    fn parses_leading_pre_launch_env_tokens_before_commands() {
        let (env, cmd) = parse_pre_launch_tokens(
            "DXVK_ASYNC=1 PROTON_LOG=1 gamemoderun mangohud --dlsym",
        );
        assert_eq!(
            env,
            vec![
                ("DXVK_ASYNC".into(), "1".into()),
                ("PROTON_LOG".into(), "1".into())
            ]
        );
        assert_eq!(cmd, vec!["gamemoderun", "mangohud", "--dlsym"]);
    }

    #[test]
    fn builds_proton_launch_plan_with_wrappers_defaults_and_overrides() {
        let mut dll_overrides = HashMap::new();
        dll_overrides.insert("quartz".into(), "n,b".into());

        let mut env_vars = HashMap::new();
        env_vars.insert("LANG".into(), "ja_JP.UTF-8".into());
        env_vars.insert("CUSTOM_FLAG".into(), "saved".into());

        let game = Game {
            title: "Test VN".into(),
            exe_file_path: "/tmp/games/TestVN/game.exe".into(),
            process_file_path: "/tmp/games/TestVN/game.exe".into(),
            launch_config: GameLaunchConfig {
                env_vars,
                dll_overrides,
                args: "-fullscreen".into(),
                pre_launch_args: "FOO=bar gamemoderun".into(),
                gamescope: GamescopeConfig {
                    enabled: true,
                    parameters: String::new(),
                },
                umu_gameid: "umu-test-vn".into(),
                umu_store: "gog".into(),
                disable_network: true,
                ..Default::default()
            },
            ..Default::default()
        };

        let prefix = PrefixRecord {
            name: "ge-test".into(),
            path: "/tmp/prefixes/ge-test".into(),
            runner_path: "/tmp/runners/GE-Proton".into(),
            runner_type: RunnerKind::Proton,
            arch: PrefixArch::Win64,
            ..Default::default()
        };

        let settings = Settings {
            gamescope_default_params: "-W 1920 -H 1080 -f".into(),
            ..Default::default()
        };

        let mut env_overrides = HashMap::new();
        env_overrides.insert("CUSTOM_FLAG".into(), "tested".into());

        let options = LaunchOptions {
            prefix_override: Some("ge-test".into()),
            env_overrides: Some(env_overrides),
            gamescope_override: None,
            is_test_launch: true,
        };

        let base_env = HashMap::from([
            ("WINEPREFIX".into(), prefix.path.clone()),
            ("PROTONPATH".into(), prefix.runner_path.clone()),
            ("GAMEID".into(), "umu-default".into()),
            ("STORE".into(), "none".into()),
        ]);

        let plan = build_wine_launch_plan_with_base(
            &game,
            &prefix,
            base_env,
            vec!["umu-run".into()],
            &settings,
            &options,
            AvailableWineTools {
                umu_run: true,
                gamescope: true,
                firejail: true,
            },
        )
        .unwrap();

        assert_eq!(
            plan.argv,
            vec![
                "gamemoderun",
                "firejail",
                "--noprofile",
                "--net=none",
                "--",
                "gamescope",
                "-W",
                "1920",
                "-H",
                "1080",
                "-f",
                "--",
                "umu-run",
                "/tmp/games/TestVN/game.exe",
                "-fullscreen",
            ]
        );
        assert_eq!(plan.env.get("GAMEID").map(String::as_str), Some("umu-test-vn"));
        assert_eq!(plan.env.get("STORE").map(String::as_str), Some("gog"));
        assert_eq!(plan.env.get("FOO").map(String::as_str), Some("bar"));
        assert_eq!(
            plan.env.get("CUSTOM_FLAG").map(String::as_str),
            Some("tested")
        );
        assert_eq!(
            plan.env.get("WINEDLLOVERRIDES").map(String::as_str),
            Some("quartz=n,b")
        );
        assert!(plan.warnings.is_empty());
    }
}
