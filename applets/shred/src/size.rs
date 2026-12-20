// Fresh code (playbook §1.1 approach 4). Upstream uutils parses `-s` with
// `uucore::parser::parse_size::parse_size_u64` and `-n` with a plain `usize` parse; both
// differ from GNU, which uses gnulib's `xnumtoumax`/`xdectoumax` over glibc's C23
// `__isoc23_strtoumax` (measured with `cargo xtask gnu-run`, tables in NOTES.md and
// UPSTREAM.md). GNU wins (card §1.1), so the parsers follow GNU's call sites verbatim:
//
// * `-s SIZE` — `xnumtoumax (optarg, 0, 0, OFF_T_MAX, "cbBkKMGTPEZYRQ0", ...)`
//   (coreutils-9.4 src/shred.c:1214): radix 0, so `0x`/`0X` hex, `0b`/`0B` binary when
//   followed by a binary digit, and a leading `0` starts an octal number; then GNU's
//   suffix logic (`b`=512, `B`=1024, `c`=1, the power letters ×1024^k, with the `0` in the
//   set enabling a second suffix: `iB` = ×1024, `B`/`D` = ×1000). A lone suffix letter
//   with no digits means one unit (`k` = 1024).
// * `-n N` — `xdectoumax (optarg, 0, MIN (ULONG_MAX, SIZE_MAX / sizeof (int)), "", ...)`
//   (src/shred.c:1193): decimal only, no suffixes, bound `SIZE_MAX / 4`.
//
// The shape mirrors the core's gnulib port `crates/gvnix-applet-api/src/gnu/size.rs`
// (which hardcodes radix 10 and so cannot serve shred), with two GNU-faithful changes:
// the radix-0 prefix recognition, and the overflow-vs-invalid precedence — gnulib keeps
// parsing the suffix after a converter `ERANGE` and only reports `EOVERFLOW` (the
// "Value too large for defined data type" text) when no invalid suffix char is present;
// a bad suffix always wins and prints the plain one-line message (measured:
// `-s 99999999999999999999x` prints the plain message, `-s 99999999999999999999` does
// not).

// `// gvnix:` none: the suffix table and the ERANGE/junk precedence follow gnulib's
// `__xstrtol` (coreutils-9.4 lib/xstrtol.c:130-243) and `xnumtoumax` over glibc's C23
// `__isoc23_strtoumax`.

/// The suffix letters `shred -s` accepts — GNU's `"cbBkKMGTPEZYRQ0"` (src/shred.c:1214).
/// The literal `0` is not a suffix itself; it enables the optional second suffix (`iB`
/// and `B`/`D`), as in the core's `SIZE_SUFFIXES_*` strings.
pub const SIZE_SUFFIXES: &str = "cbBkKMGTPEZYRQ0";

/// GNU's `OFF_T_MAX`: the bound `xnumtoumax` passes for `-s SIZE`.
pub const SIZE_MAX_BYTES: u64 = i64::MAX as u64;

/// GNU's `MIN (ULONG_MAX, SIZE_MAX / sizeof (int))` = `SIZE_MAX / 4`: the bound
/// `xdectoumax` passes for `-n N`.
pub const COUNT_MAX: u64 = u64::MAX / 4;

/// Why a `-s`/`-n` value was refused. GNU prints the value as typed, in the locale's
/// quotes, after `invalid file size: ` / `invalid number of passes: `, and appends
/// `: Value too large for defined data type` (the `EOVERFLOW` `strerror`) only for
/// [`NumError::Overflow`]. Neither error carries the `Try ...` hint line (measured).
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum NumError {
    /// Not a number with an optional GNU suffix.
    Invalid,
    /// A number, but past the applet's bound (`ERANGE`, a suffix scale that overflows
    /// `uintmax_t`, or the `OFF_T_MAX`/`SIZE_MAX / 4` bound).
    Overflow,
}

/// `shred -s SIZE`: gnulib `xnumtoumax (s, 0, 0, OFF_T_MAX, "cbBkKMGTPEZYRQ0", ...)`.
pub fn parse_size(s: &[u8]) -> Result<u64, NumError> {
    parse_num(s, true, SIZE_SUFFIXES, SIZE_MAX_BYTES)
}

