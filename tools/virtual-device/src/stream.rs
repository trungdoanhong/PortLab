//! Throughput test stream: numbered text lines at a fixed byte rate.
//!
//! Lines look like `00000042 PORTLAB-STREAM ABCDEFGHIJKLMNOPQRSTUVWXYZ\r\n`
//! (52 bytes), so lost or reordered data is easy to spot in the log. Output is
//! produced every 100 ms; over one second exactly `rate` bytes are emitted.

use std::time::Duration;

use crate::responder::Responder;

const TICK: Duration = Duration::from_millis(100);
const TICKS_PER_SEC: u64 = 10;

#[derive(Debug)]
pub struct CounterStream {
    rate: u32,
    counter: u64,
    /// Rest of the current line not yet sent.
    pending: Vec<u8>,
    tick_no: u64,
}

impl CounterStream {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate.max(1),
            counter: 0,
            pending: Vec::new(),
            tick_no: 0,
        }
    }

    fn next_line(&mut self) -> Vec<u8> {
        self.counter += 1;
        format!(
            "{:08} PORTLAB-STREAM ABCDEFGHIJKLMNOPQRSTUVWXYZ\r\n",
            self.counter
        )
        .into_bytes()
    }

    /// Take exactly `n` bytes of the endless line sequence.
    pub fn take(&mut self, n: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            if self.pending.is_empty() {
                self.pending = self.next_line();
            }
            let k = (n - out.len()).min(self.pending.len());
            out.extend(self.pending.drain(..k));
        }
        out
    }
}

impl Responder for CounterStream {
    /// Input is ignored; the stream never stops.
    fn on_data(&mut self, _input: &[u8]) -> Vec<u8> {
        Vec::new()
    }

    fn tick_interval(&self) -> Option<Duration> {
        Some(TICK)
    }

    fn tick(&mut self) -> Vec<u8> {
        // Spread `rate` over 10 ticks so each second adds up exactly.
        let r = self.rate as u64;
        let i = self.tick_no % TICKS_PER_SEC;
        let n = r * (i + 1) / TICKS_PER_SEC - r * i / TICKS_PER_SEC;
        self.tick_no += 1;
        self.take(n as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_second_is_exactly_rate_bytes() {
        for rate in [1u32, 7, 1000, 11_520, 115_200] {
            let mut s = CounterStream::new(rate);
            let total: usize = (0..10).map(|_| s.tick().len()).sum();
            assert_eq!(total, rate as usize, "rate {rate}");
        }
    }

    #[test]
    fn lines_are_sequential() {
        let mut s = CounterStream::new(1000);
        let mut all = Vec::new();
        for _ in 0..10 {
            all.extend(s.tick());
        }
        let text = String::from_utf8(all).unwrap();
        let lines: Vec<&str> = text.split("\r\n").collect();
        assert!(lines[0].starts_with("00000001 PORTLAB-STREAM"));
        assert!(lines[1].starts_with("00000002 "));
        assert_eq!(lines[0].len() + 2, 52);
    }
}
