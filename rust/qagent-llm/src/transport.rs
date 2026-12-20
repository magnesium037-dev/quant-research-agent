//! Injectable HTTP transport: a production `reqwest` (rustls) implementation that never
//! retries and never follows redirects, plus a scripted offline transport for tests and the
//! differential driver.
//!
//! One `post`/`post_stream` call sends exactly one HTTP request. Errors are classified as
//! timeout, connection, or protocol/read; the client maps them to the Python-visible
//! exception classes (`APITimeoutError`/`APIConnectionError` for the initial request,
//! `ReadTimeout`/`RemoteProtocolError` while iterating a stream).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;

use crate::error::ModelError;
use crate::runtime::BoxFuture;

/// Transport failure kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportErrorKind {
    Timeout,
    Connection,
    Protocol,
}

/// Transport failure; carries no URL, headers, or provider body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportError {
    pub kind: TransportErrorKind,
}

impl TransportError {
    pub fn timeout() -> Self {
        Self {
            kind: TransportErrorKind::Timeout,
        }
    }

    pub fn connection() -> Self {
        Self {
            kind: TransportErrorKind::Connection,
        }
    }

    pub fn protocol() -> Self {
        Self {
            kind: TransportErrorKind::Protocol,
        }
    }
}

/// One outbound POST. Headers are in insertion order and include `Authorization`; the
/// transport never logs or surfaces them in errors.
pub struct HttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpRequest")
            .field("url", &self.url)
            .field(
                "header_names",
                &self
                    .headers
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>(),
            )
            .field("body_len", &self.body.len())
            .finish()
    }
}

impl Clone for HttpRequest {
    fn clone(&self) -> Self {
        Self {
            url: self.url.clone(),
            headers: self.headers.clone(),
            body: self.body.clone(),
        }
    }
}

/// Complete non-streaming response.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Incremental response body (or scripted stream).
pub trait ByteStream: Send {
    fn next_chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>>;
    /// Explicitly close/release the underlying response. Called on every exit path.
    fn close(&mut self);
}

/// Response head + byte stream returned by `post_stream`.
pub struct OpenStream {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub stream: Box<dyn ByteStream>,
}

/// Injectable transport. No automatic retries happen anywhere in this crate.
pub trait HttpTransport: Send + Sync {
    fn post(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>>;
    fn post_stream(
        &self,
        request: HttpRequest,
    ) -> BoxFuture<'_, Result<OpenStream, TransportError>>;
}

/// Connection and timeout policy for [`ReqwestTransport`].
#[derive(Debug, Clone)]
pub struct TransportOptions {
    /// `httpx.Timeout(45.0)` connect component.
    pub connect_timeout: Duration,
    /// `httpx.Timeout(45.0)` read-idle component (resets on each successful read).
    pub read_timeout: Duration,
    /// Optional whole-request deadline. `None` keeps httpx's no-total-deadline semantics.
    pub total_timeout: Option<Duration>,
    /// Respect environment/system proxies (Python httpx `trust_env=True`). Disabled in
    /// loopback tests so no ambient proxy is consulted.
    pub use_proxy: bool,
    /// Upper bound for an HTTP error body read while streaming.
    pub max_error_body_bytes: usize,
}

impl Default for TransportOptions {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(45),
            read_timeout: Duration::from_secs(45),
            total_timeout: None,
            use_proxy: true,
            max_error_body_bytes: 4 * 1024 * 1024,
        }
    }
}

/// Production transport built on `reqwest` with rustls. Redirects are never followed and
/// no retry policy is configured.
pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    pub fn new(options: TransportOptions) -> Result<Self, ModelError> {
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(options.connect_timeout)
            .read_timeout(options.read_timeout);
        if let Some(total) = options.total_timeout {
            builder = builder.timeout(total);
        }
        if !options.use_proxy {
            builder = builder.no_proxy();
        }
        let client = builder.build().map_err(|_| ModelError::api_connection())?;
        Ok(Self { client })
    }

    fn build_request(&self, request: &HttpRequest) -> reqwest::RequestBuilder {
        let mut builder = self.client.post(&request.url);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        builder.body(request.body.clone())
    }
}

impl HttpTransport for ReqwestTransport {
    fn post(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        Box::pin(async move {
            let response = self
                .build_request(&request)
                .send()
                .await
                .map_err(|error| map_unary_reqwest(&error))?;
            let status = response.status().as_u16();
            let headers = collect_headers(response.headers());
            let body = match read_response_bytes(response, status).await {
                Ok(body) => body,
                Err(error) => return Err(error),
            };
            Ok(HttpResponse {
                status,
                headers,
                body,
            })
        })
    }

    fn post_stream(
        &self,
        request: HttpRequest,
    ) -> BoxFuture<'_, Result<OpenStream, TransportError>> {
        Box::pin(async move {
            let response = self
                .build_request(&request)
                .send()
                .await
                .map_err(|error| map_unary_reqwest(&error))?;
            let status = response.status().as_u16();
            let headers = collect_headers(response.headers());
            Ok(OpenStream {
                status,
                headers,
                stream: Box::new(ReqwestByteStream {
                    response: Some(response),
                }),
            })
        })
    }
}

fn map_unary_reqwest(error: &reqwest::Error) -> TransportError {
    if error.is_timeout() {
        TransportError::timeout()
    } else {
        // Python wraps every non-timeout httpx transport error as APIConnectionError.
        TransportError::connection()
    }
}

