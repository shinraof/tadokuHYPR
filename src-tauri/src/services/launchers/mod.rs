pub mod emulator;
pub mod texthooker;
pub mod wine;

use crate::prelude::Result;
use crate::services::runtime;
use crate::services::stores::games::{Game, GamescopeConfig};
use crate::services::stores::settings::Settings;
use anyhow::Context;
use chrono::Local;
use lnk::encoding::WINDOWS_1252;
use log::{debug, error};
use serde::Serialize;
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::watch;

const MAX_LOG_LINES_PER_GAME: usize = 1000;

#[derive(Serialize, Debug, Clone)]
pub struct LaunchLogEntry {
    pub timestamp: String,
    pub stream: String,
    pub line: String,
}

#[derive(Default)]
pub struct LaunchLogManager {
    logs: Mutex<HashMap<String, VecDeque<LaunchLogEntry>>>,
}

impl LaunchLogManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(
        &self,
        app_handle: &AppHandle,
        game_id: &str,
        stream: &str,
        line: impl Into<String>,
    ) {
        let entry = LaunchLogEntry {
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            stream: stream.to_string(),
            line: line.into(),
        };

        if let Ok(mut map) = self.logs.lock() {
            let buf = map.entry(game_id.to_string()).or_default();
            if buf.len() >= MAX_LOG_LINES_PER_GAME {
                buf.pop_front();
            }
            buf.push_back(entry.clone());
        }

        let _ = app_handle.emit(
            "game_launch_log",
            json!({
                "game_id": game_id,
                "timestamp": entry.timestamp,
                "stream": entry.stream,
                "line": entry.line,
            }),
        );
    }

    pub fn get_logs(&self, game_id: &str) -> Vec<LaunchLogEntry> {
        self.logs
            .lock()
            .ok()
            .and_then(|map| map.get(game_id).map(|dq| dq.iter().cloned().collect()))
            .unwrap_or_default()
    }

    pub fn clear(&self, game_id: &str) {
        if let Ok(mut map) = self.logs.lock() {
            map.remove(game_id);
        }
    }
}

