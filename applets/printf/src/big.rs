//! A small unsigned bignum: base-2^32 limbs, enough to convert an x87 `long double`
//! (a 64-bit significand with an exponent range of ±16449) to and from exact decimal.
//!
//! Fresh code: the values here are far smaller than what a general bignum crate handles,
//! and an applet may not add dependencies (04 §1, spec card §11). See UPSTREAM.md.

use std::cmp::Ordering;

const LIMB_BITS: usize = 32;
const LIMB: u64 = 1 << LIMB_BITS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Big {
    /// Little-endian limbs, always normalized (no leading zero limb).
    l: Vec<u32>,
}

impl Big {
    pub fn zero() -> Big {
        Big { l: Vec::new() }
    }

    pub fn one() -> Big {
        Big { l: vec![1] }
    }

    pub fn is_one(&self) -> bool {
        self.l.as_slice() == [1]
    }

    /// `self % 2^n`: the low `n` bits.
    pub fn low_bits(&self, n: usize) -> Big {
        let (limbs, bits) = (n / LIMB_BITS, n % LIMB_BITS);
        // With `bits == 0` the whole answer is `limbs` limbs: taking one more keeps a
        // limb that belongs above the cut, and a caller comparing a rounding remainder
        // then sees a value 2^32 times too large.
        let take = if bits > 0 { limbs + 1 } else { limbs };
        let mut l = self.l.iter().take(take).copied().collect::<Vec<u32>>();
        if let Some(last) = l.last_mut()
            && bits > 0
        {
            *last &= (1u32 << bits) - 1;
        }
        let mut r = Big { l };
        r.trim();
        r
    }

    /// Schoolbook multiplication.
    pub fn mul(&self, o: &Big) -> Big {
        if self.is_zero() || o.is_zero() {
            return Big::zero();
        }
        let mut l = vec![0u32; self.l.len() + o.l.len()];
        for (i, a) in self.l.iter().enumerate() {
            let mut carry = 0u64;
            for (j, b) in o.l.iter().enumerate() {
                let cur = l[i + j] as u64 + (*a as u64) * (*b as u64) + carry;
                l[i + j] = cur as u32;
                carry = cur >> LIMB_BITS;
            }
            let mut k = i + o.l.len();
            while carry != 0 {
                let cur = l[k] as u64 + carry;
                l[k] = cur as u32;
                carry = cur >> LIMB_BITS;
                k += 1;
            }
        }
        let mut r = Big { l };
        r.trim();
        r
    }

    pub fn from_u128(v: u128) -> Big {
        let mut l = Vec::new();
        let mut x = v;
        while x != 0 {
            l.push(x as u32);
            x >>= 32;
        }
        Big { l }
    }

    pub fn is_zero(&self) -> bool {
        self.l.is_empty()
    }

    pub fn bitlen(&self) -> usize {
        match self.l.last() {
            None => 0,
            Some(&top) => (self.l.len() - 1) * LIMB_BITS + (32 - top.leading_zeros() as usize),
        }
    }

    pub fn bit(&self, i: usize) -> bool {
        let (w, b) = (i / LIMB_BITS, i % LIMB_BITS);
        self.l.get(w).is_some_and(|x| x >> b & 1 == 1)
    }

    fn set_bit(&mut self, i: usize) {
        let (w, b) = (i / LIMB_BITS, i % LIMB_BITS);
        while self.l.len() <= w {
            self.l.push(0);
        }
        self.l[w] |= 1 << b;
        debug_assert!(self.l.last() != Some(&0));
    }

    fn trim(&mut self) {
        while self.l.last() == Some(&0) {
            self.l.pop();
        }
    }

    pub fn mul_small(&mut self, m: u32) {
        if m == 0 {
            self.l.clear();
            return;
        }
        let mut carry = 0u64;
        for x in &mut self.l {
            let p = (*x as u64) * (m as u64) + carry;
            *x = p as u32;
            carry = p >> LIMB_BITS;
        }
        while carry != 0 {
            self.l.push(carry as u32);
            carry >>= LIMB_BITS;
        }
    }

    pub fn add_small(&mut self, v: u32) {
        let mut carry = v as u64;
        let mut i = 0;
        while carry != 0 {
            if i == self.l.len() {
                self.l.push(0);
            }
            let s = (self.l[i] as u64) + carry;
            self.l[i] = s as u32;
            carry = s >> LIMB_BITS;
            i += 1;
        }
    }

    /// `self += other`. `other` may be the same size or smaller.
    pub fn add(&mut self, o: &Big) {
        if o.l.len() > self.l.len() {
            self.l.resize(o.l.len(), 0);
        }
        let mut carry = 0u64;
        for (i, x) in o.l.iter().enumerate() {
            let s = (self.l[i] as u64) + (*x as u64) + carry;
            self.l[i] = s as u32;
            carry = s >> LIMB_BITS;
        }
        let mut i = o.l.len();
        while carry != 0 {
            if i == self.l.len() {
                self.l.push(0);
            }
            let s = (self.l[i] as u64) + carry;
            self.l[i] = s as u32;
            carry = s >> LIMB_BITS;
            i += 1;
        }
        self.trim();
    }

