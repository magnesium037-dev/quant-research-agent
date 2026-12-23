//! Test/parity fixture injection for the app commands (`ask`/`chat`, `allocation`, `plan`,
//! `review`, `backtest`, `paper`, `episode`).
//!
//! Production runs the real `qagent-data` providers (`ReqwestTransport` + `HttpAkSource` +
//! `SystemClock`) and the real `store`; tests and the Python↔Rust golden generator set
//! `QAGENT_APP_FIXTURE` to a JSON document (see `rust/app/PORT-NOTES.md`) so every provider,
//! clock and id source is deterministic and no external socket is opened. The optional
//! `materials` block instead opens a loopback-only fixture listener so `read_material` runs
//! the real `qagent-materials` fetch/parse path offline (see `material_fixture.rs`). The
//! variable is never read unless it is set, so ordinary runs and the recorded app cases are
//! unaffected.
//!
//! This mirrors `store::Store::with_hooks` ("not for production callers") and the data
//! crate's `ScriptedAkSource`/`ScriptedTransport`/`FixedClock` seams.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use qagent_agent::testing::ScriptedResponse;
use qagent_data::ak::{AkCall, AkSource};
use qagent_data::value::json_to_py;
use qagent_data::{
    Clock, DataClient, FixedClock, HttpRequest, HttpResponse, HttpTransport, ProviderError,
    PyDateTime, PyJson, ReqwestTransport, SystemClock, TransportError,
};
use qagent_planning::time::MarketTime;
use serde_json::{Map, Value};
use store::{Store, StoreError};

use super::material_fixture::{self, MaterialFixtureSpec};

/// The environment variable naming the fixture document; unset for production.
pub const FIXTURE_ENV: &str = "QAGENT_APP_FIXTURE";
const SCHEMA: &str = "qagent/app-plan-fixture@1";

/// One parsed fixture document (see the module docs / `PORT-NOTES.md` for the schema).
#[derive(Debug, Clone)]
pub struct Fixture {
    /// Fixed instant used for `planning._now` (RFC 3339, market offset) and the data clock.
    pub now: String,
    /// Store clock base (RFC 3339 UTC) and per-call step in seconds.
    pub store_base: String,
    pub store_step: i64,
    /// Deterministic `uuid4().hex` replacements consumed by `Store::create_run`.
    pub run_ids: Vec<String>,
    /// `tool_trade_date_hist_sina` rows: `trade_date` values. Normal fixtures use date
    /// strings; other JSON values pass through unchanged so provider conversion errors can
    /// be reproduced (`[{"x": 1}]` makes pandas raise `TypeError`, which `paper.create_session`
    /// wraps as `Invalid paper session parameters`).
    pub calendar: Vec<Value>,
    /// Provider failure detail for the calendar call (Python `_call` error detail).
    pub calendar_error: Option<String>,
    /// `fund_etf_hist_em` rows keyed by symbol, in the post-AKShare Chinese column shape.
    pub history: BTreeMap<String, Vec<Value>>,
    /// Provider failure details for `fund_etf_hist_em`, keyed by symbol.
    pub history_errors: BTreeMap<String, String>,
    /// `get_news` rows: `stock_info_global_em` when `keyword` is empty and `stock_news_em`
    /// otherwise, in the post-AKShare Chinese column shape (`新闻标题`/`新闻内容`/`发布时间`/
    /// `新闻链接`, plus the `标题`/`摘要`/`链接` fallbacks honoured by both implementations).
    pub news: Vec<Value>,
    /// `get_disclosures(kind="company")` rows (`stock_individual_notice_report`):
    /// `公告标题`/`公告日期`/`网址` (or `链接`).
    pub disclosures: Vec<Value>,
    /// `get_disclosures(kind="fund")` rows (`fund_announcement_report_em`); `None` falls back
    /// to `disclosures`, while `Some(vec![])` is an explicit empty fund feed.
    pub fund_disclosures: Option<Vec<Value>>,
    /// `get_research_reports` rows (`stock_research_report_em`):
    /// `报告名称`/`日期`/`报告PDF链接`.
    pub reports: Vec<Value>,
    /// Raw GBK Tencent quote response bytes, hex encoded (fixture JSON is UTF-8 only).
    pub quote_bytes: Option<Vec<u8>>,
    /// Transport failure kind (`TimeoutError`, `URLError`, ...) instead of a quote body.
    pub quote_error: Option<String>,
    /// Deterministic `paper.create_session` session id (Python `paper.uuid4().hex`).
    pub paper_session_id: Option<String>,
    /// Scripted model responses for offline `ask`/`chat --plain` runs (`ScriptedModelClient`
    /// stand-in for `qagent.agent.client_from_env`); empty means the production client path.
    pub model_responses: Vec<ScriptedResponse>,
    /// Deterministic `episode.uuid.uuid4().hex` replacements for `episode create` / `episode
    /// run` (episode id, then decision step ids); empty keeps the random uuid.
    pub episode_ids: Vec<String>,
    /// Offline evidence archive for `episode create` (equivalent to passing this array as the
    /// `--source-packet` JSON); `None` uses the repository default archive / `--source-packet`.
    pub episode_sources: Option<Value>,
    /// Offline remote-material seam: a loopback HTTP fixture server + `Materials` instance
    /// used for `read_material` by `ask`/`chat` when present (see `material_fixture.rs`).
    pub materials: Option<MaterialFixtureSpec>,
}

