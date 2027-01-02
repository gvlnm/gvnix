//! Schemas in the settings of a port (02 §7.1, F47): one, or the versions of a log.

use std::path::Path;
use std::process::Command;

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

struct T(tempfile::TempDir);

impl T {
    fn new() -> T {
        let t = T(tempfile::tempdir().unwrap());
        // v1: seconds, `code`; v2: text times, `status`, and a new field
        t.put(
            "home/schemas/web-v1.yml",
            "fields:\n  - {name: time, type: time, unit: s}\n  - {name: code, type: int}\n  - {name: path, type: str}\n",
        );
        t.put(
            "home/schemas/web-v2.yml",
            "fields:\n  - {name: time, type: time}\n  - {name: status, type: int}\n  - {name: path, type: str}\n  - {name: ms, type: float}\n",
        );
        t.put(
            "logs/2026/06/30/a.jsonl",
            "{\"time\":1782777600,\"code\":500,\"path\":\"/a\"}\n",
        );
        t.put(
            "logs/2026/07/01/b.jsonl",
            "{\"time\":\"2026-07-01T00:00:01Z\",\"status\":404,\"path\":\"/b\",\"ms\":2}\n",
        );
        t
    }

    fn put(&self, p: &str, text: &str) {
        let p = self.0.path().join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// A profile of the logs with these lines.
    fn profile(&self, lines: &str) {
        self.put(
            "home/ports/file/web.yml",
            &format!("kind: file\nversion: 1\npath: \"logs/*/*/*/*.jsonl\"\n{lines}"),
        );
    }

    fn run(&self, args: &[&str]) -> (String, String, i32) {
        run(self.0.path(), args)
    }

    fn sql(&self, port: &str, more: &[&str], q: &str) -> (String, String, i32) {
        self.run(&[&["from", "jsonl", "--port", port], more, &["--sql", q]].concat())
    }
}

fn run(d: &Path, args: &[&str]) -> (String, String, i32) {
    let o = Command::new(GVNIX)
        .args(args)
        .current_dir(d)
        .env("GVNIX_HOME", d.join("home"))
        .env_remove("GVNIX_PROFILE")
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
        o.status.code().unwrap_or(-1),
    )
}

const Q: &str = "SELECT time, COALESCE(status, code) AS status, path ORDER BY time";
const BOTH: &str = "{\"time\":1782777600000000000,\"status\":500,\"path\":\"/a\"}\n\
                    {\"time\":1782864001000000000,\"status\":404,\"path\":\"/b\"}\n";

#[test]
fn each_input_gets_the_version_that_fits_it() {
    let t = T::new();
    for lines in [
        "  - { schema: \"@web-v2\", from: 2026-07-01 }\n  - { schema: \"@web-v1\" }\n",
        "  - { schema: \"@web-v1\", key: \"logs/2026/06/**\" }\n  - { schema: \"@web-v2\" }\n",
        "  - { schema: \"@web-v1\", has: [code] }\n  - { schema: \"@web-v2\", has: [status, ms] }\n",
        "  - { schema: \"@web-v2\", from: 2026-07-01, has: status }\n  - { schema: \"@web-v1\" }\n",
    ] {
        t.profile(&format!("schemas:\n{lines}"));
        assert_eq!(
            t.sql("in=@file/web", &[], Q),
            (BOTH.into(), String::new(), 0),
            "{lines}"
        );
        let strict = ["--schema-required"];
        assert_eq!(t.sql("in=@file/web", &strict, Q).0, BOTH, "{lines}");
    }
    // one input chooses too, and the fields nobody has there are NULL
    t.profile(
        "schemas:\n  - { schema: \"@web-v2\", from: 2026-07-01 }\n  - { schema: \"@web-v1\" }\n",
    );
    t.put(
        "home/ports/file/one.yml",
        "kind: file\nversion: 1\npath: logs/2026/06/30/a.jsonl\nschemas:\n  - { schema: \"@web-v1\", has: [code] }\n",
    );
    let (o, e, c) = t.sql("in=@file/one", &[], "SELECT time, code");
    assert_eq!(
        (o.as_str(), e.as_str(), c),
        ("{\"time\":1782777600000000000,\"code\":500}\n", "", 0)
    );
    let (o, e, c) = t.run(&["from", "jsonl", "--port", "in=@file/web"]);
    assert_eq!((e.as_str(), c), ("", 0));
    assert!(o.contains("\"ms\":2.0") || o.contains("\"ms\":2}"), "{o}");
    assert!(o.lines().next().unwrap().contains("\"status\":null"), "{o}");
    // the command that reads the records in front of an applet
    let head = [
        "head",
        "-n",
        "9",
        "--in",
        "jsonl",
        "--emit",
        "jsonl",
        "--port",
        "in=@file/web",
    ];
    let (o, e, c) = t.run(&head);
    assert_eq!((e.as_str(), c), ("", 0));
    assert!(
        o.contains("00:00:00\\t500\\t/a") && o.contains("/b\\t404"),
        "{o}"
    );
    let (o, _, _) = t.run(&["explain", "from", "jsonl", "--port", "in=@file/web"]);
    assert!(
        o.contains("schema @web-v2: dated 2026-07-01 or later\n"),
        "{o}"
    );
    assert!(o.contains("schema @web-v1: any other\n"), "{o}");
}

