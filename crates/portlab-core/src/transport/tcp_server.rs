//! TCP server driver: accepts up to `max_clients` clients, one reader task per
//! client, writes to one client (`Target::Peer`) or broadcast to all (`Target::All`).

use super::{bind_host, join_task, net_error, EventTx, TransportEvent, WriteOk};
use crate::error::{Error, Result};
use crate::types::{now_us, ErrorCode, Target, TcpServerConfig};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::OwnedWriteHalf;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};

const READ_BUF: usize = 16 * 1024;

type Writer = Arc<tokio::sync::Mutex<OwnedWriteHalf>>;

/// Connected clients by "ip:port". Each entry carries a unique token so a reader
/// only removes its own entry.
type Peers = Arc<Mutex<HashMap<String, (u64, Writer)>>>;

pub(crate) struct TcpServerTransport {
    peers: Peers,
    cancel: watch::Sender<bool>,
    task: Mutex<Option<JoinHandle<()>>>,
    local_port: u16,
    label: String,
}

impl TcpServerTransport {
    /// Binds the listener (errors such as "address in use" are returned) and
    /// starts accepting clients.
    pub async fn open(cfg: TcpServerConfig, events: EventTx) -> Result<Self> {
        let host = bind_host(&cfg.bind).to_string();
        let listener = TcpListener::bind((host.as_str(), cfg.port))
            .await
            .map_err(|e| net_error(e, &format!("listen on {host}:{}", cfg.port)))?;
        let local = listener
            .local_addr()
            .map_err(|e| net_error(e, "read listening address"))?;
        let label = local.to_string();
        tracing::info!(addr = %label, max_clients = cfg.max_clients, "TCP server listening");

        let peers: Peers = Arc::new(Mutex::new(HashMap::new()));
        let (cancel, cancel_rx) = watch::channel(false);
        let task = tokio::spawn(accept_loop(
            listener,
            cfg.max_clients as usize,
            peers.clone(),
            events,
            cancel_rx,
        ));
        Ok(Self {
            peers,
            cancel,
            task: Mutex::new(Some(task)),
            local_port: local.port(),
            label,
        })
    }

    /// Actual listening port (useful when configured with port 0).
    pub fn local_port(&self) -> u16 {
        self.local_port
    }

    pub async fn write(&self, data: Vec<u8>, target: &Target) -> Result<WriteOk> {
        match target {
            Target::Peer { addr } => {
                let writer = self
                    .peers
                    .lock()
                    .get(addr.trim())
                    .map(|(_, w)| w.clone())
                    .ok_or_else(|| {
                        Error::new(
                            ErrorCode::Disconnected,
                            format!("client {addr} is not connected"),
                        )
                    })?;
                write_to(&writer, &data, addr).await?;
                Ok(WriteOk {
                    bytes: data.len(),
                    peer: Some(addr.trim().to_string()),
                })
            }
            Target::All => {
                let writers: Vec<(String, Writer)> = self
                    .peers
                    .lock()
                    .iter()
                    .map(|(k, (_, w))| (k.clone(), w.clone()))
                    .collect();
                if writers.is_empty() {
                    return Err(Error::new(
                        ErrorCode::Disconnected,
                        "no clients connected to the server",
                    ));
                }
                let data = Arc::new(data);
                let mut set = JoinSet::new();
                for (addr, w) in writers {
                    let data = data.clone();
                    set.spawn(async move { write_to(&w, &data, &addr).await });
                }
                let mut ok = 0usize;
                let mut first_err = None;
                while let Some(r) = set.join_next().await {
                    match r {
                        Ok(Ok(())) => ok += 1,
                        Ok(Err(e)) => {
                            first_err.get_or_insert(e);
                        }
                        Err(e) => {
                            first_err
                                .get_or_insert(Error::other(format!("write task failed: {e}")));
                        }
                    }
                }
                match (ok, first_err) {
                    (0, Some(e)) => Err(e),
                    _ => Ok(WriteOk {
                        bytes: data.len(),
                        peer: None,
                    }),
                }
            }
        }
    }

    pub async fn shutdown(&self) {
        self.cancel.send_replace(true);
        let task = self.task.lock().take();
        if let Some(task) = task {
            join_task(task, "tcp server").await;
            tracing::info!(addr = %self.label, "TCP server closed");
        }
    }
}

