// upstream: tests/by-util/test_printenv.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2): copied with the `uutests` imports
//! changed to `gvnix_test` and nothing else changed, except where a `// gvnix:` comment marks an
//! adaptation. All nine of upstream's tests are ported; none is excluded (UPSTREAM.md,
//! "Excluded upstream tests").
//!
//! Two of them print the whole environment, so they assert with `stdout_contains`: gvnix walks
//! a map keyed by name and GNU/upstream print `environ` in the order `execve` laid it down, and
//! the order is pinned by golden cases (`printenv-all`, `printenv-whole-environment`), not here.
//!
//! One expectation changes: upstream's `test_invalid_option_exit_code` asks for clap's wording,
//! and gvnix's usage errors are glibc's, which is what the pinned GNU prints (spec card §7
//! pitfall 4). The exit code — the point of the test — is asserted unchanged.
//!
//! Run with `cargo xtask uutils-tests printenv`.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_test::new_ucmd;

#[test]
fn test_get_all() {
    // gvnix: the two assertions are `stdout_contains`, as upstream has them; the whole listing
    // itself, in order, is the golden case `printenv-all`.
    new_ucmd!()
        .env("HOME", "FOO")
        .env("KEY", "VALUE")
        .succeeds()
        .stdout_contains("HOME=FOO")
        .stdout_contains("KEY=VALUE");
}

#[test]
fn test_get_var() {
    new_ucmd!()
        .env("KEY", "VALUE")
        .env("FOO", "BAR")
        .arg("KEY")
        .succeeds()
        .stdout_is("VALUE\n");
}

#[test]
fn test_ignore_equal_var() {
    // Basic printenv functionality
    new_ucmd!().env("a=b", "c").arg("a=b").fails().no_stdout();
}

#[test]
fn test_silent_error_equal_var() {
    // printenv should ignore variables with equal signs e.g. a=b=c
    new_ucmd!()
        .env("KEY", "VALUE")
        .env("a=b", "c")
        .arg("KEY")
        .arg("a=b")
        .fails_with_code(1)
        .stdout_is("VALUE\n")
        .no_stderr();
}

#[test]
fn test_silent_error_not_present() {
    // printenv should ignore unspecified variables, not panic on them
    new_ucmd!()
        .env("KEY", "VALUE")
        .arg("FOO")
        .arg("KEY")
        .fails_with_code(1)
        .stdout_is("VALUE\n")
        .no_stderr();
}

#[test]
fn test_invalid_option_exit_code() {
    // printenv should return exit code 2 for invalid options
    // This matches GNU printenv behavior and the GNU tests expectation
    // gvnix: upstream asks for clap's wording (`unexpected argument`); we answer with glibc's,
    // because that is what the pinned GNU prints — `cargo xtask gnu-run printenv -- -/`. The
    // wording is the deviation NOTES.md records; exit 2 is the behaviour under test.
    new_ucmd!()
        .arg("-/")
        .fails()
        .code_is(2)
        .stderr_contains("invalid option -- '/'")
        .stderr_contains("Try 'printenv --help' for more information");
}

#[test]
fn test_null_separator() {
    // printenv should use \x00 as separator if null option is provided
    for null_opt in ["-0", "--null"] {
        new_ucmd!()
            .env("HOME", "FOO")
            .env("KEY", "VALUE")
            .arg(null_opt)
            .succeeds()
            .stdout_contains("HOME=FOO\0")
            .stdout_contains("KEY=VALUE\0");

        new_ucmd!()
            .env("HOME", "FOO")
            .env("KEY", "VALUE")
            .env("FOO", "BAR")
            .arg(null_opt)
            .arg("HOME")
            .arg("KEY")
            .succeeds()
            .stdout_is("FOO\0VALUE\0");
    }
}

#[test]
#[cfg(unix)]
#[cfg(not(any(target_os = "freebsd", target_os = "android", target_os = "openbsd")))]
fn test_non_utf8_value() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    // Environment variable values can contain non-UTF-8 bytes on Unix.
    // printenv should output them correctly, matching GNU behavior.
    // Reproduces: LD_PRELOAD=$'/tmp/lib.so\xff' printenv LD_PRELOAD
    let value_with_invalid_utf8 = OsStr::from_bytes(b"/tmp/lib.so\xff");

    let result = new_ucmd!()
        .env("LD_PRELOAD", value_with_invalid_utf8)
        .arg("LD_PRELOAD")
        .run();

    // Use byte-based assertions to avoid UTF-8 conversion issues
    // when the test framework tries to format error messages
    assert!(
        result.succeeded(),
        "Command failed with exit code: {:?}, stderr: {:?}",
        result.code(),
        String::from_utf8_lossy(result.stderr())
    );
    result.stdout_is_bytes(b"/tmp/lib.so\xff\n");
}

#[test]
#[cfg(unix)]
fn test_non_utf8_env_vars() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let non_utf8_value = OsString::from_vec(b"hello\x80world".to_vec());
    new_ucmd!()
        .env("NON_UTF8_VAR", &non_utf8_value)
        .succeeds()
        .stdout_contains_bytes(b"NON_UTF8_VAR=hello\x80world");
}