#[derive(Default, Debug, Clone)]
pub struct LaunchOptions {
    pub prefix_override: Option<String>,
    pub env_overrides: Option<HashMap<String, String>>,
    pub gamescope_override: Option<GamescopeConfig>,
    pub is_test_launch: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct LaunchCommandPreview {
    pub command_line: String,
    pub argv: Vec<String>,
    pub working_dir: String,
    pub effective_env: Vec<(String, String)>,
    pub warnings: Vec<String>,
}

pub struct LaunchedProcess {
    pub launcher_pid: Option<u32>,
    pub active_prefix_path: Option<String>,
    pub active_prefix_name: Option<String>,
    pub exit_script: Option<String>,
    pub exit_script_cwd: Option<String>,
    pub exit_rx: Option<watch::Receiver<Option<i32>>>,
    pub override_process_path: Option<String>,
    pub use_launcher_pid_fallback: bool,
    pub graceful_shutdown: bool,
}

pub fn split_args(args_str: &str) -> Vec<String> {
    let trimmed = args_str.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    #[cfg(target_os = "windows")]
    {
        winsplit::split(trimmed)
    }

    #[cfg(not(target_os = "windows"))]
    {
        shell_words::split(trimmed)
            .unwrap_or_else(|_| trimmed.split_whitespace().map(String::from).collect())
    }
}

pub fn parse_pre_launch_tokens(raw: &str) -> (Vec<(String, String)>, Vec<String>) {
    let tokens = split_args(raw);
    let mut env_pairs = Vec::new();
    let mut cmd_tokens = Vec::new();
    let mut scanning_env = true;

    for token in tokens {
        if scanning_env {
            if let Some((k, v)) = token.split_once('=') {
                let valid_key = !k.is_empty()
                    && !k.starts_with(|c: char| c.is_ascii_digit())
                    && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                if valid_key {
                    env_pairs.push((k.to_string(), v.to_string()));
                    continue;
                }
            }
            scanning_env = false;
        }
        cmd_tokens.push(token);
    }

    (env_pairs, cmd_tokens)
}

pub fn format_command_line(argv: &[String]) -> String {
    shell_words::join(argv.iter().map(String::as_str))
}

pub fn resolve_lnk(exe_path: &mut PathBuf, args: &mut String) -> anyhow::Result<()> {
    debug!("Handling .lnk file: {:?}", exe_path);

    let lnk = lnk::ShellLink::open(&exe_path, WINDOWS_1252)
        .context(format!("Error opening .lnk file {:?}", exe_path))?;

    *args = lnk
        .string_data()
        .command_line_arguments()
        .as_ref()
        .unwrap_or(&String::new())
        .to_owned();

    let mut resolved_path = None;

    if let Some(target) = lnk.link_target() {
        resolved_path = Some(PathBuf::from(target));
    }

    if resolved_path.is_none() {
        if let Some(rel_path) = lnk.string_data().relative_path() {
            if let Some(parent_dir) = exe_path.parent() {
                resolved_path = Some(parent_dir.join(rel_path));
            }
        }
    }

    let final_path = resolved_path.context(format!(
        "Could not resolve a valid target path in .lnk file: {:?}",
        exe_path
    ))?;

    *exe_path = dunce::canonicalize(&final_path).context(format!(
        "Error resolving canonical path for: {:?}",
        final_path
    ))?;

    debug!(
        "Successfully processed .lnk file. Resolved exe_path: {:?}, args: {:?}",
        exe_path, args
    );

    Ok(())
}

pub fn resolve_exe_and_lnk_args(raw_exe: &str) -> Result<(PathBuf, Vec<String>)> {
    let mut exe_path = PathBuf::from(raw_exe.trim());
    let mut lnk_args_str = String::new();
    if exe_path.extension().and_then(|e| e.to_str()).unwrap_or("") == "lnk" {
        resolve_lnk(&mut exe_path, &mut lnk_args_str)?;
    }
    Ok((exe_path, split_args(&lnk_args_str)))
}

fn log_system(app_handle: &AppHandle, game_id: &str, msg: impl Into<String>) {
    let logs = app_handle.state::<LaunchLogManager>();
    logs.push(app_handle, game_id, "system", msg);
}

pub async fn run_pre_launch_script(
    app_handle: &AppHandle,
    game_id: &str,
    script: &str,
    wait: bool,
    cwd: &Path,
    env: &HashMap<String, String>,
) -> Result<()> {
    let trimmed = script.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    log_system(
        app_handle,
        game_id,
        format!("Running pre-launch script (wait={}): {}", wait, trimmed),
    );

    #[cfg(unix)]
    let (shell_bin, shell_flag) = ("sh", "-c");
    #[cfg(windows)]
    let (shell_bin, shell_flag) = ("cmd", "/C");

    let mut cmd = tokio::process::Command::new(shell_bin);
    cmd.arg(shell_flag)
        .arg(trimmed)
        .current_dir(cwd)
        .envs(env)
        .stdin(Stdio::null());

    if wait {
        let output = cmd
            .output()
            .await
            .with_context(|| format!("Failed executing pre-launch script: {}", trimmed))?;
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if !line.trim().is_empty() {
                app_handle
                    .state::<LaunchLogManager>()
                    .push(app_handle, game_id, "stdout", line.to_string());
            }
        }
        for line in String::from_utf8_lossy(&output.stderr).lines() {
            if !line.trim().is_empty() {
                app_handle
                    .state::<LaunchLogManager>()
                    .push(app_handle, game_id, "stderr", line.to_string());
            }
        }
        if !output.status.success() {
            anyhow::bail!(
                "Pre-launch script exited with status {}",
                output.status
            );
        }
        log_system(app_handle, game_id, "Pre-launch script finished.");
    } else {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .with_context(|| format!("Failed spawning pre-launch script: {}", trimmed))?;
        let app_clone = app_handle.clone();
        let gid = game_id.to_string();
        tauri::async_runtime::spawn(async move {
            let status = child.wait().await;
            match status {
                Ok(s) => log_system(
                    &app_clone,
                    &gid,
                    format!("Background pre-launch script exited ({})", s),
                ),
                Err(e) => error!("Pre-launch script wait error: {}", e),
            }
        });
    }

    Ok(())
}

