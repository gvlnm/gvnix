//! Routing (C4.1–C4.3, C4.7; 02 §6, §7) through the real binary: `--out_*`/`--err_*`, copy
//! rules, `--port` schemes and formats, and the plan-time errors. The shared routing suite of
//! 03 C4.7, written as integration tests (the golden harness is per applet).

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

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn ok(d: &Path, args: &[&str], stdin: &[u8]) -> String {
    let o = gvnix(d, args, stdin);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

fn read(d: &Path, f: &str) -> String {
    std::fs::read_to_string(d.join(f)).unwrap_or_else(|e| panic!("{f}: {e}"))
}

fn refused(d: &Path, args: &[&str], code: i32, msg: &str) {
    let o = gvnix(d, args, b"");
    assert_eq!(o.status.code(), Some(code), "{args:?}");
    assert_eq!(o.stdout, b"", "{args:?}: nothing runs");
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(e.contains(msg), "{args:?}: {e}");
}

/// First match wins, in command-line order; a row no rule takes goes to stdout; a NULL or
/// ABSENT field makes a condition unknown, so the row falls through (02 §6).
#[test]
fn first_match_wins_and_the_rest_go_out() {
    let d = tmp();
    let out = ok(
        d.path(),
        &[
            "seq",
            "10",
            "--out_Big=n > 7",
            "--port",
            "Big=big.txt",
            "--out_Even=n % 2 = 0",
            "--port",
            "Even=even.txt",
        ],
        b"",
    );
    assert_eq!(out, "1\n3\n5\n7\n");
    assert_eq!(read(d.path(), "big.txt"), "8\n9\n10\n");
    assert_eq!(read(d.path(), "even.txt"), "2\n4\n6\n");
}

/// `+=` copies a row and lets it go on (owner's decision 2026-11-14); `TRUE` copies all.
#[test]
fn copy_rules_tee_and_mix_with_plain_rules() {
    let d = tmp();
    let out = ok(
        d.path(),
        &[
            "seq",
            "5",
            "--out_All+=TRUE",
            "--port",
            "All=all.txt",
            "--out_Odd=n % 2 = 1",
            "--port",
            "Odd=odd.txt",
            "--out_Late+=n > 3",
            "--port",
            "Late=late.txt",
        ],
        b"",
    );
    assert_eq!(out, "2\n4\n");
    assert_eq!(read(d.path(), "all.txt"), "1\n2\n3\n4\n5\n");
    assert_eq!(read(d.path(), "odd.txt"), "1\n3\n5\n");
    // the copy rule after a plain rule sees only rows the plain rule did not take
    assert_eq!(read(d.path(), "late.txt"), "4\n");
}

/// Ports write the stage's format: the applet's text, `--emit`, or the port's `?format=`;
/// `append=true` appends; `null:` drops; `fd:N` writes the shell's descriptor.
#[test]
fn port_formats_schemes_and_append() {
    let d = tmp();
    std::fs::write(d.path().join("app.txt"), "old\n").unwrap();
    let out = ok(
        d.path(),
        &[
            "seq",
            "4",
            "--emit",
            "jsonl",
            "--out_J=n = 1",
            "--port",
            "J=j.jsonl",
            "--out_T=n = 2",
            "--port",
            "T=file:t.csv?format=csv",
            "--out_A=n = 3",
            "--port",
            "A=app.txt?append=true&format=text",
            "--out_N=n = 4",
            "--port",
            "N=null:",
        ],
        b"",
    );
    assert_eq!(out, "");
    assert_eq!(read(d.path(), "j.jsonl"), "{\"n\":1,\"line\":\"1\"}\n");
    assert_eq!(read(d.path(), "t.csv"), "n,line\n2,2\n");
    assert_eq!(read(d.path(), "app.txt"), "old\n3\n");
    // fd:3 through a shell redirection
    let o = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "{GVNIX} seq 3 --out_F='n = 3' --port F=fd:3 3>fd3.txt"
        ))
        .current_dir(d.path())
        .env("LC_ALL", "C.UTF-8")
        .output()
        .unwrap();
    assert_eq!(o.stdout, b"1\n2\n");
    assert_eq!(read(d.path(), "fd3.txt"), "3\n");
}

