//! Python value rules the original relies on: `_text`, truthiness, type names,
//! `repr(str)` in error messages, and `date.fromisoformat(...).isoformat()`.

use crate::error::StoreError;
use chrono::{Datelike, NaiveDate, Weekday};
use serde_json::Value;

pub const MEMORY_CATEGORIES: [&str; 6] = [
    "preference",
    "project",
    "decision",
    "method",
    "constraint",
    "general",
];

/// Python's `type(value).__name__` for JSON values.
pub fn py_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(number) => {
            if number.is_f64() {
                "float"
            } else {
                "int"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Python truthiness (`bool(value)`).
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|f| f != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Python `str.strip()` whitespace: Unicode White_Space plus the information separators
/// U+001C..=U+001F, which `str.isspace()` also strips.
fn is_py_space(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{001c}'..='\u{001f}')
}

/// The original's `_text(value)`:
/// `if not isinstance(value, str) or not value.strip() or len(value) > 12000: raise`.
pub fn py_text(value: &Value) -> Result<String, StoreError> {
    match value {
        Value::String(text)
            if !text.trim_matches(is_py_space).is_empty() && text.chars().count() <= 12000 =>
        {
            Ok(text.clone())
        }
        _ => Err(StoreError::value("文本须为 1–12000 字符")),
    }
}

/// Python `repr(str)`, used by `date.fromisoformat`'s
/// `Invalid isoformat string: '<s>'` message.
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
                out.push(c);
            }
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn invalid_iso(raw: &str) -> StoreError {
    StoreError::value(format!("Invalid isoformat string: {}", py_repr_str(raw)))
}

fn digits_at(bytes: &[u8], start: usize, len: usize) -> Option<u32> {
    let slice = bytes.get(start..start + len)?;
    if !slice.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut value = 0u32;
    for byte in slice {
        value = value * 10 + u32::from(byte - b'0');
    }
    Some(value)
}

/// Convert an ISO week date (`YYYY-Www[-D]`, `YYYYWww[D]`) to a calendar date.
fn week_date(year: u32, week: u32, weekday: u32, raw: &str) -> Result<String, StoreError> {
    if year == 0 {
        return Err(StoreError::value("year 0 is out of range"));
    }
    if !(1..=53).contains(&week) || !(1..=7).contains(&weekday) {
        return Err(invalid_iso(raw));
    }
    let weekday = Weekday::try_from((weekday - 1) as u8).map_err(|_| invalid_iso(raw))?;
    let date =
        NaiveDate::from_isoywd_opt(year as i32, week, weekday).ok_or_else(|| invalid_iso(raw))?;
    Ok(format_date(date))
}

fn format_date(date: NaiveDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

/// Python 3.12 `date.fromisoformat(value)` followed by `.isoformat()`.
pub fn parse_iso_date(value: &Value) -> Result<String, StoreError> {
    let Value::String(raw) = value else {
        return Err(StoreError::new(
            "TypeError",
            "fromisoformat: argument must be str",
        ));
    };
    let bytes = raw.as_bytes();
    // Week dates: YYYY-Www[-D] (extended), YYYYWww[D] (basic).
    if bytes.len() >= 6 && bytes.len() <= 10 {
        let extended = bytes.len() >= 4 && bytes.get(4) == Some(&b'-');
        let week_pos = if extended { 5 } else { 4 };
        if bytes.get(week_pos) == Some(&b'W') {
            let Some(year) = digits_at(bytes, 0, 4) else {
                return Err(invalid_iso(raw));
            };
            let week = digits_at(bytes, week_pos + 1, 2);
            let rest_start = week_pos + 3;
            let weekday = match bytes.len() - rest_start {
                0 => Some(1),
                1 => digits_at(bytes, rest_start, 1).filter(|d| (1..=7).contains(d)),
                2 if bytes.get(rest_start) == Some(&b'-') => {
                    digits_at(bytes, rest_start + 1, 1).filter(|d| (1..=7).contains(d))
                }
                _ => None,
            };
            let (Some(week), Some(weekday)) = (week, weekday) else {
                return Err(invalid_iso(raw));
            };
            return week_date(year, week, weekday, raw);
        }
    }
    // Calendar dates: YYYY-MM-DD and YYYYMMDD.
    let (year, month, day) =
        if bytes.len() == 10 && bytes.get(4) == Some(&b'-') && bytes.get(7) == Some(&b'-') {
            (
                digits_at(bytes, 0, 4),
                digits_at(bytes, 5, 2),
                digits_at(bytes, 8, 2),
            )
        } else if bytes.len() == 8 && bytes.iter().all(u8::is_ascii_digit) {
            (
                digits_at(bytes, 0, 4),
                digits_at(bytes, 4, 2),
                digits_at(bytes, 6, 2),
            )
        } else {
            return Err(invalid_iso(raw));
        };
    let (Some(year), Some(month), Some(day)) = (year, month, day) else {
        return Err(invalid_iso(raw));
    };
    if year == 0 {
        return Err(StoreError::value("year 0 is out of range"));
    }
    if !(1..=12).contains(&month) {
        return Err(StoreError::value("month must be in 1..12"));
    }
    let date = NaiveDate::from_ymd_opt(year as i32, month, day)
        .ok_or_else(|| StoreError::value("day is out of range for month"))?;
    Ok(format_date(date))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn iso_dates_match_python() {
        let ok = [
            ("2024-01-01", "2024-01-01"),
            ("20240101", "2024-01-01"),
            ("2024-W01-1", "2024-01-01"),
            ("2024-W01", "2024-01-01"),
            ("2024W011", "2024-01-01"),
            ("2024W01", "2024-01-01"),
            ("2024-W02-7", "2024-01-14"),
            ("2020-W53-7", "2021-01-03"),
            ("2024-W52-7", "2024-12-29"),
            ("0001-01-01", "0001-01-01"),
            ("9999-12-31", "9999-12-31"),
            ("2024-02-29", "2024-02-29"),
            ("20240229", "2024-02-29"),
        ];
        for (raw, expected) in ok {
            assert_eq!(parse_iso_date(&json!(raw)).unwrap(), expected, "{raw}");
        }
        let errs = [
            (
                "2024-01-01T00:00:00",
                "Invalid isoformat string: '2024-01-01T00:00:00'",
            ),
            ("2024-02-30", "day is out of range for month"),
            ("2024-13-01", "month must be in 1..12"),
            ("2024-00-01", "month must be in 1..12"),
            ("2024-01-00", "day is out of range for month"),
            ("2024-01-32", "day is out of range for month"),
            ("2023-02-29", "day is out of range for month"),
            ("bad", "Invalid isoformat string: 'bad'"),
            ("2024-001", "Invalid isoformat string: '2024-001'"),
            ("", "Invalid isoformat string: ''"),
            ("2024-1-1", "Invalid isoformat string: '2024-1-1'"),
            ("2024-W53-1", "Invalid isoformat string: '2024-W53-1'"),
            ("2024-W00-1", "Invalid isoformat string: '2024-W00-1'"),
            ("2024-W01-8", "Invalid isoformat string: '2024-W01-8'"),
            ("2024w011", "Invalid isoformat string: '2024w011'"),
            ("0000-01-01", "year 0 is out of range"),
            ("10000-01-01", "Invalid isoformat string: '10000-01-01'"),
            ("240101", "Invalid isoformat string: '240101'"),
        ];
        for (raw, expected) in errs {
            let error = parse_iso_date(&json!(raw)).unwrap_err();
            assert_eq!(error.class, "ValueError", "{raw}");
            assert_eq!(error.message, expected, "{raw}");
        }
        let non_str = parse_iso_date(&json!(20240101)).unwrap_err();
        assert_eq!(non_str.class, "TypeError");
        assert_eq!(non_str.message, "fromisoformat: argument must be str");
    }

    #[test]
    fn text_rules_match_python() {
        assert_eq!(
            py_text(&json!("   ")).unwrap_err().message,
            "文本须为 1–12000 字符"
        );
        assert_eq!(
            py_text(&json!(12001i64)).unwrap_err().message,
            "文本须为 1–12000 字符"
        );
        assert_eq!(py_text(&json!("  x  ")).unwrap(), "  x  ");
        assert_eq!(
            py_text(&json!("长".repeat(12000))).unwrap().chars().count(),
            12000
        );
        assert!(py_text(&json!("长".repeat(12001))).is_err());
        assert!(py_text(&json!("\u{1c}")).is_err());
        assert_eq!(
            py_text(&json!(" \t\n")).unwrap_err().message,
            "文本须为 1–12000 字符"
        );
    }

    #[test]
    fn truthiness_matches_python() {
        for (value, expected) in [
            (json!(null), false),
            (json!(false), false),
            (json!(true), true),
            (json!(0), false),
            (json!(0.0), false),
            (json!(-0.0), false),
            (json!(1), true),
            (json!(""), false),
            (json!("x"), true),
            (json!([]), false),
            (json!([1]), true),
            (json!({}), false),
            (json!({"a": 1}), true),
        ] {
            assert_eq!(truthy(&value), expected, "{value}");
        }
    }
}
