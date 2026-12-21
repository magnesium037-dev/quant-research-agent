//! Pure Rust port of `src/qagent/data.py` and `src/qagent/paper_data.py` (ADR-007 direct
//! port; no PyO3, no Python runtime, no AKShare Python package).
//!
//! The crate is an offline-testable market-data and information-directory layer:
//!
//! * seven AKShare-compatible endpoints are called over direct HTTP (`reqwest` + rustls)
//!   through an injected [`transport::HttpTransport`] and mapped by [`ak::HttpAkSource`];
//! * Tencent realtime snapshots (GBK) and hfq daily history are parsed and validated
//!   locally, with no fallback to unadjusted/qfq data;
//! * the Sina trading calendar payload is decoded by a pure-Rust port of the original
//!   packed-JS decoder ([`calendar_decode`]);
//! * `get_news` / `get_disclosures` / `get_research_reports` keep the original envelope,
//!   directory/summary status, freshness and missing-time semantics;
//! * `get_history` returns a typed `qagent_core::DailyFrame` plus the original DataFrame
//!   attrs ([`client::HistoryFrame`]), and `get_calendar` returns
//!   `qagent_core::TradingCalendar`;
//! * `get_etf_allocation` / `screen_etfs` reuse `qagent-core`'s strategy rules with
//!   `data.py`'s same-source hfq bars, W-FRI weekly schedule and canonical snapshot hash.
//!
//! Provider (`AkSource`), transport (`HttpTransport`) and time (`Clock`) are injected;
//! nothing in unit tests or the differential harness touches the network. Tests use
//! scripted fixtures, and `tests/differential.py` compares byte-for-byte against the
//! original Python implementation (with `_call` / `urlopen` / `_now` / AKShare HTTP
//! mocked offline).

#![forbid(unsafe_code)]

pub mod ak;
pub mod allocation;
pub mod calendar_decode;
pub mod client;
pub mod error;
pub mod gbk_reject;
pub mod paper_data;
pub mod time;
pub mod transport;
pub mod value;

pub use ak::{AkCall, AkSource, Endpoints, HttpAkSource, ScriptedAkSource};
pub use allocation::{get_etf_allocation, screen_etfs, AllocationResult, MarketData};
pub use calendar_decode::{decode_calendar_response, decode_trade_dates};
pub use client::{
    format_quotes_for_llm, parse_tencent_quotes, CalendarIndex, CalendarStamp, CatalogItem,
    CatalogResult, DataClient, HistoryAttrs, HistoryFrame, QuoteItem, QuotesResult, ETF_UNIVERSE,
    QUOTE_SOURCE, SOURCE_CALENDAR, SOURCE_HISTORY,
};
pub use error::{DataError, ProviderError};
pub use gbk_reject::decode_gbk_strict;
pub use paper_data::{parse_history, SOURCE_TENCENT_HISTORY, TENCENT_LIMITATION};
pub use time::{Clock, FixedClock, PyDateTime, SystemClock, MARKET_OFFSET};
pub use transport::{
    HttpRequest, HttpResponse, HttpTransport, ReqwestTransport, ScriptedResponse,
    ScriptedTransport, TransportError,
};
pub use value::PyJson;

/// `CALL_TIMEOUT` (seconds) from `data.py` (Python `int` 30).
pub const CALL_TIMEOUT: u64 = 30;
/// `QUOTE_TIMEOUT` (seconds) from `data.py`.
pub const QUOTE_TIMEOUT: u64 = 5;
/// `QUOTE_URL` from `data.py`.
pub const QUOTE_URL: &str = "https://qt.gtimg.cn/q=";
/// `KLINE_URL` from `data.py`.
pub const KLINE_URL: &str = "https://web.ifzq.gtimg.cn/appstock/app/fqkline/get?param=";
/// `APIS` allow-list from `data.py`.
pub const APIS: [&str; 7] = [
    "stock_info_global_em",
    "stock_news_em",
    "fund_etf_hist_em",
    "stock_individual_notice_report",
    "stock_research_report_em",
    "fund_announcement_report_em",
    "tool_trade_date_hist_sina",
];
