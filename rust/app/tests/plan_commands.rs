//! End-to-end golden checks for the plan-backed front-door commands (`allocation`, `plan`,
//! `review`).
//!
//! `tests/make_plan_fixtures.py` records the ORIGINAL Python CLI's raw stdout/stderr, exit code,
//! report file (`reports/<run_id>.md`) and stored run row for 38 cases using deterministic
//! fixtures (calendar/ETF history quoted from synthetic rows, GBK Tencent quote lines, provider
//! errors, pinned clocks/ids). This test runs the built `qagent.exe` with the same fixture through
//! `QAGENT_APP_FIXTURE` in an isolated temp home, checks that it never falls back to Python, and
//! compares every observable byte and side effect. No network or Python is used here.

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
            "qagent-app-plan-{safe}-{}-{}",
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

#[test]
fn golden_plan_commands_match_original_outputs_and_side_effects() {
    let root = manifest_dir();
    let golden_path = root.join("tests").join("golden").join("plan-commands.json");
    let document: Value = serde_json::from_str(&fs::read_to_string(&golden_path).unwrap()).unwrap();
    assert_eq!(document["schema"], "qagent/app-plan-golden@1");
    let fixture_dir = root
        .join("tests")
        .join(document["fixture_dir"].as_str().unwrap());
    assert!(
        fixture_dir.is_dir(),
        "missing fixture dir {}",
        fixture_dir.display()
    );
    let cases = document["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 38, "golden case count");
    assert_eq!(
        cases
            .iter()
            .filter(|case| case["run"]["status"] == "failed")
            .count(),
        16,
        "failed-run cases"
    );

    for case in cases {
        let name = case["name"].as_str().unwrap();
        let temp = TempDir::new(name);
        let home = temp.0.join("home");
        fs::create_dir_all(&home).unwrap();
        if let Some(db) = case["initial_db"].as_str() {
            fs::copy(fixture_dir.join(db), home.join("research.db")).unwrap();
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
        let actual_stdout = String::from_utf8_lossy(&output.stdout).replace(&resolved, "{HOME}");
        let actual_stderr = String::from_utf8_lossy(&output.stderr).replace(&resolved, "{HOME}");
        assert_bytes(
            &format!("{name} stdout"),
            actual_stdout.as_bytes(),
            &expected_string(case, "stdout"),
        );
        assert!(
            output.stderr.is_empty() == case["stderr"].as_str().unwrap().is_empty(),
            "{name}: stderr emptiness"
        );
        assert_bytes(
            &format!("{name} stderr"),
            actual_stderr.as_bytes(),
            &expected_string(case, "stderr"),
        );

        // Report file (`write_report` side effect, Windows CRLF text bytes) or its absence.
        let run_id = case["run"]["id"].as_str().unwrap();
        let reports_dir = home.join("reports");
        let report_path = reports_dir.join(format!("{run_id}.md"));
        match case["report"].as_str() {
            Some(expected_report) => {
                assert!(reports_dir.is_dir(), "{name}: reports dir missing");
                let entries: Vec<String> = fs::read_dir(&reports_dir)
                    .unwrap()
                    .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                    .collect();
                assert_eq!(
                    entries,
                    vec![format!("{run_id}.md")],
                    "{name}: report files"
                );
                let actual = fs::read(&report_path).unwrap();
                assert_bytes(&format!("{name} report"), &actual, expected_report);
            }
            None => {
                assert!(
                    !report_path.exists(),
                    "{name}: unexpected report {}",
                    report_path.display()
                );
                if reports_dir.is_dir() {
                    assert_eq!(
                        fs::read_dir(&reports_dir).unwrap().count(),
                        0,
                        "{name}: reports"
                    );
                }
            }
        }

        // Stored run row: deterministic id/clock, question/kind, status, result JSON and errors.
        let mut store = store::Store::new(&home).unwrap();
        let run_count = store.list_runs().unwrap().as_array().unwrap().len();
        assert_eq!(
            run_count,
            case["run_count"].as_u64().unwrap() as usize,
            "{name}: run count"
        );
        let run = store.get_run(run_id).unwrap();
        assert_eq!(run["id"], case["run"]["id"], "{name}: run id");
        assert_eq!(run["question"], case["run"]["question"], "{name}: question");
        assert_eq!(run["kind"], case["run"]["kind"], "{name}: kind");
        assert_eq!(run["status"], case["run"]["status"], "{name}: status");
        assert_eq!(
            run["created_at"], case["run"]["created_at"],
            "{name}: created_at"
        );
        assert_eq!(
            run["updated_at"], case["run"]["updated_at"],
            "{name}: updated_at"
        );
        assert_eq!(run["events"], serde_json::json!([]), "{name}: events");
        assert_eq!(
            run["experiments"],
            serde_json::json!([]),
            "{name}: experiments"
        );
        assert_eq!(run["result"], case["run"]["result"], "{name}: result JSON");
        if let Some(snapshot_id) = case["snapshot_id"].as_str() {
            let snapshot = store.get_snapshot(snapshot_id).unwrap();
            assert!(snapshot.is_object(), "{name}: snapshot payload");
        }
        store.close().unwrap();
    }
}

#[test]
fn fixture_documents_are_self_describing() {
    // Health check: every referenced fixture parses under the same schema the binary expects and
    // the shared `_base-*` files are only reached through `extends`.
    let root = manifest_dir();
    let golden_path = root.join("tests").join("golden").join("plan-commands.json");
    let document: Value = serde_json::from_str(&fs::read_to_string(&golden_path).unwrap()).unwrap();
    let fixture_dir = root
        .join("tests")
        .join(document["fixture_dir"].as_str().unwrap());
    for case in document["cases"].as_array().unwrap() {
        let path = fixture_dir.join(case["fixture"].as_str().unwrap());
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            value["schema"],
            "qagent/app-plan-fixture@1",
            "{}",
            path.display()
        );
        assert!(
            value["store"]["run_ids"]
                .as_array()
                .is_some_and(|ids| ids.len() == 1),
            "{}: per-case fixture must pin one run id",
            path.display()
        );
    }
    for base in ["_base-rebalance.json", "_base-wait.json"] {
        let value: Value =
            serde_json::from_str(&fs::read_to_string(fixture_dir.join(base)).unwrap()).unwrap();
        assert_eq!(value["schema"], "qagent/app-plan-fixture@1", "{base}");
    }
    assert!(
        fixture_dir.join("review.db").is_file(),
        "missing archived-plan DB fixture"
    );
}
