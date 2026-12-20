// upstream: tests/by-util/test_unlink.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests"
//! in UPSTREAM.md with the reason.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`) and the places
//! where upstream's expectation is not the pinned GNU's. Each such place is marked
//! `// gvnix:` with the measured reference behaviour (`cargo xtask gnu-run unlink -- …`);
//! the list is in UPSTREAM.md under "Upstream bugs found".
//!
//! Run with `cargo xtask uutils-tests unlink` (it sets `GVNIX_TEST_BIN` to a binary that
//! links every applet in the tree, which is what `TestScenario` runs as `unlink`).

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;

#[test]
fn test_invalid_arg() {
    // GNU 9.4: `unlink --definitely-invalid` is `unrecognized option` + the Try line,
    // exit 1 (measured); upstream expects the same code.
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_unlink_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_unlink_file";

    at.touch(file);

    ucmd.arg(file).succeeds().no_stderr();

    assert!(!at.file_exists(file));
}

#[test]
fn test_unlink_multiple_files() {
    let (at, mut ucmd) = at_and_ucmd!();

    let file_a = "test_unlink_multiple_file_a";
    let file_b = "test_unlink_multiple_file_b";

    at.touch(file_a);
    at.touch(file_b);

    // gvnix: upstream expects `stderr_contains("Usage")`, which is uutils' own usage
    // text. GNU 9.4 (src/unlink.c, after its option loop) says
    // `extra operand ‘b’` + `Try 'unlink --help' for more information.` and exits 1
    // (measured: `cargo xtask gnu-run unlink -- a b`); the first operand is not
    // removed, so the check is on the second one's name instead.
    ucmd.arg(file_a)
        .arg(file_b)
        .fails()
        .stderr_contains("extra operand")
        .stderr_contains("Try 'unlink --help'");

    // and nothing was removed: the operand check comes before the unlink
    assert!(at.file_exists(file_a));
    assert!(at.file_exists(file_b));
}

#[test]
fn test_unlink_directory() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "dir";

    at.mkdir(dir);

    let res = ucmd.arg(dir).fails();
    let stderr = res.stderr_str();
    assert!(
        stderr == "unlink: cannot unlink 'dir': Is a directory\n"
            || stderr == "unlink: cannot unlink 'dir': Permission denied\n",
        "{stderr}"
    );
}

#[test]
fn test_unlink_nonexistent() {
    let file = "test_unlink_nonexistent";

    new_ucmd!()
        .arg(file)
        .fails()
        .stderr_is("unlink: cannot unlink 'test_unlink_nonexistent': No such file or directory\n");
}

#[test]
fn test_unlink_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("foo");
    at.symlink_file("foo", "bar");

    ucmd.arg("bar").succeeds().no_stderr();

    assert!(at.file_exists("foo"));
    assert!(!at.file_exists("bar"));
}

#[test]
#[cfg(target_os = "linux")]
fn test_unlink_non_utf8_paths() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let (at, mut ucmd) = at_and_ucmd!();
    // Create a test file with non-UTF-8 bytes in the name
    let non_utf8_bytes = b"test_\xFF\xFE.txt";
    let non_utf8_name = OsStr::from_bytes(non_utf8_bytes);

    at.touch(non_utf8_name);
    assert!(at.file_exists(non_utf8_name));

    // Test that unlink handles non-UTF-8 file names without crashing
    ucmd.arg(non_utf8_name).succeeds();

    assert!(!at.file_exists(non_utf8_name));
}
