//! Base-URL validation (`urlsplit` rules) and `chat/completions` endpoint assembly (httpx URL
//! normalization), ported to match Python 3.12 + httpx 0.28 + openai 2.54 exactly.
//!
//! Two layers:
//!
//! 1. `agent.client_from_env` uses `urllib.parse.urlsplit` + checks:
//!    - only `https`, or `http` to literal loopback `127.0.0.1`/`::1`;
//!    - hostname present; no embedded username/password; no non-empty query/fragment;
//!    - `.port` must be ASCII digits only (empty port is `None`), `0..=65535`.
//!
//!    `urlsplit` lstrips C0/space only (trailing spaces are kept), removes `\t\r\n` anywhere,
//!    and validates bracketed hosts (IPv6/IPvFuture; IPv4-in-brackets and malformed hosts
//!    raise raw `ValueError` texts).
//!
//! 2. The OpenAI SDK wraps the ORIGINAL `base_url` in `httpx.URL` (control chars → `InvalidURL`;
//!    spaces/backslashes/percent-encoded dot segments normalized per httpx's RFC 3986 parser),
//!    appends a trailing `/` to `raw_path` (path + `?query`), then merges relative
//!    `chat/completions`. The endpoint builder reproduces that, including empty `?`/`#`
//!    suffixes and empty userinfo `:@`.
//!
//! Error order matches `client_from_env`: urlsplit errors (raw `ValueError` text) → rule
//! message → port message → `InvalidURL` (non-`ValueError`, visible as its class name).

use std::net::Ipv6Addr;

use crate::error::ModelError;
use crate::pyjson;

pub const URL_RULE_MESSAGE: &str = "LLM_BASE_URL 须为无内嵌凭据的 HTTPS 或字面回环 IP HTTP 地址";
pub const PORT_MESSAGE: &str = "LLM_BASE_URL 端口无效";

fn invalid_ipv6() -> ModelError {
    // urlsplit raises ValueError("Invalid IPv6 URL") before client_from_env can project it.
    ModelError::value_error("Invalid IPv6 URL")
}

fn invalid_url(message: impl Into<String>) -> ModelError {
    // httpx.InvalidURL is not a ValueError: only the class name is report-visible.
    ModelError::exception("InvalidURL", message)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SplitUrl {
    scheme: String,
    netloc: String,
    path: String,
    query: String,
    fragment: String,
    username: Option<String>,
    password: Option<String>,
    hostname: Option<String>,
    port: Result<Option<u16>, ()>,
}

fn is_ipv4_strict(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    parts.iter().all(|part| {
        !part.is_empty()
            && part.len() <= 3
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && (part == &"0" || !part.starts_with('0'))
            && part.parse::<u16>().is_ok_and(|value| value <= 255)
    })
}

fn is_ipv6(text: &str) -> bool {
    let base = text.split('%').next().unwrap_or(text);
    base.parse::<Ipv6Addr>().is_ok()
}

/// `_check_bracketed_host(hostname)`.
fn check_bracketed_host(hostname: &str) -> Result<(), ModelError> {
    if let Some(rest) = hostname.strip_prefix('v') {
        // IPvFuture: \Av[a-fA-F0-9]+\..+\Z
        if rest.len() >= 2 {
            let hex_len = rest
                .bytes()
                .take_while(|byte| byte.is_ascii_hexdigit())
                .count();
            let remainder = &rest[hex_len..];
            if hex_len > 0 && remainder.starts_with('.') && remainder.len() > 1 {
                return Ok(());
            }
        }
        return Err(ModelError::value_error("IPvFuture address is invalid"));
    }
    if is_ipv4_strict(hostname) {
        return Err(ModelError::value_error(
            "An IPv4 address cannot be in brackets",
        ));
    }
    if is_ipv6(hostname) {
        return Ok(());
    }
    Err(ModelError::value_error(format!(
        "'{hostname}' does not appear to be an IPv4 or IPv6 address"
    )))
}

/// `_check_bracketed_netloc(netloc)`.
fn check_bracketed_netloc(netloc: &str) -> Result<(), ModelError> {
    let hostinfo = netloc
        .rsplit_once('@')
        .map(|(_, after)| after)
        .unwrap_or(netloc);
    let (before_bracket, open, bracketed) = match hostinfo.split_once('[') {
        Some((before, after)) => (before, true, after),
        None => ("", false, hostinfo),
    };
    if open {
        if !before_bracket.is_empty() {
            return Err(invalid_ipv6());
        }
        let (hostname, port) = bracketed.split_once(']').unwrap_or((bracketed, ""));
        if !port.is_empty() && !port.starts_with(':') {
            return Err(invalid_ipv6());
        }
        check_bracketed_host(hostname)?;
    } else {
        let (hostname, _) = hostinfo.split_once(':').unwrap_or((hostinfo, ""));
        check_bracketed_host(hostname)?;
    }
    Ok(())
}

/// Python 3.12 `SplitResult.port`: empty → None; ASCII digits only; `int(port)` in
/// `0..=65535`. (No whitespace trimming, signs, or underscores; those raise ValueError.)
fn parse_urlsplit_port(text: &str) -> Result<Option<u16>, ()> {
    if text.is_empty() {
        return Ok(None);
    }
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(());
    }
    match text.parse::<u64>() {
        Ok(value) if value <= 65535 => Ok(Some(value as u16)),
        _ => Err(()),
    }
}

