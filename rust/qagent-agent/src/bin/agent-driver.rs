//! Offline differential driver for `qagent-agent` (no Python, no network, no real model).
//!
//! Usage: `agent-driver <scenarios.json>` prints one compact JSON observation per scenario
//! (one line), mirroring the Python harness in `tests/differential.py`.
//!
//! Scenario fields (all optional unless noted):
//! - `name`, `question`, `responses` (`message` raw response body, `error` {class,message},
//!   `cancelled`, `stream` {events,message} or {chunks[,message]} — with `chunks`, raw
//!   OpenAI chunks are replayed through `streamed_message`'s assembly/validation path);
//! - `env` (LLM_API_KEY etc.); `memories`; `runs` (pre-existing runs for lineage/recall);
//! - `options`: `previous`, `allowed_files`, `portfolio`, `local_context`, `parent_run_id`,
//!   `planning_now`, `expert_now`, `home`, `cancel` (`before`/`after_first_response`),
//!   `export_failure`, budget overrides, `paper_session_id`;
//! - `dispatcher`: `data` fixture (`results`/`errors`), `overrides` keyed by tool name,
//!   `default` (a `result` or `error` mirroring `patch.object(agent, "dispatch", ...)`).

use std::io::Write;
use std::sync::Arc;

use serde_json::{Map, Value};

use qagent_agent::dispatch::{BuiltinDispatcher, ScriptedDataProvider, ScriptedOutcome};
use qagent_agent::testing::{MemoryStore, ScriptedModelClient, ScriptedResponse};
use qagent_agent::{run_research, AgentError, RunOptions};
use qagent_llm::runtime::CancelToken;
use qagent_llm::{pyjson, DumpOptions, ModelClient};

fn obj(entries: Vec<(&str, Value)>) -> Value {
    let mut map = Map::new();
    for (key, value) in entries {
        map.insert(key.to_string(), value);
    }
    Value::Object(map)
}

fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn env_reset() {
    for key in [
        "LLM_API_KEY",
        "FEISHU_APP_SECRET",
        "QAGENT_CONFIG",
        "LLM_MODEL",
        "LLM_BASE_URL",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "no_proxy",
    ] {
        std::env::remove_var(key);
    }
}

fn copy_dir_all(source: &std::path::Path, target: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        let destination = target.join(entry.file_name());
        if path.is_dir() {
            copy_dir_all(&path, &destination)?;
        } else {
            std::fs::copy(&path, &destination)?;
        }
    }
    Ok(())
}

fn is_iso_utc(text: &str) -> bool {
    // `YYYY-MM-DDTHH:MM:SS[.ffffff]+00:00` (no regex dependency in the driver).
    let bytes = text.as_bytes();
    if bytes.len() < 20 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' {
        return false;
    }
    if !text.ends_with("+00:00") {
        return false;
    }
    let body = &text[..text.len() - 6];
    let mut digits = 0;
    for ch in body.chars() {
        if ch.is_ascii_digit() {
            digits += 1;
        } else if matches!(ch, '-' | 'T' | ':' | '.') {
            if ch == '.' && digits < 14 {
                return false;
            }
        } else {
            return false;
        }
    }
    digits >= 14
}

fn normalize(value: &mut Value, home: &str, root: &str) {
    match value {
        Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                if key == "updated_at" && item.is_string() {
                    *item = Value::String("<TS>".to_string());
                    continue;
                }
                if key == "seconds" && item.is_number() {
                    *item = Value::Number(0.into());
                    continue;
                }
                if key == "fetched_at" {
                    if let Some(text) = item.as_str() {
                        if is_iso_utc(text) {
                            *item = Value::String("<TS>".to_string());
                            continue;
                        }
                    }
                }
                normalize(item, home, root);
            }
        }
        Value::Array(items) => {
            for item in items {
                normalize(item, home, root);
            }
        }
        Value::String(text) => {
            if !home.is_empty() && text.contains(home) {
                *text = text.replace(home, "<HOME>");
            }
            if !root.is_empty() && text.contains(root) {
                *text = text.replace(root, "<ROOT>");
            }
            let embedded =
                regex::Regex::new(r#"("fetched_at":\s*")\d{4}-\d{2}-\d{2}T[^"]*?\+00:00""#)
                    .expect("static regex");
            if embedded.is_match(text) {
                *text = embedded.replace_all(text, "${1}<TS>\"").into_owned();
            }
        }
        _ => {}
    }
}

