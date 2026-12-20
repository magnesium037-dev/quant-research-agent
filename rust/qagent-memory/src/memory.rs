//! Direct Rust port of `src/qagent/memory.py` (bounded session memory; SQLite records remain
//! the recovery source).
//!
//! Public functions mirror the original module: `empty_memory`, `prepare_memory`,
//! `compact_input`, `apply_summary`, `fallback_summary`, `finalize_memory`, `render_memory`,
//! `export_memory`, plus the helpers `valid_state`, `turn`, `excerpt`, `excerpt_turn`,
//! `snapshot`, `atomic_write`, `clean`. Time is injected as an explicit `now` string for the
//! three functions that call `_now()`; redaction secrets and the atomic-replace operation
//! are injected for export so behavior is deterministic and testable.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Map, Value};

use crate::backend::{ExportStore, RunStore};
use crate::error::MemoryError;
use crate::pyjson;
use crate::pyvalue::{
    equals_one, int_value, is_hashable, is_stripped_empty, nonnegative_int_text, py_add_len, py_eq,
    py_repr_str, py_str, py_type_name, truthy, unhashable_error,
};

/// Maximum serialized characters kept in `recent_turns`.
pub const RECENT_BUDGET: usize = 12000;
/// Maximum characters of a rolling summary.
pub const SUMMARY_LIMIT: usize = 4000;
/// Maximum serialized characters of the JSON sent for semantic compression.
pub const COMPACT_INPUT_BUDGET: usize = 24000;
/// Maximum parent lineage / previous-history length recovered.
pub const MAX_CHAIN: usize = 100;
/// Maximum warnings retained in a working memory.
pub const WARNING_LIMIT: usize = 20;

/// State keys in the original's `STATE_PROPERTIES` insertion order.
pub const STATE_KEYS: [&str; 6] = [
    "goal",
    "constraints",
    "decisions",
    "completed",
    "open_questions",
    "next_steps",
];

/// One `STATE_PROPERTIES` entry: `{"type": ..., "maxLength": ..., ...}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateProperty {
    pub name: &'static str,
    pub kind: &'static str,
    /// `maxLength` for the `goal` string (0 for array properties, which use `max_items`).
    pub max_length: usize,
    /// `maxItems` for array properties (`None` for `goal`).
    pub max_items: Option<usize>,
    /// Per-item `maxLength` for array properties (`None` for `goal`).
    pub item_max_length: Option<usize>,
}

/// `memory.STATE_PROPERTIES`.
pub const STATE_PROPERTIES: [StateProperty; 6] = [
    StateProperty {
        name: "goal",
        kind: "string",
        max_length: 1000,
        max_items: None,
        item_max_length: None,
    },
    StateProperty {
        name: "constraints",
        kind: "array",
        max_length: 0,
        max_items: Some(8),
        item_max_length: Some(300),
    },
    StateProperty {
        name: "decisions",
        kind: "array",
        max_length: 0,
        max_items: Some(8),
        item_max_length: Some(300),
    },
    StateProperty {
        name: "completed",
        kind: "array",
        max_length: 0,
        max_items: Some(8),
        item_max_length: Some(300),
    },
    StateProperty {
        name: "open_questions",
        kind: "array",
        max_length: 0,
        max_items: Some(8),
        item_max_length: Some(300),
    },
    StateProperty {
        name: "next_steps",
        kind: "array",
        max_length: 0,
        max_items: Some(8),
        item_max_length: Some(300),
    },
];

/// `render_memory` labels in `STATE_PROPERTIES` order.
pub const STATE_LABELS: [(&str, &str); 6] = [
    ("goal", "目标"),
    ("constraints", "约束"),
    ("decisions", "已作决策"),
    ("completed", "已完成事项"),
    ("open_questions", "未决问题"),
    ("next_steps", "下一步"),
];

const TRUNCATION_MARKER: &str = "\n[已截断，原文见运行记录]\n";
const FALLBACK_HEADER: &str = "[摘录回退，已截断；仅作会话线索，原文见运行记录]\n";
const REDACTED: &str = "[REDACTED]";
const REDACTION_ENV_NAMES: [&str; 2] = ["LLM_API_KEY", "FEISHU_APP_SECRET"];

// ---------------------------------------------------------------------------------------
// Time (`_now`)
// ---------------------------------------------------------------------------------------

/// `datetime.now(timezone.utc).isoformat()`: `+00:00`, six fractional digits only when the
/// microsecond is non-zero. Injected where the original calls `_now()`.
pub fn utc_now_iso() -> String {
    isoformat_utc(&chrono::Utc::now())
}

/// `datetime.isoformat()` for a UTC `chrono` datetime, matching the store port.
pub fn isoformat_utc(datetime: &chrono::DateTime<chrono::Utc>) -> String {
    let micros = chrono::Timelike::nanosecond(datetime) / 1000;
    let base = chrono::DateTime::format(datetime, "%Y-%m-%dT%H:%M:%S").to_string();
    if micros == 0 {
        format!("{base}+00:00")
    } else {
        format!("{base}.{micros:06}+00:00")
    }
}

// ---------------------------------------------------------------------------------------
// Small error helpers matching Python exception texts
// ---------------------------------------------------------------------------------------

fn key_error(key: &str) -> MemoryError {
    MemoryError::key(py_repr_str(key))
}

fn attribute_get_error(value: &Value) -> MemoryError {
    MemoryError::new(
        "AttributeError",
        format!("'{}' object has no attribute 'get'", py_type_name(value)),
    )
}

fn not_subscriptable(value: &Value) -> MemoryError {
    MemoryError::new(
        "TypeError",
        format!("'{}' object is not subscriptable", py_type_name(value)),
    )
}

fn len_error(value: &Value) -> MemoryError {
    MemoryError::new(
        "TypeError",
        format!("object of type '{}' has no len()", py_type_name(value)),
    )
}

fn concat_error(value: &Value) -> MemoryError {
    MemoryError::new(
        "TypeError",
        format!(
            "can only concatenate str (not \"{}\") to str",
            py_type_name(value)
        ),
    )
}

fn join_item_error(index: usize, value: &Value) -> MemoryError {
    MemoryError::new(
        "TypeError",
        format!(
            "sequence item {index}: expected str instance, {} found",
            py_type_name(value)
        ),
    )
}

fn nested<'a>(value: &'a Value, path: &[&str]) -> Result<&'a Value, MemoryError> {
    let mut current = value;
    for key in path {
        match current {
            Value::Object(map) => {
                current = map.get(*key).ok_or_else(|| key_error(key))?;
            }
            other => return Err(not_subscriptable(other)),
        }
    }
    Ok(current)
}

// ---------------------------------------------------------------------------------------
// `_json` / state / turn / excerpt / snapshot
// ---------------------------------------------------------------------------------------