/// `load_from_env()`: `Ok(None)` when the variable is unset (production path).
pub fn load_from_env() -> Result<Option<Fixture>, StoreError> {
    let Some(path) = std::env::var_os(FIXTURE_ENV) else {
        return Ok(None);
    };
    if path.is_empty() {
        return Ok(None);
    }
    let path = PathBuf::from(path);
    let value = load_merged(&path).map_err(|message| {
        StoreError::new(
            "ValueError",
            format!("无效的 {} 夹具 {}: {message}", FIXTURE_ENV, path.display()),
        )
    })?;
    Ok(Some(Fixture::from_value(&value).map_err(|message| {
        StoreError::new(
            "ValueError",
            format!("无效的 {} 夹具 {}: {message}", FIXTURE_ENV, path.display()),
        )
    })?))
}

/// Load a fixture document, resolving an optional `"extends": "<sibling file>"` chain with a
/// shallow object merge (child keys replace parent keys).
fn load_merged(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let mut value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let extend = value
        .as_object()
        .and_then(|obj| obj.get("extends"))
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(relative) = extend {
        let parent_path = path
            .parent()
            .map(|dir| dir.join(&relative))
            .unwrap_or_else(|| PathBuf::from(&relative));
        let parent = load_merged(&parent_path)?;
        if let (Value::Object(parent_map), Value::Object(child_map)) = (&parent, &mut value) {
            let mut merged = parent_map.clone();
            for (key, item) in child_map.iter() {
                merged.insert(key.clone(), item.clone());
            }
            *child_map = merged;
        }
        if let Some(obj) = value.as_object_mut() {
            obj.remove("extends");
        }
    }
    Ok(value)
}

fn hex_decode(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("quotes.hex 须为偶数长度的十六进制文本".to_string());
    }
    let mut bytes = Vec::with_capacity(text.len() / 2);
    let raw = text.as_bytes();
    for index in (0..raw.len()).step_by(2) {
        let pair = std::str::from_utf8(&raw[index..index + 2]).map_err(|e| e.to_string())?;
        let byte = u8::from_str_radix(pair, 16).map_err(|e| e.to_string())?;
        bytes.push(byte);
    }
    Ok(bytes)
}

impl Fixture {
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "夹具顶层须为对象".to_string())?;
        let schema = obj.get("schema").and_then(Value::as_str).unwrap_or("");
        if schema != SCHEMA {
            return Err(format!("schema 须为 {SCHEMA}，实际为 {schema:?}"));
        }
        let now = obj
            .get("now")
            .and_then(Value::as_str)
            .ok_or_else(|| "缺少 now".to_string())?
            .to_string();
        let store_obj = obj
            .get("store")
            .and_then(Value::as_object)
            .ok_or_else(|| "缺少 store".to_string())?;
        let store_base = store_obj
            .get("clock_base")
            .and_then(Value::as_str)
            .ok_or_else(|| "缺少 store.clock_base".to_string())?
            .to_string();
        let store_step = store_obj
            .get("clock_step_seconds")
            .and_then(Value::as_i64)
            .unwrap_or(1);
        let run_ids = match store_obj.get("run_ids") {
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| "store.run_ids 须为字符串列表".to_string())
                })
                .collect::<Result<Vec<_>, _>>()?,
            None => Vec::new(),
            Some(_) => return Err("store.run_ids 须为字符串列表".to_string()),
        };
        let calendar = match obj.get("calendar") {
            Some(Value::Array(items)) => items.clone(),
            None => Vec::new(),
            Some(_) => return Err("calendar 须为数组".to_string()),
        };
        let calendar_error = optional_string(obj.get("calendar_error"), "calendar_error")?;
        let mut history = BTreeMap::new();
        if let Some(Value::Object(map)) = obj.get("history") {
            for (symbol, rows) in map {
                let Value::Array(items) = rows else {
                    return Err(format!("history.{symbol} 须为行对象列表"));
                };
                for row in items {
                    if !row.is_object() {
                        return Err(format!("history.{symbol} 须为行对象列表"));
                    }
                }
                history.insert(symbol.clone(), items.clone());
            }
        } else if obj.get("history").is_some_and(|v| !v.is_null()) {
            return Err("history 须为 代码→行列表 的对象".to_string());
        }
        let mut history_errors = BTreeMap::new();
        match obj.get("history_errors") {
            Some(Value::Object(map)) => {
                for (symbol, detail) in map {
                    let detail = detail
                        .as_str()
                        .ok_or_else(|| format!("history_errors.{symbol} 须为字符串"))?;
                    history_errors.insert(symbol.clone(), detail.to_string());
                }
            }
            None | Some(Value::Null) => {}
            Some(_) => return Err("history_errors 须为 代码→字符串 的对象".to_string()),
        }
        // Post-AKShare row lists: every row is an object with the canonical column names;
        // `pd.DataFrame(rows).to_json(orient="records", ...)` is the identity on them when
        // all rows share the same columns and value types (times stay strings). `None`
        // means absent, so `fund_disclosures` can fall back to `disclosures`.
        let news = optional_rows(obj.get("news"), "news")?;
        let disclosures = optional_rows(obj.get("disclosures"), "disclosures")?;
        let fund_disclosures = match obj.get("fund_disclosures") {
            None | Some(Value::Null) => None,
            Some(Value::Array(items)) => Some(rows_list(items, "fund_disclosures")?),
            Some(_) => return Err("fund_disclosures 须为行对象列表".to_string()),
        };
        let reports = optional_rows(obj.get("reports"), "reports")?;
        let mut quote_bytes = None;
        let mut quote_error = None;
        match obj.get("quotes") {
            None | Some(Value::Null) => {}
            Some(Value::Object(quotes)) => {
                if let Some(hex) = quotes.get("hex") {
                    let hex = hex
                        .as_str()
                        .ok_or_else(|| "quotes.hex 须为字符串".to_string())?;
                    quote_bytes = Some(hex_decode(hex)?);
                }
                quote_error =
                    optional_string(quotes.get("transport_error"), "quotes.transport_error")?;
                if quote_bytes.is_none() && quote_error.is_none() && !quotes.is_empty() {
                    return Err("quotes 须含 hex 或 transport_error".to_string());
                }
            }
            Some(_) => return Err("quotes 须为对象".to_string()),
        }
        let paper_session_id = optional_string(obj.get("paper_session_id"), "paper_session_id")?;
        // `{WORKDIR}` in scripted model responses is the per-run working directory: tool-call
        // arguments carry it as JSON text, so the path is JSON-escaped there; every other
        // string gets the raw path. The placeholder only exists in fixtures.
        let workdir = std::env::current_dir()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        let model_responses = match obj.get("model_responses") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| {
                    let item = if workdir.is_empty() {
                        item.clone()
                    } else {
                        substitute_workdir(item, &workdir)
                    };
                    parse_model_response(&item)
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => return Err("model_responses 须为响应对象列表".to_string()),
        };
        let episode_ids = match obj.get("episode_ids") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| "episode_ids 须为字符串列表".to_string())
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => return Err("episode_ids 须为字符串列表".to_string()),
        };
        let episode_sources = match obj.get("episode_sources") {
            None | Some(Value::Null) => None,
            Some(value @ Value::Array(_)) => Some(value.clone()),
            Some(_) => return Err("episode_sources 须为来源对象列表".to_string()),
        };
        let materials = match obj.get("materials") {
            None | Some(Value::Null) => None,
            Some(value) => Some(material_fixture::parse_material_spec(value)?),
        };
        Ok(Fixture {
            now,
            store_base,
            store_step,
            run_ids,
            calendar,
            calendar_error,
            history,
            history_errors,
            news,
            disclosures,
            fund_disclosures,
            reports,
            quote_bytes,
            quote_error,
            paper_session_id,
            model_responses,
            episode_ids,
            episode_sources,
            materials,
        })
    }

    /// Fixed market instant (`planning._now`).
    pub fn market_time(&self) -> Result<MarketTime, StoreError> {
        qagent_planning::parse_iso(&self.now).ok_or_else(|| {
            StoreError::value(format!("夹具 now 不是带时区的 ISO 时间: {}", self.now))
        })
    }
}

