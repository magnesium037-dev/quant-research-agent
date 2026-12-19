//! `build_plan`, `plan_rebalance`, `persist_plan`: the conditional manual plan calculation.
//!
//! All arithmetic is the original's `Decimal` (28 significant digits, half-even) over the
//! validated numeric inputs; share quantities are integer lots of [`LOT`]; fees are rounded up to
//! cents (`ROUND_CEILING`, minimum commission); sale proceeds are conditional and never treated
//! as settled cash; buys are sized against the remaining cash after the reserve factor and only
//! depend on the sells listed in `depends_on_sales`. Nothing here fills an order.

use crate::decimal::Dec;
use crate::deps::{MarketData, SnapshotStore};
use crate::error::PlanningError;
use crate::model::{
    Allocation, FeeAssumptions, Order, Plan, PlanAction, PlanRow, PlanStatus, Portfolio, Position,
    QuoteBook, ReferencePrice, Side, TargetWeights, FINAL_WARNING, LOT,
};
use crate::number::{is_six_digit_symbol, neumaier_sum, Number};
use crate::time::{parse_iso, MarketTime};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::BTreeSet;

const REASON_DATA_BLOCKED: &str = "固定池信号数据不完整，暂不能形成策略方案。";
const REASON_DUE: &str = "本次为策略调仓日。";
const REASON_NOT_DUE: &str = "未到策略调仓日，等待下次执行；不按盘中变化临时换仓。";
const REASON_EXPIRED: &str = "本次执行交易日已收盘，原计划不再用于当日执行；等待下次调仓。";
const REASON_NO_PORTFOLIO: &str = "已有目标权重；计算份额差额需要 /portfolio 输入现金和持仓。";
const REASON_UNMANAGED: &str = "池外持仓保持未管理，不计入本策略权益，不产生卖出建议。";
const REASON_STALE_PORTFOLIO: &str = "请更新当日现金、持仓及可卖份额；旧持仓仅供查看。";
const REASON_QUOTES_BLOCKED: &str = "目标权重已算出，份额清单缺少有效实价。";
const REASON_ZERO_EQUITY: &str = "本策略可用权益为零，请提供可用现金或受管持仓。";
const REASON_ORDERS: &str = "按清单先卖后买，卖出完成后更新持仓重算买入；数量为参考价格下估算。";
const REASON_HOLD: &str = "当前份额无需或暂无法按交易单位调整，维持并核对限制项。";
const ERR_INVALID_WEIGHTS: &str = "非法目标权重";
const ERR_LONG_ONLY: &str = "计划违反现金或只做多约束";

/// A validated quote: `Decimal(str(latest_price))`, canonical `quote_time` isoformat and the
/// parsed instant (with the quote's own UTC offset, needed for `valid_until`).
#[derive(Debug, Clone)]
pub(crate) struct PriceInfo {
    pub(crate) price: Dec,
    pub(crate) quote_time: String,
    pub(crate) stamp: MarketTime,
}

/// `_prices(payload, symbols, now, recent)`.
///
/// Only finite non-negative prices `<= 1e10` are numeric-valid; `price <= 0` is rejected. For
/// `recent` quotes (plan construction) the quote must be in the market timezone's current date
/// and at most 300 s old (and not more than 60 s in the future); for review quotes the date is
/// not restricted and only the 60 s future bound applies. Returns valid prices in symbol order
/// and one error message per invalid symbol (same order).
pub(crate) fn prices(
    quotes: &QuoteBook,
    symbols: &[String],
    now: &MarketTime,
    recent: bool,
) -> (Vec<(String, PriceInfo)>, Vec<String>) {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    let missing = format!(
        "{{symbol}} 缺少{}有效实价",
        if recent {
            "当日五分钟内的"
        } else {
            "非未来且带来源时间的"
        }
    );
    for symbol in symbols {
        let row = quotes.data.iter().rev().find(|q| &q.symbol == symbol);
        let mut valid = None;
        if let Some(row) = row {
            let price = row
                .latest_price
                .filter(|p| p.is_finite() && (0.0..=1e10).contains(p) && *p > 0.0);
            if let (Some(price), Some(stamp)) =
                (price, row.quote_time.as_deref().and_then(parse_iso))
            {
                let date_ok = !recent || stamp.in_market().date_iso() == now.date_iso();
                let delta = now.micros_since(&stamp);
                let age_ok = delta >= -60_000_000 && (!recent || delta < 300_000_000);
                if date_ok && age_ok {
                    valid = Some(PriceInfo {
                        price: Dec::from_f64(price),
                        quote_time: stamp.isoformat(),
                        stamp,
                    });
                }
            }
        }
        match valid {
            Some(info) => out.push((symbol.clone(), info)),
            None => errors.push(missing.replace("{symbol}", symbol)),
        }
    }
    (out, errors)
}

