//! Python-compatible values: `PyJson` helpers, `str()`/truthiness, numeric coercion,
//! pandas timestamp parsing, and canonical SHA-256 JSON text.
//!
//! The original converts provider rows with `json.loads(frame.to_json(...))` and re-emits
//! them through `json.dumps(..., ensure_ascii=False, allow_nan=False)`. `PyJson` preserves
//! insertion order and CPython float text (`qagent_core::PyJson`), so the port builds
//! output values as `PyJson` and compares byte-for-byte with Python.

use jiff::civil::Date;
use qagent_core::pyjson::format_python_float;
use qagent_core::pyvalue::is_json_integer_token;
use qagent_core::PyInt;
pub use qagent_core::PyJson;
use sha2::{Digest, Sha256};

use crate::error::DataError;

/// A provider record: a JSON object with insertion-ordered fields.
pub type Row = PyJson;

/// Convert a parsed `serde_json` value to Python-JSON semantics: integer tokens become
/// Python `int`, float tokens become Python `float`.
pub fn json_to_py(value: &serde_json::Value) -> PyJson {
    match value {
        serde_json::Value::Null => PyJson::Null,
        serde_json::Value::Bool(flag) => PyJson::Bool(*flag),
        serde_json::Value::Number(number) => {
            let token = number.to_string();
            if is_json_integer_token(&token) {
                match PyInt::parse(&token).and_then(|int| int.to_i64()) {
                    Some(int) => PyJson::Int(i128::from(int)),
                    None => match token.parse::<f64>() {
                        Ok(float) => PyJson::Float(float),
                        Err(_) => PyJson::Float(f64::INFINITY),
                    },
                }
            } else {
                match token.parse::<f64>() {
                    Ok(float) => PyJson::Float(float),
                    Err(_) => PyJson::Float(f64::INFINITY),
                }
            }
        }
        serde_json::Value::String(text) => PyJson::Str(text.clone()),
        serde_json::Value::Array(items) => PyJson::Array(items.iter().map(json_to_py).collect()),
        serde_json::Value::Object(map) => PyJson::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), json_to_py(item)))
                .collect(),
        ),
    }
}

/// Parse a JSON object/array from bytes (strict UTF-8) and convert with [`json_to_py`].
pub fn parse_json_bytes(bytes: &[u8]) -> Result<PyJson, String> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    Ok(json_to_py(&value))
}

/// Build a `PyJson` object from `(&str, PyJson)` pairs in insertion order.
pub fn py_obj(entries: Vec<(&str, PyJson)>) -> PyJson {
    PyJson::Object(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

/// `row.get(key)` filtered like `_pick`: missing keys and JSON `null` are both `None`.
pub fn get<'a>(row: &'a PyJson, key: &str) -> Option<&'a PyJson> {
    let PyJson::Object(entries) = row else {
        return None;
    };
    entries
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
        .filter(|value| !matches!(value, PyJson::Null))
}

/// Raw `row[key]`, including `null`.
pub fn get_raw<'a>(row: &'a PyJson, key: &str) -> Option<&'a PyJson> {
    let PyJson::Object(entries) = row else {
        return None;
    };
    entries.iter().find(|(name, _)| name == key).map(|(_, v)| v)
}

/// `_pick(row, *names)`: first non-`None` (`null`/missing) value.
pub fn pick<'a>(row: &'a PyJson, names: &[&str]) -> Option<&'a PyJson> {
    names.iter().find_map(|name| get(row, name))
}

/// Python truthiness for JSON-shaped values (`bool(value)`).
pub fn is_truthy(value: &PyJson) -> bool {
    match value {
        PyJson::Null => false,
        PyJson::Bool(flag) => *flag,
        PyJson::Int(number) => *number != 0,
        PyJson::Float(number) => *number != 0.0,
        PyJson::Str(text) => !text.is_empty(),
        PyJson::Array(items) => !items.is_empty(),
        PyJson::Object(entries) => !entries.is_empty(),
    }
}