/// One scripted model response:
/// * `{"error": {"class": "ValueError", "message": "..."}}` — raised by the client;
/// * `{"cancelled": true}` — `KeyboardInterrupt` (cancel);
/// * `{"stream": {"events": [{"kind": "stream"|"tokens", "value": {...}}, ...], "message":
///   {"content": ..., "reasoning_content": ..., "tool_calls": [...]}, "chunks": [...]}` — one
///   streamed turn. With `chunks` (optional, an array of OpenAI chunk objects) the chunks are
///   replayed through `agent.streamed_message`'s assembly/validation path and are
///   authoritative: `events` is ignored and `message`, when present, is only compared against
///   the assembled result. Without `chunks` (legacy fixtures) the pre-baked `events` are
///   emitted and `message` is returned as-is (`message` is required in that case). The Python
///   recording seam (`scripts/record_original.py`) consumes `chunks` from the same item;
/// * any other object — the raw non-streaming response body (`{"choices": [...]}`) returned by
///   `ScriptedModelClient::create` (and consumed by the agent loop like a `FakeClient` reply).
///
/// A response object may contain the `{WORKDIR}` placeholder, replaced by the process working
/// directory before `ScriptedModelClient` is built by the calling unit. `arguments` is itself a
/// JSON document, so the replacement there is JSON-escaped; other strings get the raw path.
fn substitute_workdir(value: &Value, cwd: &str) -> Value {
    match value {
        Value::String(text) => Value::String(text.replace("{WORKDIR}", cwd)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| substitute_workdir(item, cwd))
                .collect(),
        ),
        Value::Object(map) => {
            let escaped = serde_json::to_string(cwd).unwrap_or_else(|_| format!("\"{cwd}\""));
            let escaped = escaped.trim_matches('"');
            let mut out = Map::new();
            for (key, item) in map {
                let replaced = if key == "arguments" {
                    match item {
                        Value::String(text) => Value::String(text.replace("{WORKDIR}", escaped)),
                        other => substitute_workdir(other, cwd),
                    }
                } else {
                    substitute_workdir(item, cwd)
                };
                out.insert(key.clone(), replaced);
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn parse_model_response(value: &Value) -> Result<ScriptedResponse, String> {
    let Some(object) = value.as_object() else {
        return Err("model_responses 的每一项须为对象".to_string());
    };
    if let Some(error) = object.get("error") {
        let Some(error) = error.as_object() else {
            return Err("model_responses.error 须为对象".to_string());
        };
        let class = error
            .get("class")
            .and_then(Value::as_str)
            .ok_or_else(|| "model_responses.error.class 须为字符串".to_string())?;
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .ok_or_else(|| "model_responses.error.message 须为字符串".to_string())?;
        return Ok(ScriptedResponse::Error {
            class: class.to_string(),
            message: message.to_string(),
        });
    }
    if object.get("cancelled").and_then(Value::as_bool) == Some(true) {
        return Ok(ScriptedResponse::Cancelled);
    }
    if let Some(stream) = object.get("stream") {
        let Some(stream) = stream.as_object() else {
            return Err("model_responses.stream 须为对象".to_string());
        };
        // `chunks` selects the Python-equivalent replay path; absent/null keeps the legacy
        // pre-baked `events` + `message` behavior.
        let chunks = match stream.get("chunks") {
            None | Some(Value::Null) => None,
            Some(Value::Array(items)) => {
                if items.iter().any(|item| !item.is_object()) {
                    return Err("model_responses.stream.chunks 须为对象列表".to_string());
                }
                Some(items.clone())
            }
            Some(_) => return Err("model_responses.stream.chunks 须为对象列表".to_string()),
        };
        let events = match stream.get("events") {
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| {
                    let Some(event) = item.as_object() else {
                        return Err("model_responses.stream.events 项须为对象".to_string());
                    };
                    let kind = event.get("kind").and_then(Value::as_str).ok_or_else(|| {
                        "model_responses.stream.events.kind 须为字符串".to_string()
                    })?;
                    let value = event.get("value").cloned().unwrap_or(Value::Null);
                    Ok((kind.to_string(), value))
                })
                .collect::<Result<Vec<_>, String>>()?,
            None | Some(Value::Null) => Vec::new(),
            Some(_) => return Err("model_responses.stream.events 须为对象列表".to_string()),
        };
        let message = match stream.get("message") {
            Some(value) if value.is_object() => value.clone(),
            // Chunks are authoritative; `message` is optional there (only compared if given).
            None | Some(Value::Null) if chunks.is_some() => Value::Null,
            _ => return Err("model_responses.stream.message 须为助手消息对象".to_string()),
        };
        return Ok(ScriptedResponse::Stream {
            events,
            message,
            chunks,
        });
    }
    Ok(ScriptedResponse::Message(value.clone()))
}

fn optional_string(value: Option<&Value>, field: &str) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("{field} 须为字符串")),
    }
}

