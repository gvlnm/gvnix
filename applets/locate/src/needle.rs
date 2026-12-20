//! What a pattern means, and how a path is tested against it
//! (`plocate-1.1.19/plocate.cpp:941-972` for the choice, `needle.cpp:15-42` for the test).
//!
//! plocate picks one of three matchers per pattern: a regex when `-r`/`--regex` was given;
//! otherwise a glob when the pattern holds a wildcard, which `fnmatch` matches against the
//! whole path; otherwise a plain substring, `strstr`. `-i` with no wildcard is the third
//! case turned into the second, by wrapping the pattern in `*…*` and matching it folded,
//! because plocate found `strcasestr` unreliable in a locale (`plocate.cpp:961-966`).
//!
//! The rules are byte rules: `read_unigram` (`parse_trigrams.cpp:84-125`) walks the pattern
//! a byte at a time, `\` quoting the next byte and `[…]` running to its `]`, and a pattern
//! that runs out inside a `\` or a `[` is "premature". Only the glob's own matching, and the
//! regex engine's, look at characters in a UTF-8 locale (§7.5).

use gvnix_applet_api::gnu::posix_regex::{Dialect, PosixOptions, PosixRegex};
use gvnix_applet_api::prelude::*;

use crate::args::{LocateArgs, Regex};
use crate::glob::Glob;

/// One pattern, in the form plocate's `Needle` holds it.
#[derive(Debug)]
pub enum Needle {
    /// `STRSTR`: the unescaped bytes, somewhere in the haystack.
    Sub(Vec<u8>),
    /// `GLOB`: anchored to the whole haystack, folded by `-i`.
    Glob(Glob),
    /// `REGEX`: an unanchored search.
    Regex(PosixRegex),
}

impl Needle {
    /// `matches(needle, haystack)` (`needle.cpp:15-25`). `buf` is the caller's scratch for
    /// the glob's reading of the haystack — one buffer for the whole scan, not one per row
    /// (`src/glob.rs`). The substring and regex matchers do not use it.
    pub fn matches(&self, haystack: &[u8], buf: &mut Vec<u32>) -> bool {
        match self {
            // `strstr(h, "")` is non-null: an empty pattern matches every row.
            Needle::Sub(n) => n.is_empty() || contains(haystack, n),
            Needle::Glob(g) => g.matches(haystack, buf),
            Needle::Regex(r) => r.is_match(haystack),
        }
    }

    /// §2's choice of matcher, for one pattern.
    pub fn build(pattern: &[u8], a: &LocateArgs) -> Result<Needle, UsageError> {
        let utf8 = true; // the reference image's locale is C.UTF-8, as gvnix's is
        if a.regex != Regex::None {
            let dialect = match a.regex {
                Regex::Basic => Dialect::Basic,
                Regex::Extended => Dialect::Extended,
                // Unreachable for a call from `run`, which guards on it; a typed refusal is
                // what `cargo xtask gate`'s lint asks for in place of an assertion.
                Regex::None => return Err(UsageError::new("locate: no regexp dialect requested")),
            };
            let o = PosixOptions {
                dialect,
                icase: a.ignore_case,
                utf8,
                ..Default::default()
            };
            return PosixRegex::new(pattern, &o)
                .map(Needle::Regex)
                .map_err(|e| {
                    // `compile_regex`'s own words (`needle.cpp:44-57`), exit 1.
                    UsageError::raw(
                        format!(
                            "Error when compiling regex '{}': {}\n",
                            String::from_utf8_lossy(pattern), // lint: allow(lossy) message only
                            e
                        ),
                        1,
                    )
                });
        }
        if has_wildcard(pattern) {
            return Ok(Needle::Glob(Glob::new(pattern, a.ignore_case, utf8)));
        }
        if a.ignore_case {
            let mut wrapped = Vec::with_capacity(pattern.len() + 2);
            wrapped.push(b'*');
            wrapped.extend_from_slice(pattern);
            wrapped.push(b'*');
            return Ok(Needle::Glob(Glob::new(&wrapped, true, utf8)));
        }
        Ok(Needle::Sub(unescape(pattern)?))
    }
}

