//! Python-compatible JSON tree for paper outputs, state files and exports.
//!
//! The original writes structured data with `json.dumps(..., ensure_ascii=False)` (dict
//! insertion order, compact or `indent=2`, CPython float repr, `NaN` tokens when allowed)
//! and state files with `sort_keys=True`, compact separators and `allow_nan=False`.
//! `serde_json` cannot represent Python's `int`/`float` distinction after a load (needed to
//! re-hash a stored snapshot), so this tree keeps integer tokens as canonical digit strings
//! and floats as `f64` formatted by the original CPython rules.

use std::fmt::Write as _;

use qagent_core::format_python_float;

/// Parsed/constructed Python-JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    /// Python `int`: canonical decimal digits (sign + no leading zeros).
    Int(String),
    /// Python `float` (finite or not); rendered with CPython `repr`.
    Float(f64),
    Str(String),
    Array(Vec<Json>),
    /// Object entries in insertion order.
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn null() -> Self {
        Json::Null
    }

    pub fn bool(value: bool) -> Self {
        Json::Bool(value)
    }

    pub fn int(value: i64) -> Self {
        Json::Int(value.to_string())
    }

    pub fn uint(value: usize) -> Self {
        Json::Int(value.to_string())
    }

    pub fn int_i128(value: i128) -> Self {
        Json::Int(value.to_string())
    }

    pub fn float(value: f64) -> Self {
        Json::Float(value)
    }

    pub fn str(value: impl Into<String>) -> Self {
        Json::Str(value.into())
    }

    pub fn array(items: Vec<Json>) -> Self {
        Json::Array(items)
    }

    pub fn object(entries: Vec<(&str, Json)>) -> Self {
        Json::Object(
            entries
                .into_iter()
                .map(|(key, value)| (key.to_string(), value))
                .collect(),
        )
    }

    pub fn object_owned(entries: Vec<(String, Json)>) -> Self {
        Json::Object(entries)
    }

    /// Parse JSON text the way the state loader needs: insertion order preserved, integer
    /// tokens vs float tokens distinguished. Non-standard tokens (`NaN`) are rejected here
    /// (the crate never writes them into state with `allow_nan=False`).
    pub fn parse(text: &str) -> Result<Json, String> {
        // Python `json.loads` accepts the bare tokens `NaN`, `Infinity` and `-Infinity`.
        // serde_json does not, so those tokens are swapped for sentinel strings outside
        // string literals, parsed, and restored to `Float` values afterwards.
        let prepared = prepare_python_tokens(text);
        let value: serde_json::Value =
            serde_json::from_str(&prepared).map_err(|e| e.to_string())?;
        let mut out = Json::Null;
        convert_value(&value, &mut out)?;
        restore_python_tokens(&mut out);
        Ok(out)
    }

    /// Compact `json.dumps(..., ensure_ascii=False)` text in insertion order.
    pub fn dumps(&self) -> String {
        let mut out = String::new();
        write_value(self, &mut out, WriterMode::Compact);
        out
    }

    /// Compact `json.dumps(..., ensure_ascii=False, sort_keys=True)` text.
    pub fn canonical(&self) -> String {
        let mut out = String::new();
        write_value(self, &mut out, WriterMode::Canonical);
        out
    }

    /// `json.dumps(..., ensure_ascii=False, indent=2)` text (default separators).
    pub fn pretty(&self) -> String {
        let mut out = String::new();
        write_pretty(self, &mut out, 0);
        out
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Json::as_str)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Object(entries) => Some(entries),
            _ => None,
        }
    }

    /// Python int token value (fails for floats/bools/strings/out-of-range ints).
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Int(digits) => digits.parse::<i64>().ok(),
            _ => None,
        }
    }

    /// Numeric value for Python numbers (`bool` is not a number here; callers model the
    /// original's explicit `isinstance(value, bool)` check separately).
    pub fn as_number_f64(&self) -> Option<f64> {
        match self {
            Json::Int(digits) => digits.parse::<f64>().ok(),
            Json::Float(value) => Some(*value),
            _ => None,
        }
    }

    /// Python truthiness (`None`, `False`, `0`, `0.0`, `""`, `[]`, `{}` are falsy).
    pub fn truthy(&self) -> bool {
        match self {
            Json::Null => false,
            Json::Bool(value) => *value,
            Json::Int(digits) => digits != "0",
            Json::Float(value) => *value != 0.0,
            Json::Str(value) => !value.is_empty(),
            Json::Array(items) => !items.is_empty(),
            Json::Object(entries) => !entries.is_empty(),
        }
    }

    /// Python `==` for the JSON-shaped values used by the paper runner: numbers compare by
    /// value, containers recursively, `bool` only equals `bool`.
    pub fn py_eq(&self, other: &Json) -> bool {
        match (self, other) {
            (Json::Null, Json::Null) => true,
            (Json::Bool(a), Json::Bool(b)) => a == b,
            (Json::Str(a), Json::Str(b)) => a == b,
            (Json::Int(a), Json::Int(b)) => normalize_int(a) == normalize_int(b),
            (Json::Float(a), Json::Float(b)) => a == b,
            (Json::Int(a), Json::Float(b)) | (Json::Float(b), Json::Int(a)) => {
                a.parse::<f64>().map(|v| v == *b).unwrap_or(false)
            }
            (Json::Array(a), Json::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.py_eq(y))
            }
            (Json::Object(a), Json::Object(b)) => {
                if a.len() != b.len() {
                    return false;
                }
                a.iter().all(|(key, value)| {
                    b.iter()
                        .find(|(other_key, _)| other_key == key)
                        .map(|(_, other_value)| value.py_eq(other_value))
                        .unwrap_or(false)
                })
            }
            _ => false,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }

    /// First non-finite `Float` in this tree, rendered like CPython's `json.dumps` error
    /// (`inf`, `-inf`, `nan`), or `None` when every float is finite.
    pub fn nonfinite_token(&self) -> Option<&'static str> {
        match self {
            Json::Float(value) if value.is_nan() => Some("nan"),
            Json::Float(value) if value.is_infinite() => Some(if value.is_sign_negative() {
                "-inf"
            } else {
                "inf"
            }),
            Json::Array(items) => items.iter().find_map(Json::nonfinite_token),
            Json::Object(entries) => entries
                .iter()
                .find_map(|(_, value)| value.nonfinite_token()),
            _ => None,
        }
    }

    /// Convert from `serde_json::Value` (integer/float tokens are kept distinguishable).
    pub fn from_serde(value: &serde_json::Value) -> Result<Json, String> {
        let mut out = Json::Null;
        convert_value(value, &mut out)?;
        Ok(out)
    }

    /// Convert to `serde_json::Value` for the store/SQLite boundary.
    pub fn to_serde(&self) -> Result<serde_json::Value, String> {
        match self {
            Json::Null => Ok(serde_json::Value::Null),
            Json::Bool(flag) => Ok(serde_json::Value::Bool(*flag)),
            Json::Int(digits) => {
                serde_json::from_str::<serde_json::Value>(digits).map_err(|error| error.to_string())
            }
            Json::Float(value) => serde_json::Number::from_f64(*value)
                .map(serde_json::Value::Number)
                .ok_or_else(|| "non-finite float".to_string()),
            Json::Str(text) => Ok(serde_json::Value::String(text.clone())),
            Json::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(item.to_serde()?);
                }
                Ok(serde_json::Value::Array(out))
            }
            Json::Object(entries) => {
                let mut map = serde_json::Map::new();
                for (key, value) in entries {
                    map.insert(key.clone(), value.to_serde()?);
                }
                Ok(serde_json::Value::Object(map))
            }
        }
    }
}

