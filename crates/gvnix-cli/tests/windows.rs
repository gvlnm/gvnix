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

/// A path has one kind of separator: the one it was typed with, and `/` in the shell, in which
/// `\` is an escape.
#[test]
fn separators_are_not_mixed() {
    let d = std::env::temp_dir().join(format!("gvnix-sep-{}", std::process::id()));
    std::fs::create_dir_all(d.join("s")).unwrap();
    std::fs::write(d.join("s").join("f.txt"), "x\n").unwrap();
    let back = d.to_str().unwrap().replace('/', "\\");
    let slash = back.replace('\\', "/");
    for (dir, sep, other) in [(&back, '\\', '/'), (&slash, '/', '\\')] {
        let to = format!("{dir}{sep}t");
        let file = format!("{dir}{sep}s{sep}f.txt");
        for args in [
            &["find", dir.as_str(), "-name", "f.txt"] as &[&str],
            &["find", dir, "-path", "*/s/f*"],
            &["find", dir, "-regex", ".*/s/f.txt"],
            &["du", "-a", dir],
            &["grep", "-r", "x", dir],
            &["ls", "-R", dir],
            &["mktemp", "-u", "-p", dir],
            &["cp", "-rv", &format!("{dir}{sep}s"), &to],
            &["mv", "-v", &format!("{to}{sep}f.txt"), dir],
            &["rm", "-v", &format!("{dir}{sep}s{sep}f.txt")],
            &["mv", "-v", &format!("{dir}{sep}f.txt"), &to],
            &[
                "ln",
                "-v",
                &format!("{to}{sep}f.txt"),
                &format!("{dir}{sep}s"),
            ],
            &["install", "-v", &format!("{to}{sep}f.txt"), dir],
            &["install", "-dv", &format!("{dir}{sep}m{sep}n")],
            &[
                "install",
                "-Dv",
                &format!("{dir}{sep}f.txt"),
                &format!("{dir}{sep}m{sep}o{sep}g"),
            ],
            &["rm", "-v", &format!("{dir}{sep}f.txt")],
            &["rm", "-rv", &format!("{dir}{sep}m"), &to],
        ] {
            let (out, err, code) = gvnix(args);
            assert_eq!(code, Some(0), "{args:?}: {err}");
            assert!(out.contains(dir.as_str()), "{args:?}: {out}");
            assert!(!out.contains(other), "{args:?}: {out}");
        }
        assert_eq!(gvnix(&["find", dir, "-name", "f.txt"]).0.trim(), file);
    }
    let script = format!(
        "cd '{back}'; pwd; pwd -P; echo $PWD ~+; cd s; echo $OLDPWD; ls ../s/*; cd -; \
         HOME='{back}'; echo ~ ~/s; echo ~/s/*; cmd /c 'echo ran'"
    );
    let (out, err, code) = gvnix(&["sh", "-c", &script]);
    assert_eq!(code, Some(0), "{err}");
    assert!(!out.contains('\\') && out.contains("ran"), "{out}{err}");
    std::fs::remove_dir_all(d).unwrap();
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
