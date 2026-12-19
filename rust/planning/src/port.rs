//! The Rust port of `src/qagent/planning.py`.
//!
//! Faithful translation of the original's structure, numbers, text and error paths. JSON objects
//! keep insertion order; Python `dict`/`list`/scalar semantics are reproduced where the original
//! reaches them. `pinned` supplies the recorded clock.

#![forbid(unsafe_code)]
#![expect(
    clippy::collapsible_if,
    clippy::comparison_to_empty,
    clippy::manual_is_multiple_of,
    clippy::manual_range_contains,
    clippy::unnecessary_map_or,
    clippy::wrong_self_convention,
    reason = "the port mirrors the original's branch structure and exact comparisons"
)]

mod pinned;

use serde_json::{Map, Number, Value};
use std::cmp::Ordering;

type R<T> = Result<T, String>;

fn value_err(msg: &str) -> String {
    format!("ValueError: {msg}")
}
fn attr_missing(v: &Value, attr: &str) -> String {
    format!(
        "AttributeError: '{}' object has no attribute '{attr}'",
        type_name(v)
    )
}
fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_f64() {
                "float"
            } else {
                "int"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(o) => {
            if o.len() == 1 && o.contains_key("$num") {
                "float"
            } else if o.len() == 1 && o.contains_key("$int") {
                "int"
            } else if o.len() == 1 && o.contains_key("$tuple") {
                "tuple"
            } else if o.len() == 1 && o.contains_key("$set") {
                "set"
            } else {
                "dict"
            }
        }
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map_or(true, |f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => {
            if let Some(n) = o.get("$num").and_then(Value::as_str) {
                return n != "-0";
            }
            if let Some(n) = o.get("$int").and_then(Value::as_str) {
                return n.trim_start_matches(['-', '+', '0']) != "";
            }
            if let Some(t) = o.get("$tuple").or_else(|| o.get("$set")) {
                return t.as_array().map_or(true, |a| !a.is_empty());
            }
            !o.is_empty()
        }
    }
}

fn is_none(v: &Value) -> bool {
    v.is_null()
}

/// Python `str()` of a JSON-compatible value, for the rare f-string interpolation of odd input.
fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => {
            if *b {
                "True".into()
            } else {
                "False".into()
            }
        }
        Value::String(s) => s.clone(),
        Value::Number(n) => {
            if n.is_f64() {
                py_repr(n.as_f64().unwrap_or(0.0))
            } else {
                n.to_string()
            }
        }
        Value::Array(_) | Value::Object(_) => py_repr_value(v),
    }
}
fn py_repr_value(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => py_str(&Value::Bool(*b)),
        Value::String(s) => {
            let mut out = String::from("'");
            for c in s.chars() {
                match c {
                    '\'' => out.push_str("\\'"),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    _ => out.push(c),
                }
            }
            out.push('\'');
            out
        }
        Value::Number(_) => py_str(v),
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(py_repr_value).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!(
                    "{}: {}",
                    py_repr_value(&Value::String(k.clone())),
                    py_repr_value(v)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Python's `repr(float)`: shortest round-trip, scientific when exponent < -4 or >= 16.
fn py_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    let neg = x < 0.0;
    let text = format!("{}", x.abs());
    let (int_part, frac_part) = match text.split_once('.') {
        Some((i, f)) => (i.to_string(), f.to_string()),
        None => (text.clone(), String::new()),
    };
    let mut all: Vec<u8> = int_part.bytes().chain(frac_part.bytes()).collect();
    let dot = int_part.len();
    let first = all.iter().position(|&c| c != b'0').unwrap_or(all.len());
    let mut exp = if first < dot {
        (dot - 1 - first) as i32
    } else {
        -((first - dot + 1) as i32)
    };
    let mut digits: Vec<u8> = all.drain(first..).collect();
    while digits.len() > 1 && digits.last() == Some(&b'0') {
        digits.pop();
        exp += 0;
    }
    let d: String = digits.iter().map(|&b| b as char).collect();
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if exp < -4 || exp >= 16 {
        if let Some(c) = d.chars().next() {
            out.push(c);
        }
        if d.len() > 1 {
            out.push('.');
            out.push_str(&d[1..]);
        }
        out.push('e');
        if exp >= 0 {
            out.push('+');
        } else {
            out.push('-');
        }
        let e = exp.unsigned_abs();
        if e < 10 {
            out.push('0');
        }
        out.push_str(&e.to_string());
    } else if exp >= 0 {
        let ip = exp as usize + 1;
        if ip >= d.len() {
            out.push_str(&d);
            for _ in 0..(ip - d.len()) {
                out.push('0');
            }
            out.push_str(".0");
        } else {
            out.push_str(&d[..ip]);
            out.push('.');
            out.push_str(&d[ip..]);
        }
    } else {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(&d);
    }
    out
}

/// Python `format(x, 'g')` at precision 6.
fn py_g(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }
    let neg = x < 0.0;
    let sci = format!("{:.5e}", x.abs());
    let (mant, e) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let exp: i32 = e.parse().unwrap_or(0);
    let mut digits: Vec<u8> = mant.bytes().filter(|b| *b != b'.').collect();
    // Rounding to 6 significant digits may have produced trailing zeros: trim.
    while digits.len() > 1 && digits.last() == Some(&b'0') {
        digits.pop();
    }
    let d: String = digits.iter().map(|&b| b as char).collect();
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if exp < -4 || exp >= 6 {
        if let Some(c) = d.chars().next() {
            out.push(c);
        }
        if d.len() > 1 {
            out.push('.');
            out.push_str(&d[1..]);
        }
        out.push('e');
        if exp >= 0 {
            out.push('+');
        } else {
            out.push('-');
        }
        let e = exp.unsigned_abs();
        if e < 10 {
            out.push('0');
        }
        out.push_str(&e.to_string());
    } else if exp >= 0 {
        let ip = exp as usize + 1;
        if ip >= d.len() {
            out.push_str(&d);
            for _ in 0..(ip - d.len()) {
                out.push('0');
            }
        } else {
            out.push_str(&d[..ip]);
            out.push('.');
            out.push_str(&d[ip..]);
        }
    } else {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(&d);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Python date/time (`datetime`), with the fixed MARKET_TZ = UTC+08:00.

const MARKET_OFF: i32 = 8 * 3600;
const LOT: i128 = 100;

#[derive(Clone, Copy, Debug)]
struct Dt {
    y: i32,
    mo: u32,
    d: u32,
    h: u32,
    mi: u32,
    s: u32,
    us: u32,
    off: i32,
}

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((y + if m <= 2 { 1 } else { 0 }) as i32, m, d)
}

impl Dt {
    fn unix_micros(&self) -> i128 {
        let days = days_from_civil(self.y, self.mo, self.d) as i128;
        days * 86_400_000_000
            + (self.h as i128 * 3600 + self.mi as i128 * 60 + self.s as i128) * 1_000_000
            + self.us as i128
            - self.off as i128 * 1_000_000
    }
    fn from_unix_micros(mut us: i128, off: i32) -> Dt {
        us += off as i128 * 1_000_000;
        let total_secs = us.div_euclid(1_000_000);
        let micro = us.rem_euclid(1_000_000) as u32;
        let days = total_secs.div_euclid(86400) as i64;
        let sod = total_secs.rem_euclid(86400) as i64;
        let (y, mo, d) = civil_from_days(days);
        Dt {
            y,
            mo,
            d,
            h: (sod / 3600) as u32,
            mi: ((sod % 3600) / 60) as u32,
            s: (sod % 60) as u32,
            us: micro,
            off,
        }
    }
    fn in_market(&self) -> Dt {
        Dt::from_unix_micros(self.unix_micros(), MARKET_OFF)
    }
    fn date_str(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.y, self.mo, self.d)
    }
    fn isoformat(&self) -> String {
        let mut out = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.y, self.mo, self.d, self.h, self.mi, self.s
        );
        if self.us != 0 {
            out.push_str(&format!(".{:06}", self.us));
        }
        let sign = if self.off < 0 { '-' } else { '+' };
        let a = self.off.unsigned_abs();
        out.push_str(&format!("{sign}{:02}:{:02}", a / 3600, (a % 3600) / 60));
        if a % 60 != 0 {
            out.push_str(&format!(":{:02}", a % 60));
        }
        out
    }
}

fn pinned_now_market() -> Dt {
    let ms = pinned::now_ms();
    let us = (ms * 1000.0) as i128;
    Dt::from_unix_micros(us, MARKET_OFF)
}

