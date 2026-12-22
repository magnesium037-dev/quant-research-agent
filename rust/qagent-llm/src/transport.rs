//! Injectable HTTP transport: a production `reqwest` (rustls) implementation plus a scripted
//! offline transport for tests and the differential driver.
//!
//! Production behavior mirrors the OpenAI Python SDK / httpx / ADR-002:
//! - **TLS roots**: like `httpx.create_ssl_context`, `SSL_CERT_FILE` (when set and non-empty)
//!   replaces the built-in CA bundle with that PEM file (`PermissionError` when it names a
//!   directory, `FileNotFoundError` when missing, `SSLError` for unparseable/empty files);
//!   `SSL_CERT_DIR` (when set without `SSL_CERT_FILE`) loads OpenSSL hashed `<hash>.<n>` files
//!   from that directory whose name hash matches the certificate's `X509_NAME_hash`, and keeps
//!   built-ins disabled (missing/unhashed/mismatched dirs fail the handshake exactly like
//!   Python); otherwise the bundled Mozilla roots are used.
//! - **Redirects**: 301/302/303/307/308 with a `Location` header are followed manually up to
//!   `max_redirects` (20), matching httpx: 303/302 switch any non-HEAD method to GET with no
//!   body (301 switches POST to GET); 307/308 keep method/body; `Authorization` is stripped
//!   on cross-origin redirects except a direct HTTP→HTTPS upgrade of the same host and
//!   default ports; `Content-Type` is kept; loop overflow / invalid Location become
//!   `APIConnectionError` at the client layer (OpenAI wraps httpx's `TooManyRedirects` /
//!   `RemoteProtocolError`). Hops (`http` or `https`) whose target contains `%2e` (any case) or
//!   a literal backslash are sent through a raw HTTP/1.1 request so the request target stays
//!   byte-identical to httpx (`reqwest`'s `url::Url` would normalize them); HTTPS raw hops use
//!   rustls with the same trust roots as the reqwest clients (`SSL_CERT_FILE`/hashed
//!   `SSL_CERT_DIR`/webpki built-ins), SNI/hostname verification, and HTTP-proxy CONNECT
//!   tunnels.
//! - **No retry**: one logical request chain (redirect hops only); 429/5xx are never retried.
//! - **Compression**: `Accept-Encoding: gzip, deflate` like httpx; single-`gzip` responses are
//!   decoded by reqwest, while `deflate` (zlib-wrapped or raw RFC 1951), raw-path and
//!   multi-encoded (`gzip, deflate`, ...) buffers are decoded by this module following httpx's
//!   `MultiDecoder` (reverse order, unknown tokens skipped). Error bodies are truncated to
//!   4 MiB after decoding.
//! - **Proxies**: httpx `URLPattern` mount table from `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY`/
//!   `NO_PROXY`; on Windows with no proxy environment at all, the registry `ProxyEnable` /
//!   `ProxyServer` values are used like Python's `getproxies_registry()`.
//!
//! One `post`/`post_stream` call sends the request chain and returns the final response;
//! errors are classified as timeout, connection, or protocol/read.

use std::collections::{BTreeMap, VecDeque};
use std::io::Read as _;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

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

/// Whether a DER blob is accepted by rustls' root store (same validity check OpenSSL applies
/// when loading a CA file; used for both the reqwest and raw-TLS root stores).
fn valid_root_der(der: &[u8]) -> bool {
    let mut store = tokio_rustls::rustls::RootCertStore::empty();
    store
        .add(tokio_rustls::rustls::pki_types::CertificateDer::from(
            der.to_vec(),
        ))
        .is_ok()
}