impl Drop for TcpServerTransport {
    fn drop(&mut self) {
        self.cancel.send_replace(true);
    }
}

async fn write_to(w: &Writer, data: &[u8], addr: &str) -> Result<()> {
    let mut guard = w.lock().await;
    guard.write_all(data).await.map_err(|e| {
        let mut err = net_error(e, &format!("write to {addr}"));
        if err.code == ErrorCode::Io {
            err.code = ErrorCode::Disconnected;
        }
        err
    })
}

async fn accept_loop(
    listener: TcpListener,
    max_clients: usize,
    peers: Peers,
    events: EventTx,
    mut cancel_rx: watch::Receiver<bool>,
) {
    let mut readers: JoinSet<()> = JoinSet::new();
    let mut next_token: u64 = 0;
    loop {
        tokio::select! {
            _ = cancel_rx.changed() => break,
            Some(_) = readers.join_next(), if !readers.is_empty() => {}
            accepted = listener.accept() => {
                let (stream, addr) = match accepted {
                    Ok(x) => x,
                    Err(e) => {
                        // Usually transient (EMFILE, ECONNABORTED…); back off briefly.
                        tracing::warn!("accept failed: {e}");
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        continue;
                    }
                };
                let addr = addr.to_string();
                if peers.lock().len() >= max_clients {
                    tracing::warn!(peer = %addr, "rejecting client: limit of {max_clients} reached");
                    drop(stream);
                    let err = Error::new(
                        ErrorCode::Other,
                        format!("rejected client {addr}: server already has {max_clients} clients"),
                    );
                    if events.send(TransportEvent::Error(err)).await.is_err() {
                        break;
                    }
                    continue;
                }
                next_token += 1;
                if !add_peer(stream, addr, next_token, &peers, &events, &mut readers, &cancel_rx).await {
                    break;
                }
            }
        }
    }

    // Shutdown: stop readers, then report every remaining client as gone.
    readers.shutdown().await;
    let remaining: Vec<String> = peers.lock().drain().map(|(k, _)| k).collect();
    for addr in remaining {
        let _ = events.send(TransportEvent::PeerDisconnected(addr)).await;
    }
}

/// Registers a client and spawns its reader. Returns false if the session is gone.
async fn add_peer(
    stream: TcpStream,
    addr: String,
    token: u64,
    peers: &Peers,
    events: &EventTx,
    readers: &mut JoinSet<()>,
    cancel_rx: &watch::Receiver<bool>,
) -> bool {
    if let Err(e) = stream.set_nodelay(true) {
        tracing::debug!(peer = %addr, "cannot set TCP_NODELAY: {e}");
    }
    let (rd, wr) = stream.into_split();
    peers
        .lock()
        .insert(addr.clone(), (token, Arc::new(tokio::sync::Mutex::new(wr))));
    tracing::info!(peer = %addr, "TCP client connected");
    if events
        .send(TransportEvent::PeerConnected(addr.clone()))
        .await
        .is_err()
    {
        return false;
    }
    readers.spawn(read_peer(
        rd,
        addr,
        token,
        peers.clone(),
        events.clone(),
        cancel_rx.clone(),
    ));
    true
}

async fn read_peer(
    mut rd: tokio::net::tcp::OwnedReadHalf,
    addr: String,
    token: u64,
    peers: Peers,
    events: EventTx,
    mut cancel_rx: watch::Receiver<bool>,
) {
    let mut buf = vec![0u8; READ_BUF];
    loop {
        let r = tokio::select! {
            _ = cancel_rx.changed() => return, // accept loop reports the disconnect
            r = rd.read(&mut buf) => r,
        };
        match r {
            Ok(0) => break,
            Ok(n) => {
                let ev = TransportEvent::Data {
                    peer: Some(addr.clone()),
                    data: buf[..n].to_vec(),
                    ts: now_us(),
                    boundary: false,
                };
                if events.send(ev).await.is_err() {
                    return;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => {
                tracing::debug!(peer = %addr, "client read error: {e}");
                break;
            }
        }
    }
    let removed = {
        let mut map = peers.lock();
        match map.get(&addr) {
            Some((t, _)) if *t == token => map.remove(&addr).is_some(),
            _ => false,
        }
    };
    if removed {
        tracing::info!(peer = %addr, "TCP client disconnected");
        let _ = events.send(TransportEvent::PeerDisconnected(addr)).await;
    }
}
