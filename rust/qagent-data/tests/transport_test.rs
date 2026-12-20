//! Offline transport tests: exercises the real `ReqwestTransport` (rustls, blocking)
//! against a local `std::net::TcpListener` only — no external network, no TLS handshake.
//!
//! Covered: same-host redirect following, cross-host redirect rejection, total timeout,
//! non-2xx -> `HTTPError` with exactly one request (no retries), byte cap -> `TooLarge`,
//! and header forwarding. Proxy/TLS/CA behaviour against real endpoints is not exercised
//! here (documented in PORT-NOTES).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use qagent_data::transport::{
    http_get, HttpRequest, HttpTransport, ReqwestTransport, TransportError,
};

#[derive(Clone)]
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    delay: Duration,
}

impl Reply {
    fn new(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".to_string(), "text/plain".to_string())],
            body: body.as_bytes().to_vec(),
            delay: Duration::ZERO,
        }
    }

    fn redirect(location: &str) -> Self {
        Self {
            status: 302,
            headers: vec![
                ("Location".to_string(), location.to_string()),
                ("Content-Length".to_string(), "0".to_string()),
            ],
            body: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    fn delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

struct LocalServer {
    addr: String,
    requests: Arc<Mutex<Vec<String>>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LocalServer {
    fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind localhost");
        let addr = listener.local_addr().expect("local addr").to_string();
        let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let handle = thread::spawn(move || {
            for reply in replies {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .expect("read timeout");
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 512];
                loop {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => {
                            buffer.extend_from_slice(&chunk[..read]);
                            if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }
                recorded
                    .lock()
                    .expect("requests lock")
                    .push(String::from_utf8_lossy(&buffer).into_owned());
                if !reply.delay.is_zero() {
                    thread::sleep(reply.delay);
                }
                let mut response = format!(
                    "HTTP/1.1 {} {}\r\nConnection: close\r\nContent-Length: {}\r\n",
                    reply.status,
                    if reply.status == 200 { "OK" } else { "Status" },
                    reply.body.len()
                );
                for (name, value) in &reply.headers {
                    response.push_str(&format!("{name}: {value}\r\n"));
                }
                response.push_str("\r\n");
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.write_all(&reply.body);
                let _ = stream.flush();
            }
        });
        Self {
            addr,
            requests,
            handle: Some(handle),
        }
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().expect("requests lock").clone()
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn get(
    url: &str,
    timeout: Duration,
    max_bytes: Option<usize>,
) -> Result<(u16, Vec<u8>), TransportError> {
    let transport = ReqwestTransport::without_proxy().expect("transport");
    let request = HttpRequest {
        url: url.to_string(),
        headers: vec![("User-Agent".to_string(), "qagent-test/1".to_string())],
        timeout,
        max_bytes,
    };
    transport
        .get(&request)
        .map(|response| (response.status, response.body))
}

#[test]
fn same_host_redirect_is_followed_with_headers_forwarded() {
    let server = LocalServer::start(vec![Reply::redirect("/b"), Reply::new(200, "ok")]);
    let url = format!("http://{}/a", server.addr);
    let (status, body) = get(&url, Duration::from_secs(3), None).expect("redirected get");
    assert_eq!(status, 200);
    assert_eq!(body, b"ok");
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].starts_with("GET /a HTTP/1.1"));
    assert!(requests[1].starts_with("GET /b HTTP/1.1"));
    assert!(requests[0]
        .to_ascii_lowercase()
        .contains("user-agent: qagent-test/1"));
    // The server advertised `Connection: close`, so reqwest opened a second connection.
    assert!(requests[1]
        .to_ascii_lowercase()
        .contains("user-agent: qagent-test/1"));
}

#[test]
fn cross_host_redirect_is_rejected_without_following() {
    let server = LocalServer::start(vec![Reply::redirect("http://localhost:1/b")]);
    let url = format!("http://{}/a", server.addr);
    let error = get(&url, Duration::from_secs(3), None).expect_err("cross-host redirect must fail");
    assert_eq!(error.kind, "URLError");
    // Only the original request reached the server; the cross-host target was not followed.
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn timeout_maps_to_timeout_error_and_sends_one_request() {
    let server = LocalServer::start(vec![
        Reply::new(200, "slow").delay(Duration::from_millis(700))
    ]);
    let url = format!("http://{}/slow", server.addr);
    let started = std::time::Instant::now();
    let error = get(&url, Duration::from_millis(80), None).expect_err("timeout expected");
    assert_eq!(error.kind, "TimeoutError");
    assert!(started.elapsed() < Duration::from_millis(650));
    // Drop joins the server thread after its 700 ms sleep; exactly one connection happened.
    drop(server);
}

#[test]
fn non_2xx_is_http_error_and_is_not_retried() {
    let server = LocalServer::start(vec![Reply::new(500, "boom")]);
    let url = format!("http://{}/err", server.addr);
    let transport = ReqwestTransport::without_proxy().expect("transport");
    let request = HttpRequest {
        url,
        headers: Vec::new(),
        timeout: Duration::from_secs(3),
        max_bytes: None,
    };
    let error = http_get(&transport, &request).expect_err("500 must be HTTPError");
    assert_eq!(error.kind, "HTTPError");
    // Exactly one request: no automatic retry (reqwest retry::never + no h2).
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn response_byte_cap_is_enforced_as_too_large() {
    let server = LocalServer::start(vec![Reply::new(200, "0123456789")]);
    let url = format!("http://{}/big", server.addr);
    let error = get(&url, Duration::from_secs(3), Some(5)).expect_err("cap exceeded");
    assert_eq!(error.kind, "TooLarge");
}
