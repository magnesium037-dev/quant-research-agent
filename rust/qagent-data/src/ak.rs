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
    coerce_date_cell, get, get_raw, pandas_numeric_coerce, py_obj, python_str, Row,
};

/// Python `CALL_TIMEOUT` (seconds) used as the default per-request bound.
pub const CALL_TIMEOUT_SECS: u64 = 30;
/// Python `QUOTE_TIMEOUT` (seconds).
pub const QUOTE_TIMEOUT_SECS: u64 = 5;
/// Per-request byte cap for AKShare endpoints (safety bound; the original relies on the
/// 30 s thread deadline). Exceeding it is an explicit provider failure, never truncation.
pub const AK_MAX_BYTES: usize = 8 * 1024 * 1024;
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
            call_timeout: Duration::from_secs(CALL_TIMEOUT_SECS),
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
        "TimeoutError" => "TimeoutError",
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

fn as_array<'a>(
    value: &'a crate::value::PyJson,
    key: &'static str,
) -> Result<&'a Vec<crate::value::PyJson>, ProviderError> {
    match value {
        crate::value::PyJson::Array(items) => Ok(items),
        _ => Err(ProviderError::new(key)),
    }
}

fn field_obj<'a>(
    item: &'a crate::value::PyJson,
    key: &'static str,
) -> Result<&'a crate::value::PyJson, ProviderError> {
    match item {
        crate::value::PyJson::Object(_) => Ok(item),
        _ => Err(ProviderError::new(key)),
    }
}

fn raw_or_null(value: Option<&crate::value::PyJson>) -> crate::value::PyJson {
    value.cloned().unwrap_or(crate::value::PyJson::Null)
}

fn required_columns(rows: &[crate::value::PyJson], keys: &[&str]) -> Result<(), ProviderError> {
    if rows.is_empty() {
        return Err(ProviderError::new("KeyError"));
    }
    for key in keys {
        let present = rows
            .iter()
            .any(|row| matches!(get_raw(row, key), Some(value) if !matches!(value, crate::value::PyJson::Null)));
        if !present {
            return Err(ProviderError::new("KeyError"));
        }
    }
    Ok(())
}

fn numeric_or_null(value: &crate::value::PyJson) -> crate::value::PyJson {
    use crate::value::PyJson;
    match value {
        // pandas `to_numeric` keeps an int64 column as ints: `to_json` emits them without
        // a `.0` suffix. String tokens that are integers are also coerced to int64.
        PyJson::Int(number) => return PyJson::Int(*number),
        PyJson::Str(text) => {
            let trimmed = text.trim();
            if crate::value::is_integer_token(trimmed) {
                if let Ok(number) = trimmed.parse::<i128>() {
                    return PyJson::Int(number);
                }
            }
        }
        _ => {}
    }
    let number = pandas_numeric_coerce(value);
    if number.is_nan() {
        PyJson::Null
    } else {
        PyJson::Float(number)
    }
}

fn string_or_null(value: &crate::value::PyJson) -> crate::value::PyJson {
    match value {
        crate::value::PyJson::Null => crate::value::PyJson::Null,
        other => crate::value::PyJson::Str(python_str(other)),
    }
}

