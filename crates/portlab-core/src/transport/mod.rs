//! Serial / TCP client / TCP server / UDP drivers. OWNER: agent "session".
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

mod serial;
mod tcp_client;
mod tcp_server;
mod udp;

use crate::error::{Error, Result};
use crate::types::{ErrorCode, ModemSignals, SessionState, Target, Timestamp, TransportConfig};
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
#[derive(Debug, Clone, Copy)]
pub(crate) struct OpenInfo {
    /// State right after `open` returned.
    pub initial_state: SessionState,
    /// Actual local port for sockets bound to port 0 (TCP server / UDP).
    pub local_port: Option<u16>,
}

enum Inner {
    Serial(serial::SerialTransport),
    TcpClient(tcp_client::TcpClientTransport),
    TcpServer(tcp_server::TcpServerTransport),
    Udp(udp::UdpTransport),
}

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
                (
                    Inner::Serial(t),
                    OpenInfo {
                        initial_state: SessionState::Connected,
                        local_port: None,
                    },
                )
            }
            TransportConfig::TcpClient(c) => {
                let t = tcp_client::TcpClientTransport::open(c.clone(), events)?;
                (
                    Inner::TcpClient(t),
                    OpenInfo {
                        initial_state: SessionState::Connecting,
                        local_port: None,
                    },
                )
            }
            TransportConfig::TcpServer(c) => {
                let t = tcp_server::TcpServerTransport::open(c.clone(), events).await?;
                let port = t.local_port();
                (
                    Inner::TcpServer(t),
                    OpenInfo {
                        initial_state: SessionState::Connected,
                        local_port: Some(port),
                    },
                )
            }
            TransportConfig::Udp(c) => {
                let t = udp::UdpTransport::open(c.clone(), events).await?;
                let port = t.local_port();
                (
                    Inner::Udp(t),
                    OpenInfo {
                        initial_state: SessionState::Connected,
                        local_port: Some(port),
                    },
                )
            }
        };
        Ok((Self { inner }, info))
    }

    /// Writes `data` to `target` and waits until the OS accepted all of it.
    pub async fn write(&self, data: Vec<u8>, target: &Target) -> Result<WriteOk> {
        match &self.inner {
            Inner::Serial(t) => t.write(data).await,
            Inner::TcpClient(t) => t.write(data).await,
            Inner::TcpServer(t) => t.write(data, target).await,
            Inner::Udp(t) => t.write(data, target).await,
        }
    }

    /// Sets the DTR / RTS output lines (serial only).
    pub async fn set_signals(&self, dtr: Option<bool>, rts: Option<bool>) -> Result<()> {
        match &self.inner {
            Inner::Serial(t) => t.set_signals(dtr, rts).await,
            _ => Err(not_serial()),
        }
    }

    /// Holds the TX line in the break condition for `duration` (serial only).
    pub async fn send_break(&self, duration: Duration) -> Result<()> {
        match &self.inner {
            Inner::Serial(t) => t.send_break(duration).await,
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
        }
    }
}

fn not_serial() -> Error {
    Error::invalid_config("modem control lines and break are only available on serial sessions")
}

/// Rejects configurations that can never work, with a message naming the field.
pub(crate) fn validate(cfg: &TransportConfig) -> Result<()> {
    match cfg {
        TransportConfig::Serial(c) => {
            if c.port.trim().is_empty() {
                return Err(Error::invalid_config("serial port name is empty"));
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
