// upstream: tests/by-util/test_whoami.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests" in
//! UPSTREAM.md with the reason. Run with `cargo xtask uutils-tests whoami`.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`) and the places
//! where upstream's expectation is not the pinned GNU's — each marked `// gvnix:` with the
//! measured reference behaviour (`cargo xtask gnu-run whoami -- …`), listed in UPSTREAM.md.
//!
//! These tests run against the *real* system (no `GVNIX_TEST_*` hooks) and compare with the
//! host's GNU `whoami`/`id` through `expected_result`, which is what makes them a
//! differential test of the same question the golden suite asks of the pinned container.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_test::new_ucmd;
#[cfg(unix)]
use gvnix_test::unwrap_or_return;
#[cfg(unix)]
use gvnix_test::util::{CmdResult, TestScenario};
use gvnix_test::util::{gnu_cmd_result, is_ci, whoami};
use gvnix_test::util_name;

/// upstream's `expected_result`, in the reference container's locale. `gvnix_test` pins
/// `LC_ALL=C` for both sides (crates/gvnix-test/src/util.rs:111), and in the C locale GNU's
/// `quote()` writes an operand as `'x'` while a UTF-8 locale gives `‘x’` — which is what
/// `quote_name(.., QuoteStyle::Locale)` and the pinned container both produce
/// (tests/gnu-ref/Dockerfile sets `LC_ALL=C.UTF-8`). Asking for that locale here keeps any
/// quoted message byte-for-byte instead of rewriting the reference's (as in `applets/id`).
#[cfg(unix)]
fn expected_result(ts: &TestScenario, args: &[&str]) -> std::result::Result<CmdResult, String> {
    gnu_cmd_result(ts, args, &[("LC_ALL", "C.UTF-8")])
}

#[test]
fn test_invalid_arg() {
    // `whoami.c` → `usage (EXIT_FAILURE)`: status 1, not 2 (04 §2's USAGE_EXIT).
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
#[cfg(unix)]
fn test_normal() {
    let ts = TestScenario::new(util_name!());
    let exp_result = unwrap_or_return!(expected_result(&ts, &[]));

    ts.ucmd()
        .succeeds()
        .stdout_is(exp_result.stdout_str())
        .stderr_is(exp_result.stderr_str());
}

#[test]
#[cfg(unix)]
fn test_normal_compare_id() {
    let ts = TestScenario::new("id");
    let id_un = unwrap_or_return!(expected_result(&ts, &["-un"]));

    if id_un.succeeded() {
        new_ucmd!().succeeds().stdout_is(id_un.stdout_str());
    } else if is_ci() && id_un.stderr_str().contains("cannot find name for user ID") {
        println!("test skipped:");
    } else {
        id_un.success();
    }
}

#[test]
fn test_normal_compare_env() {
    let whoami = whoami();

    if whoami == "nobody" {
        println!("test skipped:");
    } else if !is_ci() {
        new_ucmd!().succeeds().stdout_is(format!("{whoami}\n"));
    } else {
        println!("test skipped:");
    }
}

#[test]
fn test_succeeds_on_all_platforms() {
    new_ucmd!().succeeds().no_stderr();
}
