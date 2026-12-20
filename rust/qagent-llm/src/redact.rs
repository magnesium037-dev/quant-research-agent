//! Credential redaction: direct port of `clean`, `encoded`, and `stream_preview`.
//!
//! `clean` serializes with CPython's default separators, replaces the current
//! `LLM_API_KEY` and `FEISHU_APP_SECRET` values verbatim, applies the `sk-...` fallback, and
//! parses the JSON back. `encoded` re-dumps the cleaned structure. `stream_preview` keeps
//! a credential that is split across chunks from leaking and strips control characters.

use serde_json::Value;

use crate::error::ModelError;
use crate::pyjson;

/// The secret values `clean`/`stream_preview` replace. The original reads them from the
/// process environment at call time (`LLM_API_KEY`, `FEISHU_APP_SECRET`); `model_config`
/// also injects a key loaded from `~/.reasonix/config.json` via `os.environ.setdefault`.
/// This port passes the values explicitly so callers decide whether a config-file key is
/// included, without mutating process globals.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Redactor {
    pub llm_api_key: String,
    pub feishu_app_secret: String,
}

impl std::fmt::Debug for Redactor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Redactor")
            .field("llm_api_key", &"[REDACTED]")
            .field("feishu_app_secret", &"[REDACTED]")
            .finish()
    }
}

impl Redactor {
    pub fn new(llm_api_key: impl Into<String>, feishu_app_secret: impl Into<String>) -> Self {
        Self {
            llm_api_key: llm_api_key.into(),
            feishu_app_secret: feishu_app_secret.into(),
        }
    }

    /// Read `LLM_API_KEY` and `FEISHU_APP_SECRET` from the process environment.
    pub fn from_env() -> Self {
        Self {
            llm_api_key: std::env::var("LLM_API_KEY").unwrap_or_default(),
            feishu_app_secret: std::env::var("FEISHU_APP_SECRET").unwrap_or_default(),
        }
    }

    /// Build from an arbitrary lookup (tests / config-file key injection).
    pub fn from_lookup<F: Fn(&str) -> Option<String>>(lookup: F) -> Self {
        Self {
            llm_api_key: lookup("LLM_API_KEY").unwrap_or_default(),
            feishu_app_secret: lookup("FEISHU_APP_SECRET").unwrap_or_default(),
        }
    }

    /// Include a config-resolved API key alongside the environment's secret values.
    pub fn with_api_key(mut self, key: impl Into<String>) -> Self {
        let key = key.into();
        if !key.is_empty() {
            self.llm_api_key = key;
        }
        self
    }

    fn redact_full(&self, text: &str) -> String {
        let mut redacted = text.to_string();
        for secret in [&self.llm_api_key, &self.feishu_app_secret] {
            if !secret.is_empty() {
                redacted = redacted.replace(secret.as_str(), "[REDACTED]");
            }
        }
        // clean(): re.sub(r"sk-[A-Za-z0-9_-]{12,}", "[REDACTED]", text)
        redact_sk_min(&redacted, 12)
    }

    /// `clean(value)`: redacted JSON structure (insertion order preserved).
    pub fn clean(&self, value: &Value) -> Result<Value, ModelError> {
        let text = pyjson::dumps(value, &pyjson::DumpOptions::python_default())?;
        let redacted = self.redact_full(&text);
        pyjson::loads(&redacted)
    }

    /// `encoded(value)`: `json.dumps(clean(value), ensure_ascii=False, allow_nan=False)`.
    pub fn encoded(&self, value: &Value) -> Result<String, ModelError> {
        let cleaned = self.clean(value)?;
        pyjson::dumps(&cleaned, &pyjson::DumpOptions::python_default())
    }

