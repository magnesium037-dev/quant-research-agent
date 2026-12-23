//! Tool dispatch: `agent.dispatch` + the wiring of the built-in tools to the direct crates.
//!
//! [`ToolDispatcher`] is the seam the loop calls for every whitelisted tool call.
//! [`BuiltinDispatcher`] implements `dispatch`'s validation and tool branches: expert study
//! tools (`qagent-agent`), opportunity framework, data tools + planning + review
//! (`qagent-data` / `qagent-planning`), backtest (`qagent-backtest`), materials
//! (`qagent-materials`), paper (`qagent-paper`), and store-backed memory/run tools
//! (`store`). [`ScriptedDataProvider`] and the `overrides` fields are offline test/seam
//! hooks that mirror patching `agent.dispatch` / `qagent.data.*` in the original tests
//! without touching the network or a real model.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Map, Value};

use qagent_backtest::{
    BacktestProvider, BacktestRequest, DumpOptions, MarketDataProvider, PyNumber, StoreContext,
};
use qagent_core::PyInt;
use qagent_data::time::PyDateTime;
use qagent_data::{DataClient, DataError, MarketData};
use qagent_llm::Redactor;
use qagent_planning::deps::{AllocationProvider, QuoteProvider, RunArchive, SnapshotStore};
use qagent_planning::{
    persist_plan, plan_rebalance, review_plan, Allocation, ArchivedPlan, ErrorKind, MarketTime,
    PlanningError, Portfolio, QuoteBook,
};

use crate::error::AgentError;
use crate::expert::{
    expert_time, framework_section_at, get_historical_cases_at, get_trading_framework_at,
    ExpertPaths,
};
use crate::schema::validate;
use crate::store::{AgentExperimentStore, AgentStore};
use crate::tools::ToolRegistry;
use crate::value::{clean, get, py_eq, py_str, truthy};

/// Runtime options for paper mode shared with tool dispatch.
#[derive(Debug, Clone)]
pub struct PaperContext {
    pub session_id: String,
    pub initial: Value,
    pub as_of: String,
    pub training_before: String,
    pub steps: Vec<Value>,
    pub case_ids: Vec<String>,
    /// Raw `model` value from the loop (`paper_context["model"] = model`); paper_step's
    /// audit context requires a valid string, so non-strings fail like Python.
    pub model: Value,
}

/// Per-call context handed to [`ToolDispatcher::dispatch`]. Mirrors the keyword arguments
/// of `agent.dispatch(name, arguments, store, run_id, allowed_files, portfolio=...,
/// working_memory=..., recall_ids=..., paper_context=...)`.
pub struct DispatchContext<'a> {
    pub store: &'a mut dyn AgentStore,
    pub run_id: &'a str,
    pub allowed_files: &'a [String],
    pub portfolio: Option<&'a Portfolio>,
    pub working_memory: Option<&'a mut Value>,
    pub recall_ids: Option<&'a [Value]>,
    pub paper_context: Option<&'a mut PaperContext>,
}

/// Seam the loop uses for tool dispatch.
pub trait ToolDispatcher: Send {
    fn dispatch(
        &mut self,
        name: &str,
        arguments: &Value,
        ctx: &mut DispatchContext<'_>,
    ) -> Result<Value, AgentError>;
}

/// A scripted dispatch outcome (mirrors `patch.object(agent, "dispatch", ...)`).
#[derive(Debug, Clone, Default)]
pub struct ScriptedOutcome {
    pub result: Option<Value>,
    pub error: Option<(String, String)>,
}

impl ScriptedOutcome {
    pub fn result(value: Value) -> Self {
        Self {
            result: Some(value),
            error: None,
        }
    }

    pub fn error(class: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            result: None,
            error: Some((class.into(), message.into())),
        }
    }

    pub fn value_error(message: impl Into<String>) -> Self {
        Self::error("ValueError", message)
    }

    fn resolve(&self) -> Result<Value, AgentError> {
        if let Some((class, message)) = &self.error {
            return Err(AgentError::new(class.clone(), message.clone()));
        }
        Ok(self.result.clone().unwrap_or(Value::Null))
    }
}

/// Tool data provider: the `data.py` functions the built-in tools call, at the JSON
/// boundary (same payloads the original modules return before agent post-processing).
pub trait DataProvider: Send + Sync {
    fn get_news(&self, keyword: &str, days: i64, limit: i64) -> Result<Value, AgentError>;
    fn get_quotes(&self, symbols: &[String]) -> Result<Value, AgentError>;
    fn screen_etfs(&self, limit: i64) -> Result<Value, AgentError>;
    fn get_disclosures(
        &self,
        symbol: &str,
        kind: &str,
        start: &str,
        end: &str,
        limit: i64,
    ) -> Result<Value, AgentError>;
    fn get_research_reports(&self, symbol: &str, limit: i64) -> Result<Value, AgentError>;
    /// `data.get_etf_allocation(now=now)`; the payload keeps `_snapshot` last when present.
    fn get_etf_allocation(&self, now: Option<&MarketTime>) -> Result<Value, AgentError>;
}

fn parse_pyjson_text(text: &str) -> Result<Value, AgentError> {
    serde_json::from_str(text).map_err(|error| {
        AgentError::exception("ValueError", format!("数据输出不是有效 JSON: {error}"))
    })
}

/// Live provider over the direct `qagent-data` client (no Python, no AKShare package).
pub struct LiveDataProvider {
    pub client: Arc<DataClient>,
}

fn market_time_to_py(now: Option<&MarketTime>) -> Option<PyDateTime> {
    now.map(|value| PyDateTime::from_epoch_micros(value.unix_micros(), qagent_data::MARKET_OFFSET))
}

impl DataProvider for LiveDataProvider {
    fn get_news(&self, keyword: &str, days: i64, limit: i64) -> Result<Value, AgentError> {
        let result = self
            .client
            .get_news(keyword, days, limit)
            .map_err(|e| AgentError::from_data(&e))?;
        parse_pyjson_text(&result.to_json())
    }

