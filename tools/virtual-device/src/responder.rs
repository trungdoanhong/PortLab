//! Device behaviours shared by every transport (PTY, TCP, UDP).
//!
//! A [`Responder`] is a tiny state machine: it gets bytes written by PortLab
//! and returns the bytes the "device" answers with. Some devices also talk on
//! their own (NMEA GPS, throughput stream); they implement [`Responder::tick`].

use std::time::Duration;

use clap::ValueEnum;

use crate::{at::AtModem, modbus::ModbusSlave, nmea::NmeaGps, stream::CounterStream};

/// What the virtual device pretends to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Mode {
    /// Send every received byte straight back.
    Echo,
    /// AT-command modem (OK / ATI / AT+GMR / AT+CSQ / ERROR), CR LF framing.
    At,
    /// Modbus RTU slave, id 1 (FC 03/04/06/16), CRC-16/MODBUS.
    Modbus,
    /// Modbus TCP server, unit id 1 (MBAP header, no CRC). For TCP/UDP only.
    ModbusTcp,
    /// GPS receiver emitting $GPGGA and $GPRMC once per second.
    Nmea,
    /// Counter text at `--rate` bytes per second, for throughput tests.
    Stream,
}

/// A simulated device.
pub trait Responder: Send {
    /// Bytes received from PortLab. Returns the reply (may be empty).
    fn on_data(&mut self, input: &[u8]) -> Vec<u8>;

    /// If `Some`, [`Responder::tick`] is called at this interval.
    fn tick_interval(&self) -> Option<Duration> {
        None
    }

    /// Unsolicited output produced on each tick.
    fn tick(&mut self) -> Vec<u8> {
        Vec::new()
    }
}

/// Echo device.
#[derive(Debug, Default)]
pub struct Echo;

impl Responder for Echo {
    fn on_data(&mut self, input: &[u8]) -> Vec<u8> {
        input.to_vec()
    }
}

/// Build a fresh device for one connection.
pub fn make(mode: Mode, rate: u32) -> Box<dyn Responder> {
    match mode {
        Mode::Echo => Box::new(Echo),
        Mode::At => Box::new(AtModem::new()),
        Mode::Modbus => Box::new(ModbusSlave::rtu(1)),
        Mode::ModbusTcp => Box::new(ModbusSlave::tcp(1)),
        Mode::Nmea => Box::new(NmeaGps::new()),
        Mode::Stream => Box::new(CounterStream::new(rate)),
    }
}

/// "01 03 00 00" style dump for verbose logging (truncated).
pub fn hex_preview(data: &[u8]) -> String {
    const MAX: usize = 48;
    let mut s: String = data
        .iter()
        .take(MAX)
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ");
    if data.len() > MAX {
        s.push_str(&format!(" … (+{} bytes)", data.len() - MAX));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echo_returns_input() {
        let mut e = Echo;
        assert_eq!(e.on_data(b"hello\r\n"), b"hello\r\n");
        assert!(e.tick_interval().is_none());
    }

    #[test]
    fn hex_preview_truncates() {
        assert_eq!(hex_preview(&[1, 0xab]), "01 AB");
        assert!(hex_preview(&[0u8; 100]).ends_with("(+52 bytes)"));
    }
}