/// `read_unigram`'s answer for one position: the byte a pattern step stands for (a wildcard
/// and a premature end are their own answers) and how many bytes it read.
enum Uni {
    Byte(u8),
    Wildcard,
    Premature,
}

fn read_unigram(s: &[u8], start: usize) -> (Uni, usize) {
    let Some(&c) = s.get(start) else {
        return (Uni::Premature, 0);
    };
    if c == b'\\' {
        return match s.get(start + 1) {
            Some(&n) => (Uni::Byte(n), 2),
            None => (Uni::Premature, 1),
        };
    }
    if c == b'*' || c == b'?' {
        return (Uni::Wildcard, 1);
    }
    if c == b'[' {
        // The class runs to its `]`; a `]` first, right after `[` or `!`, is a member.
        let mut len = 1usize;
        if start + len >= s.len() {
            return (Uni::Premature, len);
        }
        if s[start + len] == b'!' {
            len += 1;
        }
        if start + len >= s.len() {
            return (Uni::Premature, len);
        }
        if s[start + len] == b']' {
            len += 1;
        }
        loop {
            if start + len >= s.len() {
                return (Uni::Premature, len);
            }
            if s[start + len] == b']' {
                return (Uni::Wildcard, len + 1);
            }
            len += 1;
        }
    }
    (Uni::Byte(c), 1)
}

/// §2: does the pattern hold a wildcard? A premature end is not one, and does not stop the
/// scan (`plocate.cpp:948-954`).
fn has_wildcard(s: &[u8]) -> bool {
    let mut i = 0;
    while i < s.len() {
        let (u, len) = read_unigram(s, i);
        if matches!(u, Uni::Wildcard) {
            return true;
        }
        i += len.max(1);
    }
    false
}

/// `unescape_glob_to_plain_string` (`needle.cpp:29-42`): the pattern without its glob
/// quoting, and plocate's own complaint when it runs out.
fn unescape(s: &[u8]) -> Result<Vec<u8>, UsageError> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let (u, len) = read_unigram(s, i);
        match u {
            Uni::Byte(c) => out.push(c),
            // `assert(ch != WILDCARD_UNIGRAM)`: unreachable, the caller found no wildcard.
            Uni::Wildcard => {}
            Uni::Premature => {
                return Err(UsageError::raw(
                    format!(
                        "Pattern '{}' ended prematurely\n",
                        String::from_utf8_lossy(s), // lint: allow(lossy) message only
                    ),
                    1,
                ));
            }
        }
        i += len.max(1);
    }
    Ok(out)
}

