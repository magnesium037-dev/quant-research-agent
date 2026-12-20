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

use qagent_data::time::{system_now_utc, PyDateTime};
use qagent_llm::pyjson;

use crate::error::AgentError;
use crate::tools::FRAMEWORK_SECTIONS;
use crate::value::{char_len, get, py_str, truncate_chars, truthy};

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
    /// Paths relative to this checkout (`rust/qagent-agent` -> repo root).
    pub fn repo_default() -> Self {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = manifest
            .parent()
            .and_then(Path::parent)
            .unwrap_or(manifest)
            .to_path_buf();
        Self {
            framework: root.join("docs").join("OPPORTUNITY_FRAMEWORK.md"),
            knowledge: root.join("src").join("qagent").join("knowledge"),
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

fn tz_present(text: &str) -> bool {
    // A trailing `Z` or numeric offset (`+HH`, `+HHMM`, `+HH:MM`, optional seconds). The
    // date part's hyphens sit before the time (index < 10), so only a trailing sign counts.
    if text.ends_with('Z') {
        return true;
    }
    let bytes = text.as_bytes();
    let mut sign_index: Option<usize> = None;
    for index in (0..bytes.len()).rev() {
        if bytes[index] == b'+' || bytes[index] == b'-' {
            if index >= 10 {
                sign_index = Some(index);
            }
            break;
        }
    }
    let Some(index) = sign_index else {
        return false;
    };
    let offset = &text[index + 1..];
    let digits = offset.chars().filter(char::is_ascii_digit).count();
    offset.chars().all(|ch| ch.is_ascii_digit() || ch == ':') && matches!(digits, 2 | 4 | 6)
}

fn parse_time(value: Option<&Value>, label: &str) -> Result<PyDateTime, AgentError> {
    let Some(text) = value.and_then(Value::as_str) else {
        return Err(AgentError::value(format!("{label}无效")));
    };
    let length = char_len(text);
    if !(1..=40).contains(&length) {
        return Err(AgentError::value(format!("{label}无效")));
    }
    let replaced = text.replace('Z', "+00:00");
    let parsed =
        PyDateTime::from_iso(&replaced).ok_or_else(|| AgentError::value(format!("{label}无效")))?;
    if full_match(r"\d{4}-\d{2}-\d{2}", text) {
        // A date-only value is UTC midnight (original: `parsed.replace(tzinfo=utc)`).
        return Ok(PyDateTime::new(
            parsed.year,
            parsed.month,
            parsed.day,
            0,
            0,
            0,
            0,
            0,
        ));
    }
    if !tz_present(&replaced) {
        return Err(AgentError::value(format!("{label}须含时区")));
    }
    Ok(parsed.to_offset(0))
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

fn url_field(value: Option<&Value>) -> Result<String, AgentError> {
    let Some(text) = value.and_then(Value::as_str) else {
        return Err(AgentError::value("研究资料 URL 无效"));
    };
    if char_len(text) > 2000 {
        return Err(AgentError::value("研究资料 URL 无效"));
    }
    let parsed = url::Url::parse(text).map_err(|_| AgentError::value("研究资料 URL 无效"))?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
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
    core.trim().to_string()
}

/// `framework_core()` using the repository default path.
pub fn framework_core() -> String {
    framework_core_at(&ExpertPaths::repo_default().framework)
}

fn numbered_heading(line: &str) -> Option<i32> {
    let rest = line.strip_prefix("## ")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    if !rest[digits.len()..].starts_with(". ") {
        return None;
    }
    digits.parse::<i32>().ok()
}

fn section_at(path: &Path, section: &str) -> Result<Value, AgentError> {
    let Some(number) = FRAMEWORK_SECTIONS.iter().position(|name| *name == section) else {
        return Err(AgentError::value("未知方法库章节"));
    };
    let content = if section == "索引" {
        framework_core_at(path)
    } else {
        let raw = fs::read_to_string(path)
            .map_err(|error| AgentError::exception("OSError", format!("{path:?}: {error}")))?;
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
                let next_numbered = numbered_heading(trimmed).is_some();
                let references = trimmed.starts_with("## 参考文献");
                if next_numbered || references {
                    let begin = start.unwrap_or(0);
                    let body = &text[begin..*index];
                    return Ok(framework_section_value(section, body.trim()));
                }
            }
        }
        match start {
            Some(begin) => text[begin..].trim().to_string(),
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
    let title = get(&protocol, "title").cloned().unwrap_or(Value::Null);
    let url = get(&protocol, "reference_url")
        .cloned()
        .unwrap_or(Value::Null);
    let research_date = get(&protocol, "research_date")
        .cloned()
        .unwrap_or(Value::Null);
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
    let rows_value = get(library, "source_records")
        .cloned()
        .unwrap_or(Value::Null);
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
    let parsed_original = PyDateTime::from_iso(&original_text)
        .ok_or_else(|| AgentError::value("证据发布时间无效"))?;
    // A date-only value is UTC; any other naive string would have failed `_time` above.
    let original = if full_match(r"\d{4}-\d{2}-\d{2}", raw_published) || !tz_present(&original_text)
    {
        PyDateTime::new(
            parsed_original.year,
            parsed_original.month,
            parsed_original.day,
            parsed_original.hour,
            parsed_original.minute,
            parsed_original.second,
            parsed_original.microsecond,
            0,
        )
    } else {
        parsed_original
    };
    let available_local = match precision {
        "date" | "day" => {
            let local = PyDateTime::new(
                original.year,
                original.month,
                original.day,
                0,
                0,
                0,
                0,
                original.offset_secs,
            );
            PyDateTime::from_epoch_micros(local.instant_micros() + 86_400_000_000, 0)
        }
        "minute" => {
            let local = PyDateTime::new(
                original.year,
                original.month,
                original.day,
                original.hour,
                original.minute,
                0,
                0,
                original.offset_secs,
            );
            PyDateTime::from_epoch_micros(local.instant_micros() + 60_000_000, 0)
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
            Value::Array(texts_field(map.get("alternatives"), 3)?),
        );
        view.insert(
            "counterevidence".to_string(),
            Value::Array(texts_field(map.get("counterevidence"), 3)?),
        );
        view.insert(
            "risk_checks".to_string(),
            Value::Array(texts_field(map.get("risk_checks"), 3)?),
        );
        view.insert(
            "invalidation".to_string(),
            Value::Array(texts_field(map.get("invalidation"), 3)?),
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
