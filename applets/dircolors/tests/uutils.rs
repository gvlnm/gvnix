//! Ported upstream tests: `tests/by-util/test_dircolors.rs` of the pinned uutils tree
//! (`vendor/uutils-coreutils`, commit in `vendor/UPSTREAM.md`). Same names, same
//! assertions; the lines that had to change for gvnix are marked `// gvnix:`, and every
//! upstream test not here is listed under "Excluded upstream tests" in `UPSTREAM.md`
//! with the measurement that excludes it.
//!
//! Run with `cargo xtask uutils-tests dircolors`.
//!
//! Four upstream fixtures are not copies of upstream's but recordings of GNU 9.4's own
//! output (`*.gnu94.expected`, measured with `cargo xtask gnu-run`): upstream's
//! `bash_def.expected`, `csh_def.expected`, `ls_colors.expected` and `internal.expected`
//! encode uutils' own, slightly older database (measured: missing `*.crdownload`,
//! `*.dpkg-new` and `*.dpkg-tmp`, and `-p` prints 3450 bytes of uutils' text instead of
//! the reference's 5481). The reference's output wins, so the tests compare against the
//! reference's bytes. `test1.*` and `keywords.*` are verbatim upstream copies — measured
//! byte-for-byte identical to GNU 9.4.

use gvnix_test::{at_and_ucmd, new_ucmd};

