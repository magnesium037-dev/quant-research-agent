//! Golden test: runs the offline differential driver against `tests/golden/expected.jsonl`
//! (generated from the original Python implementation plus the OpenAI Python SDK by
//! `tests/differential.py`). Needs no Python and no network.
//!
//! Golden rows keep the input's insertion order and the Python output; this test feeds
//! `{id, op, input}` back to the driver and compares canonical output (keys sorted, NaN
//! tokens allowed). Lines are parsed with the crate's CPython-compatible decoder because
//! outputs may contain `NaN`.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::process::{Command, Stdio};

use serde_json::Value;

fn crate_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn golden_outputs_match_python_original_and_sdk() {
    let golden_path = crate_dir().join("tests/golden/expected.jsonl");
    let golden_text = std::fs::read_to_string(&golden_path)
        .unwrap_or_else(|error| panic!("read {}: {error}", golden_path.display()));
    let rows: Vec<Value> = golden_text
        .split('\n')
        .filter(|line| !line.trim().is_empty())
        .map(|line| qagent_llm::loads(line).expect("golden line json"))
        .collect();
    assert!(
        rows.len() >= 114,
        "golden unexpectedly small: {} rows",
        rows.len()
    );
    let mut by_id: BTreeMap<String, Value> = BTreeMap::new();
    for row in &rows {
        let id = row["id"].as_str().expect("id").to_string();
        by_id.insert(id, row.clone());
    }
    assert!(
        golden_text.len() > 60_000,
        "golden unexpectedly small: {}",
        golden_text.len()
    );
    assert!(rows
        .iter()
        .any(|row| row["output"].to_string().contains("RateLimitError")));

    let driver = env!("CARGO_BIN_EXE_llm-driver");
    let mut child = Command::new(driver)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn llm-driver");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        for row in &rows {
            let mut case = serde_json::Map::new();
            case.insert("id".to_string(), row["id"].clone());
            case.insert("op".to_string(), row["op"].clone());
            case.insert("input".to_string(), row["input"].clone());
            let line = qagent_llm::dumps(
                &Value::Object(case),
                &qagent_llm::DumpOptions::compact_python(),
            )
            .expect("serialize case");
            writeln!(stdin, "{line}").expect("write case");
        }
    }
    let output = child.wait_with_output().expect("wait llm-driver");
    assert!(
        output.status.success(),
        "llm-driver failed: {:?}",
        output.status
    );
    let stdout = String::from_utf8(output.stdout).expect("utf8 driver output");
    let mut mismatches = 0usize;
    let mut seen = 0usize;
    for line in stdout.split('\n').filter(|line| !line.trim().is_empty()) {
        let actual: Value = qagent_llm::loads(line).expect("driver line json");
        let id = actual["id"].as_str().expect("id").to_string();
        let expected = by_id
            .get(&id)
            .unwrap_or_else(|| panic!("unexpected id {id}"));
        let expected_canonical = qagent_llm::canonical(&expected["output"]);
        let actual_canonical = qagent_llm::canonical(&actual["output"]);
        if expected_canonical != actual_canonical {
            mismatches += 1;
            eprintln!("mismatch {id}:\n  py: {expected_canonical}\n  rs: {actual_canonical}");
        }
        seen += 1;
    }
    assert_eq!(seen, rows.len(), "driver line count");
    assert_eq!(mismatches, 0, "golden mismatches");
    assert!(golden_rows_have_probes(&rows));
}

fn golden_rows_have_probes(rows: &[Value]) -> bool {
    rows.iter().any(|row| row["op"] == "probe")
        && rows.iter().any(|row| row["op"] == "nonstream")
        && rows.iter().any(|row| row["op"] == "stream")
        && rows.iter().any(|row| row["op"] == "sse")
}
