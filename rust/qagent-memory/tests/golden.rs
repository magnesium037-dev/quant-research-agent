//! Golden check: runs the `memory-driver` binary on `tests/fixtures/cases.json` and compares
//! the output byte for byte with `tests/golden/expected.jsonl`, which
//! `tests/differential.py --write-golden` generates from the original `qagent.memory`.
//!
//! This test needs no Python; the live Python<->Rust comparison is `tests/differential.py`.

use std::io::Write;
use std::process::{Command, Stdio};

const FIXTURES: &str = include_str!("fixtures/cases.json");
const GOLDEN: &str = include_str!("golden/expected.jsonl");

#[test]
fn golden_lines_match_original_python_output() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_memory-driver"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn memory-driver");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(FIXTURES.as_bytes())
        .expect("write fixtures");
    let output = child.wait_with_output().expect("wait for memory-driver");
    assert!(
        output.status.success(),
        "memory-driver failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual = String::from_utf8(output.stdout).expect("utf-8 output");
    assert_eq!(
        actual.len(),
        GOLDEN.len(),
        "output byte count differs from golden"
    );
    assert_eq!(actual, GOLDEN, "memory-driver output differs from golden");
}

#[test]
fn golden_covers_every_fixture_case() {
    let cases: serde_json::Value = serde_json::from_str(FIXTURES).expect("fixture JSON");
    let cases = cases.as_array().expect("fixture array");
    let golden_lines: Vec<&str> = GOLDEN.lines().collect();
    assert_eq!(golden_lines.len(), cases.len());
    assert!(
        golden_lines.len() >= 150,
        "case coverage unexpectedly small"
    );
    let mut failures = 0usize;
    let mut exports = 0usize;
    for (case, line) in cases.iter().zip(&golden_lines) {
        let parsed: serde_json::Value = serde_json::from_str(line).expect("golden line JSON");
        assert_eq!(parsed["name"], case["name"], "case order/name mismatch");
        if parsed["ok"] == serde_json::Value::Bool(false) {
            failures += 1;
        }
        if case["fn"] == "export_memory" {
            exports += 1;
        }
    }
    assert!(failures > 0, "fixture should exercise error paths");
    assert!(exports >= 10, "fixture should exercise export scenarios");
    for required in [
        "prepare_memory",
        "export_memory",
        "compact_input",
        "apply_summary",
        "fallback_summary",
    ] {
        assert!(
            cases.iter().any(|case| case["fn"] == required),
            "missing fixture function {required}"
        );
    }
}
