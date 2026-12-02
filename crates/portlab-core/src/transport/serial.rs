//! Serial port driver.
//!
//! Two dedicated OS threads per open port:
//! - **reader**: blocking reads with a short timeout (so it notices shutdown quickly),
//!   polls the modem input lines ~4 Hz, detects unplugging and reopens the port
//!   every second until it comes back;
//! - **writer**: executes write / DTR-RTS / break commands received over a channel,
//!   one at a time, on a cloned handle of the same port.
//!
//! Modem-line ioctls are unsupported on PTYs and some USB adapters; such failures
//! only disable signal polling, they never affect the session.
//!
//! The monitor transports (serial proxy / tap) reuse this driver through
//! [`SerialOptions`]: a peer label for the reported chunks, a `forward` hook that
//! receives every chunk *before* it is reported (raw pass-through with no framing
//! delay), and a choice of what to do with modem-line changes. [`SerialHandle`]
//! gives other threads direct, synchronous access to the port (forwarded writes,
//! live reconfiguration, DTR/RTS mirroring).

use super::{EventTx, TransportEvent, WriteOk};
use crate::error::{Error, Result};
use crate::types::{ErrorCode, FlowControl, ModemSignals, Parity, SerialConfig, SessionState};
use parking_lot::Mutex;
use serialport::SerialPort;
use std::io::ErrorKind as IoKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

/// Read/write poll timeout. Bounds how long the threads take to notice shutdown.
const IO_TIMEOUT: Duration = Duration::from_millis(20);
/// Modem input line polling period (~4 Hz).
const SIGNAL_POLL: Duration = Duration::from_millis(250);
/// Delay between reopen attempts after the device disappeared.
const REOPEN_INTERVAL: Duration = Duration::from_secs(1);
/// A write that makes no progress for this long fails (e.g. flow control never released).
const WRITE_STALL_LIMIT: Duration = Duration::from_secs(10);
const READ_BUF: usize = 16 * 1024;
const MAX_BREAK: Duration = Duration::from_secs(10);
const CMD_CHANNEL: usize = 64;

enum Cmd {
    Write {
        data: Vec<u8>,
        reply: oneshot::Sender<Result<usize>>,
    },
    Signals {
        dtr: Option<bool>,
        rts: Option<bool>,
        reply: oneshot::Sender<Result<()>>,
    },
    Break {
        duration: Duration,
        reply: oneshot::Sender<Result<()>>,
    },
}

/// Receives every chunk read from the port, before it is reported to the session.
pub(crate) type Forward = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// What the reader does with modem input line (CTS/DSR/CD/RI) changes.
#[derive(Clone)]
pub(crate) enum SignalSink {
    /// Report them to the session as `TransportEvent::Signals`.
    Events,
    /// Do not poll the lines at all.
    Off,
    /// Hand every change (and the first reading) to a callback.
    Call(Arc<dyn Fn(ModemSignals) + Send + Sync>),
}

/// How a serial port is wired into a session.
#[derive(Clone)]
pub(crate) struct SerialOptions {
    /// Label of the reported chunks (`Frame.peer`); None for a plain serial session.
    pub peer: Option<String>,
    pub forward: Option<Forward>,
    pub signals: SignalSink,
}

impl Default for SerialOptions {
    fn default() -> Self {
        Self {
            peer: None,
            forward: None,
            signals: SignalSink::Events,
        }
    }
}

/// State shared by the two threads.
struct Shared {
    name: String,
    stop: AtomicBool,
    /// Handle used for writes and control lines; `None` while the device is gone.
    port: Mutex<Option<Box<dyn SerialPort>>>,
    /// Last requested DTR/RTS levels, re-applied after a reconnect.
    lines: Mutex<(Option<bool>, Option<bool>)>,
    /// Current line settings (changed by [`SerialHandle::reconfigure`]); used on reopen.
    cfg: Mutex<SerialConfig>,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

pub(crate) struct SerialTransport {
    shared: Arc<Shared>,
    cmd_tx: Mutex<Option<mpsc::Sender<Cmd>>>,
    done: Mutex<Vec<oneshot::Receiver<()>>>,
}

impl SerialTransport {
    pub async fn open(cfg: SerialConfig, events: EventTx) -> Result<Self> {
        Self::open_with(cfg, events, SerialOptions::default()).await
    }