/// Route conditions run after `--sql` and see its rows; the fields they name are computed
/// even when the applet's text does not show them (`ls` without `-l` has no size).
#[test]
fn routes_follow_sql_and_push_their_fields_down() {
    let d = tmp();
    std::fs::create_dir(d.path().join("d")).unwrap();
    std::fs::write(d.path().join("d/a"), "x").unwrap();
    std::fs::write(d.path().join("d/bb"), "yy").unwrap();
    std::fs::write(d.path().join("d/ccc"), "zzz").unwrap();
    let out = ok(
        d.path(),
        &[
            "ls",
            "d",
            "--sql",
            "WHERE name <> 'a'",
            "--out_Big=size > 2",
            "--port",
            "Big=big.txt",
        ],
        b"",
    );
    assert_eq!(out, "bb\n");
    assert_eq!(read(d.path(), "big.txt"), "ccc\n");
}

/// `--err_*` rules route error records (`gvnix.err@1`): a plain rule takes them off stderr,
/// a copy rule leaves them there too; the exit status still reports the failure.
#[test]
fn error_records_route_by_errno() {
    let d = tmp();
    std::fs::create_dir(d.path().join("d")).unwrap();
    let o = gvnix(
        d.path(),
        &[
            "ls",
            "d",
            "nope",
            "--err_Missing=errno = 'ENOENT'",
            "--port",
            "Missing=miss.txt",
        ],
        b"",
    );
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(o.stderr, b"");
    assert_eq!(
        read(d.path(), "miss.txt"),
        "ls: cannot access 'nope': No such file or directory\n"
    );
    let o = gvnix(
        d.path(),
        &[
            "ls",
            "nope",
            "--err_E+=TRUE",
            "--port",
            "E=e.jsonl?format=jsonl",
        ],
        b"",
    );
    assert!(String::from_utf8_lossy(&o.stderr).contains("cannot access 'nope'"));
    assert_eq!(
        read(d.path(), "e.jsonl"),
        "{\"applet\":\"ls\",\"path\":\"nope\",\"errno\":\"ENOENT\",\"code\":2,\"message\":\"cannot access 'nope': No such file or directory\",\"lineno\":null}\n"
    );
}

/// Rows are never dropped silently, and nothing runs when the routing is wrong.
#[test]
fn routing_mistakes_are_plan_time_errors() {
    let d = tmp();
    let p = d.path();
    refused(
        p,
        &["seq", "3", "--out_X=n = 2"],
        2,
        "seq: --out_X: no --port X=URI binding",
    );
    refused(
        p,
        &["seq", "3", "--port", "Y=y.txt"],
        2,
        "seq: --port Y: no --out_Y or --err_Y rule uses it",
    );
    refused(
        p,
        &["seq", "3", "--out_X=nope = 1", "--port", "X=x"],
        1,
        "seq: --out_X='nope = 1': column 1: unknown field 'nope' (fields: n, line)",
    );
    refused(
        p,
        &["seq", "3", "--out_X=n + 1", "--port", "X=x"],
        1,
        "seq: --out_X='n + 1'",
    );
    refused(
        p,
        &[
            "seq",
            "3",
            "--out_X=n = 1",
            "--port",
            "X=x",
            "--port",
            "X=y",
        ],
        2,
        "bound twice",
    );
    refused(
        p,
        &["ls", "--out_X=TRUE", "--err_X=TRUE", "--port", "X=x"],
        2,
        "port X is used by both --out_ and --err_ rules",
    );
    refused(
        p,
        &["seq", "3", "--out_X=n = 1", "--port", "X=kafka://h/t"],
        2,
        "scheme 'kafka' is not available yet",
    );
    refused(
        p,
        &["seq", "3", "--out_X=n = 1", "--port", "X=x?format=yaml"],
        2,
        "unknown format 'yaml'",
    );
    assert!(
        !p.join("x").exists() && !p.join("y.txt").exists(),
        "no port was opened"
    );
}

