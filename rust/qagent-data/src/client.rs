//! Direct port of `src/qagent/data.py`: bounded public data adapters.
//!
//! Every capability is a method on [`DataClient`], which receives its provider
//! ([`AkSource`]), HTTP transport ([`HttpTransport`]) and clock ([`Clock`]) by injection.
//! Tests and the differential driver use `ScriptedAkSource` / `ScriptedTransport` /
//! `FixedClock`; production builds use `HttpAkSource`, `ReqwestTransport` and
//! `SystemClock`, so no test touches the network.
//!
//! Exact behaviors kept from the original: `_call` deadline and error mapping, `_time` /
//! `_item` / `_envelope` field order and warning text, news freshness filtering,
//! directory-vs-fulltext status, hfq-only history without fallback, gap-preserving history
//! (missing sessions are rejected by the calendar-aware caller), quotes GBK parsing with
//! `partial_success`/`missing` and `data_date`, and Python-compatible JSON output.

use std::collections::HashSet;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use jiff::civil::Date;
use qagent_core::pyjson::format_python_float;
use qagent_core::{DailyFrame, TradingCalendar};

use crate::ak::{AkCall, AkSource, Endpoints, QUOTE_TIMEOUT_SECS};
use crate::error::{DataError, ProviderError};
use crate::time::{
    format_date, parse_py_date, parse_python_time, Clock, PyDateTime, MARKET_OFFSET,
};
use crate::transport::{http_get, HttpRequest, HttpTransport};
use crate::value::{
    dedupe_preserve_order, is_truthy, pandas_numeric_raise, pandas_timestamp, pick, py_obj,
    python_str, sorted_unique, Row,
};

/// `ETF_UNIVERSE` in original insertion order.
pub const ETF_UNIVERSE: [(&str, &str); 10] = [
    ("510300", "沪深300"),
    ("510500", "中证500"),
    ("159915", "创业板"),
    ("588000", "科创50"),
    ("512480", "半导体"),
    ("512880", "证券"),
    ("513100", "纳斯达克100"),
    ("513500", "标普500"),
    ("518880", "黄金"),
    ("511260", "十年期国债"),
];

/// Tencent quote source label (`format_quotes_for_llm` / `screen_etfs`).
pub const QUOTE_SOURCE: &str = "Tencent Finance/qt.gtimg.cn";
/// AKShare default history source label.
pub const SOURCE_HISTORY: &str = "AKShare/fund_etf_hist_em";
/// AKShare calendar source label.
pub const SOURCE_CALENDAR: &str = "AKShare/tool_trade_date_hist_sina";
/// Quote byte cap (safety bound; the original has no explicit cap).
const QUOTE_MAX_BYTES: usize = 32 * 1024 * 1024;

/// Look up the universe name for a symbol.
pub fn universe_name(symbol: &str) -> Option<&'static str> {
    ETF_UNIVERSE
        .iter()
        .find(|(code, _)| *code == symbol)
        .map(|(_, name)| *name)
}

/// One realtime quote item (`_parse_tencent_quotes` output entry).
#[derive(Debug, Clone, PartialEq)]
pub struct QuoteItem {
    pub symbol: String,
    pub name: String,
    pub latest_price: Option<f64>,
    pub change_pct: Option<f64>,
    pub volume: Option<i128>,
    pub provider_discount_rate: Option<f64>,
    pub market_date: Option<String>,
    pub quote_time: Option<String>,
    pub data_quality: Vec<String>,
    pub source_type: String,
    pub content_status: String,
}

impl QuoteItem {
    /// Original field order: `symbol, name, latest_price, change_pct, volume,
    /// provider_discount_rate, market_date, quote_time, data_quality, source_type,
    /// content_status`.
    pub fn to_pyjson(&self) -> crate::value::PyJson {
        use crate::value::PyJson;
        py_obj(vec![
            ("symbol", PyJson::Str(self.symbol.clone())),
            ("name", PyJson::Str(self.name.clone())),
            (
                "latest_price",
                self.latest_price.map(PyJson::Float).unwrap_or(PyJson::Null),
            ),
            (
                "change_pct",
                self.change_pct.map(PyJson::Float).unwrap_or(PyJson::Null),
            ),
            (
                "volume",
                self.volume.map(PyJson::Int).unwrap_or(PyJson::Null),
            ),
            (
                "provider_discount_rate",
                self.provider_discount_rate
                    .map(PyJson::Float)
                    .unwrap_or(PyJson::Null),
            ),
            (
                "market_date",
                self.market_date
                    .clone()
                    .map(PyJson::Str)
                    .unwrap_or(PyJson::Null),
            ),
            (
                "quote_time",
                self.quote_time
                    .clone()
                    .map(PyJson::Str)
                    .unwrap_or(PyJson::Null),
            ),
            (
                "data_quality",
                PyJson::Array(
                    self.data_quality
                        .iter()
                        .map(|text| PyJson::Str(text.clone()))
                        .collect(),
                ),
            ),
            ("source_type", PyJson::Str(self.source_type.clone())),
            ("content_status", PyJson::Str(self.content_status.clone())),
        ])
    }
}

