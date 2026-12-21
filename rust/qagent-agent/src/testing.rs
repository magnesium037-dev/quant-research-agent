//! Offline test doubles used by the crate tests and the JSON differential driver.
//!
//! These mirror the original tests' `FakeClient`, `FakeStore` and `patch("qagent.data.*")`
//! doubles; production wiring uses `qagent_llm::OpenAiClient`, `store::Store` and the
//! `qagent-data` client instead.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value};

use qagent_llm::{
    AssistantMessage, BoxFuture, CancelToken, ChatRequest, ChatResponse, EventSink, ModelClient,
    ModelError, StreamRequest, ToolCall,
};

use crate::error::AgentError;
use crate::store::AgentStore;

/// One scripted model response (`FakeClient.responses` item).
#[derive(Debug, Clone)]
pub enum ScriptedResponse {
    /// A non-streaming response body (the raw JSON object, e.g. `{"choices": [...]}`).
    Message(Value),
    /// A Python exception: class + `str(exc)` (`ValueError` uses the visible-message path).
    Error { class: String, message: String },
    /// `KeyboardInterrupt()`.
    Cancelled,
    /// Streaming script: events emitted to the sink, then the assembled message body.
    Stream {
        events: Vec<(String, Value)>,
        message: Value,
    },
}

impl ScriptedResponse {
    pub fn message(raw: &Value) -> Self {
        Self::Message(raw.clone())
    }

    pub fn text(content: &str) -> Self {
        Self::message(&serde_json::json!({"choices": [{"message": {"content": content}}]}))
    }

    pub fn error(class: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Error {
            class: class.into(),
            message: message.into(),
        }
    }

    pub fn cancelled() -> Self {
        Self::Cancelled
    }
}

/// `FakeClient`: records every `create` request and returns scripted responses in order.
pub struct ScriptedModelClient {
    responses: Mutex<VecDeque<ScriptedResponse>>,
    requests: Mutex<Vec<ChatRequest>>,
    stream_requests: Mutex<Vec<StreamRequest>>,
    cancel_after_response: Option<CancelToken>,
    cancelled_once: Mutex<bool>,
}

impl ScriptedModelClient {
    pub fn new(responses: Vec<ScriptedResponse>) -> Self {
        Self {
            responses: Mutex::new(responses.into()),
            requests: Mutex::new(Vec::new()),
            stream_requests: Mutex::new(Vec::new()),
            cancel_after_response: None,
            cancelled_once: Mutex::new(false),
        }
    }

    /// Mirror `CancelClient`: set a cancel token right after a response is returned.
    pub fn with_cancel_after_response(mut self, token: CancelToken) -> Self {
        self.cancel_after_response = Some(token);
        self
    }

    pub fn requests(&self) -> Vec<ChatRequest> {
        self.requests
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    pub fn stream_requests(&self) -> Vec<StreamRequest> {
        self.stream_requests
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    #[expect(
        clippy::result_large_err,
        reason = "returns qagent-llm's public ModelError, the same type as ModelClient"
    )]
    fn next_response(&self, is_stream: bool) -> Result<ScriptedResponse, ModelError> {
        let response = self
            .responses
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .pop_front()
            .ok_or_else(|| ModelError::exception("StopIteration", ""))?;
        let mut triggered = self
            .cancelled_once
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if !*triggered {
            if let Some(token) = &self.cancel_after_response {
                token.cancel();
            }
            *triggered = true;
        }
        let _ = is_stream;
        Ok(response)
    }

    fn model_error(class: &str, message: &str) -> ModelError {
        match class {
            "ValueError" => ModelError::value_error(message),
            "JSONDecodeError" => ModelError::json_decode_error(message),
            "UnicodeDecodeError" => ModelError::unicode_decode_error(message),
            "KeyboardInterrupt" => ModelError::cancelled(),
            other => ModelError::exception(other, message),
        }
    }
}

