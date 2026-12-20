//! Python-compatible JSON tree and writer.
//!
//! `backtest.py` exposes two different serialization contracts:
//!
//! * result / detail dictionaries are plain Python objects in insertion order, rendered by
//!   the CLI with `json.dumps(..., ensure_ascii=False)` (CPython float `repr`, `NaN` allowed
//!   in direct `simulate` output);
//! * snapshot hashes use `json.dumps(payload, ensure_ascii=False, sort_keys=True,
//!   allow_nan=False)` with **default separators** (`", "` / `": "`) when no store is given
//!   (`backtest.py` L111-112), while `Store.save_snapshot` hashes the **compact**
//!   `separators=(",", ":")` serialization (`store.py` L17-18, L186-192). The two differ.
//!
//! `qagent-core`'s `PyJson` covers most of this, but its integers are `i128` and it has no
//! sorted/default-separator writer, so this crate keeps its own [`Json`] tree (arbitrary
//! integer digits, ordered objects) and uses `qagent-core`'s CPython float formatter. Strings
//! use `ensure_ascii=False` escaping: raw UTF-8 (including U+2028/U+2029/U+007F), short
//! escapes for `\b \f \n \r \t`, `\u00xx` for the remaining C0 controls, and `"`/`\`.

use sha2::{Digest, Sha256};

use qagent_core::format_python_float;

use crate::error::BacktestError;

/// An ordered JSON value with Python `int`/`float`/`str`/`bool`/`None` semantics.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    /// Python `None`.
    Null,
    /// Python `bool`.
    Bool(bool),
    /// Python `int`, canonical decimal digits (arbitrary precision).
    Int(String),
    /// Python `float` (may be non-finite; serialization decides whether that is an error).
    Float(f64),
    /// Python `str`.
    Str(String),
    /// Python `list`.
    Array(Vec<Json>),
    /// Python `dict` in insertion order (keys unique).
    Object(Vec<(String, Json)>),
}

/// Serialization options mirroring the `json.dumps` calls in `backtest.py`/`store.py`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DumpOptions {
    /// `sort_keys=True` (all object levels sorted by Unicode code point / UTF-8 byte order).
    pub sort_keys: bool,
    /// `separators=(",", ":")`; otherwise Python's default `(", ", ": ")`.
    pub compact: bool,
    /// `allow_nan`; when false, non-finite floats raise Python's `ValueError`.
    pub allow_nan: bool,
}

impl DumpOptions {
    /// `json.dumps(value, ensure_ascii=False, sort_keys=True, allow_nan=False)` with default
    /// separators — the no-store snapshot hash input (`backtest.py` L111-112).
    pub fn canonical_default() -> Self {
        Self {
            sort_keys: true,
            compact: false,
            allow_nan: false,
        }
    }

    /// `store._json`: `sort_keys=True, separators=(",", ":"), allow_nan=False`.
    pub fn canonical_compact() -> Self {
        Self {
            sort_keys: true,
            compact: true,
            allow_nan: false,
        }
    }

    /// Driver/golden output: insertion order, compact, `NaN` allowed, like
    /// `json.dumps(value, ensure_ascii=False, separators=(",", ":"))`.
    pub fn compact_output() -> Self {
        Self {
            sort_keys: false,
            compact: true,
            allow_nan: true,
        }
    }
}

impl Json {
    /// `Json::Object` from `(&str, Json)` pairs, preserving order.
    pub fn object(entries: Vec<(&str, Json)>) -> Self {
        Self::Object(
            entries
                .into_iter()
                .map(|(key, value)| (key.to_string(), value))
                .collect(),
        )
    }

    /// `Json::Str`.
    pub fn str(value: impl Into<String>) -> Self {
        Self::Str(value.into())
    }

    /// Look up an object entry by key.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Replace an existing object entry in place (Python dict assignment keeps position) or
    /// append it when absent.
    pub fn set(&mut self, key: &str, value: Json) {
        if let Self::Object(entries) = self {
            if let Some((_, existing)) = entries.iter_mut().find(|(k, _)| k == key) {
                *existing = value;
            } else {
                entries.push((key.to_string(), value));
            }
        }
    }

