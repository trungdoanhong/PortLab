//! NMEA 0183 sentences ($GPGGA, $GPRMC, ...) with checksum validation.
//!
//! A frame may contain several sentences (e.g. timeout framing); each one is
//! decoded, field names are then prefixed with the sentence type ("GGA.Latitude").
//! Known sentence types get named fields (GGA, RMC, GSV, VTG, GLL); any other
//! sentence falls back to "Field 1", "Field 2", ...

use super::{field, printable};
use crate::types::{Decoded, DecodedField};

pub const ID: &str = "nmea";

/// One comma-separated field with its byte range in the frame.
struct Part<'a> {
    text: &'a str,
    start: usize,
    end: usize,
}

struct Sentence {
    kind: String,
    summary: String,
    valid: bool,
    fields: Vec<DecodedField>,
}

pub fn decode(data: &[u8]) -> Decoded {
    // Split into lines; keep byte offsets.
    let mut sentences = Vec::new();
    let mut pos = 0;
    for line in data.split(|&b| b == b'\n') {
        let start = pos;
        pos += line.len() + 1;
        let trimmed_end = line
            .iter()
            .rposition(|b| !b.is_ascii_whitespace())
            .map(|i| i + 1)
            .unwrap_or(0);
        let lead = line.iter().take_while(|b| b.is_ascii_whitespace()).count();
        if lead >= trimmed_end {
            continue;
        }
        sentences.push(decode_sentence(&line[lead..trimmed_end], start + lead));
    }

    if sentences.is_empty() {
        return Decoded {
            decoder: ID.into(),
            summary: "No NMEA sentence".into(),
            valid: false,
            fields: Vec::new(),
        };
    }
    let multi = sentences.len() > 1;
    let valid = sentences.iter().all(|s| s.valid);
    let summary = sentences
        .iter()
        .map(|s| s.summary.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    let mut fields = Vec::new();
    for s in sentences {
        for mut f in s.fields {
            if multi {
                f.name = format!("{}.{}", s.kind, f.name);
            }
            fields.push(f);
        }
    }
    Decoded {
        decoder: ID.into(),
        summary,
        valid,
        fields,
    }
}

fn decode_sentence(line: &[u8], base: usize) -> Sentence {
    let mut fields = Vec::new();
    let first = line[0];
    if first != b'$' && first != b'!' {
        fields.push(field(
            "Data",
            printable(line),
            base,
            base + line.len(),
            false,
        ));
        return Sentence {
            kind: "?".into(),
            summary: "Not an NMEA sentence".into(),
            valid: false,
            fields,
        };
    }
    // Checksum: "*hh" at the end; XOR of everything between the start char and '*'.
    let star = line.iter().rposition(|&b| b == b'*');
    let body_end = star.unwrap_or(line.len());
    let body = &line[1..body_end];
    let mut valid = true;
    let checksum_field = match star {
        Some(i) => {
            let given = &line[i + 1..];
            let computed = body.iter().fold(0u8, |a, b| a ^ b);
            let parsed = std::str::from_utf8(given)
                .ok()
                .filter(|s| s.len() == 2)
                .and_then(|s| u8::from_str_radix(s, 16).ok());
            let ok = parsed == Some(computed);
            valid &= ok;
            let text = match parsed {
                Some(v) if ok => format!("{v:02X} ✓"),
                Some(v) => format!("{v:02X} ✗ (expected {computed:02X})"),
                None => format!("'{}' ✗ (expected {computed:02X})", printable(given)),
            };
            Some(field("Checksum", text, base + i, base + line.len(), ok))
        }
        None => None,
    };

    let body_str = String::from_utf8_lossy(body);
    let ascii = body.is_ascii();
    // Byte ranges are only exact for ASCII bodies (NMEA is ASCII by definition).
    let mut parts = Vec::new();
    let mut off = base + 1;
    for p in body_str.split(',') {
        let len = if ascii { p.len() } else { 0 };
        parts.push(Part {
            text: p,
            start: off,
            end: off + len,
        });
        off += len + 1;
    }
    if !ascii {
        valid = false;
    }

    let address = parts[0].text;
    let (talker, kind) = split_address(address);
    let addr_ok = !kind.is_empty() && address.chars().all(|c| c.is_ascii_alphanumeric());
    valid &= addr_ok;
    fields.push(field(
        "Sentence",
        format!("{address} ({})", talker_name(talker)),
        parts[0].start,
        parts[0].end,
        addr_ok,
    ));
    let rest = &parts[1..];
    let summary_detail = match kind {
        "GGA" => gga(rest, &mut fields),
        "RMC" => rmc(rest, &mut fields),
        "GSV" => gsv(rest, &mut fields),
        "VTG" => vtg(rest, &mut fields),
        "GLL" => gll(rest, &mut fields),
        _ => {
            for (i, p) in rest.iter().enumerate() {
                fields.push(part_field(&format!("Field {}", i + 1), p, show(p.text)));
            }
            format!("{} field(s)", rest.len())
        }
    };
    match checksum_field {
        Some(f) => fields.push(f),
        None => fields.push(field(
            "Checksum",
            "none",
            base + line.len(),
            base + line.len(),
            true,
        )),
    }
    let mut summary = format!("{address} {summary_detail}").trim_end().to_string();
    if !valid {
        summary.push_str(" — invalid");
    }
    Sentence {
        kind: if kind.is_empty() {
            address.to_string()
        } else {
            kind.to_string()
        },
        summary,
        valid,
        fields,
    }
}

/// "GPGGA" → ("GP", "GGA"); proprietary "PUBX" → ("P", "UBX").
fn split_address(a: &str) -> (&str, &str) {
    if !a.is_ascii() {
        return ("", "");
    }
    // Proprietary sentences: 'P' + manufacturer + type (no standard talker starts with P).
    if let Some(rest) = a.strip_prefix('P') {
        return ("P", rest);
    }
    if a.len() >= 5 {
        (&a[..2], &a[2..])
    } else {
        ("", a)
    }
}

fn talker_name(t: &str) -> &'static str {
    match t {
        "GP" => "GPS",
        "GL" => "GLONASS",
        "GA" => "Galileo",
        "GB" | "BD" => "BeiDou",
        "GQ" | "QZ" => "QZSS",
        "GI" => "NavIC",
        "GN" => "GNSS",
        "P" => "proprietary",
        "AI" => "AIS",
        "HC" | "HE" => "compass",
        "II" | "IN" => "integrated instrument",
        "SD" => "depth sounder",
        "WI" => "weather",
        _ => "other",
    }
}

