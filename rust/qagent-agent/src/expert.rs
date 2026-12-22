//! `get_trading_framework`, `get_historical_cases`, `framework_core`, `framework_section`
//! from `agent.py` + `expert.py`.
//!
//! `expert.py` was still unported when `qagent-agent` was written; the read-only study
//! material functions `agent.py` calls are ported here directly (no network, no model
//! updates, no memory approval). Knowledge files are read from the repository paths the
//! original resolves relative to `src/qagent/agent.py`; [`ExpertPaths`] makes them
//! injectable for tests/packaged layouts.

use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{Map, Value};

use qagent_data::time::{civil_from_days, days_from_civil, system_now_utc, PyDateTime};
use qagent_llm::pyjson;

use crate::error::AgentError;
use crate::tools::FRAMEWORK_SECTIONS;
use crate::value::{char_len, get, py_str, py_strip, truncate_chars, truthy};

pub const FRAMEWORK_SOURCE: &str = "docs/OPPORTUNITY_FRAMEWORK.md";
pub const MAX_FILE_BYTES: usize = 2_000_000;
pub const MAX_OUTPUT_CHARACTERS: usize = 18_000;

/// Paths used by the read-only study tools. Defaults resolve like the original:
/// `FRAMEWORK_PATH = <repo>/docs/OPPORTUNITY_FRAMEWORK.md` and
/// `KNOWLEDGE = <repo>/src/qagent/knowledge`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpertPaths {
    pub framework: PathBuf,
    pub knowledge: PathBuf,
}

impl ExpertPaths {
    /// Runtime resolution: explicit env overrides (`QAGENT_FRAMEWORK_PATH`,
    /// `QAGENT_KNOWLEDGE_DIR`), then resource layouts discovered relative to the executable
    /// / current directory (walking up to five ancestors):
    ///
    /// * install layout: `<dir>/resources/qagent/OPPORTUNITY_FRAMEWORK.md` +
    ///   `<dir>/resources/qagent/knowledge/{expert_protocol.json,historical_cases.json}`;
    /// * checkout layout: `<dir>/docs/OPPORTUNITY_FRAMEWORK.md` +
    ///   `<dir>/src/qagent/knowledge/...`.
    ///
    /// No compile-time source-tree path is embedded: if neither layout exists, the defaults
    /// are `<exe_dir>/docs/OPPORTUNITY_FRAMEWORK.md` and `<exe_dir>/src/qagent/knowledge`,
    /// whose missing assets surface as `FileNotFoundError` (never a silent read of a build
    /// checkout).
    pub fn repo_default() -> Self {
        let framework_env = std::env::var_os("QAGENT_FRAMEWORK_PATH").map(PathBuf::from);
        let knowledge_env = std::env::var_os("QAGENT_KNOWLEDGE_DIR").map(PathBuf::from);
        let bases: Vec<PathBuf> = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .into_iter()
            .chain(std::env::current_dir().ok())
            .collect();
        let mut framework = None;
        let mut knowledge = None;
        for base in &bases {
            let mut cursor: Option<&Path> = Some(base.as_path());
            for _ in 0..=5 {
                let Some(dir) = cursor else { break };
                for (record, directory) in [
                    (
                        dir.join("resources")
                            .join("qagent")
                            .join("OPPORTUNITY_FRAMEWORK.md"),
                        dir.join("resources").join("qagent").join("knowledge"),
                    ),
                    (
                        dir.join("docs").join("OPPORTUNITY_FRAMEWORK.md"),
                        dir.join("src").join("qagent").join("knowledge"),
                    ),
                ] {
                    if framework.is_none() && record.is_file() {
                        framework = Some(record);
                    }
                    if knowledge.is_none() && directory.is_dir() {
                        knowledge = Some(directory);
                    }
                }
                if framework.is_some() && knowledge.is_some() {
                    break;
                }
                cursor = dir.parent();
            }
        }
        let root = bases.first().cloned().unwrap_or_else(|| PathBuf::from("."));
        Self {
            framework: framework_env.unwrap_or_else(|| {
                framework.unwrap_or_else(|| root.join("docs").join("OPPORTUNITY_FRAMEWORK.md"))
            }),
            knowledge: knowledge_env.unwrap_or_else(|| {
                knowledge.unwrap_or_else(|| root.join("src").join("qagent").join("knowledge"))
            }),
        }
    }

    /// Explicit root: `<root>/docs/OPPORTUNITY_FRAMEWORK.md` and
    /// `<root>/src/qagent/knowledge`.
    pub fn from_repo_root(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        Self {
            framework: root.join("docs").join("OPPORTUNITY_FRAMEWORK.md"),
            knowledge: root.join("src").join("qagent").join("knowledge"),
        }
    }
}

fn full_match(pattern: &str, value: &str) -> bool {
    Regex::new(&format!(r"\A(?:{pattern})\z"))
        .map(|regex| regex.is_match(value))
        .unwrap_or(false)
}

fn ascii_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn valid_civil(year: i32, month: i32, day: i32) -> bool {
    (1..=9999).contains(&year)
        && (1..=12).contains(&month)
        && day >= 1
        && day <= days_in_month(year, month)
}

/// ISO week date (`YYYY-Www-D` / `YYYYWwwD`) to a civil date. Weekdays are 1..=7
/// (Monday..Sunday); invalid week numbers return `None` like `date.fromisocalendar`.
fn week_date(year: i32, week: i32, weekday: i32) -> Option<(i32, i32, i32)> {
    if !(1..=9999).contains(&year) || !(1..=53).contains(&week) || !(1..=7).contains(&weekday) {
        return None;
    }
    let jan4 = days_from_civil(i64::from(year), 1, 4);
    // 1970-01-01 was a Thursday: Monday-zero weekday = (days + 3) mod 7.
    let monday_of_week1 = jan4 - (jan4 + 3).rem_euclid(7);
    let days = monday_of_week1 + i64::from(week - 1) * 7 + i64::from(weekday - 1);
    let (y, m, d) = civil_from_days(days);
    if i32::from(y) != year {
        return None; // week 53 does not exist in this ISO year
    }
    Some((i32::from(y), i32::from(m), i32::from(d)))
}

