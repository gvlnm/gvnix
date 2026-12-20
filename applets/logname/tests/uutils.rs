// upstream: tests/by-util/test_logname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests" in
//! UPSTREAM.md with the reason. Run with `cargo xtask uutils-tests logname`.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`, `regex` from
//! the API's re-export) and the places where upstream's expectation is not the pinned
//! GNU's — each marked `// gvnix:` with the measured reference behaviour
//! (`cargo xtask gnu-run logname -- …`), listed in UPSTREAM.md.
//!
//! These tests run against the *real* system (no `GVNIX_TEST_*` hooks), like upstream's:
//! the login uid belongs to the machine the test runs on, so upstream's own CI guard (a
//! server with no login name) is kept — widened to ask the state itself, because the CI
//! runner here sets no `CI` env and the state is what decides (measured: the CI round on
//! `7e4c8483` failed G3 on exactly these two tests) — and one expectation is widened per
//! docs/12 §2 rule 4 (a POSIX portable name class, not `\w+`). Unlike `whoami`, the
//! ports do not compare with the reference container's GNU: the container's login uid is
//! whatever the runtime left there (measured: unset on this host, `gnu-run logname` →
//! `no login name`), a different answer about a different machine than the host's.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_applet_api::prelude::regex::Regex;
use gvnix_test::new_ucmd;

#[test]
fn test_invalid_arg() {
    // `logname.c` → `usage (EXIT_FAILURE)`: status 1, not 2 (04 §2's USAGE_EXIT).
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_normal() {
    let result = new_ucmd!().run();
    if result.stderr_str().contains("no login name") {
        // upstream's guard, kept and widened (gvnix: upstream guards on `is_ci()`/WSL;
        // the CI runner here sets no `CI` env, and the state — no login name to print —
        // is what decides, so the guard asks the state itself). In that state GNU's
        // rule is still checked, not skipped: the refusal, status 1, nothing on stdout
        // (the same bytes the golden cases pin under `GVNIX_TEST_LOGINUID=unset`).
        assert_eq!(result.code(), 1);
        assert!(result.stdout().is_empty());
        assert!(result.stderr_str().starts_with("logname: no login name\n"));
        return;
    }
    result.success();
    assert!(!result.stdout_str().trim().is_empty());
}

#[test]
fn test_help() {
    // gvnix: upstream asserts its own `about` text ("Print user's login name"); GNU's is
    // "Print the user's login name" (measured, `gnu-run logname -- --help`), and the
    // applet's --help prints GNU's wording (UPSTREAM.md).
    new_ucmd!()
        .arg("--help")
        .succeeds()
        .stdout_contains("Print the user's login name");
}

#[test]
fn test_output_format() {
    let result = new_ucmd!().run();
    if result.stderr_str().contains("no login name") {
        // upstream's guard, kept and widened (see test_normal): no login name to print
        // means the refusal is the whole answer, and test_normal has checked it.
        return;
    }
    result.success();
    // gvnix: upstream's `^\w+\n$`; docs/12 §2 rule 4 asks for the POSIX portable name
    // class (letters, digits, `.`, `_`, `-`), which is what a passwd name may hold.
    assert!(
        Regex::new(r"^[A-Za-z0-9._-]+\n$")
            .unwrap()
            .is_match(result.stdout_str()),
        "unexpected logname output: {:?}",
        result.stdout_str()
    );
}
