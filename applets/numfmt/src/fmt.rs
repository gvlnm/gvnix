//! The two `printf` conversions GNU's `numfmt` uses, on top of [`crate::ld::Ld`]:
//!
//! * [`fmt_fixed`] — glibc `%.*Lf`: the exact decimal value of the `long double`,
//!   rounded to `precision` fraction digits, ties to even (the rounding mode the
//!   x87 runs in). Used for the unscaled output path and for the `%Lf` inside the
//!   "failed to prepare value" diagnostic. Returns `None` when the expansion does
//!   not fit the 128-byte buffer GNU writes into (callers then report
//!   `failed to prepare value ... for printing`, exactly as glibc's truncating
//!   `snprintf` makes GNU report).
//! * [`fmt_g`] — glibc `%Lg` with the default precision 6: up to 6 significant
//!   digits, `%e` style when the decimal exponent is `< -4` or `>= 6`, trailing
//!   zeros trimmed. Used in the "value too large" diagnostics and the `--debug`
//!   trace.
//!
//! Both round the *exact* binary value (the value GNU's `snprintf` sees), not a
//! decimal approximation of it: `--to=si 4.5` prints `4` because the stored value
//! is slightly below the tie, and `--format=%.0f 9999999999999999999` is unchanged
//! because that integer is exact in the 64-bit significand.

use crate::ld::Ld;

/// How many fraction digits [`exact_parts`] produces for the `u128` path.
const FRAC_DIGITS: usize = 130;

/// glibc `%.*Lf`: exact decimal, `precision` fraction digits, ties to even.
///
/// `None` means the result would not fit GNU's 128-byte buffer (a user precision
/// beyond ~120 digits); GNU's `snprintf` truncates there and `numfmt` reports
/// `failed to prepare value ... for printing`.
pub fn fmt_fixed(val: &Ld, precision: usize) -> Option<String> {
    if precision > 120 {
        return None;
    }
    let mut out = String::new();
    if val.neg {
        out.push('-');
    }
    if val.is_zero() {
        out.push('0');
        if precision > 0 {
            out.push('.');
            out.push_str(&"0".repeat(precision));
        }
        return Some(out);
    }
    let (int_s, frac) = exact_parts(val);
    // Round the concatenation of integer digits and fraction digits at the
    // fraction boundary, so a carry (0.995 -> 1.00) ripplies through correctly.
    let int_len = int_s.len();
    let mut kept: Vec<u8> = Vec::with_capacity(int_len + precision);
    kept.extend_from_slice(int_s.as_bytes());
    for i in 0..precision {
        kept.push(*frac.get(i).unwrap_or(&b'0'));
    }
    // First discarded digit and sticky tail.
    let first_discarded = frac.get(precision).copied().unwrap_or(b'0');
    let sticky = frac
        .get(precision + 1..)
        .is_some_and(|t| t.iter().any(|&d| d != b'0'));
    let last_kept_odd = (kept[kept.len() - 1] - b'0') % 2 == 1;
    let up = first_discarded > b'5' || (first_discarded == b'5' && (sticky || last_kept_odd));
    if up {
        increment_decimal_slice(&mut kept);
    }
    // A carry can grow the integer part (9.6 -> %.0f -> "10").
    let int_len = kept.len() - precision;
    out.push_str(std::str::from_utf8(&kept[..int_len]).unwrap_or_default());
    if precision > 0 {
        out.push('.');
        out.push_str(std::str::from_utf8(&kept[int_len..]).unwrap_or_default());
    }
    Some(out)
}

/// Add one to a decimal digit slice in place (schoolbook, from the right).
fn increment_decimal_slice(s: &mut Vec<u8>) {
    let mut carry = true;
    for d in s.iter_mut().rev() {
        if !carry {
            break;
        }
        if *d == b'9' {
            *d = b'0';
        } else {
            *d += 1;
            carry = false;
        }
    }
    if carry {
        // Every digit was 9: "99" -> "100".
        s[0] = b'1';
        s.insert(1, b'0');
    }
}

