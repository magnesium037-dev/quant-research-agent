//! Real end-to-end: `qagent_agent::run_research` + `ScriptedModelClient` driving a full
//! `qagent-episode` lifecycle through the real `EpisodeBridge` adapter, `run_episode` and the
//! real runner backend (no Python, no network, no live model, no fake state).

use std::collections::HashMap;
use std::sync::Arc;

use qagent_data::time::{date_to_days, days_to_date, format_date};
use qagent_episode::episode::{
    create_episode, episode_trajectory, read_state, CreateOptions, SourcesInput,
};
use qagent_episode::export_episode;
use qagent_episode::provider::{HistoryInput, HistorySource};
use qagent_episode::runner::run_episode;
use qagent_episode::runtime::load_default_protocol;
use qagent_integration::{runner_options, AgentRunnerBackend, EpisodeAgentBridge};
use qagent_llm::ModelClient;
use qagent_paper::Json as PaperJson;
use serde_json::{json, Value};

fn v(value: &PaperJson) -> Value {
    value.to_serde().expect("json conversion")
}

fn weekdays(count: usize) -> Vec<jiff::civil::Date> {
    let mut dates = Vec::with_capacity(count);
    let mut day = date_to_days(jiff::civil::Date::new(2024, 1, 1).unwrap());
    while dates.len() < count {
        let date = days_to_date(day).unwrap();
        if date.weekday().to_monday_zero_offset() < 5 {
            dates.push(date);
        }
        day += 1;
    }
    dates
}

fn temp_home(tag: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "qagent-episode-e2e-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn frames(dates: &[jiff::civil::Date]) -> HashMap<String, HistoryInput> {
    let closes = [11.6_f64, 11.9, 11.7, 11.2, 11.0, 10.9];
    let mut rows = Vec::new();
    for (index, _date) in dates.iter().enumerate() {
        let opening = 10.0 + index as f64 * 0.02;
        let close = if (66..72).contains(&index) {
            closes[index - 66]
        } else {
            opening
        };
        rows.push([
            opening,
            opening.max(close) + 0.1,
            opening.min(close) - 0.1,
            close,
            1000.0 + index as f64,
        ]);
    }
    let mut map = HashMap::new();
    map.insert(
        "510300".to_string(),
        HistoryInput {
            dates: dates.to_vec(),
            rows,
            adjust: Some("hfq".to_string()),
            source: Some("synthetic_fixture".to_string()),
            fetched_at: None,
        },
    );
    map
}

fn tool_message(calls: Vec<(&str, &str, Value)>) -> qagent_agent::testing::ScriptedResponse {
    let tool_calls: Vec<Value> = calls
        .into_iter()
        .map(|(id, name, arguments)| {
            json!({
                "id": id,
                "type": "function",
                "function": {"name": name, "arguments": arguments.to_string()}
            })
        })
        .collect();
    qagent_agent::testing::ScriptedResponse::message(&json!({
        "choices": [{
            "message": {
                "content": null,
                "reasoning_content": "synthetic private reasoning (must not persist)",
                "tool_calls": tool_calls
            }
        }]
    }))
}

fn text_message(content: &str) -> qagent_agent::testing::ScriptedResponse {
    qagent_agent::testing::ScriptedResponse::message(&json!({
        "choices": [{"message": {"content": content}}]
    }))
}

fn decision(as_of: &str, action: &str, weight: Option<f64>, index: usize) -> Value {
    let (prior, status) = if index == 0 {
        ("未入场", "new")
    } else if matches!(action, "reduce" | "sell") {
        ("increase", "weakened")
    } else if index == 1 {
        ("buy", "supported")
    } else {
        ("hold", "supported")
    };
    let mut rows = vec![
        ("action".to_string(), json!(action)),
        ("symbol".to_string(), json!("510300")),
    ];
    if let Some(weight) = weight {
        rows.push(("target_weight".to_string(), json!(weight)));
    }
    rows.extend([
        (
            "reasoning_summary".to_string(),
            json!(format!(
                "当时价格与均线已核对，与前次 {prior} 对照，按合成证据选择 {action}。"
            )),
        ),
        (
            "hypothesis".to_string(),
            json!("合成政策支持趋势，但需求和回撤构成反证。"),
        ),
        ("evidence_ids".to_string(), json!(["risk", "policy"])),
        (
            "metric_refs".to_string(),
            json!([
                format!("metric:510300:{as_of}:price"),
                format!("metric:510300:{as_of}:return_1d")
            ]),
        ),
        (
            "alternatives".to_string(),
            json!([
                {"action": "buy", "reason": "空仓可入场，有仓时新增风险需按increase判断。"},
                {"action": "wait", "reason": "无仓可以等待，有仓则不适用。"},
                {"action": "hold", "reason": "有仓可以维持，无仓则不适用。"}
            ]),
        ),
        (
            "risk_plan".to_string(),
            json!({
                "invalidation": "需求反证强化且趋势跌破20日均线则复核。",
                "exit_conditions": ["趋势和政策假设共同弱化则退出。"],
                "review_triggers": ["下一交易日收盘后重查指标。"],
                "max_loss_pct": 5
            }),
        ),
        (
            "management".to_string(),
            json!({
                "what_changed": format!("前次动作为 {prior}，本时点价格与证据已更新。"),
                "prior_thesis_status": status,
                "why_action_now": "对照本日新增价格和原假设，按风险预算作本次选择。"
            }),
        ),
        (
            "uncertainties".to_string(),
            json!(["下一开盘跳空及政策效果未知。"]),
        ),
    ]);
    let mut map = serde_json::Map::new();
    for (key, value) in rows {
        map.insert(key, value);
    }
    Value::Object(map)
}

