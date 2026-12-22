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
    ManualClock, ModelEvent, NoopSink, ProxyConfig, RecordingSleeper, Redactor, ScriptedReply,
    ScriptedTransport, SequenceClock, StreamRequest, DEFAULT_TIMEOUT_SECS,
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

    // REVIEW-2 N-P2-3 items 2 and 5: httpx sends percent-encoded dot segments (`%2e%2e`) and
    // literal backslashes in the request target verbatim. Hops whose target contains `%2e` or
    // `\` use the raw HTTP/1.1 path, so the request line matches Python byte-for-byte.
    for (location, expected_path) in [
        ("/v1/%2e%2e/final", "/v1/%2e%2e/final"),
        ("/v1\\final", "/v1\\final"),
    ] {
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

    // Raw-path hop followed by a normal hop: POST → 302 `/v1/%2e%2e/final` (raw GET) → 302
    // `/final` (reqwest GET) → 200. The raw response is parsed (status/headers/body) and the
    // chain continues with the normal client.
    let captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let captures_handler = captures.clone();
    let chain = TestServer::start(move |request, stream, index| {
        captures_handler.lock().unwrap().push(request);
        match index {
            1 => respond(stream, 302, &[("Location", "/v1/%2e%2e/final")], b"moved"),
            2 => respond(stream, 302, &[("Location", "/final")], b"moved"),
            _ => respond(
                stream,
                200,
                &[("Content-Type", "application/json")],
                ok_body,
            ),
        }
        index < 3
    });
    let client = client_for(&chain, loopback_options());
    let response = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .expect("raw-path redirect chain");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(json!("ok"))
    );
    let recorded = captures.lock().unwrap().clone();
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[1].method, "GET");
    assert_eq!(recorded[1].path, "/v1/%2e%2e/final");
    assert_eq!(recorded[2].path, "/final");

    // Raw-path response with `Transfer-Encoding: chunked` (the raw HTTP/1.1 reader decodes
    // chunked bodies like httpx).
    let chunked_body = format!(
        "{:x}\r\n{}\r\n{:x}\r\n{}\r\n0\r\n\r\n",
        ok_body.len() / 2,
        String::from_utf8_lossy(&ok_body[..ok_body.len() / 2]),
        ok_body.len() - ok_body.len() / 2,
        String::from_utf8_lossy(&ok_body[ok_body.len() / 2..])
    );
    let chunked = TestServer::start(move |_request, stream, index| {
        if index == 1 {
            respond(stream, 302, &[("Location", "/v1\\chunked")], b"moved");
        } else {
            let mut head = String::from(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
            );
            head.push_str(&chunked_body);
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.flush();
        }
        index < 2
    });
    let client = client_for(&chunked, loopback_options());
    let response = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .expect("raw-path chunked response");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(json!("ok"))
    );

    // Raw-path hop keeps a 307 POST body and the same-origin Authorization header.
    let captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let captures_handler = captures.clone();
    let post_raw = TestServer::start(move |request, stream, index| {
        captures_handler.lock().unwrap().push(request);
        if index == 1 {
            respond(stream, 307, &[("Location", "/v1/%2e%2e/final")], b"moved");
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
    let client = client_for(&post_raw, loopback_options());
    client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .expect("raw-path 307");
    let recorded = captures.lock().unwrap().clone();
    assert_eq!(recorded[1].method, "POST");
    assert_eq!(recorded[1].path, "/v1/%2e%2e/final");
    assert_eq!(recorded[1].body, recorded[0].body);
    assert_eq!(
        recorded[1].header("authorization"),
        Some(format!("Bearer {KEY}").as_str())
    );

    // Streaming request whose redirect target is a raw-path hop: the buffered raw response is
    // fed to the SSE assembler.
    let sse_body = b"data: {\"id\":\"c\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"raw-stream\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
    let stream_raw = TestServer::start(move |_request, stream, index| {
        if index == 1 {
            respond(stream, 302, &[("Location", "/v1\\stream")], b"moved");
        } else {
            respond(
                stream,
                200,
                &[("Content-Type", "text/event-stream")],
                sse_body,
            );
        }
        index < 2
    });
    let client = client_for(&stream_raw, loopback_options());
    let request = StreamRequest::new("fake", vec![qagent_llm::user_message("x")], Some(vec![]));
    let message = client
        .streamed_message(&request, &NoopSink, &CancelToken::new())
        .await
        .expect("raw-path streaming redirect");
    assert_eq!(message.content, "raw-stream");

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
    // Deterministic clock: SystemClock made the 50 ms preview throttle flaky when the 13-byte
    // TCP writes were delayed under parallel test load (4 events instead of 3). A fixed
    // monotonic clock keeps the intended event sequence: first preview, final preview, tokens.
    let mut options = loopback_options();
    options.clock = Arc::new(SequenceClock::new([
        Duration::from_millis(100_000),
        Duration::from_millis(100_000),
        Duration::from_millis(100_000),
        Duration::from_millis(100_000),
        Duration::from_millis(100_000),
        Duration::from_millis(100_000),
    ]));
    let client = client_for(&server, options);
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

async fn proxy_case(target: &str, config: ProxyConfig) -> Result<(), String> {
    let mut options = loopback_options();
    options.use_proxy = true;
    options.proxy = Some(config);
    options.connect_timeout = Duration::from_millis(400);
    options.read_timeout = Duration::from_millis(400);
    let client = qagent_llm::client_from_config(
        ClientConfig::new(target, "fake", KEY, "test").expect("config"),
        options,
    )
    .expect("proxy client");
    match client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
    {
        Ok(response) => {
            assert_eq!(
                response.first_choice().unwrap().message.content,
                Some(json!("ok"))
            );
            Ok(())
        }
        Err(error) => Err(error.class().to_string()),
    }
}

fn proxy_config(http: Option<&str>, all: Option<&str>, no_proxy: Option<&str>) -> ProxyConfig {
    ProxyConfig {
        http: http.map(str::to_string),
        https: None,
        all: all.map(str::to_string),
        no_proxy: no_proxy.map(str::to_string),
    }
}

fn assert_direct_failure(result: Result<(), String>, label: &str) {
    match result {
        Err(class) if class == "APIConnectionError" || class == "APITimeoutError" => {}
        other => panic!("{label}: expected bypass/direct failure, got {other:?}"),
    }
}

#[tokio::test]
async fn no_proxy_matches_httpx_url_pattern_semantics() {
    let ok_body = br#"{"id":"c","object":"chat.completion","created":1,"model":"m","choices":[{"index":0,"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]}"#;
    // A closed ephemeral loopback port: direct connections fail, only the proxy succeeds.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind closed target");
    let target_port = listener.local_addr().expect("addr").port();
    drop(listener);
    let proxy_captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let proxy_captures_handler = proxy_captures.clone();
    let proxy = TestServer::start(move |request, stream, _| {
        proxy_captures_handler.lock().unwrap().push(request);
        respond(
            stream,
            200,
            &[("Content-Type", "application/json")],
            ok_body,
        );
        true
    });
    let proxy_url = format!("http://127.0.0.1:{}", proxy.port);
    let target = format!("http://127.0.0.1:{target_port}/v1");

    // No NO_PROXY: HTTP_PROXY is used (the proxy answers with a valid completion).
    let before = proxy.requests();
    assert_eq!(
        proxy_case(&target, proxy_config(Some(&proxy_url), None, None)).await,
        Ok(())
    );
    assert_eq!(
        proxy.requests(),
        before + 1,
        "proxy must be used without NO_PROXY"
    );
    // The proxy receives the absolute-form request target (httpx HTTP proxy behavior).
    let proxied_path = proxy_captures
        .lock()
        .unwrap()
        .first()
        .map(|request| request.path.clone())
        .unwrap_or_default();
    assert!(
        proxied_path.starts_with("http://127.0.0.1:"),
        "proxy target was {:?}",
        proxied_path
    );

    // NO_PROXY=127.0.0.1:<port> matches host+port → bypass → direct connection fails.
    let before = proxy.requests();
    assert_direct_failure(
        proxy_case(
            &target,
            proxy_config(
                Some(&proxy_url),
                None,
                Some(&format!("127.0.0.1:{target_port}")),
            ),
        )
        .await,
        "host:port",
    );
    assert_eq!(
        proxy.requests(),
        before,
        "host:port bypass must not use the proxy"
    );

    // NO_PROXY=127.0.0.1:<other port> does not match → proxy used.
    let before = proxy.requests();
    assert_eq!(
        proxy_case(
            &target,
            proxy_config(
                Some(&proxy_url),
                None,
                Some(&format!("127.0.0.1:{}", target_port + 1))
            ),
        )
        .await,
        Ok(())
    );
    assert_eq!(proxy.requests(), before + 1);

    // NO_PROXY=127.0.0.0/8 is an IPv4 hostname pattern for `127.0.0.0` only (httpx does NOT
    // do CIDR matching) → does not bypass → proxy used.
    let before = proxy.requests();
    assert_eq!(
        proxy_case(
            &target,
            proxy_config(Some(&proxy_url), None, Some("127.0.0.0/8"))
        )
        .await,
        Ok(())
    );
    assert_eq!(proxy.requests(), before + 1, "CIDR must not bypass");

    // NO_PROXY=* ignores every proxy.
    let before = proxy.requests();
    assert_direct_failure(
        proxy_case(&target, proxy_config(Some(&proxy_url), None, Some("*"))).await,
        "wildcard",
    );
    assert_eq!(proxy.requests(), before);

    // Host-only and whitespace-padded entries bypass.
    for entry in ["127.0.0.1", " localhost , 127.0.0.1 "] {
        let before = proxy.requests();
        assert_direct_failure(
            proxy_case(&target, proxy_config(Some(&proxy_url), None, Some(entry))).await,
            entry,
        );
        assert_eq!(proxy.requests(), before, "{entry} must bypass");
    }

    // ALL_PROXY applies when no scheme-specific proxy is configured.
    let before = proxy.requests();
    assert_eq!(
        proxy_case(&target, proxy_config(None, Some(&proxy_url), None)).await,
        Ok(())
    );
    assert_eq!(proxy.requests(), before + 1, "ALL_PROXY must be used");

    // HTTPS_PROXY alone is not used for an http:// target.
    let before = proxy.requests();
    let https_only = ProxyConfig {
        https: Some(proxy_url.clone()),
        ..ProxyConfig::default()
    };
    assert_direct_failure(proxy_case(&target, https_only).await, "https-only");
    assert_eq!(
        proxy.requests(),
        before,
        "HTTPS_PROXY must not proxy http:// targets"
    );
}

const RAW_DEFLATE_OK: &[u8] = &[
    0x15, 0x8d, 0x41, 0x0e, 0x42, 0x21, 0x0c, 0x44, 0xef, 0x32, 0x6b, 0x62, 0x74, 0xcb, 0x55, 0x8c,
    0x31, 0x08, 0x55, 0x6a, 0x80, 0xfe, 0xfc, 0x76, 0x61, 0x42, 0xb8, 0xbb, 0x65, 0xd5, 0x4c, 0xe7,
    0x4d, 0xde, 0x04, 0x17, 0x44, 0x64, 0x04, 0xc8, 0xeb, 0x4b, 0xd9, 0x76, 0xa8, 0xc9, 0x2e, 0x59,
    0xfa, 0xd1, 0xc8, 0x58, 0x86, 0x57, 0xf9, 0xa4, 0x64, 0xe4, 0xe0, 0x2d, 0xa0, 0x4b, 0xa1, 0xe6,
    0x54, 0xdf, 0xff, 0x2a, 0x9c, 0x49, 0x11, 0xef, 0x13, 0x3c, 0x0a, 0xfd, 0x10, 0xaf, 0x4e, 0x90,
    0x6a, 0xfa, 0x10, 0xe2, 0xc4, 0x29, 0xcd, 0x2f, 0x92, 0x2a, 0xab, 0xa5, 0x61, 0x7b, 0x23, 0xc3,
    0x68, 0x6c, 0x4f, 0x65, 0xac, 0x80, 0x37, 0x0f, 0xd6, 0xfa, 0x74, 0x83, 0xba, 0x2b, 0x42, 0x4d,
    0x0e, 0xac, 0xc7, 0xfa, 0x03,
];
// zlib-wrapped + gzip variants of the same completion body.
const ZLIB_DEFLATE_OK: &[u8] = &[
    0x78, 0xda, 0x15, 0x8d, 0x41, 0x0e, 0x42, 0x21, 0x0c, 0x44, 0xef, 0x32, 0x6b, 0x62, 0x74, 0xcb,
    0x55, 0x8c, 0x31, 0x08, 0x55, 0x6a, 0x80, 0xfe, 0xfc, 0x76, 0x61, 0x42, 0xb8, 0xbb, 0x65, 0xd5,
    0x4c, 0xe7, 0x4d, 0xde, 0x04, 0x17, 0x44, 0x64, 0x04, 0xc8, 0xeb, 0x4b, 0xd9, 0x76, 0xa8, 0xc9,
    0x2e, 0x59, 0xfa, 0xd1, 0xc8, 0x58, 0x86, 0x57, 0xf9, 0xa4, 0x64, 0xe4, 0xe0, 0x2d, 0xa0, 0x4b,
    0xa1, 0xe6, 0x54, 0xdf, 0xff, 0x2a, 0x9c, 0x49, 0x11, 0xef, 0x13, 0x3c, 0x0a, 0xfd, 0x10, 0xaf,
    0x4e, 0x90, 0x6a, 0xfa, 0x10, 0xe2, 0xc4, 0x29, 0xcd, 0x2f, 0x92, 0x2a, 0xab, 0xa5, 0x61, 0x7b,
    0x23, 0xc3, 0x68, 0x6c, 0x4f, 0x65, 0xac, 0x80, 0x37, 0x0f, 0xd6, 0xfa, 0x74, 0x83, 0xba, 0x2b,
    0x42, 0x4d, 0x0e, 0xac, 0xc7, 0xfa, 0x03, 0x11, 0x29, 0x33, 0x20,
];
const GZIP_OK: &[u8] = &[
    0x1f, 0x8b, 0x08, 0x00, 0x20, 0x2b, 0x29, 0x6b, 0x02, 0xff, 0x15, 0x8d, 0x41, 0x0e, 0x42, 0x21,
    0x0c, 0x44, 0xef, 0x32, 0x6b, 0x62, 0x74, 0xcb, 0x55, 0x8c, 0x31, 0x08, 0x55, 0x6a, 0x80, 0xfe,
    0xfc, 0x76, 0x61, 0x42, 0xb8, 0xbb, 0x65, 0xd5, 0x4c, 0xe7, 0x4d, 0xde, 0x04, 0x17, 0x44, 0x64,
    0x04, 0xc8, 0xeb, 0x4b, 0xd9, 0x76, 0xa8, 0xc9, 0x2e, 0x59, 0xfa, 0xd1, 0xc8, 0x58, 0x86, 0x57,
    0xf9, 0xa4, 0x64, 0xe4, 0xe0, 0x2d, 0xa0, 0x4b, 0xa1, 0xe6, 0x54, 0xdf, 0xff, 0x2a, 0x9c, 0x49,
    0x11, 0xef, 0x13, 0x3c, 0x0a, 0xfd, 0x10, 0xaf, 0x4e, 0x90, 0x6a, 0xfa, 0x10, 0xe2, 0xc4, 0x29,
    0xcd, 0x2f, 0x92, 0x2a, 0xab, 0xa5, 0x61, 0x7b, 0x23, 0xc3, 0x68, 0x6c, 0x4f, 0x65, 0xac, 0x80,
    0x37, 0x0f, 0xd6, 0xfa, 0x74, 0x83, 0xba, 0x2b, 0x42, 0x4d, 0x0e, 0xac, 0xc7, 0xfa, 0x03, 0xef,
    0x2a, 0xec, 0x98, 0x9a, 0x00, 0x00, 0x00,
];
const RAW_DEFLATE_ERROR: &[u8] = &[
    0xab, 0x56, 0x4a, 0x2d, 0x2a, 0xca, 0x2f, 0x52, 0xb2, 0x52, 0xa8, 0x56, 0xca, 0x4d, 0x2d, 0x2e,
    0x4e, 0x4c, 0x4f, 0x05, 0xb2, 0x95, 0x8a, 0x12, 0x4b, 0x52, 0x15, 0x72, 0x32, 0x73, 0x33, 0x4b,
    0x14, 0x52, 0x2b, 0x92, 0x53, 0x53, 0x53, 0x52, 0x53, 0x94, 0x74, 0x14, 0x94, 0x4a, 0x2a, 0x0b,
    0xe0, 0xd2, 0xf1, 0x60, 0xe9, 0x78, 0x88, 0x76, 0xa0, 0x5c, 0x72, 0x7e, 0x0a, 0x86, 0x1c, 0x4c,
    0x6b, 0x6d, 0x2d, 0x00,
];

#[tokio::test]
async fn raw_zlib_deflate_and_gzip_bodies_decode_like_httpx() {
    for (label, encoding, body) in [
        ("raw-deflate", "deflate", RAW_DEFLATE_OK),
        ("zlib-deflate", "deflate", ZLIB_DEFLATE_OK),
        ("gzip", "gzip", GZIP_OK),
    ] {
        let captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
        let captures_handler = captures.clone();
        let server = TestServer::start(move |request, stream, _| {
            captures_handler.lock().unwrap().push(request);
            respond(
                stream,
                200,
                &[
                    ("Content-Type", "application/json"),
                    ("Content-Encoding", encoding),
                ],
                body,
            );
            false
        });
        let client = client_for(&server, loopback_options());
        let response = client
            .create(&ChatRequest::new(
                "fake",
                vec![qagent_llm::user_message("x")],
            ))
            .await
            .unwrap_or_else(|error| panic!("{label}: {error:?}"));
        assert_eq!(
            response.first_choice().unwrap().message.content,
            Some(json!("hi")),
            "{label}"
        );
        let captured = captures.lock().unwrap().clone();
        assert_eq!(
            captured[0].header("accept-encoding"),
            Some("gzip, deflate"),
            "{label}"
        );
    }

    // Raw-deflate error body: decoded before `response.text`/safe diagnostics.
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            429,
            &[
                ("Content-Type", "application/json"),
                ("Content-Encoding", "deflate"),
                ("Retry-After", "3"),
            ],
            RAW_DEFLATE_ERROR,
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
    let safe = error.safe_diagnostic();
    assert_eq!(safe.error_code.as_deref(), Some("rate_limit_exceeded"));
    assert!(safe.mentions.contains(&"rate".to_string()));
    assert_eq!(safe.retry_after_seconds.as_deref(), Some("3"));
}

#[tokio::test]
async fn cancel_after_chunk_matches_python_timing() {
    let ok_body_chunk = |content: &str, finish: &str| {
        format!(
            "data: {}\n\n",
            json!({"id": "c", "choices": [{"index": 0, "delta": {"content": content}, "finish_reason": finish}]})
        )
    };
    // (a) Headers + first event arrived, then the server stalls before the rest: Python blocks
    // until the next chunk and then raises KeyboardInterrupt (not promptly).
    let first = ok_body_chunk("未核验草稿", "null");
    let rest = format!("{}data: [DONE]\n\n", ok_body_chunk("later", "\"stop\""));
    let server = TestServer::start(move |_request, stream, _| {
        let mut head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            first.len() + rest.len()
        );
        head.push_str(&first);
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.flush();
        thread::sleep(Duration::from_millis(450));
        let _ = stream.write_all(rest.as_bytes());
        let _ = stream.flush();
        false
    });
    let mut options = loopback_options();
    options.cancel_after_chunk = true;
    let client = client_for(&server, options);
    let cancel = CancelToken::new();
    let cancel_sink = cancel.clone();
    let events: Arc<Mutex<Vec<ModelEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();
    let sink = move |event: ModelEvent| {
        if event.kind() == "stream" {
            cancel_sink.cancel();
        }
        events_sink.lock().unwrap().push(event);
    };
    let request = StreamRequest::new("fake", vec![qagent_llm::user_message("x")], Some(vec![]));
    let started = Instant::now();
    let error = client
        .streamed_message(&request, &sink, &cancel)
        .await
        .unwrap_err();
    let elapsed = started.elapsed();
    assert!(
        error.is_cancelled(),
        "expected KeyboardInterrupt, got {error:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(350),
        "cancel_after_chunk must wait for the next chunk, took {elapsed:?}"
    );
    assert_eq!(events.lock().unwrap().len(), 1);

    // (b) Same setup but the server never sends more data: Python's read timeout fires first
    // (ReadTimeout), because cancellation is only checked after a chunk arrives.
    let server = TestServer::start(move |_request, stream, _| {
        let first = ok_body_chunk("未核验草稿", "null");
        let mut head = String::from(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 400\r\nConnection: close\r\n\r\n",
        );
        head.push_str(&first);
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.flush();
        thread::sleep(Duration::from_millis(600));
        false
    });
    let mut options = loopback_options();
    options.cancel_after_chunk = true;
    options.read_timeout = Duration::from_millis(120);
    let client = client_for(&server, options);
    let cancel = CancelToken::new();
    let cancel_sink = cancel.clone();
    let sink = move |event: ModelEvent| {
        if event.kind() == "stream" {
            cancel_sink.cancel();
        }
    };
    let started = Instant::now();
    let error = client
        .streamed_message(&request, &sink, &cancel)
        .await
        .unwrap_err();
    assert_eq!(error.class(), "ReadTimeout");
    assert!(!error.is_cancelled());
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "read timeout fired late"
    );
}

const OK_BODY: &[u8] = br#"{"id":"c","object":"chat.completion","created":1,"model":"m","choices":[{"index":0,"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]}"#;

const GZIP_OK_BODY: &[u8] = &[
    0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0x15, 0x8d, 0xc1, 0x0e, 0x02, 0x21,
    0x0c, 0x44, 0xff, 0x65, 0xce, 0xc4, 0xe8, 0x95, 0x5f, 0x31, 0xc6, 0x20, 0xd4, 0xa5, 0x0a, 0x74,
    0xb3, 0xed, 0xc1, 0x84, 0xec, 0xbf, 0x5b, 0x4e, 0xcd, 0x74, 0xde, 0xe4, 0x4d, 0x70, 0x41, 0x44,
    0x46, 0x80, 0xbc, 0x3e, 0x94, 0x6d, 0x85, 0x9a, 0xec, 0x92, 0xa5, 0xef, 0x8d, 0x8c, 0x65, 0x78,
    0x95, 0x0f, 0x4a, 0x46, 0x0e, 0xde, 0x02, 0xba, 0x14, 0x6a, 0x4e, 0xf5, 0xf5, 0xaf, 0xc2, 0x99,
    0x14, 0xf1, 0x3e, 0xc1, 0xa3, 0xd0, 0x0f, 0xf1, 0xea, 0x04, 0xa9, 0xa6, 0x8d, 0x10, 0x27, 0x0e,
    0x69, 0x7e, 0x91, 0x54, 0x59, 0x2d, 0x0d, 0x5b, 0x1b, 0x19, 0x46, 0x63, 0x79, 0xe4, 0x8b, 0x33,
    0xe0, 0xcd, 0x83, 0xb5, 0x3e, 0xdd, 0xa0, 0xee, 0x8a, 0x50, 0x93, 0x1d, 0xe7, 0xe3, 0xfc, 0x03,
    0x9f, 0x31, 0xc1, 0xeb, 0x9a, 0x00, 0x00, 0x00,
];
const GZIP_SSE: &[u8] = &[
    0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0x1d, 0x8d, 0xc1, 0x0a, 0xc2, 0x30,
    0x10, 0x05, 0xef, 0xf9, 0x0a, 0x79, 0xe7, 0x14, 0x3c, 0xe7, 0xac, 0x57, 0xfd, 0x80, 0x52, 0x64,
    0xc9, 0x6e, 0x6d, 0x40, 0x37, 0xa5, 0xbb, 0xa0, 0x58, 0xf2, 0xef, 0x86, 0x1e, 0x67, 0x18, 0x18,
    0x26, 0xa7, 0x74, 0xda, 0x51, 0x18, 0x09, 0x19, 0x11, 0x79, 0xa9, 0x25, 0x8b, 0x21, 0x8d, 0x5d,
    0x2a, 0xcb, 0x17, 0xe9, 0x1c, 0xc1, 0xf2, 0x72, 0x42, 0xda, 0x91, 0xab, 0xba, 0xa8, 0xf7, 0x78,
    0xa3, 0xcf, 0xf0, 0xfc, 0x95, 0x75, 0x30, 0xdf, 0x84, 0xde, 0x68, 0x11, 0x73, 0xd1, 0x62, 0xcb,
    0xa3, 0xa3, 0x55, 0xed, 0x89, 0x79, 0x5d, 0xd1, 0xa6, 0x16, 0x02, 0x1f, 0x9b, 0xf1, 0x72, 0xbf,
    0x5d, 0xa7, 0x10, 0xfe, 0x94, 0x7b, 0xff, 0xc0, 0x75, 0x00, 0x00, 0x00,
];
const GZIP_ERR_BODY: &[u8] = &[
    0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0xab, 0x56, 0x4a, 0x2d, 0x2a, 0xca,
    0x2f, 0x52, 0xb2, 0x52, 0xa8, 0x56, 0xca, 0x4d, 0x2d, 0x2e, 0x4e, 0x4c, 0x4f, 0x05, 0xb2, 0x95,
    0x8a, 0x12, 0x4b, 0x52, 0x15, 0x72, 0x32, 0x73, 0x33, 0x4b, 0x14, 0x52, 0x2b, 0x92, 0x53, 0x53,
    0x53, 0x52, 0x53, 0x94, 0x74, 0x14, 0x94, 0x4a, 0x2a, 0x0b, 0xe0, 0xd2, 0xf1, 0x60, 0xe9, 0x78,
    0x88, 0x76, 0xa0, 0x5c, 0x72, 0x7e, 0x0a, 0x86, 0x1c, 0x4c, 0x6b, 0x6d, 0x2d, 0x00, 0x00, 0x65,
    0x5c, 0x87, 0x68, 0x00, 0x00, 0x00,
];

#[tokio::test]
async fn raw_path_hop_uses_http_proxy_and_respects_no_proxy() {
    // Closed target port: direct connections fail, only the proxy can answer.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind closed target");
    let target_port = listener.local_addr().expect("addr").port();
    drop(listener);
    let proxy_captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let proxy_captures_handler = proxy_captures.clone();
    let proxy = TestServer::start(move |request, stream, _| {
        proxy_captures_handler.lock().unwrap().push(request);
        respond(
            stream,
            200,
            &[("Content-Type", "application/json")],
            OK_BODY,
        );
        true
    });
    let raw_target = format!("http://127.0.0.1:{target_port}/v1/%2e%2e/final");
    let proxy_with_auth = format!("http://user:pass@127.0.0.1:{}", proxy.port);

    // REVIEW-3 P1-1: the raw-path hop (base URL contains `%2e%2e`) goes through HTTP_PROXY
    // using an absolute-form request target, `Host` of the target, and `Proxy-Authorization`
    // from the proxy URL userinfo; the origin Authorization header is preserved.
    assert_eq!(
        proxy_case(
            &raw_target,
            proxy_config(Some(&proxy_with_auth), None, None)
        )
        .await,
        Ok(()),
        "raw-path hop must use the HTTP proxy"
    );
    {
        let captured = proxy_captures.lock().unwrap().clone();
        assert_eq!(captured.len(), 1);
        let request = &captured[0];
        assert_eq!(
            request.path,
            format!("http://127.0.0.1:{target_port}/v1/%2e%2e/final/chat/completions"),
            "proxy must receive the absolute-form raw request target"
        );
        assert_eq!(request.method, "POST");
        assert_eq!(
            request.header("host"),
            Some(format!("127.0.0.1:{target_port}").as_str())
        );
        assert_eq!(
            request.header("proxy-authorization"),
            Some("Basic dXNlcjpwYXNz")
        );
        assert_eq!(
            request.header("authorization"),
            Some(format!("Bearer {KEY}").as_str())
        );
        assert_eq!(request.header("accept-encoding"), Some("gzip, deflate"));
    }
    proxy_captures.lock().unwrap().clear();

    // NO_PROXY=127.0.0.1 bypasses the proxy for the raw hop -> direct connection fails.
    assert_direct_failure(
        proxy_case(
            &raw_target,
            proxy_config(Some(&proxy_with_auth), None, Some("127.0.0.1")),
        )
        .await,
        "raw no_proxy host",
    );
    assert!(proxy_captures.lock().unwrap().is_empty());

    // NO_PROXY host:port also bypasses for the raw hop.
    assert_direct_failure(
        proxy_case(
            &raw_target,
            proxy_config(
                Some(&proxy_with_auth),
                None,
                Some(&format!("127.0.0.1:{target_port}")),
            ),
        )
        .await,
        "raw no_proxy host:port",
    );
    assert!(proxy_captures.lock().unwrap().is_empty());

    // Redirect to a raw path: the first (normal) hop and the raw redirect hop both go through
    // the proxy; the raw hop keeps the `%2e%2e` target verbatim.
    let redirect_captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let redirect_captures_handler = redirect_captures.clone();
    let redirect_proxy = TestServer::start(move |request, stream, _| {
        let path = request.path.clone();
        redirect_captures_handler.lock().unwrap().push(request);
        if path.contains("%2e%2e") {
            respond(
                stream,
                200,
                &[("Content-Type", "application/json")],
                OK_BODY,
            );
        } else {
            respond(stream, 302, &[("Location", "/v1/%2e%2e/final")], b"moved");
        }
        true
    });
    let base_target = format!("http://127.0.0.1:{target_port}/v1");
    let redirect_proxy_url = format!("http://127.0.0.1:{}", redirect_proxy.port);
    assert_eq!(
        proxy_case(
            &base_target,
            proxy_config(Some(&redirect_proxy_url), None, None)
        )
        .await,
        Ok(())
    );
    let captured = redirect_captures.lock().unwrap().clone();
    assert_eq!(captured.len(), 2);
    assert!(captured[0].path.ends_with("/v1/chat/completions"));
    assert_eq!(
        captured[1].path,
        format!("http://127.0.0.1:{target_port}/v1/%2e%2e/final")
    );
    assert_eq!(captured[1].method, "GET");
}

fn raw_path_client(server: &TestServer) -> qagent_llm::OpenAiClient {
    let config = ClientConfig::new(
        format!("http://127.0.0.1:{}/v1/%2e%2e/final", server.port),
        "fake",
        KEY,
        "test",
    )
    .expect("config");
    qagent_llm::client_from_config(config, loopback_options()).expect("client")
}

#[tokio::test]
async fn raw_path_responses_decode_gzip_and_deflate_like_httpx() {
    // 200 gzip on a raw-path endpoint: decoded before JSON parsing, request line preserved.
    let captures: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let captures_handler = captures.clone();
    let server = TestServer::start(move |request, stream, _| {
        captures_handler.lock().unwrap().push(request);
        respond(
            stream,
            200,
            &[
                ("Content-Type", "application/json"),
                ("Content-Encoding", "gzip"),
            ],
            GZIP_OK_BODY,
        );
        true
    });
    let client = raw_path_client(&server);
    let response = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .expect("raw gzip create");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(json!("ok"))
    );
    let captured = captures.lock().unwrap().clone();
    assert_eq!(captured[0].path, "/v1/%2e%2e/final/chat/completions");
    assert_eq!(captured[0].header("accept-encoding"), Some("gzip, deflate"));

    // 429 gzip error body on a raw-path endpoint: decoded before `response.text`, safe
    // diagnostics and Retry-After still work.
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            429,
            &[
                ("Content-Type", "application/json"),
                ("Content-Encoding", "gzip"),
                ("Retry-After", "3"),
            ],
            GZIP_ERR_BODY,
        );
        false
    });
    let client = raw_path_client(&server);
    let error = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "RateLimitError");
    let safe = error.safe_diagnostic();
    assert_eq!(safe.error_code.as_deref(), Some("rate_limit_exceeded"));
    assert!(safe.mentions.contains(&"rate".to_string()));
    assert_eq!(safe.retry_after_seconds.as_deref(), Some("3"));

    // Streaming request whose raw-path response is gzip-compressed SSE: buffered raw body is
    // gunzipped before the SSE assembler sees it.
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            200,
            &[
                ("Content-Type", "text/event-stream"),
                ("Content-Encoding", "gzip"),
            ],
            GZIP_SSE,
        );
        false
    });
    let client = raw_path_client(&server);
    let request = StreamRequest::new("fake", vec![qagent_llm::user_message("x")], Some(vec![]));
    let message = client
        .streamed_message(&request, &NoopSink, &CancelToken::new())
        .await
        .expect("raw gzip stream");
    assert_eq!(message.content, "raw-gzip-stream");

    // Raw-path deflate still decodes through the same content-encoding helper (regression).
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            200,
            &[
                ("Content-Type", "application/json"),
                ("Content-Encoding", "deflate"),
            ],
            RAW_DEFLATE_OK,
        );
        false
    });
    let client = raw_path_client(&server);
    let response = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .expect("raw deflate create");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(json!("hi"))
    );
}

