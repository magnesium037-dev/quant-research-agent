//! `qagent paper`: the original `cli.py` paper branch wired onto `rust/qagent-paper`.
//!
//! `list`, `status`, `export` (and the local `create`/`step` flows) run through
//! `qagent_paper::cli::{dispatch, dispatch_with_ledger}` with the same `QAGENT_HOME`, SQLite
//! ledger, redaction, export writer and error/exit-code rules as `src/qagent/cli.py` L251-282.
//! `paper run` is wired through `qagent_paper::runner::run_session` and the real
//! `qagent_agent::run_research` paper mode (`paper_observe`/`paper_step` over the shared
//! SQLite `Store`; fixture `ScriptedModelClient` offline, production `client_from_env`).
//!
//! Only the argument shapes mirrored here are claimed; anything else (including argparse
//! usage errors, `--`, abbreviations, unknown flags) returns `None` from [`parse`] so `main.rs`
//! falls back to the original argparse/Python path.

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use qagent_agent::RunOptions as AgentRunOptions;
use qagent_agent::testing::ScriptedModelClient;
use qagent_data::time::{Clock, FixedClock, PyDateTime};
use qagent_llm::ModelClient;
use qagent_paper::runner::{ResearchCall, ResearchReply, RunnerBackend, run_session};
use qagent_paper::{
    CliDeps, DataClientProvider, Json, PaperError, StoreLedger, dispatch, dispatch_with_ledger,
    status_session,
};
use store::{Store, StoreError};

use super::commands::{format_error, redaction_keys};
use super::fixture::{self, Fixture};
use super::output::clean_text;
use super::plan::{negative_number, parse_float_arg, positional};

/// Parses one recorded paper shape and returns the validated argv for `qagent_paper`;
/// `None` means "not claimed, run the original".
pub fn parse(command: &str, args: &[OsString]) -> Option<Vec<String>> {
    if command != "paper" {
        return None;
    }
    let words: Vec<&str> = args.iter().map(|arg| arg.to_str()).collect::<Option<_>>()?;
    validate(&words)?;
    Some(words.into_iter().map(str::to_string).collect())
}

fn validate(words: &[&str]) -> Option<()> {
    let (action, rest) = words.split_first()?;
    match *action {
        "list" => {
            if rest.is_empty() {
                Some(())
            } else {
                None
            }
        }
        "status" => {
            // `--` ends option parsing when it precedes the ID. A trailing `--` directly after
            // the ID is absorbed by argparse's positional match (`(-*A-*)`), while a `--`
            // after options that follow the ID is reported as an extra (handled by the
            // argparse prelude / fallback). `--` literal IDs stay accepted: `run` reports
            // them as `Invalid paper session ID` like the original.
            match rest {
                ["--", _] => Some(()),
                [id] if is_positional(id) => Some(()),
                [id, "--"] if is_positional(id) => Some(()),
                _ => None,
            }
        }
        "export" => validate_export(rest),
        "create" => validate_create(rest),
        "step" => validate_step(rest),
        "run" => validate_run(rest),
        _ => None,
    }
}

/// `paper run ID [--steps N]` (argparse options in any order, including a `--` marker directly
/// before or after the ID; Python `int` spellings and out-of-range integers included).
fn validate_run(rest: &[&str]) -> Option<()> {
    if let Some(marker) = rest.iter().position(|word| *word == "--") {
        // `[options] -- ID` or `[options] ID --`: the marker is absorbed by the positional
        // match. After the marker any single token is the literal ID (even option-like
        // spelling, which argparse only sees as a positional); the ID before a trailing
        // marker must be positional. Any other placement leaves the marker (or following
        // tokens) as argparse extras.
        if marker + 2 == rest.len() {
            scan_run_options(&rest[..marker])?;
            return Some(());
        }
        if marker + 1 == rest.len() {
            let id = *rest.get(marker.checked_sub(1)?)?;
            if !is_positional(id) {
                return None;
            }
            scan_run_options(&rest[..marker - 1])?;
            return Some(());
        }
        return None;
    }
    let mut positionals = Vec::new();
    let mut index = 0usize;
    while index < rest.len() {
        let word = rest[index];
        if match_option(word, "--steps") {
            let value = take_option(rest, &mut index, "--steps")?;
            int_value(value)?;
        } else if !is_positional(word) {
            return None;
        } else {
            positionals.push(word);
            index += 1;
        }
    }
    (positionals.len() == 1 && is_positional(positionals[0])).then_some(())
}

/// Options-only prefix for `paper run` (`--steps N`); rejects positionals and other options.
fn scan_run_options(tokens: &[&str]) -> Option<()> {
    let mut index = 0usize;
    while index < tokens.len() {
        let word = tokens[index];
        if match_option(word, "--steps") {
            let value = take_option(tokens, &mut index, "--steps")?;
            int_value(value)?;
        } else {
            return None;
        }
    }
    Some(())
}

