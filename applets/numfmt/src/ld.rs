// Derived from GNU coreutils 9.4 src/numfmt.c, Copyright (C) Free Software
// Foundation, Inc., GPL-3.0-or-later.
//! An emulation of x87 80-bit `long double` (64-bit significand, round-to-nearest-even).
//!
//! GNU computes `numfmt` in C `long double` (`src/numfmt.c`: every value is a
//! `long double`, the arithmetic is `*`, `/`, `+`, `-` on it, and the printing goes
//! through `%Lf`). On the reference platform that is the x87 extended format: a
//! 64-bit significand with an explicit integer bit and an unbiased exponent, with
//! every operation rounded to nearest, ties to even. `f64` (53-bit) does not
//! reproduce it: 19-digit integers must print back exactly
//! (`--format=%.0f 9999999999999999999` is unchanged), while rounding boundaries
//! follow binary drift (`--to=si 4.5` prints `4`). Exact decimal arithmetic does
//! not either: values near a power of the base sit off the decimal grid.
//!
//! This module models that format directly:
//!
//! * a value is `(-1)^neg * mant * 2^exp` with `mant` a `u128` in `[2^63, 2^64)`
//!   (or zero), i.e. the x87 significand including its explicit integer bit;
//! * every operation rounds the exact result to that 64-bit significand, ties to
//!   even — one rounding per operation, as the x87 does;
//! * [`trunc_i64`], [`simple_round`], [`expld`] and [`powerld`] mirror the "EXTREMELY
//!   limited" helpers of `src/numfmt.c` (they assume values fit in `intmax_t`,
//!   which holds for every value `numfmt` rounds; out-of-domain values are clamped
//!   rather than trapping, where C would have undefined behaviour).
//!
//! The helpers are written the way the C code is written (same sequence of
//! operations, same truncations) so that the two agree bit for bit, including the
//! sign effects of `-0`: GNU's `simple_round` turns a parsed `-0` into `+0`
//! (`numfmt -- -0` prints `0`), while `%.0Lf` of `-0.4` still prints `-0`
//! (`numfmt --to=si -- -0.4`).

/// The number of significand bits of the emulated format (x87: 64, explicit bit).
const MANT_BITS: u32 = 64;

/// `2^63` as an [`Ld`] — the value `INTMAX_MAX` rounds to in `long double`.
const TWO_POW_63: Ld = Ld {
    neg: false,
    mant: 1u128 << 63,
    exp: 0,
};

/// A `long double` value: `(-1)^neg * mant * 2^exp`, `mant` zero or in
/// `[2^63, 2^64)`.
#[derive(Clone, Copy, Debug)]
pub struct Ld {
    pub neg: bool,
    pub mant: u128,
    pub exp: i32,
}

impl PartialEq for Ld {
    fn eq(&self, other: &Self) -> bool {
        self.mant == other.mant && self.exp == other.exp && self.neg == other.neg
    }
}

impl Ld {
    /// Positive zero.
    pub const ZERO: Ld = Ld {
        neg: false,
        mant: 0,
        exp: 0,
    };

    /// One, as `long double`.
    pub const ONE: Ld = Ld {
        neg: false,
        mant: 1u128 << 63,
        exp: -63,
    };

    pub fn is_zero(&self) -> bool {
        self.mant == 0
    }

    /// Build a normalized value from an exact significand and exponent.
    fn from_parts(neg: bool, mut mant: u128, mut exp: i32) -> Ld {
        while mant != 0 && mant < (1u128 << 63) {
            mant <<= 1;
            exp -= 1;
        }
        debug_assert!(mant == 0 || mant >= (1u128 << 63));
        Ld { neg, mant, exp }
    }

    pub fn from_i64(v: i64) -> Ld {
        if v == 0 {
            return Ld::ZERO;
        }
        // One shift by the exact normalizing amount (G10: `from_parts` shifts one
        // bit at a time, ~50 iterations per converted integer).
        let u = v.unsigned_abs();
        let lz = u.leading_zeros();
        Ld {
            neg: v < 0,
            mant: u128::from(u) << lz,
            exp: -(lz as i32),
        }
    }

