//! Temporary in-crate direct implementation of the `trajectory.py` subset needed by the
//! episode runtime, runner and export: `validate_decision`, `assess_episode`,
//! `render_episode`, and the redaction helpers `clean`/`encoded`.
//!
//! This is deliberately isolated here because the `trajectory` unit is still a PyO3 bridge
//! crate (`rust/trajectory`, blocked and unwired) and `qagent-episode` must not depend on
//! PyO3. Once a direct `qagent-trajectory` crate exists, these functions should be extracted
//! there and re-exported; the episode crate only calls them through this module.

use std::collections::HashSet;
use std::sync::OnceLock;

use qagent_paper::Json;
use regex::Regex;

use crate::error::{EpisodeError, EpisodeResult};
use crate::json_ext::{
    dumps_default, dumps_pretty, is_none, merge_into, obj_owned, object, py_eq, py_float, py_str,
    py_strip, set_key, truthy,
};
use crate::time::parse_when;

pub const ACTIONS: [&str; 6] = ["buy", "increase", "reduce", "sell", "hold", "wait"];
pub const THESIS_STATES: [&str; 5] = ["new", "supported", "weakened", "invalidated", "unchanged"];
pub const ORIGINS: [&str; 3] = ["model_run", "historical_reconstruction", "synthetic_test"];
const DECISION_KEYS: [&str; 11] = [
    "action",
    "symbol",
    "target_weight",
    "reasoning_summary",
    "hypothesis",
    "evidence_ids",
    "metric_refs",
    "alternatives",
    "risk_plan",
    "management",
    "uncertainties",
];

fn action_known(value: &Json) -> bool {
    matches!(value, Json::Str(text) if ACTIONS.contains(&text.as_str()))
}

fn object_keys(
    value: &Json,
    required: &[&str],
    optional: &[&str],
    label: &str,
) -> EpisodeResult<()> {
    let entries = match value {
        Json::Object(entries) => entries,
        _ => {
            return Err(EpisodeError::value(format!(
                "{label}: unknown or missing fields"
            )))
        }
    };
    let unknown = entries
        .iter()
        .any(|(key, _)| !required.contains(&key.as_str()) && !optional.contains(&key.as_str()));
    let missing = required
        .iter()
        .any(|key| !entries.iter().any(|(name, _)| name == key));
    if unknown || missing {
        return Err(EpisodeError::value(format!(
            "{label}: unknown or missing fields"
        )));
    }
    Ok(())
}

fn text_value(value: &Json, limit: usize, label: &str) -> EpisodeResult<String> {
    let text = match value {
        Json::Str(text) => text,
        _ => {
            return Err(EpisodeError::value(format!(
                "{label}: expected nonempty text up to {limit} characters"
            )))
        }
    };
    let stripped = py_strip(text);
    if stripped.is_empty() || text.chars().count() > limit {
        return Err(EpisodeError::value(format!(
            "{label}: expected nonempty text up to {limit} characters"
        )));
    }
    Ok(stripped.to_string())
}

fn text_list(
    value: &Json,
    maximum: usize,
    minimum: usize,
    limit: usize,
    label: &str,
) -> EpisodeResult<Vec<String>> {
    let items = match value {
        Json::Array(items) => items,
        _ => return Err(EpisodeError::value(format!("{label}: invalid list length"))),
    };
    if items.len() < minimum || items.len() > maximum {
        return Err(EpisodeError::value(format!("{label}: invalid list length")));
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(text_value(item, limit, label)?);
    }
    Ok(out)
}

fn number_value(
    value: &Json,
    low: f64,
    high: f64,
    range_text: &str,
    label: &str,
) -> EpisodeResult<f64> {
    let parsed = match value {
        Json::Int(digits) => digits.parse::<f64>().ok(),
        Json::Float(number) => Some(*number),
        _ => None,
    };
    let error = || EpisodeError::value(format!("{label}: expected finite number in {range_text}"));
    let number = parsed.ok_or_else(error)?;
    if !number.is_finite() || number < low || number > high {
        return Err(error());
    }
    Ok(number)
}

fn refs_value(
    value: &Json,
    allowed: &HashSet<String>,
    maximum: usize,
    label: &str,
) -> EpisodeResult<Vec<String>> {
    let refs = text_list(value, maximum, 0, 160, label)?;
    let unique: HashSet<&String> = refs.iter().collect();
    if unique.len() != refs.len() || refs.iter().any(|reference| !allowed.contains(reference)) {
        return Err(EpisodeError::value(format!(
            "{label}: duplicated or unobserved reference"
        )));
    }
    Ok(refs)
}

fn string_equal(left: &Json, right: &str) -> bool {
    matches!(left, Json::Str(text) if text == right)
}

static NULL: Json = Json::Null;
static EMPTY_OBJECT: Json = Json::Object(Vec::new());

fn field_or_null<'a>(value: &'a Json, key: &str) -> &'a Json {
    value.get(key).unwrap_or(&NULL)
}

/// `_position(portfolio, symbol)`: read ledger shape only.
fn position(portfolio: Option<&Json>, symbol: &Json) -> (Option<f64>, Option<f64>) {
    let zero = Json::Int("0".to_string());
    let Some(portfolio) = portfolio else {
        return (None, None);
    };
    if !matches!(portfolio, Json::Object(_)) {
        return (None, None);
    }
    let positions = field_or_null(portfolio, "positions");
    let row: &Json = match positions {
        Json::Array(items) => items
            .iter()
            .find(|item| {
                matches!(item, Json::Object(_))
                    && py_eq(item.get("symbol").unwrap_or(&NULL), symbol)
            })
            .unwrap_or(&EMPTY_OBJECT),
        Json::Object(_) => match symbol {
            Json::Str(text) => positions.get(text).unwrap_or(&zero),
            _ => &zero,
        },
        _ => &zero,
    };
    let quantity_json = if matches!(row, Json::Object(_)) {
        row.get("quantity").unwrap_or(&zero)
    } else {
        row
    };
    let quantity = match py_float(quantity_json) {
        Some(value) if value.is_finite() && value >= 0.0 => Some(value),
        _ => return (None, None),
    };
    let weights = match portfolio.get("actual_weights") {
        Some(value) => value,
        None => field_or_null(portfolio, "weights"),
    };
    let mut weight_json: Option<&Json> = None;
    if matches!(weights, Json::Object(_)) {
        if let Json::Str(text) = symbol {
            weight_json = weights.get(text);
        }
    }
    if weight_json.is_none() && matches!(row, Json::Object(_)) {
        weight_json = match row.get("weight") {
            Some(value) => Some(value),
            None => row.get("actual_weight"),
        };
    }
    let weight = match weight_json {
        None | Some(Json::Null) => None,
        Some(value) => match py_float(value) {
            Some(parsed) if parsed.is_finite() && parsed >= 0.0 => Some(parsed),
            _ => None,
        },
    };
    (quantity, weight)
}