/// `format_quotes_for_llm` payload.
#[derive(Debug, Clone, PartialEq)]
pub struct QuotesResult {
    pub status: String,
    pub data_date: Option<String>,
    pub data: Vec<QuoteItem>,
    pub requested_symbols: Vec<String>,
    pub returned_symbols: Vec<String>,
    pub missing: Vec<String>,
    pub source: String,
    pub fetched_at: String,
    pub warnings: Vec<String>,
}

impl QuotesResult {
    /// Original field order: `status, data_date, data, items, requested_symbols,
    /// returned_symbols, missing, source, fetched_at, warnings`.
    pub fn to_pyjson(&self) -> crate::value::PyJson {
        use crate::value::PyJson;
        let data = PyJson::Array(self.data.iter().map(QuoteItem::to_pyjson).collect());
        py_obj(vec![
            ("status", PyJson::Str(self.status.clone())),
            (
                "data_date",
                self.data_date
                    .clone()
                    .map(PyJson::Str)
                    .unwrap_or(PyJson::Null),
            ),
            ("data", data.clone()),
            ("items", data),
            (
                "requested_symbols",
                PyJson::Array(
                    self.requested_symbols
                        .iter()
                        .map(|s| PyJson::Str(s.clone()))
                        .collect(),
                ),
            ),
            (
                "returned_symbols",
                PyJson::Array(
                    self.returned_symbols
                        .iter()
                        .map(|s| PyJson::Str(s.clone()))
                        .collect(),
                ),
            ),
            (
                "missing",
                PyJson::Array(
                    self.missing
                        .iter()
                        .map(|s| PyJson::Str(s.clone()))
                        .collect(),
                ),
            ),
            ("source", PyJson::Str(self.source.clone())),
            ("fetched_at", PyJson::Str(self.fetched_at.clone())),
            (
                "warnings",
                PyJson::Array(
                    self.warnings
                        .iter()
                        .map(|w| PyJson::Str(w.clone()))
                        .collect(),
                ),
            ),
        ])
    }

    pub fn to_json(&self) -> String {
        self.to_pyjson().dumps()
    }
}

/// One directory/news item (`_item`).
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogItem {
    pub title: String,
    pub source_type: String,
    /// Raw URL value (normally a string; `null` when the provider has none).
    pub url: crate::value::PyJson,
    pub published_at: Option<String>,
    pub content: String,
    pub content_status: String,
    pub raw: Row,
}

impl CatalogItem {
    /// Original field order: `title, source_type, url, published_at, content,
    /// content_status, raw`.
    pub fn to_pyjson(&self) -> crate::value::PyJson {
        use crate::value::PyJson;
        py_obj(vec![
            ("title", PyJson::Str(self.title.clone())),
            ("source_type", PyJson::Str(self.source_type.clone())),
            ("url", self.url.clone()),
            (
                "published_at",
                self.published_at
                    .clone()
                    .map(PyJson::Str)
                    .unwrap_or(PyJson::Null),
            ),
            ("content", PyJson::Str(self.content.clone())),
            ("content_status", PyJson::Str(self.content_status.clone())),
            ("raw", self.raw.clone()),
        ])
    }
}

/// `_envelope` result for news / disclosures / research reports.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogResult {
    pub items: Vec<CatalogItem>,
    pub source: String,
    pub fetched_at: String,
    pub warnings: Vec<String>,
}

impl CatalogResult {
    /// Original field order: `items, source, fetched_at, warnings`.
    pub fn to_pyjson(&self) -> crate::value::PyJson {
        use crate::value::PyJson;
        py_obj(vec![
            (
                "items",
                PyJson::Array(self.items.iter().map(CatalogItem::to_pyjson).collect()),
            ),
            ("source", PyJson::Str(self.source.clone())),
            ("fetched_at", PyJson::Str(self.fetched_at.clone())),
            (
                "warnings",
                PyJson::Array(
                    self.warnings
                        .iter()
                        .map(|w| PyJson::Str(w.clone()))
                        .collect(),
                ),
            ),
        ])
    }

    pub fn to_json(&self) -> String {
        self.to_pyjson().dumps()
    }
}

