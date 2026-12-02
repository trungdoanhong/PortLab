use super::jobs::{self, FileJob, RepeatJob};
use super::runtime::{Meta, Session};
use crate::bus::Bus;
use crate::error::{Error, Result};
use crate::pipeline;
use crate::store::{self, FileLogger};
use crate::transport::{self, Transport, EVENT_CHANNEL_CAPACITY};
use crate::types::*;
use parking_lot::{Mutex, RwLock};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};

/// Owns every open session. For each session it runs the transport, frames RX
/// bytes (one Framer per peer), assigns seq numbers, stores frames in a LogRing,
/// writes the optional FileLogger, tracks Stats, and emits on the Bus:
/// `Event::Frame` (RX and TX), `State`, `Error`, `PeerConnected/Disconnected`,
/// `Signals` (serial, polled ~4 Hz, only on change), `Stats` (~1 Hz), `RepeatDone`.
///
/// Every method is safe to call concurrently (`&self`; interior locking).
pub struct SessionManager {
    bus: Bus,
    sessions: RwLock<HashMap<SessionId, Arc<Session>>>,
    next_id: AtomicU32,
    max_log_frames: AtomicUsize,
    jobs: Mutex<HashMap<JobId, JobEntry>>,
    next_job: AtomicU32,
    /// Serial ports currently being opened (guards against two concurrent opens).
    opening_ports: Mutex<HashSet<String>>,
}

struct JobEntry {
    session: SessionId,
    cancel: watch::Sender<bool>,
}

/// Removes serial port names from `opening_ports` when dropped.
struct PortReservation<'a> {
    set: &'a Mutex<HashSet<String>>,
    keys: Vec<String>,
}

impl Drop for PortReservation<'_> {
    fn drop(&mut self) {
        let mut set = self.set.lock();
        for k in &self.keys {
            set.remove(k);
        }
    }
}

/// Port names compare case-insensitively on Windows ("COM3" == "com3").
fn port_key(port: &str) -> String {
    let p = port.trim();
    if cfg!(windows) {
        p.to_ascii_uppercase()
    } else {
        p.to_string()
    }
}

fn short_port(port: &str) -> String {
    let p = port.trim();
    p.strip_prefix("/dev/").unwrap_or(p).to_string()
}

/// True when two TCP listening addresses would collide (same port, and the same
/// host or one of them listening on every interface).
fn listen_conflict(a: &(String, u16), b: &(String, u16)) -> bool {
    let any = |h: &str| matches!(h, "0.0.0.0" | "::" | "[::]");
    a.1 != 0 && a.1 == b.1 && (a.0 == b.0 || any(&a.0) || any(&b.0))
}

/// Name a session gets when the user did not give one.
pub(crate) fn default_name(t: &TransportConfig) -> String {
    match t {
        TransportConfig::Serial(c) => short_port(&c.port),
        TransportConfig::SerialProxy(c) => format!("Monitor {}", short_port(&c.device.port)),
        TransportConfig::SerialTap(c) => {
            format!("Tap {} / {}", short_port(&c.a.port), short_port(&c.b.port))
        }
        TransportConfig::TcpClient(c) => format!("{}:{}", c.host.trim(), c.port),
        TransportConfig::TcpServer(c) => format!("TCP server :{}", c.port),
        TransportConfig::Udp(c) => format!("UDP :{}", c.local_port),
        TransportConfig::SerialShare(c) => match &c.net {
            ShareNet::TcpServer { port, .. } => {
                format!("Share {} → :{port}", short_port(&c.device.port))
            }
            ShareNet::TcpClient { host, port, .. } => {
                format!(
                    "Share {} → {}:{port}",
                    short_port(&c.device.port),
                    host.trim()
                )
            }
        },
        TransportConfig::VirtualShare(c) => match &c.net {
            ShareNet::TcpServer { port, .. } => format!("Virtual port ← :{port}"),
            ShareNet::TcpClient { host, port, .. } => {
                format!("Virtual port ← {}:{port}", host.trim())
            }
        },
    }
}

