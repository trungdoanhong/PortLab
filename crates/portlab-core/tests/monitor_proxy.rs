//! Serial proxy tests (unix): the "device" is a PTY pair (the session opens its
//! slave as the real port, the test drives the master) and the "program" is the test
//! opening the proxy's virtual port symlink.
#![cfg(unix)]

mod monitor_util;

use monitor_util::*;
use portlab_core::*;
use std::path::Path;
use std::time::Duration;
use tokio::time::Instant;

fn link_of(info: &SessionInfo) -> String {
    match &info.config.transport {
        TransportConfig::SerialProxy(c) => c.virtual_port.clone().expect("virtual port set"),
        other => panic!("not a proxy: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn proxy_forwards_256k_both_ways_concurrently() {
    let dir = tempfile::tempdir().unwrap();
    let vp = dir.path().join("vport").display().to_string();
    let mut dev = Pty::new();
    let (mgr, _rx) = manager();
    let id = mgr.open(proxy_cfg(&dev.path, &vp)).await.unwrap();
    dev.close_slave();

    let info = mgr.info(id).unwrap();
    assert_eq!(info.state, SessionState::Connected);
    assert_eq!(info.peers, vec!["App".to_string(), "Device".to_string()]);
    assert_eq!(link_of(&info), vp);
    assert!(info.name.starts_with("Monitor "), "{}", info.name);
    let target = std::fs::read_link(&vp).expect("symlink created");
    assert!(target.starts_with("/dev/"), "{}", target.display());

    let prog = Program::open(&vp);
    const N: usize = 256 * 1024;
    let to_device: Vec<u8> = (0..N).map(|i| (i * 7 % 251) as u8).collect();
    let to_program: Vec<u8> = (0..N).map(|i| (i * 13 % 241) as u8).collect();

    let (pfd, mfd) = (prog.fd, dev.master);
    let started = Instant::now();
    let w1 = {
        let d = to_device.clone();
        std::thread::spawn(move || fd_write_all(pfd, &d))
    };
    let w2 = {
        let d = to_program.clone();
        std::thread::spawn(move || fd_write_all(mfd, &d))
    };
    let r1 = std::thread::spawn(move || fd_read_exact(mfd, N, Duration::from_secs(30)));
    let r2 = std::thread::spawn(move || fd_read_exact(pfd, N, Duration::from_secs(30)));
    let (got_device, got_program) = tokio::task::spawn_blocking(move || {
        w1.join().unwrap();
        w2.join().unwrap();
        (r1.join().unwrap(), r2.join().unwrap())
    })
    .await
    .unwrap();
    assert!(got_device == to_device, "device received different bytes");
    assert!(
        got_program == to_program,
        "program received different bytes"
    );
    assert!(started.elapsed() < Duration::from_secs(20));

    // Everything was recorded, per sender, in order, with one shared seq.
    wait_rx_bytes(&mgr, id, 2 * N as u64).await;
    let frames = all_frames(&mgr, id);
    assert!(frames.windows(2).all(|w| w[0].seq < w[1].seq));
    assert!(frames.iter().all(|f| f.dir == Direction::Rx));
    assert!(data_of(&frames, Direction::Rx, "App") == to_device);
    assert!(data_of(&frames, Direction::Rx, "Device") == to_program);

    drop(prog);
    mgr.close(id).await.unwrap();
    assert!(
        std::fs::symlink_metadata(&vp).is_err(),
        "symlink removed on close"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn proxy_injection_mirror_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let vp = dir.path().join("vport").display().to_string();
    let mut dev = Pty::new();
    let (mgr, mut rx) = manager();
    let id = mgr.open(proxy_cfg(&dev.path, &vp)).await.unwrap();
    dev.close_slave();
    let prog = Program::open(&vp);

    // Injection into each side.
    let send = |data: &str, target: Target| SendRequest {
        session: id,
        payload: Payload {
            data: data.into(),
            ..Default::default()
        },
        target,
    };
    let peer = |p: &str| Target::Peer { addr: p.into() };
    assert_eq!(mgr.send(&send("to-app", peer("App"))).await.unwrap(), 6);
    assert_eq!(fd_read_exact(prog.fd, 6, Duration::from_secs(5)), b"to-app");
    assert_eq!(mgr.send(&send("to-dev", peer("Device"))).await.unwrap(), 6);
    assert_eq!(
        fd_read_exact(dev.master, 6, Duration::from_secs(5)),
        b"to-dev"
    );
    assert_eq!(mgr.send(&send("all", Target::All)).await.unwrap(), 3);
    assert_eq!(fd_read_exact(dev.master, 3, Duration::from_secs(5)), b"all");
    let err = mgr.send(&send("x", peer("Nobody"))).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidInput);
    let frames = all_frames(&mgr, id);
    let tx: Vec<_> = frames
        .iter()
        .filter(|f| f.dir == Direction::Tx)
        .map(|f| (f.peer.clone().unwrap(), f.data.clone()))
        .collect();
    assert_eq!(
        tx,
        vec![
            ("App".to_string(), b"to-app".to_vec()),
            ("Device".to_string(), b"to-dev".to_vec()),
            ("Device".to_string(), b"all".to_vec()),
        ]
    );
    // Control lines act on the device side; PTYs do not support them, never fatal.
    let _ = mgr.set_signals(id, Some(true), None).await;
    let _ = mgr.send_break(id, 5).await;
    assert_eq!(mgr.info(id).unwrap().state, SessionState::Connected);

    // The program switches to 9600 8E1: the device follows and a notice says so.
    prog.set_line(9600, Parity::Even);
    let ev = wait_event(&mut rx, "mirror notice", |e| {
        matches!(e, Event::Notice { session, message } if *session == id && message.contains("9600"))
    })
    .await;
    let Event::Notice { message, .. } = ev else {
        unreachable!()
    };
    // Linux PTYs normalise data bits/parity (always 8N), so only the baud is seen there.
    if cfg!(target_os = "linux") {
        assert!(message.contains("App set 9600"), "{message}");
    } else {
        assert!(message.contains("App set 9600 8E1"), "{message}");
    }
    assert!(message.contains(&dev.path), "{message}");
    let deadline = Instant::now() + WAIT;
    loop {
        if let TransportConfig::SerialProxy(c) = &mgr.info(id).unwrap().config.transport {
            if c.device.baud == 9600 {
                // On Linux the program's parity is invisible, and the device keeps its own.
                let expected = if cfg!(target_os = "linux") {
                    Parity::None
                } else {
                    Parity::Even
                };
                assert_eq!(c.device.parity, expected);
                assert_eq!(c.device.port, dev.path);
                break;
            }
        }
        assert!(Instant::now() < deadline, "device config not updated");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // The program closes and reopens the port: the link keeps working.
    drop(prog);
    fd_write_all(dev.master, b"while-closed");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let prog = Program::open(&vp);
    prog.discard_input();
    fd_write_all(prog.fd, b"again");
    assert_eq!(
        fd_read_exact(dev.master, 5, Duration::from_secs(5)),
        b"again"
    );
    fd_write_all(dev.master, b"back");
    assert_eq!(fd_read_exact(prog.fd, 4, Duration::from_secs(5)), b"back");
    assert_eq!(mgr.info(id).unwrap().state, SessionState::Connected);

    drop(prog);
    mgr.close(id).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn proxy_single_byte_latency() {
    let dir = tempfile::tempdir().unwrap();
    let vp = dir.path().join("vport").display().to_string();
    let mut dev = Pty::new();
    let (mgr, _rx) = manager();
    let id = mgr.open(proxy_cfg(&dev.path, &vp)).await.unwrap();
    dev.close_slave();
    let prog = Program::open(&vp);
    let (pfd, mfd) = (prog.fd, dev.master);

    let samples = tokio::task::spawn_blocking(move || {
        let mut samples = Vec::new();
        let mut b = [0u8; 1];
        for i in 0..20u8 {
            // Alternate directions: device → program, program → device.
            let (from, to) = if i % 2 == 0 { (mfd, pfd) } else { (pfd, mfd) };
            let t = std::time::Instant::now();
            fd_write_all(from, &[i]);
            assert!(
                fd_wait_readable(to, Duration::from_secs(2)),
                "byte {i} lost"
            );
            samples.push(t.elapsed());
            // SAFETY: valid fd and 1-byte buffer.
            assert_eq!(unsafe { libc::read(to, b.as_mut_ptr().cast(), 1) }, 1);
            assert_eq!(b[0], i);
        }
        samples
    })
    .await
    .unwrap();
    let mut sorted = samples.clone();
    sorted.sort();
    let median = sorted[sorted.len() / 2];
    eprintln!(
        "forward latency: median {median:?}, max {:?}",
        sorted[sorted.len() - 1]
    );
    assert!(
        median < Duration::from_millis(20),
        "median forward latency {median:?} ({samples:?})"
    );
    assert!(
        sorted[sorted.len() - 1] < Duration::from_millis(250),
        "{samples:?}"
    );
    drop(prog);
    mgr.close(id).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn proxy_symlink_rules_busy_ports_and_unplug() {
    let dir = tempfile::tempdir().unwrap();
    let mut dev = Pty::new();
    let (mgr, mut rx) = manager();

    // A regular file is never overwritten.
    let file = dir.path().join("taken");
    std::fs::write(&file, b"keep me").unwrap();
    let err = mgr
        .open(proxy_cfg(&dev.path, &file.display().to_string()))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidConfig, "{err}");
    assert_eq!(std::fs::read(&file).unwrap(), b"keep me");
    assert!(mgr.list().is_empty());

    // Same port for both ends / bad names are rejected up front.
    let mut bad = proxy_cfg(&dev.path, &dev.path);
    assert_eq!(
        mgr.open(bad.clone()).await.unwrap_err().code,
        ErrorCode::InvalidConfig
    );
    if let TransportConfig::SerialProxy(c) = &mut bad.transport {
        c.virtual_port = Some(dir.path().join("ok").display().to_string());
        c.device_name = "app".into();
    }
    assert_eq!(
        mgr.open(bad).await.unwrap_err().code,
        ErrorCode::InvalidConfig
    );

    // A stale symlink (left by a crash) is replaced.
    let vp = dir.path().join("stale");
    std::os::unix::fs::symlink("/nonexistent/portlab-old", &vp).unwrap();
    let vps = vp.display().to_string();
    let id = mgr.open(proxy_cfg(&dev.path, &vps)).await.unwrap();
    dev.close_slave();
    let target = std::fs::read_link(&vp).unwrap();
    assert!(target.starts_with("/dev/"), "{}", target.display());

    // The device port is busy for other sessions; the virtual path for other proxies.
    let err = mgr
        .open(SessionConfig {
            name: None,
            transport: TransportConfig::Serial(serial(&dev.path)),
            framing: Framing::None,
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::PortBusy);
    let other = Pty::new();
    let err = mgr.open(proxy_cfg(&other.path, &vps)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::PortBusy);

    // Unplugging the device: error + reconnecting, the virtual port stays.
    dev.close_master();
    wait_event(&mut rx, "disconnected error", |e| {
        matches!(e, Event::Error { session: Some(s), code: ErrorCode::Disconnected, .. } if *s == id)
    })
    .await;
    wait_event(&mut rx, "reconnecting", |e| {
        matches!(e, Event::State { session, state: SessionState::Reconnecting, .. } if *session == id)
    })
    .await;
    assert!(Path::new(&vps).exists() || std::fs::symlink_metadata(&vps).is_ok());

    mgr.close(id).await.unwrap();
    assert!(std::fs::symlink_metadata(&vp).is_err(), "symlink removed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn proxy_default_virtual_port_path() {
    let mut dev = Pty::new();
    let (mgr, _rx) = manager();
    let mut cfg = proxy_cfg(&dev.path, "unused");
    if let TransportConfig::SerialProxy(c) = &mut cfg.transport {
        c.virtual_port = None;
    }
    let expected = transport::default_virtual_port(&dev.path);
    assert!(expected.starts_with("/tmp/portlab-"), "{expected}");
    let id = mgr.open(cfg).await.unwrap();
    dev.close_slave();
    assert_eq!(link_of(&mgr.info(id).unwrap()), expected);
    assert!(std::fs::read_link(&expected).is_ok());
    mgr.close(id).await.unwrap();
    assert!(std::fs::symlink_metadata(&expected).is_err());
}

/// PortLab itself can be the "program": a plain serial session on the virtual port.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn proxy_virtual_port_opens_as_a_serial_session() {
    let dir = tempfile::tempdir().unwrap();
    let vp = dir.path().join("vport").display().to_string();
    let mut dev = Pty::new();
    let (mgr, _rx) = manager();
    let proxy = mgr.open(proxy_cfg(&dev.path, &vp)).await.unwrap();
    dev.close_slave();
    let app = mgr
        .open(SessionConfig {
            name: None,
            transport: TransportConfig::Serial(serial(&vp)),
            framing: Framing::None,
        })
        .await
        .unwrap();
    mgr.send_bytes(app, b"hello".to_vec(), Target::All)
        .await
        .unwrap();
    assert_eq!(
        fd_read_exact(dev.master, 5, Duration::from_secs(5)),
        b"hello"
    );
    fd_write_all(dev.master, b"world");
    wait_rx_bytes(&mgr, app, 5).await;
    wait_rx_bytes(&mgr, proxy, 10).await;
    let frames = all_frames(&mgr, proxy);
    assert_eq!(data_of(&frames, Direction::Rx, "App"), b"hello");
    assert_eq!(data_of(&frames, Direction::Rx, "Device"), b"world");
    mgr.close(app).await.unwrap();
    mgr.close(proxy).await.unwrap();
}
