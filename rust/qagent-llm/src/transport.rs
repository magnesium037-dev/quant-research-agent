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

use std::collections::{BTreeMap, VecDeque};
use std::io::Read as _;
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
    /// Explicit proxy environment snapshot; `None` reads `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY`/
    /// `NO_PROXY` (case-insensitive) when `use_proxy` is true. `Some` avoids the environment
    /// (tests / embedded callers).
    pub proxy: Option<ProxyConfig>,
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
            proxy: None,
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

/// Explicit httpx-style proxy environment snapshot.
///
/// Mirrors `get_environment_proxies()`: `http`/`https` are scheme-specific proxies, `all`
/// (from `ALL_PROXY`) applies to both, and `no_proxy` is the raw comma-separated list.
/// A proxy value without `://` gets an `http://` prefix like httpx. `None` in
/// [`TransportOptions::proxy`] reads these from the process environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyConfig {
    pub http: Option<String>,
    pub https: Option<String>,
    pub all: Option<String>,
    pub no_proxy: Option<String>,
}

impl ProxyConfig {
    fn normalized_urls(&self) -> Vec<String> {
        let mut urls = Vec::new();
        for value in [&self.http, &self.https, &self.all] {
            if let Some(value) = value.as_deref().filter(|value| !value.is_empty()) {
                let url = if value.contains("://") {
                    value.to_string()
                } else {
                    format!("http://{value}")
                };
                if !urls.contains(&url) {
                    urls.push(url);
                }
            }
        }
        urls
    }
}

/// One entry of httpx's proxy mount table (`URLPattern` + optional proxy URL; `None` proxy
/// means "bypass, use the direct transport").
#[derive(Debug, Clone)]
struct ProxyMount {
    /// `""` for `all://`, otherwise `http` / `https`.
    scheme: String,
    host: Option<HostMatch>,
    port: Option<u16>,
    proxy: Option<String>,
}

#[derive(Debug, Clone)]
enum HostMatch {
    /// `example.com` → matches exactly `example.com`.
    Exact(String),
    /// `*example.com` → `example.com` or any `<x>.example.com`.
    SuffixStar(String),
    /// `*.example.com` → only `<x>.example.com` (not `example.com`).
    StarDot(String),
}

impl HostMatch {
    fn pattern_len(&self) -> usize {
        match self {
            Self::Exact(host) => host.len(),
            Self::SuffixStar(host) => host.len() + 1,
            Self::StarDot(host) => host.len() + 2,
        }
    }

    fn matches(&self, host: &str) -> bool {
        match self {
            Self::Exact(domain) => host == domain,
            Self::SuffixStar(domain) => {
                host == domain
                    || (host.len() > domain.len() + 1
                        && host.ends_with(domain.as_str())
                        && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
            }
            Self::StarDot(domain) => {
                host.len() > domain.len() + 1
                    && host.ends_with(domain.as_str())
                    && host.as_bytes()[host.len() - domain.len() - 1] == b'.'
            }
        }
    }
}

/// Python `ipaddress.IPv4Address(hostname.split("/")[0])` (CIDR `NO_PROXY` entries count as
/// IPv4 hostnames and therefore become exact-host patterns that never match an IP host).
fn python_ipv4_hostname(hostname: &str) -> bool {
    hostname
        .split('/')
        .next()
        .unwrap_or(hostname)
        .parse::<std::net::Ipv4Addr>()
        .is_ok()
}

fn python_ipv6_hostname(hostname: &str) -> bool {
    hostname
        .split('/')
        .next()
        .unwrap_or(hostname)
        .parse::<std::net::Ipv6Addr>()
        .is_ok()
}

/// Split `[host]:port` / `host:port` / `host` (IPv6 in brackets or bare) for a `NO_PROXY`
/// entry. A trailing path (`127.0.0.0/8`) is dropped like `URL("all://...")` parsing does.
fn split_proxy_host(hostport: &str) -> (String, Option<u16>) {
    let hostport = hostport.split('/').next().unwrap_or(hostport);
    if let Some(rest) = hostport.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            let port = tail.strip_prefix(':').and_then(|port| port.parse().ok());
            return (host.to_ascii_lowercase(), port);
        }
    }
    if let Some((host, port)) = hostport.rsplit_once(':') {
        if !host.contains(':') && !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit())
        {
            return (host.to_ascii_lowercase(), port.parse().ok());
        }
    }
    (hostport.to_ascii_lowercase(), None)
}

