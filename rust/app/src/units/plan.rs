//! `allocation`, `plan` and `review`: the Python CLI's `_direct_plan` path wired onto the
//! typed `rust/qagent-planning` calculation and the `rust/qagent-data` / `rust/store` ports.
//!
//! Behaviour follows `src/qagent/cli.py` (`_direct_plan`, `_position`, `write_report`, `main`)
//! and `src/qagent/planning.py`: a run row is created before any input validation, failures mark
//! it `failed` with `{"error": <Python class name>}` and print `错误: <clean(detail)>` to stderr
//! (exit 1), success stores the cleaned result, writes `reports/<run_id>.md` (Windows CRLF text
//! file) and prints the cleaned report plus the `运行: ...` line. `status` is `partial` for
//! `data_blocked`/`quotes_blocked`/`needs_input`/`expired` plans and for non-`success` reviews
//! (exit 1); otherwise `completed` (exit 0).
//!
//! Only the argument shapes mirrored here are claimed; anything else returns `None` from
//! [`parse`] so `main.rs` falls back to the original argparse/Python path.

use std::ffi::OsString;
use std::io::ErrorKind as IoErrorKind;
use std::path::Path;
use std::process::ExitCode;

use qagent_planning::model::{PlanStatus, ReviewStatus};
use qagent_planning::time::MarketTime;
use qagent_planning::{
    MarketData, Out, Plan, Portfolio, Review, persist_plan, plan_rebalance, render_plan,
    validate_portfolio,
};
use serde_json::{Map, Number, Value};
use store::{Store, StoreError};

use super::commands::{format_error, redaction_keys};
use super::fixture::{self, Fixture};
use super::market::{self, Market, StoreSnapshot};

/// `_position` failure text (also reused for arguments whose integer fields are not Python ints).
pub const POSITION_FORMAT_ERROR: &str =
    "--position 格式为 CODE:QUANTITY:AVAILABLE，例如 510300:1000:1000";
const INVALID_RUN_ID: &str = "无效的运行 ID";

#[derive(Debug, Clone, PartialEq)]
pub struct PlanArgs {
    pub cash: f64,
    pub positions: Vec<String>,
    pub fee_bps: f64,
    pub min_fee: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Allocation,
    Plan(PlanArgs),
    Review(String),
}

/// Python's `argparse` treats a lone `-` as positional; other leading dashes are option-like.
pub(super) fn positional(word: &str) -> bool {
    word == "-" || !word.starts_with('-')
}

/// `argparse`'s `_negative_number_matcher` (`^-\d+$|^-\d*\.\d+$`): only these `-`-prefixed
/// tokens are accepted as an option value (or positional) instead of being treated as an
/// option. Python's `\d` matches every Unicode `Nd` decimal digit, so `-５` / `-.５` qualify
/// while `-²` / `-½` do not.
pub(super) fn negative_number(word: &str) -> bool {
    let Some(rest) = word.strip_prefix('-') else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    let decimal = super::pynum::is_decimal;
    if rest.chars().all(decimal) {
        return true;
    }
    match rest.split_once('.') {
        Some((whole, fraction)) => {
            whole.chars().all(decimal) && !fraction.is_empty() && fraction.chars().all(decimal)
        }
        None => false,
    }
}

/// Parses one recorded command shape; `None` means "not claimed, run the original".
pub fn parse(command: &str, args: &[OsString]) -> Option<Request> {
    let words: Vec<&str> = args.iter().map(|arg| arg.to_str()).collect::<Option<_>>()?;
    match command {
        "allocation" if words.is_empty() => Some(Request::Allocation),
        "review" => match words.as_slice() {
            [id] if positional(id) => Some(Request::Review((*id).to_string())),
            ["--", id] => Some(Request::Review((*id).to_string())),
            [id, "--"] if positional(id) => Some(Request::Review((*id).to_string())),
            _ => None,
        },
        "plan" => parse_plan(&words),
        _ => None,
    }
}

