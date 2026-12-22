//! Offline differential driver: runs the same fixture scenarios as
//! `tests/differential.py` and prints one Python-compatible JSON line per case.
//!
//! Usage: `data-driver.exe <cases>` where cases is a comma-separated list of ids (or
//! `all`). No network is used; every HTTP response comes from `tests/fixtures/`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use jiff::civil::Date;
use qagent_core::DailyFrame;
use qagent_data::allocation::{get_etf_allocation, screen_etfs, MarketData};
use qagent_data::client::{
    format_quotes_for_llm, HistoryAttrs, HistoryFrame, QuoteItem, QuotesResult,
};
use qagent_data::time::{format_date, parse_py_date, Clock, FixedClock, PyDateTime, MARKET_OFFSET};
use qagent_data::transport::{ScriptedResponse, ScriptedTransport};
use qagent_data::value::{json_to_py, py_obj, PyJson};
use qagent_data::{
    parse_history, AkCall, AkSource, DataClient, DataError, HttpAkSource, ProviderError,
    ScriptedAkSource,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{FIXTURES}/{name}")).unwrap_or_else(|e| panic!("fixture {name}: {e}"))
}

fn utc(y: i16, mo: u8, d: u8, h: u8) -> FixedClock {
    FixedClock(PyDateTime::new(y, mo, d, h, 0, 0, 0, 0))
}

fn market_clock(y: i16, mo: u8, d: u8, h: u8) -> FixedClock {
    FixedClock(PyDateTime::new(y, mo, d, h, 0, 0, 0, MARKET_OFFSET))
}

fn raw_client(
    responses: Vec<ScriptedResponse>,
    clock: FixedClock,
) -> (DataClient, Arc<ScriptedTransport>) {
    let transport = Arc::new(ScriptedTransport::new(responses));
    let source = Arc::new(HttpAkSource::new(transport.clone(), Arc::new(clock)));
    let client = DataClient::new(source, transport.clone(), Arc::new(clock));
    (client, transport)
}

fn rows_client(rows: Vec<PyJson>, clock: FixedClock) -> DataClient {
    let source = Arc::new(ScriptedAkSource::new(vec![Ok(rows)]));
    DataClient::new(
        source,
        Arc::new(ScriptedTransport::new(Vec::<ScriptedResponse>::new())),
        Arc::new(clock),
    )
}

fn frame_payload(frame: &HistoryFrame) -> PyJson {
    frame.to_pyjson()
}

fn error_payload(error: &DataError) -> PyJson {
    py_obj(vec![(
        "error",
        py_obj(vec![
            ("class", PyJson::Str(error.class_name().to_string())),
            ("message", PyJson::Str(error.message().to_string())),
        ]),
    )])
}

fn ok_or_error<T: FnOnce() -> Result<PyJson, DataError>>(f: T) -> PyJson {
    match f() {
        Ok(payload) => payload,
        Err(error) => error_payload(&error),
    }
}

// ---------------------------------------------------------------------------
// Synthetic market for allocation / screen cases (mirrors tests/test_data.py's
// allocation_inputs and event scripts).
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Corruption {
    Missing,
    Future,
    Basis,
    ZeroVolume,
    Stale,
}

type Configure = Box<dyn FnOnce(&mut SynthMarket)>;

struct SynthMarket {
    clock: FixedClock,
    calendar: Vec<Date>,
    calendar_error: Option<DataError>,
    corrupt: Option<Corruption>,
    fail_symbol: Option<(String, DataError)>,
    quote_failure: Option<DataError>,
    quotes_mode: QuotesMode,
    mutate: Option<(String, Date, f64)>,
    integer_history: bool,
    mixed_integer: bool,
    history_calls: Mutex<usize>,
    quote_calls: Mutex<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum QuotesMode {
    Auto,
    NoSelection,
}

impl SynthMarket {
    fn new(clock: FixedClock, calendar: Vec<Date>) -> Self {
        Self {
            clock,
            calendar,
            calendar_error: None,
            corrupt: None,
            fail_symbol: None,
            quote_failure: None,
            quotes_mode: QuotesMode::Auto,
            mutate: None,
            integer_history: false,
            mixed_integer: false,
            history_calls: Mutex::new(0),
            quote_calls: Mutex::new(0),
        }
    }

    fn slope(symbol: &str, no_selection: bool, integer_history: bool) -> f64 {
        if integer_history {
            return match symbol {
                "513100" => 10.0,
                "512480" => 8.0,
                "510500" => 6.0,
                _ => -1.0,
            };
        }
        if no_selection {
            return -0.1;
        }
        match symbol {
            "513100" => 1.0,
            "512480" => 0.8,
            "510500" => 0.6,
            _ => -0.1,
        }
    }

    fn rows(&self, symbol: &str) -> Vec<(Date, [f64; 5])> {
        let slope = Self::slope(
            symbol,
            self.quotes_mode == QuotesMode::NoSelection,
            self.integer_history,
        );
        self.calendar
            .iter()
            .enumerate()
            .map(|(index, day)| {
                let mut value = 100.0 + slope * index as f64;
                let mut open = value;
                let mut high = value + 1.0;
                let mut low = value - 1.0;
                let mut close = value;
                if let Some((target, from, factor)) = &self.mutate {
                    if target == symbol && *day >= *from {
                        open *= factor;
                        high *= factor;
                        low *= factor;
                        close *= factor;
                        value = close;
                    }
                }
                let _ = value;
                let volume = if self.integer_history || self.mixed_integer {
                    1000.0 + index as f64
                } else {
                    1000.0
                };
                if self.mixed_integer {
                    // float OHLC + integer Volume (numpy common dtype float64).
                    open = value + 0.25;
                    high = value + 1.5;
                    low = value - 1.25;
                    close = value + 0.75;
                }
                (*day, [open, high, low, close, volume])
            })
            .collect()
    }
}

fn bdays(start: &str, end: &str, excluded: &[&str]) -> Vec<Date> {
    let mut out = Vec::new();
    let mut current = parse_py_date(start).unwrap();
    let end = parse_py_date(end).unwrap();
    while current <= end {
        let weekday = current.weekday().to_monday_zero_offset();
        if weekday < 5 && !excluded.contains(&format_date(current).as_str()) {
            out.push(current);
        }
        current = current.tomorrow().unwrap();
    }
    out
}

fn make_auto_quotes(symbols: &[String], clock: FixedClock) -> QuotesResult {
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
    format_quotes_for_llm(
        data,
        symbols.to_vec(),
        Vec::new(),
        "Tencent Finance/qt.gtimg.cn",
        &clock.now_utc().isoformat(),
        Vec::new(),
    )
}

impl MarketData for SynthMarket {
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
        *self.history_calls.lock().unwrap() += 1;
        if let Some((failed, error)) = &self.fail_symbol {
            if failed == symbol {
                return Err(error.clone());
            }
        }
        let start_date = parse_py_date(start).unwrap();
        let end_date = parse_py_date(end).unwrap();
        let mut rows: Vec<(Date, [f64; 5])> = self
            .rows(symbol)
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
                    let (last, values) = *rows.last().unwrap();
                    let next = last.tomorrow().unwrap();
                    rows.push((
                        next,
                        [
                            values[0] + 1.0,
                            values[1] + 1.0,
                            values[2] + 1.0,
                            values[3] + 1.0,
                            1000.0,
                        ],
                    ));
                }
                Some(Corruption::Basis) => actual_adjust = "qfq".to_string(),
                Some(Corruption::ZeroVolume) => {
                    if let Some((_, values)) = rows.last_mut() {
                        values[4] = 0.0;
                    }
                }
                Some(Corruption::Stale) => {
                    rows.pop();
                }
                None => {}
            }
        }
        let dates: Vec<Date> = rows.iter().map(|(day, _)| *day).collect();
        let open: Vec<f64> = rows.iter().map(|(_, v)| v[0]).collect();
        let high: Vec<f64> = rows.iter().map(|(_, v)| v[1]).collect();
        let low: Vec<f64> = rows.iter().map(|(_, v)| v[2]).collect();
        let close: Vec<f64> = rows.iter().map(|(_, v)| v[3]).collect();
        let volume: Vec<f64> = rows.iter().map(|(_, v)| v[4]).collect();
        let frame = DailyFrame::from_dates(dates, open, high, low, close, volume)
            .map_err(DataError::from)?;
        Ok(HistoryFrame {
            frame,
            integer_columns: if self.mixed_integer {
                // Deliberately mixed per-column flags: the projection must still apply the
                // common-dtype rule (all five int -> int, otherwise all float).
                [false, false, false, false, true]
            } else {
                [self.integer_history; 5]
            },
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
        *self.quote_calls.lock().unwrap() += 1;
        if let Some(error) = &self.quote_failure {
            return Err(error.clone());
        }
        Ok(make_auto_quotes(symbols, self.clock))
    }
}

