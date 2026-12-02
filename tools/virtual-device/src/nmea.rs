//! NMEA 0183 GPS receiver: one $GPGGA and one $GPRMC sentence per second.
//!
//! The fix starts in Ho Chi Minh City and drifts slowly north-east at ~4 knots
//! so charts and decoders show changing values. Input is ignored.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::responder::Responder;

/// XOR of every byte between `$` and `*` (exclusive).
pub fn checksum(body: &str) -> u8 {
    body.bytes().fold(0, |acc, b| acc ^ b)
}

/// Wrap a sentence body ("GPGGA,...") as "$GPGGA,...*CS\r\n".
pub fn sentence(body: &str) -> String {
    format!("${body}*{:02X}\r\n", checksum(body))
}

/// (year, month, day) from days since 1970-01-01 (proleptic Gregorian).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Degrees → NMEA "ddmm.mmmm" (lat, `deg_width` 2) or "dddmm.mmmm" (lon, 3).
fn to_nmea_coord(value: f64, deg_width: usize) -> String {
    let v = value.abs();
    let deg = v.trunc();
    let min = (v - deg) * 60.0;
    format!("{:0w$}{:07.4}", deg as u32, min, w = deg_width)
}

#[derive(Debug)]
pub struct NmeaGps {
    pub lat: f64,
    pub lon: f64,
    pub speed_knots: f64,
    pub course: f64,
}

impl Default for NmeaGps {
    fn default() -> Self {
        Self::new()
    }
}

impl NmeaGps {
    pub fn new() -> Self {
        Self {
            lat: 10.776_9,
            lon: 106.700_9,
            speed_knots: 4.0,
            course: 45.0,
        }
    }

    /// GGA + RMC for the given UNIX time (seconds).
    pub fn sentences_at(&self, unix_secs: u64) -> String {
        let secs_of_day = unix_secs % 86_400;
        let (y, mo, d) = civil_from_days((unix_secs / 86_400) as i64);
        let time = format!(
            "{:02}{:02}{:02}.00",
            secs_of_day / 3600,
            (secs_of_day / 60) % 60,
            secs_of_day % 60
        );
        let date = format!("{:02}{:02}{:02}", d, mo, y.rem_euclid(100));
        let lat = to_nmea_coord(self.lat, 2);
        let ns = if self.lat >= 0.0 { "N" } else { "S" };
        let lon = to_nmea_coord(self.lon, 3);
        let ew = if self.lon >= 0.0 { "E" } else { "W" };

        let gga = format!("GPGGA,{time},{lat},{ns},{lon},{ew},1,08,0.9,12.3,M,2.1,M,,");
        let rmc = format!(
            "GPRMC,{time},A,{lat},{ns},{lon},{ew},{:.1},{:.1},{date},,,A",
            self.speed_knots, self.course
        );
        let mut out = sentence(&gga);
        out.push_str(&sentence(&rmc));
        out
    }

    /// Move one second along the current course.
    fn advance(&mut self) {
        let nm = self.speed_knots / 3600.0; // nautical miles per second
        let rad = self.course.to_radians();
        self.lat += nm * rad.cos() / 60.0;
        self.lon += nm * rad.sin() / (60.0 * self.lat.to_radians().cos());
    }
}

impl Responder for NmeaGps {
    fn on_data(&mut self, _input: &[u8]) -> Vec<u8> {
        Vec::new()
    }

    fn tick_interval(&self) -> Option<Duration> {
        Some(Duration::from_secs(1))
    }

    fn tick(&mut self) -> Vec<u8> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let out = self.sentences_at(now);
        self.advance();
        out.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verify(line: &str) -> bool {
        let line = line.trim_end();
        let Some(rest) = line.strip_prefix('$') else {
            return false;
        };
        let Some((body, cs)) = rest.split_once('*') else {
            return false;
        };
        u8::from_str_radix(cs, 16).ok() == Some(checksum(body))
    }

    #[test]
    fn known_checksum() {
        // Widely published example sentence.
        let body = "GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,";
        assert_eq!(checksum(body), 0x47);
    }

    #[test]
    fn date_conversion() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_424), (2025, 12, 2));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }

    #[test]
    fn sentences_are_valid() {
        let gps = NmeaGps::new();
        // 2026-12-02 10:21:04 UTC
        let t = 20_789 * 86_400 + 10 * 3600 + 21 * 60 + 4;
        let s = gps.sentences_at(t);
        let lines: Vec<&str> = s.split_inclusive("\r\n").collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("$GPGGA,102104.00,1046.6140,N,10642.0540,E,1,"));
        assert!(
            lines[1].starts_with("$GPRMC,102104.00,A,1046.6140,N,10642.0540,E,4.0,45.0,021226,")
        );
        for l in lines {
            assert!(l.ends_with("\r\n"));
            assert!(verify(l), "bad checksum: {l:?}");
        }
    }

    #[test]
    fn tick_moves_position() {
        let mut gps = NmeaGps::new();
        let (lat0, lon0) = (gps.lat, gps.lon);
        assert_eq!(gps.tick_interval(), Some(Duration::from_secs(1)));
        let out = String::from_utf8(gps.tick()).unwrap();
        assert!(out.lines().all(verify));
        assert!(gps.lat > lat0 && gps.lon > lon0);
        assert!(gps.on_data(b"anything").is_empty());
    }
}
