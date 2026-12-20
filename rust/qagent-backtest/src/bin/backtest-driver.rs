//! Fixture driver for the Python differential harness and the golden test.
//!
//! Usage: `backtest-driver < tests/fixtures/cases.json` prints one result JSON object per
//! case on stdout (exit 0); malformed fixture files print to stderr and exit 1.
//!
//! The driver only decodes synthetic fixture data into the typed crate API (and supplies
//! synthetic `BacktestProvider`/`MemoryStore` implementations); all validation, hashing,
//! target generation, simulation and metric arithmetic runs in the library.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::process::ExitCode;

use jiff::civil::{Date, Time};
use qagent_core::{
    is_json_integer_token, CalendarInput, FrameInput, PyInt, RawDateFrame, RawIndex, RawTimestamp,
    SymbolFrame,
};
use qagent_data::time::{parse_py_date, MARKET_OFFSET};
use qagent_data::PyDateTime;
use serde_json::Value;

use qagent_backtest::json::DumpOptions;
use qagent_backtest::{
    run_backtest, simulate, BacktestError, BacktestProvider, BacktestRequest, History, Json,
    MemoryStore, PyNumber, StoreContext,
};

const OHLCV: [&str; 5] = ["Open", "High", "Low", "Close", "Volume"];

fn main() -> ExitCode {
    let mut input = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut input) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    let parsed: Value = match serde_json::from_str(&input) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("fixture JSON: {error}");
            return ExitCode::FAILURE;
        }
    };
    let cases: Vec<Value> = match &parsed {
        Value::Array(items) => items.clone(),
        Value::Object(map) => match map.get("cases") {
            Some(Value::Array(items)) => items.clone(),
            _ => {
                eprintln!("fixture JSON: expected a `cases` array");
                return ExitCode::FAILURE;
            }
        },
        _ => {
            eprintln!("fixture JSON: expected an object or array");
            return ExitCode::FAILURE;
        }
    };
    let mut output = String::new();
    for case in &cases {
        match run_case(case) {
            Ok(line) => match line.dumps(DumpOptions::compact_output()) {
                Ok(text) => {
                    output.push_str(&text);
                    output.push('\n');
                }
                Err(error) => {
                    eprintln!("output JSON: {error}");
                    return ExitCode::FAILURE;
                }
            },
            Err(error) => {
                let name = case
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("<unnamed>");
                eprintln!("case {name}: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    print!("{output}");
    ExitCode::SUCCESS
}

fn run_case(case: &Value) -> Result<Json, String> {
    let name = string_field(case, "name")?;
    let kind = string_field(case, "kind")?;
    match kind {
        "simulate" => run_simulate_case(name, case),
        "run" => run_run_case(name, case),
        "split" => run_split_case(name, case),
        other => Err(format!("unknown case kind `{other}`")),
    }
}

fn string_field<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string field `{key}`"))
}

fn error_json(error: &BacktestError) -> Json {
    Json::object(vec![
        ("class", Json::str(error.class_name())),
        ("message", Json::str(error.message())),
    ])
}

fn null() -> Json {
    Json::Null
}

/// Python `float(value)` for fixture cells, with `"NaN"`/`"Infinity"`/`"-Infinity"` tags.
fn decode_f64(value: &Value) -> Result<f64, String> {
    match value {
        Value::Number(number) => {
            let token = number.to_string();
            if is_json_integer_token(&token) {
                PyInt::parse(&token)
                    .and_then(|int| int.to_f64())
                    .ok_or_else(|| format!("numeric value out of f64 range: {token}"))
            } else {
                token
                    .parse::<f64>()
                    .map_err(|_| format!("invalid float `{token}`"))
            }
        }
        Value::Bool(flag) => Ok(if *flag { 1.0 } else { 0.0 }),
        Value::String(text) => match text.as_str() {
            "NaN" => Ok(f64::NAN),
            "Infinity" => Ok(f64::INFINITY),
            "-Infinity" => Ok(f64::NEG_INFINITY),
            other => other
                .trim()
                .parse::<f64>()
                .map_err(|_| format!("invalid numeric string `{other}`")),
        },
        other => Err(format!("unsupported numeric value `{other}`")),
    }
}

fn decode_py_number(value: &Value) -> Result<PyNumber, String> {
    match value {
        Value::Number(number) => {
            let token = number.to_string();
            if is_json_integer_token(&token) {
                Ok(PyNumber::Int(
                    PyInt::parse(&token).ok_or_else(|| format!("invalid integer `{token}`"))?,
                ))
            } else {
                Ok(PyNumber::Float(
                    token
                        .parse::<f64>()
                        .map_err(|_| format!("invalid float `{token}`"))?,
                ))
            }
        }
        Value::String(text) => match text.as_str() {
            "NaN" => Ok(PyNumber::Float(f64::NAN)),
            "Infinity" => Ok(PyNumber::Float(f64::INFINITY)),
            "-Infinity" => Ok(PyNumber::Float(f64::NEG_INFINITY)),
            other => Err(format!("unsupported numeric tag `{other}`")),
        },
        other => Err(format!("unsupported numeric value `{other}`")),
    }
}

fn decode_i64(value: &Value, what: &str) -> Result<i64, String> {
    match value {
        Value::Number(number) => {
            let token = number.to_string();
            if is_json_integer_token(&token) {
                token
                    .parse::<i64>()
                    .map_err(|_| format!("{what} out of i64 range: {token}"))
            } else {
                Err(format!(
                    "{what} must be an integer for the typed API, got {token}"
                ))
            }
        }
        _ => Err(format!("{what} must be an integer")),
    }
}

fn decode_matrix(value: &Value, what: &str) -> Result<Vec<Vec<f64>>, String> {
    let rows = value
        .as_array()
        .ok_or_else(|| format!("`{what}` must be an array"))?;
    rows.iter()
        .map(|row| {
            let cells = row
                .as_array()
                .ok_or_else(|| format!("`{what}` row must be an array"))?;
            cells.iter().map(decode_f64).collect()
        })
        .collect()
}

fn decode_columns(value: Option<&Value>, default: &[&str]) -> Result<Vec<String>, String> {
    match value {
        None => Ok(default.iter().map(|name| (*name).to_string()).collect()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| "column names must be strings".to_string())
            })
            .collect(),
        Some(_) => Err("`columns` must be an array".to_string()),
    }
}

