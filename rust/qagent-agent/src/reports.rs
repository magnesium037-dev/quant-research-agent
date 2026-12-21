//! Report rendering and source/citation registration from `agent.py`:
//! `add_sources`, `experiment_summary`, `model_tool_payload`, `route_intent`,
//! `parse_sections`, `render_report`, `render_action_report`, `render_paper_report`,
//! `_append_pending_memories`.
//!
//! Everything is exact Python text: headings, separators, failure wording, citation
//! validation, `{:.3f}` / `{:.2%}` formatting and `encoded`/`clean` projections.

use regex::Regex;
use serde_json::{Map, Value};

use qagent_llm::pyjson;
use qagent_llm::Redactor;
use qagent_planning::number::{py_g_f64, py_str_value, py_truthy};

use crate::error::AgentError;
use crate::tools::SECTIONS;
use crate::value::{
    char_len, clean, encoded, get, py_eq, py_str, py_strip, py_type_name, title_text,
    truncate_chars, truthy,
};

/// Citation table: `S1 -> source record` in insertion order.
pub type Sources = Map<String, Value>;

/// Failure entries are normally strings, but Python can append a raw value (e.g.
/// `failures.append(payload["reason"])` with `reason=None`). Encode such values in the
/// `Vec<String>` failure list until report rendering applies Python's exact semantics:
/// f-string `str()` in `render_report`, but `"- " + item` TypeError in action/paper tails.
pub const RAW_FAILURE_PREFIX: &str = "\u{0}raw:";

pub fn encode_raw_failure(value: &Value) -> String {
    format!(
        "{RAW_FAILURE_PREFIX}{}",
        pyjson::dumps(value, &pyjson::DumpOptions::compact())
            .unwrap_or_else(|_| "null".to_string())
    )
}

fn raw_failure(item: &str) -> Option<Value> {
    item.strip_prefix(RAW_FAILURE_PREFIX)
        .and_then(|rest| pyjson::loads(rest).ok())
}

fn key_error(key: &str) -> AgentError {
    let mut message = String::from("'");
    for ch in key.chars() {
        match ch {
            '\'' => message.push_str("\\'"),
            '\\' => message.push_str("\\\\"),
            '\n' => message.push_str("\\n"),
            '\r' => message.push_str("\\r"),
            '\t' => message.push_str("\\t"),
            _ => message.push(ch),
        }
    }
    message.push('\'');
    AgentError::exception("KeyError", message)
}

fn require<'a>(value: &'a Value, key: &str) -> Result<&'a Value, AgentError> {
    get(value, key).ok_or_else(|| key_error(key))
}

fn attr_error(value: &Value, attribute: &str) -> AgentError {
    AgentError::exception(
        "AttributeError",
        format!(
            "'{}' object has no attribute '{}'",
            py_type_name(value),
            attribute
        ),
    )
}

fn type_error(message: impl Into<String>) -> AgentError {
    AgentError::exception("TypeError", message)
}

/// Python `value["key"]` on a non-dict: list/str have specific messages.
fn subscript_error(value: &Value) -> AgentError {
    match value {
        Value::Array(_) => type_error("list indices must be integers or slices, not str"),
        Value::String(_) => type_error("string indices must be integers, not 'str'"),
        other => type_error(format!(
            "'{}' object is not subscriptable",
            py_type_name(other)
        )),
    }
}

/// Python `for item in value: item["key"]` when `value` is a truthy non-list:
/// dict/str iterate keys/characters (strings then fail subscripting), other types are not
/// iterable.
fn iter_subscript_error(value: &Value) -> AgentError {
    match value {
        Value::Object(map) if !map.is_empty() => {
            type_error("string indices must be integers, not 'str'")
        }
        Value::String(text) if !text.is_empty() => {
            type_error("string indices must be integers, not 'str'")
        }
        other => type_error(format!("'{}' object is not iterable", py_type_name(other))),
    }
}

fn value_error(message: impl Into<String>) -> AgentError {
    AgentError::value(message)
}

fn find_citations(text: &str) -> Vec<String> {
    let regex = Regex::new(r"\[(S\d+)\]").expect("static regex");
    regex
        .captures_iter(text)
        .filter_map(|caps| caps.get(1).map(|m| m.as_str().to_string()))
        .collect()
}

fn has_url(text: &str) -> bool {
    Regex::new(r"https?://")
        .expect("static regex")
        .is_match(text)
}

fn invalid_citations(text: &str, sources: &Sources) -> bool {
    find_citations(text)
        .iter()
        .any(|citation| !sources.contains_key(citation))
}

// ---------------------------------------------------------------------------
// add_sources / experiment_summary / model_tool_payload
// ---------------------------------------------------------------------------

const SOURCE_KEYS: [&str; 12] = [
    "title",
    "url",
    "source_type",
    "published_at",
    "content_status",
    "page",
    "paragraph",
    "id",
    "decision_at",
    "historical_reconstruction",
    "evidence",
    "scope",
];

/// `add_sources(payload, sources, tool="", arguments=None)`.
///
/// Only fetched source envelopes mint citations; memory/history never do. Each citation
/// records the tool and request that produced it. Payload key order is preserved.
pub fn add_sources(
    payload: &Value,
    sources: &mut Sources,
    redactor: &Redactor,
    tool: &str,
    arguments: Option<&Value>,
) -> Result<Value, AgentError> {
    let payload = clean(payload, redactor)?;
    let Value::Object(mut map) = payload else {
        return Ok(payload);
    };
    // `items = payload.get("items", payload.get("data", []))`: a dict/str iterates keys or
    // characters (none are dicts, so no citations and the payload stays untouched); only an
    // actual list is mutated and written back.
    let items_key = if map.contains_key("items") {
        "items"
    } else if map.contains_key("data") {
        "data"
    } else {
        ""
    };
    let items_value = if items_key.is_empty() {
        Value::Array(Vec::new())
    } else {
        map.get(items_key).cloned().unwrap_or(Value::Null)
    };
    let Some(items) = items_value.as_array().cloned() else {
        return match items_value {
            Value::Object(_) | Value::String(_) => Ok(Value::Object(map)),
            other => Err(type_error(format!(
                "'{}' object is not iterable",
                py_type_name(&other)
            ))),
        };
    };
    let requested: Option<Value> = match arguments {
        None => None,
        Some(Value::Object(args)) => {
            let symbols = args.get("symbols").filter(|v| truthy(v));
            let symbol = args.get("symbol").filter(|v| truthy(v));
            symbols.or(symbol).cloned()
        }
        Some(other) if truthy(other) => return Err(attr_error(other, "get")),
        Some(_) => None,
    };
    let mut new_items: Vec<Value> = Vec::new();
    for item in &items {
        let Value::Object(mut item_map) = item.clone() else {
            new_items.push(item.clone());
            continue;
        };
        let source_id = format!("S{}", sources.len() + 1);
        item_map.insert(
            "citation".to_string(),
            Value::String(format!("[{source_id}]")),
        );
        let mut record = Map::new();
        for key in SOURCE_KEYS {
            record.insert(
                key.to_string(),
                item_map.get(key).cloned().unwrap_or(Value::Null),
            );
        }
        record.insert(
            "source".to_string(),
            map.get("source").cloned().unwrap_or(Value::Null),
        );
        record.insert(
            "fetched_at".to_string(),
            map.get("fetched_at").cloned().unwrap_or(Value::Null),
        );
        record.insert("tool".to_string(), Value::String(tool.to_string()));
        record.insert(
            "request".to_string(),
            requested.clone().unwrap_or(Value::Null),
        );
        sources.insert(source_id, Value::Object(record));
        new_items.push(Value::Object(item_map));
    }
    if !items_key.is_empty() {
        map.insert(items_key.to_string(), Value::Array(new_items));
    }
    Ok(Value::Object(map))
}

