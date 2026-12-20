// upstream: tests/by-util/test_tee.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests" in
//! UPSTREAM.md with the reason.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`) and the places
//! where upstream's expectation is not the pinned GNU's, or where the gvnix contract answers
//! a case differently from a shell. Each such place is marked `// gvnix:` with the measured
//! reference behaviour; the list is in UPSTREAM.md.
//!
//! Run with `cargo xtask uutils-tests tee` (it sets `GVNIX_TEST_BIN` to a binary that links
//! every applet in the tree, which is what `TestScenario` runs as `tee`).

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

#![allow(clippy::borrow_as_ptr)]

// spell-checker:ignore nopipe

use gvnix_test::new_ucmd;
#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::{at_and_ucmd, util_name};

// gvnix: `regex` comes from the API's re-export (04 §1); upstream takes it as a dev-dependency.
use gvnix_applet_api::prelude::regex::Regex;
use std::process::Stdio;
use std::time::Duration;

// tests for basic tee functionality.
// inspired by:
// https://github.com/coreutils/coreutils/tests/misc/tee.sh

#[test]
#[cfg(unix)]
fn test_error_stdin_directory() {
    new_ucmd!()
        .set_stdin(std::fs::File::open(".").unwrap())
        .fails_with_code(1)
        .stderr_is("tee: read error: Is a directory\n");
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

// gvnix: not ported (see UPSTREAM.md). Upstream gives `-h` a help action, but the pinned
// reference has no short help: `tee -h` is `tee: invalid option -- 'h'`, exit 1, which is
// what `test_hyphen_help_is_refused` below asserts instead.
#[test]
fn test_hyphen_help_is_refused() {
    // gvnix addition, measuring the reference; see the note on `test_short_help_is_long_help`.
    new_ucmd!()
        .arg("-h")
        .fails_with_code(1)
        .stderr_is("tee: invalid option -- 'h'\nTry 'tee --help' for more information.\n");
    new_ucmd!()
        .arg("-V")
        .fails_with_code(1)
        .stderr_is("tee: invalid option -- 'V'\nTry 'tee --help' for more information.\n");
}

#[test]
fn test_tee_processing_multiple_operands() {
    // POSIX says: "Processing of at least 13 file operands shall be supported."

    let content = "tee_sample_content";
    for n in [1, 2, 12, 13] {
        let files = (1..=n).map(|x| x.to_string()).collect::<Vec<_>>();
        let (at, mut ucmd) = at_and_ucmd!();

        ucmd.args(&files)
            .pipe_in(content)
            .succeeds()
            .stdout_is(content);

        for file in &files {
            assert!(at.file_exists(file));
            assert_eq!(at.read(file), content);
        }
    }
}

#[test]
fn test_tee_treat_minus_as_filename() {
    // Ensure tee treats '-' as the name of a file, as mandated by POSIX.

    let (at, mut ucmd) = at_and_ucmd!();
    let content = "tee_sample_content";
    let file = "-";

    ucmd.arg("-").pipe_in(content).succeeds().stdout_is(content);

    assert!(at.file_exists(file));
    assert_eq!(at.read(file), content);
}

#[test]
fn test_tee_append() {
    let (at, mut ucmd) = at_and_ucmd!();
    let content = "tee_sample_content";
    let file = "tee_out";

    at.touch(file);
    at.write(file, content);
    assert_eq!(at.read(file), content);

    ucmd.arg("-a")
        .arg(file)
        .pipe_in(content)
        .succeeds()
        .stdout_is(content);
    assert!(at.file_exists(file));
    assert_eq!(at.read(file), content.repeat(2));
}

#[test]
fn test_tee_multiple_append_flags() {
    // Test for bug: https://bugs.launchpad.net/ubuntu/+source/rust-coreutils/+bug/2134578
    // The command should accept multiple -a flags for different files
    let (at, mut ucmd) = at_and_ucmd!();
    let content = "don't fail me now rust";
    let file1 = "log1";
    let file2 = "log2";

    // Pre-populate files with some content to verify append behavior
    at.write(file1, "existing1\n");
    at.write(file2, "existing2\n");

    ucmd.args(&["-a", file1, "-a", file2])
        .pipe_in(content)
        .succeeds()
        .stdout_is(content);

    assert!(at.file_exists(file1));
    assert!(at.file_exists(file2));
    assert_eq!(at.read(file1), format!("existing1\n{content}"));
    assert_eq!(at.read(file2), format!("existing2\n{content}"));
}

#[test]
#[cfg_attr(wasi_runner, ignore = "WASI sandbox: host paths not visible")]
fn test_readonly() {
    let (at, mut ucmd) = at_and_ucmd!();
    let content_tee = "hello";
    let content_file = "world";
    let file_out = "tee_file_out";
    let writable_file = "tee_file_out2";
    at.write(file_out, content_file);
    at.set_readonly(file_out);
    ucmd.arg(file_out)
        .arg(writable_file)
        .pipe_in(content_tee)
        .ignore_stdin_write_error()
        .fails()
        .stdout_is(content_tee)
        // Windows says "Access is denied" for some reason.
        .stderr_matches(&Regex::new("(Permission|Access is) denied").unwrap());
    assert_eq!(at.read(file_out), content_file);
    assert_eq!(at.read(writable_file), content_tee);
}

#[test]
#[cfg_attr(wasi_runner, ignore = "WASI: no pipe/signal support")]
fn test_tee_output_not_buffered() {
    // POSIX says: The tee utility shall not buffer output

    // If the output is buffered, the test will hang, so we run it in
    // a separate thread to stop execution by timeout.
    let handle = std::thread::spawn(move || {
        let content = "a";
        let file_out = "tee_file_out";

        let (at, mut ucmd) = at_and_ucmd!();
        let mut child = ucmd
            .arg(file_out)
            .set_stdin(Stdio::piped())
            .set_stdout(Stdio::piped())
            .run_no_wait();

        // We write to the input pipe, but do not close it. If the output is
        // buffered, reading from output pipe will hang indefinitely, as we
        // will never write anything else to it.
        child.write_in(content.as_bytes());

        let out = String::from_utf8(child.stdout_exact_bytes(1)).unwrap();
        assert_eq!(&out, content);

        // Writing to a file may take a couple hundreds nanoseconds
        // gvnix: polled up to 2 s instead of one 1 ms delay. tee writes stdout first (GNU's
        // order), so under load the file's write can come later than 1 ms after stdout's
        // byte was read (ci-full, 9307a48, parallel test binaries). Still no EOF on stdin.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while at.read(file_out) != content && std::time::Instant::now() < deadline {
            child.delay(1);
        }
        assert_eq!(at.read(file_out), content);
    });

    // Give some time for the `tee` to create an output file. Some platforms
    // take a lot of time to spin up the process and create the output file
    // gvnix: 5000 instead of 100 rounds, to cover the polled file check above (a
    // buffering tee still never finishes; the loop ends early once the thread did).
    for _ in 0..5000 {
        std::thread::sleep(Duration::from_millis(1));
        if handle.is_finished() {
            break;
        }
    }

    assert!(
        handle.is_finished(),
        "Nothing was received through output pipe"
    );
    handle.join().unwrap();
}

