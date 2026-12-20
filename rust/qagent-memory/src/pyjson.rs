//! Python-compatible JSON text for `memory.py`.
//!
//! `memory.py` bounds context by *serialized characters*: `_json` is
//! `json.dumps(value, ensure_ascii=False, allow_nan=False)` (default separators `", "` and
//! `": "`, insertion order, raw UTF-8, CPython float repr), `render_memory` and the JSON
//! export use `indent=2`, and `Store` stores working memory as canonical sorted JSON. The
//! budget checks in `prepare_memory`/`compact_input` compare these exact texts, so the
//! serializer has to match CPython, not just produce equivalent JSON.
//!
//! Numbers are read through `serde_json` with `arbitrary_precision`: integer tokens keep
//! their full decimal digits (Python `int`), float tokens are parsed to `f64` and rendered
//! with CPython's `repr(float)` rules.

use std::fmt::Write as _;

use serde_json::Value;

use crate::error::MemoryError;

/// `json.dumps(value, ensure_ascii=False, allow_nan=False)`.
pub fn dumps(value: &Value) -> Result<String, MemoryError> {
    write_with(value, &Style::PYTHON_DEFAULT)
}

/// `json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False)`.
pub fn dumps_compact(value: &Value) -> Result<String, MemoryError> {
    write_with(value, &Style::COMPACT)
}

/// `json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False)`.
pub fn dumps_indent(value: &Value, indent: usize) -> Result<String, MemoryError> {
    write_with(
        value,
        &Style {
            item_sep: ",",
            key_sep: ": ",
            indent: Some(indent),
            newline: "\n",
        },
    )
}

struct Style {
    item_sep: &'static str,
    key_sep: &'static str,
    indent: Option<usize>,
    newline: &'static str,
}

impl Style {
    const PYTHON_DEFAULT: Self = Self {
        item_sep: ", ",
        key_sep: ": ",
        indent: None,
        newline: "\n",
    };
    const COMPACT: Self = Self {
        item_sep: ",",
        key_sep: ":",
        indent: None,
        newline: "\n",
    };
}

fn write_with(value: &Value, style: &Style) -> Result<String, MemoryError> {
    let mut out = String::new();
    write_value(value, style, 0, &mut out)?;
    Ok(out)
}

fn write_indent(out: &mut String, style: &Style, level: usize) {
    if style.indent.is_some() {
        out.push_str(style.newline);
        for _ in 0..level {
            out.push_str("  ");
        }
    }
}

fn write_value(
    value: &Value,
    style: &Style,
    level: usize,
    out: &mut String,
) -> Result<(), MemoryError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => {
            if let Some(text) = crate::pyvalue::int_text(number) {
                out.push_str(&text);
            } else {
                let float = crate::pyvalue::parse_f64(number);
                if !float.is_finite() {
                    let shown = if float.is_nan() {
                        "nan"
                    } else if float.is_sign_negative() {
                        "-inf"
                    } else {
                        "inf"
                    };
                    return Err(MemoryError::value(format!(
                        "Out of range float values are not JSON compliant: {shown}"
                    )));
                }
                out.push_str(&format_python_float(float));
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
                    out.push_str(style.item_sep);
                }
                write_indent(out, style, level + 1);
                write_value(item, style, level + 1, out)?;
            }
            write_indent(out, style, level);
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
                    out.push_str(style.item_sep);
                }
                write_indent(out, style, level + 1);
                write_python_string(key, out);
                out.push_str(style.key_sep);
                write_value(item, style, level + 1, out)?;
            }
            write_indent(out, style, level);
            out.push('}');
        }
    }
    Ok(())
}

/// `json.dumps(..., ensure_ascii=False)` string escaping: raw non-ASCII, `\u00xx` for C0
/// controls other than the short escapes; `/` and U+007F are left as-is.
pub fn write_python_string(text: &str, out: &mut String) {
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

/// CPython `repr(float)` / `json.dumps(..., allow_nan=False)` float text for finite values.
///
/// Rust's `{:e}` gives the same shortest round-trip digit string as CPython; only the
/// layout differs: CPython uses scientific notation when the decimal point position
/// `decpt <= -4` or `decpt > 16`, writes the exponent as `e+NN` / `e-NN` (at least two
/// digits), and always writes a decimal point in fixed notation (`1.0`).
pub fn format_python_float(value: f64) -> String {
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
    // INFALLIBLE: `{:e}` always writes `<mantissa>e<exponent>`.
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compact_default_matches_python_json_dumps() {
        let value = json!({
            "z": 1,
            "a": [2.0, -0.0, 1e16],
            "s": "a\"\\\u{8}\u{c}\n\r\t\u{0}\u{1f}\u{7f}\u{2028}中文😀/",
            "e": [],
            "o": {"k": true, "n": null}
        });
        let expected = concat!(
            r#"{"z": 1, "a": [2.0, -0.0, 1e+16], "s": "a\"\\\b\f\n\r\t\u0000\u001f"#,
            "\u{7f}\u{2028}中文😀/\", \"e\": [], \"o\": {\"k\": true, \"n\": null}}"
        );
        assert_eq!(dumps(&value).unwrap(), expected);
    }

    #[test]
    fn indent_two_matches_python_json_dumps() {
        let value = json!({"a": [], "b": {}, "c": [{"x": 1}, []]});
        assert_eq!(
            dumps_indent(&value, 2).unwrap(),
            "{\n  \"a\": [],\n  \"b\": {},\n  \"c\": [\n    {\n      \"x\": 1\n    },\n    []\n  ]\n}"
        );
    }

    #[test]
    fn compact_harness_style_matches_python_separators() {
        let value = json!({"name": "x", "ok": true, "value": {"a": [1, "é"]}});
        assert_eq!(
            dumps_compact(&value).unwrap(),
            r#"{"name":"x","ok":true,"value":{"a":[1,"é"]}}"#
        );
    }

    #[test]
    fn arbitrary_precision_integers_keep_digits_and_float_tokens_repr() {
        let value: Value = serde_json::from_str(
            r#"{"big": 1000000000000000000000000000000, "f": 1e16, "negzero": -0, "one": 1E0}"#,
        )
        .unwrap();
        assert_eq!(
            dumps(&value).unwrap(),
            r#"{"big": 1000000000000000000000000000000, "f": 1e+16, "negzero": 0, "one": 1.0}"#
        );
    }

    #[test]
    fn non_finite_raw_float_is_rejected_like_allow_nan_false() {
        let value: Value = serde_json::from_str(r#"{"x": 1e999}"#).unwrap();
        let error = dumps(&value).unwrap_err();
        assert_eq!(error.class_name(), "ValueError");
        assert_eq!(
            error.message(),
            "Out of range float values are not JSON compliant: inf"
        );
    }

    #[test]
    fn floats_match_cpython_repr() {
        let cases = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (-1.0, "-1.0"),
            (0.1, "0.1"),
            (0.30000000000000004, "0.30000000000000004"),
            (1e-7, "1e-07"),
            (1e-5, "1e-05"),
            (0.0001, "0.0001"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1.5e16, "1.5e+16"),
            (123456789.12345679, "123456789.12345679"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (5e-324, "5e-324"),
        ];
        for (value, expected) in cases {
            assert_eq!(format_python_float(value), expected, "{value}");
        }
    }
}
