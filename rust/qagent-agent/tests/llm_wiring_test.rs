//! REVIEW-3 P1-3 wiring tests: raw non-string `model` in requests, `ClientOptions`
//! (TLS CA / explicit proxy / `cancel_after_chunk`) reaching the production transport,
//! and `probe_tools` forwarding the raw model value. Loopback only; no network/model.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use qagent_agent::testing::{MemoryStore, ScriptedModelClient, ScriptedResponse};
use qagent_agent::{probe_tools, run_research, RunOptions};
use qagent_llm::transport::ProxyConfig;
use qagent_llm::ClientOptions;

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    saved: Vec<(String, Option<String>)>,
}

impl EnvGuard {
    fn set(vars: &[(&str, &str)]) -> Self {
        let mut saved = Vec::new();
        for key in [
            "LLM_BASE_URL",
            "LLM_MODEL",
            "LLM_API_KEY",
            "QAGENT_CONFIG",
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "NO_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
            "no_proxy",
        ] {
            saved.push((key.to_string(), std::env::var(key).ok()));
            std::env::remove_var(key);
        }
        for (key, value) in vars {
            std::env::set_var(key, value);
        }
        Self { saved }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in &self.saved {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

fn read_request(stream: &mut std::net::TcpStream) -> Vec<u8> {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let mut data = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                data.extend_from_slice(&buffer[..count]);
                if let Some(position) = data.windows(4).position(|window| window == b"\r\n\r\n") {
                    let head_end = position + 4;
                    let head = String::from_utf8_lossy(&data[..head_end]).to_ascii_lowercase();
                    let content_length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if data.len() >= head_end + content_length {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }
    data
}

fn reply_body(text: &str) -> String {
    json!({"choices": [{"finish_reason": "stop",
        "message": {"content": text}}]})
    .to_string()
}

#[test]
fn ssl_cert_option_reaches_production_transport_before_any_request() {
    let _lock = ENV_LOCK.lock().unwrap();
    let _env = EnvGuard::set(&[
        ("LLM_BASE_URL", "https://api.example.test/v1"),
        ("LLM_MODEL", "fake"),
        ("LLM_API_KEY", "test-key"),
    ]);
    let mut store = MemoryStore::new();
    let options = RunOptions::default().with_client_options(ClientOptions {
        ssl_cert_file: Some("Z:/definitely-missing-ca-bundle.pem".to_string()),
        tls_trust_env: false,
        use_proxy: false,
        ..ClientOptions::default()
    });
    let result = run_research("测试", &mut store, options).expect("run");
    // The missing CA file fails while constructing the transport (FileNotFoundError), not at
    // a request; this proves ClientOptions.ssl_cert_file reached ReqwestTransport::new.
    assert_eq!(result["status"], "partial");
    let report = result["report"].as_str().unwrap();
    assert!(report.contains("FileNotFoundError"), "{report}");
    assert!(store.finished.is_some());
    assert_eq!(store.finish_calls.len(), 1);
}

#[test]
fn explicit_proxy_option_routes_request_through_loopback_proxy() {
    let _lock = ENV_LOCK.lock().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_port = listener.local_addr().unwrap().port();
    let captured: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let captured_thread = Arc::clone(&captured);
    let server = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let request = read_request(&mut stream);
            *captured_thread.lock().unwrap() = request;
            let body = reply_body("{\"reply\": \"via-proxy\"}");
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    let _env = EnvGuard::set(&[
        // Unreachable target: the request can only succeed through the explicit proxy.
        ("LLM_BASE_URL", "http://127.0.0.1:9/v1"),
        ("LLM_MODEL", "fake"),
        ("LLM_API_KEY", "test-key"),
    ]);
    let mut store = MemoryStore::new();
    let options = RunOptions::default().with_client_options(ClientOptions {
        proxy: Some(ProxyConfig {
            http: Some(format!("http://127.0.0.1:{proxy_port}")),
            https: None,
            all: None,
            no_proxy: None,
        }),
        use_proxy: true,
        tls_trust_env: false,
        ..ClientOptions::default()
    });
    let result = run_research("测试", &mut store, options).expect("run");
    server.join().unwrap();
    assert_eq!(result["status"], "completed", "{}", result["report"]);
    assert!(result["report"].as_str().unwrap().contains("via-proxy"));
    let request = String::from_utf8_lossy(&captured.lock().unwrap()).to_string();
    assert!(
        request.starts_with("POST http://127.0.0.1:9/v1/chat/completions HTTP/1.1"),
        "proxy did not receive an absolute-form request: {request:.200}"
    );
}

/// Loopback SSE server: sends headers + one content chunk (with a larger Content-Length),
/// then stalls so the client blocks waiting for the next chunk.
fn start_stalling_sse_server(captured: Arc<Mutex<Vec<u8>>>) -> (u16, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let request = read_request(&mut stream);
            *captured.lock().unwrap() = request;
            let chunk = "data: {\"id\":\"c\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"草稿\"},\"finish_reason\":null}]}\n\n";
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                chunk.len() + 400
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(chunk.as_bytes());
            let _ = stream.flush();
            std::thread::sleep(Duration::from_millis(700));
        }
    });
    (port, handle)
}

fn run_cancel_case(cancel_after_chunk: bool) -> (Value, Duration, String) {
    let _lock = ENV_LOCK.lock().unwrap();
    let captured: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let (port, server) = start_stalling_sse_server(Arc::clone(&captured));
    let _env = EnvGuard::set(&[
        ("LLM_BASE_URL", &format!("http://127.0.0.1:{port}/v1")),
        ("LLM_API_KEY", "test-key"),
    ]);
    let mut store = MemoryStore::new();
    let cancel = qagent_llm::CancelToken::new();
    let cancel_thread = {
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            cancel.cancel();
        })
    };
    let options = RunOptions::default()
        .with_model_value(json!(7))
        .with_cancel(cancel)
        .with_cancel_after_chunk(cancel_after_chunk)
        .with_client_options(ClientOptions {
            use_proxy: false,
            tls_trust_env: false,
            read_timeout: Duration::from_millis(250),
            ..ClientOptions::default()
        });
    let mut options = options;
    options.stream = true;
    let started = Instant::now();
    let result = run_research("测试", &mut store, options).expect("run");
    let elapsed = started.elapsed();
    cancel_thread.join().unwrap();
    server.join().unwrap();
    let request = String::from_utf8_lossy(&captured.lock().unwrap()).to_string();
    assert!(
        request.contains("\"model\":7"),
        "StreamRequest did not send the raw model value: {request:.400}"
    );
    (result, elapsed, request)
}