/// A close port of CPython 3.12's `urllib.parse.urlsplit` (lstrip C0/space only, remove
/// tab/CR/LF anywhere, bracket validation, port text).
fn split_url(input: &str) -> Result<SplitUrl, ModelError> {
    let stripped: String = input
        .trim_start_matches(|ch: char| (ch as u32) <= 0x20)
        .chars()
        .filter(|ch| !matches!(ch, '\t' | '\r' | '\n'))
        .collect();

    let mut scheme = String::new();
    let mut rest = stripped.as_str();
    if let Some(colon) = stripped.find(':') {
        let candidate = &stripped[..colon];
        let before_delimiter = !candidate.contains(['/', '?', '#']);
        let mut chars = candidate.chars();
        let valid = before_delimiter
            && chars
                .next()
                .map(|ch| ch.is_ascii_alphabetic())
                .unwrap_or(false)
            && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'));
        if valid {
            scheme = candidate.to_ascii_lowercase();
            rest = &stripped[colon + 1..];
        }
    }

    let mut netloc = "";
    if let Some(after) = rest.strip_prefix("//") {
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        netloc = &after[..end];
        rest = &after[end..];
    }
    if netloc.contains('[') != netloc.contains(']') {
        return Err(invalid_ipv6());
    }
    if netloc.contains('[') && netloc.contains(']') {
        check_bracketed_netloc(netloc)?;
    }

    let (rest, fragment) = match rest.find('#') {
        Some(index) => (&rest[..index], rest[index + 1..].to_string()),
        None => (rest, String::new()),
    };
    let (path, query) = match rest.find('?') {
        Some(index) => (&rest[..index], rest[index + 1..].to_string()),
        None => (rest, String::new()),
    };

    // netloc = [userinfo@]host[:port]
    let (userinfo, hostinfo) = match netloc.rfind('@') {
        Some(index) => (&netloc[..index], &netloc[index + 1..]),
        None => ("", netloc),
    };
    let (username, password) = match userinfo.find(':') {
        Some(index) => (
            Some(userinfo[..index].to_string()),
            Some(userinfo[index + 1..].to_string()),
        ),
        None if userinfo.is_empty() => (None, None),
        None => (Some(userinfo.to_string()), None),
    };

    let (hostname, port_text): (Option<String>, Option<String>) =
        if let Some(after_bracket) = hostinfo.strip_prefix('[') {
            let Some(end) = after_bracket.find(']') else {
                return Err(invalid_ipv6());
            };
            let host = &after_bracket[..end];
            let tail = &after_bracket[end + 1..];
            let port = if tail.is_empty() {
                None
            } else if let Some(port) = tail.strip_prefix(':') {
                Some(port.to_string())
            } else {
                return Err(invalid_ipv6());
            };
            // Scoped IPv6 zone is preserved and not lowercased (CPython `hostname` property).
            let hostname = if let Some((base, zone)) = host.split_once('%') {
                format!("{}%{}", base.to_ascii_lowercase(), zone)
            } else {
                host.to_ascii_lowercase()
            };
            (Some(hostname), port)
        } else {
            let (host, port) = match hostinfo.find(':') {
                Some(index) => (&hostinfo[..index], Some(hostinfo[index + 1..].to_string())),
                None => (hostinfo, None),
            };
            let hostname = if host.is_empty() {
                None
            } else {
                Some(host.to_ascii_lowercase())
            };
            (hostname, port)
        };

    let port = parse_urlsplit_port(port_text.as_deref().unwrap_or(""));

    Ok(SplitUrl {
        scheme,
        netloc: netloc.to_string(),
        path: path.to_string(),
        query,
        fragment,
        username,
        password,
        hostname,
        port,
    })
}

/// Validate `LLM_BASE_URL` exactly like `client_from_env` (urlsplit + rule + port).
pub fn validate_base_url(base_url: &str) -> Result<(), ModelError> {
    let url = split_url(base_url)?;
    let local_http =
        url.scheme == "http" && matches!(url.hostname.as_deref(), Some("127.0.0.1") | Some("::1"));
    let has_credentials = url
        .username
        .as_deref()
        .is_some_and(|value| !value.is_empty())
        || url
            .password
            .as_deref()
            .is_some_and(|value| !value.is_empty());
    if (url.scheme != "https" && !local_http)
        || url.hostname.is_none()
        || has_credentials
        || !url.query.is_empty()
        || !url.fragment.is_empty()
    {
        return Err(ModelError::value_error(URL_RULE_MESSAGE));
    }
    if url.port.is_err() {
        return Err(ModelError::value_error(PORT_MESSAGE));
    }
    let _ = url.netloc;
    Ok(())
}

// ---------------------------------------------------------------------------- httpx URL model

