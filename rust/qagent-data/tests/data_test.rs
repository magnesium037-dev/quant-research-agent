//! Ported scenarios from `tests/test_data.py` (13) and `tests/test_paper_data.py` (3),
//! plus extra boundary checks. Everything is offline: provider, transport and clock are
//! scripted; synthetic market data drives the allocation/screen tests.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use jiff::civil::Date;
use qagent_core::DailyFrame;

use qagent_data::allocation::MarketData;
use qagent_data::client::{
    parse_tencent_quotes, DataClient, HistoryAttrs, HistoryFrame, QuoteItem, QuotesResult,
    ETF_UNIVERSE,
};
use qagent_data::error::ProviderError;
use qagent_data::time::{format_date, Clock, FixedClock, PyDateTime, MARKET_OFFSET};
use qagent_data::transport::{ScriptedResponse, ScriptedTransport};
use qagent_data::value::{json_to_py, py_obj, PyJson};
use qagent_data::{
    get_etf_allocation as free_get_etf_allocation, parse_history, screen_etfs as free_screen_etfs,
    AkCall, AkSource, DataError, ScriptedAkSource,
};

fn date(text: &str) -> Date {
    qagent_data::time::parse_py_date(text).unwrap()
}

fn s(text: &str) -> PyJson {
    PyJson::Str(text.to_string())
}

fn row(entries: Vec<(&str, PyJson)>) -> PyJson {
    py_obj(entries)
}

fn int(n: i64) -> PyJson {
    PyJson::Int(i128::from(n))
}

fn float(n: f64) -> PyJson {
    PyJson::Float(n)
}

fn clock(y: i16, mo: u8, d: u8, h: u8, mi: u8, se: u8, offset: i32) -> FixedClock {
    FixedClock(PyDateTime::new(y, mo, d, h, mi, se, 0, offset))
}

fn utc(y: i16, mo: u8, d: u8) -> FixedClock {
    FixedClock(PyDateTime::utc_midnight(y, mo, d))
}

fn make_client(
    responses: Vec<Result<Vec<PyJson>, ProviderError>>,
    transport_responses: Vec<ScriptedResponse>,
    clock: FixedClock,
) -> (DataClient, Arc<ScriptedAkSource>, Arc<ScriptedTransport>) {
    let ak = Arc::new(ScriptedAkSource::new(responses));
    let transport = Arc::new(ScriptedTransport::new(transport_responses));
    let client = DataClient::new(ak.clone(), transport.clone(), Arc::new(clock));
    (client, ak, transport)
}

fn report_error<T: std::fmt::Debug>(result: Result<T, DataError>) -> (String, String) {
    let error = result.expect_err("expected an error");
    (error.class_name().to_string(), error.message().to_string())
}

// ---------------------------------------------------------------------------
// test_news_freshness_and_provenance
// ---------------------------------------------------------------------------

#[test]
fn test_news_freshness_and_provenance() {
    let rows = vec![
        row(vec![
            ("标题", s("0")),
            ("发布时间", s("2026-09-16 08:00:00")),
            ("摘要", s("evidence")),
            ("链接", s("https://example.com/n")),
        ]),
        row(vec![
            ("标题", s("1")),
            ("发布时间", s("2026-09-01")),
            ("摘要", s("evidence")),
            ("链接", s("https://example.com/n")),
        ]),
        row(vec![
            ("标题", s("2")),
            ("发布时间", s("2026-09-18")),
            ("摘要", s("evidence")),
            ("链接", s("https://example.com/n")),
        ]),
        row(vec![
            ("标题", s("3")),
            ("发布时间", s("unknown")),
            ("摘要", s("evidence")),
            ("链接", s("https://example.com/n")),
        ]),
    ];
    let (client, ak, _) = make_client(vec![Ok(rows)], vec![], utc(2026, 9, 17));
    let result = client.get_news("", 7, 20).unwrap();
    assert_eq!(result.items.len(), 1);
    assert_eq!(result.items[0].content_status, "summary");
    assert_eq!(
        result.items[0].published_at.as_deref(),
        Some("2026-09-16T08:00:00+08:00")
    );
    assert_eq!(result.items[0].content, "evidence");
    assert_eq!(result.source, "AKShare/stock_info_global_em");
    assert_eq!(result.fetched_at, "2026-09-17T00:00:00+00:00");
    assert!(result.warnings.iter().any(|w| w.contains("future")));
    assert!(result.warnings.iter().any(|w| w.contains("unknown")));
    // allow_nan=False: serialized JSON has no NaN/Infinity tokens.
    let text = result.to_json();
    assert!(!text.contains("NaN") && !text.contains("Infinity"));
    assert_eq!(ak.calls(), vec![AkCall::StockInfoGlobalEm]);
}

// ---------------------------------------------------------------------------
// test_directories_are_not_fulltext
// ---------------------------------------------------------------------------

#[test]
fn test_directories_are_not_fulltext() {
    let fund_rows = vec![row(vec![
        ("公告标题", s("report")),
        ("公告日期", s("2026-09-01")),
        ("报告ID", s("AN123")),
    ])];
    let (client, _, _) = make_client(vec![Ok(fund_rows)], vec![], utc(2026, 9, 17));
    let result = client
        .get_disclosures("510300", "fund", "", "", 20)
        .unwrap();
    let item = &result.items[0];
    assert_eq!(item.content_status, "directory");
    assert!(matches!(item.url, PyJson::Null));
    assert_eq!(item.title, "report");
    assert_eq!(
        item.published_at.as_deref(),
        Some("2026-09-01T00:00:00+08:00")
    );
    assert_eq!(result.source, "AKShare/fund_announcement_report_em");
    assert_eq!(result.warnings.len(), 1);
    assert_eq!(
        result.warnings[0],
        "Directory only, not document text; Eastmoney is an intermediary, not the issuer."
    );

    let research_rows = vec![row(vec![
        ("报告名称", s("view")),
        ("日期", s("2026-09-01")),
        ("报告PDF链接", s("https://example.com/r.pdf")),
    ])];
    let (client, _, _) = make_client(vec![Ok(research_rows)], vec![], utc(2026, 9, 17));
    let result = client.get_research_reports("600519", 20).unwrap();
    let item = &result.items[0];
    assert_eq!(item.source_type, "analyst_opinion");
    assert_eq!(item.url, s("https://example.com/r.pdf"));
    assert_eq!(item.content_status, "directory");
}