fn review_value() -> Value {
    let mut reviews = Vec::new();
    for index in 0..6 {
        reviews.push(json!({
            "step_id": format!("s{}", index + 1),
            "assessment": "复核当时资料与指标均已引用；事后结果不能倒灌判断。"
        }));
    }
    json!({
        "summary": "合成生命周期闭环，仅验证真实 agent 循环与账本。",
        "thesis_outcome": "合成趋势随后转弱，减仓与退出记录已保留。",
        "decision_reviews": reviews,
        "counterfactual_analysis": [
            {"scenario": "cash", "interpretation": "现金基准无收益，不能归因择时。"},
            {"scenario": "buy_hold_50pct", "interpretation": "买持仓位与模型不同，差额不能全部归于择时。"}
        ],
        "failures_and_luck": ["合成路径与脚本动作不能证明模型能力。"],
        "lessons": ["先核查工具返回，再比较动作，保持费用和时序。"],
        "limitations": ["合成行情、假模型，不是实际策略验证。"]
    })
}

fn model_responses(
    as_ofs: &[String],
    submit_review: bool,
) -> Vec<qagent_agent::testing::ScriptedResponse> {
    let lifecycle = [
        ("buy", Some(0.2)),
        ("increase", Some(0.5)),
        ("hold", None),
        ("reduce", Some(0.1)),
        ("sell", Some(0.0)),
        ("wait", None),
    ];
    let mut responses = Vec::new();
    for (index, ((action, weight), as_of)) in lifecycle.iter().zip(as_ofs).enumerate() {
        responses.push(tool_message(vec![
            (&format!("observe-{index}"), "episode_observe", json!({})),
            (
                &format!("search-{index}"),
                "episode_search",
                json!({"query": "", "limit": 8}),
            ),
            (
                &format!("analyze-{index}"),
                "episode_analyze",
                json!({"symbol": "510300", "lookback": 60}),
            ),
        ]));
        let chosen = decision(as_of, action, *weight, index);
        responses.push(tool_message(vec![(
            &format!("decide-{index}"),
            "episode_decide",
            json!({"decision": chosen}),
        )]));
        responses.push(text_message(&format!(
            "第 {} 个时点的研究与决策已记录，成交数字以程序结果为准。",
            index + 1
        )));
    }
    if submit_review {
        responses.push(tool_message(vec![(
            "outcome-0",
            "episode_outcome",
            json!({}),
        )]));
        responses.push(tool_message(vec![(
            "submit-review-0",
            "episode_submit_review",
            json!({"review": review_value()}),
        )]));
        responses.push(text_message("复盘已提交，人类质量审查待完成。"));
    } else {
        // Negative path: the model only returns final text in the review run and never calls
        // episode_submit_review (nor episode_outcome).
        responses.push(text_message("本轮只提交公开说明，未调用提交复盘工具。"));
    }
    responses
}

