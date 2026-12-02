//! Serial proxy ("monitor"): PortLab sits between a program and a real serial port.
//!
//! ```text
//! program ──► virtual port ◄──► PortLab ◄──► real port (device) ──► device
//! ```
//!
//! - **Device side**: the regular serial driver ([`super::serial`]), with its unplug /
//!   reconnect behaviour, labelled `device_name`.
//! - **Program side**: macOS/Linux — a PTY whose slave path is published as a symlink
//!   (`/tmp/portlab-<device>` by default). PortLab keeps the slave open itself so the
//!   program can close and reopen the port freely. Windows — the PortLab end of a
//!   com0com pair, opened as a normal serial port (this variant is compiled on every
//!   platform and unit-tested with PTYs on unix).
//!
//! Bytes are forwarded raw, chunk by chunk, by the reading thread of each side
//! *before* the chunk is reported to the session (so framing never delays them).
//! Each chunk is then reported as RX with `peer` = the side that sent it.
//!
//! Mirroring: on unix, the program's line settings (baud, data bits, parity, stop
//! bits, flow) are read from the PTY ~5×/s and applied to the device; on com0com the
//! program's RTS/DTR (our CTS/DSR) are copied to the device. Changes are reported as
//! notices.

use super::serial::{SerialHandle, SerialOptions, SerialTransport, SignalSink};
use super::sides::{spawn_merge, SideEvents};
use super::{EventTx, TransportEvent, WriteOk, EVENT_CHANNEL_CAPACITY};
use crate::error::{Error, Result};
use crate::types::{FlowControl, ModemSignals, Parity, SerialConfig, SerialProxyConfig, Target};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

#[cfg(unix)]
use super::pty::{LineSettings, Pty};
#[cfg(unix)]
use std::path::PathBuf;
#[cfg(unix)]
use std::time::Instant;

/// How long an injected write towards the program may wait for it to read.
#[cfg(unix)]
const INJECT_STALL: Duration = Duration::from_secs(2);

/// Which end of the proxy a send goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    App,
    Device,
}

enum AppSide {
    #[cfg(unix)]
    Pty(Arc<Pty>),
    #[cfg_attr(unix, allow(dead_code))] // Windows (com0com); unit-tested on unix
    Serial(SerialTransport),
}

pub(crate) struct ProxyTransport {
    app_name: String,
    device_name: String,
    device: SerialTransport,
    app: AppSide,
    /// Path of the virtual port the program opens (symlink on unix, COM name on Windows).
    virtual_port: String,
    stop: Arc<AtomicBool>,
    done: Mutex<Vec<oneshot::Receiver<()>>>,
    merge: Mutex<Option<JoinHandle<()>>>,
    #[cfg(unix)]
    link: Mutex<Option<OwnedLink>>,
}

/// `/tmp/portlab-<basename of device port>`.
pub fn default_virtual_port(device_port: &str) -> String {
    let p = device_port.trim();
    let base = p.rsplit(['/', '\\']).next().unwrap_or(p);
    format!("/tmp/portlab-{}", sanitize_file_name(base))
}

/// Keeps ASCII letters, digits, '.', '-' and '_'; everything else becomes '_'.
pub(crate) fn sanitize_file_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// "9600 8E1" (+ " RTS/CTS" / " XON/XOFF").
pub(crate) fn describe_line(c: &SerialConfig) -> String {
    let parity = match c.parity {
        Parity::None => 'N',
        Parity::Odd => 'O',
        Parity::Even => 'E',
    };
    let flow = match c.flow {
        FlowControl::None => "",
        FlowControl::Software => " XON/XOFF",
        FlowControl::Hardware => " RTS/CTS",
    };
    format!("{} {}{}{}{flow}", c.baud, c.data_bits, parity, c.stop_bits)
}

