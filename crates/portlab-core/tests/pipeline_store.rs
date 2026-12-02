//! LogRing performance/behaviour and file logging round-trips.

use portlab_core::store::{export, file_logger::format_txt_line, FileLogger, LogRing};
use portlab_core::{Direction, ErrorCode, Frame, LogFilter, LogFormat, LogQuery, MatchKind};
use std::time::{Duration, Instant};

fn frame(seq: u64, dir: Direction, data: &[u8], peer: Option<&str>) -> Frame {
    Frame {
        session: 7,
        seq,
        ts: 1_764_670_864_000_000 + seq * 1_000,
        dir,
        data: data.to_vec(),
        peer: peer.map(Into::into),
    }
}

/// A ring full of realistic device chatter.
fn busy_ring(n: u64) -> LogRing {
    let mut r = LogRing::new(n as usize);
    for s in 1..=n {
        let data = match s % 5 {
            0 => format!("+CSQ: {},0\r\n", s % 32),
            1 => format!("[{s:08}] I (main) temp=25.{} hum=61 status=ok\r\n", s % 10),
            2 => "AT+CSQ\r\n".to_string(),
            3 => format!("W (wifi) rssi=-{} reconnecting...\r\n", s % 90),
            _ => "OK\r\n".to_string(),
        };
        let dir = if s % 5 == 2 {
            Direction::Tx
        } else {
            Direction::Rx
        };
        r.push(frame(s, dir, data.as_bytes(), None));
    }
    r
}

fn query(filter: Option<LogFilter>, limit: usize) -> LogQuery {
    LogQuery {
        session: 7,
        after_seq: None,
        before_seq: None,
        limit,
        filter,
    }
}

fn text_filter(p: &str) -> Option<LogFilter> {
    Some(LogFilter {
        pattern: p.into(),
        kind: MatchKind::Text,
        dir: None,
        case_sensitive: false,
    })
}

/// Best of 3 runs to avoid flakiness from a busy machine.
fn time_query(r: &LogRing, q: &LogQuery) -> (Duration, usize) {
    let mut best = Duration::MAX;
    let mut n = 0;
    for _ in 0..3 {
        let t = Instant::now();
        n = r.query(q).unwrap().len();
        best = best.min(t.elapsed());
    }
    (best, n)
}

#[test]
fn query_100k_frames_with_text_filter_is_fast() {
    let r = busy_ring(100_000);
    // A rare match scans every frame.
    let (t, n) = time_query(&r, &query(text_filter("RSSI=-88 "), 500));
    assert!(n > 0);
    let budget = if cfg!(debug_assertions) {
        Duration::from_secs(5)
    } else {
        Duration::from_millis(200)
    };
    assert!(t < budget, "query took {t:?}");
}

#[test]
#[ignore = "benchmark: cargo test --release --test pipeline_store -- --ignored --nocapture"]
fn bench_log_ring_queries() {
    let r = busy_ring(100_000);
    let cases: Vec<(&str, Option<LogFilter>)> = vec![
        ("no filter", None),
        ("text rare", text_filter("rssi=-88 ")),
        ("text no match", text_filter("never appears")),
        ("text common", text_filter("ok")),
        (
            "text case-sensitive",
            Some(LogFilter {
                pattern: "reconnecting".into(),
                kind: MatchKind::Text,
                dir: Some(Direction::Rx),
                case_sensitive: true,
            }),
        ),
        (
            "regex",
            Some(LogFilter {
                pattern: r"temp=2\d\.[0-4]".into(),
                kind: MatchKind::Regex,
                dir: None,
                case_sensitive: false,
            }),
        ),
        (
            "hex",
            Some(LogFilter {
                pattern: "2B 43 ?? 51".into(),
                kind: MatchKind::Hex,
                dir: None,
                case_sensitive: false,
            }),
        ),
    ];
    for (name, f) in cases {
        let (t, n) = time_query(&r, &query(f, 1_000));
        println!("{name:>20}: {n:>5} frames in {t:?}");
        assert!(t < Duration::from_millis(200), "{name} took {t:?}");
    }
}

#[test]
fn paging_through_a_filtered_log() {
    let r = busy_ring(10_000);
    // Page backwards through every TX frame 300 at a time and check completeness.
    let mut before = None;
    let mut seen = Vec::new();
    loop {
        let q = LogQuery {
            session: 7,
            after_seq: None,
            before_seq: before,
            limit: 300,
            filter: Some(LogFilter {
                pattern: "AT+CSQ".into(),
                kind: MatchKind::Text,
                dir: Some(Direction::Tx),
                case_sensitive: true,
            }),
        };
        let page = r.query(&q).unwrap();
        if page.is_empty() {
            break;
        }
        assert!(page.windows(2).all(|w| w[0].seq < w[1].seq));
        before = Some(page[0].seq);
        seen.splice(0..0, page.into_iter().map(|f| f.seq));
    }
    let expected: Vec<u64> = (1..=10_000).filter(|s| s % 5 == 2).collect();
    assert_eq!(seen, expected);

    // Following the tail forward.
    let page = r
        .query(&LogQuery {
            session: 7,
            after_seq: Some(9_990),
            before_seq: None,
            limit: 3,
            filter: None,
        })
        .unwrap();
    assert_eq!(
        page.iter().map(|f| f.seq).collect::<Vec<_>>(),
        vec![9_991, 9_992, 9_993]
    );
}

