//! Python `decimal` arithmetic for the paper unit (default context: 28 significant digits;
//! `step_session` raises the context to 40 digits around execution and marking).
//!
//! The original creates values with `Decimal(str(value))` and then uses:
//!
//! * exact construction from decimal text (trailing zeros and the exponent are kept, which
//!   is observable in `str()` stored in the persisted account strings);
//! * `+`/`-`, `*` and `/` rounded to the context precision (`ROUND_HALF_EVEN`), with Python's
//!   exponent rules: addition aligns to the smaller exponent; multiplication adds exponents;
//!   division keeps the preferred exponent `exp(a) - exp(b)` for exact quotients and uses
//!   `first_digit_exp - (precision - 1)` for rounded quotients;
//! * `quantize(Decimal("0.000000000001"), rounding=ROUND_DOWN)` for target/buy quantities;
//! * comparisons, `max`/`min`, `float(Decimal)` (correctly rounded to `f64`) and `str(Decimal)`
//!   (fixed notation when `exp <= 0` and adjusted exponent `>= -6`, else scientific).
//!
//! This is an in-crate implementation because `rust_decimal` is not in the offline crate
//! cache and the planning crate's decimal is private and fixed at 28 digits with normalized
//! trailing zeros (which would lose the exponent information the paper account strings need).

use std::cmp::Ordering;

use qagent_core::format_python_float;

/// Python decimal default context precision.
pub const PREC: usize = 28;
/// `localcontext()` precision used by `step_session` around `_execute`/`_mark`.
pub const STEP_PREC: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecError {
    InvalidOperation,
    DivisionByZero,
}

#[derive(Clone, Debug)]
pub struct Dec {
    neg: bool,
    /// Big-endian decimal digits, no leading zeros, trailing zeros kept; empty = zero.
    digits: Vec<u8>,
    /// `value = (-1)^neg * digits * 10^exp`.
    exp: i64,
}

impl Dec {
    pub fn zero() -> Dec {
        Dec {
            neg: false,
            digits: Vec::new(),
            exp: 0,
        }
    }

    pub fn one() -> Dec {
        Dec {
            neg: false,
            digits: vec![1],
            exp: 0,
        }
    }

    fn zero_with(neg: bool, exp: i64) -> Dec {
        Dec {
            neg,
            digits: Vec::new(),
            exp,
        }
    }

    pub fn from_i128(value: i128) -> Dec {
        if value == 0 {
            return Dec::zero();
        }
        let neg = value < 0;
        let mut mag = value.unsigned_abs();
        let mut digits = Vec::new();
        while mag > 0 {
            digits.push((mag % 10) as u8);
            mag /= 10;
        }
        digits.reverse();
        Dec {
            neg,
            digits,
            exp: 0,
        }
    }

    /// `Decimal(str(value))` for a Python float (`str(float) == repr(float)`).
    pub fn from_f64(value: f64) -> Option<Dec> {
        if value.is_nan() || value.is_infinite() {
            return None;
        }
        Dec::parse(&format_python_float(value)).ok().flatten()
    }

