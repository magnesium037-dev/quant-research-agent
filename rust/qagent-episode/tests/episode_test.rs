//! Offline Rust API tests for the episode unit: lifecycle, availability/stale/concurrent
//! writers, runtime dispatch and review flow, review projection and the runner/export.
//! Synthetic business-day bars; no Python, no network.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jiff::civil::Date;
use qagent_data::time::{date_to_days, days_to_date, Clock, FixedClock, PyDateTime};
use qagent_episode::bridge::{make_context_value, record_tool_value};
use qagent_episode::episode::{
    create_episode, decide_episode, episode_trajectory, observe_episode, review_episode,
    save_episode_review, CreateOptions, DecideOptions, SourcesInput,
};
use qagent_episode::error::EpisodeError;
use qagent_episode::json_ext::{object, set_key};
use qagent_episode::provider::HistoryInput;
use qagent_episode::runner::{
    client_slot, downcast_client, export_episode, run_episode, ProgressCallback, RunOptions,
    RunReply, RunRequest, RunnerBackend,
};
use qagent_episode::runtime::{
    dispatch_episode, finalize_context, initial_messages, load_protocol, make_context, record_tool,
    render_run, review_projection, QUESTION, REVIEW_QUESTION,
};
use qagent_episode::{
    analyze_episode, assess_episode, casefold, opportunity_value, render_episode,
    search_episode_evidence, set_episode_opportunity, validate_decision,
};
use qagent_paper::Json;

fn g<'a>(value: &'a Json, key: &str) -> &'a Json {
    value
        .get(key)
        .unwrap_or_else(|| panic!("missing key {key}"))
}

fn arr(value: &Json) -> &[Json] {
    value.as_array().expect("array")
}

fn text(value: &Json) -> &str {
    value.as_str().expect("string")
}

fn num(value: &Json) -> f64 {
    value.as_number_f64().expect("number")
}

fn weekdays(count: usize) -> Vec<Date> {
    let mut dates = Vec::with_capacity(count);
    let mut day = date_to_days(Date::new(2024, 1, 1).unwrap());
    while dates.len() < count {
        let date = days_to_date(day).unwrap();
        if date.weekday().to_monday_zero_offset() < 5 {
            dates.push(date);
        }
        day += 1;
    }
    dates
}

fn frames(symbols: &[&str]) -> HashMap<String, HistoryInput> {
    let dates = weekdays(90);
    let mut map = HashMap::new();
    for (number, symbol) in symbols.iter().enumerate() {
        let mut rows = Vec::new();
        for index in 0..90 {
            let close = 10.0 + index as f64 * 0.02 + number as f64;
            rows.push([
                close,
                close + 0.1,
                close - 0.1,
                close,
                1000.0 + index as f64,
            ]);
        }
        map.insert(
            symbol.to_string(),
            HistoryInput {
                dates: dates.clone(),
                rows,
                adjust: Some("hfq".to_string()),
                source: Some("synthetic_fixture".to_string()),
                fetched_at: None,
            },
        );
    }
    map
}

fn clock() -> Arc<dyn Clock> {
    Arc::new(FixedClock(PyDateTime::new(2026, 12, 20, 0, 0, 0, 0, 0)))
}

fn temp_home(name: &str) -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("qagent-episode-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn create(
    home: &Path,
    frames: HashMap<String, HistoryInput>,
    symbols: &[&str],
    sessions: usize,
    sources: Vec<Json>,
) -> Json {
    let dates = weekdays(90);
    let options = CreateOptions {
        symbols: Some(symbols.iter().map(|s| s.to_string()).collect()),
        histories: Some(frames),
        calendar: Some(dates.clone()),
        sources: SourcesInput::Value(Json::Array(sources)),
        clock: Some(clock()),
        ..Default::default()
    };
    create_episode(
        home,
        &qagent_data::time::format_date(dates[66]),
        &qagent_data::time::format_date(dates[65 + sessions]),
        &options,
    )
    .unwrap()
}

fn short_decision(action: &str, weight: Option<f64>, symbol: &str) -> Json {
    object(vec![
        ("action", Json::Str(action.to_string())),
        ("symbol", Json::Str(symbol.to_string())),
        (
            "target_weight",
            weight.map(Json::Float).unwrap_or(Json::Null),
        ),
        (
            "reasoning_summary",
            Json::Str("成交量变化与趋势仍需交叉核对，按当前证据比较仓位。".to_string()),
        ),
        (
            "hypothesis",
            Json::Str("趋势延续但保留反向证据检查。".to_string()),
        ),
        ("evidence_ids", Json::Array(Vec::new())),
        ("metric_refs", Json::Array(Vec::new())),
        (
            "alternatives",
            Json::Array(vec![
                object(vec![
                    ("action", Json::Str("buy".to_string())),
                    ("reason", Json::Str("趋势有待确认。".to_string())),
                ]),
                object(vec![
                    ("action", Json::Str("hold".to_string())),
                    ("reason", Json::Str("维持现有仓位等待新证据。".to_string())),
                ]),
                object(vec![
                    ("action", Json::Str("wait".to_string())),
                    ("reason", Json::Str("可以推迟承担风险。".to_string())),
                ]),
            ]),
        ),
        (
            "risk_plan",
            object(vec![
                (
                    "exit_condition",
                    Json::Str("若趋势证据逆转则退出。".to_string()),
                ),
                ("max_loss_pct", Json::int(5)),
            ]),
        ),
        (
            "management",
            object(vec![(
                "change",
                Json::Str("依据本时点新证据调整。".to_string()),
            )]),
        ),
        (
            "uncertainties",
            Json::Array(vec![Json::Str("未来成交存在跳空。".to_string())]),
        ),
    ])
}

fn audit(run_id: &str, model: &str) -> Json {
    object(vec![
        ("run_id", Json::Str(run_id.to_string())),
        ("model", Json::Str(model.to_string())),
    ])
}

fn step(home: &Path, id: &str, decision: &Json) -> Result<Json, EpisodeError> {
    let observed = observe_episode(home, id)?;
    let expected = text(g(&observed, "as_of")).to_string();
    let audit = audit("trusted-run", "synthetic-model");
    let options = DecideOptions {
        expected_as_of: Some(expected.as_str()),
        audit_context: Some(&audit),
    };
    decide_episode(home, id, decision, &options)
}