#[test]
fn one_schema_for_all_is_as_the_option() {
    let t = T::new();
    t.profile("schema: \"@web-v1\"\n");
    let first = "file:logs/2026/06/*/*.jsonl";
    let q = "SELECT time, code";
    let want = (
        "{\"time\":1782777600000000000,\"code\":500}\n".to_string(),
        String::new(),
        0,
    );
    let all = format!("in={first}");
    assert_eq!(t.sql(&all, &["--schema", "@web-v1"], q), want);
    assert_eq!(t.sql(&format!("{all}?schema=@web-v1"), &[], q), want);
    assert_eq!(
        t.sql(&format!("{all}?schema=home/schemas/web-v1.yml"), &[], q),
        want
    );
    // the port's own setting, then --schema, then the profile
    assert_eq!(
        t.sql(
            &format!("{all}?schema=@web-v1"),
            &["--schema", "@web-v2"],
            q
        ),
        want
    );
    let (_, e, c) = t.sql("in=@file/web", &["--schema", "@web-v2"], "SELECT code");
    assert!(c != 0 && e.contains("code"), "{e}");
    let (o, _, c) = t.sql(
        "in=@file/web?schema=none",
        &[],
        "SELECT COALESCE(status, code) AS s",
    );
    assert_eq!((o.as_str(), c), ("{\"s\":500}\n{\"s\":404}\n", 0));
    // a field the schema lacks: only when it is read, or all are
    let (o, e, c) = t.sql("in=@file/web", &[], "SELECT path");
    assert_eq!(
        (o.as_str(), e.as_str(), c),
        ("{\"path\":\"/a\"}\n{\"path\":\"/b\"}\n", "", 0)
    );
    let (_, e, c) = t.run(&["from", "jsonl", "--port", "in=@file/web"]);
    assert!(c == 1 && e.contains("is not in the schema"), "{e}");
    // text is read as ever
    assert_eq!(t.run(&["wc", "-l", "--port", "in=@file/web"]).0, "2\n");
    let (_, e, c) = t.run(&["wc", "-l", "--port", &format!("{all}?schema=@web-v1")]);
    assert!(c == 2 && e.contains("describes decoded records"), "{e}");
}

#[test]
fn required_means_every_input() {
    let t = T::new();
    t.put("other.jsonl", "{\"x\":1}\n");
    let strict = ["--schema-required"];
    t.profile("schemas:\n  - { schema: \"@web-v2\", from: 2026-07-01 }\n");
    let (o, e, c) = t.sql("in=@file/web", &strict, "SELECT path");
    assert_eq!((o.as_str(), c), ("", 1));
    assert!(
        e.contains("logs/2026/06/30/a.jsonl: no schema is for it"),
        "{e}"
    );
    let (o, e, c) = t.sql("in=@file/web?on_error=skip", &strict, "SELECT path");
    assert_eq!((o.as_str(), c), ("{\"path\":\"/b\"}\n", 1));
    assert!(e.contains("a.jsonl: no schema is for it"), "{e}");
    // without it, the first records decide
    assert_eq!(t.sql("in=@file/web", &[], "SELECT path").2, 0);
    // JSON lines may say their fields themselves, so this is known when they are read
    for a in [
        &[
            "from",
            "jsonl",
            "--port",
            "in=file:other.jsonl",
            "--schema-required",
        ][..],
        &["from", "jsonl", "other.jsonl", "--schema-required"],
    ] {
        let (o, e, c) = t.run(a);
        assert_eq!((o.as_str(), c), ("", 1));
        assert!(e.contains("no schema is for it (--schema-required)"), "{e}");
    }
    t.put("other.csv", "x\n1\n");
    let csv = [
        "from",
        "csv",
        "--port",
        "in=file:other.csv",
        "--schema-required",
    ];
    let (_, e, c) = t.run(&csv);
    assert!(
        c == 2 && e.contains("no schema for file:other.csv (--schema-required)"),
        "{e}"
    );
    let (_, e, c) = t.run(&["from", "csv", "other.csv", "--schema-required"]);
    assert!(c == 2 && e.contains("no schema for the input"), "{e}");
    let (_, e, c) = t.run(&["cat", "other.jsonl", "--schema-required"]);
    assert!(c == 2 && e.contains("describes decoded records"), "{e}");
}

