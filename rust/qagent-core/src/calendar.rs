//! Trading calendar: raw input types, validation, and the `W-FRI` weekly schedule.
//!
//! The original works on a `pandas.DatetimeIndex`: `validate_calendar` rejects anything
//! that is not a non-empty, NaN-free, duplicate-free, monotonic, timezone-naive index whose
//! timestamps are all midnight, with the single message `Invalid trading calendar`.
//! `weekly_schedule` then pairs adjacent sessions whose `to_period("W-FRI")` differs.
//!
//! The reusable output is [`TradingCalendar`] (strictly ascending, timezone-free
//! [`jiff::civil::Date`]s, which are always normalized dates). Raw input stays expressive
//! through [`CalendarInput`] / [`RawTimestamp`] so every Python rejection path is
//! reproducible and differential-tested.

pub use jiff::civil::{Date, Time};

use jiff::Span;

use crate::error::StrategyError;
use crate::pyjson::PyJson;

/// A timezone-free date-time used as a frame index entry.
///
/// Daily bars use midnight (`time == 00:00:00`); the time-of-day is kept so that
/// `validate_frame`'s `frame.index.equals(expected)` and `rotation_targets`'s
/// `calendar.get_loc(day)` can reproduce pandas' exact-timestamp behavior (including the
/// `KeyError` text for a non-normalized close index) instead of silently dropping time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FrameTimestamp {
    pub date: Date,
    pub time: Time,
}

impl FrameTimestamp {
    /// Date + time-of-day, both timezone-free.
    pub fn new(date: Date, time: Time) -> Self {
        Self { date, time }
    }

    /// Normalized timestamp: midnight on `date`.
    pub fn midnight(date: Date) -> Self {
        Self {
            date,
            time: Time::midnight(),
        }
    }

    /// `true` when the time-of-day is exactly `00:00:00.000000000`.
    pub fn is_midnight(&self) -> bool {
        self.time == Time::midnight()
    }

    /// Harness/index text: `YYYY-MM-DD` at midnight, otherwise `YYYY-MM-DD HH:MM:SS`.
    pub fn iso(&self) -> String {
        if self.is_midnight() {
            format_date(self.date)
        } else {
            format!(
                "{} {:02}:{:02}:{:02}",
                format_date(self.date),
                self.time.hour(),
                self.time.minute(),
                self.time.second()
            )
        }
    }

    /// `pandas.Timestamp` repr without the surrounding `Timestamp(...)` wrapper, as used by
    /// `KeyError: Timestamp('2024-01-06 00:00:00')`. pandas does not zero-pad years below
    /// 1000 in this repr (`Timestamp('1-01-01 00:00:00')`).
    pub fn timestamp_repr(&self) -> String {
        format!(
            "{}-{:02}-{:02} {:02}:{:02}:{:02}",
            self.date.year(),
            self.date.month(),
            self.date.day(),
            self.time.hour(),
            self.time.minute(),
            self.time.second()
        )
    }
}

impl From<Date> for FrameTimestamp {
    fn from(date: Date) -> Self {
        Self::midnight(date)
    }
}

/// One raw entry of a pandas `DatetimeIndex`, before validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawTimestamp {
    /// `NaT` (a missing timestamp).
    NaT,
    /// A timezone-naive timestamp; normalized iff its time-of-day is midnight.
    Naive(FrameTimestamp),
    /// A timezone-aware timestamp. Any timezone makes a calendar / frame index invalid for
    /// this module; the offset is kept only so raw fixtures stay self-describing.
    Zoned {
        date: Date,
        time: Time,
        offset_seconds: i32,
    },
}

impl RawTimestamp {
    /// Timezone-naive midnight entry for a date.
    pub fn midnight(date: Date) -> Self {
        Self::Naive(FrameTimestamp::midnight(date))
    }

    /// Timezone-naive date + time entry.
    pub fn naive(date: Date, time: Time) -> Self {
        Self::Naive(FrameTimestamp::new(date, time))
    }

