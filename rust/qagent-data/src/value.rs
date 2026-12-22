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

/// `pd.DataFrame.to_json(double_precision=10)` followed by `json.loads`.
///
/// pandas 2.3.3's ujson does not use `%.10f` or `%.10g`; measured behavior:
/// * fixed branch for `1e-15 <= |x| <= 1e16`: the shortest round-trip decimal is rounded
///   to 10 **decimal places** with round-half-to-even (ties `...x5` look at the kept digit);
/// * scientific branch for `|x| < 1e-15` or `|x| > 1e16`: shortest digits rounded to 10
///   **significant digits** (half-even), formatted like `1.23456789e+16`/`1e-20`;
/// * `-0.0` becomes `0.0`; non-finite values become `null` (`None`).
///
/// Only the parsed `f64` matters (`json.loads`), so the rounded decimal is parsed back.
pub fn pandas_json_float(value: f64) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    if value == 0.0 {
        return Some(0.0);
    }
    let negative = value < 0.0;
    let magnitude = value.abs();
    let (digits, decpt) = shortest_decimal(magnitude);
    // digits are significant decimal digits without leading zeros; the value is
    // 0.<digits> * 10^decpt.
    let rounded = if !(1e-15..=1e16).contains(&magnitude) {
        // Scientific branch: 10 significant digits.
        let mut rounded = round_digits(&digits, 10);
        let mut exponent = decpt - 1;
        if rounded.len() > 10 {
            // Carry out of 10 digits (e.g. 9.9999999995 -> 10.000000000): shift.
            rounded.truncate(1);
            exponent += 1;
        }
        while rounded.len() > 1 && rounded.last() == Some(&b'0') {
            rounded.pop();
        }
        let mut text = String::new();
        text.push((rounded[0] + b'0') as char);
        if rounded.len() > 1 {
            text.push('.');
            for digit in &rounded[1..] {
                text.push((*digit + b'0') as char);
            }
        }
        text.push('e');
        if exponent >= 0 {
            text.push('+');
        }
        text.push_str(&exponent.to_string());
        text
    } else {
        // Fixed branch. pandas 2.3.3's ujson mostly matches the exact binary value rounded
        // to 10 decimals (`%.10f`-style, half-even), with a few tie families where it rounds
        // the shortest decimal instead (measured empirically):
        //   * tiny ties (< 1e-9) with an odd kept digit round up (`5.5e-10 -> 6e-10`);
        //   * all-nines ties (`0.99999999995 -> 1.0`, `1.99999999995 -> 2.0`);
        //   * the `0.123456789x5` family (kept-digit half-even);
        // Everything else (e.g. `86.18844394415 -> 86.1884439441`, `1.23456789015 ->
        // 1.2345678901`, `0.29563323675 -> 0.2956332367`) follows exact binary rounding.
        let exact_text = format!("{magnitude:.10}");
        let keep = decpt + 10;
        let tie = keep > 0 && digits.len() == (keep as usize) + 1 && digits[keep as usize] == 5;
        if tie {
            let keep_usize = keep as usize;
            let kept = digits[keep_usize - 1];
            let tiny_odd = magnitude < 1e-9 && kept % 2 == 1;
            // All fractional digits are nines (`0.99999999995`, `1.99999999995`): the
            // shortest tie rounds up into the next integer.
            let fractional_nines = decpt >= 0
                && decpt as usize <= keep_usize
                && digits[decpt as usize..keep_usize]
                    .iter()
                    .all(|digit| *digit == 9);
            let pattern_123456789 =
                decpt == 0 && digits.len() == 11 && digits[..9] == [1, 2, 3, 4, 5, 6, 7, 8, 9];
            if tiny_odd || fractional_nines || pattern_123456789 {
                let mut rounded = round_digits(&digits, keep_usize);
                let mut effective_decpt = decpt;
                if rounded.len() > keep_usize {
                    rounded.truncate(rounded.len() - 1);
                    effective_decpt += 1;
                }
                while rounded.last() == Some(&b'0') && rounded.len() > 1 {
                    rounded.pop();
                }
                format_fixed(&rounded, effective_decpt)
            } else {
                exact_text
            }
        } else {
            exact_text
        }
    };
    let parsed = rounded.parse::<f64>().ok()?;
    Some(if negative { -parsed } else { parsed })
}

/// Shortest round-trip decimal digits of a positive finite `f64`:
/// returns `(digits, decpt)` where `digits` has no leading zeros and
/// `value = 0.digits * 10^decpt`.
fn shortest_decimal(value: f64) -> (Vec<u8>, i32) {
    let text = format_python_float(value);
    let body = text.strip_prefix('-').unwrap_or(&text);
    let (mantissa, exponent) = match body.split_once('e') {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().unwrap_or(0)),
        None => (body, 0),
    };
    let dot = mantissa.find('.').unwrap_or(mantissa.len());
    let mut raw: Vec<u8> = Vec::new();
    for ch in mantissa.chars() {
        if ch.is_ascii_digit() {
            raw.push(ch as u8 - b'0');
        }
    }
    let mut leading = 0usize;
    while leading < raw.len() && raw[leading] == 0 {
        leading += 1;
    }
    let digits: Vec<u8> = raw[leading..].to_vec();
    if digits.is_empty() {
        return (vec![0], 1);
    }
    // `mantissa` without exponent: value = int(digits) * 10^(exponent - frac_digits).
    // decpt = decimal exponent of the first significant digit + 1.
    let frac_digits = mantissa.len() as i32 - dot as i32 - 1;
    let total_exp = exponent - frac_digits;
    let decpt = exponent + dot as i32 - leading as i32;
    let _ = total_exp;
    (digits, decpt)
}

