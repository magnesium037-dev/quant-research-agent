//! `backtest.run_backtest` (L69-150): orchestration over injected market data and an
//! injected experiment store.
//!
//! The port keeps the original control flow and all externally visible artifacts:
//!
//! * validation order and exact messages: symbols → momentum parameters → rebalance/cash →
//!   `date.fromisoformat` (start, then end) → `first > last` → `last = min(end, yesterday)`
//!   (UTC+8 market date minus one day; `parameters.end` keeps the caller's string) → calendar
//!   shape/coverage → `len(evaluation) >= 4` → warmup `position >= lookback + 1` → sorted
//!   symbols' raw history via `validate_frame` (canonical `expected` range) → snapshot hash →
//!   `rotation_targets` → 70/30 split → 3 periods × (5, 0, 10 bp) × (strategy, equal_weight);
//! * the snapshot payload (`source`, `adjust`, `metadata` = `dict(frame.attrs)`, full
//!   `calendar`, per-symbol `dates`/`columns`/`values` from the *validated* frame) and the
//!   two hash rules: compact `sort_keys` JSON through the store's `save_snapshot`, default
//!   separators when no store is given;
//! * the period dictionaries' insertion order (`full, development, holdout`; `start, end,
//!   strategy, equal_weight, cost_sensitivity_bps, return_difference, cash`; sensitivity keys
//!   `5, 0, 10`; the all-zero `cash` placeholder with the original `initial_cash` int/float);
//! * failure recording: any error inside the run is recorded as
//!   `{"status":"failed","error":str(exc),"parameters":params,"snapshot_id":snapshot_id}`
//!   before it is re-raised (`snapshot_id` is `None` before the snapshot step and `Some` for
//!   failures after it, e.g. non-finite momentum); the store's `record_experiment` round-trips
//!   successful results through sorted-key JSON and sets `holdout_previously_viewed` from
//!   completed experiments whose holdout interval overlaps.
//!
//! The injectable dependencies are [`BacktestProvider`] (calendar, raw history, market date)
//! and [`ExperimentStore`] (`save_snapshot`, `record_experiment`). `qagent-data`'s
//! `MarketData` is adapted by [`crate::MarketDataProvider`]; [`MemoryStore`] mirrors
//! `store.py`'s snapshot hash, experiment validation, sorted JSON round-trip and holdout
//! overlap for tests and the differential driver. `rust/store` is not a dependency here.

use std::collections::BTreeMap;

use jiff::civil::Date;
use qagent_core::{
    format_date, rotation_targets, validate_frame, CalendarInput, FrameInput, PyValue, SymbolFrame,
};
use qagent_data::time::{date_to_days, days_to_date, parse_py_date};

use crate::error::BacktestError;
use crate::json::{sha256_hex, Json};
use crate::number::PyNumber;
use crate::simulate::{detail_to_json, metrics_to_json, simulate};
use crate::{
    LIMITATIONS, PERIODS, SENSITIVITY_BPS, SNAPSHOT_ADJUST, SNAPSHOT_SOURCE, SYMBOL_LEN, TEMPLATE,
};

/// Raw history for one symbol as returned by the provider: the unvalidated frame (so
/// `run_backtest` applies `qagent-core::validate_frame` exactly like the original) plus the
/// DataFrame `attrs` (`dict(frame.attrs)` in the snapshot payload metadata).
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    /// Raw frame input (`FrameInput::DataFrame` for a pandas DataFrame).
    pub frame: FrameInput,
    /// `frame.attrs` as ordered key/value entries.
    pub attrs: Vec<(String, Json)>,
}

