// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// MIT licence, verbatim (the vendored tree is read-only): "Copyright (c) uutils
// developers — Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software …" See vendor/uutils-coreutils/LICENSE.

// upstream: src/uu/seq/src/numberparse.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// upstream: src/uucore/src/lib/features/parser/num_parser.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69

//! Parsing an operand into a [`PreciseNumber`].
//!
//! Upstream's `numberparse.rs` (`compute_num_digits`, the `FromStr` that
//! `parse_operand` replaces, `ParseNumberError`) over `uucore`'s extended number parser
//! (`parse`, `parse_digits`, `parse_exponent`, `parse_special_value`,
//! `construct_extended_big_decimal`).
//!
//! Adapted (08 §1.1 approach 2): `compute_num_digits` is upstream's with the value type
//! substituted — it works on the *text*, which is what decides the default precision and
//! the `-w` width (spec card §7.2) — except that an infinite operand is answered 0/0, as
//! GNU does and upstream does not (see the comment in `compute_num_digits`). The grammar is
//! `uucore`'s extended number parser, reimplemented over [`Dec`]/[`Num`]: upstream's is
//! built on `bigdecimal`'s `BigUint`, which an applet may not depend on (04 §1). Where the
//! two differ in behaviour the comments say so, and `NOTES.md` records it.

use super::number::PreciseNumber;
use crate::dec::Dec;
use crate::num::Num;

/// An error returned when parsing a number fails (upstream's, same variants).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseNumberError {
    Float,
    Nan,
}

/// `x86-64 long double` limits. GNU parses an operand that is not a plain fixed decimal
/// with `strtold`, rejects what overflows it, and treats what underflows it as zero; the
/// ported `test_undefined`/`test_parse_out_of_bounds_exponents` are the extremes of that.
/// `LDBL_MAX = (2^64-1) × 2^16383 = 1.1897…e4932`, smallest normal `2^-16382`, smallest
/// subnormal `2^-16445`; a value at or below half of that rounds to zero, and one between
/// that and the smallest normal is subnormal, which the decimal conversion reports.
/// The three leading-digit constants below are the exact decimal prefixes of the two
/// powers of two, generated once (see the unit test that recomputes them).
const LDBL_MAX_EXP10: i64 = 4932;
const LDBL_MAX_LEADING: &[u8] = b"118973149535723176502";
const LDBL_MIN_NORMAL_EXP10: i64 = -4932;
const LDBL_MIN_NORMAL_LEADING: &[u8] = b"336210314311209350626"; // 2^-16382
const LDBL_SUBNORMAL_HALF_EXP10: i64 = -4951;
const LDBL_SUBNORMAL_HALF_LEADING: &[u8] = b"182259976594123730126"; // 2^-16446

/// Past this magnitude (in either direction) the value is certainly out of a `long
/// double`'s range, and building its decimal digits would be pointless work.
const HUGE_EXP10: i64 = 6000;

