//! JSON-defined decoders (shipped by plugins). Full reference: docs/plugins.md.
//!
//! A spec is a list of fields read in order from the start of the frame:
//!
//! | type | size | notes |
//! |------|------|-------|
//! | `u8` `i8` | 1 | |
//! | `u16le` `u16be` `i16le` `i16be` | 2 | |
//! | `u32le` `u32be` `i32le` `i32be` | 4 | |
//! | `f32le` `f32be` | 4 | IEEE-754 float |
//! | `bytes` | `len` | hex dump |
//! | `ascii` | `len` or `until` | text |
//! | `checksum` | by kind | verified over `[from, to)` (default `[0, field start)`) |
//! | `const` | len of `expect` | fixed bytes, e.g. a sync header |
//!
//! `len` is a number, the name of an earlier integer field (length byte), or
//! `"rest"`; when omitted for `bytes`/`ascii` the field takes everything up to
//! the fixed-size fields that follow it (e.g. a trailing CRC).
//!
//! Options: `expect` (integer, number, text or hex), `scale`, `offset`, `decimals`,
//! `unit`, `enum` ({"1": "On", "0x02": "Off"}).

use super::{field, hex_str, printable};
use crate::error::{Error, Result};
use crate::types::{Checksum, Decoded, DecodedField, MAX_FRAME_LEN};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// JSON-defined frame layout, e.g.
/// { "id": "my-sensor", "name": "My sensor", "fields": [
///     { "name": "header", "type": "u8", "expect": 170 },
///     { "name": "temp", "type": "i16be", "scale": 0.1, "unit": "°C" },
///     { "name": "crc", "type": "checksum", "checksum": "crc16Modbus" } ] }
/// The features agent defines the full field-type list and documents it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomDecoderSpec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub fields: Vec<serde_json::Value>,
}

/// Limits that keep a hostile/buggy spec cheap to evaluate.
const MAX_FIELDS: usize = 256;
const MAX_ID_LEN: usize = 64;
const MAX_CONST_LEN: usize = 4096;
/// Fields shown in the one-line summary.
const SUMMARY_FIELDS: usize = 6;
/// Bytes shown for `bytes` fields.
const HEX_PREVIEW: usize = 64;

// ───────────────────────────── raw JSON shape ─────────────────────────────

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum LenRaw {
    Num(u64),
    Text(String),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum UntilRaw {
    Num(u64),
    Text(String),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FieldRaw {
    name: String,
    #[serde(rename = "type")]
    ty: String,
    #[serde(default)]
    len: Option<LenRaw>,
    #[serde(default)]
    until: Option<UntilRaw>,
    #[serde(default)]
    expect: Option<serde_json::Value>,
    #[serde(default)]
    scale: Option<f64>,
    #[serde(default)]
    offset: Option<f64>,
    #[serde(default)]
    decimals: Option<u8>,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default, rename = "enum")]
    enum_map: Option<BTreeMap<String, String>>,
    #[serde(default)]
    checksum: Option<Checksum>,
    #[serde(default)]
    from: Option<usize>,
    #[serde(default)]
    to: Option<usize>,
}

// ───────────────────────────── compiled form ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ty {
    Int { size: usize, signed: bool, le: bool },
    F32 { le: bool },
    Bytes,
    Ascii,
    Checksum(Checksum),
    Const,
}

#[derive(Debug, Clone, PartialEq)]
enum Len {
    Fixed(usize),
    /// Index of an earlier integer field holding the length.
    FromField(usize),
    /// Up to the fixed-size tail (or the end of the frame).
    Rest,
    /// Up to (not including) this terminator byte, which is consumed.
    Until(u8),
}

#[derive(Debug, Clone, PartialEq)]
enum Expect {
    Int(i64),
    Float(f64),
    Bytes(Vec<u8>),
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
struct CField {
    name: String,
    ty: Ty,
    len: Len,
    expect: Option<Expect>,
    scale: Option<f64>,
    offset: Option<f64>,
    decimals: Option<u8>,
    unit: Option<String>,
    /// (numeric key, text key, label)
    enum_map: Vec<(Option<i64>, String, String)>,
    from: Option<usize>,
    to: Option<usize>,
    /// Sum of the static sizes of all following fields, if they are all fixed.
    tail: Option<usize>,
}

/// A validated spec, ready to decode frames.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledSpec {
    id: String,
    name: String,
    fields: Vec<CField>,
}

