//! Python `int()` / `float()` parsing for argparse-typed values.
//!
//! `argparse` converts option values with Python's `int`/`float` before validating `type`,
//! `choices` or the command's own domain. Python accepts surrounding whitespace, single
//! underscores between digits, `inf`/`nan` spellings and any Unicode decimal digit (`Nd`) block
//! (e.g. full-width `１２３`, mathematical bold `𝟏`). This module mirrors that grammar over all
//! 68 Unicode `Nd` blocks; inputs it cannot classify (other numeric categories, huge integers)
//! return `Unsupported` so callers can leave them on the original Python path instead of
//! misreporting an error.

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

/// Zero code point of every Unicode `Nd` decimal-digit block (Unicode 15: 68 blocks, each ten
/// contiguous code points `0..9`). Generated from Python `unicodedata` (`category == "Nd"`,
/// `digit == 0`); `Nd` blocks are stable and contiguous.
const ND_ZEROS: [u32; 68] = [
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
    0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80,
    0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10, 0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
    0x11650, 0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x11F50, 0x16A60,
    0x16AC0, 0x16B50, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0,
    0x1E950, 0x1FBF0,
];

/// Unicode decimal digit value (`0..=9`) for every Unicode `Nd` code point; `None` for other
/// characters (including numeric characters outside `Nd`, which Python's `int`/`float` reject).
fn decimal_digit(ch: char) -> Option<u8> {
    let code = ch as u32;
    for zero in ND_ZEROS {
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
        // Mathematical bold (U+1D7CE..), double-struck and every other Unicode Nd block.
        assert_eq!(float("𝟙.𝟝"), Parsed::Value(1.5));
        assert_eq!(float("𝟙e𝟚"), Parsed::Value(100.0));
        assert_eq!(float("𝟙𝟚.𝟛e-𝟙"), Parsed::Value(1.23));
        assert_eq!(float("𝟙_𝟘"), Parsed::Value(10.0));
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
        // Mathematical bold (U+1D7CE..), double-struck (U+1D7D8..) and every other Nd block.
        assert_eq!(int("𝟙𝟚"), IntResult::Value(12));
        assert_eq!(int("𝟘"), IntResult::Value(0));
        assert_eq!(int("𝟙_𝟚"), IntResult::Value(12));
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