fn collect_headers(headers: &reqwest::header::HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_ascii_lowercase(),
                value.to_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

async fn read_response_bytes(
    response: reqwest::Response,
    status: u16,
) -> Result<Vec<u8>, TransportError> {
    if (200..300).contains(&status) {
        let bytes = response
            .bytes()
            .await
            .map_err(|error| map_unary_reqwest(&error))?;
        Ok(bytes.to_vec())
    } else {
        // Error bodies are only used for diagnostics; cap them at 4 MiB (no provider body is
        // ever surfaced to the caller visibly).
        let bytes = response
            .bytes()
            .await
            .map_err(|error| map_unary_reqwest(&error))?;
        const CAP: usize = 4 * 1024 * 1024;
        let end = bytes.len().min(CAP);
        Ok(bytes[..end].to_vec())
    }
}

struct ReqwestByteStream {
    response: Option<reqwest::Response>,
}

impl ByteStream for ReqwestByteStream {
    fn next_chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
        Box::pin(async move {
            let Some(response) = self.response.as_mut() else {
                return Ok(None);
            };
            match response.chunk().await {
                Ok(chunk) => Ok(chunk),
                Err(error) => {
                    if error.is_timeout() {
                        Err(TransportError::timeout())
                    } else {
                        Err(TransportError::protocol())
                    }
                }
            }
        })
    }

    fn close(&mut self) {
        self.response = None;
    }
}

/// One scripted HTTP response for offline tests and the differential driver.
#[derive(Debug, Clone)]
pub enum ScriptedPart {
    Data(Vec<u8>),
    Error(TransportErrorKind),
}

/// Scripted reply: status/headers plus body parts. For `post`, data parts are concatenated;
/// for `post_stream`, they are yielded as chunks (an `Error` part fails at that point).
#[derive(Debug, Clone, Default)]
pub struct ScriptedReply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub parts: Vec<ScriptedPart>,
}

impl ScriptedReply {
    pub fn ok_json(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            headers: vec![("content-type".to_string(), "application/json".to_string())],
            parts: vec![ScriptedPart::Data(body.into())],
        }
    }

    pub fn status(status: u16, headers: Vec<(String, String)>, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers,
            parts: vec![ScriptedPart::Data(body.into())],
        }
    }

    pub fn sse(status: u16, chunks: Vec<Vec<u8>>) -> Self {
        Self {
            status,
            headers: vec![("content-type".to_string(), "text/event-stream".to_string())],
            parts: chunks.into_iter().map(ScriptedPart::Data).collect(),
        }
    }

    pub fn with_headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.headers = headers;
        self
    }

    pub fn with_parts(mut self, parts: Vec<ScriptedPart>) -> Self {
        self.parts = parts;
        self
    }
}

/// Offline transport: pops one scripted reply per request, records every request, and
/// counts explicit stream closes.
#[derive(Default)]
pub struct ScriptedTransport {
    replies: Mutex<VecDeque<ScriptedReply>>,
    requests: Mutex<Vec<HttpRequest>>,
    closed_streams: Arc<AtomicUsize>,
}

impl ScriptedTransport {
    pub fn new(replies: impl IntoIterator<Item = ScriptedReply>) -> Self {
        Self {
            replies: Mutex::new(replies.into_iter().collect()),
            requests: Mutex::new(Vec::new()),
            closed_streams: Arc::new(AtomicUsize::new(0)),
        }
    }

    pub fn requests(&self) -> Vec<HttpRequest> {
        self.requests
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    pub fn closed_streams(&self) -> usize {
        self.closed_streams.load(Ordering::SeqCst)
    }

    fn record(&self, request: &HttpRequest) {
        self.requests
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(request.clone());
    }

    fn pop(&self) -> Result<ScriptedReply, TransportError> {
        self.replies
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .pop_front()
            .ok_or_else(TransportError::connection)
    }
}

impl HttpTransport for ScriptedTransport {
    fn post(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        Box::pin(async move {
            self.record(&request);
            let reply = self.pop()?;
            let mut body = Vec::new();
            for part in reply.parts {
                match part {
                    ScriptedPart::Data(data) => body.extend_from_slice(&data),
                    ScriptedPart::Error(kind) => {
                        return Err(TransportError { kind });
                    }
                }
            }
            Ok(HttpResponse {
                status: reply.status,
                headers: reply.headers,
                body,
            })
        })
    }

    fn post_stream(
        &self,
        request: HttpRequest,
    ) -> BoxFuture<'_, Result<OpenStream, TransportError>> {
        Box::pin(async move {
            self.record(&request);
            let reply = self.pop()?;
            let parts: VecDeque<ScriptedPart> = reply.parts.into_iter().collect();
            Ok(OpenStream {
                status: reply.status,
                headers: reply.headers,
                stream: Box::new(ScriptedByteStream {
                    parts: Mutex::new(parts),
                    closed: self.closed_streams.clone(),
                }),
            })
        })
    }
}

struct ScriptedByteStream {
    parts: Mutex<VecDeque<ScriptedPart>>,
    closed: Arc<AtomicUsize>,
}

impl ByteStream for ScriptedByteStream {
    fn next_chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
        Box::pin(async move {
            let next = self
                .parts
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .pop_front();
            match next {
                None => Ok(None),
                Some(ScriptedPart::Data(data)) => Ok(Some(Bytes::from(data))),
                Some(ScriptedPart::Error(kind)) => Err(TransportError { kind }),
            }
        })
    }

    fn close(&mut self) {
        self.closed.fetch_add(1, Ordering::SeqCst);
        self.parts
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clear();
    }
}
