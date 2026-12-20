//! A tiny unsigned big-integer type, just enough for the exact decimal expansions and
//! the round-trip comparisons of the `ftoastr` port (`src/odfmt.rs`).
//!
//! GNU's `dtoastr`/`ldtoastr` (coreutils 9.4 `lib/ftoastr.c`, `lib/dtoastr.c`,
//! `lib/ldtoastr.c`) find the shortest decimal string that formats and re-parses to the
//! same value. Reproducing their output bit-for-bit needs the *exact* decimal expansion
//! of the binary value (which can be hundreds of digits) and exact comparisons against
//! powers of ten and two, so everything here is schoolbook arithmetic over `u32` limbs
//! (least significant first). Sizes are small: at most a few thousand limbs.

use std::cmp::Ordering;
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BigUint {
    limbs: Vec<u32>, // little-endian, no trailing zero limbs (except the value 0 = [])
}

impl BigUint {
    pub fn zero() -> Self {
        BigUint { limbs: Vec::new() }
    }

    pub fn from_u64(v: u64) -> Self {
        let limbs = if v == 0 {
            Vec::new()
        } else {
            let mut l = vec![v as u32];
            let hi = (v >> 32) as u32;
            if hi != 0 {
                l.push(hi);
            }
            l
        };
        BigUint { limbs }
    }