/// Python `timezone(timedelta(...))` offset: `±HH`, `±HHMM`, `±HH:MM`, `±HH:MM:SS` with
/// optional fractional seconds. Minute/second fields may exceed 59 (`+08:60` == +09:00);
/// hour reads exactly two digits and the total magnitude must stay below 24 hours.
/// Returns signed microseconds.
fn parse_offset(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let (&sign, rest) = bytes.split_first()?;
    let negative = match sign {
        b'+' => false,
        b'-' => true,
        _ => return None,
    };
    let rest = std::str::from_utf8(rest).ok()?;
    let rest = rest.trim_end_matches(' ');
    let (hour, minute, second_micros) = if rest.contains(':') {
        let parts: Vec<&str> = rest.split(':').collect();
        if parts.is_empty() || parts.len() > 3 {
            return None;
        }
        if parts[0].len() != 2 || !ascii_digits(parts[0]) {
            return None;
        }
        let hour: i64 = parts[0].parse().ok()?;
        let mut minute = 0i64;
        if let Some(part) = parts.get(1) {
            if part.len() != 2 || !ascii_digits(part) {
                return None;
            }
            minute = part.parse().ok()?;
        }
        let mut second = 0i64;
        let mut micros = 0i64;
        if let Some(part) = parts.get(2) {
            let (sec_text, frac) = match part.find(['.', ',']) {
                Some(index) => (&part[..index], Some(&part[index + 1..])),
                None => (*part, None),
            };
            if sec_text.len() != 2 || !ascii_digits(sec_text) {
                return None;
            }
            second = sec_text.parse().ok()?;
            if let Some(frac) = frac {
                if !ascii_digits(frac) {
                    return None;
                }
                let mut padded: String = frac.chars().take(6).collect();
                while padded.len() < 6 {
                    padded.push('0');
                }
                micros = padded.parse().ok()?;
            }
        }
        (hour, minute, second * 1_000_000 + micros)
    } else if ascii_digits(rest) && matches!(rest.len(), 2 | 4 | 6) {
        let hour: i64 = rest[0..2].parse().ok()?;
        let minute: i64 = if rest.len() >= 4 {
            rest[2..4].parse().ok()?
        } else {
            0
        };
        let second: i64 = if rest.len() == 6 {
            rest[4..6].parse().ok()?
        } else {
            0
        };
        (hour, minute, second * 1_000_000)
    } else {
        return None;
    };
    let total = hour
        .checked_mul(3_600_000_000)?
        .checked_add(minute.checked_mul(60_000_000)?)?
        .checked_add(second_micros)?;
    if total.abs() >= 86_400_000_000 {
        return None;
    }
    Some(if negative { -total } else { total })
}

fn parse_clock(text: &str) -> Option<(u8, u8, u8, u32)> {
    let (clock, fraction) = match text.find(['.', ',']) {
        Some(index) => (&text[..index], Some(&text[index + 1..])),
        None => (text, None),
    };
    let (hour, minute, second) = if clock.contains(':') {
        let parts: Vec<&str> = clock.split(':').collect();
        if parts.is_empty() || parts.len() > 3 || !parts.iter().all(|part| ascii_digits(part)) {
            return None;
        }
        let hour: u8 = parts[0].parse().ok()?;
        let minute: u8 = parts.get(1).map_or(Some(0), |p| p.parse().ok())?;
        let second: u8 = parts.get(2).map_or(Some(0), |p| p.parse().ok())?;
        (hour, minute, second)
    } else if ascii_digits(clock) && matches!(clock.len(), 2 | 4 | 6) {
        let hour: u8 = clock[0..2].parse().ok()?;
        let minute: u8 = if clock.len() >= 4 {
            clock[2..4].parse().ok()?
        } else {
            0
        };
        let second: u8 = if clock.len() == 6 {
            clock[4..6].parse().ok()?
        } else {
            0
        };
        (hour, minute, second)
    } else {
        return None;
    };
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let microsecond = match fraction {
        None => 0,
        Some(digits) => {
            if !ascii_digits(digits) {
                return None;
            }
            let mut padded: String = digits.chars().take(6).collect();
            while padded.len() < 6 {
                padded.push('0');
            }
            padded.parse::<u32>().ok()?
        }
    };
    Some((hour, minute, second, microsecond))
}

struct ParsedDate {
    /// Local civil fields at offset 0 (used by evidence's local-period arithmetic).
    local: PyDateTime,
    /// The instant converted to UTC (`astimezone(timezone.utc)`).
    utc: PyDateTime,
    offset_micros: i64,
    date_only: bool,
    has_tz: bool,
}

enum ParseResult {
    Ok(ParsedDate),
    Invalid,
    /// `astimezone(UTC)` overflowed the datetime year range (`OverflowError`).
    Overflow,
}

fn local_epoch_micros(y: i32, m: i32, d: i32, h: u8, mi: u8, s: u8, us: u32) -> i128 {
    i128::from(days_from_civil(i64::from(y), i64::from(m), i64::from(d))) * 86_400_000_000
        + i128::from(h) * 3_600_000_000
        + i128::from(mi) * 60_000_000
        + i128::from(s) * 1_000_000
        + i128::from(us)
}

fn utc_datetime(local_micros: i128, offset_micros: i64) -> Option<PyDateTime> {
    let utc_micros = local_micros - i128::from(offset_micros);
    let days = utc_micros.div_euclid(86_400_000_000);
    let (year, _, _) = civil_from_days(days as i64);
    if !(1..=9999).contains(&year) {
        return None;
    }
    Some(PyDateTime::from_epoch_micros(utc_micros, 0))
}

