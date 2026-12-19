//! Scenario driver for the Python <-> Rust differential harness and offline golden tests.
//!
//! Reads `tests/fixtures/scenarios.json` (or the path given as the first argument), runs every
//! case through the Rust library with fixture providers, and prints one compact Python-JSON
//! array with the same bytes the Python harness writes from the original implementation:
//!
//! ```text
//! [{"name":"...","calls":["quotes:510300"],"ok":{...}},...,{"name":"...","calls":[],"error":"ValueError: ..."}]
//! ```
//!
//! This binary is the test harness's bridge to the typed API; it is not part of the CLI.

use qagent_planning::deps::{AllocationProvider, QuoteProvider, RunArchive, SnapshotStore};
use qagent_planning::error::PlanningError;
use qagent_planning::model::ArchivedPlan;
use qagent_planning::number::py_type_name;
use qagent_planning::out::Out;
use qagent_planning::{
    build_plan, parse_portfolio, persist_plan, plan_rebalance, render_plan, review_plan,
    validate_portfolio, Allocation, MarketTime, Plan, Portfolio, QuoteBook,
};
use serde_json::{Map, Value};

fn main() {
    let path = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with("--"))
        .unwrap_or_else(|| "tests/fixtures/scenarios.json".to_string());
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        eprintln!("cannot read scenario file {path}: {e}");
        std::process::exit(2);
    });
    let scenario: Value = serde_json::from_str(&text).unwrap_or_else(|e| {
        eprintln!("invalid scenario JSON {path}: {e}");
        std::process::exit(2);
    });
    let clock = scenario
        .get("clock")
        .and_then(Value::as_str)
        .and_then(qagent_planning::parse_iso);
    let cases = scenario
        .get("cases")
        .and_then(Value::as_array)
        .unwrap_or_else(|| {
            eprintln!("scenario file has no cases array");
            std::process::exit(2);
        });
    let mut results: Vec<Out> = Vec::with_capacity(cases.len());
    for case in cases {
        results.push(run_case(case, clock));
    }
    println!("{}", Out::List(results).to_python_json());
}

fn empty_object() -> Value {
    Value::Object(Map::new())
}

fn parse_error(text: &str) -> PlanningError {
    PlanningError::parse(text)
}

fn now_of(args: &Value) -> Option<MarketTime> {
    args.get("now")
        .and_then(Value::as_str)
        .and_then(qagent_planning::parse_iso)
}

/// Scenario `now`; when the original would fall back to `_now()` the harness pins that clock, so
/// the driver substitutes the pinned instant (the pure wall-clock read itself is not asserted to
/// the microsecond).
fn now_for(args: &Value, clock: Option<&MarketTime>) -> Option<MarketTime> {
    now_of(args).or_else(|| clock.copied())
}

fn clock_of(case: &Value, scenario_clock: Option<MarketTime>) -> Option<MarketTime> {
    case.get("clock")
        .and_then(Value::as_str)
        .and_then(qagent_planning::parse_iso)
        .or(scenario_clock)
}

fn result_out(name: &str, calls: Vec<String>, result: Result<Out, PlanningError>) -> Out {
    let mut entries: Vec<(&str, Out)> = vec![
        ("name", Out::str(name)),
        (
            "calls",
            Out::List(calls.into_iter().map(Out::Str).collect()),
        ),
    ];
    match result {
        Ok(value) => entries.push(("ok", value)),
        Err(error) => entries.push(("error", Out::str(error.text()))),
    }
    Out::map(entries)
}

/// Fixture market data (`data.py` seam): allocation and quotes fixtures or fixture errors.
#[derive(Default)]
struct MarketFx {
    allocation: Option<Value>,
    allocation_error: Option<PlanningError>,
    quotes: Option<Value>,
    quotes_error: Option<PlanningError>,
    calls: Vec<String>,
}

impl MarketFx {
    fn from_args(args: &Value) -> MarketFx {
        let market = args.get("market").cloned().unwrap_or_else(empty_object);
        let err = |key: &str| market.get(key).and_then(Value::as_str).map(parse_error);
        MarketFx {
            allocation: market.get("allocation").cloned(),
            allocation_error: err("allocation_error"),
            quotes: market.get("quotes").cloned(),
            quotes_error: err("quotes_error"),
            calls: Vec::new(),
        }
    }
}

