//! G12 review round 1 (2026-12-07), the "put the non-UTF-8 operand message cases
//! back" nit: the golden edge suite cannot carry them, because a golden `Job.argv` is
//! UTF-8 text and `--record-from-gnu` cannot pass invalid bytes through the reference
//! container (its argv is shell text). Same channel as `applets/expr`'s
//! `tests/g12_review.rs`: pass the bytes as `OsString`s — the channel for non-UTF-8
//! operands on an applet branch, as in `tests/uutils.rs`'s `os_str_from_bytes`.
//!
//! Each expectation below was measured against GNU 9.4 under `LC_ALL=C.UTF-8`
//! (`env test $'\xff' …`), and the port answers byte for byte the same:
//!
//! | invocation         | GNU 9.4                                        |
//! |--------------------|------------------------------------------------|
//! | `\xff = \xff`      | exit 0 (operands compare as bytes)             |
//! | `1 -eq \xff`       | exit 2, `invalid integer ‘\377’`            |
//! | `-t \xff`          | exit 2, `invalid integer ‘\377’`            |
//! | `a b \xff`         | exit 2, `‘b’: binary operator expected`     |
//! | `\xff -nt b`       | exit 1 (the file test is false, not an error)  |
//! | `( \xff )`         | exit 0 (a one-word string is true)             |
//!
//! The rule GNU's `quote()` implements (and the port's `quote_name` reproduces): an
//! invalid byte is quoted as its octal escape `\377` inside the locale's quotes.

#![cfg(unix)]

use gvnix_test::new_ucmd;

/// The bytes as one `OsString` (uucore's helper shape, `tests/uutils.rs`).
fn bytes(s: &[u8]) -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(s.to_vec())
}

/// `test <args>` with the image's UTF-8 locale, as GNU was measured under.
fn test(args: &[&[u8]]) -> gvnix_test::util::CmdResult {
    let mut cmd = new_ucmd!();
    let os_args: Vec<std::ffi::OsString> = args.iter().map(|a| bytes(a)).collect();
    cmd.env("LC_ALL", "C.UTF-8").args(&os_args);
    cmd.run()
}

/// Operands compare as bytes: an invalid byte equals itself, so this is true.
#[test]
fn invalid_byte_operands_compare_as_bytes() {
    let r = test(&[b"\xff", b"=", b"\xff"]);
    r.code_is(0);
    r.stdout_is_bytes(b"");
    r.stderr_is_bytes(b"");
}

/// `find_int` rejects the operand, and `quote()` escapes the invalid byte as `\377`
/// inside the locale quotes — GNU: `test: invalid integer ‘\377’`, exit 2.
#[test]
fn invalid_integer_message_quotes_the_byte_as_octal() {
    let r = test(&[b"1", b"-eq", b"\xff"]);
    r.code_is(2);
    r.stderr_is_bytes("test: invalid integer ‘\\377’\n".as_bytes());
}

/// The same validation and the same quoting on the `-t` operand.
#[test]
fn invalid_fd_message_quotes_the_byte_as_octal() {
    let r = test(&[b"-t", b"\xff"]);
    r.code_is(2);
    r.stderr_is_bytes("test: invalid integer ‘\\377’\n".as_bytes());
}

/// A message that quotes another operand stays on valid bytes: the walk stops at `b`.
#[test]
fn binary_operator_message_quotes_the_word_before_the_invalid_byte() {
    let r = test(&[b"a", b"b", b"\xff"]);
    r.code_is(2);
    r.stderr_is_bytes("test: ‘b’: binary operator expected\n".as_bytes());
}

/// A file test on an invalid-byte operand is the false answer, not an error.
#[test]
fn file_test_on_invalid_byte_operand_is_false() {
    let r = test(&[b"\xff", b"-nt", b"b"]);
    r.code_is(1);
    r.stderr_is_bytes(b"");
}

/// A parenthesised one-word expression is true whatever the bytes are.
#[test]
fn parenthesised_invalid_byte_operand_is_true() {
    let r = test(&[b"(", b"\xff", b")"]);
    r.code_is(0);
    r.stderr_is_bytes(b"");
}

/// S3 (G12 round 1), pinned: `-t` for a descriptor other than 0 and 1 is always false
/// in gvnix (the core has no hook to ask about fds yet — NOTES.md's LIMITATIONS),
/// while GNU answers `isatty(fd)`. Under a captured-stdout run — how every test here
/// and the golden suite runs — both answer false, which is what this pins; the
/// divergence is only observable on a real tty descriptor, and it is recorded, not
/// hidden.
#[test]
fn t_fd_above_one_is_always_false() {
    let r = test(&[b"-t", b"2"]);
    r.code_is(1);
    r.stderr_is_bytes(b"");
}
