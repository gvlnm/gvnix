// upstream: tests/by-util/test_groups.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name — the file has four, none is excluded (UPSTREAM.md). Run
//! with `cargo xtask uutils-tests groups`.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`), the dropped
//! `#[cfg(unix)]` (the whole applet is UNIX-only, spec card §6, and the gate checks that),
//! and `expected_result`: upstream's asks the host's own `groups` in the environment's
//! locale, where gvnix quotes an operand per its locale too but the *differential* here is
//! byte-for-byte only in a UTF-8 locale — so the helper pins `LC_ALL=C.UTF-8` on both sides,
//! as applets/id/tests/uutils.rs does for the same reason.
//!
//! These tests run against the *real* system (no `GVNIX_TEST_*` hooks) and compare with the
//! host's GNU `groups` through `expected_result`, which is what makes them a differential
//! test of the same question the golden suite asks of the pinned container.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

#![allow(clippy::too_many_lines)]

use gvnix_test::new_ucmd;
use gvnix_test::unwrap_or_return;
use gvnix_test::util::{TestScenario, check_coreutil_version, gnu_cmd_result, whoami};
use gvnix_test::util_name;

/// upstream's `expected_result`, in the reference container's locale. `gvnix_test` pins
/// `LC_ALL=C` for both sides (crates/gvnix-test/src/util.rs:111), and in the C locale GNU's
/// `quote()` writes an operand as `'x'` while a UTF-8 locale gives `‘x’` — which is what
/// `quote_name(.., QuoteStyle::Locale)` and the pinned container both produce
/// (tests/gnu-ref/Dockerfile sets `LC_ALL=C.UTF-8`). Asking for that locale here keeps the
/// comparison byte-for-byte instead of rewriting the reference's message.
fn expected_result(
    ts: &TestScenario,
    args: &[&str],
) -> std::result::Result<gvnix_test::util::CmdResult, String> {
    gnu_cmd_result(ts, args, &[("LC_ALL", "C.UTF-8")])
}

static VERSION_MIN_MULTIPLE_USERS: &str = "8.31"; // this feature was introduced in GNU's coreutils 8.31

#[test]
fn test_invalid_arg() {
    // `groups.c:88-93` → `usage (EXIT_FAILURE)`: status 1, not 2 (04 §2's USAGE_EXIT).
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_groups() {
    let ts = TestScenario::new(util_name!());
    let result = ts.ucmd().succeeds();
    let exp_result = unwrap_or_return!(expected_result(&ts, &[]));

    result
        .stdout_is(exp_result.stdout_str())
        .stderr_is(exp_result.stderr_str())
        .code_is(exp_result.code());
}

#[test]
fn test_groups_username() {
    let test_users = [&whoami()[..]];

    let ts = TestScenario::new(util_name!());
    let result = ts.ucmd().args(&test_users).succeeds();
    let exp_result = unwrap_or_return!(expected_result(&ts, &test_users));

    result
        .stdout_is(exp_result.stdout_str())
        .stderr_is(exp_result.stderr_str())
        .code_is(exp_result.code());
}

#[test]
fn test_groups_username_multiple() {
    unwrap_or_return!(check_coreutil_version(
        util_name!(),
        VERSION_MIN_MULTIPLE_USERS
    ));
    let test_users = ["root", "man", "postfix", "sshd", &whoami()];

    let ts = TestScenario::new(util_name!());
    let result = ts.ucmd().args(&test_users).fails();
    let exp_result = unwrap_or_return!(expected_result(&ts, &test_users));

    result
        .stdout_is(exp_result.stdout_str())
        .stderr_is(exp_result.stderr_str())
        .code_is(exp_result.code());
}
