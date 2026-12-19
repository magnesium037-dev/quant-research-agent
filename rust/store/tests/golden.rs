//! Golden parity: `tests/golden/scenarios.expected.json` is the exact compact JSON the
//! original Python `Store` produced for `tests/fixtures/scenarios.json` under deterministic
//! ids and clock (regenerate with `tests/differential.py --write-golden`). Running the same
//! scenarios through Rust and matching it byte for byte covers return values, error
//! class+text, dict key order, Python float text, timestamps, SQLite schema text and rows.

use std::fs;
use std::path::Path;

use serde_json::Value;
use store::{pyjson, scenario};

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn load_scenarios() -> Value {
    let text = fs::read_to_string(crate_dir().join("tests/fixtures/scenarios.json"))
        .expect("scenario fixture");
    serde_json::from_str(&text).expect("scenario JSON")
}

#[test]
fn scenario_outputs_match_python_golden_byte_for_byte() {
    let scenarios = load_scenarios();
    let output = scenario::run_all(&scenarios).expect("run scenarios");
    let text = pyjson::display(&output, false).expect("display output");
    let golden = fs::read_to_string(crate_dir().join("tests/golden/scenarios.expected.json"))
        .expect("python golden");
    let expected = golden.trim_end_matches(['\r', '\n']);
    if text != expected {
        let at = text
            .bytes()
            .zip(expected.bytes())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| text.len().min(expected.len()));
        let start = at.saturating_sub(120);
        let end = (at + 200).min(text.len().max(expected.len()));
        panic!(
            "first difference at byte {at}: rust={:?} python={:?}",
            text.get(start..end.min(text.len())),
            expected.get(start..end.min(expected.len()))
        );
    }
    let list = output.as_array().expect("output array");
    assert_eq!(list.len(), 11, "scenarios");
    let steps: usize = list
        .iter()
        .map(|item| item["steps"].as_array().map(Vec::len).unwrap_or(0))
        .sum();
    assert_eq!(steps, 235, "steps");
    let mut errors = 0usize;
    for item in list {
        assert!(item["dump"].is_object(), "{} has a DB dump", item["name"]);
        errors += item["steps"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|step| step["result"].get("error").is_some())
            .count();
    }
    assert!(errors >= 30, "error paths exercised: {errors}");
}

#[test]
fn scenarios_are_deterministic() {
    let scenarios = load_scenarios();
    let first = scenario::run_all(&scenarios).unwrap();
    let second = scenario::run_all(&scenarios).unwrap();
    assert_eq!(
        pyjson::display(&first, false).unwrap(),
        pyjson::display(&second, false).unwrap()
    );
}

#[test]
fn golden_covers_every_store_method() {
    let scenarios = load_scenarios();
    let called: Vec<String> = scenarios
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|scenario| scenario["steps"].as_array().unwrap())
        .filter(|step| step["op"] == "call")
        .filter_map(|step| step["method"].as_str().map(str::to_owned))
        .collect();
    for method in [
        "memory_add",
        "memory_list",
        "memory_edit",
        "memory_delete",
        "memory_approve",
        "memory_reject",
        "create_run",
        "event",
        "finish_run",
        "list_runs",
        "get_run",
        "save_snapshot",
        "get_snapshot",
        "record_experiment",
        "channel_binding",
        "channel_binding_list",
        "pairing_request",
        "pairing_list",
        "pairing_decide",
        "channel_session",
        "channel_session_set",
        "channel_unbind",
        "close",
    ] {
        assert!(
            called.iter().any(|name| name == method),
            "golden calls `{method}`"
        );
    }
}
