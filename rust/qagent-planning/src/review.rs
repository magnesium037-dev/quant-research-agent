//! `review_plan(store, run_id, now=None)`: compare archived reference quotes with new quotes.
//! Price only: no fills, fees, dividends or returns are inferred; a plan without reference
//! prices is never reconstructed.

use crate::decimal::Dec;
use crate::deps::{QuoteProvider, RunArchive};
use crate::error::PlanningError;
use crate::model::{
    ReferencePrice, Review, ReviewRow, ReviewStatus, NO_REFERENCE_NOTE, REVIEW_NOTE,
};
use crate::number::{py_repr_str, py_type_name};
use crate::plan::prices;
use crate::time::{parse_iso_parts, MarketTime, ParsedIso};

fn old_quote_time(text: &str) -> Result<MarketTime, PlanningError> {
    match parse_iso_parts(text) {
        Some(ParsedIso {
            y,
            mo,
            d,
            h,
            mi,
            s,
            us,
            offset: Some(off),
        }) => Ok(MarketTime {
            y,
            mo,
            d,
            h,
            mi,
            s,
            us,
            off,
        }),
        Some(_) => Err(PlanningError::type_error(
            "can't compare offset-naive and offset-aware datetimes",
        )),
        None => Err(PlanningError::value(format!(
            "Invalid isoformat string: {}",
            py_repr_str(text)
        ))),
    }
}

/// `review_plan(store, run_id, now=None)`.
///
/// `archive` supplies the run's archived action plans (the last one is reviewed); `quotes`
/// fetches the new quotes for `sorted(references)`. Quote-provider errors propagate (the
/// original does not catch them here). `now` is normalized to the market timezone.
pub fn review_plan(
    archive: &mut dyn RunArchive,
    run_id: &str,
    now: Option<&MarketTime>,
    quotes: &mut dyn QuoteProvider,
) -> Result<Review, PlanningError> {
    let now = now
        .map(|t| t.in_market())
        .unwrap_or_else(MarketTime::now_market);
    let plans = archive.action_plans(run_id)?;
    let Some(original) = plans.last() else {
        return Err(PlanningError::value("该运行没有已留档的行动方案"));
    };
    // `references = original.get("reference_prices", {})`; dict semantics for duplicate keys.
    let mut references: Vec<(String, ReferencePrice)> = Vec::new();
    for (symbol, price) in &original.reference_prices {
        if let Some(existing) = references.iter_mut().find(|(k, _)| k == symbol) {
            existing.1 = price.clone();
        } else {
            references.push((symbol.clone(), price.clone()));
        }
    }
    if references.is_empty() {
        return Ok(Review {
            status: ReviewStatus::NoReference,
            run_id: run_id.to_string(),
            note: NO_REFERENCE_NOTE.into(),
            data: Vec::new(),
            plan_id: None,
            original_action: None,
            warnings: Vec::new(),
            source: None,
            fetched_at: None,
        });
    }
    let mut symbols: Vec<String> = references.iter().map(|(s, _)| s.clone()).collect();
    symbols.sort();
    let book = quotes.quotes(&symbols)?;
    let (price_list, mut errors) = prices(&book, &symbols, &now, false);
    let mut rows: Vec<ReviewRow> = Vec::new();
    for (symbol, info) in &price_list {
        let old = &references
            .iter()
            .find(|(k, _)| k == symbol)
            .expect("prices only contain requested reference symbols")
            .1;
        let old_time = old_quote_time(&old.quote_time)?;
        if info.stamp <= old_time {
            errors.push(format!("{symbol} 报价尚未晚于原方案"));
            continue;
        }
        let before = Dec::from_f64(old.price);
        let change = info.price.div(&before).sub(&Dec::from_i128(1));
        rows.push(ReviewRow {
            symbol: symbol.clone(),
            reference_price: old.price,
            latest_price: info.price.to_f64(),
            price_change: change.to_f64(),
            quote_time: info.quote_time.clone(),
        });
    }
    // `original["action"]` is read while building the result dict, after the comparison loop.
    let original_action = original
        .action
        .clone()
        .ok_or_else(|| PlanningError::key_error("action"))?;
    let status = if rows.len() == references.len() {
        ReviewStatus::Success
    } else {
        ReviewStatus::Partial
    };
    Ok(Review {
        status,
        run_id: run_id.to_string(),
        note: REVIEW_NOTE.into(),
        data: rows,
        plan_id: original.plan_id.clone(),
        original_action: Some(original_action),
        warnings: errors,
        source: book.source.clone(),
        fetched_at: book.fetched_at.clone(),
    })
}

#[allow(dead_code)]
fn _unused_type_name(v: &serde_json::Value) -> &'static str {
    py_type_name(v)
}