/// Parse the `datetime.fromisoformat` subset the original `_time` accepts: extended/basic/
/// week dates, `T`/`t`/space time with optional seconds and `.`/`,` fraction, and numeric
/// offsets (`±HH`/`±HHMM`/`±HH:MM`/`±HH:MM:SS`, fractional offset seconds, space before the
/// offset). `Z` is replaced before this call.
fn fromisoformat(text: &str) -> ParseResult {
    let bytes = text.as_bytes();
    let extended_date = bytes.len() >= 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && ascii_digits(&text[0..4])
        && ascii_digits(&text[5..7])
        && ascii_digits(&text[8..10]);
    let (year, month, day, rest): (i32, i32, i32, &str) = if extended_date {
        let Some(year) = text[0..4].parse::<i32>().ok() else {
            return ParseResult::Invalid;
        };
        let Some(month) = text[5..7].parse::<i32>().ok() else {
            return ParseResult::Invalid;
        };
        let Some(day) = text[8..10].parse::<i32>().ok() else {
            return ParseResult::Invalid;
        };
        (year, month, day, &text[10..])
    } else if bytes.len() >= 8 && ascii_digits(&text[0..8]) {
        (
            text[0..4].parse::<i32>().unwrap_or(0),
            text[4..6].parse::<i32>().unwrap_or(0),
            text[6..8].parse::<i32>().unwrap_or(0),
            &text[8..],
        )
    } else {
        // Week dates: `YYYY-Www-D` or `YYYYWwwD`.
        let (year_text, week, weekday, rest) = if bytes.len() >= 10
            && bytes[4] == b'-'
            && (bytes[5] == b'W' || bytes[5] == b'w')
            && bytes[8] == b'-'
            && ascii_digits(&text[0..4])
            && ascii_digits(&text[6..8])
            && ascii_digits(&text[9..10])
        {
            let Some(week) = text[6..8].parse::<i32>().ok() else {
                return ParseResult::Invalid;
            };
            let Some(weekday) = text[9..10].parse::<i32>().ok() else {
                return ParseResult::Invalid;
            };
            (&text[0..4], week, weekday, &text[10..])
        } else if bytes.len() >= 9
            && bytes[4] == b'W'
            && ascii_digits(&text[0..4])
            && ascii_digits(&text[5..7])
            && ascii_digits(&text[7..8])
        {
            let Some(week) = text[5..7].parse::<i32>().ok() else {
                return ParseResult::Invalid;
            };
            let Some(weekday) = text[7..8].parse::<i32>().ok() else {
                return ParseResult::Invalid;
            };
            (&text[0..4], week, weekday, &text[8..])
        } else {
            return ParseResult::Invalid;
        };
        let year: i32 = year_text.parse().unwrap_or(0);
        let Some((year, month, day)) = week_date(year, week, weekday) else {
            return ParseResult::Invalid;
        };
        (year, month, day, rest)
    };
    if !valid_civil(year, month, day) {
        return ParseResult::Invalid;
    }
    if rest.is_empty() {
        // Extended date-only is UTC in `_time`; basic/week date-only is naive.
        let date_only = extended_date;
        let parsed = PyDateTime::new(year as i16, month as u8, day as u8, 0, 0, 0, 0, 0);
        return ParseResult::Ok(ParsedDate {
            local: parsed,
            utc: parsed,
            offset_micros: 0,
            date_only,
            has_tz: false,
        });
    }
    // `date.fromisoformat` accepts a trailing offset on a date-only value and ignores it
    // (the result is still naive): `2026-10-01+08:00`, `2026-10-01Z`.
    if extended_date && matches!(rest.as_bytes()[0], b'+' | b'-') {
        if parse_offset(rest).is_none() {
            return ParseResult::Invalid;
        }
        let parsed = PyDateTime::new(year as i16, month as u8, day as u8, 0, 0, 0, 0, 0);
        return ParseResult::Ok(ParsedDate {
            local: parsed,
            utc: parsed,
            offset_micros: 0,
            date_only: false,
            has_tz: false,
        });
    }
    let separator = rest.as_bytes()[0];
    if !matches!(separator, b'T' | b't' | b' ') {
        return ParseResult::Invalid;
    }
    let clock_rest = &rest[1..];
    // Offset starts at the first `+`/`-` after the clock.
    let sign_index = clock_rest
        .char_indices()
        .find(|(_, ch)| *ch == '+' || *ch == '-')
        .map(|(index, _)| index);
    let (clock_text, offset_text) = match sign_index {
        Some(index) => (&clock_rest[..index], Some(&clock_rest[index..])),
        None => (clock_rest, None),
    };
    let clock_text = clock_text.trim_end_matches(' ');
    let Some((hour, minute, second, microsecond)) = parse_clock(clock_text) else {
        return ParseResult::Invalid;
    };
    let (offset_micros, has_tz) = match offset_text {
        Some(text) => match parse_offset(text) {
            Some(offset) => (offset, true),
            None => return ParseResult::Invalid,
        },
        None => (0, false),
    };
    let local = PyDateTime::new(
        year as i16,
        month as u8,
        day as u8,
        hour,
        minute,
        second,
        microsecond,
        0,
    );
    let local_micros = local_epoch_micros(year, month, day, hour, minute, second, microsecond);
    let Some(utc) = utc_datetime(local_micros, offset_micros) else {
        return ParseResult::Overflow;
    };
    ParseResult::Ok(ParsedDate {
        local,
        utc,
        offset_micros,
        date_only: false,
        has_tz,
    })
}

/// `_time(value, label)` from `expert.py`: UTC conversion, with the original's two error
/// texts (`<label>无效` / `<label>须含时区`).
fn parse_time(value: Option<&Value>, label: &str) -> Result<PyDateTime, AgentError> {
    let Some(text) = value.and_then(Value::as_str) else {
        return Err(AgentError::value(format!("{label}无效")));
    };
    let length = char_len(text);
    if !(1..=40).contains(&length) {
        return Err(AgentError::value(format!("{label}无效")));
    }
    let replaced = text.replace('Z', "+00:00");
    let parsed = match fromisoformat(&replaced) {
        ParseResult::Ok(parsed) => parsed,
        ParseResult::Invalid => return Err(AgentError::value(format!("{label}无效"))),
        ParseResult::Overflow => {
            return Err(AgentError::exception(
                "OverflowError",
                "date value out of range",
            ))
        }
    };
    if parsed.date_only {
        // A date-only value is UTC midnight (original: `parsed.replace(tzinfo=utc)`).
        return Ok(parsed.utc);
    }
    if !parsed.has_tz {
        return Err(AgentError::value(format!("{label}须含时区")));
    }
    Ok(parsed.utc)
}

fn isoformat_utc(value: &PyDateTime) -> String {
    let utc = value.to_offset(0);
    let mut out = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        utc.year, utc.month, utc.day, utc.hour, utc.minute, utc.second
    );
    if utc.microsecond != 0 {
        out.push_str(&format!(".{:06}", utc.microsecond));
    }
    out.push_str("+00:00");
    out
}

