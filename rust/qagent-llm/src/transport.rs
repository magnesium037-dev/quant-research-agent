//! Injectable HTTP transport: a production `reqwest` (rustls) implementation plus a scripted
//! offline transport for tests and the differential driver.
//!
//! Production behavior mirrors the OpenAI Python SDK / httpx / ADR-002:
//! - **TLS roots**: like `httpx.create_ssl_context`, `SSL_CERT_FILE` (when set and non-empty)
//!   replaces the built-in CA bundle with that PEM file; `SSL_CERT_DIR` (when set without
//!   `SSL_CERT_FILE`) disables built-in roots (OpenSSL hashed directories are not parsed;
//!   fail-closed); otherwise the bundled Mozilla roots are used. A missing file raises
//!   `FileNotFoundError`, an unparseable/empty file `SSLError` at transport construction
//!   (matching `client_from_env` on the Python side).
//! - **Redirects**: 301/302/303/307/308 with a `Location` header are followed manually up to
//!   `max_redirects` (20), matching httpx: 303/302 switch any non-HEAD method to GET with no
//!   body (301 switches POST to GET); 307/308 keep method/body; `Authorization` is stripped
//!   on cross-origin redirects except a direct HTTP→HTTPS upgrade of the same host and
//!   default ports; `Content-Type` is kept; loop overflow / invalid Location become
//!   `APIConnectionError` at the client layer (OpenAI wraps httpx's `TooManyRedirects` /
//!   `RemoteProtocolError`).
//! - **No retry**: one logical request chain (redirect hops only); 429/5xx are never retried.
//! - **Compression**: gzip/deflate responses are negotiated/decoded when reqwest's
//!   `gzip`/`deflate` features are enabled (see Cargo.toml), matching httpx's default
//!   `Accept-Encoding: gzip, deflate`.
//!
//! One `post`/`post_stream` call sends the request chain and returns the final response;
//! errors are classified as timeout, connection, or protocol/read.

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

/// Connection, timeout, TLS-root, redirect, and proxy policy for [`ReqwestTransport`].
#[derive(Debug, Clone)]
pub struct TransportOptions {
    /// `httpx.Timeout(45.0)` connect component.
    pub connect_timeout: Duration,
    /// `httpx.Timeout(45.0)` read-idle component (resets on each successful read).
    pub read_timeout: Duration,
    /// Optional whole-request deadline. `None` keeps httpx's no-total-deadline semantics.
    pub total_timeout: Option<Duration>,
    /// Respect environment/system proxies (Python httpx `trust_env=True`).
    pub use_proxy: bool,
    /// Upper bound for an HTTP error body read while streaming.
    pub max_error_body_bytes: usize,
    /// Explicit PEM bundle to trust (replaces built-in roots); `None` + `tls_trust_env`
    /// reads `SSL_CERT_FILE`.
    pub ssl_cert_file: Option<String>,
    /// Explicit CA directory; `None` + `tls_trust_env` reads `SSL_CERT_DIR`. Directories with
    /// OpenSSL hashes are not parsed: setting this (without a cert file) disables built-in
    /// roots (fail-closed), matching Python's rejection of unhashed directories.
    pub ssl_cert_dir: Option<String>,
    /// Read `SSL_CERT_FILE` / `SSL_CERT_DIR` from the environment like httpx `trust_env`.
    pub tls_trust_env: bool,
    /// httpx `max_redirects` (default 20).
    pub max_redirects: usize,
}

impl Default for TransportOptions {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(45),
            read_timeout: Duration::from_secs(45),
            total_timeout: None,
            use_proxy: true,
            max_error_body_bytes: 4 * 1024 * 1024,
            ssl_cert_file: None,
            ssl_cert_dir: None,
            tls_trust_env: true,
            max_redirects: 20,
        }
    }
}

fn ssl_error(message: impl Into<String>) -> ModelError {
    ModelError::exception("SSLError", message)
}

