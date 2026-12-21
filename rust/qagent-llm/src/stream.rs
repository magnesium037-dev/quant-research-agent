//! Streaming state machine and preview events (direct port of `agent.streamed_message`'s
//! post-SDK assembly loop).
//!
//! The SDK in the original owns SSE transport and yields typed chunks; here
//! [`crate::client::OpenAiClient::streamed_message`] owns SSE parsing and feeds decoded chunks
//! into [`StreamAssembler`]. Everything observable after a chunk is identical:
//! `content`/`reasoning_content` concatenation, tool-call buffers keyed by `index` (missing
//! index shares the `None` key), immediate budget failures, 50 ms throttled previews,
//! `finish_reason` allow-list, 24-tool/16,000-char/total-160,000-char budgets, the final
//! preview and `tokens` events, and `模型工具调用缺少 ID 或名称`.
//!
//! `content` and `reasoning_content` in the returned [`AssistantMessage`] are raw JSON
//! values: streaming always produces strings (empty reasoning → `None`), while the same type
//! carries non-stream responses with non-string `content`/`reasoning_content` values from
//! [`crate::wire::Choice::into_assistant_message`].

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value};

use crate::error::{ModelError, MAX_CONTEXT, MAX_TOOL_ARGUMENTS, MAX_TOOL_CALLS};
use crate::redact::Redactor;
use crate::runtime::{CancelToken, Clock};
use crate::wire::{AssistantMessage, Chunk, ToolCall, ToolIndex};

/// Preview emit interval (`time.monotonic() - last_update >= 0.05`).
pub const PREVIEW_INTERVAL: Duration = Duration::from_millis(50);

/// Events the model layer emits to `run_research`'s `emit(kind, value)`.
#[derive(Debug, Clone, PartialEq)]
pub enum ModelEvent {
    /// `("stream", {"content": ..., "reasoning": ..., "pending_tools": [...]})`.
    Stream {
        content: String,
        reasoning: String,
        pending_tools: Vec<String>,
        is_final: bool,
    },
    /// `("tokens", usage.model_dump(exclude_none=True))`; `{}` when no usage arrived.
    Tokens { usage: Value },
}

impl ModelEvent {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Stream { .. } => "stream",
            Self::Tokens { .. } => "tokens",
        }
    }

    /// The payload passed to `emit` (insertion order as in `agent.py`).
    pub fn value(&self) -> Value {
        match self {
            Self::Stream {
                content,
                reasoning,
                pending_tools,
                ..
            } => {
                let mut map = Map::new();
                map.insert("content".to_string(), Value::String(content.clone()));
                map.insert("reasoning".to_string(), Value::String(reasoning.clone()));
                map.insert(
                    "pending_tools".to_string(),
                    Value::Array(
                        pending_tools
                            .iter()
                            .map(|name| Value::String(name.clone()))
                            .collect(),
                    ),
                );
                Value::Object(map)
            }
            Self::Tokens { usage } => usage.clone(),
        }
    }
}

/// Receiver of model-layer events (`run_research`'s `emit` wrapper applies `clean`).
pub trait EventSink: Send + Sync {
    fn emit(&self, event: ModelEvent);
}

impl<F: Fn(ModelEvent) + Send + Sync> EventSink for F {
    fn emit(&self, event: ModelEvent) {
        self(event);
    }
}

/// Sink that drops every event.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopSink;

impl EventSink for NoopSink {
    fn emit(&self, _event: ModelEvent) {}
}

#[derive(Debug)]
struct ToolBuffer {
    index: ToolIndex,
    id: String,
    name: String,
    arguments: String,
}

impl ToolBuffer {
    fn new(index: ToolIndex) -> Self {
        Self {
            index,
            id: String::new(),
            name: String::new(),
            arguments: String::new(),
        }
    }
}

/// Incremental stream assembly state. Construct once per request; feed chunks with
/// [`StreamAssembler::apply_chunk`], then call [`StreamAssembler::finish`].
pub struct StreamAssembler {
    content: String,
    reasoning: String,
    tools: Vec<ToolBuffer>,
    finish: Option<Value>,
    usage: Option<Value>,
    model: Option<Value>,
    last_update: Duration,
    clock: Arc<dyn Clock>,
}

