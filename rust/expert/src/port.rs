//! The Rust port of `src/qagent/expert.py`.
//!
//! Read-only, time-filtered study material; never model training or memory approval.
//! The original reads `src/qagent/knowledge/expert_protocol.json` and `historical_cases.json`,
//! two read-only data files; this crate embeds the same files at build time so the port does not
//! depend on where the repository sits at run time.

#![forbid(unsafe_code)]

mod pinned;

use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

const MAX_FILE_BYTES: usize = 2_000_000;
const MAX_OUTPUT_CHARACTERS: usize = 18_000;
const US_PER_SECOND: i64 = 1_000_000;
const US_PER_MINUTE: i64 = 60 * US_PER_SECOND;
const US_PER_DAY: i64 = 86_400 * US_PER_SECOND;
const PROTOCOL_JSON: &str = include_str!("../data/expert_protocol.json");
const CASES_JSON: &str = include_str!("../data/historical_cases.json");

fn value_error(message: &str) -> String {
    format!("ValueError: {message}")
}

/// Port of `_read_json`: size cap, UTF-8 JSON, and an exact integer `schema_version` of 1.
fn read_json(text: &str, maximum: usize) -> Result<Value, String> {
    if text.len() > maximum {
        return Err(value_error("研究资料超过大小上限"));
    }
    let value: Value =
        serde_json::from_str(text).map_err(|_| value_error("研究资料不是有效 UTF-8 JSON"))?;
    let ok = value
        .as_object()
        .and_then(|o| o.get("schema_version"))
        .is_some_and(|v| matches!(v, Value::Number(n) if n.as_i64() == Some(1)));
    if !ok {
        return Err(value_error("研究资料版本无效"));
    }
    Ok(value)
}

// --- Calendar arithmetic and the ISO-8601 subset `datetime.fromisoformat` accepts here. ---

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        _ => 28,
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    (year + i64::from(month <= 2), month, day)
}

#[derive(Clone, Copy)]
struct TimeParts {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    micro: i64,
    offset: i64,
    has_tz: bool,
    date_only: bool,
    utc: i64,
}

fn digits(bytes: &[u8], at: usize, count: usize) -> Option<i64> {
    if at + count > bytes.len() {
        return None;
    }
    let mut value = 0i64;
    for &byte in &bytes[at..at + count] {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + i64::from(byte - b'0');
    }
    Some(value)
}

/// A fractional second: `.5`, `,5`, `.1234567` (truncated to six digits), attached to the
/// smallest time unit given so far.
fn read_fraction(bytes: &[u8], pos: &mut usize) -> Option<i64> {
    if *pos >= bytes.len() || (bytes[*pos] != b'.' && bytes[*pos] != b',') {
        return Some(0);
    }
    *pos += 1;
    let start = *pos;
    while *pos < bytes.len() && bytes[*pos].is_ascii_digit() {
        *pos += 1;
    }
    if *pos == start {
        return None;
    }
    let mut micro = 0i64;
    for (index, &byte) in bytes[start..*pos].iter().enumerate() {
        if index < 6 {
            micro = micro * 10 + i64::from(byte - b'0');
        }
    }
    Some(micro * 10i64.pow((6u32).saturating_sub((*pos - start) as u32)))
}

