//! Rust port of `src/qagent/strategy.py`. Parameters are `serde_json::Value` so Python's
//! `int`/`float` checks and arbitrary-value errors survive; the recording covers the JSON domain
//! (pandas `DatetimeIndex`/`DataFrame` success paths are not recordable through the bridge).
#![forbid(unsafe_code)]
use serde_json::{Map, Value};
use std::collections::HashSet;
#[rustfmt::skip]
const INVESTED_WEIGHT: f64 = 0.99;
#[rustfmt::skip]
fn only<'a>(o: &'a Map<String, Value>, key: &str) -> Option<&'a Value> { (o.len() == 1).then(|| o.get(key)).flatten() }
#[rustfmt::skip]
fn num_marker(o: &Map<String, Value>) -> Option<f64> {
    Some(match only(o, "$num")?.as_str()? { "NaN" => f64::NAN, "Infinity" => f64::INFINITY, "-Infinity" => f64::NEG_INFINITY, "-0" => -0.0, _ => return None })
}
/// Python `repr(float)`; Rust's `{:?}` is shortest-roundtrip, only exponent shape differs.
#[rustfmt::skip]
fn float_repr(x: f64) -> String {
    if x.is_nan() { return "nan".into(); }
    if x.is_infinite() { return if x > 0.0 { "inf" } else { "-inf" }.into(); }
    if x == 0.0 { return if x.is_sign_negative() { "-0.0" } else { "0.0" }.into(); }
    let t = format!("{x:?}");
    match t.split_once('e') {
        Some((m, e)) => { let (s, d) = match e.strip_prefix('-') { Some(r) => ("-", r), None => ("+", e.strip_prefix('+').unwrap_or(e)) }; format!("{m}e{s}{d:0>2}") }
        None => t,
    }
}
#[rustfmt::skip]
fn nonprint(c: char) -> bool {
    let u = c as u32;
    c != ' ' && (c.is_control() || matches!(u, 0xad | 0xa0 | 0x61c | 0x180e | 0x200b..=0x200f | 0x2028..=0x202f | 0x2060..=0x206f | 0xfeff | 0xfff9..=0xfffb | 0xe000..=0xf8ff))
}
#[rustfmt::skip]
fn escape(c: char) -> String {
    let u = c as u32;
    if u <= 0xff { format!("\\x{u:02x}") } else if u <= 0xffff { format!("\\u{u:04x}") } else { format!("\\U{u:08x}") }
}
#[rustfmt::skip]
fn str_repr(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::from(q);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"), '\t' => out.push_str("\\t"), '\n' => out.push_str("\\n"), '\r' => out.push_str("\\r"),
            c if c == q => out.extend(['\\', c]),
            c if nonprint(c) => out.push_str(&escape(c)),
            c => out.push(c),
        }
    }
    out.push(q);
    out
}
#[rustfmt::skip]
fn repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True".into() } else { "False".into() },
        Value::Number(n) => n.as_i64().map(|i| i.to_string()).or_else(|| n.as_u64().map(|u| u.to_string())).unwrap_or_else(|| float_repr(n.as_f64().unwrap_or(f64::NAN))),
        Value::String(s) => str_repr(s),
        Value::Array(a) => format!("[{}]", a.iter().map(repr).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => {
            if let Some(x) = num_marker(o) { return float_repr(x); }
            if let Some(d) = only(o, "$int").and_then(Value::as_str) { return d.into(); }
            format!("{{{}}}", o.iter().map(|(k, x)| format!("{}: {}", str_repr(k), repr(x))).collect::<Vec<_>>().join(", "))
        }
    }
}
/// Python `str(v)`: a string is its text, anything else is `repr`.
#[rustfmt::skip]
fn py_str(v: &Value) -> String {
    match v { Value::String(s) => s.clone(), other => repr(other) }
}
#[rustfmt::skip]
fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType", Value::Bool(_) => "bool", Value::String(_) => "str", Value::Array(_) => "list",
        Value::Number(n) => if n.is_f64() { "float" } else { "int" },
        Value::Object(o) => match (only(o, "$num"), only(o, "$int")) { (Some(_), _) => "float", (_, Some(_)) => "int", _ => "dict" },
    }
}
#[rustfmt::skip]
fn type_error(t: &str) -> String { format!("TypeError: float() argument must be a string or a real number, not '{t}'") }
#[rustfmt::skip]
fn value_error(s: &str) -> String { format!("ValueError: could not convert string to float: {}", str_repr(s)) }
#[rustfmt::skip]
fn big_to_float(d: &str) -> Result<f64, String> {
    match d.parse::<f64>() { Ok(x) if x.is_finite() => Ok(x), _ => Err("OverflowError: int too large to convert to float".into()) }
}
/// Python `float(v)` for a JSON/marker value: surrounding whitespace, `inf`/`nan`, digit underscores.
#[rustfmt::skip]
fn py_float(v: &Value) -> Result<f64, String> {
    match v {
        Value::Null => Err(type_error("NoneType")),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => Ok(match (n.as_i64(), n.as_u64(), n.as_f64()) { (Some(i), _, _) => i as f64, (_, Some(u), _) => u as f64, (_, _, Some(f)) => f, _ => f64::NAN }),
        Value::String(s) => {
            let t = s.trim();
            let chars: Vec<char> = t.chars().collect();
            let mut clean = String::with_capacity(t.len());
            for (i, &c) in chars.iter().enumerate() {
                if c != '_' { clean.push(c); }
                else if i == 0 || i + 1 == chars.len() || !chars[i - 1].is_ascii_digit() || !chars[i + 1].is_ascii_digit() { return Err(value_error(s)); }
            }
            clean.parse::<f64>().map_err(|_| value_error(s))
        }
        Value::Array(_) => Err(type_error("list")),
        Value::Object(o) => match (num_marker(o), only(o, "$int").and_then(Value::as_str)) {
            (Some(x), _) => Ok(x),
            (_, Some(d)) => big_to_float(d),
            _ => Err(type_error(type_name(v))),
        },
    }
}
/// `top_k` as Python validates it: `type(top_k) is int` and `top_k >= 1`; returns the largest rank
/// admitted and the float divisor (converted only when a positive rank is divided).
#[rustfmt::skip]
fn parse_top_k(v: &Value) -> Result<(i64, Result<f64, String>), String> {
    let bad = || "ValueError: top_k must be a positive integer".to_string();
    let (cover, divisor) = match v {
        Value::Number(n) if !n.is_f64() => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => (i, Ok(i as f64)),
            (_, Some(u)) if u <= i64::MAX as u64 => (u as i64, Ok(u as f64)),
            (_, Some(u)) => (i64::MAX, big_to_float(&u.to_string())),
            _ => return Err(bad()),
        },
        Value::Object(o) => {
            let Some(d) = only(o, "$int").and_then(Value::as_str) else { return Err(bad()); };
            let c = d.strip_prefix('+').unwrap_or(d);
            if c.is_empty() || !c.bytes().all(|b| b.is_ascii_digit()) || c.bytes().all(|b| b == b'0') { return Err(bad()); }
            match c.parse::<i64>() { Ok(i) => (i, Ok(i as f64)), Err(_) => (i64::MAX, big_to_float(c)) }
        }
        _ => return Err(bad()),
    };
    if cover < 1 { Err(bad()) } else { Ok((cover, divisor)) }
}
#[rustfmt::skip]
fn items_error(v: &Value) -> String { format!("AttributeError: '{}' object has no attribute 'items'", type_name(v)) }
/// Ports of `validate_calendar` (`:13`) and `weekly_schedule` (`:22`); JSON values are rejected.
#[rustfmt::skip]
pub fn validate_calendar(calendar: Value) -> Result<Value, String> { let _ = &calendar; Err("ValueError: Invalid trading calendar".into()) }
#[rustfmt::skip]
pub fn weekly_schedule(calendar: Value) -> Result<Value, String> { let _ = &calendar; Err("ValueError: Invalid trading calendar".into()) }
/// Port of `rank_momentum` (`:29`).
#[rustfmt::skip]
pub fn rank_momentum(momentum: Value, top_k: Value) -> Result<Value, String> {
    let (cover, divisor) = parse_top_k(&top_k)?;
    let mut values: Vec<(String, f64)> = Vec::new();
    match &momentum {
        Value::Object(o) if ["$num", "$int"].iter().any(|m| only(o, m).is_some()) => return Err(items_error(&momentum)),
        Value::Object(o) => for (symbol, value) in o { values.push((symbol.clone(), py_float(value)?)); },
        other => return Err(items_error(other)),
    }
    let unique: HashSet<&str> = values.iter().map(|(s, _)| s.as_str()).collect();
    if unique.len() != values.len() || values.iter().any(|(_, v)| !v.is_finite()) {
        return Err("ValueError: Momentum values must be finite with unique symbols".into());
    }
    values.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.0.cmp(&b.0)));
    let mut weights: Map<String, Value> = Map::new();
    for (symbol, _) in &values { weights.insert(symbol.clone(), Value::from(0.0_f64)); }
    let mut ranks = Vec::with_capacity(values.len());
    for (i, (symbol, score)) in values.iter().enumerate() {
        let rank = i as i64 + 1;
        let eligible = *score > 0.0;
        let weight = if rank <= cover && eligible { INVESTED_WEIGHT / divisor.clone()? } else { 0.0_f64 };
        weights.insert(symbol.clone(), Value::from(weight));
        ranks.push(serde_json::json!({"symbol": symbol, "rank": rank, "score": score, "eligible": eligible, "target_weight": weight}));
    }
    Ok(serde_json::json!({"$tuple": [Value::Object(weights), Value::Array(ranks)]}))
}
/// Port of `rotation_targets` (`:47`); the calendar check rejects every JSON value.
#[rustfmt::skip]
pub fn rotation_targets(close: Value, calendar: Value, lookback: Value, top_k: Value, rebalance: Value) -> Result<Value, String> {
    let _ = (&close, &lookback, &top_k, &rebalance);
    weekly_schedule(calendar)
}
/// Port of `validate_frame` (`:68`); a JSON `frame` is never a pandas `DataFrame`.
#[rustfmt::skip]
pub fn validate_frame(frame: Value, expected: Value, symbol: Value) -> Result<Value, String> {
    let _ = (&frame, &expected);
    Err(format!("ValueError: {}: invalid daily history", py_str(&symbol)))
}