    /// `Decimal(text)`; `Ok(None)` for non-finite literals (`NaN`, `Infinity`, ...).
    pub fn parse(text: &str) -> Result<Option<Dec>, DecError> {
        let trimmed = text.trim();
        let (neg, rest) = match trimmed.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
        };
        let lower = rest.to_ascii_lowercase();
        if lower == "nan" || lower == "snan" || lower == "inf" || lower == "infinity" {
            return Ok(None);
        }
        let (mant, exp_part) = match rest.split_once(['e', 'E']) {
            Some((mant, exp_text)) => {
                if exp_text.is_empty() {
                    return Err(DecError::InvalidOperation);
                }
                // Python `Decimal` accepts underscores in the exponent ("1e_2", "1e-2_0") and
                // exponents beyond 32-bit range ("1e999999999999", "1e-999999999999").
                let cleaned: String = exp_text.chars().filter(|ch| *ch != '_').collect();
                let parsed: i64 = cleaned.parse().map_err(|_| DecError::InvalidOperation)?;
                (mant, parsed)
            }
            None => (rest, 0),
        };
        let (int_part, frac_part) = match mant.split_once('.') {
            Some((int_part, frac_part)) => (int_part, frac_part),
            None => (mant, ""),
        };
        if int_part.is_empty() && frac_part.is_empty() {
            return Err(DecError::InvalidOperation);
        }
        if int_part.contains('.') || frac_part.contains('.') {
            return Err(DecError::InvalidOperation);
        }
        let mut all: Vec<u8> = Vec::new();
        let mut count = 0i64;
        for part in [int_part, frac_part] {
            for ch in part.chars() {
                if ch == '_' {
                    continue;
                }
                match ch.to_digit(10) {
                    Some(digit) => {
                        all.push(digit as u8);
                        count += 1;
                    }
                    None => return Err(DecError::InvalidOperation),
                }
            }
        }
        if count == 0 {
            return Err(DecError::InvalidOperation);
        }
        let total_exp = exp_part - frac_part.chars().filter(|c| *c != '_').count() as i64;
        let first = all.iter().position(|d| *d != 0);
        match first {
            None => Ok(Some(Dec::zero_with(neg, total_exp))),
            Some(index) => Ok(Some(Dec {
                neg,
                digits: all[index..].to_vec(),
                exp: total_exp,
            })),
        }
    }

    pub fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    /// Positive overflow (`decimal.Overflow` in Python's default context) is a sticky
    /// `±Infinity` marker: non-fallible `add`/`sub`/`mul` keep their signatures for existing
    /// callers (`qagent-episode`), and paper maps `is_overflow()` to
    /// `Overflow: [<class 'decimal.Overflow'>]` at its boundaries. It propagates through
    /// further arithmetic; `to_f64()` yields `±inf` and `to_py_string()` `Infinity`/`-Infinity`
    /// (Python traps before stringifying).
    pub fn is_overflow(&self) -> bool {
        self.digits.len() == 1 && self.digits[0] == 0
    }

    pub fn overflow(neg: bool) -> Dec {
        Dec {
            neg,
            digits: vec![0],
            exp: 0,
        }
    }

    /// Numerically negative (`-0.0` is not negative for comparisons).
    pub fn is_negative(&self) -> bool {
        self.neg && !self.digits.is_empty()
    }

    /// Raw sign bit (also true for `-0.0`), used when copying a zero's sign.
    pub fn sign_neg(&self) -> bool {
        self.neg
    }

    pub fn negated(&self) -> Dec {
        Dec {
            neg: !self.neg,
            digits: self.digits.clone(),
            exp: self.exp,
        }
    }

    /// `str(self)` — Python's `to-scientific-string`.
    pub fn to_py_string(&self) -> String {
        if self.is_overflow() {
            return if self.neg {
                "-Infinity".to_string()
            } else {
                "Infinity".to_string()
            };
        }
        let mut out = String::new();
        if self.neg {
            out.push('-');
        }
        let exp = self.exp;
        let digit_text: String = if self.digits.is_empty() {
            "0".to_string()
        } else {
            self.digits.iter().map(|d| (d + b'0') as char).collect()
        };
        let len = digit_text.len() as i64;
        let adjusted = exp + len - 1;
        if exp <= 0 && adjusted >= -6 {
            if exp == 0 {
                out.push_str(&digit_text);
            } else if adjusted >= 0 {
                let point = (adjusted + 1) as usize;
                out.push_str(&digit_text[..point]);
                out.push('.');
                out.push_str(&digit_text[point..]);
            } else {
                out.push_str("0.");
                for _ in 0..(-adjusted - 1) {
                    out.push('0');
                }
                out.push_str(&digit_text);
            }
        } else {
            out.push_str(&digit_text[..1]);
            if digit_text.len() > 1 {
                out.push('.');
                out.push_str(&digit_text[1..]);
            }
            out.push('E');
            if adjusted >= 0 {
                out.push('+');
            } else {
                out.push('-');
            }
            out.push_str(&adjusted.abs().to_string());
        }
        out
    }

    /// `float(self)`: correctly rounded nearest `f64` (`-0.0` preserved).
    pub fn to_f64(&self) -> f64 {
        if self.is_overflow() {
            return if self.neg {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
        }
        if self.digits.is_empty() {
            return if self.neg { -0.0 } else { 0.0 };
        }
        let mut text = String::new();
        if self.neg {
            text.push('-');
        }
        for digit in &self.digits {
            text.push((digit + b'0') as char);
        }
        text.push('e');
        text.push_str(&self.exp.to_string());
        match text.parse::<f64>() {
            Ok(value) => value,
            Err(_) => {
                if self.neg {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            }
        }
    }

    pub fn cmp_value(&self, other: &Dec) -> Ordering {
        if self.is_overflow() || other.is_overflow() {
            let rank = |value: &Dec| -> i8 {
                if value.is_overflow() {
                    if value.neg {
                        -2
                    } else {
                        2
                    }
                } else if value.is_zero() {
                    0
                } else if value.neg {
                    -1
                } else {
                    1
                }
            };
            return rank(self).cmp(&rank(other));
        }
        let sa = if self.is_zero() {
            0
        } else if self.neg {
            -1
        } else {
            1
        };
        let sb = if other.is_zero() {
            0
        } else if other.neg {
            -1
        } else {
            1
        };
        if sa != sb {
            return sa.cmp(&sb);
        }
        if sa == 0 {
            return Ordering::Equal;
        }
        let mag = cmp_magnitude(self, other);
        if sa > 0 {
            mag
        } else {
            mag.reverse()
        }
    }

    pub fn lt(&self, other: &Dec) -> bool {
        self.cmp_value(other) == Ordering::Less
    }

    pub fn le(&self, other: &Dec) -> bool {
        self.cmp_value(other) != Ordering::Greater
    }

    pub fn gt(&self, other: &Dec) -> bool {
        self.cmp_value(other) == Ordering::Greater
    }

    pub fn ge(&self, other: &Dec) -> bool {
        self.cmp_value(other) != Ordering::Less
    }

    pub fn eq_value(&self, other: &Dec) -> bool {
        self.cmp_value(other) == Ordering::Equal
    }

    pub fn min_value<'a>(a: &'a Dec, b: &'a Dec) -> &'a Dec {
        if b.lt(a) {
            b
        } else {
            a
        }
    }

    pub fn max_value<'a>(a: &'a Dec, b: &'a Dec) -> &'a Dec {
        if b.gt(a) {
            b
        } else {
            a
        }
    }

    pub fn add(&self, other: &Dec, prec: usize) -> Dec {
        apply_context(self.add_raw(other, prec), prec)
    }

    fn add_raw(&self, other: &Dec, prec: usize) -> Dec {
        if self.is_overflow() || other.is_overflow() {
            return Dec::overflow(if self.is_overflow() {
                self.neg
            } else {
                other.neg
            });
        }
        let exp = self.exp.min(other.exp);
        if !self.is_zero() && !other.is_zero() {
            let top = (self.exp + self.digits.len() as i64 - 1)
                .max(other.exp + other.digits.len() as i64 - 1);
            // Python's decimal context never materializes more than `prec` significant
            // digits; aligning operands with an enormous exponent gap would allocate an
            // unbounded coefficient here. Use a fixed window around the leading digit for
            // that extreme domain (documented; the paper domain never reaches it).
            if top - exp > 4096 {
                return self.add_window(other, prec);
            }
        }
        let a = aligned(self, exp);
        let b = aligned(other, exp);
        if a.is_empty() && b.is_empty() {
            return Dec::zero_with(self.neg && other.neg, exp);
        }
        let (mag, neg) = if self.neg == other.neg {
            let sum = add_digits(&a, &b);
            let neg = self.neg;
            if sum.iter().all(|d| *d == 0) {
                // Same-sign zeros only; handled above. Opposite-sign cancellation:
                return Dec::zero_with(self.neg && other.neg, exp);
            }
            (trim_start(sum), neg)
        } else {
            match cmp_digits(&a, &b) {
                Ordering::Greater => (trim_start(sub_digits(&a, &b)), self.neg),
                Ordering::Less => (trim_start(sub_digits(&b, &a)), other.neg),
                Ordering::Equal => return Dec::zero_with(self.neg && other.neg, exp),
            }
        };
        round_coeff(neg, mag, exp, prec)
    }

    /// Extreme-exponent fallback for `add`: compare/add the top `prec + 2` digits and account
    /// for the discarded lower digits (tails) through an exact borrow/sticky decision.
    fn add_window(&self, other: &Dec, prec: usize) -> Dec {
        let width = prec + 2;
        let top = (self.exp + self.digits.len() as i64 - 1)
            .max(other.exp + other.digits.len() as i64 - 1);
        let (a, sticky_a) = top_window(self, top, width);
        let (b, sticky_b) = top_window(other, top, width);
        let base_exp = top - (width as i64 - 1);
        let tail_a = tail_dec(self, base_exp);
        let tail_b = tail_dec(other, base_exp);
        let tail_cmp = compare_tails(&tail_a, &tail_b);
        let (mut mag, neg, sticky) = if self.neg == other.neg {
            (add_digits(&a, &b), self.neg, sticky_a || sticky_b)
        } else {
            match cmp_digits(&a, &b) {
                Ordering::Greater => {
                    let mut m = sub_digits(&a, &b);
                    let mut sticky = sticky_a || sticky_b;
                    if tail_cmp == Ordering::Less {
                        decrement(&mut m);
                        sticky = true;
                    } else if tail_cmp == Ordering::Greater {
                        sticky = true;
                    }
                    (m, self.neg, sticky)
                }
                Ordering::Less => {
                    let mut m = sub_digits(&b, &a);
                    let mut sticky = sticky_a || sticky_b;
                    if tail_cmp == Ordering::Greater {
                        decrement(&mut m);
                        sticky = true;
                    } else if tail_cmp == Ordering::Less {
                        sticky = true;
                    }
                    (m, other.neg, sticky)
                }
                Ordering::Equal => {
                    // Equal top windows with opposite signs: the exact result is the tail
                    // difference (magnitude < 10^base_exp). Tails are short digit slices, so
                    // the exact difference is computed directly.
                    match (tail_a, tail_b) {
                        (None, None) => {
                            return Dec::zero_with(false, base_exp.min(self.exp.min(other.exp)));
                        }
                        (Some(ta), None) => {
                            return Dec {
                                neg: self.neg,
                                digits: ta.digits,
                                exp: ta.exp,
                            };
                        }
                        (None, Some(tb)) => {
                            return Dec {
                                neg: other.neg,
                                digits: tb.digits,
                                exp: tb.exp,
                            };
                        }
                        (Some(ta), Some(tb)) => {
                            return match cmp_magnitude(&ta, &tb) {
                                Ordering::Greater => {
                                    let mut result = ta.add(&tb.negated(), prec);
                                    result.neg = self.neg;
                                    result
                                }
                                Ordering::Less => {
                                    let mut result = tb.add(&ta.negated(), prec);
                                    result.neg = other.neg;
                                    result
                                }
                                Ordering::Equal => {
                                    Dec::zero_with(false, base_exp.min(self.exp.min(other.exp)))
                                }
                            };
                        }
                    }
                }
            }
        };
        let first = match mag.iter().position(|d| *d != 0) {
            Some(index) => index,
            None => return Dec::zero_with(false, base_exp),
        };
        mag.drain(..first);
        // `mag` holds the window digits with the lowest digit at `base_exp`; leading-zero
        // removal does not change that lowest position (the earlier `base_exp + first` was a
        // systematic factor-of-ten bug).
        round_coeff_sticky(neg, mag, base_exp, prec, sticky)
    }

    pub fn sub(&self, other: &Dec, prec: usize) -> Dec {
        self.add(&other.negated(), prec)
    }

    pub fn mul(&self, other: &Dec, prec: usize) -> Dec {
        apply_context(self.mul_raw(other, prec), prec)
    }

    fn mul_raw(&self, other: &Dec, prec: usize) -> Dec {
        let neg = self.neg ^ other.neg;
        if self.is_overflow() || other.is_overflow() {
            return Dec::overflow(neg);
        }
        let exp = self.exp.saturating_add(other.exp);
        if self.is_zero() || other.is_zero() {
            return Dec::zero_with(neg, exp);
        }
        let mut acc = vec![0u32; self.digits.len() + other.digits.len()];
        for (i, x) in self.digits.iter().rev().enumerate() {
            for (j, y) in other.digits.iter().rev().enumerate() {
                acc[i + j] += *x as u32 * *y as u32;
            }
        }
        let last = acc.len() - 1;
        for i in 0..last {
            let carry = acc[i] / 10;
            acc[i] %= 10;
            acc[i + 1] += carry;
        }
        let mut carry = acc[last] / 10;
        acc[last] %= 10;
        let mut le: Vec<u8> = acc.iter().map(|v| *v as u8).collect();
        while carry > 0 {
            le.push((carry % 10) as u8);
            carry /= 10;
        }
        while le.last() == Some(&0) {
            le.pop();
        }
        let digits: Vec<u8> = le.into_iter().rev().collect();
        round_coeff(neg, digits, exp, prec)
    }

    /// Decimal division: preferred exponent for exact quotients, rounded to `prec` significant
    /// digits (half-even) otherwise.
    pub fn div(&self, other: &Dec, prec: usize) -> Result<Dec, DecError> {
        self.div_raw(other, prec)
            .map(|value| apply_context(value, prec))
    }

    fn div_raw(&self, other: &Dec, prec: usize) -> Result<Dec, DecError> {
        let neg = self.neg ^ other.neg;
        if self.is_overflow() || other.is_overflow() {
            return Ok(Dec::overflow(neg));
        }
        if other.is_zero() {
            return Err(DecError::DivisionByZero);
        }
        let preferred = self.exp - other.exp;
        if self.is_zero() {
            return Ok(Dec::zero_with(neg, preferred));
        }
        let a = &self.digits;
        let b = &other.digits;
        let k = a.len() as i64 - b.len() as i64;
        // e_a = floor(log10(A / B)).
        let ge = if k >= 0 {
            cmp_digits(a, &extend_zeros(b, k as usize)) != Ordering::Less
        } else {
            cmp_digits(&extend_zeros(a, (-k) as usize), b) != Ordering::Less
        };
        let e_a = if ge { k } else { k - 1 };
        let e0 = e_a + preferred;
        let (num, den) = if e_a >= 0 {
            (a.clone(), extend_zeros(b, e_a as usize))
        } else {
            (extend_zeros(a, (-e_a) as usize), b.clone())
        };
        // First digit: num / den in 1..=9.
        let (mut q, mut rem) = divmod_digit(&num, &den);
        let mut digits = vec![q];
        let mut exact = rem.is_empty();
        while !exact && digits.len() < prec + 1 {
            rem = mul10(&rem);
            let (d, r) = divmod_digit(&rem, &den);
            q = d;
            rem = r;
            digits.push(q);
            if rem.is_empty() {
                exact = true;
            }
        }
        if exact && digits.len() <= prec {
            let e_min = e0 - (digits.len() as i64 - 1);
            let result_exp = e_min.min(preferred);
            let mut coeff = digits;
            coeff.resize(coeff.len() + (e_min - result_exp) as usize, 0);
            if coeff.len() <= prec {
                return Ok(Dec {
                    neg,
                    digits: coeff,
                    exp: result_exp,
                });
            }
            return Ok(round_coeff(neg, coeff, result_exp, prec));
        }
        // digits has prec + 1 entries; digits[prec] is the round digit.
        let sticky = !exact;
        let exp = e0 - (prec as i64 - 1);
        let round = digits[prec];
        let mut kept: Vec<u8> = digits[..prec].to_vec();
        let last = kept[prec - 1];
        let round_up = round > 5 || (round == 5 && (sticky || last % 2 == 1));
        if round_up {
            increment(&mut kept);
        }
        let mut exp = exp;
        while kept.len() > prec {
            kept.pop();
            exp = exp.saturating_add(1);
        }
        Ok(Dec {
            neg,
            digits: kept,
            exp,
        })
    }

    /// `quantize(Dec(10^target_exp), rounding=ROUND_DOWN)`.
    /// `target_exp` accepts both `i32` (e.g. `qagent-episode::unit_exp()`) and `i64` via
    /// `Into<i64>` so the existing direct-port callers keep compiling.
    pub fn quantize_down<E: Into<i64>>(&self, target_exp: E, prec: usize) -> Result<Dec, DecError> {
        let target_exp = target_exp.into();
        if self.is_overflow() {
            return Err(DecError::InvalidOperation);
        }
        if self.is_zero() {
            return Ok(Dec::zero_with(self.neg, target_exp));
        }
        let shift = self.exp - target_exp;
        let mut digits: Vec<u8>;
        if shift >= 0 {
            if self.digits.len() + shift as usize > prec {
                return Err(DecError::InvalidOperation);
            }
            digits = self.digits.clone();
            digits.resize(digits.len() + shift as usize, 0);
        } else {
            let drop = (-shift) as usize;
            if drop >= self.digits.len() {
                digits = Vec::new();
            } else {
                digits = self.digits[..self.digits.len() - drop].to_vec();
            }
        }
        let first = digits.iter().position(|d| *d != 0);
        let digits = match first {
            Some(index) => digits[index..].to_vec(),
            None => Vec::new(),
        };
        if digits.len() > prec {
            return Err(DecError::InvalidOperation);
        }
        Ok(Dec {
            neg: self.neg,
            digits,
            exp: target_exp,
        })
    }
}

fn aligned(value: &Dec, exp: i64) -> Vec<u8> {
    if value.is_zero() {
        return Vec::new();
    }
    let shift = (value.exp - exp) as usize;
    extend_zeros(&value.digits, shift)
}

/// Python decimal default context exponent bounds (`Emax = 999999`, `Emin = -999999`).
const EMIN: i64 = -999_999;
const EMAX: i64 = 999_999;

/// Apply the context's exponent bounds after an add/multiply/divide:
/// * zero results have their exponent clamped to `[Etiny, Emax]` (`a - a` with a subnormal
///   operand becomes `0E-1000038` at prec 40; `0 / tiny` becomes `0E+999999`);
/// * nonzero results whose adjusted exponent is below `Emin` are subnormal: digits below
///   `Etiny = Emin - prec + 1` are rounded away (half-even), and a value below that range
///   underflows to `0E{Etiny}` (default traps: Underflow/Subnormal off, Clamped off).
///
/// Positive overflow (`adjusted > Emax`) would trap `decimal.Overflow` in Python; it is not
/// modelled here (documented extreme domain).
fn apply_context(mut value: Dec, prec: usize) -> Dec {
    let etiny = EMIN - prec as i64 + 1;
    if value.is_overflow() {
        return value;
    }
    if value.is_zero() {
        if value.exp < etiny {
            value.exp = etiny;
        } else if value.exp > EMAX {
            value.exp = EMAX;
        }
        return value;
    }
    let adjusted = value.exp + value.digits.len() as i64 - 1;
    if adjusted < EMIN && value.exp < etiny {
        let drop = (etiny - value.exp) as usize;
        if drop >= value.digits.len() {
            return Dec::zero_with(value.neg, etiny);
        }
        let keep = value.digits.len() - drop;
        let round = value.digits[keep];
        let sticky = value.digits[keep + 1..].iter().any(|d| *d != 0);
        let last = value.digits[keep - 1];
        let round_up = round > 5 || (round == 5 && (sticky || last % 2 == 1));
        let mut kept: Vec<u8> = value.digits[..keep].to_vec();
        if round_up {
            increment(&mut kept);
            if kept.len() > prec {
                kept.pop();
            }
        }
        value.digits = kept;
        value.exp = etiny;
        if value.digits.iter().all(|d| *d == 0) {
            return Dec::zero_with(value.neg, etiny);
        }
    }
    // Default context traps Overflow when a nonzero result's adjusted exponent exceeds Emax.
    if !value.is_zero() {
        let adjusted = value.exp + value.digits.len() as i64 - 1;
        if adjusted > EMAX {
            return Dec::overflow(value.neg);
        }
    }
    value
}

/// Top `width` digits of `value` starting at digit position `top` (most significant first),
/// plus whether any nonzero digit lies below that window.
fn top_window(value: &Dec, top: i64, width: usize) -> (Vec<u8>, bool) {
    let adjusted = value.exp + value.digits.len() as i64 - 1;
    let mut out = Vec::with_capacity(width);
    let mut sticky = false;
    for offset in 0..width {
        let position = top - offset as i64;
        let index = adjusted - position;
        if index >= 0 && (index as usize) < value.digits.len() {
            let digit = value.digits[index as usize];
            out.push(digit);
        } else {
            out.push(0);
        }
    }
    for (index, digit) in value.digits.iter().enumerate() {
        if *digit != 0 && (adjusted - index as i64) < (top - (width as i64 - 1)) {
            sticky = true;
        }
    }
    (out, sticky)
}

/// Digits of `value` strictly below digit position `base_exp`, as a positive-magnitude `Dec`
/// (its lowest digit stays at `value.exp`); `None` when that tail is zero.
fn tail_dec(value: &Dec, base_exp: i64) -> Option<Dec> {
    if value.is_zero() {
        return None;
    }
    let adjusted = value.exp + value.digits.len() as i64 - 1;
    let start = (adjusted - base_exp + 1).max(0) as usize;
    if start >= value.digits.len() {
        return None;
    }
    let mut digits = value.digits[start..].to_vec();
    let first = digits.iter().position(|d| *d != 0)?;
    digits.drain(..first);
    Some(Dec {
        neg: false,
        digits,
        exp: value.exp,
    })
}

fn compare_tails(a: &Option<Dec>, b: &Option<Dec>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (Some(left), Some(right)) => cmp_magnitude(left, right),
    }
}