/// Validate a fixture row list: every entry must be a JSON object (one provider record).
fn rows_list(items: &[Value], field: &str) -> Result<Vec<Value>, String> {
    if items.iter().any(|item| !item.is_object()) {
        return Err(format!("{field} 须为行对象列表"));
    }
    Ok(items.to_vec())
}

/// Absent or `null` row lists are empty; anything else must be a list of row objects.
fn optional_rows(value: Option<&Value>, field: &str) -> Result<Vec<Value>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => rows_list(items, field),
        Some(_) => Err(format!("{field} 须为行对象列表")),
    }
}

/// `Store` with the fixture's deterministic id and clock hooks (production: `Store::new`).
pub fn open_store(home: &Path, fixture: Option<&Fixture>) -> Result<Store, StoreError> {
    let Some(fixture) = fixture else {
        return Store::new(home);
    };
    let base: DateTime<Utc> = DateTime::parse_from_rfc3339(&fixture.store_base)
        .map_err(|error| {
            StoreError::value(format!(
                "夹具 store.clock_base 无效 ({}): {error}",
                fixture.store_base
            ))
        })?
        .with_timezone(&Utc);
    let step = fixture.store_step;
    let ids = fixture.run_ids.clone();
    let next_id = Arc::new(AtomicUsize::new(0));
    let ids_for_hook = ids.clone();
    let id_fn = move || {
        let index = next_id.fetch_add(1, Ordering::SeqCst);
        ids_for_hook
            .get(index)
            .cloned()
            .unwrap_or_else(|| format!("fixture-run-{index}"))
    };
    let tick = Arc::new(AtomicI64::new(0));
    let now_fn = move || {
        let index = tick.fetch_add(1, Ordering::SeqCst);
        base + Duration::seconds(step.saturating_mul(index))
    };
    Store::with_hooks(home, id_fn, now_fn)
}

/// Offline `AkSource`: serves the fixture's calendar/history rows and provider errors, keyed by
/// the `AkCall` (not by call order, so the 4-thread allocation pool stays deterministic).
struct FixtureAkSource {
    calendar: Vec<Value>,
    calendar_error: Option<String>,
    history: BTreeMap<String, Vec<Value>>,
    history_errors: BTreeMap<String, String>,
    news: Vec<Value>,
    disclosures: Vec<Value>,
    fund_disclosures: Option<Vec<Value>>,
    reports: Vec<Value>,
    calls: Mutex<Vec<AkCall>>,
}

impl FixtureAkSource {
    fn new(fixture: &Fixture) -> Self {
        Self {
            calendar: fixture.calendar.clone(),
            calendar_error: fixture.calendar_error.clone(),
            history: fixture.history.clone(),
            history_errors: fixture.history_errors.clone(),
            news: fixture.news.clone(),
            disclosures: fixture.disclosures.clone(),
            fund_disclosures: fixture.fund_disclosures.clone(),
            reports: fixture.reports.clone(),
            calls: Mutex::new(Vec::new()),
        }
    }
}

/// Fixture rows already have the post-AKShare (Python-JSON) shape, so they pass through
/// `json_to_py` unchanged: Chinese column order, strings/ints/floats/nulls preserved.
fn rows_to_py(rows: &[Value]) -> Vec<PyJson> {
    rows.iter().map(json_to_py).collect()
}

