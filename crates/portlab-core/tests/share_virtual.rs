//! Virtual share (network → virtual COM) tests (unix): the "program" opens the
//! virtual port symlink, the remote is a localhost TCP socket.
#![cfg(unix)]

mod monitor_util;
mod share_util;

use monitor_util::*;
use portlab_core::*;
use share_util::*;
use std::path::Path;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn client_mode_program_and_remote_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let vp = dir.path().join("vport").display().to_string();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let remote = format!("127.0.0.1:{port}");
    let (mgr, _rx) = manager();
    let id = mgr
        .open(virtual_share(Some(&vp), tcp_client(port), false))
        .await
        .unwrap();
    let info = mgr.info(id).unwrap();
    assert_eq!(virtual_port_of(&info), vp);
    assert!(info.name.starts_with("Virtual port"), "{}", info.name);
    assert!(std::fs::read_link(&vp).unwrap().starts_with("/dev/"));
    let (mut srv, _) = tokio::time::timeout(WAIT, listener.accept())
        .await
        .unwrap()
        .unwrap();
    wait_state(&mgr, id, SessionState::Connected).await;
    wait_peers(&mgr, id, 2).await;
    assert_eq!(
        mgr.info(id).unwrap().peers,
        vec!["Program".to_string(), remote.clone()]
    );

    let prog = Program::open(&vp);
    const N: usize = 96 * 1024;
    let to_remote = pattern(N, 7, 256);
    let to_program = pattern(N, 11, 255);
    let pfd = prog.fd;
    let w = {
        let d = to_remote.clone();
        std::thread::spawn(move || fd_write_all(pfd, &d))
    };
    let r = std::thread::spawn(move || fd_read_exact(pfd, N, Duration::from_secs(30)));
    srv.write_all(&to_program).await.unwrap();
    let got_remote = read_n(&mut srv, N).await;
    let got_program = tokio::task::spawn_blocking(move || {
        w.join().unwrap();
        r.join().unwrap()
    })
    .await
    .unwrap();
    assert!(got_remote == to_remote, "remote received different bytes");
    assert!(
        got_program == to_program,
        "program received different bytes"
    );

    wait_rx_bytes(&mgr, id, 2 * N as u64).await;
    let frames = all_frames(&mgr, id);
    assert!(data_of(&frames, Direction::Rx, "Program") == to_remote);
    assert!(data_of(&frames, Direction::Rx, &remote) == to_program);

    // Injection both ways.
    let send = |data: &str, target: Target| SendRequest {
        session: id,
        payload: Payload {
            data: data.into(),
            ..Default::default()
        },
        target,
    };
    let to_prog = Target::Peer {
        addr: "Program".into(),
    };
    assert_eq!(mgr.send(&send("p!", to_prog)).await.unwrap(), 2);
    assert_eq!(fd_read_exact(pfd, 2, Duration::from_secs(5)), b"p!");
    assert_eq!(mgr.send(&send("r!", Target::All)).await.unwrap(), 2);
    assert_eq!(read_n(&mut srv, 2).await, b"r!");
    // No RFC 2217: DTR/RTS of a virtual port cannot reach the remote.
    assert_eq!(
        mgr.set_signals(id, Some(true), None)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidConfig
    );

    drop(prog);
    mgr.close(id).await.unwrap();
    assert!(
        std::fs::symlink_metadata(&vp).is_err(),
        "symlink removed on close"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn server_mode_with_a_connecting_client_and_default_path() {
    let (mgr, _rx) = manager();
    let id = mgr
        .open(virtual_share(None, tcp_server(0), false))
        .await
        .unwrap();
    let info = mgr.info(id).unwrap();
    assert_eq!(info.state, SessionState::Connected);
    let port = listen_port(&info);
    let vp = virtual_port_of(&info);
    assert_eq!(vp, format!("/tmp/portlab-net-{port}"));
    assert_eq!(vp, transport::default_share_virtual_port(&tcp_server(port)));
    assert!(Path::new(&vp).exists());

    // Two sessions cannot publish the same virtual port.
    let err = mgr
        .open(virtual_share(Some(&vp), tcp_server(0), false))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::PortBusy);

    let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let addr = client.local_addr().unwrap().to_string();
    wait_peers(&mgr, id, 2).await;
    let prog = Program::open(&vp);
    client.write_all(b"from-net").await.unwrap();
    assert_eq!(
        fd_read_exact(prog.fd, 8, Duration::from_secs(5)),
        b"from-net"
    );
    fd_write_all(prog.fd, b"from-program");
    assert_eq!(read_n(&mut client, 12).await, b"from-program");
    wait_rx_bytes(&mgr, id, 20).await;
    let frames = all_frames(&mgr, id);
    assert_eq!(data_of(&frames, Direction::Rx, &addr), b"from-net");
    assert_eq!(data_of(&frames, Direction::Rx, "Program"), b"from-program");

    // The program closes and reopens the port: the link keeps working.
    drop(prog);
    let prog = Program::open(&vp);
    prog.discard_input();
    client.write_all(b"again").await.unwrap();
    assert_eq!(fd_read_exact(prog.fd, 5, Duration::from_secs(5)), b"again");

    drop(prog);
    mgr.close(id).await.unwrap();
    assert!(std::fs::symlink_metadata(&vp).is_err());

    // A regular file is never replaced.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    std::fs::write(&file, b"x").unwrap();
    let err = mgr
        .open(virtual_share(
            Some(&file.display().to_string()),
            tcp_server(0),
            false,
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidConfig);
}
