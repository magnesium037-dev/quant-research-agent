//! Python-free golden replay of the 45 differential scenarios.
//!
//! `tests/golden/expected.jsonl` and `tests/golden/scenarios.json` are written by
//! `tests/differential.py --write-golden` from the original Python implementation; this
//! test runs the offline `agent-driver` and compares its observations byte for byte.

use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn golden_observations_match_byte_for_byte() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let golden = manifest.join("tests").join("golden");
    let scenarios = golden.join("scenarios.json");
    let expected = fs::read_to_string(golden.join("expected.jsonl")).expect("expected.jsonl");
    let root = manifest.parent().and_then(Path::parent).expect("repo root");
    let driver = env!("CARGO_BIN_EXE_agent-driver");
    let output = Command::new(driver)
        .arg(&scenarios)
        .current_dir(root)
        .output()
        .expect("run agent-driver");
    assert!(
        output.status.success(),
        "driver failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // G10: on_progress callback panics are captured silently (no panic-hook stderr).
    assert!(
        output.stderr.is_empty(),
        "driver wrote stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual = String::from_utf8(output.stdout).expect("utf-8 driver output");
    let expected_lines: Vec<&str> = expected.lines().collect();
    let actual_lines: Vec<&str> = actual.lines().collect();
    assert_eq!(
        actual_lines.len(),
        expected_lines.len(),
        "case count: rust {} != python {}",
        actual_lines.len(),
        expected_lines.len()
    );
    for (index, (expected_line, actual_line)) in
        expected_lines.iter().zip(actual_lines.iter()).enumerate()
    {
        if expected_line != actual_line {
            let name = actual_line
                .split("\"name\":\"")
                .nth(1)
                .and_then(|rest| rest.split('"').next())
                .unwrap_or("?");
            panic!(
                "case #{index} ({name}) differs:\n  python({} bytes): {:.400}\n  rust  ({} bytes): {:.400}",
                expected_line.len(),
                expected_line,
                actual_line.len(),
                actual_line
            );
        }
    }
    assert_eq!(
        actual, expected,
        "byte-level differences after line compare"
    );
}
