//! Direct port of `src/qagent/episode.py`: time-isolated research episodes with
//! model-selected, simulated positions.
//!
//! All arithmetic, execution and counterfactuals are deterministic and use the
//! `qagent-paper` Decimal implementation at the Python default context (28 significant
//! digits, half-even), with `quantize(0.000000000001, ROUND_DOWN)` for target/buy
//! quantities. The state file is the canonical JSON tree (`qagent_paper::Json`) with the
//! original key order and CPython float text.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use jiff::civil::Date;
use qagent_core::{
    rank_momentum, validate_calendar, validate_frame, CalendarInput, DailyFrame, FrameInput,
    MomentumSeries, PyValue, RawDateFrame, RawIndex, TradingCalendar,
};
use qagent_data::time::{format_date, parse_py_date, Clock, SystemClock};
use qagent_paper::decimal::{Dec, DecError, PREC};
use qagent_paper::Json;

use crate::error::{EpisodeError, EpisodeResult};
use crate::json_ext::{
    array_mut, dumps_default, merge_into, obj_owned, object, pop_key, py_eq, py_float, py_isspace,
    py_str, py_strip, set_key, truthy,
};
use crate::persist::{
    digest, episode_folder, episode_path, load_state, persist_state, with_episode_lock,
};
use crate::provider::{EpisodeDataProvider, HistoryInput, HistorySource};
use crate::time::{
    day_start_plus_15, evidence_timestamp, iso_year_week, parse_exact_date, Stamp, MARKET_OFFSET,
};

/// `episode.VERSION`.
pub const VERSION: i64 = 1;
/// `episode.FEE` (`Decimal("0.0005")`).
pub const FEE_BPS: i64 = 5;

// App-fixture seam: optional deterministic `uuid.uuid4().hex` replacements consumed by
// `decide_episode` (and the default `create_episode` id). The original `uuid.uuid4().hex`
// is used whenever the sequence is unset or exhausted; production never sets it.
//
// The sequence is **thread-local**, so concurrent runs on different threads cannot
// consume each other's fixture ids. Each thread-local slot holds a shared queue behind an
// `Arc<Mutex<..>>` so a scoped worker thread can consume the same ids during a thread hop
// (see `snapshot_uuid_sequence`/`install_uuid_sequence`): only that worker's thread-local
// slot is cleared when its guard drops, while the caller keeps the remaining queue for the
// next step of the same run. Prefer `scoped_uuid_sequence` (RAII clears on drop, including
// panics) over the legacy `set_uuid_sequence`/`clear_uuid_sequence` pair. `run_episode`
// installs `clear_uuid_sequence_on_exit` so a fixture sequence is always cleared when a
// runner call returns, errors or unwinds.
thread_local! {
    static FIXED_UUIDS: std::cell::RefCell<
        Option<std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<String>>>>,
    > = const { std::cell::RefCell::new(None) };
}

/// RAII scope for the thread-local fixture uuid sequence: dropping it clears the sequence.
pub struct UuidSequenceGuard {
    _private: (),
}

impl Drop for UuidSequenceGuard {
    fn drop(&mut self) {
        clear_uuid_sequence();
    }
}

/// Set the deterministic uuid sequence (`episode.uuid.uuid4().hex` replacements) on the
/// current thread. Legacy entry point kept for the app fixture seam; new code should use
/// [`scoped_uuid_sequence`].
pub fn set_uuid_sequence<I: IntoIterator<Item = String>>(ids: I) {
    FIXED_UUIDS.with(|slot| {
        *slot.borrow_mut() = Some(std::sync::Arc::new(std::sync::Mutex::new(
            ids.into_iter().collect(),
        )));
    });
}

/// Clear the fixture uuid sequence on the current thread (back to random `uuid4`).
pub fn clear_uuid_sequence() {
    FIXED_UUIDS.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

/// Run a closure with a deterministic uuid sequence scoped to the current thread; the
/// sequence is cleared on normal return and on panic.
pub fn scoped_uuid_sequence<I: IntoIterator<Item = String>>(ids: I) -> UuidSequenceGuard {
    set_uuid_sequence(ids);
    UuidSequenceGuard { _private: () }
}

/// Guard that clears any fixture uuid sequence on the current thread when dropped; used by
/// `run_episode` so fixture ids cannot leak into a later run after an error or panic.
pub fn clear_uuid_sequence_on_exit() -> UuidSequenceGuard {
    UuidSequenceGuard { _private: () }
}

/// Opaque snapshot of the current thread's fixture uuid sequence. Created by
/// [`snapshot_uuid_sequence`] and installed on another thread (e.g. the scoped worker
/// thread `qagent_agent::run_research` uses when called inside an existing Tokio runtime)
/// with [`install_uuid_sequence`]. `Send` so bridges can carry it as an opaque
/// `Box<dyn Any + Send>` through the agent's thread handoff hook.
#[derive(Debug)]
pub struct UuidSequenceSnapshot {
    queue: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<String>>>,
}

/// Snapshot the current thread's fixture uuid sequence so a worker thread can consume the
/// same queue during a thread hop. Returns `None` when no sequence is set (production/random
/// path). The caller keeps its thread-local slot (and the remaining ids after the worker
/// finishes), so each step of a multi-step `run_episode` continues where the previous one
/// stopped instead of replaying or losing ids.
pub fn snapshot_uuid_sequence() -> Option<UuidSequenceSnapshot> {
    FIXED_UUIDS.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|queue| UuidSequenceSnapshot {
                queue: std::sync::Arc::clone(queue),
            })
    })
}

/// Install a snapshot on the current (worker) thread, sharing the caller's queue. The
/// returned guard clears the worker's thread-local slot when dropped (including on error or
/// panic unwinding) without clearing the caller's slot or the remaining shared ids.
pub fn install_uuid_sequence(snapshot: UuidSequenceSnapshot) -> UuidSequenceGuard {
    FIXED_UUIDS.with(|slot| {
        *slot.borrow_mut() = Some(snapshot.queue);
    });
    UuidSequenceGuard { _private: () }
}

fn next_uuid_hex() -> String {
    if let Some(value) = FIXED_UUIDS.with(|slot| {
        slot.borrow().as_ref().and_then(|queue| {
            queue
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .pop_front()
        })
    }) {
        return value;
    }
    uuid::Uuid::new_v4().simple().to_string()
}
/// `episode.COLUMNS`.
pub const COLUMNS: [&str; 5] = ["Open", "High", "Low", "Close", "Volume"];
/// `episode.ACTIONS`.
pub const ACTIONS: [&str; 6] = ["buy", "increase", "reduce", "sell", "hold", "wait"];
/// `episode.LIMITATIONS`.
pub const LIMITATIONS: [&str; 5] = [
    "Historical hfq prices are retrospectively adjusted research units, not a point-in-time price archive.",
    "Fractional research units; 5bp per fill; no minimum commission, lots, queue, market impact or dividend cash ledger.",
    "Targets use prior-close equity and next-session open; gaps can change realised weights and limit cash fills.",
    "Historical model training contamination is unknown; related decisions are not independent samples.",
    "Evidence availability reflects archived source timestamps, not proof the model had no prior knowledge.",
];
const METRIC_PORTFOLIO_NAMES: [&str; 6] = [
    "equity",
    "exposure",
    "pnl",
    "fees",
    "max_drawdown",
    "turnover",
];

fn fee_decimal() -> Dec {
    Dec::parse("0.0005").ok().flatten().expect("constant")
}

fn unit_exp() -> i32 {
    -12
}

fn div(left: &Dec, right: &Dec) -> EpisodeResult<Dec> {
    left.div(right, PREC).map_err(|error| match error {
        DecError::DivisionByZero => EpisodeError::new("DivisionByZero", "[Division by zero]"),
        DecError::InvalidOperation => EpisodeError::new("InvalidOperation", "[Invalid operation]"),
    })
}

fn quantize_down(value: &Dec) -> EpisodeResult<Dec> {
    value
        .quantize_down(unit_exp(), PREC)
        .map_err(|error| match error {
            DecError::DivisionByZero => EpisodeError::new("DivisionByZero", "[Division by zero]"),
            DecError::InvalidOperation => {
                EpisodeError::new("InvalidOperation", "[Invalid operation]")
            }
        })
}

/// `_decimal(value)`: `Decimal(str(value))`, rejecting bool/non-finite.
pub fn dec_from_json(value: &Json) -> EpisodeResult<Dec> {
    let invalid = || EpisodeError::value("Expected a finite number");
    let parsed = match value {
        Json::Bool(_) => Err(DecError::InvalidOperation),
        Json::Int(digits) => Dec::parse(digits).map_err(|_| DecError::InvalidOperation),
        Json::Float(number) => Ok(Dec::from_f64(*number)),
        Json::Str(text) => Dec::parse(text).map_err(|_| DecError::InvalidOperation),
        _ => return Err(invalid()),
    };
    match parsed {
        Ok(Some(value)) => Ok(value),
        _ => Err(invalid()),
    }
}

fn float_json(value: f64) -> Json {
    Json::Float(value)
}

fn new_account(cash: &Dec, symbols: &[String]) -> Json {
    let mut positions = Vec::with_capacity(symbols.len());
    for symbol in symbols {
        positions.push((symbol.clone(), Json::Str("0".to_string())));
    }
    object(vec![
        ("cash", Json::Str(cash.to_py_string())),
        ("positions", obj_owned(positions)),
        ("fees", Json::Str("0".to_string())),
        ("notional", Json::Str("0".to_string())),
        ("peak_equity", Json::Str(cash.to_py_string())),
        ("max_drawdown", Json::Str("0".to_string())),
    ])
}

fn default_opportunity() -> Json {
    object(vec![
        (
            "trigger",
            Json::Str(
                "在指定历史时点检查价格、量能与当时已公布事件是否形成值得研究的机会。".to_string(),
            ),
        ),
        (
            "hypothesis",
            Json::Str(
                "一致的事件与市场证据可能支持趋势延续；需比较入场、等待和退出条件后验证。"
                    .to_string(),
            ),
        ),
        (
            "research_question",
            Json::Str("当时已知信息是否足以承担风险，哪些新证据会推翻这个判断？".to_string()),
        ),
    ])
}

/// `_opportunity(value)`; `None`/JSON null returns the default research question.
pub fn opportunity_value(value: Option<&Json>) -> EpisodeResult<Json> {
    let value = match value {
        None | Some(Json::Null) => return Ok(default_opportunity()),
        Some(value) => value,
    };
    if !matches!(value, Json::Object(_)) {
        return Err(EpisodeError::value("Opportunity must be an object"));
    }
    let event = ["event", "trigger", "observation"]
        .iter()
        .any(|key| matches!(value.get(key), Some(Json::Str(text)) if !py_strip(text).is_empty()));
    if !event {
        return Err(EpisodeError::value(
            "Opportunity requires an event, trigger or observation",
        ));
    }
    let thesis = ["hypothesis", "thesis"]
        .iter()
        .any(|key| matches!(value.get(key), Some(Json::Str(text)) if !py_strip(text).is_empty()));
    if !thesis {
        return Err(EpisodeError::value(
            "Opportunity requires a hypothesis or thesis",
        ));
    }
    match dumps_default(value) {
        Ok(text) if text.len() <= 30_000 => Ok(value.clone()),
        _ => Err(EpisodeError::value(
            "Opportunity must be bounded finite JSON",
        )),
    }
}