fn alloc_case(
    now: PyDateTime,
    configure: impl FnOnce(&mut SynthMarket),
) -> qagent_data::AllocationResult {
    // `fetched_at` uses the injected util clock (UTC); `now` is the explicit allocation
    // argument, matching the Python harness's `patch.object(data, "_now", ...)`.
    let mut market = SynthMarket::new(utc(2026, 9, 21, 6), bdays("2026-05-01", "2026-10-02", &[]));
    configure(&mut market);
    get_etf_allocation(&market, Some(now))
}

fn screen_case(
    now: FixedClock,
    calendar: Vec<Date>,
    configure: impl FnOnce(&mut SynthMarket),
) -> Result<PyJson, DataError> {
    let mut market = SynthMarket::new(now, calendar);
    configure(&mut market);
    screen_etfs(&market, 3).map(|result| result.to_pyjson().clone())
}

const TIME_INPUTS_2: [&str; 12] = [
    "2026-09-16T08",
    "20260916T08",
    "2026-09-16t08:00:00",
    "2026-09-16_08:00:00",
    "2026-09-16T08Z",
    "2026-09-16T080000",
    "2026-09-16T8:00:00",
    "2026-09-16 08:00:00+08",
    "2026-09-16T00:00:00+0800",
    "2026-09-16 08:00:00.5",
    "2026-09-16T08:00:00.123456789",
    "2026-09-16T08:00:00+08:00:30",
];

// --- helpers for the REVIEW P0/P1 cases ------------------------------------

fn raw_news(fixture_name: &str, keyword: &str) -> PyJson {
    let (client, _) = raw_client(
        vec![ScriptedResponse::ok(fixture(fixture_name))],
        utc(2026, 9, 17, 0),
    );
    ok_or_error(|| {
        client
            .get_news(keyword, 7, 20)
            .map(|result| result.to_pyjson())
    })
}

fn raw_history(fixture_name: &str) -> PyJson {
    let (client, _) = raw_client(
        vec![ScriptedResponse::ok(fixture(fixture_name))],
        utc(2026, 9, 17, 0),
    );
    ok_or_error(|| {
        client
            .get_history("510300", "2024-01-01", "2024-01-05", "hfq")
            .map(|frame| frame_payload(&frame))
    })
}

fn raw_disclosures(fixture_names: &[&str], kind: &str) -> PyJson {
    let responses: Vec<ScriptedResponse> = fixture_names
        .iter()
        .map(|name| ScriptedResponse::ok(fixture(name)))
        .collect();
    let (client, _) = raw_client(responses, utc(2026, 9, 17, 0));
    ok_or_error(|| {
        client
            .get_disclosures("600519", kind, "", "", 20)
            .map(|result| result.to_pyjson())
    })
}

fn raw_research(fixture_names: &[&str]) -> PyJson {
    let responses: Vec<ScriptedResponse> = fixture_names
        .iter()
        .map(|name| ScriptedResponse::ok(fixture(name)))
        .collect();
    let (client, _) = raw_client(responses, utc(2026, 9, 17, 0));
    ok_or_error(|| {
        client
            .get_research_reports("600519", 20)
            .map(|result| result.to_pyjson())
    })
}

fn raw_fund(fixture_name: &str) -> PyJson {
    let (client, _) = raw_client(
        vec![ScriptedResponse::ok(fixture(fixture_name))],
        utc(2026, 9, 17, 0),
    );
    ok_or_error(|| {
        client
            .get_disclosures("510300", "fund", "", "", 20)
            .map(|result| result.to_pyjson())
    })
}

fn raw_quotes(fixture_names: &[&str], symbols: &[String]) -> PyJson {
    let responses: Vec<ScriptedResponse> = fixture_names
        .iter()
        .map(|name| ScriptedResponse::ok(fixture(name)))
        .collect();
    let (client, _) = raw_client(responses, utc(2026, 9, 18, 0));
    ok_or_error(|| client.get_quotes(symbols).map(|result| result.to_pyjson()))
}

fn tencent_payload(fixture_name: &str) -> PyJson {
    let (client, _) = raw_client(
        vec![ScriptedResponse::ok(fixture(fixture_name))],
        utc(2026, 9, 21, 0),
    );
    ok_or_error(|| {
        client
            .get_tencent_history("510300", "2024-01-01", "2024-01-03", "hfq")
            .map(|frame| frame_payload(&frame))
    })
}

fn parse_history_case(hfqday: serde_json::Value, start: &str, end: &str) -> PyJson {
    let payload = json_to_py(&serde_json::json!({ "data": { "sh510300": { "hfqday": hfqday } } }));
    ok_or_error(|| {
        parse_history(&payload, "510300", start, end, "2026-09-21T00:00:00+00:00")
            .map(|f| frame_payload(&f))
    })
}

fn calendar_index_case(values: Vec<PyJson>) -> PyJson {
    let rows: Vec<PyJson> = values
        .into_iter()
        .map(|value| row(vec![("trade_date", value)]))
        .collect();
    let client = rows_client(rows, utc(2026, 9, 17, 0));
    ok_or_error(|| client.get_calendar_index().map(|index| index.to_pyjson()))
}

fn raw_calendar(payload: &str) -> PyJson {
    let body = format!("var klc_td_sh=\"{payload}\";");
    let (client, _) = raw_client(
        vec![ScriptedResponse::ok(body.into_bytes())],
        utc(2026, 9, 17, 0),
    );
    ok_or_error(|| client.get_calendar().map(|calendar| calendar.to_pyjson()))
}