#[test]
fn complete_lifecycle_review_export_and_availability() {
    let home = temp_home("lifecycle");
    let symbols = ["510300"];
    let created = create(&home, frames(&symbols), &symbols, 6, Vec::new());
    let id = text(g(&created, "episode_id")).to_string();
    assert_eq!(text(g(&created, "as_of")), "2024-04-01");
    assert!(created.get("end").is_none() && created.get("prices").is_none());
    let analysis = analyze_episode(&home, &id, "510300", 120).unwrap();
    assert_eq!(arr(g(&analysis, "bars")).len(), 66);
    assert!(arr(g(&analysis, "bars"))
        .iter()
        .all(|bar| text(g(bar, "date")) <= "2024-04-01"));
    search_episode_evidence(&home, &id, "", 3).unwrap();
    assert_eq!(
        num(g(&observe_episode(&home, &id).unwrap(), "steps_completed")),
        0.0
    );
    let plan = [
        ("buy", Some(0.2)),
        ("increase", Some(0.5)),
        ("hold", None),
        ("reduce", Some(0.1)),
        ("sell", Some(0.0)),
        ("wait", None),
    ];
    let mut sides = Vec::new();
    let mut last = Json::Null;
    for (action, weight) in plan {
        let output = step(&home, &id, &short_decision(action, weight, "510300")).unwrap();
        sides.push(
            arr(g(g(&output, "step"), "fills"))
                .first()
                .map(|fill| text(g(fill, "side")).to_string())
                .unwrap_or_else(|| "none".to_string()),
        );
        last = output;
    }
    assert_eq!(sides, ["buy", "buy", "none", "sell", "sell", "none"]);
    assert_eq!(text(g(&last, "status")), "completed");
    assert_eq!(g(&last, "lifecycle_open").as_bool(), Some(false));
    let trajectory = episode_trajectory(&home, &id).unwrap();
    assert_eq!(arr(g(&trajectory, "steps")).len(), 6);
    let steps = arr(g(&trajectory, "steps"));
    assert_eq!(
        text(g(g(g(&steps[2], "decision"), "management"), "change")),
        "依据本时点新证据调整。"
    );
    assert_eq!(
        text(g(g(&steps[0], "generation"), "model")),
        "synthetic-model"
    );
    assert_eq!(text(g(&trajectory, "sample_origin")), "synthetic_test");
    assert_eq!(
        arr(g(g(&trajectory, "program_result"), "counterfactuals")).len(),
        4
    );
    let review = review_episode(&home, &id).unwrap();
    assert_eq!(g(&review, "lifecycle_open").as_bool(), Some(false));
    save_episode_review(
        &home,
        &id,
        &object(vec![("summary", Json::Str("公开复盘".to_string()))]),
        Some(&object(vec![("model", Json::Str("synthetic".to_string()))])),
    )
    .unwrap();
    let unchanged = save_episode_review(
        &home,
        &id,
        &object(vec![("summary", Json::Str("公开复盘".to_string()))]),
        Some(&object(vec![("model", Json::Str("synthetic".to_string()))])),
    )
    .unwrap();
    assert_eq!(text(g(&unchanged, "status")), "saved");
    let error = save_episode_review(
        &home,
        &id,
        &object(vec![("summary", Json::Str("changed".to_string()))]),
        None,
    )
    .unwrap_err();
    assert!(error.message().contains("immutable"));
    let exported = export_episode(&home, &id).unwrap();
    for (_, path) in g(&exported, "paths").as_object().unwrap() {
        assert!(Path::new(text(path)).exists());
    }
    let report = std::fs::read_to_string(text(g(g(&exported, "paths"), "report"))).unwrap();
    assert!(report.starts_with("# 完整交易研究轨迹") && report.contains("公开判断依据"));
    let _ = std::fs::remove_dir_all(&home);
}

trait DummyModel: Send + Sync {
    fn id(&self) -> u8;
}

struct DummyModelImpl;

impl DummyModel for DummyModelImpl {
    fn id(&self) -> u8 {
        42
    }
}

fn accepts_agent_callback(callback: &mut (dyn FnMut(&str, serde_json::Value) + Send)) -> bool {
    let _ = callback;
    true
}

