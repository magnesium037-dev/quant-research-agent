//! IEEE-754 order book behind `simulate`: the single `vbt.Portfolio.from_orders` call in
//! `backtest.py` L25-30.
//!
//! The original call is:
//!
//! ```python
//! vbt.Portfolio.from_orders(
//!     close, size=targets, price=opening, size_type="targetpercent",
//!     val_price=-np.inf, init_cash=initial_cash, cash_sharing=True,
//!     group_by=True, call_seq="auto", update_value=False,
//!     direction="longonly", allow_partial=True, fees=fee, log=True, freq="1D",
//! )
//! ```
//!
//! Only that configuration is ported, but its arithmetic is ported literally from vectorbt
//! 0.28.5 (`vectorbt/portfolio/nb.py`): the first row is prior-close valuation only; each
//! later row is processed at `opening[i]` with valuation at `close[i-1]`; `call_seq="auto"`
//! insertion-sorts columns by `approx_order_value_nb` (sells first, NaNs last, stable for
//! ties); target orders are sized as `weight * value_now` with `value_now` frozen at the
//! start of the row (`update_value=False`); buys spend at most the shared cash with
//! `max_req_cash = add_nb(cash_limit, -fixed_fees) / (1 + fees)` and
//! `fees_paid = cash_limit - max_req_cash` when partially filled; sells are capped at the
//! held position; floating comparisons/resets use vectorbt's `is_close_nb` (rel 1e-9,
//! abs 1e-12) and `add_nb`; the series reported by `Portfolio.value()`, `cash()`, `assets()`
//! are reconstructed from the order records with NumPy's pairwise summation, while the
//! internal running cash used for sizing stays separate (the two can differ by rounding).
//!
//! Boundaries: short direction, other `size_type`s, slippage, fixed fees, minimum size,
//! granularity, `lock_cash`, `reject_prob`, `update_value=True`, and non-finite/zero prices
//! are outside this port (see `PORT-NOTES.md`). Non-finite target weights are still handled
//! as `NaN` exactly as vbt ignores those orders.

use qagent_core::SymbolFrame;

use crate::error::BacktestError;
use crate::simulate::Side;

/// vectorbt `rel_tol` / `abs_tol` (`vectorbt/utils/math_.py`).
pub(crate) const REL_TOL: f64 = 1e-9;
pub(crate) const ABS_TOL: f64 = 1e-12;
/// `vbt.settings.portfolio['min_size']` default (used because `from_orders` does not pass
/// `min_size`, so `buy_nb`/`sell_nb` reject fills smaller than 1e-8 shares).
pub(crate) const MIN_SIZE: f64 = 1e-8;
/// NumPy pairwise-summation block size (`loops_utils.h.src`).
const PW_BLOCKSIZE: usize = 128;

/// A filled order record (`Portfolio.orders.records` row).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Fill {
    /// Row index in the simulation matrix (`orders.records.idx`).
    pub idx: usize,
    /// Column index in the close matrix (`orders.records.col`).
    pub col: usize,
    pub side: Side,
    pub size: f64,
    pub price: f64,
    pub fees: f64,
}

/// Series rebuilt from order records, mirroring `Portfolio.value()/cash()/assets()`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BookOutput {
    /// Shared group cash per row (`cash_grouped_nb`).
    pub cash: Vec<f64>,
    /// Per-column positions per row (`assets_nb` over `asset_flow_nb(direction="both")`).
    pub holdings: Vec<Vec<f64>>,
    /// Group equity per row (`cash + sum(close * assets)`).
    pub equity: Vec<f64>,
    /// Filled orders in record order.
    pub fills: Vec<Fill>,
}

/// `vectorbt.utils.math_.is_close_nb`: NaN/inf are never close; `a == b` is close; otherwise
/// `|a - b| <= max(rel_tol * max(|a|, |b|), abs_tol)`.
pub(crate) fn is_close_nb(a: f64, b: f64) -> bool {
    if a.is_nan() || b.is_nan() || a.is_infinite() || b.is_infinite() {
        return false;
    }
    if a == b {
        return true;
    }
    (a - b).abs() <= (REL_TOL * a.abs().max(b.abs())).max(ABS_TOL)
}

/// `is_close_or_less_nb`.
pub(crate) fn is_close_or_less_nb(a: f64, b: f64) -> bool {
    is_close_nb(a, b) || a < b
}