#[test]
fn ring_respects_capacity_under_load() {
    let mut r = LogRing::new(1_000);
    for s in 1..=50_000 {
        r.push(frame(s, Direction::Rx, b"x", None));
    }
    assert_eq!(r.len(), 1_000);
    assert_eq!(r.iter().next().unwrap().seq, 49_001);
    r.set_capacity(10);
    assert_eq!(r.len(), 10);
    assert_eq!(r.iter().next().unwrap().seq, 49_991);
    let err = r.query(&query(
        Some(LogFilter {
            pattern: "zz".into(),
            kind: MatchKind::Hex,
            dir: None,
            case_sensitive: false,
        }),
        10,
    ));
    assert_eq!(err.unwrap_err().code, ErrorCode::InvalidInput);
}

fn sample_frames() -> Vec<Frame> {
    vec![
        frame(1, Direction::Tx, b"AT\r\n", None),
        frame(2, Direction::Rx, b"OK\r\n", None),
        frame(
            3,
            Direction::Rx,
            &[0x00, 0xFF, b'"', b',', b'\\'],
            Some("192.168.1.5:502"),
        ),
        frame(4, Direction::Tx, b"bye", Some("192.168.1.5:502")),
    ]
}

#[test]
fn txt_logger_writes_one_line_per_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log.txt");
    let frames = sample_frames();
    {
        let mut l = FileLogger::create(&path, LogFormat::Txt).unwrap();
        for f in &frames {
            l.write(f).unwrap();
        }
        l.flush().unwrap();
    }
    let text = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 4);
    for (line, f) in lines.iter().zip(&frames) {
        assert_eq!(*line, format_txt_line(f));
    }
    assert!(lines[0].ends_with(" TX AT\\r\\n"));
    assert!(lines[2].ends_with(" RX [192.168.1.5:502] \\0\\xFF\",\\\\"));
}

#[test]
fn csv_export_is_parseable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log.csv");
    let frames = sample_frames();
    assert_eq!(export(frames.iter(), &path, LogFormat::Csv).unwrap(), 4);
    let text = std::fs::read_to_string(&path).unwrap();
    let rows = parse_csv(&text);
    assert_eq!(
        rows[0],
        vec!["timestamp", "direction", "peer", "hex", "ascii"]
    );
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[1][1], "TX");
    assert_eq!(rows[1][2], "");
    assert_eq!(rows[1][3], "41 54 0D 0A");
    assert_eq!(rows[1][4], "AT\\r\\n");
    assert_eq!(rows[3][2], "192.168.1.5:502");
    assert_eq!(rows[3][3], "00 FF 22 2C 5C");
    assert_eq!(rows[3][4], "\\0\\xFF\",\\\\");
    // ISO 8601 with µs and UTC offset.
    let ts = &rows[1][0];
    assert_eq!(&ts[10..11], "T");
    assert_eq!(ts.len(), "2026-12-02T10:21:04.000000+07:00".len(), "{ts}");
}

/// Minimal RFC 4180 parser for the test.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            (true, '"') => quoted = false,
            (true, c) => field.push(c),
            (false, '"') => quoted = true,
            (false, ',') => row.push(std::mem::take(&mut field)),
            (false, '\r') => {}
            (false, '\n') => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            (false, c) => field.push(c),
        }
    }
    rows
}

#[test]
fn bin_export_keeps_only_rx_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log.bin");
    let frames = sample_frames();
    assert_eq!(export(frames.iter(), &path, LogFormat::Bin).unwrap(), 2);
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(
        bytes,
        [b"OK\r\n".as_slice(), &[0x00, 0xFF, b'"', b',', b'\\']].concat()
    );
}

#[test]
fn logger_flushes_on_drop_and_truncates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log.bin");
    std::fs::write(&path, b"old content").unwrap();
    {
        let mut l = FileLogger::create(&path, LogFormat::Bin).unwrap();
        l.write(&frame(1, Direction::Rx, b"new", None)).unwrap();
        // No explicit flush.
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
}

#[test]
fn create_in_missing_directory_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("no/such/dir/log.txt");
    let err = FileLogger::create(&path, LogFormat::Txt).err().unwrap();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert!(export(std::iter::empty(), &path, LogFormat::Csv).is_err());
}

#[test]
fn export_empty_csv_has_header_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.csv");
    assert_eq!(
        export(std::iter::empty(), &path, LogFormat::Csv).unwrap(),
        0
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "timestamp,direction,peer,hex,ascii\r\n"
    );
}
