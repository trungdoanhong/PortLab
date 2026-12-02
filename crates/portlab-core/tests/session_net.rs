//! SessionManager integration tests over real loopback sockets:
//! TCP client <-> TCP server, auto-reconnect, UDP, framing, repeat, send_file,
//! log query and file logging.

use portlab_core::session::SessionManager;
use portlab_core::*;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::time::{timeout, Instant};

const WAIT: Duration = Duration::from_secs(10);

fn manager() -> (Arc<SessionManager>, broadcast::Receiver<Event>) {
    let bus = Bus::new();
    let rx = bus.subscribe();
    (SessionManager::new(bus, 10_000), rx)
}

fn session_cfg(transport: TransportConfig, framing: Framing) -> SessionConfig {
    SessionConfig {
        name: None,
        transport,
        framing,
    }
}

fn server_cfg(port: u16) -> SessionConfig {
    session_cfg(
        TransportConfig::TcpServer(TcpServerConfig {
            bind: "127.0.0.1".into(),
            port,
            max_clients: 8,
        }),
        Framing::None,
    )
}

fn client_cfg(port: u16, auto_reconnect: bool) -> SessionConfig {
    session_cfg(
        TransportConfig::TcpClient(TcpClientConfig {
            host: "127.0.0.1".into(),
            port,
            auto_reconnect,
            reconnect_interval_ms: 150,
            connect_timeout_ms: 2000,
        }),
        Framing::None,
    )
}

fn udp_cfg(remote_port: Option<u16>) -> SessionConfig {
    session_cfg(
        TransportConfig::Udp(UdpConfig {
            bind: "127.0.0.1".into(),
            local_port: 0,
            remote_host: remote_port.map(|_| "127.0.0.1".to_string()),
            remote_port,
            broadcast: false,
        }),
        Framing::Timeout { ms: 1000 },
    )
}

fn local_port(mgr: &SessionManager, id: SessionId) -> u16 {
    match mgr.info(id).expect("session exists").config.transport {
        TransportConfig::TcpServer(c) => c.port,
        TransportConfig::Udp(c) => c.local_port,
        other => panic!("no local port for {other:?}"),
    }
}

fn ascii(session: SessionId, text: &str, target: Target) -> SendRequest {
    SendRequest {
        session,
        payload: Payload {
            data: text.into(),
            ..Default::default()
        },
        target,
    }
}

/// Waits for the first event matching `pred`.
async fn wait_event(
    rx: &mut broadcast::Receiver<Event>,
    what: &str,
    mut pred: impl FnMut(&Event) -> bool,
) -> Event {
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match timeout(left, rx.recv()).await {
            Ok(Ok(ev)) if pred(&ev) => return ev,
            Ok(Ok(_)) => {}
            Ok(Err(broadcast::error::RecvError::Lagged(n))) => panic!("test receiver lagged {n}"),
            Ok(Err(e)) => panic!("bus closed: {e}"),
            Err(_) => panic!("timed out waiting for {what}"),
        }
    }
}

async fn wait_state(rx: &mut broadcast::Receiver<Event>, id: SessionId, want: SessionState) {
    wait_event(
        rx,
        &format!("session {id} state {want:?}"),
        |e| matches!(e, Event::State { session, state, .. } if *session == id && *state == want),
    )
    .await;
}

async fn wait_peer_connected(rx: &mut broadcast::Receiver<Event>, id: SessionId) -> String {
    match wait_event(
        rx,
        "peer connected",
        |e| matches!(e, Event::PeerConnected { session, .. } if *session == id),
    )
    .await
    {
        Event::PeerConnected { peer, .. } => peer,
        _ => unreachable!(),
    }
}

/// Collects RX frames of `id` until `n` bytes arrived. Returns (bytes, frames).
async fn collect_rx(
    rx: &mut broadcast::Receiver<Event>,
    id: SessionId,
    n: usize,
) -> (Vec<u8>, Vec<Frame>) {
    let mut data = Vec::new();
    let mut frames = Vec::new();
    while data.len() < n {
        if let Event::Frame(f) = wait_event(
            rx,
            &format!("{n} rx bytes on {id}"),
            |e| matches!(e, Event::Frame(f) if f.session == id && f.dir == Direction::Rx),
        )
        .await
        {
            data.extend_from_slice(&f.data);
            frames.push(f);
        }
    }
    (data, frames)
}