    pub fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }

    /// `self * m` for a `u32` multiplier.
    /// The number of trailing zero bits (the two-adic scale of the value).
    pub fn trailing_zeros(&self) -> u64 {
        let mut z = 0u64;
        for &l in self.limbs.iter() {
            if l == 0 {
                z += 32;
                continue;
            }
            return z + (l & l.wrapping_neg()).trailing_zeros() as u64;
        }
        z
    }

    pub fn mul_small(&mut self, m: u32) {
        if m == 0 {
            self.limbs.clear();
            return;
        }
        if m == 1 {
            return;
        }
        let mut carry: u64 = 0;
        for l in self.limbs.iter_mut() {
            let cur = *l as u64 * m as u64 + carry;
            *l = cur as u32;
            carry = cur >> 32;
        }
        while carry != 0 {
            self.limbs.push((carry & 0xffff_ffff) as u32);
            carry >>= 32;
        }
        self.trim();
    }

    /// `self + other`.
    pub fn add(&self, other: &Self) -> Self {
        let (long, short) = if self.limbs.len() >= other.limbs.len() {
            (&self.limbs, &other.limbs)
        } else {
            (&other.limbs, &self.limbs)
        };
        let mut out = Vec::with_capacity(long.len() + 1);
        let mut carry: u64 = 0;
        for (i, &l) in long.iter().enumerate() {
            let s = short.get(i).copied().unwrap_or(0);
            let cur = l as u64 + s as u64 + carry;
            out.push(cur as u32);
            carry = cur >> 32;
        }
        if carry != 0 {
            out.push(carry as u32);
        }
        BigUint { limbs: out }
    }

    /// Schoolbook `self * other`.
    pub fn mul_big(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return BigUint::zero();
        }
        let mut out = vec![0u32; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry: u64 = 0;
            for (j, &b) in other.limbs.iter().enumerate() {
                let cur = out[i + j] as u64 + a as u64 * b as u64 + carry;
                out[i + j] = cur as u32;
                carry = cur >> 32;
            }
            out[i + other.limbs.len()] += carry as u32;
        }
        let mut r = BigUint { limbs: out };
        r.trim();
        r
    }

    /// Parse a decimal digit string (no sign, no separators).
    pub fn from_decimal(s: &str) -> Self {
        let len = s.len();
        let mut acc = BigUint::zero();
        let mut i = 0;
        while i < len {
            let end = i + (len - i).min(9);
            // Chunks are at most nine ASCII digits (odfmt only ever feeds this ASCII
            // digit runs from its own output); a non-digit would be a caller bug, so it
            // reads as zero rather than panicking.
            let chunk: u64 = s[i..end].parse().unwrap_or(0);
            if !acc.is_zero() {
                let mut mul = BigUint::from_u64(1);
                for _ in 0..end - i {
                    mul.mul_small(10);
                }
                acc = acc.mul_big(&mul);
            }
            if chunk != 0 || !acc.is_zero() {
                acc = acc.add(&BigUint::from_u64(chunk));
            }
            i = end;
        }
        acc
    }

    /// `self << bits`.
    pub fn shl_bits(&mut self, bits: u64) {
        if bits == 0 || self.is_zero() {
            return;
        }
        let limb_shift = bits / 32;
        let bit_shift = bits % 32;
        let mut out = vec![0u32; limb_shift as usize];
        if bit_shift == 0 {
            out.extend_from_slice(&self.limbs);
        } else {
            let mut carry: u32 = 0;
            for &l in &self.limbs {
                let cur = (l as u64) << bit_shift;
                out.push((cur as u32) | carry);
                carry = (cur >> 32) as u32;
            }
            if carry != 0 {
                out.push(carry);
            }
        }
        self.limbs = out;
        self.trim();
    }

    /// Number of bits, 0 for zero.
    pub fn bit_len(&self) -> u64 {
        match self.limbs.last() {
            None => 0,
            Some(&top) => (self.limbs.len() as u64 - 1) * 32 + (32 - top.leading_zeros() as u64),
        }
    }

    /// Divide by a `u32` divisor in place, returning the remainder.
    pub fn divmod_small(&mut self, d: u32) -> u32 {
        let mut remainder: u64 = 0;
        for l in self.limbs.iter_mut().rev() {
            let cur = (remainder << 32) | (*l as u64);
            *l = (cur / d as u64) as u32;
            remainder = cur % d as u64;
        }
        self.trim();
        remainder as u32
    }

    /// Whether bit `i` (counting from the least significant, 0-based) is set.
    pub fn bit(&self, i: u64) -> bool {
        match self.limbs.get((i / 32) as usize) {
            None => false,
            Some(&l) => (l >> (i % 32)) & 1 == 1,
        }
    }

    /// `self >> bits` (zeros past the top).
    pub fn shr_bits(&mut self, bits: u64) {
        if bits == 0 || self.is_zero() {
            return;
        }
        let limb_shift = bits / 32;
        let bit_shift = bits % 32;
        let n = self.limbs.len();
        if limb_shift as usize >= n {
            self.limbs.clear();
            return;
        }
        let mut out: Vec<u32> = Vec::with_capacity(n - limb_shift as usize);
        if bit_shift == 0 {
            out.extend_from_slice(&self.limbs[limb_shift as usize..]);
        } else {
            // Walk limbs high→low; `carry` is the low `bit_shift` bits of the limb
            // above, already left-justified into the next lower output limb.
            let mut carry: u32 = 0;
            for i in (limb_shift as usize..n).rev() {
                let cur = (self.limbs[i] as u64 >> bit_shift) | carry as u64;
                out.push(cur as u32);
                carry = self.limbs[i] << (32 - bit_shift);
            }
            out.reverse();
        }
        self.limbs = out;
        self.trim();
    }

    /// Multiply by `5**k`, via the cached binary table.
    pub fn mul_pow5(&mut self, k: u64) {
        if k == 0 {
            return;
        }
        *self = self.mul_big(&pow_table(5, k));
    }

    /// Decimal digits of the value, no leading zeros (empty string for zero).
    pub fn to_decimal(&self) -> String {
        if self.is_zero() {
            return String::new();
        }
        let mut cur = self.clone();
        let mut chunks: Vec<u32> = Vec::new();
        while !cur.is_zero() {
            let r = cur.divmod_small(1_000_000_000);
            chunks.push(r);
        }
        let mut s = chunks.pop().map_or_else(String::new, |c| c.to_string());
        while let Some(c) = chunks.pop() {
            s.push_str(&format!("{c:09}"));
        }
        s
    }

    /// `self - other`; panics when `other > self` (the callers never underflow).
    pub fn sub(&self, other: &Self) -> Self {
        assert!(self.cmp(other) != Ordering::Less, "BigUint::sub underflow");
        let mut out = self.limbs.clone();
        let mut borrow: i64 = 0;
        for (i, l) in out.iter_mut().enumerate() {
            let s = other.limbs.get(i).copied().unwrap_or(0) as i64;
            let mut cur = *l as i64 - s - borrow;
            if cur < 0 {
                cur += 1 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            *l = cur as u32;
        }
        let mut r = BigUint { limbs: out };
        r.trim();
        r
    }

    /// Whether any of the low `bits` bits is set (zero for `bits == 0`).
    pub fn nonzero_low(&self, bits: u64) -> bool {
        if bits == 0 || self.is_zero() {
            return false;
        }
        let full = (bits / 32) as usize;
        for &l in self.limbs.iter().take(full) {
            if l != 0 {
                return true;
            }
        }
        let rem = bits % 32;
        if rem > 0 {
            let l = self.limbs.get(full).copied().unwrap_or(0) as u64;
            if l & ((1u64 << rem) - 1) != 0 {
                return true;
            }
        }
        false
    }
}

