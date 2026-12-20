//! Numeric arguments and the values they name.
//!
//! GNU 9.4 `printf.c` builds every numeric conversion through one macro, `STRTOX`
//! (src/printf.c:161-205): the `'c`/`"c` character-constant rule first, then `strtoimax`
//! (base 0) for `%d`/`%i`, `strtoumax` for `%o`/`%u`/`%x`/`%X`, and `cl_strtold` for
//! `%a %e %f %g` and their uppercase forms — and then `verify_numeric` (src/printf.c:143-159)
//! decides what to report. So a float conversion always works on an x86 80-bit `long
//! double`: a 64-bit significand times a power of two. That is the value model here, kept
//! exactly — which is why `printf '%.30f' 0.1` prints `0.100000000000000000001355252716`,
//! the long double, and not the decimal the argument spelled.
//!
//! Fresh code: upstream keeps the argument's own decimal value (`uucore`'s
//! `ExtendedBigDecimal`, `vendor/uutils-coreutils/src/uucore/src/lib/features/format/argument.rs:28-60`),
//! which is provably not GNU's — upstream's own test says so
//! (`vendor/uutils-coreutils/tests/by-util/test_printf.rs:1213-1221`) — and `bigdecimal`
//! is not an allowed dependency (04 §1). See UPSTREAM.md.

use crate::big::{Big, divmod, pow5};

/// Significant bits of an x86 80-bit `long double`.
pub const SIG_BITS: usize = 64;
/// The largest and smallest normal binary exponents.
pub const MAX_BIN_EXP: i64 = 16383;
pub const MIN_BIN_EXP: i64 = -16382;
/// A subnormal value is its mantissa field times 2^SUB_EXP (the subnormal grid sits one
/// binade above the smallest normal, as IEEE 754 requires).
pub const SUB_EXP: i64 = -16445;
/// An argument with more significant digits than this is truncated with a sticky bit.
/// No value inside the long-double range needs more, so this is only reachable for an
/// argument that is out of range anyway (see NOTES.md).
const MAX_DIGITS: usize = 12_000;

/// A long double, exactly: `neg × mant × 2^exp`.
///
/// `Fin` holds the value in canonical machine form: a normal has `mant` with exactly
/// [`SIG_BITS`] bits and `exp = top_bit + 1 - SIG_BITS`; a subnormal has the mantissa
/// field (`mant < 1 << 63`) with `exp == SUB_EXP`. That canonical form is what `%a`
/// prints: GNU writes `0x8p-3` for 1, not `0x1p+0`, because it prints the raw significand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ld {
    Zero { neg: bool },
    Fin { neg: bool, mant: u128, exp: i64 },
    Inf { neg: bool },
    Nan { neg: bool },
}

impl Ld {
    pub fn neg(&self) -> bool {
        match self {
            Ld::Zero { neg } | Ld::Fin { neg, .. } | Ld::Inf { neg } | Ld::Nan { neg } => *neg,
        }
    }

    pub fn is_finite(&self) -> bool {
        matches!(self, Ld::Zero { .. } | Ld::Fin { .. })
    }

    pub fn is_zero(&self) -> bool {
        matches!(self, Ld::Zero { .. })
    }

    /// The exact decimal digits of this value ([`digits_of`]), ignoring its sign: the
    /// conversions take the sign separately, as glibc does.
    pub fn digits(&self) -> Digits {
        digits_of(match *self {
            Ld::Fin {
                neg: true,
                mant,
                exp,
            } => Ld::Fin {
                neg: false,
                mant,
                exp,
            },
            other => other,
        })
    }
}

/// What `verify_numeric` would report for an argument, in GNU's own order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diag {
    /// `errno` is set: `printf: ‘x’: Numerical result out of range`.
    Range,
    /// Nothing was converted: `printf: ‘x’: expected a numeric value`.
    ExpectedNumeric,
    /// The text continued: `printf: ‘x’: value not completely converted`.
    NotConverted,
}

/// A converted argument: the value, where the text stopped, and whether `errno` was set.
#[derive(Clone, Debug)]
pub struct Num<T> {
    pub value: T,
    pub end: usize,
    pub range_error: bool,
    /// Set when the argument was a `'c`/`"c` character constant with text after it: GNU
    /// warns `warning: <rest>: character(s) following character constant have been
    /// ignored` and still exits 0.
    pub char_rest: Option<Vec<u8>>,
}

impl<T> Num<T> {
    /// The diagnostic GNU prints for this argument, if any.
    pub fn diag(&self, arg: &[u8]) -> Option<Diag> {
        if self.range_error {
            return Some(Diag::Range);
        }
        if self.end < arg.len() {
            return Some(if self.end == 0 {
                Diag::ExpectedNumeric
            } else {
                Diag::NotConverted
            });
        }
        None
    }
}

/// Which of GNU's three conversions to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `strtoimax`, base 0 — `%d`, `%i`.
    Signed,
    /// `strtoumax`, base 0 — `%o`, `%u`, `%x`, `%X`.
    Unsigned,
}

fn is_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

fn skip_ws(s: &[u8]) -> usize {
    let mut i = 0;
    while i < s.len() && is_ws(s[i]) {
        i += 1;
    }
    i
}

fn digit_of(c: u8, base: u32) -> Option<u32> {
    let d = match c {
        b'0'..=b'9' => u32::from(c - b'0'),
        b'a'..=b'z' => u32::from(c - b'a') + 10,
        b'A'..=b'Z' => u32::from(c - b'A') + 10,
        _ => return None,
    };
    (d < base).then_some(d)
}

/// The `'c` / `"c` character constant that GNU's STRTOX checks before any numeric parse.
/// It takes the byte after the quote; where another character follows, it decodes a whole
/// one — what `mbrtowc` does in a multi-byte locale (`src/printf.c:173` asks `MB_CUR_MAX >
/// 1` first). gvnix decodes UTF-8 whatever `LC_ALL`/`LC_CTYPE`/`LANG` say: the project
/// behaves as the pinned C.UTF-8 everywhere (approved deviation 3, NOTES.md; the same
/// ruling wc records at applets/wc/NOTES.md:240-245, applied in cut and tr).
///
/// Returns the value and the text that followed it. `None` means the argument is not a
/// character constant — a lone quote converts nothing.
pub fn char_const(arg: &[u8]) -> Option<(u32, Option<Vec<u8>>)> {
    let first = *arg.first()?;
    if first != b'\'' && first != b'"' {
        return None;
    }
    let rest = &arg[1..];
    let ch = *rest.first()?;
    let mut val = u32::from(ch);
    let mut n = 1usize;
    if rest.len() > 1
        && let Some((cp, len)) = utf8_char(rest)
    {
        val = cp;
        n = len;
    }
    let after = &rest[n..];
    Some((val, (!after.is_empty()).then(|| after.to_vec())))
}

