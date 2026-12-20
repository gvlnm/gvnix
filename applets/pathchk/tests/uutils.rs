// upstream: tests/by-util/test_pathchk.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests" in
//! UPSTREAM.md with the reason.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`) and the
//! places where upstream's expectation is not the pinned GNU's or not the pinned
//! uutils' own. Each such place is marked `// gvnix:` with the measured reference
//! behaviour (`cargo xtask gnu-run pathchk -- …`), and the list is in UPSTREAM.md.
//!
//! Run with `cargo xtask uutils-tests pathchk` (it sets `GVNIX_TEST_BIN` to a binary that
//! links every applet in the tree, which is what `TestScenario` runs as `pathchk`).

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_test::new_ucmd;
#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::util_name;
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStringExt;

// gvnix: `libc` is not a dev-dependency here (04 §1); `gvnix_test::nix::libc` is the
// re-export applets use (api-0.7), as in applets/mkfifo/tests/uutils.rs. The two
// constants the upstream tests need: PATH_MAX (4096 on Linux) and FILENAME_MAX (256).
use gvnix_test::nix::libc;

#[test]
#[cfg(unix)]
fn test_no_args() {
    new_ucmd!()
        .fails()
        .no_stdout()
        // gvnix: upstream asserts uucore's own message ("the following required
        // arguments were not provided"); GNU's is this (spec card §7 pitfall 7,
        // measured: `pathchk` alone).
        .stderr_only("pathchk: missing operand\nTry 'pathchk --help' for more information.\n");
}

#[test]
#[cfg(unix)]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
#[cfg(unix)]
fn test_default_mode() {
    // accept some reasonable default
    new_ucmd!().args(&["dir/file"]).succeeds().no_stdout();

    // accept non-portable chars
    new_ucmd!().args(&["dir#/$file"]).succeeds().no_stdout();

    // fail on empty path
    new_ucmd!()
        .args(&[""])
        .fails()
        .stderr_only("pathchk: '': No such file or directory\n");

    new_ucmd!().args(&["", ""]).fails().stderr_only(
        "pathchk: '': No such file or directory\n\
        pathchk: '': No such file or directory\n",
    );

    // fail on long path
    new_ucmd!()
        .args(&["dir".repeat(libc::PATH_MAX as usize + 1)])
        .fails()
        .no_stdout();

    // fail on long filename
    new_ucmd!()
        .args(&[format!(
            "dir/{}",
            "file".repeat(libc::FILENAME_MAX as usize + 1)
        )])
        .fails()
        .no_stdout();
}

#[test]
#[cfg(unix)]
fn test_posix_mode() {
    // accept some reasonable default
    new_ucmd!().args(&["-p", "dir/file"]).succeeds().no_stdout();

    // fail on long path
    new_ucmd!()
        .args(&["-p", "dir".repeat(libc::PATH_MAX as usize + 1).as_str()])
        .fails()
        .no_stdout();

    // fail on long filename
    new_ucmd!()
        .args(&[
            "-p",
            format!("dir/{}", "file".repeat(libc::FILENAME_MAX as usize + 1)).as_str(),
        ])
        .fails()
        .no_stdout();

    // fail on non-portable chars
    new_ucmd!().args(&["-p", "dir#/$file"]).fails().no_stdout();
}

#[test]
#[cfg(unix)]
fn test_posix_special() {
    // accept some reasonable default
    new_ucmd!().args(&["-P", "dir/file"]).succeeds().no_stdout();

    // accept non-portable chars
    new_ucmd!()
        .args(&["-P", "dir#/$file"])
        .succeeds()
        .no_stdout();

    // accept non-leading hyphen
    new_ucmd!()
        .args(&["-P", "dir/file-name"])
        .succeeds()
        .no_stdout();

    // fail on long path
    new_ucmd!()
        .args(&["-P", "dir".repeat(libc::PATH_MAX as usize + 1).as_str()])
        .fails()
        .no_stdout();

    // fail on long filename
    new_ucmd!()
        .args(&[
            "-P",
            format!("dir/{}", "file".repeat(libc::FILENAME_MAX as usize + 1)).as_str(),
        ])
        .fails()
        .no_stdout();

    // fail on leading hyphen char
    new_ucmd!().args(&["-P", "dir/-file"]).fails().no_stdout();

    // fail on empty path
    new_ucmd!().args(&["-P", ""]).fails().no_stdout();
}

