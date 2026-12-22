//! `tests/test_paper.py` + `tests/test_paper_provenance.py` scenarios at the typed Rust API.

#![allow(clippy::all)]
mod common;

use std::fs;

use common::{
    at, base_calendar, base_histories, future_histories, gap_histories, num, session_id,
    short_histories, switch_histories, text, FixedToday,
};
use qagent_paper::{
    clean, create_session, get_trajectory, list_sessions, status_session, step_request,
    step_session, ActionInput, AuditContext, CaseIdsInput, CashValue, CreateOptions,
    FixtureProvider, HistorySource, Json, StepOptions, StepRequest, SummaryInput, SYMBOLS,
};

fn create_injected(
    home: &std::path::Path,
    histories: &std::collections::BTreeMap<String, qagent_paper::HistoryInput>,
    calendar: &[jiff::civil::Date],
    start: &str,
    end: &str,
    cash: CashValue,
    id: &str,
) -> Result<Json, qagent_paper::PaperError> {
    let clock = FixedToday::new("2026-12-19");
    create_session(
        home,
        start,
        end,
        CreateOptions {
            initial_cash: cash,
            histories: Some(histories),
            calendar: Some(calendar),
            clock: Some(&clock),
            session_id: Some(id),
            ..Default::default()
        },
    )
}

fn execute(home: &std::path::Path, id: &str) -> Json {
    step_session(home, id, "execute", "", None, &StepOptions::default()).unwrap()
}

fn hold(home: &std::path::Path, id: &str, summary: &str) -> Json {
    step_session(home, id, "hold", summary, None, &StepOptions::default()).unwrap()
}

#[test]
fn next_day_execution_prior_close_sizing_and_fees() {
    let home = common::temp_home("core");
    let histories = base_histories("synthetic fixture");
    let created = create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &session_id(1),
    )
    .unwrap();
    assert_eq!(text(at(&created, &["observation", "as_of"])), "2023-12-29");
    assert_eq!(
        text(at(&created, &["observation", "program_target", "action"])),
        "rebalance"
    );
    assert_eq!(num(at(&created, &["account", "cash"])), 100000.0);
    assert_eq!(text(at(&created, &["training_cutoff"])), "2024-01-01");
    assert_eq!(
        text(at(&created, &["source"])),
        "injected historical fixture"
    );
    // prior close of the first symbol on 2023-12-29
    let calendar = base_calendar();
    let index = calendar
        .iter()
        .position(|d| common::date_is(*d, "2023-12-29"))
        .unwrap();
    let previous = histories[SYMBOLS[0]].rows[index][3];
    let result = step_session(
        &home,
        &session_id(1),
        "execute",
        "按既定正动量目标执行",
        Some(&["HIST-001".to_string()]),
        &StepOptions::default(),
    )
    .unwrap();
    let row = at(&result, &["last_step"]);
    assert_eq!(text(row.get("execution_date").unwrap()), "2024-01-01");
    assert_eq!(text(at(&result, &["observation", "as_of"])), "2024-01-01");
    let target = num(row
        .get("target_quantities")
        .unwrap()
        .get(SYMBOLS[0])
        .unwrap());
    assert!((target - 0.495 * 100000.0 / previous).abs() < 1e-9);
    let fills = row.get("fills").unwrap().as_array().unwrap();
    assert_eq!(
        fills
            .iter()
            .map(|fill| text(fill.get("side").unwrap()))
            .collect::<Vec<_>>(),
        vec!["buy", "buy"]
    );
    let fees: f64 = fills
        .iter()
        .map(|fill| num(fill.get("quantity").unwrap()) * num(fill.get("price").unwrap()) * 0.0005)
        .sum();
    assert!((num(row.get("fees").unwrap()) - fees).abs() < 1e-12);
    assert!((num(at(&result, &["account", "equity"])) - (100000.0 - fees)).abs() < 1e-6);
    assert!(num(at(&result, &["account", "cash"])) >= 0.0);
    assert_eq!(
        row.get("case_ids").unwrap().as_array().unwrap()[0].as_str(),
        Some("HIST-001")
    );
    let held = execute(&home, &session_id(1));
    assert_eq!(text(at(&held, &["last_step", "outcome"])), "no_rebalance");
    assert!(at(&held, &["last_step", "fills"])
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn only_past_bars_visible_and_future_mutation_does_not_change_target() {
    let home = common::temp_home("visibility");
    let base = base_histories("synthetic fixture");
    let changed = future_histories();
    let first = create_injected(
        &home,
        &base,
        &base_calendar(),
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &session_id(2),
    )
    .unwrap();
    let second = create_injected(
        &home,
        &changed,
        &base_calendar(),
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &session_id(3),
    )
    .unwrap();
    assert_eq!(
        at(&first, &["observation"]).dumps(),
        at(&second, &["observation"]).dumps()
    );
    assert!(!first.dumps().contains("2024-01-03"));
    assert!(first.get("prices").is_none() && first.get("snapshot").is_none());
    let a = execute(&home, &session_id(2));
    let b = execute(&home, &session_id(3));
    assert_eq!(at(&a, &["account"]).dumps(), at(&b, &["account"]).dumps());
    assert_eq!(
        at(&a, &["last_step"]).dumps(),
        at(&b, &["last_step"]).dumps()
    );
    let trajectory = get_trajectory(&home, &session_id(2), 20).unwrap();
    assert!(!trajectory.dumps().contains("2024-01-03"));
    assert!(at(&a, &["observation", "bars"])
        .as_array()
        .unwrap()
        .iter()
        .all(|row| text(row.get("date").unwrap()) <= "2024-01-01"));
}

#[test]
fn gap_partial_fill_never_borrows_cash() {
    let home = common::temp_home("gap");
    let histories = gap_histories();
    create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &session_id(4),
    )
    .unwrap();
    let result = execute(&home, &session_id(4));
    assert_eq!(
        at(&result, &["last_step", "partial_or_unfilled"]),
        &Json::Bool(true)
    );
    assert!(num(at(&result, &["account", "cash"])) >= 0.0);
    assert!(at(&result, &["account", "positions"])
        .as_object()
        .unwrap()
        .iter()
        .all(|(_, value)| num(value) >= 0.0));
    assert!((num(at(&result, &["account", "equity"])) - 100000.0 / 1.0005).abs() < 1e-7);
    let positions: f64 = at(&result, &["account", "positions"])
        .as_object()
        .unwrap()
        .iter()
        .map(|(_, value)| num(value))
        .sum();
    let targets: f64 = at(&result, &["last_step", "target_quantities"])
        .as_object()
        .unwrap()
        .iter()
        .map(|(_, value)| num(value))
        .sum();
    assert!(positions < targets);
}

