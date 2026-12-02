use crate::bus::Bus;
use crate::error::{Error, Result};
use crate::pipeline::{encode_payload, Matcher};
use crate::session::SessionManager;
use crate::types::{
    Checksum, DataFormat, Direction, ErrorCode, Event, Frame, LineEnding, LogLevel, MatchKind,
    Payload, RunId, ScriptRequest, ScriptResult, SessionId, SessionState, Target,
};
use parking_lot::Mutex;
use rquickjs::{CatchResultExt, CaughtError, Context, Ctx, Exception, Function, Object, Runtime};
use serde::Deserialize;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::{self, error::TryRecvError};

/// Default hard limit for one run.
pub const DEFAULT_TIMEOUT_MS: u64 = 10 * 60 * 1000;
/// QuickJS heap limit per run.
pub const MEMORY_LIMIT: usize = 64 * 1024 * 1024;
/// Scripts allowed to run at the same time.
pub const MAX_CONCURRENT: usize = 16;
/// Largest accepted script source.
pub const MAX_CODE_LEN: usize = 1024 * 1024;
/// Default timeout of waitFor()/read().
pub const DEFAULT_WAIT_MS: u64 = 5000;
/// Log lines per second before output is throttled.
const MAX_LOGS_PER_SEC: u32 = 1000;
/// Longest single log message (bytes).
const MAX_LOG_LEN: usize = 16 * 1024;
/// RX frames buffered for waitFor()/read() (oldest dropped first).
const MAX_QUEUED_FRAMES: usize = 10_000;
/// How often blocking calls re-check stop/timeout.
const POLL: Duration = Duration::from_millis(25);
const THREAD_STACK: usize = 8 * 1024 * 1024;
const JS_STACK: usize = 2 * 1024 * 1024;

/// Runs JavaScript test scripts (QuickJS via rquickjs) on a dedicated thread,
/// sandboxed: no file/network access, memory limit 64 MB, interrupt on stop/timeout.
///
/// Script API (document in docs/scripting.md):
///   send(data, opts?)            opts: { format, checksum, lineEnding, session, peer } → bytes written
///   sendHex(hex, opts?)
///   waitFor(pattern, opts?)      opts: { timeout=5000, kind="text"|"regex"|"hex", session }
///                                → matched frame text; throws on timeout
///   read(opts?)                  next RX frame text within timeout, or null
///   expect(cond, message)        counts pass/fail, logs result, does not throw
///   sleep(ms)
///   log(...args) / warn(...) / error(...)
///   sessions()                   → [{ id, name, state }]
///   hex(str) / ascii(bytesArray) helpers
/// Emits ScriptLog for output and ScriptDone at the end.
///
/// Additions (backwards compatible): `send()` also accepts a byte array; `waitFor`
/// and `read` accept a number as `{ timeout }` and the options `caseSensitive`
/// (default true) and `bytes: true` (return a byte array instead of text);
/// `console.log/info/warn/error/debug` alias the log functions.
///
/// Every run has its own OS thread, QuickJS runtime and context; blocking calls
/// use the tokio handle captured at [`ScriptRunner::spawn`]. RX frames are buffered
/// from the moment the run starts, so a reply that arrives between `send()` and
/// `waitFor()` is never missed.
pub struct ScriptRunner {
    bus: Bus,
    sessions: Arc<SessionManager>,
    runtime: Option<tokio::runtime::Handle>,
    next_id: AtomicU32,
    running: Arc<Mutex<HashMap<RunId, Arc<Control>>>>,
}

/// Shared between the runner (stop()) and the script thread.
struct Control {
    stop: AtomicBool,
    reason: Mutex<Option<String>>,
    deadline: Instant,
    timeout_ms: u64,
}

impl Control {
    fn request_stop(&self, reason: &str) {
        let mut r = self.reason.lock();
        if r.is_none() {
            *r = Some(reason.to_string());
        }
        self.stop.store(true, Ordering::SeqCst);
    }

    /// Err(reason) once the run was stopped or timed out.
    fn check(&self) -> std::result::Result<(), String> {
        if !self.stop.load(Ordering::SeqCst) && Instant::now() >= self.deadline {
            self.request_stop(&format!("timeout after {} ms", self.timeout_ms));
        }
        if self.stop.load(Ordering::SeqCst) {
            return Err(self
                .reason
                .lock()
                .clone()
                .unwrap_or_else(|| "stopped".into()));
        }
        Ok(())
    }

