// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// upstream: src/uucore/src/lib/features/parser/parse_time.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//
// gvnix: this is upstream's `parse_time::from_str` — the same job (one `sleep`
// NUMBER[SUFFIX] operand), the same suffix table, the same "smaller than a nanosecond but
// not zero → 1 ns" floor, the same `Duration::MAX` saturation, and the same accept/reject
// set (pinned against GNU coreutils 9.4 by `tests/gnu-diff.yaml`). What is *not* upstream's
// is its numeric core: upstream calls `parser::num_parser::parse`, which with
// `features/extendedbigdecimal` is 1480 lines over the `bigdecimal`, `num-bigint`,
// `num-traits` and `num-derive` crates — dependencies an applet may not take (04 §1,
// spec card §11). The reader below is fresh code over the same grammar; it computes the
// value exactly in integer arithmetic (nanoseconds) instead of over a BigDecimal.
//
// The grammar is glibc `strtod`, which is what GNU `sleep` calls: optional leading
// whitespace, an optional sign, a decimal or hexadecimal floating-point number, or the
// `inf`/`infinity`/`nan` words. The longest match wins, so `0x` alone is the number `0`
// followed by junk, `1e` is the number `1` followed by junk, and whatever comes after the
// number must be one lower-case suffix and the end of the operand.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::time::Duration;

/// The operand is not a GNU `sleep` NUMBER[SUFFIX]. GNU's message is the same for every
/// reason, so nothing is carried out of this module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Invalid;

/// upstream: the `&[('s', 1), ('m', 60), ('h', 60 * 60), ('d', 60 * 60 * 24)]` list in
/// `parse_time::from_str`. Lower case only, at most one, and only directly after the
/// number: GNU rejects `1S`, `1y`, `1sm` and `1 s`.
const SUFFIXES: &[(u8, u32)] = &[(b's', 1), (b'm', 60), (b'h', 60 * 60), (b'd', 60 * 60 * 24)];

/// upstream: `NANOS_PER_SEC`.
const NANOS_PER_SEC: u128 = 1_000_000_000;

/// upstream: `NANOSECOND_DURATION` — a value that is not zero but is below one nanosecond
/// sleeps one nanosecond; `Duration::MAX` is its twin at the other end.
const NANOSECOND: Duration = Duration::from_nanos(1);

/// Past this many nanoseconds the answer is `Duration::MAX` (which is 5.8×10¹¹ s, so no
/// observer can tell a longer interval from an endless one).
const MAX_NS: u128 = u64::MAX as u128;

/// Significant digits kept in a decimal mantissa. 27 already decide the nanosecond for
/// every interval `Duration` can hold; further digits only move the exponent.
const MAX_DEC_DIGITS: usize = 27;

/// Significant digits kept in a hexadecimal mantissa (16 hex digits = 64 bits, which keeps
/// `mant * 86400 * 10⁹` inside a `u128`).
const MAX_HEX_DIGITS: usize = 16;

/// The decimal digits of the IEEE-754 round-to-nearest-even tie point 2⁻¹⁰⁷⁵ × 10³²⁴
/// (half of the smallest subnormal double, 2⁻¹⁰⁷⁴). GNU looks at the sign of the *parsed
/// double*, so a negative operand is valid exactly when its magnitude is at or below this
/// point: `sleep -2e-324` exits 0 and `sleep -3e-324` is an invalid interval, both checked
/// with `cargo xtask gnu-run sleep`.
const TIE_DIGITS: &[u8] = b"24703282292062327208828439643411068618252990130716";

/// The exponent of the round-to-nearest-even tie point 2⁻¹⁰⁷⁵ between 0 and the smallest
/// subnormal double.
const TIE_EXP2: i64 = -1075;

/// A parsed magnitude, as an exact integer mantissa and a power-of-the-base scale.
#[derive(Clone, Copy, Debug)]
enum Magnitude {
    /// `mant * 10^e10`
    Decimal { mant: u128, e10: i64 },
    /// `mant * 2^shift`
    Binary { mant: u128, shift: i64 },
}

impl Magnitude {
    fn mant(&self) -> u128 {
        match *self {
            Magnitude::Decimal { mant, .. } | Magnitude::Binary { mant, .. } => mant,
        }
    }

