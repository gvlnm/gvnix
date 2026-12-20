// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// upstream: src/uu/truncate/src/truncate.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 — the
// size half:
// the mode of a `-s SIZE` argument, the arithmetic that turns it into a length, and the
// reading of the argument itself. uutils' `parse_size` (from `uucore`) is *not* copied: the
// core already carries gnulib's `xstrtoumax` as `gnu::parse_gnu_size_with`, and uutils' own
// parser accepts a dozen spellings the reference refuses (`0x10`, `0b1010`, a leading `=`,
// `b` = 512, lowercase `p`/`q`/`r`/`y`/`z`, a byte after the unit). Each difference below is
// marked `// gvnix:` and measured with `cargo xtask gnu-run truncate -- -s ARG f`; see
// `applets/truncate/UPSTREAM.md` and `NOTES.md`.

use gvnix_applet_api::prelude::*;

/// The mode a `-s SIZE` argument asks for: how its magnitude combines with the size the
/// file (or `--reference`) has.
///
/// upstream: `TruncateMode`. There the magnitude is stored in each variant; here the mode is
/// a plain seven-case enum and the magnitude travels beside it, because `-o` multiplies the
/// magnitude by the file's block size *before* the mode is applied (which upstream does with
/// `TruncateMode::scaled_by`; here it is one integer multiply).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `SIZE`: that length.
    Absolute,
    /// `+SIZE`: grow by SIZE.
    Plus,
    /// `-SIZE`: shrink by SIZE, never below 0.
    Minus,
    /// `<SIZE`: at most SIZE.
    AtMost,
    /// `>SIZE`: at least SIZE.
    AtLeast,
    /// `/SIZE`: round the size down to a multiple of SIZE.
    RoundDown,
    /// `%SIZE`: round the size up to a multiple of SIZE.
    RoundUp,
}

impl Mode {
    /// upstream: `TruncateMode::is_absolute` (negated): `--reference` needs a size that
    /// combines with the reference's, and only a bare `SIZE` does not.
    ///
    /// Measured (`cargo xtask gnu-run truncate -- -r ref -s MOD n` with a 5-byte `ref`):
    /// all six of `+1`, `-1`, `<5`, `>5`, `/2`, `%2` are accepted; `<`/`>`/`/`/`%` included,
    /// which is why `is_relative` covers them.
    pub fn is_relative(self) -> bool {
        !matches!(self, Mode::Absolute)
    }

    /// The character that asked for this mode — `-s`'s own notation, used to write the size
    /// back out for `gvnix plan` (not in upstream, which never prints a size).
    pub fn prefix(self) -> &'static str {
        match self {
            Mode::Absolute => "",
            Mode::Plus => "+",
            Mode::Minus => "-",
            Mode::AtMost => "<",
            Mode::AtLeast => ">",
            Mode::RoundDown => "/",
            Mode::RoundUp => "%",
        }
    }

    /// The length the file should end up with, from the length it has (or the reference's).
    ///
    /// upstream: `TruncateMode::to_size`. Two changes, both measured against the reference:
    ///  - `gvnix: exact in u128, with `off_t`'s maximum as the ceiling` — upstream answers
    ///    `Invalid number: ‘…’: Value too large for defined data type` for a length above
    ///    `i64::MAX`. GNU computes the length in `uintmax_t` and compares it with the
    ///    greatest length a file can have: one that fits answers with the file system's own
    ///    `failed to truncate 'f' at 9223372036854775807 bytes: File too large` (measured on
    ///    a 5-byte file), one that does not never reaches `ftruncate` at all —
    ///    `truncate -s +9223372036854775807 f` is `overflow extending size of file 'f'`, with
    ///    `f` still 5 bytes (measured), which is `CalcError::Overflow`.
    ///  - `gvnix: `-SIZE` below zero ends at 0` — upstream's `saturating_sub`, and GNU's:
    ///    `truncate -s -99999 f` on a 10-byte file gives 0 and exit 0 (spec card §7).
    pub fn to_size(self, arg: u64, file_size: u64) -> Result<u64, CalcError> {
        let f = u128::from(file_size);
        let n = u128::from(arg);
        let size: u128 = match self {
            Mode::Absolute => n,
            Mode::Plus => f + n,
            Mode::Minus => f.saturating_sub(n),
            Mode::AtMost => std::cmp::min(f, n),
            Mode::AtLeast => std::cmp::max(f, n),
            Mode::RoundDown => {
                if n == 0 {
                    return Err(CalcError::DivisionByZero);
                }
                f - (f % n)
            }
            Mode::RoundUp => {
                if n == 0 {
                    return Err(CalcError::DivisionByZero);
                }
                f.div_ceil(n) * n
            }
        };
        // GNU checks the result against `off_t`'s maximum, not against what the file system
        // will hold: `-s +9223372036854775807` on a 5-byte file is
        // `overflow extending size of file 'f'` with the file left alone (measured), while a
        // length that fits a word but not the file system reaches `ftruncate` and answers
        // `EFBIG` (measured for `9223372036854775807` itself). See NOTES.md, "Sizes wider
        // than a word".
        if size > u128::from(i64::MAX as u64) {
            return Err(CalcError::Overflow);
        }
        Ok(size as u64)
    }
}

