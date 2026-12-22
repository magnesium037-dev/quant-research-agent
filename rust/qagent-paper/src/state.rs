//! `src/qagent/paper.py`: deterministic historical paper sessions.
//!
//! The caller chooses only execute/hold. Sizing, shared cash, fees and fills are computed
//! here with Python `Decimal` semantics (28 significant digits by default, 40 around
//! execution/marking), the fixed universe and the weekly `60/2` rule. Public decision
//! summaries are audit data, never private model reasoning.

use std::collections::BTreeMap;
use std::path::Path;

use jiff::civil::Date;
use qagent_core::{
    format_date, validate_calendar, validate_frame, weekly_schedule, CalendarInput, FrameInput,
    PyValue, RawDateFrame, RawIndex, LOOKBACK, STRATEGY_ID, STRATEGY_VERSION, TOP_K,
    UNIVERSE_VERSION,
};
use qagent_data::time::{date_to_days, days_to_date, Clock, SystemClock};
use sha2::{Digest, Sha256};

use crate::decimal::{Dec, DecError, PREC, STEP_PREC};
use crate::error::{PaperError, PaperResult};
use crate::json::Json;
use crate::persist::{
    file_stem, list_state_files, paper_folder, read_state, save_state, session_path,
    with_session_lock,
};
use crate::provider::{HistoryInput, HistorySource, PaperDataProvider};

pub const STATE_VERSION: i64 = 1;
pub const FEE_BPS: i64 = 5;
pub const MAX_SESSIONS: usize = 1250;
pub const MAX_ATTEMPTS: usize = 2500;
pub const MAX_SUMMARY: usize = 600;
pub const MAX_TRACE_LIMIT: i64 = 2000;
pub const FEE_TEXT: &str = "0.0005";
pub const UNIT_EXP: i64 = -12;

/// `SYMBOLS = tuple(sorted(ETF_UNIVERSE))`.
pub const SYMBOLS: [&str; 10] = [
    "159915", "510300", "510500", "511260", "512480", "512880", "513100", "513500", "518880",
    "588000",
];
/// `PRICE_COLUMNS`.
pub const PRICE_COLUMNS: [&str; 5] = ["Open", "High", "Low", "Close", "Volume"];
/// `LIMITATIONS` in the original order.
pub const LIMITATIONS: [&str; 5] = [
    "后复权小数研究单位；同一开盘价先卖后买，固定单边5bp费用。",
    "未模拟整手、最低佣金、分红到账、涨跌停排队、流动性和市场冲击。",
    "固定ETF池及后复权数据有选择与修订偏差；当前下载重构的后复权序列不是历史点时价格数据库。",
    "历史观察不含实时新闻或报价。",
    "连续步骤相互相关，不是独立试验；公开决策摘要不代表模型私有推理。",
];

const AKSHARE_SOURCE: &str = "AKShare/fund_etf_hist_em";
const TENCENT_SOURCE: &str = "Tencent Finance/fqkline/hfqday";
const CALENDAR_SOURCE: &str = "AKShare/tool_trade_date_hist_sina";
const MARKET_OFFSET_SECS: i32 = 8 * 3600;

fn sha256_hex(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn unavailable() -> PaperError {
    PaperError::value("Paper session unavailable or invalid")
}

fn dec_str(text: &str) -> PaperResult<Dec> {
    match Dec::parse(text) {
        Ok(Some(value)) => Ok(value),
        _ => Err(PaperError::value("Expected a finite number")),
    }
}

fn dec_f64(value: f64) -> PaperResult<Dec> {
    Dec::from_f64(value).ok_or_else(|| PaperError::value("Expected a finite number"))
}

fn div(a: &Dec, b: &Dec, prec: usize) -> PaperResult<Dec> {
    let result = a.div(b, prec).map_err(|error| match error {
        DecError::DivisionByZero => PaperError::new("decimal.DivisionByZero", "division by zero"),
        DecError::InvalidOperation => {
            PaperError::new("decimal.InvalidOperation", "decimal.InvalidOperation")
        }
    })?;
    ensure_finite(&result)?;
    Ok(result)
}

fn quantize_down(value: &Dec, target_exp: i64, prec: usize) -> PaperResult<Dec> {
    ensure_finite(value)?;
    let result = value.quantize_down(target_exp, prec).map_err(|_| {
        PaperError::new(
            "decimal.InvalidOperation",
            "[<class 'decimal.InvalidOperation'>]",
        )
    })?;
    ensure_finite(&result)?;
    Ok(result)
}

/// Python's default decimal context traps positive overflow (`adjusted > Emax = 999999`) as
/// `decimal.Overflow` (`ArithmeticError` subclass, `__name__ == "Overflow"`,
/// `str(exc) == "[<class 'decimal.Overflow'>]"`). `Dec` marks it stickily; paper checks at
/// each boundary so a step catches it as `failed` and `status`/`public` propagates it.
fn overflow_error() -> PaperError {
    PaperError::new("Overflow", "[<class 'decimal.Overflow'>]")
}

fn ensure_finite(value: &Dec) -> PaperResult<()> {
    if value.is_overflow() {
        Err(overflow_error())
    } else {
        Ok(())
    }
}

fn json_object(entries: Vec<(&str, Json)>) -> Json {
    Json::object(entries)
}

fn string_array(items: &[String]) -> Json {
    Json::Array(items.iter().map(|item| Json::str(item.clone())).collect())
}

/// `initial_cash` input domain: Python accepts any value and runs `_decimal`/range checks.
#[derive(Clone, Debug, PartialEq)]
pub enum CashValue {
    Int(i128),
    Float(f64),
    Bool(bool),
    Str(String),
    Null,
    Other,
}

impl Default for CashValue {
    fn default() -> Self {
        CashValue::Int(100_000)
    }
}

fn cash_decimal(value: &CashValue) -> PaperResult<Dec> {
    let invalid = || PaperError::value("Expected a finite number");
    match value {
        CashValue::Int(number) => Ok(Dec::from_i128(*number)),
        CashValue::Float(number) => dec_f64(*number),
        CashValue::Bool(_) => Err(invalid()),
        CashValue::Str(text) => match Dec::parse(text) {
            Ok(Some(dec)) => Ok(dec),
            _ => Err(invalid()),
        },
        CashValue::Null | CashValue::Other => Err(invalid()),
    }
}

/// `create_session` options. `session_id` is a deterministic test hook (the original always
/// uses `uuid4().hex`); `clock` defaults to the system clock; `provider` supplies the
/// calendar/history when they are not injected.
pub struct CreateOptions<'a> {
    pub initial_cash: CashValue,
    pub histories: Option<&'a BTreeMap<String, HistoryInput>>,
    pub calendar: Option<&'a [Date]>,
    pub history_source: HistorySource,
    pub provider: Option<&'a dyn PaperDataProvider>,
    pub clock: Option<&'a dyn Clock>,
    pub session_id: Option<&'a str>,
}

impl<'a> Default for CreateOptions<'a> {
    fn default() -> Self {
        Self {
            initial_cash: CashValue::default(),
            histories: None,
            calendar: None,
            history_source: HistorySource::Akshare,
            provider: None,
            clock: None,
            session_id: None,
        }
    }
}

/// `The caller's audit context from the restricted agent entrypoint.`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditContext {
    pub run_id: String,
    pub model: String,
    pub protocol_id: String,
    pub prompt_version: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionInput {
    Execute,
    Hold,
    Invalid,
}