/// Injected market dependency for [`run_backtest`].
pub trait BacktestProvider {
    /// Today's market date in UTC+8 (`datetime.now(timezone(timedelta(hours=8))).date()`).
    /// `run_backtest` uses `market_today() - 1 day` as `yesterday`.
    fn market_today(&self) -> Date;
    /// Raw trading calendar (`data.get_calendar()`); may be invalid in injected tests.
    fn get_calendar(&self) -> Result<CalendarInput, BacktestError>;
    /// Raw hfq history (`data.get_history(symbol, start, end, adjust)`).
    fn get_history(
        &self,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> Result<History, BacktestError>;
}

/// Inputs of `run_backtest`.
///
/// Python inspects the dynamic types of `symbols`/`lookback`/`top_k`/`rebalance`/
/// `initial_cash`; the typed API fixes them to `Vec<String>`/`i64`/`i64`/`String`/
/// [`PyNumber`], so non-list symbols, non-string codes, `bool`/`float` lookback or `bool`
/// initial cash are outside the typed domain (the value-range checks are preserved).
/// `initial_cash` keeps Python `int`/`float` identity and arbitrary integer range.
#[derive(Debug, Clone, PartialEq)]
pub struct BacktestRequest {
    /// 2..=20 distinct six-digit ETF codes (original order is preserved in `parameters`).
    pub symbols: Vec<String>,
    /// Original `start` string (parsed with Python `date.fromisoformat`; kept verbatim in
    /// `parameters`).
    pub start: String,
    /// Original `end` string (kept verbatim in `parameters` even when truncated).
    pub end: String,
    /// 20, 60 or 120.
    pub lookback: i64,
    /// 1 or 2.
    pub top_k: i64,
    /// `"daily"` or `"weekly"`.
    pub rebalance: String,
    /// Finite positive Python int/float.
    pub initial_cash: PyNumber,
}

impl BacktestRequest {
    /// Request with the original defaults: `lookback=60, top_k=2, rebalance="weekly",
    /// initial_cash=100000` (Python `int`).
    pub fn new(symbols: Vec<String>, start: impl Into<String>, end: impl Into<String>) -> Self {
        Self {
            symbols,
            start: start.into(),
            end: end.into(),
            lookback: 60,
            top_k: 2,
            rebalance: "weekly".to_string(),
            initial_cash: PyNumber::int(100_000),
        }
    }

    /// Override `lookback`.
    pub fn with_lookback(mut self, lookback: i64) -> Self {
        self.lookback = lookback;
        self
    }

    /// Override `top_k`.
    pub fn with_top_k(mut self, top_k: i64) -> Self {
        self.top_k = top_k;
        self
    }

    /// Override `rebalance`.
    pub fn with_rebalance(mut self, rebalance: impl Into<String>) -> Self {
        self.rebalance = rebalance.into();
        self
    }

    /// Override `initial_cash`.
    pub fn with_initial_cash(mut self, initial_cash: PyNumber) -> Self {
        self.initial_cash = initial_cash;
        self
    }
}

/// Injected experiment store (`store.Store`'s two methods used by `run_backtest`).
pub trait ExperimentStore {
    /// `store.save_snapshot(payload)`: canonical compact sorted-key JSON (`store._json`),
    /// SHA-256 hex digest; idempotent insert (`INSERT OR IGNORE`).
    fn save_snapshot(&mut self, payload: &Json) -> Result<String, BacktestError>;
    /// `store.record_experiment(run_id, params, snapshot_id, result)`: validate status and
    /// holdout interval, compute `holdout_previously_viewed` from completed experiments,
    /// store the sorted-key JSON round-trip, and return the stored result (as Python's
    /// `["result"]`).
    fn record_experiment(
        &mut self,
        run_id: &str,
        params: &Json,
        snapshot_id: Option<&str>,
        result: Json,
    ) -> Result<Json, BacktestError>;
}

/// Store plus run id passed to [`run_backtest`] (`store=..., run_id=...`). Python allows
/// `run_id=None` and lets sqlite reject the insert; the typed API requires the id whenever a
/// store is supplied.
pub struct StoreContext<'a> {
    /// Experiment store.
    pub store: &'a mut dyn ExperimentStore,
    /// Run that owns the recorded experiments (`store.create_run(...)`).
    pub run_id: &'a str,
}

