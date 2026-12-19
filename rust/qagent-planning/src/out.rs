//! Python-JSON output tree and writer.
//!
//! `Plan::to_python_json()` / `Out::to_python_json()` produce the exact text CPython's
//! `json.dumps(value, ensure_ascii=False, separators=(",", ":"))` produces for the same value:
//! insertion-ordered objects, CPython float `repr`, `ensure_ascii=False` escaping (only `"`, `\`
//! and control characters below 0x20), and decimal integers of any size. `plan_id` hashes
//! `json.dumps(plan, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False)`,
//! which is the same writer with sorted keys ([`Out::to_canonical_json`]).

use crate::error::PlanningError;
use crate::number::py_repr_f64;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// A Python-JSON-shaped output value, preserving object insertion order and int/float type.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Null,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(String),
    List(Vec<Out>),
    Map(Vec<(String, Out)>),
}

impl Out {
    pub fn str(value: impl Into<String>) -> Out {
        Out::Str(value.into())
    }

    pub fn int(value: i128) -> Out {
        Out::Int(value)
    }

    pub fn float(value: f64) -> Out {
        Out::Float(value)
    }

    pub fn map(entries: Vec<(&str, Out)>) -> Out {
        Out::Map(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )
    }

    /// Convert a `serde_json::Value`. The driver's special-number tags (`{"$num": "NaN"}` and
    /// `{"$int": "10..."}`) are decoded back into `Float`/`Int`.
    pub fn from_value(value: &Value) -> Out {
        match value {
            Value::Null => Out::Null,
            Value::Bool(b) => Out::Bool(*b),
            Value::Number(n) => {
                if n.is_f64() {
                    Out::Float(n.as_f64().unwrap_or(f64::NAN))
                } else if let Some(i) = n.as_i64() {
                    Out::Int(i as i128)
                } else if let Some(u) = n.as_u64() {
                    Out::Int(u as i128)
                } else {
                    Out::Str(n.to_string())
                }
            }
            Value::String(s) => Out::Str(s.clone()),
            Value::Array(a) => Out::List(a.iter().map(Out::from_value).collect()),
            Value::Object(o) => {
                if o.len() == 1 {
                    if let Some(tag) = o.get("$num").and_then(Value::as_str) {
                        return Out::Float(match tag {
                            "NaN" => f64::NAN,
                            "Infinity" => f64::INFINITY,
                            "-Infinity" => f64::NEG_INFINITY,
                            "-0" => -0.0,
                            _ => f64::NAN,
                        });
                    }
                    if let Some(text) = o.get("$int").and_then(Value::as_str) {
                        return match text.parse::<i128>() {
                            Ok(v) => Out::Int(v),
                            Err(_) => Out::Str(text.to_string()),
                        };
                    }
                }
                Out::Map(
                    o.iter()
                        .map(|(k, v)| (k.clone(), Out::from_value(v)))
                        .collect(),
                )
            }
        }
    }

    /// Compact Python-style JSON with insertion order preserved
    /// (`json.dumps(v, ensure_ascii=False, separators=(",", ":"))`).
    pub fn to_python_json(&self) -> String {
        let mut out = String::new();
        write_out(self, &mut out, false, true);
        out
    }

    /// Compact Python-style JSON with sorted object keys
    /// (`json.dumps(v, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False)`).
    pub fn to_canonical_json(&self) -> Result<String, PlanningError> {
        let mut out = String::new();
        if !write_out(self, &mut out, true, false) {
            return Err(PlanningError::value(
                "Out of range float values are not JSON compliant",
            ));
        }
        Ok(out)
    }

    /// `sha256(canonical_json).hexdigest()`.
    pub fn canonical_sha256(&self) -> Result<String, PlanningError> {
        let text = self.to_canonical_json()?;
        Ok(sha256_hex(text.as_bytes()))
    }
}

/// `json.dumps(msg, allow_nan=False)` error text (CPython 3.12: `Out of range float values are
/// not JSON compliant: nan`). Used when a plan's canonical payload would contain a non-finite
/// float (not reachable through the typed inputs, which reject them).
pub fn non_finite_json_error(value: f64) -> PlanningError {
    PlanningError::value(format!(
        "Out of range float values are not JSON compliant: {}",
        py_repr_f64(value)
    ))
}

fn write_out(value: &Out, out: &mut String, sort_keys: bool, allow_nan: bool) -> bool {
    match value {
        Out::Null => out.push_str("null"),
        Out::Bool(true) => out.push_str("true"),
        Out::Bool(false) => out.push_str("false"),
        Out::Int(i) => out.push_str(&i.to_string()),
        Out::Float(f) => {
            if !f.is_finite() {
                if !allow_nan {
                    return false;
                }
                out.push_str(&py_repr_f64(*f));
            } else {
                out.push_str(&py_repr_f64(*f));
            }
        }
        Out::Str(s) => write_json_string(s, out),
        Out::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if !write_out(item, out, sort_keys, allow_nan) {
                    return false;
                }
            }
            out.push(']');
        }
        Out::Map(entries) => {
            let mut ordered: Vec<&(String, Out)> = entries.iter().collect();
            if sort_keys {
                ordered.sort_by(|a, b| a.0.cmp(&b.0));
            }
            out.push('{');
            for (i, (key, item)) in ordered.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json_string(key, out);
                out.push(':');
                if !write_out(item, out, sort_keys, allow_nan) {
                    return false;
                }
            }
            out.push('}');
        }
    }
    true
}

fn write_json_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Lowercase hex SHA-256 (FIPS 180-4; `hashlib.sha256(...).hexdigest()`).
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn python_json_row_matches_cpython() {
        let out = Out::map(vec![
            ("a", Out::int(1)),
            ("b", Out::float(10.0)),
            ("c", Out::float(0.1)),
            ("d", Out::float(1e16)),
            ("e", Out::float(1e-5)),
            ("f", Out::float(-0.0)),
            ("g", Out::str("中文\n\"x\"\u{1}")),
            (
                "h",
                Out::List(vec![Out::Null, Out::Bool(true), Out::int(-5)]),
            ),
            ("i", Out::float(0.495)),
        ]);
        assert_eq!(
            out.to_python_json(),
            r#"{"a":1,"b":10.0,"c":0.1,"d":1e+16,"e":1e-05,"f":-0.0,"g":"中文\n\"x\"\u0001","h":[null,true,-5],"i":0.495}"#
        );
    }

    #[test]
    fn canonical_sorts_keys_and_hashes() {
        let out = Out::from_value(&json!({"b": 1, "a": [2, {"z": 3, "y": 4}]}));
        assert_eq!(
            out.to_canonical_json().unwrap(),
            r#"{"a":[2,{"y":4,"z":3}],"b":1}"#
        );
        assert_eq!(
            Out::int(1).canonical_sha256().unwrap(),
            "6b86b273ff34fce19d6b804eff5a3f5747ada4eaa22f1d49c01e52ddb7875b4b"
        );
        assert_eq!(
            Out::map(vec![]).canonical_sha256().unwrap(),
            "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"
        );
    }

    #[test]
    fn non_finite_rejected_in_canonical() {
        let out = Out::from_value(&json!({"x": {"$num": "NaN"}}));
        assert_eq!(out.to_python_json(), r#"{"x":nan}"#);
        assert_eq!(
            out.to_canonical_json().unwrap_err().text(),
            "ValueError: Out of range float values are not JSON compliant"
        );
    }
}