/// Compute the number of integral and fractional digits in input string,
/// and wrap the result in a PreciseNumber.
/// We know that the string has already been parsed correctly, so we don't
/// need to be too careful.
fn compute_num_digits(input: &str, ebd: Num) -> PreciseNumber {
    let input = input.to_lowercase();
    let input = input.trim_start();

    // Leading + is ignored for this.
    let input = input.strip_prefix('+').unwrap_or(input);

    // An infinite operand has no digits at all: GNU's `compute_min_width` and
    // `num_fractional_digits` both answer 0 for it, because the text is not a fixed-point
    // decimal — `seq -w 1.000 inf inf` pads to the 5 columns the first operand spells and
    // prints `  inf` for the rest, and `seq -w 1 inf` prints `1`, `2`…, never `001`.
    // Pinned by the golden case `seq-w-infinite-increment` and by the `inf` rows of
    // tests/gnu-diff.yaml; upstream counts the three letters of "inf" instead (UPSTREAM.md,
    // "Upstream bugs found").
    if matches!(ebd, Num::Infinity { .. }) {
        return PreciseNumber {
            number: ebd,
            num_integral_digits: 0,
            num_fractional_digits: Some(0),
        };
    }

    // Integral digits for any hex number is ill-defined (0 is fine as an output)
    // Fractional digits for an floating hex number is ill-defined, return None
    // as we'll totally ignore that number for precision computations.
    // Still return 0 for hex integers though.
    if input.starts_with("0x") || input.starts_with("-0x") {
        return PreciseNumber {
            number: ebd,
            num_integral_digits: 0,
            num_fractional_digits: if input.contains('.') || input.contains('p') {
                None
            } else {
                Some(0)
            },
        };
    }

    // Split the exponent part, if any
    let parts: Vec<&str> = input.split('e').collect();
    debug_assert!(parts.len() <= 2);

    // Count all the digits up to `.`, `-` sign is included.
    let (mut int_digits, mut frac_digits) = match parts[0].find('.') {
        Some(i) => {
            // Cover special case .X and -.X where we behave as if there was a leading 0:
            // 0.X, -0.X.
            let int_digits = match i {
                0 => 1,
                1 if parts[0].starts_with('-') => 2,
                _ => i,
            };

            (int_digits, parts[0].len() - i - 1)
        }
        None => (parts[0].len(), 0),
    };

    // If there is an exponent, reparse that (yes this is not optimal,
    // but we can't necessarily exactly recover that from the parsed number).
    if parts.len() == 2 {
        let exp = parts[1].parse::<i64>().unwrap_or(0);
        // For positive exponents, effectively expand the number. Ignore negative exponents.
        // Also ignore overflowed exponents (unwrap_or(0)).
        if exp > 0 {
            int_digits += exp.try_into().unwrap_or(0);
        }
        frac_digits = if exp < frac_digits as i64 {
            // Subtract from i128 to avoid any overflow
            (frac_digits as i128 - exp as i128).try_into().unwrap_or(0)
        } else {
            0
        }
    }

    PreciseNumber {
        number: ebd,
        num_integral_digits: int_digits,
        num_fractional_digits: Some(frac_digits),
    }
}

/// Parse one operand. Upstream's `impl FromStr for PreciseNumber`; the caller has
/// already rejected an operand that is not valid UTF-8 — GNU's `seq` reads its operands
/// as bytes, and `parse()` reports the same error for those (see `src/args.rs`).
pub fn parse_operand(input: &str) -> Result<PreciseNumber, ParseNumberError> {
    match extended_parse(input, true) {
        Ok(Num::Nan) | Err(ParseNumberError::Nan) => Err(ParseNumberError::Nan),
        Ok(num) => Ok(compute_num_digits(input, num)),
        Err(e) => Err(e),
    }
}

/// What a literal spelled before its value was known to be.
struct Literal {
    neg: bool,
    radix: u32,
    /// Digits before the point, then digits after it, in `radix`.
    digits: Vec<u8>,
    /// How many of `digits` are after the point.
    fscale: usize,
    /// The base-`radix` exponent, and whether the exponent literal was out of range.
    exp: i128,
}