    /// Timezone-aware entry.
    pub fn zoned(date: Date, time: Time, offset_seconds: i32) -> Self {
        Self::Zoned {
            date,
            time,
            offset_seconds,
        }
    }

    /// `true` for `NaT`.
    pub fn is_nat(&self) -> bool {
        matches!(self, Self::NaT)
    }

    /// The timestamp when it is timezone-naive; `None` for `NaT` or zoned entries.
    pub fn as_naive(&self) -> Option<FrameTimestamp> {
        match self {
            Self::Naive(stamp) => Some(*stamp),
            Self::NaT | Self::Zoned { .. } => None,
        }
    }
}

/// Raw calendar input: the contents of a pandas `DatetimeIndex`, or a marker for any other
/// object (`list`, `RangeIndex`, a `date` index, ...), which `validate_calendar` rejects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarInput {
    /// A `DatetimeIndex` with these raw entries.
    Datetime(Vec<RawTimestamp>),
    /// Any non-`DatetimeIndex` object. Used by `validate_calendar`/`weekly_schedule`/
    /// `rotation_targets` (invalid calendar) and by `validate_frame`'s `expected` argument
    /// (`frame.index.equals(expected)` is `False`, so dates count as missing).
    NotDatetimeIndex,
}

impl CalendarInput {
    /// A `DatetimeIndex` made of normalized midnight dates.
    pub fn from_dates(dates: impl IntoIterator<Item = Date>) -> Self {
        Self::Datetime(dates.into_iter().map(RawTimestamp::midnight).collect())
    }

    /// A raw `DatetimeIndex`.
    pub fn from_raw(entries: Vec<RawTimestamp>) -> Self {
        Self::Datetime(entries)
    }

    /// Whether the input models a pandas `DatetimeIndex`.
    pub fn is_datetime_index(&self) -> bool {
        matches!(self, Self::Datetime(_))
    }
}

impl From<&TradingCalendar> for CalendarInput {
    fn from(calendar: &TradingCalendar) -> Self {
        Self::from_dates(calendar.dates().iter().copied())
    }
}

/// A validated trading calendar: non-empty, strictly ascending, timezone-free dates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradingCalendar {
    dates: Vec<Date>,
}

impl TradingCalendar {
    /// Validate a date sequence exactly like `validate_calendar`: empty, duplicate or
    /// non-ascending input raises `ValueError: Invalid trading calendar`.
    pub fn new(dates: impl IntoIterator<Item = Date>) -> Result<Self, StrategyError> {
        let dates: Vec<Date> = dates.into_iter().collect();
        if dates.is_empty() || dates.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(invalid_calendar());
        }
        Ok(Self { dates })
    }

    /// The normalized trading dates.
    pub fn dates(&self) -> &[Date] {
        &self.dates
    }

    /// Number of sessions (always at least one).
    pub fn len(&self) -> usize {
        self.dates.len()
    }

    /// A validated calendar is never empty; present for API symmetry.
    pub fn is_empty(&self) -> bool {
        self.dates.is_empty()
    }

    /// `calendar.get_loc(day)` for a normalized date: position, or `None` (KeyError).
    pub fn get_loc(&self, date: Date) -> Option<usize> {
        self.dates.binary_search(&date).ok()
    }

    /// Pairs of last session of a `W-FRI` week and next week's first session.
    ///
    /// `day.to_period("W-FRI")` identifies the Saturday..Friday week ending on that Friday;
    /// adjacent sessions form a pair exactly when those week labels differ.
    pub fn weekly_schedule(&self) -> Vec<(Date, Date)> {
        self.dates
            .windows(2)
            .filter(|pair| week_end(pair[0]) != week_end(pair[1]))
            .map(|pair| (pair[0], pair[1]))
            .collect()
    }

    /// Array of `YYYY-MM-DD` strings, the harness representation of a `DatetimeIndex`.
    pub fn to_pyjson(&self) -> PyJson {
        PyJson::Array(
            self.dates
                .iter()
                .map(|date| PyJson::Str(format_date(*date)))
                .collect(),
        )
    }

    /// Compact JSON text for [`TradingCalendar::to_pyjson`].
    pub fn to_json(&self) -> String {
        self.to_pyjson().dumps()
    }
}

