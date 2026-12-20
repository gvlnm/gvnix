// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT), `src/uu/echo/src/echo.rs`. Pure code (the option
// scan) is verbatim; see applets/echo/UPSTREAM.md for the record per item.

use std::ffi::{OsStr, OsString};

// upstream: src/uu/echo/src/echo.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// Options for the echo command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)] // gvnix: Eq/PartialEq for the parse unit tests
pub struct Options {
    /// Whether the output should have a trailing newline.
    ///
    /// True by default. `-n` disables it.
    pub trailing_newline: bool,

    /// Whether given string literals should be parsed for
    /// escape characters.
    ///
    /// False by default, can be enabled with `-e`.
    pub escape: bool,
}

// upstream: src/uu/echo/src/echo.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
impl Default for Options {
    fn default() -> Self {
        Self {
            trailing_newline: true,
            escape: false,
        }
    }
}

// upstream: src/uu/echo/src/echo.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// Checks if an argument is a valid echo flag, and if
/// it is records the changes in [`Options`].
pub fn is_flag(arg: &OsStr, options: &mut Options) -> bool {
    let arg = arg.as_encoded_bytes();

    if arg.first() != Some(&b'-') || arg == b"-" {
        // Argument doesn't start with '-' or is '-' => not a flag.
        return false;
    }

    // We don't modify the given options until after
    // the loop because there is a chance the flag isn't
    // valid after all & shouldn't affect the options.
    let mut options_: Options = *options;

    // Skip the '-' when processing characters.
    for c in &arg[1..] {
        match c {
            b'e' => options_.escape = true,
            b'E' => options_.escape = false,
            b'n' => options_.trailing_newline = false,

            // If there is any character in an supposed flag
            // that is not a valid flag character, it is not
            // a flag.
            //
            // "-eeEnEe" => is a flag.
            // "-eeBne" => not a flag, short circuit at the B.
            _ => return false,
        }
    }

    // We are now sure that the argument is a
    // flag, and can apply the modified options.
    *options = options_;
    true
}

// upstream: src/uu/echo/src/echo.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// Processes command line arguments, separating flags from normal arguments.
///
/// # Returns
///
/// - Vector of non-flag arguments.
/// - [`Options`], describing how the arguments should be interpreted.
pub fn filter_flags(
    args: impl Iterator<Item = OsString>,
) -> (impl Iterator<Item = OsString>, Options) {
    let mut options = Options::default();
    let mut args = args.peekable();

    // Process arguments until first non-flag is found.
    while let Some(arg) = args.peek() {
        // We parse flags and aggregate the options in `options`.
        // First call to `is_flag` to return false will break the loop.
        if is_flag(arg, &mut options) {
            args.next();
        } else {
            // Not a flag. Can break out of flag-processing loop.
            break;
        }
    }

    // Return remaining non-flag arguments.
    (args, options)
}

// upstream: src/uu/echo/src/echo.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`filter_flags`,
// wrapped: the same scan on a `Vec` instead of an iterator)
pub fn filter_flags_vec(args: Vec<OsString>) -> (Vec<OsString>, Options) {
    let (rest, o) = filter_flags(args.into_iter());
    (rest.collect(), o)
}

