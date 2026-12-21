//! Real-loopback and offline-transport integration tests for the production
//! `reqwest`/rustls transport, timeout semantics, redirect blocking, no-retry behavior,
//! cancellation, explicit close, and injected clock/sleeper pacing.
//!
//! Every server binds 127.0.0.1 only and serves fixed synthetic fixtures; no real model or
//! external network is used. API keys are synthetic test strings.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use qagent_llm::{
    client_with_transport, CancelToken, ChatRequest, ClientConfig, ClientOptions, EventSink,
    ManualClock, ModelEvent, NoopSink, RecordingSleeper, Redactor, ScriptedReply,
    ScriptedTransport, StreamRequest, DEFAULT_TIMEOUT_SECS,
};
use serde_json::{json, Value};

const KEY: &str = "sk-loopback-key-1234567890";

// ---------------------------------------------------------------------------- raw HTTP server

#[derive(Debug, Clone)]
struct CapturedRequest {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl CapturedRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

fn read_request(stream: &mut TcpStream) -> CapturedRequest {
    let mut buffer = Vec::new();
    let mut temp = [0u8; 4096];
    let header_end = loop {
        if let Some(index) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break index + 4;
        }
        let read = stream.read(&mut temp).expect("read request");
        if read == 0 {
            panic!("connection closed before headers");
        }
        buffer.extend_from_slice(&temp[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split(' ');
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    let mut headers = Vec::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    let length: usize = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or(0);
    let mut body = buffer[header_end..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut temp).expect("read body");
        if read == 0 {
            break;
        }
        body.extend_from_slice(&temp[..read]);
    }
    body.truncate(length);
    CapturedRequest {
        method,
        path,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    }
}

fn respond(stream: &mut TcpStream, status: u16, headers: &[(&str, &str)], body: &[u8]) {
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        if status == 200 { "OK" } else { "ERR" },
        body.len()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

struct TestServer {
    port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    seen: Arc<AtomicUsize>,
}

impl TestServer {
    fn start<F>(mut handler: F) -> Self
    where
        F: FnMut(CapturedRequest, &mut TcpStream, usize) -> bool + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let stop = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(AtomicUsize::new(0));
        let stop_thread = stop.clone();
        let seen_thread = seen.clone();
        let handle = thread::spawn(move || {
            let mut count = 0usize;
            loop {
                if stop_thread.load(Ordering::SeqCst) {
                    break;
                }
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).ok();
                        stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
                        count += 1;
                        seen_thread.store(count, Ordering::SeqCst);
                        let request = read_request(&mut stream);
                        let keep = handler(request, &mut stream, count);
                        if !keep {
                            break;
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            port,
            stop,
            handle: Some(handle),
            seen,
        }
    }

    fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    fn requests(&self) -> usize {
        self.seen.load(Ordering::SeqCst)
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn client_for(server: &TestServer, options: ClientOptions) -> qagent_llm::OpenAiClient {
    let config = ClientConfig::new(server.base_url(), "fake", KEY, "test").expect("config");
    qagent_llm::client_from_config(config, options).expect("client")
}

fn loopback_options() -> ClientOptions {
    ClientOptions {
        connect_timeout: Duration::from_secs(2),
        read_timeout: Duration::from_secs(2),
        use_proxy: false,
        redactor: Some(Redactor::new(KEY, "")),
        ..ClientOptions::default()
    }
}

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

// ---------------------------------------------------------------------------- tests

#[tokio::test]
async fn nonstream_roundtrip_over_real_loopback() {
    let captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let captures_handler = captures.clone();
    let server = TestServer::start(move |request, stream, _| {
        captures_handler.lock().unwrap().push(request);
        let payload = json!({
            "id": "chatcmpl-1", "object": "chat.completion", "created": 1, "model": "m1",
            "choices": [{"index": 0, "message": {"role": "assistant", "content": "hi", "reasoning_content": "think",
                         "tool_calls": [{"id": "t1", "type": "function", "function": {"name": "get_news", "arguments": "{\"keyword\": \"\"}"}}]},
                         "finish_reason": "tool_calls"}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 2, "total_tokens": 3, "prompt_cache_hit_tokens": 7},
        });
        respond(
            stream,
            200,
            &[("Content-Type", "application/json")],
            payload.to_string().as_bytes(),
        );
        false
    });
    let client = client_for(&server, loopback_options());
    let request = ChatRequest::new("fake", vec![qagent_llm::user_message("你好")])
        .with_max_tokens(8192)
        .with_tools(vec![qagent_llm::capability_probe_tool()]);
    let response = client.create(&request).await.expect("create");
    let usage = response.usage_dump().unwrap().unwrap();
    assert_eq!(
        qagent_llm::dumps(&usage, &qagent_llm::DumpOptions::compact()).unwrap(),
        r#"{"completion_tokens":2,"prompt_tokens":1,"total_tokens":3,"prompt_cache_hit_tokens":7}"#
    );
    let message = response
        .first_choice()
        .unwrap()
        .into_assistant_message(Some(usage), response.model())
        .unwrap();
    assert_eq!(message.content, "hi");
    assert_eq!(
        message.reasoning_content.as_ref().and_then(Value::as_str),
        Some("think")
    );
    assert_eq!(message.tool_calls[0].name_str(), Some("get_news"));
    let context = message.assistant_context_message().unwrap();
    assert_eq!(context["reasoning_content"], "think");

    let captured = captures.lock().unwrap().clone();
    assert_eq!(captured.len(), 1);
    let request = &captured[0];
    assert_eq!(request.method, "POST");
    assert_eq!(request.path, "/v1/chat/completions");
    assert_eq!(
        request.header("authorization"),
        Some(format!("Bearer {KEY}").as_str())
    );
    assert_eq!(request.header("content-type"), Some("application/json"));
    assert_eq!(request.header("accept"), Some("application/json"));
    assert_eq!(
        request.body,
        r#"{"messages":[{"role":"user","content":"你好"}],"model":"fake","max_tokens":8192,"tools":[{"type":"function","function":{"name":"capability_probe","description":"Return the probe token.","parameters":{"type":"object","properties":{"token":{"type":"string","enum":["ok"]}},"required":["token"],"additionalProperties":false}}}]}"#
    );
}

#[tokio::test]
async fn status_errors_map_to_python_classes_without_retry() {
    let secret = "PROVIDER_BODY_SECRET_42";
    let server = TestServer::start(move |_request, stream, index| {
        let (status, body) = match index {
            1 => (429, format!("{{\"error\":{{\"message\":\"rate limit {secret}\",\"type\":\"rate_limit_error\",\"code\":\"rate_limit_exceeded\"}}}}")),
            2 => (400, format!("{{\"error\":{{\"message\":\"bad {secret}\",\"type\":\"invalid_request_error\"}}}}")),
            3 => (500, format!("{{\"error\":{{\"message\":\"boom {secret}\"}}}}")),
            _ => (418, "{\"error\":{\"message\":\"teapot\"}}".to_string()),
        };
        let headers: Vec<(&str, &str)> = if index == 1 {
            vec![("Content-Type", "application/json"), ("Retry-After", "3")]
        } else {
            vec![("Content-Type", "application/json")]
        };
        respond(stream, status, &headers, body.as_bytes());
        true
    });
    let client = client_for(&server, loopback_options());
    let request = ChatRequest::new("fake", vec![qagent_llm::user_message("x")]);
    for expected in ["RateLimitError", "BadRequestError", "InternalServerError"] {
        let error = client.create(&request).await.unwrap_err();
        let visible = error.visible_text();
        assert_eq!(error.class(), expected);
        assert_eq!(visible, expected);
        assert!(!error.is_value_error());
        let rendered = format!("{error:?}");
        assert!(
            !rendered.contains(secret),
            "Debug leaked provider body: {rendered}"
        );
        assert!(!rendered.contains(KEY), "Debug leaked api key");
    }
    assert_eq!(
        server.requests(),
        3,
        "one request per call, no automatic retries"
    );
    let last = client.create(&request).await.unwrap_err();
    assert_eq!(last.class(), "APIStatusError");
    assert_eq!(server.requests(), 4);
}

#[tokio::test]
async fn rate_limit_safe_diagnostic_never_returns_provider_body() {
    let server = TestServer::start(|_request, stream, _| {
        let body = r#"{"error":{"message":"rate limit exceeded: timeout upstream quota","type":"rate_limit_error","code":"rate_limit_exceeded"}}"#;
        respond(
            stream,
            429,
            &[("Content-Type", "application/json"), ("Retry-After", "2.5")],
            body.as_bytes(),
        );
        false
    });
    let client = client_for(&server, loopback_options());
    let error = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "RateLimitError");
    let diagnostic = error.safe_diagnostic();
    assert_eq!(diagnostic.exception, "RateLimitError");
    assert_eq!(diagnostic.http_status, Some(429));
    assert_eq!(
        diagnostic.error_code.as_deref(),
        Some("rate_limit_exceeded")
    );
    assert_eq!(diagnostic.error_type.as_deref(), Some("rate_limit_error"));
    assert_eq!(diagnostic.retry_after_seconds.as_deref(), Some("2.5"));
    assert!(diagnostic.mentions.contains(&"timeout".to_string()));
    assert!(diagnostic.mentions.contains(&"quota".to_string()));
    assert!(diagnostic.mentions.contains(&"upstream".to_string()));
    let debug = format!("{error:?}");
    assert!(!debug.contains("rate limit exceeded"));
}

#[tokio::test]
async fn redirects_follow_httpx_semantics() {
    let ok_body = br#"{"id":"c","object":"chat.completion","created":1,"model":"m","choices":[{"index":0,"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]}"#;
    // Same-origin 307: POST + body + Authorization are preserved.
    let captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let captures_handler = captures.clone();
    let same = TestServer::start(move |request, stream, index| {
        captures_handler.lock().unwrap().push(request);
        if index == 1 {
            respond(
                stream,
                307,
                &[("Location", "/final"), ("Content-Type", "text/plain")],
                b"moved",
            );
        } else {
            respond(
                stream,
                200,
                &[("Content-Type", "application/json")],
                ok_body,
            );
        }
        index < 2
    });
    let client = client_for(&same, loopback_options());
    let response = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap();
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(serde_json::json!("ok"))
    );
    let recorded = captures.lock().unwrap().clone();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].method, "POST");
    assert_eq!(recorded[0].path, "/v1/chat/completions");
    assert_eq!(recorded[1].method, "POST");
    assert_eq!(recorded[1].path, "/final");
    assert_eq!(recorded[1].body, recorded[0].body);
    assert_eq!(
        recorded[1].header("authorization"),
        Some(format!("Bearer {KEY}").as_str())
    );
    assert_eq!(recorded[1].header("content-type"), Some("application/json"));

    // Same-origin 302: POST becomes GET without body; Content-Type/Accept stay.
    let captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let captures_handler = captures.clone();
    let same_get = TestServer::start(move |request, stream, index| {
        captures_handler.lock().unwrap().push(request);
        if index == 1 {
            respond(stream, 302, &[("Location", "/final")], b"moved");
        } else {
            respond(
                stream,
                200,
                &[("Content-Type", "application/json")],
                ok_body,
            );
        }
        index < 2
    });
    let client = client_for(&same_get, loopback_options());
    client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap();
    let recorded = captures.lock().unwrap().clone();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[1].method, "GET");
    assert_eq!(recorded[1].path, "/final");
    assert_eq!(recorded[1].body, "");
    assert_eq!(recorded[1].header("content-type"), Some("application/json"));
    assert_eq!(recorded[1].header("accept"), Some("application/json"));
    assert_eq!(
        recorded[1].header("authorization"),
        Some(format!("Bearer {KEY}").as_str())
    );

    // Cross-origin 302: Authorization is stripped, method becomes GET.
    let target_captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let target_handler = target_captures.clone();
    let target = TestServer::start(move |request, stream, _| {
        target_handler.lock().unwrap().push(request);
        respond(
            stream,
            200,
            &[("Content-Type", "application/json")],
            ok_body,
        );
        false
    });
    let target_url = target.base_url().replace("/v1", "/final");
    let source = TestServer::start(move |_request, stream, _| {
        respond(stream, 302, &[("Location", target_url.as_str())], b"moved");
        false
    });
    let client = client_for(&source, loopback_options());
    client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap();
    let recorded = target_captures.lock().unwrap().clone();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].method, "GET");
    assert_eq!(recorded[0].path, "/final");
    assert_eq!(recorded[0].header("authorization"), None);
    assert_eq!(recorded[0].header("content-type"), Some("application/json"));
    assert_eq!(recorded[0].body, "");

    // 300 is not a followed redirect (httpx only follows 301/302/303/307/308).
    let not_redirect = TestServer::start(|_request, stream, _| {
        respond(stream, 300, &[("Location", "/final")], b"choice");
        false
    });
    let client = client_for(&not_redirect, loopback_options());
    let error = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "APIStatusError");
    assert_eq!(not_redirect.requests(), 1);
}

