//! Timezone-aware ISO date-times with the original's fixed market timezone (UTC+08:00).
//!
//! The original uses `datetime.fromisoformat`, `.astimezone(MARKET_TZ)`, `.isoformat()`,
//! `.date()`, `.replace(...)`, `+ timedelta(minutes=5)` and instant comparison. This module
//! reproduces those operations over microsecond instants, keeping each value's original UTC
//! offset for `isoformat()` (the plan's `valid_until` keeps the offset of whichever candidate
//! wins the `min(...)`).

use std::cmp::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

/// `planning.MARKET_TZ = timezone(timedelta(hours=8))`.
pub const MARKET_OFFSET_SECS: i32 = 8 * 3600;

const MICROS_PER_SEC: i128 = 1_000_000;
const MICROS_PER_DAY: i128 = 86_400 * MICROS_PER_SEC;

/// A parsed timezone-aware datetime: microsecond instant plus the offset used to display it.
///
/// Equality and ordering compare instants only, exactly like aware Python datetimes: two values
/// at the same instant with different offsets are equal.
#[derive(Clone, Copy, Debug)]
pub struct MarketTime {
    pub(crate) y: i32,
    pub(crate) mo: u32,
    pub(crate) d: u32,
    pub(crate) h: u32,
    pub(crate) mi: u32,
    pub(crate) s: u32,
    pub(crate) us: u32,
    pub(crate) off: i32,
}

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((y + if m <= 2 { 1 } else { 0 }) as i32, m, d)
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

impl MarketTime {
    fn from_unix_micros(unix_micros: i128, off: i32) -> Self {
        let local = unix_micros + off as i128 * MICROS_PER_SEC;
        let total_secs = local.div_euclid(MICROS_PER_SEC);
        let us = local.rem_euclid(MICROS_PER_SEC) as u32;
        let days = total_secs.div_euclid(86_400) as i64;
        let sod = total_secs.rem_euclid(86_400) as i64;
        let (y, mo, d) = civil_from_days(days);
        MarketTime {
            y,
            mo,
            d,
            h: (sod / 3600) as u32,
            mi: ((sod % 3600) / 60) as u32,
            s: (sod % 60) as u32,
            us,
            off,
        }
    }

    /// Microseconds since the Unix epoch (UTC), the instant comparison key.
    pub fn unix_micros(&self) -> i128 {
        let days = days_from_civil(self.y, self.mo, self.d) as i128;
        days * MICROS_PER_DAY
            + (self.h as i128 * 3600 + self.mi as i128 * 60 + self.s as i128) * MICROS_PER_SEC
            + self.us as i128
            - self.off as i128 * MICROS_PER_SEC
    }

    /// The clock reading `_now()`: current instant displayed in the market timezone (+08:00).
    pub fn now_market() -> MarketTime {
        let micros = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_micros() as i128,
            Err(e) => -(e.duration().as_micros() as i128),
        };
        MarketTime::from_unix_micros(micros, MARKET_OFFSET_SECS)
    }

    /// `dt.astimezone(MARKET_TZ)`.
    pub fn in_market(&self) -> MarketTime {
        MarketTime::from_unix_micros(self.unix_micros(), MARKET_OFFSET_SECS)
    }

    /// `dt + timedelta(minutes=n)`, keeping this value's UTC offset.
    pub fn plus_minutes(&self, minutes: i64) -> MarketTime {
        MarketTime::from_unix_micros(
            self.unix_micros() + minutes as i128 * 60 * MICROS_PER_SEC,
            self.off,
        )
    }

    /// `dt.replace(hour=15, minute=0, second=0, microsecond=0)`, keeping date and offset.
    pub fn at_close(&self) -> MarketTime {
        MarketTime {
            h: 15,
            mi: 0,
            s: 0,
            us: 0,
            ..*self
        }
    }

    /// `dt.date().isoformat()` in the value's own offset.
    pub fn date_iso(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.y, self.mo, self.d)
    }

    /// `(dt.hour, dt.minute)`.
    pub fn hour_minute(&self) -> (u32, u32) {
        (self.h, self.mi)
    }

    /// `dt.isoformat()`: `YYYY-MM-DDTHH:MM:SS[.ffffff]±HH:MM[:SS]`.
    pub fn isoformat(&self) -> String {
        let mut out = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.y, self.mo, self.d, self.h, self.mi, self.s
        );
        if self.us != 0 {
            out.push_str(&format!(".{:06}", self.us));
        }
        let sign = if self.off < 0 { '-' } else { '+' };
        let abs = self.off.unsigned_abs();
        out.push_str(&format!("{sign}{:02}:{:02}", abs / 3600, (abs % 3600) / 60));
        if !abs.is_multiple_of(60) {
            out.push_str(&format!(":{:02}", abs % 60));
        }
        out
    }

    pub fn offset_seconds(&self) -> i32 {
        self.off
    }

    /// `dt1 - dt2` in whole seconds as Python's `timedelta.total_seconds()`.
    pub fn seconds_since(&self, earlier: &MarketTime) -> f64 {
        (self.unix_micros() - earlier.unix_micros()) as f64 / 1_000_000.0
    }

    /// `dt1 - dt2` in exact microseconds (used for the `age` comparisons; the boundaries are
    /// whole seconds, so microsecond comparison is exactly `total_seconds()` at the boundary).
    pub fn micros_since(&self, earlier: &MarketTime) -> i128 {
        self.unix_micros() - earlier.unix_micros()
    }
}