/// Parse a PEM bundle into validated DER root certificates (all `CERTIFICATE` blocks). Strict
/// like the previous `reqwest::Certificate::from_pem` path: missing END marker, invalid
/// base64/DER, or no block at all raise `SSLError`.
fn parse_pem_bundle(pem: &str) -> Result<Vec<Vec<u8>>, ModelError> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut certificates = Vec::new();
    let mut rest = pem;
    while let Some(begin) = rest.find(BEGIN) {
        let after = &rest[begin..];
        let Some(end) = after.find(END) else {
            return Err(ssl_error("unable to load certificate: missing END marker"));
        };
        let block = &after[BEGIN.len()..end];
        let der = crate::cert_hash::base64_decode(block)
            .filter(|der| !der.is_empty() && valid_root_der(der))
            .ok_or_else(|| ssl_error("unable to load certificate: invalid PEM block"))?;
        certificates.push(der);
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
        // Python checks the *raw entry* against "localhost": `localhost` stays an exact host,
        // while `localhost:8080` falls through to the `*localhost` wildcard pattern (matching
        // `*.localhost` at that port).
        let bare_host = !entry.contains("://")
            && !python_ipv4_hostname(&hostport)
            && !python_ipv6_hostname(&hostport)
            && !entry.eq_ignore_ascii_case("localhost");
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
/// `REQUEST_METHOD` in the environment makes an uppercase `HTTP_PROXY` ignored (CGI). The
/// boolean reports whether *any* `*_proxy` entry remains (Python's dict truthiness, including
/// unknown schemes such as `NODE_USE_ENV_PROXY`) — registry fallback only happens when it is
/// false.
fn read_proxy_env() -> (ProxyConfig, bool) {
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
    let any_proxy_env = !proxies.is_empty();
    (
        ProxyConfig {
            http: proxies.get("http").cloned(),
            https: proxies.get("https").cloned(),
            all: proxies.get("all").cloned(),
            no_proxy: proxies.get("no").cloned(),
        },
        any_proxy_env,
    )
}

/// Parse Windows registry proxy settings the way Python's `getproxies_registry()` does:
/// `ProxyEnable` must be non-zero; `ProxyServer` is either `host:port` (applies to
/// http/https/ftp) or `scheme=address;...`; addresses without a `type://` prefix get
/// `http://` (or `socks://` → `socks4://`), and a SOCKS proxy also fills http/https when
/// those are absent. Python raises inside the parser on malformed entries and returns what was
/// collected so far, so a malformed entry stops parsing.
fn parse_registry_proxy(proxy_enable: bool, proxy_server: Option<&str>) -> ProxyConfig {
    if !proxy_enable {
        return ProxyConfig::default();
    }
    let Some(server) = proxy_server.filter(|value| !value.is_empty()) else {
        return ProxyConfig::default();
    };
    let expanded = if !server.contains('=') && !server.contains(';') {
        format!("http={server};https={server};ftp={server}")
    } else {
        server.to_string()
    };
    let mut proxies: BTreeMap<String, String> = BTreeMap::new();
    for part in expanded.split(';') {
        let Some((protocol, address)) = part.split_once('=') else {
            break;
        };
        let protocol = protocol.to_ascii_lowercase();
        let mut address = address.to_string();
        // Python: `re.match('(?:[^/:]+)://', address)`.
        let has_scheme = address.find("://").is_some_and(|end| {
            let prefix = &address[..end];
            !prefix.is_empty() && !prefix.contains('/') && !prefix.contains(':')
        });
        if !has_scheme {
            if matches!(protocol.as_str(), "http" | "https" | "ftp") {
                address = format!("http://{address}");
            } else if protocol == "socks" {
                address = format!("socks://{address}");
            }
        }
        proxies.insert(protocol, address);
    }
    if let Some(socks) = proxies.get("socks").cloned() {
        let address = match socks.strip_prefix("socks://") {
            Some(rest) => format!("socks4://{rest}"),
            None => socks,
        };
        proxies.entry("http".to_string()).or_insert(address.clone());
        proxies.entry("https".to_string()).or_insert(address);
    }
    ProxyConfig {
        http: proxies.get("http").cloned(),
        https: proxies.get("https").cloned(),
        all: None,
        no_proxy: None,
    }
}

/// Minimal `advapi32` registry FFI for the Windows proxy fallback (no extra dependency, so
/// downstream lockfiles that pin `qagent-llm` do not drift).
#[cfg(windows)]
mod winreg_ffi {
    use std::ffi::c_void;

    pub type Hkey = *mut c_void;
    pub const HKEY_CURRENT_USER: Hkey = 0x8000_0001_u32 as Hkey;
    pub const KEY_READ: u32 = 0x20019;
    pub const REG_SZ: u32 = 1;
    pub const REG_EXPAND_SZ: u32 = 2;
    pub const REG_DWORD: u32 = 4;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        pub fn RegOpenKeyExW(
            hkey: Hkey,
            subkey: *const u16,
            options: u32,
            sam: u32,
            result: *mut Hkey,
        ) -> i32;
        pub fn RegQueryValueExW(
            hkey: Hkey,
            name: *const u16,
            reserved: *const u32,
            kind: *mut u32,
            data: *mut u8,
            size: *mut u32,
        ) -> i32;
        pub fn RegCloseKey(hkey: Hkey) -> i32;
    }
}

/// Read `HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings` (`ProxyEnable` /
/// `ProxyServer`) like Python `getproxies_registry()`. Only used when no proxy environment
/// variable is set (Python `getproxies_environment() or getproxies_registry()`).
#[cfg(windows)]
fn read_registry_proxy() -> ProxyConfig {
    use winreg_ffi::{
        Hkey, RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
        REG_EXPAND_SZ, REG_SZ,
    };

    const PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
    let wide: Vec<u16> = PATH.encode_utf16().chain(std::iter::once(0)).collect();
    let mut key: Hkey = std::ptr::null_mut();
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 string; `key` is written on success and
    // closed before returning; the handle is only used inside this function.
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide.as_ptr(), 0, KEY_READ, &mut key) };
    if status != 0 {
        return ProxyConfig::default();
    }
    let query = |name: &str| -> Option<(u32, Vec<u8>)> {
        let name_wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut kind = 0u32;
        let mut size = 0u32;
        // SAFETY: `key` is open, `name_wide` is NUL-terminated; the first call only asks for the
        // data size and type, the second fills the allocated buffer.
        unsafe {
            let status = RegQueryValueExW(
                key,
                name_wide.as_ptr(),
                std::ptr::null(),
                &mut kind,
                std::ptr::null_mut(),
                &mut size,
            );
            if status != 0 {
                return None;
            }
            let mut data = vec![0u8; size as usize];
            let status = RegQueryValueExW(
                key,
                name_wide.as_ptr(),
                std::ptr::null(),
                &mut kind,
                data.as_mut_ptr(),
                &mut size,
            );
            if status != 0 {
                return None;
            }
            data.truncate(size as usize);
            Some((kind, data))
        }
    };
    let enabled = query("ProxyEnable").is_some_and(|(kind, data)| {
        kind == REG_DWORD
            && data.len() >= 4
            && u32::from_le_bytes([data[0], data[1], data[2], data[3]]) != 0
    });
    let server = query("ProxyServer").and_then(|(kind, data)| {
        if kind != REG_SZ && kind != REG_EXPAND_SZ {
            return None;
        }
        let (pairs, _) = data.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        let text: String = units
            .into_iter()
            .take_while(|unit| *unit != 0)
            .collect::<Vec<u16>>()
            .into_iter()
            .map(|unit| char::from_u32(unit as u32).unwrap_or('\u{FFFD}'))
            .collect();
        Some(text)
    });
    // SAFETY: `key` was opened above and is not used afterwards.
    unsafe {
        RegCloseKey(key);
    }
    parse_registry_proxy(enabled, server.as_deref())
}

