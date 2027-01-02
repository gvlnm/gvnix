//! Runner integration tests (06 §7, C1.8–C1.10), against the real `gvnix` binary.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

/// Runs `gvnix ARGS` in `dir` with a clean environment and a hard deadline (a runaway
/// child tree must fail the test, not hang it).
fn gvnix(dir: &Path, args: &[&str], env: &[(&str, &str)], stdin: &[u8]) -> Output {
    let mut c = Command::new(GVNIX);
    c.args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("LC_ALL", "C.UTF-8")
        .env("HOME", dir)
        .env("GVNIX_HOME", dir.join(".gvnix-home"))
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().expect("spawn gvnix");
    let mut sin = child.stdin.take().unwrap();
    let data = stdin.to_vec();
    let w = std::thread::spawn(move || {
        let _ = sin.write_all(&data);
    });
    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    let out = match rx.recv_timeout(Duration::from_secs(20)) {
        Ok(o) => o.unwrap(),
        Err(_) => {
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
            panic!("gvnix {args:?} did not finish within 20 s");
        }
    };
    let _ = w.join();
    out
}

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn m1_exit_gate_three_cats_are_byte_identical() {
    let d = tmp();
    let data: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(d.path().join("f"), &data).unwrap();
    let o = gvnix(d.path(), &["run", "cat f | cat | cat"], &[], b"");
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(o.stdout == data, "output differs from input");
}

#[test]
fn flags_in_the_middle_and_at_the_end() {
    let d = tmp();
    std::fs::write(d.path().join("f"), b"a\r\n\n\n\tb").unwrap();
    let o = gvnix(d.path(), &["run", "cat f | cat -n | cat -A"], &[], b"");
    assert_eq!(o.stdout, b"     1^Ia^M$\n     2^I$\n     3^I$\n     4^I^Ib");
}

#[test]
fn redirections() {
    let d = tmp();
    std::fs::write(d.path().join("in"), b"x\n").unwrap();
    let o = gvnix(
        d.path(),
        &["run", "cat < in | cat -n > out 2> err"],
        &[],
        b"",
    );
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(std::fs::read(d.path().join("out")).unwrap(), b"     1\tx\n");
    let o = gvnix(d.path(), &["run", "cat in >> out"], &[], b"");
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(
        std::fs::read(d.path().join("out")).unwrap(),
        b"     1\tx\nx\n"
    );
    let o = gvnix(d.path(), &["run", "cat < missing"], &[], b"");
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("missing: No such file"));
}

#[test]
fn external_stages_and_status() {
    let d = tmp();
    let o = gvnix(
        d.path(),
        &["run", "printf 'b\\na\\n' | cat -n | sort -r"],
        &[],
        b"",
    );
    assert_eq!(o.stdout, b"     2\ta\n     1\tb\n");
    let o = gvnix(d.path(), &["run", "false | cat"], &[], b"");
    assert_eq!(o.status.code(), Some(0), "last stage wins without pipefail");
    let o = gvnix(d.path(), &["run", "--pipefail", "false | cat"], &[], b"");
    assert_eq!(o.status.code(), Some(1));
    let o = gvnix(d.path(), &["run", "cat | no-such-command-xyz"], &[], b"");
    assert_eq!(o.status.code(), Some(127));
}

#[test]
fn panic_in_one_stage_is_reported_and_the_others_stop() {
    let d = tmp();
    std::fs::write(d.path().join("f"), b"x\n").unwrap();
    let o = gvnix(
        d.path(),
        &["run", "seq 1 100000000 | cat | head -n 1"],
        &[("GVNIX_TEST_PANIC", "cat")],
        b"",
    );
    assert_eq!(o.status.code(), Some(70));
    assert!(String::from_utf8_lossy(&o.stderr).contains("cat: internal error: injected panic"));
}

#[test]
fn legacy_stages_run_as_child_processes_without_recursing() {
    let d = tmp();
    std::fs::create_dir(d.path().join(".gvnix")).unwrap();
    std::fs::write(d.path().join(".gvnix/config.yml"), "legacy: [cat]\n").unwrap();
    std::fs::write(d.path().join("f"), b"a\nb\n").unwrap();
    let o = gvnix(d.path(), &["run", "cat -n f | cat -A"], &[], b"");
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(o.stdout, b"     1^Ia$\n     2^Ib$\n");
    let o = gvnix(d.path(), &["--gvnix-legacy", "nosuch"], &[], b"");
    assert_eq!(o.status.code(), Some(127));
}

#[test]
fn policy_refuses_the_whole_pipeline_before_anything_runs() {
    let d = tmp();
    let o = gvnix(
        d.path(),
        &["run", "cat | cat > created"],
        &[("GVNIX_TEST_POLICY", "deny")],
        b"",
    );
    assert_eq!(o.status.code(), Some(126));
    assert!(!d.path().join("created").exists());
}

