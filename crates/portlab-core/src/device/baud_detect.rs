//! Baud-rate auto-detection: listen at each candidate rate and keep the one
//! whose bytes look most like text.
//!
//! At the wrong rate a UART mis-samples the bit stream: start bits land in the
//! middle of data, stop bits fail, and the result is high-bit noise, 0x00/0xFF
//! runs and invalid UTF-8. At the right rate a text protocol (logs, AT
//! responses, NMEA, JSON...) is almost entirely printable ASCII + CR/LF.
//! Binary protocols (Modbus RTU...) can't be detected this way; the result then
//! has a low confidence and the UI asks the user.

use crate::error::{Error, Result};
use crate::types::{BaudDetectRequest, BaudDetectResult, BaudScore, ErrorCode, Payload};
use std::io::{ErrorKind, Read, Write};
use std::time::{Duration, Instant};

/// Default candidates, most common first (also the tie-break order).
pub const DEFAULT_CANDIDATES: [u32; 11] = [
    115200, 9600, 57600, 38400, 19200, 230400, 460800, 921600, 4800, 2400, 1200,
];
/// Default listen time per candidate.
pub const DEFAULT_LISTEN_MS: u64 = 400;
const MIN_LISTEN_MS: u64 = 50;
const MAX_LISTEN_MS: u64 = 10_000;
/// Stop listening at a rate once this many bytes were collected.
const MAX_SAMPLE_BYTES: usize = 4096;
/// Bytes needed before a score is fully trusted (fewer bytes = lower weight).
const FULL_TRUST_BYTES: usize = 32;

