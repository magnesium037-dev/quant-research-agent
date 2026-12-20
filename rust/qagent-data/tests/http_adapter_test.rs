//! Offline HTTP-adapter tests: the seven AKShare-compatible endpoints and the Tencent
//! snapshot/hfq endpoints, driven by synthetic raw fixtures and a scripted transport.
//! Each test asserts both the raw-response mapping and the outbound request shape
//! (URL, query values, headers, timeout/caps).

use std::sync::Arc;

use qagent_data::ak::{AkSource, HttpAkSource};
use qagent_data::client::parse_tencent_quotes;
use qagent_data::time::{FixedClock, PyDateTime};
use qagent_data::transport::{ScriptedResponse, ScriptedTransport, TransportError};
use qagent_data::value::PyJson;
use qagent_data::{DataClient, DataError};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap_or_else(|error| panic!("fixture {name}: {error}"))
}

fn utc(y: i16, mo: u8, d: u8) -> FixedClock {
    FixedClock(PyDateTime::utc_midnight(y, mo, d))
}

fn client_with(
    responses: Vec<ScriptedResponse>,
    clock: FixedClock,
) -> (DataClient, Arc<ScriptedTransport>) {
    let transport = Arc::new(ScriptedTransport::new(responses));
    let source = Arc::new(HttpAkSource::new(transport.clone(), Arc::new(clock)));
    let client = DataClient::new(source, transport.clone(), Arc::new(clock));
    (client, transport)
}

fn error_of<T: std::fmt::Debug>(result: Result<T, DataError>) -> (String, String) {
    let error = result.expect_err("expected error");
    (error.class_name().to_string(), error.message().to_string())
}

#[test]
fn fast_news_endpoint_maps_and_filters() {
    let (client, transport) = client_with(
        vec![ScriptedResponse::ok(fixture("fast_news.json"))],
        utc(2026, 9, 17),
    );
    let result = client.get_news("", 7, 20).unwrap();
    let titles: Vec<&str> = result
        .items
        .iter()
        .map(|item| item.title.as_str())
        .collect();
    assert_eq!(titles, vec!["快讯五", "快讯一"]);
    assert_eq!(
        result.items[0].published_at.as_deref(),
        Some("2026-09-16T12:00:00+08:00")
    );
    assert_eq!(result.items[0].content, "摘要五");
    assert_eq!(
        result.items[0].url,
        PyJson::Str("https://finance.eastmoney.com/a/202609160005.html".to_string())
    );
    assert_eq!(result.source, "AKShare/stock_info_global_em");
    assert!(result
        .warnings
        .iter()
        .any(|warning| warning.contains("future-dated")));
    assert!(result
        .warnings
        .iter()
        .any(|warning| warning.contains("unknown publication time")));
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].url,
        "https://np-weblist.eastmoney.com/comm/web/getFastNewsList?client=web&biz=web_724&fastColumn=102&sortEnd=&pageSize=200&req_trace=1710315450384"
    );
    assert!(requests[0].headers.is_empty());
    // Per-request timeout is 300 s so the outer `_call` 30 s deadline wins (Python has no
    // per-request timeout for this endpoint).
    assert_eq!(requests[0].timeout, std::time::Duration::from_secs(300));
}

#[test]
fn stock_news_endpoint_cleans_markup_and_jsonp() {
    let (client, transport) = client_with(
        vec![ScriptedResponse::ok(fixture("stock_news.txt"))],
        utc(2026, 9, 17),
    );
    let result = client.get_news("510300", 7, 20).unwrap();
    assert_eq!(result.items.len(), 2);
    let first = &result.items[0];
    assert_eq!(first.title, "中芯 国际 测试 快讯");
    assert_eq!(first.content, "正文重点第二行 继续");
    assert_eq!(first.source_type, "news");
    assert_eq!(first.content_status, "summary");
    assert_eq!(
        first.url,
        PyJson::Str("http://finance.eastmoney.com/a/202609161235.html".to_string())
    );
    let PyJson::Object(raw) = &first.raw else {
        panic!()
    };
    let keys: Vec<&str> = raw.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            "关键词",
            "新闻标题",
            "新闻内容",
            "发布时间",
            "文章来源",
            "新闻链接"
        ]
    );
    assert_eq!(
        first.published_at.as_deref(),
        Some("2026-09-16T10:00:00+08:00")
    );
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0]
        .url
        .starts_with("https://search-api-web.eastmoney.com/search/jsonp?cb=jQuery35101792940631092459_1764599530165&param="));
    assert!(requests[0].url.contains("keyword%22%3A+%22510300%22"));
    assert!(requests[0].url.ends_with("&_=1764599530176"));
    assert!(requests[0]
        .headers
        .iter()
        .any(|(name, value)| name == "Referer"
            && value == "https://so.eastmoney.com/news/s?keyword=510300"));
    assert!(requests[0]
        .headers
        .iter()
        .any(|(name, _)| name == "User-Agent"));
}

