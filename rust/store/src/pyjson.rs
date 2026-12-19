//! Python-compatible JSON text.
//!
//! The original's `_json` is
//! `json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False)`:
//! objects sorted by Unicode code point at every level, compact separators, raw UTF-8
//! (only ASCII control characters and `"`/`\` escaped), and CPython's shortest float repr
//! (`1.0`, `1e-07`, `1e+16`, `-0.0`). `display` keeps insertion order instead, for the
//! JSON driver's output (the original returns dicts in insertion order).

use crate::error::StoreError;
use serde_json::Value;

/// Canonical text, byte-identical to Python's `_json(value)` for values `Value` can hold.
pub fn canonical(value: &Value) -> Result<String, StoreError> {
    let mut out = String::new();
    write_value(value, true, &mut out)?;
    Ok(out)
}

/// In insertion order (or sorted), compact separators, Python float/string text.
pub fn display(value: &Value, sort_keys: bool) -> Result<String, StoreError> {
    let mut out = String::new();
    write_value(value, sort_keys, &mut out)?;
    Ok(out)
}

fn write_value(value: &Value, sort_keys: bool, out: &mut String) -> Result<(), StoreError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                out.push_str(&int.to_string());
            } else if let Some(uint) = number.as_u64() {
                out.push_str(&uint.to_string());
            } else if let Some(float) = number.as_f64() {
                out.push_str(&format_python_float(float)?);
            } else {
                return Err(StoreError::value(
                    "Out of range float values are not JSON compliant",
                ));
            }
        }
        Value::String(text) => write_python_string(text, out),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(item, sort_keys, out)?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            if sort_keys {
                // UTF-8 byte order equals Unicode code point order, which is Python's `sorted`.
                keys.sort_unstable();
            }
            out.push('{');
            for (index, key) in keys.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_python_string(key, out);
                out.push(':');
                // INFALLIBLE: `key` came from this map, so the next lookup succeeds.
                if let Some(item) = map.get(key.as_str()) {
                    write_value(item, sort_keys, out)?;
                }
            }
            out.push('}');
        }
    }
    Ok(())
}

/// `json.dumps(..., ensure_ascii=False)` string escaping: raw non-ASCII, `\u00xx` for
/// C0 controls other than the short escapes, and `/` and U+007F left as-is.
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
                out.push_str(&format!("{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// CPython `repr(float)` / `json.dumps` float text.
///
/// Rust's `{:e}` gives the same shortest round-trip digit string as CPython; only the
/// layout differs. CPython uses scientific notation when the decimal point position
/// `decpt <= -4` or `decpt > 16`, formats the exponent as `e+NN` / `e-NN` (at least two
/// digits), and always writes a decimal point in fixed notation (`1.0`).
pub fn format_python_float(value: f64) -> Result<String, StoreError> {
    if value.is_nan() {
        return Err(StoreError::value(
            "Out of range float values are not JSON compliant: nan",
        ));
    }
    if value.is_infinite() {
        let label = if value.is_sign_negative() {
            "-inf"
        } else {
            "inf"
        };
        return Err(StoreError::value(format!(
            "Out of range float values are not JSON compliant: {label}"
        )));
    }
    if value == 0.0 {
        return Ok(if value.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        });
    }
    let scientific = format!("{value:e}");
    let (negative, body) = match scientific.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, scientific.as_str()),
    };
    // INFALLIBLE: `{:e}` always writes `<mantissa>e<exponent>`.
    let Some((mantissa, exponent)) = body.split_once('e') else {
        return Ok(scientific);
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
        out.push_str(&format!("e{sign}{:02}", exponent.unsigned_abs()));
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
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn floats_match_cpython_repr() {
        let cases = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (-1.0, "-1.0"),
            (0.5, "0.5"),
            (0.1, "0.1"),
            (0.2, "0.2"),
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
            (1000000.0, "1000000.0"),
            (0.495, "0.495"),
            (0.505, "0.505"),
            (1.02, "1.02"),
            (0.02, "0.02"),
            (1.2345678901234567e-300, "1.2345678901234568e-300"),
        ];
        for (value, expected) in cases {
            assert_eq!(format_python_float(value).unwrap(), expected, "{value}");
        }
    }

    #[test]
    fn canonical_and_strings_match_python() {
        let value = json!({"z":1,"a":{"b":2,"a":[1,2.0]}});
        assert_eq!(
            canonical(&value).unwrap(),
            r#"{"a":{"a":[1,2.0],"b":2},"z":1}"#
        );
        let strings = json!({"s":"a\"\\\u{8}\u{c}\n\r\t\u{0}\u{1f}\u{7f}\u{2028}中文😀/"});
        let expected = concat!(
            r#"{"s":"a\"\\\b\f\n\r\t\u0000\u001f"#,
            "\u{7f}\u{2028}中文😀/\"}"
        );
        assert_eq!(canonical(&strings).unwrap(), expected);
        let mixed = json!({"b":2,"a":[1],"f":1.0,"g":1e-7,"h":-0.0,"s":"中文","big":1e16});
        assert_eq!(
            canonical(&mixed).unwrap(),
            r#"{"a":[1],"b":2,"big":1e+16,"f":1.0,"g":1e-07,"h":-0.0,"s":"中文"}"#
        );
    }

    #[test]
    fn non_finite_is_rejected_like_allow_nan_false() {
        let nan = StoreError::value("Out of range float values are not JSON compliant: nan");
        assert_eq!(format_python_float(f64::NAN).unwrap_err(), nan);
        let inf = StoreError::value("Out of range float values are not JSON compliant: inf");
        assert_eq!(format_python_float(f64::INFINITY).unwrap_err(), inf);
        let ninf = StoreError::value("Out of range float values are not JSON compliant: -inf");
        assert_eq!(format_python_float(f64::NEG_INFINITY).unwrap_err(), ninf);
    }
}
