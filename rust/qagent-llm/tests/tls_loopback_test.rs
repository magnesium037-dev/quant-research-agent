//! TLS private-CA integration tests over a local `tokio-rustls` HTTP server.
//!
//! Mirrors `httpx.create_ssl_context` behavior verified against the Python original:
//! - `SSL_CERT_FILE` (or explicit `ClientOptions.ssl_cert_file`) replaces the built-in roots
//!   and trusts the self-signed test CA for both non-streaming and streaming requests;
//! - without the CA the TLS handshake fails → `APIConnectionError`;
//! - a missing CA file → `FileNotFoundError` at client construction; invalid PEM → `SSLError`;
//! - `SSL_CERT_DIR` (without a cert file) fails closed (OpenSSL hashed directories are not
//!   parsed) → `APIConnectionError`.
//!
//! The fixtures under `tests/fixtures/tls/` are synthetic self-signed test certificates for
//! `127.0.0.1` (no real service/key). No external network is used.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use qagent_llm::{ChatRequest, ClientConfig, ClientOptions, ProxyConfig, Redactor, StreamRequest};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::TlsAcceptor;

const CERT_DER: &[u8] = include_bytes!("fixtures/tls/cert.der");
const KEY_DER: &[u8] = include_bytes!("fixtures/tls/key.der");
const CERT_PEM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls/ca.pem");
const KEY: &str = "sk-tls-key-1234567890";

struct TlsServer {
    port: u16,
    handle: tokio::task::JoinHandle<()>,
    requests: Arc<AtomicUsize>,
    request_lines: Arc<Mutex<Vec<String>>>,
}

impl TlsServer {
    async fn start() -> Self {
        let cert = CertificateDer::from(CERT_DER.to_vec());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(KEY_DER.to_vec()));
        #[expect(
            deprecated,
            reason = "the crate enables only the ring provider; the post-quantum provider needs aws-lc-rs"
        )]
        let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(tokio_rustls::rustls::ALL_VERSIONS)
            .expect("protocol versions")
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .expect("server config");
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let requests = Arc::new(AtomicUsize::new(0));
        let counter = requests.clone();
        let request_lines = Arc::new(Mutex::new(Vec::new()));
        let lines = request_lines.clone();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let acceptor = acceptor.clone();
                let counter = counter.clone();
                let lines = lines.clone();
                tokio::spawn(async move {
                    let Ok(mut tls) = acceptor.accept(stream).await else {
                        return;
                    };
                    let mut buffer = Vec::new();
                    let mut temp = [0u8; 4096];
                    let header_end = loop {
                        if let Some(index) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                            break index + 4;
                        }
                        match tls.read(&mut temp).await {
                            Ok(0) | Err(_) => return,
                            Ok(read) => buffer.extend_from_slice(&temp[..read]),
                        }
                    };
                    let head = String::from_utf8_lossy(&buffer[..header_end]).to_string();
                    let length = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    let mut body = buffer[header_end..].to_vec();
                    while body.len() < length {
                        match tls.read(&mut temp).await {
                            Ok(0) | Err(_) => break,
                            Ok(read) => body.extend_from_slice(&temp[..read]),
                        }
                    }
                    counter.fetch_add(1, Ordering::SeqCst);
                    let request_line = head.lines().next().unwrap_or_default().to_string();
                    let request_path = request_line
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or_default()
                        .to_string();
                    lines.lock().unwrap().push(request_line);
                    // Scripted redirect for the HTTPS raw-path redirect test.
                    if request_path.starts_with("/v1/redirect") {
                        let response = "HTTP/1.1 302 Found\r\nLocation: /v1/%2e%2e/final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = tls.write_all(response.as_bytes()).await;
                        let _ = tls.flush().await;
                        return;
                    }
                    let request_text = String::from_utf8_lossy(&body);
                    let (content_type, payload): (&str, String) = if request_text
                        .contains("\"stream\":true")
                    {
                        (
                            "text/event-stream",
                            "data: {\"id\":\"c\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".to_string(),
                        )
                    } else {
                        (
                            "application/json",
                            r#"{"id":"c","object":"chat.completion","created":1,"model":"m","choices":[{"index":0,"message":{"role":"assistant","content":"hi"},"finish_reason":"stop"}]}"#.to_string(),
                        )
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                        payload.len()
                    );
                    let _ = tls.write_all(response.as_bytes()).await;
                    let _ = tls.flush().await;
                });
            }
        });
        Self {
            port,
            handle,
            requests,
            request_lines,
        }
    }

    fn base_url(&self) -> String {
        format!("https://127.0.0.1:{}/v1", self.port)
    }

    fn request_lines(&self) -> Vec<String> {
        self.request_lines.lock().unwrap().clone()
    }
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

