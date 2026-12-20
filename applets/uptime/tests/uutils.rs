//! Upstream tests ported from uutils (08 §4 step 9.2).
//!
//! The upstream file is `vendor/uutils-coreutils/tests/by-util/test_uptime.rs` (pinned
//! commit `dc1efd8`); UPSTREAM.md carries the full list of what was ported and what was
//! excluded, with the reason per exclusion. The short version: uutils' `uptime` takes the
//! utmp *file as an operand* (`uptime file1`, `up ???? days ??` on a file it cannot read),
//! while procps-ng 4.0.4 — the reference here — takes no operand at all
//! (`cargo xtask gnu-run uptime -- file1` prints the usage block, exit 1). So every test
//! that feeds uptime a file is excluded, and the operand cases are covered by
//! `tests/gnu-diff.yaml` against the GNU reference instead. What remains is the flag and
//! live-run material, ported below under its upstream name.
//!
//! Run with `cargo xtask uutils-tests uptime`.

use gvnix_applet_api::prelude::regex::Regex;
use gvnix_test::new_ucmd;

/// `test_invalid_arg`: an option that is not there fails with code 1. (procps:
/// `uptime: unrecognized option '--definitely-invalid'` plus the usage block, exit 1;
/// gnu-diff measures the exact text.)
#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

/// `test_uptime`: the default line, live. The user count is not checked (some CI has no
/// utmp — §7 pitfall 4), but ` up ` and `load average:` are, and the empty-loadaverage
/// shape `,  ,` is not.
#[test]
#[cfg(not(target_os = "android"))]
fn test_uptime() {
    let result = new_ucmd!().succeeds();
    result.stdout_contains(" up ");
    result
        .stdout_contains("load average:")
        .stdout_does_not_contain(",  ,");
}

/// `test_write_error_handling` (Linux): writing the line to `/dev/full` fails with 1 and
/// `No space left on device`. Ported, not excluded: the dispatcher's flush path
/// (`<prog>: write error: …`, api-0.84) is the same for every applet.
#[test]
#[cfg(target_os = "linux")]
fn test_write_error_handling() {
    use std::fs::File;

    let dev_full =
        File::create("/dev/full").expect("Failed to open /dev/full - test must run on Linux");

    new_ucmd!()
        .set_stdout(dev_full)
        .fails()
        .code_is(1)
        .stderr_contains("No space left on device");
}

/// `test_uptime_since`: `--since` prints `YYYY-MM-DD HH:MM:SS`.
#[test]
fn test_uptime_since() {
    let re = Regex::new(r"\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}").unwrap();

    new_ucmd!().arg("--since").succeeds().stdout_matches(&re);
}

/// `test_uptime_pretty_print`: `-p` prints `up` and at least one `hour`/`minute` unit.
#[test]
fn test_uptime_pretty_print() {
    new_ucmd!()
        .arg("-p")
        .succeeds()
        .stdout_contains("up")
        .stdout_matches(&Regex::new(r"hour|minute").unwrap());
}