/// Python `str(value)` for JSON-shaped values (used for titles, content, URL pieces and
/// provider error text).
pub fn python_str(value: &PyJson) -> String {
    match value {
        PyJson::Null => "None".to_string(),
        PyJson::Bool(true) => "True".to_string(),
        PyJson::Bool(false) => "False".to_string(),
        PyJson::Int(number) => number.to_string(),
        PyJson::Float(number) => {
            if number.is_nan() {
                "nan".to_string()
            } else if number.is_infinite() {
                if number.is_sign_negative() {
                    "-inf".to_string()
                } else {
                    "inf".to_string()
                }
            } else {
                format_python_float(*number)
            }
        }
        PyJson::Str(text) => text.clone(),
        PyJson::Array(items) => {
            let inner: Vec<String> = items
                .iter()
                .map(|item| match item {
                    PyJson::Str(text) => {
                        format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
                    }
                    other => python_repr(other),
                })
                .collect();
            format!("[{}]", inner.join(", "))
        }
        PyJson::Object(entries) => {
            let inner: Vec<String> = entries
                .iter()
                .map(|(key, item)| {
                    let key_text = format!("'{}'", key.replace('\\', "\\\\").replace('\'', "\\'"));
                    let value_text = match item {
                        PyJson::Str(text) => {
                            format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
                        }
                        other => python_repr(other),
                    };
                    format!("{key_text}: {value_text}")
                })
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
}

fn python_repr(value: &PyJson) -> String {
    python_str(value)
}

/// Python `type(value).__name__` for JSON-shaped values (used in `AttributeError` and
/// `TypeError` texts).
pub fn python_type_name(value: &PyJson) -> &'static str {
    match value {
        PyJson::Null => "NoneType",
        PyJson::Bool(_) => "bool",
        PyJson::Int(_) => "int",
        PyJson::Float(_) => "float",
        PyJson::Str(_) => "str",
        PyJson::Array(_) => "list",
        PyJson::Object(_) => "dict",
    }
}

/// `pd.DataFrame.to_json(double_precision=10)` followed by `json.loads`: floats are
/// rendered with 10 fixed decimal places (trailing zeros/dot stripped) and parsed back;
/// non-finite values become JSON `null` (`None`).
pub fn pandas_json_float(value: f64) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    let text = format!("{value:.10}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    let normalized = if trimmed.is_empty() {
        "0.0".to_string()
    } else if trimmed == "-" {
        "-0.0".to_string()
    } else {
        trimmed.to_string()
    };
    normalized.parse::<f64>().ok()
}

/// A raw DataFrame cell as it appears in `_records(frame)`:
/// `frame.to_json(orient="records", date_format="iso", force_ascii=False)` + `json.loads`.
///
/// Floats are rounded to 10 decimal places; non-finite floats (NaN/Inf) become `null`.
/// Ints, bools, strings, arrays/objects and nulls pass through.
pub fn raw_cell(value: &PyJson) -> PyJson {
    match value {
        PyJson::Float(number) => pandas_json_float(*number)
            .map(PyJson::Float)
            .unwrap_or(PyJson::Null),
        other => other.clone(),
    }
}

/// `pd.to_numeric(value, errors="coerce")` for one cell (null/missing/invalid → `NaN`).
///
/// Matches pandas 2.3.3: empty string → NaN, whitespace-only non-empty → NaN for
/// `coerce`; `Inf`/`Infinity`/`-Infinity` → ±inf; overflow (`1e999`) and underscores → NaN.
pub fn pandas_numeric_coerce(value: &PyJson) -> f64 {
    match value {
        PyJson::Null => f64::NAN,
        PyJson::Int(number) => *number as f64,
        PyJson::Float(number) => *number,
        PyJson::Bool(true) => 1.0,
        PyJson::Bool(false) => 0.0,
        PyJson::Str(text) => pandas_coerce_text(text),
        _ => f64::NAN,
    }
}

