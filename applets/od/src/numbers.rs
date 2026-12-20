//! The numbers GNU's `od` reads with gnulib `xstrtol`, which the core's
//! [`gnu::parse_gnu_size_with`] alone cannot: it is `strtoumax` in base 10, while `od`
//! uses base 0 for `-j`/`-N`/`-S` (`-j 0x10` is 16, `-j 010` is 8), base 10 for `-w`
//! (so `-w0x10` is the suffix error `invalid suffix in -w argument '0x10'`), and a fixed
//! radix for the traditional offset operand (8, 10 or 16). This module is the same
//! `xstrtol` shape `du/src/numbers.rs` ports: read the digits with `strto*`, then ask the
//! core's size parser for the suffix multiplier.
//!
//! GNU's calls (od.c): `-j`/`-N` `xstrtoumax (optarg, nullptr, 0, &v, multipliers)` and
//! `-S` the same, with `multipliers = "bEGKkMmPQRTYZ0"` (od.c:1571); `-w`
//! `xstrtoimax (optarg, nullptr, 10, &v, "")`; `parse_old_offset` (od.c:1324)
//! `xstrtoumax (s, nullptr, radix, offset, "Bb")`. `xstrtol.c:76-190` is the reference
//! for the rules here.

use gvnix_applet_api::gnu::{GnuParseError, parse_gnu_size_with};

/// `od`' `multipliers` (od.c:1571): the suffix letters `-j`, `-N` and `-S` accept.
pub const MULTIPLIERS: &str = "bEGKkMmPQRTYZ0";

/// `parse_old_offset`' suffixes (od.c:1347): `B` and `b`.
pub const OFFSET_SUFFIXES: &str = "Bb";

/// What went wrong, in `xstrtol`'s three error bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumErr {
    /// `LONGINT_INVALID`: no number, or a `-` for an unsigned target (xstrtol.c:91-97).
    Invalid,
    /// `LONGINT_INVALID_SUFFIX_CHAR`, alone or with overflow: a number was read, but an
    /// unknown or disallowed suffix follows it (xstrtol.c:120-124, 185-186).
    InvalidSuffix,
    /// `LONGINT_OVERFLOW`: the value does not fit the target type (xstrtol.c:110-112 and
    /// `bkm_scale`, xstrtol.c:48-59).
    Overflow,
}

/// One parse. `value` is what `xstrtol` left in `*val`: meaningful unless `err` is
/// [`NumErr::Invalid`], which returns before setting it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parsed {
    pub value: i128,
    pub err: Option<NumErr>,
    /// The literal was empty of digits: `xstrtol` treats a bare suffix letter as one unit
    /// (xstrtol.c:104-109).
    pub bare_suffix: bool,
}

impl Parsed {
    fn invalid() -> Parsed {
        Parsed {
            value: 0,
            err: Some(NumErr::Invalid),
            bare_suffix: false,
        }
    }
}

/// The radix `strto*` is called with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadixMode {
    /// `0`: `0x`/`0X` plus a hex digit is 16, `0b`/`0B` plus binary digits is 2, a
    /// leading `0` is 8, else 10.
    Zero,
    /// `10`: decimal only.
    Ten,
    /// An explicit radix (8, 10 or 16): no prefix handling at all.
    Fixed(u32),
}

/// `isspace` in the C locale (what `strtoumax` skips).
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

fn digit_value(c: u8, radix: u32) -> Option<u32> {
    (c as char).to_digit(radix)
}

/// One `strto*` result: the sign, the span of the digits it read, and their value with
/// the overflow bit. `None` is the `-` an unsigned target refuses.
type Literal = (bool, (usize, usize), Option<(u128, bool)>);