fn options(cert_file: Option<&str>, cert_dir: Option<&str>) -> ClientOptions {
    ClientOptions {
        connect_timeout: Duration::from_secs(3),
        read_timeout: Duration::from_secs(3),
        use_proxy: false,
        redactor: Some(Redactor::new(KEY, "")),
        ssl_cert_file: cert_file.map(str::to_string),
        ssl_cert_dir: cert_dir.map(str::to_string),
        tls_trust_env: false,
        ..ClientOptions::default()
    }
}

fn config(server: &TlsServer) -> ClientConfig {
    ClientConfig::new(server.base_url(), "m", KEY, "test").expect("config")
}

#[tokio::test]
async fn tls_cert_file_trusts_private_ca_for_create_and_stream() {
    let server = TlsServer::start().await;
    let client = qagent_llm::client_from_config(config(&server), options(Some(CERT_PEM), None))
        .expect("tls client");
    let response = client
        .create(&ChatRequest::new("m", vec![qagent_llm::user_message("x")]))
        .await
        .expect("create over TLS");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(serde_json::json!("hi"))
    );
    let events = qagent_llm::NoopSink;
    let request = StreamRequest::new("m", vec![qagent_llm::user_message("x")], Some(vec![]));
    let message = client
        .streamed_message(&request, &events, &qagent_llm::CancelToken::new())
        .await
        .expect("stream over TLS");
    assert_eq!(message.content, "hi");
    assert_eq!(server.requests.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn tls_without_cert_file_fails_with_api_connection_error() {
    let server = TlsServer::start().await;
    let client = qagent_llm::client_from_config(config(&server), options(None, None))
        .expect("client construction does not connect");
    let error = client
        .create(&ChatRequest::new("m", vec![qagent_llm::user_message("x")]))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "APIConnectionError");
    assert_eq!(error.visible_text(), "APIConnectionError");
    assert!(!error.is_value_error());
}

#[tokio::test]
async fn tls_cert_file_missing_or_invalid_fails_at_client_construction() {
    let server = TlsServer::start().await;
    let missing = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls/nope.pem");
    let error = qagent_llm::client_from_config(config(&server), options(Some(missing), None))
        .err()
        .expect("missing cert file");
    assert_eq!(error.class(), "FileNotFoundError");
    assert!(!error.is_value_error());

    let invalid = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/tls/invalid.pem"
    );
    let error = qagent_llm::client_from_config(config(&server), options(Some(invalid), None))
        .err()
        .expect("invalid cert file");
    assert_eq!(error.class(), "SSLError");
    assert!(!error.is_value_error());
}

#[tokio::test]
async fn tls_cert_dir_fails_closed_without_hashed_open_ssl_lookup() {
    let server = TlsServer::start().await;
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls");
    // Python: client_from_env succeeds; the unhashed directory does not trust the cert →
    // request fails with APIConnectionError. This port fails closed identically.
    let client = qagent_llm::client_from_config(config(&server), options(None, Some(dir)))
        .expect("client construction");
    let error = client
        .create(&ChatRequest::new("m", vec![qagent_llm::user_message("x")]))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "APIConnectionError");
}