#[test]
fn cancel_after_chunk_false_cancels_promptly_during_stream() {
    let (result, elapsed, _) = run_cancel_case(false);
    assert_eq!(result["status"], "cancelled", "{}", result["report"]);
    let report = result["report"].as_str().unwrap();
    assert!(report.contains("用户取消，保留已完成工作。"), "{report}");
    assert!(
        elapsed < Duration::from_millis(700),
        "timely cancel took {elapsed:?}"
    );
}

#[test]
fn cancel_after_chunk_true_waits_for_next_chunk_then_read_timeout() {
    let (result, elapsed, _) = run_cancel_case(true);
    assert_eq!(result["status"], "partial", "{}", result["report"]);
    let report = result["report"].as_str().unwrap();
    assert!(report.contains("ReadTimeout"), "{report}");
    assert!(!report.contains("用户取消，保留已完成工作。"), "{report}");
    assert!(
        elapsed >= Duration::from_millis(200),
        "cancel_after_chunk must wait for the read timeout, took {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_millis(1500),
        "read timeout fired late: {elapsed:?}"
    );
}

#[test]
fn probe_tools_forwards_raw_model_values() {
    for model in [
        json!(7),
        json!(true),
        json!(1.5),
        json!(["m"]),
        json!({"a": 1}),
    ] {
        let client = ScriptedModelClient::new(vec![ScriptedResponse::message(&json!({
            "choices": [{
                "finish_reason": "stop",
                "message": {"content": null, "tool_calls": [{
                    "id": "call-0", "type": "function",
                    "function": {"name": "capability_probe",
                                 "arguments": "{\"token\": \"ok\"}"}
                }]}
            }]
        }))]);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime
            .block_on(probe_tools(&client, model.clone()))
            .unwrap_or_else(|error| panic!("probe failed for {model}: {error}"));
        let requests = client.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].model_value.as_ref(), Some(&model));
        assert_eq!(requests[0].to_json()["model"], model);
    }
    // String display-style call still works.
    let client = ScriptedModelClient::new(vec![ScriptedResponse::message(&json!({
        "choices": [{"finish_reason": "stop", "message": {"content": null,
            "tool_calls": [{"id": "c", "type": "function",
                "function": {"name": "capability_probe", "arguments": "{\"token\": \"ok\"}"}}]}}]
    }))]);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(probe_tools(&client, "fake")).unwrap();
    assert_eq!(client.requests()[0].to_json()["model"], "fake");
}
