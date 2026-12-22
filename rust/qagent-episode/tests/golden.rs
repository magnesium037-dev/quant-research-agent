//! Offline byte-golden test: replays `episode-driver` over the synthetic scenarios and
//! compares every normalized canonical JSON line to the Python-generated
//! `tests/golden/scenarios.expected.jsonl` (no Python needed at test time).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use qagent_paper::Json;

fn normalize_ids(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let is_hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
        if is_hex(bytes[index]) {
            let start = index;
            while index < bytes.len() && is_hex(bytes[index]) {
                index += 1;
            }
            let run = &bytes[start..index];
            if run.len() == 32 {
                out.extend_from_slice(b"<ID>");
            } else {
                out.extend_from_slice(run);
            }
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).expect("utf8")
}

fn normalize(value: Json, home: &str) -> Json {
    match value {
        Json::Str(text) => {
            let replaced = text
                .replace(&home.replace('\\', "\\\\"), "<HOME>")
                .replace(home, "<HOME>")
                .replace(&home.replace('\\', "/"), "<HOME>");
            Json::Str(normalize_ids(&replaced))
        }
        Json::Array(items) => Json::Array(
            items
                .into_iter()
                .map(|item| normalize(item, home))
                .collect(),
        ),
        Json::Object(entries) => Json::Object(
            entries
                .into_iter()
                .map(|(key, item)| (key, normalize(item, home)))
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
    // Normalise CRLF so a fresh checkout with `core.autocrlf=true` still passes: the
    // comparison is over logical lines and LF-normalised bytes.
    let golden = fs::read_to_string(&golden_path)
        .expect("golden file")
        .replace("\r\n", "\n");
    let workdir =
        std::env::temp_dir().join(format!("qagent-episode-golden-{}", std::process::id()));
    let _ = fs::remove_dir_all(&workdir);
    let root = crate_dir.join("..").join("..");
    let output = Command::new(env!("CARGO_BIN_EXE_episode-driver"))
        .arg(&fixtures)
        .arg(&workdir)
        .current_dir(&root)
        .output()
        .expect("run episode-driver");
    assert!(
        output.status.success(),
        "driver failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let mut lines = Vec::new();
    for (index, line) in stdout.lines().enumerate() {
        let parsed = Json::parse(line).unwrap_or_else(|error| panic!("line {index}: {error}"));
        let scenario = parsed
            .get_str("scenario")
            .unwrap_or_else(|| panic!("line {index} has no scenario"))
            .to_string();
        let home = workdir.join(&scenario).to_string_lossy().to_string();
        lines.push(normalize(parsed, &home).canonical());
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
