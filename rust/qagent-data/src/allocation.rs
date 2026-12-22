//! Deterministic weekly allocation and observation view (`data.get_etf_allocation` /
//! `data.screen_etfs`), layered over the typed strategy port in `qagent-core`.
//!
//! `MarketData` is the injectable market dependency: `DataClient` implements it with the
//! real providers, while tests and the differential driver supply synthetic history,
//! calendar and quotes. The same-source hfq requirement, 60-session warmup, W-FRI weekly
//! schedule, 4-way fetch pool, `data_blocked` semantics, snapshot JSON and SHA-256 hash
//! follow the original `data.py` exactly.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Mutex;

use qagent_core::{
    rank_momentum, validate_calendar, validate_frame, CalendarInput, DailyFrame, FrameInput,
    MomentumItem, MomentumSeries, PyJson, PyValue, TradingCalendar, LOOKBACK, STRATEGY_ID,
    STRATEGY_VERSION, TOP_K, UNIVERSE_VERSION,
};

use crate::client::{universe_name, DataClient, HistoryFrame, QuotesResult, ETF_UNIVERSE};
use crate::error::DataError;
use crate::time::{format_date, Clock, PyDateTime, MARKET_OFFSET};
use crate::value::{canonical_dumps, py_obj, sha256_hex};

/// Market data dependency for allocation and observation.
pub trait MarketData: Send + Sync {
    fn now_utc(&self) -> PyDateTime;
    fn get_calendar(&self) -> Result<TradingCalendar, DataError>;
    fn get_history(
        &self,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> Result<HistoryFrame, DataError>;
    fn get_quotes(&self, symbols: &[String]) -> Result<QuotesResult, DataError>;
}

impl MarketData for DataClient {
    fn now_utc(&self) -> PyDateTime {
        self.clock().now_utc()
    }

    fn get_calendar(&self) -> Result<TradingCalendar, DataError> {
        DataClient::get_calendar(self)
    }

    fn get_history(
        &self,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> Result<HistoryFrame, DataError> {
        DataClient::get_history(self, symbol, start, end, adjust)
    }

    fn get_quotes(&self, symbols: &[String]) -> Result<QuotesResult, DataError> {
        DataClient::get_quotes(self, symbols)
    }
}

/// Allocation or observation payload (`PyJson` object in the original insertion order)
/// with typed accessors.
#[derive(Debug, Clone, PartialEq)]
pub struct AllocationResult {
    payload: PyJson,
}

impl AllocationResult {
    pub fn from_payload(payload: PyJson) -> Self {
        Self { payload }
    }

    pub fn to_pyjson(&self) -> &PyJson {
        &self.payload
    }

    pub fn to_json(&self) -> String {
        self.payload.dumps()
    }

    pub fn get(&self, key: &str) -> Option<&PyJson> {
        crate::value::get(&self.payload, key)
    }

    pub fn status(&self) -> &str {
        match self.get("status") {
            Some(PyJson::Str(text)) => text,
            _ => "",
        }
    }

    pub fn action(&self) -> &str {
        match self.get("action") {
            Some(PyJson::Str(text)) => text,
            _ => "",
        }
    }

    pub fn snapshot_id(&self) -> Option<&str> {
        match self.get("snapshot_id") {
            Some(PyJson::Str(text)) => Some(text),
            _ => None,
        }
    }

    pub fn snapshot(&self) -> Option<&PyJson> {
        self.get("_snapshot")
    }

