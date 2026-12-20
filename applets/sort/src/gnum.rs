//! `-g`: general numeric values, as `strtold` reads them into an x86 `long double`
//! (64-bit significand, 15-bit exponent), so that numbers GNU's `long double` cannot tell
//! apart compare equal here too, and the overflow to infinity happens at the same place.
//!
//! Fresh code: upstream converts to `BigDecimal` (exact, a different order for numbers that
//! round to the same `long double`) and needs the `bigdecimal` crate (not allowed, card §11).

use std::cmp::Ordering;

/// A parsed `-g` key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GNum {
    /// No number at the start of the key (sorts first).
    Err,
    /// NaN; `-nan` sorts before `nan` (GNU compares their `%Lf` texts).
    Nan { neg: bool },
    /// A finite or infinite number: `mant * 2^(exp - 63)`; zero has `mant == 0`.
    Num { neg: bool, exp: i32, mant: u64 },
}

const EXP_MAX: i32 = 16383; // largest finite binary exponent
const EXP_MIN: i32 = -16382; // smallest normal binary exponent
/// Infinity, as a number larger than every finite one.
const INF_EXP: i32 = EXP_MAX + 1;
/// Significant digits kept from a decimal string; the rest only tells "not exact".
const MAX_DIGITS: usize = 800;

impl GNum {
    fn inf(neg: bool) -> GNum {
        GNum::Num {
            neg,
            exp: INF_EXP,
            mant: 1 << 63,
        }
    }
}

