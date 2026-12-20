//! Adapters wiring `rust/qagent-data`, `rust/store` and `rust/qagent-planning` for the
//! `allocation`, `plan` and `review` commands.
//!
//! The planning crate defines the five dependency seams (`AllocationProvider`, `QuoteProvider`,
//! `MarketData`, `SnapshotStore`, `RunArchive`); this module implements them over the real data
//! client and SQLite store (or the fixture equivalents) without changing either crate.
//! Errors keep the planning crate's Python exception classes/messages; `StoreError` is the
//! front-door's common error shape.

use qagent_data::DataClient;
use qagent_planning::deps::{AllocationProvider, QuoteProvider, RunArchive, SnapshotStore};
use qagent_planning::error::{ErrorKind, PlanningError};
use qagent_planning::model::{Allocation, ArchivedPlan, Quote, QuoteBook, Review};
use qagent_planning::review_plan;
use qagent_planning::time::MarketTime;
use serde_json::{Map, Value};
use store::pyvalue::{py_type_name, truthy};
use store::{Store, StoreError};

use super::fixture::{self, Fixture};

/// `data.get_etf_allocation` / `data.get_quotes` through `qagent-data`, or the fixture doubles.
pub struct Market {
    client: DataClient,
}

impl Market {
    pub fn new(fixture: Option<&Fixture>) -> Result<Self, StoreError> {
        Ok(Self {
            client: fixture::build_client(fixture)?,
        })
    }
}

/// `MarketTime` -> `qagent_data::PyDateTime` preserving the fixed UTC offset.
fn py_time(time: &MarketTime) -> qagent_data::PyDateTime {
    qagent_data::PyDateTime::from_epoch_micros(time.unix_micros(), time.offset_seconds())
}

/// Map a `qagent-data` failure to the planning error shape. `plan_rebalance` catches planning's
/// `ValueError`/`TimeoutError`; `DataError::is_value_error` covers the Python `ValueError`
/// subclasses the data layer can raise.
pub fn planning_from_data(error: qagent_data::DataError) -> PlanningError {
    let simple = error
        .class_name()
        .rsplit('.')
        .next()
        .unwrap_or(error.class_name());
    let kind = if simple == "TimeoutError" {
        ErrorKind::TimeoutError
    } else if error.is_value_error() {
        ErrorKind::ValueError
    } else {
        ErrorKind::parse(simple).unwrap_or(ErrorKind::RuntimeError)
    };
    PlanningError::new(kind, error.message())
}

impl AllocationProvider for Market {
    fn etf_allocation(&mut self, now: Option<&MarketTime>) -> Result<Allocation, PlanningError> {
        let data_now = now.map(py_time);
        let result = qagent_data::get_etf_allocation(&self.client, data_now);
        let payload: Value = serde_json::from_str(&result.to_json()).map_err(|error| {
            PlanningError::value(format!("allocation payload 无法解析: {error}"))
        })?;
        Allocation::from_value(&payload)
    }
}

impl QuoteProvider for Market {
    fn quotes(&mut self, symbols: &[String]) -> Result<QuoteBook, PlanningError> {
        let result = self
            .client
            .get_quotes(symbols)
            .map_err(planning_from_data)?;
        let data = result
            .data
            .into_iter()
            .map(|item| Quote {
                symbol: item.symbol,
                latest_price: item.latest_price,
                quote_time: item.quote_time,
            })
            .collect();
        Ok(QuoteBook::new(
            Some(result.source),
            Some(result.fetched_at),
            data,
        ))
    }
}

/// `store.save_snapshot(payload)`.
pub struct StoreSnapshot<'a> {
    pub store: &'a mut Store,
}

impl SnapshotStore for StoreSnapshot<'_> {
    fn save_snapshot(&mut self, payload: &Value) -> Result<String, PlanningError> {
        self.store
            .save_snapshot(payload.clone())
            .map_err(planning_from_store)
    }
}