#[test]
fn test_tee_continues_after_short_read() {
    // Regression test: `tee` must keep reading until EOF even when the
    // first `read(2)` returns fewer bytes than its internal buffer. This
    // happens in any pipeline where the upstream writer pauses between
    // writes (e.g. a slow producer, a `sleep` in a shell pipeline, or a
    // service emitting log lines in bursts). Treating a short read as
    // end-of-file caused tee to exit prematurely and downstream producers
    // to die with SIGPIPE on their next write.
    //
    // Run in a separate thread so that the test fails via timeout rather
    // than hanging if a regression reintroduces the bug in a form where
    // tee blocks on read instead of exiting early.
    let handle = std::thread::spawn(move || {
        let (at, mut ucmd) = at_and_ucmd!();
        let file_out = "tee_short_read_out";

        let mut child = ucmd
            .arg(file_out)
            .set_stdin(Stdio::piped())
            .set_stdout(Stdio::piped())
            .run_no_wait();

        // First chunk — deliberately much smaller than tee's internal
        // buffer so that `read(2)` returns a short count.
        child.write_in(b"first\n");
        assert_eq!(&child.stdout_exact_bytes(6), b"first\n");

        // Give a buggy implementation time to exit before we try to
        // write again.
        child.delay(50);

        // Second chunk. A correctly-implemented tee is still reading
        // from stdin; a buggy one has already exited and this write
        // will either fail with EPIPE or never reach the output file.
        child.write_in(b"second\n");
        assert_eq!(&child.stdout_exact_bytes(7), b"second\n");

        // `wait` closes stdin for us before waiting on the child.
        child.wait().unwrap().success();

        assert_eq!(at.read(file_out), "first\nsecond\n");
    });

    for _ in 0..500 {
        std::thread::sleep(Duration::from_millis(10));
        if handle.is_finished() {
            break;
        }
    }

    assert!(
        handle.is_finished(),
        "tee did not complete within the timeout"
    );
    handle.join().unwrap();
}

