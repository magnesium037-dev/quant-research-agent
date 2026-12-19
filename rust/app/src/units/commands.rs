//! Store-backed CLI commands: `runs list/show`, `memory list/pending/state`.
//!
//! Parsing is deliberately exact: only the argument shapes the original parser accepts
//! and that this module mirrors are claimed, and every other argv returns `None` so
//! `main.rs` falls back to the original. Behavior, JSON and error text follow
//! `src/qagent/cli.py` and `src/qagent/store.py`; storage itself comes from `rust/store`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use store::pyvalue::{py_type_name, truthy};
use store::{Store, StoreError};

use super::home::{UserEnv, home_from};
use super::output::clean_text;

/// The original's default for `memory state` when a run has no `working_memory`.
pub const MEMORY_STATE_FALLBACK: &str = "这条旧记录没有会话状态；恢复会话并继续提问后会建立。";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    RunsList,
    RunsShow(String),
    MemoryList,
    MemoryPending,
    MemoryState(String),
}

/// Parses one recorded command shape; `None` means "not claimed, run the original".
pub fn parse(command: &str, args: &[OsString]) -> Option<Request> {
    let words = args
        .iter()
        .map(|arg| arg.to_str())
        .collect::<Option<Vec<_>>>()?;
    let words = words.as_slice();
    match (command, words) {
        ("runs", ["list"]) => Some(Request::RunsList),
        ("runs", ["show", id]) if positional(id) => Some(Request::RunsShow((*id).to_string())),
        ("memory", ["list"]) => Some(Request::MemoryList),
        ("memory", ["pending"]) => Some(Request::MemoryPending),
        ("memory", ["state", id]) if positional(id) => {
            Some(Request::MemoryState((*id).to_string()))
        }
        _ => None,
    }
}

/// Python's `argparse` treats a lone `-` as a positional value; any other leading dash is
/// option-like, so leave it (and `--` forms) to the original parser.
fn positional(word: &&str) -> bool {
    *word == "-" || !word.starts_with('-')
}

/// `QAGENT_HOME` (default `~/.qagent`) resolved exactly like the original; `Ok(None)` means
/// the path cannot be represented here and the caller should fall back.
pub fn store_home() -> Result<Option<PathBuf>, StoreError> {
    let env = UserEnv::from_process();
    let cwd =
        std::env::current_dir().map_err(|error| StoreError::new("OSError", error.to_string()))?;
    home_from(&env, &cwd)
}

/// Runs one claimed request against `home` and returns the value `output()` would print.
pub fn execute(request: Request, home: &Path) -> Result<Value, StoreError> {
    let mut store = Store::new(home)?;
    match request {
        Request::RunsList => store.list_runs(),
        Request::RunsShow(id) => store.get_run(id),
        Request::MemoryList => store.memory_list("approved"),
        Request::MemoryPending => store.memory_list("pending"),
        Request::MemoryState(id) => memory_state(&mut store, &id),
    }
}

/// `(store.get_run(id).get("result") or {}).get("working_memory", default)`.
fn memory_state(store: &mut Store, run_id: &str) -> Result<Value, StoreError> {
    let run = store.get_run(run_id)?;
    let stored = run.get("result").cloned().unwrap_or(Value::Null);
    let base = if truthy(&stored) {
        stored
    } else {
        Value::Object(Map::new())
    };
    let Value::Object(result) = &base else {
        return Err(StoreError::new(
            "AttributeError",
            format!("'{}' object has no attribute 'get'", py_type_name(&base)),
        ));
    };
    Ok(result
        .get("working_memory")
        .cloned()
        .unwrap_or_else(|| Value::String(MEMORY_STATE_FALLBACK.to_string())))
}

/// The two credentials `clean()` replaces, in the original's order.
pub fn redaction_keys() -> Vec<String> {
    ["LLM_API_KEY", "FEISHU_APP_SECRET"]
        .into_iter()
        .filter_map(|name| std::env::var_os(name)?.into_string().ok())
        .filter(|key| !key.is_empty())
        .collect()
}

