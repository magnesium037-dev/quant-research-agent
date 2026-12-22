//! Pure-Rust port of Sina's obfuscated `hk_js_decode` calendar branch (`d()` dispatch
//! `_139`, function `R` in `akshare/stock/cons.py`).
//!
//! The response body is `var klc_td_sh="<base64-like packed bit stream>";`. Each character
//! carries six bits (base64 alphabet, **invalid characters map to `indexOf(...) = -1`**, so
//! every bit reads as 1, exactly as JS); fields are read LSB-first in little-endian chunks
//! (`w([...])`). The header is a 12-bit dispatch id (`139` selects the trade-date list) and
//! a 6-bit version (`s = 63 ^ u[1]`, must be 0 or 1). Day offsets are relative to
//! `1990-12-19` (epoch day `7657`); weekends are skipped by `S(1)`.
//!
//! Malformed payloads follow the original JS behavior rather than "reject anything odd":
//! * `w()` at end-of-stream returns a short array (missing fields become `undefined`);
//!   callers turn `undefined` into `NaN`, which changes the run countdown (`0 >= NaN` is
//!   false) and may make the loop push every remaining trading day;
//! * fields wider than 30 bits are recursively split as `[30, width-30]` and combined with
//!   JS double arithmetic (`u[0] + u[1] * 2^30`), so long runs keep JS precision;
//! * a JS `TypeError`/`undefined` result and dates outside pandas' `Timestamp` bounds map to
//!   the same AKShare-reported error classes (`TypeError`, `WrongReturnTypeException`,
//!   `OutOfBoundsDatetime`).
//!
//! The original JS decoder (`py_mini_racer`) is used only as an offline oracle in
//! `tests/differential.py` / `tests/calendar_fuzz.py`.

use jiff::civil::Date;

use crate::time::{date_to_days, days_to_date};

/// Epoch day offset of 1990-12-19 (`u = 7657` relative to 1970-01-01).
const BASE_YEAR: i16 = 1990;
const BASE_MONTH: i8 = 12;
const BASE_DAY: i8 = 19;

const DISPATCH_TRADE_DATES: f64 = 139.0;
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Decode failure; `detail` is the Python exception type name the original AKShare call
/// would surface through `_call` (`ValueError` for the empty-array fallback, `IndexError`
/// for a malformed JS wrapper, `WrongReturnTypeException` for a JS `undefined` result,
/// `TypeError` for `t.push` on `undefined`, `OutOfBoundsDatetime` for dates pandas rejects).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError {
    pub detail: &'static str,
}

impl DecodeError {
    fn new(detail: &'static str) -> Self {
        Self { detail }
    }
}

/// JS `g()()` stream state. `symbols` holds `c.indexOf(ch)` (invalid characters are `-1`).
struct JsReader {
    symbols: Vec<i32>,
    pos_char: usize,
    pos_bit: u32,
}

impl JsReader {
    fn new(text: &str) -> Self {
        let symbols = text
            .chars()
            .map(|ch| {
                ALPHABET
                    .iter()
                    .position(|byte| u32::from(*byte) == u32::from(ch))
                    .map(|index| index as i32)
                    .unwrap_or(-1)
            })
            .collect();
        Self {
            symbols,
            pos_char: 0,
            pos_bit: 0,
        }
    }

    fn at_end(&self) -> bool {
        self.pos_char >= self.symbols.len()
    }

    /// `y()`: one bit; `0` past the end. JS `(i[e] & (1 << o))` with `i[e] = undefined` is 0.
    fn read_y(&mut self) -> bool {
        if self.at_end() {
            return false;
        }
        let symbol = self.symbols[self.pos_char];
        let bit = symbol & (1i32 << self.pos_bit) != 0;
        self.pos_bit += 1;
        if self.pos_bit >= 6 {
            self.pos_bit -= 6;
            self.pos_char += 1;
        }
        bit
    }

    /// `N()`: sign bit, then a run of one-bits ended by a zero; magnitude is `ones + 1`.
    /// No artificial cap: past the end `y()` returns 0 and terminates the loop.
    fn read_n(&mut self) -> f64 {
        // JS: `t = y(); e = 1; ... return e * (2 * t - 1)` with `t` boolean (0/1), so a
        // zero sign bit means -e (and 2 * -1 - 1 would be -3e: keep the boolean here).
        let sign_bit = if self.read_y() { 1.0 } else { 0.0 };
        let mut count = 1.0f64;
        loop {
            if !self.read_y() {
                return count * (2.0 * sign_bit - 1.0);
            }
            count += 1.0;
        }
    }

