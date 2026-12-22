//! Python-dict/JSON helpers over `qagent_paper::Json`.
//!
//! The episode state, decision records and tool payloads are JSON-shaped Python dicts.
//! Internally the crate keeps the insertion-ordered, int/float-preserving
//! [`qagent_paper::Json`] tree so persisted state bytes, field order and CPython float text
//! stay exact. This module adds the few writers the original uses with default separators
//! (`, ` / `: `) for size bounds and `encoded`/`study_method_sha256`, plus Python truthiness
//! and equality helpers.

use qagent_core::format_python_float;
use qagent_paper::Json;

pub use qagent_paper::Json as PyJson;

pub fn object(entries: Vec<(&str, Json)>) -> Json {
    Json::object(entries)
}

pub fn obj_owned(entries: Vec<(String, Json)>) -> Json {
    Json::Object(entries)
}

pub fn get<'a>(value: &'a Json, key: &str) -> Option<&'a Json> {
    value.get(key)
}

pub fn get_mut<'a>(value: &'a mut Json, key: &str) -> Option<&'a mut Json> {
    match value {
        Json::Object(entries) => entries
            .iter_mut()
            .find(|(name, _)| name == key)
            .map(|(_, item)| item),
        _ => None,
    }
}

pub fn array_mut<'a>(value: &'a mut Json, key: &str) -> Option<&'a mut Vec<Json>> {
    match get_mut(value, key) {
        Some(Json::Array(items)) => Some(items),
        _ => None,
    }
}

pub fn get_or<'a>(value: &'a Json, key: &str, default: &'a Json) -> &'a Json {
    value.get(key).unwrap_or(default)
}

pub fn get_str<'a>(value: &'a Json, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Json::as_str)
}

pub fn get_array<'a>(value: &'a Json, key: &str) -> Option<&'a [Json]> {
    value.get(key).and_then(Json::as_array)
}

pub fn get_bool(value: &Json, key: &str) -> Option<bool> {
    value.get(key).and_then(Json::as_bool)
}

pub fn truthy(value: &Json) -> bool {
    value.truthy()
}

/// Python `str.isspace()`: Unicode whitespace plus the information separators
/// U+001C..U+001F that Rust's `char::is_whitespace` does not classify as whitespace.
pub fn py_isspace(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{001c}'..='\u{001f}')
}

/// Python `str.strip()`.
pub fn py_strip(text: &str) -> &str {
    text.trim_matches(py_isspace)
}

/// Python `type(value).__name__` for the JSON domain.
pub fn py_type_name(value: &Json) -> &'static str {
    match value {
        Json::Null => "NoneType",
        Json::Bool(_) => "bool",
        Json::Int(_) => "int",
        Json::Float(_) => "float",
        Json::Str(_) => "str",
        Json::Array(_) => "list",
        Json::Object(_) => "dict",
    }
}

pub fn is_none(value: &Json) -> bool {
    matches!(value, Json::Null)
}

/// Set an object key in place, preserving the original position; append when absent.
pub fn set_key(value: &mut Json, key: &str, item: Json) {
    if let Json::Object(entries) = value {
        if let Some((_, slot)) = entries.iter_mut().find(|(name, _)| name == key) {
            *slot = item;
        } else {
            entries.push((key.to_string(), item));
        }
    }
}

/// `dict.setdefault`: insert only when the key is absent.
pub fn set_default(value: &mut Json, key: &str, item: Json) {
    if let Json::Object(entries) = value {
        if !entries.iter().any(|(name, _)| name == key) {
            entries.push((key.to_string(), item));
        }
    }
}

/// `dict.pop(key, default)`.
pub fn pop_key(value: &mut Json, key: &str, default: Json) -> Json {
    if let Json::Object(entries) = value {
        if let Some(index) = entries.iter().position(|(name, _)| name == key) {
            return entries.remove(index).1;
        }
    }
    default
}

pub fn remove_key(value: &mut Json, key: &str) {
    if let Json::Object(entries) = value {
        entries.retain(|(name, _)| name != key);
    }
}

