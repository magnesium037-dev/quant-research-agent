//! OpenAI-compatible wire types: messages, tool calls, request bodies, non-streaming
//! responses, streaming chunk deltas, and the SDK's `usage.model_dump(exclude_none=True)`
//! ordering.
//!
//! Request bodies reproduce the Python SDK's on-wire key order for the call shapes used by
//! `agent.py` (`messages`, `model`, `max_tokens`, `response_format`, [`stream`,
//! `stream_options`], `tool_choice`, `tools`, then `extra_body` keys). Parsing is lenient
//! about unknown fields; values keep their JSON types (`content`/`reasoning_content`/tool
//! `id`/`name`/`arguments`/`model` can be non-strings, matching Pydantic's loose `construct`
//! mode), and `reasoning_content` is read from the exact non-standard field name (never
//! aliased to `reasoning`).
//!
//! Python access semantics are exposed explicitly for the loop/probe:
//! - [`ResponseMessage::loop_tool_calls`]: `requested = message.tool_calls or []` and the
//!   per-call attribute accesses `t.id`, `t.function.name`, `t.function.arguments`
//!   (`AttributeError` / `TypeError` for truthy non-arrays and missing functions);
//! - [`ResponseMessage::probe_call`]: `len(calls) != 1` → probe `ValueError`;
//!   `calls[0]` by array/dict/str rules (`KeyError` / `AttributeError` / `TypeError`), then
//!   `calls[0].function.name` / `.arguments`.
//! - [`ChatResponse::first_choice`]: `choices[0]` failure classes for non-array choices.

use serde_json::{Map, Number, Value};

use crate::error::{ModelError, PROBE_FAILED_MESSAGE};
use crate::pyjson;

/// Default request timeout / read-idle timeout in `agent.client_from_env` (`timeout=45.0`).
pub const DEFAULT_TIMEOUT_SECS: u64 = 45;
/// `max_retries=0` in the original client: no automatic retry of any kind.
pub const MAX_RETRIES: u32 = 0;
/// Main-loop streaming request parameters (`streamed_message`).
pub const STREAM_MAX_TOKENS: u32 = 8192;

fn py_probe_failed() -> ModelError {
    ModelError::value_error(PROBE_FAILED_MESSAGE)
}

fn optional_value(value: Option<&Value>) -> Option<Value> {
    value
        .filter(|item| !item.is_null())
        .map(|item| clone_if_shallow(item, 64))
}

/// Deep values in fields that are never surfaced (raw message extras, finish_reason) are
/// replaced by `null` beyond a safe depth so dropping them cannot overflow a small stack;
/// everything the differential/driver observes sits far below this limit.
fn clone_if_shallow(value: &Value, limit: usize) -> Value {
    if pyjson::depth_within(value, limit) {
        value.clone()
    } else {
        Value::Null
    }
}

pub fn system_message(content: impl Into<String>) -> Value {
    let mut map = Map::new();
    map.insert("role".to_string(), Value::String("system".to_string()));
    map.insert("content".to_string(), Value::String(content.into()));
    Value::Object(map)
}

pub fn user_message(content: impl Into<String>) -> Value {
    let mut map = Map::new();
    map.insert("role".to_string(), Value::String("user".to_string()));
    map.insert("content".to_string(), Value::String(content.into()));
    Value::Object(map)
}

pub fn tool_message(tool_call_id: impl Into<String>, content: impl Into<String>) -> Value {
    let mut map = Map::new();
    map.insert("role".to_string(), Value::String("tool".to_string()));
    map.insert(
        "tool_call_id".to_string(),
        Value::String(tool_call_id.into()),
    );
    map.insert("content".to_string(), Value::String(content.into()));
    Value::Object(map)
}

/// One tool call in a response or assistant message. Python's loose construction keeps
/// missing fields as `None` and non-string values raw; `function_present` records whether a
/// `function` object exists (a missing/null/non-object `function` raises `AttributeError`
/// when the loop or probe reads `.name`/`.arguments`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolCall {
    pub id: Option<Value>,
    pub name: Option<Value>,
    pub arguments: Option<Value>,
    pub function_present: bool,
}

impl ToolCall {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        arguments: impl Into<String>,
    ) -> Self {
        Self {
            id: Some(Value::String(id.into())),
            name: Some(Value::String(name.into())),
            arguments: Some(Value::String(arguments.into())),
            function_present: true,
        }
    }

    pub fn id_str(&self) -> Option<&str> {
        self.id.as_ref().and_then(Value::as_str)
    }

    pub fn name_str(&self) -> Option<&str> {
        self.name.as_ref().and_then(Value::as_str)
    }

    pub fn arguments_str(&self) -> Option<&str> {
        self.arguments.as_ref().and_then(Value::as_str)
    }

    /// `{"id": ..., "type": "function", "function": {"name": ..., "arguments": ...}}`
    /// (insertion order from `agent.py:861-862`); raw non-string values are preserved.
    pub fn to_assistant_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("id".to_string(), self.id.clone().unwrap_or(Value::Null));
        map.insert("type".to_string(), Value::String("function".to_string()));
        if self.function_present {
            let mut function = Map::new();
            function.insert("name".to_string(), self.name.clone().unwrap_or(Value::Null));
            function.insert(
                "arguments".to_string(),
                self.arguments.clone().unwrap_or(Value::Null),
            );
            map.insert("function".to_string(), Value::Object(function));
        } else {
            map.insert("function".to_string(), Value::Null);
        }
        Value::Object(map)
    }

    /// Streaming output shape for comparisons/tests.
    pub fn to_stream_view(&self) -> Value {
        let mut function = Map::new();
        function.insert("name".to_string(), self.name.clone().unwrap_or(Value::Null));
        function.insert(
            "arguments".to_string(),
            self.arguments.clone().unwrap_or(Value::Null),
        );
        let mut map = Map::new();
        map.insert("id".to_string(), self.id.clone().unwrap_or(Value::Null));
        map.insert("function".to_string(), Value::Object(function));
        Value::Object(map)
    }
}

/// Assembled assistant message (`SimpleNamespace(content, reasoning_content, tool_calls)` in
/// the original plus fields the pilot audits: `usage` and the last observed `model`).
///
/// For streaming, `content` is always a string and empty reasoning is `None`. For
/// non-streaming, raw JSON values are preserved (`content: 5`, `reasoning_content: []`).
#[derive(Debug, Clone, PartialEq)]
pub struct AssistantMessage {
    pub content: Value,
    pub reasoning_content: Option<Value>,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Option<Value>,
    pub model: Option<Value>,
}

impl AssistantMessage {
    /// `answer = message.content or ""` (truthiness, not just `None`).
    pub fn answer_text(&self) -> String {
        if pyjson::py_truthy(&self.content) {
            pyjson::py_str(&self.content)
        } else {
            String::new()
        }
    }