/// `_source_snapshot`: validate and normalize the frozen evidence archive.
pub fn source_snapshot(sources: &Json) -> EpisodeResult<Vec<Json>> {
    let list = match sources {
        Json::Object(_) => sources.get("sources").unwrap_or(&Json::Null),
        other => other,
    };
    let list = match list {
        Json::Array(items) if items.len() <= 500 => items,
        _ => {
            return Err(EpisodeError::value(
                "Evidence must be a bounded source list",
            ))
        }
    };
    let mut result: Vec<Json> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in list {
        if !matches!(raw, Json::Object(_)) {
            return Err(EpisodeError::value("Invalid evidence source"));
        }
        let mut row = raw.clone();
        let source_id_value = match row.get("source_id") {
            Some(value) => value.clone(),
            None => row.get("id").cloned().unwrap_or(Json::Null),
        };
        let source_id = match &source_id_value {
            Json::Str(text) => text.clone(),
            _ => return Err(EpisodeError::value("Evidence needs unique IDs and titles")),
        };
        let title_ok = matches!(row.get("title"), Some(Json::Str(_)));
        if py_strip(&source_id).is_empty()
            || source_id.chars().count() > 150
            || seen.contains(&source_id)
            || !title_ok
        {
            return Err(EpisodeError::value("Evidence needs unique IDs and titles"));
        }
        let available = row.get("available_at").cloned().unwrap_or(Json::Null);
        evidence_timestamp(&available)?;
        set_key(&mut row, "source_id", Json::Str(source_id.clone()));
        if row.get("content").is_none() {
            let facts = match row.get("facts") {
                Some(Json::Array(items))
                    if items.iter().all(|item| matches!(item, Json::Object(_))) =>
                {
                    items.clone()
                }
                Some(Json::Array(_)) => return Err(EpisodeError::value("Invalid evidence facts")),
                None => Vec::new(),
                _ => return Err(EpisodeError::value("Invalid evidence facts")),
            };
            let content = facts
                .iter()
                .map(|fact| py_str(fact.get("statement").unwrap_or(&Json::Str(String::new()))))
                .collect::<Vec<_>>()
                .join("\n");
            set_key(&mut row, "content", Json::Str(content));
        }
        match row.get("content") {
            Some(Json::Str(text)) if text.chars().count() <= 50_000 => {}
            _ => return Err(EpisodeError::value("Evidence content exceeds limit")),
        }
        seen.insert(source_id);
        result.push(row);
    }
    let text = dumps_default(&Json::Array(result.clone()))
        .map_err(|_| EpisodeError::value("Evidence archive exceeds size limit"))?;
    if text.len() > 2_000_000 {
        return Err(EpisodeError::value("Evidence archive exceeds size limit"));
    }
    Ok(result)
}

/// Fixed resource lookup for knowledge files (`episode_pilot_sources.json`,
/// `expert_protocol.json`). No environment override: the original always reads the
/// package's `knowledge/` file. Candidates: the repository source tree (development),
/// then packaged resources next to the binary (`resources/qagent/knowledge`,
/// `resources/knowledge`, `knowledge`, and the parent `resources` directory for
/// `target/debug`-style layouts). Packaged resources next to the executable take precedence;
/// the repository source tree and cwd fallbacks are compiled in only for debug builds, so a
/// release binary never silently reads a source checkout or an unrelated cwd directory.
/// Returned paths are resolved (`..`/symlinks normalised).
pub fn resource_path(file_name: &str) -> Option<std::path::PathBuf> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(
                dir.join("resources")
                    .join("qagent")
                    .join("knowledge")
                    .join(file_name),
            );
            candidates.push(dir.join("resources").join("knowledge").join(file_name));
            candidates.push(dir.join("knowledge").join(file_name));
            if let Some(parent) = dir.parent() {
                candidates.push(
                    parent
                        .join("resources")
                        .join("qagent")
                        .join("knowledge")
                        .join(file_name),
                );
            }
        }
    }
    #[cfg(debug_assertions)]
    {
        let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        candidates.push(
            manifest
                .join("..")
                .join("..")
                .join("src")
                .join("qagent")
                .join("knowledge")
                .join(file_name),
        );
        candidates.push(
            std::path::PathBuf::from("src")
                .join("qagent")
                .join("knowledge")
                .join(file_name),
        );
    }
    candidates
        .into_iter()
        .find(|candidate| candidate.exists())
        .map(|candidate| qagent_paper::persist::resolve_path(&candidate))
}

/// Load the default evidence archive (`knowledge/episode_pilot_sources.json`).
pub fn load_default_sources() -> EpisodeResult<Vec<Json>> {
    let unavailable = || {
        EpisodeError::value(
            "Episode evidence archive unavailable; explicitly pass sources=[] for synthetic tests",
        )
    };
    let path = resource_path("episode_pilot_sources.json").ok_or_else(unavailable)?;
    let metadata = std::fs::metadata(&path).map_err(|_| unavailable())?;
    if metadata.len() > 2_000_000 {
        return Err(EpisodeError::value("Evidence archive exceeds size limit"));
    }
    let text = std::fs::read_to_string(&path).map_err(|_| unavailable())?;
    let value = Json::parse(&text).map_err(EpisodeError::value)?;
    source_snapshot(&value)
}

/// Evidence source input for `create_episode`.
#[derive(Clone, Debug, Default)]
pub enum SourcesInput {
    /// `sources=None`: load the frozen package archive.
    #[default]
    DefaultArchive,
    /// Explicit JSON value (list of sources or `{"sources": [...]}`); `sources=[]` in tests.
    Value(Json),
}

impl SourcesInput {
    pub fn explicit(value: Json) -> Self {
        SourcesInput::Value(value)
    }
}

/// Typed snapshot view used by the arithmetic functions.
struct SnapshotView {
    dates: Vec<String>,
    symbols: Vec<String>,
    prices: HashMap<String, Vec<Vec<Json>>>,
    metadata: HashMap<String, Json>,
    sources: Vec<Json>,
}

fn unavailable() -> EpisodeError {
    EpisodeError::value("Episode unavailable or invalid")
}

fn snapshot_view(state: &Json) -> EpisodeResult<SnapshotView> {
    let snapshot = state.get("snapshot").ok_or_else(unavailable)?;
    let dates: Vec<String> = match snapshot.get("dates") {
        Some(Json::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(|text| text.to_string())
                    .ok_or_else(unavailable)
            })
            .collect::<EpisodeResult<Vec<_>>>()?,
        _ => return Err(unavailable()),
    };
    let symbols: Vec<String> = match snapshot.get("symbols") {
        Some(Json::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(|text| text.to_string())
                    .ok_or_else(unavailable)
            })
            .collect::<EpisodeResult<Vec<_>>>()?,
        _ => return Err(unavailable()),
    };
    let mut prices: HashMap<String, Vec<Vec<Json>>> = HashMap::new();
    if let Some(Json::Object(entries)) = snapshot.get("prices") {
        for (symbol, rows) in entries {
            let rows = match rows {
                Json::Array(items) => items
                    .iter()
                    .map(|row| match row {
                        Json::Array(values) => Ok(values.clone()),
                        _ => Err(unavailable()),
                    })
                    .collect::<EpisodeResult<Vec<_>>>()?,
                _ => return Err(unavailable()),
            };
            prices.insert(symbol.clone(), rows);
        }
    } else {
        return Err(unavailable());
    }
    let mut metadata: HashMap<String, Json> = HashMap::new();
    if let Some(Json::Object(entries)) = snapshot.get("metadata") {
        for (symbol, value) in entries {
            metadata.insert(symbol.clone(), value.clone());
        }
    }
    let sources = match snapshot.get("sources") {
        Some(Json::Array(items)) => items.clone(),
        _ => return Err(unavailable()),
    };
    Ok(SnapshotView {
        dates,
        symbols,
        prices,
        metadata,
        sources,
    })
}

fn as_of(state: &Json) -> EpisodeResult<String> {
    let cursor = match state.get("cursor") {
        Some(Json::Int(digits)) => digits.parse::<usize>().map_err(|_| unavailable())?,
        _ => return Err(unavailable()),
    };
    if cursor > 0 {
        let dates = state
            .get("execution_dates")
            .and_then(Json::as_array)
            .ok_or_else(unavailable)?;
        return dates
            .get(cursor - 1)
            .and_then(Json::as_str)
            .map(|text| text.to_string())
            .ok_or_else(unavailable);
    }
    let dates = state
        .get("snapshot")
        .and_then(|snapshot| snapshot.get("dates"))
        .and_then(Json::as_array)
        .ok_or_else(unavailable)?;
    dates
        .get(65)
        .and_then(Json::as_str)
        .map(|text| text.to_string())
        .ok_or_else(unavailable)
}

fn day_index(view: &SnapshotView, day: &str) -> EpisodeResult<usize> {
    view.dates
        .iter()
        .position(|date| date == day)
        .ok_or_else(unavailable)
}

/// `_bars(state, day)`: per-symbol `[Open, High, Low, Close, Volume]` Decimals.
fn bars(view: &SnapshotView, day: &str) -> EpisodeResult<HashMap<String, [Dec; 5]>> {
    let index = day_index(view, day)?;
    let mut result = HashMap::new();
    for symbol in &view.symbols {
        let rows = view.prices.get(symbol).ok_or_else(unavailable)?;
        let row = rows.get(index).ok_or_else(unavailable)?;
        if row.len() < 5 {
            return Err(unavailable());
        }
        let mut values: [Dec; 5] = [
            Dec::zero(),
            Dec::zero(),
            Dec::zero(),
            Dec::zero(),
            Dec::zero(),
        ];
        for position in 0..5 {
            values[position] = dec_from_json(&row[position])?;
        }
        result.insert(symbol.clone(), values);
    }
    Ok(result)
}

fn account_positions(account: &Json) -> EpisodeResult<Vec<(String, Dec)>> {
    let entries = match account.get("positions") {
        Some(Json::Object(entries)) => entries,
        _ => return Err(unavailable()),
    };
    let mut out = Vec::with_capacity(entries.len());
    for (symbol, value) in entries {
        out.push((symbol.clone(), dec_from_json(value)?));
    }
    Ok(out)
}

fn account_dec(account: &Json, key: &str) -> EpisodeResult<Dec> {
    dec_from_json(account.get(key).ok_or_else(unavailable)?)
}

fn sum_dec<'a>(values: impl IntoIterator<Item = &'a Dec>) -> Dec {
    values
        .into_iter()
        .fold(Dec::zero(), |total, value| total.add(value, PREC))
}

/// Python 3.12 `sum()` uses Neumaier compensated summation for floats (bpo-100425);
/// `_metrics` computes the 20-day mean and variance through it.
fn sum_python_floats(values: impl IntoIterator<Item = f64>) -> f64 {
    let mut total = 0.0_f64;
    let mut compensation = 0.0_f64;
    for value in values {
        let next = total + value;
        if total.abs() >= value.abs() {
            compensation += (total - next) + value;
        } else {
            compensation += (value - next) + total;
        }
        total = next;
    }
    total + compensation
}

/// `_account_view(state, account, day)`.
fn account_view(
    state: &Json,
    view: &SnapshotView,
    account: &Json,
    day: &str,
) -> EpisodeResult<Json> {
    let bars = bars(view, day)?;
    let cash = account_dec(account, "cash")?;
    let positions = account_positions(account)?;
    let mut values: Vec<(String, Dec)> = Vec::with_capacity(positions.len());
    for (symbol, quantity) in &positions {
        let close = bars.get(symbol).ok_or_else(unavailable)?[3].clone();
        values.push((symbol.clone(), quantity.mul(&close, PREC)));
    }
    let value_sum = sum_dec(values.iter().map(|(_, value)| value));
    let equity = cash.add(&value_sum, PREC);
    let initial = dec_from_json(state.get("initial_cash").ok_or_else(unavailable)?)?;
    let net_value = div(&equity, &initial)?;
    let total_return = net_value.sub(&Dec::one(), PREC);
    let pnl = equity.sub(&initial, PREC);
    let exposure = div(&value_sum, &equity)?;
    let mut weights_entries = Vec::with_capacity(values.len());
    for (symbol, value) in &values {
        weights_entries.push((symbol.clone(), float_json(div(value, &equity)?.to_f64())));
    }
    let fees = account_dec(account, "fees")?;
    let max_drawdown = account_dec(account, "max_drawdown")?;
    let notional = account_dec(account, "notional")?;
    let turnover = div(&notional, &initial)?;
    let mut position_entries = Vec::with_capacity(positions.len());
    for (symbol, quantity) in &positions {
        position_entries.push((symbol.clone(), float_json(quantity.to_f64())));
    }
    Ok(object(vec![
        ("as_of", Json::Str(day.to_string())),
        ("cash", float_json(cash.to_f64())),
        ("positions", obj_owned(position_entries)),
        ("equity", float_json(equity.to_f64())),
        ("net_value", float_json(net_value.to_f64())),
        ("total_return", float_json(total_return.to_f64())),
        ("pnl", float_json(pnl.to_f64())),
        ("exposure", float_json(exposure.to_f64())),
        ("actual_weights", obj_owned(weights_entries)),
        ("fees", float_json(fees.to_f64())),
        ("max_drawdown", float_json(max_drawdown.to_f64())),
        ("turnover", float_json(turnover.to_f64())),
        (
            "turnover_definition",
            Json::Str("cumulative absolute traded notional / initial cash".to_string()),
        ),
    ]))
}

