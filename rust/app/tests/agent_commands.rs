//! End-to-end golden checks for `ask`, `chat --plain` and `doctor`.
//!
//! `tests/make_agent_fixtures.py` records the ORIGINAL Python CLI's stdout/stderr, exit code,
//! `reports/*.md`, `memory/*` exports and stored run rows for 20 cases, using an offline
//! FakeClient (raw non-streaming responses, the same bodies `QAGENT_APP_FIXTURE` feeds to
//! `ScriptedModelClient`), pinned store ids/timestamps, a seeded SQLite home, and controlled
//! `LLM_*` / `QAGENT_CONFIG` environments for `doctor`. This test runs the built `qagent.exe`
//! under the same fixtures in isolated temp homes, requires no fallback, and compares every
//! normalized observable byte and side effect. No network, no real model and no Python are used.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;
use store::Store;

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    /// The case name is deliberately not part of the temp path: a label such as
    /// `ask-plain-reply` embeds the `sk-...` redaction pattern and would change the stored
    /// `memory_exports` path through `agent.clean`.
    fn new(_label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "qagent-app-agent-{}-{}",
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
        if let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return rest.to_string();
        }
    }
    text
}

/// `\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?\+00:00` -> `{TS}` (wall-clock timestamps
/// written by `qagent-memory` and memory approval).
fn normalize_timestamps(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if index + 19 <= bytes.len() && is_timestamp_at(bytes, index) {
            let mut end = index + 19;
            if end < bytes.len() && bytes[end] == b'.' {
                end += 1;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
            }
            if bytes[end..].starts_with(b"+00:00") {
                out.push_str("{TS}");
                index = end + 6;
                continue;
            }
        }
        let ch = text[index..].chars().next().unwrap();
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

fn is_timestamp_at(bytes: &[u8], start: usize) -> bool {
    let digits = [0usize, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18];
    let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    digits
        .iter()
        .all(|offset| bytes[start + offset].is_ascii_digit())
        && separators
            .iter()
            .all(|(offset, byte)| bytes[start + offset] == *byte)
}

fn template_text(text: &str, home: &str) -> String {
    let escaped = home.replace('\\', "\\\\");
    text.replace(&escaped, "{HOME}").replace(home, "{HOME}")
}

/// `[请求 N] 消息 <digits> 字符（非 token 数）` -> `{CHARS}`: the progress line counts the
/// encoded prompt, which includes the absolute `--file` path (and thus the temp-home length).
fn normalize_char_counts(text: &str) -> String {
    let marker = "消息 ";
    let suffix = " 字符（非 token 数）";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(marker) {
        let after = &rest[start + marker.len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && after[digits..].starts_with(suffix) {
            out.push_str(&rest[..start]);
            out.push_str("消息 {CHARS}");
            rest = &after[digits..];
        } else {
            let advance = start + marker.len();
            out.push_str(&rest[..advance]);
            rest = &rest[advance..];
        }
    }
    out.push_str(rest);
    out
}

fn normalize_text(text: &str, home: &str) -> String {
    normalize_timestamps(&normalize_char_counts(&template_text(text, home)))
}

fn normalize_value(value: &Value, home: &str) -> Value {
    match value {
        Value::String(text) => Value::String(normalize_text(text, home)),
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

fn collect_tree(folder: &Path, home: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Ok(entries) = fs::read_dir(folder) {
        let mut paths: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
        paths.sort();
        for path in paths {
            if path.is_file() {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let bytes = fs::read(&path).unwrap();
                out.insert(
                    name,
                    normalize_text(&String::from_utf8(bytes).unwrap(), home),
                );
            }
        }
    }
    out
}

fn expected_map(case: &Value, key: &str) -> BTreeMap<String, String> {
    case.get(key)
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .map(|(name, value)| (name.clone(), value.as_str().unwrap().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn replace_home(text: &str, home: &str) -> String {
    text.replace("{HOME}", home)
}

#[test]
fn golden_agent_commands_match_original_outputs_and_side_effects() {
    let root = manifest_dir();
    let golden_path = root
        .join("tests")
        .join("golden")
        .join("agent-commands.json");
    let document: Value = serde_json::from_str(&fs::read_to_string(&golden_path).unwrap()).unwrap();
    assert_eq!(document["schema"], "qagent/app-agent-golden@1");
    let fixture_dir = root.join("tests").join("fixtures").join("agent-commands");
    assert!(fixture_dir.is_dir(), "missing {}", fixture_dir.display());
    let cases = document["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 20, "agent golden case count");
    assert_eq!(
        cases.iter().filter(|case| case["kind"] == "doctor").count(),
        7,
        "doctor cases"
    );
    assert_eq!(
        cases.iter().filter(|case| case["kind"] == "chat").count(),
        5,
        "chat cases"
    );
    assert_eq!(
        cases.iter().filter(|case| case["kind"] == "ask").count(),
        8,
        "ask cases"
    );

    for case in cases {
        let name = case["name"].as_str().unwrap();
        let temp = TempDir::new(name);
        let home = temp.0.join("home");
        fs::create_dir_all(&home).unwrap();
        let home_text = resolved_display(&home);

        if let Some(files) = case["home_files"].as_object() {
            for (relative, source) in files {
                let target = home.join(relative);
                fs::create_dir_all(target.parent().unwrap()).unwrap();
                fs::copy(fixture_dir.join(source.as_str().unwrap()), &target).unwrap();
            }
        }
        if let Some(seed) = case["seed_db"].as_str() {
            fs::copy(fixture_dir.join(seed), home.join("research.db")).unwrap();
        }
        let mut config_path: Option<PathBuf> = None;
        if let Some(config) = case["config_file"].as_str() {
            let target = home.join("config.json");
            fs::copy(fixture_dir.join(config), &target).unwrap();
            config_path = Some(target);
        }

        let fallback = temp.0.join("fallback.log");
        let mut command = Command::new(env!("CARGO_BIN_EXE_qagent"));
        command.current_dir(root);
        for key in [
            "QAGENT_HOME",
            "QAGENT_CONFIG",
            "LLM_API_KEY",
            "LLM_MODEL",
            "LLM_BASE_URL",
            "FEISHU_APP_SECRET",
            "RUST_ANYTHING_MODE",
            "RUST_ANYTHING_FALLBACK_LOG",
            "RUST_ANYTHING_FALLBACK_JOURNAL",
            "QAGENT_APP_FIXTURE",
        ] {
            command.env_remove(key);
        }
        command.env("QAGENT_HOME", &home);
        command.env("RUST_ANYTHING_FALLBACK_LOG", &fallback);
        match &config_path {
            Some(path) => command.env("QAGENT_CONFIG", path),
            None => command.env(
                "QAGENT_CONFIG",
                root.join("rust").join("missing-config.json"),
            ),
        };
        if let Some(fixture) = case["fixture"].as_str() {
            command.env("QAGENT_APP_FIXTURE", fixture_dir.join(fixture));
        }
        if let Some(env) = case["env"].as_object() {
            for (key, value) in env {
                match value.as_str() {
                    Some(text) => {
                        command.env(key, replace_home(text, &home_text));
                    }
                    None if value.is_null() => {
                        command.env_remove(key);
                    }
                    _ => panic!("{name}: env {key} must be a string or null"),
                }
            }
        }
        for argument in case["args"].as_array().unwrap() {
            command.arg(replace_home(argument.as_str().unwrap(), &home_text));
        }

        let stdin_text = case["stdin"].as_str();
        if stdin_text.is_some() {
            command.stdin(Stdio::piped());
        } else {
            command.stdin(Stdio::null());
        }
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let output = if let Some(stdin) = stdin_text {
            let mut child = command.spawn().unwrap();
            if let Some(mut pipe) = child.stdin.take() {
                pipe.write_all(stdin.as_bytes()).unwrap();
            }
            child.wait_with_output().unwrap()
        } else {
            command.output().unwrap()
        };

        let stdout = normalize_text(&String::from_utf8_lossy(&output.stdout), &home_text);
        let stderr = normalize_text(&String::from_utf8_lossy(&output.stderr), &home_text);
        assert_eq!(
            stdout,
            case["stdout"].as_str().unwrap(),
            "{name}: stdout mismatch"
        );
        assert_eq!(
            stderr,
            case["stderr"].as_str().unwrap(),
            "{name}: stderr mismatch"
        );
        assert_eq!(
            output.status.code(),
            case["code"].as_i64().map(|code| code as i32),
            "{name}: exit code"
        );

        let logged = fs::read(&fallback).unwrap_or_else(|error| {
            panic!("{name}: fallback log was not created (report_fallbacks): {error}")
        });
        assert!(
            logged.is_empty(),
            "{name}: unexpectedly fell back to the original: {}",
            String::from_utf8_lossy(&logged)
        );

        assert_eq!(
            collect_tree(&home.join("reports"), &home_text),
            expected_map(case, "reports"),
            "{name}: report files"
        );
        assert_eq!(
            collect_tree(&home.join("memory"), &home_text),
            expected_map(case, "memory_files"),
            "{name}: memory export files"
        );

        let mut store = Store::new(&home).unwrap();
        let mut runs = Vec::new();
        for row in store.list_runs().unwrap().as_array().unwrap() {
            let id = row["id"].clone();
            let run = store.get_run(id).unwrap();
            runs.push(normalize_value(&run, &home_text));
        }
        let _ = store.close();
        let expected_runs = case["runs"].as_array().unwrap().clone();
        assert_eq!(runs, expected_runs, "{name}: stored run rows");
    }
}