#[test]
fn etf_history_endpoint_requests_hfq_and_maps_rows() {
    let (client, transport) = client_with(
        vec![ScriptedResponse::ok(fixture("etf_history.json"))],
        utc(2026, 9, 17),
    );
    let frame = client
        .get_history("510300", "2024-01-01", "2024-01-05", "hfq")
        .unwrap();
    assert_eq!(
        frame.rows(),
        vec![
            vec![1.0, 2.0, 1.0, 2.0, 100.0],
            vec![2.0, 3.0, 1.0, 2.0, 200.0]
        ]
    );
    let requests = transport.requests();
    assert_eq!(
        requests[0].url,
        "https://push2his.eastmoney.com/api/qt/stock/kline/get?fields1=f1%2Cf2%2Cf3%2Cf4%2Cf5%2Cf6&fields2=f51%2Cf52%2Cf53%2Cf54%2Cf55%2Cf56%2Cf57%2Cf58%2Cf59%2Cf60%2Cf61%2Cf116&ut=7eea3edcaed734bea9cbfc24409ed989&klt=101&fqt=2&beg=20240101&end=20240105&secid=1.510300"
    );
    // AKShare passes timeout=15 for this endpoint.
    assert_eq!(requests[0].timeout, std::time::Duration::from_secs(15));

    let (client, _) = client_with(
        vec![ScriptedResponse::ok(fixture("etf_history_empty.json"))],
        utc(2026, 9, 17),
    );
    let (class, message) =
        error_of(client.get_history("510300", "2024-01-01", "2024-01-05", "hfq"));
    assert_eq!(class, "ValueError");
    assert_eq!(message, "ETF history is empty or missing required columns");
}

#[test]
fn notice_endpoint_paginates_and_maps_company_disclosures() {
    let (client, transport) = client_with(
        vec![
            ScriptedResponse::ok(fixture("notice_initial.json")),
            ScriptedResponse::ok(fixture("notice_page1.json")),
            ScriptedResponse::ok(fixture("notice_page2.json")),
        ],
        utc(2026, 9, 17),
    );
    let result = client
        .get_disclosures("600519", "company", "2026-09-01", "2026-09-30", 20)
        .unwrap();
    let titles: Vec<&str> = result
        .items
        .iter()
        .map(|item| item.title.as_str())
        .collect();
    assert_eq!(titles, vec!["关于分红方案的公告", "关于回购进展的公告"]);
    let first = &result.items[0];
    assert_eq!(first.source_type, "disclosure_directory");
    assert_eq!(first.content_status, "directory");
    assert_eq!(
        first.url,
        PyJson::Str("https://data.eastmoney.com/notices/detail/600519/AN001.html".to_string())
    );
    assert_eq!(
        first.published_at.as_deref(),
        Some("2026-09-10T00:00:00+08:00")
    );
    assert_eq!(
        qagent_data::value::get(&first.raw, "代码"),
        Some(&PyJson::Str("600519".to_string()))
    );
    assert_eq!(
        qagent_data::value::get(&first.raw, "名称"),
        Some(&PyJson::Str("贵州茅台".to_string()))
    );
    assert_eq!(
        qagent_data::value::get(&first.raw, "公告类型"),
        Some(&PyJson::Str("重大事项".to_string()))
    );
    assert_eq!(
        qagent_data::value::get(&first.raw, "公告日期"),
        Some(&PyJson::Str("2026-09-10T00:00:00.000".to_string()))
    );
    let requests = transport.requests();
    assert_eq!(requests.len(), 3);
    for (index, request) in requests.iter().enumerate() {
        assert!(request.url.starts_with(
            "https://np-anotice-stock.eastmoney.com/api/security/ann?sr=-1&page_size=100&page_index="
        ));
        assert!(request.url.contains("ann_type=A&client_source=web&f_node=0&s_node=0&stock_list=600519&begin_time=20260901&end_time=20260930"));
        let _ = index;
    }
    assert!(requests[0].url.contains("page_index=1"));
    assert!(requests[1].url.contains("page_index=1"));
    assert!(requests[2].url.contains("page_index=2"));
}

