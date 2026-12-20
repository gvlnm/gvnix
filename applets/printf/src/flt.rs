//! The floating-point conversions: `%f %F %e %E %g %G %a %A`.
//!
//! Each one is produced from the value's exact decimal or hexadecimal digit sequence
//! ([`crate::value::Ld::digits`], [`crate::value::Ld::hex`]) and rounded at the position
//! the conversion asks for, with round-half-to-even — what glibc does, and what makes
//! `%.1f 0.25` come out `0.2` while `%.1f 0.75` comes out `0.8`.
//!
//! Fresh code; see UPSTREAM.md.

use crate::numfmt::Spec;
use crate::numfmt::{Field, Piece};
use crate::value::{Digits, Ld, SIG_BITS};

/// Writes the digits at value position `p` (10^p), which is `0` outside the exact
/// expansion.
fn digit_at(d: &Digits, p: i64) -> u8 {
    let i = d.pt - 1 - p;
    if i < 0 || i as usize >= d.d.len() {
        b'0' // outside the exact expansion: every further digit is zero
    } else {
        d.d[i as usize]
    }
}

/// Whether any nonzero digit sits at position `p` or below.
fn nonzero_at_or_below(d: &Digits, p: i64) -> bool {
    p >= d.pt - d.d.len() as i64
}

/// The digits for the positions `hi` down to `lo`, rounded (half to even) from what falls
/// below `lo`. Returns them most significant first, with the position of the top digit —
/// `hi`, or `hi + 1` when the rounding carried out of the window.
fn window(d: &Digits, hi: i64, lo: i64) -> (Vec<u8>, i64) {
    debug_assert!(hi >= lo);
    let n = (hi - lo + 1) as usize;
    let mut b: Vec<u8> = (0..n).map(|k| digit_at(d, hi - k as i64)).collect();
    let drop = digit_at(d, lo - 1);
    let more = nonzero_at_or_below(d, lo - 2);
    let round_up =
        drop > b'5' || (drop == b'5' && (more || matches!(b.last(), Some(c) if *c % 2 == 1)));
    if round_up {
        let mut i = b.len();
        loop {
            if i == 0 {
                b.insert(0, b'1');
                break;
            }
            i -= 1;
            if b[i] == b'9' {
                b[i] = b'0';
            } else {
                b[i] += 1;
                break;
            }
        }
    }
    let extra = (b.len() - n) as i64;
    (b, hi + extra)
}

/// Where the last nonzero digit of an exact expansion lies.
fn last_pos(d: &Digits) -> i64 {
    d.pt - d.d.len() as i64
}

fn dec_digits(v: Ld) -> Digits {
    v.digits()
}

fn sci_exponent(f: &mut Field, c: u8, e: i64) {
    let digits = e.abs().to_string().into_bytes();
    let mut buf = vec![c, if e < 0 { b'-' } else { b'+' }];
    if digits.len() < 2 {
        buf.push(b'0');
    }
    buf.extend_from_slice(&digits);
    f.text(&buf);
}

/// One conversion of a finite, non-zero value.
pub fn render(spec: &Spec, v: Ld) -> Field {
    let mut f = Field::default();
    let up = spec.conv.is_ascii_uppercase();
    if !v.is_finite() {
        // glibc spells these without any padding, and never with zeros
        let word: &[u8] = if matches!(v, Ld::Inf { .. }) {
            if up { b"INF" } else { b"inf" }
        } else if up {
            b"NAN"
        } else {
            b"nan"
        };
        let mut fl = spec.flags;
        fl.zero = false; // glibc never zero-pads inf or nan
        f.sign(fl, v.neg());
        f.text(word);
        f.no_zero_pad = true;
        return f;
    }
    if v.is_zero() {
        return zero(spec, v, up);
    }
    match spec.conv {
        b'a' | b'A' => hex(spec, &mut f, v, up),
        b'e' | b'E' => sci(spec, &mut f, v, up),
        b'g' | b'G' => shortest(spec, &mut f, v, up),
        _ => fixed(spec, &mut f, v, up),
    }
    f
}