fn session_not_found(id: SessionId) -> Error {
    Error::not_found(format!("session {id} does not exist"))
}

fn runtime() -> Result<tokio::runtime::Handle> {
    tokio::runtime::Handle::try_current()
        .map_err(|_| Error::other("background jobs need a tokio runtime"))
}

impl SessionManager {
    /// `max_log_frames` = LogRing capacity per session.
    pub fn new(bus: Bus, max_log_frames: usize) -> Arc<Self> {
        Arc::new(Self {
            bus,
            sessions: RwLock::new(HashMap::new()),
            next_id: AtomicU32::new(1),
            max_log_frames: AtomicUsize::new(max_log_frames.max(1)),
            jobs: Mutex::new(HashMap::new()),
            next_job: AtomicU32::new(1),
            opening_ports: Mutex::new(HashSet::new()),
        })
    }

    pub(super) fn bus(&self) -> &Bus {
        &self.bus
    }

    fn get(&self, id: SessionId) -> Result<Arc<Session>> {
        self.sessions
            .read()
            .get(&id)
            .cloned()
            .ok_or_else(|| session_not_found(id))
    }

    /// Session holding serial port `port` open, if any.
    pub fn session_using_port(&self, port: &str) -> Option<SessionId> {
        let key = port_key(port);
        self.sessions.read().values().find_map(|s| {
            let m = s.meta.lock();
            transport::ports_used(&m.config.transport)
                .iter()
                .any(|p| port_key(p) == key)
                .then_some(s.id)
        })
    }

