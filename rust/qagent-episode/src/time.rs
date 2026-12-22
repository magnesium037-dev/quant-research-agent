//! Timezone-aware evidence timestamps and `_when` helpers.
//!
//! The episode clock uses the Shanghai fixed offset (`+08:00`) for date-only values (end of
//! day) and for the daily 15:00 close cutoff, while full timestamps must carry an explicit
//! timezone. Comparisons happen on the instant (microseconds since the Unix epoch).

use qagent_data::time::{format_date, parse_py_date, PyDateTime};

use crate::error::{EpisodeError, EpisodeResult};

/// Shanghai market offset in seconds.
pub const MARKET_OFFSET: i32 = 8 * 3600;

/// An aware instant (microseconds since the Unix epoch, independent of the written offset).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp {
    pub micros: i128,
}

impl Stamp {
    pub fn from_pydatetime(value: &PyDateTime) -> Self {
        Self {
            micros: value.instant_micros(),
        }
    }
}

/// End-of-day (`23:59:59.999999`) at +08:00 for an ISO date value.
pub fn end_of_day(date: jiff::civil::Date) -> Stamp {
    let value = PyDateTime::new(
        date.year(),
        date.month() as u8,
        date.day() as u8,
        23,
        59,
        59,
        999_999,
        MARKET_OFFSET,
    );
    Stamp::from_pydatetime(&value)
}

/// `episode._timestamp`: `ValueError("Evidence requires an available_at timestamp")` for a
/// non-string/long value and `"Evidence requires an ISO date or timezone-aware timestamp"` for
/// malformed or naive ISO text.
pub fn evidence_timestamp(value: &qagent_paper::Json) -> EpisodeResult<Stamp> {
    let text = match value {
        qagent_paper::Json::Str(text) => text,
        _ => {
            return Err(EpisodeError::value(
                "Evidence requires an available_at timestamp",
            ))
        }
    };
    if text.chars().count() > 80 {
        return Err(EpisodeError::value(
            "Evidence requires an available_at timestamp",
        ));
    }
    parse_stamp(text).ok_or_else(|| {
        EpisodeError::value("Evidence requires an ISO date or timezone-aware timestamp")
    })
}

/// `trajectory._when`: the same accepted forms, returning `None` instead of raising.
pub fn parse_when(value: &qagent_paper::Json) -> Option<Stamp> {
    match value {
        qagent_paper::Json::Str(text) => parse_stamp(text),
        _ => None,
    }
}

fn parse_stamp(text: &str) -> Option<Stamp> {
    // `_when` has no length limit; `evidence_timestamp` applies the 80-character bound
    // before calling this.
    if text.chars().count() == 10 {
        let date = parse_py_date(text).ok()?;
        return Some(end_of_day(date));
    }
    parse_aware_datetime(text)
}

