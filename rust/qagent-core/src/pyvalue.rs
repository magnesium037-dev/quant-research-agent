//! Python-typed arguments for the strategy rules.
//!
//! `rank_momentum` and `rotation_targets` inspect the Python *type* of `top_k`, `lookback`
//! and `rebalance`: `type(top_k) is int` rejects `bool` (`type(True) is bool`) and floats
//! such as `2.0`, and `top_k` itself may be an arbitrary-precision Python `int` (e.g.
//! `10**308`, which still divides, or `10**400`, which raises `OverflowError` only when the
//! division is actually evaluated). A plain `f64` or `i64` argument cannot express that, so
//! Python-backed callers pass [`PyValue`] and the crate keeps integers exact in [`PyInt`].

use std::fmt;

/// Repeated application of one digit, used to normalise a decimal integer string.
fn is_integer_text(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// A Python `int`: arbitrary precision, sign + canonical decimal digits.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PyInt {
    negative: bool,
    digits: String,
}

impl PyInt {
    /// Parse a decimal integer (`"2"`, `"-10"`, `"+7"`); `None` if the text is not one.
    ///
    /// Leading zeros are normalised and `-0` becomes `0`, matching Python `int`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (negative, digits) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let trimmed = digits.trim_start_matches('0');
        let digits = if trimmed.is_empty() {
            "0".to_string()
        } else {
            trimmed.to_string()
        };
        Some(Self {
            negative: negative && digits != "0",
            digits,
        })
    }

    /// `true` for a strictly positive integer (Python `top_k >= 1` / `lookback >= 1`).
    pub fn is_positive(&self) -> bool {
        !self.negative && self.digits != "0"
    }

    /// Exact value as `f64`, or `None` when Python's `int -> float` conversion would raise
    /// `OverflowError: int too large to convert to float` (magnitude beyond `f64::MAX`).
    pub fn to_f64(&self) -> Option<f64> {
        let text = self.to_string();
        let value = text.parse::<f64>().ok()?;
        value.is_finite().then_some(value)
    }

    /// Exact value as `i64`, or `None` when it does not fit. Used for pandas'
    /// `shift(periods)` int64 conversion (`2**63` raises `OverflowError: int too big to
    /// convert`; `2**63 - 1` still works).
    pub fn to_i64(&self) -> Option<i64> {
        self.to_string().parse::<i64>().ok()
    }

    /// Exact value as `usize`, or `None` when it does not fit.
    pub fn to_usize(&self) -> Option<usize> {
        self.to_string().parse::<usize>().ok()
    }

    /// Python `self >= other` for a `usize` `other` (used for `rank <= top_k`).
    pub fn ge_usize(&self, other: usize) -> bool {
        if self.negative {
            return false;
        }
        match self.digits.parse::<u128>() {
            Ok(value) => value >= other as u128,
            // More than 38 digits: far beyond any `usize`.
            Err(_) => true,
        }
    }

    /// Python `self < other` for a `usize` `other`.
    pub fn lt_usize(&self, other: usize) -> bool {
        !self.ge_usize(other)
    }
}

impl fmt::Display for PyInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.negative {
            f.write_str("-")?;
        }
        f.write_str(&self.digits)
    }
}

macro_rules! py_int_from_signed {
    ($($type:ty),* $(,)?) => {
        $(
            impl From<$type> for PyInt {
                fn from(value: $type) -> Self {
                    // `parse` normalises sign/leading zeros and handles the minimum value
                    // (whose `to_string()` keeps the minus sign).
                    Self::parse(&value.to_string()).expect("integer formatting is decimal")
                }
            }
        )*
    };
}

macro_rules! py_int_from_unsigned {
    ($($type:ty),* $(,)?) => {
        $(
            impl From<$type> for PyInt {
                fn from(value: $type) -> Self {
                    Self::parse(&value.to_string()).expect("integer formatting is decimal")
                }
            }
        )*
    };
}

py_int_from_signed!(i8, i16, i32, i64, i128, isize);
py_int_from_unsigned!(u8, u16, u32, u64, u128, usize);