    fn get_quotes(&self, symbols: &[String]) -> Result<Value, AgentError> {
        let result = self
            .client
            .get_quotes(symbols)
            .map_err(|e| AgentError::from_data(&e))?;
        parse_pyjson_text(&result.to_json())
    }

    fn screen_etfs(&self, limit: i64) -> Result<Value, AgentError> {
        let result = self
            .client
            .screen_etfs(limit)
            .map_err(|e| AgentError::from_data(&e))?;
        parse_pyjson_text(&result.to_json())
    }

    fn get_disclosures(
        &self,
        symbol: &str,
        kind: &str,
        start: &str,
        end: &str,
        limit: i64,
    ) -> Result<Value, AgentError> {
        let result = self
            .client
            .get_disclosures(symbol, kind, start, end, limit)
            .map_err(|e| AgentError::from_data(&e))?;
        parse_pyjson_text(&result.to_json())
    }

    fn get_research_reports(&self, symbol: &str, limit: i64) -> Result<Value, AgentError> {
        let result = self
            .client
            .get_research_reports(symbol, limit)
            .map_err(|e| AgentError::from_data(&e))?;
        parse_pyjson_text(&result.to_json())
    }

    fn get_etf_allocation(&self, now: Option<&MarketTime>) -> Result<Value, AgentError> {
        let result = self.client.get_etf_allocation(market_time_to_py(now));
        parse_pyjson_text(&result.to_json())
    }
}

/// Offline fixture provider mirroring `patch("qagent.data.<fn>", return_value=...)`.
#[derive(Debug, Clone, Default)]
pub struct ScriptedDataProvider {
    /// Responses keyed by data function name (`get_news`, `get_quotes`, `screen_etfs`,
    /// `get_disclosures`, `get_research_reports`, `get_etf_allocation`).
    pub results: HashMap<String, Value>,
    /// Failures keyed by data function name: `(class, message)`.
    pub errors: HashMap<String, (String, String)>,
}

impl ScriptedDataProvider {
    fn lookup(&self, key: &str) -> Result<Value, AgentError> {
        if let Some((class, message)) = self.errors.get(key) {
            return Err(AgentError::new(class.clone(), message.clone()));
        }
        Ok(self
            .results
            .get(key)
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new())))
    }
}

impl DataProvider for ScriptedDataProvider {
    fn get_news(&self, _keyword: &str, _days: i64, _limit: i64) -> Result<Value, AgentError> {
        self.lookup("get_news")
    }

    fn get_quotes(&self, _symbols: &[String]) -> Result<Value, AgentError> {
        self.lookup("get_quotes")
    }

    fn screen_etfs(&self, _limit: i64) -> Result<Value, AgentError> {
        self.lookup("screen_etfs")
    }

    fn get_disclosures(
        &self,
        _symbol: &str,
        _kind: &str,
        _start: &str,
        _end: &str,
        _limit: i64,
    ) -> Result<Value, AgentError> {
        self.lookup("get_disclosures")
    }

    fn get_research_reports(&self, _symbol: &str, _limit: i64) -> Result<Value, AgentError> {
        self.lookup("get_research_reports")
    }

    fn get_etf_allocation(&self, _now: Option<&MarketTime>) -> Result<Value, AgentError> {
        self.lookup("get_etf_allocation")
    }
}

/// Fallback provider when no data source is configured: fails only when a data call is
/// actually made, so `review_plan` can still inspect the archive first like the original.
struct MissingDataProvider;

impl DataProvider for MissingDataProvider {
    fn get_news(&self, _keyword: &str, _days: i64, _limit: i64) -> Result<Value, AgentError> {
        Err(self.missing())
    }

    fn get_quotes(&self, _symbols: &[String]) -> Result<Value, AgentError> {
        Err(self.missing())
    }

    fn screen_etfs(&self, _limit: i64) -> Result<Value, AgentError> {
        Err(self.missing())
    }

    fn get_disclosures(
        &self,
        _symbol: &str,
        _kind: &str,
        _start: &str,
        _end: &str,
        _limit: i64,
    ) -> Result<Value, AgentError> {
        Err(self.missing())
    }

    fn get_research_reports(&self, _symbol: &str, _limit: i64) -> Result<Value, AgentError> {
        Err(self.missing())
    }

    fn get_etf_allocation(&self, _now: Option<&MarketTime>) -> Result<Value, AgentError> {
        Err(self.missing())
    }
}

impl MissingDataProvider {
    fn missing(&self) -> AgentError {
        AgentError::value("数据源未配置")
    }
}

/// `Arc<DataClient>` adapter for `qagent-backtest`'s `MarketDataProvider`.
#[derive(Clone)]
pub struct SharedData(pub Arc<DataClient>);

impl MarketData for SharedData {
    fn now_utc(&self) -> PyDateTime {
        self.0.clock().now_utc()
    }

    fn get_calendar(&self) -> Result<qagent_core::TradingCalendar, DataError> {
        self.0.get_calendar()
    }

    fn get_history(
        &self,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> Result<qagent_data::HistoryFrame, DataError> {
        self.0.get_history(symbol, start, end, adjust)
    }

    fn get_quotes(&self, symbols: &[String]) -> Result<qagent_data::QuotesResult, DataError> {
        self.0.get_quotes(symbols)
    }
}

fn to_planning_error(error: AgentError) -> PlanningError {
    if error.is_value_error() {
        return PlanningError::value(error.message);
    }
    match ErrorKind::parse(&error.class) {
        Some(kind) => PlanningError::new(kind, error.message),
        None => PlanningError::new(ErrorKind::RuntimeError, error.class),
    }
}

struct PlanningMarket<'a> {
    data: &'a dyn DataProvider,
    now: Option<MarketTime>,
}

impl AllocationProvider for PlanningMarket<'_> {
    fn etf_allocation(&mut self, now: Option<&MarketTime>) -> Result<Allocation, PlanningError> {
        let payload = self
            .data
            .get_etf_allocation(now.or(self.now.as_ref()))
            .map_err(to_planning_error)?;
        Allocation::from_value(&payload)
    }
}