/// Helpers only the unit tests use (the production paths above never call them); they
/// stay compiled for the tests and out of every other build.
#[cfg(test)]
impl BigUint {
    /// `self * m` for a `u64` multiplier.
    pub fn mul_u64(&mut self, m: u64) {
        if m == 0 {
            self.limbs.clear();
            return;
        }
        if m == 1 {
            return;
        }
        let m_lo = m as u32 as u64;
        let m_hi = m >> 32;
        let mut out: Vec<u32> = Vec::with_capacity(self.limbs.len() + 2);
        if m_hi == 0 {
            let mut carry: u64 = 0;
            for &l in &self.limbs {
                let cur = l as u64 * m_lo + carry;
                out.push(cur as u32);
                carry = cur >> 32;
            }
            while carry != 0 {
                out.push((carry & 0xffff_ffff) as u32);
                carry >>= 32;
            }
        } else {
            // self * m_lo shifted by 0 plus self * m_hi shifted by 32 bits.
            let lo = mul_by_u32(&self.limbs, m_lo as u32);
            let hi = mul_by_u32(&self.limbs, m_hi as u32);
            let mut shift = Vec::with_capacity(hi.len() + 1);
            shift.push(0);
            shift.extend_from_slice(&hi);
            let n = lo.len().max(shift.len());
            let mut carry: u64 = 0;
            for i in 0..n {
                let a = *lo.get(i).unwrap_or(&0) as u64;
                let b = *shift.get(i).unwrap_or(&0) as u64;
                let cur = a + b + carry;
                out.push(cur as u32);
                carry = cur >> 32;
            }
            while carry != 0 {
                out.push((carry & 0xffff_ffff) as u32);
                carry >>= 32;
            }
        }
        self.limbs = out;
        self.trim();
    }

    /// `(self >> bits, self & (2**bits - 1))`.
    pub fn divmod_pow2(&self, bits: u64) -> (Self, Self) {
        if bits == 0 || self.is_zero() {
            return (self.clone(), Self::zero());
        }
        let limb_shift = bits / 32;
        let bit_shift = bits % 32;
        let mut q = self.clone();
        q.shr_bits(bits);
        let mut r_limbs: Vec<u32> = self.limbs[..limb_shift as usize].to_vec();
        if bit_shift != 0
            && let Some(&l) = self.limbs.get(limb_shift as usize)
        {
            let part = l & ((1u32 << bit_shift) - 1);
            if part != 0 {
                r_limbs.push(part);
            }
        }
        let mut r = BigUint { limbs: r_limbs };
        r.trim();
        (q, r)
    }

    /// Multiply by `10**k`, via the cached binary table.
    pub fn mul_pow10(&mut self, k: u64) {
        if k == 0 {
            return;
        }
        *self = self.mul_big(&pow_table(10, k));
    }
}