/// Python 3.12 `datetime.fromisoformat` subset used by `_timestamp` / `_when`:
/// extended/basic calendar and ISO-week dates, any single non-digit non-`Z` separator,
/// extended/basic times (`HH`, `HH:MM`, `HH:MM:SS`, `HHMM`, `HHMMSS`, fractions with `.` or
/// `,` including an empty fraction, truncated to microseconds), optional `Z`/`z` rules,
/// `±HH`, `±HHMM`, `±HHMMSS`, `±HH:MM`, `±HH:MM:SS`, a `:FF` fractional 4th segment, offset
/// fractions, offset components normalised by total seconds (<24h), and at most one space or
/// tab between the time and the offset/`Z`. Naive timestamps return `None`.
fn parse_aware_datetime(text: &str) -> Option<Stamp> {
    // Date prefix: extended calendar/week (10 chars), basic calendar (8 digits), or basic
    // ISO week (8 chars `YYYYWwwD`). CPython's date parser then consumes one arbitrary
    // separator character (including digits or lowercase `z`; uppercase `Z` is never a
    // separator) except that a basic ISO-week date followed directly by digits treats the
    // digits as the start of the time (`2024W01110:00:00`).
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum DateKind {
        Extended,
        BasicCalendar,
        BasicWeek,
    }
    let (date, date_len, kind) = {
        let extended = text.get(0..10).and_then(|prefix| {
            if prefix.as_bytes().get(4) == Some(&b'-') {
                parse_py_date(prefix).ok().map(|date| (date, 10usize))
            } else {
                None
            }
        });
        match extended {
            Some((date, len)) => (date, len, DateKind::Extended),
            None => {
                let prefix = text.get(0..8)?;
                let bytes = prefix.as_bytes();
                if bytes.iter().all(|byte| byte.is_ascii_digit()) {
                    (parse_py_date(prefix).ok()?, 8usize, DateKind::BasicCalendar)
                } else if bytes[4] == b'W'
                    && bytes
                        .iter()
                        .enumerate()
                        .all(|(index, byte)| index == 4 || byte.is_ascii_digit())
                {
                    (parse_py_date(prefix).ok()?, 8usize, DateKind::BasicWeek)
                } else {
                    return None;
                }
            }
        }
    };
    let rest = text.get(date_len..)?;
    if rest.is_empty() {
        return None;
    }
    let rest = if kind == DateKind::BasicWeek
        && rest
            .as_bytes()
            .first()
            .map(u8::is_ascii_digit)
            .unwrap_or(false)
    {
        rest
    } else {
        let mut chars = rest.chars();
        let separator = chars.next()?;
        if separator == 'Z' {
            return None;
        }
        chars.as_str()
    };
    if rest.is_empty() {
        return None;
    }
    // Offset starts at the first sign after the separator (time never contains a sign).
    let (time_raw, offset_text) = match rest.find(['+', '-']) {
        Some(index) => (&rest[..index], Some(&rest[index..])),
        None => (rest, None),
    };
    let (time_part, offset_micros): (&str, i64) = match offset_text {
        Some(offset) => {
            let mut time_part = time_raw;
            if time_part.ends_with('z') {
                // Lowercase `z` may only sit directly before the offset (`...z+08:00`).
                time_part = &time_part[..time_part.len() - 1];
                if time_part.ends_with(' ') || time_part.ends_with('\t') {
                    return None;
                }
            } else if time_part.ends_with('Z') {
                return None;
            } else if let Some(stripped) = time_part
                .strip_suffix(' ')
                .or_else(|| time_part.strip_suffix('\t'))
            {
                // A single space/tab before the offset is allowed only for a whole-second
                // time; `10:00:00.5 +08:00` is invalid in Python.
                if time_part.contains(['.', ',']) {
                    return None;
                }
                time_part = stripped;
            }
            (time_part, parse_offset_micros(offset)?)
        }
        None => {
            // Naive timestamps are rejected by `_timestamp` and return None for `_when`.
            let stripped = time_raw.strip_suffix('Z')?;
            let had_fraction = stripped.contains(['.', ',']);
            let time_part = if let Some(trimmed) = stripped
                .strip_suffix(' ')
                .or_else(|| stripped.strip_suffix('\t'))
            {
                if had_fraction {
                    return None;
                }
                trimmed
            } else {
                stripped
            };
            (time_part, 0)
        }
    };
    let (hour, minute, second, microsecond) = parse_time_part(time_part)?;
    let days = qagent_data::time::date_to_days(date);
    let local_micros = days * 86_400_000_000
        + i64::from(hour) * 3_600_000_000
        + i64::from(minute) * 60_000_000
        + i64::from(second) * 1_000_000
        + i64::from(microsecond);
    Some(Stamp {
        micros: i128::from(local_micros) - i128::from(offset_micros),
    })
}