impl QuoteProvider for PlanningMarket<'_> {
    fn quotes(&mut self, symbols: &[String]) -> Result<QuoteBook, PlanningError> {
        let payload = self.data.get_quotes(symbols).map_err(to_planning_error)?;
        QuoteBook::from_value(&payload)
    }
}

struct SnapshotStoreAdapter<'a> {
    store: &'a mut dyn AgentStore,
}

impl SnapshotStore for SnapshotStoreAdapter<'_> {
    fn save_snapshot(&mut self, payload: &Value) -> Result<String, PlanningError> {
        self.store.save_snapshot(payload).map_err(to_planning_error)
    }
}

struct RunArchiveAdapter<'a> {
    store: &'a mut dyn AgentStore,
}

impl RunArchive for RunArchiveAdapter<'_> {
    fn action_plans(&mut self, run_id: &str) -> Result<Vec<ArchivedPlan>, PlanningError> {
        let row = self
            .store
            .get_run(&Value::String(run_id.to_string()))
            .map_err(to_planning_error)?;
        let result = get(&row, "result").cloned().unwrap_or(Value::Null);
        let result = if truthy(&result) {
            result
        } else {
            Value::Object(Map::new())
        };
        let Some(result_map) = result.as_object() else {
            return Err(to_planning_error(AgentError::exception(
                "AttributeError",
                format!(
                    "'{}' object has no attribute 'get'",
                    crate::value::py_type_name(&result)
                ),
            )));
        };
        let plans = result_map
            .get("action_plans")
            .cloned()
            .unwrap_or(Value::Null);
        if !truthy(&plans) {
            return Ok(Vec::new());
        }
        let last = match &plans {
            Value::Array(items) => match items.last() {
                Some(value) => value.clone(),
                None => return Ok(Vec::new()),
            },
            Value::String(text) => match text.chars().last() {
                Some(ch) => Value::String(ch.to_string()),
                None => return Ok(Vec::new()),
            },
            Value::Object(_) => {
                return Err(PlanningError::new(ErrorKind::KeyError, "-1"));
            }
            other => {
                return Err(PlanningError::type_error(format!(
                    "'{}' object is not subscriptable",
                    crate::value::py_type_name(other)
                )));
            }
        };
        let archived = ArchivedPlan::from_value(&last)?;
        Ok(vec![archived])
    }
}

fn take_snapshot(payload: &mut Value, store: &mut dyn AgentStore) -> Result<(), AgentError> {
    let type_name = crate::value::py_type_name(payload);
    let Some(map) = payload.as_object_mut() else {
        // Python `payload.pop("_snapshot", None)` on a non-dict payload: a list's `pop`
        // rejects the second argument (TypeError); other types have no `pop` (AttributeError).
        if payload.is_array() {
            return Err(AgentError::exception(
                "TypeError",
                "pop() takes at most 1 argument (2 given)",
            ));
        }
        return Err(AgentError::exception(
            "AttributeError",
            format!("'{type_name}' object has no attribute 'pop'"),
        ));
    };
    let Some(snapshot) = map.remove("_snapshot") else {
        return Ok(());
    };
    if !snapshot.is_null() {
        let snapshot_id = store.save_snapshot(&snapshot)?;
        map.insert("snapshot_id".to_string(), Value::String(snapshot_id));
    }
    Ok(())
}

/// `arguments["id"]` / `arguments["run_id"]` as strings (non-strings follow Python `str`).
fn str_arg(arguments: &Value, key: &str) -> Result<String, AgentError> {
    match get(arguments, key) {
        Some(Value::String(text)) => Ok(text.clone()),
        Some(other) => Ok(py_str(other)),
        None => Err(AgentError::exception("KeyError", format!("'{key}'"))),
    }
}

fn int_arg(arguments: &Value, key: &str, default: i64) -> i64 {
    get(arguments, key)
        .and_then(Value::as_i64)
        .unwrap_or(default)
}

fn str_or_default<'a>(arguments: &'a Value, key: &str, default: &'a str) -> &'a str {
    get(arguments, key)
        .and_then(Value::as_str)
        .unwrap_or(default)
}

fn initial_cash(arguments: &Value) -> PyNumber {
    match get(arguments, "initial_cash") {
        None => PyNumber::int(100000),
        Some(Value::Number(number)) => {
            let token = number.to_string();
            if qagent_memory::pyvalue::int_text(number).is_some() {
                if let Some(int) = PyInt::parse(&token) {
                    return PyNumber::Int(int);
                }
            }
            PyNumber::float(token.parse::<f64>().unwrap_or(f64::NAN))
        }
        Some(_) => PyNumber::int(100000),
    }
}

/// `read_material` implementation used by [`BuiltinDispatcher`].
///
/// Production leaves the dispatcher's reader unset and calls
/// `qagent_materials::read_material` directly. Fixtures/tests can inject a
/// `qagent_materials::Materials` instance configured with a loopback resolver and policy
/// so the real `_fetch`/`_parse` code runs against an offline local server.
pub trait MaterialReader: Send + Sync {
    fn read_material(
        &self,
        location: &str,
        allowed_files: &[PathBuf],
    ) -> Result<qagent_materials::MaterialDocument, qagent_materials::MaterialError>;
}

/// Built-in dispatcher wired to the direct crates.
pub struct BuiltinDispatcher {
    pub registry: ToolRegistry,
    pub data: Option<Arc<dyn DataProvider>>,
    pub backtest_provider: Option<Arc<dyn BacktestProvider + Send + Sync>>,
    pub expert_paths: ExpertPaths,
    pub planning_now: Option<MarketTime>,
    pub expert_now: Option<PyDateTime>,
    /// Test/fixture override for `read_material`; `None` keeps the production
    /// `qagent_materials::read_material` path.
    pub material_reader: Option<Arc<dyn MaterialReader>>,
    /// Per-tool scripted outcomes (checked before schema validation, like patching
    /// `agent.dispatch` by name).
    pub overrides: HashMap<String, ScriptedOutcome>,
    /// Scripted outcome for every tool call (`patch.object(agent, "dispatch",
    /// return_value=...)` / `side_effect=[...]` in tests).
    pub default_override: Option<ScriptedOutcome>,
    /// Test hook for `paper._execute` failure in `step_session`.
    pub paper_execute_failure: Option<String>,
}