/// Parse the grammar `uucore`'s extended number parser accepts for a float: optional
/// leading whitespace, sign, decimal or hexadecimal digits with an optional point and an
/// optional `e`/`p` exponent, or one of `inf`, `infinity`, `nan` (case-insensitive).
/// `limits` asks for GNU's `long double` range treatment, which only an operand needs.
fn extended_parse(input: &str, limits: bool) -> Result<Num, ParseNumberError> {
    let s = input.trim_ascii_start();
    let (neg, unsigned) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };

    // `0x`/`0X` selects hexadecimal. `0b`/`0o` do not exist for `seq` (upstream parses
    // those only for integer targets), and a leading `0` is just an insignificant zero.
    let (radix, rest) = match unsigned
        .strip_prefix('0')
        .and_then(|r| r.strip_prefix(['x', 'X']))
    {
        Some(r) => (16u32, r),
        None => (10u32, unsigned),
    };

    let mut lit = Literal {
        neg,
        radix,
        digits: Vec::new(),
        fscale: 0,
        exp: 0,
    };
    let mut p = rest;
    let mut after_point = false;
    let mut any_digit = false;
    while let Some(c) = p.chars().next() {
        let Some(d) = digit_of(c, radix) else {
            if c == '.' && !after_point {
                after_point = true;
                p = &p[1..];
                continue;
            }
            break;
        };
        any_digit = true;
        lit.digits.push(d);
        if after_point {
            lit.fscale += 1;
        }
        p = &p[1..];
    }
    // the exponent: `e` for decimal, `p` for hexadecimal
    let exp_char = if radix == 16 { 'p' } else { 'e' };
    if !p.is_empty()
        && (p.as_bytes()[0] | 0x20 == exp_char as u8)
        && p[1..].starts_with(|c: char| c.is_ascii_digit() || c == '+' || c == '-')
    {
        let q = &p[1..];
        let esign = match q.strip_prefix('-') {
            Some(r) => (-1i128, r),
            None => (1i128, q.strip_prefix('+').unwrap_or(q)),
        };
        let mut e: i128 = 0;
        let mut edigits = 0;
        let mut qd = esign.1;
        while let Some(c) = qd.chars().next() {
            if !c.is_ascii_digit() {
                break;
            }
            e = (e * 10 + i128::from(c as u8 - b'0')).min(i128::from(i64::MAX));
            qd = &qd[1..];
            edigits += 1;
        }
        if edigits > 0 {
            lit.exp = esign.0 * e;
            p = qd;
        }
    }
    if !any_digit {
        // Not a number: the only other thing GNU accepts is a spelled infinity, and it
        // rejects NaN outright (spec card §7).
        return match special_value(unsigned, neg) {
            Some(n) => Ok(n),
            None => Err(ParseNumberError::Float),
        };
    }
    if !p.is_empty() {
        // A partial match is an error for `seq`: `1e2.3`, `1 `, `0xg`, `1234ABCD0x`.
        return Err(ParseNumberError::Float);
    }

    // coreutils' `integral_exact`: an operand spelled as plain digits never reaches
    // `strtold`, it goes to the exact-integer path (spec card §7.1 — arbitrary precision),
    // so the long double limits do not apply to it.
    let plain_integer = !unsigned
        .bytes()
        .any(|c| matches!(c, b'.' | b'e' | b'E' | b'x' | b'X'));
    build(lit, !limits || plain_integer)
}

fn digit_of(c: char, radix: u32) -> Option<u8> {
    let v = match c {
        '0'..='9' => c as u8 - b'0',
        'a'..='z' => c as u8 - b'a' + 10,
        'A'..='Z' => c as u8 - b'A' + 10,
        _ => 255,
    };
    (v < radix as u8).then_some(v)
}

/// `inf`, `infinity`, `nan`, in any case, with the sign. Anything else is not a value.
fn special_value(s: &str, neg: bool) -> Option<Num> {
    let l = s.to_ascii_lowercase();
    // upstream's MATCH_TABLE order: `infinity` before `inf`, so that "inf" is only
    // matched after the longer word fails. `nan` is a value GNU refuses.
    if let Some(rest) = l.strip_prefix("infinity") {
        return (rest.is_empty()).then_some(Num::Infinity { neg });
    }
    if let Some(rest) = l.strip_prefix("inf") {
        return (rest.is_empty()).then_some(Num::Infinity { neg });
    }
    if let Some(rest) = l.strip_prefix("nan") {
        return (rest.is_empty()).then_some(Num::Nan);
    }
    None
}

