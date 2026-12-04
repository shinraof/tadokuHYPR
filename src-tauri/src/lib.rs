use log::{error, info};
use services::playtime;
use tauri::{AppHandle, Manager, RunEvent};
use tokio_util::sync::CancellationToken;

// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
mod commands;
mod prelude;
mod services;
mod setup;
mod util;

struct ShutdownToken(CancellationToken);

fn setup_app(app: &AppHandle) -> anyhow::Result<()> {
    let token = app.state::<ShutdownToken>().0.clone();
    setup::run(app)?;
    playtime::ExStaticPlaytime::spawn(app, token)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let default_log_level = if util::is_debug_mode() {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Info
    };

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_os::init())
        .plugin(
            tauri_plugin_log::Builder::new()
                .filter(|metadata| metadata.target().starts_with("tadoku_lib"))
                .level(default_log_level)
                .max_file_size(100_000) // ~100KB
                .build(),
        )
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_http::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(prevent_default())
        .manage(ShutdownToken(CancellationToken::new()))
        .manage(services::runtime::tasks::TaskManager::new())
        .manage(services::launchers::LaunchLogManager::new())
        .manage(services::gdrive::GdriveClientState::new())
        .setup(|app| {
            info!("Starting Tadoku application");
            if let Err(e) = setup_app(app.handle()) {
                error!("Failed to setup application: {:?}", e);
                // The returned error will be presented to the user by Tauri.
                return Err(e.into());
            }
            info!("Tadoku application setup completed successfully");
            Ok(())
        })
        // Used to force hiding on close, so the tray is usable
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let settings = app.state::<services::state::ManagedState>();
                if let Ok(guard) = settings.lock() {
                    let minimize_to_tray = guard.settings.minimize_to_tray_on_close;
                    if minimize_to_tray {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::vndb::fetch_vn_info,
            commands::storage::save_game,
            commands::storage::load_games,
            commands::storage::delete_game,
            commands::storage::toggle_pin,
            commands::storage::reset_stats,
            commands::storage::update_exe,
            commands::storage::set_game_categories,
            commands::storage::update_process,
            commands::storage::get_categories,
            commands::storage::set_categories,
            commands::storage::get_selected_categories,
            commands::storage::set_selected_categories,
            commands::storage::get_theme_settings,
            commands::storage::set_theme_settings,
            commands::storage::get_nsfw_presence_status,
            commands::storage::set_nsfw_presence_status,
            commands::storage::get_show_random_picker,
            commands::storage::set_show_random_picker,
            commands::storage::get_discord_presence_mode,
            commands::storage::set_discord_presence_mode,
            commands::storage::get_playtime_mode,
            commands::storage::set_playtime_mode,
            commands::storage::get_playtime_display_mode,
            commands::storage::set_playtime_display_mode,
            commands::storage::get_sort_order,
            commands::storage::set_sort_order,
            commands::storage::set_characters,
            commands::storage::set_game_notes,
            commands::storage::get_use_jp_for_title_time,
            commands::storage::set_use_jp_for_title_time,
            commands::storage::get_hide_nsfw_images,
            commands::storage::set_hide_nsfw_images,
            commands::storage::get_blur_nsfw_images,
            commands::storage::set_blur_nsfw_images,
            commands::storage::get_jiten_base_url,
            commands::storage::set_jiten_base_url,
            commands::storage::get_show_chars_in_presence,
            commands::storage::set_show_chars_in_presence,
            commands::storage::get_minimize_to_tray_on_close,
            commands::storage::set_minimize_to_tray_on_close,
            commands::opener::open_game,
            commands::opener::close_game,
            commands::opener::get_active_windows,
            commands::runtime::get_system_dependencies,
            commands::runtime::get_runtime_paths,
            commands::runtime::get_resolved_runtime_paths,
            commands::runtime::set_runtime_paths,
            commands::runtime::list_installed_runners,
            commands::runtime::fetch_runner_releases,
            commands::runtime::download_runner,
            commands::runtime::delete_runner,
            commands::runtime::cancel_runtime_task,
            commands::runtime::get_codec_catalog,
            commands::runtime::get_winetrick_presets,
            commands::runtime::list_prefixes,
            commands::runtime::create_prefix,
            commands::runtime::edit_prefix,
            commands::runtime::rename_prefix,
            commands::runtime::delete_prefix,
            commands::runtime::run_prefix_utility,
            commands::runtime::open_prefix_terminal,
            commands::launch::update_game_launch_config,
            commands::launch::test_game_in_prefix,
            commands::launch::preview_launch_command,
            commands::launch::get_game_launch_logs,
            commands::launch::clear_game_launch_logs,
            commands::launch::list_env_presets,
            commands::launch::save_custom_env_preset,
            commands::launch::delete_custom_env_preset,
            commands::launch::get_gamescope_default_params,
            commands::launch::set_gamescope_default_params,
            commands::launch::detect_game_registry_keys,
            commands::launch::migrate_game_between_prefixes,
            commands::launch::get_texthooker_settings,
            commands::launch::set_texthooker_settings,
            commands::launch::launch_texthooker,
            commands::launch::get_emulators_settings,
            commands::launch::set_emulators_settings,
            commands::launch::get_pc98_bios_status,
            commands::vndb::fetch_vn_by_id,
            commands::config_io::export_game_config,
            commands::config_io::export_prefix_config,
            commands::config_io::inspect_config_file,
            commands::config_io::import_game_config,
            commands::config_io::import_prefix_config,
            commands::savedata::get_savedata_settings,
            commands::savedata::set_savedata_settings,
            commands::savedata::get_gdrive_auth_status,
            commands::savedata::save_gdrive_credentials,
            commands::savedata::start_gdrive_device_login,
            commands::savedata::poll_gdrive_device_login,
            commands::savedata::logout_gdrive,
            commands::savedata::update_game_savedata_config,
            commands::savedata::auto_detect_game_savedata,
            commands::savedata::sync_game_savedata,
            commands::savedata::reset_game_sync_manifest
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { .. } = event {
            info!("Exit requested, signaling shutdown.");
            let token = app_handle.state::<ShutdownToken>().0.clone();
            token.cancel();

            // End active game session to flush remaining playtime/characters
            if let Ok(store) = services::stores::games::GamesStore::new(app_handle) {
                let service = services::playtime::PlaytimeService::new(app_handle.clone(), store);
                service.end_session();
            }

            // Give tasks a moment to shut down before the app forcefully closes.
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });
}

#[cfg(debug_assertions)]
fn prevent_default() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    use tauri_plugin_prevent_default::Flags;

    tauri_plugin_prevent_default::Builder::new()
        .with_flags(Flags::all().difference(Flags::CONTEXT_MENU))
        .build()
}

#[cfg(not(debug_assertions))]
fn prevent_default() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_prevent_default::init()
}
