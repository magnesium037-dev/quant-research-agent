//! Python value rules `memory.py` relies on: truthiness, `str()`, `repr()`, integer text,
//! equality, `str.strip()` whitespace, and the small numeric helper `compacted_turns + len`.
//!
//! Numbers are decoded with serde_json's `arbitrary_precision`: an integer token keeps its
//! full decimal digits (Python `int`, unbounded), a token with `.`/`e`/`E` is a Python
//! `float` and uses CPython `repr(float)` text.

use std::cmp::Ordering;
use std::fmt::Write as _;

use serde_json::{Number, Value};

use crate::error::MemoryError;
use crate::pyjson::format_python_float;

/// Python's `type(value).__name__` for JSON values.
pub fn py_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(number) => {
            if int_text(number).is_some() {
                "int"
            } else {
                "float"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Raw decimal text of an integer JSON token, or `None` for a float token.
///
/// `-0` is an integer zero in Python (`json.loads("-0") == 0`), so it canonicalizes to
/// `"0"`; every other JSON integer token is already canonical.
pub fn int_text(number: &Number) -> Option<String> {
    let raw = number.to_string();
    if raw.bytes().any(|byte| matches!(byte, b'.' | b'e' | b'E')) {
        return None;
    }
    if raw == "-0" {
        Some("0".to_string())
    } else {
        Some(raw)
    }
}

/// Parse a JSON number token as a Python float (correctly rounded, may be non-finite).
pub fn parse_f64(number: &Number) -> f64 {
    number.to_string().parse::<f64>().unwrap_or(f64::NAN)
}

/// Python `str(number)` (same as `repr(number)` for int/float).
pub fn py_number_str(number: &Number) -> String {
    if let Some(text) = int_text(number) {
        return text;
    }
    let float = parse_f64(number);
    if float.is_nan() {
        "nan".to_string()
    } else if float.is_infinite() {
        if float.is_sign_negative() {
            "-inf".to_string()
        } else {
            "inf".to_string()
        }
    } else {
        format_python_float(float)
    }
}

/// Python truthiness (`bool(value)`).
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => match int_text(number) {
            Some(text) => text != "0",
            None => {
                let float = parse_f64(number);
                float != 0.0
            }
        },
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Python `str(value)` for a JSON value.
pub fn py_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(number) => py_number_str(number),
        Value::String(text) => text.clone(),
        Value::Array(_) | Value::Object(_) => py_repr(value),
    }
}

/// Python `repr(value)` for JSON-derived values.
pub fn py_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(number) => py_number_str(number),
        Value::String(text) => py_repr_str(text),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(key, item)| format!("{}: {}", py_repr_str(key), py_repr(item)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// Python `repr(str)`: single quotes unless the string contains `'` and no `"`; escapes
/// backslash, the chosen quote, short controls, and non-printable characters.
pub fn py_repr_str(text: &str) -> String {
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
                out.push(quote);
            }
            c if is_py_printable(c) => out.push(c),
            c => {
                let code = c as u32;
                if code < 0x100 {
                    let _ = write!(out, "\\x{code:02x}");
                } else if code < 0x10000 {
                    let _ = write!(out, "\\u{code:04x}");
                } else {
                    let _ = write!(out, "\\U{code:08x}");
                }
            }
        }
    }
    out.push(quote);
    out
}

/// Python `str.isprintable()` approximation: space is printable; control, separator
/// whitespace and other non-printable code points are escaped in `repr`.
fn is_py_printable(ch: char) -> bool {
    ch == ' ' || (!ch.is_control() && !ch.is_whitespace())
}

/// Python `str.strip()` whitespace: Unicode White_Space plus the information separators
/// U+001C..=U+001F, which `str.isspace()` also strips.
pub fn is_py_space(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{001c}'..='\u{001f}')
}

/// `not text.strip()`.
pub fn is_stripped_empty(text: &str) -> bool {
    text.trim_matches(is_py_space).is_empty()
}

/// Python `value == 1`, used by `_snapshot` for `schema_version != 1`.
///
/// `True == 1` and `1.0 == 1` are true in Python; `"1"` and `None` are not.
pub fn equals_one(value: &Value) -> bool {
    match value {
        Value::Bool(flag) => *flag,
        Value::Number(number) => match int_text(number) {
            Some(text) => text == "1",
            None => parse_f64(number) == 1.0,
        },
        _ => false,
    }
}

/// `type(value) is int and value >= 0`, using the canonical integer text.
pub fn nonnegative_int_text(value: &Value) -> Option<String> {
    let Value::Number(number) = value else {
        return None;
    };
    let text = int_text(number)?;
    if text.starts_with('-') {
        None
    } else {
        Some(text)
    }
}

