//! Timezone-aware timestamps, Python-compatible ISO text, and injectable clocks.
//!
//! Python uses `datetime.now(timezone.utc)` (UTC `fetched_at`), `MARKET_TZ = +08:00` for
//! naive quote/calendar times, and `date.fromisoformat` for `_date`. The typed port keeps
//! a fixed-offset aware [`PyDateTime`] (microsecond precision, like Python) and computes
//! instants with exact integer arithmetic so no locale or host timezone leaks in.

use jiff::civil::Date;

use crate::error::DataError;

/// China market fixed offset in seconds (`MARKET_TZ`).
pub const MARKET_OFFSET: i32 = 8 * 3600;

/// A timezone-aware Python `datetime` with a fixed offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PyDateTime {
    pub year: i16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub microsecond: u32,
    /// Offset east of UTC in seconds (e.g. `28800` for `+08:00`).
    pub offset_secs: i32,
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Civil date for days since 1970-01-01.
pub fn civil_from_days(days: i64) -> (i16, u8, u8) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i16, m as u8, d as u8)
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

impl PyDateTime {
    /// Build from civil fields; `offset_secs` is the fixed UTC offset.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        year: i16,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
        microsecond: u32,
        offset_secs: i32,
    ) -> Self {
        Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            microsecond,
            offset_secs,
        }
    }

    /// Midnight UTC on the given civil date.
    pub fn utc_midnight(year: i16, month: u8, day: u8) -> Self {
        Self::new(year, month, day, 0, 0, 0, 0, 0)
    }

    /// Convert an instant (microseconds since Unix epoch) to a local time at `offset_secs`.
    pub fn from_epoch_micros(micros: i128, offset_secs: i32) -> Self {
        let local = micros + i128::from(offset_secs) * 1_000_000;
        let day_micros = 86_400_i128 * 1_000_000;
        let days = local.div_euclid(day_micros);
        let rem = local.rem_euclid(day_micros);
        let (year, month, day) = civil_from_days(days as i64);
        let secs = (rem / 1_000_000) as u32;
        let microsecond = (rem % 1_000_000) as u32;
        Self::new(
            year,
            month,
            day,
            (secs / 3600) as u8,
            ((secs % 3600) / 60) as u8,
            (secs % 60) as u8,
            microsecond,
            offset_secs,
        )
    }

    /// Microseconds since the Unix epoch (an instant, independent of the offset).
    pub fn instant_micros(&self) -> i128 {
        let days = days_from_civil(
            i64::from(self.year),
            i64::from(self.month),
            i64::from(self.day),
        );
        let secs =
            i128::from(self.hour) * 3600 + i128::from(self.minute) * 60 + i128::from(self.second);
        days as i128 * 86_400 * 1_000_000 + secs * 1_000_000 + i128::from(self.microsecond)
            - i128::from(self.offset_secs) * 1_000_000
    }

    /// Same instant expressed at another fixed offset.
    pub fn to_offset(&self, offset_secs: i32) -> Self {
        Self::from_epoch_micros(self.instant_micros(), offset_secs)
    }

    /// Local civil date as `YYYY-MM-DD` (Python `.date().isoformat()`).
    pub fn date_iso(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// Local civil date.
    pub fn date(&self) -> Date {
        Date::new(self.year, self.month as i8, self.day as i8).expect("validated date")
    }

    /// Python `datetime.isoformat()`: `YYYY-MM-DDTHH:MM:SS[.ffffff]±HH:MM`.
    pub fn isoformat(&self) -> String {
        let mut out = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        );
        if self.microsecond != 0 {
            if self.microsecond.is_multiple_of(1000) {
                out.push_str(&format!(".{:03}", self.microsecond / 1000));
            } else {
                out.push_str(&format!(".{:06}", self.microsecond));
            }
        }
        let sign = if self.offset_secs < 0 { '-' } else { '+' };
        let abs = self.offset_secs.unsigned_abs();
        out.push_str(&format!("{sign}{:02}:{:02}", abs / 3600, (abs % 3600) / 60));
        out
    }

    /// Parse the ISO subset Python's `datetime.fromisoformat` accepts for our inputs:
    /// `YYYY-MM-DD`, optional `T`/space time `HH:MM[:SS[.f]]`, optional `±HH:MM`/`±HHMM`/`Z`.
    /// Naive values get `MARKET_TZ` (`+08:00`), matching `_time`.
    pub fn from_iso(value: &str) -> Option<Self> {
        let date_part = value.get(0..10)?;
        let (year, month, day) = parse_extended_date(date_part)?;
        let mut rest = &value[10..];
        let (mut hour, mut minute, mut second, mut microsecond) = (0u8, 0u8, 0u8, 0u32);
        let mut offset: Option<i32> = None;
        if let Some(stripped) = rest.strip_prefix('T').or_else(|| rest.strip_prefix(' ')) {
            rest = stripped;
            // Time part ends at a sign or at the end.
            let (time_text, tail) = split_offset(rest);
            let (h, m, s, us) = parse_time(time_text)?;
            hour = h;
            minute = m;
            second = s;
            microsecond = us;
            rest = tail;
        }
        if !rest.is_empty() {
            if offset.is_some() {
                return None;
            }
            offset = Some(parse_offset(rest)?);
        }
        Some(Self::new(
            year,
            month,
            day,
            hour,
            minute,
            second,
            microsecond,
            offset.unwrap_or(MARKET_OFFSET),
        ))
    }

    /// Parse Tencent's `%Y%m%d%H%M%S` quote timestamp at `+08:00`.
    pub fn parse_compact14(value: &str) -> Option<Self> {
        let bytes = value.as_bytes();
        if bytes.len() != 14 || !bytes.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let num = |range: std::ops::Range<usize>| value[range].parse::<i32>().ok();
        let year = num(0..4)? as i16;
        let month = num(4..6)? as u8;
        let day = num(6..8)? as u8;
        let hour = num(8..10)? as u8;
        let minute = num(10..12)? as u8;
        let second = num(12..14)? as u8;
        if !(1..=12).contains(&month)
            || day < 1
            || i64::from(day) > days_in_month(i64::from(year), i64::from(month))
            || hour > 23
            || minute > 59
            || second > 59
        {
            return None;
        }
        Some(Self::new(
            year,
            month,
            day,
            hour,
            minute,
            second,
            0,
            MARKET_OFFSET,
        ))
    }

    /// Milliseconds since the Unix epoch (Python `round(time.time() * 1000)` style).
    pub fn epoch_millis(&self) -> i64 {
        (self.instant_micros() / 1000) as i64
    }
}