/// DataFrame `attrs` carried alongside a typed [`DailyFrame`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryAttrs {
    pub source: String,
    pub fetched_at: String,
    pub adjust: String,
    pub symbol: String,
    pub limitation: Option<String>,
}

impl HistoryAttrs {
    fn to_pyjson(&self) -> crate::value::PyJson {
        use crate::value::PyJson;
        let mut entries = vec![
            ("source", PyJson::Str(self.source.clone())),
            ("fetched_at", PyJson::Str(self.fetched_at.clone())),
            ("adjust", PyJson::Str(self.adjust.clone())),
            ("symbol", PyJson::Str(self.symbol.clone())),
        ];
        if let Some(limitation) = &self.limitation {
            entries.push(("limitation", PyJson::Str(limitation.clone())));
        }
        py_obj(entries)
    }
}

/// Validated daily OHLCV frame plus the original DataFrame `attrs`
/// (`source`, `fetched_at`, `adjust`, `symbol`, optional `limitation`).
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryFrame {
    pub frame: DailyFrame,
    pub attrs: HistoryAttrs,
}

impl HistoryFrame {
    pub fn dates(&self) -> Vec<Date> {
        self.frame.dates()
    }

    pub fn close(&self) -> &[f64] {
        self.frame.close()
    }

    pub fn len(&self) -> usize {
        self.frame.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frame.is_empty()
    }

    /// Differential/harness representation of the original DataFrame:
    /// `{"index": [...], "columns": [...], "values": [[O,H,L,C,V],...], "attrs": {...}}`.
    pub fn to_pyjson(&self) -> crate::value::PyJson {
        use crate::value::PyJson;
        let frame = self.frame.to_pyjson();
        let PyJson::Object(mut entries) = frame else {
            unreachable!("DailyFrame::to_pyjson returns an object");
        };
        entries.push(("attrs".to_string(), self.attrs.to_pyjson()));
        PyJson::Object(entries)
    }

    pub fn to_json(&self) -> String {
        self.to_pyjson().dumps()
    }

    /// Row-major `[[Open, High, Low, Close, Volume], ...]` for snapshots.
    pub fn rows(&self) -> Vec<Vec<f64>> {
        let frame = &self.frame;
        (0..frame.len())
            .map(|row| {
                vec![
                    frame.open()[row],
                    frame.high()[row],
                    frame.low()[row],
                    frame.close()[row],
                    frame.volume()[row],
                ]
            })
            .collect()
    }
}

pub(crate) fn check_symbol(symbol: &str) -> Result<(), DataError> {
    let bytes = symbol.as_bytes();
    if bytes.len() == 6 && bytes.iter().all(u8::is_ascii_digit) {
        Ok(())
    } else {
        Err(DataError::value("symbol must be a six digit code"))
    }
}

fn validate_limit(limit: i64, max: i64, message: &str) -> Result<usize, DataError> {
    if (1..=max).contains(&limit) {
        Ok(limit as usize)
    } else {
        Err(DataError::value(message))
    }
}

fn timeout_text(timeout: Duration) -> String {
    let secs = timeout.as_secs_f64();
    if secs.fract() == 0.0 && secs < 1e15 {
        format!("{}", secs as u64)
    } else {
        format_python_float(secs)
    }
}

/// `_time(value)` for an arbitrary row value.
pub fn python_time(value: Option<&crate::value::PyJson>) -> Option<PyDateTime> {
    let value = value?;
    if !is_truthy(value) {
        return None;
    }
    parse_python_time(&python_str(value))
}

/// `data.format_quotes_for_llm`: compact quote envelope.
#[allow(clippy::too_many_arguments)]
pub fn format_quotes_for_llm(
    items: Vec<QuoteItem>,
    requested: Vec<String>,
    missing: Vec<String>,
    source: &str,
    fetched_at: &str,
    warnings: Vec<String>,
) -> QuotesResult {
    let dates: Vec<String> = sorted_unique(
        items
            .iter()
            .filter_map(|item| item.market_date.clone())
            // Python: `sorted({item["market_date"] for item in items if item.get("market_date")})`
            // treats an empty string as falsy.
            .filter(|date| !date.is_empty())
            .collect(),
    );
    let data_date = dates.last().cloned();
    let status = if missing.is_empty() {
        "success"
    } else {
        "partial_success"
    };
    // Python: `sorted(item["symbol"] for item in items)` (not de-duplicated).
    let mut returned_symbols: Vec<String> = items.iter().map(|item| item.symbol.clone()).collect();
    returned_symbols.sort();
    QuotesResult {
        status: status.to_string(),
        data_date,
        data: items,
        // `sorted(requested)` / `sorted(missing)` keep duplicates passed by direct callers;
        // `get_quotes` itself always supplies unique requested codes.
        requested_symbols: {
            let mut values = requested;
            values.sort();
            values
        },
        returned_symbols,
        missing: {
            let mut values = missing;
            values.sort();
            values
        },
        source: source.to_string(),
        fetched_at: fetched_at.to_string(),
        warnings,
    }
}