/// The value zero in every conversion.
fn zero(spec: &Spec, v: Ld, up: bool) -> Field {
    let mut f = Field::default();
    f.sign(spec.flags, v.neg());
    let prec = spec.precision.unwrap_or(6).max(0);
    match spec.conv {
        b'f' | b'F' | b'e' | b'E' => {
            f.text(b"0");
            if prec > 0 || spec.flags.hash {
                f.text(b".");
                if prec > 0 {
                    f.push(Piece::Repeat(b'0', prec as u64));
                }
            }
            if matches!(spec.conv, b'e' | b'E') {
                sci_exponent(&mut f, if up { b'E' } else { b'e' }, 0);
            }
        }
        b'g' | b'G' => {
            // `#` keeps every significant digit: a precision of P prints P-1 zeros after
            // the point (and a precision of 0 counts as 1, as C says for %g).
            f.text(b"0");
            if spec.flags.hash {
                let p = spec.precision.unwrap_or(6).max(1);
                f.text(b".");
                if p > 1 {
                    f.push(Piece::Repeat(b'0', (p - 1) as u64));
                }
            }
        }
        _ => {
            // %a, %A: the precision defaults to nothing at all here
            let p = spec.precision.unwrap_or(0).max(0);
            f.prefix(if up { b"0X" } else { b"0x" });
            f.text(b"0");
            if p > 0 || spec.flags.hash {
                f.text(b".");
                if p > 0 {
                    f.push(Piece::Repeat(b'0', p as u64));
                }
            }
            f.text(&[if up { b'P' } else { b'p' }, b'+', b'0']);
        }
    }
    f
}

/// `%f`: a fixed number of digits after the decimal point.
fn fixed(spec: &Spec, f: &mut Field, v: Ld, _up: bool) {
    let prec = spec.precision.unwrap_or(6).max(0);
    let d = dec_digits(v);
    let hi = (d.pt - 1).max(0);
    let lo = -prec;
    // digits past the exact expansion are zeros; they stream as a run instead
    let lo_mat = lo.max(last_pos(&d).min(0));
    let (digits, top) = window(&d, hi, lo_mat);
    f.sign(spec.flags, v.neg());
    let point = (top + 1).clamp(0, digits.len() as i64) as usize;
    let (int_part, frac_part) = digits.split_at(point);
    if int_part.is_empty() {
        f.text(b"0");
    } else {
        f.text(int_part);
    }
    if prec > 0 || spec.flags.hash {
        f.text(b".");
        f.text(frac_part);
        // the positions below the materialized window are zeros; they stream as a run
        let implicit = (lo_mat - lo).max(0) as u64;
        if implicit > 0 {
            f.push(Piece::Repeat(b'0', implicit));
        }
    }
}

/// `%e`: one digit before the point and an exponent.
fn sci(spec: &Spec, f: &mut Field, v: Ld, up: bool) {
    let prec = spec.precision.unwrap_or(6).max(0);
    let d = dec_digits(v);
    let hi = d.pt - 1;
    let lo = hi - prec;
    let lo_mat = lo.max(last_pos(&d));
    let (mut digits, mut top) = window(&d, hi, lo_mat);
    let mut lo_mat = lo_mat;
    if top > hi {
        // the rounding carried into a new position: the same count of significant digits
        // moves up with it, so the last position drops out
        digits.pop();
        top = hi + 1;
        lo_mat = lo;
    }
    f.sign(spec.flags, v.neg());
    let (first, rest) = digits.split_at(1.min(digits.len()));
    if first.is_empty() {
        f.text(b"0");
    } else {
        f.text(first);
    }
    if prec > 0 || spec.flags.hash {
        f.text(b".");
        f.text(rest);
        let implicit = (lo_mat - lo).max(0) as u64;
        if implicit > 0 {
            f.push(Piece::Repeat(b'0', implicit));
        }
    }
    sci_exponent(f, if up { b'E' } else { b'e' }, top);
}