pub fn run_exit_script(
    app_handle: &AppHandle,
    game_id: &str,
    script: &str,
    cwd: Option<&str>,
) {
    let trimmed = script.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    let app = app_handle.clone();
    let gid = game_id.to_string();
    let cwd_opt = cwd.map(PathBuf::from);

    tauri::async_runtime::spawn(async move {
        log_system(&app, &gid, format!("Running exit script: {}", trimmed));

        #[cfg(unix)]
        let (shell_bin, shell_flag) = ("sh", "-c");
        #[cfg(windows)]
        let (shell_bin, shell_flag) = ("cmd", "/C");

        let mut cmd = tokio::process::Command::new(shell_bin);
        cmd.arg(shell_flag).arg(&trimmed).stdin(Stdio::null());
        if let Some(ref dir) = cwd_opt {
            if dir.exists() {
                cmd.current_dir(dir);
            }
        }

        match cmd.output().await {
            Ok(out) => {
                let logs = app.state::<LaunchLogManager>();
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    if !line.trim().is_empty() {
                        logs.push(&app, &gid, "stdout", line.to_string());
                    }
                }
                for line in String::from_utf8_lossy(&out.stderr).lines() {
                    if !line.trim().is_empty() {
                        logs.push(&app, &gid, "stderr", line.to_string());
                    }
                }
                logs.push(
                    &app,
                    &gid,
                    "system",
                    format!("Exit script finished ({})", out.status),
                );
            }
            Err(e) => {
                app.state::<LaunchLogManager>().push(
                    &app,
                    &gid,
                    "stderr",
                    format!("Failed running exit script: {}", e),
                );
            }
        }
    });
}

pub async fn spawn_logged_process(
    app_handle: &AppHandle,
    game_id: &str,
    argv: &[String],
    working_dir: &Path,
    env: &HashMap<String, String>,
    env_clear: bool,
) -> Result<(u32, watch::Receiver<Option<i32>>)> {
    if argv.is_empty() {
        anyhow::bail!("Cannot spawn process with empty argument list.");
    }

    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .current_dir(working_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if env_clear {
        cmd.env_clear();
    }
    cmd.envs(env);

    #[cfg(unix)]
    {
        cmd.process_group(0);
    }

    let mut child = cmd
        .spawn()
        .with_context(|| format!("Failed to spawn process '{}'", argv[0]))?;

    let child_pid = child
        .id()
        .ok_or_else(|| anyhow::anyhow!("Spawned process exited before PID could be read"))?;

    if let Some(stdout) = child.stdout.take() {
        let app = app_handle.clone();
        let gid = game_id.to_string();
        tauri::async_runtime::spawn(async move {
            let mut reader = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                app.state::<LaunchLogManager>()
                    .push(&app, &gid, "stdout", line);
            }
        });
    }

    if let Some(stderr) = child.stderr.take() {
        let app = app_handle.clone();
        let gid = game_id.to_string();
        tauri::async_runtime::spawn(async move {
            let mut reader = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                app.state::<LaunchLogManager>()
                    .push(&app, &gid, "stderr", line);
            }
        });
    }

    let (tx, rx) = watch::channel(None);
    let app = app_handle.clone();
    let gid = game_id.to_string();
    tauri::async_runtime::spawn(async move {
        match child.wait().await {
            Ok(status) => {
                let code = status.code().unwrap_or(-1);
                let _ = tx.send(Some(code));
                app.state::<LaunchLogManager>().push(
                    &app,
                    &gid,
                    "system",
                    format!("Process exited with status {}", status),
                );
            }
            Err(e) => {
                let _ = tx.send(Some(-1));
                app.state::<LaunchLogManager>().push(
                    &app,
                    &gid,
                    "stderr",
                    format!("Error waiting for child process: {}", e),
                );
            }
        }
    });

    Ok((child_pid, rx))
}

