//! PortLab Tauri shell: wires the `portlab-core` [`Engine`] to the webview.
//!
//! - one command per `src/api/commands.ts` entry (see [`commands`]),
//! - batched event streaming over a Tauri `Channel` (see [`events`]),
//! - plugins: single-instance, window-state, dialog, opener, process, updater,
//! - built-in MCP server for AI assistants (see [`mcp`], off by default),
//! - graceful shutdown: open ports are closed before the process exits.

mod commands;
mod events;
mod logging;
mod mcp;
#[cfg(target_os = "macos")]
mod menu;
#[cfg(desktop)]
mod updater;

use commands::DataDir;
use events::EventForwarder;
use mcp::McpController;
use portlab_core::Engine;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{Manager, RunEvent};

/// Upper bound for closing all sessions on exit.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

pub fn run() {
    let mut builder = tauri::Builder::default();

    #[cfg(desktop)]
    {
        // Must be registered first: a second launch focuses the running window and exits.
        builder = builder
            .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.unminimize();
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }))
            .plugin(tauri_plugin_window_state::Builder::default().build())
            .plugin(tauri_plugin_updater::Builder::new().build());
    }

    builder = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init());

    #[cfg(target_os = "macos")]
    {
        builder = builder.menu(menu::build).on_menu_event(menu::handle);
    }

    let app = builder
        .manage(EventForwarder::default())
        .setup(|app| {
            logging::init(app.handle());
            tracing::info!(
                version = %app.package_info().version,
                os = std::env::consts::OS,
                arch = std::env::consts::ARCH,
                "PortLab starting"
            );

            let data_dir = app.path().app_config_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            // Engine::new spawns tokio tasks, so it must run inside the runtime.
            let dir = data_dir.clone();
            let engine =
                tauri::async_runtime::block_on(async move { Engine::new(dir) }).map_err(|e| {
                    tracing::error!(error = %e, "engine init failed");
                    Box::new(e) as Box<dyn std::error::Error>
                })?;
            tracing::info!(data_dir = %data_dir.display(), "engine ready");
            let mcp_enabled = engine.get_settings().mcp_enabled;
            app.manage(engine);
            app.manage(McpController::new(data_dir.clone()));
            app.manage(DataDir(data_dir));
            if mcp_enabled {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let engine = handle.state::<Arc<Engine>>().inner().clone();
                    handle
                        .state::<McpController>()
                        .apply(&handle, &engine, false)
                        .await;
                });
            }

            #[cfg(desktop)]
            updater::spawn_background_check(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::subscribe_events,
            commands::app_info,
            commands::list_ports,
            commands::set_port_alias,
            commands::list_port_aliases,
            commands::detect_baud,
            commands::open_session,
            commands::close_session,
            commands::list_sessions,
            commands::rename_session,
            commands::set_framing,
            commands::list_startup_sessions,
            commands::save_startup_session,
            commands::remove_startup_session,
            commands::send,
            commands::set_signals,
            commands::send_break,
            commands::start_repeat,
            commands::stop_repeat,
            commands::send_file,
            commands::log_query,
            commands::log_clear,
            commands::log_export,
            commands::start_file_log,
            commands::stop_file_log,
            commands::file_log_path,
            commands::get_settings,
            commands::set_settings,
            commands::get_profile,
            commands::save_profile,
            commands::load_workspace,
            commands::save_workspace,
            commands::workspaces_dir,
            commands::list_templates,
            commands::set_auto_responses,
            commands::get_auto_responses,
            commands::start_bridge,
            commands::stop_bridge,
            commands::list_bridges,
            commands::run_script,
            commands::stop_script,
            commands::list_decoders,
            commands::decode,
            commands::list_plugins,
            commands::reload_plugins,
            commands::read_plugin_script,
            commands::plugins_dir,
            commands::write_text_file,
            commands::mcp_status,
            commands::mcp_set_enabled,
            commands::mcp_regenerate_token,
        ])
        .build(tauri::generate_context!())
        .expect("error while building PortLab");

    let shut_down = AtomicBool::new(false);
    app.run(move |handle, event| {
        if let RunEvent::Exit = event {
            if !shut_down.swap(true, Ordering::SeqCst) {
                shutdown(handle);
            }
        }
    });
}

/// Closes every open session (releases serial ports / sockets), bounded by a timeout.
fn shutdown(app: &tauri::AppHandle) {
    if let Some(fw) = app.try_state::<EventForwarder>() {
        fw.stop();
    }
    if let Some(ctl) = app.try_state::<McpController>() {
        mcp::shutdown_blocking(&ctl);
    }
    let Some(engine) = app.try_state::<Arc<Engine>>() else {
        return;
    };
    let engine = engine.inner().clone();
    tracing::info!("shutting down: closing sessions");
    let res = tauri::async_runtime::block_on(async move {
        tokio::time::timeout(SHUTDOWN_TIMEOUT, engine.shutdown()).await
    });
    match res {
        Ok(()) => tracing::info!("shutdown complete"),
        Err(_) => tracing::warn!("shutdown timed out after {SHUTDOWN_TIMEOUT:?}"),
    }
}
