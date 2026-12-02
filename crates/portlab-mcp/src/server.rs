//! [`PortLabMcp`]: the MCP tool server. Each tool maps onto [`Engine`] methods only.

use crate::params::*;
use crate::render::{
    frames_json, port_json, session_json, state_str, text_of, transport_kind, transport_target,
    MAX_OUTPUT_BYTES,
};
use crate::{ActivityFn, McpActivity, VERSION};
use base64::Engine as _;
use parking_lot::Mutex;
use portlab_core::pipeline::{parse_hex, Matcher};
use portlab_core::{
    now_us, AppSettings, AutoResponseRule, BaudDetectRequest, BridgeConfig, DataFormat, DeviceKey,
    Direction, Engine, Error, ErrorCode, Event, Frame, Framing, LogFilter, LogFormat, LogLevel,
    LogQuery, Payload, RepeatRequest, Result as CResult, ScriptRequest, SendFileRequest,
    SendRequest, SerialConfig, SerialProxyConfig, SerialShareConfig, SerialTapConfig,
    SessionConfig, SessionId, SessionInfo, SessionState, ShareNet, StartupSession, Target,
    TcpClientConfig, TcpServerConfig, TransportConfig, UdpConfig, VirtualShareConfig,
};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{tool, tool_handler, tool_router, ErrorData, RoleServer, ServerHandler};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::{self, error::RecvError};

/// Taught to the AI at initialize.
pub const INSTRUCTIONS: &str = "\
PortLab is a serial / TCP / UDP terminal. You can open connections to devices, send data and read replies.