fn host_match(host: &str) -> Option<HostMatch> {
    if host.is_empty() {
        None
    } else if let Some(domain) = host.strip_prefix("*.") {
        Some(HostMatch::StarDot(domain.to_string()))
    } else if let Some(domain) = host.strip_prefix('*') {
        Some(HostMatch::SuffixStar(domain.to_string()))
    } else {
        Some(HostMatch::Exact(host.to_string()))
    }
}

/// Build and sort httpx's mount table from a [`ProxyConfig`]:
/// `http://` / `https://` / `all://` proxies plus `no_proxy` bypass entries (`*` returns an
/// empty table, i.e. all proxies are ignored). Patterns sort by port first, then longer host,
/// then longer scheme — the same priority as `URLPattern`.
fn build_proxy_mounts(config: &ProxyConfig) -> Vec<ProxyMount> {
    let mut mounts: Vec<ProxyMount> = Vec::new();
    if let Some(http) = config.http.as_deref().filter(|value| !value.is_empty()) {
        mounts.push(ProxyMount {
            scheme: "http".to_string(),
            host: None,
            port: None,
            proxy: Some(if http.contains("://") {
                http.to_string()
            } else {
                format!("http://{http}")
            }),
        });
    }
    if let Some(https) = config.https.as_deref().filter(|value| !value.is_empty()) {
        mounts.push(ProxyMount {
            scheme: "https".to_string(),
            host: None,
            port: None,
            proxy: Some(if https.contains("://") {
                https.to_string()
            } else {
                format!("http://{https}")
            }),
        });
    }
    if let Some(all) = config.all.as_deref().filter(|value| !value.is_empty()) {
        mounts.push(ProxyMount {
            scheme: String::new(),
            host: None,
            port: None,
            proxy: Some(if all.contains("://") {
                all.to_string()
            } else {
                format!("http://{all}")
            }),
        });
    }
    let no_proxy = config.no_proxy.clone().unwrap_or_default();
    for raw in no_proxy.split(',') {
        let entry = raw.trim();
        if entry.is_empty() {
            continue;
        }
        if entry == "*" {
            return Vec::new();
        }
        let (scheme, hostport) = match entry.split_once("://") {
            Some((scheme, rest)) => {
                let scheme = scheme.to_ascii_lowercase();
                (
                    if scheme == "all" {
                        String::new()
                    } else {
                        scheme
                    },
                    rest.to_string(),
                )
            }
            None => (String::new(), entry.to_string()),
        };
        let (host, port) = split_proxy_host(&hostport);
        // `NO_PROXY=example.com` becomes `all://*example.com` (matches subdomains too);
        // IPv4/IPv6/localhost entries and explicit `scheme://host` patterns stay exact.
        let bare_host = !entry.contains("://")
            && !python_ipv4_hostname(&hostport)
            && !python_ipv6_hostname(&hostport)
            && !host.eq_ignore_ascii_case("localhost");
        let host = if bare_host { format!("*{host}") } else { host };
        mounts.push(ProxyMount {
            scheme,
            host: host_match(&host),
            port,
            proxy: None,
        });
    }
    mounts.sort_by_key(|mount| {
        (
            if mount.port.is_some() { 0u8 } else { 1u8 },
            -(mount.host.as_ref().map(HostMatch::pattern_len).unwrap_or(0) as i32),
            -(mount.scheme.len() as i32),
        )
    });
    mounts
}

fn target_parts(url: &str) -> Option<(String, String, Option<u16>)> {
    let parsed = url::Url::parse(url).ok()?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    let host = match parsed.host()? {
        url::Host::Ipv6(address) => address.to_string(),
        url::Host::Ipv4(address) => address.to_string(),
        url::Host::Domain(domain) => domain.to_ascii_lowercase(),
    };
    Some((scheme, host, parsed.port()))
}