    /// The assistant message appended to `messages` when the round requested tools:
    /// `role`, `content` (always a string for streams; raw for non-streams with non-string
    /// values), `tool_calls`, and `reasoning_content` only when present (`None` omits the
    /// key, an empty string keeps it -- matching the non-stream vs stream edge in
    /// `agent.py:861-864`). Returns `None` for a final plain reply.
    pub fn assistant_context_message(&self) -> Option<Value> {
        if self.tool_calls.is_empty() {
            return None;
        }
        let mut map = Map::new();
        map.insert("role".to_string(), Value::String("assistant".to_string()));
        map.insert("content".to_string(), self.content.clone());
        map.insert(
            "tool_calls".to_string(),
            Value::Array(
                self.tool_calls
                    .iter()
                    .map(ToolCall::to_assistant_value)
                    .collect(),
            ),
        );
        if let Some(reasoning) = &self.reasoning_content {
            map.insert("reasoning_content".to_string(), reasoning.clone());
        }
        Some(Value::Object(map))
    }
}

/// Non-streaming request (`chat.completions.create` in the main loop, memory compression,
/// or `probe_tools`). `stream` is never sent by this call shape.
#[derive(Debug, Clone)]
pub struct ChatRequest {
    /// Model as a string (existing callers/readers keep compiling).
    pub model: String,
    /// Raw configured model value when it is not a string: Python `create(model=7)` /
    /// `streamed_message(client, 7)` send `"model": 7`, so non-string config values are
    /// preserved instead of being stringified. `None` sends `model` as a JSON string.
    pub model_value: Option<Value>,
    pub messages: Vec<Value>,
    pub tools: Option<Vec<Value>>,
    pub tool_choice: Option<Value>,
    pub max_tokens: Option<u32>,
    pub response_format: Option<Value>,
    pub extra_body: Option<Map<String, Value>>,
}

impl ChatRequest {
    pub fn new(model: impl Into<String>, messages: Vec<Value>) -> Self {
        Self {
            model: model.into(),
            model_value: None,
            messages,
            tools: None,
            tool_choice: None,
            max_tokens: None,
            response_format: None,
            extra_body: None,
        }
    }

    /// Send a raw JSON value as `"model"` (matches Python's non-string `model` requests).
    pub fn with_model_value(mut self, model: impl Into<Value>) -> Self {
        self.model_value = Some(model.into());
        self
    }

    pub fn with_tools(mut self, tools: Vec<Value>) -> Self {
        self.tools = Some(tools);
        self
    }

    pub fn with_tool_choice(mut self, tool_choice: Value) -> Self {
        self.tool_choice = Some(tool_choice);
        self
    }

    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = Some(max_tokens);
        self
    }

    pub fn with_response_format(mut self, response_format: Value) -> Self {
        self.response_format = Some(response_format);
        self
    }

    pub fn with_extra_body(mut self, extra_body: Map<String, Value>) -> Self {
        self.extra_body = Some(extra_body);
        self
    }

    /// Ordered JSON body matching the Python SDK (`chat_completions.create`).
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("messages".to_string(), Value::Array(self.messages.clone()));
        map.insert(
            "model".to_string(),
            self.model_value
                .clone()
                .unwrap_or_else(|| Value::String(self.model.clone())),
        );
        if let Some(max_tokens) = self.max_tokens {
            map.insert(
                "max_tokens".to_string(),
                Value::Number(Number::from(max_tokens)),
            );
        }
        if let Some(response_format) = &self.response_format {
            map.insert("response_format".to_string(), response_format.clone());
        }
        if let Some(tool_choice) = &self.tool_choice {
            map.insert("tool_choice".to_string(), tool_choice.clone());
        }
        if let Some(tools) = &self.tools {
            map.insert("tools".to_string(), Value::Array(tools.clone()));
        }
        if let Some(extra) = &self.extra_body {
            for (key, value) in extra {
                map.insert(key.clone(), value.clone());
            }
        }
        Value::Object(map)
    }

    /// Compact UTF-8 JSON exactly as httpx sends it (`ensure_ascii=False`, `,`/`:`,
    /// `allow_nan=False`).
    pub fn to_body(&self) -> Result<Vec<u8>, ModelError> {
        Ok(pyjson::dumps(&self.to_json(), &pyjson::DumpOptions::compact())?.into_bytes())
    }
}

/// Streaming request (`streamed_message`): `max_tokens=8192`, `stream=true`, and
/// `stream_options={"include_usage": true}` by default.
#[derive(Debug, Clone)]
pub struct StreamRequest {
    /// Model as a string (see [`ChatRequest::model`]).
    pub model: String,
    /// Raw configured model value (see [`ChatRequest::model_value`]).
    pub model_value: Option<Value>,
    pub messages: Vec<Value>,
    pub tools: Option<Vec<Value>>,
    pub tool_choice: Option<Value>,
    pub max_tokens: Option<u32>,
    pub response_format: Option<Value>,
    pub stream_options: Option<Value>,
    pub extra_body: Option<Map<String, Value>>,
}

impl StreamRequest {
    /// Same defaults as `agent.streamed_message(client, model, messages, ..., tools)`:
    /// `tools` is always sent as a list (pass `Some(vec![])` to send `"tools": []`).
    pub fn new(model: impl Into<String>, messages: Vec<Value>, tools: Option<Vec<Value>>) -> Self {
        let mut stream_options = Map::new();
        stream_options.insert("include_usage".to_string(), Value::Bool(true));
        Self {
            model: model.into(),
            model_value: None,
            messages,
            tools,
            tool_choice: None,
            max_tokens: Some(STREAM_MAX_TOKENS),
            response_format: None,
            stream_options: Some(Value::Object(stream_options)),
            extra_body: None,
        }
    }

    /// Send a raw JSON value as `"model"` (see [`ChatRequest::with_model_value`]).
    pub fn with_model_value(mut self, model: impl Into<Value>) -> Self {
        self.model_value = Some(model.into());
        self
    }

    pub fn with_tool_choice(mut self, tool_choice: Value) -> Self {
        self.tool_choice = Some(tool_choice);
        self
    }

    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = Some(max_tokens);
        self
    }

    pub fn with_extra_body(mut self, extra_body: Map<String, Value>) -> Self {
        self.extra_body = Some(extra_body);
        self
    }

    /// Ordered JSON body matching the Python SDK (`stream=True`).
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("messages".to_string(), Value::Array(self.messages.clone()));
        map.insert(
            "model".to_string(),
            self.model_value
                .clone()
                .unwrap_or_else(|| Value::String(self.model.clone())),
        );
        if let Some(max_tokens) = self.max_tokens {
            map.insert(
                "max_tokens".to_string(),
                Value::Number(Number::from(max_tokens)),
            );
        }
        if let Some(response_format) = &self.response_format {
            map.insert("response_format".to_string(), response_format.clone());
        }
        map.insert("stream".to_string(), Value::Bool(true));
        if let Some(stream_options) = &self.stream_options {
            map.insert("stream_options".to_string(), stream_options.clone());
        }
        if let Some(tool_choice) = &self.tool_choice {
            map.insert("tool_choice".to_string(), tool_choice.clone());
        }
        if let Some(tools) = &self.tools {
            map.insert("tools".to_string(), Value::Array(tools.clone()));
        }
        if let Some(extra) = &self.extra_body {
            for (key, value) in extra {
                map.insert(key.clone(), value.clone());
            }
        }
        Value::Object(map)
    }

    pub fn to_body(&self) -> Result<Vec<u8>, ModelError> {
        Ok(pyjson::dumps(&self.to_json(), &pyjson::DumpOptions::compact())?.into_bytes())
    }
}