    pub fn from_u64(v: u64) -> Ld {
        if v == 0 {
            return Ld::ZERO;
        }
        let lz = v.leading_zeros();
        Ld {
            neg: false,
            mant: u128::from(v) << lz,
            exp: -(lz as i32),
        }
    }

    /// `a * b`, one rounding (x87 FMUL).
    pub fn mul(&self, other: &Ld) -> Ld {
        if self.is_zero() || other.is_zero() {
            return Ld::ZERO;
        }
        // x1.0: FMUL by one is the identity, bit for bit (G10: `--to` scaling
        // multiplies by `powerld(10, 0)` on every line).
        if other.exp == -63 && other.mant == (1u128 << 63) && !other.neg {
            return *self;
        }
        let p = self.mant * other.mant; // < 2^128
        let mut exp = self.exp + other.exp;
        let m = reduce64(p, &mut exp);
        Ld::from_parts(self.neg != other.neg, m, exp)
    }

    /// `a / b`, one rounding (x87 FDIV). `b` must not be zero.
    pub fn div(&self, other: &Ld) -> Ld {
        debug_assert!(!other.is_zero());
        if self.is_zero() {
            return Ld::ZERO;
        }
        // Division by an exact power of two (`other.mant == 2^63`, so the value is
        // 2^(other.exp + 63)): FDIV only adjusts the exponent, which never rounds and
        // is bit-identical to the general path (G10: `expld` by 1024 and the
        // `powerld(10, 0)` round trip divide on every line; the 128-bit divides were
        // most of the run).
        if other.mant == (1u128 << 63) {
            return Ld {
                neg: self.neg != other.neg,
                mant: self.mant,
                exp: self.exp - (other.exp + 63),
            };
        }
        let bm = other.mant;
        // Scale the numerator by 2^64: the ratio of two [2^63, 2^64) significands is
        // in (0.5, 2), so the quotient lands in (2^63, 2^65) and rounding can happen
        // at the final 64-bit scale (a << 63 would round at a 63-bit scale and then
        // shift left — a second rounding, which flips ties like 555/1000 the wrong
        // way). One rounding per operation, as the x87 does.
        let t = self.mant << 64;
        let q = t / bm;
        let rem = t % bm;
        let mut exp = self.exp - other.exp - 64;
        let mut m;
        if q >= 1u128 << 64 {
            // Halve to get back into [2^63, 2^64), rounding the two dropped
            // remainders (the low quotient bit and rem) together, ties to even.
            let h = q >> 1;
            let rest = (q & 1) * bm + rem; // in 2^-1 units of bm
            m = if rest > bm || (rest == bm && (h & 1) == 1) {
                h + 1
            } else {
                h
            };
            exp += 1;
        } else {
            m = q;
            // Round the quotient, ties to even: compare rem*2 with bm.
            if rem * 2 > bm || (rem * 2 == bm && (m & 1) == 1) {
                m += 1;
            }
        }
        let m = if m >= 1u128 << 64 {
            // The rounding carried to exactly 2^64; halving is exact.
            exp += 1;
            m >> 1
        } else {
            m
        };
        Ld::from_parts(self.neg != other.neg, m, exp)
    }

    /// `a + b`, one rounding (x87 FADD).
    pub fn add(&self, other: &Ld) -> Ld {
        self.add_or_sub(other, false)
    }

    /// `a - b`, one rounding (x87 FSUB).
    pub fn sub(&self, other: &Ld) -> Ld {
        self.add_or_sub(other, true)
    }

