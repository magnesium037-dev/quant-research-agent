//! Offline golden test: the scenario driver must reproduce, byte for byte, the compact JSON
//! produced by the original Python implementation (`tests/golden/scenarios.expected.json`,
//! written by `tests/differential.py --write-golden`). No Python or network is needed here.

use std::process::Command;

#[test]
fn scenario_driver_matches_python_golden_bytes() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let fixtures = format!("{dir}/tests/fixtures/scenarios.json");
    let expected_path = format!("{dir}/tests/golden/scenarios.expected.json");
    let expected = std::fs::read_to_string(&expected_path)
        .unwrap_or_else(|e| panic!("read {expected_path}: {e}"));
    let output = Command::new(env!("CARGO_BIN_EXE_planning-driver"))
        .arg(&fixtures)
        .output()
        .expect("run planning-driver");
    assert!(
        output.status.success(),
        "driver failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual = String::from_utf8(output.stdout).expect("driver stdout is UTF-8");
    assert_eq!(
        actual.trim_end_matches(['\r', '\n']),
        expected.trim_end_matches(['\r', '\n']),
        "Rust scenario output differs from the Python golden file"
    );
    // Basic shape guard: the golden file is a JSON array of cases with name/calls/ok-or-error.
    let parsed: serde_json::Value = serde_json::from_str(expected.trim()).expect("golden JSON");
    let cases = parsed.as_array().expect("golden array");
    assert!(
        cases.len() >= 100,
        "golden should cover the full scenario set"
    );
    assert!(cases
        .iter()
        .all(|c| c.get("name").is_some() && c.get("calls").is_some()));
    assert!(cases.iter().any(|c| c.get("ok").is_some()));
    assert!(cases.iter().any(|c| c.get("error").is_some()));
}
