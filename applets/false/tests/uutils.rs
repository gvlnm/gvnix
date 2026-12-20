// upstream: tests/by-util/test_false.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2): copied with only the `uutests`
//! imports changed to `gvnix_test` and the `regex` import to the api's re-export. All 7 tests
//! of `test_false.rs` are ported under their upstream names; the two that pin text upstream
//! words differently (`test_version`, `test_full`) are marked `// gvnix:` and explained in
//! UPSTREAM.md ("Adapted upstream tests").
//! Run with `cargo xtask uutils-tests false`.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_applet_api::prelude::regex::Regex;
use gvnix_test::new_ucmd;
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "netbsd"))]
use std::fs::OpenOptions;

#[test]
fn test_no_args() {
    new_ucmd!().fails().no_output();
}

#[test]
fn test_version() {
    // gvnix: the banner names gvnix and `AppletMeta.version` instead of uutils' version
    // (`true`, `echo` adapt their version test the same way). The behaviour under test —
    // `--version` recognised as the sole argument, one text on stdout, and the run still
    // failing — is unchanged: upstream's `.fails()` stays.
    let re = Regex::new(r"^false \(gvnix, GNU coreutils compatible\) \d+(\.\d+)+\n").unwrap();

    new_ucmd!().args(&["--version"]).fails().stdout_matches(&re);
}

#[test]
fn test_help() {
    // GNU prints its help and exits 1; upstream asserts the text mentions the program name.
    new_ucmd!()
        .args(&["--help"])
        .fails()
        .stdout_contains("false");
}

#[test]
fn test_short_options() {
    for option in ["-h", "-V"] {
        new_ucmd!().arg(option).fails().no_output();
    }
}

#[test]
fn test_extra_args() {
    for option in ["--help", "--version"] {
        new_ucmd!().args(&[option, "test"]).fails().no_output();
    }
}

#[test]
fn test_conflict() {
    new_ucmd!()
        .args(&["--help", "--version"])
        .fails()
        .no_output();
}

#[test]
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "netbsd"))]
fn test_full() {
    // gvnix: the message is GNU's, not uutils'. GNU coreutils 9.4's own `false`, measured on
    // the host's /bin/true, which *is* 9.4:
    //   $ /bin/false --help > /dev/full; echo $?
    //   false: write error: No space left on device
    //   1
    // uutils' `show_error!("{}", strip_errno(&e))` says "false: No space left on device", so
    // this expectation follows GNU (spec card: "Behaviour reference: GNU coreutils 9.4").
    // The applet itself reports nothing: the core's stage writer notices the failed write
    // (NOTES.md, "Known differences from GNU"). `false` exits 1 either way, which is why this
    // case cannot distinguish the two paths — `test_no_args` above is the one that pins the
    // status on a run that prints nothing.
    for option in ["--version", "--help"] {
        let dev_full = OpenOptions::new().write(true).open("/dev/full").unwrap();

        new_ucmd!()
            .arg(option)
            .set_stdout(dev_full)
            .fails()
            .stderr_is("false: write error: No space left on device\n");
    }
}