    fn reason(&self) -> Option<String> {
        if self.stop.load(Ordering::SeqCst) {
            self.reason.lock().clone()
        } else {
            None
        }
    }
}

impl ScriptRunner {
    pub fn spawn(bus: Bus, sessions: Arc<SessionManager>) -> Arc<Self> {
        Arc::new(Self {
            bus,
            sessions,
            runtime: tokio::runtime::Handle::try_current().ok(),
            next_id: AtomicU32::new(1),
            running: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// Returns immediately; result arrives as `Event::ScriptDone`.
    pub fn run(&self, req: ScriptRequest) -> Result<RunId> {
        if req.code.len() > MAX_CODE_LEN {
            return Err(Error::invalid_input(format!(
                "script is too large (max {} KiB)",
                MAX_CODE_LEN / 1024
            )));
        }
        let handle = self
            .runtime
            .clone()
            .or_else(|| tokio::runtime::Handle::try_current().ok())
            .ok_or_else(|| Error::other("scripts need a tokio runtime"))?;
        let timeout_ms = match req.timeout_ms {
            Some(t) if t > 0 => t,
            _ => DEFAULT_TIMEOUT_MS,
        };
        let now = Instant::now();
        let deadline = now
            .checked_add(Duration::from_millis(timeout_ms))
            .unwrap_or_else(|| now + Duration::from_secs(100 * 365 * 24 * 3600));
        let control = Arc::new(Control {
            stop: AtomicBool::new(false),
            reason: Mutex::new(None),
            deadline,
            timeout_ms,
        });

        let id = {
            let mut running = self.running.lock();
            if running.len() >= MAX_CONCURRENT {
                return Err(Error::new(
                    ErrorCode::Script,
                    format!("too many scripts running (max {MAX_CONCURRENT})"),
                ));
            }
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            running.insert(id, control.clone());
            id
        };

        // Subscribe now so frames arriving while the thread starts are kept.
        let rx = self.bus.subscribe();
        let job = Job {
            id,
            req,
            bus: self.bus.clone(),
            sessions: self.sessions.clone(),
            handle,
            control,
            rx,
        };
        let running = self.running.clone();
        let bus = self.bus.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("portlab-script-{id}"))
            .stack_size(THREAD_STACK)
            .spawn(move || {
                let started = Instant::now();
                let outcome =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| execute(job)))
                        .unwrap_or_else(|_| Outcome {
                            passed: 0,
                            failed: 0,
                            error: Some("internal error in script engine".into()),
                        });
                running.lock().remove(&id);
                if let Some(e) = &outcome.error {
                    bus.emit(Event::ScriptLog {
                        run_id: id,
                        level: LogLevel::Error,
                        message: e.clone(),
                    });
                }
                bus.emit(Event::ScriptDone {
                    result: ScriptResult {
                        run_id: id,
                        ok: outcome.error.is_none() && outcome.failed == 0,
                        passed: outcome.passed,
                        failed: outcome.failed,
                        duration_ms: started.elapsed().as_millis() as u64,
                        error: outcome.error,
                    },
                });
            });
        if let Err(e) = spawned {
            self.running.lock().remove(&id);
            return Err(Error::new(
                ErrorCode::Script,
                format!("cannot start script thread: {e}"),
            ));
        }
        Ok(id)
    }

    pub fn stop(&self, run: RunId) -> Result<()> {
        match self.running.lock().get(&run) {
            Some(c) => {
                c.request_stop("stopped");
                Ok(())
            }
            None => Err(Error::not_found(format!("script run {run} is not running"))),
        }
    }

    pub fn running(&self) -> Vec<RunId> {
        let mut v: Vec<RunId> = self.running.lock().keys().copied().collect();
        v.sort_unstable();
        v
    }
}

impl Drop for ScriptRunner {
    fn drop(&mut self) {
        for c in self.running.lock().values() {
            c.request_stop("stopped (shutting down)");
        }
    }
}

struct Job {
    id: RunId,
    req: ScriptRequest,
    bus: Bus,
    sessions: Arc<SessionManager>,
    handle: tokio::runtime::Handle,
    control: Arc<Control>,
    rx: broadcast::Receiver<Event>,
}

struct Outcome {
    passed: u32,
    failed: u32,
    error: Option<String>,
}

