//! `src/qagent/paper_runner.py`: bounded orchestration of one existing research agent over a
//! paper account. The agent itself is injected (`RunnerBackend`); this module never
//! substitutes a fake model in production and never invents a decision when the account did
//! not advance.

use std::path::Path;

use crate::error::{PaperError, PaperResult};
use crate::json::Json;
use crate::state::status_session;

fn py_type_name(value: &Json) -> &'static str {
    match value {
        Json::Null => "NoneType",
        Json::Bool(_) => "bool",
        Json::Int(_) => "int",
        Json::Float(_) => "float",
        Json::Str(_) => "str",
        Json::Array(_) => "list",
        Json::Object(_) => "dict",
    }
}

/// `value.get(key)` on a Python mapping: a non-dict raises the original's
/// `AttributeError: '<type>' object has no attribute 'get'` (mock/typed boundary).
fn attribute_get<'a>(value: &'a Json, key: &str) -> PaperResult<Option<&'a Json>> {
    match value {
        Json::Object(entries) => Ok(entries
            .iter()
            .find(|(existing, _)| existing == key)
            .map(|(_, item)| item)),
        other => Err(PaperError::new(
            "AttributeError",
            format!("'{}' object has no attribute 'get'", py_type_name(other)),
        )),
    }
}

/// `value or {}` followed by `.get(...)`: falsy values become `{}`; a truthy non-dict keeps
/// its Python type so the next `.get` raises `AttributeError`.
fn truthy_or_empty(value: Option<Json>) -> Json {
    match value {
        Some(item) if item.truthy() => item,
        _ => Json::Object(Vec::new()),
    }
}

/// The fixed user prompt sent for every paper decision (verbatim from `paper_runner.py`).
pub const RESEARCH_PROMPT: &str =
    "请完成当前虚拟盘的一次决策：先查看当时可见行情、账户和程序方案，\
按需检索当时之前的历史案例，再选择 execute 或 hold。\
给出简短公开决策理由、关键反证和失效条件。只推进一次，\
完成后说明程序实际记录的结果；不要查询当前新闻或市场。";

pub const MAX_STEPS: i64 = 150;

/// One research invocation (`run_research(question, store, client=..., model=...,
/// on_progress=..., paper_session_id=...)`). `client`/`model`/`on_progress` are backend
/// configuration; the observable request fields are the prompt and the bound session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResearchCall {
    pub question: String,
    pub session_id: String,
}

/// `{run_id, status}` from the research run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResearchReply {
    pub run_id: String,
    pub status: String,
}

/// The research agent + paper status boundary. `home` is `store.home` in the original.
pub trait RunnerBackend {
    fn status_session(&mut self, home: &Path, session_id: &str) -> PaperResult<Json>;
    fn run_research(&mut self, home: &Path, call: &ResearchCall) -> PaperResult<ResearchReply>;
}

/// Default status lookup (the real `paper.status_session`).
pub fn default_status(home: &Path, session_id: &str) -> PaperResult<Json> {
    status_session(home, session_id)
}

/// Validate the typed `steps` budget (`type(steps) is int and 1 <= steps <= 150`).
pub fn validate_steps(steps: i64) -> PaperResult<i64> {
    if !(1..=MAX_STEPS).contains(&steps) {
        return Err(PaperError::value("steps must be an integer in 1..150"));
    }
    Ok(steps)
}

/// Validate an untyped JSON `steps` value (the driver/differential boundary: bools, floats,
/// strings and huge ints are rejected with the same message before any I/O).
pub fn validate_steps_json(steps: &Json) -> PaperResult<i64> {
    match steps {
        Json::Int(digits) => match digits.parse::<i64>() {
            Ok(value) => validate_steps(value),
            Err(_) => Err(PaperError::value("steps must be an integer in 1..150")),
        },
        _ => Err(PaperError::value("steps must be an integer in 1..150")),
    }
}

