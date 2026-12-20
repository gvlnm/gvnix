//! `gvnix explain`, `--explain`, `--dry-run [--stats]` (C4.5): snapshot tests through the real
//! binary.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

fn gvnix(dir: &Path, args: &[&str], stdin: &[u8]) -> Output {
    let mut c = Command::new(GVNIX);
    c.args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("LC_ALL", "C.UTF-8")
        .env("TZ", "UTC")
        .env("HOME", dir)
        .env("GVNIX_HOME", dir.join(".gvnix-home"))
        .env("GVNIX_TEST_NOW", "2026-01-01T00:00:00Z")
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

fn run(d: &Path, args: &[&str]) -> (String, String, i32) {
    let o = gvnix(d, args, b"");
    let tmp = d.display().to_string();
    (
        String::from_utf8_lossy(&o.stdout).replace(&tmp, "<tmp>"),
        String::from_utf8_lossy(&o.stderr).into_owned(),
        o.status.code().unwrap_or(-1),
    )
}

/// `gvnix explain`: the plan per stage (runs, input, output fields, lowering, the query and
/// its plan), then the actions; nothing runs.
#[test]
fn explain_prints_the_plan() {
    let d = tmp();
    let (out, err, code) = run(
        d.path(),
        &["explain", "seq 10 --sql 'WHERE n > 7' | cut -f n"],
    );
    assert_eq!((err.as_str(), code), ("", 0));
    assert_eq!(
        out,
        "stage 1: seq 10 --sql 'WHERE n > 7'\n\
         \x20 runs: in process\n\
         \x20 input: bytes\n\
         \x20 output: rows coreutils.seq {n, line}\n\
         \x20 lowering: opaque\n\
         \x20 + query: --sql 'WHERE n > 7'\n\
         \x20   plan: Applet > Filter\n\
         \x20   output: coreutils.seq {n, line} as the applet's text\n\
         stage 2: cut -f n\n\
         \x20 runs: in process\n\
         \x20 input: rows\n\
         \x20 output: rows coreutils.seq {n}\n\
         \x20 lowering: project n\n\
         actions:\n\
         \x20 seq.generate (Read) \n\
         \x20 cut.read (Read) \n"
    );
}

/// `--explain` on a command: routes, ports and error routes shown; no port file is created.
#[test]
fn explain_shows_routes_and_opens_nothing() {
    let d = tmp();
    std::fs::create_dir(d.path().join("d")).unwrap();
    let (out, _, code) = run(
        d.path(),
        &[
            "ls",
            "d",
            "--sql",
            "SELECT name, size",
            "--out_Big=size > 1",
            "--port",
            "Big=big.txt?format=jsonl",
            "--err_E=errno = 'ENOENT'",
            "--port",
            "E=e.txt",
            "--explain",
        ],
    );
    assert_eq!(code, 0);
    for want in [
        "    route --err_E=\"errno = 'ENOENT'\" -> E=file:e.txt\n",
        "  + query: --sql 'SELECT name, size'\n",
        "    plan: Applet > Project\n",
        "    output: gvnix.query {name, size} as fields separated by tabs\n",
        "    route --out_Big='size > 1' -> Big=file:big.txt?format=jsonl\n",
        "  port.write (Write) <tmp>/big.txt\n",
    ] {
        assert!(out.contains(want), "missing {want:?} in\n{out}");
    }
    assert!(!d.path().join("big.txt").exists() && !d.path().join("e.txt").exists());
}

/// Stages that are not native, and the decode stage of `from`/`--in`.
#[test]
fn explain_external_legacy_and_decode() {
    let d = tmp();
    let (out, _, _) = run(
        d.path(),
        &[
            "explain",
            "cat f | xxd | cat --in jsonl,at=output --sql 'WHERE a = 1' | wc --in csv",
        ],
    );
    assert!(
        out.contains("stage 2: xxd\n  runs: external program (bytes in, bytes out)\n"),
        "{out}"
    );
    assert!(
        out.contains(
            "  + decode: jsonl records the applet writes (fields from the first 100 records)\n    query: --sql 'WHERE a = 1'\n    output: jsonl\n"
        ),
        "{out}"
    );
    assert!(out.contains("  gvnix.exec (Exec) xxd\n"), "{out}");
    assert!(
        out.contains("stage 4: wc --in csv\n  + decode first: csv records on its input"),
        "the input decode stage comes before its applet: {out}"
    );
}

/// `--dry-run` authorizes without running; `--stats` adds what is known before running.
#[test]
fn dry_run_authorizes_and_estimates() {
    let d = tmp();
    std::fs::write(d.path().join("a.txt"), "one\n").unwrap();
    let (out, err, code) = run(d.path(), &["wc", "a.txt", "nope", "--dry-run", "--stats"]);
    assert_eq!((err.as_str(), code), ("", 0));
    assert!(
        out.ends_with(
            "authorization: allowed\nestimate: reads 1 file(s), 4 bytes; 1 path(s) not found \
         (directories and standard input not counted)\n"
        ),
        "{out}"
    );
    // a refused command is refused by --dry-run too, and nothing runs
    let o = gvnix_env(
        d.path(),
        &["cat", "a.txt", "--dry-run"],
        &[("GVNIX_TEST_POLICY", "deny")],
    );
    assert_eq!(o.status.code(), Some(126));
    assert_eq!(o.stdout, b"");
    let (_, err, code) = run(d.path(), &["cat", "a.txt", "--stats"]);
    assert_eq!(code, 2);
    assert!(err.contains("--stats goes with --dry-run"), "{err}");
}

fn gvnix_env(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut c = Command::new(GVNIX);
    c.args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("LC_ALL", "C.UTF-8")
        .env("HOME", dir)
        .env("GVNIX_HOME", dir.join(".gvnix-home"))
        .stdin(Stdio::null());
    for (k, v) in env {
        c.env(k, v);
    }
    c.output().unwrap()
}

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

/// api-0.74: what a stage computes is folded back from the end of the pipeline. A
/// consumer with its own `--select` narrows everything before it, and a field a later stage
/// sorts on reaches the producer through the stages between. Before, each pair was planned
/// as if its consumer read everything, and a consumer with a query was skipped: `ls -lR |
/// sort -k size --select name` computed every `ls -l` field, and `find | sort -k size |
/// sort -k mtime` sorted on an `mtime` nobody computed (empty, in arrival order).
#[test]
fn pushdown_is_folded_through_the_whole_pipeline() {
    let t = tmp();
    let d = t.path();
    std::fs::create_dir_all(d.join("t/s")).unwrap();
    for (n, secs) in [("t/a", 300u64), ("t/s/b", 100), ("t/c", 200)] {
        let f = std::fs::File::create(d.join(n)).unwrap();
        f.set_len(secs).unwrap();
        f.set_modified(
            std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + secs),
        )
        .unwrap();
    }
    let stage1 = |pipeline: &str| -> String {
        let (out, err, code) = run(d, &["explain", pipeline]);
        assert_eq!(code, 0, "{err}");
        out.lines()
            .skip_while(|l| !l.starts_with("stage 1"))
            .find(|l| l.contains("output:"))
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    assert_eq!(
        stage1("ls -lR t | sort -k size --select name"),
        "output: rows coreutils.ls {name, size}"
    );
    assert_eq!(
        stage1("find t -type f | sort -k size | sort -k mtime --select path"),
        "output: rows gvnix.find {path, size, mtime}"
    );
    // and the sort on the field that had to travel two stages is right
    let (out, err, code) = run(
        d,
        &[
            "run",
            "find t -type f | sort -k size | sort -k mtime --select path",
        ],
    );
    assert_eq!((err.as_str(), code), ("", 0));
    assert_eq!(out, "t/s/b\nt/c\nt/a\n");
}
