// upstream: tests/by-util/test_md5sum.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), same test names, copied except
//! where a `// gvnix:` comment marks an adaptation. `cargo xtask uutils-tests md5sum`
//! checks that every upstream test is ported here or listed under "Excluded upstream
//! tests" in UPSTREAM.md; all thirty-nine are ported, none excluded.
//!
//! Three kinds of adaptation, all recorded in UPSTREAM.md:
//!
//! * **fixtures.** The vendored tree keeps `src/` and `tests/by-util/` but not
//!   `tests/fixtures/` (`vendor/UPSTREAM.md` "Contents kept"), and the six tests upstream
//!   generates with `test_digest! {md5}` read `input.txt`, `md5.expected` and
//!   `md5.checkfile` from it. Each ported test writes its own bytes and states the digest
//!   it expects; every digest in this file is the reference's, checked with
//!   `cargo xtask gnu-run md5sum -- <file>` over the same bytes.
//! * **platform gates.** `test_windows_path_separator_round_trip` and
//!   `test_check_invalid_utf8_reports_read_error` are `#[cfg(windows)]` upstream and stay
//!   so; the rest of the `*`, ` ` and `\n` name tests are `#[cfg_attr(windows, ignore)]`
//!   upstream and keep that attribute, so Linux runs them and the Windows build skips them.
//! * **GNU's wording.** Where upstream asserts a message of its own rather than the
//!   reference's, the port keeps the reference (08 §1: "When in doubt: GNU's output wins"),
//!   marked at the line. Three places here: upstream quotes a check-mode file name that
//!   contains a blank or a `*` (`' b': OK`), GNU prints it as the name itself (` b: OK`);
//!   upstream quotes an escaped name in check output (`'a'$'\n''b': OK`), GNU prints the
//!   escaped name (`\a\nb: OK`); and upstream warns "1 line is improperly formatted" for a
//!   `*`-prefixed name that GNU reads as a binary-mode marker without complaining.

// spell-checker:ignore checkfile, testf, ntestf, heic, inmd5
use gvnix_test::{at_and_ts, new_ucmd};

/// What upstream's `md5.expected` fixture holds: the digest of `hello, world`, the bytes
/// of `tests/fixtures/md5sum/input.txt` (`cargo xtask gnu-run md5sum -- input.txt`).
const INPUT: &str = "e4d7f1b4ed2e42d15898f4b27b019da4";
/// The digest of an empty file, which most of the `-c` tests list.
const EMPTY: &str = "d41d8cd98f00b204e9800998ecf8427e";
/// One digit changed in `EMPTY`: a line that is well formed and does not match.
const WRONG: &str = "d41d8cd98f00b204e9800998ecf8427f";
/// The digests of the names `test_check_md5sum` and its friends write (`a`, ` b`, `*c`,
/// `dd`, ` `, `c`, each `<name>\n`), as the reference computes them.
const A: &str = "60b725f10c9c85c70d97880dfe8191b3";
const SPACE_B: &str = "bf35d7536c785cf06730d5a40301eba2";
const STAR_C: &str = "f5b61709718c1ecf8db1aea8547d4698";
const DD: &str = "b064a020db8018f18ff5ae367d01b212";
const SPACE: &str = "d784fa8b6d98d27699781bd9a7cf19f0";
const C: &str = "2cd6ee2c70b0bde53fbe6cac3c8b8bb1";
/// The digest of `foobar\n`, which `test_check_md5_ignore_missing` lists.
const FOOBAR: &str = "14758f1afd44c09b7992073ccf00b43d";

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_conflicting_arg() {
    new_ucmd!().arg("--tag").arg("--check").fails_with_code(1);
    new_ucmd!().arg("--tag").arg("--text").fails_with_code(1);
}

