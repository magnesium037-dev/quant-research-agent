//! OpenAI-compatible client: request creation, SSE streaming driver, cancellation, and
//! close semantics. Direct port of the transport core of `agent.py` with no SDK wrapper.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use serde_json::Value;

use crate::config::{
    resolve_client_config, ClientConfig, ConfigSource, ModelConfig, SystemConfigSource,
};
use crate::error::ModelError;
use crate::pyjson;
use crate::redact::Redactor;
use crate::runtime::{BoxFuture, CancelToken, Clock, Sleeper, SystemClock, TokioSleeper};
use crate::sse::SseDecoder;
use crate::stream::{EventSink, StreamAssembler};
use crate::transport::{
    ByteStream, HttpRequest, HttpTransport, OpenStream, ReqwestTransport, TransportError,
    TransportErrorKind, TransportOptions,
};
use crate::wire::{
    AssistantMessage, ChatRequest, ChatResponse, Chunk, StreamRequest, DEFAULT_TIMEOUT_SECS,
};

/// Client construction options. Defaults match `OpenAI(timeout=45.0, max_retries=0)`:
/// 45 s connect and 45 s read-idle timeout, no total deadline, proxy env respected, no retry.
#[derive(Clone)]
pub struct ClientOptions {
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    pub total_timeout: Option<Duration>,
    pub use_proxy: bool,
    /// Pilot-only request pacing; `None` in the core path. When set, each request starts at
    /// least this long after the previous request started (and after client construction).
    pub min_request_interval: Option<Duration>,
    pub clock: Arc<dyn Clock>,
    pub sleeper: Arc<dyn Sleeper>,
    /// Override preview/clean secrets; default uses the client's effective API key plus
    /// `FEISHU_APP_SECRET` from the environment (like `model_config`'s `setdefault`).
    pub redactor: Option<Redactor>,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(DEFAULT_TIMEOUT_SECS),
            read_timeout: Duration::from_secs(DEFAULT_TIMEOUT_SECS),
            total_timeout: None,
            use_proxy: true,
            min_request_interval: None,
            clock: Arc::new(SystemClock),
            sleeper: Arc::new(TokioSleeper),
            redactor: None,
        }
    }
}

impl fmt::Debug for ClientOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientOptions")
            .field("connect_timeout", &self.connect_timeout)
            .field("read_timeout", &self.read_timeout)
            .field("total_timeout", &self.total_timeout)
            .field("use_proxy", &self.use_proxy)
            .field("min_request_interval", &self.min_request_interval)
            .finish()
    }
}

impl ClientOptions {
    fn transport_options(&self) -> TransportOptions {
        TransportOptions {
            connect_timeout: self.connect_timeout,
            read_timeout: self.read_timeout,
            total_timeout: self.total_timeout,
            use_proxy: self.use_proxy,
            ..TransportOptions::default()
        }
    }
}

/// Trait the future agent loop depends on. `FakeClient`-style doubles implement this to
/// record requests and return scripted responses; production uses [`OpenAiClient`].
pub trait ModelClient: Send + Sync {
    fn create<'a>(
        &'a self,
        request: &'a ChatRequest,
    ) -> BoxFuture<'a, Result<ChatResponse, ModelError>>;

    fn streamed_message<'a>(
        &'a self,
        request: &'a StreamRequest,
        events: &'a dyn EventSink,
        cancel: &'a CancelToken,
    ) -> BoxFuture<'a, Result<AssistantMessage, ModelError>>;

    /// Release client resources; no-op for reqwest's pooled client (dropping it closes).
    fn close<'a>(&'a self) -> BoxFuture<'a, ()>;
}

/// Production OpenAI-compatible client.
pub struct OpenAiClient {
    config: ClientConfig,
    transport: Arc<dyn HttpTransport>,
    options: ClientOptions,
    redactor: Redactor,
    last_started: Mutex<Option<Duration>>,
}

impl OpenAiClient {
    pub fn new(
        config: ClientConfig,
        transport: Arc<dyn HttpTransport>,
        options: ClientOptions,
    ) -> Self {
        let redactor = options.redactor.clone().unwrap_or_else(|| Redactor {
            llm_api_key: config.api_key.clone(),
            feishu_app_secret: std::env::var("FEISHU_APP_SECRET").unwrap_or_default(),
        });
        let last_started = if options.min_request_interval.is_some() {
            Some(options.clock.monotonic())
        } else {
            None
        };
        Self {
            config,
            transport,
            options,
            redactor,
            last_started: Mutex::new(last_started),
        }
    }

    /// Build a client with the production reqwest/rustls transport using `options` timeouts.
    pub fn with_default_transport(
        config: ClientConfig,
        options: ClientOptions,
    ) -> Result<Self, ModelError> {
        let transport = ReqwestTransport::new(options.transport_options())?;
        Ok(Self::new(config, Arc::new(transport), options))
    }

