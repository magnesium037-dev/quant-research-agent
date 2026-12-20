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
