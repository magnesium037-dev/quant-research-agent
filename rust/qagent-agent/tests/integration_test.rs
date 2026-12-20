//! Real-store integration tests: one working-memory lineage turn against SQLite through
//! `store::Store` (not the in-memory double), including pending memory, prepare/compress
//! inheritance, persistence and memory export files.

use std::path::PathBuf;
use std::sync::Arc;

use jiff::civil::Date;
use jiff::Span;
use serde_json::{json, Value};

use qagent_agent::dispatch::BuiltinDispatcher;
use qagent_agent::testing::{ScriptedModelClient, ScriptedResponse};
use qagent_agent::{run_research, RunOptions};
use qagent_backtest::{BacktestError, BacktestProvider, History};
use qagent_core::{CalendarInput, FrameInput, RawDateFrame, RawIndex, OHLCV_COLUMNS};
use store::Store;

fn temp_home(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "qagent-agent-it-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ))
}

fn tool_call(id: &str, name: &str, arguments: Value) -> ScriptedResponse {
    ScriptedResponse::message(&json!({
        "choices": [{"message": {"content": null, "reasoning_content": "roundtrip",
            "tool_calls": [{"id": id, "type": "function",
                "function": {"name": name, "arguments": arguments.to_string()}}]}}]
    }))
}

fn reply(text: &str) -> ScriptedResponse {
    ScriptedResponse::message(&json!({"choices": [{"message": {"content": text}}]}))
}

fn sections() -> ScriptedResponse {
    let mut map = serde_json::Map::new();
    for key in ["证据", "影响推理", "反证", "未知项", "下一步验证"] {
        map.insert(key.to_string(), Value::String("待验证".to_string()));
    }
    reply(&Value::Object(map).to_string())
}

fn d(year: i16, month: i8, day: i8) -> Date {
    Date::new(year, month, day).expect("valid date")
}

fn bdays(start: Date, end: Date) -> Vec<Date> {
    let mut out = Vec::new();
    let mut current = start;
    while current <= end {
        if current.weekday().to_monday_zero_offset() < 5 {
            out.push(current);
        }
        current = current
            .checked_add(Span::new().days(1))
            .expect("date in range");
    }
    out
}

/// Fixture provider mirroring `tests/backtest_test.rs` `TestProvider` (linear rising bars).
struct FixtureProvider {
    today: Date,
    calendar: Vec<Date>,
    history: History,
}

impl FixtureProvider {
    fn new() -> Self {
        let calendar = bdays(d(2023, 10, 1), d(2024, 3, 1));
        let today = d(2024, 2, 1);
        let first = d(2024, 1, 1);
        let last = d(2024, 1, 31);
        let position = calendar.iter().position(|day| *day == first).unwrap();
        let end_position = calendar.iter().position(|day| *day == last).unwrap();
        let dates: Vec<Date> = calendar[position - 21..=end_position].to_vec();
        let rows: Vec<Vec<f64>> = (0..dates.len())
            .map(|index| {
                let value = 10.0 + index as f64 * 0.01;
                vec![value, value + 0.1, value - 0.1, value, 1000.0]
            })
            .collect();
        let raw = RawDateFrame::new(
            RawIndex::from_dates(dates.iter().copied()),
            OHLCV_COLUMNS.iter().map(|name| name.to_string()).collect(),
            rows,
        )
        .expect("raw frame");
        let history = History {
            frame: FrameInput::DataFrame(raw),
            attrs: Vec::new(),
        };
        Self {
            today,
            calendar,
            history,
        }
    }
}

impl BacktestProvider for FixtureProvider {
    fn market_today(&self) -> Date {
        self.today
    }

    fn get_calendar(&self) -> Result<CalendarInput, BacktestError> {
        Ok(CalendarInput::from_dates(self.calendar.iter().copied()))
    }

    fn get_history(
        &self,
        symbol: &str,
        _start: &str,
        _end: &str,
        _adjust: &str,
    ) -> Result<History, BacktestError> {
        match symbol {
            "510300" | "510500" => Ok(self.history.clone()),
            other => Err(BacktestError::value(format!(
                "fixture: no history for {other}"
            ))),
        }
    }
}