#[test]
fn test_check_md5_ignore_missing() {
    let (at, ts) = at_and_ts!();

    at.write("testf", "foobar\n");
    at.write(
        "testf.sha1",
        &format!("{FOOBAR}  testf\n{FOOBAR}  testf2\n"),
    );
    // gvnix: upstream lists the file by its absolute path (`at.subdir.join(..)`); the port
    // does the same, because one of the three runs below has to see a path outside `cwd`.
    ts.ucmd()
        .arg("-c")
        .arg(at.plus("testf.sha1"))
        .fails()
        .stdout_contains("testf2: FAILED open or read");

    ts.ucmd()
        .args(&["-c", "--ignore-missing"])
        .arg(at.plus("testf.sha1"))
        .succeeds()
        .stdout_only("testf: OK\n");

    ts.ucmd()
        .arg("--ignore-missing")
        .arg(at.plus("testf.sha1"))
        .fails()
        .stderr_contains(
            "md5sum: the --ignore-missing option is meaningful only when verifying checksums",
        );
}

// Asterisk `*` is a reserved paths character on win32, nor the path can end with a whitespace.
// ref: https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file#naming-conventions
#[test]
fn test_check_md5sum() {
    let (at, ts) = at_and_ts!();

    #[cfg(not(windows))]
    {
        for f in &["a", " b", "*c", "dd", " "] {
            at.write(f, &format!("{f}\n"));
        }
        at.write(
            "check.md5sum",
            &format!("{A}  a\n{SPACE_B}   b\n{STAR_C}  *c\n{DD}  dd\n{SPACE}   "),
        );
        // gvnix: upstream writes `' b': OK`, `'*c': OK`, `' ': OK`. GNU 9.4 prints the name
        // as listed, with no quoting (`cargo xtask gnu-run md5sum -- --strict -c
        // check.md5sum` over exactly these fixtures), so the port keeps that.
        ts.ucmd()
            .args(&["--strict", "-c", "check.md5sum"])
            .succeeds()
            .stdout_only("a: OK\n b: OK\n*c: OK\ndd: OK\n : OK\n");
    }
    #[cfg(windows)]
    {
        for f in &["a", " b", "dd"] {
            at.write(f, &format!("{f}\n"));
        }
        at.write("check.md5sum", &format!("{A}  a\n{SPACE_B}   b\n{DD}  dd"));
        ts.ucmd()
            .args(&["--strict", "-c", "check.md5sum"])
            .succeeds()
            .stdout_only("a: OK\n' b': OK\ndd: OK\n");
    }
}

// GNU also supports one line sep
#[test]
fn test_check_md5sum_only_one_space() {
    let (at, ts) = at_and_ts!();

    for f in ["a", " b", "c"] {
        at.write(f, &format!("{f}\n"));
    }
    at.write("check.md5sum", &format!("{A} a\n{SPACE_B}  b\n{C} c\n"));
    // gvnix: upstream's `' b': OK` again; GNU prints ` b: OK`.
    ts.ucmd()
        .args(&["--strict", "-c", "check.md5sum"])
        .succeeds()
        .stdout_only("a: OK\n b: OK\nc: OK\n");
}

// A generated checksum file must verify against the same file on all
// platforms: generation and --check both hash raw bytes, so on Windows a file
// containing CRLFs must not be hashed with CRLF -> LF conversion in check mode.
#[test]
fn test_check_generate_round_trip_crlf_file() {
    let (at, ts) = at_and_ts!();

    at.write_bytes("f", b"abc\r\nd\r");
    let result = ts.ucmd().arg("f").succeeds();
    at.write_bytes("CHECKSUM", result.stdout());

    ts.ucmd()
        .args(&["--check", "CHECKSUM"])
        .succeeds()
        .stdout_only("f: OK\n");
}

