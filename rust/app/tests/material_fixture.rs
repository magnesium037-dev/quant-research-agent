//! Offline remote-material fixture checks for `ask`: every case runs the built `qagent.exe`
//! with `QAGENT_APP_FIXTURE` pointing at `tests/fixtures/materials/<case>.json`.
//!
//! The fixtures carry a `materials` block (`port` 38471 + URL→response routes). The app
//! starts its loopback fixture server, injects a `qagent_materials::Materials` instance
//! (`IpPolicy::allow_loopback_for_tests` + host→127.0.0.1 resolver), and the dispatcher's
//! injected `MaterialReader` runs the real `_fetch`/`_parse` code. The model responses are
//! scripted (`read_material` tool call + final answer); no network, no real model and no
//! Python are used.
//!
//! Cases: the 9 C10 error paths (the `_parse` 10 MB path through an authorized local
//! 10 MiB+1 file, since `_fetch` caps remote bodies at 10 MiB) + remote TXT/HTML success.
//! The same fixtures are the templates for recording app cases (`rust/app-cases`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;
use store::Store;

static NEXT: AtomicU64 = AtomicU64::new(0);
/// Fixture URLs embed the fixed fixture port 38471, so the two tests in this binary must
/// not run qagent processes that bind it at the same time.
static PORT_LOCK: Mutex<()> = Mutex::new(());

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "qagent-app-material-{}-{}",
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

/// (fixture/case name, extra argv, expected `read_material` error; `None` = success).
const REMOTE_CASES: &[(&str, &[&str], Option<&str>)] = &[
    (
        "ask-material-remote-gzip",
        &[],
        Some("Compressed transfer unsupported; request an uncompressed document"),
    ),
    (
        "ask-material-remote-size-header",
        &[],
        Some("Document exceeds 10 MB limit"),
    ),
    (
        "ask-material-remote-size-stream",
        &[],
        Some("Document exceeds 10 MB limit"),
    ),
    (
        "ask-material-remote-redirect-missing",
        &[],
        Some("Missing redirect target or too many redirects"),
    ),
    (
        "ask-material-remote-redirect-chain",
        &[],
        Some("Missing redirect target or too many redirects"),
    ),
    (
        "ask-material-remote-http-404",
        &[],
        Some("Document unavailable: HTTP 404"),
    ),
    (
        "ask-material-remote-pdf-text-limit",
        &[],
        Some("Extracted PDF exceeds text limit"),
    ),
    (
        "ask-material-remote-html-no-paragraphs",
        &[],
        Some("No readable HTML paragraphs; page may require login or JavaScript"),
    ),
    (
        "ask-material-remote-unsupported",
        &[],
        Some("Unsupported document type; use HTML, TXT, Markdown or text PDF"),
    ),
    (
        "ask-material-local-size-limit",
        &["--file", "huge.txt"],
        Some("Document exceeds 10 MB limit"),
    ),
];

struct Outcome {
    code: i32,
    stdout: String,
    report: String,
}