    pub async fn open_with(
        cfg: SerialConfig,
        events: EventTx,
        opts: SerialOptions,
    ) -> Result<Self> {
        let open_cfg = cfg.clone();
        let (reader, writer) = tokio::task::spawn_blocking(move || -> Result<_> {
            let reader = open_port(&open_cfg)?;
            let mut writer = reader
                .try_clone()
                .map_err(|e| open_error(e, &open_cfg.port))?;
            apply_lines(writer.as_mut(), open_cfg.dtr, open_cfg.rts, &open_cfg.port);
            Ok((reader, writer))
        })
        .await
        .map_err(|e| Error::other(format!("serial open task failed: {e}")))??;

        tracing::info!(port = %cfg.port, baud = cfg.baud, "serial port opened");

        let shared = Arc::new(Shared {
            name: cfg.port.clone(),
            stop: AtomicBool::new(false),
            port: Mutex::new(Some(writer)),
            lines: Mutex::new((cfg.dtr, cfg.rts)),
            cfg: Mutex::new(cfg.clone()),
        });
        let (cmd_tx, cmd_rx) = mpsc::channel(CMD_CHANNEL);
        let (rx_done_tx, rx_done) = oneshot::channel();
        let (tx_done_tx, tx_done) = oneshot::channel();

        let writer_shared = shared.clone();
        std::thread::Builder::new()
            .name(format!("portlab-serial-tx {}", cfg.port))
            .spawn(move || writer_loop(writer_shared, cmd_rx, tx_done_tx))
            .map_err(|e| Error::other(format!("cannot start serial writer thread: {e}")))?;

        let reader_shared = shared.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("portlab-serial-rx {}", cfg.port))
            .spawn(move || reader_loop(cfg, reader_shared, reader, events, opts, rx_done_tx));
        if let Err(e) = spawned {
            // Stop the writer thread we already started.
            shared.stop.store(true, Ordering::Release);
            return Err(Error::other(format!(
                "cannot start serial reader thread: {e}"
            )));
        }

        Ok(Self {
            shared,
            cmd_tx: Mutex::new(Some(cmd_tx)),
            done: Mutex::new(vec![rx_done, tx_done]),
        })
    }

    /// Direct, synchronous access to the port for other threads.
    pub fn handle(&self) -> SerialHandle {
        SerialHandle {
            shared: self.shared.clone(),
        }
    }

    fn sender(&self) -> Result<mpsc::Sender<Cmd>> {
        self.cmd_tx
            .lock()
            .clone()
            .ok_or_else(|| Error::new(ErrorCode::Disconnected, "serial port is closed"))
    }

    async fn request<T>(&self, make: impl FnOnce(oneshot::Sender<Result<T>>) -> Cmd) -> Result<T> {
        let tx = self.sender()?;
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.send(make(reply_tx))
            .await
            .map_err(|_| Error::new(ErrorCode::Disconnected, "serial port is closed"))?;
        drop(tx);
        reply_rx
            .await
            .map_err(|_| Error::new(ErrorCode::Disconnected, "serial port is closed"))?
    }

    pub async fn write(&self, data: Vec<u8>) -> Result<WriteOk> {
        let bytes = self.request(|reply| Cmd::Write { data, reply }).await?;
        Ok(WriteOk { bytes, peer: None })
    }

    pub async fn set_signals(&self, dtr: Option<bool>, rts: Option<bool>) -> Result<()> {
        self.request(|reply| Cmd::Signals { dtr, rts, reply }).await
    }

