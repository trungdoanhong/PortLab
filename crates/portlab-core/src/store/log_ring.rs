//! Bounded in-memory frame log for one session.

use crate::error::Result;
use crate::pipeline::Matcher;
use crate::types::{Frame, LogQuery};
use std::collections::VecDeque;

/// Bounded FIFO of frames for one session (oldest dropped when full).
///
/// Frames must be pushed in ascending `seq` order (the session's seq counter is
/// monotonic); queries rely on it for binary search. A capacity of 0 keeps
/// nothing.
#[derive(Debug, Clone)]
pub struct LogRing {
    frames: VecDeque<Frame>,
    capacity: usize,
}

/// Don't pre-allocate more than this many slots up front; the deque grows on demand.
const MAX_PREALLOC: usize = 4096;

impl LogRing {
    pub fn new(capacity: usize) -> Self {
        Self {
            frames: VecDeque::with_capacity(capacity.min(MAX_PREALLOC)),
            capacity,
        }
    }

    pub fn push(&mut self, frame: Frame) {
        if self.capacity == 0 {
            return;
        }
        while self.frames.len() >= self.capacity {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }

    /// Honors after_seq / before_seq / filter / limit. Results in ascending seq.
    /// With before_seq (paging back) returns the `limit` frames closest to before_seq.
    /// Must handle 100k frames with a text filter in < 200 ms (release build).
    ///
    /// Selection rule: with only `after_seq` set, the `limit` oldest matching frames
    /// after it are returned (following the tail). Otherwise (`before_seq` set, or
    /// neither) the `limit` newest matching frames below the upper bound are
    /// returned. `limit == 0` returns nothing. `q.session` is not checked (one ring
    /// per session). An invalid filter pattern → `ErrorCode::InvalidInput`.
    pub fn query(&self, q: &LogQuery) -> Result<Vec<Frame>> {
        // Compile the filter once per query (also validates it even if limit is 0).
        let filter = match &q.filter {
            Some(f) => Some((Matcher::new(&f.pattern, f.kind, f.case_sensitive)?, f.dir)),
            None => None,
        };
        if q.limit == 0 {
            return Ok(Vec::new());
        }
        let lo = match q.after_seq {
            Some(a) => self.frames.partition_point(|f| f.seq <= a),
            None => 0,
        };
        let hi = match q.before_seq {
            Some(b) => self.frames.partition_point(|f| f.seq < b),
            None => self.frames.len(),
        };
        if lo >= hi {
            return Ok(Vec::new());
        }
        let accept = |f: &Frame| match &filter {
            None => true,
            Some((m, dir)) => dir.is_none_or(|d| d == f.dir) && m.is_match(&f.data),
        };
        let range = self.frames.range(lo..hi);
        let forward = q.after_seq.is_some() && q.before_seq.is_none();
        let out: Vec<Frame> = if forward {
            range.filter(|f| accept(f)).take(q.limit).cloned().collect()
        } else {
            let mut v: Vec<Frame> = range
                .rev()
                .filter(|f| accept(f))
                .take(q.limit)
                .cloned()
                .collect();
            v.reverse();
            v
        };
        Ok(out)
    }

    /// Frames oldest → newest.
    pub fn iter(&self) -> Box<dyn Iterator<Item = &Frame> + '_> {
        Box::new(self.frames.iter())
    }

    pub fn clear(&mut self) {
        self.frames.clear();
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Change the capacity, dropping the oldest frames if over the new limit.
    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity;
        if self.frames.len() > capacity {
            let excess = self.frames.len() - capacity;
            self.frames.drain(..excess);
            // Give memory back after a big shrink.
            if self.frames.capacity() > capacity.max(MAX_PREALLOC) * 2 {
                self.frames.shrink_to(capacity.max(MAX_PREALLOC));
            }
        }
    }

    /// Seq of the oldest / newest frame kept, if any.
    pub fn seq_range(&self) -> Option<(u64, u64)> {
        Some((self.frames.front()?.seq, self.frames.back()?.seq))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Direction, ErrorCode, LogFilter, MatchKind};

    fn frame(seq: u64, dir: Direction, data: &[u8]) -> Frame {
        Frame {
            session: 1,
            seq,
            ts: seq * 1000,
            dir,
            data: data.to_vec(),
            peer: None,
        }
    }