/// `?on_error=` (C4.6): `fail` (default) stops the stage and names the port; `drop` discards
/// the port's rows; `port:Y` sends them to a dead-letter port of the same stage.
#[test]
fn on_error_fail_drop_and_dead_letter() {
    if !Path::new("/dev/full").exists() {
        return;
    }
    let d = tmp();
    let o = gvnix(
        d.path(),
        &["seq", "5", "--out_F=n > 2", "--port", "F=/dev/full"],
        b"",
    );
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(o.stdout, b"1\n2\n");
    assert_eq!(
        String::from_utf8_lossy(&o.stderr),
        "seq: --port F: write error: No space left on device\n"
    );
    let out = ok(
        d.path(),
        &[
            "seq",
            "5",
            "--out_F=n > 2",
            "--port",
            "F=/dev/full?on_error=drop",
        ],
        b"",
    );
    assert_eq!(out, "1\n2\n");
    let out = ok(
        d.path(),
        &[
            "seq",
            "5",
            "--out_F=n > 2",
            "--port",
            "F=/dev/full?on_error=port:Dead",
            "--port",
            "Dead=dead.txt",
        ],
        b"",
    );
    assert_eq!(out, "1\n2\n");
    assert_eq!(read(d.path(), "dead.txt"), "3\n4\n5\n");
    refused(
        d.path(),
        &[
            "seq",
            "5",
            "--out_F=n > 2",
            "--port",
            "F=x?on_error=port:Nope",
        ],
        2,
        "on_error=port:Nope names no other bound port",
    );
}

/// Port profiles (C4.9, 02 §7.1): `@file/name` from `./.gvnix/ports`, an overlay picked by
/// `--profile`, command-line parameters over both; a typo is refused before anything runs.
#[test]
fn port_profiles_resolve_like_uris() {
    let d = tmp();
    let p = d.path();
    std::fs::create_dir_all(p.join(".gvnix/ports/file")).unwrap();
    std::fs::write(
        p.join(".gvnix/ports/file/evens.yml"),
        "kind: file\nversion: 1\npath: evens.txt\n",
    )
    .unwrap();
    std::fs::write(
        p.join(".gvnix/ports/file/evens.prod.yml"),
        "path: prod.jsonl\noptions: { format: jsonl }\n",
    )
    .unwrap();
    assert_eq!(
        ok(
            p,
            &["seq", "4", "--out_E=n % 2 = 0", "--port", "E=@file/evens"],
            b""
        ),
        "1\n3\n"
    );
    assert_eq!(read(p, "evens.txt"), "2\n4\n");
    ok(
        p,
        &[
            "seq",
            "2",
            "--out_E=n = 2",
            "--port",
            "E=@file/evens",
            "--profile",
            "prod",
        ],
        b"",
    );
    assert_eq!(read(p, "prod.jsonl"), "{\"n\":2,\"line\":\"2\"}\n");
    ok(
        p,
        &[
            "seq",
            "2",
            "--out_E=n = 2",
            "--port",
            "E=@file/evens?format=csv",
            "--profile",
            "prod",
        ],
        b"",
    );
    assert_eq!(read(p, "prod.jsonl"), "n,line\n2,2\n");
    std::fs::write(
        p.join(".gvnix/ports/file/typo.yml"),
        "kind: file\nversion: 1\npathh: x\n",
    )
    .unwrap();
    refused(
        p,
        &["seq", "2", "--out_E=n = 2", "--port", "E=@file/typo"],
        2,
        "unknown key 'pathh' for a file profile",
    );
    refused(
        p,
        &["seq", "2", "--out_E=n = 2", "--port", "E=@file/none"],
        2,
        "no profile 'none.yml' in",
    );
}

/// `--routes @NAME` / `--routes FILE` (C4.2): the file's rules run first, then the command
/// line's; a command-line `--port` replaces the file's binding; errors name the file.
#[test]
fn routes_file_rules_and_ports() {
    let d = tmp();
    std::fs::create_dir_all(d.path().join(".gvnix/routes")).unwrap();
    std::fs::write(
        d.path().join(".gvnix/routes/split.yml"),
        "rules:\n  - out: Big\n    when: n > 7\n  - out: All\n    when: TRUE\n    copy: true\nports:\n  Big: big.txt\n  All: all.txt\n",
    )
    .unwrap();
    let out = ok(
        d.path(),
        &[
            "seq",
            "10",
            "--routes",
            "@split",
            "--out_Even=n % 2 = 0",
            "--port",
            "Even=even.txt",
        ],
        b"",
    );
    assert_eq!(out, "1\n3\n5\n7\n");
    assert_eq!(read(d.path(), "big.txt"), "8\n9\n10\n");
    assert_eq!(read(d.path(), "all.txt"), "1\n2\n3\n4\n5\n6\n7\n");
    assert_eq!(read(d.path(), "even.txt"), "2\n4\n6\n");
    // a path works too, and the command line rebinds a port of the file
    let out = ok(
        d.path(),
        &[
            "seq",
            "9",
            "--routes",
            ".gvnix/routes/split.yml",
            "--port",
            "All=null:",
        ],
        b"",
    );
    assert_eq!(out, "1\n2\n3\n4\n5\n6\n7\n");
    assert_eq!(read(d.path(), "big.txt"), "8\n9\n");
    // plan-time errors: nothing runs, nothing is created
    std::fs::write(
        d.path().join("bad.yml"),
        "rules:\n  - out: X\n    wen: TRUE\n",
    )
    .unwrap();
    refused(
        d.path(),
        &["seq", "3", "--routes", "bad.yml"],
        2,
        "bad.yml: rules[0]: unknown field `wen`",
    );
    refused(
        d.path(),
        &["seq", "3", "--routes", "@nope"],
        2,
        "no nope.yml in",
    );
    std::fs::write(
        d.path().join("unbound.yml"),
        "rules:\n  - out: X\n    when: TRUE\n",
    )
    .unwrap();
    refused(d.path(), &["seq", "3", "--routes", "unbound.yml"], 2, "X");
    assert!(!d.path().join("x.txt").exists());
}