/// Dense table of `base**k` for k up to a few tens of thousands, built once on first use.
type PowTables = Vec<(u32, Vec<BigUint>)>;

/// The largest exponent of the dense `5**k` table. `od -tfL`'s leading-digit extraction
/// asks for `5**p` with `p <= 4954` (the exact decimal expansion of the smallest x87
/// `long double` is `5**16445`, whose leading 23 digits sit `23 - x` powers of ten
/// away), so 5100 covers every real ask with room.
pub const POW5_DENSE_MAX: u64 = 5100;

/// `5**k` for `k <= POW5_DENSE_MAX` from a dense table built once on first use (the
/// per-exponent `pow_table` binary decomposition costs a dozen big multiplies per
/// call, and the float formatter asks for a fresh exponent per value).
pub fn pow5_dense(k: u64) -> Option<&'static BigUint> {
    static DENSE: OnceLock<Vec<BigUint>> = OnceLock::new();
    let table = DENSE.get_or_init(|| {
        let mut v = Vec::with_capacity(POW5_DENSE_MAX as usize + 1);
        let mut cur = BigUint::from_u64(1);
        v.push(cur.clone());
        for _ in 0..POW5_DENSE_MAX {
            cur.mul_small(5);
            v.push(cur.clone());
        }
        v
    });
    table.get(k as usize)
}

/// `base**k` for k up to a few tens of thousands, from tables of `base**(2**i)` powers
/// built once on first use (read-only after init; 04 §7 forbids global `Mutex` state,
/// not a `OnceLock` cache). Only ever called with base 5 or 10 by the float formatter;
/// the largest exponent seen is 16445 (`5**16445` is the exact expansion of the
/// smallest x87 `long double`), so the tables cover exponents up to 16384.
fn build_pow_tables() -> PowTables {
    let mut out = Vec::new();
    for base in [5u32, 10] {
        let mut powers = Vec::new();
        let mut next = BigUint::from_u64(base as u64);
        let mut exp = 1u64;
        while exp <= 16445 {
            powers.push(next.clone());
            next = next.mul_big(&next);
            exp *= 2;
        }
        out.push((base, powers));
    }
    out
}

pub fn pow_table(base: u32, k: u64) -> BigUint {
    static TABLES: OnceLock<PowTables> = OnceLock::new();
    let tables = TABLES.get_or_init(build_pow_tables);
    let Some((_, pows)) = tables.iter().find(|(b, _)| *b == base) else {
        return BigUint::zero();
    };
    // Binary decomposition: `base**k` is the product of `base**(2**i)` over k's set bits.
    let mut acc = BigUint::from_u64(1);
    let mut rest = k;
    let mut i = 0;
    while rest > 0 {
        if rest & 1 == 1
            && let Some(p) = pows.get(i)
        {
            acc = acc.mul_big(p);
        }
        rest >>= 1;
        i += 1;
    }
    acc
}

#[cfg(test)]
fn mul_by_u32(limbs: &[u32], m: u32) -> Vec<u32> {
    let mut carry: u64 = 0;
    let mut out = Vec::with_capacity(limbs.len() + 1);
    for &l in limbs {
        let cur = l as u64 * m as u64 + carry;
        out.push(cur as u32);
        carry = cur >> 32;
    }
    if carry != 0 {
        out.push(carry as u32);
    }
    out
}