fn normalize_int(digits: &str) -> String {
    let negative = digits.starts_with('-');
    let body = digits.trim_start_matches('-').trim_start_matches('0');
    let body = if body.is_empty() { "0" } else { body };
    if negative && body != "0" {
        format!("-{body}")
    } else {
        body.to_string()
    }
}

fn convert_value(value: &serde_json::Value, out: &mut Json) -> Result<(), String> {
    match value {
        serde_json::Value::Null => *out = Json::Null,
        serde_json::Value::Bool(flag) => *out = Json::Bool(*flag),
        serde_json::Value::Number(number) => {
            let token = number.to_string();
            let is_float = token.contains('.') || token.contains('e') || token.contains('E');
            if is_float {
                let parsed: f64 = token
                    .parse()
                    .map_err(|_| format!("invalid float token {token}"))?;
                *out = Json::Float(parsed);
            } else {
                let negative = token.starts_with('-');
                let body = token.trim_start_matches('-').trim_start_matches('0');
                let body = if body.is_empty() { "0" } else { body };
                *out = Json::Int(if negative && body != "0" {
                    format!("-{body}")
                } else {
                    body.to_string()
                });
            }
        }
        serde_json::Value::String(text) => *out = Json::Str(text.clone()),
        serde_json::Value::Array(items) => {
            let mut converted = Vec::with_capacity(items.len());
            for item in items {
                let mut child = Json::Null;
                convert_value(item, &mut child)?;
                converted.push(child);
            }
            *out = Json::Array(converted);
        }
        serde_json::Value::Object(map) => {
            let mut entries = Vec::with_capacity(map.len());
            for (key, value) in map {
                let mut child = Json::Null;
                convert_value(value, &mut child)?;
                entries.push((key.clone(), child));
            }
            *out = Json::Object(entries);
        }
    }
    Ok(())
}

const NAN_SENTINEL: &str = "\u{1}__DSH_PY_NAN__\u{1}";
const INF_SENTINEL: &str = "\u{1}__DSH_PY_INF__\u{1}";
const NEG_INF_SENTINEL: &str = "\u{1}__DSH_PY_NEGINF__\u{1}";

