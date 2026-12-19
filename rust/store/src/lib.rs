//! Pure Rust port of `src/qagent/store.py`'s `Store` (manual; not a rust-anything bridged
//! unit — see `PORT-NOTES.md` for why the bridge refuses it and how this crate is verified).
//!
//! Public API: [`Store`] keeps the original's methods, SQLite schema/migrations,
//! transaction boundaries, JSON canonicalization, timestamps and error text, with
//! `serde_json::Value` for the Python-untyped values. [`StoreError`] renders exactly
//! `TypeName: message` (`ValueError: 记忆不存在`, `sqlite3.IntegrityError: ...`).

pub mod error;
pub mod pyjson;
pub mod pyvalue;
pub mod scenario;
pub mod store;

pub use error::StoreError;
pub use pyvalue::MEMORY_CATEGORIES;
pub use store::{iso_now, Store, StoreResult};
