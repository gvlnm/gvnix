//! `gvnix --batch` (01 N6): many commands in one process, one per line.

use std::io::Write;
use std::process::{Command, Stdio};

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

fn run(args: &[&str], stdin: &[u8], dir: &std::path::Path) -> (String, String, i32) {
    let mut c = Command::new(GVNIX)
        .args(args)
        .current_dir(dir)
        .env_remove("GVNIX_PIPEFAIL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin.take().unwrap().write_all(stdin).unwrap();
    let o = c.wait_with_output().unwrap();
    (
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
        o.status.code().unwrap_or(-1),
    )
}

const SCRIPT: &str = "\
# a comment, then a blank line

echo one
seq 2 | wc -l
cat nosuch
   echo after the failure
";

#[test]
fn each_line_runs_and_the_status_is_the_last_failures() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("s.txt"), SCRIPT).unwrap();
    let (out, err, code) = run(&["--batch", "s.txt"], b"", d.path());
    assert_eq!(out, "one\n2\nafter the failure\n");
    assert!(err.contains("nosuch"), "{err}");
    assert_eq!(code, 1);
    // --batch-stop: nothing after the first failure
    let (out, _, code) = run(&["--batch", "--batch-stop", "s.txt"], b"", d.path());
    assert_eq!((out.as_str(), code), ("one\n2\n", 1));
}

#[test]
fn the_script_can_come_from_stdin_and_a_clean_run_is_zero() {
    let d = tempfile::tempdir().unwrap();
    let (out, err, code) = run(&["--batch", "-"], b"echo a\necho b | rev\n", d.path());
    assert_eq!((out.as_str(), err.as_str(), code), ("a\nb\n", "", 0));
}

#[test]
fn usage_and_unreadable_scripts_are_errors() {
    let d = tempfile::tempdir().unwrap();
    let (_, err, code) = run(&["--batch"], b"", d.path());
    assert_eq!(code, 2);
    assert!(err.contains("usage: gvnix --batch"), "{err}");
    let (_, err, code) = run(&["--batch", "missing.txt"], b"", d.path());
    assert_eq!(code, 2);
    assert!(err.starts_with("gvnix: --batch: missing.txt: "), "{err}");
}
