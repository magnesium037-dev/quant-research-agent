//! `validate(value, schema, path="arguments")` from `agent.py`.
//!
//! The JSON-schema subset and the error text are exact: type checks exclude Python
//! `bool` from `integer`/`number`, object keys are checked as sets before recursing in
//! input order, array items are validated with the same path, strings use code-point
//! lengths, `pattern` is a full match, `format: date` uses `date.fromisoformat` error
//! texts, and numbers require `math.isfinite` plus inclusive bounds.

use regex::Regex;
use serde_json::Value;

use qagent_memory::pyvalue::py_eq;

use crate::error::AgentError;
use crate::tools::text_schema_value;
use crate::value::{char_len, py_type_name};

/// `text_schema(maximum=1000)`.
pub fn text_schema(maximum: usize) -> Value {
    text_schema_value(maximum)
}

fn full_match(pattern: &str, value: &str) -> bool {
    // `re.fullmatch(pattern, value)`: the whole string must match. Anchoring with \A..\z
    // avoids `$`-before-trailing-newline differences.
    match Regex::new(&format!(r"\A(?:{pattern})\z")) {
        Ok(regex) => regex.is_match(value),
        Err(_) => false,
    }
}

fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// `date.fromisoformat(value)` for `YYYY-MM-DD`, with CPython's `ValueError` messages.
fn validate_date(value: &str, path: &str) -> Result<(), AgentError> {
    if !full_match(r"\d{4}-\d{2}-\d{2}", value) {
        return Err(AgentError::value(format!("{path}: expected YYYY-MM-DD")));
    }
    // Python's regex `\d` matches Unicode digits, then `date.fromisoformat` rejects any
    // non-ASCII form with `Invalid isoformat string: ...`. Never slice bytes before this.
    if !value.is_ascii() {
        return Err(AgentError::value(format!(
            "Invalid isoformat string: {}",
            qagent_memory::pyvalue::py_repr_str(value)
        )));
    }
    let year: i32 = value[0..4].parse().unwrap_or(0);
    let month: i32 = value[5..7].parse().unwrap_or(0);
    let day: i32 = value[8..10].parse().unwrap_or(0);
    if !(1..=9999).contains(&year) {
        return Err(AgentError::value(format!("year {year} is out of range")));
    }
    if !(1..=12).contains(&month) {
        return Err(AgentError::value("month must be in 1..12"));
    }
    if day < 1 || day > days_in_month(year, month) {
        return Err(AgentError::value("day is out of range for month"));
    }
    Ok(())
}

/// Python `type(value) in (int, float)` (bools excluded).
fn is_number(value: &Value) -> bool {
    matches!(value, Value::Number(_))
}

/// Python `type(value) is int` (bools and floats excluded); arbitrary-size JSON integers
/// count, `-0` is an int zero.
fn is_integer(value: &Value) -> bool {
    match value {
        Value::Number(number) => qagent_memory::pyvalue::int_text(number).is_some(),
        _ => false,
    }
}

/// Python `math.isfinite(value)` on a JSON number: huge integers raise
/// `OverflowError: int too large to convert to float`; float tokens parse to f64.
fn number_finite(value: &Value) -> Result<f64, AgentError> {
    let Value::Number(number) = value else {
        return Ok(f64::NAN);
    };
    let raw = number.to_string();
    let parsed: f64 = raw.parse().unwrap_or(f64::NAN);
    if is_integer(value) {
        if !parsed.is_finite() {
            return Err(AgentError::exception(
                "OverflowError",
                "int too large to convert to float",
            ));
        }
        return Ok(parsed);
    }
    Ok(parsed)
}

