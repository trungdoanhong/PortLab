//! Payload encoding (text / hex / escaped text → bytes) and display helpers.
//!
//! Error positions in messages are 1-based character columns of the input.

use crate::error::{Error, Result};
use crate::pipeline::checksum;
use crate::types::{DataFormat, LineEnding, Payload};
use std::fmt::Write as _;

/// data (per format) + checksum + line ending → bytes on the wire.
///
/// The checksum is computed over the encoded data only (not the line ending).
pub fn encode_payload(p: &Payload) -> Result<Vec<u8>> {
    let mut out = match p.format {
        DataFormat::Ascii => p.data.as_bytes().to_vec(),
        DataFormat::Hex => parse_hex(&p.data)?,
        DataFormat::Escaped => unescape(&p.data)?,
    };
    let sum = checksum::compute(p.checksum, &out);
    out.extend_from_slice(&sum);
    out.extend_from_slice(line_ending_bytes(p.line_ending));
    Ok(out)
}

/// Bytes for a [`LineEnding`].
pub fn line_ending_bytes(le: LineEnding) -> &'static [u8] {
    match le {
        LineEnding::None => b"",
        LineEnding::Cr => b"\r",
        LineEnding::Lf => b"\n",
        LineEnding::Crlf => b"\r\n",
    }
}

/// Characters that separate hex tokens.
fn is_hex_separator(c: char) -> bool {
    c.is_whitespace() || c == ','
}

/// One hex token: its 1-based column and its text (separator-free).
struct Token<'a> {
    col: usize,
    text: &'a str,
}

/// Split `s` on whitespace and commas, tracking 1-based character columns.
fn hex_tokens(s: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut start: Option<(usize, usize)> = None; // (byte index, column)
    let mut col = 0usize;
    for (i, c) in s.char_indices() {
        col += 1;
        if is_hex_separator(c) {
            if let Some((b, tc)) = start.take() {
                tokens.push(Token {
                    col: tc,
                    text: &s[b..i],
                });
            }
        } else if start.is_none() {
            start = Some((i, col));
        }
    }
    if let Some((b, tc)) = start {
        tokens.push(Token {
            col: tc,
            text: &s[b..],
        });
    }
    tokens
}

/// Strip an optional `0x` / `0X` prefix. Returns (digits, number of chars stripped).
fn strip_0x(t: &str) -> (&str, usize) {
    if t.len() >= 2 && (t.starts_with("0x") || t.starts_with("0X")) {
        (&t[2..], 2)
    } else {
        (t, 0)
    }
}

fn hex_val(c: char) -> Option<u8> {
    c.to_digit(16).map(|d| d as u8)
}

/// Parse a hex pattern token stream where `wildcard` allows `??` (any byte → `None`).
fn parse_hex_impl(s: &str, wildcard: bool) -> Result<Vec<Option<u8>>> {
    let mut out = Vec::with_capacity(s.len() / 2);
    for tok in hex_tokens(s) {
        let (digits, skipped) = strip_0x(tok.text);
        if digits.is_empty() {
            return Err(Error::invalid_input(format!(
                "\"{}\" at position {} has no hex digits",
                tok.text, tok.col
            )));
        }
        let chars: Vec<char> = digits.chars().collect();
        // Validate every character first so the error names the right column.
        for (k, &c) in chars.iter().enumerate() {
            let ok = hex_val(c).is_some() || (wildcard && c == '?');
            if !ok {
                return Err(Error::invalid_input(format!(
                    "invalid hex character '{}' at position {}",
                    c.escape_default(),
                    tok.col + skipped + k
                )));
            }
        }
        if !chars.len().is_multiple_of(2) {
            return Err(Error::invalid_input(format!(
                "odd number of hex digits in \"{}\" at position {} (each byte needs two digits, e.g. 0A)",
                tok.text, tok.col
            )));
        }
        for (k, pair) in chars.as_chunks::<2>().0.iter().enumerate() {
            match (pair[0], pair[1]) {
                ('?', '?') => out.push(None),
                (a, b) => match (hex_val(a), hex_val(b)) {
                    (Some(h), Some(l)) => out.push(Some(h << 4 | l)),
                    _ => {
                        return Err(Error::invalid_input(format!(
                            "\"{a}{b}\" at position {} must be two hex digits or ?? (any byte)",
                            tok.col + skipped + 2 * k
                        )))
                    }
                },
            }
        }
    }
    Ok(out)
}

