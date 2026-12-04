use crate::commands::cmd_result::CmdResult;
use crate::services::runtime::codecs::{self, CodecInfo};
use crate::services::runtime::prefixes::{
    self, CreatePrefixRequest, EditPrefixRequest, PrefixUtility, PrefixView,
};
use crate::services::runtime::runners::{
    self, InstalledRunner, RunnerRelease, RunnerSource,
};
use crate::services::runtime::tasks::TaskManager;
use crate::services::runtime::winetricks::{self, WinetrickPreset};
use crate::services::runtime::{self, ResolvedRuntimePaths, SystemDependencyStatus};
use crate::services::state::ManagedState;
use crate::services::stores::settings::RuntimePaths;
use anyhow::Context;
use tauri::{AppHandle, Manager};

#[tauri::command]
pub fn get_system_dependencies() -> CmdResult<SystemDependencyStatus> {
    Ok(runtime::detect_system_dependencies())
}

#[tauri::command]
pub fn get_runtime_paths(app_handle: AppHandle) -> CmdResult<RuntimePaths> {
    let state = app_handle.state::<ManagedState>();
    let lock = state.lock()?;
    Ok(lock.settings.runtime_paths.clone())
}

#[tauri::command]
pub fn get_resolved_runtime_paths(app_handle: AppHandle) -> CmdResult<ResolvedRuntimePaths> {
    let configured = {
        let state = app_handle.state::<ManagedState>();
        let lock = state.lock()?;
        lock.settings.runtime_paths.clone()
    };
    Ok(runtime::resolve_runtime_paths(&app_handle, &configured)?)
}

#[tauri::command]
pub fn set_runtime_paths(
    app_handle: AppHandle,
    paths: RuntimePaths,
) -> CmdResult<ResolvedRuntimePaths> {
    let cleaned = RuntimePaths {
        wine_runners_dir: paths.wine_runners_dir.trim().to_string(),
        proton_runners_dir: paths.proton_runners_dir.trim().to_string(),
        prefixes_dir: paths.prefixes_dir.trim().to_string(),
        font_folder: paths.font_folder.trim().to_string(),
    };

    {
        let state = app_handle.state::<ManagedState>();
        let mut lock = state.lock()?;
        lock.update_settings(&app_handle, |s| s.runtime_paths = cleaned.clone())
            .context("Failed to save runtime paths")?;
    }

    Ok(runtime::resolve_runtime_paths(&app_handle, &cleaned)?)
}

#[tauri::command]
pub fn list_installed_runners(app_handle: AppHandle) -> CmdResult<Vec<InstalledRunner>> {
    let configured = {
        let state = app_handle.state::<ManagedState>();
        let lock = state.lock()?;
        lock.settings.runtime_paths.clone()
    };
    let resolved = runtime::resolve_runtime_paths(&app_handle, &configured)?;
    Ok(runners::list_installed_runners(&resolved, &app_handle)?)
}

#[tauri::command]
pub async fn fetch_runner_releases(
    source: RunnerSource,
    page: Option<u32>,
    include_prereleases: Option<bool>,
) -> CmdResult<Vec<RunnerRelease>> {
    let releases = runners::fetch_runner_releases(
        source,
        page.unwrap_or(1),
        30,
        include_prereleases.unwrap_or(false),
    )
    .await?;
    Ok(releases)
}

#[tauri::command]
pub async fn download_runner(
    app_handle: AppHandle,
    source: RunnerSource,
    tag: String,
    variant_id: String,
    task_id: String,
) -> CmdResult<InstalledRunner> {
    let configured = {
        let state = app_handle.state::<ManagedState>();
        let lock = state.lock()?;
        lock.settings.runtime_paths.clone()
    };
    let resolved = runtime::resolve_runtime_paths(&app_handle, &configured)?;

    let task_manager = app_handle.state::<TaskManager>();
    let cancel = task_manager.register(&task_id);

    let result = runners::download_and_install_runner(
        &app_handle,
        &resolved,
        source,
        &tag,
        &variant_id,
        &task_id,
        cancel,
    )
    .await;

    task_manager.finish(&task_id);
    Ok(result?)
}