/// The code point and length of the UTF-8 character at the start of `b`, the way glibc's
/// `mbrtowc` decodes one in a UTF-8 locale: no overlong forms, no surrogates, nothing
/// above U+10FFFF.
fn utf8_char(b: &[u8]) -> Option<(u32, usize)> {
    let (len, mut cp, lo, hi) = match b[0] {
        0x00..=0x7f => (1, u32::from(b[0]), 0u32, 0x7f),
        0xc2..=0xdf => (2, u32::from(b[0] & 0x1f), 0x80, 0x7ff),
        0xe0..=0xef => (3, u32::from(b[0] & 0x0f), 0x800, 0xffff),
        0xf0..=0xf4 => (4, u32::from(b[0] & 0x07), 0x1_0000, 0x10_ffff),
        _ => return None,
    };
    if b.len() < len {
        return None;
    }
    for &c in &b[1..len] {
        if !(0x80..=0xbf).contains(&c) {
            return None;
        }
        cp = cp << 6 | u32::from(c & 0x3f);
    }
    if cp < lo || cp > hi || (0xd800..=0xdfff).contains(&cp) {
        return None; // overlong, out of range, or a surrogate half
    }
    Some((cp, len))
}

// ---------------------------------------------------------------------------------------
// integers: glibc's strtoimax / strtoumax with base 0
// ---------------------------------------------------------------------------------------

struct IntScan {
    /// The magnitude, saturated well past 2^64 so the caller can see "too big".
    mag: u128,
    neg: bool,
    end: usize,
}

/// A base-0 integer as `strtol` reads one: white space, at most one sign, then `0x` hex,
/// `0b` binary (glibc accepts the binary prefix with base 0), a leading `0` for octal, or
/// decimal. `None` when there are no digits, which is where glibc leaves `endptr`.
fn scan_int(s: &[u8]) -> Option<IntScan> {
    let mut i = skip_ws(s);
    let neg = match s.get(i) {
        Some(b'+') | Some(b'-') => {
            let n = s[i] == b'-';
            i += 1;
            n
        }
        _ => false,
    };
    let mut base = 10u32;
    if s.get(i) == Some(&b'0') {
        let nx = s.get(i + 1).copied().unwrap_or(0);
        let after = s.get(i + 2).copied().unwrap_or(0);
        if (nx == b'x' || nx == b'X') && digit_of(after, 16).is_some() {
            base = 16;
            i += 2;
        } else if (nx == b'b' || nx == b'B') && digit_of(after, 2).is_some() {
            base = 2;
            i += 2;
        } else {
            base = 8;
        }
    }
    let mut mag = 0u128;
    let mut count = 0usize;
    while let Some(d) = s.get(i).and_then(|&c| digit_of(c, base)) {
        if mag < (1u128 << 80) {
            mag = mag * u128::from(base) + u128::from(d);
        }
        i += 1;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    Some(IntScan { mag, neg, end: i })
}

/// A base-0 integer argument, converted as `strtoimax` (for [`Kind::Signed`]) or
/// `strtoumax` (for [`Kind::Unsigned`]) would be. The result is kept as an unsigned
/// magnitude with the sign recovered from `neg` at print time, which is what GNU's
/// `intmax_t`/`uintmax_t` values mean to the formatter.
pub fn parse_int(s: &[u8], kind: Kind) -> Num<IntValue> {
    if let Some((v, rest)) = char_const(s) {
        return Num {
            value: IntValue {
                neg: false,
                mag: u128::from(v),
            },
            end: s.len(),
            range_error: false,
            char_rest: rest,
        };
    }
    let Some(scan) = scan_int(s) else {
        return Num {
            value: IntValue { neg: false, mag: 0 },
            end: 0,
            range_error: false,
            char_rest: None,
        };
    };
    // strtoimax: [-2^63, 2^63-1]. strtoumax: [0, 2^64-1], with a negative value wrapping
    // — but only up to a magnitude of 2^64-1, which is what GNU answers: `-1…615` wraps
    // to 1, `-1…616` is out of range.
    let limit = match kind {
        Kind::Signed if scan.neg => 1u128 << 63,
        Kind::Signed => (1u128 << 63) - 1,
        Kind::Unsigned => (1u128 << 64) - 1,
    };
    let over = scan.mag > limit;
    let value = if over {
        // strtoimax saturates at the type's bound; strtoumax at its maximum, whichever
        // way the argument went over.
        if kind == Kind::Signed {
            IntValue {
                neg: scan.neg,
                mag: if scan.neg {
                    1u128 << 63
                } else {
                    (1u128 << 63) - 1
                },
            }
        } else {
            IntValue {
                neg: false,
                mag: (1u128 << 64) - 1,
            }
        }
    } else {
        IntValue {
            neg: scan.neg,
            mag: scan.mag,
        }
    };
    Num {
        value,
        end: scan.end,
        range_error: over,
        char_rest: None,
    }
}

/// An integer value as its sign and magnitude, which is how the formatter wants it
/// (`%x` of -1 prints the two's-complement bits, `%d` prints a sign and the magnitude).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntValue {
    pub neg: bool,
    pub mag: u128,
}

impl IntValue {
    /// The value truncated to 64 bits, which is what an unsigned conversion prints.
    pub fn unsigned64(&self) -> u64 {
        let m = self.mag as u64;
        if self.neg {
            0u64.wrapping_sub(m) // strtoumax wraps a negative value
        } else {
            m
        }
    }

    /// The value as a signed 64-bit integer (two's complement), which is what `%d`/`%i`
    /// print.
    pub fn signed64(&self) -> i64 {
        let m = self.mag as i64;
        if self.neg { m.wrapping_neg() } else { m }
    }
}

// ---------------------------------------------------------------------------------------
// long doubles: glibc's strtold
// ---------------------------------------------------------------------------------------

/// A value held as `(q + r/p) × 2^e` with exact integers: `q` holds the significant bits
/// gathered so far, `r/p` is the remaining proper fraction, and `sticky` says more
/// nonzero digits were left behind. That is enough to round exactly.
struct Exact {
    q: Big,
    p: Big,
    r: Big,
    sticky: bool,
    e: i64,
}

