//! Golden parity: `tests/golden/expected.jsonl` is the exact Python-compatible compact JSON
//! the original `qagent.strategy` produced for `tests/fixtures/cases.json` (regenerate with
//! `tests/differential.py --write-golden`). Running the same cases through the Rust
//! `strategy-driver` must match it byte for byte: return values, dict insertion order,
//! rank-row field order, CPython float text, `NaN` tokens, and error class + exact text.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn fixture_outputs_match_python_golden_byte_for_byte() {
    let cases_text =
        fs::read_to_string(crate_dir().join("tests/fixtures/cases.json")).expect("cases fixture");
    let golden_text =
        fs::read_to_string(crate_dir().join("tests/golden/expected.jsonl")).expect("python golden");
    let expected_lines: Vec<&str> = golden_text.lines().collect();

    let mut child = Command::new(env!("CARGO_BIN_EXE_strategy-driver"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn strategy-driver");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(cases_text.as_bytes())
        .expect("write fixture");
    let output = child.wait_with_output().expect("driver output");
    assert!(
        output.status.success(),
        "driver failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let rust_text = String::from_utf8(output.stdout).expect("utf-8 stdout");
    let rust_lines: Vec<&str> = rust_text.lines().collect();

    assert_eq!(
        rust_lines.len(),
        expected_lines.len(),
        "line count: rust={} python={}",
        rust_lines.len(),
        expected_lines.len()
    );
    let mut mismatches = 0usize;
    for (index, (expected, actual)) in expected_lines.iter().zip(rust_lines.iter()).enumerate() {
        if expected != actual {
            mismatches += 1;
            if mismatches <= 5 {
                eprintln!("case {index}:\n  python: {expected}\n  rust:   {actual}");
            }
        }
    }
    assert_eq!(
        mismatches,
        0,
        "byte-exact mismatches out of {} lines",
        expected_lines.len()
    );

    // Coverage assertions so an accidentally shrunk fixture/golden cannot pass silently.
    let cases: Value = serde_json::from_str(&cases_text).expect("cases JSON");
    let cases = cases.as_array().expect("case array");
    assert_eq!(cases.len(), 223, "fixture case count");
    let mut function_counts = std::collections::BTreeMap::<String, usize>::new();
    for case in cases {
        let function = case["fn"].as_str().expect("fn");
        *function_counts.entry(function.to_string()).or_default() += 1;
    }
    for function in [
        "validate_calendar",
        "weekly_schedule",
        "rank_momentum",
        "rotation_targets",
        "validate_frame",
    ] {
        assert!(
            function_counts.get(function).copied().unwrap_or(0) >= 15,
            "function coverage: {function} ({function_counts:?})"
        );
    }
    // Output lines may contain Python `NaN` tokens for rotation targets, so count the
    // fixed-shape fields textually instead of parsing every line as strict JSON.
    let mut ok = 0usize;
    let mut error_types = std::collections::BTreeMap::<String, usize>::new();
    for line in &expected_lines {
        if line.contains("\"ok\":false") {
            for class in ["ValueError", "OverflowError", "KeyError", "IndexError"] {
                if line.contains(&format!("\"error\":{{\"type\":\"{class}\"")) {
                    *error_types.entry(class.to_string()).or_default() += 1;
                }
            }
        } else {
            assert!(
                line.contains("\"ok\":true"),
                "malformed result line: {line}"
            );
            ok += 1;
        }
    }
    assert_eq!(ok, 100, "ok results");
    assert_eq!(expected_lines.len() - ok, 123, "error results");
    for class in ["ValueError", "OverflowError", "KeyError", "IndexError"] {
        assert!(
            error_types.get(class).copied().unwrap_or(0) >= 1,
            "error class coverage: {class} ({error_types:?})"
        );
    }
    assert_eq!(rust_text, format!("{}\n", expected_lines.join("\n")));
}

#[test]
fn driver_output_is_deterministic() {
    let cases_text =
        fs::read_to_string(crate_dir().join("tests/fixtures/cases.json")).expect("cases fixture");
    let run = |input: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_strategy-driver"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn strategy-driver");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(input.as_bytes())
            .expect("write");
        let output = child.wait_with_output().expect("output");
        assert!(output.status.success());
        String::from_utf8(output.stdout).expect("utf-8")
    };
    assert_eq!(run(&cases_text), run(&cases_text));
}
