//! Pure-Rust port of Sina's obfuscated `hk_js_decode` calendar branch (`d()` dispatch
//! `_139`, function `R` in `akshare/stock/cons.py`).
//!
//! The response body is `var klc_td_sh="<base64-like packed bit stream>";`. Each character
//! carries six bits read least-significant-bit first; fields are read little-endian bit
//! order (`w([...])`). The header is a 12-bit dispatch id (`139` selects the trade-date
//! list) and a 6-bit version (`s = 63 ^ u[1]`, must be 0 or 1). Day offsets are relative
//! to `1990-12-19` (epoch day `7657`); weekends are skipped by `S(1)`; runs of consecutive
//! trading days and zero-length runs (holidays) are decoded exactly as the original JS.
//!
//! This module is self-contained and has no JS runtime dependency. The original JS decoder
//! (`py_mini_racer`) is used only as an offline test oracle in `tests/differential.py`.

use jiff::civil::Date;

use crate::time::{date_to_days, days_to_date};

/// Epoch day offset of 1990-12-19 (`u = 7657` relative to 1970-01-01).
const BASE_YEAR: i16 = 1990;
const BASE_MONTH: i8 = 12;
const BASE_DAY: i8 = 19;

const DISPATCH_TRADE_DATES: u64 = 139;
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Decode failure; `detail` is the Python exception type name the original AKShare call
/// would surface through `_call` (`IndexError` for a malformed JS wrapper, `ValueError`
/// when the JS decoder returns no rows and pandas rejects the empty DataFrame).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError {
    pub detail: &'static str,
}

impl DecodeError {
    fn index() -> Self {
        Self {
            detail: "IndexError",
        }
    }

    fn value() -> Self {
        Self {
            detail: "ValueError",
        }
    }
}

struct BitReader {
    symbols: Vec<i8>,
    pos_char: usize,
    pos_bit: u8,
}

impl BitReader {
    fn new(text: &str) -> Result<Self, DecodeError> {
        let mut symbols = Vec::with_capacity(text.len());
        for ch in text.chars() {
            let index = ALPHABET
                .iter()
                .position(|byte| u32::from(*byte) == u32::from(ch));
            match index {
                Some(index) => symbols.push(index as i8),
                None => return Err(DecodeError::value()),
            }
        }
        Ok(Self {
            symbols,
            pos_char: 0,
            pos_bit: 0,
        })
    }

    fn at_end(&self) -> bool {
        self.pos_char >= self.symbols.len()
    }

    /// `y()`: one bit; `0` past the end.
    fn read_bit(&mut self) -> u8 {
        if self.at_end() {
            return 0;
        }
        let symbol = self.symbols[self.pos_char];
        let bit = ((symbol as u8) >> self.pos_bit) & 1;
        self.pos_bit += 1;
        if self.pos_bit >= 6 {
            self.pos_bit -= 6;
            self.pos_char += 1;
        }
        bit
    }

    /// `w([width])` unsigned: first stream bit is the least-significant value bit.
    fn read_unsigned(&mut self, width: usize) -> Option<u64> {
        if width == 0 {
            return Some(0);
        }
        if width > 60 {
            return None;
        }
        let mut value = 0u64;
        for index in 0..width {
            let bit = self.read_bit();
            value |= u64::from(bit) << index;
        }
        Some(value)
    }

    /// `N()`: sign bit, then a run of one-bits ended by a zero; magnitude is `ones + 1`.
    fn read_n(&mut self) -> Option<i64> {
        let sign = if self.read_bit() == 1 { 1i64 } else { -1i64 };
        let mut count = 1i64;
        loop {
            if self.read_bit() == 0 {
                return Some(count * sign);
            }
            count += 1;
            if count > 60 {
                return None;
            }
        }
    }
}

fn base_days() -> i64 {
    date_to_days(Date::new(BASE_YEAR, BASE_MONTH, BASE_DAY).expect("valid base date"))
}

/// Advance one trading day (`S(1)`): increment the day offset, skipping Saturday/Sunday.
/// Day offset 0 is 1990-12-19 (Wednesday), so residues 3 and 4 are the weekend.
fn advance(mut offset: i64) -> i64 {
    offset += 1;
    let residue = offset.rem_euclid(7);
    if residue == 3 {
        offset += 2;
    } else if residue == 4 {
        offset += 1;
    }
    offset
}

fn offset_to_date(offset: i64) -> Option<Date> {
    days_to_date(base_days() + offset)
}

