//! Stream → frame grouping.
//!
//! # Timer contract (for the session driver)
//!
//! - Call [`Framer::push`] with every read chunk and the time it arrived.
//! - After every `push`/`poll_timeout`, ask [`Framer::next_deadline`]. If it is
//!   `Some(t)`, arm a timer for `t` and call [`Framer::poll_timeout`]`(now)` when it
//!   fires (or earlier — an early poll simply returns `None`).
//! - The deadline is always `last byte time + silence timeout`, so every new byte
//!   pushes it further out.
//! - A late timer is harmless: if a `push` arrives after the pending frame's
//!   silence window already elapsed, the pending bytes are emitted as their own
//!   frame before the new bytes are processed.
//! - Before changing the framing or closing the session, call [`Framer::flush`].
//!
//! # Rules
//!
//! - Frame timestamp = arrival time of its first byte.
//! - No frame is ever longer than [`MAX_FRAME_LEN`]; longer runs are cut early.
//!   In delimiter mode a delimiter is recognized only if it ends within the first
//!   `MAX_FRAME_LEN` pending bytes. Apart from silence timeouts, the frames
//!   produced never depend on how the input was split into `push` calls.
//! - Empty frames are never emitted (e.g. back-to-back delimiters with
//!   `include = false` produce nothing for the empty segment).
//! - `Delimiter` with an empty delimiter and `Length` with `len == 0` are invalid
//!   configs; they degrade to `None` (every chunk is a frame) instead of panicking.

use crate::types::{Framing, Timestamp, MAX_FRAME_LEN};

/// Effective framing rule (validated/normalized form of [`Framing`]).
#[derive(Debug, Clone)]
enum Mode {
    /// Every pushed chunk is a frame.
    Chunk,
    /// Flush on silence only.
    Silence,
    Delimiter {
        delim: Vec<u8>,
        include: bool,
    },
    Length {
        len: usize,
    },
}

/// Groups a byte stream into frames according to [`Framing`].
/// One Framer per (session, peer). Never produces frames longer than `MAX_FRAME_LEN`.
#[derive(Debug, Clone)]
pub struct Framer {
    mode: Mode,
    /// Silence timeout in µs. `None` = never flush on silence.
    timeout_us: Option<u64>,
    /// Pending bytes (never a complete frame between calls, except right after
    /// `set_framing` with unflushed data).
    buf: Vec<u8>,
    /// Arrival time of `buf[0]`.
    first_ts: Timestamp,
    /// Arrival time of the last byte in `buf`.
    last_ts: Timestamp,
    /// Delimiter mode: positions `< scan_from` in `buf` cannot start a delimiter.
    scan_from: usize,
}

/// (timestamp of first byte, data)
pub type RawFrame = (Timestamp, Vec<u8>);

fn normalize(framing: Framing) -> (Mode, Option<u64>) {
    let ms_to_us = |ms: u64| ms.saturating_mul(1000);
    match framing {
        Framing::None => (Mode::Chunk, None),
        Framing::Timeout { ms } => (Mode::Silence, Some(ms_to_us(ms))),
        Framing::Delimiter {
            delimiter,
            include,
            timeout_ms,
        } => {
            if delimiter.is_empty() {
                (Mode::Chunk, None)
            } else {
                (
                    Mode::Delimiter {
                        delim: delimiter,
                        include,
                    },
                    timeout_ms.map(ms_to_us),
                )
            }
        }
        Framing::Length { len, timeout_ms } => {
            if len == 0 {
                (Mode::Chunk, None)
            } else {
                (
                    Mode::Length {
                        len: len.min(MAX_FRAME_LEN),
                    },
                    timeout_ms.map(ms_to_us),
                )
            }
        }
    }
}

/// First index of `needle` (non-empty) in `hay`.
fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    let first = needle[0];
    if needle.len() == 1 {
        return hay.iter().position(|&b| b == first);
    }
    if hay.len() < needle.len() {
        return None;
    }
    let last_start = hay.len() - needle.len();
    let mut i = 0;
    while i <= last_start {
        let p = hay[i..=last_start].iter().position(|&b| b == first)? + i;
        if &hay[p..p + needle.len()] == needle {
            return Some(p);
        }
        i = p + 1;
    }
    None
}

impl Framer {
    pub fn new(framing: Framing) -> Self {
        let (mode, timeout_us) = normalize(framing);
        Self {
            mode,
            timeout_us,
            buf: Vec::new(),
            first_ts: 0,
            last_ts: 0,
            scan_from: 0,
        }
    }

    /// Change mode; pending bytes are flushed by the caller beforehand via `flush()`.
    ///
    /// If bytes are still pending they are kept and re-examined under the new
    /// rules on the next `push` (in `None` mode they become due immediately via
    /// `next_deadline`/`poll_timeout`).
    pub fn set_framing(&mut self, framing: Framing) {
        let (mode, timeout_us) = normalize(framing);
        self.mode = mode;
        self.timeout_us = timeout_us;
        self.scan_from = 0;
    }