/// `choices[0]` of a non-streaming response after `first_choice()` validation.
#[derive(Debug, Clone)]
pub struct Choice {
    pub index: Option<i64>,
    /// Raw `finish_reason` (`None` when missing/null; non-string values preserved).
    pub finish_reason: Option<Value>,
    pub message: ResponseMessage,
}

/// Parsed `message` of `choices[0]`, keeping raw JSON types and the raw `tool_calls` value
/// so Python's access/error semantics can be reproduced.
#[derive(Debug, Clone, Default)]
pub struct ResponseMessage {
    /// `message.content`: `None` for missing/null; otherwise the raw JSON value (string,
    /// number, bool, list, dict, ...).
    pub content: Option<Value>,
    /// `getattr(message, "reasoning_content", None)`: `None` for missing/null; raw otherwise.
    pub reasoning_content: Option<Value>,
    /// `message.tool_calls` raw value (missing → `Null`; falsey and truthy non-arrays kept).
    pub tool_calls_raw: Value,
    pub raw: Value,
}

impl ResponseMessage {
    /// `requested = message.tool_calls or []`, then the per-item attribute accesses used by
    /// `run_research`'s assistant-message construction:
    ///
    /// - falsey `tool_calls` (including `null`, `0`, `false`, `""`, `[]`, `{}`) → empty list;
    /// - array: each element must be a mapping (`t.id`) and carry a `function` mapping
    ///   (`t.function.name` / `.arguments`), otherwise `AttributeError`: non-string values
    ///   are preserved;
    /// - non-empty dict/string: iteration yields keys/characters (strings) → `AttributeError`;
    /// - number/bool truthy: not iterable → `TypeError`.
    pub fn loop_tool_calls(&self) -> Result<Vec<ToolCall>, ModelError> {
        let raw = &self.tool_calls_raw;
        if !pyjson::py_truthy(raw) {
            return Ok(Vec::new());
        }
        match raw {
            Value::Array(items) => {
                let mut calls = Vec::with_capacity(items.len());
                for item in items {
                    let Some(map) = item.as_object() else {
                        return Err(ModelError::exception(
                            "AttributeError",
                            format!(
                                "'{}' object has no attribute 'id'",
                                pyjson::py_type_name(item)
                            ),
                        ));
                    };
                    let function = map.get("function").and_then(Value::as_object);
                    let Some(function) = function else {
                        return Err(ModelError::exception(
                            "AttributeError",
                            "'NoneType' object has no attribute 'name'",
                        ));
                    };
                    calls.push(ToolCall {
                        id: optional_value(map.get("id")),
                        name: optional_value(function.get("name")),
                        arguments: optional_value(function.get("arguments")),
                        function_present: true,
                    });
                }
                Ok(calls)
            }
            Value::Object(_) | Value::String(_) => {
                if pyjson::is_nan_value(raw) {
                    // iteration over a float: `for t in nan or []` -> TypeError
                    return Err(ModelError::exception(
                        "TypeError",
                        "'float' object is not iterable",
                    ));
                }
                Err(ModelError::exception(
                    "AttributeError",
                    "'str' object has no attribute 'id'",
                ))
            }
            Value::Number(_) | Value::Bool(_) => {
                Err(ModelError::exception("TypeError", "object is not iterable"))
            }
            Value::Null => Ok(Vec::new()),
        }
    }

    /// `probe_tools`'s access sequence:
    /// `calls = message.tool_calls or []; len(calls) != 1` → probe `ValueError`;
    /// `calls[0]` by Python subscript rules (`KeyError` for non-empty dict, first character
    /// for a 1-char string, `AttributeError` for non-mapping element); then
    /// `calls[0].function.name` and `.arguments` (missing/non-object function →
    /// `AttributeError`). Returns `(name, arguments)` raw values.
    pub fn probe_call(&self) -> Result<(Option<Value>, Option<Value>), ModelError> {
        let raw = &self.tool_calls_raw;
        if !pyjson::py_truthy(raw) {
            return Err(py_probe_failed());
        }
        if pyjson::is_nan_value(raw) {
            return Err(ModelError::exception(
                "TypeError",
                "object of type 'float' has no len()",
            ));
        }
        let length = match raw {
            Value::Array(items) => items.len(),
            Value::Object(map) => map.len(),
            Value::String(text) => text.chars().count(),
            other => {
                return Err(ModelError::exception(
                    "TypeError",
                    format!(
                        "object of type '{}' has no len()",
                        pyjson::py_type_name(other)
                    ),
                ));
            }
        };
        if length != 1 {
            return Err(py_probe_failed());
        }
        let first: Value = match raw {
            Value::Array(items) => items[0].clone(),
            Value::Object(_) => {
                return Err(ModelError::exception("KeyError", "0"));
            }
            Value::String(text) => Value::String(text.chars().next().unwrap().to_string()),
            _ => unreachable!("length 1 implies array/object/string"),
        };
        let Some(map) = first.as_object() else {
            return Err(ModelError::exception(
                "AttributeError",
                format!(
                    "'{}' object has no attribute 'function'",
                    pyjson::py_type_name(&first)
                ),
            ));
        };
        let Some(function) = map.get("function").and_then(Value::as_object) else {
            return Err(ModelError::exception(
                "AttributeError",
                "'NoneType' object has no attribute 'name'",
            ));
        };
        Ok((
            optional_value(function.get("name")),
            optional_value(function.get("arguments")),
        ))
    }
}

impl Choice {
    /// `message.content`, `reasoning_content`, `tool_calls` (validated through
    /// [`ResponseMessage::loop_tool_calls`]), plus usage/model for the assistant message.
    /// `content` becomes `""` when the provider returned null/missing; non-string values are
    /// preserved raw (so the loop sees the same `AttributeError`/`TypeError` classes as
    /// Python when a truthy non-array `tool_calls` or a missing `function` is present).
    pub fn into_assistant_message(
        self,
        usage: Option<Value>,
        model: Option<Value>,
    ) -> Result<AssistantMessage, ModelError> {
        let tool_calls = self.message.loop_tool_calls()?;
        Ok(AssistantMessage {
            content: self
                .message
                .content
                .as_ref()
                .cloned()
                .unwrap_or_else(|| Value::String(String::new())),
            reasoning_content: self.message.reasoning_content.clone(),
            tool_calls,
            usage,
            model,
        })
    }
}

/// Parsed non-streaming response. Keeps the raw JSON so unknown fields stay accessible
/// (`model` for the pilot, extra message fields, ...).
#[derive(Debug, Clone)]
pub struct ChatResponse {
    pub raw: Value,
}

