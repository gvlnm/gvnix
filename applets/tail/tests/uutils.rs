// upstream: tests/by-util/test_tail.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), same test names, copied as far as
//! possible verbatim with only the `uutests` imports changed to `gvnix_test`. The places
//! where the pinned upstream differs from GNU 9.4, or where gvnix reports something through
//! the core, are marked `// gvnix:` and listed in UPSTREAM.md. Excluded tests are listed
//! there too.

// spell-checker:ignore (words) abcdefghijklmnopqrstuvwxyz efghijklmnopqrstuvwxyz vwxyz
// emptyfile siette ocho nueve diez MULT foobar

use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;
use gvnix_test::util::TestScenario;
use gvnix_test::util_name;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write as _};
use std::process::Stdio;

const FOOBAR_TXT: &str = "foobar.txt";
const FOOBAR_2_TXT: &str = "foobar2.txt";
const FOOBAR_WITH_NULL_TXT: &str = "foobar_with_null.txt";

// The binary integer "10000000" is *not* a valid UTF-8 encoding of a character.
#[cfg(unix)]
const INVALID_UTF8: u8 = 0x80;

#[test]
fn test_invalid_arg() {
    // gvnix: `tail`'s usage errors exit 1 as the reference's do (`usage (EXIT_FAILURE)`).
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_stdin_default() {
    new_ucmd!()
        .pipe_in_fixture(FOOBAR_TXT)
        .succeeds()
        .stdout_is_fixture("foobar_stdin_default.expected")
        .no_stderr();
}

#[test]
fn test_stdin_explicit() {
    new_ucmd!()
        .pipe_in_fixture(FOOBAR_TXT)
        .arg("-")
        .succeeds()
        .stdout_is_fixture("foobar_stdin_default.expected")
        .no_stderr();
}

#[test]
fn test_stdin_redirect_file() {
    // $ echo foo > f
    // $ tail < f
    // foo
    // $ tail -v < f
    // foo

    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.write("f", "foo");

    ts.ucmd()
        .set_stdin(File::open(at.plus("f")).unwrap())
        .succeeds()
        .stdout_is("foo");
    // gvnix: the reference prints the header and then the data; `tail.c` writes the header
    // for the stage input as `standard input` (`pretty_name`), which is what we do.
    ts.ucmd()
        .set_stdin(File::open(at.plus("f")).unwrap())
        .arg("-v")
        .succeeds()
        .stdout_only("==> standard input <==\nfoo");
}

#[test]
fn test_stdin_redirect_offset() {
    // Test following a file from the middle

    let (at, mut ucmd) = at_and_ucmd!();

    at.write("k", "1\n2\n");
    let mut fh = File::open(at.plus("k")).unwrap();
    fh.seek(SeekFrom::Start(2)).unwrap();

    ucmd.set_stdin(fh).succeeds().stdout_only("2\n");
}

#[test]
fn test_stdin_redirect_offset2() {
    // like test_stdin_redirect_offset but with multiple files

    let (at, mut ucmd) = at_and_ucmd!();

    at.write("k", "1\n2\n");
    at.write("l", "3\n4\n");
    at.write("m", "5\n6\n");
    let mut fh = File::open(at.plus("k")).unwrap();
    fh.seek(SeekFrom::Start(2)).unwrap();

    ucmd.set_stdin(fh)
        .args(&["k", "-", "l", "m"])
        .succeeds()
        .stdout_only(
            "==> k <==\n1\n2\n\n==> standard input <==\n2\n\n==> l <==\n3\n4\n\n==> m <==\n5\n6\n",
        );
}

#[test]
fn test_nc_0_wo_follow() {
    // verify that -[nc]0 without -f, exit without reading

    let ts = TestScenario::new(util_name!());
    ts.ucmd().args(&["-n0", "missing"]).succeeds().no_output();
    ts.ucmd().args(&["-c0", "missing"]).succeeds().no_output();
}

#[test]
fn test_zero_bytes_with_suffix() {
    // "0K" must be 0 bytes, not 1KiB (bare suffix parses as 1)
    let ts = TestScenario::new(util_name!());
    ts.ucmd()
        .args(&["-c0K"])
        .pipe_in("qwerty")
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();
    ts.ucmd()
        .args(&["-c00K"])
        .pipe_in("qwerty")
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();
    ts.ucmd()
        .args(&["-c+0K"])
        .pipe_in("qwerty")
        .succeeds()
        .stdout_is("qwerty");
    // gvnix: `-c-0K` is the count 0 with the undocumented `-` (`tail.c` drops one leading
    // `-` and parses the rest), so the reference prints nothing; measured.
    ts.ucmd()
        .args(&["-c-0K"])
        .pipe_in("qwerty")
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();
}

#[test]
#[cfg(all(unix, not(target_os = "freebsd")))]
fn test_nc_0_wo_follow2() {
    use std::os::unix::fs::PermissionsExt;
    // verify that -[nc]0 without -f, exit without reading

    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.make_file("unreadable")
        .set_permissions(PermissionsExt::from_mode(0o000))
        .unwrap();

    ts.ucmd()
        .args(&["-n0", "unreadable"])
        .succeeds()
        .no_output();
    ts.ucmd()
        .args(&["-c0", "unreadable"])
        .succeeds()
        .no_output();
}

#[test]
#[cfg(unix)]
fn test_permission_denied() {
    use std::os::unix::fs::PermissionsExt;

    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.make_file("unreadable")
        .set_permissions(PermissionsExt::from_mode(0o000))
        .unwrap();

    let cmd = ts.ucmd().arg("unreadable").fails_with_code(1);
    cmd.no_stdout();
    cmd.stderr_is("tail: cannot open 'unreadable' for reading: Permission denied\n");
}

#[test]
#[cfg(unix)]
fn test_permission_denied_multiple() {
    use std::os::unix::fs::PermissionsExt;

    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("file1");
    at.touch("file2");

    at.make_file("unreadable")
        .set_permissions(PermissionsExt::from_mode(0o000))
        .unwrap();

    let cmd = ucmd
        .args(&["file1", "unreadable", "file2"])
        .fails_with_code(1);
    cmd.stdout_is("==> file1 <==\n\n==> file2 <==\n");
    cmd.stderr_is("tail: cannot open 'unreadable' for reading: Permission denied\n");
}

#[test]
#[cfg(all(
    not(target_vendor = "apple"),
    not(target_os = "android"),
    not(target_os = "freebsd"),
    not(target_os = "openbsd"),
    not(windows)
))]
fn test_stdin_redirect_dir() {
    // $ mkdir dir
    // $ tail < dir, $ tail - < dir
    // tail: error reading 'standard input': Is a directory

    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkdir("dir");

    let expected = "tail: error reading 'standard input': Is a directory\n";

    ts.ucmd()
        .set_stdin(File::open(at.plus("dir")).unwrap())
        .fails_with_code(1)
        .no_stdout()
        .stderr_is(expected);
    ts.ucmd()
        .set_stdin(File::open(at.plus("dir")).unwrap())
        .arg("-")
        .fails_with_code(1)
        .no_stdout()
        .stderr_is(expected);
}

#[test]
#[cfg(unix)]
fn test_stdin_via_script_redirection_and_pipe() {
    // $ echo line1 > file.txt; echo line2 >> file.txt
    // $ ./test.sh < file.txt        →  line1 line2
    // $ cat file.txt | ./test.sh    →  line1 line2
    use std::os::unix::fs::PermissionsExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let data = "line1\nline2\n";

    at.write("file.txt", data);

    let mut script = at.make_file("test.sh");
    writeln!(script, "#!/usr/bin/env sh").unwrap();
    // gvnix: the multicall binary is what the harness puts on the path; upstream runs its
    // own `tail` binary here.
    writeln!(script, "{} tail", gvnix_test::util::get_tests_binary()).unwrap();
    script
        .set_permissions(PermissionsExt::from_mode(0o755))
        .unwrap();

    drop(script); // close the file handle to ensure file is not busy

    // test with redirection
    scene
        .cmd("sh")
        .current_dir(at.plus(""))
        .arg("-c")
        .arg("./test.sh < file.txt")
        .succeeds()
        .stdout_only(data);

    // test with pipe
    scene
        .cmd("sh")
        .current_dir(at.plus(""))
        .arg("-c")
        .arg("cat file.txt | ./test.sh")
        .succeeds()
        .stdout_only(data);
}

#[test]
fn test_follow_bad_fd() {
    // Provoke a "bad file descriptor" error by closing the fd
    //
    // WONT-FIX upstream, and impossible for gvnix: Rust's runtime reopens closed fds 0–2
    // on /dev/null before main, so neither the runner nor an applet can see that the
    // descriptor was closed (the same deviation `head` records in its NOTES.md).
}

#[test]
fn test_single_default() {
    new_ucmd!()
        .arg(FOOBAR_TXT)
        .succeeds()
        .stdout_is_fixture("foobar_single_default.expected");
}

#[test]
fn test_n_greater_than_number_of_lines() {
    new_ucmd!()
        .arg("-n")
        .arg("99999999")
        .arg(FOOBAR_TXT)
        .succeeds()
        .stdout_is_fixture(FOOBAR_TXT);
}

#[test]
fn test_null_default() {
    new_ucmd!()
        .arg("-z")
        .arg(FOOBAR_WITH_NULL_TXT)
        .succeeds()
        .stdout_is_fixture("foobar_with_null_default.expected");
}