#[test]
fn real_agent_loop_drives_full_episode_through_bridge_and_runner() {
    let home = temp_home("full");
    let dates = weekdays(90);
    let as_ofs: Vec<String> = (0..6).map(|index| format_date(dates[65 + index])).collect();
    let sources = PaperJson::parse(
        r#"[{"id":"policy","title":"合成政策事实","available_at":"2024-01-01T10:00:00+08:00","content":"合成政策工具已公布。","url":"https://example.org/policy"},
            {"id":"risk","title":"合成风险事实","available_at":"2024-01-01T11:00:00+08:00","content":"合成经济需求仍偏弱。","url":"https://example.org/risk"},
            {"id":"future","title":"未来禁止资料","available_at":"2025-01-01T11:00:00+08:00","content":"此后价格结果，不应提前出现。"}]"#,
    )
    .unwrap();
    let options = CreateOptions {
        symbols: Some(vec!["510300".to_string()]),
        initial_cash: None,
        histories: Some(frames(&dates)),
        calendar: Some(dates.clone()),
        history_source: HistorySource::Tencent,
        sources: SourcesInput::Value(sources),
        opportunity: None,
        provider: None,
        clock: None,
    };
    let created = v(&create_episode(
        &home,
        &format_date(dates[66]),
        &format_date(dates[71]),
        &options,
    )
    .unwrap());
    let episode_id = created["episode_id"].as_str().unwrap().to_string();
    assert_eq!(created["as_of"].as_str(), Some("2024-04-01"));
    assert_eq!(created["sample_origin"].as_str(), Some("synthetic_test"));

    let protocol = load_default_protocol().unwrap();
    let bridge = EpisodeAgentBridge::new(home.clone(), protocol);
    let client: Arc<dyn ModelClient> = Arc::new(qagent_agent::testing::ScriptedModelClient::new(
        model_responses(&as_ofs, true),
    ));
    let backend = AgentRunnerBackend::new(home.clone(), bridge);
    let mut events: Vec<(String, Value)> = Vec::new();
    let mut progress = |kind: &str, value: Value| events.push((kind.to_string(), value));
    let run_options = runner_options(
        60,
        true,
        false,
        Some("synthetic-model".to_string()),
        Some(client.clone()),
    );
    let batch = v(&run_episode(
        &home,
        &episode_id,
        &run_options,
        &backend,
        Some(&mut progress),
    )
    .unwrap());
    drop(progress);

    // The real agent loop ran 7 times (6 decision days + 1 review), each with 3 model calls.
    let results = backend.results();
    assert_eq!(results.len(), 7, "agent runs");
    assert_eq!(batch["status"], "completed", "batch: {batch}");
    assert_eq!(batch["generated_steps"], 6);
    assert_eq!(batch["episode_status"], "completed");
    let runs = batch["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 7);
    assert_eq!(
        runs.iter()
            .map(|run| run["phase"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["decision", "decision", "decision", "decision", "decision", "decision", "review"]
    );
    for (index, result) in results.iter().enumerate() {
        assert_eq!(
            result["status"], "completed",
            "run {index} report: {}",
            result["report"]
        );
        let report = result["report"].as_str().unwrap();
        assert!(
            report.starts_with("# 完整交易研究轨迹"),
            "run {index} report head"
        );
        assert!(
            report.contains("本轮研究说明"),
            "run {index} answer included"
        );
        assert!(
            !report.contains("synthetic private reasoning"),
            "private reasoning must not leak into reports"
        );
        if index < 6 {
            assert_eq!(result["episode_steps"].as_array().unwrap().len(), 1);
            assert_eq!(result["episode_phase"], "decision");
        } else {
            assert!(result["episode_steps"].as_array().unwrap().is_empty());
            assert_eq!(result["episode_phase"], "review");
        }
    }
    assert!(
        backend.bridge().errors().is_empty(),
        "bridge errors: {:?}",
        backend.bridge().errors()
    );
    // The same progress callback reached the agent (tool/tokens events) and the runner.
    let kinds: std::collections::HashSet<&str> =
        events.iter().map(|(kind, _)| kind.as_str()).collect();
    assert!(
        kinds.contains("episode_decision"),
        "runner events: {kinds:?}"
    );
    assert!(kinds.contains("tool"), "agent tool events: {kinds:?}");
    assert!(kinds.contains("request"), "agent request events: {kinds:?}");
    assert!(
        kinds.contains("tool_start") && kinds.contains("tool_end"),
        "agent tool lifecycle events: {kinds:?}"
    );
    assert_eq!(
        events
            .iter()
            .filter(|(kind, _)| kind == "episode_decision")
            .count(),
        6
    );

    // Persisted trajectory, ledger, review and assessment.
    let trajectory = v(&episode_trajectory(&home, &episode_id).unwrap());
    let steps = trajectory["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 6);
    assert_eq!(
        steps
            .iter()
            .map(|row| row["decision"]["action"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["buy", "increase", "hold", "reduce", "sell", "wait"]
    );
    for (index, row) in steps.iter().enumerate() {
        let tools = row["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 4, "step {index} tools");
        let expected_ids = [
            format!("observe-{index}"),
            format!("search-{index}"),
            format!("analyze-{index}"),
            format!("decide-{index}"),
        ];
        assert_eq!(
            tools
                .iter()
                .map(|tool| tool["call_id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            expected_ids.iter().map(String::as_str).collect::<Vec<_>>()
        );
        assert!(tools.iter().all(|tool| tool["status"] == "success"));
        assert_eq!(row["generation"]["model"], "synthetic-model");
        assert_eq!(row["generation"]["model_run"], false);
        assert_eq!(row["generation"]["protocol_id"], "trade_lifecycle_v1");
        assert_eq!(row["generation"]["prompt_version"], 3);
        assert!(row["audit_attached"].as_bool().unwrap());
    }
    assert!(steps.iter().any(|row| row["fills"]
        .as_array()
        .unwrap()
        .iter()
        .any(|fill| fill["side"] == "buy")));
    assert!(steps.iter().any(|row| row["fills"]
        .as_array()
        .unwrap()
        .iter()
        .any(|fill| fill["side"] == "sell")));
    assert!(trajectory["review"].as_object().is_some());
    assert_eq!(trajectory["review_generation"]["model"], "synthetic-model");
    assert_eq!(trajectory["sample_origin"], "synthetic_test");
    let assessment = &batch["assessment"];
    assert_eq!(
        assessment["sample_kind"], "closed_trade_episode",
        "assessment: {assessment}"
    );
    assert_eq!(assessment["lifecycle_complete"], true);
    assert_eq!(assessment["research_chain_complete"], true);
    assert_eq!(assessment["countable_model_episode"], false);
    assert_eq!(assessment["sample_origin"], "synthetic_test");
    assert_eq!(
        assessment["domain_quality_review"]["status"],
        "pending_human"
    );
    assert!(
        assessment["gaps"].as_array().unwrap().is_empty(),
        "gaps: {}",
        assessment["gaps"]
    );

    let state = v(&read_state(&home, &episode_id).unwrap());
    assert_eq!(state["cursor"], 6);
    assert_eq!(state["steps"].as_array().unwrap().len(), 6);
    assert!(state["public_review"].as_object().is_some());
    // The real loop also wrote its own run history into the in-memory store per run; the
    // captured results carry run ids matching each step generation.
    let generation_ids: Vec<&str> = steps
        .iter()
        .map(|row| row["generation"]["run_id"].as_str().unwrap())
        .collect();
    for (index, run_id) in generation_ids.iter().enumerate() {
        assert_eq!(results[index]["run_id"].as_str(), Some(*run_id));
    }

    // Export and assessment files produced by the same closed trajectory.
    let exported = v(&export_episode(&home, &episode_id).unwrap());
    assert_eq!(
        exported["assessment"]["sample_kind"],
        "closed_trade_episode"
    );
    let report_path = exported["paths"]["report"].as_str().unwrap();
    let report = std::fs::read_to_string(report_path).unwrap();
    assert!(report.starts_with("# 完整交易研究轨迹"));
    assert!(report.contains("公开判断依据"));
    assert!(report.contains("合成生命周期闭环"));
    let assessment_path = exported["paths"]["assessment"].as_str().unwrap();
    let assessment_file = std::fs::read_to_string(assessment_path).unwrap();
    assert!(assessment_file.contains("\"sample_kind\": \"closed_trade_episode\""));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn missing_review_submission_propagates_gap_and_marks_partial() {
    // Real agent loop + fake model: 6 full decision runs, then the review run returns only
    // text (no episode_submit_review). `render_run` appends the review gap to the shared
    // failures list; the agent must therefore report status=partial (Python behavior), the
    // runner must add "结果与反事实复盘尚未完整保存。", and the batch/assessment must not
    // claim a complete reviewed episode.
    let home = temp_home("no-review");
    let dates = weekdays(90);
    let as_ofs: Vec<String> = (0..6).map(|index| format_date(dates[65 + index])).collect();
    let sources = PaperJson::parse(
        r#"[{"id":"policy","title":"合成政策事实","available_at":"2024-01-01T10:00:00+08:00","content":"合成政策工具已公布。","url":"https://example.org/policy"},
            {"id":"risk","title":"合成风险事实","available_at":"2024-01-01T11:00:00+08:00","content":"合成经济需求仍偏弱。","url":"https://example.org/risk"}]"#,
    )
    .unwrap();
    let options = CreateOptions {
        symbols: Some(vec!["510300".to_string()]),
        initial_cash: None,
        histories: Some(frames(&dates)),
        calendar: Some(dates.clone()),
        history_source: HistorySource::Tencent,
        sources: SourcesInput::Value(sources),
        opportunity: None,
        provider: None,
        clock: None,
    };
    let created = v(&create_episode(
        &home,
        &format_date(dates[66]),
        &format_date(dates[71]),
        &options,
    )
    .unwrap());
    let episode_id = created["episode_id"].as_str().unwrap().to_string();

    let protocol = load_default_protocol().unwrap();
    let bridge = EpisodeAgentBridge::new(home.clone(), protocol);
    let client: Arc<dyn ModelClient> = Arc::new(qagent_agent::testing::ScriptedModelClient::new(
        model_responses(&as_ofs, false),
    ));
    let backend = AgentRunnerBackend::new(home.clone(), bridge);
    let run_options = runner_options(
        60,
        true,
        false,
        Some("synthetic-model".to_string()),
        Some(client.clone()),
    );
    let batch = v(&run_episode(&home, &episode_id, &run_options, &backend, None).unwrap());
    let results = backend.results();
    assert_eq!(results.len(), 7);
    assert_eq!(batch["generated_steps"], 6);
    assert_eq!(batch["episode_status"], "completed");
    assert_eq!(batch["status"], "partial", "batch: {batch}");
    assert_eq!(
        batch["errors"],
        json!(["结果与反事实复盘尚未完整保存。"]),
        "runner errors must match Python"
    );
    let runs = batch["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 7);
    assert_eq!(runs[6]["phase"], "review");
    assert_eq!(runs[6]["status"], "partial");
    for (index, result) in results.iter().enumerate() {
        if index < 6 {
            assert_eq!(result["status"], "completed");
        } else {
            assert_eq!(result["status"], "partial", "review run: {result}");
            let report = result["report"].as_str().unwrap();
            assert!(
                report.contains("未保存完整的结果与反事实复盘。"),
                "report: {report}"
            );
            assert!(report.contains("## 运行缺口"), "report: {report}");
            assert!(result["episode_steps"].as_array().unwrap().is_empty());
        }
    }
    let trajectory = v(&episode_trajectory(&home, &episode_id).unwrap());
    assert!(trajectory["review"].is_null(), "review must not be saved");
    assert!(trajectory["review_generation"].is_null());
    let assessment = &batch["assessment"];
    assert_eq!(assessment["sample_kind"], "closed_trade_episode");
    assert_eq!(assessment["lifecycle_complete"], true);
    assert_eq!(assessment["checks"]["review_recorded"], false);
    assert_eq!(assessment["research_chain_complete"], false);
    assert_eq!(assessment["structurally_complete"], false);
    assert_eq!(assessment["countable_model_episode"], false);
    assert!(
        assessment["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gap| gap == "缺少对决策与假设的事后复盘。"),
        "gaps: {}",
        assessment["gaps"]
    );
    let state = v(&read_state(&home, &episode_id).unwrap());
    assert_eq!(state["cursor"], 6);
    assert!(state.get("public_review").is_none());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn zero_step_decision_round_propagates_gap_and_stops_batch() {
    // Real agent loop + fake model: the decision run returns only text (no episode_decide).
    // `render_run` appends "本时点未形成已执行决策…" to the shared failures list, so the
    // agent reports partial; the runner sees no own step and stops with the Python error.
    let home = temp_home("zero-step");
    let dates = weekdays(90);
    let sources = PaperJson::parse(
        r#"[{"id":"policy","title":"合成政策事实","available_at":"2024-01-01T10:00:00+08:00","content":"合成政策工具已公布。","url":"https://example.org/policy"},
            {"id":"risk","title":"合成风险事实","available_at":"2024-01-01T11:00:00+08:00","content":"合成经济需求仍偏弱。","url":"https://example.org/risk"}]"#,
    )
    .unwrap();
    let options = CreateOptions {
        symbols: Some(vec!["510300".to_string()]),
        initial_cash: None,
        histories: Some(frames(&dates)),
        calendar: Some(dates.clone()),
        history_source: HistorySource::Tencent,
        sources: SourcesInput::Value(sources),
        opportunity: None,
        provider: None,
        clock: None,
    };
    let created = v(&create_episode(
        &home,
        &format_date(dates[66]),
        &format_date(dates[71]),
        &options,
    )
    .unwrap());
    let episode_id = created["episode_id"].as_str().unwrap().to_string();
    let protocol = load_default_protocol().unwrap();
    let bridge = EpisodeAgentBridge::new(home.clone(), protocol);
    let client: Arc<dyn ModelClient> =
        Arc::new(qagent_agent::testing::ScriptedModelClient::new(vec![
            text_message("本轮只有文字说明，未提交任何交易决策。"),
        ]));
    let backend = AgentRunnerBackend::new(home.clone(), bridge);
    let run_options = runner_options(
        60,
        true,
        false,
        Some("synthetic-model".to_string()),
        Some(client.clone()),
    );
    let batch = v(&run_episode(&home, &episode_id, &run_options, &backend, None).unwrap());
    let results = backend.results();
    assert_eq!(results.len(), 1);
    assert_eq!(batch["generated_steps"], 0);
    assert_eq!(batch["episode_status"], "active");
    assert_eq!(batch["status"], "partial", "batch: {batch}");
    assert_eq!(
        batch["errors"],
        json!(["本轮未执行新决策，保留调查和失败，停止自动推进。"]),
        "runner errors must match Python"
    );
    let runs = batch["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["phase"], "decision");
    assert_eq!(runs[0]["status"], "partial");
    assert_eq!(results[0]["status"], "partial", "agent run: {}", results[0]);
    let report = results[0]["report"].as_str().unwrap();
    assert!(
        report.contains("本时点未形成已执行决策；实际研究工具及失败已留档。"),
        "report: {report}"
    );
    assert!(report.contains("## 运行缺口"), "report: {report}");
    let trajectory = v(&episode_trajectory(&home, &episode_id).unwrap());
    assert!(trajectory["steps"].as_array().unwrap().is_empty());
    assert!(trajectory["review"].is_null());
    let state = v(&read_state(&home, &episode_id).unwrap());
    assert_eq!(state["cursor"], 0);
    let _ = std::fs::remove_dir_all(&home);
}

// ---------------------------------------------------------------------------
// R9: error-surface e2e helpers and cases (forged reference, early outcome,
// duplicate/stale decision in one run). Python probes: forged → partial/0 step;
// early outcome → partial/1 step with failed tool + gap; duplicate → completed,
// 1 trajectory step, both episode_decide tools recorded.
// ---------------------------------------------------------------------------

fn prepare_error_episode(tag: &str, end_index: usize) -> (std::path::PathBuf, String) {
    let home = temp_home(tag);
    let dates = weekdays(90);
    let sources = PaperJson::parse(
        r#"[{"id":"policy","title":"合成政策事实","available_at":"2024-01-01T10:00:00+08:00","content":"合成政策工具已公布。","url":"https://example.org/policy"},
            {"id":"risk","title":"合成风险事实","available_at":"2024-01-01T11:00:00+08:00","content":"合成经济需求仍偏弱。","url":"https://example.org/risk"}]"#,
    )
    .unwrap();
    let options = CreateOptions {
        symbols: Some(vec!["510300".to_string()]),
        initial_cash: None,
        histories: Some(frames(&dates)),
        calendar: Some(dates.clone()),
        history_source: HistorySource::Tencent,
        sources: SourcesInput::Value(sources),
        opportunity: None,
        provider: None,
        clock: None,
    };
    let created = v(&create_episode(
        &home,
        &format_date(dates[66]),
        &format_date(dates[end_index]),
        &options,
    )
    .unwrap());
    (home, created["episode_id"].as_str().unwrap().to_string())
}

fn first_round(as_of: &str, early_outcome: bool) -> Vec<(&'static str, &'static str, Value)> {
    let mut calls: Vec<(&'static str, &'static str, Value)> = Vec::new();
    if early_outcome {
        calls.push(("outcome-0", "episode_outcome", json!({})));
    }
    calls.push(("observe-0", "episode_observe", json!({})));
    calls.push((
        "search-0",
        "episode_search",
        json!({"query": "", "limit": 8}),
    ));
    calls.push((
        "analyze-0",
        "episode_analyze",
        json!({"symbol": "510300", "lookback": 60}),
    ));
    let _ = as_of;
    calls
}

fn follow_up_round(
    as_of: &str,
    forged: bool,
    duplicate: bool,
) -> Vec<(&'static str, &'static str, Value)> {
    let mut chosen = decision(as_of, "buy", Some(0.2), 0);
    if forged {
        chosen["evidence_ids"] = json!(["future"]);
    }
    let mut calls = vec![(
        "decide-0",
        "episode_decide",
        json!({"decision": chosen.clone()}),
    )];
    if duplicate {
        let mut second = chosen;
        second["reasoning_summary"] = json!(format!(
            "{} 重复请求",
            second["reasoning_summary"].as_str().unwrap_or("")
        ));
        calls.push(("decide-1", "episode_decide", json!({"decision": second})));
    }
    calls
}

fn error_surface_responses(
    as_of: &str,
    early_outcome: bool,
    forged: bool,
    duplicate: bool,
) -> Vec<qagent_agent::testing::ScriptedResponse> {
    vec![
        tool_message(first_round(as_of, early_outcome)),
        tool_message(follow_up_round(as_of, forged, duplicate)),
        text_message("本轮研究说明已给出。"),
    ]
}

fn run_error_batch(
    home: &std::path::Path,
    episode_id: &str,
    responses: Vec<qagent_agent::testing::ScriptedResponse>,
) -> (Value, AgentRunnerBackend) {
    let protocol = load_default_protocol().unwrap();
    let bridge = EpisodeAgentBridge::new(home.to_path_buf(), protocol);
    let client: Arc<dyn ModelClient> =
        Arc::new(qagent_agent::testing::ScriptedModelClient::new(responses));
    let backend = AgentRunnerBackend::new(home.to_path_buf(), bridge);
    let run_options = runner_options(
        60,
        false,
        false,
        Some("synthetic-model".to_string()),
        Some(client),
    );
    let batch = v(&run_episode(home, episode_id, &run_options, &backend, None).unwrap());
    (batch, backend)
}

#[test]
fn forged_reference_fails_tool_and_marks_partial_without_step() {
    let (home, episode_id) = prepare_error_episode("forged", 67);
    let (batch, backend) = run_error_batch(
        &home,
        &episode_id,
        error_surface_responses("2024-04-01", false, true, false),
    );
    let results = backend.results();
    assert_eq!(results.len(), 1);
    assert_eq!(batch["status"], "partial", "batch: {batch}");
    assert_eq!(batch["generated_steps"], 0);
    assert_eq!(batch["episode_status"], "active");
    assert_eq!(batch["runs"][0]["phase"], "decision");
    assert_eq!(batch["runs"][0]["status"], "partial");
    assert_eq!(
        batch["errors"],
        json!(["本轮未执行新决策，保留调查和失败，停止自动推进。"]),
        "runner errors must match Python"
    );
    assert_eq!(results[0]["status"], "partial");
    assert!(results[0]["episode_steps"].as_array().unwrap().is_empty());
    let report = results[0]["report"].as_str().unwrap();
    assert!(
        report.contains("evidence_ids: duplicated or unobserved reference"),
        "report: {report}"
    );
    assert!(
        report.contains("未形成已执行决策") || report.contains("未执行新决策"),
        "report: {report}"
    );
    assert!(report.contains("## 运行缺口"), "report: {report}");
    let trajectory = v(&episode_trajectory(&home, &episode_id).unwrap());
    assert!(trajectory["steps"].as_array().unwrap().is_empty());
    assert!(trajectory["review"].is_null());
    let state = v(&read_state(&home, &episode_id).unwrap());
    assert_eq!(state["cursor"], 0);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn early_outcome_tool_failure_keeps_step_and_marks_partial_with_gap() {
    let (home, episode_id) = prepare_error_episode("early", 67);
    let (batch, backend) = run_error_batch(
        &home,
        &episode_id,
        error_surface_responses("2024-04-01", true, false, false),
    );
    let results = backend.results();
    assert_eq!(results.len(), 1);
    assert_eq!(batch["status"], "partial", "batch: {batch}");
    assert_eq!(batch["generated_steps"], 1);
    assert_eq!(batch["episode_status"], "active");
    assert_eq!(batch["runs"][0]["phase"], "decision");
    assert_eq!(batch["runs"][0]["status"], "partial");
    assert_eq!(
        batch["errors"],
        json!(["决策已执行并保存，但运行含缺口；已推进日不会重做。"]),
        "runner errors must match Python"
    );
    assert_eq!(results[0]["status"], "partial");
    let report = results[0]["report"].as_str().unwrap();
    assert!(
        report.contains("episode_outcome: 工具不在本轮白名单中"),
        "report: {report}"
    );
    assert!(report.contains("## 运行缺口"), "report: {report}");
    let trajectory = v(&episode_trajectory(&home, &episode_id).unwrap());
    let steps = trajectory["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 1);
    let tools = steps[0]["tools"].as_array().unwrap();
    assert_eq!(
        tools.len(),
        5,
        "early outcome + observe/search/analyze/decide"
    );
    assert_eq!(tools[0]["name"], "episode_outcome");
    assert_eq!(tools[0]["status"], "failed");
    assert_eq!(
        tools[0]["result"]["error"], "工具不在本轮白名单中",
        "tool: {}",
        tools[0]
    );
    assert!(tools[1..].iter().all(|tool| tool["status"] == "success"));
    assert_eq!(steps[0]["decision"]["action"], "buy");
    let state = v(&read_state(&home, &episode_id).unwrap());
    assert_eq!(state["cursor"], 1);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn duplicate_decision_in_one_run_is_recorded_once_but_both_tools_succeed() {
    // Direct real agent run through the bridge (not the runner): both episode_decide tool
    // calls succeed with the same payload; the persisted trajectory has one step, both
    // tool rows are retained, and the agent still completes.
    let (home, episode_id) = prepare_error_episode("duplicate", 67);
    let protocol = load_default_protocol().unwrap();
    let bridge = EpisodeAgentBridge::new(home.clone(), protocol);
    let mut store = qagent_agent::testing::MemoryStore::new()
        .with_home(home.clone())
        .with_run_id("single-duplicate");
    let client: Arc<dyn ModelClient> = Arc::new(qagent_agent::testing::ScriptedModelClient::new(
        error_surface_responses("2024-04-01", false, false, true),
    ));
    let options = qagent_agent::RunOptions {
        model: Some("synthetic-model".to_string()),
        client: Some(client),
        episode_session_id: Some(episode_id.clone()),
        episode: Some(&bridge),
        ..qagent_agent::RunOptions::default()
    };
    let result = qagent_agent::run_research("决策", &mut store, options).unwrap();
    assert_eq!(result["status"], "completed", "result: {result}");
    assert_eq!(result["episode_steps"].as_array().unwrap().len(), 1);
    assert_eq!(result["usage"]["tool_calls"], 5);
    let trajectory = v(&episode_trajectory(&home, &episode_id).unwrap());
    let steps = trajectory["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 1);
    let tools = steps[0]["tools"].as_array().unwrap();
    assert_eq!(
        tools.len(),
        5,
        "observe/search/analyze + two episode_decide"
    );
    let decides: Vec<&Value> = tools
        .iter()
        .filter(|tool| tool["name"] == "episode_decide")
        .collect();
    assert_eq!(decides.len(), 2);
    assert!(decides.iter().all(|tool| tool["status"] == "success"));
    assert_eq!(decides[0]["result"], decides[1]["result"]);
    let state = v(&read_state(&home, &episode_id).unwrap());
    assert_eq!(state["cursor"], 1);
    assert_eq!(state["steps"].as_array().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn real_sqlite_store_drives_full_lifecycle_with_scripted_model() {
    // R3 offline slice: real SQLite `store::Store` + real `qagent_agent::run_research` +
    // `EpisodeBridge` + `ScriptedModelClient` over a full 6-day lifecycle and review.
    let home = temp_home("sqlite-store");
    let dates = weekdays(90);
    let as_ofs: Vec<String> = (0..6).map(|index| format_date(dates[65 + index])).collect();
    let sources = PaperJson::parse(
        r#"[{"id":"policy","title":"合成政策事实","available_at":"2024-01-01T10:00:00+08:00","content":"合成政策工具已公布。","url":"https://example.org/policy"},
            {"id":"risk","title":"合成风险事实","available_at":"2024-01-01T11:00:00+08:00","content":"合成经济需求仍偏弱。","url":"https://example.org/risk"}]"#,
    )
    .unwrap();
    let options = CreateOptions {
        symbols: Some(vec!["510300".to_string()]),
        initial_cash: None,
        histories: Some(frames(&dates)),
        calendar: Some(dates.clone()),
        history_source: HistorySource::Tencent,
        sources: SourcesInput::Value(sources),
        opportunity: None,
        provider: None,
        clock: None,
    };
    let created = v(&create_episode(
        &home,
        &format_date(dates[66]),
        &format_date(dates[71]),
        &options,
    )
    .unwrap());
    let episode_id = created["episode_id"].as_str().unwrap().to_string();
    let bridge = EpisodeAgentBridge::new(home.clone(), load_default_protocol().unwrap());
    let client: Arc<dyn ModelClient> = Arc::new(qagent_agent::testing::ScriptedModelClient::new(
        model_responses(&as_ofs, true),
    ));
    let mut store = store::Store::new(&home).expect("open real sqlite store");
    let mut run_ids = Vec::new();
    for (index, as_of) in as_ofs.iter().enumerate() {
        let run = qagent_agent::RunOptions {
            model: Some("synthetic-model".to_string()),
            client: Some(client.clone()),
            episode_session_id: Some(episode_id.clone()),
            episode: Some(&bridge),
            ..qagent_agent::RunOptions::default()
        };
        let result = qagent_agent::run_research(
            &format!(
                "第 {} 日：调查机会、比较动作并管理仓位，只依当时证据。",
                index + 1
            ),
            &mut store,
            run,
        )
        .unwrap();
        assert_eq!(result["status"], "completed", "run {index}: {result}");
        assert_eq!(result["episode_steps"].as_array().unwrap().len(), 1);
        assert_eq!(result["episode_phase"], "decision");
        run_ids.push(result["run_id"].as_str().unwrap().to_string());
        let _ = as_of;
    }
    let review = qagent_agent::RunOptions {
        model: Some("synthetic-model".to_string()),
        client: Some(client.clone()),
        episode_session_id: Some(episode_id.clone()),
        episode: Some(&bridge),
        ..qagent_agent::RunOptions::default()
    };
    let reviewed = qagent_agent::run_research("回放结束后提交复盘", &mut store, review).unwrap();
    assert_eq!(reviewed["status"], "completed", "review: {reviewed}");
    assert_eq!(reviewed["episode_phase"], "review");
    assert!(reviewed["episode_steps"].as_array().unwrap().is_empty());
    run_ids.push(reviewed["run_id"].as_str().unwrap().to_string());
    assert_eq!(run_ids.len(), 7);
    assert_eq!(
        run_ids
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        7,
        "store generated distinct run ids"
    );

    // Real SQLite run rows exist for every agent run.
    let rows = store.list_runs().unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 7, "runs rows: {rows:?}");
    assert!(rows.iter().all(|row| row["status"] == "completed"));
    assert!(rows.iter().all(|row| row["kind"] == "research"));
    let stored_ids: std::collections::HashSet<&str> =
        rows.iter().map(|row| row["id"].as_str().unwrap()).collect();
    for run_id in &run_ids {
        assert!(
            stored_ids.contains(run_id.as_str()),
            "missing stored run {run_id}"
        );
    }

    let trajectory_json = episode_trajectory(&home, &episode_id).unwrap();
    let trajectory = v(&trajectory_json);
    assert_eq!(trajectory["steps"].as_array().unwrap().len(), 6);
    assert!(trajectory["review"].as_object().is_some());
    let assessment = qagent_episode::assess_episode(&trajectory_json, None).unwrap();
    let assessment = v(&assessment);
    assert_eq!(assessment["sample_kind"], "closed_trade_episode");
    assert_eq!(assessment["lifecycle_complete"], true);
    assert_eq!(assessment["research_chain_complete"], true);
    assert_eq!(assessment["countable_model_episode"], false);
    drop(store);
    let _ = std::fs::remove_dir_all(&home);
}
