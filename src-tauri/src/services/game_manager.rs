use crate::{
    prelude::{Fetchable, Result},
    services::{
        discord::DiscordGameDetails,
        launchers::{
            self, LaunchCommandPreview, LaunchLogManager, LaunchOptions, LaunchedProcess,
        },
        playtime,
        state::{GameState, ManagedState},
        stores::{
            games::{Game, GamesStore, LaunchTarget},
            prefixes::PrefixesStore,
        },
        system::SystemService,
    },
};
use anyhow::{anyhow, Context};
use log::error;
use serde_json::json;
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};
use tauri::{AppHandle, Emitter, Manager};

pub struct GameManager<'a> {
    app_handle: &'a AppHandle,
}

impl<'a> GameManager<'a> {
    pub fn new(app_handle: &'a AppHandle) -> Self {
        Self { app_handle }
    }

    pub async fn open(&self, game_id: String) -> Result<()> {
        self.open_with_options(game_id, LaunchOptions::default())
            .await
    }

    pub async fn open_with_options(&self, game_id: String, options: LaunchOptions) -> Result<()> {
        let (already_running, settings) = {
            let managed = self.app_handle.state::<ManagedState>();
            let state = managed.lock()?;
            (state.game.is_some(), state.settings.clone())
        };

        if already_running {
            anyhow::bail!("A game session is already running. Close it first before starting another.");
        }

        let store = GamesStore::new(self.app_handle)?;
        let game = store
            .get(&game_id)
            .context(format!("Game not found in store: {}", game_id))?;

        let effective_target = match options.prefix_override {
            Some(ref prefix_name) if !prefix_name.trim().is_empty() => {
                LaunchTarget::Prefix(prefix_name.trim().to_string())
            }
            _ => game.launch_config.target.clone(),
        };

        let launched = match effective_target {
            LaunchTarget::Native => {
                launchers::launch_native_game(self.app_handle, &game_id, &game, &settings, &options)
                    .await?
            }
            LaunchTarget::Prefix(prefix_name) => {
                #[cfg(target_os = "linux")]
                {
                    let prefixes_store = PrefixesStore::new(self.app_handle)?;
                    let prefix = prefixes_store
                        .get(&prefix_name)?
                        .ok_or_else(|| anyhow!("Prefix '{}' not found.", prefix_name))?;
                    launchers::wine::launch_wine_game(
                        self.app_handle,
                        &game_id,
                        &game,
                        &prefix,
                        &settings,
                        &options,
                    )
                    .await?
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _ = prefix_name;
                    anyhow::bail!("Wine and Proton prefix launching is only supported on Linux.");
                }
            }
            LaunchTarget::Emulator(platform) => {
                launchers::emulator::launch_emulator_game(
                    self.app_handle,
                    &game_id,
                    &game,
                    platform,
                    &settings,
                    &options,
                )
                .await?
            }
        };

        self.spawn_monitor(game_id, game, launched);
        Ok(())
    }

    pub fn preview_command(
        &self,
        game_id: &str,
        options: LaunchOptions,
    ) -> Result<LaunchCommandPreview> {
        let settings = {
            let managed = self.app_handle.state::<ManagedState>();
            let state = managed.lock()?;
            state.settings.clone()
        };

        let store = GamesStore::new(self.app_handle)?;
        let game = store
            .get(game_id)
            .context(format!("Game not found in store: {}", game_id))?;

        let effective_target = match options.prefix_override {
            Some(ref prefix_name) if !prefix_name.trim().is_empty() => {
                LaunchTarget::Prefix(prefix_name.trim().to_string())
            }
            _ => game.launch_config.target.clone(),
        };

        match effective_target {
            LaunchTarget::Native => launchers::preview_native_launch(&game, &settings, &options),
            LaunchTarget::Prefix(prefix_name) => {
                let prefixes_store = PrefixesStore::new(self.app_handle)?;
                let prefix = prefixes_store
                    .get(&prefix_name)?
                    .ok_or_else(|| anyhow!("Prefix '{}' not found.", prefix_name))?;
                launchers::wine::preview_wine_launch(&game, &prefix, &settings, &options)
            }
            LaunchTarget::Emulator(platform) => launchers::emulator::preview_emulator_launch(
                self.app_handle,
                game_id,
                &game,
                platform,
                &settings,
                &options,
            ),
        }
    }