fn file_not_found(message: impl Into<String>) -> ModelError {
    ModelError::exception("FileNotFoundError", message)
}

/// Parse a PEM bundle into reqwest root certificates (all `CERTIFICATE` blocks).
fn parse_pem_bundle(pem: &str) -> Result<Vec<reqwest::Certificate>, ModelError> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut certificates = Vec::new();
    let mut rest = pem;
    while let Some(begin) = rest.find(BEGIN) {
        let after = &rest[begin..];
        let Some(end) = after.find(END) else {
            return Err(ssl_error("unable to load certificate: missing END marker"));
        };
        let block = &after[..end + END.len()];
        let certificate = reqwest::Certificate::from_pem(block.as_bytes())
            .map_err(|error| ssl_error(format!("unable to load certificate: {error}")))?;
        certificates.push(certificate);
        rest = &after[end + END.len()..];
    }
    if certificates.is_empty() {
        return Err(ssl_error(
            "unable to load certificate: no CERTIFICATE block",
        ));
    }
    Ok(certificates)
}

/// Production transport built on `reqwest` with rustls. Redirects are followed manually;
/// no HTTP retry policy is configured.
pub struct ReqwestTransport {
    client: reqwest::Client,
    max_redirects: usize,
}

impl ReqwestTransport {
    pub fn new(options: TransportOptions) -> Result<Self, ModelError> {
        let env_cert_file = |name: &str| -> Option<String> {
            if options.tls_trust_env {
                std::env::var(name).ok().filter(|value| !value.is_empty())
            } else {
                None
            }
        };
        let cert_file = options
            .ssl_cert_file
            .clone()
            .filter(|value| !value.is_empty())
            .or_else(|| env_cert_file("SSL_CERT_FILE"));
        let cert_dir = options
            .ssl_cert_dir
            .clone()
            .filter(|value| !value.is_empty())
            .or_else(|| env_cert_file("SSL_CERT_DIR"));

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
        if let Some(file) = cert_file {
            let pem = std::fs::read_to_string(&file).map_err(|error| {
                file_not_found(format!("unable to read SSL_CERT_FILE {file:?}: {error}"))
            })?;
            let certificates = parse_pem_bundle(&pem)?;
            builder = builder.tls_built_in_root_certs(false);
            for certificate in certificates {
                builder = builder.add_root_certificate(certificate);
            }
        } else if cert_dir.is_some() {
            // OpenSSL hashed-directory lookup is not implemented; fail closed rather than
            // silently trusting built-in roots the user meant to replace.
            builder = builder.tls_built_in_root_certs(false);
        }
        let client = builder
            .build()
            .map_err(|error| ssl_error(format!("unable to build TLS client: {error}")))?;
        Ok(Self {
            client,
            max_redirects: options.max_redirects,
        })
    }