#[tauri::command]
pub fn delete_runner(app_handle: AppHandle, runner_path: String) -> CmdResult<()> {
    let configured = {
        let state = app_handle.state::<ManagedState>();
        let lock = state.lock()?;
        lock.settings.runtime_paths.clone()
    };
    let resolved = runtime::resolve_runtime_paths(&app_handle, &configured)?;
    runners::delete_runner(&resolved, &runner_path)?;
    Ok(())
}

#[tauri::command]
pub fn cancel_runtime_task(app_handle: AppHandle, task_id: String) -> CmdResult<bool> {
    let task_manager = app_handle.state::<TaskManager>();
    Ok(task_manager.cancel(&task_id))
}

#[tauri::command]
pub fn get_codec_catalog() -> CmdResult<Vec<CodecInfo>> {
    Ok(codecs::codec_catalog())
}

#[tauri::command]
pub fn get_winetrick_presets() -> CmdResult<Vec<WinetrickPreset>> {
    Ok(winetricks::winetrick_presets())
}

#[tauri::command]
pub fn list_prefixes(app_handle: AppHandle) -> CmdResult<Vec<PrefixView>> {
    Ok(prefixes::list_prefixes(&app_handle)?)
}

#[tauri::command]
pub async fn create_prefix(
    app_handle: AppHandle,
    request: CreatePrefixRequest,
    task_id: String,
) -> CmdResult<PrefixView> {
    let configured = {
        let state = app_handle.state::<ManagedState>();
        let lock = state.lock()?;
        lock.settings.runtime_paths.clone()
    };
    let resolved = runtime::resolve_runtime_paths(&app_handle, &configured)?;

    let task_manager = app_handle.state::<TaskManager>();
    let cancel = task_manager.register(&task_id);

    let result = prefixes::create_prefix(&app_handle, &resolved, request, &task_id, cancel).await;

    task_manager.finish(&task_id);
    Ok(result?)
}

#[tauri::command]
pub async fn edit_prefix(
    app_handle: AppHandle,
    request: EditPrefixRequest,
    task_id: String,
) -> CmdResult<PrefixView> {
    let configured = {
        let state = app_handle.state::<ManagedState>();
        let lock = state.lock()?;
        lock.settings.runtime_paths.clone()
    };
    let resolved = runtime::resolve_runtime_paths(&app_handle, &configured)?;

    let task_manager = app_handle.state::<TaskManager>();
    let cancel = task_manager.register(&task_id);

    let result = prefixes::edit_prefix(&app_handle, &resolved, request, &task_id, cancel).await;

    task_manager.finish(&task_id);
    Ok(result?)
}

#[tauri::command]
pub fn rename_prefix(
    app_handle: AppHandle,
    old_name: String,
    new_name: String,
) -> CmdResult<PrefixView> {
    Ok(prefixes::rename_prefix(&app_handle, &old_name, &new_name)?)
}

#[tauri::command]
pub fn delete_prefix(app_handle: AppHandle, name: String) -> CmdResult<()> {
    let configured = {
        let state = app_handle.state::<ManagedState>();
        let lock = state.lock()?;
        lock.settings.runtime_paths.clone()
    };
    let resolved = runtime::resolve_runtime_paths(&app_handle, &configured)?;
    prefixes::delete_prefix(&app_handle, &resolved, &name)?;
    Ok(())
}

#[tauri::command]
pub fn run_prefix_utility(
    app_handle: AppHandle,
    prefix_name: String,
    utility: PrefixUtility,
) -> CmdResult<()> {
    prefixes::run_prefix_utility(&app_handle, &prefix_name, utility)?;
    Ok(())
}

#[tauri::command]
pub fn open_prefix_terminal(app_handle: AppHandle, prefix_name: String) -> CmdResult<()> {
    prefixes::open_prefix_terminal(&app_handle, &prefix_name)?;
    Ok(())
}