impl AllocationProvider for MarketFx {
    fn etf_allocation(&mut self, now: Option<&MarketTime>) -> Result<Allocation, PlanningError> {
        self.calls.push(format!(
            "etf_allocation:{}",
            now.map(|t| t.isoformat())
                .unwrap_or_else(|| "None".to_string())
        ));
        if let Some(error) = &self.allocation_error {
            return Err(error.clone());
        }
        match &self.allocation {
            Some(value) => Allocation::from_value(value),
            None => Err(PlanningError::type_error(
                "etf_allocation fixture missing (the original would call data.get_etf_allocation)",
            )),
        }
    }
}

impl QuoteProvider for MarketFx {
    fn quotes(&mut self, symbols: &[String]) -> Result<QuoteBook, PlanningError> {
        self.calls.push(format!("quotes:{}", symbols.join(",")));
        if let Some(error) = &self.quotes_error {
            return Err(error.clone());
        }
        match &self.quotes {
            Some(value) => QuoteBook::from_value(value),
            None => Err(PlanningError::type_error(
                "quotes fixture missing (the original would call data.get_quotes)",
            )),
        }
    }
}

struct StoreFx {
    error: Option<PlanningError>,
    calls: Vec<String>,
}

impl SnapshotStore for StoreFx {
    fn save_snapshot(&mut self, payload: &Value) -> Result<String, PlanningError> {
        let out = Out::from_value(payload);
        let canonical = out
            .to_canonical_json()
            .map_err(|e| PlanningError::value(e.message().to_string()))?;
        self.calls.push(format!("save_snapshot:{canonical}"));
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(qagent_planning::out::sha256_hex(canonical.as_bytes()))
    }
}

struct ArchiveFx {
    plans: Vec<ArchivedPlan>,
    error: Option<PlanningError>,
    calls: Vec<String>,
}

impl RunArchive for ArchiveFx {
    fn action_plans(&mut self, run_id: &str) -> Result<Vec<ArchivedPlan>, PlanningError> {
        self.calls.push(format!("get_run:{run_id}"));
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.plans.clone())
    }
}