fn parse_run_request(args: &[String]) -> Option<(String, i64)> {
    let rest = args.get(1..)?;
    // Resolve the ID from the raw tokens: `normalize_numeric_args` strips `--` markers, and a
    // literal ID after `--` may itself look like `--steps=1` or `--`, so it must be read
    // before that stripping (or it would be mistaken for an option / dropped).
    let marker = rest.iter().position(|word| word == "--");
    let mut id: Option<String> = None;
    let mut steps: Option<i64> = None;
    let mut option_end = rest.len();
    if let Some(index) = marker {
        if index + 2 == rest.len() {
            id = Some(rest[index + 1].clone());
            option_end = index;
        } else if index + 1 == rest.len() {
            id = Some(rest.get(index.checked_sub(1)?)?.clone());
            option_end = index - 1;
        } else {
            return None;
        }
    }
    let mut index = 0usize;
    while index < option_end {
        let word = rest[index].as_str();
        if word == "--steps" || word.starts_with("--steps=") {
            let raw = if let Some(value) = word.strip_prefix("--steps=") {
                index += 1;
                value
            } else {
                let value = rest.get(index + 1)?.as_str();
                index += 2;
                value
            };
            steps = Some(int_value(raw)?);
        } else if marker.is_none() && id.is_none() {
            // No marker: a single positional ID may sit before, between or after the options.
            id = Some(rest[index].clone());
            index += 1;
        } else {
            return None;
        }
    }
    Some((id?, steps.unwrap_or(1)))
}

fn is_positional(word: &str) -> bool {
    // argparse treats a `-`-prefixed token matching its negative-number matcher (including
    // Unicode `Nd` digits) as a positional value, not an option.
    positional(word) || negative_number(word)
}

/// argparse only consumes a `-`-prefixed `--opt value` token as the value when it matches the
/// negative-number pattern; `--opt=value` accepts anything.
fn takes_value(word: &str) -> bool {
    is_positional(word)
}

/// Python `int(...)` spellings (whitespace, underscores, mapped Unicode digits). Integers
/// beyond `i64` saturate to the bounds, which every `--limit` / `--steps` range check rejects
/// with the same message the original raises for the Python big integer.
fn int_value(value: &str) -> Option<i64> {
    super::pynum::int_saturated(value)
}

fn float_value(value: &str) -> Option<f64> {
    parse_float_arg(value)
}

/// Rewrites accepted Python numeric spellings (`1_0`, ` 5 `, `５`) to canonical ASCII tokens
/// before handing argv to `qagent_paper::cli`, whose own parser accepts underscores/trimming
/// but not full-width digits.
fn normalize_numeric_args(args: &[String]) -> Vec<String> {
    // `--` markers are consumed by the validators; `qagent_paper::cli` re-parses argv and has
    // no `--` support, so strip the marker before dispatch. Literal IDs that start with `-`
    // (including after `--`) are invalid (only 32-hex IDs are valid) and are rejected in `run`
    // before reaching here, because qagent_paper rejects `-`-prefixed positionals.
    let mut out: Vec<String> = args
        .iter()
        .filter(|arg| arg.as_str() != "--")
        .cloned()
        .collect();
    let numeric = |name: &str| matches!(name, "--limit" | "--steps" | "--initial-cash");
    let canonical = |name: &str, raw: &str| -> Option<String> {
        if name == "--initial-cash" {
            match super::pynum::float(raw) {
                super::pynum::Parsed::Value(value) => Some(format!("{value}")),
                _ => None,
            }
        } else {
            int_value(raw).map(|value| value.to_string())
        }
    };
    let mut index = 0usize;
    while index < out.len() {
        let word = out[index].clone();
        if let Some((name, raw)) = word.split_once('=') {
            if numeric(name)
                && let Some(value) = canonical(name, raw)
            {
                out[index] = format!("{name}={value}");
            }
            index += 1;
            continue;
        }
        if numeric(&word) {
            if let Some(raw) = out.get(index + 1).cloned()
                && let Some(value) = canonical(&word, &raw)
            {
                out[index + 1] = value;
            }
            index += 2;
            continue;
        }
        index += 1;
    }
    out
}

/// Reads `--name` / `--name=value` at `index`, advancing past the consumed tokens.
/// The caller has already matched `--name`; `None` means the argument shape is not claimed.
fn take_option<'a>(rest: &[&'a str], index: &mut usize, name: &str) -> Option<&'a str> {
    let word = *rest.get(*index)?;
    if word == name {
        let next = *rest.get(*index + 1)?;
        if !takes_value(next) {
            return None;
        }
        *index += 2;
        Some(next)
    } else {
        let value = word.strip_prefix(&format!("{name}="))?;
        *index += 1;
        Some(value)
    }
}

fn match_option(word: &str, name: &str) -> bool {
    word == name || word.starts_with(&format!("{name}="))
}

