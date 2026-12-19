//! Python `decimal` (default context: 28 significant digits, `ROUND_HALF_EVEN`) for the
//! planning arithmetic.
//!
//! `planning.py` converts every number through `Decimal(str(value))` and then does:
//!
//! * additions, multiplications and divisions rounded to 28 significant digits, half-to-even;
//! * `max(notional * rate, minimum).quantize(Decimal("0.01"), rounding=ROUND_CEILING)` for fees;
//! * `int(x)` (truncate towards zero) for target share quantities, then `* 100`;
//! * comparisons (`fee > value`, `product < minimum`, budget checks in the buy binary search);
//! * `float(Decimal)` for the JSON output.
//!
//! Comparisons, truncation and `float()` are exact in the domain the original accepts; rounding
//! follows the decimal context. A fixed-precision 28-digit decimal with exact add/mul/div and
//! exact half-even rounding is implemented here because `rust_decimal` is not in the offline
//! crate cache and its 28-digit *fractional* scale is not Python's 28 *significant* digits.
//!
//! Internal representation: sign, big-endian decimal digits without leading zeros (empty = zero),
//! and a decimal exponent: `value = (-1)^neg * digits * 10^exp`. Trailing zeros are normalized
//! away; only the numeric value and the sign of zero are observable in the original's outputs.
//! Signed-zero rules follow Python's `ROUND_HALF_EVEN` context (`-0.0 + 0 == +0.0`,
//! `-0.0 * -0.0 == +0.0`, `Decimal('0') / Decimal('-3') == -0`).

use crate::number::py_repr_f64;
use std::cmp::Ordering;

/// Decimal default context precision (`getcontext().prec == 28`).
const PREC: usize = 28;

#[derive(Clone, Debug)]
pub(crate) struct Dec {
    neg: bool,
    /// Big-endian digits, no leading zeros; empty for zero.
    digits: Vec<u8>,
    exp: i32,
}

impl Dec {
    pub(crate) fn zero() -> Dec {
        Dec {
            neg: false,
            digits: Vec::new(),
            exp: 0,
        }
    }

