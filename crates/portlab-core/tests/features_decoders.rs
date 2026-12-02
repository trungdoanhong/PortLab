//! Built-in and custom decoders with real frames.

use portlab_core::features::decoders::custom::CustomDecoderSpec;
use portlab_core::features::DecoderRegistry;
use portlab_core::pipeline::checksum::crc16_modbus;
use portlab_core::{Decoded, DecodedField};
use serde_json::json;

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

fn dec(id: &str, frame: &[u8]) -> Decoded {
    DecoderRegistry::new().decode(id, frame).unwrap()
}

fn f<'a>(d: &'a Decoded, name: &str) -> &'a DecodedField {
    d.fields
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no field {name} in {d:#?}"))
}

#[test]
fn rtu_read_holding_request_and_response() {
    let req = dec("modbus-rtu", &hex("11 03 00 6B 00 03 76 87"));
    assert!(req.valid, "{req:#?}");
    assert_eq!(f(&req, "Slave address").value, "17");
    assert_eq!(f(&req, "Function").value, "0x03 Read Holding Registers");
    assert_eq!(f(&req, "Start address").value, "107 (0x006B)");
    assert_eq!(f(&req, "Quantity").value, "3");
    assert!(f(&req, "CRC").ok);
    assert!(req.summary.contains("request"), "{}", req.summary);

    let resp = dec("modbus-rtu", &hex("11 03 06 AE 41 56 52 43 40 49 AD"));
    assert!(resp.valid, "{resp:#?}");
    assert_eq!(f(&resp, "Byte count").value, "6");
    assert_eq!(f(&resp, "Register[0]").value, "44609 (0xAE41)");
    assert_eq!(f(&resp, "Register[2]").value, "17216 (0x4340)");
    let r2 = f(&resp, "Register[2]");
    assert_eq!((r2.start, r2.end), (7, 9));
    assert!(resp.summary.contains("3 regs"), "{}", resp.summary);
}

#[test]
fn rtu_crc_mismatch() {
    let d = dec("modbus-rtu", &hex("11 03 00 6B 00 03 76 88"));
    assert!(!d.valid);
    let crc = f(&d, "CRC");
    assert!(!crc.ok);
    assert!(crc.value.contains("expected 0x8776"), "{}", crc.value);
    assert!(d.summary.contains("CRC error"));
}

#[test]
fn rtu_other_function_codes() {
    // Read coils request + response.
    let d = dec("modbus-rtu", &hex("11 01 00 13 00 25 0E 84"));
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "Quantity").value, "37");
    let d = dec("modbus-rtu", &hex("11 01 05 CD 6B B2 0E 1B 45 E6"));
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "Bits 0-7").value, "1 0 1 1 0 0 1 1");
    // Write single coil / register.
    let d = dec("modbus-rtu", &hex("11 05 00 AC FF 00 4E 8B"));
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "Value").value, "ON (0xFF00)");
    let d = dec("modbus-rtu", &hex("11 06 00 01 00 03 9A 9B"));
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "Value").value, "3 (0x0003)");
    // Write multiple coils request + response.
    let d = dec("modbus-rtu", &hex("11 0F 00 13 00 0A 02 CD 01 BF 0B"));
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "Byte count").value, "2");
    let d = dec("modbus-rtu", &hex("11 0F 00 13 00 0A 26 99"));
    assert!(d.valid, "{d:#?}");
    // Write multiple registers request + response.
    let d = dec("modbus-rtu", &hex("11 10 00 01 00 02 04 00 0A 01 02 C6 F0"));
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "Register[1]").value, "258 (0x0102)");
    let d = dec("modbus-rtu", &hex("11 10 00 01 00 02 12 98"));
    assert!(d.valid, "{d:#?}");
    // Exception.
    let d = dec("modbus-rtu", &hex("01 83 02 C0 F1"));
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "Exception code").value, "0x02 Illegal Data Address");
    assert!(d.summary.contains("Exception"), "{}", d.summary);
}

#[test]
fn rtu_garbage_never_panics() {
    let reg = DecoderRegistry::new();
    for len in 0..40 {
        for seed in 0..64u32 {
            let data: Vec<u8> = (0..len)
                .map(|i| (seed.wrapping_mul(2654435761).wrapping_add(i * 97) >> 3) as u8)
                .collect();
            let mut with_crc = data.clone();
            let c = crc16_modbus(&data);
            with_crc.extend_from_slice(&c.to_le_bytes());
            for id in ["modbus-rtu", "modbus-tcp", "nmea"] {
                for frame in [&data, &with_crc] {
                    let d = reg.decode(id, frame).unwrap();
                    // The registry's unwind guard reports panics with this summary.
                    assert_ne!(
                        d.summary, "internal decoder error",
                        "{id} panicked on {frame:02X?}"
                    );
                }
            }
        }
    }
    assert!(!reg.decode("modbus-rtu", &[]).unwrap().valid);
    assert!(!reg.decode("modbus-rtu", &[1, 3]).unwrap().valid);
}

