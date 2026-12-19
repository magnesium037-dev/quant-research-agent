//! Rust mirror of `tests/test_store.py` plus the storage expectations from
//! `tests/test_memory.py`, `tests/test_agent.py` and `tests/test_cli.py`, and the edge
//! cases probed against the original before porting.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::Connection;
use serde_json::{json, Value};
use store::{Store, StoreError};

static NEXT_HOME: AtomicU64 = AtomicU64::new(0);

struct TempHome(PathBuf);

impl TempHome {
    fn new(label: &str) -> Self {
        let id = NEXT_HOME.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("store-test-{}-{}-{label}", std::process::id(), id));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp home");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn snap(value: &Value) -> String {
    store::pyjson::canonical(value).expect("canonical")
}

fn expect_error<T>(result: Result<T, StoreError>, class: &str, message: &str) {
    let error = result.err().expect("expected an error");
    assert_eq!(error.class, class, "{message}");
    assert_eq!(error.message, message);
}

/// `tests/test_store.py::test_memory_approval_restart_edit_delete`.
#[test]
fn memory_approval_restart_edit_delete() {
    let home = TempHome::new("memory-lifecycle");
    let mut store = Store::new(home.path()).unwrap();
    let pending = store
        .memory_add("低换手", "agent:run", true, "preference")
        .unwrap();
    assert_eq!(store.memory_list("approved").unwrap(), json!([]));
    let id = pending["id"].clone();
    let approved = store.memory_approve(id.clone()).unwrap();
    assert_eq!(approved["category"], json!("preference"));
    assert_eq!(approved, store.memory_approve(id.clone()).unwrap());
    assert_eq!(
        store
            .memory_list("approved")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    store.close().unwrap();
    let mut store = Store::new(home.path()).unwrap();
    assert_eq!(
        store.memory_list("approved").unwrap()[0]["source"],
        json!("agent:run")
    );
    let edited = store.memory_edit(id.clone(), "控制回撤").unwrap();
    assert_eq!(edited["created_at"], pending["created_at"]);
    assert_eq!(edited["text"], json!("控制回撤"));
    assert_eq!(
        store.memory_delete(id.clone()).unwrap()["deleted"],
        json!(true)
    );
    assert_eq!(store.memory_delete(id).unwrap()["deleted"], json!(false));
    let error = store
        .memory_add("错误分类", "user", false, "unknown")
        .unwrap_err();
    assert_eq!(error.class, "ValueError");
    assert_eq!(error.message, "无效记忆分类");
}

/// `tests/test_store.py::test_existing_memory_table_gets_category`.
#[test]
fn existing_memory_table_gets_category() {
    let home = TempHome::new("legacy-migration");
    let legacy = home.path().join("legacy");
    std::fs::create_dir_all(&legacy).unwrap();
    let connection = Connection::open(legacy.join("research.db")).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE memories (
            id TEXT PRIMARY KEY, text TEXT NOT NULL, source TEXT NOT NULL,
            status TEXT NOT NULL CHECK(status IN ('approved','pending','rejected')),
            created_at TEXT NOT NULL, updated_at TEXT NOT NULL)",
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO memories VALUES ('old','旧记忆','user','approved','now','now')",
            [],
        )
        .unwrap();
    drop(connection);
    let mut migrated = Store::new(&legacy).unwrap();
    let rows = migrated.memory_list("approved").unwrap();
    assert_eq!(rows[0]["category"], json!("general"));
    // `dict(row)` keeps the actual (migrated) column order: category comes last.
    let keys: Vec<&String> = rows[0].as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "id",
            "text",
            "source",
            "status",
            "created_at",
            "updated_at",
            "category"
        ]
    );
}

