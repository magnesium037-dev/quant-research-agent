//! Python `int()` / `float()` parsing for argparse-typed values.
//!
//! `argparse` converts option values with Python's `int`/`float` before validating `type`,
//! `choices` or the command's own domain. Python accepts surrounding whitespace, single
//! underscores between digits, `inf`/`nan` spellings and Unicode decimal digits (e.g. full-width
//! `１２３`). This module mirrors the accepted ASCII + common Unicode-digit subset; inputs it
//! cannot classify (other Unicode digit blocks, huge integers) return `Unsupported` so callers
//! can leave them on the original Python path instead of misreporting an error.

/// Result of a Python-style numeric conversion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Parsed<T> {
    /// A finite (or `inf`/`nan`) value Python accepts.
    Value(T),
    /// Python rejects the token (`invalid int/float value`).
    Invalid,
    /// Valid in Python's wider grammar but not modelled here (fallback).
    Unsupported,
}

/// Python `int(text)` result. `Big(sign)` is a syntactically valid integer outside `i64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntResult {
    Value(i64),
    Big { negative: bool },
    Invalid,
    Unsupported,
}

/// `float(text)`: surrounding whitespace, optional sign, decimal digits (Unicode Nd mapped),
/// single underscores between digits, optional fraction/exponent, and `inf`/`infinity`/`nan`.
pub fn float(text: &str) -> Parsed<f64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Parsed::Invalid;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let mut normalized = String::with_capacity(trimmed.len());
    for (index, ch) in chars.iter().enumerate() {
        if *ch == '_' {
            let before = index > 0 && decimal_digit(chars[index - 1]).is_some();
            let after = index + 1 < chars.len() && decimal_digit(chars[index + 1]).is_some();
            if !before || !after {
                return Parsed::Invalid;
            }
            continue;
        }
        if let Some(digit) = decimal_digit(*ch) {
            normalized.push(char::from(b'0' + digit));
        } else if ch.is_ascii() {
            normalized.push(*ch);
        } else if ch.is_numeric() {
            return Parsed::Unsupported;
        } else {
            return Parsed::Invalid;
        }
    }
    let lower = normalized.to_ascii_lowercase();
    let special = match lower.as_str() {
        "inf" | "+inf" | "infinity" | "+infinity" => Some(f64::INFINITY),
        "-inf" | "-infinity" => Some(f64::NEG_INFINITY),
        "nan" | "+nan" | "-nan" => Some(f64::NAN),
        _ => None,
    };
    if let Some(value) = special {
        return Parsed::Value(value);
    }
    if !valid_decimal_grammar(&normalized) {
        return Parsed::Invalid;
    }
    match normalized.parse::<f64>() {
        Ok(value) => Parsed::Value(value),
        Err(_) => Parsed::Unsupported,
    }
}

/// Python's decimal float grammar after digits/underscores are normalized: optional sign,
/// mantissa with at least one digit (`5`, `5.`, `.5`, `5.0`), optional `e`/`E` exponent with
/// at least one digit.
fn valid_decimal_grammar(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        index += 1;
    }
    let mut digits = 0usize;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        digits += 1;
        index += 1;
    }
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            digits += 1;
            index += 1;
        }
    }
    if digits == 0 {
        return false;
    }
    if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
        index += 1;
        if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
            index += 1;
        }
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return false;
        }
    }
    index == bytes.len()
}