/// `_fee(notional, rate, minimum)`.
pub(crate) fn fee(notional: &Dec, rate: &Dec, minimum: &Dec) -> Dec {
    if notional.is_zero() {
        return Dec::zero();
    }
    let product = notional.mul(rate);
    let chosen = if product.cmp(minimum) == Ordering::Less {
        minimum.clone()
    } else {
        product
    };
    chosen.quantize_cent_ceil()
}

fn base_plan(allocation: &Allocation, now: &MarketTime) -> Plan {
    Plan {
        strategy_id: allocation.strategy_id.clone(),
        strategy_version: allocation.strategy_version.clone(),
        universe_version: allocation.universe_version.clone(),
        price_basis: allocation.price_basis.clone(),
        signal_date: allocation.signal_date.clone(),
        execution_date: allocation.execution_date.clone(),
        next_execution_date: allocation.next_execution_date.clone(),
        snapshot_id: allocation.snapshot_id.clone(),
        source: allocation.source.clone(),
        generated_at: now.isoformat(),
        target_weights: allocation.target_weights.clone().unwrap_or_default(),
        cash_weight: allocation.cash_weight.clone(),
        orders: Vec::new(),
        rows: Vec::new(),
        warnings: allocation.warnings.clone(),
        execution_status: crate::model::ExecutionStatus::NotExecuted,
        reference_prices: Vec::new(),
        portfolio: None,
        status: PlanStatus::DataBlocked,
        action: PlanAction::DataBlocked,
        reason: String::new(),
        plan_id: String::new(),
        unmanaged_positions: None,
        equity: None,
        cash_before: None,
        fee_assumptions: None,
        quote_source: None,
        quote_fetched_at: None,
        cash_after_conditional_sales: None,
        estimated_cash_after: None,
        estimated_fees: None,
        valid_until: None,
        snapshot_payload: None,
    }
}

fn seal(mut plan: Plan) -> Result<Plan, PlanningError> {
    plan.seal()?;
    Ok(plan)
}

