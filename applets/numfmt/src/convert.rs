// Derived from GNU coreutils 9.4 src/numfmt.c, Copyright (C) Free Software
// Foundation, Inc., GPL-3.0-or-later.
//! The numeric core of `numfmt`: parsing (`simple_strtod_human`) and formatting
//! (`double_to_human` / `prepare_padded_number`), a faithful port of GNU coreutils
//! 9.4 `src/numfmt.c` operating on the emulated x87 `long double` ([`crate::ld::Ld`]).
//!
//! Every arithmetic step mirrors the x87 instruction sequence GNU emits (one
//! rounding per FMUL/FDIV/FADD, ties-to-even), so boundaries such as
//! `--to=si 4.5` → `4` reproduce exactly.  Diagnostic *messages* and exit codes
//! live in [`crate::run`]; this module only returns structured outcomes.

use crate::fmt::fmt_fixed;
use crate::ld::{
    Ld, accum_digits, expld, ld_lt, powerld, round_ceiling, round_floor, round_from_zero,
    round_nearest, round_to_zero, simple_round,
};

/// `MAX_UNSCALED_DIGITS` (== `LDBL_DIG`, numfmt.c:159).
pub const MAX_UNSCALED_DIGITS: usize = 18;
/// `MAX_ACCEPTABLE_DIGITS` (numfmt.c:165): values above this cannot be printed.
pub const MAX_ACCEPTABLE_DIGITS: usize = 33;

/// `enum scale_type` (numfmt.c:145).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scale {
    None,
    Auto,
    Si,
    Iec,
    IecI,
}

impl Scale {
    /// `default_scale_base`: IEC/IEC_I use 1024, everything else 1000.
    pub fn default_base(self) -> u64 {
        match self {
            Scale::Iec | Scale::IecI => 1024,
            Scale::None | Scale::Auto | Scale::Si => 1000,
        }
    }
}

/// `enum round_type` (numfmt.c:151). The default is GNU's `--round=from-zero`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Round {
    Up,
    Down,
    #[default]
    FromZero,
    ToZero,
    Nearest,
}

impl Round {
    /// The matching `simple_round_*` helper.
    pub fn round_fn(self) -> fn(&Ld) -> i64 {
        match self {
            Round::Up => round_ceiling,
            Round::Down => round_floor,
            Round::FromZero => round_from_zero,
            Round::ToZero => round_to_zero,
            Round::Nearest => round_nearest,
        }
    }
}

/// `valid_suffix` (numfmt.c:237).  Note the GNU quirk: `strchr(valid_suffixes, '\0')`
/// returns non-NULL, so a NUL byte "is" a valid (power-0) suffix.  This is only
/// reachable when the end pointer sits on the terminator.
pub fn valid_suffix(b: u8) -> bool {
    if b == 0 {
        return true;
    }
    matches!(
        b,
        b'K' | b'M' | b'G' | b'T' | b'P' | b'E' | b'Z' | b'Y' | b'R' | b'Q'
    )
}

/// `suffix_power` (numfmt.c:243).
pub fn suffix_power(b: u8) -> i32 {
    match b {
        b'K' => 1,
        b'M' => 2,
        b'G' => 3,
        b'T' => 4,
        b'P' => 5,
        b'E' => 6,
        b'Z' => 7,
        b'Y' => 8,
        b'R' => 9,
        b'Q' => 10,
        _ => 0,
    }
}

/// `suffix_power_char` (numfmt.c:305).
pub fn suffix_power_char(power: i32) -> &'static str {
    match power {
        0 => "",
        1 => "K",
        2 => "M",
        3 => "G",
        4 => "T",
        5 => "P",
        6 => "E",
        7 => "Z",
        8 => "Y",
        9 => "R",
        10 => "Q",
        _ => "(error)",
    }
}

/// `enum simple_strtod_error` (numfmt.c:448).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sse {
    Ok,
    OkPrecisionLoss,
    Overflow,
    InvalidNumber,
    /// `SSE_VALID_BUT_FORBIDDEN_SUFFIX`
    ForbiddenSuffix,
    InvalidSuffix,
    MissingISuffix,
}

/// Outcome of [`simple_strtod_human`]: the value, its input precision, the end
/// pointer (byte offset into the input) and the parse status.
#[derive(Clone, Copy, Debug)]
pub struct HumanParse {
    pub val: Ld,
    pub precision: usize,
    pub end: usize,
    pub sse: Sse,
}

