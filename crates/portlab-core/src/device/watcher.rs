use crate::bus::Bus;
use crate::error::Result;
use crate::types::{Event, PortInfo};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

/// Lower bound for the poll interval, so a zero/very small interval cannot spin.
const MIN_INTERVAL: Duration = Duration::from_millis(100);

/// Polls `list_ports()` every `interval` and emits `Event::PortAdded` /
/// `Event::PortRemoved` on changes. The first scan emits nothing (baseline).
///
/// Enumeration runs on `spawn_blocking` (it can take tens of ms on some OSes).
/// A failed scan is logged and skipped; the task keeps running until the
/// returned handle is aborted. Must be called from inside a tokio runtime.
pub fn spawn_watcher(bus: Bus, interval: Duration) -> JoinHandle<()> {
    spawn_with_scanner(
        bus,
        interval,
        Arc::new(super::list_ports),
        Arc::new(|_: &mut PortInfo| {}),
    )
}

/// Like [`spawn_watcher`], but `enrich` fills extra fields (user aliases) of each
/// port announced in `PortAdded`. Enriched fields never cause add/remove events.
pub fn spawn_watcher_enriched(bus: Bus, interval: Duration, enrich: Enricher) -> JoinHandle<()> {
    spawn_with_scanner(bus, interval, Arc::new(super::list_ports), enrich)
}

type Scanner = Arc<dyn Fn() -> Result<Vec<PortInfo>> + Send + Sync>;
pub type Enricher = Arc<dyn Fn(&mut PortInfo) + Send + Sync>;

/// Same as [`spawn_watcher`] with an injectable port scanner (used by tests).
fn spawn_with_scanner(
    bus: Bus,
    interval: Duration,
    scan: Scanner,
    enrich: Enricher,
) -> JoinHandle<()> {
    let interval = interval.max(MIN_INTERVAL);
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        // None until the first successful scan (the baseline).
        let mut known: Option<BTreeMap<String, PortInfo>> = None;
        let mut last_error: Option<String> = None;
        loop {
            ticker.tick().await;
            let scan = scan.clone();
            let result = match tokio::task::spawn_blocking(move || scan()).await {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!("port scan task failed: {e}");
                    continue;
                }
            };
            let ports = match result {
                Ok(p) => {
                    last_error = None;
                    p
                }
                Err(e) => {
                    // Log each distinct error once instead of every second.
                    let msg = e.to_string();
                    if last_error.as_deref() != Some(msg.as_str()) {
                        tracing::warn!("port scan failed: {msg}");
                        last_error = Some(msg);
                    }
                    continue;
                }
            };
            let current: BTreeMap<String, PortInfo> =
                ports.into_iter().map(|p| (p.name.clone(), p)).collect();
            if let Some(prev) = &known {
                for mut event in diff(prev, &current) {
                    if let Event::PortAdded { port } = &mut event {
                        enrich(port);
                    }
                    bus.emit(event);
                }
            }
            known = Some(current);
        }
    })
}

/// Removed ports first (so a re-enumerated device with a changed description
/// shows up as remove + add), then added ports, each in name order.
fn diff(prev: &BTreeMap<String, PortInfo>, current: &BTreeMap<String, PortInfo>) -> Vec<Event> {
    let mut events = Vec::new();
    for (name, old) in prev {
        match current.get(name) {
            None => events.push(Event::PortRemoved { name: name.clone() }),
            Some(new) if new != old => events.push(Event::PortRemoved { name: name.clone() }),
            Some(_) => {}
        }
    }
    for (name, new) in current {
        match prev.get(name) {
            Some(old) if old == new => {}
            _ => events.push(Event::PortAdded { port: new.clone() }),
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::types::PortKind;
    use parking_lot::Mutex;

    fn port(name: &str) -> PortInfo {
        PortInfo {
            name: name.into(),
            kind: PortKind::Usb,
            vid: Some(1),
            pid: Some(2),
            serial_number: None,
            manufacturer: None,
            product: None,
            friendly_name: name.into(),
            chip: None,
            alias: None,
            alias_note: None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn emits_diffs_after_baseline_and_survives_errors() {
        let bus = Bus::new();
        let mut rx = bus.subscribe();
        // Scripted scan results, one per tick.
        let script: Vec<Result<Vec<PortInfo>>> = vec![
            Err(Error::other("enumeration failed")),
            Ok(vec![port("A")]),            // baseline
            Ok(vec![port("A"), port("B")]), // +B
            Err(Error::other("boom")),      // ignored
            Ok(vec![port("B")]),            // -A
            Ok(vec![port("B")]),            // nothing
        ];
        let script = Arc::new(Mutex::new(script.into_iter()));
        let scanner: Scanner = {
            let script = script.clone();
            Arc::new(move || script.lock().next().unwrap_or_else(|| Ok(vec![port("B")])))
        };
        let handle = spawn_with_scanner(
            bus.clone(),
            Duration::from_millis(500),
            scanner,
            Arc::new(|_: &mut PortInfo| {}),
        );

        let mut events = Vec::new();
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            while let Ok(e) = rx.try_recv() {
                events.push(e);
            }
        }
        handle.abort();
        assert_eq!(
            events,
            vec![
                Event::PortAdded { port: port("B") },
                Event::PortRemoved { name: "A".into() },
            ]
        );
    }

    #[test]
    fn diff_reports_changed_ports_as_remove_then_add() {
        let mut changed = port("A");
        changed.friendly_name = "Arduino Uno".into();
        let prev: BTreeMap<_, _> = [("A".to_string(), port("A"))].into();
        let cur: BTreeMap<_, _> = [("A".to_string(), changed.clone())].into();
        assert_eq!(
            diff(&prev, &cur),
            vec![
                Event::PortRemoved { name: "A".into() },
                Event::PortAdded { port: changed },
            ]
        );
        assert!(diff(&prev, &prev).is_empty());
    }
}