#[test]
fn bridge_record_call_id_client_slot_and_resource_paths() {
    // G4: ClientSlot is constructible from Arc<dyn Trait> and downcastable.
    let model: Arc<dyn DummyModel> = Arc::new(DummyModelImpl);
    let slot = client_slot::<dyn DummyModel>(model.clone());
    assert_eq!(downcast_client::<dyn DummyModel>(&slot).unwrap().id(), 42);
    assert!(downcast_client::<u8>(&slot).is_none());
    let concrete = client_slot(Arc::new(7u8));
    assert_eq!(*downcast_client::<u8>(&concrete).unwrap(), 7);

    // G4: the callback type matches qagent-agent (`FnMut(&str, Value) + Send`).
    let seen: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut callback = |kind: &str, payload: serde_json::Value| {
        seen.lock()
            .unwrap()
            .push(format!("{kind}:{}", payload["call"]));
    };
    let mut progress: Option<ProgressCallback<'_>> = Some(&mut callback);
    if let Some(cb) = progress.take() {
        assert!(accepts_agent_callback(&mut *cb));
        cb("tokens", serde_json::json!({"call": 3}));
    }
    assert_eq!(seen.lock().unwrap().as_slice(), ["tokens:3"]);

    // G3: the bridge stores call_id as the original JSON value (including None/numbers).
    let home = temp_home("bridge-record");
    let symbols = ["510300"];
    let created = create(&home, frames(&symbols), &symbols, 1, Vec::new());
    let id = text(g(&created, "episode_id")).to_string();
    let protocol = protocol();
    let mut context = make_context_value(&home, &id, &protocol, "run-1", "m", false).unwrap();
    let call_ids = [
        serde_json::json!(null),
        serde_json::json!(0),
        serde_json::json!(false),
        serde_json::json!(5),
        serde_json::json!(5.0),
        serde_json::json!(""),
        serde_json::json!("call-1"),
        serde_json::json!([1]),
        serde_json::json!({"a": 1}),
    ];
    for call_id in &call_ids {
        record_tool_value(
            &mut context,
            call_id,
            "episode_observe",
            &serde_json::json!({}),
            &serde_json::json!({"ok": true}),
            false,
        )
        .unwrap();
    }
    let log = context["tool_log"].as_array().unwrap();
    let recorded: Vec<String> = log
        .iter()
        .map(|row| row["call_id"].to_string().replace(' ', ""))
        .collect();
    let expected: Vec<String> = call_ids
        .iter()
        .map(|value| value.to_string().replace(' ', ""))
        .collect();
    assert_eq!(recorded, expected);
    // `review_mode` / `episode_tools_value` bridge smoke checks.
    assert!(!qagent_episode::review_mode(&context));
    assert_eq!(qagent_episode::episode_tools_value().len(), 6);

    // G10: resource paths are resolved (no `..`) and the default protocol validates.
    let resource = qagent_episode::resource_path("expert_protocol.json").unwrap();
    assert!(resource.is_absolute());
    assert!(!resource
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir)));
    let default_protocol = qagent_episode::load_default_protocol().unwrap();
    assert_eq!(g(&default_protocol, "schema_version").as_i64(), Some(1));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn source_availability_stale_attempts_and_concurrency() {
    let home = temp_home("availability");
    let symbols = ["510300"];
    let as_of = "2024-04-01";
    let sources = vec![
        object(vec![
            ("id", Json::Str("morning".to_string())),
            ("title", Json::Str("已公布".to_string())),
            ("available_at", Json::Str(format!("{as_of}T10:00:00+08:00"))),
            (
                "facts",
                Json::Array(vec![object(vec![
                    ("id", Json::Str("f1".to_string())),
                    ("statement", Json::Str("已知事实".to_string())),
                    ("locator", Json::Str("p1".to_string())),
                ])]),
            ),
        ]),
        object(vec![
            ("id", Json::Str("after".to_string())),
            ("title", Json::Str("盘后资料".to_string())),
            ("available_at", Json::Str(format!("{as_of}T16:00:00+08:00"))),
            ("content", Json::Str("盘后".to_string())),
        ]),
        object(vec![
            ("id", Json::Str("future".to_string())),
            ("title", Json::Str("未来资料".to_string())),
            ("available_at", Json::Str("2025-01-01".to_string())),
            ("content", Json::Str("未来".to_string())),
        ]),
    ];
    let created = create(&home, frames(&symbols), &symbols, 6, sources);
    let id = text(g(&created, "episode_id")).to_string();
    let found = search_episode_evidence(&home, &id, "", 3).unwrap();
    assert_eq!(text(&arr(g(&found, "source_ids"))[0]), "morning");
    // source_ids is a string array; the fallback content is joined from facts.
    assert_eq!(
        arr(g(&found, "items"))[0].get("content").unwrap().as_str(),
        Some("已知事实")
    );
    let mut rejected = short_decision("wait", None, "510300");
    set_key(
        &mut rejected,
        "evidence_ids",
        Json::Array(vec![Json::Str("future".to_string())]),
    );
    assert!(step(&home, &id, &rejected)
        .unwrap_err()
        .message()
        .contains("evidence_ids"));
    let mut accepted = short_decision("buy", Some(0.2), "510300");
    set_key(
        &mut accepted,
        "evidence_ids",
        Json::Array(vec![Json::Str("morning".to_string())]),
    );
    let advanced = step(&home, &id, &accepted).unwrap();
    let initial = text(g(&created, "as_of")).to_string();
    let options = DecideOptions {
        expected_as_of: Some(initial.as_str()),
        audit_context: None,
    };
    let stale = decide_episode(
        &home,
        &id,
        &short_decision("sell", Some(0.0), "510300"),
        &options,
    )
    .unwrap_err();
    assert!(stale.message().starts_with("Stale episode observation"));
    assert!(!stale.message().contains(text(g(&advanced, "as_of"))));
    assert_eq!(
        num(g(&observe_episode(&home, &id).unwrap(), "steps_completed")),
        1.0
    );
    let state = qagent_episode::read_state(&home, &id).unwrap();
    assert_eq!(
        text(g(arr(g(&state, "attempts")).last().unwrap(), "status")),
        "rejected_stale"
    );

    // Concurrent writers: exactly one advances the frozen observation.
    let home2 = temp_home("concurrent");
    let symbols = ["510300"];
    let created = create(&home2, frames(&symbols), &symbols, 6, Vec::new());
    let id2 = text(g(&created, "episode_id")).to_string();
    let initial = text(g(&created, "as_of")).to_string();
    let decision = short_decision("wait", None, "510300");
    let mut handles = Vec::new();
    for _ in 0..2 {
        let home = home2.clone();
        let id = id2.clone();
        let expected = initial.clone();
        let decision = decision.clone();
        handles.push(std::thread::spawn(move || {
            let options = DecideOptions {
                expected_as_of: Some(expected.as_str()),
                audit_context: None,
            };
            match decide_episode(&home, &id, &decision, &options) {
                Ok(payload) => {
                    if g(&payload, "advanced").as_bool() == Some(true) {
                        "advanced".to_string()
                    } else {
                        "not-advanced".to_string()
                    }
                }
                Err(error) => error.message().to_string(),
            }
        }));
    }
    let outcomes: Vec<String> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(
        outcomes.iter().filter(|value| *value == "advanced").count(),
        1
    );
    assert_eq!(
        outcomes
            .iter()
            .filter(|value| value.contains("Stale"))
            .count(),
        1
    );
    assert_eq!(
        num(g(
            &observe_episode(&home2, &id2).unwrap(),
            "steps_completed"
        )),
        1.0
    );
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&home2);
    let _ = set_episode_opportunity; // covered through the scenario differential
}

fn protocol() -> Json {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("src/qagent/knowledge/expert_protocol.json");
    load_protocol(&path).unwrap()
}

fn wait_decision(evidence: &[&str], metrics: &[&str]) -> Json {
    object(vec![
        ("action", Json::Str("wait".to_string())),
        ("symbol", Json::Str("510300".to_string())),
        ("target_weight", Json::Null),
        (
            "reasoning_summary",
            Json::Str("实际检索了材料并计算了指标，当前证据不足以承担风险。".to_string()),
        ),
        (
            "hypothesis",
            Json::Str("政策支持可能延续，但需求和回撤构成反证。".to_string()),
        ),
        (
            "evidence_ids",
            Json::Array(
                evidence
                    .iter()
                    .map(|id| Json::Str(id.to_string()))
                    .collect(),
            ),
        ),
        (
            "metric_refs",
            Json::Array(metrics.iter().map(|id| Json::Str(id.to_string())).collect()),
        ),
        (
            "alternatives",
            Json::Array(vec![
                object(vec![
                    ("action", Json::Str("buy".to_string())),
                    ("reason", Json::Str("趋势尚待确认。".to_string())),
                ]),
                object(vec![
                    ("action", Json::Str("hold".to_string())),
                    ("reason", Json::Str("空仓时不适用。".to_string())),
                ]),
                object(vec![
                    ("action", Json::Str("wait".to_string())),
                    ("reason", Json::Str("等待更多证据。".to_string())),
                ]),
            ]),
        ),
        (
            "risk_plan",
            object(vec![
                (
                    "invalidation",
                    Json::Str("需求反证强化且趋势跌破均线时复核。".to_string()),
                ),
                (
                    "exit_conditions",
                    Json::Array(vec![Json::Str("假设共同弱化时退出。".to_string())]),
                ),
                (
                    "review_triggers",
                    Json::Array(vec![Json::Str("下一交易日收盘后重查。".to_string())]),
                ),
            ]),
        ),
        (
            "management",
            object(vec![
                (
                    "what_changed",
                    Json::Str("本时点新增材料与行情。".to_string()),
                ),
                ("prior_thesis_status", Json::Str("new".to_string())),
                (
                    "why_action_now",
                    Json::Str("证据不足，选择等待。".to_string()),
                ),
            ]),
        ),
        (
            "uncertainties",
            Json::Array(vec![Json::Str("下一开盘跳空未知。".to_string())]),
        ),
    ])
}

