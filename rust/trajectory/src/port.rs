//! The Rust port of `src/qagent/trajectory.py`.
//!
//! The three exports take arbitrary Python values. The bindings encode Python values that JSON
//! cannot hold as the recorder's markers (`$dict`, `$tuple`, `$set`, `$frozenset`, `$bytes`,
//! `$utf16`, `$codepoints`, `$decimal`, `$fraction`, `$range`, `$date`, `$datetime`, `$num`,
//! `$int`, `$intsub`, `$floatsub`, `$npint`, `$npfloat`), and this port keeps Python's own type
//! distinctions (int vs float vs subclasses, exact containers, hashability, surrogate strings).
#![forbid(unsafe_code)]
#![expect(
    clippy::needless_return,
    reason = "parser helpers mirror the CPython returns"
)]
#![expect(
    clippy::possible_missing_else,
    reason = "compacted blocks mirror the source"
)]
#![expect(
    clippy::collapsible_if,
    reason = "control flow mirrors the Python source"
)]
use serde_json::{Map, Number, Value};
use std::cell::Cell;
#[rustfmt::skip]
const ACTIONS: [&str; 6] = ["buy", "increase", "reduce", "sell", "hold", "wait"];
#[rustfmt::skip]
const THESIS_STATES: [&str; 5] = ["new", "supported", "weakened", "invalidated", "unchanged"];
#[rustfmt::skip]
const ORIGINS: [&str; 3] = ["model_run", "historical_reconstruction", "synthetic_test"];
#[rustfmt::skip]
const DECISION_KEYS: [&str; 11] = [ "action", "symbol", "target_weight", "reasoning_summary", "hypothesis", "evidence_ids", "metric_refs", "alternatives", "risk_plan",
"management", "uncertainties", ];
#[rustfmt::skip]
const MARKERS: [&str; 30] = [ "$bytes", "$codepoints", "$complex", "$cycle", "$date", "$datetime", "$decimal", "$dict", "$float", "$fraction", "$int", "$intsub",
"$floatsub", "$frozenset", "$npint", "$npfloat", "$num", "$numpy", "$object", "$path", "$range", "$repr", "$set", "$time", "$timedelta", "$tuple", "$undefined", "$utf16",
"$uuid", "$value", ];
type PStr = Vec<u32>;
#[rustfmt::skip]
fn ps(s: &str) -> PStr { s.chars().map(|c| c as u32).collect() }
#[derive(Clone, Debug)]
#[rustfmt::skip]
enum P { Null, Bool(bool), Int(i64), Big(String), IntSub(i64), BigSub(String), Float(f64), FloatSub(f64), Dec(String), Frac(String, String), NpInt(i64, String),
NpFloat(f64, String), Date(String), DateTime(String), Range(i64, i64, i64), Str(PStr), Bytes(Vec<u8>), List(Vec<P>), Tuple(Vec<P>), Set(Vec<P>), Frozen(Vec<P>),
Dict(Vec<(P, P)>), Path(String), Other(String), }
#[derive(Clone, Debug)]
#[rustfmt::skip]
struct PyErr { kind: &'static str, msg: String, }
#[rustfmt::skip]
impl PyErr { fn value(m: impl Into<String>) -> Self { Self { kind: "ValueError", msg: m.into(), } } fn type_(m: impl Into<String>) -> Self { Self { kind: "TypeError",
msg: m.into(), } } fn overflow(m: impl Into<String>) -> Self { Self { kind: "OverflowError", msg: m.into(), } } fn into_string(self) -> String {
format!("{}: {}", self.kind, self.msg) } fn caught(&self) -> bool { self.kind == "TypeError" || self.kind == "ValueError" } }
#[rustfmt::skip]
fn empty_dict() -> P { P::Dict(Vec::new()) }
#[rustfmt::skip]
fn empty_list() -> P { P::List(Vec::new()) }
#[rustfmt::skip]
fn pstr_list(items: Vec<PStr>) -> P { P::List(items.into_iter().map(P::Str).collect()) }
#[rustfmt::skip]
fn sole<'a>(m: &'a Map<String, Value>, key: &str) -> Option<&'a Value> { (m.len() == 1).then(|| m.get(key)).flatten() }
#[rustfmt::skip]
fn obj_marker(m: &Map<String, Value>, key: &str) -> Option<Value> { sole(m, key).cloned() }
#[rustfmt::skip]

