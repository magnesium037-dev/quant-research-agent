//! `qagent-agent`: pure Rust direct port of `src/qagent/agent.py` (ADR-007).
//!
//! Scope: the bounded research loop (`run_research`), built-in tool schemas
//! (`TOOLS`/`PAPER_TOOLS`) and dispatch, schema validation, source/citation
//! registration, bounded memory preparation/compression/finalization, report
//! rendering, cancellation/errors, and the model configuration/probe helpers.
//!
//! Dependencies are injected: the model client is `qagent_llm::ModelClient`, the
//! store is [`store::AgentStore`] (implemented by `store::Store`), and the tools are
//! wired to the existing direct crates (`qagent-data`, `qagent-planning`,
//! `qagent-backtest`, `qagent-paper`, `qagent-materials`, `qagent-memory`,
//! `store`) through [`dispatch::ToolDispatcher`] / [`dispatch::BuiltinDispatcher`].
//!
//! No PyO3, no Python runtime, no live network or model call in tests.

#![forbid(unsafe_code)]

pub mod dispatch;
pub mod error;
pub mod expert;
pub mod loop_;
pub mod reports;
pub mod schema;
pub mod store;
pub mod testing;
pub mod tools;
pub mod value;

pub use dispatch::{
    BuiltinDispatcher, DataProvider, DispatchContext, LiveDataProvider, MaterialReader,
    PaperContext, ScriptedDataProvider, ScriptedOutcome, SharedData, ToolDispatcher,
};
pub use error::AgentError;
pub use expert::{
    framework_core, framework_section, get_historical_cases, get_trading_framework, ExpertPaths,
};
pub use loop_::{probe_tools, run_research, run_research_async, EpisodeBridge, RunOptions};
pub use reports::{
    add_sources, experiment_summary, model_tool_payload, parse_sections, render_action_report,
    render_paper_report, render_report, route_intent,
};
pub use schema::{text_schema, validate};
pub use store::AgentStore;
pub use tools::{ToolRegistry, PAPER_TOOLS, SECTIONS, TOOLS};
