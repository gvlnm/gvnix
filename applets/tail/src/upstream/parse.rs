// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_applet_api::prelude::*;

/// The result of reading the obsolete `-NUM[bcl][f]` / `+NUM[bcl][f]` argument
/// (`tail.c`'s `parse_obsolete_option`, coreutils 9.4 lines 2052-2135).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Obsolete {
    /// Not the obsolete syntax: an operand or a normal option (upstream returns `None`).
    No,
    /// The argument stands for these options, in the form upstream expands them (08 §1.1):
    /// `-c`/`-n` with the number, plus `-f` when the argument asked for following.
    Options(Vec<OsString>),
    /// The digits do not fit: `tail.c` reports `invalid number: ‘<argument>’` with errno
    /// (`Numerical result out of range`), exits 1, and prints no `Try` line. Upstream
    /// saturates the count instead; see `UPSTREAM.md` "Upstream bugs found".
    TooBig,
}

/// The default count of `tail.c` (`DEFAULT_N_LINES`) times the 512 that a `b` sets
/// (`default_count *= 512`).
const DEFAULT_LINES: u64 = 10;

/// Parses the obsolete syntax, on the argument's bytes.
///
// upstream: src/uu/tail/src/parse.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`parse_obsolete`), rewritten to follow `tail.c`, which the pinned upstream does not
// (each difference is measured with `cargo xtask gnu-run tail -- …` and listed in
// UPSTREAM.md):
//  - `gvnix: fix -2b is 2 bytes… no: 1024 of them, but by the size parser, not here`.
//    `tail.c` hands the digit string *with* its `b` to `xstrtoumax(…, "b")`, so the 512
//    comes from the size parser and a too-large product reports GNU's message; upstream
//    multiplies a `u64` itself (`num.saturating_mul(512)`), which cannot.
//  - `gvnix: fix one `f` only` — `tail.c` consumes a single `f` and rejects anything after
//    it (`tail -10ff` is not obsolete: `option used in invalid context -- 1`); upstream
//    accepts `fff…` and any order (`tail -5cf` upstream is lines+bytes, GNU rejects it).
//  - `gvnix: fix a bare `-c` is not obsolete` — `tail.c`: `if (!obsolete_usage &&
//    !p[p[0] == 'c']) return false`, i.e. `-c` alone falls through to getopt, which takes
//    the next argument as its value (`tail -c f5` → `invalid number of bytes: ‘f5’`).
//  - `gvnix: no `b` after a `c`/`l`` and `gvnix: the letters are bytes, not chars`.
pub fn parse_obsolete(arg: &OsStr) -> Obsolete {
    let b = arg.as_encoded_bytes();
    let (plus, rest) = match b.first() {
        Some(b'-') => (false, &b[1..]),
        // `case '+': if (!traditional_usage) return false;` — the reference container's
        // posix2_version() is ≥ 200809, so `+` is traditional (see NOTES.md).
        Some(b'+') => (true, &b[1..]),
        _ => return Obsolete::No,
    };
    if rest.is_empty() {
        // `-` (standard input) and `+` on its own: `tail -` is stdin; `tail +` is the
        // obsolete form with the default count (measured: `+` alone → 10 lines from the
        // start, i.e. everything, because `+0`/`+1` are the same). `tail.c` evaluates
        // `p[p[0] == 'c']` = `'\0'` for the `-` case and returns false; for `+` it falls
        // through with an empty string, which is the obsolete form.
        if !plus {
            return Obsolete::No;
        }
    } else if !plus && rest[0] == b'c' && rest.len() == 1 {
        // `tail.c`: `!p[p[0] == 'c']` is true for exactly `-c`.
        return Obsolete::No;
    }
    let ndigits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
    let (digits, after) = rest.split_at(ndigits);
    // `switch (*p) { case 'b': default_count *= 512; FALLTHROUGH; case 'c':
    //    t_count_lines = false; FALLTHROUGH; case 'l': p++; break; }` — one letter, and
    // the case falls through, so `b` means bytes *and* the 512.
    let mut count_lines = true;
    let mut mult = false;
    let mut p = after;
    if let Some(&c) = p.first() {
        if c == b'b' {
            mult = true;
            count_lines = false;
        } else if c == b'c' {
            count_lines = false;
        } else if c == b'l' {
            count_lines = true;
        }
        if matches!(c, b'b' | b'c' | b'l') {
            p = &p[1..];
        }
    }
    // `if (*p == 'f') { t_forever = true; ++p; } if (*p) return false;`
    let mut follow = false;
    if p.first() == Some(&b'f') {
        follow = true;
        p = &p[1..];
    }
    if !p.is_empty() {
        return Obsolete::No;
    }
    // The number: `if (n_string == n_string_end) *n_units = default_count; else
    // xstrtoumax (n_string, …, "b")` — `n_string` is the C string from the digits, so a
    // `b` right after them is part of what the size parser sees.
    let sign = if plus { b'+' } else { b'-' }; // b'-' means "no sign" here
    let mut value: Vec<u8> = Vec::with_capacity(24);
    if plus {
        value.push(b'+');
    }
    if digits.is_empty() {
        // `*n_units = default_count`, a plain integer; the `+` still means from_start.
        let n = if mult {
            DEFAULT_LINES * 512
        } else {
            DEFAULT_LINES
        };
        value.extend_from_slice(n.to_string().as_bytes());
    } else {
        value.extend_from_slice(digits);
        if mult {
            value.push(b'b');
        }
    }
    debug_assert_ne!(sign, 0);
    // Checked here so a too-large count reports GNU's message instead of saturating; the
    // value itself is parsed again by the normal `-c`/`-n` path.
    if !digits.is_empty() && parse_gnu_size(std::str::from_utf8(&value).unwrap_or("")).is_err() {
        return Obsolete::TooBig;
    }
    let mut options = Vec::new();
    if follow {
        options.push(OsString::from("-f"));
    }
    options.push(OsString::from(if count_lines { "-n" } else { "-c" }));
    options.push(OsString::from(String::from_utf8(value).unwrap_or_default()));
    Obsolete::Options(options)
}

