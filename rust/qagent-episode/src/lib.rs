//! `qagent-episode`: pure Rust direct port of `src/qagent/episode_runtime.py`,
//! `episode.py` and `episode_runner.py` (ADR-007).
//!
//! Time-isolated research episodes, frozen point-in-time evidence, deterministic program
//! metrics/target shares/fees/next-open matching, position management, counterfactuals,
//! review projection, bounded export, concurrency-safe state, and the batch runner. No PyO3
//! and no Python runtime: Decimal arithmetic and JSON trees reuse the `qagent-paper` direct
//! port; calendars/frames/momentum reuse `qagent-core`; market-data/time reuse `qagent-data`.
//!
//! A bounded, temporary direct implementation of the `trajectory.py` subset
//! (decision validation, episode assessment, Chinese report, redaction) lives in
//! [`trajectory`] until an independent `qagent-trajectory` crate exists; see `PORT-NOTES.md`.

pub mod bridge;
mod casefold_table;
pub mod episode;
pub mod error;
pub mod json_ext;
pub mod persist;
pub mod provider;
pub mod runner;
pub mod runtime;
pub mod time;
pub mod trajectory;

pub use bridge::{
    dispatch_episode_value, episode_tools_value, finalize_context_value, initial_messages_value,
    make_context_value, record_tool_value, render_run_value, review_mode,
};
pub use episode::{
    analyze_episode, attach_episode_audit, casefold, create_episode, decide_episode, episode_as_of,
    episode_trajectory, observe_episode, opportunity_value, read_state, read_state_text,
    resource_path, review_episode, save_episode_review, search_episode_evidence,
    set_episode_opportunity, snapshot_digest, source_snapshot, CreateOptions, DecideOptions,
    SourcesInput, ACTIONS, COLUMNS, FEE_BPS, LIMITATIONS, VERSION,
};
pub use error::{EpisodeError, EpisodeResult};
pub use json_ext::{py_eq, py_str, PyJson};
pub use persist::{digest, episode_folder, episode_path, load_state};
pub use provider::{
    DataClientProvider, EpisodeDataProvider, FixtureProvider, HistoryInput, HistorySource,
    ProviderCall,
};
pub use qagent_paper::Json;
pub use runner::{
    client_slot, downcast_client, export_episode, run_episode, ClientHolder, ClientSlot,
    ProgressCallback, RunOptions, RunReply, RunRequest, RunnerBackend,
};
pub use runtime::{
    dispatch_episode, episode_tools, finalize_context, initial_messages, load_default_protocol,
    load_protocol, make_context, record_tool, record_tool_json, render_run, review_projection,
    PROMPT_VERSION, PROTOCOL_ID, QUESTION, REVIEW_QUESTION,
};
pub use trajectory::{
    assess_episode, clean, encoded, render_episode, validate_decision, THESIS_STATES,
};