/// The exact integer part (decimal string) and fraction digits of `val`, which
/// must be non-zero. The fraction has [`FRAC_DIGITS`] digits (zero-padded after
/// any exact termination), enough to locate and round the first significant
/// digit of every value `numfmt` can produce.
fn exact_parts(val: &Ld) -> (String, Vec<u8>) {
    if val.exp >= 0 {
        // An integer: mant * 2^exp. Below 2^127 it is exact in u128; above that
        // (reachable: the suffixes reach 1e+30 and --from-unit multiplies further;
        // G12 round 1, finding 2) the 40-nines placeholder was wrong, and the
        // digits expand exactly with a bignum the way frac_digits_bignum does
        // in the other direction.
        if val.exp < 65 {
            let int = (val.mant << val.exp as u32).to_string();
            return (int, Vec::new());
        }
        let int = int_digits_bignum(val.mant, val.exp as u32);
        return (int, Vec::new());
    }
    let m = (-val.exp) as u32;
    if m <= 120 {
        // Integer part and remainder fit u128; the fraction expands in u128 too
        // (the remainder is below 2^120, so r*10 stays below 2^124).
        let int_v = val.mant >> m;
        let r = val.mant & ((1u128 << m) - 1);
        let int = int_v.to_string();
        // A zero remainder means an integer: no fraction digits at all. The callers
        // read a missing digit as '0' (and a missing tail as non-sticky), so an
        // early-terminated fraction can stop growing too - no 130-byte pad per line
        // (G10 formats a number per line).
        let mut frac = Vec::with_capacity(FRAC_DIGITS);
        let mut r = r;
        let den = 1u128 << m;
        while r != 0 && frac.len() < FRAC_DIGITS {
            r *= 10;
            frac.push(b'0' + (r / den) as u8);
            r %= den;
        }
        return (int, frac);
    }
    // Large exponent gap: the remainder is below 2^64 (the significand is), so a
    // limb-wise long division expands the fraction exactly. Enough digits are
    // produced to skip the leading zeros (about 0.302 per bit of the gap).
    let need = FRAC_DIGITS.max((m as usize * 31) / 100 + 16);
    let frac = frac_digits_bignum(val.mant, m, need);
    ("0".to_string(), frac)
}

/// The exact decimal digits of `mant * 2^exp` (a positive-`exp` [`Ld`]), via a
/// limb-wise schoolbook `* 2` per bit and repeated division by 10^9, the mirror
/// of [`frac_digits_bignum`]'s long division. `exp` counts bits above the 64-bit
/// significand, so the shift loop runs at most a few hundred times for any value
/// `numfmt` can hold.
fn int_digits_bignum(mant: u128, exp: u32) -> String {
    // Little-endian u32 limbs.
    let mut num: Vec<u32> = vec![
        mant as u32,
        (mant >> 32) as u32,
        (mant >> 64) as u32,
        (mant >> 96) as u32,
    ];
    while num.last() == Some(&0) && num.len() > 1 {
        num.pop();
    }
    for _ in 0..exp {
        // num <<= 1: the carry walks upward through the limbs.
        let mut carry = 0u32;
        for l in num.iter_mut() {
            let new = *l >> 31;
            *l = (*l << 1) | carry;
            carry = new;
        }
        if carry > 0 {
            num.push(carry);
        }
    }
    // Repeated division by 10^9 from the least significant limb, collecting the
    // base-10^9 remainders (least significant first).
    let mut limbs = num.clone();
    let mut chunks: Vec<u64> = Vec::new();
    loop {
        let mut rem: u64 = 0;
        for l in limbs.iter_mut().rev() {
            let cur = (rem << 32) | *l as u64;
            *l = (cur / 1_000_000_000) as u32;
            rem = cur % 1_000_000_000;
        }
        chunks.push(rem);
        while limbs.last() == Some(&0) && limbs.len() > 1 {
            limbs.pop();
        }
        if limbs.iter().all(|&l| l == 0) {
            break;
        }
    }
    // Most significant chunk without its leading zeros, the rest zero-padded.
    let mut s = chunks.pop().unwrap_or(0).to_string();
    while let Some(c) = chunks.pop() {
        s.push_str(&format!("{c:09}"));
    }
    if s.is_empty() { "0".to_string() } else { s }
}

