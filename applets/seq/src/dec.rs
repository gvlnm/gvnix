//! Exact decimal arithmetic — the number model behind `seq`.
//!
//! Fresh code, not a copy: upstream `seq` gets its values from `uucore`'s
//! `ExtendedBigDecimal`, which is built on the `bigdecimal`/`num-bigint`/`num-traits`
//! crates. Those are not applet dependencies (04 §1, spec card §11), and the vendored
//! code cannot be copied without them. This is our own decimal bignum, holding exactly
//! the value an operand spells — the "arbitrary precision decimal number code path" of
//! `src/upstream/seq.rs`. See `UPSTREAM.md` (approach per function) and `NOTES.md`
//! ("Deliberate deviations": where GNU computes with `long double` instead).

use std::cmp::Ordering;

/// `(-1)^neg × digits × 10^-scale`.
///
/// `digits` are base 10, most significant first, with no leading zeros. An empty
/// `digits` is zero, whose `neg` still tells `-0` from `0` (`seq` prints them
/// differently: `seq -0 1` gives `-0`, `seq 1 -1 -0` gives `0`).
///
/// Every constructor and operation normalizes: no leading zeros, and no trailing zeros
/// while `scale > 0` (so `1.50` and `1.5` are the same value; how an operand was
/// *written* is kept separately, in [`crate::upstream::number::PreciseNumber`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dec {
    neg: bool,
    digits: Vec<u8>,
    /// How many of the digits are after the decimal point.
    scale: usize,
}

impl Dec {
    /// Zero. `neg` selects `0` or `-0`.
    pub fn zero(neg: bool) -> Dec {
        Dec {
            neg,
            digits: Vec::new(),
            scale: 0,
        }
    }

    /// One: the default FIRST and INCREMENT of `seq`.
    pub fn one() -> Dec {
        Dec {
            neg: false,
            digits: vec![1],
            scale: 0,
        }
    }

    /// From decimal digits (most significant first) and a number of fractional digits.
    pub fn from_parts(neg: bool, digits: Vec<u8>, scale: usize) -> Dec {
        let mut d = Dec { neg, digits, scale };
        d.normalize();
        d
    }

    pub fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    pub fn is_negative(&self) -> bool {
        self.neg
    }

    /// The sign as `-1`, `0`, `1` for comparisons. Zero is zero whichever way it was
    /// written: `-0` and `0` compare equal, as they do for the `long double` GNU
    /// compares — only printing tells them apart, which is what [`Dec::is_negative`] is.
    pub fn sign(&self) -> i32 {
        if self.digits.is_empty() {
            0
        } else if self.neg {
            -1
        } else {
            1
        }
    }

    pub fn negate(&mut self) {
        self.neg = !self.neg;
    }

    pub fn abs(&self) -> Dec {
        let mut d = self.clone();
        d.neg = false;
        d
    }

    /// `self = |d|`, reusing what `self` already holds. A run keeps the previous value
    /// beside its limbs, and a billion rows do not need a billion digit buffers.
    pub fn set_abs_from(&mut self, d: &Dec) {
        self.digits.clear();
        self.digits.extend_from_slice(&d.digits);
        self.scale = d.scale;
        self.neg = false;
    }

    /// The significant digits, most significant first (empty for zero).
    pub fn digits(&self) -> &[u8] {
        &self.digits
    }

    /// How many digits are fractional.
    pub fn scale(&self) -> usize {
        self.scale
    }

    /// How many digits the integer part has (negative ⇒ leading zeros after the point).
    pub fn integral_len(&self) -> i64 {
        self.digits.len() as i64 - self.scale as i64
    }

