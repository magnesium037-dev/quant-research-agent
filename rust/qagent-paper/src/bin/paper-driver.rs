//! Offline differential/golden driver for `qagent-paper`.
//!
//! Reads a scenarios fixture JSON, replays each scenario in its own temporary home
//! (`<workdir>/<scenario>`), and prints one canonical JSON line per step. `tests/differential.py`
//! runs the original Python `qagent.paper` / `qagent.paper_runner` on the same scenarios and
//! compares every line byte-for-byte; `tests/golden.rs` replays the driver against the
//! Python-generated golden without needing Python.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use qagent_data::time::{parse_py_date, Clock, FixedClock, PyDateTime};
use qagent_paper::{
    create_session, get_trajectory, list_sessions, resolve_path, run_session, status_session,
    step_request, validate_steps_json, ActionInput, AuditContext, CaseIdsInput, CashValue,
    CreateOptions, FixtureProvider, HistoryInput, HistorySource, Json, PaperDataProvider,
    PaperError, ResearchReply, ScriptedBackend, StepRequest, SummaryInput, SYMBOLS,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn date_list(value: &Value) -> Vec<jiff::civil::Date> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| parse_py_date(item.as_str().unwrap_or("")).unwrap())
                .collect()
        })
        .unwrap_or_default()
}

fn rows_from_calendar(dates: &[jiff::civil::Date], values: &[f64]) -> Vec<[f64; 5]> {
    let _ = dates;
    values
        .iter()
        .map(|value| [*value, value + 1.0, value - 1.0, *value, 1000.0])
        .collect()
}