    pub fn target_weights(&self) -> Vec<(String, f64)> {
        match self.get("target_weights") {
            Some(PyJson::Object(entries)) => entries
                .iter()
                .filter_map(|(symbol, value)| match value {
                    PyJson::Float(weight) => Some((symbol.clone(), *weight)),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn cash_weight(&self) -> Option<f64> {
        match self.get("cash_weight") {
            Some(PyJson::Float(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn data(&self) -> &[PyJson] {
        match self.get("data") {
            Some(PyJson::Array(rows)) => rows,
            _ => &[],
        }
    }

    pub fn missing(&self) -> Vec<String> {
        match self.get("missing") {
            Some(PyJson::Array(items)) => items
                .iter()
                .filter_map(|item| match item {
                    PyJson::Str(text) => Some(text.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn warnings(&self) -> Vec<String> {
        match self.get("warnings") {
            Some(PyJson::Array(items)) => items
                .iter()
                .filter_map(|item| match item {
                    PyJson::Str(text) => Some(text.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

fn object_set(entries: &mut Vec<(String, PyJson)>, key: &str, value: PyJson) {
    if let Some((_, slot)) = entries.iter_mut().find(|(name, _)| name == key) {
        *slot = value;
    } else {
        entries.push((key.to_string(), value));
    }
}

fn object_push(entries: &mut Vec<(String, PyJson)>, key: &str, value: PyJson) {
    entries.push((key.to_string(), value));
}

/// Fetch one symbol's hfq frame and validate it against the expected sessions.
type FetchedHistory = (DailyFrame, [bool; 5]);

fn fetch_symbol(
    market: &dyn MarketData,
    symbol: &str,
    expected: &[jiff::civil::Date],
) -> Result<FetchedHistory, DataError> {
    let start = format_date(expected[0]);
    let end = format_date(*expected.last().expect("expected non-empty"));
    let history = market.get_history(symbol, &start, &end, "hfq")?;
    if history.attrs.adjust != "hfq" {
        return Err(DataError::value(format!(
            "{symbol}: expected hfq research prices"
        )));
    }
    let frame_input = FrameInput::from(&history.frame);
    let expected_input = CalendarInput::from_dates(expected.iter().copied());
    let validated = validate_frame(&frame_input, &expected_input, symbol)?;
    Ok((validated, history.integer_columns))
}

/// `data.get_etf_allocation(now=None)`.
pub fn get_etf_allocation(market: &dyn MarketData, now: Option<PyDateTime>) -> AllocationResult {
    let mut entries: Vec<(String, PyJson)> = vec![
        ("strategy_id".to_string(), PyJson::Str(STRATEGY_ID.to_string())),
        ("strategy_version".to_string(), PyJson::Int(i128::from(STRATEGY_VERSION))),
        ("universe_version".to_string(), PyJson::Int(i128::from(UNIVERSE_VERSION))),
        ("price_basis".to_string(), PyJson::Str("hfq".to_string())),
        ("status".to_string(), PyJson::Str("data_blocked".to_string())),
        ("signal_date".to_string(), PyJson::Null),
        ("execution_date".to_string(), PyJson::Null),
        ("next_execution_date".to_string(), PyJson::Null),
        ("action".to_string(), PyJson::Str("wait".to_string())),
        ("target_weights".to_string(), PyJson::Object(Vec::new())),
        ("cash_weight".to_string(), PyJson::Null),
        ("data".to_string(), PyJson::Array(Vec::new())),
        ("snapshot_id".to_string(), PyJson::Null),
        (
            "source".to_string(),
            PyJson::Str(
                "AKShare/fund_etf_hist_em + AKShare/tool_trade_date_hist_sina".to_string(),
            ),
        ),
        (
            "fetched_at".to_string(),
            PyJson::Str(market.now_utc().isoformat()),
        ),
        ("missing".to_string(), PyJson::Array(Vec::new())),
        (
            "universe".to_string(),
            PyJson::Object(
                ETF_UNIVERSE
                    .iter()
                    .map(|(code, name)| (code.to_string(), PyJson::Str((*name).to_string())))
                    .collect(),
            ),
        ),
        (
            "warnings".to_string(),
            PyJson::Array(vec![
                PyJson::Str(
                    "Today's bars are excluded even after market close; prices use hfq research units."
                        .to_string(),
                ),
                PyJson::Str(
                    "Targets follow the last weekly signal, not a new intraday ranking.".to_string(),
                ),
            ]),
        ),
    ];
    let outcome = allocation_inner(market, now, &mut entries);
    if let Err(error) = outcome {
        if let Some((_, PyJson::Array(warnings))) =
            entries.iter_mut().find(|(name, _)| name == "warnings")
        {
            warnings.push(PyJson::Str(error.warn_text().to_string()));
        }
    }
    AllocationResult::from_payload(PyJson::Object(entries))
}

fn allocation_inner(
    market: &dyn MarketData,
    now: Option<PyDateTime>,
    entries: &mut Vec<(String, PyJson)>,
) -> Result<(), DataError> {
    let current = now.unwrap_or_else(|| market.now_utc());
    let today = current.to_offset(MARKET_OFFSET).date();
    let raw_calendar = market.get_calendar()?;
    let calendar = validate_calendar(&CalendarInput::from_dates(
        raw_calendar.dates().iter().copied(),
    ))
    .map_err(DataError::from)?;
    let schedule = calendar.weekly_schedule();
    let previous: Vec<(jiff::civil::Date, jiff::civil::Date)> = schedule
        .iter()
        .filter(|(_, execution)| *execution <= today)
        .copied()
        .collect();
    let upcoming: Vec<(jiff::civil::Date, jiff::civil::Date)> = schedule
        .iter()
        .filter(|(_, execution)| *execution > today)
        .copied()
        .collect();
    if previous.is_empty() || upcoming.is_empty() {
        return Err(DataError::value(
            "Trading calendar must cover the previous and next weekly execution dates",
        ));
    }
    let (signal, execution) = *previous.last().expect("non-empty");
    let next_execution = upcoming[0].1;
    let signal_iso = format_date(signal);
    let execution_iso = format_date(execution);
    let next_execution_iso = format_date(next_execution);
    object_set(entries, "signal_date", PyJson::Str(signal_iso.clone()));
    object_set(
        entries,
        "execution_date",
        PyJson::Str(execution_iso.clone()),
    );
    object_set(
        entries,
        "next_execution_date",
        PyJson::Str(next_execution_iso.clone()),
    );
    let position = calendar.get_loc(signal).ok_or_else(|| {
        DataError::other("KeyError", format!("Timestamp('{signal_iso} 00:00:00')"))
    })?;
    let completed: Vec<jiff::civil::Date> = calendar
        .dates()
        .iter()
        .copied()
        .filter(|date| *date < today)
        .collect();
    if position < LOOKBACK as usize || completed.is_empty() {
        return Err(DataError::value(
            "Trading calendar has insufficient 60-session warmup",
        ));
    }
    let last_completed = *completed.last().expect("non-empty");
    let last_completed_pos = calendar.get_loc(last_completed).ok_or_else(|| {
        DataError::other(
            "KeyError",
            format!("Timestamp('{} 00:00:00')", format_date(last_completed)),
        )
    })?;
    let expected: Vec<jiff::civil::Date> = calendar
        .dates()
        .get(position - LOOKBACK as usize..=last_completed_pos)
        .ok_or_else(|| DataError::value("Trading calendar has insufficient 60-session warmup"))?
        .to_vec();
    if expected.is_empty() {
        return Err(DataError::value(
            "Trading calendar has insufficient 60-session warmup",
        ));
    }
    // Fetch all ten universe symbols with at most four worker threads (ThreadPoolExecutor
    // max_workers=4 in the original). Results are consumed in symbol order, so the output
    // is deterministic despite concurrent fetching.
    let results: Mutex<Vec<(String, Result<FetchedHistory, DataError>)>> = Mutex::new(Vec::new());
    let queue: Mutex<VecDeque<&'static str>> =
        Mutex::new(ETF_UNIVERSE.iter().map(|(c, _)| *c).collect());
    let worker_count = 4.min(ETF_UNIVERSE.len());
    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            scope.spawn(|| loop {
                let symbol = queue.lock().expect("queue lock").pop_front();
                let Some(symbol) = symbol else { break };
                let result = fetch_symbol(market, symbol, &expected);
                results
                    .lock()
                    .expect("results lock")
                    .push((symbol.to_string(), result));
            });
        }
    });
    let fetched = results.into_inner().expect("results lock");
    let mut frames: BTreeMap<String, FetchedHistory> = BTreeMap::new();
    let mut failed: BTreeMap<String, DataError> = BTreeMap::new();
    for (symbol, result) in fetched {
        match result {
            Ok(frame) => {
                frames.insert(symbol, frame);
            }
            Err(error) => {
                failed.insert(symbol, error);
            }
        }
    }
    if !failed.is_empty() {
        let missing: Vec<String> = failed.keys().cloned().collect();
        object_set(
            entries,
            "missing",
            PyJson::Array(missing.iter().map(|s| PyJson::Str(s.clone())).collect()),
        );
        if let Some((_, PyJson::Array(warnings))) =
            entries.iter_mut().find(|(name, _)| name == "warnings")
        {
            for (symbol, error) in &failed {
                warnings.push(PyJson::Str(format!("{symbol}: {}", error.warn_text())));
            }
        }
        return Ok(());
    }
    // Momentum: close(signal) / close(calendar[position - LOOKBACK]) - 1, in sorted symbol
    // (DataFrame column) order.
    let base_date = expected[0];
    let mut momentum_items: Vec<MomentumItem> = Vec::with_capacity(frames.len());
    for (symbol, (frame, _)) in &frames {
        let dates = frame.dates();
        let signal_index = dates
            .iter()
            .position(|date| *date == signal)
            .ok_or_else(|| {
                DataError::value(format!(
                    "{symbol}: missing or unexpected trading dates / insufficient warmup"
                ))
            })?;
        let base_index = dates
            .iter()
            .position(|date| *date == base_date)
            .ok_or_else(|| {
                DataError::value(format!(
                    "{symbol}: missing or unexpected trading dates / insufficient warmup"
                ))
            })?;
        let score = frame.close()[signal_index] / frame.close()[base_index] - 1.0;
        momentum_items.push(MomentumItem {
            symbol: symbol.clone(),
            score,
        });
    }
    let ranked = rank_momentum(&MomentumSeries::new(momentum_items), &PyValue::int(TOP_K))
        .map_err(DataError::from)?;
    let mut ranked_rows: Vec<PyJson> = Vec::with_capacity(ranked.ranks.len());
    for row in &ranked.ranks {
        let underlying = universe_name(&row.symbol).unwrap_or("").to_string();
        ranked_rows.push(py_obj(vec![
            ("symbol", PyJson::Str(row.symbol.clone())),
            ("rank", PyJson::Int(row.rank as i128)),
            ("score", PyJson::Float(row.score)),
            ("eligible", PyJson::Bool(row.eligible)),
            ("target_weight", PyJson::Float(row.target_weight)),
            ("underlying", PyJson::Str(underlying)),
            ("signal_date", PyJson::Str(signal_iso.clone())),
            ("return_60d", PyJson::Float(row.score)),
            ("source_type", PyJson::Str("quant_allocation".to_string())),
            ("content_status", PyJson::Str("summary".to_string())),
        ]));
    }
    let weights_object = PyJson::Object(
        ranked
            .weights
            .iter()
            .map(|(symbol, weight)| (symbol.clone(), PyJson::Float(*weight)))
            .collect(),
    );
    let mut sum_weights = 0.0f64;
    for (_, weight) in &ranked.weights {
        sum_weights += *weight;
    }
    let cash_weight = 1.0 - sum_weights;
    // Snapshot: exact field order and canonical hash.
    let next_pos = calendar.get_loc(next_execution).ok_or_else(|| {
        DataError::other(
            "KeyError",
            format!("Timestamp('{next_execution_iso} 00:00:00')"),
        )
    })?;
    let snapshot_dates = expected
        .iter()
        .map(|date| PyJson::Str(format_date(*date)))
        .collect();
    let snapshot_calendar: Vec<PyJson> = calendar
        .dates()
        .get(position - LOOKBACK as usize..=next_pos)
        .ok_or_else(|| DataError::value("Trading calendar has insufficient 60-session warmup"))?
        .iter()
        .map(|date| PyJson::Str(format_date(*date)))
        .collect();
    let mut prices_entries: Vec<(String, PyJson)> = Vec::with_capacity(frames.len());
    for (symbol, (frame, integer_columns)) in &frames {
        // `to_numpy()` common dtype: any float column promotes the whole frame to float64.
        let integer_frame = integer_columns.iter().all(|flag| *flag);
        let rows: Vec<PyJson> = (0..frame.len())
            .map(|row| {
                // Python `to_numpy().tolist()`: int columns emit JSON ints, float columns
                // emit floats. Allocation math above still runs on the f64 DailyFrame.
                let cell = |value: f64, integer: bool| {
                    if integer && value.is_finite() && value.fract() == 0.0 {
                        PyJson::Int(value as i128)
                    } else {
                        PyJson::Float(value)
                    }
                };
                PyJson::Array(vec![
                    cell(frame.open()[row], integer_frame),
                    cell(frame.high()[row], integer_frame),
                    cell(frame.low()[row], integer_frame),
                    cell(frame.close()[row], integer_frame),
                    cell(frame.volume()[row], integer_frame),
                ])
            })
            .collect();
        prices_entries.push((symbol.clone(), PyJson::Array(rows)));
    }
    let snapshot = py_obj(vec![
        ("strategy_id", PyJson::Str(STRATEGY_ID.to_string())),
        (
            "strategy_version",
            PyJson::Int(i128::from(STRATEGY_VERSION)),
        ),
        (
            "universe_version",
            PyJson::Int(i128::from(UNIVERSE_VERSION)),
        ),
        ("price_basis", PyJson::Str("hfq".to_string())),
        ("signal_date", PyJson::Str(signal_iso)),
        ("execution_date", PyJson::Str(execution_iso)),
        (
            "source",
            PyJson::Str("AKShare/fund_etf_hist_em + AKShare/tool_trade_date_hist_sina".to_string()),
        ),
        ("dates", PyJson::Array(snapshot_dates)),
        ("calendar", PyJson::Array(snapshot_calendar)),
        (
            "columns",
            PyJson::Array(
                ["Open", "High", "Low", "Close", "Volume"]
                    .iter()
                    .map(|name| PyJson::Str((*name).to_string()))
                    .collect(),
            ),
        ),
        ("prices", PyJson::Object(prices_entries)),
    ]);
    let canonical = canonical_dumps(&snapshot)?;
    let snapshot_id = sha256_hex(&canonical);
    let action = if today == execution {
        "rebalance"
    } else {
        "wait"
    };
    object_set(entries, "status", PyJson::Str("success".to_string()));
    object_set(entries, "action", PyJson::Str(action.to_string()));
    object_set(entries, "target_weights", weights_object);
    object_set(entries, "cash_weight", PyJson::Float(cash_weight));
    object_set(entries, "data", PyJson::Array(ranked_rows));
    object_set(entries, "snapshot_id", PyJson::Str(snapshot_id));
    // New key `_snapshot` is appended at the end (same as `result.update(...)`).
    object_push(entries, "_snapshot", snapshot);
    Ok(())
}

/// `data.screen_etfs(limit=3)`.
pub fn screen_etfs(market: &dyn MarketData, limit: i64) -> Result<AllocationResult, DataError> {
    if !(1..=5).contains(&limit) {
        return Err(DataError::value("limit must be 1..5"));
    }
    let base = get_etf_allocation(market, None);
    let evaluated = base.data().len();
    let base_status = base.status().to_string();
    let base_data: Vec<PyJson> = base.data().to_vec();
    let PyJson::Object(mut entries) = base.payload else {
        unreachable!("allocation payload is an object");
    };
    entries.push((
        "method".to_string(),
        PyJson::Str(
            "fixed 10-ETF universe; 60-session positive momentum; top 2 at 49.5% each; weekly"
                .to_string(),
        ),
    ));
    entries.push(("evaluated".to_string(), PyJson::Int(evaluated as i128)));
    if base_status != "success" {
        return Ok(AllocationResult::from_payload(PyJson::Object(entries)));
    }
    let selected: Vec<PyJson> = base_data
        .iter()
        .filter(|row| matches!(crate::value::get(row, "eligible"), Some(PyJson::Bool(true))))
        .take(limit as usize)
        .cloned()
        .collect();
    object_set(&mut entries, "data", PyJson::Array(selected.clone()));
    if let Some((_, PyJson::Array(warnings))) =
        entries.iter_mut().find(|(name, _)| name == "warnings")
    {
        warnings.push(PyJson::Str(
            "Realtime prices are display-only and do not change the scheduled target weights."
                .to_string(),
        ));
    }
    if selected.is_empty() {
        object_set(
            &mut entries,
            "status",
            PyJson::Str("no_selection".to_string()),
        );
        return Ok(AllocationResult::from_payload(PyJson::Object(entries)));
    }
    let symbols: Vec<String> = selected
        .iter()
        .filter_map(|row| match crate::value::get(row, "symbol") {
            Some(PyJson::Str(text)) => Some(text.clone()),
            _ => None,
        })
        .collect();
    let quotes = match market.get_quotes(&symbols) {
        Ok(quotes) => quotes,
        Err(error) if error.is_value_or_timeout() => {
            object_set(
                &mut entries,
                "status",
                PyJson::Str("partial_success".to_string()),
            );
            object_set(
                &mut entries,
                "missing",
                PyJson::Array(symbols.iter().map(|s| PyJson::Str(s.clone())).collect()),
            );
            if let Some((_, PyJson::Array(warnings))) =
                entries.iter_mut().find(|(name, _)| name == "warnings")
            {
                warnings.push(PyJson::Str(error.warn_text().to_string()));
            }
            return Ok(AllocationResult::from_payload(PyJson::Object(entries)));
        }
        Err(error) => return Err(error),
    };
    let quote_by_symbol: HashMap<&str, &crate::client::QuoteItem> = quotes
        .data
        .iter()
        .map(|item| (item.symbol.as_str(), item))
        .collect();
    let mut updated_rows: Vec<PyJson> = Vec::with_capacity(selected.len());
    for row in &selected {
        let symbol = match crate::value::get(row, "symbol") {
            Some(PyJson::Str(text)) => text.clone(),
            _ => String::new(),
        };
        let quote = quote_by_symbol.get(symbol.as_str());
        let PyJson::Object(mut fields) = row.clone() else {
            unreachable!("ranked row is an object");
        };
        object_push(
            &mut fields,
            "name",
            quote
                .map(|q| PyJson::Str(q.name.clone()))
                .unwrap_or(PyJson::Null),
        );
        object_push(
            &mut fields,
            "latest_price",
            quote
                .map(|q| q.latest_price.map(PyJson::Float).unwrap_or(PyJson::Null))
                .unwrap_or(PyJson::Null),
        );
        object_push(
            &mut fields,
            "change_pct",
            quote
                .map(|q| q.change_pct.map(PyJson::Float).unwrap_or(PyJson::Null))
                .unwrap_or(PyJson::Null),
        );
        object_push(
            &mut fields,
            "quote_time",
            quote
                .map(|q| {
                    q.quote_time
                        .clone()
                        .map(PyJson::Str)
                        .unwrap_or(PyJson::Null)
                })
                .unwrap_or(PyJson::Null),
        );
        updated_rows.push(PyJson::Object(fields));
    }
    object_set(&mut entries, "data", PyJson::Array(updated_rows));
    object_set(
        &mut entries,
        "missing",
        PyJson::Array({
            let mut missing = quotes.missing.clone();
            missing.sort();
            missing.into_iter().map(PyJson::Str).collect()
        }),
    );
    if let Some((_, PyJson::Array(warnings))) =
        entries.iter_mut().find(|(name, _)| name == "warnings")
    {
        for warning in &quotes.warnings {
            warnings.push(PyJson::Str(warning.clone()));
        }
    }
    if !quotes.missing.is_empty() {
        object_set(
            &mut entries,
            "status",
            PyJson::Str("partial_success".to_string()),
        );
    }
    // Python: `quotes.get("source", "Tencent Finance/qt.gtimg.cn")` keeps an explicitly
    // present empty string; `get_quotes` always sets a non-empty source, while a custom
    // MarketData may supply "" (kept as "").
    let quote_source = quotes.source.clone();
    entries.push(("quote_source".to_string(), PyJson::Str(quote_source)));
    Ok(AllocationResult::from_payload(PyJson::Object(entries)))
}

impl DataClient {
    /// `data.get_etf_allocation(now=None)` through the real providers.
    pub fn get_etf_allocation(&self, now: Option<PyDateTime>) -> AllocationResult {
        get_etf_allocation(self, now)
    }

    /// `data.screen_etfs(limit=3)` through the real providers.
    pub fn screen_etfs(&self, limit: i64) -> Result<AllocationResult, DataError> {
        screen_etfs(self, limit)
    }
}

/// Re-exported clock trait so synthetic market fixtures can hold a `FixedClock`.
pub fn market_clock(market: &dyn MarketData) -> PyDateTime {
    market.now_utc()
}

#[allow(dead_code)]
fn _clock_is_object_safe(clock: &dyn Clock) -> PyDateTime {
    clock.now_utc()
}
