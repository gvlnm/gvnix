//! Sizes and counts with GNU suffixes (gnulib `xstrtoumax`), as used by `head -c/-n`,
//! `tail -c/-n`, `split -b/-l`, `du -B`, `sort -S`.

use super::GnuParseError;

/// Valid suffixes for `head`, `tail` and `split` (`"bkKmMGTPEZYRQ0"` in GNU's sources).
///
/// `b` = 512, `k`/`K` = 1024, `m`/`M`, `G`, `T`, `P`, `E`, `Z`, `Y`, `R`, `Q` = powers of 1024;
/// the trailing `0` enables the second suffix: `KiB` = 1024, `KB`/`kB` (and the obsolescent
/// `KD`) = 1000. Lowercase `g`, `t`, … are rejected (`head -c 1g` → `invalid number of bytes`).
pub const SIZE_SUFFIXES_HEAD: &str = "bkKmMGTPEZYRQ0";

/// Valid suffixes for `du -B`/`ls --block-size`/`df -B` (`"eEgGkKmMpPtTyYzZ0"`).
///
/// gnulib only recognises lowercase `k`, `m`, `g`, `t`, so of the lowercase letters only those
/// work (`du -B 1g` is accepted, `du -B 1e` is `invalid suffix`). `b` is not allowed here.
pub const SIZE_SUFFIXES_DU: &str = "eEgGkKmMpPtTyYzZ0";

/// Valid suffixes for `sort -S` (`"kKmMgGtTpPeEzZyYrRqQb"`): no `KiB`/`kB` second suffix.
/// `sort` handles `%` and the "bare number means KiB" rule itself.
pub const SIZE_SUFFIXES_SORT: &str = "kKmMgGtTpPeEzZyYrRqQb";

/// Parses a byte size with the suffix rules of GNU `head -c`, `tail -c` and `split -b`
/// (see [`SIZE_SUFFIXES_HEAD`]).
///
/// Leading whitespace and a single `+` are accepted (`strtoumax`); a `-`, trailing junk, an
/// empty string, or a value above `u64::MAX` are errors. A suffix without digits means one unit
/// (`K` = 1024), as in GNU.
pub fn parse_gnu_size(s: &str) -> Result<u64, GnuParseError> {
    parse_gnu_size_with(s, SIZE_SUFFIXES_HEAD)
}

/// Parses a size like gnulib `xstrtoumax(s, …, 10, &v, valid_suffixes)`.
///
/// `valid_suffixes` is GNU's string of permitted suffix letters; a `0` in it enables the
/// optional second suffix (`iB` → powers of 1024, `B`/`D` → powers of 1000). Use one of the
/// `SIZE_SUFFIXES_*` constants to match a particular GNU tool.
pub fn parse_gnu_size_with(s: &str, valid_suffixes: &str) -> Result<u64, GnuParseError> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && is_c_space(b[i]) {
        i += 1;
    }
    if b.get(i) == Some(&b'-') {
        return Err(GnuParseError::Invalid);
    }
    // strtoumax: optional '+', then decimal digits.
    let mut j = i;
    if b.get(j) == Some(&b'+') {
        j += 1;
    }
    let digits_start = j;
    let mut value: u64 = 0;
    let mut overflow = false;
    while j < b.len() && b[j].is_ascii_digit() {
        let d = u64::from(b[j] - b'0');
        match value.checked_mul(10).and_then(|v| v.checked_add(d)) {
            Some(v) => value = v,
            None => overflow = true,
        }
        j += 1;
    }
    let rest = if j == digits_start {
        // No number: strtoumax's endptr is the start of the string. A lone valid suffix
        // letter at the very start means 1 unit.
        match b.first() {
            Some(&c) if c != b'0' && valid_suffixes.as_bytes().contains(&c) => {
                value = 1;
                &b[0..]
            }
            _ => return Err(GnuParseError::Invalid),
        }
    } else {
        &b[j..]
    };
    if overflow {
        return Err(GnuParseError::Overflow);
    }
    if rest.is_empty() {
        return Ok(value);
    }
    let c = rest[0];
    if c == b'0' || !valid_suffixes.as_bytes().contains(&c) {
        return Err(GnuParseError::InvalidSuffix);
    }
    let second_allowed = valid_suffixes.contains('0');
    let mut base: u64 = 1024;
    let mut consumed = 1;
    let (mult, power): (u64, u32) = match c {
        b'b' => (512, 0),
        b'B' => (1024, 0),
        b'c' => (1, 0),
        b'w' => (2, 0),
        b'k' | b'K' | b'm' | b'M' | b'g' | b'G' | b't' | b'T' | b'P' | b'E' | b'Z' | b'Y'
        | b'R' | b'Q' => {
            if second_allowed {
                match rest.get(1) {
                    Some(b'i') if rest.get(2) == Some(&b'B') => consumed = 3,
                    Some(b'B') | Some(b'D') => {
                        base = 1000;
                        consumed = 2;
                    }
                    _ => {}
                }
            }
            let p = match c {
                b'k' | b'K' => 1,
                b'm' | b'M' => 2,
                b'g' | b'G' => 3,
                b't' | b'T' => 4,
                b'P' => 5,
                b'E' => 6,
                b'Z' => 7,
                b'Y' => 8,
                b'R' => 9,
                _ => 10, // Q
            };
            (1, p)
        }
        _ => return Err(GnuParseError::InvalidSuffix),
    };
    if rest.len() != consumed {
        return Err(GnuParseError::InvalidSuffix);
    }
    let mut v = value.checked_mul(mult).ok_or(GnuParseError::Overflow)?;
    for _ in 0..power {
        v = v.checked_mul(base).ok_or(GnuParseError::Overflow)?;
    }
    Ok(v)
}