/// Merge `source` entries into `target` (`{**target, **source}`), preserving existing key
/// positions and appending new keys.
pub fn merge_into(target: &mut Json, source: &Json) {
    if let (Json::Object(target_entries), Json::Object(source_entries)) = (target, source) {
        for (key, item) in source_entries {
            if let Some((_, slot)) = target_entries.iter_mut().find(|(name, _)| name == key) {
                *slot = item.clone();
            } else {
                target_entries.push((key.clone(), item.clone()));
            }
        }
    }
}

/// Python `str(value)` for the JSON value domain (used for f-strings, labels and defaults).
pub fn py_str(value: &Json) -> String {
    match value {
        Json::Null => "None".to_string(),
        Json::Bool(true) => "True".to_string(),
        Json::Bool(false) => "False".to_string(),
        Json::Int(digits) => digits.clone(),
        Json::Float(number) => format_python_float(*number),
        Json::Str(text) => text.clone(),
        Json::Array(items) => {
            let inner: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", inner.join(", "))
        }
        Json::Object(entries) => {
            let inner: Vec<String> = entries
                .iter()
                .map(|(key, item)| {
                    format!("{}: {}", py_repr(&Json::Str(key.clone())), py_repr(item))
                })
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
}

/// Python `repr(value)` for the JSON value domain.
pub fn py_repr(value: &Json) -> String {
    match value {
        Json::Str(text) => quote_python_string(text),
        other => py_str(other),
    }
}

fn quote_python_string(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c == '\u{007f}' || ('\u{0080}'..='\u{009f}').contains(&c) => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python `==` for the JSON value domain: numbers compare by value (`bool` counts as 0/1),
/// containers recursively, objects ignore order.
pub fn py_eq(left: &Json, right: &Json) -> bool {
    match (left, right) {
        (Json::Null, Json::Null) => true,
        (Json::Bool(a), Json::Bool(b)) => a == b,
        (Json::Str(a), Json::Str(b)) => a == b,
        (Json::Bool(a), Json::Int(b)) | (Json::Int(b), Json::Bool(a)) => {
            let value = if *a { 1 } else { 0 };
            normalize_int(b) == value.to_string()
        }
        (Json::Bool(a), Json::Float(b)) | (Json::Float(b), Json::Bool(a)) => {
            let value = if *a { 1.0 } else { 0.0 };
            value == *b
        }
        (Json::Int(a), Json::Int(b)) => normalize_int(a) == normalize_int(b),
        (Json::Float(a), Json::Float(b)) => a == b,
        (Json::Int(a), Json::Float(b)) | (Json::Float(b), Json::Int(a)) => {
            // Python compares `int` and `float` by exact value (not by rounding the int to
            // f64), so arbitrary-precision integers near/above 2**53 are handled via the
            // float's exact decimal integer expansion.
            if !b.is_finite() || b.fract() != 0.0 {
                return false;
            }
            normalize_int(a) == normalize_int(&format!("{b:.0}"))
        }
        (Json::Array(a), Json::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| py_eq(x, y))
        }
        (Json::Object(a), Json::Object(b)) => {
            if a.len() != b.len() {
                return false;
            }
            a.iter().all(|(key, value)| {
                b.iter()
                    .find(|(other_key, _)| other_key == key)
                    .map(|(_, other)| py_eq(value, other))
                    .unwrap_or(false)
            })
        }
        _ => false,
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

/// Python truthiness of a JSON value as an `f64`-like number (`bool` is a number to
/// `float()`; strings are parsed; `None` fails).
pub fn py_float(value: &Json) -> Option<f64> {
    match value {
        Json::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        Json::Int(digits) => digits.parse::<f64>().ok(),
        Json::Float(number) => Some(*number),
        Json::Str(text) => {
            let parsed: f64 = text.trim().parse().ok()?;
            Some(parsed)
        }
        _ => None,
    }
}

/// `int` token only (`type(value) is int`), rejecting bool/float/string.
pub fn as_python_int(value: &Json) -> Option<i64> {
    match value {
        Json::Int(digits) => digits.parse::<i64>().ok(),
        _ => None,
    }
}

enum WriterMode {
    Spaced,
    SpacedSorted,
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
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_spaced(value: &Json, out: &mut String, mode: &WriterMode) -> Result<(), String> {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Int(digits) => out.push_str(digits),
        Json::Float(number) => {
            if !number.is_finite() {
                return Err("Out of range float values are not JSON compliant".to_string());
            }
            out.push_str(&format_python_float(*number));
        }
        Json::Str(text) => write_python_string(text, out),
        Json::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_spaced(item, out, mode)?;
            }
            out.push(']');
        }
        Json::Object(entries) => {
            out.push('{');
            let mut ordered: Vec<&(String, Json)> = entries.iter().collect();
            if matches!(mode, WriterMode::SpacedSorted) {
                ordered.sort_by(|a, b| a.0.cmp(&b.0));
            }
            for (index, (key, item)) in ordered.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_python_string(key, out);
                out.push_str(": ");
                write_spaced(item, out, mode)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

/// `json.dumps(value, ensure_ascii=False, allow_nan=False)` (default separators).
pub fn dumps_default(value: &Json) -> Result<String, String> {
    let mut out = String::new();
    write_spaced(value, &mut out, &WriterMode::Spaced)?;
    Ok(out)
}

/// `json.dumps(value, ensure_ascii=False, sort_keys=True, allow_nan=False)` with default
/// separators (used for `study_method_sha256` in `episode_runtime.make_context`).
pub fn dumps_default_sorted(value: &Json) -> Result<String, String> {
    let mut out = String::new();
    write_spaced(value, &mut out, &WriterMode::SpacedSorted)?;
    Ok(out)
}

/// `json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False)` (report blocks).
pub fn dumps_pretty(value: &Json) -> Result<String, String> {
    // `Json::pretty` emits CPython `indent=2` layout without validating non-finite floats;
    // reject those the way `allow_nan=False` does.
    if !all_finite(value) {
        return Err("Out of range float values are not JSON compliant".to_string());
    }
    Ok(value.pretty())
}

fn all_finite(value: &Json) -> bool {
    match value {
        Json::Float(number) => number.is_finite(),
        Json::Array(items) => items.iter().all(all_finite),
        Json::Object(entries) => entries.iter().all(|(_, item)| all_finite(item)),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_dumps_matches_python_separators() {
        let value = Json::object(vec![
            ("b", Json::array(vec![Json::float(1.0), Json::int(2)])),
            ("a", Json::str("中文\"x\n")),
        ]);
        assert_eq!(
            dumps_default(&value).unwrap(),
            "{\"b\": [1.0, 2], \"a\": \"中文\\\"x\\n\"}"
        );
        assert_eq!(
            dumps_default_sorted(&value).unwrap(),
            "{\"a\": \"中文\\\"x\\n\", \"b\": [1.0, 2]}"
        );
    }

    #[test]
    fn python_equality_handles_bool_and_number() {
        assert!(py_eq(&Json::Bool(true), &Json::Int("1".to_string())));
        assert!(py_eq(&Json::Int("1".to_string()), &Json::Float(1.0)));
        assert!(!py_eq(&Json::Bool(true), &Json::Int("2".to_string())));
        assert!(py_eq(
            &Json::object(vec![("a", Json::int(1)), ("b", Json::int(2))]),
            &Json::object(vec![("b", Json::int(2)), ("a", Json::int(1))])
        ));
        // Exact int/float comparison beyond f64 precision and for large floats.
        assert!(!py_eq(
            &Json::Int("9007199254740993".to_string()),
            &Json::Float(9007199254740992.0)
        ));
        assert!(py_eq(
            &Json::Int("100000000000000000000".to_string()),
            &Json::Float(1e20)
        ));
        assert!(!py_eq(
            &Json::Int("99999999999999999999".to_string()),
            &Json::Float(1e20)
        ));
        assert!(!py_eq(&Json::Int("1".to_string()), &Json::Float(1.5)));
        assert!(py_eq(&Json::Int("-0".to_string()), &Json::Float(-0.0)));
        assert!(py_eq(&Json::Int("0".to_string()), &Json::Float(-0.0)));
    }
}