/// Python `_now()`: current UTC time with microsecond precision.
pub fn system_now_utc() -> PyDateTime {
    let micros = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => {
            i128::from(duration.as_secs()) * 1_000_000 + i128::from(duration.subsec_micros())
        }
        Err(error) => {
            let duration = error.duration();
            -(i128::from(duration.as_secs()) * 1_000_000 + i128::from(duration.subsec_micros()))
        }
    };
    PyDateTime::from_epoch_micros(micros, 0)
}

fn parse_extended_date(text: &str) -> Option<(i16, u8, u8)> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    if bytes
        .iter()
        .enumerate()
        .any(|(index, byte)| index != 4 && index != 7 && !byte.is_ascii_digit())
    {
        return None;
    }
    let year = text[0..4].parse::<i32>().ok()?;
    let month = text[5..7].parse::<u8>().ok()?;
    let day = text[8..10].parse::<u8>().ok()?;
    let (y, m, d) = validate_civil(year, month, day).ok()?;
    Some((y, m, d))
}

/// Validate civil components (Python `date` range 1..=9999).
pub fn validate_civil(year: i32, month: u8, day: u8) -> Result<(i16, u8, u8), String> {
    if !(1..=9999).contains(&year) {
        return Err(format!("year {year} is out of range"));
    }
    if !(1..=12).contains(&month) {
        return Err("month must be in 1..12".to_string());
    }
    if day < 1 || i64::from(day) > days_in_month(i64::from(year), i64::from(month)) {
        return Err("day is out of range for month".to_string());
    }
    Ok((year as i16, month, day))
}

/// Split a time+offset tail at the first `+`/`-`/`Z` (after at least one time char).
fn split_offset(text: &str) -> (&str, &str) {
    if let Some(index) = text.find(['+', '-', 'Z', 'z']) {
        (&text[..index], &text[index..])
    } else {
        (text, "")
    }
}

fn parse_time(text: &str) -> Option<(u8, u8, u8, u32)> {
    let (clock, fraction) = match text.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (text, None),
    };
    let parts: Vec<&str> = clock.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    if parts.iter().any(|part| part.is_empty() || part.len() > 2)
        || parts.iter().any(|p| !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let hour = parts[0].parse::<u8>().ok()?;
    let minute = parts[1].parse::<u8>().ok()?;
    let second = if parts.len() == 3 {
        parts[2].parse::<u8>().ok()?
    } else {
        0
    };
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let microsecond = match fraction {
        None => 0,
        Some(digits) => {
            if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            let padded = format!("{digits:0<6}");
            padded.parse::<u32>().ok()?
        }
    };
    Some((hour, minute, second, microsecond))
}