/// Python `int(text)`: surrounding whitespace, optional sign, Unicode decimal digits with
/// single underscores between digits, no fraction/exponent.
pub fn int(text: &str) -> IntResult {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return IntResult::Invalid;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let mut index = 0usize;
    let mut negative = false;
    if matches!(chars.first(), Some('+' | '-')) {
        negative = chars[0] == '-';
        index = 1;
    }
    if index >= chars.len() {
        return IntResult::Invalid;
    }
    let mut magnitude: u128 = 0;
    let mut saw_digit = false;
    let mut previous_underscore = false;
    let mut overflow = false;
    for ch in &chars[index..] {
        if *ch == '_' {
            if !saw_digit || previous_underscore {
                return IntResult::Invalid;
            }
            previous_underscore = true;
            continue;
        }
        let Some(digit) = decimal_digit(*ch) else {
            if !ch.is_ascii() && ch.is_numeric() {
                return IntResult::Unsupported;
            }
            return IntResult::Invalid;
        };
        saw_digit = true;
        previous_underscore = false;
        if !overflow {
            magnitude = magnitude
                .saturating_mul(10)
                .saturating_add(u128::from(digit));
            if magnitude > u128::from(i64::MAX as u64) + 1 {
                overflow = true;
            }
        }
    }
    if previous_underscore || !saw_digit {
        return IntResult::Invalid;
    }
    if overflow {
        return IntResult::Big { negative };
    }
    let signed: i128 = if negative {
        -(magnitude as i128)
    } else {
        magnitude as i128
    };
    if signed < i128::from(i64::MIN) || signed > i128::from(i64::MAX) {
        return IntResult::Big { negative };
    }
    IntResult::Value(signed as i64)
}

/// Unicode decimal digit value for ASCII `0-9`, full-width `０-９` and Arabic-Indic blocks.
/// Other Unicode digit blocks are reported as unsupported by the callers (not mapped to a
/// wrong value); they stay on Python fallback.
fn decimal_digit(ch: char) -> Option<u8> {
    let code = ch as u32;
    if (0x30..=0x39).contains(&code) {
        return Some((code - 0x30) as u8);
    }
    for zero in [
        0xFF10u32, 0x0660, 0x06F0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66,
    ] {
        if (zero..zero + 10).contains(&code) {
            return Some((code - zero) as u8);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_matches_python_spellings() {
        assert_eq!(float("1_0"), Parsed::Value(10.0));
        assert_eq!(float(" 5 "), Parsed::Value(5.0));
        assert_eq!(float("\t5\n"), Parsed::Value(5.0));
        assert_eq!(float("１００"), Parsed::Value(100.0));
        assert_eq!(float("١٠٠"), Parsed::Value(100.0));
        assert_eq!(float("+1_0"), Parsed::Value(10.0));
        assert_eq!(float(".5"), Parsed::Value(0.5));
        assert_eq!(float("5."), Parsed::Value(5.0));
        assert_eq!(float("1e1_0"), Parsed::Value(1e10));
        assert!(matches!(float("inf"), Parsed::Value(v) if v.is_infinite()));
        assert!(matches!(float("-Infinity"), Parsed::Value(v) if v.is_infinite() && v < 0.0));
        assert!(matches!(float("NaN"), Parsed::Value(v) if v.is_nan()));
        assert_eq!(float("abc"), Parsed::Invalid);
        assert_eq!(float(""), Parsed::Invalid);
        assert_eq!(float(" "), Parsed::Invalid);
        assert_eq!(float("1__0"), Parsed::Invalid);
        assert_eq!(float("1_"), Parsed::Invalid);
        assert_eq!(float("_1"), Parsed::Invalid);
        assert_eq!(float("1_.5"), Parsed::Invalid);
        assert_eq!(float("1._5"), Parsed::Invalid);
        assert_eq!(float("1e"), Parsed::Invalid);
        assert_eq!(float("."), Parsed::Invalid);
    }

    #[test]
    fn int_matches_python_spellings() {
        assert_eq!(int("1_0"), IntResult::Value(10));
        assert_eq!(int(" 020 "), IntResult::Value(20));
        assert_eq!(int("２０"), IntResult::Value(20));
        assert_eq!(int("١٠"), IntResult::Value(10));
        assert_eq!(int("+5"), IntResult::Value(5));
        assert_eq!(int("-0"), IntResult::Value(0));
        assert_eq!(int("1__0"), IntResult::Invalid);
        assert_eq!(int("1_"), IntResult::Invalid);
        assert_eq!(int("_1"), IntResult::Invalid);
        assert_eq!(int("abc"), IntResult::Invalid);
        assert_eq!(int("1.5"), IntResult::Invalid);
        assert_eq!(int(""), IntResult::Invalid);
        assert_eq!(
            int("99999999999999999999999999"),
            IntResult::Big { negative: false }
        );
    }
}