#[cfg(target_os = "linux")]
mod linux_only {
    // gvnix: upstream imports these from `uutests::util` and gates the module on
    // `not(wasi_runner)`; gvnix has no WASI target, so the gate is the platform only.
    use gvnix_test::util::{AtPath, CmdResult, UCommand};
    use gvnix_test::{at_and_ucmd, new_ucmd};

    use std::fmt::Write;
    use std::process::Stdio;

    fn make_broken_pipe() -> std::io::PipeWriter {
        let (read, write) = std::io::pipe().expect("Failed to create pipe");
        // Drop the read end of the pipe
        drop(read);
        // Return the write end of the pipe
        write
    }

    // gvnix: kept for the one test that would use it (see the note where it was).
    #[allow(dead_code)]
    fn make_hanging_read() -> std::io::PipeReader {
        let (read, write) = std::io::pipe().expect("Failed to create pipe");
        // PURPOSELY leak the write end of the pipe, so the read end hangs.
        std::mem::forget(write);
        // Return the read end of the pipe
        read
    }

    fn run_tee(proc: &mut UCommand) -> (String, CmdResult) {
        let content = (1..=100_000).fold(String::new(), |mut output, x| {
            let _ = writeln!(output, "{x}");
            output
        });

        let result = proc
            .ignore_stdin_write_error()
            .set_stdin(Stdio::piped())
            .run_no_wait()
            .pipe_in_and_wait(content.as_bytes());

        (content, result)
    }

    fn expect_success(result: &CmdResult) {
        assert!(
            result.succeeded(),
            "Command was expected to succeed.\nstdout = {}\n stderr = {}",
            std::str::from_utf8(result.stdout()).unwrap(),
            std::str::from_utf8(result.stderr()).unwrap(),
        );
        assert!(
            result.stderr_str().is_empty(),
            "Unexpected data on stderr.\n stderr = {}",
            std::str::from_utf8(result.stderr()).unwrap(),
        );
    }

    fn expect_failure(result: &CmdResult, message: &str) {
        assert!(
            !result.succeeded(),
            "Command was expected to fail.\nstdout = {}\n stderr = {}",
            std::str::from_utf8(result.stdout()).unwrap(),
            std::str::from_utf8(result.stderr()).unwrap(),
        );
        assert!(
            result.stderr_str().contains(message),
            "Expected to see error message fragment {message} in stderr, but did not.\n stderr = {}",
            result.stderr_str()
        );
    }

    fn expect_silent_failure(result: &CmdResult) {
        assert!(
            !result.succeeded(),
            "Command was expected to fail.\nstdout = {}\n stderr = {}",
            std::str::from_utf8(result.stdout()).unwrap(),
            std::str::from_utf8(result.stderr()).unwrap(),
        );
        assert!(
            result.stderr_str().is_empty(),
            "Unexpected data on stderr.\n stderr = {}",
            std::str::from_utf8(result.stderr()).unwrap(),
        );
    }

    fn expect_correct(name: &str, at: &AtPath, contents: &str) {
        assert!(at.file_exists(name));
        let compare = at.read(name);
        assert_eq!(compare, contents);
    }

    fn expect_short(name: &str, at: &AtPath, contents: &str) {
        assert!(at.file_exists(name));
        let compare = at.read(name);
        assert!(
            compare.len() < contents.len(),
            "Too many bytes ({}) written to {name} (should be a short count from {})",
            compare.len(),
            contents.len()
        );
        assert!(
            contents.starts_with(&compare),
            "Expected truncated output to be a prefix of the correct output, but it isn't.\n Correct: {contents}\n Compare: {compare}"
        );
    }