/// `--port out=URI` / `--port err=URI` (C4.3): the rows no rule took, and the error records,
/// go to the port instead of stdout/stderr, with the port's format.
#[test]
fn port_out_and_err_rebind_the_defaults() {
    let d = tmp();
    let out = ok(
        d.path(),
        &[
            "seq",
            "5",
            "--out_Big=n > 3",
            "--port",
            "Big=big.txt",
            "--port",
            "out=file:rest.jsonl?format=jsonl",
        ],
        b"",
    );
    assert_eq!(out, "");
    assert_eq!(read(d.path(), "big.txt"), "4\n5\n");
    assert_eq!(
        read(d.path(), "rest.jsonl"),
        "{\"n\":1,\"line\":\"1\"}\n{\"n\":2,\"line\":\"2\"}\n{\"n\":3,\"line\":\"3\"}\n"
    );
    let o = gvnix(d.path(), &["cat", "nope", "--port", "err=e.txt"], b"");
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(o.stderr, b"");
    assert_eq!(
        read(d.path(), "e.txt"),
        "cat: nope: No such file or directory\n"
    );
    refused(
        d.path(),
        &["run", "seq 3 --port out=x | cat"],
        2,
        "only the last stage's output",
    );
    refused(
        d.path(),
        &["run", "seq 3 --port out=x > y"],
        2,
        "both rebind out",
    );
    assert!(!d.path().join("x").exists());
}

/// `--port out=FILE` alone is `> FILE`: the command's own bytes, no newline added to a last
/// line without one (a file packed by `gzip` was damaged by it until 0.1.8).
#[test]
fn port_out_alone_keeps_every_byte() {
    let d = tmp();
    let data = b"a\0b\r\n\xff\n\nno newline at the end";
    std::fs::write(d.path().join("in"), data).unwrap();
    for args in [
        &["cat", "in"][..],
        &["tail", "-c", "9", "in"],
        &["sort", "-z", "in"],
        &["gzip", "-nc", "in"],
    ] {
        let plain = gvnix(d.path(), args, b"");
        let mut with = args.to_vec();
        with.extend(["--port", "out=file:got"]);
        let o = gvnix(d.path(), &with, b"");
        assert_eq!((o.status.code(), &o.stdout[..]), (Some(0), &b""[..]));
        let got = std::fs::read(d.path().join("got")).unwrap();
        assert_eq!(got, plain.stdout, "{args:?}");
    }
    ok(d.path(), &["cat", "in", "--port", "out=file:twice"], b"");
    ok(
        d.path(),
        &["cat", "in", "--port", "out=file:twice?append=true"],
        b"",
    );
    let twice = std::fs::read(d.path().join("twice")).unwrap();
    assert_eq!(twice, [&data[..], data].concat());
}