#[test]
fn research_endpoint_paginates_and_maps_report_directory() {
    let (client, transport) = client_with(
        vec![
            ScriptedResponse::ok(fixture("research_initial.json")),
            ScriptedResponse::ok(fixture("research_page1.json")),
            ScriptedResponse::ok(fixture("research_page2.json")),
        ],
        utc(2026, 9, 17),
    );
    let result = client.get_research_reports("600519", 20).unwrap();
    let titles: Vec<&str> = result
        .items
        .iter()
        .map(|item| item.title.as_str())
        .collect();
    assert_eq!(titles, vec!["半年报点评", "深度报告"]);
    let first = &result.items[0];
    assert_eq!(first.source_type, "analyst_opinion");
    assert_eq!(first.content_status, "directory");
    assert_eq!(
        first.url,
        PyJson::Str("https://pdf.dfcfw.com/pdf/H3_INFO001_1.pdf".to_string())
    );
    assert_eq!(
        first.published_at.as_deref(),
        Some("2026-09-05T00:00:00+08:00")
    );
    assert_eq!(
        qagent_data::value::get(&first.raw, "序号"),
        Some(&PyJson::Int(1))
    );
    assert_eq!(
        qagent_data::value::get(&first.raw, "近一月个股研报数"),
        Some(&PyJson::Int(12))
    );
    assert_eq!(
        qagent_data::value::get(&first.raw, "2026-盈利预测-收益"),
        Some(&PyJson::Float(30.5))
    );
    assert_eq!(
        qagent_data::value::get(&first.raw, "东财评级"),
        Some(&PyJson::Str("买入".to_string()))
    );
    let requests = transport.requests();
    assert_eq!(requests.len(), 3);
    assert!(requests[0].url.starts_with("https://reportapi.eastmoney.com/report/list?industryCode=%2A&pageSize=5000&industry=%2A&rating=%2A&ratingChange=%2A&beginTime=2000-01-01&endTime=2027-01-01&pageNo=1"));
    assert!(requests[0].url.contains("&code=600519&"));
    assert!(requests[1].url.contains("pageNo=1"));
    assert!(requests[2].url.contains("pageNo=2"));
}

#[test]
fn fund_endpoint_maps_periodic_reports_without_invented_urls() {
    let (client, transport) = client_with(
        vec![ScriptedResponse::ok(fixture("fund_jjgg.json"))],
        utc(2026, 9, 17),
    );
    let result = client
        .get_disclosures("510300", "fund", "", "", 20)
        .unwrap();
    let titles: Vec<&str> = result
        .items
        .iter()
        .map(|item| item.title.as_str())
        .collect();
    assert_eq!(
        titles,
        vec!["2026年第二季度报告", "2026年第一季度报告", "2025年年度报告"]
    );
    for item in &result.items {
        assert!(matches!(item.url, PyJson::Null));
        assert_eq!(item.content_status, "directory");
    }
    assert_eq!(
        qagent_data::value::get(&result.items[0].raw, "报告ID"),
        Some(&PyJson::Str("RID001".to_string()))
    );
    assert_eq!(
        qagent_data::value::get(&result.items[0].raw, "公告日期"),
        Some(&PyJson::Str("2026-06-30T00:00:00.000".to_string()))
    );
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0]
        .url
        .starts_with("http://api.fund.eastmoney.com/f10/JJGG?fundcode=510300&pageIndex=1&pageSize=1000&type=3&_="));
    assert!(requests[0]
        .headers
        .iter()
        .any(|(name, value)| name == "Referer"
            && value == "http://fundf10.eastmoney.com/jjgg_510300_3.html"));
}