fn checksum_size(k: Checksum) -> usize {
    match k {
        Checksum::None => 0,
        Checksum::Crc16Modbus | Checksum::Crc16Ccitt => 2,
        Checksum::Crc32 => 4,
        Checksum::Xor8 | Checksum::Sum8 | Checksum::Lrc => 1,
    }
}

fn parse_ty(s: &str) -> Option<Ty> {
    let int = |size, signed, le| Some(Ty::Int { size, signed, le });
    match s {
        "u8" => int(1, false, true),
        "i8" => int(1, true, true),
        "u16le" => int(2, false, true),
        "u16be" => int(2, false, false),
        "i16le" => int(2, true, true),
        "i16be" => int(2, true, false),
        "u32le" => int(4, false, true),
        "u32be" => int(4, false, false),
        "i32le" => int(4, true, true),
        "i32be" => int(4, true, false),
        "f32le" => Some(Ty::F32 { le: true }),
        "f32be" => Some(Ty::F32 { le: false }),
        "bytes" => Some(Ty::Bytes),
        "ascii" => Some(Ty::Ascii),
        "checksum" => Some(Ty::Checksum(Checksum::None)),
        "const" => Some(Ty::Const),
        _ => None,
    }
}

fn int_range(size: usize, signed: bool) -> (i64, i64) {
    let bits = size as u32 * 8;
    if signed {
        (-(1i64 << (bits - 1)), (1i64 << (bits - 1)) - 1)
    } else {
        (0, (1i64 << bits) - 1)
    }
}

/// Integer from JSON: number or "0x.."/decimal string.
fn parse_int_key(s: &str) -> Option<i64> {
    let t = s.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else {
        t.parse::<i64>().ok()?
    };
    Some(if neg { -v } else { v })
}

/// "AA 55", "aa55", "0xAA,0x55" → bytes.
fn parse_hex_lenient(s: &str) -> Option<Vec<u8>> {
    let mut digits = String::new();
    for tok in s.split(|c: char| c.is_whitespace() || c == ',') {
        let t = tok
            .strip_prefix("0x")
            .or_else(|| tok.strip_prefix("0X"))
            .unwrap_or(tok);
        if !t.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        digits.push_str(t);
    }
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&digits[i..i + 2], 16).ok())
        .collect()
}

/// Hex string or array of 0..=255 numbers → bytes.
fn json_bytes(v: &serde_json::Value) -> Option<Vec<u8>> {
    match v {
        serde_json::Value::String(s) => parse_hex_lenient(s),
        serde_json::Value::Array(a) => a
            .iter()
            .map(|x| x.as_u64().filter(|n| *n <= 255).map(|n| n as u8))
            .collect(),
        _ => None,
    }
}

fn bad(spec: &str, i: usize, name: &str, msg: impl std::fmt::Display) -> Error {
    if name.is_empty() {
        Error::invalid_config(format!("decoder '{spec}': field #{}: {msg}", i + 1))
    } else {
        Error::invalid_config(format!(
            "decoder '{spec}': field #{} '{name}': {msg}",
            i + 1
        ))
    }
}