/// `store.get_run(run_id)` narrowed to `result.action_plans[-1]` (never reads earlier plans,
/// exactly like the original's `plans[-1]`).
pub struct StoreArchive<'a> {
    pub store: &'a mut Store,
}

impl RunArchive for StoreArchive<'_> {
    fn action_plans(&mut self, run_id: &str) -> Result<Vec<ArchivedPlan>, PlanningError> {
        let run = self.store.get_run(run_id).map_err(planning_from_store)?;
        let result = run.get("result").cloned().unwrap_or(Value::Null);
        let base = if truthy(&result) {
            result
        } else {
            Value::Object(Map::new())
        };
        let Value::Object(result_obj) = &base else {
            return Err(PlanningError::missing_attr(py_type_name(&base), "get"));
        };
        let plans = match result_obj.get("action_plans") {
            None | Some(Value::Null) => return Ok(Vec::new()),
            Some(Value::Array(items)) => items,
            Some(other) if truthy(other) => {
                // Python would index `plans[-1]` here (str -> last char, dict -> KeyError -1,
                // int -> TypeError); those shapes are outside the declared archive domain.
                return Err(PlanningError::type_error(format!(
                    "'{}' object is not subscriptable（action_plans 须为列表，超出已声明归档域）",
                    py_type_name(other)
                )));
            }
            Some(_) => return Ok(Vec::new()),
        };
        let Some(last) = plans.last() else {
            return Ok(Vec::new());
        };
        Ok(vec![ArchivedPlan::from_value(last)?])
    }
}

/// Map a `store` failure to a planning error, keeping `ValueError`/`FileNotFoundError` messages
/// (the front door's `错误:` detail) and the Python exception classes planning can represent.
pub fn planning_from_store(error: StoreError) -> PlanningError {
    let simple = error.class.rsplit('.').next().unwrap_or(&error.class);
    let kind = match simple {
        "ValueError" | "FileNotFoundError" | "JSONDecodeError" | "DateParseError"
        | "UnicodeDecodeError" => ErrorKind::ValueError,
        other => ErrorKind::parse(other).unwrap_or(ErrorKind::RuntimeError),
    };
    PlanningError::new(kind, error.message)
}

/// `review_plan(store, run_id, now)` over the adapters (used by the CLI implementation).
pub fn review(
    store: &mut Store,
    run_id: &str,
    now: Option<&MarketTime>,
    market: &mut Market,
) -> Result<Review, PlanningError> {
    let mut archive = StoreArchive { store };
    review_plan(&mut archive, run_id, now, market)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_errors_map_to_planning_classes() {
        let value = planning_from_data(qagent_data::DataError::value(
            "Tencent realtime quotes failed (TimeoutError)",
        ));
        assert_eq!(value.kind(), ErrorKind::ValueError);
        assert_eq!(
            value.message(),
            "Tencent realtime quotes failed (TimeoutError)"
        );
        let timeout = planning_from_data(qagent_data::DataError::timeout("slow"));
        assert_eq!(timeout.kind(), ErrorKind::TimeoutError);
        let decode = planning_from_data(qagent_data::DataError::other("UnicodeDecodeError", "bad"));
        assert_eq!(decode.kind(), ErrorKind::ValueError);
        let key = planning_from_data(qagent_data::DataError::other("KeyError", "k"));
        assert_eq!(key.kind(), ErrorKind::KeyError);
    }

    #[test]
    fn store_errors_map_to_planning_classes() {
        let missing = planning_from_store(StoreError::value("运行不存在"));
        assert_eq!(missing.kind(), ErrorKind::ValueError);
        assert_eq!(missing.text(), "ValueError: 运行不存在");
        let key = planning_from_store(StoreError::new("KeyError", "'action'"));
        assert_eq!(key.kind(), ErrorKind::KeyError);
        assert_eq!(key.text(), "KeyError: 'action'");
        let broken = planning_from_store(StoreError::new("json.JSONDecodeError", "bad json"));
        assert_eq!(broken.kind(), ErrorKind::ValueError);
    }
}
