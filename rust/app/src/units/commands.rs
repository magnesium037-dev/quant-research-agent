//! Store-backed CLI commands: `runs list/show` and `memory list/pending/state/add/edit/
//! delete/approve/reject/export`.
//!
//! Parsing is deliberately exact: only the argument shapes the original parser accepts
//! and that this module mirrors are claimed, and every other argv returns `None` so
//! `main.rs` falls back to the original. Behavior, JSON and error text follow
//! `src/qagent/cli.py`, `src/qagent/store.py` and `src/qagent/memory.py`; storage comes
//! from `rust/store` and the memory export/snapshot logic from `rust/qagent-memory`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use store::pyvalue::{py_type_name, truthy};
use store::{Store, StoreError};

use super::home::{UserEnv, home_from};
use super::output::clean_text;

/// The original's default for `memory state` when a run has no `working_memory`.
pub const MEMORY_STATE_FALLBACK: &str = "这条旧记录没有会话状态；恢复会话并继续提问后会建立。";

pub const MEMORY_CATEGORIES: [&str; 6] = [
    "preference",
    "project",
    "decision",
    "method",
    "constraint",
    "general",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    RunsList,
    RunsShow(String),
    MemoryList,
    MemoryPending,
    MemoryAdd { text: String, category: String },
    MemoryEdit { id: String, text: String },
    MemoryDelete(String),
    MemoryApprove(String),
    MemoryReject(String),
    MemoryExport(String),
    MemoryState(String),
}

/// Parses one recorded command shape; `None` means "not claimed, run the original".
///
/// The `memory` mutations mirror the original argparse parser only for the canonical
/// shapes: exact option names (`--category VALUE` / `--category=VALUE`), positionals
/// without a leading dash (a lone `-` is a positional to argparse), and nothing after `--`.
/// Abbreviations, unknown options, invalid choices, missing/extra positionals, `--`,
/// help flags and negative-number-like tokens stay with the original (so its exit-2
/// usage text is preserved).
pub fn parse(command: &str, args: &[OsString]) -> Option<Request> {
    let words = args
        .iter()
        .map(|arg| arg.to_str())
        .collect::<Option<Vec<_>>>()?;
    let words = words.as_slice();
    match (command, words) {
        ("runs", ["list"]) => Some(Request::RunsList),
        ("runs", ["show", rest @ ..]) if !rest.is_empty() => {
            Some(Request::RunsShow(single_positional(rest)?))
        }
        ("memory", ["list"]) => Some(Request::MemoryList),
        ("memory", ["pending"]) => Some(Request::MemoryPending),
        ("memory", ["add", rest @ ..]) if !rest.is_empty() => {
            let (text, category) = parse_memory_add(rest)?;
            Some(Request::MemoryAdd { text, category })
        }
        ("memory", ["edit", rest @ ..]) if !rest.is_empty() => {
            let (id, text) = two_positionals(rest)?;
            Some(Request::MemoryEdit { id, text })
        }
        ("memory", ["delete", rest @ ..]) if !rest.is_empty() => {
            Some(Request::MemoryDelete(single_positional(rest)?))
        }
        ("memory", ["approve", rest @ ..]) if !rest.is_empty() => {
            Some(Request::MemoryApprove(single_positional(rest)?))
        }
        ("memory", ["reject", rest @ ..]) if !rest.is_empty() => {
            Some(Request::MemoryReject(single_positional(rest)?))
        }
        ("memory", ["export", rest @ ..]) if !rest.is_empty() => {
            Some(Request::MemoryExport(single_positional(rest)?))
        }
        ("memory", ["state", rest @ ..]) if !rest.is_empty() => {
            Some(Request::MemoryState(single_positional(rest)?))
        }
        _ => None,
    }
}

