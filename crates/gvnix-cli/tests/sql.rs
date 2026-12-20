//! `--sql` and `--select` through the real binary (C3.4, C3.9, C3.11): the query stage,
//! pushdown, `@file`/`@name`, exit statuses, and the error messages (snapshot-tested:
//! exact text, field and position).

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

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

fn text(o: &Output) -> (String, String, i32) {
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
        o.status.code().unwrap_or(-1),
    )
}

#[test]
fn text_applets_filter_their_lines() {
    let d = tmp();
    std::fs::write(d.path().join("a"), "one\ntwo\nthree\nfour\n").unwrap();
    let o = gvnix(
        d.path(),
        &["cat", "a", "--sql", "WHERE line LIKE 't%'"],
        b"",
    );
    assert_eq!(text(&o), ("two\nthree\n".into(), String::new(), 0));
    let o = gvnix(
        d.path(),
        &["head", "-n", "3", "a", "--sql", "lineno >= 2"],
        b"",
    );
    assert_eq!(text(&o).0, "two\nthree\n");
    let o = gvnix(
        d.path(),
        &["cat", "--sql", "ORDER BY line DESC", "--sql", "LIMIT 2"],
        b"b\nc\na\n",
    );
    assert_eq!(text(&o).0, "c\nb\n");
    let o = gvnix(
        d.path(),
        &[
            "cat",
            "a",
            "--sql",
            "SELECT lineno, upper(line) AS l WHERE length(line) = 4",
        ],
        b"",
    );
    assert_eq!(text(&o).0, "4\tFOUR\n");
}

#[test]
fn aggregates_and_select() {
    let d = tmp();
    let lines: String = (1..=100).map(|i| format!("l{i}\n")).collect();
    let o = gvnix(
        d.path(),
        &[
            "cat",
            "--sql",
            "SELECT count(*), min(lineno), max(lineno), sum(lineno)",
        ],
        lines.as_bytes(),
    );
    assert_eq!(text(&o), ("100\t1\t100\t5050\n".into(), String::new(), 0));
    let o = gvnix(
        d.path(),
        &[
            "cat",
            "--sql",
            "SELECT lineno % 3 AS r, count(*) AS c GROUP BY lineno % 3 ORDER BY r",
        ],
        b"a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n",
    );
    assert_eq!(text(&o).0, "0\t3\n1\t4\n2\t3\n");
    let o = gvnix(d.path(), &["seq", "3", "--select", "line"], b"");
    assert_eq!(text(&o).0, "1\n2\n3\n");
    let o = gvnix(
        d.path(),
        &["cat", "--select", "lineno AS n, line"],
        b"x\ny\n",
    );
    assert_eq!(text(&o).0, "1\tx\n2\ty\n");
    // a real renders as its shortest exact form, with .0 when integral
    let o = gvnix(
        d.path(),
        &["cat", "--sql", "SELECT lineno / 2.0, lineno * 1.0"],
        b"a\nb\n",
    );
    assert_eq!(text(&o).0, "0.5\t1.0\n1.0\t2.0\n");
}

#[test]
fn a_limit_stops_the_producer() {
    let d = tmp();
    let t = Instant::now();
    let o = gvnix(d.path(), &["seq", "1000000000", "--sql", "LIMIT 3"], b"");
    assert_eq!(text(&o), ("1\n2\n3\n".into(), String::new(), 0));
    assert!(
        t.elapsed() < Duration::from_secs(10),
        "seq ran to the end: {:?}",
        t.elapsed()
    );
}

#[test]
fn the_applets_status_and_messages_win() {
    let d = tmp();
    std::fs::write(d.path().join("a"), "x\n").unwrap();
    let o = gvnix(
        d.path(),
        &["head", "nope", "a", "--sql", "WHERE line = 'x'"],
        b"",
    );
    let (out, err, code) = text(&o);
    // head's `==> a <==` header is a line of its output like any other: not 'x'
    assert_eq!(out, "x\n");
    assert_eq!(
        err,
        "head: cannot open 'nope' for reading: No such file or directory\n"
    );
    assert_eq!(code, 1);
}