/// `detail` in the original's `错误: {clean(detail)}` line:
/// `str(exc)` for `ValueError`/`FileNotFoundError`, otherwise `type(exc).__name__`.
pub fn error_detail(error: &StoreError) -> String {
    if matches!(error.class.as_str(), "ValueError" | "FileNotFoundError") {
        error.message.clone()
    } else {
        error
            .class
            .rsplit('.')
            .next()
            .unwrap_or(&error.class)
            .to_string()
    }
}

pub fn format_error(error: &StoreError, keys: &[String]) -> String {
    format!("错误: {}", clean_text(&error_detail(error), keys))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct TempHome(PathBuf);

    impl TempHome {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "qagent-app-cmd-{label}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn args(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn parse_claims_only_the_implemented_shapes() {
        assert_eq!(parse("runs", &args(&["list"])), Some(Request::RunsList));
        assert_eq!(
            parse("runs", &args(&["show", "abc"])),
            Some(Request::RunsShow("abc".to_string()))
        );
        assert_eq!(
            parse("runs", &args(&["show", "-"])),
            Some(Request::RunsShow("-".to_string()))
        );
        assert_eq!(parse("runs", &args(&["show", "-x"])), None);
        assert_eq!(parse("runs", &args(&["show"])), None);
        assert_eq!(parse("runs", &args(&["show", "a", "b"])), None);
        assert_eq!(parse("runs", &args(&["list", "extra"])), None);
        assert_eq!(parse("runs", &args(&["delete", "abc"])), None);
        assert_eq!(parse("memory", &args(&["list"])), Some(Request::MemoryList));
        assert_eq!(
            parse("memory", &args(&["pending"])),
            Some(Request::MemoryPending)
        );
        assert_eq!(
            parse("memory", &args(&["state", "abc"])),
            Some(Request::MemoryState("abc".to_string()))
        );
        assert_eq!(parse("memory", &args(&["state", "--", "abc"])), None);
        assert_eq!(parse("memory", &args(&["state"])), None);
        assert_eq!(parse("memory", &args(&["delete", "abc"])), None);
        assert_eq!(parse("memory", &args(&["add", "text"])), None);
        assert_eq!(parse("memory", &args(&["list", "--x"])), None);
        assert_eq!(parse("paper", &args(&["list"])), None);
        assert_eq!(parse("paper", &args(&["status", "abc"])), None);
        assert_eq!(parse("episode", &args(&["status", "abc"])), None);
        assert_eq!(parse("qagent", &[]), None);
    }

    #[test]
    fn error_detail_matches_cli_exception_rendering() {
        assert_eq!(error_detail(&StoreError::value("运行不存在")), "运行不存在");
        assert_eq!(
            error_detail(&StoreError::new("FileNotFoundError", "missing file")),
            "missing file"
        );
        assert_eq!(
            error_detail(&StoreError::new("sqlite3.OperationalError", "unable")),
            "OperationalError"
        );
        assert_eq!(
            error_detail(&StoreError::new("AttributeError", "message")),
            "AttributeError"
        );
        assert_eq!(
            error_detail(&StoreError::new("json.JSONDecodeError", "bad")),
            "JSONDecodeError"
        );
        assert_eq!(
            format_error(&StoreError::value("运行不存在"), &[]),
            "错误: 运行不存在"
        );
        assert_eq!(
            format_error(
                &StoreError::value("密钥 llm-secret-key-123456"),
                &["llm-secret-key-123456".to_string()]
            ),
            "错误: 密钥 [REDACTED]"
        );
    }

    #[test]
    fn memory_state_follows_original_result_rules() {
        let home = TempHome::new("state");
        let mut store = Store::new(&home.0).unwrap();

        let string_run = store.create_run("q", "research").unwrap();
        store
            .finish_run(
                string_run.clone(),
                json!({"working_memory": "上次摘要\n第二行"}),
                "completed",
            )
            .unwrap();
        assert_eq!(
            memory_state(&mut store, &string_run).unwrap(),
            json!("上次摘要\n第二行")
        );

        let object_run = store.create_run("q", "research").unwrap();
        store
            .finish_run(
                object_run.clone(),
                json!({"working_memory": {"turn": 2, "items": ["a"]}}),
                "partial",
            )
            .unwrap();
        assert_eq!(
            memory_state(&mut store, &object_run).unwrap(),
            json!({"turn": 2, "items": ["a"]})
        );

        let absent_key = store.create_run("q", "research").unwrap();
        store
            .finish_run(absent_key.clone(), json!({"answer": "旧结果"}), "completed")
            .unwrap();
        assert_eq!(
            memory_state(&mut store, &absent_key).unwrap(),
            json!(MEMORY_STATE_FALLBACK)
        );

        let never_finished = store.create_run("q", "research").unwrap();
        assert_eq!(
            memory_state(&mut store, &never_finished).unwrap(),
            json!(MEMORY_STATE_FALLBACK)
        );

        let empty_list = store.create_run("q", "research").unwrap();
        store
            .finish_run(empty_list.clone(), json!([]), "completed")
            .unwrap();
        assert_eq!(
            memory_state(&mut store, &empty_list).unwrap(),
            json!(MEMORY_STATE_FALLBACK)
        );

        let null_memory = store.create_run("q", "research").unwrap();
        store
            .finish_run(
                null_memory.clone(),
                json!({"working_memory": null}),
                "completed",
            )
            .unwrap();
        assert_eq!(memory_state(&mut store, &null_memory).unwrap(), Value::Null);

        let string_result = store.create_run("q", "research").unwrap();
        store
            .finish_run(string_result.clone(), json!("raw result"), "completed")
            .unwrap();
        let error = memory_state(&mut store, &string_result).unwrap_err();
        assert_eq!(error.class, "AttributeError");

        let missing = memory_state(&mut store, "missing").unwrap_err();
        assert_eq!(missing.class, "ValueError");
        assert_eq!(missing.message, "运行不存在");
    }

    #[test]
    fn execute_reads_lists_and_runs_from_a_temp_store() {
        let home = TempHome::new("execute");
        let run_id;
        {
            let mut store = Store::new(&home.0).unwrap();
            store
                .memory_add("approved note 中文", "manual", false, "general")
                .unwrap();
            store
                .memory_add("pending note", "agent", true, "decision")
                .unwrap();
            run_id = store.create_run("问题", "research").unwrap();
            store
                .finish_run(run_id.clone(), json!({"working_memory": "wm"}), "completed")
                .unwrap();
        }

        let approved = execute(Request::MemoryList, &home.0).unwrap();
        let approved = approved.as_array().unwrap();
        assert_eq!(approved.len(), 1);
        assert_eq!(approved[0]["text"], json!("approved note 中文"));
        assert_eq!(approved[0]["category"], json!("general"));
        assert_eq!(approved[0]["status"], json!("approved"));

        let pending = execute(Request::MemoryPending, &home.0).unwrap();
        let pending = pending.as_array().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0]["text"], json!("pending note"));
        assert_eq!(pending[0]["status"], json!("pending"));

        let runs = execute(Request::RunsList, &home.0).unwrap();
        let runs = runs.as_array().unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0]["id"], json!(run_id));
        assert_eq!(runs[0].get("result"), None);

        let run = execute(Request::RunsShow(run_id.clone()), &home.0).unwrap();
        assert_eq!(run["id"], json!(run_id));
        assert_eq!(run["result"], json!({"working_memory": "wm"}));
        assert_eq!(run["events"], json!([]));
        assert_eq!(run["experiments"], json!([]));

        let state = execute(Request::MemoryState(run_id.clone()), &home.0).unwrap();
        assert_eq!(state, json!("wm"));
    }
}