// ───────────────────────────── host side of the JS API ─────────────────────────────

/// State of one run, owned by the script thread.
struct Host {
    run_id: RunId,
    bus: Bus,
    sessions: Arc<SessionManager>,
    handle: tokio::runtime::Handle,
    control: Arc<Control>,
    default_session: Option<SessionId>,
    rx: RefCell<broadcast::Receiver<Event>>,
    queue: RefCell<VecDeque<Frame>>,
    passed: Cell<u32>,
    failed: Cell<u32>,
    log_window: Cell<Instant>,
    log_count: Cell<u32>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SendOpts {
    #[serde(default)]
    format: Option<DataFormat>,
    #[serde(default)]
    checksum: Option<Checksum>,
    #[serde(default)]
    line_ending: Option<LineEnding>,
    #[serde(default)]
    session: Option<SessionId>,
    #[serde(default)]
    peer: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WaitOpts {
    #[serde(default)]
    timeout: Option<f64>,
    #[serde(default)]
    kind: Option<MatchKind>,
    #[serde(default)]
    session: Option<SessionId>,
    #[serde(default)]
    case_sensitive: Option<bool>,
    #[serde(default)]
    bytes: Option<bool>,
}

type HostResult<T> = std::result::Result<T, String>;

fn parse_opts<T: for<'de> Deserialize<'de> + Default>(json: &str, what: &str) -> HostResult<T> {
    if json.is_empty() || json == "null" || json == "undefined" {
        return Ok(T::default());
    }
    serde_json::from_str(json).map_err(|e| format!("{what}: invalid options: {e}"))
}

/// JSON string / byte array → bytes. `text` = treat strings as UTF-8 text.
fn json_to_bytes(v: &serde_json::Value) -> HostResult<Vec<u8>> {
    match v {
        serde_json::Value::String(s) => Ok(s.as_bytes().to_vec()),
        serde_json::Value::Array(a) => a
            .iter()
            .map(|x| {
                x.as_u64()
                    .filter(|n| *n <= 255)
                    .map(|n| n as u8)
                    .ok_or_else(|| "byte arrays may only contain integers 0-255".to_string())
            })
            .collect(),
        _ => Err("expected a string or an array of bytes".into()),
    }
}

fn bytes_to_hex(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{x:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn state_name(s: SessionState) -> &'static str {
    match s {
        SessionState::Connecting => "connecting",
        SessionState::Connected => "connected",
        SessionState::Reconnecting => "reconnecting",
        SessionState::Closed => "closed",
        SessionState::Error => "error",
    }
}

impl Host {
    /// Run a future on the tokio runtime, giving up when the script is stopped.
    fn block<F: Future>(&self, fut: F) -> HostResult<F::Output> {
        self.control.check()?;
        let control = self.control.clone();
        self.handle.block_on(async move {
            tokio::pin!(fut);
            loop {
                tokio::select! {
                    out = &mut fut => return Ok(out),
                    _ = tokio::time::sleep(POLL) => control.check()?,
                }
            }
        })
    }

    fn session_for(&self, explicit: Option<SessionId>) -> HostResult<SessionId> {
        explicit.or(self.default_session).ok_or_else(|| {
            "no session: pass { session: id } or run the script from a session".to_string()
        })
    }

    fn send(&self, data_json: &str, opts_json: &str, force_hex: bool) -> HostResult<f64> {
        let o: SendOpts = parse_opts(opts_json, "send")?;
        let data: serde_json::Value =
            serde_json::from_str(data_json).map_err(|e| format!("send: {e}"))?;
        let (text, format) = match &data {
            serde_json::Value::String(s) => (
                s.clone(),
                if force_hex {
                    DataFormat::Hex
                } else {
                    o.format.unwrap_or_default()
                },
            ),
            // Raw bytes: go through the hex encoder so checksum/line ending still apply.
            serde_json::Value::Array(_) => (bytes_to_hex(&json_to_bytes(&data)?), DataFormat::Hex),
            _ => return Err("send: data must be a string or an array of bytes".into()),
        };
        let payload = Payload {
            data: text,
            format,
            checksum: o.checksum.unwrap_or_default(),
            line_ending: o.line_ending.unwrap_or_default(),
        };
        let bytes = encode_payload(&payload).map_err(|e| format!("send: {}", e.message))?;
        let session = self.session_for(o.session)?;
        let target = match o.peer {
            Some(addr) => Target::Peer { addr },
            None => Target::All,
        };
        let sessions = self.sessions.clone();
        let n = self
            .block(async move { sessions.send_bytes(session, bytes, target).await })?
            .map_err(|e| format!("send: {}", e.message))?;
        Ok(n as f64)
    }

    /// Move newly published RX frames into the queue.
    fn pump(&self) {
        let mut rx = self.rx.borrow_mut();
        let mut q = self.queue.borrow_mut();
        loop {
            match rx.try_recv() {
                Ok(Event::Frame(f)) if f.dir == Direction::Rx => {
                    if q.len() >= MAX_QUEUED_FRAMES {
                        q.pop_front();
                    }
                    q.push_back(f);
                }
                Ok(_) => {}
                Err(TryRecvError::Lagged(_)) => {}
                Err(TryRecvError::Empty) | Err(TryRecvError::Closed) => break,
            }
        }
    }

    /// Wait for an RX frame (of `session`, if set) satisfying `pred`. The matched
    /// frame and every earlier frame of the same session filter are consumed.
    fn wait_frame(
        &self,
        session: Option<SessionId>,
        timeout: Duration,
        pred: impl Fn(&Frame) -> bool,
    ) -> HostResult<Option<Frame>> {
        let until = Instant::now() + timeout;
        loop {
            self.pump();
            {
                let mut q = self.queue.borrow_mut();
                let relevant = |f: &Frame| session.is_none_or(|s| f.session == s);
                if let Some(pos) = q.iter().position(|f| relevant(f) && pred(f)) {
                    let frame = q.remove(pos);
                    let mut i = 0;
                    q.retain(|f| {
                        let keep = i >= pos || !relevant(f);
                        i += 1;
                        keep
                    });
                    return Ok(frame);
                }
                // Nothing matched: those frames are consumed too.
                q.retain(|f| !relevant(f));
            }
            self.control.check()?;
            let now = Instant::now();
            if now >= until {
                return Ok(None);
            }
            let slice = (until - now).min(POLL * 4);
            // Block until a new event arrives (or the slice ends), then re-scan.
            let got = {
                let mut rx = self.rx.borrow_mut();
                self.handle
                    .block_on(async { tokio::time::timeout(slice, rx.recv()).await })
            };
            if let Ok(Ok(Event::Frame(f))) = got {
                if f.dir == Direction::Rx {
                    let mut q = self.queue.borrow_mut();
                    if q.len() >= MAX_QUEUED_FRAMES {
                        q.pop_front();
                    }
                    q.push_back(f);
                }
            }
        }
    }

    fn frame_result(f: &Frame, bytes: bool) -> String {
        if bytes {
            serde_json::to_string(&f.data).unwrap_or_else(|_| "[]".into())
        } else {
            serde_json::to_string(&String::from_utf8_lossy(&f.data))
                .unwrap_or_else(|_| "\"\"".into())
        }
    }

    fn wait_for(&self, pattern: &str, opts_json: &str) -> HostResult<String> {
        let o: WaitOpts = parse_opts(opts_json, "waitFor")?;
        let kind = o.kind.unwrap_or_default();
        let matcher = Matcher::new(pattern, kind, o.case_sensitive.unwrap_or(true))
            .map_err(|e| format!("waitFor: {}", e.message))?;
        let timeout = wait_timeout(o.timeout);
        let session = o.session.or(self.default_session);
        match self.wait_frame(session, timeout, |f| matcher.is_match(&f.data))? {
            Some(f) => Ok(Self::frame_result(&f, o.bytes.unwrap_or(false))),
            None => Err(format!(
                "waitFor timeout after {} ms: '{pattern}'",
                timeout.as_millis()
            )),
        }
    }

    fn read(&self, opts_json: &str) -> HostResult<String> {
        let o: WaitOpts = parse_opts(opts_json, "read")?;
        if o.kind.is_some() || o.case_sensitive.is_some() {
            return Err("read: options 'kind'/'caseSensitive' belong to waitFor()".into());
        }
        let session = o.session.or(self.default_session);
        match self.wait_frame(session, wait_timeout(o.timeout), |_| true)? {
            Some(f) => Ok(Self::frame_result(&f, o.bytes.unwrap_or(false))),
            None => Ok("null".into()),
        }
    }

    fn sleep(&self, ms: f64) -> HostResult<()> {
        let ms = if ms.is_finite() && ms > 0.0 { ms } else { 0.0 };
        let until = Instant::now() + Duration::from_micros((ms.min(1e12) * 1000.0) as u64);
        loop {
            self.control.check()?;
            let now = Instant::now();
            if now >= until {
                return Ok(());
            }
            std::thread::sleep((until - now).min(POLL));
        }
    }

    fn log(&self, level: LogLevel, msg: String) {
        let now = Instant::now();
        if now.duration_since(self.log_window.get()) >= Duration::from_secs(1) {
            self.log_window.set(now);
            self.log_count.set(0);
        }
        let n = self.log_count.get() + 1;
        self.log_count.set(n);
        if n > MAX_LOGS_PER_SEC + 1 {
            return;
        }
        let (level, mut message) = if n == MAX_LOGS_PER_SEC + 1 {
            (
                LogLevel::Warn,
                format!("log output throttled (more than {MAX_LOGS_PER_SEC} lines/s)"),
            )
        } else {
            (level, msg)
        };
        if message.len() > MAX_LOG_LEN {
            let mut cut = MAX_LOG_LEN;
            while !message.is_char_boundary(cut) {
                cut -= 1;
            }
            message.truncate(cut);
            message.push('…');
        }
        self.bus.emit(Event::ScriptLog {
            run_id: self.run_id,
            level,
            message,
        });
    }

    fn expect(&self, ok: bool, message: String) -> bool {
        let label = if message.is_empty() {
            "expectation".to_string()
        } else {
            message
        };
        if ok {
            self.passed.set(self.passed.get() + 1);
            self.log(LogLevel::Info, format!("✔ {label}"));
        } else {
            self.failed.set(self.failed.get() + 1);
            self.log(LogLevel::Error, format!("✘ {label}"));
        }
        ok
    }

    fn sessions_json(&self) -> String {
        let list: Vec<serde_json::Value> = self
            .sessions
            .list()
            .into_iter()
            .map(
                |s| serde_json::json!({ "id": s.id, "name": s.name, "state": state_name(s.state) }),
            )
            .collect();
        serde_json::Value::Array(list).to_string()
    }
}

fn wait_timeout(t: Option<f64>) -> Duration {
    match t {
        Some(ms) if ms.is_finite() && ms >= 0.0 => {
            Duration::from_micros((ms.min(1e12) * 1000.0) as u64)
        }
        _ => Duration::from_millis(DEFAULT_WAIT_MS),
    }
}

/// Defines the public API on top of the native `__portlab` object.
const PRELUDE: &str = r#"
(function (n) {
  "use strict";
  const g = globalThis;
  const str = (v) => {
    if (typeof v === "string") return v;
    if (v instanceof Error) return String(v);
    if (typeof v === "function") return "[function " + (v.name || "anonymous") + "]";
    if (typeof v === "bigint") return v.toString() + "n";
    try { const s = JSON.stringify(v); return s === undefined ? String(v) : s; }
    catch (e) { return String(v); }
  };
  const fmt = (args) => Array.prototype.map.call(args, str).join(" ");
  const opts = (o, numberKey) => {
    if (o === undefined || o === null) return "";
    if (typeof o === "number" && numberKey) return JSON.stringify({ [numberKey]: o });
    if (typeof o !== "object") throw new TypeError("options must be an object");
    return JSON.stringify(o);
  };
  const data = (d) => {
    if (typeof d === "string") return JSON.stringify(d);
    if (d !== null && typeof d === "object" && typeof d.length === "number") return JSON.stringify(Array.from(d));
    if (typeof d === "number" || typeof d === "boolean") return JSON.stringify(String(d));
    throw new TypeError("data must be a string or an array of bytes");
  };
  const log = function () { n.log("info", fmt(arguments)); };
  const warn = function () { n.log("warn", fmt(arguments)); };
  const error = function () { n.log("error", fmt(arguments)); };
  const debug = function () { n.log("debug", fmt(arguments)); };
  g.log = log;
  g.warn = warn;
  g.error = error;
  g.console = { log: log, info: log, warn: warn, error: error, debug: debug };
  g.send = (d, o) => n.send(data(d), opts(o), false);
  g.sendHex = (h, o) => {
    if (typeof h !== "string") throw new TypeError("sendHex(hex): hex must be a string like \"01 03 00 00\"");
    return n.send(JSON.stringify(h), opts(o), true);
  };
  g.waitFor = (p, o) => {
    if (typeof p !== "string") throw new TypeError("waitFor(pattern): pattern must be a string");
    return JSON.parse(n.waitFor(p, opts(o, "timeout")));
  };
  g.read = (o) => JSON.parse(n.read(opts(o, "timeout")));
  g.expect = (c, m) => n.expect(!!c, m === undefined ? "" : str(m));
  g.sleep = (ms) => n.sleep(Number(ms) || 0);
  g.sessions = () => JSON.parse(n.sessions());
  g.hex = (x) => n.hex(data(x));
  g.ascii = (b) => n.ascii(data(b));
})(globalThis.__portlab);
delete globalThis.__portlab;
"#;

fn throw(ctx: &Ctx<'_>, msg: &str) -> rquickjs::Error {
    Exception::throw_message(ctx, msg)
}

fn install<'js>(ctx: &Ctx<'js>, host: &Rc<Host>) -> rquickjs::Result<()> {
    let n = Object::new(ctx.clone())?;

    let h = host.clone();
    n.set(
        "log",
        Function::new(ctx.clone(), move |level: String, msg: String| {
            let level = match level.as_str() {
                "warn" => LogLevel::Warn,
                "error" => LogLevel::Error,
                "debug" => LogLevel::Debug,
                _ => LogLevel::Info,
            };
            h.log(level, msg);
        })?,
    )?;

    let h = host.clone();
    n.set(
        "send",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, data: String, opts: String, hex: bool| -> rquickjs::Result<f64> {
                h.send(&data, &opts, hex).map_err(|m| throw(&ctx, &m))
            },
        )?,
    )?;

    let h = host.clone();
    n.set(
        "waitFor",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, pattern: String, opts: String| -> rquickjs::Result<String> {
                h.wait_for(&pattern, &opts).map_err(|m| throw(&ctx, &m))
            },
        )?,
    )?;

