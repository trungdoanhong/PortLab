//! Modbus RTU (with CRC check) and Modbus TCP (MBAP header) request/response decoding.
//!
//! A frame on the wire does not say whether it is a request or a response, so
//! the decoder guesses from the length of the PDU:
//!
//! | FC | request PDU | response PDU |
//! |----|-------------|--------------|
//! | 01-04 | `fc start qty` (5 bytes) | `fc byteCount data…` (2 + n) |
//! | 05, 06 | `fc addr value` (5) | identical echo |
//! | 0F, 10 | `fc start qty byteCount data…` (6 + n) | `fc start qty` (5) |
//! | 0x80+fc | — | `fc exceptionCode` (2) |
//!
//! When both readings are possible (FC 01/02 with a 3-byte payload) the
//! request reading wins if its quantity is plausible.

use super::{field, hex_str};
use crate::pipeline::checksum::crc16_modbus;
use crate::types::{Decoded, DecodedField};

pub const RTU_ID: &str = "modbus-rtu";
pub const TCP_ID: &str = "modbus-tcp";

/// Max values listed in the one-line summary.
const SUMMARY_VALUES: usize = 8;

pub fn function_name(fc: u8) -> &'static str {
    match fc {
        0x01 => "Read Coils",
        0x02 => "Read Discrete Inputs",
        0x03 => "Read Holding Registers",
        0x04 => "Read Input Registers",
        0x05 => "Write Single Coil",
        0x06 => "Write Single Register",
        0x07 => "Read Exception Status",
        0x08 => "Diagnostics",
        0x0B => "Get Comm Event Counter",
        0x0C => "Get Comm Event Log",
        0x0F => "Write Multiple Coils",
        0x10 => "Write Multiple Registers",
        0x11 => "Report Server ID",
        0x14 => "Read File Record",
        0x15 => "Write File Record",
        0x16 => "Mask Write Register",
        0x17 => "Read/Write Multiple Registers",
        0x18 => "Read FIFO Queue",
        0x2B => "Encapsulated Interface Transport",
        _ => "Unknown function",
    }
}

pub fn exception_name(code: u8) -> &'static str {
    match code {
        0x01 => "Illegal Function",
        0x02 => "Illegal Data Address",
        0x03 => "Illegal Data Value",
        0x04 => "Server Device Failure",
        0x05 => "Acknowledge",
        0x06 => "Server Device Busy",
        0x08 => "Memory Parity Error",
        0x0A => "Gateway Path Unavailable",
        0x0B => "Gateway Target Device Failed to Respond",
        _ => "Unknown exception",
    }
}

fn be16(b: &[u8], i: usize) -> u16 {
    u16::from_be_bytes([b[i], b[i + 1]])
}

fn num(v: u16) -> String {
    format!("{v} (0x{v:04X})")
}

/// Result of decoding a PDU: "Read Holding Registers", "→ 2 regs: 1, 2", valid.
struct Pdu {
    name: String,
    detail: String,
    valid: bool,
}

