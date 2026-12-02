//! Property tests for the framer: random data, random chunking, random timing,
//! compared against a simple byte-at-a-time reference model.

use portlab_core::pipeline::framer::RawFrame;
use portlab_core::pipeline::Framer;
use portlab_core::{Framing, Timestamp, MAX_FRAME_LEN};

/// xorshift64* — deterministic, no external crates.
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
    /// Bytes from a small alphabet so delimiters occur often.
    fn bytes(&mut self, n: usize, alphabet: &[u8]) -> Vec<u8> {
        (0..n)
            .map(|_| alphabet[self.below(alphabet.len() as u64) as usize])
            .collect()
    }
    /// Random length in `0..max`, then [`Rng::bytes`].
    fn bytes_upto(&mut self, max: u64, alphabet: &[u8]) -> Vec<u8> {
        let n = self.below(max) as usize;
        self.bytes(n, alphabet)
    }
}

/// Split `data` into random chunks, each with its arrival timestamp.
fn chunk(rng: &mut Rng, data: &[u8], max_chunk: u64, max_gap_us: u64) -> Vec<(Timestamp, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut ts: Timestamp = 1_000_000;
    while i < data.len() {
        let n = (1 + rng.below(max_chunk)) as usize;
        let end = (i + n).min(data.len());
        out.push((ts, data[i..end].to_vec()));
        ts += rng.below(max_gap_us + 1);
        i = end;
    }
    out
}

/// Feed every chunk, then flush.
fn run(framing: Framing, chunks: &[(Timestamp, Vec<u8>)]) -> Vec<RawFrame> {
    let mut f = Framer::new(framing);
    let mut out = Vec::new();
    for (ts, c) in chunks {
        out.extend(f.push(c, *ts));
    }
    out.extend(f.flush());
    out
}

/// Byte-at-a-time reference for Delimiter/Length (no silence timeout).
fn reference(framing: &Framing, chunks: &[(Timestamp, Vec<u8>)]) -> Vec<RawFrame> {
    let mut out = Vec::new();
    let mut buf: Vec<u8> = Vec::new();
    let mut first_ts = 0;
    for (ts, c) in chunks {
        for &b in c {
            if buf.is_empty() {
                first_ts = *ts;
            }
            buf.push(b);
            match framing {
                Framing::Delimiter {
                    delimiter, include, ..
                } => {
                    if buf.ends_with(delimiter) {
                        let mut d = std::mem::take(&mut buf);
                        if !include {
                            d.truncate(d.len() - delimiter.len());
                        }
                        if !d.is_empty() {
                            out.push((first_ts, d));
                        }
                    } else if buf.len() >= MAX_FRAME_LEN {
                        out.push((first_ts, std::mem::take(&mut buf)));
                    }
                }
                Framing::Length { len, .. } => {
                    if buf.len() >= (*len).min(MAX_FRAME_LEN) {
                        out.push((first_ts, std::mem::take(&mut buf)));
                    }
                }
                _ => unreachable!(),
            }
        }
    }
    if !buf.is_empty() {
        out.push((first_ts, buf));
    }
    out
}

/// No empty or oversized frames; with a monotonic clock, timestamps never go back.
fn check_invariants(frames: &[RawFrame]) {
    check_sizes(frames);
    for w in frames.windows(2) {
        assert!(w[0].0 <= w[1].0, "timestamps out of order");
    }
}

fn check_sizes(frames: &[RawFrame]) {
    for (_, d) in frames {
        assert!(!d.is_empty(), "empty frame emitted");
        assert!(d.len() <= MAX_FRAME_LEN, "frame of {} bytes", d.len());
    }
}

#[test]
fn delimiter_matches_reference_under_random_chunking() {
    let mut rng = Rng(0x5EED_0001);
    let delims: [&[u8]; 5] = [b"\n", b"\r\n", b"ab", b"aab", b"\x00\x00\x00"];
    for iter in 0..400 {
        let d = delims[iter % delims.len()];
        let include = iter % 2 == 0;
        let data = rng.bytes_upto(600, b"ab\r\n\x00x");
        let framing = Framing::Delimiter {
            delimiter: d.to_vec(),
            include,
            timeout_ms: None,
        };
        let chunks = chunk(&mut rng, &data, 40, 10);
        let got = run(framing.clone(), &chunks);
        check_invariants(&got);
        assert_eq!(
            got,
            reference(&framing, &chunks),
            "delim {d:?} include {include}"
        );
        if include {
            let joined: Vec<u8> = got.iter().flat_map(|(_, d)| d.clone()).collect();
            assert_eq!(joined, data, "include=true must preserve every byte");
        }
    }
}

#[test]
fn delimiter_near_max_frame_len() {
    let mut rng = Rng(0x5EED_0002);
    for iter in 0..12 {
        let include = iter % 2 == 0;
        let d: &[u8] = if iter % 3 == 0 { b"\n" } else { b"\r\n" };
        // Long runs of filler with occasional delimiters around the cap.
        let mut data = Vec::new();
        for _ in 0..3 {
            let n = MAX_FRAME_LEN - 3 + rng.below(6) as usize;
            data.extend(std::iter::repeat_n(b'x', n));
            data.extend_from_slice(d);
        }
        let framing = Framing::Delimiter {
            delimiter: d.to_vec(),
            include,
            timeout_ms: None,
        };
        let chunks = chunk(&mut rng, &data, 9000, 5);
        let got = run(framing.clone(), &chunks);
        check_invariants(&got);
        assert_eq!(got, reference(&framing, &chunks));
    }
}