    let h = host.clone();
    n.set(
        "read",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, opts: String| -> rquickjs::Result<String> {
                h.read(&opts).map_err(|m| throw(&ctx, &m))
            },
        )?,
    )?;

    let h = host.clone();
    n.set(
        "sleep",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, ms: f64| -> rquickjs::Result<()> {
                h.sleep(ms).map_err(|m| throw(&ctx, &m))
            },
        )?,
    )?;

    let h = host.clone();
    n.set(
        "expect",
        Function::new(ctx.clone(), move |ok: bool, msg: String| h.expect(ok, msg))?,
    )?;

    let h = host.clone();
    n.set(
        "sessions",
        Function::new(ctx.clone(), move || h.sessions_json())?,
    )?;

    n.set(
        "hex",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, data: String| -> rquickjs::Result<String> {
                let v: serde_json::Value =
                    serde_json::from_str(&data).map_err(|e| throw(&ctx, &e.to_string()))?;
                let b = json_to_bytes(&v).map_err(|m| throw(&ctx, &format!("hex: {m}")))?;
                Ok(bytes_to_hex(&b))
            },
        )?,
    )?;

    n.set(
        "ascii",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, data: String| -> rquickjs::Result<String> {
                let v: serde_json::Value =
                    serde_json::from_str(&data).map_err(|e| throw(&ctx, &e.to_string()))?;
                let b = json_to_bytes(&v).map_err(|m| throw(&ctx, &format!("ascii: {m}")))?;
                Ok(String::from_utf8_lossy(&b).into_owned())
            },
        )?,
    )?;

    ctx.globals().set("__portlab", n)?;
    ctx.eval::<(), _>(PRELUDE)?;
    Ok(())
}