/// A long-double argument, as `strtold` converts one.
pub fn parse_float(s: &[u8]) -> Num<Ld> {
    if let Some((v, rest)) = char_const(s) {
        // The character code as a long double: an integer, exactly representable, and in
        // the canonical form `Ld` keeps — a significand of exactly `SIG_BITS` bits.
        // `u32 << (SIG_BITS - 1)` is 70 bits for `'a`, and `%a` of that prints the raw
        // bits (`0x3.08p+5`) where glibc prints `0xc.2p+3`.
        let value = if v == 0 {
            Ld::Zero { neg: false }
        } else {
            let bl = i64::from(32 - v.leading_zeros());
            Ld::Fin {
                neg: false,
                mant: u128::from(v) << (SIG_BITS as i64 - bl) as usize,
                exp: bl - SIG_BITS as i64,
            }
        };
        return Num {
            value,
            end: s.len(),
            range_error: false,
            char_rest: rest,
        };
    }
    let mut i = skip_ws(s);
    let neg = match s.get(i) {
        Some(b'+') | Some(b'-') => {
            let n = s[i] == b'-';
            i += 1;
            n
        }
        _ => false,
    };
    let mut out = Num {
        value: Ld::Zero { neg },
        end: 0,
        range_error: false,
        char_rest: None,
    };
    // glibc accepts `inf`, `infinity` and `nan(chars)` case-insensitively.
    if ci_prefix(s, i, b"infinity") {
        out.value = Ld::Inf { neg };
        out.stop(i + 8, s);
        return out;
    }
    if ci_prefix(s, i, b"inf") {
        out.value = Ld::Inf { neg };
        out.stop(i + 3, s);
        return out;
    }
    if ci_prefix(s, i, b"nan") {
        let mut j = i + 3;
        // `nan(chars)` is taken only when the closing parenthesis is there.
        if s.get(j) == Some(&b'(')
            && let Some(k) = s[j..].iter().position(|&c| c == b')')
        {
            j += k + 1;
        }
        out.value = Ld::Nan { neg };
        out.stop(j, s);
        return out;
    }
    // hex float: 0x digits [ . digits ] [ p ± digits ]
    if let Some(hex) = scan_hex(s, i) {
        let v = round_exact(
            Exact {
                q: hex.big(),
                p: Big::one(),
                r: Big::zero(),
                sticky: false,
                e: hex.exp2,
            },
            neg,
        );
        out.value = v.0;
        out.range_error = v.1;
        out.stop(hex.end, s);
        return out;
    }
    // decimal: digits [ . digits ] [ eE ± digits ]
    let mut j = i;
    let mut int_digits: Vec<u8> = Vec::new();
    while s.get(j).is_some_and(|c| c.is_ascii_digit()) {
        int_digits.push(s[j]);
        j += 1;
    }
    let mut frac_digits: Vec<u8> = Vec::new();
    if s.get(j) == Some(&b'.') {
        let mut k = j + 1;
        while s.get(k).is_some_and(|c| c.is_ascii_digit()) {
            frac_digits.push(s[k]);
            k += 1;
        }
        if !int_digits.is_empty() || !frac_digits.is_empty() {
            j = k;
        }
    }
    if int_digits.is_empty() && frac_digits.is_empty() {
        // nothing was converted: glibc leaves endptr at the start *and* returns a plain
        // +0 — a leading `-` is not taken (`printf '%f' '-.'` prints 0.000000).
        out.value = Ld::Zero { neg: false };
        return out;
    }
    let mut exp10: i64 = 0;
    let mut end = j;
    if matches!(s.get(j), Some(b'e') | Some(b'E')) {
        let mut k = j + 1;
        let esign = match s.get(k) {
            Some(b'+') | Some(b'-') => {
                let n = s[k] == b'-';
                k += 1;
                n
            }
            _ => false,
        };
        let mut v: i64 = 0;
        let mut nd = 0usize;
        while s.get(k).is_some_and(|c| c.is_ascii_digit()) {
            nd += 1;
            if v < 1_000_000_000 {
                v = v * 10 + i64::from(s[k] - b'0');
            }
            k += 1;
        }
        if nd > 0 {
            exp10 = if esign { -v } else { v };
            end = k;
        }
    }
    let mut digits = int_digits;
    digits.extend_from_slice(&frac_digits);
    let mut dec = exp10 - frac_digits.len() as i64;
    while digits.first() == Some(&b'0') {
        digits.remove(0);
    }
    while digits.last() == Some(&b'0') {
        digits.pop();
        dec += 1;
    }
    if digits.is_empty() {
        // zero: no range error, whatever the exponent said
        out.value = Ld::Zero { neg };
        out.stop(end, s);
        return out;
    }
    let mut sticky = false;
    if digits.len() > MAX_DIGITS {
        sticky = digits[MAX_DIGITS..].iter().any(|&d| d != b'0');
        digits.truncate(MAX_DIGITS);
    }
    let v = from_decimal(&digits, dec, sticky, neg);
    out.value = v.0;
    out.range_error = v.1;
    out.stop(end, s);
    out
}

impl<T> Num<T> {
    fn stop(&mut self, at: usize, _s: &[u8]) {
        self.end = at;
    }
}

fn ci_prefix(s: &[u8], at: usize, word: &[u8]) -> bool {
    match s.get(at..) {
        Some(rest) => rest.len() >= word.len() && rest[..word.len()].eq_ignore_ascii_case(word),
        None => false,
    }
}

struct HexScan {
    digits: Vec<u8>,
    exp2: i64,
    end: usize,
}

impl HexScan {
    fn big(&self) -> Big {
        let mut m = Big::zero();
        for &d in &self.digits {
            m.mul_small(16);
            m.add_small(u32::from(d));
        }
        m
    }
}

/// A hexadecimal float operand. `0x` with no hex digit is *not* one: glibc then parses
/// the plain `0` and stops at the `x`, which is why `printf '%f' 0x` answers 0 and
/// reports a value not completely converted.
fn scan_hex(s: &[u8], at: usize) -> Option<HexScan> {
    if !(s.get(at) == Some(&b'0') && matches!(s.get(at + 1), Some(b'x') | Some(b'X'))) {
        return None;
    }
    let mut i = at + 2;
    let mut digits: Vec<u8> = Vec::new();
    let mut nint = 0usize;
    let mut nfrac = 0usize;
    while let Some(d) = s.get(i).and_then(|&c| digit_of(c, 16)) {
        digits.push(d as u8);
        nint += 1;
        i += 1;
    }
    if s.get(i) == Some(&b'.') {
        let mut k = i + 1;
        while let Some(d) = s.get(k).and_then(|&c| digit_of(c, 16)) {
            digits.push(d as u8);
            nfrac += 1;
            k += 1;
        }
        // glibc's hex reader takes the point when either side has a digit, exactly as it
        // does for a decimal: `0x5.` and `0x5.p3` are hex floats, and the exponent of the
        // second applies to the whole thing (`0x5.p3` is 40). `0x.` and `0x.p3` have no
        // digit on either side, so they are not hex floats at all — glibc reads the plain
        // `0` and stops at the `x`.
        if nint > 0 || nfrac > 0 {
            i = k;
        }
    }
    if digits.is_empty() {
        return None;
    }
    let mut exp2 = 0i64;
    let mut end = i;
    if matches!(s.get(i), Some(b'p') | Some(b'P')) {
        let mut k = i + 1;
        let neg = s.get(k) == Some(&b'-');
        if matches!(s.get(k), Some(b'+') | Some(b'-')) {
            k += 1;
        }
        let mut v: i64 = 0;
        let mut nd = 0usize;
        while s.get(k).is_some_and(|c| c.is_ascii_digit()) {
            nd += 1;
            if v < 1_000_000 {
                v = v * 10 + i64::from(s[k] - b'0');
            }
            k += 1;
        }
        if nd > 0 {
            exp2 = if neg { -v } else { v };
            end = k;
        }
    }
    exp2 -= 4 * nfrac as i64;
    while digits.first() == Some(&0) {
        digits.remove(0);
    }
    if digits.is_empty() {
        // 0x0p… is zero
        return Some(HexScan {
            digits: Vec::new(),
            exp2: 0,
            end,
        });
    }
    Some(HexScan { digits, exp2, end })
}