thread_local! {
    static IN_DEPTH: Cell<usize> = const { Cell::new(0) };
    static OUT_DEPTH: Cell<usize> = const { Cell::new(0) };
    static DEEP_FLAG: Cell<bool> = const { Cell::new(false) };
}
#[rustfmt::skip]
fn recursion_err() -> PyErr { PyErr { kind: "RecursionError", msg: "maximum recursion depth exceeded".to_string() } }
#[rustfmt::skip]
fn take_deep() -> bool { DEEP_FLAG.with(|f| f.replace(false)) }
#[rustfmt::skip]
fn from_value(v: &Value) -> P { let over = IN_DEPTH.with(|d| { let n = d.get() + 1; d.set(n); n > 1040 }); if over { DEEP_FLAG.with(|f| f.set(true)); IN_DEPTH.with(|d| d.set(d.get().saturating_sub(1))); return P::Other("deep".to_string()); } let out = from_value_inner(v); IN_DEPTH.with(|d| d.set(d.get().saturating_sub(1))); out }
#[rustfmt::skip]
fn to_value(v: &P) -> Value { let over = OUT_DEPTH.with(|d| { let n = d.get() + 1; d.set(n); n > 1040 }); if over { DEEP_FLAG.with(|f| f.set(true)); OUT_DEPTH.with(|d| d.set(d.get().saturating_sub(1))); return Value::Null; } let out = to_value_inner(v); OUT_DEPTH.with(|d| d.set(d.get().saturating_sub(1))); out }
#[rustfmt::skip]
fn deep_clone(v: &P, depth: usize) -> Result<P, PyErr> { if depth > 495 { return Err(recursion_err()); } match v { P::List(x) => Ok(P::List(x.iter().map(|e| deep_clone(e, depth + 1)).collect::<Result<Vec<_>, _>>()?)), P::Tuple(x) => Ok(P::Tuple(x.iter().map(|e| deep_clone(e, depth + 2)).collect::<Result<Vec<_>, _>>()?)), P::Set(x) => Ok(P::Set(x.iter().map(|e| deep_clone(e, depth + 1)).collect::<Result<Vec<_>, _>>()?)), P::Frozen(x) => Ok(P::Frozen(x.iter().map(|e| deep_clone(e, depth + 1)).collect::<Result<Vec<_>, _>>()?)), P::Dict(m) => Ok(P::Dict(m.iter().map(|(k, vv)| Ok((deep_clone(k, depth + 1)?, deep_clone(vv, depth + 1)?))).collect::<Result<Vec<_>, PyErr>>()?)), other => Ok(other.clone()) } }
#[rustfmt::skip]
fn from_value_inner(v: &Value) -> P { match v { Value::Null => P::Null, Value::Bool(b) => P::Bool(*b), Value::Number(n) => { if n.is_f64() {
P::Float(n.as_f64().unwrap_or(f64::NAN)) } else if let Some(i) = n.as_i64() { P::Int(i) } else { P::Big(n.to_string()) } } Value::String(s) => P::Str(ps(s)),
Value::Array(items) => P::List(items.iter().map(from_value).collect()), Value::Object(m) => { if let Some(Value::String(s)) = sole(m, "$num") { match s.as_str() {
"NaN" => return P::Float(f64::NAN), "Infinity" => return P::Float(f64::INFINITY), "-Infinity" => return P::Float(f64::NEG_INFINITY), "-0" => return P::Float(-0.0),
_ => {} } } if let Some(Value::String(s)) = obj_marker(m, "$int") { return match s.parse::<i64>() { Ok(i) => P::Int(i), Err(_) => P::Big(s), }; }
if let Some(inner) = obj_marker(m, "$intsub") { if let Value::String(s) = inner { return match s.parse::<i64>() { Ok(i) => P::IntSub(i), Err(_) => P::BigSub(s), }; }
if let Some(i) = inner.as_i64() { return P::IntSub(i); } } if let Some(inner) = obj_marker(m, "$floatsub") { if let Value::String(s) = inner {
return P::FloatSub(match s.as_str() { "NaN" | "nan" => f64::NAN, "Infinity" | "inf" => f64::INFINITY, "-Infinity" | "-inf" => f64::NEG_INFINITY, "-0" | "-0.0" => -0.0,
_ => s.parse::<f64>().unwrap_or(f64::NAN), }); } if let Value::Number(n) = inner { return P::FloatSub(n.as_f64().unwrap_or(f64::NAN)); } }
if let Some(Value::String(s)) = sole(m, "$float") { return P::Float(s.parse::<f64>().unwrap_or(f64::NAN)); } if let Some(Value::String(s)) = sole(m, "$decimal") {
return P::Dec(s.clone()); } if let Some(Value::Array(a)) = sole(m, "$fraction") { if a.len() == 2 { let txt = |x: &Value| match x { Value::String(s) => s.clone(),
other => other.to_string(), }; return P::Frac(txt(&a[0]), txt(&a[1])); } } if let Some(Value::String(s)) = sole(m, "$date") { return P::Date(s.clone()); }
if let Some(Value::String(s)) = sole(m, "$datetime") { return P::DateTime(s.clone()); } if let Some(Value::Array(a)) = sole(m, "$range") { if a.len() == 3 {
let num = |x: &Value| -> i64 { match x { Value::Number(n) => n.as_i64().unwrap_or(0), Value::String(s) => s.parse().unwrap_or(0), _ => 0, } };
return P::Range(num(&a[0]), num(&a[1]), num(&a[2])); } } if let Some(Value::Array(a)) = sole(m, "$npint") { let text = a .first() .map(|x| match x {
Value::String(s) => s.clone(), other => other.to_string(), }) .unwrap_or_else(|| "0".to_string()); let name = a .get(1) .and_then(Value::as_str) .unwrap_or("int64")
.to_string(); return P::NpInt(text.parse::<i64>().unwrap_or(0), name); } if let Some(Value::Array(a)) = sole(m, "$npfloat") { let text = a .first() .map(|x| match x {
Value::String(s) => s.clone(), other => other.to_string(), }) .unwrap_or_else(|| "0".to_string()); let name = a .get(1) .and_then(Value::as_str) .unwrap_or("float64")
.to_string(); return P::NpFloat(text.parse::<f64>().unwrap_or(f64::NAN), name); } if let Some(Value::Array(a)) = sole(m, "$frozenset") {
return P::Frozen(a.iter().map(from_value).collect()); } if let Some(Value::Array(a)) = sole(m, "$set") { return P::Set(a.iter().map(from_value).collect()); }
if let Some(Value::Array(a)) = sole(m, "$tuple") { return P::Tuple(a.iter().map(from_value).collect()); } if let Some(Value::Array(pairs)) = sole(m, "$dict") {
let mut out = Vec::new(); for pair in pairs { if let Value::Array(kv) = pair { if kv.len() == 2 { out.push((from_value(&kv[0]), from_value(&kv[1]))); } } }
return P::Dict(out); } if let Some(Value::Array(units)) = sole(m, "$utf16") { let raw: Vec<u16> = units .iter() .filter_map(|x| x.as_u64().map(|u| u as u16)) .collect();
return P::Str(utf16_to_units(&raw)); } if let Some(Value::Array(points)) = sole(m, "$codepoints") { let raw: Vec<u32> = points .iter()
.filter_map(|x| x.as_u64().map(|u| u as u32)) .collect(); return P::Str(raw); } if let Some(Value::Array(items)) = sole(m, "$bytes") { let raw: Vec<u8> = items .iter()
.filter_map(|x| x.as_u64().map(|u| u as u8)) .collect(); return P::Bytes(raw); } if let Some(inner) = sole(m, "$path") { return P::Path(match inner {
Value::String(s) => s.clone(), Value::Object(o) => o .get("$bytes") .and_then(Value::as_array) .map(|a| { a.iter() .filter_map(|x| x.as_u64().map(|u| u as u8))
.collect::<Vec<u8>>() }) .map(|b| String::from_utf8_lossy(&b).into_owned()) .unwrap_or_default(), _ => String::new(), }); }
if m.len() == 2 && m.contains_key("$object") && m.contains_key("attrs") { let name = match m.get("$object") { Some(Value::String(s)) => s.clone(),
Some(Value::Object(o)) => o .get("name") .and_then(Value::as_str) .unwrap_or("object") .to_string(), _ => "object".to_string(), }; return P::Other(name); }
if let Some(Value::Object(inner)) = sole(m, "$object") { return P::Dict(dict_pairs(inner)); } if let Some(Value::String(s)) = sole(m, "$time") {
return P::Other(format!("time:{s}")); } if let Some(Value::Array(a)) = sole(m, "$complex") { if a.len() == 2 { return P::Other("complex".to_string()); } }
if sole(m, "$cycle").is_some() || sole(m, "$numpy").is_some() || sole(m, "$repr").is_some() { return P::Other("object".to_string()); } P::Dict(dict_pairs(m)) } } }
#[rustfmt::skip]
fn dict_pairs(m: &Map<String, Value>) -> Vec<(P, P)> { m.iter() .map(|(k, v)| (P::Str(ps(k)), from_value(v))) .collect() }
#[rustfmt::skip]
fn utf16_to_units(units: &[u16]) -> PStr { let mut out = Vec::with_capacity(units.len()); let mut i = 0; while i < units.len() { let u = units[i];
if (u >> 10) == 54 && i + 1 < units.len() && (units[i + 1] >> 10) == 55 { let hi = u32::from(u & 0x3ff);
let lo = u32::from(units[i + 1] & 0x3ff); out.push(0x10000 + (hi << 10) + lo); i += 2; } else { out.push(u32::from(u)); i += 1; } } out }
#[rustfmt::skip]
fn units_to_omega(s: &PStr) -> Option<(bool, bool)> {
    // (has_surrogate, adjacent_pair)
let mut has = false; let mut adjacent = false; for w in s.windows(2) { if (w[0] >> 10) == 54 && (w[1] >> 10) == 55 { adjacent = true; } }
for &u in s { if (u >> 10) == 54 || (u >> 10) == 55 { has = true; } } Some((has, adjacent)) }
#[rustfmt::skip]
fn units_to_utf16_units(s: &PStr) -> Vec<u16> { let mut out = Vec::new(); for &u in s { match char::from_u32(u) {
Some(c) => out.extend(c.encode_utf16(&mut [0; 2]).iter()), None => out.push(u as u16), } } out }
#[rustfmt::skip]
fn marker_shaped(pairs: &[(P, P)]) -> bool { if pairs.len() == 1 { if let P::Str(k) = &pairs[0].0 { if let Some(ks) = pstr_to_string(k) {
return MARKERS.contains(&ks.as_str()); } } return false; } if pairs.len() == 2 { let ks: Vec<Option<String>> = pairs.iter().map(|(k, _)| pstr_to_string_k(k)).collect();
let a = ks[0].as_deref(); let b = ks[1].as_deref(); return (a == Some("$object") && b == Some("attrs")) || (a == Some("$repr") && b == Some("text"))
|| (b == Some("$object") && a == Some("attrs")) || (b == Some("$repr") && a == Some("text")); } false }
#[rustfmt::skip]
fn pstr_to_string_k(k: &P) -> Option<String> { if let P::Str(s) = k { pstr_to_string(s) } else { None } }
#[rustfmt::skip]
fn to_value_inner(v: &P) -> Value { match v { P::Null => Value::Null, P::Bool(b) => Value::Bool(*b), P::Int(i) => Value::Number(Number::from(*i)),
P::Big(s) => marker("$int", Value::String(s.clone())), P::IntSub(i) => marker("$intsub", Value::Number(Number::from(*i))),
P::BigSub(s) => marker("$intsub", Value::String(s.clone())), P::Float(f) => float_value(*f), P::FloatSub(f) => { let mut m = Map::new();
m.insert("$floatsub".to_string(), Value::String(float_str(*f))); Value::Object(m) } P::Dec(s) => marker("$decimal", Value::String(s.clone())), P::Frac(n, d) => marker(
"$fraction", Value::Array(vec![Value::String(n.clone()), Value::String(d.clone())]), ), P::NpInt(i, name) => marker( "$npint", Value::Array(vec![
Value::String(i.to_string()), Value::String(name.clone()), ]), ), P::NpFloat(f, name) => marker( "$npfloat", Value::Array(vec![ Value::String(python_float_repr(*f)),
Value::String(name.clone()), ]), ), P::Date(s) => marker("$date", Value::String(s.clone())), P::DateTime(s) => marker("$datetime", Value::String(s.clone())),
P::Range(a, b, c) => marker( "$range", Value::Array(vec![ Value::Number(Number::from(*a)), Value::Number(Number::from(*b)), Value::Number(Number::from(*c)), ]), ),
P::Str(s) => { let (has, adjacent) = units_to_omega(s).unwrap_or((false, false)); if !has { Value::String(pstr_to_string(s).unwrap_or_default()) } else if adjacent {
marker( "$codepoints", Value::Array(s.iter().map(|u| Value::Number(Number::from(*u))).collect()), ) } else { marker( "$utf16", Value::Array( units_to_utf16_units(s)
.into_iter() .map(|u| Value::Number(Number::from(u))) .collect(), ), ) } } P::Bytes(b) => marker( "$bytes",
Value::Array(b.iter().map(|x| Value::Number(Number::from(*x))).collect()), ), P::List(items) => Value::Array(items.iter().map(to_value).collect()),
P::Tuple(items) => marker("$tuple", Value::Array(items.iter().map(to_value).collect())),
P::Set(items) => marker("$set", Value::Array(items.iter().map(to_value).collect())), P::Frozen(items) => marker( "$frozenset",
Value::Array(items.iter().map(to_value).collect()), ), P::Dict(pairs) => { let all_strings = pairs .iter() .all(|(k, _)| matches!(k, P::Str(s) if !has_surrogate(s)));
if all_strings { let mut m = Map::new(); for (k, val) in pairs { if let P::Str(s) = k { m.insert(pstr_to_string(s).unwrap_or_default(), to_value(val)); } }
if marker_shaped(pairs) { marker("$object", Value::Object(m)) } else { Value::Object(m) } } else { marker( "$dict", Value::Array( pairs .iter()
.map(|(k, val)| Value::Array(vec![to_value(k), to_value(val)])) .collect(), ), ) } } P::Path(s) => marker("$path", Value::String(s.clone())),
P::Other(name) => Value::String(format!("<{name}>")), } }
#[rustfmt::skip]
fn marker(key: &str, inner: Value) -> Value { let mut m = Map::new(); m.insert(key.to_string(), inner); Value::Object(m) }
#[rustfmt::skip]
fn has_surrogate(s: &PStr) -> bool { s.iter().any(|u| (u >> 10) == 54 || (u >> 10) == 55) }
#[rustfmt::skip]
fn float_value(f: f64) -> Value { if f.is_nan() { marker("$num", Value::String("NaN".to_string())) } else if f.is_infinite() { marker( "$num",
Value::String(if f > 0.0 { "Infinity" } else { "-Infinity" }.to_string()), ) } else { Number::from_f64(f) .map(Value::Number) .unwrap_or(Value::Null) } }
#[rustfmt::skip]
fn pstr_to_string(s: &PStr) -> Option<String> { s.iter().map(|&u| char::from_u32(u)).collect() }
#[rustfmt::skip]
fn pstr_concat(parts: &[&PStr], sep: &str) -> PStr { let mut out = Vec::new(); for (i, part) in parts.iter().enumerate() { if i > 0 { out.extend(ps(sep)); }
out.extend((*part).iter().copied()); } out }
#[rustfmt::skip]
fn short_type(v: &P) -> &str { match v { P::Null => "NoneType", P::Bool(_) => "bool", P::Int(_) | P::Big(_) => "int", P::IntSub(_) | P::BigSub(_) => "int",
P::Float(_) | P::FloatSub(_) => "float", P::Dec(_) => "Decimal", P::Frac(_, _) => "Fraction", P::NpInt(_, n) | P::NpFloat(_, n) => n, P::Date(_) => "date",
P::DateTime(_) => "datetime", P::Range(_, _, _) => "range", P::Str(_) => "str", P::Bytes(_) => "bytes", P::List(_) => "list", P::Tuple(_) => "tuple", P::Set(_) => "set",
P::Frozen(_) => "frozenset", P::Dict(_) => "dict", P::Path(_) => "WindowsPath", P::Other(n) => n, } }
#[rustfmt::skip]
fn tp_name(v: &P) -> String { match v { P::Date(_) => "datetime.date".to_string(), P::DateTime(_) => "datetime.datetime".to_string(),
P::Dec(_) => "decimal.Decimal".to_string(), P::Frac(_, _) => "fractions.Fraction".to_string(), P::Path(_) => "pathlib.WindowsPath".to_string(),
P::Other(n) if n.starts_with("time:") => "datetime.time".to_string(), other => short_type(other).to_string(), } }
#[rustfmt::skip]
fn truthy(v: &P) -> bool { match v { P::Null => false, P::Bool(b) => *b, P::Int(i) => *i != 0, P::Big(s) => s.bytes().any(|b| b != b'0' && b != b'-'),
P::IntSub(i) => *i != 0, P::BigSub(s) => s.bytes().any(|b| b != b'0' && b != b'-'), P::Float(f) => *f != 0.0, P::FloatSub(f) => *f != 0.0,
P::Dec(s) => decimal_parts(s).map(|(_, d, _)| d != "0").unwrap_or(true), P::Frac(n, _) => frac_num_nonzero(n), P::NpInt(i, _) => *i != 0, P::NpFloat(f, _) => *f != 0.0,
P::Date(_) | P::DateTime(_) | P::Path(_) => true, P::Range(a, b, c) => range_len(*a, *b, *c) > 0, P::Str(s) => !s.is_empty(), P::Bytes(b) => !b.is_empty(),
P::List(x) | P::Tuple(x) | P::Set(x) | P::Frozen(x) => !x.is_empty(), P::Dict(m) => !m.is_empty(), P::Other(_) => true, } }
#[rustfmt::skip]
fn frac_num_nonzero(n: &str) -> bool { n.bytes().any(|b| b != b'0' && b != b'-') }
#[rustfmt::skip]
fn range_len(a: i64, b: i64, c: i64) -> i64 { if c == 0 { return 0; } if c > 0 { if a >= b { 0 } else { (b - a + c - 1) / c } } else if a <= b { 0 } else {
(a - b + (-c) - 1) / (-c) } }
#[rustfmt::skip]
fn range_contains(a: i64, b: i64, c: i64, v: &P) -> Option<bool> { let x = match v { P::Int(i) | P::IntSub(i) => *i,
P::Big(_) | P::NpInt(_, _) | P::Float(_) | P::FloatSub(_) => return None, _ => return None, }; if c == 0 { return Some(false); } let ok_dir = if c > 0 { x >= a && x < b
} else { x <= a && x > b }; Some(ok_dir && (x - a) % c == 0) }
#[rustfmt::skip]
fn int_text(v: &P) -> Option<(bool, String)> { let raw = match v { P::Bool(b) => return Some((false, if *b { "1".to_string() } else { "0".to_string() })),
P::Int(i) | P::IntSub(i) | P::NpInt(i, _) => i.to_string(), P::Big(s) | P::BigSub(s) => s.clone(), _ => return None, }; let (neg, digits) = match raw.strip_prefix('-') {
Some(r) => (true, r.to_string()), None => (false, raw), }; let trimmed = digits.trim_start_matches('0'); let d = if trimmed.is_empty() { "0".to_string() } else {
trimmed.to_string() }; Some((neg && d != "0", d)) }
#[rustfmt::skip]
fn int_eq(a: &P, b: &P) -> bool { match (int_text(a), int_text(b)) { (Some(x), Some(y)) => x == y, _ => false, } }
#[rustfmt::skip]
fn exact_decimal(f: f64) -> (bool, String, i32) { let bits = f.to_bits(); let neg = (bits >> 63) == 1; let exp_bits = ((bits >> 52) & 0x7ff) as i32;
let frac = bits & ((1u64 << 52) - 1); if exp_bits == 0 && frac == 0 { return (false, "0".to_string(), 0); } let (m, e): (u64, i32) = if exp_bits == 0 { (frac, -1074)
} else { ((1u64 << 52) | frac, exp_bits - 1023 - 52) }; let mut num: Vec<u32> = vec![(m % 1_000_000_000) as u32, (m / 1_000_000_000) as u32];
while num.last() == Some(&0) { num.pop(); } let mut exp10 = 0i32; if e >= 0 { for _ in 0..e { big_mul_small(&mut num, 2); } } else { for _ in 0..(-e) {
big_mul_small(&mut num, 5); } exp10 = e; } let mut ds = big_digits(num); while ds.len() > 1 && ds.ends_with('0') { ds.pop(); exp10 += 1; } (neg, ds, exp10) }
#[rustfmt::skip]
fn big_mul_small(v: &mut Vec<u32>, m: u32) { let mut carry = 0u64; for x in v.iter_mut() { let t = u64::from(*x) * u64::from(m) + carry; *x = (t % 1_000_000_000) as u32;
carry = t / 1_000_000_000; } while carry > 0 { v.push((carry % 1_000_000_000) as u32); carry /= 1_000_000_000; } }
#[rustfmt::skip]
fn big_digits(mut v: Vec<u32>) -> String { while v.len() > 1 && *v.last().unwrap_or(&0) == 0 { v.pop(); } let mut s = String::new(); if let Some(x) = v.pop() {
s.push_str(&x.to_string()); } for x in v.iter().rev() { s.push_str(&format!("{:09}", x)); } s }
#[rustfmt::skip]
fn decimal_parts(text: &str) -> Option<(bool, String, i32)> { let t = text.trim(); let (neg, t) = match t.strip_prefix('-') { Some(r) => (true, r),
None => (false, t.strip_prefix('+').unwrap_or(t)), }; let low = t.to_ascii_lowercase(); if low == "nan" || low == "inf" || low == "infinity" { return None; }
let (mant, exp) = match low.split_once('e') { Some((m, e)) => (m, e.parse::<i32>().ok()?), None => (low.as_str(), 0), };
let (intpart, fracpart) = match mant.split_once('.') { Some((a, b)) => (a, b), None => (mant, ""), };
if (!intpart.is_empty() && !intpart.bytes().all(|b| b.is_ascii_digit())) || !fracpart.bytes().all(|b| b.is_ascii_digit()) { return None; }
let mut digits: String = format!("{intpart}{fracpart}"); let mut exp10 = exp - fracpart.len() as i32; let trimmed_map = digits.trim_start_matches('0');
digits = if trimmed_map.is_empty() { "0".to_string() } else { trimmed_map.to_string() }; if digits == "0" { return Some((false, "0".to_string(), 0)); }
while digits.len() > 1 && digits.ends_with('0') { digits.pop(); exp10 += 1; } Some((neg, digits, exp10)) }
#[rustfmt::skip]
fn int_as_decimal(v: &P) -> Option<(bool, String, i32)> { let (neg, d) = int_text(v)?; if d == "0" { return Some((false, "0".to_string(), 0)); } Some((neg, d, 0)) }
#[rustfmt::skip]
fn frac_parts(v: &P) -> Option<(String, String)> { if let P::Frac(n, d) = v { let (neg_n, nn) = int_text(&P::Big(n.clone()))?;
let (neg_d, dd) = int_text(&P::Big(d.clone()))?; let num = if neg_n != neg_d { format!("-{nn}") } else { nn }; return Some((num, dd)); }
if let Some((neg, d, e)) = int_as_decimal(v) { if e >= 0 { let mut d = d; for _ in 0..e { d.push('0'); } let num = if neg { format!("-{d}") } else { d };
return Some((num, "1".to_string())); } } None }
#[rustfmt::skip]
fn frac_cmp_rational(an: &str, ad: &str, bn: &str, bd: &str) -> Option<std::cmp::Ordering> {
    // compare an/ad vs bn/bd by cross multiplication in i128
let an: i128 = an.parse().ok()?; let ad: i128 = ad.parse().ok()?; let bn: i128 = bn.parse().ok()?; let bd: i128 = bd.parse().ok()?; let l = an.checked_mul(bd)?;
let r = bn.checked_mul(ad)?; Some(l.cmp(&r)) }
#[rustfmt::skip]
fn frac_eq(a: &P, b: &P) -> bool { if let (P::Frac(an, ad), P::Frac(bn, bd)) = (a, b) { if let Some(o) = frac_cmp_rational(an, ad, bn, bd) {
return o == std::cmp::Ordering::Equal; } return false; } if let (Some((an, ad)), Some((bn, bd))) = (frac_parts(a), frac_parts(b)) {
if let Some(o) = frac_cmp_rational(&an, &ad, &bn, &bd) { return o == std::cmp::Ordering::Equal; } } false }
#[rustfmt::skip]
fn frac_eq_float(num: &str, den: &str, f: f64) -> bool { if f.is_nan() || f.is_infinite() { return false; } let bits = f.to_bits();
let exp_bits = ((bits >> 52) & 0x7ff) as i32; let frac = bits & ((1u64 << 52) - 1); if exp_bits == 0 && frac == 0 { return !frac_num_nonzero(num); }
let (m, e): (u64, i32) = if exp_bits == 0 { (frac, -1074) } else { ((1u64 << 52) | frac, exp_bits - 1023 - 52) };
let (Ok(an), Ok(ad)) = (num.parse::<i128>(), den.parse::<i128>()) else { return false; }; if e >= 0 { let Some(rhs) = (m as i128).checked_shl(e as u32) else {
return false; }; let Some(mul) = rhs.checked_mul(ad) else { return false; }; an == mul } else { let Some(lhs) = an.checked_shl((-e) as u32) else { return false; };
let Some(mul) = (m as i128).checked_mul(ad) else { return false; }; lhs == mul } }
#[rustfmt::skip]
fn frac_eq_int(num: &str, den: &str, v: &P) -> bool { let Some((neg, d)) = int_text(v) else { return false; }; let Some(an) = num.parse::<i128>().ok() else {
return false; }; let Some(ad) = den.parse::<i128>().ok() else { return false; }; let (Ok(xn), Ok(xd)) = (d.parse::<i128>(), Ok::<i128, ()>(1)) else { return false; };
let _ = xd; let x = if neg { -xn } else { xn }; an == x * ad }
#[rustfmt::skip]
fn dec_eq_float(text: &str, f: f64) -> bool { let Some((dneg, dd, de)) = decimal_parts(text) else { return false; }; if f.is_nan() || f.is_infinite() { return false; }
let (fneg, fd, fe) = exact_decimal(f); if dd == "0" || fd == "0" { return dd == "0" && fd == "0"; } (dneg, dd, de) == (fneg, fd, fe) }
#[rustfmt::skip]
fn float_eq(a: f64, b: f64) -> bool { a == b }
#[rustfmt::skip]
fn py_eq(a: &P, b: &P) -> bool { match (a, b) { (P::Null, P::Null) => true, (P::Str(x), P::Str(y)) => x == y, (P::Bytes(x), P::Bytes(y)) => x == y,
(P::Dict(x), P::Dict(y)) => { x.len() == y.len() && x.iter().all(|(k, v)| { dict_lookup(y, k) .ok() .flatten() .is_some_and(|w| py_eq(v, &w)) }) }
(P::Set(x) | P::Frozen(x), P::Set(y) | P::Frozen(y)) => { x.len() == y.len() && x.iter().all(|p| y.iter().any(|q| py_eq(p, q))) }
(P::List(x), P::List(y)) | (P::Tuple(x), P::Tuple(y)) => { x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| py_eq(p, q)) }
(P::Range(a1, b1, c1), P::Range(a2, b2, c2)) => { let l1 = range_len(*a1, *b1, *c1); let l2 = range_len(*a2, *b2, *c2); if l1 == 0 || l2 == 0 { l1 == l2
} else if l1 != l2 || a1 != a2 { false } else if l1 == 1 { true } else { c1 == c2 } } (P::Date(x), P::Date(y)) => x == y, (P::DateTime(x), P::DateTime(y)) => x == y,
_ => { if is_numish(a) && is_numish(b) { return num_eq(a, b); } match (a, b) { (P::Frac(_, _), _) | (_, P::Frac(_, _)) => frac_eq(a, b), _ => false, } } } }
#[rustfmt::skip]
fn is_numish(v: &P) -> bool { matches!( v, P::Bool(_) | P::Int(_) | P::Big(_) | P::IntSub(_) | P::BigSub(_) | P::Float(_) | P::FloatSub(_) | P::Dec(_) | P::Frac(_, _)
| P::NpInt(_, _) | P::NpFloat(_, _) ) }
#[rustfmt::skip]
fn int_eq_float(neg: bool, d: &str, f: f64) -> bool { if f.is_nan() || f.is_infinite() { return false; } let (fn_, fd, fe) = exact_decimal(f); if fd == "0" {
return d == "0"; } if fe < 0 { return false; } let mut fd = fd; for _ in 0..fe { fd.push('0'); } (fn_, fd) == (neg, d.to_string()) }
#[rustfmt::skip]
fn num_eq(a: &P, b: &P) -> bool { if let (P::Dec(x), P::Dec(y)) = (a, b) { return decimal_parts(x) == decimal_parts(y); }
if let (P::Dec(x), other) | (other, P::Dec(x)) = (a, b) { if let Some((neg, d, e)) = int_as_decimal(other) { if e >= 0 { let mut d = d; for _ in 0..e { d.push('0'); }
return decimal_parts(x) == Some((neg, d, 0)); } } if let P::Float(f) | P::FloatSub(f) | P::NpFloat(f, _) = other { return dec_eq_float(x, *f); }
if let P::Bool(_) | P::Int(_) | P::NpInt(_, _) | P::Big(_) | P::IntSub(_) | P::BigSub(_) = other { return int_as_decimal(other).is_some_and(|(neg, d, e)| { let mut d = d;
for _ in 0..e { d.push('0'); } decimal_parts(x) == Some((neg, d, 0)) }); } return false; } if let (P::Frac(_, _), _) | (_, P::Frac(_, _)) = (a, b) {
if let (P::Frac(n, d), P::Float(f) | P::FloatSub(f) | P::NpFloat(f, _)) = (a, b) { return frac_eq_float(n, d, *f); }
if let (P::Float(f) | P::FloatSub(f) | P::NpFloat(f, _), P::Frac(n, d)) = (a, b) { return frac_eq_float(n, d, *f); } if let P::Frac(n, d) = a { if let P::Bool(_)
| P::Int(_) | P::IntSub(_) | P::Big(_) | P::BigSub(_) | P::NpInt(_, _) = b { return frac_eq_int(n, d, b); } } if let P::Frac(n, d) = b { if let P::Bool(_) | P::Int(_)
| P::IntSub(_) | P::Big(_) | P::BigSub(_) | P::NpInt(_, _) = a { return frac_eq_int(n, d, a); } } return frac_eq(a, b); } let a_float = match a {
P::Float(f) | P::FloatSub(f) | P::NpFloat(f, _) => Some(*f), _ => None, }; let b_float = match b { P::Float(f) | P::FloatSub(f) | P::NpFloat(f, _) => Some(*f), _ => None,
}; match (a_float, b_float) { (Some(x), Some(y)) => float_eq(x, y), (Some(f), None) => int_text(b).is_some_and(|(neg, d)| int_eq_float(neg, &d, f)),
(None, Some(f)) => int_text(a).is_some_and(|(neg, d)| int_eq_float(neg, &d, f)), (None, None) => int_eq(a, b), } }
#[rustfmt::skip]
fn unhashable(v: &P) -> Option<PyErr> { match v { P::List(_) => Some(PyErr::type_("unhashable type: 'list'")),
P::Dict(_) => Some(PyErr::type_("unhashable type: 'dict'")), P::Set(_) => Some(PyErr::type_("unhashable type: 'set'")),
P::Tuple(items) => items.iter().find_map(unhashable), _ => None, } }
#[rustfmt::skip]
fn set_add(set: &mut Vec<P>, item: &P) -> Result<(), PyErr> { if let Some(e) = unhashable(item) { return Err(e); } if !set.iter().any(|x| py_eq(x, item)) {
set.push(item.clone()); } Ok(()) }
#[rustfmt::skip]
fn set_contains(set: &[P], item: &P) -> Result<bool, PyErr> { if let Some(e) = unhashable(item) { return Err(e); } Ok(set.iter().any(|x| py_eq(x, item))) }
#[rustfmt::skip]
fn range_items(a: i64, b: i64, c: i64) -> Vec<P> { let mut out = Vec::new(); let mut x = a; let n = range_len(a, b, c); for _ in 0..n { out.push(P::Int(x)); x += c; } out
}
#[rustfmt::skip]
fn set_of_iter(v: &P) -> Result<Vec<P>, PyErr> { let mut out = Vec::new(); match v { P::List(items) | P::Tuple(items) | P::Set(items) | P::Frozen(items) => {
for item in items { set_add(&mut out, item)?; } } P::Str(s) => { for &u in s { set_add(&mut out, &P::Str(vec![u]))?; } } P::Dict(m) => { for (k, _) in m {
set_add(&mut out, k)?; } } P::Bytes(b) => { for &x in b { set_add(&mut out, &P::Int(i64::from(x)))?; } } P::Range(a, b, c) => { for item in range_items(*a, *b, *c) {
set_add(&mut out, &item)?; } } _ => { return Err(PyErr::type_(format!( "'{}' object is not iterable", tp_name(v) ))); } } Ok(out) }
#[rustfmt::skip]
fn py_contains(container: &P, item: &P) -> Result<bool, PyErr> { match container { P::List(items) | P::Tuple(items) => Ok(items.iter().any(|x| py_eq(x, item))),
P::Set(items) | P::Frozen(items) => set_contains(items, item), P::Dict(m) => Ok(dict_lookup(m, item)?.is_some()), P::Str(hay) => match item {
P::Str(needle) => Ok(units_contains(hay, needle)), _ => Err(PyErr::type_(format!( "'in <string>' requires string as left operand, not {}", short_type(item) ))), },
P::Bytes(hay) => match item { P::Bytes(needle) => Ok(bytes_contains(hay, needle)), other => { if let Some((_, d)) = int_text(other) {
let Some(x) = d.parse::<i64>().ok() else { return Err(PyErr::value("byte must be in range(0, 256)")); }; if !(0..=255).contains(&x) {
return Err(PyErr::value("byte must be in range(0, 256)")); } Ok(hay.contains(&(x as u8))) } else { Err(PyErr::type_(format!( "a bytes-like object is required, not '{}'",
short_type(other) ))) } } }, P::Range(a, b, c) => Ok(range_contains(*a, *b, *c, item).unwrap_or(false)), _ => Err(PyErr::type_(format!(
"argument of type '{}' is not iterable", tp_name(container) ))), } }
#[rustfmt::skip]
fn units_contains(hay: &PStr, needle: &PStr) -> bool { if needle.is_empty() { return true; } hay.windows(needle.len()).any(|w| w == needle.as_slice()) }
#[rustfmt::skip]
fn bytes_contains(hay: &[u8], needle: &[u8]) -> bool { needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle) }
#[rustfmt::skip]
fn tuple_has(strs: &[&str], v: &P) -> bool { match v { P::Str(s) => strs.iter().any(|x| s == &ps(x)), _ => false, } }
#[rustfmt::skip]
fn dict_get<'a>(m: &'a [(P, P)], key: &str) -> Option<&'a P> { let k = ps(key); m.iter() .find(|(x, _)| matches!(x, P::Str(s) if *s == k)) .map(|(_, v)| v) }
#[rustfmt::skip]
fn dict_lookup(m: &[(P, P)], key: &P) -> Result<Option<P>, PyErr> { if let Some(e) = unhashable(key) { return Err(e); } Ok(m.iter() .find(|(k, _)| py_eq(k, key))
.map(|(_, v)| v.clone())) }
#[rustfmt::skip]
fn get_str(v: &P, key: &str) -> Option<P> { match v { P::Dict(m) => dict_get(m, key).cloned(), _ => None, } }
#[rustfmt::skip]
fn get_or(v: &P, key: &str, default: P) -> P { get_str(v, key).unwrap_or(default) }
#[rustfmt::skip]
fn dict_set(m: &mut Vec<(P, P)>, key: P, val: P) { if let Some(slot) = m.iter_mut().find(|(k, _)| py_eq(k, &key)) { slot.1 = val; } else { m.push((key, val)); } }
#[rustfmt::skip]
fn py_is_space(c: u32) -> bool { matches!( c, 0x09 | 0x0a | 0x0b | 0x0c | 0x0d | 0x1c | 0x1d | 0x1e | 0x1f | 0x20 | 0x85 | 0xa0 | 0x1680
| 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 ) }
#[rustfmt::skip]
fn py_strip(s: &PStr) -> PStr { let mut a = 0usize; let mut b = s.len(); while a < b && py_is_space(s[a]) { a += 1; } while b > a && py_is_space(s[b - 1]) { b -= 1; }
s[a..b].to_vec() }
#[rustfmt::skip]
fn py_rstrip(s: &PStr) -> PStr { let mut b = s.len(); while b > 0 && py_is_space(s[b - 1]) { b -= 1; } s[..b].to_vec() }
static ND_STARTS: [u32; 64] = [
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
    0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x10d30, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0, 0x11650,
    0x116c0, 0x11730, 0x118e0, 0x11950, 0x11c50, 0x11d50, 0x11da0, 0x16a60, 0x16ac0, 0x16b50,
    0x1d7ce, 0x1e140, 0x1e2f0, 0x1e950, 0x1fbf0, 0x11f50, 0x1ccf0,
];
#[rustfmt::skip]
fn nd_value(c: u32) -> Option<u32> { for &start in &ND_STARTS { if c >= start && c < start + 10 { return Some(c - start); } } None }
#[rustfmt::skip]
fn parse_py_float(s: &PStr) -> Result<f64, PyErr> { let raw_err = || { PyErr::value(format!( "could not convert string to float: {}", py_repr_units(s) )) };
let stripped = py_strip(s); if stripped.is_empty() { return Err(raw_err()); } let mut ascii = String::new(); for &u in &stripped { if u < 128 {
ascii.push(u as u8 as char); } else if let Some(d) = nd_value(u) { ascii.push((b'0' + d as u8) as char); } else { return Err(raw_err()); } }
let lower = ascii.to_ascii_lowercase(); let (sign, body) = if let Some(r) = lower.strip_prefix('-') { (-1.0, r) } else if let Some(r) = lower.strip_prefix('+') { (1.0, r)
} else { (1.0, lower.as_str()) }; if body == "inf" || body == "infinity" { return Ok(sign * f64::INFINITY); } if body == "nan" { return Ok(f64::NAN); }
let bytes = body.as_bytes(); let mut cleaned = String::with_capacity(body.len()); for (i, &c) in bytes.iter().enumerate() { if c == b'_' {
let prev = i.checked_sub(1).and_then(|j| bytes.get(j)).copied(); let next = bytes.get(i + 1).copied(); let ok_prev = prev.is_some_and(|p| p.is_ascii_digit());
let ok_next = next.is_some_and(|n| n.is_ascii_digit()); if !(ok_prev && ok_next) { return Err(raw_err()); } } else { cleaned.push(c as char); } }
if !cleaned.bytes().any(|c| c.is_ascii_digit()) { return Err(raw_err()); } match cleaned.parse::<f64>() { Ok(f) => Ok(sign * f), Err(_) => Err(raw_err()), } }
#[rustfmt::skip]
fn py_float(v: &P) -> Result<f64, PyErr> { match v { P::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }), P::Int(i) | P::IntSub(i) | P::NpInt(i, _) => Ok(*i as f64),
P::Big(s) | P::BigSub(s) => match s.parse::<f64>() { Ok(f) if f.is_finite() => Ok(f), _ => Err(PyErr::overflow("int too large to convert to float")), },
P::Float(f) | P::FloatSub(f) | P::NpFloat(f, _) => Ok(*f), P::Dec(s) => match decimal_parts(s) { Some((neg, digits, exp10)) => {
let text = format!("{}{}e{}", if neg { "-" } else { "" }, digits, exp10); text.parse::<f64>() .map_err(|_| PyErr::value(format!("cannot convert Decimal to float: {s}")))
} None => Err(PyErr::value("cannot convert Decimal to float")), }, P::Frac(n, d) => { let nf = n.parse::<f64>().unwrap_or(f64::NAN);
let df = d.parse::<f64>().unwrap_or(f64::NAN); Ok(nf / df) } P::Str(s) => parse_py_float(s), P::Bytes(b) => { let as_text: Option<PStr> = b .iter()
.map(|&x| char::from_u32(u32::from(x))) .map(|c| c.map(|c| c as u32)) .collect(); match as_text { Some(t) => parse_py_float(&t), None => Err(PyErr::value(format!(
"could not convert string to float: {}", bytes_repr(b) ))), } } _ => Err(PyErr::type_(format!( "float() argument must be a string or a real number, not '{}'", tp_name(v)
))), } }
#[rustfmt::skip]
fn py_repr_units(s: &PStr) -> String { let has_single = s.contains(&0x27); let has_double = s.contains(&0x22); let quote = if has_single && !has_double { 0x22 } else {
0x27 }; let mut out = String::new(); out.push(quote as u8 as char); for &u in s { match u { 0x5c => out.push_str("\\\\"), 0x09 => out.push_str("\\t"),
0x0a => out.push_str("\\n"), 0x0d => out.push_str("\\r"), c if c == quote => { out.push('\\'); out.push(c as u8 as char); }
c if is_nonprint(c) => out.push_str(&unicode_escape(c)), c => { if let Some(ch) = char::from_u32(c) { out.push(ch); } } } } out.push(quote as u8 as char); out }
#[rustfmt::skip]
fn is_nonprint(u: u32) -> bool { if u == 0x20 { return false; } if u < 0x7f { return u < 0x20 || u == 0x7f; } if u <= 0x9f { return true; } matches!( u,
0xa0 | 0xad | 0x61c | 0x1680 | 0x180e | 0x2000..=0x200f | 0x2028..=0x202f | 0x205f..=0x206f
| 0x3000 | 0xdead | 0xe000..=0xf8ff | 0xfeff | 0xfff9..=0xfffb | 0xe0001 | 0xe0020..=0xe007f | 0xf0000..=0xffffd | 0x100000..=0x10fffd ) }
#[rustfmt::skip]
fn unicode_escape(u: u32) -> String { if u <= 0xff { format!("\\x{:02x}", u) } else if u <= 0xffff { format!("\\u{:04x}", u) } else { format!("\\U{:08x}", u) } }
#[rustfmt::skip]
fn bytes_repr(b: &[u8]) -> String { let has_single = b.contains(&b'\''); let has_double = b.contains(&b'"'); let quote = if has_single && !has_double { b'"' } else {
b'\'' }; let mut out = String::from("b"); out.push(quote as char); for &x in b { match x { b'\\' => out.push_str("\\\\"), b'\t' => out.push_str("\\t"),
b'\n' => out.push_str("\\n"), b'\r' => out.push_str("\\r"), c if c == quote => { out.push('\\'); out.push(c as char); } 0x20..=0x7e => out.push(x as char),
_ => out.push_str(&format!("\\x{:02x}", x)), } } out.push(quote as char); out }
#[rustfmt::skip]
fn float_str(f: f64) -> String { if f.is_nan() { "nan".to_string() } else if f.is_infinite() { if f > 0.0 { "inf".to_string() } else { "-inf".to_string() } } else {
python_float_repr(f) } }
#[rustfmt::skip]
fn format_py_float(neg: bool, digits: &str, e: i32) -> String { let mut s = String::new(); if neg { s.push('-'); } if e >= 16 || e <= -5 { s.push_str(&digits[..1]);
if digits.len() > 1 { s.push('.'); s.push_str(&digits[1..]); } s.push('e'); s.push(if e < 0 { '-' } else { '+' }); let a = e.unsigned_abs(); if a < 10 { s.push('0'); }
s.push_str(&a.to_string()); } else { let point = e + 1; if point <= 0 { s.push_str("0."); for _ in 0..(-point) { s.push('0'); } s.push_str(digits);
} else if point as usize >= digits.len() { s.push_str(digits); for _ in 0..(point as usize - digits.len()) { s.push('0'); } s.push_str(".0"); } else {
s.push_str(&digits[..point as usize]); s.push('.'); s.push_str(&digits[point as usize..]); } } s }
#[rustfmt::skip]
fn python_float_repr(f: f64) -> String { if f.is_nan() { return "nan".to_string(); } if f.is_infinite() { return if f > 0.0 { "inf".to_string() } else {
"-inf".to_string() }; } if f == 0.0 { return if f.is_sign_negative() { "-0.0".to_string() } else { "0.0".to_string() }; } let neg = f.is_sign_negative();
let (_, digits, exp10) = exact_decimal(f); let bits = f.to_bits(); let e = digits.len() as i32 - 1 + exp10; if digits.len() == 1 {
return format_py_float(neg, &digits, e); } for n in 1..=17usize { if n >= digits.len() { return format_py_float(neg, &digits, e); } let head = &digits[..n];
let rest = &digits[n..]; let rb = rest.as_bytes(); let cmp = if rb[0] > b'5' { 1 } else if rb[0] < b'5' { -1 } else if rb[1..].iter().any(|&b| b != b'0') { 1 } else { 0
}; let up: String = { let mut v: Vec<u8> = head.bytes().map(|b| b - b'0').collect(); let mut i = v.len(); loop { if i == 0 { v.insert(0, 1); break; } i -= 1;
if v[i] == 9 { v[i] = 0; } else { v[i] += 1; break; } } v.iter().map(|d| (b'0' + d) as char).collect() }; let scale = e - n as i32 + 1; let rt = |d: &str| -> bool {
format!("{}{}e{}", if neg { "-" } else { "" }, d, scale) .parse::<f64>() .map(|x| x.to_bits() == bits) .unwrap_or(false) };
let norm = |d: &str, sc: i32| -> (String, i32) { let mut d = d.to_string(); let mut sc = sc; while d.len() > 1 && d.ends_with('0') { d.pop(); sc += 1; } (d, sc) };
let chosen: Option<(String, i32)> = match cmp { -1 => rt(head).then(|| (head.to_string(), scale)), 1 => rt(&up).then(|| norm(&up, scale)), _ => { let d_ok = rt(head);
let u_ok = rt(&up); let (dn, ds) = norm(head, scale); let (un, us) = norm(&up, scale); let d_even = ((dn.as_bytes()[dn.len() - 1] - b'0') & 1) == 0;
let u_even = ((un.as_bytes()[un.len() - 1] - b'0') & 1) == 0; match (d_ok, u_ok) { (true, true) => { if d_even || !u_even { Some((dn, ds)) } else { Some((un, us)) } }
(true, false) => Some((dn, ds)), (false, true) => Some((un, us)), _ => None, } } }; if let Some((d, sc)) = chosen { let out_e = sc + d.len() as i32 - 1;
return format_py_float(neg, &d, out_e); } } format_py_float(neg, &digits, e) }
#[rustfmt::skip]
fn py_repr(v: &P) -> String { match v { P::Str(s) => py_repr_units(s), P::Bytes(b) => bytes_repr(b), P::Bool(b) => { if *b { "True".to_string() } else {
"False".to_string() } } P::Null => "None".to_string(), P::Int(i) | P::IntSub(i) | P::NpInt(i, _) => i.to_string(), P::Big(s) | P::BigSub(s) => s.clone(),
P::Float(f) | P::FloatSub(f) | P::NpFloat(f, _) => float_str(*f), P::Dec(s) => format!("Decimal('{}')", s), P::Frac(n, d) => format!("Fraction({}, {})", n, d),
P::Date(s) => format!("datetime.date({})", s.replace('-', ", ")), P::DateTime(s) => format!("datetime.datetime.fromisoformat('{}')", s),
P::Range(a, b, c) => format!("range({}, {}, {})", a, b, c), P::List(items) => format!( "[{}]", items.iter().map(py_repr).collect::<Vec<_>>().join(", ") ),
P::Tuple(items) => { let inner = items.iter().map(py_repr).collect::<Vec<_>>().join(", "); if items.len() == 1 { format!("({inner},)") } else { format!("({inner})") } }
P::Set(items) | P::Frozen(items) => { format!( "{{{}}}", items.iter().map(py_repr).collect::<Vec<_>>().join(", ") ) } P::Dict(m) => format!( "{{{}}}", m.iter()
.map(|(k, val)| format!("{}: {}", py_repr(k), py_repr(val))) .collect::<Vec<_>>() .join(", ") ), P::Path(s) => format!( "WindowsPath('{}')",
s.replace('\\', "\\\\").replace('\'', "\\'") ), P::Other(n) => format!("<{n}>"), } }
#[rustfmt::skip]
fn py_str(v: &P) -> PStr { match v { P::Null => ps("None"), P::Bool(b) => ps(if *b { "True" } else { "False" }),
P::Int(i) | P::IntSub(i) | P::NpInt(i, _) => ps(&i.to_string()), P::Big(s) | P::BigSub(s) => ps(s), P::Float(f) | P::FloatSub(f) | P::NpFloat(f, _) => ps(&float_str(*f)),
P::Dec(s) => ps(s), P::Frac(n, d) => ps(&format!("{n}/{d}")), P::Date(s) => ps(s), P::DateTime(s) => ps(&s.replacen('T', " ", 1)),
P::Range(a, b, c) => ps(&format!("range({}, {}, {})", a, b, c)), P::Str(s) => s.clone(), P::Path(s) => ps(s), _ => ps(&py_repr(v)), } }
#[rustfmt::skip]
fn check_object(v: &P, required: &[&str], optional: &[&str], label: &str) -> Result<(), PyErr> { let P::Dict(m) = v else {
return Err(PyErr::value(format!("{label}: unknown or missing fields"))); }; let allowed = |k: &P| -> bool { if let P::Str(s) = k { if let Some(k) = pstr_to_string(s) {
return required.contains(&k.as_str()) || optional.contains(&k.as_str()); } } false }; for (k, _) in m { if !allowed(k) {
return Err(PyErr::value(format!("{label}: unknown or missing fields"))); } } for r in required { if !m.iter().any(|(k, _)| matches!(k, P::Str(s) if s == &ps(r))) {
return Err(PyErr::value(format!("{label}: unknown or missing fields"))); } } Ok(()) }
#[rustfmt::skip]
fn text(value: &P, limit: usize, label: &str) -> Result<PStr, PyErr> { let P::Str(s) = value else { return Err(PyErr::value(format!(
"{label}: expected nonempty text up to {limit} characters" ))); }; let stripped = py_strip(s); if stripped.is_empty() || s.len() > limit {
return Err(PyErr::value(format!( "{label}: expected nonempty text up to {limit} characters" ))); } Ok(stripped) }
#[rustfmt::skip]
fn texts( value: &P, maximum: usize, label: &str, limit: usize, minimum: usize, ) -> Result<Vec<PStr>, PyErr> { let P::List(items) = value else {
return Err(PyErr::value(format!("{label}: invalid list length"))); }; if items.len() < minimum || items.len() > maximum {
return Err(PyErr::value(format!("{label}: invalid list length"))); } let mut out = Vec::with_capacity(items.len()); for item in items {
out.push(text(item, limit, label)?); } Ok(out) }
#[rustfmt::skip]
fn refs(value: &P, allowed: &P, maximum: usize, label: &str) -> Result<Vec<PStr>, PyErr> { let got = texts(value, maximum, label, 160, 0)?;
let as_set = set_of_iter(&P::List(got.iter().map(|s| P::Str(s.clone())).collect()))?; if got.len() != as_set.len() { return Err(PyErr::value(format!(
"{label}: duplicated or unobserved reference" ))); } let allowed_set = set_of_iter(allowed)?; for r in &got { if !set_contains(&allowed_set, &P::Str(r.clone()))? {
return Err(PyErr::value(format!( "{label}: duplicated or unobserved reference" ))); } } Ok(got) }
#[rustfmt::skip]
fn number(value: &P, low: f64, high: f64, label: &str, range: &str) -> Result<f64, PyErr> { let n = match value { P::Int(i) => *i as f64, P::Float(f) => *f,
P::Big(s) => match s.parse::<f64>() { Ok(f) if f.is_finite() => f, _ => return Err(PyErr::overflow("int too large to convert to float")), }, _ => {
return Err(PyErr::value(format!( "{label}: expected finite number in {range}" ))); } }; if !n.is_finite() || !(low <= n && n <= high) { return Err(PyErr::value(format!(
"{label}: expected finite number in {range}" ))); } Ok(n) }
#[rustfmt::skip]
fn position(portfolio: &P, symbol: &P) -> Result<(Option<f64>, Option<f64>), PyErr> { let P::Dict(_) = portfolio else { return Ok((None, None)); };
let positions = get_or(portfolio, "positions", empty_dict()); let row: P = if let P::List(items) = &positions { items .iter()
.find(|p| matches!(p, P::Dict(_)) && py_eq(&get_or(p, "symbol", P::Null), symbol)) .cloned() .unwrap_or_else(empty_dict) } else if let P::Dict(_) = &positions {
dict_lookup(positions_dict(&positions), symbol)?.unwrap_or(P::Int(0)) } else { P::Int(0) }; let quantity_val = match &row {
P::Dict(_) => get_or(&row, "quantity", P::Int(0)), other => other.clone(), }; let quantity = match py_float(&quantity_val) { Ok(q) => { if !q.is_finite() || q < 0.0 {
return Ok((None, None)); } Some(q) } Err(e) if e.caught() => return Ok((None, None)), Err(e) => return Err(e), };
let weights = match get_str(portfolio, "actual_weights") { Some(v) => v, None => get_or(portfolio, "weights", empty_dict()), };
let first_weight = if let P::Dict(wm) = &weights { dict_lookup(wm, symbol)? } else { None }; let weight_val = match first_weight { Some(v) if !matches!(v, P::Null) => v,
_ => { if let P::Dict(_) = &row { match get_str(&row, "weight") { Some(v) => v, None => get_or(&row, "actual_weight", P::Null), } } else { P::Null } } };
let weight = match &weight_val { P::Null => None, other => match py_float(other) { Ok(w) => { if !w.is_finite() || w < 0.0 { None } else { Some(w) } }
Err(e) if e.caught() => None, Err(e) => return Err(e), }, }; Ok((quantity, weight)) }
#[rustfmt::skip]
fn positions_dict(v: &P) -> &[(P, P)] { if let P::Dict(m) = v { m } else { &[] } }
#[rustfmt::skip]
fn validate_decision_py( decision: &P, symbols: &P, evidence_ids: &P, metric_refs: &P, portfolio: &P, ) -> Result<P, PyErr> {
check_object(decision, &DECISION_KEYS, &[], "decision")?; let P::Dict(mut result) = deep_clone(decision, 0)? else {
return Err(PyErr::value("decision: unknown or missing fields")); }; let action = get_or(decision, "action", P::Null); let symbol = get_or(decision, "symbol", P::Null);
if !tuple_has(&ACTIONS, &action) || !py_contains(symbols, &symbol)? { return Err(PyErr::value("decision: unknown action or symbol")); }
let raw_weight = get_or(decision, "target_weight", P::Null); let weight: Option<f64> = if matches!(raw_weight, P::Null) { if !tuple_has(&["hold", "wait"], &action) {
return Err(PyErr::value( "target_weight: required for an exposure change", )); } None } else { Some(number(&raw_weight, 0.0, 0.6, "target_weight", "0..0.6")?) };
if tuple_has(&["buy", "increase"], &action) && weight == Some(0.0) { return Err(PyErr::value( "target_weight: entry or increase must be positive", )); }
if tuple_has(&["sell"], &action) && weight != Some(0.0) { return Err(PyErr::value( "target_weight: sell requires a complete exit at zero", )); }
let (quantity, current_weight) = position(portfolio, &symbol)?; if let Some(q) = quantity { if tuple_has(&["increase", "reduce", "sell", "hold"], &action) && q == 0.0 {
return Err(PyErr::value("action: no position to manage")); } if tuple_has(&["buy", "wait"], &action) && q > 0.0 { return Err(PyErr::value(
"action: an existing position requires a management action", )); } if let Some(cw) = current_weight {
if tuple_has(&["increase"], &action) && weight.is_some_and(|w| w <= cw) { return Err(PyErr::value( "target_weight: increase must exceed current weight", )); }
if tuple_has(&["reduce"], &action) && weight.is_some_and(|w| w >= cw) { return Err(PyErr::value( "target_weight: reduce must be below current weight", )); }
if tuple_has(&["hold", "wait"], &action) && weight.is_some_and(|w| (w - cw).abs() > 1e-9) { return Err(PyErr::value( "target_weight: hold/wait cannot change exposure",
)); } } } dict_set( &mut result, P::Str(ps("target_weight")), match weight { None => P::Null, Some(w) => P::Float(w), }, );
let rs = get_or(decision, "reasoning_summary", P::Null); dict_set( &mut result, P::Str(ps("reasoning_summary")), P::Str(text(&rs, 3000, "reasoning_summary")?), );
let hyp = get_or(decision, "hypothesis", P::Null); dict_set( &mut result, P::Str(ps("hypothesis")), P::Str(text(&hyp, 1000, "hypothesis")?), );
let ev = get_or(decision, "evidence_ids", P::Null); let ev_refs = refs(&ev, evidence_ids, 10, "evidence_ids")?;
dict_set(&mut result, P::Str(ps("evidence_ids")), pstr_list(ev_refs)); let mr = get_or(decision, "metric_refs", P::Null);
let mr_refs = refs(&mr, metric_refs, 20, "metric_refs")?; dict_set(&mut result, P::Str(ps("metric_refs")), pstr_list(mr_refs));
let alts_raw = get_or(decision, "alternatives", P::Null); let P::List(mut alts) = alts_raw else { return Err(PyErr::value(
"alternatives: compare at least three distinct actions", )); }; if !(3..=ACTIONS.len()).contains(&alts.len()) { return Err(PyErr::value(
"alternatives: compare at least three distinct actions", )); } let mut seen: Vec<P> = Vec::new(); for alt in alts.iter_mut() {
check_object(alt, &["action", "reason"], &[], "alternative")?; let alt_action = get_or(alt, "action", P::Null);
if !tuple_has(&ACTIONS, &alt_action) || set_contains(&seen, &alt_action)? { return Err(PyErr::value("alternatives: invalid or duplicate action")); }
set_add(&mut seen, &alt_action)?; let alt_reason = get_or(alt, "reason", P::Null); let fixed = text(&alt_reason, 1000, "alternative.reason")?; if let P::Dict(m) = alt {
dict_set(m, P::Str(ps("reason")), P::Str(fixed)); } } dict_set(&mut result, P::Str(ps("alternatives")), P::List(alts));
let risk_raw = get_or(decision, "risk_plan", P::Null); check_object( &risk_raw, &["invalidation", "exit_conditions", "review_triggers"], &["max_loss_pct"], "risk_plan",
)?; let P::Dict(mut risk) = risk_raw else { return Err(PyErr::value("decision: unknown or missing fields")); };
let inv = get_or(&P::Dict(risk.clone()), "invalidation", P::Null); dict_set( &mut risk, P::Str(ps("invalidation")), P::Str(text(&inv, 1000, "risk_plan.invalidation")?),
); for key in ["exit_conditions", "review_triggers"] { let val = dict_get(&risk, key).cloned().unwrap_or(P::Null); let list_val = if matches!(val, P::Str(_)) {
P::List(vec![val]) } else { val }; let label = format!("risk_plan.{key}"); let got = texts(&list_val, 10, &label, 1000, 1)?;
dict_set(&mut risk, P::Str(ps(key)), pstr_list(got)); } if dict_get(&risk, "max_loss_pct").is_some() {
let v = dict_get(&risk, "max_loss_pct").cloned().unwrap_or(P::Null); let n = number(&v, 0.0, 100.0, "risk_plan.max_loss_pct", "0..100")?;
dict_set(&mut risk, P::Str(ps("max_loss_pct")), P::Float(n)); } dict_set(&mut result, P::Str(ps("risk_plan")), P::Dict(risk));
let mgmt_raw = get_or(decision, "management", P::Null); check_object( &mgmt_raw, &["what_changed", "prior_thesis_status", "why_action_now"], &[], "management", )?;
let P::Dict(mut mgmt) = mgmt_raw else { return Err(PyErr::value("decision: unknown or missing fields")); };
let pts = get_or(&P::Dict(mgmt.clone()), "prior_thesis_status", P::Null); if !tuple_has(&THESIS_STATES, &pts) { return Err(PyErr::value(
"management.prior_thesis_status: invalid status", )); } for key in ["what_changed", "why_action_now"] { let v = dict_get(&mgmt, key).cloned().unwrap_or(P::Null);
let label = format!("management.{key}"); dict_set(&mut mgmt, P::Str(ps(key)), P::Str(text(&v, 1500, &label)?)); }
dict_set(&mut result, P::Str(ps("management")), P::Dict(mgmt)); let unc = get_or(decision, "uncertainties", P::Null);
let got = texts(&unc, 10, "uncertainties", 1000, 0)?; dict_set(&mut result, P::Str(ps("uncertainties")), pstr_list(got)); Ok(P::Dict(result)) }
#[rustfmt::skip]
fn msg(start: &str, val: Option<&P>, end: &str) -> PStr { let mut out = ps(start); if let Some(v) = val { out.extend(py_str(v)); } out.extend(ps(end)); out }
#[rustfmt::skip]
fn opportunity_present(value: Option<&P>) -> bool { let Some(P::Dict(m)) = value else { return false; }; let has = |keys: &[&str]| -> bool { keys.iter()
.any(|k| matches!(dict_get(m, k), Some(P::Str(s)) if !py_strip(s).is_empty())) }; has(&["event", "trigger", "observation"]) && has(&["hypothesis", "thesis"]) }
#[rustfmt::skip]
fn entries(value: Option<&P>) -> Vec<P> { match value { Some(P::Dict(m)) => m .iter() .map(|(k, item)| { let mut out: Vec<(P, P)> = Vec::new();
dict_set(&mut out, P::Str(ps("id")), k.clone()); if let P::Dict(im) = item { for (ik, iv) in im { dict_set(&mut out, ik.clone(), iv.clone()); } } else {
dict_set(&mut out, P::Str(ps("value")), item.clone()); } P::Dict(out) }) .collect(), Some(P::List(items)) => items .iter() .filter(|x| matches!(x, P::Dict(_))) .cloned()
.collect(), _ => Vec::new(), } }
#[rustfmt::skip]
fn identifier(row: &P, names: &[&str]) -> Option<PStr> { let P::Dict(_) = row else { return None; }; for name in names { if let Some(P::Str(s)) = get_str(row, name) {
return Some(s); } } None }
#[rustfmt::skip]
fn contains(value: &P, reference: &PStr, depth: usize) -> bool { if depth > 15 { return false; } match value { P::Dict(m) => { let key = P::Str(reference.clone());
if m.iter().any(|(k, _)| py_eq(k, &key)) { return true; } m.iter().any(|(_, v)| contains(v, reference, depth + 1)) }
P::List(items) => items.iter().any(|v| contains(v, reference, depth + 1)), _ => py_eq(value, &P::Str(reference.clone())), } }
#[rustfmt::skip]
fn metric_values(value: &P, reference: &PStr, depth: usize) -> Vec<P> { if depth > 15 { return Vec::new(); } let mut found = Vec::new();
let key = P::Str(reference.clone()); if let P::Dict(m) = value { if let Ok(Some(v)) = dict_lookup(m, &key) { match &v {
P::Dict(_) => found.push(get_or(&v, "value", P::Null)), other => found.push(other.clone()), } }
if identifier(value, &["metric_ref", "ref", "id"]).is_some_and(|id| id == *reference) && dict_get(m, "value").is_some() { found.push(get_or(value, "value", P::Null)); }
if let Some(P::List(mr)) = dict_get(m, "metric_refs") { if mr.iter().any(|r| matches!(r, P::Str(s) if s == reference)) {
if let Some(P::Dict(metrics)) = dict_get(m, "metrics") { let mut suffix = reference.clone(); if let Some(pos) = reference.iter().rposition(|&u| u == 0x3a) {
suffix = reference[pos + 1..].to_vec(); } let metric = match dict_lookup(metrics, &key) { Ok(Some(v)) => Some(v),
_ => dict_lookup(metrics, &P::Str(suffix)).ok().flatten(), }; if let Some(metric) = metric { if !matches!(metric, P::Null) { match &metric {
P::Dict(_) => found.push(get_or(&metric, "value", P::Null)), other => found.push(other.clone()), } } } } } } for (_, v) in m {
found.extend(metric_values(v, reference, depth + 1)); } } else if let P::List(items) = value { for item in items {
found.extend(metric_values(item, reference, depth + 1)); } } found }
#[rustfmt::skip]
fn successful(tool: &P) -> bool { let P::Dict(_) = tool else { return false; }; let status = get_or(tool, "status", P::Null);
tuple_has(&["success", "ok", "completed"], &status) && matches!(get_str(tool, "name"), Some(P::Str(_))) && get_str(tool, "call_id").is_some_and(|v| truthy(&v))
&& get_str(tool, "result").is_some() }
#[rustfmt::skip]
fn review_present(review: &P) -> (bool, bool) { let P::Dict(m) = review else { return (false, false); }; if m.is_empty() { return (false, false); }
let counterfactuals = if let Some(v) = dict_get(m, "counterfactuals") { v.clone() } else if let Some(v) = dict_get(m, "counterfactual") { v.clone() } else {
dict_get(m, "benchmarks").cloned().unwrap_or(P::Null) }; let explanation = [ "summary", "thesis_outcome", "decision_errors", "analysis", "lessons", "outcome", ] .iter()
.any(|k| dict_get(m, k).is_some_and(truthy)); (explanation, truthy(&counterfactuals)) }
#[rustfmt::skip]
fn effective_review(trajectory: &P, review: Option<&P>) -> P { match review { Some(v) if !matches!(v, P::Null) => v.clone(), _ => get_or(trajectory, "review", P::Null), }
}
#[rustfmt::skip]
fn push_gap(gaps: &mut Vec<PStr>, text: PStr) { if !gaps.contains(&text) { gaps.push(text); } }
#[rustfmt::skip]
fn valid_fill(q_raw: &P, p_raw: &P) -> Result<bool, PyErr> { let q = match py_float(q_raw) { Ok(v) => v, Err(e) if e.caught() => return Ok(false),
Err(e) => return Err(e), }; if !q.is_finite() || q <= 0.0 { return Ok(false); } let p = match py_float(p_raw) { Ok(v) => v, Err(e) if e.caught() => return Ok(false),
Err(e) => return Err(e), }; Ok(p > 0.0 && p.is_finite()) }
#[rustfmt::skip]
fn check_bool(b: bool) -> P { P::Bool(b) }
#[rustfmt::skip]
fn assess_episode_py(trajectory: &P, review: Option<&P>) -> Result<P, PyErr> { let P::Dict(tm) = trajectory else {
return Err(PyErr::value("trajectory: expected object")); }; let steps_val = match dict_get(tm, "steps") { Some(v) => v.clone(),
None => dict_get(tm, "items").cloned().unwrap_or_else(empty_list), }; let P::List(steps) = steps_val else { return Err(PyErr::value(
"trajectory.steps: expected at most 2000 steps", )); }; if steps.len() > 2000 { return Err(PyErr::value( "trajectory.steps: expected at most 2000 steps", )); }
let origin = get_or(trajectory, "sample_origin", P::Str(ps("unknown"))); let final_review = effective_review(trajectory, review);
let program_result = get_or(trajectory, "program_result", empty_dict()); let opportunity_recorded = opportunity_present(dict_get(tm, "opportunity"));
let not_empty_steps = !steps.is_empty(); let mut decisions_valid = not_empty_steps; let mut tool_traceable = not_empty_steps; let mut source_traceable = not_empty_steps;
let mut metrics_traceable = not_empty_steps; let mut time_isolated = not_empty_steps; let mut generation_recorded = not_empty_steps; let mut entry_filled = false;
let mut position_managed = false; let mut final_position_flat = false; let outcome_recorded = dict_get(tm, "result").is_some_and(truthy);
let mut gaps: Vec<PStr> = Vec::new(); let mut prior_as_of: Option<i64> = None; let mut entry_time: Option<i64> = None; let mut exited = false;
let mut all_declined = not_empty_steps; let mut final_portfolio: Option<P> = None; let symbols_val = dict_get(tm, "symbols").cloned().unwrap_or_else(empty_list);
let mut symbols: Vec<P> = set_of_iter(&symbols_val)?; for row in &steps { if let P::Dict(_) = row { let dec = get_or(row, "decision", P::Null);
if matches!(dec, P::Dict(_)) { set_add(&mut symbols, &get_or(&dec, "symbol", P::Null))?; } } } symbols.retain(|s| !matches!(s, P::Null));
for (idx, row) in steps.iter().enumerate() { let number = idx + 1; let P::Dict(_) = row else { decisions_valid = false; push_gap( &mut gaps,
msg("步骤 ", Some(&P::Int(number as i64)), " 不是结构化记录。"), ); continue; }; let label_val = if let Some(v) = get_str(row, "step_id") { v } else { P::Int(number as i64) };
let raw_decision = get_or(row, "decision", empty_dict()); let as_of = when(Some(&get_or(row, "as_of", P::Null)));
if as_of.is_none() || prior_as_of.is_some_and(|p| as_of.is_some_and(|a| a <= p)) { time_isolated = false; push_gap( &mut gaps,
msg("步骤 ", Some(&label_val), " 的决策时钟缺失或未严格递增。"), ); } if as_of.is_some() { prior_as_of = as_of; } let evidence = entries(get_str(row, "evidence").as_ref());
let metrics = entries(get_str(row, "metrics").as_ref()); let mut eids: Vec<P> = Vec::new(); for item in &evidence {
if let Some(s) = identifier(item, &["evidence_id", "source_id", "id"]) { set_add(&mut eids, &P::Str(s))?; } } let mut mids: Vec<P> = Vec::new(); for item in &metrics {
if let Some(s) = identifier(item, &["metric_ref", "ref", "id"]) { set_add(&mut mids, &P::Str(s))?; } } let portfolio_before = get_or(row, "portfolio_before", P::Null);
let decision = match validate_decision_py( &raw_decision, &P::Set(symbols.clone()), &P::Set(eids), &P::Set(mids), &portfolio_before, ) { Ok(d) => d,
Err(e) if e.caught() => { decisions_valid = false; let mut text = msg("步骤 ", Some(&label_val), " 的公开决策契约不完整："); text.extend(ps(&e.msg)); push_gap(&mut gaps, text);
empty_dict() } Err(e) => return Err(e), }; let action = get_or(&decision, "action", P::Null); all_declined = all_declined && tuple_has(&["wait"], &action);
let tools_val = get_or(row, "tools", empty_list()); let successful_tools: Vec<P> = match &tools_val {
P::List(items) => items.iter().filter(|t| successful(t)).cloned().collect(), _ => Vec::new(), }; if successful_tools.is_empty() { tool_traceable = false; push_gap(
&mut gaps, msg("步骤 ", Some(&label_val), " 缺少实际成功工具调用账本。"), ); } for tool in &successful_tools { let tool_time = when(get_str(tool, "as_of").as_ref());
if tool_time.is_none() || as_of.is_none() || tool_time.is_some_and(|t| as_of.is_some_and(|a| t > a)) { time_isolated = false;
let mut text = msg("步骤 ", Some(&label_val), " 的工具 "); text.extend(py_str(&get_or(tool, "name", P::Null))); text.extend(ps(" 缺少模拟时钟或含决策时点之后的信息。"));
push_gap(&mut gaps, text); } } let ref_sets: [(&str, &Vec<P>, &[&str], bool); 2] = [ ( "evidence_ids", &evidence, &["evidence_id", "source_id", "id"], true, ),
("metric_refs", &metrics, &["metric_ref", "ref", "id"], false), ]; for (key, entries, names, is_evidence) in ref_sets {
let refs_val = get_or(&decision, key, empty_list()); if !truthy(&refs_val) { if is_evidence { source_traceable = false; } else { metrics_traceable = false; } push_gap(
&mut gaps, msg( "步骤 ", Some(&label_val), if is_evidence { " 未引用调查证据。" } else { " 未引用行情指标。" }, ), ); } if let P::List(ref_items) = &refs_val { for reference in ref_items {
let ref_units = py_str(reference); let item = entries.iter().find(|e| { identifier(e, names).is_some_and(|id| py_eq(&P::Str(id), reference)) });
let found_any = item.is_some() && successful_tools.iter().any(|tool| { get_str(tool, "result").is_some_and(|r| contains(&r, &ref_units, 0)) });
let Some(item) = item else { if is_evidence { source_traceable = false; } else { metrics_traceable = false; } let mut t = msg("步骤 ", Some(&label_val), " 的 ");
t.extend(ref_units); t.extend(ps(" 无法对应本轮实际工具结果。")); push_gap(&mut gaps, t); continue; }; if !found_any { if is_evidence { source_traceable = false; } else {
metrics_traceable = false; } let mut t = msg("步骤 ", Some(&label_val), " 的 "); t.extend(ref_units); t.extend(ps(" 无法对应本轮实际工具结果。")); push_gap(&mut gaps, t); continue; }
if !is_evidence { let value = get_str(item, "value"); let bound = value.as_ref().is_some_and(|v| { successful_tools.iter().any(|tool| {
get_str(tool, "result").is_some_and(|r| { metric_values(&r, &ref_units, 0) .iter() .any(|mv| py_eq(v, mv)) }) }) }); if !bound { metrics_traceable = false;
let mut t = msg("步骤 ", Some(&label_val), " 的 "); t.extend(ref_units.clone()); t.extend(ps(" 数值与工具原返回未绑定或不一致。")); push_gap(&mut gaps, t); } }
let stamp_val = if let Some(v) = get_str(item, "available_at") { v } else if let Some(v) = get_str(item, "as_of") { v } else { get_or(item, "published_at", P::Null) };
let stamp = when(Some(&stamp_val)); if stamp.is_none() || as_of.is_none() || stamp.is_some_and(|s| as_of.is_some_and(|a| s > a)) { time_isolated = false;
let mut t = msg("步骤 ", Some(&label_val), " 的 "); t.extend(ref_units); t.extend(ps(" 缺少可得时间或在决策之后才可得。")); push_gap(&mut gaps, t); } } } }
let generation = match get_str(row, "generation") { Some(v) => v, None => get_or(trajectory, "generation", empty_dict()), }; let gen_ok = match &generation {
P::Dict(_) => { get_str(&generation, "run_id").is_some_and(|v| truthy(&v)) && get_str(&generation, "model").is_some_and(|v| truthy(&v)) } _ => false, }; if !gen_ok {
generation_recorded = false; } let symbol = get_or(&decision, "symbol", P::Null); let before = get_or(row, "portfolio_before", P::Null);
let before_quantity = position(&before, &symbol)?.0; if let (Some(et), Some(ao)) = (entry_time, as_of) { if ao >= et && before_quantity.is_some_and(|q| q != 0.0)
&& tuple_has(&["hold", "increase", "reduce"], &action) { position_managed = true; } } let fills_val = get_or(row, "fills", empty_list());
let fills: &[P] = match &fills_val { P::List(items) => items, _ => &[], }; for fill in fills { let P::Dict(_) = fill else { continue; };
if !py_eq(&get_or(fill, "symbol", P::Null), &symbol) { continue; } let q_raw = get_or(fill, "quantity", P::Int(0)); let p_raw = get_or(fill, "price", P::Int(0));
if !valid_fill(&q_raw, &p_raw)? { continue; } let execution_val = match get_str(fill, "execution_date") { Some(v) => v, None => get_or(row, "execution_date", P::Null), };
let execution = when(Some(&execution_val)); if execution.is_none() || as_of.is_none() || execution.is_some_and(|e| as_of.is_some_and(|a| e <= a)) { time_isolated = false;
push_gap( &mut gaps, msg("步骤 ", Some(&label_val), " 的成交缺少晚于决策的执行时间。"), ); } let side = get_or(fill, "side", P::Null); if tuple_has(&["buy"], &side) { entry_filled = true;
if entry_time.is_none() { entry_time = execution; } } if tuple_has(&["sell"], &side) && entry_filled { exited = true; } }
if let Some(v) = get_str(row, "portfolio_after") { final_portfolio = Some(v); } } if let Some(fp) = &final_portfolio {
if matches!(fp, P::Dict(_)) && !symbols.is_empty() { let positions = get_or(fp, "positions", empty_dict()); let mut portfolio_symbols: Vec<P> = Vec::new();
match &positions { P::Dict(pm) => { for (k, _) in pm { set_add(&mut portfolio_symbols, k)?; } } P::List(items) => { for row in items { if let P::Dict(_) = row {
set_add(&mut portfolio_symbols, &get_or(row, "symbol", P::Null))?; } } } _ => {} } let mut union = symbols.clone(); for s in &portfolio_symbols { set_add(&mut union, s)?;
} let mut flat = true; for symbol in &union { let q = position(fp, symbol)?.0; if !matches!(q, Some(v) if v == 0.0) { flat = false; break; } } final_position_flat = flat;
} } let exit_filled = exited && final_position_flat; let (review_recorded, mut counterfactual_recorded) = review_present(&final_review);
if let P::Dict(_) = &program_result { if get_str(&program_result, "counterfactuals").is_some_and(|v| truthy(&v)) { counterfactual_recorded = true; } }
let lifecycle = entry_filled && position_managed && exit_filled && final_position_flat; let kind = if lifecycle { "closed_trade_episode"
} else if all_declined && !entry_filled { "declined_opportunity" } else if entry_filled { "open_trade_episode" } else { "incomplete_episode" };
let origin_in_origins = tuple_has(&ORIGINS, &origin); let origin_model_run = tuple_has(&["model_run"], &origin); let base = opportunity_recorded && decisions_valid
&& tool_traceable && source_traceable && metrics_traceable && time_isolated && outcome_recorded && review_recorded && counterfactual_recorded;
let complete = origin_in_origins && base && (lifecycle || kind == "declined_opportunity"); let labels: [(&str, bool, &str); 7] = [ ( "opportunity_recorded",
opportunity_recorded, "缺少机会发现记录。", ), ("entry_filled", entry_filled, "没有实际模拟买入成交。"), ( "position_managed", position_managed, "没有入场后下一时点的持仓观察或增减仓管理。", ),
("exit_filled", exit_filled, "没有完成清仓退出。"), ("outcome_recorded", outcome_recorded, "缺少程序记录的结果。"), ( "review_recorded", review_recorded, "缺少对决策与假设的事后复盘。", ), (
"counterfactual_recorded", counterfactual_recorded, "缺少显式反事实比较。", ), ]; for (key, value, label) in labels { let excused = kind == "declined_opportunity"
&& matches!(key, "entry_filled" | "position_managed" | "exit_filled"); if !value && !excused { push_gap(&mut gaps, ps(label)); } } if !origin_in_origins { push_gap(
&mut gaps, ps("样本来源类型未登记，不能归为真实模型运行或历史重建。"), ); } if origin_model_run && !generation_recorded { push_gap(&mut gaps, ps("缺少实际模型运行 ID 或模型标识。")); }
let checks = P::Dict(vec![ ( P::Str(ps("opportunity_recorded")), check_bool(opportunity_recorded), ), (P::Str(ps("decisions_valid")), check_bool(decisions_valid)),
(P::Str(ps("tool_traceable")), check_bool(tool_traceable)), (P::Str(ps("source_traceable")), check_bool(source_traceable)), ( P::Str(ps("metrics_traceable")),
check_bool(metrics_traceable), ), (P::Str(ps("time_isolated")), check_bool(time_isolated)), ( P::Str(ps("generation_recorded")), check_bool(generation_recorded), ),
(P::Str(ps("entry_filled")), check_bool(entry_filled)), (P::Str(ps("position_managed")), check_bool(position_managed)),
(P::Str(ps("exit_filled")), check_bool(exit_filled)), ( P::Str(ps("final_position_flat")), check_bool(final_position_flat), ),
(P::Str(ps("outcome_recorded")), check_bool(outcome_recorded)), (P::Str(ps("review_recorded")), check_bool(review_recorded)), ( P::Str(ps("counterfactual_recorded")),
check_bool(counterfactual_recorded), ), ]); let countable = complete && lifecycle && origin_model_run && generation_recorded; Ok(P::Dict(vec![ ( P::Str(ps("episode_id")),
get_or(trajectory, "episode_id", P::Null), ), (P::Str(ps("sample_origin")), origin), (P::Str(ps("sample_kind")), P::Str(ps(kind))),
(P::Str(ps("research_chain_complete")), check_bool(complete)), (P::Str(ps("structurally_complete")), check_bool(complete)),
(P::Str(ps("lifecycle_complete")), check_bool(lifecycle)), (P::Str(ps("countable_model_episode")), check_bool(countable)), (P::Str(ps("checks")), checks), (
P::Str(ps("gaps")), P::List(gaps.into_iter().map(P::Str).collect()), ), ( P::Str(ps("domain_quality_review")), P::Dict(vec![
(P::Str(ps("status")), P::Str(ps("pending_human"))), ( P::Str(ps("scope")), P::Str(ps( "证据解释、假设合理性、交易取舍与反事实质量须人工审阅；收益不作为正确性或能力证明。", )), ), ]), ), ])) }
// ---- ISO 8601 parsing for `_when` (Python 3.12 `datetime.fromisoformat`) ----
#[derive(Clone, Copy)]
#[rustfmt::skip]
struct Iso { year: i64, month: i64, day: i64, local_us: i64, offset_us: Option<i64>, }
#[rustfmt::skip]
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 { let y = if m <= 2 { y - 1 } else { y }; let era = if y >= 0 { y } else { y - 399 } / 400; let yoe = y - era * 400;
let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1; let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; era * 146097 + doe - 719468 }
#[rustfmt::skip]
fn civil_from_days(z: i64) -> (i64, i64, i64) { let z = z + 719468; let era = if z >= 0 { z } else { z - 146096 } / 146097; let doe = z - era * 146097;
let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; let y = yoe + era * 400; let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); let mp = (5 * doy + 2) / 153;
let d = doy - (153 * mp + 2) / 5 + 1; let m = mp + if mp < 10 { 3 } else { -9 }; (y + i64::from(m <= 2), m, d) }
#[rustfmt::skip]
fn iso_weekday(days: i64) -> i64 { (days + 3).rem_euclid(7) + 1 }
#[rustfmt::skip]
fn leap(y: i64) -> bool { (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 }
#[rustfmt::skip]
fn days_in_month(y: i64, m: i64) -> i64 { match m { 1 | 3 | 5 | 7 | 8 | 10 | 12 => 31, 4 | 6 | 9 | 11 => 30, 2 => { if leap(y) { 29 } else { 28 } } _ => 0, } }
#[rustfmt::skip]
fn monday_of_week1(year: i64) -> i64 { let jan4 = days_from_civil(year, 1, 4); jan4 - (iso_weekday(jan4) - 1) }
#[rustfmt::skip]
fn is_digit(b: u8) -> bool { b.is_ascii_digit() }
#[rustfmt::skip]
fn parse_digits(b: &[u8], p: &mut usize, n: usize) -> Option<i64> { let mut v = 0i64; for k in 0..n { let c = *b.get(*p + k).unwrap_or(&0); if !is_digit(c) { return None; } v = v * 10 + i64::from(c - b'0'); } *p += n; Some(v) }
#[rustfmt::skip]
fn find_iso_separator(b: &[u8]) -> isize { let len = b.len(); if len == 7 { return 7; } if b[4] == b'-' { if b[5] == b'W' { if len < 8 { return -1; } if len > 8 && b[8] == b'-' { if len == 9 { return -1; } if len > 10 && is_digit(b[10]) { return 8; } return 10; } else { return 8; } } else { return 10; } } else if b[4] == b'W' { let mut idx = 7usize; while idx < len && is_digit(b[idx]) { idx += 1; } if idx < 9 { return idx as isize; } if idx.is_multiple_of(2) { return 7; } return 8; } else { return 8; } }
#[rustfmt::skip]
fn iso_to_ymd(iso_year: i64, iso_week: i64, iso_day: i64) -> Option<(i64, i64, i64)> { if !(1..=9999).contains(&iso_year) { return None; } if iso_week <= 0 || iso_week >= 53 { let mut oor = true; if iso_week == 53 { let first = iso_weekday(days_from_civil(iso_year, 1, 1)); if first == 4 || (first == 3 && leap(iso_year)) { oor = false; } } if oor { return None; } } if iso_day <= 0 || iso_day >= 8 { return None; } let target = monday_of_week1(iso_year) + (iso_week - 1) * 7 + (iso_day - 1); let (y, m, d) = civil_from_days(target); if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) { return None; } Some((y, m, d)) }
#[rustfmt::skip]
fn parse_iso_date(b: &[u8], len: usize) -> Option<(i64, i64, i64)> { let mut p = 0usize; let year = parse_digits(b, &mut p, 4)?; let uses = b.get(p) == Some(&b'-'); if uses { p += 1; } if b.get(p) == Some(&b'W') { p += 1; let week = parse_digits(b, &mut p, 2)?; let iso_day = if p < len { if uses { if b.get(p) != Some(&b'-') { return None; } p += 1; } parse_digits(b, &mut p, 1)? } else { 1 }; return iso_to_ymd(year, week, iso_day); } let month = parse_digits(b, &mut p, 2)?; if uses { if b.get(p) != Some(&b'-') { return None; } p += 1; } let day = parse_digits(b, &mut p, 2)?; if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) { return None; } Some((year, month, day)) }
#[rustfmt::skip]
fn parse_hh(b: &[u8], start: usize, end: usize) -> Option<(i64, i64, i64, i64, i32)> { let mut p = start; let mut vals = [0i64; 3]; let mut has_sep = true; for i in 0..3 { let v = parse_digits(b, &mut p, 2)?; vals[i] = v; let c = if p < b.len() { let c = b[p]; p += 1; c } else { 0u8 }; if i == 0 { has_sep = c == b':'; } if p >= end { return Some((vals[0], vals[1], vals[2], 0, if c != 0 { 1 } else { 0 })); } if has_sep && c == b':' { continue; } if c == b'.' || c == b',' { break; } if !has_sep { p -= 1; } else { return None; } } let len_remains = end.saturating_sub(p); let to_parse = len_remains.min(6); let raw = parse_digits(b, &mut p, to_parse)?; let mut us = raw; if to_parse < 6 { if to_parse == 0 { us = 0; } else { let corr = [100000i64, 10000, 1000, 100, 10]; us *= corr[to_parse - 1]; } } while p < b.len() && is_digit(b[p]) { p += 1; } let rv = if b.get(p).copied().unwrap_or(0) != 0 { 1 } else { 0 }; Some((vals[0], vals[1], vals[2], us, rv)) }
#[rustfmt::skip]
fn parse_iso_time(b: &[u8], start: usize) -> Option<(i64, i64, i64, i64, Option<i64>)> { let full = b.len(); let mut tz = full; for (j, &c) in b.iter().enumerate().skip(start) { if matches!(c, b'Z' | b'+' | b'-') { tz = j; break; } } let (h, mi, s, us, rv) = parse_hh(b, start, tz)?; if tz == full { if rv == 1 { return None; } return Some((h, mi, s, us, None)); } if b[tz] == b'Z' { if tz + 1 != full { return None; } return Some((h, mi, s, us, Some(0))); } let sign = if b[tz] == b'-' { -1i64 } else { 1i64 }; let (th, tm, ts, tus, rv2) = parse_hh(b, tz + 1, full)?; if rv2 != 0 { return None; } let toff = sign * (th * 3600 + tm * 60 + ts); let off = toff * 1_000_000 + sign * tus; if off <= -86_400_000_000 || off >= 86_400_000_000 { return None; } Some((h, mi, s, us, Some(off))) }
#[rustfmt::skip]
fn parse_iso_units(units: &PStr) -> Option<Iso> { if units.len() < 7 { return None; } let mut u = units.to_vec(); let sur = |c: u32| (c >> 10) == 54 || (c >> 10) == 55; for &pos in &[7usize, 8, 10] { if pos < u.len() && sur(u[pos]) { u[pos] = b'T' as u32; break; } } if u.iter().any(|&c| sur(c)) { return None; } let text: String = u.iter().filter_map(|&c| char::from_u32(c)).collect(); let b = text.as_bytes(); let sep = find_iso_separator(b); if sep < 0 { return None; } let dlen = sep as usize; let (y, m, d) = parse_iso_date(b, dlen)?; let mut local = days_from_civil(y, m, d) * 86_400_000_000; let mut offset = None; if b.len() > dlen { let mut p = dlen; let lead = b[p]; p += if lead.is_ascii() { 1 } else { match lead & 0xf0 { 0xe0 => 3, 0xf0 => 4, _ => 2 } }; if p > b.len() { return None; } let (h, mi, s, us, off) = parse_iso_time(b, p)?; if h > 23 || mi > 59 || s > 59 || us > 999_999 { return None; } local += (h * 3600 + mi * 60 + s) * 1_000_000 + us; offset = off; } Some(Iso { year: y, month: m, day: d, local_us: local, offset_us: offset }) }
#[rustfmt::skip]
fn when(value: Option<&P>) -> Option<i64> { let Some(P::Str(s)) = value else { return None; }; if s.len() == 10 { let p = parse_iso_units(s)?; let days = days_from_civil(p.year, p.month, p.day); let end = days * 86_400_000_000 + (23 * 3600 + 59 * 60 + 59) * 1_000_000 + 999_999; return Some(end - 8 * 3600 * 1_000_000); } let mut replaced: PStr = Vec::with_capacity(s.len() + 4); for &u in s { if u == b'Z' as u32 { replaced.extend(ps("+00:00")); } else { replaced.push(u); } } let p = parse_iso_units(&replaced)?; Some(p.local_us - p.offset_us?) }

