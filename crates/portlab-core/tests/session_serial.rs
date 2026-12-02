//! Serial transport tests on a pseudo-terminal pair (unix only): the session opens
//! the PTY slave through the regular Serial transport, the test drives the master.
#![cfg(unix)]

use portlab_core::session::SessionManager;
use portlab_core::*;
use std::ffi::CStr;
use std::os::fd::RawFd;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::time::{timeout, Instant};

const WAIT: Duration = Duration::from_secs(20);

/// A PTY pair. The master is the "device" side driven by the test.
struct Pty {
    master: RawFd,
    slave: RawFd,
    path: String,
}

impl Pty {
    fn new() -> Pty {
        let mut master: libc::c_int = -1;
        let mut slave: libc::c_int = -1;
        // SAFETY: openpty writes two fds; name/termios/winsize may be null.
        let rc = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(rc, 0, "openpty failed: {}", std::io::Error::last_os_error());
        // SAFETY: slave is a valid tty fd; buf is valid for its length.
        let path = unsafe {
            // ttyname_r, not ttyname: ttyname uses a static buffer (glibc), so two
            // threads creating PTYs at once can get each other's path.
            let mut buf = [0 as libc::c_char; 256];
            let rc = libc::ttyname_r(slave, buf.as_mut_ptr(), buf.len());
            assert_eq!(rc, 0, "ttyname_r failed");
            CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
        };
        // Raw mode on both ends: no echo, no CR/LF translation, 8-bit clean.
        for fd in [master, slave] {
            // SAFETY: valid fd and a properly sized termios struct.
            unsafe {
                let mut t: libc::termios = std::mem::zeroed();
                assert_eq!(libc::tcgetattr(fd, &mut t), 0);
                libc::cfmakeraw(&mut t);
                assert_eq!(libc::tcsetattr(fd, libc::TCSANOW, &t), 0);
            }
        }
        Pty {
            master,
            slave,
            path,
        }
    }

    fn write_all(&self, data: &[u8]) {
        fd_write_all(self.master, data)
    }

    fn close_slave(&mut self) {
        if self.slave >= 0 {
            // SAFETY: fd owned by this struct, closed once.
            unsafe { libc::close(self.slave) };
            self.slave = -1;
        }
    }

    fn close_master(&mut self) {
        if self.master >= 0 {
            // SAFETY: fd owned by this struct, closed once.
            unsafe { libc::close(self.master) };
            self.master = -1;
        }
    }
}

fn fd_write_all(fd: RawFd, mut data: &[u8]) {
    while !data.is_empty() {
        // SAFETY: valid fd and buffer.
        let n = unsafe { libc::write(fd, data.as_ptr().cast(), data.len()) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted
                || e.kind() == std::io::ErrorKind::WouldBlock
            {
                continue;
            }
            panic!("pty write failed: {e}");
        }
        data = &data[n as usize..];
    }
}

/// Reads exactly `n` bytes from the master or panics after `limit`.
fn fd_read_exact(fd: RawFd, n: usize, limit: Duration) -> Vec<u8> {
    let deadline = std::time::Instant::now() + limit;
    let mut out = Vec::with_capacity(n);
    let mut buf = vec![0u8; 64 * 1024];
    while out.len() < n {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        assert!(
            !left.is_zero(),
            "timed out reading pty: got {} of {n}",
            out.len()
        );
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd.
        let rc = unsafe { libc::poll(&mut pfd, 1, left.as_millis().min(1000) as libc::c_int) };
        if rc <= 0 {
            continue;
        }
        let want = (n - out.len()).min(buf.len());
        // SAFETY: valid fd and buffer of at least `want` bytes.
        let r = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), want) };
        assert!(
            r > 0,
            "pty read failed: {}",
            std::io::Error::last_os_error()
        );
        out.extend_from_slice(&buf[..r as usize]);
    }
    out
}

impl Drop for Pty {
    fn drop(&mut self) {
        self.close_slave();
        self.close_master();
    }
}

fn serial_cfg(path: &str) -> SessionConfig {
    SessionConfig {
        name: None,
        transport: TransportConfig::Serial(SerialConfig {
            port: path.to_string(),
            baud: 921_600,
            data_bits: 8,
            parity: Parity::None,
            stop_bits: 1,
            flow: FlowControl::None,
            dtr: Some(true),
            rts: Some(true),
        }),
        framing: Framing::None,
    }
}

async fn open_serial(
    pty: &mut Pty,
) -> (Arc<SessionManager>, broadcast::Receiver<Event>, SessionId) {
    let bus = Bus::new();
    let rx = bus.subscribe();
    let mgr = SessionManager::new(bus, 100_000);
    let id = mgr
        .open(serial_cfg(&pty.path))
        .await
        .unwrap_or_else(|e| panic!("open {}: {e}", pty.path));
    // The session holds its own fd now; the test only needs the master.
    pty.close_slave();
    assert_eq!(mgr.info(id).unwrap().state, SessionState::Connected);
    (mgr, rx, id)
}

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

