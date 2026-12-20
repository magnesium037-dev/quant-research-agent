//! End-to-end checks of the store/memory front-door commands (`memory add/edit/delete/
//! approve/reject/export/list/pending/state`, `runs list/show`) against golden outputs
//! recorded from the original Python CLI by `tests/make_memory_fixtures.py`.
//!
//! Every case runs the built `qagent.exe` in an isolated temp home (`QAGENT_HOME` is
//! never the user's real home), one process per golden step, with a per-step
//! `QAGENT_APP_FIXTURE` supplying the deterministic id/clock hooks that the Python
//! generator installed through `qagent.store.uuid4` / `qagent.store._now`. It compares
//! raw stdout/stderr bytes, exit codes, the `memories` fact table rows, the `runs` rows
//! (memory commands must not create or modify runs), exported `memory/*` files, and
//! that `RUST_ANYTHING_FALLBACK_LOG` stays empty. No network, no model and no Python are
//! used by the Rust test.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};
use store::Store;

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let safe: String = label
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || ch == '-' {
                    ch
                } else {
                    '-'
                }
            })
            .collect();
        let path = std::env::temp_dir().join(format!(
            "qagent-app-memory-{safe}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn resolved_display(path: &Path) -> String {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = canonical.to_string_lossy().into_owned();
    #[cfg(windows)]
    {
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return rest.to_string();
        }
    }
    text
}

/// Replace the temp-home path (raw and JSON-escaped) with `{HOME}`, like the generator.
fn template_text(text: &str, home: &str) -> String {
    let escaped = home.replace('\\', "\\\\");
    text.replace(&escaped, "{HOME}").replace(home, "{HOME}")
}

fn normalize_value(value: &Value, home: &str) -> Value {
    match value {
        Value::String(text) => Value::String(template_text(text, home)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| normalize_value(item, home))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), normalize_value(item, home)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn assert_no_fallback(name: &str, fallback: &Path) {
    let bytes = fs::read(fallback).unwrap_or_else(|error| {
        panic!("{name}: fallback log was not created (report_fallbacks): {error}")
    });
    assert!(
        bytes.is_empty(),
        "{name}: unexpectedly fell back to the original: {}",
        String::from_utf8_lossy(&bytes)
    );
}

fn apply_env(command: &mut Command, env_spec: &Value, name: &str, step: usize) {
    for (key, value) in env_spec.as_object().unwrap() {
        match value {
            Value::String(text) => {
                command.env(key, text);
            }
            Value::Null => {
                command.env_remove(key);
            }
            other => panic!("{name} step {step}: env {key} must be a string or null: {other}"),
        }
    }
}

fn base_command(fallback: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_qagent"));
    command.current_dir(manifest_dir());
    command.env("RUST_ANYTHING_FALLBACK_LOG", fallback);
    command.env(
        "QAGENT_CONFIG",
        manifest_dir().join("rust").join("missing-config.json"),
    );
    for name in [
        "RUST_ANYTHING_MODE",
        "RUST_ANYTHING_FALLBACK_JOURNAL",
        "QAGENT_APP_FIXTURE",
        "LLM_API_KEY",
        "FEISHU_APP_SECRET",
        "LLM_MODEL",
        "LLM_BASE_URL",
    ] {
        command.env_remove(name);
    }
    command
}

fn collect_memory_state(home: &Path, home_text: &str) -> (Value, Value) {
    let mut store = Store::new(home).unwrap();
    let mut memories = serde_json::Map::new();
    for status in ["approved", "pending", "rejected"] {
        let rows = normalize_value(&store.memory_list(status).unwrap(), home_text);
        memories.insert(status.to_string(), rows);
    }
    let runs = normalize_value(&store.list_runs().unwrap(), home_text);
    let _ = store.close();
    (Value::Object(memories), runs)
}

fn collect_memory_files(home: &Path, home_text: &str) -> Value {
    let folder = home.join("memory");
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    if folder.is_dir() {
        let mut paths: Vec<PathBuf> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_file())
            .collect();
        paths.sort();
        for path in paths {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let text = fs::read_to_string(&path).unwrap();
            files.insert(name, template_text(&text, home_text));
        }
    }
    let mut map = serde_json::Map::new();
    for (name, text) in files {
        map.insert(name, Value::String(text));
    }
    Value::Object(map)
}

