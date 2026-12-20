//! Upstream tests ported from uutils (08 §4 step 9.2): copied with the `uutests` imports
//! changed to `gvnix_test` and nothing else changed, except where a `// gvnix:` comment marks
//! an adaptation. All five upstream tests are ported; none are excluded.
//!
//! Two ported tests had to change their expectation, because the pinned GNU answers
//! differently than uutils (UPSTREAM.md "Upstream differences found"):
//! - `test_invalid_arg`: upstream's clap exits 1 for `--definitely-invalid`; hostname 3.23's
//!   `getopt_long` prints glibc's message and the usage text and exits 255
//!   (`case '?': usage(stdout)`, hostname.c:503-505), measured with
//!   `cargo xtask gnu-run hostname -- --definitely-invalid`.
//! - the nodename-dependent tests hook `GVNIX_TEST_UNAME`/`GVNIX_TEST_RESOLVE` so they do
//!   not depend on the host's name (the uutils tests run against the real system).
//!
//! Run with `cargo xtask uutils-tests hostname`.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_test::new_ucmd;

/// A nodename with a domain, so `-s` cuts and `-d` has something to print (gvnix: the
/// uutils tests run against the real system; the hooks pin the name here instead).
const UNAME: &str = "Linux host.example.org 6.8.0 #1 SMP PREEMPT_DYNAMIC x86_64";
/// The resolver's answer for that nodename (gvnix: `-f`/`-d`/`-i` go through it).
const RESOLVE: &str = "host.example.org=10.0.0.1";

#[test]
fn test_hostname() {
    // gvnix: the same three runs, with the nodename hooked.
    let ls_default_res = new_ucmd!().env("GVNIX_TEST_UNAME", UNAME).succeeds();
    let ls_short_res = new_ucmd!()
        .env("GVNIX_TEST_UNAME", UNAME)
        .arg("-s")
        .succeeds();
    let ls_domain_res = new_ucmd!()
        .env("GVNIX_TEST_UNAME", UNAME)
        .env("GVNIX_TEST_RESOLVE", RESOLVE)
        .arg("-d")
        .succeeds();

    assert!(ls_default_res.stdout().len() >= ls_short_res.stdout().len());
    assert!(ls_default_res.stdout().len() >= ls_domain_res.stdout().len());
}

#[test]
fn test_hostname_ip() {
    // gvnix: `-i` resolves the hooked nodename.
    let result = new_ucmd!()
        .env("GVNIX_TEST_UNAME", UNAME)
        .env("GVNIX_TEST_RESOLVE", RESOLVE)
        .arg("-i")
        .succeeds();
    assert!(!result.stdout_str().trim().is_empty());
}

#[test]
fn test_hostname_full() {
    // gvnix: `-f` prints the name as given (gvnix has no canonical-name API, NOTES.md), so
    // it contains the short name exactly as upstream means it to.
    let ls_short_res = new_ucmd!()
        .env("GVNIX_TEST_UNAME", UNAME)
        .arg("-s")
        .succeeds();
    assert!(!ls_short_res.stdout_str().trim().is_empty());

    new_ucmd!()
        .env("GVNIX_TEST_UNAME", UNAME)
        .env("GVNIX_TEST_RESOLVE", RESOLVE)
        .arg("-f")
        .succeeds()
        .stdout_contains(ls_short_res.stdout_str().trim());
}

#[test]
fn test_invalid_arg() {
    // gvnix: hostname 3.23 answers `--definitely-invalid` with glibc's `getopt_long`
    // message on stderr, the usage text on stdout and exit 255 — not uutils' clap exit 1.
    // The golden case `hostname-ambiguous-long`/`hostname-bad-option` and the gnu-diff
    // matrix pin the reference's exact bytes.
    new_ucmd!().arg("--definitely-invalid").fails_with_code(255);
}

#[test]
fn test_hostname_domain_empty() {
    // gvnix: a dotless nodename, so `-f` and `-s` print the same name and `-d` has no
    // domain to print (the reference prints nothing for it, hostname.c:381-383).
    let uname = "Linux host 6.8.0 #1 SMP PREEMPT_DYNAMIC x86_64";
    let fqdn = new_ucmd!()
        .env("GVNIX_TEST_UNAME", uname)
        .env("GVNIX_TEST_RESOLVE", "host=10.0.0.1")
        .arg("-f")
        .succeeds();
    let short = new_ucmd!()
        .env("GVNIX_TEST_UNAME", uname)
        .env("GVNIX_TEST_RESOLVE", "host=10.0.0.1")
        .arg("-s")
        .succeeds();
    let domain = new_ucmd!()
        .env("GVNIX_TEST_UNAME", uname)
        .env("GVNIX_TEST_RESOLVE", "host=10.0.0.1")
        .arg("-d")
        .succeeds();
    let domain_short = new_ucmd!()
        .env("GVNIX_TEST_UNAME", uname)
        .env("GVNIX_TEST_RESOLVE", "host=10.0.0.1")
        .arg("-sd")
        .succeeds();

    if fqdn.stdout() == short.stdout() {
        assert!(domain.stdout().is_empty());
        assert!(domain_short.stdout().is_empty());
    }
}