/// `strto*(s, &end, mode, …)`: leading whitespace, one sign (when signed), then digits
/// in the mode's radix. `0x`/`0b` prefixes only under [`RadixMode::Zero`]. Returns the
/// sign, the digit span, and their value; `None` is the `-` an unsigned target refuses.
fn literal(s: &str, signed: bool, mode: RadixMode) -> Option<Literal> {
    let b = s.as_bytes();
    let mut i = 0;
    while b.get(i).is_some_and(|c| is_space(*c)) {
        i += 1;
    }
    let mut neg = false;
    if matches!(b.get(i), Some(b'+') | Some(b'-')) {
        if !signed && b[i] == b'-' {
            return None;
        }
        neg = b[i] == b'-';
        i += 1;
    }
    // glibc's `strtol` with base 0: `0x` plus a hex digit is 16, any other leading `0`
    // is 8, else 10. gnulib's `xstrtol` adds the binary prefix before that test
    // (xstrtol.c:82-90): `0b`/`0B` and at least one binary digit is base 2, and with no
    // digit it is no number at all.
    let (radix, from) = match mode {
        RadixMode::Ten => {
            if !b.get(i).is_some_and(|c| c.is_ascii_digit()) {
                return Some((neg, (i, i), None));
            }
            (10u32, i)
        }
        RadixMode::Fixed(r) => {
            // glibc's `strtoul` in base 16 accepts the optional `0x`/`0X` prefix (and
            // `parse_old_offset` relies on it: `od f +0x10` reads 16, measured).
            let hex_prefix = r == 16
                && b.get(i) == Some(&b'0')
                && matches!(b.get(i + 1), Some(b'x') | Some(b'X'))
                && b.get(i + 2).is_some_and(|c| digit_value(*c, 16).is_some());
            if hex_prefix {
                (16u32, i + 2)
            } else if b.get(i).is_some_and(|c| digit_value(*c, r).is_some()) {
                (r, i)
            } else {
                return Some((neg, (i, i), None));
            }
        }
        RadixMode::Zero => {
            let bin_prefix =
                b.get(i) == Some(&b'0') && matches!(b.get(i + 1), Some(b'b') | Some(b'B'));
            let hex_prefix = b.get(i) == Some(&b'0')
                && matches!(b.get(i + 1), Some(b'x') | Some(b'X'))
                && b.get(i + 2).is_some_and(|c| digit_value(*c, 16).is_some());
            if bin_prefix {
                if !matches!(b.get(i + 2), Some(b'0') | Some(b'1')) {
                    return Some((neg, (i, i), None));
                }
                (2u32, i + 2)
            } else if hex_prefix {
                (16u32, i + 2)
            } else if b.get(i) == Some(&b'0') {
                (8u32, i)
            } else if b.get(i).is_some_and(|c| c.is_ascii_digit()) {
                (10u32, i)
            } else {
                return Some((neg, (i, i), None));
            }
        }
    };
    let mut j = from;
    while b.get(j).is_some_and(|c| digit_value(*c, radix).is_some()) {
        j += 1;
    }
    if j == from {
        // no digits: `strtoumax` consumes nothing (`*p == s`)
        return Some((neg, (i, i), None));
    }
    let mut v: u128 = 0;
    let mut over = false;
    for &c in &b[from..j] {
        let d = u128::from(digit_value(c, radix).unwrap_or(0));
        v = match v
            .checked_mul(u128::from(radix))
            .and_then(|x| x.checked_add(d))
        {
            Some(y) => y,
            None => {
                over = true;
                u128::MAX
            }
        };
    }
    Some((neg, (i, j), Some((v, over))))
}

/// `xstrto* (s, &end, radix, &val, suffixes)`. `suffixes` is GNU's list of allowed suffix
/// letters; `""` means none. `signed` selects `xstrtoimax` (an `intmax_t` target) over
/// `xstrtoumax` (`uintmax_t`).
pub fn xstrtol(s: &str, radix: RadixMode, suffixes: &str, signed: bool) -> Parsed {
    let limit = if signed {
        i128::from(i64::MAX)
    } else {
        i128::from(u64::MAX)
    };
    let Some((neg, span, lit)) = literal(s, signed, radix) else {
        return Parsed::invalid();
    };
    let (mut v, mut over) = match lit {
        Some((v, over)) => (v, over),
        // No number: a leading valid suffix letter means one unit (xstrtol.c:104-109).
        None => {
            let first = s.as_bytes().first().copied();
            if first.is_some_and(|c| c != b'0' && suffixes.as_bytes().contains(&c)) {
                (1, false)
            } else {
                return Parsed::invalid();
            }
        }
    };
    let bare_suffix = lit.is_none();
    let rest = &s[span.1..];
    // Scale by the suffix, with the core's parser: `1` times the suffix is the multiplier.
    let scaled = if rest.is_empty() {
        Ok(1u64)
    } else if rest.as_bytes()[0].is_ascii_digit() {
        // `strto*` stopped at a digit its radix cannot read: a digit is never a suffix
        // letter, and the core's size parser would read it as a number.
        Err(GnuParseError::InvalidSuffix)
    } else {
        parse_gnu_size_with(&format!("1{rest}"), suffixes)
    };
    let mut err = match scaled {
        Ok(m) => {
            v = match v.checked_mul(u128::from(m)) {
                Some(x) => x,
                None => {
                    over = true;
                    u128::MAX
                }
            };
            if over { Some(NumErr::Overflow) } else { None }
        }
        // `xstrtol` stores the unscaled value and ORs the suffix bit in (xstrtol.c:120-124,
        // xstrtol.h:24-31): with both set the message is still the suffix one.
        Err(GnuParseError::InvalidSuffix) => Some(NumErr::InvalidSuffix),
        Err(GnuParseError::Overflow) => {
            // `bkm_scale` saturates and reports the overflow (xstrtol.c:48-59)
            v = u128::MAX;
            Some(NumErr::Overflow)
        }
        Err(_) => return Parsed::invalid(),
    };
    let lim = match (neg, signed) {
        // `xstrtoimax` accepts intmax_t, whose magnitude goes one below -i64::MAX
        (true, true) => u128::try_from(limit).unwrap_or(u128::MAX) + 1,
        _ => u128::try_from(limit).unwrap_or(u128::MAX),
    };
    if v > lim {
        // out of the target type's range: `strto*` set ERANGE (xstrtol.c:110-112)
        v = lim;
        if err.is_none() {
            err = Some(NumErr::Overflow);
        }
    }
    let value = if neg {
        // `bkm_scale` saturates a signed overflow to TYPE_MINIMUM (xstrtol.c:52-55).
        -i128::try_from(v).unwrap_or(i128::MAX)
    } else {
        i128::try_from(v).unwrap_or(i128::MAX)
    };
    Parsed {
        value,
        err,
        bare_suffix,
    }
}

