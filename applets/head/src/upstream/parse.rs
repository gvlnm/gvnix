// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_applet_api::prelude::*;

/// The result of reading the obsolete `-NUM[cfklmbqvz…]` argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Obsolete {
    /// Not the obsolete syntax: an operand or a normal option (upstream returns `None`).
    No,
    /// A trailing option letter GNU rejects: `head.c` reports it with
    /// `invalid trailing option -- X` and then `usage (EXIT_FAILURE)`. Upstream collapses
    /// this into a plain `ParseError`; we keep the byte so the message can be GNU's.
    Bad(u8),
    /// The options the argument stands for, in the form upstream expands them (08 §1.1).
    Options(Vec<OsString>),
}

/// No multiplier letter: the digit string stands on its own (`head.c`'s `multiplier_char
/// = 0`).
pub const NO_MULT: u8 = 0;

/// Parses the obsolete syntax: a dash, one or more digits, then option letters (08 §1.1).
///
// upstream: src/uu/head/src/parse.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`parse_obsolete` + `process_num_block`), adapted to GNU's rules, which the pinned
// upstream does not follow (each fix is measured with `cargo xtask gnu-run head`):
//  - `gvnix: fix accept 'l'` — `head -5l` is lines, not `invalid trailing option -- l`
//    (`head.c` has `case 'l': count_lines = true;`).
//  - `gvnix: fix keep the multiplier through 'l'` — `head -5kl` is 5120 *lines*: `head.c`
//    only clears `multiplier_char` for 'c', and `l` leaves it set.
//  - `gvnix: fix do not saturate a too-large count` — the digit string (with its multiplier
//    letter, exactly as `head.c` writes it back into argv) is handed to the normal `-c`/`-n`
//    path, so `head -1000000000000000m` gives GNU's `invalid number of bytes:
//    ‘1000000000000000m’: Value too large for defined data type` instead of u64::MAX.
//  - `gvnix: reject on bytes, not chars` — `head.c` switches on the bytes of the argument.
pub fn parse_obsolete(arg: &OsStr) -> Obsolete {
    let b = arg.as_encoded_bytes();
    // `head.c`: `argv[1][0] == '-' && ISDIGIT (argv[1][1])`.
    if b.len() < 2 || b[0] != b'-' || !b[1].is_ascii_digit() {
        return Obsolete::No;
    }
    let digits_end = b[1..].iter().position(|c| !c.is_ascii_digit());
    let digits_end = match digits_end {
        Some(p) => p + 1,
        None => b.len(),
    };
    let digits = &b[1..digits_end];
    let mut count_lines = true;
    let mut multiplier = NO_MULT;
    let mut quiet = false;
    let mut verbose = false;
    let mut zero = false;
    for &c in &b[digits_end..] {
        // note that here, as upstream says, only lower case 'k', 'c', and 'm' match
        match c {
            // we want to preserve order — this also saves us 1 heap allocation
            b'q' => {
                quiet = true;
                verbose = false;
            }
            b'v' => {
                verbose = true;
                quiet = false;
            }
            b'z' => zero = true,
            b'c' => {
                count_lines = false;
                multiplier = NO_MULT;
            }
            b'b' | b'k' | b'm' => {
                count_lines = false;
                multiplier = c;
            }
            b'l' => count_lines = true,
            _ => return Obsolete::Bad(c),
        }
    }
    // The number, with the multiplier letter written back after the digits — `head.c`
    // patches it into argv and re-parses it; upstream multiplies here instead, which cannot
    // report GNU's message. The bytes are ASCII by construction.
    let mut num: Vec<u8> = Vec::with_capacity(digits.len() + 1);
    num.extend_from_slice(digits);
    if multiplier != NO_MULT {
        num.push(multiplier);
    }
    let value = OsString::from(String::from_utf8(num).unwrap_or_default());
    let mut options: Vec<OsString> = Vec::new();
    if quiet {
        options.push(OsString::from("-q"));
    }
    if verbose {
        options.push(OsString::from("-v"));
    }
    if zero {
        options.push(OsString::from("-z"));
    }
    options.push(OsString::from(if count_lines { "-n" } else { "-c" }));
    options.push(value);
    Obsolete::Options(options)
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

    // upstream: src/uu/head/src/parse.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    // (`test_parse_numbers_obsolete`); the `m`/overflow rows carry GNU's answer, which the
    // pinned upstream does not give (see the `gvnix: fix` markers above).
    #[test]
    fn test_parse_numbers_obsolete() {
        assert_eq!(obsolete("-5"), opts(&["-n", "5"]));
        assert_eq!(obsolete("-100"), opts(&["-n", "100"]));
        assert_eq!(obsolete("-5m"), opts(&["-c", "5m"]));
        assert_eq!(obsolete("-1k"), opts(&["-c", "1k"]));
        assert_eq!(obsolete("-2b"), opts(&["-c", "2b"]));
        assert_eq!(obsolete("-1mmk"), opts(&["-c", "1k"]));
        assert_eq!(obsolete("-1vz"), opts(&["-v", "-z", "-n", "1"]));
        assert_eq!(obsolete("-1vzqvq"), opts(&["-q", "-z", "-n", "1"]));
        assert_eq!(obsolete("-1vzc"), opts(&["-v", "-z", "-c", "1"]));
        assert_eq!(obsolete("-105kzm"), opts(&["-z", "-c", "105m"]));
    }

    // upstream: src/uu/head/src/parse.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    // (`test_parse_errors_obsolete`, `test_parse_obsolete_no_match`), adapted: the failure
    // carries the letter.
    #[test]
    fn test_parse_errors_obsolete() {
        assert_eq!(obsolete("-5n"), Obsolete::Bad(b'n'));
        assert_eq!(obsolete("-5c5"), Obsolete::Bad(b'5'));
        assert_eq!(obsolete("-k"), Obsolete::No);
        assert_eq!(obsolete("asd"), Obsolete::No);
        assert_eq!(obsolete("-"), Obsolete::No);
        assert_eq!(obsolete("-5"), opts(&["-n", "5"]));
    }

    // `head.c`'s `case 'l'`, measured with `cargo xtask gnu-run head -- -5l seq.txt`.
    #[test]
    fn obsolete_letters_and_multipliers_as_in_head_c() {
        assert_eq!(obsolete("-5l"), opts(&["-n", "5"]));
        assert_eq!(obsolete("-5kl"), opts(&["-n", "5k"]));
        assert_eq!(obsolete("-5lk"), opts(&["-c", "5k"]));
        assert_eq!(obsolete("-5ck"), opts(&["-c", "5k"]));
        assert_eq!(obsolete("-5kc"), opts(&["-c", "5"]));
        assert_eq!(obsolete("-00005"), opts(&["-n", "00005"]));
    }
}