/// `_json(value)` = `json.dumps(value, ensure_ascii=False, allow_nan=False)`.
pub fn json_text(value: &Value) -> Result<String, MemoryError> {
    pyjson::dumps(value)
}

fn json_size(value: &Value) -> Result<usize, MemoryError> {
    Ok(pyjson::dumps(value)?.chars().count())
}

/// `_valid_state(state)`.
pub fn valid_state(state: &Value) -> bool {
    let Value::Object(map) = state else {
        return false;
    };
    if map.len() != STATE_KEYS.len() {
        return false;
    }
    for key in STATE_KEYS {
        if !map.contains_key(key) {
            return false;
        }
    }
    match map.get("goal") {
        Some(Value::String(goal)) if goal.chars().count() <= 1000 => {}
        _ => return false,
    }
    for property in &STATE_PROPERTIES[1..] {
        let Some(Value::Array(items)) = map.get(property.name) else {
            return false;
        };
        let max_items = property.max_items.unwrap_or(8);
        let item_limit = property.item_max_length.unwrap_or(300);
        if items.len() > max_items {
            return false;
        }
        for item in items {
            match item {
                Value::String(text) if text.chars().count() <= item_limit => {}
                _ => return false,
            }
        }
    }
    true
}

/// `empty_memory(run_id, parent_run_id=None)` with the clock injected as `now`.
pub fn empty_memory(run_id: &str, parent_run_id: Option<&str>, now: &str) -> Value {
    let mut state = Map::new();
    for name in STATE_KEYS {
        let initial = if name == "goal" {
            Value::String(String::new())
        } else {
            Value::Array(Vec::new())
        };
        state.insert(name.to_string(), initial);
    }
    let mut summary = Map::new();
    summary.insert("text".to_string(), Value::String(String::new()));
    summary.insert("method".to_string(), Value::String("none".to_string()));
    summary.insert("compacted_turns".to_string(), int_value(0));

    let mut memory = Map::new();
    memory.insert("schema_version".to_string(), int_value(1));
    memory.insert("session_id".to_string(), Value::String(run_id.to_string()));
    memory.insert("run_id".to_string(), Value::String(run_id.to_string()));
    memory.insert(
        "parent_run_id".to_string(),
        parent_run_id.map_or(Value::Null, |parent| Value::String(parent.to_string())),
    );
    memory.insert("updated_at".to_string(), Value::String(now.to_string()));
    memory.insert(
        "run_status".to_string(),
        Value::String("running".to_string()),
    );
    memory.insert("summary".to_string(), Value::Object(summary));
    memory.insert("state".to_string(), Value::Object(state));
    memory.insert("recent_turns".to_string(), Value::Array(Vec::new()));
    memory.insert("warnings".to_string(), Value::Array(Vec::new()));
    Value::Object(memory)
}

/// `_turn(item)`: normalize one turn record.
pub fn turn(item: &Value) -> Value {
    match item {
        Value::Object(map) => {
            let question = map.get("question").map_or_else(String::new, py_str);
            let answer = map
                .get("answer")
                .or_else(|| map.get("report"))
                .map_or_else(String::new, py_str);
            let mut result = Map::new();
            result.insert("question".to_string(), Value::String(question));
            result.insert("answer".to_string(), Value::String(answer));
            for key in ["run_id", "status"] {
                if let Some(value) = map.get(key) {
                    if !value.is_null() {
                        let text: String = py_str(value).chars().take(100).collect();
                        result.insert(key.to_string(), Value::String(text));
                    }
                }
            }
            if map.get("truncated").is_some_and(truthy) {
                result.insert("truncated".to_string(), Value::Bool(true));
            }
            Value::Object(result)
        }
        other => {
            let mut result = Map::new();
            result.insert("question".to_string(), Value::String(String::new()));
            result.insert("answer".to_string(), Value::String(py_str(other)));
            Value::Object(result)
        }
    }
}

/// `_excerpt(text, limit)`; `limit` counts Python characters (Unicode scalar values).
pub fn excerpt(text: &str, limit: usize) -> String {
    let count = text.chars().count();
    if count <= limit {
        return text.to_string();
    }
    let marker_len = TRUNCATION_MARKER.chars().count();
    let room = limit.saturating_sub(marker_len);
    let head_len = room.div_ceil(2);
    let tail_len = room / 2;
    let mut out: String = text.chars().take(head_len).collect();
    out.push_str(TRUNCATION_MARKER);
    if tail_len > 0 {
        out.extend(text.chars().skip(count - tail_len));
    }
    out
}

fn shrink_limit(limit: usize) -> usize {
    // Python `max(0, int(limit * .7) - 1)`.
    let scaled = ((limit as f64) * 0.7).trunc() as i64;
    (scaled - 1).max(0) as usize
}

/// `_excerpt_turn(turn, budget)`: shrink a turn until its serialized single-turn list fits.
pub fn excerpt_turn(turn: &Value, budget: usize) -> Result<Value, MemoryError> {
    let Value::Object(original) = turn else {
        return Err(MemoryError::new(
            "TypeError",
            format!("'{}' object is not iterable", py_type_name(turn)),
        ));
    };
    let question = match original.get("question") {
        Some(Value::String(text)) => text.clone(),
        Some(other) => return Err(len_error(other)),
        None => return Err(key_error("question")),
    };
    let answer = match original.get("answer") {
        Some(Value::String(text)) => text.clone(),
        Some(other) => return Err(len_error(other)),
        None => return Err(key_error("answer")),
    };
    let mut result = original.clone();
    result.insert("truncated".to_string(), Value::Bool(true));
    let mut question_limit = question.chars().count().min(budget / 3);
    let mut answer_limit = budget / 2;
    loop {
        result.insert(
            "question".to_string(),
            Value::String(excerpt(&question, question_limit)),
        );
        result.insert(
            "answer".to_string(),
            Value::String(excerpt(&answer, answer_limit)),
        );
        let candidate = Value::Array(vec![Value::Object(result.clone())]);
        if json_size(&candidate)? <= budget {
            return Ok(Value::Object(result));
        }
        if question_limit == 0 && answer_limit == 0 {
            // Fixed metadata can dominate unusually small per-turn input budgets.
            let mut bare = Map::new();
            bare.insert("question".to_string(), Value::String(String::new()));
            bare.insert("answer".to_string(), Value::String(String::new()));
            bare.insert("truncated".to_string(), Value::Bool(true));
            return Ok(Value::Object(bare));
        }
        question_limit = shrink_limit(question_limit);
        answer_limit = shrink_limit(answer_limit);
    }
}

