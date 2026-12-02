//! Serial share (COM → network) tests (unix): the "device" is a PTY pair whose
//! slave the session opens; network peers are localhost TCP sockets.
#![cfg(unix)]

mod monitor_util;
mod share_util;

use monitor_util::*;
use portlab_core::*;
use share_util::*;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpSocket, TcpStream};

fn send(id: SessionId, data: &str, target: Target) -> SendRequest {
    SendRequest {
        session: id,
        payload: Payload {
            data: data.into(),
            ..Default::default()
        },
        target,
    }
}

fn peer(addr: &str) -> Target {
    Target::Peer { addr: addr.into() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn server_mode_two_clients_byte_exact_and_tagged() {
    let mut dev = Pty::new();
    let (mgr, _rx) = manager();
    let id = mgr
        .open(serial_share(&dev.path, tcp_server(0), false))
        .await
        .unwrap();
    dev.close_slave();
    let info = mgr.info(id).unwrap();
    assert_eq!(info.state, SessionState::Connected);
    assert_eq!(info.peers, vec!["Device".to_string()]);
    assert!(info.name.starts_with("Share "), "{}", info.name);
    let port = listen_port(&info);
    assert_ne!(port, 0);

    let mut a = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let mut b = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let addr_a = a.local_addr().unwrap().to_string();
    let addr_b = b.local_addr().unwrap().to_string();
    wait_peers(&mgr, id, 3).await;
    let peers = mgr.info(id).unwrap().peers;
    assert!(
        peers.contains(&addr_a) && peers.contains(&addr_b),
        "{peers:?}"
    );

    // Device → every client, byte-exact (0xFF included: raw mode, no escaping).
    const N: usize = 256 * 1024;
    let to_clients = pattern(N, 7, 256);
    let mfd = dev.master;
    let w = {
        let d = to_clients.clone();
        std::thread::spawn(move || fd_write_all(mfd, &d))
    };
    let (ra, rb) = tokio::join!(read_n(&mut a, N), read_n(&mut b, N));
    tokio::task::spawn_blocking(move || w.join().unwrap())
        .await
        .unwrap();
    assert!(ra == to_clients, "client A received different bytes");
    assert!(rb == to_clients, "client B received different bytes");

    // Each client → device, byte-exact.
    const M: usize = 64 * 1024;
    let from_a = pattern(M, 13, 251);
    let from_b = pattern(M, 17, 256);
    for (stream, data) in [(&mut a, &from_a), (&mut b, &from_b)] {
        stream.write_all(data).await.unwrap();
        let got =
            tokio::task::spawn_blocking(move || fd_read_exact(mfd, M, Duration::from_secs(20)))
                .await
                .unwrap();
        assert!(&got == data, "device received different bytes");
    }

    // Every chunk is recorded as RX tagged with its sender.
    wait_rx_bytes(&mgr, id, (N + 2 * M) as u64).await;
    let frames = all_frames(&mgr, id);
    assert!(data_of(&frames, Direction::Rx, "Device") == to_clients);
    assert!(data_of(&frames, Direction::Rx, &addr_a) == from_a);
    assert!(data_of(&frames, Direction::Rx, &addr_b) == from_b);

    // Injection: to the device by name, to one client, to every client.
    assert_eq!(mgr.send(&send(id, "dev", peer("device"))).await.unwrap(), 3);
    assert_eq!(fd_read_exact(mfd, 3, Duration::from_secs(5)), b"dev");
    assert_eq!(
        mgr.send(&send(id, "only-a", peer(&addr_a))).await.unwrap(),
        6
    );
    assert_eq!(read_n(&mut a, 6).await, b"only-a");
    assert_eq!(mgr.send(&send(id, "all", Target::All)).await.unwrap(), 3);
    assert_eq!(read_n(&mut a, 3).await, b"all");
    assert_eq!(read_n(&mut b, 3).await, b"all"); // B never saw "only-a"
    let err = mgr
        .send(&send(id, "x", peer("10.9.9.9:1")))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Disconnected);
    let tx: Vec<(Option<String>, Vec<u8>)> = all_frames(&mgr, id)
        .into_iter()
        .filter(|f| f.dir == Direction::Tx)
        .map(|f| (f.peer, f.data))
        .collect();
    assert_eq!(
        tx,
        vec![
            (Some("Device".into()), b"dev".to_vec()),
            (Some(addr_a.clone()), b"only-a".to_vec()),
            (None, b"all".to_vec()),
        ]
    );

    // A client leaving is reported; closing frees the TCP port.
    drop(a);
    wait_peers(&mgr, id, 2).await;
    mgr.close(id).await.unwrap();
    drop(b);
    TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("port released on close");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stalled_client_is_dropped_without_blocking_the_other() {
    let mut dev = Pty::new();
    let (mgr, mut rx) = manager();
    let id = mgr
        .open(serial_share(&dev.path, tcp_server(0), false))
        .await
        .unwrap();
    dev.close_slave();
    let port = listen_port(&mgr.info(id).unwrap());

    let mut good = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    // A client with a tiny receive buffer that never reads.
    let sock = TcpSocket::new_v4().unwrap();
    sock.set_recv_buffer_size(4096).unwrap();
    let stalled = sock
        .connect(format!("127.0.0.1:{port}").parse().unwrap())
        .await
        .unwrap();
    let stalled_addr = stalled.local_addr().unwrap().to_string();
    wait_peers(&mgr, id, 3).await;

    const N: usize = 12 * 1024 * 1024;
    let data = pattern(N, 31, 253);
    let mfd = dev.master;
    let w = {
        let d = data.clone();
        std::thread::spawn(move || {
            for chunk in d.chunks(16 * 1024) {
                fd_write_all(mfd, chunk);
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    let got = read_n(&mut good, N).await;
    tokio::task::spawn_blocking(move || w.join().unwrap())
        .await
        .unwrap();
    assert!(got == data, "the reading client received different bytes");

    let ev = wait_event(&mut rx, "lag notice", |e| {
        matches!(e, Event::Notice { session, message } if *session == id && message.contains(&stalled_addr))
    })
    .await;
    let Event::Notice { message, .. } = ev else {
        unreachable!()
    };
    assert!(message.contains("not reading fast enough"), "{message}");
    wait_peers(&mgr, id, 2).await;
    assert!(!mgr.info(id).unwrap().peers.contains(&stalled_addr));
    drop(stalled);
    mgr.close(id).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn client_mode_reconnects_while_the_serial_side_keeps_capturing() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let remote = format!("127.0.0.1:{port}");
    let mut dev = Pty::new();
    let (mgr, _rx) = manager();
    let id = mgr
        .open(serial_share(&dev.path, tcp_client(port), false))
        .await
        .unwrap();
    dev.close_slave();
    let mfd = dev.master;

    let (mut s1, _) = tokio::time::timeout(WAIT, listener.accept())
        .await
        .unwrap()
        .unwrap();
    wait_state(&mgr, id, SessionState::Connected).await;
    wait_peers(&mgr, id, 2).await;
    assert_eq!(
        mgr.info(id).unwrap().peers,
        vec!["Device".to_string(), remote.clone()]
    );
    fd_write_all(mfd, b"hello");
    assert_eq!(read_n(&mut s1, 5).await, b"hello");
    s1.write_all(b"abc").await.unwrap();
    assert_eq!(fd_read_exact(mfd, 3, Duration::from_secs(5)), b"abc");

    // The remote goes away: the session reconnects, the serial side keeps capturing.
    drop(s1);
    drop(listener);
    wait_state(&mgr, id, SessionState::Reconnecting).await;
    fd_write_all(mfd, b"while-down");
    wait_rx_bytes(&mgr, id, 5 + 3 + 10).await;
    let frames = all_frames(&mgr, id);
    assert_eq!(
        data_of(&frames, Direction::Rx, "Device"),
        b"hellowhile-down"
    );
    assert_eq!(data_of(&frames, Direction::Rx, &remote), b"abc");
    let info = mgr.info(id).unwrap();
    assert_eq!(info.state, SessionState::Reconnecting);
    assert_eq!(info.peers, vec!["Device".to_string()]);

    // The remote comes back on the same port.
    let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    let (mut s2, _) = tokio::time::timeout(WAIT, listener.accept())
        .await
        .unwrap()
        .unwrap();
    wait_state(&mgr, id, SessionState::Connected).await;
    wait_peers(&mgr, id, 2).await;
    fd_write_all(mfd, b"again");
    assert_eq!(read_n(&mut s2, 5).await, b"again");
    s2.write_all(b"xyz").await.unwrap();
    assert_eq!(fd_read_exact(mfd, 3, Duration::from_secs(5)), b"xyz");
    mgr.close(id).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn share_validation_busy_ports_and_addresses() {
    let mut dev = Pty::new();
    let (mgr, _rx) = manager();
    let id = mgr
        .open(serial_share(&dev.path, tcp_server(0), false))
        .await
        .unwrap();
    dev.close_slave();
    let port = listen_port(&mgr.info(id).unwrap());

    // The shared port is busy for other sessions.
    let err = mgr
        .open(SessionConfig {
            name: None,
            transport: TransportConfig::Serial(serial(&dev.path)),
            framing: Framing::None,
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::PortBusy);
    assert_eq!(mgr.session_using_port(&dev.path), Some(id));
    assert_eq!(
        transport::ports_used(&mgr.info(id).unwrap().config.transport),
        vec![dev.path.clone()]
    );

    // The TCP port is in use: another share (or TCP server) cannot listen on it.
    let mut dev2 = Pty::new();
    let err = mgr
        .open(serial_share(&dev2.path, tcp_server(port), false))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::AddressInUse);
    let err = mgr
        .open(SessionConfig {
            name: None,
            transport: TransportConfig::TcpServer(TcpServerConfig {
                bind: "0.0.0.0".into(),
                port,
                max_clients: 1,
            }),
            framing: Framing::None,
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::AddressInUse);
    // A port held by another program is reported by the OS bind.
    let other = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let err = mgr
        .open(serial_share(
            &dev2.path,
            tcp_server(other.local_addr().unwrap().port()),
            false,
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::AddressInUse);
    dev2.close_slave();

    // Bad configurations.
    let mut cfg = serial_share(&dev.path, tcp_server(0), false);
    if let TransportConfig::SerialShare(c) = &mut cfg.transport {
        c.local_name = "  ".into();
    }
    assert_eq!(
        mgr.open(cfg).await.unwrap_err().code,
        ErrorCode::InvalidConfig
    );
    for bad in ["All", "@local", "10.0.0.1:502"] {
        let mut cfg = serial_share("/dev/x", tcp_server(0), false);
        if let TransportConfig::SerialShare(c) = &mut cfg.transport {
            c.local_name = bad.into();
        }
        assert_eq!(
            mgr.open(cfg).await.unwrap_err().code,
            ErrorCode::InvalidConfig,
            "{bad}"
        );
    }
    let cfg = serial_share(
        "/dev/x",
        ShareNet::TcpClient {
            host: " ".into(),
            port: 1,
            reconnect_interval_ms: 100,
        },
        false,
    );
    assert_eq!(
        mgr.open(cfg).await.unwrap_err().code,
        ErrorCode::InvalidConfig
    );
    let cfg = serial_share(
        "/dev/x",
        ShareNet::TcpServer {
            bind: "127.0.0.1".into(),
            port: 0,
            max_clients: 0,
        },
        false,
    );
    assert_eq!(
        mgr.open(cfg).await.unwrap_err().code,
        ErrorCode::InvalidConfig
    );
    // A missing device is reported directly and nothing keeps listening.
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let free_port = free.local_addr().unwrap().port();
    drop(free);
    let err = mgr
        .open(serial_share(
            "/dev/portlab-no-such-port",
            tcp_server(free_port),
            false,
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    TcpListener::bind(("127.0.0.1", free_port))
        .await
        .expect("listener released after a failed open");

    // max_clients: the extra client is rejected with an error event.
    let mut dev3 = Pty::new();
    let mut cfg = serial_share(&dev3.path, tcp_server(0), false);
    if let TransportConfig::SerialShare(c) = &mut cfg.transport {
        c.net = ShareNet::TcpServer {
            bind: "127.0.0.1".into(),
            port: 0,
            max_clients: 1,
        };
    }
    let id3 = mgr.open(cfg).await.unwrap();
    dev3.close_slave();
    let p3 = listen_port(&mgr.info(id3).unwrap());
    let _c1 = TcpStream::connect(("127.0.0.1", p3)).await.unwrap();
    wait_peers(&mgr, id3, 2).await;
    let _c2 = TcpStream::connect(("127.0.0.1", p3)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(mgr.info(id3).unwrap().peers.len(), 2);
    assert!(mgr.info(id3).unwrap().stats.errors >= 1);

    mgr.close(id3).await.unwrap();
    mgr.close(id).await.unwrap();
}