impl ProxyTransport {
    /// Opens both sides. Returns the transport and the virtual port path.
    pub async fn open(cfg: SerialProxyConfig, events: EventTx) -> Result<Self> {
        #[cfg(unix)]
        {
            Self::open_pty(cfg, events).await
        }
        #[cfg(not(unix))]
        {
            let vp = cfg
                .virtual_port
                .clone()
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| Error::invalid_config(super::COM0COM_HINT))?;
            Self::open_serial_pair(cfg, vp.trim().to_string(), events).await
        }
    }

    pub fn virtual_port(&self) -> &str {
        &self.virtual_port
    }

    fn side_of(&self, target: &Target) -> Result<Side> {
        match target {
            Target::All => Ok(Side::Device),
            Target::Peer { addr } => {
                let a = addr.trim();
                if a == self.device_name || a.eq_ignore_ascii_case(&self.device_name) {
                    Ok(Side::Device)
                } else if a == self.app_name || a.eq_ignore_ascii_case(&self.app_name) {
                    Ok(Side::App)
                } else {
                    Err(Error::invalid_input(format!(
                        "unknown side \"{a}\": send to \"{}\" or \"{}\"",
                        self.app_name, self.device_name
                    )))
                }
            }
        }
    }

    /// Injects `data` into one side of the link.
    pub async fn write(&self, data: Vec<u8>, target: &Target) -> Result<WriteOk> {
        match self.side_of(target)? {
            Side::Device => {
                let w = self.device.write(data).await?;
                Ok(WriteOk {
                    bytes: w.bytes,
                    peer: Some(self.device_name.clone()),
                })
            }
            Side::App => {
                let bytes = match &self.app {
                    #[cfg(unix)]
                    AppSide::Pty(pty) => {
                        let pty = pty.clone();
                        let n = data.len();
                        let app = self.app_name.clone();
                        tokio::task::spawn_blocking(move || {
                            pty.write_all(&data, INJECT_STALL).map_err(|(_, e)| {
                                if e.kind() == std::io::ErrorKind::TimedOut {
                                    Error::new(
                                        crate::types::ErrorCode::Timeout,
                                        format!("{app} is not reading the virtual port"),
                                    )
                                } else {
                                    Error::from(e)
                                }
                            })
                        })
                        .await
                        .map_err(|e| Error::other(format!("write task failed: {e}")))??;
                        n
                    }
                    AppSide::Serial(t) => t.write(data).await?.bytes,
                };
                Ok(WriteOk {
                    bytes,
                    peer: Some(self.app_name.clone()),
                })
            }
        }
    }

    pub async fn set_signals(&self, dtr: Option<bool>, rts: Option<bool>) -> Result<()> {
        self.device.set_signals(dtr, rts).await
    }

    pub async fn send_break(&self, duration: Duration) -> Result<()> {
        self.device.send_break(duration).await
    }

    pub async fn shutdown(&self) {
        self.stop.store(true, Ordering::Release);
        self.device.shutdown().await;
        match &self.app {
            AppSide::Serial(t) => t.shutdown().await,
            #[cfg(unix)]
            AppSide::Pty(_) => {} // the program-side thread stops on `stop`
        }
        let done: Vec<_> = std::mem::take(&mut *self.done.lock());
        for rx in done {
            if tokio::time::timeout(Duration::from_secs(3), rx)
                .await
                .is_err()
            {
                tracing::warn!(port = %self.virtual_port, "proxy thread did not stop in time");
            }
        }
        let merge = self.merge.lock().take();
        if let Some(task) = merge {
            super::join_task(task, "proxy merge").await;
        }
        #[cfg(unix)]
        self.link.lock().take();
        tracing::info!(virtual_port = %self.virtual_port, "serial proxy closed");
    }

    // ───────────────────────────── unix: PTY program side ─────────────────────────────

    #[cfg(unix)]
    async fn open_pty(cfg: SerialProxyConfig, events: EventTx) -> Result<Self> {
        let link_path = PathBuf::from(
            cfg.virtual_port
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| default_virtual_port(&cfg.device.port)),
        );
        check_link_path(&link_path)?;

        let pty = Arc::new(Pty::open(&cfg.device).map_err(|e| {
            let mut err = Error::from(e);
            err.message = format!("cannot create the virtual port: {}", err.message);
            err
        })?);

        let app_name = cfg.app_name.trim().to_string();
        let device_name = cfg.device_name.trim().to_string();
        let link_display = link_path.display().to_string();

        // Device → program, straight from the device reader thread.
        let forward = {
            let pty = pty.clone();
            let events = events.clone();
            let app = app_name.clone();
            let link = link_display.clone();
            let last_warning: Mutex<Option<Instant>> = Mutex::new(None);
            Arc::new(move |data: &[u8]| {
                if let Err((written, _)) = pty.write_all(data, FORWARD_STALL) {
                    // The program is not reading (or has not opened the port): drop
                    // what it never read, as a real line would, and keep going.
                    pty.discard_unread();
                    let _ = pty.write_all(&data[written..], Duration::from_millis(20));
                    let mut last = last_warning.lock();
                    if last.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
                        *last = Some(Instant::now());
                        let _ = events.blocking_send(TransportEvent::Notice(format!(
                            "{app} is not reading {link}; unread data from the device was discarded"
                        )));
                    }
                }
            }) as super::serial::Forward
        };
        let device = SerialTransport::open_with(
            cfg.device.clone(),
            events.clone(),
            SerialOptions {
                peer: Some(device_name.clone()),
                forward: Some(forward),
                signals: SignalSink::Events,
            },
        )
        .await?;

        let link = match OwnedLink::create(&link_path, &pty.path) {
            Ok(l) => l,
            Err(e) => {
                device.shutdown().await;
                return Err(e);
            }
        };

        let stop = Arc::new(AtomicBool::new(false));
        let (done_tx, done_rx) = oneshot::channel();
        let ctx = AppLoop {
            pty: pty.clone(),
            dev: device.handle(),
            events,
            app_name: app_name.clone(),
            mirror: cfg.mirror,
            stop: stop.clone(),
        };
        let spawned = std::thread::Builder::new()
            .name(format!("portlab-proxy {link_display}"))
            .spawn(move || ctx.run(done_tx));
        if let Err(e) = spawned {
            device.shutdown().await;
            return Err(Error::other(format!("cannot start proxy thread: {e}")));
        }
        tracing::info!(device = %cfg.device.port, virtual_port = %link_display, pty = %pty.path, "serial proxy opened");

        Ok(Self {
            app_name,
            device_name,
            device,
            app: AppSide::Pty(pty),
            virtual_port: link_display,
            stop,
            done: Mutex::new(vec![done_rx]),
            merge: Mutex::new(None),
            link: Mutex::new(Some(link)),
        })
    }

    // ───────────────────── com0com / second serial port program side ─────────────────────

    /// Program side = the PortLab end of a com0com pair (`virtual_port`), opened as a
    /// normal serial port with the device's settings.
    #[cfg_attr(unix, allow(dead_code))] // used on Windows; unit-tested on unix
    async fn open_serial_pair(
        cfg: SerialProxyConfig,
        virtual_port: String,
        events: EventTx,
    ) -> Result<Self> {
        let app_name = cfg.app_name.trim().to_string();
        let device_name = cfg.device_name.trim().to_string();
        let (dev_tx, dev_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let (app_tx, app_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);

        let app_slot: Arc<OnceLock<SerialHandle>> = Arc::new(OnceLock::new());
        let to_app = {
            let slot = app_slot.clone();
            Arc::new(move |data: &[u8]| {
                if let Some(app) = slot.get() {
                    if let Err(e) = app.write_all(data) {
                        tracing::debug!("proxy: device → program forward failed: {e}");
                    }
                }
            }) as super::serial::Forward
        };
        let device = SerialTransport::open_with(
            cfg.device.clone(),
            dev_tx,
            SerialOptions {
                peer: Some(device_name.clone()),
                forward: Some(to_app),
                signals: SignalSink::Events,
            },
        )
        .await?;
        let dev = device.handle();

        let to_device = {
            let dev = dev.clone();
            Arc::new(move |data: &[u8]| {
                if let Err(e) = dev.write_all(data) {
                    tracing::debug!("proxy: program → device forward failed: {e}");
                }
            }) as super::serial::Forward
        };
        let signals = if cfg.mirror {
            SignalSink::Call(line_mirror(dev.clone(), events.clone(), app_name.clone()))
        } else {
            SignalSink::Off
        };
        let app_cfg = SerialConfig {
            port: virtual_port.clone(),
            dtr: None,
            rts: None,
            ..cfg.device.clone()
        };
        let app = match SerialTransport::open_with(
            app_cfg,
            app_tx,
            SerialOptions {
                peer: Some(app_name.clone()),
                forward: Some(to_device),
                signals,
            },
        )
        .await
        {
            Ok(a) => a,
            Err(mut e) => {
                device.shutdown().await;
                e.message = format!("virtual port {virtual_port}: {}", e.message);
                return Err(e);
            }
        };
        let _ = app_slot.set(app.handle());
        let merge = spawn_merge(
            SideEvents {
                name: device_name.clone(),
                rx: dev_rx,
            },
            SideEvents {
                name: app_name.clone(),
                rx: app_rx,
            },
            events,
            "connected",
        );
        tracing::info!(device = %cfg.device.port, %virtual_port, "serial proxy opened (serial pair)");
        Ok(Self {
            app_name,
            device_name,
            device,
            app: AppSide::Serial(app),
            virtual_port,
            stop: Arc::new(AtomicBool::new(false)),
            done: Mutex::new(Vec::new()),
            merge: Mutex::new(Some(merge)),
            #[cfg(unix)]
            link: Mutex::new(None),
        })
    }
}

