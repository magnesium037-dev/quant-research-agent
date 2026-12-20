//! Ports of the 17 `tests/test_memory.py` scenarios plus integration checks against the real
//! `rust/store::Store` (via the `store-adapter` trait impl). The duck-typed `Records` double
//! mirrors `tests/test_memory.py` for lineage scenarios; export success/failure/retry/redaction
//! paths all run through real SQLite storage.

#![cfg(feature = "store-adapter")]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use qagent_memory::{
    apply_summary, atomic_write_with, compact_input, empty_memory, export_memory_with,
    fallback_summary, finalize_memory, json_text, prepare_memory, render_memory, ExportStore,
    MemoryError, Redaction, RunStore,
};
use serde_json::{json, Map, Value};
use store::Store;

const NOW: &str = "2026-12-20T00:00:00+00:00";

struct Records {
    rows: Map<String, Value>,
}

impl Records {
    fn new(rows: Vec<Value>) -> Self {
        let mut map = Map::new();
        for row in rows {
            let id = row["id"].as_str().expect("row id").to_string();
            map.insert(id, row);
        }
        Self { rows: map }
    }

    fn from_map(rows: Map<String, Value>) -> Self {
        Self { rows }
    }
}

impl RunStore for Records {
    fn get_run(&mut self, run_id: &Value) -> Result<Value, MemoryError> {
        let Some(key) = run_id.as_str() else {
            return Err(MemoryError::new("KeyError", json_text(run_id).unwrap()));
        };
        self.rows
            .get(key)
            .cloned()
            .ok_or_else(|| MemoryError::new("KeyError", format!("'{key}'")))
    }
}

impl ExportStore for Records {
    fn home(&self) -> &Path {
        Path::new(".")
    }
}

fn row(run_id: &str, parent: Option<&str>, text: &str, snapshot: Option<&Value>) -> Value {
    let mut result = Map::new();
    result.insert("report".to_string(), json!(text));
    if let Some(parent) = parent {
        result.insert("parent_run_id".to_string(), json!(parent));
    }
    if let Some(snapshot) = snapshot {
        result.insert("working_memory".to_string(), snapshot.clone());
    }
    let mut row = Map::new();
    row.insert("id".to_string(), json!(run_id));
    row.insert("question".to_string(), json!(format!("问题{run_id}")));
    row.insert("status".to_string(), json!("completed"));
    row.insert("result".to_string(), Value::Object(result));
    Value::Object(row)
}

fn json_chars(value: &Value) -> usize {
    json_text(value).unwrap().chars().count()
}

fn prepare_previous(previous: &Value) -> (Value, Vec<Value>) {
    let now = NOW;
    let mut store = Records::new(vec![]);
    prepare_memory(&mut store, "new", None, Some(previous), now).unwrap()
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let base = std::env::temp_dir();
        for _ in 0..10_000 {
            let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!(
                "qagent-memory-test-{tag}-{}-{counter}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("temp dir: {error}"),
            }
        }
        panic!("could not create temp dir");
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn fixed_clock() -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
        .expect("fixed clock")
        .with_timezone(&chrono::Utc)
}

