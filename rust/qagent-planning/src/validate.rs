//! `validate_portfolio` / `parse_portfolio`: the only user-facing dynamic inputs.
//!
//! These accept arbitrary JSON-shaped values and reproduce the original's exact acceptance and
//! `ValueError` texts (including `bool` not being a number, `NaN`/`Infinity`, oversized ints and
//! the `as_of` timezone rule).

use crate::decimal::Dec;
use crate::error::PlanningError;
use crate::model::{Portfolio, Position};
use crate::number::{is_six_digit_symbol, py_truthy};
use crate::pyjson::parse_python_json;
use crate::time::{parse_iso, MarketTime};
use serde_json::Value;

/// The original's `_number(value, label, maximum)`:
///
/// ```python
/// if type(value) not in (float, int) or not math.isfinite(value) or not 0 <= value <= maximum:
///     raise ValueError(f"{label} 必须是有限的非负数，且不超过 {maximum:g}")
/// return Decimal(str(value))
/// ```
///
/// `maximum` is one of `1e10` (`1e+10`), `1000`, `10000` — all integral, so the bounds are
/// compared without float rounding. A Python int too large for a float raises `OverflowError`
/// from `math.isfinite` before the range test; the `$int` tag path reproduces that.
pub(crate) fn py_number_dec(
    value: &Value,
    label: &str,
    maximum: f64,
    max_text: &str,
) -> Result<Dec, PlanningError> {
    let err = || PlanningError::value(format!("{label} 必须是有限的非负数，且不超过 {max_text}"));
    match value {
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap_or(f64::NAN);
            if !x.is_finite() || !(0.0..=maximum).contains(&x) {
                Err(err())
            } else {
                Ok(Dec::from_f64(x))
            }
        }
        Value::Number(n) => {
            let max_i = maximum as i128;
            match n.as_i64() {
                Some(i) if i >= 0 && (i as i128) <= max_i => Ok(Dec::from_i128(i as i128)),
                Some(_) => Err(err()),
                None => match n.as_u64() {
                    Some(u) if (u as i128) <= max_i => Ok(Dec::from_i128(u as i128)),
                    Some(_) => Err(err()),
                    None => Err(err()),
                },
            }
        }
        Value::Object(o) if o.len() == 1 => {
            if let Some(tag) = o.get("$num").and_then(Value::as_str) {
                match tag {
                    // -0.0 is finite and 0 <= -0.0 <= maximum; Decimal(str(-0.0)) keeps the sign.
                    "-0" => Ok(Dec::from_str("-0.0")),
                    _ => Err(err()),
                }
            } else if let Some(text) = o.get("$int").and_then(Value::as_str) {
                match text.parse::<i128>() {
                    Ok(i) => {
                        if i >= 0 && i <= maximum as i128 {
                            Ok(Dec::from_i128(i))
                        } else {
                            Err(err())
                        }
                    }
                    Err(_) => {
                        // math.isfinite(int) converts to float first and raises OverflowError
                        // when the int does not fit a finite float.
                        let approx: f64 = text.trim().parse().unwrap_or(if text.starts_with('-') {
                            f64::NEG_INFINITY
                        } else {
                            f64::INFINITY
                        });
                        if !approx.is_finite() {
                            Err(PlanningError::overflow("int too large to convert to float"))
                        } else {
                            Err(err())
                        }
                    }
                }
            } else {
                Err(err())
            }
        }
        _ => Err(err()),
    }
}

/// Python int-shaped value (not bool, not float) for the position quantity/availability check.
/// Huge `$int` values saturate: they are ints, and they fail the `<= 10**10` bound either way.
fn py_int_value(value: &Value) -> Option<i128> {
    match value {
        Value::Number(n) if !n.is_f64() => {
            if let Some(i) = n.as_i64() {
                Some(i as i128)
            } else {
                n.as_u64().map(|u| u as i128)
            }
        }
        Value::Object(o) if o.len() == 1 => o.get("$int").and_then(Value::as_str).map(|text| {
            text.parse::<i128>().unwrap_or(if text.starts_with('-') {
                i128::MIN
            } else {
                i128::MAX
            })
        }),
        _ => None,
    }
}