/// `experiment_summary(result)`: drop `details` while keeping every other key in order.
pub fn experiment_summary(result: &Value) -> Result<Value, AgentError> {
    let Some(map) = result.as_object() else {
        return Err(attr_error(result, "items"));
    };
    let mut out = Map::new();
    for (key, value) in map {
        if key != "details" {
            out.insert(key.clone(), value.clone());
        }
    }
    Ok(Value::Object(out))
}

/// Payload item keys in the original order.
const PAYLOAD_KEYS: [&str; 25] = [
    "rank",
    "symbol",
    "name",
    "underlying",
    "latest_price",
    "change_pct",
    "volume",
    "provider_discount_rate",
    "return_20d",
    "return_60d",
    "score",
    "eligible",
    "signal_date",
    "target_weight",
    "price_change",
    "reference_price",
    "quote_time",
    "market_date",
    "data_date",
    "title",
    "published_at",
    "content_status",
    "source_type",
    "url",
    "data_quality",
];

/// `model_tool_payload(name, payload)`: structured, bounded tool context for the model.
pub fn model_tool_payload_value(name: &Value, payload: &Value) -> Result<Value, AgentError> {
    // Python: `name == "run_backtest"` / membership are safe for any JSON value, then
    // `name.startswith("episode_")` raises AttributeError for non-strings (None/int/...).
    let Some(name_text) = name.as_str() else {
        return Err(AgentError::exception(
            "AttributeError",
            format!(
                "'{}' object has no attribute 'startswith'",
                py_type_name(name)
            ),
        ));
    };
    let name = name_text;
    let mut payload = payload.clone();
    if name == "run_backtest" {
        payload = experiment_summary(&payload)?;
    }
    if name == "get_trading_framework"
        || name == "get_historical_cases"
        || name.starts_with("episode_")
    {
        return Ok(payload);
    }
    let Some(map) = payload.as_object() else {
        return Ok(payload);
    };
    let items_value = match map.get("items") {
        Some(value) => Some(value.clone()),
        None => map.get("data").cloned(),
    };
    let Some(Value::Array(items)) = items_value else {
        return Ok(payload);
    };
    let mut compact: Vec<Value> = Vec::new();
    for item in &items {
        let Some(item_map) = item.as_object() else {
            continue;
        };
        let mut row = Map::new();
        for key in PAYLOAD_KEYS {
            if let Some(value) = item_map.get(key) {
                row.insert(key.to_string(), value.clone());
            }
        }
        if let Some(content) = item_map.get("content") {
            row.insert(
                "content".to_string(),
                Value::String(truncate_chars(&py_str(content), 500)),
            );
        }
        compact.push(Value::Object(row));
    }
    let mut result = Map::new();
    for (key, value) in map {
        if key != "items" && key != "data" {
            result.insert(key.clone(), value.clone());
        }
    }
    result.insert("data".to_string(), Value::Array(compact));
    result.insert("item_count".to_string(), Value::Number(items.len().into()));
    Ok(Value::Object(result))
}

/// `model_tool_payload(name, payload)` for a string tool name.
pub fn model_tool_payload(name: &str, payload: &Value) -> Result<Value, AgentError> {
    model_tool_payload_value(&Value::String(name.to_string()), payload)
}

// ---------------------------------------------------------------------------
// route_intent
// ---------------------------------------------------------------------------

fn has_any(question: &str, pattern: &str) -> bool {
    Regex::new(pattern)
        .map(|regex| regex.is_match(question))
        .unwrap_or(false)
}

pub fn route_intent_value(question: &str) -> Value {
    let (intent, instruction) = if has_any(
        question,
        r"上次建议|上次方案|复盘方案|建议后来|方案复盘",
    ) {
        (
            "plan_review",
            "用 review_plan 读取用户指定的运行；缺少ID可用 list_runs 查找。不能推断已成交或实际收益。",
        )
    } else if has_any(
        question,
        r"调仓|持仓怎么|持仓如何|减仓|加仓|怎么配|买卖清单",
    ) {
        (
            "rebalance_plan",
            "直接调用 plan_rebalance；使用入口提供的当前持仓，缺少持仓仍给目标组合并说明 /portfolio 输入方式。",
        )
    } else if has_any(
        question,
        r"底层|看什么|看哪只|选哪只|强势|趋势|动量|买什么|怎么买|该买|选什么",
    ) {
        (
            "momentum_selection",
            "直接调用 plan_rebalance 使用固定候选池形成明确建议；screen_etfs 是同策略观察入口。不要要求先给代码，不改用泛新闻，不改写程序排名。",
        )
    } else if has_any(question, r"新闻|事件|消息|公告|研报") {
        (
            "information_research",
            "使用新闻、公告或研报工具，并保留来源和发布时间。",
        )
    } else if has_any(question, r"回测|策略|收益|回撤|换手") {
        (
            "backtest",
            "使用固定 Python 回测工具，不接受模型自写策略或指标。",
        )
    } else {
        (
            "general",
            "先直接回答或澄清问题，不为介绍能力而调用数据工具。",
        )
    };
    let mut map = Map::new();
    map.insert("intent".to_string(), Value::String(intent.to_string()));
    map.insert(
        "instruction".to_string(),
        Value::String(instruction.to_string()),
    );
    Value::Object(map)
}

