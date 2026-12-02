//! One `#[tauri::command]` per entry in `src/api/commands.ts`. Each delegates to
//! a single [`Engine`] method. Commands are `async` so they never run on the
//! main (UI) thread; anything that touches the disk or enumerates devices runs
//! on the blocking pool.
//!
//! Argument names are snake_case versions of the camelCase keys the UI sends.

use crate::events::EventForwarder;
use crate::mcp::{McpController, McpStatus};
use base64::Engine as _;
use portlab_core::{
    AppSettings, AutoResponseRule, BaudDetectRequest, BaudDetectResult, BridgeConfig, BridgeInfo,
    Decoded, DecoderInfo, DeviceKey, DeviceProfile, Engine, Error, Event, Frame, Framing, JobId,
    LogFormat, LogQuery, PluginInfo, PortInfo, RepeatRequest, RunId, ScriptRequest,
    SendFileRequest, SendRequest, SessionConfig, SessionId, SessionInfo, StartupSession,
    TemplateInfo, Workspace,
};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::ipc::Channel;
use tauri::{AppHandle, State};

type Eng<'a> = State<'a, Arc<Engine>>;
type CmdResult<T> = Result<T, Error>;

/// Runs a (possibly blocking) engine call on the blocking thread pool.
async fn blocking<T, F>(engine: &Arc<Engine>, f: F) -> CmdResult<T>
where
    T: Send + 'static,
    F: FnOnce(&Engine) -> CmdResult<T> + Send + 'static,
{
    let engine = engine.clone();
    tauri::async_runtime::spawn_blocking(move || f(&engine))
        .await
        .map_err(|e| Error::other(format!("task failed: {e}")))?
}

fn path_to_string(p: PathBuf) -> String {
    p.to_string_lossy().into_owned()
}

// ── events / app ──

#[tauri::command]
pub async fn subscribe_events(
    engine: Eng<'_>,
    forwarder: State<'_, EventForwarder>,
    on_events: Channel<Vec<Event>>,
) -> CmdResult<()> {
    forwarder.replace(engine.subscribe(), on_events);
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    version: String,
    data_dir: String,
    os: String,
    arch: String,
}

/// Directory passed to `Engine::new` (app config dir).
pub struct DataDir(pub PathBuf);

#[tauri::command]
pub async fn app_info(app: AppHandle, data_dir: State<'_, DataDir>) -> CmdResult<AppInfo> {
    Ok(AppInfo {
        version: app.package_info().version.to_string(),
        data_dir: path_to_string(data_dir.0.clone()),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
    })
}

// ── devices ──

#[tauri::command]
pub async fn list_ports(engine: Eng<'_>) -> CmdResult<Vec<PortInfo>> {
    blocking(&engine, |e| e.list_ports()).await
}

/// Name (or with an empty name, un-name) the device on `port`. Returns the port with its alias.
#[tauri::command]
pub async fn set_port_alias(
    engine: Eng<'_>,
    port: String,
    name: Option<String>,
    note: Option<String>,
) -> CmdResult<PortInfo> {
    blocking(&engine, move |e| {
        e.set_port_alias(&port, name.as_deref(), note.as_deref())
    })
    .await
}

#[tauri::command]
pub async fn list_port_aliases(engine: Eng<'_>) -> CmdResult<Vec<portlab_core::PortAlias>> {
    Ok(engine.list_port_aliases())
}

#[tauri::command]
pub async fn detect_baud(engine: Eng<'_>, req: BaudDetectRequest) -> CmdResult<BaudDetectResult> {
    engine.detect_baud(req).await
}

// ── sessions ──

#[tauri::command]
pub async fn open_session(engine: Eng<'_>, config: SessionConfig) -> CmdResult<SessionId> {
    engine.open_session(config).await
}

#[tauri::command]
pub async fn close_session(engine: Eng<'_>, id: SessionId) -> CmdResult<()> {
    engine.close_session(id).await
}

#[tauri::command]
pub async fn list_sessions(engine: Eng<'_>) -> CmdResult<Vec<SessionInfo>> {
    Ok(engine.list_sessions())
}

#[tauri::command]
pub async fn rename_session(engine: Eng<'_>, id: SessionId, name: String) -> CmdResult<()> {
    engine.rename_session(id, name)
}

// ── startup sessions ──

#[tauri::command]
pub async fn list_startup_sessions(engine: Eng<'_>) -> CmdResult<Vec<StartupSession>> {
    Ok(engine.list_startup_sessions())
}

/// Insert or replace by id; `link` = a live session that now shows this startup id.
#[tauri::command]
pub async fn save_startup_session(
    engine: Eng<'_>,
    entry: StartupSession,
    link: Option<SessionId>,
) -> CmdResult<()> {
    blocking(&engine, move |e| e.save_startup_session(entry, link)).await
}