const TIME_INPUTS: [&str; 14] = [
    "2026-09-16T08:00:00.1234567",
    "2026-09-16T08:00:00,5",
    "20260916T080000",
    "20260916",
    "2026-09-16T08:00:00+08:00:00",
    "2026-09-16T08:00:00z",
    "2026-09-16Z",
    "2026-09-16+00:00",
    "2026-W01-1",
    "2026-W01",
    "2026-09-16 08:00",
    "unknown",
    "",
    "2026-09-16-05:00",
];

const DATE_INPUTS: [&str; 9] = [
    "2024-W01",
    "2024W01",
    "20240101",
    "2024-W01-1",
    "2024-01-02",
    "2024/01/02",
    "not-a-date",
    "2024-02-30",
    "2024-13-01",
];

fn run(id: &str) -> PyJson {
    match id {
        "news_global" => {
            let (client, _) = raw_client(
                vec![ScriptedResponse::ok(fixture("fast_news.json"))],
                utc(2026, 9, 17, 0),
            );
            ok_or_error(|| client.get_news("", 7, 20).map(|r| r.to_pyjson()))
        }
        "news_stock" => {
            let (client, _) = raw_client(
                vec![ScriptedResponse::ok(fixture("stock_news.txt"))],
                utc(2026, 9, 17, 0),
            );
            ok_or_error(|| client.get_news("510300", 7, 20).map(|r| r.to_pyjson()))
        }
        "disclosures_company" => {
            let (client, _) = raw_client(
                vec![
                    ScriptedResponse::ok(fixture("notice_initial.json")),
                    ScriptedResponse::ok(fixture("notice_page1.json")),
                    ScriptedResponse::ok(fixture("notice_page2.json")),
                ],
                utc(2026, 9, 17, 0),
            );
            ok_or_error(|| {
                client
                    .get_disclosures("600519", "company", "2026-09-01", "2026-09-30", 20)
                    .map(|r| r.to_pyjson())
            })
        }
        "disclosures_fund" => {
            let (client, _) = raw_client(
                vec![ScriptedResponse::ok(fixture("fund_jjgg.json"))],
                utc(2026, 9, 17, 0),
            );
            ok_or_error(|| {
                client
                    .get_disclosures("510300", "fund", "", "", 20)
                    .map(|r| r.to_pyjson())
            })
        }
        "research" => {
            let (client, _) = raw_client(
                vec![
                    ScriptedResponse::ok(fixture("research_initial.json")),
                    ScriptedResponse::ok(fixture("research_page1.json")),
                    ScriptedResponse::ok(fixture("research_page2.json")),
                ],
                utc(2026, 9, 17, 0),
            );
            ok_or_error(|| {
                client
                    .get_research_reports("600519", 20)
                    .map(|r| r.to_pyjson())
            })
        }
        "history" => {
            let (client, _) = raw_client(
                vec![ScriptedResponse::ok(fixture("etf_history.json"))],
                utc(2026, 9, 17, 0),
            );
            ok_or_error(|| {
                client
                    .get_history("510300", "2024-01-01", "2024-01-05", "hfq")
                    .map(|f| frame_payload(&f))
            })
        }
        "history_invalid" => {
            let variants: [(&str, f64); 3] = [("成交量", 0.0), ("最高", 0.1), ("收盘", f64::NAN)];
            let base = vec![
                row(vec![
                    ("日期", s("2024-01-02")),
                    ("开盘", float(1.0)),
                    ("最高", float(2.0)),
                    ("最低", float(1.0)),
                    ("收盘", float(2.0)),
                    ("成交量", float(100.0)),
                ]),
                row(vec![
                    ("日期", s("2024-01-04")),
                    ("开盘", float(2.0)),
                    ("最高", float(3.0)),
                    ("最低", float(1.0)),
                    ("收盘", float(2.0)),
                    ("成交量", float(200.0)),
                ]),
            ];
            let outputs: Vec<PyJson> = variants
                .iter()
                .map(|(column, invalid)| {
                    let mut rows = base.clone();
                    let key = match *column {
                        "成交量" => "成交量",
                        "最高" => "最高",
                        _ => "收盘",
                    };
                    if let PyJson::Object(entries) = &mut rows[0] {
                        if let Some((_, value)) = entries.iter_mut().find(|(name, _)| name == key) {
                            *value = float(*invalid);
                        }
                    }
                    let client = rows_client(rows, utc(2026, 9, 17, 0));
                    ok_or_error(|| {
                        client
                            .get_history("510300", "2024-01-01", "2024-01-05", "hfq")
                            .map(|f| frame_payload(&f))
                    })
                })
                .collect();
            PyJson::Array(outputs)
        }
        "calendar" => {
            let (client, _) = raw_client(
                vec![ScriptedResponse::ok(fixture("calendar.txt"))],
                utc(2026, 9, 17, 0),
            );
            ok_or_error(|| client.get_calendar().map(|c| c.to_pyjson()))
        }
        "calendar_timeout" => {
            let client = DataClient::new(
                Arc::new(SlowSource { delay_ms: 250 }),
                Arc::new(ScriptedTransport::new(Vec::<ScriptedResponse>::new())),
                Arc::new(utc(2026, 9, 17, 0)),
            )
            .with_timeouts(
                std::time::Duration::from_millis(50),
                std::time::Duration::from_secs(5),
            );
            ok_or_error(|| client.get_calendar().map(|c| c.to_pyjson()))
        }
        "calendar_provider_error" => {
            let source = Arc::new(ScriptedAkSource::new(vec![ScriptedAkSource::error(
                "ConnectionError",
            )]));
            let client = DataClient::new(
                source,
                Arc::new(ScriptedTransport::new(Vec::<ScriptedResponse>::new())),
                Arc::new(utc(2026, 9, 17, 0)),
            );
            ok_or_error(|| client.get_calendar().map(|c| c.to_pyjson()))
        }
        "quotes_success" => {
            let (client, _) = raw_client(
                vec![ScriptedResponse::ok(fixture("quotes.gbk"))],
                utc(2026, 9, 18, 0),
            );
            ok_or_error(|| {
                client
                    .get_quotes(&["510300".to_string(), "510500".to_string()])
                    .map(|r| r.to_pyjson())
            })
        }
        "quotes_partial" => {
            let hex: serde_json::Value =
                serde_json::from_slice(&fixture("quotes_two.gbk.json")).unwrap();
            let raw = hex_decode(hex["hex"].as_str().unwrap());
            let (client, _) = raw_client(vec![ScriptedResponse::ok(raw)], utc(2026, 9, 21, 0));
            ok_or_error(|| {
                client
                    .get_quotes(&["510300".to_string(), "510500".to_string()])
                    .map(|r| r.to_pyjson())
            })
        }
        "quotes_error" => {
            let (client, _) = raw_client(
                vec![ScriptedResponse::error("TimeoutError")],
                utc(2026, 9, 18, 0),
            );
            ok_or_error(|| {
                client
                    .get_quotes(&["510300".to_string()])
                    .map(|r| r.to_pyjson())
            })
        }
        "tencent_hfq" => {
            let (client, _) = raw_client(
                vec![ScriptedResponse::ok(fixture("tencent_hfq.json"))],
                utc(2026, 9, 21, 0),
            );
            ok_or_error(|| {
                client
                    .get_tencent_history("510300", "2024-01-01", "2024-01-03", "hfq")
                    .map(|f| frame_payload(&f))
            })
        }
        "tencent_day_only" => {
            let (client, _) = raw_client(
                vec![ScriptedResponse::ok(fixture("tencent_day_only.json"))],
                utc(2026, 9, 21, 0),
            );
            ok_or_error(|| {
                client
                    .get_tencent_history("510300", "2024-01-01", "2024-01-03", "hfq")
                    .map(|f| frame_payload(&f))
            })
        }
        "tencent_daily_fallback" => {
            let (client, _) = raw_client(
                vec![ScriptedResponse::ok(fixture("tencent_day_only.json"))],
                utc(2026, 9, 21, 0),
            );
            ok_or_error(|| {
                client.fetch_tencent_daily("510300", 70).map(|rows| {
                    PyJson::Array(
                        rows.into_iter()
                            .map(|(day, close)| {
                                PyJson::Array(vec![PyJson::Str(day), PyJson::Float(close)])
                            })
                            .collect(),
                    )
                })
            })
        }
        "parse_history" => {
            let valid = json_to_py(&serde_json::json!({
                "data": {"sh510300": {"hfqday": [["2024-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"]]}}
            }));
            let frame = ok_or_error(|| {
                parse_history(
                    &valid,
                    "510300",
                    "2024-01-01",
                    "2024-01-03",
                    "2026-09-21T00:00:00+00:00",
                )
                .map(|f| frame_payload(&f))
            });
            let bad_payloads = [
                serde_json::json!({"data": {"sh510300": {"day": [["2024-01-02", 10.0, 11.0, 12.0, 9.0, 100.0]]}}}),
                serde_json::json!({"data": {"sh510300": {"qfqday": [["2024-01-02", 10.0, 11.0, 12.0, 9.0, 100.0]]}}}),
                serde_json::json!({"data": {"sh510300": {"hfqday": [["2024-01-02", 10.0, 11.0, 9.0, 8.0, 100.0]]}}}),
                serde_json::json!({"data": {"sh510300": {"hfqday": [["2024-01-02", 10.0, "NaN", 12.0, 9.0, 100.0]]}}}),
                serde_json::json!({"data": {"sh510300": {"hfqday": [["2024-01-04", 10.0, 11.0, 12.0, 9.0, 100.0]]}}}),
            ];
            let mut outputs = vec![frame];
            for payload in bad_payloads {
                let converted = json_to_py(&payload);
                outputs.push(ok_or_error(|| {
                    parse_history(
                        &converted,
                        "510300",
                        "2024-01-01",
                        "2024-01-03",
                        "2026-09-21T00:00:00+00:00",
                    )
                    .map(|f| frame_payload(&f))
                }));
            }
            PyJson::Array(outputs)
        }
        "alloc_rebalance" => alloc_case(
            PyDateTime::new(2026, 9, 21, 18, 0, 0, 0, MARKET_OFFSET),
            |_| {},
        )
        .to_pyjson()
        .clone(),
        "alloc_wait" => alloc_case(
            PyDateTime::new(2026, 9, 23, 18, 0, 0, 0, MARKET_OFFSET),
            |_| {},
        )
        .to_pyjson()
        .clone(),
        "alloc_integer_history" => alloc_case(
            PyDateTime::new(2026, 9, 21, 18, 0, 0, 0, MARKET_OFFSET),
            |market| market.integer_history = true,
        )
        .to_pyjson()
        .clone(),
        "alloc_short_week" => {
            let _ = market_clock;
            let mut market = SynthMarket::new(
                utc(2026, 9, 21, 6),
                bdays("2026-05-01", "2026-10-02", &["2026-09-18", "2026-09-21"]),
            );
            market.mutate = None;
            let monday = get_etf_allocation(
                &market,
                Some(PyDateTime::new(2026, 9, 22, 0, 0, 0, 0, MARKET_OFFSET)),
            );
            let monday_json = monday.to_pyjson().clone();
            let mut changed_market = SynthMarket::new(
                utc(2026, 9, 21, 6),
                bdays("2026-05-01", "2026-10-02", &["2026-09-18", "2026-09-21"]),
            );
            changed_market.mutate = Some((
                "510300".to_string(),
                parse_py_date("2026-09-22").unwrap(),
                10.0,
            ));
            let changed = get_etf_allocation(
                &changed_market,
                Some(PyDateTime::new(2026, 9, 22, 19, 0, 0, 0, MARKET_OFFSET)),
            );
            py_obj(vec![
                ("monday", monday_json),
                ("changed", changed.to_pyjson().clone()),
            ])
        }
        "alloc_snapshot" => alloc_case(
            PyDateTime::new(2026, 9, 23, 0, 0, 0, 0, MARKET_OFFSET),
            |_| {},
        )
        .to_pyjson()
        .clone(),
        "alloc_snapshot_changed" => {
            let mut market =
                SynthMarket::new(utc(2026, 9, 21, 6), bdays("2026-05-01", "2026-10-02", &[]));
            market.mutate = Some((
                "510300".to_string(),
                parse_py_date("2026-09-21").unwrap(),
                10.0,
            ));
            get_etf_allocation(
                &market,
                Some(PyDateTime::new(2026, 9, 23, 0, 0, 0, 0, MARKET_OFFSET)),
            )
            .to_pyjson()
            .clone()
        }
        "alloc_blocked" => {
            let now = PyDateTime::new(2026, 9, 23, 0, 0, 0, 0, MARKET_OFFSET);
            let mut outputs = Vec::new();
            for corruption in [
                Corruption::Missing,
                Corruption::Future,
                Corruption::Basis,
                Corruption::ZeroVolume,
                Corruption::Stale,
            ] {
                let result = alloc_case(now, |market| market.corrupt = Some(corruption));
                outputs.push(result.to_pyjson().clone());
            }
            PyJson::Array(outputs)
        }
        "alloc_bad_calendar" => {
            let now = PyDateTime::new(2026, 9, 23, 0, 0, 0, 0, MARKET_OFFSET);
            let calendar = bdays("2026-05-01", "2026-10-02", &[]);
            let cases: Vec<Configure> = vec![
                {
                    let short = calendar[..30].to_vec();
                    Box::new(move |market: &mut SynthMarket| market.calendar = short)
                },
                {
                    let through: Vec<Date> = calendar
                        .iter()
                        .copied()
                        .filter(|d| *d <= parse_py_date("2026-09-23").unwrap())
                        .collect();
                    Box::new(move |market: &mut SynthMarket| market.calendar = through)
                },
                Box::new(|market: &mut SynthMarket| {
                    market.calendar_error = Some(DataError::value("Invalid trading calendar"));
                }),
            ];
            let mut outputs = Vec::new();
            for configure in cases {
                let result = alloc_case(now, configure);
                outputs.push(result.to_pyjson().clone());
            }
            PyJson::Array(outputs)
        }
        "screen_ok" => {
            let result = screen_case(
                utc(2026, 9, 21, 6),
                bdays("2026-05-01", "2026-10-02", &[]),
                |_| {},
            );
            result.unwrap()
        }
        "screen_failure" => {
            let result = screen_case(
                utc(2026, 9, 21, 0),
                bdays("2026-05-01", "2026-10-02", &[]),
                |market| {
                    market.fail_symbol = Some((
                        "510300".to_string(),
                        DataError::timeout("synthetic timeout"),
                    ))
                },
            );
            result.unwrap()
        }
        "screen_quote_failure" => {
            let result = screen_case(
                utc(2026, 9, 21, 6),
                bdays("2026-05-01", "2026-10-02", &[]),
                |market| {
                    market.quote_failure = Some(DataError::value(
                        "Tencent realtime quotes failed (TimeoutError)",
                    ))
                },
            );
            result.unwrap()
        }
        "screen_no_selection" => {
            let result = screen_case(
                utc(2026, 9, 21, 6),
                bdays("2026-05-01", "2026-10-02", &[]),
                |market| market.quotes_mode = QuotesMode::NoSelection,
            );
            result.unwrap()
        }
        "tencent_hfq_oversize" => {
            let (client, _) = raw_client(
                vec![ScriptedResponse::ok(fixture("tencent_hfq_oversize.bin"))],
                utc(2026, 9, 21, 0),
            );
            ok_or_error(|| {
                client
                    .get_tencent_history("510300", "2024-01-01", "2024-01-03", "hfq")
                    .map(|frame| frame_payload(&frame))
            })
        }
        "tencent_hfq_non_object" => PyJson::Array(vec![
            tencent_payload("tencent_null.json"),
            tencent_payload("tencent_list.json"),
            tencent_payload("tencent_str.json"),
        ]),
        "history_data_null" => raw_history("etf_history_data_null.json"),
        "history_data_foo" => raw_history("etf_history_data_foo.json"),
        "history_klines_str" => raw_history("etf_history_klines_str.json"),
        "history_klines_obj" => raw_history("etf_history_klines_obj.json"),
        "history_ragged_rows" => raw_history("etf_history_ragged.json"),
        "history_integer_strings" => raw_history("etf_history_integer.json"),
        "fast_news_null_title" => raw_news("fast_news_null_title.json", ""),
        "fast_news_null_showtime" => raw_news("fast_news_null_showtime.json", ""),
        "fast_news_null_summary" => raw_news("fast_news_null_summary.json", ""),
        "fast_news_null_code" => raw_news("fast_news_null_code.json", ""),
        "fast_news_missing_code" => raw_news("fast_news_missing_code.json", ""),
        "stock_news_null_title" => raw_news("stock_news_null_title.txt", "510300"),
        "stock_news_null_code" => raw_news("stock_news_null_code.txt", "510300"),
        "stock_news_missing_code" => raw_news("stock_news_missing_code.txt", "510300"),
        "stock_news_multibyte_tail" => raw_news("stock_news_multibyte_tail.txt", "510300"),
        "null_containers" => PyJson::Array(vec![
            raw_news("fast_news_data_null.json", ""),
            raw_news("stock_news_result_null.txt", "510300"),
            raw_disclosures(&["notice_data_null.json"], "company"),
        ]),
        "notice_multicode_without_a" => raw_disclosures(
            &["notice_mc_initial.json", "notice_mc_page1.json"],
            "company",
        ),
        "notice_page_with_bad_columns" => raw_disclosures(
            &[
                "notice_bc_initial.json",
                "notice_bc_page1.json",
                "notice_bc_page2.json",
            ],
            "company",
        ),
        "notice_missing_fields" => PyJson::Array(vec![
            raw_disclosures(
                &["notice_mf_title_initial.json", "notice_mf_title_page1.json"],
                "company",
            ),
            raw_disclosures(
                &["notice_mf_date_initial.json", "notice_mf_date_page1.json"],
                "company",
            ),
            raw_disclosures(
                &["notice_mf_art_initial.json", "notice_mf_art_page1.json"],
                "company",
            ),
        ]),
        "notice_numeric_codes" => raw_disclosures(
            &["notice_num_initial.json", "notice_num_page1.json"],
            "company",
        ),
        "research_all_null_forecast" => raw_research(&[
            "research_all_null_forecast_initial.json",
            "research_all_null_forecast_page1.json",
        ]),
        "research_mixed_numeric" => {
            raw_research(&["research_mixed_initial.json", "research_mixed_page1.json"])
        }
        "research_precision" => raw_research(&[
            "research_precision_initial.json",
            "research_precision_page1.json",
        ]),
        "research_inf_raw" => {
            raw_research(&["research_inf_initial.json", "research_inf_page1.json"])
        }
        "research_page2_data_null" => raw_research(&[
            "research_page2_null_initial.json",
            "research_page2_null_page1.json",
            "research_page2_null_page2.json",
        ]),
        "research_missing_infocode" => raw_research(&[
            "research_missing_infocode_initial.json",
            "research_missing_infocode_page1.json",
        ]),
        "research_total_page_zero" => raw_research(&["research_total_page_zero_initial.json"]),
        "fund_short_row" => raw_fund("fund_short_row.json"),
        "fund_data_null" => raw_fund("fund_data_null.json"),
        "fund_numeric_id" => raw_fund("fund_numeric_id.json"),
        "quotes_gbk_80" => raw_quotes(&["quotes_gbk_80.gbk"], &["510300".to_string()]),
        "quotes_gbk_a140" => raw_quotes(&["quotes_gbk_a140.gbk"], &["510300".to_string()]),
        "quotes_gbk_fefe" => raw_quotes(&["quotes_gbk_fefe.gbk"], &["510300".to_string()]),
        "quotes_fullwidth_code" => raw_quotes(&["quotes_fullwidth.gbk"], &["510300".to_string()]),
        "parse_history_duplicate_nan" => parse_history_case(
            serde_json::json!([
                ["2024-01-02", 10.0, 11.0, 12.0, 9.0, 100.0],
                ["2024-01-02", 10.0, "NaN", 12.0, 9.0, 100.0]
            ]),
            "2024-01-01",
            "2024-01-03",
        ),
        "parse_history_empty_numeric" => parse_history_case(
            serde_json::json!([["2024-01-02", 10.0, 11.0, "", 9.0, 100.0]]),
            "2024-01-01",
            "2024-01-03",
        ),
        "parse_history_nonmidnight_bound" => parse_history_case(
            serde_json::json!([["2024-01-02", 10.0, 11.0, 12.0, 9.0, 100.0]]),
            "2024-01-02 12:00:00",
            "2024-01-03",
        ),
        "parse_history_bounds" => {
            let valid = serde_json::json!([["2024-01-02", 10.0, 11.0, 12.0, 9.0, 100.0]]);
            let bounds = [
                ("bogus", "2024-01-03"),
                ("2024-13-01", "2024-12-31"),
                ("2024-W01-1", "2024-01-03"),
                ("2024/01/02", "2024/01/03"),
                ("2024-01-02T00:00:00+08:00", "2024-01-03"),
                ("2024-01-02 24:00:00", "2024-01-03"),
            ];
            PyJson::Array(
                bounds
                    .iter()
                    .map(|(start, end)| parse_history_case(valid.clone(), start, end))
                    .collect(),
            )
        }
        "format_quotes_dupes" => {
            let item = QuoteItem {
                symbol: "510300".to_string(),
                name: "沪深300ETF".to_string(),
                latest_price: Some(1.0),
                change_pct: Some(0.1),
                volume: Some(100),
                provider_discount_rate: None,
                market_date: Some("2026-09-18".to_string()),
                quote_time: Some("2026-09-18T15:00:00+08:00".to_string()),
                data_quality: vec![],
                source_type: "market_quote".to_string(),
                content_status: "summary".to_string(),
            };
            format_quotes_for_llm(
                vec![item],
                vec!["510300".to_string(), "510300".to_string()],
                vec!["510500".to_string(), "510500".to_string()],
                "S",
                "2026-09-18T00:00:00+00:00",
                vec!["w1".to_string()],
            )
            .to_pyjson()
        }
        "utils_time_forms" => {
            let mut outputs: Vec<PyJson> = TIME_INPUTS
                .iter()
                .map(|text| {
                    let value = PyJson::Str((*text).to_string());
                    match qagent_data::client::python_time(Some(&value)) {
                        Some(stamp) => PyJson::Str(stamp.isoformat()),
                        None => PyJson::Null,
                    }
                })
                .collect();
            let int_value = PyJson::Int(20260916);
            outputs.push(match qagent_data::client::python_time(Some(&int_value)) {
                Some(stamp) => PyJson::Str(stamp.isoformat()),
                None => PyJson::Null,
            });
            PyJson::Array(outputs)
        }
        "utils_date_forms" => PyJson::Array(
            DATE_INPUTS
                .iter()
                .map(|text| match qagent_data::time::parse_py_date(text) {
                    Ok(date) => PyJson::Str(format_date(date)),
                    Err(error) => error_payload(&error),
                })
                .collect(),
        ),
        "research_page_dict_lists" => raw_research(&[
            "research_page_dict_lists_initial.json",
            "research_page_dict_lists_page1.json",
            "research_page_dict_lists_page2.json",
        ]),
        "research_page_list_x" => raw_research(&[
            "research_page_list_x_initial.json",
            "research_page_list_x_page1.json",
            "research_page_list_x_page2.json",
        ]),
        "research_page_empty_dict" => raw_research(&[
            "research_page_empty_dict_initial.json",
            "research_page_empty_dict_page1.json",
            "research_page_empty_dict_page2.json",
        ]),
        "research_index_field" => raw_research(&[
            "research_index_field_initial.json",
            "research_index_field_page1.json",
            "research_index_field_page2.json",
        ]),
        "research_bigint" => {
            raw_research(&["research_bigint_initial.json", "research_bigint_page1.json"])
        }
        "research_precision_edges" => raw_research(&[
            "research_precision_edges_initial.json",
            "research_precision_edges_page1.json",
        ]),
        "fast_news_empty_object" => raw_news("fast_news_empty_object.json", ""),
        "fast_news_dict_lists" => raw_news("fast_news_dict_lists.json", ""),
        "stock_news_numeric_title" => raw_news("stock_news_numeric_title.txt", "510300"),
        "stock_news_numeric_code" => raw_news("stock_news_numeric_code.txt", "510300"),
        "notice_columns_string" => raw_disclosures(
            &[
                "notice_columns_string_initial.json",
                "notice_columns_string_page1.json",
                "notice_columns_string_page2.json",
            ],
            "company",
        ),
        "notice_ann_type_int" => raw_disclosures(
            &[
                "notice_ann_type_int_initial.json",
                "notice_ann_type_int_page1.json",
            ],
            "company",
        ),
        "notice_ann_type_missing" => raw_disclosures(
            &[
                "notice_ann_type_missing_initial.json",
                "notice_ann_type_missing_page1.json",
            ],
            "company",
        ),
        "notice_codes_dict" => raw_disclosures(
            &[
                "notice_codes_dict_initial.json",
                "notice_codes_dict_page1.json",
            ],
            "company",
        ),
        "notice_codes_cols_missing" => raw_disclosures(
            &[
                "notice_codes_cols_missing_initial.json",
                "notice_codes_cols_missing_page1.json",
            ],
            "company",
        ),
        "notice_hits_fraction" => raw_disclosures(
            &[
                "notice_hits_fraction_initial.json",
                "notice_hits_fraction_page1.json",
                "notice_hits_fraction_page2.json",
            ],
            "company",
        ),
        "notice_hits_negative" => {
            raw_disclosures(&["notice_hits_negative_initial.json"], "company")
        }
        "fund_dict_lists" => raw_fund("fund_dict_lists.json"),
        "fund_mixed_dates" => raw_fund("fund_mixed_dates.json"),
        "quotes_fullwidth_fields" => {
            raw_quotes(&["quotes_fullwidth_fields.gbk"], &["510300".to_string()])
        }
        "format_quotes_empty_date" => {
            let item = |symbol: &str, date: Option<&str>| QuoteItem {
                symbol: symbol.to_string(),
                name: "N".to_string(),
                latest_price: None,
                change_pct: None,
                volume: None,
                provider_discount_rate: None,
                market_date: date.map(str::to_string),
                quote_time: None,
                data_quality: vec![],
                source_type: "market_quote".to_string(),
                content_status: "summary".to_string(),
            };
            format_quotes_for_llm(
                vec![item("510300", Some("")), item("510500", None)],
                vec!["510500".to_string(), "510300".to_string()],
                Vec::new(),
                "S",
                "F",
                Vec::new(),
            )
            .to_pyjson()
        }
        "utils_time_forms_2" => PyJson::Array(
            TIME_INPUTS_2
                .iter()
                .map(|text| {
                    let value = PyJson::Str((*text).to_string());
                    match qagent_data::client::python_time(Some(&value)) {
                        Some(stamp) => PyJson::Str(stamp.isoformat()),
                        None => PyJson::Null,
                    }
                })
                .collect(),
        ),
        "calendar_nonmidnight" => {
            calendar_index_case(vec![s("2026-09-16 09:30:00"), s("2026-09-16 15:00:00")])
        }
        "calendar_tzaware" => calendar_index_case(vec![
            s("2026-09-16T09:30:00+08:00"),
            s("2026-09-16T15:00:00+08:00"),
        ]),
        "calendar_int_dates" => calendar_index_case(vec![
            PyJson::Int(20260916),
            PyJson::Int(1726444800000000000),
        ]),
        "calendar_malformed_truncated" => raw_calendar("LC/j8CI9C/"),
        "calendar_malformed_illegal_char" => raw_calendar("LC/j8CI9C/ZA#AAADAAW"),
        "calendar_malformed_undefined" => raw_calendar("LC/"),
        "calendar_malformed_wrong_dispatch" => raw_calendar("AAAA"),
        "parse_history_integer_strings" => parse_history_case(
            serde_json::json!([["2024-01-02", "10", "11", "12", "9", "100"]]),
            "2024-01-01",
            "2024-01-03",
        ),
        "parse_history_date_forms" => parse_history_case(
            serde_json::json!([
                ["2024/01/02", "10.0", "11.0", "12.0", "9.0", "100.0"],
                ["2024/01/03", "10.5", "11.5", "12.5", "9.5", "101.0"]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "parse_history_bound_forms" => {
            let payload =
                serde_json::json!([["2024-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"]]);
            let bounds = [
                ("2024-1-2", "2024-1-3"),
                ("2024/01/02", "2024/01/03"),
                ("2024-01-02 12", "2024-01-03"),
                ("2024-01-02 12:00:00,5", "2024-01-03"),
                ("20240102T120000", "2024-01-03"),
                ("2024-01-02 08:00:00+08:00", "2024-01-03"),
                ("2024-01-02 24:00:00", "2024-01-03"),
                ("2024-01-02 00:00:00.000", "2024-01-03"),
                ("2024-01-02", "2024-01-03 00:00:00"),
            ];
            PyJson::Array(
                bounds
                    .iter()
                    .map(|(start, end)| parse_history_case(payload.clone(), start, end))
                    .collect(),
            )
        }
        "parse_history_month_names" => parse_history_case(
            serde_json::json!([
                ["Jan 2 2024", "10.0", "11.0", "12.0", "9.0", "100.0"],
                ["Jan 3 2024", "10.5", "11.5", "12.5", "9.5", "101.0"]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "parse_history_short_years" => parse_history_case(
            serde_json::json!([
                ["24-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"],
                ["24-01-03", "10.5", "11.5", "12.5", "9.5", "101.0"]
            ]),
            "2002-01-01",
            "2003-12-31",
        ),
        "parse_history_short_years_mdy" => parse_history_case(
            serde_json::json!([
                ["02-01-24", "10.0", "11.0", "12.0", "9.0", "100.0"],
                ["12-31-24", "10.5", "11.5", "12.5", "9.5", "101.0"]
            ]),
            "2024-01-01",
            "2024-12-31",
        ),
        "parse_history_bound_month_names" => {
            let payload =
                serde_json::json!([["2024-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"]]);
            let bounds = [
                ("Jan 2 2024", "Jan 3 2024"),
                ("2-Jan-2024", "3-Jan-2024"),
                ("Jan 1 2024", "Jan 5 2024"),
            ];
            PyJson::Array(
                bounds
                    .iter()
                    .map(|(start, end)| parse_history_case(payload.clone(), start, end))
                    .collect(),
            )
        }
        "parse_history_format_mismatch_slash_dash" => parse_history_case(
            serde_json::json!([
                ["2024/01/02", "10.0", "11.0", "12.0", "9.0", "100.0"],
                ["2024-1-3", "10.5", "11.5", "12.5", "9.5", "101.0"]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "parse_history_format_mismatch_month_order" => parse_history_case(
            serde_json::json!([
                ["Jan 2 2024", "10.0", "11.0", "12.0", "9.0", "100.0"],
                ["2 Jan 2024", "10.5", "11.5", "12.5", "9.5", "101.0"]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "parse_history_format_extra_time" => parse_history_case(
            serde_json::json!([
                ["2024-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"],
                [
                    "2024-01-03 12:00:00",
                    "10.5",
                    "11.5",
                    "12.5",
                    "9.5",
                    "101.0"
                ]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "parse_history_format_consistent_nonpadded" => parse_history_case(
            serde_json::json!([
                ["2024-1-3", "10.0", "11.0", "12.0", "9.0", "100.0"],
                ["2024-1-4", "10.5", "11.5", "12.5", "9.5", "101.0"]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "history_mixed_int_volume" => raw_history("etf_history_mixed.json"),
        "parse_history_mixed_int_volume" => parse_history_case(
            serde_json::json!([["2024-01-02", "1.0", "1.1", "1.2", "0.9", "100"]]),
            "2024-01-01",
            "2024-01-03",
        ),
        "alloc_integer_history_mixed" => alloc_case(
            PyDateTime::new(2026, 9, 21, 18, 0, 0, 0, MARKET_OFFSET),
            |market| market.mixed_integer = true,
        )
        .to_pyjson()
        .clone(),
        "research_numeric_unicode_digits" => raw_research(&[
            "research_unicode_digits_initial.json",
            "research_unicode_digits_page1.json",
        ]),
        "research_precision_ties_extended" => raw_research(&[
            "research_precision_ties_initial.json",
            "research_precision_ties_page1.json",
        ]),
        "calendar_quoted_payload" => {
            raw_calendar("LC/j\"CI9C/ZAAAAAAAAAAAAAAAEAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAACA")
        }
        "fast_news_empty_dict_lists" => raw_news("fast_news_empty_dict_lists.json", ""),
        "research_empty_dict_lists" => raw_research(&[
            "research_empty_dict_lists_initial.json",
            "research_empty_dict_lists_page1.json",
        ]),
        "parse_history_full_month_names" => parse_history_case(
            serde_json::json!([
                ["January 2, 2024", "10.0", "11.0", "12.0", "9.0", "100.0"],
                ["January 3, 2024", "10.5", "11.5", "12.5", "9.5", "101.0"]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "parse_history_full_month_nocomma" => parse_history_case(
            serde_json::json!([
                ["January 2 2024", "10.0", "11.0", "12.0", "9.0", "100.0"],
                ["January 3 2024", "10.5", "11.5", "12.5", "9.5", "101.0"]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "parse_history_full_month_time" => parse_history_case(
            serde_json::json!([
                [
                    "January 2, 2024 00:00:00",
                    "10.0",
                    "11.0",
                    "12.0",
                    "9.0",
                    "100.0"
                ],
                [
                    "January 3, 2024 00:00:00",
                    "10.5",
                    "11.5",
                    "12.5",
                    "9.5",
                    "101.0"
                ]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "parse_history_abbr_dot" => parse_history_case(
            serde_json::json!([
                ["Jan. 2 2024", "10.0", "11.0", "12.0", "9.0", "100.0"],
                ["Jan. 3 2024", "10.5", "11.5", "12.5", "9.5", "101.0"]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "parse_history_mdy_4digit_year" => parse_history_case(
            serde_json::json!([
                ["02/01/2024", "10.0", "11.0", "12.0", "9.0", "100.0"],
                ["03/01/2024", "10.5", "11.5", "12.5", "9.5", "101.0"]
            ]),
            "2024-01-01",
            "2024-12-31",
        ),
        "parse_history_rfc2822" => parse_history_case(
            serde_json::json!([
                [
                    "Tue, 02 Jan 2024 00:00:00",
                    "10.0",
                    "11.0",
                    "12.0",
                    "9.0",
                    "100.0"
                ],
                [
                    "Wed, 03 Jan 2024 00:00:00",
                    "10.5",
                    "11.5",
                    "12.5",
                    "9.5",
                    "101.0"
                ]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "parse_history_tz_naive_mismatch" => parse_history_case(
            serde_json::json!([
                [
                    "2024-01-02T00:00:00+08:00",
                    "10.0",
                    "11.0",
                    "12.0",
                    "9.0",
                    "100.0"
                ],
                ["2024-01-03", "10.5", "11.5", "12.5", "9.5", "101.0"]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "parse_history_month_time_mismatch" => parse_history_case(
            serde_json::json!([
                ["Jan 2 2024", "10.0", "11.0", "12.0", "9.0", "100.0"],
                [
                    "Jan 3 2024 00:00:00",
                    "10.5",
                    "11.5",
                    "12.5",
                    "9.5",
                    "101.0"
                ]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        "calendar_index_mixed_formats" => {
            calendar_index_case(vec![s("2024-01-02"), s("2024/01/03")])
        }
        "calendar_index_tz_naive" => {
            calendar_index_case(vec![s("2024-01-02T00:00:00+08:00"), s("2024-01-03")])
        }
        "calendar_index_mixed_offsets" => calendar_index_case(vec![
            s("2024-01-02T00:00:00+05:30"),
            s("2024-01-03T00:00:00+08:00"),
        ]),
        "calendar_index_full_month" => calendar_index_case(vec![s("January 2, 2024")]),
        "calendar_index_jan" => calendar_index_case(vec![s("Jan 2 2024"), s("Jan 3 2024")]),
        "calendar_index_short_year" => calendar_index_case(vec![s("24-01-02")]),
        "calendar_index_nanoseconds" => {
            calendar_index_case(vec![s("2024-01-02T00:00:00.123456789Z")])
        }
        "parse_history_format_leading_null" => parse_history_case(
            serde_json::json!([
                [null, "10.0", "11.0", "12.0", "9.0", "100.0"],
                ["2024/01/02", "10.5", "11.5", "12.5", "9.5", "101.0"],
                ["2024-01-03", "10.5", "11.5", "12.5", "9.5", "102.0"]
            ]),
            "2024-01-01",
            "2024-01-05",
        ),
        other => panic!("unknown case {other}"),
    }
}

fn s(text: &str) -> PyJson {
    PyJson::Str(text.to_string())
}

fn float(value: f64) -> PyJson {
    PyJson::Float(value)
}

fn row(entries: Vec<(&str, PyJson)>) -> PyJson {
    py_obj(entries)
}

fn hex_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    (0..bytes.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

struct SlowSource {
    delay_ms: u64,
}

impl AkSource for SlowSource {
    fn fetch(&self, _call: &AkCall) -> Result<Vec<PyJson>, ProviderError> {
        std::thread::sleep(std::time::Duration::from_millis(self.delay_ms));
        Ok(Vec::new())
    }
}

const CASES: [&str; 136] = [
    "news_global",
    "news_stock",
    "disclosures_company",
    "disclosures_fund",
    "research",
    "history",
    "history_invalid",
    "calendar",
    "calendar_timeout",
    "calendar_provider_error",
    "quotes_success",
    "quotes_partial",
    "quotes_error",
    "tencent_hfq",
    "tencent_day_only",
    "tencent_daily_fallback",
    "parse_history",
    "alloc_rebalance",
    "alloc_wait",
    "alloc_integer_history",
    "alloc_short_week",
    "alloc_snapshot",
    "alloc_snapshot_changed",
    "alloc_blocked",
    "alloc_bad_calendar",
    "screen_ok",
    "screen_failure",
    "screen_quote_failure",
    "screen_no_selection",
    "tencent_hfq_oversize",
    "tencent_hfq_non_object",
    "history_data_null",
    "history_data_foo",
    "history_klines_str",
    "history_klines_obj",
    "history_ragged_rows",
    "fast_news_null_title",
    "fast_news_null_showtime",
    "fast_news_null_summary",
    "fast_news_null_code",
    "fast_news_missing_code",
    "stock_news_null_title",
    "stock_news_null_code",
    "stock_news_missing_code",
    "stock_news_multibyte_tail",
    "null_containers",
    "notice_multicode_without_a",
    "notice_page_with_bad_columns",
    "notice_missing_fields",
    "notice_numeric_codes",
    "research_all_null_forecast",
    "research_mixed_numeric",
    "research_precision",
    "research_inf_raw",
    "research_page2_data_null",
    "research_missing_infocode",
    "research_total_page_zero",
    "fund_short_row",
    "fund_data_null",
    "fund_numeric_id",
    "quotes_gbk_80",
    "quotes_gbk_a140",
    "quotes_gbk_fefe",
    "quotes_fullwidth_code",
    "parse_history_duplicate_nan",
    "parse_history_empty_numeric",
    "parse_history_nonmidnight_bound",
    "parse_history_bounds",
    "format_quotes_dupes",
    "utils_time_forms",
    "utils_date_forms",
    "research_page_dict_lists",
    "research_page_list_x",
    "research_page_empty_dict",
    "research_index_field",
    "research_bigint",
    "research_precision_edges",
    "fast_news_empty_object",
    "fast_news_dict_lists",
    "stock_news_numeric_title",
    "stock_news_numeric_code",
    "notice_columns_string",
    "notice_ann_type_int",
    "notice_ann_type_missing",
    "notice_codes_dict",
    "notice_codes_cols_missing",
    "notice_hits_fraction",
    "notice_hits_negative",
    "fund_dict_lists",
    "fund_mixed_dates",
    "quotes_fullwidth_fields",
    "format_quotes_empty_date",
    "utils_time_forms_2",
    "calendar_nonmidnight",
    "calendar_tzaware",
    "calendar_int_dates",
    "history_integer_strings",
    "parse_history_integer_strings",
    "parse_history_date_forms",
    "parse_history_bound_forms",
    "calendar_malformed_truncated",
    "calendar_malformed_illegal_char",
    "calendar_malformed_undefined",
    "calendar_malformed_wrong_dispatch",
    "parse_history_month_names",
    "parse_history_short_years",
    "parse_history_short_years_mdy",
    "parse_history_bound_month_names",
    "parse_history_format_mismatch_slash_dash",
    "parse_history_format_mismatch_month_order",
    "parse_history_format_extra_time",
    "parse_history_format_consistent_nonpadded",
    "parse_history_format_leading_null",
    "history_mixed_int_volume",
    "parse_history_mixed_int_volume",
    "alloc_integer_history_mixed",
    "research_numeric_unicode_digits",
    "research_precision_ties_extended",
    "calendar_quoted_payload",
    "fast_news_empty_dict_lists",
    "research_empty_dict_lists",
    "parse_history_full_month_names",
    "parse_history_full_month_nocomma",
    "parse_history_full_month_time",
    "parse_history_abbr_dot",
    "parse_history_mdy_4digit_year",
    "parse_history_rfc2822",
    "parse_history_tz_naive_mismatch",
    "parse_history_month_time_mismatch",
    "calendar_index_mixed_formats",
    "calendar_index_tz_naive",
    "calendar_index_mixed_offsets",
    "calendar_index_full_month",
    "calendar_index_jan",
    "calendar_index_short_year",
    "calendar_index_nanoseconds",
];

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--calendar-batch") {
        let path = args
            .get(2)
            .expect("--calendar-batch needs an input JSON file");
        let text = std::fs::read_to_string(path).expect("read payload list");
        let payloads: Vec<String> = serde_json::from_str(&text).expect("payload JSON array");
        let results: Vec<PyJson> = payloads
            .iter()
            .map(
                |payload| match qagent_data::calendar_decode::decode_payload(payload) {
                    Ok(dates) => py_obj(vec![
                        ("ok", PyJson::Bool(true)),
                        (
                            "dates",
                            PyJson::Array(dates.into_iter().map(PyJson::Str).collect()),
                        ),
                    ]),
                    Err(error) => py_obj(vec![
                        ("ok", PyJson::Bool(false)),
                        ("detail", PyJson::Str(error.detail.to_string())),
                    ]),
                },
            )
            .collect();
        println!("{}", PyJson::Array(results).dumps());
        return;
    }
    let requested: Vec<String> = match args.get(1).map(String::as_str) {
        None | Some("all") => CASES.iter().map(|c| (*c).to_string()).collect(),
        Some(list) => list.split(',').map(str::to_string).collect(),
    };
    let mut map: HashMap<&str, ()> = HashMap::new();
    for case in &requested {
        map.insert(case.as_str(), ());
    }
    for case in CASES {
        if !map.contains_key(case) {
            continue;
        }
        let output = run(case);
        let line = py_obj(vec![
            ("id", PyJson::Str(case.to_string())),
            ("output", output),
        ]);
        println!("{}", line.dumps());
    }
}
