//! Store boundary for the research loop.
//!
//! `agent.py` duck-types `store`: `create_run`, `event`, `finish_run`, `get_run`,
//! `list_runs`, `memory_add`, `memory_list`, `save_snapshot`, `record_experiment`, and an
//! optional `home` attribute. [`AgentStore`] is that surface. `store::Store` implements it
//! directly; `qagent-memory`'s `RunStore`/`ExportStore` and `qagent-backtest`'s
//! `ExperimentStore` are bridged through the small adapters in this module so the memory
//! and backtest crates stay unchanged.

use std::path::{Path, PathBuf};

use serde_json::Value;

use qagent_backtest::{BacktestError, DumpOptions, ExperimentStore, Json as BacktestJson};
use qagent_memory::{
    ExportPaths, ExportStore, MemoryError, Redaction as MemoryRedaction, RunStore,
};
use store::Store;

use crate::error::AgentError;

/// The slice of `store.py` used by `run_research` and tool dispatch.
pub trait AgentStore: Send {
    /// `store.create_run(question, kind="research")` -> run id.
    fn create_run(&mut self, question: &str, kind: &str) -> Result<String, AgentError>;
    /// `store.event(run_id, kind, payload)`.
    fn event(&mut self, run_id: &str, kind: &str, payload: &Value) -> Result<(), AgentError>;
    /// `store.finish_run(run_id, result, status)`.
    fn finish_run(&mut self, run_id: &str, result: &Value, status: &str) -> Result<(), AgentError>;
    /// `store.get_run(run_id)`; the cursor is a JSON value like Python's untyped key.
    fn get_run(&mut self, run_id: &Value) -> Result<Value, AgentError>;
    /// `store.list_runs()`.
    fn list_runs(&mut self) -> Result<Value, AgentError>;
    /// `store.memory_list(status)`.
    fn memory_list(&mut self, status: &str) -> Result<Value, AgentError>;
    /// `store.memory_add(text, source=..., pending=..., category=...)`.
    fn memory_add(
        &mut self,
        text: &Value,
        source: &str,
        pending: bool,
        category: &str,
    ) -> Result<Value, AgentError>;
    /// `store.save_snapshot(payload)`.
    fn save_snapshot(&mut self, payload: &Value) -> Result<String, AgentError>;
    /// `store.record_experiment(run_id, params, snapshot_id, result)` returning the stored
    /// experiment row (as Python's `store.record_experiment` does).
    fn record_experiment(
        &mut self,
        run_id: &str,
        params: &Value,
        snapshot_id: Option<&str>,
        result: &Value,
    ) -> Result<Value, AgentError>;
    /// `store.home` when the store has one (`hasattr(store, "home")`); `None` for the
    /// lightweight fake stores in the original tests.
    fn home(&self) -> Option<&Path>;
}

impl AgentStore for Store {
    fn create_run(&mut self, question: &str, kind: &str) -> Result<String, AgentError> {
        Store::create_run(self, question, kind).map_err(|e| AgentError::from_store(&e))
    }

    fn event(&mut self, run_id: &str, kind: &str, payload: &Value) -> Result<(), AgentError> {
        Store::event(self, run_id, kind, payload.clone()).map_err(|e| AgentError::from_store(&e))
    }

    fn finish_run(&mut self, run_id: &str, result: &Value, status: &str) -> Result<(), AgentError> {
        Store::finish_run(self, run_id, result.clone(), status)
            .map_err(|e| AgentError::from_store(&e))
    }

    fn get_run(&mut self, run_id: &Value) -> Result<Value, AgentError> {
        Store::get_run(self, run_id.clone()).map_err(|e| AgentError::from_store(&e))
    }

    fn list_runs(&mut self) -> Result<Value, AgentError> {
        Store::list_runs(self).map_err(|e| AgentError::from_store(&e))
    }

    fn memory_list(&mut self, status: &str) -> Result<Value, AgentError> {
        Store::memory_list(self, status).map_err(|e| AgentError::from_store(&e))
    }

    fn memory_add(
        &mut self,
        text: &Value,
        source: &str,
        pending: bool,
        category: &str,
    ) -> Result<Value, AgentError> {
        Store::memory_add(self, text.clone(), source, pending, category)
            .map_err(|e| AgentError::from_store(&e))
    }

    fn save_snapshot(&mut self, payload: &Value) -> Result<String, AgentError> {
        Store::save_snapshot(self, payload.clone()).map_err(|e| AgentError::from_store(&e))
    }

    fn record_experiment(
        &mut self,
        run_id: &str,
        params: &Value,
        snapshot_id: Option<&str>,
        result: &Value,
    ) -> Result<Value, AgentError> {
        let snapshot = match snapshot_id {
            Some(id) => Value::String(id.to_string()),
            None => Value::Null,
        };
        Store::record_experiment(self, run_id, params.clone(), snapshot, result.clone())
            .map_err(|e| AgentError::from_store(&e))
    }

    fn home(&self) -> Option<&Path> {
        Some(self.home.as_path())
    }
}

/// `prepare_memory(store, ...)` view over [`AgentStore`].
pub struct MemoryView<'a> {
    pub store: &'a mut dyn AgentStore,
}

impl RunStore for MemoryView<'_> {
    fn get_run(&mut self, run_id: &Value) -> Result<Value, MemoryError> {
        self.store
            .get_run(run_id)
            .map_err(|error| MemoryError::new(error.class, error.message))
    }
}

/// `export_memory(store, run_id)` view over [`AgentStore`] (needs `home`).
pub struct ExportView<'a> {
    pub store: &'a mut dyn AgentStore,
    pub home: PathBuf,
}