const UNRESERVED: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
/// httpx `PATH_SAFE`: printable ASCII minus space, `"`, `#`, `<`, `>`, `?`, `` ` ``, `{`, `}`.
const PATH_EXCLUDED: &[u8] = &[0x20, 0x22, 0x23, 0x3C, 0x3E, 0x3F, 0x60, 0x7B, 0x7D];
/// httpx `QUERY_SAFE`: printable ASCII minus space, `"`, `#`, `<`, `>`.
const QUERY_EXCLUDED: &[u8] = &[0x20, 0x22, 0x23, 0x3C, 0x3E];
/// httpx `FRAG_SAFE`: printable ASCII minus space, `"`, `<`, `>`, `` ` ``.
const FRAG_EXCLUDED: &[u8] = &[0x20, 0x22, 0x3C, 0x3E, 0x60];
/// httpx `USERINFO_SAFE`: printable ASCII minus space, `"`, `#`, `<`, `>`, `?`, `` ` ``, `{`,
/// `}`, `/`, `;`, `=`, `@`, `[`, `\`, `]`, `^`, `|` (note `:` is kept).
const USERINFO_EXCLUDED: &[u8] = &[
    0x20, 0x22, 0x23, 0x3C, 0x3E, 0x3F, 0x60, 0x7B, 0x7D, 0x2F, 0x3B, 0x3D, 0x40, 0x5B, 0x5C, 0x5D,
    0x5E, 0x7C,
];
/// httpx host safe set: unreserved + SUB_DELIMS + WHATWG_SAFE (`"` `` ` `` `{}` `%` `|` `\`).
const HOST_EXTRA_SAFE: &str = "!$&'()*+,;=\"`{}%|\\";

fn safe_char(ch: char, excluded: &[u8]) -> bool {
    if UNRESERVED.contains(ch) {
        return true;
    }
    let code = ch as u32;
    (0x20..0x7F).contains(&code) && !excluded.contains(&(code as u8))
}

fn host_safe(ch: char) -> bool {
    UNRESERVED.contains(ch) || HOST_EXTRA_SAFE.contains(ch)
}

fn percent_char(ch: char, out: &mut String) {
    let mut buffer = [0u8; 4];
    for byte in ch.encode_utf8(&mut buffer).as_bytes() {
        use std::fmt::Write as _;
        let _ = write!(out, "%{byte:02X}");
    }
}

/// httpx `quote(string, safe)`: preserve existing `%XX` escapes, percent-encode the rest.
fn httpx_quote(text: &str, excluded: &[u8]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '%'
            && index + 2 < chars.len()
            && chars[index + 1].is_ascii_hexdigit()
            && chars[index + 2].is_ascii_hexdigit()
        {
            out.push('%');
            out.push(chars[index + 1]);
            out.push(chars[index + 2]);
            index += 3;
            continue;
        }
        if safe_char(ch, excluded) {
            out.push(ch);
        } else {
            percent_char(ch, &mut out);
        }
        index += 1;
    }
    out
}

/// `normalize_path`: drop literal `.` and `..` segments (percent-encoded dots are preserved).
fn normalize_path(path: &str) -> String {
    if !path.contains('.') {
        return path.to_string();
    }
    let components: Vec<&str> = path.split('/').collect();
    if !components.contains(&".") && !components.contains(&"..") {
        return path.to_string();
    }
    let mut output: Vec<&str> = Vec::new();
    for component in components {
        if component == "." {
            continue;
        }
        if component == ".." {
            if !output.is_empty() && output != [""] {
                output.pop();
            }
        } else {
            output.push(component);
        }
    }
    output.join("/")
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HttpxUrl {
    scheme: String,
    userinfo: String,
    host: String,
    port: Option<u64>,
    path: String,
    query: Option<String>,
    fragment: Option<String>,
}

impl HttpxUrl {
    fn authority(&self) -> String {
        let mut out = String::new();
        if !self.userinfo.is_empty() {
            out.push_str(&self.userinfo);
            out.push('@');
        }
        if self.host.contains(':') {
            out.push('[');
            out.push_str(&self.host);
            out.push(']');
        } else {
            out.push_str(&self.host);
        }
        if let Some(port) = self.port {
            use std::fmt::Write as _;
            let _ = write!(out, ":{port}");
        }
        out
    }

    fn raw_path(&self) -> String {
        let mut path = if self.path.is_empty() {
            "/".to_string()
        } else {
            self.path.clone()
        };
        if let Some(query) = &self.query {
            path.push('?');
            path.push_str(query);
        }
        path
    }

    fn render(&self) -> String {
        let authority = self.authority();
        let mut out = String::new();
        if !self.scheme.is_empty() {
            out.push_str(&self.scheme);
            out.push(':');
        }
        if !authority.is_empty() {
            out.push_str("//");
            out.push_str(&authority);
        }
        out.push_str(&self.path);
        if let Some(query) = &self.query {
            out.push('?');
            out.push_str(query);
        }
        if let Some(fragment) = &self.fragment {
            out.push('#');
            out.push_str(fragment);
        }
        out
    }
}

fn encode_host(host: &str) -> Result<String, ModelError> {
    if host.is_empty() {
        return Ok(String::new());
    }
    if host.split('.').count() == 4
        && host
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        if !is_ipv4_strict(host) {
            return Err(invalid_url(format!("Invalid IPv4 address: {host:?}")));
        }
        return Ok(host.to_string());
    }
    if host.starts_with('[') && host.ends_with(']') {
        let inner = &host[1..host.len() - 1];
        if !is_ipv6(inner) {
            return Err(invalid_url(format!("Invalid IPv6 address: {host:?}")));
        }
        return Ok(inner.to_string());
    }
    if host.is_ascii() {
        // WHATWG_SAFE = '"`{}%|\' (plus SUB_DELIMS); lowercase first.
        let lowered = host.to_ascii_lowercase();
        let mut out = String::new();
        let mut index = 0usize;
        let chars: Vec<char> = lowered.chars().collect();
        while index < chars.len() {
            let ch = chars[index];
            if ch == '%'
                && index + 2 < chars.len()
                && chars[index + 1].is_ascii_hexdigit()
                && chars[index + 2].is_ascii_hexdigit()
            {
                out.push('%');
                out.push(chars[index + 1]);
                out.push(chars[index + 2]);
                index += 3;
                continue;
            }
            if host_safe(ch) {
                out.push(ch);
            } else {
                percent_char(ch, &mut out);
            }
            index += 1;
        }
        return Ok(out);
    }
    // Non-ASCII hosts: httpx/pydantic use strict IDNA2008 (`idna.encode(host.lower())`), which
    // rejects the characters UTS-46 would silently map or strip (fullwidth forms, symbols,
    // format characters, compatibility forms, non-NFC combining marks). Validate strictly
    // first, then let the `url` crate produce the A-label (it matches IDNA2008 for the
    // accepted letters/digits, e.g. `例子.测试`, `faß.de`).
    let normalized = validate_idna_host(host, "Invalid IDNA hostname: {host:?}")?;
    match url::Url::parse(&format!("http://{normalized}/")) {
        Ok(parsed) => Ok(parsed
            .host_str()
            .map(str::to_string)
            .unwrap_or_else(|| normalized.to_ascii_lowercase())),
        Err(_) => Err(invalid_url(format!("Invalid IDNA hostname: {host:?}"))),
    }
}