/// The sign written in front of a count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    /// No sign (`-n 5`).
    None,
    /// Leading `+` (`tail -n +3`: start at line 3).
    Plus,
    /// Leading `-` (`head -n -5`: all but the last 5).
    Minus,
}

/// A count with its explicit sign, from [`parse_gnu_count`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GnuCount {
    /// Which sign was written.
    pub sign: Sign,
    /// The magnitude, with any size suffix applied.
    pub value: u64,
}

/// Parses a signed count like GNU `head -n`/`-c` and `tail -n`/`-c`.
///
/// A leading `-` is stripped and the rest is parsed as a size (so `-+5` is `Minus 5`, `--5` and
/// `- -5` are invalid, `- 5` is `Minus 5`). A leading `+` gives [`Sign::Plus`] and the `+` is kept
/// for the size parser, as `tail` does (so `+ 5` and `+-5` are invalid). Size suffixes are
/// accepted (`-n 1K` is 1024 lines). Leading whitespace before a sign is not a sign: ` -5` is
/// invalid and ` +5` is an unsigned 5, matching GNU.
pub fn parse_gnu_count(s: &str) -> Result<GnuCount, GnuParseError> {
    if let Some(rest) = s.strip_prefix('-') {
        let value = parse_gnu_size(rest)?;
        Ok(GnuCount {
            sign: Sign::Minus,
            value,
        })
    } else if s.starts_with('+') {
        // tail passes the string *with* its '+' to xstrtoumax, which forbids whitespace, a
        // second sign, or a bare suffix after it.
        let value = parse_gnu_size(s)?;
        Ok(GnuCount {
            sign: Sign::Plus,
            value,
        })
    } else {
        Ok(GnuCount {
            sign: Sign::None,
            value: parse_gnu_size(s)?,
        })
    }
}

/// `isspace` in the C locale.
pub(crate) fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

#[cfg(test)]
mod tests {
    use super::*;
    use GnuParseError::*;

    // Values from `head -c SPEC file | wc -c` (GNU 9.4).
    #[test]
    fn head_suffixes() {
        let ok = [
            ("1", 1),
            ("0", 0),
            ("00005", 5),
            ("010", 10), // decimal, not octal
            ("1b", 512),
            ("1k", 1024),
            ("1K", 1024),
            ("1KiB", 1024),
            ("1kiB", 1024),
            ("1kB", 1000),
            ("1KB", 1000),
            ("1KD", 1000),
            ("1kD", 1000),
            ("1m", 1 << 20),
            ("1M", 1 << 20),
            ("1MiB", 1 << 20),
            ("1MB", 1_000_000),
            ("2MD", 2_000_000),
            ("1G", 1 << 30),
            ("1GB", 1_000_000_000),
            ("1T", 1 << 40),
            ("1P", 1 << 50),
            ("1E", 1 << 60),
            ("15E", 15 << 60),
            ("16383P", 16383 << 50),
            ("K", 1024),   // suffix alone = 1 unit
            ("KiB", 1024), // `head -c KiB` → 1024
            ("0b", 0),
            (" 1", 1), // leading whitespace is skipped
            ("\t3", 3),
            ("+5", 5),
            (" +5", 5),
            ("18446744073709551615", u64::MAX),
        ];
        for (s, v) in ok {
            assert_eq!(parse_gnu_size(s), Ok(v), "{s:?}");
        }
    }

    #[test]
    fn head_errors() {
        let bad = [
            ("", Invalid),
            (" ", Invalid),
            ("+", Invalid),
            ("-1", Invalid),
            (" -1", Invalid),
            ("B", Invalid),
            ("iB", Invalid),
            (" K", Invalid),
            ("0x10", InvalidSuffix),
            ("1.5K", InvalidSuffix),
            ("1 ", InvalidSuffix),
            ("1g", InvalidSuffix),
            ("1kb", InvalidSuffix),
            ("1Kib", InvalidSuffix),
            ("1Ki", InvalidSuffix),
            ("1iB", InvalidSuffix),
            ("1B", InvalidSuffix),
            ("1e", InvalidSuffix),
            ("1x", InvalidSuffix),
            ("1w", InvalidSuffix),
            ("1bB", InvalidSuffix), // `head -c 1bB` is invalid
            ("1bD", InvalidSuffix),
            ("1KB2", InvalidSuffix),
            ("1kK", InvalidSuffix),
            ("16E", Overflow), // Value too large for defined data type
            ("17E", Overflow),
            ("1Z", Overflow),
            ("1Y", Overflow),
            ("1R", Overflow),
            ("1Q", Overflow),
            ("18446744073709551616", Overflow),
            ("99999999999999999999", Overflow),
        ];
        for (s, e) in bad {
            assert_eq!(parse_gnu_size(s), Err(e), "{s:?}");
        }
    }