fn parse_plan(words: &[&str]) -> Option<Request> {
    let mut cash: Option<f64> = None;
    let mut positions: Vec<String> = Vec::new();
    let mut fee_bps = 5.0_f64;
    let mut min_fee = 5.0_f64;
    let mut index = 0usize;
    while index < words.len() {
        let word = words[index];
        let (name, inline) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (word, None),
        };
        if !matches!(name, "--cash" | "--position" | "--fee-bps" | "--min-fee") {
            // Includes `--`, unknown/abbreviated options, `--help` and bare positionals:
            // argparse handles those (and their exit-2 usage text) in the original.
            return None;
        }
        let value: &str;
        if let Some(inline) = inline {
            value = inline;
            index += 1;
        } else {
            let next = *words.get(index + 1)?;
            // `--opt value`: argparse only takes a `-`-prefixed token as the value when it is a
            // negative number; otherwise it is an option (missing value / unrecognized).
            if next.starts_with('-') && !negative_number(next) {
                return None;
            }
            value = next;
            index += 2;
        }
        match name {
            "--cash" => cash = Some(parse_float_arg(value)?),
            "--fee-bps" => fee_bps = parse_float_arg(value)?,
            "--min-fee" => min_fee = parse_float_arg(value)?,
            "--position" => positions.push(value.to_string()),
            _ => return None,
        }
    }
    let cash = cash?;
    Some(Request::Plan(PlanArgs {
        cash,
        positions,
        fee_bps,
        min_fee,
    }))
}