/// `run_session(store, session_id, steps=1, *, client=None, model=None, on_progress=None)`.
pub fn run_session(
    backend: &mut dyn RunnerBackend,
    home: &Path,
    session_id: &str,
    steps: i64,
) -> PaperResult<Json> {
    let steps = validate_steps(steps)?;
    let mut runs: Vec<Json> = Vec::new();
    let mut generated: i64 = 0;
    let mut errors: Vec<String> = Vec::new();
    for _ in 0..steps {
        let before = backend.status_session(home, session_id)?;
        if attribute_get(&before, "status")?.and_then(Json::as_str) == Some("completed") {
            break;
        }
        let reply = backend.run_research(
            home,
            &ResearchCall {
                question: RESEARCH_PROMPT.to_string(),
                session_id: session_id.to_string(),
            },
        )?;
        runs.push(Json::Object(vec![
            ("run_id".to_string(), Json::str(reply.run_id.clone())),
            ("status".to_string(), Json::str(reply.status.clone())),
        ]));
        let after = backend.status_session(home, session_id)?;
        let last_step = truthy_or_empty(attribute_get(&after, "last_step")?.cloned());
        // `generation = last_step.get("generation") or {}` is evaluated unconditionally, so a
        // truthy non-dict `last_step` raises AttributeError before the `and` chain below.
        let generation = truthy_or_empty(attribute_get(&last_step, "generation")?.cloned());
        let before_as_of = match attribute_get(&before, "observation")? {
            Some(observation) => attribute_get(observation, "as_of")?.cloned(),
            None => None,
        };
        let after_as_of = match attribute_get(&after, "observation")? {
            Some(observation) => attribute_get(observation, "as_of")?.cloned(),
            None => None,
        };
        let as_of_changed = match (before_as_of, after_as_of) {
            (Some(left), Some(right)) => !left.py_eq(&right),
            (None, None) => false,
            _ => true,
        };
        // Python `and` short-circuit: `last_step.get("advanced", True)` is only evaluated when
        // `as_of_changed` is true, and `generation.get("run_id")` only when that flag is true.
        let advanced = if !as_of_changed {
            false
        } else {
            let advanced_flag = match attribute_get(&last_step, "advanced")? {
                Some(value) => value.truthy(),
                None => true,
            };
            if !advanced_flag {
                false
            } else if !generation.truthy() {
                true
            } else {
                match attribute_get(&generation, "run_id")? {
                    Some(run_id) => run_id.py_eq(&Json::str(reply.run_id.clone())),
                    None => false,
                }
            }
        };
        if !advanced {
            errors.push(
                "Agent did not advance the paper account; stopped without inventing a decision."
                    .to_string(),
            );
            break;
        }
        generated += 1;
        if reply.status != "completed" {
            errors.push(
                "The paper step was saved but the research run was incomplete; stopped for review."
                    .to_string(),
            );
            break;
        }
    }
    let account = backend.status_session(home, session_id)?;
    Ok(Json::Object(vec![
        (
            "status".to_string(),
            Json::str(if errors.is_empty() {
                "completed"
            } else {
                "partial"
            }),
        ),
        ("session_id".to_string(), Json::str(session_id.to_string())),
        ("requested_steps".to_string(), Json::int(steps)),
        ("generated_steps".to_string(), Json::int(generated)),
        ("runs".to_string(), Json::Array(runs)),
        (
            "errors".to_string(),
            Json::Array(errors.into_iter().map(Json::str).collect()),
        ),
        ("account".to_string(), account),
    ]))
}

/// Offline scripted backend for tests/the differential driver. `statuses` models
/// `patch(status_session, side_effect=[...])` (or `return_value=state` with `repeat_last`);
/// `replies` models the fake agent's `run_research` results; calls are recorded for
/// comparison with the original's call arguments.
pub struct ScriptedBackend {
    pub statuses: Vec<PaperResult<Json>>,
    pub repeat_last: bool,
    pub replies: Vec<PaperResult<ResearchReply>>,
    pub calls: Vec<ResearchCall>,
    pub status_calls: usize,
    reply_cursor: usize,
}

impl ScriptedBackend {
    pub fn new(
        statuses: Vec<PaperResult<Json>>,
        repeat_last: bool,
        replies: Vec<PaperResult<ResearchReply>>,
    ) -> Self {
        Self {
            statuses,
            repeat_last,
            replies,
            calls: Vec::new(),
            status_calls: 0,
            reply_cursor: 0,
        }
    }
}

impl RunnerBackend for ScriptedBackend {
    fn status_session(&mut self, _home: &Path, _session_id: &str) -> PaperResult<Json> {
        self.status_calls += 1;
        if self.statuses.is_empty() {
            return Err(PaperError::new("StopIteration", ""));
        }
        if self.status_calls <= self.statuses.len() {
            return self.statuses[self.status_calls - 1].clone();
        }
        if self.repeat_last {
            return self.statuses[self.statuses.len() - 1].clone();
        }
        Err(PaperError::new("StopIteration", ""))
    }

    fn run_research(&mut self, _home: &Path, call: &ResearchCall) -> PaperResult<ResearchReply> {
        self.calls.push(call.clone());
        if self.reply_cursor >= self.replies.len() {
            return Err(PaperError::new("StopIteration", ""));
        }
        let reply = self.replies[self.reply_cursor].clone();
        self.reply_cursor += 1;
        reply
    }
}
