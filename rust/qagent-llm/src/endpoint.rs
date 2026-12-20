//! Base-URL validation and `chat/completions` endpoint assembly.
//!
//! Mirrors `agent.client_from_env`'s `urlsplit` checks and the OpenAI SDK's URL merge:
//! only HTTPS, or HTTP to literal loopback `127.0.0.1`/`::1`; no embedded credentials,
//! query, or fragment; invalid/out-of-range ports report `LLM_BASE_URL 端口无效`; other
//! rejections report the single acceptance message. The SDK appends a trailing slash to
//! the raw path (if absent) and then appends `chat/completions`, so a bare
//! `https://api.deepseek.com` becomes `https://api.deepseek.com/chat/completions` while
//! `http://127.0.0.1:18789/v1/` becomes `http://127.0.0.1:18789/v1/chat/completions`.

use crate::error::ModelError;

pub const URL_RULE_MESSAGE: &str = "LLM_BASE_URL 须为无内嵌凭据的 HTTPS 或字面回环 IP HTTP 地址";
pub const PORT_MESSAGE: &str = "LLM_BASE_URL 端口无效";

#[derive(Debug, Clone, PartialEq, Eq)]
struct SplitUrl {
    scheme: String,
    path: String,
    query: String,
    fragment: String,
    username: String,
    password: Option<String>,
    hostname: Option<String>,
    port: Result<Option<u16>, ()>,
}

fn invalid_ipv6() -> ModelError {
    // urlsplit raises ValueError("Invalid IPv6 URL") before client_from_env can project it;
    // ValueError messages are report-visible.
    ModelError::value_error("Invalid IPv6 URL")
}

/// A close port of CPython 3.12's `urllib.parse.urlsplit` restricted to what the validation
/// and endpoint builder need (scheme, netloc fields, path, query, fragment).
fn split_url(input: &str) -> Result<SplitUrl, ModelError> {
    // WHATWG C0-control-or-space strip, then remove tab/CR/LF anywhere.
    let stripped: String = input
        .trim_matches(|ch: char| (ch as u32) <= 0x20)
        .chars()
        .filter(|ch| !matches!(ch, '\t' | '\r' | '\n'))
        .collect();

    // Scheme: first ':' before any '/', '?', '#'; must start with a letter and contain only
    // letters, digits, '+', '-', '.'.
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
            userinfo[..index].to_string(),
            Some(userinfo[index + 1..].to_string()),
        ),
        None => (userinfo.to_string(), None),
    };

    let (hostname, port_text) = if let Some(after_bracket) = hostinfo.strip_prefix('[') {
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
        (Some(host.to_ascii_lowercase()), port)
    } else {
        match hostinfo.find(':') {
            Some(index) => (
                Some(hostinfo[..index].to_ascii_lowercase()),
                Some(hostinfo[index + 1..].to_string()),
            ),
            None => (Some(hostinfo.to_ascii_lowercase()), None),
        }
    };
    let hostname = match hostname {
        Some(host) if !host.is_empty() => Some(host),
        _ => None,
    };

    // Python's SplitResult.port: empty port -> None; int(port) with 0..=65535; any failure
    // is deferred until after the scheme/credential/query/fragment check in client_from_env.
    let port = match port_text {
        None => Ok(None),
        Some(text) if text.is_empty() => Ok(None),
        Some(text) => parse_port(&text),
    };

    Ok(SplitUrl {
        scheme,
        path: path.to_string(),
        query,
        fragment,
        username,
        password,
        hostname,
        port,
    })
}

/// Python `int(port)` subset + 0..=65535 range check.
fn parse_port(text: &str) -> Result<Option<u16>, ()> {
    let trimmed = text.trim_matches(|ch: char| ch.is_ascii_whitespace());
    if trimmed.is_empty() {
        return Ok(None);
    }
    let (negative, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    if digits.is_empty() || !digits.chars().all(|ch| ch.is_ascii_digit() || ch == '_') {
        return Err(());
    }
    let value: u64 = digits.parse().map_err(|_| ())?;
    if negative && value != 0 {
        return Err(());
    }
    if value > 65535 {
        return Err(());
    }
    Ok(Some(value as u16))
}

/// Validate `LLM_BASE_URL` exactly like `client_from_env` and return the checked URL.
pub fn validate_base_url(base_url: &str) -> Result<(), ModelError> {
    let url = split_url(base_url)?;
    let local_http =
        url.scheme == "http" && matches!(url.hostname.as_deref(), Some("127.0.0.1") | Some("::1"));
    let has_credentials = !url.username.is_empty()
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
    Ok(())
}

/// Validate the base URL and build the full `chat/completions` endpoint, following the
/// OpenAI SDK's trailing-slash + relative-path merge.
pub fn chat_completions_endpoint(base_url: &str) -> Result<String, ModelError> {
    let url = split_url(base_url)?;
    validate_base_url(base_url)?;
    let port = url
        .port
        .map_err(|_| ModelError::value_error(PORT_MESSAGE))?;
    let host = url.hostname.clone().expect("validated hostname");
    let authority = if host.contains(':') {
        match port {
            Some(port) => format!("[{host}]:{port}"),
            None => format!("[{host}]"),
        }
    } else {
        match port {
            Some(port) => format!("{host}:{port}"),
            None => host,
        }
    };
    let mut path = url.path;
    if !path.ends_with('/') {
        path.push('/');
    }
    path.push_str("chat/completions");
    let assembled = format!("{}://{authority}{path}", url.scheme);
    match url::Url::parse(&assembled) {
        Ok(parsed) => Ok(parsed.to_string()),
        Err(_) => Err(ModelError::value_error(URL_RULE_MESSAGE)),
    }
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
}
