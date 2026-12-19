//! Typed inputs and outputs of the planning calculation.
//!
//! Domain values are explicit Rust types: [`Portfolio`] (cash, positions with sellable quantity,
//! fee assumptions, snapshot time), [`Allocation`] (target weights, ranks, snapshot payload),
//! [`QuoteBook`] (prices with their quote times), [`Plan`] (orders with conditional-sale
//! dependency and estimated fees, rows, cash figures, validity deadline) and [`Review`].
//!
//! Allocation metadata (`strategy_id`, dates, source, ...) is copied verbatim by the original, so
//! it is carried as `serde_json::Value`; `target_weights` values keep the Python `int`/`float`
//! distinction through [`Number`] because the plan JSON and `plan_id` depend on it.
//!
//! `from_value` / `from_json_*` are the JSON-entry constructors; they mirror the original's
//! access semantics for the declared schema. Arbitrary Python objects (duck-typed non-JSON
//! values) are outside the typed interface; `validate_portfolio`/`parse_portfolio` remain fully
//! dynamic and are the compatibility surface for user JSON.

use crate::error::PlanningError;
use crate::number::{is_six_digit_symbol, py_type_name, Number};
use crate::out::Out;
use crate::time::parse_iso;
use serde_json::{Map, Value};

pub(crate) const LOT: i128 = 100;
pub(crate) const FINAL_WARNING: &str =
    "价格或持仓变化后重算；清单未成交。历史回测为复权小数单位研究，未验证此份额清单的真实成交表现。";

// ---------------------------------------------------------------------------------------------
// Numbers in JSON output

