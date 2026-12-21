//! Python-compatible JSON text, parsing, value coercion, and CPython error text.
//!
//! The original emits and compares JSON through CPython's `json` module:
//! `ensure_ascii=False`, insertion-ordered objects, `", "`/`": "` or compact separators,
//! shortest-round-trip float text (`1.0`, `1e+16`, ...), `allow_nan=False` for
//! `clean`/`encoded`/request bodies, and default permissive decoding for provider responses
//! (`NaN`, `Infinity`, `-Infinity` accepted; duplicate keys keep first position/last value).
//!
//! `loads`/`loads_bytes` implement a CPython-compatible decoder instead of delegating to
//! `serde_json`: positions and messages for truncated containers, trailing commas, invalid
//! literals, control characters, escapes, `Extra data`, whitespace EOF, `UnicodeDecodeError`
//! and `RecursionError` follow `json.loads`. Bytes inputs reproduce `json.detect_encoding`
//! (UTF-8/UTF-16/UTF-32 with BOM and no-BOM heuristics) and strip the BOM like
//! `json.loads(bytes)`.
//!
//! Known deliberate deviation: CPython can hold lone surrogate code points; Rust strings
//! cannot. Lone `\uD800`-style escapes are decoded to U+FFFD (surrogate pairs still combine).
//! Non-finite numbers are represented as `serde_json::Number` raw tokens (`NaN`/`Infinity`/
//! `-Infinity`), which round-trip through `dumps`.

use serde::Deserialize as _;
use serde_json::{Map, Number, Value};

use crate::error::ModelError;

/// Internal sentinel for JSON `NaN` (CPython accepts the bare token; `serde_json::Number`
/// cannot hold NaN and no valid numeric literal yields NaN). A real JSON string equal to this
/// private-use sequence would be misread as NaN; the sequence is not a normal credential or
/// model value. `Infinity`/`-Infinity` use overflow Number raws (`1e400` / `-1e400`) instead.
const NAN_SENTINEL: &str = "\u{F0000}qagent:nan\u{F0001}";

/// Whether a parsed value stands for Python's float NaN.
pub fn is_nan_value(value: &Value) -> bool {
    matches!(value, Value::String(text) if text == NAN_SENTINEL)
}

/// Internal NaN sentinel value.
pub fn nan_value() -> Value {
    Value::String(NAN_SENTINEL.to_string())
}

/// Serialization options matching the call sites in the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DumpOptions {
    /// `separators=(",", ":")` when true; CPython default `", "`/`": "` when false.
    pub compact: bool,
    /// Sort object keys recursively (used only for deterministic driver output).
    pub sort_keys: bool,
    /// `allow_nan`: `false` matches `clean`/`encoded`/httpx request bodies; `true` matches
    /// `json.dumps` defaults (driver/golden output only).
    pub allow_nan: bool,
}

impl DumpOptions {
    /// `json.dumps(..., ensure_ascii=False, allow_nan=False)` (default separators).
    pub fn python_default() -> Self {
        Self {
            compact: false,
            sort_keys: false,
            allow_nan: false,
        }
    }

    /// `json.dumps(..., ensure_ascii=False, separators=(",", ":"), allow_nan=False)`
    /// (httpx request bodies and compact driver payloads).
    pub fn compact() -> Self {
        Self {
            compact: true,
            sort_keys: false,
            allow_nan: false,
        }
    }

    /// Compact + recursively sorted keys + `allow_nan=True`, for canonical driver output.
    pub fn canonical() -> Self {
        Self {
            compact: true,
            sort_keys: true,
            allow_nan: true,
        }
    }

