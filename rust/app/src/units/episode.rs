//! `episode status|export|assess|create|run`: the `episode` branches of
//! `src/qagent/cli.py` wired onto the direct `rust/qagent-episode` port and the
//! `qagent-integration` agent/episode bridge (real `run_research` + `EpisodeBridge`).
//!
//! The original opens `home` (`QAGENT_HOME`), calls
//! `episode.observe_episode` / `episode_runner.export_episode` /
//! `trajectory.assess_episode(episode.episode_trajectory(...))`, prints the cleaned value with
//! `output()` and exits 1 only when the result is a dict whose `status` is `partial`/`failed`.
//! Errors follow `cli.main`'s `错误: <clean(detail)>` rule (exit 1). `episode create` uses the
//! `DataClientProvider` (production `DataClient`, or offline fixture data/clock/episode
//! id/sources under `QAGENT_APP_FIXTURE`); `episode run` uses `AppRunnerBackend` over the real
//! SQLite `Store` and a shared `Store` per batch, injecting the scripted model client only in
//! fixture mode. Argparse-owned shapes (missing/extra args, `-`-prefixed IDs, `--`,
//! abbreviations) and unresolvable/invalid `--source-packet` files stay on the Python path.

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use qagent_agent::RunOptions as AgentRunOptions;
use qagent_data::time::{Clock, FixedClock, PyDateTime, SystemClock};
use qagent_episode::provider::{DataClientProvider, HistorySource};
use qagent_episode::runner::{
    RunOptions as EpisodeRunOptions, RunReply, RunRequest, RunnerBackend, downcast_client,
};
use qagent_episode::{CreateOptions, EpisodeError, Json, SourcesInput};
use qagent_integration::EpisodeAgentBridge;
use qagent_llm::ModelClient;
use serde_json::Value;
use store::{Store, StoreError};