/// `_available(state, as_of=None)`: sources whose `available_at` is at or before the market
/// close (15:00 +08:00) of `as_of`.
fn available(view: &SnapshotView, day: &str) -> EpisodeResult<Vec<Json>> {
    let cutoff = day_start_plus_15(day).ok_or_else(unavailable)?;
    let mut result = Vec::new();
    for source in &view.sources {
        let available_at = source.get("available_at").cloned().unwrap_or(Json::Null);
        let stamp = evidence_timestamp(&available_at)?;
        if stamp <= cutoff {
            result.push(source.clone());
        }
    }
    Ok(result)
}

fn metrics(view: &SnapshotView, symbol: &str, day: &str) -> EpisodeResult<Json> {
    let index = day_index(view, day)?;
    let rows = view.prices.get(symbol).ok_or_else(unavailable)?;
    let rows = &rows[..=index];
    if rows.len() < 66 {
        return Err(unavailable());
    }
    let mut closes: Vec<Dec> = Vec::with_capacity(rows.len());
    for row in rows {
        closes.push(dec_from_json(row.get(3).ok_or_else(unavailable)?)?);
    }
    let one = Dec::one();
    let current = closes.last().ok_or_else(unavailable)?.clone();
    let mut entries: Vec<(String, Json)> = Vec::new();
    entries.push(("price".to_string(), float_json(current.to_f64())));
    for count in [1usize, 5, 20, 60] {
        let previous = &closes[closes.len() - count - 1];
        let value = div(&current, previous)?.sub(&one, PREC);
        entries.push((format!("return_{count}d"), float_json(value.to_f64())));
    }
    for count in [5usize, 20, 60] {
        let tail = &closes[closes.len() - count..];
        let total = sum_dec(tail.iter());
        let divisor = Dec::from_i128(count as i128);
        let ma = div(&total, &divisor)?;
        entries.push((format!("ma_{count}d"), float_json(ma.to_f64())));
    }
    let returns: Vec<f64> = (closes.len() - 20..closes.len())
        .map(|i| {
            let ratio = div(&closes[i], &closes[i - 1])?;
            Ok(ratio.sub(&one, PREC).to_f64())
        })
        .collect::<EpisodeResult<Vec<_>>>()?;
    let mean = sum_python_floats(returns.iter().copied()) / 20.0;
    let variance =
        sum_python_floats(returns.iter().map(|value| (value - mean) * (value - mean))) / 19.0;
    entries.push((
        "volatility_20d_annualized".to_string(),
        float_json(variance.sqrt() * 252.0_f64.sqrt()),
    ));
    let mut peak = closes[closes.len() - 20].clone();
    let mut drawdown = Dec::zero();
    for close in &closes[closes.len() - 20..] {
        if close.gt(&peak) {
            peak = close.clone();
        }
        let candidate = one.sub(&div(close, &peak)?, PREC);
        if candidate.gt(&drawdown) {
            drawdown = candidate;
        }
    }
    entries.push((
        "max_drawdown_20d".to_string(),
        float_json(drawdown.to_f64()),
    ));
    let previous_rows = &rows[rows.len() - 21..rows.len() - 1];
    let mut previous_volume_sum = Dec::zero();
    for row in previous_rows {
        let volume = dec_from_json(row.get(4).ok_or_else(unavailable)?)?;
        previous_volume_sum = previous_volume_sum.add(&volume, PREC);
    }
    let previous_volume = div(&previous_volume_sum, &Dec::from_i128(20))?;
    let current_volume = dec_from_json(
        rows.last()
            .ok_or_else(unavailable)?
            .get(4)
            .ok_or_else(unavailable)?,
    )?;
    entries.push((
        "volume_ratio_vs_previous_20d".to_string(),
        float_json(div(&current_volume, &previous_volume)?.to_f64()),
    ));
    let mut high = dec_from_json(rows[rows.len() - 20].get(1).ok_or_else(unavailable)?)?;
    for row in &rows[rows.len() - 20..] {
        let value = dec_from_json(row.get(1).ok_or_else(unavailable)?)?;
        if value.gt(&high) {
            high = value;
        }
    }
    entries.push((
        "distance_from_20d_high".to_string(),
        float_json(div(&current, &high)?.sub(&one, PREC).to_f64()),
    ));
    Ok(obj_owned(entries))
}

fn metric_names() -> [&'static str; 12] {
    [
        "price",
        "return_1d",
        "return_5d",
        "return_20d",
        "return_60d",
        "ma_5d",
        "ma_20d",
        "ma_60d",
        "volatility_20d_annualized",
        "max_drawdown_20d",
        "volume_ratio_vs_previous_20d",
        "distance_from_20d_high",
    ]
}

fn metric_refs_for(
    view: &SnapshotView,
    day: &str,
    symbol: Option<&str>,
) -> EpisodeResult<Vec<String>> {
    let symbols: Vec<String> = match symbol {
        Some(symbol) => vec![symbol.to_string()],
        None => view.symbols.clone(),
    };
    let mut ordered = Vec::new();
    for current in &symbols {
        for name in metric_names() {
            ordered.push(format!("metric:{current}:{day}:{name}"));
        }
    }
    for name in METRIC_PORTFOLIO_NAMES {
        ordered.push(format!("metric:portfolio:{day}:{name}"));
    }
    Ok(ordered)
}

fn sample_origin(state: &Json) -> String {
    let base = state
        .get("sample_origin")
        .and_then(Json::as_str)
        .unwrap_or("");
    if base == "synthetic_test" {
        return "synthetic_test".to_string();
    }
    let steps = state.get("steps").and_then(Json::as_array);
    let all_model = steps
        .map(|steps| {
            !steps.is_empty()
                && steps.iter().all(|row| {
                    row.get("generation")
                        .and_then(|generation| generation.get("model_run"))
                        .map(|value| value.as_bool() == Some(true))
                        .unwrap_or(false)
                })
        })
        .unwrap_or(false);
    if all_model {
        "model_run".to_string()
    } else {
        "historical_reconstruction".to_string()
    }
}

fn recent_step(row: &Json) -> EpisodeResult<Json> {
    let keys = [
        "step_id",
        "as_of",
        "execution_date",
        "decision",
        "portfolio_before",
        "portfolio_after",
        "fills",
        "generation",
    ];
    let mut entries = Vec::with_capacity(keys.len());
    for key in keys {
        entries.push((
            key.to_string(),
            row.get(key).cloned().ok_or_else(unavailable)?,
        ));
    }
    Ok(obj_owned(entries))
}

fn position_anchors(state: &Json, view: &SnapshotView, day: &str) -> EpisodeResult<Json> {
    let mut anchors: HashMap<String, Json> = HashMap::new();
    let steps = state
        .get("steps")
        .and_then(Json::as_array)
        .ok_or_else(unavailable)?;
    for row in steps {
        let execution_date = row
            .get("execution_date")
            .and_then(Json::as_str)
            .ok_or_else(unavailable)?;
        if execution_date > day {
            continue;
        }
        let before_positions = row
            .get("portfolio_before")
            .and_then(|value| value.get("positions"))
            .and_then(Json::as_object)
            .ok_or_else(unavailable)?;
        let after_positions = row
            .get("portfolio_after")
            .and_then(|value| value.get("positions"))
            .and_then(Json::as_object)
            .ok_or_else(unavailable)?;
        let decision = row.get("decision").ok_or_else(unavailable)?;
        let action = decision.get("action").and_then(Json::as_str).unwrap_or("");
        let decision_symbol = decision.get("symbol").and_then(Json::as_str).unwrap_or("");
        let fills = row.get("fills").and_then(Json::as_array).unwrap_or(&[]);
        for symbol in &view.symbols {
            let after = after_positions
                .iter()
                .find(|(name, _)| name == symbol)
                .map(|(_, value)| dec_from_json(value))
                .transpose()?
                .ok_or_else(unavailable)?;
            if after.is_zero() {
                anchors.remove(symbol);
                continue;
            }
            let before = before_positions
                .iter()
                .find(|(name, _)| name == symbol)
                .map(|(_, value)| dec_from_json(value))
                .transpose()?
                .ok_or_else(unavailable)?;
            let filled = fills.iter().any(|fill| {
                matches!(fill, Json::Object(_))
                    && fill.get("symbol").and_then(Json::as_str) == Some(symbol.as_str())
                    && fill.get("side").and_then(Json::as_str) == Some("buy")
                    && fill
                        .get("quantity")
                        .map(|value| {
                            dec_from_json(value)
                                .map(|quantity| quantity.is_zero())
                                .unwrap_or(true)
                        })
                        .map(|zero| !zero)
                        .unwrap_or(false)
            });
            if before.is_zero() && action == "buy" && decision_symbol == symbol.as_str() && filled {
                anchors.insert(symbol.clone(), recent_step(row)?);
            }
        }
    }
    let account_positions = account_positions(state.get("account").ok_or_else(unavailable)?)?;
    let mut entries = Vec::new();
    for symbol in &view.symbols {
        let quantity = account_positions
            .iter()
            .find(|(name, _)| name == symbol)
            .map(|(_, value)| value)
            .ok_or_else(unavailable)?;
        if !quantity.is_zero() {
            if let Some(anchor) = anchors.get(symbol) {
                entries.push((symbol.clone(), anchor.clone()));
            }
        }
    }
    Ok(obj_owned(entries))
}

fn limitations_json() -> Json {
    Json::Array(
        LIMITATIONS
            .iter()
            .map(|text| Json::Str(text.to_string()))
            .collect(),
    )
}

fn observe(state: &Json) -> EpisodeResult<Json> {
    let view = snapshot_view(state)?;
    let day = as_of(state)?;
    let execution_dates = state
        .get("execution_dates")
        .and_then(Json::as_array)
        .ok_or_else(unavailable)?;
    let cursor = match state.get("cursor") {
        Some(Json::Int(digits)) => digits.parse::<usize>().map_err(|_| unavailable())?,
        _ => return Err(unavailable()),
    };
    let completed = cursor == execution_dates.len();
    let account = state.get("account").ok_or_else(unavailable)?;
    let steps = state.get("steps").and_then(Json::as_array).unwrap_or(&[]);
    let last_decision = match steps.last() {
        Some(row) => recent_step(row)?,
        None => Json::Null,
    };
    let start = steps.len().saturating_sub(3);
    let mut last_steps = Vec::new();
    for row in &steps[start..] {
        last_steps.push(recent_step(row)?);
    }
    let anchors = position_anchors(state, &view, &day)?;
    let account_view_value = account_view(state, &view, account, &day)?;
    let positions = account_positions(account)?;
    let lifecycle_open = positions.iter().any(|(_, quantity)| !quantity.is_zero());
    let opportunity = match state.get("opportunity") {
        Some(value) => value.clone(),
        None => default_opportunity(),
    };
    let all_portfolio_refs: Vec<Json> = metric_refs_for(&view, &day, None)?
        .into_iter()
        .filter(|reference| reference.starts_with("metric:portfolio:"))
        .map(Json::Str)
        .collect();
    let next_session_date = if completed {
        Json::Null
    } else {
        execution_dates
            .get(cursor)
            .cloned()
            .ok_or_else(unavailable)?
    };
    Ok(object(vec![
        (
            "episode_id",
            state.get("episode_id").cloned().ok_or_else(unavailable)?,
        ),
        (
            "status",
            Json::Str(if completed { "completed" } else { "active" }.to_string()),
        ),
        ("as_of", Json::Str(day)),
        (
            "snapshot_id",
            state.get("snapshot_id").cloned().ok_or_else(unavailable)?,
        ),
        (
            "symbols",
            Json::Array(
                view.symbols
                    .iter()
                    .map(|symbol| Json::Str(symbol.clone()))
                    .collect(),
            ),
        ),
        ("sample_origin", Json::Str(sample_origin(state))),
        ("price_basis", Json::Str("hfq".to_string())),
        ("fee_bps", Json::int(FEE_BPS)),
        ("opportunity", opportunity),
        ("steps_completed", Json::int(cursor as i64)),
        ("account", account_view_value),
        ("metric_refs", Json::Array(all_portfolio_refs)),
        ("last_decision", last_decision),
        ("last_steps", Json::Array(last_steps)),
        ("position_anchors", anchors),
        ("next_session_date", next_session_date),
        ("lifecycle_open", Json::Bool(lifecycle_open)),
        ("limitations", limitations_json()),
    ]))
}

