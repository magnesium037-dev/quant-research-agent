//! Bounded public HTTP(S) fetch: manual redirect loop, per-hop DNS validation and
//! address pinning, total deadline, response-size and Content-Encoding limits.

use crate::model::{
    Limits, MaterialError, ERR_ENCODING, ERR_FETCH_TIMEOUT, ERR_NETWORK, ERR_ONLY_PUBLIC,
    ERR_REDIRECT, ERR_SIZE,
};
use crate::policy::resolve_hop;
use crate::{Options, TlsMode};
use reqwest::header::{
    HeaderMap, HeaderName, ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE,
    LOCATION,
};
use reqwest::{Certificate, Client};
use std::sync::Once;
use std::time::Instant;

/// Result of a successful fetch: raw body, `Content-Type` header (or `""`), final URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub body: Vec<u8>,
    pub content_type: String,
    pub final_url: String,
}

fn install_crypto_provider() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // rustls 0.23.49 deprecates the ring provider for post-quantum reasons; ring is
        // chosen here because aws-lc-sys does not build in this offline Windows toolchain.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

fn fetch_timeout() -> MaterialError {
    MaterialError::timeout(ERR_FETCH_TIMEOUT)
}

fn network_error() -> MaterialError {
    MaterialError::value(ERR_NETWORK)
}

fn map_reqwest_error(err: &reqwest::Error) -> MaterialError {
    if err.is_timeout() {
        fetch_timeout()
    } else {
        network_error()
    }
}

/// Python `http.client` decodes header bytes as latin-1; mirror that so non-ASCII
/// header values are compared exactly like the old implementation.
fn header_latin1(headers: &HeaderMap, name: HeaderName) -> Option<String> {
    headers
        .get(name)
        .map(|value| value.as_bytes().iter().map(|&b| b as char).collect())
}

/// Parse a header value like Python `int(value)` (ASCII decimal, surrounding
/// whitespace, optional sign, single underscores between digits).
fn python_int(raw: &str) -> Result<i128, ()> {
    let trimmed = raw.trim_matches(|c: char| c.is_whitespace());
    if trimmed.is_empty() {
        return Err(());
    }
    let (negative, digits_part) = match trimmed.as_bytes()[0] {
        b'+' => (false, &trimmed[1..]),
        b'-' => (true, &trimmed[1..]),
        _ => (false, trimmed),
    };
    if digits_part.is_empty() {
        return Err(());
    }
    let bytes = digits_part.as_bytes();
    let mut digits = String::with_capacity(bytes.len());
    for i in 0..bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            digits.push(b as char);
        } else if b == b'_'
            && i > 0
            && bytes[i - 1].is_ascii_digit()
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_digit()
        {
            // Python int("1_0") == 10; a single underscore between digits is allowed.
        } else {
            return Err(());
        }
    }
    if digits.len() > 30 {
        // Preserve Python's size outcome for arbitrarily large integers: negative -> size
        // error, positive -> exceeds limit.
        return Ok(if negative { i128::MIN } else { i128::MAX });
    }
    let value: i128 = digits.parse().map_err(|_| ())?;
    Ok(if negative { -value } else { value })
}

fn build_client(
    options: &Options,
    override_host: Option<&str>,
    address: std::net::SocketAddr,
    remaining: std::time::Duration,
) -> Result<Client, MaterialError> {
    let mut headers = HeaderMap::new();
    headers.insert(
        ACCEPT_ENCODING,
        "identity".parse().expect("static header value"),
    );
    let mut builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .http1_only()
        .referer(false)
        .user_agent("qagent/0.1")
        .retry(reqwest::retry::never())
        .default_headers(headers)
        .pool_max_idle_per_host(0)
        .timeout(remaining)
        .connect_timeout(remaining);
    if let Some(host) = override_host {
        builder = builder.resolve_to_addrs(host, &[address]);
    }
    if let TlsMode::CustomRoots(pems) = &options.tls {
        let certs: Vec<Certificate> = pems
            .iter()
            .map(|pem| Certificate::from_pem(pem))
            .collect::<Result<_, _>>()
            .map_err(|_| network_error())?;
        builder = builder.tls_certs_only(certs);
    }
    builder.build().map_err(|_| network_error())
}