use super::commands::{format_error, redaction_keys};
use super::fixture::{self, Fixture};
use super::home::{UserEnv, resolve_strict};
use super::output::{clean_text, render_output, write_stderr, write_stdout};
use super::plan::{negative_number, parse_float_arg, positional};

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Status(String),
    Export(String),
    Assess(String),
    Create(CreateArgs),
    Run(RunArgs),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CreateArgs {
    pub start: String,
    pub end: String,
    pub symbols: Vec<String>,
    pub initial_cash: Option<f64>,
    pub source: String,
    pub event: String,
    pub hypothesis: String,
    pub source_packet: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunArgs {
    pub id: String,
    pub steps: i64,
    pub stream: bool,
    pub continue_after_partial: bool,
}

/// Parses one recorded command shape; `None` means "not claimed, run the original".
pub fn parse(command: &str, args: &[OsString]) -> Option<Request> {
    if command != "episode" {
        return None;
    }
    let words: Vec<&str> = args.iter().map(|arg| arg.to_str()).collect::<Option<_>>()?;
    if let Some(action) = words.first().copied() {
        if action == "create" {
            return parse_create(&words[1..]).map(Request::Create);
        }
        if action == "run" {
            return parse_run(&words[1..]).map(Request::Run);
        }
    }
    let (action, rest) = words.split_first()?;
    let id = single_positional(rest)?;
    match *action {
        "status" => Some(Request::Status(id)),
        "export" => Some(Request::Export(id)),
        "assess" => Some(Request::Assess(id)),
        _ => None,
    }
}

/// `--` is argparse's end-of-options marker: tokens after it are positional literals (even if
/// they look like options); tokens before it must be plain positionals for these commands.
fn single_positional(words: &[&str]) -> Option<String> {
    let (before, after) = match words.iter().position(|word| *word == "--") {
        Some(index) => (&words[..index], &words[index + 1..]),
        None => (words, &[][..]),
    };
    let mut tokens: Vec<&str> = Vec::with_capacity(before.len() + after.len());
    for word in before {
        if !is_positional(word) {
            return None;
        }
        tokens.push(word);
    }
    tokens.extend(after.iter().copied());
    match tokens.as_slice() {
        [only] => Some((*only).to_string()),
        _ => None,
    }
}

/// `episode create --start S --end E [--symbols S...] [--initial-cash F] [--source a|t]
/// --event TEXT --hypothesis TEXT [--source-packet FILE]` (argparse options in any order).
fn parse_create(words: &[&str]) -> Option<CreateArgs> {
    let mut start: Option<String> = None;
    let mut end: Option<String> = None;
    let mut symbols: Option<Vec<String>> = None;
    let mut initial_cash: Option<f64> = None;
    let mut source: Option<String> = None;
    let mut event: Option<String> = None;
    let mut hypothesis: Option<String> = None;
    let mut source_packet: Option<String> = None;
    let mut index = 0usize;
    while index < words.len() {
        let word = words[index];
        if word == "--" {
            return None;
        }
        let (name, inline) = match word.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (word, None),
        };
        if !matches!(
            name,
            "--start"
                | "--end"
                | "--symbols"
                | "--initial-cash"
                | "--source"
                | "--event"
                | "--hypothesis"
                | "--source-packet"
        ) {
            // Bare positionals, unknown/abbreviated options and help flags are argparse's.
            return None;
        }
        if name == "--symbols" {
            let mut values: Vec<String> = Vec::new();
            if let Some(value) = inline {
                values.push(value.to_string());
                index += 1;
            } else {
                let first = *words.get(index + 1)?;
                if first.starts_with('-') {
                    return None;
                }
                index += 1;
            }
            while index < words.len() && !words[index].starts_with('-') {
                if words[index] == "--" {
                    return None;
                }
                values.push(words[index].to_string());
                index += 1;
            }
            if values.is_empty() {
                return None;
            }
            symbols = Some(values);
            continue;
        }
        let value: String;
        if let Some(inline) = inline {
            value = inline.to_string();
            index += 1;
        } else {
            let next = *words.get(index + 1)?;
            if next.starts_with('-') && !negative_number(next) {
                return None;
            }
            value = next.to_string();
            index += 2;
        }
        match name {
            "--start" => start = Some(value),
            "--end" => end = Some(value),
            "--initial-cash" => {
                let parsed = parse_float_arg(&value)?;
                // Non-finite tokens stay with Python (Decimal(nan) raises a different class).
                if !parsed.is_finite() {
                    return None;
                }
                initial_cash = Some(parsed);
            }
            "--source" => {
                if value != "akshare" && value != "tencent" {
                    return None;
                }
                source = Some(value);
            }
            "--event" => event = Some(value),
            "--hypothesis" => hypothesis = Some(value),
            "--source-packet" => source_packet = Some(value),
            _ => return None,
        }
    }
    Some(CreateArgs {
        start: start?,
        end: end?,
        symbols: symbols.unwrap_or_else(|| vec!["510300".to_string()]),
        initial_cash,
        source: source.unwrap_or_else(|| "tencent".to_string()),
        event: event?,
        hypothesis: hypothesis?,
        source_packet,
    })
}

/// `episode run ID [--steps N] [--stream] [--continue-after-partial]`.
fn parse_run(words: &[&str]) -> Option<RunArgs> {
    let mut state = RunArgsState::default();
    if let Some(marker) = words.iter().position(|word| *word == "--") {
        // argparse's positional pattern `(-*A-*)` only absorbs a `--` marker directly before
        // the ID (`options -- ID`) or directly after it (`options ID --`). A marker after
        // options that follow the ID is reported as an extra, so leave those shapes to Python.
        // After the marker any single token is the literal ID (argparse sees it as positional);
        // the ID before a trailing marker must itself be positional.
        if marker + 2 == words.len() {
            let id = words[marker + 1];
            parse_run_options(&words[..marker], &mut state, false)?;
            state.id = Some(id.to_string());
        } else if marker + 1 == words.len() {
            let id = *words.get(marker.checked_sub(1)?)?;
            if !is_positional(id) {
                return None;
            }
            parse_run_options(&words[..marker - 1], &mut state, false)?;
            state.id = Some(id.to_string());
        } else {
            return None;
        }
    } else {
        parse_run_options(words, &mut state, true)?;
    }
    Some(RunArgs {
        id: state.id?,
        steps: state.steps.unwrap_or(60),
        stream: state.stream,
        continue_after_partial: state.continue_after_partial,
    })
}

