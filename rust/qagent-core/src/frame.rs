//! Daily OHLCV frame: raw validation input and the validated [`DailyFrame`].
//!
//! `validate_frame` keeps pandas' check order and exact messages:
//! not a DataFrame / index not a `DatetimeIndex` -> `invalid daily history`;
//! NaT / duplicates / non-monotonic / timezone -> `invalid daily dates`;
//! index not `.equals(expected)` -> `missing or unexpected trading dates / insufficient
//! warmup`; missing `Open,High,Low,Close,Volume` -> `missing OHLCV columns`; non-finite or
//! non-positive value -> `nonfinite, nonpositive price or zero volume`; `High` below
//! `max(Open, Close, Low)` or `Low` above `min(Open, Close, High)` -> `illegal OHLC`.
//! Every message is prefixed with `"{symbol}: "`.
//!
//! Validated output keeps the original index order/values (including non-midnight
//! timestamps when `expected` matches them, a pandas edge case) and the canonical column
//! order `Open, High, Low, Close, Volume`; extra columns are dropped.

use crate::calendar::{CalendarInput, FrameTimestamp, RawTimestamp};
use crate::error::StrategyError;
use crate::pyjson::PyJson;

/// Canonical OHLCV column names and order.
pub const OHLCV_COLUMNS: [&str; 5] = ["Open", "High", "Low", "Close", "Volume"];

/// Raw frame index: the contents of a `DatetimeIndex`, or a marker for another index type
/// (`RangeIndex`, list, ...), which fails the `invalid daily history` check.
#[derive(Debug, Clone, PartialEq)]
pub enum RawIndex {
    /// Not a `DatetimeIndex`.
    NotDatetimeIndex,
    /// A `DatetimeIndex` with these raw entries.
    Datetime(Vec<RawTimestamp>),
}

impl RawIndex {
    /// A `DatetimeIndex` of normalized dates.
    pub fn from_dates(dates: impl IntoIterator<Item = crate::calendar::Date>) -> Self {
        Self::Datetime(dates.into_iter().map(RawTimestamp::midnight).collect())
    }

    /// A raw `DatetimeIndex`.
    pub fn from_raw(entries: Vec<RawTimestamp>) -> Self {
        Self::Datetime(entries)
    }

    /// `true` when this models a `DatetimeIndex`.
    pub fn is_datetime_index(&self) -> bool {
        matches!(self, Self::Datetime(_))
    }
}

/// A raw DataFrame-shaped OHLCV input, possibly invalid in any of the ways
/// `validate_frame` checks: non-Datetime index, NaT/duplicate/non-monotonic/timezone
/// timestamps, wrong expected dates, missing/extra OHLCV columns, non-finite/non-positive
/// values and illegal OHLC rows.
///
/// Values are row-major `values[row][column]` and already `float` (`astype(float)` in the
/// original); the typed port does not re-implement pandas' string-to-float coercion.
#[derive(Debug, Clone, PartialEq)]
pub struct RawDateFrame {
    index: RawIndex,
    columns: Vec<String>,
    values: Vec<Vec<f64>>,
}

impl RawDateFrame {
    /// Build a raw frame; `Err` only for malformed fixture shapes (not a Python error path).
    pub fn new(
        index: RawIndex,
        columns: Vec<String>,
        values: Vec<Vec<f64>>,
    ) -> Result<Self, StrategyError> {
        if values.iter().any(|row| row.len() != columns.len()) {
            return Err(StrategyError::value("raw frame is not rectangular"));
        }
        if let RawIndex::Datetime(entries) = &index {
            if entries.len() != values.len() {
                return Err(StrategyError::value(
                    "raw frame index and value rows differ in length",
                ));
            }
        }
        Ok(Self {
            index,
            columns,
            values,
        })
    }

    /// Raw index input.
    pub fn index(&self) -> &RawIndex {
        &self.index
    }

    /// Column names in input order (may contain extra columns and any order).
    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    /// Row-major values.
    pub fn values(&self) -> &[Vec<f64>] {
        &self.values
    }
}