#[test]
fn sell_before_buy_same_equity_denominator() {
    let home = common::temp_home("switch");
    let histories = switch_histories();
    create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-08",
        CashValue::Int(100000),
        &session_id(5),
    )
    .unwrap();
    execute(&home, &session_id(5));
    for _ in 0..4 {
        hold(&home, &session_id(5), "");
    }
    let before = status_session(&home, &session_id(5)).unwrap();
    let result = execute(&home, &session_id(5));
    let sides: Vec<String> = at(&result, &["last_step", "fills"])
        .as_array()
        .unwrap()
        .iter()
        .map(|fill| text(fill.get("side").unwrap()).to_string())
        .collect();
    assert_eq!(sides, vec!["sell", "sell", "buy", "buy"]);
    let target = num(at(&result, &["last_step", "target_quantities"])
        .get(SYMBOLS[2])
        .unwrap());
    assert!((target - 0.495 * num(at(&before, &["account", "equity"])) / 40.0).abs() < 1e-6);
    assert!(num(at(&result, &["account", "cash"])) >= 0.0);
    assert!(at(&result, &["account", "positions"])
        .as_object()
        .unwrap()
        .iter()
        .all(|(_, value)| num(value) >= 0.0));
    assert!(
        num(at(&result, &["account", "fees"]))
            < num(at(&before, &["account", "fees"])) + num(at(&before, &["account", "equity"]))
    );
}

#[test]
fn short_week_and_negative_momentum_are_not_filled_with_signals() {
    let home = common::temp_home("short");
    let (calendar, histories) = short_histories();
    let session = create_injected(
        &home,
        &histories,
        &calendar,
        "2024-01-01",
        "2024-01-01",
        CashValue::Int(100000),
        &session_id(6),
    )
    .unwrap();
    assert_eq!(
        text(at(
            &session,
            &["observation", "program_target", "signal_date"]
        )),
        "2023-12-28"
    );
    let weights: f64 = at(
        &session,
        &["observation", "program_target", "target_weights"],
    )
    .as_object()
    .unwrap()
    .iter()
    .map(|(_, value)| num(value))
    .sum();
    assert_eq!(weights, 0.0);
    let result = execute(&home, &session_id(6));
    assert_eq!(text(at(&result, &["last_step", "outcome"])), "executed");
    assert!(at(&result, &["last_step", "fills"])
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(num(at(&result, &["account", "cash"])), 100000.0);
}

#[test]
fn two_concurrent_calls_serialize_and_advance_exactly_twice() {
    let home = common::temp_home("concurrency");
    let histories = base_histories("synthetic fixture");
    create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &session_id(7),
    )
    .unwrap();
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let home = home.clone();
            std::thread::spawn(move || {
                step_session(
                    &home,
                    &session_id(7),
                    "hold",
                    "",
                    None,
                    &StepOptions::default(),
                )
                .unwrap()
            })
        })
        .collect();
    let mut counts: Vec<u64> = handles
        .into_iter()
        .map(|handle| {
            at(&handle.join().unwrap(), &["completed_steps"])
                .as_i64()
                .unwrap() as u64
        })
        .collect();
    counts.sort_unstable();
    assert_eq!(counts, vec![1, 2]);
    let result = status_session(&home, &session_id(7)).unwrap();
    assert_eq!(at(&result, &["completed_steps"]).as_i64(), Some(2));
    assert_eq!(at(&result, &["attempt_count"]).as_i64(), Some(2));
}

#[test]
fn hold_reject_restart_and_completion_are_audited() {
    let home = common::temp_home("hold");
    let histories = base_histories("synthetic fixture");
    let session = create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-02",
        CashValue::Float(100000.0),
        &session_id(8),
    )
    .unwrap();
    assert_eq!(text(at(&session, &["start"])), "2024-01-01");
    let rejected = step_request(
        &home,
        &session_id(8),
        &StepRequest::new(ActionInput::Invalid, SummaryInput::Text("")),
    )
    .unwrap();
    assert_eq!(at(&rejected, &["completed_steps"]).as_i64(), Some(0));
    assert_eq!(text(at(&rejected, &["last_step", "outcome"])), "rejected");
    assert_eq!(text(at(&rejected, &["last_step", "action"])), "invalid");
    assert_eq!(
        text(at(&rejected, &["last_step", "error"])),
        "Require execute/hold, a public summary of at most 600 characters, and at most 10 case IDs"
    );
    let mut result = rejected;
    for _ in 0..2 {
        result = hold(&home, &session_id(8), "等待");
    }
    assert_eq!(text(at(&result, &["status"])), "completed");
    assert_eq!(num(at(&result, &["account", "cash"])), 100000.0);
    // `status_session` reloads the persisted (sorted-key) trajectory row; Python compares dicts
    // for equality, so compare canonical JSON here (the immediate step return keeps insertion order).
    assert_eq!(
        status_session(&home, &session_id(8)).unwrap().canonical(),
        result.canonical()
    );
    let completed = execute(&home, &session_id(8));
    assert_eq!(
        text(at(&completed, &["last_step", "outcome"])),
        "rejected_completed"
    );
    assert_eq!(
        at(&completed, &["last_step", "advanced"]),
        &Json::Bool(false)
    );
    assert_eq!(at(&completed, &["completed_steps"]).as_i64(), Some(2));
    assert_eq!(
        at(&completed, &["account"]).dumps(),
        at(&result, &["account"]).dumps()
    );
    assert_eq!(
        get_trajectory(&home, &session_id(8), 150)
            .unwrap()
            .get("items")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let listed = list_sessions(&home).unwrap();
    assert_eq!(
        text(listed.as_array().unwrap()[0].get("status").unwrap()),
        "completed"
    );
    assert!(fs::read_dir(home.join("paper"))
        .unwrap()
        .flatten()
        .all(|entry| !entry.file_name().to_string_lossy().ends_with(".tmp")));
}

#[test]
fn failed_step_discards_candidate_and_hides_future_exception() {
    let home = common::temp_home("failed");
    let histories = base_histories("synthetic fixture");
    let session = create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &session_id(9),
    )
    .unwrap();
    let options = StepOptions {
        execute_failure: Some("Future price FUTURE_SECRET_4872 on 2024-01-05"),
        ..Default::default()
    };
    let result = step_session(&home, &session_id(9), "execute", "", None, &options).unwrap();
    assert_eq!(at(&result, &["completed_steps"]).as_i64(), Some(0));
    assert_eq!(text(at(&result, &["last_step", "outcome"])), "failed");
    assert_eq!(
        at(&result, &["account"]).dumps(),
        at(&session, &["account"]).dumps()
    );
    let dumped = result.dumps();
    assert!(!dumped.contains("FUTURE_SECRET_4872") && !dumped.contains("2024-01-05"));
    assert!(at(&result, &["last_step"]).get("revealed_bars").is_none());
    assert_eq!(
        get_trajectory(&home, &session_id(9), 20)
            .unwrap()
            .get("items")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        text(at(
            &status_session(&home, &session_id(9)).unwrap(),
            &["last_step", "outcome"]
        )),
        "failed"
    );
}