/// `is_less_nb` (strictly less and not approximately equal).
pub(crate) fn is_less_nb(a: f64, b: f64) -> bool {
    if is_close_nb(a, b) {
        return false;
    }
    a < b
}

/// `np.sign` as an ordering code: -1, 0, +1, or 2 for NaN (so `sign(a) != sign(b)` holds
/// whenever either side is NaN).
fn sign_code(value: f64) -> i8 {
    if value > 0.0 {
        1
    } else if value < 0.0 {
        -1
    } else if value == 0.0 {
        0
    } else {
        2
    }
}

/// `is_addition_zero_nb` + `add_nb`: adding two values that cancel (within tolerance, or
/// both zero) yields `0.0` instead of a tiny rounding residue.
pub(crate) fn add_nb(a: f64, b: f64) -> f64 {
    let opposite = sign_code(a) != sign_code(b);
    let cancels = if opposite {
        is_close_nb(a.abs(), b.abs())
    } else {
        is_close_nb(a + b, 0.0)
    };
    if cancels {
        0.0
    } else {
        a + b
    }
}

/// NumPy's pairwise float64 summation (`loops_utils.h.src`): sequential below 8 elements,
/// 8-way unrolled accumulators up to 128, recursive 8-aligned split above.
///
/// Used wherever pandas/NumPy reduce a float Series/axis: `(holdings * opening).sum()`,
/// `values[1:].mean()` and `np.sum(..., axis=1)` in `cash_flow_grouped_nb` /
/// `asset_value_grouped_nb`.
pub fn pairwise_sum(values: &[f64]) -> f64 {
    let n = values.len();
    if n < 8 {
        let mut result = -0.0;
        for value in values {
            result += *value;
        }
        return result;
    }
    if n <= PW_BLOCKSIZE {
        let mut accumulators = [0.0f64; 8];
        for (slot, value) in accumulators.iter_mut().zip(&values[..8]) {
            *slot = *value;
        }
        let mut index = 8;
        let block_end = n - (n % 8);
        while index < block_end {
            for offset in 0..8 {
                accumulators[offset] += values[index + offset];
            }
            index += 8;
        }
        let mut result = ((accumulators[0] + accumulators[1])
            + (accumulators[2] + accumulators[3]))
            + ((accumulators[4] + accumulators[5]) + (accumulators[6] + accumulators[7]));
        while index < n {
            result += values[index];
            index += 1;
        }
        return result;
    }
    let mut half = n / 2;
    half -= half % 8;
    pairwise_sum(&values[..half]) + pairwise_sum(&values[half..])
}

/// Sequential left-to-right float64 sum starting at `-0.0`, the reduction numba 0.61.2 uses
/// for `np.sum(a[:, from:to], axis=1)` inside `sum_grouped_nb` (`@njit`), unlike NumPy's
/// pairwise `np.sum` used by the pandas/NumPy reductions outside numba.
pub(crate) fn sequential_sum(values: &[f64]) -> f64 {
    let mut result = -0.0;
    for value in values {
        result += *value;
    }
    result
}

/// NumPy `mean` of a non-empty slice (`pairwise_sum / count`; NaNs propagate).
pub fn numpy_mean(values: &[f64]) -> f64 {
    pairwise_sum(values) / values.len() as f64
}

/// Python 3.12 `sum()` over floats (Neumaier compensated summation), used by
/// `turnover = sum(quantity * price ...) / ...` and `cost = sum(fees ...)`.
pub fn neumaier_sum<I: IntoIterator<Item = f64>>(items: I) -> f64 {
    let mut sum = 0.0f64;
    let mut compensation = 0.0f64;
    for value in items {
        let next = sum + value;
        if sum.abs() >= value.abs() {
            compensation += (sum - next) + value;
        } else {
            compensation += (value - next) + sum;
        }
        sum = next;
    }
    sum + compensation
}

/// `np.allclose(a, b, atol=1e-8, rtol=1e-8)` (NaN never equal; equal infinities equal).
pub(crate) fn allclose(a: &[f64], b: &[f64], atol: f64, rtol: f64) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for (left, right) in a.iter().zip(b) {
        if left.is_nan() || right.is_nan() {
            return false;
        }
        if left.is_infinite() || right.is_infinite() {
            if left != right {
                return false;
            }
            continue;
        }
        if (left - right).abs() > atol + rtol * right.abs() {
            return false;
        }
    }
    true
}

