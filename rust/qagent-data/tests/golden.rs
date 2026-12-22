//! Golden test: runs the offline differential driver against
//! `tests/golden/expected.jsonl` (generated from the original Python implementation by
//! `tests/differential.py --write-golden`) and compares every line byte-for-byte.
//! This test needs no Python and no network.

use std::path::PathBuf;
use std::process::Command;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn golden_outputs_match_the_python_original_byte_for_byte() {
    let golden_path = crate_dir().join("tests/golden/expected.jsonl");
    let golden = std::fs::read_to_string(&golden_path)
        .unwrap_or_else(|error| panic!("read {}: {error}", golden_path.display()));
    let golden_lines: Vec<&str> = golden.lines().filter(|line| !line.is_empty()).collect();
    let driver = env!("CARGO_BIN_EXE_data-driver");
    let output = Command::new(driver)
        .arg("all")
        .output()
        .expect("run data-driver");
    assert!(
        output.status.success(),
        "data-driver failed: {:?}",
        output.status
    );
    let stdout = String::from_utf8(output.stdout).expect("utf8 driver output");
    let rust_lines: Vec<&str> = stdout.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(rust_lines.len(), golden_lines.len(), "case count");
    let mut mismatches = 0usize;
    for (expected, actual) in golden_lines.iter().zip(rust_lines.iter()) {
        if expected != actual {
            mismatches += 1;
            eprintln!("mismatch:\n  py: {expected}\n  rs: {actual}");
        }
    }
    assert_eq!(mismatches, 0, "golden mismatches");
    // The golden file covers all differential cases (28 original + 41 REVIEW cases);
    // errors are expected to be present.
    assert_eq!(golden_lines.len(), 136);
    assert!(golden_lines.iter().any(|line| line.contains("\"error\"")));
    // Byte sizes prove the comparison is on the full payloads, not summaries.
    assert!(
        golden.len() > 200_000,
        "golden unexpectedly small: {}",
        golden.len()
    );
}