    /// The value times `mult` (the suffix) in nanoseconds, saturating at `u128::MAX`.
    /// A saturated product is at least 10²⁹ ns here, far past `MAX_NS`, so the saturation
    /// can only ever turn an endless interval into an endless interval.
    fn nanoseconds(&self, mult: u32) -> u128 {
        let m = u128::from(mult);
        match *self {
            Magnitude::Decimal { mant, e10 } => match e10.checked_add(9) {
                Some(e) if e >= 0 => match pow10(u32::try_from(e).unwrap_or(u32::MAX)) {
                    Some(p) => mant.saturating_mul(m).saturating_mul(p),
                    None => u128::MAX,
                },
                Some(e) => match pow10(u32::try_from(e.abs()).unwrap_or(u32::MAX)) {
                    Some(d) => mant.saturating_mul(m) / d,
                    None => 0,
                },
                None => u128::MAX,
            },
            Magnitude::Binary { mant, shift } => {
                let base = mant.saturating_mul(m).saturating_mul(NANOS_PER_SEC);
                match shift {
                    s if s >= 128 => u128::MAX,
                    s if s >= 0 => base
                        .checked_shl(u32::try_from(s).unwrap_or(u32::MAX))
                        .unwrap_or(u128::MAX),
                    s if s <= -128 => 0,
                    s => base >> u32::try_from(-s).unwrap_or(128),
                }
            }
        }
    }

    /// True exactly when the magnitude becomes `0.0` under the round to nearest even that
    /// `strtod` performs (the tie point itself rounds to zero, to even). Compared with
    /// integers only; for a decimal mantissa the comparison uses its first
    /// `MAX_DEC_DIGITS` significant digits, whose only effect is on an operand with more
    /// than that many digits sitting within one part in 10²⁷ of 10⁻³²⁴ seconds.
    fn at_or_below_double_tie(&self) -> bool {
        let mant = self.mant();
        if mant == 0 {
            return true; // `-0`, `-0.0`, `-0x0`: the parsed double is -0.0, not negative
        }
        match *self {
            Magnitude::Binary { shift, .. } => {
                // mant * 2^shift <= 2^-1075, i.e. mant <= 2^(-1075-shift)
                let need = TIE_EXP2.saturating_sub(shift);
                match need.cmp(&0) {
                    Ordering::Less => false,
                    _ if need >= 128 => true,
                    _ => mant <= (1u128 << need),
                }
            }
            Magnitude::Decimal { e10, .. } => {
                let digits = i64::from(dec_digits(mant));
                // mant * 10^e10 is in [10^order, 10^(order+1))
                let order = e10.saturating_add(digits).saturating_sub(1);
                match order.cmp(&-324) {
                    Ordering::Less => true,
                    Ordering::Greater => false,
                    Ordering::Equal => mant <= tie_at(digits),
                }
            }
        }
    }
}

/// The largest `digits`-digit integer at or below the tie point of the decade
/// 10⁻³²⁴: the first `digits` digits of `TIE_DIGITS` (its expansion does not end, so the
/// point itself is never an integer).
fn tie_at(digits: i64) -> u128 {
    let n = usize::try_from(digits).unwrap_or(usize::MAX);
    // A mantissa never has more than MAX_DEC_DIGITS digits, and the loop below would
    // overflow a u128 past 38 of them; any longer mantissa is far above the tie point.
    if n > TIE_DIGITS.len() || n > 38 {
        return u128::MAX;
    }
    let mut v: u128 = 0;
    for d in &TIE_DIGITS[..n] {
        v = v * 10 + u128::from(d - b'0');
    }
    v
}

/// Number of decimal digits of a non-zero value.
fn dec_digits(mut v: u128) -> u32 {
    let mut n = 0;
    while v != 0 {
        v /= 10;
        n += 1;
    }
    n
}

/// `10^n`, or `None` past what a `u128` holds.
fn pow10(n: u32) -> Option<u128> {
    const POWS: &[u128] = &[
        1,
        10,
        100,
        1_000,
        10_000,
        100_000,
        1_000_000,
        10_000_000,
        100_000_000,
        1_000_000_000,
        10_000_000_000,
        100_000_000_000,
        1_000_000_000_000,
        10_000_000_000_000,
        100_000_000_000_000,
        1_000_000_000_000_000,
        10_000_000_000_000_000,
        100_000_000_000_000_000,
        1_000_000_000_000_000_000,
        10_000_000_000_000_000_000,
        100_000_000_000_000_000_000,
        1_000_000_000_000_000_000_000,
        10_000_000_000_000_000_000_000,
        100_000_000_000_000_000_000_000,
        1_000_000_000_000_000_000_000_000,
        10_000_000_000_000_000_000_000_000,
        100_000_000_000_000_000_000_000_000,
    ];
    POWS.get(usize::try_from(n).unwrap_or(usize::MAX)).copied()
}