fn number_in_bounds(value: &Value, schema: &Value, path: &str) -> Result<(), AgentError> {
    let finite = number_finite(value)?;
    let minimum = schema.get("minimum").and_then(Value::as_f64);
    let maximum = schema.get("maximum").and_then(Value::as_f64);
    // Python compares ints to ints exactly; bounds here are small (<= 1e10) and finite, so
    // the f64 comparison is exact for the representable values at the boundary except for
    // huge ints, which already raised OverflowError above.
    let out_of_range = !finite.is_finite()
        || minimum.is_some_and(|min| finite < min)
        || maximum.is_some_and(|max| finite > max);
    if out_of_range {
        return Err(AgentError::value(format!("{path}: number out of range")));
    }
    Ok(())
}

/// `validate(value, schema, path="arguments")`.
pub fn validate(value: &Value, schema: &Value, path: &str) -> Result<(), AgentError> {
    let kind = schema
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("object");
    let valid = match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => is_integer(value),
        "number" => is_number(value),
        _ => false,
    };
    if !valid {
        return Err(AgentError::value(format!("{path}: expected {kind}")));
    }
    if let Some(choices) = schema.get("enum").and_then(Value::as_array) {
        if !choices.iter().any(|choice| py_eq(choice, value)) {
            return Err(AgentError::value(format!("{path}: invalid choice")));
        }
    }
    match kind {
        "object" => {
            let props = schema
                .get("properties")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let required: Vec<&str> = schema
                .get("required")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let value_map = value.as_object().expect("object checked");
            let has_unknown = value_map.keys().any(|key| !props.contains_key(key));
            let missing_required = required.iter().any(|key| !value_map.contains_key(*key));
            if has_unknown || missing_required {
                return Err(AgentError::value(format!(
                    "{path}: unknown or missing properties"
                )));
            }
            for (key, item) in value_map {
                let child_path = format!("{path}.{key}");
                validate(item, &props[key], &child_path)?;
            }
        }
        "array" => {
            let items = value.as_array().expect("array checked");
            let min_items = schema.get("minItems").and_then(Value::as_u64).unwrap_or(0) as usize;
            let max_items = schema.get("maxItems").and_then(Value::as_u64).unwrap_or(50) as usize;
            if !(min_items..=max_items).contains(&items.len()) {
                return Err(AgentError::value(format!(
                    "{path}: array length out of range"
                )));
            }
            let item_schema = schema.get("items").cloned().unwrap_or(Value::Null);
            for item in items {
                validate(item, &item_schema, path)?;
            }
            if schema.get("uniqueItems").and_then(Value::as_bool) == Some(true) {
                // Python `set(value)`: unhashable JSON containers raise TypeError.
                for item in items {
                    if item.is_array() || item.is_object() {
                        return Err(AgentError::exception(
                            "TypeError",
                            format!("unhashable type: '{}'", py_type_name(item)),
                        ));
                    }
                }
                for (index, item) in items.iter().enumerate() {
                    if items[..index].iter().any(|other| py_eq(other, item)) {
                        return Err(AgentError::value(format!("{path}: duplicate items")));
                    }
                }
            }
        }
        "string" => {
            let text = value.as_str().expect("string checked");
            let min_length = schema.get("minLength").and_then(Value::as_u64).unwrap_or(0) as usize;
            let max_length = schema
                .get("maxLength")
                .and_then(Value::as_u64)
                .unwrap_or(2000) as usize;
            let length = char_len(text);
            if !(min_length..=max_length).contains(&length) {
                return Err(AgentError::value(format!(
                    "{path}: text length out of range"
                )));
            }
            if let Some(pattern) = schema.get("pattern").and_then(Value::as_str) {
                if !full_match(pattern, text) {
                    return Err(AgentError::value(format!("{path}: invalid symbol")));
                }
            }
            if schema.get("format").and_then(Value::as_str) == Some("date") {
                validate_date(text, path)?;
            }
        }
        _ => number_in_bounds(value, schema, path)?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{definition, tools};
    use serde_json::json;

    #[test]
    fn schema_rejects_nan_bool_and_dates() {
        // JSON cannot carry NaN; `1e999` is the in-band infinity token.
        let nan: Value = serde_json::from_str("1e999").unwrap();
        assert_eq!(
            validate(&nan, &json!({"type": "number"}), "arguments")
                .unwrap_err()
                .message,
            "arguments: number out of range"
        );
        assert_eq!(
            validate(&json!(true), &json!({"type": "integer"}), "arguments")
                .unwrap_err()
                .message,
            "arguments: expected integer"
        );
        for (date, message) in [
            ("2024-02-30", "day is out of range for month"),
            ("2024-13-01", "month must be in 1..12"),
            ("0000-01-01", "year 0 is out of range"),
            ("2024-2-3", "arguments: expected YYYY-MM-DD"),
        ] {
            assert_eq!(
                validate(
                    &json!(date),
                    &json!({"type": "string", "format": "date"}),
                    "arguments"
                )
                .unwrap_err()
                .message,
                message
            );
        }
        assert!(validate(
            &json!("2024-02-29"),
            &json!({"type": "string", "format": "date"}),
            "arguments"
        )
        .is_ok());
    }

    #[test]
    fn object_unknown_missing_and_order() {
        let tool = tools()
            .into_iter()
            .find(|t| t.pointer("/function/name").and_then(Value::as_str) == Some("get_quotes"))
            .unwrap();
        let schema = tool.pointer("/function/parameters").unwrap();
        let err = validate(&json!({"symbols": []}), schema, "arguments").unwrap_err();
        assert_eq!(err.message, "arguments.symbols: array length out of range");
        let err = validate(
            &json!({"symbols": ["510300", "510300"]}),
            schema,
            "arguments",
        )
        .unwrap_err();
        assert_eq!(err.message, "arguments.symbols: duplicate items");
        let err = validate(
            &json!({"symbols": ["510300", "510500"], "x": 1}),
            schema,
            "arguments",
        )
        .unwrap_err();
        assert_eq!(err.message, "arguments: unknown or missing properties");
        let err = validate(
            &json!({"symbols": ["51030x", "510500"]}),
            schema,
            "arguments",
        )
        .unwrap_err();
        assert_eq!(err.message, "arguments.symbols: invalid symbol");
        let err = validate(&json!({"x": 1}), schema, "arguments").unwrap_err();
        assert_eq!(err.message, "arguments: unknown or missing properties");
        // Key order in the source object determines which nested error is reported first.
        let err = validate(&json!({"symbols": 5, "unknown": 1}), schema, "arguments").unwrap_err();
        assert_eq!(err.message, "arguments: unknown or missing properties");
        let tool = definition(
            "t",
            "d",
            json!({"a": {"type": "string"}, "b": {"type": "integer"}}),
            &[],
        );
        let schema = tool.pointer("/function/parameters").unwrap();
        let err = validate(&json!({"b": "x", "a": 5}), schema, "arguments").unwrap_err();
        assert_eq!(err.message, "arguments.b: expected integer");
    }

    #[test]
    fn enum_uses_python_equality_and_date_format() {
        let schema = json!({"type": "integer", "enum": [20, 60, 120]});
        assert!(validate(&json!(20), &schema, "arguments").is_ok());
        assert!(validate(&json!(21), &schema, "arguments").is_err());
        // Python `True == 1` in an enum check is unreachable for integer kind (bool is not int).
        let schema = json!({"type": "string", "enum": ["company", "fund"]});
        assert!(validate(&json!("fund"), &schema, "arguments").is_ok());
        assert!(validate(&json!("other"), &schema, "arguments").is_err());
    }

    #[test]
    fn huge_integer_raises_overflow_like_math_isfinite() {
        let value: Value = serde_json::from_str("10000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000").unwrap();
        let err = validate(
            &value,
            &json!({"type": "integer", "minimum": 1, "maximum": 3}),
            "arguments",
        )
        .unwrap_err();
        assert_eq!(err.class, "OverflowError");
        assert_eq!(err.message, "int too large to convert to float");
    }
}
