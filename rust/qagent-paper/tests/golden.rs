//! Offline byte-golden test: replays `paper-driver` over the synthetic scenarios and compares
//! every normalized line to the Python-generated `tests/golden/scenarios.expected.jsonl`
//! (no Python needed at test time).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use qagent_paper::Json;

fn normalize(value: Json, home: &str) -> Json {
    match value {
        Json::Str(text) => Json::Str(text.replace(home, "<HOME>")),
        Json::Array(items) => Json::Array(items.into_iter().map(|i| normalize(i, home)).collect()),
        Json::Object(entries) => Json::Object(
            entries
                .into_iter()
                .map(|(key, value)| (key, normalize(value, home)))
                .collect(),
        ),
        other => other,
    }
}

#[test]
fn golden_lines_match_python_output_byte_for_byte() {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fixtures = crate_dir.join("tests/fixtures/scenarios.json");
    let golden_path = crate_dir.join("tests/golden/scenarios.expected.jsonl");
    let golden = fs::read_to_string(&golden_path).expect("golden file");
    let workdir = std::env::temp_dir().join(format!("qagent-paper-golden-{}", std::process::id()));
    let _ = fs::remove_dir_all(&workdir);
    fs::create_dir_all(&workdir).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_paper-driver"))
        .arg(&fixtures)
        .arg(&workdir)
        .output()
        .expect("run paper-driver");
    assert!(
        output.status.success(),
        "driver failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let mut lines = Vec::new();
    for (index, line) in stdout.lines().enumerate() {
        let parsed = Json::parse(line).unwrap_or_else(|error| panic!("line {index}: {error}"));
        let home = parsed
            .get_str("home")
            .unwrap_or_else(|| panic!("line {index} has no home"))
            .to_string();
        lines.push(normalize(parsed, &home).dumps());
    }
    let golden_lines: Vec<&str> = golden.lines().collect();
    assert_eq!(lines.len(), golden_lines.len(), "line count");
    for (index, (actual, expected)) in lines.iter().zip(&golden_lines).enumerate() {
        assert_eq!(
            actual, expected,
            "golden mismatch at line {index}\nactual:   {actual}\nexpected: {expected}"
        );
    }
    let joined: String = lines.iter().map(|line| format!("{line}\n")).collect();
    assert_eq!(
        joined.len(),
        golden.len(),
        "normalized output bytes must equal golden bytes"
    );
    let _ = fs::remove_dir_all(&workdir);
}