fn encode_gzip(data: &[u8]) -> Vec<u8> {
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write as _;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data).expect("gzip write");
    encoder.finish().expect("gzip finish")
}

fn encode_zlib(data: &[u8]) -> Vec<u8> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write as _;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data).expect("zlib write");
    encoder.finish().expect("zlib finish")
}

#[tokio::test]
async fn content_encoding_stacking_matches_httpx_multi_decoder() {
    // REVIEW-4 P3-1: `Content-Encoding` lists encodings in application order; httpx's
    // MultiDecoder decodes every supported encoding in reverse order and skips unknown tokens.
    let ok_body = OK_BODY;
    // (a) "gzip, deflate": wire = zlib(gzip(body)); decode = inflate then gunzip.
    let wire = encode_zlib(&encode_gzip(ok_body));
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            200,
            &[
                ("Content-Type", "application/json"),
                ("Content-Encoding", "gzip, deflate"),
            ],
            &wire,
        );
        false
    });
    let client = raw_path_client(&server);
    let response = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .expect("raw gzip+deflate");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(json!("ok"))
    );

    // (b) "deflate, gzip": wire = gzip(zlib(body)); decode = gunzip then inflate.
    let wire = encode_gzip(&encode_zlib(ok_body));
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            200,
            &[
                ("Content-Type", "application/json"),
                ("Content-Encoding", "deflate, gzip"),
            ],
            &wire,
        );
        false
    });
    let client = raw_path_client(&server);
    let response = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .expect("raw deflate+gzip");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(json!("ok"))
    );

    // (c) Unknown tokens are skipped like httpx: "deflate, br" still inflates the body.
    let wire = encode_zlib(ok_body);
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            200,
            &[
                ("Content-Type", "application/json"),
                ("Content-Encoding", "deflate, br"),
            ],
            &wire,
        );
        false
    });
    let client = raw_path_client(&server);
    let response = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .expect("raw deflate+unknown");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(json!("ok"))
    );

    // (d) Normal (reqwest) path with stacked encodings: reqwest does not auto-decode a
    // multi-token header, the transport helper handles the full stack.
    let wire = encode_zlib(&encode_gzip(ok_body));
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            200,
            &[
                ("Content-Type", "application/json"),
                ("Content-Encoding", "gzip, deflate"),
            ],
            &wire,
        );
        false
    });
    let client = client_for(&server, loopback_options());
    let response = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .expect("reqwest gzip+deflate");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(json!("ok"))
    );

    // (e) Multi-member gzip (two concatenated members): `MultiGzDecoder` decodes all members.
    // Note: httpx's GZipDecoder uses one zlib decompressobj and returns only the first member;
    // Rust deliberately decodes every member (REVIEW-4 edge; documented in FIX-NOTES).
    let mut wire = encode_gzip(&ok_body[..ok_body.len() / 2]);
    wire.extend_from_slice(&encode_gzip(&ok_body[ok_body.len() / 2..]));
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            200,
            &[
                ("Content-Type", "application/json"),
                ("Content-Encoding", "gzip"),
            ],
            &wire,
        );
        false
    });
    let client = raw_path_client(&server);
    let response = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .expect("raw multi-member gzip");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(json!("ok"))
    );
}