#[test]
#[cfg(unix)]
fn test_permission_denied_is_not_reported_as_not_found() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    if gvnix_test::nix::unistd::geteuid().is_root() {
        return;
    }

    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("noexec");
    at.touch("noexec/file");

    let dir = at.plus("noexec");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();

    ucmd.arg("noexec/file")
        .fails()
        .stderr_contains("Permission denied");

    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn test_single_big_args() {
    const FILE: &str = "single_big_args.txt";
    const EXPECTED_FILE: &str = "single_big_args_expected.txt";
    const LINES: usize = 1_000_000;
    const N_ARG: usize = 100_000;

    let (at, mut ucmd) = at_and_ucmd!();

    let mut big_input = at.make_file(FILE);
    for i in 0..LINES {
        writeln!(big_input, "Line {i}").expect("Could not write to FILE");
    }
    big_input.flush().expect("Could not flush FILE");

    let mut big_expected = at.make_file(EXPECTED_FILE);
    for i in (LINES - N_ARG)..LINES {
        writeln!(big_expected, "Line {i}").expect("Could not write to EXPECTED_FILE");
    }
    big_expected.flush().expect("Could not flush EXPECTED_FILE");

    // gvnix: the comparison upstream leaves commented out is on: 100k lines of a 1M-line
    // file is exactly what the ring keeps, so it is worth pinning.
    ucmd.arg(FILE)
        .arg("-n")
        .arg(format!("{N_ARG}"))
        .succeeds()
        .stdout_is(at.read(EXPECTED_FILE));
}

#[test]
fn test_bytes_single() {
    new_ucmd!()
        .arg("-c")
        .arg("10")
        .arg(FOOBAR_TXT)
        .succeeds()
        .stdout_is_fixture("foobar_bytes_single.expected");
}

#[test]
fn test_bytes_stdin() {
    new_ucmd!()
        .pipe_in_fixture(FOOBAR_TXT)
        .arg("-c")
        .arg("13")
        .succeeds()
        .stdout_is_fixture("foobar_bytes_stdin.expected")
        .no_stderr();
}

#[test]
fn test_bytes_big() {
    const FILE: &str = "test_bytes_big.txt";
    const EXPECTED_FILE: &str = "test_bytes_big_expected.txt";
    const BYTES: usize = 1_000_000;
    const N_ARG: usize = 100_000;

    let (at, mut ucmd) = at_and_ucmd!();

    let mut big_input = at.make_file(FILE);
    for i in 0..BYTES {
        let digit = std::char::from_digit((i % 10) as u32, 10).unwrap();
        write!(big_input, "{digit}").expect("Could not write to FILE");
    }
    big_input.flush().expect("Could not flush FILE");

    let mut big_expected = at.make_file(EXPECTED_FILE);
    for i in (BYTES - N_ARG)..BYTES {
        let digit = std::char::from_digit((i % 10) as u32, 10).unwrap();
        write!(big_expected, "{digit}").expect("Could not write to EXPECTED_FILE");
    }
    big_expected.flush().expect("Could not flush EXPECTED_FILE");

    let result = ucmd
        .arg(FILE)
        .arg("-c")
        .arg(format!("{N_ARG}"))
        .succeeds()
        .stdout_move_str();
    let expected = at.read(EXPECTED_FILE);

    assert_eq!(result.len(), expected.len());
    for (actual_char, expected_char) in result.chars().zip(expected.chars()) {
        assert_eq!(actual_char, expected_char);
    }
}

#[test]
fn test_lines_with_size_suffix() {
    const FILE: &str = "test_lines_with_size_suffix.txt";
    const EXPECTED_FILE: &str = "test_lines_with_size_suffix_expected.txt";
    const LINES: usize = 3_000;
    const N_ARG: usize = 2 * 1024;

    let (at, mut ucmd) = at_and_ucmd!();

    let mut big_input = at.make_file(FILE);
    for i in 0..LINES {
        writeln!(big_input, "Line {i}").expect("Could not write to FILE");
    }
    big_input.flush().expect("Could not flush FILE");

    let mut big_expected = at.make_file(EXPECTED_FILE);
    for i in (LINES - N_ARG)..LINES {
        writeln!(big_expected, "Line {i}").expect("Could not write to EXPECTED_FILE");
    }
    big_expected.flush().expect("Could not flush EXPECTED_FILE");

    ucmd.arg(FILE)
        .arg("-n")
        .arg("2K")
        .succeeds()
        .stdout_is(at.read(EXPECTED_FILE));
}

#[test]
fn test_multiple_input_files() {
    new_ucmd!()
        .arg(FOOBAR_TXT)
        .arg(FOOBAR_2_TXT)
        .succeeds()
        .no_stderr()
        .stdout_is_fixture("foobar_follow_multiple.expected");
}

#[test]
fn test_multiple_input_files_missing() {
    new_ucmd!()
        .arg(FOOBAR_TXT)
        .arg("missing1")
        .arg(FOOBAR_2_TXT)
        .arg("missing2")
        .fails()
        .stdout_is_fixture("foobar_follow_multiple.expected")
        .stderr_is(
            "tail: cannot open 'missing1' for reading: No such file or directory\n\
                tail: cannot open 'missing2' for reading: No such file or directory\n",
        );
}

#[test]
fn test_multiple_input_files_with_suppressed_headers() {
    new_ucmd!()
        .arg(FOOBAR_TXT)
        .arg(FOOBAR_2_TXT)
        .arg("-q")
        .succeeds()
        .stdout_is_fixture("foobar_multiple_quiet.expected");
}

#[test]
fn test_multiple_input_quiet_flag_overrides_verbose_flag_for_suppressing_headers() {
    new_ucmd!()
        .arg(FOOBAR_TXT)
        .arg(FOOBAR_2_TXT)
        .arg("-v")
        .arg("-q")
        .succeeds()
        .stdout_is_fixture("foobar_multiple_quiet.expected");
}

#[test]
fn test_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("DIR");
    ucmd.arg("DIR")
        .fails_with_code(1)
        .stderr_is("tail: error reading 'DIR': Is a directory\n");
}

#[test]
fn test_negative_indexing() {
    let positive_lines_index = new_ucmd!().arg("-n").arg("5").arg(FOOBAR_TXT).succeeds();

    let negative_lines_index = new_ucmd!().arg("-n").arg("-5").arg(FOOBAR_TXT).succeeds();

    let positive_bytes_index = new_ucmd!().arg("-c").arg("20").arg(FOOBAR_TXT).succeeds();

    let negative_bytes_index = new_ucmd!().arg("-c").arg("-20").arg(FOOBAR_TXT).succeeds();

    assert_eq!(positive_lines_index.stdout(), negative_lines_index.stdout());
    assert_eq!(positive_bytes_index.stdout(), negative_bytes_index.stdout());
}

#[test]
fn test_sleep_interval() {
    // gvnix: `-s` is only *used* by follow mode (M5), but the reference validates it
    // whatever the rest of the arguments say, and so do we.
    new_ucmd!().arg("-s").arg("10").arg(FOOBAR_TXT).succeeds();
    new_ucmd!().arg("-s").arg(".1").arg(FOOBAR_TXT).succeeds();
    new_ucmd!().arg("-s.1").arg(FOOBAR_TXT).succeeds();
    new_ucmd!().arg("-s").arg("-1").fails();
    new_ucmd!()
        .arg("-s")
        .arg("1..1")
        .arg(FOOBAR_TXT)
        .fails_with_code(1)
        .stderr_contains("invalid number of seconds: \u{2018}1..1\u{2019}");
}

/// Test for reading all but the first NUM bytes: `tail -c +3`.
#[test]
fn test_positive_bytes() {
    new_ucmd!()
        .args(&["-c", "+3"])
        .pipe_in("abcde")
        .succeeds()
        .stdout_is("cde");
}

/// Test for reading all bytes, specified by `tail -c +0`.
#[test]
fn test_positive_zero_bytes() {
    let ts = TestScenario::new(util_name!());
    ts.ucmd()
        .args(&["-c", "+0"])
        .pipe_in("abcde")
        .succeeds()
        .stdout_is("abcde");
    ts.ucmd()
        .args(&["-c", "0"])
        .pipe_in("abcde")
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();
}

/// Test for reading all but the first NUM lines: `tail -n +3`.
#[test]
fn test_positive_lines() {
    new_ucmd!()
        .args(&["-n", "+3"])
        .pipe_in("a\nb\nc\nd\ne\n")
        .succeeds()
        .stdout_is("c\nd\ne\n");
}

/// Test for reading all but the first NUM lines of a file: `tail -n +3 infile`.
#[test]
fn test_positive_lines_file() {
    new_ucmd!()
        .args(&["-n", "+7", FOOBAR_TXT])
        .succeeds()
        .stdout_is("siette\nocho\nnueve\ndiez\nonce\n");
}

/// Test for reading all but the first NUM bytes of a file: `tail -c +3 infile`.
#[test]
fn test_positive_bytes_file() {
    new_ucmd!()
        .args(&["-c", "+42", FOOBAR_TXT])
        .succeeds()
        .stdout_is("ho\nnueve\ndiez\nonce\n");
}

/// Test for reading all but the first NUM lines: `tail -3`.
#[test]
fn test_obsolete_syntax_positive_lines() {
    new_ucmd!()
        .args(&["-3"])
        .pipe_in("a\nb\nc\nd\ne\n")
        .succeeds()
        .stdout_is("c\nd\ne\n");
}

/// Test for reading all but the first NUM lines: `tail -n -10`.
#[test]
fn test_small_file() {
    // gvnix: the reference rejects `tail "-n -10"` — one argument whose value starts with
    // a space before the `-`, which `tail.c` does not strip (`*optarg == '-'` is false
    // for a space) and `xdectoumax` then refuses: `invalid number of lines: ‘ -10’`,
    // exit 1. Measured with `cargo xtask gnu-run tail -- "-n -10"`. Upstream accepts it
    // as ten lines.
    new_ucmd!()
        .args(&["-n -10"])
        .pipe_in("a\nb\nc\nd\ne\n")
        .ignore_stdin_write_error()
        .fails_with_code(1)
        .stderr_is("tail: invalid number of lines: \u{2018} -10\u{2019}\n");
    // the form the test means, as two arguments, is ten lines of a five-line file
    new_ucmd!()
        .args(&["-n", "-10"])
        .pipe_in("a\nb\nc\nd\ne\n")
        .succeeds()
        .stdout_is("a\nb\nc\nd\ne\n");
}