#[test]
fn calendar_endpoint_decodes_sina_payload_offline() {
    let (client, transport) = client_with(
        vec![ScriptedResponse::ok(fixture("calendar.txt"))],
        utc(2026, 9, 17),
    );
    let calendar = client.get_calendar().unwrap();
    let dates: Vec<String> = calendar
        .dates()
        .iter()
        .map(|date| qagent_data::time::format_date(*date))
        .collect();
    assert_eq!(dates[0], "1992-05-04");
    assert_eq!(dates.len(), 14);
    assert!(dates.contains(&"2024-01-17".to_string()));
    assert!(!dates.contains(&"2024-01-10".to_string()));
    let requests = transport.requests();
    assert_eq!(
        requests[0].url,
        "https://finance.sina.com.cn/realstock/company/klc_td_sh.txt"
    );
    assert_eq!(requests[0].timeout, std::time::Duration::from_secs(300));
}

#[test]
fn quotes_endpoint_decodes_gbk_fixture() {
    let raw = fixture("quotes.gbk");
    let parsed = parse_tencent_quotes(&raw).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].symbol, "510300");
    assert_eq!(parsed[0].name, "沪深300ETF");
    assert_eq!(parsed[0].latest_price, None);
    assert_eq!(parsed[1].symbol, "510500");
    assert_eq!(parsed[1].latest_price, Some(1.0));

    let (client, transport) = client_with(vec![ScriptedResponse::ok(raw)], utc(2026, 9, 18));
    let result = client
        .get_quotes(&["510300".to_string(), "510500".to_string()])
        .unwrap();
    assert_eq!(result.status, "success");
    assert_eq!(result.data_date.as_deref(), Some("2026-09-18"));
    assert_eq!(result.data[0].name, "沪深300ETF");
    assert_eq!(result.data[0].latest_price, None);
    assert_eq!(
        result.requested_symbols,
        vec!["510300".to_string(), "510500".to_string()]
    );
    let requests = transport.requests();
    assert_eq!(requests[0].url, "https://qt.gtimg.cn/q=sh510300,sh510500");
}

#[test]
fn tencent_hfq_endpoint_uses_raw_fixture() {
    let (client, transport) = client_with(
        vec![ScriptedResponse::ok(fixture("tencent_hfq.json"))],
        utc(2026, 9, 21),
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
    assert_eq!(
        frame.attrs.source,
        "Tencent Finance/web.ifzq.gtimg.cn/hfqday"
    );
    let requests = transport.requests();
    assert_eq!(
        requests[0].url,
        "https://web.ifzq.gtimg.cn/appstock/app/fqkline/get?param=sh510300,day,2024-01-01,2024-01-03,640,hfq"
    );
    assert_eq!(requests[0].timeout, std::time::Duration::from_secs(5));

    let (client, _) = client_with(
        vec![ScriptedResponse::ok(fixture("tencent_day_only.json"))],
        utc(2026, 9, 21),
    );
    let (class, message) =
        error_of(client.get_tencent_history("510300", "2024-01-01", "2024-01-03", "hfq"));
    assert_eq!(class, "ValueError");
    assert_eq!(message, "Tencent hfq history unavailable or invalid");
}

#[test]
fn http_status_and_transport_errors_map_to_original_texts() {
    // AKShare endpoint: non-2xx becomes a provider failure with HTTPError.
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedResponse::Body {
        status: 500,
        bytes: b"error".to_vec(),
    }]));
    let source = Arc::new(HttpAkSource::new(
        transport.clone(),
        Arc::new(utc(2026, 9, 17)),
    ));
    let result = source.fetch(&qagent_data::AkCall::ToolTradeDateHistSina);
    let error = result.expect_err("expected provider error");
    assert_eq!(error.detail, "HTTPError");

    // Transport failure: connection error surfaces as ConnectionError detail.
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedResponse::error(
        "URLError",
    )]));
    let source = Arc::new(HttpAkSource::new(
        transport.clone(),
        Arc::new(utc(2026, 9, 17)),
    ));
    let error = source
        .fetch(&qagent_data::AkCall::ToolTradeDateHistSina)
        .expect_err("expected provider error");
    assert_eq!(error.detail, "ConnectionError");

    // Tencent quote: transport timeout keeps the original wrapper text.
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedResponse::error(
        "TimeoutError",
    )]));
    let source = Arc::new(HttpAkSource::new(
        transport.clone(),
        Arc::new(utc(2026, 9, 18)),
    ));
    let client = DataClient::new(source, transport, Arc::new(utc(2026, 9, 18)));
    let (class, message) = error_of(client.get_quotes(&["510300".to_string()]));
    assert_eq!(class, "ValueError");
    assert_eq!(message, "Tencent realtime quotes failed (TimeoutError)");

    // Tencent hfq: transport failure keeps the "failed (type)" form.
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedResponse::error(
        "TimeoutError",
    )]));
    let source = Arc::new(HttpAkSource::new(
        transport.clone(),
        Arc::new(utc(2026, 9, 18)),
    ));
    let client = DataClient::new(source, transport, Arc::new(utc(2026, 9, 18)));
    let (class, message) =
        error_of(client.get_tencent_history("510300", "2024-01-01", "2024-01-03", "hfq"));
    assert_eq!(class, "ValueError");
    assert_eq!(message, "Tencent hfq history failed (TimeoutError)");

    // No retry: exactly one request was recorded per call.
    let transport = Arc::new(ScriptedTransport::new(Vec::<ScriptedResponse>::new()));
    let source = Arc::new(HttpAkSource::new(
        transport.clone(),
        Arc::new(utc(2026, 9, 18)),
    ));
    let _ = source.fetch(&qagent_data::AkCall::StockInfoGlobalEm);
    assert_eq!(transport.requests().len(), 1);
    assert_eq!(transport.remaining(), 0);
    let _ = std::marker::PhantomData::<TransportError>;
}