#[tokio::test]
async fn error_body_is_decoded_then_capped_at_four_mib() {
    // REVIEW-4 P3-2: the 4 MiB error-body cap applies after content decoding (same limiting
    // unit for gzip/deflate/raw), so a small gzip/deflate body that expands past 4 MiB must
    // still decode and surface the status exception class instead of failing in the decoder.
    let big = vec![b'e'; 4 * 1024 * 1024 + 1024];
    const CAP: usize = 4 * 1024 * 1024;

    // Raw path + gzip.
    let wire = encode_gzip(&big);
    assert!(
        wire.len() < 64 * 1024,
        "compressed error body should be small"
    );
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            400,
            &[("Content-Type", "text/plain"), ("Content-Encoding", "gzip")],
            &wire,
        );
        false
    });
    let client = raw_path_client(&server);
    let error = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "BadRequestError");
    assert_eq!(error.message().len(), CAP);

    // Raw path + zlib deflate.
    let wire = encode_zlib(&big);
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            400,
            &[
                ("Content-Type", "text/plain"),
                ("Content-Encoding", "deflate"),
            ],
            &wire,
        );
        false
    });
    let client = raw_path_client(&server);
    let error = client
        .create(&ChatRequest::new(
            "fake",
            vec![qagent_llm::user_message("x")],
        ))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "BadRequestError");
    assert_eq!(error.message().len(), CAP);

    // Normal (reqwest) path + deflate: decoded before the cap too.
    let wire = encode_zlib(&big);
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            400,
            &[
                ("Content-Type", "text/plain"),
                ("Content-Encoding", "deflate"),
            ],
            &wire,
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
    assert_eq!(error.class(), "BadRequestError");
    assert_eq!(error.message().len(), CAP);

    // Normal (reqwest) path + gzip: reqwest auto-decodes, then the decoded cap applies.
    let wire = encode_gzip(&big);
    let server = TestServer::start(move |_request, stream, _| {
        respond(
            stream,
            400,
            &[("Content-Type", "text/plain"), ("Content-Encoding", "gzip")],
            &wire,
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
    assert_eq!(error.class(), "BadRequestError");
    assert_eq!(error.message().len(), CAP);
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