/// The nearest long double to `D × 10^dec`, with `D` given as ASCII digits without
/// leading or trailing zeros.
fn from_decimal(digits: &[u8], dec: i64, sticky: bool, neg: bool) -> (Ld, bool) {
    // The magnitude decides everything when it is far outside the range, so that a
    // hostile argument never costs real work.
    let approx = (digits.len() as i64 - 1 + dec) as f64 * std::f64::consts::LOG2_10;
    if approx > 16_500.0 {
        return (Ld::Inf { neg }, true);
    }
    if approx < -17_500.0 {
        return (Ld::Zero { neg }, true);
    }
    let mut d = Big::zero();
    for chunk in digits.chunks(9) {
        let mut v: u32 = 0;
        for &c in chunk {
            v = v * 10 + u32::from(c - b'0');
        }
        d.mul_small(10u32.pow(chunk.len() as u32));
        d.add_small(v);
    }
    if dec >= 0 {
        let mut q = d;
        for _ in 0..dec {
            q.mul_small(5);
        }
        round_exact(
            Exact {
                q,
                p: Big::one(),
                r: Big::zero(),
                sticky,
                e: dec,
            },
            neg,
        )
    } else {
        // Divide D·2^s by 5^k exactly, with enough bits left over to round from.
        let k = (-dec) as usize;
        let p = pow5(k);
        let mut s = 80 + p.bitlen() as i64 - d.bitlen() as i64;
        if s < 0 {
            s = 0;
        }
        let (mut q, mut r) = {
            let mut v = d.clone();
            v.shl(s as usize);
            divmod(&v, &p)
        };
        while q.bitlen() < SIG_BITS + 16 {
            s += 32;
            let mut v = d.clone();
            v.shl(s as usize);
            (q, r) = divmod(&v, &p);
        }
        round_exact(
            Exact {
                q,
                p,
                r,
                sticky,
                e: dec - s,
            },
            neg,
        )
    }
}

/// Round `(q + r/p) × 2^e` to the x87 format: (value, "errno would be ERANGE").
///
/// glibc's `round_and_return` (strtod_l.c) rounds in two steps for a tiny value: first the
/// significand to 64 bits at the value's own exponent, as for any other value, and only
/// then onto the 2^SUB_EXP subnormal grid — and it reports ERANGE for the second step
/// alone. That order is visible: `0x1.0000000000000001p-16383` is inexact in the first
/// step and exact in the second, and the reference says nothing, while `0x1.1p-16444` is
/// exact in the first and inexact in the second, and it reports "Numerical result out of
/// range". Doing a single rounding to the grid instead would answer both the same way and
/// would not match.
fn round_exact(x: Exact, neg: bool) -> (Ld, bool) {
    if x.q.is_zero() && x.r.is_zero() && !x.sticky {
        return (Ld::Zero { neg }, false);
    }
    let bl = x.q.bitlen() as i64;
    let top = bl - 1 + x.e; // the highest set bit of the exact value, ± a fraction
    if top > MAX_BIN_EXP + 8 {
        return (Ld::Inf { neg }, true);
    }
    if top < SUB_EXP - 2 {
        // far below the smallest subnormal
        return (Ld::Zero { neg }, true);
    }

    // Step one: the significand, at the value's own exponent.
    let mut drop = (bl - SIG_BITS as i64).max(0) as usize;
    let mut m = round_shift(&x, drop);
    // Rounding can carry into a 65th bit — `0x5.ffffffff…` is a value whose 64-bit
    // significand rounds up to 2⁶⁴. Redo it one bit lower, which is the only way to land
    // on the format's grid; the exponent below follows from `drop`, so it gains the one.
    while m != 0 && 128 - m.leading_zeros() as i64 > SIG_BITS as i64 {
        drop += 1;
        m = round_shift(&x, drop);
    }
    if m == 0 {
        return (Ld::Zero { neg }, true);
    }
    let bl2 = 128 - m.leading_zeros() as i64;
    let exp = x.e + drop as i64 + bl2 - SIG_BITS as i64;
    let mant = m << (SIG_BITS as i64 - bl2) as usize;
    if exp + SIG_BITS as i64 - 1 > MAX_BIN_EXP {
        // rounding carried past the largest finite value
        return (Ld::Inf { neg }, true);
    }

    // Step two: a value below the smallest normal goes onto the subnormal grid. glibc
    // reports ERANGE only when this step is inexact (`0x1p-16445` is the smallest
    // subnormal exactly and says nothing; `0x79d74c45.p-16447` loses low bits and says
    // it). A field of 2^(SIG_BITS-1) is the canonical form of the smallest normal, which
    // is how `0x7fffffffffffffff.8p-16445` comes out as `0x8p-16385` with the report.
    if exp + SIG_BITS as i64 - 1 < MIN_BIN_EXP {
        // A value below the smallest normal goes onto the subnormal grid, and glibc does it in
        // two steps: *cut* the digits at the 64-bit significand (keeping only a sticky of what
        // fell below the guard bit), then round that onto the grid with round-half-even. Both
        // steps are observable. The double rounding is what turns `0x1.0000000000000003p-16383`
        // into `0x1p-16383` and `0x1.0000000000000001p-16446` into zero, where one rounding to
        // the grid would give the neighbour one step up; and the sticky is what makes the *next*
        // one, `0x1.00000000000000001p-16446`, round up instead. The report follows the same
        // second step (any loss there, or a sticky: `0x1.8p-16445` says out of range, while a
        // bare tie in the first step — `0x1.0000000000000001p-16383` — says nothing).
        let (cut, _) = x.q.shr_sticky(drop);
        let sticky1 =
            x.sticky || !x.r.is_zero() || (drop >= 2 && !x.q.low_bits(drop - 1).is_zero());
        let y = Exact {
            q: cut,
            p: Big::one(),
            r: Big::zero(),
            sticky: sticky1,
            e: x.e + drop as i64,
        };
        let (field, inexact) = round_to_grid(&y, SUB_EXP);
        if field == 0 {
            // underflow to zero: the value was not zero, so this step was inexact
            return (Ld::Zero { neg }, true);
        }
        return (
            Ld::Fin {
                neg,
                mant: field,
                exp: SUB_EXP,
            },
            inexact,
        );
    }
    (Ld::Fin { neg, mant, exp }, false)
}

/// Whether dropping `drop` bits, or the fraction `r/p`, or a truncated argument, makes
/// `(q + r/p) × 2^e` differ from the grid integer `round_shift` returns.
fn dropped(x: &Exact, drop: usize) -> bool {
    x.sticky || !x.r.is_zero() || (drop > 0 && !x.q.low_bits(drop).is_zero())
}