/// Digits of `mant / 2^m` (the fraction of `mant * 2^-m`), `count` of them, via
/// limb-wise schoolbook long division. Used when the exponent gap exceeds 120.
fn frac_digits_bignum(mant: u128, m: u32, count: usize) -> Vec<u8> {
    // Little-endian u32 limbs.
    let mut num: Vec<u32> = vec![
        mant as u32,
        (mant >> 32) as u32,
        (mant >> 64) as u32,
        (mant >> 96) as u32,
    ];
    while num.last() == Some(&0) && num.len() > 1 {
        num.pop();
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        // num *= 10
        let mut carry = 0u64;
        for limb in num.iter_mut() {
            let prod = *limb as u64 * 10 + carry;
            *limb = prod as u32;
            carry = prod >> 32;
        }
        while carry > 0 {
            num.push(carry as u32);
            carry >>= 32;
        }
        // digit = num >> m (a single digit: num < 10 * 2^m), then num &= 2^m - 1
        let limb_shift = (m / 32) as usize;
        let mut digit = 0u8;
        if limb_shift < num.len() {
            let lo = num[limb_shift];
            let hi = num.get(limb_shift + 1).copied().unwrap_or(0);
            let combined = ((hi as u64) << 32 | lo as u64) >> (m % 32);
            digit = (combined & 0xf) as u8;
            // Mask off everything at bit m and above.
            for l in num.iter_mut().skip(limb_shift + 1) {
                *l = 0;
            }
            num[limb_shift] = if m % 32 == 0 {
                0
            } else {
                lo & ((1u32 << (m % 32)) - 1)
            };
            while num.last() == Some(&0) && num.len() > 1 {
                num.pop();
            }
        }
        out.push(b'0' + digit);
        if num.iter().all(|&l| l == 0) {
            out.resize(count, b'0');
            break;
        }
    }
    out
}

