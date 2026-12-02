//! Serial / TCP client / TCP server / UDP drivers and the serial monitor
//! (proxy / tap) transports. OWNER: agent "session".
//!
//! Internal to the core: only [`crate::session::SessionManager`] uses this module.
//!
//! # Design
//!
//! Every transport is opened with [`Transport::open`], which performs the part of
//! the setup that can fail because of the user's configuration (opening the serial
//! device, binding a socket, resolving a UDP remote) and returns those errors
//! directly. After that the transport runs on its own background task(s) / thread(s)
//! and reports everything that happens through an mpsc channel of
//! [`TransportEvent`]s, which the owning session drains on a single task.
//!
//! Writes and control operations are `async` methods on [`Transport`]; they resolve
//! once the bytes have been handed to the OS (or failed). [`Transport::shutdown`]
//! stops every task, releases the OS resource and waits until that has happened,
//! so a port can be reopened immediately afterwards.

mod proxy;
#[cfg(unix)]
mod pty;
mod rfc2217;
mod serial;
mod share;
mod sides;
mod tap;
mod tcp_client;
mod tcp_server;
mod udp;

pub use proxy::default_virtual_port;
pub use share::default_share_virtual_port;

use crate::error::{Error, Result};
use crate::types::{
    ErrorCode, ModemSignals, SerialConfig, SessionState, ShareNet, Target, Timestamp,
    TransportConfig,
};
use std::time::Duration;
use tokio::sync::mpsc;

/// Capacity of the transport → session event channel. Readers apply back-pressure
/// (they wait) when the session falls this many chunks behind; nothing is dropped.
pub(crate) const EVENT_CHANNEL_CAPACITY: usize = 1024;

/// How long [`Transport::shutdown`] waits for background tasks before giving up on them.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

/// Something that happened on a transport, in arrival order.
#[derive(Debug)]
pub(crate) enum TransportEvent {
    /// Bytes received. `peer` is `Some("ip:port")` for TCP server / UDP.
    /// `boundary` = these bytes end a message (UDP datagram): flush the framer after them.
    Data {
        peer: Option<String>,
        data: Vec<u8>,
        ts: Timestamp,
        boundary: bool,
    },
    /// Connection state changed (connected, reconnecting, permanent error).
    State {
        state: SessionState,
        message: Option<String>,
    },
    /// A non-fatal runtime error worth showing to the user.
    Error(Error),
    PeerConnected(String),
    PeerDisconnected(String),
    /// Serial modem input lines changed.
    Signals(ModemSignals),
    /// Something the user should know (monitor: line settings mirrored…).
    Notice(String),
    /// The local serial side now runs with these settings (serial proxy: mirrored
    /// from the program; serial share: set by an RFC 2217 client; virtual share: set
    /// by the program); the session updates its stored config.
    DeviceSettings(SerialConfig),
}

/// Sending half of the event channel handed to a transport.
pub(crate) type EventTx = mpsc::Sender<TransportEvent>;

/// Result of a successful write.
#[derive(Debug, Clone)]
pub(crate) struct WriteOk {
    /// Bytes written (always the full payload on success).
    pub bytes: usize,
    /// Peer label for the TX frame (`None` = the device / all clients).
    pub peer: Option<String>,
}

/// What [`Transport::open`] learned that the session should know about.
#[derive(Debug, Clone)]
pub(crate) struct OpenInfo {
    /// State right after `open` returned.
    pub initial_state: SessionState,
    /// Actual local port for sockets bound to port 0 (TCP server / UDP).
    pub local_port: Option<u16>,
    /// Serial proxy / virtual share: the virtual port the program must open.
    pub virtual_port: Option<String>,
    /// Fixed peers (monitor side names), shown in `SessionInfo.peers`.
    pub peers: Vec<String>,
}

impl OpenInfo {
    fn new(initial_state: SessionState) -> Self {
        Self {
            initial_state,
            local_port: None,
            virtual_port: None,
            peers: Vec::new(),
        }
    }
}