fn pandas_coerce_text(text: &str) -> f64 {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.contains('_') {
        return f64::NAN;
    }
    let lowered = trimmed.to_ascii_lowercase();
    match lowered.as_str() {
        "inf" | "+inf" | "infinity" | "+infinity" => return f64::INFINITY,
        "-inf" | "-infinity" => return f64::NEG_INFINITY,
        "nan" | "+nan" | "-nan" => return f64::NAN,
        _ => {}
    }
    match parse_python_float_text(trimmed) {
        Some(number) if number.is_finite() => number,
        // `1e999` overflows to +inf in Python float() but pandas maps overflow to NaN.
        _ => f64::NAN,
    }
}

fn is_infinite_literal(trimmed: &str) -> bool {
    matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "inf" | "+inf" | "-inf" | "infinity" | "+infinity" | "-infinity"
    )
}

/// `pd.to_numeric(series, errors="raise")` for a whole column, reproducing pandas column
/// dtype promotion and `to_json(double_precision=10)` cell semantics:
///
/// * all bools (no nulls) → bools;
/// * only ints / bools / integer strings (no nulls) → ints (bools become 1/0);
/// * otherwise float64 (bools → 1.0/0.0, nulls/invalid → NaN → JSON null, finite values
///   rounded to 10 decimals, non-finite → null).
///
/// `cells` is one entry per row; `None` marks a key absent from that row (DataFrame NaN).
pub fn pandas_numeric_column(cells: Vec<Option<&PyJson>>) -> Vec<PyJson> {
    enum Cell {
        Null,
        Bool(bool),
        Int(i128),
        Float(f64),
    }
    fn classify(value: Option<&PyJson>) -> Cell {
        match value {
            None | Some(PyJson::Null) => Cell::Null,
            Some(PyJson::Bool(flag)) => Cell::Bool(*flag),
            Some(PyJson::Int(number)) => Cell::Int(*number),
            Some(PyJson::Float(number)) => Cell::Float(*number),
            Some(PyJson::Str(text)) => {
                let trimmed = text.trim();
                if trimmed.is_empty() || trimmed.contains('_') {
                    return Cell::Float(f64::NAN);
                }
                let lowered = trimmed.to_ascii_lowercase();
                if matches!(
                    lowered.as_str(),
                    "nan" | "+nan" | "-nan" | "n" | "+n" | "-n"
                ) {
                    return Cell::Float(f64::NAN);
                }
                if matches!(lowered.as_str(), "inf" | "+inf" | "infinity" | "+infinity") {
                    return Cell::Float(f64::INFINITY);
                }
                if matches!(lowered.as_str(), "-inf" | "-infinity") {
                    return Cell::Float(f64::NEG_INFINITY);
                }
                if is_integer_token(trimmed) {
                    if let Ok(number) = trimmed.parse::<i128>() {
                        return Cell::Int(number);
                    }
                }
                match parse_python_float_text(trimmed) {
                    Some(number) if number.is_finite() => Cell::Float(number),
                    _ => Cell::Float(f64::NAN),
                }
            }
            Some(_) => Cell::Float(f64::NAN),
        }
    }
    let classified: Vec<Cell> = cells.into_iter().map(classify).collect();
    let non_null: Vec<&Cell> = classified
        .iter()
        .filter(|cell| !matches!(cell, Cell::Null))
        .collect();
    let has_null = classified.len() > non_null.len();
    if non_null.is_empty() {
        return classified.iter().map(|_| PyJson::Null).collect();
    }
    let all_bool = non_null.iter().all(|cell| matches!(cell, Cell::Bool(_)));
    let all_int_like = non_null
        .iter()
        .all(|cell| matches!(cell, Cell::Bool(_) | Cell::Int(_)));
    if all_bool && !has_null {
        return classified
            .iter()
            .map(|cell| match cell {
                Cell::Bool(flag) => PyJson::Bool(*flag),
                _ => PyJson::Null,
            })
            .collect();
    }
    if all_int_like && !has_null {
        return classified
            .iter()
            .map(|cell| match cell {
                Cell::Bool(flag) => PyJson::Int(i128::from(*flag)),
                Cell::Int(number) => PyJson::Int(*number),
                _ => PyJson::Null,
            })
            .collect();
    }
    classified
        .iter()
        .map(|cell| {
            let value = match cell {
                Cell::Null => return PyJson::Null,
                Cell::Bool(flag) => {
                    if *flag {
                        1.0
                    } else {
                        0.0
                    }
                }
                Cell::Int(number) => *number as f64,
                Cell::Float(number) => *number,
            };
            if !value.is_finite() {
                return PyJson::Null;
            }
            pandas_json_float(value)
                .map(PyJson::Float)
                .unwrap_or(PyJson::Null)
        })
        .collect()
}