/// Pydantic lax `int` validation for one JSON value (as used by `CompletionUsage` int fields):
/// bool → 0/1, integral finite float → int, integer strings with optional sign, single
/// underscores between digits and an optional all-zero fraction (`"1.0"` → 1). Returns the
/// canonical decimal text; `None` when validation fails.
fn pydantic_int_text(value: &Value) -> Option<String> {
    if pyjson::is_nan_value(value) {
        return None;
    }
    match value {
        Value::Bool(flag) => Some(if *flag { "1" } else { "0" }.to_string()),
        Value::Number(number) => {
            let raw = number.to_string();
            let is_float = raw.contains('.')
                || raw.contains('e')
                || raw.contains('E')
                || matches!(raw.as_str(), "NaN" | "Infinity" | "-Infinity");
            if is_float {
                let parsed: f64 = match raw.as_str() {
                    "Infinity" => f64::INFINITY,
                    "-Infinity" => f64::NEG_INFINITY,
                    "NaN" => f64::NAN,
                    other => other.parse().ok()?,
                };
                if !parsed.is_finite() || parsed.fract() != 0.0 {
                    return None;
                }
                if parsed == 0.0 {
                    return Some("0".to_string());
                }
                Some(format!("{parsed:.0}"))
            } else if raw == "-0" {
                Some("0".to_string())
            } else {
                Some(raw)
            }
        }
        Value::String(text) => pydantic_int_string(text),
        _ => None,
    }
}

/// Pydantic's lax `str` → `int` rule: ASCII digits only, Unicode trim, optional sign, single
/// underscores between digits, optional `.0+` fraction (`"1.0"`, `"1_0.0"`; not `"1.5"`,
/// `"1e2"`, `"1."`, `".0"`, `"1.0_0"`).
fn pydantic_int_string(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (negative, rest) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let (integer_part, fraction_part) = match rest.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (rest, None),
    };
    if let Some(fraction) = fraction_part {
        if fraction.is_empty() || !fraction.bytes().all(|byte| byte == b'0') {
            return None;
        }
    }
    let bytes = integer_part.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut digits = String::new();
    let mut previous_digit = false;
    for (index, byte) in bytes.iter().enumerate() {
        if byte.is_ascii_digit() {
            digits.push(*byte as char);
            previous_digit = true;
        } else if *byte == b'_' {
            if !previous_digit
                || bytes
                    .get(index + 1)
                    .is_none_or(|next| !next.is_ascii_digit())
            {
                return None;
            }
            previous_digit = false;
        } else {
            return None;
        }
    }
    let digits = digits.trim_start_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    if negative && digits != "0" {
        Some(format!("-{digits}"))
    } else {
        Some(digits.to_string())
    }
}

fn pydantic_int(value: &Value) -> Option<Value> {
    pydantic_int_text(value).map(|text| pyjson::integer_value(&text))
}

const TOP_INT_FIELDS: [&str; 3] = ["completion_tokens", "prompt_tokens", "total_tokens"];
const COMPLETION_DETAIL_FIELDS: [&str; 4] = [
    "accepted_prediction_tokens",
    "audio_tokens",
    "reasoning_tokens",
    "rejected_prediction_tokens",
];
const PROMPT_DETAIL_FIELDS: [&str; 3] = ["audio_tokens", "cache_write_tokens", "cached_tokens"];

fn detail_fields_for(key: &str) -> &'static [&'static str] {
    if key == "completion_tokens_details" {
        &COMPLETION_DETAIL_FIELDS
    } else {
        &PROMPT_DETAIL_FIELDS
    }
}

fn render_details_validated(
    inner: &Map<String, Value>,
    fields: &[&str],
) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    for key in fields {
        if let Some(value) = inner.get(*key) {
            if value.is_null() {
                continue;
            }
            out.insert((*key).to_string(), pydantic_int(value)?);
        }
    }
    for (key, value) in inner {
        if fields.contains(&key.as_str()) || value.is_null() {
            continue;
        }
        out.insert(key.clone(), clone_if_shallow(value, 40));
    }
    Some(out)
}

fn render_details_loose(inner: &Map<String, Value>, fields: &[&str]) -> Map<String, Value> {
    let mut out = Map::new();
    for key in fields {
        if let Some(value) = inner.get(*key) {
            if value.is_null() {
                continue;
            }
            out.insert((*key).to_string(), clone_if_shallow(value, 40));
        }
    }
    for (key, value) in inner {
        if fields.contains(&key.as_str()) || value.is_null() {
            continue;
        }
        out.insert(key.clone(), clone_if_shallow(value, 40));
    }
    out
}

/// Pydantic validation of the whole `CompletionUsage`: all three int fields must be present
/// and coercible, and each detail object (when present and non-null) must validate; then the
/// values are dumped coerced in declared field order.
fn render_usage_validated(raw: &Map<String, Value>) -> Option<Map<String, Value>> {
    let mut coerced: Vec<(&str, Value)> = Vec::with_capacity(3);
    for key in TOP_INT_FIELDS {
        let value = raw.get(key)?;
        coerced.push((key, pydantic_int(value)?));
    }
    let mut details: Vec<(&str, Option<Map<String, Value>>)> = Vec::with_capacity(2);
    for key in ["completion_tokens_details", "prompt_tokens_details"] {
        let rendered = match raw.get(key) {
            None | Some(Value::Null) => None,
            Some(Value::Object(inner)) => {
                Some(render_details_validated(inner, detail_fields_for(key))?)
            }
            Some(_) => return None,
        };
        details.push((key, rendered));
    }
    let mut out = Map::new();
    for (key, value) in coerced {
        out.insert(key.to_string(), value);
    }
    for (key, value) in details {
        if let Some(value) = value {
            out.insert(key.to_string(), Value::Object(value));
        }
    }
    for (key, value) in raw {
        if TOP_INT_FIELDS.contains(&key.as_str())
            || key == "completion_tokens_details"
            || key == "prompt_tokens_details"
            || value.is_null()
        {
            continue;
        }
        out.insert(key.clone(), clone_if_shallow(value, 40));
    }
    Some(out)
}

/// Loose `construct` fallback: top-level int fields keep their raw values, while each detail
/// object is still validated on its own (and falls back to raw fields when it fails).
fn render_usage_loose(raw: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for key in TOP_INT_FIELDS {
        if let Some(value) = raw.get(key) {
            if !value.is_null() {
                out.insert(key.to_string(), clone_if_shallow(value, 40));
            }
        }
    }
    for key in ["completion_tokens_details", "prompt_tokens_details"] {
        let Some(value) = raw.get(key) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let fields = detail_fields_for(key);
        let rendered = match value {
            Value::Object(inner) => match render_details_validated(inner, fields) {
                Some(valid) => Value::Object(valid),
                None => Value::Object(render_details_loose(inner, fields)),
            },
            other => clone_if_shallow(other, 40),
        };
        out.insert(key.to_string(), rendered);
    }
    for (key, value) in raw {
        if TOP_INT_FIELDS.contains(&key.as_str())
            || key == "completion_tokens_details"
            || key == "prompt_tokens_details"
            || value.is_null()
        {
            continue;
        }
        out.insert(key.clone(), clone_if_shallow(value, 40));
    }
    out
}

impl ChatResponse {
    pub fn new(raw: Value) -> Self {
        Self { raw }
    }

    /// `getattr(response, "model", None)`: missing/null → `None`; raw otherwise.
    pub fn model(&self) -> Option<Value> {
        self.raw
            .as_object()
            .and_then(|map| map.get("model"))
            .filter(|value| !value.is_null())
            .map(|value| clone_if_shallow(value, 64))
    }