fn run_case(name: &str, extra: &[&str], root: &Path) -> Outcome {
    let case_dir = root.join("case");
    let home = root.join("home");
    let _ = fs::remove_dir_all(&case_dir);
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&case_dir).unwrap();
    if name == "ask-material-local-size-limit" {
        // The only app-level path to `_parse`'s 10 MB check: an authorized local file one
        // byte over the limit (`_fetch` caps remote bodies first).
        fs::write(case_dir.join("huge.txt"), vec![b'a'; 10 * 1024 * 1024 + 1]).unwrap();
    }
    let fixture = manifest_dir()
        .join("tests")
        .join("fixtures")
        .join("materials")
        .join(format!("{name}.json"));
    assert!(fixture.is_file(), "missing fixture {}", fixture.display());
    let fallback = root.join("fallback.log");
    let mut command = Command::new(env!("CARGO_BIN_EXE_qagent"));
    command.current_dir(&case_dir);
    for key in [
        "LLM_API_KEY",
        "LLM_MODEL",
        "LLM_BASE_URL",
        "FEISHU_APP_SECRET",
        "RUST_ANYTHING_MODE",
    ] {
        command.env_remove(key);
    }
    command.env("QAGENT_APP_FIXTURE", &fixture);
    command.env(
        "QAGENT_CONFIG",
        manifest_dir().parent().unwrap().join("missing-config.json"),
    );
    command.env("QAGENT_HOME", &home);
    command.env("RUST_ANYTHING_FALLBACK_LOG", &fallback);
    command.arg("ask").arg("看看材料");
    for arg in extra {
        command.arg(arg);
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let output = command.output().expect("run qagent");
    let fallback_text = fs::read_to_string(&fallback).unwrap_or_default();
    assert!(
        fallback_text.is_empty(),
        "{name}: unexpectedly fell back to the original: {fallback_text}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(stderr, "", "{name}: stderr mismatch");
    let report_path = home.join("reports").join(format!("run-{name}.md"));
    let report = fs::read_to_string(&report_path).unwrap_or_default();
    assert!(
        !report.is_empty(),
        "{name}: report file missing at {}",
        report_path.display()
    );

    let mut store = Store::new(&home).expect("open fixture store");
    let runs = store.list_runs().expect("list runs");
    let rows = runs.as_array().expect("run rows");
    assert_eq!(rows.len(), 1, "{name}: expected exactly one run");
    let run_id = format!("run-{name}");
    assert_eq!(rows[0]["id"], run_id.as_str(), "{name}: run id");
    let run = store.get_run(run_id.clone()).expect("get run");
    assert_eq!(run["kind"], "research", "{name}: run kind");
    drop(store);
    Outcome {
        code: output.status.code().unwrap_or(-1),
        stdout,
        report,
    }
}

fn assert_error_case(name: &str, message: &str, outcome: &Outcome, run: &Value) {
    assert_eq!(outcome.code, 1, "{name}: exit code");
    assert_eq!(run["status"], "partial", "{name}: run status");
    assert_eq!(run["result"]["status"], "partial", "{name}: result status");
    let line = format!("- read_material: {message}");
    assert!(
        outcome.stdout.contains(&line),
        "{name}: stdout missing {line:?}\n{}",
        outcome.stdout
    );
    let run_line = format!("运行: run-{name} | partial |");
    assert!(
        outcome.stdout.contains(&run_line),
        "{name}: stdout missing {run_line:?}\n{}",
        outcome.stdout
    );
    assert!(
        outcome.report.contains(message),
        "{name}: report missing {message:?}"
    );
    assert!(
        run["result"]["sources"]
            .as_object()
            .is_some_and(|sources| sources.is_empty()),
        "{name}: failed read must not mint sources"
    );
}

#[test]
fn ask_remote_material_fixture_runs_real_fetch_and_parse_offline() {
    let _guard = PORT_LOCK.lock().unwrap();
    for (name, extra, expected) in REMOTE_CASES {
        let temp = TempDir::new();
        let outcome = run_case(name, extra, &temp.0);
        let mut store = Store::new(temp.0.join("home")).expect("reopen store");
        let run = store
            .get_run(format!("run-{name}"))
            .expect("run row present");
        drop(store);
        match expected {
            Some(message) => assert_error_case(name, message, &outcome, &run),
            None => {
                // Success cases: `text-ok` / `html-ok`.
                assert_eq!(outcome.code, 0, "{name}: exit code");
                assert_eq!(run["status"], "completed", "{name}: run status");
                assert!(
                    outcome
                        .stdout
                        .contains(&format!("运行: run-{name} | completed |")),
                    "{name}: stdout missing completed line\n{}",
                    outcome.stdout
                );
                let (url, title) = if *name == "ask-material-remote-text-ok" {
                    ("http://materials.fixture.test:38471/note.txt", "note.txt")
                } else {
                    (
                        "http://materials.fixture.test:38471/page.html",
                        "Fixture Page",
                    )
                };
                let source = &run["result"]["sources"]["S1"];
                assert_eq!(source["url"], url, "{name}: source url");
                assert_eq!(source["title"], title, "{name}: source title");
                assert_eq!(
                    source["source_type"], "external_material",
                    "{name}: source type"
                );
                assert_eq!(source["tool"], "read_material", "{name}: source tool");
                assert_eq!(
                    source["source"], url,
                    "{name}: parsed envelope source is the final URL"
                );
                let link = format!("[{title}](<{url}>)");
                assert!(
                    outcome.stdout.contains(&link),
                    "{name}: stdout missing source link {link:?}\n{}",
                    outcome.stdout
                );
                assert!(
                    outcome.report.contains("## 来源记录"),
                    "{name}: report missing source record"
                );
                assert!(
                    run["result"]["report"]
                        .as_str()
                        .is_some_and(|report| report.contains("[S1]")),
                    "{name}: report must cite the remote source"
                );
            }
        }
    }
}

#[test]
fn ask_remote_material_fixture_success_content_matches_fixture_bodies() {
    let _guard = PORT_LOCK.lock().unwrap();
    // The success cases' parsed paragraphs come from the fixture bodies through the real
    // `_parse` (HTML title + visible paragraphs; TXT double-newline paragraphs).
    let temp = TempDir::new();
    let text = run_case("ask-material-remote-text-ok", &[], &temp.0);
    assert!(
        text.stdout
            .contains("已通过 read_material 读取远程材料 [S1]")
    );
    let report = text.report;
    // Source record carries the final URL and paragraph metadata; no URL leaks into prose.
    assert!(report.contains("note.txt"));
    assert!(report.contains("http://materials.fixture.test:38471/note.txt"));

    let temp = TempDir::new();
    let html = run_case("ask-material-remote-html-ok", &[], &temp.0);
    assert!(html.report.contains("Fixture Page"));
    assert!(
        html.report
            .contains("http://materials.fixture.test:38471/page.html")
    );
    // `html_ok` has 3 extracted paragraphs (h1 + 2 p); all register as sources.
    assert!(html.report.contains("[S3]"), "{}", html.report);
}