fn read_json(path: &Path, maximum: usize) -> Result<Value, AgentError> {
    let raw = fs::read(path).map_err(|error| {
        // Python would surface OSError here; the knowledge files are required package data.
        AgentError::exception("FileNotFoundError", format!("{path:?}: {error}"))
    })?;
    if raw.len() > maximum {
        return Err(AgentError::value("研究资料超过大小上限"));
    }
    let text =
        String::from_utf8(raw).map_err(|_| AgentError::value("研究资料不是有效 UTF-8 JSON"))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|_| AgentError::value("研究资料不是有效 UTF-8 JSON"))?;
    let version_ok = value
        .as_object()
        .and_then(|map| map.get("schema_version"))
        .and_then(Value::as_number)
        .map(|number| qagent_memory::pyvalue::int_text(number).as_deref() == Some("1"))
        .unwrap_or(false);
    if !value.is_object() || !version_ok {
        return Err(AgentError::value("研究资料版本无效"));
    }
    Ok(value)
}

fn identifier(value: Option<&Value>) -> Result<String, AgentError> {
    let Some(text) = value.and_then(Value::as_str) else {
        return Err(AgentError::value("案例或来源 ID 无效"));
    };
    if !full_match(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,99}", text) {
        return Err(AgentError::value("案例或来源 ID 无效"));
    }
    Ok(text.to_string())
}

fn text_field(value: Option<&Value>, maximum: usize) -> Result<String, AgentError> {
    let Some(text) = value.and_then(Value::as_str) else {
        return Err(AgentError::value("研究资料文本无效"));
    };
    Ok(truncate_chars(text, maximum))
}

fn texts_field(value: Option<&Value>, maximum: usize) -> Result<Vec<Value>, AgentError> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Err(AgentError::value("研究资料列表无效"));
    };
    if items.len() > 30 {
        return Err(AgentError::value("研究资料列表无效"));
    }
    let mut out = Vec::new();
    for item in items.iter().take(maximum) {
        out.push(Value::String(text_field(Some(item), 350)?));
    }
    Ok(out)
}

/// `_texts(row.get(key, []), maximum)`: a missing optional list key defaults to `[]`; a
/// present null/non-list is "研究资料列表无效".
fn texts_field_default(
    map: &Map<String, Value>,
    key: &str,
    maximum: usize,
) -> Result<Vec<Value>, AgentError> {
    match map.get(key) {
        None => Ok(Vec::new()),
        Some(value) => texts_field(Some(value), maximum),
    }
}

fn url_field(value: Option<&Value>) -> Result<String, AgentError> {
    let Some(text) = value.and_then(Value::as_str) else {
        return Err(AgentError::value("研究资料 URL 无效"));
    };
    if char_len(text) > 2000 {
        return Err(AgentError::value("研究资料 URL 无效"));
    }
    // Python `expert._url` uses `urllib.parse.urlsplit`, NOT `url::Url`: it removes
    // tab/CR/LF globally, parses the scheme/netloc loosely, checks only bracket balance
    // (`Invalid IPv6 URL`), and never touches `.port`; `hostname` is checked non-empty and
    // username/password must be empty. Port 99999/abc, spaces in the host and backslashes
    // are therefore accepted, while an unbalanced `[`/`]` in the netloc raises the exact
    // urlsplit ValueError text.
    // Python 3.12 `urlsplit` lstrips WHATWG C0 controls/space (0x00..=0x20) *before*
    // removing tab/CR/LF; trailing spaces are preserved and accepted in the path/host.
    let stripped = text.trim_start_matches(|ch: char| ch <= '\u{20}');
    let cleaned: String = stripped
        .chars()
        .filter(|ch| !matches!(ch, '\t' | '\r' | '\n'))
        .collect();
    let (scheme, remainder) = match cleaned.find(':') {
        Some(colon)
            if colon > 0
                && cleaned.as_bytes()[0].is_ascii_alphabetic()
                && cleaned[..colon].bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')
                }) =>
        {
            (cleaned[..colon].to_ascii_lowercase(), &cleaned[colon + 1..])
        }
        _ => (String::new(), cleaned.as_str()),
    };
    let mut hostname = "";
    let mut username = "";
    let mut password = "";
    if let Some(after) = remainder.strip_prefix("//") {
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        let netloc = &after[..end];
        // `urlsplit` checks presence of brackets in the netloc, then validates every
        // bracketed netloc (`_check_bracketed_netloc`/`_check_bracketed_host`).
        if (netloc.contains('[') && !netloc.contains(']'))
            || (netloc.contains(']') && !netloc.contains('['))
        {
            return Err(AgentError::value("Invalid IPv6 URL"));
        }
        if netloc.contains('[') && netloc.contains(']') {
            let host_and_port = netloc
                .rsplit_once('@')
                .map(|(_, host)| host)
                .unwrap_or(netloc);
            let (hostname, port) = if let Some((before, bracketed)) = host_and_port.split_once('[')
            {
                if !before.is_empty() {
                    return Err(AgentError::value("Invalid IPv6 URL"));
                }
                match bracketed.split_once(']') {
                    Some((hostname, port)) => (hostname, Some(port)),
                    None => (bracketed, None),
                }
            } else {
                let (hostname, port) = match host_and_port.split_once(':') {
                    Some((hostname, port)) => (hostname, Some(port)),
                    None => (host_and_port, None),
                };
                (hostname, port)
            };
            if let Some(port) = port {
                if !port.is_empty() && !port.starts_with(':') {
                    return Err(AgentError::value("Invalid IPv6 URL"));
                }
            }
            // `_check_bracketed_host`: IPvFuture (`v<hex>.<...>`) or an IPv4/IPv6 literal;
            // IPv4 in brackets and invalid addresses carry ipaddress's exact messages.
            if let Some(future) = hostname.strip_prefix('v') {
                let valid_future = future
                    .split_once('.')
                    .map(|(hex, rest)| {
                        !hex.is_empty()
                            && hex.chars().all(|ch| ch.is_ascii_hexdigit())
                            && !rest.is_empty()
                    })
                    .unwrap_or(false);
                if !valid_future {
                    return Err(AgentError::value("IPvFuture address is invalid"));
                }
            } else {
                match hostname.parse::<std::net::IpAddr>() {
                    Ok(std::net::IpAddr::V4(_)) => {
                        return Err(AgentError::value("An IPv4 address cannot be in brackets"));
                    }
                    Ok(std::net::IpAddr::V6(_)) => {}
                    Err(_) => {
                        return Err(AgentError::value(format!(
                            "'{hostname}' does not appear to be an IPv4 or IPv6 address"
                        )));
                    }
                }
            }
        }
        let (userinfo, hostinfo) = match netloc.rfind('@') {
            Some(index) => (Some(&netloc[..index]), &netloc[index + 1..]),
            None => (None, netloc),
        };
        if let Some(info) = userinfo {
            match info.find(':') {
                Some(index) => {
                    username = &info[..index];
                    password = &info[index + 1..];
                }
                None => username = info,
            }
        }
        hostname = if let Some(open) = hostinfo.find('[') {
            let bracketed = &hostinfo[open + 1..];
            let close = bracketed.find(']').unwrap_or(bracketed.len());
            &bracketed[..close]
        } else {
            let colon = hostinfo.find(':').unwrap_or(hostinfo.len());
            &hostinfo[..colon]
        };
    }
    if !matches!(scheme.as_str(), "http" | "https")
        || hostname.is_empty()
        || !username.is_empty()
        || !password.is_empty()
    {
        return Err(AgentError::value("研究资料 URL 无效"));
    }
    Ok(text.to_string())
}