#[test]
fn length_matches_reference_under_random_chunking() {
    let mut rng = Rng(0x5EED_0003);
    for iter in 0..300 {
        let len = 1 + (iter % 17);
        let data = rng.bytes_upto(500, b"0123456789");
        let framing = Framing::Length {
            len,
            timeout_ms: None,
        };
        let chunks = chunk(&mut rng, &data, 30, 10);
        let got = run(framing.clone(), &chunks);
        check_invariants(&got);
        assert_eq!(got, reference(&framing, &chunks));
        assert!(got.iter().rev().skip(1).all(|(_, d)| d.len() == len));
    }
}

/// Reference for silence framing: chunks are merged while the gap to the
/// previous chunk is below the timeout.
fn silence_reference(timeout_us: u64, chunks: &[(Timestamp, Vec<u8>)]) -> Vec<RawFrame> {
    let mut out: Vec<RawFrame> = Vec::new();
    let mut last: Option<Timestamp> = None;
    for (ts, c) in chunks {
        let merge = matches!(last, Some(l) if ts.saturating_sub(l) < timeout_us);
        match out.last_mut() {
            Some((_, d)) if merge => d.extend_from_slice(c),
            _ => out.push((*ts, c.clone())),
        }
        last = Some(*ts);
    }
    out
}

#[test]
fn timeout_mode_timer_driven_and_late_timer_agree() {
    let mut rng = Rng(0x5EED_0004);
    for _ in 0..300 {
        let ms = 1 + rng.below(30);
        let data = rng.bytes_upto(400, b"abc");
        let chunks = chunk(&mut rng, &data, 20, 60_000);
        let framing = Framing::Timeout { ms };

        // 1) A driver that polls exactly at each deadline before the next push.
        let mut f = Framer::new(framing.clone());
        let mut timed = Vec::new();
        for (ts, c) in &chunks {
            while let Some(dl) = f.next_deadline() {
                if dl > *ts {
                    break;
                }
                if dl > 0 {
                    assert!(f.poll_timeout(dl - 1).is_none(), "early poll must not emit");
                }
                timed.extend(f.poll_timeout(dl));
            }
            timed.extend(f.push(c, *ts));
        }
        timed.extend(f.flush());

        // 2) A driver whose timer never fires: push-side split must give the same frames.
        let lazy = run(framing, &chunks);

        check_invariants(&timed);
        assert_eq!(timed, lazy);
        assert_eq!(timed, silence_reference(ms * 1000, &chunks));
    }
}

#[test]
fn delimiter_with_timeout_never_loses_bytes() {
    let mut rng = Rng(0x5EED_0005);
    for _ in 0..300 {
        let data = rng.bytes_upto(400, b"ab\n");
        let chunks = chunk(&mut rng, &data, 20, 40_000);
        let framing = Framing::Delimiter {
            delimiter: b"\n".to_vec(),
            include: true,
            timeout_ms: Some(1 + rng.below(30)),
        };
        let mut f = Framer::new(framing);
        let mut out = Vec::new();
        for (ts, c) in &chunks {
            if rng.below(2) == 0 {
                out.extend(f.poll_timeout(*ts));
            }
            out.extend(f.push(c, *ts));
            if let Some(dl) = f.next_deadline() {
                assert!(dl >= *ts);
            }
        }
        out.extend(f.flush());
        check_invariants(&out);
        let joined: Vec<u8> = out.iter().flat_map(|(_, d)| d.clone()).collect();
        assert_eq!(joined, data);
    }
}

#[test]
fn random_configs_and_inputs_never_panic() {
    let mut rng = Rng(0x5EED_0006);
    for _ in 0..2000 {
        let framing = match rng.below(4) {
            0 => Framing::None,
            1 => Framing::Timeout {
                ms: [0, 20, u64::MAX][rng.below(3) as usize],
            },
            2 => Framing::Delimiter {
                delimiter: rng.bytes_upto(4, b"\x00\xFFa"),
                include: rng.below(2) == 0,
                timeout_ms: [None, Some(0), Some(u64::MAX)][rng.below(3) as usize],
            },
            _ => Framing::Length {
                len: [0, 1, 3, usize::MAX][rng.below(4) as usize],
                timeout_ms: [None, Some(0), Some(u64::MAX)][rng.below(3) as usize],
            },
        };
        let mut f = Framer::new(framing);
        let mut total_in = 0usize;
        let mut total_out = 0usize;
        for _ in 0..rng.below(20) {
            let data = rng.bytes_upto(50, b"\x00\xFFa");
            let ts = [0, rng.next(), u64::MAX][rng.below(3) as usize];
            total_in += data.len();
            match rng.below(4) {
                0 => total_out += f.poll_timeout(ts).map_or(0, |(_, d)| d.len()),
                1 => {
                    let _ = f.next_deadline();
                }
                2 => f.set_framing(Framing::Length {
                    len: 2,
                    timeout_ms: None,
                }),
                _ => {}
            }
            let out = f.push(&data, ts);
            // Timestamps here jump around at random, so only sizes are checked.
            check_sizes(&out);
            total_out += out.iter().map(|(_, d)| d.len()).sum::<usize>();
        }
        total_out += f.flush().map_or(0, |(_, d)| d.len());
        // Bytes may only disappear as delimiters with include = false.
        assert!(total_out <= total_in);
    }
}
