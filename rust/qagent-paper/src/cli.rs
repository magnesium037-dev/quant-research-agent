//! `paper` CLI branch (`cli.py` lines 251-282) plus the export writer and credential
//! redaction used by `cli.output` / `store.finish_run`.
//!
//! The `paper` subcommand mirrors `cli.main` for `create|list|status|step|export|run`:
//! creation is registered in the SQLite run history (`kind="paper_create"`, failed
//! creations keep `{"error", "start", "end", "history_source"}`), `run` returns exit code 1
//! for a partial batch, `export` writes `home/paper/exports/<id>.json` atomically and returns
//! `{path, session_id, exported_steps}`. Argparse itself is not ported here: the full CLI
//! front door belongs to the `cli.py` unit; this module parses the six paper commands and
//! exits 2 on malformed arguments.

use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

use chrono::{DateTime, Utc};
use regex::Regex;
use store::Store;

use crate::error::{PaperError, PaperResult};
use crate::json::Json;
use crate::persist::{atomic_replace, io_error, resolve_path};
use crate::provider::{HistorySource, PaperDataProvider};
use crate::runner::{run_session, RunnerBackend};
use crate::state::{
    create_session, get_trajectory, list_sessions, status_session, step_session, CashValue,
    CreateOptions, StepOptions,
};
use qagent_data::time::Clock;

/// SQLite run-history boundary (implemented for `store::Store`).
pub trait RunLedger {
    fn create_run(&mut self, question: &str, kind: &str) -> PaperResult<String>;
    fn finish_run(&mut self, run_id: &str, result: Json, status: &str) -> PaperResult<()>;
}

/// `store::Store` adapter: `create_run(question, kind)` / `finish_run(id, result, status)`.
pub struct StoreLedger {
    store: Store,
    home: std::path::PathBuf,
}

impl StoreLedger {
    pub fn open(home: &Path) -> PaperResult<Self> {
        let store = Store::new(home).map_err(PaperError::from)?;
        Ok(Self {
            store,
            home: home.to_path_buf(),
        })
    }

