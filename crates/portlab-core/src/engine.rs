//! Facade used by the Tauri shell. Every Tauri command maps to one method here.
//! OWNER: lead (integration). Module owners must keep the signatures they expose
//! compatible with these calls.

use crate::bus::Bus;
use crate::config::{self, ConfigStore};
use crate::device;
use crate::error::{Error, Result};
use crate::features::{plugins, AutoResponder, Bridges, DecoderRegistry, ScriptRunner};
use crate::session::SessionManager;
use crate::transport;
use crate::types::*;
use parking_lot::RwLock;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;

/// Startup sessions are opened this long after the engine starts.
const STARTUP_DELAY: Duration = Duration::from_millis(300);
/// A serial-based startup entry whose port is missing is retried this often…
const STARTUP_RETRY_EVERY: Duration = Duration::from_secs(5);
/// …for this long (devices plugged in shortly after PortLab started still start).
const STARTUP_RETRY_FOR: Duration = Duration::from_secs(60);

/// Options for [`Engine::with_options`].
#[derive(Debug, Clone)]
pub struct EngineOptions {
    /// Open the enabled startup sessions (`startup.json`) shortly after start.
    /// The desktop app does; a headless MCP server sharing the data folder does not.
    pub open_startup_sessions: bool,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            open_startup_sessions: true,
        }
    }
}

pub struct Engine {
    pub bus: Bus,
    pub sessions: Arc<SessionManager>,
    pub config: Arc<ConfigStore>,
    pub auto: Arc<AutoResponder>,
    pub bridges: Arc<Bridges>,
    pub scripts: Arc<ScriptRunner>,
    decoders: RwLock<DecoderRegistry>,
    settings: RwLock<AppSettings>,
    plugins: RwLock<Vec<PluginInfo>>,
    plugin_templates: RwLock<Vec<TemplateInfo>>,
}

impl Engine {
    /// Must be called from inside a tokio runtime. `data_dir` = app config dir.
    /// Opens the enabled startup sessions shortly afterwards (see [`EngineOptions`]).
    pub fn new(data_dir: PathBuf) -> Result<Arc<Self>> {
        Self::with_options(data_dir, EngineOptions::default())
    }

    /// [`Engine::new`] with options. Must be called from inside a tokio runtime.
    pub fn with_options(data_dir: PathBuf, opts: EngineOptions) -> Result<Arc<Self>> {
        let bus = Bus::new();
        let config = Arc::new(ConfigStore::new(data_dir)?);
        let settings = config.load_settings();
        let sessions = SessionManager::new(bus.clone(), settings.max_log_frames);
        let auto = AutoResponder::spawn(bus.clone(), sessions.clone());
        let bridges = Bridges::spawn(bus.clone(), sessions.clone());
        let scripts = ScriptRunner::spawn(bus.clone(), sessions.clone());
        let mut decoders = DecoderRegistry::new();
        let (plugin_list, plugin_templates) =
            plugins::load_plugins(&config.plugins_dir(), &mut decoders);
        let alias_store = config.clone();
        device::spawn_watcher_enriched(
            bus.clone(),
            Duration::from_millis(1000),
            Arc::new(move |p: &mut PortInfo| alias_store.apply_aliases(std::slice::from_mut(p))),
        );
        if opts.open_startup_sessions {
            tokio::spawn(open_startup_sessions(
                sessions.clone(),
                config.clone(),
                bus.clone(),
            ));
        }
        Ok(Arc::new(Self {
            bus,
            sessions,
            config,
            auto,
            bridges,
            scripts,
            decoders: RwLock::new(decoders),
            settings: RwLock::new(settings),
            plugins: RwLock::new(plugin_list),
            plugin_templates: RwLock::new(plugin_templates),
        }))
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.bus.subscribe()
    }

    // ── devices ──
    /// All serial ports, with user aliases filled in.
    pub fn list_ports(&self) -> Result<Vec<PortInfo>> {
        let mut ports = device::list_ports()?;
        self.config.apply_aliases(&mut ports);
        Ok(ports)
    }

    /// Name (or with an empty/None `name`, un-name) the device currently on `port`.
    /// The name follows the device across ports when it has a USB serial number.
    /// Works for ports that are not listed (e.g. a typed /dev path) by port name.
    pub fn set_port_alias(
        &self,
        port: &str,
        name: Option<&str>,
        note: Option<&str>,
    ) -> Result<PortInfo> {
        let mut info = device::list_ports()?
            .into_iter()
            .find(|p| p.name == port || p.name.eq_ignore_ascii_case(port))
            .unwrap_or_else(|| PortInfo {
                name: port.to_string(),
                kind: PortKind::Unknown,
                vid: None,
                pid: None,
                serial_number: None,
                manufacturer: None,
                product: None,
                friendly_name: port.rsplit(['/', '\\']).next().unwrap_or(port).to_string(),
                chip: None,
                alias: None,
                alias_note: None,
            });
        if port.trim().is_empty() {
            return Err(Error::invalid_input("port name is empty"));
        }
        self.config.set_alias(&info.device_key(), name, note)?;
        self.config.apply_aliases(std::slice::from_mut(&mut info));
        Ok(info)
    }

