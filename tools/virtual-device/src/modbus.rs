//! Modbus slave with 100 holding and 100 input registers.
//!
//! Supported functions: 03 Read Holding Registers, 04 Read Input Registers,
//! 06 Write Single Register, 16 (0x10) Write Multiple Registers. Anything else
//! gets exception 01. Addresses outside 0..100 get exception 02, bad
//! quantities exception 03.
//!
//! Two framings: RTU (`addr pdu crc16`, CRC low byte first) and Modbus TCP
//! (MBAP header `tid pid len unit` + pdu, no CRC).

use std::time::{Duration, Instant};

use crate::responder::Responder;

pub const REGISTER_COUNT: usize = 100;

/// RTU frames separated by more than this much silence are treated as new frames.
const RTU_GAP: Duration = Duration::from_millis(50);
const MAX_RTU_FRAME: usize = 256;

pub const EX_ILLEGAL_FUNCTION: u8 = 0x01;
pub const EX_ILLEGAL_ADDRESS: u8 = 0x02;
pub const EX_ILLEGAL_VALUE: u8 = 0x03;

/// CRC-16/MODBUS (poly 0xA001 reflected, init 0xFFFF).
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= b as u16;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

/// Append the CRC low byte first, as on the wire.
pub fn with_crc(mut frame: Vec<u8>) -> Vec<u8> {
    let c = crc16(&frame);
    frame.extend_from_slice(&c.to_le_bytes());
    frame
}