fn assistant_from_message_json(raw: &Value) -> AssistantMessage {
    // `message` is the assembled message object: content / reasoning_content / tool_calls.
    let content = raw
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let reasoning_content = raw
        .get("reasoning_content")
        .and_then(Value::as_str)
        .map(str::to_string);
    let tool_calls = raw
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let function = item.get("function")?;
                    Some(ToolCall::new(
                        item.get("id").and_then(Value::as_str).unwrap_or(""),
                        function.get("name").and_then(Value::as_str).unwrap_or(""),
                        function
                            .get("arguments")
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    AssistantMessage {
        content: serde_json::Value::String(content),
        reasoning_content: reasoning_content.map(serde_json::Value::String),
        tool_calls,
        usage: None,
        model: None,
    }
}

impl ModelClient for ScriptedModelClient {
    fn create<'a>(
        &'a self,
        request: &'a ChatRequest,
    ) -> BoxFuture<'a, Result<ChatResponse, ModelError>> {
        Box::pin(async move {
            self.requests
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(request.clone());
            match self.next_response(false)? {
                ScriptedResponse::Message(raw) => Ok(ChatResponse::new(raw)),
                ScriptedResponse::Error { class, message } => {
                    Err(Self::model_error(&class, &message))
                }
                ScriptedResponse::Cancelled => Err(ModelError::cancelled()),
                ScriptedResponse::Stream { .. } => Err(ModelError::exception(
                    "TypeError",
                    "stream script used for a non-streaming request",
                )),
            }
        })
    }

    fn streamed_message<'a>(
        &'a self,
        request: &'a StreamRequest,
        events: &'a dyn EventSink,
        _cancel: &'a CancelToken,
    ) -> BoxFuture<'a, Result<AssistantMessage, ModelError>> {
        Box::pin(async move {
            self.stream_requests
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(request.clone());
            match self.next_response(true)? {
                ScriptedResponse::Stream {
                    events: scripted,
                    message,
                } => {
                    for (kind, value) in scripted {
                        match kind.as_str() {
                            "stream" => {
                                let content = value
                                    .get("content")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string();
                                let reasoning = value
                                    .get("reasoning")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string();
                                let pending_tools = value
                                    .get("pending_tools")
                                    .and_then(Value::as_array)
                                    .map(|items| {
                                        items
                                            .iter()
                                            .filter_map(Value::as_str)
                                            .map(str::to_string)
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                events.emit(qagent_llm::ModelEvent::Stream {
                                    content,
                                    reasoning,
                                    pending_tools,
                                    is_final: false,
                                });
                            }
                            "tokens" => {
                                events.emit(qagent_llm::ModelEvent::Tokens { usage: value })
                            }
                            _ => {}
                        }
                    }
                    Ok(assistant_from_message_json(&message))
                }
                ScriptedResponse::Message(raw) => Ok(assistant_from_message_json(&raw)),
                ScriptedResponse::Error { class, message } => {
                    Err(Self::model_error(&class, &message))
                }
                ScriptedResponse::Cancelled => Err(ModelError::cancelled()),
            }
        })
    }

    fn close<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

/// In-memory deterministic store mirroring the `FakeStore`/`Store` surface needed by the
/// loop (`test_agent.FakeStore` ids: `test-run`, `memory-N`).
pub struct MemoryStore {
    pub home: Option<PathBuf>,
    pub finished: Option<Value>,
    pub finished_status: Option<String>,
    pub create_calls: Vec<(String, String)>,
    pub finish_calls: Vec<(String, Value, String)>,
    tool_events: Vec<Value>,
    memories: Vec<Value>,
    runs: HashMap<String, Value>,
    run_order: Vec<String>,
    snapshots: BTreeMap<String, Value>,
    experiments: Vec<Value>,
    run_id: String,
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryStore {
    pub fn new() -> Self {
        Self {
            home: None,
            finished: None,
            finished_status: None,
            create_calls: Vec::new(),
            finish_calls: Vec::new(),
            tool_events: Vec::new(),
            memories: Vec::new(),
            runs: HashMap::new(),
            run_order: Vec::new(),
            snapshots: BTreeMap::new(),
            experiments: Vec::new(),
            run_id: "test-run".to_string(),
        }
    }

    pub fn with_home(mut self, home: impl Into<PathBuf>) -> Self {
        self.home = Some(home.into());
        self
    }

    pub fn with_run_id(mut self, run_id: impl Into<String>) -> Self {
        self.run_id = run_id.into();
        self
    }

    /// Preload a run as if a previous `run_research` had persisted it.
    pub fn with_run(mut self, id: &str, question: &str, status: &str, result: Value) -> Self {
        let mut run = Map::new();
        run.insert("id".to_string(), Value::String(id.to_string()));
        run.insert("question".to_string(), Value::String(question.to_string()));
        run.insert("kind".to_string(), Value::String("research".to_string()));
        run.insert("status".to_string(), Value::String(status.to_string()));
        run.insert("result".to_string(), result);
        run.insert("events".to_string(), Value::Array(Vec::new()));
        self.runs.insert(id.to_string(), Value::Object(run));
        if !self.run_order.iter().any(|known| known == id) {
            self.run_order.push(id.to_string());
        }
        self
    }

    /// Preload a memory row (`status`: approved/pending/rejected).
    pub fn with_memory(
        mut self,
        id: &str,
        text: &str,
        category: &str,
        status: &str,
        updated_at: Option<&str>,
    ) -> Self {
        let mut memory = Map::new();
        memory.insert("id".to_string(), Value::String(id.to_string()));
        memory.insert("text".to_string(), Value::String(text.to_string()));
        memory.insert("source".to_string(), Value::String("user".to_string()));
        memory.insert("category".to_string(), Value::String(category.to_string()));
        memory.insert("pending".to_string(), Value::Bool(status == "pending"));
        memory.insert("status".to_string(), Value::String(status.to_string()));
        if let Some(stamp) = updated_at {
            memory.insert("updated_at".to_string(), Value::String(stamp.to_string()));
            memory.insert("created_at".to_string(), Value::String(stamp.to_string()));
        }
        self.memories.push(Value::Object(memory));
        self
    }

    pub fn add_memory(&mut self, text: &str, source: &str, pending: bool, category: &str) {
        let id = format!("memory-{}", self.memories.len() + 1);
        let mut memory = Map::new();
        memory.insert("id".to_string(), Value::String(id));
        memory.insert("text".to_string(), Value::String(text.to_string()));
        memory.insert("source".to_string(), Value::String(source.to_string()));
        memory.insert("category".to_string(), Value::String(category.to_string()));
        memory.insert("pending".to_string(), Value::Bool(pending));
        memory.insert(
            "status".to_string(),
            Value::String(if pending { "pending" } else { "approved" }.to_string()),
        );
        self.memories.push(Value::Object(memory));
    }

    pub fn memories(&self) -> Vec<Value> {
        self.memories.clone()
    }

    /// Recorded store events as `{kind, payload}` objects (Python `store.events` tuple
    /// `(run_id, kind, payload)` with the run id implicit).
    pub fn events(&self) -> Vec<Value> {
        self.tool_events.clone()
    }

    pub fn snapshot(&self, id: &str) -> Option<&Value> {
        self.snapshots.get(id)
    }

    /// Snapshots in sorted-id order (deterministic observation).
    pub fn snapshots(&self) -> Vec<(String, Value)> {
        self.snapshots
            .iter()
            .map(|(id, payload)| (id.clone(), payload.clone()))
            .collect()
    }

    pub fn experiments(&self) -> &[Value] {
        &self.experiments
    }
}

impl AgentStore for MemoryStore {
    fn create_run(&mut self, question: &str, kind: &str) -> Result<String, AgentError> {
        self.create_calls
            .push((question.to_string(), kind.to_string()));
        let mut run_id = self.run_id.clone();
        if self.runs.contains_key(&run_id) {
            run_id.push_str("-2");
        }
        let mut run = Map::new();
        run.insert("id".to_string(), Value::String(run_id.clone()));
        run.insert("question".to_string(), Value::String(question.to_string()));
        run.insert("kind".to_string(), Value::String(kind.to_string()));
        run.insert("status".to_string(), Value::String("running".to_string()));
        run.insert("result".to_string(), Value::Null);
        run.insert("events".to_string(), Value::Array(Vec::new()));
        self.runs.insert(run_id.clone(), Value::Object(run));
        self.run_order.push(run_id.clone());
        Ok(run_id)
    }

    fn event(&mut self, run_id: &str, kind: &str, payload: &Value) -> Result<(), AgentError> {
        let mut record = Map::new();
        record.insert("kind".to_string(), Value::String(kind.to_string()));
        record.insert("payload".to_string(), payload.clone());
        let record = Value::Object(record);
        self.tool_events.push(record.clone());
        if let Some(Value::Object(run)) = self.runs.get_mut(run_id) {
            if let Some(Value::Array(events)) = run.get_mut("events") {
                events.push(record);
            }
        }
        Ok(())
    }

    fn finish_run(&mut self, run_id: &str, result: &Value, status: &str) -> Result<(), AgentError> {
        self.finish_calls
            .push((run_id.to_string(), result.clone(), status.to_string()));
        self.finished = Some(result.clone());
        self.finished_status = Some(status.to_string());
        if let Some(Value::Object(run)) = self.runs.get_mut(run_id) {
            run.insert("result".to_string(), result.clone());
            run.insert("status".to_string(), Value::String(status.to_string()));
            if run.get("question").is_none() {
                run.insert("question".to_string(), Value::String(String::new()));
            }
        } else {
            let mut run = Map::new();
            run.insert("id".to_string(), Value::String(run_id.to_string()));
            run.insert("question".to_string(), Value::String(String::new()));
            run.insert("kind".to_string(), Value::String("research".to_string()));
            run.insert("status".to_string(), Value::String(status.to_string()));
            run.insert("result".to_string(), result.clone());
            run.insert("events".to_string(), Value::Array(Vec::new()));
            self.runs.insert(run_id.to_string(), Value::Object(run));
        }
        Ok(())
    }

    fn get_run(&mut self, run_id: &Value) -> Result<Value, AgentError> {
        let Some(id) = run_id.as_str() else {
            // Python's SQLite lookup with a non-string cursor simply misses.
            return Err(AgentError::value("运行不存在"));
        };
        self.runs
            .get(id)
            .cloned()
            .ok_or_else(|| AgentError::value("运行不存在"))
    }

    fn list_runs(&mut self) -> Result<Value, AgentError> {
        let rows: Vec<Value> = self
            .run_order
            .iter()
            .filter_map(|id| {
                self.runs.get(id).map(|run| {
                    let mut row = Map::new();
                    for key in ["id", "question", "kind", "status"] {
                        row.insert(
                            key.to_string(),
                            run.get(key).cloned().unwrap_or(Value::Null),
                        );
                    }
                    Value::Object(row)
                })
            })
            .collect();
        Ok(Value::Array(rows))
    }

    fn memory_list(&mut self, status: &str) -> Result<Value, AgentError> {
        if !matches!(status, "approved" | "pending" | "rejected") {
            return Err(AgentError::value("无效记忆状态"));
        }
        let rows = self
            .memories
            .iter()
            .filter(|memory| memory.get("status").and_then(Value::as_str) == Some(status))
            .cloned()
            .collect();
        Ok(Value::Array(rows))
    }

    fn memory_add(
        &mut self,
        text: &Value,
        source: &str,
        pending: bool,
        category: &str,
    ) -> Result<Value, AgentError> {
        let id = format!("memory-{}", self.memories.len() + 1);
        let mut memory = Map::new();
        memory.insert("id".to_string(), Value::String(id));
        memory.insert("text".to_string(), text.clone());
        memory.insert("source".to_string(), Value::String(source.to_string()));
        memory.insert("category".to_string(), Value::String(category.to_string()));
        memory.insert("pending".to_string(), Value::Bool(pending));
        memory.insert(
            "status".to_string(),
            Value::String(if pending { "pending" } else { "approved" }.to_string()),
        );
        let memory = Value::Object(memory);
        self.memories.push(memory.clone());
        Ok(memory)
    }

    fn save_snapshot(&mut self, payload: &Value) -> Result<String, AgentError> {
        let canonical = qagent_llm::pyjson::canonical(payload);
        let id = qagent_planning::out::sha256_hex(canonical.as_bytes());
        self.snapshots.insert(id.clone(), payload.clone());
        Ok(id)
    }

    fn record_experiment(
        &mut self,
        run_id: &str,
        params: &Value,
        snapshot_id: Option<&str>,
        result: &Value,
    ) -> Result<Value, AgentError> {
        let mut stored = match result.as_object() {
            Some(map) => map.clone(),
            None => {
                return Err(AgentError::exception(
                    "AttributeError",
                    "'NoneType' object has no attribute 'get'",
                ))
            }
        };
        stored.insert("holdout_previously_viewed".to_string(), Value::Bool(false));
        let stored = Value::Object(stored);
        let mut row = Map::new();
        row.insert(
            "id".to_string(),
            Value::String(format!("experiment-{}", self.experiments.len() + 1)),
        );
        row.insert("run_id".to_string(), Value::String(run_id.to_string()));
        row.insert("params".to_string(), params.clone());
        row.insert(
            "snapshot_id".to_string(),
            snapshot_id
                .map(|id| Value::String(id.to_string()))
                .unwrap_or(Value::Null),
        );
        row.insert("result".to_string(), stored.clone());
        row.insert(
            "status".to_string(),
            result
                .get("status")
                .cloned()
                .unwrap_or_else(|| Value::String("completed".to_string())),
        );
        let row = Value::Object(row);
        self.experiments.push(row.clone());
        Ok(row)
    }

    fn home(&self) -> Option<&Path> {
        self.home.as_deref()
    }
}
