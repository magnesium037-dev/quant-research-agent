//! End-to-end golden checks for `episode status|export|assess ID`.
//!
//! `tests/make_episode_fixtures.py` creates the episode state files with the ORIGINAL Python
//! `qagent.episode` API (synthetic 67-session history, pinned clock/uuid) and records the
//! original `qagent.cli.main` stdout/stderr, exit code and export files (15 cases). This test
//! runs the built `qagent.exe` in isolated temp homes seeded with the same state files, checks
//! that no fallback happens, and compares raw output bytes and export files. No network and no
//! Python are used here.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let safe: String = label
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || ch == '-' {
                    ch
                } else {
                    '-'
                }
            })
            .collect();
        let path = std::env::temp_dir().join(format!(
            "qagent-app-episode-{safe}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn resolved_display(path: &Path) -> String {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = canonical.to_string_lossy().into_owned();
    #[cfg(windows)]
    {
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return rest.to_string();
        }
    }
    text
}

fn assert_bytes(label: &str, actual: &[u8], expected: &str) {
    assert_eq!(
        actual,
        expected.as_bytes(),
        "{label} mismatch\nactual:   {:?}\nexpected: {:?}",
        String::from_utf8_lossy(actual),
        expected
    );
}

fn template_home(text: &str, home: &str) -> String {
    let escaped = home.replace('\\', "\\\\");
    text.replace(&escaped, "{HOME}").replace(home, "{HOME}")
}

#[test]
fn golden_episode_commands_match_original_outputs_and_side_effects() {
    let root = manifest_dir();
    let golden_path = root
        .join("tests")
        .join("golden")
        .join("episode-commands.json");
    let document: Value = serde_json::from_str(&fs::read_to_string(&golden_path).unwrap()).unwrap();
    assert_eq!(document["schema"], "qagent/app-episode-golden@1");
    let fixture_dir = root.join("tests").join("fixtures").join("episode-commands");
    assert!(fixture_dir.is_dir(), "missing {}", fixture_dir.display());
    let cases = document["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 15, "episode golden case count");

    for case in cases {
        let name = case["name"].as_str().unwrap();
        let temp = TempDir::new(name);
        let home = temp.0.join("home");
        fs::create_dir_all(&home).unwrap();
        let state_files = case["state_files"].as_object().unwrap();
        for (relative, source) in state_files {
            let target = home.join(relative);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::copy(fixture_dir.join(source.as_str().unwrap()), &target).unwrap();
        }

        let fallback = temp.0.join("fallback.log");
        let mut command = Command::new(env!("CARGO_BIN_EXE_qagent"));
        command.current_dir(root);
        command.env("QAGENT_HOME", &home);
        command.env(
            "QAGENT_CONFIG",
            root.join("rust").join("missing-config.json"),
        );
        command.env("RUST_ANYTHING_FALLBACK_LOG", &fallback);
        for key in [
            "RUST_ANYTHING_MODE",
            "RUST_ANYTHING_FALLBACK_JOURNAL",
            "LLM_API_KEY",
            "LLM_MODEL",
            "LLM_BASE_URL",
            "FEISHU_APP_SECRET",
            "QAGENT_APP_FIXTURE",
        ] {
            command.env_remove(key);
        }
        for argument in case["args"].as_array().unwrap() {
            command.arg(argument.as_str().unwrap());
        }

        let output = command.output().unwrap();
        let home_text = resolved_display(&home);
        let stdout = template_home(&String::from_utf8_lossy(&output.stdout), &home_text);
        let stderr = template_home(&String::from_utf8_lossy(&output.stderr), &home_text);
        assert_bytes(
            &format!("{name} stdout"),
            stdout.as_bytes(),
            case["stdout"].as_str().unwrap(),
        );
        assert_bytes(
            &format!("{name} stderr"),
            stderr.as_bytes(),
            case["stderr"].as_str().unwrap(),
        );
        assert_eq!(
            output.status.code(),
            case["code"].as_i64().map(|code| code as i32),
            "{name}: exit code"
        );

        let empty = fs::read(&fallback).unwrap_or_else(|error| {
            panic!("{name}: fallback log was not created (report_fallbacks): {error}")
        });
        assert!(
            empty.is_empty(),
            "{name}: unexpectedly fell back to the original: {}",
            String::from_utf8_lossy(&empty)
        );

        let expected_exports: BTreeMap<String, String> = case
            .get("export_files")
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let mut actual_exports: BTreeMap<String, String> = BTreeMap::new();
        let exports = home.join("episode_exports");
        if exports.is_dir() {
            let mut entries: Vec<PathBuf> = fs::read_dir(&exports)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            entries.sort();
            for path in entries {
                if path.is_file() {
                    let name = path.file_name().unwrap().to_string_lossy().into_owned();
                    let bytes = fs::read(&path).unwrap();
                    actual_exports.insert(
                        format!("episode_exports/{name}"),
                        String::from_utf8(bytes).unwrap(),
                    );
                }
            }
        }
        assert_eq!(actual_exports, expected_exports, "{name}: export files");

        // Read-only commands must leave the seeded state files byte-identical.
        for (relative, source) in state_files {
            assert_eq!(
                fs::read(home.join(relative)).unwrap(),
                fs::read(fixture_dir.join(source.as_str().unwrap())).unwrap(),
                "{name}: state file {relative} changed"
            );
        }
    }
}
