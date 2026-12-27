//! `gvnix sh`, `kill`, `free`, `ip` and `ping` on Windows, run there with the program in
//! `GVNIX_TEST_EXE` (as `serve.rs`).
#![cfg(windows)]

use std::process::{Command, Stdio};

fn gvnix(args: &[&str]) -> (String, String, Option<i32>) {
    let exe = std::env::var_os("GVNIX_TEST_EXE");
    let o = Command::new(exe.unwrap_or_else(|| env!("CARGO_BIN_EXE_gvnix").into()))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (text(&o.stdout), text(&o.stderr), o.status.code())
}

/// A command keeps its name, and a pipeline runs, though a child has no `argv[0]` of its own.
#[test]
fn the_shell_runs_commands_and_pipelines() {
    for (script, want) in [
        (
            "printf 'b\\na\\n' > sh-test.txt; cat sh-test.txt; rm sh-test.txt",
            "b\na\n",
        ),
        ("seq 5 | sort -r | head -n 2", "5\n4\n"),
        ("seq 3 | while read x; do echo n$x; done", "n1\nn2\nn3\n"),
        ("seq 100000 | head -n 1", "1\n"),
        (
            "ls no-such-file 2>/dev/null | cat; echo ${PIPESTATUS[*]}",
            "2 0\n",
        ),
        ("x=$(echo a | cat); echo $x", "a\n"),
        ("sh -c 'echo in'", "in\n"),
    ] {
        let (out, err, code) = gvnix(&["sh", "-c", script]);
        assert_eq!((out.as_str(), code), (want, Some(0)), "{script}: {err}");
    }
}

#[test]
fn kill_ends_a_process() {
    let mut c = Command::new("cmd")
        .args(["/c", "pause"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let pid = c.id().to_string();
    assert_eq!(gvnix(&["kill", "-0", &pid]).2, Some(0));
    assert!(c.try_wait().unwrap().is_none(), "0 only asks");
    assert_eq!(gvnix(&["kill", &pid]).2, Some(0));
    assert_eq!(c.wait().unwrap().code(), Some(128 + 15));
    let (_, err, code) = gvnix(&["kill", &pid]);
    assert_eq!(code, Some(1));
    assert!(err.contains("No such process"), "{err}");
}

#[test]
fn memory_interfaces_and_an_echo() {
    let (out, err, code) = gvnix(&["free"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("Mem:") && out.contains("Swap:"), "{out}");
    let (out, err, code) = gvnix(&["ip", "addr"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("inet 127.0.0.1/8 scope host"), "{out}");
    let (out, err, code) = gvnix(&["ping", "-c", "1", "127.0.0.1"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("1 received, 0% packet loss"), "{out}");
}