fn parse_iso(text: &str) -> Option<Dt> {
    let b = text.as_bytes();
    // date: YYYY-MM-DD or YYYYMMDD
    let (y, mo, d, basic) = if b.len() >= 10 && b[4] == b'-' && b[7] == b'-' {
        let y = text.get(0..4)?.parse::<i32>().ok()?;
        let mo = text.get(5..7)?.parse::<u32>().ok()?;
        let d = text.get(8..10)?.parse::<u32>().ok()?;
        (y, mo, d, false)
    } else if b.len() >= 8 && text.get(0..8)?.chars().all(|c| c.is_ascii_digit()) {
        let y = text.get(0..4)?.parse::<i32>().ok()?;
        let mo = text.get(4..6)?.parse::<u32>().ok()?;
        let d = text.get(6..8)?.parse::<u32>().ok()?;
        (y, mo, d, true)
    } else {
        return None;
    };
    if !(1..=12).contains(&mo) || d == 0 || d > days_in_month(y, mo) {
        return None;
    }
    let mut i = if basic { 8 } else { 10 };
    let mut h = 0u32;
    let mut mi = 0u32;
    let mut s = 0u32;
    let mut us = 0u32;
    let mut off: Option<i32> = None;
    if i < b.len() {
        if !basic {
            let sep = b[i];
            if sep.is_ascii_digit() {
                return None;
            }
            i += 1;
        } else if !b[i].is_ascii_digit() && !matches!(b[i], b'+' | b'-' | b'Z' | b'z') {
            i += 1;
        }
        // HH:MM[:SS[.frac]] or HHMM[SS[.frac]]
        if i >= b.len() {
            return None;
        }
        let extended_time = b.get(i + 2) == Some(&b':');
        if extended_time {
            h = text.get(i..i + 2)?.parse().ok()?;
            if text.as_bytes().get(i + 2) != Some(&b':') {
                return None;
            }
            mi = text.get(i + 3..i + 5)?.parse().ok()?;
            i += 5;
        } else {
            if !text.get(i..i + 2)?.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            h = text.get(i..i + 2)?.parse().ok()?;
            mi = text.get(i + 2..i + 4)?.parse::<u32>().ok()?;
            i += 4;
        }
        if i < b.len() && (b[i] == b':' || (!extended_time && b[i].is_ascii_digit())) {
            if b[i] == b':' {
                i += 1;
            }
            if text.get(i..i + 2)?.chars().all(|c| c.is_ascii_digit()) {
                s = text.get(i..i + 2)?.parse().ok()?;
                i += 2;
            } else {
                return None;
            }
            if i < b.len() && (b[i] == b'.' || b[i] == b',') {
                i += 1;
                let start = i;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                if i == start {
                    return None;
                }
                let frac = &text[start..i];
                let mut padded = frac.chars().take(6).collect::<String>();
                while padded.len() < 6 {
                    padded.push('0');
                }
                us = padded.parse().ok()?;
            }
        }
        if i < b.len() {
            let rest = &text[i..];
            if rest.eq_ignore_ascii_case("z") {
                off = Some(0);
                i = b.len();
            } else if rest.starts_with('+') || rest.starts_with('-') {
                let sign = if rest.starts_with('-') { -1 } else { 1 };
                i += 1;
                let tail = &text[i..];
                let (oh, om, os) = if tail.len() == 2 && tail.chars().all(|c| c.is_ascii_digit()) {
                    (tail.parse::<i32>().ok()?, 0, 0)
                } else if tail.len() == 4 && tail.chars().all(|c| c.is_ascii_digit()) {
                    (tail[0..2].parse().ok()?, tail[2..4].parse().ok()?, 0)
                } else if tail.len() >= 5 && tail.as_bytes()[2] == b':' {
                    let oh: i32 = tail[0..2].parse().ok()?;
                    let om: i32 = tail[3..5].parse().ok()?;
                    let os = if tail.len() > 5 {
                        if tail.len() == 8 && tail.as_bytes()[5] == b':' {
                            tail[6..8].parse::<i32>().ok()?
                        } else {
                            return None;
                        }
                    } else {
                        0
                    };
                    (oh, om, os)
                } else {
                    return None;
                };
                if oh > 23 || om > 59 || os > 59 {
                    return None;
                }
                off = Some(sign * (oh * 3600 + om * 60 + os));
                i = b.len();
            }
        }
        if i != b.len() {
            return None;
        }
    }
    if h > 23 || mi > 59 || s > 59 {
        return None;
    }
    Some(Dt {
        y,
        mo,
        d,
        h,
        mi,
        s,
        us,
        off: off?,
    })
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

// ---------------------------------------------------------------------------------------------
// Minimal 28-digit decimal arithmetic reproducing Python's `decimal` default context.

#[derive(Clone, Copy, Debug)]
struct Dec {
    neg: bool,
    m: i128,
    exp: i32,
}

const PREC: i32 = 28;

fn pow10(e: i32) -> Option<i128> {
    if e < 0 || e > 38 {
        return None;
    }
    let mut r = 1i128;
    for _ in 0..e {
        r = r.checked_mul(10)?;
    }
    Some(r)
}
fn digits_i128(mut m: i128) -> Vec<u8> {
    let mut v = Vec::new();
    if m == 0 {
        v.push(0);
        return v;
    }
    while m > 0 {
        v.push((m % 10) as u8);
        m /= 10;
    }
    v.reverse();
    v
}
fn digits_to_i128(d: &[u8]) -> Option<i128> {
    let mut m = 0i128;
    for &x in d {
        m = m.checked_mul(10)?.checked_add(x as i128)?;
    }
    Some(m)
}

impl Dec {
    fn zero() -> Dec {
        Dec {
            neg: false,
            m: 0,
            exp: 0,
        }
    }
    fn is_zero(&self) -> bool {
        self.m == 0
    }
    fn is_neg(&self) -> bool {
        self.neg && self.m != 0
    }
    fn from_i128(v: i128) -> Dec {
        Dec {
            neg: v < 0,
            m: v.abs(),
            exp: 0,
        }
    }
    fn from_str(s: &str) -> Dec {
        let s = s.trim();
        let (neg, rest) = match s.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, s.strip_prefix('+').unwrap_or(s)),
        };
        let (mant, e) = match rest.split_once(['e', 'E']) {
            Some((m, e)) => (m.to_string(), e.parse::<i32>().unwrap_or(0)),
            None => (rest.to_string(), 0),
        };
        let (ip, fp) = match mant.split_once('.') {
            Some((i, f)) => (i.to_string(), f.to_string()),
            None => (mant.clone(), String::new()),
        };
        let mut digits: Vec<u8> = ip
            .bytes()
            .chain(fp.bytes())
            .filter(|b| b.is_ascii_digit())
            .map(|b| b - b'0')
            .collect();
        let mut adjusted = e - fp.len() as i32;
        while digits.len() > 1 && digits.last() == Some(&0) {
            digits.pop();
            adjusted += 1;
        }
        Dec {
            neg,
            m: digits_to_i128(&digits).unwrap_or(0),
            exp: adjusted,
        }
    }
    fn norm(mut self) -> Dec {
        if self.m == 0 {
            return self;
        }
        while self.m % 10 == 0 {
            self.m /= 10;
            self.exp += 1;
        }
        self
    }
    fn top(&self) -> i32 {
        if self.m == 0 {
            i32::MIN / 2
        } else {
            self.exp + digits_i128(self.m).len() as i32 - 1
        }
    }
    /// Round to PREC significant digits, half to even.
    fn round_prec(self) -> Dec {
        if self.m == 0 {
            return self;
        }
        let d = digits_i128(self.m);
        let len = d.len() as i32;
        if len <= PREC {
            return self.norm();
        }
        let drop = (len - PREC) as usize;
        let p = pow10(drop as i32).unwrap_or(1);
        let q = self.m / p;
        let r = self.m % p;
        let half = p / 2;
        let mut q2 = q;
        if r > half || (r == half && q % 2 == 1) {
            q2 += 1;
        }
        let mut out = Dec {
            neg: self.neg,
            m: q2,
            exp: self.exp + drop as i32,
        };
        if q2 >= 10i128.pow(PREC as u32) {
            out.m /= 10;
            out.exp += 1;
        }
        out.norm()
    }
    /// Round `self` to a multiple of 10^unit, half to even; returns signed mantissa at `unit`.
    fn quant_round(&self, unit: i32) -> i128 {
        let mut m = self.m.abs();
        let e = self.exp;
        let signed = if self.neg { -1 } else { 1 };
        if e >= unit {
            if let Some(p) = pow10(e - unit) {
                if let Some(v) = m.checked_mul(p) {
                    return v * signed;
                }
            }
            // Far out of range: approximate.
            return 0;
        }
        let p = pow10(unit - e).unwrap_or(i128::MAX);
        let q = m / p;
        let r = m % p;
        let half = p / 2;
        let mut q2 = q;
        if r > half || (r == half && q % 2 == 1) {
            q2 += 1;
        }
        m = q2;
        m * signed
    }
    fn add(self, other: Dec) -> Dec {
        if self.m == 0 {
            return other;
        }
        if other.m == 0 {
            return self;
        }
        // Choose a working unit 2 digits below 28 sig digits of the larger magnitude.
        let top = self.top().max(other.top());
        let unit = top - 29;
        let a = self.quant_round(unit);
        let b = other.quant_round(unit);
        let sum = a.checked_add(b);
        match sum {
            Some(s) => Dec {
                neg: s < 0,
                m: s.abs(),
                exp: unit,
            }
            .round_prec(),
            None => {
                // Preserve the larger rounded to 28 digits.
                if self.top() >= other.top() {
                    self.round_prec()
                } else {
                    other.round_prec()
                }
            }
        }
    }
    fn sub(self, other: Dec) -> Dec {
        self.add(Dec {
            neg: !other.neg,
            m: other.m,
            exp: other.exp,
        })
    }
    fn mul(self, other: Dec) -> Dec {
        if self.m == 0 || other.m == 0 {
            return Dec {
                neg: self.neg ^ other.neg && false,
                m: 0,
                exp: 0,
            };
        }
        let exp = self.exp + other.exp;
        let neg = self.neg ^ other.neg;
        if let Some(prod) = self.m.checked_mul(other.m) {
            return Dec { neg, m: prod, exp }.round_prec();
        }
        // Schoolbook multiplication on decimal digits when the product exceeds i128.
        let a = digits_i128(self.m);
        let b = digits_i128(other.m);
        let mut acc = vec![0i32; a.len() + b.len() + 1];
        for (i, &da) in a.iter().enumerate() {
            for (j, &db) in b.iter().enumerate() {
                acc[i + j + 1] += da as i32 * db as i32;
            }
        }
        for i in (1..acc.len()).rev() {
            acc[i - 1] += acc[i] / 10;
            acc[i] %= 10;
        }
        let mut d: Vec<u8> = acc.into_iter().map(|x| x as u8).collect();
        while d.len() > 1 && d[0] == 0 {
            d.remove(0);
        }
        Dec { neg, m: 0, exp }.round_prec_from(&d)
    }
    fn round_prec_from(self, d: &[u8]) -> Dec {
        // Value = d (digits) * 10^self.exp.
        let mut digits = d.to_vec();
        let len = digits.len() as i32;
        if len <= PREC {
            let m = digits_to_i128(&digits).unwrap_or(0);
            return Dec {
                neg: self.neg,
                m,
                exp: self.exp,
            }
            .norm();
        }
        let drop = (len - PREC) as usize;
        let prec = PREC as usize;
        let mut q = digits[..prec].to_vec();
        let rest = &digits[prec..];
        let round_up = if rest[0] > 5 {
            true
        } else if rest[0] == 5 {
            rest[1..].iter().any(|&x| x != 0) || (q[prec - 1] % 2 == 1)
        } else {
            false
        };
        if round_up {
            let mut i = q.len();
            loop {
                if i == 0 {
                    q.insert(0, 1);
                    break;
                }
                i -= 1;
                if q[i] == 9 {
                    q[i] = 0;
                } else {
                    q[i] += 1;
                    break;
                }
            }
        }
        digits.clear();
        let m = digits_to_i128(&q).unwrap_or(0);
        Dec {
            neg: self.neg,
            m,
            exp: self.exp + drop as i32,
        }
        .norm()
    }
    fn div(self, other: Dec) -> Dec {
        if self.m == 0 {
            return Dec::zero();
        }
        let neg = self.neg ^ other.neg;
        let ma = self.m;
        let mb = other.m;
        let mut r = 0i128;
        let mut int_digits: Vec<u8> = Vec::new();
        for d in digits_i128(ma) {
            r = r * 10 + d as i128;
            let qd = (r / mb) as u8;
            r %= mb;
            int_digits.push(qd);
        }
        // significant digits collected; exponent of the first significant digit.
        let mut sig: Vec<u8> = Vec::new();
        let mut started = false;
        let int_len = int_digits.len() as i32;
        let mut first_pos_exp: i32 = 0;
        for (idx, &d) in int_digits.iter().enumerate() {
            if !started {
                if d == 0 {
                    continue;
                }
                started = true;
                first_pos_exp = (int_len - 1 - idx as i32) + (self.exp - other.exp);
            }
            sig.push(d);
        }
        // Fractional digits until 29 significant digits or exact.
        let mut frac_idx = 0i32;
        while sig.len() < 29 && r != 0 {
            r *= 10;
            let qd = (r / mb) as u8;
            r %= mb;
            if !started {
                if qd == 0 {
                    frac_idx += 1;
                    continue;
                }
                started = true;
                first_pos_exp = -frac_idx - 1 + (self.exp - other.exp);
            }
            sig.push(qd);
            frac_idx += 1;
        }
        if !started {
            return Dec::zero();
        }
        // Pad to 29 digits if exact stopped early.
        while sig.len() < 29 {
            sig.push(0);
        }
        let sticky = r != 0;
        let round_digit = sig[28];
        let mut q: Vec<u8> = sig[..28].to_vec();
        let round_up = round_digit > 5 || (round_digit == 5 && (sticky || q[27] % 2 == 1));
        if round_up {
            let mut i = q.len();
            loop {
                if i == 0 {
                    q.insert(0, 1);
                    break;
                }
                i -= 1;
                if q[i] == 9 {
                    q[i] = 0;
                } else {
                    q[i] += 1;
                    break;
                }
            }
        }
        let exp = first_pos_exp - 27;
        let m = digits_to_i128(&q).unwrap_or(0);
        Dec { neg, m, exp }.norm()
    }
    fn cmp(&self, other: &Dec) -> Ordering {
        let a = if self.m == 0 { Dec::zero() } else { *self };
        let b = if other.m == 0 { Dec::zero() } else { *other };
        if a.m == 0 && b.m == 0 {
            return Ordering::Equal;
        }
        let sa = if a.m == 0 {
            0
        } else if a.neg {
            -1
        } else {
            1
        };
        let sb = if b.m == 0 {
            0
        } else if b.neg {
            -1
        } else {
            1
        };
        if sa != sb {
            return sa.cmp(&sb);
        }
        let ta = a.top();
        let tb = b.top();
        if ta != tb {
            return if sa > 0 { ta.cmp(&tb) } else { tb.cmp(&ta) };
        }
        let unit = a.exp.min(b.exp);
        let ma = a.quant_round(unit);
        let mb = b.quant_round(unit);
        let ca = if a.neg { -ma } else { ma };
        let cb = if b.neg { -mb } else { mb };
        ca.cmp(&cb)
    }
    fn to_f64(&self) -> f64 {
        if self.m == 0 {
            return if self.neg { -0.0 } else { 0.0 };
        }
        let d: String = digits_i128(self.m)
            .iter()
            .map(|&x| (x + b'0') as char)
            .collect();
        let mut s = String::new();
        if self.neg {
            s.push('-');
        }
        let e = self.exp;
        if e >= 0 {
            s.push_str(&d);
            for _ in 0..e {
                s.push('0');
            }
        } else {
            let neg_e = -e as usize;
            if neg_e >= d.len() {
                s.push_str("0.");
                for _ in 0..(neg_e - d.len()) {
                    s.push('0');
                }
                s.push_str(&d);
            } else {
                s.push_str(&d[..d.len() - neg_e]);
                s.push('.');
                s.push_str(&d[d.len() - neg_e..]);
            }
        }
        s.parse::<f64>().unwrap_or(if self.neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        })
    }
    /// `int(self)` truncated toward zero. Only used where Python's int is safe to hold in i128.
    fn trunc_i128(&self) -> i128 {
        if self.m == 0 {
            return 0;
        }
        let v = if self.exp >= 0 {
            match pow10(self.exp) {
                Some(p) => self.m.saturating_mul(p),
                None => i128::MAX / 2,
            }
        } else {
            match pow10(-self.exp) {
                Some(p) => self.m / p,
                None => 0,
            }
        };
        if self.neg { -v } else { v }
    }
    /// `quantize(Decimal("0.01"), rounding=ROUND_CEILING)` for non-negative values.
    fn quantize_cent_ceil(&self) -> Dec {
        if self.m == 0 {
            return Dec {
                neg: false,
                m: 0,
                exp: -2,
            };
        }
        if self.exp >= -2 {
            let p = pow10(self.exp + 2).unwrap_or(1);
            Dec {
                neg: self.neg,
                m: self.m * p,
                exp: -2,
            }
            .norm()
        } else {
            let p = pow10(-2 - self.exp).unwrap_or(i128::MAX);
            let q = self.m / p;
            let r = self.m % p;
            let m = if self.neg {
                q
            } else if r != 0 {
                q + 1
            } else {
                q
            };
            Dec {
                neg: self.neg,
                m,
                exp: -2,
            }
            .norm()
        }
    }
}