/// The value of a literal, exact, with GNU's overflow/underflow treatment.
/// `no_limits` skips the `long double` range reports: it is set for a literal spelled as
/// plain digits — coreutils' `integral_exact`, which answers from the exact-integer path
/// and never asks what a `long double` would make of the value, so `seq 10^5000` prints —
/// and for text this applet wrote itself, which is a value it already holds.
fn build(lit: Literal, no_limits: bool) -> Result<Num, ParseNumberError> {
    let Literal {
        neg,
        radix,
        mut digits,
        fscale,
        exp,
    } = lit;
    // strip leading zeros so the magnitude estimate is honest
    let lead = digits.iter().take_while(|d| **d == 0).count();
    digits.drain(..lead);
    if digits.is_empty() {
        // zero, in any spelling and scale, is zero (and `-0` keeps its sign: spec card
        // §7.5, the ported test_preserve_negative_zero_start)
        return Ok(Num::Dec(Dec::zero(neg)));
    }
    // Where the point sits. A decimal literal's exponent counts powers of 10; a
    // hexadecimal literal's `p` exponent counts powers of **2**, each fractional hex
    // digit being worth 2^-4 (C99 hex floats, which is what GNU's `strtold` reads).
    let (point_exp, pow_base) = if radix == 10 {
        (exp - (fscale as i128), 10u32)
    } else {
        (exp - 4 * (fscale as i128), 2u32)
    };
    // A decimal estimate of the exponent of the first significant digit — good enough for
    // the coarse "certainly out of a long double" bounds below, never used for a value.
    let e10: i128 = if radix == 10 {
        point_exp + (digits.len() as i128 - 1)
    } else {
        // log10(2) per binary exponent step, and log10(16) per hexadecimal digit
        use std::f64::consts::LOG10_2;
        (point_exp as f64 * LOG10_2 + digits.len() as f64 * (4.0 * LOG10_2) - 1.0) as i128
    };
    if e10 > i128::from(HUGE_EXP10) {
        // overflow, as GNU's `strtold` reports for `1e5000`, `1e9223372036854775807`
        return Err(ParseNumberError::Float);
    }
    if e10 < -i128::from(HUGE_EXP10) {
        // underflow: GNU treats it as zero, and keeps the sign
        return Ok(Num::Dec(Dec::zero(neg)));
    }

    // build the exact decimal value
    let mut d = if radix == 10 {
        Dec::from_parts(false, digits, 0)
    } else {
        let mut v = Dec::zero(false);
        for x in &digits {
            v.mul_small(16);
            // gvnix: a hexadecimal digit is not a decimal one — 10..15 have to go in as
            // their own two decimal digits, or the sum comes out in base 16.
            v = v.add(&Dec::from_parts(false, vec![x / 10, x % 10], 0));
        }
        v
    };
    let scale: usize = if point_exp >= 0 {
        d.mul_pow(pow_base, point_exp as usize);
        0
    } else if radix == 10 {
        // the value is already decimal: moving the point is all there is to it
        (-point_exp) as usize
    } else {
        // divide by 2^k = multiply by 5^k and move the point by k
        let k = (-point_exp) as usize;
        d.mul_pow(5, k);
        k
    };
    d = Dec::from_parts(neg, d.digits().to_vec(), d.scale() + scale);

    // the exact magnitude, compared with the long double range as GNU's parser reports it
    let e10 = d.integral_len() - 1;
    if !no_limits && (e10 > LDBL_MAX_EXP10 || (e10 == LDBL_MAX_EXP10 && past_ldbl_max(d.digits())))
    {
        return Err(ParseNumberError::Float);
    }
    // What rounds to zero (`≤ 2^-16446`: half the smallest subnormal, and a tie goes to
    // the even mantissa, which is zero) is zero with its sign, whatever the spelling.
    if at_or_below(&d, LDBL_SUBNORMAL_HALF_EXP10, LDBL_SUBNORMAL_HALF_LEADING) {
        return Ok(Num::Dec(Dec::zero(neg)));
    }
    // A decimal literal that lands inside the subnormal band is a range error: glibc's
    // decimal conversion reports a denormalized result and `seq` calls that
    // "invalid floating point argument". A hexadecimal one goes through a binary path
    // that reports nothing, which is why `0x1p-16383` prints `1.68105e-4932` where
    // `1e-4932` is an error. (Recorded against the pinned GNU 9.4 by
    // `long_double_range_matches_gnu`.)
    if !no_limits && radix == 10 && below(&d, LDBL_MIN_NORMAL_EXP10, LDBL_MIN_NORMAL_LEADING) {
        return Err(ParseNumberError::Float);
    }
    Ok(Num::Dec(d))
}

