//! Deterministic scenario runner shared by the parity driver, its golden test and the
//! Python differential script (`tests/differential.py`).
//!
//! A scenario is a JSON object `{"name", "clock_micros", "id_start", "steps"}`. With fixed
//! ids (`000...001`, `000...002`, ...) and a controllable UTC clock, both the original Python
//! `Store` and this port must produce byte-identical JSON, including dict key order, floats
//! and timestamps; DB schema text and row contents are dumped the same way.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, TimeZone, Utc};
use rusqlite::types::ValueRef;
use rusqlite::Connection;
use serde_json::{Map, Value};

use crate::error::StoreError;
use crate::store::Store;

pub type ScenarioResult<T> = Result<T, StoreError>;

static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Run an array of scenarios and return the array of outputs.
pub fn run_all(scenarios: &Value) -> ScenarioResult<Value> {
    let Some(list) = scenarios.as_array() else {
        return Err(StoreError::new(
            "ValueError",
            "scenarios must be a JSON array",
        ));
    };
    let mut outputs = Vec::with_capacity(list.len());
    for (index, scenario) in list.iter().enumerate() {
        outputs.push(run_one(scenario, index)?);
    }
    Ok(Value::Array(outputs))
}

/// Run one scenario; the scenario's `steps` run in order, and `dump` captures the DB.
pub fn run_one(scenario: &Value, index: usize) -> ScenarioResult<Value> {
    let name = scenario
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("scenario")
        .to_string();
    let clock_micros = scenario
        .get("clock_micros")
        .and_then(Value::as_i64)
        .unwrap_or(1_797_695_600_000_000);
    let id_start = scenario
        .get("id_start")
        .and_then(Value::as_u64)
        .map(u128::from)
        .unwrap_or(1);
    let steps = scenario
        .get("steps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let explicit_root = scenario.get("root").and_then(Value::as_str);
    let root = match explicit_root {
        Some(path) => PathBuf::from(path),
        None => scenario_root(&name, index),
    };
    if explicit_root.is_none() {
        let _ = std::fs::remove_dir_all(&root);
    }
    std::fs::create_dir_all(&root).map_err(io_error)?;
    let outcome = run_steps(&root, &steps, clock_micros, id_start, &name);
    if explicit_root.is_none() {
        let _ = std::fs::remove_dir_all(&root);
    }
    outcome
}

fn scenario_root(name: &str, index: usize) -> PathBuf {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let run = RUN_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "store-scenario-{}-{run}-{index}-{safe}",
        std::process::id()
    ))
}

fn io_error(error: std::io::Error) -> StoreError {
    StoreError::new("OSError", error.to_string())
}

struct Runtime {
    root: PathBuf,
    ids: Arc<Mutex<u128>>,
    clock: Arc<Mutex<i64>>,
    stores: HashMap<String, Store>,
    vars: HashMap<String, Value>,
}

fn run_steps(
    root: &Path,
    steps: &[Value],
    clock_micros: i64,
    id_start: u128,
    name: &str,
) -> ScenarioResult<Value> {
    let mut runtime = Runtime {
        root: root.to_path_buf(),
        ids: Arc::new(Mutex::new(id_start)),
        clock: Arc::new(Mutex::new(clock_micros)),
        stores: HashMap::new(),
        vars: HashMap::new(),
    };
    let mut results = Vec::with_capacity(steps.len());
    let mut dump: Option<Value> = None;
    for (position, step) in steps.iter().enumerate() {
        let op = step
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or("call")
            .to_string();
        // Resolve `{"$var": "name"}` placeholders in every field except bind/op/store.
        let outcome = match op.as_str() {
            "new" => runtime.new_store(step).map(|_| Value::Null),
            "reopen" => runtime.reopen_store(step).map(|_| Value::Null),
            "seed_legacy" => runtime.seed_legacy(step).map(|_| Value::Null),
            "advance" => runtime.advance(step),
            "exec" => runtime.exec(step).map(|_| Value::Null),
            "dump" => {
                let value = runtime.dump(step)?;
                dump = Some(value);
                Ok(Value::Null)
            }
            "call" => runtime.call(step),
            other => Err(StoreError::new(
                "ValueError",
                format!("unknown op `{other}`"),
            )),
        };
        let result = match outcome {
            Ok(value) => {
                let mut wrapper = Map::new();
                wrapper.insert("ok".to_string(), value);
                Value::Object(wrapper)
            }
            Err(error) => {
                let mut wrapper = Map::new();
                wrapper.insert("error".to_string(), Value::String(error.to_string()));
                Value::Object(wrapper)
            }
        };
        let mut entry = Map::new();
        entry.insert("i".to_string(), Value::Number((position as u64).into()));
        entry.insert("op".to_string(), Value::String(op));
        entry.insert("result".to_string(), result);
        results.push(Value::Object(entry));
    }
    let mut output = Map::new();
    output.insert("name".to_string(), Value::String(name.to_string()));
    output.insert("steps".to_string(), Value::Array(results));
    output.insert("dump".to_string(), dump.unwrap_or(Value::Null));
    Ok(Value::Object(output))
}