/// upstream's `SizeCalculationError`, the two ways `to_size` answers that no length is
/// meant. Neither can be reached from the option loop, which refuses both before `run` is
/// called; they are what a hand-built `TruncateArgs` can still produce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalcError {
    /// `/0` or `%0`: GNU prints `division by zero` and exits 1 — in the reference this is
    /// checked while the option is read, not per file (see `parse_size_arg`).
    DivisionByZero,
    /// The arithmetic left the range of a file length: `truncate.c` answers
    /// `overflow extending size of file %s` per file and goes on (measured: two operands,
    /// one line each, both files left at the length the open gave them, exit 1).
    Overflow,
}

/// GNU's `valid_suffixes` string for the `xstrtoimax` call `truncate.c` makes, read off the
/// reference with `cargo xtask gnu-run truncate -- -s ARG f` (all accepted: `1K`=1024,
/// `1k`, `1KB`=1000, `1kD`, `1KiB`, `1M`, `1mB`, `1G`, `1gB`, `1T`, `1P`, `1E`, `1Q`-overflow;
/// all `Invalid number`: `1b`, `1B`, `1c`, `1D`, `1w`, `1s`, `1p`, `1q`, `1r`, `1y`, `1z`,
/// `1e`, `1KM`, `1K8`, `1kib`, `1Kib`, `1KIb`). The `0` in the string is what gnulib reads as
/// "the second suffix is allowed", which gives `KiB` = 1024 and `KB`/`KD` = 1000.
///
/// upstream: the table of `uucore::parse_size` (a different grammar, and it is not a
/// translation of this string); here it is the argument of the core's gnulib port.
pub const TRUNCATE_SUFFIXES: &str = "kmgtKMGTPEZYRQ0";

/// Why a `-s SIZE` argument was refused, in the reference's words (`truncate: …`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SizeError {
    /// `Invalid number: ‘X’`, plus `: Value too large for defined data type` when the value
    /// is there but does not fit an `intmax_t`. `X` is the argument as the reference's
    /// parser saw it: its leading white space and its modifier character already removed
    /// (`truncate -s ' <<1' f` says `‘<1’`).
    InvalidNumber { shown: Vec<u8>, too_large: bool },
    /// A modifier character and a sign in one argument (`-s '<+1'`, `-s '/-2'`, `-s '>+3'`):
    /// `multiple relative modifiers specified`, and the reference does print the
    /// `Try 'truncate --help'` line for this one.
    MultipleModifiers,
    /// `division by zero` — a `/` or `%` mode whose magnitude is 0.
    DivisionByZero,
}