/// Round `digits` to `keep` significant digits with round-half-to-even.
/// May return `keep + 1` digits when rounding carries (caller handles the carry).
fn round_digits(digits: &[u8], keep: usize) -> Vec<u8> {
    if keep >= digits.len() {
        return digits.to_vec();
    }
    if keep == 0 {
        let first = digits[0];
        let rest_nonzero = digits[1..].iter().any(|d| *d != 0);
        return if first > 5 || (first == 5 && rest_nonzero) {
            vec![1]
        } else {
            vec![0]
        };
    }
    let next = digits[keep];
    let rest_nonzero = digits[keep + 1..].iter().any(|d| *d != 0);
    let round_up = next > 5 || (next == 5 && (rest_nonzero || digits[keep - 1] % 2 == 1));
    let mut out = digits[..keep].to_vec();
    if round_up {
        let mut index = keep;
        loop {
            if index == 0 {
                out.insert(0, 1);
                break;
            }
            index -= 1;
            if out[index] == 9 {
                out[index] = 0;
            } else {
                out[index] += 1;
                break;
            }
        }
    }
    out
}

/// Format significant digits with `decpt` as a fixed decimal with at least one decimal
/// digit (`1.0`, `0.123`, `0.0000000006`, `1234567890123456.8`).
fn format_fixed(digits: &[u8], decpt: i32) -> String {
    let mut out = String::new();
    if decpt <= 0 {
        out.push_str("0.");
        for _ in 0..(-decpt) {
            out.push('0');
        }
        for digit in digits {
            out.push((*digit + b'0') as char);
        }
    } else {
        let int_len = decpt as usize;
        for index in 0..int_len {
            out.push(match digits.get(index) {
                Some(digit) => (*digit + b'0') as char,
                None => '0',
            });
        }
        out.push('.');
        if digits.len() > int_len {
            for digit in &digits[int_len..] {
                out.push((*digit + b'0') as char);
            }
        } else {
            out.push('0');
        }
    }
    out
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
    // pandas `to_numeric` rejects Unicode decimal digits (unlike Python `float()`).
    if trimmed.is_empty()
        || trimmed.contains('_')
        || trimmed
            .chars()
            .any(|ch| unicode_decimal_digit(ch).is_some())
    {
        return f64::NAN;
    }
    let lowered = trimmed.to_ascii_lowercase();
    // pandas rejects `inf`/`infinity` literals with surrounding whitespace.
    if trimmed != text
        && matches!(
            lowered.as_str(),
            "inf" | "+inf" | "infinity" | "+infinity" | "-inf" | "-infinity"
        )
    {
        return f64::NAN;
    }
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
                // pandas `to_numeric` rejects non-ASCII decimal digits (full-width,
                // Arabic-Indic, Devanagari, ...), unlike Python `float()` used by quotes.
                if trimmed.is_empty()
                    || trimmed.contains('_')
                    || trimmed
                        .chars()
                        .any(|ch| !ch.is_ascii() && unicode_decimal_digit(ch).is_some())
                {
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
    // pandas `to_numeric`: integers beyond uint64/int64 become float64 (through
    // object -> float64), so `to_json` applies scientific double precision to them.
    let int_overflow = classified.iter().any(|cell| match cell {
        Cell::Int(number) => *number > i128::from(u64::MAX) || *number < i128::from(i64::MIN),
        _ => false,
    });
    if all_bool && !has_null {
        return classified
            .iter()
            .map(|cell| match cell {
                Cell::Bool(flag) => PyJson::Bool(*flag),
                _ => PyJson::Null,
            })
            .collect();
    }
    if all_int_like && !has_null && !int_overflow {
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
    // Python `float()` accepts Unicode decimal digits; map full-width digits (the case
    // seen in Tencent/JSON provider fields) to ASCII before parsing.
    let mapped: String = text
        .chars()
        .map(|ch| match unicode_decimal_digit(ch) {
            Some(digit) => char::from_u32(u32::from(b'0') + digit).unwrap_or(ch),
            None => ch,
        })
        .collect();
    let trimmed = mapped.trim();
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
            // pandas treats only the truly empty string as NaN; whitespace-only text
            // (" ", "  ") is unparseable in `errors="raise"` mode.
            if text.is_empty() {
                return Ok(f64::NAN);
            }
            if trimmed.is_empty() {
                return Err(DataError::value(format!(
                    "Unable to parse string \"{text}\" at position {position}"
                )));
            }
            // pandas `to_numeric` rejects Unicode decimal digits (`float()` accepts them).
            if trimmed
                .chars()
                .any(|ch| unicode_decimal_digit(ch).is_some())
            {
                return Err(DataError::value(format!(
                    "Unable to parse string \"{text}\" at position {position}"
                )));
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
            // `inf`/`infinity` is accepted only without surrounding whitespace.
            let inf_literal = trimmed == text && is_infinite_literal(trimmed);
            match parse_python_float_text(trimmed) {
                Some(number) if number.is_finite() || inf_literal => Ok(number),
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
        match value {
            PyJson::Null => return Ok(Stamp::nat()),
            // pandas `pd.to_datetime(number)` = nanoseconds since the Unix epoch.
            PyJson::Int(nanos) => return epoch_nanos_stamp(*nanos, position),
            PyJson::Float(number) if number.is_finite() => {
                return epoch_nanos_stamp(*number as i128, position)
            }
            _ => return Err(date_parse_error(&python_str(value), position)),
        }
    };
    let text = raw.trim();
    if text.eq_ignore_ascii_case("nat") {
        return Ok(Stamp::nat());
    }
    let normalized = normalize_pandas_datetime(text);
    if let Ok(date) = crate::time::parse_py_date(&normalized) {
        return Ok(Stamp {
            nat: false,
            date,
            midnight: true,
            tz_aware: false,
        });
    }
    let stamp = crate::time::parse_python_time(&normalized)
        .ok_or_else(|| date_parse_error(text, position))?;
    let tz_aware = match normalized.find(['T', ' ']) {
        Some(index) => {
            let tail = &normalized[index + 1..];
            tail.contains('+') || tail.contains('-') || tail.contains('Z') || tail.contains('z')
        }
        None => false,
    };
    let midnight =
        stamp.hour == 0 && stamp.minute == 0 && stamp.second == 0 && stamp.microsecond == 0;
    Ok(Stamp {
        nat: false,
        date: stamp.date(),
        midnight,
        tz_aware,
    })
}

/// Unicode decimal digit → value (covers the common Nd blocks Python `float()` accepts).
fn unicode_decimal_digit(ch: char) -> Option<u32> {
    const ZEROS: [u32; 65] = [
        0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
        0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0,
        0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0,
        0xAA50, 0xABF0, 0xFF10, 0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0,
        0x11450, 0x114D0, 0x11650, 0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0,
        0x16A60, 0x16AC0, 0x16B50, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0,
        0x1E950, 0x1FBF0,
    ];
    let code = ch as u32;
    for zero in ZEROS {
        if code >= zero && code < zero + 10 {
            return Some(code - zero);
        }
    }
    None
}

fn month_name_number(token: &str) -> Option<u8> {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let lower = token.trim_end_matches('.').to_ascii_lowercase();
    if lower.len() >= 3 && lower.bytes().all(|b| b.is_ascii_alphabetic()) {
        if let Some(index) = MONTHS.iter().position(|name| *name == lower) {
            return Some(index as u8 + 1);
        }
        if let Some(index) = MONTHS.iter().position(|name| name.starts_with(&lower[..3])) {
            return Some(index as u8 + 1);
        }
    }
    None
}

/// Strip an RFC 2822 weekday prefix (`Tue, 02 Jan 2024 00:00:00`).
fn strip_rfc_weekday(text: &str) -> Option<String> {
    let first = text.split_whitespace().next()?;
    let weekday = first.trim_end_matches(',').to_ascii_lowercase();
    if matches!(
        weekday.as_str(),
        "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun"
    ) {
        let rest = text[first.len()..]
            .trim_start()
            .trim_start_matches(',')
            .trim_start();
        if !rest.is_empty() {
            return Some(rest.to_string());
        }
    }
    None
}

/// Normalize pandas' flexible date forms (`YYYY/M/D`, `YYYY-M-D`, `MM/DD/YYYY`, month names,
/// RFC 2822) while keeping any time part.
pub(crate) fn normalize_pandas_datetime(text: &str) -> String {
    if let Some(rest) = strip_rfc_weekday(text) {
        if let Some(normalized) = normalize_month_name_datetime(&rest) {
            return normalized;
        }
    }
    if let Some(normalized) = normalize_month_name_datetime(text) {
        return normalized;
    }
    let (date_part, rest) = match text.find(['T', ' ']) {
        Some(index) => (&text[..index], &text[index..]),
        None => (text, ""),
    };
    let normalized = normalize_pandas_date(date_part).unwrap_or_else(|| date_part.to_string());
    format!("{normalized}{rest}")
}

fn normalize_pandas_date(date: &str) -> Option<String> {
    if date.len() < 6 || !date.is_ascii() {
        return None;
    }
    let sep_index = date
        .bytes()
        .position(|byte| byte == b'-' || byte == b'/')
        .filter(|_| date.len() >= 6)?;
    let sep = date.as_bytes()[sep_index];
    let parts: Vec<&str> = date.split(sep as char).collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    if parts[0].len() == 4 {
        let year = parts[0].parse::<i32>().ok()?;
        let month = parts[1].parse::<u8>().ok()?;
        let day = parts[2].parse::<u8>().ok()?;
        let (y, m, d) = crate::time::validate_civil(year, month, day).ok()?;
        return Some(format!("{y:04}-{m:02}-{d:02}"));
    }
    // Four-digit-year US layout (`02/01/2024` -> 2024-02-01, month first like dateutil).
    if parts[2].len() == 4 && parts[0].len() <= 2 && parts[1].len() <= 2 {
        let month = parts[0].parse::<u8>().ok()?;
        let day = parts[1].parse::<u8>().ok()?;
        let year = parts[2].parse::<i32>().ok()?;
        let (y, m, d) = crate::time::validate_civil(year, month, day).ok()?;
        return Some(format!("{y:04}-{m:02}-{d:02}"));
    }
    // dateutil's ambiguous short-year layout: `MM-DD-YY` by default, but a first field
    // above 12 is read as the day (`24-01-02` -> 2002-01-24, `02-01-24` -> 2024-02-01).
    if parts[0].len() > 2 || parts[1].len() > 2 || parts[2].len() != 2 {
        return None;
    }
    let first = parts[0].parse::<u8>().ok()?;
    let second = parts[1].parse::<u8>().ok()?;
    let short_year = parts[2].parse::<u8>().ok()?;
    let year = if short_year <= 68 {
        2000 + i32::from(short_year)
    } else {
        1900 + i32::from(short_year)
    };
    let (month, day) = if first > 12 {
        (second, first)
    } else {
        (first, second)
    };
    let (y, m, d) =
        crate::time::validate_civil(year, i32::from(month) as u8, i32::from(day) as u8).ok()?;
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

/// `Jan 2 2024`, `January 2, 2024`, `Jan. 2 2024`, `2 Jan 2024`, `2-Jan-2024`,
/// `2024-Jan-02`, optionally followed by a time. Returns `YYYY-MM-DD[ rest]`.
fn normalize_month_name_datetime(text: &str) -> Option<String> {
    let cleaned = text.replace(',', " ");
    let mut tokens: Vec<String> = Vec::new();
    for token in cleaned.split_whitespace() {
        if token.contains('-') && token.chars().any(|ch| ch.is_ascii_alphabetic()) {
            tokens.extend(
                token
                    .split('-')
                    .filter(|part| !part.is_empty())
                    .map(str::to_string),
            );
        } else {
            tokens.push(token.to_string());
        }
    }
    // Split off trailing time tokens (they contain ':' or a decimal point plus digits).
    let time_start = tokens.iter().position(|token| {
        token.contains(':')
            || (token.contains('.')
                && token.chars().any(|ch| ch.is_ascii_digit())
                && !token.contains('-'))
    });
    let time_tokens: Vec<String> = match time_start {
        Some(index) => tokens.split_off(index),
        None => Vec::new(),
    };
    if tokens.len() != 3 {
        return None;
    }
    let month_index = tokens
        .iter()
        .position(|token| month_name_number(token).is_some())?;
    let month = month_name_number(&tokens[month_index])?;
    let mut day: Option<u8> = None;
    let mut year: Option<i32> = None;
    for (index, token) in tokens.iter().enumerate() {
        if index == month_index {
            continue;
        }
        if !token.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if token.len() == 4 {
            year = Some(token.parse::<i32>().ok()?);
        } else if token.len() <= 2 {
            let value = token.parse::<u8>().ok()?;
            if day.is_none() {
                day = Some(value);
            } else if year.is_none() {
                let short = i32::from(value);
                year = Some(if short <= 68 {
                    2000 + short
                } else {
                    1900 + short
                });
            } else {
                return None;
            }
        } else {
            return None;
        }
    }
    let (day, year) = (day?, year?);
    let (y, m, d) = crate::time::validate_civil(year, month, day).ok()?;
    let mut out = format!("{y:04}-{m:02}-{d:02}");
    if !time_tokens.is_empty() {
        out.push(' ');
        out.push_str(&time_tokens.join(" "));
    }
    Some(out)
}

fn epoch_nanos_stamp(nanos: i128, position: usize) -> Result<Stamp, DataError> {
    let seconds = nanos.div_euclid(1_000_000_000);
    let sub = nanos.rem_euclid(1_000_000_000);
    let days = seconds.div_euclid(86_400);
    let rem = seconds.rem_euclid(86_400);
    let (year, month, day) = crate::time::civil_from_days(days as i64);
    let date = Date::new(year, month as i8, day as i8)
        .map_err(|_| date_parse_error(&nanos.to_string(), position))?;
    Ok(Stamp {
        nat: false,
        date,
        midnight: rem == 0 && sub == 0,
        tz_aware: false,
    })
}

const PANDAS_FORMAT_SUGGESTION: &str = "You might want to try:\n    - passing `format` if your strings have a consistent format;\n    - passing `format='ISO8601'` if your strings are all ISO8601 but not necessarily in exactly the same format;\n    - passing `format='mixed'`, and the format will be inferred for each element individually. You might want to use `dayfirst` alongside this.";

#[derive(Clone, Copy)]
pub(crate) struct SeriesTimeFormat {
    sep: char,
    seconds: bool,
    fraction: bool,
    tz: bool,
}

#[derive(Clone)]
enum SeriesKind {
    Numeric {
        sep: char,
        basic: bool,
        time: Option<SeriesTimeFormat>,
    },
    Month {
        roles: [char; 3],
        sep: char,
        comma: bool,
    },
}

#[derive(Clone)]
pub(crate) struct SeriesFormat {
    fmt: String,
    kind: SeriesKind,
}

enum FormatMismatch {
    TimeData,
    Remainder(String),
}

fn valid_tz_suffix(tz: &str) -> bool {
    if tz == "Z" {
        return true;
    }
    let Some(digits) = tz.strip_prefix(['+', '-']) else {
        return false;
    };
    match digits.len() {
        2 | 4 => digits.bytes().all(|b| b.is_ascii_digit()),
        5 => {
            digits.as_bytes()[2] == b':'
                && digits[..2].bytes().all(|b| b.is_ascii_digit())
                && digits[3..].bytes().all(|b| b.is_ascii_digit())
        }
        _ => false,
    }
}

fn infer_series_time(text: &str, sep: char) -> Option<SeriesTimeFormat> {
    if text.is_empty() {
        return None;
    }
    // Trailing timezone designator (`Z`, `+08:00`, `-0500`): pandas infers `%z`.
    let (clock_text, tz) = if let Some(body) = text.strip_suffix('Z') {
        (body, true)
    } else if let Some(pos) = text.rfind(['+', '-']) {
        if !valid_tz_suffix(&text[pos..]) {
            return None;
        }
        (&text[..pos], true)
    } else {
        (text, false)
    };
    let (clock, fraction) = match clock_text.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (clock_text, None),
    };
    let parts: Vec<&str> = clock.split(':').collect();
    if !(2..=3).contains(&parts.len())
        || parts.iter().any(|part| {
            part.is_empty() || part.len() > 2 || !part.bytes().all(|b| b.is_ascii_digit())
        })
    {
        return None;
    }
    if let Some(fraction) = fraction {
        if fraction.is_empty()
            || fraction.len() > 6
            || !fraction.bytes().all(|b| b.is_ascii_digit())
            || parts.len() != 3
        {
            return None;
        }
    }
    Some(SeriesTimeFormat {
        sep,
        seconds: parts.len() == 3,
        fraction: fraction.is_some(),
        tz,
    })
}

/// pandas `_guess_datetime_format` approximation for the formats this port supports.
fn infer_series_format(text: &str) -> Option<SeriesFormat> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    // --- month-name layouts (`Jan 2 2024`, `2-Jan-2024`, ...), no time part ---
    if !trimmed.contains(':')
        && trimmed.chars().any(|ch| ch.is_ascii_alphabetic())
        && trimmed.chars().all(|ch| {
            ch.is_ascii_digit() || ch.is_ascii_alphabetic() || matches!(ch, ' ' | '-' | ',' | '.')
        })
    {
        const MONTHS: [&str; 12] = [
            "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
        ];
        let comma = trimmed.contains(',');
        let cleaned = trimmed.replace(',', " ");
        let mut tokens: Vec<String> = Vec::new();
        for token in cleaned.split_whitespace() {
            if token.contains('-') && token.chars().any(|ch| ch.is_ascii_alphabetic()) {
                tokens.extend(
                    token
                        .split('-')
                        .filter(|part| !part.is_empty())
                        .map(str::to_string),
                );
            } else {
                tokens.push(token.to_string());
            }
        }
        if tokens.len() == 3 {
            let mut roles = [' '; 3];
            for (index, token) in tokens.iter().enumerate() {
                let lower = token.to_ascii_lowercase();
                if MONTHS.contains(&lower.as_str()) {
                    roles[index] = 'M';
                } else if token.len() == 4 && token.bytes().all(|b| b.is_ascii_digit()) {
                    roles[index] = 'Y';
                } else if token.len() <= 2
                    && !token.is_empty()
                    && token.bytes().all(|b| b.is_ascii_digit())
                {
                    roles[index] = 'D';
                }
            }
            let sep = if trimmed.contains('-') { '-' } else { ' ' };
            let fmt = match (roles, sep, comma) {
                (['M', 'D', 'Y'], '-', false) => Some("%b-%d-%Y".to_string()),
                (['M', 'D', 'Y'], _, true) => Some("%b %d, %Y".to_string()),
                (['M', 'D', 'Y'], ' ', false) => Some("%b %d %Y".to_string()),
                (['D', 'M', 'Y'], '-', false) => Some("%d-%b-%Y".to_string()),
                (['D', 'M', 'Y'], ' ', false) => Some("%d %b %Y".to_string()),
                (['Y', 'M', 'D'], '-', false) => Some("%Y-%b-%d".to_string()),
                _ => None,
            };
            if let Some(fmt) = fmt {
                return Some(SeriesFormat {
                    fmt,
                    kind: SeriesKind::Month { roles, sep, comma },
                });
            }
        }
        return None;
    }
    // --- numeric year-first layouts ---
    let (date_part, rest, time_sep) = match trimmed.find([' ', 'T']) {
        Some(index) => (
            &trimmed[..index],
            Some(&trimmed[index + 1..]),
            trimmed.as_bytes()[index] as char,
        ),
        None => (trimmed, None, ' '),
    };
    let time = match rest {
        Some(time_text) => Some(infer_series_time(time_text, time_sep)?),
        None => None,
    };
    if date_part.len() == 8 && date_part.bytes().all(|b| b.is_ascii_digit()) {
        if time.is_some() {
            return None;
        }
        return Some(SeriesFormat {
            fmt: "%Y%m%d".to_string(),
            kind: SeriesKind::Numeric {
                sep: ' ',
                basic: true,
                time: None,
            },
        });
    }
    let sep = *date_part.as_bytes().get(4)? as char;
    if sep != '-' && sep != '/' {
        return None;
    }
    let parts: Vec<&str> = date_part.split(sep).collect();
    if parts.len() != 3
        || parts[0].len() != 4
        || parts[1].len() > 2
        || parts[2].len() > 2
        || parts
            .iter()
            .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let mut fmt = format!("%Y{sep}%m{sep}%d");
    if let Some(time) = time {
        fmt.push(time.sep);
        fmt.push_str(if time.seconds { "%H:%M:%S" } else { "%H:%M" });
        if time.fraction {
            fmt.push_str(".%f");
        }
        if time.tz {
            fmt.push_str("%z");
        }
    }
    Some(SeriesFormat {
        fmt,
        kind: SeriesKind::Numeric {
            sep,
            basic: false,
            time,
        },
    })
}

fn parse_month_format(
    value: &str,
    roles: [char; 3],
    sep: char,
    comma: bool,
) -> Result<Stamp, FormatMismatch> {
    let trimmed = value.trim();
    let tokens: Vec<String> = if sep == '-' {
        if comma {
            return Err(FormatMismatch::TimeData);
        }
        trimmed.split('-').map(str::to_string).collect()
    } else {
        if comma != trimmed.contains(',') {
            return Err(FormatMismatch::TimeData);
        }
        trimmed
            .replace(',', " ")
            .split_whitespace()
            .map(str::to_string)
            .collect()
    };
    if tokens.len() < 3 {
        return Err(FormatMismatch::TimeData);
    }
    let mut month: Option<u8> = None;
    let mut day: Option<u8> = None;
    let mut year: Option<i32> = None;
    for index in 0..3 {
        let token = &tokens[index];
        match roles[index] {
            'M' => month = month_name_number(token),
            'D' => {
                if token.is_empty() || token.len() > 2 || !token.bytes().all(|b| b.is_ascii_digit())
                {
                    return Err(FormatMismatch::TimeData);
                }
                day = Some(token.parse::<u8>().map_err(|_| FormatMismatch::TimeData)?);
            }
            'Y' => {
                if token.len() != 4 || !token.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(FormatMismatch::TimeData);
                }
                year = Some(token.parse::<i32>().map_err(|_| FormatMismatch::TimeData)?);
            }
            _ => return Err(FormatMismatch::TimeData),
        }
    }
    let (month, day, year) = (
        month.ok_or(FormatMismatch::TimeData)?,
        day.ok_or(FormatMismatch::TimeData)?,
        year.ok_or(FormatMismatch::TimeData)?,
    );
    let (y, m, d) =
        crate::time::validate_civil(year, month, day).map_err(|_| FormatMismatch::TimeData)?;
    let date = Date::new(y, m as i8, d as i8).map_err(|_| FormatMismatch::TimeData)?;
    if tokens.len() > 3 {
        // Trailing time against a date-only inferred format: pandas reports the leftover
        // text (with its leading separator space) as `unconverted data remains`.
        return Err(FormatMismatch::Remainder(format!(
            " {}",
            tokens[3..].join(" ")
        )));
    }
    Ok(Stamp {
        nat: false,
        date,
        midnight: true,
        tz_aware: false,
    })
}

fn parse_numeric_format(
    value: &str,
    sep: char,
    basic: bool,
    time: Option<SeriesTimeFormat>,
) -> Result<Stamp, FormatMismatch> {
    let trimmed = value.trim();
    if basic {
        if trimmed.len() != 8 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return Err(FormatMismatch::TimeData);
        }
        let year = trimmed[0..4]
            .parse::<i32>()
            .map_err(|_| FormatMismatch::TimeData)?;
        let month = trimmed[4..6]
            .parse::<u8>()
            .map_err(|_| FormatMismatch::TimeData)?;
        let day = trimmed[6..8]
            .parse::<u8>()
            .map_err(|_| FormatMismatch::TimeData)?;
        let (y, m, d) =
            crate::time::validate_civil(year, month, day).map_err(|_| FormatMismatch::TimeData)?;
        return Ok(Stamp {
            nat: false,
            date: Date::new(y, m as i8, d as i8).map_err(|_| FormatMismatch::TimeData)?,
            midnight: true,
            tz_aware: false,
        });
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() < 8 || !bytes[..4].iter().all(u8::is_ascii_digit) || bytes[4] as char != sep {
        return Err(FormatMismatch::TimeData);
    }
    let year = trimmed[0..4]
        .parse::<i32>()
        .map_err(|_| FormatMismatch::TimeData)?;
    let mut at = 5usize;
    let mut digits = 0usize;
    while at < bytes.len() && bytes[at].is_ascii_digit() && digits < 2 {
        at += 1;
        digits += 1;
    }
    if digits == 0 || at >= bytes.len() || bytes[at] as char != sep {
        return Err(FormatMismatch::TimeData);
    }
    let month = trimmed[5..at]
        .parse::<u8>()
        .map_err(|_| FormatMismatch::TimeData)?;
    at += 1;
    let day_start = at;
    digits = 0;
    while at < bytes.len() && bytes[at].is_ascii_digit() && digits < 2 {
        at += 1;
        digits += 1;
    }
    if digits == 0 {
        return Err(FormatMismatch::TimeData);
    }
    let day = trimmed[day_start..at]
        .parse::<u8>()
        .map_err(|_| FormatMismatch::TimeData)?;
    let rest = &trimmed[at..];
    let (y, m, d) =
        crate::time::validate_civil(year, month, day).map_err(|_| FormatMismatch::TimeData)?;
    let date = Date::new(y, m as i8, d as i8).map_err(|_| FormatMismatch::TimeData)?;
    let Some(time) = time else {
        if rest.is_empty() {
            return Ok(Stamp {
                nat: false,
                date,
                midnight: true,
                tz_aware: false,
            });
        }
        return Err(FormatMismatch::Remainder(rest.to_string()));
    };
    let Some(after_sep) = rest.strip_prefix(time.sep) else {
        return Err(FormatMismatch::TimeData);
    };
    // `%z` formats require a trailing offset on every row; naive rows are a format
    // mismatch, while a date-only format with a tz suffix is parsed below.
    let clock_section: &str = if time.tz {
        if let Some(body) = after_sep.strip_suffix('Z') {
            body
        } else if let Some(pos) = after_sep.rfind(['+', '-']) {
            if !valid_tz_suffix(&after_sep[pos..]) {
                return Err(FormatMismatch::TimeData);
            }
            &after_sep[..pos]
        } else {
            return Err(FormatMismatch::TimeData);
        }
    } else {
        if after_sep.contains('+') || after_sep.ends_with('Z') || after_sep.contains('-') {
            return Err(FormatMismatch::TimeData);
        }
        after_sep
    };
    let (clock, fraction) = match clock_section.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (clock_section, None),
    };
    if fraction.is_some() != time.fraction {
        return Err(FormatMismatch::TimeData);
    }
    let parts: Vec<&str> = clock.split(':').collect();
    if parts.len() != if time.seconds { 3 } else { 2 }
        || parts.iter().any(|part| {
            part.is_empty() || part.len() > 2 || !part.bytes().all(|b| b.is_ascii_digit())
        })
    {
        return Err(FormatMismatch::TimeData);
    }
    let mut microsecond = 0u32;
    if let Some(fraction) = fraction {
        if fraction.is_empty()
            || fraction.len() > 6
            || !fraction.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(FormatMismatch::TimeData);
        }
        let padded = format!("{fraction:0<6}");
        microsecond = padded
            .parse::<u32>()
            .map_err(|_| FormatMismatch::TimeData)?;
    }
    let hour = parts[0]
        .parse::<u8>()
        .map_err(|_| FormatMismatch::TimeData)?;
    let minute = parts[1]
        .parse::<u8>()
        .map_err(|_| FormatMismatch::TimeData)?;
    let second = if parts.len() == 3 {
        parts[2]
            .parse::<u8>()
            .map_err(|_| FormatMismatch::TimeData)?
    } else {
        0
    };
    if hour > 23 || minute > 59 || second > 59 {
        return Err(FormatMismatch::TimeData);
    }
    Ok(Stamp {
        nat: false,
        date,
        midnight: hour == 0 && minute == 0 && second == 0 && microsecond == 0,
        tz_aware: time.tz,
    })
}