    /// Deterministic UUID/clock hooks (test/differential only, like `Store.with_hooks`).
    pub fn open_with_hooks<F, G>(home: &Path, ids: F, now: G) -> PaperResult<Self>
    where
        F: Fn() -> String + Send + Sync + 'static,
        G: Fn() -> DateTime<Utc> + Send + Sync + 'static,
    {
        let store = Store::with_hooks(home, ids, now).map_err(PaperError::from)?;
        Ok(Self {
            store,
            home: home.to_path_buf(),
        })
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn close(&mut self) -> PaperResult<()> {
        self.store.close().map_err(PaperError::from)
    }

    /// Run rows for assertions `{id, question, kind, status, result}` sorted by id (timestamps
    /// differ between the Python and Rust runs of the differential and are not asserted).
    pub fn summary(&mut self) -> PaperResult<Json> {
        let rows = self.store.list_runs().map_err(PaperError::from)?;
        let mut entries: Vec<(String, Json)> = Vec::new();
        if let serde_json::Value::Array(rows) = rows {
            for row in rows {
                let id = row
                    .get("id")
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string();
                let run = self
                    .store
                    .get_run(serde_json::Value::String(id.clone()))
                    .map_err(PaperError::from)?;
                let mut object = Vec::new();
                for key in ["id", "question", "kind", "status"] {
                    if let Some(value) = run.get(key) {
                        object.push((
                            key.to_string(),
                            Json::from_serde(value).map_err(PaperError::value)?,
                        ));
                    }
                }
                object.push((
                    "result".to_string(),
                    Json::from_serde(
                        &run.get("result")
                            .cloned()
                            .unwrap_or(serde_json::Value::Null),
                    )
                    .map_err(PaperError::value)?,
                ));
                entries.push((id, Json::Object(object)));
            }
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(Json::Array(
            entries.into_iter().map(|(_, value)| value).collect(),
        ))
    }
}

impl RunLedger for StoreLedger {
    fn create_run(&mut self, question: &str, kind: &str) -> PaperResult<String> {
        self.store
            .create_run(question.to_string(), kind.to_string())
            .map_err(PaperError::from)
    }

    fn finish_run(&mut self, run_id: &str, result: Json, status: &str) -> PaperResult<()> {
        let value = result.to_serde().map_err(PaperError::value)?;
        self.store
            .finish_run(run_id.to_string(), value, status.to_string())
            .map_err(PaperError::from)
    }
}

fn redact_text(text: &str) -> String {
    let mut out = text.to_string();
    for name in ["LLM_API_KEY", "FEISHU_APP_SECRET"] {
        if let Ok(secret) = std::env::var(name) {
            if !secret.is_empty() {
                out = out.replace(&secret, "[REDACTED]");
            }
        }
    }
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern =
        PATTERN.get_or_init(|| Regex::new(r"sk-[A-Za-z0-9_-]{12,}").expect("valid regex"));
    pattern.replace_all(&out, "[REDACTED]").into_owned()
}

/// `agent.clean`: redact credentials from the serialized JSON, then parse back.
pub fn clean(value: &Json) -> Json {
    let text = redact_text(&value.dumps());
    Json::parse(&text).unwrap_or_else(|_| value.clone())
}

fn clean_detail(detail: &str) -> String {
    clean(&Json::str(detail))
        .as_str()
        .map(|text| text.to_string())
        .unwrap_or_default()
}

fn object(entries: Vec<(&str, Json)>) -> Json {
    Json::object(entries)
}

fn print_output(out: &mut dyn Write, value: &Json) {
    let cleaned = clean(value);
    let text = match &cleaned {
        Json::Str(text) => text.clone(),
        other => other.pretty(),
    };
    let _ = writeln!(out, "{text}");
}

fn report_error(err: &mut dyn Write, error: &PaperError) {
    let _ = writeln!(err, "错误: {}", clean_detail(&error.cli_detail()));
}

/// Runtime dependencies for the `paper` commands: the data provider (when a create reaches
/// the market-data boundary), the clock (`_today`), the pinned session id (test hook), and
/// the research runner for `paper run`.
#[derive(Default)]
pub struct CliDeps<'a> {
    pub provider: Option<&'a dyn PaperDataProvider>,
    pub clock: Option<&'a dyn Clock>,
    pub session_id: Option<&'a str>,
    pub runner: Option<&'a mut dyn RunnerBackend>,
}

#[derive(Debug, Clone, PartialEq)]
enum PaperCommand {
    Create {
        start: String,
        end: String,
        initial_cash: CashValue,
        source: HistorySource,
    },
    List,
    Status {
        id: String,
    },
    Step {
        id: String,
        action: String,
        summary: String,
    },
    Run {
        id: String,
        steps: i64,
    },
    Export {
        id: String,
        limit: i64,
    },
}

fn parse_int_arg(value: &str) -> Option<i64> {
    let cleaned: String = value.trim().chars().filter(|ch| *ch != '_').collect();
    cleaned.parse::<i64>().ok()
}

fn parse_float_arg(value: &str) -> Option<f64> {
    let cleaned: String = value.trim().chars().filter(|ch| *ch != '_').collect();
    cleaned.parse::<f64>().ok()
}

fn split_flag<'a>(arg: &'a str, name: &str) -> Option<Option<&'a str>> {
    if arg == name {
        return Some(None);
    }
    arg.strip_prefix(&format!("{name}=")).map(Some)
}

