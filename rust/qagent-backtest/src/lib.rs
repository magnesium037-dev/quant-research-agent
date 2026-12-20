//! Pure Rust direct port of `src/qagent/backtest.py` (ADR-007 direct port; no PyO3, no
//! Python runtime, no vectorbt).
//!
//! `backtest.py` runs a deterministic long-only ETF momentum rotation study: it validates
//! CLI-style parameters, fetches a trading calendar and per-symbol hfq history through
//! `data.py`, validates each frame with `strategy.validate_frame`, hashes the snapshot,
//! computes next-session rotation targets with `strategy.rotation_targets`, splits the
//! evaluation sessions 70/30, and simulates three periods at 0/5/10 bp fees for the strategy
//! and for an equal-weight benchmark. The two tightly coupled public entry points are:
//!
//! * [`simulate`] — the vectorbt `Portfolio.from_orders(size_type="targetpercent",
//!   val_price=-np.inf, cash_sharing=True, call_seq="auto", update_value=False,
//!   allow_partial=True, direction="longonly", fees=fee, log=True)` order book, ported to
//!   explicit IEEE-754 arithmetic: prior-close valuation row, next-open execution, sell
//!   before buy via the approximate-order-value insertion sort, shared cash, partial fills
//!   when cash (including fees) is short, and the original `summary`/`detail` dictionaries.
//! * [`run_backtest`] — parameter/snapshot/split/cost-sensitivity orchestration over an
//!   injected [`BacktestProvider`] (calendar + raw history + market date) and an injected
//!   [`ExperimentStore`] (`save_snapshot`/`record_experiment`), including the original
//!   failure-recording semantics and the two different `snapshot_id` canonical-JSON hashes
//!   (compact separators with a store, default separators without one).
//!
//! The strategy rules and frame validation are reused from `qagent-core`; the injectable
//! market provider from `qagent-data` is wired through [`MarketDataProvider`]. Tests and the
//! differential harness use synthetic fixtures only; nothing here makes a network request.
//!
//! See `PORT-NOTES.md` for the API, the Python semantics kept, the verification numbers and
//! the deliberate boundaries (notably: typed arguments instead of Python's dynamic type
//! checks, and only the single vectorbt `from_orders` configuration used by `backtest.py`).

#![forbid(unsafe_code)]

pub mod engine;
pub mod error;
pub mod json;
pub mod number;
pub mod provider;
pub mod run;
pub mod simulate;

pub use error::BacktestError;
pub use json::{DumpOptions, Json};
pub use number::PyNumber;
pub use provider::MarketDataProvider;
pub use run::{
    run_backtest, split_index, BacktestProvider, BacktestRequest, ExperimentStore, History,
    MemoryStore, StoreContext, StoredExperiment,
};
pub use simulate::{simulate, Side, SimDay, SimDetail, SimMetrics, SimOrder};

/// `backtest.LIMITATIONS` in original order (verbatim Chinese text).
pub const LIMITATIONS: [&str; 4] = [
    "复权价格上的小数单位组合研究模拟；同一开盘价格按先卖后买顺序撮合。",
    "未复现整手交易、最低佣金、分红到账、涨跌停排队和市场冲击。",
    "固定 ETF 池存在选择偏差；当前新闻不进入历史信号。",
    "留出被查看标记仅覆盖本地实验记录，不能证明其他渠道未查看。",
];

/// Snapshot payload `source` constant (`backtest.py` L107).
pub const SNAPSHOT_SOURCE: &str = "AKShare/fund_etf_hist_em";
/// Snapshot/payload price basis (`backtest.py` L107, `adjust="hfq"`).
pub const SNAPSHOT_ADJUST: &str = "hfq";
/// `parameters.template` constant (`backtest.py` L72).
pub const TEMPLATE: &str = "momentum_rotation";
/// `turnover_definition` text (`backtest.py` L63).
pub const TURNOVER_DEFINITION: &str = "sum absolute traded notional / mean daily equity";
/// The three cost-sensitivity fee levels in `backtest.py` L126, in insertion order.
pub const SENSITIVITY_BPS: [u32; 3] = [5, 0, 10];
/// Period names in `backtest.py` L115 insertion order.
pub const PERIODS: [&str; 3] = ["full", "development", "holdout"];
/// `strategy.py` six-digit ETF code pattern.
pub const SYMBOL_LEN: usize = 6;