/// Decode the packed trade-date list (`R`, dispatch `_139`) from the base64-like payload.
///
/// Returns the decoded dates in stream order (the original AKShare wrapper then appends
/// `1992-05-04` and sorts). Malformed payloads that would make AKShare raise are reported
/// as [`DecodeError`].
pub fn decode_trade_dates(payload: &str) -> Result<Vec<Date>, DecodeError> {
    if payload.is_empty() {
        return Err(DecodeError::value());
    }
    let mut reader = BitReader::new(payload)?;
    // u = w([12, 6]); s = 63 ^ u[1]
    let dispatch = reader.read_unsigned(12).ok_or_else(DecodeError::index)?;
    let version = reader.read_unsigned(6).ok_or_else(DecodeError::index)?;
    let s = 63 ^ version;
    if dispatch != DISPATCH_TRADE_DATES || s > 1 {
        // The JS falls back to `function(){ return [] }`; pandas then rejects the empty
        // DataFrame when AKShare assigns the `trade_date` column.
        return Err(DecodeError::value());
    }
    let mut run_length_bits = 0i64;
    let mut countdown: i64 = -1;
    let mut offset = reader.read_unsigned(18).ok_or_else(DecodeError::index)? as i64 - 1;
    let end = reader.read_unsigned(18).ok_or_else(DecodeError::index)? as i64;
    let mut out: Vec<Date> = Vec::new();
    let mut started = false;
    let mut guard = 0usize;
    while offset < end {
        guard += 1;
        if guard > 1_000_000 {
            return Err(DecodeError::value());
        }
        offset = advance(offset);
        let current = offset_to_date(offset).ok_or_else(DecodeError::value)?;
        if countdown <= 0 {
            if reader.read_bit() == 1 {
                let delta = reader.read_n().ok_or_else(DecodeError::value)?;
                run_length_bits += delta;
            }
            let width = if run_length_bits <= 0 {
                0
            } else {
                (3 * run_length_bits) as usize
            };
            let run = reader.read_unsigned(width).ok_or_else(DecodeError::value)?;
            countdown = run as i64 + 1;
            if !started {
                out.push(current);
                started = true;
                countdown -= 1;
            }
        } else {
            out.push(current);
        }
        countdown -= 1;
    }
    if !started {
        return Err(DecodeError::value());
    }
    Ok(out)
}

/// Extract the packed payload from the Sina response text exactly like AKShare:
/// `text.split("=")[1].split(";")[0].replace('"', "")`.
pub fn extract_payload(text: &str) -> Result<String, DecodeError> {
    let after_eq = text.split('=').nth(1).ok_or_else(DecodeError::index)?;
    let before_semi = after_eq.split(';').next().ok_or_else(DecodeError::index)?;
    Ok(before_semi.replace('"', ""))
}

/// Full AKShare `tool_trade_date_hist_sina` decoding: wrap extraction, JS decode,
/// append `1992-05-04`, sort. Returns `YYYY-MM-DD` rows in the original order.
pub fn decode_calendar_response(body: &[u8]) -> Result<Vec<String>, DecodeError> {
    let text = std::str::from_utf8(body).map_err(|_| DecodeError {
        detail: "UnicodeDecodeError",
    })?;
    let payload = extract_payload(text)?;
    let mut dates = decode_trade_dates(&payload)?;
    // AKShare appends 1992-05-04 unconditionally ("该日期是交易日，但是在新浪返回的交易日历缺失该日期").
    dates.push(Date::new(1992, 5, 4).expect("valid date"));
    dates.sort();
    Ok(dates.into_iter().map(crate::time::format_date).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_matches_the_original_js_decoder() {
        // `tests/fixtures/calendar.txt` is generated by `tests/make_fixtures.py` and
        // verified against the original JS decoder via py_mini_racer. It exercises
        // weekend skipping, a multi-day holiday gap and the unconditional append of
        // 1992-05-04 (absent from the encoded stream) followed by sorting.
        let body = include_str!("../tests/fixtures/calendar.txt");
        let rows = decode_calendar_response(body.as_bytes()).unwrap();
        assert_eq!(rows[0], "1992-05-04");
        assert_eq!(
            &rows[1..],
            &[
                "2024-01-02",
                "2024-01-03",
                "2024-01-04",
                "2024-01-05",
                "2024-01-08",
                "2024-01-09",
                "2024-01-17",
                "2024-01-18",
                "2024-01-22",
                "2024-02-05",
                "2024-02-06",
                "2024-02-07",
                "2024-02-08",
            ]
        );
        let payload = extract_payload(body).unwrap();
        assert_eq!(decode_trade_dates(&payload).unwrap().len(), 13);
    }

    #[test]
    fn malformed_payloads_fail_explicitly() {
        assert!(decode_trade_dates("").is_err());
        assert!(decode_trade_dates("AAAA").is_err());
        assert!(extract_payload("no equals sign").is_err());
        assert_eq!(extract_payload(r#"var klc_td_sh="ABC";"#).unwrap(), "ABC");
    }
}