/// `_snapshot(value)`: validate a stored snapshot and normalize only what restore normalizes
/// (recent turns and warnings); every other field is a deep copy.
pub fn snapshot(value: &Value) -> Result<Value, MemoryError> {
    let state_error = || MemoryError::value("会话状态格式无效，已从运行原文恢复");
    let summary_error = || MemoryError::value("会话摘要格式无效，已从运行原文恢复");
    let Value::Object(map) = value else {
        return Err(state_error());
    };
    if !map.get("schema_version").is_some_and(equals_one) {
        return Err(state_error());
    }
    if !matches!(map.get("session_id"), Some(Value::String(_))) {
        return Err(state_error());
    }
    if !map.get("state").is_some_and(valid_state) {
        return Err(state_error());
    }
    let Some(Value::Array(recent)) = map.get("recent_turns") else {
        return Err(state_error());
    };
    let Some(Value::Object(summary)) = map.get("summary") else {
        return Err(summary_error());
    };
    let Some(Value::String(summary_text)) = summary.get("text") else {
        return Err(summary_error());
    };
    if summary_text.chars().count() > SUMMARY_LIMIT {
        return Err(summary_error());
    }
    let Some(compacted) = summary.get("compacted_turns") else {
        return Err(summary_error());
    };
    if nonnegative_int_text(compacted).is_none() {
        return Err(summary_error());
    }

    let mut result = map.clone();
    let normalized: Vec<Value> = recent.iter().map(turn).collect();
    result.insert("recent_turns".to_string(), Value::Array(normalized));
    let warnings: Vec<Value> = match map.get("warnings") {
        Some(Value::Array(items)) => {
            let strings: Vec<Value> = items
                .iter()
                .filter(|item| item.is_string())
                .cloned()
                .collect();
            strings[strings.len().saturating_sub(WARNING_LIMIT)..].to_vec()
        }
        _ => Vec::new(),
    };
    result.insert("warnings".to_string(), Value::Array(warnings));
    Ok(Value::Object(result))
}

// ---------------------------------------------------------------------------------------
// prepare_memory
// ---------------------------------------------------------------------------------------

/// `prepare_memory(store, run_id, parent_run_id=None, previous=None)` with the clock as `now`.
///
/// Returns `(working, overflow)`. Only the selected lineage is inherited; oldest turns that
/// no longer fit `RECENT_BUDGET` move to `overflow`. `previous` is ignored when a truthy
/// `parent_run_id` is given, exactly like the original branch.
pub fn prepare_memory<S: RunStore + ?Sized>(
    store: &mut S,
    run_id: &str,
    parent_run_id: Option<&str>,
    previous: Option<&Value>,
    now: &str,
) -> Result<(Value, Vec<Value>), MemoryError> {
    let mut working = empty_memory(run_id, parent_run_id, now);
    let mut warnings: Vec<String> = Vec::new();
    let mut newer: Vec<Value> = Vec::new();

    if parent_run_id.is_some_and(|parent| !parent.is_empty()) {
        let parent = parent_run_id.unwrap_or_default();
        let mut cursor = Value::String(parent.to_string());
        let mut seen: Vec<Value> = Vec::new();
        let mut hit_limit = true;
        for _ in 0..MAX_CHAIN {
            if !is_hashable(&cursor) {
                return Err(unhashable_error(&cursor));
            }
            if seen.iter().any(|entry| py_eq(entry, &cursor)) {
                warnings.push("历史父链存在环路，恢复在环路前停止".to_string());
                hit_limit = false;
                break;
            }
            seen.push(cursor.clone());
            let row = match store.get_run(&cursor) {
                Ok(row) => row,
                Err(error) if error.is_missing_record() => {
                    warnings.push("历史父记录缺失，恢复在缺失处停止".to_string());
                    hit_limit = false;
                    break;
                }
                Err(error) => return Err(error),
            };
            let Value::Object(row_map) = &row else {
                return Err(attribute_get_error(&row));
            };
            let empty_payload = Map::new();
            let payload = match row_map.get("result") {
                Some(Value::Object(result)) => result,
                _ => &empty_payload,
            };
            if let Some(memory) = payload.get("working_memory") {
                if !memory.is_null() {
                    match snapshot(memory) {
                        Ok(snapshot) => {
                            working = snapshot;
                            hit_limit = false;
                            break;
                        }
                        Err(error) => warnings.push(error.message().to_string()),
                    }
                }
            }
            let id = row_map.get("id").ok_or_else(|| key_error("id"))?;
            let question = row_map
                .get("question")
                .ok_or_else(|| key_error("question"))?;
            let status = row_map.get("status").ok_or_else(|| key_error("status"))?;
            let mut recorded = Map::new();
            recorded.insert("run_id".to_string(), id.clone());
            recorded.insert("question".to_string(), question.clone());
            recorded.insert(
                "answer".to_string(),
                payload
                    .get("report")
                    .cloned()
                    .unwrap_or_else(|| Value::String(String::new())),
            );
            recorded.insert("status".to_string(), status.clone());
            newer.push(Value::Object(recorded));
            let next_cursor = payload.get("parent_run_id").cloned().unwrap_or(Value::Null);
            if !truthy(&next_cursor) {
                hit_limit = false;
                break;
            }
            cursor = next_cursor;
        }
        if hit_limit {
            warnings.push("历史父链超过100轮恢复上限，更早记录可按ID召回".to_string());
        }
        if !newer.is_empty() {
            let session_id = working.get("session_id").cloned().unwrap_or(Value::Null);
            if py_eq(&session_id, &Value::String(run_id.to_string())) {
                let oldest = newer
                    .last()
                    .and_then(|turn| turn.get("run_id"))
                    .cloned()
                    .unwrap_or(Value::Null);
                if let Some(map) = working.as_object_mut() {
                    map.insert("session_id".to_string(), oldest);
                }
            }
            let Value::Object(map) = &mut working else {
                return Err(not_subscriptable(&working));
            };
            match map.get_mut("recent_turns") {
                Some(Value::Array(turns)) => turns.extend(newer.iter().rev().cloned()),
                Some(other) => {
                    return Err(MemoryError::new(
                        "AttributeError",
                        format!("'{}' object has no attribute 'extend'", py_type_name(other)),
                    ))
                }
                None => return Err(key_error("recent_turns")),
            }
        }
    } else {
        let items: Vec<Value> = match previous {
            Some(Value::Array(items)) => items.clone(),
            Some(other) if truthy(other) => vec![other.clone()],
            _ => Vec::new(),
        };
        if items.len() > MAX_CHAIN {
            warnings.push("传入历史超过100轮恢复上限，更早记录未载入".to_string());
        }
        let start = items.len().saturating_sub(MAX_CHAIN);
        let turns: Vec<Value> = items[start..].iter().map(turn).collect();
        if let Some(map) = working.as_object_mut() {
            map.insert("recent_turns".to_string(), Value::Array(turns));
        }
    }

    // working.update(run_id=..., parent_run_id=..., updated_at=_now(), run_status="running")
    {
        let Value::Object(map) = &mut working else {
            return Err(MemoryError::new(
                "AttributeError",
                format!(
                    "'{}' object has no attribute 'update'",
                    py_type_name(&working)
                ),
            ));
        };
        map.insert("run_id".to_string(), Value::String(run_id.to_string()));
        map.insert(
            "parent_run_id".to_string(),
            parent_run_id.map_or(Value::Null, |parent| Value::String(parent.to_string())),
        );
        map.insert("updated_at".to_string(), Value::String(now.to_string()));
        map.insert(
            "run_status".to_string(),
            Value::String("running".to_string()),
        );
    }

    let all_turns: Vec<Value> = match working.get("recent_turns") {
        Some(Value::Array(turns)) => turns.clone(),
        Some(other) => return Err(not_subscriptable(other)),
        None => return Err(key_error("recent_turns")),
    };
    let mut retained: Vec<Value> = Vec::new();
    let mut overflow: Vec<Value> = Vec::new();
    for index in (0..all_turns.len()).rev() {
        let mut candidate: Vec<Value> = Vec::with_capacity(retained.len() + 1);
        candidate.push(all_turns[index].clone());
        candidate.extend(retained.iter().cloned());
        if json_size(&Value::Array(candidate.clone()))? > RECENT_BUDGET {
            overflow = all_turns[..=index].to_vec();
            if retained.is_empty() {
                retained = vec![excerpt_turn(&all_turns[index], RECENT_BUDGET)?];
                warnings.push("最近单轮超过上下文预算，保留带截断标记的摘录".to_string());
            }
            break;
        }
        retained = candidate;
    }
    {
        let Value::Object(map) = &mut working else {
            return Err(not_subscriptable(&working));
        };
        map.insert("recent_turns".to_string(), Value::Array(retained));
    }

    // warnings = list(dict.fromkeys(working["warnings"] + warnings))[-20:]
    let existing: Vec<String> = working
        .get("warnings")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut deduped: Vec<String> = Vec::new();
    for warning in existing.into_iter().chain(warnings) {
        if !deduped.contains(&warning) {
            deduped.push(warning);
        }
    }
    let tail: Vec<Value> = deduped[deduped.len().saturating_sub(WARNING_LIMIT)..]
        .iter()
        .cloned()
        .map(Value::String)
        .collect();
    if let Some(map) = working.as_object_mut() {
        map.insert("warnings".to_string(), Value::Array(tail));
    }
    Ok((working, overflow))
}

