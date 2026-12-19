//! Pure Rust port of `src/qagent/strategy.py`.
//!
//! This crate is a direct port (ADR-007): the original uses pandas `Series`, `DataFrame`
//! and `DatetimeIndex`, which the rust-anything bridge cannot represent, so the rules are
//! implemented on Rust data structures and proven by differential tests against the
//! original Python (`tests/fixtures/cases.json`, `tests/golden/expected.jsonl`,
//! `tests/differential.py`). No PyO3, no Python runtime dependency.
//!
//! Public surface:
//!
//! * [`TradingCalendar`] / [`CalendarInput`] / [`validate_calendar`] / [`weekly_schedule`]
//!   — ascending, timezone-free [`jiff::civil::Date`] calendars and `W-FRI` pairs.
//! * [`MomentumSeries`] / [`rank_momentum`] — momentum by code, full ranks and weights in
//!   the original dict/list order.
//! * [`DailyFrame`] / [`FrameInput`] / [`validate_frame`] — date-indexed OHLCV columns.
//! * [`SymbolFrame`] / [`rotation_targets`] — close-price matrix in, target-weight matrix
//!   out, with daily/weekly rebalancing and next-session execution.
//! * [`StrategyError`] — Python exception class (`ValueError`, `KeyError`, `IndexError`,
//!   `OverflowError`, ...) plus the exact `str(e)` text.
//! * [`PyValue`] / [`PyInt`] — Python-typed arguments (`type(top_k) is int`, bool is not
//!   int, arbitrary-precision ints) and [`PyJson`] — Python-compatible JSON text.
//!
//! Module constants mirror `strategy.py`; later `data`/`backtest`/`paper` ports construct
//! [`DailyFrame`]s from fetched history, assemble a [`SymbolFrame`] of closes, and read
//! target weights by `(index, column)` instead of pandas labels.

#![forbid(unsafe_code)]

pub mod calendar;
pub mod error;
pub mod frame;
pub mod harness;
pub mod momentum;
pub mod pyjson;
pub mod pyvalue;
pub mod rotation;

pub use calendar::{
    format_date, validate_calendar, week_end, weekly_schedule, CalendarInput, FrameTimestamp,
    RawTimestamp, TradingCalendar,
};
pub use error::StrategyError;
pub use frame::{validate_frame, DailyFrame, FrameInput, RawDateFrame, RawIndex, OHLCV_COLUMNS};
pub use momentum::{rank_momentum, MomentumItem, MomentumSeries, RankOutput, RankRow};
pub use pyjson::{format_python_float, PyJson};
pub use pyvalue::{is_json_integer_token, PyInt, PyValue};
pub use rotation::{rotation_targets, SymbolFrame};

/// `strategy.STRATEGY_ID`.
pub const STRATEGY_ID: &str = "etf_momentum_60_2_weekly";
/// `strategy.STRATEGY_VERSION`.
pub const STRATEGY_VERSION: i64 = 1;
/// `strategy.UNIVERSE_VERSION`.
pub const UNIVERSE_VERSION: i64 = 1;
/// `strategy.LOOKBACK` (Python `int` 60).
pub const LOOKBACK: i64 = 60;
/// `strategy.TOP_K` (Python `int` 2).
pub const TOP_K: i64 = 2;
/// `strategy.REBALANCE`.
pub const REBALANCE: &str = "weekly";
/// `strategy.INVESTED_WEIGHT` (Python float `0.99`).
pub const INVESTED_WEIGHT: f64 = 0.99;
