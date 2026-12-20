// upstream: tests/by-util/test_true.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2): copied with only the `uutests`
//! imports changed to `gvnix_test` and the `regex` import to the api's re-export. All 7 tests
//! of `test_true.rs` are ported under their upstream names; the two that pin text upstream
//! words differently (`test_version`, `test_full`) are marked `// gvnix:` and explained in
//! UPSTREAM.md ("Adapted upstream tests").
//! Run with `cargo xtask uutils-tests true`.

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
    new_ucmd!().succeeds().no_output();
}

#[test]
fn test_version() {
    // gvnix: the banner names gvnix and `AppletMeta.version` instead of uutils' version
    // (`echo` adapts its version test the same way). The behaviour under test — `--version`
    // recognised as the sole argument, one text on stdout, exit 0 — is unchanged.
    let re = Regex::new(r"^true \(gvnix, GNU coreutils compatible\) \d+(\.\d+)+\n").unwrap();

    new_ucmd!()
        .args(&["--version"])
        .succeeds()
        .stdout_matches(&re);
}

#[test]
fn test_help() {
    new_ucmd!()
        .args(&["--help"])
        .succeeds()
        .stdout_contains("true");
}

#[test]
fn test_short_options() {
    for option in ["-h", "-V"] {
        new_ucmd!().arg(option).succeeds().no_output();
    }
}

#[test]
fn test_extra_args() {
    for option in ["--help", "--version"] {
        new_ucmd!().args(&[option, "test"]).succeeds().no_output();
    }
}

#[test]
fn test_conflict() {
    new_ucmd!()
        .args(&["--help", "--version"])
        .succeeds()
        .no_output();
}

#[test]
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "netbsd"))]
fn test_full() {
    // gvnix: the message is GNU's, not uutils'. GNU coreutils 9.4's own `true` (the pin of
    // `test_version` above, measured on the host's /bin/true, which *is* 9.4):
    //   $ /bin/true --help > /dev/full; echo $?
    //   true: write error: No space left on device
    //   1
    // uutils' `show_error!("{}", strip_errno(&e))` says "true: No space left on device", so
    // this expectation follows GNU (spec card: "Behaviour reference: GNU coreutils 9.4").
    // The applet itself reports nothing: the core's stage writer notices the failed write and
    // prints this and exits 1 (NOTES.md, "Known differences from GNU").
    for option in ["--version", "--help"] {
        let dev_full = OpenOptions::new().write(true).open("/dev/full").unwrap();

        new_ucmd!()
            .arg(option)
            .set_stdout(dev_full)
            .fails()
            .stderr_is("true: write error: No space left on device\n");
    }
}
