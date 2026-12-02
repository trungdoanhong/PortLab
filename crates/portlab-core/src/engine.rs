//! Facade used by the Tauri shell. Every Tauri command maps to one method here.
//! OWNER: lead (integration). Module owners must keep the signatures they expose
//! compatible with these calls.

use crate::bus::Bus;
use crate::config::{self, ConfigStore};
use crate::device;
use crate::error::{Error, Result};
use crate::features::{plugins, AutoResponder, Bridges, DecoderRegistry, ScriptRunner};
use crate::session::SessionManager;
use crate::types::*;
use parking_lot::RwLock;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;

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
    pub fn new(data_dir: PathBuf) -> Result<Arc<Self>> {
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
        device::spawn_watcher(bus.clone(), Duration::from_millis(1000));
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
    pub fn list_ports(&self) -> Result<Vec<PortInfo>> {
        device::list_ports()
    }
    pub async fn detect_baud(&self, req: BaudDetectRequest) -> Result<BaudDetectResult> {
        let busy = self.sessions.list().into_iter().any(|s| {
            matches!(&s.config.transport, TransportConfig::Serial(c) if c.port == req.port)
                && s.state != SessionState::Closed
        });
        if busy {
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