fn parse_iso_time(value: &str) -> Option<TimeParts> {
    let b = value.as_bytes();
    if b.len() < 8 || !b.is_ascii() {
        return None;
    }
    let (year, month, day, mut pos, extended) = if b.len() >= 10 && b[4] == b'-' && b[7] == b'-' {
        (
            digits(b, 0, 4)?,
            digits(b, 5, 2)?,
            digits(b, 8, 2)?,
            10,
            true,
        )
    } else {
        (
            digits(b, 0, 4)?,
            digits(b, 4, 2)?,
            digits(b, 6, 2)?,
            8,
            false,
        )
    };
    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
    {
        return None;
    }
    let mut out = TimeParts {
        year,
        month,
        day,
        hour: 0,
        minute: 0,
        second: 0,
        micro: 0,
        offset: 0,
        has_tz: false,
        date_only: extended && b.len() == 10,
        utc: 0,
    };
    if pos == b.len() {
        out.utc = days_from_civil(year, month, day) * US_PER_DAY;
        return Some(out);
    }
    // `fromisoformat` takes any single non-digit character between date and time.
    if b[pos].is_ascii_digit() {
        return None;
    }
    pos += 1;
    out.hour = digits(b, pos, 2)?;
    if out.hour > 23 {
        return None;
    }
    pos += 2;
    let mut ext = false;
    if pos < b.len() {
        if b[pos] == b':' {
            ext = true;
            out.minute = digits(b, pos + 1, 2)?;
            pos += 3;
        } else if let Some(v) = digits(b, pos, 2) {
            out.minute = v;
            pos += 2;
        }
        if out.minute > 59 {
            return None;
        }
    }
    if ext {
        if pos < b.len() && b[pos] == b':' {
            out.second = digits(b, pos + 1, 2)?;
            pos += 3;
        }
    } else if let Some(v) = digits(b, pos, 2) {
        out.second = v;
        pos += 2;
    }
    if out.second > 59 {
        return None;
    }
    out.micro = read_fraction(b, &mut pos)?;
    if pos < b.len() {
        if b[pos] == b'Z' {
            pos += 1;
            out.has_tz = true;
        } else if b[pos] == b'+' || b[pos] == b'-' {
            let neg = b[pos] == b'-';
            pos += 1;
            let hours = digits(b, pos, 2)?;
            pos += 2;
            let (mut minutes, mut seconds) = (0i64, 0i64);
            if pos < b.len() && b[pos] == b':' {
                minutes = digits(b, pos + 1, 2)?;
                pos += 3;
                if pos < b.len() && b[pos] == b':' {
                    seconds = digits(b, pos + 1, 2)?;
                    pos += 3;
                }
            } else if let Some(v) = digits(b, pos, 2) {
                minutes = v;
                pos += 2;
            }
            if pos != b.len() || hours > 23 || minutes > 59 || seconds > 59 {
                return None;
            }
            let total = hours * 3600 + minutes * 60 + seconds;
            if total >= 86_400 {
                return None;
            }
            out.offset = if neg { -total } else { total };
            out.has_tz = true;
        }
    }
    if pos != b.len() {
        return None;
    }
    out.utc = days_from_civil(year, month, day) * US_PER_DAY
        + out.hour * 3_600_000_000
        + out.minute * US_PER_MINUTE
        + out.second * US_PER_SECOND
        + out.micro
        - out.offset * US_PER_SECOND;
    Some(out)
}

/// Python `datetime.isoformat()` for a UTC instant, including `+00:00`.
fn format_iso_utc(utc: i64) -> String {
    let days = utc.div_euclid(US_PER_DAY);
    let rem = utc.rem_euclid(US_PER_DAY);
    let (y, m, d) = civil_from_days(days);
    let secs = rem / US_PER_SECOND;
    let micro = rem % US_PER_SECOND;
    let mut out = format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    );
    if micro != 0 {
        out.push_str(&format!(".{micro:06}"));
    }
    out.push_str("+00:00");
    out
}

/// `datetime.now(timezone.utc)` in microseconds, following the pinned clock while recording.
fn now_utc_micros() -> i64 {
    if std::env::var("RUST_ANYTHING_NOW_MS").is_ok() {
        return (pinned::now_ms() * 1000.0).round() as i64;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as i64)
}

fn time_str(text: &str, label: &str) -> Result<TimeParts, String> {
    let bad = || value_error(&format!("{label}无效"));
    if !(1..=40).contains(&text.chars().count()) {
        return Err(bad());
    }
    let parsed = parse_iso_time(text).ok_or_else(bad)?;
    if !parsed.has_tz && !parsed.date_only {
        return Err(value_error(&format!("{label}须含时区")));
    }
    Ok(parsed)
}

fn time_value(value: Option<&Value>, label: &str) -> Result<TimeParts, String> {
    let Some(Value::String(text)) = value else {
        return Err(value_error(&format!("{label}无效")));
    };
    time_str(text, label)
}

// --- Data-shape helpers. ---

