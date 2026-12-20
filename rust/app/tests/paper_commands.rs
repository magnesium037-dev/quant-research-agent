//! End-to-end golden checks for `qagent paper` (`list`, `status`, `export`, `step`, `create`).
//!
//! `tests/make_paper_fixtures.py` records the ORIGINAL Python CLI's stdout/stderr, exit code,
//! export files, updated session state files and stored run rows using deterministic fixtures
//! (synthetic ten-ETF history/calendar, provider errors, pinned clock/ids). This test runs the
//! built `qagent.exe` with the same fixture through `QAGENT_APP_FIXTURE` in an isolated temp
//! home, asserts it never fell back to Python, and compares every observable byte and side
//! effect. No network or Python is used here.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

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
            "qagent-app-paper-{safe}-{}-{}",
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

/// `Path.resolve()`-style path text (the app's `home_from` strips `\\?\` like this).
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

fn base_command(fallback: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_qagent"));
    command.current_dir(manifest_dir());
    command.env("RUST_ANYTHING_FALLBACK_LOG", fallback);
    command.env(
        "QAGENT_CONFIG",
        manifest_dir().join("rust").join("missing-config.json"),
    );
    command.env_remove("RUST_ANYTHING_MODE");
    command.env_remove("RUST_ANYTHING_FALLBACK_JOURNAL");
    command.env_remove("LLM_API_KEY");
    command.env_remove("FEISHU_APP_SECRET");
    command.env_remove("QAGENT_APP_FIXTURE");
    command
}

fn assert_bytes(label: &str, actual: &[u8], expected: &str) {
    assert_eq!(
        actual,
        expected.as_bytes(),
        "{label} mismatch\nactual:   {:?}\nexpected: {:?}",
        String::from_utf8_lossy(actual),
        expected
    );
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

fn expected_string(case: &Value, key: &str) -> String {
    case[key]
        .as_str()
        .unwrap_or_else(|| panic!("golden case {} has no string {key}", case["name"]))
        .to_string()
}

fn copy_file(source: &Path, target: &Path) {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::copy(source, target).unwrap();
}

fn relative_files(home: &Path, root: &Path, extension: &str) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    if !root.is_dir() {
        return files;
    }
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() && path.extension().is_some_and(|ext| ext == extension) {
            let relative = path
                .strip_prefix(home)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            files.push((relative, path));
        }
    }
    files.sort();
    files
}