    // `du -B SPEC f` and `sort -S SPEC` (GNU 9.4).
    #[test]
    fn du_and_sort_suffix_sets() {
        assert_eq!(parse_gnu_size_with("1g", SIZE_SUFFIXES_DU), Ok(1 << 30));
        assert_eq!(parse_gnu_size_with("1t", SIZE_SUFFIXES_DU), Ok(1 << 40));
        assert_eq!(parse_gnu_size_with("1kB", SIZE_SUFFIXES_DU), Ok(1000));
        assert_eq!(parse_gnu_size_with("1KiB", SIZE_SUFFIXES_DU), Ok(1024));
        assert_eq!(
            parse_gnu_size_with("1b", SIZE_SUFFIXES_DU),
            Err(InvalidSuffix)
        );
        assert_eq!(
            parse_gnu_size_with("1e", SIZE_SUFFIXES_DU),
            Err(InvalidSuffix)
        );
        assert_eq!(
            parse_gnu_size_with("1y", SIZE_SUFFIXES_DU),
            Err(InvalidSuffix)
        );
        assert_eq!(
            parse_gnu_size_with("1R", SIZE_SUFFIXES_DU),
            Err(InvalidSuffix)
        );
        assert_eq!(
            parse_gnu_size_with("1c", SIZE_SUFFIXES_DU),
            Err(InvalidSuffix)
        );
        assert_eq!(parse_gnu_size_with("1Y", SIZE_SUFFIXES_DU), Err(Overflow));

        assert_eq!(parse_gnu_size_with("1b", SIZE_SUFFIXES_SORT), Ok(512));
        assert_eq!(parse_gnu_size_with("1g", SIZE_SUFFIXES_SORT), Ok(1 << 30));
        assert_eq!(
            parse_gnu_size_with("1kB", SIZE_SUFFIXES_SORT),
            Err(InvalidSuffix)
        );
        assert_eq!(
            parse_gnu_size_with("1KiB", SIZE_SUFFIXES_SORT),
            Err(InvalidSuffix)
        );
        assert_eq!(
            parse_gnu_size_with("1r", SIZE_SUFFIXES_SORT),
            Err(InvalidSuffix)
        );
        assert_eq!(parse_gnu_size_with("1R", SIZE_SUFFIXES_SORT), Err(Overflow));
        assert_eq!(
            parse_gnu_size_with("1e", SIZE_SUFFIXES_SORT),
            Err(InvalidSuffix)
        );
    }

    #[test]
    fn generic_first_suffixes() {
        assert_eq!(parse_gnu_size_with("3c", "cwB"), Ok(3));
        assert_eq!(parse_gnu_size_with("3w", "cwB"), Ok(6));
        assert_eq!(parse_gnu_size_with("3B", "cwB"), Ok(3072));
        assert_eq!(parse_gnu_size_with("3", ""), Ok(3));
        assert_eq!(parse_gnu_size_with("3k", ""), Err(InvalidSuffix));
        assert_eq!(parse_gnu_size_with("k", ""), Err(Invalid));
    }

    // `head -n SPEC` / `tail -n SPEC` on `seq 3000` (GNU 9.4).
    #[test]
    fn counts() {
        let c = |sign, value| Ok(GnuCount { sign, value });
        assert_eq!(parse_gnu_count("5"), c(Sign::None, 5));
        assert_eq!(parse_gnu_count("-5"), c(Sign::Minus, 5));
        assert_eq!(parse_gnu_count("+5"), c(Sign::Plus, 5));
        assert_eq!(parse_gnu_count(" +5"), c(Sign::None, 5)); // tail -n ' +5' prints 5 lines
        assert_eq!(parse_gnu_count("-+5"), c(Sign::Minus, 5));
        assert_eq!(parse_gnu_count("- 5"), c(Sign::Minus, 5));
        assert_eq!(parse_gnu_count("-0"), c(Sign::Minus, 0));
        assert_eq!(parse_gnu_count("1K"), c(Sign::None, 1024));
        assert_eq!(parse_gnu_count("-1K"), c(Sign::Minus, 1024));
        assert_eq!(parse_gnu_count("+1k"), c(Sign::Plus, 1024));
        assert_eq!(parse_gnu_count("-1b"), c(Sign::Minus, 512));
        assert_eq!(parse_gnu_count("-K"), c(Sign::Minus, 1024));
        for bad in [
            " -5", "+-5", "--5", "-", "+", "+ 5", "", "-x", "5x", "- -5", "+K",
        ] {
            assert!(parse_gnu_count(bad).is_err(), "{bad:?}");
        }
        assert_eq!(parse_gnu_count("-1Z"), Err(Overflow));
        assert_eq!(parse_gnu_count("+1Z"), Err(Overflow));
    }
}