#[test]
fn versions_that_do_not_go_together() {
    let t = T::new();
    t.put(
        "home/schemas/web-v2.yml",
        "fields:\n  - {name: time, type: time}\n  - {name: code, type: str}\n  - {name: path, type: str}\n",
    );
    t.put(
        "logs/2026/07/01/b.jsonl",
        "{\"time\":\"2026-07-01T00:00:01Z\",\"code\":\"7\",\"path\":\"/b\"}\n",
    );
    t.profile(
        "schemas:\n  - { schema: \"@web-v2\", from: 2026-07-01 }\n  - { schema: \"@web-v1\" }\n",
    );
    // declared as text stays text
    let (_, e, c) = t.sql("in=@file/web", &[], "SELECT code");
    assert!(
        c == 1 && e.contains("‘code’ is a whole number in logs/2026/06"),
        "{e}"
    );
    assert_eq!(t.sql("in=@file/web", &[], "SELECT path").2, 0);
}

#[test]
fn mistakes_in_a_profile() {
    let t = T::new();
    for (lines, want) in [
        ("schema: web-v1\n", "schema is \"@NAME\""),
        ("schema: \"@web-v1\"\nschemas: []\n", "not both"),
        ("schemas: []\n", "schemas is a list"),
        (
            "schemas:\n  - { schema: \"@web-v1\" }\n  - { schema: \"@web-v2\" }\n",
            "entry 2: never used",
        ),
        (
            "schemas:\n  - { from: 2026-07-01 }\n",
            "entry 1: no schema: and no select:",
        ),
        (
            "schemas:\n  - { schema: \"@web-v1\", from: July }\n",
            "from is a date",
        ),
        (
            "schemas:\n  - { schema: \"@web-v1\", form: x }\n",
            "unknown key 'form'",
        ),
        ("schema: \"@web-v9\"\n", "no web-v9.yml in"),
    ] {
        t.profile(lines);
        let (_, e, c) = t.run(&["from", "jsonl", "--port", "in=@file/web"]);
        assert!(c == 2 && e.contains(want), "{lines}: {e}");
        let (o, _, c) = t.run(&["ports", "check"]);
        assert!(c == 1 && o.contains(want), "{lines}: {o}");
    }
    let (_, e, c) = t.run(&["seq", "2", "--port", "out=file:x?schema=@web-v1"]);
    assert!(
        c == 2 && e.contains("schema= and select= are for --port in="),
        "{e}"
    );
}

const SAME: &str = "SELECT time, status, path ORDER BY path";

/// A renamed field is written once, in the profile.
#[test]
fn a_select_gives_all_versions_the_same_names() {
    let t = T::new();
    let want = (
        "{\"time\":1782777600000000000,\"status\":500,\"path\":\"/a\"}\n\
         {\"time\":1782864001000000000,\"status\":404,\"path\":\"/b\"}\n"
            .to_string(),
        String::new(),
        0,
    );
    let v = "schemas:\n  - { schema: \"@web-v2\", from: 2026-07-01 }\n  - { schema: \"@web-v1\"";
    // in the entry of one version, or for all
    for lines in [
        format!("{v}, select: \"code AS status, *\" }}\n"),
        format!("{v} }}\nselect: \"COALESCE(status, code) AS status, *\"\n"),
    ] {
        t.profile(&lines);
        assert_eq!(t.sql("in=@file/web", &[], SAME), want, "{lines}");
        assert_eq!(
            t.sql("in=@file/web?order=any", &["--schema-required"], SAME),
            want
        );
    }
    let (o, _, _) = t.run(&["explain", "from", "jsonl", "--port", "in=@file/web"]);
    assert!(
        o.contains("    select: COALESCE(status, code) AS status, *\n"),
        "{o}"
    );
    // everything, without --sql: the names of the select first, nothing twice
    let (o, e, c) = t.run(&["from", "jsonl", "--port", "in=@file/web"]);
    assert_eq!((e.as_str(), c), ("", 0));
    let first = o.lines().next().unwrap();
    assert!(first.starts_with("{\"status\":500,\"time\":"), "{first}");
    assert_eq!(first.matches("\"status\"").count(), 1);
    // the command line goes before the profile; text is read as ever
    let (o, e, c) = t.sql("in=@file/web?select=path", &[], "SELECT *");
    assert_eq!(
        (o.as_str(), e.as_str(), c),
        ("{\"path\":\"/a\"}\n{\"path\":\"/b\"}\n", "", 0)
    );
    assert_eq!(t.run(&["wc", "-l", "--port", "in=@file/web"]).0, "2\n");
}

