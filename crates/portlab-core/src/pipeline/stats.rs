//! Per-session traffic counters with a sliding ~1 s byte-rate window.

use crate::types::{Stats, Timestamp};

/// Width of one rate bucket in µs.
const BUCKET_US: u64 = 100_000;
/// Number of buckets: BUCKETS × BUCKET_US = 1 s window.
const BUCKETS: usize = 10;

#[derive(Debug, Default, Clone, Copy)]
struct Bucket {
    /// `now / BUCKET_US` of the slot this bucket currently holds.
    slot: u64,
    tx: u64,
    rx: u64,
}

/// Counters + rolling ~1s byte rates. Cheap to update on every chunk.
///
/// Rates are computed from 10 buckets of 100 ms: the bytes recorded in the
/// current and previous 9 buckets divided by the time they span
/// (0.9–1.0 s), so a steady stream reads a steady rate and a stopped stream
/// drops to 0 within a second. Timestamps far in the past (clock jumps) only
/// affect the rate, never the counters.
#[derive(Debug, Default, Clone)]
pub struct StatsTracker {
    tx_bytes: u64,
    rx_bytes: u64,
    tx_frames: u64,
    rx_frames: u64,
    errors: u64,
    buckets: [Bucket; BUCKETS],
}

impl StatsTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_tx(&mut self, bytes: usize, frames: u64, now: Timestamp) {
        self.tx_bytes = self.tx_bytes.saturating_add(bytes as u64);
        self.tx_frames = self.tx_frames.saturating_add(frames);
        if let Some(b) = self.bucket_mut(now) {
            b.tx = b.tx.saturating_add(bytes as u64);
        }
    }

    pub fn record_rx(&mut self, bytes: usize, frames: u64, now: Timestamp) {
        self.rx_bytes = self.rx_bytes.saturating_add(bytes as u64);
        self.rx_frames = self.rx_frames.saturating_add(frames);
        if let Some(b) = self.bucket_mut(now) {
            b.rx = b.rx.saturating_add(bytes as u64);
        }
    }

    pub fn record_error(&mut self) {
        self.errors = self.errors.saturating_add(1);
    }

    /// Counters plus rates as of `now` (bytes/second over the last ~1 s).
    pub fn snapshot(&self, now: Timestamp) -> Stats {
        let cur = now / BUCKET_US;
        let oldest = cur.saturating_sub(BUCKETS as u64 - 1);
        let (mut tx, mut rx) = (0u64, 0u64);
        for b in &self.buckets {
            if b.slot >= oldest && b.slot <= cur {
                tx = tx.saturating_add(b.tx);
                rx = rx.saturating_add(b.rx);
            }
        }
        // Time covered by the window: full older buckets + elapsed part of the current one.
        let span_us = now.saturating_sub(oldest * BUCKET_US).max(1);
        let to_rate = |bytes: u64| bytes as f64 * 1_000_000.0 / span_us as f64;
        Stats {
            tx_bytes: self.tx_bytes,
            rx_bytes: self.rx_bytes,
            tx_frames: self.tx_frames,
            rx_frames: self.rx_frames,
            errors: self.errors,
            tx_rate: to_rate(tx),
            rx_rate: to_rate(rx),
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Bucket for `now`, recycled if it holds an older slot. `None` if `now` is
    /// older than what the bucket already holds (stale sample).
    fn bucket_mut(&mut self, now: Timestamp) -> Option<&mut Bucket> {
        let slot = now / BUCKET_US;
        let b = &mut self.buckets[(slot % BUCKETS as u64) as usize];
        if b.slot < slot {
            *b = Bucket { slot, tx: 0, rx: 0 };
        }
        (b.slot == slot).then_some(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000;

    #[test]
    fn counters() {
        let mut s = StatsTracker::new();
        s.record_tx(10, 1, 5 * S);
        s.record_rx(100, 3, 5 * S);
        s.record_rx(5, 1, 5 * S);
        s.record_error();
        let st = s.snapshot(5 * S);
        assert_eq!(st.tx_bytes, 10);
        assert_eq!(st.rx_bytes, 105);
        assert_eq!(st.tx_frames, 1);
        assert_eq!(st.rx_frames, 4);
        assert_eq!(st.errors, 1);
        s.reset();
        assert_eq!(s.snapshot(5 * S), Stats::default());
    }

    #[test]
    fn steady_rate() {
        let mut s = StatsTracker::new();
        // 1000 bytes every 10 ms = 100_000 B/s for 3 seconds.
        let start = 100 * S;
        let mut t = start;
        while t < start + 3 * S {
            s.record_rx(1000, 1, t);
            t += 10_000;
        }
        let st = s.snapshot(start + 3 * S);
        assert!((st.rx_rate - 100_000.0).abs() < 5_000.0, "{}", st.rx_rate);
        assert_eq!(st.tx_rate, 0.0);
        // Mid-bucket snapshot is still close.
        let st = s.snapshot(start + 3 * S - 50_000);
        assert!((st.rx_rate - 100_000.0).abs() < 10_000.0, "{}", st.rx_rate);
    }

    #[test]
    fn rate_decays_to_zero() {
        let mut s = StatsTracker::new();
        s.record_tx(5000, 1, 10 * S);
        assert!(s.snapshot(10 * S + 500_000).tx_rate > 0.0);
        assert_eq!(s.snapshot(11 * S + 1).tx_rate, 0.0);
        assert_eq!(s.snapshot(50 * S).tx_rate, 0.0);
        // Buckets are recycled after wrap-around.
        s.record_tx(1000, 1, 50 * S);
        let r = s.snapshot(50 * S + 500_000).tx_rate;
        assert!(r > 0.0 && r < 2000.0, "{r}");
    }

    #[test]
    fn early_and_odd_timestamps() {
        let mut s = StatsTracker::new();
        s.record_rx(10, 1, 0);
        let st = s.snapshot(0);
        assert!(st.rx_rate.is_finite());
        // Stale sample far in the past still counts bytes but not rate.
        s.record_rx(10, 1, 100 * S);
        s.record_rx(10, 1, 1);
        let st = s.snapshot(100 * S);
        assert_eq!(st.rx_bytes, 30);
        assert!(st.rx_rate.is_finite());
        let _ = s.snapshot(u64::MAX);
        s.record_tx(usize::MAX, u64::MAX, u64::MAX);
        s.record_tx(usize::MAX, u64::MAX, u64::MAX);
        assert_eq!(s.snapshot(u64::MAX).tx_frames, u64::MAX);
    }
}
