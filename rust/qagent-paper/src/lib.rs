//! `qagent-paper`: pure Rust direct port of `src/qagent/paper.py` and
//! `src/qagent/paper_runner.py` (ADR-007).
//!
//! Historical paper sessions over the fixed ten-ETF universe, deterministic Decimal matching,
//! atomic JSON persistence with an OS lock, stale-observation auditing, the bounded research
//! runner and the `paper` CLI branch. Data/history/time/store dependencies are injected:
//! [`provider::PaperDataProvider`] (implemented for `qagent_data::DataClient`),
//! [`qagent_data::time::Clock`] and [`cli::RunLedger`] (implemented for `store::Store`).
//! Default tests are offline and use synthetic fixtures and temporary directories.
//!
//! `unsafe` is limited to the two OS byte-lock calls in [`persist`] (Windows `LockFileEx` /
//! Unix `flock`, matching `msvcrt.locking` / `fcntl.flock`); everything else is safe Rust.

pub mod cli;
pub mod decimal;
pub mod error;
pub mod json;
pub mod persist;
pub mod provider;
pub mod runner;
pub mod state;

pub use cli::{clean, dispatch, dispatch_with_ledger, CliDeps, RunLedger, StoreLedger};
pub use decimal::Dec;
pub use error::{PaperError, PaperResult};
pub use json::Json;
pub use persist::resolve_path;
pub use provider::{
    DataClientProvider, FixtureProvider, HistoryInput, HistorySource, PaperDataProvider,
    ProviderCall,
};
pub use runner::{
    run_session, validate_steps, validate_steps_json, ResearchCall, ResearchReply, RunnerBackend,
    ScriptedBackend, RESEARCH_PROMPT,
};
pub use state::{
    create_session, get_trajectory, list_sessions, status_session, step_request, step_session,
    ActionInput, AuditContext, CaseIdsInput, CashValue, CreateOptions, StepOptions, StepRequest,
    SummaryInput, FEE_BPS, FEE_TEXT, LIMITATIONS, MAX_ATTEMPTS, MAX_SESSIONS, MAX_SUMMARY,
    MAX_TRACE_LIMIT, PRICE_COLUMNS, STATE_VERSION, SYMBOLS, UNIT_EXP,
};