impl From<&DailyFrame> for RawDateFrame {
    fn from(frame: &DailyFrame) -> Self {
        Self {
            index: RawIndex::Datetime(
                frame
                    .index()
                    .iter()
                    .map(|stamp| RawTimestamp::Naive(*stamp))
                    .collect(),
            ),
            columns: OHLCV_COLUMNS.iter().map(|name| name.to_string()).collect(),
            values: (0..frame.len())
                .map(|row| {
                    vec![
                        frame.open()[row],
                        frame.high()[row],
                        frame.low()[row],
                        frame.close()[row],
                        frame.volume()[row],
                    ]
                })
                .collect(),
        }
    }
}

/// Input to `validate_frame`: a pandas DataFrame-shaped value, or a non-DataFrame marker.
#[derive(Debug, Clone, PartialEq)]
pub enum FrameInput {
    /// Not a `pandas.DataFrame` (`{"Open": [1]}` in the differential fixture).
    NotDataFrame,
    /// A `pandas.DataFrame` with this index/columns/values.
    DataFrame(RawDateFrame),
}

impl From<RawDateFrame> for FrameInput {
    fn from(frame: RawDateFrame) -> Self {
        Self::DataFrame(frame)
    }
}

impl From<DailyFrame> for FrameInput {
    fn from(frame: DailyFrame) -> Self {
        Self::DataFrame(RawDateFrame::from(&frame))
    }
}

impl From<&DailyFrame> for FrameInput {
    fn from(frame: &DailyFrame) -> Self {
        Self::DataFrame(RawDateFrame::from(frame))
    }
}

/// A validated daily OHLCV frame: timezone-free date index (midnight for daily bars) and
/// canonical `Open, High, Low, Close, Volume` columns with finite positive values and
/// legal OHLC rows.
#[derive(Debug, Clone, PartialEq)]
pub struct DailyFrame {
    index: Vec<FrameTimestamp>,
    open: Vec<f64>,
    high: Vec<f64>,
    low: Vec<f64>,
    close: Vec<f64>,
    volume: Vec<f64>,
}

impl DailyFrame {
    /// Build a frame from columns; `Err` when the columns/index lengths differ (a Rust API
    /// guard, not a Python error path).
    pub fn new(
        index: Vec<FrameTimestamp>,
        open: Vec<f64>,
        high: Vec<f64>,
        low: Vec<f64>,
        close: Vec<f64>,
        volume: Vec<f64>,
    ) -> Result<Self, StrategyError> {
        let len = index.len();
        if [&open, &high, &low, &close, &volume]
            .iter()
            .any(|column| column.len() != len)
        {
            return Err(StrategyError::value(
                "OHLCV columns must have equal lengths",
            ));
        }
        Ok(Self {
            index,
            open,
            high,
            low,
            close,
            volume,
        })
    }

    /// Build a daily frame from normalized [`jiff::civil::Date`]s.
    #[allow(clippy::too_many_arguments)]
    pub fn from_dates(
        dates: impl IntoIterator<Item = crate::calendar::Date>,
        open: Vec<f64>,
        high: Vec<f64>,
        low: Vec<f64>,
        close: Vec<f64>,
        volume: Vec<f64>,
    ) -> Result<Self, StrategyError> {
        Self::new(
            dates.into_iter().map(FrameTimestamp::midnight).collect(),
            open,
            high,
            low,
            close,
            volume,
        )
    }

    /// Index timestamps in row order (normalized midnight for ordinary daily bars).
    pub fn index(&self) -> &[FrameTimestamp] {
        &self.index
    }

    /// Index dates in row order (time-of-day is dropped; see [`DailyFrame::index`] for the
    /// exact timestamps).
    pub fn dates(&self) -> Vec<crate::calendar::Date> {
        self.index.iter().map(|stamp| stamp.date).collect()
    }

    /// `true` when every index entry is a normalized midnight date.
    pub fn is_normalized(&self) -> bool {
        self.index.iter().all(FrameTimestamp::is_midnight)
    }

    pub fn open(&self) -> &[f64] {
        &self.open
    }

    pub fn high(&self) -> &[f64] {
        &self.high
    }