fn decrement(digits: &mut [u8]) {
    let mut i = digits.len();
    while i > 0 {
        i -= 1;
        if digits[i] == 0 {
            digits[i] = 9;
        } else {
            digits[i] -= 1;
            break;
        }
    }
}

fn extend_zeros(digits: &[u8], count: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(digits.len() + count);
    out.extend_from_slice(digits);
    out.resize(digits.len() + count, 0);
    out
}

fn trim_start(mut digits: Vec<u8>) -> Vec<u8> {
    let first = digits.iter().position(|d| *d != 0);
    match first {
        Some(index) => {
            digits.drain(..index);
            digits
        }
        None => Vec::new(),
    }
}

fn cmp_digits(a: &[u8], b: &[u8]) -> Ordering {
    if a.len() != b.len() {
        return a.len().cmp(&b.len());
    }
    a.cmp(b)
}

fn add_digits(a: &[u8], b: &[u8]) -> Vec<u8> {
    let n = a.len().max(b.len());
    let mut out = vec![0u8; n + 1];
    let mut carry = 0u8;
    for i in 0..n {
        let x = if i < a.len() { a[a.len() - 1 - i] } else { 0 };
        let y = if i < b.len() { b[b.len() - 1 - i] } else { 0 };
        let sum = x + y + carry;
        out[n - i] = sum % 10;
        carry = sum / 10;
    }
    out[0] = carry;
    out
}