#[test]
fn test_check_md5sum_reverse_bsd() {
    let (at, ts) = at_and_ts!();

    #[cfg(not(windows))]
    {
        for f in &["a", " b", "*c", "dd", " "] {
            at.write(f, &format!("{f}\n"));
        }
        // The reversed (BSD) order of `test_check_md5sum`'s list: `<name>  <digest>`…
        at.write(
            "check.md5sum",
            &format!("{A}  a\n{SPACE_B}   b\n{STAR_C}  *c\n{DD}  dd\n{SPACE}   ",),
        );
        // gvnix: upstream's two tests differ only in name — their bodies are copies — so
        // this runs the same list, and the BSD (`--tag`) form is covered by
        // `md5sum-c-bsd` in the golden suite and `test_check_no_backslash_no_space` below.
        // GNU's unquoted names, as in `test_check_md5sum`.
        ts.ucmd()
            .args(&["--strict", "-c", "check.md5sum"])
            .succeeds()
            .stdout_only("a: OK\n b: OK\n*c: OK\ndd: OK\n : OK\n");
    }
    #[cfg(windows)]
    {
        for f in &["a", " b", "dd"] {
            at.write(f, &format!("{f}\n"));
        }
        at.write("check.md5sum", &format!("{A}  a\n{SPACE_B}   b\n{DD}  dd"));
        ts.ucmd()
            .args(&["--strict", "-c", "check.md5sum"])
            .succeeds()
            .stdout_only("a: OK\n' b': OK\ndd: OK\n");
    }
}

#[test]
fn test_check_md5sum_mixed_format() {
    let (at, ts) = at_and_ts!();

    #[cfg(not(windows))]
    {
        for f in &[" b", "*c", "dd", " "] {
            at.write(f, &format!("{f}\n"));
        }
        at.write(
            "check.md5sum",
            &format!("{SPACE_B}  b\n{STAR_C} *c\n{DD} dd\n{SPACE}  ",),
        );
    }
    #[cfg(windows)]
    {
        for f in &[" b", "dd"] {
            at.write(f, &format!("{f}\n"));
        }
        at.write("check.md5sum", &format!("{SPACE_B}  b\n{DD} dd"));
    }
    ts.ucmd()
        .args(&["--strict", "-c", "check.md5sum"])
        .fails_with_code(1);
}

#[test]
#[cfg(windows)]
fn test_windows_path_separator_round_trip() {
    let (at, ts) = at_and_ts!();
    at.mkdir("subdir");
    at.write("subdir/file.txt", "abc");

    let result = ts.ucmd().args(&["--text", "subdir\\file.txt"]).succeeds();

    result
        .no_stderr()
        .stdout_is("900150983cd24fb0d6963f7d28e17f72  subdir/file.txt\n");

    ts.ucmd()
        .args(&["--check", "--strict"])
        .pipe_in(result.stdout_str())
        .succeeds()
        .no_stderr()
        .stdout_is("subdir/file.txt: OK\n");
}

#[test]
#[cfg_attr(windows, ignore = "Disabled on windows")]
fn test_with_escape_filename() {
    let (at, ts) = at_and_ts!();

    let filename = "a\nb";
    at.touch(filename);
    let result = ts.ucmd().args(&["--text", filename]).succeeds();
    let stdout = result.stdout_str();
    assert!(stdout.starts_with('\\'));
    assert!(stdout.trim().ends_with("a\\nb"));
}

#[test]
#[cfg_attr(windows, ignore = "Disabled on windows")]
fn test_with_escape_filename_zero_text() {
    let (at, ts) = at_and_ts!();

    let filename = "a\nb";
    at.touch(filename);
    let result = ts.ucmd().args(&["--text", "--zero", filename]).succeeds();
    let stdout = result.stdout_str();

    assert!(!stdout.starts_with('\\'));
    assert!(stdout.contains("a\nb"));
}

#[test]
fn test_check_empty_line() {
    let (at, ts) = at_and_ts!();

    at.touch("f");
    at.write("in.md5", &format!("{EMPTY}  f\n\n{EMPTY}  f\ninvalid\n\n"));
    ts.ucmd()
        .args(&["--check"])
        .arg(at.plus("in.md5"))
        .succeeds()
        .stderr_contains("WARNING: 1 line is improperly formatted");
}

#[test]
#[cfg(windows)]
fn test_check_invalid_utf8_reports_read_error() {
    new_ucmd!()
        .args(&["--check", "-"])
        .pipe_in(b"invalid\xff\n")
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("md5sum: -: read error\n");
}