#[test]
fn golden_paper_commands_match_original_outputs_and_side_effects() {
    let root = manifest_dir();
    let golden_path = root
        .join("tests")
        .join("golden")
        .join("paper-commands.json");
    let document: Value = serde_json::from_str(&fs::read_to_string(&golden_path).unwrap()).unwrap();
    assert_eq!(document["schema"], "qagent/app-paper-golden@1");
    let fixture_dir = root
        .join("tests")
        .join(document["fixture_dir"].as_str().unwrap());
    assert!(
        fixture_dir.is_dir(),
        "missing fixture dir {}",
        fixture_dir.display()
    );
    let cases = document["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 23, "golden case count");
    assert_eq!(
        cases.iter().filter(|case| case["code"] == 0).count(),
        14,
        "success cases"
    );
    assert_eq!(
        cases.iter().filter(|case| case["code"] == 1).count(),
        9,
        "error cases"
    );
    assert!(
        cases
            .iter()
            .any(|case| case["runs"].as_array().is_some_and(|runs| !runs.is_empty())),
        "paper create run rows are covered"
    );

    for case in cases {
        let name = case["name"].as_str().unwrap();
        let temp = TempDir::new(name);
        let home = temp.0.join("home");
        fs::create_dir_all(&home).unwrap();
        for (relative, source) in case["paper_files"].as_object().unwrap() {
            let target = home.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
            copy_file(&fixture_dir.join(source.as_str().unwrap()), &target);
        }
        let fixture_path = fixture_dir.join(case["fixture"].as_str().unwrap());
        assert!(
            fixture_path.is_file(),
            "{name}: missing fixture {}",
            fixture_path.display()
        );

        let fallback = temp.0.join("fallback.log");
        let mut command = base_command(&fallback);
        command.env("QAGENT_HOME", &home);
        command.env("QAGENT_APP_FIXTURE", &fixture_path);
        for argument in case["args"].as_array().unwrap() {
            command.arg(argument.as_str().unwrap());
        }
        for (key, value) in case["env"].as_object().unwrap() {
            match value.as_str() {
                Some(text) => {
                    command.env(key, text);
                }
                None if value.is_null() => {
                    command.env_remove(key);
                }
                _ => panic!("{name}: env {key} must be a string or null"),
            }
        }

        let output = command.output().unwrap();
        assert_no_fallback(name, &fallback);

        let expected_code = case["code"].as_i64().unwrap() as i32;
        assert_eq!(
            output.status.code(),
            Some(expected_code),
            "{name}: exit code"
        );

        let resolved = resolved_display(&home);
        // JSON-encoded output (e.g. `paper export`'s path) carries doubled backslashes on Windows.
        let escaped = resolved.replace('\\', "\\\\");
        let actual_stdout = String::from_utf8_lossy(&output.stdout)
            .replace(&escaped, "{HOME}")
            .replace(&resolved, "{HOME}");
        let actual_stderr = String::from_utf8_lossy(&output.stderr)
            .replace(&escaped, "{HOME}")
            .replace(&resolved, "{HOME}");
        assert_bytes(
            &format!("{name} stdout"),
            actual_stdout.as_bytes(),
            &expected_string(case, "stdout"),
        );
        assert_bytes(
            &format!("{name} stderr"),
            actual_stderr.as_bytes(),
            &expected_string(case, "stderr"),
        );
        assert!(
            !home.join("reports").exists(),
            "{name}: paper commands must not create reports/"
        );

        // Session state files (create/step cases only; other cases are compared through stdout).
        if let Some(expected_states) = case.get("state_files").and_then(Value::as_object) {
            let actual = relative_files(&home, &home.join("paper"), "json");
            let expected_keys: Vec<String> = expected_states.keys().cloned().collect();
            let actual_keys: Vec<String> = actual.iter().map(|(key, _)| key.clone()).collect();
            assert_eq!(actual_keys, expected_keys, "{name}: paper state files");
            for (key, path) in actual {
                let content = fs::read(&path).unwrap();
                assert_bytes(
                    &format!("{name} state {key}"),
                    &content,
                    expected_states[&key].as_str().unwrap(),
                );
            }
        }

        // Export files (export cases only; failed exports expect no exports).
        if let Some(expected_exports) = case.get("export_files").and_then(Value::as_object) {
            let actual = relative_files(&home, &home.join("paper").join("exports"), "json");
            let expected_keys: Vec<String> = expected_exports.keys().cloned().collect();
            let actual_keys: Vec<String> = actual.iter().map(|(key, _)| key.clone()).collect();
            assert_eq!(actual_keys, expected_keys, "{name}: export files");
            for (key, path) in actual {
                let content = fs::read(&path).unwrap();
                assert_bytes(
                    &format!("{name} export {key}"),
                    &content,
                    expected_exports[&key].as_str().unwrap(),
                );
            }
        }

        // Stored run rows.
        let mut store = store::Store::new(&home).unwrap();
        let list = store.list_runs().unwrap();
        let mut actual_runs = Vec::new();
        for row in list.as_array().unwrap() {
            let id = row["id"].as_str().unwrap().to_string();
            actual_runs.push(store.get_run(id).unwrap());
        }
        store.close().unwrap();
        assert_eq!(
            serde_json::to_string(&actual_runs).unwrap(),
            serde_json::to_string(&case["runs"]).unwrap(),
            "{name}: stored runs"
        );
    }
}

#[test]
fn fixture_documents_are_self_describing() {
    let root = manifest_dir();
    let golden_path = root
        .join("tests")
        .join("golden")
        .join("paper-commands.json");
    let document: Value = serde_json::from_str(&fs::read_to_string(&golden_path).unwrap()).unwrap();
    let fixture_dir = root
        .join("tests")
        .join(document["fixture_dir"].as_str().unwrap());
    let base: Value =
        serde_json::from_str(&fs::read_to_string(fixture_dir.join("_base.json")).unwrap()).unwrap();
    assert_eq!(base["schema"], "qagent/app-plan-fixture@1");
    assert_eq!(
        base["history"].as_object().unwrap().len(),
        10,
        "paper base fixture covers the fixed ten-ETF universe"
    );
    for case in document["cases"].as_array().unwrap() {
        let path = fixture_dir.join(case["fixture"].as_str().unwrap());
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            value["schema"],
            "qagent/app-plan-fixture@1",
            "{}",
            path.display()
        );
    }
    for seed in [
        "state-active.json",
        "state-progress.json",
        "state-completed.json",
        "bad-state.json",
    ] {
        assert!(fixture_dir.join(seed).is_file(), "missing seed {seed}");
    }
}
