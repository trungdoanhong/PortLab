//! Pseudo-terminal used as the program side of a serial proxy (macOS / Linux).
//!
//! PortLab keeps the **master** (it reads what the program writes and writes what
//! the device sent) and also keeps the **slave** open itself, so the master never
//! sees EIO / hang-up when the program closes and reopens the port, and the line
//! settings the program sets (`tcsetattr` on its own fd) stay readable through our
//! slave fd for mirroring.

use crate::types::{FlowControl, Parity, SerialConfig};
use parking_lot::Mutex;
use std::ffi::CStr;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::time::{Duration, Instant};

pub(crate) struct Pty {
    master: OwnedFd,
    slave: OwnedFd,
    /// Serialises writers (forwarded chunks vs. injected data) so chunks never interleave.
    write_lock: Mutex<()>,
    /// Device path of the slave, e.g. `/dev/ttys012` or `/dev/pts/5`.
    pub path: String,
}

/// Line settings the program configured on the virtual port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineSettings {
    /// None = a rate PortLab cannot express (non-standard / unknown speed code).
    pub baud: Option<u32>,
    /// The raw speed value, for messages about unsupported rates.
    pub raw_speed: u64,
    pub data_bits: u8,
    pub parity: Parity,
    pub stop_bits: u8,
    pub flow: FlowControl,
}

fn cvt(rc: libc::c_int) -> io::Result<libc::c_int> {
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(rc)
    }
}

fn set_cloexec(fd: RawFd) -> io::Result<()> {
    // SAFETY: plain fcntl calls on a valid fd.
    unsafe {
        let flags = cvt(libc::fcntl(fd, libc::F_GETFD))?;
        cvt(libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC))?;
    }
    Ok(())
}

fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    // SAFETY: plain fcntl calls on a valid fd.
    unsafe {
        let flags = cvt(libc::fcntl(fd, libc::F_GETFL))?;
        cvt(libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK))?;
    }
    Ok(())
}

impl Pty {
    /// Creates a raw-mode PTY pair whose termios reflects `initial` (so a program
    /// that queries the port sees the device's settings).
    pub fn open(initial: &SerialConfig) -> io::Result<Pty> {
        let mut master: libc::c_int = -1;
        let mut slave: libc::c_int = -1;
        // SAFETY: openpty writes two fds; name/termp/winp may be null.
        cvt(unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        })?;
        // SAFETY: both fds were just returned by openpty and are owned by us.
        let (master, slave) =
            unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        set_cloexec(master.as_raw_fd())?;
        set_cloexec(slave.as_raw_fd())?;
        set_nonblocking(master.as_raw_fd())?;