/// Decode a Modbus PDU (function code + data). `base` = offset of the PDU in the frame.
fn decode_pdu(pdu: &[u8], base: usize, out: &mut Vec<DecodedField>) -> Pdu {
    let Some(&fc) = pdu.first() else {
        return Pdu {
            name: "Empty PDU".into(),
            detail: String::new(),
            valid: false,
        };
    };
    let at = |i: usize| base + i;

    // ── exception response ──
    if fc & 0x80 != 0 {
        let orig = fc & 0x7F;
        let name = format!("Exception ({})", function_name(orig));
        out.push(field(
            "Function",
            format!("0x{fc:02X} {name}"),
            at(0),
            at(1),
            true,
        ));
        return match pdu.get(1) {
            Some(&code) => {
                out.push(field(
                    "Exception code",
                    format!("0x{code:02X} {}", exception_name(code)),
                    at(1),
                    at(2),
                    true,
                ));
                let valid = pdu.len() == 2;
                if !valid {
                    extra(pdu, 2, base, out);
                }
                Pdu {
                    name,
                    detail: format!("0x{code:02X} {}", exception_name(code)),
                    valid,
                }
            }
            None => {
                out.push(field("Exception code", "missing", at(1), at(1), false));
                Pdu {
                    name,
                    detail: "truncated".into(),
                    valid: false,
                }
            }
        };
    }

    let fname = function_name(fc);
    out.push(field(
        "Function",
        format!("0x{fc:02X} {fname}"),
        at(0),
        at(1),
        true,
    ));
    let len = pdu.len();
    let mut p = Pdu {
        name: fname.to_string(),
        detail: String::new(),
        valid: true,
    };

    match fc {
        0x01..=0x04 => {
            let bits = fc <= 0x02;
            let max_qty: u16 = if bits { 2000 } else { 125 };
            let req_shape = len == 5;
            let req_plausible = req_shape && (1..=max_qty).contains(&be16(pdu, 3));
            let resp_ok = len >= 2
                && pdu[1] > 0
                && len == 2 + pdu[1] as usize
                && (bits || pdu[1].is_multiple_of(2));
            if req_plausible || (req_shape && !resp_ok) {
                let start = be16(pdu, 1);
                let qty = be16(pdu, 3);
                let qty_ok = (1..=max_qty).contains(&qty);
                out.push(field("Start address", num(start), at(1), at(3), true));
                out.push(field("Quantity", qty.to_string(), at(3), at(5), qty_ok));
                p.valid = qty_ok;
                p.detail = format!("request start={start} qty={qty}");
            } else if resp_ok {
                let bc = pdu[1] as usize;
                out.push(field("Byte count", bc.to_string(), at(1), at(2), true));
                let data = &pdu[2..];
                if bits {
                    for (i, byte) in data.iter().enumerate() {
                        let bits: Vec<&str> = (0..8)
                            .map(|b| if byte >> b & 1 == 1 { "1" } else { "0" })
                            .collect();
                        out.push(field(
                            format!("Bits {}-{}", i * 8, i * 8 + 7),
                            bits.join(" "),
                            at(2 + i),
                            at(3 + i),
                            true,
                        ));
                    }
                    p.detail = format!("→ {bc} byte(s): {}", hex_str(data, SUMMARY_VALUES));
                } else {
                    let regs: Vec<u16> = data
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|c| u16::from_be_bytes(*c))
                        .collect();
                    for (i, r) in regs.iter().enumerate() {
                        out.push(field(
                            format!("Register[{i}]"),
                            num(*r),
                            at(2 + i * 2),
                            at(4 + i * 2),
                            true,
                        ));
                    }
                    p.detail = format!("→ {} regs: {}", regs.len(), list(&regs));
                }
            } else {
                invalid_len(pdu, base, out, &mut p);
            }
        }
        0x05 | 0x06 => {
            if len == 5 {
                let addr = be16(pdu, 1);
                let value = be16(pdu, 3);
                out.push(field("Address", num(addr), at(1), at(3), true));
                if fc == 0x05 {
                    let (text, ok) = match value {
                        0xFF00 => ("ON (0xFF00)".to_string(), true),
                        0x0000 => ("OFF (0x0000)".to_string(), true),
                        v => (format!("invalid (0x{v:04X})"), false),
                    };
                    out.push(field("Value", text, at(3), at(5), ok));
                    p.valid = ok;
                    p.detail = format!(
                        "addr={addr} {}",
                        if value == 0xFF00 {
                            "ON"
                        } else if value == 0 {
                            "OFF"
                        } else {
                            "?"
                        }
                    );
                } else {
                    out.push(field("Value", num(value), at(3), at(5), true));
                    p.detail = format!("addr={addr} value={value}");
                }
            } else {
                invalid_len(pdu, base, out, &mut p);
            }
        }
        0x0F | 0x10 => {
            if len == 5 {
                let start = be16(pdu, 1);
                let qty = be16(pdu, 3);
                out.push(field("Start address", num(start), at(1), at(3), true));
                out.push(field("Quantity", qty.to_string(), at(3), at(5), qty > 0));
                p.valid = qty > 0;
                p.detail = format!("→ ok start={start} qty={qty}");
            } else if len >= 6 && len == 6 + pdu[5] as usize {
                let start = be16(pdu, 1);
                let qty = be16(pdu, 3);
                let bc = pdu[5] as usize;
                let expected_bc = if fc == 0x0F {
                    (qty as usize).div_ceil(8)
                } else {
                    qty as usize * 2
                };
                let bc_ok = bc == expected_bc && qty > 0;
                out.push(field("Start address", num(start), at(1), at(3), true));
                out.push(field("Quantity", qty.to_string(), at(3), at(5), qty > 0));
                out.push(field("Byte count", bc.to_string(), at(5), at(6), bc_ok));
                let data = &pdu[6..];
                if fc == 0x0F {
                    for (i, byte) in data.iter().enumerate() {
                        let bits: Vec<&str> = (0..8)
                            .map(|b| if byte >> b & 1 == 1 { "1" } else { "0" })
                            .collect();
                        out.push(field(
                            format!("Coils {}-{}", i * 8, i * 8 + 7),
                            bits.join(" "),
                            at(6 + i),
                            at(7 + i),
                            true,
                        ));
                    }
                    p.detail = format!("request start={start} qty={qty}");
                } else {
                    let regs: Vec<u16> = data
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|c| u16::from_be_bytes(*c))
                        .collect();
                    for (i, r) in regs.iter().enumerate() {
                        out.push(field(
                            format!("Register[{i}]"),
                            num(*r),
                            at(6 + i * 2),
                            at(8 + i * 2),
                            true,
                        ));
                    }
                    if data.len() % 2 == 1 {
                        extra(pdu, len - 1, base, out);
                    }
                    p.detail = format!("request start={start} qty={qty}: {}", list(&regs));
                }
                p.valid = bc_ok;
            } else {
                invalid_len(pdu, base, out, &mut p);
            }
        }
        _ => {
            if len > 1 {
                out.push(field("Data", hex_str(&pdu[1..], 64), at(1), at(len), true));
            }
            p.detail = format!("{} data byte(s)", len - 1);
        }
    }
    p
}