impl crate::out::Out {
    pub(crate) fn number(n: Number) -> Out {
        match n {
            Number::Int(i) => Out::Int(i as i128),
            Number::Float(f) => Out::Float(f),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Portfolio

/// One validated holding: six-digit symbol, integer shares, integer sellable shares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Position {
    pub symbol: String,
    pub quantity: i64,
    pub available_quantity: i64,
}

impl Position {
    pub fn to_out(&self) -> Out {
        Out::map(vec![
            ("symbol", Out::str(self.symbol.clone())),
            ("quantity", Out::int(self.quantity as i128)),
            (
                "available_quantity",
                Out::int(self.available_quantity as i128),
            ),
        ])
    }
}

/// Validated account snapshot (`validate_portfolio` output): never inferred, only user supplied.
#[derive(Debug, Clone)]
pub struct Portfolio {
    /// Cash in yuan; finite and within `[0, 1e10]` as supplied.
    pub cash: f64,
    /// Positions sorted by symbol; each quantity satisfies `0 <= available <= quantity <= 1e10`.
    pub positions: Vec<Position>,
    /// Commission rate in basis points of notional; finite and within `[0, 1000]`.
    pub fee_bps: f64,
    /// Minimum commission per order in yuan; finite and within `[0, 10000]`.
    pub min_fee: f64,
    /// The snapshot timestamp text exactly as supplied (or the default `_now()` isoformat).
    pub as_of: String,
    as_of_time: crate::time::MarketTime,
}

impl Portfolio {
    pub(crate) fn new(
        cash: f64,
        positions: Vec<Position>,
        fee_bps: f64,
        min_fee: f64,
        as_of: String,
        as_of_time: crate::time::MarketTime,
    ) -> Self {
        Portfolio {
            cash,
            positions,
            fee_bps,
            min_fee,
            as_of,
            as_of_time,
        }
    }

    /// The parsed `as_of` instant (timezone-aware; validated).
    pub fn as_of_time(&self) -> crate::time::MarketTime {
        self.as_of_time
    }

    pub fn to_out(&self) -> Out {
        Out::map(vec![
            ("cash", Out::Float(self.cash)),
            (
                "positions",
                Out::List(self.positions.iter().map(Position::to_out).collect()),
            ),
            ("fee_bps", Out::Float(self.fee_bps)),
            ("min_fee", Out::Float(self.min_fee)),
            ("as_of", Out::str(self.as_of.clone())),
        ])
    }
}

impl PartialEq for Portfolio {
    fn eq(&self, other: &Self) -> bool {
        self.cash == other.cash
            && self.positions == other.positions
            && self.fee_bps == other.fee_bps
            && self.min_fee == other.min_fee
            && self.as_of == other.as_of
            && self.as_of_time == other.as_of_time
    }
}

// ---------------------------------------------------------------------------------------------
// Allocation

/// Ordered target weights. Values keep the Python `int`/`float` distinction; an invalid weight
/// (non-numeric input) is carried as `Float(NaN)` and rejected by `build_plan` with
/// `ValueError: 非法目标权重`, the same error the original raises for it.
#[derive(Debug, Clone, Default)]
pub struct TargetWeights {
    entries: Vec<(String, Number)>,
}

impl TargetWeights {
    pub fn new(entries: Vec<(String, Number)>) -> Self {
        let mut out: Vec<(String, Number)> = Vec::new();
        for (key, value) in entries {
            // Python dict semantics: last value wins, first position is kept.
            if let Some(existing) = out.iter_mut().find(|(k, _)| k == &key) {
                existing.1 = value;
            } else {
                out.push((key, value));
            }
        }
        TargetWeights { entries: out }
    }

    /// Convenience constructor for typed callers: `f64` weights (the common JSON float case).
    pub fn from_f64<I, S>(entries: I) -> Self
    where
        I: IntoIterator<Item = (S, f64)>,
        S: Into<String>,
    {
        TargetWeights::new(
            entries
                .into_iter()
                .map(|(k, v)| (k.into(), Number::Float(v)))
                .collect(),
        )
    }

    pub fn entries(&self) -> &[(String, Number)] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, symbol: &str) -> Option<Number> {
        self.entries
            .iter()
            .rev()
            .find(|(k, _)| k == symbol)
            .map(|(_, v)| *v)
    }

    pub fn to_out(&self) -> Out {
        Out::Map(
            self.entries
                .iter()
                .map(|(k, v)| (k.clone(), Out::number(*v)))
                .collect(),
        )
    }
}

/// One row of `allocation["data"]`: the symbol's rank drives buy ordering (default rank 100).
#[derive(Debug, Clone, PartialEq)]
pub struct AllocationRow {
    pub symbol: String,
    pub rank: f64,
}

/// The allocation-shaped input produced by `data.get_etf_allocation` (or the test helper).
///
/// Metadata fields are pass-through JSON values copied verbatim into the plan. `status` and
/// `action` are `Some` only when the allocation carries a string; anything else behaves like a
/// missing key (the original compares them with `!= "success"` / `== "rebalance"`).
#[derive(Debug, Clone, Default)]
pub struct Allocation {
    pub strategy_id: Value,
    pub strategy_version: Value,
    pub universe_version: Value,
    pub price_basis: Value,
    pub signal_date: Value,
    pub execution_date: Value,
    pub next_execution_date: Value,
    pub snapshot_id: Value,
    pub source: Value,
    pub status: Option<String>,
    pub action: Option<String>,
    /// `None` when the key is absent (original: `KeyError: 'target_weights'` at build time).
    pub target_weights: Option<TargetWeights>,
    /// Pass-through `cash_weight` (normally a number or null).
    pub cash_weight: Value,
    pub data: Vec<AllocationRow>,
    pub warnings: Vec<String>,
    /// `_snapshot`: `None` when absent, `Some(Value::Null)` when present as null.
    pub snapshot_payload: Option<Value>,
}

fn get_default(obj: &Map<String, Value>, key: &str) -> Value {
    obj.get(key).cloned().unwrap_or(Value::Null)
}

/// Decode a Python int/float-shaped weight value. Non-numbers become the invalid marker.
fn weight_number(value: &Value) -> Number {
    match value {
        Value::Number(n) if n.is_f64() => Number::Float(n.as_f64().unwrap_or(f64::NAN)),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Number::Int(i)
            } else if let Some(u) = n.as_u64() {
                if u <= i64::MAX as u64 {
                    Number::Int(u as i64)
                } else {
                    Number::Float(f64::NAN)
                }
            } else {
                Number::Float(f64::NAN)
            }
        }
        Value::Object(o) if o.len() == 1 => {
            if let Some(tag) = o.get("$num").and_then(Value::as_str) {
                return Number::Float(match tag {
                    "NaN" => f64::NAN,
                    "Infinity" => f64::INFINITY,
                    "-Infinity" => f64::NEG_INFINITY,
                    "-0" => -0.0,
                    _ => f64::NAN,
                });
            }
            if let Some(text) = o.get("$int").and_then(Value::as_str) {
                return match text.parse::<i64>() {
                    Ok(i) => Number::Int(i),
                    Err(_) => Number::Float(f64::NAN),
                };
            }
            Number::Float(f64::NAN)
        }
        _ => Number::Float(f64::NAN),
    }
}

fn type_error_not_iterable(value: &Value) -> PlanningError {
    PlanningError::type_error(format!("'{}' object is not iterable", py_type_name(value)))
}