fn show(s: &str) -> String {
    if s.is_empty() {
        "—".into()
    } else {
        s.to_string()
    }
}

fn part_field(name: &str, p: &Part, value: String) -> DecodedField {
    field(name, value, p.start, p.end, true)
}

fn get<'a>(parts: &'a [Part<'a>], i: usize) -> Option<&'a Part<'a>> {
    parts.get(i)
}

/// Push `name` for part `i` with a formatted value (raw text if `fmt` returns None).
fn push(
    parts: &[Part],
    i: usize,
    name: &str,
    fields: &mut Vec<DecodedField>,
    fmt: impl Fn(&str) -> Option<String>,
) {
    if let Some(p) = get(parts, i) {
        let v = if p.text.is_empty() {
            "—".to_string()
        } else {
            fmt(p.text).unwrap_or_else(|| p.text.to_string())
        };
        fields.push(part_field(name, p, v));
    }
}

fn raw(_: &str) -> Option<String> {
    None
}

/// "123519.00" → "12:35:19.00"
fn fmt_time(s: &str) -> Option<String> {
    if s.len() < 6 || !s.as_bytes()[..6].iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(format!(
        "{}:{}:{}{} UTC",
        &s[0..2],
        &s[2..4],
        &s[4..6],
        &s[6..]
    ))
}

/// "230394" → "23/03/94"
fn fmt_date(s: &str) -> Option<String> {
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(format!("{}/{}/{}", &s[0..2], &s[2..4], &s[4..6]))
}

/// "4807.038" (ddmm.mmm) + hemisphere → decimal degrees (negative for S/W).
fn coord(value: &str, hemi: &str, deg_digits: usize) -> Option<f64> {
    if value.len() < deg_digits + 2 || !value.is_ascii() {
        return None;
    }
    let deg: f64 = value[..deg_digits].parse().ok()?;
    let min: f64 = value[deg_digits..].parse().ok()?;
    if !(0.0..60.0).contains(&min) {
        return None;
    }
    let v = deg + min / 60.0;
    Some(if hemi == "S" || hemi == "W" { -v } else { v })
}

fn fmt_coord(value: &str, deg_digits: usize) -> Option<String> {
    let v = coord(value, "", deg_digits)?;
    Some(format!(
        "{}°{}' ({v:.6}°)",
        &value[..deg_digits],
        &value[deg_digits..]
    ))
}

