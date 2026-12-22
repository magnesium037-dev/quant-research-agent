//! `qagent backtest`: the original `cli.py` backtest branch wired onto `rust/qagent-backtest`
//! (simulation + snapshot/experiment orchestration) and `rust/qagent-data` (injectable market
//! provider), with `rust/store` as the experiment store.
//!
//! Mirror of `src/qagent/cli.py` L412-422 + `agent.backtest_report` / `write_report`:
//! a `backtest` run row is created first, `run_backtest` records the snapshot and experiment
//! (failures included), the cleaned result is stored on the run, `reports/<run_id>.md` is
//! written (CRLF on Windows) and stdout gets the cleaned Markdown report plus the `运行:` line.
//! All errors print `错误: <clean(detail)>` to stderr and exit 1.
//!
//! Only the argument shapes mirrored here are claimed; anything else returns `None` from
//! [`parse`] so `main.rs` falls back to the original argparse/Python path.

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

use qagent_backtest::{
    BacktestError, BacktestRequest, DumpOptions, ExperimentStore, Json as BacktestJson,
    MarketDataProvider, PyNumber, StoreContext, run_backtest,
};
use serde_json::{Map, Value};
use store::{Store, StoreError};

use super::commands::{format_error, redaction_keys};
use super::fixture;
use super::output::{redact, render_output};
use super::plan::{failed_result, negative_number, parse_float_arg, write_report};

/// `run_backtest`'s default `initial_cash` is Python `int` 100000; `--initial-cash` (argparse
/// `type=float`) always arrives as `float`.
const DEFAULT_INITIAL_CASH: i64 = 100_000;

#[derive(Debug, Clone, PartialEq)]
pub struct BacktestArgs {
    pub symbols: Vec<String>,
    pub start: String,
    pub end: String,
    pub lookback: i64,
    pub top_k: i64,
    pub rebalance: String,
    pub initial_cash: PyNumber,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Backtest(BacktestArgs),
}

/// Parses one recorded command shape; `None` means "not claimed, run the original".
pub fn parse(command: &str, args: &[OsString]) -> Option<Request> {
    if command != "backtest" {
        return None;
    }
    let words: Vec<&str> = args.iter().map(|arg| arg.to_str()).collect::<Option<_>>()?;
    parse_words(&words)
}

fn parse_words(words: &[&str]) -> Option<Request> {
    let mut symbols: Option<Vec<String>> = None;
    let mut start: Option<String> = None;
    let mut end: Option<String> = None;
    let mut lookback = 60_i64;
    let mut top_k = 2_i64;
    let mut rebalance = "weekly".to_string();
    let mut initial_cash = PyNumber::int(DEFAULT_INITIAL_CASH);
    let mut index = 0usize;
    while index < words.len() {
        let word = words[index];
        if !word.starts_with('-') || word == "-" {
            // Bare positionals are argparse errors; `-` is not one of the six options either.
            return None;
        }
        let (name, inline) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (word, None),
        };
        match name {
            "--symbols" => {
                if let Some(inline) = inline {
                    // `--symbols=CODE` supplies exactly one value (`nargs="+"` with `=`).
                    symbols = Some(vec![inline.to_string()]);
                    index += 1;
                } else {
                    let mut values = Vec::new();
                    index += 1;
                    while index < words.len() {
                        let candidate = words[index];
                        // Stop at option-like tokens (`-` alone and negative numbers are
                        // positional for argparse; leave those shapes to the original).
                        if candidate.starts_with('-') {
                            break;
                        }
                        values.push(candidate.to_string());
                        index += 1;
                    }
                    if values.is_empty() {
                        return None;
                    }
                    symbols = Some(values);
                }
            }
            "--start" | "--end" | "--lookback" | "--top-k" | "--rebalance" | "--initial-cash" => {
                let value: &str;
                if let Some(inline) = inline {
                    value = inline;
                    index += 1;
                } else {
                    let next = *words.get(index + 1)?;
                    if next.starts_with('-') && !negative_number(next) {
                        return None;
                    }
                    value = next;
                    index += 2;
                }
                match name {
                    "--start" => start = Some(value.to_string()),
                    "--end" => end = Some(value.to_string()),
                    "--lookback" => lookback = parse_choice_int(value, &[20, 60, 120])?,
                    "--top-k" => top_k = parse_choice_int(value, &[1, 2])?,
                    "--rebalance" => {
                        if value != "daily" && value != "weekly" {
                            return None;
                        }
                        rebalance = value.to_string();
                    }
                    "--initial-cash" => {
                        // argparse `type=float`: claim only forms Rust parses identically;
                        // Python-specific forms (underscores, whitespace) fall back.
                        initial_cash = PyNumber::Float(parse_float_arg(value)?);
                    }
                    _ => return None,
                }
            }
            // Unknown option, `--`, help, or an abbreviated option: the original parser owns it.
            _ => return None,
        }
    }
    Some(Request::Backtest(BacktestArgs {
        symbols: symbols?,
        start: start?,
        end: end?,
        lookback,
        top_k,
        rebalance,
        initial_cash,
    }))
}

