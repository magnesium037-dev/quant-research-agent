//! Fixture runner shared by the `memory-driver` binary, `tests/golden.rs`, and
//! `tests/differential.py`.
//!
//! Each fixture case is `{"name", "fn", "args"}`; the output is one compact Python-style
//! JSON line per case:
//! `{"name":...,"ok":true,"value":...}` or
//! `{"name":...,"ok":false,"error":{"type":"ValueError","message":"..."}}`.
//!
//! Export cases use the real `rust/store::Store` in a temporary directory with deterministic
//! ids/clock and explicit redaction secrets + injected replace failures, then report the
//! export steps, the final `memory/` directory contents, and the store's stored
//! `working_memory`. Python's harness builds the same shape from `qagent.memory`.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value};

use crate::backend::RunStore;
use crate::error::MemoryError;
use crate::memory::{
    apply_summary, atomic_write, clean, compact_input, empty_memory, excerpt, excerpt_turn,
    export_memory_with, fallback_summary, finalize_memory, json_text, prepare_memory,
    render_memory, snapshot, turn, valid_state, Redaction,
};
use crate::pyjson::dumps_compact;
use crate::pyvalue::{py_repr, py_repr_str};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct Records {
    rows: Map<String, Value>,
}

impl RunStore for Records {
    fn get_run(&mut self, run_id: &Value) -> Result<Value, MemoryError> {
        let Some(key) = run_id.as_str() else {
            return Err(MemoryError::new("KeyError", py_repr(run_id)));
        };
        self.rows
            .get(key)
            .cloned()
            .ok_or_else(|| MemoryError::new("KeyError", py_repr_str(key)))
    }
}

struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Result<Self, MemoryError> {
        let base = std::env::temp_dir();
        for _ in 0..10_000 {
            let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!(
                "qagent-memory-{tag}-{}-{counter}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(MemoryError::os(error.to_string())),
            }
        }
        Err(MemoryError::os("could not create a temporary directory"))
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

fn harness_error(message: impl Into<String>) -> MemoryError {
    MemoryError::value(message)
}

fn arg<'a>(args: &'a Value, key: &str) -> Result<&'a Value, MemoryError> {
    args.get(key)
        .ok_or_else(|| harness_error(format!("missing argument `{key}`")))
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, MemoryError> {
    arg(args, key)?
        .as_str()
        .ok_or_else(|| harness_error(format!("argument `{key}` must be a string")))
}

fn optional_str<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, MemoryError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(harness_error(format!("argument `{key}` must be a string"))),
    }
}

fn arg_usize(args: &Value, key: &str) -> Result<usize, MemoryError> {
    let value = arg(args, key)?;
    value
        .as_u64()
        .map(|number| number as usize)
        .ok_or_else(|| harness_error(format!("argument `{key}` must be a nonnegative integer")))
}

fn arg_array<'a>(args: &'a Value, key: &str) -> Result<&'a [Value], MemoryError> {
    arg(args, key)?
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| harness_error(format!("argument `{key}` must be an array")))
}

fn error_value(error: &MemoryError) -> Value {
    let mut map = Map::new();
    map.insert(
        "type".to_string(),
        Value::String(error.class_name().to_string()),
    );
    map.insert(
        "message".to_string(),
        Value::String(error.message().to_string()),
    );
    Value::Object(map)
}

/// Fixture shorthand shared with `tests/differential.py`: `{"$repeat": [str, n]}` and
/// `{"$concat": [str, ...]}` keep large synthetic strings out of `cases.json`.
fn expand_value(value: Value) -> Value {
    match value {
        Value::Object(map) if map.len() == 1 && map.contains_key("$repeat") => {
            let spec = &map["$repeat"];
            if let Some(items) = spec.as_array() {
                if items.len() == 2 {
                    let times = items[1].as_u64().unwrap_or(0) as usize;
                    if let Value::String(text) = expand_value(items[0].clone()) {
                        return Value::String(text.repeat(times));
                    }
                }
            }
            Value::Object(map)
        }
        Value::Object(map) if map.len() == 1 && map.contains_key("$concat") => {
            let spec = &map["$concat"];
            if let Some(items) = spec.as_array() {
                let mut concatenated = String::new();
                let mut all_strings = true;
                for item in items {
                    match expand_value(item.clone()) {
                        Value::String(text) => concatenated.push_str(&text),
                        _ => {
                            all_strings = false;
                            break;
                        }
                    }
                }
                if all_strings {
                    return Value::String(concatenated);
                }
            }
            Value::Object(map)
        }
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, item)| (key, expand_value(item)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(expand_value).collect()),
        other => other,
    }
}

