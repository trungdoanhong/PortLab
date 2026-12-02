//! Helpers for the port-sharing tests (on top of `monitor_util`).
#![allow(dead_code)]

use crate::monitor_util::*;
use portlab_core::session::SessionManager;
use portlab_core::*;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::time::Instant;

pub const IAC: u8 = 255;
pub const SB: u8 = 250;
pub const SE: u8 = 240;

pub fn tcp_server(port: u16) -> ShareNet {
    ShareNet::TcpServer {
        bind: "127.0.0.1".into(),
        port,
        max_clients: 8,
    }
}

pub fn tcp_client(port: u16) -> ShareNet {
    ShareNet::TcpClient {
        host: "127.0.0.1".into(),
        port,
        reconnect_interval_ms: 200,
    }
}

pub fn serial_share(device: &str, net: ShareNet, rfc2217: bool) -> SessionConfig {
    SessionConfig {
        name: None,
        transport: TransportConfig::SerialShare(SerialShareConfig {
            device: serial(device),
            net,
            rfc2217,
            local_name: "Device".into(),
        }),
        framing: Framing::None,
    }
}

pub fn virtual_share(vp: Option<&str>, net: ShareNet, rfc2217: bool) -> SessionConfig {
    let mut line = serial("");
    line.port = String::new();
    SessionConfig {
        name: None,
        transport: TransportConfig::VirtualShare(VirtualShareConfig {
            virtual_port: vp.map(str::to_string),
            line,
            net,
            rfc2217,
            local_name: "Program".into(),
        }),
        framing: Framing::None,
    }
}

/// Listening port of a share in server mode (resolved when configured as 0).
pub fn listen_port(info: &SessionInfo) -> u16 {
    let net = match &info.config.transport {
        TransportConfig::SerialShare(c) => &c.net,
        TransportConfig::VirtualShare(c) => &c.net,
        other => panic!("not a share: {other:?}"),
    };
    match net {
        ShareNet::TcpServer { port, .. } => *port,
        other => panic!("not a server: {other:?}"),
    }
}

pub fn virtual_port_of(info: &SessionInfo) -> String {
    match &info.config.transport {
        TransportConfig::VirtualShare(c) => c.virtual_port.clone().expect("virtual port set"),
        other => panic!("not a virtual share: {other:?}"),
    }
}

/// Waits until the session lists `n` peers (local side included).
pub async fn wait_peers(mgr: &SessionManager, id: SessionId, n: usize) {
    let deadline = Instant::now() + WAIT;
    while mgr.info(id).unwrap().peers.len() != n {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {n} peers: {:?}",
            mgr.info(id).unwrap().peers
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub async fn wait_state(mgr: &SessionManager, id: SessionId, state: SessionState) {
    let deadline = Instant::now() + WAIT;
    while mgr.info(id).unwrap().state != state {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {state:?}, still {:?}",
            mgr.info(id).unwrap().state
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Reads exactly `n` bytes from a socket.
pub async fn read_n(s: &mut TcpStream, n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n];
    tokio::time::timeout(Duration::from_secs(30), s.read_exact(&mut out))
        .await
        .expect("timed out reading from the socket")
        .expect("socket read failed");
    out
}

/// Minimal Telnet decoder for tests: (data, sub-negotiation payloads).
#[derive(Default)]
pub struct TelnetReader {
    pending: Vec<u8>,
    pub data: Vec<u8>,
    pub subs: Vec<Vec<u8>>,
}

impl TelnetReader {
    pub fn feed(&mut self, bytes: &[u8]) {
        self.pending.extend_from_slice(bytes);
        let buf = std::mem::take(&mut self.pending);
        let mut i = 0;
        while i < buf.len() {
            if buf[i] != IAC {
                self.data.push(buf[i]);
                i += 1;
                continue;
            }
            let Some(&cmd) = buf.get(i + 1) else { break };
            match cmd {
                IAC => {
                    self.data.push(IAC);
                    i += 2;
                }
                251..=254 => {
                    if i + 2 >= buf.len() {
                        break;
                    }
                    i += 3;
                }
                SB => {
                    // Find IAC SE (IAC IAC inside is an escaped 0xFF).
                    let mut j = i + 2;
                    let mut payload = Vec::new();
                    let mut done = false;
                    while j + 1 < buf.len() {
                        if buf[j] == IAC && buf[j + 1] == SE {
                            done = true;
                            break;
                        }
                        if buf[j] == IAC && buf[j + 1] == IAC {
                            payload.push(IAC);
                            j += 2;
                        } else {
                            payload.push(buf[j]);
                            j += 1;
                        }
                    }
                    if !done {
                        break;
                    }
                    self.subs.push(payload);
                    i = j + 2;
                }
                _ => i += 2,
            }
        }
        self.pending = buf[i..].to_vec();
    }

    /// Reads from `s` until `pred` holds.
    pub async fn read_until(&mut self, s: &mut TcpStream, mut pred: impl FnMut(&Self) -> bool) {
        let deadline = Instant::now() + WAIT;
        let mut buf = vec![0u8; 64 * 1024];
        while !pred(self) {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(
                !left.is_zero(),
                "timed out; data so far {:?}, subs {:?}",
                self.data,
                self.subs
            );
            match tokio::time::timeout(left, s.read(&mut buf)).await {
                Ok(Ok(0)) => panic!("connection closed"),
                Ok(Ok(n)) => self.feed(&buf[..n]),
                Ok(Err(e)) => panic!("read failed: {e}"),
                Err(_) => panic!(
                    "timed out; data so far {:?}, subs {:?}",
                    self.data, self.subs
                ),
            }
        }
    }
}

/// `IAC SB 44 <cmd> <value, IAC doubled> IAC SE`.
pub fn com_port(cmd: u8, value: &[u8]) -> Vec<u8> {
    let mut out = vec![IAC, SB, 44, cmd];
    for &b in value {
        out.push(b);
        if b == IAC {
            out.push(IAC);
        }
    }
    out.extend_from_slice(&[IAC, SE]);
    out
}

pub fn escape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for &b in data {
        out.push(b);
        if b == IAC {
            out.push(IAC);
        }
    }
    out
}

/// Current termios of a tty fd.
pub fn termios_of(fd: std::os::fd::RawFd) -> libc::termios {
    // SAFETY: valid fd and a properly sized termios struct.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        assert_eq!(libc::tcgetattr(fd, &mut t), 0, "tcgetattr");
        t
    }
}

pub fn pattern(n: usize, mul: usize, modulo: usize) -> Vec<u8> {
    (0..n).map(|i| (i * mul % modulo) as u8).collect()
}