/// Python `float(value)`; `None` on `TypeError`/`ValueError`.
pub fn python_float(value: &PyJson) -> Option<f64> {
    match value {
        PyJson::Int(number) => Some(*number as f64),
        PyJson::Float(number) => Some(*number),
        PyJson::Bool(true) => Some(1.0),
        PyJson::Bool(false) => Some(0.0),
        PyJson::Str(text) => parse_python_float_text(text),
        _ => None,
    }
}

/// `_number(value)`: `float(value)` if finite, else `None`.
pub fn number_value(value: &PyJson) -> Option<f64> {
    match python_float(value) {
        Some(number) if number.is_finite() => Some(number),
        _ => None,
    }
}

/// Parse text the way Python's `float()` does for the inputs we see: surrounding
/// whitespace, optional sign, decimal point, exponent, `inf`/`infinity`/`nan`, and
/// underscores between digits.
pub fn parse_python_float_text(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Underscores are only legal between digits.
    let bytes = trimmed.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'_' {
            let before = index > 0 && bytes[index - 1].is_ascii_digit();
            let after = index + 1 < bytes.len() && bytes[index + 1].is_ascii_digit();
            if !before || !after {
                return None;
            }
        }
    }
    let cleaned: String = trimmed.chars().filter(|ch| *ch != '_').collect();
    let lowered = cleaned.to_ascii_lowercase();
    let (sign, body) = match lowered.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, lowered.strip_prefix('+').unwrap_or(&lowered)),
    };
    if body == "inf" || body == "infinity" {
        return Some(sign * f64::INFINITY);
    }
    if body == "nan" {
        return Some(if sign < 0.0 { -f64::NAN } else { f64::NAN });
    }
    let (mantissa, exponent) = match body.split_once('e') {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (body, None),
    };
    let mut digits = 0usize;
    let mut dots = 0usize;
    for ch in mantissa.chars() {
        if ch.is_ascii_digit() {
            digits += 1;
        } else if ch == '.' {
            dots += 1;
        } else {
            return None;
        }
    }
    if digits == 0 || dots > 1 {
        return None;
    }
    if let Some(exponent) = exponent {
        let exp_body = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        if exp_body.is_empty() || !exp_body.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    let normalized = format!("{}{}", if sign < 0.0 { "-" } else { "" }, body);
    normalized.parse::<f64>().ok()
}

