//! Python `int`/`float` number semantics used on the plan's JSON boundary.
//!
//! Two details decide whether a plan's JSON text (and therefore its `plan_id`) matches the
//! original:
//!
//! * `int` and `float` are distinct Python types; `0` and `0.0` serialize differently and the
//!   allocation's `target_weights` values are copied verbatim into the plan. [`Number`] keeps the
//!   distinction.
//! * floats serialize with CPython's `repr(float)`: shortest round-trip, scientific notation when
//!   the decimal exponent is `< -4` or `>= 16` ([`py_repr_f64`]).
//!
//! [`py_g_f64`] reproduces `format(x, "g")` (6 significant digits) used for the fee assumptions
//! line, and [`neumaier_sum`] reproduces Python 3.12's compensated `sum()` over floats.

use serde_json::Value;

/// A JSON number as Python sees it: `int` or `float`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Number {
    Int(i64),
    /// May be non-finite when used as the marker for an invalid target weight; such a value is
    /// rejected by `build_plan` with `ValueError: 非法目标权重` and never reaches a plan.
    Float(f64),
}

impl Number {
    pub fn as_f64(self) -> f64 {
        match self {
            Number::Int(i) => i as f64,
            Number::Float(f) => f,
        }
    }

    pub fn is_finite(self) -> bool {
        match self {
            Number::Int(_) => true,
            Number::Float(f) => f.is_finite(),
        }
    }
}

impl From<i64> for Number {
    fn from(value: i64) -> Self {
        Number::Int(value)
    }
}

impl From<f64> for Number {
    fn from(value: f64) -> Self {
        Number::Float(value)
    }
}

/// CPython `repr(float)`.
pub fn py_repr_f64(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.into();
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    let negative = x < 0.0;
    let ax = x.abs();
    // Rust's `{:e}` prints the shortest round-trip digits in scientific form: "4.95e-1",
    // "1e16", "5e-324". Python repr uses the same digits and decides the notation from the
    // decimal exponent: scientific when exp < -4 or exp >= 16.
    let sci = format!("{:e}", ax);
    let (mant, exp_text) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let exp: i32 = exp_text.parse().unwrap_or(0);
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    if !(-4..16).contains(&exp) {
        let mut chars = digits.chars();
        if let Some(first) = chars.next() {
            out.push(first);
            let rest: String = chars.collect();
            if !rest.is_empty() {
                out.push('.');
                out.push_str(&rest);
            }
        }
        out.push('e');
        if exp >= 0 {
            out.push('+');
        } else {
            out.push('-');
        }
        let abs = exp.unsigned_abs();
        if abs < 10 {
            out.push('0');
        }
        out.push_str(&abs.to_string());
    } else if exp >= 0 {
        let int_len = exp as usize + 1;
        if digits.len() <= int_len {
            out.push_str(&digits);
            for _ in 0..(int_len - digits.len()) {
                out.push('0');
            }
            out.push_str(".0");
        } else {
            out.push_str(&digits[..int_len]);
            out.push('.');
            out.push_str(&digits[int_len..]);
        }
    } else {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(&digits);
    }
    out
}

/// CPython `format(x, "g")` for a float (6 significant digits, `g` notation rules).
/// Used by `fee_assumptions` rendering (e.g. `单边 5bp，每笔最低 5 元`).
pub fn py_g_f64(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.into();
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }
    let negative = x < 0.0;
    let ax = x.abs();
    let sci = format!("{:.5e}", ax);
    let (mant, exp_text) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let exp: i32 = exp_text.parse().unwrap_or(0);
    let mut digits: Vec<u8> = mant.bytes().filter(|b| *b != b'.').collect();
    while digits.len() > 1 && digits.last() == Some(&b'0') {
        digits.pop();
    }
    let d: String = digits.iter().map(|b| *b as char).collect();
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    if !(-4..6).contains(&exp) {
        let mut chars = d.chars();
        if let Some(first) = chars.next() {
            out.push(first);
            let rest: String = chars.collect();
            if !rest.is_empty() {
                out.push('.');
                out.push_str(&rest);
            }
        }
        out.push('e');
        if exp >= 0 {
            out.push('+');
        } else {
            out.push('-');
        }
        let abs = exp.unsigned_abs();
        if abs < 10 {
            out.push('0');
        }
        out.push_str(&abs.to_string());
    } else if exp >= 0 {
        let int_len = exp as usize + 1;
        if d.len() <= int_len {
            out.push_str(&d);
            for _ in 0..(int_len - d.len()) {
                out.push('0');
            }
        } else {
            out.push_str(&d[..int_len]);
            out.push('.');
            out.push_str(&d[int_len..]);
        }
    } else {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(&d);
    }
    out
}