enum Inner {
    Serial(serial::SerialTransport),
    TcpClient(tcp_client::TcpClientTransport),
    TcpServer(tcp_server::TcpServerTransport),
    Udp(udp::UdpTransport),
    SerialProxy(proxy::ProxyTransport),
    SerialTap(tap::TapTransport),
    Share(share::ShareTransport),
}

/// Shown when a Windows proxy has no com0com port configured.
pub(crate) const COM0COM_HINT: &str = "a serial proxy on Windows needs a virtual port pair: install com0com, \
     then set the virtual port to PortLab's end of the pair (e.g. \"CNCB0\") and open the other end \
     (e.g. \"CNCA0\") in your program — see docs/monitor.md";

/// An open transport of any kind.
pub(crate) struct Transport {
    inner: Inner,
}

impl Transport {
    /// Validates `cfg`, opens the underlying resource and starts the background
    /// tasks. Configuration and open errors (port busy / missing / no permission,
    /// address in use, unresolvable UDP remote…) are returned here and nothing is
    /// left running.
    pub async fn open(cfg: &TransportConfig, events: EventTx) -> Result<(Self, OpenInfo)> {
        validate(cfg)?;
        let (inner, info) = match cfg {
            TransportConfig::Serial(c) => {
                let t = serial::SerialTransport::open(c.clone(), events).await?;
                (Inner::Serial(t), OpenInfo::new(SessionState::Connected))
            }
            TransportConfig::TcpClient(c) => {
                let t = tcp_client::TcpClientTransport::open(c.clone(), events)?;
                (Inner::TcpClient(t), OpenInfo::new(SessionState::Connecting))
            }
            TransportConfig::TcpServer(c) => {
                let t = tcp_server::TcpServerTransport::open(c.clone(), events).await?;
                let mut info = OpenInfo::new(SessionState::Connected);
                info.local_port = Some(t.local_port());
                (Inner::TcpServer(t), info)
            }
            TransportConfig::Udp(c) => {
                let t = udp::UdpTransport::open(c.clone(), events).await?;
                let mut info = OpenInfo::new(SessionState::Connected);
                info.local_port = Some(t.local_port());
                (Inner::Udp(t), info)
            }
            TransportConfig::SerialProxy(c) => {
                let t = proxy::ProxyTransport::open(c.clone(), events).await?;
                let mut info = OpenInfo::new(SessionState::Connected);
                info.virtual_port = Some(t.virtual_port().to_string());
                info.peers = vec![
                    c.app_name.trim().to_string(),
                    c.device_name.trim().to_string(),
                ];
                (Inner::SerialProxy(t), info)
            }
            TransportConfig::SerialTap(c) => {
                let t = tap::TapTransport::open(c.clone(), events).await?;
                let mut info = OpenInfo::new(SessionState::Connected);
                info.peers = vec![c.a_name.trim().to_string(), c.b_name.trim().to_string()];
                (Inner::SerialTap(t), info)
            }
            TransportConfig::SerialShare(c) => {
                let t = share::ShareTransport::open_serial(c.clone(), events).await?;
                (Inner::Share(t), share_info(&c.net, &c.local_name))
            }
            TransportConfig::VirtualShare(c) => {
                let t = share::ShareTransport::open_virtual(c.clone(), events).await?;
                (Inner::Share(t), share_info(&c.net, &c.local_name))
            }
        };
        let mut info = info;
        if let Inner::Share(t) = &inner {
            info.local_port = t.local_port();
            info.virtual_port = t.virtual_port().map(str::to_string);
        }
        Ok((Self { inner }, info))
    }

    /// Writes `data` to `target` and waits until the OS accepted all of it.
    pub async fn write(&self, data: Vec<u8>, target: &Target) -> Result<WriteOk> {
        match &self.inner {
            Inner::Serial(t) => t.write(data).await,
            Inner::TcpClient(t) => t.write(data).await,
            Inner::TcpServer(t) => t.write(data, target).await,
            Inner::Udp(t) => t.write(data, target).await,
            Inner::SerialProxy(t) => t.write(data, target).await,
            Inner::SerialTap(t) => t.write().await,
            Inner::Share(t) => t.write(data, target).await,
        }
    }

