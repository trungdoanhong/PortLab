//! TCP client driver: connect with timeout, optional auto-reconnect, TCP_NODELAY.
//!
//! One supervisor task owns the connection lifecycle and serialises writes; while
//! connected, a separate reader task forwards incoming bytes so a large write can
//! never deadlock against a peer that echoes.

use super::{emit, join_task, net_error, EventTx, TransportEvent, WriteOk};
use crate::error::{Error, Result};
use crate::types::{now_us, ErrorCode, SessionState, TcpClientConfig};
use parking_lot::Mutex;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

const READ_BUF: usize = 16 * 1024;
const CMD_CHANNEL: usize = 64;
const MIN_RECONNECT: Duration = Duration::from_millis(100);
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

struct WriteCmd {
    data: Vec<u8>,
    reply: oneshot::Sender<Result<usize>>,
}

pub(crate) struct TcpClientTransport {
    cmd_tx: mpsc::Sender<WriteCmd>,
    cancel: watch::Sender<bool>,
    task: Mutex<Option<JoinHandle<()>>>,
    target: String,
}

impl TcpClientTransport {
    /// Starts connecting in the background; never fails for network reasons
    /// (those are reported as events), only when no runtime is available.
    pub fn open(cfg: TcpClientConfig, events: EventTx) -> Result<Self> {
        let rt = tokio::runtime::Handle::try_current()
            .map_err(|_| Error::other("TCP client needs a tokio runtime"))?;
        let (cmd_tx, cmd_rx) = mpsc::channel(CMD_CHANNEL);
        let (cancel, cancel_rx) = watch::channel(false);
        let target = format!("{}:{}", cfg.host.trim(), cfg.port);
        let task = rt.spawn(supervise(cfg, events, cmd_rx, cancel_rx));
        Ok(Self {
            cmd_tx,
            cancel,
            task: Mutex::new(Some(task)),
            target,
        })
    }

    pub async fn write(&self, data: Vec<u8>) -> Result<WriteOk> {
        let (reply, rx) = oneshot::channel();
        self.cmd_tx
            .send(WriteCmd { data, reply })
            .await
            .map_err(|_| closed())?;
        let bytes = rx.await.map_err(|_| closed())??;
        Ok(WriteOk { bytes, peer: None })
    }

    pub async fn shutdown(&self) {
        self.cancel.send_replace(true);
        let task = self.task.lock().take();
        if let Some(task) = task {
            join_task(task, "tcp client").await;
            tracing::info!(target = %self.target, "TCP client closed");
        }
    }
}

impl Drop for TcpClientTransport {
    fn drop(&mut self) {
        self.cancel.send_replace(true);
    }
}

fn closed() -> Error {
    Error::new(ErrorCode::Disconnected, "connection is closed")
}

fn reject(cmd: WriteCmd, why: &str) {
    let _ = cmd
        .reply
        .send(Err(Error::new(ErrorCode::Disconnected, why.to_string())));
}

/// Waits `dur` while rejecting writes. Returns false if cancelled.
async fn wait(
    dur: Duration,
    cmd_rx: &mut mpsc::Receiver<WriteCmd>,
    cancel_rx: &mut watch::Receiver<bool>,
) -> bool {
    let sleep = tokio::time::sleep(dur);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            _ = cancel_rx.changed() => return false,
            _ = &mut sleep => return true,
            cmd = cmd_rx.recv() => match cmd {
                Some(c) => reject(c, "not connected (waiting to reconnect)"),
                None => return false,
            },
        }
    }
}

/// Permanent failure without auto-reconnect: reject writes until closed.
async fn idle(cmd_rx: &mut mpsc::Receiver<WriteCmd>, cancel_rx: &mut watch::Receiver<bool>) {
    loop {
        tokio::select! {
            _ = cancel_rx.changed() => return,
            cmd = cmd_rx.recv() => match cmd {
                Some(c) => reject(c, "not connected"),
                None => return,
            },
        }
    }
}

