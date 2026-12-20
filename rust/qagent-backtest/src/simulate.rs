//! `backtest.simulate` (L22-66): the typed simulation result plus its Python-JSON rendering.
//!
//! The order book itself lives in [`crate::engine`]. This module validates the aligned
//! matrices, builds the original `orders` and `daily` dictionaries, and computes the
//! summary metrics with the exact Python/NumPy reductions:
//!
//! * `turnover = sum(quantity * price ...) / mean(equity[1:])` — Python 3.12 Neumaier `sum`
//!   over traded notional and NumPy pairwise `mean` over daily equity;
//! * `cost = sum(fees ...)` — Python `sum` (an **int** `0` when there are no orders, a float
//!   once any order exists; preserved as JSON `0` vs `0.0`);
//! * `max_drawdown = max(1 - values / np.maximum.accumulate(values))` over all rows
//!   including the prior-close row;
//! * `annualized_return = expm1(log(final / initial_cash) * 252 / (rows - 1))`, `None` when
//!   the log value is `>= 700`; a single-row input raises `ZeroDivisionError: float division
//!   by zero` like the original (an empty input is outside the typed domain);
//! * `partial_or_unfilled`: `target.notna().any() and not np.allclose(holdings, quantities,
//!   atol=1e-8, rtol=1e-8)` with `quantities = target * equity[i-1] / close[i-1]`; partial
//!   `NaN` target cells keep `NaN` in the emitted `target_weights`/`target_quantities`
//!   dictionaries (direct `simulate` output allows `NaN`; `run_backtest` never produces NaN
//!   in its result because rotation/benchmark rows are fully populated).

use qagent_core::{format_date, SymbolFrame};

use crate::engine::{allclose, neumaier_sum, numpy_mean, pairwise_sum, run_book};
use crate::error::BacktestError;
use crate::json::Json;
use crate::number::PyNumber;
use crate::TURNOVER_DEFINITION;

/// Order side (`"buy"` / `"sell"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// `OrderSide.Buy` (vectorbt value 0).
    Buy,
    /// `OrderSide.Sell` (vectorbt value 1).
    Sell,
}

impl Side {
    /// `"buy"` / `"sell"` as emitted in the `orders` detail.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
        }
    }
}

/// One row of `details[*].orders` (`date, symbol, side, quantity, price, fees`).
#[derive(Debug, Clone, PartialEq)]
pub struct SimOrder {
    /// Execution date (`close.index[idx].date().isoformat()`).
    pub date: String,
    /// Column symbol (`close.columns[col]`).
    pub symbol: String,
    /// `"buy"` or `"sell"`.
    pub side: Side,
    /// Filled quantity (`row.size`).
    pub quantity: f64,
    /// Execution price (`row.price`; opening price with no slippage).
    pub price: f64,
    /// Fees paid (`row.fees`).
    pub fees: f64,
}

impl SimOrder {
    /// Python dict insertion order: `date, symbol, side, quantity, price, fees`.
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("date", Json::str(self.date.clone())),
            ("symbol", Json::str(self.symbol.clone())),
            ("side", Json::str(self.side.as_str())),
            ("quantity", Json::Float(self.quantity)),
            ("price", Json::Float(self.price)),
            ("fees", Json::Float(self.fees)),
        ])
    }
}

/// One row of `details[*].daily` for an evaluated session.
#[derive(Debug, Clone, PartialEq)]
pub struct SimDay {
    /// Evaluation date (`close.index[i].date().isoformat()`).
    pub date: String,
    /// `Portfolio.value()` at the row.
    pub equity: f64,
    /// `equity / initial_cash`.
    pub net_value: f64,
    /// Shared group cash at the row.
    pub cash: f64,
    /// Per-symbol positions at the row (column order).
    pub holdings: Vec<(String, f64)>,
    /// Target weights (`None` when the target row is all NaN).
    pub target_weights: Option<Vec<(String, f64)>>,
    /// Target quantities (`None` when the target row is all NaN).
    pub target_quantities: Option<Vec<(String, f64)>>,
    /// `holdings * opening / opening_value` at the row.
    pub actual_open_weights: Vec<(String, f64)>,
    /// `partial_or_unfilled` flag.
    pub partial_or_unfilled: bool,
}

