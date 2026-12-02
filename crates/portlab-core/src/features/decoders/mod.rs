//! Protocol decoders. Built-in: "modbus-rtu", "modbus-tcp", "nmea". Custom decoders
//! come from plugin JSON specs (see `custom.rs`, documented in docs/plugins.md).
//!
//! Every decoder is total: any byte slice (empty, truncated, garbage) produces a
//! [`Decoded`] value, never a panic. Problems are reported with `valid = false`
//! and per-field `ok = false`.

pub mod custom;
pub mod modbus;
pub mod nmea;

use crate::error::{Error, Result};
use crate::types::{Decoded, DecodedField, DecoderInfo};
use std::sync::Arc;

/// Source tag of the decoders compiled into the binary.
pub const BUILTIN_SOURCE: &str = "builtin";

enum Kind {
    ModbusRtu,
    ModbusTcp,
    Nmea,
    Custom(Arc<custom::CompiledSpec>),
}

struct Entry {
    info: DecoderInfo,
    kind: Kind,
}

/// Registry of all decoders known to the engine (built-ins + plugin decoders).
pub struct DecoderRegistry {
    entries: Vec<Entry>,
}

impl DecoderRegistry {
    /// Registry with the built-in decoders.
    pub fn new() -> Self {
        let builtin = |id: &str, name: &str, description: &str, kind: Kind| Entry {
            info: DecoderInfo {
                id: id.into(),
                name: name.into(),
                description: description.into(),
                source: BUILTIN_SOURCE.into(),
            },
            kind,
        };
        Self {
            entries: vec![
                builtin(
                    modbus::RTU_ID,
                    "Modbus RTU",
                    "Modbus RTU request/response with CRC-16 check (function codes 01-06, 0F, 10, exceptions)",
                    Kind::ModbusRtu,
                ),
                builtin(
                    modbus::TCP_ID,
                    "Modbus TCP",
                    "Modbus TCP: MBAP header (transaction, protocol, length, unit) + PDU",
                    Kind::ModbusTcp,
                ),
                builtin(
                    nmea::ID,
                    "NMEA 0183",
                    "GPS/GNSS sentences ($GPGGA, $GPRMC, GSV, VTG, GLL...) with checksum check",
                    Kind::Nmea,
                ),
            ],
        }
    }

    pub fn list(&self) -> Vec<DecoderInfo> {
        self.entries.iter().map(|e| e.info.clone()).collect()
    }

    /// True if a decoder with this id is registered (built-in or custom).
    pub fn contains(&self, id: &str) -> bool {
        self.entries.iter().any(|e| e.info.id == id)
    }

    /// Unknown id → NotFound. Undecodable data → Ok with valid=false.
    pub fn decode(&self, id: &str, data: &[u8]) -> Result<Decoded> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.info.id == id)
            .ok_or_else(|| Error::not_found(format!("decoder '{id}' not found")))?;
        // Decoders are written to be total; the unwind guard is a last line of
        // defence so a decoder bug can never take the engine down.
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &entry.kind {
            Kind::ModbusRtu => modbus::decode_rtu(data),
            Kind::ModbusTcp => modbus::decode_tcp(data),
            Kind::Nmea => nmea::decode(data),
            Kind::Custom(spec) => spec.decode(data),
        }));
        Ok(run.unwrap_or_else(|_| Decoded {
            decoder: id.to_string(),
            summary: "internal decoder error".into(),
            valid: false,
            fields: Vec::new(),
        }))
    }

    /// Validate and add a JSON-defined decoder. `source` is the plugin id.
    /// Err (InvalidConfig) if the spec is invalid or the id is already taken.
    pub fn register_custom(&mut self, spec: custom::CustomDecoderSpec, source: &str) -> Result<()> {
        let compiled = custom::compile(&spec)?;
        if let Some(existing) = self.entries.iter().find(|e| e.info.id == spec.id) {
            return Err(Error::invalid_config(format!(
                "decoder id '{}' is already used by '{}'",
                spec.id, existing.info.source
            )));
        }
        let source = if source.is_empty() || source == BUILTIN_SOURCE {
            "custom".to_string()
        } else {
            source.to_string()
        };
        self.entries.push(Entry {
            info: DecoderInfo {
                id: spec.id.clone(),
                name: spec.name.clone(),
                description: spec.description.clone().unwrap_or_default(),
                source,
            },
            kind: Kind::Custom(Arc::new(compiled)),
        });
        Ok(())
    }

    /// Remove all decoders whose source is not "builtin".
    pub fn clear_custom(&mut self) {
        self.entries.retain(|e| e.info.source == BUILTIN_SOURCE);
    }
}

impl Default for DecoderRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// ───────────────────────────── shared helpers ─────────────────────────────

/// Builds a [`DecodedField`]; `start..end` is the byte range inside the frame.
pub(crate) fn field(
    name: impl Into<String>,
    value: impl Into<String>,
    start: usize,
    end: usize,
    ok: bool,
) -> DecodedField {
    DecodedField {
        name: name.into(),
        value: value.into(),
        start,
        end,
        ok,
    }
}

/// "01 03 0A FF" (uppercase, space separated), truncated after `max` bytes with "…".
pub(crate) fn hex_str(bytes: &[u8], max: usize) -> String {
    let mut s = String::with_capacity(bytes.len().min(max) * 3);
    for (i, b) in bytes.iter().take(max).enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(&format!("{b:02X}"));
    }
    if bytes.len() > max {
        s.push_str(" …");
    }
    s
}

/// Lossy UTF-8 with control characters escaped (\r, \n, \t, \xNN).
pub(crate) fn printable(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7F => {
                out.push_str(&format!("\\x{:02X}", c as u32))
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn builtins_listed() {
        let r = DecoderRegistry::new();
        let ids: Vec<_> = r.list().into_iter().map(|d| d.id).collect();
        assert_eq!(ids, vec!["modbus-rtu", "modbus-tcp", "nmea"]);
        assert!(r.list().iter().all(|d| d.source == "builtin"));
    }

    #[test]
    fn unknown_decoder_is_not_found() {
        let r = DecoderRegistry::new();
        let err = r.decode("nope", b"x").unwrap_err();
        assert_eq!(err.code, crate::types::ErrorCode::NotFound);
    }

    #[test]
    fn register_and_clear_custom() {
        let mut r = DecoderRegistry::new();
        let spec: custom::CustomDecoderSpec = serde_json::from_value(json!({
            "id": "t1", "name": "T1", "fields": [{ "name": "a", "type": "u8" }]
        }))
        .unwrap();
        r.register_custom(spec.clone(), "plug").unwrap();
        assert!(r.contains("t1"));
        assert_eq!(r.list().last().unwrap().source, "plug");
        // duplicate id
        assert!(r.register_custom(spec, "other").is_err());
        // cannot shadow a built-in
        let builtin: custom::CustomDecoderSpec = serde_json::from_value(json!({
            "id": "nmea", "name": "x", "fields": [{ "name": "a", "type": "u8" }]
        }))
        .unwrap();
        assert!(r.register_custom(builtin, "plug").is_err());
        r.clear_custom();
        assert!(!r.contains("t1"));
        assert_eq!(r.list().len(), 3);
    }

    #[test]
    fn helpers() {
        assert_eq!(hex_str(&[1, 0xab], 8), "01 AB");
        assert_eq!(hex_str(&[1, 2, 3], 2), "01 02 …");
        assert_eq!(printable(b"A\r\n\x01"), "A\\r\\n\\x01");
    }
}
