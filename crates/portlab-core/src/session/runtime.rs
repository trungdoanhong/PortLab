//! One open session: its transport, metadata, frame recorder and the task that
//! turns transport events into frames and bus events.
//!
//! Locking: `meta` and `rec` are independent `parking_lot` mutexes, never held at
//! the same time and never across an `.await`. `rec` serialises seq assignment,
//! the log ring, the file log and the bus emission of frames, so frames reach the
//! bus in seq order.

use crate::bus::Bus;
use crate::error::{Error, Result};
use crate::pipeline::{Framer, StatsTracker};
use crate::store::{FileLogger, LogRing};
use crate::transport::{Transport, TransportEvent};
use crate::types::{
    now_us, Direction, Event, Frame, Framing, SerialConfig, SessionConfig, SessionId, SessionInfo,
    SessionState, Target, Timestamp, TransportConfig, MAX_FRAME_LEN,
};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior};

/// Stats events and file-log flushes happen this often.
const TICK: Duration = Duration::from_secs(1);
/// Lower bound for framer timer sleeps (guards against a busy loop on a stale deadline).
const MIN_TIMER: Duration = Duration::from_micros(500);
/// Transport events handled per wake-up before yielding to timers / control.
const EVENT_BATCH: usize = 64;
const CTRL_TIMEOUT: Duration = Duration::from_secs(3);

/// User-visible session description.
pub(super) struct Meta {
    pub name: String,
    pub config: SessionConfig,
    pub state: SessionState,
    pub peers: Vec<String>,
    /// Startup entry this session was opened from / is linked to.
    pub startup_id: Option<String>,
}

struct FileLog {
    logger: FileLogger,
    path: PathBuf,
}

/// Everything that must change atomically when a frame is recorded.
pub(super) struct Recorder {
    next_seq: u64,
    pub ring: LogRing,
    file: Option<FileLog>,
    stats: StatsTracker,
}

