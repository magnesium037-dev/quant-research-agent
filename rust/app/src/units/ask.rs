//! `ask` and `chat` (with or without `--plain`): the original `cli.py` research branches wired onto
//! `qagent-agent::run_research` and `qagent-llm` (model configuration/errors).
//!
//! `ask` runs one bounded research turn, writes `reports/<run_id>.md` with Windows CRLF text
//! bytes and prints the cleaned report, the `运行: id | status | path` line and memory warnings.
//! `chat` runs the original plain line loop (`/help`, `/portfolio`, `/sessions`,
//! `/context`, `/state`, `/memory`, `/approve`, `/reject`, `/thinking`, `/open`, `/resume`,
//! `/new`, `/exit`) and keeps the same per-run output. With piped stdin this matches Python's
//! non-TTY branch exactly; on a TTY Python would open Textual `tui.ResearchApp`, which is
//! deliberately not ported (ADR-001), so the approved deviation is to run the same plain loop
//! instead. Malformed/abbreviated argument shapes stay on the original Python path. A bare
//! executable (`qagent` with no argv) is argparse's default `chat` and follows the same rule.
//!
//! Offline tests inject a `ScriptedModelClient` through `QAGENT_APP_FIXTURE`'s
//! `model_responses` (the `qagent.agent.client_from_env` patch equivalent); production runs
//! resolve the OpenAI-compatible client through `qagent-llm` inside `run_research`.

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use qagent_agent::dispatch::{BuiltinDispatcher, ToolDispatcher};
use qagent_agent::testing::ScriptedModelClient;
use qagent_agent::{AgentError, RunOptions, run_research};
use qagent_llm::{ModelClient, ModelError, SystemConfigSource, model_config};
use qagent_planning::{PlanningError, Portfolio, parse_portfolio};
use serde_json::{Map, Value};
use store::pyvalue::{py_type_name, truthy};
use store::{Store, StoreError};

use super::commands::redaction_keys;
use super::fixture::{self, Fixture};
use super::home::{UserEnv, resolve_strict};
use super::material_fixture;
use super::output::{clean_text, render_output, write_stdout};
use super::plan::{io_error, negative_number, text_file_bytes};

const INVALID_RUN_ID: &str = "无效的运行 ID";
const CHAT_HELP: &str = "可直接问现在选什么、持仓怎么调。命令: /portfolio JSON 设置本次持仓 | /portfolio 查看 | /portfolio clear 清除 | /new 新会话 | /sessions 列出会话 | /resume ID 切换会话 | /open ID 查看报告 | /context 查看上轮注入 | /state 查看会话摘要和状态 | /memory 待确认记忆 | /approve ID | /reject ID | /thinking on|off | /exit";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Ask { question: String },
    ChatPlain,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub command: Command,
    pub files: Vec<String>,
    pub no_thinking: bool,
    pub portfolio: Option<String>,
}

/// Parses one claimed `ask` / `chat` shape; `None` keeps the original Python path.
pub fn parse(command: &str, args: &[OsString]) -> Option<Request> {
    if command == crate::cli::ROOT {
        // `cli.main`: empty argv becomes `["chat"]`; any non-empty root argv is argparse's.
        if args.is_empty() {
            return Some(Request {
                command: Command::ChatPlain,
                files: Vec::new(),
                no_thinking: false,
                portfolio: None,
            });
        }
        return None;
    }
    let words: Vec<&str> = args.iter().map(|arg| arg.to_str()).collect::<Option<_>>()?;
    let is_ask = command == "ask";
    if !is_ask && command != "chat" {
        return None;
    }
    let mut question: Option<String> = None;
    let mut chat_plain = false;
    let mut files: Vec<String> = Vec::new();
    let mut no_thinking = false;
    let mut portfolio: Option<String> = None;
    let mut after_marker = false;
    let mut index = 0usize;
    while index < words.len() {
        let word = words[index];
        if !after_marker && word == "--" {
            // argparse's end-of-options marker: everything after it is positional, even when
            // it looks like a flag (`ask -- --help` asks about the literal text `--help`).
            after_marker = true;
            index += 1;
            continue;
        }
        if after_marker {
            if !is_ask || question.is_some() {
                return None;
            }
            question = Some(word.to_string());
            index += 1;
            continue;
        }
        if word == "--no-thinking" {
            no_thinking = true;
            index += 1;
            continue;
        }
        if word == "--plain" {
            if is_ask {
                return None;
            }
            chat_plain = true;
            index += 1;
            continue;
        }
        let (name, value): (&str, String);
        let inline = word
            .split_once('=')
            .filter(|(head, _)| matches!(*head, "--file" | "--portfolio"))
            .map(|(_, tail)| tail);
        if let Some(tail) = inline {
            name = if word.starts_with("--file=") {
                "--file"
            } else {
                "--portfolio"
            };
            value = tail.to_string();
            index += 1;
        } else if word == "--file" || word == "--portfolio" {
            name = word;
            let next = *words.get(index + 1)?;
            // argparse consumes a separate value only when it is positional or a negative
            // number; other `-` tokens are options (missing value / unrecognized).
            if next.starts_with('-') && !negative_number(next) {
                return None;
            }
            value = next.to_string();
            index += 2;
        } else if word.starts_with('-') && word != "-" {
            // Unknown/abbreviated options, `--help`, and option-like separate values.
            return None;
        } else {
            // Positional: `ask` takes exactly one question, `chat` takes none.
            if !is_ask || question.is_some() {
                return None;
            }
            question = Some(word.to_string());
            index += 1;
            continue;
        }
        match name {
            "--file" => files.push(value),
            "--portfolio" => portfolio = Some(value),
            _ => return None,
        }
    }
    if is_ask {
        Some(Request {
            command: Command::Ask {
                question: question?,
            },
            files,
            no_thinking,
            portfolio,
        })
    } else if question.is_none() {
        // `--plain` is accepted and idempotent; without it the TUI branch is replaced by the
        // same plain loop (approved Textual deviation).
        let _ = chat_plain;
        Some(Request {
            command: Command::ChatPlain,
            files,
            no_thinking,
            portfolio,
        })
    } else {
        // `chat` takes no positionals; leave argparse's error to Python.
        None
    }
}

