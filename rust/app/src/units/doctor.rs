//! `qagent doctor`: configuration report from `qagent-llm::model_config`, plus the optional
//! `--online` capability probe.
//!
//! Mirrors `cli.doctor(online=False)`: resolve the model configuration (environment variables,
//! then `QAGENT_CONFIG` / `~/.reasonix/config.json`), print the cleaned JSON report with the
//! original key order, and exit 1 when any of `LLM_BASE_URL`/`LLM_MODEL`/`LLM_API_KEY` is
//! absent. No client is constructed and no key is printed in the offline form.
//! `doctor --online` constructs `qagent_llm::client_from_env()` (production) or the fixture
//! `ScriptedModelClient`, runs `qagent_llm::probe_tools` (`capability_probe`, one non-streaming
//! tool call), prints `工具调用能力验证成功。` and closes the client; probe/config errors follow
//! `cli.main`'s `错误: <clean(detail)>` rule (exit 1) with the report already on stdout.

use std::ffi::OsString;
use std::process::ExitCode;
use std::sync::Arc;

use qagent_agent::testing::ScriptedModelClient;
use qagent_llm::{ModelClient, ModelError, SystemConfigSource, client_from_env, model_config};
use serde_json::{Value, json};

use super::commands::{self, redaction_keys};
use super::fixture;
use super::output::{clean_text, render_output, write_stderr, write_stdout};

/// `sys.version.split()[0]` in the original report. The pure-Rust CLI has no interpreter, so
/// it reports the Python version the port was verified against (the original's own field).
pub const PYTHON_COMPAT_VERSION: &str = "3.12.10";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Offline,
    Online,
}

/// Claims `doctor` (offline) and `doctor --online` (repeated `--online` is accepted by
/// argparse's `store_true`); argument spellings argparse owns stay on the Python path.
pub fn parse(command: &str, args: &[OsString]) -> Option<Request> {
    if command != "doctor" {
        return None;
    }
    if args.is_empty() {
        return Some(Request::Offline);
    }
    let words: Vec<&str> = args.iter().map(|arg| arg.to_str()).collect::<Option<_>>()?;
    if words.iter().all(|word| *word == "--online") {
        Some(Request::Online)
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
    let api_key = config.api_key.as_ref().is_some_and(qagent_llm::py_truthy);
    let report: Value = json!({
        "python": PYTHON_COMPAT_VERSION,
        "configuration_present": {
            "LLM_BASE_URL": base_url,
            "LLM_MODEL": model,
            "LLM_API_KEY": api_key,
        },
        "configuration_source": config.source,
        "model": config.model.clone(),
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
    if !(base_url && model && api_key) {
        ExitCode::from(1)
    } else if request == Request::Offline {
        ExitCode::SUCCESS
    } else {
        run_online(&config.model, &keys)
    }
}

fn fail_model(error: &ModelError, keys: &[String]) -> ExitCode {
    write_stderr(&format!(
        "错误: {}",
        clean_text(&model_error_detail(error), keys)
    ));
    ExitCode::from(1)
}

/// `doctor(online=True)` after the configuration report: one real capability probe.
fn run_online(model: &Value, keys: &[String]) -> ExitCode {
    let fixture = match fixture::load_from_env() {
        Ok(fixture) => fixture,
        Err(error) => {
            write_stderr(&format!(
                "错误: {}",
                clean_text(&commands::error_detail(&error), keys)
            ));
            return ExitCode::from(1);
        }
    };
    let client: Arc<dyn ModelClient> = match fixture
        .as_ref()
        .filter(|fixture| !fixture.model_responses.is_empty())
    {
        Some(fixture) => Arc::new(ScriptedModelClient::new(fixture.model_responses.clone())),
        None => match client_from_env() {
            Ok(client) => Arc::new(client),
            Err(error) => return fail_model(&error, keys),
        },
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            return fail_model(
                &ModelError::exception("RuntimeError", error.to_string()),
                keys,
            );
        }
    };
    let probe = runtime.block_on(qagent_llm::probe_tools(client.as_ref(), model.clone()));
    // Python `finally: client.close()`; both production and fixture close are no-ops.
    runtime.block_on(client.close());
    match probe {
        Ok(()) => {
            write_stdout(&clean_text("工具调用能力验证成功。", keys));
            ExitCode::SUCCESS
        }
        Err(error) => fail_model(&error, keys),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn claims_offline_and_online_forms_only() {
        assert_eq!(parse("doctor", &words(&[])), Some(Request::Offline));
        assert_eq!(
            parse("doctor", &words(&["--online"])),
            Some(Request::Online)
        );
        assert_eq!(
            parse("doctor", &words(&["--online", "--online"])),
            Some(Request::Online)
        );
        assert_eq!(parse("doctor", &words(&["--onl"])), None);
        assert_eq!(parse("doctor", &words(&["--online=1"])), None);
        assert_eq!(parse("doctor", &words(&["--online", "x"])), None);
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