fn script_outcome(value: &Value) -> ScriptedOutcome {
    if let Some(result) = value.get("result") {
        ScriptedOutcome::result(result.clone())
    } else if let Some(error) = value.get("error") {
        ScriptedOutcome::error(
            str_field(error, "class").unwrap_or("ValueError"),
            str_field(error, "message").unwrap_or(""),
        )
    } else {
        ScriptedOutcome::result(Value::Null)
    }
}

fn request_to_value(request: &qagent_llm::ChatRequest) -> Value {
    // Python FakeClient records the `create(**kwargs)` keyword order:
    // main loop: model, messages, tools, max_tokens; compression: model, messages,
    // response_format, max_tokens.
    let mut map = Map::new();
    // Python FakeClient records the raw `model=` kwarg (7/true/1.5/list/dict kept verbatim).
    map.insert(
        "model".to_string(),
        request
            .model_value
            .clone()
            .unwrap_or_else(|| Value::String(request.model.clone())),
    );
    map.insert(
        "messages".to_string(),
        Value::Array(request.messages.clone()),
    );
    if let Some(tools) = &request.tools {
        map.insert("tools".to_string(), Value::Array(tools.clone()));
    }
    if let Some(format) = &request.response_format {
        map.insert("response_format".to_string(), format.clone());
    }
    if let Some(max_tokens) = request.max_tokens {
        map.insert("max_tokens".to_string(), Value::Number(max_tokens.into()));
    }
    Value::Object(map)
}