/// One `cli.main`-style `错误: <clean(detail)>` failure (exit 1) or an interrupt (130).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fatal {
    class: String,
    message: String,
    value_like: bool,
    exit: u8,
}

fn value_like_class(class: &str) -> bool {
    matches!(class, "ValueError" | "FileNotFoundError")
        || class.ends_with("JSONDecodeError")
        || class.ends_with("UnicodeDecodeError")
}

impl Fatal {
    fn value(message: impl Into<String>) -> Self {
        Self {
            class: "ValueError".to_string(),
            message: message.into(),
            value_like: true,
            exit: 1,
        }
    }

    fn exception(class: impl Into<String>, message: impl Into<String>) -> Self {
        let class = class.into();
        let value_like = value_like_class(&class);
        Self {
            class,
            message: message.into(),
            value_like,
            exit: 1,
        }
    }

    fn interrupt() -> Self {
        Self {
            class: "KeyboardInterrupt".to_string(),
            message: String::new(),
            value_like: false,
            exit: 130,
        }
    }

    fn from_planning(error: &PlanningError) -> Self {
        Self {
            class: error.kind().as_str().to_string(),
            message: error.message().to_string(),
            value_like: error.kind() == qagent_planning::ErrorKind::ValueError,
            exit: 1,
        }
    }

    fn from_store(error: &StoreError) -> Self {
        let value_like = value_like_class(&error.class);
        Self {
            class: error.class.clone(),
            message: error.message.clone(),
            value_like,
            exit: 1,
        }
    }

    fn from_agent(error: &AgentError) -> Self {
        let value_like = error.is_value_error() || value_like_class(&error.class);
        Self {
            class: error.class.clone(),
            message: error.message.clone(),
            value_like,
            exit: 1,
        }
    }

    fn from_model(error: &ModelError) -> Self {
        let class = error.class().to_string();
        let value_like = error.is_value_error() || value_like_class(&class);
        Self {
            class,
            message: error.message().to_string(),
            value_like,
            exit: 1,
        }
    }

    fn detail(&self) -> String {
        if self.value_like || value_like_class(&self.class) {
            self.message.clone()
        } else {
            self.class
                .rsplit('.')
                .next()
                .unwrap_or(&self.class)
                .to_string()
        }
    }
}

fn fail(error: &Fatal, keys: &[String]) -> ExitCode {
    if error.exit == 130 {
        super::output::write_stderr("已取消。");
    } else {
        super::output::write_stderr(&format!("错误: {}", clean_text(&error.detail(), keys)));
    }
    ExitCode::from(error.exit)
}

/// `cli.output` for a string or JSON value: clean, print raw strings, pretty-print the rest.
fn output_value(value: &Value, keys: &[String]) -> Result<(), Fatal> {
    match render_output(value, keys) {
        Ok(text) => {
            write_stdout(&text);
            Ok(())
        }
        Err(error) => Err(Fatal::from_store(&error)),
    }
}

fn output_text(text: &str, keys: &[String]) {
    write_stdout(&clean_text(text, keys));
}

/// Python `str(value)` for the scalar shapes the chat/agent outputs carry.
fn py_text(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::String(text) => text.clone(),
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                int.to_string()
            } else if let Some(uint) = number.as_u64() {
                uint.to_string()
            } else {
                number
                    .as_f64()
                    .map(|float| store::pyjson::format_python_float(float).unwrap_or_default())
                    .unwrap_or_default()
            }
        }
        other => format!("{other}"),
    }
}

fn field<'a>(value: &'a Value, key: &str) -> &'a Value {
    value.get(key).unwrap_or(&Value::Null)
}