const PORTFOLIO_FIELDS_ERR: &str = "持仓字段仅支持 cash、positions、fee_bps、min_fee、as_of";
const AS_OF_ERR: &str = "as_of 须为带时区的 ISO 时间";

/// `validate_portfolio(value)`: accept only an explicit user snapshot, never inferred account
/// information.
///
/// `now` is the clock reading used only when `as_of` is absent or falsy (the original's
/// `_now()`); `None` reads the system clock in the market timezone. Passing `Some` makes the
/// default deterministic for tests.
pub fn validate_portfolio(
    value: &Value,
    now: Option<&MarketTime>,
) -> Result<Portfolio, PlanningError> {
    let Some(obj) = value.as_object() else {
        return Err(PlanningError::value(PORTFOLIO_FIELDS_ERR));
    };
    let allowed = ["cash", "positions", "fee_bps", "min_fee", "as_of"];
    if obj.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err(PlanningError::value(PORTFOLIO_FIELDS_ERR));
    }
    let cash = py_number_dec(
        obj.get("cash").unwrap_or(&Value::Null),
        "cash",
        1e10,
        "1e+10",
    )?;
    let rows = match obj.get("positions").unwrap_or(&Value::Null) {
        Value::Array(a) if a.len() <= 20 => a.clone(),
        _ => {
            return Err(PlanningError::value(
                "positions 须为最多 20 项的列表；空仓使用 []",
            ));
        }
    };
    let mut positions: Vec<Position> = Vec::new();
    for row in &rows {
        let Some(row_obj) = row.as_object() else {
            return Err(PlanningError::value(
                "每项持仓须含 symbol、quantity、available_quantity",
            ));
        };
        if row_obj.len() != 3
            || !row_obj.contains_key("symbol")
            || !row_obj.contains_key("quantity")
            || !row_obj.contains_key("available_quantity")
        {
            return Err(PlanningError::value(
                "每项持仓须含 symbol、quantity、available_quantity",
            ));
        }
        let symbol_value = row_obj.get("symbol").unwrap();
        let Some(symbol) = symbol_value.as_str() else {
            return Err(PlanningError::value("持仓代码须为不重复的六位代码"));
        };
        if !is_six_digit_symbol(symbol) || positions.iter().any(|p| p.symbol == symbol) {
            return Err(PlanningError::value("持仓代码须为不重复的六位代码"));
        }
        let qty = py_int_value(row_obj.get("quantity").unwrap());
        let available = py_int_value(row_obj.get("available_quantity").unwrap());
        let (Some(qty), Some(available)) = (qty, available) else {
            return Err(PlanningError::value(
                "持仓与可卖份额须为整数，且 0 <= 可卖 <= 持仓",
            ));
        };
        if !(0 <= available && available <= qty && qty <= 10_000_000_000i128) {
            return Err(PlanningError::value(
                "持仓与可卖份额须为整数，且 0 <= 可卖 <= 持仓",
            ));
        }
        positions.push(Position {
            symbol: symbol.to_string(),
            quantity: qty as i64,
            available_quantity: available as i64,
        });
    }
    // Python `sorted(result, key=lambda r: r["symbol"])`.
    positions.sort_by(|a, b| a.symbol.cmp(&b.symbol));

    let as_of_value = obj.get("as_of").cloned().unwrap_or(Value::Null);
    let stamp = if py_truthy(&as_of_value) {
        as_of_value
    } else {
        let clock = now
            .map(|t| t.in_market())
            .unwrap_or_else(MarketTime::now_market);
        Value::String(clock.isoformat())
    };
    let Some(stamp_text) = stamp.as_str() else {
        return Err(PlanningError::value(AS_OF_ERR));
    };
    let Some(as_of_time) = parse_iso(stamp_text) else {
        return Err(PlanningError::value(AS_OF_ERR));
    };
    let fee_bps = py_number_dec(
        obj.get("fee_bps").unwrap_or(&Value::Number(5.into())),
        "fee_bps",
        1000.0,
        "1000",
    )?;
    let min_fee = py_number_dec(
        obj.get("min_fee").unwrap_or(&Value::Number(5.into())),
        "min_fee",
        10000.0,
        "10000",
    )?;
    Ok(Portfolio::new(
        cash.to_f64(),
        positions,
        fee_bps.to_f64(),
        min_fee.to_f64(),
        stamp_text.to_string(),
        as_of_time,
    ))
}