/// `_parse_tencent_quotes(raw)`: strict GBK decode, line regex, `~` fields.
pub fn parse_tencent_quotes(raw: &[u8]) -> Result<Vec<QuoteItem>, DataError> {
    // Strict CPython `gbk` (CP936) semantics: `encoding_rs::GBK` is WHATWG GBK, which
    // accepts 0x80 and 2,149 byte pairs that CPython's codec rejects; `decode_gbk_strict`
    // re-imposes the CP936 rejection table.
    let Some(decoded) = crate::gbk_reject::decode_gbk_strict(raw) else {
        return Err(DataError::other(
            "UnicodeDecodeError",
            "'gbk' codec can't decode bytes in position: invalid byte sequence",
        ));
    };
    static LINE_PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    let pattern = LINE_PATTERN.get_or_init(|| {
        // Python's `\d` is Unicode-aware (`\d{6}` matches full-width digits too).
        regex::Regex::new(r#"^v_(?:sh|sz)(\d{6})="(.*)";$"#).expect("valid quote regex")
    });
    let mut items = Vec::new();
    for line in python_splitlines(&decoded) {
        let trimmed = line.trim();
        let Some(captures) = pattern.captures(trimmed) else {
            continue;
        };
        let code = captures.get(1).map(|m| m.as_str()).unwrap_or("");
        let content = captures.get(2).map(|m| m.as_str()).unwrap_or("");
        let fields: Vec<&str> = content.split('~').collect();
        if fields.len() <= 38 || fields[2] != code {
            continue;
        }
        // Python `strptime("%Y%m%d%H%M%S")` accepts non-zero-padded fields (13-char
        // timestamps like `2026091815000` or `2026918150000` still parse).
        let stamp = PyDateTime::parse_compact_timestamp(fields[30]);
        let volume = crate::value::number_value(&crate::value::PyJson::Str(fields[6].to_string()))
            .map(|number| number as i128);
        let latest_price =
            crate::value::number_value(&crate::value::PyJson::Str(fields[3].to_string()));
        let change_pct =
            crate::value::number_value(&crate::value::PyJson::Str(fields[32].to_string()));
        items.push(QuoteItem {
            symbol: code.to_string(),
            name: fields[1].to_string(),
            latest_price,
            change_pct,
            volume,
            provider_discount_rate: None,
            market_date: stamp.map(|stamp| stamp.date_iso()),
            quote_time: stamp.map(|stamp| stamp.isoformat()),
            data_quality: vec![
                "Tencent web quote fields are undocumented; missing fields are not inferred."
                    .to_string(),
            ],
            source_type: "market_quote".to_string(),
            content_status: "summary".to_string(),
        });
    }
    Ok(items)
}

/// Python `str.splitlines()` for the line separators we can encounter in provider text.
fn python_splitlines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        let ch = &text[index..];
        let (separator_len, boundary_ok) = match bytes[index] {
            b'\n' => (1, true),
            b'\r' => {
                if bytes.get(index + 1) == Some(&b'\n') {
                    (2, true)
                } else {
                    (1, true)
                }
            }
            0x0b | 0x0c | 0x1c..=0x1e => (1, true),
            0xc2 if bytes.get(index + 1) == Some(&0x85) => (2, true), // U+0085
            0xe2 if bytes.get(index + 1) == Some(&0x80)
                && matches!(bytes.get(index + 2), Some(0xa8) | Some(0xa9)) =>
            {
                (3, true)
            }
            _ => (
                0,
                !matches!(
                    text[index..].chars().next(),
                    Some('\u{2028}') | Some('\u{2029}')
                ),
            ),
        };
        if separator_len > 0 && boundary_ok {
            lines.push(&text[start..index]);
            index += separator_len;
            start = index;
        } else {
            index += ch.chars().next().map(char::len_utf8).unwrap_or(1);
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// Data client with injected provider, transport and clock.
pub struct DataClient {
    ak: Arc<dyn AkSource>,
    pub(crate) transport: Arc<dyn HttpTransport>,
    pub(crate) clock: Arc<dyn Clock>,
    pub endpoints: Endpoints,
    pub call_timeout: Duration,
    pub(crate) quote_timeout: Duration,
}

impl DataClient {
    /// Build a client from injected dependencies (production: `HttpAkSource`,
    /// `ReqwestTransport`, `SystemClock`).
    pub fn new(
        ak: Arc<dyn AkSource>,
        transport: Arc<dyn HttpTransport>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            ak,
            transport,
            clock,
            endpoints: Endpoints::default(),
            call_timeout: Duration::from_secs(crate::ak::CALL_TIMEOUT_SECS),
            quote_timeout: Duration::from_secs(QUOTE_TIMEOUT_SECS),
        }
    }

    pub fn with_timeouts(mut self, call_timeout: Duration, quote_timeout: Duration) -> Self {
        self.call_timeout = call_timeout;
        self.quote_timeout = quote_timeout;
        self
    }

    pub fn with_endpoints(mut self, endpoints: Endpoints) -> Self {
        self.endpoints = endpoints;
        self
    }

    /// Clock accessor (used by the allocation module).
    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }

    /// `_call(name, **kwargs)`: run one provider call under a real deadline. A provider
    /// error becomes `ValueError("AKShare {api} failed ({detail}); no data available")`;
    /// an overrun becomes `TimeoutError("AKShare {api} exceeded {CALL_TIMEOUT}s")`.
    fn call_ak(&self, call: &AkCall) -> Result<Vec<Row>, DataError> {
        let api = call.api_name();
        let ak = Arc::clone(&self.ak);
        let owned = call.clone();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(ak.fetch(&owned));
        });
        match receiver.recv_timeout(self.call_timeout) {
            Ok(Ok(rows)) => Ok(rows),
            Ok(Err(ProviderError { detail })) => Err(DataError::value(format!(
                "AKShare {api} failed ({detail}); no data available"
            ))),
            Err(RecvTimeoutError::Timeout) => Err(DataError::timeout(format!(
                "AKShare {api} exceeded {}s",
                timeout_text(self.call_timeout)
            ))),
            Err(RecvTimeoutError::Disconnected) => Err(DataError::value(format!(
                "AKShare {api} failed (ProviderError); no data available"
            ))),
        }
    }

    fn now(&self) -> PyDateTime {
        self.clock.now_utc()
    }

    /// `_envelope(items, api, warnings)`.
    fn envelope(&self, items: Vec<CatalogItem>, api: &str, warnings: Vec<String>) -> CatalogResult {
        let mut warnings = warnings;
        if items.is_empty() {
            warnings.push(
                "No matching records returned; this does not establish that no event exists."
                    .to_string(),
            );
        }
        if items.iter().any(|item| item.published_at.is_none()) {
            warnings.push(
                "Some publication times are unknown; fetched_at is not publication time."
                    .to_string(),
            );
        }
        CatalogResult {
            items,
            source: format!("AKShare/{api}"),
            fetched_at: self.now().isoformat(),
            warnings,
        }
    }

    /// `_item(row, title, time, url, source_type, status, content)`.
    #[allow(clippy::too_many_arguments)]
    fn build_item(
        row: &Row,
        title_keys: &[&str],
        time_keys: &[&str],
        url_keys: &[&str],
        source_type: &str,
        status: &str,
        content: Option<&crate::value::PyJson>,
    ) -> CatalogItem {
        let stamp = python_time(pick(row, time_keys));
        let title_pick = pick(row, title_keys);
        let title = match title_pick {
            Some(value) if is_truthy(value) => python_str(value),
            _ => "Untitled".to_string(),
        };
        let content_text = match content {
            Some(value) => python_str(value),
            None => match title_pick {
                Some(value) if is_truthy(value) => python_str(value),
                _ => String::new(),
            },
        };
        let url = pick(row, url_keys)
            .cloned()
            .unwrap_or(crate::value::PyJson::Null);
        CatalogItem {
            title,
            source_type: source_type.to_string(),
            url,
            published_at: stamp.map(|stamp| stamp.isoformat()),
            content: content_text,
            content_status: status.to_string(),
            raw: row.clone(),
        }
    }

    /// `get_news(keyword="", days=7, limit=20)`.
    pub fn get_news(
        &self,
        keyword: &str,
        days: i64,
        limit: i64,
    ) -> Result<CatalogResult, DataError> {
        let limit = validate_limit(limit, 50, "limit must be 1..50")?;
        if !(1..=365).contains(&days) || keyword.chars().count() > 100 {
            return Err(DataError::value("Invalid news query"));
        }
        let api = if keyword.is_empty() {
            "stock_info_global_em"
        } else {
            "stock_news_em"
        };
        let call = if keyword.is_empty() {
            AkCall::StockInfoGlobalEm
        } else {
            AkCall::StockNewsEm {
                symbol: keyword.to_string(),
            }
        };
        let rows = self.call_ak(&call)?;
        let now = self.now();
        let mut items: Vec<CatalogItem> = Vec::new();
        let mut warnings: Vec<String> = vec![
            "Provider returns a limited recent feed, not exhaustive date-range coverage."
                .to_string(),
        ];
        for row in &rows {
            let content = pick(row, &["新闻内容", "摘要"]).cloned();
            let item = Self::build_item(
                row,
                &["新闻标题", "标题"],
                &["发布时间"],
                &["新闻链接", "链接"],
                "news",
                "summary",
                content.as_ref(),
            );
            let stamp = item.published_at.as_deref().and_then(parse_python_time);
            let Some(stamp) = stamp else {
                warnings.push(
                    "Excluded news with unknown publication time; freshness cannot be verified."
                        .to_string(),
                );
                continue;
            };
            if stamp.instant_micros() > now.instant_micros() {
                warnings.push(
                    "Excluded future-dated news; provider timestamp requires verification."
                        .to_string(),
                );
                continue;
            }
            let threshold = now.instant_micros() - i128::from(days) * 86_400 * 1_000_000;
            if stamp.instant_micros() >= threshold {
                items.push(item);
            }
        }
        items.sort_by(|left, right| right.published_at.cmp(&left.published_at));
        items.truncate(limit);
        let warnings = dedupe_preserve_order(warnings);
        Ok(self.envelope(items, api, warnings))
    }

    /// Convenience with Python defaults (`keyword="", days=7, limit=20`).
    pub fn get_news_default(&self) -> Result<CatalogResult, DataError> {
        self.get_news("", 7, 20)
    }

    /// `_fetch_tencent_quotes(symbols)` + `get_quotes(symbols)`.
    pub fn get_quotes(&self, symbols: &[String]) -> Result<QuotesResult, DataError> {
        let unique: HashSet<&String> = symbols.iter().collect();
        if symbols.is_empty() || symbols.len() > 20 || unique.len() != symbols.len() {
            return Err(DataError::value("Specify 1..20 unique ETF symbols"));
        }
        for symbol in symbols {
            check_symbol(symbol)?;
        }
        let mut codes: Vec<String> = symbols.to_vec();
        codes.sort();
        let query = codes
            .iter()
            .map(|symbol| {
                if symbol.starts_with('5') {
                    format!("sh{symbol}")
                } else {
                    format!("sz{symbol}")
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        let url = format!("{}{}", self.endpoints.quote, query);
        let request = HttpRequest {
            url,
            headers: crate::transport::ReqwestTransport::tencent_headers(),
            timeout: self.quote_timeout,
            max_bytes: Some(QUOTE_MAX_BYTES),
        };
        let items = match http_get(self.transport.as_ref(), &request) {
            Ok(bytes) => match parse_tencent_quotes(&bytes) {
                Ok(items) => items,
                Err(error) => {
                    return Err(DataError::value(format!(
                        "Tencent realtime quotes failed ({})",
                        error.class_name()
                    )))
                }
            },
            Err(error) => {
                return Err(DataError::value(format!(
                    "Tencent realtime quotes failed ({})",
                    error.kind
                )))
            }
        };
        let found: HashSet<&str> = items.iter().map(|item| item.symbol.as_str()).collect();
        let missing: Vec<String> = codes
            .iter()
            .filter(|symbol| !found.contains(symbol.as_str()))
            .cloned()
            .collect();
        let mut warnings: Vec<String> = vec![
            "Realtime public snapshot, not exchange Level-2 data; provider availability is not guaranteed.".to_string(),
            "Provider timestamps are preserved; no missing field or premium/discount value is inferred.".to_string(),
        ];
        let market_dates = sorted_unique(
            items
                .iter()
                .filter_map(|item| item.market_date.clone())
                .collect(),
        );
        let today = self.now().to_offset(MARKET_OFFSET).date_iso();
        if let Some(latest) = market_dates.last() {
            if latest.as_str() < today.as_str() {
                warnings.push(format!(
                    "Latest available quote date is {latest}; today's quote is unavailable."
                ));
            }
        }
        if !missing.is_empty() {
            warnings.push(
                "Missing symbols returned as a batch; do not retry the same request unchanged."
                    .to_string(),
            );
        }
        let fetched_at = self.now().isoformat();
        Ok(format_quotes_for_llm(
            items,
            codes,
            missing,
            QUOTE_SOURCE,
            &fetched_at,
            warnings,
        ))
    }

    /// `get_disclosures(symbol, kind="company", start="", end="", limit=20)`.
    pub fn get_disclosures(
        &self,
        symbol: &str,
        kind: &str,
        start: &str,
        end: &str,
        limit: i64,
    ) -> Result<CatalogResult, DataError> {
        check_symbol(symbol)?;
        let limit = validate_limit(limit, 50, "limit must be 1..50")?;
        let start = if start.is_empty() {
            String::new()
        } else {
            format_date(parse_py_date(start)?)
        };
        let end = if end.is_empty() {
            String::new()
        } else {
            format_date(parse_py_date(end)?)
        };
        if !start.is_empty() && !end.is_empty() && start.as_str() > end.as_str() {
            return Err(DataError::value("start must not exceed end"));
        }
        let (api, call) = if kind == "company" {
            (
                "stock_individual_notice_report",
                AkCall::StockIndividualNoticeReport {
                    security: symbol.to_string(),
                    symbol: "全部".to_string(),
                    begin_date: start.replace('-', ""),
                    end_date: end.replace('-', ""),
                },
            )
        } else if kind == "fund" {
            (
                "fund_announcement_report_em",
                AkCall::FundAnnouncementReportEm {
                    symbol: symbol.to_string(),
                },
            )
        } else {
            return Err(DataError::value("kind must be company or fund"));
        };
        let rows = self.call_ak(&call)?;
        let mut items: Vec<CatalogItem> = rows
            .iter()
            .map(|row| {
                Self::build_item(
                    row,
                    &["公告标题"],
                    &["公告日期"],
                    &["网址", "链接"],
                    "disclosure_directory",
                    "directory",
                    None,
                )
            })
            .collect();
        items.retain(|item| {
            let in_start = start.is_empty()
                || item.published_at.as_deref().is_some_and(|stamp| {
                    stamp.get(..10).is_some_and(|date| date >= start.as_str())
                });
            let in_end = end.is_empty()
                || item
                    .published_at
                    .as_deref()
                    .is_some_and(|stamp| stamp.get(..10).is_some_and(|date| date <= end.as_str()));
            in_start && in_end
        });
        items.sort_by(|left, right| {
            right
                .published_at
                .as_deref()
                .unwrap_or("")
                .cmp(left.published_at.as_deref().unwrap_or(""))
        });
        items.truncate(limit);
        Ok(self.envelope(
            items,
            api,
            vec![
                "Directory only, not document text; Eastmoney is an intermediary, not the issuer."
                    .to_string(),
            ],
        ))
    }

    /// `get_research_reports(symbol, limit=20)`.
    pub fn get_research_reports(
        &self,
        symbol: &str,
        limit: i64,
    ) -> Result<CatalogResult, DataError> {
        check_symbol(symbol)?;
        let limit = validate_limit(limit, 50, "limit must be 1..50")?;
        let api = "stock_research_report_em";
        let rows = self.call_ak(&AkCall::StockResearchReportEm {
            symbol: symbol.to_string(),
        })?;
        let mut items: Vec<CatalogItem> = rows
            .iter()
            .map(|row| {
                Self::build_item(
                    row,
                    &["报告名称"],
                    &["日期"],
                    &["报告PDF链接"],
                    "analyst_opinion",
                    "directory",
                    None,
                )
            })
            .collect();
        items.sort_by(|left, right| {
            right
                .published_at
                .as_deref()
                .unwrap_or("")
                .cmp(left.published_at.as_deref().unwrap_or(""))
        });
        items.truncate(limit);
        Ok(self.envelope(
            items,
            api,
            vec!["Analyst opinions; directory metadata is not the report's full text.".to_string()],
        ))
    }

    /// `get_history(symbol, start, end, adjust="hfq")`: validated hfq OHLCV frame.
    ///
    /// Missing sessions are *not* filled here; the calendar-aware caller
    /// (`validate_frame`) rejects the gap. Zero-volume, nonpositive, non-finite,
    /// illegal OHLC rows and out-of-range dates are rejected here.
    pub fn get_history(
        &self,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> Result<HistoryFrame, DataError> {
        check_symbol(symbol)?;
        let start_date = parse_py_date(start)?;
        let end_date = parse_py_date(end)?;
        if start_date > end_date || adjust != "hfq" {
            return Err(DataError::value(
                "Require start <= end and hfq research prices",
            ));
        }
        let rows = self.call_ak(&AkCall::FundEtfHistEm {
            symbol: symbol.to_string(),
            period: "daily".to_string(),
            start_date: format_date(start_date).replace('-', ""),
            end_date: format_date(end_date).replace('-', ""),
            adjust: adjust.to_string(),
        })?;
        if rows.is_empty() {
            return Err(DataError::value(
                "ETF history is empty or missing required columns",
            ));
        }
        let numeric_columns = ["开盘", "最高", "最低", "收盘", "成交量"];
        let column_names = ["日期", "开盘", "最高", "最低", "收盘", "成交量"];
        for column in column_names {
            let present = rows
                .iter()
                .any(|row| crate::value::get_raw(row, column).is_some());
            if !present {
                return Err(DataError::value(
                    "ETF history is empty or missing required columns",
                ));
            }
        }
        // Index conversion and rejection: NaT, duplicates, timezone or non-midnight.
        let mut stamps = Vec::with_capacity(rows.len());
        for (position, row) in rows.iter().enumerate() {
            let value = crate::value::get_raw(row, "日期")
                .cloned()
                .unwrap_or(crate::value::PyJson::Null);
            let stamp = pandas_timestamp(&value, position)?;
            if stamp.nat || !stamp.midnight || stamp.tz_aware {
                return Err(DataError::value("Invalid or duplicate daily dates"));
            }
            stamps.push(stamp.date);
        }
        if stamps.iter().collect::<HashSet<_>>().len() != stamps.len() {
            return Err(DataError::value("Invalid or duplicate daily dates"));
        }
        let mut columns: Vec<Vec<f64>> = Vec::with_capacity(5);
        for column in numeric_columns {
            let mut values = Vec::with_capacity(rows.len());
            for (position, row) in rows.iter().enumerate() {
                let value = crate::value::get_raw(row, column)
                    .cloned()
                    .unwrap_or(crate::value::PyJson::Null);
                let number = pandas_numeric_raise(&value, position)?;
                values.push(number);
            }
            columns.push(values);
        }
        let open = columns[0].clone();
        let high = columns[1].clone();
        let low = columns[2].clone();
        let close = columns[3].clone();
        let volume = columns[4].clone();
        let all_finite_positive = (0..rows.len()).all(|index| {
            [
                open[index],
                high[index],
                low[index],
                close[index],
                volume[index],
            ]
            .iter()
            .all(|value| value.is_finite() && *value > 0.0)
        });
        if !all_finite_positive {
            return Err(DataError::value(
                "Nonpositive, zero-volume, or nonfinite history",
            ));
        }
        for index in 0..rows.len() {
            let max_open_close_low = open[index].max(close[index]).max(low[index]);
            let min_open_close_high = open[index].min(close[index]).min(high[index]);
            if high[index] < max_open_close_low || low[index] > min_open_close_high {
                return Err(DataError::value("Invalid OHLC range"));
            }
        }
        let out_of_range = stamps
            .iter()
            .any(|date| *date < start_date || *date > end_date);
        if out_of_range {
            return Err(DataError::value(
                "Provider returned dates outside requested range",
            ));
        }
        let mut order: Vec<usize> = (0..rows.len()).collect();
        order.sort_by_key(|index| stamps[*index]);
        let dates: Vec<Date> = order.iter().map(|index| stamps[*index]).collect();
        let frame = DailyFrame::from_dates(
            dates,
            order.iter().map(|index| open[*index]).collect(),
            order.iter().map(|index| high[*index]).collect(),
            order.iter().map(|index| low[*index]).collect(),
            order.iter().map(|index| close[*index]).collect(),
            order.iter().map(|index| volume[*index]).collect(),
        )
        .map_err(DataError::from)?;
        Ok(HistoryFrame {
            frame,
            attrs: HistoryAttrs {
                source: SOURCE_HISTORY.to_string(),
                fetched_at: self.now().isoformat(),
                adjust: adjust.to_string(),
                symbol: symbol.to_string(),
                limitation: None,
            },
        })
    }

    /// `get_calendar()`: decode provider rows into a validated [`TradingCalendar`].
    pub fn get_calendar(&self) -> Result<TradingCalendar, DataError> {
        let rows = self.call_ak(&AkCall::ToolTradeDateHistSina)?;
        let present = rows
            .iter()
            .any(|row| crate::value::get_raw(row, "trade_date").is_some());
        if rows.is_empty() || !present {
            return Err(DataError::value("Trading calendar unavailable"));
        }
        let mut stamps = Vec::with_capacity(rows.len());
        for (position, row) in rows.iter().enumerate() {
            let value = crate::value::get_raw(row, "trade_date")
                .cloned()
                .unwrap_or(crate::value::PyJson::Null);
            let stamp = pandas_timestamp(&value, position)?;
            if stamp.nat || !stamp.midnight || stamp.tz_aware {
                return Err(DataError::value("Invalid trading calendar"));
            }
            stamps.push(stamp.date);
        }
        if stamps.iter().collect::<HashSet<_>>().len() != stamps.len() {
            return Err(DataError::value("Invalid trading calendar"));
        }
        stamps.sort();
        TradingCalendar::new(stamps).map_err(DataError::from)
    }
}
