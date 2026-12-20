//! G12 review round 1, finding 1: invalid UTF-8 operands in the back-reference
//! fallback (`engine.rs::fancy_match`), a UTF-8 codeset.
//!
//! The golden edge suite cannot carry these operands: a golden `Job.argv` is UTF-8
//! text, and `--record-from-gnu` cannot pass invalid bytes through the reference
//! container (its argv is shell text). So each expectation here was measured by a
//! bounded `sh -c` run of GNU 9.4 expr in the reference container that built the
//! bytes with `printf` octal escapes under `LC_ALL=C.UTF-8`, e.g.
//!
//! ```sh
//! a=$(printf "\377\377"); p=$(printf "\134\50\377\134\51\134\61"); expr "$a" : "$p"
//! ```
//!
//! and these tests pass the same bytes as `OsString`s — the channel for
//! non-UTF-8 operands on an applet branch, as in `tests/uutils.rs`'s
//! `os_str_from_bytes`. GNU's answers (all `LC_ALL=C.UTF-8`):
//!
//! | subject    | pattern      | GNU 9.4                    |
//! |------------|--------------|----------------------------|
//! | `\xff\xff` | `\(\xff\)\1` | `\xff`, exit 0             |
//! | `a\xffa`   | `\(a\).\1`   | empty line, exit 1         |
//! | `\xff`     | `[^a]`       | `0`, exit 1                |
//! | `\xff`     | `\([^a]\)\1` | empty line, exit 1         |
//! | `\xff`     | `\([^a-z]\)\1` | empty line, exit 1       |
//! | `\xfe\xfe` | `\(\xff\)\1` | empty line, exit 1         |
//! | `\xffa`    | `\(\xffa\)`  | `\xffa`, exit 0            |
//!
//! The rules: an invalid byte in the pattern matches only that same byte in the
//! subject; `.` and negated brackets never match an invalid byte; a captured group
//! prints the original bytes. The unit tests in `engine.rs`
//! (`fallback_invalid_bytes_match_only_themselves`) cover each rule at the engine
//! level; these tests drive the same applet through its argv.

#![cfg(unix)]

use gvnix_test::new_ucmd;

/// The bytes as one `OsString` (uucore's helper shape, `tests/uutils.rs`).
fn bytes(s: &[u8]) -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(s.to_vec())
}

/// `expr <subject> : <pattern>` under the image's UTF-8 locale.
fn expr(subject: &[u8], pattern: &[u8]) -> gvnix_test::util::CmdResult {
    let mut cmd = new_ucmd!();
    cmd.env("LC_ALL", "C.UTF-8")
        .args(&[bytes(subject), bytes(b":"), bytes(pattern)]);
    cmd.run()
}

/// A literal invalid byte in the pattern matches only that byte.
/// GNU: `\xff\xff : '\(\xff\)\1'` prints `\xff`, exit 0.
#[test]
fn backref_invalid_byte_matches_itself() {
    let r = expr(b"\xff\xff", b"\\(\xff\\)\\1");
    r.code_is(0);
    r.stdout_is_bytes(b"\xff\n");
}

/// `.` does not match an invalid byte, so the back-reference cannot complete.
/// GNU: `a\xffa : '\(a\).\1'` prints an empty line, exit 1.
#[test]
fn backref_dot_skips_invalid_byte() {
    let r = expr(b"a\xffa", b"\\(a\\)\\.\\1");
    r.code_is(1);
    r.stdout_is_bytes(b"\n");
}

/// A negated class does not match an invalid byte (core engine, no back-reference).
/// GNU: `\xff : '[^a]'` prints `0`, exit 1.
#[test]
fn neg_class_skips_invalid_byte() {
    let r = expr(b"\xff", b"[^a]");
    r.code_is(1);
    r.stdout_is_bytes(b"0\n");
}

/// The same rule in the back-reference fallback: the group cannot match an invalid
/// byte, so the back-reference has nothing to repeat.
/// GNU: `\xff : '\([^a]\)\1'` prints an empty line, exit 1.
#[test]
fn backref_neg_class_skips_invalid_byte() {
    let r = expr(b"\xff", b"\\([^a]\\)\\1");
    r.code_is(1);
    r.stdout_is_bytes(b"\n");
}