#[tokio::test]
async fn redirect_location_edges_match_httpx() {
    let ok_body = br#"{"id":"c","object":"chat.completion","created":1,"model":"m","choices":[{"index":0,"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]}"#;
    // Raw UTF-8 `Location: /café`, `%2e%2e` preservation, backslash preservation, and
    // redirect-URL userinfo never becoming a Basic auth header.
    for (label, location, expected_path, expected_auth) in [
        ("utf8", "/café", "/caf%C3%A9", Some("bearer")),
        ("userinfo", "userinfo", "/final", Some("bearer")),
    ] {
        let captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
        let captures_handler = captures.clone();
        let server = TestServer::start(move |request, stream, index| {
            captures_handler.lock().unwrap().push(request);
            if index == 1 {
                let location = if location == "userinfo" {
                    // Same host:port, userinfo in the redirect URL: httpx keeps Bearer and
                    // does not add Basic auth from the URL.
                    format!(
                        "http://u:p@{}/final",
                        captures_handler.lock().unwrap()[0]
                            .header("host")
                            .unwrap_or("127.0.0.1")
                    )
                } else {
                    location.to_string()
                };
                respond(stream, 302, &[("Location", location.as_str())], b"moved");
            } else {
                respond(
                    stream,
                    200,
                    &[("Content-Type", "application/json")],
                    ok_body,
                );
            }
            index < 2
        });
        let client = client_for(&server, loopback_options());
        client
            .create(&ChatRequest::new(
                "fake",
                vec![qagent_llm::user_message("x")],
            ))
            .await
            .unwrap_or_else(|error| panic!("{label}: {error:?}"));
        let recorded = captures.lock().unwrap().clone();
        assert_eq!(recorded.len(), 2, "{label}");
        assert_eq!(recorded[1].method, "GET", "{label}");
        assert_eq!(recorded[1].path, expected_path, "{label}");
        let authorization = recorded[1].header("authorization").unwrap_or_default();
        if expected_auth == Some("bearer") {
            assert_eq!(authorization, format!("Bearer {KEY}"), "{label}");
        }
        assert!(
            !authorization.starts_with("Basic "),
            "{label}: unexpected Basic auth {authorization}"
        );
    }

    // Known deviations (REVIEW-2 N-P2-3 items 2 and 5): httpx preserves `%2e%2e` dot segments
    // and literal backslashes in paths, while reqwest's `url` crate normalizes both before
    // sending (`/v1/%2e%2e/final` → `/final`, `/v1\final` → `/v1/final`). The redirect
    // resolution keeps them, but the HTTP client rewrites the request target; fixing this
    // needs a raw-path HTTP client (hyper/http) instead of `reqwest::Url`.
    for (location, expected_path) in [("/v1/%2e%2e/final", "/final"), ("/v1\\final", "/v1/final")] {
        let captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
        let captures_handler = captures.clone();
        let server = TestServer::start(move |request, stream, index| {
            captures_handler.lock().unwrap().push(request);
            if index == 1 {
                respond(stream, 302, &[("Location", location)], b"moved");
            } else {
                respond(
                    stream,
                    200,
                    &[("Content-Type", "application/json")],
                    ok_body,
                );
            }
            index < 2
        });
        let client = client_for(&server, loopback_options());
        client
            .create(&ChatRequest::new(
                "fake",
                vec![qagent_llm::user_message("x")],
            ))
            .await
            .unwrap();
        let recorded = captures.lock().unwrap().clone();
        assert_eq!(recorded[1].path, expected_path, "{location}");
    }

    // `Location: http:/final` has a scheme but no host: httpx fills in the previous host and
    // the scheme's default port (80), so the request fails to connect instead of staying on
    // the loopback server.
    let source = TestServer::start(|_request, stream, _| {
        respond(stream, 302, &[("Location", "http:/final")], b"moved");
        false
    });
    let client = client_for(&source, loopback_options());
    let error = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap_err();
    // Refused (APIConnectionError) or filtered/timeout (APITimeoutError) on port 80 both mean
    // the request left the loopback server for 127.0.0.1:80 instead of following `/final`.
    assert!(
        matches!(error.class(), "APIConnectionError" | "APITimeoutError"),
        "unexpected error class {}",
        error.class()
    );
    assert_eq!(source.requests(), 1);
}