impl AkSource for FixtureAkSource {
    fn fetch(&self, call: &AkCall) -> Result<Vec<PyJson>, ProviderError> {
        self.calls
            .lock()
            .expect("fixture ak calls lock")
            .push(call.clone());
        match call {
            AkCall::ToolTradeDateHistSina => {
                if let Some(detail) = &self.calendar_error {
                    return Err(ProviderError::new(detail.clone()));
                }
                Ok(self
                    .calendar
                    .iter()
                    .map(|date| PyJson::Object(vec![("trade_date".to_string(), json_to_py(date))]))
                    .collect())
            }
            AkCall::FundEtfHistEm { symbol, .. } => {
                if let Some(detail) = self.history_errors.get(symbol) {
                    return Err(ProviderError::new(detail.clone()));
                }
                Ok(self
                    .history
                    .get(symbol)
                    .map(|rows| rows_to_py(rows))
                    .unwrap_or_default())
            }
            // `get_news`: both the global fast-news feed and the per-symbol search read the
            // fixture's `news` rows; the keyword is only carried on the call for logging.
            AkCall::StockInfoGlobalEm | AkCall::StockNewsEm { .. } => Ok(rows_to_py(&self.news)),
            AkCall::StockIndividualNoticeReport { .. } => Ok(rows_to_py(&self.disclosures)),
            AkCall::FundAnnouncementReportEm { .. } => Ok(rows_to_py(
                self.fund_disclosures
                    .as_deref()
                    .unwrap_or(&self.disclosures),
            )),
            AkCall::StockResearchReportEm { .. } => Ok(rows_to_py(&self.reports)),
        }
    }
}

/// Offline `HttpTransport`: returns the fixture's raw quote bytes or transport error.
struct FixtureTransport {
    quote_bytes: Option<Vec<u8>>,
    quote_error: Option<String>,
}

impl HttpTransport for FixtureTransport {
    fn get(&self, _request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        if let Some(kind) = &self.quote_error {
            return Err(TransportError::new(kind.clone()));
        }
        match &self.quote_bytes {
            Some(bytes) => Ok(HttpResponse {
                status: 200,
                body: bytes.clone(),
            }),
            None => Err(TransportError::new("RuntimeError")),
        }
    }
}

/// Build the market client: real providers by default, fixture providers when a fixture is set.
pub fn build_client(fixture: Option<&Fixture>) -> Result<DataClient, StoreError> {
    match fixture {
        Some(fixture) => {
            let now = fixture.market_time()?;
            let clock: Arc<dyn Clock> = Arc::new(FixedClock(PyDateTime::from_epoch_micros(
                now.unix_micros(),
                0,
            )));
            let transport: Arc<dyn HttpTransport> = Arc::new(FixtureTransport {
                quote_bytes: fixture.quote_bytes.clone(),
                quote_error: fixture.quote_error.clone(),
            });
            let source: Arc<dyn AkSource> = Arc::new(FixtureAkSource::new(fixture));
            Ok(DataClient::new(source, transport, clock))
        }
        None => {
            let transport = ReqwestTransport::new()
                .map_err(|error| StoreError::new("RuntimeError", error.to_string()))?;
            let transport: Arc<dyn HttpTransport> = Arc::new(transport);
            let clock: Arc<dyn Clock> = Arc::new(SystemClock);
            let source: Arc<dyn AkSource> = Arc::new(qagent_data::HttpAkSource::new(
                transport.clone(),
                clock.clone(),
            ));
            Ok(DataClient::new(source, transport, clock))
        }
    }
}

