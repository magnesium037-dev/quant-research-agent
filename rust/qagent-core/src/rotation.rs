//! Rotation targets: `rotation_targets`.
//!
//! The original sizes targets for the *next* session from the close matrix and the trading
//! calendar: momentum `close / close.shift(lookback) - 1`; iterate `i` from `lookback` to
//! `len(close) - 2`; require `calendar[calendar.get_loc(close.index[i]) + 1]` to be
//! `close.index[i + 1]` (`ValueError: Price dates must follow the trading calendar`); in
//! weekly mode skip days whose `W-FRI` week equals the next session's; rank
//! `momentum.iloc[i]` and assign that row's weights to target row `i + 1`. All other target
//! cells stay `NaN`.
//!
//! Faithfully kept edge behavior: the `close.shift(lookback)` int64 conversion raises
//! `OverflowError: int too big to convert` only when the frame has at least one row and one
//! column; `top_k` is only validated when `rank_momentum` is actually reached (empty
//! iterations or a weekly skip can leave an invalid `top_k` unchecked); a close date absent
//! from the calendar raises `KeyError: Timestamp('...')`; a calendar shorter than the
//! visited prefix raises `IndexError: index N is out of bounds for axis 0 with size M`;
//! non-normalized close timestamps are looked up by exact timestamp (KeyError) unless no
//! iteration runs (then the times are preserved in the target index).

use crate::calendar::{
    validate_calendar, week_end, CalendarInput, FrameTimestamp, TradingCalendar,
};
use crate::error::StrategyError;
use crate::momentum::{rank_momentum, MomentumItem, MomentumSeries};
use crate::pyjson::PyJson;
use crate::pyvalue::PyValue;

/// Date x symbol matrix: close prices on input, target weights on output.
///
/// Rows follow the close index (normally normalized trading dates), `columns` are the
/// symbol strings (Python `str(symbol)`; duplicate columns are allowed on input so the
/// original's duplicate-symbol ranking error is reproducible).
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolFrame {
    index: Vec<FrameTimestamp>,
    columns: Vec<String>,
    values: Vec<Vec<f64>>,
}

impl SymbolFrame {
    /// Build a matrix; `Err` only for malformed shapes (a Rust API guard, not a Python
    /// error path).
    pub fn new(
        index: Vec<FrameTimestamp>,
        columns: Vec<String>,
        values: Vec<Vec<f64>>,
    ) -> Result<Self, StrategyError> {
        if values.len() != index.len() {
            return Err(StrategyError::value(
                "symbol frame index and value rows differ in length",
            ));
        }
        if values.iter().any(|row| row.len() != columns.len()) {
            return Err(StrategyError::value("symbol frame is not rectangular"));
        }
        Ok(Self {
            index,
            columns,
            values,
        })
    }

    /// Build from normalized dates.
    pub fn from_dates(
        dates: impl IntoIterator<Item = jiff::civil::Date>,
        columns: Vec<String>,
        values: Vec<Vec<f64>>,
    ) -> Result<Self, StrategyError> {
        Self::new(
            dates.into_iter().map(FrameTimestamp::midnight).collect(),
            columns,
            values,
        )
    }

    /// Row index timestamps.
    pub fn index(&self) -> &[FrameTimestamp] {
        &self.index
    }

    /// Column symbols in input order.
    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    /// Row-major values `values[row][column]`.
    pub fn values(&self) -> &[Vec<f64>] {
        &self.values
    }

    /// Shape `(rows, columns)`.
    pub fn shape(&self) -> (usize, usize) {
        (self.index.len(), self.columns.len())
    }

    /// Number of rows.
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// Whether the frame has no rows.
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Matrix shape `{"index": [...], "columns": [...], "values": [[...]]}`; non-finite
    /// cells are `NaN` tokens, like pandas `.to_numpy().tolist()` under `json.dumps`.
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
                    self.columns
                        .iter()
                        .map(|symbol| PyJson::Str(symbol.clone()))
                        .collect(),
                ),
            ),
            (
                "values".to_string(),
                PyJson::Array(
                    self.values
                        .iter()
                        .map(|row| {
                            PyJson::Array(row.iter().map(|value| PyJson::Float(*value)).collect())
                        })
                        .collect(),
                ),
            ),
        ])
    }

    /// Compact JSON text for [`SymbolFrame::to_pyjson`].
    pub fn to_json(&self) -> String {
        self.to_pyjson().dumps()
    }
}