    /// Every stored alias, most recently changed first.
    pub fn list_port_aliases(&self) -> Vec<PortAlias> {
        self.config.list_aliases()
    }
    pub async fn detect_baud(&self, req: BaudDetectRequest) -> Result<BaudDetectResult> {
        // Also covers ports held by monitor sessions (proxy device, tap adapters).
        if self.sessions.session_using_port(&req.port).is_some() {
            return Err(Error::new(ErrorCode::PortBusy, "port is open in a session"));
        }
        device::detect_baud(req).await
    }

    // ── sessions ──
    pub async fn open_session(&self, cfg: SessionConfig) -> Result<SessionId> {
        self.sessions.open(cfg).await
    }
    pub async fn close_session(&self, id: SessionId) -> Result<()> {
        self.sessions.close(id).await
    }
    pub fn list_sessions(&self) -> Vec<SessionInfo> {
        self.sessions.list()
    }
    pub fn rename_session(&self, id: SessionId, name: String) -> Result<()> {
        self.sessions.rename(id, name)
    }
    pub async fn set_framing(&self, id: SessionId, framing: Framing) -> Result<()> {
        self.sessions.set_framing(id, framing).await
    }
    pub async fn send(&self, req: SendRequest) -> Result<usize> {
        self.sessions.send(&req).await
    }
    pub async fn set_signals(
        &self,
        id: SessionId,
        dtr: Option<bool>,
        rts: Option<bool>,
    ) -> Result<()> {
        self.sessions.set_signals(id, dtr, rts).await
    }
    pub async fn send_break(&self, id: SessionId, duration_ms: u64) -> Result<()> {
        self.sessions.send_break(id, duration_ms).await
    }
    pub fn start_repeat(&self, req: RepeatRequest) -> Result<JobId> {
        self.sessions.start_repeat(req)
    }
    pub fn stop_repeat(&self, job: JobId) -> Result<()> {
        self.sessions.stop_repeat(job)
    }
    pub fn send_file(&self, req: SendFileRequest) -> Result<JobId> {
        self.sessions.send_file(req)
    }

    // ── logs ──
    pub fn log_query(&self, q: LogQuery) -> Result<Vec<Frame>> {
        self.sessions.log_query(&q)
    }
    pub fn log_clear(&self, id: SessionId) -> Result<()> {
        self.sessions.log_clear(id)
    }
    pub fn log_export(&self, id: SessionId, path: &Path, format: LogFormat) -> Result<usize> {
        self.sessions.log_export(id, path, format)
    }
    pub fn start_file_log(&self, id: SessionId, path: &Path, format: LogFormat) -> Result<()> {
        self.sessions.start_file_log(id, path, format)
    }
    pub fn stop_file_log(&self, id: SessionId) -> Result<()> {
        self.sessions.stop_file_log(id)
    }
    pub fn file_log_path(&self, id: SessionId) -> Option<String> {
        self.sessions.file_log_path(id)
    }

    // ── startup sessions ──

    /// Every startup entry, in the saved order.
    pub fn list_startup_sessions(&self) -> Vec<StartupSession> {
        self.config.list_startup()
    }

    /// Inserts or replaces (by id) a startup entry. When `link` is a live session,
    /// that session's `startup_id` becomes the entry's id (and no other live session
    /// stays linked to it).
    pub fn save_startup_session(
        &self,
        entry: StartupSession,
        link: Option<SessionId>,
    ) -> Result<()> {
        transport::validate(&entry.config.transport)?;
        if let Some(id) = link {
            if self.sessions.info(id).is_none() {
                return Err(Error::not_found(format!("session {id} does not exist")));
            }
        }
        let startup_id = entry.id.trim().to_string();
        self.config.save_startup(entry)?;
        if let Some(id) = link {
            self.sessions.clear_startup_id(&startup_id);
            self.sessions.set_startup_id(id, Some(startup_id))?;
        }
        Ok(())
    }

    /// Removes a startup entry (a missing id is not an error); live sessions linked
    /// to it stay open but are no longer linked.
    pub fn remove_startup_session(&self, id: &str) -> Result<()> {
        self.config.remove_startup(id)?;
        self.sessions.clear_startup_id(id.trim());
        Ok(())
    }

    // ── settings / profiles / workspaces ──
    pub fn get_settings(&self) -> AppSettings {
        self.settings.read().clone()
    }
    pub fn set_settings(&self, s: AppSettings) -> Result<()> {
        self.config.save_settings(&s)?;
        self.sessions.set_max_log_frames(s.max_log_frames);
        *self.settings.write() = s;
        Ok(())
    }
    pub fn get_profile(&self, key: &DeviceKey) -> Option<DeviceProfile> {
        self.config.get_profile(key)
    }
    pub fn save_profile(&self, p: DeviceProfile) -> Result<()> {
        self.config.save_profile(p)
    }
    pub fn load_workspace(&self, path: &Path) -> Result<Workspace> {
        config::load_workspace(path)
    }
    pub fn save_workspace(&self, path: &Path, ws: &Workspace) -> Result<()> {
        config::save_workspace(path, ws)
    }
    pub fn workspaces_dir(&self) -> PathBuf {
        self.config.workspaces_dir()
    }
    pub fn list_templates(&self) -> Vec<TemplateInfo> {
        let mut t = config::builtin_templates();
        t.extend(self.plugin_templates.read().iter().cloned());
        t
    }