    /// `getattr(response, "usage", None)` then `usage.model_dump(exclude_none=True)`:
    /// missing/null (or falsey) -> `None`; object -> canonical dump with declared field
    /// order, extras, and Pydantic validation/fallback coercion; truthy non-object ->
    /// `AttributeError`.
    pub fn usage_dump(&self) -> Result<Option<Value>, ModelError> {
        let Some(map) = self.raw.as_object() else {
            return Ok(None);
        };
        match map.get("usage") {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Object(raw_usage)) => Ok(Some(usage_dump(raw_usage))),
            Some(other) if pyjson::py_truthy(other) => Err(ModelError::exception(
                "AttributeError",
                format!(
                    "'{}' object has no attribute 'model_dump'",
                    pyjson::py_type_name(other)
                ),
            )),
            Some(_) => Ok(None),
        }
    }

    /// `response.choices[0]`, reproducing Python failure classes:
    /// - non-object body → `AttributeError`;
    /// - missing/null choices → `TypeError`;  non-array number/bool → `TypeError`;
    /// - dict → `KeyError` (`choices[0]` on a dict with string keys);
    /// - empty string → `IndexError`; non-empty string → first char → `AttributeError`;
    /// - empty array → `IndexError`; non-object element → `AttributeError`;
    /// - missing/non-object `message` → `AttributeError`.
    pub fn first_choice(&self) -> Result<Choice, ModelError> {
        let map = self.raw.as_object().ok_or_else(|| {
            ModelError::exception(
                "AttributeError",
                format!(
                    "'{}' object has no attribute 'choices'",
                    pyjson::py_type_name(&self.raw)
                ),
            )
        })?;
        let choices = map.get("choices");
        let items = match choices {
            None | Some(Value::Null) => {
                return Err(ModelError::exception(
                    "TypeError",
                    "'NoneType' object is not subscriptable",
                ));
            }
            Some(Value::Array(items)) => items,
            Some(Value::String(text)) => {
                if text.is_empty() {
                    return Err(ModelError::exception(
                        "IndexError",
                        "string index out of range",
                    ));
                }
                return Err(ModelError::exception(
                    "AttributeError",
                    "'str' object has no attribute 'message'",
                ));
            }
            Some(Value::Object(_)) => {
                return Err(ModelError::exception("KeyError", "0"));
            }
            Some(other) => {
                return Err(ModelError::exception(
                    "TypeError",
                    format!(
                        "'{}' object is not subscriptable",
                        pyjson::py_type_name(other)
                    ),
                ));
            }
        };
        let Some(first) = items.first() else {
            return Err(ModelError::exception(
                "IndexError",
                "list index out of range",
            ));
        };
        let choice_map = first.as_object().ok_or_else(|| {
            ModelError::exception(
                "AttributeError",
                format!(
                    "'{}' object has no attribute 'message'",
                    pyjson::py_type_name(first)
                ),
            )
        })?;
        let message = match choice_map.get("message") {
            Some(value @ Value::Object(message)) => parse_message(value, message),
            Some(other) => {
                return Err(ModelError::exception(
                    "AttributeError",
                    format!(
                        "'{}' object has no attribute 'tool_calls'",
                        pyjson::py_type_name(other)
                    ),
                ));
            }
            None => {
                return Err(ModelError::exception(
                    "AttributeError",
                    "'NoneType' object has no attribute 'tool_calls'",
                ));
            }
        };
        let finish_reason = match choice_map.get("finish_reason") {
            None | Some(Value::Null) => None,
            Some(value) => Some(clone_if_shallow(value, 64)),
        };
        Ok(Choice {
            index: match choice_map.get("index") {
                Some(Value::Number(number)) => number.as_i64(),
                _ => None,
            },
            finish_reason,
            message,
        })
    }
}

impl Drop for ChatResponse {
    fn drop(&mut self) {
        // `serde_json::Value`'s drop glue recurses; deep provider extras (~1700 levels) are
        // still parsed by CPython, so tear the tree down iteratively instead of overflowing
        // the caller's stack.
        let raw = std::mem::take(&mut self.raw);
        pyjson::drop_deep(raw);
    }
}

fn parse_message(value: &Value, map: &Map<String, Value>) -> ResponseMessage {
    ResponseMessage {
        content: map
            .get("content")
            .filter(|item| !item.is_null())
            .map(|item| clone_if_shallow(item, 40)),
        reasoning_content: map
            .get("reasoning_content")
            .filter(|item| !item.is_null())
            .map(|item| clone_if_shallow(item, 40)),
        tool_calls_raw: map
            .get("tool_calls")
            .map(|item| clone_if_shallow(item, 40))
            .unwrap_or(Value::Null),
        raw: clone_if_shallow(value, 40),
    }
}

/// Canonical `Usage.model_dump(exclude_none=True)` ordering from the OpenAI Python SDK:
/// Pydantic first validates the whole `CompletionUsage` object (bool/integral float/int-string
/// coercion); if that fails, the SDK's loose `construct` fallback keeps top-level raw values
/// while still validating each detail object independently.
pub fn usage_dump(raw: &Map<String, Value>) -> Value {
    match render_usage_validated(raw) {
        Some(valid) => Value::Object(valid),
        None => Value::Object(render_usage_loose(raw)),
    }
}