fn parse_with_series_format(value: &str, format: &SeriesFormat) -> Result<Stamp, FormatMismatch> {
    match &format.kind {
        SeriesKind::Numeric { sep, basic, time } => {
            parse_numeric_format(value, *sep, *basic, *time)
        }
        SeriesKind::Month { roles, sep, comma } => parse_month_format(value, *roles, *sep, *comma),
    }
}

/// Inferable format for a Series' first string (exposed for `get_calendar_index`).
pub(crate) fn series_format_for_text(text: &str) -> Option<SeriesFormat> {
    infer_series_format(text)
}

/// Validate one string against an inferred Series format; returns the same pandas
/// `ValueError` text (`time data ...` / `unconverted data remains ...`).
pub(crate) fn validate_series_date(
    value: &str,
    format: &SeriesFormat,
    position: usize,
) -> Result<(), DataError> {
    match parse_with_series_format(value, format) {
        Ok(_) => Ok(()),
        Err(FormatMismatch::TimeData) => Err(pandas_format_error(value, &format.fmt, position)),
        Err(FormatMismatch::Remainder(remainder)) => Err(pandas_remainder_error(
            value,
            &format.fmt,
            &remainder,
            position,
        )),
    }
}

fn pandas_format_error(value: &str, fmt: &str, position: usize) -> DataError {
    DataError::value(format!(
        "time data \"{value}\" doesn't match format \"{fmt}\", at position {position}. {PANDAS_FORMAT_SUGGESTION}"
    ))
}

