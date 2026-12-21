//! `serde_json::Value` adapter for the `qagent-agent` episode hook.
//!
//! The core API stays on the insertion-ordered, int/float-preserving
//! [`qagent_paper::Json`] tree. `qagent-agent`'s `EpisodeBridge` exchanges
//! `serde_json::Value`; these wrappers convert at that boundary. For exact field order,
//! int-vs-float tokens and CPython float text, the agent crate's `serde_json` must enable
//! `preserve_order` and `arbitrary_precision`; otherwise only the ordering precision is
//! lost at the boundary (values remain equal).

use std::path::Path;

use qagent_paper::Json;
use serde_json::Value;

use crate::error::{EpisodeError, EpisodeResult};
use crate::json_ext::{py_str, set_key};
use crate::runtime::{
    dispatch_episode, episode_tools, finalize_context, initial_messages, make_context, record_tool,
    render_run,
};

fn to_json(value: &Value) -> EpisodeResult<Json> {
    Json::from_serde(value).map_err(EpisodeError::value)
}

fn to_value(value: &Json) -> EpisodeResult<Value> {
    value.to_serde().map_err(EpisodeError::value)
}

/// `episode_tools()` as `serde_json::Value` function definitions.
pub fn episode_tools_value() -> Vec<Value> {
    episode_tools()
        .iter()
        .map(|tool| tool.to_serde().expect("tool schema is finite JSON"))
        .collect()
}

/// `make_context` then attach `run_id`/`model`/`model_run` (the agent hook signature).
pub fn make_context_value(
    home: &Path,
    episode_id: &str,
    protocol: &Json,
    run_id: &str,
    model: &str,
    model_run: bool,
) -> EpisodeResult<Value> {
    let mut context = make_context(home, episode_id, protocol)?;
    set_key(&mut context, "run_id", Json::Str(run_id.to_string()));
    set_key(&mut context, "model", Json::Str(model.to_string()));
    set_key(&mut context, "model_run", Json::Bool(model_run));
    to_value(&context)
}

/// `context["phase"] == "review"`.
pub fn review_mode(context: &Value) -> bool {
    context.get("phase").and_then(Value::as_str) == Some("review")
}

/// `initial_messages(context, question)` for a `serde_json` context.
pub fn initial_messages_value(context: &Value, question: &str) -> EpisodeResult<Vec<Value>> {
    let context = to_json(context)?;
    let messages = initial_messages(&context, question)?;
    messages.iter().map(to_value).collect()
}

/// `dispatch_episode` on a mutable `serde_json` context.
pub fn dispatch_episode_value(
    context: &mut Value,
    name: &str,
    arguments: &Value,
) -> EpisodeResult<Value> {
    let mut json_context = to_json(context)?;
    let json_arguments = to_json(arguments)?;
    let payload = dispatch_episode(&mut json_context, name, &json_arguments)?;
    *context = to_value(&json_context)?;
    to_value(&payload)
}

/// `record_tool` on a mutable `serde_json` context.
pub fn record_tool_value(
    context: &mut Value,
    call_id: &Value,
    name: &str,
    arguments: &Value,
    result: &Value,
    cached: bool,
) -> EpisodeResult<()> {
    let mut json_context = to_json(context)?;
    let json_arguments = to_json(arguments)?;
    let json_result = to_json(result)?;
    // `agent.EpisodeBridge::record_tool` passes the model tool-call id as a JSON value;
    // the Python runtime records it as the string `tool.id`.
    let call_id_text = match call_id {
        Value::String(text) => text.clone(),
        other => py_str(&to_json(other)?),
    };
    record_tool(
        &mut json_context,
        &call_id_text,
        name,
        &json_arguments,
        &json_result,
        cached,
    );
    *context = to_value(&json_context)?;
    Ok(())
}

/// `finalize_context` on a mutable `serde_json` context.
pub fn finalize_context_value(context: &mut Value) -> EpisodeResult<()> {
    let mut json_context = to_json(context)?;
    finalize_context(&mut json_context)?;
    *context = to_value(&json_context)?;
    Ok(())
}

/// `render_run(context, answer, failures)` for a `serde_json` context.
pub fn render_run_value(
    context: Option<&Value>,
    answer: &str,
    failures: &mut Vec<String>,
) -> EpisodeResult<String> {
    let context = match context {
        Some(value) => Some(to_json(value)?),
        None => None,
    };
    render_run(context.as_ref(), answer, failures)
}