/// One streaming chunk after cancel/error/`[DONE]` handling.
#[derive(Debug, Clone)]
pub struct Chunk {
    /// First choice; `None` when `choices` is absent/null/falsey/empty.
    pub choice: Option<ChunkChoice>,
    /// Canonical usage when `chunk.usage` is truthy (even an empty object).
    pub usage: Option<Value>,
    pub model: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct ChunkChoice {
    pub delta: Delta,
    /// Last truthy `finish_reason` (Python `choice.finish_reason or finish`).
    pub finish_reason: Option<Value>,
}

#[derive(Debug, Clone, Default)]
pub struct Delta {
    pub content: Option<String>,
    pub reasoning_content: Option<String>,
    pub tool_calls: Vec<ToolCallDelta>,
}

#[derive(Debug, Clone)]
pub struct ToolCallDelta {
    /// Python dict key for the tool buffer (`tools.setdefault(part.index, ...)`), preserving
    /// Pydantic's int coercion when the whole `tool_calls` list validates and the raw JSON
    /// value otherwise.
    pub index: ToolIndex,
    pub id: Option<String>,
    pub function: Option<ToolFunctionDelta>,
}

/// Python dict key for `delta.tool_calls[].index`.
///
/// Pydantic validates the whole `tool_calls` list: when every part validates, `index` is
/// coerced to a Python `int` (`"0"` → 0, `true` → 1, `1.0` → 1, `"01"` → 1). When any part
/// fails validation (e.g. a missing `index` or `id: 5`), the SDK falls back to loose
/// `construct` and the raw JSON values become keys. Merging follows Python dict key equality:
/// `True == 1 == 1.0`, integral floats equal ints, strings never equal ints, `NaN` never
/// equals anything, and unhashable list/dict indexes raise `TypeError`.
#[derive(Debug, Clone)]
pub enum ToolIndex {
    None,
    Int(String),
    Bool(bool),
    Float(f64),
    Str(String),
}

fn canonical_int_from_float(value: f64) -> Option<String> {
    if !value.is_finite() || value.fract() != 0.0 {
        return None;
    }
    if value == 0.0 {
        Some("0".to_string())
    } else {
        Some(format!("{value:.0}"))
    }
}

fn tool_index_int_matches_float(canonical: &str, value: f64) -> bool {
    canonical_int_from_float(value).is_some_and(|text| text == canonical)
}

impl ToolIndex {
    /// Python dict key equality for two `index` values.
    pub fn python_key_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::None, Self::None) => true,
            (Self::Str(left), Self::Str(right)) => left == right,
            (Self::Int(left), Self::Int(right)) => left == right,
            (Self::Bool(left), Self::Bool(right)) => left == right,
            (Self::Int(int), Self::Bool(flag)) | (Self::Bool(flag), Self::Int(int)) => {
                int == if *flag { "1" } else { "0" }
            }
            (Self::Int(int), Self::Float(float)) | (Self::Float(float), Self::Int(int)) => {
                tool_index_int_matches_float(int, *float)
            }
            (Self::Bool(flag), Self::Float(float)) | (Self::Float(float), Self::Bool(flag)) => {
                tool_index_int_matches_float(if *flag { "1" } else { "0" }, *float)
            }
            (Self::Float(left), Self::Float(right)) => {
                // CPython's `json` decoder returns one cached NaN object for every `NaN`
                // literal, so `tools.setdefault(nan, ...)` sees the same key (dict identity
                // check) and merges NaN indexes within and across chunks.
                (left.is_nan() && right.is_nan()) || left == right
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ToolFunctionDelta {
    pub name: Option<String>,
    pub arguments: Option<String>,
}

fn attribute_error(object: &Value, attribute: &str) -> ModelError {
    ModelError::exception(
        "AttributeError",
        format!(
            "'{}' object has no attribute '{attribute}'",
            pyjson::py_type_name(object)
        ),
    )
}

fn type_error_not_subscriptable(value: &Value) -> ModelError {
    ModelError::exception(
        "TypeError",
        format!(
            "'{}' object is not subscriptable",
            pyjson::py_type_name(value)
        ),
    )
}

fn optional_string_append(
    value: Option<&Value>,
    field: &str,
) -> Result<Option<String>, ModelError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(other) if pyjson::is_nan_value(other) => Err(ModelError::exception(
            "TypeError",
            format!("unsupported operand for '{field}'"),
        )),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(other) if pyjson::py_truthy(other) => Err(ModelError::exception(
            "TypeError",
            format!("unsupported operand for '{field}'"),
        )),
        Some(_) => Ok(None),
    }
}

impl Chunk {
    /// Construct a chunk like the SDK's loose `construct_type` and report the failure class
    /// the original `streamed_message` would hit for malformed shapes:
    /// - non-object chunk → `AttributeError` (`chunk.choices`);
    /// - `choices` null/missing/falsey → skip; number/bool → `TypeError`; dict → `KeyError`;
    ///   non-empty string → first char → `AttributeError`; array element non-object →
    ///   `AttributeError`; missing/null/non-object `delta` → `AttributeError`;
    /// - truthy non-array `delta.tool_calls`: number/bool → `TypeError` (not iterable),
    ///   dict/string → `AttributeError`; non-object parts → `AttributeError`;
    /// - truthy non-string `content`/`reasoning_content`/`id`/`name`/`arguments` →
    ///   `TypeError` (concatenation), falsey non-strings treated as empty.
    pub fn from_value(data: &Value) -> Result<Self, ModelError> {
        let Some(map) = data.as_object() else {
            return Err(attribute_error(data, "choices"));
        };
        let usage = match map.get("usage") {
            None | Some(Value::Null) => None,
            Some(Value::Object(raw_usage)) => Some(usage_dump(raw_usage)),
            Some(other) if pyjson::py_truthy(other) => {
                return Err(attribute_error(other, "model_dump"));
            }
            Some(_) => None,
        };
        // `model` is never surfaced by the streaming loop; keep deep values out of the
        // assembler so dropping them cannot overflow the caller's stack.
        let model = map
            .get("model")
            .filter(|value| !value.is_null())
            .map(|value| clone_if_shallow(value, 40));
        let choices_raw = map.get("choices").unwrap_or(&Value::Null);
        if !pyjson::py_truthy(choices_raw) {
            return Ok(Self {
                choice: None,
                usage,
                model,
            });
        }
        let first: &Value = match choices_raw {
            Value::Array(items) => match items.first() {
                Some(first) => first,
                None => {
                    return Ok(Self {
                        choice: None,
                        usage,
                        model,
                    });
                }
            },
            Value::Object(_) => return Err(ModelError::exception("KeyError", "0")),
            Value::String(text) => {
                if pyjson::is_nan_value(choices_raw) {
                    return Err(type_error_not_subscriptable(choices_raw));
                }
                // Non-empty string: choices[0] is a one-char str; `.delta` fails.
                let _ = text;
                return Err(ModelError::exception(
                    "AttributeError",
                    "'str' object has no attribute 'delta'",
                ));
            }
            other => return Err(type_error_not_subscriptable(other)),
        };
        let Some(choice_map) = first.as_object() else {
            return Err(attribute_error(first, "delta"));
        };
        let delta_value = match choice_map.get("delta") {
            Some(value) => value,
            None => &Value::Null,
        };
        let Some(delta_map) = delta_value.as_object() else {
            return Err(attribute_error(delta_value, "content"));
        };
        let content = optional_string_append(delta_map.get("content"), "content")?;
        let reasoning_content =
            optional_string_append(delta_map.get("reasoning_content"), "reasoning_content")?;
        let tool_calls = match delta_map.get("tool_calls") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(parts)) => {
                // Pydantic validates the whole list first; if any part fails, every part
                // keeps its raw `index` value as the Python dict key.
                let validated: Option<Vec<String>> = parts
                    .iter()
                    .map(validated_tool_index)
                    .collect::<Option<Vec<_>>>();
                let mut parsed = Vec::with_capacity(parts.len());
                match validated {
                    Some(indices) => {
                        for (part, index) in parts.iter().zip(indices) {
                            parsed.push(parse_tool_delta(part, Some(index))?);
                        }
                    }
                    None => {
                        for part in parts {
                            parsed.push(parse_tool_delta(part, None)?);
                        }
                    }
                }
                parsed
            }
            Some(other) if !pyjson::py_truthy(other) => Vec::new(),
            Some(other @ (Value::Object(_) | Value::String(_))) => {
                if pyjson::is_nan_value(other) {
                    return Err(ModelError::exception(
                        "TypeError",
                        "'float' object is not iterable",
                    ));
                }
                // Iterating a dict yields keys (str), a string yields chars (str): `part.index`
                // raises AttributeError.
                return Err(ModelError::exception(
                    "AttributeError",
                    "'str' object has no attribute 'index'",
                ));
            }
            Some(other) => {
                return Err(ModelError::exception(
                    "TypeError",
                    format!("'{}' object is not iterable", pyjson::py_type_name(other)),
                ));
            }
        };
        let finish_reason = match choice_map.get("finish_reason") {
            Some(value) if pyjson::py_truthy(value) => Some(clone_if_shallow(value, 64)),
            _ => None,
        };
        Ok(Self {
            choice: Some(ChunkChoice {
                delta: Delta {
                    content,
                    reasoning_content,
                    tool_calls,
                },
                finish_reason,
            }),
            usage,
            model,
        })
    }
}