/// Parse one `sleep` operand into the interval it names.
pub fn from_str(operand: &OsStr) -> Result<Duration, Invalid> {
    let b = operand.as_encoded_bytes();
    let mut i = skip_space(b, 0);
    let negative = match b.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };

    // `inf`/`infinity`, then `nan` — upstream's `parse_special_value` with the same
    // longest-first order. GNU accepts either case for the word, rejects a negative
    // infinity, rejects `nan` in all its spellings, and allows only a lower-case suffix
    // after the word.
    if let Some(rest) = word_ci(b, i, "infinity").or_else(|| word_ci(b, i, "inf")) {
        if negative {
            return Err(Invalid);
        }
        return match suffix(b, rest) {
            Some((end, _)) if end == b.len() => Ok(Duration::MAX),
            _ => Err(Invalid),
        };
    }
    if word_ci(b, i, "nan").is_some() {
        return Err(Invalid);
    }

    // A number: hexadecimal first (so `0x1` is 1), falling back to decimal when the `0x`
    // prefix has no digits after it — `strtod`'s longest match, which is why GNU calls
    // `0x` invalid and `0` zero.
    let found = match b.get(i..i + 2) {
        Some([b'0', b'x' | b'X']) => number(b, i + 2, 16, b'p', MAX_HEX_DIGITS)
            .or_else(|| number(b, i, 10, b'e', MAX_DEC_DIGITS)),
        _ => number(b, i, 10, b'e', MAX_DEC_DIGITS),
    };
    let Some((value, next)) = found else {
        return Err(Invalid);
    };
    let Some((end, mult)) = suffix(b, next) else {
        return Err(Invalid);
    };
    if end != b.len() {
        return Err(Invalid);
    }

    // GNU rejects a negative interval, tested on the parsed double: `-1e-500` is valid
    // because its magnitude is `0.0`, and `-0.0000000001` is not.
    if negative && !value.at_or_below_double_tie() {
        return Err(Invalid);
    }

    let ns = value.nanoseconds(mult);
    if value.mant() == 0 {
        return Ok(Duration::ZERO); // upstream: `0`, `-0`, `0.0`, `0x0` sleep not at all
    }
    if ns == 0 {
        return Ok(NANOSECOND); // upstream's floor for a sub-nanosecond interval
    }
    if ns > MAX_NS {
        return Ok(Duration::MAX); // upstream's saturation
    }
    Ok(Duration::new(
        u64::try_from(ns / NANOS_PER_SEC).unwrap_or(u64::MAX),
        u32::try_from(ns % NANOS_PER_SEC).unwrap_or(0),
    ))
}