    /// Sum/difference with the sign of `other` flipped when `sub`.
    fn add_or_sub(&self, other: &Ld, sub: bool) -> Ld {
        let other_neg = other.neg != sub;
        if self.is_zero() && other.is_zero() {
            // round-nearest: (+0) + (-0) is +0; (-0) - (-0) is +0.
            return Ld {
                neg: !sub && self.neg && other.neg,
                mant: 0,
                exp: 0,
            };
        }
        if self.is_zero() {
            return Ld {
                neg: other_neg,
                ..*other
            };
        }
        if other.is_zero() {
            return *self;
        }

        // Operands at a common exponent. The one with the larger exponent is `hi`.
        let (hi_mant, hi_exp, hi_neg, lo_mant, lo_exp, lo_neg) = if self.exp >= other.exp {
            (
                self.mant, self.exp, self.neg, other.mant, other.exp, other_neg,
            )
        } else {
            (
                other.mant, other.exp, other_neg, self.mant, self.exp, self.neg,
            )
        };
        let diff = (hi_exp - lo_exp) as u32;
        if diff >= 65 {
            // The smaller operand is strictly below half an ulp of the larger (its
            // significand is below 2^64), so the exact sum cannot reach the
            // rounding boundary: the result is `hi`.
            return Ld {
                neg: hi_neg,
                mant: hi_mant,
                exp: hi_exp,
            };
        }

        // Align at the smaller exponent: value = T * 2^lo_exp.
        let hm = hi_mant << diff; // < 2^128 (hi_mant < 2^64, diff <= 64)
        let (t, neg) = if hi_neg == lo_neg {
            (hm + lo_mant, hi_neg) // <= 2^128 - 1: no overflow
        } else if hm >= lo_mant {
            (hm - lo_mant, hi_neg)
        } else {
            (lo_mant - hm, lo_neg)
        };
        if t == 0 {
            // x - x is +0 under round-nearest.
            return Ld::ZERO;
        }
        let mut exp = lo_exp;
        let m = reduce64(t, &mut exp);
        Ld::from_parts(neg, m, exp)
    }

    /// Negate (x87 FCHS).
    pub fn neg(&self) -> Ld {
        Ld {
            neg: !self.neg,
            ..*self
        }
    }

    /// Absolute value (GNU's `absld`).
    pub fn abs(&self) -> Ld {
        Ld {
            neg: false,
            ..*self
        }
    }

    /// `val < 0` as C orders it: negative, or negative zero.
    pub fn is_negative(&self) -> bool {
        self.neg
    }

    /// Truncate toward zero to an integer (a C cast `long double` -> `intmax_t`).
    /// Values of magnitude >= 2^63 are outside the domain the C helpers assume
    /// (undefined behaviour there); they are clamped rather than trap.
    pub fn trunc_i64(&self) -> i64 {
        if self.is_zero() {
            return 0;
        }
        if self.exp >= 0 {
            // value >= 2^63: outside the assumed domain.
            return if self.neg { i64::MIN } else { i64::MAX };
        }
        let shift = (-self.exp) as u32;
        if shift >= 128 {
            return 0;
        }
        let v = self.mant >> shift;
        let r = if v >= 1u128 << 63 {
            ((1i128 << 63) - 1) as i64
        } else {
            v as i64
        };
        if self.neg { -r } else { r }
    }

    /// `|self| >= base` for finite values and `base > 1` (used by [`expld`]).
    fn ge_base(&self, base: &Ld) -> bool {
        // |self| >= base  <=>  self.mant * 2^self.exp >= base.mant * 2^base.exp.
        if self.exp >= base.exp {
            let diff = (self.exp - base.exp) as u32;
            if diff >= 64 {
                return true;
            }
            (self.mant << diff) >= base.mant
        } else {
            let diff = (base.exp - self.exp) as u32;
            if diff >= 64 {
                return false;
            }
            self.mant >= (base.mant << diff)
        }
    }
}

/// Number of bits in `p` (0 for 0).
fn bit_length(p: u128) -> u32 {
    128 - p.leading_zeros()
}

/// Round an exact integer `p` down to a 64-bit significand, ties to even, adding
/// the shift to `*exp`. The result is in `[2^63, 2^64]` (a possible `2^64` carry
/// is halved exactly); callers renormalize through [`Ld::from_parts`].
fn reduce64(p: u128, exp: &mut i32) -> u128 {
    let bl = bit_length(p);
    if bl <= MANT_BITS {
        return p;
    }
    let shift = bl - MANT_BITS;
    *exp += shift as i32;
    let q = p >> shift;
    let rem = p & ((1u128 << shift) - 1);
    let half = 1u128 << (shift - 1);
    let mut m = q;
    if rem > half || (rem == half && (m & 1) == 1) {
        m += 1;
    }
    if m >= (1u128 << 64) {
        // Carry out of 64 bits: halving is exact.
        m >>= 1;
        *exp += 1;
    }
    m
}

