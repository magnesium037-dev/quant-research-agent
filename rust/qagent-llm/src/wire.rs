//! OpenAI-compatible wire types: messages, tool calls, request bodies, non-streaming
//! responses, streaming chunk deltas, and the SDK's `usage.model_dump(exclude_none=True)`
//! ordering.
//!
//! Request bodies reproduce the Python SDK's on-wire key order for the call shapes used by
//! `agent.py` (`messages`, `model`, `max_tokens`, `response_format`, [`stream`,
//! `stream_options`], `tool_choice`, `tools`, then `extra_body` keys). Parsing is lenient
//! about unknown fields (no `deny_unknown_fields`); `reasoning_content` is read from the
//! exact non-standard field name and never aliased to `reasoning`, matching the original.

use serde_json::{Map, Number, Value};

use crate::error::ModelError;
use crate::pyjson;

/// Default request timeout / read-idle timeout in `agent.client_from_env` (`timeout=45.0`).
pub const DEFAULT_TIMEOUT_SECS: u64 = 45;
/// `max_retries=0` in the original client: no automatic retry of any kind.
pub const MAX_RETRIES: u32 = 0;
/// Main-loop streaming request parameters (`streamed_message`).
pub const STREAM_MAX_TOKENS: u32 = 8192;

fn string_field(map: &Map<String, Value>, key: &str) -> Option<String> {
    match map.get(key) {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    }
}

fn integer_field(map: &Map<String, Value>, key: &str) -> Option<i64> {
    match map.get(key) {
        Some(Value::Number(number)) => number.as_i64(),
        _ => None,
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

/// One tool call in a response or assistant message. The Python SDK constructs missing
/// fields as `None`, so `id`/`name`/`arguments` stay optional; `function_present` lets
/// `probe_tools` reproduce an `AttributeError` when a tool call has no `function` object.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolCall {
    pub id: Option<String>,
    pub name: Option<String>,
    pub arguments: Option<String>,
    pub function_present: bool,
}

impl ToolCall {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        arguments: impl Into<String>,
    ) -> Self {
        Self {
            id: Some(id.into()),
            name: Some(name.into()),
            arguments: Some(arguments.into()),
            function_present: true,
        }
    }

    /// `{"id": ..., "type": "function", "function": {"name": ..., "arguments": ...}}`
    /// (insertion order from `agent.py:861-862`).
    pub fn to_assistant_value(&self) -> Value {
        let mut function = Map::new();
        function.insert(
            "name".to_string(),
            self.name.clone().map(Value::String).unwrap_or(Value::Null),
        );
        function.insert(
            "arguments".to_string(),
            self.arguments
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        let mut map = Map::new();
        map.insert(
            "id".to_string(),
            self.id.clone().map(Value::String).unwrap_or(Value::Null),
        );
        map.insert("type".to_string(), Value::String("function".to_string()));
        if self.function_present {
            map.insert("function".to_string(), Value::Object(function));
        } else {
            map.insert("function".to_string(), Value::Null);
        }
        Value::Object(map)
    }

    /// Streaming output shape for comparisons/tests.
    pub fn to_stream_view(&self) -> Value {
        let mut function = Map::new();
        function.insert(
            "name".to_string(),
            self.name.clone().map(Value::String).unwrap_or(Value::Null),
        );
        function.insert(
            "arguments".to_string(),
            self.arguments
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        let mut map = Map::new();
        map.insert(
            "id".to_string(),
            self.id.clone().map(Value::String).unwrap_or(Value::Null),
        );
        map.insert("function".to_string(), Value::Object(function));
        Value::Object(map)
    }
}

/// Assembled assistant message (`SimpleNamespace(content, reasoning_content, tool_calls)` in
/// the original plus fields the pilot audits: `usage` and the last observed `model`).
#[derive(Debug, Clone, PartialEq)]
pub struct AssistantMessage {
    pub content: String,
    /// `None` when the provider returned no reasoning (streaming: empty string -> `None`).
    pub reasoning_content: Option<String>,
    pub tool_calls: Vec<ToolCall>,
    /// `usage.model_dump(exclude_none=True)` when the provider sent usage.
    pub usage: Option<Value>,
    pub model: Option<String>,
}

impl AssistantMessage {
    /// The assistant message appended to `messages` when the round requested tools:
    /// `role`, `content` (always a string), `tool_calls`, and `reasoning_content` only when
    /// present (`None` omits the key, an empty string keeps it -- matching the non-stream
    /// vs stream edge in `agent.py:861-864`). Returns `None` for a final plain reply.
    pub fn assistant_context_message(&self) -> Option<Value> {
        if self.tool_calls.is_empty() {
            return None;
        }
        let mut map = Map::new();
        map.insert("role".to_string(), Value::String("assistant".to_string()));
        map.insert("content".to_string(), Value::String(self.content.clone()));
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
            map.insert(
                "reasoning_content".to_string(),
                Value::String(reasoning.clone()),
            );
        }
        Some(Value::Object(map))
    }
}

/// Non-streaming request (`chat.completions.create` in the main loop, memory compression,
/// or `probe_tools`). `stream` is never sent by this call shape.
#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model: String,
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
            messages,
            tools: None,
            tool_choice: None,
            max_tokens: None,
            response_format: None,
            extra_body: None,
        }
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
        map.insert("model".to_string(), Value::String(self.model.clone()));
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

    /// Compact UTF-8 JSON exactly as httpx sends it (`ensure_ascii=False`, `,`/`:`).
    pub fn to_body(&self) -> Result<Vec<u8>, ModelError> {
        Ok(pyjson::dumps(&self.to_json(), &pyjson::DumpOptions::compact())?.into_bytes())
    }
}