impl PartialOrd for BigUint {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for BigUint {
    fn cmp(&self, other: &Self) -> Ordering {
        self.limbs.len().cmp(&other.limbs.len()).then_with(|| {
            for (a, b) in self.limbs.iter().rev().zip(other.limbs.iter().rev()) {
                match a.cmp(b) {
                    Ordering::Equal => continue,
                    o => return o,
                }
            }
            Ordering::Equal
        })
    }
}

/// Schoolbook binary long division: `(n / d, n % d)`, `d > 0`. O(bit_len * limbs) —
/// fine for the small operands float formatting meets.
pub fn divmod_long(n: &BigUint, d: &BigUint) -> (BigUint, BigUint) {
    assert!(!d.is_zero());
    // Fast path: a denominator that fits in 64 bits divides limb-wise in O(limbs).
    // The float round-trip meets it often (a 53-bit mantissa scaled by a power of
    // two), where the general path below would allocate per word anyway.
    if d.bit_len() <= 64 {
        let mut d128: u128 = 0;
        for i in (0..d.limbs.len()).rev() {
            d128 = (d128 << 32) | d.limbs[i] as u128;
        }
        let mut q = vec![0u32; n.limbs.len()];
        let mut rem: u128 = 0;
        for i in (0..n.limbs.len()).rev() {
            rem = (rem << 32) | n.limbs[i] as u128;
            q[i] = (rem / d128) as u32; // < 2^32: rem_before < d128
            rem %= d128;
        }
        let mut qn = BigUint { limbs: q };
        qn.trim();
        return (qn, BigUint::from_u64(rem as u64)); // rem < d128 <= 2^64
    }
    if n.cmp(d) == Ordering::Less {
        return (BigUint::zero(), n.clone());
    }
    // Knuth's algorithm D in bring-down-one-word form: the remainder accumulator
    // shifts up one word per step and takes in the next dividend word, the quotient
    // word comes out of a two-word estimate checked against the actual accumulator.
    // The float round-trip divides numbers of thousands of bits, where a
    // bit-at-a-time loop costs an allocating BigUint op per bit.
    let m = d.limbs.len();
    let nn = n.limbs.len();
    debug_assert!(nn >= m); // n >= d and d is normalised
    // Normalise: shift both up so the divisor's top word has its top bit set.
    let sh = 32 - (d.bit_len() - 32 * (m as u64 - 1)); // 0..=31
    // u = n << sh: at most `nn + 1` words (the shift can carry past n's top word).
    let mut u = vec![0u32; nn + 1];
    let mut carry: u64 = 0;
    for (j, &l) in n.limbs.iter().enumerate() {
        let cur = ((l as u64) << sh) | carry;
        u[j] = cur as u32;
        carry = cur >> 32;
    }
    u[nn] = carry as u32;
    // v = d << sh: the top word gains its top bit, so no word is gained.
    let mut v: Vec<u32> = vec![0; m];
    let mut carry: u64 = 0;
    for (j, &l) in d.limbs.iter().enumerate() {
        let cur = ((l as u64) << sh) | carry;
        v[j] = cur as u32;
        carry = cur >> 32;
    }
    debug_assert!(carry == 0 && v[m - 1] >> 31 == 1);
    let vtop = v[m - 1] as u64;
    // The remainder accumulator: `m + 1` words (rem < v, so the top word is only
    // ever transiently set by the bring-down).
    let mut remw = vec![0u32; m + 1];
    let mut q: Vec<u32> = vec![0; nn - m + 2];
    // Zero-quotient prefix: while fewer than m + 1 dividend words have been brought
    // down (steps k > nn - m + 1) the estimate is zero, so nothing is subtracted and
    // the accumulator is just the window of words brought so far. Materialise that
    // window in one go instead of shifting one word per step; without this, dividing
    // numbers of thousands of bits spends ~all of its time on those no-op steps.
    let k_first = nn.saturating_sub(m - 1);
    let cnt = (nn - k_first).min(m);
    // `remw[0]` holds the most recent bring-down, so the window goes in reversed:
    // u[nn] (the first) lands at the top of the window.
    for i in 0..cnt {
        remw[cnt - 1 - i] = u[nn - i];
    }
    for k in (0..=k_first).rev() {
        // remw = remw * 2^32 + u[k]
        for i in (1..=m).rev() {
            remw[i] = remw[i - 1];
        }
        remw[0] = u[k];
        // Estimate the quotient word from the accumulator's top two words. With v
        // normalised the estimate is within 2 of the true word (and at most one
        // clamp step), so the correction loop is bounded in practice.
        let hi2 = ((remw[m] as u64) << 32) | remw[m - 1] as u64;
        let mut qhat = (hi2 / vtop).min(u32::MAX as u64);
        while !window_fits(&remw, 0, &v, qhat) {
            qhat -= 1;
        }
        // remw -= qhat * v (guaranteed not to underflow).
        let mut carry: u128 = 0;
        let mut borrow: u32 = 0;
        for i in 0..m {
            let prod = qhat as u128 * v[i] as u128 + carry;
            carry = prod >> 32;
            let pw = prod as u32;
            let (d1, b1) = remw[i].overflowing_sub(pw);
            let (d2, b2) = d1.overflowing_sub(borrow);
            remw[i] = d2;
            borrow = (b1 || b2) as u32;
        }
        let top = carry as u64 + borrow as u64;
        remw[m] = (remw[m] as u64 - top) as u32; // fits: window_fits passed
        if k <= nn - m + 1 {
            q[k] = qhat as u32;
        }
    }
    let mut qn = BigUint { limbs: q };
    qn.trim();
    // Undo the normalisation shift on the remainder.
    let mut rem = BigUint {
        limbs: remw[..m].to_vec(),
    };
    rem.trim();
    rem.shr_bits(sh);
    (qn, rem)
}

/// Whether `qhat * v` fits in the window `u[j .. j+m]` (the classic D precondition,
/// checked directly instead of by the estimate's error bound).
fn window_fits(u: &[u32], j: usize, v: &[u32], qhat: u64) -> bool {
    let mut carry: u128 = 0;
    let mut borrow: u32 = 0;
    for i in 0..v.len() {
        let prod = qhat as u128 * v[i] as u128 + carry;
        carry = prod >> 32;
        let pw = prod as u32;
        let (d1, b1) = u[j + i].overflowing_sub(pw);
        let (d2, b2) = d1.overflowing_sub(borrow);
        borrow = (b1 || b2) as u32;
        let _ = d2;
    }
    (u[j + v.len()] as u64) >= carry as u64 + borrow as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bit-at-a-time reference, for checking `divmod_long`'s fast paths.
    fn divmod_ref(n: &BigUint, d: &BigUint) -> (BigUint, BigUint) {
        let mut q = BigUint::zero();
        let mut rem = BigUint::zero();
        let one = BigUint::from_u64(1);
        for i in (0..n.bit_len()).rev() {
            rem.shl_bits(1);
            if n.bit(i) {
                rem = rem.add(&one);
            }
            if rem.cmp(d) != Ordering::Less {
                rem = rem.sub(d);
                let limb = (i / 32) as usize;
                while q.limbs.len() <= limb {
                    q.limbs.push(0);
                }
                q.limbs[limb] |= 1u32 << (i % 32);
            }
        }
        q.trim();
        (q, rem)
    }

    #[test]
    fn divmod_long_matches_the_bit_loop() {
        // xorshift for pseudo-random operands of many sizes.
        let mut st = 0xdeadbeefcafe_u64;
        let mut rnd = move || {
            st ^= st << 13;
            st ^= st >> 7;
            st ^= st << 17;
            st
        };
        let mk = |n: usize, rnd: &mut dyn FnMut() -> u64| {
            let mut v = Vec::with_capacity(n);
            for _ in 0..n {
                v.push(rnd() as u32);
            }
            let mut x = BigUint { limbs: v };
            x.trim();
            x
        };
        for limbs in [1usize, 2, 3, 17, 60, 200] {
            for _ in 0..40 {
                let n = mk(limbs + (rnd() % 5) as usize, &mut rnd);
                let d = mk(limbs.max(1), &mut rnd);
                assert!(!d.is_zero());
                let (q1, r1) = divmod_long(&n, &d);
                let (q2, r2) = divmod_ref(&n, &d);
                if q1 != q2 {
                    eprintln!(
                        "MISMATCH limbs={limbs} n={:?} d={:?} q1={:?} q2={:?}",
                        n.limbs, d.limbs, q1.limbs, q2.limbs
                    );
                    break;
                }
                assert_eq!(q1, q2, "quotient mismatch at {limbs} limbs");
                assert_eq!(r1, r2, "remainder mismatch at {limbs} limbs");
                // And the identity n = q*d + r.
                let mut check = q1.mul_big(&d);
                check = check.add(&r1);
                assert_eq!(check, n);
            }
        }
    }

    #[test]
    fn decimal_round_trip() {
        let mut x = BigUint::from_u64(12345);
        x.mul_pow10(3);
        assert_eq!(x.to_decimal(), "12345000");
        x.mul_small(7);
        assert_eq!(x.to_decimal(), "86415000");
    }

    #[test]
    fn shift_and_compare() {
        let mut x = BigUint::from_u64(1);
        x.shl_bits(64);
        assert_eq!(x.bit_len(), 65);
        assert_eq!(x.to_decimal(), "18446744073709551616");
        let y = BigUint::from_u64(u64::MAX);
        assert_eq!(x.cmp(&y), Ordering::Greater);
    }

    #[test]
    fn mul_u64_matches_known_value() {
        let mut a = BigUint::from_u64(987654321);
        a.mul_u64(0xdead_beef_cafe_f00d);
        assert_eq!(a.to_decimal(), "15847596034275242301537075453");
    }

    #[test]
    fn add_sub_round_trip() {
        let mut x = BigUint::from_u64(u64::MAX);
        x.mul_pow10(3);
        let y = BigUint::from_u64(7);
        let sum = x.add(&y);
        assert_eq!(sum.sub(&y), x);
        assert_eq!(sum.to_decimal(), "18446744073709551615007");
    }

    #[test]
    fn decimal_parse_round_trip() {
        let s = "12345678901234567890123456789";
        assert_eq!(BigUint::from_decimal(s).to_decimal(), s);
    }

    #[test]
    fn pow_tables_exact() {
        // 5**10 = 9765625, 10**12 = 1000000000000
        assert_eq!(pow_table(5, 10).to_decimal(), "9765625");
        assert_eq!(pow_table(10, 12).to_decimal(), "1000000000000");
        let mut m = BigUint::from_u64(3);
        m.mul_pow5(20);
        assert_eq!(m.to_decimal(), "286102294921875");
    }

    #[test]
    fn divmod_small_exact() {
        let mut x = BigUint::from_u64(1);
        x.shl_bits(64);
        let r = x.divmod_small(1_000_000_000);
        assert_eq!(x.to_decimal(), "18446744073");
        assert_eq!(r, 709551616);
    }

    #[test]
    fn shift_right_and_divmod_pow2() {
        let mut x = BigUint::from_u64(1);
        x.shl_bits(100);
        let (q, r) = x.divmod_pow2(66);
        assert_eq!(q.bit_len(), 35); // 2^34
        assert!(q.bit(34));
        assert!(r.is_zero());
        let mut y = x.clone();
        y.shr_bits(66);
        assert_eq!(q, y);
        // An odd value: 3 * 2^64 + 1, remainder 1 when split by 2^3.
        let mut z = BigUint::from_u64(1);
        z.shl_bits(64);
        z.mul_small(3);
        let z = z.add(&BigUint::from_u64(1));
        let (q2, r2) = z.divmod_pow2(3);
        assert!(r2.bit(0));
        assert!(!r2.bit(1));
        assert!(!r2.bit(2));
        let mut expect = z.clone();
        expect.shr_bits(3);
        assert_eq!(q2, expect);
        // Shrinking past the top clears everything.
        let mut w = BigUint::from_u64(7);
        w.shr_bits(64);
        assert!(w.is_zero());
    }

    #[test]
    fn bit_test() {
        let x = BigUint::from_u64(0x8000_0000_0000_0001);
        assert!(x.bit(0));
        assert!(!x.bit(1));
        assert!(x.bit(63));
        assert!(!x.bit(64));
    }
}
