use crate::bus::Bus;
use crate::error::{Error, Result};
use crate::session::SessionManager;
use crate::types::{
    BridgeConfig, BridgeInfo, Direction, ErrorCode, Event, JobId, SessionId, SessionState, Target,
};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;

/// Forwards RX frames of session A to session B (and back if bidirectional).
/// Stops with `BridgeStopped` when either session closes.
///
/// Only RX frames are forwarded, so the TX frames a bridge produces can never
/// loop back into it. Frames are forwarded in order, one bridge task each.
pub struct Bridges {
    shared: Arc<Shared>,
    sessions: Arc<SessionManager>,
    runtime: Option<tokio::runtime::Handle>,
    next_id: AtomicU32,
}

struct Shared {
    bus: Bus,
    active: Mutex<HashMap<JobId, Entry>>,
}

struct Entry {
    config: BridgeConfig,
    a_to_b: Arc<AtomicU64>,
    b_to_a: Arc<AtomicU64>,
    stop: watch::Sender<bool>,
}

impl Shared {
    /// Remove the bridge and announce it, exactly once (whoever removes it emits).
    fn finish(&self, id: JobId, reason: String) {
        let removed = self.active.lock().remove(&id);
        if let Some(entry) = removed {
            let _ = entry.stop.send(true);
            self.bus.emit(Event::BridgeStopped { id, reason });
        }
    }
}

impl Bridges {
    pub fn spawn(bus: Bus, sessions: Arc<SessionManager>) -> Arc<Self> {
        Arc::new(Self {
            shared: Arc::new(Shared {
                bus,
                active: Mutex::new(HashMap::new()),
            }),
            sessions,
            runtime: tokio::runtime::Handle::try_current().ok(),
            next_id: AtomicU32::new(1),
        })
    }

    /// Err if a == b or a session does not exist.
    pub fn start(&self, cfg: BridgeConfig) -> Result<JobId> {
        if cfg.a == cfg.b {
            return Err(Error::invalid_config(
                "a bridge needs two different sessions",
            ));
        }
        for id in [cfg.a, cfg.b] {
            match self.sessions.info(id) {
                Some(info) if info.state != SessionState::Closed => {}
                _ => return Err(Error::not_found(format!("session {id} not found"))),
            }
        }
        let runtime = self
            .runtime
            .clone()
            .or_else(|| tokio::runtime::Handle::try_current().ok())
            .ok_or_else(|| Error::other("bridges need a tokio runtime"))?;

        let mut active = self.shared.active.lock();
        // Refuse a second bridge forwarding the same direction (data would be doubled).
        let dirs = |c: &BridgeConfig| {
            let mut v = vec![(c.a, c.b)];
            if c.bidirectional {
                v.push((c.b, c.a));
            }
            v
        };
        let new_dirs = dirs(&cfg);
        if active
            .values()
            .any(|e| dirs(&e.config).iter().any(|d| new_dirs.contains(d)))
        {
            return Err(Error::invalid_config(format!(
                "sessions {} and {} are already bridged",
                cfg.a, cfg.b
            )));
        }

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (stop_tx, stop_rx) = watch::channel(false);
        let a_to_b = Arc::new(AtomicU64::new(0));
        let b_to_a = Arc::new(AtomicU64::new(0));
        // Subscribe before returning so no frame after start() is missed.
        let rx = self.shared.bus.subscribe();
        active.insert(
            id,
            Entry {
                config: cfg.clone(),
                a_to_b: a_to_b.clone(),
                b_to_a: b_to_a.clone(),
                stop: stop_tx,
            },
        );
        drop(active);

        let task = Task {
            id,
            cfg,
            shared: self.shared.clone(),
            sessions: self.sessions.clone(),
            a_to_b,
            b_to_a,
        };
        runtime.spawn(task.run(rx, stop_rx));
        Ok(id)
    }

    pub fn stop(&self, id: JobId) -> Result<()> {
        if !self.shared.active.lock().contains_key(&id) {
            return Err(Error::not_found(format!("bridge {id} not found")));
        }
        self.shared.finish(id, "stopped".into());
        Ok(())
    }

    pub fn list(&self) -> Vec<BridgeInfo> {
        let mut v: Vec<BridgeInfo> = self
            .shared
            .active
            .lock()
            .iter()
            .map(|(id, e)| BridgeInfo {
                id: *id,
                config: e.config.clone(),
                bytes_a_to_b: e.a_to_b.load(Ordering::Relaxed),
                bytes_b_to_a: e.b_to_a.load(Ordering::Relaxed),
            })
            .collect();
        v.sort_by_key(|b| b.id);
        v
    }
}

struct Task {
    id: JobId,
    cfg: BridgeConfig,
    shared: Arc<Shared>,
    sessions: Arc<SessionManager>,
    a_to_b: Arc<AtomicU64>,
    b_to_a: Arc<AtomicU64>,
}

impl Task {
    async fn run(
        self,
        mut rx: tokio::sync::broadcast::Receiver<Event>,
        mut stop: watch::Receiver<bool>,
    ) {
        // Report a send failure once until a send succeeds again.
        let mut failing = false;
        let reason = loop {
            let ev = tokio::select! {
                _ = stop.changed() => return,
                ev = rx.recv() => ev,
            };
            match ev {
                Ok(Event::Frame(f)) if f.dir == Direction::Rx => {
                    let (dest, counter) = if f.session == self.cfg.a {
                        (self.cfg.b, &self.a_to_b)
                    } else if f.session == self.cfg.b && self.cfg.bidirectional {
                        (self.cfg.a, &self.b_to_a)
                    } else {
                        continue;
                    };
                    if *stop.borrow() {
                        return;
                    }
                    match self.sessions.send_bytes(dest, f.data, Target::All).await {
                        Ok(n) => {
                            counter.fetch_add(n as u64, Ordering::Relaxed);
                            failing = false;
                        }
                        Err(e) if e.code == ErrorCode::NotFound => {
                            break format!("session {dest} closed");
                        }
                        Err(e) => {
                            if !failing {
                                failing = true;
                                self.shared.bus.emit(Event::Error {
                                    session: Some(dest),
                                    code: e.code,
                                    message: format!("bridge {}: {}", self.id, e.message),
                                });
                            }
                        }
                    }
                }
                Ok(Event::State {
                    session,
                    state,
                    message,
                }) if self.involves(session) => match state {
                    SessionState::Closed => break format!("session {session} closed"),
                    SessionState::Error => {
                        break match message {
                            Some(m) => format!("session {session} failed: {m}"),
                            None => format!("session {session} failed"),
                        }
                    }
                    _ => {}
                },
                Ok(_) => {}
                Err(RecvError::Lagged(n)) => {
                    tracing::warn!("bridge {} lagged, {n} events skipped", self.id);
                    self.shared.bus.emit(Event::Error {
                        session: Some(self.cfg.a),
                        code: ErrorCode::Other,
                        message: format!(
                            "bridge {}: {n} events dropped (too much traffic)",
                            self.id
                        ),
                    });
                }
                Err(RecvError::Closed) => break "shutting down".into(),
            }
        };
        self.shared.finish(self.id, reason);
    }

    fn involves(&self, s: SessionId) -> bool {
        s == self.cfg.a || s == self.cfg.b
    }
}