/// One experiment row stored by [`MemoryStore`] (normalized fields of `store._experiment`).
#[derive(Debug, Clone, PartialEq)]
pub struct StoredExperiment {
    /// Owning run id.
    pub run_id: String,
    /// `params` (sorted-key JSON round-trip).
    pub params: Json,
    /// Snapshot id (`None` for failures before the snapshot step).
    pub snapshot_id: Option<String>,
    /// Stored result (sorted-key JSON round-trip, `holdout_previously_viewed` set).
    pub result: Json,
    /// `"completed"` or `"failed"`.
    pub status: String,
    /// Holdout start date (`Some` only for completed experiments).
    pub holdout_start: Option<String>,
    /// Holdout end date (`Some` only for completed experiments).
    pub holdout_end: Option<String>,
    /// Whether an earlier completed experiment overlapped the holdout interval at insert.
    pub holdout_previously_viewed: bool,
    /// Insertion timestamp placeholder (not compared by the differential).
    pub created_at: String,
}

/// In-memory mirror of the `Store` behavior `backtest.py` relies on.
///
/// `save_snapshot` hashes `store._json(payload)` (compact sorted-key JSON, `allow_nan=False`);
/// `record_experiment` validates the status and (for completed runs) the holdout interval and
/// non-empty snapshot id, checks completed-experiment overlap, round-trips the result through
/// sorted-key JSON and sets `holdout_previously_viewed`. It is a test/driver double, not a
/// SQLite implementation (`rust/store` can implement [`ExperimentStore`] for production).
#[derive(Debug, Default)]
pub struct MemoryStore {
    snapshots: Vec<(String, String)>,
    experiments: Vec<StoredExperiment>,
    sequence: u64,
}

impl MemoryStore {
    /// Empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stored snapshot ids in insertion order.
    pub fn snapshot_ids(&self) -> Vec<String> {
        self.snapshots.iter().map(|(id, _)| id.clone()).collect()
    }

    /// Stored canonical snapshot text for `id`.
    pub fn snapshot_payload(&self, id: &str) -> Option<&str> {
        self.snapshots
            .iter()
            .find(|(stored, _)| stored == id)
            .map(|(_, payload)| payload.as_str())
    }

    /// Stored experiments in insertion order.
    pub fn experiments(&self) -> &[StoredExperiment] {
        &self.experiments
    }
}

impl ExperimentStore for MemoryStore {
    fn save_snapshot(&mut self, payload: &Json) -> Result<String, BacktestError> {
        let text = payload.canonical_dumps(true)?;
        let id = sha256_hex(&text);
        if !self.snapshots.iter().any(|(stored, _)| *stored == id) {
            self.snapshots.push((id.clone(), text));
        }
        Ok(id)
    }

