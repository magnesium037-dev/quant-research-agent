//! `qagent-planning`: pure Rust direct port of `src/qagent/planning.py` (ADR-007).
//!
//! Deterministic, manual ETF plans: no broker connection, no execution side effects, no fills.
//! The calculation is the original's: `Decimal` (28 significant digits, half-even), fixed 100
//! share lots, minimum commission rounded up to cents, sellable-quantity limits, conditional sale
//! proceeds that never count as settled cash, cash reserve from the target weights, stale/future
//! snapshot and quote guards, 15:00 close expiry, and canonical-JSON SHA-256 `plan_id`.
//!
//! # Public interface
//!
//! * Inputs: [`Portfolio`] (validated cash/positions/fees/`as_of`), [`Allocation`] (target
//!   weights, ranks, snapshot payload, warnings), [`QuoteBook`] (per-symbol price + quote time).
//! * Calculation: [`build_plan`] (pure), [`plan_rebalance`] (allocation/quote lookup through
//!   [`MarketData`]), [`render_plan`], [`review_plan`] (archived run through [`RunArchive`] and
//!   quotes through [`QuoteProvider`]), [`persist_plan`] (snapshot save through [`SnapshotStore`]).
//! * Validation entry points for user JSON: [`validate_portfolio`], [`parse_portfolio`].
//! * Errors: [`PlanningError`] with the original Python exception class ([`ErrorKind`]) and
//!   exact message text; `Display` gives `TypeName: message`.
//! * Output: typed [`Plan`], [`Review`] and [`Out`] (a Python-JSON tree that renders CPython's
//!   compact `json.dumps` bytes, also available as `Serialize`).
//!
//! `data.py`/`store.py` are not copied: network allocation/quote lookups and store reads/writes
//! are injected traits in [`deps`]. Nothing here fabricates provider results or opens a network
//! connection; the default tests are offline.
//!
//! # Scope notes
//!
//! The original accepts arbitrary Python objects in a few places (duck-typed non-JSON values,
//! mutation of caller dicts). This typed interface reproduces the JSON-shaped domain the
//! original's callers and tests use, plus the full error behaviour of `validate_portfolio` /
//! `parse_portfolio` / target-weight validation. See `PORT-NOTES.md` for the exact covered and
//! uncovered paths.

#![forbid(unsafe_code)]

mod decimal;
mod pyjson;

pub mod deps;
pub mod error;
pub mod model;
pub mod number;
pub mod out;
pub mod plan;
pub mod render;
pub mod review;
pub mod time;
pub mod validate;

pub use deps::{AllocationProvider, MarketData, QuoteProvider, RunArchive, SnapshotStore};
pub use error::{ErrorKind, PlanningError};
pub use model::{
    Allocation, AllocationRow, ArchivedPlan, ExecutionStatus, FeeAssumptions, Order, Plan,
    PlanAction, PlanRow, PlanStatus, Portfolio, Position, Quote, QuoteBook, ReferencePrice, Review,
    ReviewRow, ReviewStatus, Side, TargetWeights,
};
pub use number::Number;
pub use out::Out;
pub use plan::{build_plan, persist_plan, plan_rebalance};
pub use render::render_plan;
pub use review::review_plan;
pub use time::{parse_iso, MarketTime, MARKET_OFFSET_SECS};
pub use validate::{parse_portfolio, validate_portfolio};
