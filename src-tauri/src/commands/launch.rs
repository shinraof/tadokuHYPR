use crate::commands::cmd_result::CmdResult;
use crate::services::game_manager::GameManager;
use crate::services::launchers::emulator::{self, Pc98BiosStatus};
use crate::services::launchers::texthooker::TexthookerLaunchResult;
use crate::services::launchers::{
    LaunchCommandPreview, LaunchLogEntry, LaunchLogManager, LaunchOptions,
};
use crate::services::runtime::regedit::{
    self, DetectedRegistryKey, PrefixMigrationRequest, PrefixMigrationResult,
};
use crate::services::state::ManagedState;
use crate::services::stores::env_presets::{EnvPreset, EnvPresetsStore};
use crate::services::stores::games::{GameLaunchConfig, GamesStore, GamescopeConfig};
use crate::services::stores::settings::{
    EmulatorConfigEntry, EmulatorsSettings, Pc98EmulatorConfig, TexthookerSettings,
};
use anyhow::Context;
use std::collections::HashMap;
use tauri::{AppHandle, Manager};

#[tauri::command]
pub fn update_game_launch_config(
    app_handle: AppHandle,
    game_id: String,
    launch_config: GameLaunchConfig,
) -> CmdResult<()> {
    let store = GamesStore::new(&app_handle)?;
    store
        .update_game(&game_id, |g| g.launch_config = launch_config)
        .context("Failed to update game launch configuration")?;
    Ok(())
}

#[tauri::command]
pub async fn test_game_in_prefix(
    app_handle: AppHandle,
    game_id: String,
    prefix_name: String,
    env_overrides: Option<HashMap<String, String>>,
    gamescope_override: Option<GamescopeConfig>,
) -> CmdResult<()> {
    if prefix_name.trim().is_empty() {
        return Err(anyhow::anyhow!("Please select a prefix to test in.").into());
    }

    let options = LaunchOptions {
        prefix_override: Some(prefix_name),
        env_overrides,
        gamescope_override,
        is_test_launch: true,
    };

    GameManager::new(&app_handle)
        .open_with_options(game_id, options)
        .await
        .context("Failed to test-launch game in prefix")?;
    Ok(())
}

#[tauri::command]
pub fn preview_launch_command(
    app_handle: AppHandle,
    game_id: String,
    prefix_override: Option<String>,
    env_overrides: Option<HashMap<String, String>>,
    gamescope_override: Option<GamescopeConfig>,
) -> CmdResult<LaunchCommandPreview> {
    let options = LaunchOptions {
        prefix_override,
        env_overrides,
        gamescope_override,
        is_test_launch: false,
    };

    Ok(GameManager::new(&app_handle).preview_command(&game_id, options)?)
}

#[tauri::command]
pub fn get_game_launch_logs(
    app_handle: AppHandle,
    game_id: String,
) -> CmdResult<Vec<LaunchLogEntry>> {
    Ok(app_handle.state::<LaunchLogManager>().get_logs(&game_id))
}

#[tauri::command]
pub fn clear_game_launch_logs(app_handle: AppHandle, game_id: String) -> CmdResult<()> {
    app_handle.state::<LaunchLogManager>().clear(&game_id);
    Ok(())
}

#[tauri::command]
pub fn list_env_presets(app_handle: AppHandle) -> CmdResult<Vec<EnvPreset>> {
    let store = EnvPresetsStore::new(&app_handle)?;
    Ok(store.list_all()?)
}

#[tauri::command]
pub fn save_custom_env_preset(
    app_handle: AppHandle,
    preset: EnvPreset,
) -> CmdResult<Vec<EnvPreset>> {
    let store = EnvPresetsStore::new(&app_handle)?;
    Ok(store.save_custom(preset)?)
}

#[tauri::command]
pub fn delete_custom_env_preset(app_handle: AppHandle, key: String) -> CmdResult<Vec<EnvPreset>> {
    let store = EnvPresetsStore::new(&app_handle)?;
    Ok(store.delete_custom(&key)?)
}

#[tauri::command]
pub fn get_gamescope_default_params(app_handle: AppHandle) -> CmdResult<String> {
    let state = app_handle.state::<ManagedState>();
    let lock = state.lock()?;
    Ok(lock.settings.gamescope_default_params.clone())
}

