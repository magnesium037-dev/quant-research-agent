//! Offline remote-material fixture seam: the optional `materials` block of the app fixture.
//!
//! When `QAGENT_APP_FIXTURE` contains `"materials": {"port": ..., "responses": {...}}`, the
//! `ask`/`chat` dispatcher gets a [`MaterialReader`](qagent_agent::dispatch::MaterialReader)
//! backed by a real [`qagent_materials::Materials`] instance configured with
//! `IpPolicy::allow_loopback_for_tests()` and a resolver that maps every hostname to
//! `127.0.0.1`. A loopback-only HTTP/1.1 server in this module serves the fixture's
//! `materials.responses` routes, so the real `_fetch`/`_parse` code runs (redirect loop,
//! Content-Length/Content-Encoding checks, 10 MB stream limit, HTML/PDF parsing) without
//! any external network. Model-facing URLs therefore look like
//! `http://materials.fixture.test:<port>/path`.
//!
//! Production never reads a fixture (`QAGENT_APP_FIXTURE` unset): the dispatcher keeps the
//! `qagent_materials::read_material` default and no listener is bound. The schema is
//! documented in `rust/app/PORT-NOTES.md` ("Offline remote-material fixture seam").
//!
//! This module is fixture/test-only, like `fixture.rs`: it is inert unless a fixture with a
//! `materials` object is loaded.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use qagent_agent::dispatch::MaterialReader;
use qagent_materials::texts::ERR_NETWORK;
use qagent_materials::{
    IpPolicy, Limits, MaterialDocument, MaterialError, Materials, Options, Resolver, TlsMode,
};
use serde_json::Value;

/// Largest material body a fixture may materialize (`body`/`body_hex`/`body_repeat`).
/// Far above the 10 MiB `_fetch`/`_parse` limit the C10 cases exercise.
const MAX_FIXTURE_BODY_BYTES: u64 = 64 * 1024 * 1024;
/// Largest `chunk_size`/`chunk_delay_ms`/`delay_ms`/`chunk_delay_ms` accepted.
const MAX_CHUNK_SIZE: u64 = 1024 * 1024;
const MAX_DELAY_MS: u64 = 60_000;
const DEFAULT_CHUNK_SIZE: usize = 65_536;
const MAX_REQUEST_HEAD_BYTES: usize = 65_536;

/// Parsed `materials` fixture block.
#[derive(Debug, Clone)]
pub struct MaterialFixtureSpec {
    /// Loopback listener port. Fixture URLs must use this port (and `http://`).
    pub port: u16,
    /// Request path (+ query) → response, built from `responses` keyed by full URL.
    pub routes: BTreeMap<String, MaterialResponse>,
}

/// One scripted HTTP response served by the loopback fixture listener.
#[derive(Debug, Clone)]
pub struct MaterialResponse {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub chunked: bool,
    pub chunk_size: usize,
    pub chunk_delay_ms: u64,
    pub omit_content_length: bool,
    pub delay_ms: u64,
}

/// Parse the `materials` object of an app fixture.
///
/// `responses` maps full fixture URLs (`http://<host>:<port>/path[?query]`) to response
/// objects; the listener routes by request path+query, so any hostname works as long as the
/// port matches `materials.port`. The response fields are:
///
/// - `status` (100..=599, default 200), `reason` (optional ASCII phrase);
/// - `headers` (object name→ASCII value; `Content-Type`, `Content-Length`, `Content-Encoding`,
///   `Location`, ...; `Transfer-Encoding`/`Connection` are owned by the server);
/// - exactly one of `body` (UTF-8 text), `body_hex` (hex bytes) or
///   `body_repeat` (`{"text": "...", "count": N}`) or none (empty body);
/// - `chunked` (send `Transfer-Encoding: chunked` with `chunk_size`, default 65536);
/// - `omit_content_length` (no framing header; body ends at connection close);
/// - `chunk_delay_ms` (sleep between chunks), `delay_ms` (sleep before the response head).
pub fn parse_material_spec(value: &Value) -> Result<MaterialFixtureSpec, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "materials 须为对象".to_string())?;
    if let Some(key) = obj
        .keys()
        .find(|key| !matches!(key.as_str(), "port" | "responses"))
    {
        return Err(format!("materials 未知字段: {key}"));
    }
    let port = obj
        .get("port")
        .and_then(Value::as_u64)
        .filter(|port| (1..=65535).contains(port))
        .ok_or_else(|| "materials.port 须为 1..65535 的整数".to_string())? as u16;
    let responses = obj
        .get("responses")
        .and_then(Value::as_object)
        .filter(|map| !map.is_empty())
        .ok_or_else(|| "materials.responses 须为非空对象（URL→响应）".to_string())?;
    let mut routes = BTreeMap::new();
    for (url, raw) in responses {
        let route = material_route(url, port)
            .map_err(|message| format!("materials.responses[{url}]: {message}"))?;
        let response = parse_material_response(raw)
            .map_err(|message| format!("materials.responses[{url}]: {message}"))?;
        if routes.insert(route.clone(), response).is_some() {
            return Err(format!("materials.responses 存在重复路径: {route}"));
        }
    }
    Ok(MaterialFixtureSpec { port, routes })
}