    fn zero_signed(neg: bool) -> Dec {
        Dec {
            neg,
            digits: Vec::new(),
            exp: 0,
        }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    pub(crate) fn is_neg(&self) -> bool {
        self.neg && !self.digits.is_empty()
    }

    /// `Decimal(str(value))` for a Python float (`str(float) == repr(float)`).
    pub(crate) fn from_f64(value: f64) -> Dec {
        Dec::from_str(&py_repr_f64(value))
    }

    /// `Decimal(str(value))` for a Python int.
    pub(crate) fn from_i128(value: i128) -> Dec {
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

    /// `Decimal(text)` for finite decimal texts such as `"0.495"`, `"1e+20"`, `"-0.0"`.
    pub(crate) fn from_str(text: &str) -> Dec {
        let text = text.trim();
        let (neg, rest) = match text.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        let (mant, exp_part) = match rest.split_once(['e', 'E']) {
            Some((m, e)) => (m, e.parse::<i32>().unwrap_or(0)),
            None => (rest, 0),
        };
        let (int_part, frac_part) = match mant.split_once('.') {
            Some((i, f)) => (i, f),
            None => (mant, ""),
        };
        let mut digits: Vec<u8> = Vec::new();
        for c in int_part.chars().chain(frac_part.chars()) {
            if let Some(d) = c.to_digit(10) {
                digits.push(d as u8);
            }
        }
        let exp = exp_part - frac_part.chars().count() as i32;
        let first = digits.iter().position(|d| *d != 0);
        let digits = match first {
            Some(i) => digits[i..].to_vec(),
            None => return Dec::zero_signed(neg),
        };
        Dec { neg, digits, exp }.normalize()
    }

    fn normalize(mut self) -> Dec {
        if self.digits.is_empty() {
            self.exp = 0;
            return self;
        }
        let mut trailing = 0usize;
        while self.digits.len() > 1 && self.digits.last() == Some(&0) {
            self.digits.pop();
            trailing += 1;
        }
        self.exp += trailing as i32;
        self
    }

    /// Round the magnitude to 28 significant digits, half-to-even (sign preserved).
    fn round_prec(mut self) -> Dec {
        let len = self.digits.len();
        if len == 0 {
            return self;
        }
        if len <= PREC {
            return self.normalize();
        }
        let drop = len - PREC;
        let rest = &self.digits[PREC..];
        let first = rest[0];
        let sticky = rest[1..].iter().any(|d| *d != 0);
        let last_kept = self.digits[PREC - 1];
        let round_up = first > 5 || (first == 5 && (sticky || last_kept % 2 == 1));
        self.digits.truncate(PREC);
        self.exp += drop as i32;
        if round_up {
            let mut i = self.digits.len();
            loop {
                if i == 0 {
                    self.digits.insert(0, 1);
                    break;
                }
                i -= 1;
                if self.digits[i] == 9 {
                    self.digits[i] = 0;
                } else {
                    self.digits[i] += 1;
                    break;
                }
            }
            // Carry out of 28 nines leaves 29 digits; rounding again is exact.
            if self.digits.len() > PREC {
                self.exp += 1;
                self.digits.truncate(PREC);
            }
        }
        self.normalize()
    }

    pub(crate) fn add(&self, other: &Dec) -> Dec {
        if self.is_zero() && other.is_zero() {
            return Dec::zero_signed(self.neg && other.neg);
        }
        if self.is_zero() {
            return other.clone().normalize();
        }
        if other.is_zero() {
            return self.clone().normalize();
        }
        let e = self.exp.min(other.exp);
        let a = to_le(&self.digits, (self.exp - e) as usize);
        let b = to_le(&other.digits, (other.exp - e) as usize);
        let (a, b) = if self.neg == other.neg {
            (add_le(&a, &b), self.neg)
        } else {
            match cmp_le(&a, &b) {
                Ordering::Greater => (sub_le(&a, &b), self.neg),
                Ordering::Less => (sub_le(&b, &a), other.neg),
                // Opposite signs with equal magnitude cancel to positive zero.
                Ordering::Equal => return Dec::zero_signed(false),
            }
        };
        let (mut mag, neg) = (a, b);
        trim_le(&mut mag);
        if mag.is_empty() {
            return Dec::zero_signed(false);
        }
        let digits: Vec<u8> = mag.into_iter().rev().collect();
        Dec {
            neg,
            digits,
            exp: e,
        }
        .round_prec()
    }

    pub(crate) fn sub(&self, other: &Dec) -> Dec {
        self.add(&Dec {
            neg: !other.neg,
            digits: other.digits.clone(),
            exp: other.exp,
        })
    }

    pub(crate) fn mul(&self, other: &Dec) -> Dec {
        let neg = self.neg ^ other.neg;
        if self.is_zero() || other.is_zero() {
            return Dec::zero_signed(neg);
        }
        let a = &self.digits;
        let b = &other.digits;
        let mut acc = vec![0u32; a.len() + b.len()];
        for (i, x) in a.iter().rev().enumerate() {
            for (j, y) in b.iter().rev().enumerate() {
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
        let mut digits_le: Vec<u8> = acc.iter().map(|x| *x as u8).collect();
        while carry > 0 {
            digits_le.push((carry % 10) as u8);
            carry /= 10;
        }
        trim_le(&mut digits_le);
        let digits: Vec<u8> = digits_le.into_iter().rev().collect();
        Dec {
            neg,
            digits,
            exp: self.exp + other.exp,
        }
        .round_prec()
    }

    /// Decimal division: exact quotient rounded to 28 significant digits, half-to-even.
    pub(crate) fn div(&self, other: &Dec) -> Dec {
        let neg = self.neg ^ other.neg;
        if self.is_zero() {
            return Dec::zero_signed(neg);
        }
        assert!(
            !other.is_zero(),
            "division by zero is not reachable in plan arithmetic"
        );
        let divisor = digits_to_i128(&other.digits).expect("28-digit divisor fits i128");
        let la = self.digits.len();
        let exp_delta = self.exp - other.exp;
        let mut rem: i128 = 0;
        let mut sig: Vec<u8> = Vec::with_capacity(29);
        let mut first_exp: Option<i32> = None;
        let mut idx: usize = 0;
        while sig.len() < PREC + 1 {
            let d = if idx < la { self.digits[idx] } else { 0 };
            rem = rem * 10 + d as i128;
            let q = (rem / divisor) as u8;
            rem %= divisor;
            let power = la as i64 - 1 - idx as i64;
            match first_exp {
                None => {
                    if q != 0 {
                        first_exp = Some((power + exp_delta as i64) as i32);
                        sig.push(q);
                    } else if idx >= la && rem == 0 {
                        return Dec::zero_signed(neg);
                    }
                }
                Some(_) => sig.push(q),
            }
            idx += 1;
        }
        let Some(first) = first_exp else {
            return Dec::zero_signed(neg);
        };
        // The 29th significant digit is the round digit; any non-zero remainder means later
        // digits exist (sticky).
        let sticky = rem != 0;
        let mut kept: Vec<u8> = sig[..PREC].to_vec();
        let round = sig[PREC];
        let round_up = round > 5 || (round == 5 && (sticky || kept[PREC - 1] % 2 == 1));
        if round_up {
            let mut i = kept.len();
            loop {
                if i == 0 {
                    kept.insert(0, 1);
                    break;
                }
                i -= 1;
                if kept[i] == 9 {
                    kept[i] = 0;
                } else {
                    kept[i] += 1;
                    break;
                }
            }
        }
        Dec {
            neg,
            digits: kept,
            exp: first - (PREC as i32 - 1),
        }
        .normalize()
    }

    pub(crate) fn cmp(&self, other: &Dec) -> Ordering {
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

    /// `int(self)`: truncate towards zero. Saturates at `i128` bounds for quantities beyond the
    /// declared domain (see PORT-NOTES; the original's Python ints are unbounded).
    pub(crate) fn trunc_i128(&self) -> i128 {
        if self.is_zero() {
            return 0;
        }
        let len = self.digits.len() as i64;
        let keep = len + self.exp as i64;
        let mag = if keep <= 0 {
            0
        } else {
            let take = if keep >= len { len } else { keep } as usize;
            let mut value: i128 = 0;
            let mut overflow = false;
            for &d in &self.digits[..take] {
                match value.checked_mul(10).and_then(|v| v.checked_add(d as i128)) {
                    Some(v) => value = v,
                    None => {
                        overflow = true;
                        break;
                    }
                }
            }
            if overflow {
                return if self.neg { i128::MIN } else { i128::MAX };
            }
            let extra = keep - take as i64;
            for _ in 0..extra {
                match value.checked_mul(10) {
                    Some(v) => value = v,
                    None => return if self.neg { i128::MIN } else { i128::MAX },
                }
            }
            value
        };
        if self.neg {
            -mag
        } else {
            mag
        }
    }

    /// `quantize(Decimal("0.01"), rounding=ROUND_CEILING)`.
    ///
    /// `ROUND_CEILING` rounds towards positive infinity: positive fractional cents round up,
    /// negative ones truncate (towards zero); zero keeps its sign (`-0.000` -> `-0.00`).
    pub(crate) fn quantize_cent_ceil(&self) -> Dec {
        if self.is_zero() {
            return Dec {
                neg: self.neg,
                digits: Vec::new(),
                exp: -2,
            };
        }
        let scaled_exp = self.exp + 2;
        let mut digits: Vec<u8>;
        if scaled_exp >= 0 {
            digits = self.digits.clone();
            digits.extend(std::iter::repeat_n(0, scaled_exp as usize));
        } else {
            let shift = (-scaled_exp) as usize;
            let len = self.digits.len();
            if shift >= len {
                let any = self.digits.iter().any(|d| *d != 0);
                digits = if !self.neg && any {
                    vec![1]
                } else {
                    Vec::new()
                };
            } else {
                digits = self.digits[..len - shift].to_vec();
                let any = self.digits[len - shift..].iter().any(|d| *d != 0);
                if !self.neg && any {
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
            }
        }
        let first = digits.iter().position(|d| *d != 0);
        let digits = match first {
            Some(i) => digits[i..].to_vec(),
            None => Vec::new(),
        };
        Dec {
            neg: self.neg,
            digits,
            exp: -2,
        }
        .normalize()
    }

    /// `float(self)`: correctly rounded nearest `f64` (`-0.0` preserved).
    pub(crate) fn to_f64(&self) -> f64 {
        if self.is_zero() {
            return if self.neg { -0.0 } else { 0.0 };
        }
        let mut text = String::new();
        if self.neg {
            text.push('-');
        }
        let len = self.digits.len() as i32;
        let d: String = self.digits.iter().map(|d| (d + b'0') as char).collect();
        if self.exp >= 0 {
            text.push_str(&d);
            for _ in 0..self.exp {
                text.push('0');
            }
        } else {
            let frac = -self.exp;
            if frac >= len {
                text.push_str("0.");
                for _ in 0..(frac - len) {
                    text.push('0');
                }
                text.push_str(&d);
            } else {
                let split = (len - frac) as usize;
                text.push_str(&d[..split]);
                text.push('.');
                text.push_str(&d[split..]);
            }
        }
        match text.parse::<f64>() {
            Ok(v) => v,
            Err(_) => {
                if self.neg {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            }
        }
    }
}

// --- little-endian magnitude helpers -------------------------------------------------------

fn to_le(digits: &[u8], shift_zeros: usize) -> Vec<u8> {
    // Value = mantissa * 10^shift_zeros at the aligned unit: the low-order zeros come first in
    // little-endian order, then the reversed digits.
    let mut out: Vec<u8> = std::iter::repeat_n(0u8, shift_zeros).collect();
    out.extend(digits.iter().rev().copied());
    trim_le(&mut out);
    out
}

fn trim_le(v: &mut Vec<u8>) {
    while v.last() == Some(&0) {
        v.pop();
    }
}

fn cmp_le(a: &[u8], b: &[u8]) -> Ordering {
    if a.len() != b.len() {
        return a.len().cmp(&b.len());
    }
    for (x, y) in a.iter().rev().zip(b.iter().rev()) {
        if x != y {
            return x.cmp(y);
        }
    }
    Ordering::Equal
}

fn add_le(a: &[u8], b: &[u8]) -> Vec<u8> {
    let n = a.len().max(b.len());
    let mut out = Vec::with_capacity(n + 1);
    let mut carry = 0u8;
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        let s = x + y + carry;
        out.push(s % 10);
        carry = s / 10;
    }
    if carry > 0 {
        out.push(carry);
    }
    out
}

fn sub_le(a: &[u8], b: &[u8]) -> Vec<u8> {
    // Requires a >= b.
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i8;
    for (i, &av) in a.iter().enumerate() {
        let x = av as i8;
        let y = b.get(i).copied().unwrap_or(0) as i8;
        let mut d = x - y - borrow;
        if d < 0 {
            d += 10;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out.push(d as u8);
    }
    while out.last() == Some(&0) {
        out.pop();
    }
    out
}

fn digits_to_i128(digits: &[u8]) -> Option<i128> {
    let mut value: i128 = 0;
    for &d in digits {
        value = value.checked_mul(10)?.checked_add(d as i128)?;
    }
    Some(value)
}

fn cmp_magnitude(a: &Dec, b: &Dec) -> Ordering {
    let top_a = a.exp + a.digits.len() as i32 - 1;
    let top_b = b.exp + b.digits.len() as i32 - 1;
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

    fn d(s: &str) -> Dec {
        Dec::from_str(s)
    }

    #[test]
    fn add_and_precision() {
        assert_eq!(d("0.1").add(&d("0.2")).to_f64(), 0.3);
        assert_eq!(d("1e10").add(&d("1e-30")).to_f64(), 1e10);
        assert_eq!(d("0.495").add(&d("0.495")).to_f64(), 0.99);
        assert_eq!(d("1.5").sub(&d("1.5")).to_f64(), 0.0);
        // 28 significant digits: 1e10 + 1e-18 survives, 1e-19 does not.
        let r = d("1e10").add(&d("1e-18"));
        assert_eq!(r.to_f64(), 10000000000.00000001);
        // -0.0 + 0 -> +0.0; -0.0 + -0.0 -> -0.0.
        assert!(d("-0.0").add(&d("0")).to_f64().is_sign_positive());
        assert!(d("-0.0").add(&d("-0.0")).to_f64().is_sign_negative());
        assert!(d("0.00").sub(&d("0.00")).to_f64().is_sign_positive());
    }

    #[test]
    fn mul_div_precision() {
        assert_eq!(
            d("1e20").mul(&d("0.1")).div(&d("3")).to_f64(),
            3.3333333333333335e18
        );
        assert_eq!(
            format!("{:?}", d("1e20").mul(&d("0.1")).div(&d("3")).to_f64()),
            "3.3333333333333335e18"
        );
        assert_eq!(
            d("10000")
                .mul(&d("0.495"))
                .div(&d("10"))
                .div(&d("100"))
                .trunc_i128(),
            4
        );
        assert_eq!(d("1").div(&d("3")).to_f64(), 0.3333333333333333);
        assert_eq!(d("10").div(&d("3")).to_f64(), 3.3333333333333335);
        assert_eq!(
            d("4").div(&d("3")).sub(&d("1")).to_f64(),
            0.3333333333333333
        );
        assert!(d("0").div(&d("3")).to_f64().is_sign_positive());
        assert!(d("0").div(&d("-3")).to_f64().is_sign_negative());
        assert_eq!(d("0.1").mul(&d("0.2")).to_f64(), 0.02);
        // Half-even at 28 digits: 1234567890123456789012345678 * 10 rounds up at digit 29 = 8.
        assert_eq!(
            d("1234567890123456789012345678").mul(&d("10")).to_f64(),
            1.2345678901234568e28
        );
    }

    #[test]
    fn quantize_ceiling() {
        assert_eq!(d("1.231").quantize_cent_ceil().to_f64(), 1.24);
        assert_eq!(d("1.230").quantize_cent_ceil().to_f64(), 1.23);
        assert_eq!(d("1.2301").quantize_cent_ceil().to_f64(), 1.24);
        assert_eq!(d("-1.235").quantize_cent_ceil().to_f64(), -1.23);
        assert_eq!(d("-1.231").quantize_cent_ceil().to_f64(), -1.23);
        assert!(d("-0.000").quantize_cent_ceil().to_f64().is_sign_negative());
        assert!(d("0.000").quantize_cent_ceil().to_f64().is_sign_positive());
        assert_eq!(d("0.0005").quantize_cent_ceil().to_f64(), 0.01);
    }

    #[test]
    fn truncation_and_compare() {
        assert_eq!(d("5.99").trunc_i128(), 5);
        assert_eq!(d("-5.99").trunc_i128(), -5);
        assert_eq!(d("100").trunc_i128(), 100);
        assert_eq!(d("0.99").trunc_i128(), 0);
        assert_eq!(d("1e3").trunc_i128(), 1000);
        assert_eq!(d("1.2").cmp(&d("1.19")), Ordering::Greater);
        assert_eq!(d("-1.2").cmp(&d("-1.19")), Ordering::Less);
        assert_eq!(d("0").cmp(&d("-0.0")), Ordering::Equal);
        assert_eq!(d("1.0").cmp(&d("1")), Ordering::Equal);
        assert_eq!(d("1e-30").cmp(&d("0")), Ordering::Greater);
        assert_eq!(d("-1e-30").cmp(&d("0")), Ordering::Less);
    }

    #[test]
    fn float_conversion_matches_python() {
        assert_eq!(d("1990").to_f64(), 1990.0);
        assert_eq!(d("1990.00").to_f64(), 1990.0);
        assert_eq!(d("-0.0").to_f64().to_bits(), (-0.0f64).to_bits());
        assert!(d("1e400").to_f64().is_infinite());
        assert_eq!(d("1.5").to_f64(), 1.5);
    }
}