/// Positional ID of a validated `status`/`export`/`step` request, including literals after
/// `--`. Scanning raw tokens keeps a literal `--` ID from being stripped by normalization.
fn positional_id(command: &str, rest: &[String]) -> Option<String> {
    let option_names: &[&str] = match command {
        "status" => &[],
        "export" => &["--limit"],
        "step" => &["--action", "--summary"],
        _ => return None,
    };
    let mut index = 0usize;
    let mut id: Option<String> = None;
    while index < rest.len() {
        let word = rest[index].as_str();
        if let Some((name, _)) = word.split_once('=')
            && option_names.contains(&name)
        {
            index += 1;
            continue;
        }
        if option_names.contains(&word) {
            index += 2;
            continue;
        }
        if id.is_some() {
            return None;
        }
        id = Some(word.to_string());
        index += 1;
    }
    id
}

/// The positional ID when it starts with `-` (negative-number/literal IDs and `--` literals).
/// `qagent_paper::cli` rejects `-`-prefixed positionals before its own `Invalid paper session
/// ID` check; `run` reports the original error directly instead.
fn dash_positional_id(args: &[String]) -> Option<String> {
    let command = args.first()?.as_str();
    if !matches!(command, "status" | "export" | "step") {
        return None;
    }
    let rest = &args[1..];
    let id = match rest.iter().position(|word| word == "--") {
        Some(marker) => match rest.get(marker + 1) {
            Some(literal) => literal.clone(),
            None => rest.get(marker.checked_sub(1)?)?.clone(),
        },
        None => positional_id(command, rest)?,
    };
    id.starts_with('-').then_some(id)
}

/// Effective `--limit` of a validated `export` request (default 150), read from the raw tokens
/// so the `--limit`-before-ID check matches `paper.get_trajectory`'s validation order.
fn export_limit(args: &[String]) -> i64 {
    let mut limit = 150;
    let rest = args.get(1..).unwrap_or(&[]);
    let mut index = 0usize;
    while index < rest.len() {
        let word = rest[index].as_str();
        if let Some(raw) = word.strip_prefix("--limit=") {
            if let Some(value) = int_value(raw) {
                limit = value;
            }
            index += 1;
        } else if word == "--limit" {
            if let Some(raw) = rest.get(index + 1)
                && let Some(value) = int_value(raw)
            {
                limit = value;
            }
            index += 2;
        } else {
            index += 1;
        }
    }
    limit
}

fn validate_export(rest: &[&str]) -> Option<()> {
    if let Some(marker) = rest.iter().position(|word| *word == "--") {
        // `[options] -- ID` (literal ID after the marker) or `[options] ID --` (the marker
        // immediately follows the ID). A marker after options that follow the ID is an
        // argparse extra, not a valid end-of-options marker.
        if marker + 2 == rest.len() {
            scan_export_options(&rest[..marker])?;
            return Some(());
        }
        if marker + 1 == rest.len() {
            let id = *rest.get(marker.checked_sub(1)?)?;
            if !is_positional(id) {
                return None;
            }
            scan_export_options(&rest[..marker - 1])?;
            return Some(());
        }
        return None;
    }
    let mut positionals = Vec::new();
    let mut index = 0usize;
    while index < rest.len() {
        let word = rest[index];
        if match_option(word, "--limit") {
            let value = take_option(rest, &mut index, "--limit")?;
            int_value(value)?;
        } else if !is_positional(word) {
            return None;
        } else {
            positionals.push(word);
            index += 1;
        }
    }
    (positionals.len() == 1 && is_positional(positionals[0])).then_some(())
}

/// Options-only prefix for `paper export` (`--limit N`).
fn scan_export_options(tokens: &[&str]) -> Option<()> {
    let mut index = 0usize;
    while index < tokens.len() {
        let word = tokens[index];
        if match_option(word, "--limit") {
            let value = take_option(tokens, &mut index, "--limit")?;
            int_value(value)?;
        } else {
            return None;
        }
    }
    Some(())
}

fn validate_create(rest: &[&str]) -> Option<()> {
    let mut start = false;
    let mut end = false;
    let mut index = 0usize;
    while index < rest.len() {
        let word = rest[index];
        if match_option(word, "--start") {
            take_option(rest, &mut index, "--start")?;
            start = true;
        } else if match_option(word, "--end") {
            take_option(rest, &mut index, "--end")?;
            end = true;
        } else if match_option(word, "--initial-cash") {
            let value = take_option(rest, &mut index, "--initial-cash")?;
            float_value(value)?;
        } else if match_option(word, "--source") {
            let value = take_option(rest, &mut index, "--source")?;
            if value != "akshare" && value != "tencent" {
                return None;
            }
        } else {
            // Bare positionals and unknown/`-` options are argparse's to reject.
            return None;
        }
    }
    (start && end).then_some(())
}