/// Validate a spec and build its compiled form.
pub fn compile(spec: &CustomDecoderSpec) -> Result<CompiledSpec> {
    let id = spec.id.trim();
    if id.is_empty() || id.len() > MAX_ID_LEN {
        return Err(Error::invalid_config(format!(
            "decoder id must be 1-{MAX_ID_LEN} characters"
        )));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        || id != spec.id
    {
        return Err(Error::invalid_config(format!(
            "decoder id '{}' may only contain letters, digits, '-', '_' and '.'",
            spec.id
        )));
    }
    if spec.name.trim().is_empty() {
        return Err(Error::invalid_config(format!(
            "decoder '{id}': name is empty"
        )));
    }
    if spec.fields.is_empty() || spec.fields.len() > MAX_FIELDS {
        return Err(Error::invalid_config(format!(
            "decoder '{id}': needs 1-{MAX_FIELDS} fields"
        )));
    }

    let mut fields: Vec<CField> = Vec::with_capacity(spec.fields.len());
    for (i, v) in spec.fields.iter().enumerate() {
        let hint = v.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let raw: FieldRaw = serde_json::from_value(v.clone()).map_err(|e| bad(id, i, hint, e))?;
        let name = raw.name.trim().to_string();
        let err = |m: &str| bad(id, i, &name, m);
        if name.is_empty() {
            return Err(err("name is empty"));
        }
        if fields.iter().any(|f| f.name == name) {
            return Err(err("duplicate field name"));
        }
        let mut ty = parse_ty(&raw.ty).ok_or_else(|| {
            err(&format!(
                "unknown type '{}' (expected u8, i8, u16le, u16be, i16le, i16be, u32le, u32be, \
                 i32le, i32be, f32le, f32be, bytes, ascii, checksum or const)",
                raw.ty
            ))
        })?;
        let is_num = matches!(ty, Ty::Int { .. } | Ty::F32 { .. });
        let is_var = matches!(ty, Ty::Bytes | Ty::Ascii);

        if !is_var && (raw.len.is_some() || raw.until.is_some()) {
            return Err(err(
                "'len'/'until' are only allowed on bytes and ascii fields",
            ));
        }
        if !is_num && (raw.scale.is_some() || raw.offset.is_some() || raw.decimals.is_some()) {
            return Err(err(
                "'scale', 'offset' and 'decimals' are only allowed on numeric fields",
            ));
        }
        if !matches!(ty, Ty::Checksum(_))
            && (raw.checksum.is_some() || raw.from.is_some() || raw.to.is_some())
        {
            return Err(err(
                "'checksum', 'from' and 'to' are only allowed on checksum fields",
            ));
        }
        if raw.enum_map.is_some() && !matches!(ty, Ty::Int { .. } | Ty::Ascii) {
            return Err(err("'enum' is only allowed on integer and ascii fields"));
        }
        for (k, v) in [("scale", raw.scale), ("offset", raw.offset)] {
            if let Some(x) = v {
                if !x.is_finite() {
                    return Err(err(&format!("'{k}' must be a finite number")));
                }
            }
        }
        if raw.decimals.is_some_and(|d| d > 12) {
            return Err(err("'decimals' must be 0-12"));
        }
        if raw.unit.as_ref().is_some_and(|u| u.chars().count() > 32) {
            return Err(err("'unit' is too long (max 32 characters)"));
        }

        // Length.
        let len = match (raw.len, raw.until) {
            (Some(_), Some(_)) => return Err(err("use either 'len' or 'until', not both")),
            (Some(LenRaw::Num(n)), None) => {
                if n == 0 || n as usize > MAX_FRAME_LEN {
                    return Err(err(&format!("'len' must be 1-{MAX_FRAME_LEN}")));
                }
                Len::Fixed(n as usize)
            }
            (Some(LenRaw::Text(t)), None) if t == "rest" => Len::Rest,
            (Some(LenRaw::Text(t)), None) => {
                let idx = fields
                    .iter()
                    .position(|f| f.name == t)
                    .ok_or_else(|| err(&format!("'len' refers to unknown earlier field '{t}'")))?;
                if !matches!(fields[idx].ty, Ty::Int { .. }) {
                    return Err(err(&format!("'len' field '{t}' is not an integer field")));
                }
                Len::FromField(idx)
            }
            (None, Some(UntilRaw::Num(n))) => {
                if n > 255 {
                    return Err(err("'until' must be a byte (0-255)"));
                }
                Len::Until(n as u8)
            }
            (None, Some(UntilRaw::Text(t))) => {
                let b = t.as_bytes();
                let byte = match b {
                    [c] => *c,
                    _ if t == "\\n" => b'\n',
                    _ if t == "\\r" => b'\r',
                    _ if t == "\\0" => 0,
                    _ => {
                        return Err(err(
                            "'until' must be a byte value or a single ASCII character",
                        ))
                    }
                };
                Len::Until(byte)
            }
            (None, None) if is_var => Len::Rest,
            (None, None) => Len::Fixed(0),
        };

        // Checksum kind.
        if let Ty::Checksum(_) = ty {
            let kind = raw.checksum.unwrap_or(Checksum::None);
            if kind == Checksum::None {
                return Err(err(
                    "checksum field needs 'checksum': crc16Modbus, crc16Ccitt, crc32, xor8, sum8 or lrc",
                ));
            }
            if let (Some(f), Some(t)) = (raw.from, raw.to) {
                if f > t {
                    return Err(err("'from' must be <= 'to'"));
                }
            }
            ty = Ty::Checksum(kind);
        }

        // Expected value.
        let expect = match (&raw.expect, ty) {
            (None, Ty::Const) => {
                return Err(err("const field needs 'expect' (hex string or byte array)"))
            }
            (None, _) => None,
            (Some(_), Ty::Checksum(_)) => {
                return Err(err("'expect' is not allowed on checksum fields"))
            }
            (Some(v), Ty::Int { size, signed, .. }) => {
                let n = v
                    .as_i64()
                    .or_else(|| v.as_str().and_then(parse_int_key))
                    .ok_or_else(|| err("'expect' must be an integer"))?;
                let (lo, hi) = int_range(size, signed);
                if n < lo || n > hi {
                    return Err(err(&format!("'expect' {n} is out of range for {}", raw.ty)));
                }
                Some(Expect::Int(n))
            }
            (Some(v), Ty::F32 { .. }) => Some(Expect::Float(
                v.as_f64().ok_or_else(|| err("'expect' must be a number"))?,
            )),
            (Some(v), Ty::Ascii) => Some(Expect::Text(
                v.as_str()
                    .ok_or_else(|| err("'expect' must be a string"))?
                    .to_string(),
            )),
            (Some(v), Ty::Bytes | Ty::Const) => {
                let b = json_bytes(v).ok_or_else(|| {
                    err("'expect' must be a hex string (\"AA 55\") or a byte array")
                })?;
                if b.is_empty() || b.len() > MAX_CONST_LEN {
                    return Err(err(&format!("'expect' must have 1-{MAX_CONST_LEN} bytes")));
                }
                Some(Expect::Bytes(b))
            }
        };
        let len = match (&ty, &expect) {
            (Ty::Const, Some(Expect::Bytes(b))) => Len::Fixed(b.len()),
            _ => len,
        };

        // Enum labels.
        let mut enum_map = Vec::new();
        if let Some(map) = raw.enum_map {
            for (k, label) in map {
                let num = parse_int_key(&k);
                if matches!(ty, Ty::Int { .. }) && num.is_none() {
                    return Err(err(&format!("enum key '{k}' is not an integer")));
                }
                enum_map.push((num, k, label));
            }
        }

        fields.push(CField {
            name,
            ty,
            len,
            expect,
            scale: raw.scale,
            offset: raw.offset,
            decimals: raw.decimals,
            unit: raw.unit.filter(|u| !u.is_empty()),
            enum_map,
            from: raw.from,
            to: raw.to,
            tail: None,
        });
    }

    // Fixed tail sizes (right to left).
    let mut acc: Option<usize> = Some(0);
    for i in (0..fields.len()).rev() {
        fields[i].tail = acc;
        acc = match (acc, static_size(&fields[i])) {
            (Some(a), Some(s)) => Some(a + s),
            _ => None,
        };
    }
    for (i, f) in fields.iter().enumerate() {
        if f.len == Len::Rest && f.tail.is_none() {
            return Err(bad(
                id,
                i,
                &f.name,
                "has no 'len' but is followed by variable-length fields; give it a 'len' or 'until'",
            ));
        }
    }

    Ok(CompiledSpec {
        id: id.to_string(),
        name: spec.name.trim().to_string(),
        fields,
    })
}

fn static_size(f: &CField) -> Option<usize> {
    match f.ty {
        Ty::Int { size, .. } => Some(size),
        Ty::F32 { .. } => Some(4),
        Ty::Checksum(k) => Some(checksum_size(k)),
        Ty::Const | Ty::Bytes | Ty::Ascii => match f.len {
            Len::Fixed(n) => Some(n),
            _ => None,
        },
    }
}

// ───────────────────────────── decoding ─────────────────────────────

/// "25.3", "1013", "0.000123" — trims trailing zeros unless `decimals` is set.
fn fmt_num(v: f64, decimals: Option<u8>) -> String {
    if !v.is_finite() {
        return v.to_string();
    }
    if let Some(d) = decimals {
        return format!("{v:.*}", d as usize);
    }
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{v:.0}");
    }
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "0" || s == "-0" {
        // Very small values: fall back to the shortest exact representation.
        v.to_string()
    } else {
        s.to_string()
    }
}

