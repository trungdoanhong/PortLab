//! Writing frames to log files (live logging and one-shot export).
//!
//! Formats:
//! - **Txt**: one line per frame, see [`format_txt_line`]; lines end with `\n`.
//! - **Csv**: RFC 4180, header `timestamp,direction,peer,hex,ascii`, rows end
//!   with `\r\n`. `timestamp` is local ISO 8601 with offset and µs
//!   (`2026-12-02T10:21:04.561123+07:00`), `direction` is `TX`/`RX`, `hex` is
//!   [`to_hex`], `ascii` is [`escape_for_display`]. Fields are quoted when needed.
//! - **Bin**: raw RX bytes concatenated; TX frames are skipped.

use crate::error::Result;
use crate::pipeline::encoder::{escape_for_display, to_hex};
use crate::types::{Direction, Frame, LogFormat, Timestamp};
use chrono::{DateTime, Local};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

const CSV_HEADER: &str = "timestamp,direction,peer,hex,ascii\r\n";

/// Appends frames to a file as they arrive (buffered; flushed at least every second
/// by the caller and on drop).
pub struct FileLogger {
    out: BufWriter<File>,
    format: LogFormat,
    /// Reused CSV row buffer to avoid an allocation per frame.
    line: String,
}

impl FileLogger {
    /// Creates/truncates the file. CSV writes a header row.
    pub fn create(path: &Path, format: LogFormat) -> Result<Self> {
        let file = File::create(path)?;
        let mut out = BufWriter::with_capacity(64 * 1024, file);
        if format == LogFormat::Csv {
            out.write_all(CSV_HEADER.as_bytes())?;
        }
        Ok(Self {
            out,
            format,
            line: String::new(),
        })
    }

    /// Format of this logger.
    pub fn format(&self) -> LogFormat {
        self.format
    }

    /// Append one frame. Bin loggers ignore TX frames.
    pub fn write(&mut self, frame: &Frame) -> Result<()> {
        match self.format {
            LogFormat::Bin => {
                if frame.dir == Direction::Rx {
                    self.out.write_all(&frame.data)?;
                }
            }
            LogFormat::Txt => {
                writeln!(self.out, "{}", format_txt_line(frame))?;
            }
            LogFormat::Csv => {
                self.line.clear();
                format_csv_row(frame, &mut self.line);
                self.out.write_all(self.line.as_bytes())?;
            }
        }
        Ok(())
    }

    pub fn flush(&mut self) -> Result<()> {
        self.out.flush()?;
        Ok(())
    }
}

impl Drop for FileLogger {
    fn drop(&mut self) {
        // BufWriter flushes on drop too, but be explicit; errors can't be reported here.
        let _ = self.out.flush();
    }
}

/// Write all `frames` to `path`. Returns frame count written.
///
/// For `Bin` only RX frames are written and counted.
pub fn export<'a>(
    frames: impl Iterator<Item = &'a Frame>,
    path: &Path,
    format: LogFormat,
) -> Result<usize> {
    let mut logger = FileLogger::create(path, format)?;
    let mut n = 0usize;
    for f in frames {
        if format == LogFormat::Bin && f.dir != Direction::Rx {
            continue;
        }
        logger.write(f)?;
        n += 1;
    }
    logger.flush()?;
    Ok(n)
}

/// `"2026-12-02 10:21:04.561123 RX [peer] AT version:2.4.0\r\n"` escaped, local time.
///
/// The returned line has no trailing newline; `[peer]` is omitted when the frame
/// has no peer. Data is rendered with [`escape_for_display`].
pub fn format_txt_line(frame: &Frame) -> String {
    let ts = local_time(frame.ts).format("%Y-%m-%d %H:%M:%S%.6f");
    let dir = dir_str(frame.dir);
    let data = escape_for_display(&frame.data);
    match &frame.peer {
        Some(p) => format!("{ts} {dir} [{p}] {data}"),
        None => format!("{ts} {dir} {data}"),
    }
}

fn dir_str(d: Direction) -> &'static str {
    match d {
        Direction::Tx => "TX",
        Direction::Rx => "RX",
    }
}