/// The synthetic fixtures mirror `tests/test_paper.py` / `scripts/check_expert_paper.py`.
/// `tests/differential.py` builds the same frames on the Python side from the same recipe.
fn build_fixture(
    name: &str,
    calendars: &Value,
    source: &str,
) -> (Vec<jiff::civil::Date>, BTreeMap<String, HistoryInput>) {
    let base_dates = date_list(calendars.get("base").unwrap());
    let short_dates = date_list(calendars.get("short").unwrap());
    let base_rows = |dates: &[jiff::civil::Date]| -> BTreeMap<String, Vec<[f64; 5]>> {
        let mut frames = BTreeMap::new();
        for (number, symbol) in SYMBOLS.iter().enumerate() {
            let step = if number < 2 { 0.02 } else { -0.01 };
            let values: Vec<f64> = (0..dates.len()).map(|i| 10.0 + i as f64 * step).collect();
            frames.insert((*symbol).to_string(), rows_from_calendar(dates, &values));
        }
        frames
    };
    let date_text = |date: jiff::civil::Date| qagent_data::time::format_date(date);
    let find =
        |dates: &[jiff::civil::Date], text: &str| dates.iter().position(|d| date_text(*d) == text);
    match name {
        "base" | "adjust_qfq" | "extra" => {
            let mut frames = base_rows(&base_dates);
            let mut dates = base_dates.clone();
            if name == "extra" {
                let clone = frames.get("510300").unwrap().clone();
                frames.insert("000000".to_string(), clone);
            }
            let adjust = |symbol: &str| -> Option<String> {
                if name == "adjust_qfq" && symbol == "510300" {
                    Some("qfq".to_string())
                } else {
                    Some("hfq".to_string())
                }
            };
            let histories = frames
                .into_iter()
                .map(|(symbol, rows)| {
                    (
                        symbol.clone(),
                        HistoryInput {
                            dates: dates.clone(),
                            rows,
                            adjust: adjust(&symbol),
                            source: Some(source.to_string()),
                        },
                    )
                })
                .collect();
            (std::mem::take(&mut dates), histories)
        }
        "gap" => {
            let mut frames = base_rows(&base_dates);
            if let Some(index) = find(&base_dates, "2024-01-01") {
                for rows in frames.values_mut() {
                    let row = &mut rows[index];
                    row[0] *= 20.0;
                    row[1] *= 20.0;
                    row[2] *= 20.0;
                    row[3] *= 20.0;
                }
            }
            let histories = frames
                .into_iter()
                .map(|(symbol, rows)| {
                    (
                        symbol,
                        HistoryInput {
                            dates: base_dates.clone(),
                            rows,
                            adjust: Some("hfq".to_string()),
                            source: Some(source.to_string()),
                        },
                    )
                })
                .collect();
            (base_dates.clone(), histories)
        }
        "switch" => {
            let mut frames = base_rows(&base_dates);
            if let Some(index) = find(&base_dates, "2024-01-05") {
                frames.get_mut(SYMBOLS[0]).unwrap()[index] = [1.0, 2.0, 0.5, 1.0, 1000.0];
                frames.get_mut(SYMBOLS[1]).unwrap()[index] = [1.0, 2.0, 0.5, 1.0, 1000.0];
                frames.get_mut(SYMBOLS[2]).unwrap()[index] = [40.0, 41.0, 39.0, 40.0, 1000.0];
                frames.get_mut(SYMBOLS[3]).unwrap()[index] = [40.0, 41.0, 39.0, 40.0, 1000.0];
            }
            let histories = frames
                .into_iter()
                .map(|(symbol, rows)| {
                    (
                        symbol,
                        HistoryInput {
                            dates: base_dates.clone(),
                            rows,
                            adjust: Some("hfq".to_string()),
                            source: Some(source.to_string()),
                        },
                    )
                })
                .collect();
            (base_dates.clone(), histories)
        }
        "future" => {
            let mut frames = base_rows(&base_dates);
            let start = find(&base_dates, "2024-01-03").unwrap_or(base_dates.len());
            for rows in frames.values_mut() {
                for row in rows.iter_mut().skip(start) {
                    for value in row.iter_mut().take(4) {
                        *value *= 7777.0;
                    }
                }
            }
            let histories = frames
                .into_iter()
                .map(|(symbol, rows)| {
                    (
                        symbol,
                        HistoryInput {
                            dates: base_dates.clone(),
                            rows,
                            adjust: Some("hfq".to_string()),
                            source: Some(source.to_string()),
                        },
                    )
                })
                .collect();
            (base_dates.clone(), histories)
        }
        "missing" => {
            let mut frames = base_rows(&base_dates);
            let dates = base_dates.clone();
            if let Some(index) = find(&base_dates, "2023-12-29") {
                frames.get_mut(SYMBOLS[0]).unwrap().remove(index);
            }
            let histories = frames
                .into_iter()
                .map(|(symbol, rows)| {
                    let dates = if symbol == SYMBOLS[0] {
                        let mut filtered = dates.clone();
                        if let Some(index) = find(&base_dates, "2023-12-29") {
                            filtered.remove(index);
                        }
                        filtered
                    } else {
                        dates.clone()
                    };
                    (
                        symbol,
                        HistoryInput {
                            dates,
                            rows,
                            adjust: Some("hfq".to_string()),
                            source: Some(source.to_string()),
                        },
                    )
                })
                .collect();
            (base_dates.clone(), histories)
        }
        "short" => {
            let values: Vec<f64> = (0..short_dates.len())
                .map(|i| 100.0 - i as f64 * 0.1)
                .collect();
            let rows = rows_from_calendar(&short_dates, &values);
            let histories = SYMBOLS
                .iter()
                .map(|symbol| {
                    (
                        (*symbol).to_string(),
                        HistoryInput {
                            dates: short_dates.clone(),
                            rows: rows.clone(),
                            adjust: Some("hfq".to_string()),
                            source: Some(source.to_string()),
                        },
                    )
                })
                .collect();
            (short_dates.clone(), histories)
        }
        "tie" => {
            // R1: shortest-representation ties (CPython repr picks the even last digit); the
            // snapshot hash depends on the exact float text.
            // These decimals are deliberately the CPython repr ties (shortest decimal is
            // ambiguous in the last digit); `clippy::excessive_precision` is expected here.
            #[allow(clippy::excessive_precision)]
            const TIES: [f64; 5] = [
                971153242725972.25,
                96522918098731.12,
                1015760201120241.2,
                171271563862778.12,
                1722935127840000.2,
            ];
            let mut histories = BTreeMap::new();
            for (number, symbol) in SYMBOLS.iter().enumerate() {
                let value = if number < TIES.len() {
                    TIES[number]
                } else {
                    10.0 + number as f64 * 0.1
                };
                let rows = vec![[value, value, value, value, 1000.0]; base_dates.len()];
                histories.insert(
                    (*symbol).to_string(),
                    HistoryInput {
                        dates: base_dates.clone(),
                        rows,
                        adjust: Some("hfq".to_string()),
                        source: Some(source.to_string()),
                    },
                );
            }
            (base_dates.clone(), histories)
        }
        "extreme" => {
            // R2: normal prices on 2024-01-01, then 1e308 from 2024-01-02 on; the second mark
            // overflows `float(Decimal)` to +inf, so the original `_save(..., allow_nan=False)`
            // fails and leaves the state at cursor 1.
            let mut frames = base_rows(&base_dates);
            let start = find(&base_dates, "2024-01-02").unwrap_or(base_dates.len());
            for rows in frames.values_mut() {
                for row in rows.iter_mut().skip(start) {
                    *row = [1e308, 1e308, 1e308, 1e308, 1000.0];
                }
            }
            let histories = frames
                .into_iter()
                .map(|(symbol, rows)| {
                    (
                        symbol,
                        HistoryInput {
                            dates: base_dates.clone(),
                            rows,
                            adjust: Some("hfq".to_string()),
                            source: Some(source.to_string()),
                        },
                    )
                })
                .collect();
            (base_dates.clone(), histories)
        }
        other => panic!("unknown fixture recipe {other}"),
    }
}