fn parse_paper_args(args: &[String]) -> Result<PaperCommand, String> {
    let Some((command, rest)) = args.split_first() else {
        return Err("usage: qagent paper {create,list,status,step,run,export} ...".to_string());
    };
    let command = command.as_str();
    let mut positionals: Vec<String> = Vec::new();
    let mut start: Option<String> = None;
    let mut end: Option<String> = None;
    let mut initial_cash: Option<CashValue> = None;
    let mut source: Option<HistorySource> = None;
    let mut action: Option<String> = None;
    let mut summary: Option<String> = None;
    let mut steps: Option<i64> = None;
    let mut limit: Option<i64> = None;
    let mut index = 0usize;
    while index < rest.len() {
        let arg = rest[index].as_str();
        let take_value = |name: &str, index: &mut usize| -> Result<String, String> {
            let Some(split) = split_flag(arg, name) else {
                return Err(format!("unrecognized argument: {arg}"));
            };
            match split {
                Some(value) => {
                    *index += 1;
                    Ok(value.to_string())
                }
                None => {
                    *index += 1;
                    let Some(value) = rest.get(*index) else {
                        return Err(format!("argument {name}: expected one argument"));
                    };
                    *index += 1;
                    Ok(value.clone())
                }
            }
        };
        if arg == "--start" || arg.starts_with("--start=") {
            start = Some(take_value("--start", &mut index)?);
        } else if arg == "--end" || arg.starts_with("--end=") {
            end = Some(take_value("--end", &mut index)?);
        } else if arg == "--initial-cash" || arg.starts_with("--initial-cash=") {
            let raw = take_value("--initial-cash", &mut index)?;
            let parsed = parse_float_arg(&raw)
                .ok_or_else(|| format!("argument --initial-cash: invalid float value: '{raw}'"))?;
            initial_cash = Some(CashValue::Float(parsed));
        } else if arg == "--source" || arg.starts_with("--source=") {
            let raw = take_value("--source", &mut index)?;
            let parsed = HistorySource::parse(&raw)
                .ok_or_else(|| format!("argument --source: invalid choice: '{raw}'"))?;
            source = Some(parsed);
        } else if arg == "--action" || arg.starts_with("--action=") {
            let raw = take_value("--action", &mut index)?;
            if raw != "execute" && raw != "hold" {
                return Err(format!("argument --action: invalid choice: '{raw}'"));
            }
            action = Some(raw);
        } else if arg == "--summary" || arg.starts_with("--summary=") {
            summary = Some(take_value("--summary", &mut index)?);
        } else if arg == "--steps" || arg.starts_with("--steps=") {
            let raw = take_value("--steps", &mut index)?;
            let parsed = parse_int_arg(&raw)
                .ok_or_else(|| format!("argument --steps: invalid int value: '{raw}'"))?;
            steps = Some(parsed);
        } else if arg == "--limit" || arg.starts_with("--limit=") {
            let raw = take_value("--limit", &mut index)?;
            let parsed = parse_int_arg(&raw)
                .ok_or_else(|| format!("argument --limit: invalid int value: '{raw}'"))?;
            limit = Some(parsed);
        } else if arg.starts_with('-') {
            return Err(format!("unrecognized argument: {arg}"));
        } else {
            positionals.push(arg.to_string());
            index += 1;
        }
    }
    match command {
        "create" => {
            let start =
                start.ok_or_else(|| "the following arguments are required: --start".to_string())?;
            let end =
                end.ok_or_else(|| "the following arguments are required: --end".to_string())?;
            Ok(PaperCommand::Create {
                start,
                end,
                initial_cash: initial_cash.unwrap_or(CashValue::Int(100_000)),
                source: source.unwrap_or(HistorySource::Akshare),
            })
        }
        "list" => {
            if !positionals.is_empty() {
                return Err(format!("unrecognized arguments: {}", positionals.join(" ")));
            }
            Ok(PaperCommand::List)
        }
        "status" => {
            let id = positionals
                .first()
                .cloned()
                .ok_or_else(|| "the following arguments are required: id".to_string())?;
            Ok(PaperCommand::Status { id })
        }
        "step" => {
            let id = positionals
                .first()
                .cloned()
                .ok_or_else(|| "the following arguments are required: id".to_string())?;
            let action = action
                .ok_or_else(|| "the following arguments are required: --action".to_string())?;
            let summary = summary
                .ok_or_else(|| "the following arguments are required: --summary".to_string())?;
            Ok(PaperCommand::Step {
                id,
                action,
                summary,
            })
        }
        "run" => {
            let id = positionals
                .first()
                .cloned()
                .ok_or_else(|| "the following arguments are required: id".to_string())?;
            Ok(PaperCommand::Run {
                id,
                steps: steps.unwrap_or(1),
            })
        }
        "export" => {
            let id = positionals
                .first()
                .cloned()
                .ok_or_else(|| "the following arguments are required: id".to_string())?;
            Ok(PaperCommand::Export {
                id,
                limit: limit.unwrap_or(150),
            })
        }
        other => Err(format!("invalid choice: '{other}'")),
    }
}

