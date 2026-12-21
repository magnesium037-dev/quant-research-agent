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
            out.push_str(&format!(".{:06}", self.microsecond));
        }
        let sign = if self.offset_secs < 0 { '-' } else { '+' };
        let abs = self.offset_secs.unsigned_abs();
        out.push_str(&format!("{sign}{:02}:{:02}", abs / 3600, (abs % 3600) / 60));
        if !abs.is_multiple_of(60) {
            out.push_str(&format!(":{:02}", abs % 60));
        }
        out
    }

    /// Parse the ISO forms CPython 3.12's `datetime.fromisoformat` accepts for `_time`:
    /// extended/basic dates (`YYYY-MM-DD`, `YYYYMMDD`, ISO week dates), optional
    /// `T`/space time (`HH:MM[:SS[.f...]]` or basic `HHMM[SS[.f...]]`, comma or dot
    /// decimal, fractions truncated to microseconds), and optional offsets
    /// (`±HH[:MM[:SS]]`, `±HHMM[SS]`, `Z`; lowercase `z` is rejected). Naive values get
    /// `MARKET_TZ` (`+08:00`). Like CPython, an offset on a *date-only* string is ignored
    /// and yields a naive midnight (`2026-09-16+00:00` → `2026-09-16T00:00:00+08:00`).
    pub fn from_iso(value: &str) -> Option<Self> {
        // CPython 3.12 `fromisoformat` accepts any single character as the date/time
        // separator (`T`, `t`, space, `_`, even `-` or `+`): `2026-09-16-05:00` is the
        // date followed by separator `-` and time `05:00` (naive 05:00), and
        // `2026-09-16+00:00` is separator `+` + time `00:00`. `2026-09-16Z` is accepted as
        // naive midnight.
        let mut found: Option<(Date, usize)> = None;
        for len in [10usize, 8, 7] {
            if value.len() < len {
                continue;
            }
            let Some(prefix) = value.get(..len) else {
                continue;
            };
            let Ok(date) = parse_py_date(prefix) else {
                continue;
            };
            let rest = &value[len..];
            if rest.is_empty()
                || !rest.starts_with(|c: char| c.is_ascii_digit() || c == '/' || c == 'W')
            {
                found = Some((date, len));
                break;
            }
        }
        let (date, date_len) = found?;
        let (year, month, day) = (date.year(), date.month() as u8, date.day() as u8);
        let rest = &value[date_len..];
        if rest.is_empty() || rest == "Z" {
            return Some(Self::new(year, month, day, 0, 0, 0, 0, MARKET_OFFSET));
        }
        // Skip one separator character (may be multi-byte, e.g. U+3000).
        let separator = rest.chars().next()?;
        let time_text = &rest[separator.len_utf8()..];
        if time_text.is_empty() {
            return None;
        }
        // Offset starts at the first '+'/'-', or a trailing uppercase 'Z'. Lowercase 'z'
        // is rejected by CPython.
        // Offset starts at the first '+'/'-' (time itself uses ':'/'.'/','), or a trailing
        // uppercase 'Z'. A lowercase 'z' is not accepted by CPython.
        let (time_body, offset) = if let Some(index) = time_text.find(['+', '-']) {
            (
                &time_text[..index],
                Some(parse_offset(&time_text[index..])?),
            )
        } else if let Some(body) = time_text.strip_suffix('Z') {
            (body, Some(0))
        } else if time_text.ends_with('z') {
            return None;
        } else {
            (time_text, None)
        };
        let (hour, minute, second, microsecond) = parse_time(time_body)?;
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

    /// Lenient Tencent `%Y%m%d%H%M%S` parser matching Python `strptime` with non-zero-padded
    /// fields: 14-digit timestamps use the exact split; 13-digit ones (e.g. `2026091815000`
    /// or `2026918150000`) backtrack over 1–2 digit month/day/hour/minute/second fields.
    pub fn parse_compact_timestamp(value: &str) -> Option<Self> {
        if !value.is_ascii() || !value.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if value.len() == 14 {
            return Self::parse_compact14(value);
        }
        if value.len() < 8 || value.len() > 14 {
            return None;
        }
        let year = value[0..4].parse::<i32>().ok()?;
        if !(1..=9999).contains(&year) {
            return None;
        }
        let rest = &value[4..];
        let rest_len = rest.len();
        // Python `strptime`'s regex is greedy for 2-digit fields; try 2-digit splits first.
        for lm in [2usize, 1] {
            for ld in [2usize, 1] {
                for lh in [2usize, 1] {
                    for lmi in [2usize, 1] {
                        if lm + ld + lh + lmi >= rest_len {
                            continue;
                        }
                        let ls = rest_len - (lm + ld + lh + lmi);
                        if !(1..=2).contains(&ls) {
                            continue;
                        }
                        let mut at = 0usize;
                        let mut take = |n: usize| -> Option<&str> {
                            let text = rest.get(at..at + n)?;
                            at += n;
                            Some(text)
                        };
                        let (Some(month), Some(day), Some(hour), Some(minute), Some(second)) =
                            (take(lm), take(ld), take(lh), take(lmi), take(ls))
                        else {
                            continue;
                        };
                        let (Ok(month), Ok(day), Ok(hour), Ok(minute), Ok(second)) = (
                            month.parse::<i32>(),
                            day.parse::<i32>(),
                            hour.parse::<i32>(),
                            minute.parse::<i32>(),
                            second.parse::<i32>(),
                        ) else {
                            continue;
                        };
                        if !(1..=12).contains(&month)
                            || day < 1
                            || i64::from(day) > days_in_month(i64::from(year), i64::from(month))
                            || !(0..=23).contains(&hour)
                            || !(0..=59).contains(&minute)
                            || !(0..=59).contains(&second)
                        {
                            continue;
                        }
                        return Some(Self::new(
                            year as i16,
                            month as u8,
                            day as u8,
                            hour as u8,
                            minute as u8,
                            second as u8,
                            0,
                            MARKET_OFFSET,
                        ));
                    }
                }
            }
        }
        None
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
        if !(1..=9999).contains(&year)
            || !(1..=12).contains(&month)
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

/// Time portion of an ISO datetime: `HH:MM[:SS[.f...]]` (extended) or `HHMM[SS[.f...]]`
/// (basic); the decimal separator may be `.` or `,` and fractions beyond microseconds are
/// truncated (CPython truncates, e.g. 7 digits → 6).
fn parse_time(text: &str) -> Option<(u8, u8, u8, u32)> {
    let (clock, fraction) = match text.find(['.', ',']) {
        Some(index) => (&text[..index], Some(&text[index + 1..])),
        None => (text, None),
    };
    let (hour, minute, second) = if clock.contains(':') {
        let parts: Vec<&str> = clock.split(':').collect();
        if parts.len() < 2 || parts.len() > 3 {
            return None;
        }
        // Extended times require exactly two digits per field (CPython rejects `T8:00:00`).
        if parts.iter().any(|part| part.len() != 2)
            || parts
                .iter()
                .any(|part| !part.bytes().all(|b| b.is_ascii_digit()))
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
        (hour, minute, second)
    } else {
        // Basic time: HHMM or HHMMSS.
        if !clock.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        match clock.len() {
            2 => (clock[0..2].parse::<u8>().ok()?, 0, 0),
            4 => (
                clock[0..2].parse::<u8>().ok()?,
                clock[2..4].parse::<u8>().ok()?,
                0,
            ),
            6 => (
                clock[0..2].parse::<u8>().ok()?,
                clock[2..4].parse::<u8>().ok()?,
                clock[4..6].parse::<u8>().ok()?,
            ),
            _ => return None,
        }
    };
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let microsecond = match fraction {
        None => 0,
        Some(digits) => {
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let truncated: String = digits.chars().take(6).collect();
            let padded = format!("{truncated:0<6}");
            padded.parse::<u32>().ok()?
        }
    };
    Some((hour, minute, second, microsecond))
}

/// Offset after a time: `+HH:MM[:SS]`, `+HHMM[SS]`, `+HH`, `-...`, or `Z` (no lowercase z).
fn parse_offset(text: &str) -> Option<i32> {
    if text == "Z" {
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
    if !rest.is_ascii() {
        return None;
    }
    let (h_text, m_text, s_text) = if let Some((h, tail)) = rest.split_once(':') {
        if let Some((m, s)) = tail.split_once(':') {
            (h, m, Some(s))
        } else {
            (h, tail, None)
        }
    } else if rest.len() == 2 {
        (rest, "00", None)
    } else if rest.len() == 4 {
        (&rest[..2], &rest[2..4], None)
    } else if rest.len() == 6 {
        (&rest[..2], &rest[2..4], Some(&rest[4..6]))
    } else {
        return None;
    };
    if h_text.len() != 2
        || m_text.len() != 2
        || !h_text.bytes().all(|b| b.is_ascii_digit())
        || !m_text.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let h = h_text.parse::<i32>().ok()?;
    let m = m_text.parse::<i32>().ok()?;
    let s = match s_text {
        None => 0,
        Some(s) => {
            if s.len() != 2 || !s.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            s.parse::<i32>().ok()?
        }
    };
    if h > 23 || m > 59 || s > 59 {
        return None;
    }
    Some(sign * (h * 3600 + m * 60 + s))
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
    // Non-ASCII input can never be a valid ISO date; guarding here also keeps every byte
    // index below on a character boundary (no panic on arbitrary provider text).
    if !value.is_ascii() {
        return Err(invalid_isoformat(value));
    }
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
        // ISO weeks: week 1 contains January 4; Monday of week 1 is the Monday of that week.
        // Weekday offsets are derived from day numbers so year 9999 can still look at
        // January 4 of year 10000 without constructing an out-of-range civil date.
        let jan4_days = days_from_civil(i64::from(year), 1, 4);
        let week1_monday = jan4_days - iso_monday_offset(jan4_days);
        let next_jan4_days = days_from_civil(i64::from(year) + 1, 1, 4);
        let next_monday = next_jan4_days - iso_monday_offset(next_jan4_days);
        let weeks = (next_monday - week1_monday) / 7;
        // Reject week 53 when the year has only 52 ISO weeks.
        if i64::from(week) > weeks {
            return Err(invalid_isoformat(value));
        }
        let days = week1_monday + i64::from(week - 1) * 7 + i64::from(weekday - 1);
        let (y, m, d) = civil_from_days(days);
        // E.g. `9999-W52-6` is 10000-01-01: CPython's date range check message.
        if !(1..=9999).contains(&y) {
            return Err(DataError::value(format!("year {y} is out of range")));
        }
        let date = Date::new(y, m as i8, d as i8).map_err(|_| invalid_isoformat(value))?;
        return Ok(date);
    }
    Err(invalid_isoformat(value))
}

/// Monday-zero weekday offset from days since 1970-01-01 (a Thursday = offset 3).
fn iso_monday_offset(days: i64) -> i64 {
    (days + 3).rem_euclid(7)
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
    // Extended `YYYY-Www-D`.
    if bytes.len() == 10 && bytes[4] == b'-' && bytes[5] == b'W' && bytes[8] == b'-' {
        let year = value[0..4].parse::<i32>().ok()?;
        let week = value[6..8].parse::<u8>().ok()?;
        let weekday = value[9..10].parse::<u8>().ok()?;
        if (1..=7).contains(&weekday) && (1..=53).contains(&week) && (1..=9999).contains(&year) {
            return Some((year as i16, week, weekday));
        }
    }
    // Basic `YYYYWwwD`.
    if bytes.len() == 8 && bytes[4] == b'W' {
        let year = value[0..4].parse::<i32>().ok()?;
        let week = value[5..7].parse::<u8>().ok()?;
        let weekday = value[7..8].parse::<u8>().ok()?;
        if (1..=7).contains(&weekday) && (1..=53).contains(&week) && (1..=9999).contains(&year) {
            return Some((year as i16, week, weekday));
        }
    }
    // Week-only forms default to Monday (weekday 1), like CPython 3.12.
    if bytes.len() == 8 && bytes[4] == b'-' && bytes[5] == b'W' {
        let year = value[0..4].parse::<i32>().ok()?;
        let week = value[6..8].parse::<u8>().ok()?;
        if (1..=53).contains(&week) && (1..=9999).contains(&year) {
            return Some((year as i16, week, 1));
        }
    }
    if bytes.len() == 7 && bytes[4] == b'W' {
        let year = value[0..4].parse::<i32>().ok()?;
        let week = value[5..7].parse::<u8>().ok()?;
        if (1..=53).contains(&week) && (1..=9999).contains(&year) {
            return Some((year as i16, week, 1));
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
    // Safe slicing: non-ASCII text within the first 10 bytes never panics.
    if let Some(prefix) = text.get(..10) {
        if let Ok(date) = parse_py_date(prefix) {
            return Some(date);
        }
        // pandas-style "YYYY/MM/DD" prefix.
        let bytes = prefix.as_bytes();
        if prefix.is_ascii() && bytes[4] == b'/' && bytes[7] == b'/' {
            if let (Ok(y), Ok(m), Ok(d)) = (
                prefix[0..4].parse::<i32>(),
                prefix[5..7].parse::<u8>(),
                prefix[8..10].parse::<u8>(),
            ) {
                if let Ok((y, m, d)) = validate_civil(y, m, d) {
                    if let Ok(date) = Date::new(y, m as i8, d as i8) {
                        return Some(date);
                    }
                }
            }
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
        // ISO week-only forms default to Monday; weekdays are 1..=7; week 1 may fall in the
        // previous calendar year; year 9999 week dates can overflow into year 10000.
        for (text, expected) in [
            ("2024-W01", "2024-01-01"),
            ("2024W01", "2024-01-01"),
            ("2020-W53", "2020-12-28"),
            ("2020-W01-1", "2019-12-30"),
            ("2020W011", "2019-12-30"),
            ("9999-W52-5", "9999-12-31"),
            ("9999-W01-1", "9999-01-04"),
        ] {
            assert_eq!(
                format_date(parse_py_date(text).unwrap()),
                expected,
                "{text}"
            );
        }
        for text in [
            "2024-W01-8",
            "2024-W01-9",
            "2024-W01-0",
            "9999-W53-1",
            "0000-W01-1",
            "2024-W00-1",
            "2024-W54-1",
        ] {
            assert_eq!(
                parse_py_date(text).unwrap_err().message(),
                format!("Invalid isoformat string: '{text}'"),
                "{text}"
            );
        }
        for text in ["9999-W52-6", "9999-W52-7"] {
            assert_eq!(
                parse_py_date(text).unwrap_err().message(),
                "year 10000 is out of range",
                "{text}"
            );
        }
    }
}