    /// `self -= o`; requires `self >= o`.
    pub fn sub(&mut self, o: &Big) {
        debug_assert!(self.cmp(o) != Ordering::Less);
        let mut borrow = 0i64;
        for (i, x) in o.l.iter().enumerate() {
            let d = (self.l[i] as i64) - (*x as i64) - borrow;
            if d < 0 {
                self.l[i] = (d + LIMB as i64) as u32;
                borrow = 1;
            } else {
                self.l[i] = d as u32;
                borrow = 0;
            }
        }
        let mut i = o.l.len();
        while borrow != 0 {
            let d = (self.l[i] as i64) - borrow;
            if d < 0 {
                self.l[i] = (d + LIMB as i64) as u32;
            } else {
                self.l[i] = d as u32;
                borrow = 0;
            }
            i += 1;
        }
        self.trim();
    }

    pub fn shl(&mut self, n: usize) {
        if self.is_zero() || n == 0 {
            return;
        }
        let (limbs, bits) = (n / LIMB_BITS, n % LIMB_BITS);
        if limbs > 0 {
            // little-endian limbs: a left shift by whole limbs inserts zeros at the bottom
            let mut shifted = vec![0u32; limbs];
            shifted.append(&mut self.l);
            self.l = shifted;
        }
        if bits > 0 {
            let mut carry = 0u32;
            for x in &mut self.l {
                let nx = (u64::from(*x) << bits) | u64::from(carry);
                *x = nx as u32;
                carry = (nx >> LIMB_BITS) as u32;
            }
            if carry != 0 {
                self.l.push(carry);
            }
        }
        self.trim();
    }

    /// `self >> n` and whether any shifted-out bit was set (the sticky bit).
    pub fn shr_sticky(&self, n: usize) -> (Big, bool) {
        let (limbs, bits) = (n / LIMB_BITS, n % LIMB_BITS);
        if limbs >= self.l.len() {
            let sticky = self.l.iter().any(|x| *x != 0);
            return (Big::zero(), sticky);
        }
        let mut l: Vec<u32> = self.l[limbs..].to_vec();
        let mut sticky = self.l[..limbs].iter().any(|x| *x != 0);
        if bits > 0 {
            // only the low `bits` of the bottom surviving limb fall out; the rest move
            // down from the limb above
            if !l.is_empty() && l[0] & ((1u32 << bits) - 1) != 0 {
                sticky = true;
            }
            for i in 0..l.len() {
                let hi = if i + 1 < l.len() { l[i + 1] } else { 0 };
                l[i] = l[i] >> bits | (hi << (LIMB_BITS - bits));
            }
        }
        let mut r = Big { l };
        r.trim();
        (r, sticky)
    }

    /// `self / d` in place, returning the remainder.
    pub fn div_small(&mut self, d: u32) -> u32 {
        let mut rem = 0u64;
        for x in self.l.iter_mut().rev() {
            let cur = (rem << LIMB_BITS) | (*x as u64);
            *x = (cur / d as u64) as u32;
            rem = cur % d as u64;
        }
        self.trim();
        rem as u32
    }

    pub fn cmp(&self, o: &Big) -> Ordering {
        self.l.len().cmp(&o.l.len()).then_with(|| {
            for i in (0..self.l.len()).rev() {
                match self.l[i].cmp(&o.l[i]) {
                    Ordering::Equal => {}
                    x => return x,
                }
            }
            Ordering::Equal
        })
    }

    /// The decimal digits of `self`, most significant first (no leading zeros; `"0"` for
    /// zero). Repeated division by 10^9 keeps this to one pass over the limbs per chunk.
    pub fn decimal(&self) -> Vec<u8> {
        if self.is_zero() {
            return b"0".to_vec();
        }
        let mut v = self.clone();
        let mut chunks: Vec<u32> = Vec::new();
        while !v.is_zero() {
            chunks.push(v.div_small(1_000_000_000));
        }
        let mut out = Vec::with_capacity(chunks.len() * 9 + 1);
        for (i, c) in chunks.iter().rev().enumerate() {
            if i == 0 {
                out.extend(format!("{c}").into_bytes());
            } else {
                out.extend(format!("{c:09}").into_bytes());
            }
        }
        out
    }
}

/// The value of `b` as a `u128`, taking the low 128 bits.
pub fn to_u128(b: &Big) -> u128 {
    let mut v = 0u128;
    for (i, l) in b.l.iter().enumerate().take(4) {
        v |= u128::from(*l) << (32 * i);
    }
    v
}

/// `5^k`, by repeated multiplication (k ≤ ~5100 for a value inside the long-double range).
pub fn pow5(k: usize) -> Big {
    let mut p = Big::from_u128(1);
    for _ in 0..k {
        p.mul_small(5);
    }
    p
}