    /// Resolve environment/config and build the production client.
    pub fn from_env() -> Result<Self, ModelError> {
        let config = resolve_client_config(&SystemConfigSource)?;
        Self::with_default_transport(config, ClientOptions::default())
    }

    pub fn config(&self) -> &ClientConfig {
        &self.config
    }

    pub fn redactor(&self) -> &Redactor {
        &self.redactor
    }

    /// Pilot pacing: wait until `min_request_interval` has elapsed since the previous
    /// request started (or client construction), then mark the new start.
    async fn pace(&self) {
        let Some(interval) = self.options.min_request_interval else {
            return;
        };
        let now = self.options.clock.monotonic();
        let last = {
            let mut guard = self
                .last_started
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            *guard.get_or_insert(now)
        };
        let elapsed = now.saturating_sub(last);
        if elapsed < interval {
            self.options.sleeper.sleep(interval - elapsed).await;
        }
        let after = self.options.clock.monotonic();
        let mut guard = self
            .last_started
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *guard = Some(after);
    }

    fn auth_headers(&self, accept: &str) -> Vec<(String, String)> {
        vec![
            (
                "Authorization".to_string(),
                format!("Bearer {}", self.config.api_key),
            ),
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Accept".to_string(), accept.to_string()),
        ]
    }

    /// Non-streaming `chat.completions.create` equivalent. Exactly one HTTP request is sent;
    /// non-2xx responses become the Python SDK's status exception class.
    pub async fn create(&self, request: &ChatRequest) -> Result<ChatResponse, ModelError> {
        let body = request.to_body()?;
        self.pace().await;
        let response = self
            .transport
            .post(HttpRequest {
                url: self.config.endpoint.clone(),
                headers: self.auth_headers("application/json"),
                body,
            })
            .await
            .map_err(map_unary_transport)?;
        if !(200..300).contains(&response.status) {
            let retry_after = header_value(&response.headers, "retry-after");
            let text = String::from_utf8_lossy(&response.body);
            return Err(ModelError::http_status(
                response.status,
                &text,
                retry_after.as_deref(),
            ));
        }
        let text = String::from_utf8_lossy(&response.body);
        let value = pyjson::loads(&text)?;
        Ok(ChatResponse::new(value))
    }

    /// Streaming `streamed_message`: one POST with `stream=true`, then SSE decoding and the
    /// exact assembly/cancel/close/budget behavior of the Python original.
    pub async fn streamed_message(
        &self,
        request: &StreamRequest,
        events: &dyn EventSink,
        cancel: &CancelToken,
    ) -> Result<AssistantMessage, ModelError> {
        let body = request.to_body()?;
        self.pace().await;
        // Like the SDK's `create(stream=True)`, cancellation is not observed until the
        // response head arrives; once streaming, it is checked per event and while waiting.
        let open = self
            .transport
            .post_stream(HttpRequest {
                url: self.config.endpoint.clone(),
                // The Python SDK sends Accept: application/json for stream=True too.
                headers: self.auth_headers("application/json"),
                body,
            })
            .await
            .map_err(map_unary_transport)?;
        let OpenStream {
            status,
            headers,
            stream,
        } = open;
        let mut guard = StreamGuard::new(stream);
        if !(200..300).contains(&status) {
            let body = read_error_body(&mut guard, self.options.max_error_body_bytes()).await?;
            guard.close();
            let retry_after = header_value(&headers, "retry-after");
            let text = String::from_utf8_lossy(&body);
            return Err(ModelError::http_status(
                status,
                &text,
                retry_after.as_deref(),
            ));
        }

        let mut decoder = SseDecoder::new();
        let mut assembler = StreamAssembler::new(self.options.clock.clone());
        let mut done = false;
        'outer: loop {
            if cancel.is_cancelled() {
                return Err(ModelError::cancelled());
            }
            let next = tokio::select! {
                result = guard.next_chunk() => result,
                _ = cancel.cancelled() => return Err(ModelError::cancelled()),
            };
            let chunk = match next {
                Ok(Some(bytes)) => bytes,
                Ok(None) => break,
                Err(error) => return Err(map_stream_transport(error)),
            };
            for event in decoder.feed(&chunk)? {
                if cancel.is_cancelled() {
                    return Err(ModelError::cancelled());
                }
                if event.data.starts_with("[DONE]") {
                    done = true;
                    break 'outer;
                }
                let value = pyjson::loads(&event.data)?;
                if let Some(object) = value.as_object() {
                    if let Some(error) = object.get("error") {
                        if pyjson::py_truthy(error) {
                            return Err(ModelError::stream_api_error(error));
                        }
                    }
                }
                let chunk = Chunk::from_value(&value)?;
                assembler.apply_chunk(chunk, events, &self.redactor)?;
            }
        }
        if !done {
            // EOF without [DONE]: flush trailing lines (UTF-8 errors surface like the SDK).
            let _ = decoder.finish()?;
        }
        guard.close();
        assembler.finish(events, &self.redactor, cancel)
    }

    pub async fn close(&self) {
        // reqwest's pooled client releases connections when dropped; streams are closed by
        // their guards. Nothing else to release.
    }
}