    /// String payload, if this is a `Json::Str`.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(text) => Some(text),
            _ => None,
        }
    }

    /// Array payload, if this is a `Json::Array`.
    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Object entries, if this is a `Json::Object`.
    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Self::Object(entries) => Some(entries),
            _ => None,
        }
    }

    /// Decode a JSON number-ish fixture value to `f64`, accepting the string tags used in
    /// fixtures for non-finite values (`"NaN"`, `"Infinity"`, `"-Infinity"`).
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(digits) => digits.parse::<f64>().ok(),
            Self::Float(value) => Some(*value),
            Self::Str(text) => match text.as_str() {
                "NaN" => Some(f64::NAN),
                "Infinity" => Some(f64::INFINITY),
                "-Infinity" => Some(f64::NEG_INFINITY),
                _ => text.trim().parse::<f64>().ok(),
            },
            _ => None,
        }
    }

    /// Decode a `serde_json::Value` with Python number-token fidelity (`2` vs `2.0`, big
    /// ints). Strings stay strings; use [`Json::from_serde_tagged`] for fixture attrs where
    /// non-finite floats are written as `"NaN"`/`"Infinity"`/`"-Infinity"`.
    pub fn from_serde(value: &serde_json::Value) -> Result<Self, BacktestError> {
        match value {
            serde_json::Value::Null => Ok(Self::Null),
            serde_json::Value::Bool(flag) => Ok(Self::Bool(*flag)),
            serde_json::Value::Number(number) => {
                let token = number.to_string();
                if qagent_core::is_json_integer_token(&token) {
                    let int = qagent_core::PyInt::parse(&token).ok_or_else(|| {
                        BacktestError::value(format!("fixture: invalid integer `{token}`"))
                    })?;
                    Ok(Self::Int(int.to_string()))
                } else {
                    let float = token.parse::<f64>().map_err(|_| {
                        BacktestError::value(format!("fixture: invalid float `{token}`"))
                    })?;
                    Ok(Self::Float(float))
                }
            }
            serde_json::Value::String(text) => Ok(Self::Str(text.clone())),
            serde_json::Value::Array(items) => items
                .iter()
                .map(Self::from_serde)
                .collect::<Result<Vec<_>, _>>()
                .map(Self::Array),
            serde_json::Value::Object(map) => map
                .iter()
                .map(|(key, item)| Self::from_serde(item).map(|value| (key.clone(), value)))
                .collect::<Result<Vec<_>, _>>()
                .map(Self::Object),
        }
    }

    /// Like [`Json::from_serde`], but decodes the exact strings `"NaN"`, `"Infinity"` and
    /// `"-Infinity"` to non-finite floats (fixture convention for `frame.attrs` values).
    pub fn from_serde_tagged(value: &serde_json::Value) -> Result<Self, BacktestError> {
        match value {
            serde_json::Value::String(text)
                if matches!(text.as_str(), "NaN" | "Infinity" | "-Infinity") =>
            {
                Ok(Self::Float(match text.as_str() {
                    "NaN" => f64::NAN,
                    "Infinity" => f64::INFINITY,
                    _ => f64::NEG_INFINITY,
                }))
            }
            serde_json::Value::String(text) => Ok(Self::Str(text.clone())),
            serde_json::Value::Array(items) => items
                .iter()
                .map(Self::from_serde_tagged)
                .collect::<Result<Vec<_>, _>>()
                .map(Self::Array),
            serde_json::Value::Object(map) => map
                .iter()
                .map(|(key, item)| Self::from_serde_tagged(item).map(|value| (key.clone(), value)))
                .collect::<Result<Vec<_>, _>>()
                .map(Self::Object),
            other => Self::from_serde(other),
        }
    }

    /// Recursively sort object keys (stable, Python `sort_keys=True`); arrays keep order.
    pub fn sorted_keys(&self) -> Self {
        match self {
            Self::Array(items) => Self::Array(items.iter().map(Self::sorted_keys).collect()),
            Self::Object(entries) => {
                let mut entries: Vec<(String, Json)> = entries
                    .iter()
                    .map(|(key, value)| (key.clone(), value.sorted_keys()))
                    .collect();
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                Self::Object(entries)
            }
            other => other.clone(),
        }
    }

    /// Serialize with Python `json.dumps`-compatible text.
    ///
    /// The only error is the `allow_nan=False` rejection:
    /// `ValueError: Out of range float values are not JSON compliant: nan` (or `inf`/`-inf`).
    pub fn dumps(&self, options: DumpOptions) -> Result<String, BacktestError> {
        let mut out = String::new();
        self.write(&mut out, options)?;
        Ok(out)
    }

    /// Canonical snapshot hash input: sorted keys, `allow_nan=False`, and either default or
    /// compact separators.
    pub fn canonical_dumps(&self, compact: bool) -> Result<String, BacktestError> {
        let options = if compact {
            DumpOptions::canonical_compact()
        } else {
            DumpOptions::canonical_default()
        };
        self.dumps(options)
    }

    fn write(&self, out: &mut String, options: DumpOptions) -> Result<(), BacktestError> {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(true) => out.push_str("true"),
            Self::Bool(false) => out.push_str("false"),
            Self::Int(digits) => out.push_str(digits),
            Self::Float(value) => {
                if !value.is_finite() && !options.allow_nan {
                    let repr = if value.is_nan() {
                        "nan"
                    } else if value.is_sign_negative() {
                        "-inf"
                    } else {
                        "inf"
                    };
                    return Err(BacktestError::value(format!(
                        "Out of range float values are not JSON compliant: {repr}"
                    )));
                }
                out.push_str(&format_python_float(*value));
            }
            Self::Str(text) => write_python_string(text, out),
            Self::Array(items) => {
                out.push('[');
                let separator = if options.compact { "," } else { ", " };
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push_str(separator);
                    }
                    item.write(out, options)?;
                }
                out.push(']');
            }
            Self::Object(entries) => {
                out.push('{');
                let mut order: Vec<usize> = (0..entries.len()).collect();
                if options.sort_keys {
                    order.sort_by(|a, b| entries[*a].0.cmp(&entries[*b].0));
                }
                let entry_separator = if options.compact { "," } else { ", " };
                let key_separator = if options.compact { ":" } else { ": " };
                for (position, index) in order.into_iter().enumerate() {
                    if position > 0 {
                        out.push_str(entry_separator);
                    }
                    write_python_string(&entries[index].0, out);
                    out.push_str(key_separator);
                    entries[index].1.write(out, options)?;
                }
                out.push('}');
            }
        }
        Ok(())
    }
}