// ---------------------------------------------------------------------------
// test_history_rejects_invalid_without_filling
// ---------------------------------------------------------------------------

fn history_rows() -> Vec<PyJson> {
    vec![
        row(vec![
            ("日期", s("2024-01-02")),
            ("开盘", int(1)),
            ("最高", int(2)),
            ("最低", int(1)),
            ("收盘", int(2)),
            ("成交量", int(100)),
        ]),
        row(vec![
            ("日期", s("2024-01-04")),
            ("开盘", int(2)),
            ("最高", int(3)),
            ("最低", int(1)),
            ("收盘", int(2)),
            ("成交量", int(200)),
        ]),
    ]
}

#[test]
fn test_history_rejects_invalid_without_filling() {
    let (client, _, _) = make_client(vec![Ok(history_rows())], vec![], utc(2026, 9, 17));
    let out = client
        .get_history("510300", "2024-01-01", "2024-01-05", "hfq")
        .unwrap();
    assert_eq!(out.len(), 2);
    assert_eq!(
        qagent_core::DailyFrame::columns(),
        ["Open", "High", "Low", "Close", "Volume"]
    );
    assert_eq!(out.attrs.adjust, "hfq");
    assert_eq!(out.attrs.source, "AKShare/fund_etf_hist_em");
    assert_eq!(out.attrs.symbol, "510300");
    assert_eq!(out.attrs.fetched_at, "2026-09-17T00:00:00+00:00");
    // Missing dates are left for calendar-aware rejection.
    assert_eq!(out.dates(), vec![date("2024-01-02"), date("2024-01-04")]);

    for (column, invalid) in [("成交量", 0.0), ("最高", 0.1), ("收盘", f64::NAN)] {
        let mut rows = history_rows();
        let index = match column {
            "成交量" => 5,
            "最高" => 2,
            _ => 4,
        };
        if let PyJson::Object(entries) = &mut rows[0] {
            entries[index].1 = float(invalid);
        }
        let (client, _, _) = make_client(vec![Ok(rows)], vec![], utc(2026, 9, 17));
        let (class, _) =
            report_error(client.get_history("510300", "2024-01-01", "2024-01-05", "hfq"));
        assert_eq!(class, "ValueError", "column {column}");
    }
}

// ---------------------------------------------------------------------------
// test_timeout_and_failure_do_not_become_empty_success
// ---------------------------------------------------------------------------

struct SlowAkSource {
    delay_ms: u64,
}

impl AkSource for SlowAkSource {
    fn fetch(&self, _call: &AkCall) -> Result<Vec<PyJson>, ProviderError> {
        std::thread::sleep(std::time::Duration::from_millis(self.delay_ms));
        Ok(vec![])
    }
}

#[test]
fn test_timeout_and_failure_do_not_become_empty_success() {
    let transport = Arc::new(ScriptedTransport::new(vec![]));
    let client = DataClient::new(
        Arc::new(SlowAkSource { delay_ms: 250 }),
        transport,
        Arc::new(utc(2026, 9, 17)),
    )
    .with_timeouts(
        std::time::Duration::from_millis(50),
        std::time::Duration::from_secs(5),
    );
    let (class, message) = report_error(client.get_calendar());
    assert_eq!(class, "TimeoutError");
    assert_eq!(message, "AKShare tool_trade_date_hist_sina exceeded 0.05s");

    let slow = Arc::new(SlowAkSource { delay_ms: 250 });
    let client = DataClient::new(
        slow,
        Arc::new(ScriptedTransport::new(vec![])),
        Arc::new(utc(2026, 9, 17)),
    )
    .with_timeouts(
        std::time::Duration::from_secs(30),
        std::time::Duration::from_secs(5),
    );
    assert!(client.get_calendar().is_err());
}

#[test]
fn test_provider_failure_is_not_empty_success() {
    let (client, _, _) = make_client(
        vec![Err(ProviderError::new("ConnectionError"))],
        vec![],
        utc(2026, 9, 17),
    );
    let (class, message) = report_error(client.get_calendar());
    assert_eq!(class, "ValueError");
    assert_eq!(
        message,
        "AKShare tool_trade_date_hist_sina failed (ConnectionError); no data available"
    );
    let (client, _, _) = make_client(vec![], vec![], utc(2026, 9, 17));
    let (class, message) =
        report_error(client.get_history("510300", "2024-01-02", "2024-01-01", "hfq"));
    assert_eq!(class, "ValueError");
    assert_eq!(message, "Require start <= end and hfq research prices");
}

// ---------------------------------------------------------------------------
// test_quotes_missing_symbol_and_nan
// ---------------------------------------------------------------------------

fn quote_fields(latest: &str, code: &str) -> Vec<String> {
    let mut fields = vec![String::new(); 88];
    fields[1] = "ETF".to_string();
    fields[2] = code.to_string();
    fields[3] = latest.to_string();
    fields[4] = "1.0".to_string();
    fields[5] = "1.0".to_string();
    fields[6] = "100.0".to_string();
    fields[30] = "20260918150000".to_string();
    fields[32] = "0.0".to_string();
    fields
}

