//! Pattern matching on raw frame bytes.
//!
//! Text and regex patterns run on the raw bytes with `regex::bytes`, which treats
//! valid UTF-8 as text and simply never matches invalid bytes — equivalent to
//! matching the lossy UTF-8 decoding, but every reported range is a byte range
//! into the original frame. Case-insensitive matching is Unicode-aware
//! ("Đ" matches "đ").

use crate::error::{Error, Result};
use crate::pipeline::encoder::parse_hex_pattern;
use crate::types::MatchKind;
use regex::bytes::{Regex, RegexBuilder};

/// Compiled regexes are limited to this size to keep hostile patterns cheap.
const REGEX_SIZE_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone)]
enum Inner {
    /// Text (escaped literal) and Regex patterns.
    Regex { re: Regex, is_text: bool },
    /// Hex bytes; `None` = `??` wildcard.
    Hex(Vec<Option<u8>>),
}

/// Compiled pattern used by log search, highlights, auto-responses and script waitFor().
#[derive(Debug, Clone)]
pub struct Matcher {
    inner: Inner,
}

impl Matcher {
    /// Text: substring on lossy UTF-8. Regex: `regex` crate syntax on lossy UTF-8.
    /// Hex: "0D 0A", "?? 03" ('??' = any byte) matched on raw bytes.
    ///
    /// An empty pattern matches every frame (at offset 0). `case_sensitive` is
    /// ignored for Hex. Invalid regex / hex → `ErrorCode::InvalidInput`.
    pub fn new(pattern: &str, kind: MatchKind, case_sensitive: bool) -> Result<Self> {
        let inner = match kind {
            MatchKind::Text | MatchKind::Regex => {
                let is_text = kind == MatchKind::Text;
                let src = if is_text {
                    regex::escape(pattern)
                } else {
                    pattern.to_owned()
                };
                let re = RegexBuilder::new(&src)
                    .case_insensitive(!case_sensitive)
                    .size_limit(REGEX_SIZE_LIMIT)
                    .build()
                    .map_err(|e| Error::invalid_input(format!("invalid regex: {e}")))?;
                Inner::Regex { re, is_text }
            }
            MatchKind::Hex => Inner::Hex(parse_hex_pattern(pattern)?),
        };
        Ok(Self { inner })
    }

    pub fn is_match(&self, data: &[u8]) -> bool {
        match &self.inner {
            Inner::Regex { re, .. } => re.is_match(data),
            Inner::Hex(pat) => find_hex(pat, data).is_some(),
        }
    }

    /// Byte range [start, end) of the first match.
    pub fn find(&self, data: &[u8]) -> Option<(usize, usize)> {
        match &self.inner {
            Inner::Regex { re, .. } => re.find(data).map(|m| (m.start(), m.end())),
            Inner::Hex(pat) => find_hex(pat, data).map(|s| (s, s + pat.len())),
        }
    }

    /// All non-overlapping match ranges, in order (used for highlighting).
    pub fn find_all(&self, data: &[u8]) -> Vec<(usize, usize)> {
        match &self.inner {
            Inner::Regex { re, .. } => re
                .find_iter(data)
                .filter(|m| !m.is_empty())
                .map(|m| (m.start(), m.end()))
                .collect(),
            Inner::Hex(pat) => {
                let mut out = Vec::new();
                if pat.is_empty() {
                    return out;
                }
                let mut at = 0;
                while let Some(s) = data.get(at..).and_then(|d| find_hex(pat, d)) {
                    out.push((at + s, at + s + pat.len()));
                    at += s + pat.len();
                }
                out
            }
        }
    }

    /// Replace $0, $1, ${name} in `template` with captures of the first match.
    /// Text/Hex matchers: only $0 (the matched text) is available.
    ///
    /// Syntax follows the `regex` crate: `$$` is a literal `$`; `$name` takes the
    /// longest run of `[A-Za-z0-9_]`, so write `${1}x` rather than `$1x`; unknown
    /// or non-participating groups expand to "". Captured bytes are decoded as
    /// lossy UTF-8. Returns `None` if there is no match.
    pub fn expand(&self, data: &[u8], template: &str) -> Option<String> {
        let mut out = Vec::with_capacity(template.len());
        match &self.inner {
            Inner::Regex { re, is_text } => {
                let caps = re.captures(data)?;
                expand_template(template, &mut out, |name| {
                    if *is_text {
                        // Text patterns are escaped literals: only group 0 exists.
                        return (name == "0")
                            .then(|| caps.get(0).map(|m| m.as_bytes()))
                            .flatten();
                    }
                    match name.parse::<usize>() {
                        Ok(i) => caps.get(i).map(|m| m.as_bytes()),
                        Err(_) => caps.name(name).map(|m| m.as_bytes()),
                    }
                });
            }
            Inner::Hex(pat) => {
                let s = find_hex(pat, data)?;
                let m = &data[s..s + pat.len()];
                expand_template(template, &mut out, |name| (name == "0").then_some(m));
            }
        }
        Some(String::from_utf8_lossy(&out).into_owned())
    }
}