async fn supervise(
    cfg: TcpClientConfig,
    events: EventTx,
    mut cmd_rx: mpsc::Receiver<WriteCmd>,
    mut cancel_rx: watch::Receiver<bool>,
) {
    let host = cfg.host.trim().to_string();
    let target = format!("{host}:{}", cfg.port);
    let interval = Duration::from_millis(cfg.reconnect_interval_ms).max(MIN_RECONNECT);
    let connect_timeout = if cfg.connect_timeout_ms == 0 {
        DEFAULT_CONNECT_TIMEOUT
    } else {
        Duration::from_millis(cfg.connect_timeout_ms)
    };
    // True while an outage has already been reported, to avoid an error per retry.
    let mut reported = false;

    loop {
        // ── connect ──
        let attempt = {
            let connect = tokio::time::timeout(
                connect_timeout,
                TcpStream::connect((host.as_str(), cfg.port)),
            );
            tokio::pin!(connect);
            loop {
                tokio::select! {
                    _ = cancel_rx.changed() => return,
                    cmd = cmd_rx.recv() => match cmd {
                        Some(c) => reject(c, "not connected (connecting)"),
                        None => return,
                    },
                    r = &mut connect => break r,
                }
            }
        };
        let failure = match attempt {
            Ok(Ok(stream)) => {
                reported = false;
                if let Err(e) = stream.set_nodelay(true) {
                    tracing::debug!(%target, "cannot set TCP_NODELAY: {e}");
                }
                tracing::info!(%target, "TCP client connected");
                let connected = TransportEvent::State {
                    state: SessionState::Connected,
                    message: Some(format!("connected to {target}")),
                };
                if !emit(&events, connected).await {
                    return;
                }
                match run_connected(stream, &events, &mut cmd_rx, &mut cancel_rx).await {
                    None => return,
                    Some(err) => {
                        tracing::warn!(%target, "TCP connection lost: {}", err.message);
                        err
                    }
                }
            }
            Ok(Err(e)) => net_error(e, &format!("connect to {target}")),
            Err(_) => Error::new(
                ErrorCode::Timeout,
                format!(
                    "connect to {target} timed out after {} ms",
                    connect_timeout.as_millis()
                ),
            ),
        };

        // ── report + reconnect / give up ──
        if !reported {
            reported = true;
            if !emit(&events, TransportEvent::Error(failure.clone())).await {
                return;
            }
        } else {
            tracing::debug!(%target, "reconnect attempt failed: {}", failure.message);
        }
        if !cfg.auto_reconnect {
            let ev = TransportEvent::State {
                state: SessionState::Error,
                message: Some(failure.message),
            };
            if emit(&events, ev).await {
                idle(&mut cmd_rx, &mut cancel_rx).await;
            }
            return;
        }
        let ev = TransportEvent::State {
            state: SessionState::Reconnecting,
            message: Some(format!(
                "{}; retrying in {} ms",
                failure.message,
                interval.as_millis()
            )),
        };
        if !emit(&events, ev).await || !wait(interval, &mut cmd_rx, &mut cancel_rx).await {
            return;
        }
    }
}

/// Runs one connection. Returns `None` when cancelled (or the session is gone),
/// `Some(error)` when the connection was lost.
async fn run_connected(
    stream: TcpStream,
    events: &EventTx,
    cmd_rx: &mut mpsc::Receiver<WriteCmd>,
    cancel_rx: &mut watch::Receiver<bool>,
) -> Option<Error> {
    let (mut rd, mut wr) = stream.into_split();
    let ev = events.clone();
    let mut reader: JoinHandle<Option<Error>> = tokio::spawn(async move {
        let mut buf = vec![0u8; READ_BUF];
        loop {
            match rd.read(&mut buf).await {
                Ok(0) => {
                    return Some(Error::new(
                        ErrorCode::Disconnected,
                        "connection closed by the remote host",
                    ))
                }
                Ok(n) => {
                    let data = TransportEvent::Data {
                        peer: None,
                        data: buf[..n].to_vec(),
                        ts: now_us(),
                        boundary: false,
                    };
                    if ev.send(data).await.is_err() {
                        return None;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    let mut err = net_error(e, "connection lost");
                    if err.code == ErrorCode::Io {
                        err.code = ErrorCode::Disconnected;
                    }
                    return Some(err);
                }
            }
        }
    });

    let result = loop {
        tokio::select! {
            _ = cancel_rx.changed() => break None,
            r = &mut reader => break match r {
                Ok(lost) => lost,
                Err(e) => Some(Error::other(format!("TCP reader task failed: {e}"))),
            },
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { break None };
                let res = tokio::select! {
                    _ = cancel_rx.changed() => {
                        reject(cmd, "connection is closing");
                        break None;
                    }
                    r = wr.write_all(&cmd.data) => r,
                };
                match res {
                    Ok(()) => {
                        let _ = cmd.reply.send(Ok(cmd.data.len()));
                    }
                    Err(e) => {
                        let mut err = net_error(e, "write failed");
                        if err.code == ErrorCode::Io {
                            err.code = ErrorCode::Disconnected;
                        }
                        let _ = cmd.reply.send(Err(err.clone()));
                        break Some(err);
                    }
                }
            }
        }
    };
    reader.abort();
    let _ = wr.shutdown().await;
    result
}