Typical flow:
1. list_ports to find serial devices (friendlyName tells you what is plugged in, e.g. \"ESP32 (CP2102)\"). list_sessions shows connections that are already open (the user may have opened one in the app: reuse it).
2. open_serial {port, baud} (baud \"auto\" detects it; default is the device's saved profile, else 115200), or open_tcp_client / open_tcp_server / open_udp. Each returns a session id.
3. send_and_wait {session, data, line_ending:\"crlf\", expect:\"OK\"} is the best way to talk to a device: it listens before sending and returns the reply. Without expect it returns once the device goes quiet (idle_ms).
4. read {session, after_seq} pages through the log with a cursor: pass the returned next_cursor to get only newer frames. wait_for waits for a pattern.
5. close_session when done so the port is free for other programs.

Monitor (debug the protocol between a program and a device): open_serial_proxy {device_port, baud} puts PortLab in the middle — the program must then open the returned virtualPort instead of the real port; both directions are forwarded unchanged and logged as rx frames whose peer is the sender (\"App\" or \"Device\"). send / send_and_wait with peer \"Device\" or \"App\" inject bytes into one side. open_serial_tap {a_port, b_port} listens passively with two adapters (read-only).

Port sharing: share_serial_port {port, mode:\"server\", listen_port} exposes a serial device on the network (like ser2net; mode \"client\" connects out to host:remote_port instead). create_virtual_port {mode:\"client\", host, remote_port} creates a virtual serial port connected to a remote device server, so a program that only knows COM ports can use it — the result says which virtualPort the program must open. rfc2217:true lets the other side change baud/format/DTR/RTS (Telnet COM-PORT-OPTION). Frames are rx with peer = the sender (\"Device\"/\"Program\" or the network address). auto_start:true also opens it every time PortLab starts (list_startup_sessions / remove_startup_session manage those).

Data model: every session log is a list of frames {seq, dir, ts, text/hex}. dir is \"tx\" (sent by PortLab) or \"rx\" (received); peer names the remote (TCP server/UDP client address, monitor side). seq increases by 1 per frame and is shared by TX and RX, so it is a reliable cursor.
Encoding: text shows non-printable bytes escaped (\\r \\n \\xNN); ask for encoding \"hex\" or \"both\" for binary protocols. To send binary use format \"hex\" (\"01 03 00 00 00 0A\") and checksum (e.g. \"crc16_modbus\"); format \"escaped\" understands \\r \\n \\xNN.
Errors come back as tool errors with a code (portBusy = another program holds the port, notFound = no such port/session, timeout, invalidInput = bad hex/regex…).
Be careful: sends go to real hardware. Do not change settings or write files unless the user asked.";

/// Every error result a tool body produces starts with this.
const ERROR_PREFIX: &str = "Error [";

/// What a tool did, before it becomes a [`CallToolResult`].
struct Outcome {
    summary: String,
    session: Option<SessionId>,
    data: Value,
}

fn ok(summary: impl Into<String>, session: Option<SessionId>, data: Value) -> CResult<Outcome> {
    Ok(Outcome {
        summary: summary.into(),
        session,
        data,
    })
}

/// Stateless (2026-07-28+) HTTP clients have no session; remember them for a while
/// so the app can show a connected-clients count.
#[derive(Default)]
pub(crate) struct ClientTracker {
    recent: Mutex<HashMap<String, Instant>>,
}

const CLIENT_TTL: Duration = Duration::from_secs(300);

impl ClientTracker {
    fn touch(&self, key: String) {
        let mut m = self.recent.lock();
        m.retain(|_, t| t.elapsed() < CLIENT_TTL);
        m.insert(key, Instant::now());
    }
    pub(crate) fn count(&self) -> usize {
        let mut m = self.recent.lock();
        m.retain(|_, t| t.elapsed() < CLIENT_TTL);
        m.len()
    }
}

/// MCP server exposing PortLab's engine as tools.
#[derive(Clone)]
pub struct PortLabMcp {
    pub engine: Arc<Engine>,
    pub activity: Option<ActivityFn>,
    mode: &'static str,
    tracker: Option<Arc<ClientTracker>>,
    tool_router: Arc<ToolRouter<PortLabMcp>>,
}

impl PortLabMcp {
    pub fn new(engine: Arc<Engine>, activity: Option<ActivityFn>) -> Self {
        Self {
            engine,
            activity,
            mode: "app",
            tracker: None,
            tool_router: Arc::new(Self::tool_router()),
        }
    }

    /// Reported by get_status: "app" (inside the desktop app) or "headless".
    pub fn with_mode(mut self, mode: &'static str) -> Self {
        self.mode = mode;
        self
    }

    pub(crate) fn with_tracker(mut self, tracker: Arc<ClientTracker>) -> Self {
        self.tracker = Some(tracker);
        self
    }

    /// Every tool exposed by this server (name + schema).
    pub fn tools(&self) -> Vec<rmcp::model::Tool> {
        self.tool_router.list_all()
    }

    fn emit(&self, tool: &str, ok: bool, session: Option<SessionId>, summary: String) {
        tracing::debug!(tool, ok, ?session, %summary, "mcp tool call");
        if let Some(cb) = &self.activity {
            cb(McpActivity {
                ts: now_us(),
                tool: tool.to_string(),
                ok,
                session,
                summary,
            });
        }
    }

    /// Converts an outcome to the MCP result and reports activity.
    fn finish(
        &self,
        tool: &str,
        session: Option<SessionId>,
        res: CResult<Outcome>,
    ) -> CallToolResult {
        match res {
            Ok(o) => {
                let text = format!("{}\n{}", o.summary, o.data);
                self.emit(tool, true, o.session.or(session), o.summary);
                CallToolResult::success(vec![ContentBlock::text(text)])
            }
            Err(e) => {
                let code = serde_json::to_value(e.code)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_else(|| "other".into());
                let text = format!(
                    "{ERROR_PREFIX}{code}]: {}\n{}",
                    e.message,
                    json!({"error": {"code": code, "message": e.message}})
                );
                self.emit(tool, false, session, format!("{code}: {}", e.message));
                CallToolResult::error(vec![ContentBlock::text(text)])
            }
        }
    }

    /// Runs a (possibly blocking) engine call on the blocking pool.
    async fn blocking<T, F>(&self, f: F) -> CResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&Engine) -> CResult<T> + Send + 'static,
    {
        let engine = self.engine.clone();
        tokio::task::spawn_blocking(move || f(&engine))
            .await
            .map_err(|e| Error::other(format!("task failed: {e}")))?
    }

    fn session_info(&self, id: SessionId) -> CResult<SessionInfo> {
        self.engine.sessions.info(id).ok_or_else(|| {
            Error::not_found(format!("session {id} does not exist (see list_sessions)"))
        })
    }

    /// Opens a session and, if it starts in `connecting`, waits briefly for the outcome.
    async fn open(&self, cfg: SessionConfig) -> CResult<Outcome> {
        let mut rx = self.engine.subscribe();
        let id = self.engine.open_session(cfg).await?;
        let mut info = self.session_info(id)?;
        if matches!(info.state, SessionState::Connecting) {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
            loop {
                match tokio::time::timeout_at(deadline, rx.recv()).await {
                    Ok(Ok(Event::State { session, state, .. }))
                        if session == id && state != SessionState::Connecting =>
                    {
                        break
                    }
                    Ok(Err(RecvError::Closed)) | Err(_) => break,
                    _ => {}
                }
            }
            info = self.session_info(id)?;
        }
        let summary = format!(
            "opened session #{id} \"{}\" ({}) — {}",
            info.name,
            transport_target(&info.config.transport),
            state_str(info.state)
        );
        ok(summary, Some(id), session_json(&info))
    }

    /// Serial settings for a monitor port: given values, else the device's saved
    /// profile, else 115200 8N1.
    async fn monitor_serial(
        &self,
        port: &str,
        baud: Option<u32>,
        data_bits: Option<u8>,
        parity: Option<ParityArg>,
        stop_bits: Option<u8>,
        flow: Option<FlowArg>,
    ) -> CResult<SerialConfig> {
        let port = port.trim().to_string();
        if port.is_empty() {
            return Err(Error::invalid_input("port is required (see list_ports)"));
        }
        let wanted = port.clone();
        let info = self
            .blocking(|e| e.list_ports())
            .await
            .ok()
            .and_then(|ports| ports.into_iter().find(|x| ports_eq(&x.name, &wanted)));
        let key = DeviceKey {
            vid: info.as_ref().and_then(|i| i.vid),
            pid: info.as_ref().and_then(|i| i.pid),
            serial_number: info.as_ref().and_then(|i| i.serial_number.clone()),
            port: Some(port.clone()),
        };
        let base = self.engine.get_profile(&key).map(|pr| pr.serial);
        let baud = baud.or(base.as_ref().map(|b| b.baud)).unwrap_or(115200);
        if baud == 0 {
            return Err(Error::invalid_input("baud must be > 0"));
        }
        Ok(SerialConfig {
            port,
            baud,
            data_bits: data_bits
                .or(base.as_ref().map(|b| b.data_bits))
                .unwrap_or(8),
            parity: parity
                .map(Into::into)
                .or(base.as_ref().map(|b| b.parity))
                .unwrap_or_default(),
            stop_bits: stop_bits
                .or(base.as_ref().map(|b| b.stop_bits))
                .unwrap_or(1),
            flow: flow
                .map(Into::into)
                .or(base.as_ref().map(|b| b.flow))
                .unwrap_or_default(),
            dtr: None,
            rts: None,
        })
    }

    /// Saves the live session `info` as a startup session linked to it. Returns its id.
    async fn auto_start(&self, info: &SessionInfo) -> CResult<String> {
        let id = new_startup_id();
        let entry = StartupSession {
            id: id.clone(),
            config: info.config.clone(),
            enabled: true,
        };
        let session = info.id;
        self.blocking(move |e| e.save_startup_session(entry, Some(session)))
            .await
            .map_err(|mut e| {
                e.message = format!(
                    "session #{session} is open, but it could not be saved as a startup session: {}",
                    e.message
                );
                e
            })?;
        Ok(id)
    }

    fn framing_or_default(&self, f: &Option<FramingArg>) -> CResult<Framing> {
        match f {
            Some(f) => f.to_core(),
            None => Ok(self.engine.get_settings().default_framing),
        }
    }
}

/// Network side of a share from the tool arguments.
fn share_net_of(
    mode: ShareModeArg,
    listen_port: Option<u16>,
    bind: Option<String>,
    host: Option<String>,
    remote_port: Option<u16>,
) -> CResult<ShareNet> {
    match mode {
        ShareModeArg::Server => Ok(ShareNet::TcpServer {
            bind: bind
                .map(|b| b.trim().to_string())
                .filter(|b| !b.is_empty())
                .unwrap_or_else(|| "0.0.0.0".into()),
            port: listen_port.unwrap_or(0),
            max_clients: 8,
        }),
        ShareModeArg::Client => {
            let host = host
                .map(|h| h.trim().to_string())
                .filter(|h| !h.is_empty())
                .ok_or_else(|| Error::invalid_input("host is required for mode \"client\""))?;
            let port = remote_port.filter(|p| *p != 0).ok_or_else(|| {
                Error::invalid_input("remote_port is required for mode \"client\"")
            })?;
            Ok(ShareNet::TcpClient {
                host,
                port,
                reconnect_interval_ms: 2000,
            })
        }
    }
}

/// UUID-like random id for a startup entry.
fn new_startup_id() -> String {
    let mut b = [0u8; 16];
    if getrandom::fill(&mut b).is_err() {
        b[..8].copy_from_slice(&now_us().to_le_bytes());
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// The session's own spelling of `peer` (monitor side names match case-insensitively
/// when sending, but frames carry the configured name).
fn canonical_peer(info: &SessionInfo, peer: Option<String>) -> Option<String> {
    let p = peer?.trim().to_string();
    if p.is_empty() {
        return None;
    }
    Some(
        info.peers
            .iter()
            .find(|q| q.eq_ignore_ascii_case(&p))
            .cloned()
            .unwrap_or(p),
    )
}

fn target_of(peer: &Option<String>) -> Target {
    match peer.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(addr) => Target::Peer {
            addr: addr.to_string(),
        },
        None => Target::All,
    }
}

fn payload(
    data: String,
    format: Option<FormatArg>,
    checksum: Option<ChecksumArg>,
    le: Option<LineEndingArg>,
) -> Payload {
    Payload {
        data,
        format: format.unwrap_or_default().into(),
        checksum: checksum.unwrap_or_default().into(),
        line_ending: le.unwrap_or_default().into(),
    }
}

/// Absolute path, with `~/` expanded.
fn abs_path(p: &str) -> CResult<PathBuf> {
    let p = p.trim();
    let path = if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        dirs::home_dir()
            .ok_or_else(|| Error::invalid_input("cannot resolve ~ (no home directory)"))?
            .join(rest)
    } else {
        PathBuf::from(p)
    };
    if !path.is_absolute() {
        return Err(Error::invalid_input(format!(
            "path must be absolute (got \"{p}\")"
        )));
    }
    Ok(path)
}

fn format_for(path: &std::path::Path, f: Option<LogFormatArg>) -> LogFormat {
    if let Some(f) = f {
        return f.into();
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("csv") => LogFormat::Csv,
        Some("bin") | Some("raw") => LogFormat::Bin,
        _ => LogFormat::Txt,
    }
}

fn ports_eq(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Result of listening on the bus for one session.
#[derive(Default)]
struct Collected {
    frames: Vec<Frame>,
    tx: Vec<Frame>,
    matched: bool,
    timed_out: bool,
    closed: Option<String>,
    lagged: u64,
    dropped: usize,
}

struct Listen {
    session: SessionId,
    dir: Direction,
    peer: Option<String>,
    matcher: Option<Matcher>,
    timeout: Duration,
    /// Without matcher: stop after this much silence following the first frame.
    idle: Option<Duration>,
    /// Ignore frames with seq <= this (already seen in the log).
    skip_through: u64,
}

const MAX_COLLECT_FRAMES: usize = 5000;
const MATCH_WINDOW: usize = 256 * 1024;

/// Collects frames of one session from the bus until match / idle / timeout / close.
/// `buf` holds data already collected (e.g. from the log) that the pattern may span.
async fn listen(rx: &mut broadcast::Receiver<Event>, l: Listen, mut buf: Vec<u8>) -> Collected {
    let mut c = Collected::default();
    let start = tokio::time::Instant::now();
    let deadline = start + l.timeout;
    let mut last_frame: Option<tokio::time::Instant> = None;
    loop {
        let wake = match (l.matcher.is_none(), l.idle, last_frame) {
            (true, Some(idle), Some(t)) => (t + idle).min(deadline),
            _ => deadline,
        };
        let ev = match tokio::time::timeout_at(wake, rx.recv()).await {
            Err(_) => {
                if tokio::time::Instant::now() >= deadline {
                    c.timed_out = l.matcher.is_some() || c.frames.is_empty();
                }
                break;
            }
            Ok(Err(RecvError::Lagged(n))) => {
                c.lagged += n;
                continue;
            }
            Ok(Err(RecvError::Closed)) => break,
            Ok(Ok(ev)) => ev,
        };
        match ev {
            Event::Frame(f) if f.session == l.session && f.seq > l.skip_through => {
                if f.dir != l.dir {
                    if f.dir == Direction::Tx {
                        c.tx.push(f);
                    }
                    continue;
                }
                if let Some(p) = &l.peer {
                    if f.peer.as_deref() != Some(p.as_str()) {
                        continue;
                    }
                }
                last_frame = Some(tokio::time::Instant::now());
                if let Some(m) = &l.matcher {
                    buf.extend_from_slice(&f.data);
                    if buf.len() > MATCH_WINDOW {
                        let cut = buf.len() - MATCH_WINDOW / 4;
                        buf.drain(..cut);
                    }
                    if m.is_match(&buf) {
                        c.matched = true;
                    }
                }
                if c.frames.len() < MAX_COLLECT_FRAMES {
                    c.frames.push(f);
                } else {
                    c.dropped += 1;
                }
                if c.matched {
                    break;
                }
            }
            Event::State {
                session,
                state: state @ (SessionState::Closed | SessionState::Error),
                message,
            } if session == l.session => {
                c.closed = Some(match message {
                    Some(m) => format!("{}: {m}", state_str(state)),
                    None => state_str(state).to_string(),
                });
                break;
            }
            _ => {}
        }
    }
    c
}

/// Seq range of TX frames produced by our send (first `bytes` bytes of TX for the session).
fn tx_range(tx: &[Frame], bytes: usize) -> Option<(u64, u64)> {
    let mut total = 0usize;
    let mut first = None;
    let mut last = None;
    for f in tx {
        first.get_or_insert(f.seq);
        last = Some(f.seq);
        total += f.data.len();
        if total >= bytes {
            break;
        }
    }
    first.zip(last)
}

/// Drains TX frames of `session` already on the bus (send emits them before returning),
/// waiting up to 200 ms for them to show up.
async fn take_tx(
    rx: &mut broadcast::Receiver<Event>,
    session: SessionId,
    bytes: usize,
) -> Vec<Frame> {
    let mut tx = Vec::new();
    let mut got = 0usize;
    let deadline = tokio::time::Instant::now() + Duration::from_millis(200);
    while got < bytes {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Ok(Event::Frame(f))) if f.session == session && f.dir == Direction::Tx => {
                got += f.data.len();
                tx.push(f);
            }
            Ok(Ok(_)) | Ok(Err(RecvError::Lagged(_))) => {}
            _ => break,
        }
    }
    tx
}

fn seq_range_json(r: Option<(u64, u64)>) -> Value {
    match r {
        Some((a, b)) => json!({"first": a, "last": b}),
        None => Value::Null,
    }
}

fn rx_summary(frames: &[Frame]) -> (usize, String) {
    let bytes: usize = frames.iter().map(|f| f.data.len()).sum();
    let mut all = Vec::with_capacity(bytes.min(4096));
    for f in frames {
        if all.len() >= 4096 {
            break;
        }
        all.extend_from_slice(&f.data);
    }
    (bytes, text_of(&all))
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max).collect();
        t.push('…');
        t
    }
}

#[tool_router]
impl PortLabMcp {
    // ───────────── status & devices ─────────────

    #[tool(
        description = "PortLab version, mode (app/headless), open sessions and number of serial ports. Start here.",
        annotations(read_only_hint = true)
    )]
    async fn get_status(&self) -> CallToolResult {
        let res = async {
            let ports = self.blocking(|e| e.list_ports()).await;
            let sessions: Vec<Value> = self
                .engine
                .list_sessions()
                .iter()
                .map(session_json)
                .collect();
            let data = json!({
                "app": "PortLab",
                "version": VERSION,
                "mode": self.mode,
                "dataDir": self.engine.config.dir().to_string_lossy(),
                "ports": ports.as_ref().map(Vec::len).unwrap_or(0),
                "sessions": sessions,
                "bridges": self.engine.list_bridges().len(),
                "scriptsRunning": self.engine.scripts.running(),
            });
            ok(
                format!(
                    "PortLab {VERSION} ({}): {} session(s) open, {} serial port(s)",
                    self.mode,
                    sessions.len(),
                    ports.map(|p| p.len()).unwrap_or(0)
                ),
                None,
                data,
            )
        }
        .await;
        self.finish("get_status", None, res)
    }

    #[tool(
        description = "List serial ports with friendly device names (e.g. \"ESP32 (CP2102)\"), USB ids and which session has each port open.",
        annotations(read_only_hint = true)
    )]
    async fn list_ports(&self) -> CallToolResult {
        let res = async {
            let ports = self.blocking(|e| e.list_ports()).await?;
            let sessions = self.engine.list_sessions();
            let list: Vec<Value> = ports
                .iter()
                .map(|p| {
                    let used = sessions.iter().find_map(|s| {
                        portlab_core::transport::ports_used(&s.config.transport)
                            .iter()
                            .any(|u| ports_eq(u, &p.name))
                            .then_some(s.id)
                    });
                    port_json(p, used)
                })
                .collect();
            let names: Vec<String> = ports
                .iter()
                .map(|p| match &p.alias {
                    Some(a) => format!("{} \"{a}\" ({})", p.name, p.friendly_name),
                    None => format!("{} ({})", p.name, p.friendly_name),
                })
                .collect();
            ok(
                if ports.is_empty() {
                    "no serial ports found".to_string()
                } else {
                    format!("{} port(s): {}", ports.len(), short(&names.join(", "), 300))
                },
                None,
                json!({ "ports": list }),
            )
        }
        .await;
        self.finish("list_ports", None, res)
    }

    #[tool(
        description = "Give the device on a serial port a name the user will recognise next time (\"Bench PLC\", \"GPS on roof\"), with an optional note. With a USB serial number the name follows the device to any port; otherwise it is tied to the model and port. An empty name removes it. Names appear in list_ports and in the PortLab window."
    )]
    async fn set_port_alias(&self, Parameters(p): Parameters<SetPortAliasArgs>) -> CallToolResult {
        let res = async {
            let port = p.port.clone();
            let name = p.name.clone();
            let note = p.note.clone();
            let info = self
                .blocking(move |e| e.set_port_alias(&port, name.as_deref(), note.as_deref()))
                .await?;
            let summary = match &info.alias {
                Some(a) => format!("{} is now named \"{a}\"", info.name),
                None => format!("removed the name of {}", info.name),
            };
            ok(summary, None, port_json(&info, None))
        }
        .await;
        self.finish("set_port_alias", None, res)
    }

    #[tool(
        description = "Detect the baud rate of a serial device by listening at common rates (the port must not be open). Optionally send a probe like \"AT\\r\\n\" at each rate.",
        annotations(read_only_hint = true)
    )]
    async fn detect_baud(&self, Parameters(p): Parameters<DetectBaudArgs>) -> CallToolResult {
        let res = async {
            let req = BaudDetectRequest {
                port: p.port.clone(),
                candidates: p.candidates,
                probe: p.probe.map(|data| Payload {
                    data,
                    format: DataFormat::Escaped,
                    ..Default::default()
                }),
                listen_ms: p.listen_ms,
            };
            let r = self.engine.detect_baud(req).await?;
            let summary = match r.baud {
                Some(b) => format!(
                    "{}: best baud {b} (confidence {:.0}%)",
                    p.port,
                    r.confidence * 100.0
                ),
                None => format!("{}: no data received at any rate", p.port),
            };
            ok(summary, None, serde_json::to_value(&r).unwrap_or_default())
        }
        .await;
        self.finish("detect_baud", None, res)
    }

    // ───────────── sessions ─────────────

    #[tool(
        description = "Open a serial port. baud may be a number or \"auto\"; when omitted the device's saved profile is used, else 115200. Returns the session id."
    )]
    async fn open_serial(&self, Parameters(p): Parameters<OpenSerialArgs>) -> CallToolResult {
        let res = async {
            let port_name = p.port.trim().to_string();
            if port_name.is_empty() {
                return Err(Error::invalid_input("port is required (see list_ports)"));
            }
            let info = self
                .blocking(|e| e.list_ports())
                .await
                .ok()
                .and_then(|ports| ports.into_iter().find(|x| ports_eq(&x.name, &port_name)));
            let key = DeviceKey {
                vid: info.as_ref().and_then(|i| i.vid),
                pid: info.as_ref().and_then(|i| i.pid),
                serial_number: info.as_ref().and_then(|i| i.serial_number.clone()),
                port: Some(port_name.clone()),
            };
            let profile = self.engine.get_profile(&key);
            let saved_baud = profile.as_ref().map(|pr| pr.serial.baud);
            let (baud, baud_source) = match p.baud {
                Some(BaudArg::Rate(b)) => (b, "given".to_string()),
                Some(BaudArg::Auto(_)) => {
                    let r = self
                        .engine
                        .detect_baud(BaudDetectRequest {
                            port: port_name.clone(),
                            candidates: None,
                            probe: None,
                            listen_ms: None,
                        })
                        .await?;
                    match r.baud {
                        Some(b) => (
                            b,
                            format!("auto-detected, confidence {:.0}%", r.confidence * 100.0),
                        ),
                        None => match saved_baud {
                            Some(b) => (b, "no data to detect; saved profile".into()),
                            None => (115200, "no data to detect; default".into()),
                        },
                    }
                }
                None => match saved_baud {
                    Some(b) => (b, "saved profile".into()),
                    None => (115200, "default".into()),
                },
            };
            if baud == 0 {
                return Err(Error::invalid_input("baud must be > 0"));
            }
            let base = profile.as_ref().map(|pr| pr.serial.clone());
            let serial = SerialConfig {
                port: port_name.clone(),
                baud,
                data_bits: p
                    .data_bits
                    .or(base.as_ref().map(|b| b.data_bits))
                    .unwrap_or(8),
                parity: p
                    .parity
                    .map(Into::into)
                    .or(base.as_ref().map(|b| b.parity))
                    .unwrap_or_default(),
                stop_bits: p
                    .stop_bits
                    .or(base.as_ref().map(|b| b.stop_bits))
                    .unwrap_or(1),
                flow: p
                    .flow
                    .map(Into::into)
                    .or(base.as_ref().map(|b| b.flow))
                    .unwrap_or_default(),
                dtr: p.dtr.or(base.as_ref().and_then(|b| b.dtr)),
                rts: p.rts.or(base.as_ref().and_then(|b| b.rts)),
            };
            let framing = match &p.framing {
                Some(f) => f.to_core()?,
                None => match &profile {
                    Some(pr) => pr.framing.clone(),
                    None => self.engine.get_settings().default_framing,
                },
            };
            let mut out = self
                .open(SessionConfig {
                    name: p.name,
                    transport: TransportConfig::Serial(serial),
                    framing,
                })
                .await?;
            out.summary = format!("{} [baud: {baud_source}]", out.summary);
            if let Value::Object(m) = &mut out.data {
                m.insert("baudSource".into(), json!(baud_source));
            }
            Ok(out)
        }
        .await;
        self.finish("open_serial", None, res)
    }

    #[tool(description = "Connect to a TCP server (host:port). Returns the session id.")]
    async fn open_tcp_client(
        &self,
        Parameters(p): Parameters<OpenTcpClientArgs>,
    ) -> CallToolResult {
        let res = async {
            let framing = self.framing_or_default(&p.framing)?;
            self.open(SessionConfig {
                name: p.name,
                transport: TransportConfig::TcpClient(TcpClientConfig {
                    host: p.host.trim().to_string(),
                    port: p.port,
                    auto_reconnect: p.auto_reconnect.unwrap_or(true),
                    reconnect_interval_ms: 2000,
                    connect_timeout_ms: p.connect_timeout_ms.unwrap_or(5000),
                }),
                framing,
            })
            .await
        }
        .await;
        self.finish("open_tcp_client", None, res)
    }

    #[tool(
        description = "Listen for TCP clients on a port. Received frames carry the client's address in `peer`; send goes to every client unless `peer` is set."
    )]
    async fn open_tcp_server(
        &self,
        Parameters(p): Parameters<OpenTcpServerArgs>,
    ) -> CallToolResult {
        let res = async {
            let framing = self.framing_or_default(&p.framing)?;
            self.open(SessionConfig {
                name: p.name,
                transport: TransportConfig::TcpServer(TcpServerConfig {
                    bind: p.bind.unwrap_or_else(|| "0.0.0.0".into()),
                    port: p.port,
                    max_clients: p.max_clients.unwrap_or(64),
                }),
                framing,
            })
            .await
        }
        .await;
        self.finish("open_tcp_server", None, res)
    }

    #[tool(description = "Open a UDP socket, optionally with a default remote host:port for send.")]
    async fn open_udp(&self, Parameters(p): Parameters<OpenUdpArgs>) -> CallToolResult {
        let res = async {
            let framing = self.framing_or_default(&p.framing)?;
            self.open(SessionConfig {
                name: p.name,
                transport: TransportConfig::Udp(UdpConfig {
                    bind: p.bind.unwrap_or_else(|| "0.0.0.0".into()),
                    local_port: p.local_port,
                    remote_host: p.remote_host,
                    remote_port: p.remote_port,
                    broadcast: p.broadcast.unwrap_or(false),
                }),
                framing,
            })
            .await
        }
        .await;
        self.finish("open_udp", None, res)
    }

    #[tool(
        description = "Monitor: put PortLab between a program and a serial device to read their protocol. Opens device_port and creates a virtual port; the program must open the returned virtualPort instead of the real port. Traffic is forwarded unchanged both ways and logged as rx frames with peer \"App\" (sent by the program) or \"Device\". send/send_and_wait with peer \"App\" or \"Device\" inject data into one side."
    )]
    async fn open_serial_proxy(
        &self,
        Parameters(p): Parameters<OpenSerialProxyArgs>,
    ) -> CallToolResult {
        let res = async {
            let device = self
                .monitor_serial(
                    &p.device_port,
                    p.baud,
                    p.data_bits,
                    p.parity,
                    p.stop_bits,
                    p.flow,
                )
                .await?;
            let framing = self.framing_or_default(&p.framing)?;
            let mut out = self
                .open(SessionConfig {
                    name: p.name,
                    transport: TransportConfig::SerialProxy(SerialProxyConfig {
                        device,
                        virtual_port: p.virtual_port.filter(|v| !v.trim().is_empty()),
                        app_name: p.app_name.unwrap_or_else(|| "App".into()),
                        device_name: p.device_name.unwrap_or_else(|| "Device".into()),
                        mirror: p.mirror.unwrap_or(true),
                    }),
                    framing,
                })
                .await?;
            let id = out.session;
            let vp = id
                .and_then(|id| self.engine.sessions.info(id))
                .and_then(|i| match i.config.transport {
                    TransportConfig::SerialProxy(c) => c.virtual_port,
                    _ => None,
                });
            if let Some(vp) = vp {
                out.summary = format!(
                    "{} — the program must open {vp} instead of {}",
                    out.summary,
                    p.device_port.trim()
                );
                if let Value::Object(m) = &mut out.data {
                    m.insert("virtualPort".into(), json!(vp));
                }
            }
            Ok(out)
        }
        .await;
        self.finish("open_serial_proxy", None, res)
    }

    #[tool(
        description = "Monitor: passively capture both directions of a serial link with two receive-only adapters (a_port hears side A's TX line, b_port side B's). Frames are rx with peer = side name (\"A\"/\"B\" by default). Read-only: send is rejected."
    )]
    async fn open_serial_tap(
        &self,
        Parameters(p): Parameters<OpenSerialTapArgs>,
    ) -> CallToolResult {
        let res = async {
            let a = self
                .monitor_serial(&p.a_port, p.baud, p.data_bits, p.parity, p.stop_bits, None)
                .await?;
            let b = SerialConfig {
                port: p.b_port.trim().to_string(),
                ..a.clone()
            };
            if b.port.is_empty() {
                return Err(Error::invalid_input("b_port is required (see list_ports)"));
            }
            let framing = self.framing_or_default(&p.framing)?;
            self.open(SessionConfig {
                name: p.name,
                transport: TransportConfig::SerialTap(SerialTapConfig {
                    a,
                    b,
                    a_name: p.a_name.unwrap_or_else(|| "A".into()),
                    b_name: p.b_name.unwrap_or_else(|| "B".into()),
                }),
                framing,
            })
            .await
        }
        .await;
        self.finish("open_serial_tap", None, res)
    }

    #[tool(
        description = "Share a serial port on the network (like ser2net). mode \"server\": PortLab listens on listen_port and every TCP client gets the device's data; data from any client goes to the device. mode \"client\": PortLab connects to host:remote_port (e.g. a remote PortLab or server) and reconnects automatically. rfc2217:true lets clients change baud, format and DTR/RTS (RFC 2217, e.g. pyserial \"rfc2217://host:port\"). Frames are rx with peer \"Device\" or the client address. auto_start:true opens it again whenever PortLab starts."
    )]
    async fn share_serial_port(
        &self,
        Parameters(p): Parameters<ShareSerialPortArgs>,
    ) -> CallToolResult {
        let res = async {
            let device = self
                .monitor_serial(&p.port, p.baud, p.data_bits, p.parity, p.stop_bits, p.flow)
                .await?;
            let net = share_net_of(p.mode, p.listen_port, p.bind, p.host, p.remote_port)?;
            let rfc2217 = p.rfc2217.unwrap_or(false);
            let framing = self.framing_or_default(&None)?;
            let mut out = self
                .open(SessionConfig {
                    name: p.name,
                    transport: TransportConfig::SerialShare(SerialShareConfig {
                        device,
                        net,
                        rfc2217,
                        local_name: "Device".into(),
                    }),
                    framing,
                })
                .await?;
            let info = out.session.and_then(|id| self.engine.sessions.info(id));
            if let Some(info) = &info {
                let proto = if rfc2217 { "RFC 2217" } else { "raw TCP" };
                let mut extra = serde_json::Map::new();
                if let TransportConfig::SerialShare(c) = &info.config.transport {
                    match &c.net {
                        ShareNet::TcpServer { bind, port, .. } => {
                            out.summary = format!(
                                "{} — {} is shared on {bind}:{port} ({proto}); other computers connect to this computer's address, port {port}",
                                out.summary,
                                p.port.trim()
                            );
                            extra.insert("listenPort".into(), json!(port));
                        }
                        ShareNet::TcpClient { host, port, .. } => {
                            out.summary = format!(
                                "{} — {} is shared by connecting to {host}:{port} ({proto})",
                                out.summary,
                                p.port.trim()
                            );
                            extra.insert("remote".into(), json!(format!("{host}:{port}")));
                        }
                    }
                }
                if p.auto_start.unwrap_or(false) {
                    let id = self.auto_start(info).await?;
                    out.summary = format!("{}; opens automatically when PortLab starts", out.summary);
                    extra.insert("startupId".into(), json!(id));
                }
                if let Value::Object(m) = &mut out.data {
                    m.extend(extra);
                }
            }
            Ok(out)
        }
        .await;
        self.finish("share_serial_port", None, res)
    }

    #[tool(
        description = "Create a virtual serial port connected to the network, so a program that only knows COM ports can reach a remote device. mode \"client\": connect to a serial device server at host:remote_port; mode \"server\": wait for it to connect to listen_port. The result's virtualPort is the port the program must open (macOS/Linux: a /tmp path; Windows: needs a com0com pair, pass PortLab's end as virtual_port). rfc2217:true sends the baud/format the program sets to the remote serial port. Frames are rx with peer \"Program\" or the network address. auto_start:true creates it again whenever PortLab starts."
    )]
    async fn create_virtual_port(
        &self,
        Parameters(p): Parameters<CreateVirtualPortArgs>,
    ) -> CallToolResult {
        let res = async {
            let net = share_net_of(p.mode, p.listen_port, None, p.host, p.remote_port)?;
            let rfc2217 = p.rfc2217.unwrap_or(false);
            let baud = p.baud.unwrap_or(115_200);
            if baud == 0 {
                return Err(Error::invalid_input("baud must be > 0"));
            }
            let framing = self.framing_or_default(&None)?;
            let mut out = self
                .open(SessionConfig {
                    name: p.name,
                    transport: TransportConfig::VirtualShare(VirtualShareConfig {
                        virtual_port: p.virtual_port.filter(|v| !v.trim().is_empty()),
                        line: SerialConfig {
                            port: String::new(),
                            baud,
                            data_bits: 8,
                            parity: Default::default(),
                            stop_bits: 1,
                            flow: Default::default(),
                            dtr: None,
                            rts: None,
                        },
                        net,
                        rfc2217,
                        local_name: "Program".into(),
                    }),
                    framing,
                })
                .await?;
            let info = out.session.and_then(|id| self.engine.sessions.info(id));
            if let Some(info) = &info {
                let mut extra = serde_json::Map::new();
                if let TransportConfig::VirtualShare(c) = &info.config.transport {
                    let vp = c.virtual_port.clone().unwrap_or_default();
                    let net = match &c.net {
                        ShareNet::TcpServer { port, .. } => {
                            extra.insert("listenPort".into(), json!(port));
                            format!("waiting for a connection on port {port}")
                        }
                        ShareNet::TcpClient { host, port, .. } => {
                            format!("connected to {host}:{port}")
                        }
                    };
                    out.summary = format!(
                        "{} — programs must open {vp} ({net}{})",
                        out.summary,
                        if rfc2217 { ", RFC 2217" } else { "" }
                    );
                    extra.insert("virtualPort".into(), json!(vp));
                }
                if p.auto_start.unwrap_or(false) {
                    let id = self.auto_start(info).await?;
                    out.summary =
                        format!("{}; created automatically when PortLab starts", out.summary);
                    extra.insert("startupId".into(), json!(id));
                }
                if let Value::Object(m) = &mut out.data {
                    m.extend(extra);
                }
            }
            Ok(out)
        }
        .await;
        self.finish("create_virtual_port", None, res)
    }

    #[tool(
        description = "List the sessions PortLab opens automatically when it starts (shares, virtual ports, monitors…), with whether each is enabled and which open session belongs to it.",
        annotations(read_only_hint = true)
    )]
    async fn list_startup_sessions(&self) -> CallToolResult {
        let entries = self.engine.list_startup_sessions();
        let list: Vec<Value> = entries
            .iter()
            .map(|e| {
                let mut v = json!({
                    "id": e.id,
                    "name": e.config.name.clone().unwrap_or_else(|| transport_target(&e.config.transport)),
                    "enabled": e.enabled,
                    "type": transport_kind(&e.config.transport),
                    "target": transport_target(&e.config.transport),
                });
                if let (Some(s), Some(m)) = (
                    self.engine.sessions.session_with_startup_id(&e.id),
                    v.as_object_mut(),
                ) {
                    m.insert("session".into(), json!(s));
                }
                v
            })
            .collect();
        let res = ok(
            if entries.is_empty() {
                "no startup sessions".to_string()
            } else {
                format!("{} startup session(s)", entries.len())
            },
            None,
            json!({ "startupSessions": list }),
        );
        self.finish("list_startup_sessions", None, res)
    }

    #[tool(
        description = "Stop opening a session automatically when PortLab starts. The session stays open if it is open now (close it with close_session).",
        annotations(destructive_hint = true)
    )]
    async fn remove_startup_session(
        &self,
        Parameters(p): Parameters<StartupIdArg>,
    ) -> CallToolResult {
        let res = async {
            let id = p.id.trim().to_string();
            if !self
                .engine
                .list_startup_sessions()
                .iter()
                .any(|e| e.id == id)
            {
                return Err(Error::not_found(format!(
                    "no startup session with id \"{id}\" (see list_startup_sessions)"
                )));
            }
            let rid = id.clone();
            self.blocking(move |e| e.remove_startup_session(&rid))
                .await?;
            ok(
                format!("removed startup session {id}"),
                None,
                json!({"removed": id}),
            )
        }
        .await;
        self.finish("remove_startup_session", None, res)
    }

    #[tool(
        description = "List open sessions (also those the user opened in the app) with state, target, peers and byte counters.",
        annotations(read_only_hint = true)
    )]
    async fn list_sessions(&self) -> CallToolResult {
        let sessions = self.engine.list_sessions();
        let lines: Vec<String> = sessions
            .iter()
            .map(|s| {
                format!(
                    "#{} \"{}\" {} {}",
                    s.id,
                    s.name,
                    transport_target(&s.config.transport),
                    state_str(s.state)
                )
            })
            .collect();
        let res = ok(
            if sessions.is_empty() {
                "no open sessions".to_string()
            } else {
                format!(
                    "{} session(s): {}",
                    sessions.len(),
                    short(&lines.join("; "), 400)
                )
            },
            None,
            json!({ "sessions": sessions.iter().map(session_json).collect::<Vec<_>>() }),
        );
        self.finish("list_sessions", None, res)
    }

    #[tool(
        description = "Close a session and release its port/socket. Its log is discarded.",
        annotations(destructive_hint = true)
    )]
    async fn close_session(&self, Parameters(p): Parameters<SessionArg>) -> CallToolResult {
        let res = async {
            self.engine.close_session(p.session).await?;
            ok(
                format!("closed session #{}", p.session),
                Some(p.session),
                json!({"closed": p.session}),
            )
        }
        .await;
        self.finish("close_session", Some(p.session), res)
    }

    #[tool(description = "Rename a session (the tab name in PortLab).")]
    async fn rename_session(&self, Parameters(p): Parameters<RenameArgs>) -> CallToolResult {
        let res = async {
            self.engine.rename_session(p.session, p.name.clone())?;
            ok(
                format!("renamed session #{} to \"{}\"", p.session, p.name.trim()),
                Some(p.session),
                json!({"session": p.session, "name": p.name.trim()}),
            )
        }
        .await;
        self.finish("rename_session", Some(p.session), res)
    }

    #[tool(
        description = "Change how received bytes are grouped into frames: none, timeout {ms}, delimiter {delimiter:\"\\n\"} (best for line-based text) or length {len}."
    )]
    async fn set_framing(&self, Parameters(p): Parameters<SetFramingArgs>) -> CallToolResult {
        let res = async {
            let framing = p.framing.to_core()?;
            self.engine.set_framing(p.session, framing.clone()).await?;
            ok(
                format!("session #{} framing set", p.session),
                Some(p.session),
                json!({"session": p.session, "framing": framing}),
            )
        }
        .await;
        self.finish("set_framing", Some(p.session), res)
    }

    // ───────────── data ─────────────

    #[tool(
        description = "Send data to a session. Returns bytes written and the TX seq range. To get the reply as well, prefer send_and_wait."
    )]
    async fn send(&self, Parameters(p): Parameters<SendArgs>) -> CallToolResult {
        let session = p.session;
        let res = async {
            let mut rx = self.engine.subscribe();
            let bytes = self
                .engine
                .send(SendRequest {
                    session,
                    payload: payload(p.data, p.format, p.checksum, p.line_ending),
                    target: target_of(&p.peer),
                })
                .await?;
            let tx = take_tx(&mut rx, session, bytes).await;
            let range = tx_range(&tx, bytes);
            let preview = tx
                .first()
                .map(|f| short(&text_of(&f.data), 60))
                .unwrap_or_default();
            ok(
                format!("sent {bytes} B to #{session}: {preview}"),
                Some(session),
                json!({
                    "session": session,
                    "bytes": bytes,
                    "seq": seq_range_json(range),
                    "nextCursor": range.map(|r| r.1),
                }),
            )
        }
        .await;
        self.finish("send", Some(session), res)
    }

    #[tool(
        description = "Send data and return the reply: listens before sending, then returns received frames until `expect` matches, or (without expect) until idle_ms of silence after the first reply, or timeout. Best tool for command/response devices (AT commands, REPLs, Modbus)."
    )]
    async fn send_and_wait(&self, Parameters(p): Parameters<SendAndWaitArgs>) -> CallToolResult {
        let session = p.session;
        let res = async {
            let info = self.session_info(session)?;
            let listen_peer = canonical_peer(&info, p.peer.clone());
            let matcher = match p.expect.as_deref().filter(|e| !e.is_empty()) {
                Some(e) => Some(Matcher::new(e, p.kind.unwrap_or_default().into(), false)?),
                None => None,
            };
            let timeout = Duration::from_millis(p.timeout_ms.unwrap_or(2000).clamp(1, 120_000));
            let idle = Duration::from_millis(p.idle_ms.unwrap_or(150).clamp(1, 60_000));
            let mut rx = self.engine.subscribe();
            let bytes = self
                .engine
                .send(SendRequest {
                    session,
                    payload: payload(p.data, p.format, p.checksum, p.line_ending),
                    target: target_of(&p.peer),
                })
                .await?;
            let c = listen(
                &mut rx,
                Listen {
                    session,
                    dir: Direction::Rx,
                    peer: listen_peer,
                    matcher,
                    timeout,
                    idle: Some(idle),
                    skip_through: 0,
                },
                Vec::new(),
            )
            .await;
            let enc = p.encoding.unwrap_or_default();
            let tx = tx_range(&c.tx, bytes);
            let (frames, last_rendered, truncated) = frames_json(&c.frames, enc);
            let (rx_bytes, text) = rx_summary(&c.frames);
            let last_seq = c
                .frames
                .last()
                .map(|f| f.seq)
                .into_iter()
                .chain(tx.map(|r| r.1))
                .max();
            let next_cursor = if truncated { last_rendered } else { last_seq };
            let status = if c.matched {
                "matched".to_string()
            } else if let Some(why) = &c.closed {
                format!("session {why}")
            } else if c.timed_out {
                if p.expect.is_some() {
                    "timeout, pattern not seen".into()
                } else {
                    "timeout, no reply".into()
                }
            } else {
                "reply complete (idle)".into()
            };
            let summary = format!(
                "sent {bytes} B to #{session}; received {rx_bytes} B in {} frame(s); {status}{}",
                c.frames.len(),
                if rx_bytes > 0 {
                    format!(": {}", short(&text, 120))
                } else {
                    String::new()
                }
            );
            let mut data = json!({
                "session": session,
                "sentBytes": bytes,
                "txSeq": seq_range_json(tx),
                "matched": c.matched,
                "timedOut": c.timed_out,
                "rxBytes": rx_bytes,
                "text": short(&text, 4000),
                "frames": frames,
                "nextCursor": next_cursor,
                "truncated": truncated || c.dropped > 0,
            });
            if let Some(why) = c.closed {
                data["sessionEnded"] = json!(why);
            }
            if c.lagged > 0 {
                data["lagged"] = json!(c.lagged);
            }
            ok(summary, Some(session), data)
        }
        .await;
        self.finish("send_and_wait", Some(session), res)
    }

    #[tool(
        description = "Read logged frames of a session. With after_seq: frames newer than that cursor (oldest first) and next_cursor for the next call. Without: the last N frames. Optional dir/filter.",
        annotations(read_only_hint = true)
    )]
    async fn read(&self, Parameters(p): Parameters<ReadArgs>) -> CallToolResult {
        let session = p.session;
        let res = async {
            let filter = match (&p.filter, p.dir) {
                (None, None) => None,
                (pat, dir) => Some(LogFilter {
                    pattern: pat.clone().unwrap_or_default(),
                    kind: p.kind.unwrap_or_default().into(),
                    dir: dir.map(Into::into),
                    case_sensitive: false,
                }),
            };
            let forward = p.after_seq.is_some();
            let limit = if forward {
                p.max_frames.unwrap_or(200).clamp(1, 5000)
            } else {
                p.last.or(p.max_frames).unwrap_or(50).clamp(1, 5000)
            };
            let q = LogQuery {
                session,
                after_seq: p.after_seq,
                before_seq: None,
                limit,
                filter,
            };
            let frames = self.engine.log_query(q)?;
            let (rendered, last, truncated) = frames_json(&frames, p.encoding.unwrap_or_default());
            let next_cursor = last.or(p.after_seq);
            let has_more = truncated || (forward && frames.len() == limit);
            let summary = match (rendered.len(), frames.first(), last) {
                (0, _, _) => format!("#{session}: no frames"),
                (n, Some(first), Some(last)) => format!(
                    "#{session}: {n} frame(s), seq {}..{last}{}",
                    first.seq,
                    if has_more { " (more available)" } else { "" }
                ),
                (n, _, _) => format!("#{session}: {n} frame(s)"),
            };
            ok(
                summary,
                Some(session),
                json!({
                    "session": session,
                    "frames": rendered,
                    "nextCursor": next_cursor,
                    "hasMore": has_more,
                    "truncated": truncated,
                }),
            )
        }
        .await;
        self.finish("read", Some(session), res)
    }

    #[tool(
        description = "Wait until received data matches a pattern (text, regex or hex). Pass after_seq to also search frames already logged after that cursor.",
        annotations(read_only_hint = true)
    )]
    async fn wait_for(&self, Parameters(p): Parameters<WaitForArgs>) -> CallToolResult {
        let session = p.session;
        let res = async {
            self.session_info(session)?;
            let matcher = Matcher::new(&p.pattern, p.kind.unwrap_or_default().into(), false)?;
            let dir: Direction = p.dir.unwrap_or(DirArg::Rx).into();
            let timeout = Duration::from_millis(p.timeout_ms.unwrap_or(5000).clamp(1, 300_000));
            let mut rx = self.engine.subscribe();
            // Frames already in the log after the cursor.
            let mut early: Vec<Frame> = Vec::new();
            let mut buf = Vec::new();
            let mut skip_through = 0;
            let mut matched_early = false;
            if let Some(after) = p.after_seq {
                let logged = self.engine.log_query(LogQuery {
                    session,
                    after_seq: Some(after),
                    before_seq: None,
                    limit: MAX_COLLECT_FRAMES,
                    filter: None,
                })?;
                skip_through = logged.last().map(|f| f.seq).unwrap_or(after);
                for f in logged.into_iter().filter(|f| f.dir == dir) {
                    buf.extend_from_slice(&f.data);
                    early.push(f);
                    if matcher.is_match(&buf) {
                        matched_early = true;
                        break;
                    }
                }
            }
            let c = if matched_early {
                Collected {
                    matched: true,
                    ..Default::default()
                }
            } else {
                listen(
                    &mut rx,
                    Listen {
                        session,
                        dir,
                        peer: None,
                        matcher: Some(matcher),
                        timeout,
                        idle: None,
                        skip_through,
                    },
                    buf,
                )
                .await
            };
            let mut frames = early;
            frames.extend(c.frames);
            let (rendered, last_rendered, truncated) =
                frames_json(&frames, p.encoding.unwrap_or_default());
            let (bytes, text) = rx_summary(&frames);
            let summary = if c.matched {
                format!(
                    "#{session}: \"{}\" seen: {}",
                    short(&p.pattern, 40),
                    short(&text, 120)
                )
            } else if let Some(why) = &c.closed {
                format!(
                    "#{session}: session {why} before \"{}\" was seen",
                    short(&p.pattern, 40)
                )
            } else {
                format!(
                    "#{session}: timeout, \"{}\" not seen ({bytes} B received)",
                    short(&p.pattern, 40)
                )
            };
            ok(
                summary,
                Some(session),
                json!({
                    "session": session,
                    "matched": c.matched,
                    "timedOut": c.timed_out,
                    "frames": rendered,
                    "text": short(&text, 4000),
                    "nextCursor": last_rendered.or(p.after_seq),
                    "truncated": truncated || c.dropped > 0,
                }),
            )
        }
        .await;
        self.finish("wait_for", Some(session), res)
    }

    #[tool(
        description = "Serial only: set the DTR and/or RTS modem lines (e.g. to reset a dev board)."
    )]
    async fn set_signals(&self, Parameters(p): Parameters<SignalsArgs>) -> CallToolResult {
        let res = async {
            self.engine.set_signals(p.session, p.dtr, p.rts).await?;
            ok(
                format!(
                    "#{}: DTR {} RTS {}",
                    p.session,
                    p.dtr
                        .map(|v| if v { "on" } else { "off" })
                        .unwrap_or("unchanged"),
                    p.rts
                        .map(|v| if v { "on" } else { "off" })
                        .unwrap_or("unchanged")
                ),
                Some(p.session),
                json!({"session": p.session, "dtr": p.dtr, "rts": p.rts}),
            )
        }
        .await;
        self.finish("set_signals", Some(p.session), res)
    }

    #[tool(description = "Serial only: send a break condition.")]
    async fn send_break(&self, Parameters(p): Parameters<BreakArgs>) -> CallToolResult {
        let ms = p.duration_ms.unwrap_or(250).clamp(1, 10_000);
        let res = async {
            self.engine.send_break(p.session, ms).await?;
            ok(
                format!("#{}: break {ms} ms", p.session),
                Some(p.session),
                json!({"session": p.session, "durationMs": ms}),
            )
        }
        .await;
        self.finish("send_break", Some(p.session), res)
    }

    #[tool(description = "Send the same data periodically. Returns a job id for stop_repeat.")]
    async fn start_repeat(&self, Parameters(p): Parameters<StartRepeatArgs>) -> CallToolResult {
        let session = p.session;
        let res = async {
            let job = self.engine.start_repeat(RepeatRequest {
                send: SendRequest {
                    session,
                    payload: payload(p.data, p.format, p.checksum, p.line_ending),
                    target: target_of(&p.peer),
                },
                interval_ms: p.interval_ms,
                count: p.count,
            })?;
            ok(
                format!(
                    "#{session}: repeat job {job} every {} ms{}",
                    p.interval_ms,
                    p.count.map(|c| format!(", {c} times")).unwrap_or_default()
                ),
                Some(session),
                json!({"job": job, "session": session}),
            )
        }
        .await;
        self.finish("start_repeat", Some(session), res)
    }

    #[tool(description = "Stop a repeat or send_file job.")]
    async fn stop_repeat(&self, Parameters(p): Parameters<JobArg>) -> CallToolResult {
        let res = self.engine.stop_repeat(p.job).and_then(|_| {
            ok(
                format!("stopped job {}", p.job),
                None,
                json!({"stopped": p.job}),
            )
        });
        self.finish("stop_repeat", None, res)
    }

    #[tool(
        description = "Send a file's bytes in chunks. Returns a job id (stop with stop_repeat)."
    )]
    async fn send_file(&self, Parameters(p): Parameters<SendFileArgs>) -> CallToolResult {
        let session = p.session;
        let res = async {
            let path = abs_path(&p.path)?;
            let req = SendFileRequest {
                session,
                path: path.to_string_lossy().into_owned(),
                chunk_size: p.chunk_size.unwrap_or(256).max(1),
                delay_ms: p.delay_ms.unwrap_or(0),
                target: target_of(&p.peer),
            };
            let size = std::fs::metadata(&path).map(|m| m.len()).ok();
            let job = self.blocking(move |e| e.send_file(req)).await?;
            ok(
                format!(
                    "#{session}: sending {}{} (job {job})",
                    path.display(),
                    size.map(|s| format!(", {s} B")).unwrap_or_default()
                ),
                Some(session),
                json!({"job": job, "session": session, "bytes": size}),
            )
        }
        .await;
        self.finish("send_file", Some(session), res)
    }

    // ───────────── logs ─────────────

    #[tool(
        description = "Clear a session's in-memory log (seq keeps counting).",
        annotations(destructive_hint = true)
    )]
    async fn clear_log(&self, Parameters(p): Parameters<SessionArg>) -> CallToolResult {
        let res = self.engine.log_clear(p.session).and_then(|_| {
            ok(
                format!("#{}: log cleared", p.session),
                Some(p.session),
                json!({"session": p.session}),
            )
        });
        self.finish("clear_log", Some(p.session), res)
    }

    #[tool(
        description = "Write a session's in-memory log to a file (txt, csv or bin). Overwrites the file."
    )]
    async fn export_log(&self, Parameters(p): Parameters<ExportLogArgs>) -> CallToolResult {
        let session = p.session;
        let res = async {
            let path = abs_path(&p.path)?;
            let format = format_for(&path, p.format);
            let pth = path.clone();
            let n = self
                .blocking(move |e| e.log_export(session, &pth, format))
                .await?;
            ok(
                format!("#{session}: exported {n} frame(s) to {}", path.display()),
                Some(session),
                json!({"session": session, "frames": n, "path": path, "format": format}),
            )
        }
        .await;
        self.finish("export_log", Some(session), res)
    }

    #[tool(
        description = "Start recording every new frame of a session to a file (txt, csv or bin)."
    )]
    async fn start_file_log(&self, Parameters(p): Parameters<ExportLogArgs>) -> CallToolResult {
        let session = p.session;
        let res = async {
            let path = abs_path(&p.path)?;
            let format = format_for(&path, p.format);
            let pth = path.clone();
            self.blocking(move |e| e.start_file_log(session, &pth, format))
                .await?;
            ok(
                format!("#{session}: recording to {}", path.display()),
                Some(session),
                json!({"session": session, "path": path, "format": format}),
            )
        }
        .await;
        self.finish("start_file_log", Some(session), res)
    }

    #[tool(description = "Stop recording a session to a file.")]
    async fn stop_file_log(&self, Parameters(p): Parameters<SessionArg>) -> CallToolResult {
        let session = p.session;
        let res = async {
            let path = self.engine.file_log_path(session);
            self.blocking(move |e| e.stop_file_log(session)).await?;
            ok(
                match &path {
                    Some(pth) => format!("#{session}: stopped recording to {pth}"),
                    None => format!("#{session}: no recording was active"),
                },
                Some(session),
                json!({"session": session, "path": path}),
            )
        }
        .await;
        self.finish("stop_file_log", Some(session), res)
    }

    // ───────────── automation ─────────────

    #[tool(
        description = "List auto-response rules (reply automatically when received data matches a pattern).",
        annotations(read_only_hint = true)
    )]
    async fn get_auto_responses(&self) -> CallToolResult {
        let rules: Vec<AutoRuleArg> = self
            .engine
            .get_auto_responses()
            .into_iter()
            .map(|r| AutoRuleArg {
                id: Some(r.id),
                enabled: Some(r.enabled),
                name: r.name,
                session: r.session,
                pattern: r.pattern,
                kind: Some(r.kind.into()),
                response: r.response.into(),
                delay_ms: Some(r.delay_ms),
                use_captures: Some(r.use_captures),
            })
            .collect();
        let res = ok(
            format!("{} auto-response rule(s)", rules.len()),
            None,
            json!({ "rules": rules }),
        );
        self.finish("get_auto_responses", None, res)
    }

    #[tool(
        description = "Replace ALL auto-response rules with this list (get_auto_responses first to keep existing ones)."
    )]
    async fn set_auto_responses(
        &self,
        Parameters(p): Parameters<SetAutoResponsesArgs>,
    ) -> CallToolResult {
        let res = async {
            let rules: Vec<AutoResponseRule> = p
                .rules
                .into_iter()
                .enumerate()
                .map(|(i, r)| AutoResponseRule {
                    id: r
                        .id
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| format!("mcp-{}-{i}", now_us())),
                    enabled: r.enabled.unwrap_or(true),
                    name: r.name,
                    session: r.session,
                    pattern: r.pattern,
                    kind: r.kind.unwrap_or_default().into(),
                    response: r.response.into(),
                    delay_ms: r.delay_ms.unwrap_or(0),
                    use_captures: r.use_captures.unwrap_or(false),
                })
                .collect();
            let n = rules.len();
            self.engine.set_auto_responses(rules)?;
            ok(
                format!("{n} auto-response rule(s) active"),
                None,
                json!({"rules": n}),
            )
        }
        .await;
        self.finish("set_auto_responses", None, res)
    }

    #[tool(
        description = "Bridge two sessions: bytes received on one are sent out the other (e.g. serial ↔ TCP)."
    )]
    async fn start_bridge(&self, Parameters(p): Parameters<StartBridgeArgs>) -> CallToolResult {
        let res = async {
            let bidirectional = p.bidirectional.unwrap_or(true);
            let id = self.engine.start_bridge(BridgeConfig {
                a: p.a,
                b: p.b,
                bidirectional,
            })?;
            ok(
                format!(
                    "bridge {id}: #{} {} #{}",
                    p.a,
                    if bidirectional { "↔" } else { "→" },
                    p.b
                ),
                Some(p.a),
                json!({"id": id, "a": p.a, "b": p.b, "bidirectional": bidirectional}),
            )
        }
        .await;
        self.finish("start_bridge", Some(p.a), res)
    }

    #[tool(description = "Stop a bridge.")]
    async fn stop_bridge(&self, Parameters(p): Parameters<BridgeIdArg>) -> CallToolResult {
        let res = self.engine.stop_bridge(p.id).and_then(|_| {
            ok(
                format!("stopped bridge {}", p.id),
                None,
                json!({"stopped": p.id}),
            )
        });
        self.finish("stop_bridge", None, res)
    }

    #[tool(
        description = "List active bridges with byte counters.",
        annotations(read_only_hint = true)
    )]
    async fn list_bridges(&self) -> CallToolResult {
        let b = self.engine.list_bridges();
        let res = ok(
            format!("{} bridge(s)", b.len()),
            None,
            json!({ "bridges": b }),
        );
        self.finish("list_bridges", None, res)
    }

    #[tool(
        description = "Run a PortLab JavaScript test script (API: send(data), waitFor(pattern, ms), sleep(ms), log(...), test(name, fn), assert…). With wait=true (default) returns its log and pass/fail result."
    )]
    async fn run_script(&self, Parameters(p): Parameters<RunScriptArgs>) -> CallToolResult {
        let res = async {
            let wait = p.wait.unwrap_or(true);
            let timeout_ms = p.timeout_ms.or(wait.then_some(60_000));
            let mut rx = self.engine.subscribe();
            let run_id = self.engine.run_script(ScriptRequest {
                code: p.code,
                session: p.session,
                name: Some(p.name.unwrap_or_else(|| "mcp-script.js".into())),
                timeout_ms,
            })?;
            if !wait {
                return ok(
                    format!("script run {run_id} started"),
                    p.session,
                    json!({"runId": run_id, "done": false}),
                );
            }
            let limit = Duration::from_millis(timeout_ms.unwrap_or(60_000).saturating_add(3000));
            let deadline = tokio::time::Instant::now() + limit;
            let mut logs: Vec<Value> = Vec::new();
            let mut log_bytes = 0usize;
            let mut logs_cut = false;
            let mut result = None;
            loop {
                match tokio::time::timeout_at(deadline, rx.recv()).await {
                    Ok(Ok(Event::ScriptLog {
                        run_id: id,
                        level,
                        message,
                    })) if id == run_id => {
                        if log_bytes + message.len() > MAX_OUTPUT_BYTES {
                            logs_cut = true;
                            continue;
                        }
                        log_bytes += message.len() + 16;
                        let level = match level {
                            LogLevel::Debug => "debug",
                            LogLevel::Info => "info",
                            LogLevel::Warn => "warn",
                            LogLevel::Error => "error",
                        };
                        logs.push(json!({"level": level, "message": message}));
                    }
                    Ok(Ok(Event::ScriptDone { result: r })) if r.run_id == run_id => {
                        result = Some(r);
                        break;
                    }
                    Ok(Err(RecvError::Lagged(_))) | Ok(Ok(_)) => {}
                    Ok(Err(RecvError::Closed)) | Err(_) => break,
                }
            }
            match result {
                Some(r) => ok(
                    format!(
                        "script run {run_id} {}: {} passed, {} failed, {} ms{}",
                        if r.ok { "ok" } else { "FAILED" },
                        r.passed,
                        r.failed,
                        r.duration_ms,
                        r.error
                            .as_deref()
                            .map(|e| format!(" — {}", short(e, 200)))
                            .unwrap_or_default()
                    ),
                    p.session,
                    json!({
                        "runId": run_id,
                        "done": true,
                        "ok": r.ok,
                        "passed": r.passed,
                        "failed": r.failed,
                        "durationMs": r.duration_ms,
                        "error": r.error,
                        "logs": logs,
                        "truncated": logs_cut,
                    }),
                ),
                None => ok(
                    format!(
                        "script run {run_id} still running after {} ms (stop_script to stop it)",
                        limit.as_millis()
                    ),
                    p.session,
                    json!({"runId": run_id, "done": false, "logs": logs, "truncated": logs_cut}),
                ),
            }
        }
        .await;
        self.finish("run_script", p.session, res)
    }

    #[tool(description = "Stop a running script.")]
    async fn stop_script(&self, Parameters(p): Parameters<RunIdArg>) -> CallToolResult {
        let res = self.engine.stop_script(p.run_id).and_then(|_| {
            ok(
                format!("stopping script run {}", p.run_id),
                None,
                json!({"runId": p.run_id}),
            )
        });
        self.finish("stop_script", None, res)
    }

    #[tool(
        description = "List protocol decoders (Modbus RTU/TCP, NMEA, plugin decoders).",
        annotations(read_only_hint = true)
    )]
    async fn list_decoders(&self) -> CallToolResult {
        let d = self.engine.list_decoders();
        let ids: Vec<&str> = d.iter().map(|x| x.id.as_str()).collect();
        let res = ok(
            format!("{} decoder(s): {}", d.len(), ids.join(", ")),
            None,
            json!({ "decoders": d }),
        );
        self.finish("list_decoders", None, res)
    }

    #[tool(
        description = "Decode bytes with a protocol decoder. Give data_hex, data_base64, or session+seq of a logged frame.",
        annotations(read_only_hint = true)
    )]
    async fn decode(&self, Parameters(p): Parameters<DecodeArgs>) -> CallToolResult {
        let res = async {
            let data = if let Some(h) = &p.data_hex {
                parse_hex(h)?
            } else if let Some(b) = &p.data_base64 {
                base64::engine::general_purpose::STANDARD
                    .decode(b.trim())
                    .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(b.trim()))
                    .map_err(|e| Error::invalid_input(format!("invalid base64: {e}")))?
            } else if let (Some(s), Some(seq)) = (p.session, p.seq) {
                let frames = self.engine.log_query(LogQuery {
                    session: s,
                    after_seq: Some(seq.saturating_sub(1)),
                    before_seq: None,
                    limit: 1,
                    filter: None,
                })?;
                frames
                    .into_iter()
                    .find(|f| f.seq == seq)
                    .ok_or_else(|| {
                        Error::not_found(format!("frame {seq} is not in session {s}'s log"))
                    })?
                    .data
            } else {
                return Err(Error::invalid_input(
                    "give data_hex, data_base64, or session and seq",
                ));
            };
            let d = self.engine.decode(&p.decoder, &data)?;
            ok(
                format!(
                    "{}: {}{}",
                    d.decoder,
                    d.summary,
                    if d.valid { "" } else { " (invalid)" }
                ),
                p.session,
                serde_json::to_value(&d).unwrap_or_default(),
            )
        }
        .await;
        self.finish("decode", p.session, res)
    }

    // ───────────── settings / templates / plugins ─────────────

    #[tool(
        description = "Get PortLab's app settings.",
        annotations(read_only_hint = true)
    )]
    async fn get_settings(&self) -> CallToolResult {
        let s = self.engine.get_settings();
        let res = ok(
            "app settings",
            None,
            serde_json::to_value(&s).unwrap_or_default(),
        );
        self.finish("get_settings", None, res)
    }

    #[tool(
        description = "Change app settings: patch uses the keys from get_settings. mcpEnabled/mcpPort cannot be changed."
    )]
    async fn update_settings(
        &self,
        Parameters(p): Parameters<UpdateSettingsArgs>,
    ) -> CallToolResult {
        let res = async {
            let current = self.engine.get_settings();
            let merged = merge_settings(&current, p.patch)?;
            let keys = changed_keys(&current, &merged);
            let saved = merged.clone();
            self.blocking(move |e| e.set_settings(saved)).await?;
            ok(
                if keys.is_empty() {
                    "settings unchanged".to_string()
                } else {
                    format!("settings updated: {}", keys.join(", "))
                },
                None,
                serde_json::to_value(&merged).unwrap_or_default(),
            )
        }
        .await;
        self.finish("update_settings", None, res)
    }

    #[tool(
        description = "List workspace templates (built-in and from plugins).",
        annotations(read_only_hint = true)
    )]
    async fn list_templates(&self) -> CallToolResult {
        let t = self.engine.list_templates();
        let list: Vec<Value> = t
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "name": t.name,
                    "description": t.description,
                    "source": t.source,
                    "sessions": t.workspace.sessions.len(),
                    "macros": t.workspace.macros.len(),
                })
            })
            .collect();
        let res = ok(
            format!("{} template(s)", t.len()),
            None,
            json!({ "templates": list }),
        );
        self.finish("list_templates", None, res)
    }

    #[tool(
        description = "Get a template's full workspace (sessions, macros, auto-responses, decoders).",
        annotations(read_only_hint = true)
    )]
    async fn get_template(&self, Parameters(p): Parameters<TemplateIdArg>) -> CallToolResult {
        let res = self
            .engine
            .list_templates()
            .into_iter()
            .find(|t| t.id == p.id)
            .ok_or_else(|| {
                Error::not_found(format!(
                    "template \"{}\" not found (see list_templates)",
                    p.id
                ))
            })
            .and_then(|t| {
                ok(
                    format!("template {}: {}", t.id, t.name),
                    None,
                    serde_json::to_value(&t).unwrap_or_default(),
                )
            });
        self.finish("get_template", None, res)
    }

    #[tool(
        description = "List installed plugins.",
        annotations(read_only_hint = true)
    )]
    async fn list_plugins(&self) -> CallToolResult {
        let pl = self.engine.list_plugins();
        let res = ok(
            format!(
                "{} plugin(s) in {}",
                pl.len(),
                self.engine.plugins_dir().display()
            ),
            None,
            json!({ "plugins": pl, "dir": self.engine.plugins_dir() }),
        );
        self.finish("list_plugins", None, res)
    }

    #[tool(description = "Reload plugins from the plugins folder.")]
    async fn reload_plugins(&self) -> CallToolResult {
        let res = async {
            let pl = self.blocking(|e| Ok(e.reload_plugins())).await?;
            let errors = pl.iter().filter(|p| p.error.is_some()).count();
            ok(
                format!("{} plugin(s) loaded, {errors} with errors", pl.len()),
                None,
                json!({ "plugins": pl }),
            )
        }
        .await;
        self.finish("reload_plugins", None, res)
    }
}

