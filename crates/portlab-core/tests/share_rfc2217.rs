//! RFC 2217 end to end (unix): a raw Telnet client against a SerialShare server, and
//! a VirtualShare RFC 2217 client chained to a SerialShare RFC 2217 server.
#![cfg(unix)]

mod monitor_util;
mod share_util;

use monitor_util::*;
use portlab_core::*;
use share_util::*;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::time::Instant;

fn device_config(mgr: &session::SessionManager, id: SessionId) -> SerialConfig {
    match mgr.info(id).unwrap().config.transport {
        TransportConfig::SerialShare(c) => c.device,
        other => panic!("not a serial share: {other:?}"),
    }
}

async fn wait_device_baud(mgr: &session::SessionManager, id: SessionId, baud: u32) -> SerialConfig {
    let deadline = Instant::now() + WAIT;
    loop {
        let c = device_config(mgr, id);
        if c.baud == baud {
            return c;
        }
        assert!(Instant::now() < deadline, "device still at {}", c.baud);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn raw_telnet_client_sets_the_device_line_and_data_round_trips() {
    // The test keeps the device PTY's slave open to read the termios the share applies.
    let dev = Pty::new();
    let (mgr, mut rx) = manager();
    let id = mgr
        .open(serial_share(&dev.path, tcp_server(0), true))
        .await
        .unwrap();
    let port = listen_port(&mgr.info(id).unwrap());
    let mut c = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let me = c.local_addr().unwrap().to_string();
    wait_peers(&mgr, id, 2).await;

    // SET-BAUDRATE 9600, SET-DATASIZE 7, SET-PARITY EVEN, SET-STOPSIZE 2 in one go.
    let mut cmd = com_port(1, &9600u32.to_be_bytes());
    cmd.extend(com_port(2, &[7]));
    cmd.extend(com_port(3, &[3]));
    cmd.extend(com_port(4, &[2]));
    c.write_all(&cmd).await.unwrap();

    let ev = wait_event(&mut rx, "settings notice", |e| {
        matches!(e, Event::Notice { session, message } if *session == id && message.contains("9600"))
    })
    .await;
    let Event::Notice { message, .. } = ev else {
        unreachable!()
    };
    assert_eq!(message, format!("{me} set 9600 7E2"));
    let cfg = wait_device_baud(&mgr, id, 9600).await;
    assert_eq!(
        (cfg.data_bits, cfg.parity, cfg.stop_bits),
        (7, Parity::Even, 2)
    );
    assert_eq!(cfg.port, dev.path);

    // The device PTY really changed. Linux PTYs force 8 data bits / no parity and macOS
    // PTYs reject the baud ioctl, so check what each kernel keeps.
    let t = termios_of(dev.slave_fd());
    assert!(t.c_cflag & libc::CSTOPB != 0, "2 stop bits applied");
    if cfg!(target_os = "macos") {
        assert_eq!(t.c_cflag & libc::CSIZE, libc::CS7);
        assert!(t.c_cflag & libc::PARENB != 0 && t.c_cflag & libc::PARODD == 0);
    }

    // Replies (code + 100) carry the values now in use.
    let mut tr = TelnetReader::default();
    let expected = [
        vec![44, 101, 0, 0, 0x25, 0x80],
        vec![44, 102, 7],
        vec![44, 103, 3],
        vec![44, 104, 2],
    ];
    tr.read_until(&mut c, |r| expected.iter().all(|e| r.subs.contains(e)))
        .await;

    // Data with 0xFF bytes: escaped on the wire, unchanged on the device and in frames.
    let payload = [0x01, 0xFF, 0x02, 0xFF, 0xFF, 0x03];
    c.write_all(&escape(&payload)).await.unwrap();
    let mfd = dev.master;
    let got = tokio::task::spawn_blocking(move || fd_read_exact(mfd, 6, Duration::from_secs(5)))
        .await
        .unwrap();
    assert_eq!(got, payload);
    let from_device = [0xFF, 0x10, 0xFF, 0x20];
    fd_write_all(mfd, &from_device);
    tr.read_until(&mut c, |r| r.data.ends_with(&from_device))
        .await;
    assert_eq!(tr.data, from_device, "only device data, no Telnet bytes");
    wait_rx_bytes(&mgr, id, 10).await;
    let frames = all_frames(&mgr, id);
    assert_eq!(data_of(&frames, Direction::Rx, &me), payload);
    assert_eq!(data_of(&frames, Direction::Rx, "Device"), from_device);

    // Injected data is escaped too.
    let req = SendRequest {
        session: id,
        payload: Payload {
            data: "FF 41".into(),
            format: DataFormat::Hex,
            ..Default::default()
        },
        target: Target::Peer { addr: me.clone() },
    };
    assert_eq!(mgr.send(&req).await.unwrap(), 2);
    tr.read_until(&mut c, |r| r.data.ends_with(&[0xFF, 0x41]))
        .await;

    // Control lines on a PTY are unsupported: reported, never fatal.
    c.write_all(&com_port(5, &[8])).await.unwrap(); // DTR on
    wait_event(&mut rx, "DTR notice", |e| {
        matches!(e, Event::Notice { session, message } if *session == id && message.contains("DTR on"))
    })
    .await;
    // Queries are answered.
    c.write_all(&com_port(5, &[0])).await.unwrap(); // flow?
    tr.read_until(&mut c, |r| r.subs.contains(&vec![44, 105, 1]))
        .await;
    assert_eq!(mgr.info(id).unwrap().state, SessionState::Connected);

    drop(c);
    mgr.close(id).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn virtual_port_program_settings_reach_the_shared_device() {
    let dir = tempfile::tempdir().unwrap();
    let vp = dir.path().join("vport").display().to_string();
    let mut dev = Pty::new();
    let (mgr, mut rx) = manager();
    let server = mgr
        .open(serial_share(&dev.path, tcp_server(0), true))
        .await
        .unwrap();
    dev.close_slave();
    let port = listen_port(&mgr.info(server).unwrap());
    let client = mgr
        .open(virtual_share(Some(&vp), tcp_client(port), true))
        .await
        .unwrap();
    wait_state(&mgr, client, SessionState::Connected).await;
    wait_peers(&mgr, server, 2).await;
    wait_peers(&mgr, client, 2).await;

    // The program changes the virtual port's line settings → the device follows.
    let prog = Program::open(&vp);
    prog.set_line(9600, Parity::Even);
    let cfg = wait_device_baud(&mgr, server, 9600).await;
    // Linux PTYs hide the program's parity (always 8N), so only the baud travels there.
    let parity = if cfg!(target_os = "linux") {
        Parity::None
    } else {
        Parity::Even
    };
    assert_eq!(cfg.parity, parity);
    wait_event(&mut rx, "client notice", |e| {
        matches!(e, Event::Notice { session, message } if *session == client && message.starts_with("Program set 9600") && message.contains("sent to"))
    })
    .await;
    wait_event(&mut rx, "server notice", |e| {
        matches!(e, Event::Notice { session, message } if *session == server && message.contains("set 9600") && message.contains("127.0.0.1:"))
    })
    .await;
    // The virtual share remembers what the program uses.
    match mgr.info(client).unwrap().config.transport {
        TransportConfig::VirtualShare(c) => {
            assert_eq!((c.line.baud, c.line.parity), (9600, parity))
        }
        other => panic!("{other:?}"),
    }

    // Data with 0xFF through the whole chain, both ways.
    let pfd = prog.fd;
    let mfd = dev.master;
    let up: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
    let down: Vec<u8> = (0..=255u8).rev().cycle().take(4096).collect();
    let w1 = {
        let d = up.clone();
        std::thread::spawn(move || fd_write_all(pfd, &d))
    };
    let w2 = {
        let d = down.clone();
        std::thread::spawn(move || fd_write_all(mfd, &d))
    };
    let r1 = std::thread::spawn(move || fd_read_exact(mfd, 4096, Duration::from_secs(20)));
    let r2 = std::thread::spawn(move || fd_read_exact(pfd, 4096, Duration::from_secs(20)));
    let (got_dev, got_prog) = tokio::task::spawn_blocking(move || {
        w1.join().unwrap();
        w2.join().unwrap();
        (r1.join().unwrap(), r2.join().unwrap())
    })
    .await
    .unwrap();
    assert!(got_dev == up, "device received different bytes");
    assert!(got_prog == down, "program received different bytes");

    // DTR/RTS of the virtual share go to the remote (unsupported by the PTY device:
    // the server reports it).
    mgr.set_signals(client, Some(false), None).await.unwrap();
    wait_event(&mut rx, "DTR off notice", |e| {
        matches!(e, Event::Notice { session, message } if *session == server && message.contains("DTR off"))
    })
    .await;

    drop(prog);
    mgr.close(client).await.unwrap();
    mgr.close(server).await.unwrap();
}
