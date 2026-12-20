// upstream: vendor/uutils-coreutils/tests/by-util/test_tac.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils/coreutils (08 §4 step 9.2). Every test of the upstream
//! file is ported here with its name and body unchanged except for the imports (`uutests` →
//! `gvnix_test`) — except the nine that test `-r`, which is step 2's and is refused here
//! (see `applets/tac/UPSTREAM.md`, "Excluded upstream tests"), and
//! `test_failed_write_is_reported`, whose message is uutils' own rather than the pinned
//! GNU's (said so at the test).
//!
//! Run with `cargo xtask uutils-tests tac`.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore axxbxx bxxaxx axxx axxxx xxaxx xxax xxxxa axyz zyax zyxa bbaaa aaabc
// spell-checker:ignore bcdddd cddddaaabc xyzabc abcxyzabc nbbaaa EISDIR SIGBUS mmap

#[cfg(unix)]
use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;
use gvnix_test::util::TestScenario;
use gvnix_test::util_name;

#[test]
#[cfg(target_os = "linux")]
fn test_tac_non_utf8_paths() {
    use std::os::unix::ffi::OsStringExt;
    let (at, mut ucmd) = at_and_ucmd!();

    let filename = std::ffi::OsString::from_vec(vec![0xFF, 0xFE]);
    std::fs::write(at.plus(&filename), b"line1\nline2\nline3\n").unwrap();

    ucmd.arg(&filename)
        .succeeds()
        .stdout_is("line3\nline2\nline1\n");
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_stdin_default() {
    new_ucmd!()
        .pipe_in("100\n200\n300\n400\n500")
        .succeeds()
        .stdout_is("500400\n300\n200\n100\n");
}

#[test]
fn test_stdin_non_newline_separator() {
    new_ucmd!()
        .args(&["-s", ":"])
        .pipe_in("100:200:300:400:500")
        .succeeds()
        .stdout_is("500400:300:200:100:");
}

#[test]
fn test_stdin_non_newline_separator_before() {
    new_ucmd!()
        .args(&["-b", "-s", ":"])
        .pipe_in("100:200:300:400:500")
        .succeeds()
        .stdout_is(":500:400:300:200100");
}

#[test]
fn test_single_default() {
    new_ucmd!()
        .arg("prime_per_line.txt")
        .succeeds()
        .stdout_is_fixture("prime_per_line.expected");
}

#[test]
fn test_single_non_newline_separator() {
    new_ucmd!()
        .args(&["-s", ":", "delimited_primes.txt"])
        .succeeds()
        .stdout_is_fixture("delimited_primes.expected");
}

#[test]
fn test_single_non_newline_separator_before() {
    new_ucmd!()
        .args(&["-b", "-s", ":", "delimited_primes.txt"])
        .succeeds()
        .stdout_is_fixture("delimited_primes_before.expected");
}

#[test]
fn test_invalid_input() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    #[cfg(not(windows))]
    let not_found_err = "failed to open 'b' for reading: No such file or directory";
    #[cfg(windows)]
    let not_found_err =
        "failed to open 'b' for reading: The system cannot find the file specified.";

    scene.ucmd().arg("b").fails().stderr_contains(not_found_err);

    at.mkdir("a");
    // [adapted] Upstream expects this system's EISDIR from read_to_end; gvnix answers GNU's
    // `Invalid argument` for a directory operand instead (job 338: GNU's `read` of a
    // directory answers EINVAL in its path, and gvnix prints the reference's wording).
    // On Windows, File::open on a directory fails with "Access is denied".
    #[cfg(not(windows))]
    let dir_err = "a: read error: Invalid argument";
    #[cfg(windows)]
    let dir_err = "failed to open 'a' for reading: Access is denied";

    scene.ucmd().arg("a").fails().stderr_contains(dir_err);
}

#[test]
fn test_no_line_separators() {
    new_ucmd!().pipe_in("a").succeeds().stdout_is("a");
}