/// Read the marked core block from the opportunity framework document.
pub fn framework_core_at(path: &Path) -> String {
    let Ok(raw) = fs::read_to_string(path) else {
        return String::new();
    };
    // Python's text-mode read applies universal newlines (`\r\n`/`\r` -> `\n`).
    let text = raw.replace("\r\n", "\n").replace('\r', "\n");
    let Some((_, rest)) = text.split_once("<!-- qagent-core:start -->") else {
        return String::new();
    };
    let Some((core, _)) = rest.split_once("<!-- qagent-core:end -->") else {
        return String::new();
    };
    py_strip(core).to_string()
}

/// `framework_core()` using the repository default path.
pub fn framework_core() -> String {
    framework_core_at(&ExpertPaths::repo_default().framework)
}

/// Python `re` `\d` matches only Unicode decimal digits (category Nd); `char::is_numeric`
/// also matches No/Nl (e.g. `²`, `Ⅱ`), which Python does NOT treat as section boundaries.
/// `regex`'s Unicode `\d` has CPython's Nd semantics, so use it for the heading boundary.
fn numbered_heading(rest: &str) -> bool {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\d+\.").expect("static regex"))
        .is_match(rest)
}

fn section_at(path: &Path, section: &str) -> Result<Value, AgentError> {
    let Some(number) = FRAMEWORK_SECTIONS.iter().position(|name| *name == section) else {
        return Err(AgentError::value("未知方法库章节"));
    };
    let content = if section == "索引" {
        framework_core_at(path)
    } else {
        let raw = fs::read_to_string(path).map_err(|error| {
            // Python `FRAMEWORK_PATH.read_text(...)` raises FileNotFoundError/OSError.
            let class = if error.kind() == std::io::ErrorKind::NotFound {
                "FileNotFoundError"
            } else {
                "OSError"
            };
            AgentError::exception(class, format!("{path:?}: {error}"))
        })?;
        // Python's text-mode read applies universal newlines (`\r\n`/`\r` -> `\n`).
        let text = raw.replace("\r\n", "\n").replace('\r', "\n");
        let start_marker = format!("## {number}. ");
        let mut start: Option<usize> = None;
        let mut offset = 0usize;
        let mut line_starts: Vec<(usize, &str)> = Vec::new();
        for line in text.split_inclusive('\n') {
            line_starts.push((offset, line));
            offset += line.len();
        }
        for (index, line) in &line_starts {
            if start.is_none() && line.starts_with(&start_marker) {
                start = Some(*index);
                continue;
            }
            if start.is_some() {
                let trimmed = line.trim_start_matches('\u{feff}');
                let next_numbered = trimmed.strip_prefix("## ").is_some_and(numbered_heading);
                let references = trimmed.starts_with("## 参考文献");
                if next_numbered || references {
                    let begin = start.unwrap_or(0);
                    let body = &text[begin..*index];
                    return Ok(framework_section_value(section, py_strip(body)));
                }
            }
        }
        match start {
            Some(begin) => py_strip(&text[begin..]).to_string(),
            None => return Err(AgentError::value("方法库章节缺失")),
        }
    };
    Ok(framework_section_value(section, &content))
}

fn framework_section_value(section: &str, content: &str) -> Value {
    let mut map = Map::new();
    map.insert("section".to_string(), Value::String(section.to_string()));
    map.insert("content".to_string(), Value::String(content.to_string()));
    map.insert(
        "source".to_string(),
        Value::String(FRAMEWORK_SOURCE.to_string()),
    );
    Value::Object(map)
}

/// `framework_section(section)` using the repository default path.
pub fn framework_section(section: &str) -> Result<Value, AgentError> {
    section_at(&ExpertPaths::repo_default().framework, section)
}

/// `framework_section(section)` with an explicit document path.
pub fn framework_section_at(path: &Path, section: &str) -> Result<Value, AgentError> {
    section_at(path, section)
}

/// `get_trading_framework()` reading the versioned study protocol.
pub fn get_trading_framework_at(paths: &ExpertPaths) -> Result<Value, AgentError> {
    let protocol = read_json(&paths.knowledge.join("expert_protocol.json"), 32_000)?;
    // Python indexes `protocol["title"]`, `protocol["reference_url"]`,
    // `protocol["research_date"]` (KeyError when missing, in that order).
    let require_key = |key: &str| -> Result<Value, AgentError> {
        get(&protocol, key)
            .cloned()
            .ok_or_else(|| AgentError::exception("KeyError", format!("'{key}'")))
    };
    let title = require_key("title")?;
    let url = require_key("reference_url")?;
    let research_date = require_key("research_date")?;
    let mut item = Map::new();
    item.insert("title".to_string(), title);
    item.insert("url".to_string(), url);
    item.insert(
        "source_type".to_string(),
        Value::String("research_method".to_string()),
    );
    item.insert(
        "content_status".to_string(),
        Value::String("hypothesis".to_string()),
    );
    item.insert("published_at".to_string(), research_date);
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("success".to_string()));
    out.insert(
        "source".to_string(),
        Value::String("qagent versioned expert study protocol".to_string()),
    );
    out.insert("scope".to_string(), Value::String("study_only".to_string()));
    out.insert("automatic_memory".to_string(), Value::Bool(false));
    out.insert("protocol".to_string(), protocol);
    out.insert("items".to_string(), Value::Array(vec![Value::Object(item)]));
    Ok(Value::Object(out))
}