// ---- Python json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) ----
#[rustfmt::skip]
fn push_ascii(out: &mut PStr, s: &str) { out.extend(ps(s)); }
#[rustfmt::skip]
fn json_escape_units(s: &PStr, out: &mut PStr) { out.push(0x22); for &u in s { match u { 0x22 => { out.push(0x5c); out.push(0x22); } 0x5c => { out.push(0x5c);
out.push(0x5c); } 0x08 => push_ascii(out, "\\b"), 0x0c => push_ascii(out, "\\f"), 0x0a => push_ascii(out, "\\n"), 0x0d => push_ascii(out, "\\r"),
0x09 => push_ascii(out, "\\t"), c if c < 0x20 => push_ascii(out, &format!("\\u{:04x}", c)), c => out.push(c), } } out.push(0x22); }
#[rustfmt::skip]
fn json_key(k: &P) -> Result<PStr, PyErr> { match k { P::Str(s) => Ok(s.clone()), P::Bool(b) => Ok(ps(if *b { "true" } else { "false" })), P::Null => Ok(ps("null")),
P::Int(i) | P::IntSub(i) => Ok(ps(&i.to_string())), P::Big(s) | P::BigSub(s) => Ok(ps(s)), P::Float(f) | P::FloatSub(f) => { if !f.is_finite() {
return Err(PyErr::value(format!( "Out of range float values are not JSON compliant: {}", float_str(*f) ))); } Ok(ps(&python_float_repr(*f))) }
other => Err(PyErr::type_(format!( "keys must be str, int, float, bool or None, not {}", short_type(other) ))), } }
#[rustfmt::skip]
fn json_write(v: &P, level: usize, out: &mut PStr) -> Result<(), PyErr> { if level > 991 { return Err(recursion_err()); } match v { P::Null => push_ascii(out, "null"),
P::Bool(b) => push_ascii(out, if *b { "true" } else { "false" }), P::Int(i) | P::IntSub(i) => push_ascii(out, &i.to_string()),
P::Big(s) | P::BigSub(s) => push_ascii(out, s), P::Float(f) | P::FloatSub(f) => { if !f.is_finite() { return Err(PyErr::value(format!(
"Out of range float values are not JSON compliant: {}", float_str(*f) ))); } push_ascii(out, &python_float_repr(*f)); } P::Str(s) => json_escape_units(s, out),
P::List(items) | P::Tuple(items) => { if items.is_empty() { push_ascii(out, "[]"); } else { push_ascii(out, "[\n"); for (idx, item) in items.iter().enumerate() {
for _ in 0..=level { push_ascii(out, "  "); } json_write(item, level + 1, out)?; if idx + 1 < items.len() { out.push(0x2c); } out.push(0x0a); } for _ in 0..level {
push_ascii(out, "  "); } out.push(0x5d); } } P::Dict(m) => { if m.is_empty() { push_ascii(out, "{}"); } else { push_ascii(out, "{\n");
for (idx, (k, val)) in m.iter().enumerate() { let key = json_key(k)?; for _ in 0..=level { push_ascii(out, "  "); } json_escape_units(&key, out); push_ascii(out, ": ");
json_write(val, level + 1, out)?; if idx + 1 < m.len() { out.push(0x2c); } out.push(0x0a); } for _ in 0..level { push_ascii(out, "  "); } out.push(0x7d); } } other => {
return Err(PyErr::type_(format!( "Object of type {} is not JSON serializable", short_type(other) ))); } } Ok(()) }
#[rustfmt::skip]
fn json_dumps(v: &P) -> Result<PStr, PyErr> { let mut out = Vec::new(); json_write(v, 0, &mut out)?; Ok(out) }
#[rustfmt::skip]
fn py_join(items: &P, sep: &PStr) -> Result<PStr, PyErr> { let parts: Vec<PStr> = match items { P::List(items) | P::Tuple(items) | P::Set(items) | P::Frozen(items) => {
let mut out = Vec::with_capacity(items.len()); for (idx, item) in items.iter().enumerate() { match item { P::Str(s) => out.push(s.clone()), other => {
return Err(PyErr::type_(format!( "sequence item {idx}: expected str instance, {} found", short_type(other) ))); } } } out } P::Bytes(_) | P::Range(_, _, _) => {
let empty = matches!(items, P::Bytes(b) if b.is_empty()) || matches!(items, P::Range(a, b, c) if range_len(*a, *b, *c) == 0); if empty { Vec::new() } else {
return Err(PyErr::type_( "sequence item 0: expected str instance, int found", )); } } P::Dict(m) => { let mut out = Vec::with_capacity(m.len());
for (idx, (k, _)) in m.iter().enumerate() { match k { P::Str(s) => out.push(s.clone()), other => { return Err(PyErr::type_(format!(
"sequence item {idx}: expected str instance, {} found", short_type(other) ))); } } } out } P::Str(s) => s.iter().map(|&u| vec![u]).collect(),
_ => return Err(PyErr::type_("can only join an iterable")), }; let mut out = Vec::new(); for (idx, p) in parts.iter().enumerate() { if idx > 0 {
out.extend(sep.iter().copied()); } out.extend(p.iter().copied()); } Ok(out) }
#[rustfmt::skip]
fn iter_values(v: &P) -> Result<Vec<P>, PyErr> { match v { P::List(x) | P::Tuple(x) | P::Set(x) | P::Frozen(x) => Ok(x.clone()),
P::Str(s) => Ok(s.iter().map(|&u| P::Str(vec![u])).collect()), P::Bytes(b) => Ok(b.iter().map(|&x| P::Int(i64::from(x))).collect()),
P::Range(a, b, c) => Ok(range_items(*a, *b, *c)), P::Dict(m) => Ok(m.iter().map(|(k, _)| k.clone()).collect()), other => Err(PyErr::type_(format!(
"'{}' object is not iterable", tp_name(other) ))), } }
#[rustfmt::skip]
fn unhashable_type(v: &P) -> Option<&'static str> { match unhashable(v) { Some(e) => Some(if e.msg.contains("list") { "list" } else if e.msg.contains("dict") { "dict"
} else { "set" }), None => None, } }
#[rustfmt::skip]
fn render_episode_py(trajectory: &P, review: Option<&P>) -> Result<P, PyErr> { let assessment = assess_episode_py(trajectory, review)?;
let P::Dict(tm) = trajectory else { return Err(PyErr::value("trajectory: expected object")); }; let sample_origin = get_or(&assessment, "sample_origin", P::Null);
let origin_label: &str = match &sample_origin { P::Str(s) => match pstr_to_string(s).as_deref() { Some("model_run") => "实际模型运行记录",
Some("historical_reconstruction") => "事后历史重建", Some("synthetic_test") => "合成测试记录", _ => "未登记", }, other => { if let Some(t) = unhashable_type(other) {
return Err(PyErr::type_(format!("unhashable type: '{t}'"))); } "未登记" } }; let sample_kind = py_str(&get_or(&assessment, "sample_kind", P::Null));
let episode_id = get_or(trajectory, "episode_id", P::Str(ps("未登记"))); let mut lines: Vec<PStr> = Vec::new(); lines.push(ps("# 完整交易研究轨迹")); lines.push(ps(""));
let mut l = ps("Episode："); l.extend(py_str(&episode_id)); lines.push(l); let mut l = ps("样本来源："); l.extend(ps(origin_label)); l.extend(ps("；类型："));
l.extend(sample_kind); lines.push(l); lines.push(ps("")); lines.push(ps( "公开判断记录包括假设、证据联系、备选方案和修订；不记录模型私有思维链。", )); lines.push(ps("")); lines.push(ps("## 机会发现"));
lines.push(ps("")); lines.push(json_dumps(&get_or( trajectory, "opportunity", empty_dict(), ))?); lines.push(ps("")); lines.push(ps("## 决策当时的调查与执行")); lines.push(ps(""));
let steps_val = match dict_get(tm, "steps") { Some(v) => v.clone(), None => dict_get(tm, "items").cloned().unwrap_or_else(empty_list), };
if let P::List(steps) = &steps_val { for (idx, row) in steps.iter().enumerate() { let number = idx + 1; let P::Dict(_) = row else { continue; };
let decision = match get_str(row, "decision") { Some(v) if matches!(v, P::Dict(_)) => v, _ => empty_dict(), }; let as_of = match get_str(row, "as_of") {
Some(v) => py_str(&v), None => ps("时点未登记"), }; let action = match get_str(&decision, "action") { Some(v) => py_str(&v), None => ps("动作未登记"), };
let hypothesis = match get_str(&decision, "hypothesis") { Some(v) => py_str(&v), None => ps("未记录"), }; let reasoning = match get_str(&decision, "reasoning_summary") {
Some(v) => py_str(&v), None => ps("未记录"), }; let evidence_ids = get_or(&decision, "evidence_ids", empty_list()); let evidence_join = py_join(&evidence_ids, &ps(", "))?;
let evidence_text = if evidence_join.is_empty() { ps("未记录") } else { evidence_join }; let metric_refs = get_or(&decision, "metric_refs", empty_list());
let metric_join = py_join(&metric_refs, &ps(", "))?; let metric_text = if metric_join.is_empty() { ps("未记录") } else { metric_join }; let mut l = ps("### ");
l.extend(ps(&number.to_string())); l.extend(ps(". ")); l.extend(as_of); l.extend(ps(" · ")); l.extend(action); lines.push(l); lines.push(ps("")); let mut l = ps("假设：");
l.extend(hypothesis); lines.push(l); lines.push(ps("")); let mut l = ps("公开判断依据："); l.extend(reasoning); lines.push(l); lines.push(ps("")); let mut l = ps("证据引用：");
l.extend(evidence_text); lines.push(l); lines.push(ps("")); let mut l = ps("指标引用："); l.extend(metric_text); lines.push(l); lines.push(ps(""));
lines.push(ps("**备选行动及取舍**")); lines.push(ps("")); let alternatives = get_or(&decision, "alternatives", empty_list()); for alt in iter_values(&alternatives)? {
if matches!(alt, P::Dict(_)) { let alt_action = get_or(&alt, "action", P::Null); let alt_reason = get_or(&alt, "reason", P::Str(ps(""))); let mut l = ps("- ");
l.extend(py_str(&alt_action)); l.extend(ps("：")); l.extend(py_str(&alt_reason)); lines.push(l); } } let management = get_or(&decision, "management", empty_dict());
let risk = get_or(&decision, "risk_plan", empty_dict()); let uncertainties = get_or(&decision, "uncertainties", empty_list()); lines.push(ps(""));
lines.push(ps("**持仓管理与假设修订**")); lines.push(ps("")); lines.push(ps("```json")); lines.push(json_dumps(&management)?); lines.push(ps("```")); lines.push(ps(""));
lines.push(ps("**风险、退出条件与再检查触发器**")); lines.push(ps("")); lines.push(ps("```json")); lines.push(json_dumps(&risk)?); lines.push(ps("```")); lines.push(ps(""));
lines.push(ps("**未知项**")); lines.push(ps("")); lines.push(json_dumps(&uncertainties)?); lines.push(ps("")); lines.push(ps("**当时可见的来源与精确指标**")); lines.push(ps(""));
lines.push(ps("```json")); let sources = P::Dict(vec![ ( P::Str(ps("evidence")), get_or(row, "evidence", empty_list()), ),
(P::Str(ps("metrics")), get_or(row, "metrics", empty_dict())), ]); lines.push(json_dumps(&sources)?); lines.push(ps("```")); lines.push(ps(""));
lines.push(ps("**程序账本：决策目标、前后持仓及实际模拟成交**")); lines.push(ps("")); lines.push(ps("```json")); let ledger = P::Dict(vec![
(P::Str(ps("symbol")), get_or(&decision, "symbol", P::Null)), ( P::Str(ps("target_weight")), get_or(&decision, "target_weight", P::Null), ), (
P::Str(ps("execution_date")), get_or(row, "execution_date", P::Null), ), ( P::Str(ps("portfolio_before")), get_or(row, "portfolio_before", P::Null), ), (
P::Str(ps("portfolio_after")), get_or(row, "portfolio_after", P::Null), ), (P::Str(ps("fills")), get_or(row, "fills", empty_list())), ]);
lines.push(json_dumps(&ledger)?); lines.push(ps("```")); lines.push(ps("")); lines.push(ps("**实际工具调用与返回**")); lines.push(ps("")); lines.push(ps("```json"));
lines.push(json_dumps(&get_or(row, "tools", empty_list()))?); lines.push(ps("```")); lines.push(ps("")); lines.push(ps("**运行标识**")); lines.push(ps(""));
lines.push(ps("```json")); lines.push(json_dumps(&get_or(row, "generation", empty_dict()))?); lines.push(ps("```")); lines.push(ps("")); } }
let final_review = effective_review(trajectory, review); let structurally = matches!( get_str(&assessment, "structurally_complete"), Some(P::Bool(true)) );
let lifecycle = matches!( get_str(&assessment, "lifecycle_complete"), Some(P::Bool(true)) ); lines.push(ps("## 事后结果")); lines.push(ps(""));
lines.push(ps("以下结果和反事实不属于前述决策当时的信息。")); lines.push(ps("")); lines.push(ps("```json")); lines.push(json_dumps(&get_or(trajectory, "result", empty_dict()))?);
lines.push(ps("```")); lines.push(ps("")); lines.push(ps("## 程序计算的反事实比较")); lines.push(ps("")); lines.push(ps("```json")); lines.push(json_dumps(&get_or( trajectory,
"program_result", empty_dict(), ))?); lines.push(ps("```")); lines.push(ps("")); lines.push(ps("## 公开复盘与反事实解释")); lines.push(ps("")); lines.push(ps("```json"));
lines.push(json_dumps(&final_review)?); lines.push(ps("```")); lines.push(ps("")); lines.push(ps("## 完整性验收")); lines.push(ps("")); lines.push(ps(&format!(
"结构闭环：{}；完整买入、管理、退出生命周期：{}。", if structurally { "通过" } else { "未通过" }, if lifecycle { "是" } else { "否" } ))); lines.push(ps("")); lines.push(ps(
"领域质量：待人工审阅。结构检查不会自动判定投资判断正确或批准学习。", )); lines.push(ps("")); if let P::List(items) = get_or(&assessment, "gaps", empty_list()) { for gap in items { let mut l = ps("- ");
l.extend(py_str(&gap)); lines.push(l); } } let mut out: PStr = Vec::new(); for (idx, line) in lines.iter().enumerate() { if idx > 0 { out.push(0x0a); }
out.extend(line.iter().copied()); } let mut trimmed = py_rstrip(&out); trimmed.push(0x0a); Ok(P::Str(trimmed)) }
/// Port of `validate_decision` (`src/qagent/trajectory.py:80`).
///
/// `portfolio` defaults to `None` in the source.
#[rustfmt::skip]
fn finish(res: Result<P, PyErr>) -> Result<Value, String> { if take_deep() { return Err(recursion_err().into_string()); } match res { Ok(out) => { let v = to_value(&out); if take_deep() { Err(recursion_err().into_string()) } else { Ok(v) } } Err(e) => { if take_deep() { Err(recursion_err().into_string()) } else { Err(e.into_string()) } } } }
#[rustfmt::skip]
pub fn validate_decision(decision: Value, symbols: Value, evidence_ids: Value, metric_refs: Value, portfolio: Option<Value>) -> Result<Value, String> { let d = from_value(&decision); let s = from_value(&symbols); let e = from_value(&evidence_ids); let m = from_value(&metric_refs); let p = portfolio.map(|v| from_value(&v)).unwrap_or(P::Null); if take_deep() { return Err(recursion_err().into_string()); } finish(validate_decision_py(&d, &s, &e, &m, &p)) }
#[rustfmt::skip]
pub fn assess_episode(trajectory: Value, review: Option<Value>) -> Result<Value, String> { let t = from_value(&trajectory); let r = review.map(|v| from_value(&v)); if take_deep() { return Err(recursion_err().into_string()); } let r_ref = r.as_ref().filter(|v| !matches!(v, P::Null)); finish(assess_episode_py(&t, r_ref)) }
#[rustfmt::skip]
pub fn render_episode(trajectory: Value, review: Option<Value>) -> Result<Value, String> { let t = from_value(&trajectory); let r = review.map(|v| from_value(&v)); if take_deep() { return Err(recursion_err().into_string()); } let r_ref = r.as_ref().filter(|v| !matches!(v, P::Null)); finish(render_episode_py(&t, r_ref)) }
#[cfg(test)]
#[rustfmt::skip]
mod tests {
    use super::*;
    #[test]
fn float_repr_matches_python_shapes() { assert_eq!(python_float_repr(0.0), "0.0"); assert_eq!(python_float_repr(-0.0), "-0.0");
assert_eq!(python_float_repr(1e16), "1e+16"); assert_eq!(python_float_repr(0.0001), "0.0001"); assert_eq!(python_float_repr(0.00001), "1e-05");
assert_eq!(python_float_repr(0.2), "0.2"); assert_eq!(python_float_repr(20.0), "20.0"); assert_eq!(python_float_repr(2230330988537225.2), "2230330988537225.2");
assert_eq!(python_float_repr(-843610122181899.2), "-843610122181899.2"); }
    #[test]
fn when_parses_iso_forms() { let get = |s: &str| when(Some(&P::Str(ps(s)))); assert!(get("2024-09-23").is_some()); assert!(get("2024-09-23T08:00:00Z").is_some());
assert!(get("2024-09-23T08:00:00+08:00").is_some()); assert!(get("2024-09-23T08:00:00").is_none()); assert!(get("2024-W39-1").is_some());
assert!(get("2020-W53-5").is_some()); assert_eq!(get("2020-W53-5"), get("2021-01-01")); assert!(get("2024-09-23😀08:00:00Z").is_some());
assert!(get("2024-09-23T08:00:00:30Z").is_some()); assert!(get("2024-09-23T08:00:00+08:00:30.").is_none()); assert!(get("not-a-date").is_none()); }
    #[test]
fn unicode_digits_and_keys() { assert!(matches!(parse_py_float(&ps("٢٠")), Ok(v) if v == 20.0)); assert!(matches!(parse_py_float(&ps("١.٢")), Ok(v) if v == 1.2));
let json = json_dumps(&P::Dict(vec![( P::Str(ps("a")), P::Dict(vec![ (P::Int(1), P::Str(ps("c"))), (P::Float(2.5), P::Str(ps("b"))), (P::Null, P::Str(ps("d"))), ]), )]))
.unwrap(); assert_eq!( pstr_to_string(&json).unwrap(), "{\n  \"a\": {\n    \"1\": \"c\",\n    \"2.5\": \"b\",\n    \"null\": \"d\"\n  }\n}" ); }
    #[test]
fn validate_rejects_bad_shapes() { let err = validate_decision( serde_json::json!({}), serde_json::json!(["510300"]), serde_json::json!(["PBOC"]),
serde_json::json!(["metric:x"]), None, ) .unwrap_err(); assert_eq!(err, "ValueError: decision: unknown or missing fields"); } 
    #[test]
    fn deep_nesting_reports_recursion_error() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let mut v = serde_json::json!(1);
                for _ in 0..1300 { v = serde_json::json!([v]); }
                let trajectory = serde_json::json!({"steps":[{"as_of":"2024-09-23","tools":[{"call_id":"T","name":"n","status":"success","as_of":"2024-09-23","result":{"deep": v}}]}]});
                let err = assess_episode(trajectory, None).unwrap_err();
                assert!(err.starts_with("RecursionError: maximum recursion depth exceeded"), "{err}");
                let mut p = P::Null;
                for _ in 0..1000 { p = P::List(vec![p]); }
                let mut out = Vec::new();
                let err = json_write(&p, 0, &mut out).unwrap_err();
                assert_eq!(err.kind, "RecursionError");
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