/// Whether `|d|` is below the constant whose first significant digit sits at `10^exp10`
/// with the leading digits `leading`. Like [`past_ldbl_max`] this compares the prefix the
/// value has against the constant's, so a value that agrees with the constant to the last
/// digit written here counts as below: only an operand spelled to twenty-odd significant
/// digits exactly at a boundary can tell the difference.
fn below(d: &Dec, exp10: i64, leading: &[u8]) -> bool {
    let e = d.integral_len() - 1;
    if e != exp10 {
        return e < exp10;
    }
    prefix_of(d.digits(), leading.len()) < leading.to_vec()
}

/// `below`, with the equal case included: a tie rounds to zero.
fn at_or_below(d: &Dec, exp10: i64, leading: &[u8]) -> bool {
    let e = d.integral_len() - 1;
    if e != exp10 {
        return e < exp10;
    }
    prefix_of(d.digits(), leading.len()) <= leading.to_vec()
}

/// Whether a value whose first significant digit is at 10^4932 exceeds `LDBL_MAX`.
fn past_ldbl_max(digits: &[u8]) -> bool {
    prefix_of(digits, LDBL_MAX_LEADING.len()) > LDBL_MAX_LEADING.to_vec()
}

/// The first `n` significant digits of a value, zero-padded: what a boundary constant is
/// compared against. An operand with more digits than `n` and a value with fewer both
/// compare correctly against a constant of `n` digits, except in the case that agrees
/// with it in all `n`.
fn prefix_of(digits: &[u8], n: usize) -> Vec<u8> {
    let mut head: Vec<u8> = digits.iter().take(n).map(|d| b'0' + *d).collect();
    head.extend(std::iter::repeat_n(b'0', n - head.len()));
    head
}

#[cfg(test)]
mod tests {
    // gvnix: upstream's unit tests for this file, with the `BigDecimal` value
    // comparisons rewritten against our own decimal spelling (the values are the same).
    use super::*;

    fn val(s: &str) -> String {
        parse_operand(s)
            .map(|p| match p.number {
                Num::Dec(d) => d.to_plain(),
                Num::Infinity { neg } => format!("{}inf", if neg { "-" } else { "" }),
                Num::Nan => "nan".into(),
            })
            .expect("parses")
    }

    fn num_integral_digits(s: &str) -> usize {
        parse_operand(s).expect("parses").num_integral_digits
    }

    fn num_fractional_digits(s: &str) -> usize {
        parse_operand(s)
            .expect("parses")
            .num_fractional_digits
            .unwrap()
    }

    fn num_fractional_digits_is_none(s: &str) -> bool {
        parse_operand(s)
            .expect("parses")
            .num_fractional_digits
            .is_none()
    }

    #[test]
    fn test_parse_minus_zero_int() {
        assert_eq!(val("-0e0"), "-0");
        assert_eq!(val("-0e-0"), "-0");
        assert_eq!(val("-0e1"), "-0");
        assert_eq!(val("-0e+1"), "-0");
        assert_eq!(val("-0.0e1"), "-0");
        assert_eq!(val("-0x0"), "-0");
    }

    #[test]
    fn test_parse_minus_zero_float() {
        assert_eq!(val("-0.0"), "-0");
        assert_eq!(val("-0e-1"), "-0");
        assert_eq!(val("-0.0e-1"), "-0");
    }

    #[test]
    fn test_parse_big_int() {
        assert_eq!(val("0"), "0");
        assert_eq!(val("0.1e1"), "1");
        assert_eq!(val("0.1E1"), "1");
        assert_eq!(val("1.0e1"), "10");
    }

    #[test]
    fn test_parse_hexadecimal_big_int() {
        assert_eq!(val("0x0"), "0");
        assert_eq!(val("0x10"), "16");
        assert_eq!(val("0xa"), "10");
        assert_eq!(val("0XA"), "10");
        assert_eq!(
            val("0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF"),
            "340282366920938463463374607431768211455"
        );
    }

    #[test]
    fn test_parse_big_decimal() {
        assert_eq!(val("0.0"), "0");
        assert_eq!(val(".0"), "0");
        assert_eq!(val("1.0"), "1");
        assert_eq!(val("10e-1"), "1");
        assert_eq!(val("-1e-3"), "-0.001");
    }