#[test]
#[cfg(unix)]
fn test_dircolors_non_utf8_paths() {
    use std::os::unix::ffi::OsStringExt;
    let (at, mut ucmd) = at_and_ucmd!();

    let filename = std::ffi::OsString::from_vec(vec![0xFF, 0xFE]);
    std::fs::write(at.plus(&filename), b"NORMAL 00\n*.txt 32\n").unwrap();

    ucmd.env("SHELL", "bash")
        .arg(&filename)
        .succeeds()
        .stdout_contains("LS_COLORS=")
        .stdout_contains("*.txt=32");
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test1() {
    test_helper("test1", "gnome");
}

#[test]
fn test_keywords() {
    test_helper("keywords", "");
}

#[test]
fn test_internal_db() {
    // gvnix: `internal.gnu94.expected` is GNU 9.4's database, which is what the
    // reference prints for `-p`; upstream's `internal.expected` is uutils' own text.
    new_ucmd!()
        .arg("-p")
        .succeeds()
        .stdout_is_fixture_bytes("internal.gnu94.expected");
}

#[test]
fn test_ls_colors() {
    // gvnix: two changes, both forced by the reference. The fixture is GNU 9.4's
    // recording (`ls_colors.gnu94.expected`), not upstream's (uutils' database is a
    // little older). And `TERM` is pinned to `screen`: the harness clears the
    // environment, and with no `TERM` no built-in section applies, so upstream's
    // TERM-less invocation would compare against an empty stdout here — upstream only
    // saw a non-empty one because its CI runner had a `TERM` of its own.
    new_ucmd!()
        .env("TERM", "screen")
        .arg("--print-ls-colors")
        .succeeds()
        .stdout_is_fixture("ls_colors.gnu94.expected");
}

#[test]
fn test_bash_default() {
    // gvnix: `bash_def.gnu94.expected` is GNU 9.4's recording (see the module note).
    new_ucmd!()
        .env("TERM", "screen")
        .arg("-b")
        .succeeds()
        .stdout_is_fixture("bash_def.gnu94.expected");
}

#[test]
fn test_csh_default() {
    // gvnix: `csh_def.gnu94.expected` is GNU 9.4's recording (see the module note).
    new_ucmd!()
        .env("TERM", "screen")
        .arg("-c")
        .succeeds()
        .stdout_is_fixture("csh_def.gnu94.expected");
}

#[test]
fn test_overridable_args() {
    // gvnix: the GNU 9.4 recordings, as above.
    new_ucmd!()
        .env("TERM", "screen")
        .arg("-bc")
        .succeeds()
        .stdout_is_fixture("csh_def.gnu94.expected");
    new_ucmd!()
        .env("TERM", "screen")
        .arg("-cb")
        .succeeds()
        .stdout_is_fixture("bash_def.gnu94.expected");
}

#[test]
fn test_no_env() {
    // no SHELL and TERM
    new_ucmd!()
        .fails()
        .stderr_only("dircolors: no SHELL environment variable, and no shell type option given\n");
}

#[test]
fn test_exclusive_option() {
    new_ucmd!()
        .arg("-bp")
        .fails()
        .stderr_contains("mutually exclusive");
    new_ucmd!()
        .arg("-cp")
        .fails()
        .stderr_contains("mutually exclusive");
    new_ucmd!()
        .args(&["-b", "--print-ls-colors"])
        .fails()
        .stderr_contains("mutually exclusive");
    new_ucmd!()
        .args(&["-c", "--print-ls-colors"])
        .fails()
        .stderr_contains("mutually exclusive");
    new_ucmd!()
        .args(&["-p", "--print-ls-colors"])
        .fails()
        .stderr_contains("mutually exclusive");
}

#[test]
fn test_stdin() {
    new_ucmd!()
        .pipe_in("owt 40;33\n")
        .args(&["-b", "-"])
        .succeeds()
        .stdout_only("LS_COLORS='tw=40;33:';\nexport LS_COLORS\n");
}

#[test]
fn test_quoting() {
    new_ucmd!()
        .pipe_in("exec 'echo Hello;:'\n")
        .args(&["-b", "-"])
        .succeeds()
        .stdout_only("LS_COLORS='ex='\\''echo Hello;\\:'\\'':';\nexport LS_COLORS\n");
}

#[test]
fn test_term_matching() {
    fn check(term_pattern: &str, term: &str, expectation: &str) {
        let theme = format!(
            "
TERM {term_pattern}

.term_matching    00;38;5;61
"
        );

        new_ucmd!()
            .env("TERM", term)
            .pipe_in(theme)
            .args(&["-b", "-"])
            .succeeds()
            .stdout_only(expectation);
    }

    let expectation_if_match = r"
LS_COLORS='*.term_matching=00;38;5;61:';
export LS_COLORS
"
    .trim_start();
    let expectation_if_no_match = r"
LS_COLORS='';
export LS_COLORS
"
    .trim_start();

    // sanity checks
    check("matches", "matches", expectation_if_match);
    check("matches", "no_match", expectation_if_no_match);
    // character set negation should treat ^ like !
    check("[!a]_negation", "a_negation", expectation_if_no_match);
    check("[!a]_negation", "b_negation", expectation_if_match);
    check("[^a]_negation", "a_negation", expectation_if_no_match);
    check("[^a]_negation", "b_negation", expectation_if_match);
}

fn test_helper(file_name: &str, term: &str) {
    new_ucmd!()
        .env("TERM", term)
        .arg("-c")
        .arg(format!("{file_name}.txt"))
        .succeeds()
        .stdout_is_fixture(format!("{file_name}.csh.expected"));

    new_ucmd!()
        .env("TERM", term)
        .arg("-b")
        .arg(format!("{file_name}.txt"))
        .succeeds()
        .stdout_is_fixture(format!("{file_name}.sh.expected"));
}

#[test]
fn test_repeated() {
    for arg in ["-b", "-c", "--print-database", "--print-ls-colors"] {
        new_ucmd!().arg(arg).arg(arg).succeeds().no_stderr();
    }
}

#[test]
fn test_colorterm_empty_with_wildcard() {
    new_ucmd!()
        .env("COLORTERM", "")
        .pipe_in("COLORTERM ?*\nowt 40;33\n")
        .args(&["-b", "-"])
        .succeeds()
        .stdout_only("LS_COLORS='';\nexport LS_COLORS\n");
}

#[test]
fn test_invalid_term_glob() {
    new_ucmd!()
        .pipe_in("TERM [\nDIR 01;34\n")
        .args(&["-b", "-"])
        .succeeds()
        .stdout_only("LS_COLORS='';\nexport LS_COLORS\n");
}