/// `parse_portfolio(text)`: `json.loads` then `validate_portfolio`; any JSON decode error
/// becomes `ValueError('请输入 JSON，例如 {"cash":10000,"positions":[]}')`.
pub fn parse_portfolio(text: &str, now: Option<&MarketTime>) -> Result<Portfolio, PlanningError> {
    match parse_python_json(text) {
        Ok(value) => validate_portfolio(&value, now),
        Err(_) => Err(PlanningError::value(
            "请输入 JSON，例如 {\"cash\":10000,\"positions\":[]}",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn now() -> MarketTime {
        parse_iso("2026-09-21T10:00:00+08:00").unwrap()
    }

    #[test]
    fn valid_portfolio_is_normalized() {
        let p = validate_portfolio(
            &json!({
                "cash": 10000,
                "positions": [
                    {"symbol": "510500", "quantity": 100, "available_quantity": 100},
                    {"symbol": "510300", "quantity": 0, "available_quantity": 0}
                ],
                "as_of": "2026-09-21 10:00:00+08:00"
            }),
            Some(&now()),
        )
        .unwrap();
        assert_eq!(p.cash, 10000.0);
        assert_eq!(p.fee_bps, 5.0);
        assert_eq!(p.min_fee, 5.0);
        assert_eq!(p.positions[0].symbol, "510300");
        assert_eq!(p.positions[1].symbol, "510500");
        assert_eq!(p.as_of, "2026-09-21 10:00:00+08:00");
        assert_eq!(p.as_of_time().isoformat(), "2026-09-21T10:00:00+08:00");
        assert_eq!(
            p.to_out().to_python_json(),
            r#"{"cash":10000.0,"positions":[{"symbol":"510300","quantity":0,"available_quantity":0},{"symbol":"510500","quantity":100,"available_quantity":100}],"fee_bps":5.0,"min_fee":5.0,"as_of":"2026-09-21 10:00:00+08:00"}"#
        );
    }

    #[test]
    fn defaults_and_clock() {
        let p = validate_portfolio(&json!({"cash": 1, "positions": []}), Some(&now())).unwrap();
        assert_eq!(p.as_of, "2026-09-21T10:00:00+08:00");
        assert_eq!(p.fee_bps, 5.0);
        let p = validate_portfolio(
            &json!({"cash": -0.0, "positions": [], "as_of": "", "fee_bps": 0, "min_fee": 0}),
            Some(&now()),
        )
        .unwrap();
        assert!(p.cash.is_sign_negative());
        assert_eq!(p.as_of, "2026-09-21T10:00:00+08:00");
        assert_eq!(p.fee_bps, 0.0);
        assert_eq!(p.min_fee, 0.0);
    }

    #[test]
    fn validation_errors_match_original_texts() {
        let n = now();
        let cases: Vec<(Value, &str)> = vec![
            (
                json!("x"),
                "ValueError: 持仓字段仅支持 cash、positions、fee_bps、min_fee、as_of",
            ),
            (
                json!({"cash": 1, "positions": [], "shell": "x"}),
                "ValueError: 持仓字段仅支持 cash、positions、fee_bps、min_fee、as_of",
            ),
            (
                json!({"cash": true, "positions": []}),
                "ValueError: cash 必须是有限的非负数，且不超过 1e+10",
            ),
            (
                json!({"cash": {"$num": "NaN"}, "positions": []}),
                "ValueError: cash 必须是有限的非负数，且不超过 1e+10",
            ),
            (
                json!({"cash": -1, "positions": []}),
                "ValueError: cash 必须是有限的非负数，且不超过 1e+10",
            ),
            (
                json!({"cash": 10000000001i64, "positions": []}),
                "ValueError: cash 必须是有限的非负数，且不超过 1e+10",
            ),
            (
                json!({"cash": 1}),
                "ValueError: positions 须为最多 20 项的列表；空仓使用 []",
            ),
            (
                json!({"cash": 1, "positions": [{"symbol": "510300", "quantity": 100}]}),
                "ValueError: 每项持仓须含 symbol、quantity、available_quantity",
            ),
            (
                json!({"cash": 1, "positions": [{"symbol": "51030", "quantity": 100, "available_quantity": 100}]}),
                "ValueError: 持仓代码须为不重复的六位代码",
            ),
            (
                json!({"cash": 1, "positions": [{"symbol": "510300", "quantity": 100, "available_quantity": 101}]}),
                "ValueError: 持仓与可卖份额须为整数，且 0 <= 可卖 <= 持仓",
            ),
            (
                json!({"cash": 1, "positions": [{"symbol": "510300", "quantity": true, "available_quantity": 0}]}),
                "ValueError: 持仓与可卖份额须为整数，且 0 <= 可卖 <= 持仓",
            ),
            (
                json!({"cash": 1, "positions": [], "as_of": "2026-09-21T10:00:00"}),
                "ValueError: as_of 须为带时区的 ISO 时间",
            ),
            (
                json!({"cash": 1, "positions": [], "as_of": 12}),
                "ValueError: as_of 须为带时区的 ISO 时间",
            ),
            (
                json!({"cash": 1, "positions": [], "fee_bps": 1001}),
                "ValueError: fee_bps 必须是有限的非负数，且不超过 1000",
            ),
            (
                json!({"cash": 1, "positions": [], "min_fee": 10001}),
                "ValueError: min_fee 必须是有限的非负数，且不超过 10000",
            ),
        ];
        for (value, expected) in cases {
            let err = validate_portfolio(&value, Some(&n)).unwrap_err();
            assert_eq!(err.text(), expected, "input {value}");
        }
    }

    #[test]
    fn overflow_and_big_int_tags() {
        let n = now();
        let huge = json!({"$int": "1".repeat(400)});
        let err =
            validate_portfolio(&json!({"cash": huge, "positions": []}), Some(&n)).unwrap_err();
        assert_eq!(
            err.text(),
            "OverflowError: int too large to convert to float"
        );
        let big = json!({"$int": "123456789012345678901234567890"});
        let err = validate_portfolio(&json!({"cash": big, "positions": []}), Some(&n)).unwrap_err();
        assert_eq!(
            err.text(),
            "ValueError: cash 必须是有限的非负数，且不超过 1e+10"
        );
        let zero = json!({"$int": "0"});
        let ok = validate_portfolio(&json!({"cash": zero, "positions": []}), Some(&n)).unwrap();
        assert_eq!(ok.cash, 0.0);
    }

    #[test]
    fn parse_portfolio_behaviour() {
        let n = now();
        let p = parse_portfolio(r#"{"cash": 10000, "positions": []}"#, Some(&n)).unwrap();
        assert_eq!(p.cash, 10000.0);
        let err = parse_portfolio("not json", Some(&n)).unwrap_err();
        assert_eq!(
            err.text(),
            r#"ValueError: 请输入 JSON，例如 {"cash":10000,"positions":[]}"#
        );
        // json.loads accepts NaN; validate_portfolio then rejects it.
        let err = parse_portfolio(r#"{"cash": NaN, "positions": []}"#, Some(&n)).unwrap_err();
        assert_eq!(
            err.text(),
            "ValueError: cash 必须是有限的非负数，且不超过 1e+10"
        );
        let p = parse_portfolio(r#"{"cash": 1, "positions": [], "cash": 2}"#, Some(&n)).unwrap();
        assert_eq!(p.cash, 2.0);
    }
}
