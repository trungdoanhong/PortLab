//! Serial tap: two receive-only adapters wired to the two data lines of a serial
//! link. Adapter `a` hears what side A transmits, adapter `b` what side B transmits.
//!
//! Each adapter is a regular serial port (same unplug / reconnect handling) that
//! labels its chunks with its side name and never writes. If one adapter is
//! unplugged the other keeps capturing; the session is `Connected` only while both
//! are up (see [`super::sides`]).

use super::serial::{SerialOptions, SerialTransport, SignalSink};
use super::sides::{spawn_merge, SideEvents};
use super::{EventTx, WriteOk, EVENT_CHANNEL_CAPACITY};
use crate::error::{Error, Result};
use crate::types::{SerialConfig, SerialTapConfig};
use parking_lot::Mutex;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

pub(crate) struct TapTransport {
    a: SerialTransport,
    b: SerialTransport,
    merge: Mutex<Option<JoinHandle<()>>>,
}

pub(crate) fn read_only() -> Error {
    Error::invalid_config(
        "tap monitors are read-only: PortLab only listens to the two lines (use a serial proxy to send)",
    )
}

async fn open_side(cfg: &SerialConfig, name: &str, events: EventTx) -> Result<SerialTransport> {
    SerialTransport::open_with(
        cfg.clone(),
        events,
        SerialOptions {
            peer: Some(name.to_string()),
            forward: None,
            signals: SignalSink::Off,
        },
    )
    .await
    .map_err(|mut e| {
        e.message = format!("{name} side: {}", e.message);
        e
    })
}

impl TapTransport {
    pub async fn open(cfg: SerialTapConfig, events: EventTx) -> Result<Self> {
        let a_name = cfg.a_name.trim().to_string();
        let b_name = cfg.b_name.trim().to_string();
        let (a_tx, a_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let (b_tx, b_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let a = open_side(&cfg.a, &a_name, a_tx).await?;
        let b = match open_side(&cfg.b, &b_name, b_tx).await {
            Ok(b) => b,
            Err(e) => {
                a.shutdown().await;
                return Err(e);
            }
        };
        let merge = spawn_merge(
            SideEvents {
                name: a_name,
                rx: a_rx,
            },
            SideEvents {
                name: b_name,
                rx: b_rx,
            },
            events,
            "capturing",
        );
        tracing::info!(a = %cfg.a.port, b = %cfg.b.port, "serial tap opened");
        Ok(Self {
            a,
            b,
            merge: Mutex::new(Some(merge)),
        })
    }

    pub async fn write(&self) -> Result<WriteOk> {
        Err(read_only())
    }

    pub async fn shutdown(&self) {
        self.a.shutdown().await;
        self.b.shutdown().await;
        let merge = self.merge.lock().take();
        if let Some(task) = merge {
            super::join_task(task, "tap merge").await;
        }
    }
}