// --- REVIEW P0/P1 regressions --------------------------------------------------

#[test]
fn tencent_hfq_oversize_bytes_map_to_unavailable() {
    // 2,000,001 bytes: the transport cap returns TooLarge, which `get_tencent_history`
    // must collapse to "unavailable or invalid" like the original's >2,000,000 ValueError.
    let (client, _) = client_with(
        vec![ScriptedResponse::ok(fixture("tencent_hfq_oversize.bin"))],
        utc(2026, 9, 21),
    );
    let (class, message) =
        error_of(client.get_tencent_history("510300", "2024-01-01", "2024-01-03", "hfq"));
    assert_eq!(class, "ValueError");
    assert_eq!(message, "Tencent hfq history unavailable or invalid");
}

#[test]
fn tencent_hfq_non_object_payloads_are_attribute_errors() {
    for name in ["tencent_null.json", "tencent_list.json", "tencent_str.json"] {
        let (client, _) = client_with(vec![ScriptedResponse::ok(fixture(name))], utc(2026, 9, 21));
        let (class, message) =
            error_of(client.get_tencent_history("510300", "2024-01-01", "2024-01-03", "hfq"));
        assert_eq!(class, "ValueError", "{name}");
        assert_eq!(
            message, "Tencent hfq history failed (AttributeError)",
            "{name}"
        );
    }
    // Direct `parse_history` exposes the Python-style AttributeError with the type name.
    let payload = qagent_data::value::json_to_py(&serde_json::json!([]));
    let error = qagent_data::parse_history(
        &payload,
        "510300",
        "2024-01-01",
        "2024-01-03",
        "2026-09-21T00:00:00+00:00",
    )
    .expect_err("list payload");
    assert_eq!(error.class_name(), "AttributeError");
    assert_eq!(error.message(), "'list' object has no attribute 'get'");
}