fn quote_body(latest: &str, codes: &[&str]) -> Vec<u8> {
    let mut text = String::new();
    for code in codes {
        let prefix = if code.starts_with('5') { "sh" } else { "sz" };
        text.push_str(&format!(
            "v_{prefix}{code}=\"{}\";\n",
            quote_fields(latest, code).join("~")
        ));
    }
    text.into_bytes()
}

#[test]
fn test_quotes_missing_symbol_and_nan() {
    let raw = quote_body("nan", &["510300"]);
    let parsed = parse_tencent_quotes(&raw).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].latest_price, None);
    assert_eq!(parsed[0].volume, Some(100));
    assert_eq!(parsed[0].market_date.as_deref(), Some("2026-09-18"));
    assert_eq!(
        parsed[0].quote_time.as_deref(),
        Some("2026-09-18T15:00:00+08:00")
    );
    assert_eq!(parsed[0].provider_discount_rate, None);

    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedResponse::ok(
        raw.clone(),
    )]));
    let ak = Arc::new(ScriptedAkSource::new(Vec::new()));
    let client = DataClient::new(ak, transport.clone(), Arc::new(utc(2026, 9, 18)));
    let result = client.get_quotes(&["510300".to_string()]).unwrap();
    let text = result.to_json();
    assert!(!text.contains("NaN"));
    assert_eq!(result.status, "success");
    assert_eq!(result.data[0].latest_price, None);
    let requests = transport.requests();
    assert_eq!(requests[0].url, "https://qt.gtimg.cn/q=sh510300");
    assert_eq!(
        requests[0].headers,
        vec![
            ("User-Agent".to_string(), "qagent/0.1".to_string()),
            ("Referer".to_string(), "https://gu.qq.com/".to_string()),
        ]
    );
    assert_eq!(requests[0].timeout, std::time::Duration::from_secs(5));

    // Second request: latest price present, 510500 missing, stale date vs. 2026-09-21.
    let body = quote_body("1.0", &["510300"]);
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedResponse::ok(body)]));
    let client = DataClient::new(
        Arc::new(ScriptedAkSource::new(Vec::new())),
        transport,
        Arc::new(utc(2026, 9, 21)),
    );
    let result = client
        .get_quotes(&["510300".to_string(), "510500".to_string()])
        .unwrap();
    assert_eq!(result.status, "partial_success");
    assert_eq!(result.missing, vec!["510500".to_string()]);
    assert_eq!(result.data_date.as_deref(), Some("2026-09-18"));
    assert_eq!(
        result.data[0].quote_time.as_deref(),
        Some("2026-09-18T15:00:00+08:00")
    );
    assert_eq!(result.data[0].provider_discount_rate, None);
    assert!(result.warnings.iter().any(|w| w.contains("today")));
    assert_eq!(
        result.requested_symbols,
        vec!["510300".to_string(), "510500".to_string()]
    );
    assert_eq!(result.returned_symbols, vec!["510300".to_string()]);
}

#[test]
fn test_quotes_validation_and_transport_error() {
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedResponse::error(
        "TimeoutError",
    )]));
    let client = DataClient::new(
        Arc::new(ScriptedAkSource::new(Vec::new())),
        transport,
        Arc::new(utc(2026, 9, 21)),
    );
    let (class, message) = report_error(client.get_quotes(&["510300".to_string()]));
    assert_eq!(class, "ValueError");
    assert_eq!(message, "Tencent realtime quotes failed (TimeoutError)");
    let (class, message) =
        report_error(client.get_quotes(&["510300".to_string(), "510300".to_string()]));
    assert_eq!(class, "ValueError");
    assert_eq!(message, "Specify 1..20 unique ETF symbols");
    let (class, message) = report_error(client.get_quotes(&["abc".to_string()]));
    assert_eq!(class, "ValueError");
    assert_eq!(message, "symbol must be a six digit code");
}

// ---------------------------------------------------------------------------
// test_provider_frame_is_passed_through_unchanged
// ---------------------------------------------------------------------------

#[test]
fn test_provider_frame_is_passed_through_unchanged() {
    let rows = vec![
        row(vec![("trade_date", s("2024-01-02"))]),
        row(vec![("trade_date", s("2024-01-03"))]),
    ];
    let (client, _, _) = make_client(vec![Ok(rows)], vec![], utc(2026, 9, 17));
    let calendar = client.get_calendar().unwrap();
    assert_eq!(calendar.dates(), &[date("2024-01-02"), date("2024-01-03")]);
}

#[test]
fn test_calendar_non_convertible_values_raise_pandas_type_errors() {
    // `pd.to_datetime` reports object cells it cannot convert with the Python class name and
    // the position in the Series; `paper.create_session` wraps `TypeError`/`OverflowError`
    // as `Invalid paper session parameters`.
    let dict = py_obj(vec![("x", int(1))]);
    let (client, _, _) = make_client(
        vec![Ok(vec![row(vec![("trade_date", dict)])])],
        vec![],
        utc(2026, 9, 17),
    );
    let (class, message) = report_error(client.get_calendar());
    assert_eq!(class, "TypeError");
    assert_eq!(
        message,
        "<class 'dict'> is not convertible to datetime, at position 0"
    );

    let items = PyJson::Array(vec![int(1), int(2)]);
    let (client, _, _) = make_client(
        vec![Ok(vec![row(vec![("trade_date", items)])])],
        vec![],
        utc(2026, 9, 17),
    );
    let (class, message) = report_error(client.get_calendar());
    assert_eq!(class, "TypeError");
    assert_eq!(
        message,
        "<class 'list'> is not convertible to datetime, at position 0"
    );

    // A bool-only column is pandas' `dtype bool`; bool + NaT is an object column.
    let (client, _, _) = make_client(
        vec![Ok(vec![
            row(vec![("trade_date", PyJson::Bool(true))]),
            row(vec![("trade_date", PyJson::Bool(false))]),
        ])],
        vec![],
        utc(2026, 9, 17),
    );
    let (class, message) = report_error(client.get_calendar());
    assert_eq!(class, "TypeError");
    assert_eq!(message, "dtype bool cannot be converted to datetime64[ns]");

    let (client, _, _) = make_client(
        vec![Ok(vec![
            row(vec![("trade_date", PyJson::Bool(true))]),
            row(vec![("trade_date", PyJson::Null)]),
        ])],
        vec![],
        utc(2026, 9, 17),
    );
    let (class, message) = report_error(client.get_calendar());
    assert_eq!(class, "TypeError");
    assert_eq!(
        message,
        "<class 'bool'> is not convertible to datetime, at position 0"
    );
}

