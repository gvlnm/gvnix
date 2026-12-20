//! Upstream tests ported from uutils (08 §4 step 9.2): all of
//! `vendor/uutils-procps/tests/by-util/test_pwdx.rs` (uutils/procps@7d9faf8e), ported under
//! their upstream names. What they check needs a *real* `/proc` — a fixture tree's
//! `/proc/<pid>/cwd` is a link the host's file system answers, and "not there" is a live
//! absence — so the live process here is the test runner itself (upstream's choice:
//! `process::id()`), and the missing pid is `999999` as upstream has it.
//!
//! Run with `cargo xtask uutils-tests pwdx`.

use std::process;

use gvnix_test::new_ucmd;

/// A run's stdout and stderr as text, and its exit code.
fn run_words(args: &[&str]) -> (String, String, i32) {
    let out = new_ucmd!().args(args).run();
    (
        String::from_utf8_lossy(out.stdout()).into_owned(), // lint: allow(lossy) test output
        String::from_utf8_lossy(out.stderr()).into_owned(), // lint: allow(lossy) test output
        out.code(),
    )
}

/// The runner's own pid, and the one line `pwdx <pid>` writes for it.
fn self_pid() -> (u32, String) {
    let pid = process::id();
    let (o, e, c) = run_words(&[&pid.to_string()]);
    assert_eq!(c, 0, "{e}");
    (pid, o)
}

#[test]
fn test_no_args() {
    // upstream: `new_ucmd!().fails().code_is(1)` — and the reference prints the whole usage
    // there, which is the whole message (NOTES.md).
    let (_, e, c) = run_words(&[]);
    assert_eq!(c, 1);
    assert!(e.ends_with("pwdx(1).\n"), "{e:?}");
}

#[test]
fn test_valid_pid() {
    let (pid, one) = self_pid();
    // upstream: `^{pid}: .+\n$` — the operand echoed, `: `, then the directory, one line
    assert_eq!(one.lines().count(), 1, "{one:?}");
    assert!(one.starts_with(&format!("{pid}: ")), "{one:?}");
    assert!(one.ends_with('\n'));
}

#[test]
fn test_multiple_valid_pids() {
    let (pid, one) = self_pid();
    // upstream: `(?m)^{pid}: .+$` — one line per operand, duplicates and all
    let (o, _, c) = run_words(&[&pid.to_string(), &pid.to_string()]);
    assert_eq!(c, 0);
    assert_eq!(o, format!("{one}{one}"));
}

#[test]
fn test_non_existing_pid() {
    let non_existing_pid = "999999";
    let (o, e, c) = run_words(&[non_existing_pid]);
    assert_eq!(c, 1);
    assert!(o.is_empty(), "{o:?}");
    assert_eq!(e, format!("{non_existing_pid}: No such process\n"));
}

#[test]
fn test_non_existing_and_existing_pid() {
    let (pid, one) = self_pid();
    let non_existing_pid = "999999";

    // the order the operands came in changes only the streams' contents, never the lines
    // (measured; NOTES.md, known difference 1)
    for args in [
        vec![non_existing_pid.to_string(), pid.to_string()],
        vec![pid.to_string(), non_existing_pid.to_string()],
    ] {
        let argv: Vec<&str> = args.iter().map(String::as_str).collect();
        let (o, e, c) = run_words(&argv);
        assert_eq!(c, 1, "{argv:?}");
        assert_eq!(o, one, "{argv:?}");
        assert_eq!(
            e,
            format!("{non_existing_pid}: No such process\n"),
            "{argv:?}"
        );
    }
}

#[test]
fn test_invalid_pid() {
    for invalid_pid in ["0", "invalid"] {
        let (o, e, c) = run_words(&[invalid_pid]);
        assert_eq!(c, 1, "{invalid_pid}");
        assert!(o.is_empty(), "{invalid_pid}");
        assert!(
            e.contains(&format!("invalid process id: {invalid_pid}")),
            "{e:?}"
        );
    }
}

#[test]
fn test_invalid_and_valid_pid() {
    let (pid, one) = self_pid();
    let invalid_pid = "invalid";

    // the bad operand ends the run where it is met (pwdx.c's `errx`): the line of a good
    // operand before it stays, one after it is never printed (measured; NOTES.md)
    let (o, e, c) = run_words(&[invalid_pid, &pid.to_string()]);
    assert_eq!(c, 1);
    assert!(o.is_empty(), "{o:?}");
    assert!(
        e.contains(&format!("invalid process id: {invalid_pid}")),
        "{e:?}"
    );

    let (o, e, c) = run_words(&[&pid.to_string(), invalid_pid]);
    assert_eq!(c, 1);
    assert_eq!(o, one);
    assert!(
        e.contains(&format!("invalid process id: {invalid_pid}")),
        "{e:?}"
    );
}

#[test]
fn test_proc_path_pid() {
    let (pid, one) = self_pid();
    let proc_form = format!("/proc/{pid}");
    let proc_one = format!("{proc_form}: {}", &one[pid.to_string().len() + 2..]);

    // the operand is echoed as typed, `/proc/` and all
    let (o, _, c) = run_words(&[&proc_form]);
    assert_eq!(c, 0);
    assert_eq!(o, proc_one);

    let (o, e, c) = run_words(&["/proc/999999"]);
    assert_eq!(c, 1);
    assert!(o.is_empty(), "{o:?}");
    assert_eq!(e, "/proc/999999: No such process\n");

    for invalid_pid in ["/proc/0", "/proc/", "/proc/self"] {
        let (o, e, c) = run_words(&[invalid_pid]);
        assert_eq!(c, 1, "{invalid_pid}");
        assert!(o.is_empty(), "{invalid_pid}");
        assert!(
            e.contains(&format!("invalid process id: {invalid_pid}")),
            "{e:?}"
        );
    }
}

#[test]
fn test_invalid_arg() {
    // upstream: `.fails().code_is(1)` only; the reference prints `pwdx: unrecognized
    // option '--definitely-invalid'` and the usage, exit 1 (NOTES.md).
    let (_, e, c) = run_words(&["--definitely-invalid"]);
    assert_eq!(c, 1);
    assert!(e.ends_with("pwdx(1).\n"), "{e:?}");
}