#[test]
fn test_before_trailing_separator_no_leading_separator() {
    new_ucmd!()
        .arg("-b")
        .pipe_in("a\nb\n")
        .succeeds()
        .stdout_is("\n\nba");
}

#[test]
fn test_before_trailing_separator_and_leading_separator() {
    new_ucmd!()
        .arg("-b")
        .pipe_in("\na\nb\n")
        .succeeds()
        .stdout_is("\n\nb\na");
}

#[test]
fn test_before_leading_separator_no_trailing_separator() {
    new_ucmd!()
        .arg("-b")
        .pipe_in("\na\nb")
        .succeeds()
        .stdout_is("\nb\na");
}

#[test]
fn test_before_no_separator() {
    new_ucmd!()
        .arg("-b")
        .pipe_in("ab")
        .succeeds()
        .stdout_is("ab");
}

#[test]
fn test_before_empty_file() {
    new_ucmd!().arg("-b").pipe_in("").succeeds().no_output();
}

#[test]
fn test_multi_char_separator() {
    new_ucmd!()
        .args(&["-s", "xx"])
        .pipe_in("axxbxx")
        .succeeds()
        .stdout_is("bxxaxx");
}

#[test]
// FIXME: See https://github.com/uutils/coreutils/issues/4204
#[cfg(not(windows))]
fn test_multi_char_separator_overlap() {
    // The right-most pair of "x" characters in the input is treated as
    // the only line separator. That is, "axxx" is interpreted as having
    // one line comprising the string "ax" followed by the line
    // separator "xx".
    new_ucmd!()
        .args(&["-s", "xx"])
        .pipe_in("axxx")
        .succeeds()
        .stdout_is("axxx");

    // Each non-overlapping pair of "x" characters in the input is
    // treated as a line separator. That is, "axxxx" is interpreted as
    // having two lines:
    //
    // * the second line is the empty string "" followed by the line
    //   separator "xx",
    // * the first line is the string "a" followed by the line separator
    //   "xx".
    //
    // The lines are printed in reverse, resulting in "xx" followed by
    // "axx".
    new_ucmd!()
        .args(&["-s", "xx"])
        .pipe_in("axxxx")
        .succeeds()
        .stdout_is("xxaxx");
}

#[test]
fn test_multi_char_separator_overlap_before() {
    // With the "-b" option, the line separator is assumed to be at the
    // beginning of the line. In this case, That is, "axxx" is
    // interpreted as having two lines:
    //
    // * the second line is the empty string "" preceded by the line
    //   separator "xx",
    // * the first line is the string "ax" preceded by no line
    //   separator, since there are no more characters preceding it.
    //
    // The lines are printed in reverse, resulting in "xx" followed by
    // "ax".
    new_ucmd!()
        .args(&["-b", "-s", "xx"])
        .pipe_in("axxx")
        .succeeds()
        .stdout_is("xxax");

    // With the "-b" option, the line separator is assumed to be at the
    // beginning of the line. Each non-overlapping pair of "x" characters
    // in the input is treated as a line separator. That is, "axxxx" is
    // interpreted as having three lines:
    //
    // * the third line is the empty string "" preceded by the line
    //   separator "xx" (the last two "x" characters in the input
    //   string),
    // * the second line is the empty string "" preceded by the line
    //   separator "xx" (the first two "x" characters in the input
    //   string),
    // * the first line is the string "a" preceded by no line separator,
    //   since there are no more characters preceding it.
    //
    // The lines are printed in reverse, resulting in "xx" followed by
    // "xx" followed by "a".
    new_ucmd!()
        .args(&["-b", "-s", "xx"])
        .pipe_in("axxxx")
        .succeeds()
        .stdout_is("xxxxa");
}

#[test]
fn test_null_separator() {
    new_ucmd!()
        .args(&["-s", ""])
        .pipe_in("a\0b\0")
        .succeeds()
        .stdout_is("b\0a\0");
}