/// `tests/test_store.py::test_rejected_cannot_be_approved_and_edits_do_not_change_status`.
#[test]
fn rejected_cannot_be_approved_and_edits_do_not_change_status() {
    let home = TempHome::new("rejected-flow");
    let mut store = Store::new(home.path()).unwrap();
    let memory = store.memory_add("想法", "user", true, "general").unwrap();
    let id = memory["id"].clone();
    let rejected = store.memory_reject(id.clone()).unwrap();
    assert_eq!(store.memory_reject(id.clone()).unwrap(), rejected);
    let error = store.memory_approve(id.clone()).unwrap_err();
    assert_eq!(error, StoreError::value("仅待确认记忆可以批准或拒绝"));
    store.memory_edit(id.clone(), "新想法").unwrap();
    assert_eq!(store.memory_list("approved").unwrap(), json!([]));
    assert_eq!(
        store.memory_list("rejected").unwrap()[0]["text"],
        json!("新想法")
    );
    assert_eq!(
        store.memory_list("rejected").unwrap()[0]["status"],
        json!("rejected")
    );
}

/// `tests/test_store.py::test_approval_failure_rolls_back`.
#[test]
fn approval_failure_rolls_back() {
    let home = TempHome::new("rollback");
    let mut store = Store::new(home.path()).unwrap();
    let original = store.memory_add("保留", "user", true, "general").unwrap();
    store
        .connection()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER fail_approval AFTER UPDATE ON memories
             WHEN NEW.status='approved' BEGIN SELECT RAISE(ABORT, 'simulated disk failure'); END;",
        )
        .unwrap();
    let error = store.memory_approve(original["id"].clone()).unwrap_err();
    assert_eq!(error.class, "sqlite3.IntegrityError");
    assert_eq!(error.message, "simulated disk failure");
    assert_eq!(store.memory_list("pending").unwrap(), json!([original]));
    assert_eq!(store.memory_list("approved").unwrap(), json!([]));
}

/// `tests/test_store.py::test_durable_run_events_snapshot_and_invalid_write`.
#[test]
fn durable_run_events_snapshot_and_invalid_write() {
    let home = TempHome::new("runs");
    let mut store = Store::new(home.path()).unwrap();
    let run = store.create_run("问题", "research").unwrap();
    store
        .event(run.clone(), "tool", json!({"items": ["公开证据"]}))
        .unwrap();
    let snapshot = store.save_snapshot(json!({"b": 2, "a": [1]})).unwrap();
    assert_eq!(
        snapshot,
        store.save_snapshot(json!({"a": [1], "b": 2})).unwrap()
    );
    assert_ne!(
        snapshot,
        store.save_snapshot(json!({"a": [2], "b": 2})).unwrap()
    );
    store
        .finish_run(run.clone(), json!({"report": "报告"}), "partial")
        .unwrap();
    let error = store
        .finish_run(run.clone(), json!({"x": 1}), "bad")
        .unwrap_err();
    assert_eq!(error, StoreError::value("无效运行状态"));
    store.close().unwrap();
    let mut store = Store::new(home.path()).unwrap();
    let record = store.get_run(run.clone()).unwrap();
    assert_eq!(record["result"], json!({"report": "报告"}));
    assert_eq!(record["status"], json!("partial"));
    assert_eq!(
        record["events"][0]["payload"],
        json!({"items": ["公开证据"]})
    );
    assert_eq!(
        store.get_snapshot(snapshot.clone()).unwrap(),
        json!({"a": [1], "b": 2})
    );
    assert_eq!(store.list_runs().unwrap()[0]["id"], json!(run));
    let keys: Vec<&String> = record.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "id",
            "question",
            "kind",
            "status",
            "created_at",
            "updated_at",
            "result",
            "events",
            "experiments"
        ]
    );
    let error = store.get_snapshot("0".repeat(64)).unwrap_err();
    assert_eq!(error, StoreError::value("快照不存在"));
    let error = store.get_run("missing").unwrap_err();
    assert_eq!(error, StoreError::value("运行不存在"));
}