/// Pydantic validation of one `ChoiceDeltaToolCall` part: required `index` coerced to int,
/// optional `id`/`type` strings, optional `function` object with optional string `name`/
/// `arguments`. Returns the canonical int text for `index` when the part validates.
fn validated_tool_index(part: &Value) -> Option<String> {
    let map = part.as_object()?;
    let index = pydantic_int_text(map.get("index")?)?;
    for field in ["id", "type"] {
        if let Some(value) = map.get(field) {
            if !value.is_null() && !matches!(value, Value::String(_)) {
                return None;
            }
        }
    }
    if let Some(function) = map.get("function") {
        if !function.is_null() {
            let inner = function.as_object()?;
            for field in ["name", "arguments"] {
                if let Some(value) = inner.get(field) {
                    if !value.is_null() && !matches!(value, Value::String(_)) {
                        return None;
                    }
                }
            }
        }
    }
    Some(index)
}

/// Raw JSON `index` used as the Python dict key in the loose `construct` fallback.
fn raw_tool_index(value: Option<&Value>) -> Result<ToolIndex, ModelError> {
    match value {
        None | Some(Value::Null) => Ok(ToolIndex::None),
        Some(value) if pyjson::is_nan_value(value) => Ok(ToolIndex::Float(f64::NAN)),
        Some(Value::Bool(flag)) => Ok(ToolIndex::Bool(*flag)),
        Some(Value::Number(number)) => {
            let raw = number.to_string();
            let is_float = raw.contains('.')
                || raw.contains('e')
                || raw.contains('E')
                || matches!(raw.as_str(), "NaN" | "Infinity" | "-Infinity");
            if is_float {
                let parsed: f64 = match raw.as_str() {
                    "Infinity" => f64::INFINITY,
                    "-Infinity" => f64::NEG_INFINITY,
                    "NaN" => f64::NAN,
                    other => other.parse().unwrap_or(f64::NAN),
                };
                Ok(ToolIndex::Float(parsed))
            } else if raw == "-0" {
                Ok(ToolIndex::Int("0".to_string()))
            } else {
                Ok(ToolIndex::Int(raw))
            }
        }
        Some(Value::String(text)) => Ok(ToolIndex::Str(text.clone())),
        Some(Value::Array(_)) => Err(ModelError::exception(
            "TypeError",
            "unhashable type: 'list'",
        )),
        Some(Value::Object(_)) => Err(ModelError::exception(
            "TypeError",
            "unhashable type: 'dict'",
        )),
    }
}

fn parse_tool_delta(
    part: &Value,
    validated_index: Option<String>,
) -> Result<ToolCallDelta, ModelError> {
    let Some(map) = part.as_object() else {
        return Err(attribute_error(part, "index"));
    };
    let index = match validated_index {
        Some(canonical) => ToolIndex::Int(canonical),
        None => raw_tool_index(map.get("index"))?,
    };
    let id = optional_string_append(map.get("id"), "id")?;
    let function = match map.get("function") {
        None | Some(Value::Null) => None,
        Some(Value::Object(inner)) => Some(ToolFunctionDelta {
            name: optional_string_append(inner.get("name"), "name")?,
            arguments: optional_string_append(inner.get("arguments"), "arguments")?,
        }),
        Some(other) if pyjson::py_truthy(other) => return Err(attribute_error(other, "name")),
        Some(_) => None,
    };
    Ok(ToolCallDelta {
        index,
        id,
        function,
    })
}