/// Fetch a public HTTP(S) URL with an externally supplied deadline. Timeouts return
/// `TimeoutError("Material download timed out")` (the `_fetch`-level message).
pub(crate) async fn fetch_with_deadline(
    raw_url: &str,
    limits: &Limits,
    options: &Options,
    deadline: Instant,
) -> Result<Fetched, MaterialError> {
    install_crypto_provider();
    let mut current = raw_url.to_owned();
    let mut hop = 0usize;
    loop {
        // Python `_fetch`: `for hop in range(4)` with at most 3 redirects followed.
        if hop > limits.max_redirects {
            return Err(MaterialError::value(ERR_REDIRECT));
        }
        if deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .is_none()
        {
            return Err(fetch_timeout());
        }
        let tokio_deadline = tokio::time::Instant::from_std(deadline);

        // Resolve and validate this hop's host. Spawn-blocking keeps the blocking system
        // resolver off the async worker; the timeout stops waiting, though a stuck
        // getaddrinfo thread cannot be killed (documented in PORT-NOTES.md).
        let raw_for_lookup = current.clone();
        let policy = options.policy;
        let resolver = options.resolver.clone();
        let resolved = match tokio::time::timeout_at(
            tokio_deadline,
            tokio::task::spawn_blocking(move || {
                resolve_hop(&raw_for_lookup, &policy, resolver.as_ref())
            }),
        )
        .await
        {
            Err(_) => return Err(fetch_timeout()),
            Ok(Err(_)) => return Err(network_error()),
            Ok(Ok(Err(err))) => return Err(err),
            Ok(Ok(Ok(hop))) => hop,
        };

        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(fetch_timeout)?;
        let client = build_client(
            options,
            resolved.override_host.as_deref(),
            resolved.address,
            remaining,
        )?;
        let request = client
            .get(resolved.url.clone())
            .header(ACCEPT_ENCODING, "identity");
        let response = match tokio::time::timeout_at(tokio_deadline, request.send()).await {
            Err(_) => return Err(fetch_timeout()),
            Ok(Err(err)) => return Err(map_reqwest_error(&err)),
            Ok(Ok(response)) => response,
        };
        let status = response.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let location = header_latin1(response.headers(), LOCATION).filter(|l| !l.is_empty());
            // Missing Location or already on the last allowed request -> same error.
            let Some(location) = location else {
                return Err(MaterialError::value(ERR_REDIRECT));
            };
            if hop == limits.max_redirects {
                return Err(MaterialError::value(ERR_REDIRECT));
            }
            let joined = resolved
                .url
                .join(&location)
                .map_err(|_| MaterialError::value(ERR_ONLY_PUBLIC))?;
            current = joined.to_string();
            hop += 1;
            continue;
        }
        if status != 200 {
            return Err(MaterialError::value(format!(
                "Document unavailable: HTTP {status}"
            )));
        }

        let content_type = header_latin1(response.headers(), CONTENT_TYPE).unwrap_or_default();
        // Python checks Content-Length first, then Content-Encoding.
        if let Some(raw_length) = header_latin1(response.headers(), CONTENT_LENGTH) {
            let length = python_int(&raw_length).map_err(|_| {
                MaterialError::value(format!(
                    "invalid literal for int() with base 10: '{raw_length}'"
                ))
            })?;
            if length < 0 || length > limits.max_bytes as i128 {
                return Err(MaterialError::value(ERR_SIZE));
            }
        }
        let encoding = header_latin1(response.headers(), CONTENT_ENCODING)
            .unwrap_or_else(|| "identity".to_owned())
            .to_lowercase();
        if encoding != "identity" {
            return Err(MaterialError::value(ERR_ENCODING));
        }

        let mut response = response;
        let mut body: Vec<u8> = Vec::new();
        loop {
            if Instant::now() >= deadline {
                return Err(fetch_timeout());
            }
            let chunk = match tokio::time::timeout_at(tokio_deadline, response.chunk()).await {
                Err(_) => return Err(fetch_timeout()),
                Ok(Err(err)) => return Err(map_reqwest_error(&err)),
                Ok(Ok(None)) => break,
                Ok(Ok(Some(chunk))) => chunk,
            };
            if body.len().saturating_add(chunk.len()) > limits.max_bytes {
                return Err(MaterialError::value(ERR_SIZE));
            }
            body.extend_from_slice(&chunk);
            if body.len() > limits.max_bytes {
                return Err(MaterialError::value(ERR_SIZE));
            }
        }
        return Ok(Fetched {
            body,
            content_type,
            final_url: current,
        });
    }
}
