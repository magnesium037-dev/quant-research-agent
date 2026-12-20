//! Direct port of `src/qagent/paper_data.py`: explicit hfq OHLCV adapter for Tencent
//! Finance (`web.ifzq.gtimg.cn`), plus the legacy internal `_fetch_tencent_daily`.
//!
//! Only `hfqday` is accepted; unadjusted `day` and `qfqday` never fall back. The public
//! `parse_history` raises the original per-check `ValueError` messages; the network entry
//! `get_tencent_history` collapses every `ValueError` (including size-limit and JSON/date
//! errors) into `ValueError("Tencent hfq history unavailable or invalid")` and network
//! failures into `ValueError("Tencent hfq history failed ({type})")`, matching the original
//! `try/except` shape.

use std::collections::HashSet;
use std::time::Duration;

use qagent_core::calendar::RawTimestamp;
use qagent_core::{DailyFrame, FrameInput, FrameTimestamp};

use crate::client::{check_symbol, HistoryAttrs, HistoryFrame};
use crate::error::DataError;
use crate::time::{format_date, parse_py_date, parse_python_time, PyDateTime};
use crate::transport::{HttpRequest, ReqwestTransport};
use crate::value::{
    get_raw, pandas_numeric_raise, pandas_timestamp, parse_json_bytes, python_str, PyJson,
};

/// Maximum `hfqday` rows for one request (`len(rows) > 640` is rejected).
pub const MAX_HFQ_ROWS: usize = 640;
/// Tencent history response byte limit (`read(2_000_001)` then `> 2_000_000`).
pub const MAX_RESPONSE_BYTES: usize = 2_000_000;
/// Source label for Tencent hfq history.
pub const SOURCE_TENCENT_HISTORY: &str = "Tencent Finance/web.ifzq.gtimg.cn/hfqday";
/// Limitation note carried in attrs.
pub const TENCENT_LIMITATION: &str =
    "Retrospectively downloaded adjusted research prices, not a point-in-time archive";

fn market_symbol(symbol: &str) -> String {
    if symbol.starts_with('5') {
        format!("sh{symbol}")
    } else {
        format!("sz{symbol}")
    }
}

fn unavailable() -> DataError {
    DataError::value("Tencent hfq OHLCV unavailable; no other price basis is accepted")
}

fn invalid_frame() -> DataError {
    DataError::value("Invalid Tencent hfq OHLCV or date range")
}

fn parse_bound(value: &str) -> Result<jiff::civil::Date, DataError> {
    if let Ok(date) = parse_py_date(value) {
        return Ok(date);
    }
    parse_python_time(value)
        .map(|stamp| stamp.date())
        .ok_or_else(|| {
            DataError::other(
                "DateParseError",
                format!("Unknown datetime string format, unable to parse: {value}, at position 0"),
            )
        })
}