fn parse_offset(text: &str) -> Result<i32, String> {
    let bytes = text.as_bytes();
    if bytes.len() < 3 {
        return Err(format!("invalid offset `{text}`"));
    }
    let sign = match bytes[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return Err(format!("invalid offset `{text}`")),
    };
    let rest = &text[1..];
    let (hours, minutes) = if let Some((h, m)) = rest.split_once(':') {
        (h, m)
    } else if rest.len() == 4 {
        (&rest[..2], &rest[2..])
    } else {
        return Err(format!("invalid offset `{text}`"));
    };
    let hours: i32 = hours
        .parse()
        .map_err(|_| format!("invalid offset `{text}`"))?;
    let minutes: i32 = minutes
        .parse()
        .map_err(|_| format!("invalid offset `{text}`"))?;
    Ok(sign * (hours * 3600 + minutes * 60))
}

fn parse_time_part(text: &str) -> Result<Time, String> {
    let (clock, fraction) = match text.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (text, None),
    };
    let parts: Vec<&str> = clock.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return Err(format!("invalid time `{text}`"));
    }
    let hour: i8 = parts[0]
        .parse()
        .map_err(|_| format!("invalid time `{text}`"))?;
    let minute: i8 = parts[1]
        .parse()
        .map_err(|_| format!("invalid time `{text}`"))?;
    let second: i8 = if parts.len() == 3 {
        parts[2]
            .parse()
            .map_err(|_| format!("invalid time `{text}`"))?
    } else {
        0
    };
    let mut nanos: i32 = 0;
    if let Some(fraction) = fraction {
        if fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(format!("invalid time `{text}`"));
        }
        let mut digits: String = fraction.chars().take(9).collect();
        while digits.len() < 9 {
            digits.push('0');
        }
        nanos = digits
            .parse()
            .map_err(|_| format!("invalid time `{text}`"))?;
    }
    Time::new(hour, minute, second, nanos).map_err(|_| format!("invalid time `{text}`"))
}