/// Test for reading all but the first NUM lines: `tail -10`.
#[test]
fn test_obsolete_syntax_small_file() {
    new_ucmd!()
        .args(&["-10"])
        .pipe_in("a\nb\nc\nd\ne\n")
        .succeeds()
        .stdout_is("a\nb\nc\nd\ne\n");
}

/// Test for obsolete syntax `tail -0 FILE`: print nothing and exit cleanly.
#[test]
fn test_obsolete_syntax_zero_lines_file() {
    new_ucmd!().args(&["-0", FOOBAR_TXT]).succeeds().no_output();
}

/// Test for reading all lines, specified by `tail -n +0`.
#[test]
fn test_positive_zero_lines() {
    let ts = TestScenario::new(util_name!());
    ts.ucmd()
        .args(&["-n", "+0"])
        .pipe_in("a\nb\nc\nd\ne\n")
        .succeeds()
        .stdout_is("a\nb\nc\nd\ne\n");
    ts.ucmd()
        .args(&["-n", "0"])
        .pipe_in("a\nb\nc\nd\ne\n")
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();
}

#[test]
fn test_invalid_num() {
    // gvnix: GNU quotes the argument with its `quote()` (‘…’ in the container's locale),
    // and a count above `uintmax_t` is refused rather than saturated — both are what the
    // reference does, measured with `cargo xtask gnu-run tail -- -c 1Y …`.
    new_ucmd!()
        .args(&["-c", "1024R", "emptyfile.txt"])
        .fails()
        .stderr_str()
        .starts_with("tail: invalid number of bytes: \u{2018}1024R\u{2019}");
    new_ucmd!()
        .args(&["-n", "1024R", "emptyfile.txt"])
        .fails()
        .stderr_str()
        .starts_with("tail: invalid number of lines: \u{2018}1024R\u{2019}");
    new_ucmd!()
        .args(&["-c", "1Y"])
        .pipe_in("x")
        .ignore_stdin_write_error()
        .fails_with_code(1)
        .stderr_contains("invalid number of bytes: \u{2018}1Y\u{2019}");
    new_ucmd!()
        .args(&["-n", "1Y"])
        .pipe_in("x\n")
        .ignore_stdin_write_error()
        .fails_with_code(1)
        .stderr_contains("invalid number of lines: \u{2018}1Y\u{2019}");
    new_ucmd!()
        .args(&["-c", "-\u{b3}"])
        .fails()
        .stderr_str()
        .starts_with("tail: invalid number of bytes: \u{2018}\u{b3}\u{2019}");
}

#[test]
fn test_lowercase_multiplier_suffixes_rejected() {
    // GNU accepts a lowercase suffix only for "k" and "m"; every other
    // multiplier must be uppercase. "b" is bare-only (no B/iB/D form).
    for suffix in ["g", "t", "p", "e", "z", "y", "r", "q"] {
        new_ucmd!()
            .args(&["-c", &format!("2{suffix}")])
            .fails()
            .stderr_str()
            .starts_with(&format!(
                "tail: invalid number of bytes: \u{2018}2{suffix}\u{2019}"
            ));
        new_ucmd!()
            .args(&["-n", &format!("2{suffix}")])
            .fails()
            .stderr_str()
            .starts_with(&format!(
                "tail: invalid number of lines: \u{2018}2{suffix}\u{2019}"
            ));
    }
}

#[test]
fn test_accepted_multiplier_suffixes() {
    for suffix in [
        "b", "k", "m", "K", "M", "G", "T", "P", "E", "Z", "Y", "R", "Q", "kB", "KiB", "kD", "MiB",
        "GB",
    ] {
        // gvnix: `1Z`, `1Y`, `1R`, `1Q` do not fit a `uintmax_t` multiplied out, so the
        // reference refuses them (measured); the rest are accepted sizes.
        let expect_ok = !matches!(suffix, "Z" | "Y" | "R" | "Q");
        let r = new_ucmd!()
            .args(&["-c", &format!("1{suffix}")])
            .pipe_in("x")
            .ignore_stdin_write_error()
            .run();
        if expect_ok {
            assert_eq!(r.code(), 0, "{suffix}");
        } else {
            assert_eq!(r.code(), 1, "{suffix}");
            assert!(
                r.stderr_str().starts_with(&format!(
                    "tail: invalid number of bytes: \u{2018}1{suffix}\u{2019}"
                )),
                "{suffix}: {}",
                r.stderr_str()
            );
        }
    }
}

#[test]
fn test_oversized_num() {
    const BIG: &str = "99999999999999999999999999999";
    const DATA: &str = "abcd";
    // gvnix: a count that does not fit a `uintmax_t` is the reference's own error
    // (`invalid number of bytes: ‘…’: Value too large for defined data type`, exit 1),
    // measured with `cargo xtask gnu-run tail -- -c <BIG>`.
    for (flag, input) in [("-c", DATA), ("-n", "a\nb\n")] {
        new_ucmd!()
            .args(&[flag, BIG])
            .pipe_in(input)
            .ignore_stdin_write_error()
            .fails_with_code(1)
            .stderr_contains(format!(
                "invalid number of {}",
                if flag == "-c" { "bytes" } else { "lines" }
            ));
    }
    // +<big>: skip beyond input (empty output) — also out of range for the reference.
    for flag in ["-c", "-n"] {
        new_ucmd!()
            .args(&[flag, &format!("+{BIG}")])
            .pipe_in(DATA)
            .ignore_stdin_write_error()
            .fails_with_code(1);
    }
    // Obsolete syntax: `tail.c` reports the whole argument with ERANGE.
    for arg in [format!("+{BIG}c"), format!("-{BIG}c")] {
        new_ucmd!()
            .arg(&arg)
            .pipe_in(DATA)
            .ignore_stdin_write_error()
            .fails_with_code(1)
            .stderr_contains("invalid number");
    }
}

// `tail -c +N` on a seekable file larger than the block size seeks to byte
// `N-1`. An offset past the largest seekable position must not abort the
// process; it should behave like a start beyond the end of the file.
#[test]
fn test_positive_bytes_file_offset_past_seek_limit() {
    let (at, mut ucmd) = at_and_ucmd!();
    // Larger than tail's `sane_blksize` (~4 KiB) so the seek path is taken.
    at.write("big", &"a".repeat(8192));
    ucmd.args(&["-c", "+18446744073709551615", "big"])
        .succeeds()
        .no_stdout();
}

#[test]
fn test_num_with_undocumented_sign_bytes() {
    // tail: '-' is not documented (8.32 man pages)
    // head: '+' is not documented (8.32 man pages)
    const ALPHABET: &str = "abcdefghijklmnopqrstuvwxyz";
    new_ucmd!()
        .args(&["-c", "5"])
        .pipe_in(ALPHABET)
        .succeeds()
        .stdout_is("vwxyz");
    new_ucmd!()
        .args(&["-c", "-5"])
        .pipe_in(ALPHABET)
        .succeeds()
        .stdout_is("vwxyz");
    new_ucmd!()
        .args(&["-c", "+5"])
        .pipe_in(ALPHABET)
        .succeeds()
        .stdout_is("efghijklmnopqrstuvwxyz");
}

#[test]
fn test_retry_warn_without_follow() {
    // Ensure --retry without --follow results in a warning.

    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let file_name = "FILE";
    at.touch(file_name);

    ts.ucmd()
        .arg(file_name)
        .arg("--retry")
        .succeeds()
        .stderr_is("tail: warning: --retry ignored; --retry is useful only when following\n");
}

#[test]
fn test_no_such_file() {
    new_ucmd!()
        .arg("missing")
        .fails_with_code(1)
        .stderr_is("tail: cannot open 'missing' for reading: No such file or directory\n")
        .no_stdout();
}

#[test]
fn test_no_trailing_newline() {
    new_ucmd!().pipe_in("x").succeeds().stdout_only("x");
}

#[test]
fn test_lines_zero_terminated() {
    new_ucmd!()
        .args(&["-z", "-n", "2"])
        .pipe_in("a\0b\0c\0d\0e\0")
        .succeeds()
        .stdout_only("d\0e\0");
    new_ucmd!()
        .args(&["-z", "-n", "+2"])
        .pipe_in("a\0b\0c\0d\0e\0")
        .succeeds()
        .stdout_only("b\0c\0d\0e\0");
}

#[test]
fn test_presume_input_pipe_default() {
    // gvnix: the hook is accepted and changes nothing; there is one reading strategy per
    // input shape (the contract gives no seek on an operand).
    new_ucmd!()
        .arg("---presume-input-pipe")
        .pipe_in_fixture(FOOBAR_TXT)
        .succeeds()
        .stdout_is_fixture("foobar_stdin_default.expected")
        .no_stderr();
}

#[test]
#[cfg(not(windows))]
fn test_fifo() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkfifo("FIFO");

    let mut p = ts.ucmd().arg("FIFO").run_no_wait();
    p.make_assertion_with_delay(500).is_alive();
    p.kill().make_assertion().with_all_output().no_output();

    // gvnix: the `-f`/`-F` half of this test is follow mode, which is M5 (spec card §2);
    // the plain read of an empty FIFO (open blocks until a writer appears) is here.
}

#[test]
fn test_pipe_when_lines_option_value_is_higher_than_contained_lines() {
    let test_string = "a\nb\n";
    for n in ["3", "4", "999"] {
        new_ucmd!()
            .args(&["-n", n])
            .pipe_in(test_string)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only(test_string);
    }
    for n in ["+3", "+4", "+999"] {
        new_ucmd!()
            .args(&["-n", n])
            .pipe_in(test_string)
            .ignore_stdin_write_error()
            .succeeds()
            .no_output();
    }
}