/// Splits `rest` at argparse's `--` end-of-options marker; tokens after it are positional
/// literals (even when they look like options), tokens before it keep normal positional rules.
fn split_double_dash<'a>(words: &'a [&'a str]) -> (&'a [&'a str], &'a [&'a str]) {
    match words.iter().position(|word| *word == "--") {
        Some(index) => (&words[..index], &words[index + 1..]),
        None => (words, &[]),
    }
}

/// Collects `before` (positional-only; option-like tokens before `--` are argparse's usage
/// errors and stay on the prelude/fallback) followed by `after` (literal positionals).
fn positional_tokens<'a>(words: &'a [&'a str]) -> Option<Vec<&'a str>> {
    let (before, after) = split_double_dash(words);
    let mut out = Vec::with_capacity(before.len() + after.len());
    for word in before {
        if !positional(word) {
            return None;
        }
        out.push(*word);
    }
    out.extend(after.iter().copied());
    Some(out)
}

fn single_positional(words: &[&str]) -> Option<String> {
    let tokens = positional_tokens(words)?;
    match tokens.as_slice() {
        [only] => Some((*only).to_string()),
        _ => None,
    }
}

fn two_positionals(words: &[&str]) -> Option<(String, String)> {
    let tokens = positional_tokens(words)?;
    match tokens.as_slice() {
        [first, second] => Some(((*first).to_string(), (*second).to_string())),
        _ => None,
    }
}

fn valid_category(value: &str) -> bool {
    MEMORY_CATEGORIES.contains(&value)
}

/// `memory add TEXT [--category CHOICE]`: options may appear before or after `TEXT`
/// (argparse's interspersed options), and the last `--category` wins.
fn parse_memory_add(words: &[&str]) -> Option<(String, String)> {
    // `--` ends options: `memory add -- --category` is the text `--category`, and
    // `memory add --category general -- text` keeps the option before the marker.
    let (before, after) = split_double_dash(words);
    let mut text: Option<&str> = None;
    let mut category = "general";
    let mut index = 0;
    while index < before.len() {
        let word = before[index];
        if let Some(value) = word.strip_prefix("--category=") {
            if !valid_category(value) {
                return None;
            }
            category = value;
            index += 1;
        } else if word == "--category" {
            let value = *before.get(index + 1)?;
            if !valid_category(value) {
                return None;
            }
            category = value;
            index += 2;
        } else if positional(&word) {
            if text.is_some() {
                return None;
            }
            text = Some(word);
            index += 1;
        } else {
            return None;
        }
    }
    for token in after {
        if text.is_some() {
            return None;
        }
        text = Some(*token);
    }
    Some((text?.to_string(), category.to_string()))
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
///
/// Production opens `Store::new`; when `QAGENT_APP_FIXTURE` is set (golden/offline tests
/// only, never read otherwise) the store gets the fixture's deterministic id and clock
/// hooks, the same seam the plan/backtest commands use.
pub fn execute(request: Request, home: &Path) -> Result<Value, StoreError> {
    let fixture = super::fixture::load_from_env()?;
    let mut store = super::fixture::open_store(home, fixture.as_ref())?;
    match request {
        Request::RunsList => store.list_runs(),
        Request::RunsShow(id) => store.get_run(id),
        Request::MemoryList => store.memory_list("approved"),
        Request::MemoryPending => store.memory_list("pending"),
        Request::MemoryAdd { text, category } => {
            let keys = redaction_keys();
            let cleaned = clean_text(&text, &keys);
            store.memory_add(cleaned, "user", false, category)
        }
        Request::MemoryEdit { id, text } => {
            let keys = redaction_keys();
            let cleaned = clean_text(&text, &keys);
            store.memory_edit(id, cleaned)
        }
        Request::MemoryDelete(id) => store.memory_delete(id),
        Request::MemoryApprove(id) => store.memory_approve(id),
        Request::MemoryReject(id) => store.memory_reject(id),
        Request::MemoryExport(id) => qagent_memory::export_memory(&mut store, &id)
            .map(|paths| paths.to_value())
            .map_err(|error| StoreError::new(error.class, error.message)),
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
        assert_eq!(
            parse("memory", &args(&["state", "--", "abc"])),
            Some(Request::MemoryState("abc".to_string()))
        );
        assert_eq!(
            parse("memory", &args(&["state", "--", "--help"])),
            Some(Request::MemoryState("--help".to_string()))
        );
        assert_eq!(
            parse("runs", &args(&["show", "--", "--help"])),
            Some(Request::RunsShow("--help".to_string()))
        );
        assert_eq!(parse("memory", &args(&["state"])), None);
        // Claimed memory mutations and their exact argparse shapes.
        assert_eq!(
            parse("memory", &args(&["add", "text"])),
            Some(Request::MemoryAdd {
                text: "text".to_string(),
                category: "general".to_string(),
            })
        );
        assert_eq!(
            parse(
                "memory",
                &args(&["add", "text", "--category", "preference"])
            ),
            Some(Request::MemoryAdd {
                text: "text".to_string(),
                category: "preference".to_string(),
            })
        );
        assert_eq!(
            parse("memory", &args(&["add", "--category=project", "text"])),
            Some(Request::MemoryAdd {
                text: "text".to_string(),
                category: "project".to_string(),
            })
        );
        assert_eq!(
            parse(
                "memory",
                &args(&["add", "text", "--category", "decision", "--category=method"])
            ),
            Some(Request::MemoryAdd {
                text: "text".to_string(),
                category: "method".to_string(),
            })
        );
        assert_eq!(
            parse("memory", &args(&["add", "-"])),
            Some(Request::MemoryAdd {
                text: "-".to_string(),
                category: "general".to_string(),
            })
        );
        for shape in [
            vec!["add"],
            vec!["add", "--category", "general"],
            vec!["add", "text", "--category"],
            vec!["add", "text", "--category", "bogus"],
            vec!["add", "text", "--category="],
            vec!["add", "text", "extra"],
            vec!["add", "--cat", "general", "text"],
            vec!["add", "-x"],
            vec!["add", "text", "-"],
            vec!["add", "-1"],
        ] {
            assert_eq!(parse("memory", &args(&shape)), None, "{shape:?}");
        }
        assert_eq!(
            parse("memory", &args(&["add", "--", "text"])),
            Some(Request::MemoryAdd {
                text: "text".to_string(),
                category: "general".to_string(),
            })
        );
        assert_eq!(
            parse("memory", &args(&["edit", "abc", "文本"])),
            Some(Request::MemoryEdit {
                id: "abc".to_string(),
                text: "文本".to_string(),
            })
        );
        assert_eq!(
            parse("memory", &args(&["edit", "-", "文本"])),
            Some(Request::MemoryEdit {
                id: "-".to_string(),
                text: "文本".to_string(),
            })
        );
        for shape in [
            vec!["edit"],
            vec!["edit", "abc"],
            vec!["edit", "abc", "文本", "extra"],
            vec!["edit", "-x", "文本"],
            vec!["edit", "abc", "-x"],
        ] {
            assert_eq!(parse("memory", &args(&shape)), None, "{shape:?}");
        }
        assert_eq!(
            parse("memory", &args(&["edit", "--", "abc", "文本"])),
            Some(Request::MemoryEdit {
                id: "abc".to_string(),
                text: "文本".to_string(),
            })
        );
        assert_eq!(
            parse("memory", &args(&["edit", "abc", "--", "文本"])),
            Some(Request::MemoryEdit {
                id: "abc".to_string(),
                text: "文本".to_string(),
            })
        );
        for name in ["delete", "approve", "reject", "export"] {
            assert_eq!(
                parse("memory", &args(&[name, "abc"])),
                Some(match name {
                    "delete" => Request::MemoryDelete("abc".to_string()),
                    "approve" => Request::MemoryApprove("abc".to_string()),
                    "reject" => Request::MemoryReject("abc".to_string()),
                    _ => Request::MemoryExport("abc".to_string()),
                })
            );
            assert_eq!(parse("memory", &args(&[name])), None);
            assert_eq!(parse("memory", &args(&[name, "a", "b"])), None);
            assert_eq!(parse("memory", &args(&[name, "-x"])), None);
            assert_eq!(
                parse("memory", &args(&[name, "--", "abc"])),
                Some(match name {
                    "delete" => Request::MemoryDelete("abc".to_string()),
                    "approve" => Request::MemoryApprove("abc".to_string()),
                    "reject" => Request::MemoryReject("abc".to_string()),
                    _ => Request::MemoryExport("abc".to_string()),
                })
            );
        }
        assert_eq!(parse("memory", &args(&["export"])), None);
        assert_eq!(parse("memory", &args(&["list", "--x"])), None);
        assert_eq!(parse("memory", &args(&[])), None);
        assert_eq!(parse("memory", &args(&["bogus", "abc"])), None);
        assert_eq!(parse("paper", &args(&["list"])), None);
        assert_eq!(parse("paper", &args(&["status", "abc"])), None);
        assert_eq!(parse("episode", &args(&["status", "abc"])), None);
        assert_eq!(parse("qagent", &[]), None);
    }

    #[test]
    fn parse_rejects_non_utf8_arguments() {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            let raw = OsString::from_wide(&[0xD800]);
            assert_eq!(
                parse("memory", &[OsString::from("list")]),
                Some(Request::MemoryList)
            );
            assert_eq!(parse("memory", &[OsString::from("add"), raw]), None);
        }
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

    #[test]
    fn execute_mutates_memories_and_exports_a_snapshot() {
        let home = TempHome::new("mutate");

        // add (approved by default) -> pending approve -> pending reject -> edit -> delete.
        let added = execute(
            Request::MemoryAdd {
                text: "偏好：关注 510300".to_string(),
                category: "preference".to_string(),
            },
            &home.0,
        )
        .unwrap();
        assert_eq!(added["text"], json!("偏好：关注 510300"));
        assert_eq!(added["source"], json!("user"));
        assert_eq!(added["category"], json!("preference"));
        assert_eq!(added["status"], json!("approved"));
        let added_id = added["id"].as_str().unwrap().to_string();
        assert_eq!(added_id.len(), 32);
        assert_eq!(added["created_at"], added["updated_at"]);

        // A pending row seeded through the store (the CLI cannot create one).
        let pending_id;
        let rejected_id;
        {
            let mut store = Store::new(&home.0).unwrap();
            pending_id = store
                .memory_add("待确认", "agent", true, "general")
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string();
            rejected_id = store
                .memory_add("旧拒绝", "agent", true, "general")
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string();
            store.memory_reject(rejected_id.as_str()).unwrap();
        }

        // Approving an already-approved memory returns it unchanged (idempotent), like Python.
        let same = execute(Request::MemoryApprove(added_id.clone()), &home.0).unwrap();
        assert_eq!(same, added);
        let approved = execute(Request::MemoryApprove(pending_id.clone()), &home.0).unwrap();
        assert_eq!(approved["status"], json!("approved"));
        assert_eq!(approved["id"], json!(pending_id));
        let error = execute(Request::MemoryApprove(rejected_id.clone()), &home.0).unwrap_err();
        assert_eq!(error.class, "ValueError");
        assert_eq!(error.message, "仅待确认记忆可以批准或拒绝");
        let rejected = execute(Request::MemoryReject(rejected_id.clone()), &home.0).unwrap();
        assert_eq!(rejected["status"], json!("rejected"));
        let error = execute(Request::MemoryReject(pending_id.clone()), &home.0).unwrap_err();
        assert_eq!(error.message, "仅待确认记忆可以批准或拒绝");

        let edited = execute(
            Request::MemoryEdit {
                id: added_id.clone(),
                text: "改过的文本".to_string(),
            },
            &home.0,
        )
        .unwrap();
        assert_eq!(edited["text"], json!("改过的文本"));
        assert_ne!(edited["updated_at"], added["updated_at"]);
        let missing_edit = execute(
            Request::MemoryEdit {
                id: "missing".to_string(),
                text: "文本".to_string(),
            },
            &home.0,
        )
        .unwrap_err();
        assert_eq!(missing_edit.message, "记忆不存在");
        let empty_text = execute(
            Request::MemoryEdit {
                id: added_id.clone(),
                text: "  ".to_string(),
            },
            &home.0,
        )
        .unwrap_err();
        assert_eq!(empty_text.message, "文本须为 1–12000 字符");

        let deleted = execute(Request::MemoryDelete(added_id.clone()), &home.0).unwrap();
        assert_eq!(deleted, json!({"id": added_id, "deleted": true}));
        let deleted_again = execute(Request::MemoryDelete(added_id.clone()), &home.0).unwrap();
        assert_eq!(deleted_again, json!({"id": added_id, "deleted": false}));

        // Export a valid session snapshot; the store adapter owns the SQLite read and the
        // crate writes <home>/memory/<id>.json/.md.
        let run_id;
        {
            let mut store = Store::new(&home.0).unwrap();
            run_id = store.create_run("导出", "research").unwrap();
            let working = qagent_memory::empty_memory(&run_id, None, "2026-12-19T08:00:00+00:00");
            store
                .finish_run(
                    run_id.clone(),
                    json!({"working_memory": working}),
                    "completed",
                )
                .unwrap();
        }
        let exported = execute(Request::MemoryExport(run_id.clone()), &home.0).unwrap();
        let json_path = exported["json"].as_str().unwrap();
        let text_path = exported["text"].as_str().unwrap();
        assert!(json_path.ends_with(&format!(
            "memory{}{}.json",
            std::path::MAIN_SEPARATOR,
            run_id
        )));
        assert!(text_path.ends_with(&format!("memory{}{}.md", std::path::MAIN_SEPARATOR, run_id)));
        let structured: Value =
            serde_json::from_str(&fs::read_to_string(json_path).unwrap()).unwrap();
        assert_eq!(structured["schema_version"], json!(1));
        assert_eq!(structured["session_id"], json!(run_id));
        assert!(
            fs::read_to_string(text_path)
                .unwrap()
                .starts_with("# 会话记忆")
        );

        for (request, class, message) in [
            (
                Request::MemoryExport("bad/id".to_string()),
                "ValueError",
                "无效的运行 ID",
            ),
            (
                Request::MemoryExport("missing".to_string()),
                "ValueError",
                "运行不存在",
            ),
            (
                Request::MemoryState("missing".to_string()),
                "ValueError",
                "运行不存在",
            ),
            (
                Request::MemoryApprove("missing".to_string()),
                "ValueError",
                "记忆不存在",
            ),
        ] {
            let error = execute(request, &home.0).unwrap_err();
            assert_eq!(
                (error.class.as_str(), error.message.as_str()),
                (class, message)
            );
        }
    }
}
