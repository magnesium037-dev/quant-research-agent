//! End-to-end checks of the store-backed front-door commands against golden outputs
//! recorded from the original Python CLI by `tests/make_store_fixtures.py`.
//!
//! Every case runs the built `qagent.exe` in an isolated temp home (`QAGENT_HOME` is
//! never the user's real home), compares raw stdout/stderr bytes and the exit code, and
//! checks `RUST_ANYTHING_FALLBACK_LOG` stays empty so a handled command cannot silently
//! fall back to Python.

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
            "qagent-app-it-{safe}-{}-{}",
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

fn expected_empty_list() -> &'static [u8] {
    if cfg!(windows) { b"[]\r\n" } else { b"[]\n" }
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

fn base_command(fallback: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_qagent"));
    command.current_dir(manifest_dir());
    command.env("RUST_ANYTHING_FALLBACK_LOG", fallback);
    command.env(
        "QAGENT_CONFIG",
        manifest_dir().join("rust").join("missing-config.json"),
    );
    command.env_remove("RUST_ANYTHING_MODE");
    command.env_remove("RUST_ANYTHING_FALLBACK_JOURNAL");
    command.env_remove("LLM_API_KEY");
    command.env_remove("FEISHU_APP_SECRET");
    command
}

fn assert_no_fallback(name: &str, fallback: &Path) {
    let bytes = fs::read(fallback).unwrap_or_else(|error| {
        panic!("{name}: fallback log was not created (report_fallbacks): {error}")
    });
    assert!(
        bytes.is_empty(),
        "{name}: unexpectedly fell back to the original: {}",
        String::from_utf8_lossy(&bytes)
    );
}

#[test]
fn golden_store_commands_match_original_outputs() {
    let root = manifest_dir();
    let golden_path = root
        .join("tests")
        .join("golden")
        .join("store-commands.json");
    let document: Value = serde_json::from_str(&fs::read_to_string(&golden_path).unwrap()).unwrap();
    assert_eq!(document["schema"], "qagent/app-store-golden@1");
    let fixture = root
        .join("tests")
        .join(document["fixture"].as_str().unwrap());
    assert!(fixture.is_file(), "missing fixture {}", fixture.display());
    let cases = document["cases"].as_array().unwrap();
    assert!(!cases.is_empty());

    for case in cases {
        let name = case["name"].as_str().unwrap();
        let temp = TempDir::new(name);
        let home = temp.0.join("home");
        fs::create_dir_all(&home).unwrap();
        match case["home"].as_str().unwrap() {
            "fixture" => {
                fs::copy(&fixture, home.join("research.db")).unwrap();
            }
            "empty" => assert!(!home.join("research.db").exists(), "{name}: empty home"),
            other => panic!("{name}: unknown home kind {other}"),
        }

        let fallback = temp.0.join("fallback.log");
        let mut command = base_command(&fallback);
        command.env("QAGENT_HOME", &home);
        for argument in case["args"].as_array().unwrap() {
            command.arg(argument.as_str().unwrap());
        }
        for (key, value) in case["env"].as_object().unwrap() {
            match value.as_str() {
                Some(text) => {
                    command.env(key, text);
                }
                None if value.is_null() => {
                    command.env_remove(key);
                }
                _ => panic!("{name}: env {key} must be a string or null"),
            }
        }

        let output = command.output().unwrap();
        let expected_code = case["code"].as_i64().unwrap() as i32;
        assert_eq!(
            output.status.code(),
            Some(expected_code),
            "{name}: exit code"
        );
        assert_bytes(
            &format!("{name} stdout"),
            &output.stdout,
            case["stdout"].as_str().unwrap(),
        );
        assert_bytes(
            &format!("{name} stderr"),
            &output.stderr,
            case["stderr"].as_str().unwrap(),
        );
        assert_no_fallback(name, &fallback);
    }
}

#[test]
fn default_and_relative_qagent_home_are_resolved() {
    // `QAGENT_HOME` unset -> `Path.home() / ".qagent"`; USERPROFILE is pointed at the
    // temp profile so the real user home is never touched.
    let temp = TempDir::new("default-home");
    let profile = temp.0.join("profile");
    fs::create_dir_all(&profile).unwrap();
    let fallback = temp.0.join("fallback-default.log");
    let mut command = base_command(&fallback);
    command.current_dir(&temp.0);
    command.args(["runs", "list"]);
    command.env_remove("QAGENT_HOME");
    command.env("USERPROFILE", &profile);
    command.env_remove("HOMEDRIVE");
    command.env_remove("HOMEPATH");
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, expected_empty_list());
    assert!(output.stderr.is_empty());
    assert!(profile.join(".qagent").join("research.db").is_file());
    assert_no_fallback("default-home", &fallback);

    // `~` in `QAGENT_HOME` expands through USERPROFILE just like `Path.expanduser()`.
    let fallback = temp.0.join("fallback-tilde.log");
    let mut command = base_command(&fallback);
    command.current_dir(&temp.0);
    command.args(["memory", "list"]);
    command.env("QAGENT_HOME", "~/qa-home");
    command.env("USERPROFILE", &profile);
    command.env_remove("HOMEDRIVE");
    command.env_remove("HOMEPATH");
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, expected_empty_list());
    assert!(output.stderr.is_empty());
    assert!(profile.join("qa-home").join("research.db").is_file());
    assert_no_fallback("tilde-home", &fallback);

    // Relative `QAGENT_HOME` is resolved against the working directory, and the missing
    // directory and schema are created by `Store::new` just like the original.
    let temp = TempDir::new("relative-home");
    let work = temp.0.join("nested").join("work");
    fs::create_dir_all(&work).unwrap();
    let fallback = temp.0.join("fallback-relative.log");
    let mut command = base_command(&fallback);
    command.current_dir(&work);
    command.args(["memory", "pending"]);
    command.env("QAGENT_HOME", "nested-home");
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, expected_empty_list());
    assert!(output.stderr.is_empty());
    assert!(work.join("nested-home").join("research.db").is_file());
    assert_no_fallback("relative-home", &fallback);
}