fn dispatch(function: &str, args: &Value) -> Result<Value, MemoryError> {
    match function {
        "empty_memory" => Ok(empty_memory(
            arg_str(args, "run_id")?,
            optional_str(args, "parent_run_id")?,
            arg_str(args, "now")?,
        )),
        "prepare_memory" => {
            let rows = match args.get("rows") {
                Some(Value::Object(rows)) => rows.clone(),
                None => Map::new(),
                Some(_) => return Err(harness_error("argument `rows` must be an object")),
            };
            let mut store = Records { rows };
            let (working, overflow) = prepare_memory(
                &mut store,
                arg_str(args, "run_id")?,
                optional_str(args, "parent_run_id")?,
                args.get("previous"),
                arg_str(args, "now")?,
            )?;
            let mut out = Map::new();
            out.insert("working".to_string(), working);
            out.insert("overflow".to_string(), Value::Array(overflow));
            Ok(Value::Object(out))
        }
        "compact_input" => {
            let working = arg(args, "working")?;
            let overflow = arg_array(args, "overflow")?.to_vec();
            compact_input(working, &overflow)
        }
        "apply_summary" => {
            let mut working = arg(args, "working")?.clone();
            let overflow = arg_array(args, "overflow")?.to_vec();
            let method = match args.get("method") {
                None | Some(Value::Null) => "model",
                Some(Value::String(method)) => method.as_str(),
                Some(_) => return Err(harness_error("argument `method` must be a string")),
            };
            apply_summary(&mut working, &overflow, arg_str(args, "text")?, method)?;
            Ok(working)
        }
        "fallback_summary" => {
            let overflow = arg_array(args, "overflow")?.to_vec();
            Ok(Value::String(fallback_summary(
                arg(args, "working")?,
                &overflow,
            )?))
        }
        "finalize_memory" => finalize_memory(
            arg(args, "working")?,
            arg_str(args, "run_id")?,
            arg_str(args, "question")?,
            arg_str(args, "report")?,
            arg_str(args, "status")?,
            arg_str(args, "now")?,
        ),
        "render_memory" => Ok(Value::String(render_memory(arg(args, "working")?)?)),
        "snapshot" => snapshot(arg(args, "value")?),
        "turn" => Ok(turn(arg(args, "item")?)),
        "excerpt" => Ok(Value::String(excerpt(
            arg_str(args, "text")?,
            arg_usize(args, "limit")?,
        ))),
        "excerpt_turn" => excerpt_turn(arg(args, "turn")?, arg_usize(args, "budget")?),
        "valid_state" => Ok(Value::Bool(valid_state(arg(args, "state")?))),
        "json" => Ok(Value::String(json_text(arg(args, "value")?)?)),
        "clean" => {
            let secrets: Vec<String> = match args.get("secrets") {
                Some(Value::Array(items)) => items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                _ => Vec::new(),
            };
            let redaction = Redaction::new(secrets.into_iter().take(2));
            clean(arg(args, "value")?, &redaction)
        }
        "atomic_write" => {
            let temp = TempDir::new("atomic")?;
            let target = temp.path().join("out.txt");
            let content = arg_str(args, "content")?;
            atomic_write(&target, content)?;
            let saved = fs::read(&target)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .map_err(|error| MemoryError::os(error.to_string()))?;
            let mut out = Map::new();
            out.insert("content".to_string(), Value::String(saved));
            out.insert(
                "files".to_string(),
                Value::Array(vec![Value::String("out.txt".to_string())]),
            );
            Ok(Value::Object(out))
        }
        "export_memory" => export_case(args),
        other => Err(harness_error(format!("unknown fixture function `{other}`"))),
    }
}

fn map_store_error(error: ::store::StoreError) -> MemoryError {
    MemoryError::new(error.class, error.message)
}

fn relative_display(home: &Path, path: &str) -> String {
    let path = Path::new(path);
    match path.strip_prefix(home) {
        Ok(relative) => relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/"),
        Err(_) => path.to_string_lossy().into_owned(),
    }
}