impl BuiltinDispatcher {
    pub fn new(registry: ToolRegistry) -> Self {
        Self {
            registry,
            data: None,
            backtest_provider: None,
            expert_paths: ExpertPaths::repo_default(),
            planning_now: None,
            expert_now: None,
            material_reader: None,
            overrides: HashMap::new(),
            default_override: None,
            paper_execute_failure: None,
        }
    }

    /// Built-in conversational registry, repository knowledge paths, no data/backtest
    /// providers (local tools work; network-backed tools need [`Self::live`] or a fixture
    /// provider).
    pub fn repo_default() -> Self {
        Self::new(ToolRegistry::builtin())
    }

    /// Built-in paper registry (`PAPER_TOOLS`), repository knowledge paths.
    pub fn paper_default() -> Self {
        Self::new(ToolRegistry::paper())
    }

    /// Production wiring: data tools, planning, review and backtest over one DataClient.
    pub fn live(client: Arc<DataClient>) -> Self {
        let provider = Arc::new(MarketDataProvider::new(SharedData(client.clone())));
        let mut dispatcher = Self::repo_default();
        dispatcher.data = Some(Arc::new(LiveDataProvider { client }));
        dispatcher.backtest_provider = Some(provider);
        dispatcher
    }

    pub fn with_scripted_data(mut self, provider: ScriptedDataProvider) -> Self {
        self.data = Some(Arc::new(provider));
        self
    }

    pub fn with_data_provider(mut self, provider: Arc<dyn DataProvider>) -> Self {
        self.data = Some(provider);
        self
    }

    pub fn with_expert_paths(mut self, paths: ExpertPaths) -> Self {
        self.expert_paths = paths;
        self
    }

    pub fn with_planning_now(mut self, now: MarketTime) -> Self {
        self.planning_now = Some(now);
        self
    }

    pub fn with_expert_now(mut self, now: PyDateTime) -> Self {
        self.expert_now = Some(now);
        self
    }

    pub fn with_material_reader(mut self, reader: Arc<dyn MaterialReader>) -> Self {
        self.material_reader = Some(reader);
        self
    }

    pub fn with_override(mut self, name: &str, outcome: ScriptedOutcome) -> Self {
        self.overrides.insert(name.to_string(), outcome);
        self
    }

    pub fn with_default_override(mut self, outcome: ScriptedOutcome) -> Self {
        self.default_override = Some(outcome);
        self
    }

    fn data(&self) -> Result<Arc<dyn DataProvider>, AgentError> {
        self.data
            .clone()
            .ok_or_else(|| AgentError::value("数据源未配置"))
    }

    fn data_or_missing(&self) -> Arc<dyn DataProvider> {
        self.data
            .clone()
            .unwrap_or_else(|| Arc::new(MissingDataProvider) as Arc<dyn DataProvider>)
    }