impl PartialEq for MarketTime {
    fn eq(&self, other: &Self) -> bool {
        self.unix_micros() == other.unix_micros()
    }
}

impl Eq for MarketTime {}

impl PartialOrd for MarketTime {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for MarketTime {
    fn cmp(&self, other: &Self) -> Ordering {
        self.unix_micros().cmp(&other.unix_micros())
    }
}

/// Result of parsing an ISO string: aware (`offset: Some`) or naive (`offset: None`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct ParsedIso {
    pub y: i32,
    pub mo: u32,
    pub d: u32,
    pub h: u32,
    pub mi: u32,
    pub s: u32,
    pub us: u32,
    pub offset: Option<i32>,
}

fn two_digits(b: &[u8], i: usize) -> Option<u32> {
    if i + 2 > b.len() || !b[i].is_ascii_digit() || !b[i + 1].is_ascii_digit() {
        return None;
    }
    Some(((b[i] - b'0') as u32) * 10 + (b[i + 1] - b'0') as u32)
}

/// Parse an ISO date-time with `datetime.fromisoformat`'s accepted forms.
///
/// Covers the forms the original's data carries (extended/basic dates, `T`/space/any single
/// separator, extended/basic times, fractional seconds with `.` or `,`, `Z`, `±HH[:MM[:SS]]` /
/// `±HHMM[SS]`), matching Python 3.12 for these; returns `None` for malformed strings.
pub(crate) fn parse_iso_parts(text: &str) -> Option<ParsedIso> {
    let b = text.as_bytes();
    // --- date ---
    let (y, mo, d, basic, mut i) = if b.len() >= 10 && b[4] == b'-' && b[7] == b'-' {
        let y = text.get(0..4)?.parse::<i32>().ok()?;
        let mo = text.get(5..7)?.parse::<u32>().ok()?;
        let d = text.get(8..10)?.parse::<u32>().ok()?;
        (y, mo, d, false, 10)
    } else if b.len() >= 8 && b[..8].iter().all(|c| c.is_ascii_digit()) {
        let y = text.get(0..4)?.parse::<i32>().ok()?;
        let mo = text.get(4..6)?.parse::<u32>().ok()?;
        let d = text.get(6..8)?.parse::<u32>().ok()?;
        (y, mo, d, true, 8)
    } else {
        return None;
    };
    if !(1..=9999).contains(&y) || !(1..=12).contains(&mo) || d == 0 || d > days_in_month(y, mo) {
        return None;
    }
    if i == b.len() {
        return Some(ParsedIso {
            y,
            mo,
            d,
            h: 0,
            mi: 0,
            s: 0,
            us: 0,
            offset: None,
        });
    }
    // --- date/time separator: one non-digit character (T, t, space, any) ---
    if b[i].is_ascii_digit() {
        // Extended dates reject a digit directly after the date; basic dates with digits are
        // ambiguous in CPython and not used by this module's callers.
        return None;
    }
    i += 1;
    if i + 2 > b.len() {
        return None;
    }
    let h = two_digits(b, i)?;
    i += 2;
    let (mut mi, mut s) = (0u32, 0u32);
    if i < b.len() && b[i] == b':' {
        i += 1;
        mi = two_digits(b, i)?;
        i += 2;
        if i < b.len() && b[i] == b':' {
            i += 1;
            s = two_digits(b, i)?;
            i += 2;
        }
    } else if i < b.len() && b[i].is_ascii_digit() {
        mi = two_digits(b, i)?;
        i += 2;
        if i < b.len() && b[i].is_ascii_digit() {
            s = two_digits(b, i)?;
            i += 2;
        }
    }
    let us = parse_fraction(b, &mut i)?;
    if h > 23 || mi > 59 || s > 59 {
        return None;
    }
    // CPython tolerates blanks between the time and its offset (probed: "10:00:00 +08:00").
    while i < b.len() && b[i] == b' ' {
        i += 1;
    }
    let offset = if i == b.len() {
        None
    } else if b[i] == b'Z' {
        i += 1;
        Some(0)
    } else if b[i] == b'+' || b[i] == b'-' {
        let sign = if b[i] == b'-' { -1 } else { 1 };
        i += 1;
        let offset = parse_offset(b, i, sign)?;
        i = b.len();
        Some(offset)
    } else {
        return None;
    };
    // A timezone suffix must end the string (a lone "Z" on a date-only string was rejected
    // above: fromisoformat treats it as a naive date).
    if !basic && i != b.len() {
        // `parse_offset` already required the rest of the string; `Z` needs the same check.
        return None;
    }
    if basic && i != b.len() {
        return None;
    }
    Some(ParsedIso {
        y,
        mo,
        d,
        h,
        mi,
        s,
        us,
        offset,
    })
}