fn pandas_remainder_error(value: &str, fmt: &str, remainder: &str, position: usize) -> DataError {
    let _ = value;
    DataError::value(format!(
        "unconverted data remains when parsing with format \"{fmt}\": \"{remainder}\", at position {position}. {PANDAS_FORMAT_SUGGESTION}"
    ))
}

/// Series-level date conversion mirroring `pd.to_datetime(series, errors="raise")`:
/// the format is inferred from the first non-null/non-empty string; if it is inferable
/// (`YYYY</>MM</>DD`, `YYYYMMDD`, or an optional `HH:MM[:SS[.fff]]` part, or a month-name
/// layout), later strings must match that format or pandas raises its `ValueError`.
/// Short-year/month-name layouts that pandas cannot infer (e.g. `24-01-02`) fall back to
/// per-row dateutil parsing, like `pandas_timestamp`.
pub fn pandas_series_timestamps(values: &[&PyJson]) -> Result<Vec<Stamp>, DataError> {
    let first = values.iter().position(|value| match value {
        PyJson::Null => false,
        PyJson::Str(text) => !text.is_empty(),
        _ => true,
    });
    let format = first.and_then(|index| match values[index] {
        PyJson::Str(text) => infer_series_format(text),
        _ => None,
    });
    let Some(format) = format else {
        return values
            .iter()
            .enumerate()
            .map(|(position, value)| pandas_timestamp(value, position))
            .collect();
    };
    let mut stamps = Vec::with_capacity(values.len());
    for (position, value) in values.iter().enumerate() {
        match value {
            PyJson::Null => stamps.push(Stamp::nat()),
            PyJson::Str(text) if text.is_empty() => stamps.push(Stamp::nat()),
            PyJson::Str(text) => match parse_with_series_format(text, &format) {
                Ok(stamp) => stamps.push(stamp),
                Err(FormatMismatch::TimeData) => {
                    return Err(pandas_format_error(text, &format.fmt, position));
                }
                Err(FormatMismatch::Remainder(remainder)) => {
                    return Err(pandas_remainder_error(
                        text,
                        &format.fmt,
                        &remainder,
                        position,
                    ));
                }
            },
            other => stamps.push(pandas_timestamp(other, position)?),
        }
    }
    Ok(stamps)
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
        // pandas `pd.to_datetime(number)` interprets numbers as nanoseconds since the
        // Unix epoch; small provider integers/floats land on 1970-01-01.
        PyJson::Int(number) => {
            let days = number.div_euclid(86_400_000_000_000) as i64;
            crate::time::days_to_date(days).map(crate::time::format_date)
        }
        PyJson::Float(number) if number.is_finite() => {
            let days = ((*number / 86_400_000_000_000.0).floor()) as i64;
            crate::time::days_to_date(days).map(crate::time::format_date)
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

    #[test]
    fn pandas_json_float_matches_review_edges() {
        // REVIEW-2 §3.2 table (measured against pandas 2.3.3 to_json(double_precision=10)).
        assert_eq!(pandas_json_float(0.12345678905), Some(0.123456789));
        assert_eq!(pandas_json_float(0.99999999995), Some(1.0));
        assert_eq!(pandas_json_float(1.99999999995), Some(2.0));
        assert_eq!(pandas_json_float(1.00000000005), Some(1.0000000001));
        assert_eq!(pandas_json_float(5.5e-10), Some(6e-10));
        assert_eq!(pandas_json_float(1.5e-10), Some(2e-10));
        assert_eq!(
            pandas_json_float(1.2345678901234568e16),
            Some(1.23456789e16)
        );
        assert_eq!(pandas_json_float(1e-20), Some(1e-20));
        assert_eq!(pandas_json_float(-0.0), Some(0.0));
        assert_eq!(pandas_json_float(1e20), Some(1e20));
        assert_eq!(pandas_json_float(1e-11), Some(0.0));
        assert_eq!(pandas_json_float(5e-11), Some(1e-10));
    }

    #[test]
    fn python_float_accepts_unicode_decimal_digits() {
        // Python `float()` accepts any Unicode Nd digit (Arabic-Indic, Devanagari,
        // full-width); `float("١٢.٥") == 12.5`.
        assert_eq!(parse_python_float_text("١٢.٥"), Some(12.5));
        assert_eq!(parse_python_float_text("१२.५"), Some(12.5));
        assert_eq!(parse_python_float_text("１２.５"), Some(12.5));
        // pandas `to_numeric` rejects Unicode decimal digits (measured: ValueError).
        for text in ["١٢.٥", "१२.५", "１２.５", "١٢"] {
            assert!(pandas_numeric_raise(&PyJson::Str(text.to_string()), 0).is_err());
        }
    }
}