/// `get_trading_framework()` with repository default paths.
pub fn get_trading_framework() -> Result<Value, AgentError> {
    get_trading_framework_at(&ExpertPaths::repo_default())
}

fn sources_map(library: &Value) -> Result<Map<String, Value>, AgentError> {
    let mut result = Map::new();
    // Python `library.get("source_records", [])`: only a missing key defaults to []; a
    // present null/number is still "来源记录数量无效".
    let rows_value = match get(library, "source_records") {
        Some(value) => value.clone(),
        None => Value::Array(Vec::new()),
    };
    let rows: Vec<(Option<String>, Value)> = match &rows_value {
        Value::Object(map) => {
            let mut out = Vec::new();
            for (key, row) in map {
                if !row.is_object() {
                    return Err(AgentError::value("来源记录无效"));
                }
                // `dict(row, id=key)`: the existing `id` position is kept; otherwise appended.
                let mut copy = row.as_object().cloned().unwrap_or_default();
                copy.insert("id".to_string(), Value::String(key.clone()));
                out.push((Some(key.clone()), Value::Object(copy)));
            }
            out
        }
        Value::Array(items) => {
            if items.len() > 1000 {
                return Err(AgentError::value("来源记录数量无效"));
            }
            items.iter().cloned().map(|item| (None, item)).collect()
        }
        _ => return Err(AgentError::value("来源记录数量无效")),
    };
    for (_, row) in rows {
        let Some(map) = row.as_object() else {
            return Err(AgentError::value("来源记录无效"));
        };
        let id_value = map.get("id").or_else(|| map.get("source_id"));
        let id = identifier(id_value)?;
        if result.contains_key(&id) {
            return Err(AgentError::value("来源 ID 重复"));
        }
        url_field(map.get("url"))?;
        result.insert(id, row);
    }
    Ok(result)
}

fn evidence(
    row: &Value,
    records: &Map<String, Value>,
    cutoff: &PyDateTime,
    decision_at: &PyDateTime,
) -> Result<Option<Value>, AgentError> {
    let Some(map) = row.as_object() else {
        return Err(AgentError::value("证据记录无效"));
    };
    let source_id = identifier(map.get("source_id"))?;
    let Some(record) = records.get(&source_id) else {
        return Err(AgentError::value("案例引用了未登记来源"));
    };
    let url = url_field(map.get("url"))?;
    if map.get("url").and_then(Value::as_str) != get(record, "url").and_then(Value::as_str) {
        return Err(AgentError::value("证据与来源 URL 不一致"));
    }
    let published = parse_time(map.get("published_at"), "证据发布时间")?;
    let Some(precision) = map.get("published_at_precision").and_then(Value::as_str) else {
        return Err(AgentError::value("证据时间精度无效"));
    };
    if !matches!(precision, "date" | "day" | "second" | "minute") {
        return Err(AgentError::value("证据时间精度无效"));
    }
    let source_precision = get(record, "published_at_precision")
        .cloned()
        .unwrap_or(Value::Null);
    let source_published = parse_time(get(record, "published_at"), "来源发布时间")?;
    let normalized_precision = precision.replace("day", "date");
    let normalized_source = py_str(&source_precision).replace("day", "date");
    if published.instant_micros() != source_published.instant_micros()
        || normalized_precision != normalized_source
    {
        return Err(AgentError::value("证据与来源发布时间不一致"));
    }
    // Finish the imprecise period in its original timezone, then convert to UTC.
    let raw_published = map
        .get("published_at")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let original_text = raw_published.replace('Z', "+00:00");
    let parsed_original = match fromisoformat(&original_text) {
        ParseResult::Ok(parsed) => parsed,
        ParseResult::Invalid => return Err(AgentError::value("证据发布时间无效")),
        ParseResult::Overflow => {
            return Err(AgentError::exception(
                "OverflowError",
                "date value out of range",
            ))
        }
    };
    // Python: `if original.tzinfo is None: original = original.replace(tzinfo=utc)`.
    let offset_micros = if parsed_original.date_only || !parsed_original.has_tz {
        0
    } else {
        parsed_original.offset_micros
    };
    let original = &parsed_original.local;
    let available_local = match precision {
        "date" | "day" => {
            let base = local_epoch_micros(
                i32::from(original.year),
                i32::from(original.month),
                i32::from(original.day),
                0,
                0,
                0,
                0,
            );
            PyDateTime::from_epoch_micros(base + 86_400_000_000 - i128::from(offset_micros), 0)
        }
        "minute" => {
            let base = local_epoch_micros(
                i32::from(original.year),
                i32::from(original.month),
                i32::from(original.day),
                original.hour,
                original.minute,
                0,
                0,
            );
            PyDateTime::from_epoch_micros(base + 60_000_000 - i128::from(offset_micros), 0)
        }
        _ => published.to_offset(0),
    };
    let mut available = available_local;
    for item in [record, row] {
        if let Some(value) = item.get("available_at") {
            if truthy(value) {
                let stamp = parse_time(Some(value), "证据可得时间")?;
                if stamp.instant_micros() > available.instant_micros() {
                    available = stamp.to_offset(0);
                }
            }
        }
    }
    if available.instant_micros() > cutoff.instant_micros()
        || available.instant_micros() > decision_at.instant_micros()
    {
        return Ok(None);
    }
    let mut out = Map::new();
    out.insert("source_id".to_string(), Value::String(source_id.clone()));
    out.insert("url".to_string(), Value::String(url));
    out.insert(
        "published_at".to_string(),
        map.get("published_at").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "published_at_precision".to_string(),
        Value::String(precision.to_string()),
    );
    out.insert(
        "available_at".to_string(),
        Value::String(isoformat_utc(&available)),
    );
    out.insert(
        "summary".to_string(),
        Value::String(text_field(map.get("summary"), 600)?),
    );
    let title_fallback = get(record, "title")
        .cloned()
        .unwrap_or_else(|| Value::String(source_id.clone()));
    out.insert(
        "title".to_string(),
        Value::String(text_field(Some(&title_fallback), 200)?),
    );
    let publisher = get(record, "publisher")
        .cloned()
        .unwrap_or_else(|| Value::String(String::new()));
    out.insert(
        "publisher".to_string(),
        Value::String(text_field(Some(&publisher), 150)?),
    );
    let fetched = get(record, "fetched_at")
        .cloned()
        .unwrap_or_else(|| Value::String(String::new()));
    out.insert(
        "fetched_at".to_string(),
        Value::String(text_field(Some(&fetched), 40)?),
    );
    let content_status = get(record, "content_status")
        .cloned()
        .unwrap_or_else(|| Value::String("historical_reconstruction".to_string()));
    out.insert(
        "content_status".to_string(),
        Value::String(text_field(Some(&content_status), 100)?),
    );
    let locator = map.get("locator").cloned().unwrap_or_else(|| {
        get(record, "locator")
            .cloned()
            .unwrap_or_else(|| Value::String(String::new()))
    });
    out.insert(
        "locator".to_string(),
        Value::String(text_field(Some(&locator), 200)?),
    );
    Ok(Some(Value::Object(out)))
}