#[test]
#[cfg(unix)]
fn test_posix_all() {
    // accept some reasonable default
    new_ucmd!()
        .args(&["-p", "-P", "dir/file"])
        .succeeds()
        .no_stdout();

    // accept non-leading hyphen
    new_ucmd!()
        .args(&["-p", "-P", "dir/file-name"])
        .succeeds()
        .no_stdout();

    // fail on long path
    new_ucmd!()
        .args(&[
            "-p",
            "-P",
            "dir".repeat(libc::PATH_MAX as usize + 1).as_str(),
        ])
        .fails()
        .no_stdout();

    // fail on long filename
    new_ucmd!()
        .args(&[
            "-p",
            "-P",
            format!("dir/{}", "file".repeat(libc::FILENAME_MAX as usize + 1)).as_str(),
        ])
        .fails()
        .no_stdout();

    // fail on non-portable chars
    new_ucmd!()
        .args(&["-p", "-P", "dir#/$file"])
        .fails()
        .no_stdout();

    // fail on leading hyphen char
    new_ucmd!()
        .args(&["-p", "-P", "dir/-file"])
        .fails()
        .no_stdout();

    // fail on empty path
    new_ucmd!()
        .args(&["-p", "-P", ""])
        .fails()
        .stderr_only("pathchk: empty file name\n");
}

#[test]
#[cfg(unix)]
fn test_empty_path_portability_message() {
    // In every portability mode (-p, -P, --portability) GNU reports an empty
    // file name with the program-name prefix and before any filesystem check.
    for flag in ["-p", "-P", "--portability"] {
        new_ucmd!()
            .args(&[flag, ""])
            .fails()
            .stderr_only("pathchk: empty file name\n");
    }
}

#[test]
#[cfg(target_os = "linux")]
fn test_pathchk_non_utf8_paths() {
    let filename = std::ffi::OsString::from_vec(vec![0xFF, 0xFE]);
    new_ucmd!().arg(&filename).succeeds();
}

#[test]
#[cfg(target_os = "linux")]
fn test_not_a_directory_clean() {
    // https://github.com/uutils/coreutils/issues/13888
    // gvnix: the name is looked up, never opened (spec card §1); `/dev/full/` is a
    // character device, so the lookup fails with ENOTDIR and the name is printed
    // unquoted (measured: `pathchk /dev/full/`).
    new_ucmd!()
        .arg("/dev/full/")
        .fails()
        .stderr_is("pathchk: /dev/full/: Not a directory\n");
}

// The tests below are not upstream's; they cover what this applet does with the
// operands upstream does not reach (job 222, G12 review round 1).

#[test]
#[cfg(target_os = "linux")]
fn gvnix_quotef_names_the_error() {
    // GNU quotes the name in a file-system error with `quotef` — only when needed —
    // so a name with a space is quoted and `/dev/full/x` (needs no quoting) is not
    // (measured: `cargo xtask gnu-run pathchk -- '/dev/full/a b'`).
    new_ucmd!()
        .arg("/dev/full/a b")
        .fails()
        .stderr_is("pathchk: '/dev/full/a b': Not a directory\n");
    new_ucmd!()
        .arg("/dev/full/it's")
        .fails()
        .stderr_is("pathchk: \"/dev/full/it's\": Not a directory\n");
    // a name needing no quoting stays bare
    new_ucmd!()
        .arg("/dev/full/x")
        .fails()
        .stderr_is("pathchk: /dev/full/x: Not a directory\n");
}

#[test]
#[cfg(target_os = "linux")]
fn gvnix_invalid_byte_is_quoted_as_gnu_quotes_it() {
    // GNU reports an invalid UTF-8 byte as the single byte, escaped `\ooo` inside
    // the character quoting: `pathchk -p $'a\377'` → `‘\377’` (measured, job 222;
    // the `OsString` is the only way `xtask`'s tests can carry the byte). The name
    // itself is quoted shell-escape-always, as everywhere.
    let filename = std::ffi::OsString::from_vec(b"a\xff".to_vec());
    new_ucmd!().args(&["-p"]).arg(&filename).fails().stderr_is(
        "pathchk: non-portable character \u{2018}\\377\u{2019} in file name 'a'$'\\377'\n",
    );
}