    pub fn close(&self) -> Result<()> {
        let (pid, launcher_pid, graceful_shutdown) = {
            let managed = self.app_handle.state::<ManagedState>();
            let state = managed.lock()?;
            match state.game {
                Some(ref game) => (game.pid, game.launcher_pid, game.graceful_shutdown),
                None => return Ok(()),
            }
        };

        #[cfg(unix)]
        if let Some(pgid) = launcher_pid {
            if pgid > 0 {
                let pgid_arg = format!("-{}", pgid);
                let _ = std::process::Command::new("kill")
                    .args(["-TERM", &pgid_arg])
                    .status();

                let poll_iters = if graceful_shutdown { 60 } else { 8 };
                for _ in 0..poll_iters {
                    let mut sys = System::new_with_specifics(
                        RefreshKind::nothing().with_processes(ProcessRefreshKind::everything()),
                    );
                    sys.refresh_processes_specifics(
                        ProcessesToUpdate::Some(&[Pid::from_u32(pid), Pid::from_u32(pgid)]),
                        true,
                        ProcessRefreshKind::everything(),
                    );
                    if sys.process(Pid::from_u32(pid)).is_none()
                        && sys.process(Pid::from_u32(pgid)).is_none()
                    {
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }

                let _ = std::process::Command::new("kill")
                    .args(["-KILL", &pgid_arg])
                    .status();
            }
        }

        #[cfg(not(unix))]
        let _ = (launcher_pid, graceful_shutdown);

        let mut system = System::new_all();
        system.refresh_all();

        if let Some(process) = system.process(Pid::from_u32(pid)) {
            if process.kill() {
                process.wait();
            }
        }
        Ok(())
    }

    fn spawn_monitor(&self, game_id: String, game: Game, mut launched: LaunchedProcess) {
        let app_handle = self.app_handle.clone();
        tauri::async_runtime::spawn(async move {
            let has_override = launched
                .override_process_path
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let detect_needle = launched
                .override_process_path
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    if game.process_file_path.trim().is_empty() {
                        game.exe_file_path.clone()
                    } else {
                        game.process_file_path.clone()
                    }
                });
            let secondary_needle = if !has_override
                && !game.exe_file_path.trim().is_empty()
                && game.exe_file_path.trim() != detect_needle.trim()
            {
                Some(game.exe_file_path.trim().to_string())
            } else {
                None
            };
            let expected_game_dir = if launched.active_prefix_path.is_none() && !has_override {
                launched
                    .exit_script_cwd
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| {
                        std::path::Path::new(game.exe_file_path.trim())
                            .parent()
                            .and_then(|p| p.to_str())
                            .map(String::from)
                    })
            } else {
                None
            };

            let (pid, reason) = Self::find_pid(
                &app_handle,
                &game_id,
                &detect_needle,
                secondary_needle.as_deref(),
                launched.active_prefix_path.as_deref(),
                expected_game_dir.as_deref(),
                launched.launcher_pid,
                launched.use_launcher_pid_fallback,
                &mut launched.exit_rx,
            )
            .await;

            let Some(pid) = pid else {
                let reason = reason.unwrap_or_else(|| {
                    "Check Launch & Runtime → Launch Logs for details.".to_string()
                });
                error!(
                    "Timeout or early exit: couldn't find process for {} ({})",
                    game_id, reason
                );
                if let Err(e) = app_handle.emit(
                    "game_not_detected",
                    json!({
                        "id": game_id,
                        "title": game.title,
                        "reason": reason,
                    }),
                ) {
                    error!("Error emitting game_not_detected event: {}", e);
                }
                return;
            };

            Self::set_game_state(
                &app_handle,
                &game_id,
                &game,
                pid,
                &detect_needle,
                secondary_needle,
                expected_game_dir,
                &launched,
            );
            Self::start_tracking(&app_handle, &game_id);
        });
    }

    fn find_by_needles(
        primary: &str,
        secondary: Option<&str>,
        expected_wineprefix: Option<&str>,
    ) -> Option<Pid> {
        SystemService::get_pid_from_process_path_scoped(primary, expected_wineprefix).or_else(|| {
            secondary
                .and_then(|sec| SystemService::get_pid_from_process_path_scoped(sec, expected_wineprefix))
        })
    }

    fn is_launcher_alive(
        launcher_pid: Option<u32>,
        exit_rx: &Option<tokio::sync::watch::Receiver<Option<i32>>>,
    ) -> Option<Pid> {
        let lpid = launcher_pid?;
        let still_unexited = exit_rx
            .as_ref()
            .map(|rx| rx.borrow().is_none())
            .unwrap_or(true);
        if !still_unexited {
            return None;
        }
        let target = Pid::from_u32(lpid);
        let mut sys = System::new_with_specifics(
            RefreshKind::nothing().with_processes(ProcessRefreshKind::everything()),
        );
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[target]),
            true,
            ProcessRefreshKind::everything(),
        );
        sys.process(target).map(|_| target)
    }

    fn build_not_detected_reason(
        app_handle: &AppHandle,
        game_id: &str,
        exit_code: Option<i32>,
    ) -> String {
        let logs = app_handle.state::<LaunchLogManager>().get_logs(game_id);
        let last_error_line = logs
            .iter()
            .rev()
            .find(|entry| entry.stream == "stderr" && !entry.line.trim().is_empty())
            .or_else(|| {
                logs.iter()
                    .rev()
                    .find(|entry| entry.stream == "stdout" && !entry.line.trim().is_empty())
            })
            .map(|entry| entry.line.trim().to_string());

        match (exit_code, last_error_line) {
            (Some(code), Some(line)) => format!(
                "Launcher exited with code {}: {}. Check Launch & Runtime → Launch Logs.",
                code, line
            ),
            (Some(code), None) => format!(
                "Launcher exited with code {} before the game process appeared. Check Launch & Runtime → Launch Logs.",
                code
            ),
            (None, Some(line)) => format!(
                "Timed out waiting for game process ({}). Check Launch & Runtime → Launch Logs.",
                line
            ),
            (None, None) => {
                "Timed out waiting for game process. Check Launch & Runtime → Launch Logs."
                    .to_string()
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn find_pid(
        app_handle: &AppHandle,
        game_id: &str,
        process_path: &str,
        secondary_process_path: Option<&str>,
        expected_wineprefix: Option<&str>,
        expected_game_dir: Option<&str>,
        launcher_pid: Option<u32>,
        use_launcher_pid_fallback: bool,
        exit_rx: &mut Option<tokio::sync::watch::Receiver<Option<i32>>>,
    ) -> (Option<Pid>, Option<String>) {
        let max_attempts = 120u16; // 120 * 500ms = 60 seconds
        let fallback_start = if use_launcher_pid_fallback { 3 } else { 10 };
        for attempt in 1..=max_attempts {
            if let Some(pid) =
                Self::find_by_needles(process_path, secondary_process_path, expected_wineprefix)
            {
                return (Some(pid), None);
            }

            if attempt >= fallback_start {
                if let Some(pid) = SystemService::find_fallback_game_pid(
                    launcher_pid,
                    expected_wineprefix,
                    expected_game_dir,
                ) {
                    app_handle.state::<LaunchLogManager>().push(
                        app_handle,
                        game_id,
                        "system",
                        format!(
                            "Detected running game process PID {} via fallback discovery.",
                            pid.as_u32()
                        ),
                    );
                    return (Some(pid), None);
                }
            }

            if (use_launcher_pid_fallback && attempt >= 3) || attempt >= 30 {
                if let Some(target) = Self::is_launcher_alive(launcher_pid, exit_rx) {
                    if !use_launcher_pid_fallback {
                        app_handle.state::<LaunchLogManager>().push(
                            app_handle,
                            game_id,
                            "system",
                            format!(
                                "Launcher PID {} is still active; tracking it while waiting for game process.",
                                target.as_u32()
                            ),
                        );
                    }
                    return (Some(target), None);
                }
            }

            if let Some(rx) = exit_rx {
                let exit_code = *rx.borrow();
                if let Some(code) = exit_code {
                    if code != 0 || attempt >= 20 {
                        app_handle.state::<LaunchLogManager>().push(
                            app_handle,
                            game_id,
                            "system",
                            format!(
                                "Launcher exited with code {} before game process was detected; performing final check...",
                                code
                            ),
                        );
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        let final_pid = Self::find_by_needles(
                            process_path,
                            secondary_process_path,
                            expected_wineprefix,
                        )
                        .or_else(|| {
                            SystemService::find_fallback_game_pid(
                                launcher_pid,
                                expected_wineprefix,
                                expected_game_dir,
                            )
                        });
                        if let Some(pid) = final_pid {
                            return (Some(pid), None);
                        }
                        return (
                            None,
                            Some(Self::build_not_detected_reason(
                                app_handle,
                                game_id,
                                Some(code),
                            )),
                        );
                    }
                }
            }

            if attempt == max_attempts {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        (
            None,
            Some(Self::build_not_detected_reason(app_handle, game_id, None)),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn set_game_state(
        app_handle: &AppHandle,
        game_id: &str,
        game: &Game,
        pid: Pid,
        detect_needle: &str,
        secondary_process_path: Option<String>,
        game_dir: Option<String>,
        launched: &LaunchedProcess,
    ) {
        let managed = app_handle.state::<ManagedState>();
        let mut state = match managed.lock() {
            Ok(s) => s,
            Err(e) => {
                error!("Failed to lock state: {}", e);
                return;
            }
        };

        state.game = Some(GameState {
            pid: pid.as_u32(),
            launcher_pid: launched.launcher_pid,
            id: game_id.to_string(),
            process_file_path: detect_needle.to_string(),
            secondary_process_path,
            game_dir,
            active_prefix_path: launched.active_prefix_path.clone(),
            active_prefix_name: launched.active_prefix_name.clone(),
            exit_script: launched.exit_script.clone(),
            exit_script_cwd: launched.exit_script_cwd.clone(),
            graceful_shutdown: launched.graceful_shutdown,
            ..Default::default()
        });

        let settings = state.settings.clone();

        if let Some(pres) = &mut state.presence {
            let title = match &game.alt_title {
                Fetchable::Available(alt) if settings.use_jp_for_title_time => alt.clone(),
                _ => game.title.clone(),
            };
            let _ = pres.set_presence(DiscordGameDetails {
                id: game_id.to_string(),
                title,
                image_url: game.image_url.clone(),
                nsfw_mode: game.is_nsfw && settings.disable_presence_on_nsfw,
                show_chars: settings.show_chars_in_presence,
                chars_read: game.chars_read,
                today_playtime: game.today_playtime,
            });
        }
    }

    fn start_tracking(app_handle: &AppHandle, game_id: &str) {
        let store = match GamesStore::new(app_handle) {
            Ok(s) => s,
            Err(e) => {
                error!("Failed to access store: {}", e);
                return;
            }
        };

        playtime::ProcessMonitor::spawn(app_handle);

        if let Err(e) = store.set_first_played(game_id) {
            error!("Error setting first played for {}: {}", game_id, e);
        }

        if let Err(e) = app_handle.emit("current_game", json!({"id": game_id, "status": "playing"}))
        {
            error!("Error emitting current_game event: {}", e);
        }

        #[cfg(target_os = "linux")]
        Self::maybe_schedule_texthooker_autolaunch(app_handle, game_id);
    }

    #[cfg(target_os = "linux")]
    fn maybe_schedule_texthooker_autolaunch(app_handle: &AppHandle, game_id: &str) {
        let (texthooker_settings, active_prefix_opt) = {
            let managed = app_handle.state::<ManagedState>();
            let Ok(lock) = managed.lock() else {
                return;
            };
            let active_prefix = lock
                .game
                .as_ref()
                .filter(|g| g.id == game_id)
                .and_then(|g| g.active_prefix_name.clone());
            (lock.settings.texthooker.clone(), active_prefix)
        };

        if !texthooker_settings.enabled || !texthooker_settings.auto_launch {
            return;
        }

        let Some(prefix_name) = active_prefix_opt.filter(|p| !p.trim().is_empty()) else {
            return;
        };

        let Ok(store) = GamesStore::new(app_handle) else {
            return;
        };
        let Some(game) = store.get(game_id) else {
            return;
        };

        if launchers::texthooker::resolve_texthooker_path(&game, &texthooker_settings).is_none() {
            return;
        }

        let app = app_handle.clone();
        let gid = game_id.to_string();
        let delay = texthooker_settings.auto_launch_delay_secs.min(60);

        tauri::async_runtime::spawn(async move {
            if delay > 0 {
                tokio::time::sleep(Duration::from_secs(delay as u64)).await;
            }

            let still_running = {
                let managed = app.state::<ManagedState>();
                managed
                    .lock()
                    .ok()
                    .and_then(|lock| lock.game.as_ref().map(|g| g.id == gid))
                    .unwrap_or(false)
            };

            if !still_running {
                return;
            }

            if let Err(err) = launchers::texthooker::launch_texthooker(&app, &gid, Some(&prefix_name)).await {
                let msg = format!("{:#}", err);
                app.state::<LaunchLogManager>().push(
                    &app,
                    &gid,
                    "stderr",
                    format!("[texthooker] Auto-launch failed: {}", msg),
                );
                let _ = app.emit(
                    "texthooker_error",
                    json!({
                        "game_id": gid,
                        "error": msg,
                    }),
                );
            }
        });
    }
}