/// Python/pandas-ish raw timestamp for the fixture conventions: `NaT`, `YYYY-MM-DD`,
/// `YYYY-MM-DDTHH:MM[:SS[.ffffff]]`, optional `Z` or `±HH:MM` offset.
fn parse_raw_timestamp(text: &str) -> Result<RawTimestamp, String> {
    if text == "NaT" {
        return Ok(RawTimestamp::NaT);
    }
    let (date_part, time_part) = match text.find(['T', ' ']) {
        Some(index) => (&text[..index], Some(&text[index + 1..])),
        None => (text, None),
    };
    let date: Date =
        parse_py_date(date_part).map_err(|error| format!("invalid date `{date_part}`: {error}"))?;
    let Some(time_text) = time_part else {
        return Ok(RawTimestamp::midnight(date));
    };
    let (time_only, offset) = if let Some(stripped) = time_text.strip_suffix('Z') {
        (stripped, Some(0))
    } else if let Some(index) = time_text.rfind(['+', '-']) {
        (
            &time_text[..index],
            Some(parse_offset(&time_text[index..])?),
        )
    } else {
        (time_text, None)
    };
    let time = parse_time_part(time_only)?;
    match offset {
        Some(seconds) => Ok(RawTimestamp::zoned(date, time, seconds)),
        None => Ok(RawTimestamp::naive(date, time)),
    }
}

fn encode_error(error: &BacktestError) -> Json {
    error_json(error)
}

fn check_error(spec: &Value) -> Result<Option<BacktestError>, String> {
    let Some(error) = spec.get("error") else {
        return Ok(None);
    };
    if error.is_null() {
        return Ok(None);
    }
    let class = string_field(error, "class")?;
    let message = string_field(error, "message")?;
    Ok(Some(BacktestError::new(class, message)))
}

fn decode_attrs(value: Option<&Value>) -> Result<Vec<(String, Json)>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(key, item)| {
                Json::from_serde_tagged(item)
                    .map(|decoded| (key.clone(), decoded))
                    .map_err(|error| error.to_string())
            })
            .collect(),
        Some(_) => Err("`attrs` must be an object".to_string()),
    }
}

// ---------------------------------------------------------------------------------------
// simulate cases
// ---------------------------------------------------------------------------------------

fn symbol_frame(spec: &Value, what: &str) -> Result<SymbolFrame, String> {
    let dates = spec
        .get("dates")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("`{what}.dates` must be an array"))?;
    let mut index = Vec::with_capacity(dates.len());
    for item in dates {
        let text = item
            .as_str()
            .ok_or_else(|| format!("`{what}.dates` must contain strings"))?;
        match parse_raw_timestamp(text)? {
            RawTimestamp::Naive(stamp) => index.push(stamp),
            RawTimestamp::NaT => return Err(format!("`{what}.dates` contains NaT")),
            RawTimestamp::Zoned { .. } => {
                return Err(format!("`{what}.dates` must be timezone-naive"))
            }
        }
    }
    let columns = decode_columns(spec.get("columns"), &[])?;
    let values = decode_matrix(
        spec.get("values")
            .ok_or_else(|| format!("`{what}.values` missing"))?,
        &format!("{what}.values"),
    )?;
    SymbolFrame::new(index, columns, values).map_err(|error| error.to_string())
}