/// `observe_episode(home, episode_id)`.
pub fn observe_episode(home: &Path, episode_id: &str) -> EpisodeResult<Json> {
    let path = episode_path(home, episode_id)?;
    let state = load_state(&path)?;
    observe(&state)
}

/// `set_episode_opportunity(home, episode_id, opportunity)`.
pub fn set_episode_opportunity(
    home: &Path,
    episode_id: &str,
    opportunity: &Json,
) -> EpisodeResult<Json> {
    let checked = opportunity_value(Some(opportunity))?;
    with_episode_lock(home, episode_id, |path| {
        let mut state = load_state(path)?;
        let cursor = match state.get("cursor") {
            Some(Json::Int(digits)) => digits.parse::<usize>().map_err(|_| unavailable())?,
            _ => return Err(unavailable()),
        };
        if cursor > 0 {
            return Err(EpisodeError::value(
                "Opportunity must be set before the first decision",
            ));
        }
        let locked = state.get("opportunity_locked").map(truthy).unwrap_or(false);
        if locked {
            let existing = state.get("opportunity").unwrap_or(&Json::Null);
            if !py_eq(existing, &checked) {
                return Err(EpisodeError::value("Episode opportunity is immutable"));
            }
        }
        set_key(&mut state, "opportunity", checked.clone());
        set_key(&mut state, "opportunity_locked", Json::Bool(true));
        persist_state(path, &state)?;
        Ok(Json::Null)
    })?;
    Ok(object(vec![
        ("episode_id", Json::Str(episode_id.to_string())),
        ("opportunity", checked.clone()),
        ("opportunity_hash", Json::Str(digest(&checked)?)),
    ]))
}

/// `analyze_episode(home, episode_id, symbol, lookback=60)`.
pub fn analyze_episode(
    home: &Path,
    episode_id: &str,
    symbol: &str,
    lookback: i64,
) -> EpisodeResult<Json> {
    let path = episode_path(home, episode_id)?;
    let state = load_state(&path)?;
    let view = snapshot_view(&state)?;
    if !view.symbols.contains(&symbol.to_string()) {
        return Err(EpisodeError::value(
            "Symbol is outside the explicit episode universe",
        ));
    }
    if !(1..=120).contains(&lookback) {
        return Err(EpisodeError::value("lookback must be 1..120"));
    }
    let day = as_of(&state)?;
    let index = day_index(&view, &day)?;
    let start = index.saturating_sub(lookback as usize - 1);
    let rows = view.prices.get(symbol).ok_or_else(unavailable)?;
    let mut bars_json = Vec::new();
    for position in start..=index {
        let row = rows.get(position).ok_or_else(unavailable)?;
        let mut entries = vec![("date".to_string(), Json::Str(view.dates[position].clone()))];
        for (column, value) in COLUMNS.iter().zip(row.iter()) {
            entries.push((column.to_string(), value.clone()));
        }
        bars_json.push(obj_owned(entries));
    }
    let metrics_value = metrics(&view, symbol, &day)?;
    let refs = metric_refs_for(&view, &day, Some(symbol))?;
    let source = view.metadata.get(symbol).cloned().ok_or_else(unavailable)?;
    let account = account_view(
        &state,
        &view,
        state.get("account").ok_or_else(unavailable)?,
        &day,
    )?;
    Ok(object(vec![
        ("episode_id", Json::Str(episode_id.to_string())),
        ("as_of", Json::Str(day)),
        ("symbol", Json::Str(symbol.to_string())),
        ("price_basis", Json::Str("hfq".to_string())),
        ("source", source),
        ("metrics", metrics_value),
        (
            "metric_refs",
            Json::Array(refs.into_iter().map(Json::Str).collect()),
        ),
        ("bars", Json::Array(bars_json)),
        ("account", account),
        ("limitations", limitations_json()),
    ]))
}

/// Python 3.12 `str.casefold()`: full per-codepoint case-folding table generated from
/// CPython 3.12.10 (see `casefold_table.rs`); no context-dependent or Rust-version-specific
/// lowercase behaviour is used.
pub fn casefold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let codepoint = ch as u32;
        match crate::casefold_table::CASEFOLD.binary_search_by_key(&codepoint, |(key, _)| *key) {
            Ok(index) => out.push_str(crate::casefold_table::CASEFOLD[index].1),
            Err(_) => out.push(ch),
        }
    }
    out
}

/// `search_episode_evidence(home, episode_id, query="", limit=3)`.
pub fn search_episode_evidence(
    home: &Path,
    episode_id: &str,
    query: &str,
    limit: i64,
) -> EpisodeResult<Json> {
    let path = episode_path(home, episode_id)?;
    let state = load_state(&path)?;
    if query.chars().count() > 500 || !(1..=10).contains(&limit) {
        return Err(EpisodeError::value("Require bounded query and limit 1..10"));
    }
    let view = snapshot_view(&state)?;
    let day = as_of(&state)?;
    let mut visible = available(&view, &day)?;
    let folded = casefold(query);
    // Python `str.split()` splits on `str.isspace()` (including U+001C..U+001F), not just
    // Rust's Unicode White_Space.
    let mut tokens: Vec<&str> = Vec::new();
    let mut token_start: Option<usize> = None;
    for (index, ch) in folded.char_indices() {
        if py_isspace(ch) {
            if let Some(start) = token_start.take() {
                tokens.push(&folded[start..index]);
            }
        } else if token_start.is_none() {
            token_start = Some(index);
        }
    }
    if let Some(start) = token_start {
        tokens.push(&folded[start..]);
    }
    if !tokens.is_empty() {
        visible.retain(|row| {
            let text = casefold(&dumps_default(row).unwrap_or_default());
            tokens.iter().any(|token| text.contains(token))
        });
    }
    visible.sort_by(|left, right| {
        let left_time = left
            .get("available_at")
            .map(evidence_timestamp)
            .and_then(|result| result.ok())
            .unwrap_or(Stamp { micros: i128::MIN });
        let right_time = right
            .get("available_at")
            .map(evidence_timestamp)
            .and_then(|result| result.ok())
            .unwrap_or(Stamp { micros: i128::MIN });
        let left_id = left.get("source_id").and_then(Json::as_str).unwrap_or("");
        let right_id = right.get("source_id").and_then(Json::as_str).unwrap_or("");
        right_time
            .cmp(&left_time)
            .then_with(|| right_id.cmp(left_id))
    });
    let selected: Vec<Json> = visible.into_iter().take(limit as usize).collect();
    let source_ids: Vec<Json> = selected
        .iter()
        .map(|row| {
            row.get("source_id")
                .cloned()
                .unwrap_or(Json::Str(String::new()))
        })
        .collect();
    Ok(object(vec![
        ("episode_id", Json::Str(episode_id.to_string())),
        ("as_of", Json::Str(day)),
        ("query", Json::Str(query.to_string())),
        ("sources", Json::Array(selected.clone())),
        ("items", Json::Array(selected)),
        ("source_ids", Json::Array(source_ids)),
        (
            "scope",
            Json::Str(
                "frozen evidence archive available by this market close; not a live web search"
                    .to_string(),
            ),
        ),
    ]))
}

/// `_validate_decision(state, decision)`: the episode-level ledger/semantics check.
fn validate_episode_decision(state: &Json, decision: &Json) -> EpisodeResult<Json> {
    if !matches!(decision, Json::Object(_)) {
        return Err(EpisodeError::value("Decision must be an object"));
    }
    match dumps_default(decision) {
        Ok(text) if text.len() <= 30_000 => {}
        _ => {
            return Err(EpisodeError::value(
                "Decision must be finite JSON within 30000 bytes",
            ))
        }
    }
    let mut result = decision.clone();
    let view = snapshot_view(state)?;
    let action_value = result.get("action").cloned().unwrap_or(Json::Null);
    let symbol_value = result.get("symbol").cloned().unwrap_or(Json::Null);
    let action = match &action_value {
        Json::Str(text) if ACTIONS.contains(&text.as_str()) => text.clone(),
        _ => return Err(EpisodeError::value("Unsupported episode action")),
    };
    let symbol: Option<String> = match &symbol_value {
        Json::Null => None,
        Json::Str(text) if view.symbols.contains(text) => Some(text.clone()),
        _ => {
            return Err(EpisodeError::value(
                "Symbol is outside the explicit episode universe",
            ))
        }
    };
    match result.get("reasoning_summary") {
        Some(Json::Str(text)) => {
            let trimmed = py_strip(text);
            if trimmed.is_empty() || trimmed.chars().count() > 3000 {
                return Err(EpisodeError::value(
                    "A bounded decision rationale is required",
                ));
            }
        }
        _ => {
            return Err(EpisodeError::value(
                "A bounded decision rationale is required",
            ))
        }
    }
    match result.get("hypothesis") {
        Some(Json::Str(text)) if text.chars().count() <= 1000 => {}
        _ => return Err(EpisodeError::value("A bounded hypothesis is required")),
    }
    let alternatives = match result.get("alternatives") {
        Some(Json::Array(items)) if (3..=6).contains(&items.len()) => items.clone(),
        _ => {
            return Err(EpisodeError::value(
                "Require 3..6 alternatives with actions and reasons",
            ))
        }
    };
    for alternative in &alternatives {
        let ok = matches!(alternative, Json::Object(_))
            && alternative
                .get("action")
                .map(|value| matches!(value, Json::Str(text) if ACTIONS.contains(&text.as_str())))
                .unwrap_or(false)
            && matches!(alternative.get("reason"), Some(Json::Str(text)) if (1..=1500).contains(&text.chars().count()));
        if !ok {
            return Err(EpisodeError::value(
                "Require 3..6 alternatives with actions and reasons",
            ));
        }
    }
    for name in ["risk_plan", "management"] {
        if !matches!(result.get(name), Some(Json::Object(_))) {
            return Err(EpisodeError::value(format!("{name} must be an object")));
        }
    }
    let risk_plan = result.get("risk_plan").unwrap();
    if let Some(value) = risk_plan.get("max_loss_pct") {
        let parsed = dec_from_json(value)?;
        if !(parsed.ge(&Dec::zero()) && parsed.le(&Dec::from_i128(100))) {
            return Err(EpisodeError::value(
                "max_loss_pct must be a percentage in 0..100",
            ));
        }
    }
    match result.get("uncertainties") {
        Some(Json::Array(items))
            if items.len() <= 20
                && items.iter().all(
                    |item| matches!(item, Json::Str(text) if text.chars().count() <= 1000),
                ) => {}
        _ => {
            return Err(EpisodeError::value(
                "uncertainties must be a bounded string list",
            ))
        }
    }
    let day = as_of(state)?;
    let available_sources = available(&view, &day)?;
    let valid_evidence: HashSet<String> = available_sources
        .iter()
        .filter_map(|row| {
            row.get("source_id")
                .and_then(Json::as_str)
                .map(|text| text.to_string())
        })
        .collect();
    let valid_metrics: HashSet<String> = metric_refs_for(&view, &day, None)?.into_iter().collect();
    for (key, valid, maximum) in [
        ("evidence_ids", &valid_evidence, 10usize),
        ("metric_refs", &valid_metrics, 20usize),
    ] {
        let values = match result.get(key) {
            Some(Json::Array(items)) => items.clone(),
            _ => {
                return Err(EpisodeError::value(format!(
                    "{key} must reference currently available inputs"
                )))
            }
        };
        if values.len() > maximum {
            return Err(EpisodeError::value(format!(
                "{key} must reference currently available inputs"
            )));
        }
        let mut seen: HashSet<String> = HashSet::new();
        for value in &values {
            let text = match value {
                Json::Str(text) if valid.contains(text) => text,
                _ => {
                    return Err(EpisodeError::value(format!(
                        "{key} must reference currently available inputs"
                    )))
                }
            };
            if !seen.insert(text.clone()) {
                return Err(EpisodeError::value(format!(
                    "{key} must reference currently available inputs"
                )));
            }
        }
    }
    if matches!(action.as_str(), "hold" | "wait") {
        if !matches!(result.get("target_weight"), None | Some(Json::Null)) {
            return Err(EpisodeError::value("hold/wait must use target_weight=null"));
        }
        return Ok(result);
    }
    let Some(symbol) = symbol else {
        return Err(EpisodeError::value("A trade requires a symbol"));
    };
    let weight = dec_from_json(result.get("target_weight").unwrap_or(&Json::Null))?;
    if !(weight.ge(&Dec::zero()) && weight.le(&Dec::parse("0.6").ok().flatten().expect("constant")))
    {
        return Err(EpisodeError::value("target_weight must be in 0..0.6"));
    }
    let account = state.get("account").ok_or_else(unavailable)?;
    let positions = account_positions(account)?;
    let quantity = positions
        .iter()
        .find(|(name, _)| name == &symbol)
        .map(|(_, value)| value.clone())
        .ok_or_else(unavailable)?;
    let current_bars = bars(&view, &day)?;
    let cash = account_dec(account, "cash")?;
    let mut value_sum = Dec::zero();
    for (name, held) in &positions {
        let close = current_bars.get(name).ok_or_else(unavailable)?[3].clone();
        value_sum = value_sum.add(&held.mul(&close, PREC), PREC);
    }
    let equity = cash.add(&value_sum, PREC);
    let close = current_bars.get(&symbol).ok_or_else(unavailable)?[3].clone();
    let actual = div(&quantity.mul(&close, PREC), &equity)?;
    let has_position = !quantity.is_zero();
    match action.as_str() {
        "buy" if has_position || weight.le(&Dec::zero()) => {
            return Err(EpisodeError::value(
                "buy requires no position and a positive target",
            ))
        }
        "increase" if !has_position || weight.le(&actual) => {
            return Err(EpisodeError::value(
                "increase requires a position and a higher target weight",
            ))
        }
        "reduce" if !has_position || weight.ge(&actual) => {
            return Err(EpisodeError::value(
                "reduce requires a position and a lower target weight",
            ))
        }
        "sell" if !has_position || !weight.is_zero() => {
            return Err(EpisodeError::value(
                "sell requires a position and target_weight=0",
            ))
        }
        _ => {}
    }
    set_key(&mut result, "target_weight", Json::Float(weight.to_f64()));
    Ok(result)
}