/// Streaming request (`streamed_message`): `max_tokens=8192`, `stream=true`, and
/// `stream_options={"include_usage": true}` by default.
#[derive(Debug, Clone)]
pub struct StreamRequest {
    pub model: String,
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
            messages,
            tools,
            tool_choice: None,
            max_tokens: Some(STREAM_MAX_TOKENS),
            response_format: None,
            stream_options: Some(Value::Object(stream_options)),
            extra_body: None,
        }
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
        map.insert("model".to_string(), Value::String(self.model.clone()));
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
    pub finish_reason: Option<String>,
    pub message: ResponseMessage,
}

#[derive(Debug, Clone, Default)]
pub struct ResponseMessage {
    pub role: Option<String>,
    pub content: Option<String>,
    pub reasoning_content: Option<String>,
    pub tool_calls: Vec<ToolCall>,
    pub raw: Value,
}

impl Choice {
    /// `message.content`, `reasoning_content`, `tool_calls`, plus usage/model for the
    /// assistant message. `content` becomes `""` when the provider returned null.
    pub fn into_assistant_message(
        self,
        usage: Option<Value>,
        model: Option<String>,
    ) -> AssistantMessage {
        AssistantMessage {
            content: self.message.content.unwrap_or_default(),
            reasoning_content: self.message.reasoning_content,
            tool_calls: self.message.tool_calls,
            usage,
            model,
        }
    }
}

/// Parsed non-streaming response. Keeps the raw JSON so unknown fields stay accessible
/// (`model` for the pilot, extra message fields, ...).
#[derive(Debug, Clone)]
pub struct ChatResponse {
    pub raw: Value,
}

impl ChatResponse {
    pub fn new(raw: Value) -> Self {
        Self { raw }
    }

    /// Response `model` string when present (pilot provenance).
    pub fn model(&self) -> Option<String> {
        self.raw
            .as_object()
            .and_then(|map| string_field(map, "model"))
    }

    /// `getattr(response, "usage", None)` then `usage.model_dump(exclude_none=True)`:
    /// missing/null (or falsey) -> `None`; object -> canonical dump; truthy non-object ->
    /// `AttributeError` (`.model_dump` missing), matching the SDK's loose construction.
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

    /// `response.choices[0]`, reproducing the Python failure classes for absent/empty
    /// `choices` and non-object response bodies.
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
            Some(Value::Object(object)) => {
                if object.contains_key("0") {
                    return Err(ModelError::exception(
                        "AttributeError",
                        "'dict' object has no attribute 'message'",
                    ));
                }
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
            Some(Value::Object(message)) => parse_message(message),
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
            Some(Value::String(text)) => Some(text.clone()),
            Some(other) if pyjson::py_truthy(other) => Some(pyjson::canonical(other)),
            _ => None,
        };
        Ok(Choice {
            index: integer_field(choice_map, "index"),
            finish_reason,
            message,
        })
    }
}

