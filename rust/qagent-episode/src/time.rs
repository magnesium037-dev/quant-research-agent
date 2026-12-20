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

fn explicit_zone(text: &str) -> bool {
    if text.ends_with('Z') || text.ends_with('z') {
        return true;
    }
    text.get(10..)
        .map(|tail| tail.contains('+') || tail.contains('-'))
        .unwrap_or(false)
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
    if char_len > 80 || !explicit_zone(text) {
        return None;
    }
    let normalized = text.replace(['Z', 'z'], "+00:00");
    let stamp = PyDateTime::from_iso(&normalized)?;
    Some(Stamp::from_pydatetime(&stamp))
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
}