/// The nearest integer to `(q + r/p) × 2^(e - target)`, half-to-even, and whether that
/// integer differs from the exact value. Unlike `round_shift` this works in both
/// directions: a value whose own bits weigh more than one step of the target grid moves
/// them left. That is the case for every subnormal hex operand (`0x1p-16383` on the
/// 2^SUB_EXP grid is `1 << 62`), and treating it as a negative right shift asked for a
/// `Vec` of 2^61 limbs and aborted the process.
fn round_to_grid(x: &Exact, target: i64) -> (u128, bool) {
    let s = x.e - target;
    if s < 0 {
        let drop = (-s) as usize;
        return (round_shift(x, drop), dropped(x, drop));
    }
    let mut q = x.q.clone();
    q.shl(s as usize);
    let mut v = x.r.clone();
    v.shl(s as usize);
    let (add, rem) = divmod(&v, &x.p);
    q.add(&add);
    let mut m = crate::big::to_u128(&q);
    // the same comparison as round_shift, with nothing dropped from q itself
    let mut lhs = rem.clone();
    lhs.shl(1);
    match (lhs.cmp(&x.p), x.sticky) {
        (std::cmp::Ordering::Greater, _) => m += 1,
        (std::cmp::Ordering::Equal, _) if x.sticky || m & 1 == 1 => m += 1,
        _ => {}
    }
    (m, x.sticky || !rem.is_zero())
}

/// The integer nearest to `(q + r/p)` with `drop` bits dropped from the bottom, rounded
/// half-to-even; `sticky` means nonzero digits were dropped, which rules out a tie.
fn round_shift(x: &Exact, drop: usize) -> u128 {
    let (keep, _) = x.q.shr_sticky(drop);
    let mut m = crate::big::to_u128(&keep);
    // Compare the dropped part, (low + r/p) / 2^drop, with 1/2 exactly:
    //   2·(low·p + r)  vs  p · 2^drop
    let low = if drop == 0 {
        Big::zero()
    } else {
        x.q.low_bits(drop)
    };
    let mut lhs = if x.p.is_one() { low } else { low.mul(&x.p) };
    lhs.add(&x.r);
    lhs.shl(1);
    let mut rhs = x.p.clone();
    rhs.shl(drop);
    match (lhs.cmp(&rhs), x.sticky) {
        (std::cmp::Ordering::Greater, _) => m += 1,
        (std::cmp::Ordering::Equal, false) if m & 1 == 1 => m += 1,
        (std::cmp::Ordering::Equal, true) => m += 1,
        _ => {}
    }
    m
}

// ---------------------------------------------------------------------------------------
// exact decimal digits of a value
// ---------------------------------------------------------------------------------------

/// The exact decimal expansion of a finite value: `d` are the significant digits, with no
/// leading or trailing zero, and `pt` counts the digits that stand before the decimal
/// point (0 for a value below 1, negative for one below 0.1). Every digit past the end of
/// `d` is zero — the expansion of a binary value always terminates.
#[derive(Clone, Debug)]
pub struct Digits {
    pub d: Vec<u8>,
    pub pt: i64,
}

impl Digits {
    /// The digit at index `i` from the first significant digit, zero past the end of the
    /// expansion. Only the tests read digits one at a time.
    #[cfg(test)]
    pub fn at(&self, i: usize) -> u8 {
        *self.d.get(i).unwrap_or(&b'0')
    }

    pub fn zero() -> Digits {
        Digits {
            d: b"0".to_vec(),
            pt: 1,
        }
    }
}