        // SAFETY: buf is valid for its length; ttyname_r NUL-terminates on success.
        let path = unsafe {
            // ttyname_r, not ttyname: ttyname uses a static buffer (glibc), so two
            // threads creating PTYs at once can get each other's path.
            let mut buf = [0 as libc::c_char; 256];
            let rc = libc::ttyname_r(slave.as_raw_fd(), buf.as_mut_ptr(), buf.len());
            if rc != 0 {
                return Err(io::Error::from_raw_os_error(rc));
            }
            CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
        };
        let pty = Pty {
            master,
            slave,
            write_lock: Mutex::new(()),
            path,
        };
        pty.init_termios(initial)?;
        Ok(pty)
    }

    fn init_termios(&self, c: &SerialConfig) -> io::Result<()> {
        let fd = self.slave.as_raw_fd();
        // SAFETY: termios is plain data; the fd is valid.
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            cvt(libc::tcgetattr(fd, &mut t))?;
            libc::cfmakeraw(&mut t);
            t.c_cflag |= libc::CREAD | libc::CLOCAL;
            t.c_cflag &= !(libc::CSIZE | libc::PARENB | libc::PARODD | libc::CSTOPB);
            t.c_cflag |= match c.data_bits {
                5 => libc::CS5,
                6 => libc::CS6,
                7 => libc::CS7,
                _ => libc::CS8,
            };
            match c.parity {
                Parity::None => {}
                Parity::Even => t.c_cflag |= libc::PARENB,
                Parity::Odd => t.c_cflag |= libc::PARENB | libc::PARODD,
            }
            if c.stop_bits == 2 {
                t.c_cflag |= libc::CSTOPB;
            }
            // Raw settings first, then try the speed: a refused speed is not fatal.
            cvt(libc::tcsetattr(fd, libc::TCSANOW, &t))?;
            if let Some(speed) = baud_to_speed(c.baud) {
                let mut with_speed = t;
                if libc::cfsetispeed(&mut with_speed, speed) == 0
                    && libc::cfsetospeed(&mut with_speed, speed) == 0
                    && libc::tcsetattr(fd, libc::TCSANOW, &with_speed) != 0
                {
                    tracing::debug!(
                        "virtual port refuses speed {}: {}",
                        c.baud,
                        io::Error::last_os_error()
                    );
                }
            }
        }
        Ok(())
    }

    /// Waits up to `timeout` for the master to become readable.
    pub fn wait_readable(&self, timeout: Duration) -> io::Result<bool> {
        let mut pfd = libc::pollfd {
            fd: self.master.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd.
        let rc = unsafe { libc::poll(&mut pfd, 1, timeout.as_millis().min(10_000) as libc::c_int) };
        if rc < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                return Ok(false);
            }
            return Err(e);
        }
        Ok(rc > 0 && pfd.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0)
    }

    /// Non-blocking read of what the program wrote (WouldBlock when empty).
    pub fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        // SAFETY: buf is valid for buf.len() bytes.
        let n = unsafe { libc::read(self.master.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }

    /// Writes all of `data` towards the program, waiting for room while it reads.
    /// Gives up with `TimedOut` after `stall` without progress (the program is not
    /// reading). Errors carry how many bytes were written: `Err((written, err))`.
    pub fn write_all(&self, data: &[u8], stall: Duration) -> Result<(), (usize, io::Error)> {
        let _guard = self.write_lock.lock();
        let fd = self.master.as_raw_fd();
        let mut off = 0;
        let mut last_progress = Instant::now();
        while off < data.len() {
            let rest = &data[off..];
            // SAFETY: rest is valid for rest.len() bytes.
            let n = unsafe { libc::write(fd, rest.as_ptr().cast(), rest.len()) };
            if n > 0 {
                off += n as usize;
                last_progress = Instant::now();
                continue;
            }
            let e = if n < 0 {
                io::Error::last_os_error()
            } else {
                io::Error::from(io::ErrorKind::WouldBlock)
            };
            match e.kind() {
                io::ErrorKind::Interrupted => continue,
                io::ErrorKind::WouldBlock => {
                    let left = stall.saturating_sub(last_progress.elapsed());
                    if left.is_zero() {
                        return Err((off, io::Error::from(io::ErrorKind::TimedOut)));
                    }
                    let mut pfd = libc::pollfd {
                        fd,
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    let wait = left.min(Duration::from_millis(20)).as_millis().max(1);
                    // SAFETY: one valid pollfd.
                    unsafe { libc::poll(&mut pfd, 1, wait as libc::c_int) };
                }
                _ => return Err((off, e)),
            }
        }
        Ok(())
    }

    /// Discards data written towards the program that it has not read yet.
    pub fn discard_unread(&self) {
        // SAFETY: plain tcflush on a valid tty fd.
        unsafe { libc::tcflush(self.slave.as_raw_fd(), libc::TCIFLUSH) };
    }

    /// Line settings currently configured on the virtual port.
    pub fn line_settings(&self) -> io::Result<LineSettings> {
        let fd = self.slave.as_raw_fd();
        // SAFETY: termios is plain data; the fd is valid.
        let t = unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            cvt(libc::tcgetattr(fd, &mut t))?;
            t
        };
        let (baud, raw_speed) = read_speed(fd, &t);
        let data_bits = match t.c_cflag & libc::CSIZE {
            x if x == libc::CS5 => 5,
            x if x == libc::CS6 => 6,
            x if x == libc::CS7 => 7,
            _ => 8,
        };
        let parity = if t.c_cflag & libc::PARENB == 0 {
            Parity::None
        } else if t.c_cflag & libc::PARODD != 0 {
            Parity::Odd
        } else {
            Parity::Even
        };
        let stop_bits = if t.c_cflag & libc::CSTOPB != 0 { 2 } else { 1 };
        let flow = if t.c_cflag & libc::CRTSCTS != 0 {
            FlowControl::Hardware
        } else if t.c_iflag & libc::IXON != 0 {
            FlowControl::Software
        } else {
            FlowControl::None
        };
        Ok(LineSettings {
            baud,
            raw_speed,
            data_bits,
            parity,
            stop_bits,
            flow,
        })
    }
}

// ───────────────────────────── speed codes ─────────────────────────────

/// Linux encodes speeds as `Bxxx` codes; other systems store the rate itself.
#[cfg(any(target_os = "linux", target_os = "android"))]
const SPEEDS: &[(u32, libc::speed_t)] = &[
    (50, libc::B50),
    (75, libc::B75),
    (110, libc::B110),
    (134, libc::B134),
    (150, libc::B150),
    (200, libc::B200),
    (300, libc::B300),
    (600, libc::B600),
    (1200, libc::B1200),
    (1800, libc::B1800),
    (2400, libc::B2400),
    (4800, libc::B4800),
    (9600, libc::B9600),
    (19200, libc::B19200),
    (38400, libc::B38400),
    (57600, libc::B57600),
    (115200, libc::B115200),
    (230400, libc::B230400),
    (460800, libc::B460800),
    (500000, libc::B500000),
    (576000, libc::B576000),
    (921600, libc::B921600),
    (1000000, libc::B1000000),
    (1152000, libc::B1152000),
    (1500000, libc::B1500000),
    (2000000, libc::B2000000),
    (2500000, libc::B2500000),
    (3000000, libc::B3000000),
    (3500000, libc::B3500000),
    (4000000, libc::B4000000),
];