/// `build_plan(allocation, portfolio=None, quotes=None, now=None)`: pure calculation from
/// immutable inputs to a conditional manual plan.
///
/// * `now`: the execution/reference time; `None` reads the system clock in the market timezone.
/// * `portfolio`: validated snapshot; stale/future snapshots produce `needs_input` (never reused).
/// * `quotes`: quote payload; missing/stale/future/invalid quotes produce `quotes_blocked`.
///
/// Errors: missing `target_weights` (`KeyError: 'target_weights'`), invalid weights
/// (`ValueError: 非法目标权重`), or a violated cash/long-only invariant
/// (`ArithmeticError: 计划违反现金或只做多约束`).
pub fn build_plan(
    allocation: &Allocation,
    portfolio: Option<&Portfolio>,
    quotes: Option<&QuoteBook>,
    now: Option<&MarketTime>,
) -> Result<Plan, PlanningError> {
    let now = now
        .map(|t| t.in_market())
        .unwrap_or_else(MarketTime::now_market);
    let mut plan = base_plan(allocation, &now);

    if allocation.status.as_deref() != Some("success") {
        plan.status = PlanStatus::DataBlocked;
        plan.action = PlanAction::DataBlocked;
        plan.reason = REASON_DATA_BLOCKED.into();
        return seal(plan);
    }
    let Some(weights) = allocation.target_weights.as_ref() else {
        return Err(PlanningError::key_error("target_weights"));
    };
    // `if not weights or any(not re.fullmatch(r"[0-9]{6}", s) or type(w) not in (int, float)
    // or not math.isfinite(w) or not 0 <= w <= 1 for s, w in weights.items())
    // or sum(weights.values()) > 1 + 1e-9: raise ValueError("非法目标权重")`
    if weights.is_empty() {
        return Err(PlanningError::value(ERR_INVALID_WEIGHTS));
    }
    let mut validated: Vec<(String, Number)> = Vec::with_capacity(weights.entries().len());
    let mut numeric: Vec<f64> = Vec::with_capacity(weights.entries().len());
    for (symbol, weight) in weights.entries() {
        if !is_six_digit_symbol(symbol) {
            return Err(PlanningError::value(ERR_INVALID_WEIGHTS));
        }
        if !weight.is_finite() {
            return Err(PlanningError::value(ERR_INVALID_WEIGHTS));
        }
        let x = weight.as_f64();
        if !(0.0..=1.0).contains(&x) {
            return Err(PlanningError::value(ERR_INVALID_WEIGHTS));
        }
        validated.push((symbol.clone(), *weight));
        numeric.push(x);
    }
    let sum_weights = neumaier_sum(numeric);
    if sum_weights > 1.0 + 1e-9 {
        return Err(PlanningError::value(ERR_INVALID_WEIGHTS));
    }
    let weights = TargetWeights::new(validated);
    plan.target_weights = weights.clone();

    let due = allocation.action.as_deref() == Some("rebalance")
        && allocation.execution_date.as_str() == Some(now.date_iso().as_str());
    plan.status = PlanStatus::AllocationReady;
    plan.action = if due {
        PlanAction::Rebalance
    } else {
        PlanAction::Wait
    };
    plan.reason = if due { REASON_DUE } else { REASON_NOT_DUE }.into();

    if due && now.hour_minute() >= (15, 0) {
        plan.status = PlanStatus::Expired;
        plan.action = PlanAction::Wait;
        plan.reason = REASON_EXPIRED.into();
        return seal(plan);
    }

    let Some(portfolio) = portfolio else {
        plan.warnings.push(REASON_NO_PORTFOLIO.into());
        return seal(plan);
    };
    plan.portfolio = Some(portfolio.clone());
    let in_pool = |symbol: &str| weights.get(symbol).is_some();
    let managed: Vec<Position> = portfolio
        .positions
        .iter()
        .filter(|r| in_pool(&r.symbol))
        .cloned()
        .collect();
    let unmanaged: Vec<Position> = portfolio
        .positions
        .iter()
        .filter(|r| !in_pool(&r.symbol))
        .cloned()
        .collect();
    plan.unmanaged_positions = Some(unmanaged.clone());
    if !unmanaged.is_empty() {
        plan.warnings.push(REASON_UNMANAGED.into());
    }
    let stamp = portfolio.as_of_time().in_market();
    if stamp.date_iso() != now.date_iso() || stamp > now.plus_minutes(1) {
        plan.status = PlanStatus::NeedsInput;
        plan.reason = REASON_STALE_PORTFOLIO.into();
        return seal(plan);
    }
    if !due {
        return seal(plan);
    }

    let mut symbol_set: BTreeSet<String> = BTreeSet::new();
    for (symbol, weight) in weights.entries() {
        if weight.as_f64() > 0.0 {
            symbol_set.insert(symbol.clone());
        }
    }
    for row in &managed {
        if row.quantity != 0 {
            symbol_set.insert(row.symbol.clone());
        }
    }
    let symbols: Vec<String> = symbol_set.into_iter().collect();

    let empty_quotes = QuoteBook::default();
    let quotes_eff = quotes.unwrap_or(&empty_quotes);
    let (price_list, errors) = prices(quotes_eff, &symbols, &now, true);
    if !errors.is_empty() {
        plan.status = PlanStatus::QuotesBlocked;
        plan.action = PlanAction::DataBlocked;
        plan.reason = REASON_QUOTES_BLOCKED.into();
        plan.warnings.extend(errors);
        return seal(plan);
    }
    let mut price_map: Vec<&PriceInfo> = Vec::with_capacity(symbols.len());
    for symbol in &symbols {
        let (_, info) = price_list
            .iter()
            .find(|(s, _)| s == symbol)
            .expect("prices cover every requested symbol when there are no errors");
        price_map.push(info);
    }
    let price_at = |symbol: &str| -> &PriceInfo {
        let index = symbols
            .iter()
            .position(|s| s == symbol)
            .expect("symbol is in the requested set");
        price_map[index]
    };

    let rate = Dec::from_f64(portfolio.fee_bps).div(&Dec::from_i128(10000));
    let minimum = Dec::from_f64(portfolio.min_fee);
    let mut cash = Dec::from_f64(portfolio.cash);
    let mut equity = cash.clone();
    for row in &managed {
        if row.quantity != 0 {
            let product = price_at(&row.symbol)
                .price
                .mul(&Dec::from_i128(row.quantity as i128));
            equity = equity.add(&product);
        }
    }
    if equity.is_zero() || equity.is_neg() {
        plan.status = PlanStatus::NeedsInput;
        plan.reason = REASON_ZERO_EQUITY.into();
        return seal(plan);
    }
    let reserve_factor = if 1.0 - sum_weights > 0.0 {
        1.0 - sum_weights
    } else {
        0.0
    };
    let reserve = equity.mul(&Dec::from_f64(reserve_factor));

    plan.equity = Some(equity.to_f64());
    plan.cash_before = Some(cash.to_f64());
    plan.fee_assumptions = Some(FeeAssumptions {
        fee_bps: portfolio.fee_bps,
        min_fee: portfolio.min_fee,
    });
    plan.quote_source = quotes_eff.source.clone();
    plan.quote_fetched_at = quotes_eff.fetched_at.clone();

    let managed_qty = |symbol: &str| -> i64 {
        managed
            .iter()
            .find(|r| r.symbol == symbol)
            .map(|r| r.quantity)
            .unwrap_or(0)
    };
    let managed_available = |symbol: &str| -> i64 {
        managed
            .iter()
            .find(|r| r.symbol == symbol)
            .map(|r| r.available_quantity)
            .unwrap_or(0)
    };

    let mut current: Vec<i128> = Vec::with_capacity(symbols.len());
    let mut desired: Vec<i128> = Vec::with_capacity(symbols.len());
    let mut constraints: Vec<String> = Vec::new();
    let mut reference_prices: Vec<(String, ReferencePrice)> = Vec::with_capacity(symbols.len());
    for symbol in &symbols {
        let info = price_at(symbol);
        current.push(managed_qty(symbol) as i128);
        let weight = weights.get(symbol).map(Number::as_f64).unwrap_or(0.0);
        let target = equity
            .mul(&Dec::from_f64(weight))
            .div(&info.price)
            .div(&Dec::from_i128(LOT))
            .trunc_i128()
            .saturating_mul(LOT);
        desired.push(target);
        reference_prices.push((
            symbol.clone(),
            ReferencePrice {
                price: info.price.to_f64(),
                quote_time: info.quote_time.clone(),
            },
        ));
    }
    plan.reference_prices = reference_prices;

    // Sells first; proceeds are conditional, never settled cash.
    for index in 0..symbols.len() {
        let symbol = &symbols[index];
        let difference = current[index] - desired[index];
        if difference <= 0 {
            continue;
        }
        let available = managed_available(symbol) as i128;
        let mut amount = difference.min(available);
        if amount != current[index] {
            amount = amount / LOT * LOT;
        }
        if amount < difference {
            constraints.push(format!("{symbol} 可卖量或交易单位限制，未能全部减至目标"));
        }
        if amount != 0 {
            let info = price_at(symbol);
            let value = info.price.mul(&Dec::from_i128(amount));
            let fee_value = fee(&value, &rate, &minimum);
            if fee_value.cmp(&value) == Ordering::Greater {
                constraints.push(format!("{symbol} 卖出金额不足估算费用，未生成该项"));
                continue;
            }
            cash = cash.add(&value.sub(&fee_value));
            current[index] -= amount;
            plan.orders.push(Order {
                symbol: symbol.clone(),
                side: Side::Sell,
                quantity: amount,
                reference_price: info.price.to_f64(),
                estimated_fee: fee_value.to_f64(),
                depends_on_sales: Vec::new(),
            });
        }
    }
    plan.cash_after_conditional_sales = Some(cash.to_f64());
    let sales: Vec<String> = plan
        .orders
        .iter()
        .filter(|o| o.side == Side::Sell)
        .map(|o| o.symbol.clone())
        .collect();

    // `rank = {r["symbol"]: r.get("rank", 100) for r in allocation.get("data", [])}`
    let mut rank: Vec<(String, f64)> = Vec::new();
    for row in &allocation.data {
        if let Some(existing) = rank.iter_mut().find(|(s, _)| s == &row.symbol) {
            existing.1 = row.rank;
        } else {
            rank.push((row.symbol.clone(), row.rank));
        }
    }
    let rank_of = |symbol: &str| -> f64 {
        rank.iter()
            .rev()
            .find(|(s, _)| s == symbol)
            .map(|(_, r)| *r)
            .unwrap_or(100.0)
    };
    let mut buy_symbols = symbols.clone();
    buy_symbols.sort_by(|a, b| {
        rank_of(a)
            .partial_cmp(&rank_of(b))
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.cmp(b))
    });

    for symbol in &buy_symbols {
        let index = symbols
            .iter()
            .position(|s| s == symbol)
            .expect("buy symbols are a permutation of symbols");
        let difference = (desired[index] - current[index]).max(0) / LOT * LOT;
        if difference == 0 {
            continue;
        }
        let budget = {
            let available = cash.sub(&reserve);
            if available.cmp(&Dec::zero()) == Ordering::Less {
                Dec::zero()
            } else {
                available
            }
        };
        let info = price_at(symbol);
        let mut low: i128 = 0;
        let mut high: i128 = difference / LOT;
        while low < high {
            let middle = (low + high + 1) / 2;
            let value = info
                .price
                .mul(&Dec::from_i128(middle))
                .mul(&Dec::from_i128(LOT));
            let fee_value = fee(&value, &rate, &minimum);
            if value.add(&fee_value).cmp(&budget) != Ordering::Greater {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        let amount = low * LOT;
        if amount < difference {
            constraints.push(format!(
                "{symbol} 费用、现金或现金保留比例限制，买入量低于理论目标"
            ));
        }
        if amount != 0 {
            let value = info.price.mul(&Dec::from_i128(amount));
            let fee_value = fee(&value, &rate, &minimum);
            cash = cash.sub(&value.add(&fee_value));
            current[index] += amount;
            plan.orders.push(Order {
                symbol: symbol.clone(),
                side: Side::Buy,
                quantity: amount,
                reference_price: info.price.to_f64(),
                estimated_fee: fee_value.to_f64(),
                depends_on_sales: sales.clone(),
            });
        }
    }
    if cash.is_neg() || current.iter().any(|q| *q < 0) {
        return Err(PlanningError::arithmetic(ERR_LONG_ONLY));
    }

    for (index, symbol) in symbols.iter().enumerate() {
        let original = managed_qty(symbol);
        plan.rows.push(PlanRow {
            symbol: symbol.clone(),
            target_weight: weights.get(symbol).unwrap_or(Number::Int(0)),
            current_quantity: original,
            target_quantity: desired[index],
            planned_quantity: current[index],
            difference: current[index] - original as i128,
            reference_price: price_at(symbol).price.to_f64(),
        });
    }

    let has_orders = !plan.orders.is_empty();
    plan.status = PlanStatus::PlanReady;
    plan.action = if has_orders {
        PlanAction::Rebalance
    } else {
        PlanAction::Hold
    };
    plan.reason = if has_orders {
        REASON_ORDERS
    } else {
        REASON_HOLD
    }
    .into();
    plan.estimated_cash_after = Some(cash.to_f64());
    plan.estimated_fees = Some(if has_orders {
        Number::Float(neumaier_sum(plan.orders.iter().map(|o| o.estimated_fee)))
    } else {
        Number::Int(0)
    });
    // `valid_until = min([stamp + 5min for each quote] + [now + 5min, now at 15:00])`
    // Python's `min` keeps the first candidate on ties, and each candidate keeps its own offset.
    let mut candidates: Vec<MarketTime> = symbols
        .iter()
        .map(|s| price_at(s).stamp.plus_minutes(5))
        .collect();
    candidates.push(now.plus_minutes(5));
    candidates.push(now.at_close());
    let mut best = candidates[0];
    for candidate in &candidates[1..] {
        if *candidate < best {
            best = *candidate;
        }
    }
    plan.valid_until = Some(best.isoformat());

    plan.warnings.extend(constraints);
    plan.warnings.push(FINAL_WARNING.into());
    seal(plan)
}

/// `plan_rebalance(portfolio=None, allocation=None, now=None)`: obtain the allocation (if not
/// supplied) and quotes (only when a portfolio, a successful allocation and a rebalance action
/// are present; nothing is fetched on a wait day or failed allocation), build the plan and
/// attach the allocation's `_snapshot` when present.
pub fn plan_rebalance(
    portfolio: Option<&Portfolio>,
    allocation: Option<&Allocation>,
    now: Option<&MarketTime>,
    market: &mut dyn MarketData,
) -> Result<Plan, PlanningError> {
    let fetched;
    let allocation = match allocation {
        Some(a) => a,
        None => {
            fetched = market.etf_allocation(now)?;
            &fetched
        }
    };
    let now_norm = now
        .map(|t| t.in_market())
        .unwrap_or_else(MarketTime::now_market);
    let mut quotes: Option<QuoteBook> = None;
    if let Some(portfolio) = portfolio {
        if allocation.status.as_deref() == Some("success")
            && allocation.action.as_deref() == Some("rebalance")
        {
            // The original validates the portfolio here (the typed `Portfolio` already is), then
            // reads `allocation["target_weights"]` and the symbols that need a quote.
            let weights = allocation
                .target_weights
                .as_ref()
                .ok_or_else(|| PlanningError::key_error("target_weights"))?;
            let mut symbol_set: BTreeSet<String> = BTreeSet::new();
            for (symbol, weight) in weights.entries() {
                if weight.as_f64() > 0.0 {
                    symbol_set.insert(symbol.clone());
                }
            }
            for row in &portfolio.positions {
                if weights.get(&row.symbol).is_some() && row.quantity != 0 {
                    symbol_set.insert(row.symbol.clone());
                }
            }
            let symbols: Vec<String> = symbol_set.into_iter().collect();
            if !symbols.is_empty() {
                match market.quotes(&symbols) {
                    Ok(book) => quotes = Some(book),
                    Err(error) => {
                        // `except (ValueError, TimeoutError): quotes = {"data": [], "warnings":
                        // [str(exc)]}` — note the plan never reads the payload's `warnings`; it
                        // reports missing quotes through `_prices`.
                        if matches!(
                            error.kind(),
                            crate::error::ErrorKind::ValueError
                                | crate::error::ErrorKind::TimeoutError
                        ) {
                            quotes = Some(QuoteBook::default());
                        } else {
                            return Err(error);
                        }
                    }
                }
            }
        }
    }
    let mut plan = build_plan(allocation, portfolio, quotes.as_ref(), Some(&now_norm))?;
    if let Some(snapshot) = &allocation.snapshot_payload {
        plan.snapshot_payload = Some(snapshot.clone());
    }
    Ok(plan)
}

/// `persist_plan(store, plan)`: persist the full signal inputs once (via the injected store) and
/// keep only their hash in model/report payloads. Pops `_snapshot`; when it is non-null calls
/// `save_snapshot` and stores the returned id as `snapshot_id`, then recomputes `plan_id`.
///
/// Like the original, the pop happens before the store call: if `save_snapshot` fails, the
/// plan has already lost its `_snapshot` and its `snapshot_id`/`plan_id` are unchanged.
pub fn persist_plan(
    store: &mut dyn SnapshotStore,
    plan: &mut Plan,
) -> Result<String, PlanningError> {
    let snapshot = plan.snapshot_payload.take();
    if let Some(snapshot) = snapshot {
        if !snapshot.is_null() {
            let snapshot_id = store.save_snapshot(&snapshot)?;
            plan.snapshot_id = Value::String(snapshot_id);
        }
    }
    plan.seal()?;
    Ok(plan.plan_id.clone())
}