fn parse_time_part(text: &str) -> Option<(u8, u8, u8, u32)> {
    if text.is_empty() || text.bytes().any(|byte| byte.is_ascii_whitespace()) {
        return None;
    }
    let (clock, fraction) = match text.find(['.', ',']) {
        Some(index) => (&text[..index], Some(&text[index + 1..])),
        None => (text, None),
    };
    if clock.contains(['.', ',']) {
        return None;
    }
    let parse_fraction = |digits: &str| -> Option<u32> {
        if digits.is_empty() {
            return Some(0);
        }
        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        fraction_micros(digits).and_then(|value| u32::try_from(value).ok())
    };
    let (hour, minute, second, microsecond);
    if clock.contains(':') {
        let parts: Vec<&str> = clock.split(':').collect();
        if !(2..=4).contains(&parts.len()) {
            return None;
        }
        // Colon time components are exactly two digits; an optional 4th `:FF` segment is a
        // fractional-seconds field (mutually exclusive with a `.`/`,` fraction).
        let width_parts = if parts.len() == 4 { 3 } else { parts.len() };
        if parts[..width_parts]
            .iter()
            .any(|part| part.len() != 2 || !part.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        let fraction_digits = if parts.len() == 4 {
            if fraction.is_some() || parts[3].is_empty() {
                return None;
            }
            Some(parts[3])
        } else {
            fraction
        };
        hour = parts[0].parse::<u8>().ok()?;
        minute = parts[1].parse::<u8>().ok()?;
        second = if parts.len() >= 3 {
            parts[2].parse::<u8>().ok()?
        } else {
            0
        };
        microsecond = match fraction_digits {
            Some(digits) => parse_fraction(digits)?,
            None => 0,
        };
    } else {
        // Basic (no-colon) time: CPython takes HH from the first 2 digits, MM from the next
        // 2 if present, SS from the next 2 if present and ignores further trailing digits
        // (`T100`, `T1000`, `T10000`, `T1234567` all parse; `T1` is rejected).
        if clock.len() < 2 || !clock.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        hour = clock[0..2].parse::<u8>().ok()?;
        minute = if clock.len() >= 4 {
            clock[2..4].parse::<u8>().ok()?
        } else {
            0
        };
        second = if clock.len() >= 6 {
            clock[4..6].parse::<u8>().ok()?
        } else {
            0
        };
        microsecond = match fraction {
            Some(digits) => parse_fraction(digits)?,
            None => 0,
        };
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some((hour, minute, second, microsecond))
}

fn fraction_micros(digits: &str) -> Option<i64> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let mut padded: String = digits.chars().take(6).collect();
    while padded.len() < 6 {
        padded.push('0');
    }
    padded.parse::<i64>().ok()
}

/// `±offset` in microseconds (`±HH`, `±HHMM`, `±HHMMSS`, `±HH:MM[:SS[:FF]]`, fractional
/// seconds via `.`/`,` or a 4th `:FF` segment, components normalised by total time; Python
/// requires the absolute offset to stay strictly below 24 hours).
fn parse_offset_micros(text: &str) -> Option<i64> {
    let (sign, rest) = match text.as_bytes().first()? {
        b'+' => (1i64, &text[1..]),
        b'-' => (-1i64, &text[1..]),
        _ => return None,
    };
    if rest.is_empty() || rest.bytes().any(|byte| byte.is_ascii_whitespace()) {
        return None;
    }
    let (clock, dot_fraction) = match rest.find(['.', ',']) {
        Some(index) => (&rest[..index], Some(&rest[index + 1..])),
        None => (rest, None),
    };
    if clock.contains(['.', ',']) {
        return None;
    }
    let (hours, minutes, seconds, fraction): (i64, i64, i64, Option<&str>);
    if clock.contains(':') {
        let parts: Vec<&str> = clock.split(':').collect();
        if !(2..=4).contains(&parts.len()) {
            return None;
        }
        // Every colon segment except the optional 4th `:FF` fractional segment must be
        // exactly two digits (`+8:00`, `+08:0`, `+008:00`, `+08:000`, `+08:0:0`, ... are
        // rejected by Python).
        let width_parts = if parts.len() == 4 { 3 } else { parts.len() };
        if parts[..width_parts]
            .iter()
            .any(|part| part.len() != 2 || !part.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        if parts.len() == 4 {
            // `:FF` is a fractional-digits segment; a separate `.`/`,` fraction plus a 4th
            // colon segment (`+08:00:00:00.5`) is rejected by Python.
            if dot_fraction.is_some()
                || parts[3].is_empty()
                || !parts[3].bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
        }
        hours = parts[0].parse::<i64>().ok()?;
        minutes = parts[1].parse::<i64>().ok()?;
        seconds = if parts.len() >= 3 {
            parts[2].parse::<i64>().ok()?
        } else {
            0
        };
        fraction = if parts.len() == 4 {
            Some(parts[3])
        } else {
            dot_fraction
        };
    } else {
        if !matches!(clock.len(), 2 | 4 | 6) || !clock.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        hours = clock[0..2].parse::<i64>().ok()?;
        minutes = if clock.len() >= 4 {
            clock[2..4].parse::<i64>().ok()?
        } else {
            0
        };
        seconds = if clock.len() == 6 {
            clock[4..6].parse::<i64>().ok()?
        } else {
            0
        };
        fraction = dot_fraction;
    }
    let frac = match fraction {
        Some(digits) => fraction_micros(digits)?,
        None => 0,
    };
    let total_seconds = hours * 3600 + minutes * 60 + seconds;
    if !(0..86400).contains(&total_seconds) {
        return None;
    }
    let micros = total_seconds * 1_000_000 + frac;
    if micros >= 86_400_000_000 {
        return None;
    }
    Some(sign * micros)
}

/// Date-only `YYYY-MM-DD` text from an execution day, for `_available` cutoff computation.
pub fn day_start_plus_15(date: &str) -> Option<Stamp> {
    let day = parse_py_date(date).ok()?;
    let value = PyDateTime::new(
        day.year(),
        day.month() as u8,
        day.day() as u8,
        15,
        0,
        0,
        0,
        MARKET_OFFSET,
    );
    Some(Stamp::from_pydatetime(&value))
}

/// `date.fromisoformat(text).isoformat() == text` check for `create_episode` dates.
pub fn parse_exact_date(text: &str) -> Option<jiff::civil::Date> {
    let date = parse_py_date(text).ok()?;
    if format_date(date) != text {
        return None;
    }
    Some(date)
}

/// ISO week-year and week number (`date.isocalendar()[:2]`).
pub fn iso_year_week(date: jiff::civil::Date) -> (i32, u8) {
    use qagent_data::time::days_from_civil;
    let weekday = date.weekday().to_monday_zero_offset() as i64;
    let days = days_from_civil(
        i64::from(date.year()),
        i64::from(date.month()),
        i64::from(date.day()),
    );
    // The Thursday of this ISO week determines the ISO year.
    let thursday = days + (3 - weekday);
    let (year, _month, _day) = qagent_data::time::civil_from_days(thursday);
    let jan4 = days_from_civil(i64::from(year), 1, 4);
    let offset = weekday_from_days(jan4);
    let week1_monday = jan4 - offset;
    let week = ((days - week1_monday) / 7 + 1) as u8;
    (i32::from(year), week)
}

fn weekday_from_days(days: i64) -> i64 {
    // 1970-01-01 was a Thursday (Monday=0 -> 3).
    (days + 3).rem_euclid(7)
}

#[cfg(test)]
mod tests {
    use super::*;
    use qagent_paper::Json;

    #[test]
    fn date_only_is_end_of_day_and_naive_is_rejected() {
        let end = evidence_timestamp(&Json::str("2024-04-08")).unwrap();
        let close = day_start_plus_15("2024-04-08").unwrap();
        assert!(end > close);
        assert_eq!(
            evidence_timestamp(&Json::str("2024-04-08T16:00:00"))
                .unwrap_err()
                .message(),
            "Evidence requires an ISO date or timezone-aware timestamp"
        );
        assert!(evidence_timestamp(&Json::str("2024-04-08T16:00:00+08:00")).unwrap() > close);
        assert!(evidence_timestamp(&Json::str("2024-04-08T15:00:00+08:00")).unwrap() <= close);
    }

    #[test]
    fn iso_weeks_cross_year() {
        let date = |y: i16, m: i8, d: i8| jiff::civil::Date::new(y, m, d).unwrap();
        assert_eq!(iso_year_week(date(2024, 1, 1)), (2024, 1));
        assert_eq!(iso_year_week(date(2023, 12, 29)), (2023, 52));
        assert_eq!(iso_year_week(date(2022, 1, 3)), (2022, 1));
        assert_eq!(iso_year_week(date(2021, 12, 31)), (2021, 52));
    }

    #[test]
    fn python_fromisoformat_forms_match_probe() {
        use qagent_paper::Json;
        let accepted: [(&str, i128); 16] = [
            ("2024-01-01T10:00:00Z", 1_704_103_200_000_000),
            ("2024-01-01T10:00:00+08", 1_704_074_400_000_000),
            ("2024-01-01T10:00:00+0800", 1_704_074_400_000_000),
            ("2024-01-01T10:00:00+08:00:00", 1_704_074_400_000_000),
            ("2024-01-01T10:00:00,123+08:00", 1_704_074_400_123_000),
            ("2024-01-01T10:00:00.123456789+08:00", 1_704_074_400_123_456),
            ("20240101T100000+08:00", 1_704_074_400_000_000),
            ("2024-01-01 10:00:00+08:00", 1_704_074_400_000_000),
            ("2024-01-01T10:00:00 +08:00", 1_704_074_400_000_000),
            ("2024-01-01T10:00+08:00", 1_704_074_400_000_000),
            ("2024-01-01T10:00:00.000000+08:00", 1_704_074_400_000_000),
            ("2024-W01-1T10:00:00+08:00", 1_704_074_400_000_000),
            ("2024-01-01T10:00:00+14:00", 1_704_052_800_000_000),
            ("2024-01-01T10:00:00.1+08:00", 1_704_074_400_100_000),
            ("2024-01-01T10:00:00.1234567+08:00", 1_704_074_400_123_456),
            ("2024-01-01", 1_704_124_799_999_999),
        ];
        for (text, expected) in accepted {
            let stamp = evidence_timestamp(&Json::str(text))
                .unwrap_or_else(|error| panic!("{text}: {error}"));
            assert_eq!(stamp.micros, expected, "{text}");
        }
        let rejected = [
            "2024-01-01T10:00:00z",
            "2024-01-01+08:00",
            "2024-01-01Z",
            "2024-01-01-05:00",
            " 2024-01-01T10:00:00+08:00",
            "2024-01-01T10:00:00+08:00 ",
            "2024-01-01T24:00:00+08:00",
            "2024-01-01T10:00:00",
        ];
        for text in rejected {
            assert!(
                evidence_timestamp(&Json::str(text)).is_err(),
                "{text} should be rejected"
            );
        }
    }
}