#[test]
fn runtime_dispatch_guards_and_review_flow() {
    let home = temp_home("runtime");
    let symbols = ["510300"];
    let mut frames = frames(&symbols);
    let dates = weekdays(90);
    // Distinct trend for the integration-like fixture.
    for (offset, close) in [11.6_f64, 11.9, 11.7, 11.2, 11.0, 10.9].iter().enumerate() {
        let row = &mut frames.get_mut("510300").unwrap().rows[66 + offset];
        row[1] = row[0].max(*close) + 0.1;
        row[2] = row[0].min(*close) - 0.1;
        row[3] = *close;
    }
    let sources = vec![
        object(vec![
            ("id", Json::Str("policy".to_string())),
            ("title", Json::Str("合成政策事实".to_string())),
            (
                "available_at",
                Json::Str("2024-01-01T10:00:00+08:00".to_string()),
            ),
            ("content", Json::Str("合成政策工具已公布。".to_string())),
        ]),
        object(vec![
            ("id", Json::Str("risk".to_string())),
            ("title", Json::Str("合成风险事实".to_string())),
            (
                "available_at",
                Json::Str("2024-01-01T11:00:00+08:00".to_string()),
            ),
            ("content", Json::Str("合成经济需求仍偏弱。".to_string())),
        ]),
    ];
    let options = CreateOptions {
        symbols: Some(vec!["510300".to_string()]),
        histories: Some(frames),
        calendar: Some(dates.clone()),
        sources: SourcesInput::Value(Json::Array(sources)),
        clock: Some(clock()),
        ..Default::default()
    };
    let created = create_episode(
        &home,
        &qagent_data::time::format_date(dates[66]),
        &qagent_data::time::format_date(dates[66]),
        &options,
    )
    .unwrap();
    let id = text(g(&created, "episode_id")).to_string();
    let protocol = protocol();
    let mut context = make_context(&home, &id, &protocol).unwrap();
    set_key(&mut context, "run_id", Json::Str("run-1".to_string()));
    set_key(
        &mut context,
        "model",
        Json::Str("synthetic-client".to_string()),
    );
    let messages = initial_messages(&context, "调查机会").unwrap();
    assert_eq!(text(g(&messages[0], "role")), "system");
    assert!(!text(g(&messages[0], "content")).contains("当前机会区间已结束"));
    assert!(dispatch_episode(&mut context, "episode_outcome", &Json::Object(Vec::new())).is_err());
    assert!(dispatch_episode(
        &mut context,
        "episode_decide",
        &object(vec![("decision", wait_decision(&[], &[]))])
    )
    .is_err());
    let observe =
        dispatch_episode(&mut context, "episode_observe", &Json::Object(Vec::new())).unwrap();
    let empty = Json::Object(Vec::new());
    record_tool(
        &mut context,
        "call-1",
        "episode_observe",
        &empty,
        &observe,
        false,
    );
    let search_args = object(vec![
        ("query", Json::Str(String::new())),
        ("limit", Json::int(8)),
    ]);
    let search = dispatch_episode(&mut context, "episode_search", &search_args).unwrap();
    record_tool(
        &mut context,
        "call-2",
        "episode_search",
        &search_args,
        &search,
        false,
    );
    let analysis_args = object(vec![
        ("symbol", Json::Str("510300".to_string())),
        ("lookback", Json::int(60)),
    ]);
    let analysis = dispatch_episode(&mut context, "episode_analyze", &analysis_args).unwrap();
    record_tool(
        &mut context,
        "call-3",
        "episode_analyze",
        &analysis_args,
        &analysis,
        false,
    );
    let evidence: Vec<String> = arr(g(&search, "source_ids"))
        .iter()
        .map(|item| text(item).to_string())
        .collect();
    let evidence_refs: Vec<&str> = evidence.iter().map(|item| item.as_str()).collect();
    let metrics: Vec<String> = arr(g(&analysis, "metric_refs"))
        .iter()
        .take(2)
        .map(|item| text(item).to_string())
        .collect();
    let metric_refs: Vec<&str> = metrics.iter().map(|item| item.as_str()).collect();
    let forged = wait_decision(&["future"], &metric_refs);
    assert!(dispatch_episode(
        &mut context,
        "episode_decide",
        &object(vec![("decision", forged)])
    )
    .is_err());
    let decide_args = object(vec![(
        "decision",
        wait_decision(&evidence_refs, &metric_refs),
    )]);
    let payload = dispatch_episode(&mut context, "episode_decide", &decide_args).unwrap();
    assert_eq!(g(&payload, "advanced").as_bool(), Some(true));
    record_tool(
        &mut context,
        "call-4",
        "episode_decide",
        &decide_args,
        &payload,
        false,
    );
    let repeated = dispatch_episode(&mut context, "episode_decide", &decide_args).unwrap();
    assert_eq!(
        text(g(g(&repeated, "step"), "step_id")),
        text(g(g(&payload, "step"), "step_id"))
    );
    record_tool(
        &mut context,
        "call-5",
        "episode_decide",
        &decide_args,
        &repeated,
        false,
    );
    finalize_context(&mut context).unwrap();
    let mut failures = Vec::new();
    let report = render_run(Some(&context), "本轮解释。", &mut failures).unwrap();
    assert!(report.contains("本轮研究说明"));
    assert!(failures.is_empty(), "failures: {failures:?}");
    let trajectory = episode_trajectory(&home, &id).unwrap();
    assert_eq!(arr(g(&trajectory, "steps")).len(), 1);
    assert_eq!(arr(g(&arr(g(&trajectory, "steps"))[0], "tools")).len(), 5);

    // The episode has one session; after the wait step it is completed and review opens.
    let mut review_context = make_context(&home, &id, &protocol).unwrap();
    assert_eq!(text(g(&review_context, "phase")), "review");
    let review_messages = initial_messages(&review_context, "复盘").unwrap();
    assert!(text(g(&review_messages[0], "content")).contains("当前机会区间已结束"));
    assert!(
        dispatch_episode(&mut review_context, "episode_decide", &decide_args)
            .unwrap_err()
            .message()
            .contains("本轮只可复盘")
    );
    let outcome = dispatch_episode(&mut review_context, "episode_outcome", &empty).unwrap();
    record_tool(
        &mut review_context,
        "review-1",
        "episode_outcome",
        &empty,
        &outcome,
        false,
    );
    let review = object(vec![
        ("summary", Json::Str("公开复盘".to_string())),
        (
            "counterfactual_analysis",
            Json::Array(vec![
                object(vec![
                    ("scenario", Json::Str("cash".to_string())),
                    ("interpretation", Json::Str("现金基准。".to_string())),
                ]),
                object(vec![
                    ("scenario", Json::Str("buy_hold_50pct".to_string())),
                    ("interpretation", Json::Str("买持基准。".to_string())),
                ]),
            ]),
        ),
    ]);
    let submitted = dispatch_episode(
        &mut review_context,
        "episode_submit_review",
        &object(vec![("review", review)]),
    )
    .unwrap();
    assert_eq!(text(g(&submitted, "status")), "saved");
    finalize_context(&mut review_context).unwrap();
    let mut failures = Vec::new();
    let report = render_run(Some(&review_context), "复盘提交。", &mut failures).unwrap();
    assert!(
        report.contains("公开复盘") && failures.is_empty(),
        "failures: {failures:?}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn review_projection_bounds_and_independence() {
    let source = object(vec![
        ("source_id", Json::Str("policy".to_string())),
        ("title", Json::Str("额度公告".to_string())),
        (
            "available_at",
            Json::Str("2024-09-24T00:00:00+08:00".to_string()),
        ),
        (
            "facts",
            Json::Array(vec![object(vec![
                ("id", Json::Str("f1".to_string())),
                ("statement", Json::Str("初始额度不等于实际流入".to_string())),
                ("locator", Json::Str("第3段".to_string())),
            ])]),
        ),
        (
            "limitations",
            Json::Array(vec![Json::Str("未公布实际使用额度".to_string())]),
        ),
        ("content", Json::Str("正文重复事实".to_string())),
    ]);
    let row = object(vec![
        ("step_id", Json::Str("s1".to_string())),
        ("as_of", Json::Str("2024-09-25".to_string())),
        (
            "decision",
            object(vec![
                (
                    "metric_refs",
                    Json::Array(vec![Json::Str("m1".to_string())]),
                ),
                (
                    "evidence_ids",
                    Json::Array(vec![Json::Str("policy".to_string())]),
                ),
            ]),
        ),
        (
            "metrics",
            object(vec![
                (
                    "m1",
                    object(vec![
                        ("value", Json::float(1.2)),
                        ("as_of", Json::Str("2024-09-25".to_string())),
                    ]),
                ),
                ("unreferenced", Json::int(99)),
            ]),
        ),
        (
            "evidence",
            Json::Array(vec![
                source.clone(),
                object(vec![
                    ("source_id", Json::Str("not-cited".to_string())),
                    (
                        "facts",
                        Json::Array(vec![Json::Str("不应进入复盘".to_string())]),
                    ),
                ]),
            ]),
        ),
        (
            "tools",
            Json::Array(vec![object(vec![(
                "recursive",
                Json::Str("raw-tool-trace".to_string()),
            )])]),
        ),
    ]);
    let mut second = row.clone();
    set_key(&mut second, "step_id", Json::Str("s2".to_string()));
    let trajectory = object(vec![
        ("episode_id", Json::Str("episode".to_string())),
        ("steps", Json::Array(vec![row, second])),
    ]);
    let program = object(vec![(
        "counterfactuals",
        Json::Array(vec![object(vec![
            ("id", Json::Str("cash".to_string())),
            ("metrics", object(vec![("return", Json::int(0))])),
            ("daily", Json::Array(vec![Json::Str("large".to_string())])),
        ])]),
    )]);
    let result = review_projection(&trajectory, &program).unwrap();
    let archive = g(g(&result, "trajectory"), "cited_sources");
    assert_eq!(
        archive
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>(),
        vec!["policy".to_string()]
    );
    assert_eq!(g(g(archive, "policy"), "facts"), g(&source, "facts"));
    assert!(g(archive, "policy").get("content").is_none());
    let projected_steps = arr(g(g(&result, "trajectory"), "steps"));
    assert!(projected_steps[0].get("tools").is_none());
    assert!(g(g(&projected_steps[0], "metrics"), "m1")
        .as_object()
        .is_some());
    assert!(arr(g(g(&result, "program_result"), "counterfactuals"))[0]
        .get("daily")
        .is_none());
    assert!(!result.dumps().contains("raw-tool-trace"));
    let huge_row = object(vec![
        ("step_id", Json::Str("s1".to_string())),
        ("as_of", Json::Str("2024-09-25".to_string())),
        (
            "decision",
            object(vec![(
                "evidence_ids",
                Json::Array(vec![Json::Str("source".to_string())]),
            )]),
        ),
        (
            "evidence",
            Json::Array(vec![object(vec![
                ("source_id", Json::Str("source".to_string())),
                ("content", Json::Str("x".repeat(111_000))),
            ])]),
        ),
    ]);
    let error = review_projection(
        &object(vec![
            ("episode_id", Json::Str("episode".to_string())),
            ("steps", Json::Array(vec![huge_row])),
        ]),
        &Json::Object(Vec::new()),
    )
    .unwrap_err();
    assert!(error.message().contains("分段审阅"));
}

struct TestBackend {
    calls: RefCell<Vec<(String, String, bool)>>,
    behavior: &'static str,
    seen: RefCell<Vec<String>>,
}

impl RunnerBackend for TestBackend {
    fn run_research(&self, request: &mut RunRequest<'_>) -> Result<RunReply, EpisodeError> {
        self.calls.borrow_mut().push((
            request.question.clone(),
            request.episode_id.clone(),
            request.stream,
        ));
        self.seen.borrow_mut().push(format!(
            "home={};model={:?};client={};progress={}",
            request.home.display(),
            request.model,
            request.client.is_some(),
            request.on_progress.is_some()
        ));
        if let Some(callback) = request.on_progress.as_deref_mut() {
            callback("tokens", serde_json::json!({"backend": true}));
        }
        if self.behavior == "foreign" {
            return Ok(RunReply {
                run_id: "own".to_string(),
                status: "partial".to_string(),
                episode_steps: vec![object(vec![(
                    "last_step",
                    object(vec![(
                        "generation",
                        object(vec![("run_id", Json::Str("other".to_string()))]),
                    )]),
                )])],
            });
        }
        if request.question == REVIEW_QUESTION {
            save_episode_review(
                &request.home,
                &request.episode_id,
                &object(vec![
                    ("summary", Json::Str("公开复盘".to_string())),
                    (
                        "counterfactual_analysis",
                        Json::Array(vec![
                            object(vec![
                                ("scenario", Json::Str("cash".to_string())),
                                ("interpretation", Json::Str("现金。".to_string())),
                            ]),
                            object(vec![
                                ("scenario", Json::Str("buy_hold_50pct".to_string())),
                                ("interpretation", Json::Str("买持。".to_string())),
                            ]),
                        ]),
                    ),
                ]),
                Some(&audit("review-run", "synthetic-client")),
            )?;
            return Ok(RunReply {
                run_id: "review-run".to_string(),
                status: "completed".to_string(),
                episode_steps: Vec::new(),
            });
        }
        let as_of = observe_episode(&request.home, &request.episode_id)?;
        let expected = text(g(&as_of, "as_of")).to_string();
        let generation = audit("own", "synthetic-client");
        let options = DecideOptions {
            expected_as_of: Some(expected.as_str()),
            audit_context: Some(&generation),
        };
        let payload = decide_episode(
            &request.home,
            &request.episode_id,
            &short_decision("wait", None, "510300"),
            &options,
        )?;
        Ok(RunReply {
            run_id: "own".to_string(),
            status: "partial".to_string(),
            episode_steps: vec![payload],
        })
    }
}

#[test]
fn runner_partial_foreign_review_and_budget() {
    let home = temp_home("runner");
    let symbols = ["510300"];
    let created = create(&home, frames(&symbols), &symbols, 2, Vec::new());
    let id = text(g(&created, "episode_id")).to_string();
    for steps in [0, 151] {
        let backend = TestBackend {
            calls: RefCell::new(Vec::new()),
            behavior: "partial",
            seen: RefCell::new(Vec::new()),
        };
        let error = run_episode(
            Path::new("unused-home"),
            &id,
            &RunOptions {
                steps,
                ..Default::default()
            },
            &backend,
            None,
        )
        .unwrap_err();
        assert!(error.message().contains("1..150"));
        assert!(backend.calls.borrow().is_empty());
    }
    let foreign = TestBackend {
        calls: RefCell::new(Vec::new()),
        behavior: "foreign",
        seen: RefCell::new(Vec::new()),
    };
    let batch = run_episode(
        &home,
        &id,
        &RunOptions {
            steps: 60,
            include_review: false,
            stream: true,
            ..Default::default()
        },
        &foreign,
        None,
    )
    .unwrap();
    assert_eq!(num(g(&batch, "generated_steps")), 0.0);
    assert_eq!(text(g(&batch, "status")), "partial");
    assert_eq!(foreign.calls.borrow().len(), 1);
    assert!(foreign.calls.borrow()[0].2);
    assert_eq!(
        num(g(&observe_episode(&home, &id).unwrap(), "steps_completed")),
        0.0
    );
    let partial = TestBackend {
        calls: RefCell::new(Vec::new()),
        behavior: "partial",
        seen: RefCell::new(Vec::new()),
    };
    let events: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut progress = |kind: &str, _payload: serde_json::Value| {
        events.lock().unwrap().push(kind.to_string());
    };
    let on_progress: Option<ProgressCallback<'_>> = Some(&mut progress);
    let options = RunOptions {
        steps: 60,
        include_review: true,
        stream: true,
        model: Some("synthetic-model".to_string()),
        client: Some(Arc::new(7u8)),
        ..Default::default()
    };
    let dotted_home = home.join(".").join(".");
    let batch = run_episode(&dotted_home, &id, &options, &partial, on_progress).unwrap();
    let resolved_home = qagent_paper::persist::resolve_path(&home);
    assert_eq!(
        partial.seen.borrow().as_slice(),
        [format!(
            "home={};model=Some(\"synthetic-model\");client=true;progress=true",
            resolved_home.display()
        )]
    );
    assert_eq!(
        events.lock().unwrap().as_slice(),
        ["tokens", "episode_decision"]
    );
    assert_eq!(num(g(&batch, "generated_steps")), 1.0);
    assert_eq!(text(g(&batch, "status")), "partial");
    assert_eq!(partial.calls.borrow().len(), 1);
    assert_eq!(
        num(g(&observe_episode(&home, &id).unwrap(), "steps_completed")),
        1.0
    );

    let home2 = temp_home("runner-review");
    let created = create(&home2, frames(&symbols), &symbols, 1, Vec::new());
    let id2 = text(g(&created, "episode_id")).to_string();
    let options = DecideOptions {
        expected_as_of: None,
        audit_context: Some(&audit("finish", "synthetic-model")),
    };
    decide_episode(
        &home2,
        &id2,
        &short_decision("wait", None, "510300"),
        &options,
    )
    .unwrap();
    let review_backend = TestBackend {
        calls: RefCell::new(Vec::new()),
        behavior: "review",
        seen: RefCell::new(Vec::new()),
    };
    let batch = run_episode(
        &home2,
        &id2,
        &RunOptions {
            steps: 60,
            include_review: true,
            stream: true,
            ..Default::default()
        },
        &review_backend,
        None,
    )
    .unwrap();
    assert_eq!(num(g(&batch, "generated_steps")), 0.0);
    assert_eq!(arr(g(&batch, "runs")).len(), 1);
    assert_eq!(
        arr(g(&batch, "runs"))[0]
            .get("phase")
            .and_then(Json::as_str),
        Some("review")
    );
    assert_eq!(review_backend.calls.borrow().len(), 1);
    assert_eq!(review_backend.calls.borrow()[0].0, REVIEW_QUESTION);
    assert!(g(&episode_trajectory(&home2, &id2).unwrap(), "review")
        .as_object()
        .is_some());
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&home2);
    let _ = QUESTION;
}

