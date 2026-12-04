use crate::commands::cmd_result::CmdResult;
use crate::services::config_io::{
    self, ConfigImportPreview, ExportFormat, ExportSummary, ImportGameConfigRequest,
    ImportGameConfigResult, ImportPrefixConfigRequest,
};
use crate::services::runtime::prefixes::PrefixView;
use crate::services::runtime::tasks::TaskManager;
use tauri::{AppHandle, Manager};

#[tauri::command]
pub fn export_game_config(
    app_handle: AppHandle,
    game_id: String,
    format: ExportFormat,
    dest_path: String,
) -> CmdResult<ExportSummary> {
    Ok(config_io::export_game_config(
        &app_handle,
        &game_id,
        format,
        &dest_path,
    )?)
}

#[tauri::command]
pub fn export_prefix_config(
    app_handle: AppHandle,
    prefix_name: String,
    dest_path: String,
) -> CmdResult<ExportSummary> {
    Ok(config_io::export_prefix_config(
        &app_handle,
        &prefix_name,
        &dest_path,
    )?)
}

#[tauri::command]
pub fn inspect_config_file(
    app_handle: AppHandle,
    file_path: String,
) -> CmdResult<ConfigImportPreview> {
    Ok(config_io::inspect_config_file(&app_handle, &file_path)?)
}

#[tauri::command]
pub async fn import_game_config(
    app_handle: AppHandle,
    request: ImportGameConfigRequest,
    task_id: String,
) -> CmdResult<ImportGameConfigResult> {
    let task_manager = app_handle.state::<TaskManager>();
    let cancel = task_manager.register(&task_id);
    let res = config_io::import_game_config(&app_handle, request, &task_id, cancel).await;
    task_manager.finish(&task_id);
    Ok(res?)
}

#[tauri::command]
pub async fn import_prefix_config(
    app_handle: AppHandle,
    request: ImportPrefixConfigRequest,
    task_id: String,
) -> CmdResult<PrefixView> {
    let task_manager = app_handle.state::<TaskManager>();
    let cancel = task_manager.register(&task_id);
    let res = config_io::import_prefix_config(&app_handle, request, &task_id, cancel).await;
    task_manager.finish(&task_id);
    Ok(res?)
}