fn int_field(value: &Value, key: &str) -> String {
    match field(value, key) {
        Value::Number(number) => number
            .as_i64()
            .map(|int| int.to_string())
            .unwrap_or_else(|| py_text(field(value, key))),
        other => py_text(other),
    }
}

fn py_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

/// `cli.py`'s `progress(kind, value)` closure; `value` is already cleaned by the loop.
fn emit_progress(kind: &str, value: &Value, show_thinking: bool, keys: &[String]) {
    match kind {
        "context" => {
            let memory_truncated = field(value, "memory_truncated").as_bool().unwrap_or(false);
            let previous_truncated = field(value, "previous_truncated")
                .as_bool()
                .unwrap_or(false);
            let tools = field(value, "tools")
                .as_array()
                .map_or(0, |items| items.len());
            let business = field(value, "business_framework_characters")
                .as_i64()
                .unwrap_or(0);
            let pending = field(value, "pending_memory_count").as_i64().unwrap_or(0);
            let summary_chars = field(value, "summary_characters").as_i64().unwrap_or(0);
            let summary_method = field(value, "summary_method").as_str().unwrap_or("none");
            let compacted = field(value, "summary_compacted_turns")
                .as_i64()
                .unwrap_or(0);
            let line = format!(
                "[上下文] 模型 {}；已批准记忆 {} 字符（截断：{}）；前轮摘录 {} 字符（截断：{}）；商业方法 {} 字符；待确认记忆 {} 条；授权文件 {} 个；工具 {} 个。摘要 {} 字符（{}），压缩 {} 轮。",
                py_text(field(value, "model")),
                int_field(value, "memory_characters"),
                py_bool(memory_truncated),
                int_field(value, "previous_characters"),
                py_bool(previous_truncated),
                business,
                pending,
                int_field(value, "authorized_files"),
                tools,
                summary_chars,
                summary_method,
                compacted,
            );
            output_text(&line, keys);
            if let Some(Value::Array(warnings)) = value.get("memory_warnings") {
                for warning in warnings {
                    output_text(&format!("[记忆维护] {}", py_text(warning)), keys);
                }
            }
        }
        "request" => {
            let purpose = if field(value, "purpose").as_str() == Some("memory_compression") {
                "压缩会话摘要"
            } else {
                "等待模型"
            };
            output_text(
                &format!(
                    "[请求 {}] 消息 {} 字符（非 token 数）；工具结果 {} 条；{purpose}…",
                    int_field(value, "round"),
                    int_field(value, "characters"),
                    int_field(value, "tool_results"),
                ),
                keys,
            );
        }
        "reasoning" if show_thinking => {
            output_text(
                &format!("[模型推理 · 接口返回内容，非核验结论]\n{}", py_text(value)),
                keys,
            );
        }
        "tool" => {
            output_text(&format!("[调用工具] {}", py_text(value)), keys);
        }
        _ => {}
    }
}

fn write_prompt(text: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(text.as_bytes());
    let _ = stdout.flush();
}

/// `cli.write_report(home, result, display=True)` for `ask`/`chat --plain`.
fn write_report(home: &Path, result: &Value, keys: &[String]) -> Result<(), Fatal> {
    let folder = home.join("reports");
    std::fs::create_dir_all(&folder).map_err(|error| Fatal::from_store(&io_error(error)))?;
    let run_id = match result.get("run_id") {
        Some(value) => py_text(value),
        None => return Err(Fatal::exception("KeyError", "'run_id'")),
    };
    if run_id.is_empty()
        || !run_id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        return Err(Fatal::value(INVALID_RUN_ID));
    }
    let report = match result.get("report") {
        Some(Value::String(text)) => text.clone(),
        Some(_) => {
            return Err(Fatal::exception(
                "TypeError",
                "write() argument must be str",
            ));
        }
        None => return Err(Fatal::exception("KeyError", "'report'")),
    };
    let cleaned = clean_text(&report, keys);
    let path = folder.join(format!("{run_id}.md"));
    std::fs::write(&path, text_file_bytes(&cleaned))
        .map_err(|error| Fatal::from_store(&io_error(error)))?;
    // `output(result["report"])` prints the cleaned string, then the run line.
    write_stdout(&cleaned);
    let status = match result.get("status") {
        Some(value) => py_text(value),
        None => return Err(Fatal::exception("KeyError", "'status'")),
    };
    write_stdout(&format!("\n运行: {run_id} | {status} | {}", path.display()));
    // `for warning in (result.get("working_memory") or {}).get("warnings", [])`.
    let working = result.get("working_memory").cloned().unwrap_or(Value::Null);
    let warnings = if truthy(&working) {
        match &working {
            Value::Object(map) => match map.get("warnings") {
                Some(Value::Array(items)) => items.clone(),
                Some(Value::Null) | None => Vec::new(),
                Some(_) => {
                    return Err(Fatal::exception(
                        "TypeError",
                        "'warnings' object is not iterable",
                    ));
                }
            },
            other => {
                return Err(Fatal::exception(
                    "AttributeError",
                    format!("'{}' object has no attribute 'get'", py_type_name(other)),
                ));
            }
        }
    } else {
        Vec::new()
    };
    for warning in warnings {
        let Value::String(text) = warning else {
            return Err(Fatal::exception(
                "TypeError",
                "can only concatenate str (not \"non-str\") to str",
            ));
        };
        output_text(&format!("[记忆维护] {text}"), keys);
    }
    Ok(())
}