/// Optional fractional seconds after any time component (`fromisoformat` truncates to 6 digits
/// and accepts `.` or `,`; an empty fraction such as `00.` is accepted).
fn parse_fraction(b: &[u8], i: &mut usize) -> Option<u32> {
    if *i < b.len() && (b[*i] == b'.' || b[*i] == b',') {
        *i += 1;
        let start = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        let digits = &b[start..*i];
        let mut value = 0u32;
        for (k, d) in digits.iter().take(6).enumerate() {
            value += (d - b'0') as u32 * 10u32.pow(5 - k as u32);
        }
        // The remaining digits are ignored (truncated), exactly like Python's microsecond
        // resolution.
        let _ = digits.get(6..);
        Some(value)
    } else {
        Some(0)
    }
}

/// Parse `±HH[:MM[:SS]]` / `±HHMM[SS]` to signed offset seconds, requiring the rest of the string.
fn parse_offset(b: &[u8], i: usize, sign: i32) -> Option<i32> {
    let hh = two_digits(b, i)?;
    let (mm, ss, end) = if i + 2 < b.len() && b[i + 2] == b':' {
        let mut j = i + 3;
        let mm = two_digits(b, j)?;
        j += 2;
        let mut ss = 0;
        if j < b.len() && b[j] == b':' {
            ss = two_digits(b, j + 1)?;
            j += 3;
        }
        (mm, ss, j)
    } else {
        let mut j = i;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        match j - i {
            2 => (0, 0, j),
            4 => (two_digits(b, i + 2)?, 0, j),
            6 => (two_digits(b, i + 2)?, two_digits(b, i + 4)?, j),
            _ => return None,
        }
    };
    if end != b.len() {
        return None;
    }
    let total = hh as i64 * 3600 + mm as i64 * 60 + ss as i64;
    // Python: offset must be strictly between -24h and 24h.
    if total >= 86_400 {
        return None;
    }
    Some(sign * total as i32)
}