// upstream: src/uu/echo/src/echo.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (the
// `POSIXLY_CORRECT` branch of `uumain`, adapted to a function returning the same
// `(args, options)` pair as `filter_flags`).
/// GNU's POSIX-compatible reading: with `POSIXLY_CORRECT` in the environment, "when echo's
/// first argument is not `-n` it outputs option-like arguments instead of treating them as
/// options" (GNU manual), and escapes are always enabled.
pub fn filter_flags_posix(args: Vec<OsString>) -> (Vec<OsString>, Options) {
    let mut it = args.into_iter().peekable();
    if it.peek().is_some_and(|arg| arg == "-n") {
        // `-n` is recognised; any further leading cluster is read as usual, but the
        // options themselves do not apply: escapes stay on.
        let (rest, _) = filter_flags(it);
        (
            rest.collect(),
            Options {
                trailing_newline: false,
                escape: true,
            },
        )
    } else {
        (
            it.collect(),
            Options {
                trailing_newline: true,
                escape: true,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    fn scan(v: &[&str]) -> (Vec<OsString>, Options) {
        let (rest, o) = filter_flags(os(v).into_iter());
        (rest.collect(), o)
    }

    /// The `posixly_correct::*` upstream tests, against the pure scan.
    #[test]
    fn posixly_correct_reads_only_n() {
        // first argument is not `-n` => everything is data, escapes on
        for arg in [
            "--help",
            "--version",
            "-E -n 'foo'",
            "-nE 'foo'",
            "-ne",
            "x",
        ] {
            let (rest, o) = filter_flags_posix(vec![OsString::from(arg)]);
            assert_eq!(rest, vec![OsString::from(arg)], "{arg}");
            assert!(o.escape && o.trailing_newline, "{arg}");
        }
        let (rest, o) = filter_flags_posix(os(&["-n", "foo"]));
        assert_eq!(rest, os(&["foo"]));
        assert!(!o.trailing_newline && o.escape);
        // `-E` is ignored, escapes still apply
        let (rest, o) = filter_flags_posix(os(&["-n", "-E", r"foo\cbar"]));
        assert_eq!(rest, os(&[r"foo\cbar"]));
        assert!(!o.trailing_newline && o.escape);
        let (rest, o) = filter_flags_posix(os(&["foo\\n"]));
        assert_eq!(rest, os(&[r"foo\n"]));
        assert!(o.escape && o.trailing_newline);
    }

    // upstream: tests/by-util/test_echo.rs (`test_hyphen_value`, `test_multiple_hyphen_values`,
    // `test_flag_like_arguments_which_are_no_flags`): the pure part, tested directly.
    #[test]
    fn flag_clusters_and_non_flags() {
        assert_eq!(
            scan(&["-n"]).1,
            Options {
                trailing_newline: false,
                escape: false
            }
        );
        assert!(scan(&["-ne"]).1.escape);
        assert!(!scan(&["-ne"]).1.trailing_newline);
        assert!(!scan(&["-neE"]).1.escape);
        assert!(scan(&["-eeEnEe"]).1.escape);
        assert!(!scan(&["-eeEnEe"]).1.trailing_newline);
        // an unknown character makes the whole argument data, and stops the scan
        assert_eq!(scan(&["-ex", "foo"]).0, os(&["-ex", "foo"]));
        assert_eq!(scan(&["-ex", "foo"]).1, Options::default());
        assert_eq!(scan(&["-e", "-x", "foo"]).0, os(&["-x", "foo"]));
        assert!(scan(&["-e", "-x", "foo"]).1.escape);
        // the scan stops at the first non-flag
        assert_eq!(scan(&["a", "-e", "b"]).0, os(&["a", "-e", "b"]));
        assert_eq!(scan(&["--"]).0, os(&["--"]));
        assert_eq!(scan(&["--", "a"]).0, os(&["--", "a"]));
        assert_eq!(scan(&["-"]).0, os(&["-"]));
        assert_eq!(scan(&["--help", "--help"]).0, os(&["--help", "--help"]));
        assert_eq!(scan(&["-0"]).0, os(&["-0"]));
        assert_eq!(scan(&["-n", "-", "--"]).0, os(&["-", "--"]));
        assert_eq!(scan(&["-n", "--", "-efjkow"]).0, os(&["--", "-efjkow"]));
    }

    #[test]
    fn repeats_are_cumulative() {
        assert!(!scan(&["-n", "-n", "y"]).1.trailing_newline);
        assert!(!scan(&["-e", "-E", "x"]).1.escape);
        assert!(scan(&["-E", "-e", "x"]).1.escape);
        assert!(!scan(&["-E", "-e", "-n", "x"]).1.trailing_newline);
    }
}