/// True if Python could use the value as a set element (`list`/`dict` are unhashable).
pub fn is_hashable(value: &Value) -> bool {
    !matches!(value, Value::Array(_) | Value::Object(_))
}

fn numeric_eq(left: &Number, right: &Number) -> bool {
    match (int_text(left), int_text(right)) {
        (Some(a), Some(b)) => a == b,
        (Some(text), None) | (None, Some(text)) => {
            let float = if int_text(left).is_some() {
                parse_f64(right)
            } else {
                parse_f64(left)
            };
            if !float.is_finite() || float.fract() != 0.0 {
                return false;
            }
            if float < i128::MIN as f64 || float > i128::MAX as f64 {
                return false;
            }
            let integer = float as i128;
            integer.to_string() == text
        }
        (None, None) => parse_f64(left) == parse_f64(right),
    }
}

/// Python `==` for JSON-derived values (dict order ignored, int/float/bool numeric equality).
pub fn py_eq(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Bool(flag), Value::Number(number)) | (Value::Number(number), Value::Bool(flag)) => {
            let bool_num = if *flag { 1.0 } else { 0.0 };
            numeric_eq(
                &Number::from_f64(bool_num).unwrap_or_else(|| Number::from(0)),
                number,
            )
        }
        (Value::Number(a), Value::Number(b)) => numeric_eq(a, b),
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| py_eq(x, y))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| b.get(key).is_some_and(|other| py_eq(value, other)))
        }
        _ => false,
    }
}

/// Python `set.add`/`in` hashability error text for the two unhashable JSON types.
pub fn unhashable_error(value: &Value) -> MemoryError {
    MemoryError::new(
        "TypeError",
        format!("unhashable type: '{}'", py_type_name(value)),
    )
}

