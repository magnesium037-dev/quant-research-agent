//! Dependency-injection seams for the parts of `planning.py` that talk to `data.py` / `store.py`.
//!
//! The original:
//!
//! * `plan_rebalance` calls `data.get_etf_allocation(now=now)` when no allocation is supplied and
//!   `data.get_quotes(symbols)` when a portfolio, a successful allocation and a rebalance action
//!   are all present; `ValueError`/`TimeoutError` from `get_quotes` are caught and turned into an
//!   empty quote payload (the plan then reports `quotes_blocked`), any other exception propagates.
//! * `review_plan` calls `store.get_run(run_id)` and `data.get_quotes(sorted(references))`; quote
//!   errors propagate.
//! * `persist_plan` calls `store.save_snapshot(snapshot)` and stores the returned id.
//!
//! No network query and no store code is copied here. Implement these traits in the data/store
//! crates (or with fixtures in tests) and inject them. The plan crate itself stays offline and
//! deterministic; nothing here fabricates a successful provider response.

use crate::error::PlanningError;
use crate::model::{Allocation, ArchivedPlan, QuoteBook};
use crate::time::MarketTime;
use serde_json::Value;

/// `data.get_etf_allocation(now=now)`.
pub trait AllocationProvider {
    /// `now` is the raw argument passed to `plan_rebalance` (it may be `None`, in which case the
    /// original's provider reads its own clock).
    fn etf_allocation(&mut self, now: Option<&MarketTime>) -> Result<Allocation, PlanningError>;
}

/// `data.get_quotes(symbols)`. `symbols` is the sorted, de-duplicated symbol list.
///
/// A provider failure is a [`PlanningError`] whose kind decides the original's handling:
/// `ValueError`/`TimeoutError` are caught by `plan_rebalance` (empty quotes -> `quotes_blocked`),
/// everything else propagates; `review_plan` propagates all of them.
pub trait QuoteProvider {
    fn quotes(&mut self, symbols: &[String]) -> Result<QuoteBook, PlanningError>;
}

/// The `data` module dependency set of `plan_rebalance`.
pub trait MarketData: AllocationProvider + QuoteProvider {}
impl<T: AllocationProvider + QuoteProvider> MarketData for T {}

/// `store.save_snapshot(payload)` — persist full signal inputs once and return the snapshot id.
pub trait SnapshotStore {
    fn save_snapshot(&mut self, payload: &Value) -> Result<String, PlanningError>;
}

/// The `store.get_run(run_id)` dependency of `review_plan`, narrowed to the archived action
/// plans it reads (`run["result"]["action_plans"]`, in order; the last one is reviewed).
///
/// An empty list stands for a run without archived plans (`ValueError: 该运行没有已留档的行动方案`);
/// a missing run propagates the store's error (`ValueError: 运行不存在` in the original store).
pub trait RunArchive {
    fn action_plans(&mut self, run_id: &str) -> Result<Vec<ArchivedPlan>, PlanningError>;
}