fn map_object(pairs: &[(String, f64)]) -> Json {
    Json::Object(
        pairs
            .iter()
            .map(|(key, value)| (key.clone(), Json::Float(*value)))
            .collect(),
    )
}

impl SimDay {
    /// Python dict insertion order: `date, equity, net_value, cash, holdings,
    /// target_weights, target_quantities, actual_open_weights, partial_or_unfilled`.
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("date", Json::str(self.date.clone())),
            ("equity", Json::Float(self.equity)),
            ("net_value", Json::Float(self.net_value)),
            ("cash", Json::Float(self.cash)),
            ("holdings", map_object(&self.holdings)),
            (
                "target_weights",
                self.target_weights
                    .as_deref()
                    .map(map_object)
                    .unwrap_or(Json::Null),
            ),
            (
                "target_quantities",
                self.target_quantities
                    .as_deref()
                    .map(map_object)
                    .unwrap_or(Json::Null),
            ),
            ("actual_open_weights", map_object(&self.actual_open_weights)),
            ("partial_or_unfilled", Json::Bool(self.partial_or_unfilled)),
        ])
    }
}

/// Summary metrics for one `(period, allocation, bps)` simulation.
#[derive(Debug, Clone, PartialEq)]
pub struct SimMetrics {
    /// Initial cash with its original Python `int`/`float` identity.
    pub initial_cash: PyNumber,
    /// Final equity (last row of `Portfolio.value()`).
    pub final_equity: f64,
    /// `final_equity / initial_cash - 1` (float).
    pub total_return: f64,
    /// Annualised return, or `None` when `annual_log >= 700`.
    pub annualized_return: Option<f64>,
    /// Maximum drawdown over all rows (including the prior-close row).
    pub max_drawdown: f64,
    /// `sum(quantity * price) / mean(equity[1:])`.
    pub turnover: f64,
    /// Constant definition text.
    pub turnover_definition: &'static str,
    /// Sum of fees (an int `0` in JSON when `order_count == 0`, float otherwise).
    pub cost: f64,
    /// Number of filled orders.
    pub order_count: usize,
    /// Number of evaluation rows flagged `partial_or_unfilled`.
    pub partial_days: usize,
}

impl SimMetrics {
    /// Python dict insertion order: `initial_cash, final_equity, total_return,
    /// annualized_return, max_drawdown, turnover, turnover_definition, cost, order_count,
    /// partial_days`. `cost` is the integer `0` only when there are no orders (Python
    /// `sum(())`); `initial_cash` keeps its input int/float type.
    pub fn to_json(&self) -> Json {
        let cost = if self.order_count == 0 {
            Json::Int("0".to_string())
        } else {
            Json::Float(self.cost)
        };
        Json::object(vec![
            ("initial_cash", self.initial_cash.to_json()),
            ("final_equity", Json::Float(self.final_equity)),
            ("total_return", Json::Float(self.total_return)),
            (
                "annualized_return",
                self.annualized_return
                    .map(Json::Float)
                    .unwrap_or(Json::Null),
            ),
            ("max_drawdown", Json::Float(self.max_drawdown)),
            ("turnover", Json::Float(self.turnover)),
            ("turnover_definition", Json::str(self.turnover_definition)),
            ("cost", cost),
            ("order_count", Json::Int(self.order_count.to_string())),
            ("partial_days", Json::Int(self.partial_days.to_string())),
        ])
    }
}

/// `details[period][label]`: `daily` then `orders`.
#[derive(Debug, Clone, PartialEq)]
pub struct SimDetail {
    /// Evaluated rows (`i = 1..len`).
    pub daily: Vec<SimDay>,
    /// Filled orders in record order.
    pub orders: Vec<SimOrder>,
}

impl SimDetail {
    /// Python dict insertion order: `daily, orders`.
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            (
                "daily",
                Json::Array(self.daily.iter().map(SimDay::to_json).collect()),
            ),
            (
                "orders",
                Json::Array(self.orders.iter().map(SimOrder::to_json).collect()),
            ),
        ])
    }
}

fn same_shape(close: &SymbolFrame, other: &SymbolFrame) -> bool {
    close.len() == other.len() && close.columns() == other.columns()
}