impl Runtime {
    fn home(&self, step: &Value) -> ScenarioResult<PathBuf> {
        let store = step.get("store").and_then(Value::as_str).unwrap_or("main");
        if !store
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(StoreError::new("ValueError", "invalid store name"));
        }
        Ok(self.root.join(store))
    }

    fn open(&self, home: &PathBuf) -> ScenarioResult<Store> {
        let ids = Arc::clone(&self.ids);
        let clock = Arc::clone(&self.clock);
        Store::with_hooks(
            home,
            move || {
                let mut counter = ids.lock().unwrap_or_else(|e| e.into_inner());
                let current = *counter;
                *counter += 1;
                format!("{current:032x}")
            },
            move || {
                let micros = *clock.lock().unwrap_or_else(|e| e.into_inner());
                DateTime::<Utc>::from_timestamp_micros(micros)
                    .unwrap_or_else(|| Utc.timestamp_micros(0).single().unwrap_or_default())
            },
        )
    }

    fn new_store(&mut self, step: &Value) -> ScenarioResult<()> {
        let home = self.home(step)?;
        let store = self.open(&home)?;
        let name = store_name(step);
        self.stores.insert(name, store);
        Ok(())
    }

    fn reopen_store(&mut self, step: &Value) -> ScenarioResult<()> {
        let name = store_name(step);
        let _ = self.stores.remove(&name);
        let home = self.home(step)?;
        let store = self.open(&home)?;
        self.stores.insert(name, store);
        Ok(())
    }

    fn seed_legacy(&mut self, step: &Value) -> ScenarioResult<()> {
        let home = self.home(step)?;
        std::fs::create_dir_all(&home).map_err(io_error)?;
        let connection =
            Connection::open(home.join("research.db")).map_err(StoreError::from_rusqlite)?;
        connection
            .execute_batch(
                "CREATE TABLE memories (
            id TEXT PRIMARY KEY, text TEXT NOT NULL, source TEXT NOT NULL,
            status TEXT NOT NULL CHECK(status IN ('approved','pending','rejected')),
            created_at TEXT NOT NULL, updated_at TEXT NOT NULL)",
            )
            .map_err(StoreError::from_rusqlite)?;
        connection
            .execute(
                "INSERT INTO memories VALUES ('old','旧记忆','user','approved','now','now')",
                [],
            )
            .map_err(StoreError::from_rusqlite)?;
        drop(connection);
        Ok(())
    }

    fn advance(&mut self, step: &Value) -> ScenarioResult<Value> {
        let seconds = step.get("seconds").and_then(Value::as_i64).unwrap_or(0);
        let mut clock = self.clock.lock().unwrap_or_else(|e| e.into_inner());
        *clock = clock
            .checked_add(
                seconds
                    .checked_mul(1_000_000)
                    .ok_or_else(|| StoreError::new("OverflowError", "clock overflow"))?,
            )
            .ok_or_else(|| StoreError::new("OverflowError", "clock overflow"))?;
        Ok(Value::Null)
    }

    fn exec(&mut self, step: &Value) -> ScenarioResult<()> {
        let name = store_name(step);
        let sql = step.get("sql").and_then(Value::as_str).unwrap_or("");
        let store = self
            .stores
            .get(&name)
            .ok_or_else(|| StoreError::new("ValueError", format!("store `{name}` is not open")))?;
        store
            .connection()?
            .execute_batch(sql)
            .map_err(StoreError::from_rusqlite)
    }

    fn call(&mut self, step: &Value) -> ScenarioResult<Value> {
        let name = store_name(step);
        let method = step.get("method").and_then(Value::as_str).unwrap_or("");
        let raw_args = step
            .get("args")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut args = Vec::with_capacity(raw_args.len());
        for arg in &raw_args {
            args.push(self.resolve(arg)?);
        }
        let store = self
            .stores
            .get_mut(&name)
            .ok_or_else(|| StoreError::new("ValueError", format!("store `{name}` is not open")))?;
        let result = invoke(store, method, &args)?;
        if let Some(bind) = step.get("bind") {
            match bind {
                Value::String(var) => {
                    self.vars.insert(var.clone(), result.clone());
                }
                Value::Object(spec) => {
                    let var = spec
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(|| StoreError::new("ValueError", "bind needs a name"))?;
                    let path = spec
                        .get("path")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let mut picked: &Value = &result;
                    for segment in &path {
                        picked = match segment {
                            Value::String(key) => picked.get(key.as_str()),
                            Value::Number(number) => {
                                number.as_u64().and_then(|index| picked.get(index as usize))
                            }
                            _ => None,
                        }
                        .ok_or_else(|| {
                            StoreError::new("ValueError", format!("bind path `{path:?}` not found"))
                        })?;
                    }
                    self.vars.insert(var.to_string(), picked.clone());
                }
                _ => {
                    return Err(StoreError::new(
                        "ValueError",
                        "bind must be a string or object",
                    ))
                }
            }
        }
        Ok(result)
    }

    fn resolve(&self, value: &Value) -> ScenarioResult<Value> {
        match value {
            Value::Object(map) => {
                if map.len() == 1 {
                    if let Some(Value::String(var)) = map.get("$var") {
                        return self.vars.get(var).cloned().ok_or_else(|| {
                            StoreError::new("ValueError", format!("unknown variable `{var}`"))
                        });
                    }
                }
                let mut resolved = Map::new();
                for (key, inner) in map {
                    resolved.insert(key.clone(), self.resolve(inner)?);
                }
                Ok(Value::Object(resolved))
            }
            Value::Array(items) => {
                let mut resolved = Vec::with_capacity(items.len());
                for item in items {
                    resolved.push(self.resolve(item)?);
                }
                Ok(Value::Array(resolved))
            }
            other => Ok(other.clone()),
        }
    }

    fn dump(&self, step: &Value) -> ScenarioResult<Value> {
        let name = store_name(step);
        let store = self
            .stores
            .get(&name)
            .ok_or_else(|| StoreError::new("ValueError", format!("store `{name}` is not open")))?;
        dump_connection(store.connection()?)
    }
}