impl ActionInput {
    pub fn from_label(label: &str) -> Self {
        match label {
            "execute" => ActionInput::Execute,
            "hold" => ActionInput::Hold,
            _ => ActionInput::Invalid,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SummaryInput<'a> {
    Text(&'a str),
    NotText,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseIdsInput<'a> {
    Omitted,
    Values(&'a [String]),
    NotList,
}

/// One `step_session` call in the untyped Python-input domain (the typed API accepts
/// non-execute/hold actions, non-string summaries and non-list case ids so the original's
/// `rejected` audit row can be reproduced exactly).
pub struct StepRequest<'a> {
    pub action: ActionInput,
    pub summary: SummaryInput<'a>,
    pub case_ids: CaseIdsInput<'a>,
    pub audit_context: Option<&'a AuditContext>,
    pub expected_as_of: Option<&'a str>,
    /// Test injection mirroring Python's `patch("qagent.paper._execute", side_effect=...)`:
    /// when set, the execute branch fails with this internal message (never revealed).
    pub execute_failure: Option<&'a str>,
}

impl<'a> StepRequest<'a> {
    pub fn new(action: ActionInput, summary: SummaryInput<'a>) -> Self {
        Self {
            action,
            summary,
            case_ids: CaseIdsInput::Omitted,
            audit_context: None,
            expected_as_of: None,
            execute_failure: None,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Account {
    /// Known fields (`cash, positions, fees, notional, peak_equity, max_drawdown`) plus any
    /// unknown keys from a hand-edited/re-hashed state, preserved verbatim on rewrite.
    fields: Vec<(String, Json)>,
}

impl Account {
    fn new(cash: &Dec) -> Self {
        Self {
            fields: vec![
                ("cash".to_string(), Json::str(cash.to_py_string())),
                (
                    "positions".to_string(),
                    Json::Object(
                        SYMBOLS
                            .iter()
                            .map(|symbol| ((*symbol).to_string(), Json::str("0")))
                            .collect(),
                    ),
                ),
                ("fees".to_string(), Json::str("0")),
                ("notional".to_string(), Json::str("0")),
                ("peak_equity".to_string(), Json::str(cash.to_py_string())),
                ("max_drawdown".to_string(), Json::str("0")),
            ],
        }
    }

    fn get(&self, key: &str) -> Option<&Json> {
        self.fields
            .iter()
            .find(|(existing, _)| existing == key)
            .map(|(_, value)| value)
    }

    fn require(&self, key: &str) -> PaperResult<&Json> {
        self.get(key).ok_or_else(|| key_error(key))
    }

    fn dec(&self, key: &str) -> PaperResult<Dec> {
        dec_json(self.require(key)?)
    }

    fn set(&mut self, key: &str, value: Json) {
        if let Some(entry) = self.fields.iter_mut().find(|(existing, _)| existing == key) {
            entry.1 = value;
        } else {
            self.fields.push((key.to_string(), value));
        }
    }

    fn position(&self, symbol: &str) -> PaperResult<&Json> {
        let positions = self.require("positions")?;
        let Json::Object(entries) = positions else {
            return Err(PaperError::type_error(format!(
                "'{}' object is not subscriptable",
                py_type_name(positions)
            )));
        };
        entries
            .iter()
            .find(|(key, _)| key == symbol)
            .map(|(_, value)| value)
            .ok_or_else(|| key_error(symbol))
    }

    fn from_json(value: &Json) -> Option<Self> {
        match value {
            Json::Object(entries) => Some(Self {
                fields: entries.clone(),
            }),
            _ => None,
        }
    }

    fn to_json(&self) -> Json {
        Json::Object(self.fields.clone())
    }
}

fn py_type_name(value: &Json) -> &'static str {
    match value {
        Json::Null => "NoneType",
        Json::Bool(_) => "bool",
        Json::Int(_) => "int",
        Json::Float(_) => "float",
        Json::Str(_) => "str",
        Json::Array(_) => "list",
        Json::Object(_) => "dict",
    }
}

/// `_decimal(value)` for a JSON-shaped stored value: str/int/float are accepted; bool and
/// containers raise `ValueError("Expected a finite number")` (also non-finite floats).
fn dec_json(value: &Json) -> PaperResult<Dec> {
    match value {
        Json::Str(text) => dec_str(text),
        Json::Int(digits) => dec_str(digits),
        Json::Float(number) => dec_f64(*number),
        _ => Err(PaperError::value("Expected a finite number")),
    }
}

fn key_error(key: &str) -> PaperError {
    PaperError::new("KeyError", format!("'{key}'"))
}

#[derive(Clone, Debug)]
struct Snapshot {
    raw: Json,
    /// `snapshot["source"]`; missing is tolerated by `_load` and raises `KeyError` in
    /// `_public`, exactly like the original.
    source: Option<Json>,
    dates: Vec<String>,
    calendar: Vec<String>,
    /// SYMBOLS order; each row is the raw JSON array from `snapshot.prices`. A 4-cell row
    /// has no Volume (`_bars` builds a 4-key dict); 6-cell rows are truncated to five by
    /// `zip(PRICE_COLUMNS, row)` while the full row stays in the persisted snapshot.
    prices: Vec<Vec<Vec<Json>>>,
}

impl Snapshot {
    fn row(&self, symbol_index: usize, date_index: usize) -> PaperResult<&[Json]> {
        self.prices[symbol_index]
            .get(date_index)
            .map(|row| row.as_slice())
            .ok_or_else(|| PaperError::new("IndexError", "list index out of range"))
    }

    fn cell(&self, symbol_index: usize, date_index: usize, column: usize) -> PaperResult<&Json> {
        self.row(symbol_index, date_index)?
            .get(column)
            .ok_or_else(|| PaperError::new("IndexError", "list index out of range"))
    }
}

#[derive(Clone, Debug)]
struct State {
    /// `state["version"]` token (`1`, `1.0` or `true` all pass the original's `!= 1` check and
    /// are preserved on rewrite; `_public` still reports `STATE_VERSION`).
    version: Json,
    session_id: String,
    snapshot: Snapshot,
    snapshot_id: String,
    /// `state["initial_cash"]`; accepted as the original `_decimal` does (str/int/float).
    initial_cash: Option<Json>,
    evaluation_dates: Vec<String>,
    cursor: usize,
    account: Account,
    benchmark: Account,
    trajectory: Vec<Json>,
    /// Unknown top-level keys from a hand-edited/re-hashed state, preserved on rewrite.
    extra: Vec<(String, Json)>,
}

fn parse_date_text(text: &str) -> PaperResult<Date> {
    match qagent_data::time::parse_py_date(text) {
        Ok(date) => Ok(date),
        Err(error) => Err(PaperError::value(error.message().to_string())),
    }
}

fn parse_snapshot(raw: &Json) -> Option<Snapshot> {
    let source = raw.get("source").cloned();
    let dates: Vec<String> = raw
        .get("dates")?
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(|s| s.to_string()))
        .collect::<Option<Vec<_>>>()?;
    let calendar: Vec<String> = raw
        .get("calendar")?
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(|s| s.to_string()))
        .collect::<Option<Vec<_>>>()?;
    let prices_object = raw.get("prices")?.as_object()?;
    let mut prices = Vec::with_capacity(SYMBOLS.len());
    for symbol in SYMBOLS {
        let entry = &prices_object.iter().find(|(key, _)| key == symbol)?.1;
        let rows = entry.as_array()?;
        let mut symbol_rows = Vec::with_capacity(rows.len());
        for row in rows {
            let cells = row.as_array()?;
            symbol_rows.push(cells.to_vec());
        }
        prices.push(symbol_rows);
    }
    Some(Snapshot {
        raw: raw.clone(),
        source,
        dates,
        calendar,
        prices,
    })
}

fn state_to_json(state: &State) -> Json {
    let mut entries: Vec<(String, Json)> = vec![
        ("version".to_string(), state.version.clone()),
        (
            "session_id".to_string(),
            Json::str(state.session_id.clone()),
        ),
        ("snapshot".to_string(), state.snapshot.raw.clone()),
        (
            "snapshot_id".to_string(),
            Json::str(state.snapshot_id.clone()),
        ),
    ];
    if let Some(initial_cash) = &state.initial_cash {
        entries.push(("initial_cash".to_string(), initial_cash.clone()));
    }
    entries.push((
        "evaluation_dates".to_string(),
        string_array(&state.evaluation_dates),
    ));
    entries.push(("cursor".to_string(), Json::uint(state.cursor)));
    entries.push(("account".to_string(), state.account.to_json()));
    entries.push(("benchmark".to_string(), state.benchmark.to_json()));
    entries.push((
        "trajectory".to_string(),
        Json::Array(state.trajectory.clone()),
    ));
    entries.extend(state.extra.clone());
    Json::Object(entries)
}

fn encoded_state(state: &State) -> PaperResult<String> {
    let value = state_to_json(state);
    // Python `_encoded(..., allow_nan=False)` fails before the temporary file is created.
    if let Some(token) = value.nonfinite_token() {
        return Err(PaperError::value(format!(
            "Out of range float values are not JSON compliant: {token}"
        )));
    }
    Ok(value.canonical())
}

const KNOWN_STATE_KEYS: [&str; 10] = [
    "version",
    "session_id",
    "snapshot",
    "snapshot_id",
    "initial_cash",
    "evaluation_dates",
    "cursor",
    "account",
    "benchmark",
    "trajectory",
];

fn load_state(path: &Path) -> PaperResult<State> {
    let stem = file_stem(path).ok_or_else(unavailable)?;
    let text = read_state(path)?;
    let parsed = Json::parse(&text).map_err(|_| unavailable())?;
    let Json::Object(parsed_entries) = &parsed else {
        return Err(unavailable());
    };
    // version: Python `state["version"] != 1`; numeric equality (1.0 / True also pass) and
    // the original token is preserved on rewrite.
    let version = parsed.get("version").cloned().ok_or_else(unavailable)?;
    let version_ok = match &version {
        Json::Int(digits) => digits == "1",
        Json::Float(value) => *value == 1.0,
        Json::Bool(flag) => *flag,
        _ => false,
    };
    if !version_ok {
        return Err(unavailable());
    }
    if parsed.get_str("session_id") != Some(stem.as_str()) {
        return Err(unavailable());
    }
    let snapshot_raw = parsed.get("snapshot").ok_or_else(unavailable)?.clone();
    // Python `_digest(snapshot)` dumps with `allow_nan=False`; non-finite values make the
    // digest raise ValueError inside `_load` -> unavailable.
    if snapshot_raw.nonfinite_token().is_some() {
        return Err(unavailable());
    }
    let digest = sha256_hex(&snapshot_raw.canonical());
    if parsed.get_str("snapshot_id") != Some(digest.as_str()) {
        return Err(unavailable());
    }
    let evaluation_dates: Vec<String> = parsed
        .get("evaluation_dates")
        .and_then(Json::as_array)
        .ok_or_else(unavailable)?
        .iter()
        .map(|item| item.as_str().map(|s| s.to_string()))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(unavailable)?;
    let cursor = parsed
        .get("cursor")
        .and_then(Json::as_i64)
        .ok_or_else(unavailable)?;
    if cursor < 0 || cursor as usize > evaluation_dates.len() {
        return Err(unavailable());
    }
    let trajectory = parsed
        .get("trajectory")
        .and_then(Json::as_array)
        .ok_or_else(unavailable)?
        .to_vec();
    if trajectory.len() > MAX_ATTEMPTS {
        return Err(unavailable());
    }
    let snapshot = parse_snapshot(&snapshot_raw).ok_or_else(unavailable)?;
    let account = Account::from_json(parsed.get("account").ok_or_else(unavailable)?)
        .ok_or_else(unavailable)?;
    let benchmark = Account::from_json(parsed.get("benchmark").ok_or_else(unavailable)?)
        .ok_or_else(unavailable)?;
    let initial_cash = parsed.get("initial_cash").cloned();
    let session_id = parsed
        .get_str("session_id")
        .ok_or_else(unavailable)?
        .to_string();
    let extra: Vec<(String, Json)> = parsed_entries
        .iter()
        .filter(|(key, _)| !KNOWN_STATE_KEYS.contains(&key.as_str()))
        .cloned()
        .collect();
    Ok(State {
        version,
        session_id,
        snapshot,
        snapshot_id: digest,
        initial_cash,
        evaluation_dates,
        cursor: cursor as usize,
        account,
        benchmark,
        trajectory,
        extra,
    })
}

fn new_snapshot_id(snapshot: &Snapshot) -> String {
    sha256_hex(&snapshot.raw.canonical())
}

/// `_as_of`: last revealed session (the snapshot date before the first evaluation for cursor 0).
fn as_of(state: &State) -> PaperResult<String> {
    if state.cursor > 0 {
        return Ok(state.evaluation_dates[state.cursor - 1].clone());
    }
    let first = &state.evaluation_dates[0];
    let idx = state
        .snapshot
        .dates
        .iter()
        .position(|date| date == first)
        .ok_or_else(|| PaperError::value(format!("'{first}' is not in list")))?;
    if idx == 0 {
        Ok(state.snapshot.dates[state.snapshot.dates.len() - 1].clone())
    } else {
        Ok(state.snapshot.dates[idx - 1].clone())
    }
}

/// `_bars`: OHLCV values at `day`, converted via `_decimal`; columns missing from a short
/// row stay `None` (their key is absent from the original dict, e.g. a 4-cell row has no
/// `Volume`; the extra cell of a 6-cell row is ignored here but kept in the snapshot).
fn bars(state: &State, day: &str) -> PaperResult<Vec<Vec<Option<Dec>>>> {
    let index = state
        .snapshot
        .dates
        .iter()
        .position(|date| date == day)
        .ok_or_else(|| PaperError::value(format!("'{day}' is not in list")))?;
    let mut out = Vec::with_capacity(SYMBOLS.len());
    for symbol_index in 0..SYMBOLS.len() {
        let row = state.snapshot.row(symbol_index, index)?;
        let mut slots: Vec<Option<Dec>> = vec![None; PRICE_COLUMNS.len()];
        for (column, cell) in row.iter().take(PRICE_COLUMNS.len()).enumerate() {
            slots[column] = Some(dec_json(cell)?);
        }
        out.push(slots);
    }
    Ok(out)
}

/// A column of an `_bars` row (`bar["Close"]` etc.); absent columns raise `KeyError`.
fn bar_required(bar: &[Option<Dec>], column: usize) -> PaperResult<&Dec> {
    bar.get(column)
        .and_then(|value| value.as_ref())
        .ok_or_else(|| key_error(PRICE_COLUMNS[column]))
}

fn target_weights_from_json(target: &Json) -> PaperResult<Vec<f64>> {
    let weights = target
        .get("target_weights")
        .ok_or_else(|| PaperError::value("Expected a finite number"))?;
    let mut out = Vec::with_capacity(SYMBOLS.len());
    for symbol in SYMBOLS {
        let value = weights
            .get(symbol)
            .ok_or_else(|| PaperError::new("KeyError", format!("'{symbol}'")))?;
        let weight = match value {
            Json::Float(number) => *number,
            Json::Int(digits) => digits
                .parse::<f64>()
                .map_err(|_| PaperError::value("Expected a finite number"))?,
            _ => return Err(PaperError::value("Expected a finite number")),
        };
        out.push(weight);
    }
    Ok(out)
}

/// `_target`: the latest observable weekly signal and its program target.
fn target(state: &State, observed: &str, execution: Option<&str>) -> PaperResult<Json> {
    let calendar_dates: Vec<Date> = state
        .snapshot
        .calendar
        .iter()
        .map(|text| parse_date_text(text))
        .collect::<PaperResult<Vec<_>>>()?;
    let schedule = weekly_schedule(&CalendarInput::from_dates(calendar_dates))?;
    let limit = execution.unwrap_or(observed);
    let mut available: Vec<(String, String)> = Vec::new();
    for (signal, scheduled) in schedule {
        let signal_text = format_date(signal);
        let scheduled_text = format_date(scheduled);
        if signal_text.as_str() <= observed && scheduled_text.as_str() <= limit {
            available.push((signal_text, scheduled_text));
        }
    }
    let Some((signal, scheduled)) = available.last().cloned() else {
        return Err(PaperError::value(
            "Paper session has no observable weekly signal",
        ));
    };
    let index = state
        .snapshot
        .dates
        .iter()
        .position(|date| date == &signal)
        .ok_or_else(|| PaperError::value(format!("'{signal}' is not in list")))?;
    let date_count = state.snapshot.dates.len();
    let lookback_index = {
        let raw = index as i64 - LOOKBACK;
        if raw >= 0 {
            raw as usize
        } else {
            let wrapped = date_count as i64 + raw;
            if wrapped < 0 {
                return Err(PaperError::new("IndexError", "list index out of range"));
            }
            wrapped as usize
        }
    };
    let mut pairs: Vec<(String, f64)> = Vec::with_capacity(SYMBOLS.len());
    for (symbol_index, symbol) in SYMBOLS.iter().enumerate() {
        let current = dec_json(state.snapshot.cell(symbol_index, index, 3)?)?;
        let base = dec_json(state.snapshot.cell(symbol_index, lookback_index, 3)?)?;
        let momentum_dec = div(&current, &base, PREC)?.sub(&Dec::one(), PREC);
        ensure_finite(&momentum_dec)?;
        let momentum = momentum_dec.to_f64();
        pairs.push(((*symbol).to_string(), momentum));
    }
    let series = qagent_core::MomentumSeries::from_pairs(pairs);
    let ranked = qagent_core::rank_momentum(&series, &PyValue::int(TOP_K))?;
    let target_weights = Json::Object(
        ranked
            .weights
            .iter()
            .map(|(symbol, weight)| (symbol.clone(), Json::float(*weight)))
            .collect(),
    );
    let rankings = Json::Array(
        ranked
            .ranks
            .iter()
            .map(|row| {
                json_object(vec![
                    ("symbol", Json::str(row.symbol.clone())),
                    ("rank", Json::uint(row.rank)),
                    ("score", Json::float(row.score)),
                    ("eligible", Json::bool(row.eligible)),
                    ("target_weight", Json::float(row.target_weight)),
                ])
            })
            .collect(),
    );
    let mut total = Dec::zero();
    for (_, weight) in &ranked.weights {
        total = total.add(&dec_f64(*weight)?, PREC);
    }
    let cash_weight = Dec::one().sub(&total, PREC).to_f64();
    let action = if execution == Some(scheduled.as_str()) {
        "rebalance"
    } else {
        "wait"
    };
    Ok(json_object(vec![
        ("action", Json::str(action)),
        ("signal_date", Json::str(signal)),
        ("execution_date", Json::str(scheduled)),
        ("target_weights", target_weights),
        ("cash_weight", Json::float(cash_weight)),
        ("rankings", rankings),
    ]))
}

fn observation(state: &State) -> PaperResult<Json> {
    let observed = as_of(state)?;
    let execution = if state.cursor < state.evaluation_dates.len() {
        Some(state.evaluation_dates[state.cursor].clone())
    } else {
        None
    };
    let index = state
        .snapshot
        .dates
        .iter()
        .position(|date| date == &observed)
        .ok_or_else(|| PaperError::value(format!("'{observed}' is not in list")))?;
    let start = index.saturating_sub(4);
    let mut rows = Vec::new();
    for date_index in start..=index {
        let mut bars_object = Vec::with_capacity(SYMBOLS.len());
        for (symbol_index, symbol) in SYMBOLS.iter().enumerate() {
            let mut columns = Vec::with_capacity(PRICE_COLUMNS.len());
            let raw_row = state.snapshot.row(symbol_index, date_index)?;
            for (column_index, column) in PRICE_COLUMNS.iter().enumerate() {
                let Some(cell) = raw_row.get(column_index) else {
                    break;
                };
                columns.push(((*column).to_string(), cell.clone()));
            }
            bars_object.push(((*symbol).to_string(), Json::Object(columns)));
        }
        rows.push(json_object(vec![
            ("date", Json::str(state.snapshot.dates[date_index].clone())),
            ("bars", Json::Object(bars_object)),
        ]));
    }
    let program_target = target(state, &observed, execution.as_deref())?;
    Ok(json_object(vec![
        ("as_of", Json::str(observed)),
        (
            "next_session_date",
            execution.map(Json::str).unwrap_or(Json::Null),
        ),
        ("price_basis", Json::str("hfq")),
        ("bars", Json::Array(rows)),
        ("program_target", program_target),
    ]))
}

fn account_view(state: &State, account: &Account, day: &str, prec: usize) -> PaperResult<Json> {
    let day_bars = bars(state, day)?;
    let cash = account.dec("cash")?;
    let initial = dec_json(
        state
            .initial_cash
            .as_ref()
            .ok_or_else(|| key_error("initial_cash"))?,
    )?;
    let mut values: Vec<Dec> = Vec::with_capacity(SYMBOLS.len());
    for (symbol_index, _) in SYMBOLS.iter().enumerate() {
        let position = dec_json(account.position(SYMBOLS[symbol_index])?)?;
        let close = bar_required(&day_bars[symbol_index], 3)?;
        values.push(position.mul(close, prec));
    }
    let mut total = Dec::zero();
    for value in &values {
        total = total.add(value, prec);
    }
    let equity = cash.add(&total, prec);
    for value in &values {
        ensure_finite(value)?;
    }
    ensure_finite(&total)?;
    ensure_finite(&equity)?;
    let mut positions = Vec::with_capacity(SYMBOLS.len());
    for symbol in SYMBOLS {
        positions.push((
            (*symbol).to_string(),
            Json::float(dec_json(account.position(symbol)?)?.to_f64()),
        ));
    }
    let mut actual_weights = Vec::with_capacity(SYMBOLS.len());
    for (symbol_index, symbol) in SYMBOLS.iter().enumerate() {
        let weight = if equity.is_zero() {
            0.0
        } else {
            div(&values[symbol_index], &equity, prec)?.to_f64()
        };
        actual_weights.push(((*symbol).to_string(), Json::float(weight)));
    }
    let net_value_ratio = div(&equity, &initial, prec)?;
    let total_return = net_value_ratio.sub(&Dec::one(), prec);
    ensure_finite(&net_value_ratio)?;
    ensure_finite(&total_return)?;
    let turnover = div(&account.dec("notional")?, &initial, prec)?;
    Ok(json_object(vec![
        ("as_of", Json::str(day)),
        ("cash", Json::float(cash.to_f64())),
        ("positions", Json::Object(positions)),
        ("equity", Json::float(equity.to_f64())),
        ("net_value", Json::float(net_value_ratio.to_f64())),
        ("total_return", Json::float(total_return.to_f64())),
        ("fees", Json::float(account.dec("fees")?.to_f64())),
        (
            "max_drawdown",
            Json::float(account.dec("max_drawdown")?.to_f64()),
        ),
        ("turnover", Json::float(turnover.to_f64())),
        (
            "turnover_definition",
            Json::str("cumulative absolute traded notional / initial cash"),
        ),
        ("actual_weights", Json::Object(actual_weights)),
    ]))
}

fn public(state: &State) -> PaperResult<Json> {
    let observed = as_of(state)?;
    let completed = state.cursor == state.evaluation_dates.len();
    let initial = dec_json(
        state
            .initial_cash
            .as_ref()
            .ok_or_else(|| key_error("initial_cash"))?,
    )?;
    let source = state
        .snapshot
        .source
        .clone()
        .ok_or_else(|| key_error("source"))?;
    let observation = observation(state)?;
    let account = account_view(state, &state.account, &observed, PREC)?;
    let benchmark = account_view(state, &state.benchmark, &observed, PREC)?;
    let last_step = state.trajectory.last().cloned().unwrap_or(Json::Null);
    Ok(json_object(vec![
        ("version", Json::int(STATE_VERSION)),
        ("session_id", Json::str(state.session_id.clone())),
        (
            "status",
            Json::str(if completed { "completed" } else { "active" }),
        ),
        ("snapshot_id", Json::str(state.snapshot_id.clone())),
        ("source", source),
        ("strategy_id", Json::str(STRATEGY_ID)),
        ("strategy_version", Json::int(STRATEGY_VERSION)),
        ("universe_version", Json::int(UNIVERSE_VERSION)),
        ("fee_bps", Json::int(FEE_BPS)),
        ("initial_cash", Json::float(initial.to_f64())),
        ("start", Json::str(state.evaluation_dates[0].clone())),
        (
            "training_cutoff",
            Json::str(state.evaluation_dates[0].clone()),
        ),
        ("completed_steps", Json::uint(state.cursor)),
        ("planned_steps", Json::uint(state.evaluation_dates.len())),
        ("attempt_count", Json::uint(state.trajectory.len())),
        ("observation", observation),
        ("account", account),
        ("benchmark", benchmark),
        (
            "benchmark_definition",
            Json::str(
                "equal-weight buy-and-hold from first execution, same fees and prior-close sizing",
            ),
        ),
        ("cash_benchmark_net_value", Json::float(1.0)),
        ("last_step", last_step),
        (
            "limitations",
            Json::Array(LIMITATIONS.iter().map(|text| Json::str(*text)).collect()),
        ),
    ]))
}

/// `create_session`: capture the complete fixed-universe hfq history; reveal only the prior
/// close. Provider failures become a safe symbol-level error; no session is created.
pub fn create_session(
    home: &Path,
    start: &str,
    end: &str,
    options: CreateOptions<'_>,
) -> PaperResult<Json> {
    let parse_result: PaperResult<(Date, Date)> = (|| {
        let first = parse_date_text(start)?;
        let requested_last = parse_date_text(end)?;
        Ok((first, requested_last))
    })();
    let (first, requested_last) = match parse_result {
        Ok(pair) => pair,
        Err(error) => {
            return Err(match error.class_name() {
                "TypeError" | "OverflowError" => {
                    PaperError::value("Invalid paper session parameters")
                }
                _ => error,
            })
        }
    };
    if format_date(first) != start || format_date(requested_last) != end {
        return Err(PaperError::value("Dates must use YYYY-MM-DD"));
    }
    if first > requested_last || date_to_days(requested_last) - date_to_days(first) > 366 * 6 {
        return Err(PaperError::value(
            "Paper date range must be ordered and at most six years",
        ));
    }
    let system_clock = SystemClock;
    let clock = options.clock.unwrap_or(&system_clock);
    let today = clock.now_utc().to_offset(MARKET_OFFSET_SECS).date();
    let today_days = date_to_days(today);
    let yesterday = days_to_date(today_days - 1)
        .ok_or_else(|| PaperError::value("Invalid paper session parameters"))?;
    let last = if requested_last < yesterday {
        requested_last
    } else {
        yesterday
    };
    if last < first {
        return Err(PaperError::value(
            "Paper sessions require completed historical days; today is excluded",
        ));
    }
    let cash = cash_decimal(&options.initial_cash)?;
    let million = Dec::from_i128(1_000_000_000);
    if !cash.gt(&Dec::zero()) || cash.gt(&million) {
        return Err(PaperError::value(
            "initial_cash must be positive and at most 1000000000",
        ));
    }
    // Calendar: injected or provider; validate_calendar semantics come from qagent-core.
    let raw_calendar: PaperResult<Vec<Date>> = match options.calendar {
        Some(dates) => Ok(dates.to_vec()),
        None => match options.provider {
            Some(provider) => provider.get_calendar().map_err(|error| {
                if error.class_name() == "TypeError" || error.class_name() == "OverflowError" {
                    PaperError::value("Invalid paper session parameters")
                } else {
                    error
                }
            }),
            None => Err(PaperError::value("Trading calendar unavailable")),
        },
    };
    let raw_calendar = raw_calendar?;
    let days = validate_calendar(&CalendarInput::from_dates(raw_calendar))?;
    let calendar_dates = days.dates().to_vec();
    if calendar_dates[0] > first || *calendar_dates.last().unwrap() <= last {
        return Err(PaperError::value(
            "Trading calendar must cover the requested range and its next session",
        ));
    }
    let evaluation: Vec<Date> = calendar_dates
        .iter()
        .copied()
        .filter(|date| *date >= first && *date <= last)
        .collect();
    if evaluation.is_empty() || evaluation.len() > MAX_SESSIONS {
        return Err(PaperError::value(
            "Paper date range must contain 1..1250 trading sessions",
        ));
    }
    let first_pos = days.get_loc(evaluation[0]).unwrap_or(0);
    let prior_schedule: Vec<(Date, Date)> = days
        .weekly_schedule()
        .into_iter()
        .filter(|(_, execution)| *execution <= evaluation[0])
        .collect();
    if first_pos < 1 || prior_schedule.is_empty() {
        return Err(PaperError::value("Insufficient weekly signal warmup"));
    }
    let last_signal = prior_schedule.last().unwrap().0;
    let warmup_pos_signed = days.get_loc(last_signal).unwrap_or(0) as i64 - LOOKBACK;
    if warmup_pos_signed < 0 {
        return Err(PaperError::value(
            "Insufficient 60-session weekly signal warmup",
        ));
    }
    let warmup_pos = warmup_pos_signed as usize;
    let final_pos = days.get_loc(*evaluation.last().unwrap()).unwrap_or(0);
    let expected: Vec<Date> = calendar_dates[warmup_pos..=final_pos].to_vec();
    if let Some(histories) = options.histories {
        if histories.len() != SYMBOLS.len()
            || SYMBOLS
                .iter()
                .any(|symbol| !histories.contains_key(*symbol))
        {
            return Err(PaperError::value(
                "Injected histories must cover the fixed ten ETF universe",
            ));
        }
    }
    if options.histories.is_none() && options.provider.is_none() {
        return Err(PaperError::value("Paper history provider unavailable"));
    }
    let provider_source = match options.history_source {
        HistorySource::Akshare => AKSHARE_SOURCE,
        HistorySource::Tencent => TENCENT_SOURCE,
    };
    let snapshot_source = if options.histories.is_some() {
        "injected historical fixture".to_string()
    } else {
        format!("{provider_source} + {CALENDAR_SOURCE}")
    };
    let expected_start = format_date(expected[0]);
    let expected_end = format_date(*expected.last().unwrap());
    let mut metadata: Vec<(String, Json)> = Vec::with_capacity(SYMBOLS.len());
    let mut price_rows: Vec<(String, Json)> = Vec::with_capacity(SYMBOLS.len());
    let mut typed_prices: Vec<Vec<Vec<Json>>> = Vec::with_capacity(SYMBOLS.len());
    for symbol in SYMBOLS {
        let outcome: PaperResult<(Vec<[f64; 5]>, String)> = (|| {
            let frame: HistoryInput = match options.histories {
                Some(histories) => {
                    let raw = histories
                        .get(symbol)
                        .ok_or_else(|| PaperError::value("missing injected history"))?;
                    let mut dates = Vec::new();
                    let mut rows = Vec::new();
                    for (index, date) in raw.dates.iter().enumerate() {
                        if *date >= expected[0] && *date <= *expected.last().unwrap() {
                            dates.push(*date);
                            rows.push(
                                *raw.rows
                                    .get(index)
                                    .ok_or_else(|| PaperError::value("misaligned history rows"))?,
                            );
                        }
                    }
                    HistoryInput {
                        dates,
                        rows,
                        adjust: raw.adjust.clone(),
                        source: raw.source.clone(),
                    }
                }
                None => {
                    let provider = options
                        .provider
                        .ok_or_else(|| PaperError::value("Paper history provider unavailable"))?;
                    provider.get_history(
                        options.history_source,
                        symbol,
                        &expected_start,
                        &expected_end,
                        "hfq",
                    )?
                }
            };
            if frame.adjust.as_deref().unwrap_or("hfq") != "hfq" {
                return Err(PaperError::value("non-hfq frame"));
            }
            if frame.dates.len() != frame.rows.len() {
                return Err(PaperError::value("misaligned history rows"));
            }
            let source_text = match &frame.source {
                Some(text) => text.clone(),
                None => default_metadata_source(options.histories.is_some(), provider_source),
            };
            let source_text: String = source_text.chars().take(200).collect();
            let values: Vec<Vec<f64>> = frame.rows.iter().map(|row| row.to_vec()).collect();
            let raw_index = RawIndex::from_dates(frame.dates.iter().copied());
            let columns: Vec<String> = PRICE_COLUMNS.iter().map(|name| name.to_string()).collect();
            let raw_frame = RawDateFrame::new(raw_index, columns, values)?;
            let checked = validate_frame(
                &FrameInput::from(raw_frame),
                &CalendarInput::from_dates(expected.iter().copied()),
                symbol,
            )?;
            let rows: Vec<[f64; 5]> = (0..checked.len())
                .map(|row| {
                    [
                        checked.open()[row],
                        checked.high()[row],
                        checked.low()[row],
                        checked.close()[row],
                        checked.volume()[row],
                    ]
                })
                .collect();
            Ok((rows, source_text))
        })();
        let (rows, source_text) = match outcome {
            Ok(value) => value,
            Err(_) => {
                return Err(PaperError::value(format!(
                "{symbol}: paper history unavailable, incomplete, or invalid; no session created"
            )))
            }
        };
        metadata.push((
            symbol.to_string(),
            json_object(vec![
                ("source", Json::str(source_text)),
                ("adjust", Json::str("hfq")),
            ]),
        ));
        price_rows.push((
            symbol.to_string(),
            Json::Array(
                rows.iter()
                    .map(|row| Json::Array(row.iter().map(|value| Json::float(*value)).collect()))
                    .collect(),
            ),
        ));
        typed_prices.push(
            rows.iter()
                .map(|row| row.iter().map(|value| Json::float(*value)).collect())
                .collect(),
        );
    }
    let expected_texts: Vec<String> = expected.iter().map(|date| format_date(*date)).collect();
    let calendar_start = warmup_pos;
    let calendar_end = (final_pos + 2).min(calendar_dates.len());
    let calendar_texts: Vec<String> = calendar_dates[calendar_start..calendar_end]
        .iter()
        .map(|date| format_date(*date))
        .collect();
    let snapshot_json = json_object(vec![
        ("strategy_id", Json::str(STRATEGY_ID)),
        ("strategy_version", Json::int(STRATEGY_VERSION)),
        ("universe_version", Json::int(UNIVERSE_VERSION)),
        ("price_basis", Json::str("hfq")),
        ("source", Json::str(snapshot_source.clone())),
        ("metadata", Json::Object(metadata)),
        ("dates", string_array(&expected_texts)),
        ("calendar", string_array(&calendar_texts)),
        ("columns", string_array(&PRICE_COLUMNS.map(str::to_string))),
        ("prices", Json::Object(price_rows)),
    ]);
    let snapshot_id = sha256_hex(&snapshot_json.canonical());
    let snapshot = Snapshot {
        raw: snapshot_json,
        source: Some(Json::str(snapshot_source.clone())),
        dates: expected_texts.clone(),
        calendar: calendar_texts,
        prices: typed_prices,
    };
    debug_assert_eq!(snapshot_id, new_snapshot_id(&snapshot));
    let session_id = match options.session_id {
        Some(value) => value.to_string(),
        None => uuid::Uuid::new_v4().simple().to_string(),
    };
    let account = Account::new(&cash);
    let state = State {
        version: Json::int(STATE_VERSION),
        session_id: session_id.clone(),
        snapshot,
        snapshot_id,
        initial_cash: Some(Json::str(cash.to_py_string())),
        evaluation_dates: evaluation.iter().map(|date| format_date(*date)).collect(),
        cursor: 0,
        account: account.clone(),
        benchmark: Account::new(&cash),
        trajectory: Vec::new(),
        extra: Vec::new(),
    };
    let encoded = encoded_state(&state)?;
    paper_folder(home, true)?;
    with_session_lock(home, &session_id, |path| {
        save_state(path, encoded.as_bytes())
    })?;
    public(&state)
}

fn default_metadata_source(injected: bool, provider_source: &str) -> String {
    if injected {
        "injected_synthetic".to_string()
    } else {
        provider_source.to_string()
    }
}

/// `status_session`: read only information already observed by this session.
pub fn status_session(home: &Path, session_id: &str) -> PaperResult<Json> {
    let path = session_path(home, session_id)?;
    let state = load_state(&path)?;
    public(&state)
}

/// `list_sessions`: summary rows for valid session files, oldest first, last 100.
pub fn list_sessions(home: &Path) -> PaperResult<Json> {
    let paths = list_state_files(home)?;
    let mut result: Vec<Json> = Vec::new();
    for path in paths {
        let Ok(state) = load_state(&path) else {
            continue;
        };
        let as_of_date = as_of(&state)?;
        let completed = state.cursor == state.evaluation_dates.len();
        result.push(json_object(vec![
            ("session_id", Json::str(state.session_id.clone())),
            (
                "status",
                Json::str(if completed { "completed" } else { "active" }),
            ),
            ("as_of", Json::str(as_of_date)),
            ("completed_steps", Json::uint(state.cursor)),
            ("planned_steps", Json::uint(state.evaluation_dates.len())),
            ("snapshot_id", Json::str(state.snapshot_id.clone())),
        ]));
    }
    if result.len() > 100 {
        result.drain(..result.len() - 100);
    }
    Ok(Json::Array(result))
}

/// `get_trajectory`: bounded, already-revealed audit rows including holds and failures.
pub fn get_trajectory(home: &Path, session_id: &str, limit: i64) -> PaperResult<Json> {
    if !(1..=MAX_TRACE_LIMIT).contains(&limit) {
        return Err(PaperError::value("trajectory limit must be 1..2000"));
    }
    let path = session_path(home, session_id)?;
    let state = load_state(&path)?;
    let as_of_date = as_of(&state)?;
    let take = (limit as usize).min(state.trajectory.len());
    let items: Vec<Json> = state.trajectory[state.trajectory.len() - take..].to_vec();
    Ok(json_object(vec![
        ("session_id", Json::str(session_id.to_string())),
        ("as_of", Json::str(as_of_date)),
        ("total_attempts", Json::uint(state.trajectory.len())),
        ("items", Json::Array(items)),
    ]))
}

struct ExecuteOutcome {
    orders: Vec<Json>,
    target_quantities: Vec<f64>,
    partial_or_unfilled: bool,
    fees: f64,
}

/// `_execute`: size all targets at one previous-close equity, then sell before buying, all at
/// the 40-digit step precision.
fn execute(
    account: &mut Account,
    previous: &[Vec<Option<Dec>>],
    opening: &[Vec<Option<Dec>>],
    weights: &[f64],
) -> PaperResult<ExecuteOutcome> {
    let prec = STEP_PREC;
    let mut cash = account.dec("cash")?;
    let mut positions: Vec<Dec> = Vec::with_capacity(SYMBOLS.len());
    for symbol in SYMBOLS {
        positions.push(dec_json(account.position(symbol)?)?);
    }
    let mut equity = cash.clone();
    for (symbol_index, position) in positions.iter().enumerate() {
        let close = bar_required(&previous[symbol_index], 3)?;
        equity = equity.add(&position.mul(close, prec), prec);
    }
    let mut desired: Vec<Dec> = Vec::with_capacity(SYMBOLS.len());
    for (symbol_index, weight) in weights.iter().enumerate() {
        let weight_dec = dec_f64(*weight)?;
        let numerator = weight_dec.mul(&equity, prec);
        let close = bar_required(&previous[symbol_index], 3)?;
        let target = div(&numerator, close, prec)?;
        desired.push(quantize_down(&target, UNIT_EXP, prec)?);
    }
    let fee = dec_str(FEE_TEXT)?;
    let one_plus_fee = Dec::one().add(&fee, prec);
    let zero = Dec::zero();
    let mut orders: Vec<Json> = Vec::new();
    let mut fees = Dec::zero();
    let mut notional = Dec::zero();
    for side in ["sell", "buy"] {
        for symbol_index in 0..SYMBOLS.len() {
            let delta = desired[symbol_index].sub(&positions[symbol_index], prec);
            if (side == "sell" && delta.ge(&zero)) || (side == "buy" && delta.le(&zero)) {
                continue;
            }
            let price = bar_required(&opening[symbol_index], 0)?.clone();
            let quantity = if side == "sell" {
                delta.negated()
            } else {
                let first = div(&cash, &price, prec)?;
                let budget = div(&first, &one_plus_fee, prec)?;
                if delta.le(&budget) {
                    delta.clone()
                } else {
                    budget
                }
            };
            let quantity = quantize_down(&quantity, UNIT_EXP, prec)?;
            if quantity.le(&zero) {
                continue;
            }
            let amount = quantity.mul(&price, prec);
            let cost = amount.mul(&fee, prec);
            if side == "sell" {
                positions[symbol_index] = positions[symbol_index].sub(&quantity, prec);
                let proceeds = amount.sub(&cost, prec);
                cash = cash.add(&proceeds, prec);
            } else {
                positions[symbol_index] = positions[symbol_index].add(&quantity, prec);
                let total = amount.add(&cost, prec);
                cash = cash.sub(&total, prec);
            }
            fees = fees.add(&cost, prec);
            notional = notional.add(&amount, prec);
            orders.push(json_object(vec![
                ("symbol", Json::str(SYMBOLS[symbol_index])),
                ("side", Json::str(side)),
                ("quantity", Json::float(quantity.to_f64())),
                ("price", Json::float(price.to_f64())),
                ("fees", Json::float(cost.to_f64())),
            ]));
        }
    }
    ensure_finite(&cash)?;
    ensure_finite(&fees)?;
    ensure_finite(&notional)?;
    for quantity in positions.iter().chain(desired.iter()) {
        ensure_finite(quantity)?;
    }
    if cash.is_negative() || positions.iter().any(|quantity| quantity.is_negative()) {
        return Err(PaperError::arithmetic("Paper account constraint violated"));
    }
    account.set("cash", Json::str(cash.to_py_string()));
    // Python rebuilds the whole positions dict from SYMBOLS (`account["positions"] = {s:
    // str(q) for s, q in positions.items()}`), so unknown position keys are dropped here
    // (kept by `_mark`/hold paths and by untouched raw fields).
    account.set(
        "positions",
        Json::Object(
            SYMBOLS
                .iter()
                .zip(positions.iter())
                .map(|(symbol, quantity)| {
                    ((*symbol).to_string(), Json::str(quantity.to_py_string()))
                })
                .collect(),
        ),
    );
    // N2: guard the cumulative add itself, not just this trade's fees/notional. With a
    // crafted huge stored `account.fees`/`notional`, Python raises `decimal.Overflow` at the
    // add (inside the step's try block); without this check the overflow marker would be
    // stringified into `"Infinity"` in the candidate account.
    let total_fees = account.dec("fees")?.add(&fees, prec);
    ensure_finite(&total_fees)?;
    account.set("fees", Json::str(total_fees.to_py_string()));
    let total_notional = account.dec("notional")?.add(&notional, prec);
    ensure_finite(&total_notional)?;
    account.set("notional", Json::str(total_notional.to_py_string()));
    let partial_or_unfilled = positions
        .iter()
        .enumerate()
        .any(|(index, quantity)| !quantity.eq_value(&desired[index]));
    Ok(ExecuteOutcome {
        orders,
        target_quantities: desired.iter().map(Dec::to_f64).collect(),
        partial_or_unfilled,
        fees: fees.to_f64(),
    })
}

/// `_mark`: mark the account at the execution close and update peak/drawdown (40-digit
/// precision inside `step_session`).
fn mark(account: &mut Account, day_bars: &[Vec<Option<Dec>>]) -> PaperResult<()> {
    let prec = STEP_PREC;
    let mut equity = account.dec("cash")?;
    for (symbol_index, symbol) in SYMBOLS.iter().enumerate() {
        let position = dec_json(account.position(symbol)?)?;
        let close = bar_required(&day_bars[symbol_index], 3)?;
        equity = equity.add(&position.mul(close, prec), prec);
    }
    ensure_finite(&equity)?;
    let old_peak = account.dec("peak_equity")?;
    let peak = Dec::max_value(&old_peak, &equity).clone();
    ensure_finite(&peak)?;
    account.set("peak_equity", Json::str(peak.to_py_string()));
    let old_drawdown = account.dec("max_drawdown")?;
    let ratio = div(&equity, &peak, prec)?;
    let new_drawdown = Dec::one().sub(&ratio, prec);
    ensure_finite(&new_drawdown)?;
    let drawdown = Dec::max_value(&old_drawdown, &new_drawdown).clone();
    account.set("max_drawdown", Json::str(drawdown.to_py_string()));
    Ok(())
}

fn valid_case_ids(ids: &[String]) -> bool {
    ids.len() <= 10
        && ids.iter().all(|id| {
            let count = id.chars().count();
            (1..=80).contains(&count)
                && id
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        })
}

fn validate_audit_context(context: &AuditContext) -> PaperResult<()> {
    let field_ok = |text: &str| {
        let count = text.chars().count();
        (1..=200).contains(&count) && text.chars().all(|ch| (ch as u32) >= 32)
    };
    if !(field_ok(&context.run_id) && field_ok(&context.model) && field_ok(&context.protocol_id)) {
        return Err(PaperError::value("Invalid trusted paper audit context"));
    }
    if context.prompt_version < 1 {
        return Err(PaperError::value("Invalid trusted paper prompt version"));
    }
    Ok(())
}

fn generation_json(audit: Option<&AuditContext>) -> Json {
    match audit {
        None => json_object(vec![("entrypoint", Json::str("direct"))]),
        Some(context) => Json::Object(vec![
            ("entrypoint".to_string(), Json::str("agent")),
            ("run_id".to_string(), Json::str(context.run_id.clone())),
            ("model".to_string(), Json::str(context.model.clone())),
            (
                "protocol_id".to_string(),
                Json::str(context.protocol_id.clone()),
            ),
            (
                "prompt_version".to_string(),
                Json::int(context.prompt_version),
            ),
        ]),
    }
}

fn is_iso_date_text(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
}

fn object_set(object: &mut Json, key: &str, value: Json) {
    if let Json::Object(entries) = object {
        if let Some(entry) = entries.iter_mut().find(|(existing, _)| existing == key) {
            entry.1 = value;
            return;
        }
        entries.push((key.to_string(), value));
    }
}

fn step_inner(home: &Path, session_id: &str, request: &StepRequest<'_>) -> PaperResult<Json> {
    // Validation before taking the lock, in the original order.
    if let Some(expected) = request.expected_as_of {
        if !is_iso_date_text(expected) {
            return Err(PaperError::value("Invalid trusted paper observation date"));
        }
    }
    if let Some(context) = request.audit_context {
        validate_audit_context(context)?;
    }
    let generation = generation_json(request.audit_context);
    with_session_lock(home, session_id, |path| {
        let mut state = load_state(path)?;
        if state.trajectory.len() >= MAX_ATTEMPTS {
            return Err(PaperError::value(
                "Paper session audit attempt limit reached",
            ));
        }
        let observed = as_of(&state)?;
        if let Some(expected) = request.expected_as_of {
            if expected != observed {
                let row = json_object(vec![
                    ("attempt", Json::uint(state.trajectory.len() + 1)),
                    ("step", Json::uint(state.cursor + 1)),
                    ("as_of", Json::str(expected.to_string())),
                    ("action", Json::str("invalid")),
                    ("outcome", Json::str("rejected_stale")),
                    ("advanced", Json::bool(false)),
                    ("decision_summary", Json::str("")),
                    ("case_ids", Json::Array(Vec::new())),
                    ("fills", Json::Array(Vec::new())),
                    ("generation", generation.clone()),
                    (
                        "error",
                        Json::str(
                            "Paper session changed after observation; start a new research run",
                        ),
                    ),
                ]);
                state.trajectory.push(row);
                let encoded = encoded_state(&state)?;
                save_state(path, encoded.as_bytes())?;
                return Err(PaperError::value(
                    "Paper session changed after observation; start a new research run",
                ));
            }
        }
        let before_observation = observation(&state)?;
        let before_account = account_view(&state, &state.account, &observed, PREC)?;
        let before = json_object(vec![
            ("observation", before_observation.clone()),
            ("account", before_account),
        ]);
        let summary_text = match request.summary {
            SummaryInput::Text(text) => Some(text),
            SummaryInput::NotText => None,
        };
        let summary_len = summary_text
            .map(|text| text.chars().count())
            .unwrap_or(usize::MAX);
        let summary_valid = summary_text.is_some() && summary_len <= MAX_SUMMARY;
        let safe_summary = if summary_valid {
            summary_text.unwrap_or("").to_string()
        } else {
            String::new()
        };
        let case_ids_valid = match request.case_ids {
            CaseIdsInput::Omitted => true,
            CaseIdsInput::Values(ids) => valid_case_ids(ids),
            CaseIdsInput::NotList => false,
        };
        let case_ids: Vec<Json> = match request.case_ids {
            CaseIdsInput::Values(ids) if case_ids_valid => {
                ids.iter().map(|id| Json::str(id.clone())).collect()
            }
            _ => Vec::new(),
        };
        let action_label = match request.action {
            ActionInput::Execute => "execute",
            ActionInput::Hold => "hold",
            ActionInput::Invalid => "invalid",
        };
        let mut row = json_object(vec![
            ("attempt", Json::uint(state.trajectory.len() + 1)),
            ("step", Json::uint(state.cursor + 1)),
            ("as_of", Json::str(observed.clone())),
            ("action", Json::str(action_label)),
            ("decision_summary", Json::str(safe_summary)),
            ("case_ids", Json::Array(case_ids)),
            ("input", before),
            ("generation", generation),
            ("outcome", Json::str("rejected")),
            ("fills", Json::Array(Vec::new())),
            ("advanced", Json::bool(false)),
        ]);
        let action_valid = matches!(request.action, ActionInput::Execute | ActionInput::Hold);
        if !action_valid || !summary_valid || !case_ids_valid {
            object_set(
                &mut row,
                "error",
                Json::str(
                    "Require execute/hold, a public summary of at most 600 characters, and at most 10 case IDs",
                ),
            );
        } else if state.cursor >= state.evaluation_dates.len() {
            object_set(&mut row, "outcome", Json::str("rejected_completed"));
            object_set(
                &mut row,
                "error",
                Json::str("Paper session is completed; no further step is available"),
            );
        } else {
            let attempt: PaperResult<(State, Json)> = (|| {
                let mut candidate = state.clone();
                let execution = candidate.evaluation_dates[candidate.cursor].clone();
                let previous = bars(&candidate, &observed)?;
                let opening = bars(&candidate, &execution)?;
                let target = before_observation.get("program_target").ok_or_else(|| {
                    PaperError::value("Paper session has no observable weekly signal")
                })?;
                let target_action = target.get_str("action").unwrap_or("wait");
                let weights = target_weights_from_json(target)?;
                let mut orders: Vec<Json> = Vec::new();
                let mut target_quantities: Option<Vec<f64>> = None;
                let mut partial_or_unfilled = false;
                let mut fees = 0.0f64;
                let outcome: &str;
                if request.action == ActionInput::Execute && target_action == "rebalance" {
                    if request.execute_failure.is_some() {
                        return Err(PaperError::new("RuntimeError", "injected execute failure"));
                    }
                    let result = execute(&mut candidate.account, &previous, &opening, &weights)?;
                    orders = result.orders;
                    target_quantities = Some(result.target_quantities);
                    partial_or_unfilled = result.partial_or_unfilled;
                    fees = result.fees;
                    outcome = "executed";
                } else if request.action == ActionInput::Hold {
                    outcome = "held";
                } else {
                    outcome = "no_rebalance";
                }
                if candidate.cursor == 0 {
                    let equal = div(
                        &Dec::one(),
                        &Dec::from_i128(SYMBOLS.len() as i128),
                        STEP_PREC,
                    )?;
                    let benchmark_weights = vec![equal.to_f64(); SYMBOLS.len()];
                    execute(
                        &mut candidate.benchmark,
                        &previous,
                        &opening,
                        &benchmark_weights,
                    )?;
                }
                mark(&mut candidate.account, &opening)?;
                mark(&mut candidate.benchmark, &opening)?;
                candidate.cursor += 1;
                let mut revealed_bars = Vec::with_capacity(SYMBOLS.len());
                for (symbol_index, symbol) in SYMBOLS.iter().enumerate() {
                    let mut columns = Vec::with_capacity(PRICE_COLUMNS.len());
                    for (column_index, column) in PRICE_COLUMNS.iter().enumerate() {
                        if let Some(value) = &opening[symbol_index][column_index] {
                            columns.push(((*column).to_string(), Json::float(value.to_f64())));
                        }
                    }
                    revealed_bars.push(((*symbol).to_string(), Json::Object(columns)));
                }
                let output = json_object(vec![
                    (
                        "account",
                        account_view(&candidate, &candidate.account, &execution, STEP_PREC)?,
                    ),
                    (
                        "benchmark",
                        account_view(&candidate, &candidate.benchmark, &execution, STEP_PREC)?,
                    ),
                ]);
                let mut new_row = row.clone();
                object_set(&mut new_row, "outcome", Json::str(outcome));
                object_set(&mut new_row, "advanced", Json::bool(true));
                object_set(&mut new_row, "execution_date", Json::str(execution));
                object_set(&mut new_row, "fills", Json::Array(orders));
                object_set(
                    &mut new_row,
                    "target_quantities",
                    match target_quantities {
                        Some(values) => target_weights_json(&values),
                        None => Json::Null,
                    },
                );
                object_set(&mut new_row, "fees", Json::float(fees));
                object_set(
                    &mut new_row,
                    "partial_or_unfilled",
                    Json::bool(partial_or_unfilled),
                );
                object_set(&mut new_row, "revealed_bars", Json::Object(revealed_bars));
                object_set(&mut new_row, "output", output);
                Ok((candidate, new_row))
            })();
            match attempt {
                Ok((candidate, new_row)) => {
                    state = candidate;
                    row = new_row;
                }
                Err(_) => {
                    object_set(&mut row, "outcome", Json::str("failed"));
                    object_set(&mut row, "advanced", Json::bool(false));
                    object_set(&mut row, "fills", Json::Array(Vec::new()));
                    object_set(
                        &mut row,
                        "error",
                        Json::str("Paper execution failed; state did not advance"),
                    );
                }
            }
        }
        state.trajectory.push(row);
        let encoded = encoded_state(&state)?;
        save_state(path, encoded.as_bytes())?;
        public(&state)
    })
}

fn target_weights_json(values: &[f64]) -> Json {
    Json::Object(
        SYMBOLS
            .iter()
            .enumerate()
            .map(|(index, symbol)| ((*symbol).to_string(), Json::float(values[index])))
            .collect(),
    )
}

/// `step_session`: reveal one next open/close after execute/hold; rejected actions and
/// completed-session calls are audited without moving the cursor. On an execution failure the
/// entire candidate account is discarded.
pub fn step_session(
    home: &Path,
    session_id: &str,
    action: &str,
    decision_summary: &str,
    case_ids: Option<&[String]>,
    options: &StepOptions<'_>,
) -> PaperResult<Json> {
    let request = StepRequest {
        action: ActionInput::from_label(action),
        summary: SummaryInput::Text(decision_summary),
        case_ids: match case_ids {
            Some(ids) => CaseIdsInput::Values(ids),
            None => CaseIdsInput::Omitted,
        },
        audit_context: options.audit_context,
        expected_as_of: options.expected_as_of,
        execute_failure: options.execute_failure,
    };
    step_inner(home, session_id, &request)
}

#[derive(Clone, Debug, Default)]
pub struct StepOptions<'a> {
    pub expected_as_of: Option<&'a str>,
    pub audit_context: Option<&'a AuditContext>,
    /// Test injection mirroring Python's `patch("qagent.paper._execute", side_effect=...)`.
    pub execute_failure: Option<&'a str>,
}

/// Untyped-input entrypoint used by the differential driver.
pub fn step_request(home: &Path, session_id: &str, request: &StepRequest<'_>) -> PaperResult<Json> {
    step_inner(home, session_id, request)
}