    /// Compact separators + `allow_nan=True` (Python `json.dumps` defaults for driver
    /// payload strings such as `usage_json` and event payloads).
    pub fn compact_python() -> Self {
        Self {
            compact: true,
            sort_keys: false,
            allow_nan: true,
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

/// Python `str(float)` (non-finite values are `nan`/`inf`/`-inf`, not JSON tokens).
pub fn format_python_str_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }
    format_python_float(value)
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
        Value::Number(number) => out.push_str(&format_number(number, options.allow_nan)?),
        Value::String(text) if text == NAN_SENTINEL => {
            if options.allow_nan {
                out.push_str("NaN");
            } else {
                return Err(float_out_of_range("nan"));
            }
        }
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

fn float_out_of_range(token: &str) -> ModelError {
    ModelError::value_error(format!(
        "Out of range float values are not JSON compliant: {token}"
    ))
}

/// Python `json.dumps` number text for a `serde_json` number (with `arbitrary_precision`).
fn format_number(number: &Number, allow_nan: bool) -> Result<String, ModelError> {
    let raw = number.to_string();
    let is_float = raw.contains('.')
        || raw.contains('e')
        || raw.contains('E')
        || matches!(raw.as_str(), "NaN" | "Infinity" | "-Infinity");
    if !is_float {
        // CPython parses JSON integers as int and prints them canonically (`-0` -> `0`).
        if raw == "-0" {
            return Ok("0".to_string());
        }
        return Ok(raw);
    }
    let value: f64 = raw.parse().unwrap_or(f64::INFINITY);
    if !value.is_finite() {
        if !allow_nan {
            let token = if value.is_nan() {
                "nan"
            } else if value.is_sign_negative() {
                "-inf"
            } else {
                "inf"
            };
            return Err(float_out_of_range(token));
        }
        return Ok(format_python_float(value));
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

/// Canonical compact output with recursively sorted keys and `allow_nan=True`
/// (driver/golden only).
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
            if raw.contains('.')
                || raw.contains('e')
                || raw.contains('E')
                || matches!(raw.as_str(), "NaN" | "Infinity" | "-Infinity")
            {
                "float"
            } else {
                "int"
            }
        }
        Value::String(text) if text == NAN_SENTINEL => "float",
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
        Value::Number(number) => {
            let raw = number.to_string();
            if let Some(parsed) = parse_python_int(&raw) {
                parsed != "0"
            } else {
                // floats (including NaN/Infinity): nan != 0 is True, ±inf != 0 is True.
                raw.parse::<f64>().map(|item| item != 0.0).unwrap_or(true)
            }
        }
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Parse a base-10 Python `int()` string: ASCII whitespace trim, optional sign, digits with
/// single underscores between digits. Returns the canonical decimal text (e.g. `+007` -> `7`,
/// `-0` -> `0`). Used for Pydantic int coercion, `retry:` parsing, and config/usage checks.
pub fn parse_python_int(text: &str) -> Option<String> {
    let trimmed = text.trim_matches(|ch: char| ch.is_ascii_whitespace());
    if trimmed.is_empty() {
        return None;
    }
    let (negative, rest) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    if rest.is_empty() {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut digits = String::new();
    let mut previous_digit = false;
    for (index, byte) in bytes.iter().enumerate() {
        if byte.is_ascii_digit() {
            digits.push(*byte as char);
            previous_digit = true;
        } else if *byte == b'_' {
            // Underscores only between digits.
            if !previous_digit
                || bytes
                    .get(index + 1)
                    .is_none_or(|next| !next.is_ascii_digit())
            {
                return None;
            }
            previous_digit = false;
        } else {
            return None;
        }
    }
    let digits = digits.trim_start_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    if negative && digits != "0" {
        Some(format!("-{digits}"))
    } else {
        Some(digits.to_string())
    }
}

/// Python `str(value)` for JSON values (used for config API keys and provider messages).
pub fn py_str(value: &Value) -> String {
    if is_nan_value(value) {
        return "nan".to_string();
    }
    match value {
        Value::String(text) => text.clone(),
        other => py_repr(other),
    }
}

fn py_repr_string(text: &str) -> String {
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
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn py_repr(value: &Value) -> String {
    if is_nan_value(value) {
        return "nan".to_string();
    }
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(number) => {
            let raw = number.to_string();
            let is_float = raw.contains('.')
                || raw.contains('e')
                || raw.contains('E')
                || matches!(raw.as_str(), "NaN" | "Infinity" | "-Infinity");
            if is_float {
                format_python_str_float(raw.parse().unwrap_or(f64::NAN))
            } else if raw == "-0" {
                "0".to_string()
            } else {
                raw
            }
        }
        Value::String(text) => py_repr_string(text),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(key, item)| format!("{}: {}", py_repr_string(key), py_repr(item)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn make_number(raw: String) -> Value {
    // serde_json's `arbitrary_precision` Value deserializer recognizes its private number
    // token and stores the string verbatim (`NumberFromString`), which is the only public way
    // to build a Number for non-JSON tokens (`NaN`, `Infinity`, `-Infinity`, huge floats).
    let mut map = std::collections::BTreeMap::new();
    map.insert("$serde_json::private::Number".to_string(), raw);
    Value::deserialize(serde::de::value::MapDeserializer::<
        _,
        serde::de::value::Error,
    >::new(map.into_iter()))
    .expect("raw number token")
}

/// Build a JSON integer value from canonical decimal text (`-?[0-9]+`); arbitrary length.
pub fn integer_value(decimal: &str) -> Value {
    make_number(decimal.to_string())
}

/// Backwards-compatible convenience: valid UTF-8 bytes decoded with CPython's error text.
pub fn decode_utf8_strict(raw: &[u8]) -> Result<String, ModelError> {
    match std::str::from_utf8(raw) {
        Ok(text) => Ok(text.to_string()),
        Err(error) => Err(unicode_decode_error(raw, &error)),
    }
}

/// CPython's UTF-8 decoder error text for common invalid sequences.
pub fn unicode_decode_error(raw: &[u8], error: &std::str::Utf8Error) -> ModelError {
    let valid_up_to = error.valid_up_to();
    let byte = raw.get(valid_up_to).copied().unwrap_or(0);
    match error.error_len() {
        None => {
            let end = raw.len();
            let range = if end - valid_up_to <= 1 {
                format!("byte 0x{byte:02x} in position {valid_up_to}")
            } else {
                format!("bytes in position {valid_up_to}-{}", end - 1)
            };
            ModelError::unicode_decode_error(format!(
                "'utf-8' codec can't decode {range}: unexpected end of data"
            ))
        }
        Some(_) => {
            let lead = byte;
            let reason = if lead < 0x80
                || (0x80..=0xBF).contains(&lead)
                || lead >= 0xF5
                || (0xC0..=0xC1).contains(&lead)
            {
                "invalid start byte"
            } else {
                "invalid continuation byte"
            };
            ModelError::unicode_decode_error(format!(
                "'utf-8' codec can't decode byte 0x{byte:02x} in position {valid_up_to}: {reason}"
            ))
        }
    }
}

/// `json.detect_encoding(bytes)` from CPython's `json` module.
fn detect_encoding(bytes: &[u8]) -> &'static str {
    let starts = |prefix: &[u8]| bytes.starts_with(prefix);
    if starts(&[0x00, 0x00, 0xFE, 0xFF]) || starts(&[0xFF, 0xFE, 0x00, 0x00]) {
        return "utf-32";
    }
    if starts(&[0xFE, 0xFF]) || starts(&[0xFF, 0xFE]) {
        return "utf-16";
    }
    if starts(&[0xEF, 0xBB, 0xBF]) {
        return "utf-8-sig";
    }
    if bytes.len() >= 4 {
        if bytes[0] == 0 {
            return if bytes[1] != 0 {
                "utf-16-be"
            } else {
                "utf-32-be"
            };
        }
        if bytes[1] == 0 {
            return if bytes[2] != 0 || bytes[3] != 0 {
                "utf-16-le"
            } else {
                "utf-32-le"
            };
        }
    } else if bytes.len() == 2 {
        if bytes[0] == 0 {
            return "utf-16-be";
        }
        if bytes[1] == 0 {
            return "utf-16-le";
        }
    }
    "utf-8"
}

fn decode_utf16(raw: &[u8], little_endian: bool) -> Result<String, ModelError> {
    if !raw.len().is_multiple_of(2) {
        return Err(ModelError::unicode_decode_error(
            "'utf-16' codec can't decode bytes in position 0: truncated data".to_string(),
        ));
    }
    let (pairs, _) = raw.as_chunks::<2>();
    let units: Vec<u16> = pairs
        .iter()
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    let mut out = String::new();
    let mut index = 0usize;
    while index < units.len() {
        let unit = units[index];
        if (0xD800..=0xDBFF).contains(&unit) {
            if let Some(next) = units.get(index + 1).copied() {
                if (0xDC00..=0xDFFF).contains(&next) {
                    let code =
                        0x10000 + (((unit as u32) - 0xD800) << 10) + ((next as u32) - 0xDC00);
                    if let Some(ch) = char::from_u32(code) {
                        out.push(ch);
                    }
                    index += 2;
                    continue;
                }
            }
            out.push('\u{FFFD}');
        } else if (0xDC00..=0xDFFF).contains(&unit) {
            out.push('\u{FFFD}');
        } else if let Some(ch) = char::from_u32(unit as u32) {
            out.push(ch);
        }
        index += 1;
    }
    Ok(out)
}

fn decode_utf32(raw: &[u8], little_endian: bool) -> Result<String, ModelError> {
    if !raw.len().is_multiple_of(4) {
        return Err(ModelError::unicode_decode_error(
            "'utf-32' codec can't decode bytes: truncated data".to_string(),
        ));
    }
    let mut out = String::new();
    let (chunks, _) = raw.as_chunks::<4>();
    for chunk in chunks {
        let value = if little_endian {
            u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
        } else {
            u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
        };
        match char::from_u32(value) {
            Some(ch) => out.push(ch),
            None => out.push('\u{FFFD}'),
        }
    }
    Ok(out)
}

/// Decode JSON response bytes exactly like `json.loads(bytes)`: BOM detection and UTF-16/32
/// heuristics; invalid bytes raise `UnicodeDecodeError` (a `ValueError` subclass).
fn decode_json_bytes(bytes: &[u8]) -> Result<String, ModelError> {
    let encoding = detect_encoding(bytes);
    match encoding {
        "utf-8" => decode_utf8_strict(bytes),
        "utf-8-sig" => decode_utf8_strict(&bytes[3..]),
        "utf-16" => {
            if bytes.starts_with(&[0xFF, 0xFE]) {
                decode_utf16(&bytes[2..], true)
            } else if bytes.starts_with(&[0xFE, 0xFF]) {
                decode_utf16(&bytes[2..], false)
            } else {
                decode_utf16(bytes, true)
            }
        }
        "utf-16-le" => decode_utf16(bytes, true),
        "utf-16-be" => decode_utf16(bytes, false),
        "utf-32" => {
            if bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
                decode_utf32(&bytes[4..], true)
            } else if bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
                decode_utf32(&bytes[4..], false)
            } else {
                decode_utf32(bytes, true)
            }
        }
        "utf-32-le" => decode_utf32(bytes, true),
        "utf-32-be" => decode_utf32(bytes, false),
        _ => decode_utf8_strict(bytes),
    }
}

const MAX_JSON_DEPTH: usize = 2997;

struct Parser {
    chars: Vec<char>,
    index: usize,
    depth: usize,
}

impl Parser {
    fn new(text: &str) -> Self {
        Self {
            chars: text.chars().collect(),
            index: 0,
            depth: 0,
        }
    }

    fn error(&self, pos: usize, message: &str) -> ModelError {
        let mut line = 1usize;
        let mut line_start = 0usize;
        for (index, ch) in self
            .chars
            .iter()
            .enumerate()
            .take(pos.min(self.chars.len()))
        {
            if *ch == '\n' {
                line += 1;
                line_start = index + 1;
            }
        }
        let column = pos.saturating_sub(line_start) + 1;
        ModelError::json_decode_error(format!(
            "{message}: line {line} column {column} (char {pos})"
        ))
    }

    fn skip_ws(&mut self) {
        while self.index < self.chars.len()
            && matches!(self.chars[self.index], ' ' | '\t' | '\n' | '\r')
        {
            self.index += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.index).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(offset, ch)| self.chars.get(self.index + offset) == Some(&ch))
    }

    fn literal(&mut self, text: &str, value: Value) -> Result<Value, ModelError> {
        if self.starts_with(text) {
            self.index += text.chars().count();
            Ok(value)
        } else {
            Err(self.error(self.index, "Expecting value"))
        }
    }

    fn parse_value(&mut self) -> Result<Value, ModelError> {
        let start = self.index;
        let Some(ch) = self.peek() else {
            return Err(self.error(start, "Expecting value"));
        };
        match ch {
            '"' => {
                let text = self.parse_string()?;
                Ok(Value::String(text))
            }
            '{' => self.parse_object(),
            '[' => self.parse_array(),
            'n' => self.literal("null", Value::Null),
            't' => self.literal("true", Value::Bool(true)),
            'f' => self.literal("false", Value::Bool(false)),
            'N' => self.literal("NaN", nan_value()),
            'I' => self.literal("Infinity", make_number("1e400".to_string())),
            '-' => {
                if self.starts_with("-Infinity") {
                    self.index += 9;
                    Ok(make_number("-1e400".to_string()))
                } else {
                    self.parse_number()
                }
            }
            '0'..='9' => self.parse_number(),
            _ => Err(self.error(start, "Expecting value")),
        }
    }

    fn parse_number(&mut self) -> Result<Value, ModelError> {
        let start = self.index;
        let mut index = start;
        if self.chars.get(index) == Some(&'-') {
            index += 1;
        }
        match self.chars.get(index).copied() {
            Some('0') => index += 1,
            Some('1'..='9') => {
                index += 1;
                while self.chars.get(index).is_some_and(|ch| ch.is_ascii_digit()) {
                    index += 1;
                }
            }
            _ => return Err(self.error(start, "Expecting value")),
        }
        let mut is_float = false;
        if self.chars.get(index) == Some(&'.')
            && self
                .chars
                .get(index + 1)
                .is_some_and(|ch| ch.is_ascii_digit())
        {
            is_float = true;
            index += 1;
            while self.chars.get(index).is_some_and(|ch| ch.is_ascii_digit()) {
                index += 1;
            }
        }
        if matches!(self.chars.get(index), Some('e' | 'E')) {
            let mut exponent_index = index + 1;
            if matches!(self.chars.get(exponent_index), Some('+' | '-')) {
                exponent_index += 1;
            }
            if self
                .chars
                .get(exponent_index)
                .is_some_and(|ch| ch.is_ascii_digit())
            {
                is_float = true;
                exponent_index += 1;
                while self
                    .chars
                    .get(exponent_index)
                    .is_some_and(|ch| ch.is_ascii_digit())
                {
                    exponent_index += 1;
                }
                index = exponent_index;
            }
        }
        let raw: String = self.chars[start..index].iter().collect();
        self.index = index;
        if is_float {
            // Store raw; dumps normalizes through CPython float repr and allow_nan rules.
            Ok(make_number(raw))
        } else if raw == "-0" {
            Ok(make_number("0".to_string()))
        } else {
            Ok(make_number(raw))
        }
    }

    fn parse_string(&mut self) -> Result<String, ModelError> {
        let start = self.index;
        debug_assert_eq!(self.chars.get(start), Some(&'"'));
        self.index += 1;
        let mut out = String::new();
        loop {
            let Some(ch) = self.peek() else {
                return Err(self.error(start, "Unterminated string starting at"));
            };
            match ch {
                '"' => {
                    self.index += 1;
                    return Ok(out);
                }
                '\\' => {
                    let backslash = self.index;
                    self.index += 1;
                    let Some(escape) = self.peek() else {
                        return Err(self.error(start, "Unterminated string starting at"));
                    };
                    match escape {
                        '"' => {
                            out.push('"');
                            self.index += 1;
                        }
                        '\\' => {
                            out.push('\\');
                            self.index += 1;
                        }
                        '/' => {
                            out.push('/');
                            self.index += 1;
                        }
                        'b' => {
                            out.push('\u{0008}');
                            self.index += 1;
                        }
                        'f' => {
                            out.push('\u{000c}');
                            self.index += 1;
                        }
                        'n' => {
                            out.push('\n');
                            self.index += 1;
                        }
                        'r' => {
                            out.push('\r');
                            self.index += 1;
                        }
                        't' => {
                            out.push('\t');
                            self.index += 1;
                        }
                        'u' => {
                            let u_index = self.index;
                            let unit = match self.read_hex4(u_index + 1) {
                                Some(unit) => unit,
                                None => return Err(self.error(u_index, "Invalid \\uXXXX escape")),
                            };
                            self.index = u_index + 5;
                            if (0xD800..=0xDBFF).contains(&unit) {
                                // Try a following low-surrogate escape.
                                if self.chars.get(self.index) == Some(&'\\')
                                    && self.chars.get(self.index + 1) == Some(&'u')
                                {
                                    if let Some(low) = self.read_hex4(self.index + 2) {
                                        if (0xDC00..=0xDFFF).contains(&low) {
                                            let code = 0x10000
                                                + (((unit as u32) - 0xD800) << 10)
                                                + ((low as u32) - 0xDC00);
                                            if let Some(combined) = char::from_u32(code) {
                                                out.push(combined);
                                            }
                                            self.index += 6;
                                            continue;
                                        }
                                    }
                                }
                                // Lone surrogates cannot live in a Rust String; U+FFFD keeps
                                // parsing success and length sane (documented deviation).
                                out.push('\u{FFFD}');
                            } else if (0xDC00..=0xDFFF).contains(&unit) {
                                out.push('\u{FFFD}');
                            } else if let Some(decoded) = char::from_u32(unit as u32) {
                                out.push(decoded);
                            }
                        }
                        _ => {
                            return Err(self.error(backslash, "Invalid \\escape"));
                        }
                    }
                }
                c if (c as u32) < 0x20 => {
                    let pos = self.index;
                    return Err(self.error(pos, "Invalid control character at"));
                }
                c => {
                    out.push(c);
                    self.index += 1;
                }
            }
        }
    }

    fn read_hex4(&self, start: usize) -> Option<u16> {
        let mut value = 0u16;
        for offset in 0..4 {
            let ch = self.chars.get(start + offset)?;
            let digit = ch.to_digit(16)?;
            value = (value << 4) | (digit as u16);
        }
        Some(value)
    }

    fn enter(&mut self, container: &'static str) -> Result<(), ModelError> {
        self.depth += 1;
        if self.depth > MAX_JSON_DEPTH {
            return Err(ModelError::exception(
                "RecursionError",
                format!(
                    "maximum recursion depth exceeded while decoding a JSON {container} from a unicode string"
                ),
            ));
        }
        Ok(())
    }

    fn parse_array(&mut self) -> Result<Value, ModelError> {
        self.enter("array")?;
        self.index += 1; // '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(']') {
            self.index += 1;
            self.depth -= 1;
            return Ok(Value::Array(items));
        }
        loop {
            let value = self.parse_value()?;
            items.push(value);
            self.skip_ws();
            match self.peek() {
                None => return Err(self.error(self.index, "Expecting ',' delimiter")),
                Some(',') => {
                    self.index += 1;
                    self.skip_ws();
                    if self.peek() == Some(']') || self.peek().is_none() {
                        return Err(self.error(self.index, "Expecting value"));
                    }
                }
                Some(']') => {
                    self.index += 1;
                    self.depth -= 1;
                    return Ok(Value::Array(items));
                }
                Some(_) => return Err(self.error(self.index, "Expecting ',' delimiter")),
            }
        }
    }

    fn parse_object(&mut self) -> Result<Value, ModelError> {
        self.enter("object")?;
        self.index += 1; // '{'
        self.skip_ws();
        let mut map = Map::new();
        if self.peek() == Some('}') {
            self.index += 1;
            self.depth -= 1;
            return Ok(Value::Object(map));
        }
        loop {
            if self.peek() != Some('"') {
                return Err(self.error(
                    self.index,
                    "Expecting property name enclosed in double quotes",
                ));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(':') {
                return Err(self.error(self.index, "Expecting ':' delimiter"));
            }
            self.index += 1;
            self.skip_ws();
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.peek() {
                None => return Err(self.error(self.index, "Expecting ',' delimiter")),
                Some(',') => {
                    self.index += 1;
                    self.skip_ws();
                }
                Some('}') => {
                    self.index += 1;
                    self.depth -= 1;
                    return Ok(Value::Object(map));
                }
                Some(_) => return Err(self.error(self.index, "Expecting ',' delimiter")),
            }
        }
    }
}

/// Cheap bracket-depth estimate (strings/comments ignored) used only to decide whether the
/// recursive parser needs a larger stack. CPython accepts up to ~2997 nested containers; a
/// 16 MiB worker stack keeps that recursion safe on Windows' 1 MiB main-thread stack.
fn nesting_hint(text: &str) -> usize {
    let mut depth = 0usize;
    let mut maximum = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for ch in text.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '[' | '{' => {
                depth += 1;
                maximum = maximum.max(depth);
            }
            ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    maximum
}

fn parse_document(text: &str) -> Result<Value, ModelError> {
    if nesting_hint(text) > 256 {
        let owned = text.to_string();
        let handle = std::thread::Builder::new()
            .name("qagent-json-deep".to_string())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || parse_document_inner(&owned))
            .map_err(|_| ModelError::exception("RuntimeError", "unable to start JSON parser"))?;
        return handle.join().unwrap_or_else(|_| {
            Err(ModelError::exception(
                "RuntimeError",
                "JSON parser panicked",
            ))
        });
    }
    parse_document_inner(text)
}

fn parse_document_inner(text: &str) -> Result<Value, ModelError> {
    let mut parser = Parser::new(text);
    parser.skip_ws();
    if parser.index >= parser.chars.len() {
        return Err(parser.error(parser.index, "Expecting value"));
    }
    let value = parser.parse_value()?;
    parser.skip_ws();
    if parser.index < parser.chars.len() {
        return Err(parser.error(parser.index, "Extra data"));
    }
    Ok(value)
}

/// Python `json.loads(str)`: rejects a leading U+FEFF with CPython's BOM error.
pub fn loads(text: &str) -> Result<Value, ModelError> {
    if text.starts_with('\u{feff}') {
        return Err(ModelError::json_decode_error(
            "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)",
        ));
    }
    parse_document(text)
}

/// Python `json.loads(bytes)`: detect UTF-8/16/32 (BOM and heuristics), strip BOM, then decode
/// with CPython's `UnicodeDecodeError`/`JSONDecodeError` texts.
pub fn loads_bytes(bytes: &[u8]) -> Result<Value, ModelError> {
    let text = decode_json_bytes(bytes)?;
    parse_document(&text)
}

/// Decode an HTTP response body as text the way httpx's `Response.text` does: use the
/// `Content-Type` `charset` when it is a known encoding, else UTF-8; replacement on errors.
pub fn decode_response_text(headers: &[(String, String)], body: &[u8]) -> String {
    let content_type = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.as_str())
        .unwrap_or("");
    let charset = content_type
        .split(';')
        .skip(1)
        .find_map(|parameter| {
            let (name, value) = parameter.split_once('=')?;
            if name.trim().eq_ignore_ascii_case("charset") {
                Some(value.trim().trim_matches('"').to_ascii_lowercase())
            } else {
                None
            }
        })
        .filter(|value| !value.is_empty());
    if let Some(label) = charset {
        // httpx falls back to utf-8 when `codecs.lookup` rejects the label; encoding_rs
        // covers the common labels (utf-8, gbk, gb18030, big5, shift_jis, euc-kr, latin-1,
        // windows-1252, utf-16le/be, ...). "utf-16" is accepted as little-endian.
        if label.starts_with("utf-32") {
            let little = !label.ends_with("-be");
            let body = if label == "utf-32"
                && (body.starts_with(&[0xFE, 0xFF]) || body.starts_with(&[0xFF, 0xFE]))
            {
                &body[4..]
            } else {
                body
            };
            return decode_utf32(body, little).unwrap_or_default();
        }
        let encoding = match label.as_str() {
            "utf-16" => Some(encoding_rs::UTF_16LE),
            other => encoding_rs::Encoding::for_label(other.as_bytes()),
        };
        if let Some(encoding) = encoding {
            let (decoded, _, _) = encoding.decode(body);
            return decoded.into_owned();
        }
    }
    let (decoded, _, _) = encoding_rs::UTF_8.decode(body);
    decoded.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn py_err(text: &str) -> String {
        match loads(text) {
            Ok(_) => panic!("expected error for {text:?}"),
            Err(error) => {
                assert_eq!(error.class(), "JSONDecodeError");
                assert!(error.is_value_error());
                error.visible_text()
            }
        }
    }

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
    fn loads_matches_cpython_error_battery() {
        let cases = [
            ("", "Expecting value: line 1 column 1 (char 0)"),
            (" ", "Expecting value: line 1 column 2 (char 1)"),
            ("  ", "Expecting value: line 1 column 3 (char 2)"),
            ("\t\n", "Expecting value: line 2 column 1 (char 2)"),
            ("not json", "Expecting value: line 1 column 1 (char 0)"),
            ("nul", "Expecting value: line 1 column 1 (char 0)"),
            ("tru", "Expecting value: line 1 column 1 (char 0)"),
            ("fals", "Expecting value: line 1 column 1 (char 0)"),
            ("-", "Expecting value: line 1 column 1 (char 0)"),
            ("-x", "Expecting value: line 1 column 1 (char 0)"),
            (
                "{",
                "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
            ),
            (
                "{ ",
                "Expecting property name enclosed in double quotes: line 1 column 3 (char 2)",
            ),
            (
                "{not json}",
                "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
            ),
            ("[", "Expecting value: line 1 column 2 (char 1)"),
            ("}", "Expecting value: line 1 column 1 (char 0)"),
            ("]", "Expecting value: line 1 column 1 (char 0)"),
            (
                "{\"a\"",
                "Expecting ':' delimiter: line 1 column 5 (char 4)",
            ),
            ("{\"a\":", "Expecting value: line 1 column 6 (char 5)"),
            (
                "{\"a\":1",
                "Expecting ',' delimiter: line 1 column 7 (char 6)",
            ),
            (
                "{\"a\":1,",
                "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
            ),
            (
                "{\"a\":1,}",
                "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
            ),
            (
                "{\"a\" 1}",
                "Expecting ':' delimiter: line 1 column 6 (char 5)",
            ),
            (
                "{\"a\": 1 \"b\": 2}",
                "Expecting ',' delimiter: line 1 column 9 (char 8)",
            ),
            ("[1", "Expecting ',' delimiter: line 1 column 3 (char 2)"),
            ("[1,", "Expecting value: line 1 column 4 (char 3)"),
            ("[1,]", "Expecting value: line 1 column 4 (char 3)"),
            ("[1 2]", "Expecting ',' delimiter: line 1 column 4 (char 3)"),
            ("[,1]", "Expecting value: line 1 column 2 (char 1)"),
            ("[1,,2]", "Expecting value: line 1 column 4 (char 3)"),
            ("[1,2", "Expecting ',' delimiter: line 1 column 5 (char 4)"),
            ("[1,2}", "Expecting ',' delimiter: line 1 column 5 (char 4)"),
            (
                "{\"a\": [1, 2}",
                "Expecting ',' delimiter: line 1 column 12 (char 11)",
            ),
            ("{} x", "Extra data: line 1 column 4 (char 3)"),
            ("1 2", "Extra data: line 1 column 3 (char 2)"),
            ("true false", "Extra data: line 1 column 6 (char 5)"),
            ("01", "Extra data: line 1 column 2 (char 1)"),
            ("1.", "Extra data: line 1 column 2 (char 1)"),
            ("1e", "Extra data: line 1 column 2 (char 1)"),
            ("1e+", "Extra data: line 1 column 2 (char 1)"),
            ("1.2.3", "Extra data: line 1 column 4 (char 3)"),
            ("-01", "Extra data: line 1 column 3 (char 2)"),
            (
                "\"abc",
                "Unterminated string starting at: line 1 column 1 (char 0)",
            ),
            (
                "\"a\u{0001}b\"",
                "Invalid control character at: line 1 column 3 (char 2)",
            ),
            (
                "\"a\nb\"",
                "Invalid control character at: line 1 column 3 (char 2)",
            ),
            ("\"\\x\"", "Invalid \\escape: line 1 column 2 (char 1)"),
            (
                "\"\\u12\"",
                "Invalid \\uXXXX escape: line 1 column 3 (char 2)",
            ),
            (
                "\"\\u12g4\"",
                "Invalid \\uXXXX escape: line 1 column 3 (char 2)",
            ),
            (
                "\"\\u\"",
                "Invalid \\uXXXX escape: line 1 column 3 (char 2)",
            ),
            (
                "{\"a\":\"\\x\"}",
                "Invalid \\escape: line 1 column 7 (char 6)",
            ),
            (
                "{\"a\":\"\\u12\"}",
                "Invalid \\uXXXX escape: line 1 column 8 (char 7)",
            ),
            (
                "{\"a\":\"\n\"}",
                "Invalid control character at: line 1 column 7 (char 6)",
            ),
            (
                "\u{feff}{}",
                "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(py_err(text), expected, "input {text:?}");
        }
    }

    #[test]
    fn loads_accepts_nan_infinity_lone_surrogate_duplicates_and_deep_nesting() {
        assert!(is_nan_value(&loads("NaN").unwrap()));
        assert!(matches!(
            loads("[Infinity,-Infinity]").unwrap(),
            Value::Array(_)
        ));
        assert_eq!(canonical(&loads("{\"a\":NaN}").unwrap()), "{\"a\":NaN}");
        let value = loads("{\"a\":1,\"a\":2}").unwrap();
        assert_eq!(value["a"], 2);
        assert_eq!(value.as_object().unwrap().len(), 1);
        let deep = format!("{}{}", "[".repeat(2000), "]".repeat(2000));
        assert!(loads(&deep).is_ok());
        let too_deep = format!("{}{}", "[".repeat(3000), "]".repeat(3000));
        let error = loads(&too_deep).unwrap_err();
        assert_eq!(error.class(), "RecursionError");
        assert!(!error.is_value_error());
        assert_eq!(loads("\"\\uD83D\\uDE00\"").unwrap(), "😀");
        assert_eq!(loads("\"\\uD800\"").unwrap(), "\u{FFFD}");
    }

    #[test]
    fn loads_bytes_handles_boms_utf16_utf32_and_invalid_utf8() {
        let json = r#"{"a":"中"}"#;
        assert_eq!(loads_bytes(json.as_bytes()).unwrap()["a"], "中");
        let mut utf8_bom = vec![0xEF, 0xBB, 0xBF];
        utf8_bom.extend_from_slice(json.as_bytes());
        assert_eq!(loads_bytes(&utf8_bom).unwrap()["a"], "中");
        let units: Vec<u16> = json.encode_utf16().collect();
        let mut le = vec![0xFF, 0xFE];
        for unit in &units {
            le.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(loads_bytes(&le).unwrap()["a"], "中");
        let mut be = vec![0xFE, 0xFF];
        for unit in &units {
            be.extend_from_slice(&unit.to_be_bytes());
        }
        assert_eq!(loads_bytes(&be).unwrap()["a"], "中");
        let mut no_bom_le = Vec::new();
        for unit in &units {
            no_bom_le.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(loads_bytes(&no_bom_le).unwrap()["a"], "中");
        let error = loads_bytes(b"{\"id\":\"\xff\"}").unwrap_err();
        assert_eq!(error.class(), "UnicodeDecodeError");
        assert_eq!(
            error.visible_text(),
            "'utf-8' codec can't decode byte 0xff in position 7: invalid start byte"
        );
    }

    #[test]
    fn allow_nan_false_reports_python_value_error() {
        let value = loads("{\"x\":NaN}").unwrap();
        let error = dumps(&value, &DumpOptions::python_default()).unwrap_err();
        assert_eq!(
            error.visible_text(),
            "Out of range float values are not JSON compliant: nan"
        );
        assert_eq!(canonical(&value), "{\"x\":NaN}");
    }

    #[test]
    fn py_str_and_python_int_helpers() {
        assert_eq!(py_str(&Value::String("k".into())), "k");
        assert_eq!(py_str(&loads("123").unwrap()), "123");
        assert_eq!(py_str(&loads("true").unwrap()), "True");
        assert_eq!(py_str(&loads("[\"k\"]").unwrap()), "['k']");
        assert_eq!(py_str(&loads("{\"a\":1}").unwrap()), "{'a': 1}");
        assert_eq!(parse_python_int(" 1_000 ").as_deref(), Some("1000"));
        assert_eq!(parse_python_int("+007").as_deref(), Some("7"));
        assert_eq!(parse_python_int("-0").as_deref(), Some("0"));
        assert_eq!(
            parse_python_int("99999999999999999999").as_deref(),
            Some("99999999999999999999")
        );
        assert!(parse_python_int("1__0").is_none());
        assert!(parse_python_int("_10").is_none());
    }
}
