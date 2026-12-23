//! Python `int()` / `float()` parsing for argparse-typed values.
//!
//! `argparse` converts option values with Python's `int`/`float` before validating `type`,
//! `choices` or the command's own domain. Python accepts surrounding whitespace (the Unicode
//! `White_Space` set, which is exactly what Rust's `str::trim` strips), an optional sign,
//! single underscores between digits, and any Unicode decimal digit (`Nd`) block (e.g.
//! full-width `１２３`, mathematical bold `𝟙`); `float` additionally accepts a fraction,
//! an exponent and `inf`/`infinity`/`nan` spellings. Characters that are numeric but not `Nd`
//! (`²`, `½`, `Ⅷ`, `①`, `四`) are rejected by Python's `int`/`float` with a `ValueError`, so
//! they are [`Parsed::Invalid`] / [`IntResult::Invalid`] here as well.
//!
//! Python 3.12's default `sys.get_int_max_str_digits()` limit (4300 decimal digits) is part of
//! `int(text)`: longer spellings raise `ValueError`, which `argparse` renders as
//! `invalid int value`. Integers beyond `i64` are [`IntResult::Big`]; callers either saturate
//! them for bounded options or render `str(int(value))` via [`int_text`]. Nothing is left
//! unclassified.

/// Python 3.12 default `sys.get_int_max_str_digits()`.
pub const PY_INT_MAX_STR_DIGITS: usize = 4300;

/// Result of a Python-style numeric conversion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Parsed<T> {
    /// A finite (or `inf`/`nan`) value Python accepts.
    Value(T),
    /// Python rejects the token (`invalid int/float value`).
    Invalid,
}

/// Python `int(text)` result. `Big(sign)` is a syntactically valid integer outside `i64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntResult {
    Value(i64),
    Big { negative: bool },
    Invalid,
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
        } else {
            // Python `float` only accepts Unicode `Nd` digits; other numeric categories are
            // `ValueError` (`could not convert string to float`).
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
        // Unreachable for the grammar above (Rust saturates huge exponents to inf/0); kept as
        // a rejection so an unexpected parse failure is never claimed as accepted.
        Err(_) => Parsed::Invalid,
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

/// `str(int(text))` when Python's `int(text)` accepts the spelling: canonical ASCII decimal
/// (optional `-`, no leading zeros, no underscores/whitespace). `None` mirrors Python raising
/// `ValueError` (invalid spelling, or more than 4300 decimal digits). The result is returned in
/// full, even when it does not fit in `i64`.
pub fn int_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let mut index = 0usize;
    let mut negative = false;
    if matches!(chars.first(), Some('+' | '-')) {
        negative = chars[0] == '-';
        index = 1;
    }
    if index >= chars.len() {
        return None;
    }
    let mut digits: Vec<u8> = Vec::new();
    let mut saw_digit = false;
    let mut previous_underscore = false;
    for ch in &chars[index..] {
        if *ch == '_' {
            if !saw_digit || previous_underscore {
                return None;
            }
            previous_underscore = true;
            continue;
        }
        let digit = decimal_digit(*ch)?;
        saw_digit = true;
        previous_underscore = false;
        digits.push(digit);
        if digits.len() > PY_INT_MAX_STR_DIGITS {
            return None;
        }
    }
    if previous_underscore || !saw_digit {
        return None;
    }
    let first = digits.iter().position(|digit| *digit != 0);
    let significant = first.map_or(&digits[digits.len()..], |start| &digits[start..]);
    let mut out = String::with_capacity(significant.len() + usize::from(negative));
    if negative && !significant.is_empty() {
        out.push('-');
    }
    for digit in significant {
        out.push(char::from(b'0' + digit));
    }
    if significant.is_empty() {
        out.push('0');
    }
    Some(out)
}

/// Python `int(text)`: [`int_text`] plus the `i64` split.
pub fn int(text: &str) -> IntResult {
    let Some(normalized) = int_text(text) else {
        return IntResult::Invalid;
    };
    match normalized.parse::<i64>() {
        Ok(value) => IntResult::Value(value),
        Err(_) => IntResult::Big {
            negative: normalized.starts_with('-'),
        },
    }
}