#[test]
#[cfg_attr(windows, ignore = "Disabled on windows")]
fn test_check_with_escape_filename() {
    let (at, ts) = at_and_ts!();

    let filename = "a\nb";
    at.touch(filename);
    let result = ts.ucmd().args(&["--tag", filename]).succeeds();
    let stdout = result.stdout_str();
    assert!(stdout.starts_with("\\MD5"));
    assert!(stdout.contains("a\\nb"));
    at.write("check.md5", stdout);
    // gvnix: upstream expects `'a'$'\n''b': OK`, its own shell-quoting of the name. GNU
    // prints the escaped name it read from the line (`cargo xtask gnu-run md5sum --
    // --strict -c check.md5`), so the port keeps that.
    ts.ucmd()
        .args(&["--strict", "-c", "check.md5"])
        .succeeds()
        .stdout_is("\\a\\nb: OK\n");
}

#[test]
fn test_check_strict_error() {
    let (at, ts) = at_and_ts!();

    at.touch("f");
    at.write("in.md5", &format!("ERR\nERR\n{EMPTY}  f\nERR\n"));
    ts.ucmd()
        .args(&["--check", "--strict"])
        .arg(at.plus("in.md5"))
        .fails()
        .stderr_contains("WARNING: 3 lines are improperly formatted");
}

#[test]
fn test_check_warn() {
    let (at, ts) = at_and_ts!();

    at.touch("f");
    at.write("in.md5", &format!("{EMPTY}  f\n{EMPTY}  f\ninvalid\n"));
    ts.ucmd()
        .args(&["--check", "--warn"])
        .arg(at.plus("in.md5"))
        .succeeds()
        .stderr_contains("in.md5: 3: improperly formatted MD5 checksum line")
        .stderr_contains("WARNING: 1 line is improperly formatted");

    // with strict, we should fail the execution
    ts.ucmd()
        .args(&["--check", "--strict"])
        .arg(at.plus("in.md5"))
        .fails();
}

#[test]
fn test_check_status() {
    let (at, ts) = at_and_ts!();

    at.touch("f");
    at.write("in.md5", &format!("MD5(f)= {WRONG}\n"));
    ts.ucmd()
        .args(&["--check", "--status"])
        .arg(at.plus("in.md5"))
        .fails()
        .no_output();
}

#[test]
fn test_check_status_code() {
    let (at, ts) = at_and_ts!();

    at.touch("f");
    at.write("in.md5", &format!("{WRONG}  f\n"));
    ts.ucmd()
        .args(&["--check", "--status"])
        .arg(at.plus("in.md5"))
        .fails()
        .no_output();
}

#[test]
fn test_check_status_reports_malformed_input() {
    // --status should still print "no properly formatted checksum lines found"
    // when all input lines are invalid (issue #12867)
    new_ucmd!()
        .args(&["-c", "--status"])
        .pipe_in("I'mNotAHash\n")
        .fails()
        .no_stdout()
        .stderr_contains("no properly formatted checksum lines found");
}

#[test]
fn test_sha1_with_md5sum_should_fail() {
    let (at, ts) = at_and_ts!();

    at.touch("f");
    at.write("f.sha1", &format!("SHA1 (f) = {EMPTY}\n"));
    ts.ucmd()
        .arg("--check")
        .arg(at.plus("f.sha1"))
        .fails()
        .stderr_contains("f.sha1: no properly formatted checksum lines found")
        .stderr_does_not_contain("WARNING: 1 line is improperly formatted");
}