/// glibc `%Lg` with precision 6, as GNU's diagnostics use it.
pub fn fmt_g(val: &Ld) -> String {
    if val.is_zero() {
        return if val.neg {
            "-0".to_string()
        } else {
            "0".to_string()
        };
    }
    let mut out = String::new();
    if val.neg {
        out.push('-');
    }
    let (int_s, frac) = exact_parts(val);
    // The digit stream: integer digits ("0" when the value is below one), then
    // the fraction digits. The first significant digit locates the decimal
    // exponent X.
    let mut stream: Vec<u8> = Vec::with_capacity(int_s.len() + frac.len());
    stream.extend_from_slice(int_s.as_bytes());
    stream.extend_from_slice(&frac);
    let first = stream.iter().position(|&d| d != b'0').unwrap_or(0); // val is non-zero
    let mut x: i32 = if int_s != "0" {
        int_s.len() as i32 - 1
    } else {
        // The "0" integer digit is stream[0]; leading fraction zeros follow.
        -(first as i32)
    };
    // Seven significant digits (six kept, one for the rounding decision) plus a
    // sticky bit over everything after them.
    let mut sig: Vec<u8> = Vec::with_capacity(8);
    for &d in stream[first..].iter() {
        if sig.len() == 7 {
            break;
        }
        sig.push(d);
    }
    let sticky = stream
        .get(first + 7..)
        .is_some_and(|t| t.iter().any(|&d| d != b'0'));
    while sig.len() < 7 {
        sig.push(b'0');
    }
    // Round 7 significant digits to 6, ties to even.
    let decision = sig[6];
    let up = decision > b'5' || (decision == b'5' && (sticky || (sig[5] - b'0') % 2 == 1));
    let mut rounded = sig[..6].to_vec();
    if up {
        let mut carry = true;
        for d in rounded.iter_mut().rev() {
            if !carry {
                break;
            }
            if *d == b'9' {
                *d = b'0';
            } else {
                *d += 1;
                carry = false;
            }
        }
        if carry {
            // 999999|5.. -> 1.00000 * 10^(x+1)
            rounded = vec![b'1', b'0', b'0', b'0', b'0', b'0'];
            x += 1;
        }
    }
    // glibc: %e style when X < -4 or X >= precision (6); trailing zeros of the
    // fraction are trimmed, and the point goes away with them.
    if !(-4..=5).contains(&x) {
        out.push(rounded[0] as char);
        let end = rounded[1..]
            .iter()
            .rposition(|&d| d != b'0')
            .map_or(0, |p| p + 1);
        if end > 0 {
            out.push('.');
            out.push_str(std::str::from_utf8(&rounded[1..=end]).unwrap_or_default());
        }
        out.push('e');
        let ax = x.unsigned_abs();
        out.push(if x < 0 { '-' } else { '+' });
        if ax < 10 {
            out.push('0');
        }
        out.push_str(&ax.to_string());
    } else if x >= 0 {
        // Fixed with the point after x+1 digits (pad with zeros if short). The
        // point goes away when every fraction digit was trimmed.
        let mut all = rounded.clone();
        while all.len() <= x as usize {
            all.push(b'0');
        }
        let end = all.iter().rposition(|&d| d != b'0').map_or(0, |p| p + 1);
        out.push_str(std::str::from_utf8(&all[..=x as usize]).unwrap_or_default());
        if end > x as usize + 1 {
            out.push('.');
            out.push_str(std::str::from_utf8(&all[x as usize + 1..end]).unwrap_or_default());
        }
    } else {
        // -4 <= x < 0: "0." + (-x-1) zeros + the digits.
        out.push_str("0.");
        for _ in 0..(-x - 1) {
            out.push('0');
        }
        let end = rounded
            .iter()
            .rposition(|&d| d != b'0')
            .map_or(0, |p| p + 1);
        out.push_str(std::str::from_utf8(&rounded[..end]).unwrap_or_default());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ld::{accum_digits, expld};

    fn from_digits(s: &[u8]) -> Ld {
        accum_digits(&Ld::ZERO, s)
    }

    /// An exact power of ten as an `Ld` (one rounding per multiplication only
    /// while it fits the significand; past that the value is exactly 2^k, so
    /// keep multiplying by exact powers of two: 10^41 = 2^41 * 5^41, and
    /// 5^41 needs 231 bits, so this is NOT exact — it returns the x87-emulated
    /// value, which is what the code paths under test see).
    fn pow10(n: u32) -> Ld {
        let mut v = Ld::ONE;
        let ten = Ld::from_u64(10);
        for _ in 0..n {
            v = v.mul(&ten);
        }
        v
    }

    #[test]
    fn fixed_zero() {
        assert_eq!(fmt_fixed(&Ld::ZERO, 3).unwrap(), "0.000");
        let nz = Ld {
            neg: true,
            ..Ld::ZERO
        };
        assert_eq!(fmt_fixed(&nz, 2).unwrap(), "-0.00");
    }

    #[test]
    fn fixed_integer_exact() {
        // 19 nines: exact in the 64-bit significand, printed unchanged.
        let v = from_digits(b"9999999999999999999");
        assert_eq!(fmt_fixed(&v, 0).unwrap(), "9999999999999999999");
        assert_eq!(fmt_fixed(&v, 2).unwrap(), "9999999999999999999.00");
    }

    #[test]
    fn fixed_fraction() {
        let v = Ld::from_i64(3).div(&Ld::from_i64(2));
        assert_eq!(fmt_fixed(&v, 2).unwrap(), "1.50");
        let v = Ld::from_i64(1).div(&Ld::from_u64(10));
        assert_eq!(fmt_fixed(&v, 6).unwrap(), "0.100000");
    }

    #[test]
    fn fixed_rounds_half_even() {
        let v25 = Ld::from_i64(5).div(&Ld::from_i64(2));
        assert_eq!(fmt_fixed(&v25, 0).unwrap(), "2");
        let v35 = Ld::from_i64(7).div(&Ld::from_i64(2));
        assert_eq!(fmt_fixed(&v35, 0).unwrap(), "4");
    }

    #[test]
    fn fixed_carry_through_fraction() {
        // 4095/4096 = 0.999755859375 (exact): %.3f -> 1.000 (the carry ripples
        // through every fraction digit).
        let v = Ld::from_i64(4095).div(&Ld::from_i64(4096));
        assert_eq!(fmt_fixed(&v, 3).unwrap(), "1.000");
        // 0.875 exact, tie at the second digit: 7 is odd -> up -> 0.88.
        let v = Ld::from_i64(7).div(&Ld::from_i64(8));
        assert_eq!(fmt_fixed(&v, 2).unwrap(), "0.88");
    }

    #[test]
    fn fixed_too_long() {
        let v = Ld::ONE;
        assert!(fmt_fixed(&v, 121).is_none());
    }

    #[test]
    fn g_styles() {
        // 1e33 -> "1e+33" (X = 33 >= 6).
        assert_eq!(fmt_g(&pow10(33)), "1e+33");
        // 1e-18 -> "1e-18" (X = -18 < -4).
        assert_eq!(fmt_g(&Ld::ONE.div(&pow10(18))), "1e-18");
        // 123456.7 -> X = 5 -> fixed: "123457" (6 sig digits).
        assert_eq!(
            fmt_g(&from_digits(b"1234567").div(&Ld::from_i64(10))),
            "123457"
        );
        // 0.0001 -> X = -4 -> fixed: "0.0001".
        assert_eq!(fmt_g(&Ld::ONE.div(&pow10(4))), "0.0001");
        // 999999.5 -> rounds to 1.00000e6 -> "1e+06".
        let v = from_digits(b"9999995").div(&Ld::from_i64(10));
        assert_eq!(fmt_g(&v), "1e+06");
    }

    #[test]
    fn g_negative() {
        assert_eq!(fmt_g(&Ld::from_i64(-42)), "-42");
        assert_eq!(fmt_g(&Ld::ONE.neg().div(&pow10(19))), "-1e-19");
    }

    #[test]
    fn g_rounds_to_six_sig() {
        assert_eq!(
            fmt_g(&from_digits(b"123456789").div(&Ld::from_i64(100000000))),
            "1.23457"
        );
    }

    #[test]
    fn g_expands_integers_past_two_pow_127() {
        // G12 round 1, finding 2: the %Lg in "value too large to be printed" must
        // expand the exact integer digits for any exponent, not stop at 40 nines.
        // 10^41 ('1e+41'): the reviewer's --from=si 100000000000Q case. The
        // emulated x87 multiplication leaves 10^41 inexact (the significand is
        // 64 bits); the value numfmt prints still starts '1' after the rounding.
        assert_eq!(fmt_g(&pow10(41)), "1e+41");
        // 10^33 still rounds to the same digits as before the fix.
        assert_eq!(fmt_g(&pow10(33)), "1e+33");
        // 19 nines * 10^30: the product of the parser's accumulations, past
        // 2^127 so the digits come from the bignum expansion (49 digits, %Lg
        // rounds up to 1e+49).
        let v = from_digits(b"9999999999999999999").mul(&pow10(30));
        assert_eq!(fmt_g(&v), "1e+49");
    }

    #[test]
    fn expld_then_fixed_matches_gnu_boundaries() {
        // The --to=si 4.5 -> 4 case: expld leaves 4.5, %.0Lf rounds half-even.
        let mut x = 0;
        let v = expld(&Ld::from_i64(45).div(&Ld::from_i64(10)), 1000, &mut x);
        assert_eq!(x, 0);
        assert_eq!(fmt_fixed(&v, 0).unwrap(), "4");
    }
}