#[derive(Default)]
struct RunArgsState {
    id: Option<String>,
    steps: Option<i64>,
    stream: bool,
    continue_after_partial: bool,
}

/// `episode run` options in any order; `allow_id` admits the single positional ID (no-marker
/// form), while option-only prefixes (`options -- ID` / `options ID --`) reject positionals.
fn parse_run_options(tokens: &[&str], state: &mut RunArgsState, allow_id: bool) -> Option<()> {
    let mut index = 0usize;
    while index < tokens.len() {
        let word = tokens[index];
        if word == "--stream" {
            state.stream = true;
            index += 1;
            continue;
        }
        if word == "--continue-after-partial" {
            state.continue_after_partial = true;
            index += 1;
            continue;
        }
        if word == "--steps" || word.starts_with("--steps=") {
            let raw: &str;
            if let Some(inline) = word.strip_prefix("--steps=") {
                raw = inline;
                index += 1;
            } else {
                let next = *tokens.get(index + 1)?;
                if next.starts_with('-') && !negative_number(next) {
                    return None;
                }
                raw = next;
                index += 2;
            }
            // Python `int(...)` spellings; out-of-range integers saturate, and `run_episode`'s
            // 1..150 validation rejects them with the original's message.
            state.steps = Some(super::pynum::int_saturated(raw)?);
            continue;
        }
        if word.starts_with('-') && word != "-" {
            return None;
        }
        if !allow_id || state.id.is_some() || !positional(word) {
            return None;
        }
        state.id = Some(word.to_string());
        index += 1;
    }
    Some(())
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
        Request::Create(_) | Request::Run(_) => unreachable!("handled by run"),
    }
}

fn store_to_episode(error: StoreError) -> EpisodeError {
    EpisodeError::new(error.class, error.message)
}

/// `cli.py` `episode create`: resolve the optional source packet (or the fixture archive),
/// create the SQLite creation run, freeze the snapshot via `qagent-episode` over the
/// injected/fixture or production `DataClientProvider`, then persist `creation_run_id`.
fn run_create(home: &Path, args: CreateArgs, keys: &[String]) -> Option<ExitCode> {
    let fixture = match fixture::load_from_env() {
        Ok(fixture) => fixture,
        Err(error) => return Some(fail_store(&error)),
    };
    let mut store = match fixture::open_store(home, fixture.as_ref()) {
        Ok(store) => store,
        Err(error) => return Some(fail_store(&error)),
    };
    // Source packet: `Path(args.source_packet).expanduser().resolve(strict=True)`, size bound,
    // then `json.loads`. Unresolvable/invalid packets fall back so Python keeps its own error.
    let sources: Option<Json> = if let Some(packet) = &args.source_packet {
        let env = UserEnv::from_process();
        let cwd = std::env::current_dir().ok()?;
        let path = resolve_strict(std::ffi::OsStr::new(packet), &env, &cwd)?;
        let metadata = std::fs::metadata(&path).ok()?;
        if metadata.len() > 2_000_000 {
            return Some(fail(&EpisodeError::value("来源包超过大小上限"), keys));
        }
        let text = std::fs::read_to_string(&path).ok()?;
        let value: Value = serde_json::from_str(&text).ok()?;
        let json = Json::from_serde(&value).ok()?;
        Some(json)
    } else if let Some(fixture) = &fixture {
        match &fixture.episode_sources {
            Some(value) => match Json::from_serde(value) {
                Ok(json) => Some(json),
                Err(_) => return None,
            },
            None => None,
        }
    } else {
        None
    };
    let sources = match sources {
        Some(value) => SourcesInput::Value(value),
        None => SourcesInput::DefaultArchive,
    };
    let creation_id = match store.create_run("trade research episode creation", "episode_create") {
        Ok(id) => id,
        Err(error) => return Some(fail_store(&error)),
    };
    let history_source = HistorySource::parse(&args.source)?;
    let provider = match build_provider(fixture.as_ref()) {
        Ok(provider) => provider,
        Err(error) => {
            let episode_error = store_to_episode(error);
            record_creation_failure(&mut store, &creation_id, &args, &episode_error);
            return Some(fail(&episode_error, keys));
        }
    };
    let opportunity = Json::object(vec![
        ("event", Json::Str(args.event.clone())),
        ("hypothesis", Json::Str(args.hypothesis.clone())),
        (
            "discovery_scope",
            Json::Str("user_supplied_research_lead".to_string()),
        ),
    ]);
    let options = CreateOptions {
        symbols: Some(args.symbols.clone()),
        initial_cash: args.initial_cash.map(Json::float),
        histories: None,
        calendar: None,
        history_source,
        sources,
        opportunity: Some(opportunity),
        provider: Some(&provider.0),
        clock: Some(provider.1.clone()),
    };
    let episode_id = fixture
        .as_ref()
        .and_then(|fixture| fixture.episode_ids.first())
        .map(String::as_str);
    match qagent_episode::episode::create_episode_with_id(
        home,
        &args.start,
        &args.end,
        &options,
        episode_id,
    ) {
        Ok(mut result) => {
            if let Json::Object(entries) = &mut result {
                entries.push((
                    "creation_run_id".to_string(),
                    Json::Str(creation_id.clone()),
                ));
            }
            let value = match json_to_value(&result) {
                Ok(value) => value,
                Err(error) => return Some(fail_store(&error)),
            };
            let cleaned = match super::output::clean_value(&value, keys) {
                Ok(cleaned) => cleaned,
                Err(error) => return Some(fail_store(&error)),
            };
            if let Err(error) = store.finish_run(creation_id.clone(), cleaned, "completed") {
                return Some(fail_store(&error));
            }
            let _ = store.close();
            print_result(&result, keys)
        }
        Err(error) => {
            record_creation_failure(&mut store, &creation_id, &args, &error);
            let _ = store.close();
            Some(fail(&error, keys))
        }
    }
}