fn valid_trajectory_step(
    portfolio_before: Json,
    action: &str,
    symbol: &str,
    symbols: Vec<String>,
) -> Json {
    let ref_id = "metric:510300:2024-04-01:return_20d";
    let mut decision = object(vec![
        ("action", Json::Str(action.to_string())),
        ("symbol", Json::Str(symbol.to_string())),
        ("target_weight", Json::Float(0.0)),
        ("reasoning_summary", Json::Str("理由".to_string())),
        ("hypothesis", Json::Str("假设".to_string())),
        (
            "evidence_ids",
            Json::Array(vec![Json::Str("m".to_string())]),
        ),
        (
            "metric_refs",
            Json::Array(vec![Json::Str(ref_id.to_string())]),
        ),
        (
            "alternatives",
            Json::Array(vec![
                object(vec![
                    ("action", Json::Str("buy".to_string())),
                    ("reason", Json::Str("买".to_string())),
                ]),
                object(vec![
                    ("action", Json::Str("hold".to_string())),
                    ("reason", Json::Str("持".to_string())),
                ]),
                object(vec![
                    ("action", Json::Str("wait".to_string())),
                    ("reason", Json::Str("等".to_string())),
                ]),
            ]),
        ),
        (
            "risk_plan",
            object(vec![
                ("invalidation", Json::Str("反证".to_string())),
                (
                    "exit_conditions",
                    Json::Array(vec![Json::Str("退出".to_string())]),
                ),
                (
                    "review_triggers",
                    Json::Array(vec![Json::Str("重查".to_string())]),
                ),
            ]),
        ),
        (
            "management",
            object(vec![
                ("what_changed", Json::Str("变化".to_string())),
                ("prior_thesis_status", Json::Str("new".to_string())),
                ("why_action_now", Json::Str("现在".to_string())),
            ]),
        ),
        ("uncertainties", Json::Array(Vec::new())),
    ]);
    if action == "sell" {
        set_key(&mut decision, "target_weight", Json::Float(0.0));
    }
    object(vec![
        ("episode_id", Json::Str("e".repeat(32))),
        ("sample_origin", Json::Str("synthetic_test".to_string())),
        (
            "opportunity",
            object(vec![
                ("trigger", Json::Str("事件".to_string())),
                ("hypothesis", Json::Str("假设".to_string())),
            ]),
        ),
        (
            "symbols",
            Json::Array(symbols.into_iter().map(Json::Str).collect()),
        ),
        (
            "steps",
            Json::Array(vec![object(vec![
                ("step_id", Json::Str("s1".to_string())),
                ("as_of", Json::Str("2024-04-01".to_string())),
                ("execution_date", Json::Str("2024-04-02".to_string())),
                ("decision", decision),
                ("portfolio_before", portfolio_before),
                (
                    "portfolio_after",
                    object(vec![("positions", Json::Object(Vec::new()))]),
                ),
                (
                    "fills",
                    Json::Array(vec![object(vec![
                        ("symbol", Json::Str(symbol.to_string())),
                        ("side", Json::Str("buy".to_string())),
                        ("quantity", Json::float(1.0)),
                        ("price", Json::float(10.0)),
                    ])]),
                ),
                (
                    "tools",
                    Json::Array(vec![object(vec![
                        ("call_id", Json::Str("c1".to_string())),
                        ("name", Json::Str("episode_analyze".to_string())),
                        ("status", Json::Str("success".to_string())),
                        ("as_of", Json::Str("2024-04-01".to_string())),
                        (
                            "result",
                            object(vec![
                                ("source_id", Json::Str("m".to_string())),
                                (
                                    "metric_refs",
                                    Json::Array(vec![Json::Str(ref_id.to_string())]),
                                ),
                                ("metrics", object(vec![("return_20d", Json::float(1.0))])),
                            ]),
                        ),
                    ])]),
                ),
                (
                    "evidence",
                    Json::Array(vec![object(vec![
                        ("source_id", Json::Str("m".to_string())),
                        ("title", Json::Str("资料".to_string())),
                        ("available_at", Json::Str("2024-04-01".to_string())),
                        (
                            "facts",
                            Json::Array(vec![object(vec![(
                                "statement",
                                Json::Str("事实".to_string()),
                            )])]),
                        ),
                    ])]),
                ),
                (
                    "metrics",
                    object(vec![(
                        ref_id,
                        object(vec![
                            ("value", Json::float(1.0)),
                            ("as_of", Json::Str("2024-04-01".to_string())),
                        ]),
                    )]),
                ),
                (
                    "generation",
                    object(vec![
                        ("run_id", Json::Str("r".to_string())),
                        ("model", Json::Str("m".to_string())),
                    ]),
                ),
            ])]),
        ),
        (
            "result",
            object(vec![("status", Json::Str("active".to_string()))]),
        ),
        ("program_result", Json::Null),
        ("review", Json::Null),
    ])
}