    /// `w(widths, overlaps)`: returns the array JS builds. A field is only started while the
    /// stream still has a character (`if (e >= n) return l`); bits past the end read as 0.
    /// `width == 0` is skipped before the end check (JS `c` falsy); negative widths still
    /// perform the end check and then produce 0.
    fn read_fields(&mut self, widths: &[f64], overlaps: &[bool]) -> Vec<f64> {
        let mut out: Vec<f64> = Vec::new();
        for (index, &width) in widths.iter().enumerate() {
            if width == 0.0 {
                out.push(0.0);
                continue;
            }
            if self.at_end() {
                return out;
            }
            if width < 0.0 {
                out.push(0.0);
                continue;
            }
            let overlap = overlaps.get(index).copied().unwrap_or(false);
            if width <= 30.0 {
                let width_u = width as u32;
                let mut value: i64 = 0;
                let mut remaining = width_u;
                while remaining > 0 {
                    let h = (6 - self.pos_bit).min(remaining);
                    let mask = (1i32 << h) - 1;
                    // Past the end JS `i[e]` is undefined -> `undefined >> o & mask` = 0.
                    let symbol = if self.at_end() {
                        0
                    } else {
                        self.symbols[self.pos_char]
                    };
                    let chunk = ((symbol >> self.pos_bit) & mask) as i64;
                    value |= chunk << (width_u - remaining);
                    self.pos_bit += h;
                    if self.pos_bit >= 6 {
                        self.pos_bit -= 6;
                        self.pos_char += 1;
                    }
                    remaining -= h;
                }
                let mut value = value as f64;
                if overlap {
                    let threshold = 2f64.powi(width_u as i32 - 1);
                    if value >= threshold {
                        value -= 2f64.powi(width_u as i32);
                    }
                }
                out.push(value);
            } else {
                // JS: u = w([30, width-30], [0, overlap]); a[s] is falsy so
                // u = u[0] + u[1] * 2^30. A partial inner result yields NaN.
                let inner = self.read_fields(&[30.0, width - 30.0], &[false, overlap]);
                if inner.len() < 2 {
                    out.push(f64::NAN);
                } else {
                    out.push(inner[0] + inner[1] * 2f64.powi(30));
                }
            }
        }
        out
    }
}

fn base_days() -> i64 {
    date_to_days(Date::new(BASE_YEAR, BASE_MONTH, BASE_DAY).expect("valid base date"))
}

/// `S(1)` date for a day offset: JS Date is valid over the whole offset range here, but
/// pandas `pd.to_datetime` rejects dates outside `Timestamp.min..=Timestamp.max`
/// (1677-09-21 ..= 2262-04-11); those become `None` and surface as `OutOfBoundsDatetime`
/// only if the JS loop actually pushes the date.
fn date_at(offset: f64) -> Option<Date> {
    if !offset.is_finite() || offset.fract() != 0.0 {
        return None;
    }
    let date = days_to_date(base_days() + offset as i64)?;
    let (year, month, day) = (date.year(), date.month(), date.day());
    if (year, month, day) < (1677, 9, 21) || (year, month, day) > (2262, 4, 11) {
        return None;
    }
    Some(date)
}

/// Decode the packed trade-date list (`R`, dispatch `_139`) from the base64-like payload.
///
/// Returns dates in stream order; duplicates are preserved (AKShare sorts but does not
/// deduplicate). Errors mirror the exception AKShare would raise for the same payload.
pub fn decode_trade_dates(payload: &str) -> Result<Vec<Date>, DecodeError> {
    let mut reader = JsReader::new(payload);
    // u = w([12, 6]); s = 63 ^ u[1]; dispatch key is "_" + u[0].
    let header = reader.read_fields(&[12.0, 6.0], &[false, false]);
    let dispatch = header.first().copied();
    let version = header.get(1).copied();
    // JS bitwise converts undefined/NaN to 0; `u[0]` must stringify to "139".
    let s = 63 ^ (version.unwrap_or(0.0) as i32);
    if dispatch != Some(DISPATCH_TRADE_DATES) || s > 1 {
        // JS falls back to `function(){ return [] }`; AKShare's `temp_df.columns = [...]`
        // then raises ValueError on the empty frame.
        return Err(DecodeError::new("ValueError"));
    }
    let offset_field = reader.read_fields(&[18.0], &[false]).first().copied();
    let end_field = reader.read_fields(&[18.0], &[false]).first().copied();
    let (Some(offset_field), Some(end_field)) = (offset_field, end_field) else {
        // `w([18])[0]` is undefined -> r.d = NaN / loop condition is never true -> `t`
        // stays undefined, which py_mini_racer rejects with WrongReturnTypeException.
        return Err(DecodeError::new("WrongReturnTypeException"));
    };
    let mut day = offset_field - 1.0;
    let end = end_field;
    let mut run_length = 0.0f64;
    let mut countdown = -1.0f64;
    let mut out: Option<Vec<Date>> = None;
    let mut guard = 0usize;
    while day < end {
        guard += 1;
        if guard > 1_000_000 {
            return Err(DecodeError::new("OutOfBoundsDatetime"));
        }
        // S(1): r.d++, then skip Saturday/Sunday (residues 3 and 4).
        day += 1.0;
        let residue = day % 7.0;
        if residue == 3.0 || residue == 4.0 {
            day += 5.0 - residue;
        }
        let current = date_at(day);
        if countdown <= 0.0 {
            if reader.read_y() {
                run_length += reader.read_n();
            }
            // JS computes `3 * r.l` even when `r.l` is negative: a negative width is
            // truthy, so `w([negative])` checks end-of-stream first and returns [] (undefined
            // -> NaN countdown) at the end, while width 0 skips the end check and yields 0.
            let width = 3.0 * run_length;
            // `w([3 * r.l], [0])[0] + 1`: missing/partial -> undefined -> NaN.
            let run = reader.read_fields(&[width], &[false]).first().copied();
            countdown = run.map_or(f64::NAN, |value| value + 1.0);
            if out.is_none() {
                out = Some(vec![
                    current.ok_or_else(|| DecodeError::new("OutOfBoundsDatetime"))?
                ]);
                countdown -= 1.0;
            }
        } else {
            match out.as_mut() {
                Some(rows) => {
                    rows.push(current.ok_or_else(|| DecodeError::new("OutOfBoundsDatetime"))?)
                }
                // NaN countdown before the first run: JS `t.push(e)` on undefined -> TypeError.
                None => return Err(DecodeError::new("TypeError")),
            }
        }
        countdown -= 1.0;
    }
    // Zero loop iterations: JS returns `t` = undefined.
    out.ok_or_else(|| DecodeError::new("WrongReturnTypeException"))
}