#[tokio::test]
async fn closed_client_rejects_later_calls_like_the_sdk() {
    let server = TestServer::start(|_request, stream, _| {
        respond(stream, 200, &[("Content-Type", "application/json")], b"{}");
        false
    });
    let client = client_for(&server, loopback_options());
    client.close().await;
    client.close().await; // closing twice stays harmless
    let error = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "APIConnectionError");
    let cancel = CancelToken::new();
    let error = client
        .streamed_message(
            &StreamRequest::new("fake", vec![qagent_llm::user_message("x")], Some(vec![])),
            &NoopSink,
            &cancel,
        )
        .await
        .unwrap_err();
    assert_eq!(error.class(), "APIConnectionError");
    assert_eq!(server.requests(), 0);
}

#[tokio::test]
async fn redirect_loop_maps_to_api_connection_error_after_twenty_hops() {
    let server = TestServer::start(|_request, stream, _| {
        respond(stream, 302, &[("Location", "/loop")], b"loop");
        true
    });
    let client = client_for(&server, loopback_options());
    let error = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "APIConnectionError");
    // POST + 20 followed GETs; the 21st redirect response raises before another request.
    assert_eq!(server.requests(), 21);
}

#[tokio::test]
async fn connection_refused_maps_to_api_connection_error() {
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let config =
        ClientConfig::new(format!("http://127.0.0.1:{port}/v1"), "fake", KEY, "test").unwrap();
    // Windows loopback refusal takes ~2 s before WSAECONNREFUSED, so keep the connect
    // timeout above that (the production default is 45 s; Python's timeout=45.0 behaves
    // the same way and maps the refusal to APIConnectionError).
    let mut options = loopback_options();
    options.connect_timeout = Duration::from_secs(5);
    options.read_timeout = Duration::from_secs(5);
    let client = qagent_llm::client_from_config(config, options).unwrap();
    let error = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "APIConnectionError");
    assert_eq!(error.visible_text(), "APIConnectionError");
}