#[test]
fn a_select_without_a_schema() {
    let t = T::new();
    t.put(
        "x/a.jsonl",
        "{\"@timestamp\":\"t1\",\"level\":\"WARN\",\"id\":1}\n",
    );
    t.put(
        "x/b.jsonl",
        "{\"time\":\"t2\",\"severity\":\"info\",\"id\":[2]}\n",
    );
    let a = "in=file:x/a.jsonl?select=\"@timestamp\" AS time, LOWER(level) AS severity, *";
    let all = [
        "from",
        "jsonl",
        "--port",
        a,
        "--port",
        "in=file:x/b.jsonl",
        "--sql",
    ];
    let (o, e, c) = t.run(&[&all[..], &["SELECT time, severity"]].concat());
    let want = "{\"time\":\"t1\",\"severity\":\"warn\"}\n{\"time\":\"t2\",\"severity\":\"info\"}\n";
    assert_eq!((o.as_str(), e.as_str(), c), (want, "", 0));
    // what nobody reads still stops nothing, and what is read does
    let (_, e, c) = t.run(&[&all[..], &["SELECT id"]].concat());
    assert!(c == 1 && e.contains("‘id’"), "{e}");
    // one name for both: "@timestamp" is no text where the field is missing
    let both = "in=file:x/*.jsonl?select=COALESCE(time, \"@timestamp\") AS time, source AS file";
    let (o, e, c) = t.sql(both, &[], "SELECT file, time");
    let want =
        "{\"file\":\"x/a.jsonl\",\"time\":\"t1\"}\n{\"file\":\"x/b.jsonl\",\"time\":\"t2\"}\n";
    assert_eq!((o.as_str(), e.as_str(), c), (want, "", 0));
    // a typing mistake is told
    let (o, e, c) = t.sql(
        "in=file:x/a.jsonl?select=levle AS l, id",
        &[],
        "SELECT l, id",
    );
    assert_eq!((o.as_str(), c), ("{\"l\":null,\"id\":1}\n", 0));
    assert!(
        e.contains("no input of select") && e.contains("‘levle’"),
        "{e}"
    );
    // entries without a schema
    t.put(
        "home/ports/file/x.yml",
        "kind: file\nversion: 1\npath: \"x/*.jsonl\"\nschemas:\n  - { key: \"*/a*\", select: \"id AS n\" }\n  - { select: \"time AS n\" }\n",
    );
    let (_, e, c) = t.sql("in=@file/x", &[], "SELECT n");
    assert!(
        c == 1 && e.contains("‘n’ is a whole number in x/a.jsonl and text in x/b.jsonl"),
        "{e}"
    );
    let (_, e, c) = t.sql("in=@file/x", &["--schema-required"], "SELECT n");
    assert!(c == 1 && e.contains("--schema-required"), "{e}");
}