#[test]
fn test_pipe_when_negative_lines_option_given_no_newline_at_eof() {
    let test_string = "a\nb";

    new_ucmd!()
        .args(&["-n", "0"])
        .pipe_in(test_string)
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();

    new_ucmd!()
        .args(&["-n", "1"])
        .pipe_in(test_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only("b");

    new_ucmd!()
        .args(&["-n", "2"])
        .pipe_in(test_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only("a\nb");
}

#[test]
fn test_pipe_when_positive_lines_option_given_no_newline_at_eof() {
    let test_string = "a\nb";

    for n in ["+0", "+1"] {
        new_ucmd!()
            .args(&["-n", n])
            .pipe_in(test_string)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only("a\nb");
    }

    new_ucmd!()
        .args(&["-n", "+2"])
        .pipe_in(test_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only("b");
}

#[test]
fn test_pipe_when_lines_option_given_multibyte_utf8_characters() {
    // the test string consists of from left to right a 4-byte,3-byte,2-byte,1-byte
    // utf-8 character
    let test_string = "\u{1d160}\n\u{2eef}\n\u{192}\na";

    for (n, want) in [
        ("+0", test_string),
        ("+2", "\u{2eef}\n\u{192}\na"),
        ("+3", "\u{192}\na"),
        ("+4", "a"),
    ] {
        new_ucmd!()
            .args(&["-n", n])
            .pipe_in(test_string)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only(want);
    }

    new_ucmd!()
        .args(&["-n", "+5"])
        .pipe_in(test_string)
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();

    for (n, want) in [
        ("-4", test_string),
        ("-3", "\u{2eef}\n\u{192}\na"),
        ("-2", "\u{192}\na"),
        ("-1", "a"),
    ] {
        new_ucmd!()
            .args(&["-n", n])
            .pipe_in(test_string)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only(want);
    }

    // gvnix: `-n -0` is the count 0 (the reference drops one leading `-`), so nothing.
    new_ucmd!()
        .args(&["-n", "-0"])
        .pipe_in(test_string)
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();
}

/// The counts just around a chunk boundary. `CHUNK_BUFFER_SIZE` is upstream's 8 KiB
/// read buffer; gvnix reads through the core, whose chunk is 128 KiB, so both sizes are
/// exercised (`// gvnix:` the second half of each test).
const UPSTREAM_BUFFER: usize = 8192;
const GVNIX_CHUNK: usize = 131072;

#[test]
fn test_pipe_when_lines_option_given_input_size_is_equal_to_buffer_size_no_newline_at_eof() {
    for size in [UPSTREAM_BUFFER, GVNIX_CHUNK] {
        let random_string = gvnix_test::random::RandomizedString::generate(
            gvnix_test::random::AlphanumericNewline,
            size,
        );
        // no trailing newline: drop it if the generator produced one
        let random_string = random_string.trim_end_matches('\n').to_string();
        let rs = random_string.as_str();

        let mut lines: Vec<&str> = rs.split('\n').collect();
        if lines.len() > 3 {
            let want: String = lines[lines.len() - 3..].join("\n") + "\n";
            let want = want.trim_end_matches('\n').to_string();
            new_ucmd!()
                .args(&["-n", "3"])
                .pipe_in(rs)
                .ignore_stdin_write_error()
                .succeeds()
                .stdout_only(&want);
        }
        lines.reverse();
        lines.truncate(1);
        let last = lines.first().copied().unwrap_or("");
        new_ucmd!()
            .args(&["-n", "1"])
            .pipe_in(rs)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only(last);
    }
}

#[test]
fn test_pipe_when_lines_option_given_input_size_is_equal_to_buffer_size() {
    for size in [UPSTREAM_BUFFER, GVNIX_CHUNK] {
        let random_string = gvnix_test::random::RandomizedString::generate(
            gvnix_test::random::AlphanumericNewline,
            size,
        );
        let rs = random_string.as_str();
        let lines: Vec<&str> = rs.split_inclusive('\n').collect();
        if lines.len() < 3 {
            continue;
        }
        let want3: String = lines[lines.len() - 3..].concat();
        let want1: String = lines[lines.len() - 1..].concat();
        new_ucmd!()
            .args(&["-n", "3"])
            .pipe_in(rs)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only(&want3);
        new_ucmd!()
            .args(&["-n", "1"])
            .pipe_in(rs)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only(&want1);
        new_ucmd!()
            .args(&["-c", "+0"])
            .pipe_in(rs)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only(rs);
    }
}

#[test]
fn test_pipe_when_lines_option_given_input_size_is_one_byte_greater_than_buffer_size() {
    for size in [UPSTREAM_BUFFER + 1, GVNIX_CHUNK + 1] {
        let random_string = gvnix_test::random::RandomizedString::generate(
            gvnix_test::random::AlphanumericNewline,
            size,
        );
        let rs = random_string.as_str();
        let lines: Vec<&str> = rs.split_inclusive('\n').collect();
        if lines.len() < 2 {
            continue;
        }
        let want: String = lines[lines.len() - 2..].concat();
        new_ucmd!()
            .args(&["-n", "2"])
            .pipe_in(rs)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only(&want);
        // the last line is complete, so `-n 1` is just it
        let want1: String = lines[lines.len() - 1..].concat();
        new_ucmd!()
            .args(&["-n", "1"])
            .pipe_in(rs)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only(&want1);
    }
}

#[test]
fn test_pipe_when_lines_option_given_input_size_has_multiple_size_of_buffer_size() {
    for size in [UPSTREAM_BUFFER * 3, GVNIX_CHUNK * 3] {
        let random_string = gvnix_test::random::RandomizedString::generate(
            gvnix_test::random::AlphanumericNewline,
            size,
        );
        let rs = random_string.as_str();
        // `-n +2` skips one line: the answer is everything after the first newline.
        let want = rs.split_once('\n').map(|(_, rest)| rest).unwrap_or("");
        new_ucmd!()
            .args(&["-n", "+2"])
            .pipe_in(rs)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only(want);
        // the last N bytes of a stream that spans chunks
        let tail = &rs.as_bytes()[rs.len() - 1000..];
        new_ucmd!()
            .args(&["-c", "1000"])
            .pipe_in(rs)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only_bytes(tail);
        let from = &rs.as_bytes()[1000..];
        new_ucmd!()
            .args(&["-c", "+1001"])
            .pipe_in(rs)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only_bytes(from);
    }
}

#[test]
fn test_pipe_when_bytes_option_value_is_higher_than_contained_bytes() {
    let test_string = "a\nb";
    for n in ["4", "5", "999", "-4", "-5", "-999"] {
        new_ucmd!()
            .args(&["-c", n])
            .pipe_in(test_string)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only(test_string);
    }
    for n in ["+4", "+5", "+999"] {
        new_ucmd!()
            .args(&["-c", n])
            .pipe_in(test_string)
            .ignore_stdin_write_error()
            .succeeds()
            .no_output();
    }
}

#[test]
fn test_pipe_when_bytes_option_given_multibyte_utf8_characters() {
    // the test string consists of from left to right a 4-byte,3-byte,2-byte,1-byte utf-8 character
    let test_string = "\u{1d160}\u{2eef}\u{192}a";
    for n in ["4", "-4"] {
        new_ucmd!()
            .args(&["-c", n])
            .pipe_in(test_string)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only_bytes(&test_string.as_bytes()[test_string.len() - 4..]);
    }
    for n in ["1", "-1"] {
        new_ucmd!()
            .args(&["-c", n])
            .pipe_in(test_string)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only("a");
    }
    // gvnix: bytes, not characters: `+5` skips 4 bytes of the first character.
    new_ucmd!()
        .args(&["-c", "+5"])
        .pipe_in(test_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only_bytes(&test_string.as_bytes()[4..]);
    new_ucmd!()
        .args(&["-c", "+0"])
        .pipe_in(test_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only(test_string);
}

#[test]
fn test_pipe_when_bytes_option_given_input_size_is_equal_to_buffer_size() {
    let random_string = gvnix_test::random::RandomizedString::generate(
        gvnix_test::random::AlphanumericNewline,
        UPSTREAM_BUFFER,
    );
    let random_string = random_string.as_str();

    new_ucmd!()
        .args(&["-c", "+0"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only(random_string);

    let expected = &random_string.as_bytes()[1..];
    new_ucmd!()
        .args(&["-c", "+2"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only_bytes(expected);

    new_ucmd!()
        .args(&["-c", "-0"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();

    let expected = &random_string.as_bytes()[1..];
    new_ucmd!()
        .args(&["-c", "-8191"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only_bytes(expected);

    new_ucmd!()
        .args(&["-c", "-8192"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only_bytes(random_string);

    new_ucmd!()
        .args(&["-c", "-8193"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only_bytes(random_string);

    let expected = &random_string.as_bytes()[UPSTREAM_BUFFER - 1..];
    new_ucmd!()
        .args(&["-c", "-1"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only_bytes(expected);

    // gvnix: the same at the core's own chunk size, where the ring spans two chunks.
    let big = gvnix_test::random::RandomizedString::generate(
        gvnix_test::random::AlphanumericNewline,
        GVNIX_CHUNK,
    );
    let big = big.as_str();
    let want = &big.as_bytes()[GVNIX_CHUNK - 100..];
    new_ucmd!()
        .args(&["-c", "100"])
        .pipe_in(big)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only_bytes(want);
}

#[test]
fn test_pipe_when_bytes_option_given_input_size_is_one_byte_greater_than_buffer_size() {
    let random_string = gvnix_test::random::RandomizedString::generate(
        gvnix_test::random::AlphanumericNewline,
        UPSTREAM_BUFFER + 1,
    );
    let random_string = random_string.as_str();

    new_ucmd!()
        .args(&["-c", "+0"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only(random_string);

    let expected = &random_string.as_bytes()[1..];
    new_ucmd!()
        .args(&["-c", "+2"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only_bytes(expected);

    new_ucmd!()
        .args(&["-c", "-0"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();

    let expected = &random_string.as_bytes()[UPSTREAM_BUFFER..];
    new_ucmd!()
        .args(&["-c", "-1"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only_bytes(expected);

    let expected = &random_string.as_bytes()[1..];
    new_ucmd!()
        .args(&["-c", "-8192"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only_bytes(expected);

    new_ucmd!()
        .args(&["-c", "-8193"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only(random_string);
}

#[test]
#[cfg(not(windows))]
fn test_pipe_when_bytes_option_given_input_size_has_multiple_size_of_buffer_size() {
    let random_string = gvnix_test::random::RandomizedString::generate(
        gvnix_test::random::AlphanumericNewline,
        UPSTREAM_BUFFER * 3,
    );
    let random_string = random_string.as_str();

    new_ucmd!()
        .args(&["-c", "+0"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only(random_string);

    new_ucmd!()
        .args(&["-c", "-0"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();

    for (arg, at) in [
        ("+8193", 8192usize),
        ("+8194", 8193),
        ("+16385", 16384),
        ("+16386", 16385),
        ("-8192", 16384),
        ("-8193", 16383),
        ("-16384", 8192),
        ("-16385", 8191),
    ] {
        let expected = &random_string.as_bytes()[at..];
        new_ucmd!()
            .args(&["-c", arg])
            .pipe_in(random_string)
            .ignore_stdin_write_error()
            .succeeds()
            .stdout_only_bytes(expected);
    }

    new_ucmd!()
        .args(&["-c", "-24576"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only(random_string);
}

#[test]
fn test_seek_bytes_backward_outside_file() {
    new_ucmd!()
        .arg("-c")
        .arg("100")
        .arg(FOOBAR_TXT)
        .succeeds()
        .stdout_is_fixture(FOOBAR_TXT);
}

#[test]
fn test_seek_bytes_forward_outside_file() {
    new_ucmd!()
        .arg("-c")
        .arg("+100")
        .arg(FOOBAR_TXT)
        .succeeds()
        .no_output();
}

// Some basic tests for ---presume-input-pipe. These tests build upon the
// debug_assert in bounded tail to detect that we're using the bounded_tail in
// case the option is given on command line.
#[cfg(all(not(target_os = "android"), not(windows)))] // FIXME:
#[test]
fn test_args_when_presume_input_pipe_given_input_is_pipe() {
    let random_string = gvnix_test::random::RandomizedString::generate(
        gvnix_test::random::AlphanumericNewline,
        1000,
    );
    let random_string = random_string.as_str();

    new_ucmd!()
        .args(&["---presume-input-pipe", "-c", "-0"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();

    new_ucmd!()
        .args(&["---presume-input-pipe", "-c", "+0"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only(random_string);

    new_ucmd!()
        .args(&["---presume-input-pipe", "-n", "-0"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();

    new_ucmd!()
        .args(&["---presume-input-pipe", "-n", "+0"])
        .pipe_in(random_string)
        .ignore_stdin_write_error()
        .succeeds()
        .stdout_only(random_string);
}

#[test]
fn test_args_when_presume_input_pipe_given_input_is_file() {
    let random_string = gvnix_test::random::RandomizedString::generate(
        gvnix_test::random::AlphanumericNewline,
        1000,
    );
    let random_string = random_string.as_str();

    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.write("data", random_string);

    ts.ucmd()
        .args(&["---presume-input-pipe", "-c", "-0", "data"])
        .succeeds()
        .no_output();

    ts.ucmd()
        .args(&["---presume-input-pipe", "-c", "+0", "data"])
        .succeeds()
        .stdout_only(random_string);

    ts.ucmd()
        .args(&["---presume-input-pipe", "-n", "-0", "data"])
        .succeeds()
        .no_output();

    ts.ucmd()
        .args(&["---presume-input-pipe", "-n", "+0", "data"])
        .succeeds()
        .stdout_only(random_string);
}

#[test]
fn test_when_argument_file_is_a_directory() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkdir("dir");

    let expected = "tail: error reading 'dir': Is a directory\n";
    ts.ucmd()
        .arg("dir")
        .fails_with_code(1)
        .stderr_only(expected);
}

// TODO: make this work on windows
#[test]
#[cfg(unix)]
fn test_when_argument_file_is_a_symlink() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    let mut file = at.make_file("target");

    at.relative_symlink_file("target", "link");

    ts.ucmd().args(&["-c", "+0", "link"]).succeeds().no_output();

    let random_string = gvnix_test::random::RandomizedString::generate(
        gvnix_test::random::AlphanumericNewline,
        100,
    );
    let result = file.write_all(random_string.as_bytes());
    assert!(result.is_ok());

    ts.ucmd()
        .args(&["-c", "+0", "link"])
        .succeeds()
        .stdout_only(random_string);
}

// TODO: make this work on windows
#[test]
#[cfg(unix)]
fn test_when_argument_file_is_a_symlink_to_directory_then_error() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("dir");
    at.relative_symlink_file("dir", "dir_link");

    ts.ucmd()
        .arg("dir_link")
        .fails_with_code(1)
        .stderr_only("tail: error reading 'dir_link': Is a directory\n");
}

// TODO: make this work on windows
#[test]
#[cfg(unix)]
fn test_when_argument_file_is_a_faulty_symlink_then_error() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.symlink_file("self", "self");

    // gvnix: with the newline the reference ends its line with (measured).
    let expected = "tail: cannot open 'self' for reading: Too many levels of symbolic links\n";

    ts.ucmd()
        .arg("self")
        .fails_with_code(1)
        .stderr_only(expected);

    at.symlink_file("missing", "broken");

    let expected = "tail: cannot open 'broken' for reading: No such file or directory\n";
    ts.ucmd()
        .arg("broken")
        .fails_with_code(1)
        .stderr_only(expected);
}

#[test]
#[cfg(unix)]
fn test_when_argument_file_is_non_existent_unix_socket_address_then_error() {
    use std::os::unix::net;

    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    let socket = "socket";

    // We only bind to create the socket file but do not listen
    let result = net::UnixListener::bind(at.plus(socket));
    assert!(result.is_ok());

    let expected_stderr =
        format!("tail: cannot open '{socket}' for reading: No such device or address\n");

    ts.ucmd()
        .arg(socket)
        .fails_with_code(1)
        .stderr_only(&expected_stderr);

    let path = "file";
    let mut file = at.make_file(path);

    let random_string = gvnix_test::random::RandomizedString::generate(
        gvnix_test::random::AlphanumericNewline,
        100,
    );
    let result = file.write_all(random_string.as_bytes());
    assert!(result.is_ok());

    let expected_stdout = [format!("==> {path} <=="), random_string].join("\n");
    ts.ucmd()
        .args(&["-c", "+0", path, socket])
        .fails_with_code(1)
        .stdout_is(&expected_stdout)
        .stderr_is(&expected_stderr);

    // tail does not stop processing files when having encountered a "No such
    // device or address" error.
    ts.ucmd()
        .args(&["-c", "+0", socket, path])
        .fails()
        .stdout_is(&expected_stdout)
        .stderr_is(&expected_stderr);
}

#[test]
fn test_when_argument_files_are_simple_combinations_of_stdin_and_regular_file() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.touch("empty");
    at.write("data", "file data");
    at.write("fifo", "fifo data");

    // stdin is a regular file here, so one descriptor is shared by both `-` operands.
    let expected = "==> standard input <==\n\
                fifo data\n\
                ==> empty <==\n";
    scene
        .ucmd()
        .args(&["-c", "+0", "-", "empty"])
        .set_stdin(File::open(at.plus("fifo")).unwrap())
        .succeeds()
        .stdout_only(expected);

    let expected = "==> standard input <==\n\
                \n\
                ==> empty <==\n";
    scene
        .ucmd()
        .args(&["-c", "+0", "-", "empty"])
        .pipe_in("")
        .succeeds()
        .stdout_only(expected);

    let expected = "==> empty <==\n\
                \n\
                ==> standard input <==\n";
    scene
        .ucmd()
        .args(&["-c", "+0", "empty", "-"])
        .pipe_in("")
        .succeeds()
        .stdout_only(expected);

    let expected = "==> empty <==\n\
                \n\
                ==> standard input <==\n\
                fifo data";
    scene
        .ucmd()
        .args(&["-c", "+0", "empty", "-"])
        .set_stdin(File::open(at.plus("fifo")).unwrap())
        .succeeds()
        .stdout_only(expected);

    let expected = "==> standard input <==\n\
                pipe data\n\
                ==> data <==\n\
                file data";
    scene
        .ucmd()
        .args(&["-c", "+0", "-", "data"])
        .pipe_in("pipe data")
        .succeeds()
        .stdout_only(expected);

    let expected = "==> data <==\n\
                file data\n\
                ==> standard input <==\n\
                pipe data";
    scene
        .ucmd()
        .args(&["-c", "+0", "data", "-"])
        .pipe_in("pipe data")
        .succeeds()
        .stdout_only(expected);

    let expected = "==> standard input <==\n\
                pipe data\n\
                ==> standard input <==\n";
    scene
        .ucmd()
        .args(&["-c", "+0", "-", "-"])
        .pipe_in("pipe data")
        .succeeds()
        .stdout_only(expected);

    // gvnix: with a *file* on stdin the two `-` operands share one descriptor, and the
    // first reads it to the end, so the second prints nothing after its header — the
    // same answer the reference gives (04 §5, api-0.14/0.15). Upstream's expectation
    // repeats the data.
    let expected = "==> standard input <==\n\
                fifo data\n\
                ==> standard input <==\n";
    scene
        .ucmd()
        .args(&["-c", "+0", "-", "-"])
        .set_stdin(File::open(at.plus("fifo")).unwrap())
        .succeeds()
        .stdout_only(expected);
}

#[test]
fn test_args_when_settings_check_warnings_then_shows_warnings() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let file_data = "file data\n";
    at.write("data", file_data);

    let expected_stdout = format!(
        "tail: warning: --retry ignored; --retry is useful only when following\n\
        {file_data}"
    );
    scene
        .ucmd()
        .args(&["--retry", "data"])
        .stderr_to_stdout()
        .succeeds()
        .stdout_only(expected_stdout);

    // gvnix: `--pid=0` is GNU's "no pid": `if (pid && !forever)` is false, so there is
    // no warning (measured with `cargo xtask gnu-run tail -- --pid=0 data`).
    scene
        .ucmd()
        .args(&["--pid=0", "data"])
        .stderr_to_stdout()
        .succeeds()
        .stdout_only(file_data);

    let expected_stdout = format!(
        "tail: warning: --retry ignored; --retry is useful only when following\n\
        tail: warning: PID ignored; --pid=PID is useful only when following\n\
        {file_data}"
    );
    scene
        .ucmd()
        .args(&["--pid=1000", "--retry", "data"])
        .stderr_to_stdout()
        .succeeds()
        .stdout_only(&expected_stdout);
    scene
        .ucmd()
        .args(&["--pid=1000", "--pid=1000", "--retry", "data"])
        .stderr_to_stdout()
        .succeeds()
        .stdout_only(expected_stdout);
}

#[test]
fn test_args_sleep_interval_when_illegal_argument_then_usage_error() {
    // gvnix: upstream writes this as an `rstest` case list; the same values, unrolled.
    for sleep_interval in ["x", "-1", "", "1..1", "1e", "0x1", " "] {
        new_ucmd!()
            .args(&["--sleep-interval", sleep_interval])
            .fails_with_code(1)
            .stderr_contains(format!(
                "invalid number of seconds: \u{2018}{sleep_interval}\u{2019}"
            ));
    }
}

#[test]
fn test_tail_obsolete_plus_bytes() {
    let scene = TestScenario::new(util_name!());
    scene
        .ucmd()
        .arg("+2c")
        .pipe_in("wxyz")
        .succeeds()
        .stdout_only("xyz");
    scene
        .ucmd()
        .arg("+8c")
        .pipe_in("wxyz")
        .succeeds()
        .stdout_only("");
    // `+c` *is* the obsolete form: the reference's `!p[p[0] == 'c']` guard is in the
    // `-` branch only, so `+c` from-starts at the default ten — nine bytes skipped.
    scene
        .ucmd()
        .arg("+c")
        .pipe_in(format!("x{}z", "y".repeat(10)))
        .succeeds()
        .stdout_only("yyz");
}

#[test]
fn test_tail_obsolete_bytes() {
    let scene = TestScenario::new(util_name!());
    scene
        .ucmd()
        .arg("-1c")
        .pipe_in("wxyz")
        .succeeds()
        .stdout_only("z");
    scene
        .ucmd()
        .arg("-9c")
        .pipe_in("wxyz")
        .succeeds()
        .stdout_only("wxyz");
    scene
        .ucmd()
        .arg("-12c")
        .pipe_in(format!("x{}z", "y".repeat(12)))
        .succeeds()
        .stdout_only(format!("{}z", "y".repeat(11)));
}

#[test]
fn test_tail_obsolete_lines() {
    let scene = TestScenario::new(util_name!());
    scene
        .ucmd()
        .arg("-1l")
        .pipe_in("x")
        .succeeds()
        .stdout_only("x");
    scene
        .ucmd()
        .arg("-1l")
        .pipe_in("x\ny\n")
        .succeeds()
        .stdout_only("y\n");
    scene
        .ucmd()
        .arg("-1l")
        .pipe_in("x\ny")
        .succeeds()
        .stdout_only("y");
    scene
        .ucmd()
        .arg("-l")
        .pipe_in(format!("x{}z", "y\n".repeat(10)))
        .succeeds()
        .stdout_only(format!("{}z", "y\n".repeat(9)));
}

#[test]
fn test_tail_obsolete_plus_lines() {
    let scene = TestScenario::new(util_name!());
    scene
        .ucmd()
        .arg("+1l")
        .pipe_in("x\ny\n")
        .succeeds()
        .stdout_only("x\ny\n");
    scene
        .ucmd()
        .arg("+2l")
        .pipe_in("x\ny\n")
        .succeeds()
        .stdout_only("y\n");
    scene
        .ucmd()
        .arg("+l")
        .pipe_in(format!("x\n{}z", "y\n".repeat(10)))
        .succeeds()
        .stdout_only("y\ny\nz");
}

#[test]
fn test_tail_obsolete_number() {
    let scene = TestScenario::new(util_name!());
    scene
        .ucmd()
        .arg("-1")
        .pipe_in("x")
        .succeeds()
        .stdout_only("x");
    scene
        .ucmd()
        .arg("-1")
        .pipe_in("x\ny\n")
        .succeeds()
        .stdout_only("y\n");
    scene
        .ucmd()
        .arg("-1")
        .pipe_in("x\ny")
        .succeeds()
        .stdout_only("y");
}

#[test]
fn test_tail_obsolete_plus_number() {
    let scene = TestScenario::new(util_name!());
    scene
        .ucmd()
        .arg("+1")
        .pipe_in("x\ny\n")
        .succeeds()
        .stdout_only("x\ny\n");
    scene
        .ucmd()
        .arg("+2")
        .pipe_in("x\ny\n")
        .succeeds()
        .stdout_only("y\n");
}

#[test]
fn test_tail_obsolete_blocks() {
    let scene = TestScenario::new(util_name!());
    scene
        .ucmd()
        .arg("-b")
        .pipe_in("x\n".repeat(512 * 10 / 2 + 1))
        .succeeds()
        .stdout_only("x\n".repeat(512 * 10 / 2));
}

#[test]
fn test_tail_obsolete_error_cases() {
    let scene = TestScenario::new(util_name!());
    scene
        .ucmd()
        .arg("+cl")
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("tail: cannot open '+cl' for reading: No such file or directory\n");
    scene
        .ucmd()
        .arg("-cl")
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("tail: invalid number of bytes: \u{2018}l\u{2019}\n");
    scene
        .ucmd()
        .arg("+2cz")
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("tail: cannot open '+2cz' for reading: No such file or directory\n");
    scene
        .ucmd()
        .arg("-2cX")
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("tail: option used in invalid context -- 2\n");
    // gvnix: a count above `uintmax_t` is the reference's own error, not a clamp
    // (measured: `cargo xtask gnu-run tail -- -c99999999999999999999`).
    scene
        .ucmd()
        .arg("-c99999999999999999999")
        .pipe_in("x")
        .ignore_stdin_write_error()
        .fails_with_code(1)
        .stderr_contains("invalid number of bytes: \u{2018}99999999999999999999\u{2019}");
    // The reference's answer depends on how the argument is spelled, and we agree with
    // both: as one argument the option's value is ` --` (a space is skipped by
    // `strtoumax`, but the message quotes the whole thing); as two arguments the value
    // is `--` and `tail.c` strips one `-` first.
    scene
        .ucmd()
        .arg("-c --")
        .ignore_stdin_write_error()
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("tail: invalid number of bytes: \u{2018} --\u{2019}\n");
    scene
        .ucmd()
        .args(&["-c", "--"])
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("tail: invalid number of bytes: \u{2018}-\u{2019}\n");
    scene
        .ucmd()
        .arg("-5cz")
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("tail: option used in invalid context -- 5\n");
    // Obsolete-syntax numbers: `tail.c` hands the digits *with* the `b` to
    // `xstrtoumax`, so the product overflowing `uintmax_t` is an error naming the whole
    // argument (measured), not a clamp.
    for arg in ["-9999999999999999999b", "-999999999999999999999b"] {
        scene
            .ucmd()
            .arg(arg)
            .pipe_in("x")
            .ignore_stdin_write_error()
            .fails_with_code(1)
            .stderr_contains(format!("invalid number: \u{2018}{arg}\u{2019}"));
    }
}

#[test]
#[cfg(unix)]
fn test_obsolete_encoding_unix() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let scene = TestScenario::new(util_name!());
    let invalid_utf8_arg = OsStr::from_bytes(&[b'-', INVALID_UTF8, b'b']);

    // gvnix: the reference quotes the raw byte of the argument in its own message
    // (`invalid option – ‘\200’`, measured with `cargo xtask gnu-run tail -- $'-\x80b'`).
    // Our message comes from the core's clap fallback, whose context value is a `String`,
    // so the byte reaches it as U+FFFD (`NOTES.md`, "Known differences from GNU"). The
    // shape that is checkable from here is the status and the one message.
    scene
        .ucmd()
        .arg(invalid_utf8_arg)
        .fails_with_code(1)
        .no_stdout()
        .stderr_contains("invalid option");
}

#[test]
fn test_when_piped_input_then_no_broken_pipe() {
    let ts = TestScenario::new("tail");
    for i in 0..1000 {
        let _ = i;
        let test_string = "a\nb\n";
        ts.ucmd()
            .args(&["-n", "0"])
            .pipe_in(test_string)
            // `-n 0` reads nothing, so the child can exit before this write: the point of
            // the test is that the child neither faults nor reports a broken pipe.
            .ignore_stdin_write_error()
            .succeeds()
            .no_output();
    }
}

#[test]
#[cfg(unix)]
fn test_when_output_closed_then_no_broken_pipe() {
    let (at, mut cmd) = at_and_ucmd!();
    at.make_file("input").set_len(10_000_000).unwrap();

    let mut child = cmd
        .args(&["-c", "10000000", "input"])
        .set_stdout(Stdio::piped())
        .run_no_wait();
    // Dropping the stdout should not lead to an error.
    // The "Broken pipe" error should be silently ignored.
    child.close_stdout();
    // gvnix: the core reports a stdout whose reader went away as 141, what SIGPIPE gives
    // a GNU tool (04 §4); the applet stops on `Flow::Stop` and never faults.
    child.wait().unwrap().code_is(141);
}

#[test]
fn test_child_when_run_with_stderr_to_stdout() {
    let ts = TestScenario::new("tail");
    let at = &ts.fixtures;

    at.write("data", "file data\n");

    let expected_stdout = "==> data <==\n\
                                file data\n\
                                tail: cannot open 'missing' for reading: No such file or directory\n";
    ts.ucmd()
        .args(&["data", "missing"])
        .stderr_to_stdout()
        .fails()
        .stdout_only(expected_stdout);
}

#[cfg(target_os = "linux")]
#[test]
fn test_failed_write_is_reported() {
    // gvnix: the *core* reports a failed stdout write (04 §4) as `tail: write error:
    // <strerror>`, status 1 — the reference's wording differs (`tail: No space left on
    // device`, from `close_stdout`), the status and the errno are the same.
    new_ucmd!()
        .pipe_in("hello")
        .ignore_stdin_write_error()
        .set_stdout(File::create("/dev/full").unwrap())
        .fails()
        .stderr_contains("No space left on device");
}

#[cfg(target_os = "linux")]
#[test]
fn test_failed_write_is_reported_on_seekable_input() {
    let ts = TestScenario::new("tail");
    let at = &ts.fixtures;

    at.write("bigfile", &"x\n".repeat(1_100_000));

    ts.ucmd()
        .arg("bigfile")
        .set_stdout(File::create("/dev/full").unwrap())
        .fails()
        .stderr_contains("No space left on device");
}

// `test_dev_zero` is not ported: `tail -c 1 /dev/zero` does not terminate on the
// reference either (`tail_bytes` falls back to `pipe_bytes` for a non-regular file and
// reads forever); measured — `timeout 3 tail -c 1 /dev/zero` exits 124. It passes in
// uutils only because that seeks a char device to `End(-1)`. See UPSTREAM.md.

#[test]
fn tail_n_lines_with_emoji() {
    new_ucmd!()
        .args(&["-n", "1"])
        .pipe_in("a\n\u{1f490}\n")
        .succeeds()
        .stdout_only("\u{1f490}\n");
}

#[test]
fn test_tail_bytes_exceeds_file_size() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    // Should be > 4096 bytes (block size can vary):
    at.write("test_file.txt", &"x".repeat(5000));

    ts.ucmd()
        .arg("-c")
        .arg("1048576")
        .arg("test_file.txt")
        .succeeds()
        .stdout_only("x".repeat(5000));
}

#[test]
fn test_invalid_count_keeps_its_leading_zeros() {
    // gvnix: the reference quotes the argument as it was typed.
    new_ucmd!()
        .args(&["-n", "00000x"])
        .fails_with_code(1)
        .stderr_is("tail: invalid number of lines: \u{2018}00000x\u{2019}\n");
}

#[test]
fn test_plain_message_when_stderr_is_a_pipe() {
    // gvnix: the reference prints one plain line for a bad count; upstream 0.12 can add a
    // code snippet with a caret under the offending part behind its `feat_diagnostics`
    // feature, which GNU 9.4 does not have.
    new_ucmd!()
        .args(&["-c", "12345x"])
        .fails_with_code(1)
        .stderr_is("tail: invalid number of bytes: \u{2018}12345x\u{2019}\n");
}

#[test]
fn test_no_skip_after_error() {
    // gvnix: reading one operand's failure does not skip the next one (`tail.c` keeps
    // going through its `for` loop over the operands).
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.write("good", "line1\nline2\n");
    at.mkdir("dir");
    ts.ucmd()
        .args(&["-n", "1", "dir", "good"])
        .fails_with_code(1)
        .stdout_is("==> dir <==\n\n==> good <==\nline2\n")
        .stderr_is("tail: error reading 'dir': Is a directory\n");
}

#[test]
#[cfg(target_os = "macos")]
fn test_stdin_redirect_dir_when_target_os_is_macos() {
    // $ mkdir dir
    // $ tail < dir, $ tail - < dir
    // tail: error reading 'standard input': Is a directory

    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkdir("dir");

    ts.ucmd()
        .set_stdin(File::open(at.plus("dir")).unwrap())
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("tail: cannot open 'standard input' for reading: No such file or directory\n");
    ts.ucmd()
        .set_stdin(File::open(at.plus("dir")).unwrap())
        .arg("-")
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("tail: cannot open 'standard input' for reading: No such file or directory\n");
}

#[test]
#[cfg(windows)]
fn test_obsolete_encoding_windows() {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    let scene = TestScenario::new(util_name!());
    let invalid_utf16_arg = OsString::from_wide(&['-' as u16, INVALID_UTF16, 'b' as u16]);

    scene
        .ucmd()
        .arg(invalid_utf16_arg)
        .fails_with_code(1)
        .no_stdout()
        .stderr_contains("invalid option");
}

#[cfg(target_os = "linux")]
#[test]
fn test_failed_warning_write_is_reported() {
    // gvnix: `--pid=0` is no pid for the reference, so no warning is written
    // (`cargo xtask gnu-run tail -- --pid=0 /dev/null` has an empty stderr). A warning
    // that *is* produced, to a stderr that cannot take it, is what this test is about.
    // Neither the reference nor we fail on a stderr write error: `error()` ignores it
    // and the exit status comes from the run itself.
    new_ucmd!()
        .args(&["--pid=1", "/dev/null"])
        .set_stderr(File::create("/dev/full").unwrap())
        .succeeds();
}

#[test]
fn test_bytes_for_funny_unix_files() {
    // Test tail with byte count
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    for file in ["/proc/version", "/sys/kernel/profiling"] {
        if !at.file_exists(file) {
            continue;
        }
        let args = ["--bytes", "1", file];
        // The reference is the oracle here; when it is not available we say so instead
        // of pretending. This is what upstream's `unwrap_or_return!` does.
        let exp_result = match gvnix_test::util::expected_result(&ts, &args) {
            Ok(r) => r,
            Err(msg) => {
                eprintln!("skipping {file}: {msg}");
                return;
            }
        };
        let result = ts.ucmd().args(&args).succeeds();
        result
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str());
    }
}

#[test]
fn test_when_argument_files_are_triple_combinations_of_fifo_pipe_and_regular_file() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.touch("empty");
    at.write("data", "file data");
    at.write("fifo", "fifo data");

    let expected = "==> standard input <==\n\
                \n\
                ==> empty <==\n\
                \n\
                ==> standard input <==\n";

    scene
        .ucmd()
        .args(&["-c", "+0", "-", "empty", "-"])
        .set_stdin(File::open(at.plus("empty")).unwrap())
        .succeeds()
        .stdout_only(expected);

    let expected = "==> standard input <==\n\
                \n\
                ==> empty <==\n\
                \n\
                ==> standard input <==\n";
    scene
        .ucmd()
        .args(&["-c", "+0", "-", "empty", "-"])
        .pipe_in("")
        .stderr_to_stdout()
        .succeeds()
        .stdout_only(expected);

    let expected = "==> standard input <==\n\
                pipe data\n\
                ==> data <==\n\
                file data\n\
                ==> standard input <==\n";
    scene
        .ucmd()
        .args(&["-c", "+0", "-", "data", "-"])
        .pipe_in("pipe data")
        .succeeds()
        .stdout_only(expected);

    // Correct behavior in a sh shell is to remember the file pointer for the fifo, so we
    // don't print the fifo twice. This matches the behavior, if only the pipe is present
    // without fifo (See the test above).

    // windows: tail returns with success although there is an error message present (on
    // some windows systems). This error message comes from `echo` (the line ending
    // `\r\n` indicates that too) which cannot write to the pipe because tail finished
    // before echo was able to write to the pipe.
    #[cfg(windows)]
    let expected = "==> standard input <==\n\
        fifo data\n\
        ==> data <==\n\
        file data\n\
        ==> standard input <==\n\
        (The process tried to write to a nonexistent pipe.\r\n)?";
    #[cfg(unix)]
    let expected = "==> standard input <==\n\
        fifo data\n\
        ==> data <==\n\
        file data\n\
        ==> standard input <==\n";

    #[cfg(windows)]
    let cmd = ["cmd", "/C"];
    #[cfg(unix)]
    let cmd = ["sh", "-c"];

    scene
        .cmd(cmd[0])
        .arg(cmd[1])
        .arg(format!(
            "echo pipe data | {} tail -c +0 - data - < fifo",
            scene.bin_path.display(),
        ))
        .succeeds()
        .stdout_only(expected);

    let expected = "==> standard input <==\n\
                fifo data\n\
                ==> data <==\n\
                file data\n\
                ==> standard input <==\n";
    scene
        .ucmd()
        .args(&["-c", "+0", "-", "data", "-"])
        .set_stdin(File::open(at.plus("fifo")).unwrap())
        .succeeds()
        .stdout_only(expected);
}

// gvnix: the backwards walk over a *file* on stdin (the stage input), which is GNU's
// `file_lines`/`tail_bytes` path and needs an input bigger than one block. The golden
// suites pipe their stdin, so this is the only place the path is covered end to end.
#[test]
fn stdin_file_backwards_walk() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    let mut data: Vec<u8> = Vec::new();
    for i in 0..300_000 {
        data.extend_from_slice(format!("line {i} ").as_bytes());
        data.extend(std::iter::repeat_n(b'x', (i % 23) + 1));
        data.push(b'\n');
    }
    at.write_bytes("data", &data);
    let lines: Vec<&[u8]> = data.split_inclusive(|b| *b == b'\n').collect();
    let last = |k: usize| -> Vec<u8> {
        let k = k.min(lines.len());
        lines[lines.len() - k..].concat()
    };

    for (n, k) in [
        ("1", 1usize),
        ("10", 10),
        ("100000", 100_000),
        ("299999", 299_999),
    ] {
        ts.ucmd()
            .args(&["-n", n])
            .set_stdin(File::open(at.plus("data")).unwrap())
            .succeeds()
            .stdout_only_bytes(last(k));
    }
    // more lines than the file holds
    ts.ucmd()
        .args(&["-n", "300001"])
        .set_stdin(File::open(at.plus("data")).unwrap())
        .succeeds()
        .stdout_only_bytes(&data);
    // the from-start forms on the same input
    ts.ucmd()
        .args(&["-n", "+300000"])
        .set_stdin(File::open(at.plus("data")).unwrap())
        .succeeds()
        .stdout_only_bytes(lines[299_999..].concat());
    ts.ucmd()
        .args(&["-c", "131073"])
        .set_stdin(File::open(at.plus("data")).unwrap())
        .succeeds()
        .stdout_only_bytes(&data[data.len() - 131_073..]);
    ts.ucmd()
        .args(&["-c", "+131072"])
        .set_stdin(File::open(at.plus("data")).unwrap())
        .succeeds()
        .stdout_only_bytes(&data[131_071..]);
    // a count inside the file, and one past its end
    ts.ucmd()
        .args(&["-c", "4000000"])
        .set_stdin(File::open(at.plus("data")).unwrap())
        .succeeds()
        .stdout_only_bytes(&data[data.len() - 4_000_000..]);
    ts.ucmd()
        .args(&["-c", &format!("{}", data.len() + 1000)])
        .set_stdin(File::open(at.plus("data")).unwrap())
        .succeeds()
        .stdout_only_bytes(&data);

    // one unterminated line bigger than a block: it is one line, and its bytes
    let oneline = vec![b'y'; 3 * 1024 * 1024 + 7];
    at.write_bytes("oneline", &oneline);
    ts.ucmd()
        .args(&["-n", "1"])
        .set_stdin(File::open(at.plus("oneline")).unwrap())
        .succeeds()
        .stdout_only_bytes(&oneline);
    ts.ucmd()
        .args(&["-n", "2"])
        .set_stdin(File::open(at.plus("oneline")).unwrap())
        .succeeds()
        .stdout_only_bytes(&oneline);
    ts.ucmd()
        .args(&["-c", "1000"])
        .set_stdin(File::open(at.plus("oneline")).unwrap())
        .succeeds()
        .stdout_only_bytes(&oneline[oneline.len() - 1000..]);

    // a NUL-delimited input, whose last record crosses a block boundary
    let mut nul: Vec<u8> = Vec::new();
    for i in 0..40_000 {
        nul.extend_from_slice(format!("rec{i}").as_bytes());
        nul.push(0);
    }
    at.write_bytes("nul", &nul);
    let recs: Vec<&[u8]> = nul.split_inclusive(|b| *b == 0).collect();
    ts.ucmd()
        .args(&["-z", "-n", "3"])
        .set_stdin(File::open(at.plus("nul")).unwrap())
        .succeeds()
        .stdout_only_bytes(recs[recs.len() - 3..].concat());
}

// ------------------------------------------------------------------ follow mode (M5)

/// `tail.c:2262-2286` (`ignore_fifo_and_pipe`): with `-f`, a pipe or FIFO standard input
/// is not followed, so the run ends after printing the last part of it. Measured against
/// GNU 9.4: `printf 'a\nb\n' | tail -f` prints both lines and exits 0.
#[test]
fn test_follow_stdin_pipe() {
    new_ucmd!()
        .arg("-f")
        .pipe_in_fixture(FOOBAR_TXT)
        .succeeds()
        .stdout_is_fixture("foobar_stdin_default.expected")
        .no_stderr();
    // gvnix: the upstream test expects its own watcher to keep running here; the reference
    // exits, and so do we.
    new_ucmd!()
        .args(&["-f", "-"])
        .pipe_in("x\n")
        .succeeds()
        .stdout_only("x\n");
}

/// `-f` with the stage input redirected from a regular file: it is followed, so the run
/// does not end by itself (upstream asserts the same with a delay and a kill).
#[test]
fn test_stdin_redirect_file_follow() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("f", "foo");
    let mut p = ucmd
        .arg("-f")
        .set_stdin(File::open(at.plus("f")).unwrap())
        .timeout(std::time::Duration::from_millis(900))
        .run_no_wait();
    p.make_assertion_with_delay(500).is_alive();
    p.kill()
        .make_assertion()
        .with_all_output()
        .stdout_only("foo");
}

/// `-f`/`-f -` on a *pipe*: the answer is the same as without following
/// (`test_follow_stdin_pipe`), and the run ends: upstream expects an empty output and a
/// live child there, which is its own watcher, not the reference's.
#[test]
fn test_follow_stdin_descriptor() {
    for args in [vec!["-f", "-"], vec!["-f"]].into_iter() {
        new_ucmd!()
            .args(&args)
            .pipe_in("a\nb\n")
            .succeeds()
            .stdout_only("a\nb\n")
            .no_stderr();
    }
}

/// `--follow=name` needs a name: said before anything is opened or read (tail.c:2352-2354).
#[test]
fn test_follow_name_stdin() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.touch("FILE1");
    at.touch("FILE2");
    ts.ucmd()
        .arg("--follow=name")
        .arg("-")
        .fails_with_code(1)
        .stderr_is("tail: cannot follow '-' by name\n");
    ts.ucmd()
        .arg("--follow=name")
        .arg("FILE1")
        .arg("-")
        .arg("FILE2")
        .fails_with_code(1)
        .stderr_is("tail: cannot follow '-' by name\n");
}

/// Following without `--retry` does not wait for a name to appear, and both modes say
/// `no files remaining` and exit 1 (tail.c:1961-1968, 1288, 1594).
#[test]
fn test_follow_missing() {
    for follow_mode in ["--follow=descriptor", "--follow=name", "--fo=d", "--fo=n"] {
        new_ucmd!()
            .arg(follow_mode)
            .arg("missing")
            .fails_with_code(1)
            .no_stdout()
            .stderr_is(
                "tail: cannot open 'missing' for reading: No such file or directory\n\
                    tail: no files remaining\n",
            );
    }
}

#[test]
fn test_retry_missing_file_error() {
    let ts = TestScenario::new(util_name!());
    ts.ucmd()
        .arg("absent")
        .arg("--retry")
        .fails_with_code(1)
        .stderr_is(
            "tail: warning: --retry ignored; --retry is useful only when following\n\
                tail: cannot open 'absent' for reading: No such file or directory\n",
        );
}

/// `--pid` is `xdectoumax (optarg, 0, PID_T_MAX, "", _("invalid PID"), 0)`
/// (tail.c:2207-2209). The words and the exit status are the reference's, measured with
/// `tail -f --pid=…` on GNU 9.4 — upstream's are Rust's parse errors.
#[test]
fn test_follow_invalid_pid() {
    new_ucmd!()
        .args(&["-f", "--pid=-1234"])
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("tail: invalid PID: ‘-1234’\n");
    new_ucmd!()
        .args(&["-f", "--pid=abc"])
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("tail: invalid PID: ‘abc’\n");
    new_ucmd!()
        .args(&["-f", "--pid", "2147483648"])
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("tail: invalid PID: ‘2147483648’: Value too large for defined data type\n");
}

/// `-n 0` with `-f`: nothing is printed at the start (the reference's "don't read
/// anything" test is `! n_units && ! forever && ! from_start`, so following still follows),
/// and what is appended afterwards is.
#[test]
fn test_n0_with_follow() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("test.txt", "line1\nline2\nline3\n");
    let mut child = ucmd.arg("-n0").arg("-f").arg("test.txt").run_no_wait();
    child.make_assertion_with_delay(500).is_alive();
    at.append(test_file_extra(), "never printed\n");
    at.append("test.txt", "new\n");
    child
        .make_assertion_with_delay(1000)
        .with_current_output()
        .stdout_only("new\n");
    child.kill();
}

fn test_file_extra() -> &'static str {
    "other.txt"
}

/// A directory (or any type following does not work on) with `-f`/`--follow=name`
/// without `--retry`: `IS_TAILABLE_FILE_TYPE` (tail.c:100-101) is false, the name is
/// given up on, and the run ends (tail.c:2002-2011, 1288). Measured against GNU 9.4.
#[test]
fn test_dir_follow() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkdir("DIR");
    for mode in ["--follow=descriptor", "--follow=name"] {
        ts.ucmd()
            .args(&["-s", "0", mode, "DIR"])
            .fails_with_code(1)
            .no_stdout()
            .stderr_is(
                "tail: error reading 'DIR': Is a directory\n\
                    tail: DIR: cannot follow end of this type of file; giving up on this name\n\
                    tail: no files remaining\n",
            );
    }
}

/// With `--retry`, the name is *not* given up on at that point (`f->ignore =
/// ! reopen_inaccessible_files`, tail.c:2008); `recheck` then finds the same untailable
/// file, and only now is the name dropped — with `--follow=descriptor` the run has
/// nothing live and says `no files remaining`; with `-F` it keeps waiting, which the
/// golden case cannot show and `test_capital_f_recovers_after_dir_swap` covers.
#[test]
fn test_dir_follow_retry() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkdir("DIR");
    ts.ucmd()
        .args(&["-s", "0", "--follow=descriptor", "--retry", "DIR"])
        .fails_with_code(1)
        .stderr_is(
            "tail: warning: --retry only effective for the initial open\n\
                tail: error reading 'DIR': Is a directory\n\
                tail: DIR: cannot follow end of this type of file\n\
                tail: no files remaining\n",
        );
}

/// A link stands at the name for a moment and is deleted while `tail` may be looking at it. Each time
/// `tail` says that the name is gone, whichever of its two calls the deletion fell between.
#[test]
#[cfg(target_os = "linux")]
fn test_follow_name_link_deleted_at_any_moment() {
    use std::time::{Duration, Instant};
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.write("target", "V\n");
    at.write("f", "one\n");
    let mut p = ts
        .ucmd()
        .args(&["-s", "0.1", "-F", "f"])
        .set_stdout(Stdio::null())
        .set_stderr(at.make_file("err"))
        .run_no_wait();
    let wait_for = |words: &str, count: usize| {
        let end = Instant::now() + Duration::from_secs(10);
        while at.read("err").matches(words).count() < count {
            assert!(
                Instant::now() < end,
                "{count}. {words:?} is missing: {}",
                at.read("err")
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    p.delay(300);
    for i in 1..=200u32 {
        at.symlink_file("target", "l");
        at.rename("l", "f");
        let end = Instant::now() + Duration::from_micros(u64::from(i % 50) * 4);
        while Instant::now() < end {
            std::hint::spin_loop();
        }
        at.remove("f");
        wait_for("has become inaccessible", i as usize);
        at.write("g", "x\n");
        at.rename("g", "f");
        wait_for("following new file", i as usize);
    }
    p.kill();
}