/// Expand `$…` references in `template` into `out` using `lookup`.
fn expand_template<'a>(
    template: &str,
    out: &mut Vec<u8>,
    lookup: impl Fn(&str) -> Option<&'a [u8]>,
) {
    let t = template.as_bytes();
    let mut i = 0;
    while i < t.len() {
        if t[i] != b'$' {
            // Copy up to the next '$' in one go.
            let next = t[i..]
                .iter()
                .position(|&b| b == b'$')
                .map_or(t.len(), |p| i + p);
            out.extend_from_slice(&t[i..next]);
            i = next;
            continue;
        }
        // t[i] == '$'
        match t.get(i + 1) {
            Some(b'$') => {
                out.push(b'$');
                i += 2;
            }
            Some(b'{') => {
                match t[i + 2..].iter().position(|&b| b == b'}') {
                    Some(p) if p > 0 => {
                        // Braces may hold any name; template is valid UTF-8 and '{'/'}'
                        // are ASCII, so this slice is on char boundaries.
                        let name = &template[i + 2..i + 2 + p];
                        if let Some(v) = lookup(name) {
                            out.extend_from_slice(v);
                        }
                        i += 2 + p + 1;
                    }
                    _ => {
                        out.push(b'$');
                        i += 1;
                    }
                }
            }
            _ => {
                let n = t[i + 1..]
                    .iter()
                    .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
                    .count();
                if n == 0 {
                    out.push(b'$');
                    i += 1;
                } else {
                    let name = &template[i + 1..i + 1 + n];
                    if let Some(v) = lookup(name) {
                        out.extend_from_slice(v);
                    }
                    i += 1 + n;
                }
            }
        }
    }
}