fn store_name(step: &Value) -> String {
    step.get("store")
        .and_then(Value::as_str)
        .unwrap_or("main")
        .to_string()
}

fn arg(args: &[Value], index: usize) -> ScenarioResult<Value> {
    args.get(index)
        .cloned()
        .ok_or_else(|| StoreError::new("TypeError", format!("missing argument {index}")))
}

fn invoke(store: &mut Store, method: &str, args: &[Value]) -> ScenarioResult<Value> {
    match method {
        "memory_add" => {
            store.memory_add(arg(args, 0)?, arg(args, 1)?, arg(args, 2)?, arg(args, 3)?)
        }
        "memory_list" => store.memory_list(arg(args, 0)?),
        "memory_edit" => store.memory_edit(arg(args, 0)?, arg(args, 1)?),
        "memory_delete" => store.memory_delete(arg(args, 0)?),
        "memory_approve" => store.memory_approve(arg(args, 0)?),
        "memory_reject" => store.memory_reject(arg(args, 0)?),
        "create_run" => store
            .create_run(arg(args, 0)?, arg(args, 1)?)
            .map(Value::String),
        "event" => store
            .event(arg(args, 0)?, arg(args, 1)?, arg(args, 2)?)
            .map(|()| Value::Null),
        "finish_run" => store
            .finish_run(arg(args, 0)?, arg(args, 1)?, arg(args, 2)?)
            .map(|()| Value::Null),
        "list_runs" => store.list_runs(),
        "get_run" => store.get_run(arg(args, 0)?),
        "save_snapshot" => store.save_snapshot(arg(args, 0)?).map(Value::String),
        "get_snapshot" => store.get_snapshot(arg(args, 0)?),
        "record_experiment" => {
            store.record_experiment(arg(args, 0)?, arg(args, 1)?, arg(args, 2)?, arg(args, 3)?)
        }
        "channel_binding" => store.channel_binding(arg(args, 0)?, arg(args, 1)?, arg(args, 2)?),
        "channel_binding_list" => store.channel_binding_list(arg(args, 0)?, arg(args, 1)?),
        "pairing_request" => {
            let ttl = arg(args, 7)?
                .as_i64()
                .ok_or_else(|| StoreError::new("TypeError", "ttl_seconds must be an int"))?;
            let (record, created) = store.pairing_request(
                arg(args, 0)?,
                arg(args, 1)?,
                arg(args, 2)?,
                arg(args, 3)?,
                arg(args, 4)?,
                arg(args, 5)?,
                arg(args, 6)?,
                ttl,
            )?;
            Ok(Value::Array(vec![record, Value::Bool(created)]))
        }
        "pairing_list" => store.pairing_list(arg(args, 0)?),
        "pairing_decide" => store.pairing_decide(arg(args, 0)?, arg(args, 1)?),
        "channel_session" => store.channel_session(arg(args, 0)?, arg(args, 1)?, arg(args, 2)?),
        "channel_session_set" => store
            .channel_session_set(arg(args, 0)?, arg(args, 1)?, arg(args, 2)?, arg(args, 3)?)
            .map(|()| Value::Null),
        "channel_unbind" => store.channel_unbind(arg(args, 0)?, arg(args, 1)?, arg(args, 2)?),
        "close" => store.close().map(|()| Value::Null),
        other => Err(StoreError::new(
            "AttributeError",
            format!("'Store' object has no attribute '{other}'"),
        )),
    }
}