/// "Error: boom (line 3)" from a caught JS error.
fn describe(err: CaughtError<'_>, file: &str) -> String {
    match err {
        CaughtError::Exception(ex) => {
            let name: Option<String> = ex.as_object().get("name").ok();
            let msg = ex.message().unwrap_or_default();
            let mut s = match name {
                Some(n) if !n.is_empty() => format!("{n}: {msg}"),
                _ => msg,
            };
            if let Some(line) = ex.stack().as_deref().and_then(|st| line_of(st, file)) {
                s.push_str(&format!(" (line {line})"));
            }
            s
        }
        CaughtError::Value(v) => {
            let text = v
                .get::<rquickjs::convert::Coerced<String>>()
                .map(|c| c.0)
                .unwrap_or_else(|_| "unknown value".into());
            format!("Uncaught {text}")
        }
        CaughtError::Error(e) => e.to_string(),
    }
}

/// First "<file>:<line>" in a QuickJS stack trace.
fn line_of(stack: &str, file: &str) -> Option<u32> {
    let needle = format!("{file}:");
    stack.lines().find_map(|l| {
        let i = l.find(&needle)? + needle.len();
        let digits: String = l[i..].chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse().ok()
    })
}

fn file_name(name: Option<&str>) -> String {
    let base = name
        .map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n))
        .filter(|n| !n.is_empty())
        .unwrap_or("script.js");
    let clean: String = base
        .chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "script.js".into()
    } else {
        clean
    }
}