/// pandas `pd.to_numeric(value, errors="raise")`.
pub fn pandas_numeric_raise(value: &PyJson, position: usize) -> Result<f64, DataError> {
    match value {
        PyJson::Null => Ok(f64::NAN),
        PyJson::Int(number) => Ok(*number as f64),
        PyJson::Float(number) => Ok(*number),
        PyJson::Bool(true) => Ok(1.0),
        PyJson::Bool(false) => Ok(0.0),
        // pandas `to_numeric` rejects NaN/underscore text (unlike Python `float()`), while
        // accepting `inf`/`Infinity`/whitespace/exponents.
        PyJson::Str(text) => {
            let trimmed = text.trim();
            let lowered = trimmed.to_ascii_lowercase();
            // pandas treats an empty string as NaN, but whitespace-only non-empty text
            // as an unparseable value.
            if trimmed.is_empty() {
                return Ok(f64::NAN);
            }
            let nan_text = matches!(
                lowered.as_str(),
                "nan" | "+nan" | "-nan" | "n" | "+n" | "-n"
            );
            if nan_text || trimmed.contains('_') {
                return Err(DataError::value(format!(
                    "Unable to parse string \"{text}\" at position {position}"
                )));
            }
            match parse_python_float_text(trimmed) {
                Some(number) if number.is_finite() || is_infinite_literal(trimmed) => Ok(number),
                _ => Err(DataError::value(format!(
                    "Unable to parse string \"{text}\" at position {position}"
                ))),
            }
        }
        other => Err(DataError::value(format!(
            "Unable to parse string \"{}\" at position {position}",
            python_str(other)
        ))),
    }
}

/// Result of `pd.to_datetime(value, errors="raise")` for one entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub nat: bool,
    pub date: Date,
    pub midnight: bool,
    pub tz_aware: bool,
}

impl Stamp {
    pub fn nat() -> Self {
        Self {
            nat: true,
            date: Date::new(2000, 1, 1).expect("valid"),
            midnight: false,
            tz_aware: false,
        }
    }
}

/// Parse one value like `pd.to_datetime(series, errors="raise")` does for our inputs.
pub fn pandas_timestamp(value: &PyJson, position: usize) -> Result<Stamp, DataError> {
    let PyJson::Str(raw) = value else {
        if matches!(value, PyJson::Null) {
            return Ok(Stamp::nat());
        }
        return Err(date_parse_error(&python_str(value), position));
    };
    let text = raw.trim();
    if text.eq_ignore_ascii_case("nat") {
        return Ok(Stamp::nat());
    }
    if let Ok(date) = crate::time::parse_py_date(text) {
        return Ok(Stamp {
            nat: false,
            date,
            midnight: true,
            tz_aware: false,
        });
    }
    let stamp =
        crate::time::parse_python_time(text).ok_or_else(|| date_parse_error(text, position))?;
    let tail = text.get(10..).unwrap_or("");
    let tz_aware =
        tail.contains('+') || tail.contains('-') || tail.contains('Z') || tail.contains('z');
    let midnight =
        stamp.hour == 0 && stamp.minute == 0 && stamp.second == 0 && stamp.microsecond == 0;
    Ok(Stamp {
        nat: false,
        date: stamp.date(),
        midnight,
        tz_aware,
    })
}

fn date_parse_error(text: &str, position: usize) -> DataError {
    DataError::other(
        "DateParseError",
        format!("Unknown datetime string format, unable to parse: {text}, at position {position}"),
    )
}

/// Parse a provider date field with `pd.to_datetime(..., errors="coerce").dt.date`:
/// `None` when unparseable (`NaT`).
pub fn coerce_date_iso(value: &PyJson) -> Option<String> {
    match value {
        PyJson::Null => None,
        PyJson::Str(text) => {
            let trimmed = text.trim();
            if trimmed.eq_ignore_ascii_case("nat") {
                return None;
            }
            crate::time::parse_date_prefix(trimmed).map(crate::time::format_date)
        }
        _ => None,
    }
}

/// Provider date cell text after pandas `date` column -> `to_json(date_format="iso")`.
///
/// pandas serializes `datetime.date` values as `YYYY-MM-DDT00:00:00.000`; the raw rows
/// in `_records(frame)` keep exactly that text (while `published_at` parses it back to
/// midnight ISO). Returns `None` for unparseable (`NaT` -> `null`).
pub fn coerce_date_cell(value: &PyJson) -> Option<String> {
    coerce_date_iso(value).map(|date| format!("{date}T00:00:00.000"))
}

/// Whether a provider text token is a plain integer (`12`, `-3`).
pub fn is_integer_token(text: &str) -> bool {
    let body = text.strip_prefix(['+', '-']).unwrap_or(text);
    !body.is_empty() && body.bytes().all(|b| b.is_ascii_digit())
}