/// `json.dumps(..., ensure_ascii=False)` string escaping (see module docs).
fn write_python_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Lower-case hexadecimal SHA-256 of UTF-8 text (Python `hashlib.sha256(text.encode()).hexdigest()`).
pub fn sha256_hex(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_writer_matches_cpython_samples() {
        let value = Json::object(vec![
            ("z", Json::Int("1".into())),
            (
                "a",
                Json::Array(vec![Json::Float(2.0), Json::Float(f64::NAN)]),
            ),
            (
                "s",
                Json::str("a\"\\\u{8}\u{c}\n\r\t\u{0}\u{1f}\u{7f}\u{2028}中文😀/"),
            ),
        ]);
        assert_eq!(
            value.dumps(DumpOptions::compact_output()).unwrap(),
            "{\"z\":1,\"a\":[2.0,NaN],\"s\":\"a\\\"\\\\\\b\\f\\n\\r\\t\\u0000\\u001f\u{7f}\u{2028}中文😀/\"}"
        );
        assert_eq!(
            Json::object(vec![
                ("b", Json::Int("1".into())),
                ("a", Json::Int("2".into()))
            ])
            .dumps(DumpOptions::canonical_default())
            .unwrap(),
            "{\"a\": 2, \"b\": 1}"
        );
        assert_eq!(
            Json::object(vec![
                ("b", Json::Int("1".into())),
                ("a", Json::Int("2".into()))
            ])
            .dumps(DumpOptions::canonical_compact())
            .unwrap(),
            "{\"a\":2,\"b\":1}"
        );
    }

    #[test]
    fn non_finite_rejection_matches_python_text() {
        for (value, suffix) in [
            (f64::NAN, "nan"),
            (f64::INFINITY, "inf"),
            (f64::NEG_INFINITY, "-inf"),
        ] {
            let error = Json::Float(value)
                .dumps(DumpOptions::canonical_compact())
                .unwrap_err();
            assert_eq!(error.class_name(), "ValueError");
            assert_eq!(
                error.message(),
                format!("Out of range float values are not JSON compliant: {suffix}")
            );
        }
    }

    #[test]
    fn floats_use_cpython_repr_and_int_float_stay_distinct() {
        assert_eq!(
            Json::object(vec![
                ("int", Json::Int("100000".into())),
                ("float", Json::Float(100000.0)),
                ("negzero", Json::Float(-0.0)),
                ("small", Json::Float(1e-5)),
                ("big", Json::Float(1e16)),
            ])
            .dumps(DumpOptions::compact_output())
            .unwrap(),
            "{\"int\":100000,\"float\":100000.0,\"negzero\":-0.0,\"small\":1e-05,\"big\":1e+16}"
        );
    }

    #[test]
    fn serde_decoding_preserves_int_float_and_tags() {
        let parsed: serde_json::Value = serde_json::from_str(
            "{\"i\":100,\"f\":100.0,\"big\":10000000000000000000000000000000000000000}",
        )
        .unwrap();
        let decoded = Json::from_serde(&parsed).unwrap();
        assert_eq!(decoded.get("i"), Some(&Json::Int("100".into())));
        assert_eq!(decoded.get("f"), Some(&Json::Float(100.0)));
        assert_eq!(
            decoded.get("big"),
            Some(&Json::Int(
                "10000000000000000000000000000000000000000".into()
            ))
        );
        let tagged = Json::from_serde_tagged(&serde_json::json!({"x": "NaN", "y": "hfq"})).unwrap();
        assert!(matches!(tagged.get("x"), Some(Json::Float(v)) if v.is_nan()));
        assert_eq!(tagged.get("y"), Some(&Json::Str("hfq".into())));
    }
}
