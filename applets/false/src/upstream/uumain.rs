// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// upstream: src/uu/false/src/false.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`, the
// whole of its decision; `uu_app` is adapted in `src/args.rs`).

use crate::args::Display;
use gvnix_applet_api::prelude::*;

/// The one decision upstream's `uumain` makes before it prints anything: when there is exactly
/// one argument and it is spelled `--help` or `--version`, print that text; for every other
/// argument vector, do nothing at all (GNU: `[ignored command line arguments]`).
///
/// upstream: the same `let (Some(flag), None) = (args.nth(1), args.next())` — exactly one
/// argument, upstream skipping the binary name, which `ParseCtx::args` has already done (04
/// §8) — and the same two exact string comparisons (GNU: `argc == 2 && STREQ (argv[1],
/// "--help")`). No abbreviation, no short option: spec card §7, measured.
/// gvnix: returns the request instead of printing it, so the caller can write through `StageIo`
/// and return the applet's own status (08 §1.1 approach 2). Upstream's `return 1` for the
/// no-request case and its `1` after printing are the same number for us, and they live in
/// `run::FAILURE` — which is why this function has no status to report and `true`'s copy of it
/// is otherwise identical.
/// gvnix: the comparison is on `as_encoded_bytes`, so a word that is not UTF-8 is simply not a
/// match; upstream compares `OsString`s.
/// gvnix: upstream's write-failure path (`show_error!`, `strip_errno`) is not copied — a gvnix
/// stage does not own its stdout, and the reference's status does not depend on the write
/// anyway (NOTES.md, "Known differences from GNU").
pub fn request(args: &[OsString]) -> Option<Display> {
    let [only] = args else { return None };
    let flag = only.as_encoded_bytes();
    if flag == crate::args::HELP_OPT.as_bytes() {
        Some(Display::Help)
    } else if flag == crate::args::VERSION_OPT.as_bytes() {
        Some(Display::Version)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    /// The two vectors upstream answers, and nothing else (spec card §2).
    #[test]
    fn only_a_lone_help_or_version_is_a_request() {
        assert_eq!(request(&os(&["--help"])), Some(Display::Help));
        assert_eq!(request(&os(&["--version"])), Some(Display::Version));
        for args in [
            vec![],
            vec!["--help", "--version"],
            vec!["--version", "--help"],
            vec!["--help", "--help"],
            vec!["--help", "x"],
            vec!["x", "--help"],
            vec!["--vers"],
            vec!["-h"],
            vec!["-V"],
            vec!["--"],
            vec![""],
            vec!["--HELP"],
            vec![" --help"],
            vec!["--help "],
            vec!["test"], // upstream's test_extra_args uses the word `test`
        ] {
            assert_eq!(request(&os(&args)), None, "{args:?}");
        }
    }
}