/// `argparse type=float`: Python `float(...)` spellings (whitespace, underscores, Unicode
/// digits, `inf`/`nan`, hex rejected) are claimed; anything wider falls back to Python.
/// Non-finite values are claimed and rejected by `validate_portfolio` with the original message.
pub(super) fn parse_float_arg(value: &str) -> Option<f64> {
    match super::pynum::float(value) {
        super::pynum::Parsed::Value(number) => Some(number),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PyInt {
    /// A syntactically valid Python `int` (saturated at the `i64` bounds; out-of-range values
    /// fail `validate_portfolio`'s `<= 10**10` bound either way).
    Value(i64),
    /// Not a valid Python `int` (`_position` raises the format `ValueError`).
    Invalid,
}

/// Python `int(text)`: surrounding whitespace, optional sign, Unicode decimal digits with
/// single underscores between digits. Valid integers outside `i64` saturate (they are rejected
/// by `validate_portfolio`'s range checks); anything Python's `int` rejects (including
/// non-`Nd` numeric characters) is `Invalid`.
fn parse_py_int(text: &str) -> PyInt {
    match super::pynum::int(text) {
        super::pynum::IntResult::Value(value) => PyInt::Value(value),
        super::pynum::IntResult::Big { negative } => {
            PyInt::Value(if negative { i64::MIN } else { i64::MAX })
        }
        super::pynum::IntResult::Invalid => PyInt::Invalid,
    }
}

/// `Value` for an argparse `float` argument. Non-finite floats become the `$num` marker the
/// typed validator decodes (`{"$num": "NaN"}` etc.), so `validate_portfolio` returns the
/// original `必须为有限的非负数` error instead of a serde_json failure.
fn float_value(value: f64) -> Value {
    if let Some(number) = Number::from_f64(value) {
        return Value::Number(number);
    }
    let tag = if value.is_nan() {
        "NaN"
    } else if value.is_sign_negative() {
        "-Infinity"
    } else {
        "Infinity"
    };
    let mut map = Map::new();
    map.insert("$num".to_string(), Value::String(tag.to_string()));
    Value::Object(map)
}

#[derive(Debug, Clone)]
struct PositionArg {
    symbol: String,
    quantity: i64,
    available_quantity: i64,
}

/// `[_position(p) for p in args.position]`.
fn parse_positions(raw_positions: &[String]) -> Result<Vec<PositionArg>, StoreError> {
    let mut parsed = Vec::with_capacity(raw_positions.len());
    for raw in raw_positions {
        let parts: Vec<&str> = raw.split(':').collect();
        if parts.len() != 3 {
            return Err(StoreError::value(POSITION_FORMAT_ERROR));
        }
        let quantity = match parse_py_int(parts[1]) {
            PyInt::Value(value) => value,
            PyInt::Invalid => {
                return Err(StoreError::value(POSITION_FORMAT_ERROR));
            }
        };
        let available_quantity = match parse_py_int(parts[2]) {
            PyInt::Value(value) => value,
            PyInt::Invalid => {
                return Err(StoreError::value(POSITION_FORMAT_ERROR));
            }
        };
        parsed.push(PositionArg {
            symbol: parts[0].to_string(),
            quantity,
            available_quantity,
        });
    }
    Ok(parsed)
}

/// `validate_portfolio({"cash": ..., "positions": [...], "fee_bps": ..., "min_fee": ...})`.
fn build_portfolio(args: &PlanArgs, now: Option<&MarketTime>) -> Result<Portfolio, StoreError> {
    let parsed = parse_positions(&args.positions)?;
    let mut positions = Vec::with_capacity(parsed.len());
    for position in parsed {
        let mut row = Map::new();
        row.insert("symbol".to_string(), Value::String(position.symbol));
        row.insert(
            "quantity".to_string(),
            Value::Number(Number::from(position.quantity)),
        );
        row.insert(
            "available_quantity".to_string(),
            Value::Number(Number::from(position.available_quantity)),
        );
        positions.push(Value::Object(row));
    }
    let mut value = Map::new();
    value.insert("cash".to_string(), float_value(args.cash));
    value.insert("positions".to_string(), Value::Array(positions));
    value.insert("fee_bps".to_string(), float_value(args.fee_bps));
    value.insert("min_fee".to_string(), float_value(args.min_fee));
    validate_portfolio(&Value::Object(value), now).map_err(planning_to_store)
}

/// Planning error -> front-door error (`ValueError` keeps its message for `错误:`; other classes
/// render their class name, matching `main`'s `detail = str(exc) if isinstance(...)`).
pub fn planning_to_store(error: qagent_planning::PlanningError) -> StoreError {
    StoreError::new(error.kind().as_str(), error.message())
}

/// `Out` (Python JSON tree with int/float distinction) -> `serde_json::Value` for the store.
/// Saturated 128-bit integers outside `i64`/`u64` are outside the declared plan domain.
fn out_to_value(out: &Out) -> Result<Value, StoreError> {
    Ok(match out {
        Out::Null => Value::Null,
        Out::Bool(flag) => Value::Bool(*flag),
        Out::Int(value) => {
            if let Ok(small) = i64::try_from(*value) {
                Value::Number(Number::from(small))
            } else if let Ok(large) = u64::try_from(*value) {
                Value::Number(Number::from(large))
            } else {
                return Err(StoreError::new(
                    "OverflowError",
                    "int too large to convert to SQLite INTEGER",
                ));
            }
        }
        Out::Float(value) => Value::Number(Number::from_f64(*value).ok_or_else(|| {
            StoreError::value("Out of range float values are not JSON compliant")
        })?),
        Out::Str(text) => Value::String(text.clone()),
        Out::List(items) => Value::Array(
            items
                .iter()
                .map(out_to_value)
                .collect::<Result<Vec<_>, _>>()?,
        ),
        Out::Map(entries) => {
            let mut map = Map::new();
            for (key, item) in entries {
                map.insert(key.clone(), out_to_value(item)?);
            }
            Value::Object(map)
        }
    })
}

/// `clean(result["report"])`: JSON-encode the string, redact configured keys/`sk-` tokens,
/// decode back (identical to `commands::format_error`'s detail cleaning).
fn clean_text(text: &str, keys: &[String]) -> String {
    super::output::clean_text(text, keys)
}

/// `clean(result)`: JSON (`default` separators) -> redact -> JSON, as `agent.clean`.
fn clean_result(result: &Value, keys: &[String]) -> Result<Value, StoreError> {
    super::output::clean_value(result, keys)
}

/// `type(exc).__name__`: the class basename stored in a failed run's `{"error": ...}`.
pub(super) fn class_basename(error: &StoreError) -> String {
    error
        .class
        .rsplit('.')
        .next()
        .unwrap_or(&error.class)
        .to_string()
}

pub(super) fn failed_result(error: &StoreError) -> Value {
    let mut map = Map::new();
    map.insert("error".to_string(), Value::String(class_basename(error)));
    Value::Object(map)
}

/// The bytes `Path.write_text(text, encoding="utf-8")` writes on this platform (Windows text
/// mode translates `\n` to `\r\n`; the original reports are `\n`-only Markdown).
pub(super) fn text_file_bytes(text: &str) -> Vec<u8> {
    #[cfg(windows)]
    {
        let mut bytes = Vec::with_capacity(text.len() + 8);
        for &byte in text.as_bytes() {
            if byte == b'\n' {
                bytes.extend_from_slice(b"\r\n");
            } else {
                bytes.push(byte);
            }
        }
        bytes
    }
    #[cfg(not(windows))]
    {
        text.as_bytes().to_vec()
    }
}

/// The original `os`/`pathlib` error class names for the report directory/file operations.
pub(super) fn io_error(error: std::io::Error) -> StoreError {
    let class = match error.kind() {
        IoErrorKind::PermissionDenied => "PermissionError",
        IoErrorKind::NotFound => "FileNotFoundError",
        IoErrorKind::AlreadyExists => "FileExistsError",
        _ => "OSError",
    };
    StoreError::new(class, error.to_string())
}

/// `write_report(home, result, display=True)`: validate the run id, write
/// `reports/<run_id>.md`, then print the cleaned report and the `运行:` line.
pub(super) fn write_report(home: &Path, result: &Value, keys: &[String]) -> Result<(), StoreError> {
    let folder = home.join("reports");
    std::fs::create_dir_all(&folder).map_err(io_error)?;
    let run_id = match result.get("run_id") {
        Some(Value::String(id)) => id.clone(),
        Some(other) => format!("{other}"),
        None => return Err(StoreError::new("KeyError", "'run_id'")),
    };
    if run_id.is_empty()
        || !run_id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        return Err(StoreError::value(INVALID_RUN_ID));
    }
    let report = match result.get("report") {
        Some(Value::String(text)) => text.clone(),
        Some(other) => format!("{other}"),
        None => return Err(StoreError::new("KeyError", "'report'")),
    };
    let cleaned = clean_text(&report, keys);
    let path = folder.join(format!("{run_id}.md"));
    std::fs::write(&path, text_file_bytes(&cleaned)).map_err(io_error)?;
    // `output(result["report"])` then `print(f"\n运行: {run_id} | {result['status']} | {path}")`
    super::output::write_stdout(&cleaned);
    let status = match result.get("status") {
        Some(Value::String(text)) => text.as_str(),
        _ => "",
    };
    super::output::write_stdout(&format!("\n运行: {run_id} | {status} | {}", path.display()));
    Ok(())
}

/// `_direct_plan`'s `store.finish_run(run_id, clean(result), status=status)` + `write_report`.
fn finish_and_report(
    store: &mut Store,
    home: &Path,
    run_id: &str,
    status: &str,
    result: &Value,
    keys: &[String],
) -> Result<(), StoreError> {
    store.finish_run(run_id.to_string(), result.clone(), status.to_string())?;
    write_report(home, result, keys)
}

/// `f"## 原方案价格核对\n\n原运行：{id}\n\n{note}\n\n"` + optional table + warnings.
fn render_review(run_id: &str, reviewed: &Review) -> String {
    let mut report = format!(
        "## 原方案价格核对\n\n原运行：{run_id}\n\n{}\n\n",
        reviewed.note
    );
    if !reviewed.data.is_empty() {
        report.push_str(
            "| 标的 | 原参考价 | 最新可得价 | 价格变化 | 报价时间 |\n| --- | ---: | ---: | ---: | --- |\n",
        );
        for row in &reviewed.data {
            let quote_time = if row.quote_time.is_empty() {
                "未知"
            } else {
                row.quote_time.as_str()
            };
            report.push_str(&format!(
                "| {} | {:.3} | {:.3} | {:.2}% | {} |\n",
                row.symbol,
                row.reference_price,
                row.latest_price,
                row.price_change * 100.0,
                quote_time
            ));
        }
    }
    let warnings: Vec<String> = reviewed
        .warnings
        .iter()
        .map(|text| format!("- {text}"))
        .collect();
    report.push('\n');
    report.push_str(&warnings.join("\n"));
    report
}

fn allocation_result(
    plan: &Plan,
    run_id: &str,
    keys: &[String],
) -> Result<(String, Value), StoreError> {
    let status = match plan.status {
        PlanStatus::DataBlocked
        | PlanStatus::QuotesBlocked
        | PlanStatus::NeedsInput
        | PlanStatus::Expired => "partial",
        PlanStatus::AllocationReady | PlanStatus::PlanReady => "completed",
    };
    let report = render_plan(plan).map_err(planning_to_store)?;
    let plan_value = out_to_value(&plan.to_out())?;
    let mut result = Map::new();
    result.insert("run_id".to_string(), Value::String(run_id.to_string()));
    result.insert("status".to_string(), Value::String(status.to_string()));
    result.insert("report".to_string(), Value::String(report));
    result.insert("action_plans".to_string(), Value::Array(vec![plan_value]));
    let cleaned = clean_result(&Value::Object(result), keys)?;
    Ok((status.to_string(), cleaned))
}

/// Runs one claimed request against `home` (the run row and report side effects included).
pub fn run(request: Request, home: &Path) -> ExitCode {
    let fixture = match fixture::load_from_env() {
        Ok(fixture) => fixture,
        Err(error) => return fail(&error),
    };
    let keys = redaction_keys();
    let mut store = match fixture::open_store(home, fixture.as_ref()) {
        Ok(store) => store,
        Err(error) => return fail(&error),
    };
    let (question, kind) = question_kind(&request);
    let run_id = match store.create_run(question, kind) {
        Ok(run_id) => run_id,
        Err(error) => return fail(&error),
    };
    match execute_body(&request, &mut store, fixture.as_ref(), &run_id, &keys) {
        Ok((status, result)) => {
            match finish_and_report(&mut store, home, &run_id, &status, &result, &keys) {
                Ok(()) => ExitCode::from(if status == "completed" { 0 } else { 1 }),
                Err(error) => {
                    let _ = store.finish_run(run_id.as_str(), failed_result(&error), "failed");
                    fail(&error)
                }
            }
        }
        Err(error) => {
            let _ = store.finish_run(run_id.as_str(), failed_result(&error), "failed");
            fail(&error)
        }
    }
}

fn question_kind(request: &Request) -> (String, &'static str) {
    match request {
        Request::Allocation => ("allocation".to_string(), "allocation"),
        Request::Plan(_) => ("plan".to_string(), "plan"),
        Request::Review(id) => (format!("review {id}").trim().to_string(), "review"),
    }
}

fn execute_body(
    request: &Request,
    store: &mut Store,
    fixture: Option<&Fixture>,
    run_id: &str,
    keys: &[String],
) -> Result<(String, Value), StoreError> {
    let now = match fixture {
        Some(fixture) => Some(fixture.market_time()?),
        None => None,
    };
    let mut market = Market::new(fixture)?;
    match request {
        Request::Review(id) => {
            let reviewed =
                market::review(store, id, now.as_ref(), &mut market).map_err(planning_to_store)?;
            let status = if reviewed.status == ReviewStatus::Success {
                "completed"
            } else {
                "partial"
            };
            let report = render_review(id, &reviewed);
            let review_value = out_to_value(&reviewed.to_out())?;
            let mut result = Map::new();
            result.insert("run_id".to_string(), Value::String(run_id.to_string()));
            result.insert("status".to_string(), Value::String(status.to_string()));
            result.insert("report".to_string(), Value::String(report));
            result.insert("review".to_string(), review_value.clone());
            result.insert("plan_reviews".to_string(), Value::Array(vec![review_value]));
            let cleaned = clean_result(&Value::Object(result), keys)?;
            Ok((status.to_string(), cleaned))
        }
        Request::Allocation | Request::Plan(_) => {
            let portfolio = match request {
                Request::Plan(args) => Some(build_portfolio(args, now.as_ref())?),
                _ => None,
            };
            let mut plan = plan_rebalance(
                portfolio.as_ref(),
                None,
                now.as_ref(),
                &mut market as &mut dyn MarketData,
            )
            .map_err(planning_to_store)?;
            {
                let mut snapshot_store = StoreSnapshot { store };
                persist_plan(&mut snapshot_store, &mut plan).map_err(planning_to_store)?;
            }
            allocation_result(&plan, run_id, keys)
        }
    }
}

fn fail(error: &StoreError) -> ExitCode {
    super::output::write_stderr(&format_error(error, &redaction_keys()));
    ExitCode::from(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use qagent_planning::model::ReviewRow;

    fn words(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn parse_claims_only_the_mirrored_shapes() {
        assert_eq!(parse("allocation", &[]), Some(Request::Allocation));
        assert_eq!(parse("allocation", &words(&["--x"])), None);
        assert_eq!(parse("allocation", &words(&["extra"])), None);
        assert_eq!(
            parse("review", &words(&["old-run"])),
            Some(Request::Review("old-run".into()))
        );
        assert_eq!(
            parse("review", &words(&["-"])),
            Some(Request::Review("-".into()))
        );
        assert_eq!(parse("review", &words(&["-x"])), None);
        assert_eq!(
            parse("review", &words(&["--", "old-run"])),
            Some(Request::Review("old-run".into()))
        );
        assert_eq!(
            parse("review", &words(&["old-run", "--"])),
            Some(Request::Review("old-run".into()))
        );
        assert_eq!(
            parse("review", &words(&["--", "--help"])),
            Some(Request::Review("--help".into()))
        );
        assert_eq!(parse("review", &words(&["a", "b"])), None);
        assert_eq!(parse("review", &[]), None);
        assert_eq!(parse("plan", &words(&["--cash"])), None);
        assert_eq!(parse("plan", &words(&["--cash", "abc"])), None);
        assert_eq!(parse("plan", &words(&["--cash", "100", "--bad"])), None);
        assert_eq!(parse("plan", &words(&["--", "--cash", "100"])), None);
        assert_eq!(
            parse("plan", &words(&["--cash", "1", "--position", "a"])),
            Some(Request::Plan(PlanArgs {
                cash: 1.0,
                positions: vec!["a".into()],
                fee_bps: 5.0,
                min_fee: 5.0,
            }))
        );
        assert_eq!(
            parse(
                "plan",
                &words(&[
                    "--cash=1e3",
                    "--position=510300:100:100",
                    "--fee-bps",
                    "2.5",
                    "--min-fee=1"
                ])
            ),
            Some(Request::Plan(PlanArgs {
                cash: 1000.0,
                positions: vec!["510300:100:100".into()],
                fee_bps: 2.5,
                min_fee: 1.0,
            }))
        );
        // Negative numeric values are values for argparse; `-inf`/unknown options fall back.
        assert_eq!(
            parse("plan", &words(&["--cash", "-5", "--fee-bps", "-.5"])),
            Some(Request::Plan(PlanArgs {
                cash: -5.0,
                positions: vec![],
                fee_bps: -0.5,
                min_fee: 5.0,
            }))
        );
        assert_eq!(parse("plan", &words(&["--cash", "-inf"])), None);
        assert!(parse("plan", &words(&["--cash=-inf"])).is_some());
        assert_eq!(parse("plan", &words(&["--cash", "100", "extra"])), None);
        // Unicode decimal digits map like ASCII digits in Python int().
        assert_eq!(
            parse(
                "plan",
                &words(&["--cash", "10", "--position", "510300:١٢:١٢"])
            ),
            Some(Request::Plan(PlanArgs {
                cash: 10.0,
                positions: vec!["510300:١٢:١٢".into()],
                fee_bps: 5.0,
                min_fee: 5.0,
            }))
        );
    }

    #[test]
    fn python_int_subset_matches_expected_forms() {
        assert_eq!(parse_py_int("100"), PyInt::Value(100));
        assert_eq!(parse_py_int("  -1_000 "), PyInt::Value(-1000));
        assert_eq!(parse_py_int("+7"), PyInt::Value(7));
        assert_eq!(parse_py_int("1__0"), PyInt::Invalid);
        assert_eq!(parse_py_int("1_"), PyInt::Invalid);
        assert_eq!(parse_py_int("_1"), PyInt::Invalid);
        assert_eq!(parse_py_int("x"), PyInt::Invalid);
        assert_eq!(parse_py_int(""), PyInt::Invalid);
        assert_eq!(
            parse_py_int("99999999999999999999999999"),
            PyInt::Value(i64::MAX)
        );
        assert_eq!(parse_py_int("١٢"), PyInt::Value(12));
        assert_eq!(parse_py_int("１２"), PyInt::Value(12));
        assert_eq!(parse_py_int("1_2"), PyInt::Value(12));
        // Numeric characters outside Unicode `Nd` are Python `ValueError`s.
        for bad in ["²", "½", "Ⅷ", "①", "四"] {
            assert_eq!(parse_py_int(bad), PyInt::Invalid, "{bad}");
        }
        assert_eq!(
            parse_py_int(&"9".repeat(super::super::pynum::PY_INT_MAX_STR_DIGITS)),
            PyInt::Value(i64::MAX)
        );
        assert_eq!(
            parse_py_int(&"9".repeat(super::super::pynum::PY_INT_MAX_STR_DIGITS + 1)),
            PyInt::Invalid
        );
    }

    #[test]
    fn negative_number_matches_argparse_pattern() {
        for good in [
            "-5",
            "-0",
            "-.5",
            "-5.25",
            "-５",
            "-.５",
            "-١٢",
            "-𝟙𝟚",
            "-１２.３",
        ] {
            assert!(negative_number(good), "{good}");
        }
        for bad in [
            "-", "-x", "-5.", "-inf", "--cash", "-5e3", "-²", "-½", "-Ⅷ", "-①", "-四",
        ] {
            assert!(!negative_number(bad), "{bad}");
        }
    }

    #[test]
    fn review_report_matches_the_original_layout() {
        let reviewed = Review {
            status: ReviewStatus::Success,
            run_id: "old-run".into(),
            note: "说明".into(),
            data: vec![ReviewRow {
                symbol: "510300".into(),
                reference_price: 2.0,
                latest_price: 2.2,
                price_change: 0.1,
                quote_time: "2026-09-22T10:00:00+08:00".into(),
            }],
            plan_id: Some("p".into()),
            original_action: Some("rebalance".into()),
            warnings: vec!["w1".into()],
            source: None,
            fetched_at: None,
        };
        assert_eq!(
            render_review("old-run", &reviewed),
            concat!(
                "## 原方案价格核对\n\n原运行：old-run\n\n说明\n\n",
                "| 标的 | 原参考价 | 最新可得价 | 价格变化 | 报价时间 |\n",
                "| --- | ---: | ---: | ---: | --- |\n",
                "| 510300 | 2.000 | 2.200 | 10.00% | 2026-09-22T10:00:00+08:00 |\n",
                "\n- w1"
            )
        );
        let no_reference = Review {
            status: ReviewStatus::NoReference,
            run_id: "old-run".into(),
            note: "没有".into(),
            data: Vec::new(),
            plan_id: None,
            original_action: None,
            warnings: Vec::new(),
            source: None,
            fetched_at: None,
        };
        assert_eq!(
            render_review("old-run", &no_reference),
            "## 原方案价格核对\n\n原运行：old-run\n\n没有\n\n\n"
        );
    }

    #[test]
    fn out_converts_with_int_float_distinction() {
        let out = Out::Map(vec![
            ("i".into(), Out::Int(0)),
            ("f".into(), Out::Float(0.0)),
            ("s".into(), Out::str("中文")),
            ("l".into(), Out::List(vec![Out::Float(1e-7)])),
        ]);
        assert_eq!(
            out_to_value(&out).unwrap(),
            serde_json::json!({"i": 0, "f": 0.0, "s": "中文", "l": [1e-7]})
        );
        assert!(
            out_to_value(&Out::Int(i128::MAX)).is_err(),
            "integers outside i64/u64 are outside the declared domain"
        );
    }

    #[test]
    fn class_basename_matches_python_exception_names() {
        assert_eq!(class_basename(&StoreError::value("x")), "ValueError");
        assert_eq!(
            class_basename(&StoreError::new("sqlite3.OperationalError", "x")),
            "OperationalError"
        );
        assert_eq!(
            class_basename(&StoreError::new("KeyError", "'action'")),
            "KeyError"
        );
    }
}
