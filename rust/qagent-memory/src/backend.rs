//! Duck-typed store injection for `prepare_memory` / `export_memory`.
//!
//! The original only calls `store.get_run(cursor)` (`prepare_memory`) and, for exports,
//! `store.get_run(run_id)` plus `store.home` (`export_memory`). Those two methods are the
//! injected surface here; tests use a `Records` double for lineage scenarios, while export
//! success/failure paths run against the real `rust/store` SQLite store through the
//! `store-adapter` feature (enabled by default).

use std::path::Path;

use serde_json::Value;

use crate::error::MemoryError;

/// `store.get_run(run_id)` as called by `prepare_memory` and `export_memory`.
///
/// The argument is a JSON value because a parent link in a stored payload is untyped in
/// Python (`cursor = payload.get("parent_run_id")`); normal ids are `Value::String`.
pub trait RunStore {
    fn get_run(&mut self, run_id: &Value) -> Result<Value, MemoryError>;
}

/// `export_memory` additionally reads `store.home` to create `<home>/memory`.
pub trait ExportStore: RunStore {
    fn home(&self) -> &Path;
}

impl<S: RunStore + ?Sized> RunStore for &mut S {
    fn get_run(&mut self, run_id: &Value) -> Result<Value, MemoryError> {
        (**self).get_run(run_id)
    }
}

impl<S: ExportStore + ?Sized> ExportStore for &mut S {
    fn home(&self) -> &Path {
        (**self).home()
    }
}

#[cfg(feature = "store-adapter")]
mod adapter {
    use std::path::Path;

    use serde_json::Value;

    use crate::backend::{ExportStore, RunStore};
    use crate::error::MemoryError;

    fn map_error(error: ::store::StoreError) -> MemoryError {
        MemoryError::new(error.class, error.message)
    }

    impl RunStore for ::store::Store {
        fn get_run(&mut self, run_id: &Value) -> Result<Value, MemoryError> {
            ::store::Store::get_run(self, run_id.clone()).map_err(map_error)
        }
    }

    impl ExportStore for ::store::Store {
        fn home(&self) -> &Path {
            &self.home
        }
    }
}