fn run_scenario(scenario: &Value, counter: usize) -> Value {
    env_reset();
    if let Some(Value::Object(env)) = scenario.get("env") {
        for (key, value) in env {
            if let Some(text) = value.as_str() {
                std::env::set_var(key, text);
            }
        }
    }
    let name = str_field(scenario, "name").unwrap_or("");
    let question = str_field(scenario, "question").unwrap_or("");
    let options_value = scenario.get("options").cloned().unwrap_or(Value::Null);
    // Test-only helper (default off): keep the temporary home so external comparison
    // scripts can inspect the written paper state bytes. Default output is unchanged.
    let keep_home = options_value.get("keep_home").and_then(Value::as_bool) == Some(true);

    let mut store = MemoryStore::new();
    let mut home_string = String::new();
    let root = {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        manifest
            .parent()
            .and_then(std::path::Path::parent)
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    if options_value.get("home").and_then(Value::as_bool) == Some(true) {
        let home = std::env::temp_dir().join(format!(
            "qagent-agent-case-{}-{}",
            std::process::id(),
            counter
        ));
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::create_dir_all(&home);
        home_string = home.to_string_lossy().into_owned();
        store = store.with_home(home.clone());
        if let Some(fixture) = options_value.get("paper_fixture").and_then(Value::as_str) {
            // Copy the shared paper state into the temp home (`<home>/paper/*.json`).
            let source = std::path::Path::new(fixture);
            if let Err(error) = copy_dir_all(source, &home) {
                eprintln!("driver: copy paper fixture failed: {error}");
            }
        }
    }
    if let Some(Value::Array(runs)) = scenario.get("runs") {
        for run in runs {
            let id = str_field(run, "id").unwrap_or("");
            let question = str_field(run, "question").unwrap_or("");
            let status = str_field(run, "status").unwrap_or("completed");
            let result = run.get("result").cloned().unwrap_or(Value::Null);
            store = store.with_run(id, question, status, result);
        }
    }
    if let Some(Value::Array(memories)) = scenario.get("memories") {
        for memory in memories {
            let id = str_field(memory, "id").unwrap_or("memory-1");
            let text = str_field(memory, "text").unwrap_or("");
            let category = str_field(memory, "category").unwrap_or("general");
            let status = str_field(memory, "status").unwrap_or("approved");
            store = store.with_memory(
                id,
                text,
                category,
                status,
                memory.get("updated_at").and_then(Value::as_str),
            );
        }
    }

    // Scripted model responses.
    let mut responses: Vec<ScriptedResponse> = Vec::new();
    if let Some(Value::Array(script)) = scenario.get("responses") {
        for item in script {
            if let Some(raw) = item.get("message") {
                responses.push(ScriptedResponse::Message(raw.clone()));
            } else if let Some(error) = item.get("error") {
                let class = str_field(error, "class").unwrap_or("ValueError");
                if class == "KeyboardInterrupt" {
                    responses.push(ScriptedResponse::Cancelled);
                } else {
                    responses.push(ScriptedResponse::error(
                        class,
                        str_field(error, "message").unwrap_or(""),
                    ));
                }
            } else if item.get("cancelled").and_then(Value::as_bool) == Some(true) {
                responses.push(ScriptedResponse::Cancelled);
            } else if let Some(stream) = item.get("stream") {
                let events = stream
                    .get("events")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|pair| {
                                let pair = pair.as_array()?;
                                Some((
                                    pair.first()?.as_str()?.to_string(),
                                    pair.get(1).cloned().unwrap_or(Value::Null),
                                ))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let message = stream.get("message").cloned().unwrap_or(Value::Null);
                // `chunks` (optional) replays the raw stream through the Python-equivalent
                // `streamed_message` assembly/validation path; without it the pre-baked
                // `events` + `message` pair is used unchanged.
                let chunks = stream
                    .get("chunks")
                    .and_then(Value::as_array)
                    .map(|items| items.to_vec());
                responses.push(ScriptedResponse::Stream {
                    events,
                    message,
                    chunks,
                });
            }
        }
    }
    let cancel_mode = str_field(&options_value, "cancel").unwrap_or("");
    let cancel = CancelToken::new();
    if cancel_mode == "before" {
        cancel.cancel();
    }
    let mut client = ScriptedModelClient::new(responses);
    if cancel_mode == "after_first_response" {
        client = client.with_cancel_after_response(cancel.clone());
    }
    let client = Arc::new(client);

    // Dispatcher wiring.
    let paper_mode = options_value
        .get("paper_session_id")
        .and_then(Value::as_str)
        .is_some();
    let mut dispatcher = if paper_mode {
        BuiltinDispatcher::paper_default()
    } else {
        BuiltinDispatcher::repo_default()
    };
    if let Some(dispatcher_value) = scenario.get("dispatcher") {
        if let Some(data) = dispatcher_value.get("data") {
            let mut provider = ScriptedDataProvider::default();
            if let Some(Value::Object(results)) = data.get("results") {
                for (key, value) in results {
                    provider.results.insert(key.clone(), value.clone());
                }
            }
            if let Some(Value::Object(errors)) = data.get("errors") {
                for (key, value) in errors {
                    provider.errors.insert(
                        key.clone(),
                        (
                            str_field(value, "class")
                                .unwrap_or("ValueError")
                                .to_string(),
                            str_field(value, "message").unwrap_or("").to_string(),
                        ),
                    );
                }
            }
            dispatcher = dispatcher.with_scripted_data(provider);
        }
        if let Some(Value::Object(overrides)) = dispatcher_value.get("overrides") {
            for (tool, outcome) in overrides {
                dispatcher = dispatcher.with_override(tool, script_outcome(outcome));
            }
        }
        if let Some(default) = dispatcher_value.get("default") {
            dispatcher = dispatcher.with_default_override(script_outcome(default));
        }
    }
    if let Some(now) = options_value.get("planning_now").and_then(Value::as_str) {
        if let Some(market_time) = qagent_planning::parse_iso(now) {
            dispatcher.planning_now = Some(market_time);
        }
    }
    if let Some(now) = options_value.get("expert_now").and_then(Value::as_str) {
        if let Some(stamp) = qagent_data::time::parse_python_time(now) {
            dispatcher.expert_now = Some(stamp);
        }
    }
    let expert_paths = options_value
        .get("expert_paths")
        .and_then(Value::as_object)
        .and_then(|paths| {
            Some(qagent_agent::ExpertPaths {
                framework: std::path::PathBuf::from(paths.get("framework")?.as_str()?),
                knowledge: std::path::PathBuf::from(paths.get("knowledge")?.as_str()?),
            })
        });
    if let Some(paths) = &expert_paths {
        dispatcher.expert_paths = paths.clone();
    }
    let mut run_options = RunOptions::default();
    if options_value.get("client").and_then(Value::as_str) != Some("env") {
        run_options.client = Some(client.clone() as Arc<dyn ModelClient>);
    }
    match options_value.get("model") {
        Some(Value::Null) => {}
        Some(value) => {
            // Raw configured model (non-string values are sent verbatim).
            run_options.model_value = Some(value.clone());
        }
        None => run_options.model = Some("fake".to_string()),
    }
    run_options.expert_paths = expert_paths;
    if let Some(previous) = options_value.get("previous") {
        if !previous.is_null() {
            run_options.previous = Some(previous.clone());
        }
    }
    if let Some(Value::Array(files)) = options_value.get("allowed_files") {
        run_options.allowed_files = files
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
    }
    if let Some(portfolio) = options_value.get("portfolio") {
        if !portfolio.is_null() {
            run_options.portfolio = Some(portfolio.clone());
        }
    }
    if let Some(local) = options_value.get("local_context").and_then(Value::as_bool) {
        run_options.local_context = local;
    }
    if let Some(parent) = options_value.get("parent_run_id").and_then(Value::as_str) {
        run_options.parent_run_id = Some(parent.to_string());
    }
    if let Some(session) = options_value
        .get("paper_session_id")
        .and_then(Value::as_str)
    {
        run_options.paper_session_id = Some(session.to_string());
    }
    if let Some(session) = options_value
        .get("episode_session_id")
        .and_then(Value::as_str)
    {
        run_options.episode_session_id = Some(session.to_string());
    }
    if options_value.get("stream").and_then(Value::as_bool) == Some(true) {
        run_options.stream = true;
    }
    if let Some(limit) = options_value.get("max_model_calls").and_then(Value::as_u64) {
        run_options.max_model_calls = limit as usize;
    }
    if let Some(limit) = options_value.get("max_tool_calls").and_then(Value::as_u64) {
        run_options.max_tool_calls = limit as usize;
    }
    if let Some(limit) = options_value.get("max_experiments").and_then(Value::as_u64) {
        run_options.max_experiments = limit as usize;
    }
    if let Some(now) = options_value.get("planning_now").and_then(Value::as_str) {
        if let Some(market_time) = qagent_planning::parse_iso(now) {
            run_options.planning_now = Some(market_time);
        }
    }
    if let Some(now) = options_value.get("expert_now").and_then(Value::as_str) {
        if let Some(stamp) = qagent_data::time::parse_python_time(now) {
            run_options.expert_now = Some(stamp);
        }
    }
    if let Some(failure) = options_value.get("export_failure") {
        run_options.export_failure = Some(AgentError::new(
            str_field(failure, "class").unwrap_or("OSError"),
            str_field(failure, "message").unwrap_or(""),
        ));
    }
    if let Some(failure) = options_value.get("client_failure") {
        run_options.client_failure = Some(AgentError::new(
            str_field(failure, "class").unwrap_or("ValueError"),
            str_field(failure, "message").unwrap_or(""),
        ));
    }
    run_options.cancel = cancel.clone();
    run_options.dispatcher =
        Some(&mut dispatcher as &mut dyn qagent_agent::dispatch::ToolDispatcher);

    let mut progress: Vec<(String, Value)> = Vec::new();
    let progress_raise = options_value
        .get("progress_raise")
        .and_then(|value| match value {
            Value::String(message) => Some((None::<String>, message.clone())),
            Value::Object(map) => Some((
                map.get("kind").and_then(Value::as_str).map(str::to_string),
                map.get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("progress boom")
                    .to_string(),
            )),
            _ => None,
        });
    let mut binding = |kind: &str, value: Value| {
        if let Some((kind_filter, message)) = &progress_raise {
            if kind_filter.as_deref().is_none_or(|wanted| wanted == kind) {
                panic!("{message}");
            }
        }
        progress.push((kind.to_string(), value));
    };
    run_options.on_progress = Some(&mut binding as &mut (dyn FnMut(&str, Value) + Send));

    let result = run_research(question, &mut store, run_options);
    drop(binding);

    let mut observation = Map::new();
    observation.insert("name".to_string(), Value::String(name.to_string()));
    match result {
        Ok(result) => {
            let exports = result.get("memory_exports").cloned();
            observation.insert("result".to_string(), result);
            observation.insert("events".to_string(), Value::Array(store.events()));
            observation.insert(
                "requests".to_string(),
                Value::Array(
                    client
                        .requests()
                        .iter()
                        .map(request_to_value)
                        .collect::<Vec<_>>(),
                ),
            );
            observation.insert(
                "progress".to_string(),
                Value::Array(
                    progress
                        .iter()
                        .map(|(kind, value)| {
                            Value::Array(vec![Value::String(kind.clone()), value.clone()])
                        })
                        .collect(),
                ),
            );
            observation.insert(
                "finished".to_string(),
                store.finished.clone().unwrap_or(Value::Null),
            );
            observation.insert(
                "finish_calls".to_string(),
                Value::Array(
                    store
                        .finish_calls
                        .iter()
                        .map(|(run_id, result, status)| {
                            obj(vec![
                                ("run_id", Value::String(run_id.clone())),
                                ("status", Value::String(status.clone())),
                                ("result", result.clone()),
                            ])
                        })
                        .collect(),
                ),
            );
            observation.insert(
                "create_calls".to_string(),
                Value::Array(
                    store
                        .create_calls
                        .iter()
                        .map(|(question, kind)| {
                            obj(vec![
                                ("question", Value::String(question.clone())),
                                ("kind", Value::String(kind.clone())),
                            ])
                        })
                        .collect(),
                ),
            );
            observation.insert("memories".to_string(), Value::Array(store.memories()));
            let mut snapshots = Map::new();
            for (id, payload) in store.snapshots() {
                snapshots.insert(id, payload);
            }
            observation.insert("snapshots".to_string(), Value::Object(snapshots));
            if let Some(exports) = exports {
                let mut files = Map::new();
                if let Some(json_path) = exports.get("json").and_then(Value::as_str) {
                    if let Ok(text) = std::fs::read_to_string(json_path) {
                        if let Ok(value) = serde_json::from_str::<Value>(&text) {
                            files.insert("json".to_string(), value);
                        }
                    }
                }
                if let Some(text_path) = exports.get("text").and_then(Value::as_str) {
                    if let Ok(text) = std::fs::read_to_string(text_path) {
                        files.insert("text".to_string(), Value::String(text));
                    }
                }
                observation.insert("memory_export_files".to_string(), Value::Object(files));
            }
        }
        Err(error) => {
            observation.insert(
                "error".to_string(),
                obj(vec![
                    ("class", Value::String(error.class.clone())),
                    ("message", Value::String(error.message.clone())),
                ]),
            );
        }
    }
    let mut observation = Value::Object(observation);
    // Remove temp home after observation was built (paths are normalized below).
    if !home_string.is_empty() && !keep_home {
        let _ = std::fs::remove_dir_all(&home_string);
    }
    normalize(&mut observation, &home_string, &root);
    if let Some(Value::String(text)) = observation
        .get_mut("memory_export_files")
        .and_then(|files| files.get_mut("text"))
    {
        let iso = regex::Regex::new(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?\+00:00")
            .expect("static regex");
        *text = iso.replace_all(text, "<TS>").into_owned();
    }
    observation
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: agent-driver <scenarios.json>");
        std::process::exit(2);
    }
    let text = std::fs::read_to_string(&args[0]).expect("read scenarios");
    let scenarios: Value = serde_json::from_str(&text).expect("parse scenarios JSON");
    let Value::Array(cases) = scenarios else {
        eprintln!("scenarios must be a JSON array");
        std::process::exit(2);
    };
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    for (index, scenario) in cases.iter().enumerate() {
        let observation = run_scenario(scenario, index + 1);
        let line = pyjson::dumps(&observation, &DumpOptions::compact())
            .unwrap_or_else(|error| format!("{{\"driver_error\":{error:?}}}"));
        writeln!(out, "{line}").expect("write observation");
    }
    let _ = out.flush();
}