/// Result of [`simple_strtod_int`] (and of the fraction sub-parse).
struct IntParse {
    val: Ld,
    end: usize,
    negative: bool,
    sse: Sse,
}

/// `isblank` in the C locale: space or horizontal tab (numfmt.c uses `isblank`).
#[inline]
pub fn is_blank(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

/// `field_sep` (system.h:163): `isblank`, plus `'\n'` — which only matters under
/// `--zero-terminated`, where a record can contain newlines.
#[inline]
pub fn field_sep(b: u8) -> bool {
    is_blank(b) || b == b'\n'
}

/// The locale decimal point.  The reference environment is the C locale, where
/// `nl_langinfo(RADIXCHAR)` is `"."`.
const DECIMAL_POINT: &[u8] = b".";

/// `simple_strtod_int` (numfmt.c:481).  Accumulates ASCII digits into a `long
/// double` (`val = val*10 + digit`, two roundings per digit), counting only
/// non-leading-zero digits for the precision-loss / overflow limits.
fn simple_strtod_int(input: &[u8], mut pos: usize) -> IntParse {
    let mut negative = false;
    if pos < input.len() && input[pos] == b'-' {
        pos += 1;
        negative = true;
    }
    let mut val = Ld::ZERO;
    let mut digits = 0usize;
    let mut found_digit = false;
    let mut sse = Sse::Ok;
    let ten = Ld::from_u64(10);
    // Fast path (G10: a `Ld` mul+add per digit was the parse cost): accumulate
    // ASCII digits into an exact integer while the value stays below 2^64. Every
    // intermediate is an integer the 64-bit significand holds exactly, so
    // `val*10 + digit` rounds nothing there and converting the accumulator once
    // is bit-identical to the per-digit loop below. The digit counting and the
    // precision/overflow limits run inside both loops, exactly as GNU's do.
    let mut acc: u64 = 0;
    let exact_limit = u128::from(u64::MAX) + 1;
    while pos < input.len() && input[pos].is_ascii_digit() {
        let digit = (input[pos] - b'0') as u64;
        let next = u128::from(acc)
            .checked_mul(10)
            .and_then(|p| p.checked_add(u128::from(digit)))
            .filter(|n| *n < exact_limit);
        let Some(next) = next else { break };
        found_digit = true;
        if acc != 0 || digit != 0 {
            digits += 1;
        }
        if digits > MAX_UNSCALED_DIGITS {
            sse = Sse::OkPrecisionLoss;
        }
        if digits > MAX_ACCEPTABLE_DIGITS {
            return IntParse {
                val: Ld::ZERO,
                end: pos,
                negative,
                sse: Sse::Overflow,
            };
        }
        acc = next as u64;
        pos += 1;
    }
    if pos < input.len() && input[pos].is_ascii_digit() {
        // The accumulator left the exact range: finish digit by digit, as GNU does.
        val = Ld::from_u64(acc);
        while pos < input.len() && input[pos].is_ascii_digit() {
            let digit = (input[pos] - b'0') as u64;
            found_digit = true;
            if !val.is_zero() || digit != 0 {
                digits += 1;
            }
            if digits > MAX_UNSCALED_DIGITS {
                sse = Sse::OkPrecisionLoss;
            }
            if digits > MAX_ACCEPTABLE_DIGITS {
                return IntParse {
                    val: Ld::ZERO,
                    end: pos,
                    negative,
                    sse: Sse::Overflow,
                };
            }
            val = val.mul(&ten);
            val = val.add(&Ld::from_u64(digit));
            pos += 1;
        }
    } else if acc != 0 {
        // The fast path consumed every digit: the accumulator is exact.
        val = Ld::from_u64(acc);
    }
    if !found_digit && !input[pos..].starts_with(DECIMAL_POINT) {
        return IntParse {
            val: Ld::ZERO,
            end: pos,
            negative,
            sse: Sse::InvalidNumber,
        };
    }
    if negative {
        val = val.neg();
    }
    IntParse {
        val,
        end: pos,
        negative,
        sse,
    }
}

/// Result of [`simple_strtod_float`].
struct FloatParse {
    val: Ld,
    precision: usize,
    end: usize,
    sse: Sse,
}

/// `simple_strtod_float` (numfmt.c:537): `NNNN[.NNNNN]`.
fn simple_strtod_float(input: &[u8]) -> FloatParse {
    let ip = simple_strtod_int(input, 0);
    if ip.sse != Sse::Ok && ip.sse != Sse::OkPrecisionLoss {
        return FloatParse {
            val: ip.val,
            precision: 0,
            end: ip.end,
            sse: ip.sse,
        };
    }
    let mut val = ip.val;
    let mut precision = 0usize;
    let mut pos = ip.end;
    let mut sse = ip.sse;

    if input[pos..].starts_with(DECIMAL_POINT) {
        pos += DECIMAL_POINT.len();
        let fp = simple_strtod_int(input, pos);
        if fp.sse != Sse::Ok && fp.sse != Sse::OkPrecisionLoss {
            return FloatParse {
                val,
                precision,
                end: fp.end,
                sse: fp.sse,
            };
        }
        if fp.sse == Sse::OkPrecisionLoss {
            sse = Sse::OkPrecisionLoss;
        }
        if fp.negative {
            // A '-' inside the fraction is invalid.
            return FloatParse {
                val,
                precision,
                end: fp.end,
                sse: Sse::InvalidNumber,
            };
        }
        let exponent = fp.end - pos;
        let mut val_frac = fp.val.div(&powerld(10, exponent as i32));
        if ip.negative {
            val = val.sub(&val_frac);
        } else {
            val = val.add(&val_frac);
        }
        let _ = &mut val_frac;
        precision = exponent;
        pos = fp.end;
    }
    FloatParse {
        val,
        precision,
        end: pos,
        sse,
    }
}

/// `simple_strtod_human` (numfmt.c:619): a float plus an optional suffix, scaled
/// according to `allowed`.  Returns the value, precision, end pointer and status.
pub fn simple_strtod_human(input: &[u8], allowed: Scale) -> HumanParse {
    let fp = simple_strtod_float(input);
    if fp.sse != Sse::Ok && fp.sse != Sse::OkPrecisionLoss {
        return HumanParse {
            val: fp.val,
            precision: fp.precision,
            end: fp.end,
            sse: fp.sse,
        };
    }
    let mut val = fp.val;
    let mut precision = fp.precision;
    let mut pos = fp.end;
    let sse = fp.sse;
    let mut scale_base = allowed.default_base();
    let mut power = 0i32;

    if pos < input.len() {
        // Process suffix: skip blanks between number and suffix.
        while pos < input.len() && is_blank(input[pos]) {
            pos += 1;
        }
        if pos >= input.len() || !valid_suffix(input[pos]) {
            return HumanParse {
                val,
                precision,
                end: pos,
                sse: Sse::InvalidSuffix,
            };
        }
        if allowed == Scale::None {
            return HumanParse {
                val,
                precision,
                end: pos,
                sse: Sse::ForbiddenSuffix,
            };
        }
        power = suffix_power(input[pos]);
        pos += 1;
        if allowed == Scale::Auto && pos < input.len() && input[pos] == b'i' {
            scale_base = 1024;
            pos += 1;
        }
        precision = 0;
    }

    if allowed == Scale::IecI {
        if pos < input.len() && input[pos] == b'i' {
            pos += 1;
        } else {
            return HumanParse {
                val,
                precision,
                end: pos,
                sse: Sse::MissingISuffix,
            };
        }
    }

    let multiplier = powerld(scale_base, power);
    val = val.mul(&multiplier);
    HumanParse {
        val,
        precision,
        end: pos,
        sse,
    }
}

/// Formatting options derived from `--format`. The C locale groups nothing, so the
/// `'` flag has no formatting effect (spec card §3); it is kept on [`FormatSpec`]
/// only so `--grouping`'s conflict checks can see it was given.
#[derive(Clone, Copy, Debug)]
pub struct FormatOpts {
    /// `zero_padding_width` from `--format=%0Nf`.
    pub zero_padding_width: usize,
    /// `user_precision` from `--format=%.Nf` (`None` when not set).
    pub user_precision: Option<usize>,
}

impl FormatOpts {
    #[allow(dead_code)] // used by the unit tests below
    pub const fn plain() -> FormatOpts {
        FormatOpts {
            zero_padding_width: 0,
            user_precision: None,
        }
    }
}

/// Why [`prepare_number`] could not produce output. Each carries the value for the
/// `%Lg` inside GNU's message.
#[derive(Clone, Copy, Debug)]
pub enum PrepDiag {
    /// `value/precision too large to be printed: '%Lg/N' (consider using --to)`
    ValuePrecisionTooLarge { val: Ld, precision: u64 },
    /// `value too large to be printed: '%Lg' (consider using --to)`
    ValueTooLarge { val: Ld },
    /// `value too large to be printed: '%Lg' (cannot handle values > 999Q)`
    TooLarge999Q { val: Ld },
    /// `failed to prepare value '%Lf' for printing` (hard exit-1, unconditional).
    PrepareFailure { val: Ld },
}

/// `double_to_human` (numfmt.c:733) plus the `prepare_padded_number` guard
/// checks (numfmt.c:1206).  Returns the formatted number (without `--suffix` and
/// without padding) or the reason it could not be produced.
///
/// `precision` is the value's input precision; `opts.user_precision` overrides it
/// for the scaled path exactly as the `user_precision` global does in C.
pub fn prepare_number(
    val: &Ld,
    precision: usize,
    opts: &FormatOpts,
    scale_to: Scale,
    round: Round,
) -> Result<String, PrepDiag> {
    let precision_used = opts.user_precision.unwrap_or(precision);

    // Can't reliably print too-large values without auto-scaling.
    let mut x = 0i32;
    expld(val, 10, &mut x);
    let x_us = if x < 0 { 0i64 } else { x as i64 };

    if scale_to == Scale::None && x_us + precision_used as i64 > MAX_UNSCALED_DIGITS as i64 {
        return Err(if precision_used != 0 {
            PrepDiag::ValuePrecisionTooLarge {
                val: *val,
                precision: precision_used as u64,
            }
        } else {
            PrepDiag::ValueTooLarge { val: *val }
        });
    }

    if x > MAX_ACCEPTABLE_DIGITS as i32 - 1 {
        return Err(PrepDiag::TooLarge999Q { val: *val });
    }

    double_to_human(val, precision_used, opts, scale_to, round)
}

/// `double_to_human` (numfmt.c:733).  Builds the `%.*Lf` format GNU assembles and
/// renders through [`fmt_fixed`].  The C buffer is 128 bytes (127 for the scaled
/// path, to leave room for a trailing `i`); an overflow is [`PrepDiag::PrepareFailure`].
fn double_to_human(
    val: &Ld,
    precision_used: usize,
    opts: &FormatOpts,
    scale_to: Scale,
    round: Round,
) -> Result<String, PrepDiag> {
    if scale_to == Scale::None {
        // val = val * 10^p; val = simple_round(val); val = val / 10^p
        let p = powerld(10, precision_used as i32);
        let mut v = val.mul(&p);
        v = simple_round(&v, round.round_fn());
        v = v.div(&p);
        // snprintf(buf, 128, "%[0W].*Lf", precision, val)
        return match fmt_fixed(&v, precision_used) {
            Some(s) if s.len() < 128 => Ok(apply_zero_padding(s, opts.zero_padding_width)),
            _ => Err(PrepDiag::PrepareFailure { val: v }),
        };
    }

    // Scaling requested by user.
    let scale_base = scale_to.default_base();
    let mut power = 0i32;
    let mut v = expld(val, scale_base, &mut power);

    // Perform rounding.
    let power_adjust: i64 = match opts.user_precision {
        Some(up) => {
            let three = (power as i64) * 3;
            if three < up as i64 { three } else { up as i64 }
        }
        None => {
            if ld_lt(&v.abs(), &Ld::from_u64(10)) {
                1
            } else {
                0
            }
        }
    };

    let adj = powerld(10, power_adjust as i32);
    v = v.mul(&adj);
    v = simple_round(&v, round.round_fn());
    v = v.div(&adj);

    // Two special cases after rounding: 999.99 -> 1000 (scale down), 9.99 -> 10.
    if !ld_lt(&v.abs(), &Ld::from_u64(scale_base)) {
        v = v.div(&Ld::from_u64(scale_base));
        power += 1;
    }

    let show_decimal_point = !v.is_zero() && ld_lt(&v.abs(), &Ld::from_u64(10)) && power > 0;
    let prec = match opts.user_precision {
        Some(up) => up,
        None => usize::from(show_decimal_point),
    };

    // snprintf(buf, buf_size - 1, "%[0W].*Lf%s", prec, val, suffix_power_char(power))
    let suffix_char = suffix_power_char(power);
    let mut out = match fmt_fixed(&v, prec) {
        Some(s) if s.len() < 127 => apply_zero_padding(s, opts.zero_padding_width),
        _ => return Err(PrepDiag::PrepareFailure { val: v }),
    };
    out.push_str(suffix_char);
    if out.len() >= 127 {
        return Err(PrepDiag::PrepareFailure { val: v });
    }
    if scale_to == Scale::IecI && power > 0 {
        out.push('i');
    }
    Ok(out)
}

/// Applies the `%0Nf` width GNU embeds in the `snprintf` format (numfmt.c:750).
/// A width that cannot fit the 128-byte buffer truncates there, and GNU reports
/// `failed to prepare value ... for printing` (numfmt.c:753).
fn apply_zero_padding(s: String, width: usize) -> String {
    if width == 0 || s.len() >= width {
        s
    } else if width > 126 {
        // The expanded value cannot fit; let the caller's length checks fail.
        "0".repeat(127)
    } else {
        zero_pad(&s, width)
    }
}

/// Re-exported for [`crate::run`]'s field splitter.
pub fn field_is_blank(b: u8) -> bool {
    is_blank(b)
}

/// The global state `--format` mutates in `parse_format_string` (numfmt.c:1055):
/// the padding width and alignment, which `--padding` may already have set (a format
/// width replaces the width, but only a negative one moves the alignment — the C
/// code's `else` branches leave `padding_alignment` alone).
#[derive(Clone, Copy, Debug, Default)]
pub struct Padding {
    pub width: usize,
    pub left: bool,
}

/// What `--format` leaves behind besides the padding state.
#[derive(Clone, Debug)]
pub struct FormatSpec {
    /// The `'` flag of the directive (`%'f`); C locale groups nothing.
    pub grouping: bool,
    /// The width of `%0Nf`.
    pub zero_padding_width: usize,
    /// The precision of `%.Nf`.
    pub user_precision: Option<usize>,
    /// The literal text before the directive (the format's `prefix`).
    pub prefix: Vec<u8>,
    /// The literal text after the directive (the format's `suffix`).
    pub suffix: Vec<u8>,
    /// Whether the directive set a padding width (the `--debug` "format padding
    /// overriding --padding" warning keys on it together with a given `--padding`).
    pub padding_set: bool,
    /// `true` when the directive was `%0Nf` with `N > 0` (`zero_padding && pad > 0`).
    pub zero_width: bool,
}

/// `parse_format_string` (numfmt.c:1053): the directive grammar is
/// `%[0]['][-][N][.][N]f` with literal text around it, `%%` a literal `%`.
/// The error is GNU's message without the `numfmt: ` prefix; callers report it as
/// `error (EXIT_FAILURE, 0, …)` (no `Try` line, exit 1).
pub fn parse_format_string(
    fmt: &[u8],
    pad: &mut Padding,
    user_padding_given: bool,
) -> Result<(FormatSpec, bool), String> {
    let q = |s: &[u8]| crate::argmatch::quote_bytes(s);
    // The directive scan: every run that is not a lone `%` is prefix text.
    let mut i = 0usize;
    let mut prefix_len = 0usize;
    loop {
        let c = *fmt.get(i).unwrap_or(&0);
        let nxt = *fmt.get(i + 1).unwrap_or(&0);
        if c == b'%' && nxt != b'%' {
            break;
        }
        if c == 0 {
            return Err(format!("format {} has no % directive", q(fmt)));
        }
        prefix_len += 1;
        i += usize::from(c == b'%') + 1;
    }
    i += 1;
    // Modifiers, in any order, blanks between them skipped.
    let mut grouping = false;
    let mut zero_padding = false;
    loop {
        let mut skip = 0;
        while fmt.get(i + skip) == Some(&b' ') {
            skip += 1;
        }
        i += skip;
        match *fmt.get(i).unwrap_or(&0) {
            b'\'' => {
                grouping = true;
                i += 1;
            }
            b'0' => {
                zero_padding = true;
                i += 1;
            }
            _ if skip == 0 => break,
            _ => {}
        }
    }
    // The width: base-10 `strtol` from `i`, consumed only when it read a number.
    let (sv, end, ovf) = strtol_at(fmt, i);
    if ovf {
        return Err(format!("invalid format {} (width overflow)", q(fmt)));
    }
    let mut padding_set = false;
    let mut zero_width = false;
    let mut zero_padding_width = 0;
    if end != i && sv != 0 {
        padding_set = true;
        if sv < 0 {
            pad.left = true;
            pad.width = sv.unsigned_abs() as usize;
        } else if zero_padding {
            // the width goes into the printf format ("0%ld"), so it applies to the
            // number itself, before the `--suffix` and the padding (numfmt.c:750)
            zero_width = true;
            zero_padding_width = sv as usize;
        } else {
            pad.width = sv as usize;
        }
    }
    i = end;
    // ... and the precision.
    if *fmt.get(i).unwrap_or(&0) == 0 {
        return Err(format!("format {} ends in %", q(fmt)));
    }
    let mut user_precision = None;
    if *fmt.get(i).unwrap_or(&0) == b'.' {
        i += 1;
        let first = *fmt.get(i).unwrap_or(&0);
        let (pv, pend, povf) = strtol_at(fmt, i);
        if povf || pv < 0 || first == b' ' || first == b'\t' || first == b'+' {
            return Err(format!("invalid precision in format {}", q(fmt)));
        }
        user_precision = Some(pv as usize);
        i = pend;
    }
    if *fmt.get(i).unwrap_or(&0) != b'f' {
        return Err(format!(
            "invalid format {}, directive must be %[0]['][-][N][.][N]f",
            q(fmt)
        ));
    }
    i += 1;
    // Nothing but literal text may follow; another lone `%` is an error.
    let mut j = i;
    while let Some(&c) = fmt.get(j) {
        if c == b'%' && *fmt.get(j + 1).unwrap_or(&0) != b'%' {
            return Err(format!("format {} has too many % directives", q(fmt)));
        }
        j += usize::from(c == b'%') + 1;
    }
    let warn = user_padding_given && padding_set && !(zero_padding && sv > 0);
    Ok((
        FormatSpec {
            grouping,
            zero_padding_width,
            user_precision,
            prefix: fmt[..prefix_len].to_vec(),
            suffix: fmt[i..].to_vec(),
            padding_set,
            zero_width,
        },
        warn,
    ))
}

/// Base-10 `strtol` from `fmt[at]`: leading blanks, one sign, digits. Returns the
/// value (clamped nowhere — the caller range-checks), the end offset, and whether
/// it overflows `long` (glibc sets `ERANGE` and returns ±`LONG_MAX`).
fn strtol_at(fmt: &[u8], at: usize) -> (i128, usize, bool) {
    let start = at;
    let mut at = at;
    while matches!(fmt.get(at), Some(b' ') | Some(b'\t')) {
        at += 1;
    }
    let mut neg = false;
    match fmt.get(at) {
        Some(b'+') => at += 1,
        Some(b'-') => {
            neg = true;
            at += 1;
        }
        _ => {}
    }
    let mut v: i128 = 0;
    let mut ovf = false;
    let mut end = at;
    let mut ndigits = 0u32;
    let mut saw = false;
    let mut leading_zeros = true;
    while let Some(&d) = fmt.get(at) {
        if !d.is_ascii_digit() {
            break;
        }
        if leading_zeros && d == b'0' {
            at += 1;
            saw = true;
            end = at;
            continue;
        }
        leading_zeros = false;
        ndigits += 1;
        saw = true;
        end = at + 1;
        if ndigits <= 19 && v <= i128::from(i64::MAX) {
            v = v * 10 + i128::from(d - b'0');
            if v > i128::from(i64::MAX) {
                ovf = true;
            }
        } else {
            ovf = true;
        }
        at += 1;
    }
    if ndigits == 0 {
        // glibc's strtol leaves *endptr at the start when it converts no digit:
        // `%-f` and `%+f` leave the sign unconsumed, so the directive check
        // below sees `-`/`+` where it wants `f` and refuses (G12 round 1,
        // finding 1: GNU 9.4 exits 1 on both). The end stays digit-free, so
        // the caller's `end != i` ("a width was read") test is still false
        // and `%+0f` (a valid directive) is unaffected.
        return (0, if saw { end } else { start }, false);
    }
    if neg {
        v = -v;
    }
    // LONG_MIN is -2^63: C rejects `pad < -LONG_MAX`, so -2^63 is out too, and
    // anything past ±(2^63-1) sets ERANGE.
    ovf |= v > i128::from(i64::MAX) || v < -(i128::from(i64::MAX));
    (v, at, ovf)
}

/// glibc's `%0Wf` zero padding of a formatted number: zeros after the sign, to a
/// total width of `width` — the sign counts toward the width, as C's `printf`
/// counts it for `%0Wf`.
fn zero_pad(s: &str, width: usize) -> String {
    let (sign, digits) = match s.strip_prefix('-') {
        Some(d) => ("-", d),
        None => ("", s),
    };
    if sign.len() + digits.len() >= width {
        return s.to_string();
    }
    format!(
        "{sign}{}{digits}",
        "0".repeat(width - sign.len() - digits.len())
    )
}

/// Accumulate digits exactly as `simple_strtod_int` does (used by tests/tools).
#[allow(dead_code)]
pub fn accum(input: &[u8]) -> Ld {
    let mut digits = Vec::new();
    for &b in input {
        if b.is_ascii_digit() {
            digits.push(b);
        } else {
            break;
        }
    }
    accum_digits(&Ld::ZERO, &digits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str, scale: Scale) -> HumanParse {
        simple_strtod_human(s.as_bytes(), scale)
    }

    #[test]
    fn parses_integers() {
        let p = parse("1000", Scale::None);
        assert_eq!(p.sse, Sse::Ok);
        assert_eq!(p.val, Ld::from_i64(1000));
        assert_eq!(p.precision, 0);
    }

    #[test]
    fn parses_fraction() {
        let p = parse("1.5", Scale::None);
        assert_eq!(p.sse, Sse::Ok);
        assert_eq!(p.precision, 1);
        // 1.5 exactly
        assert_eq!(p.val, Ld::from_i64(3).div(&Ld::from_i64(2)));
    }

    #[test]
    fn dot_alone_is_invalid() {
        assert_eq!(parse(".", Scale::None).sse, Sse::InvalidNumber);
        assert_eq!(parse("5.", Scale::None).sse, Sse::InvalidNumber);
    }

    #[test]
    fn leading_zeros_not_counted() {
        // "007" -> 7, precision-loss counter sees 1 digit.
        let p = parse("007", Scale::None);
        assert_eq!(p.val, Ld::from_i64(7));
        assert_eq!(p.sse, Sse::Ok);
    }

    #[test]
    fn suffix_si() {
        let p = parse("1K", Scale::Si);
        assert_eq!(p.sse, Sse::Ok);
        assert_eq!(p.val, Ld::from_i64(1000));
        assert_eq!(p.precision, 0);
    }

    #[test]
    fn suffix_none_forbidden() {
        assert_eq!(parse("1K", Scale::None).sse, Sse::ForbiddenSuffix);
    }

    #[test]
    fn suffix_auto_ki() {
        let p = parse("1Ki", Scale::Auto);
        assert_eq!(p.sse, Sse::Ok);
        assert_eq!(p.val, Ld::from_i64(1024));
    }

    #[test]
    fn iec_i_requires_i() {
        assert_eq!(parse("5", Scale::IecI).sse, Sse::MissingISuffix);
        let p = parse("1Ki", Scale::IecI);
        assert_eq!(p.sse, Sse::Ok);
        assert_eq!(p.val, Ld::from_i64(1024));
    }

    #[test]
    fn overflow_34_digits() {
        let s = "9".repeat(34);
        assert_eq!(parse(&s, Scale::None).sse, Sse::Overflow);
    }

    #[test]
    fn precision_loss_19_digits() {
        let s = "9".repeat(19);
        assert_eq!(parse(&s, Scale::None).sse, Sse::OkPrecisionLoss);
    }

    #[test]
    fn negative_fraction_invalid() {
        assert_eq!(parse("5.-3", Scale::None).sse, Sse::InvalidNumber);
    }

    #[test]
    fn to_si_4_and_5() {
        // --to=si 4.5 -> 4 (from-zero rounding at prec 0)
        let p = parse("4.5", Scale::None);
        let out = prepare_number(
            &p.val,
            p.precision,
            &FormatOpts::plain(),
            Scale::Si,
            Round::FromZero,
        )
        .unwrap();
        assert_eq!(out, "4");
        let p = parse("5.5", Scale::None);
        let out = prepare_number(
            &p.val,
            p.precision,
            &FormatOpts::plain(),
            Scale::Si,
            Round::FromZero,
        )
        .unwrap();
        assert_eq!(out, "6");
    }

    #[test]
    fn to_si_1000() {
        let p = parse("1000", Scale::None);
        let out = prepare_number(
            &p.val,
            p.precision,
            &FormatOpts::plain(),
            Scale::Si,
            Round::FromZero,
        )
        .unwrap();
        assert_eq!(out, "1.0K");
    }

    #[test]
    fn unscaled_identity() {
        // --round=up 0.1 (unscaled) -> 0.1
        let p = parse("0.1", Scale::None);
        let out = prepare_number(
            &p.val,
            p.precision,
            &FormatOpts::plain(),
            Scale::None,
            Round::Up,
        )
        .unwrap();
        assert_eq!(out, "0.1");
    }

    // ---- parse_format_string ------------------------------------------------

    fn parse_fmt(fmt: &str) -> Result<(FormatSpec, Padding), String> {
        let mut pad = Padding::default();
        parse_format_string(fmt.as_bytes(), &mut pad, false).map(|(spec, _)| (spec, pad))
    }

    #[test]
    fn fmt_bare() {
        let (s, pad) = parse_fmt("%f").unwrap();
        assert!(s.prefix.is_empty() && s.suffix.is_empty());
        assert_eq!(pad.width, 0);
        assert!(!s.padding_set);
    }

    #[test]
    fn fmt_width_and_precision() {
        let (_, pad) = parse_fmt("%10f").unwrap();
        assert_eq!(pad.width, 10);
        assert!(!pad.left);
        let (_, pad) = parse_fmt("%-10f").unwrap();
        assert_eq!(pad.width, 10);
        assert!(pad.left);
        let (s, _) = parse_fmt("%.2f").unwrap();
        assert_eq!(s.user_precision, Some(2));
        let (s, _) = parse_fmt("%010f").unwrap();
        assert_eq!(s.zero_padding_width, 10);
        let (s, pad) = parse_fmt("%5.2f").unwrap();
        assert_eq!(pad.width, 5);
        assert_eq!(s.user_precision, Some(2));
    }

    #[test]
    fn fmt_zero_padding_applies() {
        // pitfall 7: %010f of 12 is 0000000012.
        let p = parse("12", Scale::None);
        let opts = FormatOpts {
            zero_padding_width: 10,
            user_precision: None,
        };
        let out = prepare_number(&p.val, p.precision, &opts, Scale::None, Round::FromZero).unwrap();
        assert_eq!(out, "0000000012");
    }

    #[test]
    fn fmt_literal_text() {
        // GNU's prefix accounting is a count of loop iterations, not of bytes (the
        // "%%" pair advances two bytes but adds one): `%%%f%%` keeps a single `%`
        // before the directive - verified against the real binary - and `%%` after.
        let (s, _) = parse_fmt("%%%f%%").unwrap();
        assert_eq!(s.prefix, b"%");
        assert_eq!(s.suffix, b"%%");
        let (s, _) = parse_fmt("%%-%%%f-%%").unwrap();
        assert_eq!(s.prefix, b"%%-");
        assert_eq!(s.suffix, b"-%%");
    }

    #[test]
    fn fmt_errors() {
        // The messages quote the format, as C's `quote (fmt)` does.
        assert_eq!(
            parse_fmt("abc").unwrap_err(),
            "format ‘abc’ has no % directive"
        );
        assert_eq!(parse_fmt("%").unwrap_err(), "format ‘%’ ends in %");
        assert_eq!(
            parse_fmt("%f%f").unwrap_err(),
            "format ‘%f%f’ has too many % directives"
        );
        assert_eq!(
            parse_fmt("%d").unwrap_err(),
            "invalid format ‘%d’, directive must be %[0]['][-][N][.][N]f"
        );
        assert!(parse_fmt("%.1").is_err());
        assert!(parse_fmt("%99999999999999999999f").is_err());
        assert!(parse_fmt("%. 2f").is_err());
        assert!(parse_fmt("%.+2f").is_err());
    }

    #[test]
    fn fmt_sign_without_a_digit_is_refused() {
        // glibc's strtol leaves endptr at the start when it converts no digit, so
        // the sign is not consumed and the next byte is the directive's, not
        // `f` or `.`: GNU refuses (G12 round 1, finding 1).
        assert!(parse_fmt("%-f").is_err());
        assert!(parse_fmt("%+f").is_err());
        assert!(parse_fmt("%-.2f").is_err());
        assert!(parse_fmt("%+.2f").is_err());
        // A digit after the sign is a width and stays valid.
        assert!(parse_fmt("%+10f").is_ok());
        assert!(parse_fmt("%+0f").is_ok());
        assert!(parse_fmt("%-10f").is_ok());
        // The precision path refuses it the same way.
        assert!(parse_fmt("%.+2f").is_err());
        assert!(parse_fmt("%.2f").is_ok());
    }

    #[test]
    fn fmt_grouping_flag() {
        let (s, _) = parse_fmt("%'f").unwrap();
        assert!(s.grouping);
    }
}