    pub async fn send_break(&self, duration: Duration) -> Result<()> {
        let duration = duration.clamp(Duration::from_millis(1), MAX_BREAK);
        self.request(|reply| Cmd::Break { duration, reply }).await
    }

    pub async fn shutdown(&self) {
        self.shared.stop.store(true, Ordering::Release);
        // Dropping the sender wakes the writer thread once in-flight requests are done.
        self.cmd_tx.lock().take();
        let done: Vec<_> = std::mem::take(&mut *self.done.lock());
        for rx in done {
            // Resolves (with Err) when the thread drops its sender on exit.
            if tokio::time::timeout(Duration::from_secs(3), rx)
                .await
                .is_err()
            {
                tracing::warn!(port = %self.shared.name, "serial thread did not stop in time");
            }
        }
        tracing::info!(port = %self.shared.name, "serial port closed");
    }
}

impl Drop for SerialTransport {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}

/// Cloneable, synchronous access to an open port (blocking calls: use from OS
/// threads or `spawn_blocking`, never directly on an async task).
#[derive(Clone)]
pub(crate) struct SerialHandle {
    shared: Arc<Shared>,
}

impl SerialHandle {
    pub fn port_name(&self) -> &str {
        &self.shared.name
    }

    /// Current line settings (including changes made by [`Self::reconfigure`]).
    pub fn config(&self) -> SerialConfig {
        self.shared.cfg.lock().clone()
    }

    /// Writes everything (one locked write sequence, never interleaved with other
    /// writers). Fails with `Disconnected` while the device is unplugged.
    pub fn write_all(&self, data: &[u8]) -> Result<usize> {
        if self.shared.stopped() {
            return Err(Error::new(ErrorCode::Disconnected, "serial port is closed"));
        }
        with_port(&self.shared, |p| write_all(p, data, &self.shared))
    }

    /// Applies new line settings (baud, data bits, parity, stop bits, flow) to the
    /// open port; they are also used when the device is reopened after an unplug.
    /// While the device is gone the settings are only stored.
    pub fn reconfigure(&self, new: &SerialConfig) -> Result<()> {
        {
            let mut cfg = self.shared.cfg.lock();
            cfg.baud = new.baud;
            cfg.data_bits = new.data_bits;
            cfg.parity = new.parity;
            cfg.stop_bits = new.stop_bits;
            cfg.flow = new.flow;
        }
        let mut guard = self.shared.port.lock();
        match guard.as_mut() {
            Some(p) => apply_settings(p.as_mut(), new),
            None => Ok(()),
        }
    }

    /// Sets DTR/RTS (re-applied after a reconnect).
    pub fn set_lines(&self, dtr: Option<bool>, rts: Option<bool>) -> Result<()> {
        {
            let mut lines = self.shared.lines.lock();
            if dtr.is_some() {
                lines.0 = dtr;
            }
            if rts.is_some() {
                lines.1 = rts;
            }
        }
        with_port(&self.shared, |p| {
            if let Some(level) = dtr {
                p.write_data_terminal_ready(level).map_err(lines_error)?;
            }
            if let Some(level) = rts {
                p.write_request_to_send(level).map_err(lines_error)?;
            }
            Ok(())
        })
    }

    /// Last requested DTR / RTS levels (None = never set: driver default).
    pub fn lines(&self) -> (Option<bool>, Option<bool>) {
        *self.shared.lines.lock()
    }

    /// Starts (true) or ends (false) a break condition on the TX line.
    pub fn set_break(&self, on: bool) -> Result<()> {
        with_port(&self.shared, |p| {
            if on {
                p.set_break().map_err(lines_error)
            } else {
                p.clear_break().map_err(lines_error)
            }
        })
    }

