use crate::bus::Bus;
use crate::error::{Error, Result};
use crate::pipeline::{encode_payload, Matcher};
use crate::session::SessionManager;
use crate::types::{AutoResponseRule, Direction, ErrorCode, Event, Frame, Payload, Target};
use parking_lot::{Mutex, RwLock};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tokio::sync::broadcast::error::RecvError;

/// Max responses per rule per second; frames beyond that are skipped (storm guard,
/// e.g. two devices auto-answering each other).
pub const MAX_RESPONSES_PER_SEC: u32 = 100;

/// Watches RX frames on the bus; when an enabled rule matches, waits `delay_ms`
/// then sends the response via `SessionManager::send_bytes` and emits `RuleFired`.
/// Must not react to its own TX frames (TX frames are never matched).
pub struct AutoResponder {
    rules: RwLock<Arc<Vec<Arc<Compiled>>>>,
}

struct Compiled {
    rule: AutoResponseRule,
    matcher: Matcher,
    /// Pre-encoded response when it does not depend on the matched frame.
    fixed: Option<Vec<u8>>,
    limiter: Mutex<Limiter>,
}

struct Limiter {
    window: Instant,
    count: u32,
    warned: bool,
}

impl Limiter {
    /// Returns (allowed, first_rejection_in_window).
    fn hit(&mut self, now: Instant) -> (bool, bool) {
        if now.duration_since(self.window) >= Duration::from_secs(1) {
            self.window = now;
            self.count = 0;
            self.warned = false;
        }
        if self.count < MAX_RESPONSES_PER_SEC {
            self.count += 1;
            (true, false)
        } else {
            let first = !self.warned;
            self.warned = true;
            (false, first)
        }
    }
}

fn compile(rule: AutoResponseRule) -> Result<Compiled> {
    let label = if rule.name.is_empty() {
        rule.id.clone()
    } else {
        rule.name.clone()
    };
    if rule.pattern.is_empty() {
        return Err(Error::invalid_input(format!(
            "auto-response '{label}': pattern is empty"
        )));
    }
    let matcher = Matcher::new(&rule.pattern, rule.kind, true)
        .map_err(|e| Error::new(e.code, format!("auto-response '{label}': {}", e.message)))?;
    // Regex: $0, $1, ${name}; text/hex matchers: $0 only (see Matcher::expand).
    let fixed =
        if rule.use_captures {
            None
        } else {
            Some(encode_payload(&rule.response).map_err(|e| {
                Error::new(e.code, format!("auto-response '{label}': {}", e.message))
            })?)
        };
    Ok(Compiled {
        rule,
        matcher,
        fixed,
        limiter: Mutex::new(Limiter {
            window: Instant::now(),
            count: 0,
            warned: false,
        }),
    })
}

impl AutoResponder {
    /// Spawns the listener task (requires a tokio runtime).
    pub fn spawn(bus: Bus, sessions: Arc<SessionManager>) -> Arc<Self> {
        let this = Arc::new(Self {
            rules: RwLock::new(Arc::new(Vec::new())),
        });
        let rx = bus.subscribe();
        let weak = Arc::downgrade(&this);
        tokio::spawn(listen(weak, rx, bus, sessions));
        this
    }

    /// Replace all rules. Invalid patterns → Err and the previous rules stay.
    pub fn set_rules(&self, rules: Vec<AutoResponseRule>) -> Result<()> {
        let mut compiled = Vec::with_capacity(rules.len());
        for r in rules {
            compiled.push(Arc::new(compile(r)?));
        }
        *self.rules.write() = Arc::new(compiled);
        Ok(())
    }

    pub fn rules(&self) -> Vec<AutoResponseRule> {
        self.rules.read().iter().map(|c| c.rule.clone()).collect()
    }
}

async fn listen(
    weak: Weak<AutoResponder>,
    mut rx: tokio::sync::broadcast::Receiver<Event>,
    bus: Bus,
    sessions: Arc<SessionManager>,
) {
    loop {
        let frame = match rx.recv().await {
            Ok(Event::Frame(f)) if f.dir == Direction::Rx => f,
            Ok(_) => continue,
            Err(RecvError::Lagged(n)) => {
                tracing::warn!("auto-responder lagged, {n} events skipped");
                continue;
            }
            Err(RecvError::Closed) => break,
        };
        let Some(this) = weak.upgrade() else { break };
        let rules = this.rules.read().clone();
        drop(this);
        for c in rules.iter() {
            if !c.rule.enabled || c.rule.session.is_some_and(|s| s != frame.session) {
                continue;
            }
            if !c.matcher.is_match(&frame.data) {
                continue;
            }
            respond(c.clone(), &frame, &bus, &sessions).await;
        }
    }
}

async fn respond(c: Arc<Compiled>, frame: &Frame, bus: &Bus, sessions: &Arc<SessionManager>) {
    let (allowed, first_reject) = c.limiter.lock().hit(Instant::now());
    if !allowed {
        if first_reject {
            let msg = format!(
                "auto-response '{}' fired more than {MAX_RESPONSES_PER_SEC} times in 1 s; skipping until the rate drops",
                c.rule.name
            );
            tracing::warn!("{msg}");
            bus.emit(Event::Error {
                session: Some(frame.session),
                code: ErrorCode::Other,
                message: msg,
            });
        }
        return;
    }

    let bytes = match &c.fixed {
        Some(b) => b.clone(),
        None => {
            let data = c
                .matcher
                .expand(&frame.data, &c.rule.response.data)
                .unwrap_or_else(|| c.rule.response.data.clone());
            let payload = Payload {
                data,
                ..c.rule.response.clone()
            };
            match encode_payload(&payload) {
                Ok(b) => b,
                Err(e) => {
                    bus.emit(Event::Error {
                        session: Some(frame.session),
                        code: e.code,
                        message: format!("auto-response '{}': {}", c.rule.name, e.message),
                    });
                    return;
                }
            }
        }
    };
    // Answer the peer that sent the frame (TCP server / UDP); otherwise the device.
    let target = match &frame.peer {
        Some(addr) => Target::Peer { addr: addr.clone() },
        None => Target::All,
    };
    let session = frame.session;
    let delay = c.rule.delay_ms;
    let bus = bus.clone();
    let sessions = sessions.clone();
    let send = async move {
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        match sessions.send_bytes(session, bytes, target).await {
            Ok(_) => bus.emit(Event::RuleFired {
                rule_id: c.rule.id.clone(),
                session,
            }),
            Err(e) => {
                tracing::debug!("auto-response '{}' send failed: {}", c.rule.name, e);
                bus.emit(Event::Error {
                    session: Some(session),
                    code: e.code,
                    message: format!("auto-response '{}': {}", c.rule.name, e.message),
                });
            }
        }
    };
    if delay > 0 {
        // Don't hold up matching of later frames while waiting.
        tokio::spawn(send);
    } else {
        // Keeps responses in frame order.
        send.await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_caps_per_second() {
        let start = Instant::now();
        let mut l = Limiter {
            window: start,
            count: 0,
            warned: false,
        };
        for _ in 0..MAX_RESPONSES_PER_SEC {
            assert_eq!(l.hit(start), (true, false));
        }
        assert_eq!(l.hit(start), (false, true));
        assert_eq!(l.hit(start), (false, false));
        assert_eq!(l.hit(start + Duration::from_millis(1001)), (true, false));
    }
}
