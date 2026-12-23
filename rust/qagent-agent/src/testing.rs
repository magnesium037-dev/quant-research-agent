//! Offline test doubles used by the crate tests and the JSON differential driver.
//!
//! These mirror the original tests' `FakeClient`, `FakeStore` and `patch("qagent.data.*")`
//! doubles; production wiring uses `qagent_llm::OpenAiClient`, `store::Store` and the
//! `qagent-data` client instead.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Map, Value};

use qagent_llm::{
    AssistantMessage, BoxFuture, CancelToken, ChatRequest, ChatResponse, Chunk, EventSink,
    FixedClock, ModelClient, ModelError, Redactor, StreamAssembler, StreamRequest, ToolCall,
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
    /// Streaming script.
    ///
    /// * `chunks: Some(..)` — replay the raw OpenAI chunks through
    ///   [`qagent_llm::StreamAssembler`], the same assembly/validation state machine as
    ///   `agent.streamed_message` (content/reasoning/tool deltas, budgets, finish check,
    ///   tool ID/name check, throttled preview and `tokens` events). `events` is ignored and
    ///   `message`, when present, is only compared against the assembled result: `chunks`
    ///   wins and a mismatch is reported on stderr.
    /// * `chunks: None` — legacy pre-baked script: emit `events` to the sink unchanged, then
    ///   return `message`.
    Stream {
        events: Vec<(String, Value)>,
        message: Value,
        chunks: Option<Vec<Value>>,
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

/// Canonical `{content, reasoning_content, tool_calls}` view of a fixture `stream.message`
/// (the three fields the agent loop consumes). Empty reasoning is `null`, matching
/// `streamed_message`'s `reasoning_content=reasoning or None`.
fn message_semantics(message: &Value) -> Value {
    let content = match message.get("content") {
        None | Some(Value::Null) => Value::String(String::new()),
        Some(other) => other.clone(),
    };
    let reasoning = match message.get("reasoning_content") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(text)) if text.is_empty() => Value::Null,
        Some(other) => other.clone(),
    };
    let tool_calls = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let function = item.get("function");
                    serde_json::json!({
                        "id": item.get("id").and_then(Value::as_str).unwrap_or(""),
                        "name": function
                            .and_then(|value| value.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                        "arguments": function
                            .and_then(|value| value.get("arguments"))
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    serde_json::json!({
        "content": content,
        "reasoning_content": reasoning,
        "tool_calls": tool_calls,
    })
}

/// Canonical view of a chunk-assembled message, comparable with [`message_semantics`].
fn assembled_semantics(message: &AssistantMessage) -> Value {
    let field = |value: &Option<Value>| -> String {
        value
            .as_ref()
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let reasoning = match message.reasoning_content.as_ref().and_then(Value::as_str) {
        Some(text) if !text.is_empty() => Value::String(text.to_string()),
        _ => Value::Null,
    };
    let tool_calls: Vec<Value> = message
        .tool_calls
        .iter()
        .map(|call| {
            serde_json::json!({
                "id": field(&call.id),
                "name": field(&call.name),
                "arguments": field(&call.arguments),
            })
        })
        .collect();
    serde_json::json!({
        "content": message.content,
        "reasoning_content": reasoning,
        "tool_calls": tool_calls,
    })
}

/// `Some(detail)` when the chunks-assembled message differs from the fixture's pre-baked
/// `message`; `chunks` stays authoritative and the caller reports `detail`.
fn message_mismatch(assembled: &AssistantMessage, message: &Value) -> Option<String> {
    let left = assembled_semantics(assembled);
    let right = message_semantics(message);
    if left == right {
        return None;
    }
    let render = |value: &Value| {
        qagent_llm::pyjson::dumps(value, &qagent_llm::DumpOptions::compact()).unwrap_or_default()
    };
    Some(format!(
        "chunks={} message={}",
        render(&left),
        render(&right)
    ))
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
        cancel: &'a CancelToken,
    ) -> BoxFuture<'a, Result<AssistantMessage, ModelError>> {
        Box::pin(async move {
            self.stream_requests
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(request.clone());
            match self.next_response(true)? {
                ScriptedResponse::Stream {
                    message,
                    chunks: Some(chunks),
                    ..
                } => {
                    // `record_original.py`'s FakeStream replays `stream.chunks` through
                    // `agent.streamed_message`; reuse the ported state machine so assembly,
                    // budget order, finish/tool-ID validation and events match.
                    let redactor = Redactor::from_env();
                    // A fixed 50 ms preview clock makes throttling deterministic: the first
                    // chunk emits one preview and `finish` always emits the final state, which
                    // is what Python's FakeStream replay produces for fast chunks.
                    let mut assembler = StreamAssembler::new(std::sync::Arc::new(FixedClock(
                        Duration::from_millis(50),
                    )));
                    for raw in &chunks {
                        // Python checks `cancelled()` at the top of every chunk iteration.
                        if cancel.is_cancelled() {
                            return Err(ModelError::cancelled());
                        }
                        let chunk = Chunk::from_value(raw)?;
                        assembler.apply_chunk(chunk, events, &redactor)?;
                    }
                    let assembled = assembler.finish(events, &redactor, cancel)?;
                    if message.is_object() {
                        if let Some(detail) = message_mismatch(&assembled, &message) {
                            eprintln!(
                                "qagent: fixture stream.chunks 与 stream.message 不一致，以 chunks 为准: {detail}"
                            );
                        }
                    }
                    Ok(assembled)
                }
                ScriptedResponse::Stream {
                    events: scripted,
                    message,
                    chunks: None,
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

#[cfg(test)]
mod tests {
    use super::*;
    use qagent_llm::{streamed_request, ModelEvent, StreamRequest};

    #[derive(Default)]
    struct Recorder {
        events: Mutex<Vec<ModelEvent>>,
    }

    impl EventSink for Recorder {
        fn emit(&self, event: ModelEvent) {
            self.events
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(event);
        }
    }

    impl Recorder {
        fn take(&self) -> Vec<ModelEvent> {
            std::mem::take(
                &mut *self
                    .events
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner()),
            )
        }
    }

    fn run_stream(
        response: ScriptedResponse,
        cancel: CancelToken,
    ) -> (Result<AssistantMessage, ModelError>, Vec<ModelEvent>) {
        let recorder = Recorder::default();
        let client = ScriptedModelClient::new(vec![response]);
        let request: StreamRequest = streamed_request("fake", vec![], vec![]);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("current-thread runtime");
        let outcome = runtime.block_on(client.streamed_message(&request, &recorder, &cancel));
        (outcome, recorder.take())
    }

    fn chunks_response(chunks: Vec<Value>) -> ScriptedResponse {
        ScriptedResponse::Stream {
            events: Vec::new(),
            message: Value::Null,
            chunks: Some(chunks),
        }
    }

    fn stream_value(events: &[ModelEvent], index: usize) -> Value {
        events[index].value()
    }

    #[test]
    fn chunks_assemble_like_message_and_emit_preview_final_and_tokens() {
        // Equivalent of the recorded `episode-run-stream-fixture` stream items: a tool turn
        // and a final two-chunk answer; the assembled result must equal the pre-baked message.
        let chunks = vec![
            serde_json::json!({"choices": [{"delta": {"reasoning_content": "先查工具。",
                "tool_calls": [{"index": 0, "id": "t1", "function": {"name": "get_news",
                    "arguments": "{\"key"}}]}, "finish_reason": null}]}),
            serde_json::json!({"choices": [{"delta": {"content": "答", "tool_calls": [
                {"index": 0, "function": {"arguments": "word\":\"\"}"}},
                {"index": 1, "id": "t2", "function": {"name": "get_quotes", "arguments": "{}"}}]},
                "finish_reason": "tool_calls"}]}),
        ];
        let message = serde_json::json!({
            "content": "答",
            "reasoning_content": "先查工具。",
            "tool_calls": [
                {"id": "t1", "type": "function", "function": {"name": "get_news",
                    "arguments": "{\"keyword\":\"\"}"}},
                {"id": "t2", "type": "function", "function": {"name": "get_quotes",
                    "arguments": "{}"}},
            ],
        });
        let response = ScriptedResponse::Stream {
            // Pre-baked events are ignored when chunks are present.
            events: vec![("tokens".to_string(), serde_json::json!({"stale": true}))],
            message: message.clone(),
            chunks: Some(chunks),
        };
        let (outcome, events) = run_stream(response, CancelToken::new());
        let assembled = outcome.expect("chunks assemble");
        assert_eq!(assembled.content, "答");
        assert_eq!(
            assembled.reasoning_content.as_ref().and_then(Value::as_str),
            Some("先查工具。")
        );
        assert_eq!(
            assembled
                .tool_calls
                .iter()
                .map(|call| (
                    call.id.as_ref().and_then(Value::as_str),
                    call.name.as_ref().and_then(Value::as_str),
                    call.arguments.as_ref().and_then(Value::as_str),
                ))
                .collect::<Vec<_>>(),
            vec![
                (Some("t1"), Some("get_news"), Some("{\"keyword\":\"\"}")),
                (Some("t2"), Some("get_quotes"), Some("{}")),
            ]
        );
        assert!(message_mismatch(&assembled, &message).is_none());

        // One throttled preview after the first chunk, the final preview, then `tokens`.
        assert_eq!(events.len(), 3);
        assert_eq!(
            stream_value(&events, 0),
            serde_json::json!({"content": "", "reasoning": "先查工具。",
                "pending_tools": ["get_news"]})
        );
        assert!(matches!(
            events[0],
            ModelEvent::Stream {
                is_final: false,
                ..
            }
        ));
        assert_eq!(
            stream_value(&events, 1),
            serde_json::json!({"content": "答", "reasoning": "先查工具。",
                "pending_tools": ["get_news", "get_quotes"]})
        );
        assert!(matches!(
            events[1],
            ModelEvent::Stream { is_final: true, .. }
        ));
        assert_eq!(events[2].kind(), "tokens");
        assert_eq!(stream_value(&events, 2), serde_json::json!({}));
    }

    #[test]
    fn chunks_win_and_mismatch_is_recorded() {
        let chunks = vec![serde_json::json!({"choices": [{
            "delta": {"content": "来自 chunks"}, "finish_reason": "stop"}]})];
        let message = serde_json::json!({"content": "来自 message"});
        let (outcome, events) = run_stream(
            ScriptedResponse::Stream {
                events: Vec::new(),
                message: message.clone(),
                chunks: Some(chunks),
            },
            CancelToken::new(),
        );
        let assembled = outcome.expect("chunks assemble");
        assert_eq!(assembled.content, "来自 chunks");
        let detail = message_mismatch(&assembled, &message).expect("mismatch is recorded");
        assert!(detail.contains("来自 chunks"), "{detail}");
        assert!(detail.contains("来自 message"), "{detail}");
        // The final preview uses the chunk-assembled content, not the stale message.
        assert_eq!(
            events
                .iter()
                .filter_map(|event| match event {
                    ModelEvent::Stream {
                        content, is_final, ..
                    } if *is_final => Some(content.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            vec!["来自 chunks"]
        );
        // Empty reasoning in the pre-baked message normalizes like `reasoning or None`.
        let assembled = AssistantMessage {
            content: serde_json::json!("x"),
            reasoning_content: None,
            tool_calls: Vec::new(),
            usage: None,
            model: None,
        };
        assert!(message_mismatch(
            &assembled,
            &serde_json::json!({"content": "x", "reasoning_content": ""})
        )
        .is_none());
    }

    #[test]
    fn chunk_stream_truncation_fails_before_final_events() {
        let cases: Vec<(&str, Vec<Value>)> = vec![
            (
                "missing finish_reason",
                vec![serde_json::json!({"choices": [{"delta": {"content": "草稿"}}]})],
            ),
            (
                "finish_reason=length",
                vec![serde_json::json!({"choices": [{
                    "delta": {"content": "草稿"}, "finish_reason": "length"}]})],
            ),
            ("empty chunks", Vec::new()),
        ];
        for (label, chunks) in cases {
            let (outcome, events) = run_stream(chunks_response(chunks), CancelToken::new());
            let error = outcome.expect_err(label);
            assert_eq!(error.class(), "ValueError", "{label}");
            assert!(error.is_value_error(), "{label}");
            assert_eq!(
                error.visible_text(),
                "模型输出未完整结束（截断或连接中断），草稿未发布",
                "{label}"
            );
            if label == "empty chunks" {
                assert!(events.is_empty(), "{label}");
            } else {
                // Only the throttled preview from the first chunk; no final preview/tokens.
                assert_eq!(events.len(), 1, "{label}");
                assert_eq!(
                    stream_value(&events, 0),
                    serde_json::json!({"content": "草稿", "reasoning": "",
                        "pending_tools": []}),
                    "{label}"
                );
            }
        }
    }

    #[test]
    fn chunk_stream_missing_tool_id_or_name_fails_after_final_events() {
        for (id, name) in [("", "episode_observe"), ("t1", "")] {
            let chunks = vec![serde_json::json!({"choices": [{"delta": {"tool_calls": [
                {"index": 0, "id": id, "function": {"name": name, "arguments": "{}"}}
            ]}, "finish_reason": "tool_calls"}]})];
            let (outcome, events) = run_stream(chunks_response(chunks), CancelToken::new());
            let error = outcome.expect_err("missing tool identity");
            assert_eq!(error.class(), "ValueError");
            assert_eq!(error.visible_text(), "模型工具调用缺少 ID 或名称");
            // Python emits the final preview and `tokens` before validating tool identity.
            assert_eq!(events.len(), 3);
            assert_eq!(
                stream_value(&events, 0),
                serde_json::json!({"content": "", "reasoning": "",
                    "pending_tools": [name]})
            );
            assert!(matches!(
                events[1],
                ModelEvent::Stream { is_final: true, .. }
            ));
            assert_eq!(events[2].kind(), "tokens");
        }
    }

    #[test]
    fn chunk_stream_tool_budget_accumulates_arguments_and_counts_tools() {
        let limit = "x".repeat(16_000);
        // Exactly 16,000 characters is allowed; the next chunk pushes it over.
        let first = serde_json::json!({"choices": [{"delta": {"tool_calls": [
            {"index": 0, "id": "t", "function": {"name": "tool", "arguments": limit}}
        ]}, "finish_reason": null}]});
        let (ok, ok_events) = run_stream(
            chunks_response(vec![
                first.clone(),
                serde_json::json!({"choices": [{
                "delta": {"tool_calls": [{"index": 0, "function": {"arguments": ""}}]},
                "finish_reason": "tool_calls"}]}),
            ]),
            CancelToken::new(),
        );
        assert!(ok.is_ok());
        assert_eq!(ok_events.len(), 3);

        let (outcome, events) = run_stream(
            chunks_response(vec![
                first,
                serde_json::json!({"choices": [{
                "delta": {"tool_calls": [{"index": 0, "function": {"arguments": "y"}}]},
                "finish_reason": "tool_calls"}]}),
            ]),
            CancelToken::new(),
        );
        let error = outcome.expect_err("arguments over budget");
        assert_eq!(error.class(), "ValueError");
        assert_eq!(error.visible_text(), "模型工具请求超过预算");
        // Budget checks run before preview output, so only the first chunk preview exists.
        assert_eq!(events.len(), 1);
        assert_eq!(
            stream_value(&events, 0),
            serde_json::json!({"content": "", "reasoning": "", "pending_tools": ["tool"]})
        );

        // 25 distinct tool indexes exceed MAX_TOOL_CALLS = 24.
        let parts: Vec<Value> = (0..25)
            .map(|index| {
                serde_json::json!({"index": index, "id": format!("t{index}"),
                    "function": {"name": "n", "arguments": "{}"}})
            })
            .collect();
        let (outcome, events) = run_stream(
            chunks_response(vec![serde_json::json!({"choices": [{
                "delta": {"tool_calls": parts}, "finish_reason": "tool_calls"}]})]),
            CancelToken::new(),
        );
        let error = outcome.expect_err("too many tools");
        assert_eq!(error.visible_text(), "模型工具请求超过预算");
        assert!(events.is_empty());
    }

    #[test]
    fn chunk_stream_context_budget_counts_content_and_reasoning_chars() {
        // 160,000 Chinese characters are 480,000 UTF-8 bytes but exactly MAX_CONTEXT code
        // points: Python's `len()` allows this, so the check must not count bytes.
        let (ok, events) = run_stream(
            chunks_response(vec![serde_json::json!({"choices": [{
                "delta": {"content": "字".repeat(160_000)}, "finish_reason": "stop"}]})]),
            CancelToken::new(),
        );
        assert!(ok.is_ok(), "160,000 chars must fit MAX_CONTEXT");
        assert_eq!(events.len(), 3);

        // 100,000 content + 60,000 reasoning = MAX_CONTEXT exactly; one more char fails.
        let first = serde_json::json!({"choices": [{"delta": {
            "content": "a".repeat(100_000), "reasoning_content": "b".repeat(60_000)},
            "finish_reason": null}]});
        let (outcome, events) = run_stream(
            chunks_response(vec![
                first,
                serde_json::json!({"choices": [{
                "delta": {"content": "c"}, "finish_reason": "stop"}]}),
            ]),
            CancelToken::new(),
        );
        let error = outcome.expect_err("context over budget");
        assert_eq!(error.class(), "ValueError");
        assert_eq!(error.visible_text(), "模型输出超过上下文预算");
        // Budget checks run before preview output; only the first chunk's preview exists.
        assert_eq!(events.len(), 1);
        assert!(matches!(
            events[0],
            ModelEvent::Stream {
                is_final: false,
                ..
            }
        ));
    }

    #[test]
    fn chunk_stream_emits_tokens_usage_from_a_chunk() {
        let chunks = vec![
            serde_json::json!({"choices": [{"delta": {"content": "答"},
                "finish_reason": "stop"}]}),
            serde_json::json!({"choices": [], "usage": {
                "prompt_tokens": 3, "completion_tokens": 2, "total_tokens": 5}}),
        ];
        let (outcome, events) = run_stream(chunks_response(chunks), CancelToken::new());
        let assembled = outcome.expect("usage chunk");
        assert_eq!(assembled.content, "答");
        let tokens = events.last().expect("tokens event");
        assert_eq!(tokens.kind(), "tokens");
        assert_eq!(tokens.value()["prompt_tokens"], 3);
        assert_eq!(tokens.value()["completion_tokens"], 2);
        assert_eq!(tokens.value()["total_tokens"], 5);
    }

    #[test]
    fn chunk_stream_checks_cancel_before_each_chunk_and_after_the_loop() {
        let token = CancelToken::new();
        token.cancel();
        let chunks = vec![serde_json::json!({"choices": [{
            "delta": {"content": "不应输出"}, "finish_reason": "stop"}]})];
        let (outcome, events) = run_stream(chunks_response(chunks), token);
        let error = outcome.expect_err("cancelled");
        assert!(error.is_cancelled());
        assert_eq!(error.class(), "KeyboardInterrupt");
        assert!(events.is_empty());
    }

    #[test]
    fn legacy_stream_without_chunks_keeps_prebaked_events_and_message() {
        let events = vec![
            (
                "stream".to_string(),
                serde_json::json!({"content": "预烘焙", "reasoning": "",
                    "pending_tools": []}),
            ),
            ("tokens".to_string(), serde_json::json!({"total_tokens": 1})),
        ];
        let (outcome, recorded) = run_stream(
            ScriptedResponse::Stream {
                events: events.clone(),
                // Pre-baked `message` is authoritative in the legacy path, even if the
                // pre-baked preview events disagree.
                message: serde_json::json!({"content": "最终"}),
                chunks: None,
            },
            CancelToken::new(),
        );
        let assembled = outcome.expect("legacy stream");
        assert_eq!(assembled.content, "最终");
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[0].value(), events[0].1);
        assert!(matches!(
            recorded[0],
            ModelEvent::Stream {
                is_final: false,
                ..
            }
        ));
        assert_eq!(recorded[1].kind(), "tokens");
        assert_eq!(recorded[1].value(), events[1].1);
    }
}