/// Characters that UTS-46 maps or ignores but strict IDNA2008 rejects on the Python side
/// (fullwidth/halfwidth forms, enclosed/circled forms, superscripts/subscripts, ligatures,
/// math alphanumerics).
fn is_uts46_mapped_char(ch: char) -> bool {
    let code = ch as u32;
    matches!(
        code,
        0x2070..=0x209F
            | 0x2150..=0x218F
            | 0x2460..=0x24FF
            | 0x3200..=0x33FF
            | 0xFB00..=0xFB4F
            | 0xFF00..=0xFFEF
            | 0x1D400..=0x1D7FF
            | 0x1F100..=0x1F1FF
            | 0x2F800..=0x2FA1F
    )
}

/// Strict IDNA2008 host validation (label separators `。．｡` normalized to `.`, Unicode
/// lowercase, no empty/hyphen-edged labels, no disallowed hyphens in positions 3-4, and only
/// letters/digits in IDNA2008-valid labels). Returns the normalized Unicode host.
fn validate_idna_host(host: &str, message: &str) -> Result<String, ModelError> {
    let reject = || invalid_url(message.replace("{host:?}", &format!("{host:?}")));
    let lowered: String = host.chars().flat_map(char::to_lowercase).collect();
    let mut labels: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in lowered.chars() {
        if matches!(ch, '.' | '\u{3002}' | '\u{ff0e}' | '\u{ff61}') {
            labels.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }
    labels.push(current);
    let last = labels.len() - 1;
    for (index, label) in labels.iter().enumerate() {
        if label.is_empty() {
            // A single trailing dot is allowed (`例子.com.`); leading/middle empty labels are not.
            if index == last && index > 0 {
                continue;
            }
            return Err(reject());
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(reject());
        }
        let bytes = label.as_bytes();
        if bytes.len() >= 4 && &bytes[2..4] == b"--" && !label.starts_with("xn--") {
            return Err(reject());
        }
        if label.starts_with("xn--") {
            if !label.is_ascii() {
                return Err(reject());
            }
            continue;
        }
        for ch in label.chars() {
            let allowed = if ch.is_ascii() {
                ch.is_ascii_alphanumeric() || ch == '-'
            } else {
                (ch.is_alphabetic() || pyjson::python_decimal_digit(ch).is_some())
                    && !is_uts46_mapped_char(ch)
            };
            if !allowed {
                return Err(reject());
            }
        }
    }
    Ok(labels.join("."))
}

/// httpx `normalize_port`: Python `int(port)`, default ports for http/https/ws/wss/ftp
/// normalized away.
fn normalize_httpx_port(port: Option<&str>, scheme: &str) -> Result<Option<u64>, ModelError> {
    let Some(port) = port else {
        return Ok(None);
    };
    if port.is_empty() {
        return Ok(None);
    }
    let Some(canonical) = pyjson::parse_python_int(port) else {
        return Err(invalid_url(format!("Invalid port: {port:?}")));
    };
    let value: u64 = canonical
        .parse()
        .map_err(|_| invalid_url(format!("Invalid port: {port:?}")))?;
    let default = match scheme {
        "ftp" => Some(21),
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        _ => None,
    };
    if Some(value) == default {
        Ok(None)
    } else {
        Ok(Some(value))
    }
}

/// httpx `urlparse(url)` (RFC 3986 parser/normalizer) for the original `base_url`.
fn parse_httpx_url(url: &str) -> Result<HttpxUrl, ModelError> {
    if url.chars().count() > 65536 {
        return Err(invalid_url("URL too long"));
    }
    if let Some((index, ch)) = url
        .chars()
        .enumerate()
        .find(|(_, ch)| ch.is_ascii() && !ch.is_ascii_graphic() && *ch != ' ')
    {
        // isprintable() for ASCII is 0x20..=0x7E; DEL and controls are rejected.
        return Err(invalid_url(format!(
            "Invalid non-printable ASCII character in URL, {ch:?} at position {index}."
        )));
    }
    let chars: Vec<char> = url.chars().collect();
    let mut index = 0usize;
    // Optional scheme: ([a-zA-Z][a-zA-Z0-9+.-]*):
    let mut scheme = String::new();
    if chars.first().is_some_and(|ch| ch.is_ascii_alphabetic()) {
        let mut end = 1usize;
        while end < chars.len()
            && (chars[end].is_ascii_alphanumeric() || matches!(chars[end], '+' | '-' | '.'))
        {
            end += 1;
        }
        if chars.get(end) == Some(&':') {
            scheme = chars[..end].iter().collect::<String>().to_ascii_lowercase();
            index = end + 1;
        }
    }
    // Optional authority: //[^/?#]*
    let mut authority = String::new();
    if index + 1 < chars.len() && chars[index] == '/' && chars[index + 1] == '/' {
        index += 2;
        let start = index;
        while index < chars.len() && !matches!(chars[index], '/' | '?' | '#') {
            index += 1;
        }
        authority = chars[start..index].iter().collect();
    }
    // path: [^?#]*
    let path_start = index;
    while index < chars.len() && !matches!(chars[index], '?' | '#') {
        index += 1;
    }
    let path: String = chars[path_start..index].iter().collect();
    // query: (?:\?([^#]*))?  fragment: (?:#(.*))?
    let mut query: Option<String> = None;
    if chars.get(index) == Some(&'?') {
        index += 1;
        let start = index;
        while index < chars.len() && chars[index] != '#' {
            index += 1;
        }
        query = Some(chars[start..index].iter().collect());
    }
    let mut fragment: Option<String> = None;
    if chars.get(index) == Some(&'#') {
        index += 1;
        fragment = Some(chars[index..].iter().collect());
    }

    // AUTHORITY_REGEX: (?:(userinfo)@)?(host):?(port)?
    let (raw_userinfo, hostport) = match authority.rsplit_once('@') {
        Some((userinfo, host)) => (userinfo.to_string(), host.to_string()),
        None => (String::new(), authority.clone()),
    };
    let (raw_host, raw_port): (String, Option<String>) = if hostport.starts_with('[') {
        match hostport.rfind(']') {
            Some(end) => {
                let host = hostport[..=end].to_string();
                let rest = &hostport[end + 1..];
                let port = rest.strip_prefix(':').unwrap_or(rest);
                let port = if rest.is_empty() {
                    None
                } else if rest.starts_with(':') {
                    Some(port.to_string())
                } else {
                    Some(rest.to_string())
                };
                (host, port)
            }
            None => (hostport.clone(), None),
        }
    } else {
        match hostport.split_once(':') {
            Some((host, port)) => (host.to_string(), Some(port.to_string())),
            None => (hostport.clone(), None),
        }
    };

    let parsed_scheme = scheme.to_ascii_lowercase();
    let parsed_userinfo = httpx_quote(&raw_userinfo, USERINFO_EXCLUDED);
    let parsed_host = encode_host(&raw_host)?;
    let parsed_port = normalize_httpx_port(raw_port.as_deref(), &parsed_scheme)?;
    let has_scheme = !parsed_scheme.is_empty();
    let has_authority =
        !parsed_userinfo.is_empty() || !parsed_host.is_empty() || parsed_port.is_some();
    validate_path(&path, has_scheme, has_authority)?;
    let path = if has_scheme || has_authority {
        normalize_path(&path)
    } else {
        path
    };
    Ok(HttpxUrl {
        scheme: parsed_scheme,
        userinfo: parsed_userinfo,
        host: parsed_host,
        port: parsed_port,
        path: httpx_quote(&path, PATH_EXCLUDED),
        query: query.map(|value| httpx_quote(&value, QUERY_EXCLUDED)),
        fragment: fragment.map(|value| httpx_quote(&value, FRAG_EXCLUDED)),
    })
}

fn validate_path(path: &str, has_scheme: bool, has_authority: bool) -> Result<(), ModelError> {
    if has_authority && !path.is_empty() && !path.starts_with('/') {
        return Err(invalid_url(
            "For absolute URLs, path must be empty or begin with '/'",
        ));
    }
    if !has_scheme && !has_authority {
        if path.starts_with("//") {
            return Err(invalid_url(
                "Relative URLs cannot have a path starting with '//'",
            ));
        }
        if path.starts_with(':') {
            return Err(invalid_url(
                "Relative URLs cannot have a path starting with ':'",
            ));
        }
    }
    Ok(())
}

impl HttpxUrl {
    /// `URL.copy_with(raw_path=...)`: partition `raw_path` into path and query, re-normalize
    /// path, preserve scheme/userinfo/host/port/fragment.
    fn with_raw_path(&self, raw_path: &str) -> Result<Self, ModelError> {
        let (path, query) = match raw_path.split_once('?') {
            Some((path, query)) => (path.to_string(), Some(query.to_string())),
            None => (raw_path.to_string(), None),
        };
        let has_scheme = !self.scheme.is_empty();
        let has_authority =
            !self.userinfo.is_empty() || !self.host.is_empty() || self.port.is_some();
        validate_path(&path, has_scheme, has_authority)?;
        let path = if has_scheme || has_authority {
            normalize_path(&path)
        } else {
            path
        };
        Ok(Self {
            path: httpx_quote(&path, PATH_EXCLUDED),
            query: query.map(|value| httpx_quote(&value, QUERY_EXCLUDED)),
            ..self.clone()
        })
    }
}

/// Reproduce openai's `_enforce_trailing_slash(httpx.URL(base_url))` +
/// `_prepare_url("chat/completions")`.
fn build_endpoint(base_url: &str) -> Result<String, ModelError> {
    let base = parse_httpx_url(base_url)?;
    let raw_path = base.raw_path();
    let base = if raw_path.ends_with('/') {
        base
    } else {
        base.with_raw_path(&format!("{raw_path}/"))?
    };
    let merged_raw = format!("{}chat/completions", base.raw_path());
    let merged = base.with_raw_path(&merged_raw)?;
    Ok(merged.render())
}

/// Validate the base URL and build the full `chat/completions` endpoint. `client_from_env`
/// performs `urlsplit` + rule + port checks first; the endpoint then applies httpx URL
/// normalization (`InvalidURL` for control characters / invalid hosts).
pub fn chat_completions_endpoint(base_url: &str) -> Result<String, ModelError> {
    validate_base_url(base_url)?;
    build_endpoint(base_url)
}

// ---------------------------------------------------------------------------- redirects

/// One resolved redirect hop (httpx `_redirect_url` + `_redirect_headers` decisions).
#[derive(Debug, Clone)]
pub(crate) struct RedirectTarget {
    /// Full resolved URL (may contain userinfo/fragment); the base for the next hop.
    pub url: String,
    /// URL handed to the HTTP client: like `url` but without userinfo, because httpx never
    /// turns redirect-URL userinfo into a `Basic` auth header (reqwest would).
    pub request_url: String,
    pub same_origin: bool,
    pub https_upgrade: bool,
}

fn redirect_port(url: &HttpxUrl) -> Option<u64> {
    url.port.or(match url.scheme.as_str() {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    })
}

fn render_without_userinfo(url: &HttpxUrl) -> String {
    let stripped = HttpxUrl {
        userinfo: String::new(),
        ..url.clone()
    };
    stripped.render()
}

/// CPython `urllib.parse.urljoin` path resolution (`posixpath`-free, segment by segment).
fn urljoin_path(base_path: &str, rel_path: &str) -> String {
    let mut base_parts: Vec<&str> = base_path.split('/').collect();
    if base_parts.last().copied() != Some("") {
        base_parts.pop();
    }
    let mut segments: Vec<String> = if rel_path.starts_with('/') {
        rel_path.split('/').map(str::to_string).collect()
    } else {
        let mut joined: Vec<String> = base_parts.iter().map(|part| part.to_string()).collect();
        joined.extend(rel_path.split('/').map(str::to_string));
        if joined.len() >= 2 {
            let last = joined.len() - 1;
            let middle: Vec<String> = joined[1..last]
                .iter()
                .filter(|part| !part.is_empty())
                .cloned()
                .collect();
            let first = joined[0].clone();
            let tail = joined[last].clone();
            joined = vec![first];
            joined.extend(middle);
            joined.push(tail);
        }
        joined
    };
    let last_segment = segments.last().cloned().unwrap_or_default();
    let mut resolved: Vec<String> = Vec::new();
    for segment in segments.drain(..) {
        if segment == ".." {
            resolved.pop();
        } else if segment == "." {
            continue;
        } else {
            resolved.push(segment);
        }
    }
    if last_segment == "." || last_segment == ".." {
        resolved.push(String::new());
    }
    let joined = resolved.join("/");
    if joined.is_empty() {
        "/".to_string()
    } else {
        joined
    }
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.is_empty())
}