fn read_int(b: &[u8], size: usize, signed: bool, le: bool) -> i64 {
    let mut buf = [0u8; 8];
    if le {
        buf[..size].copy_from_slice(&b[..size]);
    } else {
        for i in 0..size {
            buf[i] = b[size - 1 - i];
        }
    }
    let u = u64::from_le_bytes(buf);
    if signed {
        let shift = 64 - size as u32 * 8;
        ((u << shift) as i64) >> shift
    } else {
        u as i64
    }
}

impl CompiledSpec {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Decode one frame. Never panics; short or malformed data → `valid = false`.
    pub fn decode(&self, data: &[u8]) -> Decoded {
        let mut out: Vec<DecodedField> = Vec::with_capacity(self.fields.len());
        let mut ints: Vec<Option<i64>> = vec![None; self.fields.len()];
        let mut summary: Vec<String> = Vec::new();
        let mut problems: Vec<String> = Vec::new();
        let mut pos = 0usize;
        let n = data.len();

        for (i, f) in self.fields.iter().enumerate() {
            let avail = n - pos;
            // Determine the byte span of this field.
            let (size, consumed) = match f.ty {
                Ty::Int { size, .. } => (size, size),
                Ty::F32 { .. } => (4, 4),
                Ty::Checksum(k) => (checksum_size(k), checksum_size(k)),
                Ty::Const | Ty::Bytes | Ty::Ascii => match f.len {
                    Len::Fixed(l) => (l, l),
                    Len::FromField(j) => match ints[j] {
                        Some(l) if l >= 0 && l as usize <= MAX_FRAME_LEN => {
                            (l as usize, l as usize)
                        }
                        Some(l) => {
                            out.push(field(
                                &f.name,
                                format!("invalid length {l}"),
                                pos,
                                pos,
                                false,
                            ));
                            problems.push(format!("{}: bad length", f.name));
                            break;
                        }
                        None => (usize::MAX, usize::MAX),
                    },
                    Len::Rest => {
                        let tail = f.tail.unwrap_or(0);
                        let l = avail.saturating_sub(tail);
                        (l, l)
                    }
                    Len::Until(t) => match data[pos..].iter().position(|&b| b == t) {
                        Some(k) => (k, k + 1),
                        None => {
                            out.push(field(
                                &f.name,
                                format!(
                                    "{} (terminator 0x{t:02X} not found)",
                                    printable(&data[pos..])
                                ),
                                pos,
                                n,
                                false,
                            ));
                            problems.push(format!("{}: no terminator", f.name));
                            pos = n;
                            continue;
                        }
                    },
                },
            };
            if consumed > avail {
                out.push(field(
                    &f.name,
                    format!(
                        "missing (needs {} byte(s), {} left)",
                        if size == usize::MAX { 0 } else { size },
                        avail
                    ),
                    pos,
                    n,
                    false,
                ));
                problems.push("frame too short".into());
                pos = n;
                break;
            }
            let bytes = &data[pos..pos + size];
            let (start, end) = (pos, pos + size);
            pos += consumed;

            let (value, ok, show) = match f.ty {
                Ty::Int { size, signed, le } => {
                    let v = read_int(bytes, size, signed, le);
                    ints[i] = Some(v);
                    let label = f
                        .enum_map
                        .iter()
                        .find(|(k, _, _)| *k == Some(v))
                        .map(|e| &e.2);
                    let mut text = match label {
                        Some(l) => format!("{l} ({v})"),
                        None => self.fmt_scaled(f, v as f64, true, v),
                    };
                    let ok = match &f.expect {
                        Some(Expect::Int(e)) if *e != v => {
                            text.push_str(&format!(" ✗ expected {e}"));
                            false
                        }
                        _ => true,
                    };
                    (text, ok, true)
                }
                Ty::F32 { le } => {
                    let arr = [bytes[0], bytes[1], bytes[2], bytes[3]];
                    let v = if le {
                        f32::from_le_bytes(arr)
                    } else {
                        f32::from_be_bytes(arr)
                    } as f64;
                    let mut text = self.fmt_scaled(f, v, false, 0);
                    let ok = match &f.expect {
                        Some(Expect::Float(e))
                            if (*e - v).abs() > f64::EPSILON * e.abs().max(1.0) =>
                        {
                            text.push_str(&format!(" ✗ expected {e}"));
                            false
                        }
                        _ => true,
                    };
                    (text, ok, true)
                }
                Ty::Bytes => {
                    let mut text = hex_str(bytes, HEX_PREVIEW);
                    if text.is_empty() {
                        text = "—".into();
                    }
                    let ok = match &f.expect {
                        Some(Expect::Bytes(e)) if e.as_slice() != bytes => {
                            text.push_str(&format!(" ✗ expected {}", hex_str(e, HEX_PREVIEW)));
                            false
                        }
                        _ => true,
                    };
                    (text, ok, true)
                }
                Ty::Ascii => {
                    let raw = String::from_utf8_lossy(bytes);
                    let label = f.enum_map.iter().find(|(_, k, _)| *k == raw).map(|e| &e.2);
                    let mut text = match label {
                        Some(l) => format!("{l} ({})", printable(bytes)),
                        None => printable(bytes),
                    };
                    let ok = match &f.expect {
                        Some(Expect::Text(e)) if *e != raw => {
                            text.push_str(&format!(" ✗ expected \"{e}\""));
                            false
                        }
                        _ => true,
                    };
                    (text, ok, true)
                }
                Ty::Const => {
                    let mut text = hex_str(bytes, HEX_PREVIEW);
                    let ok = match &f.expect {
                        Some(Expect::Bytes(e)) if e.as_slice() != bytes => {
                            text.push_str(&format!(" ✗ expected {}", hex_str(e, HEX_PREVIEW)));
                            false
                        }
                        _ => true,
                    };
                    (text, ok, false)
                }
                Ty::Checksum(kind) => {
                    let from = f.from.unwrap_or(0);
                    let to = f.to.unwrap_or(start);
                    if from > to || to > n {
                        (
                            format!("{} ✗ range [{from}, {to}) outside frame", hex_str(bytes, 8)),
                            false,
                            false,
                        )
                    } else {
                        let expected = crate::pipeline::checksum::compute(kind, &data[from..to]);
                        if expected.as_slice() == bytes {
                            (format!("{} ✓", hex_str(bytes, 8)), true, false)
                        } else {
                            (
                                format!(
                                    "{} ✗ expected {}",
                                    hex_str(bytes, 8),
                                    hex_str(&expected, 8)
                                ),
                                false,
                                false,
                            )
                        }
                    }
                }
            };
            if !ok {
                problems.push(format!("{} mismatch", f.name));
            }
            if show && summary.len() < SUMMARY_FIELDS {
                summary.push(format!("{}={}", f.name, value));
            }
            out.push(field(&f.name, value, start, end, ok));
        }

        if pos < n {
            out.push(field(
                "(extra)",
                hex_str(&data[pos..], HEX_PREVIEW),
                pos,
                n,
                false,
            ));
            problems.push(format!("{} extra byte(s)", n - pos));
        }

        let valid = problems.is_empty();
        let mut s = format!("{}: {}", self.name, summary.join(", "));
        if !valid {
            s.push_str(" — ");
            s.push_str(&problems.join(", "));
        }
        Decoded {
            decoder: self.id.clone(),
            summary: s,
            valid,
            fields: out,
        }
    }

