//! Background update check. Release builds only; every failure (no network,
//! placeholder pubkey, missing `latest.json`, ...) is logged and otherwise ignored.
//!
//! When an update exists the UI receives `updater://available` with
//! `{ version, currentVersion, notes }`; downloading/installing is driven from the
//! UI via `@tauri-apps/plugin-updater` + `@tauri-apps/plugin-process` (`relaunch`).
//! Set `PORTLAB_NO_UPDATE_CHECK=1` to disable the check.

use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};
use tauri_plugin_updater::UpdaterExt;

pub const EVENT_AVAILABLE: &str = "updater://available";

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateAvailable {
    version: String,
    current_version: String,
    notes: Option<String>,
}

pub fn spawn_background_check<R: Runtime>(app: AppHandle<R>) {
    if cfg!(debug_assertions) || std::env::var_os("PORTLAB_NO_UPDATE_CHECK").is_some() {
        tracing::debug!("update check disabled");
        return;
    }
    tauri::async_runtime::spawn(async move {
        // Let the UI come up first.
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let updater = match app.updater() {
            Ok(u) => u,
            Err(e) => {
                tracing::info!(error = %e, "updater unavailable");
                return;
            }
        };
        match updater.check().await {
            Ok(Some(update)) => {
                tracing::info!(version = %update.version, "update available");
                let payload = UpdateAvailable {
                    version: update.version.clone(),
                    current_version: update.current_version.clone(),
                    notes: update.body.clone(),
                };
                if let Err(e) = app.emit(EVENT_AVAILABLE, payload) {
                    tracing::warn!(error = %e, "failed to emit update event");
                }
            }
            Ok(None) => tracing::info!("no update available"),
            Err(e) => tracing::info!(error = %e, "update check failed"),
        }
    });
}