fn terms(query: &str) -> Vec<String> {
    let lower = query.to_lowercase();
    let regex = Regex::new(r"[a-z0-9]{2,}|[\u{4e00}-\u{9fff}]+").expect("static regex");
    let mut set: Vec<String> = Vec::new();
    for matched in regex.find_iter(&lower) {
        let term = matched.as_str().to_string();
        if !set.contains(&term) {
            set.push(term);
        }
    }
    let initial = set.clone();
    for term in initial {
        let is_cjk = term
            .chars()
            .all(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch));
        if is_cjk && char_len(&term) > 2 {
            let chars: Vec<char> = term.chars().collect();
            for pair in chars.windows(2) {
                let bigram: String = pair.iter().collect();
                if !set.contains(&bigram) {
                    set.push(bigram);
                }
            }
        }
    }
    set
}

fn json_text(value: &Value) -> String {
    pyjson::dumps(value, &pyjson::DumpOptions::python_default()).unwrap_or_default()
}

/// `get_historical_cases(query="", as_of="", limit=3, before="")`.
///
/// `now` is the clock used when `as_of` is empty (injected for deterministic tests; the
/// caller defaults to the current UTC time like the original).
pub fn get_historical_cases_at(
    paths: &ExpertPaths,
    query: &str,
    as_of: &str,
    limit: i64,
    before: &str,
    now: Option<PyDateTime>,
) -> Result<Value, AgentError> {
    if char_len(query) > 200 || !(1..=3).contains(&limit) {
        return Err(AgentError::value(
            "案例查询须为至多 200 字符，limit 为 1..3",
        ));
    }
    let now = now.unwrap_or_else(system_now_utc);
    let cutoff = if !as_of.is_empty() {
        parse_time(Some(&Value::String(as_of.to_string())), "案例截止时间")?
    } else {
        now.to_offset(0)
    };
    let strict_cutoff = if !before.is_empty() {
        Some(parse_time(
            Some(&Value::String(before.to_string())),
            "训练案例截止时间",
        )?)
    } else {
        None
    };
    let library = read_json(
        &paths.knowledge.join("historical_cases.json"),
        MAX_FILE_BYTES,
    )?;
    let records = sources_map(&library)?;
    let rows = get(&library, "cases")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| AgentError::value("案例数量无效"))?;
    if rows.len() > 500 {
        return Err(AgentError::value("案例数量无效"));
    }
    let mut seen: Vec<String> = Vec::new();
    let mut candidates: Vec<(usize, i128, String, Value)> = Vec::new();
    let query_terms = terms(query);
    for row in &rows {
        let Some(map) = row.as_object() else {
            return Err(AgentError::value("案例记录无效"));
        };
        let identifier = identifier(map.get("id"))?;
        if seen.contains(&identifier) {
            return Err(AgentError::value("案例 ID 重复"));
        }
        seen.push(identifier.clone());
        let decision_at = parse_time(map.get("decision_at"), "案例决策时间")?;
        let provenance = match map.get("provenance") {
            Some(value) if truthy(value) => value.clone(),
            _ => Value::Object(Map::new()),
        };
        let Some(provenance_map) = provenance.as_object() else {
            return Err(AgentError::value("案例 provenance 无效"));
        };
        let split = map
            .get("split")
            .or_else(|| provenance_map.get("split"))
            .cloned()
            .unwrap_or_else(|| Value::String("study".to_string()));
        if !matches!(
            split.as_str(),
            Some("study") | Some("train") | Some("retrieval")
        ) {
            continue;
        }
        if decision_at.instant_micros() > cutoff.instant_micros() {
            continue;
        }
        if let Some(strict) = &strict_cutoff {
            if decision_at.instant_micros() >= strict.instant_micros() {
                continue;
            }
        }
        if !matches!(
            map.get("historical_reconstruction"),
            Some(Value::Bool(true))
        ) {
            continue;
        }
        let Some(raw_evidence) = map.get("evidence").and_then(Value::as_array) else {
            return Err(AgentError::value("案例证据数量无效"));
        };
        if raw_evidence.is_empty() || raw_evidence.len() > 20 {
            return Err(AgentError::value("案例证据数量无效"));
        }
        let mut evidence_items = Vec::new();
        for item in raw_evidence {
            if let Some(value) = evidence(item, &records, &cutoff, &decision_at)? {
                evidence_items.push(value);
            }
        }
        // A partially filtered case can have a rationale based on unavailable evidence.
        if evidence_items.len() != raw_evidence.len() {
            continue;
        }
        let symbols = map
            .get("symbols")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        let Some(symbol_list) = symbols.as_array() else {
            return Err(AgentError::value("案例标的无效"));
        };
        if symbol_list.len() > 20
            || symbol_list
                .iter()
                .any(|symbol| !symbol.is_string() || char_len(symbol.as_str().unwrap_or("")) > 32)
        {
            return Err(AgentError::value("案例标的无效"));
        }
        let mut view = Map::new();
        view.insert("id".to_string(), Value::String(identifier.clone()));
        view.insert(
            "title".to_string(),
            Value::String(text_field(map.get("title"), 200)?),
        );
        view.insert(
            "decision_at".to_string(),
            map.get("decision_at").cloned().unwrap_or(Value::Null),
        );
        view.insert("symbols".to_string(), symbols);
        view.insert(
            "evidence".to_string(),
            Value::Array(evidence_items.iter().take(3).cloned().collect()),
        );
        view.insert(
            "decision_summary".to_string(),
            Value::String(text_field(map.get("decision_summary"), 650)?),
        );
        view.insert(
            "alternatives".to_string(),
            Value::Array(texts_field_default(map, "alternatives", 3)?),
        );
        view.insert(
            "counterevidence".to_string(),
            Value::Array(texts_field_default(map, "counterevidence", 3)?),
        );
        view.insert(
            "risk_checks".to_string(),
            Value::Array(texts_field_default(map, "risk_checks", 3)?),
        );
        view.insert(
            "invalidation".to_string(),
            Value::Array(texts_field_default(map, "invalidation", 3)?),
        );
        view.insert("historical_reconstruction".to_string(), Value::Bool(true));
        view.insert("scope".to_string(), Value::String("study_only".to_string()));
        view.insert("automatic_memory".to_string(), Value::Bool(false));
        view.insert(
            "pit_archive_verified".to_string(),
            Value::Bool(matches!(
                provenance_map.get("pit_archive_verified"),
                Some(Value::Bool(true))
            )),
        );
        let first_evidence = evidence_items
            .first()
            .and_then(|value| value.as_object())
            .cloned()
            .unwrap_or_default();
        view.insert(
            "url".to_string(),
            first_evidence.get("url").cloned().unwrap_or(Value::Null),
        );
        view.insert(
            "published_at".to_string(),
            map.get("decision_at").cloned().unwrap_or(Value::Null),
        );
        view.insert(
            "source_type".to_string(),
            Value::String("historical_study".to_string()),
        );
        view.insert(
            "content_status".to_string(),
            Value::String("reconstructed_decision_inputs".to_string()),
        );
        let view = Value::Object(view);
        let search = json_text(&view).to_lowercase();
        let score = query_terms
            .iter()
            .filter(|term| search.contains(term.as_str()))
            .count();
        if !query_terms.is_empty() && score == 0 {
            continue;
        }
        candidates.push((score, decision_at.instant_micros(), identifier, view));
    }
    candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("success".to_string()));
    out.insert(
        "source".to_string(),
        Value::String("qagent versioned historical study library".to_string()),
    );
    out.insert("as_of".to_string(), Value::String(isoformat_utc(&cutoff)));
    out.insert(
        "training_before".to_string(),
        if before.is_empty() {
            Value::Null
        } else {
            Value::String(before.to_string())
        },
    );
    out.insert("scope".to_string(), Value::String("study_only".to_string()));
    out.insert("automatic_memory".to_string(), Value::Bool(false));
    out.insert("outcomes_excluded".to_string(), Value::Bool(true));
    let mut items: Vec<Value> = Vec::new();
    for (_, _, _, view) in candidates.into_iter().take(limit as usize) {
        items.push(view);
        out.insert("items".to_string(), Value::Array(items.clone()));
        if char_len(&json_text(&Value::Object(out.clone()))) > MAX_OUTPUT_CHARACTERS {
            items.pop();
            out.insert("items".to_string(), Value::Array(items.clone()));
            break;
        }
    }
    out.insert("items".to_string(), Value::Array(items));
    Ok(Value::Object(out))
}