/// Route key (path + query) for a fixture URL; validates the URL shape the loopback fetch
/// path requires (`http://`, host present, no credentials/fragment, `materials.port`).
fn material_route(url: &str, port: u16) -> Result<String, String> {
    let parsed = url::Url::parse(url).map_err(|error| format!("无效 URL: {error}"))?;
    if parsed.scheme() != "http" {
        return Err("仅支持 http:// 夹具 URL（夹具监听不提供 TLS）".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("URL 缺少主机".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some_and(|value| !value.is_empty()) {
        return Err("URL 不得包含凭据".to_string());
    }
    if parsed.fragment().is_some() {
        return Err("URL 不得包含片段".to_string());
    }
    if parsed.port_or_known_default() != Some(port) {
        return Err(format!("URL 端口须等于 materials.port={port}"));
    }
    let mut target = parsed.path().to_owned();
    if target.is_empty() {
        target.push('/');
    }
    if let Some(query) = parsed.query() {
        target.push('?');
        target.push_str(query);
    }
    Ok(target)
}

fn parse_material_response(value: &Value) -> Result<MaterialResponse, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "响应须为对象".to_string())?;
    const FIELDS: [&str; 11] = [
        "status",
        "reason",
        "headers",
        "body",
        "body_hex",
        "body_repeat",
        "chunked",
        "chunk_size",
        "chunk_delay_ms",
        "omit_content_length",
        "delay_ms",
    ];
    if let Some(key) = obj.keys().find(|key| !FIELDS.contains(&key.as_str())) {
        return Err(format!("响应未知字段: {key}"));
    }
    let status = match obj.get("status") {
        None | Some(Value::Null) => 200,
        Some(value) => value
            .as_u64()
            .filter(|status| (100..=599).contains(status))
            .ok_or_else(|| "status 须为 100..599 的整数".to_string())?
            as u16,
    };
    let reason = match obj.get("reason") {
        None | Some(Value::Null) => default_reason(status).to_string(),
        Some(value) => {
            let text = value
                .as_str()
                .ok_or_else(|| "reason 须为字符串".to_string())?;
            if text.is_empty() || text.bytes().any(|byte| !(0x20..=0x7e).contains(&byte)) {
                return Err("reason 须为非空可打印 ASCII".to_string());
            }
            text.to_string()
        }
    };
    let mut headers = Vec::new();
    match obj.get("headers") {
        None | Some(Value::Null) => {}
        Some(Value::Object(map)) => {
            for (name, raw) in map {
                let text = raw
                    .as_str()
                    .ok_or_else(|| format!("headers.{name} 须为字符串"))?;
                validate_header(name, text)?;
                headers.push((name.clone(), text.to_string()));
            }
        }
        Some(_) => return Err("headers 须为 名称→字符串 的对象".to_string()),
    }
    let lower: Vec<String> = headers
        .iter()
        .map(|(name, _)| name.to_ascii_lowercase())
        .collect();
    if lower.iter().any(|name| name == "transfer-encoding") {
        return Err("headers 不得包含 Transfer-Encoding（使用 chunked 字段）".to_string());
    }
    if lower.iter().any(|name| name == "connection") {
        return Err("headers 不得包含 Connection（服务器固定 Connection: close）".to_string());
    }
    let has_content_length = lower.iter().any(|name| name == "content-length");
    let body = parse_material_body(obj)?;
    let chunked = bool_field(obj, "chunked")?;
    let omit_content_length = bool_field(obj, "omit_content_length")?;
    let chunk_size = integer_field(
        obj,
        "chunk_size",
        DEFAULT_CHUNK_SIZE as u64,
        1,
        MAX_CHUNK_SIZE,
    )?;
    let chunk_delay_ms = integer_field(obj, "chunk_delay_ms", 0, 0, MAX_DELAY_MS)?;
    let delay_ms = integer_field(obj, "delay_ms", 0, 0, MAX_DELAY_MS)?;
    if chunked && omit_content_length {
        return Err("chunked 与 omit_content_length 不能同时为 true".to_string());
    }
    if chunked && has_content_length {
        return Err("chunked 与 headers.Content-Length 不能同时使用".to_string());
    }
    if omit_content_length && has_content_length {
        return Err("omit_content_length 与 headers.Content-Length 不能同时使用".to_string());
    }
    Ok(MaterialResponse {
        status,
        reason,
        headers,
        body,
        chunked,
        chunk_size: chunk_size as usize,
        chunk_delay_ms,
        omit_content_length,
        delay_ms,
    })
}

fn validate_header(name: &str, value: &str) -> Result<(), String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
    {
        return Err(format!("非法 header 名称: {name:?}"));
    }
    if value.bytes().any(|byte| !(0x20..=0x7e).contains(&byte)) {
        return Err(format!(
            "headers.{name} 须为可打印 ASCII（不得含 CR/LF/非 ASCII）"
        ));
    }
    Ok(())
}

