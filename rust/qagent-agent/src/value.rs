//! Shared JSON/Python helpers used by the report and loop code.
//!
//! Python string helpers (`str`, `repr`, truthiness, equality) are reused from
//! `qagent-memory` so the port has one CV-consistent implementation; JSON serialization
//! and redaction come from `qagent-llm` (`clean`/`encoded`).

use serde_json::Value;

use qagent_llm::{pyjson, Redactor};

pub use qagent_memory::pyvalue::{
    is_stripped_empty, py_eq, py_repr, py_repr_str, py_str, py_type_name, truthy,
};

use crate::error::AgentError;

/// Python `str.strip()` (Unicode `isspace`, including `\x1c`–`\x1f`).
pub fn py_strip(text: &str) -> &str {
    text.trim_matches(qagent_memory::pyvalue::is_py_space)
}

/// Python `str.lstrip()`.
pub fn py_lstrip(text: &str) -> &str {
    text.trim_start_matches(qagent_memory::pyvalue::is_py_space)
}

/// Python `str.rstrip()`.
pub fn py_rstrip(text: &str) -> &str {
    text.trim_end_matches(qagent_memory::pyvalue::is_py_space)
}

/// Python `not text.strip()`.
pub fn py_is_blank(text: &str) -> bool {
    py_strip(text).is_empty()
}

/// `len(str)` in Python: Unicode scalar count, not bytes.
pub fn char_len(text: &str) -> usize {
    text.chars().count()
}

/// `text[:limit]` in Python.
pub fn truncate_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// `json.dumps(value, ensure_ascii=False, allow_nan=False)` with Python default separators,
/// after `clean`.
pub fn encoded(value: &Value, redactor: &Redactor) -> Result<String, AgentError> {
    redactor
        .encoded(value)
        .map_err(|e| AgentError::from_model(&e))
}

/// `clean(value)`: redact credentials before persistence, context, or output.
pub fn clean(value: &Value, redactor: &Redactor) -> Result<Value, AgentError> {
    redactor
        .clean(value)
        .map_err(|e| AgentError::from_model(&e))
}

/// Parse JSON like `json.loads`, preserving the CPython error class family
/// (`JSONDecodeError`, a `ValueError` subclass).
pub fn loads(text: &str) -> Result<Value, AgentError> {
    pyjson::loads(text).map_err(|e| AgentError::from_model(&e))
}

/// Parse tool-call arguments like Python `json.loads` for the cases the loop relies on:
/// `NaN`/`Infinity`/`-Infinity` literals are accepted (the original then fails in
/// `encoded(..., allow_nan=False)`), and a trailing object comma reports CPython's
/// `Expecting property name enclosed in double quotes` at the end position.
///
/// Returns `(sanitized_value, non_finite_token)`: when `non_finite_token` is `Some("nan")`
/// / `Some("inf")` / `Some("-inf")` the caller raises the original's
/// `Out of range float values are not JSON compliant: <token>` after the whitelist check.
pub fn parse_tool_arguments(text: &str) -> Result<(Value, Option<&'static str>), AgentError> {
    if let Ok(value) = pyjson::loads(text) {
        return Ok((value, None));
    }
    // Replace bare non-finite literals outside strings with tagged strings so the rest of
    // the JSON can still be parsed; remember the first Python float token seen.
    let mut out = String::with_capacity(text.len());
    let mut token: Option<&'static str> = None;
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let is_ident = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
    while index < chars.len() {
        let ch = chars[index];
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            index += 1;
            continue;
        }
        let rest: String = chars[index..].iter().collect();
        let previous = if index == 0 {
            None
        } else {
            Some(chars[index - 1])
        };
        let boundary_before = previous.map(|c| !is_ident(c)).unwrap_or(true);
        let mut replaced: Option<(&str, &'static str, usize)> = None;
        for (literal, tag, token_name) in [
            ("-Infinity", "__nonfinite_neg_inf__", "-inf"),
            ("Infinity", "__nonfinite_inf__", "inf"),
            ("NaN", "__nonfinite_nan__", "nan"),
        ] {
            if boundary_before && rest.starts_with(literal) {
                let after = rest[literal.len()..].chars().next();
                if after.map(|c| !is_ident(c)).unwrap_or(true) {
                    replaced = Some((tag, token_name, literal.chars().count()));
                    break;
                }
            }
        }
        if let Some((tag, token_name, consumed)) = replaced {
            if token.is_none() {
                token = Some(token_name);
            }
            out.push('"');
            out.push_str(tag);
            out.push('"');
            index += consumed;
            continue;
        }
        out.push(ch);
        index += 1;
    }
    if let Some(token_name) = token {
        if let Ok(value) = pyjson::loads(&out) {
            return Ok((value, Some(token_name)));
        }
    }
    let error = pyjson::loads(text)
        .err()
        .map(|e| AgentError::from_model(&e));
    let Some(error) = error else {
        return Ok((Value::Null, None));
    };
    // CPython points trailing object commas at the end of the input.
    let trimmed = text.trim_end();
    if error.class == "JSONDecodeError"
        && trimmed.starts_with('{')
        && (trimmed.ends_with(',') || trimmed.ends_with('{'))
        && !trimmed.ends_with("{}")
    {
        let chars: Vec<char> = text.chars().collect();
        let position = chars.len();
        let mut line = 1usize;
        let mut column = 1usize;
        for ch in &chars {
            if *ch == '\n' {
                line += 1;
                column = 1;
            } else {
                column += 1;
            }
        }
        return Err(AgentError::value(format!(
            "Expecting property name enclosed in double quotes: line {line} column {column} (char {position})"
        )));
    }
    Err(error)
}

/// `value.get(key)` for an object; `None` for non-objects.
pub fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|map| map.get(key))
}

/// `value.get(key, default)` with Python truthiness of a missing key.
pub fn get_or_null(value: &Value, key: &str) -> Value {
    get(value, key).cloned().unwrap_or(Value::Null)
}

/// Reach into nested `value.get(k1).get(k2)`, returning `None` when any step is not an object
/// or the key is absent.
pub fn path<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    let mut current = value;
    for key in keys {
        current = current.as_object()?.get(*key)?;
    }
    Some(current)
}

/// Owned variant of [`path`].
pub fn path_value(value: &Value, keys: &[&str]) -> Value {
    path(value, keys).cloned().unwrap_or(Value::Null)
}

/// `str.replace("[", "（")...` chain for source titles.
pub fn title_text(value: &Value) -> String {
    let raw = match value {
        Value::String(text) if !text.is_empty() => text.clone(),
        Value::Null | Value::Bool(false) => String::new(),
        other => py_str(other),
    };
    raw.replace('[', "（").replace(']', "）").replace('\n', " ")
}