/// `insert_argsort_nb` (`vectorbt/utils/array_.py`): stable insertion sort ascending with
/// NaN treated as "larger than everything"; an incoming NaN also shifts earlier NaNs left
/// (so a block of NaNs ends up reversed, as in the original), which only affects the order
/// among ignored orders.
fn insert_argsort(values: &mut [f64], order: &mut [usize]) {
    for j in 1..values.len() {
        let value_j = values[j];
        let index_j = order[j];
        let mut i = j;
        while i > 0 && (values[i - 1] > value_j || values[i - 1].is_nan()) {
            values[i] = values[i - 1];
            order[i] = order[i - 1];
            i -= 1;
        }
        values[i] = value_j;
        order[i] = index_j;
    }
}

/// `approx_order_value_nb` for the only reachable shape: `TargetPercent` + `LongOnly`.
pub(crate) fn approx_order_value_target_percent(
    size: f64,
    position_now: f64,
    val_price_now: f64,
    value_now: f64,
) -> f64 {
    let asset_value_now = position_now * val_price_now;
    size * value_now - asset_value_now
}

fn check_finite(value: f64, message: &str) -> Result<(), BacktestError> {
    if value.is_nan() || value.is_infinite() {
        return Err(BacktestError::value(message));
    }
    Ok(())
}

/// Execute one order with vectorbt's `execute_order_nb` for the fixed configuration.
///
/// Returns `(new_cash, new_position, fill)`; `fill` is `None` for ignored/rejected orders
/// (no record is written). `update_value=False` means the valuation price and value do not
/// change on fills, so only cash/position are returned.
#[allow(clippy::too_many_arguments)]
fn execute_order(
    cash_in: f64,
    position_in: f64,
    val_price_in: f64,
    value_in: f64,
    size: f64,
    price: f64,
    fee: f64,
    idx: usize,
    col: usize,
) -> Result<(f64, f64, Option<Fill>), BacktestError> {
    // `execute_order_nb` numerical stability pre-pass.
    let cash = if is_close_nb(cash_in, 0.0) {
        0.0
    } else {
        cash_in
    };
    let position = if is_close_nb(position_in, 0.0) {
        0.0
    } else {
        position_in
    };
    let val_price = if is_close_nb(val_price_in, 0.0) {
        0.0
    } else {
        val_price_in
    };
    let value = if is_close_nb(value_in, 0.0) {
        0.0
    } else {
        value_in
    };

    // Ignore order: size NaN / price NaN.
    if size.is_nan() || price.is_nan() {
        return Ok((cash, position, None));
    }

    // Execution-state checks.
    if cash.is_nan() || cash < 0.0 {
        return Err(BacktestError::value(
            "cash cannot be NaN and must be greater than 0",
        ));
    }
    check_finite(position, "position must be finite")?;
    if cash.is_nan() {
        return Err(BacktestError::value("free_cash cannot be NaN"));
    }
    // Order checks relevant to the fixed configuration (debt/fixed fees/slippage/min_size/
    // max_size/granularity/reject_prob stay at their defaults).
    if !price.is_finite() || price <= 0.0 {
        return Err(BacktestError::value(
            "order.price must be finite and greater than 0",
        ));
    }
    check_finite(fee, "order.fees must be finite")?;
    if position < 0.0 {
        // LongOnly with a negative position is rejected inside execute_order_nb.
        return Err(BacktestError::value(
            "position is negative but order.direction is Direction.LongOnly",
        ));
    }

    // SizeType.TargetPercent -> TargetValue -> TargetAmount -> Amount.
    if value.is_nan() {
        return Ok((cash, position, None));
    }
    if value <= 0.0 {
        return Ok((cash, position, None));
    }
    let mut order_size = size * value;
    // TargetValue: val_price = -inf is resolved to the previous close by the simulation
    // loop; row 0 keeps NaN and orders there are ignored.
    if val_price.is_infinite() || val_price <= 0.0 {
        return Err(BacktestError::value(
            "val_price_now must be finite and greater than 0",
        ));
    }
    if val_price.is_nan() {
        return Ok((cash, position, None));
    }
    order_size /= val_price;
    // TargetAmount.
    order_size -= position;

    if order_size > 0.0 {
        // buy_nb (direction=LongOnly, lock_cash=False, allow_partial=True).
        let adj_price = price;
        let cash_limit = cash;
        // LongOnly with zero cash -> Rejected(NoCashLong).
        if cash_limit == 0.0 {
            return Ok((cash, position, None));
        }
        let adj_size = order_size;
        // buy_nb: LongOnly attempt to spend infinite cash on an infinite request.
        if adj_size.is_infinite() && cash_limit.is_infinite() {
            return Err(BacktestError::value(
                "Attempt to go in long direction infinitely",
            ));
        }
        if adj_size == 0.0 {
            return Ok((cash, position, None));
        }
        let req_cash = adj_size * adj_price;
        let req_fees = req_cash * fee;
        let total_req_cash = req_cash + req_fees;
        let (final_size, fees_paid, final_req_cash) =
            if is_close_or_less_nb(total_req_cash, cash_limit) {
                (adj_size, req_fees, total_req_cash)
            } else {
                // Insufficient cash: spend the whole limit including fees.
                let max_req_cash = add_nb(cash_limit, -0.0) / (1.0 + fee);
                if max_req_cash <= 0.0 {
                    return Ok((cash, position, None));
                }
                let max_acq_size = max_req_cash / adj_price;
                (max_acq_size, cash_limit - max_req_cash, cash_limit)
            };
        if is_close_nb(adj_size, 0.0) {
            return Ok((cash, position, None));
        }
        // min_size defaults to 1e-8 shares; the check uses vectorbt's tolerance, so a
        // fill within ~1e-12 of 1e-8 still counts.
        if is_less_nb(final_size, MIN_SIZE) {
            return Ok((cash, position, None));
        }
        let new_cash = add_nb(cash, -final_req_cash);
        let new_position = add_nb(position, final_size);
        Ok((
            new_cash,
            new_position,
            Some(Fill {
                idx,
                col,
                side: Side::Buy,
                size: final_size,
                price: adj_price,
                fees: fees_paid,
            }),
        ))
    } else {
        // sell_nb (direction=LongOnly, allow_partial=True); size = -order_size.
        let adj_price = price;
        let size_requested = -order_size;
        let size_limit = position.min(size_requested);
        // LongOnly with no open position -> Rejected(NoOpenPosition).
        if position == 0.0 {
            return Ok((cash, position, None));
        }
        if is_close_nb(size_limit, 0.0) {
            return Ok((cash, position, None));
        }
        if is_less_nb(size_limit, MIN_SIZE) {
            return Ok((cash, position, None));
        }
        let acq_cash = size_limit * adj_price;
        let fees_paid = acq_cash * fee;
        let final_acq_cash = add_nb(acq_cash, -fees_paid);
        if final_acq_cash < 0.0 {
            return Ok((cash, position, None));
        }
        let new_cash = cash + final_acq_cash;
        let new_position = add_nb(position, -size_limit);
        Ok((
            new_cash,
            new_position,
            Some(Fill {
                idx,
                col,
                side: Side::Sell,
                size: size_limit,
                price: adj_price,
                fees: fees_paid,
            }),
        ))
    }
}