fn parse_tool_call(value: &Value) -> ToolCall {
    let Some(map) = value.as_object() else {
        return ToolCall::default();
    };
    let id = string_field(map, "id");
    let function = map.get("function").and_then(Value::as_object);
    ToolCall {
        id,
        name: function.and_then(|function| string_field(function, "name")),
        arguments: function.and_then(|function| string_field(function, "arguments")),
        function_present: function.is_some(),
    }
}

fn parse_message(map: &Map<String, Value>) -> ResponseMessage {
    let tool_calls = match map.get("tool_calls") {
        Some(Value::Array(items)) => items.iter().map(parse_tool_call).collect(),
        _ => Vec::new(),
    };
    ResponseMessage {
        role: string_field(map, "role"),
        content: string_field(map, "content"),
        reasoning_content: string_field(map, "reasoning_content"),
        tool_calls,
        raw: Value::Object(map.clone()),
    }
}

/// Canonical `Usage.model_dump(exclude_none=True)` ordering from the OpenAI Python SDK:
/// top level `completion_tokens`, `prompt_tokens`, `total_tokens`,
/// `completion_tokens_details`, `prompt_tokens_details`, then extra keys in input order;
/// nested detail objects follow their declared field order and then extras. `None` fields
/// are omitted; zero/empty values are kept.
pub fn usage_dump(raw: &Map<String, Value>) -> Value {
    const TOP_FIELDS: [&str; 5] = [
        "completion_tokens",
        "prompt_tokens",
        "total_tokens",
        "completion_tokens_details",
        "prompt_tokens_details",
    ];
    const COMPLETION_DETAIL_FIELDS: [&str; 4] = [
        "accepted_prediction_tokens",
        "audio_tokens",
        "reasoning_tokens",
        "rejected_prediction_tokens",
    ];
    const PROMPT_DETAIL_FIELDS: [&str; 3] = ["audio_tokens", "cache_write_tokens", "cached_tokens"];

    fn ordered(
        raw: &Map<String, Value>,
        declared: &[&str],
        nested: &dyn Fn(&str, &Map<String, Value>) -> Value,
    ) -> Map<String, Value> {
        let mut out = Map::new();
        for key in declared {
            if let Some(value) = raw.get(*key) {
                if value.is_null() {
                    continue;
                }
                let value = match value {
                    Value::Object(inner) => nested(key, inner),
                    other => other.clone(),
                };
                out.insert((*key).to_string(), value);
            }
        }
        for (key, value) in raw {
            if declared.contains(&key.as_str()) || value.is_null() {
                continue;
            }
            out.insert(key.clone(), value.clone());
        }
        out
    }

    let details = |key: &str, inner: &Map<String, Value>| -> Value {
        let fields: &[&str] = match key {
            "completion_tokens_details" => &COMPLETION_DETAIL_FIELDS,
            "prompt_tokens_details" => &PROMPT_DETAIL_FIELDS,
            _ => &[],
        };
        Value::Object(ordered(inner, fields, &|_, inner| {
            Value::Object(inner.clone())
        }))
    };
    Value::Object(ordered(raw, &TOP_FIELDS, &details))
}