    #[test]
    fn test_parse_hexadecimal_float() {
        // the ported test_parse_valid_hexadecimal_float_two_args values
        assert_eq!(val("0x1p-1"), "0.5");
        assert_eq!(val("0x.8p16"), "32768");
        assert_eq!(val("0xffff.4p-4"), "4095.953125");
        assert_eq!(val("0xA.A9p-1"), "5.330078125");
        assert_eq!(val("0x3.4p-1"), "1.625");
        assert_eq!(val("-0x.ep-3"), "-0.109375");
        assert_eq!(val("0x1.8p1"), "3");
    }

    #[test]
    fn test_parse_inf() {
        assert_eq!(val("inf"), "inf");
        assert_eq!(val("infinity"), "inf");
        assert_eq!(val("+inf"), "inf");
        assert_eq!(val("+infinity"), "inf");
        assert_eq!(val("-inf"), "-inf");
        assert_eq!(val("-infinity"), "-inf");
    }

    #[test]
    fn test_parse_invalid_float() {
        assert_eq!(parse_operand("1.2.3").err(), Some(ParseNumberError::Float));
        assert_eq!(parse_operand("1e2e3").err(), Some(ParseNumberError::Float));
        assert_eq!(parse_operand("1e2.3").err(), Some(ParseNumberError::Float));
        assert_eq!(parse_operand("-+-1").err(), Some(ParseNumberError::Float));
        assert_eq!(parse_operand("0xg").err(), Some(ParseNumberError::Float));
        assert_eq!(
            parse_operand("1234ABCD0x").err(),
            Some(ParseNumberError::Float)
        );
        assert_eq!(parse_operand("1 ").err(), Some(ParseNumberError::Float));
        assert_eq!(
            parse_operand("0x-123ABC").err(),
            Some(ParseNumberError::Float)
        );
        assert_eq!(parse_operand("infs").err(), Some(ParseNumberError::Float));
    }

    #[test]
    fn test_parse_invalid_nan() {
        for s in ["nan", "NAN", "NaN", "nAn", "-nan"] {
            assert_eq!(parse_operand(s).err(), Some(ParseNumberError::Nan), "{s}");
        }
    }

    #[test]
    fn test_num_integral_digits() {
        // no decimal, no exponent
        assert_eq!(num_integral_digits("123"), 3);
        // decimal, no exponent
        assert_eq!(num_integral_digits("123.45"), 3);
        assert_eq!(num_integral_digits("-0.1"), 2);
        assert_eq!(num_integral_digits("-.1"), 2);
        // exponent, no decimal
        assert_eq!(num_integral_digits("123e4"), 3 + 4);
        assert_eq!(num_integral_digits("123e-4"), 3);
        assert_eq!(num_integral_digits("-1e-3"), 2);
        // decimal and exponent
        assert_eq!(num_integral_digits("123.45e6"), 3 + 6);
        assert_eq!(num_integral_digits("123.45e-6"), 3);
        assert_eq!(num_integral_digits("123.45e-1"), 3);
        assert_eq!(num_integral_digits("-0.1e0"), 2);
        assert_eq!(num_integral_digits("-0.1e2"), 4);
        assert_eq!(num_integral_digits("-.1e0"), 2);
        assert_eq!(num_integral_digits("-.1e2"), 4);
        assert_eq!(num_integral_digits("-1.e-3"), 2);
        assert_eq!(num_integral_digits("-1.0e-4"), 2);
        // minus zero int
        assert_eq!(num_integral_digits("-0e0"), 2);
        assert_eq!(num_integral_digits("-0e-0"), 2);
        assert_eq!(num_integral_digits("-0e1"), 3);
        assert_eq!(num_integral_digits("-0e+1"), 3);
        assert_eq!(num_integral_digits("-0.0e1"), 3);
        // minus zero float
        assert_eq!(num_integral_digits("-0.0"), 2);
        assert_eq!(num_integral_digits("-0e-1"), 2);
        assert_eq!(num_integral_digits("-0.0e-1"), 2);
        // hexadecimal: `-w` does not work with them in GNU, so 0 integral digits
        assert_eq!(num_integral_digits("0xff"), 0);
        // An infinite operand contributes nothing to the width, so `seq -w 1 inf` prints
        // `1` (golden case `seq-w-infinite-increment`, and `xtask gnu-run seq -- -w 1 inf`).
        assert_eq!(num_integral_digits("inf"), 0);
        assert_eq!(num_integral_digits("-inf"), 0);
        assert_eq!(num_integral_digits("infinity"), 0);
        assert_eq!(num_integral_digits("+INF"), 0);
    }