// ---------------------------------------------------------------------------------------
// compact_input
// ---------------------------------------------------------------------------------------

/// `compact_input(working, overflow)`: build valid bounded JSON retaining summary provenance.
pub fn compact_input(working: &Value, overflow: &[Value]) -> Result<Value, MemoryError> {
    let old_summary = nested(working, &["summary", "text"])?.clone();
    let mut result = Map::new();
    result.insert("old_summary".to_string(), old_summary);
    result.insert("old_turns".to_string(), Value::Array(overflow.to_vec()));
    result.insert("total_turns".to_string(), int_value(overflow.len()));
    result.insert("truncated".to_string(), Value::Bool(false));
    if json_size(&Value::Object(result.clone()))? <= COMPACT_INPUT_BUDGET {
        return Ok(Value::Object(result));
    }
    result.insert("truncated".to_string(), Value::Bool(true));
    // A 4000-character summary can consume 24000 JSON characters when escaped. Keep room
    // for turn provenance even for those valid but unusual summaries.
    let summary_value = result.get("old_summary").cloned().unwrap_or(Value::Null);
    let summary_text = summary_value
        .as_str()
        .ok_or_else(|| len_error(&summary_value))?;
    let mut summary_limit = summary_text.chars().count();
    while json_size(result.get("old_summary").unwrap_or(&Value::Null))? > COMPACT_INPUT_BUDGET / 2 {
        summary_limit = summary_limit * 3 / 4;
        result.insert(
            "old_summary".to_string(),
            Value::String(excerpt(summary_text, summary_limit)),
        );
    }
    // Distribute the available space so early questions survive alongside later ones.
    let summary_json = json_size(result.get("old_summary").unwrap_or(&Value::Null))?;
    let available = COMPACT_INPUT_BUDGET as i128 - summary_json as i128 - 300;
    let denominator = overflow.len().max(1) as i128;
    let per_turn = if available > 0 {
        ((available / denominator) as usize).max(120)
    } else {
        120
    };
    let mut old_turns: Vec<Value> = Vec::with_capacity(overflow.len());
    for item in overflow {
        let normalized = turn(item);
        old_turns.push(excerpt_turn(&normalized, per_turn)?);
    }
    result.insert("old_turns".to_string(), Value::Array(old_turns));
    while json_size(&Value::Object(result.clone()))? > COMPACT_INPUT_BUDGET {
        let turns_len = result
            .get("old_turns")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        if turns_len > 2 {
            if let Some(Value::Array(turns)) = result.get_mut("old_turns") {
                turns.remove(turns_len / 2);
            }
        } else {
            let current: Vec<Value> = result
                .get("old_turns")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut shrunk = Vec::with_capacity(current.len());
            for item in &current {
                shrunk.push(excerpt_turn(item, 1000)?);
            }
            result.insert("old_turns".to_string(), Value::Array(shrunk));
            break;
        }
    }
    Ok(Value::Object(result))
}

// ---------------------------------------------------------------------------------------
// apply_summary
// ---------------------------------------------------------------------------------------

/// `apply_summary(working, overflow, text, method="model")`.
///
/// Mutates `working["summary"]` in place (key position preserved) and appends the overflow
/// count to `compacted_turns`; provenance keeps the oldest compacted run id.
pub fn apply_summary(
    working: &mut Value,
    overflow: &[Value],
    text: &str,
    method: &str,
) -> Result<(), MemoryError> {
    if is_stripped_empty(text) || text.chars().count() > SUMMARY_LIMIT {
        return Err(MemoryError::value("摘要须为1–4000字符"));
    }
    if method != "model" && method != "extractive" {
        return Err(MemoryError::value("无效摘要方法"));
    }
    let Value::Object(map) = working else {
        return Err(not_subscriptable(working));
    };
    let summary = match map.get("summary") {
        Some(Value::Object(summary)) => summary,
        Some(other) => return Err(not_subscriptable(other)),
        None => return Err(key_error("summary")),
    };
    let compacted = summary
        .get("compacted_turns")
        .ok_or_else(|| key_error("compacted_turns"))?;
    let compacted_turns = py_add_len(compacted, overflow.len())?;
    let last_compacted_run_id = if overflow.is_empty() {
        Value::Null
    } else {
        match &overflow[overflow.len() - 1] {
            Value::Object(last) => last.get("run_id").cloned().unwrap_or(Value::Null),
            other => return Err(attribute_get_error(other)),
        }
    };
    let mut replacement = Map::new();
    replacement.insert("text".to_string(), Value::String(text.to_string()));
    replacement.insert("method".to_string(), Value::String(method.to_string()));
    replacement.insert("compacted_turns".to_string(), compacted_turns);
    replacement.insert("last_compacted_run_id".to_string(), last_compacted_run_id);
    map.insert("summary".to_string(), Value::Object(replacement));
    Ok(())
}