#[test]
fn files_and_named_filters() {
    let d = tmp();
    std::fs::write(d.path().join("q.sql"), "WHERE line > 'b'\n").unwrap();
    std::fs::create_dir_all(d.path().join(".gvnix-home/filters")).unwrap();
    std::fs::write(d.path().join(".gvnix-home/filters/first.sql"), "LIMIT 1").unwrap();
    let o = gvnix(d.path(), &["cat", "--sql", "@q.sql"], b"a\nb\nc\nd\n");
    assert_eq!(text(&o).0, "c\nd\n");
    let o = gvnix(
        d.path(),
        &["cat", "--sql", "@q.sql", "--sql", "@first"],
        b"a\nb\nc\nd\n",
    );
    assert_eq!(text(&o).0, "c\n");
    let o = gvnix(d.path(), &["cat", "--sql", "@nope"], b"");
    let (_, err, code) = text(&o);
    assert_eq!(code, 1);
    assert!(
        err.starts_with("cat: --sql '@nope': no filter 'nope.sql' in "),
        "{err}"
    );
}

#[test]
fn pipelines_and_redirections() {
    let d = tmp();
    let o = gvnix(
        d.path(),
        &["run", "seq 20 --sql \"WHERE n > 17\" | cat -n"],
        b"",
    );
    assert_eq!(text(&o).0, "     1\t18\n     2\t19\n     3\t20\n");
    let o = gvnix(d.path(), &["run", "seq 5 --sql 'WHERE n > 3' > out"], b"");
    assert_eq!(text(&o), (String::new(), String::new(), 0));
    assert_eq!(
        std::fs::read_to_string(d.path().join("out")).unwrap(),
        "4\n5\n"
    );
    let o = gvnix(d.path(), &["run", "cat --sql 'LIMIT 1' | wc -l"], b"a\nb\n");
    assert_eq!(text(&o).0, "1\n");
}

/// Error messages: exact text, with the field and the position (C3.4).
#[test]
fn error_message_snapshots() {
    let d = tmp();
    for (args, want) in [
        (
            &["cat", "--sql", "WHERE nope = 1"][..],
            "cat: --sql 'WHERE nope = 1': column 7: unknown field 'nope' (fields: line, lineno)\n",
        ),
        (
            &["cat", "--sql", "WHERE line > 5"],
            "cat: --sql 'WHERE line > 5': column 7: cannot compare line (text) with 5 (integer) (use CAST(line AS INTEGER))\n",
        ),
        (
            &["seq", "3", "--sql", "WHERE n >"],
            "seq: --sql 'WHERE n >': Expected: an expression, found the end of the fragment\n",
        ),
        (
            &["seq", "3", "--sql", "SELECT * FROM x"],
            "seq: --sql 'SELECT * FROM x': column 10: FROM is implicit: a fragment always reads the applet's output\n",
        ),
        (
            &["seq", "3", "--sql", "WHERE n > 1X"],
            "seq: --sql 'WHERE n > 1X': column 12: unexpected 'X'\n",
        ),
        (
            &["seq", "3", "--sql", "SELECT line, count(*)"],
            "seq: --sql 'SELECT line, count(*)': column 8: field 'line' must be in GROUP BY or inside an aggregate\n",
        ),
        (
            &["seq", "3", "--select", "n + 1"],
            "seq: --select 'n + 1': --select takes field names, each optionally 'AS name' (use --sql for expressions)\n",
        ),
        (
            &["seq", "3", "--sql", "WHERE n > 1\n  AND nope"],
            "seq: --sql 'WHERE n > 1\n  AND nope': line 2, column 7: unknown field 'nope' (fields: n, line)\n",
        ),
        (
            &["seq", "3", "--sql", "WHERE n REGEXP '('"],
            "seq: --sql \"WHERE n REGEXP '('\": column 7: REGEXP needs text, but n is integer\n",
        ),
        (
            &["seq", "3", "--sql", "WHERE line REGEXP '('"],
            "seq: --sql \"WHERE line REGEXP '('\": column 19: invalid regular expression '(': unclosed group\n",
        ),
        (
            &["sleep", "0", "--sql", "WHERE x"],
            "sleep: --sql 'WHERE x': column 7: unknown field 'x' (fields: line, lineno)\n",
        ),
    ] {
        let o = gvnix(d.path(), args, b"");
        let (out, err, code) = text(&o);
        assert_eq!(
            (out.as_str(), err.as_str(), code),
            ("", want, 1),
            "{args:?}"
        );
    }
}

