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

    /// Python `json.loads`-compatible parse: insertion order preserved (duplicate keys keep
    /// the first position and last value), integer vs float tokens distinguished, and the
    /// bare `NaN` / `Infinity` / `-Infinity` tokens accepted. Strings are parsed literally:
    /// a legitimate `"\u0001__DSH_PY_NAN__\u0001"` stays a string (no in-band sentinels).
    /// Errors use CPython `JSONDecodeError` text (`reason: line L column C (char P)`).
    pub fn parse(text: &str) -> Result<Json, String> {
        parse_python_json(text)
    }

    /// Compact `json.dumps(..., ensure_ascii=False)` text in insertion order.
    pub fn dumps(&self) -> String {
        let mut out = String::new();
        write_value(self, &mut out, WriterMode::Compact);
        out
    }

    /// `json.dumps(..., ensure_ascii=False)` with CPython's *default* separators `, ` / `: `
    /// (used by `agent.clean` before redaction so error columns match the original).
    pub fn dumps_python_default(&self) -> String {
        let mut out = String::new();
        write_value(self, &mut out, WriterMode::Default);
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

/// Hand-written Python-JSON parser: no in-band sentinels, so strings that merely look like a
/// sentinel are preserved verbatim while bare `NaN`/`Infinity`/`-Infinity` tokens become
/// non-finite `Float`s. Errors are rendered with CPython `JSONDecodeError` positions.
struct JsonParser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            pos: 0,
            depth: 0,
        }
    }

    fn error_at(&self, pos: usize, reason: &str) -> String {
        let mut line = 1usize;
        let mut column = 1usize;
        let mut char_pos = 0usize;
        for (offset, ch) in self.text.char_indices() {
            if offset >= pos {
                break;
            }
            char_pos += 1;
            if ch == '\n' {
                line += 1;
                column = 1;
            } else {
                column += 1;
            }
        }
        format!("{reason}: line {line} column {column} (char {char_pos})")
    }

    fn err(&self, reason: &str) -> String {
        self.error_at(self.pos, reason)
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\n' | b'\r')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn rest(&self) -> &'a str {
        &self.text[self.pos..]
    }

    fn parse_value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        let Some(byte) = self.peek() else {
            return Err(self.err("Expecting value"));
        };
        match byte {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => Ok(Json::Str(self.parse_string()?)),
            b't' if self.rest().starts_with("true") => {
                self.pos += 4;
                Ok(Json::Bool(true))
            }
            b'f' if self.rest().starts_with("false") => {
                self.pos += 5;
                Ok(Json::Bool(false))
            }
            b'n' if self.rest().starts_with("null") => {
                self.pos += 4;
                Ok(Json::Null)
            }
            b'N' if self.rest().starts_with("NaN") => {
                self.pos += 3;
                Ok(Json::Float(f64::NAN))
            }
            b'I' if self.rest().starts_with("Infinity") => {
                self.pos += 8;
                Ok(Json::Float(f64::INFINITY))
            }
            b'-' if self.rest().starts_with("-Infinity") => {
                self.pos += 9;
                Ok(Json::Float(f64::NEG_INFINITY))
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(self.err("Expecting value")),
        }
    }

    fn parse_object(&mut self) -> Result<Json, String> {
        self.depth += 1;
        if self.depth > 1500 {
            return Err(self.err("maximum recursion depth exceeded"));
        }
        self.pos += 1; // '{'
        let mut entries: Vec<(String, Json)> = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Json::Object(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("Expecting property name enclosed in double quotes"));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.err("Expecting ':' delimiter"));
            }
            self.pos += 1;
            let value = self.parse_value()?;
            // Python dict semantics: duplicate keys keep the first insertion position and
            // the last value.
            if let Some(existing) = entries.iter_mut().find(|(existing, _)| existing == &key) {
                existing.1 = value;
            } else {
                entries.push((key, value));
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Json::Object(entries));
                }
                _ => return Err(self.err("Expecting ',' delimiter")),
            }
        }
    }

    fn parse_array(&mut self) -> Result<Json, String> {
        self.depth += 1;
        if self.depth > 1500 {
            return Err(self.err("maximum recursion depth exceeded"));
        }
        self.pos += 1; // '['
        let mut items: Vec<Json> = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Json::Array(items));
        }
        loop {
            let value = self.parse_value()?;
            items.push(value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(self.err("Expecting ',' delimiter")),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        let start = self.pos;
        self.pos += 1; // opening quote
        let mut out = String::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err(self.error_at(start, "Unterminated string starting at"));
            };
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    let escape_pos = self.pos;
                    self.pos += 1;
                    let Some(escaped) = self.peek() else {
                        return Err(self.error_at(start, "Unterminated string starting at"));
                    };
                    self.pos += 1;
                    match escaped {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let mut code = self.parse_hex4(escape_pos)?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                // Surrogate pair `\uD83D\uDE00`; lone surrogates become U+FFFD
                                // (Python keeps lone surrogates in str; Rust `String` cannot).
                                if self.rest().starts_with("\\u") {
                                    let low_pos = self.pos;
                                    self.pos += 2;
                                    let low = self.parse_hex4(low_pos)?;
                                    if (0xDC00..=0xDFFF).contains(&low) {
                                        code = 0x1_0000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                    } else {
                                        out.push('\u{FFFD}');
                                        code = low;
                                    }
                                } else {
                                    out.push('\u{FFFD}');
                                    continue;
                                }
                            } else if (0xDC00..=0xDFFF).contains(&code) {
                                out.push('\u{FFFD}');
                                continue;
                            }
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                        }
                        _ => return Err(self.error_at(escape_pos, "Invalid \\escape")),
                    }
                }
                c if c < 0x20 => {
                    return Err(self.error_at(self.pos, "Invalid control character at"));
                }
                _ => {
                    let ch = self.rest().chars().next().unwrap_or('\u{FFFD}');
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn parse_hex4(&mut self, escape_pos: usize) -> Result<u32, String> {
        let mut value = 0u32;
        for _ in 0..4 {
            let Some(byte) = self.peek() else {
                return Err(self.error_at(escape_pos + 1, "Invalid \\uXXXX escape"));
            };
            let digit = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                b'A'..=b'F' => byte - b'A' + 10,
                _ => return Err(self.error_at(escape_pos + 1, "Invalid \\uXXXX escape")),
            };
            value = value * 16 + u32::from(digit);
            self.pos += 1;
        }
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
            // CPython's json scanner reports `Expecting value` at the '-' itself when no
            // digit follows (`-NaN`, `-x`), not at the character after it.
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos = start;
                return Err(self.err("Expecting value"));
            }
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.err("Expecting value")),
        }
        let mut is_float = false;
        // A '.' / exponent is only consumed as part of this number when the required digits
        // follow; otherwise CPython leaves the character for the delimiter check
        // (`{"a":1.}` -> Expecting ',' delimiter at the '.', char 6).
        if self.peek() == Some(b'.') && matches!(self.bytes.get(self.pos + 1), Some(b'0'..=b'9')) {
            is_float = true;
            self.pos += 1;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let exponent_follows = match self.peek() {
            Some(b'e' | b'E') => match self.bytes.get(self.pos + 1) {
                Some(b'0'..=b'9') => true,
                Some(b'+' | b'-') => matches!(self.bytes.get(self.pos + 2), Some(b'0'..=b'9')),
                _ => false,
            },
            _ => false,
        };
        if exponent_follows {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let token = &self.text[start..self.pos];
        if is_float {
            let value: f64 = token.parse().unwrap_or_else(|_| {
                if token.starts_with('-') {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            });
            Ok(Json::Float(value))
        } else {
            let negative = token.starts_with('-');
            let body = token.trim_start_matches('-').trim_start_matches('0');
            let body = if body.is_empty() { "0" } else { body };
            Ok(Json::Int(if negative && body != "0" {
                format!("-{body}")
            } else {
                body.to_string()
            }))
        }
    }
}

fn parse_python_json(text: &str) -> Result<Json, String> {
    if text.starts_with('\u{FEFF}') {
        return Err(
            "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)".to_string(),
        );
    }
    let mut parser = JsonParser::new(text);
    let value = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos < parser.bytes.len() {
        return Err(parser.error_at(parser.pos, "Extra data"));
    }
    Ok(value)
}

enum WriterMode {
    Compact,
    Canonical,
    Default,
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
                    if matches!(mode, WriterMode::Default) {
                        out.push_str(", ");
                    } else {
                        out.push(',');
                    }
                }
                write_value(
                    item,
                    out,
                    match mode {
                        WriterMode::Compact => WriterMode::Compact,
                        WriterMode::Canonical => WriterMode::Canonical,
                        WriterMode::Default => WriterMode::Default,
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
                    if matches!(mode, WriterMode::Default) {
                        out.push_str(", ");
                    } else {
                        out.push(',');
                    }
                }
                write_python_string(key, out);
                if matches!(mode, WriterMode::Default) {
                    out.push_str(": ");
                } else {
                    out.push(':');
                }
                write_value(
                    value,
                    out,
                    match mode {
                        WriterMode::Compact => WriterMode::Compact,
                        WriterMode::Canonical => WriterMode::Canonical,
                        WriterMode::Default => WriterMode::Default,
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
    #[test]
    fn python_nonfinite_tokens_and_sentinel_like_strings_are_distinct() {
        // F1/F2: bare tokens parse as non-finite floats without in-band sentinels; strings that
        // look exactly like the old U+0001 sentinels stay strings.
        let parsed = Json::parse(
            r#"{"nan":NaN,"inf":Infinity,"ninf":-Infinity,"s":"\u0001__DSH_PY_NAN__\u0001","i":"\u0001__DSH_PY_INF__\u0001","ni":"\u0001__DSH_PY_NEGINF__\u0001"}"#,
        )
        .unwrap();
        assert!(matches!(parsed.get("nan"), Some(Json::Float(v)) if v.is_nan()));
        assert_eq!(parsed.get("inf"), Some(&Json::Float(f64::INFINITY)));
        assert_eq!(parsed.get("ninf"), Some(&Json::Float(f64::NEG_INFINITY)));
        assert_eq!(parsed.get_str("s"), Some("\u{1}__DSH_PY_NAN__\u{1}"));
        assert_eq!(parsed.get_str("i"), Some("\u{1}__DSH_PY_INF__\u{1}"));
        assert_eq!(parsed.get_str("ni"), Some("\u{1}__DSH_PY_NEGINF__\u{1}"));
        for token in [
            "{\"x\":NaN}",
            "{\"x\":Infinity}",
            "{\"x\":-Infinity}",
            "[NaN]",
        ] {
            assert!(Json::parse(token).is_ok(), "{token}");
        }
        let duplicated = Json::parse(r#"{"a":1,"b":2,"a":3}"#).unwrap();
        assert_eq!(duplicated.dumps(), r#"{"a":3,"b":2}"#);
        assert_eq!(
            Json::parse("{[]k[]:[]}").unwrap_err(),
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)"
        );
        assert_eq!(
            Json::parse(r#"{"k": "v \[X] z"}"#).unwrap_err(),
            "Invalid \\escape: line 1 column 10 (char 9)"
        );
        assert_eq!(
            Json::parse("{} x").unwrap_err(),
            "Extra data: line 1 column 4 (char 3)"
        );
        assert_eq!(
            Json::parse("").unwrap_err(),
            "Expecting value: line 1 column 1 (char 0)"
        );
        let value = Json::object(vec![
            ("a", Json::int(1)),
            ("b", Json::array(vec![Json::int(1), Json::int(2)])),
        ]);
        assert_eq!(value.dumps_python_default(), r#"{"a": 1, "b": [1, 2]}"#);
        assert_eq!(value.dumps(), r#"{"a":1,"b":[1,2]}"#);
        assert_eq!(
            Json::parse(r#""\u4e2d\u6587\ud83d\ude00""#).unwrap(),
            Json::Str("中文😀".to_string())
        );
        assert!(Json::parse("\"a\nb\"").is_err());
    }
    #[test]
    fn cpython_json_error_positions_bom_u2028_and_lone_surrogates() {
        // N1: the four malformed-input branches now use CPython's exact message/position.
        let cases = [
            (
                r#"{"a":1.}"#,
                "Expecting ',' delimiter: line 1 column 7 (char 6)",
            ),
            (
                r#"{"a":1e}"#,
                "Expecting ',' delimiter: line 1 column 7 (char 6)",
            ),
            (r#"{"a":-NaN}"#, "Expecting value: line 1 column 6 (char 5)"),
            (
                r#"{"a":"\u12"}"#,
                "Invalid \\uXXXX escape: line 1 column 8 (char 7)",
            ),
            (
                "\u{FEFF}{\"a\":1}",
                "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(Json::parse(text).unwrap_err(), expected, "{text:?}");
        }
        // U+2028/U+2029 are written raw (like CPython `ensure_ascii=False`); no escaping.
        let page = Json::object(vec![("k", Json::str("a\u{2028}b\u{2029}c"))]);
        assert_eq!(page.dumps(), "{\"k\":\"a\u{2028}b\u{2029}c\"}");
        assert_eq!(
            page.dumps_python_default(),
            "{\"k\": \"a\u{2028}b\u{2029}c\"}"
        );
        assert_eq!(Json::parse(&page.dumps()).unwrap(), page);
        // Known difference (REVIEW-3 N1): Python keeps lone surrogates in `str` and fails
        // later at UTF-8 encode; Rust `String` cannot hold them, so they become U+FFFD.
        assert_eq!(
            Json::parse(r#"{"a":"\uD800"}"#).unwrap().get_str("a"),
            Some("\u{FFFD}")
        );
        assert_eq!(
            Json::parse(r#"{"a":"\uDC00"}"#).unwrap().get_str("a"),
            Some("\u{FFFD}")
        );
        assert_eq!(
            Json::parse(r#"{"a":"\ud83d\u0041"}"#).unwrap().get_str("a"),
            Some("\u{FFFD}A")
        );
        // Valid surrogate pairs still decode normally.
        assert_eq!(
            Json::parse(r#"{"a":"\ud83d\ude00"}"#).unwrap().get_str("a"),
            Some("😀")
        );
    }
}
