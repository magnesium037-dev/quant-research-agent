//! The Rust port of `src/qagent/trajectory.py`.
#![forbid(unsafe_code)]
#![expect(
    clippy::collapsible_if,
    reason = "control flow mirrors the Python source"
)]
#![expect(clippy::type_complexity, reason = "the table mirrors the source tuple")]
#![expect(
    clippy::possible_missing_else,
    reason = "compacted single-line blocks mirror the source"
)]
use serde_json::{Map, Number, Value};
#[rustfmt::skip]
const ACTIONS: [&str; 6] = ["buy", "increase", "reduce", "sell", "hold", "wait"];
#[rustfmt::skip]
const THESIS_STATES: [&str; 5] = ["new", "supported", "weakened", "invalidated", "unchanged"];
#[rustfmt::skip]
const ORIGINS: [&str; 3] = ["model_run", "historical_reconstruction", "synthetic_test"];
#[rustfmt::skip]
const DECISION_KEYS: [&str; 11] = [ "action", "symbol", "target_weight", "reasoning_summary", "hypothesis", "evidence_ids", "metric_refs", "alternatives",
"risk_plan", "management", "uncertainties", ];
#[rustfmt::skip]
const MARKERS: [&str; 25] = [ "$bytes", "$codepoints", "$complex", "$cycle", "$date", "$datetime", "$decimal", "$dict", "$float", "$fraction", "$int", "$num",
"$numpy", "$object", "$path", "$range", "$repr", "$set", "$time", "$timedelta", "$tuple", "$undefined", "$utf16", "$uuid", "$value", ];
#[derive(Clone, Debug)]
#[rustfmt::skip]
enum PyVal { Null, Bool(bool), Int(i64), Big(String), Float(f64), Str(String), List(Vec<PyVal>), Tuple(Vec<PyVal>), Set(Vec<PyVal>), Dict(Vec<(String, PyVal)>),
Other(&'static str), }
#[derive(Clone, Debug)]
#[rustfmt::skip]
struct PyErr { kind: &'static str, msg: String, }
#[rustfmt::skip]
impl PyErr { fn value(msg: impl Into<String>) -> Self { Self { kind: "ValueError", msg: msg.into(), } } fn type_(msg: impl Into<String>) -> Self { Self {
kind: "TypeError", msg: msg.into(), } } fn overflow(msg: impl Into<String>) -> Self { Self { kind: "OverflowError", msg: msg.into(), } }
fn into_string(self) -> String { format!("{}: {}", self.kind, self.msg) } fn caught(&self) -> bool { self.kind == "TypeError" || self.kind == "ValueError" } }
#[rustfmt::skip]
fn empty_dict() -> PyVal { PyVal::Dict(Vec::new()) }
#[rustfmt::skip]
fn empty_list() -> PyVal { PyVal::List(Vec::new()) }
#[rustfmt::skip]
fn num_marker(name: &str) -> Value { let mut m = Map::new(); m.insert("$num".to_string(), Value::String(name.to_string())); Value::Object(m) }
#[rustfmt::skip]
fn from_value(v: &Value) -> PyVal { match v { Value::Null => PyVal::Null, Value::Bool(b) => PyVal::Bool(*b), Value::Number(n) => { if n.is_f64() {
PyVal::Float(n.as_f64().unwrap_or(f64::NAN)) } else if let Some(i) = n.as_i64() { PyVal::Int(i) } else { PyVal::Big(n.to_string()) } }
Value::String(s) => PyVal::Str(s.clone()), Value::Array(items) => PyVal::List(items.iter().map(from_value).collect()), Value::Object(m) => { if m.len() == 1 {
let Some((k, inner)) = m.iter().next() else { return PyVal::Dict(dict_pairs(m)); }; match k.as_str() { "$num" => { if let Value::String(s) = inner {
match s.as_str() { "NaN" => return PyVal::Float(f64::NAN), "Infinity" => return PyVal::Float(f64::INFINITY),
"-Infinity" => return PyVal::Float(f64::NEG_INFINITY), "-0" => return PyVal::Float(-0.0), _ => {} } } } "$int" => { if let Value::String(s) = inner {
if let Ok(i) = s.parse::<i64>() { return PyVal::Int(i); } return PyVal::Big(s.clone()); } } "$float" => { if let Value::String(s) = inner {
if let Ok(f) = s.parse::<f64>() { return PyVal::Float(f); } } } "$object" => { if let Value::Object(inner_map) = inner {
return PyVal::Dict(dict_pairs(inner_map)); } } "$tuple" => { if let Value::Array(items) = inner { return PyVal::Tuple(items.iter().map(from_value).collect()); }
} "$set" => { if let Value::Array(items) = inner { return PyVal::Set(items.iter().map(from_value).collect()); } } "$utf16" => {
if let Value::Array(items) = inner { let units: Vec<u16> = items .iter() .filter_map(|x| x.as_u64().map(|u| u as u16)) .collect();
if let Ok(text) = String::from_utf16(&units) { return PyVal::Str(text); } return PyVal::Other("str"); } } "$path" => return PyVal::Other("Path"),
"$bytes" => return PyVal::Other("bytes"), _ => {} } } PyVal::Dict(dict_pairs(m)) } } }
#[rustfmt::skip]
fn dict_pairs(m: &Map<String, Value>) -> Vec<(String, PyVal)> { m.iter().map(|(k, v)| (k.clone(), from_value(v))).collect() }
#[rustfmt::skip]
fn marker_shaped(pairs: &[(String, PyVal)]) -> bool { match pairs.len() { 1 => MARKERS.contains(&pairs[0].0.as_str()), 2 => { let a = &pairs[0].0;
let b = &pairs[1].0; (a == "$object" && b == "attrs") || (a == "$repr" && b == "text") || (b == "$object" && a == "attrs") || (b == "$repr" && a == "text") }
_ => false, } }
#[rustfmt::skip]
fn to_object(pairs: &[(String, PyVal)]) -> Value { let mut m = Map::new(); for (k, v) in pairs { m.insert(k.clone(), to_value(v)); } Value::Object(m) }
#[rustfmt::skip]
fn to_value(v: &PyVal) -> Value { match v { PyVal::Null => Value::Null, PyVal::Bool(b) => Value::Bool(*b), PyVal::Int(i) => Value::Number(Number::from(*i)),
PyVal::Big(s) => { let mut m = Map::new(); m.insert("$int".to_string(), Value::String(s.clone())); Value::Object(m) } PyVal::Float(f) => { if f.is_nan() {
num_marker("NaN") } else if f.is_infinite() { num_marker(if *f > 0.0 { "Infinity" } else { "-Infinity" }) } else { Number::from_f64(*f) .map(Value::Number)
.unwrap_or(Value::Null) } } PyVal::Str(s) => Value::String(s.clone()), PyVal::List(items) => Value::Array(items.iter().map(to_value).collect()),
PyVal::Tuple(items) => { let mut m = Map::new(); m.insert( "$tuple".to_string(), Value::Array(items.iter().map(to_value).collect()), ); Value::Object(m) }
PyVal::Set(items) => { let mut m = Map::new(); m.insert( "$set".to_string(), Value::Array(items.iter().map(to_value).collect()), ); Value::Object(m) }
PyVal::Dict(pairs) => { if marker_shaped(pairs) { let mut outer = Map::new(); outer.insert("$object".to_string(), to_object(pairs)); Value::Object(outer)
} else { to_object(pairs) } } PyVal::Other(name) => Value::String(format!("<{name}>")), } }
#[rustfmt::skip]
fn type_name(v: &PyVal) -> &'static str { match v { PyVal::Null => "NoneType", PyVal::Bool(_) => "bool", PyVal::Int(_) | PyVal::Big(_) => "int",
PyVal::Float(_) => "float", PyVal::Str(_) => "str", PyVal::List(_) => "list", PyVal::Tuple(_) => "tuple", PyVal::Set(_) => "set", PyVal::Dict(_) => "dict",
PyVal::Other(n) => n, } }
#[rustfmt::skip]
fn truthy(v: &PyVal) -> bool { match v { PyVal::Null => false, PyVal::Bool(b) => *b, PyVal::Int(i) => *i != 0,
PyVal::Big(s) => s.bytes().any(|b| b != b'0' && b != b'-'), PyVal::Float(f) => *f != 0.0, PyVal::Str(s) => !s.is_empty(),
PyVal::List(x) | PyVal::Tuple(x) | PyVal::Set(x) => !x.is_empty(), PyVal::Dict(m) => !m.is_empty(), PyVal::Other(_) => true, } }
#[rustfmt::skip]
fn as_int_like(v: &PyVal) -> Option<i64> { match v { PyVal::Bool(b) => Some(i64::from(*b)), PyVal::Int(i) => Some(*i), _ => None, } }
#[rustfmt::skip]
fn py_eq(a: &PyVal, b: &PyVal) -> bool { match (a, b) { (PyVal::Null, PyVal::Null) => true, (PyVal::Str(x), PyVal::Str(y)) => x == y,
(PyVal::List(x), PyVal::List(y)) | (PyVal::Tuple(x), PyVal::Tuple(y)) => { x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| py_eq(p, q)) }
(PyVal::Set(x), PyVal::Set(y)) => { x.len() == y.len() && x.iter().all(|p| y.iter().any(|q| py_eq(p, q))) } (PyVal::Dict(x), PyVal::Dict(y)) => {
x.len() == y.len() && x.iter().all(|(k, v)| { y.iter() .find(|(kk, _)| kk == k) .is_some_and(|(_, w)| py_eq(v, w)) }) } _ => {
if let (Some(x), Some(y)) = (as_int_like(a), as_int_like(b)) { return x == y; } match (a, b) { (PyVal::Float(x), PyVal::Float(y)) => x == y,
(PyVal::Big(s), PyVal::Big(t)) => s == t, (PyVal::Big(s), PyVal::Int(i)) | (PyVal::Int(i), PyVal::Big(s)) => s .parse::<i128>() .map(|x| x == i128::from(*i))
.unwrap_or(false), (PyVal::Big(s), PyVal::Float(f)) | (PyVal::Float(f), PyVal::Big(s)) => { s.parse::<f64>().map(|x| x == *f).unwrap_or(false) }
(PyVal::Float(f), other) | (other, PyVal::Float(f)) => { let Some(i) = as_int_like(other) else { return false; }; py_float_eq_int(*f, i) } _ => false, } } } }
#[rustfmt::skip]
fn py_float_eq_int(f: f64, i: i64) -> bool { if !f.is_finite() || f.fract() != 0.0 { return false; }
if f < -9_223_372_036_854_775_808.0 || f >= 9_223_372_036_854_775_808.0 { return false; } (f as i64) == i }
#[rustfmt::skip]
fn unhashable(v: &PyVal) -> Option<PyErr> { match v { PyVal::List(_) => Some(PyErr::type_("unhashable type: 'list'")),
PyVal::Dict(_) => Some(PyErr::type_("unhashable type: 'dict'")), PyVal::Set(_) => Some(PyErr::type_("unhashable type: 'set'")), _ => None, } }
#[rustfmt::skip]
fn set_add(set: &mut Vec<PyVal>, item: &PyVal) -> Result<(), PyErr> { if let Some(e) = unhashable(item) { return Err(e); }
if !set.iter().any(|x| py_eq(x, item)) { set.push(item.clone()); } Ok(()) }
#[rustfmt::skip]
fn set_contains(set: &[PyVal], item: &PyVal) -> bool { set.iter().any(|x| py_eq(x, item)) }
#[rustfmt::skip]
fn set_of_iter(v: &PyVal) -> Result<Vec<PyVal>, PyErr> { let mut out = Vec::new(); match v { PyVal::List(items) | PyVal::Tuple(items) | PyVal::Set(items) => {
for item in items { set_add(&mut out, item)?; } } PyVal::Str(s) => { for c in s.chars() { set_add(&mut out, &PyVal::Str(c.to_string()))?; } }
PyVal::Dict(m) => { for (k, _) in m { set_add(&mut out, &PyVal::Str(k.clone()))?; } } _ => { return Err(PyErr::type_(format!( "'{}' object is not iterable",
type_name(v) ))); } } Ok(out) }
#[rustfmt::skip]
fn py_contains(container: &PyVal, item: &PyVal) -> Result<bool, PyErr> { match container { PyVal::List(items) | PyVal::Tuple(items) | PyVal::Set(items) => {
Ok(items.iter().any(|x| py_eq(x, item))) } PyVal::Dict(m) => { if let Some(e) = unhashable(item) { return Err(e); } if let PyVal::Str(s) = item {
Ok(m.iter().any(|(k, _)| k == s)) } else { Ok(false) } } PyVal::Str(hay) => match item { PyVal::Str(needle) => Ok(hay.contains(needle.as_str())),
_ => Err(PyErr::type_(format!( "'in <string>' requires string as left operand, not {}", type_name(item) ))), }, _ => Err(PyErr::type_(format!(
"argument of type '{}' is not iterable", type_name(container) ))), } }
#[rustfmt::skip]
fn tuple_has(strs: &[&str], v: &PyVal) -> bool { strs.iter().any(|s| py_eq(&PyVal::Str((*s).to_string()), v)) }
#[rustfmt::skip]
fn dict_get<'a>(m: &'a [(String, PyVal)], key: &str) -> Option<&'a PyVal> { m.iter().find(|(k, _)| k == key).map(|(_, v)| v) }
#[rustfmt::skip]
fn py_get<'a>(v: &'a PyVal, key: &str) -> Option<&'a PyVal> { match v { PyVal::Dict(m) => dict_get(m, key), _ => None, } }
#[rustfmt::skip]
fn get_owned(v: &PyVal, key: &str) -> Option<PyVal> { py_get(v, key).cloned() }
#[rustfmt::skip]
fn get_or(v: &PyVal, key: &str, default: PyVal) -> PyVal { py_get(v, key).cloned().unwrap_or(default) }
#[rustfmt::skip]
fn dict_set(m: &mut Vec<(String, PyVal)>, key: &str, val: PyVal) { if let Some(slot) = m.iter_mut().find(|(k, _)| k == key) { slot.1 = val; } else {
m.push((key.to_string(), val)); } }
#[rustfmt::skip]
fn dict_lookup_key(m: &[(String, PyVal)], key: &PyVal) -> Result<Option<PyVal>, PyErr> { if let Some(e) = unhashable(key) { return Err(e); }
if let PyVal::Str(s) = key { return Ok(dict_get(m, s).cloned()); } Ok(None) }
#[rustfmt::skip]
fn py_is_space(c: char) -> bool { matches!( c, '\t' | '\n' | '\u{0b}' | '\u{0c}' | '\r' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{1f}' | ' ' | '\u{85}' | '\u{a0}'
| '\u{1680}' | '\u{2000}' ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' ) }
#[rustfmt::skip]
fn py_strip(s: &str) -> String { s.trim_matches(py_is_space).to_string() }
#[rustfmt::skip]
fn py_rstrip(s: &str) -> &str { s.trim_end_matches(py_is_space) }
#[rustfmt::skip]
fn py_float(v: &PyVal) -> Result<f64, PyErr> { match v { PyVal::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }), PyVal::Int(i) => Ok(*i as f64),
PyVal::Big(s) => match s.parse::<f64>() { Ok(f) if f.is_finite() => Ok(f), _ => Err(PyErr::overflow("int too large to convert to float")), },
PyVal::Float(f) => Ok(*f), PyVal::Str(s) => parse_py_float(s), _ => Err(PyErr::type_(format!( "float() argument must be a string or a real number, not '{}'",
type_name(v) ))), } }
#[rustfmt::skip]
fn parse_py_float(raw: &str) -> Result<f64, PyErr> { let s = py_strip(raw); if s.is_empty() { return Err(PyErr::value(format!(
"could not convert string to float: {}", py_repr(&PyVal::Str(raw.to_string())) ))); } let lower = s.to_ascii_lowercase();
let (sign, body) = if let Some(rest) = lower.strip_prefix('-') { (-1.0, rest) } else if let Some(rest) = lower.strip_prefix('+') { (1.0, rest) } else {
(1.0, lower.as_str()) }; if body == "inf" || body == "infinity" { return Ok(sign * f64::INFINITY); } if body == "nan" { return Ok(f64::NAN); }
    // Underscores are allowed only between digits (and not next to '.', 'e', sign).
let bytes = body.as_bytes(); let mut cleaned = String::with_capacity(body.len()); for (i, c) in bytes.iter().enumerate() { if *c == b'_' {
let prev = i.checked_sub(1).and_then(|j| bytes.get(j)).copied(); let next = bytes.get(i + 1).copied(); let ok_prev = prev.is_some_and(|p| p.is_ascii_digit());
let ok_next = next.is_some_and(|n| n.is_ascii_digit()); if !(ok_prev && ok_next) { return Err(PyErr::value(format!( "could not convert string to float: {}",
py_repr(&PyVal::Str(raw.to_string())) ))); } } else { cleaned.push(*c as char); } }
    // Reject Rust-only spellings such as "infinity" handled above; require digits.
if !cleaned.bytes().any(|c| c.is_ascii_digit()) { return Err(PyErr::value(format!( "could not convert string to float: {}",
py_repr(&PyVal::Str(raw.to_string())) ))); } match cleaned.parse::<f64>() { Ok(f) => Ok(sign * f), Err(_) => Err(PyErr::value(format!(
"could not convert string to float: {}", py_repr(&PyVal::Str(raw.to_string())) ))), } }
#[rustfmt::skip]
fn float_str(f: f64) -> String { if f.is_nan() { "nan".to_string() } else if f.is_infinite() { if f > 0.0 { "inf".to_string() } else { "-inf".to_string() }
} else { python_float_repr(f) } }
#[rustfmt::skip]
fn python_float_repr(f: f64) -> String { if f == 0.0 { return if f.is_sign_negative() { "-0.0".to_string() } else { "0.0".to_string() }; }
let raw = format!("{:e}", f); let Some((mant, exp_s)) = raw.split_once('e') else { return raw; }; let Ok(exp) = exp_s.parse::<i32>() else { return raw; };
let (neg, mant) = match mant.strip_prefix('-') { Some(rest) => (true, rest), None => (false, mant), };
let digits: String = mant.chars().filter(|c| *c != '.').collect(); let point = exp + 1; let mut body; if point >= 17 || point <= -4 { let rest = &digits[1..];
body = digits[..1].to_string(); if !rest.is_empty() { body.push('.'); body.push_str(rest); } let abs = exp.unsigned_abs(); body.push('e');
body.push(if exp < 0 { '-' } else { '+' }); body.push_str(&format!("{:02}", abs)); } else if point <= 0 { body = String::from("0."); for _ in 0..(-point) {
body.push('0'); } body.push_str(&digits); } else if point as usize >= digits.len() { body = digits.clone(); for _ in 0..(point as usize - digits.len()) {
body.push('0'); } body.push_str(".0"); } else { body = digits[..point as usize].to_string(); body.push('.'); body.push_str(&digits[point as usize..]); }
if neg { body.insert(0, '-'); } body }
#[rustfmt::skip]
fn py_repr(v: &PyVal) -> String { match v { PyVal::Str(s) => { let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
let mut out = String::new(); out.push(quote); for c in s.chars() { match c { '\\' => out.push_str("\\\\"), '\n' => out.push_str("\\n"),
'\r' => out.push_str("\\r"), '\t' => out.push_str("\\t"), c if c == quote => { out.push('\\'); out.push(c); } c => out.push(c), } } out.push(quote); out }
PyVal::List(items) => format!( "[{}]", items.iter().map(py_repr).collect::<Vec<_>>().join(", ") ), PyVal::Tuple(items) => {
let inner = items.iter().map(py_repr).collect::<Vec<_>>().join(", "); if items.len() == 1 { format!("({inner},)") } else { format!("({inner})") } }
PyVal::Set(items) => format!( "{{{}}}", items.iter().map(py_repr).collect::<Vec<_>>().join(", ") ), PyVal::Dict(m) => format!( "{{{}}}", m.iter()
.map(|(k, v)| format!("{}: {}", py_repr(&PyVal::Str(k.clone())), py_repr(v))) .collect::<Vec<_>>() .join(", ") ), _ => py_str(v), } }
#[rustfmt::skip]
fn py_str(v: &PyVal) -> String { match v { PyVal::Null => "None".to_string(), PyVal::Bool(b) => { if *b { "True".to_string() } else { "False".to_string() } }
PyVal::Int(i) => i.to_string(), PyVal::Big(s) => s.clone(), PyVal::Float(f) => float_str(*f), PyVal::Str(s) => s.clone(),
PyVal::List(_) | PyVal::Tuple(_) | PyVal::Set(_) | PyVal::Dict(_) => py_repr(v), PyVal::Other(name) => format!("<{name}>"), } }
#[rustfmt::skip]
fn check_object(v: &PyVal, required: &[&str], optional: &[&str], label: &str) -> Result<(), PyErr> { let PyVal::Dict(m) = v else {
return Err(PyErr::value(format!("{label}: unknown or missing fields"))); }; for (k, _) in m {
if !required.contains(&k.as_str()) && !optional.contains(&k.as_str()) { return Err(PyErr::value(format!("{label}: unknown or missing fields"))); } }
for r in required { if dict_get(m, r).is_none() { return Err(PyErr::value(format!("{label}: unknown or missing fields"))); } } Ok(()) }
#[rustfmt::skip]
fn text(value: &PyVal, limit: usize, label: &str) -> Result<String, PyErr> { let PyVal::Str(s) = value else { return Err(PyErr::value(format!(
"{label}: expected nonempty text up to {limit} characters" ))); }; if py_strip(s).is_empty() || s.chars().count() > limit { return Err(PyErr::value(format!(
"{label}: expected nonempty text up to {limit} characters" ))); } Ok(py_strip(s)) }
#[rustfmt::skip]
fn texts( value: &PyVal, maximum: usize, label: &str, limit: usize, minimum: usize, ) -> Result<Vec<String>, PyErr> { let PyVal::List(items) = value else {
return Err(PyErr::value(format!("{label}: invalid list length"))); }; if items.len() < minimum || items.len() > maximum {
return Err(PyErr::value(format!("{label}: invalid list length"))); } let mut out = Vec::with_capacity(items.len()); for item in items {
out.push(text(item, limit, label)?); } Ok(out) }
#[rustfmt::skip]
fn refs(value: &PyVal, allowed: &PyVal, maximum: usize, label: &str) -> Result<Vec<String>, PyErr> { let got = texts(value, maximum, label, 160, 0)?;
if got.len() != set_of_iter(&PyVal::List( got.iter().map(|s| PyVal::Str(s.clone())).collect(), ))? .len() { return Err(PyErr::value(format!(
"{label}: duplicated or unobserved reference" ))); } let aset = set_of_iter(allowed)?; for r in &got { if !set_contains(&aset, &PyVal::Str(r.clone())) {
return Err(PyErr::value(format!( "{label}: duplicated or unobserved reference" ))); } } Ok(got) }
#[rustfmt::skip]
fn number(value: &PyVal, low: f64, high: f64, label: &str, range: &str) -> Result<f64, PyErr> { let n = match value { PyVal::Int(i) => *i as f64,
PyVal::Float(f) => *f, PyVal::Big(s) => match s.parse::<f64>() { Ok(f) if f.is_finite() => f,
_ => return Err(PyErr::overflow("int too large to convert to float")), }, _ => { return Err(PyErr::value(format!( "{label}: expected finite number in {range}"
))); } }; if !n.is_finite() || !(low <= n && n <= high) { return Err(PyErr::value(format!( "{label}: expected finite number in {range}" ))); } Ok(n) }
#[rustfmt::skip]
fn position(portfolio: &PyVal, symbol: &PyVal) -> Result<(Option<f64>, Option<f64>), PyErr> { let PyVal::Dict(pm) = portfolio else { return Ok((None, None)); };
let positions = dict_get(pm, "positions") .cloned() .unwrap_or_else(empty_dict); let row: PyVal = if let PyVal::List(items) = &positions { items .iter()
.find(|p| { matches!(p, PyVal::Dict(_)) && py_eq(py_get(p, "symbol").unwrap_or(&PyVal::Null), symbol) }) .cloned() .unwrap_or_else(empty_dict)
} else if let PyVal::Dict(pm) = &positions { dict_lookup_key(pm, symbol)?.unwrap_or(PyVal::Int(0)) } else { PyVal::Int(0) }; let quantity_val = match &row {
PyVal::Dict(m) => dict_get(m, "quantity").cloned().unwrap_or(PyVal::Int(0)), other => other.clone(), }; let quantity = match py_float(&quantity_val) {
Ok(q) => { if !q.is_finite() || q < 0.0 { return Ok((None, None)); } Some(q) } Err(e) if e.caught() => return Ok((None, None)), Err(e) => return Err(e), };
let weights = match dict_get(pm, "actual_weights") { Some(v) => v.clone(), None => dict_get(pm, "weights").cloned().unwrap_or_else(empty_dict), };
let first_weight = if let PyVal::Dict(wm) = &weights { dict_lookup_key(wm, symbol)? } else { None }; let weight_val = match first_weight {
Some(v) if !matches!(v, PyVal::Null) => v, _ => { if let PyVal::Dict(rm) = &row { match dict_get(rm, "weight") { Some(v) => v.clone(),
None => dict_get(rm, "actual_weight") .cloned() .unwrap_or(PyVal::Null), } } else { PyVal::Null } } }; let weight = match &weight_val { PyVal::Null => None,
other => match py_float(other) { Ok(w) => { if !w.is_finite() || w < 0.0 { None } else { Some(w) } } Err(e) if e.caught() => None, Err(e) => return Err(e), },
}; Ok((quantity, weight)) }
#[rustfmt::skip]
fn validate_decision_py( decision: &PyVal, symbols: &PyVal, evidence_ids: &PyVal, metric_refs: &PyVal, portfolio: &PyVal, ) -> Result<PyVal, PyErr> {
check_object(decision, &DECISION_KEYS, &[], "decision")?; let PyVal::Dict(mut result) = decision.clone() else {
return Err(PyErr::value("decision: unknown or missing fields")) }; let action = dict_get(&result, "action").cloned().unwrap_or(PyVal::Null);
let symbol = dict_get(&result, "symbol").cloned().unwrap_or(PyVal::Null); if !tuple_has(&ACTIONS, &action) || !py_contains(symbols, &symbol)? {
return Err(PyErr::value("decision: unknown action or symbol")); } let raw_weight = dict_get(&result, "target_weight") .cloned() .unwrap_or(PyVal::Null);
let weight: Option<f64> = if matches!(raw_weight, PyVal::Null) { if !tuple_has(&["hold", "wait"], &action) { return Err(PyErr::value(
"target_weight: required for an exposure change", )); } None } else { Some(number(&raw_weight, 0.0, 0.6, "target_weight", "0..0.6")?) };
if tuple_has(&["buy", "increase"], &action) && weight == Some(0.0) { return Err(PyErr::value( "target_weight: entry or increase must be positive", )); }
if py_eq(&action, &PyVal::Str("sell".to_string())) && weight != Some(0.0) { return Err(PyErr::value( "target_weight: sell requires a complete exit at zero", ));
} let (quantity, current_weight) = position(portfolio, &symbol)?; if let Some(q) = quantity {
if tuple_has(&["increase", "reduce", "sell", "hold"], &action) && q == 0.0 { return Err(PyErr::value("action: no position to manage")); }
if tuple_has(&["buy", "wait"], &action) && q > 0.0 { return Err(PyErr::value( "action: an existing position requires a management action", )); }
if let Some(cw) = current_weight { if py_eq(&action, &PyVal::Str("increase".to_string())) && weight.is_some_and(|w| w <= cw) { return Err(PyErr::value(
"target_weight: increase must exceed current weight", )); } if py_eq(&action, &PyVal::Str("reduce".to_string())) && weight.is_some_and(|w| w >= cw) {
return Err(PyErr::value( "target_weight: reduce must be below current weight", )); } if tuple_has(&["hold", "wait"], &action)
&& weight.is_some_and(|w| (w - cw).abs() > 1e-9) { return Err(PyErr::value( "target_weight: hold/wait cannot change exposure", )); } } } dict_set( &mut result,
"target_weight", match weight { None => PyVal::Null, Some(w) => PyVal::Float(w), }, ); let rs = dict_get(&result, "reasoning_summary") .cloned()
.unwrap_or(PyVal::Null); dict_set( &mut result, "reasoning_summary", PyVal::Str(text(&rs, 3000, "reasoning_summary")?), );
let hyp = dict_get(&result, "hypothesis") .cloned() .unwrap_or(PyVal::Null); dict_set( &mut result, "hypothesis", PyVal::Str(text(&hyp, 1000, "hypothesis")?),
); let ev = dict_get(&result, "evidence_ids") .cloned() .unwrap_or(PyVal::Null); let ev_refs = refs(&ev, evidence_ids, 10, "evidence_ids")?; dict_set(
&mut result, "evidence_ids", PyVal::List(ev_refs.into_iter().map(PyVal::Str).collect()), ); let mr = dict_get(&result, "metric_refs") .cloned()
.unwrap_or(PyVal::Null); let mr_refs = refs(&mr, metric_refs, 20, "metric_refs")?; dict_set( &mut result, "metric_refs",
PyVal::List(mr_refs.into_iter().map(PyVal::Str).collect()), ); let alts_raw = dict_get(&result, "alternatives") .cloned() .unwrap_or(PyVal::Null);
let PyVal::List(mut alts) = alts_raw else { return Err(PyErr::value( "alternatives: compare at least three distinct actions", )); };
if !(3..=ACTIONS.len()).contains(&alts.len()) { return Err(PyErr::value( "alternatives: compare at least three distinct actions", )); }
let mut seen: Vec<PyVal> = Vec::new(); for alt in alts.iter_mut() { check_object(alt, &["action", "reason"], &[], "alternative")?;
let alt_action = py_get(alt, "action").cloned().unwrap_or(PyVal::Null); if !tuple_has(&ACTIONS, &alt_action) || set_contains(&seen, &alt_action) {
return Err(PyErr::value("alternatives: invalid or duplicate action")); } seen.push(alt_action);
let alt_reason = py_get(alt, "reason").cloned().unwrap_or(PyVal::Null); let fixed = text(&alt_reason, 1000, "alternative.reason")?;
if let PyVal::Dict(m) = alt { dict_set(m, "reason", PyVal::Str(fixed)); } } dict_set(&mut result, "alternatives", PyVal::List(alts));
let risk_raw = dict_get(&result, "risk_plan") .cloned() .unwrap_or(PyVal::Null); check_object( &risk_raw,
&["invalidation", "exit_conditions", "review_triggers"], &["max_loss_pct"], "risk_plan", )?; let PyVal::Dict(mut risk) = risk_raw else {
return Err(PyErr::value("decision: unknown or missing fields")) }; let inv = dict_get(&risk, "invalidation") .cloned() .unwrap_or(PyVal::Null); dict_set(
&mut risk, "invalidation", PyVal::Str(text(&inv, 1000, "risk_plan.invalidation")?), ); for key in ["exit_conditions", "review_triggers"] {
let val = dict_get(&risk, key).cloned().unwrap_or(PyVal::Null); let list_val = if matches!(val, PyVal::Str(_)) { PyVal::List(vec![val]) } else { val };
let label = format!("risk_plan.{key}"); let got = texts(&list_val, 10, &label, 1000, 1)?; dict_set( &mut risk, key,
PyVal::List(got.into_iter().map(PyVal::Str).collect()), ); } if dict_get(&risk, "max_loss_pct").is_some() { let v = dict_get(&risk, "max_loss_pct") .cloned()
.unwrap_or(PyVal::Null); let n = number(&v, 0.0, 100.0, "risk_plan.max_loss_pct", "0..100")?; dict_set(&mut risk, "max_loss_pct", PyVal::Float(n)); }
dict_set(&mut result, "risk_plan", PyVal::Dict(risk)); let mgmt_raw = dict_get(&result, "management") .cloned() .unwrap_or(PyVal::Null); check_object(
&mgmt_raw, &["what_changed", "prior_thesis_status", "why_action_now"], &[], "management", )?; let PyVal::Dict(mut mgmt) = mgmt_raw else {
return Err(PyErr::value("decision: unknown or missing fields")) }; let pts = dict_get(&mgmt, "prior_thesis_status") .cloned() .unwrap_or(PyVal::Null);
if !tuple_has(&THESIS_STATES, &pts) { return Err(PyErr::value( "management.prior_thesis_status: invalid status", )); }
for key in ["what_changed", "why_action_now"] { let v = dict_get(&mgmt, key).cloned().unwrap_or(PyVal::Null); let label = format!("management.{key}");
dict_set(&mut mgmt, key, PyVal::Str(text(&v, 1500, &label)?)); } dict_set(&mut result, "management", PyVal::Dict(mgmt));
let unc = dict_get(&result, "uncertainties") .cloned() .unwrap_or(PyVal::Null); let got = texts(&unc, 10, "uncertainties", 1000, 0)?; dict_set( &mut result,
"uncertainties", PyVal::List(got.into_iter().map(PyVal::Str).collect()), ); Ok(PyVal::Dict(result)) }
#[rustfmt::skip]
fn opportunity_present(value: Option<&PyVal>) -> bool { let Some(PyVal::Dict(m)) = value else { return false; };
let event = ["event", "trigger", "observation"].iter().any(|k| { dict_get(m, k).is_some_and(|v| matches!(v, PyVal::Str(s) if !py_strip(s).is_empty())) });
let thesis = ["hypothesis", "thesis"].iter().any(|k| { dict_get(m, k).is_some_and(|v| matches!(v, PyVal::Str(s) if !py_strip(s).is_empty())) }); event && thesis
}
#[rustfmt::skip]
fn entries(value: Option<&PyVal>) -> Vec<PyVal> { match value { Some(PyVal::Dict(m)) => m .iter() .map(|(k, item)| { if let PyVal::Dict(im) = item {
let mut out: Vec<(String, PyVal)> = vec![("id".to_string(), PyVal::Str(k.clone()))]; for (ik, iv) in im {
if let Some(slot) = out.iter_mut().find(|(kk, _)| kk == ik) { slot.1 = iv.clone(); } else { out.push((ik.clone(), iv.clone())); } } PyVal::Dict(out) } else {
PyVal::Dict(vec![ ("id".to_string(), PyVal::Str(k.clone())), ("value".to_string(), item.clone()), ]) } }) .collect(), Some(PyVal::List(items)) => items .iter()
.filter(|x| matches!(x, PyVal::Dict(_))) .cloned() .collect(), _ => Vec::new(), } }
#[rustfmt::skip]
fn identifier(row: &PyVal, names: &[&str]) -> Option<String> { let PyVal::Dict(m) = row else { return None; }; for name in names {
if let Some(PyVal::Str(s)) = dict_get(m, name) { return Some(s.clone()); } } None }
#[rustfmt::skip]
fn contains(value: &PyVal, reference: &str, depth: usize) -> bool { if depth > 15 { return false; } match value { PyVal::Dict(m) => {
if m.iter().any(|(k, _)| k == reference) { return true; } m.iter().any(|(_, v)| contains(v, reference, depth + 1)) }
PyVal::List(items) | PyVal::Tuple(items) => { items.iter().any(|v| contains(v, reference, depth + 1)) } PyVal::Str(s) => s == reference, _ => false, } }
#[rustfmt::skip]
fn metric_values(value: &PyVal, reference: &str, depth: usize) -> Vec<PyVal> { if depth > 15 { return Vec::new(); } let mut found = Vec::new();
if let PyVal::Dict(m) = value { if let Some(v) = dict_get(m, reference) { match v { PyVal::Dict(inner) => {
found.push(dict_get(inner, "value").cloned().unwrap_or(PyVal::Null)) } other => found.push(other.clone()), } }
if identifier(value, &["metric_ref", "ref", "id"]).as_deref() == Some(reference) && dict_get(m, "value").is_some() {
found.push(dict_get(m, "value").cloned().unwrap_or(PyVal::Null)); } if let Some(PyVal::List(mr)) = dict_get(m, "metric_refs") { if mr .iter()
.any(|r| matches!(r, PyVal::Str(s) if s == reference)) { if let Some(PyVal::Dict(metrics)) = dict_get(m, "metrics") { let suffix = reference .rsplit_once(':')
.map(|(_, b)| b) .unwrap_or(reference); let metric = match dict_get(metrics, reference) { Some(v) => Some(v), None => dict_get(metrics, suffix), };
if let Some(metric) = metric { if !matches!(metric, PyVal::Null) { match metric { PyVal::Dict(inner) => found
.push(dict_get(inner, "value").cloned().unwrap_or(PyVal::Null)), other => found.push(other.clone()), } } } } } } for (_, v) in m {
found.extend(metric_values(v, reference, depth + 1)); } } else if let PyVal::List(items) = value { for item in items {
found.extend(metric_values(item, reference, depth + 1)); } } found }
#[rustfmt::skip]
fn successful(tool: &PyVal) -> bool { let PyVal::Dict(m) = tool else { return false; }; let status = dict_get(m, "status").unwrap_or(&PyVal::Null);
let name_ok = matches!(dict_get(m, "name"), Some(PyVal::Str(_))); let call_ok = dict_get(m, "call_id").is_some_and(truthy);
tuple_has(&["success", "ok", "completed"], status) && name_ok && call_ok && dict_get(m, "result").is_some() }
#[rustfmt::skip]
fn review_present(review: &PyVal) -> (bool, bool) { let PyVal::Dict(m) = review else { return (false, false); }; if m.is_empty() { return (false, false); }
let counterfactuals = ["counterfactuals", "counterfactual", "benchmarks"] .iter() .find_map(|k| dict_get(m, k)) .map(truthy) .unwrap_or(false);
let explanation = [ "summary", "thesis_outcome", "decision_errors", "analysis", "lessons", "outcome", ] .iter() .any(|k| dict_get(m, k).is_some_and(truthy));
(explanation, counterfactuals) }
#[rustfmt::skip]
fn effective_review(trajectory: &PyVal, review: Option<&PyVal>) -> PyVal { match review { Some(v) if !matches!(v, PyVal::Null) => v.clone(),
_ => py_get(trajectory, "review").cloned().unwrap_or(PyVal::Null), } }
#[rustfmt::skip]
fn push_gap(gaps: &mut Vec<String>, text: String) { if !gaps.iter().any(|g| g == &text) { gaps.push(text); } }
#[rustfmt::skip]
fn int_val(v: i64) -> PyVal { PyVal::Int(v) }
#[rustfmt::skip]
fn check(val: bool) -> PyVal { PyVal::Bool(val) }
#[rustfmt::skip]
fn assess_episode_py(trajectory: &PyVal, review: Option<&PyVal>) -> Result<PyVal, PyErr> { let PyVal::Dict(tm) = trajectory else {
return Err(PyErr::value("trajectory: expected object")); }; let steps_val = match dict_get(tm, "steps") { Some(v) => v.clone(),
None => dict_get(tm, "items").cloned().unwrap_or_else(empty_list), }; let PyVal::List(steps) = steps_val else { return Err(PyErr::value(
"trajectory.steps: expected at most 2000 steps", )); }; if steps.len() > 2000 { return Err(PyErr::value( "trajectory.steps: expected at most 2000 steps", )); }
let origin = dict_get(tm, "sample_origin") .cloned() .unwrap_or_else(|| PyVal::Str("unknown".to_string()));
let final_review = effective_review(trajectory, review); let program_result = dict_get(tm, "program_result") .cloned() .unwrap_or_else(empty_dict);
let opportunity_recorded = opportunity_present(dict_get(tm, "opportunity")); let not_empty_steps = !steps.is_empty(); let mut decisions_valid = not_empty_steps;
let mut tool_traceable = not_empty_steps; let mut source_traceable = not_empty_steps; let mut metrics_traceable = not_empty_steps;
let mut time_isolated = not_empty_steps; let mut generation_recorded = not_empty_steps; let mut entry_filled = false; let mut position_managed = false;
let mut final_position_flat = false; let outcome_recorded = dict_get(tm, "result").is_some_and(truthy); let mut counterfactual_recorded;
let mut gaps: Vec<String> = Vec::new(); let mut prior_as_of: Option<i64> = None; let mut entry_time: Option<i64> = None; let mut exited = false;
let mut all_declined = not_empty_steps; let mut final_portfolio: Option<PyVal> = None; let mut symbols: Vec<PyVal> =
set_of_iter(dict_get(tm, "symbols").unwrap_or(&PyVal::List(Vec::new())))?; for row in &steps { if let PyVal::Dict(rm) = row {
if let Some(PyVal::Dict(dm)) = dict_get(rm, "decision") { set_add(&mut symbols, dict_get(dm, "symbol").unwrap_or(&PyVal::Null))?; } } }
symbols.retain(|s| !matches!(s, PyVal::Null)); for (idx, row) in steps.iter().enumerate() { let number = idx + 1; let PyVal::Dict(rm) = row else {
decisions_valid = false; push_gap(&mut gaps, format!("步骤 {number} 不是结构化记录。")); continue; }; let label_val = dict_get(rm, "step_id") .cloned()
.unwrap_or_else(|| int_val(number as i64)); let label = py_str(&label_val); let raw_decision = dict_get(rm, "decision").cloned().unwrap_or_else(empty_dict);
let as_of = when(dict_get(rm, "as_of")); if as_of.is_none() || prior_as_of.is_some_and(|p| as_of.is_some_and(|a| a <= p)) { time_isolated = false; push_gap(
&mut gaps, format!("步骤 {label} 的决策时钟缺失或未严格递增。"), ); } if as_of.is_some() { prior_as_of = as_of; } let evidence = entries(dict_get(rm, "evidence"));
let metrics = entries(dict_get(rm, "metrics")); let mut eids: Vec<PyVal> = Vec::new(); for item in &evidence {
if let Some(s) = identifier(item, &["evidence_id", "source_id", "id"]) { set_add(&mut eids, &PyVal::Str(s))?; } } let mut mids: Vec<PyVal> = Vec::new();
for item in &metrics { if let Some(s) = identifier(item, &["metric_ref", "ref", "id"]) { set_add(&mut mids, &PyVal::Str(s))?; } }
let portfolio_before = dict_get(rm, "portfolio_before") .cloned() .unwrap_or(PyVal::Null); let decision = match validate_decision_py( &raw_decision,
&PyVal::Set(symbols.clone()), &PyVal::Set(eids), &PyVal::Set(mids), &portfolio_before, ) { Ok(d) => d, Err(e) if e.caught() => { decisions_valid = false;
push_gap( &mut gaps, format!("步骤 {label} 的公开决策契约不完整：{}", e.msg), ); empty_dict() } Err(e) => return Err(e), };
let action = py_get(&decision, "action").cloned().unwrap_or(PyVal::Null); all_declined = all_declined && py_eq(&action, &PyVal::Str("wait".to_string()));
let tools_val = dict_get(rm, "tools").cloned().unwrap_or_else(empty_list); let successful_tools: Vec<PyVal> = match &tools_val {
PyVal::List(items) => items.iter().filter(|t| successful(t)).cloned().collect(), _ => Vec::new(), }; if successful_tools.is_empty() { tool_traceable = false;
push_gap( &mut gaps, format!("步骤 {label} 缺少实际成功工具调用账本。"), ); } for tool in &successful_tools { let tool_time = when(py_get(tool, "as_of"));
if tool_time.is_none() || as_of.is_none() || tool_time.is_some_and(|t| as_of.is_some_and(|a| t > a)) { time_isolated = false;
let name = py_get(tool, "name").map(py_str).unwrap_or_default(); push_gap( &mut gaps, format!("步骤 {label} 的工具 {name} 缺少模拟时钟或含决策时点之后的信息。"), ); } }
let ref_sets: [(&str, &[PyVal], &[&str], bool, &str); 2] = [ ( "evidence_ids", &evidence, &["evidence_id", "source_id", "id"], true, "source_traceable", ), (
"metric_refs", &metrics, &["metric_ref", "ref", "id"], false, "metrics_traceable", ), ]; for (key, entries, names, is_evidence, _flag) in ref_sets {
let refs_val = py_get(&decision, key).cloned().unwrap_or_else(empty_list); if !truthy(&refs_val) { if is_evidence { source_traceable = false; } else {
metrics_traceable = false; } let what = if key == "evidence_ids" { "调查证据" } else { "行情指标" }; push_gap(&mut gaps, format!("步骤 {label} 未引用{what}。")); }
if let PyVal::List(ref_items) = &refs_val { for reference in ref_items { let ref_str = py_str(reference); let item = entries.iter().find(|e| {
identifier(e, names).is_some_and(|s| py_eq(&PyVal::Str(s), reference)) }); let item = match item { Some(e) => e, None => { if is_evidence {
source_traceable = false; } else { metrics_traceable = false; } push_gap( &mut gaps, format!("步骤 {label} 的 {ref_str} 无法对应本轮实际工具结果。"), ); continue; } };
let found_any = successful_tools.iter().any(|tool| { py_get(tool, "result").is_some_and(|r| contains(r, &ref_str, 0)) }); if !found_any { if is_evidence {
source_traceable = false; } else { metrics_traceable = false; } push_gap( &mut gaps, format!("步骤 {label} 的 {ref_str} 无法对应本轮实际工具结果。"), ); continue; }
if !is_evidence { let value = py_get(item, "value"); let bound = value.is_some_and(|v| { successful_tools.iter().any(|tool| {
py_get(tool, "result").is_some_and(|r| { metric_values(r, &ref_str, 0).iter().any(|mv| py_eq(v, mv)) }) }) }); if !bound { metrics_traceable = false; push_gap(
&mut gaps, format!( "步骤 {label} 的 {ref_str} 数值与工具原返回未绑定或不一致。" ), ); } } let stamp_val = if let Some(v) = py_get(item, "available_at") { Some(v.clone())
} else if let Some(v) = py_get(item, "as_of") { Some(v.clone()) } else { py_get(item, "published_at").cloned() }; let stamp = when(stamp_val.as_ref());
if stamp.is_none() || as_of.is_none() || stamp.is_some_and(|s| as_of.is_some_and(|a| s > a)) { time_isolated = false; push_gap( &mut gaps,
format!("步骤 {label} 的 {ref_str} 缺少可得时间或在决策之后才可得。"), ); } } } } let generation = match dict_get(rm, "generation") { Some(v) => v.clone(),
None => dict_get(tm, "generation") .cloned() .unwrap_or_else(empty_dict), }; let gen_ok = match &generation { PyVal::Dict(gm) => {
dict_get(gm, "run_id").is_some_and(truthy) && dict_get(gm, "model").is_some_and(truthy) } _ => false, }; if !gen_ok { generation_recorded = false; }
let symbol = py_get(&decision, "symbol").cloned().unwrap_or(PyVal::Null); let before = dict_get(rm, "portfolio_before") .cloned() .unwrap_or(PyVal::Null);
let before_quantity = position(&before, &symbol)?.0; if let (Some(et), Some(ao)) = (entry_time, as_of) { if ao >= et
&& before_quantity.is_some_and(|q| q != 0.0) && tuple_has(&["hold", "increase", "reduce"], &action) { position_managed = true; } }
let fills_val = dict_get(rm, "fills").cloned().unwrap_or_else(empty_list); let fills: &[PyVal] = match &fills_val { PyVal::List(items) => items, _ => &[], };
for fill in fills { let PyVal::Dict(fm) = fill else { continue; }; if !py_eq(dict_get(fm, "symbol").unwrap_or(&PyVal::Null), &symbol) { continue; }
let q_raw = dict_get(fm, "quantity").cloned().unwrap_or(PyVal::Int(0)); let p_raw = dict_get(fm, "price").cloned().unwrap_or(PyVal::Int(0));
let valid = match (py_float(&q_raw), py_float(&p_raw)) { (Ok(q), Ok(pr)) => q > 0.0 && q.is_finite() && pr > 0.0 && pr.is_finite(), _ => false, }; if !valid {
continue; } let execution_val = match dict_get(fm, "execution_date") { Some(v) => v.clone(), None => dict_get(rm, "execution_date") .cloned()
.unwrap_or(PyVal::Null), }; let execution = when(Some(&execution_val)); if execution.is_none() || as_of.is_none()
|| execution.is_some_and(|e| as_of.is_some_and(|a| e <= a)) { time_isolated = false; push_gap( &mut gaps, format!("步骤 {label} 的成交缺少晚于决策的执行时间。"), ); }
let side = dict_get(fm, "side").unwrap_or(&PyVal::Null); if py_eq(side, &PyVal::Str("buy".to_string())) { entry_filled = true; if entry_time.is_none() {
entry_time = execution; } } if py_eq(side, &PyVal::Str("sell".to_string())) && entry_filled { exited = true; } }
if let Some(v) = dict_get(rm, "portfolio_after") { final_portfolio = Some(v.clone()); } } if let Some(fp) = &final_portfolio {
if matches!(fp, PyVal::Dict(_)) && !symbols.is_empty() { let positions = py_get(fp, "positions").cloned().unwrap_or_else(empty_dict);
let mut portfolio_symbols: Vec<PyVal> = Vec::new(); match &positions { PyVal::Dict(pm) => { for (k, _) in pm {
set_add(&mut portfolio_symbols, &PyVal::Str(k.clone()))?; } } PyVal::List(items) => { for row in items { if let PyVal::Dict(rm) = row { set_add(
&mut portfolio_symbols, dict_get(rm, "symbol").unwrap_or(&PyVal::Null), )?; } } } _ => {} } let mut union = symbols.clone(); for s in &portfolio_symbols {
set_add(&mut union, s)?; } let mut flat = true; for symbol in &union { let q = position(fp, symbol)?.0; if !matches!(q, Some(v) if v == 0.0) { flat = false;
break; } } final_position_flat = flat; } } let exit_filled = exited && final_position_flat; let (rr, cr) = review_present(&final_review);
let review_recorded = rr; counterfactual_recorded = cr; if let PyVal::Dict(prm) = &program_result { if dict_get(prm, "counterfactuals").is_some_and(truthy) {
counterfactual_recorded = true; } } let lifecycle = entry_filled && position_managed && exit_filled && final_position_flat; let kind = if lifecycle {
"closed_trade_episode" } else if all_declined && !entry_filled { "declined_opportunity" } else if entry_filled { "open_trade_episode" } else {
"incomplete_episode" }; let origin_in_origins = tuple_has(&ORIGINS, &origin); let origin_model_run = py_eq(&origin, &PyVal::Str("model_run".to_string()));
let base = opportunity_recorded && decisions_valid && tool_traceable && source_traceable && metrics_traceable && time_isolated && outcome_recorded
&& review_recorded && counterfactual_recorded; let complete = origin_in_origins && base && (lifecycle || kind == "declined_opportunity");
let labels: [(&str, bool, &str); 7] = [ ( "opportunity_recorded", opportunity_recorded, "缺少机会发现记录。", ), ("entry_filled", entry_filled, "没有实际模拟买入成交。"), (
"position_managed", position_managed, "没有入场后下一时点的持仓观察或增减仓管理。", ), ("exit_filled", exit_filled, "没有完成清仓退出。"),
("outcome_recorded", outcome_recorded, "缺少程序记录的结果。"), ( "review_recorded", review_recorded, "缺少对决策与假设的事后复盘。", ), ( "counterfactual_recorded",
counterfactual_recorded, "缺少显式反事实比较。", ), ]; for (key, value, label) in labels { let excused = kind == "declined_opportunity"
&& matches!(key, "entry_filled" | "position_managed" | "exit_filled"); if !value && !excused { push_gap(&mut gaps, label.to_string()); } }
if !origin_in_origins { push_gap( &mut gaps, "样本来源类型未登记，不能归为真实模型运行或历史重建。".to_string(), ); } if origin_model_run && !generation_recorded {
push_gap(&mut gaps, "缺少实际模型运行 ID 或模型标识。".to_string()); } let checks = PyVal::Dict(vec![ ( "opportunity_recorded".to_string(), check(opportunity_recorded), ),
("decisions_valid".to_string(), check(decisions_valid)), ("tool_traceable".to_string(), check(tool_traceable)),
("source_traceable".to_string(), check(source_traceable)), ("metrics_traceable".to_string(), check(metrics_traceable)),
("time_isolated".to_string(), check(time_isolated)), ( "generation_recorded".to_string(), check(generation_recorded), ),
("entry_filled".to_string(), check(entry_filled)), ("position_managed".to_string(), check(position_managed)), ("exit_filled".to_string(), check(exit_filled)), (
"final_position_flat".to_string(), check(final_position_flat), ), ("outcome_recorded".to_string(), check(outcome_recorded)),
("review_recorded".to_string(), check(review_recorded)), ( "counterfactual_recorded".to_string(), check(counterfactual_recorded), ), ]);
let countable = complete && lifecycle && origin_model_run && generation_recorded; Ok(PyVal::Dict(vec![
("episode_id".to_string(), dict_get(tm, "episode_id").cloned().unwrap_or(PyVal::Null)), ("sample_origin".to_string(), origin),
("sample_kind".to_string(), PyVal::Str(kind.to_string())), ("research_chain_complete".to_string(), check(complete)),
("structurally_complete".to_string(), check(complete)), ("lifecycle_complete".to_string(), check(lifecycle)),
("countable_model_episode".to_string(), check(countable)), ("checks".to_string(), checks),
("gaps".to_string(), PyVal::List(gaps.into_iter().map(PyVal::Str).collect())), ( "domain_quality_review".to_string(), PyVal::Dict(vec![
("status".to_string(), PyVal::Str("pending_human".to_string())), ( "scope".to_string(), PyVal::Str( "证据解释、假设合理性、交易取舍与反事实质量须人工审阅；收益不作为正确性或能力证明。" .to_string(), ),
), ]), ), ])) }
// ---- ISO 8601 parsing for `_when` (Python 3.12 `datetime.fromisoformat`) ----
#[derive(Clone, Copy)]
#[rustfmt::skip]
struct Iso { year: i64, month: i64, day: i64, local_us: i64, offset_us: Option<i64>, }
#[rustfmt::skip]
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 { let y = if m <= 2 { y - 1 } else { y }; let era = if y >= 0 { y } else { y - 399 } / 400;
let yoe = y - era * 400; let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1; let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
era * 146097 + doe - 719468 }
#[rustfmt::skip]
fn iso_weekday(days: i64) -> i64 { (days + 3).rem_euclid(7) + 1 }
#[rustfmt::skip]
fn leap(y: i64) -> bool { (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 }
#[rustfmt::skip]
fn days_in_month(y: i64, m: i64) -> i64 { match m { 1 | 3 | 5 | 7 | 8 | 10 | 12 => 31, 4 | 6 | 9 | 11 => 30, 2 => { if leap(y) { 29 } else { 28 } } _ => 0, } }
#[rustfmt::skip]
fn monday_of_week1(year: i64) -> i64 { let jan4 = days_from_civil(year, 1, 4); jan4 - (iso_weekday(jan4) - 1) }
#[rustfmt::skip]
fn take2(b: &[u8], i: &mut usize) -> Option<i64> { if *i + 2 > b.len() || !b[*i].is_ascii_digit() || !b[*i + 1].is_ascii_digit() { return None; }
let v = i64::from(b[*i] - b'0') * 10 + i64::from(b[*i + 1] - b'0'); *i += 2; Some(v) }
/// First six fractional digits, as Python's fromisoformat truncates them (microseconds).
#[rustfmt::skip]
fn take_fraction(b: &[u8], i: &mut usize) -> i64 { if *i >= b.len() || (b[*i] != b'.' && b[*i] != b',') { return 0; } *i += 1; let mut digits = [0u8; 6];
let mut n = 0; while *i < b.len() && b[*i].is_ascii_digit() { if n < 6 { digits[n] = b[*i] - b'0'; } n += 1; *i += 1; }
digits.iter().fold(0i64, |acc, d| acc * 10 + i64::from(*d)) }
#[rustfmt::skip]
fn parse_offset(b: &[u8], i: &mut usize) -> Option<i64> { let sign = if b[*i] == b'-' { -1i64 } else { 1i64 }; *i += 1;
let mut total = take2(b, &mut *i)? * 3600; let mut frac = 0i64; if *i < b.len() && b[*i] == b':' { *i += 1; total += take2(b, &mut *i)? * 60;
if *i < b.len() && b[*i] == b':' { *i += 1; total += take2(b, &mut *i)?; if *i < b.len() && (b[*i] == b'.' || b[*i] == b',') { frac = take_fraction(b, &mut *i);
} } else if *i < b.len() && (b[*i] == b'.' || b[*i] == b',') { frac = take_fraction(b, &mut *i); }
} else if *i + 2 <= b.len() && b[*i].is_ascii_digit() && b[*i + 1].is_ascii_digit() { total += take2(b, &mut *i)? * 60;
if *i + 2 <= b.len() && b[*i].is_ascii_digit() && b[*i + 1].is_ascii_digit() { total += take2(b, &mut *i)?;
if *i < b.len() && (b[*i] == b'.' || b[*i] == b',') { frac = take_fraction(b, &mut *i); } } else if *i < b.len() && (b[*i] == b'.' || b[*i] == b',') {
frac = take_fraction(b, &mut *i); } } else if *i < b.len() && (b[*i] == b'.' || b[*i] == b',') { frac = take_fraction(b, &mut *i); }
let off = sign * (total * 1_000_000 + frac); if off <= -86_400_000_000 || off >= 86_400_000_000 { return None; } Some(off) }
#[rustfmt::skip]
fn parse_iso(s: &str) -> Option<Iso> { if !s.is_ascii() { return None; } let b = s.as_bytes(); if b.len() < 4 { return None; } let mut year = 0i64;
for &d in &b[..4] { if !d.is_ascii_digit() { return None; } year = year * 10 + i64::from(d - b'0'); } if year == 0 { return None; } let mut i = 4usize;
let extended = i < b.len() && b[i] == b'-'; if extended { i += 1; } let (month, day); if i < b.len() && b[i] == b'W' { i += 1; let week = take2(b, &mut i)?;
let mut weekday = 1i64; if extended { if i < b.len() && b[i] == b'-' { i += 1; if i >= b.len() || !b[i].is_ascii_digit() { return None; }
weekday = i64::from(b[i] - b'0'); i += 1; } } else if i < b.len() && b[i].is_ascii_digit() { weekday = i64::from(b[i] - b'0'); i += 1; }
let monday1 = monday_of_week1(year); let dec28 = days_from_civil(year, 12, 28); let weeks = (dec28 - monday1) / 7 + 1;
if !(1..=7).contains(&weekday) || week < 1 || week > weeks { return None; } let target = monday1 + (week - 1) * 7 + (weekday - 1);
if target < monday1 || target >= monday1 + 7 * weeks || iso_weekday(target) != weekday { return None; } let mut rem = target - days_from_civil(year, 1, 1);
let mut m = 1i64; let mut d = 0i64; while m <= 12 { let dm = days_in_month(year, m); if rem < dm { d = rem + 1; break; } rem -= dm; m += 1; } if m > 12 {
return None; } month = m; day = d; } else { let m = take2(b, &mut i)?; if extended { if i >= b.len() || b[i] != b'-' { return None; } i += 1; }
let d = take2(b, &mut i)?; if !(1..=12).contains(&m) || d < 1 || d > days_in_month(year, m) { return None; } month = m; day = d; }
let days = days_from_civil(year, month, day); if i == b.len() { return Some(Iso { year, month, day, local_us: days * 86_400_000_000, offset_us: None, }); }
let sep = s[i..].chars().next()?; i += sep.len_utf8(); let hour = take2(b, &mut i)?; let mut minute = 0i64; let mut second = 0i64; let mut usec = 0i64;
if i < b.len() && b[i] == b':' { i += 1; minute = take2(b, &mut i)?; if i < b.len() && b[i] == b':' { i += 1; second = take2(b, &mut i)?;
if i < b.len() && (b[i] == b'.' || b[i] == b',') { usec = take_fraction(b, &mut i); } } else if i < b.len() && (b[i] == b'.' || b[i] == b',') {
usec = take_fraction(b, &mut i); } } else if i + 2 <= b.len() && b[i].is_ascii_digit() && b[i + 1].is_ascii_digit() { minute = take2(b, &mut i)?;
if i + 2 <= b.len() && b[i].is_ascii_digit() && b[i + 1].is_ascii_digit() { second = take2(b, &mut i)?; if i < b.len() && (b[i] == b'.' || b[i] == b',') {
usec = take_fraction(b, &mut i); } } else if i < b.len() && (b[i] == b'.' || b[i] == b',') { usec = take_fraction(b, &mut i); }
} else if i < b.len() && (b[i] == b'.' || b[i] == b',') { usec = take_fraction(b, &mut i); } if hour > 23 || minute > 59 || second > 59 { return None; }
let mut offset_us = None; if i < b.len() { if b[i] == b'Z' { i += 1; offset_us = Some(0); } else if b[i] == b'+' || b[i] == b'-' {
offset_us = Some(parse_offset(b, &mut i)?); } else { return None; } if i != b.len() { return None; } }
let local_us = days * 86_400_000_000 + (hour * 3600 + minute * 60 + second) * 1_000_000 + usec; Some(Iso { year, month, day, local_us, offset_us, }) }
#[rustfmt::skip]
fn when(value: Option<&PyVal>) -> Option<i64> { let PyVal::Str(s) = value? else { return None; }; if s.chars().count() == 10 { let p = parse_iso(s)?;
let days = days_from_civil(p.year, p.month, p.day); let end = days * 86_400_000_000 + (23 * 3600 + 59 * 60 + 59) * 1_000_000 + 999_999;
return Some(end - 8 * 3600 * 1_000_000); } let p = parse_iso(&s.replace('Z', "+00:00"))?; Some(p.local_us - p.offset_us?) }
// ---- Python json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) ----
#[rustfmt::skip]
fn json_escape(s: &str, out: &mut String) { out.push('"'); for c in s.chars() { match c { '"' => out.push_str("\\\""), '\\' => out.push_str("\\\\"),
'\u{08}' => out.push_str("\\b"), '\u{0c}' => out.push_str("\\f"), '\n' => out.push_str("\\n"), '\r' => out.push_str("\\r"), '\t' => out.push_str("\\t"),
c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)), c => out.push(c), } } out.push('"'); }
#[rustfmt::skip]
fn json_write(v: &PyVal, level: usize, out: &mut String) -> Result<(), PyErr> { match v { PyVal::Null => out.push_str("null"),
PyVal::Bool(b) => out.push_str(if *b { "true" } else { "false" }), PyVal::Int(i) => out.push_str(&i.to_string()), PyVal::Big(s) => out.push_str(s),
PyVal::Float(f) => { if !f.is_finite() { return Err(PyErr::value( "Out of range float values are not JSON compliant", )); }
out.push_str(&python_float_repr(*f)); } PyVal::Str(s) => json_escape(s, out), PyVal::List(items) | PyVal::Tuple(items) => { if items.is_empty() {
out.push_str("[]"); } else { out.push_str("[\n"); for (idx, item) in items.iter().enumerate() { for _ in 0..=level { out.push_str("  "); }
json_write(item, level + 1, out)?; if idx + 1 < items.len() { out.push(','); } out.push('\n'); } for _ in 0..level { out.push_str("  "); } out.push(']'); } }
PyVal::Dict(m) => { if m.is_empty() { out.push_str("{}"); } else { out.push_str("{\n"); for (idx, (k, val)) in m.iter().enumerate() { for _ in 0..=level {
out.push_str("  "); } json_escape(k, out); out.push_str(": "); json_write(val, level + 1, out)?; if idx + 1 < m.len() { out.push(','); } out.push('\n'); }
for _ in 0..level { out.push_str("  "); } out.push('}'); } } PyVal::Set(_) => { return Err(PyErr::type_("Object of type set is not JSON serializable")); }
PyVal::Other(name) => { return Err(PyErr::type_(format!( "Object of type {name} is not JSON serializable" ))); } } Ok(()) }
#[rustfmt::skip]
fn json_dumps(v: &PyVal) -> Result<String, PyErr> { let mut out = String::new(); json_write(v, 0, &mut out)?; Ok(out) }
#[rustfmt::skip]
fn py_join(items: &PyVal, sep: &str) -> Result<String, PyErr> { match items { PyVal::List(list) | PyVal::Tuple(list) => {
let mut parts = Vec::with_capacity(list.len()); for (idx, item) in list.iter().enumerate() { match item { PyVal::Str(s) => parts.push(s.clone()), other => {
return Err(PyErr::type_(format!( "sequence item {idx}: expected str instance, {} found", type_name(other) ))); } } } Ok(parts.join(sep)) } PyVal::Dict(m) => {
let mut parts = Vec::with_capacity(m.len()); for (k, _) in m { parts.push(k.clone()); } Ok(parts.join(sep)) } PyVal::Str(s) => Ok(s .chars()
.map(|c| c.to_string()) .collect::<Vec<_>>() .join(sep)), PyVal::Set(items) => { let mut parts = Vec::with_capacity(items.len()); for item in items {
match item { PyVal::Str(s) => parts.push(s.clone()), other => { return Err(PyErr::type_(format!( "sequence item 0: expected str instance, {} found",
type_name(other) ))); } } } Ok(parts.join(sep)) } _ => Err(PyErr::type_(format!( "'{}' object is not iterable", type_name(items) ))), } }
#[rustfmt::skip]
fn render_episode_py(trajectory: &PyVal, review: Option<&PyVal>) -> Result<PyVal, PyErr> { let assessment = assess_episode_py(trajectory, review)?;
let PyVal::Dict(tm) = trajectory else { return Err(PyErr::value("trajectory: expected object")) }; let sample_origin = py_get(&assessment, "sample_origin")
.cloned() .unwrap_or(PyVal::Null); let origin_label = match &sample_origin { PyVal::Str(s) => match s.as_str() { "model_run" => "实际模型运行记录",
"historical_reconstruction" => "事后历史重建", "synthetic_test" => "合成测试记录", _ => "未登记", }, PyVal::List(_) => return Err(PyErr::type_("unhashable type: 'list'")),
PyVal::Dict(_) => return Err(PyErr::type_("unhashable type: 'dict'")), PyVal::Set(_) => return Err(PyErr::type_("unhashable type: 'set'")), _ => "未登记", };
let sample_kind = py_str(py_get(&assessment, "sample_kind").unwrap_or(&PyVal::Null)); let episode_id = dict_get(tm, "episode_id") .cloned()
.unwrap_or_else(|| PyVal::Str("未登记".to_string())); let mut lines: Vec<String> = vec![ "# 完整交易研究轨迹".to_string(), String::new(),
format!("Episode：{}", py_str(&episode_id)), format!("样本来源：{origin_label}；类型：{sample_kind}"), String::new(), "公开判断记录包括假设、证据联系、备选方案和修订；不记录模型私有思维链。".to_string(),
String::new(), "## 机会发现".to_string(), String::new(), json_dumps(dict_get(tm, "opportunity").unwrap_or(&PyVal::Dict(vec![])))?, String::new(),
"## 决策当时的调查与执行".to_string(), String::new(), ]; let steps_val = match dict_get(tm, "steps") { Some(v) => v.clone(),
None => dict_get(tm, "items").cloned().unwrap_or_else(empty_list), }; if let PyVal::List(steps) = &steps_val { for (idx, row) in steps.iter().enumerate() {
let number = idx + 1; let PyVal::Dict(rm) = row else { continue; }; let decision = match dict_get(rm, "decision") { Some(v @ PyVal::Dict(_)) => v.clone(),
_ => empty_dict(), }; let as_of = match dict_get(rm, "as_of") { Some(v) => py_str(v), None => "时点未登记".to_string(), };
let action = match py_get(&decision, "action") { Some(v) => py_str(v), None => "动作未登记".to_string(), }; let hypothesis = match py_get(&decision, "hypothesis") {
Some(v) => py_str(v), None => "未记录".to_string(), }; let reasoning = match py_get(&decision, "reasoning_summary") { Some(v) => py_str(v),
None => "未记录".to_string(), }; let evidence_ids = match py_get(&decision, "evidence_ids") { Some(v) => v.clone(), None => empty_list(), };
let evidence_join = py_join(&evidence_ids, ", ")?; let evidence_text = if evidence_join.is_empty() { "未记录".to_string() } else { evidence_join };
let metric_refs = match py_get(&decision, "metric_refs") { Some(v) => v.clone(), None => empty_list(), }; let metric_join = py_join(&metric_refs, ", ")?;
let metric_text = if metric_join.is_empty() { "未记录".to_string() } else { metric_join }; lines.push(format!("### {number}. {as_of} · {action}"));
lines.push(String::new()); lines.push(format!("假设：{hypothesis}")); lines.push(String::new()); lines.push(format!("公开判断依据：{reasoning}"));
lines.push(String::new()); lines.push(format!("证据引用：{evidence_text}")); lines.push(String::new()); lines.push(format!("指标引用：{metric_text}"));
lines.push(String::new()); lines.push("**备选行动及取舍**".to_string()); lines.push(String::new()); let alternatives = py_get(&decision, "alternatives") .cloned()
.unwrap_or_else(empty_list); let alts: Vec<PyVal> = match &alternatives { PyVal::List(items) | PyVal::Tuple(items) => items.clone(),
PyVal::Str(s) => s.chars().map(|c| PyVal::Str(c.to_string())).collect(), PyVal::Dict(m) => m.iter().map(|(k, _)| PyVal::Str(k.clone())).collect(),
PyVal::Set(items) => items.clone(), other => { return Err(PyErr::type_(format!( "'{}' object is not iterable", type_name(other) ))); } }; for alt in &alts {
if let PyVal::Dict(am) = alt { let alt_action = dict_get(am, "action").cloned().unwrap_or(PyVal::Null); let alt_reason = dict_get(am, "reason") .cloned()
.unwrap_or_else(|| PyVal::Str(String::new())); lines.push(format!( "- {}：{}", py_str(&alt_action), py_str(&alt_reason) )); } }
let management = py_get(&decision, "management") .cloned() .unwrap_or_else(empty_dict); let risk = py_get(&decision, "risk_plan") .cloned()
.unwrap_or_else(empty_dict); let uncertainties = py_get(&decision, "uncertainties") .cloned() .unwrap_or_else(empty_list); lines.push(String::new());
lines.push("**持仓管理与假设修订**".to_string()); lines.push(String::new()); lines.push("```json".to_string()); lines.push(json_dumps(&management)?);
lines.push("```".to_string()); lines.push(String::new()); lines.push("**风险、退出条件与再检查触发器**".to_string()); lines.push(String::new());
lines.push("```json".to_string()); lines.push(json_dumps(&risk)?); lines.push("```".to_string()); lines.push(String::new()); lines.push("**未知项**".to_string());
lines.push(String::new()); lines.push(json_dumps(&uncertainties)?); lines.push(String::new()); lines.push("**当时可见的来源与精确指标**".to_string());
lines.push(String::new()); lines.push("```json".to_string()); let sources = PyVal::Dict(vec![ ( "evidence".to_string(),
dict_get(rm, "evidence").cloned().unwrap_or_else(empty_list), ), ( "metrics".to_string(), dict_get(rm, "metrics").cloned().unwrap_or_else(empty_dict), ), ]);
lines.push(json_dumps(&sources)?); lines.push("```".to_string()); lines.push(String::new()); lines.push("**程序账本：决策目标、前后持仓及实际模拟成交**".to_string());
lines.push(String::new()); lines.push("```json".to_string()); let ledger = PyVal::Dict(vec![ ( "symbol".to_string(),
py_get(&decision, "symbol").cloned().unwrap_or(PyVal::Null), ), ( "target_weight".to_string(), py_get(&decision, "target_weight") .cloned()
.unwrap_or(PyVal::Null), ), ( "execution_date".to_string(), dict_get(rm, "execution_date") .cloned() .unwrap_or(PyVal::Null), ), (
"portfolio_before".to_string(), dict_get(rm, "portfolio_before") .cloned() .unwrap_or(PyVal::Null), ), ( "portfolio_after".to_string(),
dict_get(rm, "portfolio_after") .cloned() .unwrap_or(PyVal::Null), ), ( "fills".to_string(), dict_get(rm, "fills").cloned().unwrap_or_else(empty_list), ), ]);
lines.push(json_dumps(&ledger)?); lines.push("```".to_string()); lines.push(String::new()); lines.push("**实际工具调用与返回**".to_string()); lines.push(String::new());
lines.push("```json".to_string()); lines.push(json_dumps( dict_get(rm, "tools").unwrap_or(&PyVal::List(vec![])), )?); lines.push("```".to_string());
lines.push(String::new()); lines.push("**运行标识**".to_string()); lines.push(String::new()); lines.push("```json".to_string()); lines.push(json_dumps(
dict_get(rm, "generation").unwrap_or(&PyVal::Dict(vec![])), )?); lines.push("```".to_string()); lines.push(String::new()); } }
let final_review = effective_review(trajectory, review); let structurally = matches!( py_get(&assessment, "structurally_complete"), Some(PyVal::Bool(true)) );
let lifecycle = matches!( py_get(&assessment, "lifecycle_complete"), Some(PyVal::Bool(true)) ); lines.push("## 事后结果".to_string()); lines.push(String::new());
lines.push("以下结果和反事实不属于前述决策当时的信息。".to_string()); lines.push(String::new()); lines.push("```json".to_string()); lines.push(json_dumps(
dict_get(tm, "result").unwrap_or(&PyVal::Dict(vec![])), )?); lines.push("```".to_string()); lines.push(String::new()); lines.push("## 程序计算的反事实比较".to_string());
lines.push(String::new()); lines.push("```json".to_string()); lines.push(json_dumps( dict_get(tm, "program_result").unwrap_or(&PyVal::Dict(vec![])), )?);
lines.push("```".to_string()); lines.push(String::new()); lines.push("## 公开复盘与反事实解释".to_string()); lines.push(String::new()); lines.push("```json".to_string());
lines.push(json_dumps(&final_review)?); lines.push("```".to_string()); lines.push(String::new()); lines.push("## 完整性验收".to_string()); lines.push(String::new());
lines.push(format!( "结构闭环：{}；完整买入、管理、退出生命周期：{}。", if structurally { "通过" } else { "未通过" }, if lifecycle { "是" } else { "否" } )); lines.push(String::new());
lines.push("领域质量：待人工审阅。结构检查不会自动判定投资判断正确或批准学习。".to_string()); lines.push(String::new()); let gaps = py_get(&assessment, "gaps") .cloned()
.unwrap_or_else(empty_list); if let PyVal::List(items) = &gaps { for gap in items { lines.push(format!("- {}", py_str(gap))); } } let joined = lines.join("\n");
let trimmed = py_rstrip(&joined).to_string() + "\n"; Ok(PyVal::Str(trimmed)) }
/// Port of `validate_decision` (`src/qagent/trajectory.py:80`).
///
/// `portfolio` defaults to `None` in the source.
#[rustfmt::skip]
pub fn validate_decision( decision: Value, symbols: Value, evidence_ids: Value, metric_refs: Value, portfolio: Option<Value>, ) -> Result<Value, String> {
let d = from_value(&decision); let s = from_value(&symbols); let e = from_value(&evidence_ids); let m = from_value(&metric_refs);
let p = portfolio.map(|v| from_value(&v)).unwrap_or(PyVal::Null); let out = validate_decision_py(&d, &s, &e, &m, &p).map_err(PyErr::into_string)?;
Ok(to_value(&out)) }
/// Port of `assess_episode` (`src/qagent/trajectory.py:230`).
///
/// `review` defaults to `None` in the source.
#[rustfmt::skip]
pub fn assess_episode(trajectory: Value, review: Option<Value>) -> Result<Value, String> { let t = from_value(&trajectory);
let r = review.map(|v| from_value(&v)); let r_ref = r.as_ref().filter(|v| !matches!(v, PyVal::Null));
let out = assess_episode_py(&t, r_ref).map_err(PyErr::into_string)?; Ok(to_value(&out)) }
/// Port of `render_episode` (`src/qagent/trajectory.py:389`).
///
/// `review` defaults to `None` in the source.
#[rustfmt::skip]
pub fn render_episode(trajectory: Value, review: Option<Value>) -> Result<Value, String> { let t = from_value(&trajectory);
let r = review.map(|v| from_value(&v)); let r_ref = r.as_ref().filter(|v| !matches!(v, PyVal::Null));
let out = render_episode_py(&t, r_ref).map_err(PyErr::into_string)?; Ok(to_value(&out)) }
#[cfg(test)]
#[rustfmt::skip]
mod tests {
    use super::*;
    #[test]
fn float_repr_matches_python_shapes() { assert_eq!(python_float_repr(0.0), "0.0"); assert_eq!(python_float_repr(-0.0), "-0.0");
assert_eq!(python_float_repr(1e16), "1e+16"); assert_eq!(python_float_repr(0.0001), "0.0001"); assert_eq!(python_float_repr(0.00001), "1e-05");
assert_eq!(python_float_repr(0.2), "0.2"); assert_eq!(python_float_repr(20.0), "20.0"); }
    #[test]
fn when_parses_iso_forms() { let get = |s: &str| when(Some(&PyVal::Str(s.to_string()))); assert!(get("2024-09-23").is_some());
assert!(get("2024-09-23T08:00:00Z").is_some()); assert!(get("2024-09-23T08:00:00+08:00").is_some()); assert!(get("2024-09-23T08:00:00").is_none());
assert!(get("2024-W39-1").is_some()); assert!(get("not-a-date").is_none()); assert_eq!( get("2024-09-23T08:00:00+08:00"), get("2024-09-23T00:00:00Z") ); }
    #[test]
fn validate_rejects_bad_shapes() { let decision = serde_json::json!({}); let err = validate_decision( decision, serde_json::json!(["510300"]),
serde_json::json!(["PBOC"]), serde_json::json!(["metric:x"]), None, ) .unwrap_err(); assert_eq!(err, "ValueError: decision: unknown or missing fields"); } }