impl ModelClient for OpenAiClient {
    fn create<'a>(
        &'a self,
        request: &'a ChatRequest,
    ) -> BoxFuture<'a, Result<ChatResponse, ModelError>> {
        Box::pin(async move { OpenAiClient::create(self, request).await })
    }

    fn streamed_message<'a>(
        &'a self,
        request: &'a StreamRequest,
        events: &'a dyn EventSink,
        cancel: &'a CancelToken,
    ) -> BoxFuture<'a, Result<AssistantMessage, ModelError>> {
        Box::pin(async move { OpenAiClient::streamed_message(self, request, events, cancel).await })
    }

    fn close<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async move { OpenAiClient::close(self).await })
    }
}

/// Build the production client from the process environment/config (`client_from_env`).
pub fn client_from_env() -> Result<OpenAiClient, ModelError> {
    OpenAiClient::from_env()
}

/// Build a client from an already resolved config and production transport.
pub fn client_from_config(
    config: ClientConfig,
    options: ClientOptions,
) -> Result<OpenAiClient, ModelError> {
    OpenAiClient::with_default_transport(config, options)
}

/// Build a client around an injected transport (tests / custom transports).
pub fn client_with_transport(
    config: ClientConfig,
    transport: Arc<dyn HttpTransport>,
    options: ClientOptions,
) -> OpenAiClient {
    OpenAiClient::new(config, transport, options)
}

impl ClientOptions {
    fn max_error_body_bytes(&self) -> usize {
        TransportOptions::default().max_error_body_bytes
    }
}

fn header_value(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.clone())
}

fn map_unary_transport(error: TransportError) -> ModelError {
    match error.kind {
        TransportErrorKind::Timeout => ModelError::api_timeout(),
        TransportErrorKind::Connection | TransportErrorKind::Protocol => {
            ModelError::api_connection()
        }
    }
}

/// Mid-stream read errors are not wrapped by the SDK: httpx raises `ReadTimeout` /
/// `RemoteProtocolError`, which the upper layer projects as class names (not ValueError).
fn map_stream_transport(error: TransportError) -> ModelError {
    match error.kind {
        TransportErrorKind::Timeout => ModelError::exception("ReadTimeout", "timed out"),
        TransportErrorKind::Connection | TransportErrorKind::Protocol => {
            ModelError::exception("RemoteProtocolError", "peer closed connection")
        }
    }
}

async fn read_error_body(guard: &mut StreamGuard, max_bytes: usize) -> Result<Vec<u8>, ModelError> {
    let mut body = Vec::new();
    loop {
        match guard.next_chunk().await {
            Ok(Some(chunk)) => {
                let remaining = max_bytes.saturating_sub(body.len());
                let take = remaining.min(chunk.len());
                body.extend_from_slice(&chunk[..take]);
                if body.len() >= max_bytes {
                    break;
                }
            }
            Ok(None) => break,
            Err(error) => {
                return Err(match error.kind {
                    TransportErrorKind::Timeout => ModelError::api_timeout(),
                    _ => ModelError::api_connection(),
                });
            }
        }
    }
    Ok(body)
}

/// Owns the response stream and always calls `close()` on drop.
struct StreamGuard {
    stream: Option<Box<dyn ByteStream>>,
}

impl StreamGuard {
    fn new(stream: Box<dyn ByteStream>) -> Self {
        Self {
            stream: Some(stream),
        }
    }

    fn next_chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
        match self.stream.as_mut() {
            Some(stream) => stream.next_chunk(),
            None => Box::pin(async { Ok(None) }),
        }
    }

    fn close(&mut self) {
        if let Some(mut stream) = self.stream.take() {
            stream.close();
        }
    }
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        self.close();
    }
}

/// Convenience: build a `ChatRequest` for the main non-stream call
/// (`create(model=..., messages=..., tools=available_tools, max_tokens=8192)`).
pub fn main_loop_request(
    model: impl Into<String>,
    messages: Vec<Value>,
    tools: Vec<Value>,
) -> ChatRequest {
    ChatRequest::new(model, messages)
        .with_tools(tools)
        .with_max_tokens(crate::wire::STREAM_MAX_TOKENS)
}

/// Convenience: streaming request with the original defaults (`tools` always a list).
pub fn streamed_request(
    model: impl Into<String>,
    messages: Vec<Value>,
    tools: Vec<Value>,
) -> StreamRequest {
    StreamRequest::new(model, messages, Some(tools))
}

/// Expose whether a request body would include `extra_body` streaming extras (pilot).
pub fn empty_extra_body() -> serde_json::Map<String, Value> {
    serde_json::Map::new()
}

// Re-exported for tests that need a concrete ModelConfig parameter type.
#[allow(dead_code)]
fn _config_type_anchor(_config: &ModelConfig, _source: &dyn ConfigSource) {}