impl SizeError {
    /// The line after `truncate: `. The argument is quoted with GNU's `quote()` (the
    /// typographic quotes of a UTF-8 locale), as `truncate.c`'s `error (0, 0, …)` does.
    pub fn message(&self) -> String {
        match self {
            SizeError::InvalidNumber { shown, too_large } => {
                let mut m = format!("Invalid number: {}", quote_bytes(shown));
                if *too_large {
                    m.push_str(": Value too large for defined data type");
                }
                m
            }
            SizeError::MultipleModifiers => "multiple relative modifiers specified".into(),
            SizeError::DivisionByZero => "division by zero".into(),
        }
    }

    /// Whether the reference prints the `Try 'truncate --help' for more information.` line
    /// after this message: only for `multiple relative modifiers specified` (measured; the
    /// other three come from `error (EXIT_FAILURE, …)` inside the option loop).
    pub fn usage_hint(&self) -> bool {
        matches!(self, SizeError::MultipleModifiers)
    }
}

/// GNU's `quote()` of the bytes of an argument, or of the part of one its parser saw.
/// `quote_name`'s `Locale` branch over a byte slice: an `OsStr` cannot be sliced without
/// `unsafe`, which 04 §6 keeps inside `src/platform/`.
fn quote_bytes(b: &[u8]) -> String {
    quote_name(
        crate::platform::os_from_bytes(b).as_os_str(),
        QuoteStyle::Locale,
    )
}