/// Runs one script to completion on the current (dedicated) thread.
fn execute(job: Job) -> Outcome {
    let Job {
        id,
        req,
        bus,
        sessions,
        handle,
        control,
        rx,
    } = job;
    let host = Rc::new(Host {
        run_id: id,
        bus,
        sessions,
        handle,
        control: control.clone(),
        default_session: req.session,
        rx: RefCell::new(rx),
        queue: RefCell::new(VecDeque::new()),
        passed: Cell::new(0),
        failed: Cell::new(0),
        log_window: Cell::new(Instant::now()),
        log_count: Cell::new(0),
    });
    let outcome = |host: &Host, error: Option<String>| Outcome {
        passed: host.passed.get(),
        failed: host.failed.get(),
        error,
    };

    let rt = match Runtime::new() {
        Ok(rt) => rt,
        Err(e) => return outcome(&host, Some(format!("cannot create JS runtime: {e}"))),
    };
    rt.set_memory_limit(MEMORY_LIMIT);
    rt.set_max_stack_size(JS_STACK);
    let ctl = control.clone();
    rt.set_interrupt_handler(Some(Box::new(move || ctl.check().is_err())));
    let ctx = match Context::full(&rt) {
        Ok(c) => c,
        Err(e) => return outcome(&host, Some(format!("cannot create JS context: {e}"))),
    };

    let file = file_name(req.name.as_deref());
    let error = ctx.with(|ctx| -> Option<String> {
        if let Err(e) = install(&ctx, &host).catch(&ctx) {
            return Some(format!("script API setup failed: {e}"));
        }
        let mut opts = rquickjs::context::EvalOptions::default();
        opts.strict = false;
        opts.promise = true; // allows top-level `await`
        opts.filename = Some(file.clone());
        let result = ctx
            .eval_with_options::<rquickjs::Promise, _>(req.code.as_bytes(), opts)
            .and_then(|p| p.finish::<rquickjs::Value>())
            .catch(&ctx);
        match result {
            Ok(_) => None,
            Err(CaughtError::Error(rquickjs::Error::WouldBlock)) => {
                Some("script is waiting on a promise that never resolves".into())
            }
            Err(e) => {
                // A stop/timeout surfaces as an "interrupted" error: report the reason instead.
                Some(control.reason().unwrap_or_else(|| describe(e, &file)))
            }
        }
    });
    let error = error.or_else(|| control.reason());
    drop(ctx);
    drop(rt);
    outcome(&host, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_parsing() {
        assert_eq!(line_of("    at <eval> (t.js:3:7)\n", "t.js"), Some(3));
        assert_eq!(line_of("    at t.js:12:1", "t.js"), Some(12));
        assert_eq!(line_of("    at x (other.js:1)", "t.js"), None);
    }

    #[test]
    fn file_names() {
        assert_eq!(file_name(None), "script.js");
        assert_eq!(file_name(Some("dir/test modem.js")), "test_modem.js");
        assert_eq!(file_name(Some("")), "script.js");
    }

    #[test]
    fn bytes_helpers() {
        assert_eq!(bytes_to_hex(&[1, 0xAB]), "01 AB");
        assert_eq!(
            json_to_bytes(&serde_json::json!([1, 2])).unwrap(),
            vec![1, 2]
        );
        assert!(json_to_bytes(&serde_json::json!([256])).is_err());
        assert_eq!(
            json_to_bytes(&serde_json::json!("AT")).unwrap(),
            b"AT".to_vec()
        );
    }
}