fn record_creation_failure(
    store: &mut Store,
    creation_id: &str,
    args: &CreateArgs,
    error: &EpisodeError,
) {
    let symbols = Json::Array(args.symbols.iter().cloned().map(Json::Str).collect());
    let failure = Json::object(vec![
        ("error", Json::Str(error.class_name().to_string())),
        ("start", Json::Str(args.start.clone())),
        ("end", Json::Str(args.end.clone())),
        ("symbols", symbols),
        ("source", Json::Str(args.source.clone())),
    ]);
    if let Ok(value) = failure.to_serde() {
        let _ = store.finish_run(creation_id.to_string(), value, "failed");
    }
}

type ProviderBundle = (DataClientProvider, Arc<dyn Clock>);

fn build_provider(fixture: Option<&Fixture>) -> Result<ProviderBundle, StoreError> {
    let client = fixture::build_client(fixture)?;
    let clock: Arc<dyn Clock> = match fixture {
        Some(fixture) => {
            let now = fixture.market_time()?;
            Arc::new(FixedClock(PyDateTime::from_epoch_micros(
                now.unix_micros(),
                0,
            )))
        }
        None => Arc::new(SystemClock),
    };
    let provider = DataClientProvider::new(Arc::new(client), clock.clone());
    Ok((provider, clock))
}

/// Real `RunnerBackend`: the episode runner's `run_research` is the actual
/// `qagent_agent::run_research` loop over the real SQLite `Store`, with
/// `EpisodeAgentBridge` from `qagent-integration`; fixture mode injects the scripted model
/// client and deterministic store hooks (no network/live model).
struct AppRunnerBackend {
    store: Mutex<Store>,
    bridge: EpisodeAgentBridge,
    default_client: Option<Arc<dyn ModelClient>>,
    fixture_client: bool,
    results: Mutex<Vec<Value>>,
}