    #[test]
    fn test_num_fractional_digits() {
        assert_eq!(num_fractional_digits("123"), 0);
        assert_eq!(num_fractional_digits("0xff"), 0);
        assert_eq!(num_fractional_digits("123.45"), 2);
        assert_eq!(num_fractional_digits("-0.1"), 1);
        assert_eq!(num_fractional_digits("-.1"), 1);
        assert_eq!(num_fractional_digits("123e4"), 0);
        assert_eq!(num_fractional_digits("123e-4"), 4);
        assert_eq!(num_fractional_digits("123e-1"), 1);
        assert_eq!(num_fractional_digits("-1e-3"), 3);
        assert_eq!(num_fractional_digits("123.45e6"), 0);
        assert_eq!(num_fractional_digits("123.45e1"), 1);
        assert_eq!(num_fractional_digits("123.45e-6"), 8);
        assert_eq!(num_fractional_digits("123.45e-1"), 3);
        assert_eq!(num_fractional_digits("-0.1e0"), 1);
        assert_eq!(num_fractional_digits("-0.1e2"), 0);
        assert_eq!(num_fractional_digits("-.1e0"), 1);
        assert_eq!(num_fractional_digits("-.1e2"), 0);
        assert_eq!(num_fractional_digits("-1.e-3"), 3);
        assert_eq!(num_fractional_digits("-1.0e-4"), 5);
        assert_eq!(num_fractional_digits("-0e0"), 0);
        assert_eq!(num_fractional_digits("-0e-0"), 0);
        assert_eq!(num_fractional_digits("-0e1"), 0);
        assert_eq!(num_fractional_digits("-0e+1"), 0);
        assert_eq!(num_fractional_digits("-0.0e1"), 0);
        assert_eq!(num_fractional_digits("-0.0"), 1);
        assert_eq!(num_fractional_digits("-0e-1"), 1);
        assert_eq!(num_fractional_digits("-0.0e-1"), 2);
        assert_eq!(num_fractional_digits("0xff"), 0);
        assert!(num_fractional_digits_is_none("0xff.1"));
        // an infinite operand sets no precision either (`seq -w 1.50 inf 10.00` is `01.50`,
        // not `01.5000…`)
        assert_eq!(num_fractional_digits("inf"), 0);
        assert_eq!(num_fractional_digits("-infinity"), 0);
    }

    #[test]
    fn test_parse_min_exponents() {
        // Make sure exponents < i64::MIN do not cause errors
        assert!(parse_operand("1e-9223372036854775807").is_ok());
        assert!(parse_operand("1e-9223372036854775808").is_ok());
        assert!(parse_operand("1e-92233720368547758080").is_ok());
    }

    #[test]
    fn test_parse_max_exponents() {
        // Exponents at or beyond i64::MAX cause errors, matching GNU seq
        // (yes: `seq -w 1e9223372036854775807 1` fails on GNU coreutils too).
        assert!(parse_operand("1e9223372036854775807").is_err());
        assert!(parse_operand("1e92233720368547758070").is_err());
    }

    #[test]
    fn long_double_range_matches_gnu() {
        // gvnix additions, recorded from GNU: `1e4932` prints, `1e4933` and `1e5000` are
        // "invalid floating point argument", and an underflow is zero with its sign.
        assert!(parse_operand("1e4932").is_ok());
        assert!(parse_operand("1e4933").is_err());
        assert!(parse_operand("1e5000").is_err());
        assert_eq!(val("1e-9223372036854775808"), "0");
        assert_eq!(val("-1e-922337203685477580800000000"), "-0");
    }

    #[test]
    fn leading_whitespace_is_allowed_trailing_is_not() {
        // ported test_ignore_leading_whitespace / test_trailing_whitespace_error
        assert_eq!(val("   1"), "1");
        assert!(parse_operand("1 ").is_err());
    }
}