#[tokio::test]
async fn create_read_timeout_maps_to_api_timeout_error() {
    let server = TestServer::start(|_request, stream, _| {
        thread::sleep(Duration::from_millis(500));
        respond(
            stream,
            200,
            &[("Content-Type", "application/json")],
            b"{\"choices\":[]}",
        );
        false
    });
    let mut options = loopback_options();
    options.read_timeout = Duration::from_millis(120);
    let client = client_for(&server, options);
    let started = Instant::now();
    let error = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "APITimeoutError");
    assert_eq!(error.visible_text(), "APITimeoutError");
    assert!(
        started.elapsed() < Duration::from_millis(480),
        "timeout fired late"
    );
}

#[tokio::test]
async fn streaming_over_real_loopback_handles_split_utf8_and_usage() {
    let captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let captures_handler = captures.clone();
    let server = TestServer::start(move |request, stream, _| {
        captures_handler.lock().unwrap().push(request);
        let first = json!({
            "id": "c1", "object": "chat.completion.chunk", "created": 1, "model": "m1",
            "choices": [{"index": 0, "delta": {"role": "assistant", "content": "", "reasoning_content": "先查工具。"}, "finish_reason": null}]
        });
        let second = json!({
            "id": "c1", "object": "chat.completion.chunk", "created": 1, "model": "m1",
            "choices": [{"index": 0, "delta": {"tool_calls": [
                {"index": 0, "id": "t1", "type": "function", "function": {"name": "get_news", "arguments": "{\"keyword\":\"中文\"}"}}
            ]}, "finish_reason": "tool_calls"}]
        });
        let usage = json!({"id": "c1", "choices": [], "usage": {"prompt_tokens": 20, "completion_tokens": 10, "total_tokens": 30}});
        let full = format!(
            "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
            serde_json::to_string(&first).unwrap(),
            serde_json::to_string(&second).unwrap(),
            serde_json::to_string(&usage).unwrap()
        );
        let bytes = full.as_bytes();
        let mut head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bytes.len()
        );
        head.push_str("");
        let _ = stream.write_all(head.as_bytes());
        // Split mid-UTF-8 byte sequences across TCP writes to exercise the byte buffer.
        for piece in bytes.chunks(13) {
            let _ = stream.write_all(piece);
            let _ = stream.flush();
            thread::sleep(Duration::from_millis(2));
        }
        false
    });
    let client = client_for(&server, loopback_options());
    let recorder = Recorder::default();
    let cancel = CancelToken::new();
    let request = StreamRequest::new("fake", vec![qagent_llm::user_message("测试")], Some(vec![]));
    let message = client
        .streamed_message(&request, &recorder, &cancel)
        .await
        .expect("stream");
    assert_eq!(message.content, "");
    assert_eq!(
        message.reasoning_content.as_ref().and_then(Value::as_str),
        Some("先查工具。")
    );
    assert_eq!(message.tool_calls.len(), 1);
    assert_eq!(message.tool_calls[0].id_str(), Some("t1"));
    assert_eq!(message.tool_calls[0].name_str(), Some("get_news"));
    assert_eq!(
        message.tool_calls[0].arguments_str(),
        Some("{\"keyword\":\"中文\"}")
    );
    assert_eq!(message.model.as_ref().and_then(Value::as_str), Some("m1"));
    let events = recorder.take();
    assert_eq!(events.len(), 3, "preview + final preview + tokens");
    assert_eq!(events[0].kind(), "stream");
    assert_eq!(events[1].kind(), "stream");
    assert!(matches!(
        events[1],
        ModelEvent::Stream { is_final: true, .. }
    ));
    assert_eq!(events[2].kind(), "tokens");
    assert_eq!(events[2].value()["total_tokens"], 30);

    let captured = captures.lock().unwrap().clone();
    assert_eq!(captured.len(), 1);
    let request = &captured[0];
    assert_eq!(request.path, "/v1/chat/completions");
    assert_eq!(
        request.header("authorization"),
        Some(format!("Bearer {KEY}").as_str())
    );
    assert_eq!(request.header("accept"), Some("application/json"));
    assert_eq!(
        request.body,
        r#"{"messages":[{"role":"user","content":"测试"}],"model":"fake","max_tokens":8192,"stream":true,"stream_options":{"include_usage":true},"tools":[]}"#
    );
}