/// The `capability_probe` tool definition from `agent.probe_tools` (exact schema).
pub fn capability_probe_tool() -> Value {
    let mut token = Map::new();
    token.insert("type".to_string(), Value::String("string".to_string()));
    token.insert(
        "enum".to_string(),
        Value::Array(vec![Value::String("ok".to_string())]),
    );
    let mut properties = Map::new();
    properties.insert("token".to_string(), Value::Object(token));
    let mut parameters = Map::new();
    parameters.insert("type".to_string(), Value::String("object".to_string()));
    parameters.insert("properties".to_string(), Value::Object(properties));
    parameters.insert(
        "required".to_string(),
        Value::Array(vec![Value::String("token".to_string())]),
    );
    parameters.insert("additionalProperties".to_string(), Value::Bool(false));
    let mut function = Map::new();
    function.insert(
        "name".to_string(),
        Value::String("capability_probe".to_string()),
    );
    function.insert(
        "description".to_string(),
        Value::String("Return the probe token.".to_string()),
    );
    function.insert("parameters".to_string(), Value::Object(parameters));
    let mut tool = Map::new();
    tool.insert("type".to_string(), Value::String("function".to_string()));
    tool.insert("function".to_string(), Value::Object(function));
    Value::Object(tool)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_body_key_order_matches_the_python_sdk() {
        let tool = capability_probe_tool();
        let messages = vec![user_message("Call")];
        let request = ChatRequest::new("fake", messages.clone())
            .with_max_tokens(4096)
            .with_tool_choice(json!("auto"))
            .with_tools(vec![tool.clone()]);
        assert_eq!(
            String::from_utf8(request.to_body().unwrap()).unwrap(),
            concat!(
                r#"{"messages":[{"role":"user","content":"Call"}],"model":"fake","max_tokens":4096,"#,
                r#""tool_choice":"auto","tools":[{"type":"function","function":{"name":"capability_probe","description":"Return the probe token.","parameters":{"type":"object","properties":{"token":{"type":"string","enum":["ok"]}},"required":["token"],"additionalProperties":false}}}]}"#
            )
        );
        let stream = StreamRequest::new("fake", messages, Some(vec![tool]));
        assert_eq!(
            String::from_utf8(stream.to_body().unwrap()).unwrap(),
            concat!(
                r#"{"messages":[{"role":"user","content":"Call"}],"model":"fake","max_tokens":8192,"stream":true,"#,
                r#""stream_options":{"include_usage":true},"tools":[{"type":"function","function":{"name":"capability_probe","description":"Return the probe token.","parameters":{"type":"object","properties":{"token":{"type":"string","enum":["ok"]}},"required":["token"],"additionalProperties":false}}}]}"#
            )
        );
    }

    #[test]
    fn assistant_context_message_roundtrips_reasoning_content() {
        let message = AssistantMessage {
            content: Value::String(String::new()),
            reasoning_content: Some(Value::String("先查工具。".to_string())),
            tool_calls: vec![ToolCall::new("t1", "get_news", "{\"keyword\":\"\"}")],
            usage: None,
            model: None,
        };
        let value = message.assistant_context_message().unwrap();
        let keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["role", "content", "tool_calls", "reasoning_content"]);
        assert_eq!(value["content"], "");
        assert_eq!(value["tool_calls"][0]["function"]["name"], "get_news");
        assert_eq!(value["reasoning_content"], "先查工具。");
        let mut plain = message.clone();
        plain.tool_calls.clear();
        assert!(plain.assistant_context_message().is_none());
    }

    #[test]
    fn usage_dump_follows_sdk_field_order_and_coerces_int_strings() {
        let raw: Map<String, Value> = serde_json::from_value(json!({
            "prompt_tokens": "1",
            "completion_tokens": 2,
            "total_tokens": 3,
            "prompt_cache_hit_tokens": 7,
            "completion_tokens_details": {"reasoning_tokens": "2", "audio_tokens": null, "x": 1},
            "extra_usage": {"y": 2},
            "prompt_tokens_details": null,
        }))
        .unwrap();
        let dumped = usage_dump(&raw);
        assert_eq!(
            pyjson::dumps(&dumped, &pyjson::DumpOptions::compact()).unwrap(),
            r#"{"completion_tokens":2,"prompt_tokens":1,"total_tokens":3,"completion_tokens_details":{"reasoning_tokens":2,"x":1},"prompt_cache_hit_tokens":7,"extra_usage":{"y":2}}"#
        );
        let nested_str = serde_json::from_value(
            json!({"prompt_tokens": 1.5, "completion_tokens": 2, "total_tokens": 3}),
        )
        .unwrap();
        let usage_obj = usage_dump(&nested_str);
        assert_eq!(usage_obj["prompt_tokens"], 1.5);
    }

    #[test]
    fn chunk_parse_matches_loose_sdk_construction() {
        let chunk = Chunk::from_value(&json!({"choices": [], "usage": {"prompt_tokens": 20, "total_tokens": 30, "completion_tokens": 10}})).unwrap();
        assert!(chunk.choice.is_none());
        assert_eq!(
            pyjson::dumps(&chunk.usage.unwrap(), &pyjson::DumpOptions::compact()).unwrap(),
            r#"{"completion_tokens":10,"prompt_tokens":20,"total_tokens":30}"#
        );
        let error = Chunk::from_value(&json!({"choices": [{"index": 0, "finish_reason": "stop"}]}))
            .unwrap_err();
        assert_eq!(error.class(), "AttributeError");
        let no_choices = Chunk::from_value(&json!({"id": "c"})).unwrap();
        assert!(no_choices.choice.is_none());
        assert_eq!(
            Chunk::from_value(&json!({"choices": 5}))
                .unwrap_err()
                .class(),
            "TypeError"
        );
        assert_eq!(
            Chunk::from_value(&json!({"choices": true}))
                .unwrap_err()
                .class(),
            "TypeError"
        );
        assert_eq!(
            Chunk::from_value(&json!({"choices": {"0": {}}}))
                .unwrap_err()
                .class(),
            "KeyError"
        );
        assert_eq!(
            Chunk::from_value(&json!({"choices": "abc"}))
                .unwrap_err()
                .class(),
            "AttributeError"
        );
        assert_eq!(
            Chunk::from_value(&json!({"choices": [{"delta": {"tool_calls": 5}}]}))
                .unwrap_err()
                .class(),
            "TypeError"
        );
        assert_eq!(
            Chunk::from_value(&json!({"choices": [{"delta": {"tool_calls": {"a": 1}}}]}))
                .unwrap_err()
                .class(),
            "AttributeError"
        );
        let fa = Chunk::from_value(&json!({"choices": [{"delta": {"content": "a", "reasoning": "alt"}, "finish_reason": "stop"}], "x": "NaN"})).unwrap();
        assert!(fa.choice.is_some());
    }

    #[test]
    fn nonstream_response_failure_classes_and_raw_values() {
        let response = ChatResponse::new(json!({"id": "x"}));
        assert_eq!(response.first_choice().unwrap_err().class(), "TypeError");
        let empty = ChatResponse::new(json!({"choices": []}));
        assert_eq!(empty.first_choice().unwrap_err().class(), "IndexError");
        let list = ChatResponse::new(json!([]));
        assert_eq!(list.first_choice().unwrap_err().class(), "AttributeError");
        assert_eq!(
            ChatResponse::new(json!({"choices": 5}))
                .first_choice()
                .unwrap_err()
                .class(),
            "TypeError"
        );
        assert_eq!(
            ChatResponse::new(json!({"choices": true}))
                .first_choice()
                .unwrap_err()
                .class(),
            "TypeError"
        );
        assert_eq!(
            ChatResponse::new(json!({"choices": {"0": {"message": {"content": "x"}}}}))
                .first_choice()
                .unwrap_err()
                .class(),
            "KeyError"
        );
        assert_eq!(
            ChatResponse::new(json!({"choices": "abc"}))
                .first_choice()
                .unwrap_err()
                .class(),
            "AttributeError"
        );
        assert_eq!(
            ChatResponse::new(json!({"choices": ""}))
                .first_choice()
                .unwrap_err()
                .class(),
            "IndexError"
        );
        let choice = ChatResponse::new(json!({
            "model": "m",
            "choices": [{"index": 0, "message": {"role": "assistant", "content": "hi", "reasoning_content": "r", "tool_calls": [
                {"id": "t1", "type": "function", "function": {"name": "f", "arguments": "{}"}}
            ]}, "finish_reason": "tool_calls"}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 2, "total_tokens": 3}
        }));
        let usage = choice.usage_dump().unwrap();
        let message = choice
            .first_choice()
            .unwrap()
            .into_assistant_message(usage, choice.model())
            .unwrap();
        assert_eq!(message.content, "hi");
        assert_eq!(message.reasoning_content, Some(json!("r")));
        assert_eq!(message.tool_calls[0].name_str(), Some("f"));
        assert_eq!(message.model, Some(json!("m")));
        let context = message.assistant_context_message().unwrap();
        assert_eq!(
            pyjson::dumps(&context, &pyjson::DumpOptions::compact()).unwrap(),
            r#"{"role":"assistant","content":"hi","tool_calls":[{"id":"t1","type":"function","function":{"name":"f","arguments":"{}"}}],"reasoning_content":"r"}"#
        );
    }

    #[test]
    fn non_array_tool_calls_and_raw_fields_match_python() {
        for (raw, expected) in [
            (json!({"a": 1}), "AttributeError"),
            (json!("abc"), "AttributeError"),
            (json!(5), "TypeError"),
            (json!(true), "TypeError"),
            (json!([5]), "AttributeError"),
            (json!([{"id": "t1", "function": null}]), "AttributeError"),
        ] {
            let message = ResponseMessage {
                tool_calls_raw: raw.clone(),
                ..Default::default()
            };
            assert_eq!(
                message.loop_tool_calls().unwrap_err().class(),
                expected,
                "{raw}"
            );
        }
        let empty = ResponseMessage {
            tool_calls_raw: json!([]),
            ..Default::default()
        };
        assert!(empty.loop_tool_calls().unwrap().is_empty());
        let raw_message = ChatResponse::new(json!({
            "choices": [{"index": 0, "message": {"role": "assistant", "content": 5, "reasoning_content": [], "tool_calls": [{"id": 5, "function": {"name": "capability_probe", "arguments": 7}}]}, "finish_reason": "stop"}],
            "model": true,
        }));
        let choice = raw_message.first_choice().unwrap();
        assert_eq!(choice.message.content, Some(json!(5)));
        assert_eq!(choice.message.reasoning_content, Some(json!([])));
        let calls = choice.message.loop_tool_calls().unwrap();
        assert_eq!(calls[0].id, Some(json!(5)));
        assert_eq!(calls[0].name, Some(json!("capability_probe")));
        assert_eq!(calls[0].arguments, Some(json!(7)));
        assert_eq!(raw_message.model(), Some(json!(true)));
    }
}