#[cfg(not(windows))]
fn read_registry_proxy() -> ProxyConfig {
    ProxyConfig::default()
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

/// Extract DER certificate bytes from a PEM bundle (all `CERTIFICATE` blocks) or a raw DER
/// file. Unparseable/foreign files yield no entries (OpenSSL ignores them in `capath`).
fn parse_certificate_entries(bytes: &[u8]) -> Vec<Vec<u8>> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut entries = Vec::new();
    let text = String::from_utf8_lossy(bytes);
    let mut rest = text.as_ref();
    while let Some(begin) = rest.find(BEGIN) {
        let after = &rest[begin..];
        let Some(end) = after.find(END) else {
            break;
        };
        let body = &after[BEGIN.len()..end];
        if let Some(der) = crate::cert_hash::base64_decode(body) {
            if !der.is_empty() {
                entries.push(der);
            }
        }
        rest = &after[end + END.len()..];
    }
    if entries.is_empty() && bytes.first() == Some(&0x30) && bytes.len() >= 8 {
        // DER: ASN.1 SEQUENCE (`0x30`); certified shape is validated by the hash parser.
        entries.push(bytes.to_vec());
    }
    entries
}

/// Load `<hash>.<n>` certificates from an OpenSSL hashed `SSL_CERT_DIR` the way
/// `ssl.create_default_context(capath=dir)` does: a file is only trusted when its name's
/// 8-hex prefix equals the certificate's OpenSSL `X509_NAME_hash` (subject canonical SHA-1,
/// first 4 bytes little-endian); certificates that cannot be parsed or whose subject hash
/// does not match the filename are skipped, and unrelated/corrupt files are ignored.
/// Missing/unreadable directories and directories without matching hashed files yield no
/// roots (the caller still disables built-ins, so behaviour stays fail-closed for
/// unhashed/missing dirs as Python's handshake also fails).
fn load_hashed_cert_dir(dir: &str) -> Vec<Vec<u8>> {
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
        let expected_hash = name
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let Ok(bytes) = std::fs::read(entry.path()) else {
            continue;
        };
        for der in parse_certificate_entries(&bytes) {
            match crate::cert_hash::subject_hash_hex(&der) {
                Some(actual) if actual == expected_hash && valid_root_der(&der) => {
                    certificates.push(der);
                }
                _ => continue,
            }
        }
    }
    certificates
}

struct TlsRoots {
    replace_builtin: bool,
    /// DER-encoded roots already validated by rustls' `RootCertStore`; shared by the reqwest
    /// clients and the raw HTTPS (rustls) client.
    certificates: Vec<Vec<u8>>,
}

