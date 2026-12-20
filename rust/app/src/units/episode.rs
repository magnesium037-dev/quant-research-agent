//! `episode status|export|assess ID`: the local, model-free `episode` branches of
//! `src/qagent/cli.py` wired onto the direct `rust/qagent-episode` port.
//!
//! The original opens `home` (`QAGENT_HOME`), calls
//! `episode.observe_episode` / `episode_runner.export_episode` /
//! `trajectory.assess_episode(episode.episode_trajectory(...))`, prints the cleaned value with
//! `output()` and exits 1 only when the result is a dict whose `status` is `partial`/`failed`.
//! Errors follow `cli.main`'s `错误: <clean(detail)>` rule (exit 1). `episode create`/`run`
//! need market data or the agent/episode bridge and stay on the original Python path, as do
//! argparse-owned shapes (missing/extra args, `-`-prefixed IDs, `--`, abbreviations).

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

use qagent_episode::{EpisodeError, Json};
use serde_json::Value;
use store::{Store, StoreError};

use super::commands::{format_error, redaction_keys};
use super::output::{clean_text, render_output, write_stderr, write_stdout};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Status(String),
    Export(String),
    Assess(String),
}

/// Parses one recorded command shape; `None` means "not claimed, run the original".
pub fn parse(command: &str, args: &[OsString]) -> Option<Request> {
    if command != "episode" {
        return None;
    }
    let words: Vec<&str> = args.iter().map(|arg| arg.to_str()).collect::<Option<_>>()?;
    let [action, id] = words.as_slice() else {
        return None;
    };
    if !is_positional(id) {
        return None;
    }
    match *action {
        "status" => Some(Request::Status((*id).to_string())),
        "export" => Some(Request::Export((*id).to_string())),
        "assess" => Some(Request::Assess((*id).to_string())),
        // `create` / `run` are not claimed in this wave.
        _ => None,
    }
}

/// `argparse` treats a lone `-` as a positional value; any other leading dash is option-like.
fn is_positional(word: &str) -> bool {
    word == "-" || !word.starts_with('-')
}

/// `type(exc).__name__` rendered for the `错误:` line: `str(exc)` for `ValueError` (and its
/// `JSONDecodeError`/`UnicodeDecodeError` subclasses) and `FileNotFoundError`, else the class
/// basename (the original's `detail = str(exc) if isinstance(exc, (ValueError, FileNotFoundError))
/// else type(exc).__name__`).
pub fn error_detail(error: &EpisodeError) -> String {
    let class = error.class_name();
    let value_like = matches!(class, "ValueError" | "FileNotFoundError")
        || class.ends_with("JSONDecodeError")
        || class.ends_with("UnicodeDecodeError");
    if value_like {
        error.message().to_string()
    } else {
        class.rsplit('.').next().unwrap_or(class).to_string()
    }
}

fn fail(error: &EpisodeError, keys: &[String]) -> ExitCode {
    write_stderr(&format!("错误: {}", clean_text(&error_detail(error), keys)));
    ExitCode::from(1)
}

fn fail_store(error: &StoreError) -> ExitCode {
    write_stderr(&format_error(error, &redaction_keys()));
    ExitCode::from(1)
}

/// `Json` (office `episode` tree) -> `serde_json::Value` for the shared `output()` renderer.
/// Non-finite floats are rejected with the message `clean()` uses for `allow_nan=False`.
fn json_to_value(value: &Json) -> Result<Value, StoreError> {
    value
        .to_serde()
        .map_err(|_| StoreError::value("Out of range float values are not JSON compliant"))
}

fn print_result(value: &Json, keys: &[String]) -> Option<ExitCode> {
    let rendered = match json_to_value(value).and_then(|item| render_output(&item, keys)) {
        Ok(text) => text,
        Err(error) => return Some(fail_store(&error)),
    };
    write_stdout(&rendered);
    let status = value.get_str("status");
    Some(if matches!(status, Some("partial") | Some("failed")) {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

fn execute(home: &Path, request: &Request) -> Result<Json, EpisodeError> {
    match request {
        Request::Status(id) => qagent_episode::observe_episode(home, id),
        Request::Export(id) => qagent_episode::export_episode(home, id),
        Request::Assess(id) => {
            let trajectory = qagent_episode::episode_trajectory(home, id)?;
            qagent_episode::assess_episode(&trajectory, None)
        }
    }
}

/// Runs one claimed episode request against `home`. Returns `None` only to request the Python
/// fallback (unreachable today: parsing already claims nothing else).
pub fn run(home: &Path, request: Request) -> ExitCode {
    let keys = redaction_keys();
    // `cli.main` opens `Store(home)` before dispatching `episode`; keep the same order so a
    // store-open failure (bad home, read-only directory) surfaces first with the same text.
    let _store = match Store::new(home) {
        Ok(store) => store,
        Err(error) => return fail_store(&error),
    };
    match execute(home, &request) {
        Ok(value) => print_result(&value, &keys).unwrap_or(ExitCode::from(1)),
        Err(error) => fail(&error, &keys),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn claims_only_status_export_assess_with_one_positional_id() {
        assert_eq!(
            parse(
                "episode",
                &words(&["status", "0123456789abcdef0123456789abcdef"])
            ),
            Some(Request::Status(
                "0123456789abcdef0123456789abcdef".to_string()
            ))
        );
        assert_eq!(
            parse("episode", &words(&["export", "-"])),
            Some(Request::Export("-".to_string()))
        );
        assert_eq!(
            parse("episode", &words(&["assess", "nonexistent"])),
            Some(Request::Assess("nonexistent".to_string()))
        );
        let unclaimed: &[&[&str]] = &[
            &[],
            &["status"],
            &["status", "a", "b"],
            &["status", "-x"],
            &["status", "--", "a"],
            &["status", "--help"],
            &["create", "--start", "2025-01-02", "--end", "2025-01-03"],
            &["run", "0123456789abcdef0123456789abcdef"],
            &["unknown", "x"],
        ];
        for items in unclaimed {
            assert_eq!(parse("episode", &words(items)), None, "{items:?}");
        }
        assert_eq!(parse("paper", &words(&["status", "x"])), None);
    }

    #[test]
    fn error_detail_matches_cli_isinstance_rules() {
        assert_eq!(
            error_detail(&EpisodeError::value("Invalid episode ID")),
            "Invalid episode ID"
        );
        assert_eq!(
            error_detail(&EpisodeError::timeout("Episode is busy")),
            "TimeoutError"
        );
        assert_eq!(error_detail(&EpisodeError::os_error("missing")), "OSError");
        assert_eq!(
            error_detail(&EpisodeError::new("json.JSONDecodeError", "bad json")),
            "bad json"
        );
        assert_eq!(
            error_detail(&EpisodeError::new("UnicodeDecodeError", "bad utf8")),
            "bad utf8"
        );
        assert_eq!(
            error_detail(&EpisodeError::new("sqlite3.OperationalError", "locked")),
            "OperationalError"
        );
    }

    #[test]
    fn json_to_value_keeps_int_and_float_text() {
        let tree = Json::parse(r#"{"i":1,"f":1.0,"s":"中文"}"#).unwrap();
        let value = json_to_value(&tree).unwrap();
        let rendered = render_output(&value, &[]).unwrap();
        assert_eq!(
            rendered,
            "{\n  \"i\": 1,\n  \"f\": 1.0,\n  \"s\": \"中文\"\n}"
        );
    }
}