/// `route_intent(question)`.
pub fn route_intent(question: &str) -> Value {
    route_intent_value(question)
}

// ---------------------------------------------------------------------------
// Pending memories
// ---------------------------------------------------------------------------

/// `_append_pending_memories(text, pending_memories)`.
pub fn append_pending_memories(
    mut text: String,
    pending_memories: &[Value],
) -> Result<String, AgentError> {
    if pending_memories.is_empty() {
        return Ok(text);
    }
    text.push_str("\n\n## 待确认记忆\n\n这些内容尚未进入长期记忆：\n");
    for memory in pending_memories {
        if !memory.is_object() {
            // `_append_pending_memories` calls `memory.get(...)` -> AttributeError.
            return Err(attr_error(memory, "get"));
        }
        let category = match get(memory, "category") {
            Some(value) => py_str(value),
            None => "general".to_string(),
        };
        let body = require(memory, "text")
            .ok()
            .map(py_str)
            .ok_or_else(|| key_error("text"))?;
        let id = require(memory, "id")
            .ok()
            .map(py_str)
            .ok_or_else(|| key_error("id"))?;
        text.push_str(&format!(
            "\n- [{category}] {body}\n  - ID：`{id}`\n  - TUI：`/approve {id}` 或 `/reject {id}`\n  - CLI：`qagent memory approve {id}`\n"
        ));
    }
    Ok(text)
}

// ---------------------------------------------------------------------------
// parse_sections
// ---------------------------------------------------------------------------

fn strip_heading_lines(text: &str) -> String {
    let regex = Regex::new(r"(?m)^#{1,6}\s*\S[^\n]*$").expect("static regex");
    regex.replace_all(text, "").into_owned()
}

/// `parse_sections(answer, failures)`: recover the five sections from a heading-shaped answer.
pub fn parse_sections(answer: &str, failures: &mut Vec<String>) -> Option<Value> {
    let pattern = SECTIONS.join("|");
    let regex = Regex::new(&format!(r"(?m)^#{{1,6}}\s*({pattern})")).expect("static regex");
    let mut parts: Vec<String> = Vec::new();
    let mut cursor = 0usize;
    for caps in regex.captures_iter(answer) {
        let whole = caps.get(0).expect("group 0");
        let heading = caps.get(1).expect("group 1");
        parts.push(answer[cursor..whole.start()].to_string());
        parts.push(heading.as_str().to_string());
        cursor = whole.end();
    }
    parts.push(answer[cursor..].to_string());
    let mut found: Vec<(String, String)> = Vec::new();
    let mut extra: Vec<String> = Vec::new();
    if parts.len() > 1 {
        // The renderer supplies its own "# 研究问题" title; a model-written heading alone is
        // not content. Unrecognised headings inside the preamble are stripped.
        extra.push(strip_heading_lines(&parts[0]));
        let headings: Vec<&String> = parts[1..].iter().step_by(2).collect();
        let bodies: Vec<&String> = parts[2..].iter().step_by(2).collect();
        for (heading, body) in headings.into_iter().zip(bodies) {
            let text = py_strip(body).to_string();
            if found.iter().any(|(key, _)| key == heading) {
                extra.push(text);
            } else {
                found.push((heading.clone(), text));
            }
        }
    }
    if found.is_empty() {
        return None;
    }
    let mut sections = Map::new();
    for key in SECTIONS {
        let body = found
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone());
        let value = match body {
            Some(text) if !text.is_empty() => text,
            _ => "未形成可验证结论。".to_string(),
        };
        sections.insert(key.to_string(), Value::String(value));
    }
    let missing: Vec<&str> = SECTIONS
        .iter()
        .copied()
        .filter(|key| !found.iter().any(|(name, _)| name == key))
        .collect();
    if !missing.is_empty() {
        failures.push(format!("模型未提供以下小节：{}。", missing.join("、")));
    }
    let leftover: Vec<String> = extra
        .into_iter()
        .filter(|text| !crate::value::py_is_blank(text))
        .collect();
    if !leftover.is_empty() {
        let current = sections
            .get("未知项")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let merged = format!(
            "{current}\n\n未归入规定小节的原始内容：\n\n{}",
            leftover.join("\n\n")
        );
        sections.insert(
            "未知项".to_string(),
            Value::String(py_strip(&merged).to_string()),
        );
    }
    Some(Value::Object(sections))
}

// ---------------------------------------------------------------------------
// render_report
// ---------------------------------------------------------------------------

fn dump_python(value: &Value) -> Result<String, AgentError> {
    pyjson::dumps(value, &pyjson::DumpOptions::python_default())
        .map_err(|error| AgentError::from_model(&error))
}