    fn dispatch_impl(
        &mut self,
        name: &str,
        arguments: &Value,
        ctx: &mut DispatchContext<'_>,
    ) -> Result<Value, AgentError> {
        if let Some(outcome) = self.overrides.get(name) {
            return outcome.resolve();
        }
        if let Some(outcome) = &self.default_override {
            return outcome.resolve();
        }
        let Some(schema) = self.registry.schema(name) else {
            return Err(AgentError::value("工具不在白名单中"));
        };
        validate(arguments, schema, "arguments")?;
        match name {
            "get_trading_framework" => get_trading_framework_at(&self.expert_paths),
            "get_historical_cases" => {
                let query = str_or_default(arguments, "query", "").to_string();
                let mut as_of = str_or_default(arguments, "as_of", "").to_string();
                let limit = int_arg(arguments, "limit", 3);
                let before = String::new();
                if let Some(paper) = ctx.paper_context.as_deref_mut() {
                    if !as_of.is_empty()
                        && expert_time(&as_of, "时间")?.instant_micros()
                            > expert_time(&paper.as_of, "时间")?.instant_micros()
                    {
                        return Err(AgentError::value("案例查询不得越过本轮初始观察时间"));
                    }
                    if as_of.is_empty() {
                        as_of = paper.as_of.clone();
                    }
                    let before = paper.training_before.clone();
                    let result = get_historical_cases_at(
                        &self.expert_paths,
                        &query,
                        &as_of,
                        limit,
                        &before,
                        self.expert_now,
                    )?;
                    if let Some(items) = get(&result, "items").and_then(Value::as_array) {
                        for item in items {
                            if let Some(id) = get(item, "id").and_then(Value::as_str) {
                                if !paper.case_ids.iter().any(|known| known == id) {
                                    paper.case_ids.push(id.to_string());
                                }
                            }
                        }
                    }
                    return Ok(result);
                }
                get_historical_cases_at(
                    &self.expert_paths,
                    &query,
                    &as_of,
                    limit,
                    &before,
                    self.expert_now,
                )
            }
            "get_opportunity_framework" => {
                let section = str_arg(arguments, "section")?;
                framework_section_at(&self.expert_paths.framework, &section)
            }
            "get_news" => {
                let keyword = str_or_default(arguments, "keyword", "");
                let days = int_arg(arguments, "days", 7);
                let limit = int_arg(arguments, "limit", 20);
                let mut payload = self.data()?.get_news(keyword, days, limit)?;
                take_snapshot(&mut payload, ctx.store)?;
                Ok(payload)
            }
            "get_quotes" => {
                let symbols: Vec<String> = get(arguments, "symbols")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let mut payload = self.data()?.get_quotes(&symbols)?;
                take_snapshot(&mut payload, ctx.store)?;
                Ok(payload)
            }
            "screen_etfs" => {
                let limit = int_arg(arguments, "limit", 3);
                let mut payload = self.data()?.screen_etfs(limit)?;
                take_snapshot(&mut payload, ctx.store)?;
                Ok(payload)
            }
            "get_disclosures" => {
                let symbol = str_arg(arguments, "symbol")?;
                let kind = str_or_default(arguments, "kind", "company");
                let start = str_or_default(arguments, "start", "");
                let end = str_or_default(arguments, "end", "");
                let limit = int_arg(arguments, "limit", 20);
                let mut payload = self
                    .data()?
                    .get_disclosures(&symbol, kind, start, end, limit)?;
                take_snapshot(&mut payload, ctx.store)?;
                Ok(payload)
            }
            "get_research_reports" => {
                let symbol = str_arg(arguments, "symbol")?;
                let limit = int_arg(arguments, "limit", 20);
                let mut payload = self.data()?.get_research_reports(&symbol, limit)?;
                take_snapshot(&mut payload, ctx.store)?;
                Ok(payload)
            }
            "plan_rebalance" => {
                let data = self.data_or_missing();
                let mut market = PlanningMarket {
                    data: data.as_ref(),
                    now: self.planning_now,
                };
                let mut plan =
                    plan_rebalance(ctx.portfolio, None, self.planning_now.as_ref(), &mut market)
                        .map_err(|error| AgentError::from_planning(&error))?;
                let mut store = SnapshotStoreAdapter { store: ctx.store };
                persist_plan(&mut store, &mut plan)
                    .map_err(|error| AgentError::from_planning(&error))?;
                parse_pyjson_text(&plan.to_out().to_python_json())
            }
            "review_plan" => {
                let run_id = str_arg(arguments, "run_id")?;
                if let Some(recall) = ctx.recall_ids {
                    if !recall_iter_contains(recall, &run_id) {
                        return Err(AgentError::value("仅可复盘当前远程会话的方案"));
                    }
                }
                let data = self.data_or_missing();
                let mut archive = RunArchiveAdapter { store: ctx.store };
                let mut quotes = PlanningMarket {
                    data: data.as_ref(),
                    now: self.planning_now,
                };
                let review = review_plan(
                    &mut archive,
                    &run_id,
                    self.planning_now.as_ref(),
                    &mut quotes,
                )
                .map_err(|error| AgentError::from_planning(&error))?;
                parse_pyjson_text(&review.to_python_json())
            }
            "read_material" => {
                let location = str_arg(arguments, "location")?;
                let allowed: Vec<PathBuf> = ctx.allowed_files.iter().map(PathBuf::from).collect();
                let document = match &self.material_reader {
                    Some(reader) => reader.read_material(&location, &allowed),
                    None => qagent_materials::read_material(&location, &allowed),
                }
                .map_err(|error| AgentError::from_material(&error))?;
                serde_json::to_value(&document)
                    .map_err(|error| AgentError::exception("TypeError", error.to_string()))
            }
            "run_backtest" => {
                let provider = self
                    .backtest_provider
                    .clone()
                    .ok_or_else(|| AgentError::value("回测数据源未配置"))?;
                let symbols: Vec<String> = get(arguments, "symbols")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let start = str_arg(arguments, "start")?;
                let end = str_arg(arguments, "end")?;
                let request = BacktestRequest::new(symbols, start, end)
                    .with_lookback(int_arg(arguments, "lookback", 60))
                    .with_top_k(int_arg(arguments, "top_k", 2))
                    .with_rebalance(str_or_default(arguments, "rebalance", "weekly"))
                    .with_initial_cash(initial_cash(arguments));
                let mut experiment_store = AgentExperimentStore { store: ctx.store };
                let result = qagent_backtest::run_backtest(
                    provider.as_ref(),
                    &request,
                    Some(StoreContext {
                        store: &mut experiment_store,
                        run_id: ctx.run_id,
                    }),
                )
                .map_err(|error| AgentError::from_backtest(&error))?;
                let text = result
                    .dumps(DumpOptions::canonical_compact())
                    .map_err(|error| AgentError::from_backtest(&error))?;
                serde_json::from_str(&text)
                    .map_err(|error| AgentError::value(format!("回测结果序列化失败: {error}")))
            }
            "propose_memory" => {
                if ctx.recall_ids.is_some() {
                    return Err(AgentError::value("远程会话不开放本机长期记忆管理"));
                }
                let text = get(arguments, "text").cloned().unwrap_or(Value::Null);
                let category = str_or_default(arguments, "category", "general");
                let source = format!("agent:{}", ctx.run_id);
                ctx.store.memory_add(&text, &source, true, category)
            }
            "update_working_state" => {
                let Some(working) = ctx.working_memory.as_deref_mut() else {
                    return Err(AgentError::value("缺少当前会话状态或更新字段"));
                };
                if !arguments
                    .as_object()
                    .map(|map| !map.is_empty())
                    .unwrap_or(false)
                {
                    return Err(AgentError::value("缺少当前会话状态或更新字段"));
                }
                let cleaned = clean(arguments, &Redactor::from_env())?;
                let Some(working_map) = working.as_object_mut() else {
                    return Err(AgentError::exception("TypeError", "会话状态不是对象"));
                };
                let Some(Value::Object(state)) = working_map.get_mut("state") else {
                    return Err(AgentError::exception("TypeError", "会话状态缺少 state"));
                };
                if let Some(updates) = cleaned.as_object() {
                    for (key, value) in updates {
                        state.insert(key.clone(), value.clone());
                    }
                }
                let mut out = Map::new();
                out.insert("state".to_string(), Value::Object(state.clone()));
                out.insert("scope".to_string(), Value::String("session".to_string()));
                out.insert("approved".to_string(), Value::Bool(false));
                Ok(Value::Object(out))
            }
            "list_runs" => {
                let rows = ctx.store.list_runs()?;
                let rows = match rows {
                    Value::Array(items) => items,
                    other => {
                        return Err(AgentError::exception(
                            "TypeError",
                            format!(
                                "'{}' object is not iterable",
                                crate::value::py_type_name(&other)
                            ),
                        ))
                    }
                };
                let filtered: Vec<Value> = match ctx.recall_ids {
                    None => rows,
                    Some(recall) => rows
                        .into_iter()
                        .filter(|row| {
                            get(row, "id")
                                .map(|id| recall_iter_contains(recall, &py_str(id)))
                                .unwrap_or(false)
                        })
                        .collect(),
                };
                Ok(Value::Array(filtered.into_iter().take(30).collect()))
            }
            "get_run" => {
                let id = str_arg(arguments, "id")?;
                if let Some(recall) = ctx.recall_ids {
                    if !recall_iter_contains(recall, &id) {
                        return Err(AgentError::value("仅可召回当前远程会话的历史"));
                    }
                    let row = ctx.store.get_run(&Value::String(id))?;
                    let result = get(&row, "result").cloned().unwrap_or(Value::Null);
                    let result = if truthy(&result) {
                        result
                    } else {
                        Value::Object(Map::new())
                    };
                    let result_map = result.as_object().ok_or_else(|| {
                        AgentError::exception(
                            "AttributeError",
                            format!(
                                "'{}' object has no attribute 'get'",
                                crate::value::py_type_name(&result)
                            ),
                        )
                    })?;
                    let mut out = Map::new();
                    out.insert(
                        "id".to_string(),
                        get(&row, "id")
                            .cloned()
                            .ok_or_else(|| AgentError::exception("KeyError", "'id'"))?,
                    );
                    out.insert(
                        "question".to_string(),
                        get(&row, "question")
                            .cloned()
                            .ok_or_else(|| AgentError::exception("KeyError", "'question'"))?,
                    );
                    out.insert(
                        "status".to_string(),
                        get(&row, "status")
                            .cloned()
                            .ok_or_else(|| AgentError::exception("KeyError", "'status'"))?,
                    );
                    out.insert(
                        "report".to_string(),
                        result_map
                            .get("report")
                            .cloned()
                            .unwrap_or_else(|| Value::String(String::new())),
                    );
                    out.insert(
                        "working_memory".to_string(),
                        result_map
                            .get("working_memory")
                            .cloned()
                            .unwrap_or(Value::Null),
                    );
                    return Ok(Value::Object(out));
                }
                ctx.store.get_run(&Value::String(id))
            }
            "paper_observe" => {
                let paper = ctx
                    .paper_context
                    .as_deref()
                    .ok_or_else(|| AgentError::value("缺少虚拟盘上下文"))?;
                clean(&paper.initial, &Redactor::from_env())
            }
            "paper_step" => {
                let action = str_arg(arguments, "action")?;
                let decision_summary = str_arg(arguments, "decision_summary")?;
                if crate::value::py_is_blank(&decision_summary) {
                    return Err(AgentError::value("虚拟盘决策摘要不可为空"));
                }
                let paper = ctx
                    .paper_context
                    .as_deref_mut()
                    .ok_or_else(|| AgentError::value("缺少虚拟盘上下文"))?;
                // Repeated calls in the same turn return the first recorded step before any
                // session/home access (matches `if paper_context["steps"]: return ...`).
                if !paper.steps.is_empty() {
                    return clean(&paper.steps[0], &Redactor::from_env());
                }
                let case_ids: Option<Vec<String>> = match get(arguments, "case_ids") {
                    None => None,
                    Some(Value::Array(items)) => {
                        let ids: Vec<String> = items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect();
                        if ids
                            .iter()
                            .any(|id| !paper.case_ids.iter().any(|known| known == id))
                        {
                            return Err(AgentError::value("只可引用本轮按时间屏障检索到的案例 ID"));
                        }
                        Some(ids)
                    }
                    Some(_) => None,
                };
                let home = ctx
                    .store
                    .home()
                    .map(PathBuf::from)
                    .ok_or_else(|| AgentError::value("虚拟盘存储缺少 home 目录"))?;
                // Python `step_session` validates the audit context before touching state:
                // run_id/model/protocol_id must be 1..=200-char strings with no control chars;
                // a non-string model (e.g. 7/["m"]/true) raises this exact ValueError.
                let valid_audit_text = |value: &str| -> bool {
                    let length = value.chars().count();
                    (1..=200).contains(&length) && !value.chars().any(|ch| (ch as u32) < 32)
                };
                let run_id_text = ctx.run_id.to_string();
                if !valid_audit_text(&run_id_text) {
                    return Err(AgentError::value("Invalid trusted paper audit context"));
                }
                let Some(paper_model_text) = paper
                    .model
                    .as_str()
                    .filter(|text| valid_audit_text(text))
                    .map(str::to_string)
                else {
                    return Err(AgentError::value("Invalid trusted paper audit context"));
                };
                let protocol_id = "expert_study_protocol_v1".to_string();
                if !valid_audit_text(&protocol_id) {
                    return Err(AgentError::value("Invalid trusted paper audit context"));
                }
                let audit = qagent_paper::AuditContext {
                    run_id: run_id_text,
                    model: paper_model_text,
                    protocol_id,
                    prompt_version: 1,
                };
                let options = qagent_paper::StepOptions {
                    expected_as_of: Some(paper.as_of.as_str()),
                    audit_context: Some(&audit),
                    execute_failure: self.paper_execute_failure.as_deref(),
                };
                let result = qagent_paper::step_session(
                    &home,
                    &paper.session_id,
                    &action,
                    &decision_summary,
                    case_ids.as_deref(),
                    &options,
                )
                .map_err(|error| AgentError::from_paper(&error))?;
                let result_value = result.to_serde().map_err(AgentError::value)?;
                let last_step = get(&result_value, "last_step")
                    .cloned()
                    .unwrap_or(Value::Null);
                let last_step = if truthy(&last_step) {
                    last_step
                } else {
                    Value::Object(Map::new())
                };
                if get(&last_step, "advanced").map(truthy).unwrap_or(false) {
                    // Record before any model explanation or rendering can fail.
                    let cleaned = clean(&result_value, &Redactor::from_env())?;
                    paper.steps.push(cleaned);
                } else {
                    let message = get(&last_step, "error")
                        .map(py_str)
                        .unwrap_or_else(|| "虚拟盘未推进".to_string());
                    return Err(AgentError::value(message));
                }
                Ok(result_value)
            }
            _ => Err(AgentError::value("工具不在白名单中")),
        }
    }
}