/// Settings an AI may never change (it must not be able to alter its own access).
const PROTECTED_SETTINGS: &[&str] = &["mcpEnabled", "mcpPort", "mcp_enabled", "mcp_port"];

fn merge_settings(
    current: &AppSettings,
    patch: serde_json::Map<String, Value>,
) -> CResult<AppSettings> {
    let mut obj = match serde_json::to_value(current) {
        Ok(Value::Object(m)) => m,
        _ => return Err(Error::other("cannot serialize settings")),
    };
    for (k, v) in patch {
        if PROTECTED_SETTINGS.contains(&k.as_str()) {
            return Err(Error::new(
                ErrorCode::PermissionDenied,
                format!(
                    "\"{k}\" can only be changed by the user in PortLab (Settings → AI control)"
                ),
            ));
        }
        match obj.get_mut(&k) {
            None => {
                let known: Vec<&str> = obj.keys().map(String::as_str).collect();
                return Err(Error::invalid_input(format!(
                    "unknown setting \"{k}\" (known: {})",
                    known.join(", ")
                )));
            }
            // Nested objects (defaultView, defaultFraming…) merge one level deep, except
            // tagged enums where the whole value must be replaced.
            Some(Value::Object(cur)) if k != "defaultFraming" => match v {
                Value::Object(sub) => {
                    for (sk, sv) in sub {
                        cur.insert(sk, sv);
                    }
                }
                other => {
                    obj.insert(k, other);
                }
            },
            Some(slot) => *slot = v,
        }
    }
    let mut merged: AppSettings = serde_json::from_value(Value::Object(obj))
        .map_err(|e| Error::invalid_input(format!("invalid settings: {e}")))?;
    merged.mcp_enabled = current.mcp_enabled;
    merged.mcp_port = current.mcp_port;
    Ok(merged)
}

