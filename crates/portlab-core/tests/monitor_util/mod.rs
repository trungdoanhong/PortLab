//! Shared helpers for the monitor (serial proxy / tap) tests: PTY pairs that play
//! the hardware, raw fds that play the program, and bus waiting.
#![allow(dead_code)]

use portlab_core::session::SessionManager;
use portlab_core::*;
use std::ffi::{CStr, CString};
use std::os::fd::RawFd;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::time::{timeout, Instant};

pub const WAIT: Duration = Duration::from_secs(20);

/// A PTY pair. The master is the "hardware" side driven by the test; the session
/// opens the slave path as its serial port.
pub struct Pty {
    pub master: RawFd,
    slave: RawFd,
    pub path: String,
}

impl Pty {
    pub fn new() -> Pty {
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
        make_raw(master);
        make_raw(slave);
        Pty {
            master,
            slave,
            path,
        }
    }

    /// The slave fd the test still holds (-1 after `close_slave`); lets a test read
    /// the termios the session applied to the "device".
    pub fn slave_fd(&self) -> RawFd {
        self.slave
    }

    /// Once the session has opened the slave, the test only needs the master.
    pub fn close_slave(&mut self) {
        if self.slave >= 0 {
            // SAFETY: fd owned by this struct, closed once.
            unsafe { libc::close(self.slave) };
            self.slave = -1;
        }
    }

    /// "Unplug" the device.
    pub fn close_master(&mut self) {
        if self.master >= 0 {
            // SAFETY: fd owned by this struct, closed once.
            unsafe { libc::close(self.master) };
            self.master = -1;
        }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        self.close_slave();
        self.close_master();
    }
}

/// Raw mode: no echo, no CR/LF translation, 8-bit clean.
pub fn make_raw(fd: RawFd) {
    // SAFETY: valid fd and a properly sized termios struct.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        assert_eq!(libc::tcgetattr(fd, &mut t), 0);
        libc::cfmakeraw(&mut t);
        assert_eq!(libc::tcsetattr(fd, libc::TCSANOW, &t), 0);
    }
}

/// What a program does: open the virtual port (raw).
pub struct Program {
    pub fd: RawFd,
}

impl Program {
    pub fn open(path: &str) -> Program {
        let c = CString::new(path).unwrap();
        // SAFETY: valid C string.
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_NOCTTY) };
        assert!(
            fd >= 0,
            "program cannot open {path}: {}",
            std::io::Error::last_os_error()
        );
        make_raw(fd);
        Program { fd }
    }

    /// Like a program calling cfsetspeed + tcsetattr (e.g. "9600 8E1").
    pub fn set_line(&self, baud: u32, parity: Parity) {
        let speed: libc::speed_t = match baud {
            9600 => libc::B9600,
            19200 => libc::B19200,
            57600 => libc::B57600,
            115200 => libc::B115200,
            other => panic!("unsupported test baud {other}"),
        };
        // SAFETY: valid fd and termios struct.
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            assert_eq!(libc::tcgetattr(self.fd, &mut t), 0);
            libc::cfsetispeed(&mut t, speed);
            libc::cfsetospeed(&mut t, speed);
            t.c_cflag &= !(libc::PARENB | libc::PARODD);
            match parity {
                Parity::None => {}
                Parity::Even => t.c_cflag |= libc::PARENB,
                Parity::Odd => t.c_cflag |= libc::PARENB | libc::PARODD,
            }
            assert_eq!(
                libc::tcsetattr(self.fd, libc::TCSANOW, &t),
                0,
                "tcsetattr: {}",
                std::io::Error::last_os_error()
            );
        }
    }

    pub fn discard_input(&self) {
        // SAFETY: valid tty fd.
        unsafe { libc::tcflush(self.fd, libc::TCIFLUSH) };
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        // SAFETY: fd owned by this struct.
        unsafe { libc::close(self.fd) };
    }
}

pub fn fd_write_all(fd: RawFd, mut data: &[u8]) {
    while !data.is_empty() {
        // SAFETY: valid fd and buffer.
        let n = unsafe { libc::write(fd, data.as_ptr().cast(), data.len()) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if matches!(
                e.kind(),
                std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock
            ) {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            panic!("write failed: {e}");
        }
        data = &data[n as usize..];
    }
}

/// Waits until `fd` is readable; true if it became readable within `limit`.
pub fn fd_wait_readable(fd: RawFd, limit: Duration) -> bool {
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid pollfd.
    let rc = unsafe { libc::poll(&mut pfd, 1, limit.as_millis() as libc::c_int) };
    rc > 0 && pfd.revents & libc::POLLIN != 0
}

/// Reads exactly `n` bytes or panics after `limit`.
pub fn fd_read_exact(fd: RawFd, n: usize, limit: Duration) -> Vec<u8> {
    let deadline = std::time::Instant::now() + limit;
    let mut out = Vec::with_capacity(n);
    let mut buf = vec![0u8; 64 * 1024];
    while out.len() < n {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        assert!(
            !left.is_zero(),
            "timed out reading: got {} of {n}",
            out.len()
        );
        if !fd_wait_readable(fd, left.min(Duration::from_secs(1))) {
            continue;
        }
        let want = (n - out.len()).min(buf.len());
        // SAFETY: valid fd and buffer of at least `want` bytes.
        let r = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), want) };
        assert!(r > 0, "read failed: {}", std::io::Error::last_os_error());
        out.extend_from_slice(&buf[..r as usize]);
    }
    out
}

pub fn serial(path: &str) -> SerialConfig {
    SerialConfig {
        port: path.to_string(),
        baud: 115_200,
        data_bits: 8,
        parity: Parity::None,
        stop_bits: 1,
        flow: FlowControl::None,
        dtr: None,
        rts: None,
    }
}

pub fn proxy_cfg(device: &str, virtual_port: &str) -> SessionConfig {
    SessionConfig {
        name: None,
        transport: TransportConfig::SerialProxy(SerialProxyConfig {
            device: serial(device),
            virtual_port: Some(virtual_port.to_string()),
            app_name: "App".into(),
            device_name: "Device".into(),
            mirror: true,
        }),
        framing: Framing::None,
    }
}

pub fn manager() -> (Arc<SessionManager>, broadcast::Receiver<Event>) {
    let bus = Bus::new();
    let rx = bus.subscribe();
    (SessionManager::new(bus, 100_000), rx)
}

pub async fn wait_event(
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

/// Every frame in the session log, oldest first.
pub fn all_frames(mgr: &SessionManager, id: SessionId) -> Vec<Frame> {
    mgr.log_query(&LogQuery {
        session: id,
        after_seq: None,
        before_seq: None,
        limit: 1_000_000,
        filter: None,
    })
    .unwrap()
}

/// Waits until the session counted `bytes` received bytes.
pub async fn wait_rx_bytes(mgr: &SessionManager, id: SessionId, bytes: u64) {
    let deadline = Instant::now() + WAIT;
    while mgr.info(id).unwrap().stats.rx_bytes < bytes {
        assert!(
            Instant::now() < deadline,
            "timed out: rx {} of {bytes}",
            mgr.info(id).unwrap().stats.rx_bytes
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Concatenated data of the frames with this direction and peer.
pub fn data_of(frames: &[Frame], dir: Direction, peer: &str) -> Vec<u8> {
    frames
        .iter()
        .filter(|f| f.dir == dir && f.peer.as_deref() == Some(peer))
        .flat_map(|f| f.data.iter().copied())
        .collect()
}
