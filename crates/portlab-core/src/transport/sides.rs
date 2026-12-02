//! Combines the event streams of the two serial ports of a monitor session
//! (serial tap, com0com proxy) into one session stream.
//!
//! Data, signals and notices pass through unchanged (the ports already label their
//! chunks with the side name). Errors get the side name as prefix. Per-side state
//! changes become one session state: `Connected` only while both sides are up,
//! otherwise `Reconnecting` with a message naming the side that is down.

use super::{EventTx, TransportEvent};
use crate::types::SessionState;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// Event stream of one side.
pub(crate) struct SideEvents {
    pub name: String,
    pub rx: mpsc::Receiver<TransportEvent>,
}

/// Forwards both sides' events to `out` until both streams end (their ports
/// stopped). `still` describes the healthy side in messages ("capturing").
pub(crate) fn spawn_merge(
    a: SideEvents,
    b: SideEvents,
    out: EventTx,
    still: &'static str,
) -> JoinHandle<()> {
    spawn_merge_from(a, b, out, still, [None, None])
}

/// Like [`spawn_merge`], with sides that start down (`Some(why)`, e.g. a network
/// connection that is still being made). When such a side comes up for the first
/// time its own message is used ("connected to …") instead of "side is back".
pub(crate) fn spawn_merge_from(
    a: SideEvents,
    b: SideEvents,
    out: EventTx,
    still: &'static str,
    initially_down: [Option<String>; 2],
) -> JoinHandle<()> {
    tokio::spawn(merge(a, b, out, still, initially_down))
}

async fn merge(
    a: SideEvents,
    b: SideEvents,
    out: EventTx,
    still: &'static str,
    initially_down: [Option<String>; 2],
) {
    let names = [a.name, b.name];
    let (mut ra, mut rb) = (Some(a.rx), Some(b.rx));
    // Why each side is down (None = up).
    let mut down = initially_down;
    let mut ever_up = [down[0].is_none(), down[1].is_none()];

    loop {
        let (side, ev) = tokio::select! {
            ev = recv(&mut ra), if ra.is_some() => (0, ev),
            ev = recv(&mut rb), if rb.is_some() => (1, ev),
            else => break,
        };
        let Some(ev) = ev else {
            if side == 0 {
                ra = None;
            } else {
                rb = None;
            }
            continue;
        };
        let ev = match ev {
            TransportEvent::State { state, message } => {
                let up = matches!(state, SessionState::Connected | SessionState::Connecting);
                let first_up = up && !ever_up[side];
                ever_up[side] |= up;
                down[side] = if up {
                    None
                } else {
                    Some(message.clone().unwrap_or_else(|| "disconnected".into()))
                };
                let (state, mut combined_msg) = combined(&names, &down, side, still);
                if first_up && state == SessionState::Connected {
                    combined_msg = message.unwrap_or_else(|| "connected".into());
                }
                let message = combined_msg;
                TransportEvent::State {
                    state,
                    message: Some(message),
                }
            }
            TransportEvent::Error(mut e) => {
                e.message = format!("{}: {}", names[side], e.message);
                TransportEvent::Error(e)
            }
            other => other,
        };
        if out.send(ev).await.is_err() {
            break;
        }
    }
}

async fn recv(rx: &mut Option<mpsc::Receiver<TransportEvent>>) -> Option<TransportEvent> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// Session state + message after `changed` changed state.
fn combined(
    names: &[String; 2],
    down: &[Option<String>; 2],
    changed: usize,
    still: &str,
) -> (SessionState, String) {
    match (&down[0], &down[1]) {
        (None, None) => (
            SessionState::Connected,
            format!("{} side is back; both sides connected", names[changed]),
        ),
        (Some(why), None) | (None, Some(why)) => {
            let (d, up) = if down[0].is_some() { (0, 1) } else { (1, 0) };
            (
                SessionState::Reconnecting,
                format!(
                    "{} side is down ({why}); {} side still {still}",
                    names[d], names[up]
                ),
            )
        }
        (Some(wa), Some(wb)) => (
            SessionState::Reconnecting,
            format!(
                "both sides are down ({}: {wa}; {}: {wb})",
                names[0], names[1]
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::types::ErrorCode;

    #[tokio::test]
    async fn merges_states_and_labels_errors() {
        let (ta, ra) = mpsc::channel(8);
        let (tb, rb) = mpsc::channel(8);
        let (out, mut rx) = mpsc::channel(32);
        let task = spawn_merge(
            SideEvents {
                name: "A".into(),
                rx: ra,
            },
            SideEvents {
                name: "B".into(),
                rx: rb,
            },
            out,
            "capturing",
        );
        ta.send(TransportEvent::Error(Error::new(
            ErrorCode::Disconnected,
            "gone",
        )))
        .await
        .unwrap();
        ta.send(TransportEvent::State {
            state: SessionState::Reconnecting,
            message: Some("waiting for /dev/a".into()),
        })
        .await
        .unwrap();
        match rx.recv().await.unwrap() {
            TransportEvent::Error(e) => assert_eq!(e.message, "A: gone"),
            other => panic!("{other:?}"),
        }
        match rx.recv().await.unwrap() {
            TransportEvent::State { state, message } => {
                assert_eq!(state, SessionState::Reconnecting);
                let m = message.unwrap();
                assert!(
                    m.contains("A side is down") && m.contains("B side still capturing"),
                    "{m}"
                );
            }
            other => panic!("{other:?}"),
        }
        tb.send(TransportEvent::State {
            state: SessionState::Reconnecting,
            message: None,
        })
        .await
        .unwrap();
        tb.send(TransportEvent::State {
            state: SessionState::Connected,
            message: None,
        })
        .await
        .unwrap();
        let s1 = rx.recv().await.unwrap();
        assert!(
            matches!(s1, TransportEvent::State { state: SessionState::Reconnecting, ref message } if message.as_deref().unwrap().starts_with("both"))
        );
        let s2 = rx.recv().await.unwrap();
        assert!(matches!(
            s2,
            TransportEvent::State {
                state: SessionState::Reconnecting,
                ..
            }
        ));
        ta.send(TransportEvent::State {
            state: SessionState::Connected,
            message: None,
        })
        .await
        .unwrap();
        assert!(matches!(
            rx.recv().await.unwrap(),
            TransportEvent::State {
                state: SessionState::Connected,
                ..
            }
        ));
        drop((ta, tb));
        task.await.unwrap();
    }
}