fn validate_step(rest: &[&str]) -> Option<()> {
    if let Some(marker) = rest.iter().position(|word| *word == "--") {
        // A marker after the required options (before the ID) or a trailing marker directly
        // after the ID is absorbed by the positional match; the token after the marker is the
        // literal ID whatever it looks like. A marker after the ID followed by
        // `--action`/`--summary` (or a marker with trailing tokens) is an argparse extra.
        if marker + 2 == rest.len() {
            let (action, summary) = scan_step_options(&rest[..marker])?;
            return (action && summary).then_some(());
        }
        if marker + 1 == rest.len() {
            let id = *rest.get(marker.checked_sub(1)?)?;
            if !is_positional(id) {
                return None;
            }
            let (action, summary) = scan_step_options(&rest[..marker - 1])?;
            return (action && summary).then_some(());
        }
        return None;
    }
    let mut positionals = Vec::new();
    let mut action = false;
    let mut summary = false;
    let mut index = 0usize;
    while index < rest.len() {
        let word = rest[index];
        if match_option(word, "--action") {
            let value = take_option(rest, &mut index, "--action")?;
            if value != "execute" && value != "hold" {
                return None;
            }
            action = true;
        } else if match_option(word, "--summary") {
            take_option(rest, &mut index, "--summary")?;
            summary = true;
        } else if !is_positional(word) {
            return None;
        } else {
            positionals.push(word);
            index += 1;
        }
    }
    (positionals.len() == 1 && is_positional(positionals[0]) && action && summary).then_some(())
}

/// Options-only prefix for `paper step` (`--action CHOICE --summary TEXT`), returning whether
/// the two required options appeared.
fn scan_step_options(tokens: &[&str]) -> Option<(bool, bool)> {
    let mut action = false;
    let mut summary = false;
    let mut index = 0usize;
    while index < tokens.len() {
        let word = tokens[index];
        if match_option(word, "--action") {
            let value = take_option(tokens, &mut index, "--action")?;
            if value != "execute" && value != "hold" {
                return None;
            }
            action = true;
        } else if match_option(word, "--summary") {
            take_option(tokens, &mut index, "--summary")?;
            summary = true;
        } else {
            return None;
        }
    }
    Some((action, summary))
}

fn fail(error: &StoreError) -> ExitCode {
    super::output::write_stderr(&format_error(error, &redaction_keys()));
    ExitCode::from(1)
}

fn fail_paper(error: &PaperError) -> ExitCode {
    let keys = redaction_keys();
    super::output::write_stderr(&format!("错误: {}", clean_text(&error.cli_detail(), &keys)));
    ExitCode::from(1)
}

/// Deterministic `StoreLedger` hooks from a fixture (mirrors `fixture::open_store`).
fn ledger_hooks(
    fixture: &Fixture,
) -> Result<
    (
        impl Fn() -> String + Send + Sync + 'static,
        impl Fn() -> DateTime<Utc> + Send + Sync + 'static,
    ),
    StoreError,
> {
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

    let base: DateTime<Utc> = DateTime::parse_from_rfc3339(&fixture.store_base)
        .map_err(|error| {
            StoreError::value(format!(
                "夹具 store.clock_base 无效 ({}): {error}",
                fixture.store_base
            ))
        })?
        .with_timezone(&Utc);
    let step = fixture.store_step;
    let ids = fixture.run_ids.clone();
    let next_id = Arc::new(AtomicUsize::new(0));
    let ids_for_hook = ids;
    let id_fn = move || {
        let index = next_id.fetch_add(1, Ordering::SeqCst);
        ids_for_hook
            .get(index)
            .cloned()
            .unwrap_or_else(|| format!("fixture-run-{index}"))
    };
    let tick = Arc::new(AtomicI64::new(0));
    let now_fn = move || {
        let index = tick.fetch_add(1, Ordering::SeqCst);
        base + Duration::seconds(step.saturating_mul(index))
    };
    Ok((id_fn, now_fn))
}

/// `qagent_paper::runner::RunnerBackend` over the real SQLite `Store` and real
/// `qagent_agent::run_research` paper mode (`paper_observe`/`paper_step` bound to the
/// session id). Fixture mode injects the shared scripted model client; production leaves
/// `client` unset so `run_research` resolves `client_from_env`/`model_config`.
struct AppPaperBackend {
    store: Mutex<Store>,
    client: Option<Arc<dyn ModelClient>>,
    fixture_client: bool,
}

impl RunnerBackend for AppPaperBackend {
    fn status_session(&mut self, home: &Path, session_id: &str) -> Result<Json, PaperError> {
        status_session(home, session_id)
    }