/// The exact decimal digits of `mant × 2^exp`, which are bounded by the value: at most
/// 4933 integral digits and 16450 fractional ones for an x87 long double. Anything a
/// conversion asks for beyond that is zeros, which the caller streams instead.
pub fn digits_of(v: Ld) -> Digits {
    let (m, e) = match v {
        Ld::Fin { mant, exp, .. } if mant != 0 => (mant, exp),
        _ => return Digits::zero(),
    };
    let (mut d, mut pt): (Vec<u8>, i64) = if e >= 0 {
        // a whole number: every digit stands before the point
        let mut b = Big::from_u128(m);
        b.shl(e as usize);
        let out = b.decimal();
        let pt = out.len() as i64;
        (out, pt)
    } else {
        let k = (-e) as usize;
        let ip = if k >= 128 { 0u128 } else { m >> k };
        let fr = if k >= 128 { m } else { m & ((1u128 << k) - 1) };
        let out = Big::from_u128(ip).decimal();
        let pt = out.len() as i64;
        let mut d = out;
        if fr != 0 {
            // long division: r < 2^k, digit = (r × 10) >> k, r := remainder. Two paths, and
            // which one runs is worth 100x: a value whose fraction fits 120 bits — every
            // ordinary one, since a long double's mantissa leaves k at ~65-80 — is done in
            // u128, and only the far-down exponents pay for bignum limbs. `%f` measured
            // 3.9 µs a conversion before this, against 0.04 µs for `%d`.
            if k <= 120 {
                let mut r: u128 = fr;
                let mut guard = 0usize;
                while r != 0 && guard < k {
                    guard += 1;
                    r *= 10; // r < 2^k ≤ 2^120, so this cannot overflow a u128
                    let dv = (r >> k) as u32;
                    d.push(b'0' + u8::try_from(dv).unwrap_or(b'0'));
                    if dv != 0 {
                        r -= u128::from(dv) << k;
                    }
                }
            } else {
                let mut r = Big::from_u128(fr);
                let mut guard = 0usize;
                while !r.is_zero() && guard < k {
                    guard += 1;
                    r.mul_small(10);
                    let (dv, _) = r.shr_sticky(k);
                    let dv = crate::big::to_u128(&dv) as u32;
                    d.push(b'0' + u8::try_from(dv).unwrap_or(b'0'));
                    if dv != 0 {
                        let mut sub = Big::from_u128(u128::from(dv));
                        sub.shl(k);
                        r.sub(&sub);
                    }
                }
            }
        }
        (d, pt)
    };
    while d.len() > 1 && d.first() == Some(&b'0') {
        d.remove(0);
        pt -= 1;
    }
    if d.iter().all(|&c| c == b'0') {
        return Digits::zero();
    }
    while d.last() == Some(&b'0') {
        d.pop();
    }
    Digits { d, pt }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(s: &str) -> Ld {
        parse_float(s.as_bytes()).value
    }

    /// A value in the form GNU's `%a` prints it, so the value model can be checked
    /// against `cargo xtask gnu-run printf -- '%a' ARG` directly.
    fn hex(v: Ld) -> String {
        hex_of(v)
    }

    fn hex_of(v: Ld) -> String {
        let raw = crate::spec::scan(b"%a", 1);
        let sp = crate::numfmt::Spec::resolve(&raw, None, None);
        let fld = crate::flt::render(&sp, v);
        String::from_utf8(fld.to_bytes(&sp)).unwrap()
    }

    #[allow(dead_code)]
    fn hex_unused(v: Ld) -> String {
        match v {
            Ld::Zero { neg } => format!("{}0x0p+0", if neg { "-" } else { "" }),
            Ld::Inf { neg } => format!("{}inf", if neg { "-" } else { "" }),
            Ld::Nan { neg } => format!("{}nan", if neg { "-" } else { "" }),
            Ld::Fin {
                neg,
                mut mant,
                mut exp,
            } => {
                while mant & 1 == 0 {
                    mant >>= 1;
                    exp += 1;
                }
                let mut hs = String::new();
                while mant != 0 {
                    hs.insert(
                        0,
                        char::from_digit(u32::try_from(mant & 0xf).unwrap(), 16).unwrap(),
                    );
                    mant >>= 4;
                    exp += 4;
                }
                let (first, rest) = hs.split_at(1);
                let rest = rest.trim_end_matches('0');
                let dot = if rest.is_empty() { "" } else { "." };
                format!(
                    "{}0x{}{dot}{rest}p{}{}",
                    if neg { "-" } else { "" },
                    first,
                    if exp < 0 { '-' } else { '+' },
                    exp.abs()
                )
            }
        }
    }

    /// `strtold` is correctly rounded: the nearest long double to the exact decimal value,
    /// half-to-even. Every expectation is `cargo xtask gnu-run printf -- '%La' ARG`. The
    /// six first rows are the review's; their drops are 32, 64 and 96 bits — whole limbs
    /// of `Big`, which is where the off-by-one hid.
    /// Review follow-up 1, point 1: a hex operand in the long-double subnormal range
    /// aborted the process (“memory allocation of 2305843009213693944 bytes failed”). The
    /// shift from the operand's own exponent to the subnormal grid was computed as a
    /// `usize` drop, and a negative one is 2^64-ish limbs of `Vec`. Every exponent from a
    /// binade above the smallest normal to six below the smallest subnormal is checked
    /// here for the value model; the printed forms are the `printf-edge-la-exponent-low`,
    /// `-high` and `-underflow-zero` goldens, recorded from the reference.
    #[test]
    fn every_subnormal_hex_exponent_converts() {
        for k in 16380i64..=16450 {
            let e = -k;
            let arg = format!("0x1p{e}");
            let n = parse_float(arg.as_bytes());
            if e >= MIN_BIN_EXP {
                // normal: the canonical significand, no range error
                assert_eq!(
                    n.value,
                    Ld::Fin {
                        neg: false,
                        mant: 1u128 << (SIG_BITS - 1),
                        exp: e - (SIG_BITS as i64 - 1)
                    },
                    "{arg}"
                );
                assert!(!n.range_error, "{arg} is in range");
            } else if e >= SUB_EXP {
                // subnormal: the mantissa field on the 2^SUB_EXP grid, exact so no ERANGE
                assert_eq!(
                    n.value,
                    Ld::Fin {
                        neg: false,
                        mant: 1u128 << (e - SUB_EXP) as u32,
                        exp: SUB_EXP
                    },
                    "{arg}"
                );
                assert!(!n.range_error, "{arg} is exact: glibc says nothing");
            } else {
                // below half the grid step: zero, and an underflow to report
                assert_eq!(n.value, Ld::Zero { neg: false }, "{arg}");
                assert!(n.range_error, "{arg} underflows: glibc says ERANGE");
            }
            // and the value is still exactly 2^e, however it is stored
            if let Ld::Fin { mant, exp, .. } = n.value {
                assert_eq!(i64::from(mant.ilog2()) + exp, e, "{arg} keeps its value");
            }
        }
    }

    /// The review's own subnormal rows (points 1 and 2), as the value model and the report
    /// flag. Every expectation is `cargo xtask gnu-run printf -- '%La' ARG`: the field is the
    /// raw 64-bit mantissa at the pinned exponent, and an exactly representable subnormal says
    /// nothing while one that had to be rounded reports out of range.
    #[test]
    fn subnormal_hex_operands() {
        for (arg, want, reports) in [
            (
                "0x0.0000000000001p-16382",
                "0x0.0000000000008p-16385",
                false,
            ),
            ("0x0.000000000001p-16382", "0x0.000000000008p-16385", false),
            ("0x0.0000000001p-16382", "0x0.0000000008p-16385", false),
            ("0x0.000000001p-16382", "0x0.000000008p-16385", false),
            ("0x0.0000001p-16382", "0x0.0000008p-16385", false),
            ("0x0.000001p-16382", "0x0.000008p-16385", false),
            ("0x1p-16382", "0x8p-16385", false),
            ("0x1p-16445", "0x0.000000000000001p-16385", false),
            ("0x1p-16444", "0x0.000000000000002p-16385", false),
            // below half the grid step: zero, its sign kept, and a report
            ("0x0.0000000000000001p-16382", "0x0p+0", true),
            ("0x0.0000000000000001p-16385", "0x0p+0", true),
            ("0x1p-16446", "0x0p+0", true),
            ("-0x1p-16446", "-0x0p+0", true),
            // and a zero argument is exact, however tiny its exponent
            ("0.0p-16446", "0x0p+0", false),
            ("-0.0p-16446", "-0x0p+0", false),
        ] {
            let n = parse_float(arg.as_bytes());
            assert_eq!(hex(n.value), want, "{arg}");
            assert_eq!(n.range_error, reports, "{arg} reports: {reports}");
        }
    }

    /// The *order* of the two roundings is visible, and it is glibc's: cut the digits at the
    /// 64-bit significand, keep only a sticky of what fell below the guard bit, then round onto
    /// the grid. `0x1.0000000000000003p-16383` sits 0.75 of a grid step above 0x1p-16383 and
    /// the reference gives 0x1p-16383, where a single rounding would give the field one step up.
    /// The sticky breaks the next tie: `0x1.0000000000000001p-16446` (one bit past the cut) is
    /// zero, `0x1.00000000000000001p-16446` (two bits past it) is the smallest subnormal.
    /// Expectations from `cargo xtask gnu-run printf -- '%La|' ARG`.
    #[test]
    fn a_subnormal_is_cut_before_it_is_rounded() {
        for (arg, field, reports) in [
            ("0x1.0000000000000003p-16383", 0x4000000000000000u128, true),
            ("0x1.0000000000000002p-16383", 0x4000000000000000, true),
            ("0x1.0000000000000001p-16383", 0x4000000000000000, false),
            ("0x1.00000000000000001p-16383", 0x4000000000000000, true),
            ("0x1.8000000000000001p-16383", 0x6000000000000000, false),
            ("0x1.0000000000000001p-16446", 0, true),
            ("0x1.00000000000000001p-16446", 1, true),
            ("0x1.000000000000000001p-16446", 1, true),
        ] {
            let n = parse_float(arg.as_bytes());
            let want = if field == 0 {
                Ld::Zero { neg: false }
            } else {
                Ld::Fin {
                    neg: false,
                    mant: field,
                    exp: SUB_EXP,
                }
            };
            assert_eq!(n.value, want, "{arg}");
            assert_eq!(n.range_error, reports, "{arg} reports: {reports}");
        }
    }

    #[test]
    fn a_long_decimal_argument_is_rounded_to_nearest() {
        for (arg, want) in [
            ("235936285028119307576295304100", "0xb.e967aedf21152d2p+94"),
            ("5012366239676119073e42", "0xc.7a10653ddafbd14p+198"),
            ("123456789012345678901234567890", "0xc.77487fb61b9f077p+93"),
            (
                "0842185946858501775486597166380498379864.27983580696659917340e5",
                "0xf.1b20d2a7e050fc9p+142",
            ),
            (
                "379509646718808973428236596144791521672725644412156084280262580\
                 3756591320708019009508394948136005269e-5",
                "0x9.18cf76ecdfed15fp+311",
            ),
            // exact at the edge of the significand, then the two halfway integers: the one
            // whose neighbour below is even rounds down, and so does the one above
            ("18446744073709551615", "0xf.fffffffffffffffp+60"),
            ("18446744073709551616", "0x8p+61"),
            ("18446744073709551617", "0x8p+61"),
            ("36893488147419103233", "0x8p+62"),
            // a 51-digit decimal below 1, which reaches the division path
            (
                "0.300000000000000000000000000000000000000000000000001",
                "0x9.99999999999999ap-5",
            ),
            ("0.1e-4900", "0x9.62a4c45625e878fp-16284"),
        ] {
            assert_eq!(hex(f(arg)), want, "{arg}");
        }
    }

    #[test]
    fn hex_values_match_gnu() {
        // every expectation from `cargo xtask gnu-run printf -- '%a' ARG`
        for (arg, want) in [
            ("1", "0x8p-3"),
            ("0.5", "0x8p-4"),
            ("16", "0x8p+1"),
            ("0.0625", "0x8p-7"),
            ("0", "0x0p+0"),
            ("-0", "-0x0p+0"),
            ("1.0625", "0x8.8p-3"),
            ("0.1", "0xc.ccccccccccccccdp-7"),
            (".875", "0xep-4"),
            ("1e400", "0xd.a763fc8cb9ff9e6p+1325"),
            ("-1", "-0x8p-3"),
            ("0x1p3", "0x8p+0"),
            ("0xF1.1F", "0xf.11fp+4"),
            ("1e-4932", "0x2.61247c8f29357fp-16385"),
            ("1e4933", "inf"),
            ("1e-4951", "0x0p+0"),
            ("nan", "nan"),
            ("-nan", "-nan"),
            ("inf", "inf"),
            ("-infinity", "-inf"),
            ("0.00001", "0xa.7c5ac471b478423p-20"),
        ] {
            assert_eq!(hex(f(arg)), want, "{arg}");
        }
    }

    /// libFuzzer's second find: a value whose correctly-rounded significand carries into a
    /// 65th bit. `0x5.ffffffff…` is 6 to within 2⁻⁵², and the nearest long double is 6
    /// exactly — the shift that assembles the mantissa used to overflow instead.
    #[test]
    fn a_round_that_carries_past_the_significand() {
        let arg = b"0x5.ffffffffffffffffffffffffffffffffffff";
        let v = parse_float(arg);
        assert!(v.diag(arg).is_none());
        let Ld::Fin { mant, exp, .. } = v.value else {
            panic!("expected a finite value, got {:?}", v.value);
        };
        // normalized to the format's 64 bits: 0xc… × 2⁻⁶¹ = 6, and the top bit is set,
        // which is what the reference's `%a` shows (`0xcp-1`, pinned in the matrix)
        assert_eq!(mant, 0xc000_0000_0000_0000u128);
        assert_eq!(exp, -61);
        assert!(mant >> (SIG_BITS - 1) == 1);
    }

    #[test]
    fn range_errors_match_gnu() {
        // glibc's strtold sets ERANGE on overflow and for a subnormal result
        for arg in [
            "1e4933", "1e-4937", "1e-4951", "3e-4950", "1e-4945", "1e-4932",
        ] {
            assert!(parse_float(arg.as_bytes()).range_error, "{arg}");
        }
        for arg in ["0.1", "1", "0", "1e-4931", "1e4932", "-0", "3.7e-4932"] {
            assert!(
                !parse_float(arg.as_bytes()).range_error,
                "{arg} must not report a range error"
            );
        }
    }

    #[test]
    fn where_the_number_ends() {
        for (arg, end) in [
            ("5", 1),
            (" 5 ", 2),
            ("\t3.5", 4),
            ("1e", 1),
            ("0x", 1),
            ("nan(x", 3),
            ("nan(x)", 6),
            ("", 0),
            (".e3", 0),
            ("  ", 0),
            ("-.e3", 0),
            ("0x1.8p-2", 8),
        ] {
            assert_eq!(parse_float(arg.as_bytes()).end, end, "{arg:?}");
        }
        assert_eq!(
            parse_float(b"abc").diag(b"abc"),
            Some(Diag::ExpectedNumeric),
            "‘abc’: expected a numeric value"
        );
        assert_eq!(
            parse_float(b"3.5x").diag(b"3.5x"),
            Some(Diag::NotConverted),
            "‘3.5x’: value not completely converted"
        );
        assert_eq!(
            parse_float(b"").diag(b""),
            None,
            "an empty argument converts to 0"
        );
        assert_eq!(parse_float(b" 5 ").diag(b" 5 "), Some(Diag::NotConverted));
    }

    /// glibc's hex reader takes a `.` with digits on only one side of it, exactly as its
    /// decimal reader does, and a `p` exponent then belongs to the whole operand. Values
    /// and end positions from `cargo xtask gnu-run printf -- '%La|' ARG`.
    #[test]
    fn a_hex_operand_may_end_its_digits_at_a_point() {
        for (arg, want, end) in [
            ("0x5.", "0xap-1", 4),
            ("0x5.p3", "0xap+2", 6),
            ("0x5.p+3", "0xap+2", 7),
            ("0x5.p-3", "0xap-4", 7),
            ("0X5.P3", "0xap+2", 6),
            ("0x5p3", "0xap+2", 5),
            ("0x5.p", "0xap-1", 4),
            ("0x5.pp3", "0xap-1", 4),
            ("0x7d4486d14d88f98.p64", "0xf.a890da29b11f3p+119", 21),
            ("0xe.p-16380", "0xep-16380", 11),
            ("0x.p3", "0x0p+0", 1),
            ("0x.", "0x0p+0", 1),
            ("0x5.p3.5", "0xap+2", 6),
        ] {
            let n = parse_float(arg.as_bytes());
            assert_eq!(hex(n.value), want, "{arg}");
            assert_eq!(n.end, end, "{arg} ends at {end}");
        }
        // out of range through the exponent: glibc answers inf and sets ERANGE
        let n = parse_float(b"0x5.p16384");
        assert_eq!(hex(n.value), "inf");
        assert!(n.range_error, "‘0x5.p16384’: Numerical result out of range");
    }

    /// A `'c`/`"c` character constant is an integer, and `Ld` must hold it in the same
    /// canonical form every other conversion leaves it in — `%a` prints the significand.
    /// Expectations from `cargo xtask gnu-run printf -- '%a' ARG`.
    #[test]
    fn a_character_constant_is_a_canonical_value() {
        for (arg, want) in [
            ("'a", "0xc.2p+3"),
            ("'0", "0xcp+2"),
            ("''", "0x9.cp+2"),
            ("\"\"", "0x8.8p+2"),
            ("'x", "0xfp+3"),
            ("'{", "0xf.6p+3"),
            ("'\x7f", "0xf.ep+3"),
            // the whole character, not its first byte: the value of `"é` is U+00E9 (233),
            // which is what the reference gives under the pinned C.UTF-8 and what gvnix
            // gives whatever the locale says (approved deviation 3, NOTES.md)
            ("\"\u{e9}", "0xe.9p+4"),
            (r"'\377", "0xb.8p+3"),
        ] {
            assert_eq!(hex(parse_float(arg.as_bytes()).value), want, "{arg:?}");
        }
        // a bare quote names no character at all, and glibc reports the argument
        let n = parse_float(b"'");
        assert_eq!(n.diag(b"'"), Some(Diag::ExpectedNumeric));
        assert_eq!(hex(n.value), "0x0p+0");
    }

    #[test]
    fn integers_follow_glibc_base_0() {
        for (arg, want) in [
            ("0x10", 16u128),
            ("010", 8),
            ("0b11", 3),
            ("0B1f", 1),
            ("+12", 12),
            ("  +7", 7),
            ("0x", 0),
            ("08", 0),
            ("'A", 65),
        ] {
            let n = parse_int(arg.as_bytes(), Kind::Unsigned);
            assert_eq!(n.value.mag, want, "{arg}");
        }
        let u = |s: &str| parse_int(s.as_bytes(), Kind::Unsigned);
        assert_eq!(u("-1").value.unsigned64(), u64::MAX);
        assert!(!u("-1").range_error);
        assert_eq!(u("-18446744073709551615").value.unsigned64(), 1);
        assert!(!u("-18446744073709551615").range_error);
        assert!(u("-18446744073709551616").range_error);
        assert!(u("18446744073709551616").range_error);
        assert!(u("0x10000000000000000").range_error);
        let i = |s: &str| parse_int(s.as_bytes(), Kind::Signed);
        assert_eq!(i("9223372036854775807").value.signed64(), i64::MAX);
        assert!(!i("9223372036854775807").range_error);
        assert!(i("9223372036854775808").range_error);
        assert_eq!(i("-9223372036854775808").value.signed64(), i64::MIN);
        assert!(!i("-9223372036854775808").range_error);
        assert!(i("-9223372036854775809").range_error);
        assert_eq!(i("-0x8000000000000000").value.signed64(), i64::MIN);
        assert_eq!(u("5-").diag(b"5-"), Some(Diag::NotConverted));
        assert_eq!(u("").diag(b""), None);
    }

    #[test]
    fn character_constants() {
        for (arg, want) in [("'A", 65u32), ("'é", 233), ("'😀", 128_512), ("'\\xff", 92)] {
            let (v, _) = char_const(arg.as_bytes()).expect("a character constant");
            assert_eq!(v, want, "{arg}");
        }
        assert_eq!(
            char_const(b"'AB").unwrap().1,
            Some(b"B".to_vec()),
            "GNU warns about the text after the constant"
        );
        assert_eq!(char_const("'éx".as_bytes()).unwrap().1, Some(b"x".to_vec()));
        assert_eq!(char_const(b"'"), None);
        assert!(char_const(b"5").is_none());
    }

    /// `digits_of` has two long-division paths: u128 for a fraction that fits 120 bits, the
    /// bignum one beyond. They must give the same digits — and the boundary is where a value
    /// stops being ordinary and becomes a long double's far-down exponent.
    #[test]
    fn the_two_decimal_expansion_paths_agree_across_the_boundary() {
        for k in [1usize, 3, 40, 119, 120, 121, 130, 600] {
            for m in [
                1u128,
                3,
                0x5555_5555_5555_5555,
                (1u128 << 63) | 7,
                (1u128 << 64) - 1,
            ] {
                let m = m & ((1u128 << k.min(127)) - 1); // keep it below 2^k: no integer part
                if m == 0 {
                    continue;
                }
                let v = Ld::Fin {
                    neg: false,
                    mant: m,
                    exp: -(k as i64),
                };
                let got = digits_of(v);
                // the same expansion by long division, always through Big (the slow path)
                let mut r = Big::from_u128(m);
                let mut want = Vec::new();
                let mut guard = 0usize;
                while !r.is_zero() && guard < k {
                    guard += 1;
                    r.mul_small(10);
                    let (dv, _) = r.shr_sticky(k);
                    let dv = crate::big::to_u128(&dv) as u32;
                    want.push(b'0' + u8::try_from(dv).unwrap_or(b'0'));
                    if dv != 0 {
                        let mut sub = Big::from_u128(u128::from(dv));
                        sub.shl(k);
                        r.sub(&sub);
                    }
                }
                while want.last() == Some(&b'0') {
                    want.pop();
                }
                // digits_of trims leading and trailing zeros and moves `pt`; putting the
                // leading zeros back must reproduce the raw expansion digit for digit
                assert!(got.pt <= 0, "2^-{k} × {m} is below 1, pt={}", got.pt);
                let mut raw = vec![b'0'; (-got.pt) as usize];
                raw.extend_from_slice(&got.d);
                assert_eq!(raw, want, "k={k} m={m}");
            }
        }
    }

    #[test]
    fn exact_digits_of_a_long_double() {
        // the exact value glibc's `strtold` gives 0.1, digit for digit
        let d = digits_of(f("0.1"));
        assert_eq!(d.pt, 0);
        let s: String = (0..30).map(|i| char::from(d.at(i))).collect();
        assert_eq!(s, "100000000000000000001355252715");
        assert_eq!(
            String::from_utf8_lossy(&d.d),
            "1000000000000000000013552527156068805425093160010874271392822265625",
            "the whole expansion, not a rounded one"
        );
        // `%.30f 0.1` then rounds that at the 30th place; `flt` covers that part
        // GNU: `printf '%.20f' 2.675` → 2.67499999999999999996
        let d = digits_of(f("2.675"));
        assert_eq!(d.pt, 1);
        let s: String = (0..21).map(|i| char::from(d.at(i))).collect();
        // the exact expansion, which `%.20f` then rounds to 2.67499999999999999996
        assert_eq!(s, "267499999999999999995");
        assert_eq!(digits_of(f("0.5")).d, b"5");
        assert_eq!(digits_of(f("2")).d, b"2");
        assert_eq!(digits_of(Ld::Zero { neg: false }).d, b"0");
        // 1e-30 has a long exact expansion that terminates
        let d = digits_of(f("1e-30"));
        assert_eq!(d.pt, -29);
        assert!(d.d.starts_with(b"1000000000000000000"));
        // a subnormal value keeps its exact digits too
        let d = digits_of(f("1e-4932"));
        assert!(d.pt < -4900);
    }
}