/// Build the rustls client configuration used by raw HTTPS hops: same trust roots as the
/// reqwest clients (`SSL_CERT_FILE`/hashed `SSL_CERT_DIR` or the webpki built-ins), ring
/// provider, default protocol versions, no client certificates.
fn build_tls_config(tls: &TlsRoots) -> Result<Arc<tokio_rustls::rustls::ClientConfig>, ModelError> {
    use tokio_rustls::rustls;
    let mut roots = rustls::RootCertStore::empty();
    if tls.replace_builtin {
        for der in &tls.certificates {
            roots
                .add(rustls::pki_types::CertificateDer::from(der.clone()))
                .map_err(|_| ssl_error("unable to load certificate"))?;
        }
    } else {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    #[expect(
        deprecated,
        reason = "the crate enables only the ring provider; the post-quantum provider needs aws-lc-rs"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| ssl_error(format!("unable to build TLS client: {error}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// Production transport built on `reqwest` with rustls. Redirects are followed manually;
/// no HTTP retry policy is configured. Proxy selection implements httpx's `URLPattern` mount
/// table (`HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY`/`NO_PROXY`), and `Content-Encoding: deflate`
/// bodies are decoded with httpx's zlib-then-raw fallback.
pub struct ReqwestTransport {
    direct: reqwest::Client,
    proxy_clients: Vec<(String, reqwest::Client)>,
    mounts: Vec<ProxyMount>,
    /// rustls configuration for raw HTTPS hops (same roots as the reqwest clients).
    tls_config: Arc<tokio_rustls::rustls::ClientConfig>,
    max_redirects: usize,
    connect_timeout: Duration,
    read_timeout: Duration,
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
        for der in &tls.certificates {
            let certificate = reqwest::Certificate::from_der(der)
                .map_err(|error| ssl_error(format!("unable to load certificate: {error}")))?;
            builder = builder.add_root_certificate(certificate);
        }
        builder
            .build()
            .map_err(|error| ssl_error(format!("unable to build TLS client: {error}")))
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
        let tls_config = build_tls_config(&tls)?;

        let proxy_config = if options.use_proxy {
            match &options.proxy {
                Some(config) => config.clone(),
                None => {
                    // Python `getproxies()`: environment first; the Windows registry only when
                    // `getproxies_environment()` returns an empty dict.
                    let (env, any_proxy_env) = read_proxy_env();
                    if any_proxy_env {
                        env
                    } else {
                        read_registry_proxy()
                    }
                }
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
            tls_config,
            max_redirects: options.max_redirects,
            connect_timeout: options.connect_timeout,
            read_timeout: options.read_timeout,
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
    async fn send_following(&self, request: &HttpRequest) -> Result<FinalResponse, TransportError> {
        let mut method = reqwest::Method::POST;
        let mut url = request.url.clone();
        let mut request_url = request.url.clone();
        let mut headers = request.headers.clone();
        let mut body: Option<Vec<u8>> = Some(request.body.clone());
        let mut redirects = 0usize;
        loop {
            // Hops whose request target contains percent-encoded dot segments (`%2e%2e`) or
            // literal backslashes cannot go through reqwest: `url::Url` normalizes both away
            // before sending, while httpx sends them verbatim. Use a raw HTTP/1.1 request for
            // those hops (plain HTTP and HTTPS; HTTPS uses the same trust roots as the
            // reqwest clients via rustls). Proxy selection applies here too: `NO_PROXY` ->
            // direct; a plain `http://` proxy -> absolute-form forward for HTTP targets or a
            // CONNECT tunnel for HTTPS targets, with `Proxy-Authorization`; other proxy
            // schemes fall back to the reqwest path (which still honours the proxy config).
            let raw_forward =
                raw_hop_target(&request_url).and_then(|raw_target| {
                    match select_proxy(&request_url, &self.mounts).as_deref() {
                        None => Some((raw_target, None)),
                        Some(proxy_url) => {
                            parse_raw_http_proxy(proxy_url).map(|p| (raw_target, Some(p)))
                        }
                    }
                });
            let response = if let Some((raw_target, raw_proxy)) = raw_forward {
                let (status, response_headers, response_body) = raw_http_roundtrip(
                    method.as_str(),
                    &request_url,
                    &raw_target,
                    &headers,
                    body.as_deref(),
                    raw_proxy.as_ref(),
                    &self.tls_config,
                    self.connect_timeout,
                    self.read_timeout,
                )
                .await?;
                FinalResponse::Raw {
                    status,
                    headers: response_headers,
                    body: response_body,
                }
            } else {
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
                FinalResponse::Reqwest(response)
            };
            let status = response.status();
            // httpx decodes the whole header collection as ascii, then utf-8, then latin-1.
            let response_headers = response.headers();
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

/// Response returned by [`ReqwestTransport::send_following`]: either a streaming reqwest
/// response or a fully buffered raw HTTP/1.1 response (raw-path hops).
enum FinalResponse {
    Reqwest(reqwest::Response),
    Raw {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
}

impl FinalResponse {
    fn status(&self) -> u16 {
        match self {
            Self::Reqwest(response) => response.status().as_u16(),
            Self::Raw { status, .. } => *status,
        }
    }

    fn headers(&self) -> Vec<(String, String)> {
        match self {
            Self::Reqwest(response) => collect_headers(response.headers()),
            Self::Raw { headers, .. } => headers.clone(),
        }
    }
}

/// Request target for a hop that must be sent verbatim: `Some(target)` when the URL is `http`
/// or `https` and its path contains a literal backslash or a percent-encoded dot (`%2e`, any
/// case). HTTPS hops are sent through the raw rustls HTTP/1.1 path (same trust roots, proxy
/// and redirect rules as the reqwest path).
fn raw_hop_target(request_url: &str) -> Option<String> {
    let (scheme, rest) = request_url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let after = &rest[authority_end..];
    let after = after.split('#').next().unwrap_or("");
    let target = if after.is_empty() {
        "/".to_string()
    } else if after.starts_with('?') {
        format!("/{after}")
    } else {
        after.to_string()
    };
    if target.contains('\\') || target.to_ascii_lowercase().contains("%2e") {
        Some(target)
    } else {
        None
    }
}

/// Plain-`http://` proxy endpoint for forwarding raw-path hops (absolute-form request target +
/// optional `Proxy-Authorization: Basic`). Other proxy schemes fall back to reqwest.
#[derive(Debug, Clone)]
struct RawProxy {
    host: String,
    port: u16,
    authorization: Option<String>,
}

/// Standard base64 (with padding) for `Proxy-Authorization: Basic`.
fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Percent-decode a proxy URL userinfo component (httpx unquotes proxy credentials).
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                out.push(((high << 4) | low) as u8);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse a proxy URL into a raw-hop forwarding endpoint. Only plain `http://` proxies are
/// supported here (httpx uses absolute-form requests for HTTP targets through HTTP proxies);
/// `https://`/`socks*://` proxies make the caller fall back to the reqwest path.
fn parse_raw_http_proxy(proxy_url: &str) -> Option<RawProxy> {
    let parsed = url::Url::parse(proxy_url).ok()?;
    if parsed.scheme() != "http" {
        return None;
    }
    let host = match parsed.host()? {
        url::Host::Ipv6(address) => address.to_string(),
        url::Host::Ipv4(address) => address.to_string(),
        url::Host::Domain(domain) => domain.to_string(),
    };
    let port = parsed.port_or_known_default()?;
    let username = percent_decode(parsed.username());
    let password = parsed.password().map(percent_decode).unwrap_or_default();
    let authorization = if !username.is_empty() || parsed.password().is_some() {
        let credentials = format!("{username}:{password}");
        Some(format!("Basic {}", base64_encode(credentials.as_bytes())))
    } else {
        None
    };
    Some(RawProxy {
        host,
        port,
        authorization,
    })
}

/// Connect a TCP stream to an IP literal or hostname with a connect timeout.
async fn tcp_connect(
    host: &str,
    port: u16,
    connect_timeout: Duration,
) -> Result<tokio::net::TcpStream, TransportError> {
    let connect = async {
        match host.parse::<std::net::IpAddr>() {
            Ok(address) => {
                tokio::net::TcpStream::connect(std::net::SocketAddr::new(address, port)).await
            }
            Err(_) => tokio::net::TcpStream::connect((host, port)).await,
        }
    };
    tokio::time::timeout(connect_timeout, connect)
        .await
        .map_err(|_| TransportError::timeout())?
        .map_err(|_| TransportError::connection())
}

/// Write bytes to an async stream with a timeout (the connect/write timeout component).
async fn raw_write<S: AsyncWrite + Unpin>(
    stream: &mut S,
    payload: &[u8],
    timeout: Duration,
) -> Result<(), TransportError> {
    let write = async {
        stream.write_all(payload).await?;
        stream.flush().await
    };
    tokio::time::timeout(timeout, write)
        .await
        .map_err(|_| TransportError::timeout())?
        .map_err(|_| TransportError::connection())
}

/// Read to EOF with the read-idle timeout (raw hops send `Connection: close`).
async fn raw_read_to_end<S: AsyncRead + Unpin>(
    stream: &mut S,
    read_timeout: Duration,
) -> Result<Vec<u8>, TransportError> {
    let mut raw = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        match tokio::time::timeout(read_timeout, stream.read(&mut buffer)).await {
            Err(_) => return Err(TransportError::timeout()),
            Ok(Ok(0)) => break,
            Ok(Ok(read)) => raw.extend_from_slice(&buffer[..read]),
            Ok(Err(error)) => {
                // TLS peers commonly close with a bare TCP FIN instead of a TLS
                // `close_notify` alert; Python's ssl treats that as EOF, and rustls reports
                // `UnexpectedEof` (or a reset). Accept it once response bytes arrived.
                if !raw.is_empty()
                    && matches!(
                        error.kind(),
                        std::io::ErrorKind::UnexpectedEof
                            | std::io::ErrorKind::ConnectionReset
                            | std::io::ErrorKind::ConnectionAborted
                    )
                {
                    break;
                }
                return Err(TransportError::connection());
            }
        }
    }
    Ok(raw)
}

/// httpx/httpcore CONNECT tunnel for HTTPS targets through a plain-HTTP proxy:
/// `CONNECT host:port HTTP/1.1`, `Host: host:port`, `Accept: */*`, optional
/// `Proxy-Authorization`, then require a `200` response before starting TLS inside the tunnel.
async fn proxy_connect_tunnel(
    stream: &mut tokio::net::TcpStream,
    host_header: &str,
    proxy: &RawProxy,
    read_timeout: Duration,
) -> Result<(), TransportError> {
    let mut request =
        format!("CONNECT {host_header} HTTP/1.1\r\nHost: {host_header}\r\nAccept: */*\r\n");
    if let Some(authorization) = &proxy.authorization {
        request.push_str(&format!("Proxy-Authorization: {authorization}\r\n"));
    }
    request.push_str("\r\n");
    raw_write(stream, request.as_bytes(), read_timeout).await?;
    // Read the proxy response header one byte at a time so no TLS bytes are consumed.
    let read_head = async {
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            if head.ends_with(b"\r\n\r\n") {
                return Ok::<Vec<u8>, std::io::Error>(head);
            }
            if head.len() > 64 * 1024 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "tunnel header too large",
                ));
            }
            match stream.read(&mut byte).await {
                Ok(0) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "proxy closed the tunnel",
                    ))
                }
                Ok(_) => head.push(byte[0]),
                Err(error) => return Err(error),
            }
        }
    };
    let head = tokio::time::timeout(read_timeout, read_head)
        .await
        .map_err(|_| TransportError::timeout())?
        .map_err(|_| TransportError::connection())?;
    let head_text = String::from_utf8_lossy(&head);
    let status = head_text
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(TransportError::connection)?;
    if status != 200 {
        return Err(TransportError::connection());
    }
    Ok(())
}

/// Send one HTTP/1.1 request with a verbatim request target over a fresh loopback/TCP (or TLS)
/// connection (`Connection: close`), reading the whole response. Used only for raw-path hops
/// (`http` and `https`): redirects, proxy forwarding (absolute-form for HTTP targets, CONNECT
/// for HTTPS targets), TLS roots/SNI verification, timeouts and body framing mirror the reqwest
/// path.
#[allow(clippy::too_many_arguments)]
async fn raw_http_roundtrip(
    method: &str,
    request_url: &str,
    target: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    proxy: Option<&RawProxy>,
    tls_config: &Arc<tokio_rustls::rustls::ClientConfig>,
    connect_timeout: Duration,
    read_timeout: Duration,
) -> Result<RawHttpResponse, TransportError> {
    let parsed = url::Url::parse(request_url).map_err(|_| TransportError::connection())?;
    let is_https = parsed.scheme().eq_ignore_ascii_case("https");
    let host = match parsed.host() {
        Some(url::Host::Ipv6(address)) => address.to_string(),
        Some(url::Host::Ipv4(address)) => address.to_string(),
        Some(url::Host::Domain(domain)) => domain.to_string(),
        None => return Err(TransportError::connection()),
    };
    let port = parsed
        .port_or_known_default()
        .ok_or_else(TransportError::connection)?;
    let host_display = match parsed.host() {
        Some(url::Host::Ipv6(address)) => format!("[{address}]"),
        Some(other) => other.to_string(),
        None => return Err(TransportError::connection()),
    };
    let host_header = match parsed.port() {
        Some(port) => format!("{host_display}:{port}"),
        None => host_display,
    };
    // HTTP target through an HTTP proxy: absolute-form request target
    // (`POST http://host:port/path HTTP/1.1`) with the raw `%2e%2e`/backslash path preserved
    // verbatim. HTTPS target through an HTTP proxy: CONNECT tunnel, then an origin-form request
    // inside TLS (httpx/httpcore behaviour).
    let request_target = match proxy {
        Some(_) if !is_https => format!("{}://{host_header}{target}", parsed.scheme()),
        _ => target.to_string(),
    };

    let mut payload = Vec::new();
    payload.extend_from_slice(format!("{method} {request_target} HTTP/1.1\r\n").as_bytes());
    payload.extend_from_slice(format!("Host: {host_header}\r\n").as_bytes());
    if let Some(proxy) = proxy {
        if !is_https {
            if let Some(authorization) = &proxy.authorization {
                payload.extend_from_slice(
                    format!("Proxy-Authorization: {authorization}\r\n").as_bytes(),
                );
            }
        }
    }
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("host")
            || name.eq_ignore_ascii_case("content-length")
            || name.eq_ignore_ascii_case("transfer-encoding")
            || name.eq_ignore_ascii_case("connection")
            || name.eq_ignore_ascii_case("proxy-authorization")
        {
            continue;
        }
        payload.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
    }
    payload.extend_from_slice(b"Connection: close\r\n");
    if let Some(body) = body {
        payload.extend_from_slice(format!("Content-Length: {}\r\n", body.len()).as_bytes());
    }
    payload.extend_from_slice(b"\r\n");
    if let Some(body) = body {
        payload.extend_from_slice(body);
    }

    let (connect_host, connect_port) = match proxy {
        Some(proxy) => (proxy.host.as_str(), proxy.port),
        None => (host.as_str(), port),
    };
    let mut tcp = tcp_connect(connect_host, connect_port, connect_timeout).await?;
    let raw = if is_https {
        if let Some(proxy) = proxy {
            proxy_connect_tunnel(&mut tcp, &host_header, proxy, read_timeout).await?;
        }
        // SNI/hostname verification: rustls verifies the certificate against the URL host
        // (DNS SAN for domains, IP SAN for literals) with the same trust roots as reqwest.
        let server_name = tokio_rustls::rustls::pki_types::ServerName::try_from(host.clone())
            .map_err(|_| TransportError::connection())?;
        let connector = tokio_rustls::TlsConnector::from(tls_config.clone());
        let mut tls = tokio::time::timeout(connect_timeout, connector.connect(server_name, tcp))
            .await
            .map_err(|_| TransportError::timeout())?
            .map_err(|_| TransportError::connection())?;
        raw_write(&mut tls, &payload, connect_timeout).await?;
        raw_read_to_end(&mut tls, read_timeout).await?
    } else {
        raw_write(&mut tcp, &payload, connect_timeout).await?;
        raw_read_to_end(&mut tcp, read_timeout).await?
    };
    parse_raw_http_response(&raw)
}

fn trim_ows(bytes: &[u8]) -> &[u8] {
    let mut start = 0usize;
    let mut end = bytes.len();
    while start < end && matches!(bytes[start], b' ' | b'\t') {
        start += 1;
    }
    while end > start && matches!(bytes[end - 1], b' ' | b'\t') {
        end -= 1;
    }
    &bytes[start..end]
}

/// Decode raw response header values with httpx's ascii → utf-8 → latin-1 fallback.
fn raw_header_encoding(headers: &[(String, Vec<u8>)]) -> &'static str {
    if headers.iter().all(|(_, value)| value.is_ascii()) {
        return "ascii";
    }
    if headers
        .iter()
        .all(|(_, value)| std::str::from_utf8(value).is_ok())
    {
        return "utf-8";
    }
    "iso-8859-1"
}

fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>, TransportError> {
    let mut out = Vec::new();
    loop {
        let Some(line_end) = data.windows(2).position(|window| window == b"\r\n") else {
            return Err(TransportError::connection());
        };
        let line =
            std::str::from_utf8(&data[..line_end]).map_err(|_| TransportError::connection())?;
        let size_text = line.split(';').next().unwrap_or("").trim();
        let size =
            usize::from_str_radix(size_text, 16).map_err(|_| TransportError::connection())?;
        data = &data[line_end + 2..];
        if size == 0 {
            break;
        }
        if data.len() < size + 2 {
            return Err(TransportError::connection());
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
    Ok(out)
}

/// Status, decoded headers, and body of a raw HTTP/1.1 response.
type RawHttpResponse = (u16, Vec<(String, String)>, Vec<u8>);

/// Parse a complete raw HTTP/1.1 response (reads until connection close).
fn parse_raw_http_response(raw: &[u8]) -> Result<RawHttpResponse, TransportError> {
    let header_end = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(TransportError::connection)?;
    let head = &raw[..header_end];
    let mut lines = head
        .split(|byte| *byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line));
    let status_line = lines.next().ok_or_else(TransportError::connection)?;
    let status_text = String::from_utf8_lossy(status_line);
    let mut parts = status_text.split_whitespace();
    let version = parts.next().unwrap_or("");
    if !version.starts_with("HTTP/") {
        return Err(TransportError::connection());
    }
    let status: u16 = parts
        .next()
        .and_then(|code| code.parse().ok())
        .ok_or_else(TransportError::connection)?;
    let mut raw_headers: Vec<(String, Vec<u8>)> = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some(colon) = line.iter().position(|byte| *byte == b':') else {
            continue;
        };
        let name = String::from_utf8_lossy(&line[..colon])
            .trim()
            .to_ascii_lowercase();
        raw_headers.push((name, trim_ows(&line[colon + 1..]).to_vec()));
    }
    let encoding = raw_header_encoding(&raw_headers);
    let headers: Vec<(String, String)> = raw_headers
        .iter()
        .map(|(name, value)| (name.clone(), decode_header_value(value, encoding)))
        .collect();
    let rest = &raw[header_end + 4..];
    let chunked = headers.iter().any(|(name, value)| {
        name == "transfer-encoding"
            && value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("chunked"))
    });
    let body = if chunked {
        decode_chunked(rest)?
    } else if let Some(length) = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
    {
        rest[..rest.len().min(length)].to_vec()
    } else {
        rest.to_vec()
    };
    Ok((status, headers, body))
}