    /// Feed bytes that arrived at `ts`. Returns frames completed by these bytes.
    pub fn push(&mut self, data: &[u8], ts: Timestamp) -> Vec<RawFrame> {
        let mut out = Vec::new();
        if data.is_empty() {
            return out;
        }
        // Pending bytes whose silence window elapsed before these bytes arrived
        // form their own frame (covers a late timer). Chunk mode never merges.
        if !self.buf.is_empty() {
            let elapsed = match self.mode {
                Mode::Chunk => true,
                _ => self
                    .timeout_us
                    .is_some_and(|t| ts >= self.last_ts.saturating_add(t)),
            };
            if elapsed {
                out.extend(self.flush());
            }
        }

        if let Mode::Chunk = self.mode {
            for chunk in data.chunks(MAX_FRAME_LEN) {
                out.push((ts, chunk.to_vec()));
            }
            return out;
        }

        let old_len = self.buf.len();
        if old_len == 0 {
            self.first_ts = ts;
        }
        self.last_ts = ts;
        self.buf.extend_from_slice(data);

        // Cut frames off the front of `buf`, tracking a cursor so a large push with
        // many small frames stays linear (one compaction at the end).
        let mut start = 0usize;
        let mut frame_ts = self.first_ts;
        loop {
            let rest = &self.buf[start..];
            if rest.is_empty() {
                break;
            }
            // (frame data length, bytes consumed)
            let cut: Option<(usize, usize)> = match &self.mode {
                // Chunk mode returned above; Silence only cuts at the length cap.
                Mode::Chunk | Mode::Silence => None,
                Mode::Delimiter { delim, include } => {
                    let from = self.scan_from.saturating_sub(start).min(rest.len());
                    match find(&rest[from..], delim) {
                        Some(p) => {
                            let p = from + p;
                            let end = p + delim.len();
                            // A delimiter only counts if it completes within the
                            // first MAX_FRAME_LEN bytes; otherwise the cap below cuts
                            // first. This keeps results independent of chunking.
                            if end <= MAX_FRAME_LEN {
                                Some((if *include { end } else { p }, end))
                            } else {
                                None
                            }
                        }
                        None => {
                            // Next search may start where a delimiter could still begin.
                            self.scan_from = start + rest.len().saturating_sub(delim.len() - 1);
                            None
                        }
                    }
                }
                Mode::Length { len } => (rest.len() >= *len).then_some((*len, *len)),
            };
            let cut = cut.or_else(|| {
                (rest.len() >= MAX_FRAME_LEN).then_some((MAX_FRAME_LEN, MAX_FRAME_LEN))
            });
            let Some((frame_len, consumed)) = cut else {
                break;
            };
            if frame_len > 0 {
                out.push((frame_ts, rest[..frame_len].to_vec()));
            }
            start += consumed;
            self.scan_from = start;
            // Bytes after a cut always belong to this push (the pending buffer
            // never holds a complete frame), so they arrived at `ts`.
            frame_ts = ts;
        }

        if start > 0 {
            self.buf.drain(..start);
            self.scan_from = self.scan_from.saturating_sub(start);
            self.first_ts = frame_ts;
        }
        if self.buf.is_empty() {
            self.scan_from = 0;
        }
        out
    }

    /// Returns the pending frame if its silence timeout elapsed at `now`.
    pub fn poll_timeout(&mut self, now: Timestamp) -> Option<RawFrame> {
        match self.next_deadline() {
            Some(deadline) if now >= deadline => self.flush(),
            _ => None,
        }
    }

    /// When `poll_timeout` should next be called (None = nothing pending / no timeout).
    pub fn next_deadline(&self) -> Option<Timestamp> {
        if self.buf.is_empty() {
            return None;
        }
        match self.mode {
            // Only reachable with data left over from `set_framing`: due now.
            Mode::Chunk => Some(self.last_ts),
            _ => self.timeout_us.map(|t| self.last_ts.saturating_add(t)),
        }
    }

    /// Emit whatever is pending.
    pub fn flush(&mut self) -> Option<RawFrame> {
        self.scan_from = 0;
        if self.buf.is_empty() {
            return None;
        }
        Some((self.first_ts, std::mem::take(&mut self.buf)))
    }