fn identifier(value: &Value) -> Result<String, String> {
    let bad = || value_error("案例或来源 ID 无效");
    let Value::String(text) = value else {
        return Err(bad());
    };
    let mut chars = text.chars();
    let first = chars.next().ok_or_else(bad)?;
    if !first.is_ascii_alphanumeric()
        || text.chars().count() > 100
        || !chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
    {
        return Err(bad());
    }
    Ok(text.clone())
}

/// `_text`: a string cut to `maximum` code points; any other type is an error.
fn text(value: &Value, maximum: usize) -> Result<String, String> {
    match value {
        Value::String(raw) => Ok(raw.chars().take(maximum).collect()),
        _ => Err(value_error("研究资料文本无效")),
    }
}

/// `_texts`: at most 30 string items, the first `maximum` kept at 350 code points each.
fn texts(value: &Value, maximum: usize) -> Result<Vec<Value>, String> {
    let bad = || value_error("研究资料列表无效");
    let Value::Array(items) = value else {
        return Err(bad());
    };
    if items.len() > 30 {
        return Err(bad());
    }
    items
        .iter()
        .take(maximum)
        .map(|item| text(item, 350).map(Value::String))
        .collect()
}

/// The checks `_url` makes through `urllib.parse.urlsplit`: http(s), no userinfo, a hostname.
fn url_ok(value: Option<&Value>) -> Result<(), String> {
    let bad = || value_error("研究资料 URL 无效");
    let Some(Value::String(url)) = value else {
        return Err(bad());
    };
    if url.chars().count() > 2000 {
        return Err(bad());
    }
    let Some((scheme, rest)) = url.split_once(':') else {
        return Err(bad());
    };
    let mut scheme_chars = scheme.chars();
    let valid_scheme = scheme_chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme_chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !valid_scheme
        || !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
    {
        return Err(bad());
    }
    let Some(rest) = rest.strip_prefix("//") else {
        return Err(bad());
    };
    let netloc = rest.split(['/', '?', '#']).next().unwrap_or("");
    let (userinfo, hostport) = netloc
        .rsplit_once('@')
        .map_or((None, netloc), |(u, h)| (Some(u), h));
    if let Some(info) = userinfo {
        let (name, password) = info.split_once(':').unwrap_or((info, ""));
        if !name.is_empty() || !password.is_empty() {
            return Err(bad());
        }
    }
    let host = if let Some(rest) = hostport.strip_prefix('[') {
        let Some(end) = rest.find(']') else {
            return Err("ValueError: Invalid IPv6 URL".to_string());
        };
        let tail = &rest[end + 1..];
        if !(tail.is_empty() || tail.starts_with(':')) {
            return Err(bad());
        }
        &rest[..end]
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    if host.is_empty() { Err(bad()) } else { Ok(()) }
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

// --- Query terms and Python-compatible JSON length. ---

/// `_terms`: lower-cased ASCII alnum runs of 2+, CJK runs, and bigrams of long CJK runs.
fn terms(query: &str) -> HashSet<String> {
    let chars: Vec<char> = query.to_lowercase().chars().collect();
    let mut set: HashSet<String> = HashSet::new();
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            let start = index;
            while index < chars.len()
                && (chars[index].is_ascii_lowercase() || chars[index].is_ascii_digit())
            {
                index += 1;
            }
            if index - start >= 2 {
                set.insert(chars[start..index].iter().collect());
            }
        } else if ('\u{4e00}'..='\u{9fff}').contains(&ch) {
            let start = index;
            while index < chars.len() && ('\u{4e00}'..='\u{9fff}').contains(&chars[index]) {
                index += 1;
            }
            set.insert(chars[start..index].iter().collect());
        } else {
            index += 1;
        }
    }
    let snapshot: Vec<String> = set.iter().cloned().collect();
    for term in snapshot {
        let term_chars: Vec<char> = term.chars().collect();
        if term_chars.len() > 2
            && term_chars
                .iter()
                .all(|ch| ('\u{4e00}'..='\u{9fff}').contains(ch))
        {
            for pair in term_chars.windows(2) {
                set.insert(pair.iter().collect());
            }
        }
    }
    set
}