/// argparse `type=int` + `choices`: only values the Rust integer parser accepts *and* that are
/// one of the choices are claimed; anything else (invalid int, out-of-choices, non-ASCII
/// digits) stays with Python's argparse error/exit 2.
fn parse_choice_int(value: &str, choices: &[i64]) -> Option<i64> {
    match super::pynum::int(value) {
        super::pynum::IntResult::Value(parsed) if choices.contains(&parsed) => Some(parsed),
        _ => None,
    }
}

/// `Store` as `run_backtest`'s `ExperimentStore` (the two SQLite methods it calls).
///
/// Values cross the boundary as `serde_json::Value`; Python's int/float distinction is kept by
/// serializing the backtest `Json` tree with `json.dumps`-compatible text and parsing it back
/// (and conversely `Json::from_serde`). Errors keep the store's Python class and message so
/// `run_backtest`'s failure recording and the CLI's `错误:` detail stay exact.
struct StoreExperiments<'a> {
    store: &'a mut Store,
}

impl ExperimentStore for StoreExperiments<'_> {
    fn save_snapshot(&mut self, payload: &BacktestJson) -> Result<String, BacktestError> {
        let value = json_to_serde(payload)?;
        self.store.save_snapshot(value).map_err(store_to_backtest)
    }

    fn record_experiment(
        &mut self,
        run_id: &str,
        params: &BacktestJson,
        snapshot_id: Option<&str>,
        result: BacktestJson,
    ) -> Result<BacktestJson, BacktestError> {
        let run_id = Value::String(run_id.to_string());
        let params = json_to_serde(params)?;
        let snapshot_id = snapshot_id
            .map(|id| Value::String(id.to_string()))
            .unwrap_or(Value::Null);
        let result = json_to_serde(&result)?;
        let experiment = self
            .store
            .record_experiment(run_id, params, snapshot_id, result)
            .map_err(store_to_backtest)?;
        let recorded = experiment.get("result").cloned().unwrap_or(Value::Null);
        BacktestJson::from_serde(&recorded)
    }
}

fn store_to_backtest(error: StoreError) -> BacktestError {
    BacktestError::new(error.class, error.message)
}

fn backtest_to_store(error: BacktestError) -> StoreError {
    StoreError::new(error.class_name(), error.message())
}

/// `json.dumps(value, ensure_ascii=False, allow_nan=False)` (default separators) -> `Value`.
fn json_to_serde(value: &BacktestJson) -> Result<Value, BacktestError> {
    let text = value.dumps(DumpOptions {
        sort_keys: false,
        compact: false,
        allow_nan: false,
    })?;
    serde_json::from_str(&text)
        .map_err(|error| BacktestError::new("json.JSONDecodeError", error.to_string()))
}

/// `agent.clean(value)` for a backtest `Json` tree: serialize, redact, parse back.
fn clean_backtest(value: &BacktestJson, keys: &[String]) -> Result<Value, StoreError> {
    let text = value
        .dumps(DumpOptions {
            sort_keys: false,
            compact: false,
            allow_nan: false,
        })
        .map_err(backtest_to_store)?;
    let redacted = redact(&text, keys);
    serde_json::from_str(&redacted)
        .map_err(|error| StoreError::new("json.JSONDecodeError", error.to_string()))
}

/// `backtest_report(result)`: `# 组合实验` + `clean(experiment_summary(result))` pretty JSON.
/// `experiment_summary` drops the `details` key; the report is built from the cleaned result
/// because `clean(result)` already succeeded for `finish_run`.
fn backtest_report(result: &Value, keys: &[String]) -> Result<String, StoreError> {
    let Value::Object(map) = result else {
        return Err(StoreError::new(
            "AttributeError",
            format!(
                "'{}' object has no attribute 'items'",
                store::pyvalue::py_type_name(result)
            ),
        ));
    };
    let mut summary = Map::new();
    for (key, value) in map {
        if key != "details" {
            summary.insert(key.clone(), value.clone());
        }
    }
    let pretty = render_output(&Value::Object(summary), keys)?;
    Ok(format!(
        "# 组合实验\n\n完整逐日记录见本次 runs show。\n\n```json\n{pretty}\n```\n"
    ))
}

fn report_document(run_id: &str, status: &str, report: &str) -> Value {
    let mut map = Map::new();
    map.insert("run_id".to_string(), Value::String(run_id.to_string()));
    map.insert("status".to_string(), Value::String(status.to_string()));
    map.insert("report".to_string(), Value::String(report.to_string()));
    Value::Object(map)
}

