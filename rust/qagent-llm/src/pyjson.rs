//! Python-compatible JSON text and value helpers.
//!
//! The original emits and compares JSON through CPython's `json` module:
//! `ensure_ascii=False`, insertion-ordered objects, `", "`/`": "` or compact separators,
//! shortest-round-trip float text (`1.0`, `1e+16`, ...), and `allow_nan=False` for
//! `clean`/`encoded`/request bodies. `serde_json` cannot hold non-finite floats and its
//! float layout differs from CPython, so the writer below follows CPython's rules (the same
//! rules as `qagent-core`'s `pyjson` module).
//!
//! JSON parsing uses `serde_json` for valid documents. Malformed input is reported as
//! `JSONDecodeError` (a `ValueError` subclass in Python). Common CPython decoder messages
//! and positions are reproduced; exotic malformed inputs may still differ in wording.

use serde_json::{Map, Number, Value};

use crate::error::ModelError;

/// Serialization options matching the call sites in the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DumpOptions {
    /// `separators=(",", ":")` when true; CPython default `", "`/`": "` when false.
    pub compact: bool,
    /// Sort object keys recursively (used only for deterministic driver output).
    pub sort_keys: bool,
}

impl DumpOptions {
    /// `json.dumps(..., ensure_ascii=False)` (default separators with spaces).
    pub fn python_default() -> Self {
        Self {
            compact: false,
            sort_keys: false,
        }
    }

    /// `json.dumps(..., ensure_ascii=False, separators=(",", ":"))` (httpx request bodies).
    pub fn compact() -> Self {
        Self {
            compact: true,
            sort_keys: false,
        }
    }

    /// Compact + recursively sorted keys, for canonical differential output.
    pub fn canonical() -> Self {
        Self {
            compact: true,
            sort_keys: true,
        }
    }
}

/// CPython `repr(float)` / `json.dumps(..., allow_nan=True)` float text.
pub fn format_python_float(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        };
    }
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    let scientific = format!("{value:e}");
    let (negative, body) = match scientific.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, scientific.as_str()),
    };
    let Some((mantissa, exponent)) = body.split_once('e') else {
        return scientific;
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let digits = digits.trim_start_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let decpt = exponent + 1;
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    if decpt <= -4 || decpt > 16 {
        let (first, rest) = digits.split_at(1);
        out.push_str(first);
        if !rest.is_empty() {
            out.push('.');
            out.push_str(rest);
        }
        let sign = if exponent >= 0 { '+' } else { '-' };
        use std::fmt::Write as _;
        let _ = write!(out, "e{sign}{:02}", exponent.unsigned_abs());
    } else if decpt <= 0 {
        out.push_str("0.");
        for _ in 0..(-decpt) {
            out.push('0');
        }
        out.push_str(digits);
    } else {
        let point = decpt as usize;
        if point >= digits.len() {
            out.push_str(digits);
            for _ in 0..(point - digits.len()) {
                out.push('0');
            }
            out.push_str(".0");
        } else {
            out.push_str(&digits[..point]);
            out.push('.');
            out.push_str(&digits[point..]);
        }
    }
    out
}

/// `json.dumps(..., ensure_ascii=False)` string escaping.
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
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Render one JSON value the way CPython's `json.dumps` would.
pub fn dumps(value: &Value, options: &DumpOptions) -> Result<String, ModelError> {
    let mut out = String::new();
    write_value(value, options, &mut out)?;
    Ok(out)
}