/// First start index of `pat` (with `None` wildcards) in `data`.
fn find_hex(pat: &[Option<u8>], data: &[u8]) -> Option<usize> {
    if pat.is_empty() {
        return Some(0);
    }
    if data.len() < pat.len() {
        return None;
    }
    let last_start = data.len() - pat.len();
    // Anchor on the first concrete byte to skip quickly with `position`.
    let anchor = pat.iter().position(|b| b.is_some());
    let Some(a) = anchor else {
        return Some(0); // all wildcards: matches at 0 when long enough
    };
    let ab = pat[a].unwrap_or_default();
    let matches_at = |s: usize| {
        pat.iter()
            .zip(&data[s..s + pat.len()])
            .all(|(p, &d)| p.is_none_or(|p| p == d))
    };
    let mut s = 0;
    while s <= last_start {
        let p = data[s + a..=last_start + a].iter().position(|&b| b == ab)?;
        s += p;
        if matches_at(s) {
            return Some(s);
        }
        s += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ErrorCode;

    fn m(p: &str, k: MatchKind, cs: bool) -> Matcher {
        Matcher::new(p, k, cs).unwrap()
    }

    #[test]
    fn text_matching() {
        let t = m("ok", MatchKind::Text, false);
        assert!(t.is_match(b"say OK\r\n"));
        assert_eq!(t.find(b"say OK\r\n"), Some((4, 6)));
        let t = m("ok", MatchKind::Text, true);
        assert!(!t.is_match(b"say OK"));
        assert!(t.is_match(b"ok"));
        // Regex metacharacters are literal in text mode.
        let t = m("a.b(", MatchKind::Text, true);
        assert!(t.is_match(b"xa.b(y"));
        assert!(!t.is_match(b"xaXb(y"));
        // Unicode case folding (Vietnamese).
        let t = m("đèn", MatchKind::Text, false);
        assert!(t.is_match("ĐÈN BẬT".as_bytes()));
        // Invalid UTF-8 around the match: byte offsets are into the raw data.
        let t = m("AT", MatchKind::Text, true);
        assert_eq!(t.find(&[0xFF, 0xFE, b'A', b'T']), Some((2, 4)));
        // Empty pattern matches everything.
        assert_eq!(m("", MatchKind::Text, false).find(b"abc"), Some((0, 0)));
        assert!(m("", MatchKind::Text, false).is_match(b""));
    }

    #[test]
    fn regex_matching() {
        let r = m(r"temp=(\d+)", MatchKind::Regex, true);
        assert_eq!(r.find(b"x temp=25 y"), Some((2, 9)));
        assert!(!r.is_match(b"TEMP=25"));
        let r = m(r"temp=(\d+)", MatchKind::Regex, false);
        assert!(r.is_match(b"TEMP=25"));
        let e = Matcher::new("(", MatchKind::Regex, true).unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidInput);
        // Regex on binary data does not panic.
        assert!(r.find(&[0xFF; 100]).is_none());
    }

    #[test]
    fn hex_matching() {
        let h = m("0D 0A", MatchKind::Hex, false);
        assert_eq!(h.find(b"abc\r\n"), Some((3, 5)));
        assert!(!h.is_match(b"abc\n"));
        let h = m("01 ?? 02", MatchKind::Hex, false);
        assert_eq!(h.find(&[0, 1, 1, 9, 2, 0]), Some((2, 5)));
        assert_eq!(h.find(&[1, 9]), None);
        let h = m("?? ??", MatchKind::Hex, false);
        assert_eq!(h.find(&[5]), None);
        assert_eq!(h.find(&[5, 6]), Some((0, 2)));
        let h = m("", MatchKind::Hex, false);
        assert_eq!(h.find(&[]), Some((0, 0)));
        let h = m("?? 03", MatchKind::Hex, false);
        assert_eq!(h.find(&[3, 3, 3]), Some((0, 2)));
        assert_eq!(h.find(&[3]), None);
        assert!(Matcher::new("0G", MatchKind::Hex, false).is_err());
        assert!(Matcher::new("0", MatchKind::Hex, false).is_err());
    }

    #[test]
    fn find_all_ranges() {
        let t = m("ab", MatchKind::Text, true);
        assert_eq!(t.find_all(b"abxab"), vec![(0, 2), (3, 5)]);
        let h = m("AA ??", MatchKind::Hex, false);
        assert_eq!(h.find_all(&[0xAA, 0xAA, 0xAA, 1]), vec![(0, 2), (2, 4)]);
        assert!(m("", MatchKind::Text, true).find_all(b"abc").is_empty());
        assert!(m("", MatchKind::Hex, true).find_all(b"abc").is_empty());
    }

    #[test]
    fn expand_regex_captures() {
        let r = m(r"(?P<cmd>\w+)=(\d+)", MatchKind::Regex, true);
        assert_eq!(
            r.expand(b"set temp=25;", "ACK ${cmd} $2 [$0] $$ ${1}x $9 $")
                .as_deref(),
            Some("ACK temp 25 [temp=25] $ tempx  $")
        );
        // `$1x` is the group named "1x" (regex crate semantics) → empty.
        assert_eq!(r.expand(b"a=1", "$1x|").as_deref(), Some("|"));
        assert_eq!(r.expand(b"nothing", "$0"), None);
        // Unterminated brace stays literal.
        assert_eq!(r.expand(b"a=1", "${cmd").as_deref(), Some("${cmd"));
        assert_eq!(r.expand(b"a=1", "${}").as_deref(), Some("${}"));
    }

    #[test]
    fn expand_text_and_hex() {
        let t = m("ping", MatchKind::Text, false);
        assert_eq!(
            t.expand(b"PING!", "pong:$0:$1").as_deref(),
            Some("pong:PING:")
        );
        let h = m("41 ??", MatchKind::Hex, false);
        assert_eq!(h.expand(b"xABy", "[${0}]").as_deref(), Some("[AB]"));
        assert_eq!(h.expand(b"xy", "$0"), None);
        // Template with non-ASCII text is preserved.
        assert_eq!(
            t.expand(b"ping", "đã nhận $0 ✓").as_deref(),
            Some("đã nhận ping ✓")
        );
    }

    #[test]
    fn random_bytes_never_panic() {
        let ms = [
            m("ab", MatchKind::Text, false),
            m(r"(\d+)\s*", MatchKind::Regex, false),
            m("?? 00 ??", MatchKind::Hex, false),
        ];
        let mut seed = 0xDEAD_BEEFu32;
        for n in 0..500 {
            let data: Vec<u8> = (0..n % 40)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    (seed % 4) as u8 * 0x3F
                })
                .collect();
            for x in &ms {
                let f = x.find(&data);
                if let Some((s, e)) = f {
                    assert!(s <= e && e <= data.len());
                }
                assert_eq!(x.is_match(&data), f.is_some());
                let _ = x.expand(&data, "$0 $1 ${x}");
                let _ = x.find_all(&data);
            }
        }
    }
}
