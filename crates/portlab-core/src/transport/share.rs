//! Port sharing.
//!
//! ```text
//! SerialShare:   device ◄──► serial port ◄──► PortLab ◄──► TCP (server: many clients / client: one remote)
//! VirtualShare:  program ◄──► virtual port ◄──► PortLab ◄──► TCP (client to a device server / server)
//! ```
//!
//! - **Local side**: SerialShare — the regular serial driver ([`super::serial`]) with its
//!   unplug / reconnect behaviour. VirtualShare — macOS/Linux: a PTY published as a
//!   symlink, exactly like the monitor proxy's program side; Windows: PortLab's end of
//!   a com0com pair.
//! - **Network side** ([`Net`]): a listener with up to `max_clients` clients, or one
//!   outgoing connection that is re-made automatically. Every network peer has its own
//!   writer task fed by an unbounded queue whose size is tracked: a peer that falls more
//!   than [`MAX_PEER_BACKLOG`] behind is disconnected (with a notice) instead of slowing
//!   the device or the other peers down.
//!
//! Bytes are forwarded raw and immediately, chunk by chunk, by the reading side *before*
//! the chunk is reported to the session as RX with `peer` = sender (`local_name` or the
//! network address). Network → local goes through a bounded queue drained by one writer
//! thread, so a slow serial line applies TCP back-pressure to the clients.
//!
//! With `rfc2217`, every connection speaks Telnet + COM-PORT-OPTION ([`super::rfc2217`]):
//! SerialShare is the RFC 2217 *server* (clients change baud, format, DTR/RTS, break,
//! and get modem-line notifications), VirtualShare the *client* (line settings the
//! program sets on the virtual port are sent to the remote).

use super::proxy::describe_line;
use super::rfc2217::{self as tn, ComCmd, ComPort, Item, Role};
use super::serial::{Forward, SerialHandle, SerialOptions, SerialTransport, SignalSink};
use super::sides::{spawn_merge_from, SideEvents};
use super::EVENT_CHANNEL_CAPACITY;
use super::{bind_host, join_task, net_error, EventTx, TransportEvent, WriteOk};
use crate::error::{Error, Result};
use crate::types::{
    now_us, ErrorCode, ModemSignals, SerialConfig, SerialShareConfig, SessionState, ShareNet,
    Target, VirtualShareConfig,
};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::{JoinHandle, JoinSet};

#[cfg(unix)]
use super::proxy::{check_link_path, OwnedLink};
#[cfg(unix)]
use super::pty::{LineSettings, Pty};
#[cfg(unix)]
use std::path::PathBuf;
#[cfg(unix)]
use std::time::Instant;

/// A network peer this far behind (bytes queued, not yet accepted by its socket) is dropped.
pub(crate) const MAX_PEER_BACKLOG: usize = 1024 * 1024;
/// Name of the network side in merged state messages and errors.
const NET_SIDE: &str = "Network";
const READ_BUF: usize = 16 * 1024;
/// Chunks queued network → local side (back-pressure beyond that).
const LOCAL_QUEUE: usize = 32;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const MIN_RECONNECT: Duration = Duration::from_millis(100);
/// How long an injected write towards the program may wait for it to read.
#[cfg(unix)]
const INJECT_STALL: Duration = Duration::from_secs(2);
/// How long network → program forwarding waits for the program to read.
#[cfg(unix)]
const FORWARD_STALL: Duration = Duration::from_millis(200);
#[cfg(unix)]
const READ_POLL: Duration = Duration::from_millis(50);
#[cfg(unix)]
const MIRROR_POLL: Duration = Duration::from_millis(200);

/// Shown when a Windows virtual share has no com0com port configured.
pub(crate) const SHARE_COM0COM_HINT: &str = "a virtual COM port on Windows needs a virtual port pair: install com0com, \
     then set the virtual port to PortLab's end of the pair (e.g. \"CNCB0\") and open the other end \
     (e.g. \"CNCA0\") in your program — see docs/sharing.md";

/// Default virtual port path of a VirtualShare (macOS/Linux):
/// `/tmp/portlab-net-<host>-<port>` (client) or `/tmp/portlab-net-<port>` (server).
pub fn default_share_virtual_port(net: &ShareNet) -> String {
    match net {
        ShareNet::TcpClient { host, port, .. } => {
            format!("/tmp/portlab-net-{}-{port}", path_part(host))
        }
        ShareNet::TcpServer { port, .. } => format!("/tmp/portlab-net-{port}"),
    }
}