fn write_value(value: &Value, options: &DumpOptions, out: &mut String) -> Result<(), ModelError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => out.push_str(&format_number(number)?),
        Value::String(text) => write_python_string(text, out),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                    if !options.compact {
                        out.push(' ');
                    }
                }
                write_value(item, options, out)?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            if options.sort_keys {
                entries.sort_by(|left, right| left.0.cmp(right.0));
            }
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                    if !options.compact {
                        out.push(' ');
                    }
                }
                write_python_string(key, out);
                out.push(':');
                if !options.compact {
                    out.push(' ');
                }
                write_value(item, options, out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

/// Python `json.dumps` number text for a `serde_json` number (with `arbitrary_precision`).
fn format_number(number: &Number) -> Result<String, ModelError> {
    let raw = number.to_string();
    let is_float = raw.contains('.') || raw.contains('e') || raw.contains('E');
    if !is_float {
        // CPython parses JSON integers as int and prints them canonically (`-0` -> `0`).
        if raw == "-0" {
            return Ok("0".to_string());
        }
        return Ok(raw);
    }
    let value: f64 = raw.parse().unwrap_or(f64::INFINITY);
    if !value.is_finite() {
        let token = if value.is_nan() {
            "nan"
        } else if value.is_sign_negative() {
            "-inf"
        } else {
            "inf"
        };
        return Err(ModelError::value_error(format!(
            "Out of range float values are not JSON compliant: {token}"
        )));
    }
    Ok(format_python_float(value))
}

/// Recursively sorted copy of a JSON value.
pub fn sorted_keys(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(sorted_keys).collect()),
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|left, right| left.0.cmp(right.0));
            let mut sorted = Map::new();
            for (key, item) in entries {
                sorted.insert(key.clone(), sorted_keys(item));
            }
            Value::Object(sorted)
        }
        other => other.clone(),
    }
}

/// Canonical compact output with recursively sorted keys (driver/golden only).
pub fn canonical(value: &Value) -> String {
    dumps(value, &DumpOptions::canonical()).unwrap_or_else(|_| "null".to_string())
}

