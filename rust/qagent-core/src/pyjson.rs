//! Python-compatible JSON text for the differential harness and later CLI output.
//!
//! The original's structured outputs reach callers through `json.dumps(...,
//! ensure_ascii=False, allow_nan=True)` (dict insertion order, compact separators, raw
//! UTF-8, CPython's shortest float repr, `NaN`/`Infinity`/`-Infinity` tokens). `serde_json`
//! cannot hold non-finite floats and its float layout differs from CPython (`1e+16` vs
//! `1e16`), so outputs are built as [`PyJson`] and written by [`PyJson::dumps`]. Inputs
//! (fixtures) still go through `serde_json`.
//!
//! The float/string writers follow the same CPython rules as `rust/store/src/pyjson.rs`
//! (`repr(float)` shortest round-trip; scientific notation when the decimal point position
//! `decpt <= -4` or `decpt > 16`; exponents at least two digits; `1.0` keeps its `.0`).

use std::fmt::Write as _;

/// A JSON value with insertion-ordered objects and Python float text.
#[derive(Debug, Clone, PartialEq)]
pub enum PyJson {
    Null,
    Bool(bool),
    /// Python `int` (arbitrary precision is not needed by the outputs; `i128` holds every
    /// count/rank this crate emits).
    Int(i128),
    /// Python `float`; non-finite values are written as `NaN`/`Infinity`/`-Infinity`.
    Float(f64),
    Str(String),
    Array(Vec<PyJson>),
    /// Object entries in insertion order (duplicate keys are not produced by this crate).
    Object(Vec<(String, PyJson)>),
}