/// `_time(value, label)` from `expert.py` (used by the paper-mode historical-case barrier).
pub fn expert_time(value: &str, label: &str) -> Result<PyDateTime, AgentError> {
    parse_time(Some(&Value::String(value.to_string())), label)
}

/// `get_historical_cases(...)` with repository default paths and the system clock.
pub fn get_historical_cases(
    query: &str,
    as_of: &str,
    limit: i64,
    before: &str,
) -> Result<Value, AgentError> {
    get_historical_cases_at(
        &ExpertPaths::repo_default(),
        query,
        as_of,
        limit,
        before,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framework_core_and_sections_are_read_only_context() {
        let core = framework_core();
        assert!(core.contains("七个节点"), "core: {core}");
        let section = framework_section("我为什么做它").unwrap();
        assert_eq!(
            section.get("section").unwrap(),
            &Value::String("我为什么做它".into())
        );
        assert_eq!(
            section.get("source").unwrap(),
            &Value::String("docs/OPPORTUNITY_FRAMEWORK.md".into())
        );
        assert!(section
            .get("content")
            .unwrap()
            .as_str()
            .unwrap()
            .contains("机会成本"));
        let demand = framework_section("需求").unwrap();
        let text = demand.get("content").unwrap().as_str().unwrap();
        assert!(text.starts_with("## 1. 需求"), "{text}");
        assert!(!text.contains("## 2. 使用者"), "{text}");
        assert_eq!(
            framework_section("不存在").unwrap_err().message,
            "未知方法库章节"
        );
    }

    #[test]
    fn trading_framework_and_cases_match_knowledge_files() {
        let framework = get_trading_framework().unwrap();
        assert_eq!(
            framework.get("status").unwrap(),
            &Value::String("success".into())
        );
        assert_eq!(
            framework.get("scope").unwrap(),
            &Value::String("study_only".into())
        );
        assert!(framework.get("protocol").unwrap().is_object());
        let cases = get_historical_cases("", "2026-10-01T00:00:00+00:00", 3, "").unwrap();
        assert_eq!(
            cases.get("status").unwrap(),
            &Value::String("success".into())
        );
        assert!(cases.get("items").unwrap().as_array().unwrap().len() <= 3);
        let bad = get_historical_cases("x", "2026-10-01", 4, "").unwrap_err();
        assert_eq!(bad.message, "案例查询须为至多 200 字符，limit 为 1..3");
        let bad = get_historical_cases("x", "2026-10-01T00:00:00", 1, "").unwrap_err();
        assert_eq!(bad.message, "案例截止时间须含时区");
    }
}
