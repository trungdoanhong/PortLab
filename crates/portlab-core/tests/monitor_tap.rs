//! Serial tap tests (unix): two PTY pairs play the two receive-only adapters; the
//! test writes on their masters what each side of the link "transmits".
#![cfg(unix)]

mod monitor_util;

use monitor_util::*;
use portlab_core::*;
use std::time::Duration;

fn tap_cfg(a: &str, b: &str) -> SessionConfig {
    SessionConfig {
        name: None,
        transport: TransportConfig::SerialTap(SerialTapConfig {
            a: serial(a),
            b: serial(b),
            a_name: "Host".into(),
            b_name: "Meter".into(),
        }),
        framing: Framing::Delimiter {
            delimiter: b"\n".to_vec(),
            include: true,
            timeout_ms: Some(50),
        },
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tap_tags_sides_rejects_sends_and_survives_one_unplug() {
    let mut a = Pty::new();
    let mut b = Pty::new();
    let (mgr, mut rx) = manager();
    let id = mgr.open(tap_cfg(&a.path, &b.path)).await.unwrap();
    a.close_slave();
    b.close_slave();
    let info = mgr.info(id).unwrap();
    assert_eq!(info.state, SessionState::Connected);
    assert_eq!(info.peers, vec!["Host".to_string(), "Meter".to_string()]);
    assert!(info.name.starts_with("Tap "), "{}", info.name);

    // Interleaved partial lines: framing is per side, so lines never mix.
    fd_write_all(a.master, b"READ ");
    fd_write_all(b.master, b"23.");
    tokio::time::sleep(Duration::from_millis(10)).await;
    fd_write_all(a.master, b"TEMP\n");
    fd_write_all(b.master, b"5 C\n");
    wait_rx_bytes(&mgr, id, 17).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let frames = all_frames(&mgr, id);
    let lines: Vec<(String, String)> = frames
        .iter()
        .map(|f| {
            (
                f.peer.clone().unwrap(),
                String::from_utf8_lossy(&f.data).into_owned(),
            )
        })
        .collect();
    assert!(
        lines.contains(&("Host".into(), "READ TEMP\n".into())),
        "{lines:?}"
    );
    assert!(
        lines.contains(&("Meter".into(), "23.5 C\n".into())),
        "{lines:?}"
    );
    assert!(frames.windows(2).all(|w| w[0].seq < w[1].seq));
    assert!(frames.iter().all(|f| f.dir == Direction::Rx));

    // Read-only: sends and control lines are refused.
    let err = mgr
        .send_bytes(id, b"x".to_vec(), Target::All)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidConfig);
    assert!(err.message.contains("read-only"), "{}", err.message);
    let err = mgr
        .send_bytes(
            id,
            b"x".to_vec(),
            Target::Peer {
                addr: "Host".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidConfig);
    assert_eq!(
        mgr.set_signals(id, Some(true), None)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidConfig
    );

    // Adapter A is unplugged: the session says which side is down, B keeps capturing.
    a.close_master();
    let ev = wait_event(&mut rx, "reconnecting", |e| {
        matches!(e, Event::State { session, state: SessionState::Reconnecting, .. } if *session == id)
    })
    .await;
    let Event::State { message, .. } = ev else {
        unreachable!()
    };
    let message = message.unwrap_or_default();
    assert!(message.contains("Host side is down"), "{message}");
    assert!(message.contains("Meter side still capturing"), "{message}");
    assert_eq!(mgr.info(id).unwrap().state, SessionState::Reconnecting);

    let before = mgr.info(id).unwrap().stats.rx_bytes;
    fd_write_all(b.master, b"still here\n");
    wait_rx_bytes(&mgr, id, before + 11).await;
    let ev = wait_event(&mut rx, "frame from B", |e| {
        matches!(e, Event::Frame(f) if f.session == id && f.peer.as_deref() == Some("Meter") && f.data.ends_with(b"here\n"))
    })
    .await;
    assert!(matches!(ev, Event::Frame(_)));

    mgr.close(id).await.unwrap();
    assert!(mgr.list().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tap_validation_and_busy_ports() {
    let mut a = Pty::new();
    let b = Pty::new();
    let (mgr, _rx) = manager();

    // Same adapter twice / same names / empty name.
    let err = mgr.open(tap_cfg(&a.path, &a.path)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidConfig);
    let mut cfg = tap_cfg(&a.path, &b.path);
    if let TransportConfig::SerialTap(c) = &mut cfg.transport {
        c.b_name = " host ".into();
    }
    assert_eq!(
        mgr.open(cfg.clone()).await.unwrap_err().code,
        ErrorCode::InvalidConfig
    );
    if let TransportConfig::SerialTap(c) = &mut cfg.transport {
        c.b_name = "  ".into();
    }
    assert_eq!(
        mgr.open(cfg).await.unwrap_err().code,
        ErrorCode::InvalidConfig
    );

    // An adapter already open in another session.
    let serial_id = mgr
        .open(SessionConfig {
            name: None,
            transport: TransportConfig::Serial(serial(&a.path)),
            framing: Framing::None,
        })
        .await
        .unwrap();
    a.close_slave();
    let err = mgr.open(tap_cfg(&a.path, &b.path)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::PortBusy);
    assert_eq!(mgr.session_using_port(&a.path), Some(serial_id));
    mgr.close(serial_id).await.unwrap();
    assert_eq!(mgr.session_using_port(&a.path), None);
}
