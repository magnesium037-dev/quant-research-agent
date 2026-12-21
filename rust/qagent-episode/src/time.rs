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
    let char_len = text.chars().count();
    if char_len == 10 {
        let date = parse_py_date(text).ok()?;
        return Some(end_of_day(date));
    }
    if char_len > 80 {
        return None;
    }
    parse_aware_datetime(text)
}

/// Python `datetime.fromisoformat` subset used by `_timestamp` / `_when`:
/// extended/basic calendar and ISO week dates, `T`/space (one char) separator,
/// extended/basic times, `.`/`,` fractions truncated to microseconds, optional `Z`
/// (uppercase only), `±HH`, `±HHMM`, `±HH:MM`, `±HHMMSS`, `±HH:MM:SS` and blanks between the
/// time and offset. Naive timestamps return `None` (the callers reject them).
fn parse_aware_datetime(text: &str) -> Option<Stamp> {
    // Date prefix: extended/week (10 chars) or basic (8 digits).
    let (date, date_len) = {
        let first10 = text.get(0..10);
        let candidate = first10.and_then(|prefix| {
            if prefix.as_bytes().get(4) == Some(&b'-') || prefix.as_bytes().get(4) == Some(&b'W') {
                parse_py_date(prefix).ok().map(|date| (date, 10usize))
            } else {
                None
            }
        });
        match candidate {
            Some(found) => found,
            None => {
                let prefix = text.get(0..8)?;
                if !prefix.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                (parse_py_date(prefix).ok()?, 8usize)
            }
        }
    };
    // Exactly one separator char between date and time (Python accepts any non-digit char).
    let rest = text.get(date_len..)?;
    let mut chars = rest.chars();
    let separator = chars.next()?;
    if separator.is_ascii_digit() {
        return None;
    }
    let rest = chars.as_str();
    if rest.is_empty() {
        return None;
    }
    // Offset starts at the first sign or Z/z after the time; blanks may precede it.
    let offset_index = rest
        .char_indices()
        .find(|(_, ch)| matches!(ch, '+' | '-' | 'Z' | 'z'))
        .map(|(index, _)| index);
    let (time_text, offset_text) = match offset_index {
        Some(index) => {
            let (time_part, offset_part) = rest.split_at(index);
            (time_part.trim_end_matches([' ', '\t']), offset_part)
        }
        None => (rest.trim_end_matches([' ', '\t']), ""),
    };
    if offset_text.is_empty() || offset_text.chars().any(|ch| ch.is_whitespace()) {
        return None;
    }
    let (hour, minute, second, microsecond) = parse_time_part(time_text)?;
    let offset_secs = parse_offset_part(offset_text)?;
    let value = PyDateTime::new(
        date.year(),
        date.month() as u8,
        date.day() as u8,
        hour,
        minute,
        second,
        microsecond,
        offset_secs,
    );
    Some(Stamp::from_pydatetime(&value))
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
    let microsecond = match fraction {
        None => 0,
        Some(digits) => {
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            let mut padded: String = digits.chars().take(6).collect();
            while padded.len() < 6 {
                padded.push('0');
            }
            padded.parse::<u32>().ok()?
        }
    };
    let (hour, minute, second);
    if clock.contains(':') {
        let parts: Vec<&str> = clock.split(':').collect();
        if !(2..=3).contains(&parts.len())
            || parts
                .iter()
                .any(|part| part.len() != 2 || !part.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        hour = parts[0].parse::<u8>().ok()?;
        minute = parts[1].parse::<u8>().ok()?;
        second = if parts.len() == 3 {
            parts[2].parse::<u8>().ok()?
        } else {
            0
        };
    } else {
        if !matches!(clock.len(), 4 | 6) || !clock.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        hour = clock[0..2].parse::<u8>().ok()?;
        minute = clock[2..4].parse::<u8>().ok()?;
        second = if clock.len() == 6 {
            clock[4..6].parse::<u8>().ok()?
        } else {
            0
        };
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some((hour, minute, second, microsecond))
}

fn parse_offset_part(text: &str) -> Option<i32> {
    if text == "Z" {
        return Some(0);
    }
    let bytes = text.as_bytes();
    let (sign, rest) = match bytes.first()? {
        b'+' => (1i32, &text[1..]),
        b'-' => (-1i32, &text[1..]),
        _ => return None,
    };
    let (hours, minutes, seconds) = if rest.contains(':') {
        let parts: Vec<&str> = rest.split(':').collect();
        if !(2..=3).contains(&parts.len()) {
            return None;
        }
        if parts
            .iter()
            .any(|part| part.len() != 2 || !part.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        (
            parts[0].parse::<i32>().ok()?,
            parts[1].parse::<i32>().ok()?,
            if parts.len() == 3 {
                parts[2].parse::<i32>().ok()?
            } else {
                0
            },
        )
    } else {
        if !matches!(rest.len(), 2 | 4 | 6) || !rest.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        (
            rest[0..2].parse::<i32>().ok()?,
            if rest.len() >= 4 {
                rest[2..4].parse::<i32>().ok()?
            } else {
                0
            },
            if rest.len() == 6 {
                rest[4..6].parse::<i32>().ok()?
            } else {
                0
            },
        )
    };
    if hours > 23 || minutes > 59 || seconds > 59 {
        return None;
    }
    Some(sign * (hours * 3600 + minutes * 60 + seconds))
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