fn failure_lines(failures: &[String]) -> String {
    failures
        .iter()
        .map(|item| match raw_failure(item) {
            Some(value) => format!("- {}", py_str(&value)),
            None => format!("- {item}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn push_failures_tail(text: &mut String, failures: &[String]) -> Result<(), AgentError> {
    if !failures.is_empty() {
        // Action/paper tails use `"- " + item`, which raises TypeError for raw non-str
        // values (render_report uses an f-string instead and is handled in failure_lines).
        if let Some(raw) = failures.iter().find_map(|item| raw_failure(item)) {
            return Err(type_error(format!(
                "can only concatenate str (not \"{}\") to str",
                py_type_name(&raw)
            )));
        }
        text.push_str("\n\n未完成事项：\n");
        text.push_str(&failure_lines(failures));
    }
    Ok(())
}

fn source_url_ok(url: &str) -> bool {
    Regex::new(r"^https?://[^\s<>]+$")
        .map(|regex| regex.is_match(url))
        .unwrap_or(false)
}

fn metadata_json(source: &Value, redactor: &Redactor) -> Result<String, AgentError> {
    let Some(map) = source.as_object() else {
        return Err(attr_error(source, "items"));
    };
    let mut metadata = Map::new();
    for (key, value) in map {
        if matches!(key.as_str(), "title" | "url" | "tool" | "request") || value.is_null() {
            continue;
        }
        metadata.insert(key.clone(), value.clone());
    }
    encoded(&Value::Object(metadata), redactor)
}

/// `render_report(question, answer, sources, failures, experiments, pending_memories=())`.
pub fn render_report(
    question: &str,
    answer: &str,
    sources: &Sources,
    failures: &mut Vec<String>,
    experiments: &[Value],
    pending_memories: &[Value],
    redactor: &Redactor,
) -> Result<Value, AgentError> {
    let mut answer = answer.to_string();
    if !crate::value::py_is_blank(&answer) && !crate::value::py_lstrip(&answer).starts_with('{') {
        if sources.is_empty() && experiments.is_empty() {
            let mut map = Map::new();
            map.insert("reply".to_string(), Value::String(answer));
            answer = dump_python(&Value::Object(map))?;
        } else {
            let parsed =
                parse_sections(&answer, failures).unwrap_or_else(|| Value::Object(Map::new()));
            answer = dump_python(&parsed)?;
        }
    }
    let mut sections: Map<String, Value> = Map::new();
    let parsed = pyjson::loads(&answer).ok();
    let mut structural_failure = false;
    let mut reply_body: Option<String> = None;
    if let Some(Value::Object(map)) = &parsed {
        if map.len() == 1
            && map
                .get("reply")
                .and_then(Value::as_str)
                .map(|body| !crate::value::py_is_blank(body))
                .unwrap_or(false)
            && sources.is_empty()
            && experiments.is_empty()
        {
            reply_body = Some(
                map.get("reply")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            );
        } else if SECTIONS
            .iter()
            .all(|key| map.get(*key).map(Value::is_string).unwrap_or(false))
        {
            sections = map.clone();
        } else {
            structural_failure = true;
        }
    } else {
        structural_failure = true;
    }
    if let Some(mut body) = reply_body {
        if has_url(&body) || !find_citations(&body).is_empty() {
            failures.push("模型包含未登记引用或直接链接。".to_string());
            body = "回答中的引用未通过校验，请重新提问。".to_string();
        }
        if !failures.is_empty() {
            body.push_str("\n\n未完成事项：\n");
            body.push_str(&failure_lines(failures));
        }
        let body = append_pending_memories(body, pending_memories)?;
        return clean(&Value::String(body), redactor);
    }
    let failed = structural_failure || sections.is_empty();
    if failed {
        sections = Map::new();
        for key in SECTIONS {
            sections.insert(
                key.to_string(),
                Value::String("未形成可验证结论。".to_string()),
            );
        }
        failures.push("模型未返回规定报告结构；原始回答未作为研究结论发布。".to_string());
    }
    let keys: Vec<String> = sections.keys().cloned().collect();
    for key in keys {
        if !SECTIONS.contains(&key.as_str()) {
            continue;
        }
        let body = sections
            .get(&key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if invalid_citations(&body, sources) || has_url(&body) {
            sections.insert(
                key.clone(),
                Value::String("引用未通过来源校验，本节结论未发布。".to_string()),
            );
            failures.push("模型包含未登记引用或直接链接。".to_string());
        }
    }
    if sources.is_empty() {
        sections.insert(
            "证据".to_string(),
            Value::String("未取得可引用的外部来源。".to_string()),
        );
    }
    let mut text = format!("# 研究问题\n\n{question}\n");
    for key in SECTIONS {
        let body = sections
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        text.push_str(&format!("\n## {key}\n\n{body}\n"));
        if key == "未知项" && !failures.is_empty() {
            text.push('\n');
            text.push_str(&failure_lines(failures));
            text.push('\n');
        }
    }
    text.push_str("\n## 来源记录\n\n");
    for (source_id, source) in sources {
        let title_value = get(source, "title")
            .filter(|value| truthy(value))
            .or_else(|| get(source, "source").filter(|value| truthy(value)))
            .cloned()
            .unwrap_or_else(|| Value::String("来源".to_string()));
        let mut title = title_text(&title_value);
        if let Some(url) = get(source, "url").and_then(Value::as_str) {
            if source_url_ok(url) {
                title = format!("[{title}](<{url}>)");
            }
        }
        let origin_value = get(source, "tool")
            .filter(|value| truthy(value))
            .cloned()
            .unwrap_or_else(|| Value::String("未知工具".to_string()));
        let mut origin = py_str(&origin_value);
        if let Some(request) = get(source, "request") {
            if truthy(request) {
                let rendered = match request {
                    Value::Array(items) => items.iter().map(py_str).collect::<Vec<_>>().join(","),
                    other => py_str(other),
                };
                origin.push('(');
                origin.push_str(&rendered);
                origin.push(')');
            }
        }
        let metadata = metadata_json(source, redactor)?;
        text.push_str(&format!(
            "- [{source_id}] {origin} — {title} — {metadata}\n"
        ));
    }
    if !experiments.is_empty() {
        text.push_str("\n## 程序计算的实验结果\n\n");
        let blocks: Vec<String> = experiments
            .iter()
            .map(|item| Ok(format!("```json\n{}\n```", encoded(item, redactor)?)))
            .collect::<Result<Vec<_>, AgentError>>()?;
        text.push_str(&blocks.join("\n"));
    }
    let text = append_pending_memories(text, pending_memories)?;
    clean(&Value::String(text), redactor)
}

// ---------------------------------------------------------------------------
// render_action_report (plus render_plan over the plan payload dict)
// ---------------------------------------------------------------------------

fn format_percent_1(x: f64) -> String {
    // Python `f"{x:.1%}"` == `format(x * 100, ".1f") + "%"`.
    format!("{:.1}%", x * 100.0)
}

fn format_fixed(x: f64, decimals: usize) -> String {
    match decimals {
        2 => format!("{x:.2}"),
        3 => format!("{x:.3}"),
        _ => format!("{x:.1}"),
    }
}

fn format_signed_percent_2(x: f64) -> String {
    format!("{:+}%", format!("{:+.2}", x * 100.0))
}

/// Python `f"{value:+d}"` on a JSON value: only `int` is accepted; bool/float/str raise
/// `ValueError("Unknown format code 'd' for object of type '<type>'")`, while non-number
/// objects raise the unsupported-format `TypeError`.
fn format_signed_int(value: &Value) -> Result<String, AgentError> {
    match value {
        Value::Number(number) => {
            if qagent_memory::pyvalue::int_text(number).is_some() {
                let text = py_str(value);
                if text.starts_with('-') || text.starts_with('+') {
                    Ok(text)
                } else {
                    Ok(format!("+{text}"))
                }
            } else {
                Err(value_error(
                    "Unknown format code 'd' for object of type 'float'",
                ))
            }
        }
        // Python bool inherits int.__format__: True -> "+1", False -> "+0".
        Value::Bool(flag) => Ok(if *flag {
            "+1".to_string()
        } else {
            "+0".to_string()
        }),
        Value::String(_) => Err(value_error(
            "Unknown format code 'd' for object of type 'str'",
        )),
        other => Err(type_error(format!(
            "unsupported format string passed to {}.__format__",
            py_type_name(other)
        ))),
    }
}

/// Python `f"{value:.Nf}"` on a JSON value: int/float/bool format as numbers; strings
/// raise `ValueError("Unknown format code 'f' for object of type 'str'")`; non-number
/// objects raise the unsupported-format `TypeError`.
fn format_fixed_value(value: &Value, decimals: usize) -> Result<String, AgentError> {
    let number = match value {
        Value::Number(number) => number.to_string().parse::<f64>().unwrap_or(f64::NAN),
        Value::Bool(flag) => {
            if *flag {
                1.0
            } else {
                0.0
            }
        }
        Value::String(_) => {
            return Err(value_error(
                "Unknown format code 'f' for object of type 'str'",
            ))
        }
        other => {
            return Err(type_error(format!(
                "unsupported format string passed to {}.__format__",
                py_type_name(other)
            )))
        }
    };
    Ok(format_fixed(number, decimals))
}

fn format_g_value(value: &Value) -> Result<String, AgentError> {
    let number = match value {
        Value::Number(number) => number.to_string().parse::<f64>().unwrap_or(f64::NAN),
        Value::Bool(flag) => {
            if *flag {
                1.0
            } else {
                0.0
            }
        }
        Value::String(_) => {
            return Err(value_error(
                "Unknown format code 'g' for object of type 'str'",
            ))
        }
        other => {
            return Err(type_error(format!(
                "unsupported format string passed to {}.__format__",
                py_type_name(other)
            )))
        }
    };
    Ok(py_g_f64(number))
}

fn format_percent_value(value: &Value) -> Result<String, AgentError> {
    let number = match value {
        Value::Number(number) => number.to_string().parse::<f64>().unwrap_or(f64::NAN),
        Value::Bool(flag) => {
            if *flag {
                1.0
            } else {
                0.0
            }
        }
        Value::String(_) => {
            return Err(value_error(
                "Unknown format code '%' for object of type 'str'",
            ))
        }
        other => {
            return Err(type_error(format!(
                "unsupported format string passed to {}.__format__",
                py_type_name(other)
            )))
        }
    };
    Ok(format_signed_percent_2(number))
}

/// Python `"\n".join("- " + w for w in iterable)`: list/str/dict iterate items/chars/keys;
/// other values raise `TypeError("<type> object is not iterable")`.
fn warning_lines(value: &Value) -> Result<Vec<String>, AgentError> {
    match value {
        Value::Array(items) => {
            let mut out = Vec::new();
            for item in items {
                // Python `"- " + w` only accepts str items.
                let Some(text) = item.as_str() else {
                    return Err(type_error(format!(
                        "can only concatenate str (not \"{}\") to str",
                        py_type_name(item)
                    )));
                };
                out.push(format!("- {text}"));
            }
            Ok(out)
        }
        Value::String(text) => Ok(text.chars().map(|ch| format!("- {ch}")).collect()),
        Value::Object(map) => Ok(map.keys().map(|key| format!("- {key}")).collect()),
        other => Err(type_error(format!(
            "'{}' object is not iterable",
            py_type_name(other)
        ))),
    }
}

fn percent_operand_value(value: &Value) -> Result<f64, AgentError> {
    match value {
        Value::Number(number) => {
            let parsed = number.to_string().parse::<f64>().unwrap_or(f64::NAN);
            if qagent_memory::pyvalue::int_text(number).is_some() && !parsed.is_finite() {
                return Err(AgentError::exception(
                    "OverflowError",
                    "int too large to convert to float",
                ));
            }
            Ok(parsed)
        }
        Value::Bool(flag) => Ok(if *flag { 1.0 } else { 0.0 }),
        Value::String(_) => Err(value_error(
            "Unknown format code '%' for object of type 'str'",
        )),
        other => Err(type_error(format!(
            "unsupported format string passed to {}.__format__",
            py_type_name(other)
        ))),
    }
}

fn render_plan_value(plan: &Value) -> Result<String, AgentError> {
    if !plan.is_object() {
        // `plan['action']` on a non-dict value is always a TypeError class in Python.
        return Err(subscript_error(plan));
    }
    let action = require(plan, "action")?.clone();
    if action.is_array() || action.is_object() {
        // `labels.get(action, action)` raises TypeError for unhashable values.
        return Err(type_error(format!(
            "unhashable type: '{}'",
            py_type_name(&action)
        )));
    }
    let action_text = py_str(&action);
    let label = match action_text.as_str() {
        "rebalance" => "按策略调仓",
        "wait" => "等待下次调仓",
        "hold" => "维持持仓",
        "data_blocked" => "数据受阻",
        _ => action_text.as_str(),
    };
    let reason = require(plan, "reason")?;
    let reason_text = py_str(reason);
    let mut text = format!("## 建议：{label}\n\n{reason_text}\n\n");
    let or_unknown = |value: Option<&Value>| -> String {
        match value {
            Some(value) if py_truthy(value) => py_str_value(value),
            _ => "未知".to_string(),
        }
    };
    text.push_str(&format!(
        "信号日：{} · 本次执行日：{} · 下次检查：{}\n\n",
        or_unknown(get(plan, "signal_date")),
        or_unknown(get(plan, "execution_date")),
        or_unknown(get(plan, "next_execution_date"))
    ));
    let status = require(plan, "status").map(py_str)?;
    text.push_str(&format!(
        "状态：{} · 策略：{} v{} · 未执行\n\n",
        status,
        py_str_value(get(plan, "strategy_id").unwrap_or(&Value::Null)),
        py_str_value(get(plan, "strategy_version").unwrap_or(&Value::Null)),
    ));
    let target_weights = get(plan, "target_weights").cloned().unwrap_or(Value::Null);
    if py_truthy(&target_weights) {
        let Some(weights) = target_weights.as_object() else {
            return Err(attr_error(&target_weights, "items"));
        };
        text.push_str("| 标的 | 目标比例 |\n| --- | ---: |\n");
        {
            for (symbol, weight) in weights {
                let value = match weight {
                    Value::Number(number) => number.to_string().parse::<f64>().unwrap_or(f64::NAN),
                    Value::Bool(flag) => {
                        if *flag {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    other => {
                        return Err(type_error(format!(
                            "'>' not supported between instances of '{}' and 'int'",
                            py_type_name(other)
                        )))
                    }
                };
                if value > 0.0 {
                    text.push_str(&format!("| {symbol} | {} |\n", format_percent_1(value)));
                }
            }
        }
        let cash_weight = require(plan, "cash_weight")?;
        let cash = percent_operand_value(cash_weight)?;
        text.push_str(&format!("| 现金 | {} |\n\n", format_percent_1(cash)));
    }
    let rows = get(plan, "rows").cloned().unwrap_or(Value::Null);
    if py_truthy(&rows) {
        let Some(rows) = rows.as_array() else {
            return Err(iter_subscript_error(&rows));
        };
        text.push_str("| 标的 | 当前份额 | 理论目标 | 计划后份额 | 调整份额 | 参考价 |\n| --- | ---: | ---: | ---: | ---: | ---: |\n");
        for row in rows {
            if !row.is_object() {
                return Err(subscript_error(row));
            }
            let symbol = require(row, "symbol").map(py_str)?;
            let current = require(row, "current_quantity").map(py_str)?;
            let target = require(row, "target_quantity").map(py_str)?;
            let planned = require(row, "planned_quantity").map(py_str)?;
            let difference = format_signed_int(require(row, "difference")?)?;
            let reference = format_fixed_value(require(row, "reference_price")?, 3)?;
            text.push_str(&format!(
                "| {symbol} | {current} | {target} | {planned} | {difference} | {reference} |\n"
            ));
        }
        text.push('\n');
    }
    let orders = get(plan, "orders").cloned().unwrap_or(Value::Null);
    match &orders {
        Value::Array(orders) => {
            for order in orders {
                if !order.is_object() {
                    return Err(subscript_error(order));
                }
                let depends = require(order, "depends_on_sales")?;
                let dependency = if py_truthy(depends) {
                    "；以卖出完成后的资金为条件，更新后重算"
                } else {
                    ""
                };
                let side = require(order, "side").map(py_str)?;
                let side_text = if side == "sell" { "卖出" } else { "买入" };
                let symbol = require(order, "symbol").map(py_str)?;
                let quantity = require(order, "quantity").map(py_str)?;
                let reference = format_fixed_value(require(order, "reference_price")?, 3)?;
                let fee = format_fixed_value(require(order, "estimated_fee")?, 2)?;
                text.push_str(&format!(
                "- {side_text} {symbol}：{quantity} 份，参考价 {reference}，估算费用 {fee} 元{dependency}。\n"
            ));
            }
        }
        Value::String(text) if text.is_empty() => {}
        Value::Object(map) if map.is_empty() => {}
        other => return Err(iter_subscript_error(other)),
    }
    if plan
        .as_object()
        .is_some_and(|map| map.contains_key("estimated_cash_after"))
    {
        let cash_after = format_fixed_value(require(plan, "estimated_cash_after")?, 2)?;
        let fees = format_fixed_value(require(plan, "estimated_fees")?, 2)?;
        let assumptions = require(plan, "fee_assumptions")?;
        if !assumptions.is_object() {
            // `plan['fee_assumptions']['fee_bps']` on a list/str/None.
            return Err(subscript_error(assumptions));
        }
        let fee_bps = format_g_value(require(assumptions, "fee_bps")?)?;
        let min_fee = format_g_value(require(assumptions, "min_fee")?)?;
        let valid_until = require(plan, "valid_until").map(py_str)?;
        text.push_str(&format!(
            "\n条件全部成立时预计余款：{cash_after} 元；合计估算费用：{fees} 元。\n"
        ));
        text.push_str(&format!(
            "费用假设：单边 {fee_bps}bp，每笔最低 {min_fee} 元；请按券商费用核对。\n\n价格参考有效至：{valid_until}；持仓或价格变化即重算。\n"
        ));
        let source = match get(plan, "quote_source") {
            Some(value) if py_truthy(value) => py_str(value),
            _ => "未提供".to_string(),
        };
        text.push_str(&format!(
            "\n实价来源：{source}；各参考时间保存在本次方案记录。\n"
        ));
    }
    if get(plan, "snapshot_id").is_some_and(py_truthy) {
        text.push_str(&format!(
            "\n信号来源：{}；快照：`{}`。\n",
            py_str_value(get(plan, "source").unwrap_or(&Value::Null)),
            py_str_value(&plan["snapshot_id"])
        ));
    }
    let warnings = get(plan, "warnings").cloned().unwrap_or(Value::Null);
    if py_truthy(&warnings) {
        let lines = warning_lines(&warnings)?;
        text.push('\n');
        text.push_str(&lines.join("\n"));
        text.push('\n');
    }
    Ok(text)
}

/// `render_action_report(answer, plans, reviews, sources, failures, experiments,
/// pending_memories=())`.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors the original render_action_report parameter list"
)]
pub fn render_action_report(
    answer: &str,
    plans: &[Value],
    reviews: &[Value],
    sources: &Sources,
    failures: &mut Vec<String>,
    experiments: &[Value],
    pending_memories: &[Value],
    redactor: &Redactor,
) -> Result<Value, AgentError> {
    let mut rendered: Vec<String> = Vec::new();
    for plan in plans {
        rendered.push(render_plan_value(plan)?);
    }
    let mut text = rendered.join("\n\n");
    if text.is_empty() && reviews.is_empty() {
        text = "本轮未形成行动方案，请查看未完成事项。\n".to_string();
        failures.push("未取得程序计算的方案，模型自行给出的行动未发布。".to_string());
    }
    for review in reviews {
        if !review.is_object() {
            // Python `review["note"]` on a non-dict value -> TypeError.
            return Err(subscript_error(review));
        }
        let note_value = require(review, "note")?;
        let Some(note) = note_value.as_str() else {
            // `text += note` only accepts str.
            return Err(type_error(format!(
                "can only concatenate str (not \"{}\") to str",
                py_type_name(note_value)
            )));
        };
        text.push_str("\n\n## 原方案价格核对\n\n");
        text.push_str(note);
        text.push_str("\n\n");
        let data = get(review, "data").cloned().unwrap_or(Value::Null);
        if py_truthy(&data) {
            let Some(rows) = data.as_array() else {
                return Err(iter_subscript_error(&data));
            };
            text.push_str("| 标的 | 原参考价 | 最新可得价 | 价格变化 | 报价时间 |\n| --- | ---: | ---: | ---: | --- |\n");
            for row in rows {
                if !row.is_object() {
                    return Err(subscript_error(row));
                }
                let symbol = require(row, "symbol").map(py_str)?;
                let reference = format_fixed_value(require(row, "reference_price")?, 3)?;
                let latest = format_fixed_value(require(row, "latest_price")?, 3)?;
                let change = format_percent_value(require(row, "price_change")?)?;
                let quote_time = require(row, "quote_time").map(py_str)?;
                text.push_str(&format!(
                    "| {symbol} | {reference} | {latest} | {change} | {quote_time} |\n"
                ));
            }
        }
        text.push('\n');
        // `review.get("warnings", [])`: only a missing key defaults to []; a present
        // None/number is not iterable in the original.
        let warning_text = match get(review, "warnings") {
            None => String::new(),
            Some(warnings) => warning_lines(warnings)?.join("\n"),
        };
        text.push_str(&warning_text);
    }
    let mut prose = if !plans.is_empty() || !reviews.is_empty() {
        py_strip(answer).to_string()
    } else {
        String::new()
    };
    if prose.starts_with('{') {
        prose = match pyjson::loads(&prose) {
            Ok(Value::Object(map)) => map
                .values()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n\n"),
            _ => String::new(),
        };
    }
    if invalid_citations(&prose, sources) || has_url(&prose) {
        failures.push("模型解释包含未登记引用或直接链接，解释未发布。".to_string());
        prose.clear();
    }
    let quantity_regex =
        Regex::new(r"(?:买入|卖出|加仓|减仓|配置|仓位|持仓|清仓|建仓).{0,40}(?:\d|全部|一半|满仓)")
            .expect("static regex");
    if quantity_regex.is_match(&prose) {
        failures.push("模型解释含额外的数量或仓位指令，已保留程序清单并移除该段解释。".to_string());
        prose.clear();
    }
    if !prose.is_empty() {
        text.push_str("\n\n## 解释与依据\n\n");
        text.push_str(&prose);
    }
    if !sources.is_empty() {
        text.push_str("\n\n## 来源记录\n\n");
        for (source_id, source) in sources {
            let tool = get(source, "tool")
                .map(py_str)
                .unwrap_or_else(|| "None".to_string());
            let body = encoded(source, redactor)?;
            text.push_str(&format!("- [{source_id}] {tool} — {body}\n"));
        }
    }
    if !experiments.is_empty() {
        text.push_str("\n\n## 程序计算的实验结果\n\n");
        let blocks: Vec<String> = experiments
            .iter()
            .map(|item| Ok(format!("```json\n{}\n```", encoded(item, redactor)?)))
            .collect::<Result<Vec<_>, AgentError>>()?;
        text.push_str(&blocks.join("\n"));
    }
    push_failures_tail(&mut text, failures)?;
    let text = append_pending_memories(text, pending_memories)?;
    clean(&Value::String(text), redactor)
}

// ---------------------------------------------------------------------------
// render_paper_report
// ---------------------------------------------------------------------------

fn paper_public(result: &Value) -> Result<Value, AgentError> {
    let row = require(result, "last_step")?;
    let observation = require(result, "observation")?;
    let mut public = Map::new();
    public.insert(
        "session_id".to_string(),
        require(result, "session_id")?.clone(),
    );
    public.insert(
        "snapshot_id".to_string(),
        get(result, "snapshot_id").cloned().unwrap_or(Value::Null),
    );
    public.insert(
        "source".to_string(),
        get(result, "source").cloned().unwrap_or(Value::Null),
    );
    public.insert("action".to_string(), require(row, "action")?.clone());
    public.insert("outcome".to_string(), require(row, "outcome")?.clone());
    public.insert(
        "execution_date".to_string(),
        get(row, "execution_date").cloned().unwrap_or(Value::Null),
    );
    public.insert("as_of".to_string(), require(observation, "as_of")?.clone());
    public.insert("account".to_string(), require(result, "account")?.clone());
    public.insert(
        "benchmark".to_string(),
        get(result, "benchmark").cloned().unwrap_or(Value::Null),
    );
    public.insert(
        "fills".to_string(),
        get(row, "fills")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    public.insert(
        "fees".to_string(),
        get(row, "fees").cloned().unwrap_or(Value::Null),
    );
    public.insert(
        "case_ids".to_string(),
        get(row, "case_ids")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    public.insert(
        "limitations".to_string(),
        get(result, "limitations")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    Ok(Value::Object(public))
}

/// `render_paper_report(answer, steps, sources, failures)`.
pub fn render_paper_report(
    answer: &str,
    steps: &[Value],
    sources: &Sources,
    failures: &mut Vec<String>,
    redactor: &Redactor,
) -> Result<Value, AgentError> {
    let mut text = "# 虚拟盘决策\n\n".to_string();
    if steps.is_empty() {
        failures.push("本轮没有成功推进虚拟盘，未形成完整决策记录。".to_string());
        text.push_str("未推进；已完成的工具和失败记录仍保留。");
    }
    for result in steps {
        let public = paper_public(result)?;
        text.push_str("## 程序记录的模拟结果\n\n```json\n");
        text.push_str(&encoded(&public, redactor)?);
        text.push_str("\n```\n");
    }
    let mut prose = if !steps.is_empty() {
        py_strip(answer).to_string()
    } else {
        String::new()
    };
    if crate::value::py_lstrip(&prose).starts_with('{') {
        prose = match pyjson::loads(&prose) {
            Ok(Value::Object(map)) => map
                .values()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n\n"),
            _ => String::new(),
        };
    }
    if invalid_citations(&prose, sources) || has_url(&prose) {
        failures.push("虚拟盘模型解释引用无效，已保留程序结果。".to_string());
        prose.clear();
    }
    let citation_regex = Regex::new(r"\[S\d+\]").expect("static regex");
    let mut qualitative = citation_regex.replace_all(&prose, "").into_owned();
    for result in steps {
        let row = require(result, "last_step")?;
        if let Some(case_ids) = get(row, "case_ids").and_then(Value::as_array) {
            for case_id in case_ids {
                qualitative = qualitative.replace(&py_str(case_id), "");
            }
        }
    }
    let numeric_regex =
        Regex::new(r"\d|[一二三四五六七八九十百千万亿两]+(?:元|股|份|倍|成|个百分点|%|％)")
            .expect("static regex");
    if numeric_regex.is_match(&qualitative) {
        failures.push("虚拟盘解释包含额外数值，解释未发布；账本数值以程序记录为准。".to_string());
        prose.clear();
    }
    if !prose.is_empty() {
        text.push_str("\n## 决策依据、反证与失效条件\n\n");
        text.push_str(&prose);
        text.push('\n');
    }
    if !sources.is_empty() {
        text.push_str("\n## 来源记录\n\n");
        let lines: Vec<String> = sources
            .iter()
            .map(|(source_id, source)| {
                Ok(format!("- [{source_id}] {}", encoded(source, redactor)?))
            })
            .collect::<Result<Vec<_>, AgentError>>()?;
        text.push_str(&lines.join("\n"));
    }
    push_failures_tail(&mut text, failures)?;
    clean(&Value::String(text), redactor)
}

/// Test helper: check whether a value equals another under Python equality.
pub fn values_equal(left: &Value, right: &Value) -> bool {
    py_eq(left, right)
}

/// `len(str)` helper for callers that need the context character budget.
pub fn encoded_char_len(value: &Value, redactor: &Redactor) -> Result<usize, AgentError> {
    Ok(char_len(&encoded(value, redactor)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn redactor() -> Redactor {
        Redactor::default()
    }

    #[test]
    fn plain_reply_cannot_bypass_evidence_validation() {
        for (sources, experiments, reply) in [
            (Sources::new(), vec![], "伪造 [S9]"),
            (Sources::new(), vec![], "https://fake.test"),
            (
                {
                    let mut map = Sources::new();
                    map.insert("S1".into(), json!({}));
                    map
                },
                vec![],
                "掩盖研究来源",
            ),
            (Sources::new(), vec![json!({"return": 0.1})], "掩盖计算结果"),
        ] {
            let mut failures = vec![];
            let report = render_report(
                "研究",
                &json!({"reply": reply}).to_string(),
                &sources,
                &mut failures,
                &experiments,
                &[],
                &redactor(),
            )
            .unwrap();
            assert!(!failures.is_empty());
            let text = report.as_str().unwrap();
            assert!(!text.contains(reply), "{text}");
        }
    }

    #[test]
    fn research_answer_survives_heading_drift() {
        let mut sources = Sources::new();
        sources.insert("S1".into(), json!({}));
        let decorated = "# 研究问题\n\n## 证据\n\n甲[S1]\n\n## 影响推理\n\n乙\n\n## 反证\n\n丙\n\n## 未知项（暂缺）\n\n丁\n\n## 下一步验证\n\n戊\n";
        let mut failures = vec![];
        let report = render_report(
            "研究",
            decorated,
            &sources,
            &mut failures,
            &[],
            &[],
            &redactor(),
        )
        .unwrap();
        let text = report.as_str().unwrap();
        for expected in ["甲[S1]", "乙", "丙", "丁", "戊"] {
            assert!(text.contains(expected), "missing {expected}: {text}");
        }
        assert!(!text.contains("未形成可验证结论"), "{text}");
    }

    #[test]
    fn missing_section_is_named_and_kept_text_is_not_dropped() {
        let mut sources = Sources::new();
        sources.insert("S1".into(), json!({}));
        let mut failures = vec![];
        let partial = "## 证据\n\n甲[S1]\n\n## 结论\n\n模型多写的一节\n";
        let report = render_report(
            "研究",
            partial,
            &sources,
            &mut failures,
            &[],
            &[],
            &redactor(),
        )
        .unwrap();
        let text = report.as_str().unwrap();
        assert!(text.contains("甲[S1]"));
        assert!(text.contains("模型多写的一节"));
        assert!(failures.iter().any(|item| item.contains("小节")));
    }

    #[test]
    fn plain_reply_renders_and_appends_pending() {
        let mut failures = vec![];
        let report = render_report(
            "你可以做什么",
            "你好！我能查询资料",
            &Sources::new(),
            &mut failures,
            &[],
            &[json!({"id": "memory-1", "text": "关注回撤", "category": "preference"})],
            &redactor(),
        )
        .unwrap();
        let text = report.as_str().unwrap();
        assert!(text.starts_with("你好！我能查询资料"));
        assert!(text.contains("## 待确认记忆"));
        assert!(text.contains("/approve memory-1"));
        assert!(text.contains("qagent memory approve memory-1"));
        assert!(failures.is_empty());
    }

    #[test]
    fn route_intent_rules_in_order() {
        assert_eq!(
            route_intent("今天具体什么底层可看呢")["intent"],
            "momentum_selection"
        );
        assert_eq!(
            route_intent("最近有什么公告")["intent"],
            "information_research"
        );
        assert_eq!(route_intent("上次方案怎么样了")["intent"], "plan_review");
        assert_eq!(route_intent("我的持仓怎么调仓")["intent"], "rebalance_plan");
        assert_eq!(route_intent("帮我回测一下")["intent"], "backtest");
        assert_eq!(route_intent("你好")["intent"], "general");
    }

    #[test]
    fn model_tool_payload_compacts_rows_and_drops_details() {
        let payload = json!({
            "source": "synthetic",
            "fetched_at": "now",
            "items": [
                {"symbol": "513100", "name": "x", "content": "a".repeat(600), "extra": "drop"},
                "not-a-dict"
            ]
        });
        let compact = model_tool_payload("get_quotes", &payload).unwrap();
        assert_eq!(compact["item_count"], 2);
        assert_eq!(compact["data"][0]["symbol"], "513100");
        assert_eq!(compact["data"][0].as_object().unwrap().len(), 3);
        assert_eq!(compact["data"][0]["content"].as_str().unwrap().len(), 500);
        assert!(compact.get("items").is_none());
        let backtest = json!({"summary": {"return": 0.1}, "details": {"orders": "FULL_DETAIL"}});
        let summary = model_tool_payload("run_backtest", &backtest).unwrap();
        assert!(summary.get("details").is_none());
        assert_eq!(summary["summary"]["return"], 0.1);
        let framework = json!({"status": "success", "items": [{"title": "t"}]});
        assert_eq!(
            model_tool_payload("get_trading_framework", &framework).unwrap(),
            framework
        );
    }

    #[test]
    fn action_report_keeps_plan_and_strips_quantity_prose() {
        let plan = json!({
            "strategy_id": "etf_momentum_60_2_weekly", "strategy_version": 1, "universe_version": 1,
            "price_basis": "hfq", "signal_date": "2026-09-18", "execution_date": "2026-09-21",
            "next_execution_date": "2026-09-28", "snapshot_id": null, "source": "synthetic",
            "generated_at": "2026-09-21T10:00:00+08:00",
            "target_weights": {"510300": 0.495, "510500": 0.495, "518880": 0},
            "cash_weight": 0.01, "orders": [], "rows": [], "warnings": [],
            "execution_status": "not_executed", "reference_prices": {}, "portfolio": null,
            "status": "allocation_ready", "action": "rebalance", "reason": "本次为策略调仓日。",
            "plan_id": "abc"
        });
        let mut failures = vec![];
        let report = render_action_report(
            "建议买入510300共999999份",
            std::slice::from_ref(&plan),
            &[],
            &Sources::new(),
            &mut failures,
            &[],
            &[],
            &redactor(),
        )
        .unwrap();
        let text = report.as_str().unwrap();
        assert!(text.contains("49.5%"), "{text}");
        assert!(!text.contains("999999"), "{text}");
        assert!(failures.iter().any(|item| item.contains("数量或仓位")));
    }
}