/// `validate_decision(decision, *, symbols, evidence_ids, metric_refs, portfolio=None)`.
pub fn validate_decision(
    decision: &Json,
    symbols: &HashSet<String>,
    evidence_ids: &HashSet<String>,
    metric_refs: &HashSet<String>,
    portfolio: Option<&Json>,
) -> EpisodeResult<Json> {
    object_keys(decision, &DECISION_KEYS, &[], "decision")?;
    let mut result = decision.clone();
    let action = field_or_null(&result, "action").clone();
    let symbol = field_or_null(&result, "symbol").clone();
    let symbol_known = matches!(&symbol, Json::Str(text) if symbols.contains(text));
    if !action_known(&action) || !symbol_known {
        return Err(EpisodeError::value("decision: unknown action or symbol"));
    }
    let action_text = action.as_str().unwrap_or_default().to_string();
    let weight = match field_or_null(&result, "target_weight") {
        Json::Null => {
            if !matches!(action_text.as_str(), "hold" | "wait") {
                return Err(EpisodeError::value(
                    "target_weight: required for an exposure change",
                ));
            }
            None
        }
        value => Some(number_value(value, 0.0, 0.6, "0..0.6", "target_weight")?),
    };
    if matches!(action_text.as_str(), "buy" | "increase") && weight == Some(0.0) {
        return Err(EpisodeError::value(
            "target_weight: entry or increase must be positive",
        ));
    }
    if action_text == "sell" && weight != Some(0.0) {
        return Err(EpisodeError::value(
            "target_weight: sell requires a complete exit at zero",
        ));
    }
    let (quantity, current_weight) = position(portfolio, &symbol);
    if let Some(quantity) = quantity {
        if matches!(
            action_text.as_str(),
            "increase" | "reduce" | "sell" | "hold"
        ) && quantity == 0.0
        {
            return Err(EpisodeError::value("action: no position to manage"));
        }
        if matches!(action_text.as_str(), "buy" | "wait") && quantity > 0.0 {
            return Err(EpisodeError::value(
                "action: an existing position requires a management action",
            ));
        }
        if let Some(current) = current_weight {
            if action_text == "increase" && weight.unwrap_or(f64::NAN) <= current {
                return Err(EpisodeError::value(
                    "target_weight: increase must exceed current weight",
                ));
            }
            if action_text == "reduce" && weight.unwrap_or(f64::NAN) >= current {
                return Err(EpisodeError::value(
                    "target_weight: reduce must be below current weight",
                ));
            }
            if matches!(action_text.as_str(), "hold" | "wait") {
                if let Some(value) = weight {
                    if (value - current).abs() > 1e-9 {
                        return Err(EpisodeError::value(
                            "target_weight: hold/wait cannot change exposure",
                        ));
                    }
                }
            }
        }
    }
    set_key(
        &mut result,
        "target_weight",
        weight.map(Json::Float).unwrap_or(Json::Null),
    );
    let reasoning = text_value(
        field_or_null(&result, "reasoning_summary"),
        3000,
        "reasoning_summary",
    )?;
    set_key(&mut result, "reasoning_summary", Json::Str(reasoning));
    let hypothesis = text_value(field_or_null(&result, "hypothesis"), 1000, "hypothesis")?;
    set_key(&mut result, "hypothesis", Json::Str(hypothesis));
    let evidence = refs_value(
        field_or_null(&result, "evidence_ids"),
        evidence_ids,
        10,
        "evidence_ids",
    )?;
    set_key(
        &mut result,
        "evidence_ids",
        Json::Array(evidence.into_iter().map(Json::Str).collect()),
    );
    let metrics = refs_value(
        field_or_null(&result, "metric_refs"),
        metric_refs,
        20,
        "metric_refs",
    )?;
    set_key(
        &mut result,
        "metric_refs",
        Json::Array(metrics.into_iter().map(Json::Str).collect()),
    );
    let alternatives = match field_or_null(&result, "alternatives") {
        Json::Array(items) if (3..=ACTIONS.len()).contains(&items.len()) => items.clone(),
        _ => {
            return Err(EpisodeError::value(
                "alternatives: compare at least three distinct actions",
            ))
        }
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut normalized = Vec::with_capacity(alternatives.len());
    for alternative in &alternatives {
        object_keys(alternative, &["action", "reason"], &[], "alternative")?;
        let alt_action = field_or_null(alternative, "action");
        if !action_known(alt_action)
            || !seen.insert(alt_action.as_str().unwrap_or_default().to_string())
        {
            return Err(EpisodeError::value(
                "alternatives: invalid or duplicate action",
            ));
        }
        let reason = text_value(
            field_or_null(alternative, "reason"),
            1000,
            "alternative.reason",
        )?;
        let mut item = alternative.clone();
        set_key(&mut item, "reason", Json::Str(reason));
        normalized.push(item);
    }
    set_key(&mut result, "alternatives", Json::Array(normalized));
    let mut risk = match field_or_null(&result, "risk_plan") {
        Json::Object(_) => field_or_null(&result, "risk_plan").clone(),
        _ => return Err(EpisodeError::value("risk_plan: unknown or missing fields")),
    };
    object_keys(
        &risk,
        &["invalidation", "exit_conditions", "review_triggers"],
        &["max_loss_pct"],
        "risk_plan",
    )?;
    let invalidation = text_value(
        field_or_null(&risk, "invalidation"),
        1000,
        "risk_plan.invalidation",
    )?;
    set_key(&mut risk, "invalidation", Json::Str(invalidation));
    for key in ["exit_conditions", "review_triggers"] {
        let raw = field_or_null(&risk, key);
        let list_value = match raw {
            Json::Str(text) => Json::Array(vec![Json::Str(text.clone())]),
            other => other.clone(),
        };
        let label = format!("risk_plan.{key}");
        let items = text_list(&list_value, 10, 1, 1000, &label)?;
        set_key(
            &mut risk,
            key,
            Json::Array(items.into_iter().map(Json::Str).collect()),
        );
    }
    if let Some(value) = risk.get("max_loss_pct") {
        let value = number_value(value, 0.0, 100.0, "0..100", "risk_plan.max_loss_pct")?;
        set_key(&mut risk, "max_loss_pct", Json::Float(value));
    }
    set_key(&mut result, "risk_plan", risk);
    let mut management = match field_or_null(&result, "management") {
        Json::Object(_) => field_or_null(&result, "management").clone(),
        _ => return Err(EpisodeError::value("management: unknown or missing fields")),
    };
    object_keys(
        &management,
        &["what_changed", "prior_thesis_status", "why_action_now"],
        &[],
        "management",
    )?;
    let status = field_or_null(&management, "prior_thesis_status");
    if !matches!(status, Json::Str(text) if THESIS_STATES.contains(&text.as_str())) {
        return Err(EpisodeError::value(
            "management.prior_thesis_status: invalid status",
        ));
    }
    for key in ["what_changed", "why_action_now"] {
        let label = format!("management.{key}");
        let value = text_value(field_or_null(&management, key), 1500, &label)?;
        set_key(&mut management, key, Json::Str(value));
    }
    set_key(&mut result, "management", management);
    let uncertainties = text_list(
        field_or_null(&result, "uncertainties"),
        10,
        0,
        1000,
        "uncertainties",
    )?;
    set_key(
        &mut result,
        "uncertainties",
        Json::Array(uncertainties.into_iter().map(Json::Str).collect()),
    );
    Ok(result)
}

fn entries(value: &Json) -> Vec<Json> {
    match value {
        Json::Object(entries) => entries
            .iter()
            .map(|(key, item)| {
                let mut row = object(vec![("id", Json::Str(key.clone()))]);
                if matches!(item, Json::Object(_)) {
                    merge_into(&mut row, item);
                } else {
                    set_key(&mut row, "value", item.clone());
                }
                row
            })
            .collect(),
        Json::Array(items) => items
            .iter()
            .filter(|item| matches!(item, Json::Object(_)))
            .cloned()
            .collect(),
        _ => Vec::new(),
    }
}

fn identifier(row: &Json, names: &[&str]) -> Option<String> {
    for name in names {
        if let Some(Json::Str(text)) = row.get(name) {
            return Some(text.clone());
        }
    }
    None
}

fn contains(value: &Json, reference: &str, depth: usize) -> bool {
    if depth > 15 {
        return false;
    }
    match value {
        Json::Object(entries) => {
            entries.iter().any(|(key, _)| key == reference)
                || entries
                    .iter()
                    .any(|(_, item)| contains(item, reference, depth + 1))
        }
        Json::Array(items) => items
            .iter()
            .any(|item| contains(item, reference, depth + 1)),
        Json::Str(text) => text == reference,
        _ => false,
    }
}

fn short_ref(reference: &str) -> &str {
    reference
        .rsplit_once(':')
        .map(|(_, tail)| tail)
        .unwrap_or(reference)
}

fn metric_values(value: &Json, reference: &str, depth: usize) -> Vec<Json> {
    if depth > 15 {
        return Vec::new();
    }
    let mut found = Vec::new();
    match value {
        Json::Object(entries) => {
            if let Some((_, item)) = entries.iter().find(|(key, _)| key == reference) {
                match item {
                    Json::Object(_) => found.push(field_or_null(item, "value").clone()),
                    other => found.push(other.clone()),
                }
            }
            if identifier(value, &["metric_ref", "ref", "id"]).as_deref() == Some(reference)
                && value.get("value").is_some()
            {
                found.push(field_or_null(value, "value").clone());
            }
            if let Some(Json::Array(refs)) = value.get("metric_refs") {
                let listed = refs.iter().any(|item| string_equal(item, reference));
                if listed {
                    if let Some(Json::Object(metrics)) = value.get("metrics") {
                        let metric = metrics
                            .iter()
                            .find(|(key, _)| key == reference)
                            .map(|(_, item)| item)
                            .or_else(|| {
                                metrics
                                    .iter()
                                    .find(|(key, _)| key == short_ref(reference))
                                    .map(|(_, item)| item)
                            });
                        if let Some(metric) = metric {
                            if !is_none(metric) {
                                match metric {
                                    Json::Object(_) => {
                                        found.push(field_or_null(metric, "value").clone())
                                    }
                                    other => found.push(other.clone()),
                                }
                            }
                        }
                    }
                }
            }
            for (_, item) in entries {
                found.extend(metric_values(item, reference, depth + 1));
            }
        }
        Json::Array(items) => {
            for item in items {
                found.extend(metric_values(item, reference, depth + 1));
            }
        }
        _ => {}
    }
    found
}

fn review_present(review: &Json) -> (bool, bool) {
    let entries = match review {
        Json::Object(entries) if !entries.is_empty() => entries,
        _ => return (false, false),
    };
    let get = |key: &str| {
        entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    };
    let counterfactuals = get("counterfactuals")
        .or_else(|| get("counterfactual"))
        .or_else(|| get("benchmarks"));
    let explanation = [
        "summary",
        "thesis_outcome",
        "decision_errors",
        "analysis",
        "lessons",
        "outcome",
    ]
    .iter()
    .any(|key| get(key).map(truthy).unwrap_or(false));
    (explanation, counterfactuals.map(truthy).unwrap_or(false))
}

fn opportunity_present(value: &Json) -> bool {
    if !matches!(value, Json::Object(_)) {
        return false;
    }
    let event = ["event", "trigger", "observation"]
        .iter()
        .any(|key| matches!(value.get(key), Some(Json::Str(text)) if !py_strip(text).is_empty()));
    let thesis = ["hypothesis", "thesis"]
        .iter()
        .any(|key| matches!(value.get(key), Some(Json::Str(text)) if !py_strip(text).is_empty()));
    event && thesis
}

struct Checks {
    opportunity_recorded: bool,
    decisions_valid: bool,
    tool_traceable: bool,
    source_traceable: bool,
    metrics_traceable: bool,
    time_isolated: bool,
    generation_recorded: bool,
    entry_filled: bool,
    position_managed: bool,
    exit_filled: bool,
    final_position_flat: bool,
    outcome_recorded: bool,
    review_recorded: bool,
    counterfactual_recorded: bool,
}

impl Checks {
    fn to_json(&self) -> Json {
        object(vec![
            (
                "opportunity_recorded",
                Json::Bool(self.opportunity_recorded),
            ),
            ("decisions_valid", Json::Bool(self.decisions_valid)),
            ("tool_traceable", Json::Bool(self.tool_traceable)),
            ("source_traceable", Json::Bool(self.source_traceable)),
            ("metrics_traceable", Json::Bool(self.metrics_traceable)),
            ("time_isolated", Json::Bool(self.time_isolated)),
            ("generation_recorded", Json::Bool(self.generation_recorded)),
            ("entry_filled", Json::Bool(self.entry_filled)),
            ("position_managed", Json::Bool(self.position_managed)),
            ("exit_filled", Json::Bool(self.exit_filled)),
            ("final_position_flat", Json::Bool(self.final_position_flat)),
            ("outcome_recorded", Json::Bool(self.outcome_recorded)),
            ("review_recorded", Json::Bool(self.review_recorded)),
            (
                "counterfactual_recorded",
                Json::Bool(self.counterfactual_recorded),
            ),
        ])
    }
}

fn successful(tool: &Json) -> bool {
    if !matches!(tool, Json::Object(_)) {
        return false;
    }
    let status = tool.get("status").and_then(Json::as_str);
    let named = matches!(tool.get("name"), Some(Json::Str(_)));
    let call = tool.get("call_id").map(truthy).unwrap_or(false);
    matches!(status, Some("success" | "ok" | "completed"))
        && named
        && call
        && tool.get("result").is_some()
}

fn nested_stamp(item: &Json) -> Option<crate::time::Stamp> {
    let value = match item.get("available_at") {
        Some(value) => value,
        None => match item.get("as_of") {
            Some(value) => value,
            None => item.get("published_at").unwrap_or(&Json::Null),
        },
    };
    parse_when(value)
}

/// `assess_episode(trajectory, review=None)`.
pub fn assess_episode(trajectory: &Json, review: Option<&Json>) -> EpisodeResult<Json> {
    if !matches!(trajectory, Json::Object(_)) {
        return Err(EpisodeError::value("trajectory: expected object"));
    }
    let steps_value = match trajectory.get("steps") {
        Some(value) => value,
        None => trajectory.get("items").unwrap_or(&Json::Null),
    };
    let steps = match steps_value {
        Json::Array(items) if items.len() <= 2000 => items.clone(),
        Json::Array(_) => {
            return Err(EpisodeError::value(
                "trajectory.steps: expected at most 2000 steps",
            ))
        }
        _ => {
            return Err(EpisodeError::value(
                "trajectory.steps: expected at most 2000 steps",
            ))
        }
    };
    let origin = trajectory
        .get("sample_origin")
        .cloned()
        .unwrap_or_else(|| Json::Str("unknown".to_string()));
    let final_review = match review {
        Some(value) => value,
        None => trajectory.get("review").unwrap_or(&Json::Null),
    };
    let program_result = trajectory.get("program_result").unwrap_or(&Json::Null);
    let has_steps = !steps.is_empty();
    let mut checks = Checks {
        opportunity_recorded: opportunity_present(
            trajectory.get("opportunity").unwrap_or(&Json::Null),
        ),
        decisions_valid: has_steps,
        tool_traceable: has_steps,
        source_traceable: has_steps,
        metrics_traceable: has_steps,
        time_isolated: has_steps,
        generation_recorded: has_steps,
        entry_filled: false,
        position_managed: false,
        exit_filled: false,
        final_position_flat: false,
        outcome_recorded: trajectory.get("result").map(truthy).unwrap_or(false),
        review_recorded: false,
        counterfactual_recorded: false,
    };
    let mut gaps: Vec<String> = Vec::new();
    let mut prior_as_of: Option<crate::time::Stamp> = None;
    let mut entry_time: Option<crate::time::Stamp> = None;
    let mut exited = false;
    let mut symbols: HashSet<String> = HashSet::new();
    if let Some(Json::Array(items)) = trajectory.get("symbols") {
        for item in items {
            if let Json::Str(text) = item {
                symbols.insert(text.clone());
            }
        }
    }
    for row in &steps {
        if let Json::Object(_) = row {
            if let Some(Json::Object(decision)) = row.get("decision") {
                if let Some(Json::Str(symbol)) = decision
                    .iter()
                    .find(|(key, _)| key == "symbol")
                    .map(|(_, value)| value)
                {
                    symbols.insert(symbol.clone());
                }
            }
        }
    }
    let mut all_declined = has_steps;
    let mut final_portfolio: Option<Json> = None;
    for (index, row) in steps.iter().enumerate() {
        let number = index + 1;
        if !matches!(row, Json::Object(_)) {
            checks.decisions_valid = false;
            gaps.push(format!("步骤 {number} 不是结构化记录。"));
            continue;
        }
        let label = match row.get("step_id") {
            Some(value) => py_str(value),
            None => number.to_string(),
        };
        let decision_raw = row
            .get("decision")
            .cloned()
            .unwrap_or_else(|| Json::Object(Vec::new()));
        let as_of = row.get("as_of").and_then(parse_when);
        if as_of.is_none()
            || prior_as_of
                .map(|prior| as_of.map(|current| current <= prior).unwrap_or(false))
                .unwrap_or(false)
        {
            checks.time_isolated = false;
            gaps.push(format!("步骤 {label} 的决策时钟缺失或未严格递增。"));
        }
        if let Some(current) = as_of {
            prior_as_of = Some(current);
        }
        let evidence_entries = entries(row.get("evidence").unwrap_or(&Json::Null));
        let metric_entries = entries(row.get("metrics").unwrap_or(&Json::Null));
        let mut eids: HashSet<String> = HashSet::new();
        for item in &evidence_entries {
            if let Some(id) = identifier(item, &["evidence_id", "source_id", "id"]) {
                eids.insert(id);
            }
        }
        let mut mids: HashSet<String> = HashSet::new();
        for item in &metric_entries {
            if let Some(id) = identifier(item, &["metric_ref", "ref", "id"]) {
                mids.insert(id);
            }
        }
        let decision = match validate_decision(
            &decision_raw,
            &symbols,
            &eids,
            &mids,
            row.get("portfolio_before"),
        ) {
            Ok(value) => value,
            Err(error) => {
                checks.decisions_valid = false;
                gaps.push(format!(
                    "步骤 {label} 的公开决策契约不完整：{}",
                    error.message()
                ));
                Json::Object(Vec::new())
            }
        };
        let action = decision.get("action").cloned().unwrap_or(Json::Null);
        all_declined = all_declined && string_equal(&action, "wait");
        let tools_all = row
            .get("tools")
            .cloned()
            .unwrap_or_else(|| Json::Array(Vec::new()));
        let successful_tools: Vec<Json> = match &tools_all {
            Json::Array(items) => items
                .iter()
                .filter(|tool| successful(tool))
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        if successful_tools.is_empty() {
            checks.tool_traceable = false;
            gaps.push(format!("步骤 {label} 缺少实际成功工具调用账本。"));
        }
        for tool in &successful_tools {
            let tool_time = tool.get("as_of").and_then(parse_when);
            if tool_time.is_none()
                || as_of.is_none()
                || tool_time
                    .map(|time| as_of.map(|decided| time > decided).unwrap_or(false))
                    .unwrap_or(false)
            {
                checks.time_isolated = false;
                let name = tool.get("name").map(py_str).unwrap_or_default();
                gaps.push(format!(
                    "步骤 {label} 的工具 {name} 缺少模拟时钟或含决策时点之后的信息。"
                ));
            }
        }
        let evidence_refs = decision
            .get("evidence_ids")
            .cloned()
            .unwrap_or_else(|| Json::Array(Vec::new()));
        let metric_refs = decision
            .get("metric_refs")
            .cloned()
            .unwrap_or_else(|| Json::Array(Vec::new()));
        for (key, entries_list, names, check, is_metric) in [
            (
                "evidence_ids",
                &evidence_entries,
                ["evidence_id", "source_id", "id"],
                "source_traceable",
                false,
            ),
            (
                "metric_refs",
                &metric_entries,
                ["metric_ref", "ref", "id"],
                "metrics_traceable",
                true,
            ),
        ] {
            let refs_value = if key == "evidence_ids" {
                &evidence_refs
            } else {
                &metric_refs
            };
            let refs = match refs_value {
                Json::Array(items) => items.clone(),
                _ => Vec::new(),
            };
            if refs.is_empty() {
                match check {
                    "source_traceable" => checks.source_traceable = false,
                    _ => checks.metrics_traceable = false,
                }
                gaps.push(format!(
                    "步骤 {label} 未引用{}。",
                    if key == "evidence_ids" {
                        "调查证据"
                    } else {
                        "行情指标"
                    }
                ));
            }
            for reference in &refs {
                let reference_text = reference.as_str().unwrap_or_default().to_string();
                let item = entries_list.iter().find(|entry| {
                    identifier(entry, &names).as_deref() == Some(reference_text.as_str())
                });
                let bound = item.is_some()
                    && successful_tools.iter().any(|tool| {
                        contains(
                            tool.get("result").unwrap_or(&Json::Null),
                            &reference_text,
                            0,
                        )
                    });
                if !bound {
                    match check {
                        "source_traceable" => checks.source_traceable = false,
                        _ => checks.metrics_traceable = false,
                    }
                    gaps.push(format!(
                        "步骤 {label} 的 {reference_text} 无法对应本轮实际工具结果。"
                    ));
                    continue;
                }
                let item = item.unwrap();
                if is_metric {
                    let item_value = item.get("value");
                    let value_bound = item_value.is_some()
                        && successful_tools.iter().any(|tool| {
                            metric_values(
                                tool.get("result").unwrap_or(&Json::Null),
                                &reference_text,
                                0,
                            )
                            .iter()
                            .any(|candidate| py_eq(candidate, item_value.unwrap()))
                        });
                    if !value_bound {
                        checks.metrics_traceable = false;
                        gaps.push(format!(
                            "步骤 {label} 的 {reference_text} 数值与工具原返回未绑定或不一致。"
                        ));
                    }
                }
                let stamp = nested_stamp(item);
                if stamp.is_none()
                    || as_of.is_none()
                    || stamp
                        .map(|time| as_of.map(|decided| time > decided).unwrap_or(false))
                        .unwrap_or(false)
                {
                    checks.time_isolated = false;
                    gaps.push(format!(
                        "步骤 {label} 的 {reference_text} 缺少可得时间或在决策之后才可得。"
                    ));
                }
            }
        }
        let generation = match row.get("generation") {
            Some(value) => value.clone(),
            None => trajectory
                .get("generation")
                .cloned()
                .unwrap_or_else(|| Json::Object(Vec::new())),
        };
        let generation_ok = matches!(generation, Json::Object(_))
            && generation.get("run_id").map(truthy).unwrap_or(false)
            && generation.get("model").map(truthy).unwrap_or(false);
        if !generation_ok {
            checks.generation_recorded = false;
        }
        let symbol = decision.get("symbol").cloned().unwrap_or(Json::Null);
        let (before_quantity, _) = position(row.get("portfolio_before"), &symbol);
        if entry_time.is_some()
            && as_of.is_some()
            && matches!((entry_time, as_of), (Some(entry), Some(decided)) if decided >= entry)
            && before_quantity
                .map(|quantity| quantity != 0.0)
                .unwrap_or(false)
            && matches!(action.as_str(), Some("hold" | "increase" | "reduce"))
        {
            checks.position_managed = true;
        }
        let fills = row
            .get("fills")
            .cloned()
            .unwrap_or_else(|| Json::Array(Vec::new()));
        if let Json::Array(items) = fills {
            for fill in &items {
                if !matches!(fill, Json::Object(_)) {
                    continue;
                }
                if !fill
                    .get("symbol")
                    .map(|value| py_eq(value, &symbol))
                    .unwrap_or(false)
                {
                    continue;
                }
                let quantity =
                    py_float(fill.get("quantity").unwrap_or(&Json::Int("0".to_string())));
                let price = py_float(fill.get("price").unwrap_or(&Json::Int("0".to_string())));
                let valid_fill = quantity
                    .map(|value| value > 0.0 && value.is_finite())
                    .unwrap_or(false)
                    && price
                        .map(|value| value > 0.0 && value.is_finite())
                        .unwrap_or(false);
                if !valid_fill {
                    continue;
                }
                let execution_raw = match fill.get("execution_date") {
                    Some(value) => value,
                    None => row.get("execution_date").unwrap_or(&Json::Null),
                };
                let execution = parse_when(execution_raw);
                if execution.is_none()
                    || as_of.is_none()
                    || matches!((execution, as_of), (Some(execution), Some(decided)) if execution <= decided)
                {
                    checks.time_isolated = false;
                    gaps.push(format!("步骤 {label} 的成交缺少晚于决策的执行时间。"));
                }
                if string_equal(fill.get("side").unwrap_or(&Json::Null), "buy") {
                    checks.entry_filled = true;
                    if entry_time.is_none() {
                        entry_time = execution;
                    }
                }
                if string_equal(fill.get("side").unwrap_or(&Json::Null), "sell")
                    && checks.entry_filled
                {
                    exited = true;
                }
            }
        }
        if let Some(value) = row.get("portfolio_after") {
            final_portfolio = Some(value.clone());
        }
    }
    if let Some(Json::Object(_)) = final_portfolio {
        if !symbols.is_empty() {
            let portfolio = final_portfolio.as_ref().unwrap();
            let positions = portfolio.get("positions").unwrap_or(&Json::Null);
            let mut portfolio_symbols: HashSet<String> = HashSet::new();
            match positions {
                Json::Object(entries) => {
                    for (key, _) in entries {
                        portfolio_symbols.insert(key.clone());
                    }
                }
                Json::Array(items) => {
                    for item in items {
                        if let Some(Json::Str(symbol)) = item.get("symbol") {
                            portfolio_symbols.insert(symbol.clone());
                        }
                    }
                }
                _ => {}
            }
            let mut flat = true;
            for symbol in symbols.union(&portfolio_symbols) {
                let (quantity, _) = position(Some(portfolio), &Json::Str(symbol.clone()));
                if quantity != Some(0.0) {
                    flat = false;
                    break;
                }
            }
            // A list position row without a string symbol (or with a non-string symbol) is
            // addressed by that raw value in Python (`_position(portfolio, row.get("symbol"))`).
            if flat {
                if let Json::Array(items) = positions {
                    for item in items {
                        if !matches!(item, Json::Object(_)) {
                            continue;
                        }
                        if matches!(item.get("symbol"), Some(Json::Str(_))) {
                            continue;
                        }
                        let raw_symbol = item.get("symbol").cloned().unwrap_or(Json::Null);
                        let (quantity, _) = position(Some(portfolio), &raw_symbol);
                        if quantity != Some(0.0) {
                            flat = false;
                            break;
                        }
                    }
                }
            }
            checks.final_position_flat = flat;
        }
    }
    checks.exit_filled = exited && checks.final_position_flat;
    let (reviewed, counterfactual) = review_present(final_review);
    checks.review_recorded = reviewed;
    checks.counterfactual_recorded = counterfactual;
    if matches!(program_result, Json::Object(_))
        && program_result
            .get("counterfactuals")
            .map(truthy)
            .unwrap_or(false)
    {
        checks.counterfactual_recorded = true;
    }
    let lifecycle = checks.entry_filled
        && checks.position_managed
        && checks.exit_filled
        && checks.final_position_flat;
    let origin_text = origin.as_str().map(|text| text.to_string());
    let kind = if lifecycle {
        "closed_trade_episode"
    } else if all_declined && !checks.entry_filled {
        "declined_opportunity"
    } else if checks.entry_filled {
        "open_trade_episode"
    } else {
        "incomplete_episode"
    };
    let base_keys = [
        "opportunity_recorded",
        "decisions_valid",
        "tool_traceable",
        "source_traceable",
        "metrics_traceable",
        "time_isolated",
        "outcome_recorded",
        "review_recorded",
        "counterfactual_recorded",
    ];
    let base_ok = base_keys.iter().all(|key| match *key {
        "opportunity_recorded" => checks.opportunity_recorded,
        "decisions_valid" => checks.decisions_valid,
        "tool_traceable" => checks.tool_traceable,
        "source_traceable" => checks.source_traceable,
        "metrics_traceable" => checks.metrics_traceable,
        "time_isolated" => checks.time_isolated,
        "outcome_recorded" => checks.outcome_recorded,
        "review_recorded" => checks.review_recorded,
        "counterfactual_recorded" => checks.counterfactual_recorded,
        _ => false,
    });
    let origin_known = origin_text
        .as_deref()
        .map(|text| ORIGINS.contains(&text))
        .unwrap_or(false);
    let complete = origin_known && base_ok && (lifecycle || kind == "declined_opportunity");
    let labels = [
        ("opportunity_recorded", "缺少机会发现记录。"),
        ("entry_filled", "没有实际模拟买入成交。"),
        (
            "position_managed",
            "没有入场后下一时点的持仓观察或增减仓管理。",
        ),
        ("exit_filled", "没有完成清仓退出。"),
        ("outcome_recorded", "缺少程序记录的结果。"),
        ("review_recorded", "缺少对决策与假设的事后复盘。"),
        ("counterfactual_recorded", "缺少显式反事实比较。"),
    ];
    for (key, label) in labels {
        let value = match key {
            "opportunity_recorded" => checks.opportunity_recorded,
            "entry_filled" => checks.entry_filled,
            "position_managed" => checks.position_managed,
            "exit_filled" => checks.exit_filled,
            "outcome_recorded" => checks.outcome_recorded,
            "review_recorded" => checks.review_recorded,
            "counterfactual_recorded" => checks.counterfactual_recorded,
            _ => false,
        };
        if !value
            && !(kind == "declined_opportunity"
                && matches!(key, "entry_filled" | "position_managed" | "exit_filled"))
        {
            gaps.push(label.to_string());
        }
    }
    if !origin_known {
        gaps.push("样本来源类型未登记，不能归为真实模型运行或历史重建。".to_string());
    }
    if origin_text.as_deref() == Some("model_run") && !checks.generation_recorded {
        gaps.push("缺少实际模型运行 ID 或模型标识。".to_string());
    }
    let mut deduped: Vec<String> = Vec::new();
    for gap in gaps {
        if !deduped.contains(&gap) {
            deduped.push(gap);
        }
    }
    let countable = complete
        && lifecycle
        && origin_text.as_deref() == Some("model_run")
        && checks.generation_recorded;
    Ok(obj_owned(vec![
        (
            "episode_id".to_string(),
            trajectory
                .get("episode_id")
                .cloned()
                .unwrap_or(Json::Null),
        ),
        ("sample_origin".to_string(), origin),
        ("sample_kind".to_string(), Json::Str(kind.to_string())),
        (
            "research_chain_complete".to_string(),
            Json::Bool(complete),
        ),
        ("structurally_complete".to_string(), Json::Bool(complete)),
        ("lifecycle_complete".to_string(), Json::Bool(lifecycle)),
        ("countable_model_episode".to_string(), Json::Bool(countable)),
        ("checks".to_string(), checks.to_json()),
        (
            "gaps".to_string(),
            Json::Array(deduped.into_iter().map(Json::Str).collect()),
        ),
        (
            "domain_quality_review".to_string(),
            object(vec![
                ("status", Json::Str("pending_human".to_string())),
                (
                    "scope",
                    Json::Str(
                        "证据解释、假设合理性、交易取舍与反事实质量须人工审阅；收益不作为正确性或能力证明。"
                            .to_string(),
                    ),
                ),
            ]),
        ),
    ]))
}

fn json_block(value: &Json) -> EpisodeResult<String> {
    dumps_pretty(value).map_err(EpisodeError::value)
}

fn default_or(value: Option<&Json>, fallback: &str) -> String {
    match value {
        Some(value) => py_str(value),
        None => fallback.to_string(),
    }
}

fn joined_refs(value: Option<&Json>) -> String {
    match value {
        Some(Json::Array(items)) if !items.is_empty() => {
            items.iter().map(py_str).collect::<Vec<_>>().join(", ")
        }
        _ => "未记录".to_string(),
    }
}

/// `render_episode(trajectory, review=None)`.
pub fn render_episode(trajectory: &Json, review: Option<&Json>) -> EpisodeResult<String> {
    let assessment = assess_episode(trajectory, review)?;
    let origins = [
        ("model_run", "实际模型运行记录"),
        ("historical_reconstruction", "事后历史重建"),
        ("synthetic_test", "合成测试记录"),
    ];
    let origin_key = assessment
        .get("sample_origin")
        .and_then(Json::as_str)
        .unwrap_or("");
    let origin_label = origins
        .iter()
        .find(|(key, _)| *key == origin_key)
        .map(|(_, label)| *label)
        .unwrap_or("未登记");
    let kind = assessment
        .get("sample_kind")
        .and_then(Json::as_str)
        .unwrap_or("未登记");
    let mut lines: Vec<String> = vec![
        "# 完整交易研究轨迹".to_string(),
        String::new(),
        format!(
            "Episode：{}",
            default_or(trajectory.get("episode_id"), "未登记")
        ),
        format!("样本来源：{origin_label}；类型：{kind}"),
        String::new(),
        "公开判断记录包括假设、证据联系、备选方案和修订；不记录模型私有思维链。".to_string(),
        String::new(),
        "## 机会发现".to_string(),
        String::new(),
        json_block(trajectory.get("opportunity").unwrap_or(&EMPTY_OBJECT))?,
        String::new(),
        "## 决策当时的调查与执行".to_string(),
        String::new(),
    ];
    let steps = match trajectory.get("steps") {
        Some(value) => value,
        None => trajectory.get("items").unwrap_or(&NULL),
    };
    if let Json::Array(steps) = steps {
        for (index, row) in steps.iter().enumerate() {
            if !matches!(row, Json::Object(_)) {
                continue;
            }
            let number = index + 1;
            let decision = match row.get("decision") {
                Some(value @ Json::Object(_)) => value,
                _ => &NULL,
            };
            let action = default_or(decision.get("action"), "动作未登记");
            let as_of = default_or(row.get("as_of"), "时点未登记");
            lines.push(format!("### {number}. {as_of} · {action}"));
            lines.push(String::new());
            lines.push(format!(
                "假设：{}",
                default_or(decision.get("hypothesis"), "未记录")
            ));
            lines.push(String::new());
            lines.push(format!(
                "公开判断依据：{}",
                default_or(decision.get("reasoning_summary"), "未记录")
            ));
            lines.push(String::new());
            lines.push(format!(
                "证据引用：{}",
                joined_refs(decision.get("evidence_ids"))
            ));
            lines.push(String::new());
            lines.push(format!(
                "指标引用：{}",
                joined_refs(decision.get("metric_refs"))
            ));
            lines.push(String::new());
            lines.push("**备选行动及取舍**".to_string());
            lines.push(String::new());
            if let Some(Json::Array(alternatives)) = decision.get("alternatives") {
                for alternative in alternatives {
                    if matches!(alternative, Json::Object(_)) {
                        let alt_action = alternative
                            .get("action")
                            .map(py_str)
                            .unwrap_or_else(|| "None".to_string());
                        let alt_reason = alternative
                            .get("reason")
                            .map(py_str)
                            .unwrap_or_else(|| "".to_string());
                        lines.push(format!("- {alt_action}：{alt_reason}"));
                    }
                }
            }
            lines.extend(
                ["", "**持仓管理与假设修订**", "", "```json"]
                    .iter()
                    .map(|text| text.to_string()),
            );
            lines.push(json_block(
                decision
                    .get("management")
                    .unwrap_or(&Json::Object(Vec::new())),
            )?);
            lines.extend(
                ["```", "", "**风险、退出条件与再检查触发器**", "", "```json"]
                    .iter()
                    .map(|text| text.to_string()),
            );
            lines.push(json_block(
                decision
                    .get("risk_plan")
                    .unwrap_or(&Json::Object(Vec::new())),
            )?);
            lines.extend(
                ["```", "", "**未知项**", ""]
                    .iter()
                    .map(|text| text.to_string()),
            );
            lines.push(json_block(
                decision
                    .get("uncertainties")
                    .unwrap_or(&Json::Array(Vec::new())),
            )?);
            lines.extend(
                ["", "**当时可见的来源与精确指标**", "", "```json"]
                    .iter()
                    .map(|text| text.to_string()),
            );
            let visible = object(vec![
                (
                    "evidence",
                    row.get("evidence")
                        .cloned()
                        .unwrap_or_else(|| Json::Array(Vec::new())),
                ),
                (
                    "metrics",
                    row.get("metrics")
                        .cloned()
                        .unwrap_or_else(|| Json::Object(Vec::new())),
                ),
            ]);
            lines.push(json_block(&visible)?);
            lines.extend(
                [
                    "```",
                    "",
                    "**程序账本：决策目标、前后持仓及实际模拟成交**",
                    "",
                    "```json",
                ]
                .iter()
                .map(|text| text.to_string()),
            );
            let ledger = object(vec![
                (
                    "symbol",
                    decision.get("symbol").cloned().unwrap_or(Json::Null),
                ),
                (
                    "target_weight",
                    decision.get("target_weight").cloned().unwrap_or(Json::Null),
                ),
                (
                    "execution_date",
                    row.get("execution_date").cloned().unwrap_or(Json::Null),
                ),
                (
                    "portfolio_before",
                    row.get("portfolio_before").cloned().unwrap_or(Json::Null),
                ),
                (
                    "portfolio_after",
                    row.get("portfolio_after").cloned().unwrap_or(Json::Null),
                ),
                (
                    "fills",
                    row.get("fills")
                        .cloned()
                        .unwrap_or_else(|| Json::Array(Vec::new())),
                ),
            ]);
            lines.push(json_block(&ledger)?);
            lines.extend(
                ["```", "", "**实际工具调用与返回**", "", "```json"]
                    .iter()
                    .map(|text| text.to_string()),
            );
            lines.push(json_block(
                row.get("tools").unwrap_or(&Json::Array(Vec::new())),
            )?);
            lines.extend(
                ["```", "", "**运行标识**", "", "```json"]
                    .iter()
                    .map(|text| text.to_string()),
            );
            lines.push(json_block(
                row.get("generation").unwrap_or(&Json::Object(Vec::new())),
            )?);
            lines.extend(["```", ""].iter().map(|text| text.to_string()));
        }
    }
    let final_review = match review {
        Some(value) => value,
        None => trajectory.get("review").unwrap_or(&Json::Null),
    };
    lines.extend(
        [
            "## 事后结果",
            "",
            "以下结果和反事实不属于前述决策当时的信息。",
            "",
            "```json",
        ]
        .iter()
        .map(|text| text.to_string()),
    );
    lines.push(json_block(
        trajectory
            .get("result")
            .unwrap_or(&Json::Object(Vec::new())),
    )?);
    lines.extend(
        ["```", "", "## 程序计算的反事实比较", "", "```json"]
            .iter()
            .map(|text| text.to_string()),
    );
    lines.push(json_block(
        trajectory
            .get("program_result")
            .unwrap_or(&Json::Object(Vec::new())),
    )?);
    lines.extend(
        ["```", "", "## 公开复盘与反事实解释", "", "```json"]
            .iter()
            .map(|text| text.to_string()),
    );
    lines.push(json_block(final_review)?);
    lines.extend(
        ["```", "", "## 完整性验收", ""]
            .iter()
            .map(|text| text.to_string()),
    );
    let structurally = assessment
        .get("structurally_complete")
        .map(truthy)
        .unwrap_or(false);
    let lifecycle = assessment
        .get("lifecycle_complete")
        .map(truthy)
        .unwrap_or(false);
    lines.push(format!(
        "结构闭环：{}；完整买入、管理、退出生命周期：{}。",
        if structurally { "通过" } else { "未通过" },
        if lifecycle { "是" } else { "否" }
    ));
    lines.extend(
        [
            "",
            "领域质量：待人工审阅。结构检查不会自动判定投资判断正确或批准学习。",
            "",
        ]
        .iter()
        .map(|text| text.to_string()),
    );
    if let Some(Json::Array(gaps)) = assessment.get("gaps") {
        for gap in gaps {
            lines.push(format!("- {}", py_str(gap)));
        }
    }
    Ok(lines.join("\n").trim_end().to_string() + "\n")
}

fn redact_text(text: &str) -> String {
    static KEY_PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = KEY_PATTERN.get_or_init(|| Regex::new(r"sk-[A-Za-z0-9_-]{12,}").expect("regex"));
    let mut result = text.to_string();
    for name in ["LLM_API_KEY", "FEISHU_APP_SECRET"] {
        if let Ok(key) = std::env::var(name) {
            if !key.is_empty() {
                result = result.replace(&key, "[REDACTED]");
            }
        }
    }
    pattern.replace_all(&result, "[REDACTED]").into_owned()
}

/// `agent.clean(value)`: redact credentials before persistence, context or terminal output.
pub fn clean(value: &Json) -> EpisodeResult<Json> {
    let text = dump_allow_nan(value)?;
    let redacted = redact_text(&text);
    Json::parse(&redacted).map_err(EpisodeError::value)
}

fn dump_allow_nan(value: &Json) -> EpisodeResult<String> {
    // `clean` dumps with `allow_nan=False` and `default=str`; JSON values are always
    // serializable here, and non-finite floats must raise.
    dumps_default(value).map_err(EpisodeError::value)
}

/// `agent.encoded(value)`: compact-free default-separator JSON of the redacted value.
pub fn encoded(value: &Json) -> EpisodeResult<String> {
    let cleaned = clean(value)?;
    dumps_default(&cleaned).map_err(EpisodeError::value)
}