/// Each port packs for itself; what is packed already is not packed again.
#[test]
fn ports_pack_by_name() {
    let d = tmp();
    ok(
        d.path(),
        &[
            "seq",
            "5",
            "--out_Big=n > 3",
            "--port",
            "Big=file:big.csv.zst?format=csv",
            "--port",
            "out=file:rest.gz",
        ],
        b"",
    );
    assert_eq!(
        ok(d.path(), &["zstdcat", "big.csv.zst"], b""),
        "n,line\n4,4\n5,5\n"
    );
    assert_eq!(ok(d.path(), &["zcat", "rest.gz"], b""), "1\n2\n3\n");
    // more at the end, as another part
    ok(
        d.path(),
        &["seq", "2", "--port", "out=file:rest.gz?append=true"],
        b"",
    );
    assert_eq!(ok(d.path(), &["zcat", "rest.gz"], b""), "1\n2\n3\n1\n2\n");
    ok(
        d.path(),
        &["gzip", "-c", "--port", "out=file:once.gz"],
        b"hello\n",
    );
    assert_eq!(ok(d.path(), &["zcat", "once.gz"], b""), "hello\n");
    ok(
        d.path(),
        &["seq", "2", "--port", "out=file:no.gz?compress=none"],
        b"",
    );
    assert_eq!(read(d.path(), "no.gz"), "1\n2\n");
    refused(
        d.path(),
        &["seq", "2", "--port", "out=file:x?compress=lz4"],
        2,
        "compress=auto|none|gzip|bzip2|xz|zstd",
    );
    refused(
        d.path(),
        &["cat", "nope", "--err_E=TRUE", "--port", "E=file:e.gz"],
        2,
        "error records are not packed",
    );
}

fn told(d: &Path, args: &[&str], stdin: &[u8]) -> (String, String, i32) {
    let o = gvnix(d, args, stdin);
    let t = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (t(&o.stdout), t(&o.stderr), o.status.code().unwrap())
}

/// Two versions of a log: a field more, another order, another type, packed or not.
fn two_logs(d: &Path) -> Vec<&'static str> {
    std::fs::write(
        d.join("v1.jsonl"),
        "{\"time\":1,\"status\":200,\"id\":7}\n{\"time\":2,\"status\":500,\"id\":8}",
    )
    .unwrap();
    let v2 = b"{\"status\":503,\"level\":\"ERROR\",\"time\":3,\"id\":[1]}\n";
    ok(d, &["gzip", "-c", "--port", "out=file:v2.gz"], v2);
    vec!["--port", "in=file:v1.jsonl", "--port", "in=file:v2.gz"]
}

#[test]
fn several_inputs_with_different_fields() {
    let d = tmp();
    let i = two_logs(d.path());
    let with = |a: &[&'static str], b: &[&'static str]| [a, &i, b].concat();
    let (out, err, code) = told(
        d.path(),
        &with(
            &["from", "jsonl"],
            &[
                "--sql",
                "SELECT source, time, level WHERE status >= 500",
                "--emit",
                "csv",
            ],
        ),
        b"",
    );
    assert_eq!(out, "source,time,level\nv1.jsonl,2,\nv2.gz,3,ERROR\n");
    assert_eq!(
        err,
        "from: note: jsonl: field ‘level’ is not in the first records of v1.jsonl: NULL there\n"
    );
    assert_eq!(code, 0);
    // `id` has two types: only a query that reads it minds
    refused(
        d.path(),
        &with(&["from", "jsonl"], &[]),
        1,
        "field ‘id’ is a whole number in v1.jsonl",
    );
    // as text: the line without an end is not joined to the next
    assert_eq!(ok(d.path(), &with(&["wc", "-l"], &[]), b""), "3\n");
    assert!(ok(d.path(), &with(&["cat"], &[]), b"").contains("\"id\":8}\n{\"status\":503"));
    // the bytes of one input
    refused(d.path(), &with(&["md5sum"], &[]), 2, "bytes of one input");
    refused(
        d.path(),
        &with(&["from", "jsonl", "v1.jsonl"], &[]),
        2,
        "both give the input",
    );
    let plan = ok(d.path(), &with(&["from", "jsonl"], &["--explain"]), b"");
    assert!(
        plan.contains("input: v1.jsonl") && plan.contains("input: v2.gz"),
        "{plan}"
    );
}

#[test]
fn csv_inputs_have_a_header_each() {
    let d = tmp();
    std::fs::write(d.path().join("1.csv"), "a,b\n1,x\n").unwrap();
    std::fs::write(d.path().join("2.csv"), "b,c,a\ny,9,2\n").unwrap();
    let i = [
        "from",
        "csv",
        "--port",
        "in=file:1.csv",
        "--port",
        "in=file:2.csv",
    ];
    assert_eq!(ok(d.path(), &i, b""), "a,b,c\n1,x,\n2,y,9\n");
    // the values of a CSV file are text
    let rows = [&i[..], &["--sql", "SELECT source, a WHERE a = '2'"]].concat();
    assert_eq!(ok(d.path(), &rows, b""), "source,a\n2.csv,2\n");
}