    pub fn low(&self) -> &[f64] {
        &self.low
    }

    pub fn close(&self) -> &[f64] {
        &self.close
    }

    pub fn volume(&self) -> &[f64] {
        &self.volume
    }

    /// Number of sessions (rows).
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// Whether the frame has no rows.
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Canonical column names and order.
    pub fn columns() -> [&'static str; 5] {
        OHLCV_COLUMNS
    }

    /// Matrix shape `{"index": [...], "columns": [...], "values": [[...]]}`.
    pub fn to_pyjson(&self) -> PyJson {
        PyJson::Object(vec![
            (
                "index".to_string(),
                PyJson::Array(
                    self.index
                        .iter()
                        .map(|stamp| PyJson::Str(stamp.iso()))
                        .collect(),
                ),
            ),
            (
                "columns".to_string(),
                PyJson::Array(
                    OHLCV_COLUMNS
                        .iter()
                        .map(|name| PyJson::Str((*name).to_string()))
                        .collect(),
                ),
            ),
            (
                "values".to_string(),
                PyJson::Array(
                    (0..self.len())
                        .map(|row| {
                            PyJson::Array(vec![
                                PyJson::Float(self.open[row]),
                                PyJson::Float(self.high[row]),
                                PyJson::Float(self.low[row]),
                                PyJson::Float(self.close[row]),
                                PyJson::Float(self.volume[row]),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }

    /// Compact JSON text for [`DailyFrame::to_pyjson`].
    pub fn to_json(&self) -> String {
        self.to_pyjson().dumps()
    }
}

fn invalid_history(symbol: &str) -> StrategyError {
    StrategyError::value(format!("{symbol}: invalid daily history"))
}

fn invalid_dates(symbol: &str) -> StrategyError {
    StrategyError::value(format!("{symbol}: invalid daily dates"))
}

fn missing_dates(symbol: &str) -> StrategyError {
    StrategyError::value(format!(
        "{symbol}: missing or unexpected trading dates / insufficient warmup"
    ))
}

fn missing_columns(symbol: &str) -> StrategyError {
    StrategyError::value(format!("{symbol}: missing OHLCV columns"))
}

fn invalid_values(symbol: &str) -> StrategyError {
    StrategyError::value(format!(
        "{symbol}: nonfinite, nonpositive price or zero volume"
    ))
}

fn illegal_ohlc(symbol: &str) -> StrategyError {
    StrategyError::value(format!("{symbol}: illegal OHLC"))
}

/// Validate a daily OHLCV frame against the expected trading dates.
///
/// `expected` is the `DatetimeIndex` the frame must equal (normally a validated calendar);
/// `CalendarInput::NotDatetimeIndex` models a non-index `expected`, for which pandas'
/// `frame.index.equals(expected)` is `False`.
pub fn validate_frame(
    frame: &FrameInput,
    expected: &CalendarInput,
    symbol: &str,
) -> Result<DailyFrame, StrategyError> {
    let raw = match frame {
        FrameInput::NotDataFrame => return Err(invalid_history(symbol)),
        FrameInput::DataFrame(raw) => raw,
    };
    let entries = match raw.index() {
        RawIndex::NotDatetimeIndex => return Err(invalid_history(symbol)),
        RawIndex::Datetime(entries) => entries,
    };

    // `hasnans | has_duplicates | not is_monotonic_increasing | tz is not None` all raise
    // the same message. After NaT and timezone entries are rejected, the remaining
    // timestamps are naive; duplicates and non-monotonic order are both caught by the
    // strict-ascending check.
    let mut stamps = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            RawTimestamp::NaT => return Err(invalid_dates(symbol)),
            RawTimestamp::Zoned { .. } => return Err(invalid_dates(symbol)),
            RawTimestamp::Naive(stamp) => stamps.push(*stamp),
        }
    }
    if stamps.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(invalid_dates(symbol));
    }

    // `frame.index.equals(expected)`: both must be DatetimeIndex values with identical
    // timestamps. The frame index is naive here, so zoned or NaT expected entries never
    // match.
    let expected_entries = match expected {
        CalendarInput::NotDatetimeIndex => return Err(missing_dates(symbol)),
        CalendarInput::Datetime(entries) => entries,
    };
    let index_matches = expected_entries.len() == stamps.len()
        && expected_entries
            .iter()
            .zip(stamps.iter())
            .all(|(expected_entry, stamp)| {
                matches!(expected_entry, RawTimestamp::Naive(expected_stamp) if expected_stamp == stamp)
            });
    if !index_matches {
        return Err(missing_dates(symbol));
    }

    // `set(["Open","High","Low","Close","Volume"]).issubset(frame)`; extra columns are
    // allowed and later dropped, and the selected columns are returned in this order.
    let mut column_indices = [0usize; 5];
    for (slot, name) in column_indices.iter_mut().zip(OHLCV_COLUMNS) {
        *slot = raw
            .columns()
            .iter()
            .position(|column| column == name)
            .ok_or_else(|| missing_columns(symbol))?;
    }

    // First pass: `np.isfinite(frame.to_numpy()).all() or (frame <= 0).any().any()` runs
    // over the whole frame before the OHLC check, so a non-finite/non-positive row later
    // in the frame wins over an illegal OHLC row earlier in the frame.
    for row in raw.values() {
        for &index in &column_indices {
            let value = row[index];
            if !value.is_finite() || value <= 0.0 {
                return Err(invalid_values(symbol));
            }
        }
    }

    // Second pass: `High < max(Open, Close, Low)` or `Low > min(Open, Close, High)`;
    // equality is allowed.
    for row in raw.values() {
        let (open, high, low, close) = (
            row[column_indices[0]],
            row[column_indices[1]],
            row[column_indices[2]],
            row[column_indices[3]],
        );
        if high < open.max(close).max(low) || low > open.min(close).min(high) {
            return Err(illegal_ohlc(symbol));
        }
    }

    let mut open = Vec::with_capacity(stamps.len());
    let mut high = Vec::with_capacity(stamps.len());
    let mut low = Vec::with_capacity(stamps.len());
    let mut close = Vec::with_capacity(stamps.len());
    let mut volume = Vec::with_capacity(stamps.len());
    for row in raw.values() {
        open.push(row[column_indices[0]]);
        high.push(row[column_indices[1]]);
        low.push(row[column_indices[2]]);
        close.push(row[column_indices[3]]);
        volume.push(row[column_indices[4]]);
    }
    Ok(DailyFrame {
        index: stamps,
        open,
        high,
        low,
        close,
        volume,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::Date;

    fn date(year: i16, month: i8, day: i8) -> Date {
        Date::new(year, month, day).unwrap()
    }

    fn expected() -> CalendarInput {
        CalendarInput::from_dates([
            date(2024, 1, 2),
            date(2024, 1, 3),
            date(2024, 1, 4),
            date(2024, 1, 5),
        ])
    }

    fn columns() -> Vec<String> {
        OHLCV_COLUMNS.iter().map(|name| name.to_string()).collect()
    }

    fn valid_values() -> Vec<Vec<f64>> {
        vec![
            vec![1.0, 1.2, 0.9, 1.1, 100.0],
            vec![1.1, 1.3, 1.0, 1.2, 200.0],
            vec![1.2, 1.4, 1.1, 1.3, 300.0],
            vec![1.3, 1.5, 1.2, 1.4, 400.0],
        ]
    }

    fn frame_with(values: Vec<Vec<f64>>) -> FrameInput {
        FrameInput::DataFrame(
            RawDateFrame::new(RawIndex::from_dates(expected_dates()), columns(), values).unwrap(),
        )
    }

    fn expected_dates() -> [Date; 4] {
        [
            date(2024, 1, 2),
            date(2024, 1, 3),
            date(2024, 1, 4),
            date(2024, 1, 5),
        ]
    }

    #[test]
    fn valid_frame_is_returned_in_canonical_column_order() {
        let frame = frame_with(valid_values());
        let checked = validate_frame(&frame, &expected(), "510300").unwrap();
        assert_eq!(DailyFrame::columns(), OHLCV_COLUMNS);
        assert_eq!(checked.index()[0].iso(), "2024-01-02");
        assert_eq!(checked.close(), &[1.1, 1.2, 1.3, 1.4]);
        assert_eq!(checked.volume(), &[100.0, 200.0, 300.0, 400.0]);
        assert_eq!(
            checked.to_json(),
            concat!(
                r#"{"index":["2024-01-02","2024-01-03","2024-01-04","2024-01-05"],"#,
                r#""columns":["Open","High","Low","Close","Volume"],"#,
                r#""values":[[1.0,1.2,0.9,1.1,100.0],[1.1,1.3,1.0,1.2,200.0],[1.2,1.4,1.1,1.3,300.0],[1.3,1.5,1.2,1.4,400.0]]}"#
            )
        );
    }

    #[test]
    fn error_messages_match_the_original() {
        let expected_cal = expected();
        // not a DataFrame / index not DatetimeIndex
        assert_eq!(
            validate_frame(&FrameInput::NotDataFrame, &expected_cal, "510300")
                .unwrap_err()
                .message(),
            "510300: invalid daily history"
        );
        let raw = RawDateFrame::new(RawIndex::NotDatetimeIndex, columns(), valid_values()).unwrap();
        assert_eq!(
            validate_frame(&FrameInput::DataFrame(raw), &expected_cal, "510300")
                .unwrap_err()
                .message(),
            "510300: invalid daily history"
        );

        // invalid daily dates: NaT, duplicate, unsorted, timezone
        for entries in [
            vec![
                RawTimestamp::midnight(date(2024, 1, 2)),
                RawTimestamp::NaT,
                RawTimestamp::midnight(date(2024, 1, 4)),
                RawTimestamp::midnight(date(2024, 1, 5)),
            ],
            vec![
                RawTimestamp::midnight(date(2024, 1, 2)),
                RawTimestamp::midnight(date(2024, 1, 2)),
                RawTimestamp::midnight(date(2024, 1, 4)),
                RawTimestamp::midnight(date(2024, 1, 5)),
            ],
            vec![
                RawTimestamp::midnight(date(2024, 1, 5)),
                RawTimestamp::midnight(date(2024, 1, 4)),
                RawTimestamp::midnight(date(2024, 1, 3)),
                RawTimestamp::midnight(date(2024, 1, 2)),
            ],
            vec![
                RawTimestamp::zoned(date(2024, 1, 2), jiff::civil::Time::midnight(), 0),
                RawTimestamp::zoned(date(2024, 1, 3), jiff::civil::Time::midnight(), 0),
                RawTimestamp::zoned(date(2024, 1, 4), jiff::civil::Time::midnight(), 0),
                RawTimestamp::zoned(date(2024, 1, 5), jiff::civil::Time::midnight(), 0),
            ],
        ] {
            let raw =
                RawDateFrame::new(RawIndex::from_raw(entries), columns(), valid_values()).unwrap();
            assert_eq!(
                validate_frame(&FrameInput::DataFrame(raw), &expected_cal, "510300")
                    .unwrap_err()
                    .message(),
                "510300: invalid daily dates"
            );
        }

        // missing dates / non-index expected
        let wrong = vec![
            date(2024, 1, 2),
            date(2024, 1, 3),
            date(2024, 1, 4),
            date(2024, 1, 8),
        ];
        let raw =
            RawDateFrame::new(RawIndex::from_dates(wrong), columns(), valid_values()).unwrap();
        assert_eq!(
            validate_frame(&FrameInput::DataFrame(raw), &expected_cal, "510300")
                .unwrap_err()
                .message(),
            "510300: missing or unexpected trading dates / insufficient warmup"
        );
        assert_eq!(
            validate_frame(
                &frame_with(valid_values()),
                &CalendarInput::NotDatetimeIndex,
                "510300"
            )
            .unwrap_err()
            .message(),
            "510300: missing or unexpected trading dates / insufficient warmup"
        );

        // columns
        let mut missing = columns();
        missing.pop();
        let trimmed_values: Vec<Vec<f64>> = valid_values()
            .into_iter()
            .map(|row| row[..4].to_vec())
            .collect();
        let raw = RawDateFrame::new(
            RawIndex::from_dates(expected_dates()),
            missing,
            trimmed_values,
        )
        .unwrap();
        assert_eq!(
            validate_frame(&FrameInput::DataFrame(raw), &expected_cal, "510300")
                .unwrap_err()
                .message(),
            "510300: missing OHLCV columns"
        );

        // nonfinite / nonpositive
        for (row, column, value) in [
            (1usize, 0usize, f64::NAN),
            (1, 0, f64::INFINITY),
            (1, 0, 0.0),
            (1, 0, -1.0),
            (1, 4, 0.0),
            (1, 4, -1.0),
        ] {
            let mut values = valid_values();
            values[row][column] = value;
            assert_eq!(
                validate_frame(&frame_with(values), &expected_cal, "510300")
                    .unwrap_err()
                    .message(),
                "510300: nonfinite, nonpositive price or zero volume",
                "row={row} col={column} value={value}"
            );
        }

        // illegal OHLC
        for (row, column, value) in [(1usize, 1usize, 1.0), (1, 2, 1.5)] {
            let mut values = valid_values();
            values[row][column] = value;
            assert_eq!(
                validate_frame(&frame_with(values), &expected_cal, "510300")
                    .unwrap_err()
                    .message(),
                "510300: illegal OHLC"
            );
        }
    }

    #[test]
    fn finite_positive_check_precedes_ohlc_check() {
        let mut values = valid_values();
        values[0][1] = 1.0; // row 0: High 1.0 < Open 1.0? max(1.0, 1.1, 0.9) = 1.1 -> illegal
        values[3][4] = -1.0; // row 3: negative volume
        let expected_cal = expected();
        let error = validate_frame(&frame_with(values), &expected_cal, "510300").unwrap_err();
        assert_eq!(
            error.message(),
            "510300: nonfinite, nonpositive price or zero volume"
        );
    }

    #[test]
    fn original_index_timestamps_are_preserved() {
        let dates = [
            date(2024, 1, 2),
            date(2024, 1, 3),
            date(2024, 1, 4),
            date(2024, 1, 5),
        ];
        let time = jiff::civil::Time::new(9, 30, 0, 0).unwrap();
        let entries: Vec<RawTimestamp> = dates
            .iter()
            .map(|date| RawTimestamp::naive(*date, time))
            .collect();
        let raw =
            RawDateFrame::new(RawIndex::from_raw(entries), columns(), valid_values()).unwrap();
        let expected_non_normalized = CalendarInput::from_raw(
            dates
                .iter()
                .map(|date| RawTimestamp::naive(*date, time))
                .collect(),
        );
        let checked = validate_frame(
            &FrameInput::DataFrame(raw),
            &expected_non_normalized,
            "510300",
        )
        .unwrap();
        assert!(!checked.is_normalized());
        assert_eq!(checked.index()[0].iso(), "2024-01-02 09:30:00");
        // A normalized expected does not match a non-normalized index.
        let normalized_expected = CalendarInput::from_dates(dates);
        let raw = RawDateFrame::new(
            RawIndex::from_raw(
                dates
                    .iter()
                    .map(|date| RawTimestamp::naive(*date, time))
                    .collect(),
            ),
            columns(),
            valid_values(),
        )
        .unwrap();
        assert_eq!(
            validate_frame(&FrameInput::DataFrame(raw), &normalized_expected, "510300")
                .unwrap_err()
                .message(),
            "510300: missing or unexpected trading dates / insufficient warmup"
        );
    }

    #[test]
    fn empty_frame_with_empty_expected_passes() {
        let raw = RawDateFrame::new(RawIndex::Datetime(vec![]), columns(), vec![]).unwrap();
        let checked = validate_frame(
            &FrameInput::DataFrame(raw),
            &CalendarInput::Datetime(vec![]),
            "510300",
        )
        .unwrap();
        assert!(checked.is_empty());
        assert!(checked.is_normalized());
    }
}