fn parse_offset(text: &str) -> Option<i32> {
    if text == "Z" || text == "z" {
        return Some(0);
    }
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let (sign, rest) = match bytes[0] {
        b'+' => (1, &text[1..]),
        b'-' => (-1, &text[1..]),
        _ => return None,
    };
    let (hours, minutes) = match rest.split_once(':') {
        Some((h, m)) => (h, m),
        None => {
            if rest.len() == 4 {
                (&rest[..2], &rest[2..])
            } else if rest.len() == 2 {
                (rest, "00")
            } else {
                return None;
            }
        }
    };
    if hours.len() != 2 || minutes.len() != 2 {
        return None;
    }
    if !hours.bytes().all(|b| b.is_ascii_digit()) || !minutes.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let h = hours.parse::<i32>().ok()?;
    let m = minutes.parse::<i32>().ok()?;
    if h > 23 || m > 59 {
        return None;
    }
    Some(sign * (h * 3600 + m * 60))
}

/// `_time(value)` from a string: replace `Z` with `+00:00`, parse ISO; naive gets `+08:00`.
pub fn parse_python_time(value: &str) -> Option<PyDateTime> {
    PyDateTime::from_iso(&value.replace('Z', "+00:00"))
}

/// `_date(value)`: `date.fromisoformat(value).isoformat()`.
///
/// Accepts the ISO forms CPython 3.12 accepts for `date.fromisoformat`: extended
/// `YYYY-MM-DD`, basic `YYYYMMDD`, and ISO week dates `YYYY-Www-D` / `YYYYWwwD`.
pub fn parse_py_date(value: &str) -> Result<Date, DataError> {
    let bytes = value.as_bytes();
    if bytes.len() == 10 && bytes[4] == b'-' && bytes[7] == b'-' {
        return make_date(
            value[0..4].parse::<i32>().ok(),
            value[5..7].parse::<u8>().ok(),
            value[8..10].parse::<u8>().ok(),
            value,
        );
    }
    if bytes.len() == 8 && bytes.iter().all(u8::is_ascii_digit) {
        return make_date(
            value[0..4].parse::<i32>().ok(),
            value[4..6].parse::<u8>().ok(),
            value[6..8].parse::<u8>().ok(),
            value,
        );
    }
    if let Some((year, week, weekday)) = parse_week_date(value) {
        let jan4 = Date::new(year, 1, 4).map_err(|_| invalid_isoformat(value))?;
        let monday_offset = i64::from(jan4.weekday().to_monday_zero_offset());
        let week1_monday = days_from_civil(i64::from(year), 1, 4) - monday_offset;
        let days = week1_monday + i64::from(week - 1) * 7 + i64::from(weekday - 1);
        let (y, m, d) = civil_from_days(days);
        let date = Date::new(y, m as i8, d as i8).map_err(|_| invalid_isoformat(value))?;
        // Reject week 53 when the year has only 52 ISO weeks.
        let next_jan4 = Date::new(year + 1, 1, 4).map_err(|_| invalid_isoformat(value))?;
        let next_monday = days_from_civil(i64::from(year) + 1, 1, 4)
            - i64::from(next_jan4.weekday().to_monday_zero_offset());
        let weeks = (next_monday - week1_monday) / 7;
        if i64::from(week) > weeks || date.year() != year {
            return Err(invalid_isoformat(value));
        }
        return Ok(date);
    }
    Err(invalid_isoformat(value))
}

fn make_date(
    year: Option<i32>,
    month: Option<u8>,
    day: Option<u8>,
    text: &str,
) -> Result<Date, DataError> {
    let (Some(year), Some(month), Some(day)) = (year, month, day) else {
        return Err(invalid_isoformat(text));
    };
    let (y, m, d) = validate_civil(year, month, day).map_err(DataError::value)?;
    Date::new(y, m as i8, d as i8).map_err(|_| invalid_isoformat(text))
}

fn parse_week_date(value: &str) -> Option<(i16, u8, u8)> {
    let bytes = value.as_bytes();
    if bytes.len() == 10 && bytes[4] == b'-' && bytes[5] == b'W' && bytes[8] == b'-' {
        let year = value[0..4].parse::<i32>().ok()?;
        let week = value[6..8].parse::<u8>().ok()?;
        let weekday = value[9..10].parse::<u8>().ok()?;
        if (1..=9).contains(&weekday) && (1..=53).contains(&week) && (1..=9999).contains(&year) {
            return Some((year as i16, week, weekday));
        }
    }
    if bytes.len() == 8 && bytes[4] == b'W' {
        let year = value[0..4].parse::<i32>().ok()?;
        let week = value[5..7].parse::<u8>().ok()?;
        let weekday = value[7..8].parse::<u8>().ok()?;
        if (1..=9).contains(&weekday) && (1..=53).contains(&week) && (1..=9999).contains(&year) {
            return Some((year as i16, week, weekday));
        }
    }
    None
}

