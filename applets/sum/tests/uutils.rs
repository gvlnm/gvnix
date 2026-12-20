// upstream: tests/by-util/test_sum.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), same test names, copied except where
//! a `// gvnix:` comment marks an adaptation. `cargo xtask uutils-tests sum` checks that
//! every upstream test is ported here or listed under "Excluded upstream tests" in
//! UPSTREAM.md.
//!
//! Unlike `cksum`, the vendored tree keeps `sum`'s fixtures
//! (`vendor/uutils-coreutils/tests/fixtures/sum/`): the two input files and the six
//! `*.expected` lines. They are copied into `tests/fixtures/sum/` and reused verbatim, so
//! every `stdout_only_fixture`/`pipe_in_fixture` below is upstream's own. Each was checked
//! against the reference (`cargo xtask gnu-run sum -- …` over the same bytes) and gvnix
//! agrees with all six.
//!
//! One upstream test is excluded (`test_filename_proc_self_mem`); UPSTREAM.md gives the
//! reason.
use gvnix_test::{at_and_ucmd, new_ucmd};

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_bsd_single_file() {
    new_ucmd!()
        .arg("lorem_ipsum.txt")
        .succeeds()
        .stdout_only_fixture("bsd_single_file.expected");
}

#[test]
fn test_bsd_multiple_files() {
    new_ucmd!()
        .arg("lorem_ipsum.txt")
        .arg("alice_in_wonderland.txt")
        .succeeds()
        .stdout_only_fixture("bsd_multiple_files.expected");
}

#[test]
fn test_bsd_stdin() {
    new_ucmd!()
        .pipe_in_fixture("lorem_ipsum.txt")
        .succeeds()
        .stdout_only_fixture("bsd_stdin.expected");
}

#[test]
fn test_sysv_single_file() {
    new_ucmd!()
        .arg("-s")
        .arg("lorem_ipsum.txt")
        .succeeds()
        .stdout_only_fixture("sysv_single_file.expected");
}

#[test]
fn test_sysv_multiple_files() {
    new_ucmd!()
        .arg("-s")
        .arg("lorem_ipsum.txt")
        .arg("alice_in_wonderland.txt")
        .succeeds()
        .stdout_only_fixture("sysv_multiple_files.expected");
}

#[test]
fn test_sysv_stdin() {
    new_ucmd!()
        .arg("-s")
        .pipe_in_fixture("lorem_ipsum.txt")
        .succeeds()
        .stdout_only_fixture("sysv_stdin.expected");
}

#[test]
fn test_invalid_file() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("a");

    ucmd.arg("a").fails().stderr_is("sum: a: Is a directory\n");
}

#[test]
fn test_invalid_metadata() {
    let (_, mut ucmd) = at_and_ucmd!();

    ucmd.arg("b")
        .fails()
        .stderr_is("sum: b: No such file or directory\n");
}

// gvnix: upstream gates this on `target_os = "linux"` and ignores it under a WASI runner;
// non-UTF-8 file names are a Unix thing here, so the port keeps the bytes and gates on Unix.
#[cfg(unix)]
#[test]
fn test_sum_non_utf8_paths() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let (at, mut ucmd) = at_and_ucmd!();

    let filename = OsStr::from_bytes(&[0xFF, 0xFE]);
    std::fs::write(at.plus(filename), b"test content").unwrap();

    ucmd.arg(filename).succeeds();
}

#[test]
fn test_filename_ends_with_slash() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("a");

    ucmd.arg("a/")
        .fails_with_code(1)
        .stderr_is("sum: a/: Not a directory\n");
}