/// Python type name for a JSON value (`NoneType`, `bool`, `int`/`float`, `str`, `list`, `dict`).
pub fn py_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(number) => {
            let raw = number.to_string();
            if raw.contains('.') || raw.contains('e') || raw.contains('E') {
                "float"
            } else {
                "int"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Python truthiness for JSON values.
pub fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().map(|item| item != 0.0).unwrap_or(true),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Python `json.loads`: returns `JSONDecodeError` (a `ValueError` subclass) on malformed input.
pub fn loads(text: &str) -> Result<Value, ModelError> {
    match serde_json::from_str::<Value>(text) {
        Ok(value) => Ok(value),
        Err(error) => Err(python_decode_error(text, &error)),
    }
}

fn line_col_for_char_pos(text: &str, char_pos: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut column = 1usize;
    for ch in text.chars().take(char_pos) {
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

fn json_decode_error_at(text: &str, char_pos: usize, message: &str) -> ModelError {
    let (line, column) = line_col_for_char_pos(text, char_pos);
    ModelError::json_decode_error(format!(
        "{message}: line {line} column {column} (char {char_pos})"
    ))
}

/// Convert serde's byte-oriented line/column into a Python char position.
fn serde_char_position(text: &str, error: &serde_json::Error) -> usize {
    let target_line = error.line().max(1);
    let target_column = error.column().max(1);
    let mut line = 1usize;
    let mut byte_offset = 0usize;
    for (index, ch) in text.char_indices() {
        if line == target_line {
            byte_offset = index;
            break;
        }
        if ch == '\n' {
            line += 1;
            byte_offset = index + 1;
        }
    }
    if line < target_line {
        return text.chars().count();
    }
    let line_start = byte_offset;
    let mut byte_index = (line_start + target_column - 1).min(text.len());
    while byte_index > line_start && !text.is_char_boundary(byte_index) {
        byte_index -= 1;
    }
    text[..byte_index].chars().count()
}

/// Approximate CPython's `json.JSONDecodeError` text for the common serde failures.
fn python_decode_error(text: &str, error: &serde_json::Error) -> ModelError {
    let rendered = error.to_string();
    let head = rendered
        .split(" at line ")
        .next()
        .unwrap_or(rendered.as_str());
    let mut pos = serde_char_position(text, error);
    // CPython reports invalid literals (`not json`, `tru`, ...) at the token start; serde
    // reports where the identifier comparison failed (one or more chars later).
    if head == "expected ident" {
        let chars: Vec<char> = text.chars().collect();
        let mut start = pos.min(chars.len());
        while start > 0 && chars[start - 1].is_ascii_alphanumeric() {
            start -= 1;
        }
        pos = start;
    }
    let trimmed_len = text.chars().count();
    let at_end = pos >= trimmed_len;
    let message = match head {
        "expected value" | "expected ident" => "Expecting value",
        "key must be a string" => "Expecting property name enclosed in double quotes",
        "expected `,` or `}`" | "expected `,` or `]`" | "expected `,`" => "Expecting ',' delimiter",
        "expected `:`" => "Expecting ':' delimiter",
        "trailing characters" => "Extra data",
        "EOF while parsing a value" => "Expecting value",
        "EOF while parsing a list" => "Expecting value",
        "EOF while parsing an object" | "EOF while parsing an object key" => {
            "Expecting property name enclosed in double quotes"
        }
        "trailing comma" => {
            // CPython sees the container context: arrays expect a value, objects a key.
            if in_object_context(text, pos) {
                "Expecting property name enclosed in double quotes"
            } else {
                "Expecting value"
            }
        }
        "EOF while parsing a string" => {
            // CPython points at the opening quote, not EOF.
            let chars: Vec<char> = text.chars().collect();
            let mut opening = chars.len().saturating_sub(1);
            let mut escaped = false;
            let mut found = None;
            for (index, ch) in chars.iter().enumerate() {
                if escaped {
                    escaped = false;
                    continue;
                }
                if *ch == '\\' {
                    escaped = true;
                } else if *ch == '"' {
                    opening = index;
                    found = Some(index);
                }
            }
            let _ = found;
            return json_decode_error_at(text, opening, "Unterminated string starting at");
        }
        "control character (\\u0000-\\u001F) found while parsing a string" => {
            "Invalid control character at"
        }
        "invalid escape" => "Invalid \\escape",
        "invalid unicode code point" | "invalid \\uXXXX escape" => "Invalid \\uXXXX escape",
        "lone leading surrogate in hex escape" | "unexpected end of hex escape" => {
            "Invalid \\uXXXX escape"
        }
        "number out of range" => {
            return json_decode_error_at(text, pos, "Expecting value");
        }
        "recursion limit exceeded" => {
            "maximum recursion depth exceeded while decoding a JSON object from a unicode string"
        }
        _ if at_end => "Expecting value",
        _ => "Expecting value",
    };
    json_decode_error_at(text, pos, message)
}

/// Whether the malformed position sits inside an object (for trailing-comma wording).
fn in_object_context(text: &str, pos: usize) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut stack: Vec<char> = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    for ch in chars.iter().take(pos.min(chars.len())) {
        if in_string {
            if escaped {
                escaped = false;
            } else if *ch == '\\' {
                escaped = true;
            } else if *ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => stack.push('{'),
            '[' => stack.push('['),
            '}' => {
                stack.pop();
            }
            ']' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack.last() == Some(&'{')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_match_cpython_repr() {
        let cases = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (0.1, "0.1"),
            (1e-5, "1e-05"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1.5e16, "1.5e+16"),
            (f64::NAN, "NaN"),
        ];
        for (value, expected) in cases {
            assert_eq!(format_python_float(value), expected, "{value}");
        }
    }

    #[test]
    fn dumps_matches_python_defaults_and_compact() {
        let value: Value =
            serde_json::from_str(r#"{"z":1,"a":[2.0,"中文",null],"s":"a\"\\\u0001"}"#).unwrap();
        assert_eq!(
            dumps(&value, &DumpOptions::python_default()).unwrap(),
            "{\"z\": 1, \"a\": [2.0, \"中文\", null], \"s\": \"a\\\"\\\\\\u0001\"}"
        );
        assert_eq!(
            dumps(&value, &DumpOptions::compact()).unwrap(),
            "{\"z\":1,\"a\":[2.0,\"中文\",null],\"s\":\"a\\\"\\\\\\u0001\"}"
        );
    }

    #[test]
    fn loads_rejects_malformed_json_with_python_message() {
        let error = loads("{not json}").unwrap_err();
        assert_eq!(error.class(), "JSONDecodeError");
        assert!(error.is_value_error());
        assert_eq!(
            error.visible_text(),
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)"
        );
    }

    #[test]
    fn loads_accepts_valid_json_and_preserves_order() {
        let value = loads(r#"{"b":1,"a":[true,null,"x"]}"#).unwrap();
        let keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["b", "a"]);
        assert_eq!(canonical(&value), r#"{"a":[true,null,"x"],"b":1}"#);
    }
}