/// Latest timestamp rendered as is: 9999-12-31T23:59:59.999999Z.
const MAX_RENDER_US: u64 = 253_402_300_799_999_999;

/// µs since epoch → local time. Values past year 9999 clamp to that limit.
fn local_time(ts: Timestamp) -> DateTime<Local> {
    let micros = ts.min(MAX_RENDER_US) as i64;
    DateTime::from_timestamp_micros(micros)
        .unwrap_or_default()
        .with_timezone(&Local)
}

/// Append one CSV row (with `\r\n`) for `frame` to `out`.
fn format_csv_row(frame: &Frame, out: &mut String) {
    let ts = local_time(frame.ts)
        .format("%Y-%m-%dT%H:%M:%S%.6f%:z")
        .to_string();
    push_csv_field(out, &ts);
    out.push(',');
    push_csv_field(out, dir_str(frame.dir));
    out.push(',');
    push_csv_field(out, frame.peer.as_deref().unwrap_or(""));
    out.push(',');
    push_csv_field(out, &to_hex(&frame.data));
    out.push(',');
    push_csv_field(out, &escape_for_display(&frame.data));
    out.push_str("\r\n");
}

/// RFC 4180 quoting: wrap in quotes when the field holds `,` `"` CR/LF or
/// leading/trailing spaces; double embedded quotes.
fn push_csv_field(out: &mut String, field: &str) {
    let needs_quotes =
        field.contains([',', '"', '\r', '\n']) || field.starts_with(' ') || field.ends_with(' ');
    if needs_quotes {
        out.push('"');
        out.push_str(&field.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(field);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(seq: u64, dir: Direction, data: &[u8], peer: Option<&str>) -> Frame {
        Frame {
            session: 1,
            seq,
            ts: 1_764_670_864_561_123,
            dir,
            data: data.to_vec(),
            peer: peer.map(Into::into),
        }
    }

    #[test]
    fn txt_line_shape() {
        let f = frame(1, Direction::Rx, b"AT version:2.4.0\r\n", None);
        let line = format_txt_line(&f);
        let expected_ts = local_time(f.ts).format("%Y-%m-%d %H:%M:%S%.6f").to_string();
        assert_eq!(line, format!("{expected_ts} RX AT version:2.4.0\\r\\n"));
        assert!(expected_ts.ends_with(".561123"), "{expected_ts}");
        assert_eq!(expected_ts.len(), "2026-12-02 10:21:04.561123".len());

        let f = frame(2, Direction::Tx, b"hi", Some("10.0.0.2:5000"));
        assert!(format_txt_line(&f).ends_with(" TX [10.0.0.2:5000] hi"));
        // Extreme timestamps do not panic.
        let mut f = frame(3, Direction::Rx, b"", None);
        f.ts = u64::MAX;
        let _ = format_txt_line(&f);
    }

    #[test]
    fn csv_quoting() {
        let mut s = String::new();
        push_csv_field(&mut s, "plain");
        assert_eq!(s, "plain");
        s.clear();
        push_csv_field(&mut s, "a,b \"c\"");
        assert_eq!(s, "\"a,b \"\"c\"\"\"");
        s.clear();
        push_csv_field(&mut s, " lead");
        assert_eq!(s, "\" lead\"");
        s.clear();
        push_csv_field(&mut s, "");
        assert_eq!(s, "");
    }

    #[test]
    fn csv_row() {
        let mut s = String::new();
        format_csv_row(
            &frame(1, Direction::Rx, b"+CSQ: 23,0\r\n", Some("1.2.3.4:5")),
            &mut s,
        );
        let ts = local_time(1_764_670_864_561_123)
            .format("%Y-%m-%dT%H:%M:%S%.6f%:z")
            .to_string();
        assert_eq!(
            s,
            format!(
                "{ts},RX,1.2.3.4:5,2B 43 53 51 3A 20 32 33 2C 30 0D 0A,\"+CSQ: 23,0\\r\\n\"\r\n"
            )
        );
    }
}