/// A Python value at the typed/untyped boundary of the strategy rules.
///
/// Only the type (and, for integers, the exact value) is inspected by the ported rules;
/// container variants exist so JSON fixtures can pass the non-integer values Python rejects
/// (`top_k=[2]`, `top_k={"k": 2}`, ...).
#[derive(Debug, Clone, PartialEq)]
pub enum PyValue {
    None,
    Bool(bool),
    Int(PyInt),
    Float(f64),
    Str(String),
    List(Vec<PyValue>),
    Dict(Vec<(String, PyValue)>),
}

impl PyValue {
    /// `PyValue::Int` from any integer type (`PyValue::int(2)`).
    pub fn int(value: impl Into<PyInt>) -> Self {
        Self::Int(value.into())
    }

    /// `PyValue::Str` (`PyValue::string("daily")`).
    pub fn string(value: impl Into<String>) -> Self {
        Self::Str(value.into())
    }
}

impl From<i32> for PyValue {
    fn from(value: i32) -> Self {
        Self::Int(value.into())
    }
}

impl From<i64> for PyValue {
    fn from(value: i64) -> Self {
        Self::Int(value.into())
    }
}

impl From<u32> for PyValue {
    fn from(value: u32) -> Self {
        Self::Int(value.into())
    }
}

impl From<usize> for PyValue {
    fn from(value: usize) -> Self {
        Self::Int(value.into())
    }
}

impl From<&str> for PyValue {
    fn from(value: &str) -> Self {
        Self::Str(value.to_string())
    }
}

impl From<String> for PyValue {
    fn from(value: String) -> Self {
        Self::Str(value)
    }
}

impl From<bool> for PyValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

/// Whether raw JSON number text is an integer token (`-?[0-9]+`), as opposed to a float
/// token with `.` or an exponent. Used by the fixture decoder to keep `2` and `2.0` apart.
pub fn is_json_integer_token(token: &str) -> bool {
    is_integer_text(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn py_int_parse_and_normalise() {
        assert_eq!(PyInt::parse("2").unwrap().to_string(), "2");
        assert_eq!(PyInt::parse("+002").unwrap().to_string(), "2");
        assert_eq!(PyInt::parse("-0").unwrap().to_string(), "0");
        assert!(!PyInt::parse("-0").unwrap().is_positive());
        assert_eq!(PyInt::parse("-12").unwrap().to_string(), "-12");
        assert_eq!(PyInt::parse("12x"), None);
        assert_eq!(PyInt::parse(""), None);
        assert_eq!(PyInt::parse(" 7 ").unwrap().to_string(), "7");
    }

    #[test]
    fn py_int_boundaries() {
        assert!(PyInt::parse("1").unwrap().is_positive());
        assert!(!PyInt::parse("0").unwrap().is_positive());
        assert!(!PyInt::parse("-1").unwrap().is_positive());
        assert_eq!(PyInt::parse("2").unwrap().to_f64(), Some(2.0));
        assert_eq!(
            PyInt::parse("100000000000000000000").unwrap().to_f64(),
            Some(1e20)
        );
        assert_eq!(
            format!(
                "{:e}",
                PyInt::parse(&format!("1{}", "0".repeat(308)))
                    .unwrap()
                    .to_f64()
                    .unwrap()
            ),
            "1e308"
        );
        assert_eq!(
            PyInt::parse(&format!("1{}", "0".repeat(309)))
                .unwrap()
                .to_f64(),
            None
        );
        assert_eq!(
            PyInt::parse("9223372036854775807").unwrap().to_i64(),
            Some(i64::MAX)
        );
        assert_eq!(PyInt::parse("9223372036854775808").unwrap().to_i64(), None);
        assert!(PyInt::parse("9223372036854775808").unwrap().ge_usize(9));
        assert!(PyInt::parse("9").unwrap().ge_usize(9));
        assert!(!PyInt::parse("8").unwrap().ge_usize(9));
        assert!(PyInt::parse("8").unwrap().lt_usize(9));
        assert!(PyInt::from(-5i64).lt_usize(1));
        assert_eq!(PyInt::from(i64::MIN).to_string(), "-9223372036854775808");
    }

    #[test]
    fn json_integer_tokens() {
        assert!(is_json_integer_token("2"));
        assert!(is_json_integer_token("-0"));
        assert!(is_json_integer_token("100000000000000000000"));
        assert!(!is_json_integer_token("2.0"));
        assert!(!is_json_integer_token("1e+2"));
        assert!(!is_json_integer_token("-"));
        assert!(!is_json_integer_token(""));
    }
}