/// First matching mount wins: `Some(proxy_url)` uses that proxy, `None` goes direct.
fn select_proxy(url: &str, mounts: &[ProxyMount]) -> Option<String> {
    let (scheme, host, port) = target_parts(url)?;
    for mount in mounts {
        if !mount.scheme.is_empty() && mount.scheme != scheme {
            continue;
        }
        if let Some(pattern) = &mount.host {
            if !pattern.matches(&host) {
                continue;
            }
        }
        if let Some(pattern_port) = mount.port {
            if Some(pattern_port) != port {
                continue;
            }
        }
        return mount.proxy.clone();
    }
    None
}

/// Python `os.environ` proxy discovery (`urllib.request.getproxies_environment`): lowercase
/// `*_proxy` variables win over uppercase ones, empty lowercase values remove the entry, and
/// `REQUEST_METHOD` in the environment makes an uppercase `HTTP_PROXY` ignored (CGI).
fn read_proxy_env() -> ProxyConfig {
    let mut collected: Vec<(String, String, String)> = Vec::new();
    for (name, value) in std::env::vars() {
        let lower = name.to_ascii_lowercase();
        if lower.len() > 5 && lower.ends_with("_proxy") {
            collected.push((name, value, lower[..lower.len() - 6].to_string()));
        }
    }
    let mut proxies: BTreeMap<String, String> = BTreeMap::new();
    for (_, value, key) in &collected {
        if !value.is_empty() {
            proxies.insert(key.clone(), value.clone());
        }
    }
    if std::env::var_os("REQUEST_METHOD").is_some() {
        proxies.remove("http");
    }
    for (name, value, key) in &collected {
        if name.ends_with("_proxy") {
            if value.is_empty() {
                proxies.remove(key);
            } else {
                proxies.insert(key.clone(), value.clone());
            }
        }
    }
    ProxyConfig {
        http: proxies.get("http").cloned(),
        https: proxies.get("https").cloned(),
        all: proxies.get("all").cloned(),
        no_proxy: proxies.get("no").cloned(),
    }
}

/// OpenSSL hashed CA directory file name (`<8 hex>.<digits>`, e.g. `2bf68920.0`).
fn is_openssl_hash_name(name: &str) -> bool {
    let mut parts = name.split('.');
    let (Some(hash), Some(number), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    hash.len() == 8
        && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        && !number.is_empty()
        && number.bytes().all(|byte| byte.is_ascii_digit())
}

/// Tolerant PEM/DER certificate parse for hashed CA directories (OpenSSL ignores unparseable
/// files in `capath`; a bad file does not fail context creation).
fn parse_certificate_bytes(bytes: &[u8]) -> Vec<reqwest::Certificate> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut certificates = Vec::new();
    let text = String::from_utf8_lossy(bytes);
    let mut rest = text.as_ref();
    while let Some(begin) = rest.find(BEGIN) {
        let after = &rest[begin..];
        let Some(end) = after.find(END) else {
            break;
        };
        let block = &after[..end + END.len()];
        if let Ok(certificate) = reqwest::Certificate::from_pem(block.as_bytes()) {
            certificates.push(certificate);
        }
        rest = &after[end + END.len()..];
    }
    if certificates.is_empty() {
        // DER: ASN.1 SEQUENCE (`0x30`) only; junk hash files are ignored like OpenSSL does.
        if bytes.first() == Some(&0x30) && bytes.len() >= 8 {
            if let Ok(certificate) = reqwest::Certificate::from_der(bytes) {
                certificates.push(certificate);
            }
        }
    }
    certificates
}

/// Load `<hash>.<n>` certificates from an OpenSSL hashed `SSL_CERT_DIR` (the lookup Python's
/// `ssl.create_default_context(capath=dir)` performs). Missing/unreadable directories and
/// directories without hashed files yield no roots (the caller still disables built-ins, so
/// behaviour stays fail-closed for unhashed/missing dirs as Python's handshake also fails).
fn load_hashed_cert_dir(dir: &str) -> Vec<reqwest::Certificate> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    let mut certificates = Vec::new();
    for entry in entries {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_openssl_hash_name(name) {
            continue;
        }
        let Ok(bytes) = std::fs::read(entry.path()) else {
            continue;
        };
        certificates.extend(parse_certificate_bytes(&bytes));
    }
    certificates
}