#[test]
// Disabled on Windows because of the "*"
#[cfg_attr(windows, ignore = "Disabled on windows")]
fn test_check_one_two_space_star() {
    let (at, ts) = at_and_ts!();

    at.touch("empty");

    // with one space, the "*" is removed
    at.write("in.md5", &format!("{EMPTY} *empty\n"));

    ts.ucmd()
        .arg("--check")
        .arg(at.plus("in.md5"))
        .succeeds()
        .stdout_is("empty: OK\n");

    // with two spaces, the "*" is not removed
    at.write("in.md5", &format!("{EMPTY}  *empty\n"));
    // First should fail as *empty doesn't exit
    // gvnix: upstream quotes the name (`'*empty': …`); GNU prints `*empty: …` in both
    // lines, with the diagnostic it writes to stderr naming the file `'*empty'`.
    ts.ucmd()
        .arg("--check")
        .arg(at.plus("in.md5"))
        .fails()
        .stdout_is("*empty: FAILED open or read\n");

    at.touch("*empty");
    // Should pass as we have the file
    ts.ucmd()
        .arg("--check")
        .arg(at.plus("in.md5"))
        .succeeds()
        .stdout_is("*empty: OK\n");
}

#[test]
// Disabled on Windows because of the "*"
#[cfg_attr(windows, ignore = "Disabled on windows")]
fn test_check_space_star_or_not() {
    let (at, ts) = at_and_ts!();

    at.touch("a");
    at.touch("*c");

    // with one space, the "*" is removed
    at.write("in.md5", &format!("{EMPTY} *c\n{EMPTY} a\n"));

    ts.ucmd()
        .arg("--check")
        .arg(at.plus("in.md5"))
        .fails()
        .stdout_contains("c: FAILED")
        .stdout_does_not_contain("a: FAILED")
        .stderr_contains("WARNING: 1 line is improperly formatted");

    at.write("in.md5", &format!("{EMPTY} a\n{EMPTY} *c\n"));

    // First should fail as *empty doesn't exit
    // gvnix: upstream also wants "WARNING: 1 line is improperly formatted" here. GNU reads
    // the `*` as the binary-mode marker on both lines and warns about neither
    // (`cargo xtask gnu-run md5sum -- --check in.md5` over exactly these fixtures: exit 0,
    // `a: OK`, `*c: OK`, empty stderr), so the port keeps the reference's silence.
    ts.ucmd()
        .arg("--check")
        .arg(at.plus("in.md5"))
        .succeeds()
        .stdout_contains("a: OK")
        .stdout_contains("*c: OK")
        .no_stderr();
}

#[test]
fn test_check_no_backslash_no_space() {
    let (at, ts) = at_and_ts!();

    at.touch("f");
    at.write("in.md5", &format!("MD5(f)= {EMPTY}\n"));
    ts.ucmd()
        .arg("--check")
        .arg(at.plus("in.md5"))
        .succeeds()
        .stdout_is("f: OK\n");
}

#[test]
fn test_incomplete_format() {
    let (at, ts) = at_and_ts!();

    at.touch("f");
    at.write("in.md5", "MD5 (\n");
    ts.ucmd()
        .arg("--check")
        .arg(at.plus("in.md5"))
        .fails()
        .stderr_contains("no properly formatted checksum lines found");
}

#[test]
fn test_start_error() {
    let (at, ts) = at_and_ts!();

    at.touch("f");
    at.write("in.md5", &format!("ERR\n{EMPTY}  f\n"));
    ts.ucmd()
        .args(&["--check", "--strict"])
        .arg(at.plus("in.md5"))
        .fails()
        .stdout_is("f: OK\n")
        .stderr_contains("WARNING: 1 line is improperly formatted");
}

#[test]
fn test_check_check_ignore_no_file() {
    let (at, ts) = at_and_ts!();

    at.touch("f");
    at.write("in.md5", &format!("{WRONG}  missing\n"));
    ts.ucmd()
        .args(&["--check", "--ignore-missing"])
        .arg(at.plus("in.md5"))
        .fails()
        .stderr_contains("in.md5: no file was verified");
}

#[test]
fn test_check_directory_error() {
    let (at, ts) = at_and_ts!();

    at.mkdir("d");
    at.write("in.md5", &format!("{WRONG}  d\n"));
    #[cfg(not(windows))]
    let err_msg = "md5sum: d: Is a directory\n";
    #[cfg(windows)]
    let err_msg = "md5sum: d: Permission denied\n";
    ts.ucmd()
        .arg("--check")
        .arg(at.plus("in.md5"))
        .fails()
        .stderr_contains(err_msg);
}