/// A C `isspace` in the "C" locale: the only white space gnulib's parser skips.
fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// Reads one `-s SIZE` argument: the mode and the magnitude, exactly as much of it as the
/// reference accepts.
///
/// upstream: `parse_mode_and_size` + `Mode::from_str` (`std::str::FromStr for TruncateMode`).
/// That code splits the mode off the front of the string and hands what is left to
/// `uucore::parse_size`, which is not the reference's grammar; the four differences are each
/// marked below and measured with `cargo xtask gnu-run truncate`. The shape GNU follows is:
///
/// ```text
///   SIZE := ws* [ '<' | '>' | '/' | '%' ] ws* NUMBER
///   NUMBER := [ '+' | '-' ] DIGITS [ SUFFIX ]        // no ws after the sign
/// ```
///
///  - `gvnix: a modifier comes first, white space anywhere` — ` <1`, `< 1`, `<\t1` and `K`
///    are all accepted (upstream strips the mode character from `str::trim`, so a leading
///    space works, but it also accepts everything below).
///  - `gvnix: a sign is part of the number, not a modifier` — GNU keeps `+`/`-` in the string
///    it gives to `xstrtoimax`, so `+ 1`, `- 1`, `-K` and `+K` are `Invalid number` (the
///    reference's parser allows no white space and no bare unit after a sign) while `< 1` is
///    fine. upstream strips the sign first and so accepts all four.
///  - `gvnix: a modifier *and* a sign is its own error` — `-s '<+1'`, `-s '/-2'`, `-s '>+3'`
///    and `-s '< -1'` are `multiple relative modifiers specified`, exit 1.
///  - `gvnix: the value is an intmax_t, not a u64` — `9223372036854775808` is
///    `Invalid number: ‘…’: Value too large for defined data type`, while the negative
///    extreme `-9223372036854775808` is accepted (measured: a 5-byte file becomes 0).
///  - `gvnix: `/0` and `%0` are refused here, in the option loop` — GNU says
///    `division by zero` for `truncate -s %0` with no operand at all, and for
///    `truncate -s %0 --help` it says it instead of printing the help.
pub fn parse_size_arg(s: &[u8]) -> Result<(Mode, u64), SizeError> {
    let invalid = |shown: &[u8], too_large: bool| SizeError::InvalidNumber {
        shown: shown.to_vec(),
        too_large,
    };
    let mut i = 0;
    while i < s.len() && is_c_space(s[i]) {
        i += 1;
    }
    let body = &s[i..];
    let (mode, rest) = match body.first() {
        Some(b'<') => (Mode::AtMost, &body[1..]),
        Some(b'>') => (Mode::AtLeast, &body[1..]),
        Some(b'/') => (Mode::RoundDown, &body[1..]),
        Some(b'%') => (Mode::RoundUp, &body[1..]),
        _ => (Mode::Absolute, body),
    };
    // White space is allowed between the modifier and the number, because the modifier is
    // taken off in `truncate.c` and the number then goes through gnulib, which skips leading
    // white space itself.
    let mut j = 0;
    while j < rest.len() && is_c_space(rest[j]) {
        j += 1;
    }
    let (mode, number) = match rest.get(j) {
        Some(b'-') if mode == Mode::Absolute => {
            // The sign is stripped for the magnitude, but only a digit may follow it:
            // GNU's `xstrtoimax` reads `- 1`, `-K` and `--1` as malformed.
            let mag = &rest[j + 1..];
            if !mag.first().is_some_and(u8::is_ascii_digit) {
                return Err(invalid(rest, false));
            }
            (Mode::Minus, mag)
        }
        Some(b'+') if mode == Mode::Absolute => {
            // …and `+` is not stripped at all: `xstrtoimax` reads the signed string, which
            // is why `+ 1` and `+K` are refused but `+1` is not.
            (Mode::Plus, &rest[j..])
        }
        Some(b'-') | Some(b'+') => return Err(SizeError::MultipleModifiers),
        _ => (mode, &rest[j..]),
    };
    // gnulib's `xstrtoimax(number, &err, 10, &val, suffixes)`, the core's port of it. A
    // lossy copy is only ever asked about ASCII (the bytes it rejects are rejected the same
    // way by the reference); the message quotes the original bytes.
    let text = String::from_utf8_lossy(number).into_owned(); // lint: allow(lossy) ASCII grammar; the message uses the original bytes
    let n = gnu::parse_gnu_size_with(&text, TRUNCATE_SUFFIXES).map_err(|e| match e {
        GnuParseError::Overflow => invalid(rest, true),
        _ => invalid(rest, false),
    })?;
    // The reference parses into an `intmax_t`: at most `i64::MAX`, or the magnitude of its
    // minimum when the argument carried a `-`.
    let ceiling: u128 = if mode == Mode::Minus {
        1u128 << 63
    } else {
        i64::MAX as u128
    };
    if u128::from(n) > ceiling {
        return Err(invalid(rest, true));
    }
    if matches!(mode, Mode::RoundDown | Mode::RoundUp) && n == 0 {
        return Err(SizeError::DivisionByZero);
    }
    Ok((mode, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference's answer for one `-s` argument: `Ok((mode, magnitude))` or the line it
    /// prints after `truncate: `. Every row was measured with
    /// `cargo xtask gnu-run truncate -- -s ARG f` (a 5-byte `f`) on 2026-12-03.
    fn r(s: &str) -> String {
        match parse_size_arg(s.as_bytes()) {
            Ok((m, n)) => format!("{m:?} {n}"),
            Err(e) => e.message(),
        }
    }

    #[test]
    fn absolute_sizes() {
        assert_eq!(r("1"), "Absolute 1");
        assert_eq!(r("0"), "Absolute 0");
        assert_eq!(r("010"), "Absolute 10"); // not octal
        assert_eq!(r(" 1"), "Absolute 1");
        assert_eq!(r("\t1"), "Absolute 1");
        assert_eq!(
            r("18446744073709551615"),
            "Invalid number: ‘18446744073709551615’: Value too large for defined data type"
        );
        assert_eq!(r("9223372036854775807"), "Absolute 9223372036854775807");
        assert_eq!(
            r("9223372036854775808"),
            "Invalid number: ‘9223372036854775808’: Value too large for defined data type"
        );
    }

    #[test]
    fn relative_modes() {
        assert_eq!(r("+2"), "Plus 2");
        assert_eq!(r("-99"), "Minus 99");
        assert_eq!(r("<2"), "AtMost 2");
        assert_eq!(r(">9"), "AtLeast 9");
        assert_eq!(r("/3"), "RoundDown 3");
        assert_eq!(r("%4"), "RoundUp 4");
        assert_eq!(r(" <1"), "AtMost 1");
        assert_eq!(r("< 1"), "AtMost 1");
        assert_eq!(r("<\t1"), "AtMost 1");
        assert_eq!(r("-9223372036854775808"), "Minus 9223372036854775808");
        assert_eq!(
            r("-9223372036854775809"),
            "Invalid number: ‘-9223372036854775809’: Value too large for defined data type"
        );
        assert_eq!(
            r("+9223372036854775808"),
            "Invalid number: ‘+9223372036854775808’: Value too large for defined data type"
        );
    }

    #[test]
    fn a_sign_allows_no_space_and_no_bare_unit() {
        // GNU's `xstrtoimax` reads the sign; upstream strips it and so takes all of these.
        for s in [
            "+ 1", "- 1", "+K", "-K", "--1", "-+1", "+-1", "++1", "+", "-",
        ] {
            assert_eq!(r(s), format!("Invalid number: ‘{s}’"), "{s}");
        }
    }

    #[test]
    fn a_modifier_and_a_sign_is_its_own_error() {
        for s in ["<+1", "/-2", ">+3", "< -1", "% -4"] {
            let e = parse_size_arg(s.as_bytes()).err();
            assert_eq!(e, Some(SizeError::MultipleModifiers), "{s}");
            assert!(SizeError::MultipleModifiers.usage_hint(), "{s}");
        }
    }

    #[test]
    fn division_by_zero_is_refused_while_the_option_is_read() {
        for s in ["/0", "%0", "/ 0", "%\t0"] {
            let e = parse_size_arg(s.as_bytes()).expect_err("rejects");
            assert_eq!(e, SizeError::DivisionByZero, "{s}");
            assert_eq!(e.message(), "division by zero");
            assert!(
                !e.usage_hint(),
                "{s}: no Try line, `error (EXIT_FAILURE, 0, …)`"
            );
        }
    }

    #[test]
    fn units_are_the_reference_set() {
        for (s, want) in [
            ("1K", 1024),
            ("1k", 1024),
            ("1KB", 1000),
            ("1kB", 1000),
            ("1KD", 1000),
            ("1kD", 1000),
            ("1KiB", 1024),
            ("1kiB", 1024),
            ("1M", 1 << 20),
            ("1mB", 1_000_000),
            ("1MiB", 1 << 20),
            ("1G", 1 << 30),
            ("1gB", 1_000_000_000),
            ("1T", 1u64 << 40),
            ("1P", 1u64 << 50),
            ("1E", 1u64 << 60),
            ("K", 1024), // a unit with no number is one unit
            (" K", 1024),
            (" 1K", 1024),
            ("1024K", 1024 * 1024),
        ] {
            assert_eq!(r(s), format!("Absolute {want}"), "{s}");
        }
        // Where space may sit: before the whole argument, and between a modifier and its
        // number (the modifier is `truncate.c`'s own, and `xstrtoumax` then skips the space).
        // Never between a sign and its number, and never around a unit.
        assert_eq!(r("% 4"), "RoundUp 4", "space after a modifier");
        assert_eq!(r("/ 3"), "RoundDown 3");
        assert_eq!(r("> 9"), "AtLeast 9");
        assert_eq!(r("+ 1"), "Invalid number: ‘+ 1’", "space after a sign");
        assert_eq!(r("1 K"), "Invalid number: ‘1 K’", "space before a unit");
        assert_eq!(r("1K "), "Invalid number: ‘1K ’", "space after a unit");
        for big in ["1Z", "1Y", "1R", "1Q"] {
            assert!(
                r(big).ends_with(": Value too large for defined data type"),
                "{big}: {}",
                r(big)
            );
        }
    }

    #[test]
    fn rejected_spellings() {
        // `uucore::parse_size` accepts most of these; the reference accepts none.
        for s in [
            "", "abc", "0x10", "0b1010", "1 ", "1 K", "1b", "1B", "1c", "1D", "1w", "1s", "1e",
            "1p", "1q", "1r", "1y", "1z", "1kib", "1Kib", "1KIb", "1kIB", "1KM", "1K8", "1kb",
            "1mb", "1miBx", "<<1", "%%4", "</2", "<", " ",
        ] {
            assert_eq!(r(s), format!("Invalid number: ‘{}’", shown(s)), "{s}");
        }
    }

    #[test]
    fn leading_zeros_are_decimal() {
        assert_eq!(r("018"), "Absolute 18");
        assert_eq!(r("00"), "Absolute 0");
    }

    /// What the reference quotes in the message: the argument without its leading white
    /// space and without its modifier character.
    fn shown(s: &str) -> &str {
        let t = s.trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r']);
        t.strip_prefix(['<', '>', '/', '%']).unwrap_or(t)
    }

    #[test]
    fn a_modifier_is_stripped_once_in_the_message() {
        assert_eq!(r("<<1"), "Invalid number: ‘<1’");
        assert_eq!(
            r("\t<<1"),
            "Invalid number: ‘<1’",
            "leading space, then one modifier"
        );
        assert_eq!(r("  %%4"), "Invalid number: ‘%4’");
        assert_eq!(
            r("1 "),
            "Invalid number: ‘1 ’",
            "trailing space is not space before"
        );
    }

    #[test]
    fn to_size_is_the_references_arithmetic() {
        // spec card §7 pitfall 1, on a 5-byte file.
        let f = |m: Mode, n: u64| m.to_size(n, 5);
        assert_eq!(f(Mode::Absolute, 3), Ok(3));
        assert_eq!(f(Mode::Plus, 2), Ok(7));
        assert_eq!(f(Mode::Minus, 1), Ok(4));
        assert_eq!(f(Mode::AtMost, 2), Ok(2));
        assert_eq!(f(Mode::AtLeast, 9), Ok(9));
        assert_eq!(f(Mode::RoundDown, 3), Ok(3));
        assert_eq!(f(Mode::RoundUp, 4), Ok(8));
        // pitfall 3: reducing past 0 ends at 0, and a grow past the file system's limit is
        // the file system's answer, not ours.
        assert_eq!(Mode::Minus.to_size(99_999, 10), Ok(0));
        assert_eq!(
            Mode::RoundDown.to_size(0, 5),
            Err(CalcError::DivisionByZero)
        );
        // The ceiling is the greatest length a file can have, not the greatest number: a
        // length of `i64::MAX` itself is passed to `ftruncate` (measured: `EFBIG`), and one
        // above it is the `overflow extending size of file …` answer (measured: `-s +MAX` on
        // a 5-byte file, both operands of a two-operand run reporting it, files unchanged).
        assert_eq!(
            Mode::Absolute.to_size(i64::MAX as u64, 5),
            Ok(i64::MAX as u64)
        );
        assert_eq!(
            Mode::AtLeast.to_size(i64::MAX as u64, 5),
            Ok(i64::MAX as u64)
        );
        assert_eq!(
            Mode::RoundUp.to_size(i64::MAX as u64, 5),
            Ok(i64::MAX as u64)
        );
        assert_eq!(
            Mode::Plus.to_size(i64::MAX as u64, 5),
            Err(CalcError::Overflow)
        );
        assert_eq!(
            Mode::Plus.to_size(i64::MAX as u64 - 5, 5),
            Ok(i64::MAX as u64),
            "the last length that is still a length"
        );
        assert_eq!(
            Mode::RoundUp.to_size(4, i64::MAX as u64),
            Err(CalcError::Overflow),
            "rounding the greatest length up to a multiple of 4 leaves the range"
        );
        assert_eq!(
            Mode::Minus.to_size(i64::MAX as u64, 5),
            Ok(0),
            "never overflows"
        );
    }

    #[test]
    fn is_relative_covers_every_modifier() {
        assert!(!Mode::Absolute.is_relative());
        for m in [
            Mode::Plus,
            Mode::Minus,
            Mode::AtMost,
            Mode::AtLeast,
            Mode::RoundDown,
            Mode::RoundUp,
        ] {
            assert!(m.is_relative(), "{m:?}");
        }
    }
}