fn index_error(value: &Value, key: &str) -> PlanningError {
    match value {
        Value::Array(_) => {
            PlanningError::type_error("list indices must be integers or slices, not str")
        }
        Value::String(_) => PlanningError::type_error("string indices must be integers, not 'str'"),
        other => PlanningError::type_error(format!(
            "'{}' object is not subscriptable",
            py_type_name(other)
        )),
    }
    .with_key_hint(key)
}

trait KeyHint {
    fn with_key_hint(self, _key: &str) -> Self;
}
impl KeyHint for PlanningError {
    fn with_key_hint(self, _key: &str) -> Self {
        self
    }
}

impl Allocation {
    /// JSON entry constructor, mirroring the original's dict access for the allocation schema.
    pub fn from_value(value: &Value) -> Result<Allocation, PlanningError> {
        let Some(obj) = value.as_object() else {
            return Err(PlanningError::missing_attr(py_type_name(value), "get"));
        };
        let text = |key: &str| -> Option<String> {
            obj.get(key).and_then(Value::as_str).map(|s| s.to_string())
        };
        let target_weights = match obj.get("target_weights") {
            None => None,
            Some(Value::Object(map)) => Some(TargetWeights::new(
                map.iter()
                    .map(|(k, v)| (k.clone(), weight_number(v)))
                    .collect(),
            )),
            Some(other) if crate::number::py_truthy(other) => {
                return Err(PlanningError::missing_attr(py_type_name(other), "items"));
            }
            Some(_) => Some(TargetWeights::default()),
        };
        let data = allocation_data_from_value(obj.get("data"))?;
        let warnings = warnings_from_value(obj.get("warnings"))?;
        Ok(Allocation {
            strategy_id: get_default(obj, "strategy_id"),
            strategy_version: get_default(obj, "strategy_version"),
            universe_version: get_default(obj, "universe_version"),
            price_basis: get_default(obj, "price_basis"),
            signal_date: get_default(obj, "signal_date"),
            execution_date: get_default(obj, "execution_date"),
            next_execution_date: get_default(obj, "next_execution_date"),
            snapshot_id: get_default(obj, "snapshot_id"),
            source: get_default(obj, "source"),
            status: text("status"),
            action: text("action"),
            target_weights,
            cash_weight: get_default(obj, "cash_weight"),
            data,
            warnings,
            snapshot_payload: obj.get("_snapshot").cloned(),
        })
    }

    /// Parse an allocation JSON document (standard JSON) and convert it.
    pub fn from_json_str(text: &str) -> Result<Allocation, PlanningError> {
        let value: Value = serde_json::from_str(text)
            .map_err(|e| PlanningError::value(format!("allocation JSON 无效: {e}")))?;
        Allocation::from_value(&value)
    }
}

fn allocation_data_from_value(value: Option<&Value>) -> Result<Vec<AllocationRow>, PlanningError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    match value {
        Value::Array(rows) => {
            let mut out = Vec::new();
            for row in rows {
                let Some(obj) = row.as_object() else {
                    return Err(index_error(row, "symbol"));
                };
                let Some(symbol_value) = obj.get("symbol") else {
                    return Err(PlanningError::key_error("symbol"));
                };
                // A non-string symbol is a hashable Python key that a string lookup never hits.
                let Some(symbol) = symbol_value.as_str() else {
                    continue;
                };
                if !is_six_digit_symbol(symbol) {
                    // The original still accepts it into the rank dict; symbols are validated
                    // from `target_weights`, so a non-six-digit data key simply never matches.
                }
                let rank = match obj.get("rank") {
                    None => 100.0,
                    Some(v) => match decode_f64(v) {
                        Some(f) => f,
                        None => {
                            return Err(PlanningError::type_error(
                                "data.rank 须为数字（不在已声明输入域内）",
                            ));
                        }
                    },
                };
                out.push(AllocationRow {
                    symbol: symbol.to_string(),
                    rank,
                });
            }
            Ok(out)
        }
        Value::String(s) if s.is_empty() => Ok(Vec::new()),
        Value::String(_) => Err(PlanningError::type_error(
            "string indices must be integers, not 'str'",
        )),
        Value::Object(o) if o.is_empty() => Ok(Vec::new()),
        Value::Object(_) => Err(PlanningError::type_error(
            "string indices must be integers, not 'str'",
        )),
        other => Err(type_error_not_iterable(other)),
    }
}

fn warnings_from_value(value: Option<&Value>) -> Result<Vec<String>, PlanningError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    match value {
        Value::Array(items) => {
            let mut out = Vec::new();
            for item in items {
                match item {
                    Value::String(s) => out.push(s.clone()),
                    _ => {
                        return Err(PlanningError::type_error(
                            "warnings 须为字符串列表（超出已声明输入域）",
                        ));
                    }
                }
            }
            Ok(out)
        }
        // `list("ab") == ['a', 'b']`, `list({"k": v}) == ['k']`.
        Value::String(s) => Ok(s.chars().map(|c| c.to_string()).collect()),
        Value::Object(o) => Ok(o.keys().cloned().collect()),
        other => Err(type_error_not_iterable(other)),
    }
}