/// `%g`: whichever of the two shapes is shorter, with insignificant zeros removed.
fn shortest(spec: &Spec, f: &mut Field, v: Ld, up: bool) {
    let prec = spec.precision.unwrap_or(6).max(1);
    let d = dec_digits(v);
    let hi = d.pt - 1;
    let lo = hi - (prec - 1);
    let mut lo_mat = lo.max(last_pos(&d).min(0));
    let (mut digits, mut top) = window(&d, hi, lo_mat);
    if top > hi {
        digits.pop();
        top = hi + 1;
        lo_mat = lo;
    }
    f.sign(spec.flags, v.neg());
    let alt = spec.flags.hash;
    if top < -4 || top >= prec {
        // scientific: the leading digit, then the rest as the fraction
        let (first, rest) = digits.split_at(1.min(digits.len()));
        f.text(if first.is_empty() { b"0" } else { first });
        let mut frac = rest.to_vec();
        let mut zeros = (lo_mat - lo).max(0) as usize;
        if !alt {
            zeros = 0;
            while frac.last() == Some(&b'0') {
                frac.pop();
            }
        }
        if !frac.is_empty() || zeros > 0 || alt {
            f.text(b".");
            f.text(&frac);
            if zeros > 0 {
                f.push(Piece::Repeat(b'0', zeros as u64));
            }
        }
        sci_exponent(f, if up { b'E' } else { b'e' }, top);
    } else {
        // fixed. The point sits after position 0: positions above the value's first
        // significant digit are zeros that still have to be printed.
        let lead_zeros = (-(top + 1)).max(0) as u64;
        let int_len = (top + 1).max(0) as usize;
        let (int_part, frac_part) = digits.split_at(int_len.min(digits.len()));
        f.text(if int_part.is_empty() { b"0" } else { int_part });
        let mut frac = frac_part.to_vec();
        let mut zeros = (lo_mat - lo).max(0) as usize;
        if !alt {
            zeros = 0;
            while frac.last() == Some(&b'0') {
                frac.pop();
            }
        }
        if !frac.is_empty() || lead_zeros > 0 || alt {
            f.text(b".");
            if lead_zeros > 0 {
                f.push(Piece::Repeat(b'0', lead_zeros));
            }
            f.text(&frac);
            // with `#` the digits the exact expansion does not reach are still printed, so
            // that a precision of P always leaves P significant digits on the field:
            // `%#g` of 1 is `1.00000`, of 100 `100.000`.
            if zeros > 0 {
                f.push(Piece::Repeat(b'0', zeros as u64));
            }
        }
    }
}
/// `%a`: the value's own bits, which is why this one needs no bigdecimal at all.
fn hex(spec: &Spec, f: &mut Field, v: Ld, up: bool) {
    let (mant, exp) = match v {
        Ld::Fin { mant, exp, .. } => (mant, exp),
        _ => return,
    };
    // glibc prints an x87 subnormal unnormalised (printf_fphex, the ldbl-96 variant): the
    // raw 64-bit mantissa field, point after its first hex digit, exponent fixed at
    // 2^(SUB_EXP+60) = 2^-16385. Normalising it here answered `0x1p-16445` for the
    // smallest subnormal, where the reference answers `0x0.000000000000001p-16385`. The
    // field of a subnormal is below 2^(SIG_BITS-1); at or above it the same `exp` is the
    // canonical form of the smallest normal, which prints normally.
    let sub = mant < (1u128 << (SIG_BITS - 1));
    let bl = if sub {
        SIG_BITS
    } else {
        128 - mant.leading_zeros() as usize
    };
    let k = bl.div_ceil(4);
    let mut hs: Vec<u8> = (0..k)
        .rev()
        .map(|i| hex_digit(((mant >> (4 * i)) & 0xf) as u32, up))
        .collect();
    let mut top_exp = 4 * (k as i64 - 1) + exp;
    let want = spec.precision.map(|p| p.max(0) as usize);
    if let Some(p) = want {
        if p + 1 < k {
            // drop the low hex digits, rounding half to even on the bits themselves
            let drop = 4 * (k - p - 1);
            let keep = mant >> drop;
            let half = 1u128 << (drop - 1);
            let rest = mant & ((1u128 << drop) - 1);
            let mut m = keep;
            if rest > half || (rest == half && keep & 1 == 1) {
                m += 1;
            }
            if 4 * (p + 1) < 128 && m >= (1u128 << (4 * (p + 1))) {
                // the rounding carried into a new hex digit
                m >>= 4;
                top_exp += 4;
            }
            hs = (0..=p)
                .rev()
                .map(|i| hex_digit(((m >> (4 * i)) & 0xf) as u32, up))
                .collect();
        }
    } else {
        while hs.last() == Some(&b'0') && hs.len() > 1 {
            hs.pop();
        }
    }
    f.sign(spec.flags, v.neg());
    f.prefix(if up { b"0X" } else { b"0x" });
    let (first, rest) = hs.split_at(1.min(hs.len()));
    f.text(if first.is_empty() { b"0" } else { first });
    if !rest.is_empty() || spec.flags.hash {
        f.text(b".");
        f.text(rest);
        if let Some(p) = want
            && p > rest.len()
        {
            f.push(Piece::Repeat(b'0', (p - rest.len()) as u64));
        }
    }
    let digits = top_exp.abs().to_string().into_bytes();
    f.text(&[
        if up { b'P' } else { b'p' },
        if top_exp < 0 { b'-' } else { b'+' },
    ]);
    f.text(&digits);
}