    fn ring(n: u64) -> LogRing {
        let mut r = LogRing::new(1000);
        for s in 1..=n {
            let dir = if s % 2 == 0 {
                Direction::Tx
            } else {
                Direction::Rx
            };
            r.push(frame(s, dir, format!("line {s}").as_bytes()));
        }
        r
    }

    fn q(after: Option<u64>, before: Option<u64>, limit: usize) -> LogQuery {
        LogQuery {
            session: 1,
            after_seq: after,
            before_seq: before,
            limit,
            filter: None,
        }
    }

    fn seqs(v: &[Frame]) -> Vec<u64> {
        v.iter().map(|f| f.seq).collect()
    }

    #[test]
    fn capacity_drops_oldest() {
        let mut r = LogRing::new(3);
        for s in 1..=5 {
            r.push(frame(s, Direction::Rx, b"x"));
        }
        assert_eq!(r.len(), 3);
        assert_eq!(seqs(&r.iter().cloned().collect::<Vec<_>>()), vec![3, 4, 5]);
        assert_eq!(r.seq_range(), Some((3, 5)));
        r.set_capacity(1);
        assert_eq!(seqs(&r.iter().cloned().collect::<Vec<_>>()), vec![5]);
        r.set_capacity(0);
        assert!(r.is_empty());
        r.push(frame(6, Direction::Rx, b"x"));
        assert!(r.is_empty());
        r.set_capacity(2);
        r.push(frame(7, Direction::Rx, b"x"));
        assert_eq!(r.len(), 1);
        r.clear();
        assert!(r.is_empty());
        assert_eq!(r.seq_range(), None);
    }

    #[test]
    fn query_bounds() {
        let r = ring(10);
        assert_eq!(seqs(&r.query(&q(None, None, 3)).unwrap()), vec![8, 9, 10]);
        assert_eq!(seqs(&r.query(&q(Some(4), None, 3)).unwrap()), vec![5, 6, 7]);
        assert_eq!(seqs(&r.query(&q(None, Some(5), 3)).unwrap()), vec![2, 3, 4]);
        assert_eq!(
            seqs(&r.query(&q(Some(2), Some(9), 3)).unwrap()),
            vec![6, 7, 8]
        );
        assert_eq!(
            seqs(&r.query(&q(Some(2), Some(5), 10)).unwrap()),
            vec![3, 4]
        );
        assert!(r.query(&q(Some(10), None, 5)).unwrap().is_empty());
        assert!(r.query(&q(None, Some(1), 5)).unwrap().is_empty());
        assert!(r.query(&q(Some(5), Some(3), 5)).unwrap().is_empty());
        assert!(r.query(&q(None, None, 0)).unwrap().is_empty());
        assert_eq!(r.query(&q(Some(0), None, 100)).unwrap().len(), 10);
        assert_eq!(r.query(&q(None, Some(u64::MAX), 100)).unwrap().len(), 10);
        assert!(LogRing::new(5).query(&q(None, None, 5)).unwrap().is_empty());
    }

    #[test]
    fn query_with_filter() {
        let r = ring(30);
        let mut query = q(None, None, 100);
        query.filter = Some(LogFilter {
            pattern: "LINE 2".into(),
            kind: MatchKind::Text,
            dir: None,
            case_sensitive: false,
        });
        // "line 2", "line 20".."line 29"
        assert_eq!(r.query(&query).unwrap().len(), 11);
        query.filter.as_mut().unwrap().dir = Some(Direction::Rx);
        assert_eq!(seqs(&r.query(&query).unwrap()), vec![21, 23, 25, 27, 29]);
        query.filter.as_mut().unwrap().case_sensitive = true;
        assert!(r.query(&query).unwrap().is_empty());
        // Paging back with a filter returns the matches closest to before_seq.
        let mut query = q(None, Some(29), 2);
        query.filter = Some(LogFilter {
            pattern: r"line 2\d".into(),
            kind: MatchKind::Regex,
            dir: None,
            case_sensitive: true,
        });
        assert_eq!(seqs(&r.query(&query).unwrap()), vec![27, 28]);
        // Bad filter is an error, even with limit 0.
        query.filter.as_mut().unwrap().pattern = "(".into();
        query.limit = 0;
        assert_eq!(r.query(&query).unwrap_err().code, ErrorCode::InvalidInput);
    }
}