fn fail(error: &StoreError) -> ExitCode {
    super::output::write_stderr(&format_error(error, &redaction_keys()));
    ExitCode::from(1)
}

/// Marks the run failed exactly like `cli.py`'s `except BaseException` (a failing `finish_run`
/// replaces the original error, like Python), then reports the error on stderr.
fn fail_run(store: &mut Store, run_id: &str, error: &StoreError) -> ExitCode {
    let result = match store.finish_run(
        run_id.to_string(),
        failed_result(error),
        "failed".to_string(),
    ) {
        Ok(()) => error,
        Err(second) => return fail(&second),
    };
    fail(result)
}

/// Runs one claimed backtest request against `home`.
pub fn run(request: Request, home: &Path) -> ExitCode {
    let Request::Backtest(args) = request;
    let fixture = match fixture::load_from_env() {
        Ok(fixture) => fixture,
        Err(error) => return fail(&error),
    };
    let keys = redaction_keys();
    let mut store = match fixture::open_store(home, fixture.as_ref()) {
        Ok(store) => store,
        Err(error) => return fail(&error),
    };
    let run_id = match store.create_run("momentum_rotation", "backtest") {
        Ok(run_id) => run_id,
        Err(error) => return fail(&error),
    };
    // Python builds the data layer lazily inside `run_backtest`; the fixture/production client
    // is built here (after the run row exists) so any construction failure marks the run failed.
    let client = match fixture::build_client(fixture.as_ref()) {
        Ok(client) => client,
        Err(error) => return fail_run(&mut store, &run_id, &error),
    };
    let provider = MarketDataProvider::new(client);
    let request = BacktestRequest {
        symbols: args.symbols,
        start: args.start,
        end: args.end,
        lookback: args.lookback,
        top_k: args.top_k,
        rebalance: args.rebalance,
        initial_cash: args.initial_cash,
    };
    let outcome = (|| -> Result<(), StoreError> {
        let result = {
            let mut experiments = StoreExperiments { store: &mut store };
            let context = StoreContext {
                store: &mut experiments,
                run_id: &run_id,
            };
            run_backtest(&provider, &request, Some(context)).map_err(backtest_to_store)?
        };
        // `store.finish_run(run_id, clean(result), status="completed")`
        let cleaned = clean_backtest(&result, &keys)?;
        store.finish_run(run_id.as_str(), cleaned.clone(), "completed")?;
        // `write_report(home, {"run_id": ..., "status": "completed", "report": backtest_report(result)})`
        let report = backtest_report(&cleaned, &keys)?;
        write_report(home, &report_document(&run_id, "completed", &report), &keys)
    })();
    match outcome {
        Ok(()) => {
            let _ = store.close();
            ExitCode::SUCCESS
        }
        Err(error) => {
            let code = fail_run(&mut store, &run_id, &error);
            let _ = store.close();
            code
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    fn defaults(symbols: &[&str], start: &str, end: &str) -> BacktestArgs {
        BacktestArgs {
            symbols: symbols.iter().map(|value| value.to_string()).collect(),
            start: start.to_string(),
            end: end.to_string(),
            lookback: 60,
            top_k: 2,
            rebalance: "weekly".to_string(),
            initial_cash: PyNumber::int(DEFAULT_INITIAL_CASH),
        }
    }

    #[test]
    fn parses_the_claimed_shapes_and_defaults() {
        assert_eq!(
            parse(
                "backtest",
                &args(&[
                    "--symbols",
                    "510300",
                    "513100",
                    "--start",
                    "2026-01-01",
                    "--end",
                    "2026-06-30"
                ])
            ),
            Some(Request::Backtest(defaults(
                &["510300", "513100"],
                "2026-01-01",
                "2026-06-30"
            )))
        );
        let mut expected = defaults(&["510300", "513100"], "2026-01-01", "2026-06-30");
        expected.lookback = 120;
        expected.top_k = 1;
        expected.rebalance = "daily".to_string();
        expected.initial_cash = PyNumber::Float(50_000.5);
        assert_eq!(
            parse(
                "backtest",
                &args(&[
                    "--top-k=1",
                    "--initial-cash",
                    "50000.5",
                    "--end",
                    "2026-06-30",
                    "--start=2026-01-01",
                    "--rebalance",
                    "daily",
                    "--lookback",
                    "120",
                    "--symbols",
                    "510300",
                    "513100"
                ])
            ),
            Some(Request::Backtest(expected))
        );
        // Last occurrence wins, like argparse store actions.
        let mut repeated = defaults(&["510300"], "2026-01-01", "2026-06-30");
        repeated.lookback = 20;
        repeated.initial_cash = PyNumber::Float(100_000.0);
        assert_eq!(
            parse(
                "backtest",
                &args(&[
                    "--symbols",
                    "510300",
                    "--symbols=510300",
                    "--start",
                    "2026-01-01",
                    "--end",
                    "2026-06-30",
                    "--lookback",
                    "60",
                    "--lookback=20",
                    "--initial-cash",
                    "100000"
                ])
            ),
            Some(Request::Backtest(repeated))
        );
    }

    #[test]
    fn unclaimed_or_argparse_owned_shapes_fall_back() {
        let base = [
            "--symbols",
            "510300",
            "513100",
            "--start",
            "2026-01-01",
            "--end",
            "2026-06-30",
        ];
        let bad: &[&[&str]] = &[
            &[],
            &["--symbols"],
            &["--symbols", "510300"],
            &["--symbols", "510300", "513100", "--start", "2026-01-01"],
            &[
                "--symbols",
                "510300",
                "513100",
                "--start",
                "2026-01-01",
                "--end",
            ],
            &[
                "--symbols",
                "510300",
                "513100",
                "--start",
                "2026-01-01",
                "--end",
                "2026-06-30",
                "--lookback",
                "30",
            ],
            &[
                "--symbols",
                "510300",
                "513100",
                "--start",
                "2026-01-01",
                "--end",
                "2026-06-30",
                "--top-k",
                "3",
            ],
            &[
                "--symbols",
                "510300",
                "513100",
                "--start",
                "2026-01-01",
                "--end",
                "2026-06-30",
                "--rebalance",
                "monthly",
            ],
            &[
                "--symbols",
                "510300",
                "513100",
                "--start",
                "2026-01-01",
                "--end",
                "2026-06-30",
                "--initial-cash",
                "abc",
            ],
            &[
                "--symbols",
                "510300",
                "513100",
                "--start",
                "2026-01-01",
                "--end",
                "2026-06-30",
                "--initial-cash",
                "-inf",
            ],
            &[
                "--symbols",
                "510300",
                "513100",
                "--start",
                "2026-01-01",
                "--end",
                "2026-06-30",
                "--sym",
                "510500",
            ],
            &[
                "--symbols",
                "510300",
                "513100",
                "--start",
                "2026-01-01",
                "--end",
                "2026-06-30",
                "--",
            ],
            &[
                "--symbols",
                "510300",
                "513100",
                "--start",
                "2026-01-01",
                "--end",
                "2026-06-30",
                "extra",
            ],
            &[
                "--symbols",
                "-5",
                "--start",
                "2026-01-01",
                "--end",
                "2026-06-30",
            ],
        ];
        for words in bad {
            assert_eq!(parse("backtest", &args(words)), None, "{words:?}");
        }
        // Python float spellings (`1_000`, whitespace, Unicode digits) are claimed.
        assert!(matches!(
            parse(
                "backtest",
                &args(&[
                    "--symbols",
                    "510300",
                    "513100",
                    "--start",
                    "2026-01-01",
                    "--end",
                    "2026-06-30",
                    "--initial-cash",
                    "1_000"
                ])
            ),
            Some(Request::Backtest(_))
        ));
        assert!(matches!(
            parse(
                "backtest",
                &args(&[
                    "--symbols",
                    "510300",
                    "--start",
                    "2026-01-01",
                    "--end",
                    "2026-06-30",
                    "--lookback",
                    " 020 ",
                    "--top-k",
                    "１"
                ])
            ),
            Some(Request::Backtest(BacktestArgs {
                lookback: 20,
                top_k: 1,
                ..
            }))
        ));
        assert_eq!(parse("plan", &args(&base)), None);
    }

    #[test]
    fn inline_non_finite_cash_is_claimed_and_rejected_later() {
        // `--opt=-inf` is one token, so argparse accepts it as a value; so do we.
        let request = parse(
            "backtest",
            &args(&[
                "--symbols",
                "510300",
                "513100",
                "--start",
                "2026-01-01",
                "--end",
                "2026-06-30",
                "--initial-cash=-inf",
            ]),
        );
        match request {
            Some(Request::Backtest(args)) => match args.initial_cash {
                PyNumber::Float(value) => assert!(value.is_infinite() && value < 0.0),
                other => panic!("expected float, got {other:?}"),
            },
            other => panic!("expected claimed request, got {other:?}"),
        }
        // Negative numbers are values for argparse (`--initial-cash -5`).
        let negative = parse(
            "backtest",
            &args(&[
                "--symbols",
                "510300",
                "513100",
                "--start",
                "2026-01-01",
                "--end",
                "2026-06-30",
                "--initial-cash",
                "-5",
            ]),
        );
        assert!(matches!(negative, Some(Request::Backtest(_))));
    }
}