fn execute_command(
    home: &Path,
    command: &PaperCommand,
    deps: &mut CliDeps<'_>,
    ledger: &mut dyn RunLedger,
) -> PaperResult<(Json, i32)> {
    match command {
        PaperCommand::Create {
            start,
            end,
            initial_cash,
            source,
        } => {
            let creation_id = ledger.create_run("paper account creation", "paper_create")?;
            let options = CreateOptions {
                initial_cash: initial_cash.clone(),
                histories: None,
                calendar: None,
                history_source: *source,
                provider: deps.provider,
                clock: deps.clock,
                session_id: deps.session_id,
            };
            match create_session(home, start, end, options) {
                Ok(mut result) => {
                    if let Json::Object(entries) = &mut result {
                        entries.push((
                            "creation_run_id".to_string(),
                            Json::str(creation_id.clone()),
                        ));
                    }
                    let stored = clean(&result);
                    ledger.finish_run(&creation_id, stored, "completed")?;
                    Ok((result, 0))
                }
                Err(error) => {
                    let failure = object(vec![
                        ("error", Json::str(error.class_name().to_string())),
                        ("start", Json::str(start.clone())),
                        ("end", Json::str(end.clone())),
                        ("history_source", Json::str(source.as_str())),
                    ]);
                    ledger.finish_run(&creation_id, failure, "failed")?;
                    Err(error)
                }
            }
        }
        PaperCommand::List => Ok((list_sessions(home)?, 0)),
        PaperCommand::Status { id } => Ok((status_session(home, id)?, 0)),
        PaperCommand::Step {
            id,
            action,
            summary,
        } => Ok((
            step_session(home, id, action, summary, None, &StepOptions::default())?,
            0,
        )),
        PaperCommand::Export { id, limit } => {
            let trajectory = get_trajectory(home, id, *limit)?;
            let folder = home.join("paper").join("exports");
            std::fs::create_dir_all(&folder).map_err(|error| io_error(error, Some(&folder)))?;
            let path = folder.join(format!("{id}.json"));
            let content = format!("{}\n", clean(&trajectory).pretty());
            atomic_replace(&path, content.as_bytes(), ".memory-")?;
            let exported_steps = trajectory
                .get("items")
                .and_then(Json::as_array)
                .map(|items| items.len())
                .unwrap_or(0);
            Ok((
                object(vec![
                    ("path", Json::str(path.to_string_lossy().to_string())),
                    ("session_id", Json::str(id.clone())),
                    ("exported_steps", Json::uint(exported_steps)),
                ]),
                0,
            ))
        }
        PaperCommand::Run { id, steps } => {
            let Some(backend) = deps.runner.as_deref_mut() else {
                return Err(PaperError::value("paper research runner unavailable"));
            };
            let result = run_session(backend, home, id, *steps)?;
            let code = match result.get_str("status") {
                Some("partial") | Some("failed") => 1,
                _ => 0,
            };
            Ok((result, code))
        }
    }
}

fn finish(out: &mut dyn Write, err: &mut dyn Write, outcome: PaperResult<(Json, i32)>) -> i32 {
    match outcome {
        Ok((value, code)) => {
            print_output(out, &value);
            code
        }
        Err(error) => {
            report_error(err, &error);
            1
        }
    }
}

/// Run one `paper ...` command with an injected ledger, capturing output like `cli.main`.
pub fn dispatch_with_ledger(
    home: &Path,
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
    deps: &mut CliDeps<'_>,
    ledger: &mut dyn RunLedger,
) -> i32 {
    let command = match parse_paper_args(args) {
        Ok(command) => command,
        Err(message) => {
            let _ = writeln!(err, "{message}");
            return 2;
        }
    };
    let home = resolve_path(home);
    let outcome = execute_command(&home, &command, deps, ledger);
    finish(out, err, outcome)
}

/// Convenience: open the SQLite run history under `home` like `cli.main` does.
pub fn dispatch(
    home: &Path,
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
    deps: &mut CliDeps<'_>,
) -> i32 {
    let command = match parse_paper_args(args) {
        Ok(command) => command,
        Err(message) => {
            let _ = writeln!(err, "{message}");
            return 2;
        }
    };
    let home = resolve_path(home);
    let mut ledger = match StoreLedger::open(&home) {
        Ok(ledger) => ledger,
        Err(error) => {
            report_error(err, &error);
            return 1;
        }
    };
    let outcome = execute_command(&home, &command, deps, &mut ledger);
    let code = finish(out, err, outcome);
    let _ = ledger.close();
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_matches_clean() {
        std::env::set_var("LLM_API_KEY", "test-secret-key-123");
        let value = Json::str("key test-secret-key-123 and sk-abcdefghijklmnop tail");
        let cleaned = clean(&value);
        assert_eq!(cleaned.as_str(), Some("key [REDACTED] and [REDACTED] tail"));
        std::env::remove_var("LLM_API_KEY");
    }
}