    fn record_experiment(
        &mut self,
        run_id: &str,
        params: &Json,
        snapshot_id: Option<&str>,
        result: Json,
    ) -> Result<Json, BacktestError> {
        // `store.record_experiment` starts with `params = _json(params)` and
        // `result = json.loads(_json(result))`: both use `allow_nan=False` compact sorted
        // JSON, so non-finite numbers anywhere in `params`/`result` raise that ValueError
        // before any validation or insert (e.g. a failed run whose `initial_cash` is NaN).
        params.canonical_dumps(true)?;
        result.canonical_dumps(true)?;
        let mut roundtrip = result.sorted_keys();
        let status = roundtrip
            .get("status")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        if status != "completed" && status != "failed" {
            return Err(BacktestError::value("实验状态须为 completed 或 failed"));
        }
        let mut holdout_start: Option<String> = None;
        let mut holdout_end: Option<String> = None;
        let mut viewed = false;
        if status == "completed" {
            let start = roundtrip
                .get("holdout_start")
                .and_then(Json::as_str)
                .ok_or_else(|| BacktestError::new("KeyError", "'holdout_start'"))?;
            let end = roundtrip
                .get("holdout_end")
                .and_then(Json::as_str)
                .ok_or_else(|| BacktestError::new("KeyError", "'holdout_end'"))?;
            let start = format_date(parse_py_date(start)?);
            let end = format_date(parse_py_date(end)?);
            if start > end || snapshot_id.is_none_or(str::is_empty) {
                return Err(BacktestError::value("成功实验需要快照和有效留出区间"));
            }
            viewed = self.experiments.iter().any(|experiment| {
                experiment.status == "completed"
                    && experiment
                        .holdout_start
                        .as_deref()
                        .is_some_and(|old_start| old_start <= end.as_str())
                    && experiment
                        .holdout_end
                        .as_deref()
                        .is_some_and(|old_end| old_end >= start.as_str())
            });
            holdout_start = Some(start);
            holdout_end = Some(end);
        }
        roundtrip.set("holdout_previously_viewed", Json::Bool(viewed));
        let stored = roundtrip.sorted_keys();
        self.sequence += 1;
        self.experiments.push(StoredExperiment {
            run_id: run_id.to_string(),
            params: params.sorted_keys(),
            snapshot_id: snapshot_id.map(str::to_string),
            result: stored.clone(),
            status,
            holdout_start,
            holdout_end,
            holdout_previously_viewed: viewed,
            created_at: format!("2026-01-01T00:00:{:02}+00:00", self.sequence % 60),
        });
        Ok(stored)
    }
}

/// `split = int(len(evaluation) * .7)`: Python float multiplication then truncation.
pub fn split_index(len: usize) -> usize {
    (len as f64 * 0.7) as usize
}

fn six_digit_symbol(symbol: &str) -> bool {
    symbol.len() == SYMBOL_LEN && symbol.bytes().all(|byte| byte.is_ascii_digit())
}

fn calendar_error() -> BacktestError {
    BacktestError::value("Trading calendar does not cover requested range and next session")
}

/// Inline calendar validation of `backtest.py` L89-92: every invalid shape (not a
/// `DatetimeIndex`, empty, NaT, duplicates, non-monotonic, timezone-aware, non-midnight)
/// raises the same coverage message as a calendar that does not span `[first, last]` plus
/// one following session.
fn validated_calendar_dates(calendar: &CalendarInput) -> Result<Vec<Date>, BacktestError> {
    let CalendarInput::Datetime(entries) = calendar else {
        return Err(calendar_error());
    };
    if entries.is_empty() {
        return Err(calendar_error());
    }
    let mut dates = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            qagent_core::RawTimestamp::Naive(stamp) if stamp.is_midnight() => {
                dates.push(stamp.date)
            }
            _ => return Err(calendar_error()),
        }
    }
    if dates.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(calendar_error());
    }
    Ok(dates)
}

fn get_loc(dates: &[Date], date: Date) -> Option<usize> {
    dates.binary_search(&date).ok()
}

fn build_params(request: &BacktestRequest) -> Json {
    Json::object(vec![
        (
            "symbols",
            Json::Array(
                request
                    .symbols
                    .iter()
                    .map(|symbol| Json::str(symbol.clone()))
                    .collect(),
            ),
        ),
        ("start", Json::str(request.start.clone())),
        ("end", Json::str(request.end.clone())),
        ("lookback", Json::Int(request.lookback.to_string())),
        ("top_k", Json::Int(request.top_k.to_string())),
        ("rebalance", Json::str(request.rebalance.clone())),
        ("initial_cash", request.initial_cash.to_json()),
        ("template", Json::str(TEMPLATE)),
        ("adjust", Json::str(SNAPSHOT_ADJUST)),
    ])
}