    fn run_research(
        &mut self,
        _home: &Path,
        call: &ResearchCall,
    ) -> Result<ResearchReply, PaperError> {
        let options = AgentRunOptions {
            client: self.client.clone(),
            paper_session_id: Some(call.session_id.clone()),
            client_is_openai: self.fixture_client,
            ..AgentRunOptions::default()
        };
        let mut store = self
            .store
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let outcome = qagent_agent::run_research(&call.question, &mut *store, options);
        drop(store);
        let result = outcome.map_err(|error| PaperError::new(error.class, error.message))?;
        let run_id = result
            .get("run_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string();
        let status = result
            .get("status")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("partial")
            .to_string();
        Ok(ResearchReply { run_id, status })
    }
}

/// Runs one claimed paper request against `home`, translating captured output to the
/// platform's text-mode newlines (`print` / `sys.stderr` behaviour on Windows).
pub fn run(home: &Path, args: &[String]) -> ExitCode {
    // argparse accepts `-`-prefixed positional IDs (negative numbers and `--` literals), and
    // `qagent_paper::cli` rejects those before reaching its own ID validation. The original
    // reports `Invalid paper session ID` after `get_trajectory`'s `--limit` range check (for
    // `export`); mirror that error directly with the same `错误:` rendering.
    if dash_positional_id(args).is_some() {
        if args.first().map(String::as_str) == Some("export")
            && !(1..=2000).contains(&export_limit(args))
        {
            return fail_paper(&PaperError::value("trajectory limit must be 1..2000"));
        }
        return fail_paper(&PaperError::value("Invalid paper session ID"));
    }
    // `paper run` reads its literal ID/options from the raw tokens before the `--` markers are
    // stripped for `qagent_paper::cli`.
    let run_request = (args.first().map(String::as_str) == Some("run"))
        .then(|| parse_run_request(args))
        .flatten();
    let args = &normalize_numeric_args(args);
    let fixture = match fixture::load_from_env() {
        Ok(fixture) => fixture,
        Err(error) => return fail(&error),
    };
    if args.first().map(String::as_str) == Some("run") {
        let Some((id, steps)) = run_request else {
            return fail(&StoreError::value("无效的 paper run 参数"));
        };
        let store = match fixture::open_store(home, fixture.as_ref()) {
            Ok(store) => store,
            Err(error) => return fail(&error),
        };
        let (client, fixture_client) = match fixture
            .as_ref()
            .filter(|fixture| !fixture.model_responses.is_empty())
        {
            Some(fixture) => (
                Some(
                    Arc::new(ScriptedModelClient::new(fixture.model_responses.clone()))
                        as Arc<dyn ModelClient>,
                ),
                true,
            ),
            None => (None, false),
        };
        let mut backend = AppPaperBackend {
            store: Mutex::new(store),
            client,
            fixture_client,
        };
        let result = match run_session(&mut backend, home, &id, steps) {
            Ok(result) => result,
            Err(error) => return fail_paper(&error),
        };
        let value = match result.to_serde() {
            Ok(value) => value,
            Err(_) => {
                return fail_paper(&PaperError::value(
                    "Out of range float values are not JSON compliant",
                ));
            }
        };
        let keys = redaction_keys();
        match super::output::render_output(&value, &keys) {
            Ok(text) => super::output::write_stdout(&text),
            Err(error) => return fail(&error),
        }
        return if matches!(result.get_str("status"), Some("partial") | Some("failed")) {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        };
    }
    let is_create = args.first().map(String::as_str) == Some("create");
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let code: i32;
    if let Some(fixture) = fixture.as_ref() {
        if is_create {
            let (id_fn, now_fn) = match ledger_hooks(fixture) {
                Ok(hooks) => hooks,
                Err(error) => return fail(&error),
            };
            let mut ledger = match StoreLedger::open_with_hooks(home, id_fn, now_fn) {
                Ok(ledger) => ledger,
                Err(error) => return fail_paper(&error),
            };
            let now = match fixture.market_time() {
                Ok(now) => now,
                Err(error) => return fail(&error),
            };
            let client = match fixture::build_client(Some(fixture)) {
                Ok(client) => client,
                Err(error) => return fail(&error),
            };
            let clock: Arc<dyn Clock> = Arc::new(FixedClock(PyDateTime::from_epoch_micros(
                now.unix_micros(),
                0,
            )));
            let provider = DataClientProvider::new(Arc::new(client), clock.clone());
            let mut deps = CliDeps {
                provider: Some(&provider),
                clock: Some(clock.as_ref()),
                session_id: fixture.paper_session_id.as_deref(),
                runner: None,
            };
            code = dispatch_with_ledger(home, args, &mut out, &mut err, &mut deps, &mut ledger);
            let _ = ledger.close();
        } else {
            let mut deps = CliDeps::default();
            code = dispatch(home, args, &mut out, &mut err, &mut deps);
        }
    } else if is_create {
        let client = match fixture::build_client(None) {
            Ok(client) => client,
            Err(error) => return fail(&error),
        };
        let provider =
            DataClientProvider::new(Arc::new(client), Arc::new(qagent_data::SystemClock));
        let mut deps = CliDeps {
            provider: Some(&provider),
            clock: None,
            session_id: None,
            runner: None,
        };
        code = dispatch(home, args, &mut out, &mut err, &mut deps);
    } else {
        let mut deps = CliDeps::default();
        code = dispatch(home, args, &mut out, &mut err, &mut deps);
    }
    super::output::write_captured(&out, false);
    super::output::write_captured(&err, true);
    ExitCode::from((code & 0xff) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    fn claimed(items: &[&str]) -> bool {
        parse("paper", &words(items)).is_some()
    }

    #[test]
    fn claims_the_local_paper_shapes() {
        assert!(claimed(&["list"]));
        assert!(claimed(&["status", "0123456789abcdef0123456789abcdef"]));
        assert!(claimed(&["status", "-"]));
        assert!(claimed(&["export", "0123456789abcdef0123456789abcdef"]));
        assert!(claimed(&[
            "export",
            "0123456789abcdef0123456789abcdef",
            "--limit",
            "150"
        ]));
        assert!(claimed(&[
            "export",
            "--limit=1",
            "0123456789abcdef0123456789abcdef"
        ]));
        assert!(claimed(&[
            "create",
            "--start",
            "2026-01-05",
            "--end",
            "2026-04-24"
        ]));
        assert!(claimed(&[
            "create",
            "--source=akshare",
            "--initial-cash",
            "50000.5",
            "--start",
            "2026-01-05",
            "--end",
            "2026-04-24"
        ]));
        assert!(claimed(&[
            "step",
            "0123456789abcdef0123456789abcdef",
            "--action",
            "hold",
            "--summary",
            "等待"
        ]));
        assert!(claimed(&[
            "step",
            "--summary=等待",
            "--action=execute",
            "0123456789abcdef0123456789abcdef"
        ]));
        assert!(claimed(&["run", "0123456789abcdef0123456789abcdef"]));
        assert!(claimed(&[
            "run",
            "0123456789abcdef0123456789abcdef",
            "--steps",
            "2"
        ]));
        assert!(claimed(&[
            "run",
            "--steps=1",
            "0123456789abcdef0123456789abcdef"
        ]));
        // `--` marker forms argparse absorbs into the positional match: `--` directly before
        // the ID or directly after it; `--limit`/`--steps` options may precede either.
        assert!(claimed(&[
            "status",
            "0123456789abcdef0123456789abcdef",
            "--"
        ]));
        assert!(claimed(&[
            "export",
            "0123456789abcdef0123456789abcdef",
            "--"
        ]));
        assert!(claimed(&[
            "export",
            "--limit",
            "1",
            "0123456789abcdef0123456789abcdef",
            "--"
        ]));
        assert!(claimed(&[
            "step",
            "--action",
            "hold",
            "--summary",
            "x",
            "0123456789abcdef0123456789abcdef",
            "--"
        ]));
        assert!(claimed(&["run", "0123456789abcdef0123456789abcdef", "--"]));
        assert!(claimed(&[
            "run",
            "--steps",
            "1",
            "0123456789abcdef0123456789abcdef",
            "--"
        ]));
        assert!(claimed(&["run", "--", "0123456789abcdef0123456789abcdef"]));
        // argparse's negative-number matcher (Unicode Nd digits included) makes `-5` / `-５`
        // positional IDs; `run` reports the original's `Invalid paper session ID` after
        // `--limit` validation. `-5.5` is also a negative-number positional.
        assert!(claimed(&["status", "-5"]));
        assert!(claimed(&["status", "-５"]));
        assert!(claimed(&["status", "-5", "--"]));
        assert!(claimed(&["status", "-5.5", "--"]));
        assert!(claimed(&["export", "-5"]));
        assert!(claimed(&["export", "--limit", "0", "-5"]));
        assert!(claimed(&["export", "--limit", "0", "-5", "--"]));
        assert!(claimed(&[
            "step",
            "-5",
            "--action",
            "hold",
            "--summary",
            "x"
        ]));
        assert!(claimed(&[
            "step",
            "--action",
            "hold",
            "--summary",
            "x",
            "-5",
            "--"
        ]));
        assert!(claimed(&["run", "-5"]));
        assert!(claimed(&["run", "-5", "--"]));
        // Out-of-range Python integers saturate; the runtime range checks reject them.
        assert!(claimed(&[
            "export",
            "0123456789abcdef0123456789abcdef",
            "--limit",
            "99999999999999999999999"
        ]));
        assert!(claimed(&[
            "run",
            "0123456789abcdef0123456789abcdef",
            "--steps",
            "99999999999999999999999"
        ]));
    }

    #[test]
    fn unclaimed_or_argparse_owned_shapes_fall_back() {
        let bad: &[&[&str]] = &[
            &[],
            &["run"],
            &["run", "a", "b"],
            &["run", "0123456789abcdef0123456789abcdef", "--steps"],
            &["run", "0123456789abcdef0123456789abcdef", "--steps", "x"],
            &[
                "run",
                "0123456789abcdef0123456789abcdef",
                "--steps=1",
                "extra",
            ],
            &["run", "0123456789abcdef0123456789abcdef", "--stream"],
            &[
                "run",
                "0123456789abcdef0123456789abcdef",
                "--steps",
                "1",
                "--",
            ],
            &["list", "--x"],
            &["list", "--"],
            &["status"],
            &["status", "a", "b"],
            &["status", "-x"],
            &["export"],
            &["export", "--limit", "1"],
            &["export", "0123456789abcdef0123456789abcdef", "extra"],
            &["export", "0123456789abcdef0123456789abcdef", "--limit"],
            &[
                "export",
                "0123456789abcdef0123456789abcdef",
                "--limit",
                "1.5",
            ],
            &["export", "0123456789abcdef0123456789abcdef", "--lim", "1"],
            &["create", "--start", "2026-01-05"],
            &["create", "--start", "2026-01-05", "--end"],
            &[
                "create",
                "--start",
                "2026-01-05",
                "--end",
                "2026-04-24",
                "extra",
            ],
            &[
                "create",
                "--start",
                "2026-01-05",
                "--end",
                "2026-04-24",
                "--source",
                "yahoo",
            ],
            &[
                "create",
                "--start",
                "2026-01-05",
                "--end",
                "2026-04-24",
                "--initial-cash",
                "abc",
            ],
            &[
                "create",
                "--start",
                "2026-01-05",
                "--end",
                "2026-04-24",
                "--initial-cash",
                "-inf",
            ],
            &[
                "step",
                "0123456789abcdef0123456789abcdef",
                "--action",
                "hold",
            ],
            &[
                "step",
                "0123456789abcdef0123456789abcdef",
                "--action",
                "hold",
                "--summary",
                "x",
                "extra",
            ],
            &[
                "step",
                "0123456789abcdef0123456789abcdef",
                "--action",
                "wait",
                "--summary",
                "x",
            ],
            &[
                "step",
                "0123456789abcdef0123456789abcdef",
                "--summary",
                "-x",
            ],
            &["episode", "status", "x"],
        ];
        for items in bad {
            assert!(!claimed(items), "{items:?}");
        }
        // Python numeric spellings are accepted by argparse's int/float conversion.
        assert!(claimed(&[
            "run",
            "0123456789abcdef0123456789abcdef",
            "--steps",
            "1_0"
        ]));
        assert!(claimed(&[
            "export",
            "0123456789abcdef0123456789abcdef",
            "--limit",
            "1_0"
        ]));
        assert!(claimed(&[
            "export",
            "0123456789abcdef0123456789abcdef",
            "--limit",
            "５"
        ]));
        assert!(claimed(&[
            "create",
            "--start",
            "2026-01-05",
            "--end",
            "2026-04-24",
            "--initial-cash",
            "1_0"
        ]));
        // `--` positional forms: `-- ID` (options before `--` allowed) and `ID --` (trailing
        // marker, options before the ID) are claimed; a trailing `--` after options that
        // follow the ID is an argparse extra and stays on the Python fallback.
        for ok in [
            &["status", "--", "--help"][..],
            &["status", "--", "-"],
            &["status", "--", "00000000000000000000000000000000"],
            &["status", "00000000000000000000000000000000", "--"],
            &["export", "--", "--limit"],
            &[
                "export",
                "--limit",
                "1",
                "--",
                "00000000000000000000000000000000",
            ],
            &[
                "export",
                "--limit=1",
                "--",
                "00000000000000000000000000000000",
            ],
            &["export", "--", "id"],
            &["export", "00000000000000000000000000000000", "--"],
            &[
                "export",
                "--limit",
                "1",
                "00000000000000000000000000000000",
                "--",
            ],
            &[
                "step",
                "--action",
                "hold",
                "--summary",
                "x",
                "--",
                "00000000000000000000000000000000",
            ],
            &[
                "step",
                "--action",
                "hold",
                "--summary",
                "x",
                "00000000000000000000000000000000",
                "--",
            ],
            &["run", "--", "00000000000000000000000000000000"],
            &[
                "run",
                "--steps",
                "1",
                "--",
                "00000000000000000000000000000000",
            ],
            &["run", "00000000000000000000000000000000", "--"],
        ] {
            assert!(claimed(ok), "{ok:?}");
        }
        for bad in [
            &["status", "00000000000000000000000000000000", "--", "--"][..],
            &[
                "export",
                "00000000000000000000000000000000",
                "--limit",
                "1",
                "--",
            ],
            &[
                "step",
                "00000000000000000000000000000000",
                "--action",
                "hold",
                "--summary",
                "x",
                "--",
            ],
            &[
                "run",
                "00000000000000000000000000000000",
                "--steps",
                "1",
                "--",
            ],
            &["run", "-5", "--steps", "1", "--"],
            &[
                "run",
                "--",
                "00000000000000000000000000000000",
                "--steps",
                "1",
            ],
        ] {
            assert!(!claimed(bad), "{bad:?}");
        }
    }

    #[test]
    fn canonical_integer_tokens_match_python_int() {
        assert_eq!(int_value("150"), Some(150));
        assert_eq!(int_value("-1"), Some(-1));
        assert_eq!(int_value("+5"), Some(5));
        assert_eq!(int_value("007"), Some(7));
        assert_eq!(int_value("1_0"), Some(10));
        assert_eq!(int_value(" 5 "), Some(5));
        assert_eq!(int_value("５"), Some(5));
        assert_eq!(int_value("١_٠"), Some(10));
        assert_eq!(int_value("99999999999999999999999"), Some(i64::MAX));
        assert_eq!(int_value("-99999999999999999999999"), Some(i64::MIN));
        assert_eq!(int_value(&"9".repeat(4300)), Some(i64::MAX));
        assert_eq!(int_value(&"9".repeat(4301)), None);
        assert_eq!(int_value("1.5"), None);
        assert_eq!(int_value(""), None);
        assert_eq!(int_value("²"), None);
    }

    #[test]
    fn claims_option_like_literals_after_trailing_double_dash() {
        // After `--` argparse sees every single token as the positional ID (the `-*A-*`
        // pattern strips the marker and passes the next token through), including option-like
        // spelling. The runtime reports `Invalid paper session ID` for those.
        for ok in [
            &["run", "--", "--help"][..],
            &["run", "--", "-h"],
            &["run", "--steps", "1", "--", "--help"],
            &["run", "--steps", "1", "--", "-h"],
            &["run", "--", "--action"],
            &["run", "--", "--steps"],
            &["run", "--", "--steps=1"],
            &["run", "--", "--"],
            &["run", "--", "-5"],
            &["step", "--action", "hold", "--summary", "x", "--", "--help"],
            &["step", "--action", "hold", "--summary", "x", "--", "-h"],
            &[
                "step",
                "--action",
                "hold",
                "--summary",
                "x",
                "--",
                "--action",
            ],
            &[
                "step",
                "--action",
                "hold",
                "--summary",
                "x",
                "--",
                "--summary",
            ],
            &["step", "--action", "hold", "--summary", "x", "--", "--"],
            &["step", "--action", "hold", "--summary", "x", "--", "-5"],
            &["status", "--", "--help"],
            &["status", "--", "-h"],
            &["status", "--", "--"],
            &["export", "--", "--help"],
            &["export", "--", "--limit"],
            &["export", "--limit", "1", "--", "--help"],
            &["export", "--limit=1", "--", "--help"],
        ] {
            assert!(claimed(ok), "{ok:?}");
        }
        // A token after the marker in addition to the ID, or a second marker after the ID,
        // is an argparse extra (owned by the prelude), not a claimed runtime shape.
        for bad in [
            &["run", "--", "--help", "--"][..],
            &["run", "--", "--help", "extra"],
            &["run", "--", "--steps", "1"],
            &[
                "step",
                "--action",
                "hold",
                "--summary",
                "x",
                "--",
                "--help",
                "--",
            ],
            &[
                "step",
                "--action",
                "hold",
                "--summary",
                "x",
                "--",
                "--help",
                "extra",
            ],
            &["export", "--", "--help", "--"],
            &["export", "--", "--help", "extra"],
        ] {
            assert!(!claimed(bad), "{bad:?}");
        }
    }

    #[test]
    fn run_requests_read_literal_ids_before_marker_normalization() {
        fn request(items: &[&str]) -> Option<(String, i64)> {
            let args: Vec<String> = items.iter().map(|item| (*item).to_string()).collect();
            parse_run_request(&args)
        }
        // Literal IDs that would collide with option parsing or marker stripping.
        assert_eq!(
            request(&["run", "--", "--help"]),
            Some(("--help".into(), 1))
        );
        assert_eq!(request(&["run", "--", "--"]), Some(("--".into(), 1)));
        assert_eq!(
            request(&["run", "--", "--steps=1"]),
            Some(("--steps=1".into(), 1))
        );
        assert_eq!(
            request(&["run", "--", "--steps"]),
            Some(("--steps".into(), 1))
        );
        assert_eq!(
            request(&["run", "--steps", "2", "--", "--help"]),
            Some(("--help".into(), 2))
        );
        assert_eq!(
            request(&["run", "--steps=2", "--", "--steps=3"]),
            Some(("--steps=3".into(), 2))
        );
        // Normal shapes without markers, with options before/after the ID.
        assert_eq!(request(&["run", "id"]), Some(("id".into(), 1)));
        assert_eq!(
            request(&["run", "--steps", "1", "id"]),
            Some(("id".into(), 1))
        );
        assert_eq!(
            request(&["run", "id", "--steps", "3"]),
            Some(("id".into(), 3))
        );
        assert_eq!(request(&["run", "--", "id"]), Some(("id".into(), 1)));
        assert_eq!(request(&["run", "id", "--"]), Some(("id".into(), 1)));
        assert_eq!(
            request(&["run", "--steps", "1", "id", "--"]),
            Some(("id".into(), 1))
        );
        // Shapes the prelude owns as extras never parse into a request.
        assert_eq!(request(&["run", "--", "--help", "--"]), None);
        assert_eq!(request(&["run", "--", "--help", "extra"]), None);
    }
}