#[test]
fn a_failed_input_stops_or_is_skipped() {
    let d = tmp();
    let i = two_logs(d.path());
    let all = std::fs::read(d.path().join("v2.gz")).unwrap();
    std::fs::write(d.path().join("cut.gz"), &all[..all.len() - 9]).unwrap();
    for (bad, says) in [
        ("in=file:nope", "nope: No such file or directory"),
        ("in=file:cut.gz", "cut.gz: unpacking gzip"),
    ] {
        let q = ["--sql", "SELECT status", "--port", "out=file:out.txt"];
        let _ = std::fs::remove_file(d.path().join("out.txt"));
        let stop = [&["from", "jsonl", "--port", bad], &i[..], &q].concat();
        refused(d.path(), &stop, 1, says);
        let skip = format!("{bad}?on_error=skip");
        let go = [&["from", "jsonl", "--port", &skip], &i[..], &q].concat();
        let (_, err, code) = told(d.path(), &go, b"");
        assert!(
            code == 1 && err.contains(says) && err.contains("skipped"),
            "{err}"
        );
        let out = read(d.path(), "out.txt");
        assert!(
            out.ends_with("{\"status\":200}\n{\"status\":500}\n{\"status\":503}\n"),
            "{out}"
        );
    }
    refused(
        d.path(),
        &["seq", "2", "--port", "out=file:x?on_error=skip"],
        2,
        "is for --port in=",
    );
}

/// A field that is not read stops nothing, also when it comes late.
#[test]
fn a_late_field_matters_only_to_a_query_that_reads_it() {
    let d = tmp();
    let mut s = "{\"a\":1}\n".repeat(150);
    s.push_str("{\"a\":2,\"late\":true}\n");
    let q = ["from", "jsonl", "--sql", "SELECT sum(a) AS s"];
    assert_eq!(ok(d.path(), &q, s.as_bytes()), "{\"s\":152}\n");
    let (_, err, code) = told(d.path(), &["from", "jsonl"], s.as_bytes());
    assert!(
        code == 1 && err.contains("record 151: field ‘late’ first appears here"),
        "{err}"
    );
}

/// A log is one stream; an archive has names and folders. One archive goes as it is to a
/// command that can take it.
#[test]
fn an_archive_is_not_one_of_several_inputs() {
    let d = tmp();
    let i = two_logs(d.path());
    let mut tar = vec![0u8; 1024];
    tar[..2].copy_from_slice(b"f1");
    tar[257..262].copy_from_slice(b"ustar");
    ok(
        d.path(),
        &["gzip", "-c", "--port", "out=file:x.tar.gz"],
        &tar,
    );
    std::fs::write(d.path().join("x.zip"), b"PK\x03\x04rest").unwrap();
    for (f, says) in [
        ("in=file:x.tar.gz", "a tar archive"),
        ("in=file:x.zip", "a zip archive"),
    ] {
        for cmd in [&["from", "jsonl"][..], &["wc", "-l"], &["cat"]] {
            let all = [cmd, &["--port", f], &i[..]].concat();
            let o = gvnix(d.path(), &all, b"");
            let err = String::from_utf8_lossy(&o.stderr);
            assert!(
                o.status.code() == Some(1) && err.contains(says),
                "{all:?}: {err}"
            );
        }
        refused(d.path(), &["from", "jsonl", "--port", f], 1, says);
        let one = gvnix(d.path(), &["cat", "--port", f], b"");
        assert!(one.status.success() && !one.stdout.is_empty());
    }
    // as the only input it goes to the command that reads it, which stores it first
    std::fs::write(d.path().join("f"), "one\n").unwrap();
    let zip = ["zip", "-q", "--store", "-", "f", "--port", "out=file:y.zip"];
    ok(d.path(), &zip, b"");
    let o = gvnix(
        d.path(),
        &["unzip", "-p", "-", "f", "--port", "in=file:y.zip"],
        b"",
    );
    assert!(o.status.success() && o.stdout == b"one\n");
}