struct TlsRoots {
    replace_builtin: bool,
    certificates: Vec<reqwest::Certificate>,
}

/// Production transport built on `reqwest` with rustls. Redirects are followed manually;
/// no HTTP retry policy is configured. Proxy selection implements httpx's `URLPattern` mount
/// table (`HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY`/`NO_PROXY`), and `Content-Encoding: deflate`
/// bodies are decoded with httpx's zlib-then-raw fallback.
pub struct ReqwestTransport {
    direct: reqwest::Client,
    proxy_clients: Vec<(String, reqwest::Client)>,
    mounts: Vec<ProxyMount>,
    max_redirects: usize,
}

impl ReqwestTransport {
    fn build_client(
        tls: &TlsRoots,
        options: &TransportOptions,
        proxy: Option<&str>,
    ) -> Result<reqwest::Client, ModelError> {
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(options.connect_timeout)
            .read_timeout(options.read_timeout);
        if let Some(total) = options.total_timeout {
            builder = builder.timeout(total);
        }
        match proxy {
            Some(url) => {
                let proxy = reqwest::Proxy::all(url).map_err(|_| {
                    ModelError::exception("InvalidURL", format!("Invalid proxy URL: {url:?}"))
                })?;
                builder = builder.proxy(proxy);
            }
            None => {
                builder = builder.no_proxy();
            }
        }
        if tls.replace_builtin {
            builder = builder.tls_built_in_root_certs(false);
        }
        for certificate in &tls.certificates {
            builder = builder.add_root_certificate(certificate.clone());
        }
        builder
            .build()
            .map_err(|error| ssl_error(format!("unable to build TLS client: {error}")))
    }

    /// OpenSSL ignores unparseable/foreign files in a hashed `capath`; rustls rejects the
    /// whole root store if any added cert is invalid. If the normal build fails, keep only
    /// certificates that build successfully on their own.
    fn sanitize_roots(tls: TlsRoots, options: &TransportOptions) -> TlsRoots {
        if tls.certificates.is_empty() || Self::build_client(&tls, options, None).is_ok() {
            return tls;
        }
        let mut valid: Vec<reqwest::Certificate> = Vec::new();
        for certificate in tls.certificates {
            let mut trial = TlsRoots {
                replace_builtin: tls.replace_builtin,
                certificates: valid.clone(),
            };
            trial.certificates.push(certificate.clone());
            if Self::build_client(&trial, options, None).is_ok() {
                valid.push(certificate);
            }
        }
        TlsRoots {
            replace_builtin: tls.replace_builtin,
            certificates: valid,
        }
    }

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