fn export_case(args: &Value) -> Result<Value, MemoryError> {
    let run_id = arg_str(args, "run_id")?;
    let runs: Vec<Value> = match args.get("runs") {
        Some(Value::Array(runs)) => runs.clone(),
        None => Vec::new(),
        Some(_) => return Err(harness_error("argument `runs` must be an array")),
    };
    let secrets: Vec<String> = match args.get("secrets") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    };
    let redaction = Redaction::new(secrets.into_iter().take(2));
    let steps: Vec<Value> = match args.get("steps") {
        Some(Value::Array(steps)) => steps.clone(),
        None => vec![serde_json::json!({"op": "export"})],
        Some(_) => return Err(harness_error("argument `steps` must be an array")),
    };
    let home = TempDir::new("export")?;
    let ids: Vec<String> = runs
        .iter()
        .map(|run| {
            run.get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        })
        .collect();
    let next_id = Arc::new(Mutex::new(0usize));
    let hook_ids = ids.clone();
    let clock = || {
        chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .expect("fixed clock")
            .with_timezone(&chrono::Utc)
    };
    let mut store = ::store::Store::with_hooks(
        home.path(),
        move || {
            let mut index = next_id.lock().expect("id counter");
            let id = hook_ids.get(*index).cloned().unwrap_or_default();
            *index += 1;
            id
        },
        clock,
    )
    .map_err(map_store_error)?;
    for run in &runs {
        let question = run
            .get("question")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let rid = store
            .create_run(question, "research")
            .map_err(map_store_error)?;
        if let Some(result) = run.get("result") {
            if !result.is_null() {
                let status = run
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("completed");
                store
                    .finish_run(rid, result.clone(), status)
                    .map_err(map_store_error)?;
            }
        }
    }

    let mut step_values: Vec<Value> = Vec::new();
    for step in &steps {
        let op = step.get("op").and_then(Value::as_str).unwrap_or("");
        let mut entry = Map::new();
        match op {
            "export" => {
                let fail_at: Vec<u64> = step
                    .get("fail_at")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().filter_map(Value::as_u64).collect())
                    .unwrap_or_default();
                let mut calls = 0u64;
                let mut replace = |from: &Path, to: &Path| -> io::Result<()> {
                    calls += 1;
                    if fail_at.contains(&calls) {
                        Err(io::Error::other("synthetic write failure"))
                    } else {
                        fs::rename(from, to)
                    }
                };
                match export_memory_with(&mut store, run_id, &redaction, &mut replace) {
                    Ok(paths) => {
                        entry.insert("ok".to_string(), Value::Bool(true));
                        let mut value = Map::new();
                        value.insert(
                            "json".to_string(),
                            Value::String(relative_display(home.path(), &paths.json)),
                        );
                        value.insert(
                            "text".to_string(),
                            Value::String(relative_display(home.path(), &paths.text)),
                        );
                        entry.insert("value".to_string(), Value::Object(value));
                    }
                    Err(error) => {
                        entry.insert("ok".to_string(), Value::Bool(false));
                        entry.insert("error".to_string(), error_value(&error));
                    }
                }
            }
            "tamper" => {
                let folder = home.path().join("memory");
                let target = folder.join(format!("{run_id}.json"));
                let content = step
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                fs::write(&target, content.as_bytes())
                    .map_err(|error| MemoryError::os(error.to_string()))?;
                entry.insert("ok".to_string(), Value::Bool(true));
                entry.insert("value".to_string(), Value::Null);
            }
            other => return Err(harness_error(format!("unknown export step `{other}`"))),
        }
        step_values.push(Value::Object(entry));
    }

    let mut files = Map::new();
    let folder = home.path().join("memory");
    if folder.is_dir() {
        let mut names: Vec<String> = fs::read_dir(&folder)
            .map_err(|error| MemoryError::os(error.to_string()))?
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for name in names {
            let bytes =
                fs::read(folder.join(&name)).map_err(|error| MemoryError::os(error.to_string()))?;
            files.insert(
                name,
                Value::String(String::from_utf8_lossy(&bytes).into_owned()),
            );
        }
    }
    let stored = match store.get_run(Value::String(run_id.to_string())) {
        Ok(row) => row
            .get("result")
            .and_then(|result| result.as_object())
            .and_then(|result| result.get("working_memory"))
            .cloned()
            .unwrap_or(Value::Null),
        Err(_) => Value::Null,
    };
    let _ = store.close();

    let mut out = Map::new();
    out.insert("steps".to_string(), Value::Array(step_values));
    out.insert("files".to_string(), Value::Object(files));
    out.insert("store_working_memory".to_string(), stored);
    Ok(Value::Object(out))
}

/// Run all fixture cases in order and return one compact JSON line per case (with `\n`).
pub fn run_cases(input: &str) -> Result<String, MemoryError> {
    let cases: Value = serde_json::from_str(input)
        .map_err(|error| harness_error(format!("fixture JSON: {error}")))?;
    let cases = cases
        .as_array()
        .ok_or_else(|| harness_error("fixture must be a JSON array"))?;
    let mut output = String::new();
    for (index, case) in cases.iter().enumerate() {
        let name = case
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("case {index}"));
        let function = case
            .get("fn")
            .and_then(Value::as_str)
            .ok_or_else(|| harness_error(format!("{name}: missing fn")))?;
        let args = match case.get("args") {
            Some(args) => args.clone(),
            None => match case.get("args_raw").and_then(Value::as_str) {
                Some(raw) => serde_json::from_str(raw)
                    .map_err(|error| harness_error(format!("{name}: args_raw: {error}")))?,
                None => Value::Null,
            },
        };
        let args = expand_value(args);
        let mut entry = Map::new();
        entry.insert("name".to_string(), Value::String(name));
        match dispatch(function, &args) {
            Ok(value) => {
                entry.insert("ok".to_string(), Value::Bool(true));
                entry.insert("value".to_string(), value);
            }
            Err(error) => {
                entry.insert("ok".to_string(), Value::Bool(false));
                entry.insert("error".to_string(), error_value(&error));
            }
        }
        let line = dumps_compact(&Value::Object(entry))?;
        output.push_str(&line);
        output.push('\n');
    }
    Ok(output)
}