#[test]
fn reviewer_boundaries_and_protocol_validation() {
    // F1: characters, not bytes, bound the review projection.
    let step_with_reasoning = |reasoning: String| {
        object(vec![
            ("episode_id", Json::Str("e".repeat(32))),
            ("sample_origin", Json::Str("synthetic_test".to_string())),
            (
                "steps",
                Json::Array(vec![object(vec![
                    ("step_id", Json::Str("s1".to_string())),
                    ("as_of", Json::Str("2024-04-01".to_string())),
                    (
                        "decision",
                        object(vec![
                            ("reasoning_summary", Json::Str(reasoning)),
                            ("evidence_ids", Json::Array(Vec::new())),
                            ("metric_refs", Json::Array(Vec::new())),
                        ]),
                    ),
                    ("metrics", Json::Object(Vec::new())),
                    ("evidence", Json::Array(Vec::new())),
                ])]),
            ),
        ])
    };
    let projected = review_projection(
        &step_with_reasoning("决策依据".repeat(12_000)),
        &object(vec![("counterfactuals", Json::Array(Vec::new()))]),
    )
    .unwrap();
    let projected_step = &arr(g(g(&projected, "trajectory"), "steps"))[0];
    assert_eq!(
        g(g(projected_step, "decision"), "reasoning_summary")
            .as_str()
            .unwrap()
            .chars()
            .count(),
        48_000
    );
    let error = review_projection(
        &step_with_reasoning("决策依据".repeat(30_000)),
        &object(vec![("counterfactuals", Json::Array(Vec::new()))]),
    )
    .unwrap_err();
    assert!(error.message().contains("分段审阅"));
    // F6/F7: external-trajectory defaults.
    let rendered = render_episode(
        &object(vec![
            ("episode_id", Json::Str("e".repeat(32))),
            ("sample_origin", Json::Str("synthetic_test".to_string())),
            ("steps", Json::Array(Vec::new())),
        ]),
        None,
    )
    .unwrap();
    assert!(rendered.contains("## 机会发现\n\n{}\n"));
    let projected = review_projection(
        &object(vec![
            ("episode_id", Json::Str("e".repeat(32))),
            (
                "steps",
                Json::Array(vec![object(vec![
                    ("step_id", Json::Str("s1".to_string())),
                    ("as_of", Json::Str("2024-04-01".to_string())),
                    (
                        "decision",
                        object(vec![
                            (
                                "evidence_ids",
                                Json::Array(vec![Json::Str("cit".to_string())]),
                            ),
                            ("metric_refs", Json::Array(Vec::new())),
                        ]),
                    ),
                    ("metrics", Json::Object(Vec::new())),
                    (
                        "evidence",
                        Json::Array(vec![object(vec![
                            ("source_id", Json::Str("cit".to_string())),
                            ("title", Json::Str("t".to_string())),
                            ("available_at", Json::Str("2024-04-01".to_string())),
                            ("url", Json::Str("u".to_string())),
                        ])]),
                    ),
                ])]),
            ),
        ]),
        &object(vec![("counterfactuals", Json::Array(Vec::new()))]),
    )
    .unwrap();
    assert_eq!(
        text(g(
            g(g(g(&projected, "trajectory"), "cited_sources"), "cit"),
            "content"
        )),
        ""
    );

    // F5: list positions / dict rows missing quantity count as zero.
    let a = valid_trajectory_step(
        object(vec![
            (
                "positions",
                Json::Array(vec![object(vec![
                    ("symbol", Json::Str("510300".to_string())),
                    ("quantity", Json::int(100)),
                ])]),
            ),
            ("actual_weights", object(vec![("510300", Json::float(0.5))])),
        ]),
        "sell",
        "159915",
        vec!["510300".to_string(), "159915".to_string()],
    );
    let assessed = assess_episode(&a, None).unwrap();
    assert_eq!(
        g(g(&assessed, "checks"), "decisions_valid").as_bool(),
        Some(false)
    );
    assert!(g(&assessed, "gaps")
        .dumps()
        .contains("no position to manage"));
    let b = valid_trajectory_step(
        object(vec![
            (
                "positions",
                object(vec![(
                    "510300",
                    object(vec![
                        ("symbol", Json::Str("510300".to_string())),
                        ("weight", Json::float(0.5)),
                    ]),
                )]),
            ),
            ("actual_weights", object(vec![("510300", Json::float(0.5))])),
        ]),
        "sell",
        "510300",
        vec!["510300".to_string()],
    );
    let assessed = assess_episode(&b, None).unwrap();
    assert_eq!(
        g(g(&assessed, "checks"), "decisions_valid").as_bool(),
        Some(false)
    );
    let c = valid_trajectory_step(
        object(vec![(
            "positions",
            Json::Array(vec![object(vec![
                ("symbol", Json::Str("510300".to_string())),
                ("quantity", Json::int(100)),
            ])]),
        )]),
        "sell",
        "510300",
        vec!["510300".to_string(), "159915".to_string()],
    );
    let portfolio_step = &arr(g(&c, "steps"))[0];
    assert!(portfolio_step.get("portfolio_before").is_some());
    assert_eq!(
        g(
            g(&assess_episode(&c, None).unwrap(), "checks"),
            "final_position_flat"
        )
        .as_bool(),
        Some(true)
    );

    // F8: Python str.strip control whitespace vs Rust trim.
    let mut ctrl = object(vec![
        ("action", Json::Str("wait".to_string())),
        ("symbol", Json::Str("510300".to_string())),
        ("target_weight", Json::Null),
        ("reasoning_summary", Json::Str("\u{1c}".to_string())),
        ("hypothesis", Json::Str("h".to_string())),
        ("evidence_ids", Json::Array(Vec::new())),
        ("metric_refs", Json::Array(Vec::new())),
        (
            "alternatives",
            Json::Array(vec![
                object(vec![
                    ("action", Json::Str("buy".to_string())),
                    ("reason", Json::Str("买".to_string())),
                ]),
                object(vec![
                    ("action", Json::Str("hold".to_string())),
                    ("reason", Json::Str("持".to_string())),
                ]),
                object(vec![
                    ("action", Json::Str("wait".to_string())),
                    ("reason", Json::Str("等".to_string())),
                ]),
            ]),
        ),
        (
            "risk_plan",
            object(vec![
                ("invalidation", Json::Str("反".to_string())),
                ("exit_conditions", Json::Str("退".to_string())),
                ("review_triggers", Json::Str("查".to_string())),
            ]),
        ),
        (
            "management",
            object(vec![
                ("what_changed", Json::Str("变".to_string())),
                ("prior_thesis_status", Json::Str("new".to_string())),
                ("why_action_now", Json::Str("现".to_string())),
            ]),
        ),
        ("uncertainties", Json::Array(Vec::new())),
    ]);
    let symbols: std::collections::HashSet<String> = ["510300".to_string()].into_iter().collect();
    let empty: std::collections::HashSet<String> = std::collections::HashSet::new();
    assert!(validate_decision(&ctrl, &symbols, &empty, &empty, None)
        .unwrap_err()
        .message()
        .contains("reasoning_summary"));
    set_key(
        &mut ctrl,
        "reasoning_summary",
        Json::Str("理由".to_string()),
    );
    set_key(&mut ctrl, "hypothesis", Json::Str("\u{1c}".to_string()));
    assert!(validate_decision(&ctrl, &symbols, &empty, &empty, None)
        .unwrap_err()
        .message()
        .contains("hypothesis"));
    assert!(opportunity_value(Some(&object(vec![
        ("event", Json::Str("\u{1c}".to_string())),
        ("hypothesis", Json::Str("h".to_string()))
    ])))
    .is_err());
    assert!(opportunity_value(Some(&object(vec![
        ("event", Json::Str("\u{85}".to_string())),
        ("hypothesis", Json::Str("h".to_string()))
    ])))
    .is_err());

    // F9: common casefold folds.
    assert_eq!(casefold("Straße"), "strasse");
    assert_eq!(casefold("STRASSE"), "strasse");
    let home = temp_home("casefold");
    let symbols_arr = ["510300"];
    let created = create(
        &home,
        frames(&symbols_arr),
        &symbols_arr,
        2,
        vec![object(vec![
            ("id", Json::Str("s1".to_string())),
            ("title", Json::Str("Straße".to_string())),
            (
                "available_at",
                Json::Str("2024-04-01T10:00:00+08:00".to_string()),
            ),
            ("content", Json::Str("die Straße ist lang".to_string())),
        ])],
    );
    let id = text(g(&created, "episode_id"));
    assert_eq!(
        text(
            &arr(g(
                &search_episode_evidence(&home, id, "STRASSE", 8).unwrap(),
                "source_ids"
            ))[0]
        ),
        "s1"
    );
    assert_eq!(
        text(
            &arr(g(
                &search_episode_evidence(&home, id, "ss", 8).unwrap(),
                "source_ids"
            ))[0]
        ),
        "s1"
    );
    let _ = std::fs::remove_dir_all(&home);

    // F4: export blocked by a regular file maps to FileExistsError with Python-style text.
    let home = temp_home("export-blocked");
    let created = create(&home, frames(&symbols_arr), &symbols_arr, 1, Vec::new());
    let id = text(g(&created, "episode_id"));
    std::fs::write(home.join("episode_exports"), b"block").unwrap();
    let error = export_episode(&home, id).unwrap_err();
    assert_eq!(error.class_name(), "FileExistsError");
    assert!(
        error.message().contains("episode_exports"),
        "{}",
        error.message()
    );
    assert!(
        error.message().starts_with("[WinError 183]") || error.message().starts_with("[Errno 17]"),
        "{}",
        error.message()
    );
    std::fs::remove_file(home.join("episode_exports")).unwrap();
    export_episode(&home, id).unwrap();

    // F10.4: protocol loading mirrors expert._read_json (missing/malformed/version/size).
    let missing = load_protocol(&home.join("missing.json")).unwrap_err();
    assert_eq!(missing.class_name(), "FileNotFoundError");
    std::fs::write(home.join("bad.json"), "{bad").unwrap();
    assert_eq!(
        load_protocol(&home.join("bad.json")).unwrap_err().message(),
        "研究资料不是有效 UTF-8 JSON"
    );
    std::fs::write(home.join("schema.json"), r#"{"schema_version": 2}"#).unwrap();
    assert_eq!(
        load_protocol(&home.join("schema.json"))
            .unwrap_err()
            .message(),
        "研究资料版本无效"
    );
    std::fs::write(
        home.join("big.json"),
        format!(r#"{{"schema_version": 1, "x": "{}"}}"#, "y".repeat(33_000)),
    )
    .unwrap();
    assert_eq!(
        load_protocol(&home.join("big.json")).unwrap_err().message(),
        "研究资料超过大小上限"
    );
    let _ = std::fs::remove_dir_all(&home);
}