    /// Discards data received but not read (`input`) and/or written but not yet
    /// transmitted (`output`).
    pub fn purge(&self, input: bool, output: bool) -> Result<()> {
        let which = match (input, output) {
            (true, true) => serialport::ClearBuffer::All,
            (true, false) => serialport::ClearBuffer::Input,
            (false, true) => serialport::ClearBuffer::Output,
            (false, false) => return Ok(()),
        };
        with_port(&self.shared, |p| {
            p.clear(which).map_err(|e| {
                let mut err = Error::from(e);
                err.message = format!(
                    "{}: cannot purge buffers: {}",
                    self.shared.name, err.message
                );
                err
            })
        })
    }
}

// ───────────────────────────── opening ─────────────────────────────

fn data_bits_of(cfg: &SerialConfig) -> Result<serialport::DataBits> {
    Ok(match cfg.data_bits {
        5 => serialport::DataBits::Five,
        6 => serialport::DataBits::Six,
        7 => serialport::DataBits::Seven,
        8 => serialport::DataBits::Eight,
        n => {
            return Err(Error::invalid_config(format!(
                "data bits must be 5..8, got {n}"
            )))
        }
    })
}

fn stop_bits_of(cfg: &SerialConfig) -> Result<serialport::StopBits> {
    Ok(match cfg.stop_bits {
        1 => serialport::StopBits::One,
        2 => serialport::StopBits::Two,
        n => {
            return Err(Error::invalid_config(format!(
                "stop bits must be 1 or 2, got {n}"
            )))
        }
    })
}

fn parity_of(cfg: &SerialConfig) -> serialport::Parity {
    match cfg.parity {
        Parity::None => serialport::Parity::None,
        Parity::Odd => serialport::Parity::Odd,
        Parity::Even => serialport::Parity::Even,
    }
}

fn flow_of(cfg: &SerialConfig) -> serialport::FlowControl {
    match cfg.flow {
        FlowControl::None => serialport::FlowControl::None,
        FlowControl::Software => serialport::FlowControl::Software,
        FlowControl::Hardware => serialport::FlowControl::Hardware,
    }
}

/// Changes the line settings of an open port.
fn apply_settings(p: &mut dyn SerialPort, cfg: &SerialConfig) -> Result<()> {
    let data_bits = data_bits_of(cfg)?;
    let stop_bits = stop_bits_of(cfg)?;
    let map = |e: serialport::Error| {
        let mut err = Error::from(e);
        err.message = format!("{}: cannot change line settings: {}", cfg.port, err.message);
        err
    };
    match p.set_baud_rate(cfg.baud) {
        Ok(()) => {}
        // PTYs reject the macOS custom-baud ioctl; the rate is meaningless there anyway.
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        Err(e) if is_not_a_tty(&e) => {
            tracing::debug!(port = %cfg.port, "port rejects baud ioctl (virtual/PTY port); baud not applied");
        }
        Err(e) => return Err(map(e)),
    }
    p.set_data_bits(data_bits).map_err(map)?;
    p.set_parity(parity_of(cfg)).map_err(map)?;
    p.set_stop_bits(stop_bits).map_err(map)?;
    p.set_flow_control(flow_of(cfg)).map_err(map)?;
    Ok(())
}