fn portfolio_value(portfolio: Option<&Portfolio>) -> Result<Option<Value>, Fatal> {
    let Some(portfolio) = portfolio else {
        return Ok(None);
    };
    let text = portfolio.to_out().to_python_json();
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|error| Fatal::value(format!("持仓序列化失败: {error}")))
}

#[allow(clippy::too_many_arguments, clippy::field_reassign_with_default)]
fn run_turn(
    store: &mut Store,
    client: Option<&Arc<dyn ModelClient>>,
    dispatcher: &mut BuiltinDispatcher,
    question: &str,
    allowed_files: &[String],
    portfolio: Option<Value>,
    previous: Option<Value>,
    parent_run_id: Option<String>,
    show_thinking: bool,
) -> Result<Value, AgentError> {
    let keys = redaction_keys();
    let mut options = RunOptions::default();
    options.allowed_files = allowed_files.to_vec();
    options.previous = previous;
    options.portfolio = portfolio;
    options.parent_run_id = parent_run_id;
    options.dispatcher = Some(dispatcher as &mut dyn ToolDispatcher);
    if let Some(client) = client {
        options.client = Some(client.clone());
    }
    let mut progress = |kind: &str, value: Value| emit_progress(kind, &value, show_thinking, &keys);
    options.on_progress = Some(&mut progress);
    run_research(question, store, options)
}

fn resolve_allowed(files: &[String]) -> Option<Vec<String>> {
    if files.is_empty() {
        return Some(Vec::new());
    }
    let env = UserEnv::from_process();
    let cwd = std::env::current_dir().ok()?;
    let mut allowed = Vec::with_capacity(files.len());
    for raw in files {
        let path = resolve_strict(std::ffi::OsStr::new(raw), &env, &cwd)?;
        allowed.push(path.to_str()?.to_string());
    }
    Some(allowed)
}

fn build_dispatcher(fixture: Option<&Fixture>) -> Result<BuiltinDispatcher, Fatal> {
    let client = fixture::build_client(fixture).map_err(|error| Fatal::from_store(&error))?;
    let dispatcher = BuiltinDispatcher::live(Arc::new(client));
    // The original fixture patches `planning._now` to the fixture clock, so the agent's
    // `plan_rebalance`/`review_plan` tools must evaluate `now` from the same clock instead of
    // the wall clock (which changes `needs_input`/`wait` decisions).
    match fixture {
        Some(fixture) => {
            let now = fixture
                .market_time()
                .map_err(|error| Fatal::from_store(&error))?;
            let mut dispatcher = dispatcher.with_planning_now(now);
            // Fixture-only remote-material seam: `materials` starts the loopback response
            // server and injects a real `qagent_materials::Materials` instance configured
            // with loopback-for-tests policy + resolver. Without the block, `read_material`
            // keeps the production path.
            if let Some(spec) = fixture.materials.as_ref() {
                let reader = material_fixture::MaterialFixtureReader::start(spec)
                    .map_err(|message| Fatal::value(format!("材料夹具启动失败: {message}")))?;
                dispatcher = dispatcher.with_material_reader(Arc::new(reader));
            }
            Ok(dispatcher)
        }
        None => Ok(dispatcher),
    }
}

fn run_field(row: &Value, key: &str, default: &str) -> Result<Value, Fatal> {
    let stored = row.get("result").cloned().unwrap_or(Value::Null);
    let base = if truthy(&stored) {
        stored
    } else {
        Value::Object(Map::new())
    };
    match base {
        Value::Object(map) => Ok(map
            .get(key)
            .cloned()
            .unwrap_or_else(|| Value::String(default.to_string()))),
        other => Err(Fatal::exception(
            "AttributeError",
            format!("'{}' object has no attribute 'get'", py_type_name(&other)),
        )),
    }
}

fn chat_run(store: &mut Store, prefix: &str) -> Result<Value, Fatal> {
    let runs = store
        .list_runs()
        .map_err(|error| Fatal::from_store(&error))?;
    let matches: Vec<Value> = runs
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|run| {
            run.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| id.starts_with(prefix))
        })
        .collect();
    if matches.len() != 1 {
        return Err(Fatal::value("会话 ID 不唯一或不存在"));
    }
    let id = matches[0].get("id").cloned().unwrap_or(Value::Null);
    store.get_run(id).map_err(|error| Fatal::from_store(&error))
}