    #[test]
    fn test_pipe_error_default() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd.arg(file_out_a).set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_silent_failure(&output);
        expect_short(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_pipe_error_warn_nopipe_1() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("-p")
            .arg(file_out_a)
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_success(&output);
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_pipe_error_warn_nopipe_2() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("--output-error")
            .arg(file_out_a)
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_success(&output);
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_pipe_error_warn_nopipe_3() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("--output-error=warn-nopipe")
            .arg(file_out_a)
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_success(&output);
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_pipe_error_warn_nopipe_3_shortcut() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("--output-error=warn-")
            .arg(file_out_a)
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_success(&output);
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_pipe_error_warn() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("--output-error=warn")
            .arg(file_out_a)
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_failure(&output, "Broken pipe");
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_pipe_error_exit() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("--output-error=exit")
            .arg(file_out_a)
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_failure(&output, "Broken pipe");
        expect_short(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_pipe_error_exit_nopipe() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("--output-error=exit-nopipe")
            .arg(file_out_a)
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_success(&output);
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_pipe_error_exit_nopipe_shortcut() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("--output-error=exit-nop")
            .arg(file_out_a)
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_success(&output);
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_space_error_default() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd.arg(file_out_a).arg("/dev/full");

        let (content, output) = run_tee(proc);

        expect_failure(&output, "No space left");
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_space_error_warn_nopipe_1() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("-p")
            .arg(file_out_a)
            .arg("/dev/full")
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_failure(&output, "No space left");
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_space_error_warn_nopipe_2() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("--output-error")
            .arg(file_out_a)
            .arg("/dev/full")
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_failure(&output, "No space left");
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_space_error_warn_nopipe_3() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("--output-error=warn-nopipe")
            .arg(file_out_a)
            .arg("/dev/full")
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_failure(&output, "No space left");
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_space_error_warn() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("--output-error=warn")
            .arg(file_out_a)
            .arg("/dev/full")
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_failure(&output, "No space left");
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_space_error_exit() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("--output-error=exit")
            .arg(file_out_a)
            .arg("/dev/full")
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        // gvnix: the reference's fragment, not upstream's. With `--output-error=exit` GNU
        // writes the buffer to stdout *first* (`descriptors[0]`), and its failure is
        // already `error (1, EPIPE, "'standard output'")`: the process ends before the
        // `/dev/full` operand is ever written to. Measured with the pinned coreutils 9.4:
        // `big | tee --output-error=exit fA /dev/full > >(exec true)` ->
        // `tee: 'standard output': Broken pipe`, exit 1, fA empty. Upstream keeps going
        // through the whole buffer and reports `/dev/full` instead.
        expect_failure(&output, "Broken pipe");
        expect_short(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_space_error_exit_nopipe() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("--output-error=exit-nopipe")
            .arg(file_out_a)
            .arg("/dev/full")
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_failure(&output, "No space left");
        expect_short(file_out_a, &at, content.as_str());
    }

    // gvnix: `test_pipe_mode_broken_pipe_only` is not ported — see "Excluded upstream
    // tests" in UPSTREAM.md and CONTRACT_REQUEST.md. It needs what GNU's `pipe_check`
    // does: notice that the only output has become a broken pipe *while* blocked in
    // `read(2)` on a stdin that never ends. The contract gives a stage no way to look at
    // its output between reads (04 §4: a write answers with `Flow`, nothing else).

    #[test]
    fn test_pipe_mode_broken_pipe_file() {
        let (at, mut ucmd) = at_and_ucmd!();

        let file_out_a = "tee_file_out_a";

        let proc = ucmd
            .arg("-p")
            .arg(file_out_a)
            .set_stdout(make_broken_pipe());

        let (content, output) = run_tee(proc);

        expect_success(&output);
        expect_correct(file_out_a, &at, content.as_str());
    }

    #[test]
    fn test_tee_no_more_writeable_1() {
        // equals to 'tee /dev/full out2 <multi_read' call
        let (at, mut ucmd) = at_and_ucmd!();
        let content = (1..=10).fold(String::new(), |mut output, x| {
            writeln!(output, "{x}").unwrap();
            output
        });
        let file_out = "tee_file_out";

        ucmd.arg("/dev/full")
            .arg(file_out)
            .pipe_in(&content[..])
            .fails()
            .stdout_contains(&content)
            .stderr_is("tee: /dev/full: No space left on device\n");

        assert_eq!(at.read(file_out), content);
    }

    #[test]
    fn test_tee_no_more_writeable_2() {
        use std::fs::File;
        let (at, mut ucmd) = at_and_ucmd!();
        let content = (1..=10).fold(String::new(), |mut output, x| {
            let _ = writeln!(output, "{x}");
            output
        });
        let file_out_a = "tee_file_out_a";
        let file_out_b = "tee_file_out_b";
        let dev_full = File::options().append(true).open("/dev/full").unwrap();

        let result = ucmd
            .arg(file_out_a)
            .arg(file_out_b)
            .set_stdout(dev_full)
            .pipe_in(content.as_bytes())
            .fails();

        assert_eq!(at.read(file_out_a), content);
        assert_eq!(at.read(file_out_b), content);
        assert!(result.stderr_str().contains("No space left on device"));
    }

    #[test]
    fn test_permission_denied_clean() {
        new_ucmd!()
            .arg("/dev/mem")
            .fails_with_code(1)
            .stderr_is("tee: /dev/mem: Permission denied\n");
    }

    fn bytes_of(at: &AtPath, name: &str) -> usize {
        at.read_bytes(name).len()
    }

    /// The `EPIPE` half of the MODE table of review follow-up 1, at process level: the
    /// stage's own output is a closed pipe, with a FILE sink beside it to show which output
    /// the run stopped at. The `ENOSPC` half is in `tests/golden/pipeline.yaml`
    /// (`tee-stdout-full-exit-nopipe`, recorded from GNU with stdout redirected to
    /// `/dev/full`), because this harness cannot give the stage a full stdout; the whole
    /// table, both error kinds and all five MODE values, is the unit test
    /// `upstream::tee::every_mode_answers_a_broken_pipe_and_a_full_disk_the_same_way`.
    ///
    /// What reaches the FILE is asserted as complete-or-empty, never as a byte count: how
    /// much goes out before a closed downstream ends the run varies in the reference too
    /// (8, 16 or 24 KiB in six runs of `yes | head -c 300000 | tee f g | head -c 1`).
    #[test]
    fn each_mode_answers_a_closed_stdout_the_way_gnu_does() {
        // `ends`: does the run stop at stdout, leaving the FILE only what its open left?
        // That is `write_answer(mode, EPIPE).exit_now`, row for row — and note it is not
        // the same set as for a non-pipe error (`exit-nopipe` ignores an `EPIPE` and goes
        // on, and no MODE stops at one), which is why the two halves are separate tables.
        for (what, flag, ends) in [
            ("no MODE", "", true), // the `SIGPIPE` death
            ("-p", "-p", false),
            ("warn", "--output-error=warn", false),
            ("warn-nopipe", "--output-error=warn-nopipe", false),
            ("exit", "--output-error=exit", true),
            ("exit-nopipe", "--output-error=exit-nopipe", false),
        ] {
            let (at, mut ucmd) = at_and_ucmd!();
            if !flag.is_empty() {
                ucmd.arg(flag);
            }
            let proc = ucmd.arg("f").set_stdout(make_broken_pipe());
            let (content, output) = run_tee(proc);
            let ignores = matches!(
                flag,
                "-p" | "--output-error=warn-nopipe" | "--output-error=exit-nopipe"
            );
            if flag.is_empty() {
                // `SIGPIPE` is live: the death, and nothing said.
                expect_silent_failure(&output);
            } else if ignores {
                expect_success(&output);
            } else {
                expect_failure(&output, "'standard output': Broken pipe");
            }
            assert_eq!(
                bytes_of(&at, "f"),
                if ends { 0 } else { content.len() },
                "{what}: an ignored or warned-about `EPIPE` costs the FILE nothing; one that ends the run does"
            );
        }
    }
}

// Additional cross-platform tee tests to cover GNU compatibility around --output-error
#[test]
fn test_output_error_flag_without_value_defaults_warn_nopipe() {
    // When --output-error is present without an explicit value, it should default to warn-nopipe
    // We can't easily simulate a broken pipe across all platforms here, but we can ensure
    // the flag is accepted without error and basic tee functionality still works.
    let (at, mut ucmd) = at_and_ucmd!();
    let file_out = "tee_output_error_default.txt";
    let content = "abc";

    let result = ucmd
        .arg("--output-error")
        .arg(file_out)
        .pipe_in(content)
        .succeeds();

    result.stdout_is(content);
    assert!(at.file_exists(file_out));
    assert_eq!(at.read(file_out), content);
}

// Unix-only: presence-only --output-error should not crash on broken pipe.
// Current implementation may exit zero; we only assert the process exits to avoid flakiness.
// TODO: When semantics are aligned with GNU warn-nopipe, strengthen assertions here.
#[cfg(all(unix, not(target_os = "freebsd")))]
#[test]
fn test_output_error_presence_only_broken_pipe_unix() {
    let (read, write) = std::io::pipe().expect("Failed to create pipe");
    // Close the read end to simulate a broken pipe on stdout
    drop(read);
    let content = (0..10_000).map(|_| "x").collect::<String>();
    let result = new_ucmd!()
        .arg("--output-error") // presence-only flag
        .set_stdout(write)
        .pipe_in(content.as_bytes())
        .run();

    // Assert that a status was produced (i.e., process exited) and no crash occurred.
    assert!(result.try_exit_status().is_some(), "process did not exit");
}

// Skip on FreeBSD due to repeated CI hangs in FreeBSD VM (see PR #8684)
#[cfg(all(unix, not(target_os = "freebsd")))]
#[test]
fn test_broken_pipe_early_termination_stdout_only() {
    let (read, write) = std::io::pipe().expect("Failed to create pipe");
    // Create a broken stdout
    drop(read);
    let content = (0..10_000).map(|_| "x").collect::<String>();
    let mut proc = new_ucmd!();
    let result = proc
        .set_stdout(write)
        .ignore_stdin_write_error()
        .pipe_in(content.as_bytes())
        .run();
    // GNU tee exits nonzero on broken pipe unless configured otherwise; implementation
    // details vary by mode, but we should not panic and should return an exit status.
    // Assert that a status was produced (i.e., process exited) and no crash occurred.
    assert!(result.try_exit_status().is_some(), "process did not exit");
}

// gvnix additions, not upstream's: the `EPIPE`-on-an-operand case, which the reference
// treats as a `SIGPIPE` death in the default MODE and as an ignorable error in the nopipe
// ones. A FILE operand that is a FIFO whose reader goes away is the only way to reach it
// (stdout's own `EPIPE` is answered by the core, 04 §4). Measured with the pinned
// coreutils 9.4:
//   mkfifo p; (head -c 1000 p >/dev/null &); tee p < 50k-lines >/dev/null   -> 141, silent
//   the same with -p                                                       -> 0, silent
// The input is a file, not a pipe: `tee` blocks opening the FIFO until this process reads
// it, so a piped input would fill and both sides would wait for each other.
#[test]
#[cfg(unix)]
fn a_broken_fifo_operand_ends_the_run_like_sigpipe() {
    use std::io::Read;
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkfifo("p");
    let content: Vec<u8> = (1..=50_000u32)
        .flat_map(|i| format!("line {i}\n").into_bytes())
        .collect();
    at.write_bytes("in", &content);
    let child = ucmd
        .arg("p")
        .set_stdin(std::fs::File::open(at.plus("in")).expect("open the input"))
        .set_stdout(Stdio::null())
        .run_no_wait();
    // Read a little, then close: the pipe cannot hold the rest, so the next write fails.
    {
        let mut r = std::fs::File::open(at.plus("p")).expect("open the fifo for reading");
        let mut buf = [0u8; 1000];
        let n = r.read(&mut buf).expect("read from the fifo");
        assert!(n > 0, "the fifo had bytes to read");
    }
    let result = child.wait().expect("wait for tee");
    assert_eq!(result.code(), 141, "the reference dies of SIGPIPE");
    assert_eq!(result.stderr_str(), "", "and it says nothing");
}

#[test]
#[cfg(unix)]
fn a_broken_fifo_operand_is_ignored_in_the_nopipe_modes() {
    use std::io::Read;
    for flag in [
        "-p",
        "--output-error=warn-nopipe",
        "--output-error=exit-nopipe",
    ] {
        let (at, mut ucmd) = at_and_ucmd!();
        at.mkfifo("p");
        let content: Vec<u8> = (1..=50_000u32)
            .flat_map(|i| format!("line {i}\n").into_bytes())
            .collect();
        at.write_bytes("in", &content);
        let child = ucmd
            .arg(flag)
            .arg("p")
            .set_stdin(std::fs::File::open(at.plus("in")).expect("open the input"))
            .set_stdout(Stdio::null())
            .run_no_wait();
        {
            let mut r = std::fs::File::open(at.plus("p")).expect("open the fifo for reading");
            let mut buf = [0u8; 1000];
            let _ = r.read(&mut buf);
        }
        let result = child.wait().expect("wait for tee");
        result.succeeded();
        result.no_stderr();
    }
}

#[test]
fn test_write_failure_reports_error_and_nonzero_exit() {
    // Simulate a file open failure which should be reported via show_error and cause a failure
    let (at, mut ucmd) = at_and_ucmd!();
    // Create a directory and try to use it as an output file (open will fail)
    at.mkdir("out_dir");

    let result = ucmd.arg("out_dir").pipe_in("data").fails();

    assert!(!result.stderr_str().is_empty());
}