/// `YYYY-MM-DD` text for a date (ISO 8601, zero-padded).
pub fn format_date(date: Date) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

/// The Friday ending the `W-FRI` week that contains `date`.
///
/// pandas' `W-FRI` period runs Saturday..Friday: a Friday belongs to the week ending that
/// day, a Saturday to the week ending six days later, a Sunday to the one ending five days
/// later. For Monday..Friday sessions this is the containing ISO week; weekend dates (which
/// `validate_calendar` does not forbid) follow the Saturday-start rule, verified against
/// pandas 2.3.3 in the differential cases.
pub fn week_end(date: Date) -> Date {
    let offset = (4 - i32::from(date.weekday().to_monday_zero_offset())).rem_euclid(7);
    // The last representable date, 9999-12-31, is a Friday, so `date + offset` never
    // leaves jiff's 0001..=9999 civil range.
    date.checked_add(Span::new().days(offset)).unwrap_or(date)
}

fn invalid_calendar() -> StrategyError {
    StrategyError::value("Invalid trading calendar")
}

/// Validate a raw calendar like `validate_calendar`.
///
/// Python's condition chain is: not a `DatetimeIndex` -> empty -> `hasnans` -> duplicates
/// -> not monotonic increasing -> `tz is not None` -> not `equals(normalize())`. Every
/// failing branch raises the same `ValueError("Invalid trading calendar")`, so the Rust
/// checks may reject any of those states whenever they occur; any invalid input must be
/// rejected and all valid inputs must pass.
pub fn validate_calendar(calendar: &CalendarInput) -> Result<TradingCalendar, StrategyError> {
    let CalendarInput::Datetime(entries) = calendar else {
        return Err(invalid_calendar());
    };
    if entries.is_empty() {
        return Err(invalid_calendar());
    }
    let mut dates = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            RawTimestamp::NaT => return Err(invalid_calendar()),
            RawTimestamp::Zoned { .. } => return Err(invalid_calendar()),
            RawTimestamp::Naive(stamp) if !stamp.is_midnight() => return Err(invalid_calendar()),
            RawTimestamp::Naive(stamp) => dates.push(stamp.date),
        }
    }
    // All remaining entries are normalized dates; duplicates and non-increasing order are
    // both rejected by the strict-ascending check (`is_monotonic_increasing` +
    // `has_duplicates` in pandas).
    TradingCalendar::new(dates)
}