impl PyJson {
    /// Compact, `ensure_ascii=False`, `allow_nan=True` text.
    pub fn dumps(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(true) => out.push_str("true"),
            Self::Bool(false) => out.push_str("false"),
            Self::Int(value) => {
                let _ = write!(out, "{value}");
            }
            Self::Float(value) => out.push_str(&format_python_float(*value)),
            Self::Str(text) => write_python_string(text, out),
            Self::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Self::Object(entries) => {
                out.push('{');
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    write_python_string(key, out);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }
}

/// `json.dumps(..., ensure_ascii=False)` string escaping: raw non-ASCII, `\u00xx` for C0
/// controls other than the short escapes; `/` and U+007F are left as-is.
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

/// CPython `repr(float)` / `json.dumps(..., allow_nan=True)` float text.
///
/// Non-finite values become the bare tokens Python emits (`NaN`, `Infinity`, `-Infinity`).
/// Rust's `{:e}` gives the same shortest round-trip digit string as CPython; only the
/// layout differs: CPython uses scientific notation when the decimal point position
/// `decpt <= -4` or `decpt > 16`, writes the exponent as `e+NN` / `e-NN` (at least two
/// digits), and always writes a decimal point in fixed notation (`1.0`).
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
    // `serde_json`'s float formatter (zmij) produces the same shortest round-trip digits
    // as CPython's `repr(float)`, including the round-half-even tie between two equally
    // short decimal candidates (Rust's `{:e}` breaks some ties the other way, e.g.
    // `971153242725972.25` -> "971153242725972.3" instead of CPython's ".2"). Only the
    // notation layout differs and is re-rendered below with CPython's rules.
    let shortest = serde_json::to_string(&value).unwrap_or_else(|_| format!("{value:e}"));
    let (negative, body) = match shortest.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, shortest.as_str()),
    };
    let (mantissa, exponent_text) = match body.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (body, None),
    };
    let (int_part, frac_part) = match mantissa.split_once('.') {
        Some((int_part, frac_part)) => (int_part, frac_part),
        None => (mantissa, ""),
    };
    let raw_digits: String = format!("{int_part}{frac_part}");
    let leading_zeros = raw_digits.bytes().take_while(|byte| *byte == b'0').count();
    let stripped = &raw_digits[leading_zeros..];
    let digits: String = if stripped.is_empty() {
        "0".to_string()
    } else {
        stripped.to_string()
    };
    let exponent: i32 = exponent_text
        .and_then(|text| text.parse::<i32>().ok())
        .unwrap_or(0);
    // Value = 0.<digits> * 10^decpt (the layout convention below).
    let decpt = int_part.len() as i32 - leading_zeros as i32 + exponent;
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
        let exponent = decpt - 1;
        let sign = if exponent >= 0 { '+' } else { '-' };
        let _ = write!(out, "e{sign}{:02}", exponent.unsigned_abs());
    } else if decpt <= 0 {
        out.push_str("0.");
        for _ in 0..(-decpt) {
            out.push('0');
        }
        out.push_str(&digits);
    } else {
        let point = decpt as usize;
        if point >= digits.len() {
            out.push_str(&digits);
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

    #[test]
    fn floats_match_cpython_repr() {
        let cases = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (-1.0, "-1.0"),
            (0.5, "0.5"),
            (0.1, "0.1"),
            (0.495, "0.495"),
            (0.99, "0.99"),
            (0.3, "0.3"),
            (0.33, "0.33"),
            (0.30000000000000004, "0.30000000000000004"),
            (1e-7, "1e-07"),
            (1e-5, "1e-05"),
            (1e-6, "1e-06"),
            (0.0001, "0.0001"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1e17, "1e+17"),
            (1.5e16, "1.5e+16"),
            (123456789.12345679, "123456789.12345679"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (5e-324, "5e-324"),
            (2.2250738585072014e-308, "2.2250738585072014e-308"),
            (0.009899999999999999, "0.009899999999999999"),
            (0.99 / 10f64.powi(20), "9.9e-21"),
            (0.99 / 1e308, "9.9e-309"),
            (0.99 / 9.223372036854776e18, "1.0733601507606494e-19"),
            (0.99 / 1.8446744073709552e19, "5.366800753803247e-20"),
            (0.14142857142857143, "0.14142857142857143"),
            // CPython round-half-even tie between two equally short candidates: Rust's
            // `{:e}` picks ".3" for this f64, CPython's repr picks the even ".2".
            (971153242725972.25, "971153242725972.2"),
            (971153242725972.3, "971153242725972.2"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
        ];
        for (value, expected) in cases {
            assert_eq!(format_python_float(value), expected, "{value}");
        }
    }

    #[test]
    fn dumps_matches_python_json_dumps() {
        let value = PyJson::Object(vec![
            ("z".to_string(), PyJson::Int(1)),
            (
                "a".to_string(),
                PyJson::Array(vec![PyJson::Float(2.0), PyJson::Float(f64::NAN)]),
            ),
            (
                "s".to_string(),
                PyJson::Str("a\"\\\u{8}\u{c}\n\r\t\u{0}\u{1f}\u{7f}\u{2028}中文😀/".to_string()),
            ),
        ]);
        let expected = concat!(
            r#"{"z":1,"a":[2.0,NaN],"s":"a\"\\\b\f\n\r\t\u0000\u001f"#,
            "\u{7f}\u{2028}中文😀/\"}"
        );
        assert_eq!(value.dumps(), expected);
    }

    #[test]
    fn dumps_preserves_insertion_order_and_float_tokens() {
        let value = PyJson::Object(vec![
            (
                "weights".to_string(),
                PyJson::Object(vec![
                    ("b".to_string(), PyJson::Float(0.0)),
                    ("a".to_string(), PyJson::Float(0.99)),
                ]),
            ),
            (
                "ranks".to_string(),
                PyJson::Array(vec![PyJson::Object(vec![
                    ("symbol".to_string(), PyJson::Str("a".to_string())),
                    ("rank".to_string(), PyJson::Int(1)),
                    ("score".to_string(), PyJson::Float(-0.0)),
                    ("eligible".to_string(), PyJson::Bool(false)),
                    ("target_weight".to_string(), PyJson::Float(0.0)),
                ])]),
            ),
        ]);
        assert_eq!(
            value.dumps(),
            r#"{"weights":{"b":0.0,"a":0.99},"ranks":[{"symbol":"a","rank":1,"score":-0.0,"eligible":false,"target_weight":0.0}]}"#
        );
    }
}