/// Scalar `np.maximum(a, b)` as used by `np.maximum.accumulate` and `.max()`: NaN wins over
/// any value (NumPy propagates NaN instead of skipping it).
fn numpy_maximum(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a >= b {
        a
    } else {
        b
    }
}

/// Run one simulation (`backtest.simulate`).
///
/// The first row of the matrices is prior-close valuation only; rows `1..` are evaluated and
/// appear in `daily`. `initial_cash` keeps its Python `int`/`float` identity for the output
/// dictionaries; `fee` is the per-order proportional fee (`bps / 10000`).
///
/// Typed-domain guards (not Python error paths): `close`, `opening` and `targets` must have
/// the same rows and columns in the same order (pandas would align labels and broadcast in
/// some mismatches); an empty matrix returns `ValueError` (the original raises an internal
/// numba `TypingError`). A single-row matrix reproduces the original
/// `ZeroDivisionError: float division by zero`.
pub fn simulate(
    close: &SymbolFrame,
    opening: &SymbolFrame,
    targets: &SymbolFrame,
    initial_cash: &PyNumber,
    fee: f64,
) -> Result<(SimMetrics, SimDetail), BacktestError> {
    if !same_shape(close, targets) || !same_shape(close, opening) {
        return Err(BacktestError::value(
            "simulate inputs must share the same rows and column order",
        ));
    }
    let rows = close.len();
    let columns = close.columns();
    let symbols: Vec<String> = columns.to_vec();
    let initial_cash_f64 = initial_cash
        .to_f64()
        .ok_or_else(|| BacktestError::overflow("int too large to convert to float"))?;
    if rows == 0 {
        return Err(BacktestError::value(
            "simulate requires at least one row (empty input is outside the typed domain)",
        ));
    }

    // vectorbt's `InitCashMode` (0 = Auto, 1 = AutoAlign): `from_orders` treats a Python
    // `int` equal to 0 or 1 as "auto" initial cash, runs the simulation with `np.inf` cash,
    // and later reports `get_init_cash()` from the order cash flows (1.0 when no order ever
    // fills). With infinite cash every positive target on an evaluated row requests an
    // infinite long order and raises `Attempt to go in long direction infinitely`; a
    // completed auto-mode simulation therefore has no fills and reports 1.0.
    let init_cash_mode = match initial_cash {
        PyNumber::Int(int) => matches!(int.to_i64(), Some(0) | Some(1)),
        PyNumber::Float(_) => false,
    };
    let simulation_init_cash = if init_cash_mode {
        f64::INFINITY
    } else {
        initial_cash_f64
    };
    let report_init_cash = if init_cash_mode {
        1.0
    } else {
        initial_cash_f64
    };

    let book = run_book(
        close,
        opening,
        targets,
        simulation_init_cash,
        report_init_cash,
        fee,
    )?;

    let orders: Vec<SimOrder> = book
        .fills
        .iter()
        .map(|fill| SimOrder {
            date: format_date(close.index()[fill.idx].date),
            symbol: symbols[fill.col].clone(),
            side: fill.side,
            quantity: fill.size,
            price: fill.price,
            fees: fill.fees,
        })
        .collect();

    let close_values = close.values();
    let opening_values = opening.values();
    let target_values = targets.values();

    let mut daily: Vec<SimDay> = Vec::with_capacity(rows.saturating_sub(1));
    for i in 1..rows {
        // `(holdings.iloc[i] * opening.iloc[i]).sum()` is pandas' sum with skipna=True:
        // NaN products become 0.0 before NumPy's pairwise sum.
        let products: Vec<f64> = (0..columns.len())
            .map(|col| {
                let product = book.holdings[i][col] * opening_values[i][col];
                if product.is_nan() {
                    0.0
                } else {
                    product
                }
            })
            .collect();
        let opening_value = book.cash[i] + pairwise_sum(&products);
        let target_row = &target_values[i];
        let has_target = target_row.iter().any(|value| !value.is_nan());
        let quantities: Vec<f64> = (0..columns.len())
            .map(|col| (target_row[col] * book.equity[i - 1]) / close_values[i - 1][col])
            .collect();
        let partial = has_target && !allclose(&book.holdings[i], &quantities, 1e-8, 1e-8);
        let holdings: Vec<(String, f64)> = symbols
            .iter()
            .enumerate()
            .map(|(col, symbol)| (symbol.clone(), book.holdings[i][col]))
            .collect();
        let target_weights: Option<Vec<(String, f64)>> = if has_target {
            Some(
                symbols
                    .iter()
                    .enumerate()
                    .map(|(col, symbol)| (symbol.clone(), target_row[col]))
                    .collect(),
            )
        } else {
            None
        };
        let target_quantities: Option<Vec<(String, f64)>> = if has_target {
            Some(
                symbols
                    .iter()
                    .enumerate()
                    .map(|(col, symbol)| (symbol.clone(), quantities[col]))
                    .collect(),
            )
        } else {
            None
        };
        let actual_open_weights: Vec<(String, f64)> = symbols
            .iter()
            .enumerate()
            .map(|(col, symbol)| {
                (
                    symbol.clone(),
                    (book.holdings[i][col] * opening_values[i][col]) / opening_value,
                )
            })
            .collect();
        daily.push(SimDay {
            date: format_date(close.index()[i].date),
            equity: book.equity[i],
            net_value: book.equity[i] / initial_cash_f64,
            cash: book.cash[i],
            holdings,
            target_weights,
            target_quantities,
            actual_open_weights,
            partial_or_unfilled: partial,
        });
    }

    let final_equity = book.equity[rows - 1];
    let ratio = final_equity / initial_cash_f64;
    let total_return = ratio - 1.0;
    // math.log(ratio) first (ValueError: math domain error for ratio <= 0), then
    // * 252 / (len(values) - 1); a single-row input divides 0.0 by the integer 0.
    if ratio.is_nan() {
        // math.log(nan) is nan; the annualised value becomes None below.
    } else if ratio <= 0.0 {
        return Err(BacktestError::value("math domain error"));
    }
    let logged = if ratio.is_nan() {
        f64::NAN
    } else if ratio == f64::INFINITY {
        f64::INFINITY
    } else {
        ratio.ln()
    };
    if rows == 1 {
        return Err(BacktestError::zero_division("float division by zero"));
    }
    let annual_log = logged * 252.0 / (rows - 1) as f64;
    let annualized_return = if annual_log < 700.0 {
        Some(annual_log.exp_m1())
    } else {
        None
    };

    // `(1 - values / np.maximum.accumulate(values)).max()`: NumPy propagates NaN through
    // both `maximum.accumulate` and `.max()`, unlike the comparison loop used before.
    let mut running_max = book.equity[0];
    let mut max_drawdown = 1.0 - book.equity[0] / running_max;
    for value in &book.equity[1..] {
        running_max = numpy_maximum(running_max, *value);
        let drawdown = 1.0 - *value / running_max;
        max_drawdown = numpy_maximum(max_drawdown, drawdown);
    }

    let turnover_numerator = if orders.is_empty() {
        0.0
    } else {
        neumaier_sum(orders.iter().map(|order| order.quantity * order.price))
    };
    let mean_equity = numpy_mean(&book.equity[1..]);
    if mean_equity == 0.0 {
        return Err(BacktestError::zero_division("float division by zero"));
    }
    let turnover = turnover_numerator / mean_equity;
    let cost = neumaier_sum(orders.iter().map(|order| order.fees));
    let partial_days = daily.iter().filter(|day| day.partial_or_unfilled).count();

    let metrics = SimMetrics {
        initial_cash: initial_cash.clone(),
        final_equity,
        total_return,
        annualized_return,
        max_drawdown,
        turnover,
        turnover_definition: TURNOVER_DEFINITION,
        cost,
        order_count: orders.len(),
        partial_days,
    };
    Ok((metrics, SimDetail { daily, orders }))
}

/// Convert a typed [`SimMetrics`] into the crate's [`Json`] tree (used by `run_backtest`).
pub(crate) fn metrics_to_json(metrics: &SimMetrics) -> Json {
    metrics.to_json()
}

/// Convert a typed [`SimDetail`] into the crate's [`Json`] tree.
pub(crate) fn detail_to_json(detail: &SimDetail) -> Json {
    detail.to_json()
}