#[tokio::test]
async fn tls_cert_dir_hashed_entries_are_trusted_and_cert_file_dir_is_permission_error() {
    let server = TlsServer::start().await;
    let dir = std::env::temp_dir().join(format!("qagent-llm-tls-hash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp hash dir");
    // OpenSSL hashed CA directory: `<subject_hash>.<n>` (2bf68920.0 for the fixture CA).
    std::fs::copy(CERT_PEM, dir.join("2bf68920.0")).expect("copy ca");
    // Unrelated files (including a non-hash PEM and a corrupt hash entry) are ignored, as
    // OpenSSL/Python ignore them during capath lookups.
    std::fs::copy(CERT_PEM, dir.join("ca.pem")).expect("copy unhashed");
    std::fs::write(dir.join("deadbeef.0"), b"not a certificate").expect("bad hash file");
    let dir_text = dir.to_str().expect("utf8 dir");
    let client = qagent_llm::client_from_config(config(&server), options(None, Some(dir_text)))
        .expect("tls client with hashed CA dir");
    let response = client
        .create(&ChatRequest::new("m", vec![qagent_llm::user_message("x")]))
        .await
        .expect("create over TLS via SSL_CERT_DIR hash entry");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(serde_json::json!("hi"))
    );

    // `SSL_CERT_FILE=<directory>`: Python `ssl.create_default_context(cafile=dir)` raises
    // PermissionError at client construction (not FileNotFoundError).
    let error = qagent_llm::client_from_config(config(&server), options(Some(dir_text), None))
        .err()
        .expect("directory as cert file");
    assert_eq!(error.class(), "PermissionError");
    assert!(!error.is_value_error());

    // REVIEW-3/4 P2-3: a valid CA stored under a hash name that does not match its OpenSSL
    // subject hash (`2bf68920`) is not trusted, matching OpenSSL `capath` lookup. Python
    // trusts `2bf68920.0` and rejects e.g. `deadbeef.0` for the same certificate.
    let wrong_hash_dir =
        std::env::temp_dir().join(format!("qagent-llm-tls-wrong-hash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wrong_hash_dir);
    std::fs::create_dir_all(&wrong_hash_dir).expect("temp wrong hash dir");
    std::fs::copy(CERT_PEM, wrong_hash_dir.join("deadbeef.0")).expect("copy ca under wrong hash");
    let wrong_text = wrong_hash_dir.to_str().expect("utf8 dir");
    let client = qagent_llm::client_from_config(config(&server), options(None, Some(wrong_text)))
        .expect("client with mismatched hash dir");
    let error = client
        .create(&ChatRequest::new("m", vec![qagent_llm::user_message("x")]))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "APIConnectionError");
    let _ = std::fs::remove_dir_all(&wrong_hash_dir);

    // Missing directory / plain file as `SSL_CERT_DIR` stay fail-closed (no trusted roots).
    let missing = dir.join("missing").to_string_lossy().into_owned();
    let client = qagent_llm::client_from_config(config(&server), options(None, Some(&missing)))
        .expect("missing dir construction");
    let error = client
        .create(&ChatRequest::new("m", vec![qagent_llm::user_message("x")]))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "APIConnectionError");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Own TLS `ClientConfig` with the fixture CA as the only root (analogous to `SSL_CERT_FILE`).
fn raw_tls_options(cert_file: Option<&str>, proxy: Option<ProxyConfig>) -> ClientOptions {
    let mut options = options(cert_file, None);
    if proxy.is_some() {
        options.use_proxy = true;
    }
    options.proxy = proxy;
    options
}

#[tokio::test]
async fn tls_raw_path_preserves_percent_dot_segments_and_backslashes() {
    // (a) HTTPS base URL containing `%2e%2e`: the request line must stay verbatim, like httpx.
    let server = TlsServer::start().await;
    let base = format!("https://127.0.0.1:{}/v1/%2e%2e/final", server.port);
    let config = ClientConfig::new(&base, "m", KEY, "test").expect("config");
    let client = qagent_llm::client_from_config(config, raw_tls_options(Some(CERT_PEM), None))
        .expect("tls raw client");
    let response = client
        .create(&ChatRequest::new("m", vec![qagent_llm::user_message("x")]))
        .await
        .expect("raw HTTPS create with %2e%2e");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(serde_json::json!("hi"))
    );
    assert_eq!(
        server.request_lines(),
        vec!["POST /v1/%2e%2e/final/chat/completions HTTP/1.1"]
    );

    // (b) HTTPS base URL containing a literal backslash.
    let server = TlsServer::start().await;
    let base = format!("https://127.0.0.1:{}/v1\\final", server.port);
    let config = ClientConfig::new(&base, "m", KEY, "test").expect("config");
    let client = qagent_llm::client_from_config(config, raw_tls_options(Some(CERT_PEM), None))
        .expect("tls raw client");
    let response = client
        .create(&ChatRequest::new("m", vec![qagent_llm::user_message("x")]))
        .await
        .expect("raw HTTPS create with backslash");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(serde_json::json!("hi"))
    );
    assert_eq!(
        server.request_lines(),
        vec!["POST /v1\\final/chat/completions HTTP/1.1"]
    );

    // (c) Normal HTTPS hop redirecting to a raw path: the 302 Location is resolved and the
    // second hop is a raw TLS GET with the `%2e%2e` target intact.
    let server = TlsServer::start().await;
    let base = format!("https://127.0.0.1:{}/v1/redirect", server.port);
    let config = ClientConfig::new(&base, "m", KEY, "test").expect("config");
    let client = qagent_llm::client_from_config(config, raw_tls_options(Some(CERT_PEM), None))
        .expect("tls raw client");
    let response = client
        .create(&ChatRequest::new("m", vec![qagent_llm::user_message("x")]))
        .await
        .expect("raw HTTPS redirect");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(serde_json::json!("hi"))
    );
    assert_eq!(
        server.request_lines(),
        vec![
            "POST /v1/redirect/chat/completions HTTP/1.1",
            "GET /v1/%2e%2e/final HTTP/1.1"
        ]
    );

    // (d) Without the private CA the raw HTTPS hop fails the TLS handshake and maps to
    // APIConnectionError (same trust roots/error mapping as the reqwest path).
    let server = TlsServer::start().await;
    let base = format!("https://127.0.0.1:{}/v1/%2e%2e/final", server.port);
    let config = ClientConfig::new(&base, "m", KEY, "test").expect("config");
    let client = qagent_llm::client_from_config(config, raw_tls_options(None, None))
        .expect("client construction");
    let error = client
        .create(&ChatRequest::new("m", vec![qagent_llm::user_message("x")]))
        .await
        .unwrap_err();
    assert_eq!(error.class(), "APIConnectionError");
    assert!(server.request_lines().is_empty());
}