/// GNU: `\xff : '\([^a-z]\)\1'` prints an empty line, exit 1.
#[test]
fn backref_neg_range_skips_invalid_byte() {
    let r = expr(b"\xff", b"\\([^a-z]\\)\\1");
    r.code_is(1);
    r.stdout_is_bytes(b"\n");
}

/// The invalid byte must be the *same* byte: `\xfe\xfe` does not satisfy `\(\xff\)\1`.
/// GNU: `\xfe\xfe : '\(\xff\)\1'` prints an empty line, exit 1.
#[test]
fn backref_invalid_byte_only_matches_itself_not_others() {
    let r = expr(b"\xfe\xfe", b"\\(\xff\\)\\1");
    r.code_is(1);
    r.stdout_is_bytes(b"\n");
}

/// A captured group prints the original bytes, not U+FFFD.
/// GNU: `\xffa : '\(\xffa\)'` prints `\xffa`, exit 0.
#[test]
fn backref_capture_prints_original_bytes() {
    let r = expr(b"\xffa", b"\\(\xffa\\)");
    r.code_is(0);
    r.stdout_is_bytes(b"\xffa\n");
}

/// G12 review round 2, finding 2: `.*` after a back-reference stops before an
/// invalid byte instead of failing the match. `expr`'s `:` prints the first
/// parenthesised group (`\(a\)` prints `a`), the match is anchored at the
/// start only, and the match need not reach the end: GNU's `.` never matches
/// an invalid byte, but `.*` may stop where the invalid byte begins.
///
/// Each expectation was recorded by hand from a bounded `sh -c printf` run of
/// GNU 9.4 in the reference container under `LC_ALL=C.UTF-8`, as in round 1:
///
/// ```sh
/// a=$(printf "aa\377"); p=$(printf "\134\50a\134\51\134\61.*"); expr "$a" : "$p"
/// ```
///
/// | args (bytes)               | GNU 9.4    |
/// |----------------------------|------------|
/// | `aa\xff` `:` `\(a\)\1.*`      | `a`, exit 0 |
/// | `aa\xffb` `:` `\(a\)\1.*`     | `a`, exit 0 |
/// | `aa\xff` `:` `\(a\)\1\(.*\)`  | `a`, exit 0 |
/// | `aa\xff` `:` `\(a*\)\1\(.*\)` | `a`, exit 0 |
/// | `aa\xff` `:` `\(a*\)\1`       | `a`, exit 0 |
/// | `a\xff` `:` `\(a\).*`         | `a`, exit 0 |
///
/// The last row has no back-reference (the core engine, not the fallback);
/// it is here so the rule is pinned in both places. The engine-level unit
/// tests are `fallback_dot_star_after_backref_stops_before_invalid_byte` in
/// `engine.rs`.
#[test]
fn backref_dot_star_stops_before_invalid_byte() {
    // `aa\xff : '\(a\)\1.*'` is `a`, exit 0.
    let r = expr(b"aa\xff", b"\\(a\\)\\1.*");
    r.code_is(0);
    r.stdout_is_bytes(b"a\n");
    // `aa\xffb : '\(a\)\1.*'` is `a`, exit 0.
    let r = expr(b"aa\xffb", b"\\(a\\)\\1.*");
    r.code_is(0);
    r.stdout_is_bytes(b"a\n");
    // `aa\xff : '\(a\)\1\(.*\)'` is `a`, exit 0.
    let r = expr(b"aa\xff", b"\\(a\\)\\1\\(.*\\)");
    r.code_is(0);
    r.stdout_is_bytes(b"a\n");
    // `aa\xff : '\(a*\)\1\(.*\)'` is `a`, exit 0.
    let r = expr(b"aa\xff", b"\\(a*\\)\\1\\(.*\\)");
    r.code_is(0);
    r.stdout_is_bytes(b"a\n");
    // `aa\xff : '\(a*\)\1'` (no `.*`) is `a`, exit 0.
    let r = expr(b"aa\xff", b"\\(a*\\)\\1");
    r.code_is(0);
    r.stdout_is_bytes(b"a\n");
    // `a\xff : '\(a\).*'` (no back-reference: the core engine) is `a`, exit 0.
    let r = expr(b"a\xff", b"\\(a\\).*");
    r.code_is(0);
    r.stdout_is_bytes(b"a\n");
}