fn run_simulate_case(name: &str, case: &Value) -> Result<Json, String> {
    let close = symbol_frame(case.get("close").ok_or("`close` missing")?, "close")?;
    let opening = symbol_frame(case.get("opening").ok_or("`opening` missing")?, "opening")?;
    let targets = symbol_frame(case.get("targets").ok_or("`targets` missing")?, "targets")?;
    let initial_cash = decode_py_number(case.get("initial_cash").ok_or("`initial_cash` missing")?)?;
    let fee = decode_f64(case.get("fee").ok_or("`fee` missing")?)?;
    let (result, error) = match simulate(&close, &opening, &targets, &initial_cash, fee) {
        Ok((metrics, detail)) => (
            Json::object(vec![
                ("summary", metrics.to_json()),
                ("details", detail.to_json()),
            ]),
            null(),
        ),
        Err(error) => (null(), error_json(&error)),
    };
    Ok(Json::object(vec![
        ("name", Json::str(name)),
        ("kind", Json::str("simulate")),
        ("result", result),
        ("error", error),
    ]))
}

// ---------------------------------------------------------------------------------------
// split cases
// ---------------------------------------------------------------------------------------

fn run_split_case(name: &str, case: &Value) -> Result<Json, String> {
    let ns = case
        .get("ns")
        .and_then(Value::as_array)
        .ok_or("`ns` must be an array")?;
    let mut splits = Vec::with_capacity(ns.len());
    for item in ns {
        let n = item
            .as_u64()
            .ok_or("`ns` entries must be non-negative integers")? as usize;
        splits.push(Json::object(vec![
            ("n", Json::Int(n.to_string())),
            (
                "split",
                Json::Int(qagent_backtest::split_index(n).to_string()),
            ),
        ]));
    }
    Ok(Json::object(vec![
        ("name", Json::str(name)),
        ("kind", Json::str("split")),
        ("splits", Json::Array(splits)),
    ]))
}

// ---------------------------------------------------------------------------------------
// run_backtest cases
// ---------------------------------------------------------------------------------------

enum ProviderCalendar {
    Ready(CalendarInput),
    Failed(BacktestError),
}

enum ProviderHistory {
    Ready(History),
    Failed(BacktestError),
}

struct CaseProvider {
    today: Date,
    calendar: ProviderCalendar,
    histories: HashMap<String, ProviderHistory>,
    calls: RefCell<Vec<Json>>,
}

impl BacktestProvider for CaseProvider {
    fn market_today(&self) -> Date {
        self.today
    }

    fn get_calendar(&self) -> Result<CalendarInput, BacktestError> {
        self.calls
            .borrow_mut()
            .push(Json::object(vec![("api", Json::str("get_calendar"))]));
        match &self.calendar {
            ProviderCalendar::Ready(calendar) => Ok(calendar.clone()),
            ProviderCalendar::Failed(error) => Err(error.clone()),
        }
    }