fn compare_decimal(left: &str, right: &str) -> Ordering {
    let left = left.trim_start_matches('0');
    let right = right.trim_start_matches('0');
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

fn add_decimal(left: &str, right: &str) -> String {
    let left: Vec<u8> = left.bytes().rev().collect();
    let right: Vec<u8> = right.bytes().rev().collect();
    let mut out = Vec::with_capacity(left.len().max(right.len()) + 1);
    let mut carry = 0u8;
    for index in 0..left.len().max(right.len()) {
        let a = left.get(index).map_or(0, |digit| digit - b'0');
        let b = right.get(index).map_or(0, |digit| digit - b'0');
        let sum = a + b + carry;
        out.push(b'0' + sum % 10);
        carry = sum / 10;
    }
    if carry > 0 {
        out.push(b'0' + carry);
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_else(|_| "0".to_string())
}

fn trim_decimal(text: &str) -> &str {
    let trimmed = text.trim_start_matches('0');
    if trimmed.is_empty() {
        "0"
    } else {
        trimmed
    }
}

fn sub_decimal(left: &str, right: &str) -> String {
    // PRE: left >= right, both nonnegative digit strings.
    let left: Vec<u8> = left.bytes().rev().collect();
    let right: Vec<u8> = right.bytes().rev().collect();
    let mut out = Vec::with_capacity(left.len());
    let mut borrow = 0i16;
    for (index, digit) in left.iter().enumerate() {
        let a = i16::from(*digit - b'0');
        let b = right.get(index).map_or(0, |digit| i16::from(digit - b'0'));
        let mut digit = a - b - borrow;
        if digit < 0 {
            digit += 10;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out.push(b'0' + digit as u8);
    }
    while out.len() > 1 && out.last() == Some(&b'0') {
        out.pop();
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_else(|_| "0".to_string())
}

/// Add a nonnegative `delta` to a canonical signed integer decimal string.
pub fn add_signed_decimal(text: &str, delta: usize) -> String {
    let delta_text = delta.to_string();
    if let Some(magnitude) = text.strip_prefix('-') {
        match compare_decimal(magnitude, &delta_text) {
            Ordering::Greater | Ordering::Equal => {
                let difference = sub_decimal(trim_decimal(magnitude), &delta_text);
                if difference == "0" {
                    "0".to_string()
                } else {
                    format!("-{difference}")
                }
            }
            Ordering::Less => sub_decimal(&delta_text, trim_decimal(magnitude)),
        }
    } else {
        add_decimal(trim_decimal(text), &delta_text)
    }
}

/// A Python `int` value from canonical decimal text.
pub fn int_value_from_text(text: &str) -> Value {
    serde_json::from_str::<Value>(text).unwrap_or(Value::Null)
}

/// A Python `int` value from a nonnegative `usize` count.
pub fn int_value(count: usize) -> Value {
    Value::Number(Number::from(count as u64))
}

/// `existing + len(overflow)` in `apply_summary`, following Python's int/bool/float
/// addition and raising `TypeError` for other types.
pub fn py_add_len(existing: &Value, delta: usize) -> Result<Value, MemoryError> {
    match existing {
        Value::Bool(flag) => Ok(int_value(usize::from(*flag) + delta)),
        Value::Number(number) => match int_text(number) {
            Some(text) => Ok(int_value_from_text(&add_signed_decimal(&text, delta))),
            None => {
                let sum = parse_f64(number) + delta as f64;
                Number::from_f64(sum)
                    .map(Value::Number)
                    .ok_or_else(|| MemoryError::new("OverflowError", "float overflow"))
            }
        },
        other => Err(MemoryError::new(
            "TypeError",
            format!(
                "unsupported operand type(s) for +: '{}' and 'int'",
                py_type_name(other)
            ),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn str_matches_python_probe() {
        assert_eq!(py_str(&json!("text")), "text");
        assert_eq!(py_str(&json!(5)), "5");
        assert_eq!(py_str(&json!(null)), "None");
        assert_eq!(py_str(&json!(true)), "True");
        assert_eq!(py_str(&json!(1.0)), "1.0");
        assert_eq!(py_str(&json!(1e16)), "1e+16");
        let big: Value = serde_json::from_str("1000000000000000000000000000000").unwrap();
        assert_eq!(py_str(&big), "1000000000000000000000000000000");
        assert_eq!(
            py_str(&json!([1, "a'b", "c\"", []])),
            r#"[1, "a'b", 'c"', []]"#
        );
        assert_eq!(
            py_repr(&json!({"a": 1, "b": [null, true]})),
            "{'a': 1, 'b': [None, True]}"
        );
    }

    #[test]
    fn numeric_helpers_follow_python() {
        assert!(equals_one(&json!(1)));
        assert!(equals_one(&json!(1.0)));
        assert!(equals_one(&json!(true)));
        assert!(!equals_one(&json!("1")));
        assert!(!equals_one(&json!(null)));
        assert_eq!(nonnegative_int_text(&json!(0)).as_deref(), Some("0"));
        assert_eq!(nonnegative_int_text(&json!(7)).as_deref(), Some("7"));
        assert!(nonnegative_int_text(&json!(1.0)).is_none());
        assert!(nonnegative_int_text(&json!(true)).is_none());
        assert!(nonnegative_int_text(&json!(-1)).is_none());
        let big: Value = serde_json::from_str("1000000000000000000000000000000").unwrap();
        assert_eq!(
            nonnegative_int_text(&big).as_deref(),
            Some("1000000000000000000000000000000")
        );
    }

    #[test]
    fn py_add_len_handles_int_bool_float_and_type_error() {
        assert_eq!(py_add_len(&json!(2), 3).unwrap(), json!(5));
        assert_eq!(py_add_len(&json!(true), 3).unwrap(), json!(4));
        assert_eq!(py_add_len(&json!(false), 0).unwrap(), json!(0));
        assert_eq!(py_add_len(&json!(-2), 5).unwrap(), json!(3));
        assert_eq!(py_add_len(&json!(-2), 10).unwrap(), json!(8));
        assert_eq!(py_add_len(&json!(1.5), 2).unwrap(), json!(3.5));
        let big: Value = serde_json::from_str("1000000000000000000000000000000").unwrap();
        assert_eq!(
            py_add_len(&big, 2).unwrap().to_string(),
            "1000000000000000000000000000002"
        );
        let error = py_add_len(&json!("x"), 2).unwrap_err();
        assert_eq!(error.class_name(), "TypeError");
        assert_eq!(
            error.message(),
            "unsupported operand type(s) for +: 'str' and 'int'"
        );
    }

    #[test]
    fn equality_matches_python_for_mixed_numbers() {
        assert!(py_eq(&json!(1), &json!(1.0)));
        assert!(py_eq(&json!(true), &json!(1)));
        assert!(py_eq(&json!(false), &json!(0.0)));
        assert!(!py_eq(&json!("1"), &json!(1)));
        assert!(py_eq(&json!({"a": [1, 2]}), &json!({"a": [1.0, 2]})));
        assert!(!py_eq(&json!([1]), &json!([1, 2])));
    }

    #[test]
    fn whitespace_strip_includes_information_separators() {
        assert!(is_stripped_empty(" \t\n"));
        assert!(is_stripped_empty("\u{001c}\u{001f}"));
        assert!(!is_stripped_empty("a\u{001c}"));
        assert!(!is_stripped_empty("x"));
    }
}