    /// Apply scale/offset/unit. `raw_int` adds "(0xHEX)" for plain integers.
    fn fmt_scaled(&self, f: &CField, v: f64, is_int: bool, raw_int: i64) -> String {
        let scaled = f.scale.is_some() || f.offset.is_some();
        let x = v * f.scale.unwrap_or(1.0) + f.offset.unwrap_or(0.0);
        let mut s = fmt_num(x, f.decimals);
        if is_int && !scaled && f.unit.is_none() && f.decimals.is_none() {
            let hex = if raw_int < 0 {
                format!("-0x{:X}", raw_int.unsigned_abs())
            } else {
                format!("0x{raw_int:X}")
            };
            s = format!("{raw_int} ({hex})");
        }
        if let Some(u) = &f.unit {
            s.push(' ');
            s.push_str(u);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spec(fields: serde_json::Value) -> CustomDecoderSpec {
        serde_json::from_value(json!({ "id": "t", "name": "Test", "fields": fields })).unwrap()
    }

    fn val<'a>(d: &'a Decoded, name: &str) -> &'a DecodedField {
        d.fields.iter().find(|f| f.name == name).unwrap()
    }

    #[test]
    fn numeric_types_and_options() {
        let c = compile(&spec(json!([
            { "name": "hdr", "type": "u8", "expect": "0xAA" },
            { "name": "temp", "type": "i16be", "scale": 0.1, "unit": "°C" },
            { "name": "mode", "type": "u8", "enum": { "1": "On", "0x02": "Off" } },
            { "name": "n", "type": "u32le" },
            { "name": "neg", "type": "i8" },
            { "name": "f", "type": "f32be", "decimals": 2 }
        ])))
        .unwrap();
        let mut frame = vec![0xAA, 0xFF, 0x06, 0x02, 0x01, 0x00, 0x00, 0x00, 0xFE];
        frame.extend_from_slice(&1.5f32.to_be_bytes());
        let d = c.decode(&frame);
        assert!(d.valid, "{d:?}");
        assert_eq!(val(&d, "hdr").value, "170 (0xAA)");
        assert_eq!(val(&d, "temp").value, "-25 °C");
        assert_eq!(val(&d, "mode").value, "Off (2)");
        assert_eq!(val(&d, "n").value, "1 (0x1)");
        assert_eq!(val(&d, "neg").value, "-2 (-0x2)");
        assert_eq!(val(&d, "f").value, "1.50");
        assert_eq!((val(&d, "temp").start, val(&d, "temp").end), (1, 3));
    }

