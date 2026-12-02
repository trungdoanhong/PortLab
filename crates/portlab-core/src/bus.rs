use crate::types::Event;
use tokio::sync::broadcast;

/// Fan-out of every core event. Each subscriber (UI stream, auto-responder,
/// bridges, scripts, file loggers...) gets its own receiver.
///
/// A slow subscriber that falls more than `capacity` events behind gets
/// `RecvError::Lagged(n)` and must resynchronise (UI: re-query the log store).
#[derive(Clone)]
pub struct Bus {
    tx: broadcast::Sender<Event>,
}

pub const BUS_CAPACITY: usize = 65_536;

impl Bus {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(BUS_CAPACITY);
        Self { tx }
    }

    /// Never blocks; silently drops if nobody listens.
    pub fn emit(&self, event: Event) {
        let _ = self.tx.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }
}

impl Default for Bus {
    fn default() -> Self {
        Self::new()
    }
}
