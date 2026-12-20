//! Python-compatible output for the store-backed commands.
//!
//! The original's `output(value)` is
//! `print(value if isinstance(value, str) else json.dumps(value, ensure_ascii=False, indent=2))`
//! after `clean(value)`, which serializes with `json.dumps(..., ensure_ascii=False,
//! default=str, allow_nan=False)`, redacts credentials from that text and parses it back.
//! This module keeps the same order (serialize, redact, parse, pretty-print), CPython's
//! float/string text and insertion-order keys, and Python's Windows text-mode newlines
//! (`\n` becomes `\r\n`).

use std::io::Write;

use serde_json::Value;
use store::StoreError;
use store::pyjson::{format_python_float, write_python_string};

const INDENT: usize = 2;
const REDACTED: &str = "[REDACTED]";

/// `output(value)` minus the newline `print` appends.
pub fn render_output(value: &Value, keys: &[String]) -> Result<String, StoreError> {
    let mut serialized = String::new();
    write_json(value, false, 0, &mut serialized)?;
    let redacted = redact(&serialized, keys);
    let cleaned: Value = serde_json::from_str(&redacted)
        .map_err(|error| StoreError::new("json.JSONDecodeError", error.to_string()))?;
    match cleaned {
        Value::String(text) => Ok(text),
        other => {
            let mut pretty = String::new();
            write_json(&other, true, 0, &mut pretty)?;
            Ok(pretty)
        }
    }
}

/// `json.dumps(value, ensure_ascii=False, indent=2)` without `clean()` (used by the plain-chat
/// `/open` branch, which prints stored results directly).
pub fn render_pretty(value: &Value) -> Result<String, StoreError> {
    let mut pretty = String::new();
    write_json(value, true, 0, &mut pretty)?;
    Ok(pretty)
}

/// `agent.clean(value)`: `json.dumps(value, ensure_ascii=False, default=str, allow_nan=False)`,
/// literal secret replacement in `LLM_API_KEY`/`FEISHU_APP_SECRET` order then `sk-` tokens,
/// then `json.loads` back into a value. Used before the plan/review result is persisted.
pub fn clean_value(value: &Value, keys: &[String]) -> Result<Value, StoreError> {
    let mut serialized = String::new();
    write_json(value, false, 0, &mut serialized)?;
    let redacted = redact(&serialized, keys);
    serde_json::from_str(&redacted)
        .map_err(|error| StoreError::new("json.JSONDecodeError", error.to_string()))
}

/// `clean(detail)` for a string used in the `错误: ...` line.
pub fn clean_text(text: &str, keys: &[String]) -> String {
    let mut quoted = String::new();
    write_python_string(text, &mut quoted);
    let redacted = redact(&quoted, keys);
    match serde_json::from_str::<Value>(&redacted) {
        Ok(Value::String(cleaned)) => cleaned,
        _ => redacted,
    }
}

/// The bytes `print(text)` writes on the original platform's text stdout.
pub fn print_bytes(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() + 2);
    #[cfg(windows)]
    {
        for &byte in text.as_bytes() {
            if byte == b'\n' {
                bytes.extend_from_slice(b"\r\n");
            } else {
                bytes.push(byte);
            }
        }
        bytes.extend_from_slice(b"\r\n");
    }
    #[cfg(not(windows))]
    {
        bytes.extend_from_slice(text.as_bytes());
        bytes.push(b'\n');
    }
    bytes
}

pub fn write_stdout(text: &str) {
    write_line(std::io::stdout().lock(), text);
}

pub fn write_stderr(text: &str) {
    write_line(std::io::stderr().lock(), text);
}

/// Writes already-formatted output bytes (e.g. captured from `qagent-paper`) through the
/// platform's text-mode newline translation, without appending an extra newline.
pub fn write_captured(bytes: &[u8], to_stderr: bool) {
    let translated = platform_newlines(bytes);
    let mut stream: Box<dyn Write> = if to_stderr {
        Box::new(std::io::stderr().lock())
    } else {
        Box::new(std::io::stdout().lock())
    };
    let _ = stream.write_all(&translated);
    let _ = stream.flush();
}

#[cfg(windows)]
fn platform_newlines(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 8);
    for &byte in bytes {
        if byte == b'\n' {
            out.extend_from_slice(b"\r\n");
        } else {
            out.push(byte);
        }
    }
    out
}

#[cfg(not(windows))]
fn platform_newlines(bytes: &[u8]) -> Vec<u8> {
    bytes.to_vec()
}

fn write_line(mut stream: impl Write, text: &str) {
    let _ = stream.write_all(&print_bytes(text));
    let _ = stream.flush();
}

/// `json.dumps(value, ensure_ascii=False, default=str, allow_nan=False)` when `pretty` is
/// false (default separators `", "` and `": "`); with `indent=2` when `pretty` is true.
fn write_json(
    value: &Value,
    pretty: bool,
    level: usize,
    out: &mut String,
) -> Result<(), StoreError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                out.push_str(&int.to_string());
            } else if let Some(uint) = number.as_u64() {
                out.push_str(&uint.to_string());
            } else if let Some(float) = number.as_f64() {
                out.push_str(&format_python_float(float)?);
            } else {
                return Err(StoreError::value(
                    "Out of range float values are not JSON compliant",
                ));
            }
        }
        Value::String(text) => write_python_string(text, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return Ok(());
            }
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    push_indent(out, level + 1);
                } else if index > 0 {
                    out.push(' ');
                }
                write_json(item, pretty, level + 1, out)?;
            }
            if pretty {
                out.push('\n');
                push_indent(out, level);
            }
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return Ok(());
            }
            out.push('{');
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    push_indent(out, level + 1);
                } else if index > 0 {
                    out.push(' ');
                }
                write_python_string(key, out);
                out.push_str(": ");
                write_json(item, pretty, level + 1, out)?;
            }
            if pretty {
                out.push('\n');
                push_indent(out, level);
            }
            out.push('}');
        }
    }
    Ok(())
}