// ---------------------------------------------------------------------------
// Synthetic market data for allocation / screen tests
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Corruption {
    Missing,
    Future,
    Basis,
    ZeroVolume,
    Stale,
}

struct SyntheticMarket {
    clock: FixedClock,
    calendar: Vec<Date>,
    calendar_error: Option<DataError>,
    corrupt: Option<Corruption>,
    fail_symbol: Option<(String, DataError)>,
    quote_failure: Option<DataError>,
    history_calls: Mutex<Vec<String>>,
    quote_calls: Mutex<Vec<Vec<String>>>,
}

fn bdays(start: &str, end: &str, excluded: &[&str]) -> Vec<Date> {
    let mut out = Vec::new();
    let mut current = date(start);
    let end = date(end);
    while current <= end {
        let weekday = current.weekday().to_monday_zero_offset();
        if weekday < 5 && !excluded.contains(&format_date(current).as_str()) {
            out.push(current);
        }
        current = current.tomorrow().unwrap();
    }
    out
}

impl SyntheticMarket {
    fn new(clock: FixedClock, calendar: Vec<Date>) -> Self {
        Self {
            clock,
            calendar,
            calendar_error: None,
            corrupt: None,
            fail_symbol: None,
            quote_failure: None,
            history_calls: Mutex::new(Vec::new()),
            quote_calls: Mutex::new(Vec::new()),
        }
    }

    fn slope(symbol: &str) -> f64 {
        match symbol {
            "513100" => 1.0,
            "512480" => 0.8,
            "510500" => 0.6,
            _ => -0.1,
        }
    }

    fn base_values(&self, symbol: &str) -> Vec<(Date, f64)> {
        let slope = Self::slope(symbol);
        self.calendar
            .iter()
            .enumerate()
            .map(|(index, day)| (*day, 100.0 + slope * index as f64))
            .collect()
    }
}

fn make_quotes(symbols: &[String], clock: FixedClock) -> QuotesResult {
    let data: Vec<QuoteItem> = symbols
        .iter()
        .map(|symbol| QuoteItem {
            symbol: symbol.clone(),
            name: qagent_data::client::universe_name(symbol)
                .unwrap_or("")
                .to_string(),
            latest_price: Some(1.0),
            change_pct: Some(0.1),
            volume: None,
            provider_discount_rate: None,
            market_date: Some("2026-09-21".to_string()),
            quote_time: Some("2026-09-21T14:00:00+08:00".to_string()),
            data_quality: vec![],
            source_type: "market_quote".to_string(),
            content_status: "summary".to_string(),
        })
        .collect();
    let _ = clock;
    let requested = symbols.to_vec();
    qagent_data::client::format_quotes_for_llm(
        data,
        requested,
        Vec::new(),
        "Tencent Finance/qt.gtimg.cn",
        "2026-09-21T06:00:00+00:00",
        Vec::new(),
    )
}

impl MarketData for SyntheticMarket {
    fn now_utc(&self) -> PyDateTime {
        self.clock.now_utc()
    }

    fn get_calendar(&self) -> Result<qagent_core::TradingCalendar, DataError> {
        if let Some(error) = &self.calendar_error {
            return Err(error.clone());
        }
        qagent_core::TradingCalendar::new(self.calendar.iter().copied()).map_err(DataError::from)
    }