async fn start_connect_proxy(
    captured: Arc<Mutex<Vec<String>>>,
) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("proxy bind");
    let port = listener.local_addr().expect("proxy addr").port();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut client, _)) = listener.accept().await else {
                break;
            };
            let captured = captured.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buffer = [0u8; 1024];
                loop {
                    match client.read(&mut buffer).await {
                        Ok(0) | Err(_) => return,
                        Ok(read) => {
                            head.extend_from_slice(&buffer[..read]);
                            if head.windows(4).any(|window| window == b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }
                let text = String::from_utf8_lossy(&head).to_string();
                captured.lock().unwrap().push(text.clone());
                let authority = text
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or_default()
                    .to_string();
                if !text.starts_with("CONNECT ") {
                    return;
                }
                match tokio::net::TcpStream::connect(&authority).await {
                    Ok(mut upstream) => {
                        let _ = client
                            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                            .await;
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                    }
                    Err(_) => {
                        let _ = client
                            .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                            .await;
                    }
                }
            });
        }
    });
    (port, handle)
}

#[tokio::test]
async fn tls_raw_path_uses_connect_proxy_and_respects_no_proxy() {
    let server = TlsServer::start().await;
    let connects: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let (proxy_port, proxy_handle) = start_connect_proxy(connects.clone()).await;
    let base = format!("https://127.0.0.1:{}/v1/%2e%2e/final", server.port);
    let proxy = ProxyConfig {
        http: None,
        https: Some(format!("http://user:pass@127.0.0.1:{proxy_port}")),
        all: None,
        no_proxy: None,
    };
    let config = ClientConfig::new(&base, "m", KEY, "test").expect("config");
    let client =
        qagent_llm::client_from_config(config, raw_tls_options(Some(CERT_PEM), Some(proxy)))
            .expect("tls proxy client");
    let response = client
        .create(&ChatRequest::new("m", vec![qagent_llm::user_message("x")]))
        .await
        .expect("raw HTTPS through CONNECT proxy");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(serde_json::json!("hi"))
    );
    {
        let recorded = connects.lock().unwrap().clone();
        assert_eq!(recorded.len(), 1, "expected one CONNECT request");
        let connect = &recorded[0];
        assert!(
            connect.starts_with(&format!("CONNECT 127.0.0.1:{} HTTP/1.1\r\n", server.port)),
            "CONNECT line was {connect:?}"
        );
        assert!(connect.contains(&format!("Host: 127.0.0.1:{}", server.port)));
        assert!(connect.contains("Accept: */*"));
        assert!(connect.contains("Proxy-Authorization: Basic dXNlcjpwYXNz"));
        // The origin request inside the tunnel keeps the raw path and carries no
        // Proxy-Authorization (that belongs to the CONNECT request only).
        assert_eq!(
            server.request_lines(),
            vec!["POST /v1/%2e%2e/final/chat/completions HTTP/1.1"]
        );
    }

    // NO_PROXY=127.0.0.1: the raw HTTPS hop goes direct (no CONNECT); proxy stays untouched.
    let direct = ProxyConfig {
        http: None,
        https: Some(format!("http://127.0.0.1:{proxy_port}")),
        all: None,
        no_proxy: Some("127.0.0.1".to_string()),
    };
    let config = ClientConfig::new(&base, "m", KEY, "test").expect("config");
    let client =
        qagent_llm::client_from_config(config, raw_tls_options(Some(CERT_PEM), Some(direct)))
            .expect("tls direct client");
    let response = client
        .create(&ChatRequest::new("m", vec![qagent_llm::user_message("x")]))
        .await
        .expect("raw HTTPS direct with NO_PROXY");
    assert_eq!(
        response.first_choice().unwrap().message.content,
        Some(serde_json::json!("hi"))
    );
    assert_eq!(
        connects.lock().unwrap().len(),
        1,
        "NO_PROXY must bypass CONNECT"
    );
    assert_eq!(
        server.request_lines(),
        vec![
            "POST /v1/%2e%2e/final/chat/completions HTTP/1.1",
            "POST /v1/%2e%2e/final/chat/completions HTTP/1.1"
        ]
    );
    proxy_handle.abort();
}