impl Drop for ProxyTransport {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// com0com: the program's RTS/DTR show up as CTS/DSR on our end of the pair.
/// Copies changes to the device's RTS/DTR (the first reading is only recorded).
#[cfg_attr(unix, allow(dead_code))]
fn line_mirror(
    dev: SerialHandle,
    events: EventTx,
    app: String,
) -> Arc<dyn Fn(ModemSignals) + Send + Sync> {
    let last: Mutex<Option<ModemSignals>> = Mutex::new(None);
    Arc::new(move |s: ModemSignals| {
        let Some(prev) = last.lock().replace(s) else {
            return;
        };
        let dtr = (s.dsr != prev.dsr).then_some(s.dsr);
        let rts = (s.cts != prev.cts).then_some(s.cts);
        if dtr.is_none() && rts.is_none() {
            return;
        }
        let level = |v: bool| if v { "on" } else { "off" };
        let what: Vec<String> = [("DTR", dtr), ("RTS", rts)]
            .into_iter()
            .filter_map(|(n, v)| v.map(|v| format!("{n} {}", level(v))))
            .collect();
        let what = what.join(", ");
        let msg = match dev.set_lines(dtr, rts) {
            Ok(()) => format!("{app} set {what} — applied to {}", dev.port_name()),
            Err(e) => format!(
                "{app} set {what} — could not apply to {}: {}",
                dev.port_name(),
                e.message
            ),
        };
        let _ = events.blocking_send(TransportEvent::Notice(msg));
    })
}

// ───────────────────────────── unix helpers ─────────────────────────────

/// How long a device → program forward waits for the program to read.
#[cfg(unix)]
const FORWARD_STALL: Duration = Duration::from_millis(200);
#[cfg(unix)]
const READ_POLL: Duration = Duration::from_millis(50);
#[cfg(unix)]
const MIRROR_POLL: Duration = Duration::from_millis(200);
#[cfg(unix)]
const READ_BUF: usize = 16 * 1024;

/// Fails if `path` exists and is not a symlink (we never overwrite a real file).
#[cfg(unix)]
pub(super) fn check_link_path(path: &std::path::Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(Error::invalid_config(format!(
            "{} already exists and is not a symlink; refusing to replace it (choose another virtual port path)",
            path.display()
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => {
            let mut err = Error::from(e);
            err.message = format!("virtual port {}: {}", path.display(), err.message);
            Err(err)
        }
    }
}

/// The symlink to our PTY; removed on drop if it still points to our PTY.
#[cfg(unix)]
pub(super) struct OwnedLink {
    path: PathBuf,
    target: String,
}

#[cfg(unix)]
impl OwnedLink {
    pub(super) fn create(path: &std::path::Path, target: &str) -> Result<Self> {
        check_link_path(path)?;
        let wrap = |e: std::io::Error| {
            let mut err = Error::from(e);
            err.message = format!(
                "cannot create virtual port {}: {}",
                path.display(),
                err.message
            );
            err
        };
        if std::fs::symlink_metadata(path).is_ok() {
            // A stale link (e.g. left by a crash): replace it.
            tracing::info!(path = %path.display(), "replacing stale virtual port symlink");
            std::fs::remove_file(path).map_err(wrap)?;
        }
        std::os::unix::fs::symlink(target, path).map_err(wrap)?;
        Ok(Self {
            path: path.to_path_buf(),
            target: target.to_string(),
        })
    }
}

#[cfg(unix)]
impl Drop for OwnedLink {
    fn drop(&mut self) {
        let ours = std::fs::read_link(&self.path)
            .map(|t| t.as_os_str() == self.target.as_str())
            .unwrap_or(false);
        if ours {
            if let Err(e) = std::fs::remove_file(&self.path) {
                tracing::warn!(path = %self.path.display(), "cannot remove virtual port symlink: {e}");
            }
        }
    }
}

/// Program-side thread: reads what the program writes, forwards it to the device,
/// reports it, and mirrors the program's line settings.
#[cfg(unix)]
struct AppLoop {
    pty: Arc<Pty>,
    dev: SerialHandle,
    events: EventTx,
    app_name: String,
    mirror: bool,
    stop: Arc<AtomicBool>,
}

#[cfg(unix)]
impl AppLoop {
    fn run(self, _done: oneshot::Sender<()>) {
        let mut buf = vec![0u8; READ_BUF];
        let mut last = self.pty.line_settings().ok();
        let mut next_mirror = Instant::now() + MIRROR_POLL;
        while !self.stop.load(Ordering::Acquire) {
            match self.pty.wait_readable(READ_POLL) {
                Ok(true) => match self.pty.read(&mut buf) {
                    Ok(0) => std::thread::sleep(READ_POLL),
                    Ok(n) => {
                        let ts = crate::types::now_us();
                        if let Err(e) = self.dev.write_all(&buf[..n]) {
                            tracing::debug!(port = %self.dev.port_name(), "proxy: program → device forward failed: {e}");
                        }
                        let ev = TransportEvent::Data {
                            peer: Some(self.app_name.clone()),
                            data: buf[..n].to_vec(),
                            ts,
                            boundary: false,
                        };
                        if self.events.blocking_send(ev).is_err() {
                            break; // session gone
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                        ) => {}
                    Err(e) => {
                        // Cannot happen while we hold the slave open; back off anyway.
                        tracing::debug!("proxy: virtual port read failed: {e}");
                        std::thread::sleep(READ_POLL);
                    }
                },
                Ok(false) => {}
                Err(e) => {
                    tracing::debug!("proxy: poll failed: {e}");
                    std::thread::sleep(READ_POLL);
                }
            }
            if self.mirror && Instant::now() >= next_mirror {
                next_mirror = Instant::now() + MIRROR_POLL;
                if let Ok(now) = self.pty.line_settings() {
                    match last {
                        // First successful read is the baseline (the PTY starts at the device's settings).
                        None => last = Some(now),
                        Some(prev) if prev != now => {
                            last = Some(now);
                            if !self.apply_settings(prev, now) {
                                break;
                            }
                        }
                        Some(_) => {}
                    }
                }
            }
        }
    }

    /// Applies what the program changed (`prev` → `s`) to the device. Only fields that
    /// actually changed are applied: some kernels (Linux) normalise PTY settings (always
    /// 8 data bits, no parity), and those normalised values must never overwrite the
    /// device's real settings. False = session gone.
    fn apply_settings(&self, prev: LineSettings, s: LineSettings) -> bool {
        let port = self.dev.port_name().to_string();
        let current = self.dev.config();
        let mut wanted = current.clone();
        if s.baud != prev.baud || s.raw_speed != prev.raw_speed {
            wanted.baud = match s.baud {
                // B0 = "hang up": not a rate; keep the current one.
                Some(0) => current.baud,
                Some(b) => b,
                None => {
                    return self.notice(format!(
                        "{} set a baud rate PortLab cannot read (speed code {}) — {port} unchanged",
                        self.app_name, s.raw_speed
                    ));
                }
            };
        }
        if s.data_bits != prev.data_bits {
            wanted.data_bits = s.data_bits;
        }
        if s.parity != prev.parity {
            wanted.parity = s.parity;
        }
        if s.stop_bits != prev.stop_bits {
            wanted.stop_bits = s.stop_bits;
        }
        if s.flow != prev.flow {
            wanted.flow = s.flow;
        }
        if wanted == current {
            return true;
        }
        let what = describe_line(&wanted);
        match self.dev.reconfigure(&wanted) {
            Ok(()) => {
                tracing::info!(%port, settings = %what, "proxy: mirrored program line settings");
                self.notice(format!("{} set {what} — applied to {port}", self.app_name))
                    && self
                        .events
                        .blocking_send(TransportEvent::DeviceSettings(self.dev.config()))
                        .is_ok()
            }
            Err(e) => {
                // Best effort: go back to the settings that worked.
                let _ = self.dev.reconfigure(&current);
                self.notice(format!(
                    "{} set {what} — could not apply to {port}: {}",
                    self.app_name, e.message
                ))
            }
        }
    }

    fn notice(&self, msg: String) -> bool {
        self.events
            .blocking_send(TransportEvent::Notice(msg))
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::types::ErrorCode;

    #[test]
    fn default_paths_and_descriptions() {
        assert_eq!(
            default_virtual_port("/dev/cu.usbserial-1"),
            "/tmp/portlab-cu.usbserial-1"
        );
        assert_eq!(default_virtual_port("COM3"), "/tmp/portlab-COM3");
        assert_eq!(default_virtual_port("/dev/a b"), "/tmp/portlab-a_b");
        let c = SerialConfig {
            port: "x".into(),
            baud: 9600,
            data_bits: 8,
            parity: Parity::Even,
            stop_bits: 1,
            flow: FlowControl::Hardware,
            dtr: None,
            rts: None,
        };
        assert_eq!(describe_line(&c), "9600 8E1 RTS/CTS");
    }

    /// The com0com (Windows) variant, exercised with two PTYs: the "device" and the
    /// "com0com partner" are PTY slaves; the test drives both masters.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serial_pair_variant_forwards_both_ways() {
        let base = SerialConfig {
            port: String::new(),
            baud: 115200,
            data_bits: 8,
            parity: Parity::None,
            stop_bits: 1,
            flow: FlowControl::None,
            dtr: None,
            rts: None,
        };
        let device = Pty::open(&base).unwrap();
        let partner = Pty::open(&base).unwrap();
        let (tx, mut rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let cfg = SerialProxyConfig {
            device: SerialConfig {
                port: device.path.clone(),
                ..base.clone()
            },
            virtual_port: Some(partner.path.clone()),
            app_name: "App".into(),
            device_name: "Device".into(),
            mirror: true,
        };
        let proxy = ProxyTransport::open_serial_pair(cfg, partner.path.clone(), tx)
            .await
            .unwrap();

        let read = |p: &Pty, n: usize| {
            let mut out = Vec::new();
            let mut buf = [0u8; 256];
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while out.len() < n && std::time::Instant::now() < deadline {
                if p.wait_readable(Duration::from_millis(50)).unwrap() {
                    if let Ok(k) = p.read(&mut buf) {
                        out.extend_from_slice(&buf[..k]);
                    }
                }
            }
            out
        };
        // Program (partner master) → device master.
        partner.write_all(b"ping", Duration::from_secs(1)).unwrap();
        assert_eq!(read(&device, 4), b"ping");
        // Device → program.
        device.write_all(b"pong", Duration::from_secs(1)).unwrap();
        assert_eq!(read(&partner, 4), b"pong");
        // Injection to each side.
        let w = proxy
            .write(b"to-app".to_vec(), &Target::Peer { addr: "app".into() })
            .await
            .unwrap();
        assert_eq!(w.peer.as_deref(), Some("App"));
        assert_eq!(read(&partner, 6), b"to-app");
        let w = proxy.write(b"to-dev".to_vec(), &Target::All).await.unwrap();
        assert_eq!(w.peer.as_deref(), Some("Device"));
        assert_eq!(read(&device, 6), b"to-dev");
        let err = proxy
            .write(
                b"x".to_vec(),
                &Target::Peer {
                    addr: "nope".into(),
                },
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);

        // Both chunks were reported with the sender's name.
        let mut seen = Vec::new();
        while seen.len() < 2 {
            match tokio::time::timeout(Duration::from_secs(5), rx.recv()).await {
                Ok(Some(TransportEvent::Data { peer, data, .. })) => seen.push((peer, data)),
                Ok(Some(_)) => {}
                other => panic!("no data event: {other:?}"),
            }
        }
        assert!(
            seen.contains(&(Some("App".into()), b"ping".to_vec())),
            "{seen:?}"
        );
        assert!(
            seen.contains(&(Some("Device".into()), b"pong".to_vec())),
            "{seen:?}"
        );
        proxy.shutdown().await;
    }
}