/// Compares two parsed keys as GNU's `general_numcompare` does.
pub fn compare(a: &GNum, b: &GNum) -> Ordering {
    use GNum::*;
    match (a, b) {
        (Err, Err) => Ordering::Equal,
        (Err, _) => Ordering::Less,
        (_, Err) => Ordering::Greater,
        (Nan { neg: x }, Nan { neg: y }) => y.cmp(x),
        (Nan { .. }, _) => Ordering::Less,
        (_, Nan { .. }) => Ordering::Greater,
        (
            Num {
                neg: na,
                exp: ea,
                mant: ma,
            },
            Num {
                neg: nb,
                exp: eb,
                mant: mb,
            },
        ) => {
            let za = *ma == 0;
            let zb = *mb == 0;
            if za && zb {
                return Ordering::Equal;
            }
            let sa = if za {
                0
            } else if *na {
                -1
            } else {
                1
            };
            let sb = if zb {
                0
            } else if *nb {
                -1
            } else {
                1
            };
            if sa != sb {
                return sa.cmp(&sb);
            }
            let mag = (ea, ma).cmp(&(eb, mb));
            if sa < 0 { mag.reverse() } else { mag }
        }
    }
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

fn starts_ci(s: &[u8], word: &[u8]) -> bool {
    s.len() >= word.len() && s[..word.len()].eq_ignore_ascii_case(word)
}

/// `strtold(s, &end)` in a locale whose decimal point is `dp`: the value and the number of
/// bytes it used (0 = no conversion).
pub fn parse(s: &[u8], dp: u8) -> (GNum, usize) {
    let mut i = 0;
    while i < s.len() && is_space(s[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let rest = &s[i..];
    if starts_ci(rest, b"inf") {
        let n = if starts_ci(rest, b"infinity") { 8 } else { 3 };
        return (GNum::inf(neg), i + n);
    }
    if starts_ci(rest, b"nan") {
        let mut n = 3;
        if rest.get(3) == Some(&b'(') {
            let mut j = 4;
            while j < rest.len() && (rest[j].is_ascii_alphanumeric() || rest[j] == b'_') {
                j += 1;
            }
            if rest.get(j) == Some(&b')') {
                n = j + 1;
            }
        }
        return (GNum::Nan { neg }, i + n);
    }
    if rest.len() >= 2
        && rest[0] == b'0'
        && (rest[1] | 0x20) == b'x'
        && let Some((v, n)) = parse_hex(&rest[2..], neg, dp)
    {
        return (v, i + 2 + n);
    }
    match parse_dec(rest, neg, dp) {
        Some((v, n)) => (v, i + n),
        None => (GNum::Err, 0),
    }
}

fn parse_dec(s: &[u8], neg: bool, dp: u8) -> Option<(GNum, usize)> {
    let mut i = 0;
    let mut digits: Vec<u8> = Vec::new();
    let mut sticky = false;
    let mut exp10: i64 = 0;
    let mut any = false;
    let mut seen_nonzero = false;
    while i < s.len() && s[i].is_ascii_digit() {
        any = true;
        let d = s[i] - b'0';
        if d != 0 || seen_nonzero {
            seen_nonzero = true;
            if digits.len() < MAX_DIGITS {
                digits.push(d);
            } else {
                sticky |= d != 0;
                exp10 += 1;
            }
        }
        i += 1;
    }
    if i < s.len() && s[i] == dp {
        let mut j = i + 1;
        while j < s.len() && s[j].is_ascii_digit() {
            any = true;
            let d = s[j] - b'0';
            if d != 0 || seen_nonzero {
                seen_nonzero = true;
                if digits.len() < MAX_DIGITS {
                    digits.push(d);
                    exp10 -= 1;
                } else {
                    sticky |= d != 0;
                }
            } else {
                exp10 -= 1;
            }
            j += 1;
        }
        if any {
            i = j;
        }
    }
    if !any {
        return None;
    }
    if i < s.len() && (s[i] | 0x20) == b'e' {
        let mut j = i + 1;
        let mut eneg = false;
        if j < s.len() && (s[j] == b'+' || s[j] == b'-') {
            eneg = s[j] == b'-';
            j += 1;
        }
        if j < s.len() && s[j].is_ascii_digit() {
            let mut e: i64 = 0;
            while j < s.len() && s[j].is_ascii_digit() {
                e = (e * 10 + i64::from(s[j] - b'0')).min(1 << 40);
                j += 1;
            }
            exp10 += if eneg { -e } else { e };
            i = j;
        }
    }
    if digits.is_empty() {
        return Some((
            GNum::Num {
                neg,
                exp: 0,
                mant: 0,
            },
            i,
        ));
    }
    // magnitude: digits.len() + exp10 - 1 is the decimal exponent of the leading digit
    let lead = digits.len() as i64 + exp10 - 1;
    if lead > 4933 {
        return Some((GNum::inf(neg), i));
    }
    if lead < -4952 {
        return Some((
            GNum::Num {
                neg,
                exp: 0,
                mant: 0,
            },
            i,
        ));
    }
    // the common case without big numbers: up to 19 digits, a small power of ten
    if digits.len() <= 19 && (-25..=19).contains(&exp10) {
        let mut m: u128 = 0;
        for d in &digits {
            m = m * 10 + u128::from(*d);
        }
        if exp10 >= 0 {
            let v = m * 10u128.pow(exp10 as u32);
            return Some((round_value(neg, &Big::from_u128(v), 0, sticky), i));
        }
        let five = 5u128.pow((-exp10) as u32);
        let s = 127 - (128 - m.leading_zeros() as usize);
        let num = m << s;
        let (q, r) = (num / five, num % five);
        return Some((
            round_value(
                neg,
                &Big::from_u128(q),
                -(s as i64) + exp10,
                sticky || r != 0,
            ),
            i,
        ));
    }
    let mut m = Big::zero();
    for d in &digits {
        m.mul_small(10);
        m.add_small(u32::from(*d));
    }
    let v = if exp10 >= 0 {
        for _ in 0..exp10 {
            m.mul_small(10);
        }
        round_value(neg, &m, 0, sticky)
    } else {
        // m / 10^k = m / 5^k / 2^k
        let k = (-exp10) as usize;
        let mut five = Big::one();
        for _ in 0..k {
            five.mul_small(5);
        }
        let shift = (66 + five.bits()).saturating_sub(m.bits());
        let (q, rem) = m.shl(shift).div_rem(&five);
        round_value(
            neg,
            &q,
            -(shift as i64) - k as i64,
            sticky || !rem.is_zero(),
        )
    };
    Some((v, i))
}

fn parse_hex(s: &[u8], neg: bool, dp: u8) -> Option<(GNum, usize)> {
    let mut i = 0;
    let mut m = Big::zero();
    let mut exp2: i64 = 0;
    let mut any = false;
    let mut sticky = false;
    let mut count = 0usize;
    let mut push = |m: &mut Big, d: u32, frac: bool, exp2: &mut i64, sticky: &mut bool| {
        if count < 400 {
            if !(m.is_zero() && d == 0) {
                count += 1;
            }
            m.mul_small(16);
            m.add_small(d);
            if frac {
                *exp2 -= 4;
            }
        } else {
            *sticky |= d != 0;
            if !frac {
                *exp2 += 4;
            }
        }
    };
    while i < s.len() && s[i].is_ascii_hexdigit() {
        any = true;
        push(&mut m, hexval(s[i]), false, &mut exp2, &mut sticky);
        i += 1;
    }
    if i < s.len() && s[i] == dp {
        let mut j = i + 1;
        while j < s.len() && s[j].is_ascii_hexdigit() {
            any = true;
            push(&mut m, hexval(s[j]), true, &mut exp2, &mut sticky);
            j += 1;
        }
        if any {
            i = j;
        }
    }
    if !any {
        return None;
    }
    if i < s.len() && (s[i] | 0x20) == b'p' {
        let mut j = i + 1;
        let mut eneg = false;
        if j < s.len() && (s[j] == b'+' || s[j] == b'-') {
            eneg = s[j] == b'-';
            j += 1;
        }
        if j < s.len() && s[j].is_ascii_digit() {
            let mut e: i64 = 0;
            while j < s.len() && s[j].is_ascii_digit() {
                e = (e * 10 + i64::from(s[j] - b'0')).min(1 << 40);
                j += 1;
            }
            exp2 += if eneg { -e } else { e };
            i = j;
        }
    }
    Some((round_value(neg, &m, exp2, sticky), i))
}

fn hexval(c: u8) -> u32 {
    u32::from(match c {
        b'0'..=b'9' => c - b'0',
        _ => (c | 0x20) - b'a' + 10,
    })
}

/// `q * 2^shift` (plus a little when `sticky`), rounded to the nearest `long double`.
fn round_value(neg: bool, q: &Big, shift: i64, sticky: bool) -> GNum {
    let zero = GNum::Num {
        neg,
        exp: 0,
        mant: 0,
    };
    let bits = q.bits() as i64;
    if bits == 0 {
        return zero;
    }
    // binary exponent of the leading bit
    let e = bits - 1 + shift;
    if e > i64::from(EXP_MAX) + 1 {
        return GNum::inf(neg);
    }
    // the significand bits available: 64, fewer for a denormal
    let prec = if e < i64::from(EXP_MIN) {
        64 - (i64::from(EXP_MIN) - e)
    } else {
        64
    };
    if prec < 0 {
        return zero;
    }
    // drop `bits - prec` low bits with round-half-even
    let drop = bits - prec;
    let (mut mant, half, rest) = if drop <= 0 {
        (q.low_u64() << (-drop) as u32, false, false)
    } else {
        let d = drop as usize;
        (q.shr_u64(d), q.bit(d - 1), sticky || q.any_below(d - 1))
    };
    let mut e = e;
    if half && (rest || mant & 1 == 1) {
        mant = mant.wrapping_add(1);
        if prec == 64 && mant == 0 {
            // carried out of 64 bits
            mant = 1 << 63;
            e += 1;
        }
    }
    if e > i64::from(EXP_MAX) {
        return GNum::inf(neg);
    }
    if prec < 64 {
        // a denormal: `mant * 2^(EXP_MIN - 63)` already (a carry makes it the smallest
        // normal number, the same representation)
        if mant == 0 {
            return zero;
        }
        return GNum::Num {
            neg,
            exp: EXP_MIN,
            mant,
        };
    }
    GNum::Num {
        neg,
        exp: e as i32,
        mant,
    }
}

/// A small unsigned big integer (little-endian 32-bit limbs).
#[derive(Clone, Debug)]
struct Big(Vec<u32>);

impl Big {
    fn zero() -> Big {
        Big(Vec::new())
    }
    fn one() -> Big {
        Big(vec![1])
    }
    fn from_u128(v: u128) -> Big {
        let mut b = Big(vec![
            v as u32,
            (v >> 32) as u32,
            (v >> 64) as u32,
            (v >> 96) as u32,
        ]);
        b.trim();
        b
    }
    fn is_zero(&self) -> bool {
        self.0.iter().all(|&l| l == 0)
    }
    fn trim(&mut self) {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
    }
    fn mul_small(&mut self, k: u32) {
        let mut carry = 0u64;
        for l in &mut self.0 {
            let v = u64::from(*l) * u64::from(k) + carry;
            *l = v as u32;
            carry = v >> 32;
        }
        if carry != 0 {
            self.0.push(carry as u32);
        }
    }
    fn add_small(&mut self, k: u32) {
        let mut carry = u64::from(k);
        for l in &mut self.0 {
            if carry == 0 {
                return;
            }
            let v = u64::from(*l) + carry;
            *l = v as u32;
            carry = v >> 32;
        }
        if carry != 0 {
            self.0.push(carry as u32);
        }
    }
    fn bits(&self) -> usize {
        let mut v = self.clone();
        v.trim();
        match v.0.last() {
            None => 0,
            Some(&top) => (v.0.len() - 1) * 32 + (32 - top.leading_zeros() as usize),
        }
    }
    fn bit(&self, i: usize) -> bool {
        self.0.get(i / 32).is_some_and(|l| (l >> (i % 32)) & 1 == 1)
    }
    /// Some bit below position `i` (exclusive) is set.
    fn any_below(&self, i: usize) -> bool {
        let full = i / 32;
        if self.0.iter().take(full).any(|&l| l != 0) {
            return true;
        }
        let r = i % 32;
        r > 0 && self.0.get(full).is_some_and(|l| l & ((1u32 << r) - 1) != 0)
    }
    fn low_u64(&self) -> u64 {
        let lo = u64::from(self.0.first().copied().unwrap_or(0));
        let hi = u64::from(self.0.get(1).copied().unwrap_or(0));
        lo | hi << 32
    }
    /// `(self >> n)` truncated to 64 bits.
    fn shr_u64(&self, n: usize) -> u64 {
        let mut v = 0u64;
        for k in 0..64 {
            if self.bit(n + k) {
                v |= 1 << k;
            }
        }
        v
    }
    fn shl(&self, n: usize) -> Big {
        let limbs = n / 32;
        let r = (n % 32) as u32;
        let mut out = vec![0u32; limbs];
        let mut carry = 0u32;
        for &l in &self.0 {
            if r == 0 {
                out.push(l);
            } else {
                out.push((l << r) | carry);
                carry = l >> (32 - r);
            }
        }
        if carry != 0 {
            out.push(carry);
        }
        let mut b = Big(out);
        b.trim();
        b
    }
    fn cmp(&self, o: &Big) -> Ordering {
        let mut a = self.clone();
        a.trim();
        let mut b = o.clone();
        b.trim();
        a.0.len()
            .cmp(&b.0.len())
            .then_with(|| a.0.iter().rev().cmp(b.0.iter().rev()))
    }
    fn sub_assign(&mut self, o: &Big) {
        let mut borrow = 0i64;
        for i in 0..self.0.len() {
            let v = i64::from(self.0[i]) - i64::from(o.0.get(i).copied().unwrap_or(0)) - borrow;
            if v < 0 {
                self.0[i] = (v + (1 << 32)) as u32;
                borrow = 1;
            } else {
                self.0[i] = v as u32;
                borrow = 0;
            }
        }
        self.trim();
    }
    /// Quotient and remainder; the quotient is expected to be small (a few limbs).
    fn div_rem(&self, d: &Big) -> (Big, Big) {
        let mut rem = self.clone();
        rem.trim();
        let mut q = Big::zero();
        let db = d.bits();
        let rb = rem.bits();
        if rb < db {
            return (q, rem);
        }
        let mut k = rb - db;
        loop {
            let t = d.shl(k);
            if rem.cmp(&t) != Ordering::Less {
                rem.sub_assign(&t);
                let limb = k / 32;
                if q.0.len() <= limb {
                    q.0.resize(limb + 1, 0);
                }
                q.0[limb] |= 1 << (k % 32);
            }
            if k == 0 {
                break;
            }
            k -= 1;
        }
        q.trim();
        (q, rem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(s: &str) -> GNum {
        parse(s.as_bytes(), b'.').0
    }

    fn lt(a: &str, b: &str) {
        assert_eq!(compare(&g(a), &g(b)), Ordering::Less, "{a} < {b}");
    }

    fn eq(a: &str, b: &str) {
        assert_eq!(compare(&g(a), &g(b)), Ordering::Equal, "{a} == {b}");
    }

    #[test]
    fn order() {
        lt("abc", "-nan");
        lt("-nan", "nan");
        lt("nan", "-inf");
        lt("-inf", "-1e10");
        lt("-1e10", "-1");
        lt("-1", "0");
        eq("0", "-0");
        eq("0", "0.000e5");
        lt("0", "1e-10");
        lt("1e-10", "1");
        lt("1", "0x10");
        eq("0x10", "16");
        eq("1e3", "1000");
        eq("1000.0", "1e+3");
        lt("1e3", "1e4931");
        lt("1e4931", "1e5000");
        eq("1e5000", "inf");
        eq("Infinity", "INF");
        eq("1e-5000", "0");
        eq("1.5", "1.50000");
        lt("0.1", "0.10000000000000000001");
        // beyond a long double's 64 bits: equal, as in GNU
        eq("1.00000000000000000000001", "1.00000000000000000000002");
        lt("1.0000000000000000001", "1.0000000000000000002");
        eq("0x1p-16445", "3.6451995318824746025e-4951");
        lt("0x1p-16446", "0x1p-16445");
        eq("0x1.8", "1.5");
    }

    #[test]
    fn lengths() {
        assert_eq!(parse(b"  12abc", b'.').1, 4);
        assert_eq!(parse(b"1e", b'.').1, 1);
        assert_eq!(parse(b"1e+", b'.').1, 1);
        assert_eq!(parse(b"1e+5x", b'.').1, 4);
        assert_eq!(parse(b"0x", b'.').1, 1);
        assert_eq!(parse(b"0xg", b'.').1, 1);
        assert_eq!(parse(b"0x1p3", b'.').1, 5);
        assert_eq!(parse(b"nan(abc)x", b'.').1, 8);
        assert_eq!(parse(b"nan(ab", b'.').1, 3);
        assert_eq!(parse(b"infinit", b'.').1, 3);
        assert_eq!(parse(b".", b'.').1, 0);
        assert_eq!(parse(b"-.5", b'.').1, 3);
        assert_eq!(parse(b"x", b'.').0, GNum::Err);
        assert_eq!(parse(b"1,5", b',').1, 3);
    }
}