#[test]
fn help_lists_the_functions() {
    let d = tmp();
    let (out, _, code) = text(&gvnix(d.path(), &["help", "--functions"], b""));
    assert_eq!(code, 0);
    assert!(out.starts_with("scalar functions:\n"), "{out}");
    for f in [
        "within_last(t time, d duration) -> boolean",
        "json_get(",
        "count(*) | count(x)",
    ] {
        assert!(out.contains(f), "{f} missing from:\n{out}");
    }
    assert!(out.contains("aggregate functions:\n"));
}

/// C3.5: `cat f --sql "WHERE line REGEXP 'x'"` ≡ `grep -E x f`, for patterns that mean the
/// same in POSIX ERE and the `regex` crate (no back-references, no classes that differ).
#[test]
fn regexp_on_text_rows_is_grep() {
    let Ok(st) = Command::new("grep").arg("--version").output() else {
        return; // no grep on this machine
    };
    if !st.status.success() {
        return;
    }
    let d = tmp();
    let body = "alpha\nbeta 42\n\ngamma-ray\nDELTA\nepsilon.txt\nzeta zeta\n12 34\nnaïve café\n";
    std::fs::write(d.path().join("f"), body).unwrap();
    for pat in [
        "a",
        "^b",
        "a$",
        "[0-9]+",
        "^$",
        "zeta zeta",
        "e.s",
        "\\.txt$",
        "(al|ga)",
        "[A-Z]{3}",
        "^[^a]",
        "a|z",
        "é",
        "x*",
        "ta ",
        "[[:digit:]]",
    ] {
        let grep = Command::new("grep")
            .args(["-E", "--", pat, "f"])
            .current_dir(d.path())
            .env("LC_ALL", "C.UTF-8")
            .output()
            .unwrap();
        let ours = gvnix(
            d.path(),
            &["cat", "f", "--sql", &format!("WHERE line REGEXP '{pat}'")],
            b"",
        );
        assert_eq!(
            String::from_utf8_lossy(&ours.stdout),
            String::from_utf8_lossy(&grep.stdout),
            "pattern {pat:?}: {}",
            String::from_utf8_lossy(&ours.stderr)
        );
    }
}