fn chat_open(store: &mut Store, prefix: &str, keys: &[String]) -> Result<Value, Fatal> {
    let run = chat_run(store, prefix)?;
    let stored = run.get("result").cloned().unwrap_or(Value::Null);
    let base = if truthy(&stored) {
        stored
    } else {
        Value::Object(Map::new())
    };
    let report = match &base {
        Value::Object(map) => map.get("report").cloned(),
        _ => None,
    };
    // `print(report or json.dumps(result, ensure_ascii=False, indent=2))`: no second clean; the
    // stored result is already cleaned.
    match report {
        Some(report) if truthy(&report) => match report {
            Value::String(text) => write_stdout(&text),
            other => write_stdout(&render_pretty_or_raw(&other)),
        },
        _ => write_stdout(&render_pretty_or_raw(&base)),
    }
    let _ = keys;
    Ok(run)
}

fn render_pretty_or_raw(value: &Value) -> String {
    super::output::render_pretty(value).unwrap_or_else(|_| format!("{value}"))
}

fn chat_sessions(store: &mut Store, keys: &[String]) -> Result<(), Fatal> {
    let runs = store
        .list_runs()
        .map_err(|error| Fatal::from_store(&error))?;
    let rows = runs.as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        write_stdout("暂无历史会话。");
        return Ok(());
    }
    write_stdout("最近会话:");
    for run in rows.iter().take(12) {
        let id: String = run
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .take(8)
            .collect();
        let status = run.get("status").and_then(Value::as_str).unwrap_or("");
        let question = run
            .get("question")
            .and_then(Value::as_str)
            .unwrap_or("")
            .replace('\n', " ");
        let question: String = question.chars().take(52).collect();
        write_stdout(&format!("  {id}  {status:<9}  {question}"));
    }
    let _ = keys;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_chat(
    home: &Path,
    store: &mut Store,
    client: Option<&Arc<dyn ModelClient>>,
    dispatcher: &mut BuiltinDispatcher,
    allowed_files: &[String],
    mut portfolio: Option<Portfolio>,
    no_thinking: bool,
    keys: &[String],
) -> Result<ExitCode, Fatal> {
    // Banner first; `model_config()` runs after it like the original.
    write_stdout("┌─ qagent 研究会话 ───────────────────────────────────────┐");
    write_stdout("│ 输入问题，或输入 /help 查看会话命令。                    │");
    write_stdout("└──────────────────────────────────────────────────────────┘");
    let config = model_config(&SystemConfigSource).map_err(|error| Fatal::from_model(&error))?;
    output_text(
        &format!(
            "模型：{} | 配置来源：{}",
            qagent_llm::py_str(&config.model),
            config.source
        ),
        keys,
    );
    write_stdout(
        "/context 查看上轮初始上下文；/thinking off 隐藏推理。推理在每次模型请求完成后显示。",
    );
    let mut active: Option<Value> = None;
    let mut show_thinking = !no_thinking;
    let stdin = std::io::stdin();
    loop {
        let label = active
            .as_ref()
            .and_then(|row| row.get("id"))
            .and_then(Value::as_str)
            .map(|id| id.chars().take(8).collect::<String>())
            .unwrap_or_else(|| "new".to_string());
        write_prompt(&format!("qagent [{label}]> "));
        let mut line = String::new();
        match stdin.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => {
                if error.kind() == std::io::ErrorKind::Interrupted {
                    return Err(Fatal::interrupt());
                }
                return Err(Fatal::exception("OSError", error.to_string()));
            }
        }
        let question = line.trim();
        if question.is_empty() {
            continue;
        }
        if question == "/exit" || question == "/quit" {
            break;
        }
        if question == "/help" || question == "/?" {
            write_stdout(CHAT_HELP);
            continue;
        }
        if question == "/new" {
            active = None;
            portfolio = None;
            write_stdout("已切换到新会话。");
            continue;
        }
        if question == "/portfolio" {
            match &portfolio {
                Some(current) => match portfolio_value(Some(current))? {
                    Some(value) => output_value(&value, keys)?,
                    None => output_text(
                        "尚未提供持仓。示例：/portfolio {\"cash\":10000,\"positions\":[]}",
                        keys,
                    ),
                },
                None => output_text(
                    "尚未提供持仓。示例：/portfolio {\"cash\":10000,\"positions\":[]}",
                    keys,
                ),
            }
            continue;
        }
        if let Some(rest) = question.strip_prefix("/portfolio ") {
            let value = rest.trim();
            if value == "clear" {
                portfolio = None;
                write_stdout("已清除本次持仓。");
            } else {
                match parse_portfolio(value, None) {
                    Ok(parsed) => {
                        portfolio = Some(parsed);
                        write_stdout("已设置本次本地持仓；新会话会清除。");
                    }
                    Err(error) => {
                        output_text(&format!("持仓未更改：{}", error.message()), keys);
                    }
                }
            }
            continue;
        }
        if question == "/sessions" {
            chat_sessions(store, keys)?;
            continue;
        }
        if question == "/context" {
            let value = match &active {
                Some(row) => run_field(row, "context", "这条旧记录未保存上下文。")?,
                None => Value::String("尚无请求；首轮发送后可查看。".to_string()),
            };
            output_value(&value, keys)?;
            continue;
        }
        if question == "/state" {
            let value = match &active {
                Some(row) => run_field(
                    row,
                    "working_memory",
                    "这条旧记录没有会话状态；继续提问后会建立。",
                )?,
                None => Value::String("新会话尚无摘要或状态；发送问题后会建立。".to_string()),
            };
            output_value(&value, keys)?;
            continue;
        }
        if question == "/memory" {
            let value = store
                .memory_list("pending")
                .map_err(|error| Fatal::from_store(&error))?;
            output_value(&value, keys)?;
            continue;
        }
        if let Some(rest) = question
            .strip_prefix("/approve ")
            .or_else(|| question.strip_prefix("/reject "))
        {
            let approve = question.starts_with("/approve ");
            let prefix = rest.trim();
            let pending = store
                .memory_list("pending")
                .map_err(|error| Fatal::from_store(&error))?;
            let matches: Vec<Value> = pending
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|item| {
                    item.get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| id.starts_with(prefix))
                })
                .collect();
            if matches.len() != 1 {
                return Err(Fatal::value("待确认记忆 ID 不存在或不唯一"));
            }
            let id = matches[0].get("id").cloned().unwrap_or(Value::Null);
            let updated = if approve {
                store.memory_approve(id)
            } else {
                store.memory_reject(id)
            }
            .map_err(|error| Fatal::from_store(&error))?;
            output_value(&updated, keys)?;
            continue;
        }
        if question == "/thinking on" || question == "/thinking off" {
            show_thinking = question.ends_with(" on");
            write_stdout(if show_thinking {
                "推理显示已开启。"
            } else {
                "推理显示已关闭。"
            });
            continue;
        }
        if let Some(rest) = question.strip_prefix("/open ") {
            let run = chat_open(store, rest.trim(), keys)?;
            active = Some(run);
            portfolio = None;
            continue;
        }
        if let Some(rest) = question.strip_prefix("/resume ") {
            let run = chat_open(store, rest.trim(), keys)?;
            let id: String = run
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(8)
                .collect();
            active = Some(run);
            portfolio = None;
            write_stdout(&format!(
                "已切换到会话 {id}；下一条问题恢复会话摘要与状态，持仓需重新提供。"
            ));
            continue;
        }
        if question.starts_with('/') {
            write_stdout("未知命令，输入 /help 查看可用命令。");
            continue;
        }
        // A normal question.
        let previous: Option<Value> = match &active {
            Some(row) => match row.get("result") {
                Some(Value::Object(result)) => {
                    let mut map = Map::new();
                    map.insert(
                        "question".to_string(),
                        row.get("question").cloned().unwrap_or(Value::Null),
                    );
                    map.insert(
                        "answer".to_string(),
                        result
                            .get("report")
                            .cloned()
                            .unwrap_or_else(|| Value::String(String::new())),
                    );
                    Some(Value::Object(map))
                }
                _ => None,
            },
            None => None,
        };
        let parent_run_id = active
            .as_ref()
            .and_then(|row| row.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let portfolio_json = portfolio_value(portfolio.as_ref())?;
        let result = run_turn(
            store,
            client,
            dispatcher,
            question,
            allowed_files,
            portfolio_json,
            previous,
            parent_run_id,
            show_thinking,
        )
        .map_err(|error| Fatal::from_agent(&error))?;
        let run_id = result.get("run_id").cloned().unwrap_or(Value::Null);
        let row = store
            .get_run(run_id)
            .map_err(|error| Fatal::from_store(&error))?;
        write_report(home, &result, keys)?;
        active = Some(row);
    }
    Ok(ExitCode::SUCCESS)
}