pub(super) enum Ctrl {
    SetFraming {
        framing: Framing,
        reply: oneshot::Sender<()>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

pub(super) struct Session {
    pub id: SessionId,
    pub meta: Mutex<Meta>,
    pub rec: Mutex<Recorder>,
    pub transport: Transport,
    bus: Bus,
    ctrl_tx: mpsc::Sender<Ctrl>,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl Session {
    /// Creates the session and starts its event task.
    pub fn start(
        id: SessionId,
        meta: Meta,
        ring_capacity: usize,
        transport: Transport,
        events: mpsc::Receiver<TransportEvent>,
        bus: Bus,
    ) -> Arc<Self> {
        let framing = meta.config.framing.clone();
        let (ctrl_tx, ctrl_rx) = mpsc::channel(8);
        let session = Arc::new(Self {
            id,
            meta: Mutex::new(meta),
            rec: Mutex::new(Recorder {
                next_seq: 0,
                ring: LogRing::new(ring_capacity.max(1)),
                file: None,
                stats: StatsTracker::new(),
            }),
            transport,
            bus,
            ctrl_tx,
            task: Mutex::new(None),
        });
        let task = tokio::spawn(run(session.clone(), events, ctrl_rx, framing));
        *session.task.lock() = Some(task);
        session
    }

    pub fn info(&self) -> SessionInfo {
        let (name, config, state, peers, startup_id) = {
            let m = self.meta.lock();
            (
                m.name.clone(),
                m.config.clone(),
                m.state,
                m.peers.clone(),
                m.startup_id.clone(),
            )
        };
        let stats = self.rec.lock().stats.snapshot(now_us());
        SessionInfo {
            id: self.id,
            name,
            config,
            state,
            stats,
            peers,
            startup_id,
        }
    }

    /// Assigns the next seq, stores, logs and emits one frame.
    fn record(&self, dir: Direction, ts: Timestamp, data: Vec<u8>, peer: Option<String>) {
        let mut file_error = None;
        {
            let mut guard = self.rec.lock();
            let rec = &mut *guard;
            rec.next_seq += 1;
            let frame = Frame {
                session: self.id,
                seq: rec.next_seq,
                ts,
                dir,
                data,
                peer,
            };
            let now = now_us();
            match dir {
                Direction::Tx => rec.stats.record_tx(frame.data.len(), 1, now),
                Direction::Rx => rec.stats.record_rx(0, 1, now),
            }
            if let Some(f) = rec.file.as_mut() {
                if let Err(e) = f.logger.write(&frame) {
                    file_error = Some((e, f.path.clone()));
                }
            }
            if file_error.is_some() {
                rec.file = None;
                rec.stats.record_error();
            }
            rec.ring.push(frame.clone());
            // Emitted under the lock so the bus sees frames in seq order.
            self.bus.emit(Event::Frame(frame));
        }
        if let Some((e, path)) = file_error {
            self.report_file_log_failure(e, &path);
        }
    }

    fn report_file_log_failure(&self, e: Error, path: &std::path::Path) {
        tracing::warn!(session = self.id, path = %path.display(), "file log stopped: {e}");
        self.bus.emit(Event::Error {
            session: Some(self.id),
            code: e.code,
            message: format!("file log {} stopped: {}", path.display(), e.message),
        });
    }

    /// Writes to the transport, then records the TX frame(s). Returns bytes written.
    pub async fn send(&self, data: Vec<u8>, target: &Target) -> Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let ts = now_us();
        match self.transport.write(data.clone(), target).await {
            Ok(w) => {
                if data.len() <= MAX_FRAME_LEN {
                    self.record(Direction::Tx, ts, data, w.peer);
                } else {
                    for chunk in data.chunks(MAX_FRAME_LEN) {
                        self.record(Direction::Tx, ts, chunk.to_vec(), w.peer.clone());
                    }
                }
                Ok(w.bytes)
            }
            Err(e) => {
                self.rec.lock().stats.record_error();
                tracing::debug!(session = self.id, "send failed: {e}");
                Err(e)
            }
        }
    }

    pub async fn set_framing(&self, framing: Framing) -> Result<()> {
        let (reply, rx) = oneshot::channel();
        self.ctrl_tx
            .send(Ctrl::SetFraming {
                framing: framing.clone(),
                reply,
            })
            .await
            .map_err(|_| Error::other("session is closing"))?;
        rx.await.map_err(|_| Error::other("session is closing"))?;
        self.meta.lock().config.framing = framing;
        Ok(())
    }

    /// Starts logging every new frame to `path` (replacing any active file log).
    pub fn start_file_log(&self, logger: FileLogger, path: PathBuf) -> Result<()> {
        let old = self.rec.lock().file.replace(FileLog { logger, path });
        if let Some(mut old) = old {
            old.logger.flush()?;
        }
        Ok(())
    }

    pub fn stop_file_log(&self) -> Result<()> {
        let old = self.rec.lock().file.take();
        match old {
            Some(mut f) => {
                tracing::info!(session = self.id, path = %f.path.display(), "file log stopped");
                f.logger.flush()
            }
            None => Ok(()),
        }
    }

    pub fn file_log_path(&self) -> Option<String> {
        self.rec
            .lock()
            .file
            .as_ref()
            .map(|f| f.path.display().to_string())
    }

    fn flush_file_log(&self) {
        let mut guard = self.rec.lock();
        let rec = &mut *guard;
        let failed = match rec.file.as_mut() {
            Some(f) => f.logger.flush().err().map(|e| (e, f.path.clone())),
            None => None,
        };
        if failed.is_some() {
            rec.file = None;
            rec.stats.record_error();
        }
        drop(guard);
        if let Some((e, path)) = failed {
            self.report_file_log_failure(e, &path);
        }
    }

    fn emit_stats(&self) {
        let stats = self.rec.lock().stats.snapshot(now_us());
        self.bus.emit(Event::Stats {
            session: self.id,
            stats,
        });
    }

    fn set_state(&self, state: SessionState, message: Option<String>) {
        self.meta.lock().state = state;
        self.bus.emit(Event::State {
            session: self.id,
            state,
            message,
        });
    }

    /// Stops the transport, drains and flushes pending frames, stops the file log
    /// and emits `State(Closed)`.
    pub async fn shutdown(&self) {
        self.transport.shutdown().await;
        let (reply, rx) = oneshot::channel();
        if self.ctrl_tx.send(Ctrl::Shutdown { reply }).await.is_ok()
            && tokio::time::timeout(CTRL_TIMEOUT, rx).await.is_err()
        {
            tracing::warn!(
                session = self.id,
                "session task did not acknowledge shutdown"
            );
        }
        let task = self.task.lock().take();
        if let Some(task) = task {
            crate::transport::join_task(task, "session").await;
        }
        if let Err(e) = self.stop_file_log() {
            tracing::warn!(session = self.id, "flushing file log on close failed: {e}");
        }
        self.meta.lock().peers.clear();
        self.set_state(SessionState::Closed, None);
    }
}

// ───────────────────────────── event task ─────────────────────────────

/// One framer per peer (`None` = the single stream of serial / TCP client).
struct Framers {
    framing: Framing,
    map: HashMap<Option<String>, Framer>,
}

impl Framers {
    fn get(&mut self, peer: &Option<String>) -> &mut Framer {
        let framing = &self.framing;
        self.map
            .entry(peer.clone())
            .or_insert_with(|| Framer::new(framing.clone()))
    }

    fn flush_peer(&mut self, s: &Session, peer: &Option<String>) {
        if let Some(f) = self.map.get_mut(peer) {
            if let Some((ts, data)) = f.flush() {
                s.record(Direction::Rx, ts, data, peer.clone());
            }
        }
    }

    fn flush_all(&mut self, s: &Session) {
        for (peer, f) in self.map.iter_mut() {
            if let Some((ts, data)) = f.flush() {
                s.record(Direction::Rx, ts, data, peer.clone());
            }
        }
    }

    fn set_framing(&mut self, framing: Framing) {
        for f in self.map.values_mut() {
            f.set_framing(framing.clone());
        }
        self.framing = framing;
    }

    /// Earliest framer deadline as a tokio instant.
    fn next_wake(&self) -> Option<Instant> {
        let earliest = self.map.values().filter_map(|f| f.next_deadline()).min()?;
        let wait = Duration::from_micros(earliest.saturating_sub(now_us())).max(MIN_TIMER);
        Some(Instant::now() + wait)
    }

    fn poll_timeouts(&mut self, s: &Session) {
        let now = now_us();
        for (peer, f) in self.map.iter_mut() {
            if let Some((ts, data)) = f.poll_timeout(now) {
                s.record(Direction::Rx, ts, data, peer.clone());
            }
        }
    }
}

fn handle_event(s: &Session, framers: &mut Framers, ev: TransportEvent) {
    match ev {
        TransportEvent::Data {
            peer,
            data,
            ts,
            boundary,
        } => {
            s.rec.lock().stats.record_rx(data.len(), 0, now_us());
            let framer = framers.get(&peer);
            let mut frames = framer.push(&data, ts);
            if boundary {
                frames.extend(framer.flush());
            }
            for (ts, d) in frames {
                s.record(Direction::Rx, ts, d, peer.clone());
            }
        }
        TransportEvent::State { state, message } => {
            if state != SessionState::Connected {
                framers.flush_all(s);
            }
            tracing::info!(
                session = s.id,
                ?state,
                message = message.as_deref().unwrap_or(""),
                "session state"
            );
            s.set_state(state, message);
        }
        TransportEvent::Error(e) => {
            s.rec.lock().stats.record_error();
            s.bus.emit(Event::Error {
                session: Some(s.id),
                code: e.code,
                message: e.message,
            });
        }
        TransportEvent::PeerConnected(peer) => {
            {
                let mut m = s.meta.lock();
                if !m.peers.contains(&peer) {
                    m.peers.push(peer.clone());
                }
            }
            s.bus.emit(Event::PeerConnected {
                session: s.id,
                peer,
            });
        }
        TransportEvent::PeerDisconnected(peer) => {
            let key = Some(peer.clone());
            framers.flush_peer(s, &key);
            framers.map.remove(&key);
            s.meta.lock().peers.retain(|p| p != &peer);
            s.bus.emit(Event::PeerDisconnected {
                session: s.id,
                peer,
            });
        }
        TransportEvent::Signals(signals) => {
            s.bus.emit(Event::Signals {
                session: s.id,
                signals,
            });
        }
        TransportEvent::Notice(message) => {
            tracing::info!(session = s.id, %message, "session notice");
            s.bus.emit(Event::Notice {
                session: s.id,
                message,
            });
        }
        TransportEvent::DeviceSettings(device) => match &mut s.meta.lock().config.transport {
            TransportConfig::SerialProxy(c) => c.device = device,
            TransportConfig::SerialShare(c) => c.device = device,
            TransportConfig::VirtualShare(c) => {
                c.line = SerialConfig {
                    port: c.line.port.clone(),
                    ..device
                }
            }
            _ => {}
        },
    }
}

async fn run(
    s: Arc<Session>,
    mut events: mpsc::Receiver<TransportEvent>,
    mut ctrl: mpsc::Receiver<Ctrl>,
    framing: Framing,
) {
    let mut framers = Framers {
        framing,
        map: HashMap::new(),
    };
    let mut tick = tokio::time::interval_at(Instant::now() + TICK, TICK);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut events_open = true;

    loop {
        let wake = framers.next_wake();
        tokio::select! {
            c = ctrl.recv() => match c {
                Some(Ctrl::SetFraming { framing, reply }) => {
                    framers.flush_all(&s);
                    framers.set_framing(framing);
                    let _ = reply.send(());
                }
                Some(Ctrl::Shutdown { reply }) => {
                    // The transport is already stopped: handle what it left behind.
                    while let Ok(ev) = events.try_recv() {
                        handle_event(&s, &mut framers, ev);
                    }
                    framers.flush_all(&s);
                    s.flush_file_log();
                    s.emit_stats();
                    let _ = reply.send(());
                    return;
                }
                None => {
                    framers.flush_all(&s);
                    return;
                }
            },
            ev = events.recv(), if events_open => match ev {
                Some(ev) => {
                    handle_event(&s, &mut framers, ev);
                    for _ in 0..EVENT_BATCH {
                        match events.try_recv() {
                            Ok(ev) => handle_event(&s, &mut framers, ev),
                            Err(_) => break,
                        }
                    }
                }
                None => {
                    events_open = false;
                    framers.flush_all(&s);
                }
            },
            _ = tokio::time::sleep_until(wake.unwrap_or_else(|| Instant::now() + TICK)), if wake.is_some() => {
                framers.poll_timeouts(&s);
            }
            _ = tick.tick() => {
                s.emit_stats();
                s.flush_file_log();
            }
        }
    }
}