fn decode_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::Object(o) if o.len() == 1 => {
            if let Some(tag) = o.get("$num").and_then(Value::as_str) {
                return Some(match tag {
                    "NaN" => f64::NAN,
                    "Infinity" => f64::INFINITY,
                    "-Infinity" => f64::NEG_INFINITY,
                    "-0" => -0.0,
                    _ => return None,
                });
            }
            o.get("$int")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<f64>().ok())
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Quotes

/// One quote row: `latest_price` (`None` = missing/non-numeric, which the original treats as an
/// invalid quote) and the raw `quote_time` text.
#[derive(Debug, Clone, PartialEq)]
pub struct Quote {
    pub symbol: String,
    pub latest_price: Option<f64>,
    pub quote_time: Option<String>,
}

/// The `data.get_quotes`-shaped payload: source label, fetch time and rows.
#[derive(Debug, Clone, Default)]
pub struct QuoteBook {
    pub source: Option<String>,
    pub fetched_at: Option<String>,
    pub data: Vec<Quote>,
}

impl QuoteBook {
    pub fn new(source: Option<String>, fetched_at: Option<String>, data: Vec<Quote>) -> Self {
        QuoteBook {
            source,
            fetched_at,
            data,
        }
    }

    /// JSON entry constructor. `None`/falsy non-object quotes behave like an empty payload; a
    /// truthy non-object raises the original's `AttributeError: '<type>' object has no attribute
    /// 'get'`; a non-iterable `data` value raises the original's `TypeError`.
    pub fn from_value(value: &Value) -> Result<QuoteBook, PlanningError> {
        let Some(obj) = value.as_object() else {
            if crate::number::py_truthy(value) {
                return Err(PlanningError::missing_attr(py_type_name(value), "get"));
            }
            return Ok(QuoteBook::default());
        };
        let text = |key: &str| -> Option<String> {
            obj.get(key).and_then(Value::as_str).map(|s| s.to_string())
        };
        let mut rows: Vec<Quote> = Vec::new();
        match obj.get("data") {
            None => {}
            Some(Value::Array(items)) => {
                for row in items {
                    let Some(row_obj) = row.as_object() else {
                        continue;
                    };
                    let Some(symbol) = row_obj.get("symbol").and_then(Value::as_str) else {
                        continue;
                    };
                    let latest_price = match row_obj.get("latest_price") {
                        None => None,
                        Some(v) => decode_f64(v),
                    };
                    let quote_time = row_obj
                        .get("quote_time")
                        .and_then(Value::as_str)
                        .map(|s| s.to_string());
                    let quote = Quote {
                        symbol: symbol.to_string(),
                        latest_price,
                        quote_time,
                    };
                    // Python dict comprehension: last row wins, first position kept.
                    if let Some(existing) = rows.iter_mut().find(|q| q.symbol == symbol) {
                        *existing = quote;
                    } else {
                        rows.push(quote);
                    }
                }
            }
            Some(Value::String(s)) => {
                let _ = s; // iterating characters yields non-dicts, which are skipped
            }
            Some(Value::Object(_)) => {} // iterating keys yields strings, which are skipped
            Some(other) => return Err(type_error_not_iterable(other)),
        }
        Ok(QuoteBook {
            source: text("source"),
            fetched_at: text("fetched_at"),
            data: rows,
        })
    }

    pub fn from_json_str(text: &str) -> Result<QuoteBook, PlanningError> {
        let value: Value = serde_json::from_str(text)
            .map_err(|e| PlanningError::value(format!("quotes JSON 无效: {e}")))?;
        QuoteBook::from_value(&value)
    }
}

/// A reference price recorded in a plan (`reference_prices[symbol]`).
#[derive(Debug, Clone, PartialEq)]
pub struct ReferencePrice {
    pub price: f64,
    pub quote_time: String,
}

impl ReferencePrice {
    pub fn to_out(&self) -> Out {
        Out::map(vec![
            ("price", Out::Float(self.price)),
            ("quote_time", Out::str(self.quote_time.clone())),
        ])
    }
}

/// Fee assumptions echoed in a plan: `fee_bps` (float), `min_fee` (float) and the fixed label.
#[derive(Debug, Clone, PartialEq)]
pub struct FeeAssumptions {
    pub fee_bps: f64,
    pub min_fee: f64,
}