fn text<'a>(parts: &'a [Part<'a>], i: usize) -> &'a str {
    parts.get(i).map(|p| p.text).unwrap_or("")
}

/// "48.1173°N 11.5167°E" from lat/hemi/lon/hemi parts at `i`.
fn position(parts: &[Part], i: usize) -> String {
    let lat = coord(text(parts, i), text(parts, i + 1), 2);
    let lon = coord(text(parts, i + 2), text(parts, i + 3), 3);
    match (lat, lon) {
        (Some(la), Some(lo)) => format!(
            "{:.5}°{} {:.5}°{}",
            la.abs(),
            if la < 0.0 { "S" } else { "N" },
            lo.abs(),
            if lo < 0.0 { "W" } else { "E" }
        ),
        _ => "no position".into(),
    }
}

fn hemi_name(s: &str) -> Option<String> {
    Some(
        match s {
            "N" => "N (north)",
            "S" => "S (south)",
            "E" => "E (east)",
            "W" => "W (west)",
            _ => return None,
        }
        .to_string(),
    )
}

fn mode_name(s: &str) -> Option<String> {
    let m = match s {
        "A" => "autonomous",
        "D" => "differential",
        "E" => "estimated",
        "F" => "float RTK",
        "R" => "RTK",
        "M" => "manual",
        "N" => "not valid",
        "P" => "precise",
        "S" => "simulator",
        _ => return None,
    };
    Some(format!("{s} ({m})"))
}

fn status_name(s: &str) -> Option<String> {
    match s {
        "A" => Some("A (valid)".into()),
        "V" => Some("V (warning / no fix)".into()),
        _ => None,
    }
}

fn fix_quality(s: &str) -> Option<String> {
    let q = match s {
        "0" => "invalid",
        "1" => "GPS fix",
        "2" => "DGPS fix",
        "3" => "PPS fix",
        "4" => "RTK fixed",
        "5" => "RTK float",
        "6" => "estimated",
        "7" => "manual",
        "8" => "simulation",
        _ => return None,
    };
    Some(format!("{s} ({q})"))
}

fn gga(p: &[Part], f: &mut Vec<DecodedField>) -> String {
    push(p, 0, "Time", f, fmt_time);
    push(p, 1, "Latitude", f, |v| fmt_coord(v, 2));
    push(p, 2, "N/S", f, hemi_name);
    push(p, 3, "Longitude", f, |v| fmt_coord(v, 3));
    push(p, 4, "E/W", f, hemi_name);
    push(p, 5, "Fix quality", f, fix_quality);
    push(p, 6, "Satellites", f, raw);
    push(p, 7, "HDOP", f, raw);
    push(p, 8, "Altitude", f, raw);
    push(p, 9, "Altitude unit", f, raw);
    push(p, 10, "Geoid separation", f, raw);
    push(p, 11, "Geoid unit", f, raw);
    push(p, 12, "DGPS age", f, raw);
    push(p, 13, "DGPS station", f, raw);
    format!(
        "{} {} fix={} sats={} alt={}{}",
        fmt_time(text(p, 0)).unwrap_or_default(),
        position(p, 1),
        text(p, 5),
        text(p, 6),
        text(p, 8),
        text(p, 9)
    )
}

fn rmc(p: &[Part], f: &mut Vec<DecodedField>) -> String {
    push(p, 0, "Time", f, fmt_time);
    push(p, 1, "Status", f, status_name);
    push(p, 2, "Latitude", f, |v| fmt_coord(v, 2));
    push(p, 3, "N/S", f, hemi_name);
    push(p, 4, "Longitude", f, |v| fmt_coord(v, 3));
    push(p, 5, "E/W", f, hemi_name);
    push(p, 6, "Speed (knots)", f, raw);
    push(p, 7, "Course (°)", f, raw);
    push(p, 8, "Date", f, fmt_date);
    push(p, 9, "Magnetic variation", f, raw);
    push(p, 10, "Variation E/W", f, hemi_name);
    push(p, 11, "Mode", f, mode_name);
    push(p, 12, "Navigation status", f, raw);
    format!(
        "{} {} {} {} kn",
        fmt_time(text(p, 0)).unwrap_or_default(),
        text(p, 1),
        position(p, 2),
        text(p, 6)
    )
}

fn gsv(p: &[Part], f: &mut Vec<DecodedField>) -> String {
    push(p, 0, "Total messages", f, raw);
    push(p, 1, "Message number", f, raw);
    push(p, 2, "Satellites in view", f, raw);
    let sats = p.len().saturating_sub(3);
    // NMEA 4.10+ appends a signal id after the satellite blocks (4k+1 fields).
    let signal_id = sats % 4 == 1;
    let blocks = sats / 4;
    for b in 0..blocks {
        let i = 3 + b * 4;
        let n = b + 1;
        push(p, i, &format!("Sat {n} PRN"), f, raw);
        push(p, i + 1, &format!("Sat {n} elevation (°)"), f, raw);
        push(p, i + 2, &format!("Sat {n} azimuth (°)"), f, raw);
        push(p, i + 3, &format!("Sat {n} SNR (dB)"), f, raw);
    }
    if signal_id {
        push(p, p.len() - 1, "Signal ID", f, raw);
    } else {
        // Trailing partial block (non-standard): show raw.
        for i in 3 + blocks * 4..p.len() {
            push(p, i, &format!("Field {}", i + 1), f, raw);
        }
    }
    format!(
        "msg {}/{} {} sats in view",
        text(p, 1),
        text(p, 0),
        text(p, 2)
    )
}

fn vtg(p: &[Part], f: &mut Vec<DecodedField>) -> String {
    push(p, 0, "Course true (°)", f, raw);
    push(p, 1, "T", f, raw);
    push(p, 2, "Course magnetic (°)", f, raw);
    push(p, 3, "M", f, raw);
    push(p, 4, "Speed (knots)", f, raw);
    push(p, 5, "N", f, raw);
    push(p, 6, "Speed (km/h)", f, raw);
    push(p, 7, "K", f, raw);
    push(p, 8, "Mode", f, mode_name);
    format!("course={}° speed={} km/h", text(p, 0), text(p, 6))
}

fn gll(p: &[Part], f: &mut Vec<DecodedField>) -> String {
    push(p, 0, "Latitude", f, |v| fmt_coord(v, 2));
    push(p, 1, "N/S", f, hemi_name);
    push(p, 2, "Longitude", f, |v| fmt_coord(v, 3));
    push(p, 3, "E/W", f, hemi_name);
    push(p, 4, "Time", f, fmt_time);
    push(p, 5, "Status", f, status_name);
    push(p, 6, "Mode", f, mode_name);
    format!(
        "{} {} {}",
        position(p, 0),
        fmt_time(text(p, 4)).unwrap_or_default(),
        text(p, 5)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value<'a>(d: &'a Decoded, name: &str) -> &'a str {
        &d.fields.iter().find(|f| f.name == name).unwrap().value
    }

    #[test]
    fn gga_valid() {
        let s = b"$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47\r\n";
        let d = decode(s);
        assert!(d.valid, "{d:?}");
        assert_eq!(value(&d, "Time"), "12:35:19 UTC");
        assert!(value(&d, "Latitude").contains("48.1173"));
        assert_eq!(value(&d, "Fix quality"), "1 (GPS fix)");
        assert_eq!(value(&d, "Satellites"), "08");
        assert_eq!(value(&d, "DGPS age"), "—");
        let lat = d.fields.iter().find(|f| f.name == "Latitude").unwrap();
        assert_eq!(&s[lat.start..lat.end], b"4807.038");
        assert!(d.summary.starts_with("GPGGA 12:35:19"), "{}", d.summary);
    }

    #[test]
    fn bad_checksum() {
        let d = decode(b"$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*48");
        assert!(!d.valid);
        let c = d.fields.iter().find(|f| f.name == "Checksum").unwrap();
        assert!(!c.ok);
        assert!(c.value.contains("expected 47"));
    }

    #[test]
    fn rmc_and_multi() {
        let s = b"$GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W*6A\r\n$GPVTG,054.7,T,034.4,M,005.5,N,010.2,K*48\r\n";
        let d = decode(s);
        assert!(d.valid, "{d:?}");
        assert_eq!(value(&d, "RMC.Date"), "23/03/94");
        assert_eq!(value(&d, "RMC.Status"), "A (valid)");
        assert_eq!(value(&d, "VTG.Speed (km/h)"), "010.2");
        assert!(d.summary.contains(" | "));
    }

    #[test]
    fn gsv_blocks() {
        let d = decode(b"$GPGSV,2,1,08,01,40,083,46,02,17,308,41,12,07,344,39,14,22,228,45*75");
        assert!(d.valid, "{d:?}");
        assert_eq!(value(&d, "Sat 4 PRN"), "14");
        assert_eq!(value(&d, "Sat 4 SNR (dB)"), "45");
    }

    #[test]
    fn generic_and_garbage() {
        let d = decode(b"$PUBX,00,1*00");
        assert_eq!(d.fields[1].name, "Field 1");
        assert!(!decode(b"").valid);
        assert!(!decode(b"\xff\xfe").valid);
        assert!(!decode(b"$").valid);
        assert!(!decode(b"$*").valid);
        assert!(!decode(b"$\xff,*zz").valid);
    }
}