#[test]
#[cfg(not(windows))]
fn test_continue_after_directory_error() {
    let (at, ts) = at_and_ts!();

    at.mkdir("d");
    at.touch("file");
    at.touch("no_read_perms");
    at.set_mode("no_read_perms", 200);

    let (out, err_msg) = (
        format!("{EMPTY}  file\n"),
        [
            "md5sum: d: Is a directory",
            "md5sum: dne: No such file or directory",
            "md5sum: no_read_perms: Permission denied\n",
        ]
        .join("\n"),
    );

    ts.ucmd()
        .args(&["d", "dne", "no_read_perms", "file"])
        .fails()
        .stdout_is(out)
        .stderr_is(err_msg);
}

#[test]
fn test_check_quiet() {
    let (at, ts) = at_and_ts!();

    at.touch("f");
    at.write("in.md5", &format!("{EMPTY}  f\n"));
    ts.ucmd()
        .args(&["--quiet", "--check"])
        .arg(at.plus("in.md5"))
        .succeeds()
        .no_output();

    // incorrect md5
    at.write("in.md5", &format!("{WRONG}  f\n"));
    ts.ucmd()
        .args(&["--quiet", "--check"])
        .arg(at.plus("in.md5"))
        .fails()
        .stdout_contains("f: FAILED")
        .stderr_contains("WARNING: 1 computed checksum did NOT match");

    ts.ucmd()
        .arg("--quiet")
        .arg(at.plus("in.md5"))
        .fails()
        .stderr_contains("md5sum: the --quiet option is meaningful only when verifying checksums");
    ts.ucmd()
        .arg("--strict")
        .arg(at.plus("in.md5"))
        .fails()
        .stderr_contains("md5sum: the --strict option is meaningful only when verifying checksums");
}

#[test]
fn test_star_to_start() {
    let (at, ts) = at_and_ts!();

    at.touch("f");
    at.write("in.md5", &format!("{EMPTY} *f\n"));
    ts.ucmd()
        .arg("--check")
        .arg(at.plus("in.md5"))
        .succeeds()
        .stdout_only("f: OK\n");
}

#[test]
fn test_check_md5_comment_line() {
    // A comment in a checksum file shall be discarded unnoticed.

    let (at, ts) = at_and_ts!();

    at.write("foo", "foo-content\n");
    at.write(
        "MD5SUM",
        "# This is a comment\n8411029f3f5b781026a93db636aca721  foo\n# next comment is empty\n#",
    );

    ts.ucmd()
        .args(&["--check", "MD5SUM"])
        .succeeds()
        .stdout_contains("foo: OK")
        .no_stderr();
}

#[test]
fn test_check_md5_comment_only() {
    // A file only filled with comments is equivalent to an empty file,
    // and therefore produces an error.

    let (at, ts) = at_and_ts!();

    at.write("foo", "foo-content\n");
    at.write("MD5SUM", "# This is a comment\n");

    ts.ucmd()
        .args(&["--check", "MD5SUM"])
        .fails()
        .stderr_contains("no properly formatted checksum lines found");
}

#[test]
fn test_check_md5_comment_leading_space() {
    // A comment with blanks in front of it is not a comment: GNU skips the blanks and
    // then finds a line that is not a checksum line either.

    let (at, ts) = at_and_ts!();

    at.write("foo", "foo-content\n");
    at.write(
        "MD5SUM",
        " # This is a comment\n8411029f3f5b781026a93db636aca721  foo\n",
    );

    ts.ucmd()
        .args(&["--check", "MD5SUM"])
        .succeeds()
        .stdout_contains("foo: OK")
        .stderr_contains("WARNING: 1 line is improperly formatted");
}