/// `len(json.dumps(value, ensure_ascii=False))`, so the output cap counts the same characters.
fn python_json_len(value: &Value) -> usize {
    match value {
        Value::Null => 4,
        Value::Bool(true) => 4,
        Value::Bool(false) => 5,
        Value::Number(number) => number.to_string().chars().count(),
        Value::String(text) => py_string_len(text),
        Value::Array(items) => {
            2 + items.iter().map(python_json_len).sum::<usize>() + 2 * items.len().saturating_sub(1)
        }
        Value::Object(map) => {
            let inner: usize = map
                .iter()
                .map(|(k, v)| py_string_len(k) + 2 + python_json_len(v))
                .sum();
            2 + inner + 2 * map.len().saturating_sub(1)
        }
    }
}

fn py_string_len(text: &str) -> usize {
    let mut length = 2usize;
    for ch in text.chars() {
        length += match ch {
            '"' | '\\' | '\u{08}' | '\u{0c}' | '\n' | '\r' | '\t' => 2,
            ch if (ch as u32) < 0x20 => 6,
            _ => 1,
        };
    }
    length
}

// --- `_sources` and `_evidence`. ---

fn sources(value: &Value) -> Result<HashMap<String, Value>, String> {
    let mut rows: Vec<Value> = Vec::new();
    match value.get("source_records") {
        None => {}
        Some(Value::Object(object)) => {
            for (key, row) in object {
                let Some(map) = row.as_object() else {
                    return Err(value_error("来源记录无效"));
                };
                let mut merged = map.clone();
                merged.insert("id".to_string(), Value::String(key.clone()));
                rows.push(Value::Object(merged));
            }
        }
        Some(Value::Array(items)) if items.len() <= 1000 => rows = items.clone(),
        Some(_) => return Err(value_error("来源记录数量无效")),
    }
    if rows.len() > 1000 {
        return Err(value_error("来源记录数量无效"));
    }
    let mut result: HashMap<String, Value> = HashMap::new();
    for row in rows {
        let Some(object) = row.as_object() else {
            return Err(value_error("来源记录无效"));
        };
        let identifier = identifier(
            object
                .get("id")
                .or_else(|| object.get("source_id"))
                .unwrap_or(&Value::Null),
        )?;
        if result.contains_key(&identifier) {
            return Err(value_error("来源 ID 重复"));
        }
        url_ok(object.get("url"))?;
        result.insert(identifier, row);
    }
    Ok(result)
}