/// `a < b` as C orders `long double` values (sign, then magnitude).
pub fn ld_lt(a: &Ld, b: &Ld) -> bool {
    if a.is_zero() && b.is_zero() {
        return false;
    }
    if a.is_zero() {
        return !b.neg; // 0 < b  <=>  b is positive
    }
    if b.is_zero() {
        return a.neg; // a < 0  <=>  a is negative
    }
    if a.neg != b.neg {
        return a.neg;
    }
    // Same sign: compare magnitudes (larger exponent wins, then mantissa).
    // For positives a < b is the opposite of "magnitude greater or equal";
    // for negatives it flips (the larger magnitude is the smaller value).
    let gt = if a.exp != b.exp {
        a.exp > b.exp
    } else {
        a.mant > b.mant
    };
    if a.neg {
        gt
    } else {
        !(gt || a.exp == b.exp && a.mant == b.mant)
    }
}

/// GNU's `expld`: scale `val` down by `base` while `|val| >= base`, returning the
/// scaled value and writing the number of divisions to `*x` (x87 FDIV each step,
/// one rounding). The C version's `-LDBL_MAX..LDBL_MAX` range test is always true
/// here (no infinities are produced).
pub fn expld(val: &Ld, base: u64, x: &mut i32) -> Ld {
    let mut v = *val;
    let mut power = 0i32;
    if !v.is_zero() {
        let b = Ld::from_u64(base);
        while v.abs().ge_base(&b) {
            v = v.div(&b);
            power += 1;
        }
    }
    *x = power;
    v
}

/// GNU's `powerld`: `base^x` by repeated multiplication (x-1 FMULs, each rounded).
/// `x == 0` yields 1.
pub fn powerld(base: u64, x: i32) -> Ld {
    if x == 0 {
        return Ld::ONE;
    }
    let b = Ld::from_u64(base);
    let mut result = b;
    let mut n = x;
    while n > 1 {
        result = result.mul(&b);
        n -= 1;
    }
    result
}

/// GNU's `simple_round`: split off multiples of `INTMAX_MAX` (which is `2^63` in
/// `long double`), round the remainder with `f`, and recombine. The helpers assume
/// the value fits in `intmax_t`; that holds for every value `numfmt` rounds.
pub fn simple_round(val: &Ld, f: fn(&Ld) -> i64) -> Ld {
    // A normalized significand in [2^63, 2^64) makes `val.exp < 0` exactly the case
    // `|val| < 2^63`: then `intmax_mul` is 0, the split is a no-op and the result is
    // `f(val)` itself - no 128-bit divide (G10: every scaled value in the benchmark
    // rounds here).
    if val.exp < 0 {
        return Ld::from_i64(f(val));
    }
    let intmax_mul = val.div(&TWO_POW_63).trunc_i64();
    let prod = Ld::from_i64(intmax_mul).mul(&TWO_POW_63); // exact (integer < 2^64)
    let rem = val.sub(&prod); // exact: |rem| < 2^63
    let rval = f(&rem);
    // (long double) INTMAX_MAX * intmax_mul + rval: FMUL (exact) then FADD.
    Ld::from_i64(intmax_mul)
        .mul(&TWO_POW_63)
        .add(&Ld::from_i64(rval))
}

/// `simple_round_ceiling`: `intmax_t intval = val; if (intval < val) intval++;`
pub fn round_ceiling(val: &Ld) -> i64 {
    let intval = val.trunc_i64();
    if ld_lt(&Ld::from_i64(intval), val) {
        intval.saturating_add(1)
    } else {
        intval
    }
}

/// `simple_round_floor`: `-simple_round_ceiling (-val)`.
pub fn round_floor(val: &Ld) -> i64 {
    -round_ceiling(&val.neg())
}

/// `simple_round_from_zero`: `val < 0 ? floor : ceiling`.
pub fn round_from_zero(val: &Ld) -> i64 {
    if val.is_negative() {
        round_floor(val)
    } else {
        round_ceiling(val)
    }
}

/// `simple_round_to_zero`: the value itself (truncated by the intmax cast).
pub fn round_to_zero(val: &Ld) -> i64 {
    val.trunc_i64()
}

/// `simple_round_nearest`: `val < 0 ? val - 0.5 : val + 0.5`, truncated by the
/// intmax cast.
pub fn round_nearest(val: &Ld) -> i64 {
    let half = Ld::from_parts(false, 1u128 << 63, -64); // 0.5 = 2^63 * 2^-64
    let v = if val.is_negative() {
        val.sub(&half)
    } else {
        val.add(&half)
    };
    v.trunc_i64()
}