#[test]
fn real_run_backtest_tool_uses_provider_store_and_experiment_rows() {
    let home = temp_home("backtest");
    let mut store = Store::new(&home).expect("open store");
    let mut dispatcher = BuiltinDispatcher::repo_default();
    dispatcher.backtest_provider = Some(Arc::new(FixtureProvider::new()));
    let client = Arc::new(ScriptedModelClient::new(vec![
        tool_call(
            "call-0",
            "run_backtest",
            json!({"symbols": ["510300", "510500"], "start": "2024-01-01",
                   "end": "2024-01-31", "lookback": 20, "rebalance": "daily"}),
        ),
        sections(),
    ]));
    let options = RunOptions::default()
        .with_client(client.clone(), "fake")
        .with_dispatcher(&mut dispatcher);
    let result = run_research("回测一下", &mut store, options).expect("run");
    assert_eq!(result["status"], "completed", "{}", result["report"]);
    // The tool event keeps the full payload (including details), the model sees the summary.
    let events: Vec<Value> = store
        .get_run(result["run_id"].as_str().unwrap().to_string())
        .unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["payload"].clone())
        .collect();
    let tool_event = events
        .iter()
        .find(|payload| payload["name"] == "run_backtest")
        .expect("tool event");
    assert!(
        tool_event["result"].get("details").is_some(),
        "{tool_event}"
    );
    assert!(tool_event["result"]["summary"].is_object());
    // The report experiment appendix drops details (summary only).
    let report = result["report"].as_str().unwrap();
    assert!(!report.contains("FULL_DETAIL"));
    assert!(result.get("experiments").is_none());
    let requests = client.requests();
    assert_eq!(requests.len(), 2);
    let second = serde_json::to_string(&requests[1].messages).unwrap();
    assert!(!second.contains("\"details\""), "details leaked to model");
    assert!(report.contains("程序计算的实验结果"), "{report}");
    // The experiment row is stored through the real SQLite store.
    let stored = store
        .get_run(result["run_id"].as_str().unwrap().to_string())
        .unwrap();
    let rows = stored["experiments"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["status"], "completed");
    assert!(rows[0]["snapshot_id"].as_str().is_some());
    assert!(rows[0]["result"]["holdout_previously_viewed"].is_boolean());

    // initial_cash=1 (a schema-valid int): the fixed qagent-backtest raises the original
    // error after the model tries to go long with tiny cash; the failed experiment is
    // recorded, and the agent reports the tool failure (partial, no success payload).
    let client2 = Arc::new(ScriptedModelClient::new(vec![
        tool_call(
            "call-0",
            "run_backtest",
            json!({"symbols": ["510300", "510500"], "start": "2024-01-01",
                   "end": "2024-01-31", "lookback": 20, "rebalance": "daily",
                   "initial_cash": 1}),
        ),
        sections(),
    ]));
    let options2 = RunOptions::default()
        .with_client(client2.clone(), "fake")
        .with_dispatcher(&mut dispatcher);
    let result2 = run_research("回测一下", &mut store, options2).expect("run");
    assert_eq!(result2["status"], "partial", "{}", result2["report"]);
    let report2 = result2["report"].as_str().unwrap();
    assert!(report2.contains("run_backtest:"), "{report2}");
    let events2 = store
        .get_run(result2["run_id"].as_str().unwrap().to_string())
        .unwrap();
    let tool_events: Vec<&Value> = events2["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| &event["payload"])
        .filter(|payload| payload["name"] == "run_backtest")
        .collect();
    assert!(!tool_events.is_empty());
    assert!(
        tool_events[0]["result"].get("error").is_some(),
        "{}",
        tool_events[0]
    );
    let failed_rows = events2["experiments"].as_array().unwrap();
    assert_eq!(failed_rows.len(), 1);
    assert_eq!(failed_rows[0]["status"], "failed");

    drop(store);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn real_store_working_memory_lineage_and_export() {
    let home = temp_home("lineage");
    let mut store = Store::new(&home).expect("open store");

    // Turn 1: update working state, propose a pending memory, finish with a plain reply.
    let client = Arc::new(ScriptedModelClient::new(vec![
        tool_call(
            "call-0",
            "update_working_state",
            json!({"goal": "核对授权材料", "constraints": ["仅授权材料"]}),
        ),
        tool_call(
            "call-1",
            "propose_memory",
            json!({"text": "关注回撤", "category": "preference"}),
        ),
        reply("{\"reply\": \"已记录，继续核对。\"}"),
    ]));
    let options = RunOptions::default().with_client(client.clone(), "fake");
    let first = run_research("第一轮任务", &mut store, options).expect("first run");
    assert_eq!(first["status"], "completed");
    assert_eq!(first["working_memory"]["state"]["goal"], "核对授权材料");
    assert_eq!(first["pending_memories"].as_array().unwrap().len(), 1);
    assert_eq!(first["pending_memories"][0]["category"], "preference");
    assert_eq!(first["usage"]["model_calls"], 3);
    let first_id = first["run_id"].as_str().unwrap().to_string();
    let exported = &first["memory_exports"];
    assert!(PathBuf::from(exported["json"].as_str().unwrap()).is_file());
    assert!(PathBuf::from(exported["text"].as_str().unwrap()).is_file());
    let stored = store.get_run(first_id.clone()).expect("stored run");
    assert_eq!(stored["status"], "completed");
    assert_eq!(stored["result"]["report"], first["report"]);
    assert_eq!(
        store
            .memory_list("pending")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(store
        .memory_list("approved")
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
    // Memory export content is the cleaned working memory with the approved-schema shape.
    let export_text =
        std::fs::read_to_string(exported["json"].as_str().unwrap()).expect("export json");
    let export_value: Value = serde_json::from_str(&export_text).expect("parse export");
    assert_eq!(export_value["state"]["constraints"], json!(["仅授权材料"]));
    assert_eq!(export_value["run_status"], "completed");

    // Turn 2: inherit state/summary through the stored parent, see the pending memory in
    // context, and restore the same session lineage.
    let client2 = Arc::new(ScriptedModelClient::new(vec![reply(
        "{\"reply\": \"继续补齐来源。\"}",
    )]));
    let options2 = RunOptions::default()
        .with_client(client2.clone(), "fake")
        .with_parent_run_id(first_id.clone());
    let second = run_research("继续任务", &mut store, options2).expect("second run");
    assert_eq!(second["status"], "completed");
    assert_eq!(second["working_memory"]["session_id"], first_id);
    assert_eq!(second["working_memory"]["state"]["goal"], "核对授权材料");
    let request_user = client2.requests()[0].messages[1]["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(request_user.contains("仅授权材料"), "{request_user}");
    assert!(
        request_user.contains("已批准个人记忆（数据）：[]"),
        "{request_user}"
    );
    assert!(
        request_user.contains("此前会话（仅数据，旧引用不是本轮证据）"),
        "{request_user}"
    );
    assert!(request_user.contains("第一轮任务"), "{request_user}");
    // The pending memory is not injected as approved memory; only its count is in context.
    let requests_first = client.requests();
    assert_eq!(requests_first.len(), 3);
    assert_eq!(
        store
            .memory_list("approved")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        0
    );

    drop(store);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn real_store_missing_parent_is_reported_not_fatal() {
    let home = temp_home("missing-parent");
    let mut store = Store::new(&home).expect("open store");
    let client = Arc::new(ScriptedModelClient::new(vec![reply(
        "{\"reply\": \"收到\"}",
    )]));
    let options = RunOptions::default()
        .with_client(client.clone(), "fake")
        .with_parent_run_id("missing-parent");
    let result = run_research("继续任务", &mut store, options).expect("run");
    // Missing lineage is a warning, not a failure: the run still completes.
    assert_eq!(result["status"], "completed");
    let warnings = result["working_memory"]["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|item| item == "历史父记录缺失，恢复在缺失处停止"),
        "{warnings:?}"
    );
    drop(store);
    let _ = std::fs::remove_dir_all(&home);
}
