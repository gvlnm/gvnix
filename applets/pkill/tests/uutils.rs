//! Upstream tests ported from uutils (08 §4 step 9.2): copied with the `uutests` imports
//! changed to `gvnix_test`, and nothing else changed except where a `// gvnix:` comment marks an
//! adaptation. uutils' pkill answers some errors with its own words and its own status where
//! procps-ng 4.0.4, our `gnu_ref`, has others; those tests assert procps's (measured in the
//! reference container with `cargo xtask gnu-run pkill --`, and recorded in
//! `tests/golden/errors.yaml` and `tests/procdiff.yaml`). Like upstream's, these run on the
//! live system, so every case that could reach a process reaches it with the NULL signal.
//!
//! Run with `cargo xtask uutils-tests pkill`.

// This file is part of the uutils procps package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

#[cfg(unix)]
use gvnix_test::new_ucmd;

#[cfg(unix)]
#[test]
fn test_no_args() {
    new_ucmd!()
        .fails()
        .code_is(2)
        .no_stdout()
        .stderr_contains("no matching criteria specified");
}

#[cfg(unix)]
#[test]
fn test_non_matching_pattern() {
    new_ucmd!()
        .arg("NONMATCHING")
        .fails()
        .code_is(1)
        .no_output();
}

#[cfg(unix)]
#[test]
fn test_too_many_patterns() {
    new_ucmd!()
        .arg("sh")
        .arg("sh")
        .fails()
        .code_is(2)
        .no_stdout()
        .stderr_contains("only one pattern can be provided");
}

#[cfg(unix)]
#[test]
fn test_invalid_arg() {
    // gvnix: an unknown option is procps' own getopt error — its line, the whole usage text
    // and status 2 (`pkill: unrecognized option '--definitely-invalid'`), not uutils' status
    // 1. Measured: `cargo xtask gnu-run pkill -- --definitely-invalid`; golden
    // `pkill-err-usage`, procdiff `err-long-option`.
    new_ucmd!().arg("--definitely-invalid").fails().code_is(2);
}

#[cfg(target_os = "linux")]
#[test]
fn test_inverse() {
    // gvnix: `-0` so the selection cannot hurt anything, and the NULL signal reaching a
    // process that is not ours is what upstream's `Permission denied` is about: procps
    // reports a refused send on stderr (and neither it nor gvnix counts it as killed), while
    // uutils has its own message for it. What is compared here is the shape of the case —
    // `--inverse` of a pattern nothing matches is the whole process table, which is a
    // successful selection for whichever user this runs as. The row-level answer to a
    // refused send is `denied`, and that is a fixture case: golden `pkill-auth-denied`.
    new_ucmd!()
        .arg("-0")
        .arg("--inverse")
        .arg("NONEXISTENT")
        .succeeds()
        .no_stdout();
}

#[cfg(unix)]
#[test]
fn test_help() {
    new_ucmd!().arg("--help").succeeds();
}

#[test]
#[cfg(target_os = "linux")]
fn test_too_long_pattern() {
    new_ucmd!()
        .arg("THIS_IS_OVER_16_CHARS")
        .fails()
        .code_is(1)
        .stderr_contains("pattern that searches for process name longer than 15 characters will result in zero matches");
}

#[test]
#[cfg(target_os = "linux")]
fn test_invalid_queue() {
    // gvnix: `-q` is out of scope (spec card §3), but glibc faults on the missing value
    // before procps ever looks at what the option does, so this is the getopt line and
    // status 2 on both sides — measured `cargo xtask gnu-run pkill -- -q`, and the same
    // fault as `-g` and `--pgroup` (procdiff `err-no-value-out`, golden
    // `pkill-err-value`). What `-q <value>` answers, in gvnix only, is golden
    // `pkill-err-unsupported-value`.
    new_ucmd!()
        .args(&["-q"])
        .fails()
        .code_is(2)
        .stderr_contains("option requires an argument -- 'q'");
}
