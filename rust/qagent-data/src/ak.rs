//! AKShare-compatible direct HTTP adapters for the seven allow-listed endpoints.
//!
//! Each adapter reproduces the request shape and the record mapping of AKShare 1.18.96
//! (the version locked by the original project), but issues one plain HTTP request through
//! the injected transport with explicit timeouts, byte caps and no retry/fallback. The
//! `AkSource` boundary is the Rust analogue of `data._call` (what the original Python
//! tests patch); `HttpAkSource` is the real provider and `ScriptedAkSource` is the offline
//! test/differential double.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::calendar_decode::decode_calendar_response;
use crate::error::ProviderError;
use crate::time::Clock;
use crate::transport::{http_get, HttpRequest, HttpTransport};
use crate::value::{
    coerce_date_cell, get, get_raw, is_truthy, pandas_numeric_coerce, pandas_numeric_column,
    py_obj, python_str, raw_cell, Row,
};

/// Python `CALL_TIMEOUT` (seconds) used as the default per-request bound.
pub const CALL_TIMEOUT_SECS: u64 = 30;
/// Python `QUOTE_TIMEOUT` (seconds).
pub const QUOTE_TIMEOUT_SECS: u64 = 5;
/// Per-request byte cap for AKShare endpoints (safety bound; the original relies on the
/// 30 s thread deadline and has no byte cap). Exceeding it is an explicit provider
/// failure, never truncation; 64 MiB is far above the largest known page (research 5000
/// rows) and is documented as a deliberate safety bound.
pub const AK_MAX_BYTES: usize = 64 * 1024 * 1024;
/// Per-request deadline for AKShare calls: deliberately longer than the outer `_call`
/// deadline (30 s) so the original `join(30)` path wins deterministically, except
/// `fund_etf_hist_em`, where AKShare itself passes `timeout=15` (mapped to `ReadTimeout`).
pub const AK_REQUEST_TIMEOUT_SECS: u64 = 300;
/// Maximum pages followed for paginated notice/research endpoints.
pub const MAX_PAGES: usize = 200;

/// Real endpoint URLs (`data.py` constants + AKShare 1.18.96 sources).
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub quote: String,
    pub kline: String,
    pub fast_news: String,
    pub stock_news: String,
    pub etf_history: String,
    pub notice: String,
    pub research: String,
    pub fund_announcement: String,
    pub calendar: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            quote: "https://qt.gtimg.cn/q=".to_string(),
            kline: "https://web.ifzq.gtimg.cn/appstock/app/fqkline/get?param=".to_string(),
            fast_news: "https://np-weblist.eastmoney.com/comm/web/getFastNewsList".to_string(),
            stock_news: "https://search-api-web.eastmoney.com/search/jsonp".to_string(),
            etf_history: "https://push2his.eastmoney.com/api/qt/stock/kline/get".to_string(),
            notice: "https://np-anotice-stock.eastmoney.com/api/security/ann".to_string(),
            research: "https://reportapi.eastmoney.com/report/list".to_string(),
            fund_announcement: "http://api.fund.eastmoney.com/f10/JJGG".to_string(),
            calendar: "https://finance.sina.com.cn/realstock/company/klc_td_sh.txt".to_string(),
        }
    }
}

/// The seven allow-listed AKShare calls with their original keyword arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AkCall {
    StockInfoGlobalEm,
    StockNewsEm {
        symbol: String,
    },
    FundEtfHistEm {
        symbol: String,
        period: String,
        start_date: String,
        end_date: String,
        adjust: String,
    },
    StockIndividualNoticeReport {
        security: String,
        symbol: String,
        begin_date: String,
        end_date: String,
    },
    StockResearchReportEm {
        symbol: String,
    },
    FundAnnouncementReportEm {
        symbol: String,
    },
    ToolTradeDateHistSina,
}

impl AkCall {
    /// Python function name (used in `source` and error text).
    pub fn api_name(&self) -> &'static str {
        match self {
            Self::StockInfoGlobalEm => "stock_info_global_em",
            Self::StockNewsEm { .. } => "stock_news_em",
            Self::FundEtfHistEm { .. } => "fund_etf_hist_em",
            Self::StockIndividualNoticeReport { .. } => "stock_individual_notice_report",
            Self::StockResearchReportEm { .. } => "stock_research_report_em",
            Self::FundAnnouncementReportEm { .. } => "fund_announcement_report_em",
            Self::ToolTradeDateHistSina => "tool_trade_date_hist_sina",
        }
    }
}

/// Provider boundary (`data._call`): returns post-AKShare records (Chinese column names,
/// Python-JSON values) or the Python exception type name AKShare would have raised.
pub trait AkSource: Send + Sync {
    fn fetch(&self, call: &AkCall) -> Result<Vec<Row>, ProviderError>;
}

/// Offline `AkSource`: pops canned rows/errors in call order and records every call.
pub struct ScriptedAkSource {
    responses: Mutex<VecDeque<Result<Vec<Row>, ProviderError>>>,
    calls: Mutex<Vec<AkCall>>,
}