async fn collect_rx(rx: &mut broadcast::Receiver<Event>, id: SessionId, n: usize) -> Vec<u8> {
    let mut data = Vec::with_capacity(n);
    while data.len() < n {
        if let Event::Frame(f) = wait_event(
            rx,
            &format!("{n} rx bytes"),
            |e| matches!(e, Event::Frame(f) if f.session == id && f.dir == Direction::Rx),
        )
        .await
        {
            data.extend_from_slice(&f.data);
        }
    }
    data
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn serial_pty_echo_both_ways() {
    let mut pty = Pty::new();
    let (mgr, mut rx, id) = open_serial(&mut pty).await;

    // Device → app.
    pty.write_all(b"AT+GMR\r\n");
    assert_eq!(collect_rx(&mut rx, id, 8).await, b"AT+GMR\r\n");

    // App → device.
    let n = mgr
        .send(&SendRequest {
            session: id,
            payload: Payload {
                data: "OK".into(),
                format: DataFormat::Ascii,
                checksum: Checksum::None,
                line_ending: LineEnding::Crlf,
            },
            target: Target::All,
        })
        .await
        .unwrap();
    assert_eq!(n, 4);
    let master_read = tokio::task::spawn_blocking({
        let master = pty.master;
        move || fd_read_exact(master, 4, Duration::from_secs(5))
    });
    assert_eq!(master_read.await.unwrap(), b"OK\r\n");

    // Signal ioctls are unsupported on PTYs: never fatal for the session.
    let _ = mgr.set_signals(id, Some(false), None).await;
    let _ = mgr.send_break(id, 5).await;
    assert_eq!(mgr.info(id).unwrap().state, SessionState::Connected);

    // A second open of the same port is refused while it is in use.
    let err = mgr.open(serial_cfg(&pty.path)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::PortBusy);

    mgr.close(id).await.unwrap();
    assert!(mgr.list().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn serial_pty_1mb_burst_no_loss() {
    let mut pty = Pty::new();
    let (mgr, mut rx, id) = open_serial(&mut pty).await;

    let total = 1024 * 1024;
    let data: Vec<u8> = (0..total).map(|i| (i * 31 % 256) as u8).collect();
    let writer = {
        let master = pty.master;
        let data = data.clone();
        std::thread::spawn(move || {
            fd_write_all(master, &data);
        })
    };
    let started = Instant::now();
    let got = collect_rx(&mut rx, id, total).await;
    writer.join().unwrap();
    assert_eq!(got.len(), total);
    assert!(got == data, "received bytes differ");
    let elapsed = started.elapsed();
    // 921600 baud ≈ 92 KB/s; 1 MB must take well under the equivalent ~11 s.
    assert!(elapsed < Duration::from_secs(11), "too slow: {elapsed:?}");

    let info = mgr.info(id).unwrap();
    assert_eq!(info.stats.rx_bytes, total as u64);

    // TX burst: 256 KB out through the writer thread, verified on the master.
    let out: Vec<u8> = (0..256 * 1024).map(|i| (i % 249) as u8).collect();
    let reader = {
        let master = pty.master;
        let n = out.len();
        std::thread::spawn(move || fd_read_exact(master, n, Duration::from_secs(20)))
    };
    let n = mgr.send_bytes(id, out.clone(), Target::All).await.unwrap();
    assert_eq!(n, out.len());
    let echoed = tokio::task::spawn_blocking(move || reader.join().unwrap())
        .await
        .unwrap();
    assert!(echoed == out, "device received different bytes");
    mgr.close(id).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn serial_unplug_reconnecting_then_close_stops_retrying() {
    let mut pty = Pty::new();
    let (mgr, mut rx, id) = open_serial(&mut pty).await;

    // "Unplug": the device side disappears.
    pty.close_master();
    wait_event(&mut rx, "disconnected error", |e| {
        matches!(e, Event::Error { session: Some(s), code: ErrorCode::Disconnected, .. } if *s == id)
    })
    .await;
    wait_event(&mut rx, "reconnecting", |e| {
        matches!(e, Event::State { session, state: SessionState::Reconnecting, .. } if *session == id)
    })
    .await;
    assert_eq!(mgr.info(id).unwrap().state, SessionState::Reconnecting);
    let err = mgr
        .send_bytes(id, b"x".to_vec(), Target::All)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Disconnected);

    // Closing while reconnecting stops the retry loop promptly.
    let t = Instant::now();
    mgr.close(id).await.unwrap();
    assert!(t.elapsed() < Duration::from_secs(2));
    wait_event(&mut rx, "closed", |e| {
        matches!(e, Event::State { session, state: SessionState::Closed, .. } if *session == id)
    })
    .await;
    assert!(mgr.list().is_empty());
}