fn decode_cash(value: Option<&Value>) -> CashValue {
    match value {
        None => CashValue::Int(100_000),
        Some(Value::Bool(flag)) => CashValue::Bool(*flag),
        Some(Value::Number(number)) => {
            let token = number.to_string();
            if token.contains('.') || token.contains('e') || token.contains('E') {
                CashValue::Float(token.parse().unwrap_or(f64::NAN))
            } else {
                CashValue::Int(token.parse().unwrap_or(i128::MAX))
            }
        }
        Some(Value::String(text)) => CashValue::Str(text.clone()),
        Some(Value::Null) => CashValue::Null,
        Some(Value::Object(map)) if map.contains_key("$nan") => CashValue::Float(f64::NAN),
        Some(Value::Object(map)) if map.contains_key("$inf") => CashValue::Float(f64::INFINITY),
        Some(_) => CashValue::Other,
    }
}

fn fixed_clock(today: Option<&str>) -> Option<FixedClock> {
    let text = today?;
    let date = parse_py_date(text).ok()?;
    Some(FixedClock(PyDateTime::utc_midnight(
        date.year(),
        date.month() as u8,
        date.day() as u8,
    )))
}

fn as_json(value: &Value) -> Json {
    Json::from_serde(value).expect("fixture JSON")
}