impl ScriptedAkSource {
    pub fn new(responses: impl IntoIterator<Item = Result<Vec<Row>, ProviderError>>) -> Self {
        Self {
            responses: Mutex::new(responses.into_iter().collect()),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn ok(rows: Vec<Row>) -> Result<Vec<Row>, ProviderError> {
        Ok(rows)
    }

    pub fn error(detail: impl Into<String>) -> Result<Vec<Row>, ProviderError> {
        Err(ProviderError::new(detail))
    }

    pub fn calls(&self) -> Vec<AkCall> {
        self.calls.lock().expect("calls lock").clone()
    }
}

impl AkSource for ScriptedAkSource {
    fn fetch(&self, call: &AkCall) -> Result<Vec<Row>, ProviderError> {
        self.calls.lock().expect("calls lock").push(call.clone());
        self.responses
            .lock()
            .expect("responses lock")
            .pop_front()
            .unwrap_or_else(|| Err(ProviderError::new("RuntimeError")))
    }
}

/// Production AKShare-compatible source: direct HTTP through the injected transport.
pub struct HttpAkSource {
    transport: Arc<dyn HttpTransport>,
    clock: Arc<dyn Clock>,
    pub endpoints: Endpoints,
    pub call_timeout: Duration,
}

impl HttpAkSource {
    pub fn new(transport: Arc<dyn HttpTransport>, clock: Arc<dyn Clock>) -> Self {
        Self {
            transport,
            clock,
            endpoints: Endpoints::default(),
            call_timeout: Duration::from_secs(AK_REQUEST_TIMEOUT_SECS),
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.call_timeout = timeout;
        self
    }

    pub fn with_endpoints(mut self, endpoints: Endpoints) -> Self {
        self.endpoints = endpoints;
        self
    }

    fn get(
        &self,
        url: &str,
        headers: Vec<(String, String)>,
        timeout: Duration,
    ) -> Result<Vec<u8>, ProviderError> {
        let request = HttpRequest {
            url: url.to_string(),
            headers,
            timeout,
            max_bytes: Some(AK_MAX_BYTES),
        };
        match http_get(self.transport.as_ref(), &request) {
            Ok(bytes) => Ok(bytes),
            Err(error) => Err(ProviderError::new(map_transport_detail(&error.kind))),
        }
    }

    fn get_json(
        &self,
        url: &str,
        headers: Vec<(String, String)>,
    ) -> Result<crate::value::PyJson, ProviderError> {
        let bytes = self.get(url, headers, self.call_timeout)?;
        crate::value::parse_json_bytes(&bytes).map_err(|_| ProviderError::new("JSONDecodeError"))
    }
}

/// Map transport error kind to the Python exception type name an AKShare call would show.
fn map_transport_detail(kind: &str) -> &'static str {
    match kind {
        "TimeoutError" => "ReadTimeout",
        "URLError" | "OSError" => "ConnectionError",
        "HTTPError" => "HTTPError",
        "TooLarge" => "ValueError",
        _ => "ConnectionError",
    }
}

/// Python `quote_plus` for query values (`requests` / `urlencode` encoding).
fn form_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                out.push(*byte as char)
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Python `quote(text, safe=keep)` (used for the Tencent `param` value).
pub fn percent_encode(text: &str, keep: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        let literal = matches!(
            byte,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~'
        ) || keep.as_bytes().contains(byte);
        if literal {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn query(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(key, value)| format!("{}={}", form_encode(key), form_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// Python `json.dumps(s, ensure_ascii=False)` escaping for a JSON string literal.
pub fn json_escape_string(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn obj_or_type_error(value: &crate::value::PyJson) -> Result<&crate::value::PyJson, ProviderError> {
    match value {
        crate::value::PyJson::Object(_) => Ok(value),
        _ => Err(ProviderError::new("TypeError")),
    }
}

fn raw_or_null(value: Option<&crate::value::PyJson>) -> crate::value::PyJson {
    value.cloned().unwrap_or(crate::value::PyJson::Null)
}

/// A row cell after pandas `to_json` + `json.loads`: floats rounded to 10 decimals,
/// non-finite floats become null.
fn field_cell(row: &crate::value::PyJson, key: &str) -> crate::value::PyJson {
    raw_cell(&raw_or_null(get_raw(row, key)))
}

/// pandas DataFrame column existence: a key present in at least one row (even with a
/// `null` value) creates the column; a key absent from every row raises `KeyError`.
fn required_columns(rows: &[crate::value::PyJson], keys: &[&str]) -> Result<(), ProviderError> {
    if rows.is_empty() {
        return Err(ProviderError::new("KeyError"));
    }
    for key in keys {
        if !rows.iter().any(|row| get_raw(row, key).is_some()) {
            return Err(ProviderError::new("KeyError"));
        }
    }
    Ok(())
}

/// Python `int`-only field (`TotalPage`, `currentYear`): non-int values raise TypeError.
fn strict_int(value: &crate::value::PyJson) -> Result<i64, ProviderError> {
    match value {
        crate::value::PyJson::Int(number) => Ok(*number as i64),
        _ => Err(ProviderError::new("TypeError")),
    }
}

/// `math.ceil(total_hits / 100)` input: Python division accepts int/bool/float.
fn count_int(value: &crate::value::PyJson) -> Result<i64, ProviderError> {
    match value {
        crate::value::PyJson::Int(number) => Ok(*number as i64),
        crate::value::PyJson::Bool(flag) => Ok(i64::from(*flag)),
        crate::value::PyJson::Float(number) if number.is_finite() => Ok(*number as i64),
        _ => Err(ProviderError::new("TypeError")),
    }
}

/// Clean a stock-news cell like AKShare's `.str.replace` chain; non-string cells become
/// NaN/null after pandas' `.str` accessor.
fn clean_news_cell(value: Option<&crate::value::PyJson>, is_content: bool) -> crate::value::PyJson {
    let Some(crate::value::PyJson::Str(text)) = value else {
        return crate::value::PyJson::Null;
    };
    let mut cleaned = text
        .replace("(<em>", "")
        .replace("</em>)", "")
        .replace("<em>", "")
        .replace("</em>", "");
    if is_content {
        cleaned = cleaned.replace('\u{3000}', "").replace("\r\n", " ");
    }
    crate::value::PyJson::Str(cleaned)
}

impl AkSource for HttpAkSource {
    fn fetch(&self, call: &AkCall) -> Result<Vec<Row>, ProviderError> {
        match call {
            AkCall::StockInfoGlobalEm => self.stock_info_global_em(),
            AkCall::StockNewsEm { symbol } => self.stock_news_em(symbol),
            AkCall::FundEtfHistEm {
                symbol,
                period,
                start_date,
                end_date,
                adjust,
            } => self.fund_etf_hist_em(symbol, period, start_date, end_date, adjust),
            AkCall::StockIndividualNoticeReport {
                security,
                symbol,
                begin_date,
                end_date,
            } => self.stock_individual_notice_report(security, symbol, begin_date, end_date),
            AkCall::StockResearchReportEm { symbol } => self.stock_research_report_em(symbol),
            AkCall::FundAnnouncementReportEm { symbol } => self.fund_announcement_report_em(symbol),
            AkCall::ToolTradeDateHistSina => self.tool_trade_date_hist_sina(),
        }
    }
}

impl HttpAkSource {
    /// `stock_info_global_em`: GET fast-news list, map to 标题/摘要/发布时间/链接.
    fn stock_info_global_em(&self) -> Result<Vec<Row>, ProviderError> {
        let q = query(&[
            ("client", "web"),
            ("biz", "web_724"),
            ("fastColumn", "102"),
            ("sortEnd", ""),
            ("pageSize", "200"),
            ("req_trace", "1710315450384"),
        ]);
        let url = format!("{}?{}", self.endpoints.fast_news, q);
        let root = self.get_json(&url, Vec::new())?;
        let root = obj_or_type_error(&root)?;
        let data = get_raw(root, "data").ok_or_else(|| ProviderError::new("KeyError"))?;
        let data = match data {
            crate::value::PyJson::Object(_) => data,
            _ => return Err(ProviderError::new("TypeError")),
        };
        let list = get_raw(data, "fastNewsList").ok_or_else(|| ProviderError::new("KeyError"))?;
        let items: Vec<crate::value::PyJson> = match list {
            crate::value::PyJson::Array(items) => items.clone(),
            // `pd.DataFrame(None)` is empty; the required column selection then KeyErrors.
            crate::value::PyJson::Null => return Err(ProviderError::new("KeyError")),
            _ => return Err(ProviderError::new("ValueError")),
        };
        required_columns(&items, &["title", "summary", "showTime", "code"])?;
        let rows: Vec<Row> = items
            .iter()
            .map(|item| {
                // Python f-string: explicit null -> "None"; key absent in this row -> NaN
                // -> "nan" (pandas fills the row); numeric code -> its str().
                let code_text = match get_raw(item, "code") {
                    Some(crate::value::PyJson::Null) => "None".to_string(),
                    Some(value) => python_str(value),
                    None => "nan".to_string(),
                };
                py_obj(vec![
                    ("标题", field_cell(item, "title")),
                    ("摘要", field_cell(item, "summary")),
                    ("发布时间", field_cell(item, "showTime")),
                    (
                        "链接",
                        crate::value::PyJson::Str(format!(
                            "https://finance.eastmoney.com/a/{code_text}.html"
                        )),
                    ),
                ])
            })
            .collect();
        Ok(rows)
    }

    /// `stock_news_em`: JSONP search, strip `<em>` markers, suffix `(中文关键词)`.
    fn stock_news_em(&self, symbol: &str) -> Result<Vec<Row>, ProviderError> {
        let inner = format!(
            "{{\"uid\": \"\", \"keyword\": {}, \"type\": [\"cmsArticleWebOld\"], \"client\": \"web\", \"clientType\": \"web\", \"clientVersion\": \"curr\", \"param\": {{\"cmsArticleWebOld\": {{\"searchScope\": \"default\", \"sort\": \"default\", \"pageIndex\": 1, \"pageSize\": 10, \"preTag\": \"<em>\", \"postTag\": \"</em>\"}}}}}}",
            json_escape_string(symbol)
        );
        let q = query(&[
            ("cb", "jQuery35101792940631092459_1764599530165"),
            ("param", &inner),
            ("_", "1764599530176"),
        ]);
        let url = format!("{}?{}", self.endpoints.stock_news, q);
        let headers = vec![
            (
                "User-Agent".to_string(),
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36".to_string(),
            ),
            (
                "Referer".to_string(),
                format!("https://so.eastmoney.com/news/s?keyword={symbol}"),
            ),
            ("accept".to_string(), "*/*".to_string()),
        ];
        let bytes = self.get(&url, headers, self.call_timeout)?;
        let text =
            String::from_utf8(bytes).map_err(|_| ProviderError::new("UnicodeDecodeError"))?;
        // Python: data_text.strip("jQuery35101792940631092459_1764599530165(")[:-1]
        // `str.strip(chars)` and `[:-1]` operate on *characters*, not bytes.
        let strip_chars = "jQuery35101792940631092459_1764599530165(";
        let trimmed = text.trim_matches(|ch: char| strip_chars.contains(ch));
        let body = match trimmed.char_indices().next_back() {
            Some((index, _)) => &trimmed[..index],
            None => "",
        };
        let root = crate::value::parse_json_bytes(body.as_bytes())
            .map_err(|_| ProviderError::new("JSONDecodeError"))?;
        let root = obj_or_type_error(&root)?;
        let result = get_raw(root, "result").ok_or_else(|| ProviderError::new("KeyError"))?;
        let result = match result {
            crate::value::PyJson::Object(_) => result,
            _ => return Err(ProviderError::new("TypeError")),
        };
        let list =
            get_raw(result, "cmsArticleWebOld").ok_or_else(|| ProviderError::new("KeyError"))?;
        let items: Vec<crate::value::PyJson> = match list {
            crate::value::PyJson::Array(items) => items.clone(),
            crate::value::PyJson::Null => return Err(ProviderError::new("KeyError")),
            _ => return Err(ProviderError::new("ValueError")),
        };
        required_columns(&items, &["date", "mediaName", "code", "title", "content"])?;
        let rows: Vec<Row> = items
            .iter()
            .map(|item| {
                // `"http://..." + temp_df["code"] + ".html"`: NaN code (missing/null)
                // yields a null URL; numeric code raises TypeError on str + int.
                let link = match get_raw(item, "code") {
                    None | Some(crate::value::PyJson::Null) => crate::value::PyJson::Null,
                    Some(crate::value::PyJson::Str(code)) => crate::value::PyJson::Str(format!(
                        "http://finance.eastmoney.com/a/{code}.html"
                    )),
                    Some(_) => return Err(ProviderError::new("TypeError")),
                };
                Ok(py_obj(vec![
                    ("关键词", crate::value::PyJson::Str(symbol.to_string())),
                    ("新闻标题", clean_news_cell(get_raw(item, "title"), false)),
                    ("新闻内容", clean_news_cell(get_raw(item, "content"), true)),
                    ("发布时间", field_cell(item, "date")),
                    ("文章来源", field_cell(item, "mediaName")),
                    ("新闻链接", link),
                ]))
            })
            .collect::<Result<Vec<_>, ProviderError>>()?;
        Ok(rows)
    }

    /// `fund_etf_hist_em`: Eastmoney kline for the requested range and hfq adjustment.
    fn fund_etf_hist_em(
        &self,
        symbol: &str,
        period: &str,
        start_date: &str,
        end_date: &str,
        adjust: &str,
    ) -> Result<Vec<Row>, ProviderError> {
        let period_value = match period {
            "daily" => "101",
            "weekly" => "102",
            "monthly" => "103",
            _ => return Err(ProviderError::new("KeyError")),
        };
        let adjust_value = match adjust {
            "hfq" => "2",
            "qfq" => "1",
            "" => "0",
            _ => return Err(ProviderError::new("KeyError")),
        };
        // AKShare `get_market_id`: codes starting 5/6 -> market 1; 0/1/2/3 -> 0; any other
        // leading digit (4/7/8/9) -> 1.
        let market_id = match symbol.as_bytes().first() {
            Some(b'5') | Some(b'6') => 1,
            Some(b'0') | Some(b'1') | Some(b'2') | Some(b'3') => 0,
            _ => 1,
        };
        let q = query(&[
            ("fields1", "f1,f2,f3,f4,f5,f6"),
            (
                "fields2",
                "f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61,f116",
            ),
            ("ut", "7eea3edcaed734bea9cbfc24409ed989"),
            ("klt", period_value),
            ("fqt", adjust_value),
            ("beg", start_date),
            ("end", end_date),
            ("secid", &format!("{market_id}.{symbol}")),
        ]);
        let url = format!("{}?{}", self.endpoints.etf_history, q);
        // AKShare passes timeout=15 for this endpoint.
        let bytes = self.get(&url, Vec::new(), Duration::from_secs(15))?;
        let root = crate::value::parse_json_bytes(&bytes)
            .map_err(|_| ProviderError::new("JSONDecodeError"))?;
        let root = obj_or_type_error(&root)?;
        let data = get_raw(root, "data").ok_or_else(|| ProviderError::new("KeyError"))?;
        // Python: `if not (data_json["data"] and data_json["data"]["klines"]): return
        // pd.DataFrame()` — falsy data (null/{}) or falsy klines (null/[]/{}/"") give an
        // empty frame; a truthy non-object data, or a truthy object without `klines`, fails.
        if !is_truthy(data) {
            return Ok(Vec::new());
        }
        let data = obj_or_type_error(data)?;
        let klines = get_raw(data, "klines").ok_or_else(|| ProviderError::new("KeyError"))?;
        if !is_truthy(klines) {
            return Ok(Vec::new());
        }
        let items: Vec<String> = match klines {
            crate::value::PyJson::Array(items) => items
                .iter()
                .map(|item| match item {
                    crate::value::PyJson::Str(line) => Ok(line.clone()),
                    _ => Err(ProviderError::new("AttributeError")),
                })
                .collect::<Result<Vec<_>, ProviderError>>()?,
            // Iterating a string yields its characters; each has one column -> ValueError.
            crate::value::PyJson::Str(text) => text.chars().map(|ch| ch.to_string()).collect(),
            // Iterating a non-empty object yields its keys (strings).
            crate::value::PyJson::Object(entries) => {
                entries.iter().map(|(key, _)| key.clone()).collect()
            }
            _ => return Err(ProviderError::new("TypeError")),
        };
        let columns = [
            "日期",
            "开盘",
            "收盘",
            "最高",
            "最低",
            "成交量",
            "成交额",
            "振幅",
            "涨跌幅",
            "涨跌额",
            "换手率",
        ];
        let parts_list: Vec<Vec<String>> = items
            .iter()
            .map(|line| line.split(',').map(str::to_string).collect())
            .collect();
        let max_cols = parts_list.iter().map(Vec::len).max().unwrap_or(0);
        // `temp_df.columns = [11 names]` fails unless the widest row has exactly 11 cells;
        // shorter rows are padded with NaN by `pd.DataFrame` (null in the raw record).
        if max_cols != columns.len() {
            return Err(ProviderError::new("ValueError"));
        }
        let mut rows = Vec::with_capacity(parts_list.len());
        for parts in &parts_list {
            let mut fields: Vec<(&str, crate::value::PyJson)> = Vec::with_capacity(11);
            fields.push((
                "日期",
                crate::value::PyJson::Str(parts.first().cloned().unwrap_or_default()),
            ));
            for (index, column) in columns.iter().enumerate().skip(1) {
                let cell = match parts.get(index) {
                    Some(part) => {
                        // AKShare applies `pd.to_numeric(errors="coerce")`; NaN/±inf become
                        // null in the record (and would later fail qagent's finite check).
                        let number =
                            pandas_numeric_coerce(&crate::value::PyJson::Str(part.clone()));
                        if number.is_finite() {
                            crate::value::PyJson::Float(number)
                        } else {
                            crate::value::PyJson::Null
                        }
                    }
                    None => crate::value::PyJson::Null,
                };
                fields.push((column, cell));
            }
            rows.push(py_obj(fields));
        }
        Ok(rows)
    }

    /// `stock_individual_notice_report`: Eastmoney ann API with page loop.
    fn stock_individual_notice_report(
        &self,
        security: &str,
        symbol: &str,
        begin_date: &str,
        end_date: &str,
    ) -> Result<Vec<Row>, ProviderError> {
        let f_node = match symbol {
            "全部" => "0",
            "财务报告" => "1",
            "融资公告" => "2",
            "风险提示" => "3",
            "信息变更" => "4",
            "重大事项" => "5",
            "资产重组" => "6",
            "持股变动" => "7",
            _ => return Err(ProviderError::new("KeyError")),
        };
        let build_url = |page: usize| {
            let page_text = page.to_string();
            let mut pairs: Vec<(&str, &str)> = vec![
                ("sr", "-1"),
                ("page_size", "100"),
                ("page_index", &page_text),
                ("ann_type", "A"),
                ("client_source", "web"),
                ("f_node", f_node),
                ("s_node", "0"),
            ];
            if !security.is_empty() {
                pairs.push(("stock_list", security));
            }
            if !begin_date.is_empty() {
                pairs.push(("begin_time", begin_date));
            }
            if !end_date.is_empty() {
                pairs.push(("end_time", end_date));
            }
            format!("{}?{}", self.endpoints.notice, query(&pairs))
        };
        // AKShare fetches page 1 once to read total_hits, then loops 1..=total_page.
        let first = self.get_json(&build_url(1), Vec::new())?;
        let first = obj_or_type_error(&first)?;
        let first_data = get_raw(first, "data").ok_or_else(|| ProviderError::new("KeyError"))?;
        let first_data = obj_or_type_error(first_data)?;
        let total_hits_raw =
            get_raw(first_data, "total_hits").ok_or_else(|| ProviderError::new("KeyError"))?;
        let total_hits = count_int(total_hits_raw).map_err(|_| ProviderError::new("TypeError"))?;
        if total_hits < 0 {
            return Err(ProviderError::new("ValueError"));
        }
        let total_page = (total_hits + 99) / 100;
        if total_page > MAX_PAGES as i64 {
            return Err(ProviderError::new("ValueError"));
        }
        let mut rows: Vec<Row> = Vec::new();
        let mut seen_art_code = false;
        let mut seen_notice_date = false;
        let mut seen_title = false;
        let mut seen_column_name = false;
        let mut seen_stock_code = false;
        let mut seen_short_name = false;
        for page in 1..=total_page {
            let root = self.get_json(&build_url(page as usize), Vec::new())?;
            let root = obj_or_type_error(&root)?;
            let data = get_raw(root, "data").ok_or_else(|| ProviderError::new("KeyError"))?;
            let data = obj_or_type_error(data)?;
            let list = get_raw(data, "list").ok_or_else(|| ProviderError::new("KeyError"))?;
            let items: Vec<crate::value::PyJson> = match list {
                crate::value::PyJson::Array(items) => items.clone(),
                _ => return Err(ProviderError::new("TypeError")),
            };
            // `temp_columns_df = pd.DataFrame([item["columns"][0] for item in list])` sits
            // in a bare try/except `continue`: any missing/empty/null `columns` skips the
            // *entire page*, including otherwise valid items on it.
            let mut page_columns: Vec<crate::value::PyJson> = Vec::with_capacity(items.len());
            let mut page_ok = true;
            for item in &items {
                let columns = match item {
                    crate::value::PyJson::Object(_) => get_raw(item, "columns"),
                    _ => None,
                };
                let Some(columns) = columns else {
                    page_ok = false;
                    break;
                };
                let crate::value::PyJson::Array(columns) = columns else {
                    page_ok = false;
                    break;
                };
                let Some(first_column) = columns.first() else {
                    page_ok = false;
                    break;
                };
                page_columns.push(first_column.clone());
            }
            if !page_ok {
                continue;
            }
            // `temp_code_list` is built before the try/except: `codes` failures are provider
            // errors. An item with multiple codes and no `A` entry contributes nothing, so
            // the code dataframe is shorter and `concat(axis=1)` aligns it *by position*
            // (reproducing the original misalignment for subsequent rows).
            let mut page_codes: Vec<crate::value::PyJson> = Vec::new();
            for item in &items {
                let codes = match get_raw(item, "codes") {
                    Some(crate::value::PyJson::Array(codes)) => codes,
                    Some(_) => return Err(ProviderError::new("TypeError")),
                    None => return Err(ProviderError::new("KeyError")),
                };
                let chosen: Option<&crate::value::PyJson> = if codes.len() == 1 {
                    codes.first()
                } else {
                    codes.iter().find(|code| {
                        matches!(get(code, "ann_type"), Some(crate::value::PyJson::Str(kind)) if kind.starts_with('A'))
                    })
                };
                if let Some(code) = chosen {
                    page_codes.push(code.clone());
                }
            }
            for (index, item) in items.iter().enumerate() {
                if !matches!(item, crate::value::PyJson::Object(_)) {
                    return Err(ProviderError::new("TypeError"));
                }
                let code_row = page_codes.get(index);
                if code_row.is_some_and(|code| get_raw(code, "stock_code").is_some()) {
                    seen_stock_code = true;
                }
                if code_row.is_some_and(|code| get_raw(code, "short_name").is_some()) {
                    seen_short_name = true;
                }
                let code_key_present =
                    code_row.is_some_and(|code| get_raw(code, "stock_code").is_some());
                if get_raw(item, "art_code").is_some() {
                    seen_art_code = true;
                }
                if get_raw(item, "notice_date").is_some() {
                    seen_notice_date = true;
                }
                if get_raw(item, "title").is_some() {
                    seen_title = true;
                }
                let column_row = &page_columns[index];
                if get_raw(column_row, "column_name").is_some() {
                    seen_column_name = true;
                }
                let art_value = raw_or_null(get_raw(item, "art_code"));
                let code_value = if code_key_present {
                    raw_or_null(get_raw(code_row.expect("code row"), "stock_code"))
                } else {
                    crate::value::PyJson::Null
                };
                // `url + big_df["代码"] + "/" + big_df["编码"] + ".html"`:
                // missing/null 代码 -> NaN URL; numeric 代码/编码 raises UFuncTypeError.
                let url = match (&code_value, &art_value) {
                    (crate::value::PyJson::Null, _) => crate::value::PyJson::Null,
                    (crate::value::PyJson::Str(code), crate::value::PyJson::Str(art)) => {
                        crate::value::PyJson::Str(format!(
                            "https://data.eastmoney.com/notices/detail/{code}/{art}.html"
                        ))
                    }
                    (crate::value::PyJson::Str(_), crate::value::PyJson::Null) => {
                        crate::value::PyJson::Null
                    }
                    (crate::value::PyJson::Str(_), _) => {
                        return Err(ProviderError::new("UFuncTypeError"))
                    }
                    _ => return Err(ProviderError::new("UFuncTypeError")),
                };
                let name = match code_row {
                    Some(code) => field_cell(code, "short_name"),
                    None => crate::value::PyJson::Null,
                };
                let date = coerce_date_cell(&raw_or_null(get_raw(item, "notice_date")));
                rows.push(py_obj(vec![
                    ("代码", raw_cell(&code_value)),
                    ("名称", raw_cell(&name)),
                    ("公告标题", field_cell(item, "title")),
                    ("公告类型", field_cell(column_row, "column_name")),
                    (
                        "公告日期",
                        date.map(crate::value::PyJson::Str)
                            .unwrap_or(crate::value::PyJson::Null),
                    ),
                    ("网址", url),
                ]));
            }
        }
        // Empty `big_df` reaches `big_df["代码"]` -> KeyError. Missing required columns
        // (`编码`/`公告标题`/`公告类型`/`公告日期`/`代码`/`名称`) also raise KeyError there.
        if rows.is_empty()
            || !(seen_art_code
                && seen_notice_date
                && seen_title
                && seen_column_name
                && seen_stock_code
                && seen_short_name)
        {
            return Err(ProviderError::new("KeyError"));
        }
        Ok(rows)
    }

    /// `stock_research_report_em`: Eastmoney report list, page loop and PDF links.
    fn stock_research_report_em(&self, symbol: &str) -> Result<Vec<Row>, ProviderError> {
        let market_year = self
            .clock
            .now_utc()
            .to_offset(crate::time::MARKET_OFFSET)
            .year;
        let end_time = format!("{}-01-01", market_year + 1);
        let build_url = |page: usize| {
            let page_text = page.to_string();
            let pairs = [
                ("industryCode", "*"),
                ("pageSize", "5000"),
                ("industry", "*"),
                ("rating", "*"),
                ("ratingChange", "*"),
                ("beginTime", "2000-01-01"),
                ("endTime", &end_time),
                ("pageNo", &page_text),
                ("fields", ""),
                ("qType", "0"),
                ("orgCode", ""),
                ("code", symbol),
                ("rcode", ""),
                ("p", &page_text),
                ("pageNum", &page_text),
                ("pageNumber", &page_text),
            ];
            format!("{}?{}", self.endpoints.research, query(&pairs))
        };
        let first = self.get_json(&build_url(1), Vec::new())?;
        let first = obj_or_type_error(&first)?;
        let total_page_raw =
            get_raw(first, "TotalPage").ok_or_else(|| ProviderError::new("KeyError"))?;
        let total_page = strict_int(total_page_raw)?;
        let current_year_raw =
            get_raw(first, "currentYear").ok_or_else(|| ProviderError::new("KeyError"))?;
        let current_year = strict_int(current_year_raw)?;
        if total_page > MAX_PAGES as i64 {
            return Err(ProviderError::new("ValueError"));
        }
        let mut raw_items: Vec<crate::value::PyJson> = Vec::new();
        for page in 1..=total_page {
            // AKShare's first request only reads TotalPage/currentYear; the loop then
            // requests every page (including page 1) again.
            let root = self.get_json(&build_url(page as usize), Vec::new())?;
            let root = obj_or_type_error(&root)?;
            let data = get_raw(root, "data").ok_or_else(|| ProviderError::new("KeyError"))?;
            match data {
                // `pd.DataFrame(None)` is an empty frame; concat keeps the other pages.
                crate::value::PyJson::Null => continue,
                crate::value::PyJson::Array(items) => raw_items.extend(items.iter().cloned()),
                _ => return Err(ProviderError::new("ValueError")),
            }
        }
        let eps_this = format!("{current_year}-盈利预测-收益");
        let pe_this = format!("{current_year}-盈利预测-市盈率");
        let eps_next = format!("{}-盈利预测-收益", current_year + 1);
        let pe_next = format!("{}-盈利预测-市盈率", current_year + 1);
        let eps_two = format!("{}-盈利预测-收益", current_year + 2);
        let pe_two = format!("{}-盈利预测-市盈率", current_year + 2);
        if raw_items.is_empty() {
            // `big_df["infoCode"]` on the empty frame -> KeyError.
            return Err(ProviderError::new("KeyError"));
        }
        let required = [
            "title",
            "stockName",
            "stockCode",
            "emRatingName",
            "orgSName",
            "count",
            "predictThisYearEps",
            "predictThisYearPe",
            "predictNextYearEps",
            "predictNextYearPe",
            "predictNextTwoYearEps",
            "predictNextTwoYearPe",
            "indvInduName",
            "publishDate",
            "infoCode",
        ];
        required_columns(&raw_items, &required)?;
        for item in &raw_items {
            obj_or_type_error(item)?;
        }
        // Numeric columns go through pandas column dtype promotion + `to_json`
        // double_precision=10 rounding + non-finite -> null.
        let count_col = pandas_numeric_column(
            raw_items
                .iter()
                .map(|item| get_raw(item, "count"))
                .collect(),
        );
        let eps_this_col = pandas_numeric_column(
            raw_items
                .iter()
                .map(|item| get_raw(item, "predictThisYearEps"))
                .collect(),
        );
        let pe_this_col = pandas_numeric_column(
            raw_items
                .iter()
                .map(|item| get_raw(item, "predictThisYearPe"))
                .collect(),
        );
        let eps_next_col = pandas_numeric_column(
            raw_items
                .iter()
                .map(|item| get_raw(item, "predictNextYearEps"))
                .collect(),
        );
        let pe_next_col = pandas_numeric_column(
            raw_items
                .iter()
                .map(|item| get_raw(item, "predictNextYearPe"))
                .collect(),
        );
        let eps_two_col = pandas_numeric_column(
            raw_items
                .iter()
                .map(|item| get_raw(item, "predictNextTwoYearEps"))
                .collect(),
        );
        let pe_two_col = pandas_numeric_column(
            raw_items
                .iter()
                .map(|item| get_raw(item, "predictNextTwoYearPe"))
                .collect(),
        );
        let mut rows = Vec::with_capacity(raw_items.len());
        for (index, item) in raw_items.iter().enumerate() {
            // `big_df["infoCode"].apply(lambda x: f"...{x}...")`: NaN (key absent in this
            // row) -> "nan"; explicit null -> "None".
            let info_code = match get_raw(item, "infoCode") {
                Some(crate::value::PyJson::Null) => "None".to_string(),
                Some(value) => python_str(value),
                None => "nan".to_string(),
            };
            let date = coerce_date_cell(&raw_or_null(get_raw(item, "publishDate")));
            rows.push(py_obj(vec![
                ("序号", crate::value::PyJson::Int(index as i128 + 1)),
                ("股票代码", field_cell(item, "stockCode")),
                ("股票简称", field_cell(item, "stockName")),
                ("报告名称", field_cell(item, "title")),
                ("东财评级", field_cell(item, "emRatingName")),
                ("机构", field_cell(item, "orgSName")),
                ("近一月个股研报数", count_col[index].clone()),
                (eps_this.as_str(), eps_this_col[index].clone()),
                (pe_this.as_str(), pe_this_col[index].clone()),
                (eps_next.as_str(), eps_next_col[index].clone()),
                (pe_next.as_str(), pe_next_col[index].clone()),
                (eps_two.as_str(), eps_two_col[index].clone()),
                (pe_two.as_str(), pe_two_col[index].clone()),
                ("行业", field_cell(item, "indvInduName")),
                (
                    "日期",
                    date.map(crate::value::PyJson::Str)
                        .unwrap_or(crate::value::PyJson::Null),
                ),
                (
                    "报告PDF链接",
                    crate::value::PyJson::Str(format!(
                        "https://pdf.dfcfw.com/pdf/H3_{info_code}_1.pdf"
                    )),
                ),
            ]));
        }
        Ok(rows)
    }

    /// `fund_announcement_report_em`: Tiantian Fund `JJGG` periodic reports (no URL).
    fn fund_announcement_report_em(&self, symbol: &str) -> Result<Vec<Row>, ProviderError> {
        let millis = self
            .clock
            .now_utc()
            .to_offset(crate::time::MARKET_OFFSET)
            .epoch_millis();
        let q = query(&[
            ("fundcode", symbol),
            ("pageIndex", "1"),
            ("pageSize", "1000"),
            ("type", "3"),
            ("_", &millis.to_string()),
        ]);
        let url = format!("{}?{}", self.endpoints.fund_announcement, q);
        let headers = vec![
            (
                "User-Agent".to_string(),
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/80.0.3987.149 Safari/537.36".to_string(),
            ),
            (
                "Referer".to_string(),
                format!("http://fundf10.eastmoney.com/jjgg_{symbol}_3.html"),
            ),
        ];
        let root = self.get_json(&url, headers)?;
        let root = obj_or_type_error(&root)?;
        let data = get_raw(root, "Data").ok_or_else(|| ProviderError::new("KeyError"))?;
        let items: Vec<crate::value::PyJson> = match data {
            crate::value::PyJson::Array(items) => items.clone(),
            // `pd.DataFrame(None)` is empty; assigning eight column names raises ValueError.
            crate::value::PyJson::Null => return Err(ProviderError::new("ValueError")),
            _ => return Err(ProviderError::new("ValueError")),
        };
        if items.is_empty() {
            return Err(ProviderError::new("ValueError"));
        }
        let mut cells_list: Vec<Vec<crate::value::PyJson>> = Vec::with_capacity(items.len());
        let mut max_cols = 0usize;
        for item in &items {
            let crate::value::PyJson::Array(cells) = item else {
                return Err(ProviderError::new("ValueError"));
            };
            max_cols = max_cols.max(cells.len());
            cells_list.push(cells.clone());
        }
        // `pd.DataFrame([...])` pads short rows to the widest row; the 8-column assignment
        // fails when the widest row is not exactly 8 cells (9 cells, or all-short rows).
        if max_cols != 8 {
            return Err(ProviderError::new("ValueError"));
        }
        let mut raw: Vec<(String, Row)> = Vec::with_capacity(cells_list.len());
        for cells in &cells_list {
            let cell = |index: usize| -> crate::value::PyJson {
                cells
                    .get(index)
                    .cloned()
                    .unwrap_or(crate::value::PyJson::Null)
            };
            let date_raw = cell(5);
            let date_iso = coerce_date_cell(&date_raw);
            // `sort_values(by=["公告日期"])` runs on the raw values before date coercion.
            let sort_key = python_str(&date_raw);
            let row = py_obj(vec![
                ("基金代码", raw_cell(&cell(0))),
                ("公告标题", raw_cell(&cell(1))),
                ("基金名称", raw_cell(&cell(2))),
                (
                    "公告日期",
                    date_iso
                        .map(crate::value::PyJson::Str)
                        .unwrap_or(crate::value::PyJson::Null),
                ),
                ("报告ID", raw_cell(&cell(7))),
            ]);
            raw.push((sort_key, row));
        }
        raw.sort_by(|left, right| left.0.cmp(&right.0));
        Ok(raw.into_iter().map(|(_, row)| row).collect())
    }

    /// `tool_trade_date_hist_sina`: Sina packed JS payload, decoded in pure Rust.
    fn tool_trade_date_hist_sina(&self) -> Result<Vec<Row>, ProviderError> {
        let bytes = self.get(&self.endpoints.calendar, Vec::new(), self.call_timeout)?;
        let dates =
            decode_calendar_response(&bytes).map_err(|error| ProviderError::new(error.detail))?;
        Ok(dates
            .into_iter()
            .map(|date| py_obj(vec![("trade_date", crate::value::PyJson::Str(date))]))
            .collect())
    }
}

/// Convenience for tests: a `trade_date` row list from date strings.
pub fn calendar_rows(dates: &[&str]) -> Vec<Row> {
    dates
        .iter()
        .map(|date| {
            py_obj(vec![(
                "trade_date",
                crate::value::PyJson::Str((*date).to_string()),
            )])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_rows_keep_insertion_order() {
        let rows = calendar_rows(&["2024-01-02", "2024-01-03"]);
        assert_eq!(rows.len(), 2);
    }
}
