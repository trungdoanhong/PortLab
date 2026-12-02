//! Virtual serial port on macOS / Linux using a pseudo-terminal pair.
//!
//! `vdev` keeps the master side; PortLab opens the slave path we print
//! (`/dev/ttys012` on macOS, `/dev/pts/5` on Linux). Baud rate settings are
//! accepted by the PTY but have no effect: data moves as fast as it can.

use std::ffi::CStr;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

use crate::responder::{hex_preview, Responder};

/// Output kept while nobody reads the port; older bytes are dropped beyond this.
const MIN_OUTBOUND_CAP: usize = 64 * 1024;

pub struct Pty {
    pub master: OwnedFd,
    /// Held open so the master never sees a hang-up while PortLab is disconnected.
    #[allow(dead_code)] // only read by tests; holding it is the point
    pub slave: OwnedFd,
    pub path: String,
}

/// Create a raw-mode PTY pair with a non-blocking master.
pub fn open() -> Result<Pty> {
    let mut master: libc::c_int = -1;
    let mut slave: libc::c_int = -1;
    // SAFETY: openpty writes two fds; name/termp/winp may be null.
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error()).context("openpty failed");
    }
    // SAFETY: both fds were just returned by openpty and are owned by us.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };

    // Raw mode on the slave: no echo, no line editing, no CR/LF translation.
    // SAFETY: termios is plain data; the fd is valid.
    unsafe {
        let mut tio: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(slave.as_raw_fd(), &mut tio) != 0 {
            return Err(io::Error::last_os_error()).context("tcgetattr failed");
        }
        libc::cfmakeraw(&mut tio);
        if libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &tio) != 0 {
            return Err(io::Error::last_os_error()).context("tcsetattr failed");
        }
        let flags = libc::fcntl(master.as_raw_fd(), libc::F_GETFL);
        if flags < 0 || libc::fcntl(master.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) < 0
        {
            return Err(io::Error::last_os_error()).context("fcntl(O_NONBLOCK) failed");
        }
    }

    // SAFETY: buf is valid for its length; ttyname_r NUL-terminates on success.
    let path = unsafe {
        // ttyname_r, not ttyname: ttyname uses a static buffer (glibc), so two
        // threads creating PTYs at once can get each other's path.
        let mut buf = [0 as libc::c_char; 256];
        let rc = libc::ttyname_r(slave.as_raw_fd(), buf.as_mut_ptr(), buf.len());
        if rc != 0 {
            bail!("ttyname_r failed: {}", io::Error::from_raw_os_error(rc));
        }
        CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
    };
    Ok(Pty {
        master,
        slave,
        path,
    })
}

/// Create (or replace) a symlink `link` → `target`, e.g. /tmp/ttyVDEV0.
pub fn make_link(target: &str, link: &Path) -> Result<()> {
    if link.symlink_metadata().is_ok() {
        std::fs::remove_file(link).with_context(|| format!("cannot replace {}", link.display()))?;
    }
    std::os::unix::fs::symlink(target, link)
        .with_context(|| format!("cannot create symlink {}", link.display()))
}

fn read_nb(fd: i32, buf: &mut [u8]) -> io::Result<usize> {
    // SAFETY: buf is valid for buf.len() bytes.
    let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
    if n < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(n as usize)
    }
}

fn write_nb(fd: i32, buf: &[u8]) -> io::Result<usize> {
    // SAFETY: buf is valid for buf.len() bytes.
    let n = unsafe { libc::write(fd, buf.as_ptr().cast(), buf.len()) };
    if n < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(n as usize)
    }
}

/// Serve `dev` on the PTY master until an unrecoverable error.
/// `stop` is checked between iterations (used by tests).
pub fn serve(
    pty: &Pty,
    mut dev: Box<dyn Responder>,
    verbose: bool,
    stop: &dyn Fn() -> bool,
) -> Result<()> {
    let fd = pty.master.as_raw_fd();
    let interval = dev.tick_interval();
    let mut next_tick = interval.map(|_| Instant::now());
    let mut outbound: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; 8192];
    let mut dropped_warned = false;
    let mut cap = MIN_OUTBOUND_CAP;

    while !stop() {
        let timeout_ms: i32 = match next_tick {
            Some(t) => t
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(200) as i32,
            None => 200,
        };
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN
                | if outbound.is_empty() {
                    0
                } else {
                    libc::POLLOUT
                },
            revents: 0,
        };
        // SAFETY: one valid pollfd.
        let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if rc < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e).context("poll failed");
        }

        if pfd.revents & libc::POLLIN != 0 {
            match read_nb(fd, &mut buf) {
                Ok(0) => std::thread::sleep(Duration::from_millis(20)),
                Ok(n) => {
                    if verbose {
                        eprintln!("RX {:>5} B  {}", n, hex_preview(&buf[..n]));
                    }
                    outbound.extend(dev.on_data(&buf[..n]));
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                // EIO: no reader on the other side right now; back off.
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        } else if pfd.revents & (libc::POLLHUP | libc::POLLERR) != 0 {
            std::thread::sleep(Duration::from_millis(50));
        }

        if let (Some(t), Some(iv)) = (next_tick, interval) {
            let now = Instant::now();
            if now >= t {
                let out = dev.tick();
                cap = cap.max(out.len() * 2);
                outbound.extend(out);
                let mut nt = t + iv;
                if nt < now {
                    nt = now + iv; // fell behind (e.g. suspended): don't burst
                }
                next_tick = Some(nt);
            }
        }

        if !outbound.is_empty() {
            match write_nb(fd, &outbound) {
                Ok(n) => {
                    if verbose && n > 0 {
                        eprintln!("TX {:>5} B  {}", n, hex_preview(&outbound[..n]));
                    }
                    outbound.drain(..n);
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(_) => {}
            }
            if outbound.len() > cap {
                let excess = outbound.len() - cap;
                outbound.drain(..excess);
                if !dropped_warned {
                    eprintln!("note: nobody is reading the port; dropping old output");
                    dropped_warned = true;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::at::AtModem;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn at_modem_over_real_pty() {
        let pty = open().expect("openpty");
        assert!(pty.path.starts_with("/dev/"), "{}", pty.path);
        let slave = pty.slave.try_clone().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let th = std::thread::spawn(move || {
            serve(&pty, Box::new(AtModem::new()), false, &|| {
                stop2.load(Ordering::Relaxed)
            })
            .unwrap();
        });

        let sfd = slave.as_raw_fd();
        // SAFETY: valid fd and buffer.
        unsafe {
            assert_eq!(libc::write(sfd, b"AT+GMR\r\n".as_ptr().cast(), 8), 8);
        }
        let mut got = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !got.ends_with(b"OK\r\n") && Instant::now() < deadline {
            let mut pfd = libc::pollfd {
                fd: sfd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one valid pollfd.
            if unsafe { libc::poll(&mut pfd, 1, 100) } > 0 {
                let mut b = [0u8; 256];
                // SAFETY: valid fd and buffer.
                let n = unsafe { libc::read(sfd, b.as_mut_ptr().cast(), b.len()) };
                if n > 0 {
                    got.extend_from_slice(&b[..n as usize]);
                }
            }
        }
        stop.store(true, Ordering::Relaxed);
        th.join().unwrap();
        let text = String::from_utf8_lossy(&got);
        assert!(text.contains(crate::at::VERSION), "{text:?}");
        assert!(text.ends_with("\r\nOK\r\n"), "{text:?}");
    }
}