/// `_execute(account, previous, opening, targets)`.
fn execute(
    account: &mut Json,
    _view: &SnapshotView,
    previous: &HashMap<String, [Dec; 5]>,
    opening: &HashMap<String, [Dec; 5]>,
    targets: &[(String, Dec)],
) -> EpisodeResult<Json> {
    let fee = fee_decimal();
    let one_plus_fee = Dec::one().add(&fee, PREC);
    let mut cash = account_dec(account, "cash")?;
    let old_fees = account_dec(account, "fees")?;
    let old_notional = account_dec(account, "notional")?;
    let mut positions = account_positions(account)?;
    let mut equity = cash.clone();
    for (symbol, quantity) in &positions {
        let close = previous.get(symbol).ok_or_else(unavailable)?[3].clone();
        equity = equity.add(&quantity.mul(&close, PREC), PREC);
    }
    let mut desired: Vec<(String, Dec)> = positions.clone();
    for (symbol, weight) in targets {
        let close = previous.get(symbol).ok_or_else(unavailable)?[3].clone();
        let raw = div(&weight.mul(&equity, PREC), &close)?;
        let quantity = quantize_down(&raw)?;
        if let Some((_, slot)) = desired.iter_mut().find(|(name, _)| name == symbol) {
            *slot = quantity;
        } else {
            desired.push((symbol.clone(), quantity));
        }
    }
    let mut fills: Vec<Json> = Vec::new();
    let mut fees = Dec::zero();
    let mut notional = Dec::zero();
    let zero = Dec::zero();
    for side in ["sell", "buy"] {
        for index in 0..positions.len() {
            let symbol = positions[index].0.clone();
            let delta = desired[index].1.sub(&positions[index].1, PREC);
            if (side == "sell" && delta.ge(&zero)) || (side == "buy" && delta.le(&zero)) {
                continue;
            }
            let price = opening.get(&symbol).ok_or_else(unavailable)?[0].clone();
            let raw_quantity = if side == "sell" {
                delta.negated()
            } else {
                let cash_limit = div(&div(&cash, &price)?, &one_plus_fee)?;
                if cash_limit.lt(&delta) {
                    cash_limit
                } else {
                    delta.clone()
                }
            };
            let quantity = quantize_down(&raw_quantity)?;
            if quantity.le(&zero) {
                continue;
            }
            let amount = quantity.mul(&price, PREC);
            let fill_fee = amount.mul(&fee, PREC);
            if side == "sell" {
                positions[index].1 = positions[index].1.add(&quantity.negated(), PREC);
                cash = cash.add(&amount.sub(&fill_fee, PREC), PREC);
            } else {
                positions[index].1 = positions[index].1.add(&quantity, PREC);
                cash = cash.add(&amount.negated().sub(&fill_fee, PREC), PREC);
            }
            fees = fees.add(&fill_fee, PREC);
            notional = notional.add(&amount, PREC);
            fills.push(object(vec![
                ("symbol", Json::Str(symbol)),
                ("side", Json::Str(side.to_string())),
                ("quantity", float_json(quantity.to_f64())),
                ("price", float_json(price.to_f64())),
                ("notional", float_json(amount.to_f64())),
                ("fees", float_json(fill_fee.to_f64())),
                ("price_basis", Json::Str("hfq".to_string())),
            ]));
        }
    }
    if cash.lt(&zero) || positions.iter().any(|(_, quantity)| quantity.lt(&zero)) {
        return Err(EpisodeError::arithmetic(
            "Episode account constraint violated",
        ));
    }
    let mut position_entries = Vec::with_capacity(positions.len());
    for (symbol, quantity) in &positions {
        position_entries.push((symbol.clone(), Json::Str(quantity.to_py_string())));
    }
    set_key(account, "cash", Json::Str(cash.to_py_string()));
    set_key(account, "positions", obj_owned(position_entries));
    set_key(
        account,
        "fees",
        Json::Str(old_fees.add(&fees, PREC).to_py_string()),
    );
    set_key(
        account,
        "notional",
        Json::Str(old_notional.add(&notional, PREC).to_py_string()),
    );
    let mut target_entries = Vec::with_capacity(desired.len());
    for (symbol, quantity) in &desired {
        target_entries.push((symbol.clone(), float_json(quantity.to_f64())));
    }
    let partial = positions
        .iter()
        .zip(desired.iter())
        .any(|((_, actual), (_, target))| !actual.eq_value(target));
    Ok(object(vec![
        ("fills", Json::Array(fills)),
        ("fees", float_json(fees.to_f64())),
        ("target_quantities", obj_owned(target_entries)),
        ("partial_or_unfilled", Json::Bool(partial)),
    ]))
}

/// `_mark(account, bars)`.
fn mark(account: &mut Json, view: &SnapshotView, day: &str) -> EpisodeResult<()> {
    let current_bars = bars(view, day)?;
    let mut cash = account_dec(account, "cash")?;
    let positions = account_positions(account)?;
    for (symbol, quantity) in &positions {
        let close = current_bars.get(symbol).ok_or_else(unavailable)?[3].clone();
        cash = cash.add(&quantity.mul(&close, PREC), PREC);
    }
    let equity = cash;
    let old_peak = account_dec(account, "peak_equity")?;
    let peak = if equity.gt(&old_peak) {
        equity.clone()
    } else {
        old_peak
    };
    let old_drawdown = account_dec(account, "max_drawdown")?;
    let candidate = Dec::one().sub(&div(&equity, &peak)?, PREC);
    let drawdown = if candidate.gt(&old_drawdown) {
        candidate
    } else {
        old_drawdown
    };
    set_key(account, "peak_equity", Json::Str(peak.to_py_string()));
    set_key(account, "max_drawdown", Json::Str(drawdown.to_py_string()));
    Ok(())
}

fn audit_value(value: Option<&Json>) -> EpisodeResult<Json> {
    let value = match value {
        None | Some(Json::Null) => return Ok(Json::Object(Vec::new())),
        Some(value) => value,
    };
    if !matches!(value, Json::Object(_)) {
        return Err(EpisodeError::value(
            "Trusted audit context must be an object",
        ));
    }
    match dumps_default(value) {
        Ok(text) if text.len() <= 1_000_000 => Ok(value.clone()),
        _ => Err(EpisodeError::value(
            "Trusted audit context exceeds JSON bounds",
        )),
    }
}

fn metric_values(view: &SnapshotView, day: &str, portfolio: &Json) -> EpisodeResult<Json> {
    let mut entries: Vec<(String, Json)> = Vec::new();
    for symbol in &view.symbols {
        let values = metrics(view, symbol, day)?;
        if let Json::Object(metrics_entries) = values {
            for (name, value) in metrics_entries {
                let unit = if name == "price" || name.starts_with("ma_") {
                    "hfq_price_units"
                } else {
                    "ratio"
                };
                entries.push((
                    format!("metric:{symbol}:{day}:{name}"),
                    object(vec![
                        ("value", value),
                        ("as_of", Json::Str(day.to_string())),
                        ("unit", Json::Str(unit.to_string())),
                    ]),
                ));
            }
        }
    }
    for name in METRIC_PORTFOLIO_NAMES {
        let value = portfolio.get(name).cloned().unwrap_or(Json::Null);
        let unit = if matches!(name, "equity" | "pnl" | "fees") {
            "research_cash"
        } else {
            "ratio"
        };
        entries.push((
            format!("metric:portfolio:{day}:{name}"),
            object(vec![
                ("value", value),
                ("as_of", Json::Str(day.to_string())),
                ("unit", Json::Str(unit.to_string())),
            ]),
        ));
    }
    Ok(obj_owned(entries))
}

/// Options for `decide_episode`.
#[derive(Clone, Debug, Default)]
pub struct DecideOptions<'a> {
    /// Frozen observation the decision was made from; mismatches are audited as stale.
    pub expected_as_of: Option<&'a str>,
    /// Trusted generation metadata; `tool_log` is moved from it into the step.
    pub audit_context: Option<&'a Json>,
}