    /// Sets the DTR / RTS output lines (serial only).
    pub async fn set_signals(&self, dtr: Option<bool>, rts: Option<bool>) -> Result<()> {
        match &self.inner {
            Inner::Serial(t) => t.set_signals(dtr, rts).await,
            Inner::SerialProxy(t) => t.set_signals(dtr, rts).await,
            Inner::Share(t) => t.set_signals(dtr, rts).await,
            Inner::SerialTap(_) => Err(tap::read_only()),
            _ => Err(not_serial()),
        }
    }

    /// Holds the TX line in the break condition for `duration` (serial only).
    pub async fn send_break(&self, duration: Duration) -> Result<()> {
        match &self.inner {
            Inner::Serial(t) => t.send_break(duration).await,
            Inner::SerialProxy(t) => t.send_break(duration).await,
            Inner::Share(t) => t.send_break(duration).await,
            Inner::SerialTap(_) => Err(tap::read_only()),
            _ => Err(not_serial()),
        }
    }

    /// Stops all background work and releases the OS resource. Idempotent.
    pub async fn shutdown(&self) {
        match &self.inner {
            Inner::Serial(t) => t.shutdown().await,
            Inner::TcpClient(t) => t.shutdown().await,
            Inner::TcpServer(t) => t.shutdown().await,
            Inner::Udp(t) => t.shutdown().await,
            Inner::SerialProxy(t) => t.shutdown().await,
            Inner::SerialTap(t) => t.shutdown().await,
            Inner::Share(t) => t.shutdown().await,
        }
    }
}

/// A share session starts connected when it listens, connecting when it dials out.
fn share_info(net: &ShareNet, local_name: &str) -> OpenInfo {
    let state = match net {
        ShareNet::TcpServer { .. } => SessionState::Connected,
        ShareNet::TcpClient { .. } => SessionState::Connecting,
    };
    let mut info = OpenInfo::new(state);
    info.peers = vec![local_name.trim().to_string()];
    info
}

fn not_serial() -> Error {
    Error::invalid_config("modem control lines and break are only available on serial sessions")
}

