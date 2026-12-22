//! Direct port of `src/qagent/paper_data.py`: explicit hfq OHLCV adapter for Tencent
//! Finance (`web.ifzq.gtimg.cn`), plus the legacy internal `_fetch_tencent_daily`.
//!
//! Only `hfqday` is accepted; unadjusted `day` and `qfqday` never fall back. The public
//! `parse_history` reproduces the original per-check `ValueError` messages, the
//! `AttributeError` paths for non-object payloads/containers, and pandas' check order
//! (dates → numeric coercion → duplicate/NaT/tz/normalized/range/finite/OHLC); the network
//! entry `get_tencent_history` collapses every `ValueError` (including the 2 MB size limit,
//! JSON/UTF-8/date errors and invalid rows) into
//! `ValueError("Tencent hfq history unavailable or invalid")` and other failures into
//! `ValueError("Tencent hfq history failed ({type})")`, matching the original `try/except`.

use std::collections::HashSet;
use std::time::Duration;

use jiff::civil::Date;
use qagent_core::calendar::RawTimestamp;
use qagent_core::{DailyFrame, FrameInput, FrameTimestamp};

use crate::client::{check_symbol, HistoryAttrs, HistoryFrame};
use crate::error::DataError;
use crate::time::{format_date, parse_py_date, parse_python_time, validate_civil, PyDateTime};
use crate::transport::{HttpRequest, ReqwestTransport};
use crate::value::{
    get_raw, pandas_numeric_raise, parse_json_bytes, python_str, python_type_name, PyJson,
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
/// Legacy `_fetch_tencent_daily` response cap (the original has none; 32 MiB is a safety
/// bound documented in PORT-NOTES).
const LEGACY_DAILY_MAX_BYTES: usize = 32 * 1024 * 1024;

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

fn attribute_error(value: &PyJson) -> DataError {
    DataError::other(
        "AttributeError",
        format!(
            "'{}' object has no attribute 'get'",
            python_type_name(value)
        ),
    )
}

/// A `parse_history` bound parsed like `pd.Timestamp(value)` (naive; timezone-aware bounds
/// would raise `TypeError` when compared with the naive index and are reported likewise).
#[derive(Debug, Clone, Copy)]
struct Bound {
    date: Date,
    /// Time-of-day is after midnight (e.g. `2024-01-02 12:00:00`).
    after_midnight: bool,
}

fn normalize_bound_date(date: &str) -> Option<String> {
    if date.len() < 6 || !date.is_ascii() {
        return None;
    }
    let sep = date.as_bytes()[4];
    if sep != b'-' && sep != b'/' {
        return None;
    }
    let parts: Vec<&str> = date.split(sep as char).collect();
    if parts.len() != 3 || parts[0].len() != 4 {
        return None;
    }
    if parts
        .iter()
        .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let year = parts[0].parse::<i32>().ok()?;
    let month = parts[1].parse::<u8>().ok()?;
    let day = parts[2].parse::<u8>().ok()?;
    let (y, m, d) = validate_civil(year, month, day).ok()?;
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

fn parse_bound(value: &str) -> Result<Bound, DataError> {
    let text = value.trim();
    let unknown = || {
        DataError::other(
            "DateParseError",
            format!("Unknown datetime string format, unable to parse: {text}"),
        )
    };
    // `pd.Timestamp` accepts month names (`Jan 2 2024`, `2-Jan-2024`) and dateutil's
    // short-year layouts (`24-01-02` -> 2002-01-24); normalize before splitting.
    let normalized_text = crate::value::normalize_pandas_datetime(text);
    let (date_text, rest) = match normalized_text.find([' ', 'T']) {
        Some(index) => (&normalized_text[..index], &normalized_text[index + 1..]),
        None => (normalized_text.as_str(), ""),
    };
    if date_text.contains(['W', 'w'])
        || text.ends_with('Z')
        || text.ends_with('z')
        || !date_text.is_ascii()
    {
        return Err(unknown());
    }
    let date_candidate = normalize_bound_date(date_text);
    let parsed = match date_candidate.as_deref() {
        Some(normalized) => parse_py_date(normalized),
        None => parse_py_date(date_text),
    };
    let date = match parsed {
        Ok(date) => date,
        Err(error) => {
            let message = error.message();
            if message.starts_with("month must be") {
                return Err(DataError::other(
                    "DateParseError",
                    format!("month must be in 1..12: {text}"),
                ));
            }
            if message.starts_with("day is out of range") {
                return Err(DataError::other(
                    "DateParseError",
                    format!("day is out of range for month: {text}"),
                ));
            }
            return Err(unknown());
        }
    };
    if rest.is_empty() {
        return Ok(Bound {
            date,
            after_midnight: false,
        });
    }
    if rest.contains(['+', '-', 'Z', 'z']) {
        return Err(DataError::other(
            "TypeError",
            "Invalid comparison between dtype=datetime64[ns] and Timestamp",
        ));
    }
    let (clock, fraction) = match rest.find(['.', ',']) {
        Some(index) => (&rest[..index], Some(&rest[index + 1..])),
        None => (rest, None),
    };
    let (hour, minute, second) = if clock.contains(':') {
        let parts: Vec<&str> = clock.split(':').collect();
        if parts.len() < 2
            || parts.len() > 3
            || parts.iter().any(|part| part.is_empty() || part.len() > 2)
            || parts
                .iter()
                .any(|part| !part.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(unknown());
        }
        let hour = parts[0].parse::<i32>().map_err(|_| unknown())?;
        let minute = parts[1].parse::<i32>().map_err(|_| unknown())?;
        let second = if parts.len() == 3 {
            parts[2].parse::<i32>().map_err(|_| unknown())?
        } else {
            0
        };
        (hour, minute, second)
    } else {
        if !clock.bytes().all(|b| b.is_ascii_digit()) {
            return Err(unknown());
        }
        match clock.len() {
            2 => (clock.parse::<i32>().map_err(|_| unknown())?, 0, 0),
            4 => (
                clock[..2].parse::<i32>().map_err(|_| unknown())?,
                clock[2..].parse::<i32>().map_err(|_| unknown())?,
                0,
            ),
            6 => (
                clock[..2].parse::<i32>().map_err(|_| unknown())?,
                clock[2..4].parse::<i32>().map_err(|_| unknown())?,
                clock[4..].parse::<i32>().map_err(|_| unknown())?,
            ),
            _ => return Err(unknown()),
        }
    };
    if !(0..=23).contains(&hour) {
        return Err(DataError::other(
            "DateParseError",
            format!("hour must be in 0..23: {text}"),
        ));
    }
    if !(0..=59).contains(&minute) {
        return Err(DataError::other(
            "DateParseError",
            format!("minute must be in 0..59: {text}"),
        ));
    }
    if !(0..=59).contains(&second) {
        return Err(DataError::other(
            "DateParseError",
            format!("second must be in 0..59: {text}"),
        ));
    }
    let fractional_nonzero = match fraction {
        None => false,
        Some(digits) => {
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(unknown());
            }
            digits.bytes().any(|b| b != b'0')
        }
    };
    Ok(Bound {
        date,
        after_midnight: hour != 0 || minute != 0 || second != 0 || fractional_nonzero,
    })
}

/// `paper_data._parse_history(payload, symbol, start, end)`.
///
/// `payload` is the parsed JSON response. Row order is `[Date, Open, Close, High, Low,
/// Volume]`; output columns are `Open, High, Low, Close, Volume`.
///
/// Check order (including error classes/texts) mirrors the original:
/// 1. `payload.get("data", {}).get(market, {}).get("hfqday")` (non-object containers raise
///    `AttributeError` with the Python type name);
/// 2. rows must be a non-empty list of at most 640 six-cell lists
///    (`... unavailable; no other price basis is accepted` / `Invalid Tencent hfq daily
///    row`);
/// 3. `pd.to_datetime(Date, errors="raise")` → `DateParseError` with position;
/// 4. `.apply(pd.to_numeric, errors="raise")` → `Unable to parse string ... at position N`,
///    before any range/duplicate/OHLC check;
/// 5. one combined predicate: duplicates, NaT, tz-aware, non-midnight, out-of-range vs
///    `pd.Timestamp(start/end)` (bounds parsed here; bad bounds raise `DateParseError`,
///    tz-aware bounds `TypeError`), non-finite/nonpositive values, illegal OHLC → all
///    `Invalid Tencent hfq OHLCV or date range`;
/// 6. stable ascending sort by date, then frame + attrs.
pub fn parse_history(
    payload: &PyJson,
    symbol: &str,
    start: &str,
    end: &str,
    fetched_at: &str,
) -> Result<HistoryFrame, DataError> {
    let market = market_symbol(symbol);
    // payload.get("data", {}): a non-object payload raises AttributeError.
    if !matches!(payload, PyJson::Object(_)) {
        return Err(attribute_error(payload));
    }
    let data = get_raw(payload, "data");
    // data.get(market, {}): None/non-object data raises AttributeError; absent -> {}.
    let node = match data {
        None => None,
        Some(PyJson::Object(_)) => get_raw(data.expect("object"), &market),
        Some(other) => return Err(attribute_error(other)),
    };
    // node.get("hfqday"): None/non-object node raises AttributeError; absent -> None.
    let rows = match node {
        None => None,
        Some(PyJson::Object(_)) => get_raw(node.expect("object"), "hfqday"),
        Some(other) => return Err(attribute_error(other)),
    };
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
    // 3. Date index conversion (DatetimeIndex(pd.to_datetime(..., errors="raise"))).
    let date_values: Vec<&PyJson> = cells.iter().map(|row| &row[0]).collect();
    let stamps = crate::value::pandas_series_timestamps(&date_values)?;
    // 4. Numeric coercion happens before the combined validation predicate. Columns after
    // reorder: Open (row[1]), High (row[3]), Low (row[4]), Close (row[2]), Volume (row[5]).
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
    // 5. Combined predicate, in the original `or` order:
    //    has_duplicates | hasnans | tz is not None | not normalized | index < start |
    //    index > end | nonfinite/<=0 | illegal OHLC.
    let mut seen: HashSet<(i16, i8, i8)> = HashSet::with_capacity(stamps.len());
    let has_duplicates = stamps.iter().any(|stamp| {
        !stamp.nat && !seen.insert((stamp.date.year(), stamp.date.month(), stamp.date.day()))
    });
    if has_duplicates {
        return Err(invalid_frame());
    }
    if stamps.iter().any(|stamp| stamp.nat) {
        return Err(invalid_frame());
    }
    if stamps.iter().any(|stamp| stamp.tz_aware) {
        return Err(invalid_frame());
    }
    if stamps.iter().any(|stamp| !stamp.midnight) {
        return Err(invalid_frame());
    }
    let start_bound = parse_bound(start)?;
    if stamps.iter().any(|stamp| {
        stamp.date < start_bound.date
            || (stamp.date == start_bound.date && start_bound.after_midnight)
    }) {
        return Err(invalid_frame());
    }
    let end_bound = parse_bound(end)?;
    if stamps.iter().any(|stamp| stamp.date > end_bound.date) {
        return Err(invalid_frame());
    }
    for index in 0..cells.len() {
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
            return Err(invalid_frame());
        }
        let max_open_close_low = open[index].max(close[index]).max(low[index]);
        let min_open_close_high = open[index].min(close[index]).min(high[index]);
        if high[index] < max_open_close_low || low[index] > min_open_close_high {
            return Err(invalid_frame());
        }
    }
    // 6. Validated output: stable sort by date, canonical columns and attrs.
    let mut order_indices: Vec<usize> = (0..cells.len()).collect();
    order_indices.sort_by_key(|index| stamps[*index].date);
    let sorted_dates: Vec<Date> = order_indices.iter().map(|i| stamps[*i].date).collect();
    let frame = DailyFrame::from_dates(
        sorted_dates,
        order_indices.iter().map(|i| open[*i]).collect(),
        order_indices.iter().map(|i| high[*i]).collect(),
        order_indices.iter().map(|i| low[*i]).collect(),
        order_indices.iter().map(|i| close[*i]).collect(),
        order_indices.iter().map(|i| volume[*i]).collect(),
    )
    .map_err(DataError::from)?;
    // pandas `.apply(pd.to_numeric)` column dtypes: integer tokens/ints with no float or
    // null -> int64; mixed/float/null -> float64. Column order is canonical OHLCV.
    let integer_literal = |value: &PyJson| -> bool {
        match value {
            PyJson::Int(_) => true,
            PyJson::Str(text) => {
                let trimmed = text.trim();
                crate::value::is_integer_token(trimmed) && trimmed.parse::<i128>().is_ok()
            }
            _ => false,
        }
    };
    // `to_numpy()` common dtype: only all-int frames stay int; float OHLC + int Volume is
    // float64 (Python's normal mixed kline shape).
    let all_integer = [1usize, 3, 4, 2, 5]
        .iter()
        .all(|source| cells.iter().all(|row| integer_literal(&row[*source])));
    let integer_columns = [all_integer; 5];
    Ok(HistoryFrame {
        frame,
        integer_columns,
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
    /// `get_tencent_history`'s error normalization: every `ValueError` subclass (including
    /// the 2 MB `TooLarge` cap, JSON/UTF-8/date errors and invalid rows) becomes
    /// `Tencent hfq history unavailable or invalid`; network/other failures keep
    /// `Tencent hfq history failed ({type})`.
    fn history_failure(&self, kind: &str) -> DataError {
        if matches!(
            kind,
            "ValueError"
                | "JSONDecodeError"
                | "UnicodeDecodeError"
                | "DateParseError"
                | "UnicodeError"
                | "TooLarge"
        ) {
            DataError::value("Tencent hfq history unavailable or invalid")
        } else {
            DataError::value(format!("Tencent hfq history failed ({kind})"))
        }
    }

    /// `paper_data.get_tencent_history(symbol, start, end, adjust="hfq")`.
    ///
    /// One bounded request (`timeout=5s`, 2,000,000-byte cap; the original reads
    /// `2_000_001` bytes and rejects `> 2_000_000`), explicit hfq selection, no retry and
    /// no fallback.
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
        // The transport/cap rejects > 2_000_000 bytes as `TooLarge`; a scripted transport
        // without cap is checked here too.
        if response.body.len() > MAX_RESPONSE_BYTES {
            return Err(self.history_failure("TooLarge"));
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
    /// unadjusted list can never be mistaken for adjusted history. A non-object JSON
    /// payload raises the same uncaught `AttributeError` as the original.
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
            max_bytes: Some(LEGACY_DAILY_MAX_BYTES),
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
        // payload.get("data", {}): non-object payload -> uncaught AttributeError.
        if !matches!(payload, PyJson::Object(_)) {
            return Err(attribute_error(&payload));
        }
        let node = match get_raw(&payload, "data") {
            None => None,
            Some(PyJson::Object(_)) => get_raw(&payload, "data"),
            Some(other) => return Err(attribute_error(other)),
        };
        let node = match node {
            None => None,
            Some(PyJson::Object(_)) => get_raw(node.expect("object"), &market),
            Some(other) => return Err(attribute_error(other)),
        };
        let rows = match node {
            None => None,
            Some(PyJson::Object(_)) => get_raw(node.expect("object"), "qfqday"),
            Some(other) => return Err(attribute_error(other)),
        };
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

/// Re-exported parsing helper kept for downstream date-bound checks.
pub fn parse_time_bound(value: &str) -> Result<Date, DataError> {
    parse_python_time(value)
        .map(|stamp| stamp.date())
        .ok_or_else(|| {
            DataError::other(
                "DateParseError",
                format!("Unknown datetime string format, unable to parse: {value}"),
            )
        })
}