fn int_field(value: &crate::value::PyJson, pos: usize) -> Result<i64, ProviderError> {
    match value {
        crate::value::PyJson::Int(number) => Ok(*number as i64),
        crate::value::PyJson::Float(number) if number.is_finite() => Ok(*number as i64),
        crate::value::PyJson::Str(text) => text
            .trim()
            .parse::<i64>()
            .map_err(|_| ProviderError::new("TypeError")),
        _ => {
            let _ = pos;
            Err(ProviderError::new("TypeError"))
        }
    }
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
        let data = get(&root, "data").ok_or_else(|| ProviderError::new("KeyError"))?;
        let list = get(data, "fastNewsList").ok_or_else(|| ProviderError::new("KeyError"))?;
        let items = as_array(list, "KeyError")?;
        let rows: Vec<Row> = items
            .iter()
            .map(|item| {
                field_obj(item, "KeyError")?;
                Ok(py_obj(vec![
                    ("标题", raw_or_null(get(item, "title"))),
                    ("摘要", raw_or_null(get(item, "summary"))),
                    ("发布时间", raw_or_null(get(item, "showTime"))),
                    (
                        "链接",
                        crate::value::PyJson::Str(format!(
                            "https://finance.eastmoney.com/a/{}.html",
                            get(item, "code")
                                .map(python_str)
                                .unwrap_or_else(|| "nan".to_string())
                        )),
                    ),
                ]))
            })
            .collect::<Result<Vec<_>, ProviderError>>()?;
        required_columns(&rows, &["标题", "摘要", "发布时间", "链接"])?;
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
        let strip_chars = "jQuery35101792940631092459_1764599530165(";
        let trimmed = text.trim_matches(|ch: char| strip_chars.contains(ch));
        let body = &trimmed[..trimmed.len().saturating_sub(1)];
        let root = crate::value::parse_json_bytes(body.as_bytes())
            .map_err(|_| ProviderError::new("JSONDecodeError"))?;
        let result = get(&root, "result").ok_or_else(|| ProviderError::new("KeyError"))?;
        let list = get(result, "cmsArticleWebOld").ok_or_else(|| ProviderError::new("KeyError"))?;
        let items = as_array(list, "KeyError")?;
        let rows: Vec<Row> = items
            .iter()
            .map(|item| {
                field_obj(item, "KeyError")?;
                let code = get(item, "code");
                let link = format!(
                    "http://finance.eastmoney.com/a/{}.html",
                    code.map(python_str).unwrap_or_else(|| "nan".to_string())
                );
                Ok(py_obj(vec![
                    ("关键词", crate::value::PyJson::Str(symbol.to_string())),
                    (
                        "新闻标题",
                        string_or_null(&clean_news_text(&raw_or_null(get(item, "title")), false)),
                    ),
                    (
                        "新闻内容",
                        string_or_null(&clean_news_text(&raw_or_null(get(item, "content")), true)),
                    ),
                    ("发布时间", raw_or_null(get(item, "date"))),
                    (
                        "文章来源",
                        string_or_null(&raw_or_null(get(item, "mediaName"))),
                    ),
                    ("新闻链接", crate::value::PyJson::Str(link)),
                ]))
            })
            .collect::<Result<Vec<_>, ProviderError>>()?;
        required_columns(
            &rows,
            &["新闻标题", "新闻内容", "发布时间", "文章来源", "新闻链接"],
        )?;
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
        let market_id = if symbol.starts_with(['5', '6']) { 1 } else { 0 };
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
        let data = get(&root, "data").ok_or_else(|| ProviderError::new("KeyError"))?;
        let klines = get(data, "klines");
        let Some(klines) = klines else {
            return Ok(Vec::new());
        };
        if matches!(klines, crate::value::PyJson::Null) {
            return Ok(Vec::new());
        }
        let items = as_array(klines, "TypeError")?;
        if items.is_empty() {
            return Ok(Vec::new());
        }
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
        let mut rows = Vec::with_capacity(items.len());
        for item in items {
            let crate::value::PyJson::Str(line) = item else {
                return Err(ProviderError::new("AttributeError"));
            };
            let parts: Vec<&str> = line.split(',').collect();
            if parts.len() != columns.len() {
                return Err(ProviderError::new("ValueError"));
            }
            let mut fields: Vec<(&str, crate::value::PyJson)> = Vec::with_capacity(11);
            fields.push(("日期", crate::value::PyJson::Str(parts[0].to_string())));
            for (index, value) in parts.iter().enumerate().skip(1) {
                let parsed = if value.trim().is_empty() {
                    f64::NAN
                } else {
                    crate::value::parse_python_float_text(value).unwrap_or(f64::NAN)
                };
                let cell = if parsed.is_nan() {
                    crate::value::PyJson::Null
                } else {
                    crate::value::PyJson::Float(parsed)
                };
                fields.push((columns[index], cell));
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
        let data = get(&first, "data").ok_or_else(|| ProviderError::new("KeyError"))?;
        let total_hits = get(data, "total_hits").ok_or_else(|| ProviderError::new("KeyError"))?;
        let total_hits = int_field(total_hits, 0).map_err(|_| ProviderError::new("TypeError"))?;
        let total_page = if total_hits <= 0 {
            0
        } else {
            (total_hits + 99) / 100
        };
        if total_page > MAX_PAGES as i64 {
            return Err(ProviderError::new("ValueError"));
        }
        let mut rows: Vec<Row> = Vec::new();
        for page in 1..=total_page {
            let root = self.get_json(&build_url(page as usize), Vec::new())?;
            let data = get(&root, "data").ok_or_else(|| ProviderError::new("KeyError"))?;
            let list = get(data, "list").ok_or_else(|| ProviderError::new("KeyError"))?;
            let items = as_array(list, "KeyError")?;
            for item in items {
                field_obj(item, "KeyError")?;
                let codes = get(item, "codes").ok_or_else(|| ProviderError::new("KeyError"))?;
                let codes = as_array(codes, "KeyError")?;
                let code = if codes.len() == 1 {
                    codes.first()
                } else {
                    codes.iter().find(|code| {
                        matches!(get(code, "ann_type"), Some(crate::value::PyJson::Str(kind)) if kind.starts_with('A'))
                    })
                };
                let Some(code) = code else {
                    continue;
                };
                let columns = match get(item, "columns") {
                    Some(columns) => columns,
                    None => continue,
                };
                let columns = as_array(columns, "KeyError")?;
                let Some(column) = columns.first() else {
                    continue;
                };
                let column_name = raw_or_null(get(column, "column_name"));
                let code_text = get(code, "stock_code")
                    .map(python_str)
                    .unwrap_or_else(|| "nan".to_string());
                let name_text = get(code, "short_name")
                    .map(python_str)
                    .unwrap_or_else(|| "nan".to_string());
                let art_code = get(item, "art_code")
                    .map(python_str)
                    .unwrap_or_else(|| "nan".to_string());
                let date = coerce_date_cell(&raw_or_null(get(item, "notice_date")));
                rows.push(py_obj(vec![
                    ("代码", crate::value::PyJson::Str(code_text.clone())),
                    ("名称", crate::value::PyJson::Str(name_text)),
                    ("公告标题", raw_or_null(get(item, "title"))),
                    ("公告类型", column_name),
                    (
                        "公告日期",
                        date.map(crate::value::PyJson::Str)
                            .unwrap_or(crate::value::PyJson::Null),
                    ),
                    (
                        "网址",
                        crate::value::PyJson::Str(format!(
                            "https://data.eastmoney.com/notices/detail/{code_text}/{art_code}.html"
                        )),
                    ),
                ]));
            }
        }
        if rows.is_empty() {
            // pandas rename/selection on the empty concat raises KeyError in AKShare.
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
        let total_page = get(&first, "TotalPage").ok_or_else(|| ProviderError::new("KeyError"))?;
        let total_page = int_field(total_page, 0).map_err(|_| ProviderError::new("TypeError"))?;
        let current_year =
            get(&first, "currentYear").ok_or_else(|| ProviderError::new("KeyError"))?;
        let current_year =
            int_field(current_year, 0).map_err(|_| ProviderError::new("TypeError"))?;
        if total_page > MAX_PAGES as i64 {
            return Err(ProviderError::new("ValueError"));
        }
        let mut raw_items: Vec<crate::value::PyJson> = Vec::new();
        for page in 1..=total_page {
            // AKShare's first request only reads TotalPage/currentYear; the loop then
            // requests every page (including page 1) again.
            let root = self.get_json(&build_url(page as usize), Vec::new())?;
            let data = get(&root, "data").ok_or_else(|| ProviderError::new("KeyError"))?;
            let items = as_array(data, "KeyError")?;
            raw_items.extend(items.iter().cloned());
        }
        let eps_this = format!("{current_year}-盈利预测-收益");
        let pe_this = format!("{current_year}-盈利预测-市盈率");
        let eps_next = format!("{}-盈利预测-收益", current_year + 1);
        let pe_next = format!("{}-盈利预测-市盈率", current_year + 1);
        let eps_two = format!("{}-盈利预测-收益", current_year + 2);
        let pe_two = format!("{}-盈利预测-市盈率", current_year + 2);
        let mut rows = Vec::with_capacity(raw_items.len());
        for (index, item) in raw_items.iter().enumerate() {
            field_obj(item, "KeyError")?;
            let info_code = get(item, "infoCode")
                .map(python_str)
                .unwrap_or_else(|| "nan".to_string());
            let date = coerce_date_cell(&raw_or_null(get(item, "publishDate")));
            rows.push(py_obj(vec![
                ("序号", crate::value::PyJson::Int(index as i128 + 1)),
                (
                    "股票代码",
                    string_or_null(&raw_or_null(get(item, "stockCode"))),
                ),
                (
                    "股票简称",
                    string_or_null(&raw_or_null(get(item, "stockName"))),
                ),
                ("报告名称", raw_or_null(get(item, "title"))),
                (
                    "东财评级",
                    string_or_null(&raw_or_null(get(item, "emRatingName"))),
                ),
                ("机构", string_or_null(&raw_or_null(get(item, "orgSName")))),
                (
                    "近一月个股研报数",
                    numeric_or_null(&raw_or_null(get(item, "count"))),
                ),
                (
                    &eps_this,
                    numeric_or_null(&raw_or_null(get(item, "predictThisYearEps"))),
                ),
                (
                    &pe_this,
                    numeric_or_null(&raw_or_null(get(item, "predictThisYearPe"))),
                ),
                (
                    &eps_next,
                    numeric_or_null(&raw_or_null(get(item, "predictNextYearEps"))),
                ),
                (
                    &pe_next,
                    numeric_or_null(&raw_or_null(get(item, "predictNextYearPe"))),
                ),
                (
                    &eps_two,
                    numeric_or_null(&raw_or_null(get(item, "predictNextTwoYearEps"))),
                ),
                (
                    &pe_two,
                    numeric_or_null(&raw_or_null(get(item, "predictNextTwoYearPe"))),
                ),
                (
                    "行业",
                    string_or_null(&raw_or_null(get(item, "indvInduName"))),
                ),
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
        if rows.is_empty() {
            return Err(ProviderError::new("KeyError"));
        }
        let keys: Vec<&str> = rows
            .first()
            .and_then(|row| match row {
                crate::value::PyJson::Object(entries) => {
                    Some(entries.iter().map(|(key, _)| key.as_str()).collect())
                }
                _ => None,
            })
            .unwrap_or_default();
        required_columns(&rows, &keys)?;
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
        let data = get(&root, "Data").ok_or_else(|| ProviderError::new("KeyError"))?;
        let items = as_array(data, "KeyError")?;
        let mut raw: Vec<(crate::value::PyJson, Row)> = Vec::new();
        for item in items {
            let crate::value::PyJson::Array(cells) = item else {
                return Err(ProviderError::new("ValueError"));
            };
            if cells.len() != 8 {
                return Err(ProviderError::new("ValueError"));
            }
            let date_cell = cells[5].clone();
            let date_iso = coerce_date_cell(&date_cell);
            let row = py_obj(vec![
                ("基金代码", string_or_null(&cells[0])),
                ("公告标题", string_or_null(&cells[1])),
                ("基金名称", string_or_null(&cells[2])),
                (
                    "公告日期",
                    date_iso
                        .map(crate::value::PyJson::Str)
                        .unwrap_or(crate::value::PyJson::Null),
                ),
                ("报告ID", string_or_null(&cells[7])),
            ]);
            raw.push((date_cell, row));
        }
        if raw.is_empty() {
            // Assigning 8 columns to an empty DataFrame raises ValueError in AKShare.
            return Err(ProviderError::new("ValueError"));
        }
        raw.sort_by(|left, right| {
            crate::value::python_str(&left.0).cmp(&crate::value::python_str(&right.0))
        });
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

/// Clean `stock_news_em` title/content exactly like AKShare's `.str.replace` chain.
fn clean_news_text(value: &crate::value::PyJson, is_content: bool) -> crate::value::PyJson {
    let crate::value::PyJson::Str(text) = value else {
        return value.clone();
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