/// `weekly_schedule`: validate the calendar, then return
/// `(last session of a week, first session of the next week)` pairs.
pub fn weekly_schedule(calendar: &CalendarInput) -> Result<Vec<(Date, Date)>, StrategyError> {
    Ok(validate_calendar(calendar)?.weekly_schedule())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i16, month: i8, day: i8) -> Date {
        Date::new(year, month, day).unwrap()
    }

    #[test]
    fn week_end_matches_pandas_w_fri() {
        // Friday -> itself; Saturday -> next Friday; Sunday -> next Friday; Monday -> Friday.
        assert_eq!(week_end(date(2024, 1, 5)), date(2024, 1, 5));
        assert_eq!(week_end(date(2024, 1, 6)), date(2024, 1, 12));
        assert_eq!(week_end(date(2024, 1, 7)), date(2024, 1, 12));
        assert_eq!(week_end(date(2024, 1, 8)), date(2024, 1, 12));
        assert_eq!(week_end(date(2024, 1, 11)), date(2024, 1, 12));
        assert_eq!(week_end(date(2021, 12, 31)), date(2021, 12, 31));
        assert_eq!(week_end(date(2022, 1, 3)), date(2022, 1, 7));
        assert_eq!(week_end(date(2024, 12, 30)), date(2025, 1, 3));
        assert_eq!(week_end(date(9999, 12, 31)), date(9999, 12, 31));
    }

    #[test]
    fn validate_calendar_rejects_every_python_invalid_state() {
        let expected = StrategyError::value("Invalid trading calendar");
        let cases = [
            CalendarInput::NotDatetimeIndex,
            CalendarInput::Datetime(vec![]),
            CalendarInput::Datetime(vec![RawTimestamp::NaT]),
            CalendarInput::from_raw(vec![
                RawTimestamp::midnight(date(2024, 1, 2)),
                RawTimestamp::midnight(date(2024, 1, 2)),
            ]),
            CalendarInput::from_raw(vec![
                RawTimestamp::midnight(date(2024, 1, 3)),
                RawTimestamp::midnight(date(2024, 1, 2)),
            ]),
            CalendarInput::from_raw(vec![RawTimestamp::zoned(
                date(2024, 1, 2),
                Time::midnight(),
                8 * 3600,
            )]),
            CalendarInput::from_raw(vec![RawTimestamp::naive(
                date(2024, 1, 2),
                Time::new(9, 30, 0, 0).unwrap(),
            )]),
        ];
        for case in cases {
            assert_eq!(validate_calendar(&case).unwrap_err(), expected, "{case:?}");
        }
    }

    #[test]
    fn weekly_schedule_handles_short_week_and_year_boundary() {
        let short = CalendarInput::from_dates([
            date(2024, 1, 1),
            date(2024, 1, 2),
            date(2024, 1, 3),
            date(2024, 1, 4),
            date(2024, 1, 8),
            date(2024, 1, 9),
            date(2024, 1, 10),
            date(2024, 1, 11),
            date(2024, 1, 12),
        ]);
        assert_eq!(
            weekly_schedule(&short).unwrap(),
            vec![(date(2024, 1, 4), date(2024, 1, 8))]
        );
        let year_end = CalendarInput::from_dates([date(2021, 12, 31), date(2022, 1, 3)]);
        assert_eq!(
            weekly_schedule(&year_end).unwrap(),
            vec![(date(2021, 12, 31), date(2022, 1, 3))]
        );
        let same_week = CalendarInput::from_dates([date(2024, 12, 30), date(2024, 12, 31)]);
        assert!(weekly_schedule(&same_week).unwrap().is_empty());
        let weekend = CalendarInput::from_dates([
            date(2024, 1, 5),
            date(2024, 1, 6),
            date(2024, 1, 7),
            date(2024, 1, 8),
        ]);
        assert_eq!(
            weekly_schedule(&weekend).unwrap(),
            vec![(date(2024, 1, 5), date(2024, 1, 6))]
        );
        assert_eq!(
            weekly_schedule(&CalendarInput::Datetime(vec![])).unwrap_err(),
            StrategyError::value("Invalid trading calendar")
        );
    }

    #[test]
    fn trading_calendar_new_matches_validation() {
        assert!(TradingCalendar::new([date(2024, 1, 2)]).is_ok());
        assert_eq!(
            TradingCalendar::new(Vec::<Date>::new())
                .unwrap_err()
                .message(),
            "Invalid trading calendar"
        );
        assert_eq!(
            TradingCalendar::new([date(2024, 1, 2), date(2024, 1, 2)])
                .unwrap_err()
                .message(),
            "Invalid trading calendar"
        );
        let calendar = TradingCalendar::new([date(2024, 1, 2), date(2024, 1, 3)]).unwrap();
        assert_eq!(calendar.len(), 2);
        assert!(!calendar.is_empty());
        assert_eq!(calendar.get_loc(date(2024, 1, 3)), Some(1));
        assert_eq!(calendar.get_loc(date(2024, 1, 4)), None);
        assert_eq!(calendar.to_json(), r#"["2024-01-02","2024-01-03"]"#);
    }
}