fn bool_field(obj: &serde_json::Map<String, Value>, name: &str) -> Result<bool, String> {
    match obj.get(name) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(format!("{name} 须为布尔值")),
    }
}

fn integer_field(
    obj: &serde_json::Map<String, Value>,
    name: &str,
    default: u64,
    min: u64,
    max: u64,
) -> Result<u64, String> {
    match obj.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => value
            .as_u64()
            .filter(|number| (min..=max).contains(number))
            .ok_or_else(|| format!("{name} 须为 {min}..={max} 的整数")),
    }
}

fn parse_material_body(obj: &serde_json::Map<String, Value>) -> Result<Vec<u8>, String> {
    let present: Vec<&str> = ["body", "body_hex", "body_repeat"]
        .into_iter()
        .filter(|key| obj.get(*key).is_some_and(|value| !value.is_null()))
        .collect();
    if present.len() > 1 {
        return Err(format!(
            "响应只能设置 body/body_hex/body_repeat 之一: {}",
            present.join(",")
        ));
    }
    match present.first().copied() {
        None => Ok(Vec::new()),
        Some("body") => {
            let text = obj
                .get("body")
                .and_then(Value::as_str)
                .ok_or_else(|| "body 须为字符串".to_string())?;
            if text.len() as u64 > MAX_FIXTURE_BODY_BYTES {
                return Err(format!("body 超过 {MAX_FIXTURE_BODY_BYTES} 字节上限"));
            }
            Ok(text.as_bytes().to_vec())
        }
        Some("body_hex") => {
            let hex = obj
                .get("body_hex")
                .and_then(Value::as_str)
                .ok_or_else(|| "body_hex 须为字符串".to_string())?;
            decode_hex_body(hex)
        }
        Some("body_repeat") => {
            let spec = obj
                .get("body_repeat")
                .and_then(Value::as_object)
                .ok_or_else(|| "body_repeat 须为 {text,count} 对象".to_string())?;
            if let Some(key) = spec
                .keys()
                .find(|key| !matches!(key.as_str(), "text" | "count"))
            {
                return Err(format!("body_repeat 未知字段: {key}"));
            }
            let text = spec
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "body_repeat.text 须为字符串".to_string())?;
            let count = spec
                .get("count")
                .and_then(Value::as_u64)
                .ok_or_else(|| "body_repeat.count 须为非负整数".to_string())?;
            let size = (text.len() as u64)
                .checked_mul(count)
                .ok_or_else(|| "body_repeat 大小溢出".to_string())?;
            if size > MAX_FIXTURE_BODY_BYTES {
                return Err(format!(
                    "body_repeat 超过 {MAX_FIXTURE_BODY_BYTES} 字节上限"
                ));
            }
            let mut body = Vec::with_capacity(size as usize);
            for _ in 0..count {
                body.extend_from_slice(text.as_bytes());
            }
            Ok(body)
        }
        Some(_) => unreachable!("body fields are statically known"),
    }
}