    /// `stream_preview(text, final)`: redact a credential even when it is split across
    /// chunks, replace `sk-...`, and drop control characters other than tab/newline.
    ///
    /// Note the original regex removes `\r` as well (`\x0b-\x1f` includes 0x0D); only `\t`
    /// and `\n` survive among control characters.
    pub fn stream_preview(&self, text: &str, is_final: bool) -> String {
        let mut current = if self.llm_api_key.is_empty() {
            text.to_string()
        } else {
            let replaced = text.replace(self.llm_api_key.as_str(), "[REDACTED]");
            if is_final {
                replaced
            } else {
                let key_chars: Vec<char> = self.llm_api_key.chars().collect();
                let text_len = replaced.chars().count();
                let max_size = key_chars.len().saturating_sub(1).min(text_len);
                let mut held = replaced;
                for size in (1..=max_size).rev() {
                    let prefix: String = key_chars[..size].iter().collect();
                    if held.ends_with(&prefix) {
                        let keep = held.chars().count() - size;
                        held = held.chars().take(keep).collect();
                        break;
                    }
                }
                held
            }
        };
        // stream_preview(): re.sub(r"sk-[A-Za-z0-9_-]*", "[REDACTED]", text)
        current = redact_sk_min(&current, 0);
        current
            .chars()
            .filter(|ch| {
                let code = *ch as u32;
                !(code <= 0x08 || (0x0b..=0x1f).contains(&code) || code == 0x7f)
            })
            .collect()
    }
}

fn is_sk_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

/// Replace `sk-` followed by at least `min_chars` `[A-Za-z0-9_-]` characters.
/// `clean` uses 12 (`{12,}`), `stream_preview` uses 0 (`*`).
fn redact_sk_min(text: &str, min_chars: usize) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index..].starts_with(b"sk-") {
            let mut end = index + 3;
            while end < bytes.len() && is_sk_char(bytes[end]) {
                end += 1;
            }
            if end - (index + 3) >= min_chars {
                out.push_str("[REDACTED]");
                index = end;
            } else {
                out.push_str("sk-");
                index += 3;
            }
        } else {
            let ch = text[index..]
                .chars()
                .next()
                .expect("index on char boundary");
            out.push(ch);
            index += ch.len_utf8();
        }
    }
    out
}

/// `re.sub(r"sk-[A-Za-z0-9_-]{12,}", "[REDACTED]", text)` (clean fallback).
pub fn redact_sk(text: &str) -> String {
    redact_sk_min(text, 12)
}

/// `clean(value)` using the current process environment.
pub fn clean(value: &Value) -> Result<Value, ModelError> {
    Redactor::from_env().clean(value)
}

/// `encoded(value)` using the current process environment.
pub fn encoded(value: &Value) -> Result<String, ModelError> {
    Redactor::from_env().encoded(value)
}

/// `stream_preview(text, final)` using the current process environment.
pub fn stream_preview(text: &str, is_final: bool) -> String {
    Redactor::from_env().stream_preview(text, is_final)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn clean_and_encoded_redact_values_and_sk_tokens() {
        let redactor = Redactor::new("private-token", "channel-secret");
        let value =
            json!({"x": "private-token", "y": "a channel-secret b", "z": "sk-abcdefghijklmnop"});
        let cleaned = redactor.clean(&value).unwrap();
        assert_eq!(cleaned["x"], "[REDACTED]");
        assert_eq!(cleaned["y"], "a [REDACTED] b");
        assert_eq!(cleaned["z"], "[REDACTED]");
        let encoded = redactor.encoded(&value).unwrap();
        assert_eq!(
            encoded,
            r#"{"x": "[REDACTED]", "y": "a [REDACTED] b", "z": "[REDACTED]"}"#
        );
    }

    #[test]
    fn stream_preview_holds_back_split_secret_and_control_chars() {
        let redactor = Redactor::new("private-token", "");
        for size in 1.."private-token".len() {
            assert_eq!(
                redactor.stream_preview(&format!("hello {}", &"private-token"[..size]), false),
                "hello "
            );
        }
        assert_eq!(
            redactor.stream_preview("hello private-token", true),
            "hello [REDACTED]"
        );
        assert_eq!(
            redactor.stream_preview("hello private-token", false),
            "hello [REDACTED]"
        );
        assert_eq!(redactor.stream_preview("sk-", false), "[REDACTED]");
        assert_eq!(
            redactor.stream_preview("a\rb\tc\nd\u{7f}", false),
            "ab\tc\nd"
        );
    }
}
