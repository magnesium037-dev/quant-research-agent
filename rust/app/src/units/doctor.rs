//! `qagent doctor`: offline configuration report from `qagent-llm::model_config`.
//!
//! Mirrors `cli.doctor(online=False)`: resolve the model configuration (environment variables,
//! then `QAGENT_CONFIG` / `~/.reasonix/config.json`), print the cleaned JSON report with the
//! original key order, and exit 1 when any of `LLM_BASE_URL`/`LLM_MODEL`/`LLM_API_KEY` is
//! absent. No client is constructed and no key is printed. `doctor --online` performs a real
//! capability probe and stays on the original Python path for now.

use std::ffi::OsString;
use std::process::ExitCode;

use qagent_llm::{ModelError, SystemConfigSource, model_config};
use serde_json::{Value, json};

use super::commands::{self, redaction_keys};
use super::output::{clean_text, render_output, write_stderr, write_stdout};

/// `sys.version.split()[0]` in the original report. The pure-Rust CLI has no interpreter, so
/// it reports the Python version the port was verified against (the original's own field).
pub const PYTHON_COMPAT_VERSION: &str = "3.12.10";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Offline,
}

/// Claims `doctor` without arguments; `--online` and malformed shapes fall back to Python.
pub fn parse(command: &str, args: &[OsString]) -> Option<Request> {
    if command == "doctor" && args.is_empty() {
        Some(Request::Offline)
    } else {
        None
    }
}

/// `error_detail` for a `ModelError`: `str(exc)` for `ValueError` (and JSON/Unicode decode
/// subclasses), else `type(exc).__name__` (the original `cli.main` rule).
pub fn model_error_detail(error: &ModelError) -> String {
    if error.is_value_error() {
        error.message().to_string()
    } else {
        error
            .class()
            .rsplit('.')
            .next()
            .unwrap_or(error.class())
            .to_string()
    }
}

/// `doctor(online=False)`; returns the process exit code.
pub fn run(request: Request) -> ExitCode {
    let keys = redaction_keys();
    if request != Request::Offline {
        return ExitCode::from(1);
    }
    let config = match model_config(&SystemConfigSource) {
        Ok(config) => config,
        Err(error) => {
            write_stderr(&format!(
                "错误: {}",
                clean_text(&model_error_detail(&error), &keys)
            ));
            return ExitCode::from(1);
        }
    };
    let base_url = qagent_llm::py_truthy(&config.base_url);
    let model = qagent_llm::py_truthy(&config.model);
    let api_key = config
        .api_key
        .as_ref()
        .is_some_and(qagent_llm::py_truthy);
    let report: Value = json!({
        "python": PYTHON_COMPAT_VERSION,
        "configuration_present": {
            "LLM_BASE_URL": base_url,
            "LLM_MODEL": model,
            "LLM_API_KEY": api_key,
        },
        "configuration_source": config.source,
        "model": config.model,
    });
    match render_output(&report, &keys) {
        Ok(text) => write_stdout(&text),
        Err(error) => {
            write_stderr(&format!(
                "错误: {}",
                clean_text(&commands::error_detail(&error), &keys)
            ));
            return ExitCode::from(1);
        }
    }
    if base_url && model && api_key {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn claims_only_the_offline_form() {
        assert_eq!(parse("doctor", &words(&[])), Some(Request::Offline));
        assert_eq!(parse("doctor", &words(&["--online"])), None);
        assert_eq!(parse("doctor", &words(&["--onl"])), None);
        assert_eq!(parse("doctor", &words(&["x"])), None);
        assert_eq!(parse("ask", &words(&[])), None);
    }

    #[test]
    fn model_error_detail_follows_isinstance_rules() {
        let value = ModelError::value_error("缺少模型配置: LLM_API_KEY");
        assert_eq!(model_error_detail(&value), "缺少模型配置: LLM_API_KEY");
        let attr = ModelError::exception("AttributeError", "x");
        assert_eq!(model_error_detail(&attr), "AttributeError");
        let json_err = ModelError::json_decode_error("bad");
        assert_eq!(model_error_detail(&json_err), "bad");
        let attr_dotted = ModelError::exception("builtins.AttributeError", "x");
        assert_eq!(model_error_detail(&attr_dotted), "AttributeError");
    }
}