/// `C` `isspace`, which is what `strtod` skips. Note the vertical tab: GNU accepts
/// `\v0.1s`, while Rust's `is_ascii_whitespace` (and upstream's `trim_ascii_start`) do not
//  treat 0x0B as space — see UPSTREAM.md, "Upstream bugs found".
fn skip_space(b: &[u8], mut i: usize) -> usize {
    while matches!(
        b.get(i),
        Some(b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
    ) {
        i += 1;
    }
    i
}

/// `s` at `i`, case-insensitively; the position after it, or `None` if it is not there.
fn word_ci(b: &[u8], i: usize, s: &str) -> Option<usize> {
    let w = s.as_bytes();
    if i + w.len() > b.len() {
        return None;
    }
    if b[i..i + w.len()]
        .iter()
        .zip(w)
        .all(|(c, e)| c.to_ascii_lowercase() == *e)
    {
        Some(i + w.len())
    } else {
        None
    }
}

/// The optional `s`/`m`/`h`/`d` multiplier: (position after it, multiplier). No suffix is
/// the multiplier 1; a character that is not a suffix ends the parse.
fn suffix(b: &[u8], i: usize) -> Option<(usize, u32)> {
    match b.get(i) {
        None => Some((i, 1)),
        Some(c) => SUFFIXES
            .iter()
            .find(|(s, _)| s == c)
            .map(|(_, m)| (i + 1, *m)),
    }
}

/// A base-`radix` floating-point number at `i`: `digits[.digits]` or `.digits`, then an
/// optional exponent introduced by `exp` (its upper case is accepted too; the exponent is
/// counted in the base C99 gives it — decimal for `e`, binary for `p`). Returns the
/// magnitude and the position after the number, or `None` when there is no digit. An
/// exponent letter with no digits after it is *not* consumed, which is what makes `1e` and
/// `0x1p` invalid for GNU and for us.
fn number(
    b: &[u8],
    i: usize,
    radix: u32,
    exp: u8,
    max_digits: usize,
) -> Option<(Magnitude, usize)> {
    let int_start = i;
    let int_end = take_digits(b, i, radix);
    let (frac_start, frac_end) = if b.get(int_end) == Some(&b'.') {
        let e = take_digits(b, int_end + 1, radix);
        (int_end + 1, e)
    } else {
        (int_end, int_end)
    };
    let frac_len = frac_end - frac_start;
    if int_end - int_start + frac_len == 0 {
        return None;
    }
    let mut e: i64 = 0;
    let mut end = frac_end;
    if matches!(b.get(frac_end), Some(c) if *c == exp || *c == exp.to_ascii_uppercase())
        && let Some((v, after)) = exponent(b, frac_end + 1)
    {
        e = v;
        end = after;
    }
    let (mant, dropped) = fold_digits(
        b,
        (int_start, int_end),
        (frac_start, frac_end),
        radix,
        max_digits,
    );
    // The scale. A dropped digit and a digit past the point move it by one unit of the
    // base per digit; the exponent letter's base is C99's, decimal for `e` and binary for
    // `p` (which is why `0x1.8p3` is 1.5 × 2³ = 12, not 1.5 × 16³).
    let adj = (i64::try_from(dropped).unwrap_or(i64::MAX)
        - i64::try_from(frac_len).unwrap_or(i64::MAX))
    .clamp(-1_000_000_000, 1_000_000_000);
    let value = if radix == 16 {
        Magnitude::Binary {
            mant,
            shift: e.saturating_add(adj.saturating_mul(4)),
        }
    } else {
        Magnitude::Decimal {
            mant,
            e10: e.saturating_add(adj),
        }
    };
    Some((value, end))
}

/// Counts the digits of `radix` at `i`: the position after them.
fn take_digits(b: &[u8], mut i: usize, radix: u32) -> usize {
    while i < b.len() && digit_of(b[i], radix).is_some() {
        i += 1;
    }
    i
}

/// The value of `c` as a digit of `radix`, or `None`.
fn digit_of(c: u8, radix: u32) -> Option<u32> {
    let d = match c {
        b'0'..=b'9' => u32::from(c - b'0'),
        b'a'..=b'f' => u32::from(c - b'a') + 10,
        b'A'..=b'F' => u32::from(c - b'A') + 10,
        _ => return None,
    };
    (d < radix).then_some(d)
}

/// `[+-]?digits`, saturated; `None` without a digit.
fn exponent(b: &[u8], mut i: usize) -> Option<(i64, usize)> {
    let neg = match b.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let start = i;
    let mut v: i64 = 0;
    while let Some(c @ b'0'..=b'9') = b.get(i) {
        v = v.saturating_mul(10).saturating_add(i64::from(c - b'0'));
        i += 1;
    }
    if i == start {
        return None;
    }
    Some((if neg { -v } else { v }, i))
}

/// Builds the mantissa from the digits in the two ranges, dropping leading zeros and any
/// digit beyond `max` (each dropped digit is reported, so the caller can fold it into the
/// exponent).
fn fold_digits(
    b: &[u8],
    (a0, a1): (usize, usize),
    (c0, c1): (usize, usize),
    radix: u32,
    max: usize,
) -> (u128, usize) {
    let r = u128::from(radix);
    let mut m: u128 = 0;
    let mut kept = 0usize;
    let mut dropped = 0usize;
    let mut leading = true;
    for range in [(a0, a1), (c0, c1)] {
        for c in &b[range.0..range.1] {
            let Some(d) = digit_of(*c, radix) else {
                continue;
            };
            if d == 0 && leading {
                continue;
            }
            leading = false;
            if kept < max {
                m = m * r + u128::from(d);
                kept += 1;
            } else {
                dropped += 1;
            }
        }
    }
    (m, dropped)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The interval one operand names. Every expectation here is what the pinned GNU
    /// coreutils 9.4 does with the same operand — checked with
    /// `cargo xtask gnu-run sleep -- <operand>`.
    fn d(s: &str) -> Result<Duration, Invalid> {
        from_str(OsStr::new(s))
    }

    fn ok(s: &str) -> Duration {
        d(s).unwrap_or_else(|e| panic!("{s:?} must parse: {e:?}"))
    }

    fn bad(s: &str) {
        assert_eq!(d(s), Err(Invalid), "{s:?} must be rejected");
    }

    #[test]
    fn plain_seconds() {
        assert_eq!(ok("0"), Duration::ZERO);
        assert_eq!(ok("1"), Duration::from_secs(1));
        assert_eq!(ok("90"), Duration::from_secs(90));
        assert_eq!(ok("0.5"), Duration::from_millis(500));
        assert_eq!(ok(".5"), Duration::from_millis(500));
        assert_eq!(ok("5."), Duration::from_secs(5));
        assert_eq!(ok("+1"), Duration::from_secs(1));
        assert_eq!(ok("-0"), Duration::ZERO);
        assert_eq!(ok("-0.0"), Duration::ZERO);
    }

    #[test]
    fn suffixes_are_the_gnu_multipliers() {
        assert_eq!(ok("2s"), Duration::from_secs(2));
        assert_eq!(ok("1m"), Duration::from_secs(60));
        assert_eq!(ok("1h"), Duration::from_secs(3600));
        assert_eq!(ok("1d"), Duration::from_secs(86400));
        assert_eq!(ok("0.001m"), Duration::from_millis(60));
        assert_eq!(ok("0.0001h"), Duration::from_millis(360));
        // spec card §2: the exact fractions of the required golden case
        assert_eq!(ok("0.001m") + ok("0.01s"), Duration::from_millis(70));
    }

    #[test]
    fn exponents_work() {
        assert_eq!(ok("1e2"), Duration::from_secs(100));
        assert_eq!(ok("1E2"), Duration::from_secs(100));
        assert_eq!(ok("1e+2"), Duration::from_secs(100));
        assert_eq!(ok("1e-2"), Duration::from_millis(10));
        assert_eq!(ok("1.e3"), Duration::from_secs(1000));
        assert_eq!(ok(".5e-1"), Duration::from_millis(50));
    }

    #[test]
    fn hexadecimal_floats_are_gnu_strtod() {
        assert_eq!(ok("0x1"), Duration::from_secs(1));
        assert_eq!(ok("0x1e"), Duration::from_secs(30));
        assert_eq!(ok("0x0"), Duration::ZERO);
        assert_eq!(ok("0x1.8p3"), Duration::from_secs(12));
        assert_eq!(ok("0x1.8p+3"), Duration::from_secs(12));
        assert_eq!(ok("0x0.1p4"), Duration::from_secs(1));
        assert_eq!(ok("0X1P-4"), Duration::from_micros(62_500));
        assert_eq!(ok("0x.8"), Duration::from_millis(500));
        assert_eq!(ok("0x.8p2"), Duration::from_secs(2));
        assert_eq!(ok("0x1p-1000000"), NANOSECOND);
        bad("0x");
        bad("0xg");
        bad("0x1p");
        bad("0b1");
        bad("0o10");
    }

    #[test]
    fn infinity_is_endless_and_nan_is_no_interval() {
        assert_eq!(ok("inf"), Duration::MAX);
        assert_eq!(ok("INF"), Duration::MAX);
        assert_eq!(ok("Infinity"), Duration::MAX);
        assert_eq!(ok("infs"), Duration::MAX);
        assert_eq!(ok("infd"), Duration::MAX);
        assert_eq!(ok("infinityh"), Duration::MAX);
        assert_eq!(ok("+inf"), Duration::MAX);
        bad("-inf");
        bad("-infinity");
        bad("infD");
        bad("INFD");
        bad("infy");
        bad("inf.");
        bad(".inf");
        bad("nan");
        bad("NaN");
        bad("nanh");
    }

    #[test]
    fn whitespace_only_before_the_number() {
        assert_eq!(ok(" 0.1s"), Duration::from_millis(100));
        assert_eq!(ok("\t0.1s"), Duration::from_millis(100));
        assert_eq!(ok("\u{b}0.1s"), Duration::from_millis(100)); // GNU: C isspace
        assert_eq!(ok("\u{c}0.1s"), Duration::from_millis(100));
        bad("0.1s ");
        bad(" ");
        bad("\t");
        bad("\n");
        bad("1 s");
    }

    #[test]
    fn suffixes_are_lower_case_and_only_one() {
        for s in ["1S", "1M", "1H", "1D", "1y", "1sm", "1s0", "1s.", "d", "s"] {
            bad(s);
        }
    }

    #[test]
    fn a_negative_interval_is_rejected() {
        for s in ["-1", "-1s", "-.5", "-1e-10", "-0x0.1", "-3e-324", "-1e-323"] {
            bad(s);
        }
        // GNU tests the parsed double, so a magnitude that rounds to 0.0 is not negative;
        // each of these is a sub-nanosecond interval, so it sleeps 1 ns (which is 0 for any
        // observer). `sleep -2e-324` exits 0, `sleep -3e-324` is rejected.
        for s in [
            "-2e-324",
            "-1e-324",
            "-1e-500",
            "-0x1p-1075",
            "-0x0.8p-1074",
        ] {
            assert_eq!(d(s), Ok(NANOSECOND), "{s:?}");
        }
        assert_eq!(ok("-0x0"), Duration::ZERO);
        assert_eq!(ok("-0e5"), Duration::ZERO);
    }

    #[test]
    fn absurd_magnitudes_saturate_and_tiny_ones_floor() {
        for s in [
            "1e300",
            "99999999999999999999999999999",
            "1e6666666666668320",
            "9223372036854775808",
            "1e92233720368547758080",
        ] {
            assert_eq!(ok(s), Duration::MAX, "{s:?}");
        }
        for s in [
            "1e-10",
            "0.0000000001",
            "0.000000000000000000001",
            "0x1p-1000",
        ] {
            assert_eq!(ok(s), NANOSECOND, "{s:?}");
        }
        assert_eq!(ok("0.000000000000000000000000001"), NANOSECOND);
    }

    /// The exact value is kept: an interval is not rounded to anything coarser than a
    /// nanosecond, so `sleep 0.01` sleeps exactly ten milliseconds (G7 timing cases).
    #[test]
    fn nanoseconds_are_exact() {
        assert_eq!(ok("0.01"), Duration::from_micros(10_000));
        assert_eq!(ok("0.000000001"), Duration::from_nanos(1));
        assert_eq!(ok("0.0000000009"), Duration::from_nanos(1));
        assert_eq!(ok("0.0000000015"), Duration::from_nanos(1));
        assert_eq!(ok("1e-6"), Duration::from_micros(1));
        assert_eq!(ok("1.5s"), Duration::from_millis(1500));
    }

    /// A G9 finding: an exponent spelled out to hundreds of nines saturates the exponent
    /// counter, and the magnitude comparisons must not overflow with it. GNU rejects the
    /// negative one (`cargo xtask gnu-run sleep -- -5486048024e999…9`) and sleeps forever
    /// for the positive one.
    #[test]
    fn a_huge_exponent_written_out_does_not_break_the_comparisons() {
        let big = format!("5486048024e{}", "9".repeat(40));
        assert_eq!(ok(&big), Duration::MAX);
        assert_eq!(d(&format!("-{big}")), Err(Invalid));
        let huge_exp = format!("1e{}", "9".repeat(30));
        assert_eq!(ok(&huge_exp), Duration::MAX);
        assert_eq!(d(&format!("-{huge_exp}")), Err(Invalid));
        assert_eq!(ok(&format!("0x1p{}", "7".repeat(30))), Duration::MAX);
        assert_eq!(d(&format!("-0x1p{}", "7".repeat(30))), Err(Invalid));
        // a point after an exponent is not a number (`strtod` stops at the exponent)
        bad(&format!("{huge_exp}.5"));
        // the other end: an exponent of the same size pointing the other way underflows to
        // 0.0, so `-1e-999…` is not a negative interval either (GNU exits 0 for both)
        assert_eq!(ok(&format!("1e-{}", "9".repeat(30))), NANOSECOND);
        assert_eq!(ok(&format!("-1e-{}", "9".repeat(30))), NANOSECOND);
    }

    #[test]
    fn anything_else_is_not_an_interval() {
        for s in [
            "", "x", ".", "..", "1.2.3", "12abc3s", "1e", "10€", "\u{ff}1", "--", "-",
        ] {
            bad(s);
        }
    }

    /// An operand that is not UTF-8 is its bytes: it is never a number, and the applet
    /// quotes the bytes it was given.
    #[test]
    fn invalid_utf8_is_rejected_as_bytes() {
        assert_eq!(d("\u{ff}"), Err(Invalid));
        assert_eq!(d("1\u{ff}"), Err(Invalid));
    }
}