pub const FEE_ASSUMPTIONS_LABEL: &str = "估算参数，需按券商实际费用核对";

impl FeeAssumptions {
    pub fn to_out(&self) -> Out {
        Out::map(vec![
            ("fee_bps", Out::Float(self.fee_bps)),
            ("min_fee", Out::Float(self.min_fee)),
            ("label", Out::str(FEE_ASSUMPTIONS_LABEL)),
        ])
    }
}

// ---------------------------------------------------------------------------------------------
// Plan

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Sell,
    Buy,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Sell => "sell",
            Side::Buy => "buy",
        }
    }
}

/// A conditional manual order. `depends_on_sales` lists sells whose completion (settled cash) the
/// buy is conditional on; sale proceeds are never treated as settled cash.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub symbol: String,
    pub side: Side,
    pub quantity: i128,
    pub reference_price: f64,
    pub estimated_fee: f64,
    pub depends_on_sales: Vec<String>,
}

impl Order {
    pub fn to_out(&self) -> Out {
        Out::map(vec![
            ("symbol", Out::str(self.symbol.clone())),
            ("side", Out::str(self.side.as_str())),
            ("quantity", Out::int(self.quantity)),
            ("reference_price", Out::Float(self.reference_price)),
            ("estimated_fee", Out::Float(self.estimated_fee)),
            (
                "depends_on_sales",
                Out::List(
                    self.depends_on_sales
                        .iter()
                        .map(|s| Out::str(s.clone()))
                        .collect(),
                ),
            ),
        ])
    }
}

/// One symbol's row: original quantity, theoretical target, planned quantity after orders.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanRow {
    pub symbol: String,
    /// Target weight copied from the allocation (`0` when the symbol has no weight).
    pub target_weight: Number,
    pub current_quantity: i64,
    pub target_quantity: i128,
    pub planned_quantity: i128,
    pub difference: i128,
    pub reference_price: f64,
}