fn build_native_plan(
    game: &Game,
    settings: &Settings,
    options: &LaunchOptions,
) -> Result<LaunchCommandPreview> {
    let (exe_path, lnk_args) = resolve_exe_and_lnk_args(&game.exe_file_path)?;
    let working_dir = exe_path
        .parent()
        .context("Failed to get parent directory of executable")?
        .to_path_buf();

    let mut warnings = Vec::new();
    let mut env = runtime::clean_env();

    let (pre_env, pre_cmd) = parse_pre_launch_tokens(&game.launch_config.pre_launch_args);
    let mut highlight_keys: Vec<String> = Vec::new();
    for (k, v) in pre_env {
        highlight_keys.push(k.clone());
        env.insert(k, v);
    }
    for (k, v) in &game.launch_config.env_vars {
        highlight_keys.push(k.clone());
        env.insert(k.clone(), v.clone());
    }
    if let Some(ref overrides) = options.env_overrides {
        for (k, v) in overrides {
            highlight_keys.push(k.clone());
            env.insert(k.clone(), v.clone());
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
            if !runtime::command_available_on_path("firejail") {
                warnings.push("'firejail' was not found on PATH.".to_string());
            }
            argv.push("firejail".to_string());
            argv.push("--noprofile".to_string());
            argv.push("--net=none".to_string());
            argv.push("--".to_string());
        }

        if effective_gamescope.enabled {
            if !runtime::command_available_on_path("gamescope") {
                warnings.push("'gamescope' was not found on PATH.".to_string());
            }
            argv.push("gamescope".to_string());
            let params_str = if !effective_gamescope.parameters.trim().is_empty() {
                effective_gamescope.parameters.as_str()
            } else {
                settings.gamescope_default_params.as_str()
            };
            argv.extend(split_args(params_str));
            argv.push("--".to_string());
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = settings;
        if game.launch_config.disable_network {
            warnings.push("Network isolation (firejail) is only supported on Linux.".to_string());
        }
        if effective_gamescope.enabled {
            warnings.push("Gamescope is only supported on Linux.".to_string());
        }
    }

    argv.push(exe_path.to_string_lossy().into_owned());
    argv.extend(lnk_args);
    argv.extend(split_args(&game.launch_config.args));

    highlight_keys.sort();
    highlight_keys.dedup();
    let effective_env = highlight_keys
        .into_iter()
        .filter_map(|k| env.get(&k).map(|v| (k, v.clone())))
        .collect();

    Ok(LaunchCommandPreview {
        command_line: format_command_line(&argv),
        argv,
        working_dir: working_dir.to_string_lossy().into_owned(),
        effective_env,
        warnings,
    })
}

pub fn preview_native_launch(
    game: &Game,
    settings: &Settings,
    options: &LaunchOptions,
) -> Result<LaunchCommandPreview> {
    build_native_plan(game, settings, options)
}

pub async fn launch_native_game(
    app_handle: &AppHandle,
    game_id: &str,
    game: &Game,
    settings: &Settings,
    options: &LaunchOptions,
) -> Result<LaunchedProcess> {
    let preview = build_native_plan(game, settings, options)?;
    if let Some(first_warn) = preview.warnings.first() {
        #[cfg(target_os = "linux")]
        if game.launch_config.disable_network
            || options
                .gamescope_override
                .as_ref()
                .map(|g| g.enabled)
                .unwrap_or(game.launch_config.gamescope.enabled)
        {
            anyhow::bail!("{}", first_warn);
        }
        #[cfg(not(target_os = "linux"))]
        log_system(app_handle, game_id, format!("Warning: {}", first_warn));
    }

    let mut env = runtime::clean_env();
    for (k, v) in &preview.effective_env {
        env.insert(k.clone(), v.clone());
    }

    let working_dir = PathBuf::from(&preview.working_dir);
    app_handle.state::<LaunchLogManager>().push(
        app_handle,
        game_id,
        "system",
        format!(
            "Launching '{}' (native{}): {}",
            game.title,
            if options.is_test_launch { ", test" } else { "" },
            preview.command_line
        ),
    );

    run_pre_launch_script(
        app_handle,
        game_id,
        &game.launch_config.pre_launch_script,
        game.launch_config.pre_launch_script_wait,
        &working_dir,
        &env,
    )
    .await?;

    let (child_pid, exit_rx) = spawn_logged_process(
        app_handle,
        game_id,
        &preview.argv,
        &working_dir,
        &env,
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
        exit_script_cwd: Some(preview.working_dir),
        exit_rx: Some(exit_rx),
        override_process_path: None,
        use_launcher_pid_fallback: true,
        graceful_shutdown: false,
    })
}