/// "01 03 0a FF", "01030AFF", "0x01,0x03" → bytes. Odd digit count is an error.
///
/// Tokens are separated by whitespace (including newlines) and commas; each token
/// may carry a `0x`/`0X` prefix and must contain an even number of hex digits
/// (`"0103"` is two bytes, `"1"` or `"0x1"` is an error). Errors are
/// [`ErrorCode::InvalidInput`](crate::types::ErrorCode::InvalidInput) and name the
/// 1-based character position. An empty/blank string yields no bytes.
pub fn parse_hex(s: &str) -> Result<Vec<u8>> {
    // Without wildcards every element is Some.
    Ok(parse_hex_impl(s, false)?.into_iter().flatten().collect())
}

/// Like [`parse_hex`] but `??` is accepted as a wildcard byte (`None`).
/// Used by the hex [`Matcher`](crate::pipeline::Matcher).
pub fn parse_hex_pattern(s: &str) -> Result<Vec<Option<u8>>> {
    parse_hex_impl(s, true)
}

/// \r \n \t \\ \0 \e \xNN \uNNNN (UTF-8 encoded) → bytes.
///
/// Also accepts `\u{N…}` (1–6 hex digits) for code points beyond the BMP.
/// `\xNN` emits the raw byte NN (it is not UTF-8 encoded). Any other escape,
/// a truncated escape, a lone trailing backslash or a surrogate code point is an
/// [`ErrorCode::InvalidInput`](crate::types::ErrorCode::InvalidInput) error.
pub fn unescape(s: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    let mut utf8 = [0u8; 4];
    while i < chars.len() {
        let c = chars[i];
        if c != '\\' {
            out.extend_from_slice(c.encode_utf8(&mut utf8).as_bytes());
            i += 1;
            continue;
        }
        let pos = i + 1; // 1-based column of the backslash
        let Some(&e) = chars.get(i + 1) else {
            return Err(Error::invalid_input(format!(
                "lone backslash at position {pos} (write \\\\ for a backslash)"
            )));
        };
        i += 2;
        match e {
            'r' => out.push(b'\r'),
            'n' => out.push(b'\n'),
            't' => out.push(b'\t'),
            '\\' => out.push(b'\\'),
            '0' => out.push(0),
            'e' => out.push(0x1B),
            'x' => {
                let v = take_hex_digits(&chars, i, 2).ok_or_else(|| {
                    Error::invalid_input(format!(
                        "\\x at position {pos} needs exactly two hex digits, e.g. \\x1B"
                    ))
                })?;
                i += 2;
                out.push(v as u8);
            }
            'u' => {
                let cp = if chars.get(i) == Some(&'{') {
                    let close = chars[i + 1..]
                        .iter()
                        .take(7)
                        .position(|&c| c == '}')
                        .map(|p| i + 1 + p);
                    let bad = || {
                        Error::invalid_input(format!(
                            "\\u{{…}} at position {pos} needs 1 to 6 hex digits, e.g. \\u{{1F600}}"
                        ))
                    };
                    let close = close.ok_or_else(bad)?;
                    let n = close - (i + 1);
                    if n == 0 || n > 6 {
                        return Err(bad());
                    }
                    let v = take_hex_digits(&chars, i + 1, n).ok_or_else(bad)?;
                    i = close + 1;
                    v
                } else {
                    let v = take_hex_digits(&chars, i, 4).ok_or_else(|| {
                        Error::invalid_input(format!(
                            "\\u at position {pos} needs exactly four hex digits, e.g. \\u00E9"
                        ))
                    })?;
                    i += 4;
                    v
                };
                let ch = char::from_u32(cp).ok_or_else(|| {
                    Error::invalid_input(format!(
                        "\\u at position {pos}: U+{cp:04X} is not a valid Unicode character"
                    ))
                })?;
                out.extend_from_slice(ch.encode_utf8(&mut utf8).as_bytes());
            }
            other => {
                return Err(Error::invalid_input(format!(
                    "unknown escape \\{} at position {pos} (supported: \\r \\n \\t \\\\ \\0 \\e \\xNN \\uNNNN)",
                    other.escape_default()
                )))
            }
        }
    }
    Ok(out)
}

/// Read exactly `n` hex digits starting at `chars[at]`.
fn take_hex_digits(chars: &[char], at: usize, n: usize) -> Option<u32> {
    let slice = chars.get(at..at.checked_add(n)?)?;
    slice
        .iter()
        .try_fold(0u32, |acc, &c| Some(acc << 4 | c.to_digit(16)?))
}