fn invalid_isoformat(value: &str) -> DataError {
    DataError::value(format!("Invalid isoformat string: '{value}'"))
}

/// Clock injection point (`_now()`).
pub trait Clock: Send + Sync {
    /// Current UTC time with microsecond precision.
    fn now_utc(&self) -> PyDateTime;
}

/// Real system clock (`datetime.now(timezone.utc)`).
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_utc(&self) -> PyDateTime {
        system_now_utc()
    }
}

/// Fixed clock for offline tests and the differential driver.
#[derive(Debug, Clone, Copy)]
pub struct FixedClock(pub PyDateTime);

impl Clock for FixedClock {
    fn now_utc(&self) -> PyDateTime {
        self.0
    }
}

/// Format a `jiff` civil date as `YYYY-MM-DD`.
pub fn format_date(date: Date) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

/// Convert a civil date to days since 1970-01-01.
pub fn date_to_days(date: Date) -> i64 {
    days_from_civil(
        i64::from(date.year()),
        i64::from(date.month()),
        i64::from(date.day()),
    )
}

/// Convert days since 1970-01-01 to a civil date (if representable).
pub fn days_to_date(days: i64) -> Option<Date> {
    let (year, month, day) = civil_from_days(days);
    Date::new(year, month as i8, day as i8).ok()
}

/// Parse a plain `YYYY-MM-DD` date (used by `_parse_history` date bounds and data rows).
pub fn parse_plain_date(value: &str) -> Option<Date> {
    let date = parse_py_date(value).ok()?;
    Some(date)
}

/// Parse a date from the first 10 characters or a full ISO timestamp's date part.
pub fn parse_date_prefix(value: &str) -> Option<Date> {
    let text = value.trim();
    if text.len() >= 10 {
        if let Ok(date) = parse_py_date(&text[..10]) {
            return Some(date);
        }
    }
    parse_plain_date(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_isoformat_and_offsets() {
        let now = PyDateTime::utc_midnight(2026, 9, 17);
        assert_eq!(now.isoformat(), "2026-09-17T00:00:00+00:00");
        assert_eq!(now.to_offset(MARKET_OFFSET).date_iso(), "2026-09-17");
        let zoned = PyDateTime::new(2026, 9, 18, 15, 0, 0, 0, MARKET_OFFSET);
        assert_eq!(zoned.isoformat(), "2026-09-18T15:00:00+08:00");
        assert_eq!(
            parse_python_time("2026-09-16 08:00:00")
                .unwrap()
                .isoformat(),
            "2026-09-16T08:00:00+08:00"
        );
        assert_eq!(
            parse_python_time("2026-09-01").unwrap().isoformat(),
            "2026-09-01T00:00:00+08:00"
        );
        assert_eq!(
            parse_python_time("2026-09-16T00:00:00Z")
                .unwrap()
                .isoformat(),
            "2026-09-16T00:00:00+00:00"
        );
        assert_eq!(
            parse_python_time("2026-09-16T00:00:00.123456+00:00")
                .unwrap()
                .isoformat(),
            "2026-09-16T00:00:00.123456+00:00"
        );
        assert!(parse_python_time("unknown").is_none());
        assert!(parse_python_time("").is_none());
        assert_eq!(
            PyDateTime::parse_compact14("20260918150000")
                .unwrap()
                .isoformat(),
            "2026-09-18T15:00:00+08:00"
        );
        assert!(PyDateTime::parse_compact14("20261318150000").is_none());
    }

    #[test]
    fn dates_match_python_fromisoformat() {
        assert_eq!(
            format_date(parse_py_date("2024-01-02").unwrap()),
            "2024-01-02"
        );
        assert_eq!(
            format_date(parse_py_date("20240101").unwrap()),
            "2024-01-01"
        );
        assert_eq!(
            format_date(parse_py_date("2024-W01-1").unwrap()),
            "2024-01-01"
        );
        assert_eq!(
            format_date(parse_py_date("2024W011").unwrap()),
            "2024-01-01"
        );
        assert_eq!(
            parse_py_date("not-a-date").unwrap_err().message(),
            "Invalid isoformat string: 'not-a-date'"
        );
        assert_eq!(
            parse_py_date("2024-1-1").unwrap_err().message(),
            "Invalid isoformat string: '2024-1-1'"
        );
        assert_eq!(
            parse_py_date("2024-02-30").unwrap_err().message(),
            "day is out of range for month"
        );
        assert_eq!(
            parse_py_date("2024-13-01").unwrap_err().message(),
            "month must be in 1..12"
        );
    }
}