#[tauri::command]
pub async fn remove_startup_session(engine: Eng<'_>, id: String) -> CmdResult<()> {
    blocking(&engine, move |e| e.remove_startup_session(&id)).await
}

#[tauri::command]
pub async fn set_framing(engine: Eng<'_>, id: SessionId, framing: Framing) -> CmdResult<()> {
    engine.set_framing(id, framing).await
}

#[tauri::command]
pub async fn send(engine: Eng<'_>, req: SendRequest) -> CmdResult<usize> {
    engine.send(req).await
}

#[tauri::command]
pub async fn set_signals(
    engine: Eng<'_>,
    id: SessionId,
    dtr: Option<bool>,
    rts: Option<bool>,
) -> CmdResult<()> {
    engine.set_signals(id, dtr, rts).await
}

#[tauri::command]
pub async fn send_break(engine: Eng<'_>, id: SessionId, duration_ms: u64) -> CmdResult<()> {
    engine.send_break(id, duration_ms).await
}

#[tauri::command]
pub async fn start_repeat(engine: Eng<'_>, req: RepeatRequest) -> CmdResult<JobId> {
    engine.start_repeat(req)
}

#[tauri::command]
pub async fn stop_repeat(engine: Eng<'_>, job: JobId) -> CmdResult<()> {
    engine.stop_repeat(job)
}

#[tauri::command]
pub async fn send_file(engine: Eng<'_>, req: SendFileRequest) -> CmdResult<JobId> {
    blocking(&engine, move |e| e.send_file(req)).await
}

// ── logs ──

#[tauri::command]
pub async fn log_query(engine: Eng<'_>, query: LogQuery) -> CmdResult<Vec<Frame>> {
    blocking(&engine, move |e| e.log_query(query)).await
}

#[tauri::command]
pub async fn log_clear(engine: Eng<'_>, id: SessionId) -> CmdResult<()> {
    engine.log_clear(id)
}

#[tauri::command]
pub async fn log_export(
    engine: Eng<'_>,
    id: SessionId,
    path: String,
    format: LogFormat,
) -> CmdResult<usize> {
    blocking(&engine, move |e| e.log_export(id, path.as_ref(), format)).await
}

#[tauri::command]
pub async fn start_file_log(
    engine: Eng<'_>,
    id: SessionId,
    path: String,
    format: LogFormat,
) -> CmdResult<()> {
    blocking(&engine, move |e| {
        e.start_file_log(id, path.as_ref(), format)
    })
    .await
}

#[tauri::command]
pub async fn stop_file_log(engine: Eng<'_>, id: SessionId) -> CmdResult<()> {
    blocking(&engine, move |e| e.stop_file_log(id)).await
}

#[tauri::command]
pub async fn file_log_path(engine: Eng<'_>, id: SessionId) -> CmdResult<Option<String>> {
    Ok(engine.file_log_path(id))
}

// ── settings / profiles / workspaces ──

#[tauri::command]
pub async fn get_settings(engine: Eng<'_>) -> CmdResult<AppSettings> {
    Ok(engine.get_settings())
}

/// MCP access (`mcpEnabled` / `mcpPort`) is owned by the `mcp_*` commands: the values
/// sent here are ignored so a stale UI copy can never switch AI control on or off.
#[tauri::command]
pub async fn set_settings(engine: Eng<'_>, mut settings: AppSettings) -> CmdResult<()> {
    blocking(&engine, move |e| {
        let current = e.get_settings();
        settings.mcp_enabled = current.mcp_enabled;
        settings.mcp_port = current.mcp_port;
        e.set_settings(settings)
    })
    .await
}

#[tauri::command]
pub async fn get_profile(engine: Eng<'_>, key: DeviceKey) -> CmdResult<Option<DeviceProfile>> {
    Ok(engine.get_profile(&key))
}

#[tauri::command]
pub async fn save_profile(engine: Eng<'_>, profile: DeviceProfile) -> CmdResult<()> {
    blocking(&engine, move |e| e.save_profile(profile)).await
}

#[tauri::command]
pub async fn load_workspace(engine: Eng<'_>, path: String) -> CmdResult<Workspace> {
    blocking(&engine, move |e| e.load_workspace(path.as_ref())).await
}

#[tauri::command]
pub async fn save_workspace(engine: Eng<'_>, path: String, workspace: Workspace) -> CmdResult<()> {
    blocking(&engine, move |e| {
        e.save_workspace(path.as_ref(), &workspace)
    })
    .await
}

