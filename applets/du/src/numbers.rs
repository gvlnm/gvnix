//! The numbers GNU's `du` reads with gnulib `xstrtol`, which the core's
//! [`gnu::parse_gnu_size_with`] alone cannot: it is `strtoumax` in base 10 (GNU uses
//! base 0, so `du -B 010` is 8), it rejects a leading `-` (`-t -5` is negative), and
//! `xstrtol` keeps a value in `*val` even when it also reports an error — which is how
//! `human_options` turns a zero `-B` into `invalid -B argument` whatever the suffix said.
//!
//! GNU's three calls: `-d` `xstrtoimax (optarg, nullptr, 0, &tmp, "")` (du.c:810), `-t`
//! `xstrtoimax (…, "kKmMGTPEZYRQ0")` (du.c:841), and `-B` `xstrtoumax (…,
//! "eEgGkKmMpPtTyYzZ0")` through `human_options` (du.c:862, human.c:439-456).
//! `xstrtol.c:76-190` is the reference for the rules here; the *suffix multipliers* are the
//! core's (`crates/gvnix-applet-api/src/gnu/size.rs`), so this module reads the digits and
//! asks the core to scale them.

use gvnix_applet_api::gnu::{GnuParseError, parse_gnu_size_with};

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
/// [`NumErr::Invalid`], which returns before setting it (`xstrtol` is called with the
/// caller's variable, so the old value stays — see [`Parsed::unchanged`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parsed {
    pub value: i128,
    pub err: Option<NumErr>,
    /// The literal was empty of digits: `xstrtol` treats a bare suffix letter as one unit
    /// (xstrtol.c:104-109), and `humblock` reads that case again to turn on the SI
    /// suffixes (human.c:446-455).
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

/// `isspace` in the C locale (what `strtoumax` skips).
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

fn digit_value(c: u8, radix: u32) -> Option<u32> {
    let d = (c as char).to_digit(radix)?;
    Some(d)
}

/// One `strto*` result: the sign, the span of the digits it read, and their value with the
/// overflow bit. `None` is the `-` an unsigned target refuses.
type Literal = (bool, (usize, usize), Option<(u128, bool)>);