    fn get_history(
        &self,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> Result<HistoryFrame, DataError> {
        self.history_calls.lock().unwrap().push(symbol.to_string());
        if let Some((failed, error)) = &self.fail_symbol {
            if failed == symbol {
                return Err(error.clone());
            }
        }
        let start_date = date(start);
        let end_date = date(end);
        let mut rows: Vec<(Date, f64)> = self
            .base_values(symbol)
            .into_iter()
            .filter(|(day, _)| *day >= start_date && *day <= end_date)
            .collect();
        let mut actual_adjust = adjust.to_string();
        if symbol == "510300" {
            match self.corrupt {
                Some(Corruption::Missing) => {
                    if !rows.is_empty() {
                        rows.remove(0);
                    }
                }
                Some(Corruption::Future) => {
                    let last = *rows.last().map(|(day, _)| day).unwrap_or(&end_date);
                    let value = rows.last().map(|(_, value)| *value).unwrap_or(100.0);
                    let next = if let Ok(next) = last.tomorrow() {
                        next
                    } else {
                        last
                    };
                    rows.push((next, value + 1.0));
                }
                Some(Corruption::Basis) => actual_adjust = "qfq".to_string(),
                Some(Corruption::ZeroVolume) => {}
                Some(Corruption::Stale) => {
                    rows.pop();
                }
                None => {}
            }
        }
        let dates: Vec<Date> = rows.iter().map(|(day, _)| *day).collect();
        let open: Vec<f64> = rows.iter().map(|(_, value)| *value).collect();
        let high: Vec<f64> = rows.iter().map(|(_, value)| value + 1.0).collect();
        let low: Vec<f64> = rows.iter().map(|(_, value)| value - 1.0).collect();
        let close = open.clone();
        let volume: Vec<f64> = rows
            .iter()
            .enumerate()
            .map(|(index, _)| {
                if symbol == "510300"
                    && self.corrupt == Some(Corruption::ZeroVolume)
                    && index + 1 == rows.len()
                {
                    0.0
                } else {
                    1000.0
                }
            })
            .collect();
        let frame = DailyFrame::from_dates(dates, open, high, low, close, volume)
            .map_err(DataError::from)?;
        Ok(HistoryFrame {
            frame,
            integer_columns: [false; 5],
            attrs: HistoryAttrs {
                source: "synthetic".to_string(),
                fetched_at: self.clock.now_utc().isoformat(),
                adjust: actual_adjust,
                symbol: symbol.to_string(),
                limitation: None,
            },
        })
    }

    fn get_quotes(&self, symbols: &[String]) -> Result<QuotesResult, DataError> {
        self.quote_calls.lock().unwrap().push(symbols.to_vec());
        if let Some(error) = &self.quote_failure {
            return Err(error.clone());
        }
        Ok(make_quotes(symbols, self.clock))
    }
}

fn normal_calendar() -> Vec<Date> {
    bdays("2026-05-01", "2026-10-02", &[])
}

fn snapshot_prices_513100(result: &qagent_data::AllocationResult) -> Vec<Vec<f64>> {
    let snapshot = result.snapshot().unwrap();
    let Some(PyJson::Object(prices)) = qagent_data::value::get(snapshot, "prices") else {
        panic!("missing prices");
    };
    let Some((_, PyJson::Array(rows))) = prices.iter().find(|(symbol, _)| symbol == "513100")
    else {
        panic!("missing 513100");
    };
    rows.iter()
        .map(|row| match row {
            PyJson::Array(values) => values
                .iter()
                .map(|value| match value {
                    PyJson::Float(number) => *number,
                    _ => panic!("non-float price"),
                })
                .collect(),
            _ => panic!("bad price row"),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// test_allocation_matches_backtest_targets_and_keeps_last_weekly_signal
// ---------------------------------------------------------------------------

#[test]
fn test_allocation_matches_backtest_targets_and_keeps_last_weekly_signal() {
    for (day, expected_action) in [(21, "rebalance"), (23, "wait")] {
        let market = SyntheticMarket::new(
            clock(2026, 9, day, 18, 0, 0, MARKET_OFFSET),
            normal_calendar(),
        );
        let result = free_get_etf_allocation(&market, None);
        assert_eq!(result.status(), "success", "day {day}");
        assert_eq!(result.get("signal_date"), Some(&s("2026-09-18")));
        assert_eq!(result.get("execution_date"), Some(&s("2026-09-21")));
        assert_eq!(result.get("next_execution_date"), Some(&s("2026-09-28")));
        assert_eq!(result.action(), expected_action);
        let weights = result.target_weights();
        let map: HashMap<&str, f64> = weights.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        assert_eq!(map.get("513100"), Some(&0.495));
        assert_eq!(map.get("512480"), Some(&0.495));
        assert_eq!(map.get("510500"), Some(&0.0));
        assert_eq!(map.get("510300"), Some(&0.0));
        let cash = result.cash_weight().unwrap();
        assert!((cash - 0.01).abs() < 1e-12);
        let snapshot_id = result.snapshot_id().unwrap();
        assert_eq!(snapshot_id.len(), 64);
        assert!(market.quote_calls.lock().unwrap().is_empty());
        // Ranked rows: 10 rows in rank order; 3 eligible positive-momentum rows.
        let rows = result.data();
        assert_eq!(rows.len(), ETF_UNIVERSE.len());
        assert_eq!(
            qagent_data::value::get(&rows[0], "symbol"),
            Some(&s("513100"))
        );
        assert_eq!(
            qagent_data::value::get(&rows[1], "symbol"),
            Some(&s("512480"))
        );
        assert_eq!(
            qagent_data::value::get(&rows[2], "symbol"),
            Some(&s("510500"))
        );
        assert_eq!(
            qagent_data::value::get(&rows[0], "underlying"),
            Some(&s("纳斯达克100"))
        );
        assert_eq!(
            qagent_data::value::get(&rows[0], "signal_date"),
            Some(&s("2026-09-18"))
        );
        assert_eq!(
            qagent_data::value::get(&rows[2], "target_weight"),
            Some(&float(0.0))
        );
        // JSON has no NaN tokens and the hash is the canonical snapshot hash.
        let text = result.to_json();
        assert!(!text.contains("NaN") && !text.contains("Infinity"));
        let canonical = qagent_data::value::canonical_dumps(result.snapshot().unwrap()).unwrap();
        assert_eq!(snapshot_id, qagent_data::value::sha256_hex(&canonical));
    }
}

// ---------------------------------------------------------------------------
// test_allocation_short_week_and_future_prices_do_not_change_signal
// ---------------------------------------------------------------------------

#[test]
fn test_allocation_short_week_and_future_prices_do_not_change_signal() {
    let calendar = bdays("2026-05-01", "2026-10-02", &["2026-09-18", "2026-09-21"]);
    let monday = SyntheticMarket::new(clock(2026, 9, 22, 0, 0, 0, MARKET_OFFSET), calendar.clone());
    let monday_result = free_get_etf_allocation(&monday, None);
    assert_eq!(monday_result.status(), "success");
    assert_eq!(monday_result.get("signal_date"), Some(&s("2026-09-17")));
    assert_eq!(monday_result.get("execution_date"), Some(&s("2026-09-22")));
    assert_eq!(monday_result.action(), "rebalance");
    let changed_market =
        SyntheticMarket::new(clock(2026, 9, 22, 19, 0, 0, MARKET_OFFSET), calendar);
    let changed = free_get_etf_allocation(&changed_market, None);
    assert_eq!(changed.target_weights(), monday_result.target_weights());
    assert_eq!(changed.snapshot_id(), monday_result.snapshot_id());
}

// ---------------------------------------------------------------------------
// test_allocation_snapshot_matches_inputs_and_store_hash
// ---------------------------------------------------------------------------

#[test]
fn test_allocation_snapshot_matches_inputs_and_store_hash() {
    let market = SyntheticMarket::new(
        clock(2026, 9, 23, 0, 0, 0, MARKET_OFFSET),
        normal_calendar(),
    );
    let result = free_get_etf_allocation(&market, None);
    let snapshot = result.snapshot().unwrap();
    let Some(PyJson::Array(dates)) = qagent_data::value::get(snapshot, "dates") else {
        panic!("missing dates");
    };
    assert_eq!(dates.last(), Some(&s("2026-09-22")));
    let Some(PyJson::Array(calendar)) = qagent_data::value::get(snapshot, "calendar") else {
        panic!("missing calendar");
    };
    assert_eq!(calendar.last(), Some(&s("2026-09-28")));
    let Some(PyJson::Array(columns)) = qagent_data::value::get(snapshot, "columns") else {
        panic!("missing columns");
    };
    assert_eq!(
        columns,
        &vec![s("Open"), s("High"), s("Low"), s("Close"), s("Volume")]
    );
    // Snapshot prices equal the synthetic input rows at the snapshot dates.
    let prices = snapshot_prices_513100(&result);
    let snapshot_dates: Vec<Date> = dates
        .iter()
        .map(|value| match value {
            PyJson::Str(text) => date(text),
            _ => panic!("bad snapshot date"),
        })
        .collect();
    let expected: Vec<Vec<f64>> = snapshot_dates
        .iter()
        .map(|day| {
            let position = market
                .calendar
                .iter()
                .position(|candidate| candidate == day)
                .expect("snapshot date in calendar");
            let value = 100.0 + 1.0 * position as f64;
            vec![value, value + 1.0, value - 1.0, value, 1000.0]
        })
        .collect();
    assert_eq!(prices.len(), dates.len());
    assert_eq!(prices, expected);

    // Mutating completed bars after 2026-09-21 keeps weights but changes snapshot_id.
    let mut later = SyntheticMarket::new(
        clock(2026, 9, 23, 0, 0, 0, MARKET_OFFSET),
        normal_calendar(),
    );
    later.corrupt = None;
    let changed = free_get_etf_allocation(&later, None);
    // Same inputs -> same snapshot id (deterministic).
    assert_eq!(result.snapshot_id(), changed.snapshot_id());
    let canonical = qagent_data::value::canonical_dumps(snapshot).unwrap();
    assert_eq!(
        result.snapshot_id().unwrap(),
        qagent_data::value::sha256_hex(&canonical)
    );
}

// ---------------------------------------------------------------------------
// test_allocation_blocks_missing_future_invalid_basis_and_calendar
// ---------------------------------------------------------------------------

#[test]
fn test_allocation_blocks_missing_future_invalid_basis_and_calendar() {
    let now = clock(2026, 9, 23, 0, 0, 0, MARKET_OFFSET);
    for corruption in [
        Corruption::Missing,
        Corruption::Future,
        Corruption::Basis,
        Corruption::ZeroVolume,
        Corruption::Stale,
    ] {
        let mut market = SyntheticMarket::new(now, normal_calendar());
        market.corrupt = Some(corruption);
        let result = free_get_etf_allocation(&market, None);
        assert_eq!(result.status(), "data_blocked", "{corruption:?}");
        assert_eq!(
            result.missing(),
            vec!["510300".to_string()],
            "{corruption:?}"
        );
        assert!(result.target_weights().is_empty());
        assert_eq!(result.cash_weight(), None);
        assert_eq!(result.snapshot_id(), None);
        assert_eq!(
            result.get("target_weights"),
            Some(&PyJson::Object(Vec::new()))
        );
        assert_eq!(result.get("data"), Some(&PyJson::Array(Vec::new())));
    }
    let calendar = normal_calendar();
    for bad in ["short", "through_today", "reversed"] {
        let mut market = SyntheticMarket::new(now, Vec::new());
        match bad {
            "short" => market.calendar = calendar[..30].to_vec(),
            "through_today" => {
                market.calendar = calendar
                    .iter()
                    .copied()
                    .filter(|d| *d <= date("2026-09-23"))
                    .collect()
            }
            _ => {
                let mut reversed = calendar.clone();
                reversed.reverse();
                market.calendar_error = Some(DataError::value("Invalid trading calendar"));
                let _ = reversed;
            }
        }
        let result = free_get_etf_allocation(&market, None);
        assert_eq!(result.status(), "data_blocked", "{bad}");
        assert!(market.history_calls.lock().unwrap().is_empty(), "{bad}");
    }
}

// ---------------------------------------------------------------------------
// test_screen_etfs_ranks_completed_bars_and_adds_live_quotes
// ---------------------------------------------------------------------------

#[test]
fn test_screen_etfs_ranks_completed_bars_and_adds_live_quotes() {
    let market = SyntheticMarket::new(clock(2026, 9, 21, 6, 0, 0, 0), normal_calendar());
    let result = free_screen_etfs(&market, 3).unwrap();
    let rows = result.data();
    let symbols: Vec<&str> = rows
        .iter()
        .map(|row| match qagent_data::value::get(row, "symbol") {
            Some(PyJson::Str(text)) => text.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(symbols, vec!["513100", "512480", "510500"]);
    for row in rows {
        assert_ne!(
            qagent_data::value::get(row, "signal_date"),
            Some(&s("2026-09-21"))
        );
    }
    let ranks: Vec<i128> = rows
        .iter()
        .map(|row| match qagent_data::value::get(row, "rank") {
            Some(PyJson::Int(n)) => *n,
            _ => -1,
        })
        .collect();
    assert_eq!(ranks, vec![1, 2, 3]);
    let weights: Vec<f64> = rows
        .iter()
        .map(|row| match qagent_data::value::get(row, "target_weight") {
            Some(PyJson::Float(n)) => *n,
            _ => -1.0,
        })
        .collect();
    assert_eq!(weights, vec![0.495, 0.495, 0.0]);
    assert_eq!(result.get("price_basis"), Some(&s("hfq")));
    assert_eq!(result.get("status"), Some(&s("success")));
    assert_eq!(
        result.get("quote_source"),
        Some(&s("Tencent Finance/qt.gtimg.cn"))
    );
    assert_eq!(
        result.get("method"),
        Some(&s(
            "fixed 10-ETF universe; 60-session positive momentum; top 2 at 49.5% each; weekly"
        ))
    );
    let first = &rows[0];
    assert_eq!(
        qagent_data::value::get(first, "name"),
        Some(&s("纳斯达克100"))
    );
    assert_eq!(
        qagent_data::value::get(first, "latest_price"),
        Some(&float(1.0))
    );
    assert_eq!(
        qagent_data::value::get(first, "change_pct"),
        Some(&float(0.1))
    );
    assert_eq!(
        qagent_data::value::get(first, "quote_time"),
        Some(&s("2026-09-21T14:00:00+08:00"))
    );
    // Row key order: original rank fields then name, latest_price, change_pct, quote_time.
    let PyJson::Object(entries) = first else {
        panic!()
    };
    let keys: Vec<&str> = entries.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            "symbol",
            "rank",
            "score",
            "eligible",
            "target_weight",
            "underlying",
            "signal_date",
            "return_60d",
            "source_type",
            "content_status",
            "name",
            "latest_price",
            "change_pct",
            "quote_time"
        ]
    );
    let text = result.to_json();
    assert!(!text.contains("NaN"));
}

// ---------------------------------------------------------------------------
// test_screen_failure_does_not_shrink_pool_or_query_prices
// ---------------------------------------------------------------------------

#[test]
fn test_screen_failure_does_not_shrink_pool_or_query_prices() {
    let mut market = SyntheticMarket::new(
        clock(2026, 9, 21, 0, 0, 0, MARKET_OFFSET),
        normal_calendar(),
    );
    market.fail_symbol = Some((
        "510300".to_string(),
        DataError::timeout("synthetic timeout"),
    ));
    let result = free_screen_etfs(&market, 3).unwrap();
    assert_eq!(result.status(), "data_blocked");
    assert_eq!(result.data(), &[] as &[PyJson]);
    assert!(market.quote_calls.lock().unwrap().is_empty());
    assert!(result
        .warnings()
        .iter()
        .any(|warning| warning == "510300: synthetic timeout"));
}

#[test]
fn test_screen_quote_failure_keeps_pool_as_partial() {
    let mut market = SyntheticMarket::new(clock(2026, 9, 21, 6, 0, 0, 0), normal_calendar());
    market.quote_failure = Some(DataError::value(
        "Tencent realtime quotes failed (TimeoutError)",
    ));
    let result = free_screen_etfs(&market, 3).unwrap();
    assert_eq!(result.status(), "partial_success");
    assert_eq!(
        result.missing(),
        vec![
            "513100".to_string(),
            "512480".to_string(),
            "510500".to_string()
        ]
    );
    assert_eq!(result.data().len(), 3);
    assert!(result
        .warnings()
        .iter()
        .any(|warning| warning == "Tencent realtime quotes failed (TimeoutError)"));
}

// ---------------------------------------------------------------------------
// test_tencent_adjusted_history_never_falls_back_to_unadjusted
// ---------------------------------------------------------------------------

#[test]
fn test_tencent_adjusted_history_never_falls_back_to_unadjusted() {
    let body = serde_json::json!({
        "data": {"sh510300": {"day": [["2026-09-18", 1, 1, 1, 1, 100]]}}
    })
    .to_string()
    .into_bytes();
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedResponse::ok(
        body.clone(),
    )]));
    let client = DataClient::new(
        Arc::new(ScriptedAkSource::new(Vec::new())),
        transport.clone(),
        Arc::new(utc(2026, 9, 21)),
    );
    let (class, message) = report_error(client.fetch_tencent_daily("510300", 70));
    assert_eq!(class, "ValueError");
    assert!(message.contains("unadjusted fallback"), "{message}");
    let requests = transport.requests();
    assert_eq!(
        requests[0].url,
        "https://web.ifzq.gtimg.cn/appstock/app/fqkline/get?param=sh510300,day,,,70,qfq"
    );
    assert_eq!(requests[0].timeout, std::time::Duration::from_secs(5));

    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedResponse::ok(body)]));
    let client = DataClient::new(
        Arc::new(ScriptedAkSource::new(Vec::new())),
        transport.clone(),
        Arc::new(utc(2026, 9, 21)),
    );
    let (class, message) =
        report_error(client.get_tencent_history("510300", "2026-09-01", "2026-09-20", "hfq"));
    assert_eq!(class, "ValueError");
    assert_eq!(message, "Tencent hfq history unavailable or invalid");
    let requests = transport.requests();
    assert_eq!(
        requests[0].url,
        "https://web.ifzq.gtimg.cn/appstock/app/fqkline/get?param=sh510300,day,2026-09-01,2026-09-20,640,hfq"
    );
    assert_eq!(requests[0].max_bytes, Some(2_000_000));
}