fn changed_keys(a: &AppSettings, b: &AppSettings) -> Vec<String> {
    match (serde_json::to_value(a), serde_json::to_value(b)) {
        (Ok(Value::Object(a)), Ok(Value::Object(b))) => b
            .iter()
            .filter(|(k, v)| a.get(*k) != Some(*v))
            .map(|(k, _)| k.clone())
            .collect(),
        _ => Vec::new(),
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for PortLabMcp {
    fn get_info(&self) -> ServerConfig {
        let mut server = Implementation::new("portlab", VERSION);
        server.title = Some("PortLab".into());
        server.website_url = Some("https://github.com/trungdoanhong/PortLab".into());
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(server)
            .with_instructions(INSTRUCTIONS)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, ErrorData> {
        if let Some(tracker) = &self.tracker {
            if let Some(ci) = context.meta.client_info() {
                tracker.touch(format!("{} {}", ci.name, ci.version));
            }
        }
        let name = request.name.to_string();
        let tcc = ToolCallContext::new(self, request, context);
        let res = self.tool_router.call(tcc).await;
        // Unknown tools and invalid arguments never reach a tool body (which reports
        // its own activity), so report them here.
        match &res {
            Err(e) => self.emit(&name, false, None, e.message.to_string()),
            Ok(CallToolResponse::Complete(r)) if r.is_error == Some(true) => {
                let text = r
                    .content
                    .first()
                    .and_then(|c| c.as_text())
                    .map(|t| t.text.as_str())
                    .unwrap_or("");
                if !text.starts_with(ERROR_PREFIX) {
                    self.emit(&name, false, None, short(text, 200));
                }
            }
            _ => {}
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_patch_rules() {
        let cur = AppSettings::default();
        let mut patch = serde_json::Map::new();
        patch.insert("theme".into(), json!("dark"));
        patch.insert("defaultView".into(), json!({"mode": "hex"}));
        let m = merge_settings(&cur, patch).unwrap();
        assert_eq!(m.theme, portlab_core::Theme::Dark);
        assert_eq!(m.default_view.mode, portlab_core::ViewMode::Hex);
        assert!(m.default_view.ansi_colors);

        for k in ["mcpEnabled", "mcpPort"] {
            let mut patch = serde_json::Map::new();
            patch.insert(k.into(), json!(true));
            let e = merge_settings(&cur, patch).unwrap_err();
            assert_eq!(e.code, ErrorCode::PermissionDenied);
        }
        let mut patch = serde_json::Map::new();
        patch.insert("nope".into(), json!(1));
        assert_eq!(
            merge_settings(&cur, patch).unwrap_err().code,
            ErrorCode::InvalidInput
        );
    }

    #[test]
    fn abs_paths() {
        assert!(abs_path("relative.txt").is_err());
        assert!(abs_path("~/x.txt").unwrap().is_absolute());
    }

    #[test]
    fn instructions_mention_core_tools() {
        for t in [
            "list_ports",
            "open_serial",
            "send_and_wait",
            "read",
            "close_session",
            "open_serial_proxy",
            "open_serial_tap",
            "share_serial_port",
            "create_virtual_port",
        ] {
            assert!(INSTRUCTIONS.contains(t), "{t}");
        }
    }
}