    // ── features ──
    pub fn set_auto_responses(&self, rules: Vec<AutoResponseRule>) -> Result<()> {
        self.auto.set_rules(rules)
    }
    pub fn get_auto_responses(&self) -> Vec<AutoResponseRule> {
        self.auto.rules()
    }
    pub fn start_bridge(&self, cfg: BridgeConfig) -> Result<JobId> {
        self.bridges.start(cfg)
    }
    pub fn stop_bridge(&self, id: JobId) -> Result<()> {
        self.bridges.stop(id)
    }
    pub fn list_bridges(&self) -> Vec<BridgeInfo> {
        self.bridges.list()
    }
    pub fn run_script(&self, req: ScriptRequest) -> Result<RunId> {
        self.scripts.run(req)
    }
    pub fn stop_script(&self, run: RunId) -> Result<()> {
        self.scripts.stop(run)
    }
    pub fn list_decoders(&self) -> Vec<DecoderInfo> {
        self.decoders.read().list()
    }
    pub fn decode(&self, decoder: &str, data: &[u8]) -> Result<Decoded> {
        self.decoders.read().decode(decoder, data)
    }

    // ── plugins ──
    pub fn list_plugins(&self) -> Vec<PluginInfo> {
        self.plugins.read().clone()
    }
    pub fn reload_plugins(&self) -> Vec<PluginInfo> {
        let mut dec = self.decoders.write();
        dec.clear_custom();
        let (list, templates) = plugins::load_plugins(&self.config.plugins_dir(), &mut dec);
        *self.plugins.write() = list.clone();
        *self.plugin_templates.write() = templates;
        list
    }
    pub fn read_plugin_script(&self, plugin_id: &str, script: &str) -> Result<String> {
        plugins::read_plugin_script(&self.config.plugins_dir(), plugin_id, script)
    }
    pub fn plugins_dir(&self) -> PathBuf {
        self.config.plugins_dir()
    }

    /// Called on app exit.
    pub async fn shutdown(&self) {
        self.sessions.close_all().await;
    }
}

/// Name of a startup entry in messages.
fn startup_name(e: &StartupSession) -> String {
    e.config
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| crate::session::manager::default_name(&e.config.transport))
}

/// Opens one startup entry unless a live session already belongs to it.
async fn open_startup(sessions: &SessionManager, e: &StartupSession) -> Result<()> {
    if sessions.session_with_startup_id(&e.id).is_some() {
        return Ok(());
    }
    let id = sessions
        .open_tagged(e.config.clone(), Some(e.id.clone()))
        .await?;
    tracing::info!(session = id, startup = %e.id, name = %startup_name(e), "startup session opened");
    Ok(())
}

/// Opens every enabled startup entry, one by one. Serial-based entries that fail
/// (port not present yet, busy…) are retried every 5 s for a minute.
async fn open_startup_sessions(sessions: Arc<SessionManager>, config: Arc<ConfigStore>, bus: Bus) {
    tokio::time::sleep(STARTUP_DELAY).await;
    let mut retry: Vec<String> = Vec::new();
    for e in config.list_startup().into_iter().filter(|e| e.enabled) {
        if let Err(err) = open_startup(&sessions, &e).await {
            let name = startup_name(&e);
            tracing::warn!(startup = %e.id, %name, "cannot open startup session: {err}");
            bus.emit(Event::Error {
                session: None,
                code: err.code,
                message: format!("Startup \"{name}\": {}", err.message),
            });
            let serial_based = !transport::ports_used(&e.config.transport).is_empty();
            if serial_based && err.code != ErrorCode::InvalidConfig {
                retry.push(e.id.clone());
            }
        }
    }
    let deadline = tokio::time::Instant::now() + STARTUP_RETRY_FOR;
    while !retry.is_empty() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(STARTUP_RETRY_EVERY).await;
        let entries = config.list_startup();
        let mut still = Vec::new();
        for id in retry {
            // Removed, disabled or opened by the user meanwhile: stop retrying.
            let Some(e) = entries.iter().find(|e| e.id == id && e.enabled) else {
                continue;
            };
            match open_startup(&sessions, e).await {
                Ok(()) => {}
                Err(err) => {
                    tracing::debug!(startup = %id, "startup session retry failed: {err}");
                    still.push(id);
                }
            }
        }
        retry = still;
    }
    for id in retry {
        tracing::warn!(startup = %id, "gave up opening startup session after {} s", STARTUP_RETRY_FOR.as_secs());
    }
}