fn fill_rows(
    dates: &[Date],
    expected: &[Date],
    rows: &[Vec<f64>],
) -> Result<Vec<Vec<f64>>, BacktestError> {
    dates
        .iter()
        .map(|date| {
            let index = expected
                .iter()
                .position(|candidate| candidate == date)
                .ok_or_else(|| {
                    BacktestError::value(format!(
                        "internal: date {} missing from expected range",
                        format_date(*date)
                    ))
                })?;
            Ok(rows[index].clone())
        })
        .collect()
}

fn matrix_frame(
    dates: &[Date],
    symbols: &[String],
    values: &[Vec<f64>],
) -> Result<SymbolFrame, BacktestError> {
    SymbolFrame::from_dates(dates.iter().copied(), symbols.to_vec(), values.to_vec())
        .map_err(BacktestError::from)
}

/// Run the 70/30 split + cost-sensitivity research simulation (`backtest.run_backtest`).
///
/// `provider` injects the calendar, hfq histories and market date; `store` (with `run_id`)
/// records the snapshot and experiment exactly like `store.Store`. Returns the result as
/// Python-ordered JSON: insertion order as built by the original without a store, or the
/// sorted-key JSON round-trip (`holdout_previously_viewed` set) when a store was supplied.
pub fn run_backtest(
    provider: &dyn BacktestProvider,
    request: &BacktestRequest,
    store: Option<StoreContext<'_>>,
) -> Result<Json, BacktestError> {
    let params = build_params(request);
    let mut snapshot_id: Option<String> = None;
    let mut store_slot = store;
    let outcome = run_inner(
        provider,
        request,
        &params,
        &mut snapshot_id,
        store_slot.as_mut(),
    );
    match outcome {
        Ok(result) => Ok(result),
        Err(error) => {
            if let Some(context) = store_slot.as_mut() {
                let StoreContext {
                    store: store_ref,
                    run_id: run_id_ref,
                } = context;
                let experiment_store: &mut dyn ExperimentStore = &mut **store_ref;
                let run_id: &str = run_id_ref;
                let failed = Json::object(vec![
                    ("status", Json::str("failed")),
                    ("error", Json::str(error.message().to_string())),
                    ("parameters", params.clone()),
                    (
                        "snapshot_id",
                        snapshot_id
                            .as_deref()
                            .map(|id| Json::str(id.to_string()))
                            .unwrap_or(Json::Null),
                    ),
                ]);
                // A failure while recording the failed experiment replaces the original
                // error, like Python's `except` block calling `record_experiment` unguarded.
                experiment_store.record_experiment(
                    run_id,
                    &params,
                    snapshot_id.as_deref(),
                    failed,
                )?;
            }
            Err(error)
        }
    }
}