#[tauri::command]
pub async fn workspaces_dir(engine: Eng<'_>) -> CmdResult<String> {
    Ok(path_to_string(engine.workspaces_dir()))
}

#[tauri::command]
pub async fn list_templates(engine: Eng<'_>) -> CmdResult<Vec<TemplateInfo>> {
    Ok(engine.list_templates())
}

// ── features ──

#[tauri::command]
pub async fn set_auto_responses(engine: Eng<'_>, rules: Vec<AutoResponseRule>) -> CmdResult<()> {
    engine.set_auto_responses(rules)
}

#[tauri::command]
pub async fn get_auto_responses(engine: Eng<'_>) -> CmdResult<Vec<AutoResponseRule>> {
    Ok(engine.get_auto_responses())
}

#[tauri::command]
pub async fn start_bridge(engine: Eng<'_>, config: BridgeConfig) -> CmdResult<JobId> {
    engine.start_bridge(config)
}

#[tauri::command]
pub async fn stop_bridge(engine: Eng<'_>, id: JobId) -> CmdResult<()> {
    engine.stop_bridge(id)
}

#[tauri::command]
pub async fn list_bridges(engine: Eng<'_>) -> CmdResult<Vec<BridgeInfo>> {
    Ok(engine.list_bridges())
}

#[tauri::command]
pub async fn run_script(engine: Eng<'_>, req: ScriptRequest) -> CmdResult<RunId> {
    engine.run_script(req)
}

#[tauri::command]
pub async fn stop_script(engine: Eng<'_>, run_id: RunId) -> CmdResult<()> {
    engine.stop_script(run_id)
}

#[tauri::command]
pub async fn list_decoders(engine: Eng<'_>) -> CmdResult<Vec<DecoderInfo>> {
    Ok(engine.list_decoders())
}

/// `data` is base64 (standard alphabet, padding optional).
#[tauri::command]
pub async fn decode(engine: Eng<'_>, decoder: String, data: String) -> CmdResult<Decoded> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(data.trim()))
        .map_err(|e| Error::invalid_input(format!("invalid base64: {e}")))?;
    engine.decode(&decoder, &bytes)
}

// ── plugins ──

#[tauri::command]
pub async fn list_plugins(engine: Eng<'_>) -> CmdResult<Vec<PluginInfo>> {
    Ok(engine.list_plugins())
}

#[tauri::command]
pub async fn reload_plugins(engine: Eng<'_>) -> CmdResult<Vec<PluginInfo>> {
    blocking(&engine, |e| Ok(e.reload_plugins())).await
}

#[tauri::command]
pub async fn read_plugin_script(
    engine: Eng<'_>,
    plugin_id: String,
    script: String,
) -> CmdResult<String> {
    blocking(&engine, move |e| e.read_plugin_script(&plugin_id, &script)).await
}

#[tauri::command]
pub async fn plugins_dir(engine: Eng<'_>) -> CmdResult<String> {
    Ok(path_to_string(engine.plugins_dir()))
}

// ── files ──

/// Write a UTF-8 text file the user picked in a native Save dialog (macro/chart/script export).
#[tauri::command]
pub async fn write_text_file(path: String, contents: String) -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::write(&path, contents).map_err(Error::from)
    })
    .await
    .map_err(|e| Error::other(e.to_string()))?
}

// ── MCP (AI control) ──

#[tauri::command]
pub async fn mcp_status(engine: Eng<'_>, mcp: State<'_, McpController>) -> CmdResult<McpStatus> {
    Ok(mcp.status(&engine).await)
}

/// Turns the MCP server on/off (persisted in settings). Enabling creates the access
/// token on first use; a port-in-use failure is reported in `McpStatus.error`.
#[tauri::command]
pub async fn mcp_set_enabled(
    app: AppHandle,
    engine: Eng<'_>,
    mcp: State<'_, McpController>,
    enabled: bool,
) -> CmdResult<McpStatus> {
    blocking(&engine, move |e| {
        let mut s = e.get_settings();
        s.mcp_enabled = enabled;
        e.set_settings(s)
    })
    .await?;
    mcp.apply(&app, &engine, false).await;
    Ok(mcp.status(&engine).await)
}

/// Replaces the access token (connected HTTP clients must be reconfigured) and
/// restarts a running server with it.
#[tauri::command]
pub async fn mcp_regenerate_token(
    app: AppHandle,
    engine: Eng<'_>,
    mcp: State<'_, McpController>,
) -> CmdResult<McpStatus> {
    mcp.regenerate_token().await?;
    if engine.get_settings().mcp_enabled {
        mcp.apply(&app, &engine, true).await;
    }
    Ok(mcp.status(&engine).await)
}