#[test]
fn syntax_errors_and_reserved_options() {
    let d = tmp();
    let o = gvnix(d.path(), &["run", "cat |"], &[], b"");
    assert_eq!(o.status.code(), Some(2));
    let o = gvnix(d.path(), &["cat", "--crlf", "x"], &[], b"");
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("--crlf is not supported"));
    // M4: --routes reads its file at plan time
    let o = gvnix(d.path(), &["cat", "--routes", "r.yaml"], &[], b"");
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("--routes: "));
    // M4 (C4.4): --emit works; an unknown format is refused before anything runs
    let o = gvnix(d.path(), &["cat", "--emit", "jsonl"], &[], b"a\n");
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(o.stdout, b"{\"line\":\"a\",\"lineno\":1}\n");
    let o = gvnix(d.path(), &["cat", "--emit", "yaml"], &[], b"a\n");
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&o.stderr),
        "cat: --emit: unknown format 'yaml' (formats: text, jsonl, jsonl+schema, ljsonl, csv, tsv, msgpack, cbor, bson, fmt:TEMPLATE)\n"
    );
    // M3: --sql is planned; an unknown field is a plan-time error (exit 1), nothing runs
    let o = gvnix(d.path(), &["cat", "--sql", "WHERE x"], &[], b"a\n");
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(o.stdout, b"");
    assert_eq!(
        String::from_utf8_lossy(&o.stderr),
        "cat: --sql 'WHERE x': column 7: unknown field 'x' (fields: line, lineno)\n"
    );
    let o = gvnix(d.path(), &["cat", "--out", "x"], &[], b"");
    assert!(String::from_utf8_lossy(&o.stderr).contains("unrecognized option '--out'"));
}

#[test]
fn stdout_closed_by_its_reader_is_sigpipe_like() {
    let d = tmp();
    let data = vec![b'x'; 1 << 20];
    std::fs::write(d.path().join("f"), &data).unwrap();
    // `gvnix cat f | head -c1` in a shell: gvnix's stdout reader exits early.
    let mut c = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "'{GVNIX}' cat f | head -c1 >/dev/null; echo ${{PIPESTATUS:-x}}"
        ))
        .current_dir(d.path())
        .output()
        .unwrap();
    c.stdout.retain(|b| *b != b'\n');
    // sh has no PIPESTATUS; it only needs to finish (no hang, no panic message).
    assert!(
        c.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&c.stderr)
    );
}

/// Rows after a slow producer come out as they arrive, not when it ends: the query and
/// encoder stages flush before they wait (`tail -f log --sql …`; tail's CONTRACT_REQUEST
/// §4). The writer keeps the FIFO open for 3 s after its first line; the first row must
/// be on stdout well before that.
#[cfg(unix)]
#[test]
fn rows_stream_while_the_producer_waits() {
    use std::io::Read;
    let d = tempfile::tempdir().unwrap();
    let fifo = d.path().join("p");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    for args in [
        &["cat", "p", "--select", "line"][..],
        &["cat", "p", "--emit", "jsonl"],
        &["run", "cat p | cat --sql \"WHERE line LIKE 'E%'\""],
    ] {
        let f = fifo.clone();
        let writer = std::thread::spawn(move || {
            let mut w = std::fs::OpenOptions::new().write(true).open(f).unwrap();
            w.write_all(b"E1\n").unwrap();
            w.flush().unwrap();
            std::thread::sleep(Duration::from_secs(3));
            w.write_all(b"E2\n").unwrap();
        });
        let mut child = Command::new(GVNIX)
            .args(args)
            .current_dir(d.path())
            .env("LC_ALL", "C.UTF-8")
            .env("GVNIX_HOME", d.path().join(".gvnix-home"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = child.stdout.take().unwrap();
        let t = std::time::Instant::now();
        let mut first = [0u8; 1];
        out.read_exact(&mut first).unwrap();
        let waited = t.elapsed();
        let mut rest = Vec::new();
        out.read_to_end(&mut rest).unwrap();
        child.wait().unwrap();
        writer.join().unwrap();
        assert!(
            waited < Duration::from_secs(2),
            "{args:?}: first byte after {waited:?}"
        );
        let all = [&first[..], &rest[..]].concat();
        let all = String::from_utf8_lossy(&all);
        assert!(all.contains("E1") && all.contains("E2"), "{args:?}: {all}");
    }
}

/// api-0.87 (paste's CONTRACT_REQUEST §1): `2>&1` sends a stage's errors where its output
/// goes, in GNU's order (the error after the output written before it): stdout, a `>`
/// file, a byte pipe to the next stage. A next stage that reads rows cannot take them.
#[test]
fn stderr_joins_stdout() {
    let d = tmp();
    std::fs::write(d.path().join("f"), "a\nb\n").unwrap();
    let run = |cmd: &str| gvnix(d.path(), &["run", cmd], &[], b"");
    let o = run("cat f nofile 2>&1");
    assert_eq!(
        (
            String::from_utf8_lossy(&o.stdout).as_ref(),
            o.stderr.len(),
            o.status.code()
        ),
        ("a\nb\ncat: nofile: No such file or directory\n", 0, Some(1))
    );
    let o = run("cat f nofile > o 2>&1");
    assert_eq!((o.stdout.len(), o.stderr.len()), (0, 0));
    assert_eq!(
        std::fs::read_to_string(d.path().join("o")).unwrap(),
        "a\nb\ncat: nofile: No such file or directory\n"
    );
    let o = run("cat nofile 2>&1 | wc -l");
    assert_eq!(
        (String::from_utf8_lossy(&o.stdout).trim(), o.stderr.len()),
        ("1", 0)
    );
    let o = run("ls nofile 2>&1 | cut -f name");
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("reads this stage's rows"));
}
