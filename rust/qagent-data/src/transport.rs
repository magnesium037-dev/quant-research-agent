//! HTTP transport injection: a synchronous `reqwest` (rustls) implementation plus a
//! scripted offline transport for tests and the differential driver.
//!
//! No retries are performed. Callers decide what a non-2xx status or a timeout means;
//! the transport maps errors to Python exception type names so the data boundaries can
//! reproduce the original error text (`TimeoutError`, `URLError`, `HTTPError`, ...).

use std::collections::VecDeque;
use std::io::Read;
use std::sync::Mutex;
use std::time::Duration;

/// One outbound GET.
#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub url: String,
    /// Request headers in insertion order.
    pub headers: Vec<(String, String)>,
    /// Whole-request timeout.
    pub timeout: Duration,
    /// Optional hard cap on response bytes; exceeding it yields [`TransportError`]
    /// with kind `TooLarge`.
    pub max_bytes: Option<usize>,
}

/// Raw HTTP response.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Transport failure named like a Python exception (`TimeoutError`, `URLError`, ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportError {
    pub kind: String,
}

impl TransportError {
    pub fn new(kind: impl Into<String>) -> Self {
        Self { kind: kind.into() }
    }
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.kind)
    }
}

impl std::error::Error for TransportError {}

/// Injectable HTTP transport (`urlopen` / `requests.get`).
pub trait HttpTransport: Send + Sync {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError>;
}

/// Production transport: `reqwest::blocking` with rustls TLS, one request per call, no
/// automatic retries.
pub struct ReqwestTransport {
    client: reqwest::blocking::Client,
}

impl ReqwestTransport {
    /// Build the client. Redirects follow `reqwest`'s default limit (10); per-request
    /// timeouts and the response byte cap are enforced below.
    pub fn new() -> Result<Self, TransportError> {
        let client = reqwest::blocking::Client::builder()
            .build()
            .map_err(|error| TransportError::new(map_reqwest_error(&error)))?;
        Ok(Self { client })
    }

    /// Standard headers for the Tencent endpoints (`User-Agent: qagent/0.1`,
    /// `Referer: https://gu.qq.com/`).
    pub fn tencent_headers() -> Vec<(String, String)> {
        vec![
            ("User-Agent".to_string(), "qagent/0.1".to_string()),
            ("Referer".to_string(), "https://gu.qq.com/".to_string()),
        ]
    }
}

fn map_reqwest_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "TimeoutError".to_string()
    } else if error.is_connect() {
        "URLError".to_string()
    } else {
        "OSError".to_string()
    }
}

impl HttpTransport for ReqwestTransport {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut builder = self.client.get(&request.url).timeout(request.timeout);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        let response = builder
            .send()
            .map_err(|error| TransportError::new(map_reqwest_error(&error)))?;
        let status = response.status().as_u16();
        let mut body = Vec::new();
        let mut reader = response;
        match request.max_bytes {
            Some(limit) => {
                let mut limited = (&mut reader).take((limit as u64).saturating_add(1));
                limited
                    .read_to_end(&mut body)
                    .map_err(|error| TransportError::new(map_io_error(&error)))?;
                if body.len() > limit {
                    return Err(TransportError::new("TooLarge"));
                }
            }
            None => {
                reader
                    .read_to_end(&mut body)
                    .map_err(|error| TransportError::new(map_io_error(&error)))?;
            }
        }
        Ok(HttpResponse { status, body })
    }
}

fn map_io_error(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => "TimeoutError".to_string(),
        _ => "OSError".to_string(),
    }
}

/// Recorded outbound request (URL, headers, timeout, cap).
#[derive(Debug, Clone)]
pub struct RecordedRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub timeout: Duration,
    pub max_bytes: Option<usize>,
}

/// One scripted response for [`ScriptedTransport`].
#[derive(Debug, Clone)]
pub enum ScriptedResponse {
    /// Successful HTTP response with status and raw bytes.
    Body { status: u16, bytes: Vec<u8> },
    /// Transport-level failure with a Python exception type name.
    Error { kind: String },
}

impl ScriptedResponse {
    /// Convenience: a 200 response with these bytes.
    pub fn ok(bytes: impl Into<Vec<u8>>) -> Self {
        Self::Body {
            status: 200,
            bytes: bytes.into(),
        }
    }

    /// Convenience: a transport error.
    pub fn error(kind: impl Into<String>) -> Self {
        Self::Error { kind: kind.into() }
    }
}

/// Offline transport: pops responses in order and records every request. Tests never
/// touch the network; an exhausted script is a test failure (`RuntimeError`).
pub struct ScriptedTransport {
    responses: Mutex<VecDeque<ScriptedResponse>>,
    requests: Mutex<Vec<RecordedRequest>>,
}

impl ScriptedTransport {
    pub fn new(responses: impl IntoIterator<Item = ScriptedResponse>) -> Self {
        Self {
            responses: Mutex::new(responses.into_iter().collect()),
            requests: Mutex::new(Vec::new()),
        }
    }

    pub fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().expect("requests lock").clone()
    }

    pub fn remaining(&self) -> usize {
        self.responses.lock().expect("responses lock").len()
    }
}

impl HttpTransport for ScriptedTransport {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.requests
            .lock()
            .expect("requests lock")
            .push(RecordedRequest {
                url: request.url.clone(),
                headers: request.headers.clone(),
                timeout: request.timeout,
                max_bytes: request.max_bytes,
            });
        let next = self
            .responses
            .lock()
            .expect("responses lock")
            .pop_front()
            .ok_or_else(|| TransportError::new("RuntimeError"))?;
        match next {
            ScriptedResponse::Body { status, bytes } => {
                if let Some(limit) = request.max_bytes {
                    if bytes.len() > limit {
                        return Err(TransportError::new("TooLarge"));
                    }
                }
                Ok(HttpResponse {
                    status,
                    body: bytes,
                })
            }
            ScriptedResponse::Error { kind } => Err(TransportError::new(kind)),
        }
    }
}

/// GET wrapper that treats non-2xx as `HTTPError` (the Python `urllib` / explicit status
/// behavior) and returns raw bytes.
pub fn http_get(
    transport: &dyn HttpTransport,
    request: &HttpRequest,
) -> Result<Vec<u8>, TransportError> {
    let response = transport.get(request)?;
    if !(200..300).contains(&response.status) {
        return Err(TransportError::new("HTTPError"));
    }
    Ok(response.body)
}