    #[test]
    fn expect_mismatch_and_short_data() {
        let c = compile(&spec(json!([
            { "name": "hdr", "type": "const", "expect": "AA 55" },
            { "name": "v", "type": "u16le" }
        ])))
        .unwrap();
        let d = c.decode(&[0xAA, 0x56, 1, 0]);
        assert!(!d.valid);
        assert!(!val(&d, "hdr").ok);
        assert!(val(&d, "v").ok);
        let d = c.decode(&[0xAA, 0x55, 1]);
        assert!(!d.valid);
        assert!(val(&d, "v").value.starts_with("missing"));
        for len in 0..6 {
            let _ = c.decode(&vec![0xAA; len]);
        }
        // extra bytes
        let d = c.decode(&[0xAA, 0x55, 1, 0, 9]);
        assert!(!d.valid);
        assert_eq!(d.fields.last().unwrap().name, "(extra)");
    }

    #[test]
    fn variable_lengths() {
        let c = compile(&spec(json!([
            { "name": "len", "type": "u8" },
            { "name": "payload", "type": "bytes", "len": "len" },
            { "name": "label", "type": "ascii", "until": "\\n" },
            { "name": "rest", "type": "ascii" },
            { "name": "end", "type": "u8" }
        ])))
        .unwrap();
        let d = c.decode(b"\x02\x01\x02hello\nworld!\xFF");
        assert!(d.valid, "{d:?}");
        assert_eq!(val(&d, "payload").value, "01 02");
        assert_eq!(val(&d, "label").value, "hello");
        assert_eq!(val(&d, "rest").value, "world!");
        assert_eq!(val(&d, "end").value, "255 (0xFF)");
        // length byte larger than frame
        let d = c.decode(b"\x09\x01");
        assert!(!d.valid);
        // no terminator
        let d = c.decode(b"\x00abc");
        assert!(!d.valid);
    }