    /// Number of bytes waiting for the frame to complete.
    pub fn pending_len(&self) -> usize {
        self.buf.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delim(d: &[u8], include: bool, timeout_ms: Option<u64>) -> Framer {
        Framer::new(Framing::Delimiter {
            delimiter: d.to_vec(),
            include,
            timeout_ms,
        })
    }

    fn data(frames: &[RawFrame]) -> Vec<&[u8]> {
        frames.iter().map(|(_, d)| d.as_slice()).collect()
    }

    #[test]
    fn none_mode_each_chunk_is_a_frame() {
        let mut f = Framer::new(Framing::None);
        assert_eq!(f.push(b"abc", 10), vec![(10, b"abc".to_vec())]);
        assert_eq!(f.push(b"", 11), vec![]);
        assert_eq!(f.next_deadline(), None);
        assert_eq!(f.poll_timeout(u64::MAX), None);
        assert_eq!(f.flush(), None);
        let big = vec![7u8; MAX_FRAME_LEN * 2 + 5];
        let out = f.push(&big, 20);
        assert_eq!(
            out.iter().map(|(_, d)| d.len()).collect::<Vec<_>>(),
            vec![MAX_FRAME_LEN, MAX_FRAME_LEN, 5]
        );
        assert!(out.iter().all(|(t, _)| *t == 20));
    }

    #[test]
    fn timeout_mode() {
        let mut f = Framer::new(Framing::Timeout { ms: 20 });
        assert!(f.push(b"AB", 1_000).is_empty());
        assert_eq!(f.next_deadline(), Some(21_000));
        assert!(f.push(b"C", 15_000).is_empty());
        assert_eq!(f.next_deadline(), Some(35_000));
        assert_eq!(f.poll_timeout(34_999), None);
        assert_eq!(f.poll_timeout(35_000), Some((1_000, b"ABC".to_vec())));
        assert_eq!(f.next_deadline(), None);
        assert_eq!(f.poll_timeout(99_999), None);
    }

    #[test]
    fn late_timer_splits_on_push() {
        let mut f = Framer::new(Framing::Timeout { ms: 20 });
        assert!(f.push(b"one", 0).is_empty());
        // Timer did not fire; next bytes arrive after the silence window.
        assert_eq!(f.push(b"two", 20_000), vec![(0, b"one".to_vec())]);
        assert_eq!(f.flush(), Some((20_000, b"two".to_vec())));
        // Clock going backwards does not split or panic.
        assert!(f.push(b"x", 100).is_empty());
        assert!(f.push(b"y", 50).is_empty());
        assert_eq!(f.flush(), Some((100, b"xy".to_vec())));
    }

    #[test]
    fn timeout_mode_caps_at_max_len() {
        let mut f = Framer::new(Framing::Timeout { ms: 20 });
        assert!(f.push(&vec![1; MAX_FRAME_LEN - 1], 5).is_empty());
        let out = f.push(&[2, 3, 4], 6);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, 5);
        assert_eq!(out[0].1.len(), MAX_FRAME_LEN);
        assert_eq!(f.flush(), Some((6, vec![3, 4])));
    }

    #[test]
    fn delimiter_basic_include_and_exclude() {
        let mut f = delim(b"\r\n", true, None);
        let out = f.push(b"OK\r\nERR\r\npart", 1);
        assert_eq!(data(&out), vec![b"OK\r\n".as_slice(), b"ERR\r\n"]);
        assert_eq!(f.next_deadline(), None);
        assert_eq!(f.flush(), Some((1, b"part".to_vec())));

        let mut f = delim(b"\r\n", false, None);
        let out = f.push(b"OK\r\n\r\nX\r\n", 1);
        // The empty line between the delimiters is not emitted.
        assert_eq!(data(&out), vec![b"OK".as_slice(), b"X"]);
    }

    #[test]
    fn delimiter_spanning_pushes() {
        let mut f = delim(b"END", true, None);
        assert!(f.push(b"helloE", 1).is_empty());
        assert!(f.push(b"N", 2).is_empty());
        let out = f.push(b"Dworld", 3);
        assert_eq!(out, vec![(1, b"helloEND".to_vec())]);
        assert_eq!(f.flush(), Some((3, b"world".to_vec())));

        // Byte-at-a-time with overlapping prefix ("EEND").
        let mut f = delim(b"END", false, None);
        let mut frames = Vec::new();
        for (i, b) in b"aEENDbENENDc".iter().enumerate() {
            frames.extend(f.push(&[*b], i as u64));
        }
        assert_eq!(frames, vec![(0, b"aE".to_vec()), (5, b"bEN".to_vec())]);
        assert_eq!(f.flush(), Some((11, b"c".to_vec())));
    }

    #[test]
    fn delimiter_timestamps_of_following_frames() {
        let mut f = delim(b"\n", true, None);
        assert!(f.push(b"ab", 100).is_empty());
        let out = f.push(b"c\nd\ne", 200);
        assert_eq!(out, vec![(100, b"abc\n".to_vec()), (200, b"d\n".to_vec())]);
        assert_eq!(f.flush(), Some((200, b"e".to_vec())));
    }