fn store_with_ids(home: &Path, ids: Vec<&str>) -> Store {
    let owned: Vec<String> = ids.into_iter().map(str::to_owned).collect();
    let counter = Arc::new(Mutex::new(0usize));
    Store::with_hooks(
        home,
        move || {
            let mut index = counter.lock().expect("id counter");
            let id = owned.get(*index).cloned().unwrap_or_default();
            *index += 1;
            id
        },
        fixed_clock,
    )
    .expect("store")
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

// 1. test_short_previous_and_new_session
#[test]
fn test_short_previous_and_new_session() {
    let mut store = Records::new(vec![]);
    let (working, overflow) = prepare_memory(
        &mut store,
        "new",
        None,
        Some(&json!({"answer": "旧回答"})),
        NOW,
    )
    .unwrap();
    assert_eq!(
        working["recent_turns"],
        json!([{"question": "", "answer": "旧回答"}])
    );
    assert_eq!(overflow, Vec::<Value>::new());
    assert_eq!(working["session_id"], json!("new"));
    let (fresh, _) = prepare_memory(&mut store, "fresh", None, None, NOW).unwrap();
    assert_eq!(fresh["summary"]["text"], json!(""));
    assert_eq!(fresh["state"]["decisions"], json!([]));
}

// 2. test_overflow_preserves_whole_recent_turns_and_early_question
#[test]
fn test_overflow_preserves_whole_recent_turns_and_early_question() {
    let turns: Vec<Value> = (0..4)
        .map(|index| {
            json!({
                "run_id": index.to_string(),
                "question": if index == 0 { "早期项目目标" } else { "问题" },
                "answer": "甲".repeat(5000)
            })
        })
        .collect();
    let previous = Value::Array(turns.clone());
    let (working, overflow) = prepare_previous(&previous);
    assert_eq!(working["recent_turns"], Value::Array(turns[2..].to_vec()));
    assert_eq!(overflow, turns[..2].to_vec());
    assert!(json_chars(&working["recent_turns"]) <= 12000);
    let compact = compact_input(&working, &overflow).unwrap();
    assert!(json_text(&compact).unwrap().contains("早期项目目标"));
}

// 3. test_oversize_turn_has_explicit_excerpt_head_tail_and_original
#[test]
fn test_oversize_turn_has_explicit_excerpt_head_tail_and_original() {
    let original = json!({
        "question": "保留问题",
        "answer": format!("开头锚点{}末尾锚点", "中".repeat(30000))
    });
    let (working, overflow) = prepare_previous(&original);
    let recent = &working["recent_turns"][0];
    assert_eq!(recent["truncated"], json!(true));
    assert_eq!(recent["question"], json!("保留问题"));
    let answer = recent["answer"].as_str().unwrap();
    assert!(answer.contains("开头锚点"));
    assert!(answer.contains("末尾锚点"));
    assert_eq!(overflow, vec![original]);
    assert!(!working["warnings"].as_array().unwrap().is_empty());
    assert!(json_chars(&working["recent_turns"]) <= 12000);
}

// 4. test_control_characters_respect_serialized_budget
#[test]
fn test_control_characters_respect_serialized_budget() {
    let (working, _) = prepare_previous(&json!({
        "question": "\u{0}".repeat(10000),
        "answer": "\n".repeat(30000)
    }));
    assert!(json_chars(&working["recent_turns"]) <= 12000);
}

// 5. test_parent_snapshot_restart_branch_and_ignores_unrelated_previous
#[test]
fn test_parent_snapshot_restart_branch_and_ignores_unrelated_previous() {
    let mut original = empty_memory("root", None, NOW);
    original["state"]["goal"] = json!("原始目标");
    original["state"]["decisions"] = json!(["使用合成数据"]);
    let original =
        finalize_memory(&original, "root", "第一问", "第一答", "completed", NOW).unwrap();
    let mut store = Records::new(vec![row("root", None, "回答", Some(&original))]);
    let (first, _) = prepare_memory(
        &mut store,
        "branch-a",
        Some("root"),
        Some(&json!({"answer": "错误分支"})),
        NOW,
    )
    .unwrap();
    let (second, _) = prepare_memory(&mut store, "branch-b", Some("root"), None, NOW).unwrap();
    assert_eq!(first["session_id"], json!("root"));
    assert_eq!(first["parent_run_id"], json!("root"));
    assert!(!json_text(&first).unwrap().contains("错误分支"));
    // Mutating the first branch must not affect the snapshot or the second branch.
    let mut first = first;
    first["state"]["decisions"] = json!([]);
    assert_eq!(second["state"]["decisions"], json!(["使用合成数据"]));
    assert_eq!(original["state"]["decisions"], json!(["使用合成数据"]));
}

// 6. test_recursive_summary_retains_old_summary_and_tracks_provenance
#[test]
fn test_recursive_summary_retains_old_summary_and_tracks_provenance() {
    let mut working = empty_memory("new", None, NOW);
    apply_summary(
        &mut working,
        &[json!({"run_id": "old"})],
        "最早目标仍然有效",
        "model",
    )
    .unwrap();
    let overflow = vec![json!({"run_id": "later", "question": "后续", "answer": "结论"})];
    let compact = compact_input(&working, &overflow).unwrap();
    assert_eq!(compact["old_summary"], json!("最早目标仍然有效"));
    apply_summary(
        &mut working,
        &overflow,
        "最早目标仍然有效；后续结论",
        "model",
    )
    .unwrap();
    assert_eq!(working["summary"]["compacted_turns"], json!(2));
    assert_eq!(working["summary"]["last_compacted_run_id"], json!("later"));
    assert_eq!(working["summary"]["method"], json!("model"));
}

// 7. test_invalid_summary_and_extractive_fallback_are_explicit
#[test]
fn test_invalid_summary_and_extractive_fallback_are_explicit() {
    let mut working = empty_memory("new", None, NOW);
    let error = apply_summary(&mut working, &[], &"甲".repeat(4001), "model").unwrap_err();
    assert_eq!(error.class_name(), "ValueError");
    let turns: Vec<Value> = (0..100)
        .map(|index| {
            json!({
                "run_id": index.to_string(),
                "question": if index == 0 { "早期约束" } else { "后续" },
                "answer": "答".repeat(3000)
            })
        })
        .collect();
    let fallback = fallback_summary(&working, &turns).unwrap();
    assert!(fallback.contains("摘录回退"));
    assert!(fallback.contains("早期约束"));
    assert!(fallback.chars().count() <= 4000);
    apply_summary(&mut working, &turns, &fallback, "extractive").unwrap();
    assert_eq!(working["summary"]["method"], json!("extractive"));
}

// 8. test_compact_input_remains_valid_json_and_bounded
#[test]
fn test_compact_input_remains_valid_json_and_bounded() {
    let mut working = empty_memory("new", None, NOW);
    working["summary"]["text"] = json!(format!("最早摘要{}", "旧".repeat(3990)));
    let turns: Vec<Value> = (0..100)
        .map(|index| {
            json!({
                "run_id": index.to_string(),
                "question": if index == 0 { "早期目标".to_string() } else { "\u{0}".repeat(10000) },
                "answer": "甲".repeat(50000)
            })
        })
        .collect();
    let compact = compact_input(&working, &turns).unwrap();
    let serialized = json_text(&compact).unwrap();
    assert!(serialized.chars().count() <= 24000);
    let parsed: Value = serde_json::from_str(&serialized).unwrap();
    assert_eq!(parsed["truncated"], json!(true));
    assert!(serialized.contains("最早摘要"));
    assert!(serialized.contains("早期目标"));
    assert_eq!(compact["total_turns"], json!(100));
}

// 9. test_recursive_summary_escaped_controls_respect_input_budget
#[test]
fn test_recursive_summary_escaped_controls_respect_input_budget() {
    let mut working = empty_memory("new", None, NOW);
    working["summary"]["text"] = json!(format!("摘要头{}摘要尾", "\u{0}".repeat(3990)));
    let cases: Vec<Vec<Value>> = vec![
        vec![json!({"question": "问题", "answer": "回答"})],
        (0..100)
            .map(|index| json!({"run_id": index.to_string(), "question": "问题", "answer": "\u{0}".repeat(4000)}))
            .collect(),
    ];
    for turns in cases {
        let expected_total = turns.len();
        let compact = compact_input(&working, &turns).unwrap();
        let serialized = json_text(&compact).unwrap();
        assert!(serialized.chars().count() <= 24000);
        let parsed: Value = serde_json::from_str(&serialized).unwrap();
        assert_eq!(parsed["truncated"], json!(true));
        let old_summary = compact["old_summary"].as_str().unwrap();
        assert!(old_summary.contains("摘要头"));
        assert!(old_summary.contains("摘要尾"));
        assert_eq!(compact["total_turns"], json!(expected_total));
    }
}

// 10. test_old_parent_chain_and_cycle_missing_limits
#[test]
fn test_old_parent_chain_and_cycle_missing_limits() {
    let mut store = Records::new(vec![
        row("a", Some("b"), "回答", None),
        row("b", None, "回答", None),
    ]);
    let (working, _) = prepare_memory(&mut store, "new", Some("a"), None, NOW).unwrap();
    assert_eq!(
        working["recent_turns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|turn| turn["run_id"].as_str().unwrap().to_string())
            .collect::<Vec<_>>(),
        vec!["b".to_string(), "a".to_string()]
    );
    assert_eq!(working["session_id"], json!("b"));

    let mut cycle_rows = Map::new();
    cycle_rows.insert("a".to_string(), row("a", Some("b"), "回答", None));
    cycle_rows.insert("b".to_string(), row("b", Some("a"), "回答", None));
    let mut store = Records::from_map(cycle_rows);
    let (working, _) = prepare_memory(&mut store, "new", Some("a"), None, NOW).unwrap();
    assert!(working["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warning| warning.as_str().unwrap().contains("环路")));

    let mut empty = Records::new(vec![]);
    let (working, _) = prepare_memory(&mut empty, "new", Some("missing"), None, NOW).unwrap();
    assert!(working["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warning| warning.as_str().unwrap().contains("缺失")));

    let many_rows: Vec<Value> = (0..101)
        .map(|index| {
            row(
                &index.to_string(),
                Some(&(index + 1).to_string()),
                "回答",
                None,
            )
        })
        .collect();
    let mut many = Records::new(many_rows);
    let (working, overflow) = prepare_memory(&mut many, "new", Some("0"), None, NOW).unwrap();
    assert!(working["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warning| warning.as_str().unwrap().contains("100")));
    assert_eq!(
        working["recent_turns"].as_array().unwrap().len() + overflow.len(),
        100
    );
}

// 11. test_invalid_snapshot_recovers_without_using_invalid_state
#[test]
fn test_invalid_snapshot_recovers_without_using_invalid_state() {
    let mut snapshot = empty_memory("old", None, NOW);
    snapshot["state"]["decisions"] = json!(["无效".repeat(301)]);
    let mut store = Records::new(vec![row("old", None, "回答", Some(&snapshot))]);
    let (working, _) = prepare_memory(&mut store, "new", Some("old"), None, NOW).unwrap();
    assert_eq!(working["state"]["decisions"], json!([]));
    assert_eq!(working["recent_turns"][0]["answer"], json!("回答"));
    assert!(working["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warning| warning.as_str().unwrap().contains("格式无效")));
}

// 12. test_finalize_preserves_explicit_clear_and_full_current_report
#[test]
fn test_finalize_preserves_explicit_clear_and_full_current_report() {
    let working = empty_memory("new", None, NOW);
    let report = "长".repeat(30000);
    let final_memory =
        finalize_memory(&working, "new", "当前问题", &report, "partial", NOW).unwrap();
    assert_eq!(final_memory["state"]["goal"], json!(""));
    assert_eq!(final_memory["run_status"], json!("partial"));
    assert_eq!(final_memory["recent_turns"][0]["answer"], json!(report));
    assert_eq!(working["recent_turns"], json!([]));
}

// 13. test_exports_match_canonical_restart_and_ignore_file_changes
#[test]
fn test_exports_match_canonical_restart_and_ignore_file_changes() {
    let temp = TempDir::new("export-restart");
    let home = temp.path();
    let mut store = store_with_ids(home, vec!["run-13"]);
    let run_id = store.create_run("问题", "research").unwrap();
    let working = finalize_memory(
        &empty_memory(&run_id, None, NOW),
        &run_id,
        "问题",
        "回答",
        "completed",
        NOW,
    )
    .unwrap();
    store
        .finish_run(
            run_id.as_str(),
            json!({"working_memory": working, "report": "回答"}),
            "completed",
        )
        .unwrap();
    let paths = export_memory_with(&mut store, &run_id, &Redaction::none(), rename).unwrap();
    store.close().unwrap();

    let structured: Value =
        serde_json::from_str(&fs::read_to_string(&paths.json).unwrap()).unwrap();
    let text = fs::read_to_string(&paths.text).unwrap();
    let fenced = text
        .split_once("```json\n")
        .unwrap()
        .1
        .rsplit_once("\n```")
        .unwrap()
        .0;
    assert_eq!(structured, working);
    assert_eq!(serde_json::from_str::<Value>(fenced).unwrap(), working);

    fs::write(&paths.json, r#"{"state":{"goal":"手动篡改"}}"#).unwrap();
    let mut store = Store::new(home).unwrap();
    let (restored, _) = prepare_memory(&mut store, "next", Some(&run_id), None, NOW).unwrap();
    assert!(!json_text(&restored).unwrap().contains("手动篡改"));
    export_memory_with(&mut store, &run_id, &Redaction::none(), rename).unwrap();
    let rebuilt: Value = serde_json::from_str(&fs::read_to_string(&paths.json).unwrap()).unwrap();
    assert_eq!(rebuilt, working);
    store.close().unwrap();
}

// 14. test_export_rejects_path_ids_and_old_record
#[test]
fn test_export_rejects_path_ids_and_old_record() {
    let temp = TempDir::new("export-reject");
    let home = temp.path();
    let mut store = Store::new(home).unwrap();
    let long_id = "a".repeat(101);
    for bad in [
        "../escape",
        "a/b",
        "a\\b",
        ".",
        "",
        long_id.as_str(),
        "中文",
        " run",
    ] {
        let error = export_memory_with(&mut store, bad, &Redaction::none(), rename).unwrap_err();
        assert_eq!(error.class_name(), "ValueError", "{bad:?}");
        assert_eq!(error.message(), "无效的运行 ID", "{bad:?}");
    }
    let run_id = store.create_run("旧记录", "research").unwrap();
    store
        .finish_run(run_id.as_str(), json!({"report": "历史回答"}), "completed")
        .unwrap();
    let error = export_memory_with(&mut store, &run_id, &Redaction::none(), rename).unwrap_err();
    assert_eq!(error.class_name(), "ValueError");
    assert_eq!(error.message(), "这条旧记录没有会话状态");
    store.close().unwrap();
}

// 15. test_exports_preserve_canonical_warnings_and_turn_metadata
#[test]
fn test_exports_preserve_canonical_warnings_and_turn_metadata() {
    let temp = TempDir::new("export-warnings");
    let home = temp.path();
    let mut store = store_with_ids(home, vec!["run-15"]);
    let run_id = store.create_run("问题", "research").unwrap();
    let mut working = finalize_memory(
        &empty_memory(&run_id, None, NOW),
        &run_id,
        "问题",
        "回答",
        "completed",
        NOW,
    )
    .unwrap();
    working["warnings"] = json!((0..25)
        .map(|index| format!("运行警告{index}"))
        .collect::<Vec<_>>());
    working["recent_turns"][0]["truncated"] = json!(false);
    store
        .finish_run(
            run_id.as_str(),
            json!({"working_memory": working}),
            "completed",
        )
        .unwrap();
    let paths = export_memory_with(&mut store, &run_id, &Redaction::none(), rename).unwrap();
    let structured: Value =
        serde_json::from_str(&fs::read_to_string(&paths.json).unwrap()).unwrap();
    let text = fs::read_to_string(&paths.text).unwrap();
    let fenced = text
        .split_once("```json\n")
        .unwrap()
        .1
        .rsplit_once("\n```")
        .unwrap()
        .0;
    assert_eq!(structured, working);
    assert_eq!(serde_json::from_str::<Value>(fenced).unwrap(), working);
    let row = store.get_run(run_id.as_str()).unwrap();
    assert_eq!(row["result"]["working_memory"], working);
    store.close().unwrap();
}

// 16. test_failed_export_is_retryable_and_cleans_temporary_files
#[test]
fn test_failed_export_is_retryable_and_cleans_temporary_files() {
    let temp = TempDir::new("export-retry");
    let home = temp.path();
    let mut store = store_with_ids(home, vec!["run-16"]);
    let run_id = store.create_run("问题", "research").unwrap();
    let working = empty_memory(&run_id, None, NOW);
    store
        .finish_run(
            run_id.as_str(),
            json!({"working_memory": working}),
            "completed",
        )
        .unwrap();
    let calls = std::cell::Cell::new(0u32);
    let error = export_memory_with(&mut store, &run_id, &Redaction::none(), |from, to| {
        calls.set(calls.get() + 1);
        if calls.get() == 2 {
            Err(io::Error::other("synthetic write failure"))
        } else {
            fs::rename(from, to)
        }
    })
    .unwrap_err();
    assert_eq!(error.class_name(), "OSError");
    assert_eq!(error.message(), "synthetic write failure");
    let leftovers: Vec<_> = fs::read_dir(home.join("memory"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "temporary files must be cleaned up");
    let row = store.get_run(run_id.as_str()).unwrap();
    assert_eq!(row["result"]["working_memory"], working);
    let paths = export_memory_with(&mut store, &run_id, &Redaction::none(), rename).unwrap();
    assert!(Path::new(&paths.text).is_file());
    store.close().unwrap();
}

// 17. test_export_redacts_current_key
#[test]
fn test_export_redacts_current_key() {
    let temp = TempDir::new("export-redact");
    let home = temp.path();
    let mut store = store_with_ids(home, vec!["run-17"]);
    let run_id = store.create_run("问题", "research").unwrap();
    let mut working = empty_memory(&run_id, None, NOW);
    working["state"]["goal"] = json!("test-secret-value");
    store
        .finish_run(
            run_id.as_str(),
            json!({"working_memory": working}),
            "completed",
        )
        .unwrap();
    let paths = export_memory_with(
        &mut store,
        &run_id,
        &Redaction::new(["test-secret-value"]),
        rename,
    )
    .unwrap();
    for path in [&paths.json, &paths.text] {
        let text = fs::read_to_string(path).unwrap();
        assert!(!text.contains("test-secret-value"), "{path}");
        assert!(text.contains("[REDACTED]"), "{path}");
    }
    store.close().unwrap();
}

// Real-store lineage: parent snapshot wins over the child's `previous`, and a chain without a
// snapshot recovers parent rows oldest-first and keeps the snapshot's session id.
#[test]
fn test_real_store_parent_snapshot_and_chain() {
    let temp = TempDir::new("store-lineage");
    let home = temp.path();
    let mut store = store_with_ids(home, vec!["root", "child"]);
    let root_id = store.create_run("第一问", "research").unwrap();
    let original = finalize_memory(
        &empty_memory(&root_id, None, NOW),
        &root_id,
        "第一问",
        "第一答",
        "completed",
        NOW,
    )
    .unwrap();
    store
        .finish_run(
            root_id.as_str(),
            json!({"working_memory": original, "report": "第一答"}),
            "completed",
        )
        .unwrap();
    let child_id = store.create_run("第二问", "research").unwrap();
    store
        .finish_run(
            child_id.as_str(),
            json!({"report": "第二答", "parent_run_id": root_id}),
            "completed",
        )
        .unwrap();

    let (working, overflow) =
        prepare_memory(&mut store, "child", Some(&root_id), None, NOW).unwrap();
    assert_eq!(working["session_id"], json!(root_id));
    assert_eq!(working["parent_run_id"], json!(root_id));
    assert_eq!(working["recent_turns"].as_array().unwrap().len(), 1);
    assert!(overflow.is_empty());

    let (chained, overflow) =
        prepare_memory(&mut store, "grandchild", Some(&child_id), None, NOW).unwrap();
    assert_eq!(chained["session_id"], json!(root_id));
    let run_ids: Vec<&str> = chained["recent_turns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|turn| turn["run_id"].as_str().unwrap())
        .collect();
    assert_eq!(run_ids, vec![root_id.as_str(), child_id.as_str()]);
    assert!(overflow.is_empty());
    assert!(chained["state"]["decisions"].is_array());
    store.close().unwrap();
}

// Edge probes used by the fixture/differential set, kept here as direct API checks.
#[test]
fn test_helpers_and_render_match_probe() {
    let mut memory = empty_memory("run-1", None, NOW);
    memory["summary"] = json!({"text": "摘要😀\n第二行", "method": "model", "compacted_turns": 2});
    memory["state"] = json!({
        "goal": "目标", "constraints": ["a", "b"], "decisions": [], "completed": ["完成"],
        "open_questions": [], "next_steps": ["下一步"]
    });
    let rendered = render_memory(&memory).unwrap();
    assert!(
        rendered.starts_with("# 会话记忆\n\n这是会话线索与可修订状态；长期记忆仍须单独批准。\n\n")
    );
    assert!(rendered.contains("- 目标：目标\n- 约束：a；b\n- 已作决策：\n- 已完成事项：完成\n"));
    assert!(rendered.ends_with("}\n```\n"));
    let error = export_memory_with(
        &mut Records::new(vec![]),
        "bad/id",
        &Redaction::none(),
        rename,
    )
    .unwrap_err();
    assert_eq!(error.message(), "无效的运行 ID");
}

#[test]
fn test_atomic_write_injection_and_store_trait_shapes() {
    let temp = TempDir::new("atomic-unit");
    let target = temp.path().join("out.txt");
    atomic_write_with(&target, "a\nb", rename).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "a\nb");
    let error = atomic_write_with(&target, "c", |_from: &Path, _to: &Path| {
        Err(io::Error::other("forced"))
    })
    .unwrap_err();
    assert_eq!(error.message(), "forced");
    assert_eq!(fs::read_to_string(&target).unwrap(), "a\nb");
    // `ExportStore` is also implemented for `&mut S`.
    let home = temp.path();
    let mut store = store_with_ids(&home.join("db"), vec!["r"]);
    fn takes_export_store<S: ExportStore>(store: &S) -> PathBuf {
        store.home().to_path_buf()
    }
    assert_eq!(takes_export_store(&store), home.join("db").as_path());
    store.close().unwrap();
}