/// Python 3.12 `sum()` over floats: Neumaier compensated summation.
///
/// The original computes `sum(weights.values())` (reserve factor) and
/// `sum(o["estimated_fee"] for o in orders)` with this algorithm. For integer weights the
/// conversion to `f64` is exact (weights are 0 or 1).
pub fn neumaier_sum<I: IntoIterator<Item = f64>>(items: I) -> f64 {
    let mut sum = 0.0f64;
    let mut c = 0.0f64;
    for x in items {
        let t = sum + x;
        if sum.abs() >= x.abs() {
            c += (sum - t) + x;
        } else {
            c += (x - t) + sum;
        }
        sum = t;
    }
    sum + c
}

/// Python `str(value)` for JSON-shaped values (used by `render_plan` for pass-through metadata).
pub fn py_str_value(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => {
            if n.is_f64() {
                py_repr_f64(n.as_f64().unwrap_or(0.0))
            } else {
                n.to_string()
            }
        }
        Value::Array(_) | Value::Object(_) => py_repr_value(value),
    }
}

/// Python `repr(value)` for JSON-shaped values (dict/list literal syntax).
pub fn py_repr_value(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(b) => {
            if *b {
                "True".into()
            } else {
                "False".into()
            }
        }
        Value::String(s) => py_repr_str(s),
        Value::Number(n) => {
            if n.is_f64() {
                py_repr_f64(n.as_f64().unwrap_or(0.0))
            } else {
                n.to_string()
            }
        }
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(py_repr_value).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr_value(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Python `repr(str)`.
pub fn py_repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python `type(value).__name__` for JSON-shaped values (with the driver's special-number tags).
pub fn py_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_f64() {
                "float"
            } else {
                "int"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(o) => {
            if o.len() == 1 && o.contains_key("$num") {
                "float"
            } else if o.len() == 1 && o.contains_key("$int") {
                "int"
            } else {
                "dict"
            }
        }
    }
}

/// Python truthiness for JSON-shaped values (with the driver's special-number tags).
pub fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => {
            if o.len() == 1 {
                if let Some(tag) = o.get("$num").and_then(Value::as_str) {
                    return tag != "-0";
                }
                if let Some(text) = o.get("$int").and_then(Value::as_str) {
                    return !text.trim_start_matches(['-', '+', '0']).is_empty();
                }
            }
            !o.is_empty()
        }
    }
}

/// Python `re.fullmatch(r"[0-9]{6}", s)` for a str.
pub fn is_six_digit_symbol(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 6 && b.iter().all(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repr_matches_python_samples() {
        for (x, expected) in [
            (0.495, "0.495"),
            (10.0, "10.0"),
            (0.1, "0.1"),
            (1e16, "1e+16"),
            (1e15, "1000000000000000.0"),
            (1e-4, "0.0001"),
            (1e-5, "1e-05"),
            (1.5e-5, "1.5e-05"),
            (5e-324, "5e-324"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (1.2345678901234568e17, "1.2345678901234568e+17"),
            (-0.0, "-0.0"),
            (0.0, "0.0"),
        ] {
            assert_eq!(py_repr_f64(x), expected, "repr({x:?})");
        }
    }

    #[test]
    fn g_format_matches_python_samples() {
        for (x, expected) in [
            (0.0001, "0.0001"),
            (1e-5, "1e-05"),
            (5.0, "5"),
            (1000.0, "1000"),
            (10000.0, "10000"),
            (1234567.0, "1.23457e+06"),
            (1.2345e-5, "1.2345e-05"),
            (1.234567, "1.23457"),
            (999999.5, "1e+06"),
            (1.5, "1.5"),
            (-0.0, "-0"),
            (9999999.0, "1e+07"),
            (0.495, "0.495"),
            (0.0125, "0.0125"),
        ] {
            assert_eq!(py_g_f64(x), expected, "g({x:?})");
        }
    }

    #[test]
    fn neumaier_sum_matches_python_312() {
        assert_eq!(neumaier_sum([0.1, 0.2, 0.3]), 0.6);
        assert_eq!(neumaier_sum([0.7, 0.1, 0.1, 0.1]), 1.0);
        assert_eq!(neumaier_sum([1e16, 1.0, -1e16]), 1.0);
        assert_eq!(neumaier_sum([5.0, 5.0]), 10.0);
        assert_eq!(neumaier_sum([0.1, 0.2]), 0.30000000000000004);
        assert_eq!(neumaier_sum([]), 0.0);
    }
}