#[test]
fn missing_warmup_calendar_prices_and_adjustment_block_creation() {
    let home = common::temp_home("block");
    let base = base_histories("synthetic fixture");
    let mut missing = base.clone();
    let dropped = missing.get_mut(SYMBOLS[0]).unwrap();
    let calendar = base_calendar();
    let index = calendar
        .iter()
        .position(|d| common::date_is(*d, "2023-12-29"))
        .unwrap();
    dropped.dates.remove(index);
    dropped.rows.remove(index);
    let error = create_injected(
        &home,
        &missing,
        &calendar,
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &session_id(10),
    )
    .unwrap_err();
    assert!(error.message().contains("history unavailable"), "{}", error);
    let mut qfq = base.clone();
    qfq.get_mut(SYMBOLS[1]).unwrap().adjust = Some("qfq".to_string());
    let error = create_injected(
        &home,
        &qfq,
        &calendar,
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &session_id(10),
    )
    .unwrap_err();
    assert!(error.message().contains("history unavailable"));
    let error = create_injected(
        &home,
        &base,
        &calendar,
        "2023-08-02",
        "2023-08-04",
        CashValue::Int(100000),
        &session_id(10),
    )
    .unwrap_err();
    assert!(error.message().contains("warmup"), "{}", error);
    let error = create_injected(
        &home,
        &base,
        &calendar,
        "2023-08-07",
        "2023-08-07",
        CashValue::Int(100000),
        &session_id(10),
    )
    .unwrap_err();
    assert!(error.message().contains("60-session"), "{}", error);
    let error = create_injected(
        &home,
        &base,
        &calendar,
        "2024-01-01",
        "2024-03-01",
        CashValue::Int(100000),
        &session_id(10),
    )
    .unwrap_err();
    assert!(error.message().contains("calendar"), "{}", error);
    assert!(list_sessions(&home).unwrap().as_array().unwrap().is_empty());
    let mut extra = base.clone();
    extra.insert("000000".to_string(), base.get(SYMBOLS[0]).unwrap().clone());
    let error = create_injected(
        &home,
        &extra,
        &calendar,
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &session_id(10),
    )
    .unwrap_err();
    assert!(error.message().contains("fixed ten ETF universe"));
}