/// Compute target weights indexed by execution day, sized solely at the previous close.
///
/// See the module docs for the exact original semantics and error precedence. `close` is a
/// `close`-price matrix; `calendar` is the raw trading calendar (validated first);
/// `lookback`, `top_k` and `rebalance` are Python-typed values.
pub fn rotation_targets(
    close: &SymbolFrame,
    calendar: &CalendarInput,
    lookback: &PyValue,
    top_k: &PyValue,
    rebalance: &PyValue,
) -> Result<SymbolFrame, StrategyError> {
    // 1. validate_calendar(calendar)
    let trading: TradingCalendar = validate_calendar(calendar)?;

    // 2. type(lookback) is not int or lookback < 1 or rebalance not in ("daily", "weekly")
    let lookback_int = match lookback {
        PyValue::Int(value) if value.is_positive() => value,
        _ => return Err(StrategyError::value("Invalid momentum schedule")),
    };
    let weekly = match rebalance {
        PyValue::Str(mode) if mode == "daily" => false,
        PyValue::Str(mode) if mode == "weekly" => true,
        _ => return Err(StrategyError::value("Invalid momentum schedule")),
    };

    let rows = close.len();
    let columns = close.columns().len();

    // 3. momentum = close / close.shift(lookback) - 1. pandas' DataFrame.shift returns early
    // (without converting periods to int64) when the frame has no rows or no columns, so the
    // OverflowError only fires for a non-empty frame with at least one column.
    if rows > 0 && columns > 0 && lookback_int.to_i64().is_none() {
        return Err(StrategyError::overflow("int too big to convert"));
    }

    // targets = pd.DataFrame(np.nan, index=close.index, columns=close.columns)
    let mut targets = vec![vec![f64::NAN; columns]; rows];

    // 4. for i in range(lookback, len(close) - 1)
    if rows >= 2 && lookback_int.lt_usize(rows - 1) {
        // `lt_usize(rows - 1)` with a positive int guarantees the value fits `usize`.
        let lookback_usize = lookback_int.to_usize().expect("lookback fits usize");
        for i in lookback_usize..(rows - 1) {
            let day = close.index()[i];
            // next_day = calendar[calendar.get_loc(day) + 1]
            let day_position = if day.is_midnight() {
                trading.get_loc(day.date)
            } else {
                None
            };
            let Some(day_position) = day_position else {
                return Err(StrategyError::KeyError(format!(
                    "Timestamp('{}')",
                    day.timestamp_repr()
                )));
            };
            let Some(next_calendar_day) = trading.dates().get(day_position + 1).copied() else {
                return Err(StrategyError::IndexError(format!(
                    "index {} is out of bounds for axis 0 with size {}",
                    day_position + 1,
                    trading.len()
                )));
            };
            // if next_day != close.index[i + 1]: raise ValueError(...)
            if close.index()[i + 1] != FrameTimestamp::midnight(next_calendar_day) {
                return Err(StrategyError::value(
                    "Price dates must follow the trading calendar",
                ));
            }
            // if rebalance == "weekly" and day.to_period("W-FRI") == next_day...: continue
            if weekly && week_end(day.date) == week_end(next_calendar_day) {
                continue;
            }

            // weights, _ = rank_momentum(momentum.iloc[i], top_k); this is the only place
            // `top_k` is type-checked / validated, so skipped iterations never see it.
            let lag = i - lookback_usize;
            let momentum_items: Vec<MomentumItem> = close
                .columns()
                .iter()
                .enumerate()
                .map(|(column_index, symbol)| MomentumItem {
                    symbol: symbol.clone(),
                    // (close[i] / close[i - lookback]) - 1, IEEE-754 like pandas/numpy.
                    score: close.values()[i][column_index] / close.values()[lag][column_index]
                        - 1.0,
                })
                .collect();
            let ranked = rank_momentum(&MomentumSeries::new(momentum_items), top_k)?;

            // targets.iloc[i + 1] = [weights[str(symbol)] for symbol in close.columns]
            for (column_index, symbol) in close.columns().iter().enumerate() {
                // `rank_momentum` has already rejected duplicate symbols, so every column
                // string is present in the weight table.
                let weight = ranked.weight(symbol).ok_or_else(|| {
                    StrategyError::value("internal: ranked weights are missing a column")
                })?;
                targets[i + 1][column_index] = weight;
            }
        }
    }

    Ok(SymbolFrame {
        index: close.index().to_vec(),
        columns: close.columns().to_vec(),
        values: targets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::Date;

    fn date(year: i16, month: i8, day: i8) -> Date {
        Date::new(year, month, day).unwrap()
    }

    fn short_calendar() -> Vec<Date> {
        vec![
            date(2024, 1, 1),
            date(2024, 1, 2),
            date(2024, 1, 3),
            date(2024, 1, 4),
            date(2024, 1, 8),
            date(2024, 1, 9),
            date(2024, 1, 10),
            date(2024, 1, 11),
            date(2024, 1, 12),
        ]
    }

    fn close_frame(calendar: &[Date], symbols: &[&str]) -> SymbolFrame {
        let values = (0..calendar.len())
            .map(|row| symbols.iter().map(|_| 10.0 + row as f64).collect())
            .collect();
        SymbolFrame::from_dates(
            calendar.iter().copied(),
            symbols.iter().map(|symbol| symbol.to_string()).collect(),
            values,
        )
        .unwrap()
    }

    fn calendar_of(dates: &[Date]) -> CalendarInput {
        CalendarInput::from_dates(dates.iter().copied())
    }

    fn assert_nan_cell(targets: &SymbolFrame, row: usize, column: usize) {
        assert!(targets.values()[row][column].is_nan());
    }

    #[test]
    fn original_short_week_and_column_order_invariance() {
        let calendar = short_calendar();
        let input = calendar_of(&calendar);
        let close = close_frame(&calendar, &["510500", "510300"]);
        let targets = rotation_targets(
            &close,
            &input,
            &PyValue::int(1),
            &PyValue::int(1),
            &PyValue::string("weekly"),
        )
        .unwrap();
        // Rows 0..=4 are NaN (row 4 is the execution day 2024-01-08); only that row is set.
        for row in 0..4 {
            assert_nan_cell(&targets, row, 0);
            assert_nan_cell(&targets, row, 1);
        }
        assert_eq!(targets.values()[4], vec![0.0, 0.99]);
        for row in 5..targets.len() {
            assert_nan_cell(&targets, row, 0);
            assert_nan_cell(&targets, row, 1);
        }
        assert_eq!(targets.index()[4].iso(), "2024-01-08");

        // Ties are decided by symbol, never by column order.
        let reversed = close_frame(&calendar, &["510300", "510500"]);
        let reversed_targets = rotation_targets(
            &reversed,
            &input,
            &PyValue::int(1),
            &PyValue::int(1),
            &PyValue::string("weekly"),
        )
        .unwrap();
        assert_eq!(reversed_targets.values()[4], vec![0.99, 0.0]);
        assert_eq!(
            reversed_targets.columns(),
            &["510300".to_string(), "510500".to_string()]
        );
    }

    #[test]
    fn daily_targets_fill_every_session_after_warmup() {
        let calendar = short_calendar();
        let close = close_frame(&calendar, &["510500", "510300"]);
        let targets = rotation_targets(
            &close,
            &calendar_of(&calendar),
            &PyValue::int(1),
            &PyValue::int(1),
            &PyValue::string("daily"),
        )
        .unwrap();
        // target rows 0,1 stay NaN; rows 2..=8 filled.
        for row in 0..2 {
            assert!(targets.values()[row].iter().all(|value| value.is_nan()));
        }
        for row in 2..targets.len() {
            assert_eq!(targets.values()[row], vec![0.0, 0.99], "row {row}");
        }
    }

    #[test]
    fn weekly_skips_midweek_pairs_and_uses_w_fri_boundaries() {
        // One full week Mon..Fri: every adjacent pair is in the same W-FRI week, so no
        // target is written and an invalid top_k is never validated.
        let week = vec![
            date(2024, 1, 1),
            date(2024, 1, 2),
            date(2024, 1, 3),
            date(2024, 1, 4),
            date(2024, 1, 5),
        ];
        let close = close_frame(&week, &["a", "b"]);
        let targets = rotation_targets(
            &close,
            &calendar_of(&week),
            &PyValue::int(1),
            &PyValue::Bool(true),
            &PyValue::string("weekly"),
        )
        .unwrap();
        assert!(targets
            .values()
            .iter()
            .all(|row| row.iter().all(|value| value.is_nan())));
        // Daily mode does validate top_k as soon as the loop body reaches rank_momentum.
        let error = rotation_targets(
            &close,
            &calendar_of(&week),
            &PyValue::int(1),
            &PyValue::Bool(true),
            &PyValue::string("daily"),
        )
        .unwrap_err();
        assert_eq!(error.message(), "top_k must be a positive integer");

        // Year boundary: 2021-12-31 (Friday) -> 2022-01-03 (Monday) is a new W-FRI week.
        let year = vec![
            date(2021, 12, 27),
            date(2021, 12, 28),
            date(2021, 12, 29),
            date(2021, 12, 30),
            date(2021, 12, 31),
            date(2022, 1, 3),
            date(2022, 1, 4),
        ];
        let values = vec![
            vec![10.0, 19.0],
            vec![11.0, 18.0],
            vec![12.0, 17.0],
            vec![13.0, 16.0],
            vec![14.0, 15.0],
            vec![15.0, 14.0],
            vec![16.0, 13.0],
        ];
        let close = SymbolFrame::from_dates(
            year.iter().copied(),
            vec!["a".to_string(), "b".to_string()],
            values,
        )
        .unwrap();
        let targets = rotation_targets(
            &close,
            &calendar_of(&year),
            &PyValue::int(1),
            &PyValue::int(1),
            &PyValue::string("weekly"),
        )
        .unwrap();
        for row in 0..5 {
            assert!(targets.values()[row].iter().all(|value| value.is_nan()));
        }
        assert_eq!(targets.values()[5], vec![0.99, 0.0]);
        assert_eq!(targets.index()[5].iso(), "2022-01-03");
    }

    #[test]
    fn schedule_errors_and_huge_lookback_overflow() {
        let calendar = short_calendar();
        let close = close_frame(&calendar, &["510500", "510300"]);
        let input = calendar_of(&calendar);

        for lookback in [
            PyValue::Int(0i32.into()),
            PyValue::Int((-1i32).into()),
            PyValue::Bool(true),
            PyValue::Float(1.0),
            PyValue::string("1"),
            PyValue::None,
        ] {
            let error = rotation_targets(
                &close,
                &input,
                &lookback,
                &PyValue::int(1),
                &PyValue::string("weekly"),
            )
            .unwrap_err();
            assert_eq!(error.message(), "Invalid momentum schedule", "{lookback:?}");
        }
        for rebalance in [
            PyValue::string("Daily"),
            PyValue::string("month"),
            PyValue::None,
            PyValue::Bool(true),
            PyValue::string(""),
        ] {
            let error = rotation_targets(
                &close,
                &input,
                &PyValue::int(1),
                &PyValue::int(1),
                &rebalance,
            )
            .unwrap_err();
            assert_eq!(
                error.message(),
                "Invalid momentum schedule",
                "{rebalance:?}"
            );
        }

        // Invalid calendar wins over invalid lookback/rebalance.
        let error = rotation_targets(
            &close,
            &CalendarInput::Datetime(vec![]),
            &PyValue::int(0),
            &PyValue::int(1),
            &PyValue::string("bad"),
        )
        .unwrap_err();
        assert_eq!(error.message(), "Invalid trading calendar");

        // Huge lookback: `close.shift(lookback)` int64 conversion raises when the frame has
        // rows and columns; `2**63 - 1` still fits and the empty loop leaves top_k unchecked.
        let huge = PyValue::Int(crate::PyInt::parse("10000000000000000000").unwrap());
        let error = rotation_targets(
            &close,
            &input,
            &huge,
            &PyValue::int(1),
            &PyValue::string("weekly"),
        )
        .unwrap_err();
        assert_eq!(error.class_name(), "OverflowError");
        assert_eq!(error.message(), "int too big to convert");

        let huge_but_i64 = PyValue::Int(crate::PyInt::parse("9223372036854775807").unwrap());
        let targets = rotation_targets(
            &close,
            &input,
            &huge_but_i64,
            &PyValue::Bool(true),
            &PyValue::string("weekly"),
        )
        .unwrap();
        assert!(targets
            .values()
            .iter()
            .all(|row| row.iter().all(|value| value.is_nan())));

        // Empty frame (0 rows) or zero columns: pandas' shift returns before conversion, so
        // the huge lookback does not overflow; loop never runs.
        let empty_rows = SymbolFrame::new(
            vec![],
            vec!["510500".to_string(), "510300".to_string()],
            vec![],
        )
        .unwrap();
        let targets = rotation_targets(
            &empty_rows,
            &input,
            &huge,
            &PyValue::int(1),
            &PyValue::string("daily"),
        )
        .unwrap();
        assert_eq!(targets.shape(), (0, 2));
        let zero_columns = SymbolFrame::new(
            calendar
                .iter()
                .map(|date| FrameTimestamp::midnight(*date))
                .collect(),
            vec![],
            vec![vec![]; calendar.len()],
        )
        .unwrap();
        let targets = rotation_targets(
            &zero_columns,
            &input,
            &huge,
            &PyValue::int(1),
            &PyValue::string("daily"),
        )
        .unwrap();
        assert_eq!(targets.shape(), (calendar.len(), 0));
    }

    #[test]
    fn date_errors_match_pandas_key_error_index_error_and_value_error() {
        let calendar = short_calendar();
        let input = calendar_of(&calendar);

        // Missing a calendar date inside the visited range -> ValueError.
        let mut skipped = calendar.clone();
        skipped[2] = date(2024, 1, 6);
        let close = close_frame(&skipped, &["510500", "510300"]);
        let error = rotation_targets(
            &close,
            &input,
            &PyValue::int(1),
            &PyValue::int(1),
            &PyValue::string("daily"),
        )
        .unwrap_err();
        assert_eq!(error.class_name(), "ValueError");
        assert_eq!(
            error.message(),
            "Price dates must follow the trading calendar"
        );

        // Visited close date absent from the calendar -> KeyError(Timestamp(...)).
        let mut absent = calendar.clone();
        absent[1] = date(2024, 1, 6);
        let close = close_frame(&absent, &["510500", "510300"]);
        let error = rotation_targets(
            &close,
            &input,
            &PyValue::int(1),
            &PyValue::int(1),
            &PyValue::string("daily"),
        )
        .unwrap_err();
        assert_eq!(error.class_name(), "KeyError");
        assert_eq!(error.message(), "Timestamp('2024-01-06 00:00:00')");

        // Calendar shorter than the visited prefix -> IndexError.
        let extra = vec![
            date(2024, 1, 1),
            date(2024, 1, 2),
            date(2024, 1, 3),
            date(2024, 1, 4),
            date(2024, 1, 8),
            date(2024, 1, 9),
            date(2024, 1, 10),
            date(2024, 1, 11),
            date(2024, 1, 12),
            date(2024, 1, 15),
        ];
        let close = close_frame(&extra, &["510500", "510300"]);
        let error = rotation_targets(
            &close,
            &input,
            &PyValue::int(1),
            &PyValue::int(1),
            &PyValue::string("daily"),
        )
        .unwrap_err();
        assert_eq!(error.class_name(), "IndexError");
        assert_eq!(
            error.message(),
            "index 9 is out of bounds for axis 0 with size 9"
        );

        // Non-normalized close timestamp -> KeyError with time; no iteration -> preserved.
        let time = jiff::civil::Time::new(9, 30, 0, 0).unwrap();
        let timed: Vec<FrameTimestamp> = calendar
            .iter()
            .map(|date| FrameTimestamp::new(*date, time))
            .collect();
        let values = vec![vec![10.0, 10.0]; calendar.len()];
        let close = SymbolFrame::new(
            timed.clone(),
            vec!["510500".to_string(), "510300".to_string()],
            values,
        )
        .unwrap();
        let error = rotation_targets(
            &close,
            &input,
            &PyValue::int(1),
            &PyValue::int(1),
            &PyValue::string("daily"),
        )
        .unwrap_err();
        assert_eq!(error.class_name(), "KeyError");
        assert_eq!(error.message(), "Timestamp('2024-01-02 09:30:00')");
        let close = SymbolFrame::new(
            timed[..2].to_vec(),
            vec!["510500".to_string()],
            vec![vec![10.0]; 2],
        )
        .unwrap();
        let short_calendar = vec![date(2024, 1, 1), date(2024, 1, 2)];
        let targets = rotation_targets(
            &close,
            &calendar_of(&short_calendar),
            &PyValue::int(1),
            &PyValue::Bool(true),
            &PyValue::string("daily"),
        )
        .unwrap();
        assert_eq!(targets.index()[0].iso(), "2024-01-01 09:30:00");
    }

    #[test]
    fn nonfinite_momentum_and_duplicate_columns_fail_when_ranked() {
        let calendar = short_calendar();
        let input = calendar_of(&calendar);

        // Zero lag price -> inf momentum -> rank_momentum finite check.
        let mut values: Vec<Vec<f64>> = (0..calendar.len())
            .map(|row| vec![10.0 + row as f64, 10.0 + row as f64])
            .collect();
        values[0][0] = 0.0;
        let close = SymbolFrame::from_dates(
            calendar.iter().copied(),
            vec!["510500".to_string(), "510300".to_string()],
            values,
        )
        .unwrap();
        let error = rotation_targets(
            &close,
            &input,
            &PyValue::int(1),
            &PyValue::int(1),
            &PyValue::string("daily"),
        )
        .unwrap_err();
        assert_eq!(
            error.message(),
            "Momentum values must be finite with unique symbols"
        );

        // Duplicate columns: no iteration -> allowed; iteration -> unique-symbol error.
        let dup_values = vec![vec![10.0, 11.0, 12.0, 13.0]; 2];
        let close = SymbolFrame::from_dates(
            [date(2024, 1, 1), date(2024, 1, 2)],
            vec![
                "a".to_string(),
                "a".to_string(),
                "b".to_string(),
                "b".to_string(),
            ],
            dup_values,
        )
        .unwrap();
        let two_day_calendar = [date(2024, 1, 1), date(2024, 1, 2)];
        let targets = rotation_targets(
            &close,
            &calendar_of(&two_day_calendar),
            &PyValue::int(1),
            &PyValue::int(1),
            &PyValue::string("daily"),
        )
        .unwrap();
        assert_eq!(targets.columns().len(), 4);
        let dup_values = vec![
            vec![10.0, 11.0, 12.0, 13.0],
            vec![11.0, 12.0, 13.0, 14.0],
            vec![12.0, 13.0, 14.0, 15.0],
        ];
        let close = SymbolFrame::from_dates(
            [date(2024, 1, 1), date(2024, 1, 2), date(2024, 1, 3)],
            vec![
                "a".to_string(),
                "a".to_string(),
                "b".to_string(),
                "b".to_string(),
            ],
            dup_values,
        )
        .unwrap();
        let three_day_calendar = [date(2024, 1, 1), date(2024, 1, 2), date(2024, 1, 3)];
        let error = rotation_targets(
            &close,
            &calendar_of(&three_day_calendar),
            &PyValue::int(1),
            &PyValue::int(1),
            &PyValue::string("daily"),
        )
        .unwrap_err();
        assert_eq!(
            error.message(),
            "Momentum values must be finite with unique symbols"
        );
    }

    #[test]
    fn huge_top_k_division_is_lazy_per_eligible_row() {
        let week = [
            date(2024, 1, 1),
            date(2024, 1, 2),
            date(2024, 1, 3),
            date(2024, 1, 4),
            date(2024, 1, 5),
        ];
        let input = calendar_of(&week);
        let huge = PyValue::Int(crate::PyInt::parse(&format!("1{}", "0".repeat(400))).unwrap());
        // All-nonpositive momentum -> no division -> OK.
        let values: Vec<Vec<f64>> = (0..week.len())
            .map(|row| vec![20.0 - row as f64, 10.0 - row as f64])
            .collect();
        let close = SymbolFrame::from_dates(
            week.iter().copied(),
            vec!["a".to_string(), "b".to_string()],
            values,
        )
        .unwrap();
        let targets = rotation_targets(
            &close,
            &input,
            &PyValue::int(1),
            &huge,
            &PyValue::string("daily"),
        )
        .unwrap();
        for row in 2..targets.len() {
            assert_eq!(targets.values()[row], vec![0.0, 0.0]);
        }
        // Positive eligible momentum -> OverflowError int too large to convert to float.
        let values: Vec<Vec<f64>> = (0..week.len())
            .map(|row| vec![10.0 + row as f64, 10.0 + row as f64])
            .collect();
        let close = SymbolFrame::from_dates(
            week.iter().copied(),
            vec!["a".to_string(), "b".to_string()],
            values,
        )
        .unwrap();
        let error = rotation_targets(
            &close,
            &input,
            &PyValue::int(1),
            &huge,
            &PyValue::string("daily"),
        )
        .unwrap_err();
        assert_eq!(error.class_name(), "OverflowError");
        assert_eq!(error.message(), "int too large to convert to float");
    }
}