/// `tests/test_store.py::test_overlap_is_global_independent_of_pool_params_and_snapshot`.
#[test]
fn overlap_is_global_independent_of_pool_params_and_snapshot() {
    let home = TempHome::new("overlap");
    let mut store = Store::new(home.path()).unwrap();
    let run = store.create_run("实验", "research").unwrap();
    let snapshot = store.save_snapshot(json!({"prices": [1, 2]})).unwrap();
    let result =
        json!({"status": "completed", "holdout_start": "2024-01-01", "holdout_end": "2024-03-31"});
    let first = store
        .record_experiment(
            run.clone(),
            json!({"lookback": 20}),
            snapshot.clone(),
            result.clone(),
        )
        .unwrap();
    assert_eq!(first["holdout_previously_viewed"], json!(false));
    // The original round-trips `result`; the caller's dict is not mutated.
    assert!(result.get("holdout_previously_viewed").is_none());
    let run2 = store.create_run("另一池", "research").unwrap();
    let snapshot2 = store.save_snapshot(json!({"prices": [3, 4]})).unwrap();
    let overlap = json!({
        "status": "completed",
        "holdout_start": "2024-03-31",
        "holdout_end": "2024-06-30"
    });
    let repeated = store
        .record_experiment(run2.clone(), json!({"lookback": 120}), snapshot2, overlap)
        .unwrap();
    assert_eq!(repeated["holdout_previously_viewed"], json!(true));
    assert_eq!(repeated["result"]["holdout_previously_viewed"], json!(true));
    let fresh =
        json!({"status": "completed", "holdout_start": "2024-07-01", "holdout_end": "2024-08-31"});
    let fresh_row = store
        .record_experiment(run2.clone(), json!({}), snapshot, fresh)
        .unwrap();
    assert_eq!(fresh_row["holdout_previously_viewed"], json!(false));
    assert_eq!(
        store.get_run(run2).unwrap()["experiments"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

/// `tests/test_store.py::test_failed_attempts_retained_without_marking_holdout_or_memory`.
#[test]
fn failed_attempts_retained_without_marking_holdout_or_memory() {
    let home = TempHome::new("failed-attempt");
    let mut store = Store::new(home.path()).unwrap();
    let run = store.create_run("失败尝试", "research").unwrap();
    let failed = json!({
        "status": "failed",
        "error": "缺少交易日",
        "holdout_start": "2024-01-01",
        "holdout_end": "2024-02-01"
    });
    let record = store
        .record_experiment(run.clone(), json!({}), Value::Null, failed.clone())
        .unwrap();
    assert_eq!(record["snapshot_id"], Value::Null);
    assert_eq!(record["holdout_start"], Value::Null);
    assert_eq!(record["holdout_end"], Value::Null);
    assert_eq!(record["holdout_previously_viewed"], json!(false));
    let snapshot = store.save_snapshot(json!({})).unwrap();
    let success = json!({
        "status": "completed",
        "holdout_start": "2024-01-01",
        "holdout_end": "2024-02-01"
    });
    let completed = store
        .record_experiment(run.clone(), json!({}), snapshot.clone(), success.clone())
        .unwrap();
    assert_eq!(completed["holdout_previously_viewed"], json!(false));
    assert_eq!(
        store.get_run(run.clone()).unwrap()["experiments"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(store.memory_list("approved").unwrap(), json!([]));
    let error = store
        .record_experiment(run.clone(), json!({}), "missing", success)
        .unwrap_err();
    assert_eq!(error.class, "sqlite3.IntegrityError");
    assert_eq!(error.message, "FOREIGN KEY constraint failed");
    assert_eq!(
        store.get_run(run).unwrap()["experiments"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

/// `tests/test_store.py::test_channel_pairing_approval_and_session_are_durable`.
#[test]
fn channel_pairing_approval_and_session_are_durable() {
    let home = TempHome::new("channel");
    let mut store = Store::new(home.path()).unwrap();
    let (request, created) = store
        .pairing_request(
            "feishu", "app", "chat", "p2p", "user", "Alice", "ABCD2345", 3600,
        )
        .unwrap();
    assert!(created);
    assert_eq!(
        store.pairing_list("pending").unwrap()[0]["code"],
        json!("ABCD2345")
    );
    let id = request["id"].clone();
    let approved = store.pairing_decide(id.clone(), "approved").unwrap();
    assert_eq!(approved["status"], json!("approved"));
    assert_eq!(
        store.channel_binding("feishu", "app", "chat").unwrap()["subject_id"],
        json!("user")
    );
    store
        .channel_session_set("feishu", "app", "chat", "run-1")
        .unwrap();
    assert_eq!(
        store.channel_session("feishu", "app", "chat").unwrap()["last_run_id"],
        json!("run-1")
    );
    store.close().unwrap();
    let mut store = Store::new(home.path()).unwrap();
    assert_eq!(
        store.channel_unbind("feishu", "app", "chat").unwrap(),
        json!(true)
    );
    assert_eq!(
        store.channel_binding("feishu", "app", "chat").unwrap(),
        Value::Null
    );
    assert_eq!(
        store.channel_unbind("feishu", "app", "chat").unwrap(),
        json!(false)
    );
}

/// `tests/test_memory.py` / `tests/test_cli.py`: runs, results and snapshots used by the
/// memory export and plan persistence paths.
#[test]
fn memory_and_cli_run_expectations() {
    let home = TempHome::new("memory-cli");
    let mut store = Store::new(home.path()).unwrap();
    let run_id = store.create_run("问题", "research").unwrap();
    let working = json!({
        "version": 1,
        "run_id": run_id,
        "state": {"goal": "问题", "constraints": [], "decisions": [], "next_steps": []},
        "warnings": ["运行警告0", "运行警告1"],
        "recent_turns": [{"question": "问题", "answer": "回答", "status": "completed"}]
    });
    store
        .finish_run(
            run_id.clone(),
            json!({"working_memory": working, "report": "回答"}),
            "completed",
        )
        .unwrap();
    let record = store.get_run(run_id.clone()).unwrap();
    assert_eq!(record["result"]["working_memory"], working);
    // JSON stored in SQLite is canonical Python JSON (sorted keys, compact).
    let stored: String = store
        .connection()
        .unwrap()
        .query_row("SELECT result FROM runs WHERE id=?", [&run_id], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(stored, snap(&record["result"]));
    // Plan persistence: snapshot round-trip and nested result.
    let snapshot = store.save_snapshot(json!({"prices": [1, 2]})).unwrap();
    assert_eq!(
        store.get_snapshot(snapshot.clone()).unwrap(),
        json!({"prices": [1, 2]})
    );
    store
        .finish_run(
            run_id.clone(),
            json!({"action_plans": [{"snapshot_id": snapshot}], "review": {"status": "success"}}),
            "completed",
        )
        .unwrap();
    let record = store.get_run(run_id).unwrap();
    assert_eq!(
        record["result"]["action_plans"][0]["snapshot_id"],
        json!(snapshot)
    );
    assert_eq!(store.list_runs().unwrap()[0]["status"], json!("completed"));
}

#[test]
fn snapshot_ids_and_hash_check_match_python() {
    let home = TempHome::new("snapshot-hash");
    let mut store = Store::new(home.path()).unwrap();
    // Golden ids from the original Python run (CPython json.dumps + sha256).
    let cases = [
        (
            json!({"b": 2, "a": [1], "f": 1.0, "g": 1e-7, "h": -0.0, "s": "中文", "big": 1e16}),
            "5efd4be660ff8a82632cad72e9ea2864db7988c1258536a36a2af93da54947f9",
        ),
        (
            json!("abc"),
            "6cc43f858fbb763301637b5af970e2a46b46f461f27e5a0f41e009c59b827b25",
        ),
        (
            Value::Null,
            "74234e98afe7498fb5daf1f36ac2d78acc339464f950703b8c019892f982b90b",
        ),
        (
            json!({"a": [1], "b": 2}),
            "ef251833a4268e6926e8f6e65cc6a85ceab63494ebfbf8995f7ddf66e75355e5",
        ),
    ];
    for (payload, expected) in cases {
        let id = store.save_snapshot(payload.clone()).unwrap();
        assert_eq!(id, expected);
        assert_eq!(store.get_snapshot(id.clone()).unwrap(), payload);
        // Repeated content is idempotent (INSERT OR IGNORE).
        assert_eq!(store.save_snapshot(payload).unwrap(), expected);
    }
    // Tampered payload fails the stored hash check.
    let target = "ef251833a4268e6926e8f6e65cc6a85ceab63494ebfbf8995f7ddf66e75355e5";
    store
        .connection()
        .unwrap()
        .execute(
            "UPDATE snapshots SET payload=? WHERE id=?",
            rusqlite::params![r#"{"a":[9],"b":2}"#, target],
        )
        .unwrap();
    let error = store.get_snapshot(target).unwrap_err();
    assert_eq!(error, StoreError::value("快照哈希校验失败"));
}

/// Error classes and wording probed against the original (including sqlite3 binding
/// errors, which name the 1-based parameter index and the Python type name).
#[test]
fn error_texts_match_the_original() {
    let home = TempHome::new("errors");
    let mut store = Store::new(home.path()).unwrap();
    expect_error(
        store.memory_add("  ", "user", false, "general"),
        "ValueError",
        "文本须为 1–12000 字符",
    );
    expect_error(
        store.memory_add("x", "user", 1, "general"),
        "ValueError",
        "pending 必须为布尔值",
    );
    expect_error(
        store.memory_add(5, "user", false, "general"),
        "ValueError",
        "文本须为 1–12000 字符",
    );
    expect_error(
        store.memory_add("x", "user", false, json!([])),
        "ValueError",
        "无效记忆分类",
    );
    expect_error(store.memory_list("bogus"), "ValueError", "无效记忆状态");
    expect_error(
        store.memory_edit("missing", "x"),
        "ValueError",
        "记忆不存在",
    );
    expect_error(
        store.memory_edit(json!([]), "x"),
        "sqlite3.ProgrammingError",
        "Error binding parameter 3: type 'list' is not supported",
    );
    expect_error(
        store.memory_edit(json!({}), "x"),
        "sqlite3.ProgrammingError",
        "Error binding parameter 3: type 'dict' is not supported",
    );
    expect_error(
        store.memory_edit(Value::Null, "x"),
        "ValueError",
        "记忆不存在",
    );
    expect_error(
        store.event("missing", "k", json!({})),
        "sqlite3.IntegrityError",
        "FOREIGN KEY constraint failed",
    );
    expect_error(
        store.event(json!([]), "k", json!({})),
        "sqlite3.ProgrammingError",
        "Error binding parameter 1: type 'list' is not supported",
    );
    expect_error(
        store.finish_run(json!([]), json!({}), "completed"),
        "sqlite3.ProgrammingError",
        "Error binding parameter 4: type 'list' is not supported",
    );
    expect_error(
        store.finish_run("missing", json!({}), "completed"),
        "ValueError",
        "运行不存在",
    );
    expect_error(
        store.finish_run("missing", json!({}), "bad"),
        "ValueError",
        "无效运行状态",
    );
    expect_error(store.get_run("missing"), "ValueError", "运行不存在");
    expect_error(
        store.get_snapshot("0".repeat(64)),
        "ValueError",
        "快照不存在",
    );
    expect_error(
        store.get_snapshot(json!([])),
        "sqlite3.ProgrammingError",
        "Error binding parameter 1: type 'list' is not supported",
    );
    expect_error(store.memory_approve("missing"), "ValueError", "记忆不存在");
    expect_error(
        store.pairing_decide("missing", "approved"),
        "ValueError",
        "配对请求不存在",
    );
    expect_error(
        store.pairing_decide("x", "pending"),
        "ValueError",
        "无效配对决定",
    );
    expect_error(store.pairing_list("x"), "ValueError", "无效配对状态");
    expect_error(
        store.pairing_request(
            "feishu",
            "app",
            json!([]),
            "p2p",
            "user",
            "Alice",
            "C",
            3600,
        ),
        "sqlite3.ProgrammingError",
        "Error binding parameter 3: type 'list' is not supported",
    );
    expect_error(
        store.channel_session_set("feishu", "app", "chat", json!([])),
        "sqlite3.ProgrammingError",
        "Error binding parameter 4: type 'list' is not supported",
    );
}

#[test]
fn record_experiment_matches_python_validation() {
    let home = TempHome::new("experiment-validation");
    let mut store = Store::new(home.path()).unwrap();
    let run = store.create_run("实验", "research").unwrap();
    let snapshot = store.save_snapshot(json!({"prices": [1, 2]})).unwrap();
    expect_error(
        store.record_experiment(
            run.clone(),
            json!({}),
            Value::Null,
            json!({"status": "bad"}),
        ),
        "ValueError",
        "实验状态须为 completed 或 failed",
    );
    expect_error(
        store.record_experiment(run.clone(), json!({}), Value::Null, json!([])),
        "AttributeError",
        "'list' object has no attribute 'get'",
    );
    expect_error(
        store.record_experiment(run.clone(), json!({}), Value::Null, json!(5)),
        "AttributeError",
        "'int' object has no attribute 'get'",
    );
    expect_error(
        store.record_experiment(run.clone(), json!({}), Value::Null, Value::Null),
        "AttributeError",
        "'NoneType' object has no attribute 'get'",
    );
    expect_error(
        store.record_experiment(
            run.clone(),
            json!({}),
            Value::Null,
            json!({"status": "completed", "holdout_end": "2024-01-01"}),
        ),
        "KeyError",
        "'holdout_start'",
    );
    expect_error(
        store.record_experiment(
            run.clone(),
            json!({}),
            Value::Null,
            json!({"status": "completed", "holdout_start": "bad", "holdout_end": "2024-01-01"}),
        ),
        "ValueError",
        "Invalid isoformat string: 'bad'",
    );
    expect_error(
        store.record_experiment(
            run.clone(),
            json!({}),
            Value::Null,
            json!({"status": "completed", "holdout_start": "2024-02-30", "holdout_end": "2024-01-01"}),
        ),
        "ValueError",
        "day is out of range for month",
    );
    expect_error(
        store.record_experiment(
            run.clone(),
            json!({}),
            Value::Null,
            json!({"status": "completed", "holdout_start": 20240101, "holdout_end": "2024-01-02"}),
        ),
        "TypeError",
        "fromisoformat: argument must be str",
    );
    expect_error(
        store.record_experiment(
            run.clone(),
            json!({}),
            Value::Null,
            json!({"status": "completed", "holdout_start": "2024-02-01", "holdout_end": "2024-01-02"}),
        ),
        "ValueError",
        "成功实验需要快照和有效留出区间",
    );
    expect_error(
        store.record_experiment(
            run.clone(),
            json!({}),
            Value::Null,
            json!({"status": "completed", "holdout_start": "2024-01-01", "holdout_end": "2024-01-02"}),
        ),
        "ValueError",
        "成功实验需要快照和有效留出区间",
    );
    expect_error(
        store.record_experiment(run.clone(), json!({}), "", json!({"status": "completed", "holdout_start": "2024-01-01", "holdout_end": "2024-01-02"})),
        "ValueError",
        "成功实验需要快照和有效留出区间",
    );
    expect_error(
        store.record_experiment(run.clone(), json!({}), json!(true), json!({"status": "completed", "holdout_start": "2024-01-01", "holdout_end": "2024-01-02"})),
        "sqlite3.IntegrityError",
        "FOREIGN KEY constraint failed",
    );
    expect_error(
        store.record_experiment(
            json!([]),
            json!({}),
            Value::Null,
            json!({"status": "failed"}),
        ),
        "sqlite3.ProgrammingError",
        "Error binding parameter 2: type 'list' is not supported",
    );
    // ISO week dates and basic dates normalize via `date.fromisoformat(...).isoformat()`.
    let week = store
        .record_experiment(
            run.clone(),
            json!({}),
            snapshot.clone(),
            json!({"status": "completed", "holdout_start": "2024-W01-1", "holdout_end": "2024-W01-7"}),
        )
        .unwrap();
    assert_eq!(week["holdout_start"], json!("2024-01-01"));
    assert_eq!(week["holdout_end"], json!("2024-01-07"));
    let basic = store
        .record_experiment(
            run.clone(),
            json!({}),
            snapshot.clone(),
            json!({"status": "completed", "holdout_start": "20240701", "holdout_end": "20240801"}),
        )
        .unwrap();
    assert_eq!(basic["holdout_start"], json!("2024-07-01"));
    assert_eq!(basic["holdout_end"], json!("2024-08-01"));
    assert_eq!(basic["holdout_previously_viewed"], json!(false));
    let overlapping = store
        .record_experiment(
            run.clone(),
            json!({}),
            snapshot,
            json!({"status": "completed", "holdout_start": "2024-06-15", "holdout_end": "2024-07-15"}),
        )
        .unwrap();
    assert_eq!(overlapping["holdout_previously_viewed"], json!(true));
    assert_eq!(
        overlapping["result"]["holdout_previously_viewed"],
        json!(true)
    );
    assert_eq!(
        store.get_run(run).unwrap()["experiments"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn closed_store_and_pragmas_match_python() {
    let home = TempHome::new("closed");
    let mut store = Store::new(home.path()).unwrap();
    let connection = store.connection().unwrap();
    assert_eq!(
        connection
            .query_row("PRAGMA foreign_keys", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        connection
            .query_row("PRAGMA busy_timeout", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        15000
    );
    assert_eq!(
        connection
            .query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "delete"
    );
    store.close().unwrap();
    store.close().unwrap(); // `sqlite3.Connection.close()` is idempotent.
    let error = store.memory_list("approved").unwrap_err();
    assert_eq!(error.class, "sqlite3.ProgrammingError");
    assert_eq!(error.message, "Cannot operate on a closed database.");
    assert_eq!(store.connection().unwrap_err(), error);
}

#[test]
fn memory_rows_keep_fresh_table_key_order_and_timestamps_format() {
    let home = TempHome::new("row-order");
    let mut store = Store::new(home.path()).unwrap();
    let row = store.memory_add("x", "user", false, "general").unwrap();
    let keys: Vec<&String> = row.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "id",
            "text",
            "source",
            "category",
            "status",
            "created_at",
            "updated_at"
        ]
    );
    let created = row["created_at"].as_str().unwrap();
    assert!(created.ends_with("+00:00"), "{created}");
    assert_eq!(row["created_at"], row["updated_at"]);
    let id = row["id"].clone();
    let edited = store.memory_edit(id, "y").unwrap();
    assert_eq!(edited["created_at"], row["created_at"]);
    assert_eq!(edited["text"], json!("y"));
    // Fast lengths in characters (not bytes) and whitespace-only rejection.
    assert!(store
        .memory_add("长".repeat(12000), "user", false, "general")
        .is_ok());
    assert!(store
        .memory_add("长".repeat(12001), "user", false, "general")
        .is_err());
    assert!(store.memory_add(" \t\n", "user", false, "general").is_err());
    assert_eq!(
        store.memory_add("  x  ", "user", false, "general").unwrap()["text"],
        json!("  x  ")
    );
    assert!(store
        .memory_add("长".repeat(12000), " ", false, "general")
        .is_err());
}
