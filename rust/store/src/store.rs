//! `Store`: the manual Rust port of `src/qagent/store.py`'s `Store` class.
//!
//! Behavior kept from the original: the SQLite schema and the `category` migration, one
//! connection with `busy_timeout(15s)` and `PRAGMA foreign_keys = ON`, rollback-journal
//! transactions (plain writes deferred, `memory_approve`/`memory_reject`/`record_experiment`
//! `BEGIN IMMEDIATE`), canonical JSON (`sort_keys`, compact, `ensure_ascii=False`,
//! CPython float repr), UTC `+00:00` timestamps with microseconds when non-zero, Python
//! `date.fromisoformat(...).isoformat()` normalization, and the original's exception classes
//! and exact Chinese messages.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Datelike, Timelike, Utc};
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params_from_iter, Connection, Row, TransactionBehavior};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::StoreError;
use crate::pyjson::{canonical, format_python_float};
use crate::pyvalue::{parse_iso_date, py_text, py_type_name, truthy, MEMORY_CATEGORIES};

pub type StoreResult<T> = Result<T, StoreError>;

const SCHEMA_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS memories (
                id TEXT PRIMARY KEY, text TEXT NOT NULL, source TEXT NOT NULL,
                category TEXT NOT NULL DEFAULT 'general',
                status TEXT NOT NULL CHECK(status IN ('approved','pending','rejected')),
                created_at TEXT NOT NULL, updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS runs (
                id TEXT PRIMARY KEY, question TEXT NOT NULL, kind TEXT NOT NULL,
                status TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
                result TEXT
            );
            CREATE TABLE IF NOT EXISTS events (
                id INTEGER PRIMARY KEY, run_id TEXT NOT NULL REFERENCES runs(id),
                kind TEXT NOT NULL, payload TEXT NOT NULL, created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS snapshots (
                id TEXT PRIMARY KEY, payload TEXT NOT NULL, created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS experiments (
                id TEXT PRIMARY KEY, run_id TEXT NOT NULL REFERENCES runs(id),
                params TEXT NOT NULL, snapshot_id TEXT REFERENCES snapshots(id),
                result TEXT NOT NULL, status TEXT NOT NULL,
                holdout_start TEXT, holdout_end TEXT,
                holdout_previously_viewed INTEGER NOT NULL, created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS channel_bindings (
                channel TEXT NOT NULL, account_id TEXT NOT NULL,
                conversation_id TEXT NOT NULL, conversation_type TEXT NOT NULL,
                subject_id TEXT NOT NULL, subject_name TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
                PRIMARY KEY(channel, account_id, conversation_id)
            );
            CREATE TABLE IF NOT EXISTS channel_pairings (
                id TEXT PRIMARY KEY, channel TEXT NOT NULL, account_id TEXT NOT NULL,
                conversation_id TEXT NOT NULL, conversation_type TEXT NOT NULL,
                subject_id TEXT NOT NULL, subject_name TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL CHECK(status IN ('pending','approved','rejected')),
                code TEXT NOT NULL, expires_at TEXT NOT NULL,
                created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
                UNIQUE(channel, account_id, conversation_id)
            );
            CREATE TABLE IF NOT EXISTS channel_sessions (
                channel TEXT NOT NULL, account_id TEXT NOT NULL,
                conversation_id TEXT NOT NULL, last_run_id TEXT,
                updated_at TEXT NOT NULL,
                PRIMARY KEY(channel, account_id, conversation_id)
            );
        "#;

type IdFn = Arc<dyn Fn() -> String + Send + Sync>;
type NowFn = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

pub struct Store {
    pub home: PathBuf,
    connection: Option<Connection>,
    ids: IdFn,
    now: NowFn,
}

impl Store {
    /// `Store(home)`: create the folder, open `research.db` with a 15s busy timeout,
    /// enable foreign keys, create the schema and migrate legacy `memories` tables.
    pub fn new(home: impl AsRef<Path>) -> StoreResult<Self> {
        Self::open(
            home.as_ref().to_path_buf(),
            Arc::new(|| Uuid::new_v4().simple().to_string()),
            Arc::new(Utc::now),
        )
    }

    /// Test/parity hook: same store with injectable UUID and clock sources. Not for
    /// production callers; `new` uses `uuid4().hex` and `datetime.now(timezone.utc)`.
    pub fn with_hooks<F, G>(home: impl AsRef<Path>, ids: F, now: G) -> StoreResult<Self>
    where
        F: Fn() -> String + Send + Sync + 'static,
        G: Fn() -> DateTime<Utc> + Send + Sync + 'static,
    {
        Self::open(home.as_ref().to_path_buf(), Arc::new(ids), Arc::new(now))
    }

    fn open(home: PathBuf, ids: IdFn, now: NowFn) -> StoreResult<Self> {
        std::fs::create_dir_all(&home).map_err(io_error)?;
        let connection =
            Connection::open(home.join("research.db")).map_err(StoreError::from_rusqlite)?;
        connection
            .busy_timeout(Duration::from_secs(15))
            .map_err(StoreError::from_rusqlite)?;
        connection
            .execute_batch("PRAGMA foreign_keys = ON")
            .map_err(StoreError::from_rusqlite)?;
        connection
            .execute_batch(SCHEMA_SQL)
            .map_err(StoreError::from_rusqlite)?;
        let columns: Vec<String> = {
            let mut statement = connection
                .prepare("PRAGMA table_info(memories)")
                .map_err(StoreError::from_rusqlite)?;
            let mapped = statement
                .query_map([], |row| row.get::<_, String>(1))
                .map_err(StoreError::from_rusqlite)?;
            let mut names = Vec::new();
            for name in mapped {
                names.push(name.map_err(StoreError::from_rusqlite)?);
            }
            names
        };
        if !columns.iter().any(|name| name == "category") {
            let transaction = connection
                .unchecked_transaction()
                .map_err(StoreError::from_rusqlite)?;
            transaction
                .execute(
                    "ALTER TABLE memories ADD COLUMN category TEXT NOT NULL DEFAULT 'general'",
                    [],
                )
                .map_err(StoreError::from_rusqlite)?;
            transaction.commit().map_err(StoreError::from_rusqlite)?;
        }
        Ok(Self {
            home,
            connection: Some(connection),
            ids,
            now,
        })
    }

    /// The live `sqlite3.Connection`, for callers that use it directly (the original
    /// exposes it as `store.connection`; tests install triggers through it).
    pub fn connection(&self) -> StoreResult<&Connection> {
        self.connection.as_ref().ok_or_else(closed_error)
    }

    fn connection_mut(&mut self) -> StoreResult<&mut Connection> {
        self.connection.as_mut().ok_or_else(closed_error)
    }

    fn id(&self) -> String {
        (self.ids)()
    }

    fn now_iso(&self) -> String {
        iso_now(&(self.now)())
    }

    /// `Store.close()`; closing an already closed store is a no-op, like `sqlite3`.
    pub fn close(&mut self) -> StoreResult<()> {
        let Some(connection) = self.connection.take() else {
            return Ok(());
        };
        connection
            .close()
            .map_err(|(_, error)| StoreError::from_rusqlite(error))
    }

    // ---- memories ---------------------------------------------------------------

    fn memory_by_id(connection: &Connection, memory_id: &Value) -> StoreResult<Value> {
        let rows = query_objects(
            connection,
            "SELECT * FROM memories WHERE id=?",
            &[memory_id],
        )?;
        rows.into_iter()
            .next()
            .ok_or_else(|| StoreError::value("记忆不存在"))
    }

    pub fn memory_add(
        &mut self,
        text: impl Into<Value>,
        source: impl Into<Value>,
        pending: impl Into<Value>,
        category: impl Into<Value>,
    ) -> StoreResult<Value> {
        let text = text.into();
        let source = source.into();
        let pending = pending.into();
        let category = category.into();
        let text = py_text(&text)?;
        let source = py_text(&source)?;
        let pending = match pending {
            Value::Bool(flag) => flag,
            _ => return Err(StoreError::value("pending 必须为布尔值")),
        };
        let category = match &category {
            Value::String(name) if MEMORY_CATEGORIES.contains(&name.as_str()) => name.clone(),
            _ => return Err(StoreError::value("无效记忆分类")),
        };
        let memory_id = self.id();
        let now = self.now_iso();
        let status = if pending { "pending" } else { "approved" };
        let id_value = Value::String(memory_id);
        let now_value = Value::String(now);
        let text_value = Value::String(text);
        let source_value = Value::String(source);
        let category_value = Value::String(category);
        let status_value = Value::String(status.to_string());
        let transaction = self
            .connection_mut()?
            .transaction()
            .map_err(StoreError::from_rusqlite)?;
        execute_bound(
            &transaction,
            "INSERT INTO memories(id,text,source,category,status,created_at,updated_at) VALUES (?,?,?,?,?,?,?)",
            &[
                &id_value,
                &text_value,
                &source_value,
                &category_value,
                &status_value,
                &now_value,
                &now_value,
            ],
        )?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Self::memory_by_id(self.connection()?, &id_value)
    }

    pub fn memory_list(&mut self, status: impl Into<Value>) -> StoreResult<Value> {
        let status = status.into();
        let status = match &status {
            Value::String(name) if matches!(name.as_str(), "approved" | "pending" | "rejected") => {
                name.clone()
            }
            _ => return Err(StoreError::value("无效记忆状态")),
        };
        let status_value = Value::String(status);
        let rows = query_objects(
            self.connection()?,
            "SELECT * FROM memories WHERE status=? ORDER BY created_at,id",
            &[&status_value],
        )?;
        Ok(Value::Array(rows))
    }

    pub fn memory_edit(
        &mut self,
        memory_id: impl Into<Value>,
        text: impl Into<Value>,
    ) -> StoreResult<Value> {
        let memory_id = memory_id.into();
        let text = text.into();
        let text = py_text(&text)?;
        let now = self.now_iso();
        let text_value = Value::String(text);
        let now_value = Value::String(now);
        let transaction = self
            .connection_mut()?
            .transaction()
            .map_err(StoreError::from_rusqlite)?;
        let changed = execute_bound(
            &transaction,
            "UPDATE memories SET text=?,updated_at=? WHERE id=?",
            &[&text_value, &now_value, &memory_id],
        )?;
        if changed == 0 {
            return Err(StoreError::value("记忆不存在"));
        }
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Self::memory_by_id(self.connection()?, &memory_id)
    }

    pub fn memory_delete(&mut self, memory_id: impl Into<Value>) -> StoreResult<Value> {
        let memory_id = memory_id.into();
        let transaction = self
            .connection_mut()?
            .transaction()
            .map_err(StoreError::from_rusqlite)?;
        let changed = execute_bound(
            &transaction,
            "DELETE FROM memories WHERE id=?",
            &[&memory_id],
        )?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        let mut out = Map::new();
        out.insert("id".to_string(), memory_id);
        out.insert("deleted".to_string(), Value::Bool(changed > 0));
        Ok(Value::Object(out))
    }

    fn decide_memory(&mut self, memory_id: Value, target: &str) -> StoreResult<Value> {
        let now_source = Arc::clone(&self.now);
        let transaction = self
            .connection_mut()?
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StoreError::from_rusqlite)?;
        let memory = Self::memory_by_id(&transaction, &memory_id)?;
        if memory.get("status").and_then(Value::as_str) == Some(target) {
            transaction.commit().map_err(StoreError::from_rusqlite)?;
            return Ok(memory);
        }
        if memory.get("status").and_then(Value::as_str) != Some("pending") {
            return Err(StoreError::value("仅待确认记忆可以批准或拒绝"));
        }
        let now_value = Value::String(iso_now(&(now_source)()));
        let target_value = Value::String(target.to_string());
        execute_bound(
            &transaction,
            "UPDATE memories SET status=?,updated_at=? WHERE id=?",
            &[&target_value, &now_value, &memory_id],
        )?;
        let updated = Self::memory_by_id(&transaction, &memory_id)?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(updated)
    }

    pub fn memory_approve(&mut self, memory_id: impl Into<Value>) -> StoreResult<Value> {
        self.decide_memory(memory_id.into(), "approved")
    }

    pub fn memory_reject(&mut self, memory_id: impl Into<Value>) -> StoreResult<Value> {
        self.decide_memory(memory_id.into(), "rejected")
    }

    // ---- runs, events, snapshots, experiments ------------------------------------

    pub fn create_run(
        &mut self,
        question: impl Into<Value>,
        kind: impl Into<Value>,
    ) -> StoreResult<String> {
        let question = question.into();
        let kind = kind.into();
        let question = py_text(&question)?;
        let kind = py_text(&kind)?;
        let run_id = self.id();
        let now = self.now_iso();
        let id_value = Value::String(run_id.clone());
        let question_value = Value::String(question);
        let kind_value = Value::String(kind);
        let status_value = Value::String("running".to_string());
        let now_value = Value::String(now);
        let transaction = self
            .connection_mut()?
            .transaction()
            .map_err(StoreError::from_rusqlite)?;
        execute_bound(
            &transaction,
            "INSERT INTO runs VALUES (?,?,?,?,?,?,NULL)",
            &[
                &id_value,
                &question_value,
                &kind_value,
                &status_value,
                &now_value,
                &now_value,
            ],
        )?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(run_id)
    }

    pub fn event(
        &mut self,
        run_id: impl Into<Value>,
        kind: impl Into<Value>,
        payload: impl Into<Value>,
    ) -> StoreResult<()> {
        let run_id = run_id.into();
        let kind = kind.into();
        let payload = payload.into();
        let kind = py_text(&kind)?;
        let payload_json = canonical(&payload)?;
        let now = self.now_iso();
        let kind_value = Value::String(kind);
        let payload_value = Value::String(payload_json);
        let now_value = Value::String(now);
        let transaction = self
            .connection_mut()?
            .transaction()
            .map_err(StoreError::from_rusqlite)?;
        execute_bound(
            &transaction,
            "INSERT INTO events(run_id,kind,payload,created_at) VALUES (?,?,?,?)",
            &[&run_id, &kind_value, &payload_value, &now_value],
        )?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(())
    }

    pub fn finish_run(
        &mut self,
        run_id: impl Into<Value>,
        result: impl Into<Value>,
        status: impl Into<Value>,
    ) -> StoreResult<()> {
        let run_id = run_id.into();
        let result = result.into();
        let status = status.into();
        let status = match &status {
            Value::String(name)
                if matches!(
                    name.as_str(),
                    "completed" | "partial" | "failed" | "cancelled"
                ) =>
            {
                name.clone()
            }
            _ => return Err(StoreError::value("无效运行状态")),
        };
        let result_json = canonical(&result)?;
        let now = self.now_iso();
        let result_value = Value::String(result_json);
        let status_value = Value::String(status);
        let now_value = Value::String(now);
        let transaction = self
            .connection_mut()?
            .transaction()
            .map_err(StoreError::from_rusqlite)?;
        let changed = execute_bound(
            &transaction,
            "UPDATE runs SET result=?,status=?,updated_at=? WHERE id=?",
            &[&result_value, &status_value, &now_value, &run_id],
        )?;
        if changed == 0 {
            return Err(StoreError::value("运行不存在"));
        }
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(())
    }

    pub fn list_runs(&mut self) -> StoreResult<Value> {
        let rows = query_objects(
            self.connection()?,
            "SELECT id,question,kind,status,created_at,updated_at FROM runs ORDER BY created_at DESC,id",
            &[],
        )?;
        Ok(Value::Array(rows))
    }

    pub fn get_run(&mut self, run_id: impl Into<Value>) -> StoreResult<Value> {
        let run_id = run_id.into();
        let rows = query_objects(
            self.connection()?,
            "SELECT * FROM runs WHERE id=?",
            &[&run_id],
        )?;
        let Some(mut run) = rows.into_iter().next() else {
            return Err(StoreError::value("运行不存在"));
        };
        let stored_result = run.get("result").cloned().unwrap_or(Value::Null);
        let parsed_result = match stored_result {
            Value::Null => Value::Null,
            Value::String(text) => parse_stored_json(&text)?,
            other => other,
        };
        if let Value::Object(map) = &mut run {
            map.insert("result".to_string(), parsed_result);
        }
        let events = query_objects(
            self.connection()?,
            "SELECT * FROM events WHERE run_id=? ORDER BY id",
            &[&run_id],
        )?;
        let mut parsed_events = Vec::with_capacity(events.len());
        for mut event in events {
            let payload = event.get("payload").cloned().unwrap_or(Value::Null);
            let parsed = match payload {
                Value::String(text) => parse_stored_json(&text)?,
                other => other,
            };
            if let Value::Object(map) = &mut event {
                map.insert("payload".to_string(), parsed);
            }
            parsed_events.push(event);
        }
        let experiment_rows = query_objects(
            self.connection()?,
            "SELECT * FROM experiments WHERE run_id=? ORDER BY created_at,id",
            &[&run_id],
        )?;
        let mut experiments = Vec::with_capacity(experiment_rows.len());
        for row in experiment_rows {
            experiments.push(experiment_value(row)?);
        }
        if let Value::Object(map) = &mut run {
            map.insert("events".to_string(), Value::Array(parsed_events));
            map.insert("experiments".to_string(), Value::Array(experiments));
        }
        Ok(run)
    }

    pub fn save_snapshot(&mut self, payload: impl Into<Value>) -> StoreResult<String> {
        let payload = payload.into();
        let payload_json = canonical(&payload)?;
        let snapshot_id = sha256_hex(payload_json.as_bytes());
        let now = self.now_iso();
        let id_value = Value::String(snapshot_id.clone());
        let payload_value = Value::String(payload_json);
        let now_value = Value::String(now);
        let transaction = self
            .connection_mut()?
            .transaction()
            .map_err(StoreError::from_rusqlite)?;
        execute_bound(
            &transaction,
            "INSERT OR IGNORE INTO snapshots VALUES (?,?,?)",
            &[&id_value, &payload_value, &now_value],
        )?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(snapshot_id)
    }

    pub fn get_snapshot(&mut self, snapshot_id: impl Into<Value>) -> StoreResult<Value> {
        let snapshot_id = snapshot_id.into();
        let rows = query_objects(
            self.connection()?,
            "SELECT payload FROM snapshots WHERE id=?",
            &[&snapshot_id],
        )?;
        let Some(row) = rows.into_iter().next() else {
            return Err(StoreError::value("快照不存在"));
        };
        let payload = row.get("payload").and_then(Value::as_str).unwrap_or("");
        let actual = sha256_hex(payload.as_bytes());
        let claimed = snapshot_id.as_str().unwrap_or("");
        if actual != claimed {
            return Err(StoreError::value("快照哈希校验失败"));
        }
        parse_stored_json(payload)
    }

    pub fn record_experiment(
        &mut self,
        run_id: impl Into<Value>,
        params: impl Into<Value>,
        snapshot_id: impl Into<Value>,
        result: impl Into<Value>,
    ) -> StoreResult<Value> {
        let run_id = run_id.into();
        let params = params.into();
        let snapshot_id = snapshot_id.into();
        let result = result.into();
        let params_json = canonical(&params)?;
        let result_value = round_trip(&result)?;
        let status_value = match &result_value {
            Value::Object(map) => map.get("status").cloned(),
            other => {
                return Err(StoreError::new(
                    "AttributeError",
                    format!("'{}' object has no attribute 'get'", py_type_name(other)),
                ))
            }
        };
        let status = match &status_value {
            Some(Value::String(name)) if name == "completed" || name == "failed" => name.clone(),
            _ => return Err(StoreError::value("实验状态须为 completed 或 failed")),
        };
        let mut start: Option<String> = None;
        let mut end: Option<String> = None;
        if status == "completed" {
            let map = match &result_value {
                Value::Object(map) => map,
                other => {
                    return Err(StoreError::new(
                        "AttributeError",
                        format!("'{}' object has no attribute 'get'", py_type_name(other)),
                    ))
                }
            };
            let start_raw = map
                .get("holdout_start")
                .ok_or_else(|| StoreError::new("KeyError", "'holdout_start'"))?;
            let start_iso = parse_iso_date(start_raw)?;
            let end_raw = map
                .get("holdout_end")
                .ok_or_else(|| StoreError::new("KeyError", "'holdout_end'"))?;
            let end_iso = parse_iso_date(end_raw)?;
            if start_iso > end_iso || !truthy(&snapshot_id) {
                return Err(StoreError::value("成功实验需要快照和有效留出区间"));
            }
            start = Some(start_iso);
            end = Some(end_iso);
        }
        let ids = Arc::clone(&self.ids);
        let now_source = Arc::clone(&self.now);
        let transaction = self
            .connection_mut()?
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StoreError::from_rusqlite)?;
        let viewed = if let (Some(start_iso), Some(end_iso)) = (start.as_ref(), end.as_ref()) {
            let end_value = Value::String(end_iso.clone());
            let start_value = Value::String(start_iso.clone());
            let rows = query_objects(
                &transaction,
                "SELECT 1 FROM experiments WHERE status='completed' AND holdout_start<=? AND holdout_end>=? LIMIT 1",
                &[&end_value, &start_value],
            )?;
            !rows.is_empty()
        } else {
            false
        };
        let recorded = match &result_value {
            Value::Object(map) => {
                let mut map = map.clone();
                map.insert("holdout_previously_viewed".to_string(), Value::Bool(viewed));
                Value::Object(map)
            }
            other => other.clone(),
        };
        let recorded_json = canonical(&recorded)?;
        let experiment_id = ids();
        let now = iso_now(&(now_source)());
        let id_value = Value::String(experiment_id);
        let params_value = Value::String(params_json);
        let recorded_value = Value::String(recorded_json);
        let db_status = Value::String(status);
        let start_value = start.map(Value::String).unwrap_or(Value::Null);
        let end_value = end.map(Value::String).unwrap_or(Value::Null);
        let viewed_value = Value::Number(if viewed { 1 } else { 0 }.into());
        let now_value = Value::String(now);
        execute_bound(
            &transaction,
            "INSERT INTO experiments VALUES (?,?,?,?,?,?,?,?,?,?)",
            &[
                &id_value,
                &run_id,
                &params_value,
                &snapshot_id,
                &recorded_value,
                &db_status,
                &start_value,
                &end_value,
                &viewed_value,
                &now_value,
            ],
        )?;
        let rows = query_objects(
            &transaction,
            "SELECT * FROM experiments WHERE id=?",
            &[&id_value],
        )?;
        let row = rows
            .into_iter()
            .next()
            .ok_or_else(|| StoreError::database("inserted experiment is missing"))?;
        let experiment = experiment_value(row)?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(experiment)
    }

    // ---- channels ---------------------------------------------------------------

    pub fn channel_binding(
        &mut self,
        channel: impl Into<Value>,
        account_id: impl Into<Value>,
        conversation_id: impl Into<Value>,
    ) -> StoreResult<Value> {
        let channel = channel.into();
        let account_id = account_id.into();
        let conversation_id = conversation_id.into();
        let rows = query_objects(
            self.connection()?,
            "SELECT * FROM channel_bindings WHERE channel=? AND account_id=? AND conversation_id=?",
            &[&channel, &account_id, &conversation_id],
        )?;
        Ok(rows.into_iter().next().unwrap_or(Value::Null))
    }

    pub fn channel_binding_list(
        &mut self,
        channel: impl Into<Value>,
        account_id: impl Into<Value>,
    ) -> StoreResult<Value> {
        let channel = channel.into();
        let account_id = account_id.into();
        let rows = query_objects(
            self.connection()?,
            "SELECT * FROM channel_bindings WHERE channel=? AND account_id=? ORDER BY updated_at DESC",
            &[&channel, &account_id],
        )?;
        Ok(Value::Array(rows))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors the original pairing_request(channel, account_id, conversation_id, conversation_type, subject_id, subject_name, code, ttl_seconds)"
    )]
    pub fn pairing_request(
        &mut self,
        channel: impl Into<Value>,
        account_id: impl Into<Value>,
        conversation_id: impl Into<Value>,
        conversation_type: impl Into<Value>,
        subject_id: impl Into<Value>,
        subject_name: impl Into<Value>,
        code: impl Into<Value>,
        ttl_seconds: i64,
    ) -> StoreResult<(Value, bool)> {
        let channel = channel.into();
        let account_id = account_id.into();
        let conversation_id = conversation_id.into();
        let conversation_type = conversation_type.into();
        let subject_id = subject_id.into();
        let subject_name = subject_name.into();
        let code = code.into();
        let now_source = Arc::clone(&self.now);
        let ids = Arc::clone(&self.ids);
        let now = iso_now(&(now_source)());
        let expires_base = (now_source)();
        let expires = iso_now(&add_seconds(&expires_base, ttl_seconds)?);
        let transaction = self
            .connection_mut()?
            .transaction()
            .map_err(StoreError::from_rusqlite)?;
        let rows = query_objects(
            &transaction,
            "SELECT * FROM channel_pairings WHERE channel=? AND account_id=? AND conversation_id=?",
            &[&channel, &account_id, &conversation_id],
        )?;
        let existing = rows.into_iter().next();
        if let Some(row) = &existing {
            let pending = row.get("status").and_then(Value::as_str) == Some("pending");
            let live = row
                .get("expires_at")
                .and_then(Value::as_str)
                .is_some_and(|expires_at| expires_at > now.as_str());
            if pending && live {
                let record = row.clone();
                transaction.commit().map_err(StoreError::from_rusqlite)?;
                return Ok((record, false));
            }
        }
        let pairing_id = match &existing {
            Some(row) => row.get("id").cloned().unwrap_or(Value::Null),
            None => Value::String(ids()),
        };
        let pending = Value::String("pending".to_string());
        let now_value = Value::String(now);
        let expires_value = Value::String(expires);
        execute_bound(
            &transaction,
            "INSERT INTO channel_pairings(id,channel,account_id,conversation_id,conversation_type,\
             subject_id,subject_name,status,code,expires_at,created_at,updated_at) \
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(channel,account_id,conversation_id) DO UPDATE SET \
             conversation_type=excluded.conversation_type,subject_id=excluded.subject_id,\
             subject_name=excluded.subject_name,status='pending',code=excluded.code,\
             expires_at=excluded.expires_at,updated_at=excluded.updated_at",
            &[
                &pairing_id,
                &channel,
                &account_id,
                &conversation_id,
                &conversation_type,
                &subject_id,
                &subject_name,
                &pending,
                &code,
                &expires_value,
                &now_value,
                &now_value,
            ],
        )?;
        let rows = query_objects(
            &transaction,
            "SELECT * FROM channel_pairings WHERE id=?",
            &[&pairing_id],
        )?;
        let record = rows
            .into_iter()
            .next()
            .ok_or_else(|| StoreError::database("inserted pairing is missing"))?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok((record, true))
    }

    pub fn pairing_list(&mut self, status: impl Into<Value>) -> StoreResult<Value> {
        let status = status.into();
        let status = match &status {
            Value::String(name) if matches!(name.as_str(), "pending" | "approved" | "rejected") => {
                name.clone()
            }
            _ => return Err(StoreError::value("无效配对状态")),
        };
        let now = self.now_iso();
        let status_value = Value::String(status);
        let now_value = Value::String(now);
        let rows = query_objects(
            self.connection()?,
            "SELECT * FROM channel_pairings WHERE status=? AND (status!='pending' OR expires_at>?) ORDER BY created_at",
            &[&status_value, &now_value],
        )?;
        Ok(Value::Array(rows))
    }

    pub fn pairing_decide(
        &mut self,
        pairing_id: impl Into<Value>,
        status: impl Into<Value>,
    ) -> StoreResult<Value> {
        let pairing_id = pairing_id.into();
        let status = status.into();
        let status = match &status {
            Value::String(name) if matches!(name.as_str(), "approved" | "rejected") => name.clone(),
            _ => return Err(StoreError::value("无效配对决定")),
        };
        let now_source = Arc::clone(&self.now);
        let transaction = self
            .connection_mut()?
            .transaction()
            .map_err(StoreError::from_rusqlite)?;
        let rows = query_objects(
            &transaction,
            "SELECT * FROM channel_pairings WHERE id=?",
            &[&pairing_id],
        )?;
        let Some(pairing) = rows.into_iter().next() else {
            return Err(StoreError::value("配对请求不存在"));
        };
        let current = pairing
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if current == status {
            transaction.commit().map_err(StoreError::from_rusqlite)?;
            return Ok(pairing);
        }
        if current != "pending" {
            return Err(StoreError::value("配对请求已过期或已处理"));
        }
        let expires_at = pairing
            .get("expires_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let check_now = iso_now(&(now_source)());
        if expires_at <= check_now {
            return Err(StoreError::value("配对请求已过期或已处理"));
        }
        let now_value = Value::String(iso_now(&(now_source)()));
        let status_value = Value::String(status.clone());
        execute_bound(
            &transaction,
            "UPDATE channel_pairings SET status=?,updated_at=? WHERE id=?",
            &[&status_value, &now_value, &pairing_id],
        )?;
        if status == "approved" {
            let field = |name: &str| pairing.get(name).cloned().unwrap_or(Value::Null);
            let channel = field("channel");
            let account_id = field("account_id");
            let conversation_id = field("conversation_id");
            let conversation_type = field("conversation_type");
            let subject_id = field("subject_id");
            let subject_name = field("subject_name");
            execute_bound(
                &transaction,
                "INSERT INTO channel_bindings(channel,account_id,conversation_id,conversation_type,\
                 subject_id,subject_name,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?) \
                 ON CONFLICT(channel,account_id,conversation_id) DO UPDATE SET subject_id=excluded.subject_id,\
                 subject_name=excluded.subject_name,updated_at=excluded.updated_at",
                &[
                    &channel,
                    &account_id,
                    &conversation_id,
                    &conversation_type,
                    &subject_id,
                    &subject_name,
                    &now_value,
                    &now_value,
                ],
            )?;
        }
        let rows = query_objects(
            &transaction,
            "SELECT * FROM channel_pairings WHERE id=?",
            &[&pairing_id],
        )?;
        let decided = rows
            .into_iter()
            .next()
            .ok_or_else(|| StoreError::database("updated pairing is missing"))?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(decided)
    }

    pub fn channel_session(
        &mut self,
        channel: impl Into<Value>,
        account_id: impl Into<Value>,
        conversation_id: impl Into<Value>,
    ) -> StoreResult<Value> {
        let channel = channel.into();
        let account_id = account_id.into();
        let conversation_id = conversation_id.into();
        let rows = query_objects(
            self.connection()?,
            "SELECT * FROM channel_sessions WHERE channel=? AND account_id=? AND conversation_id=?",
            &[&channel, &account_id, &conversation_id],
        )?;
        Ok(rows.into_iter().next().unwrap_or(Value::Null))
    }

    pub fn channel_session_set(
        &mut self,
        channel: impl Into<Value>,
        account_id: impl Into<Value>,
        conversation_id: impl Into<Value>,
        last_run_id: impl Into<Value>,
    ) -> StoreResult<()> {
        let channel = channel.into();
        let account_id = account_id.into();
        let conversation_id = conversation_id.into();
        let last_run_id = last_run_id.into();
        let now_value = Value::String(self.now_iso());
        let transaction = self
            .connection_mut()?
            .transaction()
            .map_err(StoreError::from_rusqlite)?;
        execute_bound(
            &transaction,
            "INSERT INTO channel_sessions(channel,account_id,conversation_id,last_run_id,updated_at) \
             VALUES (?,?,?,?,?) ON CONFLICT(channel,account_id,conversation_id) DO UPDATE SET \
             last_run_id=excluded.last_run_id,updated_at=excluded.updated_at",
            &[
                &channel,
                &account_id,
                &conversation_id,
                &last_run_id,
                &now_value,
            ],
        )?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(())
    }

    pub fn channel_unbind(
        &mut self,
        channel: impl Into<Value>,
        account_id: impl Into<Value>,
        conversation_id: impl Into<Value>,
    ) -> StoreResult<Value> {
        let channel = channel.into();
        let account_id = account_id.into();
        let conversation_id = conversation_id.into();
        let transaction = self
            .connection_mut()?
            .transaction()
            .map_err(StoreError::from_rusqlite)?;
        let changed = execute_bound(
            &transaction,
            "DELETE FROM channel_bindings WHERE channel=? AND account_id=? AND conversation_id=?",
            &[&channel, &account_id, &conversation_id],
        )?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(Value::Bool(changed > 0))
    }
}

// ---- helpers -------------------------------------------------------------------

fn closed_error() -> StoreError {
    StoreError::programming("Cannot operate on a closed database.")
}

fn io_error(error: std::io::Error) -> StoreError {
    StoreError::new("OSError", error.to_string())
}

/// `datetime.now(timezone.utc).isoformat()`: `+00:00`, six fractional digits only when
/// the microsecond is non-zero.
pub fn iso_now(dt: &DateTime<Utc>) -> String {
    let micros = dt.timestamp_subsec_micros();
    let base = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second()
    );
    if micros == 0 {
        format!("{base}+00:00")
    } else {
        format!("{base}.{micros:06}+00:00")
    }
}

fn add_seconds(base: &DateTime<Utc>, seconds: i64) -> StoreResult<DateTime<Utc>> {
    let delta = chrono::Duration::try_seconds(seconds)
        .ok_or_else(|| StoreError::new("OverflowError", "date value out of range"))?;
    base.checked_add_signed(delta)
        .ok_or_else(|| StoreError::new("OverflowError", "date value out of range"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// `json.loads(_json(value))`: canonicalize then parse back (validates and round-trips).
fn round_trip(value: &Value) -> StoreResult<Value> {
    let text = canonical(value)?;
    parse_stored_json(&text)
}

fn parse_stored_json(text: &str) -> StoreResult<Value> {
    serde_json::from_str::<Value>(text)
        .map_err(|error| StoreError::new("json.JSONDecodeError", error.to_string()))
}

/// Python sqlite3 parameter binding: None/int/float/str bind; bool binds as 0/1;
/// list/dict raise `sqlite3.ProgrammingError: Error binding parameter N: type '<t>' is not supported`.
fn bind_values(values: &[&Value]) -> StoreResult<Vec<SqlValue>> {
    let mut bound = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        let converted = match value {
            Value::Null => SqlValue::Null,
            Value::Bool(flag) => SqlValue::Integer(i64::from(*flag)),
            Value::Number(number) => {
                if let Some(int) = number.as_i64() {
                    SqlValue::Integer(int)
                } else if let Some(uint) = number.as_u64() {
                    match i64::try_from(uint) {
                        Ok(int) => SqlValue::Integer(int),
                        Err(_) => {
                            return Err(StoreError::new(
                                "OverflowError",
                                "Python int too large to convert to SQLite INTEGER",
                            ))
                        }
                    }
                } else if let Some(float) = number.as_f64() {
                    if float.is_finite() {
                        SqlValue::Real(float)
                    } else {
                        SqlValue::Null
                    }
                } else {
                    SqlValue::Null
                }
            }
            Value::String(text) => SqlValue::Text(text.clone()),
            other => {
                return Err(StoreError::programming(format!(
                    "Error binding parameter {}: type '{}' is not supported",
                    index + 1,
                    py_type_name(other)
                )))
            }
        };
        bound.push(converted);
    }
    Ok(bound)
}

fn execute_bound(connection: &Connection, sql: &str, params: &[&Value]) -> StoreResult<usize> {
    let bound = bind_values(params)?;
    connection
        .execute(sql, params_from_iter(bound))
        .map_err(StoreError::from_rusqlite)
}

fn query_objects(connection: &Connection, sql: &str, params: &[&Value]) -> StoreResult<Vec<Value>> {
    let bound = bind_values(params)?;
    let mut statement = connection.prepare(sql).map_err(StoreError::from_rusqlite)?;
    let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let mapped = statement
        .query_map(params_from_iter(bound), |row| row_to_object(row, &names))
        .map_err(StoreError::from_rusqlite)?;
    let mut rows = Vec::new();
    for row in mapped {
        rows.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(rows)
}

fn row_to_object(row: &Row<'_>, names: &[String]) -> rusqlite::Result<Value> {
    let mut map = Map::new();
    for (index, name) in names.iter().enumerate() {
        let value = match row.get_ref(index)? {
            ValueRef::Null => Value::Null,
            ValueRef::Integer(int) => Value::Number(int.into()),
            ValueRef::Real(float) => serde_json::Number::from_f64(float)
                .map(Value::Number)
                .ok_or_else(|| {
                    rusqlite::Error::InvalidColumnType(
                        index,
                        name.clone(),
                        rusqlite::types::Type::Real,
                    )
                })?,
            ValueRef::Text(text) => Value::String(std::str::from_utf8(text)?.to_owned()),
            ValueRef::Blob(_) => {
                return Err(rusqlite::Error::InvalidColumnType(
                    index,
                    name.clone(),
                    rusqlite::types::Type::Blob,
                ))
            }
        };
        map.insert(name.clone(), value);
    }
    Ok(Value::Object(map))
}

/// The original's `_experiment(row)`: parse `params` and `result`, turn the 0/1
/// `holdout_previously_viewed` column into a JSON bool; column order stays the row's.
fn experiment_value(mut record: Value) -> StoreResult<Value> {
    let Value::Object(map) = &mut record else {
        return Ok(record);
    };
    let params = map.get("params").cloned().unwrap_or(Value::Null);
    let params = match params {
        Value::String(text) => parse_stored_json(&text)?,
        other => other,
    };
    map.insert("params".to_string(), params);
    let result = map.get("result").cloned().unwrap_or(Value::Null);
    let result = match result {
        Value::String(text) => parse_stored_json(&text)?,
        other => other,
    };
    map.insert("result".to_string(), result);
    let viewed = map
        .get("holdout_previously_viewed")
        .cloned()
        .map(|value| truthy(&value))
        .unwrap_or(false);
    map.insert("holdout_previously_viewed".to_string(), Value::Bool(viewed));
    Ok(record)
}

/// Public helper for tests/drivers: the Python float text (delegates to `pyjson`).
pub fn python_float_text(value: f64) -> StoreResult<String> {
    format_python_float(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_format_matches_python() {
        let with_micros = DateTime::<Utc>::from_timestamp_micros(1_797_695_600_600_095).unwrap();
        assert_eq!(iso_now(&with_micros), "2026-12-19T15:53:20.600095+00:00");
        let whole = DateTime::<Utc>::from_timestamp_micros(1_797_695_600_000_000).unwrap();
        assert_eq!(iso_now(&whole), "2026-12-19T15:53:20+00:00");
    }

    #[test]
    fn add_seconds_rejects_overflow_like_python() {
        let base = DateTime::<Utc>::from_timestamp_micros(0).unwrap();
        let error = add_seconds(&base, i64::MAX).unwrap_err();
        assert_eq!(error.class, "OverflowError");
        assert_eq!(error.message, "date value out of range");
    }
}