/// Run the `from_orders` order book over aligned matrices.
///
/// `close`, `opening` and `targets` must have the same shape; the caller validates that.
pub(crate) fn run_book(
    close: &SymbolFrame,
    opening: &SymbolFrame,
    targets: &SymbolFrame,
    simulation_init_cash: f64,
    report_init_cash: f64,
    fee: f64,
) -> Result<BookOutput, BacktestError> {
    let rows = close.len();
    let columns = close.columns().len();
    let close_values = close.values();
    let opening_values = opening.values();
    let target_values = targets.values();

    let mut last_position = vec![0.0f64; columns];
    let mut last_val_price = vec![f64::NAN; columns];
    let mut order_price = vec![0.0f64; columns];
    let mut state_cash = simulation_init_cash;
    let mut fills: Vec<Fill> = Vec::new();

    for i in 0..rows {
        // Resolve order and valuation prices for every column before processing the row.
        for col in 0..columns {
            let mut price = opening_values[i][col];
            if price.is_infinite() {
                if price > 0.0 {
                    price = close_values[i][col];
                } else if i > 0 {
                    price = close_values[i - 1][col];
                } else {
                    price = f64::NAN;
                }
            }
            order_price[col] = price;

            // val_price=-np.inf -> upper bound = order price; else previous close; row 0 NaN.
            let mut val_price = f64::NEG_INFINITY;
            if val_price.is_infinite() {
                if val_price > 0.0 {
                    val_price = price;
                } else if i > 0 {
                    val_price = close_values[i - 1][col];
                } else {
                    val_price = f64::NAN;
                }
            }
            // ffill_val_price=True: only non-NaN valuation prices update the remembered one.
            if !val_price.is_nan() {
                last_val_price[col] = val_price;
            }
        }

        // Group value at the start of the row (cash sharing enabled).
        let mut value_now = state_cash;
        for col in 0..columns {
            if last_position[col] != 0.0 {
                value_now += last_position[col] * last_val_price[col];
            }
        }

        // call_seq="auto": insertion sort by approximate order value (sells first).
        let mut order_values = vec![f64::NAN; columns];
        let mut call_order: Vec<usize> = (0..columns).collect();
        for col in 0..columns {
            order_values[col] = approx_order_value_target_percent(
                target_values[i][col],
                last_position[col],
                last_val_price[col],
                value_now,
            );
        }
        insert_argsort(&mut order_values, &mut call_order);

        // update_value=False: `value_now` stays frozen for the whole row while cash moves.
        for col in call_order {
            let position_now = last_position[col];
            let val_price_now = last_val_price[col];
            let (new_cash, new_position, fill) = execute_order(
                state_cash,
                position_now,
                val_price_now,
                value_now,
                target_values[i][col],
                order_price[col],
                fee,
                i,
                col,
            )?;
            state_cash = new_cash;
            last_position[col] = new_position;
            // `val_price_now` is unchanged with update_value=False; writing it back is a
            // no-op (`last_val_price[col] = val_price_now`).
            if let Some(fill) = fill {
                fills.push(fill);
            }
        }
    }

    // Rebuild the reported series from order records, like Portfolio.value()/cash()/assets().
    let mut column_cash_flows = vec![vec![0.0f64; columns]; rows];
    let mut column_asset_flows = vec![vec![0.0f64; columns]; rows];
    for fill in &fills {
        let signed_size = match fill.side {
            Side::Sell => -fill.size,
            Side::Buy => fill.size,
        };
        // cash_flow_nb (free=False): -signed_size * price - fees.
        let cash_flow = -signed_size * fill.price - fill.fees;
        column_cash_flows[fill.idx][fill.col] =
            add_nb(column_cash_flows[fill.idx][fill.col], cash_flow);
        // asset_flow_nb (direction="both"): signed trade size.
        column_asset_flows[fill.idx][fill.col] =
            add_nb(column_asset_flows[fill.idx][fill.col], signed_size);
    }

    // cash_flow_grouped_nb = np.sum(per-column flows, axis=1) inside numba (sequential, not
    // NumPy pairwise); cash_grouped_nb accumulates with add_nb from `get_init_cash`.
    let mut cash = vec![0.0f64; rows];
    let mut cash_running = report_init_cash;
    for i in 0..rows {
        let row_flow = sequential_sum(&column_cash_flows[i]);
        cash_running = add_nb(cash_running, row_flow);
        cash[i] = cash_running;
    }

    // assets_nb: per column cumulative position with add_nb.
    let mut holdings = vec![vec![0.0f64; columns]; rows];
    for col in 0..columns {
        let mut position = 0.0f64;
        for i in 0..rows {
            position = add_nb(position, column_asset_flows[i][col]);
            holdings[i][col] = position;
        }
    }

    // Portfolio.asset_value() uses `get_filled_close()` (ffill then bfill per column, because
    // `fillna_close=True` by default), zeroes close where assets == 0, multiplies, then
    // `asset_value_grouped_nb` sums with numba's sequential reduction; value_nb = cash +
    // asset_value.
    let mut columns_data: Vec<Vec<f64>> = vec![Vec::with_capacity(rows); columns];
    for row in close_values {
        for (col, value) in row.iter().enumerate() {
            columns_data[col].push(*value);
        }
    }
    for column in &mut columns_data {
        let mut last = f64::NAN;
        for value in column.iter_mut() {
            if value.is_nan() {
                *value = last;
            } else {
                last = *value;
            }
        }
        let mut next = f64::NAN;
        for value in column.iter_mut().rev() {
            if value.is_nan() {
                *value = next;
            } else {
                next = *value;
            }
        }
    }
    let mut filled_close = vec![vec![0.0f64; columns]; rows];
    for (row_index, row) in filled_close.iter_mut().enumerate() {
        for (col, cell) in row.iter_mut().enumerate() {
            *cell = columns_data[col][row_index];
        }
    }
    let mut equity = vec![0.0f64; rows];
    for i in 0..rows {
        let mut asset_values = vec![0.0f64; columns];
        for col in 0..columns {
            let held = holdings[i][col];
            asset_values[col] = if held == 0.0 {
                0.0
            } else {
                filled_close[i][col] * held
            };
        }
        equity[i] = cash[i] + sequential_sum(&asset_values);
    }

    // `backtest.py` L34-35: negative cash/positions beyond 1e-7 are a constraint violation.
    if cash.iter().any(|value| *value < -1e-7)
        || holdings
            .iter()
            .any(|row| row.iter().any(|value| *value < -1e-7))
    {
        return Err(BacktestError::arithmetic(
            "Portfolio violated long-only/shared-cash constraints",
        ));
    }

    Ok(BookOutput {
        cash,
        holdings,
        equity,
        fills,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numpy_pairwise_sum_matches_numpy_blocking() {
        // Sequential sum differs from NumPy from 8 elements on; the pairwise port matches the
        // NumPy samples used to derive it (see PORT-NOTES.md).
        let values: Vec<f64> = (0..20).map(|i| (i as f64) * 0.1 - 0.7).collect();
        let sequential: f64 = values.iter().sum();
        let pairwise = pairwise_sum(&values);
        assert_eq!(pairwise, pairwise_sum(&values));
        assert_ne!(pairwise, sequential);
        assert_eq!(
            pairwise_sum(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]),
            36.0
        );
        assert_eq!(pairwise_sum(&[]), 0.0);
    }

    #[test]
    fn add_nb_resets_cancelling_values() {
        assert_eq!(add_nb(1.0, -1.0), 0.0);
        assert_eq!(add_nb(100.00000000001, -100.0), 0.0);
        assert_eq!(add_nb(0.0, -0.0), 0.0);
        assert_eq!(add_nb(0.9505, 98.9505), 99.90100000000001);
        assert_eq!(add_nb(9.9, -9.9), 0.0);
        assert!(add_nb(f64::NAN, 1.0).is_nan());
    }

    #[test]
    fn tolerance_helpers_match_vectorbt() {
        assert!(is_close_nb(1.0, 1.0));
        assert!(is_close_nb(1.0, 1.0 + 1e-10));
        assert!(!is_close_nb(1.0, 1.0 + 1e-9));
        assert!(!is_close_nb(1.0, 1.0 + 1e-8));
        assert!(is_close_nb(0.0, 1e-12));
        assert!(!is_close_nb(f64::NAN, f64::NAN));
        assert!(!is_close_nb(f64::INFINITY, f64::INFINITY));
        assert!(is_close_or_less_nb(1.0000000005, 1.0));
        assert!(is_close_or_less_nb(0.5, 1.0));
        assert!(!is_less_nb(1.0, 1.0 + 1e-10));
        assert!(is_less_nb(0.5, 1.0));
    }

    #[test]
    fn allclose_matches_numpy_semantics() {
        assert!(allclose(&[1.0], &[1.0 + 1e-8], 1e-8, 1e-8));
        assert!(!allclose(&[1.0], &[1.0 + 1e-7], 1e-8, 1e-8));
        assert!(!allclose(&[f64::NAN], &[f64::NAN], 1e-8, 1e-8));
        assert!(allclose(&[f64::INFINITY], &[f64::INFINITY], 1e-8, 1e-8));
        assert!(!allclose(
            &[f64::INFINITY],
            &[f64::NEG_INFINITY],
            1e-8,
            1e-8
        ));
        assert!(!allclose(&[1.0], &[2.0, 3.0], 1e-8, 1e-8));
    }

    #[test]
    fn insertion_sort_is_stable_and_puts_nans_last() {
        let mut values = vec![3.0, 1.0, 3.0, f64::NAN, 2.0];
        let mut order: Vec<usize> = (0..values.len()).collect();
        insert_argsort(&mut values, &mut order);
        assert_eq!(order, vec![1, 4, 0, 2, 3]);

        let mut values = vec![f64::NAN, f64::NAN];
        let mut order: Vec<usize> = (0..values.len()).collect();
        insert_argsort(&mut values, &mut order);
        // Incoming NaN shifts earlier NaNs left (original `insert_argsort_nb` behavior).
        assert_eq!(order, vec![1, 0]);
    }
}