/// `decide_episode(home, episode_id, decision, *, expected_as_of=None, audit_context=None)`.
pub fn decide_episode(
    home: &Path,
    episode_id: &str,
    decision: &Json,
    options: &DecideOptions<'_>,
) -> EpisodeResult<Json> {
    let mut audit = audit_value(options.audit_context)?;
    let (final_state, row) = with_episode_lock(home, episode_id, |path| {
        let mut state = load_state(path)?;
        let attempts_len = state
            .get("attempts")
            .and_then(Json::as_array)
            .map(|items| items.len())
            .unwrap_or(0);
        if attempts_len >= 2500 {
            return Err(EpisodeError::value("Episode attempt limit reached"));
        }
        let current_as_of = as_of(&state)?;
        if let Some(expected) = options.expected_as_of {
            if expected != current_as_of {
                let run_id = audit
                    .get("run_id")
                    .map(py_str)
                    .unwrap_or_else(|| "".to_string());
                let run_id: String = run_id.chars().take(100).collect();
                let expected_text: String = expected.chars().take(80).collect();
                let attempt = object(vec![
                    ("status", Json::Str("rejected_stale".to_string())),
                    ("expected_as_of", Json::Str(expected_text)),
                    ("run_id", Json::Str(run_id)),
                ]);
                if let Some(items) = array_mut(&mut state, "attempts") {
                    items.push(attempt);
                }
                persist_state(path, &state)?;
                return Err(EpisodeError::value(
                    "Stale episode observation; no action executed or later prices returned",
                ));
            }
        }
        let cursor = match state.get("cursor") {
            Some(Json::Int(digits)) => digits.parse::<usize>().map_err(|_| unavailable())?,
            _ => return Err(unavailable()),
        };
        let execution_dates = state
            .get("execution_dates")
            .and_then(Json::as_array)
            .ok_or_else(unavailable)?;
        if cursor >= execution_dates.len() {
            return Err(EpisodeError::value("Episode is completed"));
        }
        let chosen = validate_episode_decision(&state, decision)?;
        let view = snapshot_view(&state)?;
        let day = as_of(&state)?;
        let execution = execution_dates
            .get(cursor)
            .and_then(Json::as_str)
            .ok_or_else(unavailable)?
            .to_string();
        let before = account_view(
            &state,
            &view,
            state.get("account").ok_or_else(unavailable)?,
            &day,
        )?;
        let action = chosen.get("action").and_then(Json::as_str).unwrap_or("");
        let targets: Vec<(String, Dec)> = if matches!(action, "hold" | "wait") {
            Vec::new()
        } else {
            let symbol = chosen
                .get("symbol")
                .and_then(Json::as_str)
                .ok_or_else(unavailable)?
                .to_string();
            let weight = dec_from_json(chosen.get("target_weight").unwrap_or(&Json::Null))?;
            vec![(symbol, weight)]
        };
        let previous = bars(&view, &day)?;
        let opening = bars(&view, &execution)?;
        let mut account = state.get("account").cloned().ok_or_else(unavailable)?;
        let execution_result = execute(&mut account, &view, &previous, &opening, &targets)?;
        mark(&mut account, &view, &execution)?;
        set_key(&mut state, "account", account);
        let after = account_view(
            &state,
            &view,
            state.get("account").ok_or_else(unavailable)?,
            &execution,
        )?;
        let available_sources = available(&view, &day)?;
        let evidence_ids = chosen
            .get("evidence_ids")
            .and_then(Json::as_array)
            .map(|items| items.to_vec())
            .unwrap_or_default();
        let mut evidence_rows = Vec::new();
        for identifier in &evidence_ids {
            let Some(id) = identifier.as_str() else {
                return Err(EpisodeError::value(
                    "evidence_ids must reference currently available inputs",
                ));
            };
            let row = available_sources
                .iter()
                .find(|source| source.get("source_id").and_then(Json::as_str) == Some(id))
                .ok_or_else(|| {
                    EpisodeError::value("evidence_ids must reference currently available inputs")
                })?;
            evidence_rows.push(row.clone());
        }
        let metric_data = metric_values(&view, &day, &before)?;
        let tool_log = pop_key(&mut audit, "tool_log", Json::Array(Vec::new()));
        let tool_log_list = match tool_log {
            Json::Array(items) => items,
            _ => return Err(EpisodeError::value("tool_log must be a list")),
        };
        let audit_attached = !tool_log_list.is_empty();
        let step_id = next_uuid_hex();
        let metric_refs = chosen
            .get("metric_refs")
            .cloned()
            .unwrap_or_else(|| Json::Array(Vec::new()));
        let row = object(vec![
            ("step_id", Json::Str(step_id.clone())),
            ("as_of", Json::Str(day.clone())),
            ("execution_date", Json::Str(execution.clone())),
            ("advanced", Json::Bool(true)),
            ("decision", chosen),
            ("portfolio_before", before),
            ("portfolio_after", after),
            (
                "fills",
                execution_result
                    .get("fills")
                    .cloned()
                    .unwrap_or_else(|| Json::Array(Vec::new())),
            ),
            (
                "fees",
                execution_result.get("fees").cloned().unwrap_or(Json::Null),
            ),
            ("execution", execution_result),
            ("tools", Json::Array(tool_log_list.clone())),
            ("evidence", Json::Array(evidence_rows)),
            ("metrics", metric_data),
            ("metric_refs", metric_refs),
            ("generation", audit),
            (
                "snapshot_id",
                state.get("snapshot_id").cloned().ok_or_else(unavailable)?,
            ),
            ("engine_version", Json::int(VERSION)),
            ("audit_attached", Json::Bool(audit_attached)),
        ]);
        if let Some(items) = array_mut(&mut state, "steps") {
            items.push(row.clone());
        }
        if let Some(items) = array_mut(&mut state, "attempts") {
            items.push(object(vec![
                ("status", Json::Str("executed".to_string())),
                ("step_id", Json::Str(step_id)),
                ("as_of", Json::Str(day)),
            ]));
        }
        set_key(&mut state, "cursor", Json::int((cursor + 1) as i64));
        persist_state(path, &state)?;
        Ok((state, row))
    })?;
    let mut result = observe(&final_state)?;
    set_key(&mut result, "step", row.clone());
    set_key(&mut result, "last_step", row);
    set_key(&mut result, "advanced", Json::Bool(true));
    Ok(result)
}

/// `attach_episode_audit(home, episode_id, step_id, tool_log)`.
pub fn attach_episode_audit(
    home: &Path,
    episode_id: &str,
    step_id: &str,
    tool_log: &Json,
) -> EpisodeResult<Json> {
    let holder = object(vec![("tool_log", tool_log.clone())]);
    let mut checked_json = audit_value(Some(&holder))?;
    let checked = pop_key(&mut checked_json, "tool_log", Json::Array(Vec::new()));
    let checked_list = match &checked {
        Json::Array(items) if items.len() <= 100 => items.clone(),
        _ => return Err(EpisodeError::value("tool_log must be a bounded list")),
    };
    with_episode_lock(home, episode_id, |path| {
        let mut state = load_state(path)?;
        let steps = array_mut(&mut state, "steps").ok_or_else(unavailable)?;
        let row = steps
            .iter_mut()
            .find(|row| row.get("step_id").and_then(Json::as_str) == Some(step_id))
            .ok_or_else(|| EpisodeError::value("Unknown episode step"))?;
        let attached = row.get("audit_attached").map(truthy).unwrap_or(false);
        if attached {
            let existing = row.get("tools").unwrap_or(&Json::Null);
            if !py_eq(existing, &checked) {
                return Err(EpisodeError::value("Episode tool audit is immutable"));
            }
        } else {
            set_key(row, "tools", checked.clone());
            set_key(row, "audit_attached", Json::Bool(true));
            persist_state(path, &state)?;
        }
        Ok(Json::Null)
    })?;
    Ok(object(vec![
        ("episode_id", Json::Str(episode_id.to_string())),
        ("step_id", Json::Str(step_id.to_string())),
        ("audit_hash", Json::Str(digest(&checked)?)),
        ("tool_count", Json::int(checked_list.len() as i64)),
    ]))
}

fn baseline_weights(
    view: &SnapshotView,
    kind: &str,
    step: usize,
    day: &str,
    previous_day: &str,
    index: usize,
) -> EpisodeResult<Vec<(String, Dec)>> {
    let symbols = &view.symbols;
    let mut targets: Vec<(String, Dec)> = Vec::new();
    match kind {
        "buy_hold_50pct" if step == 0 => {
            targets.push((
                symbols[0].clone(),
                Dec::parse("0.5").ok().flatten().expect("constant"),
            ));
        }
        "delayed_3_sessions_50pct" if step == 3 => {
            targets.push((
                symbols[0].clone(),
                Dec::parse("0.5").ok().flatten().expect("constant"),
            ));
        }
        "fixed_momentum_60_2_weekly" => {
            let previous_week =
                iso_year_week(parse_py_date(previous_day).map_err(|_| unavailable())?);
            let current_week = iso_year_week(parse_py_date(day).map_err(|_| unavailable())?);
            if previous_week != current_week {
                let one = Dec::one();
                let mut pairs = Vec::with_capacity(symbols.len());
                for symbol in symbols {
                    let rows = view.prices.get(symbol).ok_or_else(unavailable)?;
                    let recent = dec_from_json(
                        rows.get(index - 1)
                            .and_then(|row| row.get(3))
                            .ok_or_else(unavailable)?,
                    )?;
                    let base = dec_from_json(
                        rows.get(index - 61)
                            .and_then(|row| row.get(3))
                            .ok_or_else(unavailable)?,
                    )?;
                    let momentum = div(&recent, &base)?.sub(&one, PREC).to_f64();
                    pairs.push((symbol.clone(), momentum));
                }
                let series = MomentumSeries::from_pairs(pairs);
                let ranked =
                    rank_momentum(&series, &PyValue::int(2)).map_err(EpisodeError::from)?;
                for (symbol, weight) in ranked.weights {
                    let weight = Dec::from_f64(weight).ok_or_else(unavailable)?;
                    targets.push((symbol, weight));
                }
            }
        }
        _ => {}
    }
    Ok(targets)
}

fn baseline(state: &Json, view: &SnapshotView, kind: &str) -> EpisodeResult<Json> {
    let symbols = view.symbols.clone();
    let initial_cash = dec_from_json(state.get("initial_cash").ok_or_else(unavailable)?)?;
    let mut account = new_account(&initial_cash, &symbols);
    let execution_dates: Vec<String> = match state.get("execution_dates") {
        Some(Json::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(|text| text.to_string())
                    .ok_or_else(unavailable)
            })
            .collect::<EpisodeResult<Vec<_>>>()?,
        _ => return Err(unavailable()),
    };
    let initial_index = view
        .dates
        .iter()
        .position(|date| date == &execution_dates[0])
        .ok_or_else(unavailable)?;
    let mut records = Vec::with_capacity(execution_dates.len());
    for (step, day) in execution_dates.iter().enumerate() {
        let index = initial_index + step;
        let previous_day = view.dates.get(index - 1).ok_or_else(unavailable)?.clone();
        let targets = baseline_weights(view, kind, step, day, &previous_day, index)?;
        let previous = bars(view, &previous_day)?;
        let opening = bars(view, day)?;
        let outcome = execute(&mut account, view, &previous, &opening, &targets)?;
        mark(&mut account, view, day)?;
        let view_value = account_view(state, view, &account, day)?;
        records.push(object(vec![
            ("date", Json::Str(day.clone())),
            ("account", view_value),
            (
                "fills",
                outcome
                    .get("fills")
                    .cloned()
                    .unwrap_or_else(|| Json::Array(Vec::new())),
            ),
        ]));
    }
    let final_view = account_view(
        state,
        view,
        &account,
        execution_dates.last().ok_or_else(unavailable)?,
    )?;
    let is_hold = matches!(kind, "buy_hold_50pct" | "delayed_3_sessions_50pct");
    let is_momentum = kind == "fixed_momentum_60_2_weekly";
    let assumptions = object(vec![
        ("fee_bps", Json::int(FEE_BPS)),
        (
            "quantity_basis",
            Json::Str("previous_close_equity".to_string()),
        ),
        ("fill", Json::Str("next_session_open".to_string())),
        (
            "initial_weight",
            if is_hold {
                Json::Float(0.5)
            } else {
                Json::Null
            },
        ),
        (
            "symbol",
            if is_hold {
                Json::Str(symbols[0].clone())
            } else {
                Json::Null
            },
        ),
        (
            "slots",
            if is_momentum {
                Json::int(2)
            } else {
                Json::Null
            },
        ),
        (
            "slot_weight",
            if is_momentum {
                Json::Float(0.495)
            } else {
                Json::Null
            },
        ),
        (
            "universe_scope",
            Json::Str(
                "declared episode symbols; this is not the original full ten-ETF universe"
                    .to_string(),
            ),
        ),
        (
            "universe",
            Json::Array(
                symbols
                    .iter()
                    .map(|symbol| Json::Str(symbol.clone()))
                    .collect(),
            ),
        ),
        (
            "delay_sessions",
            if kind == "delayed_3_sessions_50pct" {
                Json::int(3)
            } else {
                Json::int(0)
            },
        ),
        ("no_automatic_liquidation", Json::Bool(true)),
    ]);
    Ok(object(vec![
        ("id", Json::Str(kind.to_string())),
        ("metrics", final_view),
        ("daily", Json::Array(records)),
        ("assumptions", assumptions),
    ]))
}