/// Accumulate ASCII digits into a value the way `simple_strtod_int` does:
/// `val = val * 10 + digit` per digit (two roundings each, as the x87 emits
/// FMUL+FADD).
pub fn accum_digits(val: &Ld, digits: &[u8]) -> Ld {
    let mut val = *val;
    let ten = Ld::from_u64(10);
    for &d in digits {
        val = val.mul(&ten);
        val = val.add(&Ld::from_u64(u64::from(d - b'0')));
    }
    val
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_and_one() {
        assert!(Ld::ZERO.is_zero());
        assert_eq!(Ld::ONE, Ld::from_i64(1));
        assert_eq!(Ld::from_i64(-1), Ld::ONE.neg());
        assert_eq!(
            Ld::from_parts(false, 1u128 << 63, -64),
            Ld {
                neg: false,
                mant: 1u128 << 63,
                exp: -64
            }
        );
    }

    #[test]
    fn exact_small_integers() {
        for i in [0i64, 1, 9, 10, 999, 123456789, 9223372036854775807] {
            assert_eq!(Ld::from_i64(i).trunc_i64(), i);
        }
    }

    #[test]
    fn mul_div_round_trip() {
        let v = Ld::from_i64(123456789);
        let d = v.mul(&Ld::from_u64(1000)).div(&Ld::from_u64(1000));
        assert_eq!(d, v);
    }

    #[test]
    fn nineteen_digits_accumulate_exactly() {
        // 9999999999999999999 < 2^64: exactly representable; the accumulate path
        // (val*10+digit per digit) must land on it exactly.
        let digits = b"9999999999999999999";
        let v = accum_digits(&Ld::ZERO, digits);
        assert_eq!(v, Ld::from_u64(9999999999999999999));
    }

    #[test]
    fn round_to_nearest_even_at_the_64th_bit() {
        // 2^64 + 1 is one ulp above 2^64 at that magnitude; ties-to-even keeps 2^64.
        let p = (1u128 << 64) + 1;
        let mut exp = 0;
        let m = reduce64(p, &mut exp);
        assert_eq!(m, 1u128 << 63);
        assert_eq!(exp, 1);
    }

    #[test]
    fn negative_zero_addition() {
        let z = Ld {
            neg: true,
            mant: 0,
            exp: 0,
        };
        let p = Ld::ZERO;
        // +0 + -0 is +0; -0 + -0 is -0; -0 - -0 is +0.
        assert!(!p.add(&z).neg);
        assert!(z.add(&z).neg);
        assert!(!z.sub(&z).neg);
        // A parsed -0 loses its sign through simple_round: floor(-0.0) is 0, and
        // 2^63*0 + 0 is +0 (so `numfmt -- -0` prints 0).
        let r = simple_round(&z, round_from_zero);
        assert!(!r.neg);
        // But a negative value keeps its sign: floor(-4.0) is -4 (so
        // `numfmt --to=si -- -0.4` rounds -4.0 and prints -0).
        let r2 = simple_round(&Ld::from_i64(-4), round_from_zero);
        assert!(r2.is_negative());
        assert_eq!(r2, Ld::from_i64(-4));
    }

    #[test]
    fn ordering() {
        assert!(ld_lt(&Ld::ZERO, &Ld::ONE));
        assert!(ld_lt(&Ld::ONE.neg(), &Ld::ZERO));
        assert!(ld_lt(&Ld::from_i64(-2), &Ld::from_i64(-1)));
        assert!(!ld_lt(&Ld::ONE, &Ld::ONE));
    }

    #[test]
    fn expld_counts() {
        let mut x = 0;
        let v = expld(&Ld::from_i64(1234567), 10, &mut x);
        assert_eq!(x, 6);
        // 1234567 / 10^6 = 1.234567: in [1, 10).
        assert!(ld_lt(&Ld::ONE, &v.abs()));
        assert!(ld_lt(&v.abs(), &Ld::from_i64(10)));
        let mut x = 0;
        let v = expld(&Ld::from_i64(1000), 1000, &mut x);
        assert_eq!(x, 1);
        assert_eq!(v, Ld::ONE);
    }
}