#[tauri::command]
pub fn set_gamescope_default_params(app_handle: AppHandle, params: String) -> CmdResult<()> {
    let state = app_handle.state::<ManagedState>();
    let mut lock = state.lock()?;
    lock.update_settings(&app_handle, |s| {
        s.gamescope_default_params = params.trim().to_string();
    })
    .context("Failed to save default gamescope parameters")?;
    Ok(())
}

#[tauri::command]
pub fn detect_game_registry_keys(
    app_handle: AppHandle,
    game_id: String,
    prefix_name: Option<String>,
) -> CmdResult<Vec<DetectedRegistryKey>> {
    Ok(regedit::detect_game_registry_keys(
        &app_handle,
        &game_id,
        prefix_name.as_deref(),
    )?)
}

#[tauri::command]
pub async fn migrate_game_between_prefixes(
    app_handle: AppHandle,
    request: PrefixMigrationRequest,
) -> CmdResult<PrefixMigrationResult> {
    Ok(regedit::migrate_game_between_prefixes(&app_handle, request).await?)
}

#[tauri::command]
pub fn get_texthooker_settings(app_handle: AppHandle) -> CmdResult<TexthookerSettings> {
    let state = app_handle.state::<ManagedState>();
    let lock = state.lock()?;
    Ok(lock.settings.texthooker.clone())
}

#[tauri::command]
pub fn set_texthooker_settings(
    app_handle: AppHandle,
    texthooker: TexthookerSettings,
) -> CmdResult<()> {
    let cleaned = TexthookerSettings {
        enabled: texthooker.enabled,
        path: texthooker.path.trim().to_string(),
        auto_launch: texthooker.auto_launch,
        auto_launch_delay_secs: texthooker.auto_launch_delay_secs.min(60),
        auto_attach_textractor: texthooker.auto_attach_textractor,
    };

    let state = app_handle.state::<ManagedState>();
    let mut lock = state.lock()?;
    lock.update_settings(&app_handle, |s| s.texthooker = cleaned)
        .context("Failed to save texthooker settings")?;
    Ok(())
}

#[tauri::command]
pub async fn launch_texthooker(
    app_handle: AppHandle,
    game_id: String,
    prefix_override: Option<String>,
) -> CmdResult<TexthookerLaunchResult> {
    #[cfg(target_os = "linux")]
    {
        Ok(
            crate::services::launchers::texthooker::launch_texthooker(
                &app_handle,
                &game_id,
                prefix_override.as_deref(),
            )
            .await?,
        )
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app_handle, game_id, prefix_override);
        Err(anyhow::anyhow!("Texthooker prefix injection is only supported on Linux.").into())
    }
}

fn trim_emulator_entry(entry: EmulatorConfigEntry) -> EmulatorConfigEntry {
    EmulatorConfigEntry {
        path: entry.path.trim().to_string(),
        args: entry.args.trim().to_string(),
    }
}

#[tauri::command]
pub fn get_emulators_settings(app_handle: AppHandle) -> CmdResult<EmulatorsSettings> {
    let state = app_handle.state::<ManagedState>();
    let lock = state.lock()?;
    Ok(lock.settings.emulators.clone())
}

#[tauri::command]
pub fn set_emulators_settings(
    app_handle: AppHandle,
    emulators: EmulatorsSettings,
) -> CmdResult<()> {
    let cleaned = EmulatorsSettings {
        psx: trim_emulator_entry(emulators.psx),
        ps2: trim_emulator_entry(emulators.ps2),
        ps3: trim_emulator_entry(emulators.ps3),
        psp: trim_emulator_entry(emulators.psp),
        switch: trim_emulator_entry(emulators.switch),
        pc98: Pc98EmulatorConfig {
            retroarch_path: emulators.pc98.retroarch_path.trim().to_string(),
            core_path: emulators.pc98.core_path.trim().to_string(),
            system_path: emulators.pc98.system_path.trim().to_string(),
            args: emulators.pc98.args.trim().to_string(),
        },
    };

    let state = app_handle.state::<ManagedState>();
    let mut lock = state.lock()?;
    lock.update_settings(&app_handle, |s| s.emulators = cleaned)
        .context("Failed to save emulator settings")?;
    Ok(())
}

#[tauri::command]
pub fn get_pc98_bios_status(app_handle: AppHandle) -> CmdResult<Pc98BiosStatus> {
    let system_path = {
        let state = app_handle.state::<ManagedState>();
        let lock = state.lock()?;
        lock.settings.emulators.pc98.system_path.clone()
    };
    Ok(emulator::inspect_pc98_bios(&app_handle, &system_path)?)
}