/// A field that comes after the records that were looked at, and more inputs than stay open.
#[test]
fn a_select_over_many_inputs_and_late_fields() {
    let t = T::new();
    for i in 0..230 {
        t.put(
            &format!("m/{i:03}.jsonl"),
            &format!("{{\"v\":{i}}}\n").repeat(3),
        );
    }
    let (o, e, c) = t.sql(
        "in=file:m/*.jsonl?select=v + 1 AS w",
        &[],
        "SELECT count(*) AS n, sum(w) AS s",
    );
    assert_eq!(
        (o.as_str(), e.as_str(), c),
        ("{\"n\":690,\"s\":79695}\n", "", 0)
    );
    let late = format!("{}{{\"a\":1,\"b\":2}}\n", "{\"a\":1}\n".repeat(150));
    t.put("late.jsonl", &late);
    let p = "in=file:late.jsonl?select=COALESCE(b, a) AS c, a";
    let (_, e, c) = t.sql(p, &[], "SELECT sum(c) AS s");
    assert!(
        c == 1 && e.contains("record 151: field ‘b’ first appears here"),
        "{e}"
    );
    let (o, _, c) = t.sql(p, &[], "SELECT sum(a) AS s");
    assert_eq!((o.as_str(), c), ("{\"s\":151}\n", 0));
}

#[test]
fn mistakes_in_a_select() {
    let t = T::new();
    for (lines, want) in [
        ("select: \"count(*) AS n\"\n", "for each record"),
        ("select: \"a AS x, b AS x\"\n", "two fields named 'x'"),
        ("select: \"nofunc(a)\"\n", "nofunc"),
        ("select: [a]\n", "select is a list of fields, not"),
        (
            "schemas:\n  - { select: \"a WHERE b\" }\n",
            "entry 1: select 'a WHERE b'",
        ),
    ] {
        t.profile(lines);
        let (_, e, c) = t.run(&["from", "jsonl", "--port", "in=@file/web"]);
        assert!(c == 2 && e.contains(want), "{lines}: {e}");
    }
    let (_, e, c) = t.run(&["cat", "--port", "in=file:x?select=a"]);
    assert!(c == 2 && e.contains("describes decoded records"), "{e}");
    let (_, e, c) = t.run(&["seq", "2", "--port", "out=file:x?select=a"]);
    assert!(c == 2 && e.contains("select= are for --port in="), "{e}");
    let (_, e, c) = t.run(&["from", "jsonl", "--port", "in=nats://h/s?select=a"]);
    assert!(c == 2 && e.contains("select= is for files"), "{e}");
}

const TOP: &str = "{\"$gvnix_schema\":{\"fields\":[{\"name\":\"at\",\"type\":\"time\",\"unit\":\"s\"},{\"name\":\"n\",\"type\":\"f64\"}]}}\n";

/// A log that says its fields itself, on its first line.
#[test]
fn a_schema_on_top() {
    let t = T::new();
    t.put("a.jsonl", &format!("{TOP}{{\"at\":1767225600,\"n\":1}}\n"));
    let want = "{\"at\":1767225600000000000,\"n\":1.0}\n";
    let all = |t: &T, more: &[&str]| t.run(&[&["from", "jsonl"], more].concat());
    for how in [
        &["a.jsonl"][..],
        &["a.jsonl", "--schema-required"],
        &["--port", "in=file:a.jsonl", "--schema-required"],
    ] {
        assert_eq!(
            all(&t, how),
            (want.to_string(), String::new(), 0),
            "{how:?}"
        );
    }
    // what the reader says goes first, and the line is still no record
    t.put(
        "mine.yml",
        "fields: [{name: at, type: i64}, {name: n, type: str}]\n",
    );
    for how in [
        &["a.jsonl", "--schema", "mine.yml"][..],
        &["--port", "in=file:a.jsonl?schema=mine.yml"],
        &[
            "--port",
            "in=file:a.jsonl",
            "--port",
            "in=file:none.jsonl",
            "--schema",
            "mine.yml",
        ],
    ] {
        t.put("none.jsonl", "");
        let (o, e, c) = all(&t, how);
        assert_eq!(
            (o.as_str(), e.as_str(), c),
            ("{\"at\":1767225600,\"n\":\"1\"}\n", "", 0),
            "{how:?}"
        );
    }
    // files after each other, each with the same line; with others through ports
    t.put(
        "b.jsonl",
        &format!("{TOP}{{\"at\":1767225601,\"n\":2.5}}\n"),
    );
    let (o, e, c) = t.run(&[
        "cat",
        "a.jsonl",
        "b.jsonl",
        "__p__",
        "from",
        "jsonl",
        "--sql",
        "SELECT sum(n) AS s",
    ]);
    assert_eq!((o.as_str(), e.as_str(), c), ("{\"s\":3.5}\n", "", 0));
    for f in ["a", "b"] {
        let text = std::fs::read_to_string(t.0.path().join(format!("{f}.jsonl"))).unwrap();
        t.put(&format!("d/{f}.jsonl"), &text);
    }
    t.put("d/c.jsonl", "{\"n\":4}\n");
    let ports = ["--port", "in=file:d/*.jsonl", "--sql", "SELECT sum(n) AS s"];
    assert_eq!(all(&t, &ports).0, "{\"s\":7.5}\n");
    // only the line: no records, and its fields are known
    t.put("empty.jsonl", TOP);
    let (o, e, c) = all(
        &t,
        &[
            "empty.jsonl",
            "--schema-required",
            "--sql",
            "SELECT at",
            "--emit",
            "jsonl+schema",
        ],
    );
    assert!(
        o.contains("\"name\":\"at\",\"type\":\"time\"") && o.lines().count() == 1,
        "{o}"
    );
    assert_eq!((e.as_str(), c), ("", 0));
    let (_, e, c) = all(&t, &["empty.jsonl", "--sql", "SELECT nosuch"]);
    assert!(c != 0 && e.contains("nosuch"), "{e}");
}