fn list(regs: &[u16]) -> String {
    let mut s: Vec<String> = regs
        .iter()
        .take(SUMMARY_VALUES)
        .map(|r| r.to_string())
        .collect();
    if regs.len() > SUMMARY_VALUES {
        s.push("…".into());
    }
    s.join(", ")
}

fn invalid_len(pdu: &[u8], base: usize, out: &mut Vec<DecodedField>, p: &mut Pdu) {
    if pdu.len() > 1 {
        out.push(field(
            "Data",
            hex_str(&pdu[1..], 64),
            base + 1,
            base + pdu.len(),
            false,
        ));
    }
    p.valid = false;
    p.detail = format!("unexpected length ({} PDU bytes)", pdu.len());
}

fn extra(pdu: &[u8], from: usize, base: usize, out: &mut Vec<DecodedField>) {
    if from < pdu.len() {
        out.push(field(
            "Extra bytes",
            hex_str(&pdu[from..], 64),
            base + from,
            base + pdu.len(),
            false,
        ));
    }
}

fn too_short(decoder: &str, data: &[u8], what: &str) -> Decoded {
    let mut fields = Vec::new();
    if !data.is_empty() {
        fields.push(field("Data", hex_str(data, 64), 0, data.len(), false));
    }
    Decoded {
        decoder: decoder.into(),
        summary: format!("Too short for {what} ({} bytes)", data.len()),
        valid: false,
        fields,
    }
}

/// Modbus RTU: `address | PDU | CRC16 (little-endian)`.
pub fn decode_rtu(data: &[u8]) -> Decoded {
    if data.len() < 4 {
        return too_short(RTU_ID, data, "Modbus RTU");
    }
    let n = data.len();
    let mut fields = Vec::new();
    let addr = data[0];
    let addr_text = if addr == 0 {
        "0 (broadcast)".to_string()
    } else {
        addr.to_string()
    };
    fields.push(field("Slave address", addr_text, 0, 1, true));
    let pdu = decode_pdu(&data[1..n - 2], 1, &mut fields);

    let received = u16::from_le_bytes([data[n - 2], data[n - 1]]);
    let expected = crc16_modbus(&data[..n - 2]);
    let crc_ok = received == expected;
    let crc_text = if crc_ok {
        format!("0x{received:04X} ✓")
    } else {
        format!("0x{received:04X} ✗ (expected 0x{expected:04X})")
    };
    fields.push(field("CRC", crc_text, n - 2, n, crc_ok));

    let mut summary = format!("{} #{addr}", pdu.name);
    if !pdu.detail.is_empty() {
        summary.push(' ');
        summary.push_str(&pdu.detail);
    }
    if !crc_ok {
        summary.push_str(" — CRC error");
    }
    Decoded {
        decoder: RTU_ID.into(),
        summary,
        valid: crc_ok && pdu.valid,
        fields,
    }
}

/// Modbus TCP: MBAP header (transaction id, protocol id = 0, length, unit id) + PDU.
pub fn decode_tcp(data: &[u8]) -> Decoded {
    if data.len() < 8 {
        return too_short(TCP_ID, data, "Modbus TCP");
    }
    let mut fields = Vec::new();
    let tid = be16(data, 0);
    let proto = be16(data, 2);
    let length = be16(data, 4) as usize;
    let unit = data[6];
    let proto_ok = proto == 0;
    // `length` counts the unit id + PDU.
    let available = data.len() - 6;
    let len_ok = length >= 2 && length <= available;
    fields.push(field("Transaction ID", num(tid), 0, 2, true));
    fields.push(field(
        "Protocol ID",
        if proto_ok {
            "0 (Modbus)".to_string()
        } else {
            format!("{proto} (expected 0)")
        },
        2,
        4,
        proto_ok,
    ));
    fields.push(field(
        "Length",
        if len_ok {
            length.to_string()
        } else {
            format!("{length} (frame has {available})")
        },
        4,
        6,
        len_ok,
    ));
    fields.push(field("Unit ID", unit.to_string(), 6, 7, true));

    let pdu_end = if len_ok { 6 + length } else { data.len() };
    let pdu = decode_pdu(&data[7..pdu_end], 7, &mut fields);
    let mut trailing_ok = true;
    if pdu_end < data.len() {
        trailing_ok = false;
        fields.push(field(
            "Extra bytes",
            hex_str(&data[pdu_end..], 64),
            pdu_end,
            data.len(),
            false,
        ));
    }
    let mut summary = format!("{} #{unit} tid={tid}", pdu.name);
    if !pdu.detail.is_empty() {
        summary.push(' ');
        summary.push_str(&pdu.detail);
    }
    if !len_ok {
        summary.push_str(" — length mismatch");
    }
    Decoded {
        decoder: TCP_ID.into(),
        summary,
        valid: proto_ok && len_ok && trailing_ok && pdu.valid,
        fields,
    }
}
