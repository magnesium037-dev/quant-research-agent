//! Pure Rust port of `src/qagent/memory.py` (ADR-007 direct port).
//!
//! Bounded session memory: SQLite (`rust/store`) records remain the recovery source; this
//! crate owns the working-memory snapshot, rolling summary, recent-turn budget, lineage
//! restore, Markdown/JSON export and credential redaction.
//!
//! * [`empty_memory`], [`prepare_memory`], [`compact_input`], [`apply_summary`],
//!   [`fallback_summary`], [`finalize_memory`], [`render_memory`], [`export_memory`] mirror
//!   the original module functions.
//! * [`valid_state`], [`turn`], [`excerpt`], [`excerpt_turn`], [`snapshot`],
//!   [`atomic_write`], [`json_text`], [`clean`] correspond to the underscore helpers
//!   (`_valid_state`, `_turn`, `_excerpt`, `_excerpt_turn`, `_snapshot`, `_atomic_write`,
//!   `_json`, `agent.clean`); underscore aliases are re-exported below.
//! * [`RunStore`]/[`ExportStore`] inject the two duck-typed store calls (`get_run`, `home`);
//!   with the default `store-adapter` feature, `rust/store::Store` implements them.
//! * Time is injected as an explicit `now` string (`empty_memory`, `prepare_memory`,
//!   `finalize_memory`); [`utc_now_iso`] matches `_now()` for production callers. Redaction
//!   secrets and the atomic replace operation are injected through
//!   [`export_memory_with`]; [`export_memory`] uses the process environment and
//!   `std::fs::rename` like the original.
//!
//! No PyO3 and no Python runtime dependency. `tests/differential.py` runs the original
//! Python and the `memory-driver` fixture binary on the same cases; `tests/golden.rs`
//! checks the checked-in golden output without Python.

#![forbid(unsafe_code)]

pub mod backend;
pub mod error;
#[cfg(feature = "store-adapter")]
pub mod harness;
pub mod memory;
pub mod pyjson;
pub mod pyvalue;

pub use backend::{ExportStore, RunStore};
pub use error::MemoryError;
pub use memory::{
    apply_summary, atomic_write, atomic_write_with, clean, compact_input, empty_memory, excerpt,
    excerpt_turn, export_memory, export_memory_with, fallback_summary, finalize_memory, json_text,
    prepare_memory, redact_serialized, render_memory, snapshot, turn, utc_now_iso, valid_state,
    ExportPaths, Redaction, StateProperty, COMPACT_INPUT_BUDGET, MAX_CHAIN, RECENT_BUDGET,
    STATE_KEYS, STATE_LABELS, STATE_PROPERTIES, SUMMARY_LIMIT, WARNING_LIMIT,
};
pub use pyjson::{dumps as json_dumps, dumps_compact, dumps_indent, format_python_float};
pub use pyvalue::{py_repr, py_str, py_type_name, truthy};

// Underscore aliases mirroring the original helper names.
pub use memory::atomic_write as _atomic_write;
pub use memory::excerpt as _excerpt;
pub use memory::excerpt_turn as _excerpt_turn;
pub use memory::json_text as _json;
pub use memory::snapshot as _snapshot;
pub use memory::turn as _turn;
pub use memory::valid_state as _valid_state;