// ---------------------------------------------------------------------------------------
// fallback_summary
// ---------------------------------------------------------------------------------------

/// `fallback_summary(working, overflow)`: extractive summary used when compression is
/// unavailable or invalid.
pub fn fallback_summary(working: &Value, overflow: &[Value]) -> Result<String, MemoryError> {
    let mut parts: Vec<String> = Vec::new();
    let existing = nested(working, &["summary", "text"])?;
    if truthy(existing) {
        let text = existing.as_str().ok_or_else(|| len_error(existing))?;
        parts.push(format!("此前摘要：{}", excerpt(text, 1400)));
    }
    let header_len = FALLBACK_HEADER.chars().count() as i64;
    let used: i64 = parts
        .iter()
        .map(|part| part.chars().count() as i64 + 1)
        .sum();
    let room = SUMMARY_LIMIT as i64 - header_len - used;
    let selected: Vec<&Value> = if overflow.len() <= 20 {
        overflow.iter().collect()
    } else {
        overflow
            .iter()
            .take(10)
            .chain(overflow.iter().skip(overflow.len() - 10))
            .collect()
    };
    let denominator = selected.len().max(1) as i64;
    let limit = (room / denominator - 40).max(60);
    let half = (limit / 2) as usize;
    for item in selected {
        let normalized = turn(item);
        let run_id = normalized
            .get("run_id")
            .map_or_else(|| "未留档".to_string(), py_str);
        let question = normalized
            .get("question")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let answer = normalized
            .get("answer")
            .and_then(Value::as_str)
            .unwrap_or_default();
        parts.push(format!(
            "运行 {run_id}\n问题：{}\n回答：{}",
            excerpt(question, half),
            excerpt(answer, half)
        ));
    }
    let full = format!("{FALLBACK_HEADER}{}", parts.join("\n"));
    Ok(full.chars().take(SUMMARY_LIMIT).collect())
}

// ---------------------------------------------------------------------------------------
// finalize_memory
// ---------------------------------------------------------------------------------------

/// `finalize_memory(working, run_id, question, report, status)` with the clock as `now`.
///
/// Deep-copies `working`, updates run fields, and appends the full current report as one
/// untruncated turn. The input `working` is not mutated.
pub fn finalize_memory(
    working: &Value,
    run_id: &str,
    question: &str,
    report: &str,
    status: &str,
    now: &str,
) -> Result<Value, MemoryError> {
    let mut result = working.clone();
    let Value::Object(map) = &mut result else {
        return Err(MemoryError::new(
            "AttributeError",
            format!(
                "'{}' object has no attribute 'update'",
                py_type_name(working)
            ),
        ));
    };
    map.insert("run_id".to_string(), Value::String(run_id.to_string()));
    map.insert("updated_at".to_string(), Value::String(now.to_string()));
    map.insert("run_status".to_string(), Value::String(status.to_string()));
    let mut recorded = Map::new();
    recorded.insert("run_id".to_string(), Value::String(run_id.to_string()));
    recorded.insert("question".to_string(), Value::String(question.to_string()));
    recorded.insert("answer".to_string(), Value::String(report.to_string()));
    recorded.insert("status".to_string(), Value::String(status.to_string()));
    match map.get_mut("recent_turns") {
        Some(Value::Array(turns)) => turns.push(Value::Object(recorded)),
        Some(other) => {
            return Err(MemoryError::new(
                "AttributeError",
                format!("'{}' object has no attribute 'append'", py_type_name(other)),
            ))
        }
        None => return Err(key_error("recent_turns")),
    }
    Ok(result)
}

// ---------------------------------------------------------------------------------------
// render_memory
// ---------------------------------------------------------------------------------------

/// `render_memory(working)`: the Markdown export (including the fenced full JSON).
pub fn render_memory(working: &Value) -> Result<String, MemoryError> {
    let session_id = py_str(nested(working, &["session_id"])?);
    let run_id = py_str(nested(working, &["run_id"])?);
    let run_status = py_str(nested(working, &["run_status"])?);
    let summary_text_value = nested(working, &["summary", "text"])?;
    let summary_text = if truthy(summary_text_value) {
        summary_text_value
            .as_str()
            .ok_or_else(|| {
                MemoryError::new(
                    "TypeError",
                    format!(
                        "sequence item 0: expected str instance, {} found",
                        py_type_name(summary_text_value)
                    ),
                )
            })?
            .to_string()
    } else {
        "暂无压缩摘要".to_string()
    };
    let summary_method = py_str(nested(working, &["summary", "method"])?);
    let compacted_turns = py_str(nested(working, &["summary", "compacted_turns"])?);

    let mut lines: Vec<String> = vec![
        "# 会话记忆".to_string(),
        String::new(),
        "这是会话线索与可修订状态；长期记忆仍须单独批准。".to_string(),
        String::new(),
        format!("会话：{session_id}；运行：{run_id}；状态：{run_status}"),
        String::new(),
        "## 滚动摘要".to_string(),
        String::new(),
        summary_text,
        String::new(),
        format!("方法：{summary_method}；累计压缩轮次：{compacted_turns}"),
        String::new(),
        "## 工作状态".to_string(),
        String::new(),
    ];
    let state = match working.get("state") {
        Some(Value::Object(state)) => state,
        Some(other) => return Err(not_subscriptable(other)),
        None => return Err(key_error("state")),
    };
    for (key, label) in STATE_LABELS {
        let value = state.get(key).ok_or_else(|| key_error(key))?;
        let shown = match value {
            Value::Array(items) => {
                let mut rendered = Vec::with_capacity(items.len());
                for (index, item) in items.iter().enumerate() {
                    let text = item.as_str().ok_or_else(|| join_item_error(index, item))?;
                    rendered.push(text.to_string());
                }
                rendered.join("；")
            }
            other if truthy(other) => other
                .as_str()
                .ok_or_else(|| concat_error(other))?
                .to_string(),
            _ => "未设置".to_string(),
        };
        lines.push(format!("- {label}：{shown}"));
    }
    lines.extend([
        String::new(),
        "## 恢复与维护".to_string(),
        String::new(),
        "SQLite 为恢复依据。两份导出如有差异，用 memory export RUN_ID 从原记录重建；不直接导入编辑后的导出文件。".to_string(),
        String::new(),
        "## 完整状态 JSON".to_string(),
        String::new(),
        "```json".to_string(),
        pyjson::dumps_indent(working, 2)?,
        "```".to_string(),
        String::new(),
    ]);
    Ok(lines.join("\n"))
}

// ---------------------------------------------------------------------------------------
// Redaction / clean
// ---------------------------------------------------------------------------------------