#[tokio::test]
async fn streaming_read_timeout_is_read_timeout_class() {
    let server = TestServer::start(|_request, stream, _| {
        let first = json!({"id": "c", "choices": [{"index": 0, "delta": {"content": "a"}, "finish_reason": null}]});
        let body = format!("data: {}\n\n", serde_json::to_string(&first).unwrap());
        let mut head = String::from(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 300\r\nConnection: close\r\n\r\n",
        );
        head.push_str(&body);
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.flush();
        thread::sleep(Duration::from_millis(600));
        let _ = stream.write_all(b"data: [DONE]\n\n");
        false
    });
    let mut options = loopback_options();
    options.read_timeout = Duration::from_millis(120);
    let client = client_for(&server, options);
    let recorder = Recorder::default();
    let cancel = CancelToken::new();
    let request = StreamRequest::new("fake", vec![qagent_llm::user_message("x")], Some(vec![]));
    let started = Instant::now();
    let error = client
        .streamed_message(&request, &recorder, &cancel)
        .await
        .unwrap_err();
    assert_eq!(error.class(), "ReadTimeout");
    assert_eq!(error.visible_text(), "ReadTimeout");
    assert!(!error.is_value_error());
    assert!(
        started.elapsed() < Duration::from_millis(550),
        "read timeout fired late"
    );
    assert!(
        !recorder.take().is_empty(),
        "first preview was already emitted"
    );
}