#[test]
fn provider_path_hfq_and_safe_error_with_today_exclusion() {
    let home = common::temp_home("provider");
    let histories = base_histories("AKShare/fund_etf_hist_em");
    let provider = FixtureProvider::new(base_calendar(), histories.clone());
    let clock = FixedToday::new("2024-01-03");
    let result = create_session(
        &home,
        "2024-01-01",
        "2024-01-05",
        CreateOptions {
            provider: Some(&provider),
            clock: Some(&clock),
            history_source: HistorySource::Akshare,
            session_id: Some(&session_id(11)),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(at(&result, &["planned_steps"]).as_i64(), Some(2));
    let calls = provider.take_calls();
    assert_eq!(calls.len(), 10);
    assert!(calls
        .iter()
        .all(|call| call.end == "2024-01-02" && call.adjust == "hfq" && call.source == "akshare"));
    assert!(text(at(&result, &["source"])).contains("AKShare"));
    // Provider failure must not leak the exception text.
    let mut failing = FixtureProvider::new(base_calendar(), histories);
    failing.history_errors.insert(
        SYMBOLS[0].to_string(),
        qagent_paper::PaperError::new("RuntimeError", "Future 999999"),
    );
    let error = create_session(
        &home,
        "2024-01-01",
        "2024-01-05",
        CreateOptions {
            provider: Some(&failing),
            clock: Some(&clock),
            session_id: Some(&session_id(12)),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(!error.to_string().contains("999999"));
    assert_eq!(
        error.message(),
        format!(
            "{}: paper history unavailable, incomplete, or invalid; no session created",
            SYMBOLS[0]
        )
    );
    // Explicit Tencent source (no fallback).
    let tencent_histories = base_histories("Tencent Finance/web.ifzq.gtimg.cn/hfqday");
    let tencent = FixtureProvider::new(base_calendar(), tencent_histories);
    let created = create_session(
        &home,
        "2024-01-01",
        "2024-01-05",
        CreateOptions {
            provider: Some(&tencent),
            clock: Some(&clock),
            history_source: HistorySource::Tencent,
            session_id: Some(&session_id(13)),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(text(at(&created, &["source"]))
        .contains("Tencent Finance/fqkline/hfqday + AKShare/tool_trade_date_hist_sina"));
    assert!(tencent
        .take_calls()
        .iter()
        .all(|call| call.source == "tencent"));
}

#[test]
fn validation_path_bounds_and_snapshot_integrity() {
    let home = common::temp_home("validation");
    let histories = base_histories("synthetic fixture");
    let calendar = base_calendar();
    for ident in [
        "../escape",
        "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "",
    ] {
        let error = status_session(&home, ident).unwrap_err();
        assert!(error.message().contains("ID"), "{}", error);
    }
    for cash in [
        CashValue::Int(-1),
        CashValue::Int(0),
        CashValue::Float(f64::INFINITY),
        CashValue::Float(f64::NAN),
        CashValue::Bool(true),
        CashValue::Int(1_000_000_001),
    ] {
        let error = create_injected(
            &home,
            &histories,
            &calendar,
            "2024-01-01",
            "2024-01-05",
            cash,
            &session_id(14),
        )
        .unwrap_err();
        assert_eq!(error.class_name(), "ValueError");
    }
    let _session = create_injected(
        &home,
        &histories,
        &calendar,
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &session_id(14),
    )
    .unwrap();
    let id = session_id(14);
    for (summary, ids) in [
        ("x".repeat(601), None),
        ("ok".to_string(), Some(vec!["../bad".to_string()])),
        ("ok".to_string(), Some(vec!["a".to_string(); 11])),
    ] {
        let result = step_session(
            &home,
            &id,
            "execute",
            &summary,
            ids.as_deref(),
            &StepOptions::default(),
        )
        .unwrap();
        assert_eq!(text(at(&result, &["last_step", "outcome"])), "rejected");
        assert_eq!(at(&result, &["completed_steps"]).as_i64(), Some(0));
    }
    let error = step_session(
        &home,
        &id,
        "execute",
        "ok",
        None,
        &StepOptions {
            expected_as_of: Some("2024-1-01"),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(error.message(), "Invalid trusted paper observation date");
    // Tamper with the stored snapshot price: digest check must reject without echoing prices.
    let path = home.join("paper").join(format!("{id}.json"));
    let mut data: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let prices = data["snapshot"]["prices"][SYMBOLS[0]]
        .as_array_mut()
        .unwrap();
    prices.last_mut().unwrap().as_array_mut().unwrap()[0] = serde_json::Value::from(999999);
    fs::write(&path, serde_json::to_string(&data).unwrap()).unwrap();
    let caught = status_session(&home, &id).unwrap_err();
    assert_eq!(caught.message(), "Paper session unavailable or invalid");
    assert!(!caught.to_string().contains("999999"));
    assert!(list_sessions(&home).unwrap().as_array().unwrap().is_empty());
}

#[test]
fn stale_observation_and_audit_context_are_guarded() {
    let home = common::temp_home("stale_audit");
    let histories = base_histories("synthetic fixture");
    create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-08",
        "2024-01-09",
        CashValue::Int(100000),
        &session_id(15),
    )
    .unwrap();
    let id = session_id(15);
    let first = step_session(
        &home,
        &id,
        "execute",
        "Use the observed program target",
        None,
        &StepOptions {
            expected_as_of: Some("2024-01-05"),
            ..Default::default()
        },
    )
    .unwrap();
    let before = status_session(&home, &id).unwrap();
    let error = step_session(
        &home,
        &id,
        "execute",
        "A stale decision",
        None,
        &StepOptions {
            expected_as_of: Some("2024-01-05"),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(error.message().contains("changed after observation"));
    let after = status_session(&home, &id).unwrap();
    assert_eq!(at(&after, &["completed_steps"]).as_i64(), Some(1));
    assert_eq!(
        at(&after, &["account"]).dumps(),
        at(&before, &["account"]).dumps()
    );
    assert_eq!(
        first
            .get("last_step")
            .unwrap()
            .get("outcome")
            .unwrap()
            .as_str(),
        Some("executed")
    );
    let trace = get_trajectory(&home, &id, 20).unwrap();
    assert_eq!(
        text(
            trace
                .get("items")
                .unwrap()
                .as_array()
                .unwrap()
                .last()
                .unwrap()
                .get("outcome")
                .unwrap()
        ),
        "rejected_stale"
    );
    // Audit context validation and generation fields.
    let invalid = [
        AuditContext {
            run_id: String::new(),
            model: "m".into(),
            protocol_id: "p".into(),
            prompt_version: 1,
        },
        AuditContext {
            run_id: "bad\ncontrol".into(),
            model: "m".into(),
            protocol_id: "p".into(),
            prompt_version: 1,
        },
    ];
    for context in invalid {
        let error = step_session(
            &home,
            &id,
            "hold",
            "x",
            None,
            &StepOptions {
                audit_context: Some(&context),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(error.message(), "Invalid trusted paper audit context");
    }
    for version in [0, -1] {
        let context = AuditContext {
            run_id: "run-2".into(),
            model: "m".into(),
            protocol_id: "p".into(),
            prompt_version: version,
        };
        let error = step_session(
            &home,
            &id,
            "hold",
            "x",
            None,
            &StepOptions {
                audit_context: Some(&context),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(error.message(), "Invalid trusted paper prompt version");
    }
    let context = AuditContext {
        run_id: "run-2".into(),
        model: "m".into(),
        protocol_id: "p".into(),
        prompt_version: 1,
    };
    let result = step_session(
        &home,
        &id,
        "hold",
        "again",
        None,
        &StepOptions {
            audit_context: Some(&context),
            expected_as_of: Some("2024-01-08"),
            ..Default::default()
        },
    )
    .unwrap();
    let generation = at(&result, &["last_step", "generation"]);
    assert_eq!(text(generation.get("entrypoint").unwrap()), "agent");
    assert_eq!(text(generation.get("run_id").unwrap()), "run-2");
    assert_eq!(text(generation.get("model").unwrap()), "m");
    assert_eq!(text(generation.get("protocol_id").unwrap()), "p");
    assert_eq!(generation.get("prompt_version").unwrap().as_i64(), Some(1));
    assert_eq!(
        at(&result, &["last_step", "outcome"]).as_str(),
        Some("held")
    );
    // Case ids present/absent/list types.
    let with_ids = step_session(
        &home,
        &id,
        "hold",
        "ok",
        Some(&["A-1".to_string()]),
        &StepOptions::default(),
    )
    .unwrap();
    assert_eq!(
        at(&with_ids, &["last_step", "case_ids"])
            .as_array()
            .unwrap()[0]
            .as_str(),
        Some("A-1")
    );
    let not_list = step_request(
        &home,
        &id,
        &StepRequest {
            action: ActionInput::Hold,
            summary: SummaryInput::Text("ok"),
            case_ids: CaseIdsInput::NotList,
            audit_context: None,
            expected_as_of: None,
            execute_failure: None,
        },
    )
    .unwrap();
    assert_eq!(text(at(&not_list, &["last_step", "outcome"])), "rejected");
}

fn sha256_hex(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::new();
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// R7 test helper: read the state file, apply a hand edit (same edits as the differential),
/// recompute `snapshot_id` from the canonical snapshot and write the canonical state back.
fn rehash_state(home: &std::path::Path, id: &str, case: &str, backup: &str) {
    let path = home.join("paper").join(format!("{id}.json"));
    std::fs::write(&path, backup).unwrap();
    let mut state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    match case {
        "int_prices" => {
            for symbol in SYMBOLS {
                let rows = state["snapshot"]["prices"][symbol].as_array_mut().unwrap();
                for row in rows {
                    *row = serde_json::json!([12, 13, 11, 12, 1000]);
                }
            }
        }
        "row4" => {
            for symbol in SYMBOLS {
                for row in state["snapshot"]["prices"][symbol].as_array_mut().unwrap() {
                    row.as_array_mut().unwrap().pop();
                }
            }
        }
        "hand_edit" => {
            state["initial_cash"] = serde_json::json!(100000);
            state["account"]["cash"] = serde_json::json!(100000);
            state["account"]["positions"]["999999"] = serde_json::json!("5");
            state["extra_note"] = serde_json::json!({"x": [1, 2, 3]});
            state["version"] = serde_json::json!(true);
        }
        "version_float" => state["version"] = serde_json::json!(1.0),
        "traj_nonobject" => state["trajectory"] = serde_json::json!([1]),
        "missing_source" => {
            state["snapshot"].as_object_mut().unwrap().remove("source");
        }
        "snapshot_extra" => state["snapshot"]["extra"] = serde_json::json!({"a": 1}),
        "overflow_initial" => state["initial_cash"] = serde_json::json!("1e-999999"),
        "huge_fees" => {
            state["account"]["fees"] =
                serde_json::json!("9999999999999999999999999999999999999999e999999")
        }
        "extreme_price" => {
            let dates = state["snapshot"]["dates"].as_array().unwrap().clone();
            let index = dates
                .iter()
                .position(|date| date.as_str() == Some("2024-01-02"))
                .unwrap();
            for symbol in SYMBOLS {
                state["snapshot"]["prices"][symbol][index] =
                    serde_json::json!(["1e999999", "1e999999", "1e999999", "1e999999", "1e999999"]);
            }
        }
        other => panic!("unknown case {other}"),
    }
    let snapshot = Json::from_serde(&state["snapshot"]).unwrap();
    state["snapshot_id"] = serde_json::Value::String(sha256_hex(&snapshot.canonical()));
    let canonical = Json::from_serde(&state).unwrap().canonical();
    std::fs::write(&path, canonical).unwrap();
}

fn read_state(home: &std::path::Path, id: &str) -> Json {
    let path = home.join("paper").join(format!("{id}.json"));
    Json::parse(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

#[test]
fn extreme_nonfinite_mark_blocks_save_without_rewriting_state() {
    let home = common::temp_home("extreme");
    let calendar = base_calendar();
    let mut histories = base_histories("synthetic fixture");
    let start = calendar
        .iter()
        .position(|date| common::date_is(*date, "2024-01-02"))
        .unwrap();
    for history in histories.values_mut() {
        for row in history.rows.iter_mut().skip(start) {
            *row = [1e308, 1e308, 1e308, 1e308, 1000.0];
        }
    }
    create_injected(
        &home,
        &histories,
        &calendar,
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &session_id(0x41),
    )
    .unwrap();
    let id = session_id(0x41);
    let first = execute(&home, &id);
    assert_eq!(at(&first, &["completed_steps"]).as_i64(), Some(1));
    let before = fs::read_to_string(home.join("paper").join(format!("{id}.json"))).unwrap();
    let error = step_session(&home, &id, "hold", "", None, &StepOptions::default()).unwrap_err();
    assert_eq!(error.class_name(), "ValueError");
    assert_eq!(
        error.message(),
        "Out of range float values are not JSON compliant: inf"
    );
    // The failed save leaves the previous state byte-for-byte and no temp file behind.
    let after = fs::read_to_string(home.join("paper").join(format!("{id}.json"))).unwrap();
    assert_eq!(before, after);
    assert!(fs::read_dir(home.join("paper"))
        .unwrap()
        .flatten()
        .all(|entry| !entry.file_name().to_string_lossy().ends_with(".tmp")));
    let status = status_session(&home, &id).unwrap();
    assert_eq!(at(&status, &["completed_steps"]).as_i64(), Some(1));
    assert_eq!(
        get_trajectory(&home, &id, 20)
            .unwrap()
            .get("items")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn cash_string_exponent_forms_and_subnormal_accounting() {
    let home = common::temp_home("cash_forms");
    let histories = base_histories("synthetic fixture");
    let calendar = base_calendar();
    let created = create_injected(
        &home,
        &histories,
        &calendar,
        "2024-01-01",
        "2024-01-02",
        CashValue::Str("1e_2".to_string()),
        &session_id(0x42),
    )
    .unwrap();
    assert_eq!(num(at(&created, &["initial_cash"])), 100.0);
    assert_eq!(
        read_state(&home, &session_id(0x42)).get_str("initial_cash"),
        Some("1E+2")
    );
    create_injected(
        &home,
        &histories,
        &calendar,
        "2024-01-01",
        "2024-01-02",
        CashValue::Str("1e-2_0".to_string()),
        &session_id(0x43),
    )
    .unwrap();
    assert_eq!(
        read_state(&home, &session_id(0x43)).get_str("initial_cash"),
        Some("1E-20")
    );
    for value in ["1e999999999999", "0e999999999999", "1e1000000000"] {
        let error = create_injected(
            &home,
            &histories,
            &calendar,
            "2024-01-01",
            "2024-01-02",
            CashValue::Str(value.to_string()),
            &session_id(0x44),
        )
        .unwrap_err();
        assert_eq!(
            error.message(),
            "initial_cash must be positive and at most 1000000000",
            "{value}"
        );
    }
    // A subnormal initial cash (below Emin): arithmetic underflows to 0E-1000038; the mark
    // makes drawdown 1 and the public view reports cash 0.0 / net_value 0.0 / return -1.
    let tiny_id = session_id(0x45);
    create_injected(
        &home,
        &histories,
        &calendar,
        "2024-01-01",
        "2024-01-02",
        CashValue::Str("1e-999999999999".to_string()),
        &tiny_id,
    )
    .unwrap();
    let tiny_state = read_state(&home, &tiny_id);
    assert_eq!(tiny_state.get_str("initial_cash"), Some("1E-999999999999"));
    assert_eq!(
        tiny_state.get("account").and_then(|a| a.get_str("cash")),
        Some("1E-999999999999")
    );
    let stepped = step_session(
        &home,
        &tiny_id,
        "hold",
        "tiny cash",
        None,
        &StepOptions::default(),
    )
    .unwrap();
    let account = at(&stepped, &["account"]);
    assert_eq!(num(account.get("cash").unwrap()), 0.0);
    assert_eq!(num(account.get("net_value").unwrap()), 0.0);
    assert_eq!(num(account.get("total_return").unwrap()), -1.0);
    assert_eq!(num(account.get("max_drawdown").unwrap()), 1.0);
    let after = read_state(&home, &tiny_id);
    assert_eq!(after.get_str("initial_cash"), Some("1E-999999999999"));
    let after_account = after.get("account").unwrap();
    assert_eq!(
        after_account.get_str("peak_equity"),
        Some("1E-999999999999")
    );
    assert_eq!(after_account.get_str("max_drawdown"), Some("1"));
    assert_eq!(after.get("cursor").unwrap().as_i64(), Some(1));
}

#[cfg(windows)]
#[test]
fn list_reads_uppercase_json_extension_on_windows() {
    let home = common::temp_home("uppercase");
    let histories = base_histories("synthetic fixture");
    let id = session_id(0x46);
    create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-02",
        CashValue::Int(100000),
        &id,
    )
    .unwrap();
    let lower = home.join("paper").join(format!("{id}.json"));
    let upper = home.join("paper").join(format!("{id}.JSON"));
    fs::rename(&lower, &upper).unwrap();
    let listed = list_sessions(&home).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(
        text(listed.as_array().unwrap()[0].get("session_id").unwrap()),
        id
    );
    assert_eq!(
        at(&status_session(&home, &id).unwrap(), &["status"]).as_str(),
        Some("active")
    );
    let trajectory = get_trajectory(&home, &id, 20).unwrap();
    assert_eq!(trajectory.get("total_attempts").unwrap().as_i64(), Some(0));
}

#[test]
fn rehashed_hand_edited_state_contract() {
    let home = common::temp_home("rehash");
    let histories = base_histories("synthetic fixture");
    let id = session_id(0x47);
    create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-02",
        CashValue::Int(100000),
        &id,
    )
    .unwrap();
    let backup = fs::read_to_string(home.join("paper").join(format!("{id}.json"))).unwrap();
    // Integer snapshot prices stay integers in bars/output and in the persisted snapshot.
    rehash_state(&home, &id, "int_prices", &backup);
    let status = status_session(&home, &id).unwrap();
    let bars = at(&status, &["observation", "bars"]);
    let last_bars = bars
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .get("bars")
        .unwrap();
    assert_eq!(
        last_bars.get(SYMBOLS[0]).unwrap().get("Open"),
        Some(&Json::Int("12".to_string()))
    );
    let stepped = execute(&home, &id);
    let revealed = at(&stepped, &["last_step", "revealed_bars"])
        .get(SYMBOLS[0])
        .unwrap();
    assert_eq!(revealed.get("Open").unwrap(), &Json::Float(12.0));
    let state = read_state(&home, &id);
    assert_eq!(
        state
            .get("snapshot")
            .unwrap()
            .get("prices")
            .unwrap()
            .get(SYMBOLS[0])
            .unwrap()
            .as_array()
            .unwrap()[0],
        Json::Array(vec![
            Json::int(12),
            Json::int(13),
            Json::int(11),
            Json::int(12),
            Json::int(1000)
        ])
    );
    // Numeric initial/account cash, extra top-level and position keys, and `version: true`
    // survive a hold; an execute rewrites account cash/positions strings and drops the extra
    // position key (Python rebuilds `account["positions"]` from SYMBOLS).
    rehash_state(&home, &id, "hand_edit", &backup);
    let status = status_session(&home, &id).unwrap();
    assert_eq!(num(at(&status, &["initial_cash"])), 100000.0);
    assert_eq!(num(at(&status, &["account", "cash"])), 100000.0);
    let held = step_session(
        &home,
        &id,
        "hold",
        "hand edit",
        None,
        &StepOptions::default(),
    )
    .unwrap();
    assert_eq!(at(&held, &["last_step", "outcome"]).as_str(), Some("held"));
    let state = read_state(&home, &id);
    assert_eq!(state.get("version"), Some(&Json::Bool(true)));
    assert_eq!(
        state.get("initial_cash"),
        Some(&Json::Int("100000".to_string()))
    );
    assert_eq!(
        state.get("account").unwrap().get("cash"),
        Some(&Json::Int("100000".to_string()))
    );
    assert_eq!(
        state
            .get("account")
            .unwrap()
            .get("positions")
            .unwrap()
            .get("999999")
            .and_then(Json::as_str),
        Some("5")
    );
    assert_eq!(
        state
            .get("extra_note")
            .unwrap()
            .get("x")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        3
    );
    // Restore the hand-edited state and execute on the rebalance day: `_execute` rewrites
    // cash/positions strings from SYMBOLS (extra position key dropped) while the unknown
    // top-level key, `version` and `initial_cash` token stay untouched.
    rehash_state(&home, &id, "hand_edit", &backup);
    let executed = execute(&home, &id);
    assert_eq!(
        at(&executed, &["last_step", "outcome"]).as_str(),
        Some("executed")
    );
    let state = read_state(&home, &id);
    assert!(state
        .get("account")
        .unwrap()
        .get("cash")
        .unwrap()
        .as_str()
        .is_some());
    assert!(state
        .get("account")
        .unwrap()
        .get("positions")
        .unwrap()
        .get("999999")
        .is_none());
    assert_eq!(
        state
            .get("extra_note")
            .unwrap()
            .get("x")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        3
    );
    // A missing snapshot.source is tolerated by `_load`, raises KeyError in `_public`, and a
    // step saves the advanced state before surfacing that KeyError.
    rehash_state(&home, &id, "missing_source", &backup);
    assert_eq!(
        status_session(&home, &id).unwrap_err().class_name(),
        "KeyError"
    );
    assert_eq!(
        status_session(&home, &id).unwrap_err().message(),
        "'source'"
    );
    let error = step_session(
        &home,
        &id,
        "hold",
        "missing source",
        None,
        &StepOptions::default(),
    )
    .unwrap_err();
    assert_eq!(error.class_name(), "KeyError");
    let state = read_state(&home, &id);
    assert_eq!(state.get("cursor").unwrap().as_i64(), Some(1));
    assert_eq!(
        state.get("trajectory").unwrap().as_array().unwrap().len(),
        1
    );
    assert_eq!(
        get_trajectory(&home, &id, 20)
            .unwrap()
            .get("items")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // 4-cell price rows (no Volume) remain 4-cell; revealed bars omit Volume and execution works.
    rehash_state(&home, &id, "row4", &backup);
    let status = status_session(&home, &id).unwrap();
    let last_bars = at(&status, &["observation", "bars"])
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .get("bars")
        .unwrap();
    assert!(last_bars.get(SYMBOLS[0]).unwrap().get("Close").is_some());
    assert!(last_bars.get(SYMBOLS[0]).unwrap().get("Volume").is_none());
    let stepped = execute(&home, &id);
    let revealed = at(&stepped, &["last_step", "revealed_bars"])
        .get(SYMBOLS[0])
        .unwrap();
    assert!(revealed.get("Close").is_some() && revealed.get("Volume").is_none());
    assert_eq!(
        read_state(&home, &id)
            .get("snapshot")
            .unwrap()
            .get("prices")
            .unwrap()
            .get(SYMBOLS[0])
            .unwrap()
            .as_array()
            .unwrap()[0]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    // Non-object trajectory rows are loaded and preserved; `_public` exposes them as last_step.
    rehash_state(&home, &id, "traj_nonobject", &backup);
    let status = status_session(&home, &id).unwrap();
    assert_eq!(status.get("last_step"), Some(&Json::Int("1".to_string())));
    let held = step_session(
        &home,
        &id,
        "hold",
        "after nonobject row",
        None,
        &StepOptions::default(),
    )
    .unwrap();
    assert_eq!(at(&held, &["last_step", "outcome"]).as_str(), Some("held"));
    let state = read_state(&home, &id);
    assert_eq!(
        state.get("trajectory").unwrap().as_array().unwrap()[0],
        Json::Int("1".to_string())
    );
    assert_eq!(
        state.get("trajectory").unwrap().as_array().unwrap().len(),
        2
    );
    // `version: 1.0` is accepted by the `!= 1` check and preserved; snapshot extra keys stay.
    rehash_state(&home, &id, "version_float", &backup);
    step_session(
        &home,
        &id,
        "hold",
        "version float",
        None,
        &StepOptions::default(),
    )
    .unwrap();
    assert_eq!(
        read_state(&home, &id).get("version"),
        Some(&Json::Float(1.0))
    );
    rehash_state(&home, &id, "snapshot_extra", &backup);
    step_session(
        &home,
        &id,
        "hold",
        "snapshot extra",
        None,
        &StepOptions::default(),
    )
    .unwrap();
    assert!(read_state(&home, &id)
        .get("snapshot")
        .unwrap()
        .get("extra")
        .is_some());
}

fn replace_key(value: &mut Json, key: &str, new_value: Json) {
    if let Json::Object(entries) = value {
        if let Some(entry) = entries.iter_mut().find(|(existing, _)| existing == key) {
            entry.1 = new_value;
        } else {
            entries.push((key.to_string(), new_value));
        }
    }
}

#[test]
#[allow(clippy::collapsible_if)]
fn sentinel_like_summaries_and_python_nonfinite_tokens() {
    // F2: legitimate strings equal to the old in-band sentinels stay strings through step,
    // status, trajectory, export clean and reload (no non-finite conversion).
    let home = common::temp_home("sentinels");
    let histories = base_histories("synthetic fixture");
    let id = session_id(0x48);
    create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &id,
    )
    .unwrap();
    let sentinels = [
        "\u{1}__DSH_PY_NAN__\u{1}",
        "\u{1}__DSH_PY_INF__\u{1}",
        "\u{1}__DSH_PY_NEGINF__\u{1}",
    ];
    for sentinel in sentinels {
        step_session(&home, &id, "hold", sentinel, None, &StepOptions::default()).unwrap();
    }
    let status = status_session(&home, &id).unwrap();
    assert_eq!(
        at(&status, &["last_step", "decision_summary"]).as_str(),
        Some(sentinels[2])
    );
    let trajectory = get_trajectory(&home, &id, 20).unwrap();
    assert_eq!(
        trajectory.get("items").unwrap().as_array().unwrap().len(),
        3
    );
    clean(&status).expect("clean must accept the sentinel strings as strings");
    clean(&trajectory).unwrap();
    let state_text = fs::read_to_string(home.join("paper").join(format!("{id}.json"))).unwrap();
    assert!(
        state_text.contains("\\u0001__DSH_PY_NAN__\\u0001")
            || state_text.contains("\u{1}__DSH_PY_NAN__\u{1}")
    );
    // Reload after a restart (status already reloads); another hold keeps them as strings.
    let held = step_session(
        &home,
        &id,
        "hold",
        sentinels[0],
        None,
        &StepOptions::default(),
    )
    .unwrap();
    assert_eq!(
        at(&held, &["last_step", "decision_summary"]).as_str(),
        Some(sentinels[0])
    );
    assert_eq!(held.get("attempt_count").unwrap().as_i64(), Some(4));

    // F1: Python-legal bare NaN/Infinity tokens load; list/status/step/export follow Python.
    let path = home.join("paper").join(format!("{id}.json"));
    let backup = fs::read_to_string(&path).unwrap();
    // (a) trajectory row with NaN: list succeeds; status/step/clean fail with the non-finite text.
    let mut state = Json::parse(&backup).unwrap();
    replace_key(
        &mut state,
        "trajectory",
        Json::Array(vec![Json::Object(vec![
            ("attempt".to_string(), Json::int(1)),
            ("step".to_string(), Json::int(1)),
            ("decision_summary".to_string(), Json::str("x")),
            ("weird".to_string(), Json::float(f64::NAN)),
        ])]),
    );
    fs::write(&path, state.dumps()).unwrap();
    assert_eq!(list_sessions(&home).unwrap().as_array().unwrap().len(), 1);
    let nan_status = status_session(&home, &id).unwrap();
    assert_eq!(
        clean(&nan_status).unwrap_err().message(),
        "Out of range float values are not JSON compliant: nan"
    );
    let nan_error =
        step_session(&home, &id, "hold", "x", None, &StepOptions::default()).unwrap_err();
    assert_eq!(
        nan_error.message(),
        "Out of range float values are not JSON compliant: nan"
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        state.dumps(),
        "state unchanged on failed save"
    );
    assert!(
        get_trajectory(&home, &id, 20).is_ok(),
        "trajectory loads; only clean rejects it"
    );

    // (b) account.cash = Infinity: status/step raise Expected a finite number; export/list work.
    let mut state = Json::parse(&backup).unwrap();
    if let Json::Object(entries) = &mut state {
        if let Some((_, account)) = entries.iter_mut().find(|(key, _)| key == "account") {
            replace_key(account, "cash", Json::float(f64::INFINITY));
        }
    }
    fs::write(&path, state.dumps()).unwrap();
    let inf_error = status_session(&home, &id).unwrap_err();
    assert_eq!(inf_error.message(), "Expected a finite number");
    let step_error =
        step_session(&home, &id, "hold", "x", None, &StepOptions::default()).unwrap_err();
    assert_eq!(step_error.message(), "Expected a finite number");
    assert_eq!(list_sessions(&home).unwrap().as_array().unwrap().len(), 1);
    assert!(get_trajectory(&home, &id, 20).is_ok());

    // (c) snapshot price = Infinity: digest allow_nan=False fails in Python -> unavailable;
    // list skips the session and export/status report unavailable or invalid.
    let mut state = Json::parse(&backup).unwrap();
    if let Json::Object(entries) = &mut state {
        if let Some((_, snapshot)) = entries.iter_mut().find(|(key, _)| key == "snapshot") {
            if let Json::Object(snapshot_entries) = snapshot {
                if let Some((_, prices)) =
                    snapshot_entries.iter_mut().find(|(key, _)| key == "prices")
                {
                    if let Json::Object(price_entries) = prices {
                        if let Some((_, rows)) =
                            price_entries.iter_mut().find(|(key, _)| key == SYMBOLS[0])
                        {
                            if let Json::Array(rows) = rows {
                                if let Json::Array(cells) = &mut rows[0] {
                                    cells[0] = Json::float(f64::INFINITY);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    fs::write(&path, state.dumps()).unwrap();
    let snap_error = status_session(&home, &id).unwrap_err();
    assert_eq!(snap_error.message(), "Paper session unavailable or invalid");
    assert!(list_sessions(&home).unwrap().as_array().unwrap().is_empty());
    assert_eq!(
        get_trajectory(&home, &id, 20).unwrap_err().message(),
        "Paper session unavailable or invalid"
    );
    let _ = clean(&Json::object(vec![("k", Json::str("v \" z"))]));
}

#[test]
fn decimal_overflow_matches_python_behavior() {
    let home = common::temp_home("overflow");
    let histories = base_histories("synthetic fixture");
    let id = session_id(0x49);
    create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &id,
    )
    .unwrap();
    let backup = fs::read_to_string(home.join("paper").join(format!("{id}.json"))).unwrap();
    // `_account_view`: equity 100000 / initial 1e-999999 -> 1e1000004 (adjusted > Emax):
    // Python raises decimal.Overflow from status (`Overflow: [<class 'decimal.Overflow'>]`)
    // and from the pre-step observation; export (trajectory only) still succeeds.
    rehash_state(&home, &id, "overflow_initial", &backup);
    let error = status_session(&home, &id).unwrap_err();
    assert_eq!(error.class_name(), "Overflow");
    assert_eq!(error.message(), "[<class 'decimal.Overflow'>]");
    assert_eq!(error.cli_detail(), "Overflow");
    let step_error =
        step_session(&home, &id, "hold", "x", None, &StepOptions::default()).unwrap_err();
    assert_eq!(step_error.class_name(), "Overflow");
    assert_eq!(step_error.message(), "[<class 'decimal.Overflow'>]");
    assert!(
        get_trajectory(&home, &id, 20).is_ok(),
        "export/trajectory only needs the load"
    );
    let state = read_state(&home, &id);
    assert_eq!(state.get("cursor").unwrap().as_i64(), Some(0));
    assert_eq!(
        state.get("trajectory").unwrap().as_array().unwrap().len(),
        0
    );
    // Restore the original (non-overflowing) state before advancing normally.
    std::fs::write(home.join("paper").join(format!("{id}.json")), &backup).unwrap();

    // Overflow inside the step's try block: advance once normally, then make the next
    // execution-day close 1e999999 (string price in a re-hashed snapshot). `_mark` overflows;
    // Python catches it and records `failed` (state did not advance), hiding the exception.
    let _ = execute(&home, &id);
    let before_public = status_session(&home, &id).unwrap();
    let backup1 = fs::read_to_string(home.join("paper").join(format!("{id}.json"))).unwrap();
    rehash_state(&home, &id, "extreme_price", &backup1);
    let result =
        step_session(&home, &id, "hold", "extreme", None, &StepOptions::default()).unwrap();
    assert_eq!(
        at(&result, &["last_step", "outcome"]).as_str(),
        Some("failed")
    );
    assert_eq!(
        at(&result, &["last_step", "error"]).as_str(),
        Some("Paper execution failed; state did not advance")
    );
    assert_eq!(at(&result, &["completed_steps"]).as_i64(), Some(1));
    assert_eq!(
        at(&result, &["account"]).canonical(),
        before_public.get("account").unwrap().canonical()
    );
    assert!(!result.dumps().contains("Overflow"));
    let after = read_state(&home, &id);
    assert_eq!(after.get("cursor").unwrap().as_i64(), Some(1));
    assert_eq!(
        after.get("trajectory").unwrap().as_array().unwrap().len(),
        2
    );
    assert_eq!(
        get_trajectory(&home, &id, 20)
            .unwrap()
            .get("items")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn overflow_fees_notional_guard_matches_python() {
    // N2 (REVIEW-3): a crafted huge stored `account.fees` plus a trade fee overflows at the
    // cumulative add inside `_execute`'s try block. Python: `before` account view already has
    // fees=inf, so the attempted save fails with
    // `ValueError: Out of range float values are not JSON compliant: inf` and the state stays
    // byte-for-byte unchanged; no `"Infinity"` string is ever written.
    let home = common::temp_home("huge_fees");
    let histories = base_histories("synthetic fixture");
    let id = session_id(0x4a);
    create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-05",
        CashValue::Int(100000),
        &id,
    )
    .unwrap();
    let backup = fs::read_to_string(home.join("paper").join(format!("{id}.json"))).unwrap();
    rehash_state(&home, &id, "huge_fees", &backup);
    let path = home.join("paper").join(format!("{id}.json"));
    let before_bytes = fs::read(&path).unwrap();
    let error =
        step_session(&home, &id, "execute", "x", None, &StepOptions::default()).unwrap_err();
    assert_eq!(error.class_name(), "ValueError");
    assert_eq!(
        error.message(),
        "Out of range float values are not JSON compliant: inf"
    );
    assert_eq!(fs::read(&path).unwrap(), before_bytes, "state unchanged");
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        !text.contains("Infinity"),
        "no overflow marker stringified into state"
    );
    assert!(get_trajectory(&home, &id, 20).is_ok());
    // The direct public view has fees=inf (Python direct `status_session` also returns inf;
    // only CLI `clean` rejects it).
    let public = status_session(&home, &id).unwrap();
    assert_eq!(
        public.get("account").unwrap().get("fees"),
        Some(&Json::Float(f64::INFINITY))
    );
    let clean_error = clean(&public).unwrap_err();
    assert_eq!(
        clean_error.message(),
        "Out of range float values are not JSON compliant: inf"
    );
}

#[test]
fn u2028_u2029_summaries_round_trip_like_python() {
    // N1 line-protocol note: CPython `json.dumps(ensure_ascii=False)` emits U+2028/U+2029 raw;
    // the parser/writers preserve them inside strings through step/status/clean/state.
    let home = common::temp_home("u2028");
    let histories = base_histories("synthetic fixture");
    let id = session_id(0x4b);
    create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-02",
        CashValue::Int(100000),
        &id,
    )
    .unwrap();
    let summary = "a\u{2028}b\u{2029}c";
    let stepped = step_session(&home, &id, "hold", summary, None, &StepOptions::default()).unwrap();
    assert_eq!(
        at(&stepped, &["last_step", "decision_summary"]).as_str(),
        Some(summary)
    );
    let status = status_session(&home, &id).unwrap();
    assert_eq!(
        at(&status, &["last_step", "decision_summary"]).as_str(),
        Some(summary)
    );
    assert!(status.dumps().contains('\u{2028}') && status.dumps().contains('\u{2029}'));
    assert!(!status.dumps().contains("\\u2028"));
    let cleaned = clean(&status).unwrap();
    assert_eq!(
        at(&cleaned, &["last_step", "decision_summary"]).as_str(),
        Some(summary)
    );
    let state = fs::read_to_string(home.join("paper").join(format!("{id}.json"))).unwrap();
    assert!(state.contains('\u{2028}') && state.contains('\u{2029}'));
    // The pretty export text keeps the raw characters too.
    let trajectory = get_trajectory(&home, &id, 20).unwrap();
    let pretty = clean(&trajectory).unwrap().pretty();
    assert!(pretty.contains('\u{2028}') && pretty.contains('\u{2029}'));
}

#[test]
fn lone_surrogate_state_is_normalized_to_replacement_char_documented() {
    // REVIEW-3 N1 known difference (documented in PORT-NOTES): Python keeps a lone surrogate
    // from `\ud800` and fails later at UTF-8 encode (CLI status/export UnicodeEncodeError);
    // Rust `String` cannot hold surrogates, so the parser normalizes them to U+FFFD and
    // status/export succeed with the replacement character while `list` matches Python.
    let home = common::temp_home("surrogate");
    let histories = base_histories("synthetic fixture");
    let id = session_id(0x4c);
    create_injected(
        &home,
        &histories,
        &base_calendar(),
        "2024-01-01",
        "2024-01-02",
        CashValue::Int(100000),
        &id,
    )
    .unwrap();
    let path = home.join("paper").join(format!("{id}.json"));
    let backup = fs::read_to_string(&path).unwrap();
    let row = r#"[{"attempt":1,"step":1,"as_of":"2023-12-29","action":"invalid","outcome":"rejected","advanced":false,"decision_summary":"\ud800","case_ids":[],"fills":[]}]"#;
    let patched = backup.replace("\"trajectory\":[]", &format!("\"trajectory\":{row}"));
    assert_ne!(patched, backup);
    fs::write(&path, &patched).unwrap();
    let status = status_session(&home, &id).unwrap();
    assert_eq!(
        at(&status, &["last_step", "decision_summary"]).as_str(),
        Some("\u{FFFD}")
    );
    assert_eq!(list_sessions(&home).unwrap().as_array().unwrap().len(), 1);
    assert!(clean(&status).is_ok());
    assert!(get_trajectory(&home, &id, 20).is_ok());
    let _ = backup;
}