    fn get_history(
        &self,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> Result<History, BacktestError> {
        self.calls.borrow_mut().push(Json::object(vec![
            ("api", Json::str("get_history")),
            ("symbol", Json::str(symbol)),
            ("start", Json::str(start)),
            ("end", Json::str(end)),
            ("adjust", Json::str(adjust)),
        ]));
        match self.histories.get(symbol) {
            Some(ProviderHistory::Ready(history)) => Ok(history.clone()),
            Some(ProviderHistory::Failed(error)) => Err(error.clone()),
            None => Err(BacktestError::value(format!(
                "fixture: no history for {symbol}"
            ))),
        }
    }
}

fn decode_calendar_spec(spec: &Value) -> Result<ProviderCalendar, String> {
    if let Some(error) = check_error(spec)? {
        return Ok(ProviderCalendar::Failed(error));
    }
    let kind = string_field(spec, "kind")?;
    match kind {
        "datetime" => {
            let values = spec
                .get("values")
                .and_then(Value::as_array)
                .ok_or("calendar.values must be an array")?;
            let entries = values
                .iter()
                .map(|item| {
                    let text = item.as_str().ok_or("calendar.value must be a string")?;
                    parse_raw_timestamp(text)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(ProviderCalendar::Ready(CalendarInput::from_raw(entries)))
        }
        "not_datetime_index" => Ok(ProviderCalendar::Ready(CalendarInput::NotDatetimeIndex)),
        other => Err(format!("unknown calendar kind `{other}`")),
    }
}

fn decode_history_spec(spec: &Value) -> Result<ProviderHistory, String> {
    if let Some(error) = check_error(spec)? {
        return Ok(ProviderHistory::Failed(error));
    }
    let index_spec = spec.get("index").ok_or("history `index` missing")?;
    let values = decode_matrix(
        spec.get("values").ok_or("history `values` missing")?,
        "history values",
    )?;
    let columns = decode_columns(spec.get("columns"), &OHLCV)?;
    let raw_index = match string_field(index_spec, "kind")? {
        "datetime" => {
            let entries = index_spec
                .get("values")
                .and_then(Value::as_array)
                .ok_or("history index.values must be an array")?
                .iter()
                .map(|item| {
                    let text = item
                        .as_str()
                        .ok_or("history index entry must be a string")?;
                    parse_raw_timestamp(text)
                })
                .collect::<Result<Vec<_>, _>>()?;
            RawIndex::from_raw(entries)
        }
        "not_datetime_index" => RawIndex::NotDatetimeIndex,
        other => return Err(format!("unknown history index kind `{other}`")),
    };
    let raw = RawDateFrame::new(raw_index, columns, values).map_err(|error| error.to_string())?;
    let attrs = decode_attrs(spec.get("attrs"))?;
    Ok(ProviderHistory::Ready(History {
        frame: FrameInput::DataFrame(raw),
        attrs,
    }))
}

fn decode_provider(case: &Value) -> Result<CaseProvider, String> {
    let now_text = string_field(case, "now")?;
    let now = PyDateTime::from_iso(&now_text.replace('Z', "+00:00"))
        .ok_or_else(|| format!("invalid `now` timestamp `{now_text}`"))?;
    let today = now.to_offset(MARKET_OFFSET).date();
    let provider = case.get("provider").ok_or("`provider` missing")?;
    let calendar = decode_calendar_spec(
        provider
            .get("calendar")
            .ok_or("provider.calendar missing")?,
    )?;
    let mut histories = HashMap::new();
    if let Some(map) = provider.get("histories").and_then(Value::as_object) {
        for (symbol, spec) in map {
            histories.insert(symbol.clone(), decode_history_spec(spec)?);
        }
    }
    Ok(CaseProvider {
        today,
        calendar,
        histories,
        calls: RefCell::new(Vec::new()),
    })
}

struct RunArgs {
    request: BacktestRequest,
}

fn decode_run_args(case: &Value, overrides: &Value) -> Result<RunArgs, String> {
    let pick = |key: &str| -> Result<Value, String> {
        if let Some(value) = overrides.get(key) {
            return Ok(value.clone());
        }
        case.get(key)
            .cloned()
            .ok_or_else(|| format!("missing run argument `{key}`"))
    };
    let symbols_value = pick("symbols")?;
    let symbols = symbols_value
        .as_array()
        .ok_or("`symbols` must be an array (typed API)")?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_string)
                .ok_or_else(|| "symbols must be strings (typed API)".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let start = pick("start")?;
    let start = start
        .as_str()
        .ok_or("`start` must be a string")?
        .to_string();
    let end = pick("end")?;
    let end = end.as_str().ok_or("`end` must be a string")?.to_string();
    let lookback = decode_i64(&pick("lookback")?, "lookback")?;
    let top_k = decode_i64(&pick("top_k")?, "top_k")?;
    let rebalance = pick("rebalance")?;
    let rebalance = rebalance
        .as_str()
        .ok_or("`rebalance` must be a string (typed API)")?
        .to_string();
    let initial_cash = decode_py_number(&pick("initial_cash")?)?;
    Ok(RunArgs {
        request: BacktestRequest {
            symbols,
            start,
            end,
            lookback,
            top_k,
            rebalance,
            initial_cash,
        },
    })
}

fn experiment_sort_key(experiment: &Json) -> String {
    let sort_options = DumpOptions {
        sort_keys: true,
        compact: true,
        allow_nan: true,
    };
    let text = |key: &str| -> String {
        experiment
            .get(key)
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string()
    };
    let canonical = |key: &str| -> String {
        experiment
            .get(key)
            .and_then(|value| value.dumps(sort_options).ok())
            .unwrap_or_default()
    };
    let viewed = matches!(
        experiment.get("holdout_previously_viewed"),
        Some(Json::Bool(true))
    );
    format!(
        "{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}",
        text("status"),
        if viewed { "1" } else { "0" },
        text("snapshot_id"),
        text("holdout_start"),
        text("holdout_end"),
        canonical("params"),
        canonical("result"),
    )
}

fn normalized_experiment(experiment: &qagent_backtest::StoredExperiment) -> Json {
    Json::object(vec![
        ("status", Json::str(experiment.status.clone())),
        (
            "snapshot_id",
            experiment
                .snapshot_id
                .as_deref()
                .map(|id| Json::str(id.to_string()))
                .unwrap_or(Json::Null),
        ),
        (
            "holdout_start",
            experiment
                .holdout_start
                .as_deref()
                .map(|date| Json::str(date.to_string()))
                .unwrap_or(Json::Null),
        ),
        (
            "holdout_end",
            experiment
                .holdout_end
                .as_deref()
                .map(|date| Json::str(date.to_string()))
                .unwrap_or(Json::Null),
        ),
        (
            "holdout_previously_viewed",
            Json::Bool(experiment.holdout_previously_viewed),
        ),
        ("params", experiment.params.clone()),
        ("result", experiment.result.clone()),
    ])
}

fn run_run_case(name: &str, case: &Value) -> Result<Json, String> {
    let provider = decode_provider(case)?;
    let store_enabled = matches!(case.get("store"), Some(Value::Bool(true)));
    let runs: Vec<Value> = match case.get("runs") {
        None | Some(Value::Null) => vec![Value::Object(serde_json::Map::new())],
        Some(Value::Array(items)) => items.clone(),
        Some(_) => return Err("`runs` must be an array".to_string()),
    };
    let mut memory_store = MemoryStore::new();
    let run_id = "fixture-run";
    let mut run_results: Vec<Json> = Vec::with_capacity(runs.len());
    for overrides in &runs {
        let args = decode_run_args(case, overrides)?;
        let outcome = if store_enabled {
            run_backtest(
                &provider,
                &args.request,
                Some(StoreContext {
                    store: &mut memory_store,
                    run_id,
                }),
            )
        } else {
            run_backtest(&provider, &args.request, None)
        };
        let (result, error) = match outcome {
            Ok(result) => (result, null()),
            Err(error) => (null(), encode_error(&error)),
        };
        run_results.push(Json::object(vec![("result", result), ("error", error)]));
    }

    let mut experiments: Vec<Json> = if store_enabled {
        memory_store
            .experiments()
            .iter()
            .map(normalized_experiment)
            .collect()
    } else {
        Vec::new()
    };
    experiments.sort_by_key(experiment_sort_key);
    let mut store_snapshots: Vec<String> = if store_enabled {
        memory_store.snapshot_ids()
    } else {
        Vec::new()
    };
    store_snapshots.sort();

    let calls = provider.calls.borrow().clone();
    Ok(Json::object(vec![
        ("name", Json::str(name)),
        ("kind", Json::str("run")),
        ("runs", Json::Array(run_results)),
        ("experiments", Json::Array(experiments)),
        (
            "store_snapshots",
            Json::Array(store_snapshots.into_iter().map(Json::Str).collect()),
        ),
        ("calls", Json::Array(calls)),
    ]))
}