fn decode_hex_body(hex: &str) -> Result<Vec<u8>, String> {
    if hex.len() as u64 > MAX_FIXTURE_BODY_BYTES * 2 {
        return Err(format!("body_hex 超过 {MAX_FIXTURE_BODY_BYTES} 字节上限"));
    }
    if !hex.len().is_multiple_of(2) || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("body_hex 须为偶数长度的十六进制文本".to_string());
    }
    let raw = hex.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    for index in (0..raw.len()).step_by(2) {
        let pair = std::str::from_utf8(&raw[index..index + 2]).map_err(|e| e.to_string())?;
        let byte = u8::from_str_radix(pair, 16).map_err(|e| e.to_string())?;
        bytes.push(byte);
    }
    Ok(bytes)
}

fn default_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Status",
    }
}

/// Loopback-only HTTP/1.1 listener serving one fixture `materials.responses` table.
///
/// One request per connection (`Connection: close`); requests are read until the blank
/// line, routed by request target (path+query), and answered synchronously on the accept
/// thread. Dropping the server sets the stop flag, wakes the blocking `accept` with a
/// loopback connect, and joins the accept thread.
pub struct MaterialServer {
    port: u16,
    stop: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl MaterialServer {
    fn start(spec: &MaterialFixtureSpec) -> Result<Self, String> {
        // Retry AddrInUse briefly: a previous fixture run's loopback connections may still be
        // in TIME_WAIT on Windows when the same port is reused by the next case.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let listener = loop {
            match TcpListener::bind((Ipv4Addr::LOCALHOST, spec.port)) {
                Ok(listener) => break listener,
                Err(error)
                    if error.kind() == std::io::ErrorKind::AddrInUse
                        && std::time::Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(error) => {
                    return Err(format!("无法监听 127.0.0.1:{}: {error}", spec.port));
                }
            }
        };
        let routes = Arc::new(spec.routes.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let handle = thread::Builder::new()
            .name(format!("material-fixture-{}", spec.port))
            .spawn(move || {
                for incoming in listener.incoming() {
                    let Ok(stream) = incoming else { break };
                    if thread_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    handle_connection(stream, &routes);
                }
            })
            .map_err(|error| format!("无法启动材料夹具监听线程: {error}"))?;
        Ok(Self {
            port: spec.port,
            stop,
            handle: Mutex::new(Some(handle)),
        })
    }
}

impl Drop for MaterialServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the blocking accept; the accept loop sees the stop flag and exits.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        if let Some(handle) = self.handle.lock().ok().and_then(|mut guard| guard.take()) {
            let _ = handle.join();
        }
    }
}

fn handle_connection(mut stream: TcpStream, routes: &BTreeMap<String, MaterialResponse>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let mut request = Vec::new();
    let mut buffer = [0u8; 1024];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                request.extend_from_slice(&buffer[..count]);
                if request.windows(4).any(|window| window == b"\r\n\r\n")
                    || request.len() >= MAX_REQUEST_HEAD_BYTES
                {
                    break;
                }
            }
            Err(_) => return,
        }
    }
    let head = String::from_utf8_lossy(&request);
    let target = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/");
    let fallback = not_found_response();
    let response = routes.get(target).unwrap_or(&fallback);
    if response.delay_ms > 0 {
        thread::sleep(Duration::from_millis(response.delay_ms));
    }
    if stream.write_all(&render_head(response)).is_err() {
        return;
    }
    let body = &response.body;
    if response.chunked {
        let chunk_size = response.chunk_size.max(1);
        for chunk in body.chunks(chunk_size) {
            let mut framed = format!("{:x}\r\n", chunk.len()).into_bytes();
            framed.extend_from_slice(chunk);
            framed.extend_from_slice(b"\r\n");
            if stream.write_all(&framed).is_err() {
                return;
            }
            if response.chunk_delay_ms > 0 {
                thread::sleep(Duration::from_millis(response.chunk_delay_ms));
            }
        }
        let _ = stream.write_all(b"0\r\n\r\n");
    } else if !body.is_empty() {
        if response.chunk_delay_ms > 0 {
            for chunk in body.chunks(response.chunk_size.max(1)) {
                if stream.write_all(chunk).is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(response.chunk_delay_ms));
            }
        } else if stream.write_all(body).is_err() {
            return;
        }
    }
    let _ = stream.flush();
}