fn sqlite_value(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<Value> {
    Ok(match row.get_ref(index)? {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(int) => Value::Number(int.into()),
        ValueRef::Real(float) => serde_json::Number::from_f64(float)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        ValueRef::Text(text) => Value::String(std::str::from_utf8(text)?.to_owned()),
        ValueRef::Blob(bytes) => Value::Array(bytes.iter().map(|b| Value::from(*b)).collect()),
    })
}

/// Logical DB dump: `sqlite_master` rows (type, name, sql) and, for each table, its column
/// order and every row in rowid order. Both sides run the same SQL, so schema text and rows
/// can be compared directly.
pub fn dump_connection(connection: &Connection) -> ScenarioResult<Value> {
    let mut schema_rows = Vec::new();
    {
        let mut statement = connection
            .prepare("SELECT type,name,sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type,name")
            .map_err(StoreError::from_rusqlite)?;
        let mapped = statement
            .query_map([], |row| {
                Ok(Value::Array(vec![
                    sqlite_value(row, 0)?,
                    sqlite_value(row, 1)?,
                    sqlite_value(row, 2)?,
                ]))
            })
            .map_err(StoreError::from_rusqlite)?;
        for row in mapped {
            schema_rows.push(row.map_err(StoreError::from_rusqlite)?);
        }
    }
    let table_names: Vec<String> = {
        let mut names = Vec::new();
        let mut statement = connection
            .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .map_err(StoreError::from_rusqlite)?;
        let mapped = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(StoreError::from_rusqlite)?;
        for name in mapped {
            names.push(name.map_err(StoreError::from_rusqlite)?);
        }
        names
    };
    let mut tables = Map::new();
    for table in table_names {
        let sql = format!("SELECT * FROM \"{table}\" ORDER BY rowid");
        let mut statement = connection
            .prepare(&sql)
            .map_err(StoreError::from_rusqlite)?;
        let columns: Vec<Value> = statement
            .column_names()
            .map(|name| Value::String(name.to_owned()))
            .collect();
        let width = columns.len();
        let mapped = statement
            .query_map([], |row| {
                let mut values = Vec::with_capacity(width);
                for index in 0..width {
                    values.push(sqlite_value(row, index)?);
                }
                Ok(Value::Array(values))
            })
            .map_err(StoreError::from_rusqlite)?;
        let mut rows = Vec::new();
        for row in mapped {
            rows.push(row.map_err(StoreError::from_rusqlite)?);
        }
        let mut entry = Map::new();
        entry.insert("columns".to_string(), Value::Array(columns));
        entry.insert("rows".to_string(), Value::Array(rows));
        tables.insert(table, Value::Object(entry));
    }
    let mut dump = Map::new();
    dump.insert("schema".to_string(), Value::Array(schema_rows));
    dump.insert("tables".to_string(), Value::Object(tables));
    Ok(Value::Object(dump))
}

/// Dump a DB file directly (used for cross-reading Python-created databases).
pub fn dump_path(path: &PathBuf) -> ScenarioResult<Value> {
    let connection = Connection::open(path).map_err(StoreError::from_rusqlite)?;
    dump_connection(&connection)
}