        let tls = if let Some(file) = cert_file {
            // httpx: `ssl.create_default_context(cafile=SSL_CERT_FILE)`; a directory raises
            // PermissionError on Windows rather than FileNotFoundError.
            if std::path::Path::new(&file).is_dir() {
                return Err(ModelError::exception(
                    "PermissionError",
                    format!("[Errno 13] Permission denied: {file:?}"),
                ));
            }
            let pem = std::fs::read_to_string(&file).map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => {
                    file_not_found(format!("unable to read SSL_CERT_FILE {file:?}: {error}"))
                }
                std::io::ErrorKind::PermissionDenied => ModelError::exception(
                    "PermissionError",
                    format!("[Errno 13] Permission denied: {file:?}"),
                ),
                _ => ModelError::exception(
                    "OSError",
                    format!("unable to read SSL_CERT_FILE {file:?}: {error}"),
                ),
            })?;
            let certificates = parse_pem_bundle(&pem)?;
            TlsRoots {
                replace_builtin: true,
                certificates,
            }
        } else if let Some(dir) = cert_dir {
            // httpx: `ssl.create_default_context(capath=SSL_CERT_DIR)`; OpenSSL looks up
            // `<subject_hash>.<n>` files lazily. Built-ins stay disabled either way.
            TlsRoots {
                replace_builtin: true,
                certificates: load_hashed_cert_dir(&dir),
            }
        } else {
            TlsRoots {
                replace_builtin: false,
                certificates: Vec::new(),
            }
        };
        let tls = Self::sanitize_roots(tls, &options);

        let proxy_config = if options.use_proxy {
            match &options.proxy {
                Some(config) => config.clone(),
                None => read_proxy_env(),
            }
        } else {
            ProxyConfig::default()
        };
        let mounts = build_proxy_mounts(&proxy_config);
        let direct = Self::build_client(&tls, &options, None)?;
        let mut proxy_clients: Vec<(String, reqwest::Client)> = Vec::new();
        for url in proxy_config.normalized_urls() {
            if proxy_clients.iter().any(|(existing, _)| *existing == url) {
                continue;
            }
            let client = Self::build_client(&tls, &options, Some(&url))?;
            proxy_clients.push((url, client));
        }
        Ok(Self {
            direct,
            proxy_clients,
            mounts,
            max_redirects: options.max_redirects,
        })
    }

    /// Transport for one request URL: the direct client, or the proxy client selected by the
    /// httpx mount table (`NO_PROXY` bypass included).
    fn client_for_url(&self, url: &str) -> &reqwest::Client {
        match select_proxy(url, &self.mounts) {
            Some(proxy) => self
                .proxy_clients
                .iter()
                .find(|(existing, _)| *existing == proxy)
                .map(|(_, client)| client)
                .unwrap_or(&self.direct),
            None => &self.direct,
        }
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
            let client = self.client_for_url(&request_url);
            let mut builder = client.request(method.clone(), &request_url);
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
            // reqwest's deflate feature only handles zlib-wrapped bodies; httpx also accepts
            // raw RFC 1951 deflate, so deflate is decoded here with the same fallback.
            let body = if has_content_encoding(&headers, "deflate") {
                decode_deflate(&body)?
            } else {
                body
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
            let response = self.send_following(&request).await?;
            let status = response.status().as_u16();
            let headers = collect_headers(response.headers());
            let inner: Box<dyn ByteStream> = Box::new(ReqwestByteStream {
                response: Some(response),
            });
            let stream: Box<dyn ByteStream> = if has_content_encoding(&headers, "deflate") {
                Box::new(DeflateByteStream { inner, done: false })
            } else {
                inner
            };
            Ok(OpenStream {
                status,
                headers,
                stream,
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

fn has_content_encoding(headers: &[(String, String)], encoding: &str) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("content-encoding")
            && value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case(encoding))
    })
}

/// httpx `DeflateDecoder`: zlib-wrapped deflate first, raw RFC 1951 deflate as fallback.
pub(crate) fn decode_deflate(bytes: &[u8]) -> Result<Vec<u8>, TransportError> {
    let mut out = Vec::new();
    let mut zlib = flate2::read::ZlibDecoder::new(bytes);
    if zlib.read_to_end(&mut out).is_ok() {
        return Ok(out);
    }
    out.clear();
    let mut raw = flate2::read::DeflateDecoder::new(bytes);
    raw.read_to_end(&mut out)
        .map(|_| out)
        .map_err(|_| TransportError::connection())
}

/// Buffers a deflate-encoded response stream and yields the decoded bytes (deflate-compressed
/// SSE is not a real-provider path; gzip still streams through reqwest).
struct DeflateByteStream {
    inner: Box<dyn ByteStream>,
    done: bool,
}

impl ByteStream for DeflateByteStream {
    fn next_chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
        Box::pin(async move {
            if self.done {
                return Ok(None);
            }
            let mut raw = Vec::new();
            while let Some(chunk) = self.inner.next_chunk().await? {
                raw.extend_from_slice(&chunk);
            }
            self.done = true;
            let decoded = decode_deflate(&raw)?;
            Ok(Some(Bytes::from(decoded)))
        })
    }

    fn close(&mut self) {
        self.done = true;
        self.inner.close();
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