fn review_result(state: &Json) -> EpisodeResult<Json> {
    let view = snapshot_view(state)?;
    let execution_dates = state
        .get("execution_dates")
        .and_then(Json::as_array)
        .ok_or_else(unavailable)?;
    let cursor = match state.get("cursor") {
        Some(Json::Int(digits)) => digits.parse::<usize>().map_err(|_| unavailable())?,
        _ => return Err(unavailable()),
    };
    if cursor != execution_dates.len() {
        return Err(EpisodeError::value(
            "Result and counterfactual review requires a completed episode",
        ));
    }
    let day = as_of(state)?;
    let account = state.get("account").ok_or_else(unavailable)?;
    let final_view = account_view(state, &view, account, &day)?;
    let final_return = final_view
        .get("total_return")
        .and_then(py_float)
        .unwrap_or(0.0);
    let mut baselines = Vec::new();
    for kind in [
        "cash",
        "buy_hold_50pct",
        "delayed_3_sessions_50pct",
        "fixed_momentum_60_2_weekly",
    ] {
        let mut row = baseline(state, &view, kind)?;
        let baseline_return = row
            .get("metrics")
            .and_then(|metrics| metrics.get("total_return"))
            .and_then(py_float)
            .unwrap_or(0.0);
        set_key(
            &mut row,
            "excess_return_vs_episode",
            Json::Float(baseline_return - final_return),
        );
        baselines.push(row);
    }
    let lifecycle_open = account_positions(account)?
        .iter()
        .any(|(_, quantity)| !quantity.is_zero());
    Ok(object(vec![
        ("episode_id", state.get("episode_id").cloned().ok_or_else(unavailable)?),
        ("status", Json::Str("completed".to_string())),
        ("summary", final_view),
        ("lifecycle_open", Json::Bool(lifecycle_open)),
        ("counterfactuals", Json::Array(baselines)),
        (
            "counterfactual_design",
            Json::Str(
                "pre-registered deterministic comparisons; not causal estimates".to_string(),
            ),
        ),
        (
            "lifecycle_note",
            Json::Str(
                "Remaining positions are marked at the final close; no model exit is inferred or forced."
                    .to_string(),
            ),
        ),
        ("limitations", limitations_json()),
    ]))
}

/// `review_episode(home, episode_id)`.
pub fn review_episode(home: &Path, episode_id: &str) -> EpisodeResult<Json> {
    let path = episode_path(home, episode_id)?;
    let state = load_state(&path)?;
    let mut result = review_result(&state)?;
    if let Some(public_review) = state.get("public_review") {
        set_key(&mut result, "public_review", public_review.clone());
    }
    Ok(result)
}

/// `save_episode_review(home, episode_id, review, *, audit_context=None)`.
pub fn save_episode_review(
    home: &Path,
    episode_id: &str,
    review: &Json,
    audit_context: Option<&Json>,
) -> EpisodeResult<Json> {
    let generation = audit_value(audit_context)?;
    let holder = object(vec![("review", review.clone()), ("generation", generation)]);
    let checked_json = audit_value(Some(&holder))
        .map_err(|_| EpisodeError::value("Trusted audit context exceeds JSON bounds"))?;
    if !matches!(review, Json::Object(_)) {
        return Err(EpisodeError::value(
            "Public episode review must be an object",
        ));
    }
    with_episode_lock(home, episode_id, |path| {
        let mut state = load_state(path)?;
        let execution_dates_len = state
            .get("execution_dates")
            .and_then(Json::as_array)
            .map(|items| items.len())
            .unwrap_or(0);
        let cursor = match state.get("cursor") {
            Some(Json::Int(digits)) => digits.parse::<usize>().map_err(|_| unavailable())?,
            _ => return Err(unavailable()),
        };
        if cursor != execution_dates_len {
            return Err(EpisodeError::value(
                "Public review requires a completed episode",
            ));
        }
        if let Some(existing) = state.get("public_review") {
            if !py_eq(existing, &checked_json) {
                return Err(EpisodeError::value("Saved public review is immutable"));
            }
        }
        set_key(&mut state, "public_review", checked_json.clone());
        persist_state(path, &state)?;
        Ok(Json::Null)
    })?;
    Ok(object(vec![
        ("episode_id", Json::Str(episode_id.to_string())),
        ("status", Json::Str("saved".to_string())),
        ("review_hash", Json::Str(digest(&checked_json)?)),
    ]))
}

/// `episode_trajectory(home, episode_id)`.
pub fn episode_trajectory(home: &Path, episode_id: &str) -> EpisodeResult<Json> {
    let path = episode_path(home, episode_id)?;
    let state = load_state(&path)?;
    let observation = observe(&state)?;
    let completed = observation.get("status").and_then(Json::as_str) == Some("completed");
    let view = snapshot_view(&state)?;
    let initial_cash = dec_from_json(state.get("initial_cash").ok_or_else(unavailable)?)?;
    let mut opportunity = match state.get("opportunity") {
        Some(value) => value.clone(),
        None => default_opportunity(),
    };
    for (key, value) in [
        (
            "symbols",
            Json::Array(
                view.symbols
                    .iter()
                    .map(|symbol| Json::Str(symbol.clone()))
                    .collect(),
            ),
        ),
        (
            "initial_as_of",
            Json::Str(view.dates.get(65).cloned().ok_or_else(unavailable)?),
        ),
        ("price_basis", Json::Str("hfq".to_string())),
        ("initial_cash", Json::Float(initial_cash.to_f64())),
    ] {
        set_key(&mut opportunity, key, value);
    }
    let steps = state
        .get("steps")
        .cloned()
        .unwrap_or_else(|| Json::Array(Vec::new()));
    let account = observation.get("account").cloned().unwrap_or(Json::Null);
    let lifecycle_open = observation
        .get("lifecycle_open")
        .cloned()
        .unwrap_or(Json::Bool(false));
    let cursor = state.get("cursor").cloned().unwrap_or(Json::int(0));
    let result = object(vec![
        (
            "status",
            observation.get("status").cloned().unwrap_or(Json::Null),
        ),
        ("account", account),
        ("lifecycle_open", lifecycle_open),
        ("steps_completed", cursor),
    ]);
    let program_result = if completed {
        review_result(&state)?
    } else {
        Json::Null
    };
    let public_review = state.get("public_review");
    let review = public_review
        .and_then(|value| value.get("review"))
        .cloned()
        .unwrap_or(Json::Null);
    let review_generation = public_review
        .and_then(|value| value.get("generation"))
        .cloned()
        .unwrap_or(Json::Null);
    Ok(object(vec![
        ("episode_id", Json::Str(episode_id.to_string())),
        ("sample_origin", Json::Str(sample_origin(&state))),
        (
            "snapshot_id",
            state.get("snapshot_id").cloned().ok_or_else(unavailable)?,
        ),
        ("opportunity", opportunity),
        ("steps", steps),
        ("result", result),
        ("review", review),
        ("review_generation", review_generation),
        ("program_result", program_result),
        ("limitations", limitations_json()),
    ]))
}

/// Options for `create_episode` (typed replacements for the Python keyword arguments).
pub struct CreateOptions<'a> {
    /// `symbols=None` → `["510300"]`.
    pub symbols: Option<Vec<String>>,
    /// `initial_cash=100000`; JSON number/string (defaults to `100000`).
    pub initial_cash: Option<Json>,
    /// Injected histories keyed by symbol; must cover exactly the explicit symbols.
    pub histories: Option<HashMap<String, HistoryInput>>,
    /// Trading calendar dates; `None` calls the provider / `get_calendar`.
    pub calendar: Option<Vec<Date>>,
    /// `history_source` ("tencent" default / "akshare").
    pub history_source: HistorySource,
    /// Evidence archive input.
    pub sources: SourcesInput,
    /// Initial opportunity (None/null → the default research question).
    pub opportunity: Option<Json>,
    /// Market-data provider (used when histories/calendar are not injected).
    pub provider: Option<&'a dyn EpisodeDataProvider>,
    /// Clock for `_today()` and `created_at` (defaults to the system clock).
    pub clock: Option<Arc<dyn Clock>>,
}

impl Default for CreateOptions<'_> {
    fn default() -> Self {
        Self {
            symbols: None,
            initial_cash: None,
            histories: None,
            calendar: None,
            history_source: HistorySource::Tencent,
            sources: SourcesInput::DefaultArchive,
            opportunity: None,
            provider: None,
            clock: None,
        }
    }
}

fn valid_symbol(symbol: &str) -> bool {
    let bytes = symbol.as_bytes();
    bytes.len() == 6
        && (bytes[0] == b'1' || bytes[0] == b'5')
        && bytes[1..].iter().all(u8::is_ascii_digit)
}

/// `create_episode(home, start, end, symbols=None, initial_cash=100000, *, ...)`.
pub fn create_episode(
    home: &Path,
    start: &str,
    end: &str,
    options: &CreateOptions<'_>,
) -> EpisodeResult<Json> {
    create_episode_with_id(home, start, end, options, None)
}