/// httpx `URL.join` + `_redirect_url`: network-path references keep the base scheme;
/// relative references are merged with `urljoin`; empty query/fragment markers are dropped.
fn urljoin(base: &HttpxUrl, rel: &HttpxUrl) -> HttpxUrl {
    if !rel.host.is_empty() || !rel.userinfo.is_empty() || rel.port.is_some() {
        return HttpxUrl {
            scheme: base.scheme.clone(),
            userinfo: rel.userinfo.clone(),
            host: rel.host.clone(),
            port: rel.port,
            path: rel.path.clone(),
            query: non_empty(rel.query.clone()),
            fragment: non_empty(rel.fragment.clone()),
        };
    }
    let (path, query) = if rel.path.is_empty() {
        let query = non_empty(rel.query.clone()).or_else(|| base.query.clone());
        (base.path.clone(), query)
    } else if rel.path.starts_with('/') {
        (urljoin_path("", &rel.path), non_empty(rel.query.clone()))
    } else {
        (
            urljoin_path(&base.path, &rel.path),
            non_empty(rel.query.clone()),
        )
    };
    HttpxUrl {
        path,
        query,
        fragment: non_empty(rel.fragment.clone()),
        ..base.clone()
    }
}

/// Resolve a redirect `Location` the way httpx 0.28 + the OpenAI SDK do:
/// - decode/normalize the location with httpx URL rules (non-ASCII percent-encoded, `%2e%2e`
///   preserved, backslashes kept, malformed `http:/final` gets the previous host and the
///   scheme's default port);
/// - network-path/relative/query/fragment references are merged like `urllib.parse.urljoin`;
/// - the previous fragment is reattached when the location has none;
/// - redirect-URL userinfo is not converted into a `Basic` Authorization header.
pub(crate) fn resolve_redirect(
    current: &str,
    location: &str,
) -> Result<RedirectTarget, ModelError> {
    let base = parse_httpx_url(current)?;
    // `urlsplit` lstrips C0/space from the location; httpx then percent-encodes the rest.
    let location = location.trim_start_matches(|ch: char| (ch as u32) <= 0x20);
    let mut loc = parse_httpx_url(location)?;
    // Malformed "absolute" Location (`http:/final`): copy the previous host only.
    if !loc.scheme.is_empty() && loc.host.is_empty() {
        loc.host = base.host.clone();
    }
    let mut resolved = if !loc.scheme.is_empty() && !loc.host.is_empty() {
        loc
    } else {
        urljoin(&base, &loc)
    };
    // RFC 7231: keep the previous fragment when Location has none.
    if base.fragment.as_deref().is_some_and(|f| !f.is_empty())
        && resolved.fragment.as_deref().is_none_or(|f| f.is_empty())
    {
        resolved.fragment = base.fragment.clone();
    }
    let same_origin = resolved.scheme == base.scheme
        && resolved.host == base.host
        && redirect_port(&resolved) == redirect_port(&base);
    let https_upgrade = resolved.host == base.host
        && base.scheme == "http"
        && redirect_port(&base) == Some(80)
        && resolved.scheme == "https"
        && redirect_port(&resolved) == Some(443);
    Ok(RedirectTarget {
        url: resolved.render(),
        request_url: render_without_userinfo(&resolved),
        same_origin,
        https_upgrade,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_original_loopback_and_https_cases() {
        assert!(validate_base_url("http://127.0.0.1:18789/v1").is_ok());
        assert!(validate_base_url("http://[::1]:18789/v1").is_ok());
        assert!(validate_base_url("https://api.example.org/v1").is_ok());
        assert_eq!(
            chat_completions_endpoint("http://127.0.0.1:18789/v1").unwrap(),
            "http://127.0.0.1:18789/v1/chat/completions"
        );
        assert_eq!(
            chat_completions_endpoint("http://127.0.0.1:18789").unwrap(),
            "http://127.0.0.1:18789/chat/completions"
        );
        assert_eq!(
            chat_completions_endpoint("https://api.deepseek.com").unwrap(),
            "https://api.deepseek.com/chat/completions"
        );
        assert_eq!(
            chat_completions_endpoint("http://[::1]:18789/v1/").unwrap(),
            "http://[::1]:18789/v1/chat/completions"
        );
    }

    #[test]
    fn strict_idna_hosts_match_httpx() {
        // httpx `idna.encode(host.lower())`: strict IDNA2008 rejects mapped/symbol/format
        // characters that the `url` crate's UTS-46 would silently accept or strip.
        for url in [
            "https://ＡＢＣ.com/v1",
            "https://☃.net/v1",
            "https://ai.eample\u{200b}org/v1",
            "https://a\u{feff}i.example.org/v1",
            "https://\\例子试/v1",
            "https://a\u{00ad}b.com/v1",
            "https://e\u{0301}.com/v1",
            "https://例子..com/v1",
            "https://a-.例子.com/v1",
            "https://-a.例子.com/v1",
            "https://ab--cd.例子.com/v1",
        ] {
            let error = chat_completions_endpoint(url).unwrap_err();
            assert_eq!(error.class(), "InvalidURL", "{url}");
        }
        for (url, endpoint) in [
            (
                "https://例子.测试/v1",
                "https://xn--fsqu00a.xn--0zwm56d/v1/chat/completions",
            ),
            (
                "https://faß.de/v1",
                "https://xn--fa-hia.de/v1/chat/completions",
            ),
            ("https://x。y.com/v1", "https://x.y.com/v1/chat/completions"),
            (
                "https://é.com/v1",
                "https://xn--9ca.com/v1/chat/completions",
            ),
        ] {
            assert_eq!(chat_completions_endpoint(url).unwrap(), endpoint, "{url}");
        }
    }

    #[test]
    fn rejects_the_original_bad_cases_with_exact_messages() {
        let bad = [
            "http://localhost:18789/v1",
            "http://gateway.example/v1",
            "http://127.0.0.2/v1",
            "http://192.168.1.1/v1",
            "http://[::ffff:127.0.0.1]/v1",
            "http://user:pass@127.0.0.1/v1",
            "http://127.0.0.1/v1#fragment",
            "http://127.0.0.1/v1?api_key=x",
        ];
        for url in bad {
            let error = validate_base_url(url).unwrap_err();
            assert_eq!(error.visible_text(), URL_RULE_MESSAGE, "{url}");
        }
        for url in ["http://127.0.0.1:bad/v1", "http://127.0.0.1:99999/v1"] {
            let error = validate_base_url(url).unwrap_err();
            assert_eq!(error.visible_text(), PORT_MESSAGE, "{url}");
        }
    }

    #[test]
    fn port_and_bracket_rules_match_python() {
        for url in [
            "http://[::1]: 80/v1",
            "http://[::1]:  /v1",
            "http://[::1]:+80/v1",
            "http://[::1]:-0/v1",
            "https://api.example.org: 443/v1",
            "https://api.example.org:443 /v1",
            "https://api.example.org:+443/v1",
            "http://[::1]:1_0/v1",
            "http://[::1]:65536/v1",
            "http://[::1]:-1/v1",
            "https://[::1]:80:90/v1",
        ] {
            let error = validate_base_url(url).unwrap_err();
            assert_eq!(error.visible_text(), PORT_MESSAGE, "{url}");
        }
        assert_eq!(
            chat_completions_endpoint("http://[::1]:08/v1").unwrap(),
            "http://[::1]:8/v1/chat/completions"
        );
        assert_eq!(
            chat_completions_endpoint("http://[::1]:/v1").unwrap(),
            "http://[::1]/v1/chat/completions"
        );
        assert_eq!(
            chat_completions_endpoint("http://[::1]:0/v1").unwrap(),
            "http://[::1]:0/v1/chat/completions"
        );
    }

    #[test]
    fn url_error_shapes_match_python() {
        for url in [
            "https://::1]/v1",
            "http://::1]/v1",
            "https://[::1/v1",
            "https://[::1]x/v1",
        ] {
            let error = validate_base_url(url).unwrap_err();
            assert_eq!(error.visible_text(), "Invalid IPv6 URL", "{url}");
        }
        assert_eq!(
            validate_base_url("https://[foo]/v1")
                .unwrap_err()
                .visible_text(),
            "'foo' does not appear to be an IPv4 or IPv6 address"
        );
        assert_eq!(
            validate_base_url("https://[127.0.0.1]/v1")
                .unwrap_err()
                .visible_text(),
            "An IPv4 address cannot be in brackets"
        );
        assert_eq!(
            validate_base_url("https://[v1]/v1")
                .unwrap_err()
                .visible_text(),
            "IPvFuture address is invalid"
        );
        // Control characters pass urlsplit validation, then fail httpx URL construction.
        for url in [
            "https://x/v1\n",
            "https://x/v1\t/path",
            "\thttps://x/v1",
            "https://x/v1\x00",
        ] {
            assert!(validate_base_url(url).is_ok(), "urlsplit accepts {url:?}");
            let error = chat_completions_endpoint(url).unwrap_err();
            assert_eq!(error.class(), "InvalidURL", "{url}");
            assert!(!error.is_value_error());
        }
    }

    #[test]
    fn endpoint_normalization_matches_httpx() {
        let cases = [
            ("https://x/v1 ", "https://x/v1%20/chat/completions"),
            (" https://x/v1", "%20https://x/v1/chat/completions"),
            (
                "  https://x/v1  ",
                "%20%20https://x/v1%20%20/chat/completions",
            ),
            ("https://x/v1?", "https://x/v1?/chat/completions"),
            ("https://x/v1#", "https://x/v1/chat/completions#"),
            ("https://x/v1?#", "https://x/v1?/chat/completions#"),
            ("https://x?", "https://x/?/chat/completions"),
            (
                "https://x/v1/%2e%2e/x",
                "https://x/v1/%2e%2e/x/chat/completions",
            ),
            ("https://x/v1/../v2", "https://x/v2/chat/completions"),
            ("https://x/v1/./v2", "https://x/v1/v2/chat/completions"),
            ("https://x/v1/%2f/x", "https://x/v1/%2f/x/chat/completions"),
            ("https://x/v1/%41/x", "https://x/v1/%41/x/chat/completions"),
            (
                "http://:@127.0.0.1/v1",
                "http://:@127.0.0.1/v1/chat/completions",
            ),
            (
                "http://@127.0.0.1/v1",
                "http://127.0.0.1/v1/chat/completions",
            ),
            ("https://x\\v1", "https://x\\v1/chat/completions"),
            ("https://x/v1\\v2", "https://x/v1\\v2/chat/completions"),
            ("https://x/v1;param", "https://x/v1;param/chat/completions"),
            ("https://x:", "https://x/chat/completions"),
            (
                "https://api.example.org:443/v1",
                "https://api.example.org/v1/chat/completions",
            ),
            (
                "https://api.example.org:8443/v1",
                "https://api.example.org:8443/v1/chat/completions",
            ),
            (
                "HTTP://127.0.0.1:18789/v1",
                "http://127.0.0.1:18789/v1/chat/completions",
            ),
            (
                "http://127.0.0.1:18789/v1|",
                "http://127.0.0.1:18789/v1|/chat/completions",
            ),
            (
                "http://127.0.0.1:18789/ v1",
                "http://127.0.0.1:18789/%20v1/chat/completions",
            ),
            (
                "http://127.0.0.1:18789/v1%20",
                "http://127.0.0.1:18789/v1%20/chat/completions",
            ),
            ("https://x/v1/chat", "https://x/v1/chat/chat/completions"),
            ("https://x/v1//", "https://x/v1//chat/completions"),
        ];
        for (base, expected) in cases {
            assert_eq!(chat_completions_endpoint(base).unwrap(), expected, "{base}");
        }
    }
}
