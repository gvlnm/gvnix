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
    let (_, e, c) = t.sql("in=file:other.jsonl", &strict, "SELECT x");
    assert!(
        c == 2 && e.contains("no schema for file:other.jsonl (--schema-required)"),
        "{e}"
    );
    let (_, e, c) = t.run(&["from", "jsonl", "other.jsonl", "--schema-required"]);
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
        ("schemas:\n  - { from: 2026-07-01 }\n", "entry 1: no schema"),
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
    assert!(c == 2 && e.contains("schema= are for --port in="), "{e}");
}