/// Whether the argument list has the shape `tail.c` accepts the obsolete form in:
///
/// ```c
/// if (! (argc == 2
///        || (argc == 3 && ! (argv[2][0] == '-' && argv[2][1]))
///        || (3 <= argc && argc <= 4 && STREQ (argv[2], "--"))))
///   return false;
/// ```
///
/// `argv[0]` is the program name, which `ParseCtx::args` does not carry, so each `argc`
/// bound is one less here.
pub fn obsolete_shape(args: &[OsString]) -> bool {
    match args.len() {
        1 => true,
        2 => {
            let b = args[1].as_encoded_bytes();
            !(b.first() == Some(&b'-') && b.len() > 1) || b == b"--"
        }
        3 => args[1].as_encoded_bytes() == b"--",
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obsolete(s: &str) -> Obsolete {
        parse_obsolete(OsStr::new(s))
    }

    fn opts(v: &[&str]) -> Obsolete {
        Obsolete::Options(v.iter().map(OsString::from).collect())
    }

    // upstream: src/uu/tail/src/parse.rs (`test_parse_numbers_obsolete`), adapted: the
    // `b` rows carry GNU's answer (`-2b` is 1024 bytes because the size parser sees the
    // `b`; `-b` is the default count 10 × 512).
    #[test]
    fn test_parse_numbers_obsolete() {
        assert_eq!(obsolete("+2c"), opts(&["-c", "+2"]));
        assert_eq!(obsolete("-5"), opts(&["-n", "5"]));
        assert_eq!(obsolete("+100f"), opts(&["-f", "-n", "+100"]));
        assert_eq!(obsolete("-2b"), opts(&["-c", "2b"]));
        assert_eq!(obsolete("-2c"), opts(&["-c", "2"]));
        assert_eq!(obsolete("-b"), opts(&["-c", "5120"]));
        assert_eq!(obsolete("-l"), opts(&["-n", "10"]));
        assert_eq!(obsolete("-f"), opts(&["-f", "-n", "10"]));
        assert_eq!(obsolete("+f"), opts(&["-f", "-n", "+10"]));
        assert_eq!(obsolete("+"), opts(&["-n", "+10"]));
        assert_eq!(obsolete("+0"), opts(&["-n", "+0"]));
        assert_eq!(obsolete("-0"), opts(&["-n", "0"]));
        assert_eq!(obsolete("-00005"), opts(&["-n", "00005"]));
        assert_eq!(obsolete("+2b"), opts(&["-c", "+2b"]));
        assert_eq!(obsolete("-bf"), opts(&["-f", "-c", "5120"]));
    }

    // upstream: `test_parse_errors_obsolete` and `test_parse_obsolete_no_match`, adapted
    // to GNU: an invalid obsolete argument is not an error of its own — the argument falls
    // through to getopt, whose digit option answers `option used in invalid context`.
    #[test]
    fn test_parse_errors_obsolete() {
        for bad in [
            "-5n", "-5c5", "-1vzc", "-5m", "-1k", "-1mmk", "-105kzm", "-1vz",
        ] {
            assert_eq!(obsolete(bad), Obsolete::No, "{bad}");
        }
        for none in ["-k", "asd", "-cc", "-", "--5", "-c"] {
            assert_eq!(obsolete(none), Obsolete::No, "{none}");
        }
    }

    // `tail.c` allows exactly one `f` and nothing after it (measured:
    // `cargo xtask gnu-run tail -- -10ff seq.txt`).
    #[test]
    fn one_f_only() {
        assert_eq!(obsolete("-5f"), opts(&["-f", "-n", "5"]));
        assert_eq!(obsolete("-5cf"), opts(&["-f", "-c", "5"]));
        assert_eq!(obsolete("-5fc"), Obsolete::No);
        assert_eq!(obsolete("-10ff"), Obsolete::No);
        assert_eq!(obsolete("-5c5f"), Obsolete::No);
    }

    // A too-large obsolete count: `tail -10000000000000000000000 f` says
    // `invalid number: ‘-10000000000000000000000’: Numerical result out of range`.
    #[test]
    fn oversized_obsolete_number() {
        assert_eq!(obsolete("-10000000000000000000000"), Obsolete::TooBig);
        assert_eq!(obsolete("+99999999999999999999999"), Obsolete::TooBig);
        assert_eq!(obsolete("-99999999999999999999999b"), Obsolete::TooBig);
        // these fit (5.12e17 < u64::MAX) and are the size parser's business
        assert_eq!(
            obsolete("-1000000000000000b"),
            opts(&["-c", "1000000000000000b"])
        );
    }

    #[test]
    fn shapes_as_in_tail_c() {
        let a = |v: &[&str]| -> Vec<OsString> { v.iter().map(OsString::from).collect() };
        // argc == 2
        assert!(obsolete_shape(&a(&["-5"])));
        // argc == 3, argv[2] not "-"-prefixed
        assert!(obsolete_shape(&a(&["-5", "f"])));
        assert!(obsolete_shape(&a(&["-5", "-"])));
        assert!(!obsolete_shape(&a(&["-5", "-x"])));
        // argc 3..4 with `--`
        assert!(obsolete_shape(&a(&["-5", "--"])));
        assert!(obsolete_shape(&a(&["-5", "--", "f"])));
        assert!(!obsolete_shape(&a(&["-5", "f", "g"])));
        assert!(!obsolete_shape(&a(&["-5", "f", "g", "h"])));
        assert!(!obsolete_shape(&a(&[])));
    }
}