    /// Drop leading zeros and, for a fractional value, trailing zeros.
    ///
    /// Leading zeros never change `scale`: the value is `digits × 10^-scale` read as an
    /// integer, and dropping a zero off the front of an integer does not change it. What
    /// changes is `integral_len`, which goes negative for a value below 1 — that is what
    /// "0.001" is, and [`Dec::to_plain`] pads it back out.
    fn normalize(&mut self) {
        let lead = self.digits.iter().take_while(|d| **d == 0).count();
        if lead > 0 {
            self.digits.drain(..lead);
        }
        if self.digits.is_empty() {
            self.scale = 0;
            return;
        }
        while self.scale > 0 && self.digits.last() == Some(&0) {
            self.digits.pop();
            self.scale -= 1;
        }
    }

    /// `|self|` vs `|other|`, without materializing anything.
    pub fn cmp_abs(&self, other: &Dec) -> Ordering {
        match (self.digits.is_empty(), other.digits.is_empty()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            (false, false) => {}
        }
        // More integer digits ⇒ the larger magnitude.
        match self.integral_len().cmp(&other.integral_len()) {
            Ordering::Equal => {}
            o => return o,
        }
        // Same integer length: compare digit by digit from the decimal point outwards.
        // Index `k` counts from the first digit, which is the same place in both
        // because the integer lengths are equal.
        let n = self.digits.len().max(other.digits.len());
        for k in 0..n {
            let a = self.digits.get(k).copied().unwrap_or(0);
            let b = other.digits.get(k).copied().unwrap_or(0);
            match a.cmp(&b) {
                Ordering::Equal => {}
                o => return o,
            }
        }
        Ordering::Equal
    }

    /// The exact sum. A zero result is never a negative zero: `-0 + 1` is `1`, and
    /// `1 + -1` is `0` (both are GNU's behaviour, spec card §7.5 and the ported
    /// `test_drop_negative_zero_end`).
    pub fn add(&self, other: &Dec) -> Dec {
        if self.digits.is_empty() {
            return other.clone();
        }
        if other.digits.is_empty() {
            return self.clone();
        }
        if self.neg == other.neg {
            let (digits, scale) = add_mag(self, other);
            return Dec {
                neg: self.neg,
                digits,
                scale,
            }
            .normalized();
        }
        match self.cmp_abs(other) {
            Ordering::Equal => Dec::zero(false),
            Ordering::Greater => {
                let (digits, scale) = sub_mag(self, other);
                Dec {
                    neg: self.neg,
                    digits,
                    scale,
                }
                .normalized()
            }
            Ordering::Less => {
                let (digits, scale) = sub_mag(other, self);
                Dec {
                    neg: other.neg,
                    digits,
                    scale,
                }
                .normalized()
            }
        }
    }

    pub fn negated(&self) -> Dec {
        // Minus zero is zero: `-0` as an operand keeps its sign (that is how GNU prints
        // `seq -0 1`), but negating it is arithmetic, and arithmetic gives `0`.
        let mut d = self.clone();
        d.negate();
        d
    }

    /// `self × m` for a small factor.
    pub fn mul_small(&mut self, m: u32) {
        if m == 0 || self.digits.is_empty() {
            self.digits.clear();
            self.scale = 0;
            self.neg = false;
            return;
        }
        if m == 1 {
            return;
        }
        let mut carry = 0u32;
        for d in self.digits.iter_mut().rev() {
            let v = u32::from(*d) * m + carry;
            *d = (v % 10) as u8;
            carry = v / 10;
        }
        while carry > 0 {
            self.digits.insert(0, (carry % 10) as u8);
            carry /= 10;
        }
        // Multiplying by 2 or 5 (or 10, 16) can only add trailing zeros when the value
        // is fractional; normalize drops them again, which keeps the value exact.
        self.normalize();
    }

    /// `self × base^n`, applied one factor at a time (used for hexadecimal operands,
    /// where `n` is at most a few thousand).
    pub fn mul_pow(&mut self, base: u32, n: usize) {
        for _ in 0..n {
            self.mul_small(base);
        }
    }