fn crc_ok(frame: &[u8]) -> bool {
    frame.len() >= 4 && {
        let (body, tail) = frame.split_at(frame.len() - 2);
        crc16(body).to_le_bytes() == [tail[0], tail[1]]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Framing {
    Rtu,
    Tcp,
}

#[derive(Debug)]
pub struct ModbusSlave {
    id: u8,
    framing: Framing,
    pub holding: [u16; REGISTER_COUNT],
    pub input: [u16; REGISTER_COUNT],
    buf: Vec<u8>,
    last_rx: Option<Instant>,
}

impl ModbusSlave {
    fn new(id: u8, framing: Framing) -> Self {
        let mut holding = [0u16; REGISTER_COUNT];
        let mut input = [0u16; REGISTER_COUNT];
        for i in 0..REGISTER_COUNT {
            holding[i] = i as u16;
            input[i] = 1000 + i as u16;
        }
        // A few "sensor" values so decoders show something meaningful.
        input[0] = 253; // 25.3 °C
        input[1] = 655; // 65.5 %RH
        input[2] = 1013; // 1013 hPa
        Self {
            id,
            framing,
            holding,
            input,
            buf: Vec::new(),
            last_rx: None,
        }
    }

    pub fn rtu(id: u8) -> Self {
        Self::new(id, Framing::Rtu)
    }

    pub fn tcp(id: u8) -> Self {
        Self::new(id, Framing::Tcp)
    }

    /// Execute one PDU (function code + data) and return the response PDU.
    pub fn process_pdu(&mut self, pdu: &[u8]) -> Vec<u8> {
        let Some(&fc) = pdu.first() else {
            return vec![0x80, EX_ILLEGAL_FUNCTION];
        };
        let ex = |code: u8| vec![fc | 0x80, code];
        let u16_at = |i: usize| -> Option<u16> {
            Some(u16::from_be_bytes([*pdu.get(i)?, *pdu.get(i + 1)?]))
        };
        match fc {
            0x03 | 0x04 => {
                let (Some(start), Some(qty)) = (u16_at(1), u16_at(3)) else {
                    return ex(EX_ILLEGAL_VALUE);
                };
                if qty == 0 || qty > 125 {
                    return ex(EX_ILLEGAL_VALUE);
                }
                let (start, qty) = (start as usize, qty as usize);
                if start + qty > REGISTER_COUNT {
                    return ex(EX_ILLEGAL_ADDRESS);
                }
                let regs = if fc == 0x03 {
                    &self.holding
                } else {
                    &self.input
                };
                let mut out = vec![fc, (qty * 2) as u8];
                for r in &regs[start..start + qty] {
                    out.extend_from_slice(&r.to_be_bytes());
                }
                out
            }
            0x06 => {
                let (Some(addr), Some(value)) = (u16_at(1), u16_at(3)) else {
                    return ex(EX_ILLEGAL_VALUE);
                };
                if addr as usize >= REGISTER_COUNT {
                    return ex(EX_ILLEGAL_ADDRESS);
                }
                self.holding[addr as usize] = value;
                pdu[..5].to_vec()
            }
            0x10 => {
                let (Some(start), Some(qty), Some(&count)) = (u16_at(1), u16_at(3), pdu.get(5))
                else {
                    return ex(EX_ILLEGAL_VALUE);
                };
                if qty == 0 || qty > 123 || count as usize != qty as usize * 2 {
                    return ex(EX_ILLEGAL_VALUE);
                }
                if pdu.len() < 6 + count as usize {
                    return ex(EX_ILLEGAL_VALUE);
                }
                let (start, qty) = (start as usize, qty as usize);
                if start + qty > REGISTER_COUNT {
                    return ex(EX_ILLEGAL_ADDRESS);
                }
                for i in 0..qty {
                    self.holding[start + i] = u16_at(6 + i * 2).unwrap_or(0);
                }
                pdu[..5].to_vec()
            }
            _ => ex(EX_ILLEGAL_FUNCTION),
        }
    }

    /// Handle a complete, CRC-checked RTU frame.
    fn handle_rtu_frame(&mut self, frame: &[u8]) -> Vec<u8> {
        let addr = frame[0];
        let pdu = &frame[1..frame.len() - 2];
        if addr == 0 {
            // Broadcast: execute writes, never reply.
            if matches!(pdu.first(), Some(0x06 | 0x10)) {
                self.process_pdu(pdu);
            }
            return Vec::new();
        }
        if addr != self.id {
            return Vec::new();
        }
        let mut resp = vec![addr];
        resp.extend(self.process_pdu(pdu));
        with_crc(resp)
    }

    /// Expected RTU request length, if it can be known from the header.
    fn rtu_expected_len(buf: &[u8]) -> Option<Option<usize>> {
        match buf.get(1)? {
            0x03 | 0x04 | 0x06 => Some(Some(8)),
            0x10 => Some(buf.get(6).map(|&n| 9 + n as usize)),
            _ => Some(None),
        }
    }

    /// `buf` starts with a complete, CRC-valid request of a known function.
    fn complete_known_frame(buf: &[u8]) -> bool {
        matches!(Self::rtu_expected_len(buf), Some(Some(n)) if n <= buf.len() && crc_ok(&buf[..n]))
    }

    fn feed_rtu(&mut self, input: &[u8], now: Instant) -> Vec<u8> {
        if let Some(last) = self.last_rx {
            if now.duration_since(last) > RTU_GAP {
                self.buf.clear();
            }
        }
        self.last_rx = Some(now);
        self.buf.extend_from_slice(input);

        let mut out = Vec::new();
        loop {
            if self.buf.len() < 4 {
                break;
            }
            match Self::rtu_expected_len(&self.buf) {
                // Function 0x10 header still incomplete.
                Some(Some(n)) if n > MAX_RTU_FRAME => {
                    self.buf.remove(0);
                }
                Some(Some(n)) => {
                    if self.buf.len() < n {
                        break;
                    }
                    if crc_ok(&self.buf[..n]) {
                        let frame: Vec<u8> = self.buf.drain(..n).collect();
                        out.extend(self.handle_rtu_frame(&frame));
                    } else {
                        // Not a frame boundary: resync one byte later.
                        self.buf.remove(0);
                    }
                }
                Some(None) if self.buf.get(1) == Some(&0x10) => break,
                _ => {
                    // Unknown function: the frame ends where the CRC matches.
                    let found = (4..=self.buf.len()).find(|&n| crc_ok(&self.buf[..n]));
                    match found {
                        Some(n) => {
                            let frame: Vec<u8> = self.buf.drain(..n).collect();
                            out.extend(self.handle_rtu_frame(&frame));
                        }
                        None => {
                            // Leading garbage? Skip to a complete known frame if one follows.
                            if let Some(k) = (1..self.buf.len())
                                .find(|&k| Self::complete_known_frame(&self.buf[k..]))
                            {
                                self.buf.drain(..k);
                                continue;
                            }
                            if self.buf.len() > MAX_RTU_FRAME {
                                self.buf.clear();
                            }
                            break;
                        }
                    }
                }
            }
        }
        out
    }

    fn feed_tcp(&mut self, input: &[u8]) -> Vec<u8> {
        self.buf.extend_from_slice(input);
        let mut out = Vec::new();
        while self.buf.len() >= 7 {
            let tid = [self.buf[0], self.buf[1]];
            let pid = u16::from_be_bytes([self.buf[2], self.buf[3]]);
            let len = u16::from_be_bytes([self.buf[4], self.buf[5]]) as usize;
            if pid != 0 || !(2..=254).contains(&len) {
                // Garbage: drop everything we have and wait for the next request.
                self.buf.clear();
                break;
            }
            let total = 6 + len;
            if self.buf.len() < total {
                break;
            }
            let frame: Vec<u8> = self.buf.drain(..total).collect();
            let unit = frame[6];
            // Gateways commonly address the server as 0 or 255.
            if unit != self.id && unit != 0 && unit != 0xFF {
                continue;
            }
            let pdu = self.process_pdu(&frame[7..]);
            out.extend_from_slice(&tid);
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(&((pdu.len() + 1) as u16).to_be_bytes());
            out.push(unit);
            out.extend(pdu);
        }
        out
    }

    /// Feed bytes with an explicit receive time (used by tests for RTU gaps).
    pub fn feed_at(&mut self, input: &[u8], now: Instant) -> Vec<u8> {
        match self.framing {
            Framing::Rtu => self.feed_rtu(input, now),
            Framing::Tcp => self.feed_tcp(input),
        }
    }
}

impl Responder for ModbusSlave {
    fn on_data(&mut self, input: &[u8]) -> Vec<u8> {
        self.feed_at(input, Instant::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(bytes: &[u8]) -> Vec<u8> {
        with_crc(bytes.to_vec())
    }

    fn rtu(s: &mut ModbusSlave, bytes: &[u8]) -> Vec<u8> {
        s.on_data(bytes)
    }

    #[test]
    fn crc_known_vectors() {
        // Classic example: 01 03 00 00 00 0A -> C5 CD
        assert_eq!(
            req(&[0x01, 0x03, 0x00, 0x00, 0x00, 0x0A]),
            [0x01, 0x03, 0x00, 0x00, 0x00, 0x0A, 0xC5, 0xCD]
        );
        // CRC-16/MODBUS check value for "123456789".
        assert_eq!(crc16(b"123456789"), 0x4B37);
    }

    #[test]
    fn read_holding_registers() {
        let mut s = ModbusSlave::rtu(1);
        let r = rtu(&mut s, &req(&[0x01, 0x03, 0x00, 0x00, 0x00, 0x02]));
        assert_eq!(r, req(&[0x01, 0x03, 0x04, 0x00, 0x00, 0x00, 0x01]));
        assert!(crc_ok(&r));
    }

    #[test]
    fn read_input_registers() {
        let mut s = ModbusSlave::rtu(1);
        let r = rtu(&mut s, &req(&[0x01, 0x04, 0x00, 0x00, 0x00, 0x01]));
        assert_eq!(r, req(&[0x01, 0x04, 0x02, 0x00, 0xFD])); // 253
    }

    #[test]
    fn write_single_then_read_back() {
        let mut s = ModbusSlave::rtu(1);
        let w = req(&[0x01, 0x06, 0x00, 0x05, 0x12, 0x34]);
        assert_eq!(rtu(&mut s, &w), w, "FC06 echoes the request");
        let r = rtu(&mut s, &req(&[0x01, 0x03, 0x00, 0x05, 0x00, 0x01]));
        assert_eq!(r, req(&[0x01, 0x03, 0x02, 0x12, 0x34]));
    }

    #[test]
    fn write_multiple() {
        let mut s = ModbusSlave::rtu(1);
        let w = req(&[
            0x01, 0x10, 0x00, 0x0A, 0x00, 0x02, 0x04, 0xAA, 0xBB, 0xCC, 0xDD,
        ]);
        assert_eq!(rtu(&mut s, &w), req(&[0x01, 0x10, 0x00, 0x0A, 0x00, 0x02]));
        assert_eq!(s.holding[10], 0xAABB);
        assert_eq!(s.holding[11], 0xCCDD);
    }

    #[test]
    fn exception_on_bad_address() {
        let mut s = ModbusSlave::rtu(1);
        let r = rtu(&mut s, &req(&[0x01, 0x03, 0x00, 0x63, 0x00, 0x02])); // 99 + 2 > 100
        assert_eq!(r, req(&[0x01, 0x83, EX_ILLEGAL_ADDRESS]));
        let r = rtu(&mut s, &req(&[0x01, 0x06, 0x01, 0x00, 0x00, 0x01]));
        assert_eq!(r, req(&[0x01, 0x86, EX_ILLEGAL_ADDRESS]));
    }

    #[test]
    fn exception_on_bad_quantity_and_function() {
        let mut s = ModbusSlave::rtu(1);
        let r = rtu(&mut s, &req(&[0x01, 0x04, 0x00, 0x00, 0x00, 0x00]));
        assert_eq!(r, req(&[0x01, 0x84, EX_ILLEGAL_VALUE]));
        let r = rtu(&mut s, &req(&[0x01, 0x01, 0x00, 0x00, 0x00, 0x08]));
        assert_eq!(r, req(&[0x01, 0x81, EX_ILLEGAL_FUNCTION]));
        // FC16 with byte count not matching quantity.
        let r = rtu(
            &mut s,
            &req(&[0x01, 0x10, 0x00, 0x00, 0x00, 0x02, 0x02, 0x00, 0x01]),
        );
        assert_eq!(r, req(&[0x01, 0x90, EX_ILLEGAL_VALUE]));
    }

    #[test]
    fn bad_crc_and_other_slave_ignored() {
        let mut s = ModbusSlave::rtu(1);
        let mut bad = req(&[0x01, 0x03, 0x00, 0x00, 0x00, 0x01]);
        bad[7] ^= 0xFF;
        assert!(rtu(&mut s, &bad).is_empty());
        let t = Instant::now() + Duration::from_secs(1);
        assert!(s
            .feed_at(&req(&[0x02, 0x03, 0x00, 0x00, 0x00, 0x01]), t)
            .is_empty());
    }

    #[test]
    fn broadcast_write_has_no_reply() {
        let mut s = ModbusSlave::rtu(1);
        assert!(rtu(&mut s, &req(&[0x00, 0x06, 0x00, 0x01, 0x00, 0x2A])).is_empty());
        assert_eq!(s.holding[1], 42);
    }

    #[test]
    fn frame_split_across_chunks_and_back_to_back() {
        let mut s = ModbusSlave::rtu(1);
        let f = req(&[0x01, 0x03, 0x00, 0x00, 0x00, 0x01]);
        let t0 = Instant::now();
        assert!(s.feed_at(&f[..3], t0).is_empty());
        let r = s.feed_at(&f[3..], t0 + Duration::from_millis(5));
        assert_eq!(r, req(&[0x01, 0x03, 0x02, 0x00, 0x00]));

        let mut two = f.clone();
        two.extend(req(&[0x01, 0x04, 0x00, 0x01, 0x00, 0x01]));
        let r = s.feed_at(&two, t0 + Duration::from_millis(10));
        let mut expected = req(&[0x01, 0x03, 0x02, 0x00, 0x00]);
        expected.extend(req(&[0x01, 0x04, 0x02, 0x02, 0x8F])); // 655
        assert_eq!(r, expected);
    }

    #[test]
    fn stale_partial_frame_discarded_after_gap() {
        let mut s = ModbusSlave::rtu(1);
        let t0 = Instant::now();
        assert!(s.feed_at(&[0x01, 0x03, 0x00], t0).is_empty());
        let r = s.feed_at(
            &req(&[0x01, 0x03, 0x00, 0x00, 0x00, 0x01]),
            t0 + Duration::from_millis(500),
        );
        assert_eq!(r, req(&[0x01, 0x03, 0x02, 0x00, 0x00]));
    }

    #[test]
    fn leading_garbage_resyncs() {
        let mut s = ModbusSlave::rtu(1);
        let mut data = vec![0xFF, 0x55];
        data.extend(req(&[0x01, 0x03, 0x00, 0x02, 0x00, 0x01]));
        assert_eq!(rtu(&mut s, &data), req(&[0x01, 0x03, 0x02, 0x00, 0x02]));
    }

    #[test]
    fn modbus_tcp_mbap() {
        let mut s = ModbusSlave::tcp(1);
        let request = [0x12, 0x34, 0, 0, 0, 6, 1, 0x03, 0x00, 0x00, 0x00, 0x02];
        let r = s.on_data(&request);
        assert_eq!(r, [0x12, 0x34, 0, 0, 0, 7, 1, 0x03, 0x04, 0, 0, 0, 1]);
        // Split request + exception.
        let bad = [0x00, 0x01, 0, 0, 0, 6, 1, 0x04, 0x00, 0x64, 0x00, 0x01];
        assert!(s.on_data(&bad[..5]).is_empty());
        assert_eq!(
            s.on_data(&bad[5..]),
            [0x00, 0x01, 0, 0, 0, 3, 1, 0x84, EX_ILLEGAL_ADDRESS]
        );
    }
}