/// Opens the port at each candidate rate (8N1), optionally writes the probe,
/// listens, and scores the received bytes with [`score_text`]. Runs the blocking
/// serial I/O on `spawn_blocking`. Port must not be open in a session.
///
/// Errors: empty port name / bad probe → `InvalidInput`; port missing, busy or
/// not permitted → the matching code (detection stops at the first such error).
/// A rate the driver rejects is skipped with a zero score.
pub async fn detect_baud(req: BaudDetectRequest) -> Result<BaudDetectResult> {
    let port = req.port.trim().to_string();
    if port.is_empty() {
        return Err(Error::invalid_input("no port selected"));
    }
    let candidates = normalize_candidates(req.candidates.as_deref());
    if candidates.is_empty() {
        return Err(Error::invalid_input("no valid baud rate candidates"));
    }
    let listen = Duration::from_millis(
        req.listen_ms
            .unwrap_or(DEFAULT_LISTEN_MS)
            .clamp(MIN_LISTEN_MS, MAX_LISTEN_MS),
    );
    let probe = encode_probe(req.probe.as_ref())?;

    let mut samples = Vec::with_capacity(candidates.len());
    for baud in candidates {
        let port = port.clone();
        let probe = probe.clone();
        let sampled = tokio::task::spawn_blocking(move || sample_at(&port, baud, &probe, listen))
            .await
            .map_err(|e| Error::other(format!("baud detection task failed: {e}")))?;
        match sampled {
            Ok(bytes) => samples.push((baud, bytes)),
            // The driver/OS does not support this rate: skip it.
            Err(e) if e.code == ErrorCode::InvalidConfig => {
                tracing::debug!("baud {baud} rejected by driver: {}", e.message);
                samples.push((baud, Vec::new()));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(evaluate(&samples))
}

/// Drops zero/duplicate rates, keeps order. `None` → [`DEFAULT_CANDIDATES`].
fn normalize_candidates(c: Option<&[u32]>) -> Vec<u32> {
    let src = c.unwrap_or(&DEFAULT_CANDIDATES);
    let mut out: Vec<u32> = Vec::with_capacity(src.len());
    for &b in src {
        if b > 0 && !out.contains(&b) {
            out.push(b);
        }
    }
    out
}

fn encode_probe(p: Option<&Payload>) -> Result<Vec<u8>> {
    match p {
        Some(p) if !p.data.is_empty() => crate::pipeline::encode_payload(p)
            .map_err(|e| Error::invalid_input(format!("probe: {}", e.message))),
        _ => Ok(Vec::new()),
    }
}

/// Blocking: open 8N1 at `baud`, flush stale input, write `probe`, collect bytes
/// for `listen`.
fn sample_at(port: &str, baud: u32, probe: &[u8], listen: Duration) -> Result<Vec<u8>> {
    let mut sp = serialport::new(port, baud)
        .data_bits(serialport::DataBits::Eight)
        .parity(serialport::Parity::None)
        .stop_bits(serialport::StopBits::One)
        .flow_control(serialport::FlowControl::None)
        .timeout(Duration::from_millis(20))
        .open()?;
    // Bytes buffered at the previous rate would pollute this sample.
    let _ = sp.clear(serialport::ClearBuffer::Input);
    if !probe.is_empty() {
        sp.write_all(probe)?;
        let _ = sp.flush();
    }
    let deadline = Instant::now() + listen;
    let mut out = Vec::new();
    let mut buf = [0u8; 512];
    while Instant::now() < deadline && out.len() < MAX_SAMPLE_BYTES {
        match sp.read(&mut buf) {
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(e) => return Err(e.into()),
        }
    }
    out.truncate(MAX_SAMPLE_BYTES);
    Ok(out)
}

/// Pure ranking step: scores every sample, picks the best, computes confidence.
///
/// Ranking uses `score × trust(bytes)` so a couple of lucky printable bytes
/// cannot beat a long stream of clean text; ties keep candidate order.
/// Confidence = best score × trust(bytes) × separation factor, where the
/// separation factor goes from 0.3 (runner-up equally good) to 1.0 (runner-up
/// scored nothing).
fn evaluate(samples: &[(u32, Vec<u8>)]) -> BaudDetectResult {
    let scores: Vec<BaudScore> = samples
        .iter()
        .map(|(baud, bytes)| BaudScore {
            baud: *baud,
            score: score_text(bytes),
            bytes: bytes.len(),
        })
        .collect();
    let weighted = |s: &BaudScore| s.score * trust(s.bytes);

    let mut best: Option<usize> = None;
    for (i, s) in scores.iter().enumerate() {
        if s.bytes == 0 {
            continue;
        }
        if best.is_none_or(|b| weighted(s) > weighted(&scores[b])) {
            best = Some(i);
        }
    }
    let Some(best) = best else {
        return BaudDetectResult {
            baud: None,
            confidence: 0.0,
            scores,
        };
    };
    let best_w = weighted(&scores[best]);
    let runner_w = scores
        .iter()
        .enumerate()
        .filter(|(i, s)| *i != best && s.bytes > 0)
        .map(|(_, s)| weighted(s))
        .fold(0.0f32, f32::max);
    let separation = if best_w > 0.0 {
        ((best_w - runner_w) / best_w).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let confidence = (best_w * (0.3 + 0.7 * separation)).clamp(0.0, 1.0);
    BaudDetectResult {
        baud: Some(scores[best].baud),
        confidence,
        scores,
    }
}

/// 0..1 weight for how much a sample of `n` bytes can be trusted.
fn trust(n: usize) -> f32 {
    (n as f32 / FULL_TRUST_BYTES as f32).min(1.0).sqrt()
}

/// 0.0..=1.0 — how much `bytes` look like real text/protocol at the right rate:
/// printable ASCII, CR/LF/TAB, valid UTF-8 sequences score high; framing garbage
/// (0x00/0xFF runs, high-bit noise) scores low. Empty input = 0.0.
///
/// The input is split into tokens (one ASCII byte, or one valid multi-byte
/// UTF-8 sequence, or one invalid byte). Text tokens get a credit per byte:
/// letters/digits/space/common punctuation and CR/LF/TAB = 1, rare symbols
/// (`^ ` ~ | { } \`) = 0.7, ESC (ANSI colours) = 0.8, multi-byte UTF-8 = 1.
/// Real text comes in runs (lines), while mis-sampled bytes are only printable by
/// chance and scattered, so a run of `n` text tokens gets `n / 8` of its credit
/// (full credit from 8 tokens on, at least a quarter); runs without any ASCII
/// byte always get a quarter. Other control bytes = 0.2; lone high-bit bytes, invalid UTF-8,
/// NUL, DEL, 0xFF = 0. Bytes inside a run of ≥2 NUL or 0xFF bytes additionally
/// cost 0.5 each (idle-line / break garbage).
pub fn score_text(bytes: &[u8]) -> f32 {
    if bytes.is_empty() {
        return 0.0;
    }
    let mut credit = 0.0f32;
    let mut penalty = 0.0f32;
    // Current run of text tokens: (credit, token count, contains ASCII).
    let mut run = (0.0f32, 0usize, false);
    let close_run = |run: &mut (f32, usize, bool), credit: &mut f32| {
        let (c, n, ascii) = *run;
        let factor = if ascii {
            (n as f32 / FULL_TEXT_RUN as f32).clamp(0.25, 1.0)
        } else {
            0.25
        };
        *credit += c * factor;
        *run = (0.0, 0, false);
    };
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == 0x00 || b == 0xFF {
            close_run(&mut run, &mut credit);
            let same = bytes[i..].iter().take_while(|&&x| x == b).count();
            if same >= 2 {
                penalty += 0.5 * same as f32;
            }
            i += same;
            continue;
        }
        let (len, weight, ascii) = if b < 0x80 {
            (1, ascii_credit(b), true)
        } else {
            match utf8_sequence_len(&bytes[i..]) {
                0 => (1, 0.0, false),
                n => (n, n as f32, false),
            }
        };
        if weight >= 0.7 * len as f32 {
            run.0 += weight;
            run.1 += 1;
            run.2 |= ascii;
        } else {
            close_run(&mut run, &mut credit);
            credit += weight;
        }
        i += len;
    }
    close_run(&mut run, &mut credit);
    ((credit - penalty) / bytes.len() as f32).clamp(0.0, 1.0)
}

/// Consecutive text tokens needed for full credit (shorter runs get
/// proportionally less, at least a quarter).
const FULL_TEXT_RUN: usize = 8;

fn ascii_credit(b: u8) -> f32 {
    match b {
        b'\r' | b'\n' | b'\t' => 1.0,
        b'^' | b'`' | b'~' | b'|' | b'{' | b'}' | b'\\' => 0.7,
        0x20..=0x7E => 1.0,
        0x1B => 0.8,
        0x7F => 0.0,
        _ => 0.2,
    }
}

/// Length of a valid UTF-8 multi-byte sequence starting at `s[0]`, or 0.
fn utf8_sequence_len(s: &[u8]) -> usize {
    let len = match s[0] {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return 0,
    };
    if s.len() < len {
        return 0;
    }
    match std::str::from_utf8(&s[..len]) {
        Ok(_) => len,
        Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Simulates a UART link: `data` is transmitted 8N1 at `tx_baud` (with
    /// `gap_bits` idle bits between bytes) and received by a 16× oversampling
    /// UART at `rx_baud`. Framing errors still deliver the byte, like most drivers.
    fn simulate_uart(data: &[u8], tx_baud: u32, rx_baud: u32, gap_bits: usize) -> Vec<u8> {
        // Line level per TX bit: idle (1) lead-in, then frames.
        let mut bits: Vec<bool> = vec![true; 20];
        for &byte in data {
            bits.push(false); // start
            for k in 0..8 {
                bits.push(byte >> k & 1 == 1);
            }
            bits.push(true); // stop
            bits.extend(std::iter::repeat_n(true, gap_bits));
        }
        bits.extend(std::iter::repeat_n(true, 40));
        let total_t = bits.len() as f64 / tx_baud as f64;
        let level = |t: f64| -> bool {
            let idx = (t * tx_baud as f64) as usize;
            bits.get(idx).copied().unwrap_or(true)
        };
        let rx_bit = 1.0 / rx_baud as f64;
        let step = rx_bit / 16.0;
        let mut out = Vec::new();
        let mut t = 0.0;
        let mut prev = true;
        while t < total_t {
            let cur = level(t);
            if prev && !cur {
                // Falling edge: start bit. Sample mid-bit.
                let mut byte = 0u8;
                for k in 0..8 {
                    if level(t + rx_bit * (1.5 + k as f64)) {
                        byte |= 1 << k;
                    }
                }
                out.push(byte);
                // Resume hunting after the middle of the stop bit.
                t += rx_bit * 9.5;
                prev = level(t);
                continue;
            }
            prev = cur;
            t += step;
        }
        out
    }

    const LOG: &str =
        "ets Jun  8 2016 00:22:57\r\nrst:0x1 (POWERON_RESET),boot:0x13 (SPI_FAST_FLASH_BOOT)\r\n\
configsip: 0, SPIWP:0xee\r\nmode:DIO, clock div:1\r\nload:0x3fff0030,len:1344\r\n\
I (29) boot: ESP-IDF v5.1 2nd stage bootloader\r\nI (29) boot: compile time 12:00:00\r\n\
WiFi connected, IP: 192.168.1.42\r\nNhiệt độ: 25.3°C, độ ẩm: 61%\r\n";

    #[test]
    fn score_real_text_high() {
        assert!(
            score_text(LOG.as_bytes()) > 0.97,
            "{}",
            score_text(LOG.as_bytes())
        );
        assert_eq!(score_text(b"\r\nOK\r\n\r\nOK\r\n"), 1.0);
        // A lone short reply is plausible but not conclusive.
        assert!(score_text(b"OK\r\n") >= 0.5);
        let nmea = b"$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47\r\n";
        assert!(score_text(nmea) > 0.95);
        // ANSI colours are still text.
        assert!(score_text(b"\x1b[32mI (29) boot: ok\x1b[0m\r\n") > 0.9);
    }

    #[test]
    fn score_garbage_low() {
        assert_eq!(score_text(&[]), 0.0);
        assert_eq!(score_text(&[0u8; 64]), 0.0);
        assert_eq!(score_text(&[0xFFu8; 64]), 0.0);
        let noise: Vec<u8> = (0..256u32).map(|i| (i * 167 + 13) as u8 | 0x80).collect();
        assert!(score_text(&noise) < 0.2, "{}", score_text(&noise));
        // Invalid UTF-8 (lone continuation / truncated sequences).
        assert!(score_text(&[0x80, 0xBF, 0xC3, 0x28, 0xE2, 0x82]) < 0.3);
    }

    #[test]
    fn score_wrong_baud_simulation() {
        let text = LOG.as_bytes();
        let right = simulate_uart(text, 115200, 115200, 0);
        assert_eq!(right, text, "simulator must be lossless at the right rate");
        let right_score = score_text(&right);
        for wrong in [9600, 19200, 38400, 57600, 230400, 460800, 921600] {
            let rx = simulate_uart(text, 115200, wrong, 0);
            let s = score_text(&rx);
            assert!(
                s < 0.4 && s < right_score - 0.5,
                "rx at {wrong}: score {s} too close to {right_score}"
            );
        }
        // Device at 9600, listening faster/slower.
        let text9600 = b"$GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W*6A\r\n";
        for wrong in [4800, 19200, 115200] {
            let s = score_text(&simulate_uart(text9600, 9600, wrong, 2));
            assert!(s < 0.45, "rx at {wrong}: {s}");
        }
    }

    #[test]
    fn evaluate_picks_right_rate() {
        let text = LOG.as_bytes();
        let samples: Vec<(u32, Vec<u8>)> = DEFAULT_CANDIDATES
            .iter()
            .map(|&b| (b, simulate_uart(text, 115200, b, 1)))
            .collect();
        let r = evaluate(&samples);
        assert_eq!(r.baud, Some(115200));
        assert!(r.confidence > 0.75, "confidence {}", r.confidence);
        assert_eq!(r.scores.len(), DEFAULT_CANDIDATES.len());

        let samples: Vec<(u32, Vec<u8>)> = DEFAULT_CANDIDATES
            .iter()
            .map(|&b| (b, simulate_uart(text, 57600, b, 3)))
            .collect();
        assert_eq!(evaluate(&samples).baud, Some(57600));
    }

    #[test]
    fn evaluate_nothing_received() {
        let samples = vec![(115200, vec![]), (9600, vec![])];
        let r = evaluate(&samples);
        assert_eq!(r.baud, None);
        assert_eq!(r.confidence, 0.0);
        assert_eq!(r.scores.len(), 2);
        assert!(r.scores.iter().all(|s| s.bytes == 0 && s.score == 0.0));
    }

    #[test]
    fn evaluate_few_bytes_low_confidence() {
        // Two lucky bytes must not beat a long clean stream, and alone give low confidence.
        let samples = vec![(9600, b"ok".to_vec()), (115200, LOG.as_bytes().to_vec())];
        assert_eq!(evaluate(&samples).baud, Some(115200));
        let r = evaluate(&[(9600, b"ok".to_vec())]);
        assert_eq!(r.baud, Some(9600));
        assert!(r.confidence < 0.3, "{}", r.confidence);
        // Equal candidates → low confidence, first one wins.
        let r = evaluate(&[
            (115200, b"OK\r\nOK\r\n".repeat(8)),
            (9600, b"OK\r\nOK\r\n".repeat(8)),
        ]);
        assert_eq!(r.baud, Some(115200));
        assert!(r.confidence <= 0.31);
    }

    #[test]
    fn candidates_normalized() {
        assert_eq!(normalize_candidates(None), DEFAULT_CANDIDATES.to_vec());
        assert_eq!(
            normalize_candidates(Some(&[0, 9600, 9600, 300])),
            vec![9600, 300]
        );
        assert!(normalize_candidates(Some(&[])).is_empty());
    }

    #[test]
    fn probe_is_encoded() {
        use crate::types::{DataFormat, LineEnding};
        let p = Payload {
            data: "AT".into(),
            format: DataFormat::Ascii,
            line_ending: LineEnding::Crlf,
            ..Default::default()
        };
        assert_eq!(encode_probe(Some(&p)).unwrap(), b"AT\r\n");
        assert!(encode_probe(None).unwrap().is_empty());
        let bad = Payload {
            data: "zz".into(),
            format: DataFormat::Hex,
            ..Default::default()
        };
        assert_eq!(
            encode_probe(Some(&bad)).unwrap_err().code,
            ErrorCode::InvalidInput
        );
    }

    #[tokio::test]
    async fn detect_rejects_bad_requests() {
        let req = |port: &str, c: Option<Vec<u32>>| BaudDetectRequest {
            port: port.into(),
            candidates: c,
            probe: None,
            listen_ms: Some(50),
        };
        let e = detect_baud(req("  ", None)).await.unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidInput);
        let e = detect_baud(req("/dev/null-port", Some(vec![0])))
            .await
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidInput);
        let e = detect_baud(req("/dev/portlab-does-not-exist", None))
            .await
            .unwrap_err();
        assert_ne!(e.code, ErrorCode::InvalidInput);
    }
}