#[cfg(any(target_os = "linux", target_os = "android"))]
fn baud_to_speed(baud: u32) -> Option<libc::speed_t> {
    SPEEDS.iter().find(|(b, _)| *b == baud).map(|(_, s)| *s)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn speed_to_baud(speed: libc::speed_t) -> Option<u32> {
    SPEEDS
        .iter()
        .find(|(_, s)| *s == speed)
        .map(|(b, _)| *b)
        // Newer C libraries may report the rate itself. Codes are 0..=15 and
        // 0o10000..=0o10017 (BOTHER and the high rates); no real rate falls there.
        .or_else(|| (speed >= 50 && !(0o10000..=0o10017).contains(&speed)).then_some(speed))
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn baud_to_speed(baud: u32) -> Option<libc::speed_t> {
    (baud > 0).then_some(baud as libc::speed_t)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn speed_to_baud(speed: libc::speed_t) -> Option<u32> {
    u32::try_from(speed).ok().filter(|b| *b > 0)
}

/// (rate, raw value). Speed 0 (B0 = "hang up") is reported as `Some(0)`.
fn read_speed(fd: RawFd, t: &libc::termios) -> (Option<u32>, u64) {
    // SAFETY: t is a valid termios struct.
    let speed = unsafe { libc::cfgetospeed(t) };
    if speed == 0 {
        return (Some(0), 0);
    }
    if let Some(b) = speed_to_baud(speed) {
        return (Some(b), speed as u64);
    }
    // Linux: programs using termios2 (e.g. Rust `serialport`) set arbitrary rates
    // with BOTHER; the exact rate is only visible through TCGETS2.
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "powerpc", target_arch = "powerpc64"))
    ))]
    if speed == libc::BOTHER {
        // SAFETY: termios2 is plain data; TCGETS2 fills it for a valid tty fd.
        unsafe {
            let mut t2: libc::termios2 = std::mem::zeroed();
            if libc::ioctl(fd, libc::TCGETS2 as _, &mut t2) == 0 && t2.c_ospeed > 0 {
                return (Some(t2.c_ospeed), t2.c_ospeed as u64);
            }
        }
    }
    let _ = fd;
    (None, speed as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(baud: u32) -> SerialConfig {
        SerialConfig {
            port: "/dev/null".into(),
            baud,
            data_bits: 7,
            parity: Parity::Even,
            stop_bits: 2,
            flow: FlowControl::None,
            dtr: None,
            rts: None,
        }
    }

    #[test]
    fn pty_reflects_initial_settings_and_round_trips() {
        let pty = Pty::open(&cfg(9600)).expect("openpty");
        assert!(pty.path.starts_with("/dev/"), "{}", pty.path);
        let s = pty.line_settings().unwrap();
        assert_eq!(s.baud, Some(9600));
        // Linux normalises PTY data bits/parity to 8N; macOS keeps what was set.
        if cfg!(target_os = "linux") {
            assert_eq!(s.stop_bits, 2);
        } else {
            assert_eq!((s.data_bits, s.parity, s.stop_bits), (7, Parity::Even, 2));
        }
        assert_eq!(s.flow, FlowControl::None);

        // Program side writes → master reads.
        // SAFETY: valid fd and buffer.
        let n = unsafe { libc::write(pty.slave.as_raw_fd(), b"hi".as_ptr().cast(), 2) };
        assert_eq!(n, 2);
        assert!(pty.wait_readable(Duration::from_secs(2)).unwrap());
        let mut buf = [0u8; 16];
        assert_eq!(pty.read(&mut buf).unwrap(), 2);
        assert_eq!(&buf[..2], b"hi");

        // Master writes → program side reads.
        pty.write_all(b"ok", Duration::from_secs(1)).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        // SAFETY: valid fd and buffer.
        let n = unsafe { libc::read(pty.slave.as_raw_fd(), buf.as_mut_ptr().cast(), 16) };
        assert_eq!(n, 2);
        assert_eq!(&buf[..2], b"ok");
    }

    #[test]
    fn speed_codes() {
        assert_eq!(baud_to_speed(115200).and_then(speed_to_baud), Some(115200));
        assert_eq!(baud_to_speed(0), None);
    }
}