/// Python `int(text)` saturated to `i64` (out-of-range values become the `i64` bounds), for
/// options whose own range validation rejects anything outside it either way.
pub fn int_saturated(text: &str) -> Option<i64> {
    match int(text) {
        IntResult::Value(value) => Some(value),
        IntResult::Big { negative } => Some(if negative { i64::MIN } else { i64::MAX }),
        IntResult::Invalid => None,
    }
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

/// Whether `ch` is a Unicode `Nd` decimal digit (Python `str.isdecimal()`), used for
/// argparse's `\d` negative-number matcher.
pub fn is_decimal(ch: char) -> bool {
    decimal_digit(ch).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_matches_python_spellings() {
        assert_eq!(float("1_0"), Parsed::Value(10.0));
        assert_eq!(float(" 5 "), Parsed::Value(5.0));
        assert_eq!(float("\t5\n"), Parsed::Value(5.0));
        assert_eq!(float("\u{a0}5\u{a0}"), Parsed::Value(5.0));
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
        // Numeric characters outside `Nd` are Python `ValueError`, not a wider grammar.
        for bad in ["²", "½", "Ⅷ", "①", "四", "〇", "㊀"] {
            assert_eq!(float(bad), Parsed::Invalid, "{bad}");
        }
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
        assert_eq!(int("-9223372036854775808"), IntResult::Value(i64::MIN));
        assert_eq!(int("9223372036854775807"), IntResult::Value(i64::MAX));
        assert_eq!(
            int("9223372036854775808"),
            IntResult::Big { negative: false }
        );
        assert_eq!(
            int("-9223372036854775809"),
            IntResult::Big { negative: true }
        );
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
        // Numeric characters outside `Nd` are Python `ValueError`.
        for bad in ["²", "½", "Ⅷ", "①", "四", "〇", "㊀"] {
            assert_eq!(int(bad), IntResult::Invalid, "{bad}");
        }
        // Python 3.12's default 4300-digit conversion limit.
        assert_eq!(
            int(&"9".repeat(PY_INT_MAX_STR_DIGITS)),
            IntResult::Big { negative: false }
        );
        assert_eq!(
            int(&"9".repeat(PY_INT_MAX_STR_DIGITS + 1)),
            IntResult::Invalid
        );
        assert_eq!(
            int(&("1_".repeat(PY_INT_MAX_STR_DIGITS - 1) + "1")),
            IntResult::Big { negative: false }
        );
        assert_eq!(
            int(&("1_".repeat(PY_INT_MAX_STR_DIGITS) + "1")),
            IntResult::Invalid
        );
    }

    #[test]
    fn int_text_is_python_str_int() {
        assert_eq!(int_text("1_0").as_deref(), Some("10"));
        assert_eq!(int_text(" 020 ").as_deref(), Some("20"));
        assert_eq!(int_text("+5").as_deref(), Some("5"));
        assert_eq!(int_text("-0").as_deref(), Some("0"));
        assert_eq!(int_text("５０").as_deref(), Some("50"));
        assert_eq!(
            int_text("999999999999999999999").as_deref(),
            Some("999999999999999999999")
        );
        assert_eq!(
            int_text("-999999999999999999999").as_deref(),
            Some("-999999999999999999999")
        );
        assert_eq!(int_text("x"), None);
        assert_eq!(int_text("1__0"), None);
        assert_eq!(int_text(&"9".repeat(PY_INT_MAX_STR_DIGITS + 1)), None);
    }

    #[test]
    fn saturated_int_keeps_bounds() {
        assert_eq!(int_saturated("-5"), Some(-5));
        assert_eq!(int_saturated("999999999999999999999"), Some(i64::MAX));
        assert_eq!(int_saturated("-999999999999999999999"), Some(i64::MIN));
        assert_eq!(int_saturated("x"), None);
    }
}
