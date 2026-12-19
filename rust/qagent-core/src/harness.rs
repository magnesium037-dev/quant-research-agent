//! Fixture runner shared by the `strategy-driver` binary, the golden test, and
//! `tests/differential.py`.
//!
//! A fixture is a JSON array of `{"name", "fn", "args"}` objects. Raw timestamp entries are
//! ISO-like strings (`"2024-01-02"`, `"2024-01-02 09:30"`, `"2024-01-02T00:00:00+08:00"`,
//! `"NaT"`); non-finite numeric cells are the strings `"NaN"`, `"Infinity"`, `"-Infinity"`.
//! Each case produces one JSON line:
//! `{"name":...,"ok":true,"value":...}` or
//! `{"name":...,"ok":false,"error":{"type":"ValueError","message":"..."}}`.
//! The Python harness builds the same shape from the original `qagent.strategy` and compares
//! the text byte for byte.

use serde_json::Value;

use crate::calendar::{
    format_date, validate_calendar, weekly_schedule, CalendarInput, FrameTimestamp, RawTimestamp,
};
use crate::error::StrategyError;
use crate::frame::{validate_frame, FrameInput, RawDateFrame, RawIndex};
use crate::momentum::{rank_momentum, MomentumItem, MomentumSeries};
use crate::pyjson::PyJson;
use crate::pyvalue::{is_json_integer_token, PyInt, PyValue};
use crate::rotation::{rotation_targets, SymbolFrame};

/// Run all fixture cases and return one compact JSON line per case (with trailing `\n`).
pub fn run_jsonl(input: &str) -> Result<String, StrategyError> {
    let cases: Value = serde_json::from_str(input)
        .map_err(|error| StrategyError::value(format!("fixture JSON: {error}")))?;
    let cases = cases
        .as_array()
        .ok_or_else(|| StrategyError::value("fixture must be a JSON array"))?;
    let mut output = String::new();
    for (index, case) in cases.iter().enumerate() {
        let name = case
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("case {index}"));
        let args = case.get("args").unwrap_or(&Value::Null);
        let outcome = case
            .get("fn")
            .and_then(Value::as_str)
            .ok_or_else(|| StrategyError::value(format!("{name}: missing fn")))
            .and_then(|function| dispatch(function, args));
        let entry = match outcome {
            Ok(value) => PyJson::Object(vec![
                ("name".to_string(), PyJson::Str(name)),
                ("ok".to_string(), PyJson::Bool(true)),
                ("value".to_string(), value),
            ]),
            Err(error) => PyJson::Object(vec![
                ("name".to_string(), PyJson::Str(name)),
                ("ok".to_string(), PyJson::Bool(false)),
                (
                    "error".to_string(),
                    PyJson::Object(vec![
                        (
                            "type".to_string(),
                            PyJson::Str(error.class_name().to_string()),
                        ),
                        (
                            "message".to_string(),
                            PyJson::Str(error.message().to_string()),
                        ),
                    ]),
                ),
            ]),
        };
        output.push_str(&entry.dumps());
        output.push('\n');
    }
    Ok(output)
}

fn dispatch(function: &str, args: &Value) -> Result<PyJson, StrategyError> {
    match function {
        "validate_calendar" => {
            let calendar = decode_calendar(arg(args, "calendar")?)?;
            Ok(validate_calendar(&calendar)?.to_pyjson())
        }
        "weekly_schedule" => {
            let calendar = decode_calendar(arg(args, "calendar")?)?;
            let schedule = weekly_schedule(&calendar)?;
            Ok(PyJson::Array(
                schedule
                    .into_iter()
                    .map(|(first, second)| {
                        PyJson::Array(vec![
                            PyJson::Str(format_date(first)),
                            PyJson::Str(format_date(second)),
                        ])
                    })
                    .collect(),
            ))
        }
        "rank_momentum" => {
            let momentum = decode_momentum(arg(args, "momentum")?)?;
            let top_k = decode_py_value(arg(args, "top_k")?);
            Ok(rank_momentum(&momentum, &top_k)?.to_pyjson())
        }
        "rotation_targets" => {
            let close = decode_symbol_frame(arg(args, "close")?)?;
            let calendar = decode_calendar(arg(args, "calendar")?)?;
            let lookback = decode_py_value(arg(args, "lookback")?);
            let top_k = decode_py_value(arg(args, "top_k")?);
            let rebalance = decode_py_value(arg(args, "rebalance")?);
            let targets = rotation_targets(&close, &calendar, &lookback, &top_k, &rebalance)?;
            Ok(targets.to_pyjson())
        }
        "validate_frame" => {
            let frame = decode_frame_input(arg(args, "frame")?)?;
            let expected = decode_calendar(arg(args, "expected")?)?;
            let symbol = arg(args, "symbol")?
                .as_str()
                .ok_or_else(|| StrategyError::value("fixture: symbol must be a string"))?;
            Ok(validate_frame(&frame, &expected, symbol)?.to_pyjson())
        }
        other => Err(StrategyError::value(format!("unknown function `{other}`"))),
    }
}