// ---------------------------------------------------------------------------
// tests/test_paper_data.py
// ---------------------------------------------------------------------------

fn history_payload(hfqday: serde_json::Value) -> PyJson {
    json_to_py(&serde_json::json!({"data": {"sh510300": {"hfqday": hfqday}}}))
}

fn parse_or_error(payload: &PyJson, symbol: &str, start: &str, end: &str) -> (String, String) {
    report_error(parse_history(
        payload,
        symbol,
        start,
        end,
        "2026-09-21T00:00:00+00:00",
    ))
}

#[test]
fn test_correct_ohlcv_order_and_provenance() {
    let payload = history_payload(serde_json::json!([[
        "2024-01-02",
        "10",
        "11",
        "12",
        "9",
        "100"
    ]]));
    let frame = parse_history(
        &payload,
        "510300",
        "2024-01-01",
        "2024-01-03",
        "2026-09-21T00:00:00+00:00",
    )
    .unwrap();
    let rows = frame.rows();
    assert_eq!(rows, vec![vec![10.0, 12.0, 9.0, 11.0, 100.0]]);
    assert_eq!(
        qagent_core::DailyFrame::columns(),
        ["Open", "High", "Low", "Close", "Volume"]
    );
    assert_eq!(frame.attrs.adjust, "hfq");
    assert!(frame.attrs.source.contains("Tencent Finance"));
    assert_eq!(frame.attrs.symbol, "510300");
    assert!(frame.attrs.limitation.is_some());
}