/// `create_episode` with an optional caller-pinned episode id (app fixture seam for
/// deterministic `episode create` replay; Python's `uuid.uuid4().hex` is the default).
pub fn create_episode_with_id(
    home: &Path,
    start: &str,
    end: &str,
    options: &CreateOptions<'_>,
    episode_id: Option<&str>,
) -> EpisodeResult<Json> {
    let symbols: Vec<String> = match &options.symbols {
        None => vec!["510300".to_string()],
        Some(symbols) => symbols.clone(),
    };
    let unique: HashSet<&String> = symbols.iter().collect();
    if !(1..=5).contains(&symbols.len())
        || unique.len() != symbols.len()
        || symbols.iter().any(|symbol| !valid_symbol(symbol))
    {
        return Err(EpisodeError::value(
            "Require 1..5 unique explicit ETF symbols",
        ));
    }
    let first =
        parse_exact_date(start).ok_or_else(|| EpisodeError::value("Dates must use YYYY-MM-DD"))?;
    let last =
        parse_exact_date(end).ok_or_else(|| EpisodeError::value("Dates must use YYYY-MM-DD"))?;
    let clock: Arc<dyn Clock> = options
        .clock
        .clone()
        .or_else(|| options.provider.and_then(|provider| provider.clock()))
        .unwrap_or_else(|| Arc::new(SystemClock));
    let today = clock.now_utc().to_offset(MARKET_OFFSET);
    let today_date =
        qagent_data::time::parse_py_date(&today.date_iso()).map_err(|_| unavailable())?;
    let span = qagent_data::time::date_to_days(last) - qagent_data::time::date_to_days(first);
    if first > last || last >= today_date || span > 366 * 6 {
        return Err(EpisodeError::value(
            "Require ordered completed historical dates, at most six years; today is excluded",
        ));
    }
    let cash_value = options
        .initial_cash
        .clone()
        .unwrap_or_else(|| Json::Int("100000".to_string()));
    let cash = dec_from_json(&cash_value)?;
    if !cash.gt(&Dec::zero()) || !cash.le(&Dec::from_i128(1_000_000_000)) {
        return Err(EpisodeError::value(
            "initial_cash must be positive and at most 1000000000",
        ));
    }
    // Calendar: injected dates or provider; `validate_calendar` errors keep the strategy
    // error text/class.
    let raw_days: Vec<Date> = match &options.calendar {
        Some(dates) => dates.clone(),
        None => {
            let provider = options.provider.ok_or_else(|| {
                EpisodeError::value(
                    "Episode data provider is not configured; inject histories for offline use",
                )
            })?;
            provider.get_calendar()?
        }
    };
    let calendar: TradingCalendar = validate_calendar(&CalendarInput::from_dates(raw_days))?;
    let days = calendar.dates();
    if days[0] > first || days[days.len() - 1] <= last {
        return Err(EpisodeError::value(
            "Calendar must cover range, warmup, and next session",
        ));
    }
    let evaluation: Vec<Date> = days
        .iter()
        .copied()
        .filter(|day| *day >= first && *day <= last)
        .collect();
    if evaluation.is_empty() || evaluation.len() > 1250 {
        return Err(EpisodeError::value("Require 1..1250 execution sessions"));
    }
    let first_pos = calendar.get_loc(evaluation[0]).ok_or_else(unavailable)?;
    let final_pos = calendar
        .get_loc(*evaluation.last().unwrap())
        .ok_or_else(unavailable)?;
    if first_pos < 66 {
        return Err(EpisodeError::value("Insufficient 66-session warmup"));
    }
    let expected: Vec<Date> = days[first_pos - 66..=final_pos].to_vec();
    if let Some(histories) = &options.histories {
        let keys: HashSet<&String> = histories.keys().collect();
        let expected_keys: HashSet<&String> = symbols.iter().collect();
        if keys != expected_keys {
            return Err(EpisodeError::value(
                "Injected histories must exactly cover the explicit symbols",
            ));
        }
    }
    let injected = options.histories.is_some();
    let start_text = format_date(expected[0]);
    let end_text = format_date(*expected.last().unwrap());
    let mut prices: Vec<(String, Json)> = Vec::new();
    let mut metadata: Vec<(String, Json)> = Vec::new();
    for symbol in &symbols {
        let generic = || {
            EpisodeError::value(format!(
                "{symbol}: episode hfq history unavailable, incomplete, or invalid; no episode created"
            ))
        };
        let frame: HistoryInput = match &options.histories {
            Some(histories) => histories.get(symbol).cloned().ok_or_else(generic)?,
            None => {
                let provider = options.provider.ok_or_else(generic)?;
                provider
                    .get_history(
                        options.history_source,
                        symbol,
                        &start_text,
                        &end_text,
                        "hfq",
                    )
                    .map_err(|_| generic())?
            }
        };
        let adjust = match &frame.adjust {
            Some(value) => value.clone(),
            None if injected => "hfq".to_string(),
            None => return Err(generic()),
        };
        if adjust != "hfq" {
            return Err(generic());
        }
        if frame.dates.len() != frame.rows.len() {
            return Err(generic());
        }
        // Slice to the expected window like `frame.loc[(index >= first) & (index <= last)]`.
        let mut dates = Vec::new();
        let mut rows: Vec<Vec<f64>> = Vec::new();
        for (index, date) in frame.dates.iter().enumerate() {
            if *date >= expected[0] && *date <= *expected.last().unwrap() {
                dates.push(*date);
                match frame.rows.get(index) {
                    Some(row) => rows.push(row.to_vec()),
                    None => return Err(generic()),
                }
            }
        }
        let columns: Vec<String> = COLUMNS.iter().map(|name| name.to_string()).collect();
        let raw =
            RawDateFrame::new(RawIndex::from_dates(dates), columns, rows).map_err(|_| generic())?;
        let checked: DailyFrame = validate_frame(
            &FrameInput::DataFrame(raw),
            &CalendarInput::from_dates(expected.clone()),
            symbol,
        )
        .map_err(|_| generic())?;
        let mut price_rows: Vec<Json> = Vec::with_capacity(checked.len());
        for index in 0..checked.len() {
            price_rows.push(Json::Array(vec![
                Json::Float(checked.open()[index]),
                Json::Float(checked.high()[index]),
                Json::Float(checked.low()[index]),
                Json::Float(checked.close()[index]),
                Json::Float(checked.volume()[index]),
            ]));
        }
        prices.push((symbol.clone(), Json::Array(price_rows)));
        let source_text: String = frame
            .source
            .clone()
            .unwrap_or_else(|| "injected_synthetic".to_string());
        let source_text: String = source_text.chars().take(200).collect();
        let fetched_text: String = frame
            .fetched_at
            .clone()
            .unwrap_or_default()
            .chars()
            .take(80)
            .collect();
        metadata.push((
            symbol.clone(),
            object(vec![
                ("source", Json::Str(source_text)),
                ("adjust", Json::Str("hfq".to_string())),
                ("fetched_at", Json::Str(fetched_text)),
            ]),
        ));
    }
    let synthetic = injected
        && metadata.iter().any(|(_, meta)| {
            meta.get("source")
                .and_then(Json::as_str)
                .map(|source| {
                    let lowered = source.to_lowercase();
                    lowered.contains("synthetic") || lowered.contains("fixture")
                })
                .unwrap_or(false)
        });
    let sources: Vec<Json> = match &options.sources {
        SourcesInput::DefaultArchive => load_default_sources()?,
        SourcesInput::Value(value) => source_snapshot(value)?,
    };
    let snapshot = object(vec![
        (
            "dates",
            Json::Array(
                expected
                    .iter()
                    .map(|date| Json::Str(format_date(*date)))
                    .collect(),
            ),
        ),
        (
            "symbols",
            Json::Array(
                symbols
                    .iter()
                    .map(|symbol| Json::Str(symbol.clone()))
                    .collect(),
            ),
        ),
        ("prices", obj_owned(prices)),
        (
            "columns",
            Json::Array(
                COLUMNS
                    .iter()
                    .map(|name| Json::Str(name.to_string()))
                    .collect(),
            ),
        ),
        ("metadata", obj_owned(metadata)),
        ("price_basis", Json::Str("hfq".to_string())),
        ("sources", Json::Array(sources)),
        (
            "source",
            Json::Str(if synthetic {
                "injected_synthetic".to_string()
            } else {
                options.history_source.as_str().to_string()
            }),
        ),
    ]);
    let snapshot_id = digest(&snapshot)?;
    let episode_id = match episode_id {
        Some(id) => id.to_string(),
        None => next_uuid_hex(),
    };
    let opportunity = opportunity_value(options.opportunity.as_ref())?;
    let locked = matches!(&options.opportunity, Some(value) if !matches!(value, Json::Null));
    let state = object(vec![
        ("version", Json::int(VERSION)),
        ("episode_id", Json::Str(episode_id.clone())),
        ("snapshot", snapshot),
        ("snapshot_id", Json::Str(snapshot_id)),
        (
            "execution_dates",
            Json::Array(
                evaluation
                    .iter()
                    .map(|date| Json::Str(format_date(*date)))
                    .collect(),
            ),
        ),
        ("cursor", Json::int(0)),
        ("initial_cash", Json::Str(cash.to_py_string())),
        ("account", new_account(&cash, &symbols)),
        ("steps", Json::Array(Vec::new())),
        ("attempts", Json::Array(Vec::new())),
        (
            "sample_origin",
            Json::Str(if synthetic {
                "synthetic_test".to_string()
            } else {
                "historical_reconstruction".to_string()
            }),
        ),
        ("opportunity", opportunity),
        ("opportunity_locked", Json::Bool(locked)),
        ("created_at", Json::Str(clock.now_utc().isoformat())),
    ]);
    episode_folder(home, true)?;
    with_episode_lock(home, &episode_id, |path| persist_state(path, &state))?;
    observe(&state)
}

/// `_as_of` + `_bars` helpers exposed for the runtime/runner tests.
pub fn episode_as_of(home: &Path, episode_id: &str) -> EpisodeResult<String> {
    let state = load_state(&episode_path(home, episode_id)?)?;
    as_of(&state)
}

/// Read the persisted state JSON (for tests/differential `state` dumps).
pub fn read_state(home: &Path, episode_id: &str) -> EpisodeResult<Json> {
    load_state(&episode_path(home, episode_id)?)
}

/// Read the persisted state file text.
pub fn read_state_text(home: &Path, episode_id: &str) -> EpisodeResult<String> {
    let path = episode_path(home, episode_id)?;
    std::fs::read_to_string(&path).map_err(|_| unavailable())
}

/// Expose `supply` snapshot helpers for the differential state check.
pub fn snapshot_digest(state: &Json) -> EpisodeResult<String> {
    digest(state.get("snapshot").ok_or_else(unavailable)?)
}

/// Merge helper used by `episode_trajectory`'s opportunity projection (exposed for tests).
pub fn merge_opportunity(mut base: Json, extra: &Json) -> Json {
    merge_into(&mut base, extra);
    base
}

#[cfg(test)]
mod fixture_uuid_tests {
    use super::*;

    #[test]
    fn uuid_sequence_is_thread_local_scoped_and_raii_cleared() {
        clear_uuid_sequence();
        set_uuid_sequence(["main-1".to_string(), "main-2".to_string()]);
        // Another thread cannot consume the main thread's fixture ids.
        let other = std::thread::spawn(|| {
            let unset = next_uuid_hex();
            assert_eq!(unset.len(), 32);
            let guard = scoped_uuid_sequence(["thread-1".to_string(), "thread-2".to_string()]);
            assert_eq!(next_uuid_hex(), "thread-1");
            drop(guard);
            (unset, next_uuid_hex())
        })
        .join()
        .unwrap();
        assert_eq!(other.0.len(), 32);
        assert_eq!(other.1.len(), 32);
        assert_eq!(next_uuid_hex(), "main-1");
        assert_eq!(next_uuid_hex(), "main-2");
        assert_eq!(next_uuid_hex().len(), 32);

        // RAII guard clears on drop, including a panic unwinding through the scope.
        let guard = scoped_uuid_sequence(["g-1".to_string()]);
        assert_eq!(next_uuid_hex(), "g-1");
        drop(guard);
        assert_eq!(next_uuid_hex().len(), 32);

        // `run_episode` installs `clear_uuid_sequence_on_exit`: even if it panics or
        // returns early, the sequence is cleared when its frame unwinds.
        set_uuid_sequence(["r-1".to_string(), "r-2".to_string()]);
        let result = std::panic::catch_unwind(|| {
            let _guard = clear_uuid_sequence_on_exit();
            assert_eq!(next_uuid_hex(), "r-1");
            panic!("synthetic panic inside runner scope");
        });
        assert!(result.is_err());
        assert_ne!(next_uuid_hex(), "r-2");
        assert_eq!(next_uuid_hex().len(), 32);
    }

    #[test]
    fn uuid_sequence_snapshot_shares_queue_with_worker_thread() {
        clear_uuid_sequence();
        set_uuid_sequence(["s-1".to_string(), "s-2".to_string(), "s-3".to_string()]);
        let snapshot = snapshot_uuid_sequence().expect("snapshot from caller thread");
        // Snapshot keeps the caller's queue; the worker consumes two ids from the same queue.
        assert!(snapshot_uuid_sequence().is_some());
        let worker = std::thread::spawn(move || {
            let guard = install_uuid_sequence(snapshot);
            let first = next_uuid_hex();
            let second = next_uuid_hex();
            drop(guard);
            (first, second, next_uuid_hex())
        })
        .join()
        .unwrap();
        assert_eq!(worker.0, "s-1");
        assert_eq!(worker.1, "s-2");
        assert_eq!(worker.2.len(), 32, "guard clears worker state before random fallback");
        // The caller still holds the shared queue and continues with the remaining id
        // (multi-step `run_episode` keeps its sequence across per-step worker hops).
        assert_eq!(next_uuid_hex(), "s-3");
        assert_eq!(next_uuid_hex().len(), 32);
        assert!(snapshot_uuid_sequence().is_some(), "caller slot remains until cleared");
        clear_uuid_sequence();
        assert!(snapshot_uuid_sequence().is_none());
    }
}