/// Inputs are read at the same time. The rows keep the order of the inputs, unless
/// `order=any` says that it does not matter.
#[test]
fn inputs_are_read_at_the_same_time() {
    let d = tmp();
    let mut args = vec!["from".to_string(), "jsonl".into()];
    let mut want = String::new();
    for i in 0..7 {
        let text: String = (0..3000)
            .map(|n| format!("{{\"i\":{i},\"n\":{n}}}\n"))
            .collect();
        want.push_str(&text);
        std::fs::write(d.path().join(format!("{i}")), text).unwrap();
        args.extend(["--port".into(), format!("in=file:{i}?parallel=3")]);
    }
    let all: Vec<&str> = args.iter().map(String::as_str).collect();
    assert!(ok(d.path(), &all, b"") == want);
    let any: Vec<String> = args
        .iter()
        .map(|a| a.replace("parallel=3", "order=any"))
        .collect();
    let any: Vec<&str> = any.iter().map(String::as_str).collect();
    let out = ok(d.path(), &any, b"");
    let sorted = |s: &str| {
        let mut v: Vec<String> = s.lines().map(str::to_string).collect();
        v.sort();
        v
    };
    assert!(sorted(&out) == sorted(&want));
    // the rows of one input stay in order
    let one: Vec<&str> = out.lines().filter(|l| l.starts_with("{\"i\":5,")).collect();
    assert_eq!(one.join("\n") + "\n", read(d.path(), "5"));
    // enough is enough
    let first = [&all[..], &["--sql", "LIMIT 2"]].concat();
    assert_eq!(
        ok(d.path(), &first, b""),
        "{\"i\":0,\"n\":0}\n{\"i\":0,\"n\":1}\n"
    );
    refused(
        d.path(),
        &[
            "cat",
            "--port",
            "in=file:1?order=any",
            "--port",
            "in=file:2",
        ],
        2,
        "order=any is for records",
    );
    refused(
        d.path(),
        &["seq", "2", "--port", "out=file:x?parallel=2"],
        2,
        "are for --port in=",
    );
    refused(
        d.path(),
        &["cat", "--port", "in=file:1?parallel=0"],
        2,
        "parallel=1..64",
    );
}

/// `*` in the name of a file, as a shell reads it; also for more files than are looked at for
/// their fields.
#[test]
fn a_star_stands_for_files() {
    let d = tmp();
    for m in ["01", "02"] {
        std::fs::create_dir_all(d.path().join(m)).unwrap();
        for i in 0..110 {
            let p = d.path().join(format!("{m}/{i:03}.jsonl"));
            let late = if m == "02" && i == 109 {
                ",\"late\":1"
            } else {
                ""
            };
            std::fs::write(p, format!("{{\"m\":\"{m}\",\"i\":{i}{late}}}\n")).unwrap();
        }
    }
    std::fs::write(
        d.path().join("01/.hidden.jsonl"),
        "{\"m\":\"no\",\"i\":0}\n",
    )
    .unwrap();
    std::fs::create_dir(d.path().join("01/dir.jsonl")).unwrap();
    let q = [
        "--sql",
        "SELECT m, count(*) AS n, sum(i) AS s GROUP BY m ORDER BY m",
    ];
    let all = [&["from", "jsonl", "--port", "in=file:*/*.jsonl"], &q[..]].concat();
    let want = "{\"m\":\"01\",\"n\":110,\"s\":5995}\n{\"m\":\"02\",\"n\":110,\"s\":5995}\n";
    assert_eq!(ok(d.path(), &all, b""), want);
    // a field of the 220th file that nobody looked at: an error only when it is read
    let (_, err, code) = told(
        d.path(),
        &["from", "jsonl", "--port", "in=file:*/*.jsonl"],
        b"",
    );
    assert!(
        code == 1 && err.contains("02/109.jsonl: record 1: field ‘late’"),
        "{err}"
    );
    // in the order of the names
    let out = ok(
        d.path(),
        &["head", "-n", "2", "--port", "in=file:02/*.jsonl"],
        b"",
    );
    assert!(out.starts_with("{\"m\":\"02\",\"i\":0}"), "{out}");
    refused(
        d.path(),
        &["cat", "--port", "in=file:03/*"],
        1,
        "'03/*': nothing fits",
    );
    refused(
        d.path(),
        &["cat", "--port", "in=file:**/x"],
        1,
        "for keys in S3 only",
    );
}