/// `strto*(s, &end, 0, …)`: leading whitespace, one sign (`signed`), then `0x…` in 16, a
/// leading `0` in 8, else 10. Returns the sign, the digit span, and their value; `None` is
/// the `-` an unsigned target refuses.
fn literal(s: &str, signed: bool) -> Option<Literal> {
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
    // glibc's `strtol` with base 0: `0x` plus a hex digit is 16, any other leading `0` is
    // 8, else 10. So `09` is the number 0 followed by `9` (measured: `du -B 09` and
    // `du -B 0x` are both rejected as a zero block size). gnulib's `xstrtol` adds the
    // binary prefix before that test (xstrtol.c:82-90): `0b`/`0B` and at least one binary
    // digit is base 2, and with no digit it is no number at all (`du -B 0b` and `du -B 0B`
    // are `invalid -B argument`, not a suffix error).
    let bin_prefix = b.get(i) == Some(&b'0') && matches!(b.get(i + 1), Some(b'b') | Some(b'B'));
    let hex_prefix = b.get(i) == Some(&b'0')
        && matches!(b.get(i + 1), Some(b'x') | Some(b'X'))
        && b.get(i + 2).is_some_and(|c| digit_value(*c, 16).is_some());
    let (radix, from) = if bin_prefix {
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

/// `xstrto* (s, &end, 0, &val, suffixes)`. `suffixes` is GNU's list of allowed suffix
/// letters; `""` means none (a `-d` value). `signed` selects `xstrtoimax` (an `intmax_t`
/// target, so `-` and `i64::MAX` bounds) over `xstrtoumax` (`uintmax_t`).
pub fn xstrtol(s: &str, suffixes: &str, signed: bool) -> Parsed {
    let limit = if signed {
        i128::from(i64::MAX)
    } else {
        i128::from(u64::MAX)
    };
    let Some((neg, span, lit)) = literal(s, signed) else {
        return Parsed::invalid();
    };
    let (mut v, mut over) = match lit {
        Some((v, over)) => (v, over),
        // No number: a leading valid suffix letter means one unit (xstrtol.c:104-109).
        // `**p` is the first byte of the whole string when nothing was consumed.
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
        // `strto*` stopped at a digit its radix cannot read (`-B 09`, `-d 09`): a digit is
        // never a suffix letter, and the core's size parser would read it as a number.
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

#[cfg(test)]
mod tests {
    use super::*;

    const DU: &str = "eEgGkKmMpPtTyYzZ0";
    const TH: &str = "kKmMGTPEZYRQ0";

    /// Values from `du -B V d` (GNU 9.4) on a 49152-byte total: `-B 010` prints 6144
    /// (8-byte units), `-B 0x10` prints 3072, `-B 07` prints 7022.
    #[test]
    fn base_zero_literals() {
        for (s, want) in [
            ("10", 10),
            ("0", 0),
            ("010", 8),
            ("0x10", 16),
            ("0X10", 16),
            ("07", 7),
            ("0b1", 1),
            ("0b10100", 20),
            ("0B1000000000", 512),
            ("0b10K", 2048),
            (" 1", 1),
            ("+1", 1),
            ("1K", 1024),
            ("1k", 1024),
            ("1kB", 1000),
            ("1KiB", 1024),
            ("010K", 8192),
            ("K", 1024),
            ("M", 1048576),
            ("KB", 1000),
        ] {
            let p = xstrtol(s, DU, false);
            assert_eq!((p.value, p.err), (i128::from(want), None), "{s:?}");
        }
        // a bare suffix letter is the case `humblock` reads as "print with a suffix"
        assert!(xstrtol("K", DU, false).bare_suffix);
        assert!(!xstrtol("1K", DU, false).bare_suffix);
    }

    /// The three error bits, each checked against the wording GNU produces for it.
    #[test]
    fn error_bits_match_gnu() {
        let e = |s: &str, suf: &str, signed: bool| xstrtol(s, suf, signed).err;
        assert_eq!(e("x", DU, false), Some(NumErr::Invalid)); // invalid -B argument 'x'
        assert_eq!(e("", DU, false), Some(NumErr::Invalid)); // invalid -B argument ''
        assert_eq!(e(" ", DU, false), Some(NumErr::Invalid)); // invalid -B argument ' '
        assert_eq!(e(" K", DU, false), Some(NumErr::Invalid)); // invalid -B argument ' K'
        assert_eq!(e("-1", DU, false), Some(NumErr::Invalid)); // invalid -B argument '-1'
        assert_eq!(e("0x", DU, false), Some(NumErr::InvalidSuffix)); // value 0 → invalid
        assert_eq!(e("09", DU, false), Some(NumErr::InvalidSuffix)); // value 0 → invalid
        // a binary prefix with no digit is no number (`du -B 0b`, measured)
        assert_eq!(e("0b", DU, false), Some(NumErr::Invalid));
        assert_eq!(e("0B", DU, false), Some(NumErr::Invalid));
        // `0b1` is read, then `23` is a suffix (`du -B 0b123` measured)
        assert_eq!(e("0b123", DU, false), Some(NumErr::InvalidSuffix));
        assert_eq!(e("1e", DU, false), Some(NumErr::InvalidSuffix));
        assert_eq!(e("Ki", DU, false), Some(NumErr::InvalidSuffix)); // only KiB is a unit
        assert_eq!(e("10KK", DU, false), Some(NumErr::InvalidSuffix));
        assert_eq!(e("1b", DU, false), Some(NumErr::InvalidSuffix));
        assert_eq!(e("1c", DU, false), Some(NumErr::InvalidSuffix));
        assert_eq!(e("1y", DU, false), Some(NumErr::InvalidSuffix));
        assert_eq!(e("1R", DU, false), Some(NumErr::InvalidSuffix));
        assert_eq!(
            e("99999999999999999999999", DU, false),
            Some(NumErr::Overflow)
        );
        assert_eq!(e("1Y", DU, false), Some(NumErr::Overflow));
        // `-t`'s own list: no lowercase `g`/`e`, no `Ki`, but `KD` (obsolescent) is read.
        assert_eq!(e("-5", TH, true), None);
        assert_eq!(e("+5", TH, true), None);
        assert_eq!(e("-+5", TH, true), Some(NumErr::Invalid));
        assert_eq!(e("-", TH, true), Some(NumErr::Invalid));
        assert_eq!(e("1g", TH, true), Some(NumErr::InvalidSuffix));
        assert_eq!(e("1e", TH, true), Some(NumErr::InvalidSuffix));
        assert_eq!(e("1Ki", TH, true), Some(NumErr::InvalidSuffix));
        assert_eq!(e("1KD", TH, true), None);
        assert_eq!(e("10KK", TH, true), Some(NumErr::InvalidSuffix));
        // `-d`: no suffixes at all, but base 0 and a sign.
        assert_eq!(e("1K", "", true), Some(NumErr::InvalidSuffix));
        assert_eq!(e("1.0", "", true), Some(NumErr::InvalidSuffix));
        assert_eq!(e("011", "", true), None);
        assert_eq!(e("-0", "", true), None);
        assert_eq!(e("09", "", true), Some(NumErr::InvalidSuffix));
    }

    #[test]
    fn signs_and_ranges() {
        let p = xstrtol("-010", TH, true);
        assert_eq!((p.value, p.err), (-8, None));
        let p = xstrtol("-99999999999999999999999", TH, true);
        assert_eq!(p.err, Some(NumErr::Overflow));
        let p = xstrtol("9223372036854775807", "", true);
        assert_eq!((p.value, p.err), (i128::from(i64::MAX), None));
        let p = xstrtol("9223372036854775808", "", true);
        assert_eq!(
            (p.value, p.err),
            (i128::from(i64::MAX), Some(NumErr::Overflow))
        );
        let p = xstrtol("18446744073709551616", DU, false);
        assert_eq!(p.err, Some(NumErr::Overflow));
        // an out-of-range number with an unknown suffix keeps the suffix bit, as
        // `err | LONGINT_INVALID_SUFFIX_CHAR` = 3 does
        let p = xstrtol("99999999999999999999999e", DU, false);
        assert_eq!(p.err, Some(NumErr::InvalidSuffix));
    }

    /// Memory does not scale with the number (08 §2): a million-digit literal is read in
    /// bounded space and answered `Overflow`.
    #[test]
    fn a_huge_literal_does_not_grow_the_run() {
        let s = "9".repeat(200_000);
        let p = xstrtol(&s, DU, false);
        assert_eq!(p.err, Some(NumErr::Overflow));
    }
}