/// Body stream for a buffered raw HTTP response (raw-path hops are complete, not streaming).
struct RawBodyStream {
    body: Option<Bytes>,
}

impl ByteStream for RawBodyStream {
    fn next_chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
        Box::pin(async move { Ok(self.body.take()) })
    }

    fn close(&mut self) {
        self.body = None;
    }
}

/// Local safety cap for error bodies (diagnostics only). Python/httpx read the whole body;
/// Rust truncates the **decoded** text at 4 MiB so gzip/deflate/raw bodies agree on the
/// limiting unit.
const ERROR_BODY_CAP: usize = 4 * 1024 * 1024;

impl HttpTransport for ReqwestTransport {
    fn post(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        Box::pin(async move {
            let response = self.send_following(&request).await?;
            let status = response.status();
            let headers = response.headers();
            let body = match response {
                FinalResponse::Reqwest(response) => read_response_bytes(response).await?,
                FinalResponse::Raw { body, .. } => body,
            };
            // Decode every supported Content-Encoding in reverse application order like
            // httpx's MultiDecoder (`gzip, deflate` -> inflate then gunzip). reqwest's `gzip`
            // feature already decoded single-`gzip` bodies and removed their header; deflate
            // and multi-encoding bodies pass through here.
            let mut body = decode_content_encoding(&headers, body)?;
            if !(200..300).contains(&status) && body.len() > ERROR_BODY_CAP {
                body.truncate(ERROR_BODY_CAP);
            }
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
            let status = response.status();
            let headers = response.headers();
            let stream: Box<dyn ByteStream> = match response {
                FinalResponse::Reqwest(response) => {
                    let inner: Box<dyn ByteStream> = Box::new(ReqwestByteStream {
                        response: Some(response),
                    });
                    // reqwest already decodes single-`gzip` streams (and strips the header);
                    // deflate streams are buffered and decoded like before.
                    if has_content_encoding(&headers, "deflate") {
                        Box::new(DeflateByteStream { inner, done: false })
                    } else {
                        inner
                    }
                }
                FinalResponse::Raw { body, .. } => {
                    // Raw-path responses are already buffered: decode gzip/deflate/multi
                    // encodings eagerly (same helper as `post()`) before SSE assembly.
                    let decoded = decode_content_encoding(&headers, body)?;
                    Box::new(RawBodyStream {
                        body: Some(Bytes::from(decoded)),
                    })
                }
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

async fn read_response_bytes(response: reqwest::Response) -> Result<Vec<u8>, TransportError> {
    let bytes = response
        .bytes()
        .await
        .map_err(|error| map_unary_reqwest(&error))?;
    Ok(bytes.to_vec())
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

/// httpx `GZipDecoder`: gzip (single or concatenated members) for buffered raw responses.
pub(crate) fn decode_gzip(bytes: &[u8]) -> Result<Vec<u8>, TransportError> {
    let mut out = Vec::new();
    let mut decoder = flate2::read::MultiGzDecoder::new(bytes);
    decoder
        .read_to_end(&mut out)
        .map(|_| out)
        .map_err(|_| TransportError::connection())
}

/// Decode a buffered response body from its `Content-Encoding` the way httpx's
/// `_get_content_decoder` + `MultiDecoder` do: collect every recognised token (`gzip`,
/// `deflate`, `identity`) in header order, skip unknown tokens, then apply the decoders in
/// **reverse** order (encodings are listed in the order they were applied). Decode failures
/// map to connection errors (consistent with the existing deflate mapping).
fn decode_content_encoding(
    headers: &[(String, String)],
    mut body: Vec<u8>,
) -> Result<Vec<u8>, TransportError> {
    let mut encodings: Vec<String> = Vec::new();
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("content-encoding") {
            for part in value.split(',') {
                let token = part.trim().to_ascii_lowercase();
                if matches!(token.as_str(), "gzip" | "deflate" | "identity") {
                    encodings.push(token);
                }
            }
        }
    }
    for encoding in encodings.iter().rev() {
        body = match encoding.as_str() {
            "gzip" => decode_gzip(&body)?,
            "deflate" => decode_deflate(&body)?,
            _ => body,
        };
    }
    Ok(body)
}

/// httpx `DeflateDecoder`: zlib-wrapped first, raw RFC 1951 deflate as fallback.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_proxy_parsing_matches_python_getproxies_registry() {
        // Disabled or missing ProxyServer: no proxies.
        assert_eq!(
            parse_registry_proxy(false, Some("10.0.0.1:8080")),
            ProxyConfig::default()
        );
        assert_eq!(parse_registry_proxy(true, None), ProxyConfig::default());
        assert_eq!(parse_registry_proxy(true, Some("")), ProxyConfig::default());
        // One setting for all protocols.
        let config = parse_registry_proxy(true, Some("10.0.0.1:8080"));
        assert_eq!(config.http.as_deref(), Some("http://10.0.0.1:8080"));
        assert_eq!(config.https.as_deref(), Some("http://10.0.0.1:8080"));
        assert_eq!(config.no_proxy, None);
        // Per-protocol settings; ftp is parsed but not a proxy mount.
        let config = parse_registry_proxy(
            true,
            Some("http=10.0.0.1:3128;https=10.0.0.2:3129;ftp=10.0.0.3:21"),
        );
        assert_eq!(config.http.as_deref(), Some("http://10.0.0.1:3128"));
        assert_eq!(config.https.as_deref(), Some("http://10.0.0.2:3129"));
        // Explicit scheme prefixes are kept (no double http://).
        let config = parse_registry_proxy(
            true,
            Some("http=http://proxy.example:8080;https=https://proxy.example:8443"),
        );
        assert_eq!(config.http.as_deref(), Some("http://proxy.example:8080"));
        assert_eq!(config.https.as_deref(), Some("https://proxy.example:8443"));
        // SOCKS: socks:// becomes socks4:// and fills missing http/https.
        let config = parse_registry_proxy(true, Some("socks=10.0.0.4:1080"));
        assert_eq!(config.http.as_deref(), Some("socks4://10.0.0.4:1080"));
        assert_eq!(config.https.as_deref(), Some("socks4://10.0.0.4:1080"));
        // Only http is configured: https stays direct.
        let config = parse_registry_proxy(true, Some("http=10.0.0.1:3128"));
        assert_eq!(config.http.as_deref(), Some("http://10.0.0.1:3128"));
        assert_eq!(config.https, None);
        // Malformed entry stops parsing like Python's ValueError inside the try block, but
        // keeps what was already collected.
        let config =
            parse_registry_proxy(true, Some("http=10.0.0.1:3128;garbage;https=10.0.0.2:1"));
        assert_eq!(config.http.as_deref(), Some("http://10.0.0.1:3128"));
        assert_eq!(config.https, None);
    }

    #[test]
    fn proxy_mount_matching_covers_no_proxy_forms() {
        let config = ProxyConfig {
            http: Some("http://127.0.0.1:7890".to_string()),
            https: None,
            all: None,
            no_proxy: Some(
                "127.0.0.1:9,127.0.0.0/8,localhost,.example.com,*.wild.test,exact.test,pattern.test"
                    .to_string(),
            ),
        };
        let mounts = build_proxy_mounts(&config);
        let proxy_for = |url: &str| select_proxy(url, &mounts);
        // host:port matches only that port
        assert_eq!(proxy_for("http://127.0.0.1:9/v1"), None);
        assert_eq!(
            proxy_for("http://127.0.0.1:10/v1").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        // CIDR is an exact 127.0.0.0 pattern: it does not bypass 127.0.0.1
        assert_eq!(
            proxy_for("http://127.0.0.1:10/v1").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(proxy_for("http://127.0.0.0/v1").as_deref(), None);
        // exact localhost
        assert_eq!(proxy_for("http://localhost:18789/v1"), None);
        // .example.com matches subdomains only
        assert_eq!(proxy_for("http://a.example.com/v1"), None);
        assert_eq!(
            proxy_for("http://example.com/v1").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        // bare `pattern.test` becomes `*pattern.test`: matches the domain and subdomains
        assert_eq!(proxy_for("http://host.pattern.test/v1").as_deref(), None);
        assert_eq!(proxy_for("http://pattern.test/v1"), None);
        // `*.wild.test` in NO_PROXY is not a valid httpx wildcard form; it matches nothing
        assert_eq!(
            proxy_for("http://a.wild.test/v1").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        // bare `exact.test` becomes `*exact.test`: it matches the domain and its subdomains
        assert_eq!(proxy_for("http://exact.test/v1"), None);
        assert_eq!(proxy_for("http://sub.exact.test/v1"), None);
        // ...but not a lookalike suffix without a dot boundary
        assert_eq!(
            proxy_for("http://notexact.test/v1").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        // https has no mount -> direct
        assert_eq!(proxy_for("https://api.example.org/v1"), None);

        // `localhost:8080` is not the bare `localhost` special case: it becomes `*localhost`
        // at port 8080 and matches subdomains too (Python `get_environment_proxies`).
        let config = ProxyConfig {
            http: Some("http://127.0.0.1:7890".to_string()),
            https: None,
            all: None,
            no_proxy: Some("localhost:8080".to_string()),
        };
        let mounts = build_proxy_mounts(&config);
        assert_eq!(select_proxy("http://localhost:8080/v1", &mounts), None);
        assert_eq!(select_proxy("http://sub.localhost:8080/v1", &mounts), None);
        assert_eq!(
            select_proxy("http://sub.localhost:9090/v1", &mounts).as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            select_proxy("http://localhost/v1", &mounts).as_deref(),
            Some("http://127.0.0.1:7890")
        );
    }

    #[test]
    fn raw_http_proxy_endpoint_and_basic_auth() {
        assert_eq!(base64_encode(b"user:pass"), "dXNlcjpwYXNz");
        assert_eq!(base64_encode(b"u"), "dQ==");
        assert_eq!(base64_encode(b"ab"), "YWI=");
        let proxy = parse_raw_http_proxy("http://127.0.0.1:7890").expect("http proxy");
        assert_eq!(proxy.host, "127.0.0.1");
        assert_eq!(proxy.port, 7890);
        assert_eq!(proxy.authorization, None);
        let proxy = parse_raw_http_proxy("http://user:pass@127.0.0.1:7890").expect("auth proxy");
        assert_eq!(proxy.authorization.as_deref(), Some("Basic dXNlcjpwYXNz"));
        // Percent-encoded proxy credentials are unquoted like httpx.
        let proxy = parse_raw_http_proxy("http://u%40ser:p%3Ass@proxy.example").expect("quoted");
        assert_eq!(proxy.port, 80);
        assert_eq!(
            proxy.authorization.as_deref(),
            Some(format!("Basic {}", base64_encode(b"u@ser:p:ss")).as_str())
        );
        // Only plain http:// proxies are forwarded by the raw path; other schemes fall back.
        assert!(parse_raw_http_proxy("https://127.0.0.1:7890").is_none());
        assert!(parse_raw_http_proxy("socks4://127.0.0.1:1080").is_none());
    }
}
