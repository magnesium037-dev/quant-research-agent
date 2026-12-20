//! Golden parity: `tests/golden/expected.jsonl` is the exact compact Python-compatible JSON
//! produced by the original `qagent.backtest` (real `Store` in a temporary SQLite dir, real
//! vectorbt 0.28.5, patched offline calendar/history and injected `datetime.now`) for
//! `tests/fixtures/cases.json` (regenerate with `tests/differential.py --write-golden`).
//! Running the same cases through the Rust `backtest-driver` must match it byte for byte.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn run_driver(input: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_backtest-driver"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn backtest-driver");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write fixture");
    let output = child.wait_with_output().expect("driver output");
    assert!(
        output.status.success(),
        "driver failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf-8 stdout")
}

#[test]
fn fixture_outputs_match_python_golden_byte_for_byte() {
    let cases_text =
        fs::read_to_string(crate_dir().join("tests/fixtures/cases.json")).expect("cases fixture");
    let golden_text =
        fs::read_to_string(crate_dir().join("tests/golden/expected.jsonl")).expect("python golden");
    let expected_lines: Vec<&str> = golden_text.lines().collect();
    let rust_text = run_driver(&cases_text);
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
    assert_eq!(
        rust_text,
        format!("{}\n", expected_lines.join("\n")),
        "trailing bytes must match"
    );

    // Coverage assertions so a shrunk fixture/golden cannot pass silently.
    let cases: Value = serde_json::from_str(&cases_text).expect("cases JSON");
    let cases = cases["cases"].as_array().expect("case array");
    assert_eq!(cases.len(), 71, "fixture case count");
    let mut kind_counts = BTreeMap::<String, usize>::new();
    for case in cases {
        *kind_counts
            .entry(case["kind"].as_str().expect("kind").to_string())
            .or_default() += 1;
    }
    assert_eq!(kind_counts.get("simulate"), Some(&11));
    assert_eq!(kind_counts.get("split"), Some(&1));
    assert_eq!(kind_counts.get("run"), Some(&59));
    for scenario in [
        "sim_shared_cash_next_open_sell_before_buy_and_cost",
        "sim_gap_uses_prior_close_quantity_and_partial_fill",
        "run_short_week_negative_momentum",
        "run_lookback_20_tie_break",
        "run_lookback_60_tie_break",
        "run_lookback_120_tie_break",
        "run_public_no_store",
        "run_public_store_repeat",
        "run_insufficient_warmup_store_failed",
    ] {
        assert!(
            expected_lines
                .iter()
                .any(|line| line.contains(&format!("\"name\":\"{scenario}\""))),
            "missing scenario {scenario}"
        );
    }
    assert!(
        expected_lines
            .iter()
            .any(|line| line.contains("\"error\":{\"class\":\"ZeroDivisionError\"")),
        "single-row simulate division-by-zero error"
    );
    assert!(
        expected_lines
            .iter()
            .any(|line| line.contains("\"error\":{\"class\":\"OverflowError\"")),
        "huge initial_cash overflow error"
    );
    assert!(
        expected_lines
            .iter()
            .any(|line| line.contains("\"holdout_previously_viewed\":true")),
        "repeat-holdout viewed flag"
    );
    assert!(
        expected_lines.iter().any(|line| line.contains(
            "\"snapshot_id\":\"307fd393074ca19d07a1ef27353929a89f4341c2785336a4c452c7c1aadace91\""
        )),
        "compact store snapshot hash"
    );
    assert!(
        expected_lines.iter().any(|line| line.contains(
            "\"snapshot_id\":\"2b6c3dfc962b7395c4052c9a9e840bafcea7a4d65702c8629f062929e4bf335e\""
        )),
        "default-separator no-store snapshot hash"
    );
    assert!(
        expected_lines
            .iter()
            .any(|line| line.contains("\"name\":\"run_failure_after_snapshot_momentum_overflow_store\"")
                && line.contains("\"snapshot_id\":\"be22c599fde08ec22d63cd3870dd6584bf4dbf86f08998bf1837ae4bbf9e2431\"")),
        "failure after snapshot keeps snapshot_id"
    );
    let store_snapshots = expected_lines
        .iter()
        .filter(|line| line.contains("\"store_snapshots\":[\""))
        .count();
    assert!(
        store_snapshots >= 5,
        "store snapshot coverage: {store_snapshots}"
    );
}

#[test]
fn driver_output_is_deterministic() {
    let cases_text =
        fs::read_to_string(crate_dir().join("tests/fixtures/cases.json")).expect("cases fixture");
    assert_eq!(run_driver(&cases_text), run_driver(&cases_text));
}