/// Secrets replaced by `clean()`: `LLM_API_KEY`, then `FEISHU_APP_SECRET` (non-empty), then
/// `sk-[A-Za-z0-9_-]{12,}` tokens. Injected explicitly so tests never depend on ambient env.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Redaction {
    secrets: Vec<String>,
}

impl Redaction {
    /// No environment secrets; only the `sk-` token pattern applies (as with unset env).
    pub fn none() -> Self {
        Self {
            secrets: Vec::new(),
        }
    }

    /// Secrets in `clean()` replacement order (empty strings are ignored).
    pub fn new<I, S>(secrets: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            secrets: secrets
                .into_iter()
                .map(Into::into)
                .filter(|secret| !secret.is_empty())
                .collect(),
        }
    }

    /// Read `LLM_API_KEY` and `FEISHU_APP_SECRET` from the process environment, in order.
    pub fn from_process() -> Self {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Same lookup with an injected environment reader (deterministic tests).
    pub fn from_lookup<F: Fn(&str) -> Option<String>>(lookup: F) -> Self {
        Self::new(
            REDACTION_ENV_NAMES
                .iter()
                .filter_map(|name| lookup(name))
                .filter(|secret| !secret.is_empty()),
        )
    }

    pub fn secrets(&self) -> &[String] {
        &self.secrets
    }
}

fn is_key_tail(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

/// `re.sub(r"sk-[A-Za-z0-9_-]{12,}", "[REDACTED]", text)`.
fn redact_sk_tokens(text: &str) -> String {
    const NEEDLE: &[u8] = b"sk-";
    const MIN_TAIL: usize = 12;
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index..].starts_with(NEEDLE) {
            let mut end = index + NEEDLE.len();
            while end < bytes.len() && is_key_tail(bytes[end]) {
                end += 1;
            }
            if end - index - NEEDLE.len() >= MIN_TAIL {
                out.push_str(REDACTED);
                index = end;
                continue;
            }
        }
        let Some(ch) = text[index..].chars().next() else {
            break;
        };
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

/// `clean`'s redaction on serialized JSON: literal secrets in order, then `sk-` tokens.
pub fn redact_serialized(text: &str, redaction: &Redaction) -> String {
    let mut current = text.to_string();
    for secret in &redaction.secrets {
        if !secret.is_empty() {
            current = current.replace(secret.as_str(), REDACTED);
        }
    }
    redact_sk_tokens(&current)
}

/// `agent.clean(value)`: JSON round-trip with credential redaction (`ensure_ascii=False`,
/// `allow_nan=False`).
pub fn clean(value: &Value, redaction: &Redaction) -> Result<Value, MemoryError> {
    let serialized = pyjson::dumps(value)?;
    let redacted = redact_serialized(&serialized, redaction);
    serde_json::from_str::<Value>(&redacted)
        .map_err(|error| MemoryError::new("json.JSONDecodeError", error.to_string()))
}

// ---------------------------------------------------------------------------------------
// _atomic_write
// ---------------------------------------------------------------------------------------

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn os_error(error: io::Error) -> MemoryError {
    MemoryError::os(error.to_string())
}

fn create_temporary(parent: &Path) -> Result<(PathBuf, fs::File), MemoryError> {
    let pid = std::process::id();
    for _ in 0..10_000 {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".memory-{pid}-{counter}.tmp"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(os_error(error)),
        }
    }
    Err(MemoryError::os("could not create a temporary file"))
}

/// `_atomic_write(path, content)` using `std::fs::rename` as the replace operation.
///
/// Writes a `.memory-*.tmp` file in `path.parent()` with UTF-8 bytes and `\n` untouched (no
/// newline translation), replaces `path`, then unlinks the temporary file if anything
/// failed (missing temporary is ignored).
pub fn atomic_write(path: &Path, content: &str) -> Result<(), MemoryError> {
    atomic_write_with(path, content, |from: &Path, to: &Path| {
        std::fs::rename(from, to)
    })
}

/// `_atomic_write` with an injected replace operation (`(temporary, target) -> io result`),
/// used by tests to simulate a failed replace and verify cleanup/retry.
pub fn atomic_write_with<F>(path: &Path, content: &str, mut replace: F) -> Result<(), MemoryError>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let mut temporary: Option<PathBuf> = None;
    let outcome = (|| -> Result<(), MemoryError> {
        let (temp_path, mut file) = create_temporary(parent)?;
        temporary = Some(temp_path.clone());
        file.write_all(content.as_bytes()).map_err(os_error)?;
        file.flush().map_err(os_error)?;
        drop(file);
        replace(&temp_path, path).map_err(os_error)?;
        Ok(())
    })();
    if let Some(temp) = temporary {
        // `Path.unlink(missing_ok=True)`.
        let _ = fs::remove_file(temp);
    }
    outcome
}

// ---------------------------------------------------------------------------------------
// export_memory
// ---------------------------------------------------------------------------------------

/// Result of `export_memory`: the two absolute paths (Python dict `{"json": ..., "text": ...}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportPaths {
    pub json: String,
    pub text: String,
}

impl ExportPaths {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("json".to_string(), Value::String(self.json.clone()));
        map.insert("text".to_string(), Value::String(self.text.clone()));
        Value::Object(map)
    }
}