#[test]
#[cfg(unix)]
fn test_non_utf8_separator() {
    use std::os::unix::ffi::OsStringExt;
    new_ucmd!()
        .arg("-s")
        .arg(std::ffi::OsString::from_vec(b"\xe9".to_vec()))
        .pipe_in(b"1\xe92".to_vec())
        .succeeds()
        .no_stderr()
        .stdout_is_bytes(b"21\xe9");
}

#[cfg(target_os = "linux")]
#[test]
fn test_failed_write_is_reported() {
    // Ported with the reference's message, not upstream's: GNU 9.4 reports a failed write
    // through gnulib's `fwrite_error`, which prints `tac: write error: <errno text>`;
    // upstream's own wording ("failed to write to stdout") is not what the pinned reference
    // prints (UPSTREAM.md, "Deviations from upstream that the reference forced").
    new_ucmd!()
        .pipe_in("hello")
        .set_stdout(std::fs::File::create("/dev/full").unwrap())
        .fails()
        .stderr_is("tac: write error: No space left on device\n");
}

#[cfg(unix)]
#[test]
fn test_stdin_bad_tmpdir_fallback() {
    // When TMPDIR is invalid, tac falls back to reading stdin directly into memory
    new_ucmd!()
        .env("TMPDIR", "/nonexistent/dir")
        .arg("-")
        .pipe_in("a\nb\nc\n")
        .succeeds()
        .stdout_is("c\nb\na\n");
}

/// Regression test for <https://github.com/uutils/coreutils/issues/9748>.
///
/// `tac` used to mmap regular files, so truncating a file mid-read raised
/// SIGBUS and killed the process. It now reads files into memory up front, so a
/// concurrent truncation can no longer crash it. The assertion only checks that
/// no signal killed `tac`, so it is stable regardless of how the race lands.
#[test]
#[cfg(unix)]
fn test_tac_file_truncated_during_read_does_not_crash() {
    use std::fs::OpenOptions;
    use std::time::Duration;

    let (at, mut ucmd) = at_and_ucmd!();

    // A large sparse file, so the read overlaps with the truncation below.
    // `set_len` keeps it sparse, so creation stays cheap.
    let name = "input";
    at.make_file(name).set_len(64 * 1024 * 1024).unwrap();

    let child = ucmd.arg(name).run_no_wait();

    // Give tac a moment to start reading, then truncate the file out from
    // under it.
    std::thread::sleep(Duration::from_millis(2));
    OpenOptions::new()
        .write(true)
        .open(at.plus(name))
        .unwrap()
        .set_len(0)
        .unwrap();

    let result = child.wait().unwrap();
    assert!(
        result.signal().is_none(),
        "tac was killed by signal {:?} (SIGBUS regression, see #9748)",
        result.signal()
    );
}

/// Companion to the test above for the `tac < file` path. `tac` used to mmap the
/// raw stdin fd, exposing a redirected file to the same SIGBUS-on-truncation
/// race; it now copies stdin to an unlinked temp file before mapping.
#[test]
#[cfg(unix)]
fn test_tac_stdin_redirected_file_truncated_during_read_does_not_crash() {
    use std::fs::{File, OpenOptions};
    use std::time::Duration;

    let (at, mut ucmd) = at_and_ucmd!();

    // A large sparse file, so the read overlaps with the truncation below.
    let name = "input";
    at.make_file(name).set_len(64 * 1024 * 1024).unwrap();

    // Redirect the regular file in as stdin (`tac < input`).
    let child = ucmd
        .set_stdin(File::open(at.plus(name)).unwrap())
        .run_no_wait();

    // Give tac a moment to start reading, then truncate the file out from
    // under it.
    std::thread::sleep(Duration::from_millis(2));
    OpenOptions::new()
        .write(true)
        .open(at.plus(name))
        .unwrap()
        .set_len(0)
        .unwrap();

    let result = child.wait().unwrap();
    assert!(
        result.signal().is_none(),
        "tac was killed by signal {:?} (SIGBUS regression, see #9748)",
        result.signal()
    );
}