// -------------------------------------------------------------------------------------
// The six tests upstream generates with `test_digest! {md5}`
// (test_md5sum.rs:16-113). Same names, in the same module; `EXPECTED_FILE`,
// `CHECK_FILE` and `INPUT_FILE` are upstream's statics, written by each test here
// (gvnix: the fixture directory is not vendored).
// -------------------------------------------------------------------------------------

mod md5 {
    use super::INPUT;
    use gvnix_test::at_and_ts;

    const EXPECTED_FILE: &str = "md5.expected";
    const CHECK_FILE: &str = "md5.checkfile";
    const INPUT_FILE: &str = "input.txt";

    /// upstream: the `get_hash!` macro (test_md5sum.rs:10-14).
    fn get_hash(s: &str) -> &str {
        s.split(' ').next().unwrap_or_default()
    }

    /// gvnix: fixture `input.txt` and the two derived fixtures (`md5.expected`,
    /// `md5.checkfile`), which the vendored tree does not carry. The scenario is
    /// returned with them, because every run of the test must work in its directory.
    fn scenario() -> (
        gvnix_test::util::AtPath,
        gvnix_test::util::TestScenario,
        String,
    ) {
        let (at, ts) = at_and_ts!();
        // upstream's fixture is the eleven bytes `hello, world`, whose digest `INPUT`
        // holds; `md5.expected` is that digest and nothing else, and `md5.checkfile` a
        // whole checksum line.
        at.write_bytes(INPUT_FILE, b"hello, world");
        at.write_bytes(EXPECTED_FILE, INPUT.as_bytes());
        at.write(CHECK_FILE, &format!("{INPUT}  {INPUT_FILE}\n"));
        let expected = at.read(EXPECTED_FILE);
        (at, ts, expected)
    }

    #[test]
    fn test_single_file() {
        let (_at, ts, expected) = scenario();
        assert_eq!(
            expected,
            get_hash(
                ts.ucmd()
                    .arg(INPUT_FILE)
                    .succeeds()
                    .no_stderr()
                    .stdout_str()
            )
        );
    }

    #[test]
    fn test_stdin() {
        let (at, ts, expected) = scenario();
        let bytes = std::fs::read(at.plus(INPUT_FILE)).expect("fixture");
        assert_eq!(
            expected,
            get_hash(ts.ucmd().pipe_in(bytes).succeeds().no_stderr().stdout_str())
        );
    }

    #[test]
    fn test_stdin_with_dash_directory() {
        let (at, ts, expected) = scenario();
        // upstream makes `-` a directory so that reading the stage input cannot be
        // confused with opening a file named `-`.
        at.mkdir("-");
        let bytes = std::fs::read(at.plus(INPUT_FILE)).expect("fixture");
        assert_eq!(
            expected,
            get_hash(ts.ucmd().pipe_in(bytes).succeeds().no_stderr().stdout_str())
        );
    }

    #[test]
    fn test_check() {
        let (_at, ts, _expected) = scenario();
        ts.ucmd()
            .args(&["--check", CHECK_FILE])
            .succeeds()
            .no_stderr()
            .stdout_is("input.txt: OK\n");
    }

    #[test]
    fn test_zero() {
        let (_at, ts, expected) = scenario();
        assert_eq!(
            expected,
            get_hash(
                ts.ucmd()
                    .args(&["--zero", INPUT_FILE])
                    .succeeds()
                    .no_stderr()
                    .stdout_str()
            )
        );
    }

    #[test]
    fn test_missing_file() {
        let (at, ts, _expected) = scenario();
        at.write("a", "file1\n");
        at.write("c", "file3\n");

        ts.ucmd()
            .args(&["a", "b", "c"])
            .fails()
            .stdout_contains("a\n")
            .stdout_contains("c\n")
            // gvnix: upstream's own wording, which is the reference's here: GNU prints
            // `<prog>: <name>: <strerror>` (`src/digest.c:998`), measured with
            // `cargo xtask gnu-run md5sum -- a b c`.
            .stderr_contains("b: No such file or directory");
    }
}