fn valid_run_id(run_id: &str) -> bool {
    let count = run_id.chars().count();
    (1..=100).contains(&count)
        && run_id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

#[cfg(windows)]
fn simplify_canonical(path: PathBuf) -> PathBuf {
    let text = path.as_os_str().to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path
}

#[cfg(not(windows))]
fn simplify_canonical(path: PathBuf) -> PathBuf {
    path
}

/// `Path(store.home).resolve()`: canonicalize existing components and strip the Windows
/// verbatim prefix so paths match Python's `Path.resolve()` text (`C:\...`, not `\\?\C:\...`).
fn resolve_home(home: &Path) -> Result<PathBuf, MemoryError> {
    match fs::canonicalize(home) {
        Ok(path) => Ok(simplify_canonical(path)),
        Err(error) => match std::path::absolute(home) {
            Ok(path) => Ok(simplify_canonical(path)),
            Err(_) => Err(os_error(error)),
        },
    }
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `export_memory(store, run_id)`: validate + clean + render the stored snapshot and write
/// `<store.home>/memory/<run_id>.json` and `.md` atomically. Reads redaction secrets and the
/// replace operation from the process environment / `std::fs::rename`.
pub fn export_memory<S: ExportStore + ?Sized>(
    store: &mut S,
    run_id: &str,
) -> Result<ExportPaths, MemoryError> {
    let redaction = Redaction::from_process();
    export_memory_with(store, run_id, &redaction, |from: &Path, to: &Path| {
        std::fs::rename(from, to)
    })
}

/// `export_memory` with injected redaction secrets and replace operation.
pub fn export_memory_with<S: ExportStore + ?Sized, F>(
    store: &mut S,
    run_id: &str,
    redaction: &Redaction,
    mut replace: F,
) -> Result<ExportPaths, MemoryError>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    if !valid_run_id(run_id) {
        return Err(MemoryError::value("无效的运行 ID"));
    }
    let row = store.get_run(&Value::String(run_id.to_string()))?;
    let Value::Object(row_map) = &row else {
        return Err(attribute_get_error(&row));
    };
    let empty_result = Map::new();
    let result = match row_map.get("result") {
        Some(value) if truthy(value) => match value {
            Value::Object(map) => map,
            other => return Err(attribute_get_error(other)),
        },
        _ => &empty_result,
    };
    let Some(value) = result.get("working_memory") else {
        return Err(MemoryError::value("这条旧记录没有会话状态"));
    };
    if value.is_null() {
        return Err(MemoryError::value("这条旧记录没有会话状态"));
    }
    snapshot(value)?; // Validate without exporting the normalization used on restore.
    let working = clean(value, redaction)?;
    let folder = resolve_home(store.home())?.join("memory");
    fs::create_dir_all(&folder).map_err(os_error)?;
    let json_path = folder.join(format!("{run_id}.json"));
    let text_path = folder.join(format!("{run_id}.md"));
    let json_content = format!("{}\n", pyjson::dumps_indent(&working, 2)?);
    let text_content = render_memory(&working)?;
    atomic_write_with(&json_path, &json_content, &mut replace)?;
    atomic_write_with(&text_path, &text_content, &mut replace)?;
    Ok(ExportPaths {
        json: path_string(&json_path),
        text: path_string(&text_path),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: &str = "2026-12-20T00:00:00+00:00";

    #[test]
    fn excerpt_boundaries_match_python() {
        assert_eq!(excerpt("abcdefghij", 10), "abcdefghij");
        assert_eq!(excerpt("abcdefghij", 5), TRUNCATION_MARKER);
        assert_eq!(excerpt("abcdefghijklmnopqrstuvwxyz", 15), TRUNCATION_MARKER);
        assert_eq!(
            excerpt("abcdefghijklmnopqrstuvwxyz", 16),
            format!("a{TRUNCATION_MARKER}")
        );
        let result = excerpt(&"中".repeat(100), 31);
        assert_eq!(result.chars().count(), 31);
        assert!(result.contains(TRUNCATION_MARKER));
        assert_eq!(excerpt("", 0), "");
        assert_eq!(excerpt("abc", 0), TRUNCATION_MARKER);
    }

    #[test]
    fn empty_memory_serialization_order_and_state_shape() {
        let memory = empty_memory("run-1", None, NOW);
        assert_eq!(
            pyjson::dumps(&memory).unwrap(),
            format!(
                r#"{{"schema_version": 1, "session_id": "run-1", "run_id": "run-1", "parent_run_id": null, "updated_at": "{NOW}", "run_status": "running", "summary": {{"text": "", "method": "none", "compacted_turns": 0}}, "state": {{"goal": "", "constraints": [], "decisions": [], "completed": [], "open_questions": [], "next_steps": []}}, "recent_turns": [], "warnings": []}}"#
            )
        );
        assert_eq!(STATE_PROPERTIES.len(), 6);
        assert_eq!(STATE_PROPERTIES[0].name, "goal");
        assert_eq!(STATE_PROPERTIES[1].max_items, Some(8));
    }

    #[test]
    fn utc_now_matches_python_isoformat_shape() {
        let zero = chrono::DateTime::parse_from_rfc3339("2026-12-20T01:02:03Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        assert_eq!(isoformat_utc(&zero), "2026-12-20T01:02:03+00:00");
        let micros = chrono::DateTime::parse_from_rfc3339("2026-12-20T01:02:03.004500Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        assert_eq!(isoformat_utc(&micros), "2026-12-20T01:02:03.004500+00:00");
        assert!(utc_now_iso().ends_with("+00:00"));
    }

    #[test]
    fn valid_state_enforces_exact_keys_and_limits() {
        let mut state = json!({"goal": "", "constraints": [], "decisions": [], "completed": [], "open_questions": [], "next_steps": []});
        assert!(valid_state(&state));
        state["goal"] = json!("x".repeat(1000));
        assert!(valid_state(&state));
        state["goal"] = json!("x".repeat(1001));
        assert!(!valid_state(&state));
        state["goal"] = json!("ok");
        state["constraints"] = json!(vec!["x"; 8]);
        assert!(valid_state(&state));
        state["constraints"] = json!(vec!["x"; 9]);
        assert!(!valid_state(&state));
        state["constraints"] = json!(["x".repeat(300)]);
        assert!(valid_state(&state));
        state["constraints"] = json!(["x".repeat(301)]);
        assert!(!valid_state(&state));
        let mut extra = state.clone();
        extra["approved"] = json!(true);
        assert!(!valid_state(&extra));
    }

    #[test]
    fn turn_normalizes_like_python_probe() {
        assert_eq!(
            turn(&json!("text")),
            json!({"question": "", "answer": "text"})
        );
        assert_eq!(turn(&json!(5)), json!({"question": "", "answer": "5"}));
        assert_eq!(
            turn(&json!(null)),
            json!({"question": "", "answer": "None"})
        );
        assert_eq!(
            turn(&json!(["a", 1])),
            json!({"question": "", "answer": "['a', 1]"})
        );
        assert_eq!(
            turn(
                &json!({"question": null, "answer": null, "run_id": 123, "status": "", "truncated": "false"})
            ),
            json!({"question": "None", "answer": "None", "run_id": "123", "status": "", "truncated": true})
        );
        assert_eq!(
            turn(&json!({"report": 7, "run_id": null, "truncated": 0})),
            json!({"question": "", "answer": "7"})
        );
        let long = "x".repeat(150);
        let normalized = turn(&json!({"question": "q", "answer": "a", "run_id": long}));
        assert_eq!(normalized["run_id"].as_str().unwrap().chars().count(), 100);
    }

    #[test]
    fn snapshot_accepts_numeric_schema_version_and_arbitrary_compacted_turns() {
        for version in [json!(1), json!(1.0), json!(true)] {
            let mut memory = empty_memory("old", None, NOW);
            memory["schema_version"] = version;
            assert!(snapshot(&memory).is_ok());
        }
        for version in [json!("1"), json!(null), json!(2), json!(false)] {
            let mut memory = empty_memory("old", None, NOW);
            memory["schema_version"] = version;
            let error = snapshot(&memory).unwrap_err();
            assert_eq!(error.message(), "会话状态格式无效，已从运行原文恢复");
        }
        for turns in [json!(1.0), json!(true), json!(-1)] {
            let mut memory = empty_memory("old", None, NOW);
            memory["summary"]["compacted_turns"] = turns;
            let error = snapshot(&memory).unwrap_err();
            assert_eq!(error.message(), "会话摘要格式无效，已从运行原文恢复");
        }
        let mut memory = empty_memory("old", None, NOW);
        let huge: Value = serde_json::from_str("1000000000000000000000000000000").unwrap();
        memory["summary"]["compacted_turns"] = huge.clone();
        let restored = snapshot(&memory).unwrap();
        assert_eq!(restored["summary"]["compacted_turns"], huge);
    }

    #[test]
    fn snapshot_normalizes_turns_and_filters_warnings() {
        let mut memory = empty_memory("old", None, NOW);
        memory["recent_turns"] = json!([
            {"question": 1, "answer": 2, "status": null, "truncated": 0},
            "plain",
            {"report": "r", "run_id": "id"}
        ]);
        memory["warnings"] = json!([1, "a", true, "b", null]);
        memory["extra"] = json!({"kept": [1, 2]});
        let restored = snapshot(&memory).unwrap();
        assert_eq!(
            restored["recent_turns"],
            json!([
                {"question": "1", "answer": "2"},
                {"question": "", "answer": "plain"},
                {"question": "", "answer": "r", "run_id": "id"}
            ])
        );
        assert_eq!(restored["warnings"], json!(["a", "b"]));
        assert_eq!(restored["extra"], json!({"kept": [1, 2]}));
        assert_eq!(
            pyjson::dumps(&restored).unwrap(),
            r#"{"schema_version": 1, "session_id": "old", "run_id": "old", "parent_run_id": null, "updated_at": "2026-12-20T00:00:00+00:00", "run_status": "running", "summary": {"text": "", "method": "none", "compacted_turns": 0}, "state": {"goal": "", "constraints": [], "decisions": [], "completed": [], "open_questions": [], "next_steps": []}, "recent_turns": [{"question": "1", "answer": "2"}, {"question": "", "answer": "plain"}, {"question": "", "answer": "r", "run_id": "id"}], "warnings": ["a", "b"], "extra": {"kept": [1, 2]}}"#
        );
    }

    #[test]
    fn apply_summary_errors_and_provenance() {
        let mut working = empty_memory("new", None, NOW);
        for text in ["", "   ", "\u{001c}", &"x".repeat(4001)] {
            let error = apply_summary(&mut working, &[], text, "model").unwrap_err();
            assert_eq!(error.class_name(), "ValueError");
            assert_eq!(error.message(), "摘要须为1–4000字符");
        }
        let error = apply_summary(&mut working, &[], "ok", "other").unwrap_err();
        assert_eq!(error.message(), "无效摘要方法");
        apply_summary(&mut working, &[json!({"run_id": 7})], "ok", "model").unwrap();
        assert_eq!(working["summary"]["compacted_turns"], json!(1));
        assert_eq!(working["summary"]["last_compacted_run_id"], json!(7));
        apply_summary(&mut working, &[], "ok2", "extractive").unwrap();
        assert_eq!(working["summary"]["compacted_turns"], json!(1));
        assert_eq!(working["summary"]["last_compacted_run_id"], json!(null));
        let error = apply_summary(&mut working, &[json!(5)], "ok", "model").unwrap_err();
        assert_eq!(error.class_name(), "AttributeError");
        assert_eq!(error.message(), "'int' object has no attribute 'get'");
    }

    #[test]
    fn fallback_summary_marks_extractive_fallback_and_bounds() {
        let mut working = empty_memory("new", None, NOW);
        let turns: Vec<Value> = (0..100)
            .map(|index| {
                json!({
                    "run_id": index.to_string(),
                    "question": if index == 0 { "早期约束" } else { "后续" },
                    "answer": "答".repeat(3000)
                })
            })
            .collect();
        let fallback = fallback_summary(&working, &turns).unwrap();
        assert!(fallback.contains("摘录回退"));
        assert!(fallback.contains("早期约束"));
        assert!(fallback.contains("运行 0"));
        assert!(fallback.chars().count() <= 4000);
        assert!(!fallback.contains("运行 50")); // first 10 + last 10 only
        apply_summary(&mut working, &turns, &fallback, "extractive").unwrap();
        assert_eq!(working["summary"]["method"], "extractive");
        assert_eq!(working["summary"]["compacted_turns"], json!(100));
        working["summary"]["text"] = json!("旧摘要");
        assert!(fallback_summary(&working, &[])
            .unwrap()
            .contains("此前摘要：旧摘要"));
        assert_eq!(
            fallback_summary(
                &empty_memory("n", None, NOW),
                &[json!({"question": "q", "answer": "a"})]
            )
            .unwrap(),
            "[摘录回退，已截断；仅作会话线索，原文见运行记录]\n运行 未留档\n问题：q\n回答：a"
        );
    }

    #[test]
    fn redaction_matches_clean_order_and_pattern() {
        let redaction = Redaction::new(["llm-secret-key-123456", "feishu-secret-abcdef"]);
        let value = json!({
            "text": "llm-secret-key-123456 feishu-secret-abcdef sk-AbCdEfGhIjKlMnOp1234",
            "short": "sk-12345678901",
            "greedy": "sk-sk-abcdefghijkl",
            "unicode": "前缀 sk-中文"
        });
        let cleaned = clean(&value, &redaction).unwrap();
        assert_eq!(
            pyjson::dumps(&cleaned).unwrap(),
            r#"{"text": "[REDACTED] [REDACTED] [REDACTED]", "short": "sk-12345678901", "greedy": "[REDACTED]", "unicode": "前缀 sk-中文"}"#
        );
        let env = Redaction::from_lookup(|name| match name {
            "LLM_API_KEY" => Some("k1".to_string()),
            "FEISHU_APP_SECRET" => Some(String::new()),
            _ => None,
        });
        assert_eq!(env.secrets(), ["k1"]);
        let chained = Redaction::new(["RED", "ACTED"]);
        // Literal replacement happens first and can feed the next replacement, like Python.
        assert_eq!(
            redact_serialized("REDACTED and sk-abcdefghijklmn", &chained),
            "[RED[REDACTED]][REDACTED] and [REDACTED]"
        );
    }

    #[test]
    fn atomic_write_replaces_existing_and_cleans_up_failure() {
        let dir = std::env::temp_dir().join(format!("qagent-memory-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("out.txt");
        fs::write(&path, "old").unwrap();
        atomic_write(&path, "a\nb").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "a\nb");
        let calls = std::cell::Cell::new(0);
        let error = atomic_write_with(&path, "new", |_from, _to| {
            calls.set(calls.get() + 1);
            Err(io::Error::other("synthetic write failure"))
        })
        .unwrap_err();
        assert_eq!(error.class_name(), "OSError");
        assert_eq!(error.message(), "synthetic write failure");
        assert_eq!(fs::read_to_string(&path).unwrap(), "a\nb");
        let leftover: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftover.is_empty());
        atomic_write(&path, "retry").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "retry");
        let _ = fs::remove_dir_all(&dir);
    }
}