fn sub_digits(a: &[u8], b: &[u8]) -> Vec<u8> {
    // Requires a >= b (same-length digits; extend b with leading zeros).
    let n = a.len();
    let mut out = vec![0u8; n];
    let mut borrow = 0i8;
    for i in 0..n {
        let x = a[n - 1 - i] as i8;
        let y = if i < b.len() {
            b[b.len() - 1 - i] as i8
        } else {
            0
        };
        let mut diff = x - y - borrow;
        if diff < 0 {
            diff += 10;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out[n - 1 - i] = diff as u8;
    }
    out
}

fn increment(digits: &mut Vec<u8>) {
    let mut i = digits.len();
    loop {
        if i == 0 {
            digits.insert(0, 1);
            break;
        }
        i -= 1;
        if digits[i] == 9 {
            digits[i] = 0;
        } else {
            digits[i] += 1;
            break;
        }
    }
}

/// Round an exact coefficient (with trailing zeros kept) to `prec` significant digits using
/// `ROUND_HALF_EVEN`; trailing zeros produced by a carry are removed until the coefficient
/// fits the precision (the exponent grows accordingly).
fn round_coeff(neg: bool, digits: Vec<u8>, exp: i64, prec: usize) -> Dec {
    round_coeff_sticky(neg, digits, exp, prec, false)
}

/// `round_coeff` with an additional sticky flag for digits below the retained coefficient
/// (used by the extreme-exponent window fallback).
fn round_coeff_sticky(
    neg: bool,
    digits: Vec<u8>,
    exp: i64,
    prec: usize,
    extra_sticky: bool,
) -> Dec {
    if digits.len() <= prec {
        return Dec { neg, digits, exp };
    }
    let drop = digits.len() - prec;
    let round = digits[prec];
    let sticky = extra_sticky || digits[prec + 1..].iter().any(|d| *d != 0);
    let last = digits[prec - 1];
    let round_up = round > 5 || (round == 5 && (sticky || last % 2 == 1));
    let mut kept: Vec<u8> = digits[..prec].to_vec();
    let mut new_exp = exp.saturating_add(drop as i64);
    if round_up {
        increment(&mut kept);
        while kept.len() > prec {
            kept.pop();
            new_exp = new_exp.saturating_add(1);
        }
    }
    Dec {
        neg,
        digits: kept,
        exp: new_exp,
    }
}

fn mul10(digits: &[u8]) -> Vec<u8> {
    if digits.is_empty() {
        return Vec::new();
    }
    let mut out = digits.to_vec();
    out.push(0);
    out
}

/// `(num / den, num % den)` where the quotient is a single digit `0..=9`.
fn divmod_digit(num: &[u8], den: &[u8]) -> (u8, Vec<u8>) {
    let mut rem = trim_start(num.to_vec());
    let mut digit = 0u8;
    while cmp_digits(&rem, den) != Ordering::Less {
        rem = trim_start(sub_digits(&rem, den));
        digit += 1;
    }
    (digit, rem)
}

fn cmp_magnitude(a: &Dec, b: &Dec) -> Ordering {
    let top_a = a.exp + a.digits.len() as i64 - 1;
    let top_b = b.exp + b.digits.len() as i64 - 1;
    if top_a != top_b {
        return top_a.cmp(&top_b);
    }
    let n = a.digits.len().max(b.digits.len());
    for i in 0..n {
        let da = a.digits.get(i).copied().unwrap_or(0);
        let db = b.digits.get(i).copied().unwrap_or(0);
        if da != db {
            return da.cmp(&db);
        }
    }
    Ordering::Equal
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Dec {
        Dec::parse(text).unwrap().unwrap()
    }

    fn s(text: &str, _prec: usize) -> String {
        d(text).to_py_string()
    }

    #[test]
    fn parse_and_str_keep_exponents() {
        assert_eq!(s("1", 28), "1");
        assert_eq!(s("1.0", 28), "1.0");
        assert_eq!(s("1.00", 28), "1.00");
        assert_eq!(s("0.0005", 28), "0.0005");
        assert_eq!(s("1e-7", 28), "1E-7");
        assert_eq!(s("0.000001", 28), "0.000001");
        assert_eq!(s("1e3", 28), "1E+3");
        assert_eq!(s("1.0e3", 28), "1.0E+3");
        assert_eq!(s("100.0", 28), "100.0");
        assert_eq!(s("-0.0", 28), "-0.0");
        assert_eq!(s("0.00", 28), "0.00");
        assert_eq!(s("1.2300", 28), "1.2300");
        assert_eq!(s("0e-12", 28), "0E-12");
        assert_eq!(s("1_000", 28), "1000");
        assert!(Dec::parse("NaN").unwrap().is_none());
        assert!(Dec::parse("Infinity").unwrap().is_none());
        assert!(Dec::parse("x").is_err());
    }

    #[test]
    fn add_and_round_half_even() {
        assert_eq!(d("0.495").add(&d("0.495"), 28).to_py_string(), "0.990");
        assert_eq!(d("100000").sub(&d("12.18"), 40).to_py_string(), "99987.82");
        assert_eq!(d("0.00").add(&d("1"), 28).to_py_string(), "1.00");
        assert_eq!(d("-0.0").add(&d("0.0"), 28).to_py_string(), "0.0");
        assert_eq!(d("-0.0").add(&d("-0.0"), 28).to_py_string(), "-0.0");
        assert_eq!(d("1.00").sub(&d("1"), 28).to_py_string(), "0.00");
        assert_eq!(d("999").add(&d("1"), 3).to_py_string(), "1.00E+3");
        assert_eq!(d("1.2345").add(&d("0.00001"), 4).to_py_string(), "1.235");
        assert_eq!(d("1.0000").add(&d("0.00001"), 4).to_py_string(), "1.000");
        assert_eq!(d("99.95").add(&d("0.05"), 4).to_py_string(), "100.0");
        assert_eq!(d("999.99").add(&d("0.01"), 4).to_py_string(), "1000");
    }

    #[test]
    fn mul_rounding_and_exponents() {
        assert_eq!(d("10.0").mul(&d("1.00"), 3).to_py_string(), "10.0");
        assert_eq!(d("1.20").mul(&d("1.0"), 3).to_py_string(), "1.20");
        assert_eq!(d("12.34").mul(&d("0.100"), 3).to_py_string(), "1.23");
        assert_eq!(d("9.99").mul(&d("9.99"), 2).to_py_string(), "1.0E+2");
        assert_eq!(d("9.99").mul(&d("1"), 2).to_py_string(), "10");
        assert_eq!(d("9.9").mul(&d("9.9"), 2).to_py_string(), "98");
        assert_eq!(d("1.5").mul(&d("1.5"), 2).to_py_string(), "2.2");
        assert_eq!(d("0.0").mul(&d("5.5"), 3).to_py_string(), "0.00");
        assert_eq!(d("0.00").mul(&d("5.5"), 3).to_py_string(), "0.000");
        assert_eq!(d("-0.0").mul(&d("5.5"), 3).to_py_string(), "-0.00");
        assert_eq!(d("0.001").mul(&d("1000"), 3).to_py_string(), "1.00");
    }

    #[test]
    fn div_preferred_exponent_and_rounding() {
        let cases = [
            ("1", "2", 28, "0.5"),
            ("1.00", "2", 28, "0.50"),
            ("1.0", "2", 28, "0.5"),
            ("1", "2.0", 28, "0.5"),
            ("10", "2", 28, "5"),
            ("10.0", "2", 28, "5.0"),
            ("100", "4", 28, "25"),
            ("1", "4", 28, "0.25"),
            ("1", "8", 28, "0.125"),
            ("1", "3", 28, "0.3333333333333333333333333333"),
            ("2", "3", 28, "0.6666666666666666666666666667"),
            ("100000.0", "100000", 28, "1.0"),
            ("100000", "100000.0", 28, "1"),
            ("0.99", "1.0", 28, "0.99"),
            ("10", "0.5", 2, "2E+1"),
            ("200", "2", 2, "1.0E+2"),
            ("1", "8", 2, "0.12"),
            ("1", "16", 2, "0.062"),
            ("1", "16", 4, "0.0625"),
            ("1", "12", 2, "0.083"),
            ("1", "24", 4, "0.04167"),
            ("1", "400", 4, "0.0025"),
            ("1", "800", 2, "0.0012"),
            ("1000", "3", 2, "3.3E+2"),
            ("0", "3", 28, "0"),
            ("0.0", "3", 28, "0.0"),
            ("0.00", "0.5", 28, "0.0"),
            ("-0.0", "3", 28, "-0.0"),
            ("1", "3", 40, "0.3333333333333333333333333333333333333333"),
        ];
        for (a, b, prec, expected) in cases {
            assert_eq!(
                d(a).div(&d(b), prec).unwrap().to_py_string(),
                expected,
                "{a}/{b} p{prec}"
            );
        }
        assert!(matches!(
            d("1").div(&d("0"), 28),
            Err(DecError::DivisionByZero)
        ));
    }

    #[test]
    fn quantize_and_float() {
        let unit = -12;
        for (input, expected) in [
            ("0.0", "0E-12"),
            ("0", "0E-12"),
            ("123", "123.000000000000"),
            ("123.4567890123456", "123.456789012345"),
            ("-123.4567890123456", "-123.456789012345"),
            ("1e-13", "0E-12"),
            ("-1e-13", "-0E-12"),
            ("0.5", "0.500000000000"),
        ] {
            assert_eq!(
                d(input).quantize_down(unit, 40).unwrap().to_py_string(),
                expected,
                "{input}"
            );
        }
        assert!(matches!(
            d("123456789012345678901234567890.123456789012345").quantize_down(unit, 40),
            Err(DecError::InvalidOperation)
        ));
        assert_eq!(d("0.495").to_f64(), 0.495);
        assert_eq!(d("0.99").to_f64(), 0.99);
        assert_eq!(d("1e10").to_f64(), 1e10);
        assert_eq!(d("-0.0").to_f64().to_bits(), (-0.0f64).to_bits());
        assert_eq!(
            d("100000").div(&d("3"), 28).unwrap().to_f64(),
            33333.333333333336
        );
    }

    #[test]
    fn exponent_underscores_and_context_exponent_bounds() {
        // R3: Python accepts underscores in exponents and huge exponents on construction.
        assert_eq!(d("1e_2").to_py_string(), "1E+2");
        assert_eq!(d("1e-2_0").to_py_string(), "1E-20");
        let million = Dec::from_i128(1_000_000_000);
        assert!(d("1e999999999999").gt(&million));
        assert!(d("0e999999999999").is_zero());
        let tiny = d("1e-999999999999");
        assert!(tiny.gt(&Dec::zero()) && tiny.le(&million));
        // Context bounds (Emax/Emin = +-999999; Etiny = -1000038 at prec 40): a subnormal
        // add/mul/div underflows to 0E-1000038; 0 / tiny clamps to 0E+999999; tiny / tiny = 1.
        assert_eq!(tiny.add(&d("0.00"), 40).to_py_string(), "0E-1000038");
        assert_eq!(tiny.sub(&tiny, 40).to_py_string(), "0E-1000038");
        assert_eq!(
            tiny.mul(&Dec::from_i128(0), 40).to_py_string(),
            "0E-1000038"
        );
        assert_eq!(tiny.mul(&d("0.1"), 40).to_py_string(), "0E-1000038");
        assert_eq!(
            Dec::zero().div(&tiny, 40).unwrap().to_py_string(),
            "0E+999999"
        );
        assert_eq!(tiny.div(&tiny, 40).unwrap().to_py_string(), "1");
        assert_eq!(
            Dec::one()
                .sub(&tiny.div(&tiny, 40).unwrap(), 40)
                .to_py_string(),
            "0"
        );
        assert_eq!(
            d("1e-999999999999")
                .quantize_down(-12, 40)
                .unwrap()
                .to_py_string(),
            "0E-12"
        );
    }
    #[test]
    fn extreme_gap_addition_window_matches_python() {
        // F3 (from REVIEW-2): exponent gaps > 4096 must not be off by x10 and must include the
        // discarded tails in half-even rounding / borrow decisions.
        let cases = [
            (
                "9e1",
                "-25e-5000",
                28,
                "sub",
                "90.00000000000000000000000000",
            ),
            (
                "15e-4097",
                "5e40",
                28,
                "add",
                "5.000000000000000000000000000E+40",
            ),
            (
                "25e-4097",
                "1234567890123456789012345678901234567890e-999998",
                40,
                "add",
                "2.500000000000000000000000000000000000000E-4096",
            ),
            (
                "10000000000000000000000000000000000000005e-4097",
                "1e-999998",
                40,
                "add",
                "1.000000000000000000000000000000000000001E-4057",
            ),
            (
                "10000000000000000000000000000000000000005e-4097",
                "-1e-999998",
                40,
                "add",
                "1.000000000000000000000000000000000000000E-4057",
            ),
            (
                "10000000000000000000000000000000000000005e-4097",
                "1e-999998",
                40,
                "sub",
                "1.000000000000000000000000000000000000000E-4057",
            ),
            (
                "10000000000000000000000000000000000000005e-4097",
                "-1e-999998",
                40,
                "sub",
                "1.000000000000000000000000000000000000001E-4057",
            ),
            (
                "1e40",
                "-1e-5000",
                28,
                "add",
                "1.000000000000000000000000000E+40",
            ),
            (
                "25e40",
                "25e-4097",
                40,
                "add",
                "2.500000000000000000000000000000000000000E+41",
            ),
            (
                "123456789e-5000",
                "25e999998",
                28,
                "add",
                "2.500000000000000000000000000E+999999",
            ),
            (
                "123456789012345678901234567890e30",
                "9e-999999",
                28,
                "add",
                "1.234567890123456789012345679E+59",
            ),
            (
                "-1000000000000000000000000001e1",
                "9999999999999999999999999999e-5000",
                40,
                "sub",
                "-10000000000000000000000000010.00000000000",
            ),
            (
                "-123456789e-1000",
                "9e4097",
                40,
                "sub",
                "-9.000000000000000000000000000000000000000E+4097",
            ),
            (
                "123456789e1000",
                "-9999999999999999999999999999e-999998",
                28,
                "sub",
                "1.234567890000000000000000000E+1008",
            ),
            (
                "123456789012345678901234567890e1000",
                "1e999998",
                28,
                "add",
                "1.000000000000000000000000000E+999998",
            ),
            (
                "1e-999999",
                "1000000000000000000000000001e-4096",
                40,
                "add",
                "1.000000000000000000000000001000000000000E-4069",
            ),
            (
                "123456789e4097",
                "123456789e-4097",
                28,
                "add",
                "1.234567890000000000000000000E+4105",
            ),
            (
                "15e1",
                "123456789012345678901234567890e4097",
                40,
                "add",
                "1.234567890123456789012345678900000000000E+4126",
            ),
        ];
        for (a, b, prec, op, expected) in cases {
            let result = if op == "add" {
                d(a).add(&d(b), prec)
            } else {
                d(a).sub(&d(b), prec)
            };
            assert_eq!(result.to_py_string(), expected, "{op} {a} {b} p{prec}");
        }
    }
    #[test]
    fn positive_overflow_matches_python_context() {
        // Python default context traps Overflow when the adjusted exponent exceeds Emax=999999.
        // Cases from the review's extreme fuzz where Python raises `decimal.Overflow`.
        let overflow_cases = [
            ("0", "15e999999", 28, "add"),
            ("9e30", "15e1000001", 28, "add"),
            (
                "25e4097",
                "-1234567890123456789012345678901234567890e-999998",
                28,
                "div",
            ),
            (
                "123456789012345678901234567890e1000001",
                "1234567890123456789012345678901234567890e4096",
                40,
                "mul",
            ),
            ("9999999999999999999999999999e999999", "0", 40, "add"),
            (
                "1e1000000",
                "1000000000000000000000000001e1000001",
                40,
                "add",
            ),
        ];
        for (a, b, prec, op) in overflow_cases {
            let result = match op {
                "add" => d(a).add(&d(b), prec),
                "sub" => d(a).sub(&d(b), prec),
                "mul" => d(a).mul(&d(b), prec),
                _ => d(a).div(&d(b), prec).unwrap(),
            };
            assert!(result.is_overflow(), "{op} {a} {b} p{prec} should overflow");
            assert!(result.to_f64().is_infinite(), "{op} {a} {b}: to_f64");
            assert!(result.is_overflow());
        }
        assert_eq!(d("0").add(&d("15e999999"), 28).to_f64(), f64::INFINITY);
        assert_eq!(d("0").sub(&d("15e999999"), 28).to_f64(), f64::NEG_INFINITY);
        assert_eq!(d("0").add(&d("15e999999"), 28).to_py_string(), "Infinity");
        // 9e999999 stays inside Emax (adjusted 999999); x10 overflows; mul/div overflow too.
        let edge = d("9e999999").add(&d("0"), 40);
        assert!(!edge.is_overflow());
        // `9e999999 + 0` at prec 40 keeps 40 significant digits (exponent aligned to 0):
        assert_eq!(
            edge.to_py_string(),
            "9.000000000000000000000000000000000000000E+999999"
        );
        assert!(d("9e999999").mul(&d("10"), 40).is_overflow());
        assert!(d("1e1000000").div(&d("1e-1"), 40).unwrap().is_overflow());
        assert!(d("2").mul(&d("5e999999"), 40).is_overflow());
        // Sticky propagation through further arithmetic and quantize.
        let ov = d("9e30").add(&d("15e1000001"), 28);
        assert!(ov.add(&d("1"), 28).is_overflow());
        assert!(ov.sub(&d("1"), 28).is_overflow());
        assert!(ov.mul(&d("2"), 28).is_overflow());
        assert!(ov.div(&d("2"), 28).unwrap().is_overflow());
        assert!(ov.quantize_down(-12, 40).is_err());
        assert!(ov.negated().is_overflow() && ov.negated().to_f64() == f64::NEG_INFINITY);
    }
}