/// Host name as a file-name part: anything but ASCII letters, digits, '.' and '-'
/// becomes '_', runs of '_' collapse to one and leading/trailing '_' are dropped
/// ("fe80::1" → "fe80_1"). Must match the UI's default.
fn path_part(host: &str) -> String {
    let mut out = String::with_capacity(host.len());
    for c in host.chars() {
        let c = if c.is_ascii_alphanumeric() || matches!(c, '.' | '-') {
            c
        } else {
            '_'
        };
        if c == '_' && (out.is_empty() || out.ends_with('_')) {
            continue;
        }
        out.push(c);
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

/// True for names a share's local side must not use: they would clash with network
/// peer addresses ("ip:port") or the UI's send targets ("all", "@local").
pub(crate) fn reserved_local_name(name: &str) -> bool {
    let n = name.trim();
    if n.eq_ignore_ascii_case("all") || n.eq_ignore_ascii_case("@local") {
        return true;
    }
    matches!(n.rsplit_once(':'), Some((_, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
}

// ───────────────────────────── network side ─────────────────────────────

/// One network connection (server client or the outgoing connection).
struct Peer {
    addr: String,
    token: u64,
    tx: mpsc::UnboundedSender<Arc<[u8]>>,
    /// Bytes queued for this peer and not yet written to its socket.
    queued: AtomicUsize,
    /// Set (true) to drop the peer.
    cancel: watch::Sender<bool>,
    /// The peer was dropped because it fell too far behind.
    lagged: AtomicBool,
    com: Mutex<PeerCom>,
}

/// Telnet / COM-PORT-OPTION state of one connection.
struct PeerCom {
    neg: tn::Negotiator,
    state: tn::PeerComState,
    /// The peer sent COM-PORT commands (some clients skip the negotiation).
    seen: bool,
}

impl PeerCom {
    fn active(&self) -> bool {
        self.seen || self.neg.com_port_active()
    }
}

/// Why a peer's connection ended.
enum PeerEnd {
    /// Shutdown (or the session is gone).
    Cancelled,
    Lagged,
    Lost(Error),
}

/// The serial device as seen by the RFC 2217 server.
#[derive(Clone)]
struct DeviceCom {
    handle: SerialHandle,
    brk: Arc<AtomicBool>,
    modem: Arc<Mutex<Option<ModemSignals>>>,
}

impl ComPort for DeviceCom {
    fn line(&self) -> SerialConfig {
        self.handle.config()
    }
    fn set_line(&mut self, new: &SerialConfig) -> Result<()> {
        self.handle.reconfigure(new)
    }
    fn lines(&self) -> (bool, bool) {
        let (dtr, rts) = self.handle.lines();
        (dtr.unwrap_or(true), rts.unwrap_or(true))
    }
    fn set_dtr(&mut self, on: bool) -> Result<()> {
        self.handle.set_lines(Some(on), None)
    }
    fn set_rts(&mut self, on: bool) -> Result<()> {
        self.handle.set_lines(None, Some(on))
    }
    fn break_on(&self) -> bool {
        self.brk.load(Ordering::Acquire)
    }
    fn set_break(&mut self, on: bool) -> Result<()> {
        self.handle.set_break(on)?;
        self.brk.store(on, Ordering::Release);
        Ok(())
    }
    fn purge(&mut self, rx: bool, tx: bool) -> Result<()> {
        // RFC 2217 "receive buffer" = data the server received from the device.
        self.handle.purge(rx, tx)
    }
    fn modem(&self) -> Option<ModemSignals> {
        *self.modem.lock()
    }
}

/// Everything the network side shares between its tasks and the local side.
struct Net {
    role: Option<Role>,
    local_name: String,
    /// "0.0.0.0:5000" (listening) or "host:port" (remote).
    label: String,
    peers: Mutex<Vec<Arc<Peer>>>,
    next_token: AtomicU64,
    /// Network-side events (merged with the local side's). Taken on shutdown.
    events: Mutex<Option<EventTx>>,
    /// Network → local side. Taken on shutdown so the writer thread ends.
    to_local: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    /// RFC 2217 server: the device.
    device: OnceLock<DeviceCom>,
    /// RFC 2217 client: line settings the program uses (sent to the remote).
    client_line: Mutex<SerialConfig>,
    /// RFC 2217 server: last modem lines read from the device.
    modem: Arc<Mutex<Option<ModemSignals>>>,
}

impl Net {
    fn new(
        role: Option<Role>,
        local_name: String,
        label: String,
        events: EventTx,
        to_local: mpsc::Sender<Vec<u8>>,
        line: SerialConfig,
    ) -> Arc<Self> {
        Arc::new(Self {
            role,
            local_name,
            label,
            peers: Mutex::new(Vec::new()),
            next_token: AtomicU64::new(1),
            events: Mutex::new(Some(events)),
            to_local: Mutex::new(Some(to_local)),
            device: OnceLock::new(),
            client_line: Mutex::new(line),
            modem: Arc::new(Mutex::new(None)),
        })
    }

    fn events(&self) -> Option<EventTx> {
        self.events.lock().clone()
    }

    async fn emit(&self, ev: TransportEvent) -> bool {
        match self.events() {
            Some(tx) => tx.send(ev).await.is_ok(),
            None => false,
        }
    }

    /// For OS threads (never call from an async task).
    fn emit_blocking(&self, ev: TransportEvent) -> bool {
        match self.events() {
            Some(tx) => tx.blocking_send(ev).is_ok(),
            None => false,
        }
    }

    fn peers(&self) -> Vec<Arc<Peer>> {
        self.peers.lock().clone()
    }

    fn find(&self, addr: &str) -> Option<Arc<Peer>> {
        self.peers.lock().iter().find(|p| p.addr == addr).cloned()
    }

    fn register(&self, addr: String) -> (Arc<Peer>, mpsc::UnboundedReceiver<Arc<[u8]>>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let role = self.role.unwrap_or(Role::Server);
        let peer = Arc::new(Peer {
            addr,
            token: self.next_token.fetch_add(1, Ordering::Relaxed),
            tx,
            queued: AtomicUsize::new(0),
            cancel: watch::channel(false).0,
            lagged: AtomicBool::new(false),
            com: Mutex::new(PeerCom {
                neg: tn::Negotiator::new(role),
                state: tn::PeerComState::default(),
                seen: false,
            }),
        });
        self.peers.lock().push(peer.clone());
        (peer, rx)
    }

    fn unregister(&self, peer: &Peer) {
        self.peers.lock().retain(|p| p.token != peer.token);
    }

    /// Queues already-encoded bytes for one peer. Never blocks.
    fn enqueue(&self, peer: &Peer, bytes: Arc<[u8]>) {
        if bytes.is_empty() || *peer.cancel.borrow() {
            return;
        }
        let n = bytes.len();
        let total = peer.queued.fetch_add(n, Ordering::AcqRel) + n;
        if total > MAX_PEER_BACKLOG {
            peer.queued.fetch_sub(n, Ordering::AcqRel);
            if !peer.lagged.swap(true, Ordering::AcqRel) {
                tracing::warn!(peer = %peer.addr, "share: peer is too slow; dropping it");
                peer.cancel.send_replace(true);
            }
            return;
        }
        let _ = peer.tx.send(bytes);
    }

    /// Data as it goes on the wire (Telnet-escaped with RFC 2217).
    fn encode(&self, data: &[u8]) -> Arc<[u8]> {
        if self.role.is_some() {
            tn::escape(data).into()
        } else {
            Arc::from(data)
        }
    }

    /// Local data → every network peer. Never blocks (called from reader threads).
    fn broadcast(&self, data: &[u8]) {
        let peers = self.peers();
        if peers.is_empty() {
            return;
        }
        let bytes = self.encode(data);
        for p in &peers {
            self.enqueue(p, bytes.clone());
        }
    }

    /// Sends control bytes to every peer that agreed to COM-PORT-OPTION. Returns how many.
    fn send_com(&self, bytes: &[u8]) -> usize {
        let mut n = 0;
        for p in self.peers() {
            if p.com.lock().active() {
                self.enqueue(&p, Arc::from(bytes));
                n += 1;
            }
        }
        n
    }

    /// Network data → local side, then reported. False = session gone.
    async fn deliver(&self, peer: &Peer, data: Vec<u8>) -> bool {
        if data.is_empty() {
            return true;
        }
        let ts = now_us();
        let to_local = self.to_local.lock().clone();
        if let Some(tx) = to_local {
            // Back-pressure: waits while the local side is behind.
            let _ = tx.send(data.clone()).await;
        }
        self.emit(TransportEvent::Data {
            peer: Some(peer.addr.clone()),
            data,
            ts,
            boundary: false,
        })
        .await
    }

    /// Handles one chunk received from `peer`. False = session gone.
    async fn incoming(&self, peer: &Peer, parser: &mut tn::Parser, chunk: &[u8]) -> bool {
        let Some(role) = self.role else {
            return self.deliver(peer, chunk.to_vec()).await;
        };
        let mut pending: Vec<ComCmd> = Vec::new();
        for item in parser.feed(chunk) {
            match item {
                Item::Data(d) => {
                    if !pending.is_empty()
                        && !self
                            .server_commands(peer, std::mem::take(&mut pending))
                            .await
                    {
                        return false;
                    }
                    if !self.deliver(peer, d).await {
                        return false;
                    }
                }
                Item::Negotiate { verb, opt } => {
                    let (reply, activated) = {
                        let mut c = peer.com.lock();
                        let was = c.active();
                        let reply = c.neg.handle(verb, opt);
                        (reply, !was && c.active())
                    };
                    self.enqueue(peer, reply.into());
                    if activated {
                        self.on_activated(peer, role);
                    }
                }
                Item::Sub { opt, payload } if opt == tn::OPT_COM_PORT => {
                    match (role, tn::parse_com(&payload)) {
                        (Role::Server, Some((false, c))) => {
                            let activated = {
                                let mut com = peer.com.lock();
                                let was = com.active();
                                com.seen = true;
                                !was
                            };
                            if activated {
                                self.on_activated(peer, role);
                            }
                            pending.push(c);
                        }
                        (Role::Client, Some((true, c))) => {
                            if !self.client_reply(peer, c).await {
                                return false;
                            }
                        }
                        (_, other) => {
                            tracing::debug!(peer = %peer.addr, ?other, "RFC 2217: unexpected COM-PORT message ignored")
                        }
                    }
                }
                Item::Sub { opt, .. } => {
                    tracing::debug!(peer = %peer.addr, opt, "Telnet: sub-negotiation ignored")
                }
                Item::Command(_) => {}
            }
        }
        if !pending.is_empty() {
            return self.server_commands(peer, pending).await;
        }
        true
    }

    /// COM-PORT-OPTION was just agreed with `peer`.
    fn on_activated(&self, peer: &Peer, role: Role) {
        match role {
            Role::Server => {
                // Tell the client the current modem lines right away.
                let modem = *self.modem.lock();
                if let Some(m) = modem {
                    let mask = peer.com.lock().state.modem_mask;
                    let v = tn::modem_byte(m, None) & mask;
                    let msg = tn::com_port(tn::cmd::NOTIFY_MODEMSTATE + tn::cmd::SERVER, &[v]);
                    self.enqueue(peer, msg.into());
                }
            }
            Role::Client => {
                // Bring the remote port to the settings the program uses.
                let line = self.client_line.lock().clone();
                self.enqueue(peer, tn::client_line_commands(None, &line).into());
            }
        }
    }

    /// RFC 2217 server: applies a batch of client commands to the device.
    async fn server_commands(&self, peer: &Peer, cmds: Vec<ComCmd>) -> bool {
        let Some(dev) = self.device.get().cloned() else {
            return true;
        };
        let addr = peer.addr.clone();
        let mut state = peer.com.lock().state.clone();
        let res = tokio::task::spawn_blocking(move || {
            let mut dev = dev;
            let out = tn::handle_server_commands(&mut dev, &mut state, &addr, &cmds);
            (out, state)
        })
        .await;
        let (out, state) = match res {
            Ok(x) => x,
            Err(e) => {
                tracing::error!("RFC 2217 command task failed: {e}");
                return true;
            }
        };
        peer.com.lock().state = state;
        self.enqueue(peer, out.reply.into());
        for n in out.notices {
            tracing::info!(peer = %peer.addr, "{n}");
            if !self.emit(TransportEvent::Notice(n)).await {
                return false;
            }
        }
        if let Some(cfg) = out.line_changed {
            return self.emit(TransportEvent::DeviceSettings(cfg)).await;
        }
        true
    }

    /// RFC 2217 client: a message from the server.
    async fn client_reply(&self, peer: &Peer, c: ComCmd) -> bool {
        match c {
            ComCmd::NotifyModemState(v) => {
                return self
                    .emit(TransportEvent::Signals(tn::modem_signals(v)))
                    .await;
            }
            ComCmd::Signature(text) if text.is_empty() => {
                let msg = tn::com_port(tn::cmd::SIGNATURE, &tn::signature());
                self.enqueue(peer, msg.into());
            }
            other => tracing::trace!(peer = %peer.addr, ?other, "RFC 2217 server reply"),
        }
        true
    }

    /// RFC 2217 server: the device's modem lines changed (serial reader thread).
    fn on_modem(&self, now: ModemSignals) {
        let prev = self.modem.lock().replace(now);
        for p in self.peers() {
            let (active, mask) = {
                let c = p.com.lock();
                (c.active(), c.state.modem_mask)
            };
            if active {
                let v = tn::modem_byte(now, prev) & mask;
                let msg = tn::com_port(tn::cmd::NOTIFY_MODEMSTATE + tn::cmd::SERVER, &[v]);
                self.enqueue(&p, msg.into());
            }
        }
    }

    /// RFC 2217 client: the program changed the line settings. Sends the changed
    /// fields and returns a notice; None = nothing changed.
    #[cfg_attr(not(unix), allow(dead_code))] // PTY mirror (unix)
    fn client_set_line(&self, new: SerialConfig) -> Option<String> {
        let old = {
            let mut cur = self.client_line.lock();
            if *cur == new {
                return None;
            }
            std::mem::replace(&mut *cur, new.clone())
        };
        let sent = self.send_com(&tn::client_line_commands(Some(&old), &new));
        let what = describe_line(&new);
        Some(if sent > 0 {
            format!("{} set {what} — sent to {}", self.local_name, self.label)
        } else {
            format!(
                "{} set {what} — will be sent to {} once connected",
                self.local_name, self.label
            )
        })
    }

    /// Runs one connection until it ends. Registers nothing (see `register`); the
    /// caller unregisters and reports.
    async fn serve(
        &self,
        peer: &Peer,
        stream: TcpStream,
        mut rx: mpsc::UnboundedReceiver<Arc<[u8]>>,
        mut stop: watch::Receiver<bool>,
    ) -> PeerEnd {
        if let Err(e) = stream.set_nodelay(true) {
            tracing::debug!(peer = %peer.addr, "cannot set TCP_NODELAY: {e}");
        }
        let (mut rd, mut wr) = stream.into_split();
        let mut cancel = peer.cancel.subscribe();
        let writer = async {
            while let Some(buf) = rx.recv().await {
                // FLOWCONTROL-SUSPEND: hold data until the client resumes.
                while peer.com.lock().state.suspended {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                if let Err(e) = wr.write_all(&buf).await {
                    let mut err = net_error(e, &format!("write to {}", peer.addr));
                    if err.code == ErrorCode::Io {
                        err.code = ErrorCode::Disconnected;
                    }
                    return err;
                }
                peer.queued.fetch_sub(buf.len(), Ordering::AcqRel);
            }
            Error::new(ErrorCode::Disconnected, "connection closed")
        };
        let reader = async {
            let mut buf = vec![0u8; READ_BUF];
            let mut parser = tn::Parser::new();
            loop {
                match rd.read(&mut buf).await {
                    Ok(0) => {
                        return PeerEnd::Lost(Error::new(
                            ErrorCode::Disconnected,
                            format!("{} closed the connection", peer.addr),
                        ))
                    }
                    Ok(n) => {
                        if !self.incoming(peer, &mut parser, &buf[..n]).await {
                            return PeerEnd::Cancelled;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(e) => {
                        let mut err = net_error(e, &format!("connection to {} lost", peer.addr));
                        if err.code == ErrorCode::Io {
                            err.code = ErrorCode::Disconnected;
                        }
                        return PeerEnd::Lost(err);
                    }
                }
            }
        };
        let end = tokio::select! {
            _ = stopped(&mut stop) => PeerEnd::Cancelled,
            _ = stopped(&mut cancel) => {
                if peer.lagged.load(Ordering::Acquire) {
                    PeerEnd::Lagged
                } else {
                    PeerEnd::Cancelled
                }
            }
            e = writer => PeerEnd::Lost(e),
            end = reader => end,
        };
        let _ = wr.shutdown().await;
        end
    }

    /// Registers, serves and unregisters one connection, reporting it as a peer.
    async fn run_peer(
        self: Arc<Self>,
        stream: TcpStream,
        peer: Arc<Peer>,
        rx: mpsc::UnboundedReceiver<Arc<[u8]>>,
        stop: watch::Receiver<bool>,
    ) -> PeerEnd {
        tracing::info!(peer = %peer.addr, via = %self.label, "share: network peer connected");
        if !self
            .emit(TransportEvent::PeerConnected(peer.addr.clone()))
            .await
        {
            self.unregister(&peer);
            return PeerEnd::Cancelled;
        }
        if self.role.is_some() {
            let init = peer.com.lock().neg.initial();
            self.enqueue(&peer, init.into());
        }
        let end = self.serve(&peer, stream, rx, stop).await;
        self.unregister(&peer);
        if matches!(end, PeerEnd::Lagged) {
            let _ = self
                .emit(TransportEvent::Notice(format!(
                    "{} is not reading fast enough (more than {} KB behind); disconnected it",
                    peer.addr,
                    MAX_PEER_BACKLOG / 1024
                )))
                .await;
        }
        tracing::info!(peer = %peer.addr, "share: network peer disconnected");
        let _ = self
            .emit(TransportEvent::PeerDisconnected(peer.addr.clone()))
            .await;
        end
    }
}

/// Resolves once the flag is true (or its sender is gone). The watch guard is
/// released before returning, so the future stays `Send`.
async fn stopped(rx: &mut watch::Receiver<bool>) {
    let _ = rx.wait_for(|s| *s).await;
}

/// Server mode: accepts up to `max` clients.
async fn accept_loop(
    net: Arc<Net>,
    listener: TcpListener,
    max: usize,
    mut stop: watch::Receiver<bool>,
) {
    let mut tasks: JoinSet<PeerEnd> = JoinSet::new();
    let peer_stop = stop.clone();
    loop {
        tokio::select! {
            _ = stopped(&mut stop) => break,
            Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
            accepted = listener.accept() => {
                let (stream, addr) = match accepted {
                    Ok(x) => x,
                    Err(e) => {
                        tracing::warn!("share: accept failed: {e}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                };
                let addr = addr.to_string();
                if net.peers.lock().len() >= max {
                    tracing::warn!(peer = %addr, "share: rejecting client, limit of {max} reached");
                    drop(stream);
                    let err = Error::new(
                        ErrorCode::Other,
                        format!("rejected client {addr}: already {max} client(s) connected"),
                    );
                    if !net.emit(TransportEvent::Error(err)).await {
                        break;
                    }
                    continue;
                }
                let (peer, rx) = net.register(addr);
                tasks.spawn(net.clone().run_peer(stream, peer, rx, peer_stop.clone()));
            }
        }
    }
    // The peers see `stop` too; wait for them to report their disconnection.
    while tasks.join_next().await.is_some() {}
}

/// Client mode: keeps one connection to `host:port` up.
async fn client_loop(
    net: Arc<Net>,
    host: String,
    port: u16,
    interval: Duration,
    mut stop: watch::Receiver<bool>,
) {
    let label = net.label.clone();
    let mut reported = false;
    loop {
        let attempt = tokio::select! {
            _ = stopped(&mut stop) => return,
            r = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host.as_str(), port))) => r,
        };
        let failure = match attempt {
            Ok(Ok(stream)) => {
                reported = false;
                tracing::info!(target = %label, "share: connected");
                let ok = net
                    .emit(TransportEvent::State {
                        state: SessionState::Connected,
                        message: Some(format!("connected to {label}")),
                    })
                    .await;
                if !ok {
                    return;
                }
                let (peer, rx) = net.register(label.clone());
                match net.clone().run_peer(stream, peer, rx, stop.clone()).await {
                    PeerEnd::Cancelled => return,
                    PeerEnd::Lost(e) => e,
                    PeerEnd::Lagged => Error::new(
                        ErrorCode::Disconnected,
                        format!("{label} is not reading fast enough"),
                    ),
                }
            }
            Ok(Err(e)) => net_error(e, &format!("connect to {label}")),
            Err(_) => Error::new(
                ErrorCode::Timeout,
                format!(
                    "connect to {label} timed out after {} ms",
                    CONNECT_TIMEOUT.as_millis()
                ),
            ),
        };
        if *stop.borrow() {
            return;
        }
        if !reported {
            reported = true;
            if !net.emit(TransportEvent::Error(failure.clone())).await {
                return;
            }
        } else {
            tracing::debug!(target = %label, "share: reconnect failed: {}", failure.message);
        }
        let ev = TransportEvent::State {
            state: SessionState::Reconnecting,
            message: Some(format!(
                "{}; retrying in {} ms",
                failure.message,
                interval.as_millis()
            )),
        };
        if !net.emit(ev).await {
            return;
        }
        tokio::select! {
            _ = stopped(&mut stop) => return,
            _ = tokio::time::sleep(interval) => {}
        }
    }
}

/// Network side configuration resolved at open time.
enum NetPlan {
    Server {
        listener: TcpListener,
        max: usize,
        port: u16,
    },
    Client {
        host: String,
        port: u16,
        interval: Duration,
    },
}

impl NetPlan {
    /// Binds the listener now so "address in use" is returned by `open`.
    async fn prepare(net: &ShareNet) -> Result<(Self, String)> {
        match net {
            ShareNet::TcpServer {
                bind,
                port,
                max_clients,
            } => {
                let host = bind_host(bind).to_string();
                let listener = TcpListener::bind((host.as_str(), *port))
                    .await
                    .map_err(|e| net_error(e, &format!("listen on {host}:{port}")))?;
                let local = listener
                    .local_addr()
                    .map_err(|e| net_error(e, "read listening address"))?;
                Ok((
                    NetPlan::Server {
                        listener,
                        max: (*max_clients).max(1) as usize,
                        port: local.port(),
                    },
                    local.to_string(),
                ))
            }
            ShareNet::TcpClient {
                host,
                port,
                reconnect_interval_ms,
            } => {
                let host = host.trim().to_string();
                let label = format!("{host}:{port}");
                Ok((
                    NetPlan::Client {
                        host,
                        port: *port,
                        interval: Duration::from_millis(*reconnect_interval_ms).max(MIN_RECONNECT),
                    },
                    label,
                ))
            }
        }
    }

    fn local_port(&self) -> Option<u16> {
        match self {
            NetPlan::Server { port, .. } => Some(*port),
            NetPlan::Client { .. } => None,
        }
    }

    fn is_client(&self) -> bool {
        matches!(self, NetPlan::Client { .. })
    }

    fn spawn(self, net: Arc<Net>, stop: watch::Receiver<bool>) -> JoinHandle<()> {
        match self {
            NetPlan::Server { listener, max, .. } => {
                tokio::spawn(accept_loop(net, listener, max, stop))
            }
            NetPlan::Client {
                host,
                port,
                interval,
            } => tokio::spawn(client_loop(net, host, port, interval, stop)),
        }
    }
}

/// Network → local side, on its own thread (writes may block).
fn spawn_local_writer(
    name: String,
    mut rx: mpsc::Receiver<Vec<u8>>,
    mut sink: impl FnMut(&[u8]) + Send + 'static,
) -> Result<oneshot::Receiver<()>> {
    let (done_tx, done_rx) = oneshot::channel::<()>();
    std::thread::Builder::new()
        .name(name)
        .spawn(move || {
            let _done = done_tx;
            while let Some(data) = rx.blocking_recv() {
                sink(&data);
            }
        })
        .map_err(|e| Error::other(format!("cannot start share writer thread: {e}")))?;
    Ok(done_rx)
}

// ───────────────────────────── transport ─────────────────────────────

enum Local {
    /// SerialShare: the shared device. VirtualShare on Windows: the com0com end.
    Serial(SerialTransport),
    #[cfg(unix)]
    Pty(Arc<Pty>),
}

pub(crate) struct ShareTransport {
    local_name: String,
    local: Local,
    net: Arc<Net>,
    /// VirtualShare: DTR/RTS/break go to the remote (RFC 2217) instead of a device.
    is_virtual: bool,
    stop: Arc<AtomicBool>,
    net_stop: watch::Sender<bool>,
    net_task: Mutex<Option<JoinHandle<()>>>,
    merge: Mutex<Option<JoinHandle<()>>>,
    done: Mutex<Vec<oneshot::Receiver<()>>>,
    local_port: Option<u16>,
    virtual_port: Option<String>,
    #[cfg(unix)]
    link: Mutex<Option<OwnedLink>>,
}

impl ShareTransport {
    /// COM → network.
    pub async fn open_serial(cfg: SerialShareConfig, events: EventTx) -> Result<Self> {
        let local_name = cfg.local_name.trim().to_string();
        let role = cfg.rfc2217.then_some(Role::Server);
        let (plan, label) = NetPlan::prepare(&cfg.net).await?;
        let (dev_tx, dev_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let (net_tx, net_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let (local_tx, local_rx) = mpsc::channel(LOCAL_QUEUE);
        let net = Net::new(
            role,
            local_name.clone(),
            label.clone(),
            net_tx,
            local_tx,
            cfg.device.clone(),
        );

        let forward: Forward = {
            let net = net.clone();
            Arc::new(move |data: &[u8]| net.broadcast(data))
        };
        let signals = if cfg.rfc2217 {
            let net = net.clone();
            let dev_events = dev_tx.clone();
            SignalSink::Call(Arc::new(move |s: ModemSignals| {
                let _ = dev_events.blocking_send(TransportEvent::Signals(s));
                net.on_modem(s);
            }))
        } else {
            SignalSink::Events
        };
        let device = SerialTransport::open_with(
            cfg.device.clone(),
            dev_tx,
            SerialOptions {
                peer: Some(local_name.clone()),
                forward: Some(forward),
                signals,
            },
        )
        .await?;
        let handle = device.handle();
        if cfg.rfc2217 {
            let _ = net.device.set(DeviceCom {
                handle: handle.clone(),
                brk: Arc::new(AtomicBool::new(false)),
                modem: net.modem.clone(),
            });
        }
        let writer = {
            let handle = handle.clone();
            spawn_local_writer(
                format!("portlab-share-tx {}", cfg.device.port),
                local_rx,
                move |data| {
                    if let Err(e) = handle.write_all(data) {
                        tracing::debug!(port = %handle.port_name(), "share: network → device forward failed: {e}");
                    }
                },
            )
        };
        let writer = match writer {
            Ok(w) => w,
            Err(e) => {
                device.shutdown().await;
                return Err(e);
            }
        };
        let local_port = plan.local_port();
        let client_mode = plan.is_client();
        let (net_stop, stop_rx) = watch::channel(false);
        let net_task = plan.spawn(net.clone(), stop_rx);
        let merge = spawn_merge_from(
            SideEvents {
                name: local_name.clone(),
                rx: dev_rx,
            },
            SideEvents {
                name: NET_SIDE.into(),
                rx: net_rx,
            },
            events,
            "capturing",
            [None, client_mode.then(|| format!("connecting to {label}"))],
        );
        tracing::info!(device = %cfg.device.port, net = %label, rfc2217 = cfg.rfc2217, "serial share opened");
        Ok(Self {
            local_name,
            local: Local::Serial(device),
            net,
            is_virtual: false,
            stop: Arc::new(AtomicBool::new(false)),
            net_stop,
            net_task: Mutex::new(Some(net_task)),
            merge: Mutex::new(Some(merge)),
            done: Mutex::new(vec![writer]),
            local_port,
            virtual_port: None,
            #[cfg(unix)]
            link: Mutex::new(None),
        })
    }

    /// Network → virtual COM.
    pub async fn open_virtual(cfg: VirtualShareConfig, events: EventTx) -> Result<Self> {
        #[cfg(unix)]
        {
            Self::open_pty(cfg, events).await
        }
        #[cfg(not(unix))]
        {
            let vp = cfg
                .virtual_port
                .clone()
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| Error::invalid_config(SHARE_COM0COM_HINT))?;
            Self::open_partner(cfg, vp.trim().to_string(), events).await
        }
    }

    /// Actual listening port (server mode).
    pub fn local_port(&self) -> Option<u16> {
        self.local_port
    }

    /// The virtual port programs open (VirtualShare).
    pub fn virtual_port(&self) -> Option<&str> {
        self.virtual_port.as_deref()
    }

    #[cfg(unix)]
    async fn open_pty(cfg: VirtualShareConfig, events: EventTx) -> Result<Self> {
        let explicit = cfg
            .virtual_port
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        if let Some(p) = &explicit {
            check_link_path(p)?;
        }
        let local_name = cfg.local_name.trim().to_string();
        let role = cfg.rfc2217.then_some(Role::Client);
        let (plan, label) = NetPlan::prepare(&cfg.net).await?;
        // The default path names the actual listening port (port 0 = any).
        let link_path = match explicit {
            Some(p) => p,
            None => {
                let mut net = cfg.net.clone();
                if let (ShareNet::TcpServer { port, .. }, Some(actual)) =
                    (&mut net, plan.local_port())
                {
                    *port = actual;
                }
                let p = PathBuf::from(default_share_virtual_port(&net));
                check_link_path(&p)?;
                p
            }
        };
        let pty = Arc::new(Pty::open(&cfg.line).map_err(|e| {
            let mut err = Error::from(e);
            err.message = format!("cannot create the virtual port: {}", err.message);
            err
        })?);
        let link = OwnedLink::create(&link_path, &pty.path)?;
        let link_display = link_path.display().to_string();

        let (dev_tx, dev_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let (net_tx, net_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let (local_tx, local_rx) = mpsc::channel(LOCAL_QUEUE);
        let net = Net::new(
            role,
            local_name.clone(),
            label.clone(),
            net_tx,
            local_tx,
            cfg.line.clone(),
        );

        // Network → program.
        let writer = {
            let pty = pty.clone();
            let net = net.clone();
            let link = link_display.clone();
            let mut last_warning: Option<Instant> = None;
            spawn_local_writer(
                format!("portlab-share-tx {link_display}"),
                local_rx,
                move |data| {
                    if let Err((written, _)) = pty.write_all(data, FORWARD_STALL) {
                        // The program is not reading (or has not opened the port): drop
                        // what it never read, as a real line would, and keep going.
                        pty.discard_unread();
                        let _ = pty.write_all(&data[written..], Duration::from_millis(20));
                        if last_warning.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
                            last_warning = Some(Instant::now());
                            net.emit_blocking(TransportEvent::Notice(format!(
                                "{} is not reading {link}; unread data from the network was discarded",
                                net.local_name
                            )));
                        }
                    }
                },
            )?
        };

        // Program → network (+ line-settings mirror for RFC 2217).
        let stop = Arc::new(AtomicBool::new(false));
        let (done_tx, done_rx) = oneshot::channel();
        let ctx = ProgramLoop {
            pty: pty.clone(),
            net: net.clone(),
            events: dev_tx,
            mirror: cfg.rfc2217,
            stop: stop.clone(),
        };
        std::thread::Builder::new()
            .name(format!("portlab-share-rx {link_display}"))
            .spawn(move || ctx.run(done_tx))
            .map_err(|e| Error::other(format!("cannot start share thread: {e}")))?;

        let local_port = plan.local_port();
        let client_mode = plan.is_client();
        let (net_stop, stop_rx) = watch::channel(false);
        let net_task = plan.spawn(net.clone(), stop_rx);
        let merge = spawn_merge_from(
            SideEvents {
                name: local_name.clone(),
                rx: dev_rx,
            },
            SideEvents {
                name: NET_SIDE.into(),
                rx: net_rx,
            },
            events,
            "open",
            [None, client_mode.then(|| format!("connecting to {label}"))],
        );
        tracing::info!(virtual_port = %link_display, pty = %pty.path, net = %label, rfc2217 = cfg.rfc2217, "virtual share opened");
        Ok(Self {
            local_name,
            local: Local::Pty(pty),
            net,
            is_virtual: true,
            stop,
            net_stop,
            net_task: Mutex::new(Some(net_task)),
            merge: Mutex::new(Some(merge)),
            done: Mutex::new(vec![writer, done_rx]),
            local_port,
            virtual_port: Some(link_display),
            link: Mutex::new(Some(link)),
        })
    }

    /// Program side = PortLab's end of a com0com pair, opened as a serial port.
    #[cfg_attr(unix, allow(dead_code))] // used on Windows; unit-tested on unix
    async fn open_partner(
        cfg: VirtualShareConfig,
        virtual_port: String,
        events: EventTx,
    ) -> Result<Self> {
        let local_name = cfg.local_name.trim().to_string();
        let role = cfg.rfc2217.then_some(Role::Client);
        let (plan, label) = NetPlan::prepare(&cfg.net).await?;
        let (dev_tx, dev_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let (net_tx, net_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let (local_tx, local_rx) = mpsc::channel(LOCAL_QUEUE);
        let net = Net::new(
            role,
            local_name.clone(),
            label.clone(),
            net_tx,
            local_tx,
            cfg.line.clone(),
        );
        let forward: Forward = {
            let net = net.clone();
            Arc::new(move |data: &[u8]| net.broadcast(data))
        };
        let signals = if cfg.rfc2217 {
            SignalSink::Call(partner_line_mirror(net.clone()))
        } else {
            SignalSink::Off
        };
        let port_cfg = SerialConfig {
            port: virtual_port.clone(),
            dtr: None,
            rts: None,
            ..cfg.line.clone()
        };
        let partner = SerialTransport::open_with(
            port_cfg,
            dev_tx,
            SerialOptions {
                peer: Some(local_name.clone()),
                forward: Some(forward),
                signals,
            },
        )
        .await
        .map_err(|mut e| {
            e.message = format!("virtual port {virtual_port}: {}", e.message);
            e
        })?;
        let handle = partner.handle();
        let writer = spawn_local_writer(
            format!("portlab-share-tx {virtual_port}"),
            local_rx,
            move |data| {
                if let Err(e) = handle.write_all(data) {
                    tracing::debug!("share: network → program forward failed: {e}");
                }
            },
        );
        let writer = match writer {
            Ok(w) => w,
            Err(e) => {
                partner.shutdown().await;
                return Err(e);
            }
        };
        let local_port = plan.local_port();
        let client_mode = plan.is_client();
        let (net_stop, stop_rx) = watch::channel(false);
        let net_task = plan.spawn(net.clone(), stop_rx);
        let merge = spawn_merge_from(
            SideEvents {
                name: local_name.clone(),
                rx: dev_rx,
            },
            SideEvents {
                name: NET_SIDE.into(),
                rx: net_rx,
            },
            events,
            "open",
            [None, client_mode.then(|| format!("connecting to {label}"))],
        );
        tracing::info!(%virtual_port, net = %label, "virtual share opened (serial pair)");
        Ok(Self {
            local_name,
            local: Local::Serial(partner),
            net,
            is_virtual: true,
            stop: Arc::new(AtomicBool::new(false)),
            net_stop,
            net_task: Mutex::new(Some(net_task)),
            merge: Mutex::new(Some(merge)),
            done: Mutex::new(vec![writer]),
            local_port,
            virtual_port: Some(virtual_port),
            #[cfg(unix)]
            link: Mutex::new(None),
        })
    }

    /// Injects `data`: `local_name` → the device / program; a peer address → that
    /// peer; `Target::All` → every network peer.
    pub async fn write(&self, data: Vec<u8>, target: &Target) -> Result<WriteOk> {
        let peer = match target {
            Target::All => None,
            Target::Peer { addr } => {
                let a = addr.trim();
                if a.eq_ignore_ascii_case(&self.local_name) {
                    return self.write_local(data).await;
                }
                Some(self.net.find(a).ok_or_else(|| {
                    Error::new(
                        ErrorCode::Disconnected,
                        format!(
                            "\"{a}\" is not connected: send to \"{}\" or to a connected network peer",
                            self.local_name
                        ),
                    )
                })?)
            }
        };
        let n = data.len();
        let bytes = self.net.encode(&data);
        match peer {
            Some(p) => {
                self.net.enqueue(&p, bytes);
                Ok(WriteOk {
                    bytes: n,
                    peer: Some(p.addr.clone()),
                })
            }
            None => {
                let peers = self.net.peers();
                if peers.is_empty() {
                    return Err(Error::new(
                        ErrorCode::Disconnected,
                        format!("no network peer is connected ({})", self.net.label),
                    ));
                }
                for p in &peers {
                    self.net.enqueue(p, bytes.clone());
                }
                Ok(WriteOk {
                    bytes: n,
                    peer: None,
                })
            }
        }
    }

    async fn write_local(&self, data: Vec<u8>) -> Result<WriteOk> {
        let bytes = match &self.local {
            Local::Serial(t) => t.write(data).await?.bytes,
            #[cfg(unix)]
            Local::Pty(pty) => {
                let pty = pty.clone();
                let n = data.len();
                let name = self.local_name.clone();
                tokio::task::spawn_blocking(move || {
                    pty.write_all(&data, INJECT_STALL).map_err(|(_, e)| {
                        if e.kind() == std::io::ErrorKind::TimedOut {
                            Error::new(
                                ErrorCode::Timeout,
                                format!("{name} is not reading the virtual port"),
                            )
                        } else {
                            Error::from(e)
                        }
                    })
                })
                .await
                .map_err(|e| Error::other(format!("write task failed: {e}")))??;
                n
            }
        };
        Ok(WriteOk {
            bytes,
            peer: Some(self.local_name.clone()),
        })
    }

    fn remote_control(&self, bytes: Vec<u8>) -> Result<()> {
        if self.net.role != Some(Role::Client) {
            return Err(Error::invalid_config(
                "DTR/RTS and break of a virtual port reach the remote device only with RFC 2217",
            ));
        }
        if self.net.send_com(&bytes) == 0 {
            return Err(Error::new(
                ErrorCode::Disconnected,
                format!(
                    "{} has not accepted RFC 2217 (not connected?)",
                    self.net.label
                ),
            ));
        }
        Ok(())
    }

    /// SerialShare: the device's DTR/RTS. VirtualShare + RFC 2217: the remote's.
    pub async fn set_signals(&self, dtr: Option<bool>, rts: Option<bool>) -> Result<()> {
        if self.is_virtual {
            let mut bytes = Vec::new();
            if let Some(on) = dtr {
                bytes.extend(tn::set_control(if on {
                    tn::control::DTR_ON
                } else {
                    tn::control::DTR_OFF
                }));
            }
            if let Some(on) = rts {
                bytes.extend(tn::set_control(if on {
                    tn::control::RTS_ON
                } else {
                    tn::control::RTS_OFF
                }));
            }
            return self.remote_control(bytes);
        }
        match &self.local {
            Local::Serial(t) => t.set_signals(dtr, rts).await,
            #[cfg(unix)]
            Local::Pty(_) => Err(Error::invalid_config("no modem lines on this side")),
        }
    }

    pub async fn send_break(&self, duration: Duration) -> Result<()> {
        if self.is_virtual {
            self.remote_control(tn::set_control(tn::control::BREAK_ON))?;
            tokio::time::sleep(duration.min(Duration::from_secs(10))).await;
            return self.remote_control(tn::set_control(tn::control::BREAK_OFF));
        }
        match &self.local {
            Local::Serial(t) => t.send_break(duration).await,
            #[cfg(unix)]
            Local::Pty(_) => Err(Error::invalid_config("no break on this side")),
        }
    }

    pub async fn shutdown(&self) {
        self.stop.store(true, Ordering::Release);
        self.net_stop.send_replace(true);
        let task = self.net_task.lock().take();
        if let Some(task) = task {
            join_task(task, "share network").await;
        }
        match &self.local {
            Local::Serial(t) => t.shutdown().await,
            #[cfg(unix)]
            Local::Pty(_) => {} // the program-side thread stops on `stop`
        }
        // Let the local writer thread finish.
        self.net.to_local.lock().take();
        let done: Vec<_> = std::mem::take(&mut *self.done.lock());
        for rx in done {
            if tokio::time::timeout(Duration::from_secs(3), rx)
                .await
                .is_err()
            {
                tracing::warn!(net = %self.net.label, "share thread did not stop in time");
            }
        }
        self.net.events.lock().take();
        let merge = self.merge.lock().take();
        if let Some(task) = merge {
            join_task(task, "share merge").await;
        }
        #[cfg(unix)]
        self.link.lock().take();
        tracing::info!(net = %self.net.label, "share closed");
    }
}

impl Drop for ShareTransport {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.net_stop.send_replace(true);
    }
}

/// com0com + RFC 2217: the program's DTR/RTS (our DSR/CTS) are sent to the remote.
#[cfg_attr(unix, allow(dead_code))]
fn partner_line_mirror(net: Arc<Net>) -> Arc<dyn Fn(ModemSignals) + Send + Sync> {
    let last: Mutex<Option<ModemSignals>> = Mutex::new(None);
    Arc::new(move |s: ModemSignals| {
        let Some(prev) = last.lock().replace(s) else {
            return;
        };
        let mut bytes = Vec::new();
        let mut what = Vec::new();
        if s.dsr != prev.dsr {
            bytes.extend(tn::set_control(if s.dsr {
                tn::control::DTR_ON
            } else {
                tn::control::DTR_OFF
            }));
            what.push(format!("DTR {}", if s.dsr { "on" } else { "off" }));
        }
        if s.cts != prev.cts {
            bytes.extend(tn::set_control(if s.cts {
                tn::control::RTS_ON
            } else {
                tn::control::RTS_OFF
            }));
            what.push(format!("RTS {}", if s.cts { "on" } else { "off" }));
        }
        if bytes.is_empty() {
            return;
        }
        let sent = net.send_com(&bytes);
        let msg = format!(
            "{} set {} — {} {}",
            net.local_name,
            what.join(", "),
            if sent > 0 {
                "sent to"
            } else {
                "not sent: not connected to"
            },
            net.label
        );
        net.emit_blocking(TransportEvent::Notice(msg));
    })
}

// ───────────────────────────── unix: program-side thread ─────────────────────────────

/// Reads what the program writes to the virtual port, forwards it to the network,
/// reports it, and (RFC 2217) follows the program's line settings.
#[cfg(unix)]
struct ProgramLoop {
    pty: Arc<Pty>,
    net: Arc<Net>,
    events: EventTx,
    mirror: bool,
    stop: Arc<AtomicBool>,
}

#[cfg(unix)]
impl ProgramLoop {
    fn run(self, _done: oneshot::Sender<()>) {
        let mut buf = vec![0u8; READ_BUF];
        let mut last = self.pty.line_settings().ok();
        let mut next_mirror = Instant::now() + MIRROR_POLL;
        while !self.stop.load(Ordering::Acquire) {
            match self.pty.wait_readable(READ_POLL) {
                Ok(true) => match self.pty.read(&mut buf) {
                    Ok(0) => std::thread::sleep(READ_POLL),
                    Ok(n) => {
                        let ts = now_us();
                        self.net.broadcast(&buf[..n]);
                        let ev = TransportEvent::Data {
                            peer: Some(self.net.local_name.clone()),
                            data: buf[..n].to_vec(),
                            ts,
                            boundary: false,
                        };
                        if self.events.blocking_send(ev).is_err() {
                            break;
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                        ) => {}
                    Err(e) => {
                        tracing::debug!("share: virtual port read failed: {e}");
                        std::thread::sleep(READ_POLL);
                    }
                },
                Ok(false) => {}
                Err(e) => {
                    tracing::debug!("share: poll failed: {e}");
                    std::thread::sleep(READ_POLL);
                }
            }
            if self.mirror && Instant::now() >= next_mirror {
                next_mirror = Instant::now() + MIRROR_POLL;
                if let Ok(now) = self.pty.line_settings() {
                    match last {
                        None => last = Some(now),
                        Some(prev) if prev != now => {
                            last = Some(now);
                            if !self.follow(prev, now) {
                                break;
                            }
                        }
                        Some(_) => {}
                    }
                }
            }
        }
    }

    /// Sends what the program changed (`prev` → `s`) to the remote. Only changed
    /// fields count: Linux normalises PTY data bits / parity, and those normalised
    /// values must never overwrite the configured ones. False = session gone.
    fn follow(&self, prev: LineSettings, s: LineSettings) -> bool {
        let current = self.net.client_line.lock().clone();
        let mut wanted = current.clone();
        if s.baud != prev.baud || s.raw_speed != prev.raw_speed {
            match s.baud {
                Some(0) => {}
                Some(b) => wanted.baud = b,
                None => {
                    return self.notice(format!(
                        "{} set a baud rate PortLab cannot read (speed code {}) — not sent",
                        self.net.local_name, s.raw_speed
                    ));
                }
            }
        }
        if s.data_bits != prev.data_bits {
            wanted.data_bits = s.data_bits;
        }
        if s.parity != prev.parity {
            wanted.parity = s.parity;
        }
        if s.stop_bits != prev.stop_bits {
            wanted.stop_bits = s.stop_bits;
        }
        if s.flow != prev.flow {
            wanted.flow = s.flow;
        }
        match self.net.client_set_line(wanted.clone()) {
            None => true,
            Some(msg) => {
                tracing::info!("{msg}");
                self.notice(msg)
                    && self
                        .events
                        .blocking_send(TransportEvent::DeviceSettings(wanted))
                        .is_ok()
            }
        }
    }

    fn notice(&self, msg: String) -> bool {
        self.events
            .blocking_send(TransportEvent::Notice(msg))
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::types::{FlowControl, Parity};

    #[test]
    fn reserved_local_names() {
        for n in [
            "all",
            "ALL",
            " @local ",
            "10.0.0.1:5000",
            "[::1]:23",
            "host:1",
        ] {
            assert!(reserved_local_name(n), "{n}");
        }
        for n in ["Device", "Program", "PLC:main", "a:", "Device 2"] {
            assert!(!reserved_local_name(n), "{n}");
        }
    }

    #[test]
    fn default_virtual_paths() {
        let c = ShareNet::TcpClient {
            host: "10.0.0.5".into(),
            port: 4001,
            reconnect_interval_ms: 2000,
        };
        assert_eq!(
            default_share_virtual_port(&c),
            "/tmp/portlab-net-10.0.0.5-4001"
        );
        let c = ShareNet::TcpClient {
            host: " dev server/1 ".into(),
            port: 23,
            reconnect_interval_ms: 2000,
        };
        assert_eq!(
            default_share_virtual_port(&c),
            "/tmp/portlab-net-dev_server_1-23"
        );
        let c = ShareNet::TcpClient {
            host: "fe80::1".into(),
            port: 23,
            reconnect_interval_ms: 2000,
        };
        assert_eq!(default_share_virtual_port(&c), "/tmp/portlab-net-fe80_1-23");
        let c = ShareNet::TcpClient {
            host: "[::1]".into(),
            port: 23,
            reconnect_interval_ms: 2000,
        };
        assert_eq!(default_share_virtual_port(&c), "/tmp/portlab-net-1-23");
        let s = ShareNet::TcpServer {
            bind: "0.0.0.0".into(),
            port: 7000,
            max_clients: 8,
        };
        assert_eq!(default_share_virtual_port(&s), "/tmp/portlab-net-7000");
    }

    /// The com0com (Windows) variant, exercised with a PTY as the partner port.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn partner_variant_forwards_both_ways() {
        let line = SerialConfig {
            port: String::new(),
            baud: 115_200,
            data_bits: 8,
            parity: Parity::None,
            stop_bits: 1,
            flow: FlowControl::None,
            dtr: None,
            rts: None,
        };
        let partner = Pty::open(&line).unwrap();
        let (tx, mut rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let cfg = VirtualShareConfig {
            virtual_port: Some(partner.path.clone()),
            line,
            net: ShareNet::TcpServer {
                bind: "127.0.0.1".into(),
                port: 0,
                max_clients: 2,
            },
            rfc2217: false,
            local_name: "Program".into(),
        };
        let share = ShareTransport::open_partner(cfg, partner.path.clone(), tx)
            .await
            .unwrap();
        let port = share.local_port().unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        // Wait until the server registered the client.
        loop {
            match tokio::time::timeout(Duration::from_secs(5), rx.recv()).await {
                Ok(Some(TransportEvent::PeerConnected(_))) => break,
                Ok(Some(_)) => {}
                other => panic!("no peer: {other:?}"),
            }
        }
        let read_pty = |p: &Pty, n: usize| {
            let mut out = Vec::new();
            let mut buf = [0u8; 256];
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while out.len() < n && std::time::Instant::now() < deadline {
                if p.wait_readable(Duration::from_millis(50)).unwrap() {
                    if let Ok(k) = p.read(&mut buf) {
                        out.extend_from_slice(&buf[..k]);
                    }
                }
            }
            out
        };
        // Program (partner master) → network.
        partner.write_all(b"ping", Duration::from_secs(1)).unwrap();
        let mut got = [0u8; 4];
        tokio::time::timeout(Duration::from_secs(5), client.read_exact(&mut got))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&got, b"ping");
        // Network → program.
        client.write_all(b"pong").await.unwrap();
        let p = tokio::task::spawn_blocking(move || {
            let r = read_pty(&partner, 4);
            (partner, r)
        })
        .await
        .unwrap();
        assert_eq!(p.1, b"pong");
        // Injection to the program side by name.
        let w = share
            .write(
                b"inj".to_vec(),
                &Target::Peer {
                    addr: "program".into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(w.peer.as_deref(), Some("Program"));
        let partner = p.0;
        let r = tokio::task::spawn_blocking(move || read_pty(&partner, 3))
            .await
            .unwrap();
        assert_eq!(r, b"inj");
        // DTR/RTS without RFC 2217 are refused on a virtual share.
        assert_eq!(
            share.set_signals(Some(true), None).await.unwrap_err().code,
            ErrorCode::InvalidConfig
        );
        share.shutdown().await;
    }
}