/// `shred -n N`: gnulib `xdectoumax (s, 0, SIZE_MAX / 4, "", ...)`.
pub fn parse_count(s: &[u8]) -> Result<u64, NumError> {
    parse_num(s, false, "", COUNT_MAX)
}

/// The shared body of the two parsers: `__xstrtol` over `__isoc23_strtoumax`.
fn parse_num(s: &[u8], radix0: bool, suffixes: &str, max: u64) -> Result<u64, NumError> {
    // glibc skips leading whitespace, then an optional '+'. (gnulib refuses '-' before
    // calling the converter, so neither do we: `-s -5` is refused as invalid.)
    let mut i = 0;
    while i < s.len() && is_c_space(s[i]) {
        i += 1;
    }
    if s.get(i) == Some(&b'+') {
        i += 1;
    }

    // __isoc23_strtoumax with radix 0: "0x"+hex digit -> 16, "0b"/"0B"+binary digit -> 2,
    // otherwise a leading "0" starts an octal number (the "0" itself is the first digit).
    // Radix 10 (`-n`) takes no prefixes at all.
    let (radix, mut j) = if radix0 && s.get(i) == Some(&b'0') {
        let next = s.get(i + 1).copied().unwrap_or(b'\0').to_ascii_lowercase();
        if next == b'x'
            && s.get(i + 2)
                .copied()
                .is_some_and(|c| digit_val(c, 16).is_some())
        {
            (16, i + 2)
        } else if next == b'b'
            && s.get(i + 2)
                .copied()
                .is_some_and(|c| digit_val(c, 2).is_some())
        {
            (2, i + 2)
        } else {
            // Octal: the leading "0" is the first digit (so "0" alone is 0, and "0b"
            // without a binary digit is "0" octal then the junk suffix "b" -> x512).
            (8, i)
        }
    } else {
        (10, i)
    };

    let mut value: u64 = 0;
    let mut erange = false;
    let mut ndigits = 0;
    while j < s.len() {
        match digit_val(s[j], radix) {
            Some(d) => {
                ndigits += 1;
                match value
                    .checked_mul(radix as u64)
                    .and_then(|v| v.checked_add(u64::from(d)))
                {
                    Some(v) => value = v,
                    // glibc saturates at UINTMAX_MAX and sets ERANGE.
                    None => erange = true,
                }
                j += 1;
            }
            None => break,
        }
    }

    // gnulib: no digits converted -> glibc's endptr is the start of the string; a lone
    // valid suffix letter there means one unit ("k" = 1024), anything else is invalid.
    // (A leading '0' is a digit in every radix, so it never reaches this branch.)
    let mut rest = &s[j.min(s.len())..];
    if ndigits == 0 {
        match s.first() {
            Some(&c) if suffixes.contains(c as char) => {
                value = 1;
                rest = s;
            }
            _ => return Err(NumError::Invalid),
        }
    }

    // The suffix logic runs even after a converter ERANGE (gnulib keeps going and only
    // reports EOVERFLOW when no invalid suffix char turns up).
    let mut scale_overflow = false;
    if !rest.is_empty() {
        let c = rest[0];
        if c == b'0' || !suffixes.contains(c as char) {
            return Err(NumError::Invalid);
        }
        // The second suffix: only for the power-of-1024 letters, and only when the set
        // contains '0' (`iB` = ×1024, `B`/`D` = ×1000).
        let second_allowed = suffixes.contains('0');
        let mut base: u64 = 1024;
        let mut consumed = 1;
        if matches!(
            c,
            b'k' | b'K' | b'M' | b'G' | b'T' | b'P' | b'E' | b'Z' | b'Y' | b'R' | b'Q'
        ) && second_allowed
        {
            match rest.get(1) {
                Some(b'i') if rest.get(2) == Some(&b'B') => consumed = 3,
                Some(b'B') | Some(b'D') => {
                    base = 1000;
                    consumed = 2;
                }
                _ => {}
            }
        }
        let (mult, power): (u64, u32) = match c {
            b'b' => (512, 0),
            b'B' => (1024, 0),
            b'c' => (1, 0),
            _ => (1, power_of(c)),
        };
        if rest.len() != consumed {
            return Err(NumError::Invalid);
        }
        let mut v = value.checked_mul(mult);
        for _ in 0..power {
            v = v.and_then(|x| x.checked_mul(base));
        }
        match v {
            Some(x) => value = x,
            None => scale_overflow = true,
        }
        // gnulib consumes the suffix even when the scaling overflowed (xstrtol.c:
        // `*p += suffixes` runs outside the match), so the trailing-junk check below
        // does not fire for `1Z` or `1Q`.
        rest = &rest[consumed..];
    }
    // gnulib: any invalid suffix char (or junk after the suffix) clears errno again —
    // the plain one-line message — while a pure overflow reports EOVERFLOW.
    if !rest.is_empty() {
        return Err(NumError::Invalid);
    }
    if erange || scale_overflow || value > max {
        return Err(NumError::Overflow);
    }
    Ok(value)
}