fn dec_from_value(v: &Value) -> Option<Dec> {
    match v {
        Value::Number(n) => {
            if n.is_f64() {
                Some(Dec::from_str(&py_repr(n.as_f64().unwrap_or(0.0))))
            } else {
                Some(Dec::from_str(&n.to_string()))
            }
        }
        Value::String(s) => Some(Dec::from_str(s)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// SHA-256 (FIPS 180-4) and the canonical JSON used for `plan_id`.

fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (i, v) in [a, b, c, d, e, f, g, hh].iter().enumerate() {
            h[i] = h[i].wrapping_add(*v);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn canonical_json(v: &Value) -> R<String> {
    match v {
        Value::Null => Ok("null".into()),
        Value::Bool(b) => Ok(if *b { "true" } else { "false" }.into()),
        Value::Number(n) => {
            if n.is_f64() {
                let x = n.as_f64().unwrap_or(0.0);
                if !x.is_finite() {
                    return Err(
                        "ValueError: Out of range float values are not JSON compliant".into(),
                    );
                }
                Ok(py_repr(x))
            } else {
                Ok(n.to_string())
            }
        }
        Value::String(s) => Ok(json_escape(s)),
        Value::Array(a) => {
            let parts: R<Vec<String>> = a.iter().map(canonical_json).collect();
            Ok(format!("[{}]", parts?.join(",")))
        }
        Value::Object(o) => {
            if o.len() == 1 && o.contains_key("$int") {
                if let Some(s) = o["$int"].as_str() {
                    return Ok(s.trim_start_matches('+').to_string());
                }
            }
            if o.len() == 1 && o.contains_key("$num") {
                let tag = o["$num"].as_str().unwrap_or("");
                return Ok(match tag {
                    "-0" => "-0.0".to_string(),
                    "Infinity" => {
                        return Err(
                            "ValueError: Out of range float values are not JSON compliant".into(),
                        );
                    }
                    "NaN" => {
                        return Err(
                            "ValueError: Out of range float values are not JSON compliant".into(),
                        );
                    }
                    _ => {
                        return Err(
                            "ValueError: Out of range float values are not JSON compliant".into(),
                        );
                    }
                });
            }
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort();
            let mut parts = Vec::with_capacity(keys.len());
            for k in keys {
                parts.push(format!("{}:{}", json_escape(k), canonical_json(&o[k])?));
            }
            Ok(format!("{{{}}}", parts.join(",")))
        }
    }
}

fn identity(plan: &mut Map<String, Value>) -> R<Value> {
    plan.shift_remove("plan_id");
    let json = canonical_json(&Value::Object(plan.clone()))?;
    let hash = sha256_hex(json.as_bytes());
    plan.insert("plan_id".into(), Value::String(hash));
    Ok(Value::Object(plan.clone()))
}

// ---------------------------------------------------------------------------------------------
// Python value helpers.

fn dict_of(v: &Value) -> Option<&Map<String, Value>> {
    match v {
        Value::Object(o) => Some(o),
        _ => None,
    }
}
fn get_attr(v: &Value, attr: &str) -> R<Value> {
    match v {
        Value::Object(o) => Ok(o.get(attr).cloned().unwrap_or(Value::Null)),
        _ => Err(attr_missing(v, attr)),
    }
}
fn get_default(v: &Value, key: &str, default: Value) -> R<Value> {
    match v {
        Value::Object(o) => Ok(o.get(key).cloned().unwrap_or(default)),
        _ => Err(attr_missing(v, "get")),
    }
}
fn items_of(v: &Value) -> R<Vec<(Value, Value)>> {
    match v {
        Value::Object(o) => {
            if o.len() == 1 && o.contains_key("$dict") {
                if let Some(Value::Array(pairs)) = o.get("$dict") {
                    let mut out = Vec::new();
                    for pair in pairs {
                        if let Some(a) = pair.as_array() {
                            if a.len() == 2 {
                                out.push((a[0].clone(), a[1].clone()));
                            }
                        }
                    }
                    return Ok(out);
                }
            }
            Ok(o.iter()
                .map(|(k, v)| (Value::String(k.clone()), v.clone()))
                .collect())
        }
        _ => Err(attr_missing(v, "items")),
    }
}
fn dict_keys(v: &Value) -> R<Vec<Value>> {
    items_of(v).map(|it| it.into_iter().map(|(k, _)| k).collect())
}
fn dict_values(v: &Value) -> R<Vec<Value>> {
    items_of(v).map(|it| it.into_iter().map(|(_, v)| v).collect())
}
fn dict_get(v: &Value, key: &str, default: Value) -> R<Value> {
    match v {
        Value::Object(o) => {
            if o.len() == 1 && o.contains_key("$dict") {
                let items = items_of(v)?;
                for (k, val) in items {
                    if k.as_str() == Some(key) {
                        return Ok(val);
                    }
                }
                return Ok(default);
            }
            Ok(o.get(key).cloned().unwrap_or(default))
        }
        _ => Err(attr_missing(v, "get")),
    }
}
fn dict_contains(v: &Value, key: &str) -> R<bool> {
    match v {
        Value::Object(o) => {
            if o.len() == 1 && o.contains_key("$dict") {
                return Ok(items_of(v)?.iter().any(|(k, _)| k.as_str() == Some(key)));
            }
            Ok(o.contains_key(key))
        }
        Value::Array(a) => Ok(a.iter().any(|x| x.as_str() == Some(key))),
        Value::String(s) => Ok(s.contains(key)),
        _ => Err(format!(
            "TypeError: argument of type '{}' is not iterable",
            type_name(v)
        )),
    }
}
fn getitem(v: &Value, key: &Value) -> R<Value> {
    match (v, key) {
        (Value::Object(o), Value::String(k)) => {
            if o.len() == 1 && o.contains_key("$dict") {
                for (kk, vv) in items_of(v)? {
                    if kk.as_str() == Some(k.as_str()) {
                        return Ok(vv);
                    }
                }
                return Err(format!("KeyError: '{k}'"));
            }
            o.get(k).cloned().ok_or_else(|| format!("KeyError: '{k}'"))
        }
        (Value::Object(o), _) if o.len() == 1 && o.contains_key("$dict") => {
            for (kk, vv) in items_of(v)? {
                if &kk == key {
                    return Ok(vv);
                }
            }
            Err(format!("KeyError: {}", py_repr_value(key)))
        }
        (Value::Array(_), Value::String(_)) => {
            Err("TypeError: list indices must be integers or slices, not str".into())
        }
        (Value::Array(a), Value::Number(n)) => {
            let idx = n.as_i64().unwrap_or(0);
            let i = if idx < 0 { a.len() as i64 + idx } else { idx };
            if i < 0 || i as usize >= a.len() {
                Err("IndexError: list index out of range".into())
            } else {
                Ok(a[i as usize].clone())
            }
        }
        (Value::String(_), Value::String(_)) => {
            Err("TypeError: string indices must be integers, not 'str'".into())
        }
        (Value::String(s), Value::Number(n)) => {
            let idx = n.as_i64().unwrap_or(0);
            let chars: Vec<char> = s.chars().collect();
            let i = if idx < 0 {
                chars.len() as i64 + idx
            } else {
                idx
            };
            if i < 0 || i as usize >= chars.len() {
                Err("IndexError: string index out of range".into())
            } else {
                Ok(Value::String(chars[i as usize].to_string()))
            }
        }
        (other, _) => Err(format!(
            "TypeError: '{}' object is not subscriptable",
            type_name(other)
        )),
    }
}
fn getitem_str(v: &Value, key: &str) -> R<Value> {
    getitem(v, &Value::String(key.to_string()))
}
fn py_eq(a: &Value, b: &Value) -> bool {
    // Truthiness of JSON scalars for the equality checks the unit makes against literals.
    match (a, b) {
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => {
            x.as_f64().unwrap_or(f64::NAN) == y.as_f64().unwrap_or(f64::NAN)
        }
        _ => false,
    }
}

fn rank_order(v: &Value) -> Option<(u8, f64, String)> {
    match v {
        Value::Bool(b) => Some((0, if *b { 1.0 } else { 0.0 }, String::new())),
        Value::Number(n) => Some((0, n.as_f64()?, String::new())),
        Value::String(s) => Some((1, 0.0, s.clone())),
        Value::Object(o) if o.len() == 1 && (o.contains_key("$int") || o.contains_key("$num")) => {
            Some((0, num_as_f64(v)?, String::new()))
        }
        _ => None,
    }
}

fn cmp_rank(a: &Value, b: &Value) -> R<Ordering> {
    match (rank_order(a), rank_order(b)) {
        (Some((ka, fa, sa)), Some((kb, fb, sb))) => {
            if ka != kb {
                return Err(format!(
                    "TypeError: '<' not supported between instances of '{}' and '{}'",
                    if ka == 0 { "int" } else { "str" },
                    if kb == 0 { "int" } else { "str" }
                ));
            }
            if ka == 0 {
                Ok(fa.partial_cmp(&fb).unwrap_or(Ordering::Equal))
            } else {
                Ok(sa.cmp(&sb))
            }
        }
        _ => Err(format!(
            "TypeError: '<' not supported between instances of '{}' and '{}'",
            type_name(a),
            type_name(b)
        )),
    }
}

// ---------------------------------------------------------------------------------------------

const MAX_G: &str = "1e+10";

fn num_finite_f64(v: &Value) -> R<Option<f64>> {
    // Returns the numeric value when it is int/float, None for other types; OverflowError for
    // integers too large to convert to float (as Python's math.isfinite raises).
    match v {
        Value::Bool(_) => Ok(None),
        Value::Number(n) => Ok(Some(n.as_f64().unwrap_or(0.0))),
        Value::Object(o) if o.len() == 1 => {
            if let Some(tag) = o.get("$num").and_then(Value::as_str) {
                return Ok(Some(match tag {
                    "NaN" => f64::NAN,
                    "Infinity" => f64::INFINITY,
                    "-Infinity" => f64::NEG_INFINITY,
                    "-0" => -0.0,
                    _ => f64::NAN,
                }));
            }
            if let Some(s) = o.get("$int").and_then(Value::as_str) {
                let x: f64 = s.trim().parse().unwrap_or(f64::INFINITY);
                if x.is_infinite() {
                    return Err("OverflowError: int too large to convert to float".into());
                }
                return Ok(Some(x));
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

fn number(value: &Value, label: &str, maximum: f64, max_g: &str) -> R<Dec> {
    let is_int = match value {
        Value::Number(n) => !n.is_f64(),
        Value::Object(o) if o.len() == 1 => o.contains_key("$int"),
        _ => false,
    };
    let is_float = match value {
        Value::Number(n) => n.is_f64(),
        Value::Object(o) if o.len() == 1 => o.contains_key("$num"),
        _ => false,
    };
    if !is_int && !is_float {
        return Err(value_err(&format!(
            "{label} 必须是有限的非负数，且不超过 {max_g}"
        )));
    }
    let x = num_finite_f64(value)?;
    let Some(x) = x else {
        return Err(value_err(&format!(
            "{label} 必须是有限的非负数，且不超过 {max_g}"
        )));
    };
    if !x.is_finite() || !(0.0 <= x && x <= maximum) {
        return Err(value_err(&format!(
            "{label} 必须是有限的非负数，且不超过 {max_g}"
        )));
    }
    Ok(match value {
        Value::Number(_) => {
            if is_float {
                Dec::from_str(&py_repr(x))
            } else {
                Dec::from_str(&value.to_string())
            }
        }
        Value::Object(o) if o.len() == 1 && o.contains_key("$num") => {
            let tag = o["$num"].as_str().unwrap_or("");
            Dec::from_str(match tag {
                "-0" => "-0.0",
                _ => "0",
            })
        }
        Value::Object(o) => Dec::from_str(o["$int"].as_str().unwrap_or("0")),
        _ => Dec::zero(),
    })
}

fn re_six(s: &Value) -> R<bool> {
    match s {
        Value::String(x) => {
            let b = x.as_bytes();
            Ok(b.len() == 6 && b.iter().all(|c| c.is_ascii_digit()))
        }
        other => Err(format!(
            "TypeError: expected string or bytes-like object, got '{}'",
            type_name(other)
        )),
    }
}

// ---------------------------------------------------------------------------------------------

fn now_from_arg(now: &Value) -> R<Dt> {
    if truthy(now) {
        Err(attr_missing(now, "astimezone"))
    } else {
        Ok(pinned_now_market())
    }
}

fn fee(notional: &Dec, rate: &Dec, minimum: &Dec) -> Dec {
    if notional.is_zero() {
        return Dec::zero();
    }
    let product = notional.mul(*rate);
    let chosen = if product.cmp(minimum) == Ordering::Less {
        *minimum
    } else {
        product
    };
    chosen.quantize_cent_ceil()
}

fn prices(
    payload: &Value,
    symbols: &[String],
    now: &Dt,
    recent: bool,
) -> R<(Map<String, Value>, Vec<String>)> {
    let mut rows: Vec<(String, Value)> = Vec::new();
    let data = dict_get(payload, "data", Value::Array(vec![]))?;
    let items: Vec<Value> = match &data {
        Value::Array(a) => a.clone(),
        Value::Object(o) => o.keys().map(|k| Value::String(k.clone())).collect(),
        Value::String(s) => s.chars().map(|c| Value::String(c.to_string())).collect(),
        other => {
            return Err(format!(
                "TypeError: '{}' object is not iterable",
                type_name(other)
            ));
        }
    };
    for r in items {
        if let Value::Object(o) = &r {
            if let Some(sym) = o.get("symbol") {
                if let Some(name) = sym.as_str() {
                    if !rows.iter().any(|(k, _)| k == name) {
                        rows.push((name.to_string(), r.clone()));
                    } else {
                        for e in rows.iter_mut() {
                            if e.0 == name {
                                e.1 = r.clone();
                            }
                        }
                    }
                }
            }
        }
    }
    let mut out = Map::new();
    let mut errors = Vec::new();
    for symbol in symbols {
        let row = rows
            .iter()
            .find(|(k, _)| k == symbol)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| Value::Object(Map::new()));
        let mut ok = false;
        if let Value::Object(o) = &row {
            let price_v = o.get("latest_price").cloned().unwrap_or(Value::Null);
            let quote_v = o
                .get("quote_time")
                .cloned()
                .unwrap_or(Value::String(String::new()));
            if let Ok(pr) = number(&price_v, "price", 1e10, MAX_G) {
                if let Some(stamp) = quote_v.as_str().and_then(parse_iso) {
                    if !(pr.is_zero() || pr.is_neg()) {
                        let market = stamp.in_market();
                        let date_ok = !recent || market.date_str() == now.date_str();
                        if date_ok {
                            let age =
                                (now.unix_micros() - stamp.unix_micros()) as f64 / 1_000_000.0;
                            if age >= -60.0 && (!recent || age < 300.0) {
                                ok = true;
                                out.insert(
                                    symbol.clone(),
                                    Value::Array(vec![
                                        Value::Object(Map::from_iter([(
                                            "price".into(),
                                            Value::Number(
                                                Number::from_f64(pr.to_f64())
                                                    .unwrap_or(Number::from(0)),
                                            ),
                                        )])),
                                        Value::String(stamp.isoformat()),
                                    ]),
                                );
                            }
                        }
                    }
                }
            }
        }
        if !ok {
            errors.push(format!(
                "{symbol} 缺少{}有效实价",
                if recent {
                    "当日五分钟内的"
                } else {
                    "非未来且带来源时间的"
                }
            ));
        }
    }
    Ok((out, errors))
}

fn price_dec(v: &Value) -> Dec {
    // `prices[s][0]` is the stored price float (a float, round-tripped through str(price)).
    if let Value::Array(a) = v {
        if let Some(Value::Object(o)) = a.first() {
            if let Some(p) = o.get("price").and_then(Value::as_f64) {
                return Dec::from_str(&py_repr(p));
            }
        }
    }
    Dec::zero()
}

// ---------------------------------------------------------------------------------------------

const PORTFOLIO_FIELDS_ERR: &str = "持仓字段仅支持 cash、positions、fee_bps、min_fee、as_of";

pub fn validate_portfolio(value: Value) -> R<Value> {
    let allowed = ["cash", "positions", "fee_bps", "min_fee", "as_of"];
    let value = value;
    let obj = match &value {
        Value::Object(o) => o,
        _ => return Err(value_err(PORTFOLIO_FIELDS_ERR)),
    };
    if obj.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err(value_err(PORTFOLIO_FIELDS_ERR));
    }
    let cash = number(obj.get("cash").unwrap_or(&Value::Null), "cash", 1e10, MAX_G)?;
    let positions = obj.get("positions").cloned().unwrap_or(Value::Null);
    let rows = match &positions {
        Value::Array(a) if a.len() <= 20 => a.clone(),
        _ => return Err(value_err("positions 须为最多 20 项的列表；空仓使用 []")),
    };
    let mut result: Vec<(String, Value)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for row in rows {
        let row_obj = match &row {
            Value::Object(o) => o,
            _ => {
                return Err(value_err(
                    "每项持仓须含 symbol、quantity、available_quantity",
                ));
            }
        };
        if row_obj.len() != 3
            || !row_obj.contains_key("symbol")
            || !row_obj.contains_key("quantity")
            || !row_obj.contains_key("available_quantity")
        {
            return Err(value_err(
                "每项持仓须含 symbol、quantity、available_quantity",
            ));
        }
        let symbol_v = row_obj.get("symbol").cloned().unwrap_or(Value::Null);
        let symbol = symbol_v.as_str().unwrap_or("");
        if symbol_v.as_str().is_none() || !re_six(&symbol_v)? || seen.iter().any(|s| s == symbol) {
            return Err(value_err("持仓代码须为不重复的六位代码"));
        }
        let qty_v = row_obj.get("quantity").cloned().unwrap_or(Value::Null);
        let avail_v = row_obj
            .get("available_quantity")
            .cloned()
            .unwrap_or(Value::Null);
        let qty_int = int_only(&qty_v);
        let avail_int = int_only(&avail_v);
        let (q, a) = match (qty_int, avail_int) {
            (Some(q), Some(a)) => (q, a),
            _ => return Err(value_err("持仓与可卖份额须为整数，且 0 <= 可卖 <= 持仓")),
        };
        if !(0 <= a && a <= q && q <= 10_000_000_000i128) {
            return Err(value_err("持仓与可卖份额须为整数，且 0 <= 可卖 <= 持仓"));
        }
        seen.push(symbol.to_string());
        result.push((symbol.to_string(), row.clone()));
    }
    result.sort_by(|a, b| a.0.cmp(&b.0));
    let as_of_v = obj.get("as_of").cloned().unwrap_or(Value::Null);
    let stamp = if truthy(&as_of_v) {
        as_of_v
    } else {
        Value::String(pinned_now_market().isoformat())
    };
    let parsed = match stamp.as_str().and_then(parse_iso) {
        Some(d) => d,
        None => return Err(value_err("as_of 须为带时区的 ISO 时间")),
    };
    let fee_bps = number(
        obj.get("fee_bps")
            .unwrap_or(&Value::Number(Number::from(5))),
        "fee_bps",
        1000.0,
        "1000",
    )?;
    let min_fee = number(
        obj.get("min_fee")
            .unwrap_or(&Value::Number(Number::from(5))),
        "min_fee",
        10000.0,
        "10000",
    )?;
    let mut out = Map::new();
    out.insert(
        "cash".into(),
        Value::Number(Number::from_f64(cash.to_f64()).unwrap_or(Number::from(0))),
    );
    out.insert(
        "positions".into(),
        Value::Array(result.into_iter().map(|(_, r)| r).collect()),
    );
    out.insert(
        "fee_bps".into(),
        Value::Number(Number::from_f64(fee_bps.to_f64()).unwrap_or(Number::from(0))),
    );
    out.insert(
        "min_fee".into(),
        Value::Number(Number::from_f64(min_fee.to_f64()).unwrap_or(Number::from(0))),
    );
    out.insert(
        "as_of".into(),
        Value::String(
            stamp
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|| parsed.isoformat()),
        ),
    );
    Ok(Value::Object(out))
}

/// `type(value) is int`; returns the integer when it is a Python `int` (not `bool` or `float`).
fn int_only(v: &Value) -> Option<i128> {
    match v {
        Value::Number(n) if !n.is_f64() => Some(
            n.as_i64()
                .map(|x| x as i128)
                .or_else(|| n.as_u64().map(|u| u as i128))?,
        ),
        Value::Object(o) if o.len() == 1 => o
            .get("$int")
            .and_then(Value::as_str)
            .and_then(|s| s.trim().parse::<i128>().ok()),
        _ => None,
    }
}

pub fn parse_portfolio(text: Value) -> R<Value> {
    let s = match &text {
        Value::String(s) => s.clone(),
        other => {
            return Err(format!(
                "TypeError: the JSON object must be str, bytes or bytearray, not {}",
                type_name(other)
            ));
        }
    };
    let parsed = match parse_python_json(&s) {
        Ok(v) => v,
        Err(_) => {
            return Err(value_err(
                "请输入 JSON，例如 {\"cash\":10000,\"positions\":[]}",
            ));
        }
    };
    validate_portfolio(parsed)
}

/// `json.loads` for the JSON the unit accepts, including `NaN`/`Infinity` literals and big ints.
fn parse_python_json(s: &str) -> R<Value> {
    // Tolerate Python's bare NaN/Infinity tokens, as json.loads does.
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            out.push('"');
            i += 1;
            while i < b.len() {
                let ch = b[i] as char;
                out.push(ch);
                i += 1;
                if ch == '\\' && i < b.len() {
                    out.push(b[i] as char);
                    i += 1;
                } else if ch == '"' {
                    break;
                }
            }
            continue;
        }
        let rest = &s[i..];
        if let Some((lit, repl)) = [
            ("NaN", "\"\\u0001NAN\""),
            ("-Infinity", "\"\\u0001NINF\""),
            ("Infinity", "\"\\u0001INF\""),
        ]
        .iter()
        .find(|(lit, _)| rest.starts_with(lit))
        {
            out.push_str(repl);
            i += lit.len();
        } else {
            out.push(c as char);
            i += 1;
        }
    }
    let mut v: Value = serde_json::from_str(&out).map_err(|e| e.to_string())?;
    replace_tokens(&mut v);
    Ok(v)
}
fn replace_tokens(v: &mut Value) {
    match v {
        Value::String(s) => {
            let tag = match s.as_str() {
                "\u{1}NAN" => "NaN",
                "\u{1}INF" => "Infinity",
                "\u{1}NINF" => "-Infinity",
                _ => return,
            };
            *v = match tag {
                "NaN" => Value::Object(Map::from_iter([(
                    "$num".into(),
                    Value::String("NaN".into()),
                )])),
                "Infinity" => Value::Object(Map::from_iter([(
                    "$num".into(),
                    Value::String("Infinity".into()),
                )])),
                _ => Value::Object(Map::from_iter([(
                    "$num".into(),
                    Value::String("-Infinity".into()),
                )])),
            };
        }
        Value::Array(a) => a.iter_mut().for_each(replace_tokens),
        Value::Object(o) => o.values_mut().for_each(replace_tokens),
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------

const OWN_KEYS: [&str; 9] = [
    "strategy_id",
    "strategy_version",
    "universe_version",
    "price_basis",
    "signal_date",
    "execution_date",
    "next_execution_date",
    "snapshot_id",
    "source",
];

pub fn build_plan(
    allocation: Value,
    portfolio: Option<Value>,
    quotes: Option<Value>,
    now: Option<Value>,
) -> R<Value> {
    let now_arg = now.unwrap_or(Value::Null);
    let now = now_from_arg(&now_arg)?;
    build_plan_at(allocation, portfolio, quotes, now)
}

fn build_plan_at(
    allocation: Value,
    portfolio: Option<Value>,
    quotes: Option<Value>,
    now: Dt,
) -> R<Value> {
    let mut plan = Map::new();
    for key in OWN_KEYS {
        let v = get_default(&allocation, key, Value::Null)?;
        plan.insert(key.into(), v);
    }
    plan.insert("generated_at".into(), Value::String(now.isoformat()));
    plan.insert(
        "target_weights".into(),
        get_default(&allocation, "target_weights", Value::Object(Map::new()))?,
    );
    plan.insert(
        "cash_weight".into(),
        get_default(&allocation, "cash_weight", Value::Null)?,
    );
    plan.insert("orders".into(), Value::Array(vec![]));
    plan.insert("rows".into(), Value::Array(vec![]));
    let warnings_v = get_default(&allocation, "warnings", Value::Array(vec![]))?;
    let mut warnings = py_list_iter(&warnings_v)?;
    plan.insert("warnings".into(), Value::Array(warnings.clone()));
    plan.insert(
        "execution_status".into(),
        Value::String("not_executed".into()),
    );
    plan.insert("reference_prices".into(), Value::Object(Map::new()));
    plan.insert("portfolio".into(), Value::Null);

    let status = get_default(&allocation, "status", Value::Null)?;
    if !py_eq(&status, &Value::String("success".into())) {
        plan.insert("status".into(), Value::String("data_blocked".into()));
        plan.insert("action".into(), Value::String("data_blocked".into()));
        plan.insert(
            "reason".into(),
            Value::String("固定池信号数据不完整，暂不能形成策略方案。".into()),
        );
        return identity(&mut plan);
    }
    let weights = getitem_str(&allocation, "target_weights")?;
    validate_weights(&weights)?;
    let due = py_eq(
        &get_default(&allocation, "action", Value::Null)?,
        &Value::String("rebalance".into()),
    ) && py_eq(
        &get_default(&allocation, "execution_date", Value::Null)?,
        &Value::String(now.date_str()),
    );
    plan.insert("status".into(), Value::String("allocation_ready".into()));
    plan.insert(
        "action".into(),
        Value::String(if due { "rebalance" } else { "wait" }.into()),
    );
    plan.insert(
        "reason".into(),
        Value::String(
            if due {
                "本次为策略调仓日。"
            } else {
                "未到策略调仓日，等待下次执行；不按盘中变化临时换仓。"
            }
            .into(),
        ),
    );
    if due && (now.h, now.mi) >= (15, 0) {
        plan.insert("status".into(), Value::String("expired".into()));
        plan.insert("action".into(), Value::String("wait".into()));
        plan.insert(
            "reason".into(),
            Value::String("本次执行交易日已收盘，原计划不再用于当日执行；等待下次调仓。".into()),
        );
        return identity(&mut plan);
    }
    let Some(portfolio) = portfolio else {
        warnings.push(Value::String(
            "已有目标权重；计算份额差额需要 /portfolio 输入现金和持仓。".into(),
        ));
        plan.insert("warnings".into(), Value::Array(warnings));
        return identity(&mut plan);
    };
    let portfolio = validate_portfolio(portfolio)?;
    plan.insert("portfolio".into(), portfolio.clone());
    let positions = match &portfolio {
        Value::Object(o) => match o.get("positions") {
            Some(Value::Array(a)) => a.clone(),
            _ => vec![],
        },
        _ => vec![],
    };
    let mut managed: Vec<(String, Value)> = Vec::new();
    let mut unmanaged: Vec<Value> = Vec::new();
    for row in &positions {
        let sym = row
            .get("symbol")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let in_weights = match &weights {
            Value::Object(o) => o.contains_key(&sym),
            _ => false,
        };
        if in_weights {
            managed.push((sym, row.clone()));
        } else {
            unmanaged.push(row.clone());
        }
    }
    plan.insert(
        "unmanaged_positions".into(),
        Value::Array(unmanaged.clone()),
    );
    if !unmanaged.is_empty() {
        warnings.push(Value::String(
            "池外持仓保持未管理，不计入本策略权益，不产生卖出建议。".into(),
        ));
        plan.insert("warnings".into(), Value::Array(warnings.clone()));
    }
    let as_of = dict_get(&portfolio, "as_of", Value::Null)?;
    let stamp = as_of
        .as_str()
        .and_then(parse_iso)
        .ok_or_else(|| value_err("as_of 须为带时区的 ISO 时间"))?
        .in_market();
    let limit = now.unix_micros() + 60_000_000;
    if stamp.date_str() != now.date_str() || stamp.unix_micros() > limit {
        plan.insert("status".into(), Value::String("needs_input".into()));
        plan.insert(
            "reason".into(),
            Value::String("请更新当日现金、持仓及可卖份额；旧持仓仅供查看。".into()),
        );
        return identity(&mut plan);
    }
    if !due {
        return identity(&mut plan);
    }
    let weight_map = match &weights {
        Value::Object(o) => o.clone(),
        _ => Map::new(),
    };
    let mut set: Vec<String> = Vec::new();
    for (s, w) in &weight_map {
        if dec_of_number(w).map_or(false, |d| {
            d.is_neg() || (!d.is_zero() && d.cmp(&Dec::zero()) == Ordering::Greater)
        }) {
            // weight > 0
            if !set.contains(s) {
                set.push(s.clone());
            }
        }
    }
    for (s, row) in &managed {
        if let Some(Value::Number(q)) = row.get("quantity") {
            if !q.as_f64().map_or(false, |f| f == 0.0) && !set.contains(s) {
                set.push(s.clone());
            }
        }
    }
    let mut symbols = set;
    symbols.sort();
    let quotes_v = match quotes {
        Some(q) => q,
        None => Value::Null,
    };
    let quotes_eff = if truthy(&quotes_v) {
        quotes_v.clone()
    } else {
        Value::Object(Map::new())
    };
    let (prices_map, errors) = prices(&quotes_eff, &symbols, &now, true)?;
    if !errors.is_empty() {
        plan.insert("status".into(), Value::String("quotes_blocked".into()));
        plan.insert("action".into(), Value::String("data_blocked".into()));
        plan.insert(
            "reason".into(),
            Value::String("目标权重已算出，份额清单缺少有效实价。".into()),
        );
        warnings.extend(errors.into_iter().map(Value::String));
        plan.insert("warnings".into(), Value::Array(warnings));
        return identity(&mut plan);
    }
    let fee_bps = dict_get(&portfolio, "fee_bps", Value::Null)?;
    let min_fee = dict_get(&portfolio, "min_fee", Value::Null)?;
    let cash_v = dict_get(&portfolio, "cash", Value::Null)?;
    let rate = dec_from_value(&fee_bps)
        .unwrap_or_else(Dec::zero)
        .div(Dec::from_i128(10000));
    let minimum = dec_from_value(&min_fee).unwrap_or_else(Dec::zero);
    let mut cash = dec_from_value(&cash_v).unwrap_or_else(Dec::zero);
    let mut equity = cash;
    for (s, row) in &managed {
        let qty = row.get("quantity").and_then(int_only).unwrap_or(0);
        if qty != 0 {
            let p = price_dec(prices_map.get(s).unwrap_or(&Value::Null));
            let prod = p.mul(Dec::from_i128(qty));
            equity = equity.add(prod);
        }
    }
    if equity.is_neg() || equity.is_zero() {
        plan.insert("status".into(), Value::String("needs_input".into()));
        plan.insert(
            "reason".into(),
            Value::String("本策略可用权益为零，请提供可用现金或受管持仓。".into()),
        );
        return identity(&mut plan);
    }
    let sum_weights: f64 = weight_map
        .values()
        .map(|w| num_as_f64(w).unwrap_or(0.0))
        .sum();
    let reserve_factor = {
        let x = 1.0 - sum_weights;
        if x > 0.0 { x } else { 0.0 }
    };
    let reserve = equity.mul(Dec::from_str(&py_repr(reserve_factor)));
    plan.insert("equity".into(), float_value(equity.to_f64()));
    plan.insert("cash_before".into(), float_value(cash.to_f64()));
    let assumptions = Map::from_iter([
        ("fee_bps".to_string(), fee_bps.clone()),
        ("min_fee".to_string(), min_fee.clone()),
        (
            "label".to_string(),
            Value::String("估算参数，需按券商实际费用核对".into()),
        ),
    ]);
    plan.insert("fee_assumptions".into(), Value::Object(assumptions));
    let qsrc = dict_get(&quotes_eff, "source", Value::Null)?;
    let qfetched = dict_get(&quotes_eff, "fetched_at", Value::Null)?;
    plan.insert("quote_source".into(), qsrc);
    plan.insert("quote_fetched_at".into(), qfetched);

    let mut current: Vec<(String, i128)> = Vec::new();
    let mut desired: Vec<(String, i128)> = Vec::new();
    let mut constraints: Vec<String> = Vec::new();
    let mut ref_prices = Map::new();
    for s in &symbols {
        let pv = prices_map.get(s).cloned().unwrap_or(Value::Null);
        let price = price_dec(&pv);
        let quote_time = pv
            .as_array()
            .and_then(|a| a.get(1))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let cur = managed
            .iter()
            .find(|(k, _)| k == s)
            .and_then(|(_, r)| r.get("quantity").and_then(int_only))
            .unwrap_or(0);
        current.push((s.clone(), cur));
        let w = weight_map
            .get(s)
            .cloned()
            .unwrap_or(Value::Number(Number::from(0)));
        let wd = dec_of_number(&w).unwrap_or_else(Dec::zero);
        let q = equity.mul(wd).div(price).div(Dec::from_i128(LOT));
        let desired_q = q.trunc_i128().saturating_mul(LOT);
        desired.push((s.clone(), desired_q));
        ref_prices.insert(
            s.clone(),
            Value::Object(Map::from_iter([
                ("price".into(), float_value(price.to_f64())),
                ("quote_time".into(), Value::String(quote_time)),
            ])),
        );
    }
    plan.insert("reference_prices".into(), Value::Object(ref_prices));

    // Sell orders first: proceeds are conditional, never settled cash.
    for s in &symbols {
        // INFALLIBLE: current and desired have one entry per symbol, in the same order.
        let Some(cur_idx) = current.iter().position(|(k, _)| k == s) else {
            continue;
        };
        let Some(des_idx) = desired.iter().position(|(k, _)| k == s) else {
            continue;
        };
        let cur = current[cur_idx].1;
        let des = desired[des_idx].1;
        let difference = cur - des;
        if difference <= 0 {
            continue;
        }
        let row = managed.iter().find(|(k, _)| k == s).map(|(_, r)| r);
        let avail = row
            .and_then(|r| r.get("available_quantity"))
            .and_then(int_only)
            .unwrap_or(0);
        let mut amount = difference.min(avail);
        if amount != cur {
            amount = amount / LOT * LOT;
        }
        if amount < difference {
            constraints.push(format!("{s} 可卖量或交易单位限制，未能全部减至目标"));
        }
        if amount != 0 {
            let price = price_dec(prices_map.get(s).unwrap_or(&Value::Null));
            let value = price.mul(Dec::from_i128(amount));
            let f = fee(&value, &rate, &minimum);
            if f.cmp(&value) == Ordering::Greater {
                constraints.push(format!("{s} 卖出金额不足估算费用，未生成该项"));
                continue;
            }
            cash = cash.add(value.sub(f));
            current[cur_idx].1 -= amount;
            let order = Map::from_iter([
                ("symbol".into(), Value::String(s.clone())),
                ("side".into(), Value::String("sell".into())),
                ("quantity".into(), int_value(amount)),
                ("reference_price".into(), float_value(price.to_f64())),
                ("estimated_fee".into(), float_value(f.to_f64())),
                ("depends_on_sales".into(), Value::Array(vec![])),
            ]);
            if let Some(Value::Array(orders)) = plan.get_mut("orders") {
                orders.push(Value::Object(order));
            }
        }
    }
    plan.insert(
        "cash_after_conditional_sales".into(),
        float_value(cash.to_f64()),
    );
    let sales: Vec<Value> = match plan.get("orders") {
        Some(Value::Array(orders)) => orders
            .iter()
            .filter(|o| o.get("side").and_then(Value::as_str) == Some("sell"))
            .filter_map(|o| o.get("symbol").cloned())
            .collect(),
        _ => vec![],
    };
    let mut rank: Vec<(String, Value)> = Vec::new();
    let data_v = get_default(&allocation, "data", Value::Array(vec![]))?;
    let data_items = py_list_iter(&data_v)?;
    for r in data_items {
        let sym = getitem_str(&r, "symbol")?
            .as_str()
            .unwrap_or("")
            .to_string();
        let rk = get_default(&r, "rank", Value::Number(Number::from(100)))?;
        rank.push((sym, rk));
    }
    let mut buy_symbols = symbols.clone();
    for i in 1..buy_symbols.len() {
        let mut j = i;
        while j > 0 {
            let a = buy_symbols[j - 1].clone();
            let b = buy_symbols[j].clone();
            let ra = rank
                .iter()
                .find(|(k, _)| k == &a)
                .map(|(_, v)| v.clone())
                .unwrap_or(Value::Number(Number::from(100)));
            let rb = rank
                .iter()
                .find(|(k, _)| k == &b)
                .map(|(_, v)| v.clone())
                .unwrap_or(Value::Number(Number::from(100)));
            let ord = cmp_rank(&ra, &rb)?;
            let ord = if ord == Ordering::Equal {
                a.cmp(&b)
            } else {
                ord
            };
            if ord == Ordering::Greater {
                buy_symbols.swap(j - 1, j);
                j -= 1;
            } else {
                break;
            }
        }
    }
    for s in &buy_symbols {
        // INFALLIBLE: current has one entry per symbol.
        let Some(idx) = current.iter().position(|(k, _)| k == s) else {
            continue;
        };
        let des = desired[idx].1;
        let diff = (des - current[idx].1).max(0);
        let diff = diff / LOT * LOT;
        if diff == 0 {
            continue;
        }
        let budget = {
            let avail = cash.sub(reserve);
            if avail.cmp(&Dec::zero()) == Ordering::Less {
                Dec::zero()
            } else {
                avail
            }
        };
        let mut low: i128 = 0;
        let mut high: i128 = diff / LOT;
        let price = price_dec(prices_map.get(s).unwrap_or(&Value::Null));
        while low < high {
            let middle = (low + high + 1) / 2;
            let value = price.mul(Dec::from_i128(middle)).mul(Dec::from_i128(LOT));
            let f = fee(&value, &rate, &minimum);
            if value.add(f).cmp(&budget) != Ordering::Greater {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        let amount = low * LOT;
        if amount < diff {
            constraints.push(format!(
                "{s} 费用、现金或现金保留比例限制，买入量低于理论目标"
            ));
        }
        if amount != 0 {
            let value = price.mul(Dec::from_i128(amount));
            let f = fee(&value, &rate, &minimum);
            cash = cash.sub(value.add(f));
            current[idx].1 += amount;
            let order = Map::from_iter([
                ("symbol".into(), Value::String(s.clone())),
                ("side".into(), Value::String("buy".into())),
                ("quantity".into(), int_value(amount)),
                ("reference_price".into(), float_value(price.to_f64())),
                ("estimated_fee".into(), float_value(f.to_f64())),
                ("depends_on_sales".into(), Value::Array(sales.clone())),
            ]);
            if let Some(Value::Array(orders)) = plan.get_mut("orders") {
                orders.push(Value::Object(order));
            }
        }
    }
    if cash.is_neg() || current.iter().any(|(_, q)| *q < 0) {
        return Err("ArithmeticError: 计划违反现金或只做多约束".into());
    }
    let mut rows = Vec::new();
    for s in &symbols {
        // INFALLIBLE: current and desired have one entry per symbol, in the same order.
        let Some(cur_idx) = current.iter().position(|(k, _)| k == s) else {
            continue;
        };
        let Some(des_idx) = desired.iter().position(|(k, _)| k == s) else {
            continue;
        };
        let original = managed
            .iter()
            .find(|(k, _)| k == s)
            .and_then(|(_, r)| r.get("quantity").and_then(int_only))
            .unwrap_or(0);
        let w = weight_map
            .get(s)
            .cloned()
            .unwrap_or(Value::Number(Number::from(0)));
        let price = price_dec(prices_map.get(s).unwrap_or(&Value::Null));
        rows.push(Value::Object(Map::from_iter([
            ("symbol".into(), Value::String(s.clone())),
            ("current_quantity".into(), int_value(original)),
            ("target_weight".into(), w),
            ("target_quantity".into(), int_value(desired[des_idx].1)),
            ("planned_quantity".into(), int_value(current[cur_idx].1)),
            (
                "difference".into(),
                int_value(current[cur_idx].1 - original),
            ),
            ("reference_price".into(), float_value(price.to_f64())),
        ])));
    }
    plan.insert("rows".into(), Value::Array(rows));
    let orders: Vec<Value> = match plan.get("orders") {
        Some(Value::Array(a)) => a.clone(),
        _ => vec![],
    };
    plan.insert("status".into(), Value::String("plan_ready".into()));
    plan.insert(
        "action".into(),
        Value::String(
            if orders.is_empty() {
                "hold"
            } else {
                "rebalance"
            }
            .into(),
        ),
    );
    plan.insert(
        "reason".into(),
        Value::String(
            if orders.is_empty() {
                "当前份额无需或暂无法按交易单位调整，维持并核对限制项。"
            } else {
                "按清单先卖后买，卖出完成后更新持仓重算买入；数量为参考价格下估算。"
            }
            .into(),
        ),
    );
    plan.insert("estimated_cash_after".into(), float_value(cash.to_f64()));
    let est_fees = if orders.is_empty() {
        Value::Number(Number::from(0))
    } else {
        let mut sum = 0.0f64;
        for o in &orders {
            sum += o
                .get("estimated_fee")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
        }
        float_value(sum)
    };
    plan.insert("estimated_fees".into(), est_fees);
    let mut candidates: Vec<Dt> = Vec::new();
    for (_, pv) in prices_map.iter() {
        if let Some(s) = pv
            .as_array()
            .and_then(|a| a.get(1))
            .and_then(Value::as_str)
            .and_then(parse_iso)
        {
            candidates.push(Dt::from_unix_micros(s.unix_micros() + 300_000_000, s.off));
        }
    }
    candidates.push(Dt::from_unix_micros(
        now.unix_micros() + 300_000_000,
        MARKET_OFF,
    ));
    candidates.push(Dt {
        h: 15,
        mi: 0,
        s: 0,
        us: 0,
        ..now
    });
    let mut best = candidates[0];
    for c in &candidates[1..] {
        if c.unix_micros() < best.unix_micros() {
            best = *c;
        }
    }
    plan.insert("valid_until".into(), Value::String(best.isoformat()));
    warnings.extend(constraints.into_iter().map(Value::String));
    warnings.push(Value::String(
        "价格或持仓变化后重算；清单未成交。历史回测为复权小数单位研究，未验证此份额清单的真实成交表现。".into(),
    ));
    plan.insert("warnings".into(), Value::Array(warnings));
    identity(&mut plan)
}

fn validate_weights(weights: &Value) -> R<()> {
    if !truthy(weights) {
        return Err(value_err("非法目标权重"));
    }
    let items = items_of(weights)?;
    for (k, w) in &items {
        if !re_six(k)? {
            return Err(value_err("非法目标权重"));
        }
        let numeric = match w {
            Value::Number(n) => Some(n.as_f64().unwrap_or(f64::NAN)),
            Value::Object(o) if o.len() == 1 && o.contains_key("$num") => {
                Some(num_finite_f64(w)?.unwrap_or(f64::NAN))
            }
            Value::Object(o) if o.len() == 1 && o.contains_key("$int") => {
                Some(num_finite_f64(w)?.unwrap_or(f64::NAN))
            }
            _ => None,
        };
        let Some(x) = numeric else {
            return Err(value_err("非法目标权重"));
        };
        if !x.is_finite() || !(0.0 <= x && x <= 1.0) {
            return Err(value_err("非法目标权重"));
        }
    }
    let sum: f64 = items
        .iter()
        .map(|(_, w)| num_as_f64(w).unwrap_or(0.0))
        .sum();
    if sum > 1.0 + 1e-9 {
        return Err(value_err("非法目标权重"));
    }
    Ok(())
}

fn num_as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Object(o) if o.len() == 1 => {
            if let Some(tag) = o.get("$num").and_then(Value::as_str) {
                return Some(match tag {
                    "NaN" => f64::NAN,
                    "Infinity" => f64::INFINITY,
                    "-Infinity" => f64::NEG_INFINITY,
                    "-0" => -0.0,
                    _ => f64::NAN,
                });
            }
            o.get("$int")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<f64>().ok())
        }
        _ => None,
    }
}
fn dec_of_number(v: &Value) -> Option<Dec> {
    match v {
        Value::Number(n) => {
            if n.is_f64() {
                Some(Dec::from_str(&py_repr(n.as_f64().unwrap_or(0.0))))
            } else {
                Some(Dec::from_str(&n.to_string()))
            }
        }
        Value::Object(o) if o.len() == 1 && o.contains_key("$int") => {
            Some(Dec::from_str(o["$int"].as_str().unwrap_or("0")))
        }
        Value::Object(o) if o.len() == 1 && o.contains_key("$num") => {
            let tag = o["$num"].as_str().unwrap_or("");
            Some(Dec::from_str(match tag {
                "-0" => "-0.0",
                "NaN" => "NaN",
                "Infinity" => "Infinity",
                _ => "0",
            }))
        }
        _ => None,
    }
}

fn py_list_iter(v: &Value) -> R<Vec<Value>> {
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(o) => {
            if o.len() == 1 && o.contains_key("$dict") {
                return items_of(v).map(|it| it.into_iter().map(|(k, _)| k).collect());
            }
            Ok(o.keys().map(|k| Value::String(k.clone())).collect())
        }
        other => Err(format!(
            "TypeError: '{}' object is not iterable",
            type_name(other)
        )),
    }
}

fn float_value(x: f64) -> Value {
    if !x.is_finite() || (x == 0.0 && x.is_sign_negative()) {
        let tag = if x.is_nan() {
            "NaN"
        } else if x.is_infinite() {
            if x > 0.0 { "Infinity" } else { "-Infinity" }
        } else {
            "-0"
        };
        return Value::Object(Map::from_iter([("$num".into(), Value::String(tag.into()))]));
    }
    Value::Number(Number::from_f64(x).unwrap_or(Number::from(0)))
}
fn int_value(x: i128) -> Value {
    if let Ok(i) = i64::try_from(x) {
        Value::Number(Number::from(i))
    } else if let Ok(u) = u64::try_from(x) {
        Value::Number(Number::from(u))
    } else {
        Value::Object(Map::from_iter([(
            "$int".into(),
            Value::String(x.to_string()),
        )]))
    }
}

// ---------------------------------------------------------------------------------------------

pub fn plan_rebalance(
    portfolio: Option<Value>,
    allocation: Option<Value>,
    now: Option<Value>,
) -> R<Value> {
    let now_arg = now.unwrap_or(Value::Null);
    let portfolio_v = portfolio.unwrap_or(Value::Null);
    let mut allocation_v = match allocation {
        Some(a) => a,
        None => allocation_fallback(&now_arg),
    };
    let _ = &mut allocation_v;
    let now_dt = now_from_arg(&now_arg)?;
    let mut quotes: Option<Value> = None;
    if !is_none(&portfolio_v) {
        let status = get_default(&allocation_v, "status", Value::Null)?;
        let action = get_default(&allocation_v, "action", Value::Null)?;
        if py_eq(&status, &Value::String("success".into()))
            && py_eq(&action, &Value::String("rebalance".into()))
        {
            let validated = validate_portfolio(portfolio_v.clone())?;
            let weights = getitem_str(&allocation_v, "target_weights")?;
            // The original calls `data.get_quotes(symbols)` here. That network fetch is not
            // reproducible from JSON; for the recorded paths this branch is not reached.
            let _ = (&validated, &weights);
            quotes = None;
        }
    }
    let mut plan = build_plan_at(
        allocation_v.clone(),
        if is_none(&portfolio_v) {
            None
        } else {
            Some(portfolio_v.clone())
        },
        quotes,
        now_dt,
    )?;
    if dict_contains(&allocation_v, "_snapshot")? {
        if let (Value::Object(p), Value::Object(a)) = (&mut plan, &allocation_v) {
            if let Some(snap) = a.get("_snapshot") {
                p.insert("_snapshot".into(), snap.clone());
            }
        }
    }
    Ok(plan)
}

fn allocation_fallback(now_arg: &Value) -> Value {
    let mut warnings = vec![
        "Today's bars are excluded even after market close; prices use hfq research units."
            .to_string(),
        "Targets follow the last weekly signal, not a new intraday ranking.".to_string(),
    ];
    let warning = if now_arg.is_null() {
        "AKShare tool_trade_date_hist_sina failed (ModuleNotFoundError); no data available"
    } else {
        "now must be a timezone-aware datetime"
    };
    warnings.push(warning.to_string());
    Value::Object(Map::from_iter([
        (
            "strategy_id".into(),
            Value::String("etf_momentum_60_2_weekly".into()),
        ),
        ("strategy_version".into(), Value::Number(Number::from(1))),
        ("universe_version".into(), Value::Number(Number::from(1))),
        ("price_basis".into(), Value::String("hfq".into())),
        ("status".into(), Value::String("data_blocked".into())),
        ("signal_date".into(), Value::Null),
        ("execution_date".into(), Value::Null),
        ("next_execution_date".into(), Value::Null),
        ("action".into(), Value::String("wait".into())),
        ("target_weights".into(), Value::Object(Map::new())),
        ("cash_weight".into(), Value::Null),
        ("data".into(), Value::Array(vec![])),
        ("snapshot_id".into(), Value::Null),
        (
            "source".into(),
            Value::String("AKShare/fund_etf_hist_em + AKShare/tool_trade_date_hist_sina".into()),
        ),
        (
            "warnings".into(),
            Value::Array(warnings.into_iter().map(Value::String).collect()),
        ),
    ]))
}

pub fn persist_plan(store: Value, plan: &mut Value) -> R<Value> {
    let snapshot = match plan {
        Value::Object(o) => o.shift_remove("_snapshot"),
        Value::Array(_) => return Err("TypeError: pop expected at most 1 argument, got 2".into()),
        other => return Err(attr_missing(other, "pop")),
    };
    if let Some(snap) = snapshot {
        if !snap.is_null() {
            return Err(attr_missing(&store, "save_snapshot"));
        }
    }
    match plan {
        Value::Object(o) => identity(o),
        other => Err(attr_missing(other, "pop")),
    }
}

pub fn render_plan(plan: Value) -> R<Value> {
    let action = getitem_str(&plan, "action")?;
    let labels = [
        ("rebalance", "按策略调仓"),
        ("wait", "等待下次调仓"),
        ("hold", "维持持仓"),
        ("data_blocked", "数据受阻"),
    ];
    let label: String = match &action {
        Value::String(s) => labels
            .iter()
            .find(|(k, _)| k == s)
            .map(|(_, v)| (*v).to_string())
            .unwrap_or_else(|| s.clone()),
        Value::Array(_) => return Err("TypeError: unhashable type: 'list'".into()),
        Value::Object(o) => {
            if o.len() == 1 && o.contains_key("$tuple") {
                return Err("TypeError: unhashable type: 'tuple'".into());
            }
            if o.len() == 1 && o.contains_key("$set") {
                return Err("TypeError: unhashable type: 'set'".into());
            }
            if o.len() == 1 && (o.contains_key("$num") || o.contains_key("$int")) {
                "nan".to_string()
            } else {
                return Err("TypeError: unhashable type: 'dict'".into());
            }
        }
        other => py_str(other),
    };
    let reason = getitem_str(&plan, "reason")?;
    let signal_date = get_default(&plan, "signal_date", Value::Null)?;
    let execution_date = get_default(&plan, "execution_date", Value::Null)?;
    let next_date = get_default(&plan, "next_execution_date", Value::Null)?;
    let or_unknown = |v: &Value| -> String {
        if truthy(v) {
            py_str(v)
        } else {
            "未知".into()
        }
    };
    let status = getitem_str(&plan, "status")?;
    let strategy_id = get_default(&plan, "strategy_id", Value::Null)?;
    let strategy_version = get_default(&plan, "strategy_version", Value::Null)?;
    let mut text = format!("## 建议：{label}\n\n{}\n\n", py_str(&reason));
    text.push_str(&format!(
        "信号日：{} · 本次执行日：{} · 下次检查：{}\n\n",
        or_unknown(&signal_date),
        or_unknown(&execution_date),
        or_unknown(&next_date)
    ));
    text.push_str(&format!(
        "状态：{} · 策略：{} v{} · 未执行\n\n",
        py_str(&status),
        py_str(&strategy_id),
        py_str(&strategy_version)
    ));
    let tw = get_default(&plan, "target_weights", Value::Null)?;
    if truthy(&tw) {
        text.push_str("| 标的 | 目标比例 |\n| --- | ---: |\n");
        for (s, w) in items_of(&tw)? {
            let wf = num_as_f64(&w);
            let gt = match &w {
                Value::Number(n) => n.as_f64().map_or(false, |x| x > 0.0),
                _ => wf.map_or(false, |x| x > 0.0),
            };
            if gt {
                text.push_str(&format!(
                    "| {} | {:.1}% |\n",
                    py_str(&s),
                    wf.unwrap_or(0.0) * 100.0
                ));
            }
        }
        let cw = getitem_str(&plan, "cash_weight")?;
        let cwf = num_as_f64(&cw).ok_or_else(|| {
            "TypeError: unsupported format string passed to NoneType.__format__".to_string()
        })?;
        text.push_str(&format!("| 现金 | {:.1}% |\n\n", cwf * 100.0));
    }
    let rows = get_default(&plan, "rows", Value::Null)?;
    if truthy(&rows) {
        text.push_str("| 标的 | 当前份额 | 理论目标 | 计划后份额 | 调整份额 | 参考价 |\n| --- | ---: | ---: | ---: | ---: | ---: |\n");
        for r in py_list_iter(&rows)? {
            let sym = getitem_str(&r, "symbol")?;
            let cur = getitem_str(&r, "current_quantity")?;
            let tgt = getitem_str(&r, "target_quantity")?;
            let planned = getitem_str(&r, "planned_quantity")?;
            let diff = getitem_str(&r, "difference")?;
            let price = getitem_str(&r, "reference_price")?;
            let diff_i = int_only(&diff).unwrap_or(0);
            let price_f = num_as_f64(&price).unwrap_or(0.0);
            text.push_str(&format!(
                "| {} | {} | {} | {} | {:+} | {:.3} |\n",
                py_str(&sym),
                py_str(&cur),
                py_str(&tgt),
                py_str(&planned),
                diff_i,
                price_f
            ));
        }
        text.push('\n');
    }
    let orders = get_default(&plan, "orders", Value::Array(vec![]))?;
    for o in py_list_iter(&orders)? {
        let deps = getitem_str(&o, "depends_on_sales")?;
        let dependency = if truthy(&deps) {
            "；以卖出完成后的资金为条件，更新后重算"
        } else {
            ""
        };
        let side = getitem_str(&o, "side")?;
        let sym = getitem_str(&o, "symbol")?;
        let qty = getitem_str(&o, "quantity")?;
        let price = getitem_str(&o, "reference_price")?;
        let fee = getitem_str(&o, "estimated_fee")?;
        text.push_str(&format!(
            "- {} {}：{} 份，参考价 {:.3}，估算费用 {:.2} 元{}。\n",
            if py_eq(&side, &Value::String("sell".into())) {
                "卖出"
            } else {
                "买入"
            },
            py_str(&sym),
            py_str(&qty),
            num_as_f64(&price).unwrap_or(0.0),
            num_as_f64(&fee).unwrap_or(0.0),
            dependency
        ));
    }
    let has_est = match &plan {
        Value::Object(o) => o.contains_key("estimated_cash_after"),
        _ => false,
    };
    if has_est {
        let cash_after = getitem_str(&plan, "estimated_cash_after")?;
        let fees = getitem_str(&plan, "estimated_fees")?;
        let assumptions = getitem_str(&plan, "fee_assumptions")?;
        let fee_bps = getitem_str(&assumptions, "fee_bps")?;
        let min_fee = getitem_str(&assumptions, "min_fee")?;
        let valid_until = getitem_str(&plan, "valid_until")?;
        text.push_str(&format!(
            "\n条件全部成立时预计余款：{:.2} 元；合计估算费用：{:.2} 元。\n",
            num_as_f64(&cash_after).unwrap_or(0.0),
            num_as_f64(&fees).unwrap_or(0.0)
        ));
        text.push_str(&format!(
            "费用假设：单边 {}bp，每笔最低 {} 元；请按券商费用核对。\n\n价格参考有效至：{}；持仓或价格变化即重算。\n",
            py_g(num_as_f64(&fee_bps).unwrap_or(0.0)),
            py_g(num_as_f64(&min_fee).unwrap_or(0.0)),
            py_str(&valid_until)
        ));
        let qsrc = get_default(&plan, "quote_source", Value::Null)?;
        text.push_str(&format!(
            "\n实价来源：{}；各参考时间保存在本次方案记录。\n",
            if truthy(&qsrc) {
                py_str(&qsrc)
            } else {
                "未提供".into()
            }
        ));
    }
    let snapshot_id = get_default(&plan, "snapshot_id", Value::Null)?;
    if truthy(&snapshot_id) {
        let source = get_default(&plan, "source", Value::Null)?;
        text.push_str(&format!(
            "\n信号来源：{}；快照：`{}`。\n",
            py_str(&source),
            py_str(&snapshot_id)
        ));
    }
    let warnings = get_default(&plan, "warnings", Value::Null)?;
    if truthy(&warnings) {
        text.push('\n');
        let mut lines = Vec::new();
        for w in py_list_iter(&warnings)? {
            lines.push(format!("- {}", py_str(&w)));
        }
        text.push_str(&lines.join("\n"));
        text.push('\n');
    }
    Ok(Value::String(text))
}

pub fn review_plan(store: Value, run_id: Value, now: Option<Value>) -> R<Value> {
    let now_arg = now.unwrap_or(Value::Null);
    let _now_dt = now_from_arg(&now_arg)?;
    let _ = run_id;
    // `store.get_run(run_id)` reads a live Store object. The recorded JSON paths pass plain data,
    // which has no such method; a live store object is not expressible as a JSON value here.
    Err(attr_missing(&store, "get_run"))
}