/// `gvnix help <applet> --schema [ARGS…]`: every applet answers with no arguments (an applet
/// that needs operands is described with the first probe it accepts, and says so), and the
/// fields the given arguments leave out are marked (owner's report 2026-11-14: seq, cut, tr,
/// basename, dirname, printf and sleep printed their usage error).
#[test]
fn help_schema_answers_for_every_applet_and_takes_arguments() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "base64", "basename", "cat", "cut", "dirname", "echo", "fold", "head", "ls", "nl",
        "printf", "rev", "seq", "sleep", "tail", "tee", "tr", "uname", "wc",
    ] {
        let o = gvnix(dir.path(), &["help", name, "--schema"], b"");
        assert!(
            o.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
    let seq = gvnix(dir.path(), &["help", "seq", "--schema"], b"");
    let text = String::from_utf8_lossy(&seq.stdout);
    assert!(
        text.starts_with("# `seq` needs arguments; described as `seq 1`."),
        "{text}"
    );
    assert!(text.contains("coreutils.seq@1"), "{text}");

    let wc = gvnix(dir.path(), &["help", "wc", "--schema", "-l"], b"");
    let text = String::from_utf8_lossy(&wc.stdout);
    let line = |f: &str| {
        text.lines()
            .find(|l| l.trim_start().starts_with(f))
            .unwrap_or("")
            .to_string()
    };
    assert!(!line("lines ").contains("absent"), "{text}");
    assert!(
        line("words ").ends_with("(absent with these arguments)"),
        "{text}"
    );

    // Arguments the applet rejects are its own error, not a probe.
    let bad = gvnix(dir.path(), &["help", "seq", "--schema", "x"], b"");
    assert_eq!(bad.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("invalid floating point argument"));
}

/// `--in FMT[,at=input|output]` (C4.4, owner's decisions 2026-11-14): records decoded after a
/// line-selecting applet (its `--sql` on the decoded fields, output in the input's format by
/// default) or before any other; a bad record stops the stage (exit 1) and nothing in the data
/// is ever echoed raw.
#[test]
fn in_decodes_records_and_bails_out_on_bad_input() {
    let d = tmp();
    let log = b"{\"ts\":1,\"level\":\"INFO\",\"msg\":\"start\"}\n\
{\"ts\":2,\"level\":\"ERROR\",\"msg\":\"db timeout\"}\n\
{\"ts\":3,\"level\":\"WARN\",\"msg\":\"slow\",\"ms\":1500}\n\
{\"ts\":4,\"level\":\"ERROR\",\"msg\":\"disk full\"}\n";
    std::fs::write(d.path().join("app.jsonl"), log).unwrap();
    let ok = |args: &[&str], stdin: &[u8]| {
        let o = gvnix(d.path(), args, stdin);
        assert_eq!(
            o.status.code(),
            Some(0),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap()
    };
    // after the applet: the records it selected, filtered, JSONL out (a missing key is null)
    assert_eq!(
        ok(
            &[
                "tail",
                "-n",
                "3",
                "app.jsonl",
                "--in",
                "jsonl,at=output",
                "--sql",
                "WHERE level = 'ERROR'"
            ],
            b""
        ),
        "{\"ts\":2,\"level\":\"ERROR\",\"msg\":\"db timeout\",\"ms\":null}\n{\"ts\":4,\"level\":\"ERROR\",\"msg\":\"disk full\",\"ms\":null}\n"
    );
    assert_eq!(
        ok(
            &[
                "cat",
                "app.jsonl",
                "--in",
                "jsonl,at=output",
                "--sql",
                "SELECT ts, msg WHERE ts > 2",
                "--emit",
                "csv"
            ],
            b""
        ),
        "ts,msg\n3,slow\n4,disk full\n"
    );
    // before the applet: a text reader gets each record's text
    assert_eq!(ok(&["wc", "-l", "--in", "jsonl,at=input"], log), "4\n");
    assert_eq!(
        ok(
            &["cat", "--in", "jsonl,at=input"],
            b"{\"line\":\"a\",\"lineno\":1}\n"
        ),
        "a\n"
    );
    // errors: exit 1, the parser's message, the record's line; options and formats exit 2
    let bad = |args: &[&str], stdin: &[u8], code: i32, msg: &str| {
        let o = gvnix(d.path(), args, stdin);
        assert_eq!(o.status.code(), Some(code), "{args:?}");
        let e = String::from_utf8_lossy(&o.stderr);
        assert!(e.contains(msg), "{args:?}: {e}");
        assert!(!e.contains('\u{1b}'), "raw escape echoed: {e:?}");
    };
    bad(
        &["cat", "--in", "jsonl,at=output"],
        b"{\"a\":1}\n{oops\n",
        1,
        "cat: --in jsonl: line 2: key must be a string at column 2",
    );
    // input side too: the decode stage's failure is the stage's (it was exit 0 before)
    bad(
        &["cat", "--in", "jsonl"],
        b"{\"line\":\"a\"}\n{oops\n",
        1,
        "cat: --in jsonl: line 2: key must be a string at column 2",
    );
    bad(
        &["wc", "-l", "--in", "bson"],
        b"\x10\x00\x00",
        1,
        "bson: truncated record",
    );
    bad(
        &["cat", "--in", "jsonl,at=output"],
        b"{\"a\\u001b[31m\":1}\n",
        1,
        "holds a control character",
    );
    bad(
        &["cat", "--in", "jsonl,at=output"],
        b"{\"a\":1}\n{\"a\":\"x\"}\n",
        1,
        "record 2: field 'a': a string does not fit I64",
    );
    bad(
        &[
            "cat",
            "app.jsonl",
            "--in",
            "jsonl,at=output",
            "--sql",
            "WHERE nope = 1",
        ],
        b"",
        1,
        "unknown field 'nope' (fields: ts, level, msg, ms)",
    );
    bad(
        &["cat", "--in", "yaml"],
        b"",
        2,
        "cat: --in: unknown input format 'yaml'",
    );
    bad(
        &["cat", "--in", "jsonl,at=up"],
        b"",
        2,
        "cat: --in: at=up: use at=input or at=output",
    );
    let mut late = b"{\"a\":1}\n".repeat(100);
    late.extend_from_slice(b"{\"b\":2}\n");
    bad(
        &["cat", "--in", "jsonl,at=output"],
        &late,
        1,
        "record 101: field ‘b’ first appears here (the fields are taken from the first 100 records)",
    );
}

/// Pattern expressions (02 §5.1): `regexp_expr` in `--sql` and in a route condition; a bad
/// expression is refused before anything runs, with its column.
#[test]
fn pattern_expressions() {
    let d = tmp();
    for f in [
        "a.log",
        "tmp2026.txt",
        "TMP-2026.dat",
        "x2026.txt",
        "notes.txt",
    ] {
        std::fs::write(d.path().join(f), "").unwrap();
    }
    let o = gvnix(
        d.path(),
        &[
            "ls",
            "--sql",
            r"WHERE regexp_expr(name, '/\.log$/ or (not /^tmp/i and /2026/)')",
        ],
        b"",
    );
    assert_eq!(text(&o), ("a.log\nx2026.txt\n".into(), String::new(), 0));
    let o = gvnix(
        d.path(),
        &[
            "cat",
            "--out_Bad=regexp_expr(line, '/ 5\\d\\d$/ or / 404$/')",
            "--port",
            "Bad=bad.txt",
        ],
        b"GET /a 200\nPOST /b 500\nGET /c 404\n",
    );
    assert_eq!(text(&o).0, "GET /a 200\n");
    assert_eq!(
        std::fs::read_to_string(d.path().join("bad.txt")).unwrap(),
        "POST /b 500\nGET /c 404\n"
    );
    let o = gvnix(
        d.path(),
        &["ls", "--sql", "WHERE regexp_expr(name, '(/a/')"],
        b"",
    );
    let (out, err, code) = text(&o);
    assert_eq!((out.as_str(), code), ("", 1));
    assert!(
        err.contains("regexp_expr(): pattern column 1: unbalanced '('"),
        "{err}"
    );
}

/// `gvnix sql` over table functions, random values and seeds (02 §5.2, C4.13).
#[test]
fn gvnix_sql_range_random_and_seed() {
    let d = tmp();
    let o = gvnix(
        d.path(),
        &[
            "sql",
            "SELECT value, value * value AS sq FROM range(0, 20) WHERE value % 7 = 0",
        ],
        b"",
    );
    assert_eq!(
        text(&o),
        ("0\t0\n7\t49\n14\t196\n".into(), String::new(), 0)
    );
    let o = gvnix(
        d.path(),
        &[
            "sql",
            "SELECT * FROM generate_series(3, 1, -1)",
            "--emit",
            "jsonl",
        ],
        b"",
    );
    assert_eq!(text(&o).0, "{\"value\":3}\n{\"value\":2}\n{\"value\":1}\n");
    // seeded: the same values every run, from --seed or GVNIX_SEED
    let q = "SELECT random_int(1, 16000) AS r FROM range(0, 50)";
    let a = text(&gvnix(d.path(), &["sql", q, "--seed", "42"], b"")).0;
    let b = text(&gvnix(d.path(), &["sql", q, "--seed", "42"], b"")).0;
    let c = text(&gvnix(d.path(), &["sql", q, "--seed", "43"], b"")).0;
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(a.lines().count(), 50);
    assert!(
        a.lines()
            .all(|l| (1..=16000).contains(&l.parse::<i64>().unwrap()))
    );
    let mut c2 = Command::new(GVNIX);
    c2.args(["sql", q])
        .env_clear()
        .env("GVNIX_SEED", "42")
        .current_dir(d.path());
    assert_eq!(String::from_utf8(c2.output().unwrap().stdout).unwrap(), a);
    // two calls in one row are two values (never shared or folded)
    let o = gvnix(
        d.path(),
        &[
            "sql",
            "SELECT count(*) AS n FROM range(0, 100) WHERE random() <> random()",
            "--seed",
            "1",
        ],
        b"",
    );
    assert_eq!(text(&o).0, "100\n");
    // streams: LIMIT stops a huge range at once
    let t = std::time::Instant::now();
    let o = gvnix(
        d.path(),
        &["sql", "SELECT value FROM range(0, 1e12) LIMIT 3"],
        b"",
    );
    assert_eq!(text(&o).0, "0\n1\n2\n");
    assert!(t.elapsed() < std::time::Duration::from_secs(5));
    // pipes on, and routes like any stage
    let o = gvnix(
        d.path(),
        &[
            "run",
            "sql 'SELECT value FROM range(0, 5) ORDER BY value DESC' | head -n 2",
        ],
        b"",
    );
    assert_eq!(text(&o).0, "4\n3\n");
    let o = gvnix(
        d.path(),
        &[
            "sql",
            "SELECT value FROM range(0, 6)",
            "--out_Odd=value % 2 = 1",
            "--port",
            "Odd=odd.txt",
        ],
        b"",
    );
    assert_eq!(text(&o).0, "0\n2\n4\n");
    assert_eq!(
        std::fs::read_to_string(d.path().join("odd.txt")).unwrap(),
        "1\n3\n5\n"
    );
    // refused before anything runs: exit 1 for query errors, 2 for a bad seed
    for (args, code, msg) in [
        (
            &["sql", "SELECT * FROM range(0, 1, 0)"][..],
            1,
            "sql: range(): step must not be 0",
        ),
        (
            &["sql", "SELECT * FROM files"][..],
            1,
            "needs the full sql applet (M6)",
        ),
        (
            &["sql", "SELECT * FROM range(0, 3) JOIN range(0, 2)"][..],
            1,
            "JOIN needs the full sql applet (M6)",
        ),
        (&["sql", "SELECT 1"][..], 1, "needs FROM <table function>"),
        (
            &["sql", "SELECT nope FROM range(0, 3)"][..],
            1,
            "sql: 'SELECT nope FROM range(0, 3)': column 8: unknown field 'nope'",
        ),
        (
            &["sql", "SELECT * FROM range(0, 3)", "--seed", "x"][..],
            2,
            "sql: --seed 'x': not a number",
        ),
    ] {
        let (out, err, c) = text(&gvnix(d.path(), args, b""));
        assert_eq!((out.as_str(), c), ("", code), "{args:?}: {err}");
        assert!(err.contains(msg), "{args:?}: {err}");
    }
}

/// Structured logs (02 §13.2, C4.14): CBOR and BSON, `--schema` files, `fmt:` templates.
#[test]
fn cbor_bson_schema_files_and_templates() {
    let d = tmp();
    let run = |args: &[&str], stdin: &[u8]| gvnix(d.path(), args, stdin);
    // round trips through the binary formats
    for fmt in ["cbor", "bson", "msgpack"] {
        let enc = run(&["seq", "3", "--emit", fmt], b"");
        assert_eq!(enc.status.code(), Some(0), "{fmt}");
        let o = run(&["wc", "-l", "--in", fmt], &enc.stdout);
        assert_eq!(text(&o), ("3\n".into(), String::new(), 0), "{fmt}");
    }
    // a schema file types the records before anything runs
    std::fs::create_dir_all(d.path().join(".gvnix/schemas")).unwrap();
    std::fs::write(
        d.path().join(".gvnix/schemas/app-log.yml"),
        "fields:\n  - {name: ts, type: time, unit: s}\n  - {name: level, type: str}\n  - {name: service, type: str}\n  - {name: msg, type: str}\n",
    )
    .unwrap();
    std::fs::write(
        d.path().join("app.jsonl"),
        "{\"ts\":1767225600,\"level\":\"ERROR\",\"service\":\"db\",\"msg\":\"timeout after 3s\"}\n\
         {\"ts\":1767225601,\"level\":\"WARN\",\"service\":\"db\",\"msg\":\"db retry\"}\n\
         {\"ts\":1767225602,\"level\":\"INFO\",\"service\":\"web\",\"msg\":\"ok\"}\n",
    )
    .unwrap();
    let o = run(
        &[
            "from",
            "jsonl",
            "app.jsonl",
            "--schema",
            "@app-log",
            "--sql",
            "WHERE level IN ('ERROR','WARN') AND regexp_expr(msg, '/timeout/i or (/db/ and not /retry/)')",
            "--emit",
            "fmt:{ts|iso} {level:5} {service}: {msg}",
        ],
        b"",
    );
    assert_eq!(
        text(&o),
        (
            "2026-01-01T00:00:00Z ERROR db: timeout after 3s\n".into(),
            String::new(),
            0
        )
    );
    // text compares with a time field; a template pads and filters
    let o = run(
        &[
            "from",
            "jsonl",
            "app.jsonl",
            "--schema",
            "@app-log",
            "--sql",
            "WHERE ts >= '2026-01-01T00:00:01Z'",
            "--emit",
            "fmt:[{level:^7}] {service|upper:<4}|",
        ],
        b"",
    );
    assert_eq!(text(&o).0, "[ WARN  ] DB  |\n[ INFO  ] WEB |\n");
    // plan-time errors: nothing runs
    for (args, code, msg) in [
        (
            &[
                "from",
                "jsonl",
                "app.jsonl",
                "--schema",
                "@app-log",
                "--sql",
                "WHERE nope = 1",
            ][..],
            1,
            "unknown field 'nope' (fields: ts, level, service, msg)",
        ),
        (
            &[
                "from",
                "jsonl",
                "app.jsonl",
                "--schema",
                "@app-log",
                "--emit",
                "fmt:{bad}",
            ][..],
            2,
            "fmt: column 1: unknown field 'bad'",
        ),
        (
            &["from", "jsonl", "app.jsonl", "--schema", "@nope"][..],
            2,
            "--schema '@nope': no nope.yml in",
        ),
        (
            &["cat", "app.jsonl", "--schema", "@app-log"][..],
            2,
            "use it with --in FMT",
        ),
        (
            &["seq", "3", "--emit", "fmt:{n"][..],
            2,
            "'{' without a closing '}'",
        ),
    ] {
        let (out, err, c) = text(&run(args, b""));
        assert_eq!((out.as_str(), c), ("", code), "{args:?}: {err}");
        assert!(err.contains(msg), "{args:?}: {err}");
    }
    // a record the schema does not describe stops the stage
    let o = run(
        &["from", "jsonl", "--schema", "@app-log"],
        b"{\"ts\":1,\"level\":\"x\",\"extra\":1}\n",
    );
    let (_, err, c) = text(&o);
    assert_eq!(c, 1);
    assert!(
        err.contains("record 1: field ‘extra’ is not in the schema"),
        "{err}"
    );
}

/// `--in FMT` decodes standard input. A command that reads FILE operands instead must neither
/// wait on nor consume standard input (it hung while stdin stayed open).
#[test]
fn in_with_file_operands_leaves_stdin_alone() {
    let d = tmp();
    std::fs::write(d.path().join("a.jsonl"), "{\"x\":1}\n").unwrap();
    for args in [
        &["cat", "a.jsonl", "--in", "jsonl"][..],
        &["wc", "-l", "--in", "jsonl", "a.jsonl"],
    ] {
        let mut child = Command::new(GVNIX)
            .args(args)
            .current_dir(d.path())
            .env_clear()
            .stdin(Stdio::piped()) // held open, never written
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _stdin = child.stdin.take();
        let t = Instant::now();
        loop {
            if let Some(st) = child.try_wait().unwrap() {
                assert!(st.success(), "{args:?}");
                break;
            }
            if t.elapsed() > Duration::from_secs(10) {
                let _ = child.kill();
                panic!("{args:?} waited on standard input");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Fixes from the USAGE pass: with `--schema`, `from` hands rows on (`cut -f` by name) and
/// `explain` / `help --schema` show the declared fields; `fmt:` refuses a field the command
/// cannot compute; `--dry-run` exits with the code of a stage that is a usage error.
#[test]
fn usage_pass_fixes() {
    let d = tmp();
    let run = |args: &[&str]| gvnix(d.path(), args, b"");
    std::fs::create_dir_all(d.path().join(".gvnix/schemas")).unwrap();
    std::fs::write(
        d.path().join(".gvnix/schemas/s.yml"),
        "fields:\n  - {name: level, type: str}\n  - {name: msg, type: str}\n",
    )
    .unwrap();
    std::fs::write(
        d.path().join("a.jsonl"),
        "{\"level\":\"ERROR\",\"msg\":\"boom\"}\n{\"level\":\"INFO\",\"msg\":\"ok\"}\n",
    )
    .unwrap();
    let o = run(&["run", "from jsonl a.jsonl --schema @s | cut -f msg"]);
    assert_eq!(text(&o), ("boom\nok\n".into(), String::new(), 0));
    let o = run(&["explain", "from jsonl a.jsonl --schema @s"]);
    assert!(text(&o).0.contains("s.yml: level, msg)"), "{}", text(&o).0);
    let o = run(&[
        "help", "from", "--schema", "jsonl", "a.jsonl", "--schema", "@s",
    ]);
    let out = text(&o).0;
    assert!(
        out.contains("gvnix.schema@1") && out.contains("  level "),
        "{out}"
    );
    // GROUP BY an alias
    let o = run(&[
        "from",
        "jsonl",
        "a.jsonl",
        "--sql",
        "SELECT lower(level) AS l, count(*) AS n GROUP BY l ORDER BY l",
        "--emit",
        "text",
    ]);
    assert_eq!(text(&o).0, "error\t1\ninfo\t1\n");
    // a template field the arguments do not compute is a plan-time error (wc has no
    // projection pushdown; uname 0.1.1 computes any field a template names)
    let o = run(&["wc", "-l", "a.jsonl", "--emit", "fmt:{words}"]);
    let (out, err, c) = text(&o);
    assert_eq!((out.as_str(), c), ("", 2));
    assert!(
        err.contains("field 'words' is not computed with these arguments"),
        "{err}"
    );
    // --dry-run of a usage error
    let o = run(&["tail", "--follow=bad", "a.jsonl", "--dry-run"]);
    assert_eq!(o.status.code(), Some(1));
}