fn open_port(cfg: &SerialConfig) -> Result<Box<dyn SerialPort>> {
    let data_bits = data_bits_of(cfg)?;
    let stop_bits = stop_bits_of(cfg)?;
    let parity = parity_of(cfg);
    let flow = flow_of(cfg);
    let builder = serialport::new(cfg.port.as_str(), cfg.baud)
        .data_bits(data_bits)
        .stop_bits(stop_bits)
        .parity(parity)
        .flow_control(flow)
        .timeout(IO_TIMEOUT);

    match builder.clone().open() {
        Ok(p) => Ok(p),
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        Err(e) if is_not_a_tty(&e) => {
            // PTYs (virtual ports, socat, PortLab's `vdev`) reject the macOS custom-baud
            // ioctl. The baud rate is meaningless for them, so open without setting it.
            tracing::info!(port = %cfg.port, "port rejects baud ioctl (virtual/PTY port); opening without baud");
            builder
                .baud_rate(0)
                .open()
                .map_err(|e| open_error(e, &cfg.port))
        }
        Err(e) => Err(open_error(e, &cfg.port)),
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn is_not_a_tty(e: &serialport::Error) -> bool {
    let m = e.to_string().to_lowercase();
    m.contains("typewriter") || m.contains("inappropriate ioctl")
}

/// Maps a serialport error, adding the port name and recognising lock failures
/// (another program holds the port) as `PortBusy`.
fn open_error(e: serialport::Error, port: &str) -> Error {
    let msg = e.to_string();
    let lower = msg.to_lowercase();
    let mut err = Error::from(e);
    if lower.contains("lock") && (lower.contains("exclusive") || lower.contains("shared")) {
        err.code = ErrorCode::PortBusy;
    }
    err.message = format!("{port}: {msg}");
    err
}

fn apply_lines(port: &mut dyn SerialPort, dtr: Option<bool>, rts: Option<bool>, name: &str) {
    if let Some(level) = dtr {
        if let Err(e) = port.write_data_terminal_ready(level) {
            tracing::debug!(port = %name, "cannot set DTR (unsupported by this port?): {e}");
        }
    }
    if let Some(level) = rts {
        if let Err(e) = port.write_request_to_send(level) {
            tracing::debug!(port = %name, "cannot set RTS (unsupported by this port?): {e}");
        }
    }
}

// ───────────────────────────── writer thread ─────────────────────────────

fn writer_loop(shared: Arc<Shared>, mut rx: mpsc::Receiver<Cmd>, _done: oneshot::Sender<()>) {
    while let Some(cmd) = rx.blocking_recv() {
        if shared.stopped() {
            reply_closed(cmd);
            continue;
        }
        match cmd {
            Cmd::Write { data, reply } => {
                let r = with_port(&shared, |p| write_all(p, &data, &shared));
                if let Err(e) = &r {
                    tracing::warn!(port = %shared.name, "serial write failed: {e}");
                }
                let _ = reply.send(r);
            }
            Cmd::Signals { dtr, rts, reply } => {
                let r = with_port(&shared, |p| {
                    if let Some(level) = dtr {
                        p.write_data_terminal_ready(level).map_err(lines_error)?;
                    }
                    if let Some(level) = rts {
                        p.write_request_to_send(level).map_err(lines_error)?;
                    }
                    Ok(())
                });
                if r.is_ok() {
                    let mut lines = shared.lines.lock();
                    if dtr.is_some() {
                        lines.0 = dtr;
                    }
                    if rts.is_some() {
                        lines.1 = rts;
                    }
                }
                let _ = reply.send(r);
            }
            Cmd::Break { duration, reply } => {
                let r = with_port(&shared, |p| {
                    p.set_break().map_err(lines_error)?;
                    std::thread::sleep(duration);
                    p.clear_break().map_err(lines_error)
                });
                let _ = reply.send(r);
            }
        }
    }
    // Release the device handle as soon as the writer is done.
    shared.port.lock().take();
}

fn reply_closed(cmd: Cmd) {
    let closed = || Error::new(ErrorCode::Disconnected, "serial port is closed");
    match cmd {
        Cmd::Write { reply, .. } => {
            let _ = reply.send(Err(closed()));
        }
        Cmd::Signals { reply, .. } | Cmd::Break { reply, .. } => {
            let _ = reply.send(Err(closed()));
        }
    }
}

fn with_port<T>(shared: &Shared, f: impl FnOnce(&mut dyn SerialPort) -> Result<T>) -> Result<T> {
    let mut guard = shared.port.lock();
    match guard.as_mut() {
        Some(p) => f(p.as_mut()),
        None => Err(Error::new(
            ErrorCode::Disconnected,
            format!("{} is disconnected", shared.name),
        )),
    }
}

fn lines_error(e: serialport::Error) -> Error {
    let mut err = Error::from(e);
    err.message = format!("control lines not supported by this port: {}", err.message);
    if err.code == ErrorCode::Other {
        err.code = ErrorCode::Io;
    }
    err
}

/// Writes everything, retrying on poll timeouts. Fails if the port makes no
/// progress for [`WRITE_STALL_LIMIT`] or the transport is shutting down.
fn write_all(port: &mut dyn SerialPort, data: &[u8], shared: &Shared) -> Result<usize> {
    let mut off = 0;
    let mut last_progress = Instant::now();
    while off < data.len() {
        if shared.stopped() {
            return Err(Error::new(
                ErrorCode::Disconnected,
                "serial port is closing",
            ));
        }
        match port.write(&data[off..]) {
            Ok(0) => {
                if last_progress.elapsed() > WRITE_STALL_LIMIT {
                    return Err(stalled());
                }
            }
            Ok(n) => {
                off += n;
                last_progress = Instant::now();
            }
            Err(e)
                if matches!(
                    e.kind(),
                    IoKind::TimedOut | IoKind::WouldBlock | IoKind::Interrupted
                ) =>
            {
                if last_progress.elapsed() > WRITE_STALL_LIMIT {
                    return Err(stalled());
                }
            }
            Err(e) => {
                let mut err = Error::from(e);
                err.message = format!("{}: write failed: {}", shared.name, err.message);
                return Err(err);
            }
        }
    }
    Ok(off)
}

fn stalled() -> Error {
    Error::new(
        ErrorCode::Timeout,
        "serial write made no progress for 10 s (flow control holding the line?)",
    )
}

// ───────────────────────────── reader thread ─────────────────────────────

struct SignalPoller {
    supported: bool,
    last: Option<ModemSignals>,
    next: Instant,
}

impl SignalPoller {
    fn new() -> Self {
        Self {
            supported: true,
            last: None,
            next: Instant::now(),
        }
    }

    fn reset(&mut self) {
        *self = Self::new();
    }

    /// Returns the new signal levels when they changed since the last poll.
    fn poll(&mut self, port: &mut dyn SerialPort, name: &str) -> Option<ModemSignals> {
        if !self.supported {
            return None;
        }
        let now = Instant::now();
        if now < self.next {
            return None;
        }
        self.next = now + SIGNAL_POLL;
        let mut read = || -> serialport::Result<ModemSignals> {
            Ok(ModemSignals {
                cts: port.read_clear_to_send()?,
                dsr: port.read_data_set_ready()?,
                cd: port.read_carrier_detect()?,
                ri: port.read_ring_indicator()?,
            })
        };
        match read() {
            Ok(s) if self.last != Some(s) => {
                self.last = Some(s);
                Some(s)
            }
            Ok(_) => None,
            Err(e) => {
                self.supported = false;
                tracing::debug!(port = %name, "modem status lines unsupported, polling disabled: {e}");
                None
            }
        }
    }
}

/// Sleeps `total`, waking early (returning false) if the transport stops.
fn sleep_unless_stopped(shared: &Shared, total: Duration) -> bool {
    let end = Instant::now() + total;
    while Instant::now() < end {
        if shared.stopped() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50).min(end - Instant::now()));
    }
    !shared.stopped()
}