/// Exact division: `(quotient, remainder)` of `v / d`, by schoolbook long division in
/// base 2. Only used for a numeric argument whose decimal exponent is negative, where the
/// divisor is a power of 5; both are bounded by the long-double range (see above).
pub fn divmod(v: &Big, d: &Big) -> (Big, Big) {
    assert!(!d.is_zero(), "division by zero");
    if v.cmp(d) == Ordering::Less {
        return (Big::zero(), v.clone());
    }
    let mut q = Big::zero();
    let mut r = Big::zero();
    for i in (0..v.bitlen()).rev() {
        r.shl(1);
        if v.bit(i) {
            r.set_bit(0);
        }
        if r.cmp(d) != Ordering::Less {
            r.sub(d);
            q.set_bit(i);
        }
    }
    (q, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(v: u128) -> Big {
        Big::from_u128(v)
    }

    fn dec(v: u128) -> Vec<u8> {
        b(v).decimal()
    }

    #[test]
    fn decimal_roundtrip() {
        assert_eq!(dec(0), b"0");
        assert_eq!(dec(1), b"1");
        assert_eq!(dec(1234567890123u128), b"1234567890123");
        let mut v = b(1);
        v.shl(200); // 2^200
        assert_eq!(
            v.decimal(),
            b"1606938044258990275541962092341162602522202993782792835301376"
        );
    }

    #[test]
    fn shifts_and_bits() {
        let mut v = b(0x1234_5678_9abc_def0);
        v.shl(70);
        assert_eq!(v.bitlen(), 61 + 70, "0x1.2345… has 61 bits");
        // the original value's lowest set bit was 4, so after the shift it is 74
        assert!(v.bit(74) && !v.bit(73));
        let (back, sticky) = v.shr_sticky(70);
        assert_eq!(back, b(0x1234_5678_9abc_def0));
        assert!(!sticky);
        // the low 74 bits are zero (the original's lowest set bit was 4)
        let (kept, sticky) = v.shr_sticky(74);
        assert!(!sticky, "nothing nonzero fell out");
        assert_eq!(kept, b(0x1234_5678_9abc_def0u128 >> 4));
        let (dropped, sticky) = v.shr_sticky(75);
        assert!(sticky, "now bit 74 falls out");
        assert_eq!(dropped, b(0x1234_5678_9abc_def0u128 >> 5));
        let (z, sticky) = b(7).shr_sticky(8);
        assert_eq!((z, sticky), (Big::zero(), true));
    }

    #[test]
    fn low_bits_cuts_at_the_bit_count() {
        // the case that decides a rounding decision: a cut at a whole limb must not keep
        // the limb above it (`round_shift` compares 2·low against 2^drop)
        let v = b(0x0011_2233_4455_6677_8899_aabb_ccdd_eeff);
        assert_eq!(v.low_bits(0), Big::zero());
        assert_eq!(v.low_bits(32), b(0xccdd_eeff));
        assert_eq!(v.low_bits(36), b(0xbccd_deeff));
        assert_eq!(v.low_bits(64), b(0x8899_aabb_ccdd_eeff));
        assert_eq!(v.low_bits(96), b(0x4455_6677_8899_aabb_ccdd_eeff));
        assert_eq!(v.low_bits(128), v);
        // and the same cut on a value wider than a u128
        let mut w = v.clone();
        w.shl(64);
        assert_eq!(w.low_bits(64), Big::zero());
        assert_eq!(w.low_bits(96), b(0xccdd_eeff_u128 << 64));
    }

    #[test]
    fn mul_add_cmp_sub() {
        let mut v = b(1);
        for _ in 0..40 {
            v.mul_small(5);
        }
        assert_eq!(v, pow5(40));
        let mut w = v.clone();
        w.add_small(3);
        assert_eq!(w.cmp(&v), Ordering::Greater);
        w.sub(&v);
        assert_eq!(w, b(3));
        // subtracting with a borrow that propagates past the end of `o`
        let mut x = b(1u128 << 64);
        x.sub(&b(1));
        assert_eq!(x, b((1u128 << 64) - 1));
    }

    #[test]
    fn divmod_small() {
        let (q, r) = divmod(&b(1_000_000), &b(7));
        assert_eq!(
            (q.decimal(), r.decimal()),
            (b"142857".to_vec(), b"1".to_vec())
        );
        let (q, r) = divmod(&b(49), &b(7));
        assert_eq!((q.decimal(), r.decimal()), (b"7".to_vec(), b"0".to_vec()));
        let (q, r) = divmod(&b(6), &b(7));
        assert_eq!((q.decimal(), r.decimal()), (b"0".to_vec(), b"6".to_vec()));
        // 10^25 / 5^25 = 2^25, exactly
        let p = pow5(25);
        let v = {
            let mut t = b(1);
            for _ in 0..25 {
                t.mul_small(10);
            }
            t
        };
        let (q, r) = divmod(&v, &p);
        assert_eq!((q.bitlen(), r.is_zero()), (26, true));
        assert_eq!(q, b(1u128 << 25));
    }

    #[test]
    fn div_small_is_exact() {
        let mut v = b(1_000_000_000_000_000_000u128);
        let r = v.div_small(1_000_000_000);
        assert_eq!((v.decimal(), r), (b"1000000000".to_vec(), 0));
    }
}