/// Port names compare case-insensitively on Windows ("COM3" == "com3").
pub(crate) fn same_port(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Serial device ports a session configuration holds open (for "port busy" checks).
/// A unix proxy's virtual port is not included: it is PortLab's own PTY, which other
/// programs (or another PortLab session) are meant to open.
pub fn ports_used(t: &TransportConfig) -> Vec<String> {
    match t {
        TransportConfig::Serial(c) => vec![c.port.trim().to_string()],
        TransportConfig::SerialProxy(c) => {
            let mut v = vec![c.device.port.trim().to_string()];
            if cfg!(not(unix)) {
                if let Some(vp) = c.virtual_port.as_deref().map(str::trim) {
                    if !vp.is_empty() {
                        v.push(vp.to_string());
                    }
                }
            }
            v
        }
        TransportConfig::SerialTap(c) => {
            vec![c.a.port.trim().to_string(), c.b.port.trim().to_string()]
        }
        TransportConfig::SerialShare(c) => vec![c.device.port.trim().to_string()],
        // On unix the virtual port is PortLab's own PTY; on Windows it is the com0com
        // end PortLab holds open.
        TransportConfig::VirtualShare(c) => match c.virtual_port.as_deref().map(str::trim) {
            Some(vp) if cfg!(not(unix)) && !vp.is_empty() => vec![vp.to_string()],
            _ => Vec::new(),
        },
        TransportConfig::TcpClient(_) | TransportConfig::TcpServer(_) | TransportConfig::Udp(_) => {
            Vec::new()
        }
    }
}

/// The path a unix serial proxy / virtual share publishes (its symlink); None on
/// Windows (com0com ports are covered by [`ports_used`]) and for other transports.
pub fn virtual_link(t: &TransportConfig) -> Option<String> {
    if cfg!(not(unix)) {
        return None;
    }
    let explicit = |v: &Option<String>| {
        v.as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    match t {
        TransportConfig::SerialProxy(c) => {
            Some(explicit(&c.virtual_port).unwrap_or_else(|| default_virtual_port(&c.device.port)))
        }
        TransportConfig::VirtualShare(c) => {
            Some(explicit(&c.virtual_port).unwrap_or_else(|| default_share_virtual_port(&c.net)))
        }
        _ => None,
    }
}

/// TCP listening address of a server-like transport: (bind host, port).
pub(crate) fn tcp_listen(t: &TransportConfig) -> Option<(String, u16)> {
    match t {
        TransportConfig::TcpServer(c) => Some((bind_host(&c.bind).to_string(), c.port)),
        TransportConfig::SerialShare(c) => share_listen(&c.net),
        TransportConfig::VirtualShare(c) => share_listen(&c.net),
        _ => None,
    }
}

fn share_listen(net: &ShareNet) -> Option<(String, u16)> {
    match net {
        ShareNet::TcpServer { bind, port, .. } => Some((bind_host(bind).to_string(), *port)),
        ShareNet::TcpClient { .. } => None,
    }
}

fn validate_serial(c: &SerialConfig, what: &str) -> Result<()> {
    if c.port.trim().is_empty() {
        return Err(Error::invalid_config(format!("{what} port name is empty")));
    }
    if c.baud == 0 {
        return Err(Error::invalid_config("baud rate must be greater than 0"));
    }
    if !(5..=8).contains(&c.data_bits) {
        return Err(Error::invalid_config(format!(
            "data bits must be 5..8, got {}",
            c.data_bits
        )));
    }
    if !(1..=2).contains(&c.stop_bits) {
        return Err(Error::invalid_config(format!(
            "stop bits must be 1 or 2, got {}",
            c.stop_bits
        )));
    }
    Ok(())
}

fn validate_share_net(net: &ShareNet) -> Result<()> {
    match net {
        ShareNet::TcpServer { max_clients, .. } => {
            if *max_clients == 0 {
                return Err(Error::invalid_config("max clients must be at least 1"));
            }
        }
        ShareNet::TcpClient { host, port, .. } => {
            if host.trim().is_empty() {
                return Err(Error::invalid_config("remote host is empty"));
            }
            if *port == 0 {
                return Err(Error::invalid_config("remote port must be 1..65535"));
            }
        }
    }
    Ok(())
}

fn validate_local_name(name: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(Error::invalid_config("the local side name cannot be empty"));
    }
    if share::reserved_local_name(name) {
        return Err(Error::invalid_config(format!(
            "\"{}\" cannot be the local side name (it looks like a network address or a send target)",
            name.trim()
        )));
    }
    Ok(())
}

/// Two side names: non-empty and distinguishable (compared case-insensitively,
/// because sends address a side by name).
fn validate_names(a: &str, b: &str) -> Result<()> {
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() || b.is_empty() {
        return Err(Error::invalid_config("monitor side names cannot be empty"));
    }
    if a.eq_ignore_ascii_case(b) {
        return Err(Error::invalid_config(format!(
            "monitor side names must differ (both are \"{a}\")"
        )));
    }
    Ok(())
}

/// Rejects configurations that can never work, with a message naming the field.
pub(crate) fn validate(cfg: &TransportConfig) -> Result<()> {
    match cfg {
        TransportConfig::Serial(c) => validate_serial(c, "serial")?,
        TransportConfig::SerialProxy(c) => {
            validate_serial(&c.device, "device")?;
            validate_names(&c.app_name, &c.device_name)?;
            match c.virtual_port.as_deref().map(str::trim) {
                Some("") => {
                    return Err(Error::invalid_config(
                        "virtual port is empty (leave it unset for the default)",
                    ))
                }
                Some(vp) if same_port(vp, &c.device.port) => {
                    return Err(Error::invalid_config(
                        "the virtual port and the device port must be different",
                    ))
                }
                None if cfg!(windows) => return Err(Error::invalid_config(COM0COM_HINT)),
                _ => {}
            }
        }
        TransportConfig::SerialTap(c) => {
            validate_serial(&c.a, "tap A")?;
            validate_serial(&c.b, "tap B")?;
            validate_names(&c.a_name, &c.b_name)?;
            if same_port(&c.a.port, &c.b.port) {
                return Err(Error::invalid_config(
                    "the two tap adapters must be different ports",
                ));
            }
        }
        TransportConfig::SerialShare(c) => {
            validate_serial(&c.device, "shared")?;
            validate_local_name(&c.local_name)?;
            validate_share_net(&c.net)?;
        }
        TransportConfig::VirtualShare(c) => {
            // The line settings only describe the virtual port: no port name needed.
            let line = SerialConfig {
                port: "virtual".into(),
                ..c.line.clone()
            };
            validate_serial(&line, "virtual")?;
            validate_local_name(&c.local_name)?;
            validate_share_net(&c.net)?;
            match c.virtual_port.as_deref().map(str::trim) {
                Some("") => {
                    return Err(Error::invalid_config(
                        "virtual port is empty (leave it unset for the default)",
                    ))
                }
                None if cfg!(windows) => {
                    return Err(Error::invalid_config(share::SHARE_COM0COM_HINT))
                }
                _ => {}
            }
        }
        TransportConfig::TcpClient(c) => {
            if c.host.trim().is_empty() {
                return Err(Error::invalid_config("TCP host is empty"));
            }
            if c.port == 0 {
                return Err(Error::invalid_config("TCP port must be 1..65535"));
            }
        }
        TransportConfig::TcpServer(c) => {
            if c.max_clients == 0 {
                return Err(Error::invalid_config("max clients must be at least 1"));
            }
        }
        TransportConfig::Udp(c) => match (&c.remote_host, c.remote_port) {
            (Some(h), Some(p)) => {
                if h.trim().is_empty() {
                    return Err(Error::invalid_config("UDP remote host is empty"));
                }
                if p == 0 {
                    return Err(Error::invalid_config("UDP remote port must be 1..65535"));
                }
            }
            (None, None) => {}
            (Some(h), None) if h.trim().is_empty() => {}
            _ => {
                return Err(Error::invalid_config(
                    "UDP remote needs both a host and a port",
                ))
            }
        },
    }
    Ok(())
}

/// Bind address with an empty string meaning "all interfaces".
pub(crate) fn bind_host(bind: &str) -> &str {
    let b = bind.trim();
    if b.is_empty() {
        "0.0.0.0"
    } else {
        b
    }
}

/// Maps socket errors, recognising name-resolution failures (which std reports
/// as uncategorised I/O errors) as `HostUnreachable`.
pub(crate) fn net_error(e: std::io::Error, context: &str) -> Error {
    let msg = e.to_string();
    let lower = msg.to_lowercase();
    let mut err = Error::from(e);
    if err.code == ErrorCode::Io
        && (lower.contains("lookup")
            || lower.contains("resolve")
            || lower.contains("nodename")
            || lower.contains("name or service")
            || lower.contains("no such host")
            || lower.contains("not known"))
    {
        err.code = ErrorCode::HostUnreachable;
    }
    if lower.contains("address not available") || lower.contains("can't assign requested") {
        err.code = ErrorCode::InvalidConfig;
    }
    err.message = format!("{context}: {msg}");
    err
}

/// Sends an event, ignoring a closed channel (the session is going away).
pub(crate) async fn emit(events: &EventTx, ev: TransportEvent) -> bool {
    events.send(ev).await.is_ok()
}

/// Waits for a background task to finish, aborting it after [`SHUTDOWN_TIMEOUT`].
pub(crate) async fn join_task(handle: tokio::task::JoinHandle<()>, what: &str) {
    let abort = handle.abort_handle();
    match tokio::time::timeout(SHUTDOWN_TIMEOUT, handle).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) if e.is_cancelled() => {}
        Ok(Err(e)) => tracing::error!("{what} task panicked: {e}"),
        Err(_) => {
            tracing::warn!("{what} task did not stop in time; aborting it");
            abort.abort();
        }
    }
}