fn error_object(error: &PaperError) -> Json {
    Json::object(vec![
        ("class", Json::str(error.class_name())),
        ("message", Json::str(error.message())),
    ])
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

fn call_result(result: Result<Json, PaperError>) -> Json {
    match result {
        Ok(value) => Json::object(vec![("kind", Json::str("value")), ("value", value)]),
        Err(error) => Json::object(vec![
            ("kind", Json::str("error")),
            ("error", error_object(&error)),
        ]),
    }
}

fn run_step(
    scenario: &str,
    step_index: usize,
    home: &Path,
    step: &Value,
    calendars: &Value,
) -> Json {
    let op = step.get("op").and_then(Value::as_str).unwrap_or("");
    let mut line = vec![
        ("scenario".to_string(), Json::str(scenario)),
        ("op".to_string(), Json::uint(step_index)),
        ("kind".to_string(), Json::str(op)),
        (
            "home".to_string(),
            Json::str(home.to_string_lossy().to_string()),
        ),
    ];
    match op {
        "create" => {
            let start = step.get("start").and_then(Value::as_str).unwrap_or("");
            let end = step.get("end").and_then(Value::as_str).unwrap_or("");
            let fixture = step
                .get("fixture")
                .and_then(Value::as_str)
                .unwrap_or("base");
            let calendar_name = step.get("calendar").and_then(Value::as_str);
            let provider_name = step.get("provider").and_then(Value::as_str);
            let source = match provider_name {
                Some("tencent") => "Tencent Finance/web.ifzq.gtimg.cn/hfqday",
                Some("akshare") => "AKShare/fund_etf_hist_em",
                _ => "synthetic fixture",
            };
            let (fixture_calendar, histories) = build_fixture(fixture, calendars, source);
            let session_id = step.get("session_id").and_then(Value::as_str).unwrap_or("");
            let clock = fixed_clock(step.get("today").and_then(Value::as_str));
            let clock_ref: Option<&dyn Clock> = clock.as_ref().map(|value| value as &dyn Clock);
            let mut provider_data: Option<FixtureProvider> = None;
            let provider: Option<&dyn PaperDataProvider> = match provider_name {
                Some("akshare") => {
                    let mut provider =
                        FixtureProvider::new(fixture_calendar.clone(), histories.clone());
                    if let Some(failed) = step.get("history_error").and_then(Value::as_str) {
                        let message = step
                            .get("history_error_message")
                            .and_then(Value::as_str)
                            .unwrap_or("Future 999999");
                        provider.history_errors.insert(
                            failed.to_string(),
                            PaperError::new("RuntimeError", message.to_string()),
                        );
                    }
                    provider_data = Some(provider);
                    provider_data
                        .as_ref()
                        .map(|value| value as &dyn PaperDataProvider)
                }
                Some("tencent") => {
                    let mut provider =
                        FixtureProvider::new(fixture_calendar.clone(), histories.clone());
                    if let Some(failed) = step.get("history_error").and_then(Value::as_str) {
                        let message = step
                            .get("history_error_message")
                            .and_then(Value::as_str)
                            .unwrap_or("Future 999999");
                        provider.history_errors.insert(
                            failed.to_string(),
                            PaperError::new("RuntimeError", message.to_string()),
                        );
                    }
                    provider_data = Some(provider);
                    provider_data
                        .as_ref()
                        .map(|value| value as &dyn PaperDataProvider)
                }
                _ => None,
            };
            let injected = provider_name.is_none();
            let calendar_dates: Option<Vec<jiff::civil::Date>> = if let Some(name) = calendar_name {
                let _ = name;
                Some(fixture_calendar.clone())
            } else if injected {
                Some(fixture_calendar.clone())
            } else {
                None
            };
            let options = CreateOptions {
                initial_cash: decode_cash(step.get("initial_cash")),
                histories: if injected { Some(&histories) } else { None },
                calendar: calendar_dates.as_deref(),
                history_source: if provider_name == Some("tencent") {
                    HistorySource::Tencent
                } else {
                    HistorySource::Akshare
                },
                provider,
                clock: clock_ref,
                session_id: Some(session_id),
            };
            let result = create_session(home, start, end, options);
            if let Some(provider) = &provider_data {
                let calls: Vec<Json> = provider
                    .take_calls()
                    .into_iter()
                    .map(|call| {
                        Json::object(vec![
                            ("source", Json::str(call.source)),
                            ("symbol", Json::str(call.symbol)),
                            ("start", Json::str(call.start)),
                            ("end", Json::str(call.end)),
                            ("adjust", Json::str(call.adjust)),
                        ])
                    })
                    .collect();
                line.push(("provider_calls".to_string(), Json::Array(calls)));
                line.push((
                    "calendar_calls".to_string(),
                    Json::uint(provider.calendar_calls()),
                ));
            }
            line.push(("result".to_string(), call_result(result)));
        }
        "status" => {
            let session_id = step.get("session_id").and_then(Value::as_str).unwrap_or("");
            line.push((
                "result".to_string(),
                call_result(status_session(home, session_id)),
            ));
        }
        "list" => {
            line.push(("result".to_string(), call_result(list_sessions(home))));
        }
        "step" => {
            let session_id = step.get("session_id").and_then(Value::as_str).unwrap_or("");
            let action = match step.get("action") {
                Some(Value::String(text)) if text == "execute" => ActionInput::Execute,
                Some(Value::String(text)) if text == "hold" => ActionInput::Hold,
                _ => ActionInput::Invalid,
            };
            let summary = match step.get("summary") {
                None => SummaryInput::Text(""),
                Some(Value::String(text)) => SummaryInput::Text(text.as_str()),
                Some(_) => SummaryInput::NotText,
            };
            let owned_ids: Option<Vec<String>> = match step.get("case_ids") {
                Some(Value::Array(items)) => items
                    .iter()
                    .map(|item| item.as_str().map(|text| text.to_string()))
                    .collect(),
                _ => None,
            };
            let case_ids = match step.get("case_ids") {
                None | Some(Value::Null) => CaseIdsInput::Omitted,
                Some(Value::Array(_)) => match &owned_ids {
                    Some(ids) => CaseIdsInput::Values(ids.as_slice()),
                    None => CaseIdsInput::NotList,
                },
                Some(_) => CaseIdsInput::NotList,
            };
            let expected_as_of = match step.get("expected_as_of") {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => Some(text.as_str()),
                Some(_) => Some("\u{0}"),
            };
            let audit_encoded = match step.get("audit_context") {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Object(map)) => decode_audit_context(Some(map)),
                Some(_) => Err(PaperError::value("Invalid trusted paper audit context")),
            };
            let audit_context = match &audit_encoded {
                Ok(context) => context.clone(),
                Err(_) => None,
            };
            let execute_failure = match step.get("fail_execute").and_then(Value::as_bool) {
                Some(true) => Some("injected execute failure"),
                _ => None,
            };
            let request = StepRequest {
                action,
                summary,
                case_ids,
                audit_context: audit_context.as_ref(),
                expected_as_of,
                execute_failure,
            };
            // Python validates `expected_as_of` (type + `YYYY-MM-DD` regex) before the audit
            // context; the typed `step_request` re-validates both, so invalid audit shapes are
            // only reported here when the trusted date itself is acceptable.
            let expected_invalid = match step.get("expected_as_of") {
                None | Some(Value::Null) => false,
                Some(Value::String(text)) => !is_iso_date_text(text),
                Some(_) => true,
            };
            let result = if expected_invalid {
                Err(PaperError::value("Invalid trusted paper observation date"))
            } else {
                match audit_encoded {
                    Ok(_) => step_request(home, session_id, &request),
                    Err(error) => Err(error),
                }
            };
            line.push(("result".to_string(), call_result(result)));
        }
        "trajectory" => {
            let session_id = step.get("session_id").and_then(Value::as_str).unwrap_or("");
            let limit = step.get("limit").cloned().unwrap_or(Value::from(20));
            let result = match &limit {
                Value::Number(number)
                    if number.is_i64() && (1..=2000).contains(&number.as_i64().unwrap_or(0)) =>
                {
                    get_trajectory(home, session_id, number.as_i64().unwrap())
                }
                _ => Err(PaperError::value("trajectory limit must be 1..2000")),
            };
            line.push(("result".to_string(), call_result(result)));
        }
        "state" => {
            let session_id = step.get("session_id").and_then(Value::as_str).unwrap_or("");
            let path = home.join("paper").join(format!("{session_id}.json"));
            match fs::read_to_string(&path) {
                Ok(text) => {
                    line.push(("text".to_string(), Json::str(text)));
                }
                Err(error) => {
                    line.push((
                        "result".to_string(),
                        call_result(Err(PaperError::os_error(error.to_string()))),
                    ));
                }
            }
        }
        "files" => {
            let mut names = Vec::new();
            collect_files(&home.join("paper"), home, &mut names);
            names.sort();
            line.push((
                "names".to_string(),
                Json::Array(names.into_iter().map(Json::str).collect()),
            ));
        }
        "read" => {
            let relative = step.get("path").and_then(Value::as_str).unwrap_or("");
            let path = home.join(relative);
            match fs::read_to_string(&path) {
                Ok(text) => {
                    line.push(("text".to_string(), Json::str(text)));
                }
                Err(error) => {
                    line.push((
                        "result".to_string(),
                        call_result(Err(PaperError::os_error(error.to_string()))),
                    ));
                }
            }
        }
        "tamper" => {
            let session_id = step.get("session_id").and_then(Value::as_str).unwrap_or("");
            let path = home.join("paper").join(format!("{session_id}.json"));
            let text = fs::read_to_string(&path).unwrap();
            let mut parsed: Value = serde_json::from_str(&text).unwrap();
            let symbol = SYMBOLS[0];
            let prices = parsed["snapshot"]["prices"][symbol].as_array_mut().unwrap();
            let last = prices.last_mut().unwrap().as_array_mut().unwrap();
            last[0] = Value::from(999999);
            fs::write(&path, serde_json::to_string(&parsed).unwrap()).unwrap();
            line.push(("ok".to_string(), Json::bool(true)));
        }
        "rename_state" => {
            // R6: on Windows `Path.rename(id.json -> id.JSON)`; on POSIX the original leaves
            // the lowercase file (glob("*.json") is case-sensitive there).
            let session_id = step.get("session_id").and_then(Value::as_str).unwrap_or("");
            let path = home.join("paper").join(format!("{session_id}.json"));
            #[cfg(windows)]
            {
                let renamed = home.join("paper").join(format!("{session_id}.JSON"));
                fs::rename(&path, &renamed).unwrap();
            }
            #[cfg(not(windows))]
            {
                let _ = &path;
            }
            line.push(("ok".to_string(), Json::bool(true)));
        }
        "backup_state" => {
            let session_id = step.get("session_id").and_then(Value::as_str).unwrap_or("");
            let path = home.join("paper").join(format!("{session_id}.json"));
            fs::copy(&path, home.join("state.base")).unwrap();
            line.push(("ok".to_string(), Json::bool(true)));
        }
        "restore_state" => {
            let session_id = step.get("session_id").and_then(Value::as_str).unwrap_or("");
            let path = home.join("paper").join(format!("{session_id}.json"));
            fs::copy(home.join("state.base"), &path).unwrap();
            line.push(("ok".to_string(), Json::bool(true)));
        }
        "rehash" => {
            // R7: apply a hand-edit to the stored state, recompute `snapshot_id` from the
            // canonical snapshot (CPython `json.dumps(sort_keys, separators, allow_nan=False)`),
            // and write the canonical state back (both sides implement the same mutation).
            let session_id = step.get("session_id").and_then(Value::as_str).unwrap_or("");
            let case = step.get("case").and_then(Value::as_str).unwrap_or("");
            let path = home.join("paper").join(format!("{session_id}.json"));
            let text = fs::read_to_string(&path).unwrap();
            let mut parsed: Value = serde_json::from_str(&text).unwrap();
            mutate_state(&mut parsed, case);
            let snapshot = Json::from_serde(&parsed["snapshot"]).unwrap();
            let digest = sha256_hex(&snapshot.canonical());
            parsed["snapshot_id"] = Value::String(digest);
            let canonical = Json::from_serde(&parsed).unwrap().canonical();
            fs::write(&path, canonical).unwrap();
            line.push(("ok".to_string(), Json::bool(true)));
        }
        "runner" => {
            let session_id = step.get("session_id").and_then(Value::as_str).unwrap_or("");
            let steps = step.get("steps").cloned().unwrap_or(Value::from(1));
            let statuses: Vec<Result<Json, PaperError>> = step
                .get("statuses")
                .and_then(Value::as_array)
                .map(|items| items.iter().map(|item| Ok(as_json(item))).collect())
                .unwrap_or_default();
            let repeat_last = step
                .get("repeat_last")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let replies: Vec<Result<ResearchReply, PaperError>> = step
                .get("replies")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| {
                            // Typed `RunnerBackend` contract: real research replies always
                            // carry string `run_id`/`status`; other mock shapes are rejected
                            // instead of being coerced (R5 typed boundary, not in the golden).
                            let run_id = item
                                .get("run_id")
                                .and_then(Value::as_str)
                                .map(|text| text.to_string());
                            let status = item
                                .get("status")
                                .and_then(Value::as_str)
                                .map(|text| text.to_string());
                            match (run_id, status) {
                                (Some(run_id), Some(status)) => {
                                    Ok(ResearchReply { run_id, status })
                                }
                                _ => Err(PaperError::new(
                                    "TypeError",
                                    "RunnerBackend requires string run_id and status",
                                )),
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut backend = ScriptedBackend::new(statuses, repeat_last, replies);
            let steps_value = as_json(&steps);
            let result: Result<Json, PaperError> = match validate_steps_json(&steps_value) {
                Ok(valid) => run_session(&mut backend, home, session_id, valid),
                Err(error) => Err(error),
            };
            let calls: Vec<Json> = backend
                .calls
                .iter()
                .map(|call| {
                    Json::object(vec![
                        ("question", Json::str(call.question.clone())),
                        ("paper_session_id", Json::str(call.session_id.clone())),
                        ("home", Json::str(home.to_string_lossy().to_string())),
                    ])
                })
                .collect();
            line.push(("result".to_string(), call_result(result)));
            line.push(("calls".to_string(), Json::Array(calls)));
            line.push(("status_calls".to_string(), Json::uint(backend.status_calls)));
        }
        other => {
            line.push((
                "result".to_string(),
                call_result(Err(PaperError::new(
                    "RuntimeError",
                    format!("unknown op {other}"),
                ))),
            ));
        }
    }
    Json::Object(line)
}

/// `audit_context` validation in the original: a dict with exactly `run_id`, `model`,
/// `protocol_id`, `prompt_version`; strings 1..=200 without control characters; prompt_version
/// a Python int >= 1. Shape/type failures are reported before the lock exactly like Python.
fn decode_audit_context(
    map: Option<&serde_json::Map<String, Value>>,
) -> Result<Option<AuditContext>, PaperError> {
    let Some(map) = map else {
        return Err(PaperError::value("Invalid trusted paper audit context"));
    };
    let invalid = || PaperError::value("Invalid trusted paper audit context");
    let keys: Vec<&str> = map.keys().map(|key| key.as_str()).collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    if sorted != ["model", "prompt_version", "protocol_id", "run_id"] {
        return Err(invalid());
    }
    let field = |name: &str| -> Result<String, PaperError> {
        let text = map.get(name).and_then(Value::as_str).ok_or_else(invalid)?;
        let count = text.chars().count();
        if !(1..=200).contains(&count) || text.chars().any(|ch| (ch as u32) < 32) {
            return Err(invalid());
        }
        Ok(text.to_string())
    };
    let run_id = field("run_id")?;
    let model = field("model")?;
    let protocol_id = field("protocol_id")?;
    let prompt_version = match map.get("prompt_version") {
        Some(Value::Number(number)) if number.is_i64() => number.as_i64().unwrap_or(0),
        _ => return Err(PaperError::value("Invalid trusted paper prompt version")),
    };
    if prompt_version < 1 {
        return Err(PaperError::value("Invalid trusted paper prompt version"));
    }
    Ok(Some(AuditContext {
        run_id,
        model,
        protocol_id,
        prompt_version,
    }))
}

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

/// R7 hand-edit contract cases; `tests/differential.py` applies the identical mutation on the
/// Python side before re-hashing.
fn mutate_state(state: &mut Value, case: &str) {
    match case {
        "row4" => {
            for symbol in SYMBOLS {
                if let Some(rows) = state["snapshot"]["prices"][symbol].as_array_mut() {
                    for row in rows.iter_mut() {
                        if let Some(cells) = row.as_array_mut() {
                            cells.pop();
                        }
                    }
                }
            }
        }
        "row6" => {
            for symbol in SYMBOLS {
                if let Some(rows) = state["snapshot"]["prices"][symbol].as_array_mut() {
                    for row in rows.iter_mut() {
                        if let Some(cells) = row.as_array_mut() {
                            cells.push(Value::from(777));
                        }
                    }
                }
            }
        }
        "int_prices" => {
            for symbol in SYMBOLS {
                if let Some(rows) = state["snapshot"]["prices"][symbol].as_array_mut() {
                    for row in rows.iter_mut() {
                        *row = Value::Array(vec![
                            Value::from(12),
                            Value::from(13),
                            Value::from(11),
                            Value::from(12),
                            Value::from(1000),
                        ]);
                    }
                }
            }
        }
        "initial_cash_int" => state["initial_cash"] = Value::from(100000),
        "account_cash_int" => state["account"]["cash"] = Value::from(100000),
        "extra_top" => {
            state["extra_note"] = serde_json::json!({"x": [1, 2, 3]});
            state["schema"] = Value::from(7);
        }
        "traj_nonobject" => state["trajectory"] = serde_json::json!([1]),
        "traj_extra_key" => {
            state["trajectory"] =
                serde_json::json!([{"attempt": 1, "step": 1, "advanced": false, "note": "x"}]);
        }
        "version_true" => state["version"] = Value::Bool(true),
        "version_float" => state["version"] = serde_json::json!(1.0),
        "positions_extra" => state["account"]["positions"]["999999"] = Value::String("5".into()),
        "missing_source" => {
            if let Some(snapshot) = state["snapshot"].as_object_mut() {
                snapshot.remove("source");
            }
        }
        "snapshot_extra" => state["snapshot"]["extra"] = serde_json::json!({"a": 1}),
        other => panic!("unknown rehash case {other}"),
    }
}

fn collect_files(folder: &Path, home: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, home, out);
        } else if let Ok(relative) = path.strip_prefix(home) {
            out.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let fixture_path = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "tests/fixtures/scenarios.json".to_string());
    let workdir = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "tests/.tmp/driver".to_string());
    let text = fs::read_to_string(&fixture_path).expect("fixture file");
    let fixtures: Value = serde_json::from_str(&text).expect("fixture JSON");
    let calendars = fixtures.get("calendars").cloned().unwrap_or(Value::Null);
    let workdir = resolve_path(Path::new(&workdir));
    let scenarios = fixtures
        .get("scenarios")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for scenario in scenarios {
        let name = scenario
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("scenario")
            .to_string();
        let home = workdir.join(&name);
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).expect("scenario home");
        let steps = scenario
            .get("steps")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for (index, step) in steps.iter().enumerate() {
            let result = run_step(&name, index, &home, step, &calendars);
            println!("{}", result.dumps());
        }
    }
}