/// One streaming chunk after cancel/error/`[DONE]` handling.
#[derive(Debug, Clone)]
pub struct Chunk {
    /// First choice; `None` when `choices` is absent/null/empty (the original skips it).
    pub choice: Option<ChunkChoice>,
    /// Canonical usage when `chunk.usage` is truthy (even an empty object).
    pub usage: Option<Value>,
    pub model: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ChunkChoice {
    pub delta: Delta,
    /// Last non-null `finish_reason` (the original keeps the last truthy value).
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
    /// Missing `index` becomes the Python `None` key (all such parts share one buffer).
    pub index: Option<i64>,
    pub id: Option<String>,
    pub function: Option<ToolFunctionDelta>,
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

fn optional_string_append(
    value: Option<&Value>,
    field: &str,
) -> Result<Option<String>, ModelError> {
    match value {
        None | Some(Value::Null) => Ok(None),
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
    /// the original `streamed_message` would hit for malformed shapes (e.g. a missing/null
    /// `delta` raises `AttributeError` before any preview is emitted).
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
        let model = string_field(map, "model");
        let choice = match map.get("choices") {
            None | Some(Value::Null) => None,
            Some(Value::Array(items)) => {
                let Some(first) = items.first() else {
                    return Ok(Self {
                        choice: None,
                        usage,
                        model,
                    });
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
                let reasoning_content = optional_string_append(
                    delta_map.get("reasoning_content"),
                    "reasoning_content",
                )?;
                let tool_calls = match delta_map.get("tool_calls") {
                    None | Some(Value::Null) => Vec::new(),
                    Some(Value::Array(parts)) => {
                        let mut parsed = Vec::with_capacity(parts.len());
                        for part in parts {
                            parsed.push(parse_tool_delta(part)?);
                        }
                        parsed
                    }
                    Some(other) if !pyjson::py_truthy(other) => Vec::new(),
                    Some(other) => return Err(attribute_error(other, "index")),
                };
                let finish_reason = match choice_map.get("finish_reason") {
                    Some(value) if pyjson::py_truthy(value) => Some(value.clone()),
                    _ => None,
                };
                Some(ChunkChoice {
                    delta: Delta {
                        content,
                        reasoning_content,
                        tool_calls,
                    },
                    finish_reason,
                })
            }
            Some(other) if !pyjson::py_truthy(other) => None,
            Some(other) => return Err(attribute_error(other, "delta")),
        };
        Ok(Self {
            choice,
            usage,
            model,
        })
    }
}

fn parse_tool_delta(part: &Value) -> Result<ToolCallDelta, ModelError> {
    let Some(map) = part.as_object() else {
        return Err(attribute_error(part, "index"));
    };
    let index = match map.get("index") {
        Some(Value::Number(number)) => number.as_i64(),
        _ => None,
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
            content: String::new(),
            reasoning_content: Some("先查工具。".to_string()),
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
    fn usage_dump_follows_sdk_field_order_and_keeps_extras() {
        let raw: Map<String, Value> = serde_json::from_value(json!({
            "prompt_tokens": 1,
            "completion_tokens": 2,
            "total_tokens": 3,
            "prompt_cache_hit_tokens": 7,
            "completion_tokens_details": {"reasoning_tokens": 5, "audio_tokens": null, "x": 1},
            "extra_usage": {"y": 2},
            "prompt_tokens_details": null,
        }))
        .unwrap();
        let dumped = usage_dump(&raw);
        assert_eq!(
            pyjson::dumps(&dumped, &pyjson::DumpOptions::compact()).unwrap(),
            r#"{"completion_tokens":2,"prompt_tokens":1,"total_tokens":3,"completion_tokens_details":{"reasoning_tokens":5,"x":1},"prompt_cache_hit_tokens":7,"extra_usage":{"y":2}}"#
        );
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
    }

    #[test]
    fn nonstream_response_failure_classes() {
        let response = ChatResponse::new(json!({"id": "x"}));
        assert_eq!(response.first_choice().unwrap_err().class(), "TypeError");
        let empty = ChatResponse::new(json!({"choices": []}));
        assert_eq!(empty.first_choice().unwrap_err().class(), "IndexError");
        let list = ChatResponse::new(json!([]));
        assert_eq!(list.first_choice().unwrap_err().class(), "AttributeError");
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
            .into_assistant_message(usage, choice.model());
        assert_eq!(message.content, "hi");
        assert_eq!(message.reasoning_content.as_deref(), Some("r"));
        assert_eq!(message.tool_calls[0].name.as_deref(), Some("f"));
        assert_eq!(message.model.as_deref(), Some("m"));
        let context = message.assistant_context_message().unwrap();
        assert_eq!(
            pyjson::dumps(&context, &pyjson::DumpOptions::compact()).unwrap(),
            r#"{"role":"assistant","content":"hi","tool_calls":[{"id":"t1","type":"function","function":{"name":"f","arguments":"{}"}}],"reasoning_content":"r"}"#
        );
    }
}