    /// `self × 10^n` — a scale shift, no digit work.
    pub fn mul_ten_pow(&mut self, n: usize) {
        if self.digits.is_empty() || n == 0 {
            return;
        }
        if self.scale >= n {
            self.scale -= n;
        } else {
            self.digits.resize(self.digits.len() + (n - self.scale), 0);
            self.scale = 0;
        }
    }

    /// The plain decimal spelling: `123`, `-0.001`. No rounding, no exponent.
    pub fn to_plain(&self) -> String {
        let mut s = String::new();
        if self.neg {
            s.push('-');
        }
        if self.digits.is_empty() {
            s.push('0');
            return s;
        }
        if self.scale == 0 {
            s.extend(self.digits.iter().map(|d| char::from(b'0' + *d)));
            return s;
        }
        let len = self.digits.len();
        if self.scale >= len {
            s.push('0');
            s.push('.');
            for _ in 0..(self.scale - len) {
                s.push('0');
            }
            s.extend(self.digits.iter().map(|d| char::from(b'0' + *d)));
            return s;
        }
        let ip = len - self.scale;
        s.extend(self.digits[..ip].iter().map(|d| char::from(b'0' + *d)));
        s.push('.');
        s.extend(self.digits[ip..].iter().map(|d| char::from(b'0' + *d)));
        s
    }

    /// The value as an `i64`, when it is an integer that fits.
    pub fn to_i64(&self) -> Option<i64> {
        if self.digits.is_empty() {
            return Some(0);
        }
        if self.scale != 0 {
            return None;
        }
        let s = self.to_plain();
        s.parse().ok()
    }

    /// The value as a `u64`, when it is a non-negative integer that fits.
    pub fn to_u64(&self) -> Option<u64> {
        if self.scale != 0 || self.digits.len() > 20 {
            return None;
        }
        // A zero with the negative flag set — `0 + (-0)`, which is what the fast path's
        // `(last - first)` produces for `seq 0 0` — is still zero. [`Dec::normalize`] keeps
        // the flag because the *printing* of `-0` has to survive (spec card §7.5 pitfall,
        // `test_preserve_negative_zero_start`), so a conversion that asks for a value must
        // not read it as "negative, does not fit": that made `seq 0 0` count to
        // u64::MAX and overflow the digit buffer.
        if self.is_zero() {
            return Some(0);
        }
        if self.neg {
            return None;
        }
        let s = self.to_plain();
        s.parse().ok()
    }

    /// Integer division by a machine word: the quotient and the remainder. The value
    /// must be an integer (`scale == 0`); this is how the fast path counts its steps.
    pub fn div_u64(&self, m: u64) -> (Dec, u64) {
        let mut rem = 0u128;
        let mut digits = self.digits.clone();
        for d in digits.iter_mut() {
            let v = rem * 10 + u128::from(*d);
            *d = (v / u128::from(m)) as u8;
            rem = v % u128::from(m);
        }
        (Dec::from_parts(self.neg, digits, self.scale), rem as u64)
    }

    /// The value as the nearest `f64` (saturating), for the `n` field of a row.
    pub fn to_f64(&self) -> f64 {
        // Scientific form, so that a value with thousands of digits stays a short string
        // for the parser. `sig_digits_exp` gives exactly the shape `d₀.d₁…e<exp>`.
        let (digits, exp) = self.sig_digits_exp();
        if digits.is_empty() {
            return if self.neg { -0.0 } else { 0.0 };
        }
        let mut s = String::new();
        if self.neg {
            s.push('-');
        }
        s.push(char::from(b'0' + digits[0]));
        if digits.len() > 1 {
            s.push('.');
            s.extend(digits[1..].iter().map(|d| char::from(b'0' + *d)));
        }
        s.push('e');
        s.push_str(&exp.to_string());
        s.parse()
            .unwrap_or(if self.neg { f64::MIN } else { f64::MAX })
    }