impl StreamAssembler {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            content: String::new(),
            reasoning: String::new(),
            tools: Vec::new(),
            finish: None,
            usage: None,
            model: None,
            last_update: Duration::ZERO,
            clock,
        }
    }

    fn pending_tools(&self) -> Vec<String> {
        self.tools.iter().map(|tool| tool.name.clone()).collect()
    }

    fn emit_preview(&self, events: &dyn EventSink, redactor: &Redactor, is_final: bool) {
        events.emit(ModelEvent::Stream {
            content: redactor.stream_preview(&self.content, is_final),
            reasoning: redactor.stream_preview(&self.reasoning, is_final),
            pending_tools: self.pending_tools(),
            is_final,
        });
    }

    /// Apply one decoded chunk in the exact order of `agent.streamed_message`:
    /// usage, choices skip, content/reasoning, tool deltas + budget, total budget, throttled
    /// preview, finish_reason.
    pub fn apply_chunk(
        &mut self,
        chunk: Chunk,
        events: &dyn EventSink,
        redactor: &Redactor,
    ) -> Result<(), ModelError> {
        if let Some(model) = chunk.model {
            self.model = Some(model);
        }
        if let Some(usage) = chunk.usage {
            self.usage = Some(usage);
        }
        let Some(choice) = chunk.choice else {
            return Ok(());
        };
        if let Some(content) = choice.delta.content {
            self.content.push_str(&content);
        }
        if let Some(reasoning) = choice.delta.reasoning_content {
            self.reasoning.push_str(&reasoning);
        }
        for part in choice.delta.tool_calls {
            let slot = match self
                .tools
                .iter()
                .position(|tool| tool.index.python_key_eq(&part.index))
            {
                Some(position) => position,
                None => {
                    self.tools.push(ToolBuffer::new(part.index));
                    self.tools.len() - 1
                }
            };
            let target = &mut self.tools[slot];
            if let Some(id) = part.id {
                target.id.push_str(&id);
            }
            if let Some(function) = part.function {
                if let Some(name) = function.name {
                    target.name.push_str(&name);
                }
                if let Some(arguments) = function.arguments {
                    target.arguments.push_str(&arguments);
                }
            }
            // Python len() counts Unicode code points, not UTF-8 bytes.
            if target.arguments.chars().count() > MAX_TOOL_ARGUMENTS
                || self.tools.len() > MAX_TOOL_CALLS
            {
                return Err(ModelError::value_error("模型工具请求超过预算"));
            }
        }
        if self.content.chars().count() + self.reasoning.chars().count() > MAX_CONTEXT {
            return Err(ModelError::value_error("模型输出超过上下文预算"));
        }
        let now = self.clock.monotonic();
        if now.saturating_sub(self.last_update) >= PREVIEW_INTERVAL {
            self.emit_preview(events, redactor, false);
            // The original calls time.monotonic() a second time to record last_update.
            self.last_update = self.clock.monotonic();
        }
        if let Some(finish) = choice.finish_reason {
            self.finish = Some(finish);
        }
        Ok(())
    }

    /// Post-loop behavior in order: cancellation check, `finish_reason` allow-list, final
    /// preview, `tokens` event, tool-call ID/name validation.
    pub fn finish(
        &mut self,
        events: &dyn EventSink,
        redactor: &Redactor,
        cancel: &CancelToken,
    ) -> Result<AssistantMessage, ModelError> {
        if cancel.is_cancelled() {
            return Err(ModelError::cancelled());
        }
        let valid_finish = matches!(
            &self.finish,
            Some(Value::String(text)) if text == "stop" || text == "tool_calls"
        );
        if !valid_finish {
            return Err(ModelError::value_error(
                "模型输出未完整结束（截断或连接中断），草稿未发布",
            ));
        }
        self.emit_preview(events, redactor, true);
        let usage = self
            .usage
            .clone()
            .unwrap_or_else(|| Value::Object(Map::new()));
        events.emit(ModelEvent::Tokens {
            usage: usage.clone(),
        });

        let mut requested = Vec::with_capacity(self.tools.len());
        for tool in &self.tools {
            if tool.id.is_empty() || tool.name.is_empty() {
                return Err(ModelError::value_error("模型工具调用缺少 ID 或名称"));
            }
            requested.push(ToolCall {
                id: Some(Value::String(tool.id.clone())),
                name: Some(Value::String(tool.name.clone())),
                arguments: Some(Value::String(tool.arguments.clone())),
                function_present: true,
            });
        }
        let reasoning_content = if self.reasoning.is_empty() {
            None
        } else {
            Some(Value::String(std::mem::take(&mut self.reasoning)))
        };
        Ok(AssistantMessage {
            content: Value::String(std::mem::take(&mut self.content)),
            reasoning_content,
            tool_calls: requested,
            usage: self.usage.clone(),
            model: self.model.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{FixedClock, SequenceClock};
    use crate::wire::Chunk;
    use serde_json::json;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Recorder {
        events: Mutex<Vec<ModelEvent>>,
    }

    impl EventSink for Recorder {
        fn emit(&self, event: ModelEvent) {
            self.events.lock().unwrap().push(event);
        }
    }

    impl Recorder {
        fn take(&self) -> Vec<ModelEvent> {
            std::mem::take(&mut *self.events.lock().unwrap())
        }
    }

    fn chunk(value: serde_json::Value) -> Chunk {
        Chunk::from_value(&value).unwrap()
    }

    #[test]
    fn previews_are_throttled_and_final_is_always_emitted() {
        let clock = Arc::new(SequenceClock::new([
            Duration::from_millis(100_000),
            Duration::from_millis(100_000),
            Duration::from_millis(100_030),
        ]));
        let mut assembler = StreamAssembler::new(clock);
        let events = Recorder::default();
        let redactor = Redactor::default();
        assembler
            .apply_chunk(
                chunk(json!({"choices": [{"index": 0, "delta": {"content": "a"}, "finish_reason": null}]})),
                &events,
                &redactor,
            )
            .unwrap();
        assembler
            .apply_chunk(
                chunk(json!({"choices": [{"index": 0, "delta": {"content": "b"}, "finish_reason": "stop"}]})),
                &events,
                &redactor,
            )
            .unwrap();
        let result = assembler
            .finish(&events, &redactor, &CancelToken::new())
            .unwrap();
        assert_eq!(result.content, "ab");
        let recorded = events.take();
        assert_eq!(recorded.len(), 3);
        assert_eq!(
            recorded[0].value(),
            json!({"content": "a", "reasoning": "", "pending_tools": []})
        );
        assert_eq!(
            recorded[1].value(),
            json!({"content": "ab", "reasoning": "", "pending_tools": []})
        );
        assert!(matches!(
            recorded[1],
            ModelEvent::Stream { is_final: true, .. }
        ));
        assert!(matches!(recorded[2], ModelEvent::Tokens { .. }));
    }

    #[test]
    fn budgets_fail_immediately_after_the_offending_delta() {
        let mut assembler = StreamAssembler::new(Arc::new(FixedClock(Duration::ZERO)));
        let events = Recorder::default();
        let redactor = Redactor::default();
        let long = "x".repeat(16_001);
        let error = assembler
            .apply_chunk(
                chunk(json!({"choices": [{"index": 0, "delta": {"tool_calls": [
                    {"index": 0, "id": "t", "function": {"name": "n", "arguments": long}}
                ]}}]})),
                &events,
                &redactor,
            )
            .unwrap_err();
        assert_eq!(error.visible_text(), "模型工具请求超过预算");

        let mut many = StreamAssembler::new(Arc::new(FixedClock(Duration::ZERO)));
        let parts: Vec<Value> = (0..25)
            .map(|index| {
                json!({"index": index, "id": format!("t{index}"), "function": {"name": "n", "arguments": "{}"}})
            })
            .collect();
        let error = many
            .apply_chunk(
                chunk(json!({"choices": [{"index": 0, "delta": {"tool_calls": parts}}]})),
                &events,
                &redactor,
            )
            .unwrap_err();
        assert_eq!(error.visible_text(), "模型工具请求超过预算");

        let mut context = StreamAssembler::new(Arc::new(FixedClock(Duration::ZERO)));
        let big = "y".repeat(160_001);
        let error = context
            .apply_chunk(
                chunk(json!({"choices": [{"index": 0, "delta": {"content": big}, "finish_reason": "stop"}]})),
                &events,
                &redactor,
            )
            .unwrap_err();
        assert_eq!(error.visible_text(), "模型输出超过上下文预算");
    }

    #[test]
    fn finish_reason_and_tool_id_errors_emit_in_python_order() {
        let events = Recorder::default();
        let redactor = Redactor::default();
        let mut truncated = StreamAssembler::new(Arc::new(FixedClock(Duration::ZERO)));
        truncated
            .apply_chunk(
                chunk(json!({"choices": [{"index": 0, "delta": {"content": "draft"}, "finish_reason": "length"}]})),
                &events,
                &redactor,
            )
            .unwrap();
        let error = truncated
            .finish(&events, &redactor, &CancelToken::new())
            .unwrap_err();
        assert_eq!(
            error.visible_text(),
            "模型输出未完整结束（截断或连接中断），草稿未发布"
        );
        assert!(events.take().is_empty());

        let mut missing_id = StreamAssembler::new(Arc::new(FixedClock(Duration::ZERO)));
        missing_id
            .apply_chunk(
                chunk(json!({"choices": [{"index": 0, "delta": {"tool_calls": [
                    {"index": 0, "id": "t1", "function": {"name": "get_news", "arguments": "{}"}},
                    {"index": 1, "id": "", "function": {"name": "", "arguments": ""}}
                ]}, "finish_reason": "tool_calls"}]})),
                &events,
                &redactor,
            )
            .unwrap();
        let error = missing_id
            .finish(&events, &redactor, &CancelToken::new())
            .unwrap_err();
        assert_eq!(error.visible_text(), "模型工具调用缺少 ID 或名称");
        // final preview and tokens were emitted before the ID validation, as in Python.
        let recorded = events.take();
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[0].kind(), "stream");
        assert_eq!(recorded[1].kind(), "tokens");
    }

    #[test]
    fn split_tool_arguments_and_reasoning_roundtrip() {
        let events = Recorder::default();
        let redactor = Redactor::default();
        let mut assembler = StreamAssembler::new(Arc::new(FixedClock(Duration::from_secs(100))));
        assembler
            .apply_chunk(
                chunk(json!({"choices": [{"index": 0, "delta": {"reasoning_content": "先查工具。"}, "finish_reason": null}]})),
                &events,
                &redactor,
            )
            .unwrap();
        assembler
            .apply_chunk(
                chunk(json!({"choices": [{"index": 0, "delta": {"tool_calls": [
                    {"index": 0, "id": "t1", "function": {"name": "get_news", "arguments": "{\"key"}}
                ]}, "finish_reason": null}]})),
                &events,
                &redactor,
            )
            .unwrap();
        assembler
            .apply_chunk(
                chunk(json!({"choices": [{"index": 0, "delta": {"tool_calls": [
                    {"index": 0, "function": {"arguments": "word\":\"\"}"}}
                ]}, "finish_reason": "tool_calls"}]})),
                &events,
                &redactor,
            )
            .unwrap();
        let result = assembler
            .finish(&events, &redactor, &CancelToken::new())
            .unwrap();
        assert_eq!(
            result.reasoning_content.as_ref().and_then(Value::as_str),
            Some("先查工具。")
        );
        assert_eq!(result.tool_calls.len(), 1);
        assert_eq!(result.tool_calls[0].name_str(), Some("get_news"));
        assert_eq!(
            result.tool_calls[0].arguments_str(),
            Some("{\"keyword\":\"\"}")
        );
        let context = result.assistant_context_message().unwrap();
        assert_eq!(context["reasoning_content"], "先查工具。");
    }

    #[test]
    fn two_tool_buffers_interleave_and_missing_index_shares_a_key() {
        let events = Recorder::default();
        let redactor = Redactor::default();
        let mut assembler = StreamAssembler::new(Arc::new(FixedClock(Duration::from_secs(100))));
        assembler
            .apply_chunk(
                chunk(json!({"choices": [{"index": 0, "delta": {"tool_calls": [
                    {"index": 1, "id": "b", "function": {"name": "second", "arguments": "{"}},
                    {"id": "a", "function": {"name": "first", "arguments": "{"}},
                    {"index": 1, "function": {"arguments": "\"x\":1}"}},
                    {"function": {"arguments": "\"y\":2}"}}
                ]}, "finish_reason": "tool_calls"}]})),
                &events,
                &redactor,
            )
            .unwrap();
        let result = assembler
            .finish(&events, &redactor, &CancelToken::new())
            .unwrap();
        // Insertion order: index 1 first, then the None index.
        assert_eq!(result.tool_calls[0].name_str(), Some("second"));
        assert_eq!(result.tool_calls[0].arguments_str(), Some("{\"x\":1}"));
        assert_eq!(result.tool_calls[1].name_str(), Some("first"));
        assert_eq!(result.tool_calls[1].arguments_str(), Some("{\"y\":2}"));
    }
}