/// The power of the suffix power-letter, as in the core's gnulib port.
fn power_of(c: u8) -> u32 {
    match c {
        b'k' | b'K' => 1,
        b'M' => 2,
        b'G' => 3,
        b'T' => 4,
        b'P' => 5,
        b'E' => 6,
        b'Z' => 7,
        b'Y' => 8,
        b'R' => 9,
        _ => 10, // Q
    }
}

/// The C locale's `isspace` set.
fn is_c_space(c: u8) -> bool {
    c == b' ' || (0x09..=0x0d).contains(&c)
}

/// The value of `c` as a digit in `radix`, or `None` when it is not one.
fn digit_val(c: u8, radix: u32) -> Option<u8> {
    let d = match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => return None,
    };
    (d < radix as u8).then_some(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `-s SIZE`, measured against GNU coreutils 9.4 (`cargo xtask gnu-run`, NOTES.md).
    #[test]
    fn size_accepted_values() {
        // Radix 0: decimal, octal, hex, binary (this glibc's C23 strtoumax).
        assert_eq!(parse_size(b"5"), Ok(5));
        assert_eq!(parse_size(b"010"), Ok(8));
        assert_eq!(parse_size(b"0x10"), Ok(16));
        assert_eq!(parse_size(b"0X10"), Ok(16));
        assert_eq!(parse_size(b"0b11"), Ok(3));
        assert_eq!(parse_size(b"0B11"), Ok(3));
        assert_eq!(parse_size(b"0b0"), Ok(0));
        assert_eq!(parse_size(b"0"), Ok(0));
        assert_eq!(parse_size(b"00b"), Ok(0));
        assert_eq!(parse_size(b"000b"), Ok(0));
        assert_eq!(parse_size(b"+5"), Ok(5));
        assert_eq!(parse_size(b"+0"), Ok(0));
        assert_eq!(parse_size(b" 5"), Ok(5));
        // Suffixes: one unit for a lone suffix letter.
        assert_eq!(parse_size(b"b"), Ok(512));
        assert_eq!(parse_size(b"c"), Ok(1));
        assert_eq!(parse_size(b"k"), Ok(1024));
        assert_eq!(parse_size(b"K"), Ok(1024));
        assert_eq!(parse_size(b"B"), Ok(1024));
        assert_eq!(parse_size(b"M"), Ok(1_048_576));
        assert_eq!(parse_size(b"1b"), Ok(512));
        assert_eq!(parse_size(b"0b1"), Ok(1)); // C23 binary: 0b1 = 1
        assert_eq!(parse_size(b"0b011"), Ok(3)); // 0b011 = 3
        assert_eq!(parse_size(b"100b"), Ok(51_200));
        assert_eq!(parse_size(b"5k"), Ok(5120));
        // Second suffixes: iB (×1024) and B/D (×1000).
        assert_eq!(parse_size(b"1kB"), Ok(1000));
        assert_eq!(parse_size(b"1kD"), Ok(1000));
        assert_eq!(parse_size(b"1KiB"), Ok(1024));
        assert_eq!(parse_size(b"1MiB"), Ok(1_048_576));
        assert_eq!(parse_size(b"1E"), Ok(1u64 << 60)); // 1024^6, still in u64
        // The bound itself.
        assert_eq!(parse_size(&b"9223372036854775807"[..]), Ok(SIZE_MAX_BYTES));
    }

    /// Refusals: the plain `invalid file size: 'X'` (no errno text).
    #[test]
    fn size_invalid() {
        for bad in [
            &b"abc"[..],
            &b"-5"[..],
            &b"-1"[..],
            &b"1m"[..], // lowercase m/g/t/p/e are not in GNU's set
            &b"1g"[..],
            &b"1w"[..],
            &b"08"[..],
            &b"09"[..],
            &b"0o10"[..],
            &b"0O10"[..],
            &b"0x"[..],  // no hex digit after 0x: "0" octal then junk "x"
            &b"5 "[..],  // trailing space
            &b"+ 5"[..], // space after the sign
            &b"5 5"[..],
            &b"1 k"[..],
            &b"00b11"[..], // "00" octal, then junk "b11"
            &b"0b11x"[..],
            &b"1cB"[..],
            &b"1cb"[..],
            &b"1cc"[..],
            &b"99999999999999999999 "[..], // ERANGE plus junk: the junk wins, plain message
            &b"99999999999999999999x"[..],
            &b"1Q "[..],
            &b"1Qx"[..],
            &b"18446744073709551615x"[..],
            &b"0x8000000000000000x"[..],
            &b""[..],
            &b" "[..],
        ] {
            assert_eq!(parse_size(bad), Err(NumError::Invalid), "{bad:?}");
        }
    }

    /// Refusals that carry GNU's `: Value too large for defined data type` text.
    #[test]
    fn size_overflow() {
        for big in [
            &b"1Z"[..], // 1024^7 overflows u64
            &b"1Y"[..],
            &b"1R"[..],
            &b"1Q"[..],
            &b"99999999999999999999"[..], // past UINTMAX_MAX: ERANGE
            &b"0x8000000000000000"[..],   // past OFF_T_MAX
            &b"18446744073709551615"[..],
            &b"9223372036854775808"[..],
        ] {
            assert_eq!(parse_size(big), Err(NumError::Overflow), "{big:?}");
        }
    }

    /// `-n N`: decimal only, bound `SIZE_MAX / 4`.
    #[test]
    fn count_decimals_only() {
        assert_eq!(parse_count(b"0"), Ok(0));
        assert_eq!(parse_count(b"007"), Ok(7));
        assert_eq!(parse_count(b"5"), Ok(5));
        assert_eq!(parse_count(b" 5"), Ok(5));
        assert_eq!(parse_count(b"+5"), Ok(5));
        assert_eq!(parse_count(b"08"), Ok(8)); // decimal: a leading zero is fine
        assert_eq!(parse_count(&b"4611686018427387903"[..]), Ok(COUNT_MAX));
        for bad in [
            &b"abc"[..],
            &b"-1"[..],
            &b"0x2"[..], // no radix-0 prefixes for -n
            &b"4k"[..],  // no suffixes
            &b""[..],
            &b"  "[..],
            &b"+ 5"[..],
            &b"5 "[..],
            &b"5 5"[..],
            "４".as_bytes(),            // a non-ASCII digit
            &b"0xFFFFFFFFFFFFFFFF"[..], // radix 10: "0" then junk "x...": plain invalid
        ] {
            assert_eq!(parse_count(bad), Err(NumError::Invalid), "{bad:?}");
        }
        for big in [
            &b"4611686018427387904"[..], // COUNT_MAX + 1
            &b"18446744073709551616"[..],
            &b"99999999999999999999"[..],
        ] {
            assert_eq!(parse_count(big), Err(NumError::Overflow), "{big:?}");
        }
        // ERANGE plus junk: the junk wins, plain message (as for -s).
        assert_eq!(
            parse_count(b"99999999999999999999x"),
            Err(NumError::Invalid)
        );
    }
}