impl PlanRow {
    pub fn to_out(&self) -> Out {
        Out::map(vec![
            ("symbol", Out::str(self.symbol.clone())),
            ("current_quantity", Out::int(self.current_quantity as i128)),
            ("target_weight", Out::number(self.target_weight)),
            ("target_quantity", Out::int(self.target_quantity)),
            ("planned_quantity", Out::int(self.planned_quantity)),
            ("difference", Out::int(self.difference)),
            ("reference_price", Out::Float(self.reference_price)),
        ])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanStatus {
    DataBlocked,
    AllocationReady,
    Expired,
    NeedsInput,
    QuotesBlocked,
    PlanReady,
}

impl PlanStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            PlanStatus::DataBlocked => "data_blocked",
            PlanStatus::AllocationReady => "allocation_ready",
            PlanStatus::Expired => "expired",
            PlanStatus::NeedsInput => "needs_input",
            PlanStatus::QuotesBlocked => "quotes_blocked",
            PlanStatus::PlanReady => "plan_ready",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanAction {
    Rebalance,
    Wait,
    Hold,
    DataBlocked,
}

impl PlanAction {
    pub fn as_str(self) -> &'static str {
        match self {
            PlanAction::Rebalance => "rebalance",
            PlanAction::Wait => "wait",
            PlanAction::Hold => "hold",
            PlanAction::DataBlocked => "data_blocked",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionStatus {
    NotExecuted,
}

impl ExecutionStatus {
    pub fn as_str(self) -> &'static str {
        "not_executed"
    }
}

/// A deterministic, conditional manual plan. No fills are invented anywhere.
#[derive(Debug, Clone)]
pub struct Plan {
    // pass-through metadata (copied verbatim from the allocation)
    pub strategy_id: Value,
    pub strategy_version: Value,
    pub universe_version: Value,
    pub price_basis: Value,
    pub signal_date: Value,
    pub execution_date: Value,
    pub next_execution_date: Value,
    pub snapshot_id: Value,
    pub source: Value,
    // computed
    pub generated_at: String,
    pub target_weights: TargetWeights,
    pub cash_weight: Value,
    pub orders: Vec<Order>,
    pub rows: Vec<PlanRow>,
    pub warnings: Vec<String>,
    pub execution_status: ExecutionStatus,
    /// Recorded reference prices in symbol order (`symbols` sorted).
    pub reference_prices: Vec<(String, ReferencePrice)>,
    /// Validated portfolio snapshot; `None` until a portfolio is supplied and validated.
    pub portfolio: Option<Portfolio>,
    pub status: PlanStatus,
    pub action: PlanAction,
    pub reason: String,
    pub plan_id: String,
    /// Positions outside the target-weight pool, present once a portfolio was validated.
    pub unmanaged_positions: Option<Vec<Position>>,
    pub equity: Option<f64>,
    pub cash_before: Option<f64>,
    pub fee_assumptions: Option<FeeAssumptions>,
    pub quote_source: Option<String>,
    pub quote_fetched_at: Option<String>,
    /// Cash after the conditional sale orders only (never counts unsettled proceeds as settled).
    pub cash_after_conditional_sales: Option<f64>,
    pub estimated_cash_after: Option<f64>,
    /// `Some(Int(0))` when no orders were generated (Python `sum([]) == 0`); otherwise the float
    /// sum of the orders' `estimated_fee` values.
    pub estimated_fees: Option<Number>,
    pub valid_until: Option<String>,
    /// `_snapshot` attached by `plan_rebalance`; removed by `persist_plan`.
    pub snapshot_payload: Option<Value>,
}

impl Plan {
    /// Object entries in the original's insertion order (everything except `plan_id` and
    /// `_snapshot`). Used both for output and for the `plan_id` hash.
    fn entries_without_identity(&self) -> Vec<(String, Out)> {
        let mut entries: Vec<(String, Out)> = vec![
            ("strategy_id".into(), Out::from_value(&self.strategy_id)),
            (
                "strategy_version".into(),
                Out::from_value(&self.strategy_version),
            ),
            (
                "universe_version".into(),
                Out::from_value(&self.universe_version),
            ),
            ("price_basis".into(), Out::from_value(&self.price_basis)),
            ("signal_date".into(), Out::from_value(&self.signal_date)),
            (
                "execution_date".into(),
                Out::from_value(&self.execution_date),
            ),
            (
                "next_execution_date".into(),
                Out::from_value(&self.next_execution_date),
            ),
            ("snapshot_id".into(), Out::from_value(&self.snapshot_id)),
            ("source".into(), Out::from_value(&self.source)),
            ("generated_at".into(), Out::str(self.generated_at.clone())),
            ("target_weights".into(), self.target_weights.to_out()),
            ("cash_weight".into(), Out::from_value(&self.cash_weight)),
            (
                "orders".into(),
                Out::List(self.orders.iter().map(Order::to_out).collect()),
            ),
            (
                "rows".into(),
                Out::List(self.rows.iter().map(PlanRow::to_out).collect()),
            ),
            (
                "warnings".into(),
                Out::List(self.warnings.iter().cloned().map(Out::Str).collect()),
            ),
            (
                "execution_status".into(),
                Out::str(self.execution_status.as_str()),
            ),
            (
                "reference_prices".into(),
                Out::Map(
                    self.reference_prices
                        .iter()
                        .map(|(symbol, price)| (symbol.clone(), price.to_out()))
                        .collect(),
                ),
            ),
            (
                "portfolio".into(),
                match &self.portfolio {
                    Some(portfolio) => portfolio.to_out(),
                    None => Out::Null,
                },
            ),
            ("status".into(), Out::str(self.status.as_str())),
            ("action".into(), Out::str(self.action.as_str())),
            ("reason".into(), Out::str(self.reason.clone())),
        ];
        if let Some(unmanaged) = &self.unmanaged_positions {
            entries.push((
                "unmanaged_positions".into(),
                Out::List(unmanaged.iter().map(Position::to_out).collect()),
            ));
        }
        if self.status == PlanStatus::PlanReady {
            if let Some(equity) = self.equity {
                entries.push(("equity".into(), Out::Float(equity)));
            }
            if let Some(cash_before) = self.cash_before {
                entries.push(("cash_before".into(), Out::Float(cash_before)));
            }
            if let Some(assumptions) = &self.fee_assumptions {
                entries.push(("fee_assumptions".into(), assumptions.to_out()));
            }
            entries.push((
                "quote_source".into(),
                match &self.quote_source {
                    Some(s) => Out::str(s.clone()),
                    None => Out::Null,
                },
            ));
            entries.push((
                "quote_fetched_at".into(),
                match &self.quote_fetched_at {
                    Some(s) => Out::str(s.clone()),
                    None => Out::Null,
                },
            ));
            if let Some(cash_after) = self.cash_after_conditional_sales {
                entries.push((
                    "cash_after_conditional_sales".into(),
                    Out::Float(cash_after),
                ));
            }
            if let Some(estimated) = self.estimated_cash_after {
                entries.push(("estimated_cash_after".into(), Out::Float(estimated)));
            }
            if let Some(fees) = self.estimated_fees {
                entries.push(("estimated_fees".into(), Out::number(fees)));
            }
            if let Some(valid_until) = &self.valid_until {
                entries.push(("valid_until".into(), Out::str(valid_until.clone())));
            }
        }
        entries
    }

    pub(crate) fn to_out_object(&self, with_identity: bool) -> Out {
        let mut entries = self.entries_without_identity();
        if with_identity {
            entries.push(("plan_id".into(), Out::str(self.plan_id.clone())));
        }
        Out::Map(entries)
    }

    /// Output object including `plan_id` and `_snapshot` (when attached), in Python insertion
    /// order.
    pub fn to_out(&self) -> Out {
        let mut entries = self.entries_without_identity();
        entries.push(("plan_id".into(), Out::str(self.plan_id.clone())));
        if let Some(snapshot) = &self.snapshot_payload {
            entries.push(("_snapshot".into(), Out::from_value(snapshot)));
        }
        Out::Map(entries)
    }

    /// Compact Python `json.dumps(..., ensure_ascii=False, separators=(",", ":"))`.
    pub fn to_python_json(&self) -> String {
        self.to_out().to_python_json()
    }

    /// Recompute `plan_id` = sha256 of the sorted-key compact JSON of the plan without its
    /// `plan_id` (and without `_snapshot`, which the original attaches after `_identity`).
    pub fn seal(&mut self) -> Result<(), PlanningError> {
        let payload = self.to_out_object(false);
        let hash = payload.canonical_sha256()?;
        self.plan_id = hash;
        Ok(())
    }
}

impl serde::Serialize for crate::out::Out {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{SerializeMap, SerializeSeq};
        match self {
            Out::Null => serializer.serialize_unit(),
            Out::Bool(b) => serializer.serialize_bool(*b),
            Out::Int(i) => {
                if let Ok(v) = i64::try_from(*i) {
                    serializer.serialize_i64(v)
                } else if let Ok(v) = u64::try_from(*i) {
                    serializer.serialize_u64(v)
                } else if *i >= 0 {
                    serializer.serialize_u128(*i as u128)
                } else {
                    serializer.serialize_i128(*i)
                }
            }
            Out::Float(f) => serializer.serialize_f64(*f),
            Out::Str(s) => serializer.serialize_str(s),
            Out::List(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Out::Map(entries) => {
                let mut map = serializer.serialize_map(Some(entries.len()))?;
                for (k, v) in entries {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

impl serde::Serialize for Plan {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_out().serialize(serializer)
    }
}

impl serde::Serialize for Portfolio {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_out().serialize(serializer)
    }
}

impl serde::Serialize for Position {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_out().serialize(serializer)
    }
}

// ---------------------------------------------------------------------------------------------
// Review

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewStatus {
    Success,
    Partial,
    NoReference,
}

impl ReviewStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewStatus::Success => "success",
            ReviewStatus::Partial => "partial",
            ReviewStatus::NoReference => "no_reference",
        }
    }
}

/// One compared symbol: archived reference price vs the latest available quote.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewRow {
    pub symbol: String,
    pub reference_price: f64,
    pub latest_price: f64,
    /// `float(latest / reference - 1)` computed in 28-digit decimal, price-only (no fees,
    /// dividends or trades; no fills are inferred).
    pub price_change: f64,
    pub quote_time: String,
}

impl ReviewRow {
    pub fn to_out(&self) -> Out {
        Out::map(vec![
            ("symbol", Out::str(self.symbol.clone())),
            ("reference_price", Out::Float(self.reference_price)),
            ("latest_price", Out::Float(self.latest_price)),
            ("price_change", Out::Float(self.price_change)),
            ("quote_time", Out::str(self.quote_time.clone())),
        ])
    }
}

pub const REVIEW_NOTE: &str =
    "仅比较原方案后的标的价格，未计费用、分红或交易；未确认的清单不代表真实持仓或收益。";
pub const NO_REFERENCE_NOTE: &str =
    "原方案未生成实价份额清单，没有可比较的原始报价；不能事后补造。";

/// `review_plan` result. `plan_id` / `original_action` / `warnings` / `source` / `fetched_at`
/// exist only in the compared forms (`success` / `partial`); a `no_reference` result has only
/// `status`, `run_id`, `data` and `note`.
#[derive(Debug, Clone)]
pub struct Review {
    pub status: ReviewStatus,
    pub run_id: String,
    pub note: String,
    pub data: Vec<ReviewRow>,
    pub plan_id: Option<String>,
    pub original_action: Option<String>,
    pub warnings: Vec<String>,
    pub source: Option<String>,
    pub fetched_at: Option<String>,
}

impl Review {
    pub fn to_out(&self) -> Out {
        let mut entries: Vec<(String, Out)> = vec![
            ("status".into(), Out::str(self.status.as_str())),
            ("run_id".into(), Out::str(self.run_id.clone())),
        ];
        if self.status != ReviewStatus::NoReference {
            entries.push((
                "plan_id".into(),
                match &self.plan_id {
                    Some(id) => Out::str(id.clone()),
                    None => Out::Null,
                },
            ));
            entries.push((
                "original_action".into(),
                match &self.original_action {
                    Some(a) => Out::str(a.clone()),
                    None => Out::Null,
                },
            ));
        }
        entries.push((
            "data".into(),
            Out::List(self.data.iter().map(ReviewRow::to_out).collect()),
        ));
        if self.status != ReviewStatus::NoReference {
            entries.push((
                "warnings".into(),
                Out::List(self.warnings.iter().cloned().map(Out::Str).collect()),
            ));
            entries.push((
                "source".into(),
                match &self.source {
                    Some(s) => Out::str(s.clone()),
                    None => Out::Null,
                },
            ));
            entries.push((
                "fetched_at".into(),
                match &self.fetched_at {
                    Some(s) => Out::str(s.clone()),
                    None => Out::Null,
                },
            ));
        }
        entries.push(("note".into(), Out::str(self.note.clone())));
        Out::Map(entries)
    }