/// The message `xstrtol_fatal` prints for `err` on the option written `written` (od.c
/// passes `oi`, so the long name appears when the long form was used):
/// `invalid %s argument '%s'`, `invalid suffix in %s argument '%s'` or
/// `%s argument '%s' too large`.
pub fn fatal_message(err: NumErr, option: &str, arg: &str) -> String {
    match err {
        NumErr::Invalid => format!("invalid {option} argument '{arg}'"),
        NumErr::InvalidSuffix => format!("invalid suffix in {option} argument '{arg}'"),
        NumErr::Overflow => format!("{option} argument '{arg}' too large"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `-j`/`-N`/`-S`: base 0 with od's multipliers. Values measured with GNU 9.4
    /// (`-j V` on a file, the first offset printed).
    #[test]
    fn base_zero_with_multipliers() {
        for (s, want) in [
            ("10", 10),
            ("0", 0),
            ("010", 8),
            ("0x10", 16),
            ("0X10", 16),
            ("0b1010", 10),
            ("+3", 3),
            (" 4", 4),
            ("1K", 1024),
            ("1k", 1024),
            ("1kB", 1000),
            ("1KiB", 1024),
            ("1M", 1048576),
            ("2G", 2 << 30),
            ("1T", 1u64 << 40),
            ("K", 1024),
            ("b", 512),
        ] {
            let p = xstrtol(s, RadixMode::Zero, MULTIPLIERS, false);
            assert_eq!((p.value, p.err), (i128::from(want), None), "{s:?}");
        }
    }

    /// `-w`: base 10, no suffixes. Measured: `-w0x10` is the suffix error, `-ww` and
    /// `-w abc` are invalid, `-w99999999999999999999` is too large.
    #[test]
    fn base_ten_for_width() {
        let p = xstrtol("32", RadixMode::Ten, "", true);
        assert_eq!((p.value, p.err), (32, None));
        assert_eq!(
            xstrtol("0x10", RadixMode::Ten, "", true).err,
            Some(NumErr::InvalidSuffix)
        );
        assert_eq!(
            xstrtol("w", RadixMode::Ten, "", true).err,
            Some(NumErr::Invalid)
        );
        assert_eq!(
            xstrtol("99999999999999999999", RadixMode::Ten, "", true).err,
            Some(NumErr::Overflow)
        );
        assert_eq!(xstrtol("-1", RadixMode::Ten, "", true).err, None); // the caller refuses
        assert_eq!(
            xstrtol("-1", RadixMode::Ten, "", false).err,
            Some(NumErr::Invalid)
        );
    }

    /// The traditional offset operand: radix 8, 10 or 16 with the `B`/`b` suffixes.
    /// Measured (`od f +10b`, `+0x10`, `+10.5` in traditional mode).
    #[test]
    fn old_offset_radices() {
        for (s, radix, want) in [
            ("10", RadixMode::Fixed(8), 8),
            ("0x10", RadixMode::Fixed(16), 16),
            ("+0X10", RadixMode::Fixed(16), 16),
            ("16", RadixMode::Fixed(16), 22),
            ("10b", RadixMode::Fixed(8), 4096),
            ("10B", RadixMode::Fixed(8), 8192), // measured: gnulib scales B to 1024
            ("+12", RadixMode::Fixed(8), 10),
        ] {
            let p = xstrtol(s, radix, OFFSET_SUFFIXES, false);
            assert_eq!((p.value, p.err), (i128::from(want), None), "{s:?}");
        }
    }
}
