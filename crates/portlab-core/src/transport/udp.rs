//! UDP driver. Each received datagram is one message (frame boundary); its source
//! address is the peer. `Target::All` sends to the configured remote,
//! `Target::Peer` to any address.

use super::{bind_host, join_task, net_error, EventTx, TransportEvent, WriteOk};
use crate::error::{Error, Result};
use crate::types::{now_us, ErrorCode, Target, UdpConfig};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// Largest UDP payload over IPv4.
const MAX_DATAGRAM: usize = 65_507;
/// Distinct peers remembered (and reported) at once; the oldest is forgotten first.
const MAX_PEERS: usize = 256;

pub(crate) struct UdpTransport {
    socket: Arc<UdpSocket>,
    remote: Option<SocketAddr>,
    cancel: watch::Sender<bool>,
    task: Mutex<Option<JoinHandle<()>>>,
    local: SocketAddr,
}

impl UdpTransport {
    /// Binds the socket and resolves the remote, returning errors directly.
    pub async fn open(cfg: UdpConfig, events: EventTx) -> Result<Self> {
        let host = bind_host(&cfg.bind).to_string();
        let socket = UdpSocket::bind((host.as_str(), cfg.local_port))
            .await
            .map_err(|e| net_error(e, &format!("bind UDP {host}:{}", cfg.local_port)))?;
        if cfg.broadcast {
            socket
                .set_broadcast(true)
                .map_err(|e| net_error(e, "enable UDP broadcast"))?;
        }
        let local = socket
            .local_addr()
            .map_err(|e| net_error(e, "read UDP local address"))?;

        let remote = match (&cfg.remote_host, cfg.remote_port) {
            (Some(h), Some(p)) if !h.trim().is_empty() => Some(resolve(h.trim(), p, local).await?),
            _ => None,
        };
        tracing::info!(local = %local, remote = ?remote, broadcast = cfg.broadcast, "UDP socket bound");

        let socket = Arc::new(socket);
        let (cancel, cancel_rx) = watch::channel(false);
        let task = tokio::spawn(recv_loop(socket.clone(), events, cancel_rx));
        Ok(Self {
            socket,
            remote,
            cancel,
            task: Mutex::new(Some(task)),
            local,
        })
    }

    /// Actual local port (useful when configured with port 0).
    pub fn local_port(&self) -> u16 {
        self.local.port()
    }

    pub async fn write(&self, data: Vec<u8>, target: &Target) -> Result<WriteOk> {
        if data.len() > MAX_DATAGRAM {
            return Err(Error::invalid_input(format!(
                "UDP datagram too large: {} bytes (max {MAX_DATAGRAM})",
                data.len()
            )));
        }
        let dest = match target {
            Target::All => self.remote.ok_or_else(|| {
                Error::invalid_config("no remote host/port configured for this UDP session")
            })?,
            Target::Peer { addr } => parse_peer(addr.trim(), self.local).await?,
        };
        let n = self
            .socket
            .send_to(&data, dest)
            .await
            .map_err(|e| net_error(e, &format!("send to {dest}")))?;
        if n != data.len() {
            return Err(Error::new(
                ErrorCode::Io,
                format!("datagram truncated: sent {n} of {} bytes", data.len()),
            ));
        }
        Ok(WriteOk {
            bytes: n,
            peer: Some(dest.to_string()),
        })
    }

    pub async fn shutdown(&self) {
        self.cancel.send_replace(true);
        let task = self.task.lock().take();
        if let Some(task) = task {
            join_task(task, "udp").await;
            tracing::info!(local = %self.local, "UDP socket closed");
        }
    }
}

impl Drop for UdpTransport {
    fn drop(&mut self) {
        self.cancel.send_replace(true);
    }
}

/// Resolves `host:port`, preferring an address of the same family as the socket.
async fn resolve(host: &str, port: u16, local: SocketAddr) -> Result<SocketAddr> {
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| {
            let mut err = net_error(e, &format!("resolve {host}"));
            if err.code == ErrorCode::Io {
                err.code = ErrorCode::HostUnreachable;
            }
            err
        })?
        .collect();
    addrs
        .iter()
        .find(|a| a.is_ipv4() == local.is_ipv4())
        .or_else(|| addrs.first())
        .copied()
        .ok_or_else(|| {
            Error::new(
                ErrorCode::HostUnreachable,
                format!("{host} has no usable address"),
            )
        })
}

async fn parse_peer(addr: &str, local: SocketAddr) -> Result<SocketAddr> {
    if let Ok(a) = addr.parse::<SocketAddr>() {
        return Ok(a);
    }
    let (host, port) = addr
        .rsplit_once(':')
        .and_then(|(h, p)| p.parse::<u16>().ok().map(|p| (h, p)))
        .ok_or_else(|| {
            Error::invalid_input(format!(
                "invalid peer address \"{addr}\" (expected host:port)"
            ))
        })?;
    resolve(host.trim_matches(|c| c == '[' || c == ']'), port, local).await
}

async fn recv_loop(socket: Arc<UdpSocket>, events: EventTx, mut cancel_rx: watch::Receiver<bool>) {
    let mut buf = vec![0u8; 65_536];
    let mut seen: VecDeque<SocketAddr> = VecDeque::new();
    loop {
        let r = tokio::select! {
            _ = cancel_rx.changed() => return,
            r = socket.recv_from(&mut buf) => r,
        };
        match r {
            Ok((n, from)) => {
                if !seen.contains(&from) {
                    if seen.len() >= MAX_PEERS {
                        if let Some(old) = seen.pop_front() {
                            if events
                                .send(TransportEvent::PeerDisconnected(old.to_string()))
                                .await
                                .is_err()
                            {
                                return;
                            }
                        }
                    }
                    seen.push_back(from);
                    if events
                        .send(TransportEvent::PeerConnected(from.to_string()))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                let ev = TransportEvent::Data {
                    peer: Some(from.to_string()),
                    data: buf[..n].to_vec(),
                    ts: now_us(),
                    boundary: true,
                };
                if events.send(ev).await.is_err() {
                    return;
                }
            }
            // Windows reports ICMP "port unreachable" from an earlier send as a recv error.
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::ConnectionRefused
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                tracing::debug!("UDP recv: {e}");
            }
            Err(e) => {
                tracing::warn!("UDP receive failed: {e}");
                let err = net_error(e, "UDP receive");
                if events.send(TransportEvent::Error(err)).await.is_err() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}
