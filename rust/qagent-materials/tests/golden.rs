//! Offline golden differential: runs the Rust `_parse` port against outcomes frozen from
//! the original Python `materials._parse` (`tests/golden/parse_cases.json`).

use qagent_materials::{Limits, Materials, Options};
use serde_json::Value;
use std::path::PathBuf;

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join("parse_cases.json")
}

fn build_limits(raw: &Value) -> Limits {
    let mut limits = Limits::default();
    if let Some(v) = raw.get("max_bytes").and_then(Value::as_u64) {
        limits.max_bytes = v as usize;
    }
    if let Some(v) = raw.get("max_text").and_then(Value::as_u64) {
        limits.max_text = v as usize;
    }
    limits
}

fn normalize_ok(mut value: Value) -> Value {
    if let Some(obj) = value.as_object_mut() {
        if let Some(fetched) = obj.get("fetched_at").and_then(Value::as_str) {
            if fetched == "<fetched_at>" {
                return value;
            }
            let valid = fetched.len() >= 25
                && fetched.ends_with("+00:00")
                && fetched.chars().nth(10) == Some('T');
            assert!(valid, "unexpected fetched_at shape: {fetched}");
        }
        obj.insert("fetched_at".into(), Value::String("<fetched_at>".into()));
    }
    value
}

#[test]
fn parse_golden_matches_python() {
    let raw = std::fs::read_to_string(golden_path()).expect(
        "missing tests/golden/parse_cases.json; run tests/make_goldens.py with the repo venv",
    );
    let records: Vec<Value> = serde_json::from_str(&raw).expect("golden JSON");
    assert!(
        records.len() >= 50,
        "expected a broad parse corpus, got {}",
        records.len()
    );
    let mut mismatches = Vec::new();
    for record in &records {
        let name = record["name"].as_str().unwrap();
        let body: Vec<u8> = record["body"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as u8)
            .collect();
        let limits = build_limits(&record["limits"]);
        let options = Options {
            limits,
            ..Options::default()
        };
        let materials = Materials::with_options(options);
        let actual = materials.parse(
            &body,
            record["content_type"].as_str().unwrap(),
            record["location"].as_str().unwrap(),
        );
        let expected = &record["expected"];
        match (actual, expected.get("ok")) {
            (Ok(doc), Some(expected_ok)) => {
                let actual_json = normalize_ok(serde_json::to_value(doc).unwrap());
                let expected_json = normalize_ok(expected_ok.clone());
                if actual_json != expected_json {
                    mismatches.push(format!(
                        "{name}: OK payload mismatch\n  expected: {expected_json}\n  actual:   {actual_json}"
                    ));
                }
            }
            (Err(err), None) => {
                let expected_agent = expected["error"]["agent"].as_str().unwrap();
                let expected_kind = expected["error"]["kind"].as_str().unwrap();
                let actual_kind = match err.kind() {
                    qagent_materials::ErrorKind::Value => "value",
                    qagent_materials::ErrorKind::Timeout => "timeout",
                    qagent_materials::ErrorKind::Other => "other",
                };
                if err.agent_message() != expected_agent || actual_kind != expected_kind {
                    mismatches.push(format!(
                        "{name}: error mismatch\n  expected: {expected_kind}: {expected_agent}\n  actual:   {actual_kind}: {}",
                        err.agent_message()
                    ));
                }
            }
            (Ok(doc), None) => mismatches.push(format!(
                "{name}: expected error {expected:?}, got ok with {} items",
                doc.items.len()
            )),
            (Err(err), Some(_)) => mismatches.push(format!(
                "{name}: expected ok, got error {}: {}",
                err.type_name(),
                err.message()
            )),
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of {} parse cases differ:\n{}",
        mismatches.len(),
        records.len(),
        mismatches.join("\n---\n")
    );
    println!(
        "{} parse golden cases matched Python exactly",
        records.len()
    );
}