fn recall_iter_contains(recall: &[Value], id: &str) -> bool {
    recall
        .iter()
        .any(|item| py_eq(item, &Value::String(id.to_string())))
}

impl ToolDispatcher for BuiltinDispatcher {
    fn dispatch(
        &mut self,
        name: &str,
        arguments: &Value,
        ctx: &mut DispatchContext<'_>,
    ) -> Result<Value, AgentError> {
        self.dispatch_impl(name, arguments, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expert::ExpertPaths;
    use serde_json::json;
    use std::path::Path;

    struct NoStore;
    impl AgentStore for NoStore {
        fn create_run(&mut self, _q: &str, _k: &str) -> Result<String, AgentError> {
            Ok("run-1".into())
        }
        fn event(&mut self, _r: &str, _k: &str, _p: &Value) -> Result<(), AgentError> {
            Ok(())
        }
        fn finish_run(&mut self, _r: &str, _p: &Value, _s: &str) -> Result<(), AgentError> {
            Ok(())
        }
        fn get_run(&mut self, _id: &Value) -> Result<Value, AgentError> {
            Ok(json!({"id": "x", "question": "q", "status": "completed", "result": {}}))
        }
        fn list_runs(&mut self) -> Result<Value, AgentError> {
            Ok(Value::Array(vec![]))
        }
        fn memory_list(&mut self, _s: &str) -> Result<Value, AgentError> {
            Ok(Value::Array(vec![]))
        }
        fn memory_add(
            &mut self,
            _t: &Value,
            _s: &str,
            _p: bool,
            _c: &str,
        ) -> Result<Value, AgentError> {
            Ok(
                json!({"id": "memory-1", "text": "x", "status": "pending", "pending": true, "category": "general"}),
            )
        }
        fn save_snapshot(&mut self, payload: &Value) -> Result<String, AgentError> {
            let text = qagent_llm::pyjson::canonical(payload);
            Ok(format!("snap-{}", text.len()))
        }
        fn record_experiment(
            &mut self,
            _r: &str,
            _p: &Value,
            _s: Option<&str>,
            result: &Value,
        ) -> Result<Value, AgentError> {
            Ok(json!({"result": result}))
        }
        fn home(&self) -> Option<&Path> {
            None
        }
    }

    fn builtin() -> BuiltinDispatcher {
        BuiltinDispatcher::repo_default()
    }

    #[test]
    fn framework_and_study_tools_validate_and_return_data() {
        let mut store = NoStore;
        let mut ctx = DispatchContext {
            store: &mut store,
            run_id: "run-1",
            allowed_files: &[],
            portfolio: None,
            working_memory: None,
            recall_ids: None,
            paper_context: None,
        };
        let mut d = builtin();
        assert_eq!(
            d.dispatch("plan_rebalance", &json!({"cash": 1}), &mut ctx)
                .unwrap_err()
                .message,
            "arguments: unknown or missing properties"
        );
        let err = d
            .dispatch("review_plan", &json!({"run_id": "x"}), &mut ctx)
            .unwrap_err();
        assert_eq!(err.class, "ValueError");
        assert_eq!(err.message, "该运行没有已留档的行动方案");
        let framework = d
            .dispatch("get_trading_framework", &json!({}), &mut ctx)
            .unwrap();
        assert_eq!(framework["scope"], "study_only");
        let section = d
            .dispatch(
                "get_opportunity_framework",
                &json!({"section": "需求"}),
                &mut ctx,
            )
            .unwrap();
        assert!(section["content"]
            .as_str()
            .unwrap()
            .contains("从问题存在到可观测行动"));
    }

    #[test]
    fn working_state_replaces_fields_and_propose_memory_uses_store() {
        let mut store = NoStore;
        let mut working = json!({"state": {"goal": "", "constraints": [], "decisions": [], "completed": [], "open_questions": [], "next_steps": []}});
        let mut d = builtin();
        {
            let mut ctx = DispatchContext {
                store: &mut store,
                run_id: "run-1",
                allowed_files: &[],
                portfolio: None,
                working_memory: Some(&mut working),
                recall_ids: None,
                paper_context: None,
            };
            let out = d
                .dispatch(
                    "update_working_state",
                    &json!({"goal": "核对", "constraints": ["A"]}),
                    &mut ctx,
                )
                .unwrap();
            assert_eq!(out["state"]["goal"], "核对");
            assert_eq!(out["scope"], "session");
            assert_eq!(out["approved"], false);
            assert_eq!(
                out["state"].as_object().unwrap().keys().next().unwrap(),
                "goal"
            );
            let memory = d
                .dispatch(
                    "propose_memory",
                    &json!({"text": "关注回撤", "category": "preference"}),
                    &mut ctx,
                )
                .unwrap();
            assert_eq!(memory["status"], "pending");
            let err = d
                .dispatch("update_working_state", &json!({}), &mut ctx)
                .unwrap_err();
            assert_eq!(err.message, "缺少当前会话状态或更新字段");
        }
        assert_eq!(working["state"]["constraints"], json!(["A"]));
    }

    #[test]
    fn scripted_data_and_overrides() {
        let mut provider = ScriptedDataProvider::default();
        provider.results.insert(
            "get_news".into(),
            json!({"items": [{"title": "公告", "url": "https://example.test/a"}], "source": "test", "fetched_at": "now", "warnings": []}),
        );
        let mut d = BuiltinDispatcher::repo_default().with_scripted_data(provider);
        let mut store = NoStore;
        let mut ctx = DispatchContext {
            store: &mut store,
            run_id: "run-1",
            allowed_files: &[],
            portfolio: None,
            working_memory: None,
            recall_ids: None,
            paper_context: None,
        };
        let payload = d
            .dispatch("get_news", &json!({"keyword": "510300"}), &mut ctx)
            .unwrap();
        assert_eq!(payload["items"][0]["title"], "公告");
        let mut d = d.with_override("get_news", ScriptedOutcome::value_error("provider timeout"));
        let err = d.dispatch("get_news", &json!({}), &mut ctx).unwrap_err();
        assert_eq!(err.message, "provider timeout");
        let mut d = BuiltinDispatcher::repo_default().with_override(
            "run_backtest",
            ScriptedOutcome::result(json!({"summary": {"return": 0.1}, "details": "x"})),
        );
        let payload = d.dispatch("run_backtest", &json!({}), &mut ctx).unwrap();
        assert_eq!(payload["details"], "x");
    }

    #[test]
    fn backtest_tool_requires_provider_and_records_through_store() {
        let mut store = NoStore;
        let mut ctx = DispatchContext {
            store: &mut store,
            run_id: "run-1",
            allowed_files: &[],
            portfolio: None,
            working_memory: None,
            recall_ids: None,
            paper_context: None,
        };
        let mut d = builtin();
        let err = d
            .dispatch(
                "run_backtest",
                &json!({"symbols": ["510300", "510500"], "start": "2024-01-01", "end": "2024-01-31"}),
                &mut ctx,
            )
            .unwrap_err();
        assert_eq!(err.message, "回测数据源未配置");
    }

    #[test]
    fn expert_paths_are_injectable() {
        let root = ExpertPaths::from_repo_root(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .parent()
                .unwrap(),
        );
        assert!(root.framework.is_file());
    }

    #[test]
    fn paper_time_labels_and_blank_summary_match_original() {
        let mut store = NoStore;
        let valid_as_of = "2026-09-21T10:00:00+08:00";
        let mut paper = PaperContext {
            session_id: "session".into(),
            initial: json!({}),
            as_of: valid_as_of.into(),
            training_before: "2026-09-18T00:00:00+08:00".into(),
            steps: Vec::new(),
            case_ids: Vec::new(),
            model: Value::String("fake".to_string()),
        };
        let mut d = BuiltinDispatcher::paper_default();
        {
            let mut ctx = DispatchContext {
                store: &mut store,
                run_id: "run-1",
                allowed_files: &[],
                portfolio: None,
                working_memory: None,
                recall_ids: None,
                paper_context: Some(&mut paper),
            };
            // `_time` default label is "时间" inside paper mode (not 案例查询时间).
            let err = d
                .dispatch("get_historical_cases", &json!({"as_of": "bad"}), &mut ctx)
                .unwrap_err();
            assert_eq!(err.message, "时间无效", "{}", err.text());
            let err = d
                .dispatch(
                    "get_historical_cases",
                    &json!({"as_of": "2026-10-01T00:00:00"}),
                    &mut ctx,
                )
                .unwrap_err();
            assert_eq!(err.message, "时间须含时区");
            // A valid future as_of against a valid boundary is the barrier error; the
            // boundary's own parse failure is exercised below with paper.as_of = "bad".
            let err = d
                .dispatch(
                    "get_historical_cases",
                    &json!({"as_of": "2026-10-01T00:00:00+00:00"}),
                    &mut ctx,
                )
                .unwrap_err();
            assert_eq!(err.message, "案例查询不得越过本轮初始观察时间");
            // Decision summaries use Python strip(): C0 separator whitespace is empty.
            let err = d
                .dispatch(
                    "paper_step",
                    &json!({"action": "hold", "decision_summary": "\u{001c}"}),
                    &mut ctx,
                )
                .unwrap_err();
            assert_eq!(err.message, "虚拟盘决策摘要不可为空");
        }
        paper.as_of = "bad".into();
        let mut ctx = DispatchContext {
            store: &mut store,
            run_id: "run-1",
            allowed_files: &[],
            portfolio: None,
            working_memory: None,
            recall_ids: None,
            paper_context: Some(&mut paper),
        };
        let err = d
            .dispatch(
                "get_historical_cases",
                &json!({"as_of": "2026-10-01T00:00:00+00:00"}),
                &mut ctx,
            )
            .unwrap_err();
        assert_eq!(err.message, "时间无效");
    }

    struct StubMaterialReader {
        seen: std::sync::Mutex<Vec<String>>,
        fail: bool,
    }

    impl MaterialReader for StubMaterialReader {
        fn read_material(
            &self,
            location: &str,
            _allowed_files: &[PathBuf],
        ) -> Result<qagent_materials::MaterialDocument, qagent_materials::MaterialError> {
            self.seen.lock().unwrap().push(location.to_string());
            if self.fail {
                return Err(qagent_materials::MaterialError::value(
                    "Document unavailable: HTTP 404",
                ));
            }
            qagent_materials::Materials::new().parse(
                b"stub remote paragraph",
                "text/plain",
                "http://fixture.test/stub.txt",
            )
        }
    }

    #[test]
    fn material_reader_injection_overrides_read_material_only_when_set() {
        let mut store = NoStore;
        let mut ctx = DispatchContext {
            store: &mut store,
            run_id: "run-1",
            allowed_files: &[],
            portfolio: None,
            working_memory: None,
            recall_ids: None,
            paper_context: None,
        };
        let reader = Arc::new(StubMaterialReader {
            seen: std::sync::Mutex::new(Vec::new()),
            fail: false,
        });
        let mut d = builtin().with_material_reader(reader.clone());
        let payload = d
            .dispatch(
                "read_material",
                &json!({"location": "http://fixture.test/stub.txt"}),
                &mut ctx,
            )
            .unwrap();
        assert_eq!(payload["source"], "http://fixture.test/stub.txt");
        assert_eq!(payload["items"][0]["content"], "stub remote paragraph");
        assert_eq!(payload["items"][0]["source_type"], "external_material");
        assert_eq!(
            reader.seen.lock().unwrap().clone(),
            vec!["http://fixture.test/stub.txt".to_string()]
        );

        // Reader errors go through the same `AgentError::from_material` mapping.
        let failing = Arc::new(StubMaterialReader {
            seen: std::sync::Mutex::new(Vec::new()),
            fail: true,
        });
        let mut d = builtin().with_material_reader(failing);
        let err = d
            .dispatch(
                "read_material",
                &json!({"location": "http://fixture.test/missing"}),
                &mut ctx,
            )
            .unwrap_err();
        assert_eq!(err.class, "ValueError");
        assert_eq!(err.message, "Document unavailable: HTTP 404");

        // Production wiring leaves the reader unset, keeping `qagent_materials::read_material`.
        assert!(builtin().material_reader.is_none());
    }
}
