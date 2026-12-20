// upstream: tests/by-util/test_yes.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2): copied with only the `uutests`
//! import changed to `gvnix_test`, so every one of `test_yes.rs`'s ten tests is here under
//! its upstream name and none is excluded (UPSTREAM.md "Excluded upstream tests"). Two things
//! are gvnix's own, each marked `// gvnix:` where it happens:
//!
//! 1. the shared `run` helper: upstream ends its endless runs by asserting the child died of
//!    `SIGPIPE`, and gvnix does not die of a signal — the core reports a stdout whose reader
//!    went away as status 141 itself (04 §4), the same exit code the signal would have given
//!    a shell. That is NOTES.md "Known differences from GNU" 1, and it is the difference all
//!    of the endless tests carry here; the other endless upstream test here,
//!    `test_piped_to_dev_null`, keeps its `.pipe_stdout(...).succeeds()` shape unchanged, and
//!    so does `test_piped_to_dev_full` with its loop over append and truncate;
//! 2. `test_non_utf8`, whose `.on_pipe(10_000)` has no gvnix counterpart: the byte operand and
//!    the 5000 repeats go through the shared `run` instead, which takes them as bytes.
//!
//! None of the ten reads stdin — in this vendored revision no test uses the
//! `args(&["-", "-"])` with `.stdin(...)` form the scaffold header forbids — so no test needed
//! restructuring on that account.
//!
//! Run with `cargo xtask uutils-tests yes`.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use std::ffi::OsStr;

use gvnix_test::new_ucmd;
#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::util_name;

const NO_ARGS: &[&str] = &[];

/// Run `yes`, capture some of the output, then check exit status.
fn run(args: &[impl AsRef<OsStr>], expected: &[u8]) {
    let result = new_ucmd!().args(args).run_stdout_starts_with(expected);

    // On Unix systems (not WASI), yes should be terminated by SIGPIPE when the pipe closes.
    // On WASI and Windows, there are no signals, so just check the process succeeded.
    //
    // gvnix: the same number, a different origin. `yes` never ends, so the run always stops
    // at the closed stdout; the core turns that into exit status 141 (04 §4, 05 G8.3) where
    // GNU dies of SIGPIPE, so `signal_name_is("PIPE")` cannot hold and `code_is(141)` pins
    // what the shell sees either way (NOTES.md "Known differences from GNU" 1).
    #[cfg(all(unix, not(wasi_runner)))]
    result.code_is(141);

    #[cfg(any(not(unix), wasi_runner))]
    result.success();
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_version() {
    new_ucmd!().arg("--version").succeeds();
}

#[test]
#[cfg_attr(wasi_runner, ignore)]
fn test_simple() {
    run(NO_ARGS, b"y\ny\ny\ny\n");
}

#[test]
#[cfg_attr(wasi_runner, ignore)]
fn test_args() {
    run(&["a", "bar", "c"], b"a bar c\na bar c\na ba");
}

#[test]
#[cfg_attr(wasi_runner, ignore)]
fn test_long_output() {
    run(NO_ARGS, "y\n".repeat(512 * 1024).as_bytes());
}

/// Test with an output that seems likely to get mangled in case of incomplete writes.
#[test]
#[cfg_attr(wasi_runner, ignore)]
fn test_long_odd_output() {
    run(&["abcdef"], "abcdef\n".repeat(1024 * 1024).as_bytes());
}

/// Test with an input that doesn't fit in the standard buffer.
#[test]
#[cfg_attr(wasi_runner, ignore)]
fn test_long_input() {
    #[cfg(not(windows))]
    const TIMES: usize = 14000;
    // On Windows the command line is limited to 8191 bytes.
    // This is not actually enough to fill the buffer, but it's still nice to
    // try something long.
    #[cfg(windows)]
    const TIMES: usize = 500;
    let arg = "abcdef".repeat(TIMES) + "\n";
    let expected_out = arg.repeat(5);
    run(&[&arg[..arg.len() - 1]], expected_out.as_bytes());
}

/// A joined line larger than the internal broker pipe's capacity (1 MiB)
/// can cause a deadlock
#[test]
#[cfg(any(target_os = "linux", target_os = "android"))]
#[cfg_attr(wasi_runner, ignore)]
fn test_long_line_exceeds_pipe_capacity() {
    // A single argv string is capped at ~128 KiB by the kernel, so use many
    // args joined by spaces to build a >1 MiB line instead of one huge arg.
    let word = "a".repeat(60_000);
    let args: Vec<&str> = std::iter::repeat_n(word.as_str(), 20).collect();
    let line = args.join(" ");
    run(&args, format!("{line}\n{line}\n").as_bytes());
}

#[test]
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "netbsd"))]
#[cfg_attr(wasi_runner, ignore)]
fn test_piped_to_dev_full() {
    use std::fs::OpenOptions;

    for append in [true, false] {
        {
            let dev_full = OpenOptions::new()
                .write(true)
                .append(append)
                .open("/dev/full")
                .unwrap();

            new_ucmd!()
                .set_stdout(dev_full)
                .fails()
                .stderr_contains("No space left on device");
        }
    }
}

#[test]
#[cfg(unix)]
// WASI runners (wasmtime) require UTF-8 arguments, so skip this test when testing WASI binaries
#[cfg_attr(wasi_runner, ignore = "WASI: argv must be valid UTF-8")]
fn test_non_utf8() {
    use std::os::unix::ffi::OsStrExt;

    run(
        &[
            OsStr::from_bytes(b"\xbf\xff\xee"),
            OsStr::from_bytes(b"bar"),
        ],
        &b"\xbf\xff\xee bar\n".repeat(5000),
    );
}