fn hex_digit(v: u32, up: bool) -> u8 {
    let c = char::from_digit(v, 16).unwrap_or('0') as u8;
    if up { c.to_ascii_uppercase() } else { c }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(fmt: &str, a: &str) -> String {
        let raw = crate::spec::scan(fmt.as_bytes(), 1);
        let spec = crate::numfmt::Spec::resolve(&raw, None, None);
        let v = crate::value::parse_float(a.as_bytes()).value;
        let f = render(&spec, v);
        String::from_utf8(f.to_bytes(&spec)).unwrap()
    }

    #[test]
    fn fixed() {
        assert_eq!(out("%f", "1.0"), "1.000000");
        assert_eq!(out("%.0f", "1.5"), "2");
        assert_eq!(out("%.1f", "0.25"), "0.2");
        assert_eq!(out("%.1f", "0.75"), "0.8");
        assert_eq!(out("%f", "1e10000"), "inf");
        assert_eq!(out("%.30f", "0.1"), "0.100000000000000000001355252716");
        assert_eq!(out("%.20f", "2.675"), "2.67499999999999999996");
        assert_eq!(out("%.1f", "1e-2"), "0.0");
        assert_eq!(out("%#f", "1"), "1.000000");
        assert_eq!(out("%.2f", "-3.5"), "-3.50");
    }

    #[test]
    fn scientific() {
        assert_eq!(out("%e", "1.0"), "1.000000e+00");
        assert_eq!(out("%.0e", "0"), "0e+00");
        assert_eq!(out("%.0e", "1.5"), "2e+00");
        assert_eq!(out("%e", "0.001"), "1.000000e-03");
        assert_eq!(out("%.2e", "999"), "9.99e+02");
        assert_eq!(out("%E", "1"), "1.000000E+00");
    }

    #[test]
    fn shortest_form() {
        assert_eq!(out("%g", "100000"), "100000");
        assert_eq!(out("%g", "1000000"), "1e+06");
        assert_eq!(out("%g", "0.0001"), "0.0001");
        assert_eq!(out("%g", "0.00001"), "1e-05");
        assert_eq!(out("%.5g", "1.23"), "1.23");
        assert_eq!(out("%#.5g", "1.23"), "1.2300");
        assert_eq!(out("%g", "100"), "100");
        assert_eq!(out("%.3g", "100"), "100");
        assert_eq!(out("%.1g", "0.04"), "0.04");
        assert_eq!(out("%.1g", "0.012"), "0.01");
        assert_eq!(out("%.1g", "1e15"), "1e+15");
    }

    #[test]
    fn a_hash_keeps_the_significant_digits_of_g() {
        // `#` turns off the stripping, so a precision of P leaves P significant digits
        // and the point is always there. Measured against the reference.
        assert_eq!(out("%#g", "1"), "1.00000");
        assert_eq!(out("%#g", "0"), "0.00000");
        assert_eq!(out("%#g", "-0"), "-0.00000");
        assert_eq!(out("%#.3g", "0"), "0.00");
        assert_eq!(out("%#.1g", "0"), "0.");
        assert_eq!(out("%#.0g", "0"), "0.");
        assert_eq!(out("%#g", "100"), "100.000");
        assert_eq!(out("%#g", "100000"), "100000.");
        assert_eq!(out("%#g", "0.0001"), "0.000100000");
        assert_eq!(out("%#.2g", "10"), "10.");
        assert_eq!(out("%#.0g", "1.5"), "2.");
        // the scientific shape already carried its zeros
        assert_eq!(out("%#g", "1e-5"), "1.00000e-05");
        assert_eq!(out("%#g", "1000000"), "1.00000e+06");
    }

    /// Approved deviation 2 (NOTES.md, Claude's review of the tip `aaa5c85`, 2026-11-10):
    /// with `#`, `g`/`G` must keep the trailing zeros, and glibc drops them when the rounding
    /// carries into the exponent — `%#.2g` of 99.95 is `1.e+02` there, where C11
    /// 7.21.6.1 (`P` significant digits, "trailing zeros are not removed") gives `1.0e+02`.
    /// It is the C library, not coreutils: `snprintf("%#.2g", 99.95)` through ctypes answers
    /// `1.e+02` on this host too. We keep the standard's answer. The rows without a carry
    /// match the reference (`10.`, `99.`, `9.99` — see `a_hash_keeps_the_significant_digits_of_g`
    /// and the matrix rows next to them).
    #[test]
    fn a_carry_into_the_exponent_keeps_the_significant_digits() {
        for (fmt, arg, ours, glibc) in [
            ("%#.2g", "99.95", "1.0e+02", "1.e+02"),
            ("%#.3g", "999.95", "1.00e+03", "1.e+03"),
            ("%#.4g", "9999.5", "1.000e+04", "1.e+04"),
            ("%#g", "999999.5", "1.00000e+06", "1.e+06"),
            ("%#.2G", "99.95", "1.0E+02", "1.E+02"),
            ("%#.2g", "-99.95", "-1.0e+02", "-1.e+02"),
        ] {
            assert_eq!(out(fmt, arg), ours, "{fmt} {arg}");
            assert_ne!(ours, glibc, "{fmt} {arg} is the deviation");
        }
        // the same values without `#` are not a deviation: both sides agree
        assert_eq!(out("%.2g", "99.95"), "1e+02");
        assert_eq!(out("%g", "999999.5"), "1e+06");
    }

    #[test]
    fn hexadecimal() {
        assert_eq!(out("%a", "0.5"), "0x8p-4");
        assert_eq!(out("%a", "1"), "0x8p-3");
        assert_eq!(out("%a", "100"), "0xc.8p+3");
        assert_eq!(out("%a", "-255"), "-0xf.fp+4");
        assert_eq!(out("%a", "3.14159"), "0xc.90fcf80dc33721dp-2");
        assert_eq!(out("%#.2a", "1"), "0x8.00p-3");
        assert_eq!(out("%.3a", "0.1"), "0xc.ccdp-7");
        assert_eq!(out("%a", "0.1"), "0xc.ccccccccccccccdp-7");
        assert_eq!(out("%.12a", "1e1893"), "0xa.a0edd620d43cp+6285");
        assert_eq!(out("%.5a", "3.14159"), "0xc.90fd0p-2");
    }

    /// glibc prints an x87 subnormal unnormalised (printf_fphex, the ldbl-96 variant):
    /// the raw 64-bit mantissa field with a point after its first hex digit, exponent
    /// fixed at 2^-16385. Expectations from `cargo xtask gnu-run printf -- '%La' ARG`.
    #[test]
    fn a_subnormal_prints_its_raw_field() {
        assert_eq!(out("%La", "0x1p-16445"), "0x0.000000000000001p-16385");
        assert_eq!(out("%A", "0x1p-16445"), "0X0.000000000000001P-16385");
        assert_eq!(out("%La", "0x1p-16383"), "0x4p-16385");
        assert_eq!(out("%La", "0x1p-16400"), "0x0.0002p-16385");
        assert_eq!(
            out("%La", "0x0038fc5f69ad42ab5bp-16445"),
            "0x3.8fc5f69ad42ab5bp-16385"
        );
        assert_eq!(
            out("%La", "0x79d74c45.p-16447"),
            "0x0.00000001e75d311p-16385"
        );
        assert_eq!(out("%La", "4e-4950"), "0x0.00000000000000bp-16385");
        assert_eq!(out("%La", "1e-4940"), "0x0.000000663278e62p-16385");
        // a precision cuts the field like any other significand; `#` keeps the point
        assert_eq!(out("%.3a", "0x1p-16400"), "0x0.000p-16385");
        assert_eq!(out("%#.2a", "0x1p-16400"), "0x0.00p-16385");
        assert_eq!(out("%.3a", "0x1p-16383"), "0x4.000p-16385");
        // rounding a subnormal up to the top of the grid gives the smallest normal, which
        // glibc prints with the same exponent
        assert_eq!(out("%La", "0x7fffffffffffffff.8p-16445"), "0x8p-16385");
        // below half the grid step it is zero, and %g/%e take the value's own digits
        assert_eq!(out("%La", "0x1p-16446"), "0x0p+0");
        assert_eq!(out("%g", "0x1p-16445"), "3.6452e-4951");
    }

    #[test]
    fn a_zero_flag_pads_after_the_hex_prefix() {
        // glibc keeps `0x` with the sign in the head of the field: the zeros follow it
        assert_eq!(out("%010a", "1"), "0x00008p-3");
        assert_eq!(out("%010A", "1"), "0X00008P-3");
        assert_eq!(out("%010.2a", "1"), "0x08.00p-3");
        assert_eq!(out("%010a", "0"), "0x00000p+0");
        assert_eq!(out("%010a", "-1"), "-0x0008p-3");
        assert_eq!(out("%#010a", "8"), "0x0008.p+0");
        // space padding does not care where the prefix sits
        assert_eq!(out("%10a", "1"), "    0x8p-3");
        assert_eq!(out("%-10a", "1"), "0x8p-3    ");
    }
}