fn render_head(response: &MaterialResponse) -> Vec<u8> {
    let mut head = format!("HTTP/1.1 {} {}\r\n", response.status, response.reason);
    let mut has_content_length = false;
    for (name, value) in &response.headers {
        if name.eq_ignore_ascii_case("content-length") {
            has_content_length = true;
        }
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    if response.chunked {
        head.push_str("Transfer-Encoding: chunked\r\n");
    } else if !has_content_length && !response.omit_content_length {
        head.push_str(&format!("Content-Length: {}\r\n", response.body.len()));
    }
    head.push_str("Connection: close\r\n\r\n");
    head.into_bytes()
}

fn not_found_response() -> MaterialResponse {
    MaterialResponse {
        status: 404,
        reason: "Not Found".to_string(),
        headers: vec![(
            "Content-Type".to_string(),
            "text/plain; charset=utf-8".to_string(),
        )],
        body: b"fixture: no response for requested path".to_vec(),
        chunked: false,
        chunk_size: DEFAULT_CHUNK_SIZE,
        chunk_delay_ms: 0,
        omit_content_length: false,
        delay_ms: 0,
    }
}

/// Fixture `MaterialReader`: owns the loopback server and a `Materials` configured with
/// the loopback-for-tests policy and a resolver mapping every hostname to `127.0.0.1`.
/// All calls run the real `qagent-materials` fetch/parse path.
pub struct MaterialFixtureReader {
    _server: MaterialServer,
    materials: Materials,
    port: u16,
}

impl MaterialFixtureReader {
    pub fn start(spec: &MaterialFixtureSpec) -> Result<Self, String> {
        let server = MaterialServer::start(spec)?;
        let options = Options {
            limits: Limits::default(),
            policy: IpPolicy::allow_loopback_for_tests(),
            resolver: Arc::new(FixtureResolver { port: spec.port }),
            tls: TlsMode::Platform,
        };
        Ok(Self {
            _server: server,
            materials: Materials::with_options(options),
            port: spec.port,
        })
    }
}

impl MaterialReader for MaterialFixtureReader {
    fn read_material(
        &self,
        location: &str,
        allowed_files: &[PathBuf],
    ) -> Result<MaterialDocument, MaterialError> {
        // The fixture listener only speaks plain HTTP on `materials.port`. Keep fixture mode
        // offline and parity-safe for tool-call URLs that point elsewhere: the original's
        // fake worker refuses them with the same network-error message instead of letting
        // an arbitrary loopback port be contacted.
        let remote = location.starts_with("http://") || location.starts_with("https://");
        if remote
            && let Ok(parsed) = url::Url::parse(location)
            && parsed.username().is_empty()
            && parsed.password().is_none()
        {
            // Only IPv4 loopback literals are served by the fixture listener; any other IP
            // literal (public or private) or HTTPS is refused without touching the network.
            let literal_ok = match parsed.host() {
                Some(url::Host::Ipv4(v4)) => v4 == Ipv4Addr::LOCALHOST,
                Some(url::Host::Ipv6(_)) => false,
                _ => true,
            };
            if location.starts_with("https://")
                || parsed.port_or_known_default() != Some(self.port)
                || !literal_ok
            {
                return Err(MaterialError::value(ERR_NETWORK));
            }
        }
        self.materials
            .read_material_blocking(location, allowed_files)
    }
}

/// Fixture DNS: every hostname resolves to loopback on `materials.port`; the fixture
/// listener routes by request path, so fixture URLs never touch system DNS. A redirect hop
/// to another port fails like a network error without connecting anywhere.
struct FixtureResolver {
    port: u16,
}

impl Resolver for FixtureResolver {
    fn resolve(&self, _host: &str, port: u16) -> Result<Vec<IpAddr>, MaterialError> {
        if port != self.port {
            return Err(MaterialError::value(ERR_NETWORK));
        }
        Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qagent_materials::ErrorKind;
    use qagent_materials::texts::{ERR_ENCODING, ERR_NETWORK, ERR_REDIRECT, ERR_SIZE};
    use serde_json::json;

    fn free_port() -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.local_addr().unwrap().port()
    }

    fn spec(port: u16, responses: Value) -> MaterialFixtureSpec {
        parse_material_spec(&json!({"port": port, "responses": responses})).unwrap()
    }

    #[test]
    fn parse_spec_validates_urls_bodies_and_headers() {
        let port = free_port();
        let parsed = spec(
            port,
            json!({
                format!("http://material.test:{port}/txt"): {
                    "headers": {"Content-Type": "text/plain"},
                    "body": "first\n\nsecond"
                },
                format!("http://material.test:{port}/bin?x=1"): {"body_hex": "00ff"},
                format!("http://material.test:{port}/rep"): {"body_repeat": {"text": "ab", "count": 3}},
                format!("http://material.test:{port}"): {"status": 204}
            }),
        );
        assert_eq!(parsed.port, port);
        assert!(parsed.routes.contains_key("/txt"));
        assert!(parsed.routes.contains_key("/bin?x=1"));
        assert_eq!(parsed.routes["/rep"].body, b"ababab");
        assert_eq!(parsed.routes["/"].status, 204);

        let error = |value: Value| parse_material_spec(&value).unwrap_err();
        assert!(error(json!({"port": 0, "responses": {}})).contains("port"));
        assert!(error(json!({"port": port, "responses": {}})).contains("responses"));
        assert!(
            error(
                json!({"port": port, "responses": {format!("https://material.test:{port}/x"): {}}})
            )
            .contains("http://")
        );
        assert!(error(json!({"port": port, "responses": {format!("http://material.test:{}/x", port + 1): {}}}))
            .contains("端口"));
        assert!(error(json!({"port": port, "responses": {
            format!("http://material.test:{port}/x"): {"headers": {"X-A": "a\r\nInjected: 1"}, "body": "x"}
        }}))
        .contains("ASCII"));
        assert!(error(json!({"port": port, "responses": {
            format!("http://material.test:{port}/x"): {"chunked": true, "omit_content_length": true}
        }}))
        .contains("omit_content_length"));
        assert!(error(json!({"port": port, "responses": {
            format!("http://material.test:{port}/x"): {"headers": {"Content-Length": "1"}, "chunked": true}
        }}))
        .contains("Content-Length"));
        assert!(
            error(json!({"port": port, "responses": {
                format!("http://material.test:{port}/x"): {"body": "a", "body_hex": "61"}
            }}))
            .contains("body/body_hex/body_repeat")
        );
        assert!(error(json!({"port": port, "responses": {
            format!("http://material.test:{port}/x"): {"body_repeat": {"text": "a", "count": MAX_FIXTURE_BODY_BYTES + 1}}
        }}))
        .contains("64"));
        assert!(error(json!({"port": port, "responses": {
            format!("http://material.test:{port}/x"): {"headers": {"Transfer-Encoding": "chunked"}}
        }}))
        .contains("Transfer-Encoding"));
        assert!(
            error(json!({"port": port, "responses": {
                format!("http://material.test:{port}/x"): {"status": 99}
            }}))
            .contains("status")
        );
    }

    #[test]
    fn fixture_reader_runs_real_fetch_and_parse_against_loopback_server() {
        let port = free_port();
        let base = format!("http://materials.fixture.test:{port}");
        let large_body = "x".repeat(10 * 1024 * 1024 + 1);
        let spec = spec(
            port,
            json!({
                format!("{base}/note.txt"): {"headers": {"Content-Type": "text/plain"}, "body": "First paragraph.\n\nSecond paragraph."},
                format!("{base}/page.html"): {"headers": {"Content-Type": "text/html"}, "body": "<html><head><title>Fixture Page</title></head><body><article><p>One</p><p>Two</p></article></body></html>"},
                format!("{base}/gzip.txt"): {"headers": {"Content-Type": "text/plain", "Content-Encoding": "gzip"}, "body": "compressed?"},
                format!("{base}/too-large-cl.txt"): {"headers": {"Content-Type": "text/plain", "Content-Length": "10485761"}},
                format!("{base}/too-large-stream.txt"): {"headers": {"Content-Type": "text/plain"}, "body": large_body, "chunked": true},
                format!("{base}/missing-location"): {"status": 302},
                format!("{base}/r1"): {"status": 302, "headers": {"Location": "/r2"}},
                format!("{base}/r2"): {"status": 302, "headers": {"Location": "/r3"}},
                format!("{base}/r3"): {"status": 302, "headers": {"Location": "/r4"}},
                format!("{base}/r4"): {"status": 302, "headers": {"Location": "/note.txt"}},
                format!("{base}/status-404"): {"status": 404, "headers": {"Content-Type": "text/plain"}, "body": "missing"}
            }),
        );
        let reader = MaterialFixtureReader::start(&spec).unwrap();

        let text = reader
            .read_material(&format!("{base}/note.txt"), &[])
            .unwrap();
        assert_eq!(text.source, format!("{base}/note.txt"));
        assert_eq!(text.items.len(), 2);
        assert_eq!(text.items[0].title, "note.txt");
        assert_eq!(text.items[0].content, "First paragraph.");
        assert_eq!(text.items[1].paragraph, Some(2));

        let html = reader
            .read_material(&format!("{base}/page.html"), &[])
            .unwrap();
        assert_eq!(html.items.len(), 2);
        assert_eq!(html.items[0].title, "Fixture Page");

        let error = |path: &str| {
            reader
                .read_material(&format!("{base}{path}"), &[])
                .unwrap_err()
        };
        let gzip = error("/gzip.txt");
        assert_eq!(gzip.kind(), ErrorKind::Value);
        assert_eq!(gzip.message(), ERR_ENCODING);
        let header = error("/too-large-cl.txt");
        assert_eq!(header.message(), ERR_SIZE);
        let streamed = error("/too-large-stream.txt");
        assert_eq!(streamed.message(), ERR_SIZE);
        let missing = error("/missing-location");
        assert_eq!(missing.message(), ERR_REDIRECT);
        let chain = error("/r1");
        assert_eq!(chain.message(), ERR_REDIRECT);
        let status = error("/status-404");
        assert_eq!(status.message(), "Document unavailable: HTTP 404");
        let unknown = error("/not-in-fixture");
        assert_eq!(unknown.message(), "Document unavailable: HTTP 404");
        // Fixture-mode guard: URLs not on the fixture port (or HTTPS) fail as a network
        // error without touching any endpoint, matching the original's fake worker.
        let closed = free_port();
        let blocked = reader
            .read_material(&format!("http://127.0.0.1:{closed}/x"), &[])
            .unwrap_err();
        assert_eq!(blocked.message(), ERR_NETWORK);
        let tls = reader
            .read_material("https://materials.fixture.test:1/x", &[])
            .unwrap_err();
        assert_eq!(tls.message(), ERR_NETWORK);
        // Public/private IP literals are never contacted in fixture mode (the resolver can
        // only redirect hostnames); IPv6 loopback is not served by the IPv4 listener.
        for url in [
            "http://8.8.8.8:38471/x",
            "http://10.0.0.1:38471/x",
            "http://[::1]:38471/x",
        ] {
            let err = reader.read_material(url, &[]).unwrap_err();
            assert_eq!(err.message(), ERR_NETWORK, "{url}");
        }
        // Embedded credentials are still rejected by the real URL validation.
        let credentials = reader
            .read_material("http://user:pass@materials.fixture.test:1/x", &[])
            .unwrap_err();
        assert_eq!(
            credentials.message(),
            qagent_materials::texts::ERR_ONLY_PUBLIC
        );
    }
}
