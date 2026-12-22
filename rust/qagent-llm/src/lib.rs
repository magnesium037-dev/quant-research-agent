//! `qagent-llm`: pure-Rust port of the model configuration, request transport, SSE stream
//! assembly, and credential redaction core of `src/qagent/agent.py` (ADR-007).
//!
//! Scope of this crate:
//! - config resolution (`model_config`, `client_from_env`-style validation) from
//!   `LLM_BASE_URL`/`LLM_MODEL`/`LLM_API_KEY`, `QAGENT_CONFIG`, or `~/.reasonix/config.json`;
//! - HTTPS / literal-loopback-HTTP base URL validation and `/chat/completions` endpoint
//!   assembly (no redirects, no embedded credentials, no query/fragment);
//! - OpenAI-compatible non-streaming and streaming calls over an injectable
//!   [`transport::HttpTransport`] (production: `reqwest` + rustls, async Tokio), with
//!   `reasoning_content` round-trip helpers, `tool_calls` fragment accumulation, budget
//!   checks, finish-reason allow-list, 45 s connect/read-idle timeout, no automatic retries,
//!   cancellation, and stream/client close;
//! - `clean`/`encoded`/`stream_preview` redaction and Python-compatible error projection
//!   (`ValueError` message or exception class name) plus a provider-body-free pilot
//!   diagnostic;
//! - `probe_tools` as a standalone capability check.
//!
//! Deliberately NOT here: the `run_research` tool loop, prompt/tool schemas (except the
//! probe tool), tool dispatch, memory compression, citations, reports, and `Store`.
//! See `PORT-NOTES.md` for the public API, coverage, known differences, and wiring notes.

// `ModelError` keeps the Python class name, visible `str(exc)`, and pilot-safe diagnostics in
// one value; boxing it would change every public signature and the error is only moved on
// failure paths. The size is bounded and contains no provider body.
#![allow(clippy::result_large_err)]

mod cert_hash;
pub mod client;
pub mod config;
pub mod endpoint;
pub mod error;
pub mod probe;
pub mod pyjson;
pub mod redact;
pub mod runtime;
pub mod sse;
pub mod stream;
pub mod transport;
pub mod wire;

pub use client::{
    client_from_config, client_from_env, client_with_transport, main_loop_request,
    streamed_request, ClientOptions, ModelClient, OpenAiClient,
};
pub use config::{
    model_config, normalize_home_path, resolve_client_config, system_home_dir, ClientConfig,
    ConfigSource, MemoryConfigSource, ModelConfig, SystemConfigSource, DEFAULT_BASE_URL,
    DEFAULT_MODEL, MODEL_ALIASES,
};
pub use endpoint::{chat_completions_endpoint, validate_base_url, PORT_MESSAGE, URL_RULE_MESSAGE};
pub use error::{
    ModelError, SafeDiagnostic, MAX_CONTEXT, MAX_TOOL_ARGUMENTS, MAX_TOOL_CALLS,
    PROBE_FAILED_MESSAGE,
};
pub use probe::probe_tools;
pub use pyjson::{
    canonical, clone_deep, decode_response_text, decode_utf8_strict, depth_within, drop_deep,
    dumps, format_python_float, format_python_str_float, integer_value, loads, loads_bytes,
    parse_python_int, py_str, py_truthy, py_type_name, python_isdigit, DumpOptions,
};
pub use redact::{clean, encoded, stream_preview, Redactor};
pub use runtime::{
    BoxFuture, CancelToken, Clock, FixedClock, ManualClock, NoopSleeper, RecordingSleeper,
    SequenceClock, Sleeper, SystemClock, TokioSleeper,
};
pub use sse::{SseDecoder, SseEvent};
pub use stream::{EventSink, ModelEvent, NoopSink, StreamAssembler, PREVIEW_INTERVAL};
pub use transport::{
    ByteStream, HttpRequest, HttpResponse, HttpTransport, OpenStream, ProxyConfig,
    ReqwestTransport, ScriptedPart, ScriptedReply, ScriptedTransport, TransportError,
    TransportErrorKind, TransportOptions,
};
pub use wire::{
    capability_probe_tool, system_message, tool_message, usage_dump, user_message,
    AssistantMessage, ChatRequest, ChatResponse, Choice, Chunk, ChunkChoice, Delta,
    ResponseMessage, StreamRequest, ToolCall, ToolCallDelta, ToolFunctionDelta, ToolIndex,
    DEFAULT_TIMEOUT_SECS, MAX_RETRIES, STREAM_MAX_TOKENS,
};