    #[test]
    fn invalid_specs() {
        let cases = [
            json!([]),
            json!([{ "name": "a", "type": "u9" }]),
            json!([{ "name": "a", "type": "u8", "scal": 1 }]),
            json!([{ "name": "a", "type": "u8", "len": 3 }]),
            json!([{ "name": "a", "type": "u8", "expect": 300 }]),
            json!([{ "name": "a", "type": "const" }]),
            json!([{ "name": "a", "type": "checksum" }]),
            json!([{ "name": "a", "type": "bytes", "len": "nope" }]),
            json!([{ "name": "a", "type": "u8" }, { "name": "a", "type": "u8" }]),
            json!([{ "name": "a", "type": "bytes" }, { "name": "b", "type": "ascii", "until": 10 }]),
            json!([{ "name": "a", "type": "u8", "enum": { "x": "y" } }]),
            json!([{ "name": "", "type": "u8" }]),
            json!([{ "name": "a", "type": "checksum", "checksum": "crc32", "from": 4, "to": 2 }]),
            json!(["oops"]),
        ];
        for f in cases {
            assert!(compile(&spec(f.clone())).is_err(), "should reject {f}");
        }
        let bad_id: CustomDecoderSpec = serde_json::from_value(
            json!({ "id": "a b", "name": "x", "fields": [{ "name": "a", "type": "u8" }] }),
        )
        .unwrap();
        assert!(compile(&bad_id).is_err());
    }

    #[test]
    fn number_format() {
        assert_eq!(fmt_num(253.0 * 0.1, None), "25.3");
        assert_eq!(fmt_num(3.0, None), "3");
        assert_eq!(fmt_num(1.0, Some(2)), "1.00");
        assert_eq!(fmt_num(0.0000001, None), "0.0000001");
    }
}