/// "01 03 0A FF" (uppercase, space separated).
pub fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut s = String::with_capacity(bytes.len() * 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 0x0F) as usize] as char);
    }
    s
}

/// Lossy UTF-8 with non-printables escaped: "\r", "\n", "\t", "\x1B"...
///
/// - Valid UTF-8 printable text is kept as is.
/// - `\r` `\n` `\t` `\0` and `\\` use their short escapes.
/// - Other ASCII control bytes and DEL become `\xNN` (uppercase).
/// - Bytes that are not valid UTF-8 become `\xNN` too (rather than U+FFFD), so
///   nothing is lost.
/// - Non-ASCII control characters (C1, U+2028…) become `\u{NNNN}`.
///
/// The output contains no raw control characters and can be fed back to
/// [`unescape`] to recover the original bytes.
pub fn escape_for_display(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() + bytes.len() / 8);
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            push_display_char(&mut s, c);
        }
        for &b in chunk.invalid() {
            let _ = write!(s, "\\x{b:02X}");
        }
    }
    s
}

fn push_display_char(s: &mut String, c: char) {
    match c {
        '\r' => s.push_str("\\r"),
        '\n' => s.push_str("\\n"),
        '\t' => s.push_str("\\t"),
        '\0' => s.push_str("\\0"),
        '\\' => s.push_str("\\\\"),
        c if (c as u32) < 0x80 && c.is_ascii_control() => {
            let _ = write!(s, "\\x{:02X}", c as u32);
        }
        c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => {
            let _ = write!(s, "\\u{{{:04X}}}", c as u32);
        }
        c => s.push(c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Checksum, ErrorCode};

    fn err_msg(r: Result<Vec<u8>>) -> String {
        let e = r.expect_err("expected an error");
        assert_eq!(e.code, ErrorCode::InvalidInput);
        e.message
    }

    #[test]
    fn parse_hex_formats() {
        let want = vec![0x01, 0x03, 0x0A, 0xFF];
        for s in [
            "01 03 0a FF",
            "01030AFF",
            "0x01,0x03,0x0A,0xff",
            "0x01, 0x03, 0X0A, 0xFF",
            "  01\n03\r\n0A\tFF  ",
            "0103 0aff",
            ",01,,03 0A,FF,",
        ] {
            assert_eq!(parse_hex(s).unwrap(), want, "{s:?}");
        }
        assert_eq!(parse_hex("").unwrap(), Vec::<u8>::new());
        assert_eq!(parse_hex("  \n, ").unwrap(), Vec::<u8>::new());
        assert_eq!(parse_hex("0x0102").unwrap(), vec![1, 2]);
        assert_eq!(parse_hex("00").unwrap(), vec![0]);
    }

    #[test]
    fn parse_hex_errors() {
        let m = err_msg(parse_hex("01 0"));
        assert!(m.contains("odd") && m.contains("position 4"), "{m}");
        let m = err_msg(parse_hex("01 0G"));
        assert!(m.contains("'G'") && m.contains("position 5"), "{m}");
        let m = err_msg(parse_hex("0x1"));
        assert!(m.contains("odd"), "{m}");
        let m = err_msg(parse_hex("0x"));
        assert!(m.contains("no hex digits"), "{m}");
        let m = err_msg(parse_hex("0xZZ"));
        assert!(m.contains("'Z'") && m.contains("position 3"), "{m}");
        // Wildcards are not allowed in payloads.
        let m = err_msg(parse_hex("01 ??"));
        assert!(m.contains("'?'"), "{m}");
        // Non-ASCII chars get the right column.
        let m = err_msg(parse_hex("é0"));
        assert!(m.contains("position 1"), "{m}");
        let m = err_msg(parse_hex("00 ñ"));
        assert!(m.contains("position 4"), "{m}");
    }

    #[test]
    fn hex_pattern_wildcards() {
        assert_eq!(
            parse_hex_pattern("?? 03 0x??").unwrap(),
            vec![None, Some(3), None]
        );
        assert_eq!(parse_hex_pattern("??03").unwrap(), vec![None, Some(3)]);
        assert!(parse_hex_pattern("?3").is_err());
        assert!(parse_hex_pattern("?").is_err());
        assert!(parse_hex_pattern("3?").is_err());
    }

    #[test]
    fn unescape_all_escapes() {
        assert_eq!(
            unescape(r"a\r\n\t\\\0\e\x41\x7f\u00e9\u{1F600}z").unwrap(),
            [
                b"a\r\n\t\\\0\x1bA\x7f".as_slice(),
                "é".as_bytes(),
                "😀".as_bytes(),
                b"z"
            ]
            .concat()
        );
        assert_eq!(unescape(r"\xFF\x00").unwrap(), vec![0xFF, 0x00]);
        assert_eq!(unescape("Xin chào").unwrap(), "Xin chào".as_bytes());
        assert_eq!(unescape("").unwrap(), Vec::<u8>::new());
        assert_eq!(unescape(r"\u{41}").unwrap(), b"A");
    }

    #[test]
    fn unescape_errors() {
        assert!(err_msg(unescape(r"abc\")).contains("position 4"));
        assert!(err_msg(unescape(r"\q")).contains("unknown escape \\q"));
        assert!(err_msg(unescape(r"\x4")).contains("two hex digits"));
        assert!(err_msg(unescape(r"\xZZ")).contains("two hex digits"));
        assert!(err_msg(unescape(r"\u12")).contains("four hex digits"));
        assert!(err_msg(unescape(r"\uD800")).contains("not a valid"));
        assert!(err_msg(unescape(r"\u{}")).contains("1 to 6"));
        assert!(err_msg(unescape(r"\u{1234567}")).contains("1 to 6"));
        assert!(err_msg(unescape(r"\u{110000}")).contains("not a valid"));
        assert!(err_msg(unescape(r"\u{12")).contains("1 to 6"));
        assert!(err_msg(unescape("é\\")).contains("position 2"));
    }

    #[test]
    fn encode_payload_pipeline() {
        let p = Payload {
            data: "01 03 00 00 00 02".into(),
            format: DataFormat::Hex,
            checksum: Checksum::Crc16Modbus,
            line_ending: LineEnding::None,
        };
        assert_eq!(
            encode_payload(&p).unwrap(),
            vec![0x01, 0x03, 0x00, 0x00, 0x00, 0x02, 0xC4, 0x0B]
        );
        let p = Payload {
            data: "AT".into(),
            format: DataFormat::Ascii,
            checksum: Checksum::None,
            line_ending: LineEnding::Crlf,
        };
        assert_eq!(encode_payload(&p).unwrap(), b"AT\r\n");
        // Checksum covers data only, before the line ending.
        let p = Payload {
            data: r"A\x01".into(),
            format: DataFormat::Escaped,
            checksum: Checksum::Xor8,
            line_ending: LineEnding::Lf,
        };
        assert_eq!(encode_payload(&p).unwrap(), vec![b'A', 1, b'A' ^ 1, b'\n']);
        // Ascii is taken literally (no escape processing).
        let p = Payload {
            data: r"\r".into(),
            line_ending: LineEnding::Cr,
            ..Default::default()
        };
        assert_eq!(encode_payload(&p).unwrap(), b"\\r\r");
        // Errors propagate.
        let p = Payload {
            data: "0".into(),
            format: DataFormat::Hex,
            ..Default::default()
        };
        assert_eq!(
            encode_payload(&p).unwrap_err().code,
            ErrorCode::InvalidInput
        );
    }

    #[test]
    fn to_hex_format() {
        assert_eq!(to_hex(&[]), "");
        assert_eq!(to_hex(&[0x01, 0x03, 0x0A, 0xFF]), "01 03 0A FF");
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(parse_hex(&to_hex(&all)).unwrap(), all);
    }

    #[test]
    fn escape_for_display_cases() {
        assert_eq!(
            escape_for_display(b"AT version:2.4.0\r\n"),
            "AT version:2.4.0\\r\\n"
        );
        assert_eq!(
            escape_for_display(b"\x1b[0m\t\0\x7f"),
            "\\x1B[0m\\t\\0\\x7F"
        );
        assert_eq!(escape_for_display(b"a\\b"), "a\\\\b");
        assert_eq!(escape_for_display("Xin chào ✓".as_bytes()), "Xin chào ✓");
        assert_eq!(escape_for_display(&[0xFF, b'A', 0xC3]), "\\xFFA\\xC3");
        assert_eq!(escape_for_display("\u{85}".as_bytes()), "\\u{0085}");
        assert_eq!(escape_for_display(&[]), "");
    }

    #[test]
    fn escape_round_trips_through_unescape() {
        let mut seed = 0x9E37_79B9u32;
        for n in 0..300 {
            let data: Vec<u8> = (0..n % 64)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    seed as u8
                })
                .collect();
            let shown = escape_for_display(&data);
            assert!(!shown.chars().any(|c| c.is_control()), "{shown:?}");
            assert_eq!(unescape(&shown).unwrap(), data, "{shown:?}");
        }
    }
}