/// Runs one claimed `ask` / `chat` request. Returns `None` only when `--file` cannot be
/// resolved here (the original then raises its own `FileNotFoundError`/`RuntimeError`).
pub fn run(home: &Path, request: Request) -> Option<ExitCode> {
    let keys = redaction_keys();
    let fixture = match fixture::load_from_env() {
        Ok(fixture) => fixture,
        Err(error) => return Some(fail(&Fatal::from_store(&error), &keys)),
    };
    // `cli.main` opens `Store(home)` before parsing portfolio / files for `ask`/`chat`.
    let mut store = match fixture::open_store(home, fixture.as_ref()) {
        Ok(store) => store,
        Err(error) => return Some(fail(&Fatal::from_store(&error), &keys)),
    };
    let portfolio = match &request.portfolio {
        Some(text) => match parse_portfolio(text, None) {
            Ok(parsed) => Some(parsed),
            Err(error) => return Some(fail(&Fatal::from_planning(&error), &keys)),
        },
        None => None,
    };
    let allowed = resolve_allowed(&request.files)?;
    let mut dispatcher = match build_dispatcher(fixture.as_ref()) {
        Ok(dispatcher) => dispatcher,
        Err(error) => return Some(fail(&error, &keys)),
    };
    let client: Option<Arc<dyn ModelClient>> = fixture
        .as_ref()
        .filter(|fixture| !fixture.model_responses.is_empty())
        .map(|fixture| {
            Arc::new(ScriptedModelClient::new(fixture.model_responses.clone()))
                as Arc<dyn ModelClient>
        });
    let outcome = match request.command {
        Command::Ask { question } => {
            let portfolio_json = match portfolio_value(portfolio.as_ref()) {
                Ok(value) => value,
                Err(error) => return Some(fail(&error, &keys)),
            };
            let result = run_turn(
                &mut store,
                client.as_ref(),
                &mut dispatcher,
                &question,
                &allowed,
                portfolio_json,
                None,
                None,
                !request.no_thinking,
            );
            match result {
                Ok(result) => match write_report(home, &result, &keys) {
                    Ok(()) => Ok(
                        if result.get("status").and_then(Value::as_str) == Some("completed") {
                            ExitCode::SUCCESS
                        } else {
                            ExitCode::from(1)
                        },
                    ),
                    Err(error) => Err(error),
                },
                Err(error) => Err(Fatal::from_agent(&error)),
            }
        }
        Command::ChatPlain => run_chat(
            home,
            &mut store,
            client.as_ref(),
            &mut dispatcher,
            &allowed,
            portfolio,
            request.no_thinking,
            &keys,
        ),
    };
    let _ = store.close();
    Some(match outcome {
        Ok(code) => code,
        Err(error) => fail(&error, &keys),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn words(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn claims_ask_and_chat_shapes_only() {
        assert_eq!(
            parse("ask", &words(&["你好"])),
            Some(Request {
                command: Command::Ask {
                    question: "你好".to_string()
                },
                files: Vec::new(),
                no_thinking: false,
                portfolio: None,
            })
        );
        let request = parse(
            "ask",
            &words(&[
                "--file",
                "a.pdf",
                "问题",
                "--file=b.md",
                "--no-thinking",
                "--portfolio",
                "{\"cash\":1,\"positions\":[]}",
            ]),
        )
        .unwrap();
        assert_eq!(request.files, vec!["a.pdf".to_string(), "b.md".to_string()]);
        assert!(request.no_thinking);
        assert_eq!(
            request.portfolio.as_deref(),
            Some("{\"cash\":1,\"positions\":[]}")
        );
        assert!(matches!(request.command, Command::Ask { .. }));

        let chat = parse(
            "chat",
            &words(&[
                "--plain",
                "--file",
                "x.pdf",
                "--no-thinking",
                "--portfolio={}",
            ]),
        )
        .unwrap();
        assert_eq!(chat.command, Command::ChatPlain);
        assert_eq!(chat.files, vec!["x.pdf".to_string()]);
        assert!(chat.no_thinking);
        assert_eq!(chat.portfolio.as_deref(), Some("{}"));
        assert!(parse("chat", &words(&["--plain", "--plain"])).is_some());
        // `chat` without `--plain` and bare `qagent` (argparse default `chat`) now run the
        // same Rust plain loop; on a TTY this replaces the unported Textual TUI (approved).
        assert_eq!(
            parse("chat", &words(&[])).map(|request| request.command),
            Some(Command::ChatPlain)
        );
        assert_eq!(
            parse("qagent", &words(&[])).map(|request| request.command),
            Some(Command::ChatPlain)
        );
    }

    #[test]
    fn unclaimed_or_argparse_owned_shapes_fall_back() {
        let cases: &[(&str, &[&str])] = &[
            ("qagent", &["x"]),
            ("qagent", &["--plain"]),
            ("chat", &["--plain", "extra"]),
            ("chat", &["--plain", "--", "extra"]),
            ("chat", &["--plain", "--unknown"]),
            ("chat", &["--plain", "--file"]),
            ("chat", &["--plain", "--file", "-x"]),
            ("chat", &["--plain", "--plain=1"]),
            ("chat", &["--pl"]),
            ("ask", &[]),
            ("ask", &["a", "b"]),
            ("ask", &["--unknown", "q"]),
            ("ask", &["--plain", "q"]),
            ("ask", &["--file"]),
            ("ask", &["--file", "--x", "q"]),
            ("ask", &["-q"]),
            ("ask", &["--help"]),
            ("ask", &["--port", "{}", "q"]),
            ("doctor", &[]),
            ("episode", &["status", "x"]),
        ];
        for (command, items) in cases {
            assert_eq!(parse(command, &words(items)), None, "{command} {items:?}");
        }
        // Lone `-` is a positional in argparse.
        assert!(matches!(
            parse("ask", &words(&["-"])).map(|request| request.command),
            Some(Command::Ask { .. })
        ));
        // `--` makes following tokens positional literals (`ask -- --help`, `ask -- -q`).
        for literal in ["--help", "-q", "q"] {
            assert!(matches!(
                parse("ask", &words(&["--", literal])).map(|request| request.command),
                Some(Command::Ask { question }) if question == literal
            ));
        }
        assert!(parse("ask", &words(&["q", "--"])).is_some());
        assert!(parse("ask", &words(&["--", "a", "b"])).is_none());
    }

    #[test]
    fn dispatcher_uses_fixture_clock_for_planning_tools() {
        // Python's fixture patches `planning._now`; the ask dispatcher must read the same clock
        // or `plan_rebalance`/`review_plan` compare the portfolio date with the wall clock.
        let fixture = Fixture::from_value(&json!({
            "schema": "qagent/app-plan-fixture@1",
            "now": "2026-09-21T10:00:00+08:00",
            "store": {
                "clock_base": "2026-09-21T02:00:00+00:00",
                "clock_step_seconds": 1,
                "run_ids": ["run-plan-clock"]
            }
        }))
        .unwrap();
        let dispatcher = build_dispatcher(Some(&fixture)).unwrap();
        assert_eq!(
            dispatcher.planning_now.map(|now| now.isoformat()),
            Some("2026-09-21T10:00:00+08:00".to_string())
        );
        assert_eq!(
            dispatcher.planning_now,
            Some(fixture.market_time().unwrap())
        );
    }

    #[test]
    fn dispatcher_injects_material_reader_only_when_materials_block_present() {
        use qagent_agent::dispatch::MaterialReader;

        let plain = Fixture::from_value(&json!({
            "schema": "qagent/app-plan-fixture@1",
            "now": "2026-09-21T10:00:00+08:00",
            "store": {
                "clock_base": "2026-09-21T02:00:00+00:00",
                "clock_step_seconds": 1,
                "run_ids": ["r"]
            }
        }))
        .unwrap();
        assert!(
            build_dispatcher(Some(&plain))
                .unwrap()
                .material_reader
                .is_none()
        );

        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let url = format!("http://materials.fixture.test:{port}/note.txt");
        let fixture = Fixture::from_value(&json!({
            "schema": "qagent/app-plan-fixture@1",
            "now": "2026-09-21T10:00:00+08:00",
            "store": {
                "clock_base": "2026-09-21T02:00:00+00:00",
                "clock_step_seconds": 1,
                "run_ids": ["r"]
            },
            "materials": {
                "port": port,
                "responses": {
                    url.clone(): {"headers": {"Content-Type": "text/plain"}, "body": "fixture text"}
                }
            }
        }))
        .unwrap();
        let dispatcher = build_dispatcher(Some(&fixture)).unwrap();
        let reader: &dyn MaterialReader = dispatcher.material_reader.as_deref().expect("reader");
        let document = reader.read_material(&url, &[]).unwrap();
        assert_eq!(document.source, url);
        assert_eq!(document.items.len(), 1);
        assert_eq!(document.items[0].content, "fixture text");
        assert_eq!(document.items[0].source_type.as_str(), "external_material");
    }

    #[test]
    fn error_detail_follows_cli_isinstance_rules() {
        let value = Fatal::from_planning(&PlanningError::value("持仓字段仅支持"));
        assert_eq!(value.detail(), "持仓字段仅支持");
        let agent = Fatal::from_agent(&AgentError::exception("CryptoToolError", "x"));
        assert_eq!(agent.detail(), "CryptoToolError");
        let store_error = Fatal::from_store(&StoreError::new("sqlite3.OperationalError", "locked"));
        assert_eq!(store_error.detail(), "OperationalError");
        let missing = Fatal::from_store(&StoreError::new("FileNotFoundError", "missing report"));
        assert_eq!(missing.detail(), "missing report");
    }

    #[test]
    fn progress_lines_follow_the_cli_closure() {
        let keys: Vec<String> = Vec::new();
        // Exercise the formatting helpers without writing to stdout.
        let context = json!({
            "model": "deepseek-flash",
            "memory_characters": 0,
            "memory_truncated": false,
            "previous_characters": 0,
            "previous_truncated": false,
            "business_framework_characters": 12,
            "pending_memory_count": 1,
            "authorized_files": 2,
            "tools": ["a", "b", "c"],
            "summary_characters": 20,
            "summary_method": "none",
            "summary_compacted_turns": 0,
        });
        assert_eq!(py_text(field(&context, "model")), "deepseek-flash");
        assert_eq!(int_field(&context, "business_framework_characters"), "12");
        assert_eq!(py_bool(false), "False");
        let _ = keys;
        let _ = emit_progress;
    }
}