/// `paper_data._parse_history(payload, symbol, start, end)`.
///
/// `payload` is the parsed JSON response. Row order is `[Date, Open, Close, High, Low,
/// Volume]`; output columns are `Open, High, Low, Close, Volume`.
pub fn parse_history(
    payload: &PyJson,
    symbol: &str,
    start: &str,
    end: &str,
    fetched_at: &str,
) -> Result<HistoryFrame, DataError> {
    let market = market_symbol(symbol);
    let data = match get_raw(payload, "data") {
        None => None,
        Some(PyJson::Object(_)) => get_raw(payload, "data"),
        Some(PyJson::Null) | Some(_) => {
            return Err(DataError::other(
                "AttributeError",
                "'NoneType' object has no attribute 'get'",
            ))
        }
    };
    let node = match data {
        None => None,
        Some(data) => match get_raw(data, &market) {
            None => None,
            Some(PyJson::Object(_)) => get_raw(data, &market),
            Some(PyJson::Null) | Some(_) => {
                return Err(DataError::other(
                    "AttributeError",
                    "'NoneType' object has no attribute 'get'",
                ))
            }
        },
    };
    let rows = node.and_then(|node| get_raw(node, "hfqday"));
    let rows = match rows {
        Some(PyJson::Array(rows)) => rows,
        _ => return Err(unavailable()),
    };
    if rows.is_empty() || rows.len() > MAX_HFQ_ROWS {
        return Err(unavailable());
    }
    // Row shape: exactly six cells, [Date, Open, Close, High, Low, Volume].
    let mut cells: Vec<[PyJson; 6]> = Vec::with_capacity(rows.len());
    for row in rows {
        let PyJson::Array(values) = row else {
            return Err(DataError::value("Invalid Tencent hfq daily row"));
        };
        if values.len() != 6 {
            return Err(DataError::value("Invalid Tencent hfq daily row"));
        }
        cells.push([
            values[0].clone(),
            values[1].clone(),
            values[2].clone(),
            values[3].clone(),
            values[4].clone(),
            values[5].clone(),
        ]);
    }
    let start_date = parse_bound(start)?;
    let end_date = parse_bound(end)?;
    let mut dates = Vec::with_capacity(cells.len());
    for (position, row) in cells.iter().enumerate() {
        let stamp = pandas_timestamp(&row[0], position)?;
        if stamp.nat {
            return Err(invalid_frame());
        }
        dates.push((stamp.date, stamp.midnight, stamp.tz_aware));
    }
    if dates.iter().collect::<HashSet<_>>().len() != dates.len() {
        return Err(invalid_frame());
    }
    // Columns after reorder: Open (row[1]), High (row[3]), Low (row[4]), Close (row[2]),
    // Volume (row[5]).
    let order = [1usize, 3, 4, 2, 5];
    let mut columns: Vec<Vec<f64>> = Vec::with_capacity(5);
    for source in order {
        let mut values = Vec::with_capacity(cells.len());
        for (position, row) in cells.iter().enumerate() {
            values.push(pandas_numeric_raise(&row[source], position)?);
        }
        columns.push(values);
    }
    let open = columns[0].clone();
    let high = columns[1].clone();
    let low = columns[2].clone();
    let close = columns[3].clone();
    let volume = columns[4].clone();
    let mut bad = dates.iter().any(|(date, midnight, tz_aware)| {
        !midnight || *tz_aware || *date < start_date || *date > end_date
    });
    for index in 0..cells.len() {
        if bad {
            break;
        }
        let row_values = [
            open[index],
            high[index],
            low[index],
            close[index],
            volume[index],
        ];
        if row_values
            .iter()
            .any(|value| !value.is_finite() || *value <= 0.0)
        {
            bad = true;
            break;
        }
        let max_open_close_low = open[index].max(close[index]).max(low[index]);
        let min_open_close_high = open[index].min(close[index]).min(high[index]);
        if high[index] < max_open_close_low || low[index] > min_open_close_high {
            bad = true;
            break;
        }
    }
    if bad {
        return Err(invalid_frame());
    }
    let mut order_indices: Vec<usize> = (0..cells.len()).collect();
    order_indices.sort_by_key(|index| dates[*index].0);
    let sorted_dates: Vec<jiff::civil::Date> = order_indices.iter().map(|i| dates[*i].0).collect();
    let frame = DailyFrame::from_dates(
        sorted_dates,
        order_indices.iter().map(|i| open[*i]).collect(),
        order_indices.iter().map(|i| high[*i]).collect(),
        order_indices.iter().map(|i| low[*i]).collect(),
        order_indices.iter().map(|i| close[*i]).collect(),
        order_indices.iter().map(|i| volume[*i]).collect(),
    )
    .map_err(DataError::from)?;
    Ok(HistoryFrame {
        frame,
        attrs: HistoryAttrs {
            source: SOURCE_TENCENT_HISTORY.to_string(),
            fetched_at: fetched_at.to_string(),
            adjust: "hfq".to_string(),
            symbol: symbol.to_string(),
            limitation: Some(TENCENT_LIMITATION.to_string()),
        },
    })
}

impl crate::client::DataClient {
    fn history_failure(&self, kind: &str) -> DataError {
        if matches!(
            kind,
            "ValueError"
                | "JSONDecodeError"
                | "UnicodeDecodeError"
                | "DateParseError"
                | "UnicodeError"
        ) {
            DataError::value("Tencent hfq history unavailable or invalid")
        } else {
            DataError::value(format!("Tencent hfq history failed ({kind})"))
        }
    }