fn push_indent(out: &mut String, level: usize) {
    for _ in 0..level * INDENT {
        out.push(' ');
    }
}

/// `clean`'s redaction on serialized JSON: literal secrets in order, then `sk-` tokens.
pub fn redact(text: &str, keys: &[String]) -> String {
    let mut current = text.to_string();
    for key in keys {
        if !key.is_empty() {
            current = current.replace(key.as_str(), REDACTED);
        }
    }
    redact_sk_tokens(&current)
}

/// `re.sub(r"sk-[A-Za-z0-9_-]{12,}", "[REDACTED]", text)`.
fn redact_sk_tokens(text: &str) -> String {
    const NEEDLE: &[u8] = b"sk-";
    const MIN_TAIL: usize = 12;
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index..].starts_with(NEEDLE) {
            let mut end = index + NEEDLE.len();
            while end < bytes.len() && is_key_tail(bytes[end]) {
                end += 1;
            }
            if end - index - NEEDLE.len() >= MIN_TAIL {
                out.push_str(REDACTED);
                index = end;
                continue;
            }
        }
        let Some(ch) = text[index..].chars().next() else {
            break;
        };
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

fn is_key_tail(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pretty_json_matches_python_indent_two() {
        let value = json!({
            "z": 1,
            "a": {"b": 2, "a": [1, 2.0]},
            "f": 1e-7,
            "g": 1e16,
            "h": -0.0,
            "s": "中文😀\u{2028}/",
            "e": {},
            "l": []
        });
        let expected = concat!(
            "{\n",
            "  \"z\": 1,\n",
            "  \"a\": {\n",
            "    \"b\": 2,\n",
            "    \"a\": [\n",
            "      1,\n",
            "      2.0\n",
            "    ]\n",
            "  },\n",
            "  \"f\": 1e-07,\n",
            "  \"g\": 1e+16,\n",
            "  \"h\": -0.0,\n",
            "  \"s\": \"中文😀\u{2028}/\",\n",
            "  \"e\": {},\n",
            "  \"l\": []\n",
            "}"
        );
        assert_eq!(render_output(&value, &[]).unwrap(), expected);
    }

    #[test]
    fn compact_json_uses_python_default_separators() {
        let value = json!({"z": 1, "a": [1, 2.0], "f": 1e-7, "e": {}, "l": []});
        let mut out = String::new();
        write_json(&value, false, 0, &mut out).unwrap();
        assert_eq!(
            out,
            r#"{"z": 1, "a": [1, 2.0], "f": 1e-07, "e": {}, "l": []}"#
        );
    }

    #[test]
    fn string_results_print_raw_and_redacted() {
        let keys = vec!["llm-secret-key-123456".to_string()];
        let value = json!("会话状态\n第二行 llm-secret-key-123456 😀");
        assert_eq!(
            render_output(&value, &keys).unwrap(),
            "会话状态\n第二行 [REDACTED] 😀"
        );
    }

    #[test]
    fn redaction_matches_clean_order_and_pattern() {
        let keys = vec![
            "llm-secret-key-123456".to_string(),
            "feishu-secret-abcdef".to_string(),
        ];
        let value = json!({
            "text": "llm-secret-key-123456 feishu-secret-abcdef sk-AbCdEfGhIjKlMnOp1234",
            "short": "sk-12345678901",
            "greedy": "sk-sk-abcdefghijkl",
            "unicode": "前缀 sk-中文"
        });
        assert_eq!(
            render_output(&value, &keys).unwrap(),
            concat!(
                "{\n",
                "  \"text\": \"[REDACTED] [REDACTED] [REDACTED]\",\n",
                "  \"short\": \"sk-12345678901\",\n",
                "  \"greedy\": \"[REDACTED]\",\n",
                "  \"unicode\": \"前缀 sk-中文\"\n",
                "}"
            )
        );
    }

    #[test]
    fn clean_text_redacts_like_python() {
        let keys = vec!["llm-secret-key-123456".to_string()];
        assert_eq!(
            clean_text("接口密钥 llm-secret-key-123456 已失效", &keys),
            "接口密钥 [REDACTED] 已失效"
        );
        assert_eq!(
            clean_text("a\n\"b\"\\c", &[]),
            "a\n\"b\"\\c",
            "escaping and parsing round-trips"
        );
    }

    #[test]
    fn print_bytes_translate_newlines_like_python_text_stdout() {
        let bytes = print_bytes("a\nb");
        #[cfg(windows)]
        {
            assert_eq!(bytes, b"a\r\nb\r\n");
            assert_eq!(print_bytes(""), b"\r\n");
        }
        #[cfg(not(windows))]
        {
            assert_eq!(bytes, b"a\nb\n");
            assert_eq!(print_bytes(""), b"\n");
        }
    }

    #[test]
    fn non_finite_float_is_rejected_like_allow_nan_false() {
        let error = format_python_float(f64::NAN).unwrap_err();
        assert_eq!(error.class, "ValueError");
        assert_eq!(
            error.message,
            "Out of range float values are not JSON compliant: nan"
        );
    }
}