fn arg<'a>(args: &'a Value, key: &str) -> Result<&'a Value, StrategyError> {
    args.get(key)
        .ok_or_else(|| StrategyError::value(format!("fixture: missing argument `{key}`")))
}

fn decode_calendar(spec: &Value) -> Result<CalendarInput, StrategyError> {
    match string_field(spec, "kind")? {
        "other" => Ok(CalendarInput::NotDatetimeIndex),
        "datetime" => {
            let values = spec
                .get("values")
                .and_then(Value::as_array)
                .ok_or_else(|| StrategyError::value("fixture: calendar.values must be an array"))?;
            let entries = values
                .iter()
                .map(|entry| {
                    let text = entry.as_str().ok_or_else(|| {
                        StrategyError::value("fixture: raw timestamp must be a string")
                    })?;
                    parse_raw_timestamp(text)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(CalendarInput::Datetime(entries))
        }
        other => Err(StrategyError::value(format!(
            "fixture: unknown calendar kind `{other}`"
        ))),
    }
}

fn decode_py_value(value: &Value) -> PyValue {
    match value {
        Value::Null => PyValue::None,
        Value::Bool(flag) => PyValue::Bool(*flag),
        Value::Number(number) => {
            let token = number.to_string();
            if is_json_integer_token(&token) {
                PyInt::parse(&token)
                    .map(PyValue::Int)
                    .unwrap_or(PyValue::None)
            } else {
                number.as_f64().map(PyValue::Float).unwrap_or(PyValue::None)
            }
        }
        Value::String(text) => PyValue::Str(text.clone()),
        Value::Array(items) => PyValue::List(items.iter().map(decode_py_value).collect()),
        Value::Object(map) => PyValue::Dict(
            map.iter()
                .map(|(key, item)| (key.clone(), decode_py_value(item)))
                .collect(),
        ),
    }
}

fn decode_number(value: &Value) -> Result<f64, StrategyError> {
    match value {
        Value::Number(number) => number
            .as_f64()
            .ok_or_else(|| StrategyError::value("fixture: numeric value out of f64 range")),
        Value::Bool(flag) => Ok(if *flag { 1.0 } else { 0.0 }),
        Value::String(text) => match text.as_str() {
            "NaN" => Ok(f64::NAN),
            "Infinity" => Ok(f64::INFINITY),
            "-Infinity" => Ok(f64::NEG_INFINITY),
            other => other
                .trim()
                .parse::<f64>()
                .map_err(|_| StrategyError::value(format!("fixture: invalid number `{other}`"))),
        },
        other => Err(StrategyError::value(format!(
            "fixture: unsupported numeric value `{other}`"
        ))),
    }
}

fn decode_matrix(values: &Value, what: &str) -> Result<Vec<Vec<f64>>, StrategyError> {
    let rows = values
        .as_array()
        .ok_or_else(|| StrategyError::value(format!("fixture: {what} must be an array")))?;
    rows.iter()
        .map(|row| {
            let cells = row.as_array().ok_or_else(|| {
                StrategyError::value(format!("fixture: {what} row must be an array"))
            })?;
            cells.iter().map(decode_number).collect()
        })
        .collect()
}

fn decode_string_array(values: &Value, what: &str) -> Result<Vec<String>, StrategyError> {
    let items = values
        .as_array()
        .ok_or_else(|| StrategyError::value(format!("fixture: {what} must be an array")))?;
    items
        .iter()
        .map(|item| {
            item.as_str().map(str::to_owned).ok_or_else(|| {
                StrategyError::value(format!("fixture: {what} entries must be strings"))
            })
        })
        .collect()
}

fn decode_index_timestamps(values: &Value) -> Result<Vec<FrameTimestamp>, StrategyError> {
    let items = values
        .as_array()
        .ok_or_else(|| StrategyError::value("fixture: close.index must be an array"))?;
    items
        .iter()
        .map(|item| {
            let text = item
                .as_str()
                .ok_or_else(|| StrategyError::value("fixture: index entries must be strings"))?;
            match parse_raw_timestamp(text)? {
                RawTimestamp::Naive(stamp) => Ok(stamp),
                RawTimestamp::NaT => Err(StrategyError::value(
                    "fixture: close index must not contain NaT (outside the typed SymbolFrame)",
                )),
                RawTimestamp::Zoned { .. } => Err(StrategyError::value(
                    "fixture: close index must be timezone-naive (outside the typed SymbolFrame)",
                )),
            }
        })
        .collect()
}

fn decode_symbol_frame(spec: &Value) -> Result<SymbolFrame, StrategyError> {
    let index = decode_index_timestamps(arg(spec, "index")?)?;
    let columns = decode_string_array(arg(spec, "columns")?, "close.columns")?;
    let values = decode_matrix(arg(spec, "values")?, "close.values")?;
    SymbolFrame::new(index, columns, values)
}

fn decode_momentum(spec: &Value) -> Result<MomentumSeries, StrategyError> {
    match spec {
        Value::Object(map) => map
            .iter()
            .map(|(symbol, score)| {
                Ok(MomentumItem {
                    symbol: symbol.clone(),
                    score: decode_number(score)?,
                })
            })
            .collect::<Result<Vec<_>, StrategyError>>()
            .map(MomentumSeries::new),
        Value::Array(items) => items
            .iter()
            .map(|pair| {
                let pair = pair.as_array().ok_or_else(|| {
                    StrategyError::value("fixture: momentum pair must be [symbol, value]")
                })?;
                let symbol = pair.first().and_then(Value::as_str).ok_or_else(|| {
                    StrategyError::value("fixture: momentum symbol must be a string")
                })?;
                let score = decode_number(pair.get(1).ok_or_else(|| {
                    StrategyError::value("fixture: momentum pair missing value")
                })?)?;
                Ok(MomentumItem {
                    symbol: symbol.to_string(),
                    score,
                })
            })
            .collect::<Result<Vec<_>, StrategyError>>()
            .map(MomentumSeries::new),
        other => Err(StrategyError::value(format!(
            "fixture: momentum must be an object or pairs array, got `{other}`"
        ))),
    }
}

fn decode_frame_input(spec: &Value) -> Result<FrameInput, StrategyError> {
    match string_field(spec, "kind")? {
        "not_frame" => Ok(FrameInput::NotDataFrame),
        "dataframe" => {
            let index_spec = arg(spec, "index")?;
            let index = match string_field(index_spec, "kind")? {
                "other" => RawIndex::NotDatetimeIndex,
                "datetime" => {
                    let values = arg(index_spec, "values")?;
                    let entries = values
                        .as_array()
                        .ok_or_else(|| {
                            StrategyError::value("fixture: frame.index.values must be an array")
                        })?
                        .iter()
                        .map(|item| {
                            let text = item.as_str().ok_or_else(|| {
                                StrategyError::value("fixture: raw timestamp must be a string")
                            })?;
                            parse_raw_timestamp(text)
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    RawIndex::Datetime(entries)
                }
                other => {
                    return Err(StrategyError::value(format!(
                        "fixture: unknown index kind `{other}`"
                    )))
                }
            };
            let columns = decode_string_array(arg(spec, "columns")?, "frame.columns")?;
            let values = decode_matrix(arg(spec, "values")?, "frame.values")?;
            Ok(FrameInput::DataFrame(RawDateFrame::new(
                index, columns, values,
            )?))
        }
        other => Err(StrategyError::value(format!(
            "fixture: unknown frame kind `{other}`"
        ))),
    }
}

fn string_field<'a>(spec: &'a Value, key: &str) -> Result<&'a str, StrategyError> {
    spec.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| StrategyError::value(format!("fixture: missing string field `{key}`")))
}

fn split_date_time(text: &str) -> (&str, Option<&str>) {
    match text.find(['T', ' ']) {
        Some(index) => (&text[..index], Some(&text[index + 1..])),
        None => (text, None),
    }
}

fn parse_date_part(text: &str) -> Result<jiff::civil::Date, StrategyError> {
    let parts: Vec<&str> = text.split('-').collect();
    if parts.len() != 3 {
        return Err(StrategyError::value(format!(
            "fixture: invalid date `{text}`"
        )));
    }
    let year: i16 = parts[0]
        .parse()
        .map_err(|_| StrategyError::value(format!("fixture: invalid year in `{text}`")))?;
    let month: i8 = parts[1]
        .parse()
        .map_err(|_| StrategyError::value(format!("fixture: invalid month in `{text}`")))?;
    let day: i8 = parts[2]
        .parse()
        .map_err(|_| StrategyError::value(format!("fixture: invalid day in `{text}`")))?;
    jiff::civil::Date::new(year, month, day)
        .map_err(|error| StrategyError::value(format!("fixture: invalid date `{text}`: {error}")))
}

fn parse_time_part(text: &str) -> Result<jiff::civil::Time, StrategyError> {
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() != 2 && parts.len() != 3 {
        return Err(StrategyError::value(format!(
            "fixture: invalid time `{text}`"
        )));
    }
    let hour: i8 = parts[0]
        .parse()
        .map_err(|_| StrategyError::value(format!("fixture: invalid hour in `{text}`")))?;
    let minute: i8 = parts[1]
        .parse()
        .map_err(|_| StrategyError::value(format!("fixture: invalid minute in `{text}`")))?;
    let (second, nanos) = if parts.len() == 3 {
        match parts[2].split_once('.') {
            Some((seconds, fraction)) => {
                let second: i8 = seconds.parse().map_err(|_| {
                    StrategyError::value(format!("fixture: invalid second in `{text}`"))
                })?;
                if fraction.is_empty()
                    || fraction.len() > 9
                    || !fraction.bytes().all(|b| b.is_ascii_digit())
                {
                    return Err(StrategyError::value(format!(
                        "fixture: invalid fraction in `{text}`"
                    )));
                }
                let mut nanos: i32 = fraction.parse().unwrap_or(0);
                for _ in fraction.len()..9 {
                    nanos *= 10;
                }
                (second, nanos)
            }
            None => {
                let second: i8 = parts[2].parse().map_err(|_| {
                    StrategyError::value(format!("fixture: invalid second in `{text}`"))
                })?;
                (second, 0)
            }
        }
    } else {
        (0, 0)
    };
    jiff::civil::Time::new(hour, minute, second, nanos)
        .map_err(|error| StrategyError::value(format!("fixture: invalid time `{text}`: {error}")))
}

fn parse_offset(text: &str) -> Result<i32, StrategyError> {
    let sign = match text.as_bytes().first() {
        Some(b'+') => 1,
        Some(b'-') => -1,
        _ => {
            return Err(StrategyError::value(format!(
                "fixture: invalid offset `{text}`"
            )))
        }
    };
    let body = &text[1..];
    let (hours, minutes) = body
        .split_once(':')
        .ok_or_else(|| StrategyError::value(format!("fixture: invalid offset `{text}`")))?;
    let hours: i32 = hours
        .parse()
        .map_err(|_| StrategyError::value(format!("fixture: invalid offset `{text}`")))?;
    let minutes: i32 = minutes
        .parse()
        .map_err(|_| StrategyError::value(format!("fixture: invalid offset `{text}`")))?;
    Ok(sign * (hours * 3600 + minutes * 60))
}

/// Parse a raw timestamp fixture string: `NaT`, `YYYY-MM-DD`, `YYYY-MM-DD HH:MM[:SS]`,
/// `YYYY-MM-DDTHH:MM[:SS]`, optionally with `Z` or `±HH:MM`.
fn parse_raw_timestamp(text: &str) -> Result<RawTimestamp, StrategyError> {
    if text == "NaT" {
        return Ok(RawTimestamp::NaT);
    }
    let (date_part, time_part) = split_date_time(text);
    let date = parse_date_part(date_part)?;
    let Some(time_text) = time_part else {
        return Ok(RawTimestamp::naive(date, jiff::civil::Time::midnight()));
    };
    let (time_only, offset) = if let Some(stripped) = time_text
        .strip_suffix('Z')
        .or_else(|| time_text.strip_suffix('z'))
    {
        (stripped, None)
    } else if let Some(index) = time_text.rfind(['+', '-']) {
        (
            &time_text[..index],
            Some(parse_offset(&time_text[index..])?),
        )
    } else {
        (time_text, None)
    };
    let time = parse_time_part(time_only)?;
    match offset {
        Some(offset_seconds) => Ok(RawTimestamp::zoned(date, time, offset_seconds)),
        None => Ok(RawTimestamp::naive(date, time)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_timestamp_forms() {
        assert_eq!(parse_raw_timestamp("NaT").unwrap(), RawTimestamp::NaT);
        let date = jiff::civil::Date::new(2024, 1, 2).unwrap();
        let time = jiff::civil::Time::new(9, 30, 0, 0).unwrap();
        assert_eq!(
            parse_raw_timestamp("2024-01-02").unwrap(),
            RawTimestamp::naive(date, jiff::civil::Time::midnight())
        );
        assert_eq!(
            parse_raw_timestamp("2024-01-02 09:30").unwrap(),
            RawTimestamp::naive(date, time)
        );
        assert_eq!(
            parse_raw_timestamp("2024-01-02T09:30:00+08:00").unwrap(),
            RawTimestamp::zoned(date, time, 8 * 3600)
        );
        assert_eq!(
            parse_raw_timestamp("2024-01-02 09:30:05.500").unwrap(),
            RawTimestamp::naive(date, jiff::civil::Time::new(9, 30, 5, 500_000_000).unwrap())
        );
        assert!(parse_raw_timestamp("2024-13-02").is_err());
        assert!(parse_raw_timestamp("not-a-date").is_err());
    }
}
