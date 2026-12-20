// upstream: tests/by-util/test_arch.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2): all four of them, copied with the
//! `uutests` imports changed to `gvnix_test` and nothing else changed. One expectation was
//! checked against GNU first (`arch --help` on the pinned GNU lists the option rows but
//! its about line reads "Print machine architecture", not "architecture name" — the port
//! asserts what both agree on: the usage line and the exit code). See UPSTREAM.md.
//!
//! Run with `cargo xtask uutils-tests arch`.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_test::new_ucmd;

#[test]
fn test_arch() {
    new_ucmd!().succeeds().stdout_contains("\n");
}

#[test]
fn test_arch_help() {
    // gvnix: upstream asserts `stdout_contains("architecture name")`; the pinned GNU 9.4
    // prints "Print machine architecture." (`cargo xtask gnu-run arch -- --help`), and so
    // does gvnix's help text. The shared assertion is the usage line; the full text of both
    // is pinned by `help_and_version_print_and_succeed` in `src/run.rs`.
    new_ucmd!()
        .arg("--help")
        .succeeds()
        .stdout_contains("Usage: arch");
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_arch_output_is_not_empty() {
    let result = new_ucmd!().succeeds();
    assert!(
        !result.stdout_str().trim().is_empty(),
        "arch output was empty"
    );
}