fn run_inner(
    provider: &dyn BacktestProvider,
    request: &BacktestRequest,
    params: &Json,
    snapshot_id: &mut Option<String>,
    mut store: Option<&mut StoreContext<'_>>,
) -> Result<Json, BacktestError> {
    // 1. symbols (typed: Vec<String>; Python's isinstance(list)/str checks are the typed boundary).
    if !(2..=20).contains(&request.symbols.len())
        || request
            .symbols
            .iter()
            .any(|symbol| !six_digit_symbol(symbol))
        || request
            .symbols
            .iter()
            .enumerate()
            .any(|(index, symbol)| request.symbols[..index].contains(symbol))
    {
        return Err(BacktestError::value(
            "Specify 2..20 distinct six-digit ETF codes",
        ));
    }
    // 2. momentum parameters (typed i64: `type(...) is int`, so bool/float cannot arrive).
    if !matches!(request.lookback, 20 | 60 | 120) || !matches!(request.top_k, 1 | 2) {
        return Err(BacktestError::value("Invalid momentum parameters"));
    }
    // 3. rebalance or initial cash. Python checks `rebalance not in (...)` first, then
    //    `type(initial_cash) in (int, float)`, then `math.isfinite` (OverflowError for huge
    //    ints), then `initial_cash <= 0`.
    if request.rebalance != "daily" && request.rebalance != "weekly" {
        return Err(BacktestError::value("Invalid rebalance or initial cash"));
    }
    let initial_cash_f64 = match &request.initial_cash {
        PyNumber::Int(int) => int
            .to_f64()
            .ok_or_else(|| BacktestError::overflow("int too large to convert to float"))?,
        PyNumber::Float(float) => *float,
    };
    if !initial_cash_f64.is_finite() || !request.initial_cash.is_positive() {
        return Err(BacktestError::value("Invalid rebalance or initial cash"));
    }

    // 4. date parsing and ordering.
    let first = parse_py_date(&request.start)?;
    let last_raw = parse_py_date(&request.end)?;
    if first > last_raw {
        return Err(BacktestError::value("start must not exceed end"));
    }

    // 5. `yesterday = datetime.now(UTC+8).date() - 1 day`; `last = min(end, yesterday)`.
    let today = provider.market_today();
    let yesterday = days_to_date(date_to_days(today) - 1)
        .ok_or_else(|| BacktestError::value("market date is out of range"))?;
    let last = if last_raw <= yesterday {
        last_raw
    } else {
        yesterday
    };

    // 6. calendar fetch and inline validation/coverage.
    let calendar = provider.get_calendar()?;
    let calendar_dates = validated_calendar_dates(&calendar)?;
    if calendar_dates[0] > first || *calendar_dates.last().expect("non-empty") <= last {
        return Err(calendar_error());
    }
    let evaluation: Vec<Date> = calendar_dates
        .iter()
        .copied()
        .filter(|date| *date >= first && *date <= last)
        .collect();
    if evaluation.len() < 4 {
        return Err(BacktestError::value(
            "Need at least four completed evaluation sessions",
        ));
    }
    let position = get_loc(&calendar_dates, evaluation[0]).ok_or_else(calendar_error)?;
    if (position as i64) < request.lookback + 1 {
        return Err(BacktestError::value(
            "Trading calendar has insufficient warmup",
        ));
    }
    let last_evaluation_position = get_loc(&calendar_dates, *evaluation.last().expect("non-empty"))
        .ok_or_else(calendar_error)?;
    let lookback = request.lookback as usize;
    let expected: Vec<Date> =
        calendar_dates[position - lookback - 1..=last_evaluation_position].to_vec();

    // 7. per-symbol raw history, metadata attrs, validate_frame.
    let mut symbols: Vec<String> = request.symbols.clone();
    symbols.sort();
    let expected_calendar = CalendarInput::from_dates(expected.iter().copied());
    let mut metadata_entries: Vec<(String, Json)> = Vec::with_capacity(symbols.len());
    let mut validated_frames: Vec<(String, qagent_core::DailyFrame)> =
        Vec::with_capacity(symbols.len());
    for symbol in &symbols {
        let history = provider.get_history(
            symbol,
            &format_date(expected[0]),
            &format_date(*expected.last().expect("non-empty")),
            SNAPSHOT_ADJUST,
        )?;
        metadata_entries.push((symbol.clone(), Json::Object(history.attrs.clone())));
        let frame = validate_frame(&history.frame, &expected_calendar, symbol)?;
        validated_frames.push((symbol.clone(), frame));
    }

    // 8. close/opening matrices in sorted-symbol order; snapshot payload.
    let mut close_values: Vec<Vec<f64>> = vec![Vec::with_capacity(symbols.len()); expected.len()];
    let mut open_values: Vec<Vec<f64>> = vec![Vec::with_capacity(symbols.len()); expected.len()];
    let mut price_entries: Vec<(String, Json)> = Vec::with_capacity(symbols.len());
    for (symbol, frame) in &validated_frames {
        let dates: Vec<String> = frame
            .dates()
            .iter()
            .map(|date| format_date(*date))
            .collect();
        let mut rows: Vec<Json> = Vec::with_capacity(frame.len());
        for row in 0..frame.len() {
            close_values[row].push(frame.close()[row]);
            open_values[row].push(frame.open()[row]);
            rows.push(Json::Array(vec![
                Json::Float(frame.open()[row]),
                Json::Float(frame.high()[row]),
                Json::Float(frame.low()[row]),
                Json::Float(frame.close()[row]),
                Json::Float(frame.volume()[row]),
            ]));
        }
        price_entries.push((
            symbol.clone(),
            Json::object(vec![
                (
                    "dates",
                    Json::Array(dates.into_iter().map(Json::Str).collect()),
                ),
                (
                    "columns",
                    Json::Array(
                        ["Open", "High", "Low", "Close", "Volume"]
                            .iter()
                            .map(|name| Json::str(*name))
                            .collect(),
                    ),
                ),
                ("values", Json::Array(rows)),
            ]),
        ));
    }
    let payload = Json::object(vec![
        ("source", Json::str(SNAPSHOT_SOURCE)),
        ("adjust", Json::str(SNAPSHOT_ADJUST)),
        ("metadata", Json::Object(metadata_entries)),
        (
            "calendar",
            Json::Array(
                calendar_dates
                    .iter()
                    .map(|date| Json::str(format_date(*date)))
                    .collect(),
            ),
        ),
        ("prices", Json::Object(price_entries)),
    ]);

    // 9. snapshot id: store path hashes compact JSON; no-store path hashes default-separator
    //    JSON. Assignment happens only after the hash/store call succeeds.
    let new_snapshot_id = if let Some(context) = store.as_mut() {
        let StoreContext {
            store: store_ref, ..
        } = &mut **context;
        let experiment_store: &mut dyn ExperimentStore = &mut **store_ref;
        Some(experiment_store.save_snapshot(&payload)?)
    } else {
        let text = payload.canonical_dumps(false)?;
        Some(sha256_hex(&text))
    };
    *snapshot_id = new_snapshot_id;

    // 10. rotation targets over the full expected range and the full calendar.
    let close_frame = matrix_frame(&expected, &symbols, &close_values)?;
    let targets = rotation_targets(
        &close_frame,
        &CalendarInput::from_dates(calendar_dates.iter().copied()),
        &PyValue::Int(request.lookback.into()),
        &PyValue::Int(request.top_k.into()),
        &PyValue::string(request.rebalance.clone()),
    )?;
    let target_values: Vec<Vec<f64>> = targets.values().to_vec();

    // 11. 70/30 split and the three periods.
    let split = split_index(evaluation.len());
    let periods: Vec<(&str, Vec<Date>)> = vec![
        (PERIODS[0], evaluation.clone()),
        (PERIODS[1], evaluation[..split].to_vec()),
        (PERIODS[2], evaluation[split..].to_vec()),
    ];
    let mut summary_entries: Vec<(String, Json)> = Vec::with_capacity(periods.len());
    let mut details_entries: Vec<(String, Json)> = Vec::with_capacity(periods.len());
    for (period_name, days) in &periods {
        let period_start = format_date(days[0]);
        let period_end = format_date(*days.last().expect("non-empty"));
        let first_position = get_loc(&calendar_dates, days[0]).ok_or_else(calendar_error)?;
        let previous = calendar_dates[first_position - 1];
        let mut dates = Vec::with_capacity(days.len() + 1);
        dates.push(previous);
        dates.extend(days.iter().copied());

        let price_rows = fill_rows(&dates, &expected, &close_values)?;
        let open_rows = fill_rows(&dates, &expected, &open_values)?;
        let mut weight_rows = fill_rows(&dates, &expected, &target_values)?;
        weight_rows[0].fill(f64::NAN);
        let mut benchmark_rows = vec![vec![f64::NAN; symbols.len()]; dates.len()];
        let equal_weight = 1.0 / symbols.len() as f64;
        benchmark_rows[1].fill(equal_weight);
        let prices = matrix_frame(&dates, &symbols, &price_rows)?;
        let opens = matrix_frame(&dates, &symbols, &open_rows)?;
        let weights = matrix_frame(&dates, &symbols, &weight_rows)?;
        let benchmark = matrix_frame(&dates, &symbols, &benchmark_rows)?;

        let mut period_summary = vec![
            ("start".to_string(), Json::str(period_start)),
            ("end".to_string(), Json::str(period_end)),
        ];
        let mut period_details: Vec<(String, Json)> = Vec::new();
        let mut sensitivity: Vec<(String, Json)> = Vec::new();
        let mut return_difference_at_5 = 0.0f64;
        for bps in SENSITIVITY_BPS {
            let fee = bps as f64 / 10_000.0;
            let mut pair: Vec<(String, Json)> = Vec::new();
            let mut returns: BTreeMap<&str, f64> = BTreeMap::new();
            for (label, allocation) in [("strategy", &weights), ("equal_weight", &benchmark)] {
                let (metrics, detail) =
                    simulate(&prices, &opens, allocation, &request.initial_cash, fee)?;
                returns.insert(label, metrics.total_return);
                if bps == 5 {
                    period_summary.push((label.to_string(), metrics_to_json(&metrics)));
                    period_details.push((label.to_string(), detail_to_json(&detail)));
                }
                pair.push((label.to_string(), metrics_to_json(&metrics)));
            }
            let difference = returns["strategy"] - returns["equal_weight"];
            if bps == 5 {
                return_difference_at_5 = difference;
            }
            pair.push(("return_difference".to_string(), Json::Float(difference)));
            sensitivity.push((bps.to_string(), Json::Object(pair)));
        }
        period_summary.push((
            "cost_sensitivity_bps".to_string(),
            Json::Object(sensitivity),
        ));
        period_summary.push((
            "return_difference".to_string(),
            Json::Float(return_difference_at_5),
        ));
        let cash_number = request.initial_cash.to_json();
        period_summary.push((
            "cash".to_string(),
            Json::object(vec![
                ("initial_cash", cash_number.clone()),
                ("final_equity", cash_number),
                ("total_return", Json::Float(0.0)),
                ("annualized_return", Json::Float(0.0)),
                ("max_drawdown", Json::Float(0.0)),
                ("cost", Json::Float(0.0)),
            ]),
        ));
        summary_entries.push((period_name.to_string(), Json::Object(period_summary)));
        details_entries.push((period_name.to_string(), Json::Object(period_details)));
    }

    let holdout = &periods[2].1;
    let result = Json::object(vec![
        ("status", Json::str("completed")),
        ("parameters", params.clone()),
        (
            "snapshot_id",
            snapshot_id
                .as_deref()
                .map(|id| Json::str(id.to_string()))
                .unwrap_or(Json::Null),
        ),
        ("holdout_start", Json::str(format_date(holdout[0]))),
        (
            "holdout_end",
            Json::str(format_date(*holdout.last().expect("non-empty"))),
        ),
        ("summary", Json::Object(summary_entries)),
        ("details", Json::Object(details_entries)),
        (
            "limitations",
            Json::Array(LIMITATIONS.iter().map(|text| Json::str(*text)).collect()),
        ),
        ("holdout_previously_viewed", Json::Bool(false)),
    ]);

    if let Some(context) = store.as_mut() {
        let StoreContext {
            store: store_ref,
            run_id: run_id_ref,
        } = &mut **context;
        let experiment_store: &mut dyn ExperimentStore = &mut **store_ref;
        let run_id: &str = run_id_ref;
        let recorded =
            experiment_store.record_experiment(run_id, params, snapshot_id.as_deref(), result)?;
        return Ok(recorded);
    }
    Ok(result)
}
