// upstream: tests/by-util/test_tty.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests" in
//! UPSTREAM.md with the reason. Run with `cargo xtask uutils-tests tty`.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`) and the places
//! where upstream's expectation is not the pinned GNU's — each marked `// gvnix:` with the
//! measured reference behaviour (`cargo xtask gnu-run tty -- …`), listed in UPSTREAM.md.
//!
//! These tests run against the *real* stdin of the harness (a pipe, `/dev/null`, or
//! closed): none of them needs a terminal, which is what makes the whole file portable —
//! the terminal side of the command is pinned by the golden suite's `GVNIX_TEST_TTY` hook
//! cases (api-0.122), which the reference container cannot be given either.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

#[cfg(unix)]
use gvnix_test::at_and_ts;
use gvnix_test::new_ucmd;
#[cfg(unix)]
use std::fs::File;
#[cfg(unix)]
use std::process::{Command, Stdio};

#[test]
#[cfg(unix)]
fn test_dev_null() {
    new_ucmd!()
        .set_stdin(File::open("/dev/null").unwrap())
        .fails_with_code(1)
        .stdout_is("not a tty\n");
}

#[test]
#[cfg(unix)]
fn test_dev_null_silent() {
    new_ucmd!()
        .args(&["-s"])
        .set_stdin(File::open("/dev/null").unwrap())
        .fails_with_code(1)
        .no_output();
}

#[test]
#[cfg(unix)]
fn test_close_stdin() {
    let mut child = new_ucmd!().run_no_wait();
    child.close_stdin();
    child.wait().unwrap().code_is(1).stdout_is("not a tty\n");
}

#[test]
#[cfg(unix)]
fn test_close_stdin_silent() {
    let mut child = new_ucmd!().arg("-s").run_no_wait();
    child.close_stdin();
    child.wait().unwrap().code_is(1).no_stdout();
}

#[test]
#[cfg(unix)]
fn test_close_stdin_silent_long() {
    let mut child = new_ucmd!().arg("--silent").run_no_wait();
    child.close_stdin();
    child.wait().unwrap().code_is(1).no_stdout();
}

#[test]
#[cfg(unix)]
fn test_close_stdin_silent_alias() {
    let mut child = new_ucmd!().arg("--quiet").run_no_wait();
    child.close_stdin();
    child.wait().unwrap().code_is(1).no_stdout();
}

#[test]
fn test_wrong_argument() {
    // `tty.c` → `usage (TTY_FAILURE)`: status 2, not 1 (04 §2's USAGE_EXIT, which this
    // applet sets to 2 — the card's pitfall 4, measured in the reference image).
    new_ucmd!().args(&["a"]).fails_with_code(2);
}

#[test]
fn test_help() {
    new_ucmd!().args(&["--help"]).succeeds();
}

#[test]
// FixME: freebsd panic
#[cfg(all(unix, not(target_os = "freebsd")))]
fn test_stdout_fail() {
    let (_, ts) = at_and_ts!();
    // Sleep inside a shell to ensure the process doesn't finish before we've
    // closed its stdout
    let mut proc = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "sleep 0.2; exec {} {}",
            ts.bin_path.to_str().unwrap(),
            ts.util_name
        ))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    drop(proc.stdout.take());
    let status = proc.wait().unwrap();
    // gvnix: upstream expects 3, its own choice after disabling SIGPIPE (`uucore::signals`,
    // `set_exit_code(3)`). GNU `tty` has no such choice: it writes to a closed pipe and
    // dies of SIGPIPE, which the shell reports as 128 + 13 = 141 — and that is what the
    // gvnix core answers a broken-pipe write with (`finish_run`, registry.rs: 141 for
    // `BrokenPipe`, the GNU die-shape), not a stage's own failure code. Same message
    // class as GNU, ported to GNU's answer (spec card §7: "GNU's output wins").
    assert_eq!(status.code(), Some(141));
}

#[test]
#[cfg(unix)]
fn test_version_pipe_no_stderr() {
    let mut child = new_ucmd!().arg("--version").run_no_wait();
    child.close_stdout();
    child.wait().unwrap().no_stderr();
}

#[test]
#[cfg(target_os = "linux")]
fn test_write_error() {
    let dev_full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();

    // gvnix: upstream expects `tty: No space left on device` — uucore's `show_error!` with
    // `strip_errno`, which drops GNU's words. GNU 9.4 prints `error (0, errno, _("write
    // error"))`: `tty: write error: No space left on device`, and exits 3 (measured,
    // `cargo xtask gnu-run` golden `tty-write-error`, recorded from the reference image —
    // the same 3 as upstream's `test_stdout_fail`, so only the message differs here).
    // The gvnix core reports a failed write GNU-style and takes the applet's
    // `FAILURE_EXIT` (3), so the bytes and the status are GNU's.
    new_ucmd!()
        .set_stdout(dev_full)
        .fails()
        .code_is(3)
        .stderr_is("tty: write error: No space left on device\n");
}
