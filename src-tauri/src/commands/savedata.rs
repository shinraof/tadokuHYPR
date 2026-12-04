use crate::commands::cmd_result::CmdResult;
use crate::services::gdrive::{self, DeviceCodeInfo, GdriveAuthStatus, GdriveClientState};
use crate::services::runtime::tasks::TaskManager;
use crate::services::savedata::{
    self, ConflictResolution, DetectedSavedataCandidate, SavedataSyncResult,
};
use crate::services::state::ManagedState;
use crate::services::stores::games::{GameSavedataConfig, GamesStore};
use crate::services::stores::settings::SavedataSettings;
use anyhow::Context;
use tauri::{AppHandle, Manager};

#[tauri::command]
pub fn get_savedata_settings(app_handle: AppHandle) -> CmdResult<SavedataSettings> {
    let managed = app_handle.state::<ManagedState>();
    let lock = managed.lock()?;
    Ok(lock.settings.savedata.clone())
}

#[tauri::command]
pub async fn set_savedata_settings(
    app_handle: AppHandle,
    mut savedata: SavedataSettings,
) -> CmdResult<SavedataSettings> {
    savedata.gdrive_root_folder = gdrive::normalized_root_folder_name(&savedata.gdrive_root_folder);
    savedata.gdrive_client_id = savedata.gdrive_client_id.trim().to_string();

    let updated = {
        let managed = app_handle.state::<ManagedState>();
        let mut lock = managed.lock()?;
        lock.update_settings(&app_handle, |s| s.savedata = savedata.clone())
            .context("Failed saving savedata settings")?;
        lock.settings.savedata.clone()
    };

    let gdrive_state = app_handle.state::<GdriveClientState>();
    gdrive_state.invalidate_root_folder_cache().await;

    Ok(updated)
}

#[tauri::command]
pub fn get_gdrive_auth_status(app_handle: AppHandle) -> CmdResult<GdriveAuthStatus> {
    Ok(gdrive::get_auth_status(&app_handle)?)
}

#[tauri::command]
pub async fn save_gdrive_credentials(
    app_handle: AppHandle,
    client_id: String,
    client_secret: Option<String>,
) -> CmdResult<GdriveAuthStatus> {
    Ok(gdrive::save_client_credentials(&app_handle, client_id, client_secret).await?)
}

#[tauri::command]
pub async fn start_gdrive_device_login(app_handle: AppHandle) -> CmdResult<DeviceCodeInfo> {
    Ok(gdrive::start_device_flow(&app_handle).await?)
}

#[tauri::command]
pub async fn poll_gdrive_device_login(
    app_handle: AppHandle,
    device_code: String,
    interval_secs: u64,
    expires_in_secs: u64,
    task_id: String,
) -> CmdResult<GdriveAuthStatus> {
    let task_manager = app_handle.state::<TaskManager>();
    let cancel = task_manager.register(&task_id);
    let res = gdrive::poll_device_flow_login(
        &app_handle,
        &device_code,
        interval_secs,
        expires_in_secs,
        cancel,
    )
    .await;
    task_manager.finish(&task_id);
    Ok(res?)
}

#[tauri::command]
pub async fn logout_gdrive(app_handle: AppHandle) -> CmdResult<GdriveAuthStatus> {
    Ok(gdrive::logout(&app_handle).await?)
}

#[tauri::command]
pub fn update_game_savedata_config(
    app_handle: AppHandle,
    game_id: String,
    savedata: GameSavedataConfig,
) -> CmdResult<()> {
    let store = GamesStore::new(&app_handle)?;
    let existing = store
        .get(&game_id)
        .ok_or_else(|| anyhow::anyhow!("Game '{}' not found.", game_id))?;

    let selection_changed = savedata::savedata_selection_changed(&existing.savedata, &savedata);
    store.update_game(&game_id, |g| {
        g.savedata = savedata;
    })?;

    if selection_changed {
        savedata::reset_sync_manifest(&app_handle, &game_id)?;
    }

    Ok(())
}

#[tauri::command]
pub fn auto_detect_game_savedata(
    app_handle: AppHandle,
    game_id: String,
) -> CmdResult<Vec<DetectedSavedataCandidate>> {
    Ok(savedata::auto_detect_and_apply_savedata(&app_handle, &game_id)?)
}

#[tauri::command]
pub async fn sync_game_savedata(
    app_handle: AppHandle,
    game_id: String,
    conflict_resolution: ConflictResolution,
) -> CmdResult<SavedataSyncResult> {
    Ok(savedata::sync_game_savedata(&app_handle, &game_id, conflict_resolution).await?)
}

#[tauri::command]
pub fn reset_game_sync_manifest(app_handle: AppHandle, game_id: String) -> CmdResult<()> {
    Ok(savedata::reset_sync_manifest(&app_handle, &game_id)?)
}