    pub fn to_python_json(&self) -> String {
        self.to_out().to_python_json()
    }
}

impl serde::Serialize for Review {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_out().serialize(serializer)
    }
}

/// The archived plan shape `review_plan` reads from a run (`result.action_plans[-1]`):
/// `plan_id`, `action` and `reference_prices` only.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArchivedPlan {
    pub plan_id: Option<String>,
    /// `None` when the archived plan has no string `action` (`KeyError: 'action'` at use).
    pub action: Option<String>,
    pub reference_prices: Vec<(String, ReferencePrice)>,
}

impl ArchivedPlan {
    /// Project a built plan onto the archived shape.
    pub fn from_plan(plan: &Plan) -> ArchivedPlan {
        ArchivedPlan {
            plan_id: Some(plan.plan_id.clone()),
            action: Some(plan.action.as_str().to_string()),
            reference_prices: plan.reference_prices.clone(),
        }
    }

    /// Read the archived plan fields out of its stored JSON object.
    pub fn from_value(value: &Value) -> Result<ArchivedPlan, PlanningError> {
        let Some(obj) = value.as_object() else {
            return Err(PlanningError::missing_attr(py_type_name(value), "get"));
        };
        let plan_id = obj
            .get("plan_id")
            .and_then(Value::as_str)
            .map(|s| s.to_string());
        let action = obj
            .get("action")
            .and_then(Value::as_str)
            .map(|s| s.to_string());
        let mut reference_prices: Vec<(String, ReferencePrice)> = Vec::new();
        match obj.get("reference_prices") {
            None | Some(Value::Null) => {}
            Some(Value::Object(map)) => {
                for (symbol, price_value) in map {
                    let Some(price_obj) = price_value.as_object() else {
                        return Err(PlanningError::type_error(
                            "reference_prices 的每项须为对象（超出已声明归档域）",
                        ));
                    };
                    let Some(price) = price_obj.get("price") else {
                        return Err(PlanningError::key_error("price"));
                    };
                    let price = decode_f64(price).ok_or_else(|| {
                        PlanningError::value("reference_prices.price 须为数字（超出已声明归档域）")
                    })?;
                    let Some(quote_time) = price_obj.get("quote_time") else {
                        return Err(PlanningError::key_error("quote_time"));
                    };
                    let quote_time = quote_time.as_str().ok_or_else(|| {
                        PlanningError::type_error("fromisoformat: argument must be str")
                    })?;
                    let entry = ReferencePrice {
                        price,
                        quote_time: quote_time.to_string(),
                    };
                    if let Some(existing) = reference_prices.iter_mut().find(|(k, _)| k == symbol) {
                        existing.1 = entry;
                    } else {
                        reference_prices.push((symbol.clone(), entry));
                    }
                }
            }
            Some(other) => {
                return Err(PlanningError::type_error(format!(
                    "reference_prices 须为对象，实际为 {}（超出已声明归档域）",
                    py_type_name(other)
                )));
            }
        }
        Ok(ArchivedPlan {
            plan_id,
            action,
            reference_prices,
        })
    }
}

// Keep the imported helpers referenced (used by validate.rs through this module's tests).
#[allow(dead_code)]
fn _unused_parse_iso_probe(text: &str) -> bool {
    parse_iso(text).is_some()
}