fn reader_loop(
    cfg: SerialConfig,
    shared: Arc<Shared>,
    reader: Box<dyn SerialPort>,
    events: EventTx,
    opts: SerialOptions,
    _done: oneshot::Sender<()>,
) {
    let mut port = Some(reader);
    let mut buf = vec![0u8; READ_BUF];
    let mut signals = SignalPoller::new();
    if matches!(opts.signals, SignalSink::Off) {
        signals.supported = false;
    }

    while !shared.stopped() {
        let Some(p) = port.as_mut() else {
            // Device gone: try to reopen it every second until it returns or we are closed.
            if !sleep_unless_stopped(&shared, REOPEN_INTERVAL) {
                break;
            }
            let (dtr, rts) = *shared.lines.lock();
            let current = shared.cfg.lock().clone();
            match reopen(&current, dtr, rts) {
                Ok((r, w)) => {
                    *shared.port.lock() = Some(w);
                    port = Some(r);
                    signals.reset();
                    if matches!(opts.signals, SignalSink::Off) {
                        signals.supported = false;
                    }
                    tracing::info!(port = %cfg.port, "serial device is back; reconnected");
                    let ok = events
                        .blocking_send(TransportEvent::State {
                            state: SessionState::Connected,
                            message: Some(format!("{} reconnected", cfg.port)),
                        })
                        .is_ok();
                    if !ok {
                        break;
                    }
                }
                Err(e) => tracing::trace!(port = %cfg.port, "reopen failed: {e}"),
            }
            continue;
        };

        let lost = match p.read(&mut buf) {
            Ok(0) => {
                // POSIX: a readable fd returning 0 bytes is a hang-up.
                if cfg!(unix) {
                    Some("device hung up".to_string())
                } else {
                    None
                }
            }
            Ok(n) => {
                let ts = crate::types::now_us();
                let len = n + drain_buffered(p.as_mut(), &mut buf[n..]);
                if let Some(forward) = &opts.forward {
                    // Pass-through first: framing only affects how chunks are displayed.
                    forward(&buf[..len]);
                }
                let ev = TransportEvent::Data {
                    peer: opts.peer.clone(),
                    data: buf[..len].to_vec(),
                    ts,
                    boundary: false,
                };
                if events.blocking_send(ev).is_err() {
                    break; // session gone
                }
                None
            }
            Err(e)
                if matches!(
                    e.kind(),
                    IoKind::TimedOut | IoKind::WouldBlock | IoKind::Interrupted
                ) =>
            {
                None
            }
            Err(e) => Some(e.to_string()),
        };

        if let Some(reason) = lost {
            if shared.stopped() {
                break;
            }
            tracing::warn!(port = %cfg.port, "serial device lost ({reason}); will retry every second");
            port = None;
            shared.port.lock().take();
            let err = Error::new(
                ErrorCode::Disconnected,
                format!("{} disconnected: {reason}", cfg.port),
            );
            let state = TransportEvent::State {
                state: SessionState::Reconnecting,
                message: Some(format!("waiting for {} to come back", cfg.port)),
            };
            if events.blocking_send(TransportEvent::Error(err)).is_err()
                || events.blocking_send(state).is_err()
            {
                break;
            }
            continue;
        }

        if let Some(s) = signals.poll(p.as_mut(), &cfg.port) {
            match &opts.signals {
                SignalSink::Events => {
                    if events.blocking_send(TransportEvent::Signals(s)).is_err() {
                        break;
                    }
                }
                SignalSink::Call(f) => f(s),
                SignalSink::Off => {}
            }
        }
    }
}

/// Reads whatever the driver has already buffered (no waiting), so fast streams
/// arrive as a few large chunks instead of many tiny ones. Returns bytes added.
fn drain_buffered(port: &mut dyn SerialPort, buf: &mut [u8]) -> usize {
    let mut len = 0;
    while len < buf.len() {
        match port.bytes_to_read() {
            Ok(avail) if avail > 0 => match port.read(&mut buf[len..]) {
                Ok(m) if m > 0 => len += m,
                // Errors resurface on the next regular read.
                _ => break,
            },
            _ => break,
        }
    }
    len
}

/// Reopens the port after an unplug and re-applies the last requested DTR/RTS levels.
fn reopen(
    cfg: &SerialConfig,
    dtr: Option<bool>,
    rts: Option<bool>,
) -> Result<(Box<dyn SerialPort>, Box<dyn SerialPort>)> {
    let reader = open_port(cfg)?;
    let mut writer = reader.try_clone().map_err(|e| open_error(e, &cfg.port))?;
    apply_lines(writer.as_mut(), dtr, rts, &cfg.port);
    Ok((reader, writer))
}
