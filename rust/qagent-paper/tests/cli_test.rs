//! `tests/test_paper_cli.py` scenarios + paper export/run branches through the Rust CLI layer
//! (real SQLite `store::Store` ledger, temp `QAGENT_HOME`, offline fixtures).

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use common::{at, base_calendar, base_histories, num, session_id, text, FixedToday};
use qagent_paper::{
    clean, create_session, dispatch_with_ledger, get_trajectory, resolve_path, status_session,
    step_session, CliDeps, CreateOptions, FixtureProvider, Json, PaperError, ResearchReply,
    ScriptedBackend, StepOptions, StoreLedger, RESEARCH_PROMPT, SYMBOLS,
};

static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn env_guard() -> std::sync::MutexGuard<'static, ()> {
    ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

fn new_ledger(home: &Path, counter: Arc<AtomicUsize>) -> StoreLedger {
    let ids = move || format!("{:031x}{:x}", 0u128, counter.fetch_add(1, Ordering::SeqCst));
    StoreLedger::open_with_hooks(home, ids, chrono::Utc::now).unwrap()
}

fn run(
    home: &Path,
    argv: &[&str],
    deps: &mut CliDeps<'_>,
    ledger: &mut StoreLedger,
) -> (i32, String, String) {
    let args: Vec<String> = argv.iter().map(|value| value.to_string()).collect();
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let code = dispatch_with_ledger(home, &args, &mut out, &mut err, deps, ledger);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn create_injected(home: &Path, sid: &str, start: &str, end: &str) {
    let histories = base_histories("synthetic fixture");
    let clock = FixedToday::new("2026-12-19");
    create_session(
        home,
        start,
        end,
        CreateOptions {
            histories: Some(&histories),
            calendar: Some(&base_calendar()),
            clock: Some(&clock),
            session_id: Some(sid),
            ..Default::default()
        },
    )
    .unwrap();
}

#[test]
fn explicit_tencent_history_source_and_run_history() {
    let _env = env_guard();
    let home = common::temp_home("cli-tencent");
    let histories = base_histories("Tencent Finance/web.ifzq.gtimg.cn/hfqday");
    let provider = FixtureProvider::new(base_calendar(), histories);
    let clock = FixedToday::new("2024-01-03");
    let sid = session_id(0x21);
    let counter = Arc::new(AtomicUsize::new(1));
    let mut ledger = new_ledger(&home, counter.clone());
    let mut deps = CliDeps {
        provider: Some(&provider),
        clock: Some(&clock),
        session_id: Some(&sid),
        runner: None,
    };
    let (code, stdout, stderr) = run(
        &home,
        &[
            "create",
            "--start",
            "2024-01-01",
            "--end",
            "2024-01-05",
            "--source",
            "tencent",
        ],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stderr.is_empty());
    let created = Json::parse(stdout.trim()).unwrap();
    let run_id = "00000000000000000000000000000001";
    assert_eq!(text(at(&created, &["creation_run_id"])), run_id);
    assert_eq!(text(at(&created, &["status"])), "active");
    assert_eq!(
        text(at(&created, &["source"])),
        "Tencent Finance/fqkline/hfqday + AKShare/tool_trade_date_hist_sina"
    );
    assert_eq!(at(&created, &["planned_steps"]).as_i64(), Some(2));
    assert_eq!(num(at(&created, &["initial_cash"])), 100000.0);
    assert_eq!(text(at(&created, &["observation", "as_of"])), "2023-12-29");
    // Provider calls: explicit Tencent source, no fallback, requested range only.
    let calls = provider.take_calls();
    assert_eq!(calls.len(), 10);
    assert!(calls
        .iter()
        .all(|call| call.source == "tencent" && call.end == "2024-01-02" && call.adjust == "hfq"));
    assert_eq!(provider.calendar_calls(), 1);
    // The CLI uses the argparse default `initial_cash=100000` (int) when the flag is omitted.
    let state = std::fs::read_to_string(home.join("paper").join(format!("{sid}.json"))).unwrap();
    let state_json = Json::parse(&state).unwrap();
    assert_eq!(state_json.get_str("initial_cash"), Some("100000"));
    // Run history: the creation run is recorded with the cleaned result.
    let rows = ledger.summary().unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(text(rows[0].get("id").unwrap()), run_id);
    assert_eq!(
        text(rows[0].get("question").unwrap()),
        "paper account creation"
    );
    assert_eq!(text(rows[0].get("kind").unwrap()), "paper_create");
    assert_eq!(text(rows[0].get("status").unwrap()), "completed");
    // The store canonicalizes JSON (sorted keys); compare canonical text, not insertion order.
    assert_eq!(
        rows[0].get("result").unwrap().canonical(),
        created.canonical()
    );
    // The run history is durable: a fresh store sees the same row.
    let mut reopened = StoreLedger::open(&home).unwrap();
    let again = reopened.summary().unwrap();
    assert_eq!(
        text(again.as_array().unwrap()[0].get("kind").unwrap()),
        "paper_create"
    );
    // --initial-cash is converted with float() when provided.
    let sid2 = session_id(0x22);
    let provider2 = FixtureProvider::new(
        base_calendar(),
        base_histories("Tencent Finance/web.ifzq.gtimg.cn/hfqday"),
    );
    let mut deps2 = CliDeps {
        provider: Some(&provider2),
        clock: Some(&clock),
        session_id: Some(&sid2),
        runner: None,
    };
    let (code2, _, _) = run(
        &home,
        &[
            "create",
            "--start",
            "2024-01-01",
            "--end",
            "2024-01-05",
            "--initial-cash",
            "100000",
            "--source",
            "tencent",
        ],
        &mut deps2,
        &mut ledger,
    );
    assert_eq!(code2, 0);
    let state2 = std::fs::read_to_string(home.join("paper").join(format!("{sid2}.json"))).unwrap();
    assert_eq!(
        Json::parse(&state2).unwrap().get_str("initial_cash"),
        Some("100000.0")
    );
}

#[test]
fn failed_creation_remains_in_run_history() {
    let _env = env_guard();
    let home = common::temp_home("cli-failed");
    let histories = base_histories("AKShare/fund_etf_hist_em");
    let mut provider = FixtureProvider::new(base_calendar(), histories);
    provider.history_errors.insert(
        SYMBOLS[0].to_string(),
        PaperError::new("RuntimeError", "Future 999999"),
    );
    let clock = FixedToday::new("2024-01-03");
    let sid = session_id(0x23);
    let mut ledger = new_ledger(&home, Arc::new(AtomicUsize::new(7)));
    let mut deps = CliDeps {
        provider: Some(&provider),
        clock: Some(&clock),
        session_id: Some(&sid),
        runner: None,
    };
    let (code, stdout, stderr) = run(
        &home,
        &["create", "--start", "2024-01-01", "--end", "2024-01-05"],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert_eq!(
        stderr,
        "错误: 159915: paper history unavailable, incomplete, or invalid; no session created\n"
    );
    assert!(!stderr.contains("999999"));
    assert!(!home.join("paper").join(format!("{sid}.json")).exists());
    let rows = ledger.summary().unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(text(rows[0].get("kind").unwrap()), "paper_create");
    assert_eq!(text(rows[0].get("status").unwrap()), "failed");
    let result = rows[0].get("result").unwrap();
    assert_eq!(text(result.get("error").unwrap()), "ValueError");
    assert_eq!(text(result.get("start").unwrap()), "2024-01-01");
    assert_eq!(text(result.get("end").unwrap()), "2024-01-05");
    assert_eq!(text(result.get("history_source").unwrap()), "akshare");
    assert_eq!(result.as_object().unwrap().len(), 4);
}

#[test]
fn list_and_export_report_actual_item_count_and_clean_output() {
    let _env = env_guard();
    let home = common::temp_home("cli-export");
    let sid = session_id(0x24);
    create_injected(&home, &sid, "2024-01-01", "2024-01-02");
    step_session(&home, &sid, "hold", "等待", None, &StepOptions::default()).unwrap();
    step_session(
        &home,
        &sid,
        "hold",
        "再次等待",
        None,
        &StepOptions::default(),
    )
    .unwrap();
    let counter = Arc::new(AtomicUsize::new(100));
    let mut ledger = new_ledger(&home, counter);
    let mut deps = CliDeps::default();
    let (code, stdout, stderr) = run(&home, &["list"], &mut deps, &mut ledger);
    assert_eq!(code, 0, "{stderr}");
    let listed = Json::parse(stdout.trim()).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(
        text(listed.as_array().unwrap()[0].get("status").unwrap()),
        "completed"
    );
    assert!(stdout.starts_with("[\n  {"));
    // export --limit 150 writes the trajectory pretty-printed with a trailing newline.
    let (code, stdout, stderr) = run(
        &home,
        &["export", &sid, "--limit", "150"],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 0, "{stderr}");
    let result = Json::parse(stdout.trim()).unwrap();
    assert_eq!(at(&result, &["session_id"]).as_str(), Some(sid.as_str()));
    assert_eq!(at(&result, &["exported_steps"]).as_i64(), Some(2));
    let path = text(at(&result, &["path"]));
    let expected_root = resolve_path(&home).join("paper").join("exports");
    assert_eq!(Path::new(path).parent().unwrap(), expected_root.as_path());
    let trajectory = get_trajectory(&home, &sid, 150).unwrap();
    let expected_content = format!("{}\n", clean(&trajectory).unwrap().pretty());
    assert_eq!(std::fs::read_to_string(path).unwrap(), expected_content);
    assert!(expected_content.ends_with("}\n"));
    // --limit 1 exports only the last attempt and reports 1.
    let (code, stdout, _) = run(
        &home,
        &["export", &sid, "--limit", "1"],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 0);
    let result = Json::parse(stdout.trim()).unwrap();
    assert_eq!(at(&result, &["exported_steps"]).as_i64(), Some(1));
    let trajectory = get_trajectory(&home, &sid, 1).unwrap();
    assert_eq!(
        std::fs::read_to_string(text(at(&result, &["path"]))).unwrap(),
        format!("{}\n", clean(&trajectory).unwrap().pretty())
    );
    // Out-of-range limit and invalid IDs surface as ValueError text with exit 1.
    let (code, stdout, stderr) = run(
        &home,
        &["export", &sid, "--limit", "0"],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert_eq!(stderr, "错误: trajectory limit must be 1..2000\n");
    let (code, _, stderr) = run(&home, &["export", "../escape"], &mut deps, &mut ledger);
    assert_eq!(code, 1);
    assert_eq!(stderr, "错误: Invalid paper session ID\n");
}

#[test]
fn partial_agent_batch_returns_nonzero_and_passes_steps() {
    let _env = env_guard();
    let home = common::temp_home("cli-run");
    let sid = session_id(0x25);
    create_injected(&home, &sid, "2024-01-01", "2024-01-02");
    let before = r#"{"status":"active","observation":{"as_of":"2024-01-01"}}"#;
    let after = r#"{"status":"active","observation":{"as_of":"2024-01-02"},"last_step":{"advanced":true,"generation":{"entrypoint":"agent","run_id":"r1"}}}"#;
    // Non-advancing model: 0 steps generated, partial, exit 1.
    let mut backend = ScriptedBackend::new(
        vec![Ok(Json::parse(before).unwrap())],
        true,
        vec![Ok(ResearchReply {
            run_id: "r1".into(),
            status: "completed".into(),
        })],
    );
    let mut ledger = new_ledger(&home, Arc::new(AtomicUsize::new(200)));
    let mut deps = CliDeps {
        provider: None,
        clock: None,
        session_id: None,
        runner: Some(&mut backend),
    };
    let (code, stdout, stderr) = run(
        &home,
        &["run", &sid, "--steps", "150"],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 1, "{stderr}");
    let result = Json::parse(stdout.trim()).unwrap();
    assert_eq!(at(&result, &["status"]).as_str(), Some("partial"));
    assert_eq!(at(&result, &["generated_steps"]).as_i64(), Some(0));
    assert_eq!(at(&result, &["requested_steps"]).as_i64(), Some(150));
    assert_eq!(at(&result, &["session_id"]).as_str(), Some(sid.as_str()));
    assert_eq!(backend.calls.len(), 1);
    assert_eq!(backend.calls[0].session_id, sid);
    assert_eq!(backend.calls[0].question, RESEARCH_PROMPT);
    assert_eq!(backend.status_calls, 3);
    // Saved step but incomplete report: 1 step counted, partial, exit 1, no retry.
    let mut backend = ScriptedBackend::new(
        vec![
            Ok(Json::parse(before).unwrap()),
            Ok(Json::parse(after).unwrap()),
            Ok(Json::parse(after).unwrap()),
        ],
        false,
        vec![Ok(ResearchReply {
            run_id: "r1".into(),
            status: "partial".into(),
        })],
    );
    let mut deps = CliDeps {
        provider: None,
        clock: None,
        session_id: None,
        runner: Some(&mut backend),
    };
    let (code, stdout, _) = run(
        &home,
        &["run", &sid, "--steps", "1"],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 1);
    let result = Json::parse(stdout.trim()).unwrap();
    assert_eq!(at(&result, &["status"]).as_str(), Some("partial"));
    assert_eq!(at(&result, &["generated_steps"]).as_i64(), Some(1));
    assert_eq!(backend.calls.len(), 1);
    // Invalid --steps is rejected by the runner with the ValueError text and exit 1.
    let mut backend = ScriptedBackend::new(vec![], true, vec![]);
    let mut deps = CliDeps {
        provider: None,
        clock: None,
        session_id: None,
        runner: Some(&mut backend),
    };
    let (code, stdout, stderr) = run(
        &home,
        &["run", &sid, "--steps", "0"],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert_eq!(stderr, "错误: steps must be an integer in 1..150\n");
    assert_eq!(backend.status_calls, 0);
    // No extra runs were recorded by `run` itself (the research agent owns its runs).
    assert!(ledger.summary().unwrap().as_array().unwrap().is_empty());
}

#[test]
fn cli_step_redacts_outputs_but_persists_the_public_summary() {
    let _env = env_guard();
    let home = common::temp_home("cli-step");
    let sid = session_id(0x26);
    create_injected(&home, &sid, "2024-01-01", "2024-01-02");
    let mut ledger = new_ledger(&home, Arc::new(AtomicUsize::new(300)));
    let mut deps = CliDeps::default();
    let (code, stdout, stderr) = run(
        &home,
        &[
            "step",
            &sid,
            "--action",
            "hold",
            "--summary",
            "sk-abcdefghijklmnop 等待",
        ],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 0, "{stderr}");
    let stepper = Json::parse(stdout.trim()).unwrap();
    assert_eq!(
        text(at(&stepper, &["last_step", "decision_summary"])),
        "[REDACTED] 等待"
    );
    assert_eq!(text(at(&stepper, &["last_step", "outcome"])), "held");
    // paper.py stores the summary unredacted; only CLI output / exports / run results clean it.
    let state = std::fs::read_to_string(home.join("paper").join(format!("{sid}.json"))).unwrap();
    assert!(state.contains("sk-abcdefghijklmnop 等待"));
    let (code, stdout, _) = run(&home, &["status", &sid], &mut deps, &mut ledger);
    assert_eq!(code, 0);
    assert!(!stdout.contains("sk-abcdefghijklmnop"));
    assert!(stdout.contains("[REDACTED] 等待"));
    let (code, stdout, _) = run(
        &home,
        &["export", &sid, "--limit", "150"],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 0);
    let result = Json::parse(stdout.trim()).unwrap();
    let exported = std::fs::read_to_string(text(at(&result, &["path"]))).unwrap();
    assert!(!exported.contains("sk-abcdefghijklmnop"));
    assert!(exported.contains("[REDACTED] 等待"));
    // CLI usage errors exit 2 (argparse is not otherwise ported here).
    let (code, stdout, stderr) = run(
        &home,
        &["create", "--start", "2024-01-01"],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 2);
    assert!(stdout.is_empty());
    assert!(stderr.contains("--end"));
}

#[test]
fn cli_output_rejects_nonfinite_account_view_without_leaking_or_rewriting_state() {
    // R2: a stored account string whose float(Decimal) overflows makes `_public` contain
    // Infinity. The original CLI's `clean` -> `json.dumps(allow_nan=False)` raises
    // `ValueError: Out of range float values are not JSON compliant: inf`; the state file is
    // untouched and nothing non-finite is printed.
    let _env = env_guard();
    let home = common::temp_home("cli-nonfinite");
    let sid = session_id(0x27);
    create_injected(&home, &sid, "2024-01-01", "2024-01-02");
    let path = home.join("paper").join(format!("{sid}.json"));
    let text = std::fs::read_to_string(&path).unwrap();
    let mut state: serde_json::Value = serde_json::from_str(&text).unwrap();
    state["account"]["cash"] = serde_json::json!("1E+400");
    let edited = serde_json::to_string(&state).unwrap();
    std::fs::write(&path, &edited).unwrap();
    let public = qagent_paper::status_session(&home, &sid).unwrap();
    assert_eq!(
        public.get("account").unwrap().get("cash"),
        Some(&Json::Float(f64::INFINITY))
    );
    let clean_error = clean(&public).unwrap_err();
    assert_eq!(
        clean_error.message(),
        "Out of range float values are not JSON compliant: inf"
    );
    let mut ledger = new_ledger(&home, Arc::new(AtomicUsize::new(400)));
    let mut deps = CliDeps::default();
    let (code, stdout, stderr) = run(&home, &["status", &sid], &mut deps, &mut ledger);
    assert_eq!(code, 1);
    assert!(stdout.is_empty(), "no raw Infinity output: {stdout}");
    assert_eq!(
        stderr,
        "错误: Out of range float values are not JSON compliant: inf\n"
    );
    assert!(!stderr.contains("Infinity"));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        edited,
        "state file unchanged"
    );
    // A CLI create whose public result contains Infinity (initial_cash tiny-cash accounting
    // here is finite; `--initial-cash` is float so this path is covered by the direct API).
    let _ = (path, text);
}

#[test]
fn clean_failure_text_uses_cpython_messages_and_traceback_final_line() {
    let _env = env_guard();
    let home = common::temp_home("cli-clean-fail");
    let sid = session_id(0x28);
    create_injected(&home, &sid, "2024-01-01", "2024-01-02");
    let mut ledger = new_ledger(&home, Arc::new(AtomicUsize::new(500)));
    let mut deps = CliDeps::default();
    // A quote in the env secret breaks the structural JSON quotes inside `clean` (spaced
    // CPython serialization). The first clean fails with JSONDecodeError; `cli.main`'s except
    // handler calls clean(detail) again, which also fails: Python prints an uncaught traceback
    // whose final line is `json.decoder.JSONDecodeError: Expecting value: line 1 column 1
    // (char 0)`. Rust emits that final line (traceback frames are not reproduced).
    std::env::set_var("LLM_API_KEY", "\"");
    let (code, stdout, stderr) = run(
        &home,
        &["step", &sid, "--action", "hold", "--summary", "a\"b"],
        &mut deps,
        &mut ledger,
    );
    std::env::remove_var("LLM_API_KEY");
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    // Python: after `[REDACTED]` the next char is `R` -> Expecting value at column 2 (char 1).
    assert_eq!(
        stderr,
        "json.decoder.JSONDecodeError: Expecting value: line 1 column 2 (char 1)\n"
    );
    // The step itself was saved before output cleaning failed.
    assert_eq!(
        at(&status_session(&home, &sid).unwrap(), &["completed_steps"]).as_i64(),
        Some(1)
    );
    // A literal `\n` (backslash + n) secret leaves an invalid escape (`\[`) at the CPython
    // spaced-text column; the first clean fails, the detail itself cleans fine -> 错误: <msg>.
    std::env::set_var("LLM_API_KEY", "\\n");
    // Persist a summary containing the literal `\n` (backslash + n) so the later status
    // output contains the invalid escape after redaction.
    let (code, _, _) = run(
        &home,
        &["step", &sid, "--action", "hold", "--summary", "a\\nb"],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 1);
    let public = status_session(&home, &sid).unwrap();
    let expected = clean(&public).unwrap_err();
    let (code, stdout, stderr) = run(&home, &["status", &sid], &mut deps, &mut ledger);
    std::env::remove_var("LLM_API_KEY");
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert_eq!(stderr, format!("错误: {}\n", expected.message()));
    assert_eq!(expected.class_name(), "JSONDecodeError");
    assert!(expected
        .message()
        .starts_with("Invalid \\escape: line 1 column "));
}

#[test]
fn cli_reports_decimal_overflow_with_python_class_name() {
    let _env = env_guard();
    let home = common::temp_home("cli-overflow");
    let sid = session_id(0x29);
    create_injected(&home, &sid, "2024-01-01", "2024-01-02");
    let path = home.join("paper").join(format!("{sid}.json"));
    let mut state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    state["initial_cash"] = serde_json::json!("1e-999999");
    std::fs::write(&path, serde_json::to_string(&state).unwrap()).unwrap();
    let mut ledger = new_ledger(&home, Arc::new(AtomicUsize::new(600)));
    let mut deps = CliDeps::default();
    // Python: `type(exc).__name__` = "Overflow" for a non-ValueError -> `错误: Overflow`.
    let (code, stdout, stderr) = run(&home, &["status", &sid], &mut deps, &mut ledger);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert_eq!(stderr, "错误: Overflow\n");
    let (code, _, stderr) = run(
        &home,
        &["export", &sid, "--limit", "150"],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    let (code, _, stderr) = run(
        &home,
        &["step", &sid, "--action", "hold", "--summary", "x"],
        &mut deps,
        &mut ledger,
    );
    assert_eq!(code, 1);
    assert_eq!(stderr, "错误: Overflow\n");
    // State stayed at cursor 0 (the pre-step observation overflowed before the try block).
    let state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(state["cursor"], 0);
}