impl RunnerBackend for AppRunnerBackend {
    fn run_research(&self, request: &mut RunRequest<'_>) -> Result<RunReply, EpisodeError> {
        let model = request.model.clone();
        let client = request
            .client
            .as_ref()
            .and_then(downcast_client::<dyn ModelClient>)
            .or_else(|| self.default_client.clone());
        let question = request.question.clone();
        let episode_id = request.episode_id.clone();
        let mut callback_slot = request.on_progress.take();
        let mut forward = |kind: &str, value: Value| {
            if let Some(callback) = callback_slot.as_deref_mut() {
                callback(kind, value);
            }
        };
        // Fixture `client_from_env` stand-in: Python's owned-client flag is true for the CLI
        // (client None), so `model_run` stays true with the injected scripted client too.
        let options = AgentRunOptions {
            model,
            client,
            stream: request.stream,
            episode_session_id: Some(episode_id),
            episode: Some(&self.bridge),
            on_progress: Some(&mut forward),
            client_is_openai: self.fixture_client && request.client.is_none(),
            ..AgentRunOptions::default()
        };
        let mut store = self
            .store
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let outcome = qagent_agent::run_research(&question, &mut *store, options);
        drop(store);
        request.on_progress = callback_slot.take();
        let result = outcome.map_err(|error| EpisodeError::new(error.class, error.message))?;
        self.results
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(result.clone());
        let run_id = result
            .get("run_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let status = result
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("partial")
            .to_string();
        let steps_value = result
            .get("episode_steps")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        let steps_json = Json::from_serde(&steps_value).map_err(EpisodeError::value)?;
        let episode_steps = steps_json
            .as_array()
            .map(|items| items.to_vec())
            .unwrap_or_default();
        Ok(RunReply {
            run_id,
            status,
            episode_steps,
        })
    }
}

/// `cli.py` `episode run`: real `run_episode` over the real agent loop + episode bridge,
/// persisting state, run rows and memory exports under `QAGENT_HOME`.
fn run_episode_cli(home: &Path, args: RunArgs, keys: &[String]) -> ExitCode {
    let fixture = match fixture::load_from_env() {
        Ok(fixture) => fixture,
        Err(error) => return fail_store(&error),
    };
    let store = match fixture::open_store(home, fixture.as_ref()) {
        Ok(store) => store,
        Err(error) => return fail_store(&error),
    };
    let protocol = match qagent_episode::load_default_protocol() {
        Ok(protocol) => protocol,
        Err(error) => return fail(&error, keys),
    };
    let bridge = EpisodeAgentBridge::new(home, protocol);
    let (default_client, fixture_client) = match fixture
        .as_ref()
        .filter(|fixture| !fixture.model_responses.is_empty())
    {
        Some(fixture) => (
            Some(Arc::new(qagent_agent::testing::ScriptedModelClient::new(
                fixture.model_responses.clone(),
            )) as Arc<dyn ModelClient>),
            true,
        ),
        None => (None, false),
    };
    let backend = AppRunnerBackend {
        store: Mutex::new(store),
        bridge,
        default_client,
        fixture_client,
        results: Mutex::new(Vec::new()),
    };
    let options = EpisodeRunOptions {
        steps: args.steps,
        include_review: true,
        continue_after_partial: args.continue_after_partial,
        stream: args.stream,
        model: None,
        client: None,
    };
    // Fixture seam: deterministic `episode.uuid.uuid4().hex` replacements (step ids) matching
    // the original CLI recording's patched `episode.uuid`; production leaves them random.
    let fixed_ids = fixture
        .as_ref()
        .map(|fixture| fixture.episode_ids.clone())
        .unwrap_or_default();
    if !fixed_ids.is_empty() {
        qagent_episode::episode::set_uuid_sequence(fixed_ids);
    }
    let outcome = qagent_episode::run_episode(home, &args.id, &options, &backend, None);
    if fixture
        .as_ref()
        .is_some_and(|fixture| !fixture.episode_ids.is_empty())
    {
        qagent_episode::episode::clear_uuid_sequence();
    }
    match outcome {
        Ok(result) => print_result(&result, keys).unwrap_or(ExitCode::from(1)),
        Err(error) => fail(&error, keys),
    }
}

/// Runs one claimed episode request against `home`. Returns `None` to request the Python
/// fallback (only unresolvable source-packet/JSON forms of `episode create`).
pub fn run(home: &Path, request: Request) -> Option<ExitCode> {
    let keys = redaction_keys();
    match request {
        Request::Create(args) => run_create(home, args, &keys),
        Request::Run(args) => Some(run_episode_cli(home, args, &keys)),
        other => {
            // `cli.main` opens `Store(home)` before dispatching `episode`; keep the same order
            // so a store-open failure (bad home, read-only directory) surfaces first.
            let _store = match Store::new(home) {
                Ok(store) => store,
                Err(error) => return Some(fail_store(&error)),
            };
            match execute(home, &other) {
                Ok(value) => print_result(&value, &keys),
                Err(error) => Some(fail(&error, &keys)),
            }
        }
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
        assert_eq!(
            parse("episode", &words(&["status", "--", "a"])),
            Some(Request::Status("a".to_string()))
        );
        assert_eq!(
            parse("episode", &words(&["status", "--", "--help"])),
            Some(Request::Status("--help".to_string()))
        );
        let unclaimed: &[&[&str]] = &[
            &[],
            &["status"],
            &["status", "a", "b"],
            &["status", "-x"],
            &["status", "--help"],
            &["create", "--start", "2025-01-02"],
            &["create", "--end", "2025-01-03"],
            &["create", "--start", "2025-01-02", "--end", "2025-01-03"],
            &["run"],
            &["run", "a", "b"],
            &["run", "a", "--steps"],
            &["run", "a", "--steps", "x"],
            &["run", "a", "--stream=1"],
            &["unknown", "x"],
        ];
        for items in unclaimed {
            assert_eq!(parse("episode", &words(items)), None, "{items:?}");
        }
        assert_eq!(parse("paper", &words(&["status", "x"])), None);
        assert!(matches!(
            parse(
                "episode",
                &words(&[
                    "create",
                    "--start",
                    "2025-01-02",
                    "--end",
                    "2025-01-03",
                    "--event",
                    "e",
                    "--hypothesis",
                    "h"
                ])
            ),
            Some(Request::Create(_))
        ));
        assert!(matches!(
            parse("episode", &words(&["run", "abc", "--steps=1", "--stream"])),
            Some(Request::Run(_))
        ));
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
    fn run_steps_accept_big_ints_and_adjacent_markers() {
        let big = "9".repeat(25);
        match parse("episode", &words(&["run", "id", "--steps", &big])) {
            Some(Request::Run(args)) => assert_eq!(args.steps, i64::MAX),
            other => panic!("expected run request, got {other:?}"),
        }
        // `--` is absorbed only directly before the ID or directly after it; a marker after
        // options that follow the ID is an argparse extra (left to the prelude/fallback).
        assert!(matches!(
            parse("episode", &words(&["run", "--steps", "1", "--", "id"])),
            Some(Request::Run(_))
        ));
        assert!(matches!(
            parse("episode", &words(&["run", "--steps", "1", "id", "--"])),
            Some(Request::Run(_))
        ));
        assert_eq!(
            parse("episode", &words(&["run", "id", "--steps", "1", "--"])),
            None
        );
        assert_eq!(
            parse("episode", &words(&["run", "--", "id", "--steps", "1"])),
            None
        );
        // After `--` any single token is the literal ID (option-like spelling included);
        // the runtime reports `Invalid episode ID` for those.
        for (items, id) in [
            (&["run", "--", "--help"][..], "--help"),
            (&["run", "--", "-h"], "-h"),
            (&["run", "--", "--steps"], "--steps"),
            (&["run", "--", "--"], "--"),
            (&["run", "--steps", "1", "--", "--help"], "--help"),
            (&["status", "--", "--"], "--"),
        ] {
            match parse("episode", &words(items)) {
                Some(Request::Run(args)) => assert_eq!(args.id, id, "{items:?}"),
                Some(Request::Status(found)) => assert_eq!(found, id, "{items:?}"),
                other => panic!("expected claimed literal-ID request for {items:?}, got {other:?}"),
            }
        }
        // A second marker or token after the literal ID is an argparse extra for the prelude.
        assert_eq!(
            parse("episode", &words(&["run", "--", "--help", "--"])),
            None
        );
        assert_eq!(
            parse("episode", &words(&["run", "--", "--help", "extra"])),
            None
        );
        assert_eq!(
            parse("episode", &words(&["run", "--", "--steps", "1"])),
            None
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