/// `memmem`: is `n` somewhere in `h`?
fn contains(h: &[u8], n: &[u8]) -> bool {
    // `strstr(h, "")` is non-null: an empty needle is found everywhere.
    if n.is_empty() {
        return true;
    }
    if n.len() > h.len() {
        return false;
    }
    let first = n[0];
    let mut i = 0;
    while i + n.len() <= h.len() {
        if h[i] != first {
            i += 1;
            continue;
        }
        if &h[i..i + n.len()] == n {
            return true;
        }
        i += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The invocation `argv` plus `pattern` as the pattern word: what `parse` is handed is
    /// one command line, and the options are what these tests are about.
    fn a(argv: &[&str], pattern: &str) -> LocateArgs {
        let words: Vec<String> = argv
            .iter()
            .map(|s| s.to_string())
            .chain([pattern.to_string()])
            .collect();
        let c = ParseCtx {
            prog: "locate".into(),
            args: words.iter().map(OsString::from).collect(),
            ..ParseCtx::default()
        };
        let m = crate::args::command()
            .try_get_matches_from(c.args.clone())
            .unwrap();
        crate::args::parse(&m, &c).expect("parse")
    }

    fn m(argv: &[&str], pattern: &str, hay: &str) -> bool {
        let a = a(argv, pattern);
        let mut buf = Vec::new();
        Needle::build(pattern.as_bytes(), &a)
            .expect("a needle")
            .matches(hay.as_bytes(), &mut buf)
    }

    /// §2: no wildcard, so a substring of the path; `MAIN` finds nothing case-sensitively.
    #[test]
    fn substring() {
        assert!(m(&[], "main", "/work/t/src/main.rs"));
        assert!(m(&[], "src/main", "/work/t/src/main.rs"));
        assert!(!m(&[], "MAIN", "/work/t/src/main.rs"));
        assert!(!m(&[], "main", "/work/t/src/lib.rs"));
        assert!(m(&[], "", "/anything"), "strstr of an empty needle");
    }

    /// §2: `-i` without a wildcard is a folded `*…*` glob, and folds non-ASCII too (§7.4).
    #[test]
    fn folded_substring() {
        assert!(m(&["-i"], "MAIN", "/work/t/src/main.rs"));
        assert!(m(&["-i"], "main.rs", "/work/t/src/MAIN.RS"));
        assert!(m(&["-i"], "ÜNÏ", "/work/t/Ünï/fïlé"));
        assert!(m(&["-i"], "fïlé", "/work/t/ÜNÏ/FÏLÉ"));
    }

    /// §2 and §7.5: a wildcard makes it a glob, anchored to the whole path; `\*` is quoted.
    #[test]
    fn globs_and_escapes() {
        assert!(m(&[], "*.rs", "/work/t/src/main.rs"));
        assert!(!m(&[], "Docs/*", "/work/t/Docs/Readme.md"));
        assert!(!m(&[], "star*name", "/work/t/star*name")); // §7.5: a glob, so no match
        assert!(m(&[], "*star*name*", "/work/t/star*name"));
        assert!(m(&[], "\\*name", "/work/t/star*name")); // `\*` unescapes to a literal star
        assert!(m(&[], "*[[:upper:]]*", "/work/t/Docs"));
    }

    /// §2: `-r` is BRE and `--regex` ERE, both unanchored searches.
    #[test]
    fn regexes() {
        assert!(m(&["-r"], r"main\.rs$", "/work/t/src/main.rs"));
        assert!(!m(&["-r"], r"^main", "/work/t/src/main.rs"));
        assert!(m(&["--regex"], r"(lib|main)\.rs$", "/work/t/src/lib.rs"));
        assert!(m(&["-r"], "src", "/work/t/src/a"));
        assert!(m(&["-i", "-r"], "MAIN.RS$", "/work/t/src/main.rs"));
    }

    /// §7.1: plocate's compile complaint, exit 1.
    #[test]
    fn a_bad_regex_is_plocate_s_message() {
        let e = crate::args::LocateArgs::default();
        let a = LocateArgs {
            regex: Regex::Extended,
            ..e
        };
        let err = Needle::build(b"*", &a).expect_err("an invalid ERE");
        assert_eq!(err.code, Some(1));
        assert!(
            err.message.starts_with("Error when compiling regex '*': "),
            "{}",
            err.message
        );
    }

    #[test]
    fn a_trailing_escape_is_plocate_s_message() {
        let err = Needle::build(b"\\", &a(&[], "\\")).expect_err("premature");
        assert_eq!(err.message, "Pattern '\\' ended prematurely\n");
        assert_eq!(err.code, Some(1));
        // An unterminated bracket *is* premature, measured: `locate '[abc'` answers
        // "Pattern '[abc' ended prematurely" and exit 1, the same words as a trailing `\`.
        let err = Needle::build(b"[abc", &a(&[], "[abc")).expect_err("premature");
        assert_eq!(err.message, "Pattern '[abc' ended prematurely\n");
        assert_eq!(err.code, Some(1));
    }

    #[test]
    fn unigram_steps_match_plocate() {
        // `\` before `]` and a `]` first are members; `!` and `^` both negate.
        assert!(has_wildcard(b"[]]"));
        assert!(has_wildcard(b"[!]]"));
        assert!(!has_wildcard(b"[ab"));
        assert!(!has_wildcard(b"a\\*b"));
        assert!(has_wildcard(b"a?b"));
    }

    #[test]
    fn substring_search_is_byte_exact() {
        let hay = b"/work/t/\xff\x00x";
        assert!(contains(hay, b"\xff"));
        assert!(contains(hay, b"\xff\x00"));
        assert!(!contains(hay, b"\xfe"));
        assert!(contains(b"", b""));
    }
}