    /// `paper_data.get_tencent_history(symbol, start, end, adjust="hfq")`.
    ///
    /// One bounded request (`timeout=5s`, `read(2_000_001)`, `> 2_000_000` rejected),
    /// explicit hfq selection, no retry and no fallback.
    pub fn get_tencent_history(
        &self,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> Result<HistoryFrame, DataError> {
        check_symbol(symbol)?;
        let start_date = parse_py_date(start)?;
        let end_date = parse_py_date(end)?;
        let start = format_date(start_date);
        let end = format_date(end_date);
        if start_date > end_date || adjust != "hfq" {
            return Err(DataError::value(
                "Require start <= end and hfq research prices",
            ));
        }
        let market = market_symbol(symbol);
        let param = crate::ak::percent_encode(&format!("{market},day,{start},{end},640,hfq"), ",");
        let url = format!("{}{}", self.endpoints.kline, param);
        let request = HttpRequest {
            url,
            headers: ReqwestTransport::tencent_headers(),
            timeout: self.quote_timeout,
            max_bytes: Some(MAX_RESPONSE_BYTES),
        };
        let response = match self.transport.get(&request) {
            Ok(response) => response,
            Err(error) => return Err(self.history_failure(&error.kind)),
        };
        if !(200..300).contains(&response.status) {
            return Err(self.history_failure("HTTPError"));
        }
        if response.body.len() > MAX_RESPONSE_BYTES {
            return Err(self.history_failure("ValueError"));
        }
        let text = match std::str::from_utf8(&response.body) {
            Ok(text) => text,
            Err(_) => return Err(self.history_failure("UnicodeDecodeError")),
        };
        let payload = match parse_json_bytes(text.as_bytes()) {
            Ok(payload) => payload,
            Err(_) => return Err(self.history_failure("JSONDecodeError")),
        };
        let fetched_at = self.clock().now_utc().isoformat();
        match parse_history(&payload, symbol, &start, &end, &fetched_at) {
            Ok(frame) => Ok(frame),
            Err(error) if error.is_value_error() => Err(DataError::value(
                "Tencent hfq history unavailable or invalid",
            )),
            Err(error) => Err(self.history_failure(error.class_name())),
        }
    }

    /// `_fetch_tencent_daily(symbol, count=70)`: legacy internal helper kept for parity.
    ///
    /// Requests `qfqday` (the original's internal shape) and refuses `day` so an
    /// unadjusted list can never be mistaken for adjusted history.
    pub fn fetch_tencent_daily(
        &self,
        symbol: &str,
        count: i64,
    ) -> Result<Vec<(String, f64)>, DataError> {
        let market = market_symbol(symbol);
        let param = crate::ak::percent_encode(&format!("{market},day,,,{count},qfq"), ",");
        let url = format!("{}{}", self.endpoints.kline, param);
        let request = HttpRequest {
            url,
            headers: ReqwestTransport::tencent_headers(),
            timeout: self.quote_timeout,
            max_bytes: Some(16 * 1024 * 1024),
        };
        let response = self.transport.get(&request).map_err(|error| {
            DataError::value(format!("Tencent daily history failed ({})", error.kind))
        })?;
        if !(200..300).contains(&response.status) {
            return Err(DataError::value("Tencent daily history failed (HTTPError)"));
        }
        let text = std::str::from_utf8(&response.body)
            .map_err(|_| DataError::value("Tencent daily history failed (UnicodeDecodeError)"))?;
        let payload = parse_json_bytes(text.as_bytes())
            .map_err(|_| DataError::value("Tencent daily history failed (JSONDecodeError)"))?;
        let node = match get_raw(&payload, "data") {
            Some(PyJson::Object(_)) => get_raw(&payload, "data"),
            None => None,
            Some(_) => {
                return Err(DataError::other(
                    "AttributeError",
                    "'NoneType' object has no attribute 'get'",
                ))
            }
        };
        let node = match node {
            None => None,
            Some(data) => match get_raw(data, &market) {
                Some(PyJson::Object(_)) => get_raw(data, &market),
                None => None,
                Some(_) => {
                    return Err(DataError::other(
                        "AttributeError",
                        "'NoneType' object has no attribute 'get'",
                    ))
                }
            },
        };
        let rows = node.and_then(|node| get_raw(node, "qfqday"));
        let Some(PyJson::Array(rows)) = rows else {
            return Err(DataError::value(
                "Tencent adjusted daily history unavailable; unadjusted fallback is forbidden",
            ));
        };
        if rows.is_empty() {
            return Err(DataError::value(
                "Tencent adjusted daily history unavailable; unadjusted fallback is forbidden",
            ));
        }
        let mut result: Vec<(String, f64)> = Vec::new();
        for row in rows {
            let PyJson::Array(cells) = row else {
                continue;
            };
            if cells.len() < 6 {
                continue;
            }
            let Some(day_text) = (match &cells[0] {
                PyJson::Str(text) => Some(text.clone()),
                _ => None,
            }) else {
                continue;
            };
            let Ok(day) = parse_py_date(&day_text) else {
                continue;
            };
            let close = crate::value::number_value(&cells[2]);
            if let Some(close) = close {
                if close > 0.0 {
                    result.push((format_date(day), close));
                }
            }
        }
        Ok(result)
    }
}

/// Helpers kept public for reuse by future paper/backtest wiring.
pub fn tencent_quote_time_fields(stamp: Option<PyDateTime>) -> (Option<String>, Option<String>) {
    (stamp.map(|s| s.date_iso()), stamp.map(|s| s.isoformat()))
}

/// Unused re-exports for downstream typed-frame wiring.
pub fn frame_to_raw(frame: &DailyFrame) -> FrameInput {
    let stamps: Vec<RawTimestamp> = frame
        .index()
        .iter()
        .map(|stamp: &FrameTimestamp| RawTimestamp::Naive(*stamp))
        .collect();
    let _ = stamps;
    FrameInput::from(frame)
}

/// Format a symbol for logs (`python_str` compatibility check).
pub fn symbol_text(value: &PyJson) -> String {
    python_str(value)
}

/// Timeout constant mirroring `QUOTE_TIMEOUT`.
pub const QUOTE_TIMEOUT: Duration = Duration::from_secs(crate::ak::QUOTE_TIMEOUT_SECS);