fn evidence(
    row: &Value,
    records: &HashMap<String, Value>,
    cutoff: i64,
    decision_at: i64,
) -> Result<Option<Value>, String> {
    let Some(object) = row.as_object() else {
        return Err(value_error("证据记录无效"));
    };
    let source_id = identifier(object.get("source_id").unwrap_or(&Value::Null))?;
    let Some(record) = records.get(&source_id) else {
        return Err(value_error("案例引用了未登记来源"));
    };
    let Some(record_object) = record.as_object() else {
        return Err(value_error("来源记录无效"));
    };
    let Some(Value::String(url)) = object.get("url") else {
        return Err(value_error("研究资料 URL 无效"));
    };
    url_ok(object.get("url"))?;
    if record_object.get("url").and_then(Value::as_str) != Some(url.as_str()) {
        return Err(value_error("证据与来源 URL 不一致"));
    }
    let published = time_value(object.get("published_at"), "证据发布时间")?;
    let precision = match object.get("published_at_precision") {
        Some(Value::String(text))
            if matches!(text.as_str(), "date" | "day" | "second" | "minute") =>
        {
            text.as_str()
        }
        _ => return Err(value_error("证据时间精度无效")),
    };
    let source_published = time_value(record_object.get("published_at"), "来源发布时间")?;
    let precision_ok = match record_object.get("published_at_precision") {
        Some(Value::String(source)) => {
            precision.replace("day", "date") == source.replace("day", "date")
        }
        _ => false,
    };
    if published.utc != source_published.utc || !precision_ok {
        return Err(value_error("证据与来源发布时间不一致"));
    }
    // Finish the imprecise period in its original timezone, then convert to UTC. Converting a
    // +08 date to UTC first would reveal it during that same local day.
    let mut available = match precision {
        "date" | "day" => {
            (days_from_civil(published.year, published.month, published.day) + 1) * US_PER_DAY
                - published.offset * US_PER_SECOND
        }
        "minute" => {
            days_from_civil(published.year, published.month, published.day) * US_PER_DAY
                + published.hour * 3_600_000_000
                + published.minute * US_PER_MINUTE
                + US_PER_MINUTE
                - published.offset * US_PER_SECOND
        }
        _ => published.utc,
    };
    for item in [record, row] {
        if let Some(value) = item.get("available_at").filter(|v| is_truthy(v)) {
            available = available.max(time_value(Some(value), "证据可得时间")?.utc);
        }
    }
    if available > cutoff || available > decision_at {
        return Ok(None);
    }
    let empty = Value::String(String::new());
    let title_default = Value::String(source_id.clone());
    Ok(Some(json!({
        "source_id": source_id,
        "url": url,
        "published_at": object.get("published_at").cloned().unwrap_or(Value::Null),
        "published_at_precision": precision,
        "available_at": format_iso_utc(available),
        "summary": text(object.get("summary").unwrap_or(&Value::Null), 600)?,
        "title": text(record_object.get("title").unwrap_or(&title_default), 200)?,
        "publisher": text(record_object.get("publisher").unwrap_or(&empty), 150)?,
        "fetched_at": text(record_object.get("fetched_at").unwrap_or(&empty), 40)?,
        "content_status": text(record_object.get("content_status").unwrap_or(&Value::String("historical_reconstruction".to_string())), 100)?,
        "locator": text(object.get("locator").or_else(|| record_object.get("locator")).unwrap_or(&empty), 200)?,
    })))
}

// --- Exported functions. ---

/// Return the versioned protocol as tool data, never executable instructions.
pub fn get_trading_framework() -> Result<Value, String> {
    let protocol = read_json(PROTOCOL_JSON, 32_000)?;
    let key = |name: &str| {
        protocol
            .get(name)
            .cloned()
            .ok_or_else(|| format!("KeyError: '{name}'"))
    };
    let item = json!({
        "title": key("title")?,
        "url": key("reference_url")?,
        "source_type": "research_method",
        "content_status": "hypothesis",
        "published_at": key("research_date")?,
    });
    Ok(json!({
        "status": "success",
        "source": "qagent versioned expert study protocol",
        "scope": "study_only",
        "automatic_memory": false,
        "protocol": protocol,
        "items": [item],
    }))
}