    /// The significant digits (most significant first, no trailing zeros — empty for
    /// zero) and the base-10 exponent of the first digit: the value is
    /// `d₀.d₁… × 10^exp`.
    ///
    /// This is the shape `printf`'s `%e`/`%g` work on.
    pub fn sig_digits_exp(&self) -> (Vec<u8>, i64) {
        if self.digits.is_empty() {
            return (Vec::new(), 0);
        }
        (self.digits.clone(), self.integral_len() - 1)
    }

    fn normalized(mut self) -> Dec {
        self.normalize();
        self
    }
}

/// `|a| + |b|`, digits aligned on the decimal point.
fn add_mag(a: &Dec, b: &Dec) -> (Vec<u8>, usize) {
    let scale = a.scale.max(b.scale);
    let la = a.digits.len() + (scale - a.scale);
    let lb = b.digits.len() + (scale - b.scale);
    let n = la.max(lb);
    let mut out = vec![0u8; n + 1];
    let mut carry = 0u32;
    for k in 0..n {
        let x = digit_from_right(a, scale, k);
        let y = digit_from_right(b, scale, k);
        let v = x + y + carry;
        out[n - k] = (v % 10) as u8;
        carry = v / 10;
    }
    out[0] = carry as u8;
    (out, scale)
}

/// `|a| - |b|`, given `|a| > |b|`.
fn sub_mag(a: &Dec, b: &Dec) -> (Vec<u8>, usize) {
    let scale = a.scale.max(b.scale);
    let la = a.digits.len() + (scale - a.scale);
    let lb = b.digits.len() + (scale - b.scale);
    let n = la.max(lb);
    let mut out = vec![0u8; n];
    let mut borrow = 0i32;
    for k in 0..n {
        let x = digit_from_right(a, scale, k) as i32;
        let y = digit_from_right(b, scale, k) as i32;
        let mut v = x - y - borrow;
        if v < 0 {
            v += 10;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out[n - 1 - k] = v as u8;
    }
    (out, scale)
}

/// The digit `k` places to the right of the decimal point of `v`, seen at the common
/// scale `scale` (`k = 0` is the last fractional digit). The implicit zeros a value
/// gains when it is scaled up read as zero.
fn digit_from_right(v: &Dec, scale: usize, k: usize) -> u32 {
    let pad = scale - v.scale.min(scale);
    if k < pad {
        return 0;
    }
    match v.digits.len().checked_sub(1 + (k - pad)) {
        Some(i) if i < v.digits.len() => u32::from(v.digits[i]),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Dec {
        // Only for tests: plain decimal literals.
        let neg = s.starts_with('-');
        let s = s.strip_prefix('-').unwrap_or(s);
        let (ip, fp) = s.split_once('.').map_or((s, ""), |(a, b)| (a, b));
        let digits: Vec<u8> = ip.bytes().chain(fp.bytes()).map(|b| b - b'0').collect();
        Dec::from_parts(neg, digits, fp.len())
    }

    fn s(v: &Dec) -> String {
        v.to_plain()
    }

    #[test]
    fn parses_and_prints() {
        assert_eq!(s(&d("0")), "0");
        assert_eq!(s(&d("-0")), "-0");
        assert_eq!(s(&d("1")), "1");
        assert_eq!(s(&d("1.50")), "1.5");
        assert_eq!(s(&d("000.0010")), "0.001");
        assert_eq!(s(&d("100")), "100");
    }

    #[test]
    fn adds_exact_beyond_any_machine_type() {
        // spec card §7.1
        let a = d("18446744073709551615");
        let one = d("1");
        assert_eq!(s(&a.add(&one)), "18446744073709551616");
        assert_eq!(s(&a.add(&one).add(&one)), "18446744073709551617");
        let big = d("99999999999999999999999999");
        assert_eq!(s(&big.add(&one)), "100000000000000000000000000");
    }

    #[test]
    fn adds_fractions_exactly() {
        assert_eq!(s(&d("0.1").add(&d("0.2"))), "0.3");
        assert_eq!(
            s(&d("1").add(&d("0.0000000000000000000001"))),
            "1.0000000000000000000001"
        );
        assert_eq!(s(&d(".1").add(&d("-.1"))), "0");
    }

    #[test]
    fn negative_zero_rules() {
        // `-0` keeps its sign until arithmetic is done on it.
        assert_eq!(s(&d("-0").add(&d("1"))), "1");
        assert_eq!(s(&d("1").add(&d("-1"))), "0");
        assert_eq!(s(&d("-0").add(&d("0.1"))), "0.1");
        assert_eq!(s(&Dec::zero(true).negated()), "0");
        // …but a *value* question sees through that sign. The fast path counts its rows
        // with `to_u64`, and `(last - first)` for `seq 0 0` is `-0`: reading that as
        // "negative, does not fit" made the count u64::MAX and overflowed the digit buffer.
        assert_eq!(d("-0").to_u64(), Some(0));
        assert_eq!(d("0").negated().to_u64(), Some(0));
        assert_eq!(d("0").add(&d("-0")).to_u64(), Some(0));
    }

    #[test]
    fn compares() {
        assert_eq!(d("1").cmp_abs(&d("1.0")), Ordering::Equal);
        assert_eq!(d("0.1").cmp_abs(&d("0.1000001")), Ordering::Less);
        assert_eq!(d("-2").cmp_abs(&d("1")), Ordering::Greater);
        assert_eq!(d("0.001").cmp_abs(&d("0.01")), Ordering::Less);
        assert_eq!(
            d("1").cmp_abs(&d("0.99999999999999999999")),
            Ordering::Greater
        );
        assert_eq!(d("999").cmp_abs(&d("1000")), Ordering::Less);
    }

    #[test]
    fn subtracts() {
        assert_eq!(s(&d("1").add(&d("-0.0001"))), "0.9999");
        assert_eq!(s(&d("0.3").add(&d("-0.1"))), "0.2");
        assert_eq!(s(&d("1000").add(&d("-1"))), "999");
    }

    #[test]
    fn multiplies_by_powers() {
        let mut v = d("1.25");
        v.mul_pow(2, 3);
        assert_eq!(s(&v), "10");
        let mut v = d("0.5");
        v.mul_pow(5, 2);
        assert_eq!(s(&v), "12.5");
        let mut v = d("1.5");
        v.mul_ten_pow(3);
        assert_eq!(s(&v), "1500");
        let mut v = d("1500");
        v.mul_ten_pow(2);
        assert_eq!(s(&v), "150000");
    }

    #[test]
    fn significant_digits_and_exponent() {
        assert_eq!(d("123.45").sig_digits_exp(), (vec![1, 2, 3, 4, 5], 2));
        assert_eq!(d("0.001").sig_digits_exp(), (vec![1], -3));
        assert_eq!(d("0").sig_digits_exp(), (Vec::new(), 0));
    }

    #[test]
    fn divides_by_a_machine_word() {
        let (q, r) = d("100").div_u64(7);
        assert_eq!(s(&q), "14");
        assert_eq!(r, 2);
        let (q, _) = d("18446744073709551617").div_u64(3);
        assert_eq!(s(&q), "6148914691236517205");
        assert_eq!(d("9").to_u64(), Some(9));
        assert_eq!(d("-9").to_u64(), None);
        assert_eq!(d("0.5").to_u64(), None);
        assert_eq!(d("0").to_u64(), Some(0));
        assert_eq!(d("-0").to_u64(), Some(0)); // the sign is for printing only
    }

    #[test]
    fn machine_values() {
        assert_eq!(d("1.5").to_f64(), 1.5);
        assert_eq!(d("-0").to_f64(), -0.0);
        assert_eq!(d("18446744073709551615").to_f64(), 1.8446744073709552e19);
        assert_eq!(d("1400000000000000000000000000").to_i64(), None);
        assert_eq!(d("12").to_i64(), Some(12));
        assert_eq!(d("-12").to_i64(), Some(-12));
        assert_eq!(d("0.5").to_i64(), None);
    }
}