#[tokio::test]
async fn cancel_interrupts_stream_promptly_and_closes() {
    let server = TestServer::start(|_request, stream, _| {
        let first = json!({"id": "c", "choices": [{"index": 0, "delta": {"content": "未核验草稿"}, "finish_reason": null}]});
        let body = format!("data: {}\n\n", serde_json::to_string(&first).unwrap());
        let mut head = String::from(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 300\r\nConnection: close\r\n\r\n",
        );
        head.push_str(&body);
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.flush();
        thread::sleep(Duration::from_millis(800));
        let _ = stream.write_all(b"data: {\"id\":\"c\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"later\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n");
        false
    });
    let client = client_for(&server, loopback_options());
    let cancel = CancelToken::new();
    let events: Arc<Mutex<Vec<ModelEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();
    let cancel_sink = cancel.clone();
    let sink = move |event: ModelEvent| {
        let is_stream = event.kind() == "stream";
        events_sink.lock().unwrap().push(event);
        if is_stream {
            cancel_sink.cancel();
        }
    };
    let request = StreamRequest::new("fake", vec![qagent_llm::user_message("x")], Some(vec![]));
    let started = Instant::now();
    let error = client
        .streamed_message(&request, &sink, &cancel)
        .await
        .unwrap_err();
    let elapsed = started.elapsed();
    assert!(error.is_cancelled());
    assert_eq!(error.class(), "KeyboardInterrupt");
    assert!(
        elapsed < Duration::from_millis(600),
        "cancel took {elapsed:?}"
    );
    let recorded = std::mem::take(&mut *events.lock().unwrap());
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].value()["content"], "未核验草稿");
}