fn run_case(case: &Value, scenario_clock: Option<MarketTime>) -> Out {
    let name = case.get("name").and_then(Value::as_str).unwrap_or("");
    let function = case.get("fn").and_then(Value::as_str).unwrap_or("");
    let args = case.get("args").cloned().unwrap_or_else(empty_object);
    let clock_owned = clock_of(case, scenario_clock);
    let clock = clock_owned.as_ref();
    let (calls, result) = match function {
        "validate_portfolio" => {
            let value = args.get("value").cloned().unwrap_or(Value::Null);
            let result = validate_portfolio(&value, clock).map(|portfolio| portfolio.to_out());
            (Vec::new(), result)
        }
        "parse_portfolio" => {
            let value = args.get("text").cloned().unwrap_or(Value::Null);
            let result = match value.as_str() {
                Some(text) => parse_portfolio(text, clock).map(|portfolio| portfolio.to_out()),
                None => Err(PlanningError::type_error(format!(
                    "the JSON object must be str, bytes or bytearray, not {}",
                    py_type_name(&value)
                ))),
            };
            (Vec::new(), result)
        }
        "build_plan" => {
            let result = run_build(&args, clock, &mut Vec::new()).map(|plan| plan.to_out());
            (Vec::new(), result)
        }
        "render_plan" => {
            let build_args = args.get("build").cloned().unwrap_or_else(empty_object);
            let result = run_build(&build_args, clock, &mut Vec::new())
                .and_then(|plan| render_plan(&plan).map(Out::Str));
            (Vec::new(), result)
        }
        "plan_rebalance" => {
            let mut fx = MarketFx::from_args(&args);
            let result = build_with_fx(&args, clock, &mut fx);
            let calls = fx.calls.clone();
            (calls, result.map(|plan| plan.to_out()))
        }
        "persist_plan" => {
            let rebalance_args = args.get("rebalance").cloned().unwrap_or_else(empty_object);
            let mut fx = MarketFx::from_args(&rebalance_args);
            let mut calls: Vec<String> = Vec::new();
            let built = build_with_fx(&rebalance_args, clock, &mut fx);
            calls.extend(fx.calls.clone());
            let result = built.and_then(|mut plan| {
                let store = args.get("store").cloned().unwrap_or_else(empty_object);
                let mut store_fx = StoreFx {
                    error: store.get("error").and_then(Value::as_str).map(parse_error),
                    calls: Vec::new(),
                };
                let outcome = persist_plan(&mut store_fx, &mut plan);
                calls.extend(store_fx.calls.clone());
                outcome.map(|_| plan.to_out())
            });
            (calls, result)
        }
        "review_plan" => {
            let mut calls: Vec<String> = Vec::new();
            let run_id = args
                .get("run_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let archive_error = args
                .get("run_error")
                .and_then(Value::as_str)
                .map(parse_error);
            let mut plans: Vec<ArchivedPlan> = Vec::new();
            let mut build_error: Option<PlanningError> = None;
            if archive_error.is_none() {
                if let Some(Value::Array(items)) = args.get("builds") {
                    for item in items {
                        match run_build(item, clock, &mut Vec::new()) {
                            Ok(plan) => plans.push(ArchivedPlan::from_plan(&plan)),
                            Err(error) => {
                                build_error = Some(error);
                                break;
                            }
                        }
                    }
                }
            }
            let mut archive = ArchiveFx {
                plans,
                error: archive_error.or(build_error),
                calls: Vec::new(),
            };
            let mut market = MarketFx {
                allocation: None,
                allocation_error: None,
                quotes: args.get("quotes").cloned(),
                quotes_error: args
                    .get("quotes_error")
                    .and_then(Value::as_str)
                    .map(parse_error),
                calls: Vec::new(),
            };
            let result = review_plan(
                &mut archive,
                &run_id,
                now_for(&args, clock).as_ref(),
                &mut market,
            );
            calls.extend(archive.calls.clone());
            calls.extend(market.calls.clone());
            (calls, result.map(|review| review.to_out()))
        }
        other => (
            Vec::new(),
            Err(PlanningError::type_error(format!(
                "unknown scenario function {other}"
            ))),
        ),
    };
    result_out(name, calls, result)
}

/// Build a typed portfolio from raw scenario JSON (the original validates lazily; the typed API
/// requires an already-validated snapshot, which is the declared interface difference noted in
/// PORT-NOTES).
fn typed_portfolio(
    value: Option<&Value>,
    clock: Option<&MarketTime>,
) -> Result<Option<Portfolio>, PlanningError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(raw) => Ok(Some(validate_portfolio(raw, clock)?)),
    }
}

fn run_build(
    args: &Value,
    clock: Option<&MarketTime>,
    _calls: &mut Vec<String>,
) -> Result<Plan, PlanningError> {
    let allocation_value = args.get("allocation").cloned().unwrap_or(Value::Null);
    let allocation = Allocation::from_value(&allocation_value)?;
    let portfolio = typed_portfolio(args.get("portfolio"), clock)?;
    let quotes = match args.get("quotes") {
        None | Some(Value::Null) => None,
        Some(raw) => Some(QuoteBook::from_value(raw)?),
    };
    build_plan(
        &allocation,
        portfolio.as_ref(),
        quotes.as_ref(),
        now_for(args, clock).as_ref(),
    )
}

fn build_with_fx(
    args: &Value,
    clock: Option<&MarketTime>,
    fx: &mut MarketFx,
) -> Result<Plan, PlanningError> {
    let allocation = match args.get("allocation") {
        None | Some(Value::Null) => None,
        Some(raw) => Some(Allocation::from_value(raw)?),
    };
    let portfolio = typed_portfolio(args.get("portfolio"), clock)?;
    plan_rebalance(
        portfolio.as_ref(),
        allocation.as_ref(),
        now_for(args, clock).as_ref(),
        fx,
    )
}