/// Asserts no RX frame for `id` arrives within `dur`.
async fn assert_no_rx(rx: &mut broadcast::Receiver<Event>, id: SessionId, dur: Duration) {
    let deadline = Instant::now() + dur;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match timeout(left, rx.recv()).await {
            Err(_) => return,
            Ok(Ok(Event::Frame(f))) if f.session == id && f.dir == Direction::Rx => {
                panic!(
                    "unexpected rx on {id}: {:?}",
                    String::from_utf8_lossy(&f.data)
                )
            }
            Ok(_) => {}
        }
    }
}

/// Server + one connected client. Returns (server, client, server-side peer addr).
async fn connected_pair(
    mgr: &SessionManager,
    rx: &mut broadcast::Receiver<Event>,
) -> (SessionId, SessionId, String) {
    let server = mgr.open(server_cfg(0)).await.expect("server opens");
    let port = local_port(mgr, server);
    assert_ne!(port, 0, "actual port is reported in the config");
    let client = mgr
        .open(client_cfg(port, false))
        .await
        .expect("client opens");
    let peer = wait_client_and_peer(rx, client, server).await;
    (server, client, peer)
}

/// Waits until `client` is Connected and `server` reported the new peer, in any
/// order (the two sessions race). Returns the peer address seen by the server.
async fn wait_client_and_peer(
    rx: &mut broadcast::Receiver<Event>,
    client: SessionId,
    server: SessionId,
) -> String {
    let mut connected = false;
    let mut peer = None;
    while !connected || peer.is_none() {
        match wait_event(rx, "client connected + server peer", |e| {
            matches!(e, Event::State { session, state: SessionState::Connected, .. } if *session == client)
                || matches!(e, Event::PeerConnected { session, .. } if *session == server)
        })
        .await
        {
            Event::PeerConnected { peer: p, .. } => peer = Some(p),
            _ => connected = true,
        }
    }
    peer.unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tcp_loopback_both_directions() {
    let (mgr, mut rx) = manager();
    let (server, client, peer) = connected_pair(&mgr, &mut rx).await;
    assert_eq!(mgr.info(server).unwrap().peers, vec![peer.clone()]);

    let n = mgr
        .send(&ascii(client, "hello server", Target::All))
        .await
        .unwrap();
    assert_eq!(n, 12);
    let (got, frames) = collect_rx(&mut rx, server, 12).await;
    assert_eq!(got, b"hello server");
    assert_eq!(frames[0].peer.as_deref(), Some(peer.as_str()));

    mgr.send(&ascii(server, "hello client", Target::All))
        .await
        .unwrap();
    let (got, frames) = collect_rx(&mut rx, client, 12).await;
    assert_eq!(got, b"hello client");
    assert_eq!(frames[0].peer, None);

    // Seq is shared by TX and RX, starts at 1, strictly increasing.
    let log = mgr
        .log_query(&LogQuery {
            session: client,
            after_seq: None,
            before_seq: None,
            limit: 100,
            filter: None,
        })
        .unwrap();
    assert!(log.len() >= 2);
    assert_eq!(log[0].seq, 1);
    assert_eq!(log[0].dir, Direction::Tx);
    assert!(log.windows(2).all(|w| w[1].seq == w[0].seq + 1));

    mgr.close(client).await.unwrap();
    // Client Closed and the server's PeerDisconnected race; accept either order.
    let (mut closed, mut gone) = (false, false);
    while !(closed && gone) {
        match wait_event(&mut rx, "client closed + peer disconnected", |e| {
            matches!(e, Event::State { session, state: SessionState::Closed, .. } if *session == client)
                || matches!(e, Event::PeerDisconnected { session, .. } if *session == server)
        })
        .await
        {
            Event::PeerDisconnected { peer: p, .. } => {
                assert_eq!(p, peer);
                gone = true;
            }
            _ => closed = true,
        }
    }
    assert!(mgr.info(server).unwrap().peers.is_empty());
    assert!(mgr.info(client).is_none());
    let err = mgr
        .send(&ascii(client, "x", Target::All))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    mgr.close_all().await;
    assert!(mgr.list().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tcp_server_multi_client_and_peer_target() {
    let (mgr, mut rx) = manager();
    let (server, c1, peer1) = connected_pair(&mgr, &mut rx).await;
    let port = local_port(&mgr, server);
    let c2 = mgr.open(client_cfg(port, false)).await.unwrap();
    let peer2 = wait_client_and_peer(&mut rx, c2, server).await;
    assert_ne!(peer1, peer2);
    assert_eq!(mgr.info(server).unwrap().peers.len(), 2);

    // Target::Peer reaches only that client; the TX frame names the peer.
    mgr.send(&ascii(
        server,
        "only-two",
        Target::Peer {
            addr: peer2.clone(),
        },
    ))
    .await
    .unwrap();
    let (got, _) = collect_rx(&mut rx, c2, 8).await;
    assert_eq!(got, b"only-two");
    let tx = mgr
        .log_query(&LogQuery {
            session: server,
            after_seq: None,
            before_seq: None,
            limit: 10,
            filter: None,
        })
        .unwrap();
    let last = tx.last().unwrap();
    assert_eq!(last.dir, Direction::Tx);
    assert_eq!(last.peer.as_deref(), Some(peer2.as_str()));

    // Target::All broadcasts.
    let mut rx2 = rx.resubscribe();
    mgr.send(&ascii(server, "all", Target::All)).await.unwrap();
    let (got1, _) = collect_rx(&mut rx, c1, 3).await;
    let (got2, _) = collect_rx(&mut rx2, c2, 3).await;
    assert_eq!(got1, b"all");
    assert_eq!(got2, b"all");

    // Client 1 never saw "only-two".
    let c1_log = mgr
        .log_query(&LogQuery {
            session: c1,
            after_seq: None,
            before_seq: None,
            limit: 100,
            filter: None,
        })
        .unwrap();
    let c1_rx: Vec<u8> = c1_log
        .iter()
        .filter(|f| f.dir == Direction::Rx)
        .flat_map(|f| f.data.clone())
        .collect();
    assert_eq!(c1_rx, b"all");

    // Unknown peer → error, nothing sent.
    let err = mgr
        .send(&ascii(
            server,
            "x",
            Target::Peer {
                addr: "127.0.0.1:1".into(),
            },
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Disconnected);

    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tcp_server_enforces_max_clients() {
    let (mgr, mut rx) = manager();
    let mut cfg = server_cfg(0);
    if let TransportConfig::TcpServer(c) = &mut cfg.transport {
        c.max_clients = 1;
    }
    let server = mgr.open(cfg).await.unwrap();
    let port = local_port(&mgr, server);
    let c1 = mgr.open(client_cfg(port, false)).await.unwrap();
    wait_client_and_peer(&mut rx, c1, server).await;
    let _c2 = mgr.open(client_cfg(port, false)).await.unwrap();
    wait_event(
        &mut rx,
        "rejection error",
        |e| matches!(e, Event::Error { session: Some(s), .. } if *s == server),
    )
    .await;
    assert_eq!(mgr.info(server).unwrap().peers.len(), 1);
    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tcp_client_reconnects_after_server_restart() {
    let (mgr, mut rx) = manager();
    let server = mgr.open(server_cfg(0)).await.unwrap();
    let port = local_port(&mgr, server);
    let client = mgr.open(client_cfg(port, true)).await.unwrap();
    wait_state(&mut rx, client, SessionState::Connected).await;

    mgr.close(server).await.unwrap();
    wait_event(&mut rx, "disconnect error", |e| {
        matches!(e, Event::Error { session: Some(s), code: ErrorCode::Disconnected, .. } if *s == client)
    })
    .await;
    wait_state(&mut rx, client, SessionState::Reconnecting).await;
    assert_eq!(mgr.info(client).unwrap().state, SessionState::Reconnecting);
    let err = mgr
        .send(&ascii(client, "x", Target::All))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Disconnected);

    // Let a few retries fail, then bring the server back on the same port.
    tokio::time::sleep(Duration::from_millis(400)).await;
    let server2 = mgr.open(server_cfg(port)).await.expect("rebind same port");
    wait_client_and_peer(&mut rx, client, server2).await;
    mgr.send(&ascii(client, "back", Target::All)).await.unwrap();
    let (got, _) = collect_rx(&mut rx, server2, 4).await;
    assert_eq!(got, b"back");
    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tcp_client_without_reconnect_reports_error_state() {
    let (mgr, mut rx) = manager();
    // Grab a free port, then release it so the connect is refused.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let client = mgr.open(client_cfg(port, false)).await.unwrap();
    assert_eq!(mgr.info(client).unwrap().state, SessionState::Connecting);
    // Windows retries SYNs to a closed localhost port for ~2 s before refusing,
    // so the 2 s connect timeout can fire first there.
    wait_event(&mut rx, "refused", |e| {
        matches!(e, Event::Error { session: Some(s), code: ErrorCode::ConnectionRefused | ErrorCode::Timeout, .. } if *s == client)
    })
    .await;
    wait_state(&mut rx, client, SessionState::Error).await;
    mgr.close(client).await.unwrap();
    wait_state(&mut rx, client, SessionState::Closed).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn open_errors_are_returned_and_no_session_is_created() {
    let (mgr, _rx) = manager();
    let server = mgr.open(server_cfg(0)).await.unwrap();
    let port = local_port(&mgr, server);
    let err = mgr.open(server_cfg(port)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::AddressInUse);
    assert_eq!(mgr.list().len(), 1);

    let err = mgr
        .open(session_cfg(
            TransportConfig::Serial(SerialConfig {
                port: "/dev/portlab-does-not-exist".into(),
                baud: 115_200,
                data_bits: 8,
                parity: Parity::None,
                stop_bits: 1,
                flow: FlowControl::None,
                dtr: None,
                rts: None,
            }),
            Framing::None,
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound, "{err}");

    let err = mgr
        .open(session_cfg(
            TransportConfig::Serial(SerialConfig {
                port: "COM1".into(),
                baud: 9600,
                data_bits: 9,
                parity: Parity::None,
                stop_bits: 1,
                flow: FlowControl::None,
                dtr: None,
                rts: None,
            }),
            Framing::None,
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidConfig);
    assert_eq!(mgr.list().len(), 1);

    // Serial-only operations on a TCP session.
    let err = mgr.send_break(server, 100).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidConfig);
    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bad_payload_is_rejected_and_nothing_is_sent() {
    let (mgr, mut rx) = manager();
    let (server, client, _) = connected_pair(&mgr, &mut rx).await;
    let req = SendRequest {
        session: client,
        payload: Payload {
            data: "01 0G".into(),
            format: DataFormat::Hex,
            ..Default::default()
        },
        target: Target::All,
    };
    let err = mgr.send(&req).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidInput);
    assert_no_rx(&mut rx, server, Duration::from_millis(200)).await;
    let log = mgr
        .log_query(&LogQuery {
            session: client,
            after_seq: None,
            before_seq: None,
            limit: 10,
            filter: None,
        })
        .unwrap();
    assert!(log.is_empty());

    // Hex + checksum + line ending go out exactly as encoded.
    let req = SendRequest {
        session: client,
        payload: Payload {
            data: "01 03".into(),
            format: DataFormat::Hex,
            checksum: Checksum::None,
            line_ending: LineEnding::Crlf,
        },
        target: Target::All,
    };
    assert_eq!(mgr.send(&req).await.unwrap(), 4);
    let (got, _) = collect_rx(&mut rx, server, 4).await;
    assert_eq!(got, vec![0x01, 0x03, b'\r', b'\n']);
    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn udp_send_receive_with_peer_addresses() {
    let (mgr, mut rx) = manager();
    let a = mgr.open(udp_cfg(None)).await.unwrap();
    let a_port = local_port(&mgr, a);
    let b = mgr.open(udp_cfg(Some(a_port))).await.unwrap();
    let b_port = local_port(&mgr, b);
    let b_addr = format!("127.0.0.1:{b_port}");
    let a_addr = format!("127.0.0.1:{a_port}");

    // Target::All → configured remote.
    mgr.send(&ascii(b, "ping", Target::All)).await.unwrap();
    let peer = wait_peer_connected(&mut rx, a).await;
    assert_eq!(peer, b_addr);
    let (got, frames) = collect_rx(&mut rx, a, 4).await;
    assert_eq!(got, b"ping");
    assert_eq!(frames[0].peer.as_deref(), Some(b_addr.as_str()));
    assert_eq!(mgr.info(a).unwrap().peers, vec![b_addr.clone()]);

    // TX frame of B names the destination.
    let b_log = mgr
        .log_query(&LogQuery {
            session: b,
            after_seq: None,
            before_seq: None,
            limit: 10,
            filter: None,
        })
        .unwrap();
    assert_eq!(b_log[0].peer.as_deref(), Some(a_addr.as_str()));

    // Target::Peer → that address.
    mgr.send(&ascii(
        a,
        "pong",
        Target::Peer {
            addr: b_addr.clone(),
        },
    ))
    .await
    .unwrap();
    let (got, frames) = collect_rx(&mut rx, b, 4).await;
    assert_eq!(got, b"pong");
    assert_eq!(frames[0].peer.as_deref(), Some(a_addr.as_str()));

    // No remote configured → InvalidConfig.
    let err = mgr.send(&ascii(a, "x", Target::All)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidConfig);

    // Each datagram is its own frame even with a long timeout framing (1 s):
    // both arrive well before the timeout would fire.
    let start = Instant::now();
    mgr.send(&ascii(b, "one", Target::All)).await.unwrap();
    mgr.send(&ascii(b, "two", Target::All)).await.unwrap();
    let (got, frames) = collect_rx(&mut rx, a, 6).await;
    assert_eq!(got, b"onetwo");
    assert_eq!(frames.len(), 2);
    assert!(start.elapsed() < Duration::from_millis(900));
    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn framing_delimiter_and_set_framing_flush() {
    let (mgr, mut rx) = manager();
    let (server, client, _) = connected_pair(&mgr, &mut rx).await;
    mgr.set_framing(
        server,
        Framing::Delimiter {
            delimiter: b"\n".to_vec(),
            include: true,
            timeout_ms: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        mgr.info(server).unwrap().config.framing,
        Framing::Delimiter { .. }
    ));

    mgr.send_bytes(client, b"abc\ndef\nxy".to_vec(), Target::All)
        .await
        .unwrap();
    let (_, frames) = collect_rx(&mut rx, server, 8).await;
    let texts: Vec<&[u8]> = frames.iter().map(|f| f.data.as_slice()).collect();
    assert_eq!(texts, vec![&b"abc\n"[..], &b"def\n"[..]]);
    // "xy" stays pending (no timeout configured)…
    assert_no_rx(&mut rx, server, Duration::from_millis(150)).await;
    // …until the framing changes, which flushes it first.
    mgr.set_framing(server, Framing::None).await.unwrap();
    let (got, _) = collect_rx(&mut rx, server, 2).await;
    assert_eq!(got, b"xy");
    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn framing_timeout_fires_without_new_data() {
    let (mgr, mut rx) = manager();
    let (server, client, _) = connected_pair(&mgr, &mut rx).await;
    mgr.set_framing(server, Framing::Timeout { ms: 60 })
        .await
        .unwrap();
    let sent_at = Instant::now();
    mgr.send_bytes(client, b"12".to_vec(), Target::All)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    mgr.send_bytes(client, b"34".to_vec(), Target::All)
        .await
        .unwrap();
    let (got, frames) = collect_rx(&mut rx, server, 4).await;
    assert_eq!(got, b"1234");
    assert_eq!(
        frames.len(),
        1,
        "bytes within the silence window form one frame"
    );
    let elapsed = sent_at.elapsed();
    assert!(elapsed >= Duration::from_millis(60), "{elapsed:?}");
    assert!(elapsed < Duration::from_millis(1000), "{elapsed:?}");

    // Delimiter with a timeout flushes a partial line after the silence.
    mgr.set_framing(
        server,
        Framing::Delimiter {
            delimiter: b"\r\n".to_vec(),
            include: false,
            timeout_ms: Some(50),
        },
    )
    .await
    .unwrap();
    mgr.send_bytes(client, b"line\r\npartial".to_vec(), Target::All)
        .await
        .unwrap();
    let (got, frames) = collect_rx(&mut rx, server, 11).await;
    assert_eq!(got, b"linepartial");
    assert_eq!(frames.len(), 2);
    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_with_count_and_stop() {
    let (mgr, mut rx) = manager();
    let (server, client, _) = connected_pair(&mgr, &mut rx).await;
    let job = mgr
        .start_repeat(RepeatRequest {
            send: ascii(client, "ping;", Target::All),
            interval_ms: 20,
            count: Some(5),
        })
        .unwrap();
    let mut rx2 = rx.resubscribe();
    let (got, _) = collect_rx(&mut rx, server, 25).await;
    assert_eq!(got, b"ping;ping;ping;ping;ping;");
    wait_event(
        &mut rx2,
        "repeat done",
        |e| matches!(e, Event::RepeatDone { job: j } if *j == job),
    )
    .await;
    assert_no_rx(&mut rx, server, Duration::from_millis(150)).await;
    assert_eq!(mgr.stop_repeat(job).unwrap_err().code, ErrorCode::NotFound);

    // Unbounded repeat stopped explicitly; job ids are unique.
    let job2 = mgr
        .start_repeat(RepeatRequest {
            send: ascii(client, "x", Target::All),
            interval_ms: 10,
            count: None,
        })
        .unwrap();
    assert_ne!(job, job2);
    tokio::time::sleep(Duration::from_millis(80)).await;
    mgr.stop_repeat(job2).unwrap();
    wait_event(
        &mut rx,
        "repeat 2 done",
        |e| matches!(e, Event::RepeatDone { job: j } if *j == job2),
    )
    .await;

    // A running repeat ends with RepeatDone when its session closes.
    let job3 = mgr
        .start_repeat(RepeatRequest {
            send: ascii(client, "y", Target::All),
            interval_ms: 10,
            count: None,
        })
        .unwrap();
    mgr.close(client).await.unwrap();
    wait_event(
        &mut rx,
        "repeat 3 done",
        |e| matches!(e, Event::RepeatDone { job: j } if *j == job3),
    )
    .await;

    // Validation errors are returned directly.
    let err = mgr
        .start_repeat(RepeatRequest {
            send: ascii(server, "z", Target::All),
            interval_ms: 0,
            count: None,
        })
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidInput);
    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn send_file_streams_all_chunks() {
    let (mgr, mut rx) = manager();
    let (server, client, _) = connected_pair(&mgr, &mut rx).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("payload.bin");
    let content: Vec<u8> = (0..10_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(&path, &content).unwrap();

    let mut done_rx = rx.resubscribe();
    let job = mgr
        .send_file(SendFileRequest {
            session: client,
            path: path.display().to_string(),
            chunk_size: 1000,
            delay_ms: 2,
            target: Target::All,
        })
        .unwrap();
    let (got, _) = collect_rx(&mut rx, server, content.len()).await;
    assert_eq!(got, content);
    wait_event(
        &mut done_rx,
        "send file done",
        |e| matches!(e, Event::RepeatDone { job: j } if *j == job),
    )
    .await;
    let tx_frames = mgr
        .log_query(&LogQuery {
            session: client,
            after_seq: None,
            before_seq: None,
            limit: 100,
            filter: None,
        })
        .unwrap();
    assert_eq!(tx_frames.len(), 10, "one TX frame per chunk");

    let err = mgr
        .send_file(SendFileRequest {
            session: client,
            path: dir.path().join("missing").display().to_string(),
            chunk_size: 256,
            delay_ms: 0,
            target: Target::All,
        })
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn log_query_clear_export_and_file_log() {
    let (mgr, mut rx) = manager();
    let (server, client, _) = connected_pair(&mgr, &mut rx).await;
    let dir = tempfile::tempdir().unwrap();
    let log_path = dir.path().join("live.txt");
    mgr.start_file_log(server, &log_path, LogFormat::Txt)
        .unwrap();
    assert_eq!(
        mgr.file_log_path(server).as_deref(),
        Some(log_path.display().to_string().as_str())
    );

    for i in 0..5 {
        mgr.send(&ascii(client, &format!("msg-{i}"), Target::All))
            .await
            .unwrap();
        collect_rx(&mut rx, server, 5).await;
    }
    mgr.send(&ascii(server, "reply", Target::All))
        .await
        .unwrap();
    collect_rx(&mut rx, client, 5).await;

    let all = mgr
        .log_query(&LogQuery {
            session: server,
            after_seq: None,
            before_seq: None,
            limit: 1000,
            filter: None,
        })
        .unwrap();
    assert_eq!(all.len(), 6);
    assert!(all[..5].iter().all(|f| f.dir == Direction::Rx));
    assert_eq!(all[5].dir, Direction::Tx);
    let seqs: Vec<u64> = all.iter().map(|f| f.seq).collect();
    assert_eq!(seqs, vec![1, 2, 3, 4, 5, 6]);

    let after = mgr
        .log_query(&LogQuery {
            session: server,
            after_seq: Some(3),
            before_seq: None,
            limit: 1000,
            filter: Some(LogFilter {
                pattern: "msg".into(),
                kind: MatchKind::Text,
                dir: Some(Direction::Rx),
                case_sensitive: false,
            }),
        })
        .unwrap();
    assert_eq!(after.iter().map(|f| f.seq).collect::<Vec<_>>(), vec![4, 5]);

    let export_path = dir.path().join("export.csv");
    assert_eq!(
        mgr.log_export(server, &export_path, LogFormat::Csv)
            .unwrap(),
        6
    );
    assert!(std::fs::metadata(&export_path).unwrap().len() > 0);

    mgr.stop_file_log(server).unwrap();
    assert_eq!(mgr.file_log_path(server), None);
    let text = std::fs::read_to_string(&log_path).unwrap();
    for i in 0..5 {
        assert!(text.contains(&format!("msg-{i}")), "{text}");
    }
    assert!(text.contains("reply"));

    mgr.log_clear(server).unwrap();
    let empty = mgr
        .log_query(&LogQuery {
            session: server,
            after_seq: None,
            before_seq: None,
            limit: 10,
            filter: None,
        })
        .unwrap();
    assert!(empty.is_empty());
    // Seq keeps counting after a clear.
    mgr.send(&ascii(server, "z", Target::All)).await.unwrap();
    let next = mgr
        .log_query(&LogQuery {
            session: server,
            after_seq: None,
            before_seq: None,
            limit: 10,
            filter: None,
        })
        .unwrap();
    assert_eq!(next[0].seq, 7);

    mgr.set_max_log_frames(2);
    for _ in 0..3 {
        mgr.send(&ascii(server, "w", Target::All)).await.unwrap();
    }
    let capped = mgr
        .log_query(&LogQuery {
            session: server,
            after_seq: None,
            before_seq: None,
            limit: 10,
            filter: None,
        })
        .unwrap();
    assert_eq!(capped.len(), 2);
    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn file_log_is_flushed_on_close() {
    let (mgr, mut rx) = manager();
    let (server, client, _) = connected_pair(&mgr, &mut rx).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("close.csv");
    mgr.start_file_log(client, &path, LogFormat::Csv).unwrap();
    mgr.send(&ascii(server, "data-on-close", Target::All))
        .await
        .unwrap();
    collect_rx(&mut rx, client, 13).await;
    mgr.close(client).await.unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.lines().count() >= 2, "header + one row: {text}");
    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stats_and_rename() {
    let (mgr, mut rx) = manager();
    let (server, client, _) = connected_pair(&mgr, &mut rx).await;
    mgr.send(&ascii(client, "12345", Target::All))
        .await
        .unwrap();
    collect_rx(&mut rx, server, 5).await;
    let ev = wait_event(
        &mut rx,
        "stats",
        |e| matches!(e, Event::Stats { session, .. } if *session == server),
    )
    .await;
    if let Event::Stats { stats, .. } = ev {
        assert_eq!(stats.rx_bytes, 5);
        assert_eq!(stats.rx_frames, 1);
    }
    let info = mgr.info(client).unwrap();
    assert_eq!(info.stats.tx_bytes, 5);
    assert_eq!(info.stats.tx_frames, 1);

    mgr.rename(client, "  Modem  ".into()).unwrap();
    assert_eq!(mgr.info(client).unwrap().name, "Modem");
    assert_eq!(
        mgr.rename(client, " ".into()).unwrap_err().code,
        ErrorCode::InvalidInput
    );
    assert_eq!(
        mgr.rename(999, "x".into()).unwrap_err().code,
        ErrorCode::NotFound
    );
    let ids: Vec<SessionId> = mgr.list().iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![server, client]);
    mgr.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn high_throughput_tcp_no_loss() {
    let (mgr, mut rx) = manager();
    let (server, client, _) = connected_pair(&mgr, &mut rx).await;
    // 2 MB in 4 KB writes, verified byte-for-byte on the other side.
    let total = 2 * 1024 * 1024;
    let data: Vec<u8> = (0..total).map(|i| (i % 253) as u8).collect();
    let sender = {
        let mgr = mgr.clone();
        let data = data.clone();
        tokio::spawn(async move {
            for chunk in data.chunks(4096) {
                mgr.send_bytes(client, chunk.to_vec(), Target::All)
                    .await
                    .unwrap();
            }
        })
    };
    let (got, _) = collect_rx(&mut rx, server, total).await;
    sender.await.unwrap();
    assert_eq!(got.len(), total);
    assert!(got == data, "received bytes differ");
    mgr.close_all().await;
}