/// Replace bare `NaN`/`Infinity`/`-Infinity` tokens outside strings with sentinel strings so
/// `serde_json` can parse Python's lax float tokens.
fn prepare_python_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    let mut in_string = false;
    while let Some((index, ch)) = chars.next() {
        if in_string {
            out.push(ch);
            if ch == '\\' {
                if let Some((_, escaped)) = chars.next() {
                    out.push(escaped);
                }
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push('"');
            continue;
        }
        let rest = &text[index..];
        if rest.starts_with("-Infinity") {
            out.push_str(NEG_INF_SENTINEL);
            for _ in 0..("-Infinity".len() - 1) {
                chars.next();
            }
            continue;
        }
        if rest.starts_with("Infinity") {
            out.push_str(INF_SENTINEL);
            for _ in 0..("Infinity".len() - 1) {
                chars.next();
            }
            continue;
        }
        if rest.starts_with("NaN") {
            out.push_str(NAN_SENTINEL);
            for _ in 0..("NaN".len() - 1) {
                chars.next();
            }
            continue;
        }
        out.push(ch);
    }
    out
}

fn restore_python_tokens(value: &mut Json) {
    match value {
        Json::Str(text) => {
            if text == NAN_SENTINEL {
                *value = Json::Float(f64::NAN);
            } else if text == INF_SENTINEL {
                *value = Json::Float(f64::INFINITY);
            } else if text == NEG_INF_SENTINEL {
                *value = Json::Float(f64::NEG_INFINITY);
            }
        }
        Json::Array(items) => {
            for item in items {
                restore_python_tokens(item);
            }
        }
        Json::Object(entries) => {
            for (_, item) in entries {
                restore_python_tokens(item);
            }
        }
        _ => {}
    }
}

enum WriterMode {
    Compact,
    Canonical,
}

fn write_value(value: &Json, out: &mut String, mode: WriterMode) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Int(digits) => out.push_str(digits),
        Json::Float(number) => out.push_str(&format_python_float(*number)),
        Json::Str(text) => write_python_string(text, out),
        Json::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(
                    item,
                    out,
                    match mode {
                        WriterMode::Compact => WriterMode::Compact,
                        WriterMode::Canonical => WriterMode::Canonical,
                    },
                );
            }
            out.push(']');
        }
        Json::Object(entries) => {
            out.push('{');
            let mut ordered: Vec<&(String, Json)> = entries.iter().collect();
            if matches!(mode, WriterMode::Canonical) {
                ordered.sort_by(|a, b| a.0.cmp(&b.0));
            }
            for (index, (key, value)) in ordered.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_python_string(key, out);
                out.push(':');
                write_value(
                    value,
                    out,
                    match mode {
                        WriterMode::Compact => WriterMode::Compact,
                        WriterMode::Canonical => WriterMode::Canonical,
                    },
                );
            }
            out.push('}');
        }
    }
}

fn write_python_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str("\\u");
                let _ = write!(out, "{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_pretty(value: &Json, out: &mut String, level: usize) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Int(digits) => out.push_str(digits),
        Json::Float(number) => out.push_str(&format_python_float(*number)),
        Json::Str(text) => write_python_string(text, out),
        Json::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push('\n');
                push_indent(out, level + 1);
                write_pretty(item, out, level + 1);
            }
            out.push('\n');
            push_indent(out, level);
            out.push(']');
        }
        Json::Object(entries) => {
            if entries.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (index, (key, value)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push('\n');
                push_indent(out, level + 1);
                write_python_string(key, out);
                out.push_str(": ");
                write_pretty(value, out, level + 1);
            }
            out.push('\n');
            push_indent(out, level);
            out.push('}');
        }
    }
}

fn push_indent(out: &mut String, level: usize) {
    for _ in 0..level {
        out.push_str("  ");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_preserves_int_vs_float_tokens() {
        let parsed = Json::parse(r#"{"i":999999,"f":999999.0,"s":"x","n":-0}"#).unwrap();
        assert_eq!(parsed.get("i"), Some(&Json::Int("999999".to_string())));
        assert_eq!(parsed.get("f"), Some(&Json::Float(999999.0)));
        assert_eq!(parsed.get("n"), Some(&Json::Int("0".to_string())));
        assert_eq!(
            parsed.get("i").unwrap().canonical(),
            "999999",
            "integer token must not be re-formatted as a float"
        );
        assert_eq!(parsed.get("f").unwrap().canonical(), "999999.0");
    }

    #[test]
    fn writers_match_python_layout() {
        let value = Json::object(vec![
            ("b", Json::array(vec![Json::float(1.0), Json::int(2)])),
            ("a", Json::str("中文\"x\n")),
        ]);
        assert_eq!(value.dumps(), "{\"b\":[1.0,2],\"a\":\"中文\\\"x\\n\"}");
        assert_eq!(value.canonical(), "{\"a\":\"中文\\\"x\\n\",\"b\":[1.0,2]}");
        assert_eq!(
            value.pretty(),
            "{\n  \"b\": [\n    1.0,\n    2\n  ],\n  \"a\": \"中文\\\"x\\n\"\n}"
        );
    }
}