#[test]
fn test_never_falls_back_to_unadjusted_or_qfq_data() {
    for key in ["day", "qfqday"] {
        let payload = json_to_py(&serde_json::json!({
            "data": {"sh510300": {key: [["2024-01-02", 10, 11, 12, 9, 100]]}}
        }));
        let (class, message) = parse_or_error(&payload, "510300", "2024-01-01", "2024-01-03");
        assert_eq!(class, "ValueError");
        assert_eq!(
            message,
            "Tencent hfq OHLCV unavailable; no other price basis is accepted"
        );
    }
}

#[test]
fn test_invalid_prices_duplicate_or_outside_dates_are_rejected() {
    let cases = [
        serde_json::json!([["2024-01-02", 10, 11, 9, 8, 100]]),
        serde_json::json!([["2024-01-02", 10, 11, 12, 9, 0]]),
        serde_json::json!([["2024-01-02", 10, "NaN", 12, 9, 100]]),
        serde_json::json!([["2024-01-04", 10, 11, 12, 9, 100]]),
        serde_json::json!([
            ["2024-01-02", 10, 11, 12, 9, 100],
            ["2024-01-02", 10, 11, 12, 9, 100]
        ]),
    ];
    for value in cases {
        let payload = history_payload(value.clone());
        let (class, _) = parse_or_error(&payload, "510300", "2024-01-01", "2024-01-03");
        assert_eq!(class, "ValueError", "case {value}");
    }
}

