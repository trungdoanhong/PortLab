//! Streams core bus events to the UI over a Tauri `Channel`, in batches.
//!
//! A batch is flushed every [`FLUSH_INTERVAL`] or as soon as [`MAX_BATCH`]
//! events have accumulated. A new subscription (e.g. after a webview reload)
//! aborts the previous forwarder.

use portlab_core::{ErrorCode, Event};
use std::sync::Mutex;
use std::time::Duration;
use tauri::async_runtime::JoinHandle;
use tauri::ipc::Channel;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::time::MissedTickBehavior;

pub const FLUSH_INTERVAL: Duration = Duration::from_millis(30);
pub const MAX_BATCH: usize = 2000;

#[derive(Default)]
pub struct EventForwarder {
    task: Mutex<Option<JoinHandle<()>>>,
}

impl EventForwarder {
    /// Starts forwarding `rx` to `channel`, replacing any previous forwarder.
    pub fn replace(&self, rx: broadcast::Receiver<Event>, channel: Channel<Vec<Event>>) {
        let task = tauri::async_runtime::spawn(forward(rx, channel));
        let mut slot = self.task.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(old) = slot.replace(task) {
            old.abort();
        }
    }

    pub fn stop(&self) {
        let mut slot = self.task.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(old) = slot.take() {
            old.abort();
        }
    }
}

/// Sink abstraction so the batching loop is testable without a webview.
trait Sink {
    /// Returns `false` when the receiving side is gone.
    fn send(&self, batch: Vec<Event>) -> bool;
}

impl Sink for Channel<Vec<Event>> {
    fn send(&self, batch: Vec<Event>) -> bool {
        Channel::send(self, batch).is_ok()
    }
}

async fn forward<S: Sink>(mut rx: broadcast::Receiver<Event>, sink: S) {
    let mut batch: Vec<Event> = Vec::with_capacity(256);
    let mut tick = tokio::time::interval(FLUSH_INTERVAL);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            res = rx.recv() => {
                let closed = match res {
                    Ok(ev) => {
                        batch.push(ev);
                        false
                    }
                    Err(RecvError::Lagged(n)) => {
                        tracing::warn!(skipped = n, "UI event stream lagged");
                        batch.push(Event::Error {
                            session: None,
                            code: ErrorCode::Other,
                            message: format!("lagged:{n}"),
                        });
                        false
                    }
                    Err(RecvError::Closed) => true,
                };
                if closed {
                    if !batch.is_empty() {
                        sink.send(std::mem::take(&mut batch));
                    }
                    tracing::debug!("event bus closed; forwarder stopping");
                    return;
                }
                if batch.len() >= MAX_BATCH && !sink.send(std::mem::take(&mut batch)) {
                    tracing::debug!("event channel closed; forwarder stopping");
                    return;
                }
            }
            _ = tick.tick() => {
                if !batch.is_empty() && !sink.send(std::mem::take(&mut batch)) {
                    tracing::debug!("event channel closed; forwarder stopping");
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[derive(Clone, Default)]
    struct VecSink {
        batches: Arc<Mutex<Vec<Vec<Event>>>>,
        closed: Arc<std::sync::atomic::AtomicBool>,
    }

    impl Sink for VecSink {
        fn send(&self, batch: Vec<Event>) -> bool {
            if self.closed.load(std::sync::atomic::Ordering::SeqCst) {
                return false;
            }
            self.batches.lock().unwrap().push(batch);
            true
        }
    }

    fn ev(i: u32) -> Event {
        Event::Error {
            session: Some(i),
            code: ErrorCode::Other,
            message: String::new(),
        }
    }

    #[tokio::test]
    async fn batches_and_flushes_on_close() {
        let (tx, rx) = broadcast::channel(8192);
        let sink = VecSink::default();
        let task = tokio::spawn(forward(rx, sink.clone()));
        for i in 0..(MAX_BATCH as u32 + 10) {
            tx.send(ev(i)).unwrap();
        }
        drop(tx);
        task.await.unwrap();
        let batches = sink.batches.lock().unwrap();
        let total: usize = batches.iter().map(Vec::len).sum();
        assert_eq!(total, MAX_BATCH + 10);
        assert!(batches
            .iter()
            .all(|b| b.len() <= MAX_BATCH && !b.is_empty()));
    }

    #[tokio::test]
    async fn reports_lag() {
        let (tx, rx) = broadcast::channel(4);
        for i in 0..10 {
            tx.send(ev(i)).unwrap();
        }
        drop(tx);
        let sink = VecSink::default();
        forward(rx, sink.clone()).await;
        let all: Vec<Event> = sink.batches.lock().unwrap().concat();
        assert!(matches!(
            &all[0],
            Event::Error { session: None, message, .. } if message == "lagged:6"
        ));
        assert_eq!(all.len(), 5);
    }

    #[tokio::test]
    async fn stops_when_sink_closed() {
        let (tx, rx) = broadcast::channel(16);
        let sink = VecSink::default();
        sink.closed.store(true, std::sync::atomic::Ordering::SeqCst);
        let task = tokio::spawn(forward(rx, sink));
        tx.send(ev(1)).unwrap();
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("forwarder should stop")
            .unwrap();
    }
}