/// Parse a timezone-aware ISO date-time; `None` for naive or malformed input.
pub fn parse_iso(text: &str) -> Option<MarketTime> {
    let p = parse_iso_parts(text)?;
    let off = p.offset?;
    Some(MarketTime {
        y: p.y,
        mo: p.mo,
        d: p.d,
        h: p.h,
        mi: p.mi,
        s: p.s,
        us: p.us,
        off,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_canonicalizes_like_python() {
        for (input, expected) in [
            ("2026-09-21T10:00:00+08:00", "2026-09-21T10:00:00+08:00"),
            ("2026-09-21 10:00:00+08:00", "2026-09-21T10:00:00+08:00"),
            ("2026-09-21T10:00:00Z", "2026-09-21T10:00:00+00:00"),
            ("2026-09-21T10:00:00+0800", "2026-09-21T10:00:00+08:00"),
            ("2026-09-21T10:00:00+08", "2026-09-21T10:00:00+08:00"),
            (
                "2026-09-21T10:00:00.123+08:00",
                "2026-09-21T10:00:00.123000+08:00",
            ),
            (
                "2026-09-21T10:00:00.1234567+08:00",
                "2026-09-21T10:00:00.123456+08:00",
            ),
            ("2026-09-21T10:00:00-05:30", "2026-09-21T10:00:00-05:30"),
            ("2026-09-21T10:00:00+23:59", "2026-09-21T10:00:00+23:59"),
            (
                "2026-09-21T10:00:00+08:30:15",
                "2026-09-21T10:00:00+08:30:15",
            ),
            ("20260921T100000+0800", "2026-09-21T10:00:00+08:00"),
            ("2026-09-21T10:00+08:00", "2026-09-21T10:00:00+08:00"),
            ("2026-09-21T10+08:00", "2026-09-21T10:00:00+08:00"),
            (
                "2026-09-21T10:00:00+08:00:01",
                "2026-09-21T10:00:00+08:00:01",
            ),
            (
                "2026-09-21T10:00:00,5+08:00",
                "2026-09-21T10:00:00.500000+08:00",
            ),
            ("2026-09-21T10:00:00+00:60", "2026-09-21T10:00:00+01:00"),
            ("2026-09-21X10:00:00+08:00", "2026-09-21T10:00:00+08:00"),
        ] {
            let parsed = parse_iso(input).unwrap_or_else(|| panic!("should parse {input}"));
            assert_eq!(parsed.isoformat(), expected, "canonical form of {input}");
        }
    }

    #[test]
    fn rejects_naive_and_invalid() {
        for input in [
            "",
            "2026-09-21",
            "2026-09-21T10:00:00",
            "2026-09-21T10:00:00z",
            "2026-09-21T24:00:00+08:00",
            "2026-09-21T10:00:60+08:00",
            "2026-09-21T10:00:00+24:00",
            "2026-09-21T10:00:00+23:59:60",
            "2026-13-01T10:00:00+08:00",
            "2026-02-29T10:00:00+08:00",
            "2026-09-21T10:00:00+08:00 ",
            "2026-09-21T10:00:00+08:00extra",
            "2026-09-21T10:00:00+8:00",
            "2026-1-01T10:00:00+08:00",
            "0000-01-01T00:00:00+08:00",
            "2026-09-2110:00:00+08:00",
        ] {
            assert!(parse_iso(input).is_none(), "should reject {input:?}");
        }
    }

    #[test]
    fn market_conversion_and_offsets() {
        let t = parse_iso("2026-09-21T02:00:00+00:00").unwrap();
        let m = t.in_market();
        assert_eq!(m.isoformat(), "2026-09-21T10:00:00+08:00");
        assert_eq!(m.date_iso(), "2026-09-21");
        assert_eq!(m.hour_minute(), (10, 0));
        assert_eq!(m.plus_minutes(5).isoformat(), "2026-09-21T10:05:00+08:00");
        assert_eq!(m.at_close().isoformat(), "2026-09-21T15:00:00+08:00");
        assert_eq!(t.plus_minutes(5).isoformat(), "2026-09-21T02:05:00+00:00");
        // Instant comparison ignores the offset representation.
        assert_eq!(t, m);
        assert_eq!(m.micros_since(&t), 0);
        // The market date of a quote converted from another zone.
        let q = parse_iso("2026-09-20T23:00:00-05:00").unwrap();
        assert_eq!(q.in_market().date_iso(), "2026-09-21");
        assert_eq!(q.date_iso(), "2026-09-20");
    }
}
