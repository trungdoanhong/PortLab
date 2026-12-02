//! Encoder, checksum and matcher integration / property tests.

use portlab_core::pipeline::{
    self, checksum, encode_payload, parse_hex, to_hex, unescape, Matcher,
};
use portlab_core::{Checksum, DataFormat, ErrorCode, LineEnding, MatchKind, Payload};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len() as u64) as usize]
    }
}

#[test]
fn modbus_request_end_to_end() {
    let p = Payload {
        data: "01 03 00 00 00 02".into(),
        format: DataFormat::Hex,
        checksum: Checksum::Crc16Modbus,
        line_ending: LineEnding::None,
    };
    let wire = encode_payload(&p).unwrap();
    assert_eq!(to_hex(&wire), "01 03 00 00 00 02 C4 0B");
    assert!(checksum::verify(Checksum::Crc16Modbus, &wire));
    // Re-exported helper.
    assert_eq!(
        pipeline::checksum(Checksum::Crc16Modbus, &wire[..6]),
        vec![0xC4, 0x0B]
    );
}

#[test]
fn all_checksums_with_all_line_endings() {
    let kinds = [
        Checksum::None,
        Checksum::Crc16Modbus,
        Checksum::Crc16Ccitt,
        Checksum::Crc32,
        Checksum::Xor8,
        Checksum::Sum8,
        Checksum::Lrc,
    ];
    let endings = [
        (LineEnding::None, &b""[..]),
        (LineEnding::Cr, b"\r"),
        (LineEnding::Lf, b"\n"),
        (LineEnding::Crlf, b"\r\n"),
    ];
    for kind in kinds {
        for (le, le_bytes) in endings {
            let p = Payload {
                data: r"PING\x00".into(),
                format: DataFormat::Escaped,
                checksum: kind,
                line_ending: le,
            };
            let wire = encode_payload(&p).unwrap();
            assert!(wire.ends_with(le_bytes));
            let body = &wire[..wire.len() - le_bytes.len()];
            assert!(checksum::verify(kind, body), "{kind:?} {le:?}");
            assert!(body.starts_with(b"PING\0"));
        }
    }
}

#[test]
fn parse_hex_round_trips_random_bytes_in_random_styles() {
    let mut rng = Rng(0xC0FFEE);
    for _ in 0..500 {
        let bytes: Vec<u8> = (0..rng.below(40)).map(|_| rng.next() as u8).collect();
        let mut s = String::new();
        let mut glued = false;
        for &b in &bytes {
            // A 0x prefix is only recognized at the start of a token.
            if !glued && rng.below(3) == 0 {
                s.push_str(rng.pick(&["0x", "0X"]));
            }
            let hex = if rng.below(2) == 0 {
                format!("{b:02x}")
            } else {
                format!("{b:02X}")
            };
            s.push_str(&hex);
            // Sometimes glue the next byte on directly ("0103").
            let sep = rng.pick(&["", " ", ",", ", ", "\n", "\r\n", "\t", "  "]);
            glued = sep.is_empty();
            s.push_str(sep);
        }
        assert_eq!(parse_hex(&s).unwrap(), bytes, "{s:?}");
    }
}

#[test]
fn parse_hex_and_unescape_never_panic_on_garbage() {
    let mut rng = Rng(0xBAD5EED);
    let alphabet: Vec<char> = "0123456789abcdefABCDEFxXuU?{}\\ ,\n\tgé😀\u{0}rnte"
        .chars()
        .collect();
    for _ in 0..20_000 {
        let s: String = (0..rng.below(24)).map(|_| rng.pick(&alphabet)).collect();
        if let Err(e) = parse_hex(&s) {
            assert_eq!(e.code, ErrorCode::InvalidInput);
            assert!(e.message.contains("position"), "{}", e.message);
        }
        if let Err(e) = unescape(&s) {
            assert_eq!(e.code, ErrorCode::InvalidInput);
            assert!(e.message.contains("position"), "{}", e.message);
        }
        let _ = pipeline::encoder::parse_hex_pattern(&s);
        let _ = Matcher::new(&s, MatchKind::Regex, false);
        let _ = Matcher::new(&s, MatchKind::Hex, false);
    }
}

fn naive_find(hay: &[u8], pat: &[Option<u8>]) -> Option<usize> {
    if pat.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - pat.len()).find(|&s| {
        pat.iter()
            .zip(&hay[s..])
            .all(|(p, &h)| p.is_none_or(|p| p == h))
    })
}

#[test]
fn hex_and_text_matchers_agree_with_naive_search() {
    let mut rng = Rng(0xFEED);
    for _ in 0..3000 {
        let hay: Vec<u8> = (0..rng.below(30))
            .map(|_| rng.pick(b"ab\x00\xFF"))
            .collect();
        let pat: Vec<Option<u8>> = (0..1 + rng.below(4))
            .map(|_| rng.pick(&[Some(b'a'), Some(b'b'), Some(0), Some(0xFF), None]))
            .collect();
        let pat_str: String = pat
            .iter()
            .map(|p| p.map_or("??".to_string(), |b| format!("{b:02X}")))
            .collect::<Vec<_>>()
            .join(" ");
        let m = Matcher::new(&pat_str, MatchKind::Hex, false).unwrap();
        let want = naive_find(&hay, &pat).map(|s| (s, s + pat.len()));
        assert_eq!(m.find(&hay), want, "{pat_str} in {hay:?}");

        // Text, case-sensitive, ASCII-only pattern.
        let text: Vec<u8> = (0..1 + rng.below(3)).map(|_| rng.pick(b"ab")).collect();
        let m = Matcher::new(std::str::from_utf8(&text).unwrap(), MatchKind::Text, true).unwrap();
        let tp: Vec<Option<u8>> = text.iter().map(|&b| Some(b)).collect();
        assert_eq!(
            m.find(&hay),
            naive_find(&hay, &tp).map(|s| (s, s + tp.len()))
        );
    }
}

#[test]
fn auto_response_style_expand() {
    let m = Matcher::new(r"^AT\+(?P<cmd>[A-Z]+)\?", MatchKind::Regex, true).unwrap();
    assert_eq!(
        m.expand(b"AT+CSQ?\r\n", "+${cmd}: 23,0\\r\\nOK").as_deref(),
        Some("+CSQ: 23,0\\r\\nOK")
    );
    assert_eq!(m.expand(b"ATI\r\n", "x"), None);
}
