//! Upstream tests ported from uutils (08 §4 step 9.2), one `#[test]` per upstream test
//! function, under its upstream name. Run with `cargo xtask uutils-tests nproc`.
//!
//! Upstream: `vendor/uutils-coreutils/tests/by-util/test_nproc.rs` (7 test functions). Every
//! run here pins the counts with `GVNIX_TEST_CPUS="4 8"` (spec card §6), which is what makes a
//! ported assertion exact instead of "some positive number": upstream reads the machine's own
//! count and compares against it, and its `u8` parse would panic on a 32-CPU CI box. Where
//! upstream's expectation is not GNU 9.4's behaviour, the port asserts GNU's and says so —
//! `test_nproc_ignore` is the one case, and `UPSTREAM.md` records it.

#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};

/// A `nproc` invocation with the CPU counts pinned: 4 available, 8 configured. The two
/// numbers being different is the point — a ported assertion then says which count the
/// applet used, not merely that it printed something (`--all` is 8, everything else is 4).
macro_rules! nproc {
    () => {
        new_ucmd!().env("GVNIX_TEST_CPUS", "4 8")
    };
}

/// `new_ucmd!()` with one OpenMP variable set on top of the pinned counts.
macro_rules! nproc_env {
    ($($k:ident => $v:expr),+) => {{
        let mut c = new_ucmd!();
        c.env("GVNIX_TEST_CPUS", "4 8");
        $(c.env(stringify!($k), $v);)+
        c
    }};
}

#[test]
fn test_invalid_arg() {
    nproc!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_nproc() {
    // upstream: parse stdout as u8 and assert it is > 0. Pinned, it is exactly the
    // available count, and not the configured one.
    nproc!().succeeds().stdout_only("4\n");
}

#[test]
fn test_nproc_all_omp() {
    // `--all` is the configured count, whatever the affinity mask says (spec card §6).
    nproc!().arg("--all").succeeds().stdout_only("8\n");

    // OMP_NUM_THREADS *is* the count when `--all` is absent (pitfall 1).
    nproc_env!(OMP_NUM_THREADS => "60")
        .succeeds()
        .stdout_only("60\n");

    // "Has no effect": `--all` ignores the variable.
    nproc_env!(OMP_NUM_THREADS => "1")
        .arg("--all")
        .succeeds()
        .stdout_only("8\n");

    // If the parsing fails, the count is the machine's after all — pinned here, the available
    // one, which `--all` above shows is not the configured one.
    nproc_env!(OMP_NUM_THREADS => "incorrectnumber")
        .succeeds()
        .stdout_only("4\n");

    // clamp overflow: the same saturation GNU 9.4 shows (`text.yaml: nproc-omp-overflow`).
    nproc_env!(OMP_NUM_THREADS => "99999999999999999999")
        .succeeds()
        .stdout_only("18446744073709551615\n");
}

#[test]
fn test_nproc_ignore() {
    // upstream reads the machine's count first and derives its expectations from it; pinned,
    // the three cases are absolute, and the `if nproc_total > 1` guard upstream needs to keep
    // a 1-CPU runner from skipping the test is gone.
    nproc!().succeeds().stdout_only("4\n");

    // Ignore all CPU but one.
    nproc!()
        .arg("--ignore")
        .arg("3")
        .succeeds()
        .stdout_only("1\n");

    // Ignore all CPU but one with a string — and, unlike upstream's comment, with a leading
    // space, which GNU's number parser skips (`text.yaml: nproc-ignore-space`).
    nproc!().arg("--ignore= 1").succeeds().stdout_only("3\n");

    // overflow. Upstream asserts `--ignore=99999999999999999999` succeeds and prints 1;
    // GNU 9.4 refuses the *number* before the clamp is ever reached, and that is what gvnix
    // does (measured, `errors.yaml: nproc-err-ignore-overflow`, and spec card §7 pitfall 4).
    // See UPSTREAM.md "Upstream behaviour that differs from GNU".
    nproc!()
        .arg("--ignore=99999999999999999999")
        .fails_with_code(1)
        .stderr_only(
            "nproc: invalid number: \u{2018}99999999999999999999\u{2019}: \
             Value too large for defined data type\n",
        );

    // The clamp upstream meant to test, at the largest value GNU accepts.
    nproc!()
        .arg("--ignore=18446744073709551615")
        .succeeds()
        .stdout_only("1\n");
}

#[test]
fn test_nproc_ignore_all_omp() {
    nproc_env!(OMP_NUM_THREADS => "42")
        .arg("--ignore=40")
        .succeeds()
        .stdout_only("2\n");
}

#[test]
fn test_nproc_omp_limit() {
    // A zero limit means "no limit".
    nproc_env!(OMP_NUM_THREADS => "42", OMP_THREAD_LIMIT => "0")
        .succeeds()
        .stdout_only("42\n");

    // The limit caps the variable.
    nproc_env!(OMP_NUM_THREADS => "42", OMP_THREAD_LIMIT => "2")
        .succeeds()
        .stdout_only("2\n");

    // An unparsable limit means "no limit".
    nproc_env!(OMP_NUM_THREADS => "42", OMP_THREAD_LIMIT => "2bad")
        .succeeds()
        .stdout_only("42\n");

    // `--all` on its own: some positive number upstream, the configured count here — and
    // below, where upstream compares a plain run with this one, the two differ on purpose:
    // a plain `nproc` reports the affinity-limited (available) count, `--all` the configured
    // one (spec card §6). The hook makes that visible, which is why it is pinned.
    nproc!().arg("--all").succeeds().stdout_only("8\n");

    // A limit of 1 is the smallest cap there is.
    nproc_env!(OMP_THREAD_LIMIT => "1")
        .succeeds()
        .stdout_only("1\n");

    // A zero variable and an empty limit: unset, so the machine's available count.
    nproc_env!(OMP_NUM_THREADS => "0", OMP_THREAD_LIMIT => "")
        .succeeds()
        .stdout_only("4\n");

    // Two empty variables: the same.
    nproc_env!(OMP_NUM_THREADS => "", OMP_THREAD_LIMIT => "")
        .succeeds()
        .stdout_only("4\n");

    // A comma list uses the first field (pitfall 1).
    nproc_env!(OMP_NUM_THREADS => "2,2,1", OMP_THREAD_LIMIT => "")
        .succeeds()
        .stdout_only("2\n");

    // A first field that is a number, whatever follows the comma.
    nproc_env!(OMP_NUM_THREADS => "2,ignored", OMP_THREAD_LIMIT => "")
        .succeeds()
        .stdout_only("2\n");

    // The first field again, with a limit of 0 (still no limit).
    nproc_env!(OMP_NUM_THREADS => "2,2,1", OMP_THREAD_LIMIT => "0")
        .succeeds()
        .stdout_only("2\n");

    // An unparsable limit does not cap it.
    nproc_env!(OMP_NUM_THREADS => "2,2,1", OMP_THREAD_LIMIT => "1bad")
        .succeeds()
        .stdout_only("2\n");

    // ... and neither here, where the cap would have bitten.
    nproc_env!(OMP_NUM_THREADS => "29,2,1", OMP_THREAD_LIMIT => "1bad")
        .succeeds()
        .stdout_only("29\n");
}

#[test]
fn test_nproc_omp_num_threads_with_whitespace() {
    // C whitespace on either side of the number is skipped, by both GNU 9.4 (measured:
    // `text.yaml: nproc-omp-space`) and this port.
    nproc_env!(OMP_NUM_THREADS => " 42 ")
        .succeeds()
        .stdout_only("42\n");
}