/// Select at most three input-only reconstructions, with an optional strict cutoff.
///
/// `before` is supplied only by the trusted paper entry point, never by the model.
/// Outcome, evaluation labels, arbitrary provenance and unseen sources are excluded.
pub fn get_historical_cases(
    query: Option<String>,
    as_of: Option<String>,
    limit: Option<Value>,
    before: Option<String>,
) -> Result<Value, String> {
    // The generated binding defaults query/as_of/before to `Some("")`, so None is an explicit
    // non-string (or None) argument. `limit` defaults to None; the original's default is 3.
    // Booleans, floats and strings arrive as non-integer JSON values and fail `type(limit) is int`.
    let query_text: &str = match &query {
        Some(text) => text.as_str(),
        None => return Err(value_error("案例查询须为至多 200 字符，limit 为 1..3")),
    };
    let limit_value = match &limit {
        None => Some(3),
        Some(Value::Number(number)) => number.as_i64(),
        _ => None,
    };
    if query_text.chars().count() > 200
        || !limit_value.is_some_and(|value| (1..=3).contains(&value))
    {
        return Err(value_error("案例查询须为至多 200 字符，limit 为 1..3"));
    }
    let limit_count = limit_value.unwrap_or(3) as usize;

    let cutoff = match &as_of {
        Some(text) if !text.is_empty() => time_str(text, "案例截止时间")?.utc,
        _ => now_utc_micros(),
    };
    let strict_cutoff = match &before {
        Some(text) if !text.is_empty() => Some(time_str(text, "训练案例截止时间")?.utc),
        _ => None,
    };
    let library = read_json(CASES_JSON, MAX_FILE_BYTES)?;
    let records = sources(&library)?;
    let Some(rows) = library.get("cases").and_then(Value::as_array) else {
        return Err(value_error("案例数量无效"));
    };
    if rows.len() > 500 {
        return Err(value_error("案例数量无效"));
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut candidates: Vec<(usize, i64, String, Value)> = Vec::new();
    let query_terms = terms(query_text);
    for row in rows {
        let Some(object) = row.as_object() else {
            return Err(value_error("案例记录无效"));
        };
        let identifier = identifier(object.get("id").unwrap_or(&Value::Null))?;
        if !seen.insert(identifier.clone()) {
            return Err(value_error("案例 ID 重复"));
        }
        let decision_at = time_value(object.get("decision_at"), "案例决策时间")?;
        let provenance: Map<String, Value> = match object.get("provenance") {
            Some(Value::Object(map)) => map.clone(),
            Some(value) if is_truthy(value) => return Err(value_error("案例 provenance 无效")),
            _ => Map::new(),
        };
        let split = object
            .get("split")
            .or_else(|| provenance.get("split"))
            .cloned()
            .unwrap_or_else(|| Value::String("study".to_string()));
        if !matches!(&split, Value::String(name) if matches!(name.as_str(), "study" | "train" | "retrieval"))
        {
            continue;
        }
        if decision_at.utc > cutoff || strict_cutoff.is_some_and(|strict| decision_at.utc >= strict)
        {
            continue;
        }
        if !matches!(
            object.get("historical_reconstruction"),
            Some(Value::Bool(true))
        ) {
            continue;
        }
        let raw_evidence = match object.get("evidence") {
            Some(Value::Array(items)) if (1..=20).contains(&items.len()) => items,
            _ => return Err(value_error("案例证据数量无效")),
        };
        let mut kept: Vec<Value> = Vec::new();
        for item in raw_evidence {
            if let Some(view) = evidence(item, &records, cutoff, decision_at.utc)? {
                kept.push(view);
            }
        }
        // A partially filtered case can have a rationale based on unavailable evidence.
        if kept.len() != raw_evidence.len() {
            continue;
        }
        let symbols = match object.get("symbols") {
            None => Vec::new(),
            Some(Value::Array(items)) if items.len() <= 20 => items
                .iter()
                .map(|item| match item {
                    Value::String(text) if text.chars().count() <= 32 => {
                        Ok(Value::String(text.clone()))
                    }
                    _ => Err(value_error("案例标的无效")),
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => return Err(value_error("案例标的无效")),
        };
        let empty_options = Value::Array(Vec::new());
        let decision_at_text = object.get("decision_at").cloned().unwrap_or(Value::Null);
        let Some(first_url) = kept.first().and_then(|item| item.get("url")).cloned() else {
            // INFALLIBLE: raw evidence holds at least one item and none was filtered here.
            continue;
        };
        let view = json!({
            "id": identifier.clone(),
            "title": text(object.get("title").unwrap_or(&Value::Null), 200)?,
            "decision_at": decision_at_text,
            "symbols": symbols,
            "evidence": kept.iter().take(3).cloned().collect::<Vec<_>>(),
            "decision_summary": text(object.get("decision_summary").unwrap_or(&Value::Null), 650)?,
            "alternatives": texts(object.get("alternatives").unwrap_or(&empty_options), 3)?,
            "counterevidence": texts(object.get("counterevidence").unwrap_or(&empty_options), 3)?,
            "risk_checks": texts(object.get("risk_checks").unwrap_or(&empty_options), 3)?,
            "invalidation": texts(object.get("invalidation").unwrap_or(&empty_options), 3)?,
            "historical_reconstruction": true,
            "scope": "study_only",
            "automatic_memory": false,
            "pit_archive_verified": matches!(provenance.get("pit_archive_verified"), Some(Value::Bool(true))),
            "url": first_url,
            "published_at": decision_at_text,
            "source_type": "historical_study",
            "content_status": "reconstructed_decision_inputs",
        });
        let search = serde_json::to_string(&view)
            .map(|text| text.to_lowercase())
            .unwrap_or_default();
        let score = query_terms
            .iter()
            .filter(|term| search.contains(term.as_str()))
            .count();
        if !query_terms.is_empty() && score == 0 {
            continue;
        }
        candidates.push((score, decision_at.utc, identifier, view));
    }
    // Python: `candidates.sort(key=lambda item: (-item[0], -item[1].timestamp(), item[2]))`.
    candidates.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| (right.1 as f64).total_cmp(&(left.1 as f64)))
            .then_with(|| left.2.cmp(&right.2))
    });
    let mut result = json!({
        "status": "success",
        "source": "qagent versioned historical study library",
        "as_of": format_iso_utc(cutoff),
        "training_before": match &before {
            Some(text) if !text.is_empty() => Value::String(text.clone()),
            _ => Value::Null,
        },
        "scope": "study_only",
        "automatic_memory": false,
        "outcomes_excluded": true,
        "items": [],
    });
    for (_, _, _, view) in candidates.into_iter().take(limit_count) {
        if let Some(items) = result.get_mut("items").and_then(Value::as_array_mut) {
            items.push(view);
        }
        if python_json_len(&result) > MAX_OUTPUT_CHARACTERS {
            if let Some(items) = result.get_mut("items").and_then(Value::as_array_mut) {
                items.pop();
            }
            break;
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_python_times() {
        let date = parse_iso_time("2020-01-05").expect("date");
        assert!(date.date_only && !date.has_tz);
        assert_eq!(format_iso_utc(date.utc), "2020-01-05T00:00:00+00:00");
        let offset = parse_iso_time("2020-01-01T00:00:00+08:00").expect("offset");
        assert_eq!(format_iso_utc(offset.utc), "2019-12-31T16:00:00+00:00");
        assert_eq!(
            format_iso_utc(parse_iso_time("2020-01-01 12:30:45,5").expect("frac").utc),
            "2020-01-01T12:30:45.500000+00:00"
        );
        assert!(
            parse_iso_time("2020-02-30").is_none()
                && parse_iso_time("2020-01-01T24:00:00").is_none()
        );
        assert!(parse_iso_time("2020-01-01T12:30:45+24:00").is_none());
        assert!(parse_iso_time("2020-01-01T12:30:45z").is_none());
    }

    #[test]
    fn terms_match_the_python_tokenizer() {
        let set = terms("流动性 压力 UNSEEN_PHRASE Abc");
        assert!(set.contains("流动性") && set.contains("流动") && set.contains("动性"));
        assert!(set.contains("unseen") && set.contains("phrase") && set.contains("abc"));
        assert!(!set.contains("a") && !set.contains("ab") && terms("a.b.c").is_empty());
    }

    #[test]
    fn identifiers_texts_and_urls_fail_closed() {
        assert_eq!(identifier(&json!("hist_001")).expect("ok"), "hist_001");
        assert!(identifier(&json!("../../secret")).is_err() && identifier(&json!("-bad")).is_err());
        assert!(identifier(&json!("a".repeat(101))).is_err() && identifier(&Value::Null).is_err());
        assert_eq!(text(&json!("abcdef"), 3).expect("slice"), "abc");
        assert!(text(&json!(5), 3).is_err() && texts(&json!("x"), 3).is_err());
        assert!(
            texts(&json!(vec!["x"; 31]), 3).is_err()
                && texts(&json!([]), 3).expect("empty").is_empty()
        );
        assert!(
            url_ok(Some(&json!("https://example.org/a"))).is_ok()
                && url_ok(Some(&json!("HTTP://Example.ORG/a"))).is_ok()
        );
        assert!(url_ok(Some(&json!("ftp://example.org/a"))).is_err());
        assert!(
            url_ok(Some(&json!("https://user:pass@example.org/a"))).is_err()
                && url_ok(Some(&json!("https:///a"))).is_err()
        );
    }

    #[test]
    fn json_length_counts_python_separators() {
        assert_eq!(python_json_len(&json!({"a": [1, true], "b": "é\n"})), 28);
    }
}