#[tokio::test]
async fn scripted_stream_is_closed_on_success_truncation_and_cancel() {
    let sse = b"data: {\"id\":\"c\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"a\"},\"finish_reason\":null}]}\n\n\
                data: {\"id\":\"c\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"b\"},\"finish_reason\":\"stop\"}]}\n\n\
                data: [DONE]\n\n"
        .to_vec();
    let config = || ClientConfig::new("http://127.0.0.1:18789/v1", "fake", KEY, "test").unwrap();

    // success
    let transport = Arc::new(ScriptedTransport::new([ScriptedReply::sse(
        200,
        vec![sse.clone()],
    )]));
    let options = ClientOptions {
        use_proxy: false,
        redactor: Some(Redactor::new(KEY, "")),
        ..ClientOptions::default()
    };
    let client = client_with_transport(config(), transport.clone(), options);
    let recorder = Recorder::default();
    let request = StreamRequest::new("fake", vec![qagent_llm::user_message("x")], Some(vec![]));
    let message = client
        .streamed_message(&request, &recorder, &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(message.content, "ab");
    assert_eq!(transport.closed_streams(), 1);
    assert_eq!(transport.requests().len(), 1);

    // finish_reason=length closes the stream too
    let truncated = b"data: {\"id\":\"c\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"x\"},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n".to_vec();
    let options = ClientOptions {
        use_proxy: false,
        redactor: Some(Redactor::new(KEY, "")),
        ..ClientOptions::default()
    };
    let transport = Arc::new(ScriptedTransport::new([ScriptedReply::sse(
        200,
        vec![truncated],
    )]));
    let client = client_with_transport(config(), transport.clone(), options);
    let error = client
        .streamed_message(&request, &NoopRecorder, &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(
        error.visible_text(),
        "模型输出未完整结束（截断或连接中断），草稿未发布"
    );
    assert_eq!(transport.closed_streams(), 1);

    // cancellation during stream closes the stream
    let options = ClientOptions {
        use_proxy: false,
        redactor: Some(Redactor::new(KEY, "")),
        ..ClientOptions::default()
    };
    let transport = Arc::new(ScriptedTransport::new([ScriptedReply::sse(
        200,
        vec![b"data: {\"id\":\"c\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"a\"},\"finish_reason\":null}]}\n\n".to_vec()],
    )]));
    let client = client_with_transport(config(), transport.clone(), options);
    let cancel = CancelToken::new();
    let cancel_sink = cancel.clone();
    let sink = move |event: ModelEvent| {
        if event.kind() == "stream" {
            cancel_sink.cancel();
        }
    };
    let error = client
        .streamed_message(&request, &sink, &cancel)
        .await
        .unwrap_err();
    assert!(error.is_cancelled());
    assert_eq!(transport.closed_streams(), 1);
}

struct NoopRecorder;
impl EventSink for NoopRecorder {
    fn emit(&self, _event: ModelEvent) {}
}

#[tokio::test]
async fn injectable_clock_and_sleeper_pace_requests() {
    let clock = Arc::new(ManualClock::new(Duration::ZERO));
    let sleeper = Arc::new(RecordingSleeper::new(None));
    let body = "{\"id\":\"c\",\"choices\":[{\"index\":0,\"message\":{\"role\":\"assistant\",\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}";
    let transport = Arc::new(ScriptedTransport::new([
        ScriptedReply::ok_json(body.as_bytes().to_vec()),
        ScriptedReply::ok_json(body.as_bytes().to_vec()),
    ]));
    let config = ClientConfig::new("http://127.0.0.1:18789/v1", "fake", KEY, "test").unwrap();
    let options = ClientOptions {
        min_request_interval: Some(Duration::from_secs(2)),
        clock: clock.clone(),
        sleeper: sleeper.clone(),
        use_proxy: false,
        redactor: Some(Redactor::new(KEY, "")),
        ..ClientOptions::default()
    };
    let client = client_with_transport(config, transport.clone(), options);
    let request = ChatRequest::new("fake", vec![qagent_llm::user_message("x")]);
    client.create(&request).await.unwrap();
    assert_eq!(sleeper.sleeps(), vec![Duration::from_secs(2)]);
    clock.advance(Duration::from_millis(1500));
    client.create(&request).await.unwrap();
    assert_eq!(
        sleeper.sleeps(),
        vec![Duration::from_secs(2), Duration::from_millis(500)]
    );
    assert_eq!(transport.requests().len(), 2);
}

#[test]
fn default_timeout_and_retry_constants_match_the_original() {
    let options = ClientOptions::default();
    assert_eq!(options.connect_timeout, Duration::from_secs(45));
    assert_eq!(options.read_timeout, Duration::from_secs(45));
    assert!(options.total_timeout.is_none());
    assert_eq!(DEFAULT_TIMEOUT_SECS, 45);
    assert_eq!(qagent_llm::MAX_RETRIES, 0);
}