#[test]
fn modbus_tcp() {
    let d = dec("modbus-tcp", &hex("00 01 00 00 00 06 11 03 00 6B 00 03"));
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "Transaction ID").value, "1 (0x0001)");
    assert_eq!(f(&d, "Unit ID").value, "17");
    assert_eq!(f(&d, "Quantity").value, "3");
    let d = dec(
        "modbus-tcp",
        &hex("00 01 00 00 00 09 11 03 06 02 2B 00 00 00 64"),
    );
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "Register[2]").value, "100 (0x0064)");
    // Bad protocol id and wrong length.
    let d = dec("modbus-tcp", &hex("00 01 00 05 00 06 11 03 00 6B 00 03"));
    assert!(!d.valid);
    assert!(!f(&d, "Protocol ID").ok);
    let d = dec("modbus-tcp", &hex("00 01 00 00 00 20 11 03 00 6B 00 03"));
    assert!(!d.valid);
    assert!(!f(&d, "Length").ok);
}

#[test]
fn nmea_sentences() {
    let d = dec(
        "nmea",
        b"$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47\r\n",
    );
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "Altitude").value, "545.4");
    let d = dec("nmea", b"$GPGLL,4916.45,N,12311.12,W,225444,A,*1D\r\n");
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "Status").value, "A (valid)");
    assert!(d.summary.contains("123.18533°W"), "{}", d.summary);
}

fn sensor_spec() -> CustomDecoderSpec {
    serde_json::from_value(json!({
        "id": "test-sensor",
        "name": "Test sensor",
        "description": "header, temperature, humidity, status, CRC",
        "fields": [
            { "name": "header", "type": "const", "expect": "AA 55" },
            { "name": "temp", "type": "i16be", "scale": 0.1, "unit": "°C" },
            { "name": "humidity", "type": "u8", "unit": "%" },
            { "name": "status", "type": "u8", "enum": { "0": "OK", "1": "Warming up" } },
            { "name": "crc", "type": "checksum", "checksum": "crc16Modbus" }
        ]
    }))
    .unwrap()
}

#[test]
fn custom_decoder_with_checksum() {
    let mut reg = DecoderRegistry::new();
    reg.register_custom(sensor_spec(), "test-plugin").unwrap();
    let info = reg
        .list()
        .into_iter()
        .find(|d| d.id == "test-sensor")
        .unwrap();
    assert_eq!(info.source, "test-plugin");

    let mut frame = vec![0xAA, 0x55, 0x00, 0xFD, 45, 1];
    let crc = crc16_modbus(&frame);
    frame.extend_from_slice(&crc.to_le_bytes());
    let d = reg.decode("test-sensor", &frame).unwrap();
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "temp").value, "25.3 °C");
    assert_eq!(f(&d, "humidity").value, "45 %");
    assert_eq!(f(&d, "status").value, "Warming up (1)");
    assert!(f(&d, "crc").ok);
    assert!(
        d.summary.starts_with("Test sensor: temp=25.3 °C"),
        "{}",
        d.summary
    );

    // Corrupt one byte → checksum fails.
    frame[4] = 46;
    let d = reg.decode("test-sensor", &frame).unwrap();
    assert!(!d.valid);
    assert!(!f(&d, "crc").ok);

    // Truncated frames never panic and are invalid.
    for n in 0..frame.len() {
        assert!(!reg.decode("test-sensor", &frame[..n]).unwrap().valid);
    }
}

#[test]
fn custom_decoder_rest_payload_before_crc() {
    let mut reg = DecoderRegistry::new();
    let spec: CustomDecoderSpec = serde_json::from_value(json!({
        "id": "packet", "name": "Packet",
        "fields": [
            { "name": "sync", "type": "u8", "expect": 2 },
            { "name": "payload", "type": "ascii" },
            { "name": "xor", "type": "checksum", "checksum": "xor8", "from": 1 }
        ]
    }))
    .unwrap();
    reg.register_custom(spec, "p").unwrap();
    let body = b"HELLO";
    let mut frame = vec![2u8];
    frame.extend_from_slice(body);
    frame.push(body.iter().fold(0, |a, b| a ^ b));
    let d = reg.decode("packet", &frame).unwrap();
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "payload").value, "HELLO");
}

/// The "length-prefixed packet" example from docs/plugins.md.
#[test]
fn docs_length_prefixed_example() {
    let mut reg = DecoderRegistry::new();
    let spec: CustomDecoderSpec = serde_json::from_value(json!({
        "id": "lp-packet",
        "name": "Length-prefixed packet",
        "fields": [
            { "name": "stx", "type": "u8", "expect": 2 },
            { "name": "len", "type": "u8" },
            { "name": "cmd", "type": "u8", "enum": { "0x10": "Read", "0x11": "Write" } },
            { "name": "payload", "type": "bytes", "len": "len" },
            { "name": "label", "type": "ascii", "until": ";" },
            { "name": "xor", "type": "checksum", "checksum": "xor8", "from": 1 }
        ]
    }))
    .unwrap();
    reg.register_custom(spec, "docs").unwrap();
    let mut frame = vec![0x02, 0x02, 0x11, 0xBE, 0xEF];
    frame.extend_from_slice(b"pump;");
    frame.push(frame[1..].iter().fold(0, |a, b| a ^ b));
    let d = reg.decode("lp-packet", &frame).unwrap();
    assert!(d.valid, "{d:#?}");
    assert_eq!(f(&d, "cmd").value, "Write (17)");
    assert_eq!(f(&d, "payload").value, "BE EF");
    assert_eq!(f(&d, "label").value, "pump");
}