/// True when a fixture is active (used by tests to assert the offline path).
#[allow(dead_code)]
pub fn active() -> bool {
    std::env::var_os(FIXTURE_ENV).is_some_and(|path| !path.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_decode_rejects_odd_or_non_hex_text() {
        assert_eq!(hex_decode("0aFF").unwrap(), vec![0x0a, 0xff]);
        assert!(hex_decode("0").is_err());
        assert!(hex_decode("zz").is_err());
    }

    #[test]
    fn extends_merges_shallowly_and_child_wins() {
        let dir =
            std::env::temp_dir().join(format!("qagent-app-fixture-ext-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let parent = dir.join("parent.json");
        let child = dir.join("child.json");
        std::fs::write(
            &parent,
            r#"{"schema":"qagent/app-plan-fixture@1","now":"2026-09-21T10:00:00+08:00","calendar":["2026-05-01"],"store":{"clock_base":"2026-09-21T08:00:00.123456+00:00","run_ids":["a"]}}"#,
        )
        .unwrap();
        std::fs::write(
            &child,
            r#"{"extends":"parent.json","now":"2026-09-23T10:00:00+08:00"}"#,
        )
        .unwrap();
        let merged = load_merged(&child).unwrap();
        assert_eq!(merged["now"], "2026-09-23T10:00:00+08:00");
        assert_eq!(merged["calendar"][0], "2026-05-01");
        assert!(merged.get("extends").is_none());
        let fixture = Fixture::from_value(&merged).unwrap();
        assert_eq!(
            fixture.calendar,
            vec![Value::String("2026-05-01".to_string())]
        );
        assert_eq!(fixture.store_step, 1);
        assert!(fixture.quote_bytes.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn materials_block_parses_and_stays_optional() {
        let plain = fixture_with(serde_json::json!({}));
        assert!(plain.materials.is_none());
        let fixture = fixture_with(serde_json::json!({
            "materials": {
                "port": 38471,
                "responses": {
                    "http://materials.fixture.test:38471/note.txt": {
                        "headers": {"Content-Type": "text/plain"},
                        "body": "hello"
                    }
                }
            }
        }));
        let spec = fixture.materials.expect("materials spec");
        assert_eq!(spec.port, 38471);
        let route = spec.routes.get("/note.txt").expect("route");
        assert_eq!(route.status, 200);
        assert_eq!(route.body, b"hello");
        assert_eq!(
            route.headers,
            vec![("Content-Type".to_string(), "text/plain".to_string())]
        );
        let bad = Fixture::from_value(&serde_json::json!({
            "schema": "qagent/app-plan-fixture@1",
            "now": "2026-09-21T10:00:00+08:00",
            "store": {"clock_base": "2026-09-21T08:00:00.123456+00:00", "run_ids": ["a"]},
            "materials": {"port": 0, "responses": {}}
        }))
        .unwrap_err();
        assert!(bad.contains("materials.port"), "{bad}");
    }

    #[test]
    fn non_string_calendar_values_pass_through_for_provider_errors() {
        let value = serde_json::json!({
            "schema": "qagent/app-plan-fixture@1",
            "now": "2026-04-27T10:00:00+08:00",
            "calendar": [{"x": 1}, true, ["y"]],
            "store": {"clock_base": "2026-04-27T01:00:00.200000+00:00", "run_ids": ["a"]}
        });
        let fixture = Fixture::from_value(&value).unwrap();
        assert_eq!(
            fixture.calendar,
            vec![
                serde_json::json!({"x": 1}),
                serde_json::json!(true),
                serde_json::json!(["y"])
            ]
        );
        let bad = Fixture::from_value(&serde_json::json!({
            "schema": "qagent/app-plan-fixture@1",
            "now": "2026-04-27T10:00:00+08:00",
            "calendar": "2026-05-01",
            "store": {"clock_base": "2026-04-27T01:00:00.200000+00:00", "run_ids": ["a"]}
        }))
        .expect_err("calendar must be an array");
        assert!(bad.contains("calendar 须为数组"), "{bad}");
    }

    #[test]
    fn open_store_hooks_are_deterministic() {
        let dir =
            std::env::temp_dir().join(format!("qagent-app-fixture-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fixture = Fixture {
            now: "2026-09-21T10:00:00+08:00".into(),
            store_base: "2026-09-21T08:00:00.123456+00:00".into(),
            store_step: 1,
            run_ids: vec!["run-1".into(), "run-2".into()],
            calendar: Vec::new(),
            calendar_error: None,
            history: BTreeMap::new(),
            history_errors: BTreeMap::new(),
            news: Vec::new(),
            disclosures: Vec::new(),
            fund_disclosures: None,
            reports: Vec::new(),
            quote_bytes: None,
            quote_error: None,
            paper_session_id: None,
            model_responses: Vec::new(),
            episode_ids: Vec::new(),
            episode_sources: None,
            materials: None,
        };
        let mut store = open_store(&dir, Some(&fixture)).unwrap();
        let first = store.create_run("q", "k").unwrap();
        let second = store.create_run("q", "k").unwrap();
        assert_eq!(first, "run-1");
        assert_eq!(second, "run-2");
        let run = store.get_run("run-1").unwrap();
        assert_eq!(run["created_at"], "2026-09-21T08:00:00.123456+00:00");
        assert_eq!(run["updated_at"], "2026-09-21T08:00:00.123456+00:00");
        store
            .finish_run("run-1", serde_json::json!({"ok": true}), "completed")
            .unwrap();
        let run = store.get_run("run-1").unwrap();
        assert_eq!(run["updated_at"], "2026-09-21T08:00:02.123456+00:00");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn model_response_workdir_placeholder_is_substituted() {
        let cwd = std::env::current_dir()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let value = serde_json::json!({
            "schema": "qagent/app-plan-fixture@1",
            "now": "2026-09-21T10:00:00+08:00",
            "store": {
                "clock_base": "2026-09-21T08:00:00.123456+00:00",
                "run_ids": ["a"]
            },
            "model_responses": [{
                "choices": [{
                    "index": 0,
                    "message": {
                        "role": "assistant",
                        "content": "读取 {WORKDIR}/a.md",
                        "tool_calls": [{
                            "id": "read-0",
                            "type": "function",
                            "function": {
                                "name": "read_material",
                                "arguments": "{\"location\": \"{WORKDIR}/a.md\"}"
                            }
                        }]
                    },
                    "finish_reason": "tool_calls"
                }]
            }]
        });
        let fixture = Fixture::from_value(&value).unwrap();
        let ScriptedResponse::Message(message) = &fixture.model_responses[0] else {
            panic!("expected a message response");
        };
        let body = &message["choices"][0]["message"];
        assert_eq!(body["content"], format!("读取 {cwd}/a.md"));
        let arguments = body["tool_calls"][0]["function"]["arguments"]
            .as_str()
            .unwrap();
        let parsed: Value = serde_json::from_str(arguments).unwrap();
        assert_eq!(parsed["location"], format!("{cwd}/a.md"));
    }

    fn rows_of(value: &Value) -> Vec<PyJson> {
        value
            .as_array()
            .expect("row list")
            .iter()
            .map(json_to_py)
            .collect()
    }

    fn fixture_with(extra: Value) -> Fixture {
        let mut document = serde_json::json!({
            "schema": "qagent/app-plan-fixture@1",
            "now": "2026-09-21T10:00:00+08:00",
            "store": {
                "clock_base": "2026-09-21T08:00:00.123456+00:00",
                "run_ids": ["a"]
            }
        });
        for (key, value) in extra.as_object().expect("extra object") {
            document[key] = value.clone();
        }
        Fixture::from_value(&document).expect("valid fixture")
    }

    #[test]
    fn fixture_ak_source_serves_news_disclosures_and_reports() {
        let rows = serde_json::json!({
            "news": [
                {
                    "新闻标题": "标题一",
                    "新闻内容": "正文一",
                    "发布时间": "2026-09-18 09:30:00",
                    "新闻链接": "https://example.test/news/1"
                },
                {
                    "新闻标题": "标题二",
                    "新闻内容": null,
                    "发布时间": "2026-09-17T09:30:00",
                    "新闻链接": "https://example.test/news/2"
                }
            ],
            "disclosures": [{
                "公告标题": "公告一",
                "公告日期": "2026-09-10T00:00:00.000",
                "网址": "https://example.test/notice/1"
            }],
            "reports": [{
                "序号": 1,
                "报告名称": "研报一",
                "日期": "2026-09-05T00:00:00.000",
                "报告PDF链接": "https://example.test/report/1.pdf"
            }]
        });
        let fixture = fixture_with(rows.clone());
        let source = FixtureAkSource::new(&fixture);

        // Both `get_news` feed shapes read the same `news` rows, keeping the JSON order and
        // value types (string time, explicit null content, int serial).
        let expected_news = rows_of(&rows["news"]);
        for call in [
            AkCall::StockInfoGlobalEm,
            AkCall::StockNewsEm {
                symbol: "510300".to_string(),
            },
        ] {
            let fetched = source.fetch(&call).unwrap();
            assert_eq!(fetched, expected_news, "{call:?}");
            assert_eq!(
                fetched[0].dumps(),
                r#"{"新闻标题":"标题一","新闻内容":"正文一","发布时间":"2026-09-18 09:30:00","新闻链接":"https://example.test/news/1"}"#
            );
            assert_eq!(
                fetched[1].dumps(),
                r#"{"新闻标题":"标题二","新闻内容":null,"发布时间":"2026-09-17T09:30:00","新闻链接":"https://example.test/news/2"}"#
            );
        }

        assert_eq!(
            source
                .fetch(&AkCall::StockIndividualNoticeReport {
                    security: "510300".to_string(),
                    symbol: "全部".to_string(),
                    begin_date: "20260901".to_string(),
                    end_date: "20260921".to_string(),
                })
                .unwrap(),
            rows_of(&rows["disclosures"])
        );
        let reports = source
            .fetch(&AkCall::StockResearchReportEm {
                symbol: "510300".to_string(),
            })
            .unwrap();
        assert_eq!(reports, rows_of(&rows["reports"]));
        // Integer columns stay Python ints, not floats.
        assert_eq!(
            reports[0].dumps(),
            r#"{"序号":1,"报告名称":"研报一","日期":"2026-09-05T00:00:00.000","报告PDF链接":"https://example.test/report/1.pdf"}"#
        );

        // Without `fund_disclosures`, the fund feed falls back to `disclosures`.
        assert_eq!(
            source
                .fetch(&AkCall::FundAnnouncementReportEm {
                    symbol: "510300".to_string(),
                })
                .unwrap(),
            rows_of(&rows["disclosures"])
        );

        // An explicit `fund_disclosures` list wins; `[]` is an explicit empty feed.
        let fund_rows = serde_json::json!([{
            "基金代码": "510300",
            "公告标题": "2026年第二季度报告",
            "公告日期": "2026-06-30T00:00:00.000",
            "报告ID": "RID001"
        }]);
        let with_fund = fixture_with(serde_json::json!({ "fund_disclosures": fund_rows.clone() }));
        assert_eq!(
            FixtureAkSource::new(&with_fund)
                .fetch(&AkCall::FundAnnouncementReportEm {
                    symbol: "510300".to_string(),
                })
                .unwrap(),
            rows_of(&fund_rows)
        );
        let empty_fund = fixture_with(serde_json::json!({ "fund_disclosures": [] }));
        assert!(
            FixtureAkSource::new(&empty_fund)
                .fetch(&AkCall::FundAnnouncementReportEm {
                    symbol: "510300".to_string(),
                })
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn fixture_row_lists_default_empty_and_validate_shape() {
        let bare = fixture_with(serde_json::json!({}));
        assert!(bare.news.is_empty());
        assert!(bare.disclosures.is_empty());
        assert!(bare.fund_disclosures.is_none());
        assert!(bare.reports.is_empty());
        let source = FixtureAkSource::new(&bare);
        assert!(source.fetch(&AkCall::StockInfoGlobalEm).unwrap().is_empty());
        assert!(
            source
                .fetch(&AkCall::StockIndividualNoticeReport {
                    security: "510300".to_string(),
                    symbol: "全部".to_string(),
                    begin_date: String::new(),
                    end_date: String::new(),
                })
                .unwrap()
                .is_empty()
        );
        assert!(
            source
                .fetch(&AkCall::StockResearchReportEm {
                    symbol: "510300".to_string(),
                })
                .unwrap()
                .is_empty()
        );
        assert!(
            source
                .fetch(&AkCall::FundAnnouncementReportEm {
                    symbol: "510300".to_string(),
                })
                .unwrap()
                .is_empty()
        );

        // `null` is treated like absent everywhere (`fund_disclosures: null` falls back).
        let with_nulls = fixture_with(serde_json::json!({
            "news": null,
            "disclosures": [{"公告标题": "公告", "公告日期": null, "网址": null}],
            "fund_disclosures": null,
            "reports": null
        }));
        assert!(with_nulls.news.is_empty());
        assert!(with_nulls.fund_disclosures.is_none());
        assert!(with_nulls.reports.is_empty());
        assert_eq!(
            FixtureAkSource::new(&with_nulls)
                .fetch(&AkCall::FundAnnouncementReportEm {
                    symbol: "510300".to_string(),
                })
                .unwrap()[0]
                .dumps(),
            r#"{"公告标题":"公告","公告日期":null,"网址":null}"#
        );

        // Row lists must be arrays of objects; non-lists and non-object rows are rejected.
        for (field, value) in [
            ("news", serde_json::json!("row")),
            ("news", serde_json::json!([["标题"]])),
            ("disclosures", serde_json::json!([1])),
            ("fund_disclosures", serde_json::json!([null])),
            ("fund_disclosures", serde_json::json!({"公告标题": "x"})),
            ("reports", serde_json::json!({})),
        ] {
            let mut document = serde_json::json!({
                "schema": "qagent/app-plan-fixture@1",
                "now": "2026-09-21T10:00:00+08:00",
                "store": {"clock_base": "2026-09-21T08:00:00.123456+00:00"}
            });
            document[field] = value;
            assert!(
                Fixture::from_value(&document).is_err(),
                "{field} should reject non-row-list input"
            );
        }
    }

    fn stream_fixture(stream: Value) -> Result<Fixture, String> {
        let document = serde_json::json!({
            "schema": "qagent/app-plan-fixture@1",
            "now": "2026-09-21T10:00:00+08:00",
            "store": {"clock_base": "2026-09-21T08:00:00.123456+00:00"},
            "model_responses": [{"stream": stream}],
        });
        Fixture::from_value(&document)
    }

    fn stream_chunks(response: &ScriptedResponse) -> (Option<usize>, &Value, usize) {
        let ScriptedResponse::Stream {
            events,
            message,
            chunks,
        } = response
        else {
            panic!("expected a stream response");
        };
        (chunks.as_ref().map(Vec::len), message, events.len())
    }

    #[test]
    fn stream_chunks_parse_with_or_without_message_and_reject_bad_shapes() {
        let chunk = serde_json::json!({"choices": [{"delta": {"content": "hi"},
            "finish_reason": "stop"}]});

        // Chunks only: `message`/`events` are optional on the chunks path.
        let chunks_only = stream_fixture(serde_json::json!({"chunks": [chunk]})).unwrap();
        let (count, message, events) = stream_chunks(&chunks_only.model_responses[0]);
        assert_eq!(count, Some(1));
        assert!(message.is_null());
        assert_eq!(events, 0);

        // Chunks with pre-baked events/message (existing recorded shape): all parsed, chunks
        // stay the authoritative source.
        let recorded = stream_fixture(serde_json::json!({
            "chunks": [chunk],
            "events": [{"kind": "tokens", "value": {}}],
            "message": {"content": "hi"},
        }))
        .unwrap();
        let (count, message, events) = stream_chunks(&recorded.model_responses[0]);
        assert_eq!(count, Some(1));
        assert_eq!(message["content"], "hi");
        assert_eq!(events, 1);

        // An explicit empty chunk list is still the chunks path (Python FakeStream yields
        // nothing and `streamed_message` reports truncation), not the legacy path.
        let empty_chunks = stream_fixture(serde_json::json!({"chunks": []})).unwrap();
        let (count, message, events) = stream_chunks(&empty_chunks.model_responses[0]);
        assert_eq!(count, Some(0));
        assert!(message.is_null());
        assert_eq!(events, 0);

        // `chunks: null` and absent `chunks` both select the legacy path, where `message` is
        // required and returned as-is.
        let legacy = stream_fixture(serde_json::json!({
            "events": [{"kind": "tokens", "value": {}}],
            "message": {"content": "legacy"},
        }))
        .unwrap();
        let (count, message, events) = stream_chunks(&legacy.model_responses[0]);
        assert_eq!(count, None);
        assert_eq!(message["content"], "legacy");
        assert_eq!(events, 1);
        let null_chunks = stream_fixture(serde_json::json!({
            "chunks": null,
            "message": {"content": "legacy"},
        }))
        .unwrap();
        let (count, message, _) = stream_chunks(&null_chunks.model_responses[0]);
        assert_eq!(count, None);
        assert_eq!(message["content"], "legacy");

        // Legacy stream without a message object keeps the old validation error.
        let missing_message =
            stream_fixture(serde_json::json!({"events": []})).expect_err("message required");
        assert!(missing_message.contains("stream.message 须为助手消息对象"));
        let null_message = stream_fixture(serde_json::json!({"message": null}))
            .expect_err("legacy message required");
        assert!(null_message.contains("stream.message 须为助手消息对象"));

        // With chunks, an explicitly supplied non-object message is still rejected.
        let bad_message = stream_fixture(serde_json::json!({"chunks": [], "message": "x"}))
            .expect_err("message must be an object");
        assert!(bad_message.contains("stream.message 须为助手消息对象"));

        // `chunks` must be an array of objects (null is the only non-array allowed).
        for bad in [
            serde_json::json!({"chunks": "x"}),
            serde_json::json!({"chunks": {}}),
            serde_json::json!({"chunks": [1]}),
            serde_json::json!({"chunks": [{"choices": []}, "x"]}),
        ] {
            let error = stream_fixture(bad).expect_err("chunks must be objects");
            assert!(error.contains("stream.chunks 须为对象列表"), "{error}");
        }
    }
}