    /// Send one request, following httpx-compatible redirects; returns the final response.
    async fn send_following(
        &self,
        request: &HttpRequest,
    ) -> Result<reqwest::Response, TransportError> {
        let mut method = reqwest::Method::POST;
        let mut url = request.url.clone();
        let mut request_url = request.url.clone();
        let mut headers = request.headers.clone();
        let mut body: Option<Vec<u8>> = Some(request.body.clone());
        let mut redirects = 0usize;
        loop {
            let mut builder = self.client.request(method.clone(), &request_url);
            for (name, value) in &headers {
                builder = builder.header(name, value);
            }
            if let Some(body) = &body {
                builder = builder.body(body.clone());
            }
            let response = builder
                .send()
                .await
                .map_err(|error| map_unary_reqwest(&error))?;
            let status = response.status().as_u16();
            // httpx decodes the whole header collection as ascii, then utf-8, then latin-1.
            let response_headers = collect_headers(response.headers());
            let location = response_headers
                .iter()
                .find(|(name, _)| name == "location")
                .map(|(_, value)| value.clone());
            let is_redirect = matches!(status, 301 | 302 | 303 | 307 | 308) && location.is_some();
            if !is_redirect {
                return Ok(response);
            }
            let location = location.unwrap_or_default();
            redirects += 1;
            if redirects > self.max_redirects {
                // OpenAI wraps httpx.TooManyRedirects in APIConnectionError.
                return Err(TransportError::connection());
            }
            // httpx `_redirect_url`: Location parsing/quoting, `http:/final` host fill-in,
            // `urljoin` for relative targets, percent-encoded dot segments preserved, and
            // redirect-URL userinfo never turned into a Basic auth header.
            let target = crate::endpoint::resolve_redirect(&url, &location)
                .map_err(|_| TransportError::connection())?;

            // httpx `_redirect_method`.
            let mut next_method = method.clone();
            if status == 303 && method != reqwest::Method::HEAD {
                next_method = reqwest::Method::GET;
            }
            if status == 302 && method != reqwest::Method::HEAD {
                next_method = reqwest::Method::GET;
            }
            if status == 301 && method == reqwest::Method::POST {
                next_method = reqwest::Method::GET;
            }
            let changed_to_get = next_method != method && next_method == reqwest::Method::GET;
            let mut next_headers = headers.clone();
            if !target.same_origin && !target.https_upgrade {
                // httpx strips Authorization on cross-origin redirects (except direct
                // http://host:80 → https://host:443 upgrades).
                next_headers.retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
            }
            if changed_to_get {
                next_headers.retain(|(name, _)| {
                    !name.eq_ignore_ascii_case("content-length")
                        && !name.eq_ignore_ascii_case("transfer-encoding")
                });
            }
            next_headers.retain(|(name, _)| !name.eq_ignore_ascii_case("cookie"));
            let next_body = if changed_to_get { None } else { body.clone() };

            drop(response);
            method = next_method;
            url = target.url;
            request_url = target.request_url;
            headers = next_headers;
            body = next_body;
        }
    }
}

impl HttpTransport for ReqwestTransport {
    fn post(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        Box::pin(async move {
            let response = self.send_following(&request).await?;
            let status = response.status().as_u16();
            let headers = collect_headers(response.headers());
            let body = read_response_bytes(response, status).await?;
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
            let response = self.send_following(&request).await?;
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

/// httpx header decoding: the whole collection is decoded as ascii, falling back to utf-8 and
/// then iso-8859-1 (so raw `Retry-After: 0xB2` becomes `²` and a raw UTF-8 `Location` works).
fn header_encoding(headers: &reqwest::header::HeaderMap) -> &'static str {
    if headers.iter().all(|(_, value)| value.as_bytes().is_ascii()) {
        return "ascii";
    }
    if headers
        .iter()
        .all(|(_, value)| std::str::from_utf8(value.as_bytes()).is_ok())
    {
        return "utf-8";
    }
    "iso-8859-1"
}

fn decode_header_value(bytes: &[u8], encoding: &str) -> String {
    match encoding {
        "iso-8859-1" => bytes.iter().map(|byte| *byte as char).collect(),
        _ => std::str::from_utf8(bytes)
            .map(str::to_string)
            .unwrap_or_else(|_| bytes.iter().map(|byte| *byte as char).collect()),
    }
}

fn collect_headers(headers: &reqwest::header::HeaderMap) -> Vec<(String, String)> {
    let encoding = header_encoding(headers);
    headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_ascii_lowercase(),
                decode_header_value(value.as_bytes(), encoding),
            )
        })
        .collect()
}

async fn read_response_bytes(
    response: reqwest::Response,
    status: u16,
) -> Result<Vec<u8>, TransportError> {
    let bytes = response
        .bytes()
        .await
        .map_err(|error| map_unary_reqwest(&error))?;
    if (200..300).contains(&status) {
        Ok(bytes.to_vec())
    } else {
        // Error bodies are only used for diagnostics; cap them at 4 MiB (no provider body is
        // ever surfaced to the caller visibly).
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