/// Deduplicate strings preserving first-seen order (`list(dict.fromkeys(warnings))`).
pub fn dedupe_preserve_order(values: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(values.len());
    for value in values {
        if !out.contains(&value) {
            out.push(value);
        }
    }
    out
}

/// Canonical JSON text for snapshot hashing:
/// `json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"),
/// allow_nan=False)`. Objects are sorted by key (Unicode code-point order); non-finite
/// floats raise `ValueError("Out of range float values are not JSON compliant")`.
pub fn canonical_dumps(value: &PyJson) -> Result<String, DataError> {
    let sorted = canonicalize(value)?;
    Ok(sorted.dumps())
}

fn canonicalize(value: &PyJson) -> Result<PyJson, DataError> {
    match value {
        PyJson::Float(number) => {
            if number.is_finite() {
                Ok(PyJson::Float(*number))
            } else {
                Err(DataError::value(
                    "Out of range float values are not JSON compliant",
                ))
            }
        }
        PyJson::Array(items) => Ok(PyJson::Array(
            items
                .iter()
                .map(canonicalize)
                .collect::<Result<Vec<_>, _>>()?,
        )),
        PyJson::Object(entries) => {
            let mut sorted: Vec<(String, PyJson)> = entries
                .iter()
                .map(|(key, item)| Ok((key.clone(), canonicalize(item)?)))
                .collect::<Result<Vec<_>, DataError>>()?;
            sorted.sort_by(|left, right| left.0.cmp(&right.0));
            Ok(PyJson::Object(sorted))
        }
        other => Ok(other.clone()),
    }
}

/// `hashlib.sha256(text.encode("utf-8")).hexdigest()`.
pub fn sha256_hex(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Python `sorted(set(values))`.
pub fn sorted_unique(mut values: Vec<String>) -> Vec<String> {
    values.sort();
    values.dedup();
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_str_and_truthiness() {
        assert_eq!(python_str(&PyJson::Null), "None");
        assert_eq!(python_str(&PyJson::Bool(true)), "True");
        assert_eq!(python_str(&PyJson::Int(12)), "12");
        assert_eq!(python_str(&PyJson::Float(1.0)), "1.0");
        assert_eq!(python_str(&PyJson::Float(f64::NAN)), "nan");
        assert!(!is_truthy(&PyJson::Str(String::new())));
        assert!(!is_truthy(&PyJson::Int(0)));
        assert!(!is_truthy(&PyJson::Null));
        assert!(is_truthy(&PyJson::Str("x".into())));
    }

    #[test]
    fn float_text_matches_python_float() {
        assert_eq!(parse_python_float_text(" 1.5 "), Some(1.5));
        assert!(parse_python_float_text("nan").unwrap().is_nan());
        assert_eq!(parse_python_float_text("inf"), Some(f64::INFINITY));
        assert_eq!(parse_python_float_text("1_000"), Some(1000.0));
        assert_eq!(parse_python_float_text("abc"), None);
        assert_eq!(parse_python_float_text(""), None);
        assert_eq!(number_value(&PyJson::Str("nan".into())), None);
        assert_eq!(number_value(&PyJson::Str("2.5".into())), Some(2.5));
    }

    #[test]
    fn canonical_json_sorts_keys_and_rejects_nonfinite() {
        let value = py_obj(vec![
            ("b", PyJson::Int(1)),
            ("a", PyJson::Float(1.0)),
            ("c", PyJson::Str("中".into())),
        ]);
        assert_eq!(
            canonical_dumps(&value).unwrap(),
            "{\"a\":1.0,\"b\":1,\"c\":\"中\"}"
        );
        let broken = py_obj(vec![("a", PyJson::Float(f64::NAN))]);
        assert_eq!(
            canonical_dumps(&broken).unwrap_err().message(),
            "Out of range float values are not JSON compliant"
        );
        assert_eq!(sha256_hex("abc").len(), 64);
    }
}