#[test]
fn etf_history_secid_uses_akshare_market_id_rules() {
    let (client, transport) = client_with(
        vec![
            ScriptedResponse::ok(fixture("etf_history.json")),
            ScriptedResponse::ok(fixture("etf_history.json")),
            ScriptedResponse::ok(fixture("etf_history.json")),
            ScriptedResponse::ok(fixture("etf_history.json")),
        ],
        utc(2026, 9, 17),
    );
    for symbol in ["430047", "159915", "588000", "830001"] {
        client
            .get_history(symbol, "2024-01-01", "2024-01-05", "hfq")
            .unwrap_or_else(|error| panic!("{symbol}: {error}"));
    }
    let urls: Vec<String> = transport.requests().into_iter().map(|r| r.url).collect();
    // AKShare `get_market_id`: 5/6 -> 1; 0/1/2/3 -> 0; other leading digits (4/7/8/9) -> 1.
    assert!(urls[0].ends_with("&secid=1.430047"), "{}", urls[0]);
    assert!(urls[1].ends_with("&secid=0.159915"), "{}", urls[1]);
    assert!(urls[2].ends_with("&secid=1.588000"), "{}", urls[2]);
    assert!(urls[3].ends_with("&secid=1.830001"), "{}", urls[3]);
}

#[test]
fn invalid_gbk_bytes_are_rejected_like_cpython() {
    for (name, hex) in [
        ("quotes_gbk_80.gbk", "80"),
        ("quotes_gbk_a140.gbk", "a140"),
        ("quotes_gbk_fefe.gbk", "fefe"),
    ] {
        let raw = fixture(name);
        let error = qagent_data::parse_tencent_quotes(&raw).expect_err("invalid GBK pair");
        assert_eq!(error.class_name(), "UnicodeDecodeError", "{hex}");
        let (client, _) = client_with(vec![ScriptedResponse::ok(raw)], utc(2026, 9, 18));
        let (class, message) = error_of(client.get_quotes(&["510300".to_string()]));
        assert_eq!(class, "ValueError");
        assert_eq!(
            message, "Tencent realtime quotes failed (UnicodeDecodeError)",
            "{hex}"
        );
    }
    // Full-width digits match Python's Unicode-aware `\d{6}` regex.
    let (client, _) = client_with(
        vec![ScriptedResponse::ok(fixture("quotes_fullwidth.gbk"))],
        utc(2026, 9, 18),
    );
    let result = client.get_quotes(&["510300".to_string()]).unwrap();
    assert_eq!(result.status, "partial_success");
    assert_eq!(result.data[0].symbol, "５１０３００");
    assert_eq!(result.missing, vec!["510300".to_string()]);
}

#[test]
fn stock_news_multibyte_tail_is_a_json_error_not_a_panic() {
    let (client, _) = client_with(
        vec![ScriptedResponse::ok(fixture(
            "stock_news_multibyte_tail.txt",
        ))],
        utc(2026, 9, 17),
    );
    let (class, message) = error_of(client.get_news("510300", 7, 20));
    assert_eq!(class, "ValueError");
    assert_eq!(
        message,
        "AKShare stock_news_em failed (JSONDecodeError); no data available"
    );
}

#[test]
fn research_raw_rounds_nonfinite_to_null_and_uses_pandas_precision() {
    let (client, _) = client_with(
        vec![
            ScriptedResponse::ok(fixture("research_inf_initial.json")),
            ScriptedResponse::ok(fixture("research_inf_page1.json")),
        ],
        utc(2026, 9, 17),
    );
    let result = client.get_research_reports("600519", 20).unwrap();
    // Rows are sorted by date descending; both rows share 2026-09-05 → stable original order.
    let first = &result.items[0].raw;
    let get = |key: &str| qagent_data::value::get_raw(first, key).cloned();
    assert_eq!(get("近一月个股研报数"), Some(PyJson::Int(1))); // [true, 12] -> int64 [1, 12]
    assert_eq!(get("2026-盈利预测-收益"), Some(PyJson::Null)); // 1e999 -> inf -> null
    assert_eq!(get("2026-盈利预测-市盈率"), Some(PyJson::Null)); // "Inf" -> inf -> null
    assert_eq!(get("2027-盈利预测-收益"), Some(PyJson::Null)); // "1e999" -> NaN -> null
    assert_eq!(get("2027-盈利预测-市盈率"), Some(PyJson::Null)); // "-Infinity" -> -inf -> null
    assert_eq!(get("2028-盈利预测-收益"), Some(PyJson::Float(30.5)));
    assert_eq!(
        get("2028-盈利预测-市盈率"),
        Some(PyJson::Float(0.123456789))
    );
    assert_eq!(get("股票代码"), Some(PyJson::Int(600519)));
    let text = result.to_json();
    assert!(!text.contains("Infinity") && !text.contains("NaN"));
}