#[test]
fn golden_memory_commands_match_original_outputs() {
    let root = manifest_dir();
    let golden_path = root
        .join("tests")
        .join("golden")
        .join("memory-commands.json");
    let document: Value = serde_json::from_str(&fs::read_to_string(&golden_path).unwrap()).unwrap();
    assert_eq!(document["schema"], "qagent/app-memory-golden@1");
    let fixture = root
        .join("tests")
        .join(document["fixture"].as_str().unwrap());
    assert!(fixture.is_file(), "missing fixture {}", fixture.display());
    let cases = document["cases"].as_array().unwrap();
    assert!(!cases.is_empty());

    for case in cases {
        let name = case["name"].as_str().unwrap();
        let temp = TempDir::new(name);
        let home = temp.0.join("home");
        fs::create_dir_all(&home).unwrap();
        match case["home"].as_str().unwrap() {
            "fixture" => {
                fs::copy(&fixture, home.join("research.db")).unwrap();
            }
            "empty" => assert!(!home.join("research.db").exists(), "{name}: empty home"),
            other => panic!("{name}: unknown home kind {other}"),
        }
        let home_text = resolved_display(&home);
        let fallback = temp.0.join("fallback.log");
        let env_spec = &case["env"];
        let steps = case["steps"].as_array().unwrap();
        assert!(!steps.is_empty(), "{name}: no steps");

        for (index, step) in steps.iter().enumerate() {
            // The fixture document holds the deterministic store state at the start of
            // this step (captured by the generator), mirroring `Store::with_hooks`.
            let fixture_path = temp.0.join(format!("fixture-{index}.json"));
            let fixture_doc = json!({
                "schema": "qagent/app-plan-fixture@1",
                "now": "2026-12-19T10:00:00+08:00",
                "store": step["store"],
            });
            fs::write(&fixture_path, serde_json::to_string(&fixture_doc).unwrap()).unwrap();

            let mut command = base_command(&fallback);
            command.env("QAGENT_HOME", &home);
            command.env("QAGENT_APP_FIXTURE", &fixture_path);
            apply_env(&mut command, env_spec, name, index);
            for argument in step["args"].as_array().unwrap() {
                command.arg(argument.as_str().unwrap());
            }

            let output = command.output().unwrap();
            let expected_code = step["code"].as_i64().unwrap() as i32;
            assert_eq!(
                output.status.code(),
                Some(expected_code),
                "{name} step {index} {:?}: exit code",
                step["args"]
            );
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = template_text(&stdout, &home_text);
            let stderr = template_text(&stderr, &home_text);
            assert_eq!(
                stdout,
                step["stdout"].as_str().unwrap(),
                "{name} step {index} {:?}: stdout",
                step["args"]
            );
            assert_eq!(
                stderr,
                step["stderr"].as_str().unwrap(),
                "{name} step {index} {:?}: stderr",
                step["args"]
            );
        }
        assert_no_fallback(name, &fallback);

        // Compare the memory fact table, the runs table and exported files after the
        // whole sequence.
        let (memories, runs) = collect_memory_state(&home, &home_text);
        let expected_memories = normalize_value(&case["state"]["memories"], &home_text);
        assert_eq!(
            serde_json::to_string(&memories).unwrap(),
            serde_json::to_string(&expected_memories).unwrap(),
            "{name}: memories state"
        );
        let expected_runs = normalize_value(&case["state"]["runs"], &home_text);
        assert_eq!(
            serde_json::to_string(&runs).unwrap(),
            serde_json::to_string(&expected_runs).unwrap(),
            "{name}: runs state"
        );
        let files = collect_memory_files(&home, &home_text);
        let expected_files = normalize_value(&case["state"]["memory_files"], &home_text);
        assert_eq!(
            serde_json::to_string(&files).unwrap(),
            serde_json::to_string(&expected_files).unwrap(),
            "{name}: memory files"
        );
    }
}