#[test]
fn a_bad_schema_on_top() {
    let t = T::new();
    let other = TOP.replace("f64", "str");
    let many: Vec<String> = (0..1001)
        .map(|i| format!("{{\"name\":\"f{i}\",\"type\":\"str\"}}"))
        .collect();
    let many = format!(
        "{{\"$gvnix_schema\":{{\"fields\":[{}]}}}}\n",
        many.join(",")
    );
    let long = format!(
        "{{\"$gvnix_schema\":{{\"fields\":[{{\"name\":\"{}\",\"type\":\"str\"}}]}}}}\n",
        "x".repeat(70_000)
    );
    for (text, want) in [
        (
            format!("{{\"n\":1}}\n{TOP}"),
            "line 2: $gvnix_schema after records",
        ),
        (
            format!("{TOP}{{\"n\":1}}\n{other}"),
            "line 3: another $gvnix_schema",
        ),
        (
            "{\"$gvnix_schema\":{},\"n\":1}\n".to_string(),
            "line 1: $gvnix_schema:",
        ),
        (
            "{\"$gvnix_schema\":{\"fields\":[]}}\n".to_string(),
            "first line: no fields",
        ),
        (TOP.replace("f64", "money"), "unknown type 'money'"),
        (many, "more than 1000 fields"),
        (long, "longer than 65536 bytes"),
        (format!("{TOP}{{\"n\":\"x\"}}\n"), "record 1: field 'n'"),
        (
            format!("{TOP}{{\"z\":1}}\n"),
            "‘z’ is not in the schema (on its first line)",
        ),
    ] {
        t.put("x.jsonl", &text);
        for how in [
            &["from", "jsonl", "x.jsonl"][..],
            &["from", "jsonl", "--port", "in=file:x.jsonl"],
        ] {
            let (_, e, c) = t.run(how);
            assert!(c == 1 && e.contains(want), "{want} {how:?}: {e}");
        }
    }
}

/// What `jsonl+schema` writes reads back with the same types.
#[test]
fn written_and_read_again() {
    let t = T::new();
    let (o, e, c) = t.run(&[
        "ls",
        "-l",
        "--select",
        "path,size,mtime",
        "--emit",
        "jsonl+schema",
    ]);
    assert_eq!((e.as_str(), c), ("", 0));
    assert!(
        o.starts_with("{\"$gvnix_schema\":{\"fields\":[{\"name\":\"path\",\"type\":\"str\"},{\"name\":\"size\",\"type\":\"u64\"},{\"name\":\"mtime\",\"type\":\"time\",\"unit\":\"ns\"}]}}\n"),
        "{o}"
    );
    t.put("l.jsonl", &o);
    // `mtime` is a time again, and the same file comes out
    let (again, e, c) = t.run(&[
        "from",
        "jsonl",
        "l.jsonl",
        "--schema-required",
        "--emit",
        "jsonl+schema",
    ]);
    assert_eq!((again, e.as_str(), c), (o, "", 0));
    let (o, e, c) = t.run(&["seq", "2", "--port", "out=file:s.jsonl?format=jsonl+schema"]);
    assert_eq!((o.as_str(), e.as_str(), c), ("", "", 0));
    let s = std::fs::read_to_string(t.0.path().join("s.jsonl")).unwrap();
    assert!(
        s.starts_with("{\"$gvnix_schema\"") && s.lines().count() == 3,
        "{s}"
    );
}