    #[test]
    fn delimiter_with_silence_timeout() {
        let mut f = delim(b"\n", true, Some(50));
        assert!(f.push(b"partial", 0).is_empty());
        assert_eq!(f.next_deadline(), Some(50_000));
        assert_eq!(f.poll_timeout(50_000), Some((0, b"partial".to_vec())));
        // Late timer: split before the new bytes.
        assert!(f.push(b"a", 100_000).is_empty());
        let out = f.push(b"b\n", 200_000);
        assert_eq!(
            out,
            vec![(100_000, b"a".to_vec()), (200_000, b"b\n".to_vec())]
        );
        assert_eq!(f.next_deadline(), None);
    }

    #[test]
    fn delimiter_caps_at_max_len() {
        let mut f = delim(b"\n", true, None);
        let out = f.push(&vec![b'x'; MAX_FRAME_LEN + 10], 1);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1.len(), MAX_FRAME_LEN);
        let out = f.push(b"\n", 2);
        assert_eq!(out, vec![(1, [vec![b'x'; 10], b"\n".to_vec()].concat())]);
        // Exactly MAX including delimiter is allowed as one frame.
        let mut payload = vec![b'y'; MAX_FRAME_LEN - 1];
        payload.push(b'\n');
        let out = f.push(&payload, 3);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1.len(), MAX_FRAME_LEN);
        assert_eq!(f.pending_len(), 0);
    }

    #[test]
    fn length_mode() {
        let mut f = Framer::new(Framing::Length {
            len: 4,
            timeout_ms: None,
        });
        assert!(f.push(b"ab", 1).is_empty());
        let out = f.push(b"cdefghij", 2);
        assert_eq!(out, vec![(1, b"abcd".to_vec()), (2, b"efgh".to_vec())]);
        assert_eq!(f.next_deadline(), None);
        assert_eq!(f.poll_timeout(u64::MAX), None);
        assert_eq!(f.flush(), Some((2, b"ij".to_vec())));

        let mut f = Framer::new(Framing::Length {
            len: 4,
            timeout_ms: Some(10),
        });
        assert!(f.push(b"ab", 1_000).is_empty());
        assert_eq!(f.next_deadline(), Some(11_000));
        assert_eq!(f.poll_timeout(11_000), Some((1_000, b"ab".to_vec())));
    }

    #[test]
    fn length_mode_huge_len_is_capped() {
        let mut f = Framer::new(Framing::Length {
            len: usize::MAX,
            timeout_ms: None,
        });
        let out = f.push(&vec![0; MAX_FRAME_LEN + 1], 1);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1.len(), MAX_FRAME_LEN);
    }

    #[test]
    fn invalid_configs_degrade_to_chunks() {
        let mut f = delim(b"", true, Some(5));
        assert_eq!(f.push(b"ab", 1), vec![(1, b"ab".to_vec())]);
        let mut f = Framer::new(Framing::Length {
            len: 0,
            timeout_ms: None,
        });
        assert_eq!(f.push(b"ab", 1), vec![(1, b"ab".to_vec())]);
        let mut f = Framer::new(Framing::Timeout { ms: u64::MAX });
        assert!(f.push(b"ab", u64::MAX - 1).is_empty());
        assert_eq!(f.next_deadline(), Some(u64::MAX));
    }

    #[test]
    fn set_framing_with_pending_data_is_not_lost() {
        let mut f = Framer::new(Framing::Timeout { ms: 20 });
        assert!(f.push(b"abc\ndef", 1).is_empty());
        f.set_framing(Framing::Delimiter {
            delimiter: b"\n".to_vec(),
            include: false,
            timeout_ms: None,
        });
        let out = f.push(b"g\n", 2);
        assert_eq!(out, vec![(1, b"abc".to_vec()), (2, b"defg".to_vec())]);

        let mut f = Framer::new(Framing::Timeout { ms: 20 });
        assert!(f.push(b"xyz", 7).is_empty());
        f.set_framing(Framing::None);
        assert_eq!(f.next_deadline(), Some(7));
        assert_eq!(f.poll_timeout(7), Some((7, b"xyz".to_vec())));

        let mut f = Framer::new(Framing::Timeout { ms: 20 });
        assert!(f.push(b"xyz", 7).is_empty());
        f.set_framing(Framing::None);
        assert_eq!(
            f.push(b"new", 8),
            vec![(7, b"xyz".to_vec()), (8, b"new".to_vec())]
        );
    }

    #[test]
    fn many_small_frames_in_one_push_is_fast() {
        let mut f = delim(b"\n", true, None);
        let big: Vec<u8> = b"0123456789\n".repeat(200_000);
        let t = std::time::Instant::now();
        let out = f.push(&big, 1);
        assert_eq!(out.len(), 200_000);
        assert!(t.elapsed().as_secs() < 5);
    }
}