impl RunStore for ExportView<'_> {
    fn get_run(&mut self, run_id: &Value) -> Result<Value, MemoryError> {
        self.store
            .get_run(run_id)
            .map_err(|error| MemoryError::new(error.class, error.message))
    }
}

impl ExportStore for ExportView<'_> {
    fn home(&self) -> &Path {
        &self.home
    }
}

/// `qagent-memory`'s `export_memory` for an [`AgentStore`] with a `home`, using the loop's
/// [`qagent_llm::Redactor`] secrets (the original `agent.clean` secret set).
pub fn export_agent_memory(
    store: &mut dyn AgentStore,
    run_id: &str,
    redactor: &qagent_llm::Redactor,
) -> Result<ExportPaths, MemoryError> {
    let Some(home) = store.home().map(Path::to_path_buf) else {
        return Err(MemoryError::value("这条旧记录没有会话状态"));
    };
    let redaction = MemoryRedaction::new([
        redactor.llm_api_key.clone(),
        redactor.feishu_app_secret.clone(),
    ]);
    let mut view = ExportView { store, home };
    qagent_memory::export_memory_with(&mut view, run_id, &redaction, |from, to| {
        std::fs::rename(from, to)
    })
}

/// `ExperimentStore` adapter over [`AgentStore`] for `qagent_backtest::run_backtest`.
pub struct AgentExperimentStore<'a> {
    pub store: &'a mut dyn AgentStore,
}

fn to_backtest(error: AgentError) -> BacktestError {
    BacktestError::new(error.class, error.message)
}

impl ExperimentStore for AgentExperimentStore<'_> {
    fn save_snapshot(&mut self, payload: &BacktestJson) -> Result<String, BacktestError> {
        let text = payload.dumps(DumpOptions::compact_output())?;
        let value: Value =
            serde_json::from_str(&text).map_err(|error| BacktestError::value(error.to_string()))?;
        self.store.save_snapshot(&value).map_err(to_backtest)
    }

    fn record_experiment(
        &mut self,
        run_id: &str,
        params: &BacktestJson,
        snapshot_id: Option<&str>,
        result: BacktestJson,
    ) -> Result<BacktestJson, BacktestError> {
        let params_text = params.dumps(DumpOptions::compact_output())?;
        let result_text = result.dumps(DumpOptions::compact_output())?;
        let params_value: Value = serde_json::from_str(&params_text)
            .map_err(|error| BacktestError::value(error.to_string()))?;
        let result_value: Value = serde_json::from_str(&result_text)
            .map_err(|error| BacktestError::value(error.to_string()))?;
        let row = self
            .store
            .record_experiment(run_id, &params_value, snapshot_id, &result_value)
            .map_err(to_backtest)?;
        let stored = row.get("result").cloned().unwrap_or(Value::Null);
        BacktestJson::from_serde(&stored)
    }
}

/// Helper used by tests: run `qagent_llm::Redactor` from the process environment.
pub fn env_redactor() -> qagent_llm::Redactor {
    qagent_llm::Redactor::from_env()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn real_store_round_trips_agent_store_surface() {
        let dir = std::env::temp_dir().join(format!(
            "qagent-agent-store-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let mut store = Store::new(&dir).expect("open store");
        assert!(!store.home.as_os_str().is_empty());
        let run_id = AgentStore::create_run(&mut store, "问题", "research").unwrap();
        AgentStore::event(
            &mut store,
            &run_id,
            "tool",
            &json!({"name": "x", "result": {}}),
        )
        .unwrap();
        AgentStore::finish_run(&mut store, &run_id, &json!({"report": "r"}), "completed").unwrap();
        let row = AgentStore::get_run(&mut store, &Value::String(run_id.clone())).unwrap();
        assert_eq!(row["result"]["report"], "r");
        assert_eq!(row["events"][0]["payload"]["name"], "x");
        let listed = AgentStore::list_runs(&mut store).unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 1);
        let memory = AgentStore::memory_add(
            &mut store,
            &json!("关注回撤"),
            "agent:test",
            true,
            "preference",
        )
        .unwrap();
        assert_eq!(memory["status"], "pending");
        assert!(AgentStore::memory_list(&mut store, "approved")
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty());
        assert_eq!(
            AgentStore::memory_list(&mut store, "pending")
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let snapshot_id = AgentStore::save_snapshot(&mut store, &json!({"a": 1})).unwrap();
        assert_eq!(snapshot_id.len(), 64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_adapter_writes_memory_files_and_reports_errors() {
        let dir = std::env::temp_dir().join(format!(
            "qagent-agent-export-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let mut store = Store::new(&dir).expect("open store");
        let run_id = AgentStore::create_run(&mut store, "问题", "research").unwrap();
        let result = json!({"report": "r", "working_memory": {
            "schema_version": 1, "session_id": run_id, "run_id": run_id,
            "parent_run_id": null, "updated_at": "2026-01-01T00:00:00+00:00",
            "run_status": "completed",
            "summary": {"text": "", "method": "none", "compacted_turns": 0},
            "state": {"goal": "", "constraints": [], "decisions": [], "completed": [],
                      "open_questions": [], "next_steps": []},
            "recent_turns": [], "warnings": []
        }});
        AgentStore::finish_run(&mut store, &run_id, &result, "completed").unwrap();
        let redactor = qagent_llm::Redactor::default();
        let paths = export_agent_memory(&mut store, &run_id, &redactor).unwrap();
        assert!(Path::new(&paths.json).is_file());
        assert!(Path::new(&paths.text).is_file());
        assert!(export_agent_memory(&mut store, "bad id", &redactor).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