/// Extract the packed payload from the Sina response text exactly like AKShare:
/// `text.split("=")[1].split(";")[0].replace('"', "")`.
pub fn extract_payload(text: &str) -> Result<String, DecodeError> {
    let after_eq = text
        .split('=')
        .nth(1)
        .ok_or_else(|| DecodeError::new("IndexError"))?;
    let before_semi = after_eq
        .split(';')
        .next()
        .ok_or_else(|| DecodeError::new("IndexError"))?;
    Ok(before_semi.replace('"', ""))
}

/// Decode one raw payload and apply AKShare's wrapper tail: append `1992-05-04`, sort and
/// format as `YYYY-MM-DD`. Used by the malformed-payload fuzz harness.
pub fn decode_payload(payload: &str) -> Result<Vec<String>, DecodeError> {
    let mut dates = decode_trade_dates(payload)?;
    // AKShare appends 1992-05-04 unconditionally ("该日期是交易日，但是在新浪返回的交易日历缺失该日期").
    dates.push(Date::new(1992, 5, 4).expect("valid date"));
    dates.sort();
    Ok(dates.into_iter().map(crate::time::format_date).collect())
}

/// Full AKShare `tool_trade_date_hist_sina` decoding: wrap extraction, JS decode,
/// append `1992-05-04`, sort. Returns `YYYY-MM-DD` rows in the original order.
pub fn decode_calendar_response(body: &[u8]) -> Result<Vec<String>, DecodeError> {
    let text = std::str::from_utf8(body).map_err(|_| DecodeError::new("UnicodeDecodeError"))?;
    let payload = extract_payload(text)?;
    decode_payload(&payload)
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
    fn malformed_payloads_follow_the_js_oracle() {
        assert!(decode_trade_dates("").is_err());
        assert!(decode_trade_dates("AAAA").is_err());
        assert!(extract_payload("no equals sign").is_err());
        assert_eq!(extract_payload(r#"var klc_td_sh="ABC";"#).unwrap(), "ABC");
        // `LC/` completes the 12+6 header but not the two 18-bit fields -> undefined.
        assert_eq!(
            decode_trade_dates("LC/").unwrap_err(),
            DecodeError::new("WrongReturnTypeException")
        );
        // Truncated after the header: JS returns every trading day 2024-01-02..2024-02-08
        // (28 dates + appended 1992-05-04) because the missing run value becomes NaN and
        // `0 >= NaN` is false, so the loop keeps pushing until the end offset.
        let truncated = decode_payload("LC/j8CI9C/").unwrap();
        let body: Vec<&str> = truncated.iter().map(String::as_str).collect();
        assert_eq!(body.first(), Some(&"1992-05-04"));
        assert_eq!(body.last(), Some(&"2024-02-08"));
        assert_eq!(body.len(), 29);
        assert!(truncated.contains(&"2024-01-10".to_string()));
        // `#` is not in the alphabet: JS indexOf -> -1, i.e. every bit reads as 1.
        let illegal = decode_payload("LC/j8CI9C/ZA#AAADAAW").unwrap();
        assert!(illegal.contains(&"2024-01-02".to_string()));
        assert!(illegal.len() > 2);
    }
}