    /// Fails with `PortBusy` if one of the ports `t` needs is open in another session
    /// or being opened. Keys of unix virtual ports (proxy / virtual share symlinks) are
    /// reserved too (two sessions cannot publish the same path), and so are TCP
    /// listening ports of other sessions (`AddressInUse`).
    fn reserve_ports(&self, t: &TransportConfig) -> Result<PortReservation<'_>> {
        let mut ports = transport::ports_used(t);
        let link = transport::virtual_link(t);
        if let Some(listen) = transport::tcp_listen(t) {
            let other = self.sessions.read().values().find_map(|s| {
                let m = s.meta.lock();
                transport::tcp_listen(&m.config.transport)
                    .is_some_and(|l| listen_conflict(&l, &listen))
                    .then_some(s.id)
            });
            if let Some(id) = other {
                return Err(Error::new(
                    ErrorCode::AddressInUse,
                    format!("TCP port {} is already used by session {id}", listen.1),
                ));
            }
        }
        let mut opening = self.opening_ports.lock();
        for port in &ports {
            if let Some(id) = self.session_using_port(port) {
                return Err(Error::new(
                    ErrorCode::PortBusy,
                    format!("{port} is already open in session {id}"),
                ));
            }
        }
        if let Some(link) = &link {
            let key = port_key(link);
            let other = self.sessions.read().values().find_map(|s| {
                let m = s.meta.lock();
                transport::virtual_link(&m.config.transport)
                    .is_some_and(|l| port_key(&l) == key)
                    .then_some(s.id)
            });
            if let Some(id) = other {
                return Err(Error::new(
                    ErrorCode::PortBusy,
                    format!("virtual port {link} is already published by session {id}"),
                ));
            }
            ports.push(format!("virtual:{link}"));
        }
        let mut keys = Vec::with_capacity(ports.len());
        for port in &ports {
            let key = port_key(port);
            if !opening.insert(key.clone()) {
                for k in &keys {
                    opening.remove(k);
                }
                return Err(Error::new(
                    ErrorCode::PortBusy,
                    format!(
                        "{} is already being opened",
                        port.trim_start_matches("virtual:")
                    ),
                ));
            }
            keys.push(key);
        }
        Ok(PortReservation {
            set: &self.opening_ports,
            keys,
        })
    }

    /// Starts connecting and returns immediately with the new id; progress is
    /// reported via `Event::State`. Config errors (bad port name, port busy on
    /// first open, address in use) are returned directly as Err.
    pub async fn open(&self, cfg: SessionConfig) -> Result<SessionId> {
        self.open_tagged(cfg, None).await
    }

    /// [`Self::open`] for a session opened from a startup entry: `startup_id` is set
    /// before the first event, so `SessionInfo.startup_id` is visible right away.
    pub async fn open_tagged(
        &self,
        cfg: SessionConfig,
        startup_id: Option<String>,
    ) -> Result<SessionId> {
        transport::validate(&cfg.transport)?;
        let _reservation = self.reserve_ports(&cfg.transport)?;

        let (ev_tx, ev_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let (transport, info) = Transport::open(&cfg.transport, ev_tx)
            .await
            .inspect_err(|e| tracing::warn!("open session failed: {e}"))?;

        let mut cfg = cfg;
        if let Some(port) = info.local_port {
            match &mut cfg.transport {
                TransportConfig::TcpServer(c) if c.port == 0 => c.port = port,
                TransportConfig::Udp(c) if c.local_port == 0 => c.local_port = port,
                TransportConfig::SerialShare(SerialShareConfig {
                    net: ShareNet::TcpServer { port: p, .. },
                    ..
                })
                | TransportConfig::VirtualShare(VirtualShareConfig {
                    net: ShareNet::TcpServer { port: p, .. },
                    ..
                }) if *p == 0 => *p = port,
                _ => {}
            }
        }
        if let Some(vp) = info.virtual_port.clone() {
            match &mut cfg.transport {
                TransportConfig::SerialProxy(c) => c.virtual_port = Some(vp),
                TransportConfig::VirtualShare(c) => c.virtual_port = Some(vp),
                _ => {}
            }
        }
        let name = cfg
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| default_name(&cfg.transport));

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let state = info.initial_state;
        let meta = Meta {
            name: name.clone(),
            config: cfg,
            state,
            peers: info.peers.clone(),
            startup_id,
        };
        {
            // Under the write lock (no await): anyone reacting to the first State
            // event already finds the session, and the initial State precedes
            // everything its task emits.
            let mut sessions = self.sessions.write();
            self.bus.emit(Event::State {
                session: id,
                state,
                message: None,
            });
            let session = Session::start(
                id,
                meta,
                self.max_log_frames.load(Ordering::Relaxed),
                transport,
                ev_rx,
                self.bus.clone(),
            );
            sessions.insert(id, session);
        }
        tracing::info!(session = id, %name, ?state, "session opened");
        Ok(id)
    }

    /// Stops the transport, flushes framer + file log, emits State(Closed),
    /// and removes the session (its log is discarded).
    pub async fn close(&self, id: SessionId) -> Result<()> {
        let session = self
            .sessions
            .write()
            .remove(&id)
            .ok_or_else(|| session_not_found(id))?;
        self.cancel_jobs_of(id);
        session.shutdown().await;
        tracing::info!(session = id, "session closed");
        Ok(())
    }

    /// Closes every session (app shutdown).
    pub async fn close_all(&self) {
        let ids: Vec<SessionId> = self.sessions.read().keys().copied().collect();
        for id in ids {
            if let Err(e) = self.close(id).await {
                tracing::debug!(session = id, "close_all: {e}");
            }
        }
    }

    /// All open sessions, ordered by id.
    pub fn list(&self) -> Vec<SessionInfo> {
        let mut sessions: Vec<Arc<Session>> = self.sessions.read().values().cloned().collect();
        sessions.sort_by_key(|s| s.id);
        sessions.iter().map(|s| s.info()).collect()
    }

    pub fn info(&self, id: SessionId) -> Option<SessionInfo> {
        self.get(id).ok().map(|s| s.info())
    }

    /// Links (or with None unlinks) a live session to a startup entry.
    pub fn set_startup_id(&self, id: SessionId, startup_id: Option<String>) -> Result<()> {
        self.get(id)?.meta.lock().startup_id = startup_id;
        Ok(())
    }

    /// Unlinks every live session from the startup entry `startup_id`.
    pub fn clear_startup_id(&self, startup_id: &str) {
        for s in self.sessions.read().values() {
            let mut m = s.meta.lock();
            if m.startup_id.as_deref() == Some(startup_id) {
                m.startup_id = None;
            }
        }
    }

    /// The live session opened from / linked to the startup entry `startup_id`.
    pub fn session_with_startup_id(&self, startup_id: &str) -> Option<SessionId> {
        self.sessions
            .read()
            .values()
            .find_map(|s| (s.meta.lock().startup_id.as_deref() == Some(startup_id)).then_some(s.id))
    }

    pub fn rename(&self, id: SessionId, name: String) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::invalid_input("session name cannot be empty"));
        }
        let session = self.get(id)?;
        let mut meta = session.meta.lock();
        meta.name = name.to_string();
        meta.config.name = Some(name.to_string());
        Ok(())
    }

    /// Flushes pending bytes with the old framing, then switches.
    pub async fn set_framing(&self, id: SessionId, framing: Framing) -> Result<()> {
        self.get(id)?.set_framing(framing).await
    }

    /// Encode payload (pipeline::encode_payload) and write. Returns bytes written.
    pub async fn send(&self, req: &SendRequest) -> Result<usize> {
        let session = self.get(req.session)?;
        let data = pipeline::encode_payload(&req.payload)?;
        session.send(data, &req.target).await
    }

    /// Write raw bytes. Emits a TX Frame. Used by features (bridge, auto-response, scripts).
    pub async fn send_bytes(&self, id: SessionId, data: Vec<u8>, target: Target) -> Result<usize> {
        self.get(id)?.send(data, &target).await
    }

    /// Serial and serial proxy (device side).
    pub async fn set_signals(
        &self,
        id: SessionId,
        dtr: Option<bool>,
        rts: Option<bool>,
    ) -> Result<()> {
        let session = self.get(id)?;
        if dtr.is_none() && rts.is_none() {
            return Ok(());
        }
        session.transport.set_signals(dtr, rts).await
    }

    /// Serial and serial proxy (device side).
    pub async fn send_break(&self, id: SessionId, duration_ms: u64) -> Result<()> {
        self.get(id)?
            .transport
            .send_break(Duration::from_millis(duration_ms))
            .await
    }

    /// Registers a job and returns its id and cancellation receiver.
    fn register_job(&self, session: SessionId) -> (JobId, watch::Receiver<bool>) {
        let job = self.next_job.fetch_add(1, Ordering::Relaxed);
        let (cancel, rx) = watch::channel(false);
        self.jobs.lock().insert(job, JobEntry { session, cancel });
        (job, rx)
    }

    /// Called by a job task when it ends: forget it and emit RepeatDone.
    pub(super) fn finish_job(&self, job: JobId) {
        self.jobs.lock().remove(&job);
        self.bus.emit(Event::RepeatDone { job });
    }

    fn cancel_jobs_of(&self, session: SessionId) {
        for entry in self.jobs.lock().values() {
            if entry.session == session {
                entry.cancel.send_replace(true);
            }
        }
    }

    /// Periodic send; emits RepeatDone when `count` is reached or the session closes.
    pub fn start_repeat(self: &Arc<Self>, req: RepeatRequest) -> Result<JobId> {
        let rt = runtime()?;
        self.get(req.send.session)?;
        if req.interval_ms == 0 {
            return Err(Error::invalid_input(
                "repeat interval must be at least 1 ms",
            ));
        }
        let data = pipeline::encode_payload(&req.send.payload)?;
        if data.is_empty() {
            return Err(Error::invalid_input(
                "nothing to send: the payload is empty",
            ));
        }
        let (job, cancel) = self.register_job(req.send.session);
        let spec = RepeatJob {
            job,
            session: req.send.session,
            data,
            target: req.send.target,
            interval: Duration::from_millis(req.interval_ms),
            count: req.count,
        };
        tracing::debug!(job, session = spec.session, interval_ms = req.interval_ms, count = ?req.count, "repeat job started");
        rt.spawn(jobs::run_repeat(Arc::downgrade(self), spec, cancel));
        Ok(job)
    }

    /// Stops a repeat or send-file job. RepeatDone is emitted when it has stopped.
    pub fn stop_repeat(&self, job: JobId) -> Result<()> {
        match self.jobs.lock().get(&job) {
            Some(entry) => {
                entry.cancel.send_replace(true);
                Ok(())
            }
            None => Err(Error::not_found(format!("job {job} is not running"))),
        }
    }

    /// Streams a file in chunks; returns a job id stoppable with `stop_repeat`.
    /// Emits RepeatDone when finished.
    pub fn send_file(self: &Arc<Self>, req: SendFileRequest) -> Result<JobId> {
        let rt = runtime()?;
        self.get(req.session)?;
        if req.chunk_size == 0 {
            return Err(Error::invalid_input("chunk size must be at least 1 byte"));
        }
        let chunk_size = req.chunk_size.min(MAX_FRAME_LEN);
        let file = std::fs::File::open(&req.path).map_err(|e| {
            let mut err = Error::from(e);
            err.message = format!("{}: {}", req.path, err.message);
            err
        })?;
        let meta = file.metadata().map_err(Error::from)?;
        if !meta.is_file() {
            return Err(Error::invalid_input(format!("{} is not a file", req.path)));
        }
        let (job, cancel) = self.register_job(req.session);
        let spec = FileJob {
            job,
            session: req.session,
            file: tokio::fs::File::from_std(file),
            path: req.path,
            chunk_size,
            delay: Duration::from_millis(req.delay_ms),
            target: req.target,
        };
        tracing::info!(job, session = spec.session, path = %spec.path, bytes = meta.len(), "send file started");
        rt.spawn(jobs::run_send_file(Arc::downgrade(self), spec, cancel));
        Ok(job)
    }

    pub fn log_query(&self, q: &LogQuery) -> Result<Vec<Frame>> {
        let session = self.get(q.session)?;
        let rec = session.rec.lock();
        rec.ring.query(q)
    }

    pub fn log_clear(&self, id: SessionId) -> Result<()> {
        self.get(id)?.rec.lock().ring.clear();
        Ok(())
    }

    /// Writes the session's in-memory log to `path`. Returns frames written.
    pub fn log_export(&self, id: SessionId, path: &Path, format: LogFormat) -> Result<usize> {
        let session = self.get(id)?;
        // Copy out so the RX path is not blocked while the file is written.
        let frames: Vec<Frame> = session.rec.lock().ring.iter().cloned().collect();
        store::export(frames.iter(), path, format)
    }

    /// Start appending every new frame of the session to `path`.
    pub fn start_file_log(&self, id: SessionId, path: &Path, format: LogFormat) -> Result<()> {
        let session = self.get(id)?;
        let logger = FileLogger::create(path, format)?;
        session.start_file_log(logger, path.to_path_buf())?;
        tracing::info!(session = id, path = %path.display(), ?format, "file log started");
        Ok(())
    }

    /// Stops the active file log (no-op if none).
    pub fn stop_file_log(&self, id: SessionId) -> Result<()> {
        self.get(id)?.stop_file_log()
    }

    /// Path of the active file log, if any.
    pub fn file_log_path(&self, id: SessionId) -> Option<String> {
        self.get(id).ok()?.file_log_path()
    }

    /// Change ring capacity for all current and future sessions.
    pub fn set_max_log_frames(&self, n: usize) {
        let n = n.max(1);
        self.max_log_frames.store(n, Ordering::Relaxed);
        let sessions: Vec<Arc<Session>> = self.sessions.read().values().cloned().collect();
        for s in sessions {
            s.rec.lock().ring.set_capacity(n);
        }
    }
}