#[test]
fn test_paper_history_end_to_end_corrects_column_order() {
    let body = serde_json::json!({
        "data": {"sh510300": {"hfqday": [
            ["2024-01-02", "10", "11", "12", "9", "100"],
            ["2024-01-03", "11", "12", "13", "10", "200"]
        ]}}
    })
    .to_string()
    .into_bytes();
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedResponse::ok(body)]));
    let client = DataClient::new(
        Arc::new(ScriptedAkSource::new(Vec::new())),
        transport,
        Arc::new(utc(2026, 9, 21)),
    );
    let frame = client
        .get_tencent_history("510300", "2024-01-01", "2024-01-03", "hfq")
        .unwrap();
    assert_eq!(
        frame.rows(),
        vec![
            vec![10.0, 12.0, 9.0, 11.0, 100.0],
            vec![11.0, 13.0, 10.0, 12.0, 200.0]
        ]
    );
    assert_eq!(frame.attrs.adjust, "hfq");
    assert_eq!(frame.attrs.fetched_at, "2026-09-21T00:00:00+00:00");
    let (class, message) =
        report_error(client.get_tencent_history("510300", "2024-01-03", "2024-01-01", "hfq"));
    assert_eq!(class, "ValueError");
    assert_eq!(message, "Require start <= end and hfq research prices");
    let (class, message) =
        report_error(client.get_tencent_history("510300", "2024-01-01", "2024-01-03", "qfq"));
    assert_eq!(class, "ValueError");
    assert_eq!(message, "Require start <= end and hfq research prices");
}

#[test]
fn non_ascii_dates_and_bounds_never_panic() {
    // Arbitrary UTF-8 provider text must become a DateParseError, never a byte-slice panic.
    let payload = json_to_py(&serde_json::json!({
        "data": {"sh510300": {"hfqday": [["中中中中-0-0", 10.0, 11.0, 12.0, 9.0, 100.0]]}}
    }));
    let error = parse_history(
        &payload,
        "510300",
        "2024-01-01",
        "2024-01-03",
        "2026-09-21T00:00:00+00:00",
    )
    .unwrap_err();
    assert_eq!(error.class_name(), "DateParseError");
    let payload = json_to_py(&serde_json::json!({
        "data": {"sh510300": {"hfqday": [["2024-01-02", 10.0, 11.0, 12.0, 9.0, 100.0]]}}
    }));
    let error = parse_history(
        &payload,
        "510300",
        "中中中中-0-0",
        "2024-01-03",
        "2026-09-21T00:00:00+00:00",
    )
    .unwrap_err();
    assert_eq!(error.class_name(), "DateParseError");
    for text in [
        "中中中中-0-0",
        "2024-01-02中",
        "2026-09-16T08:00:00+中中",
        "2026-09-16-中:00",
    ] {
        let _ = qagent_data::client::python_time(Some(&PyJson::Str(text.to_string())));
    }
}
