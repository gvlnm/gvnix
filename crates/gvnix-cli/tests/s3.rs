//! s3 ports (02 §7.1, a preview in release 0.1) end to end: the gvnix binary against the
//! in-process fake S3, which checks every request's signature. The secret key is a canary
//! that must never appear in any output.
#![cfg(target_os = "linux")]

use gvnix_s3::fake::{self, FakeS3};
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

struct T {
    d: tempfile::TempDir,
    s3: FakeS3,
}

impl T {
    fn new() -> T {
        let d = tempfile::tempdir().unwrap();
        let creds = d.path().join("home/creds");
        std::fs::create_dir_all(&creds).unwrap();
        std::fs::set_permissions(&creds, std::fs::Permissions::from_mode(0o700)).unwrap();
        let t = T {
            d,
            s3: FakeS3::start().unwrap(),
        };
        t.cred("s3t", fake::SECRET_KEY, None);
        t
    }

    fn cred(&self, name: &str, secret: &str, hosts: Option<&str>) {
        let f = self.d.path().join("home/creds").join(format!("{name}.yml"));
        let mut y = format!(
            "access_key_id: {}\nsecret_access_key: \"{secret}\"\n",
            fake::ACCESS_KEY
        );
        if let Some(h) = hosts {
            y.push_str(&format!("hosts: [{h}]\n"));
        }
        std::fs::write(&f, y).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    /// `s3://BUCKET/KEY` on the fake, with the test credential.
    fn uri(&self, bucket_key: &str) -> String {
        format!("s3://{bucket_key}?endpoint={}&cred=s3t", self.s3.endpoint())
    }

    fn run(&self, args: &[&str]) -> (String, String, i32) {
        let o = Command::new(GVNIX)
            .args(args)
            .current_dir(self.d.path())
            .env("GVNIX_HOME", self.d.path().join("home"))
            .env_remove("GVNIX_PROFILE")
            .output()
            .unwrap();
        let (out, err) = (
            String::from_utf8_lossy(&o.stdout).into_owned(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        );
        assert!(
            !out.contains(fake::SECRET_KEY) && !err.contains(fake::SECRET_KEY),
            "the secret leaked: {out}{err}"
        );
        (out, err, o.status.code().unwrap_or(-1))
    }
}

#[test]
fn a_stage_writes_an_object_through_out() {
    let t = T::new();
    let (out, err, code) = t.run(&[
        "seq",
        "3",
        "--port",
        &format!("out={}", t.uri("bkt/d/n.txt")),
    ]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    assert_eq!(t.s3.object("bkt", "d/n.txt").unwrap(), b"1\n2\n3\n");
}

#[test]
fn a_stage_reads_an_object_through_in() {
    let t = T::new();
    t.s3.put_object("bkt", "words", b"pear\napple\n");
    let (out, err, code) = t.run(&["sort", "--port", &format!("in={}", t.uri("bkt/words"))]);
    assert_eq!((out.as_str(), err.as_str(), code), ("apple\npear\n", "", 0));
}

/// `compress=`, by the name and by the first bytes, in both directions.
#[test]
fn ports_pack_and_unpack() {
    let t = T::new();
    for (end, magic) in [
        ("gz", &b"\x1f\x8b"[..]),
        ("bz2", b"BZh"),
        ("xz", b"\xfd7zXZ"),
        ("zst", b"\x28\xb5\x2f\xfd"),
    ] {
        let uri = t.uri(&format!("bkt/n.{end}"));
        let r = t.run(&["seq", "9000", "--port", &format!("out={uri}")]);
        assert_eq!(r, (String::new(), String::new(), 0), "{end}");
        let o = t.s3.object("bkt", &format!("n.{end}")).unwrap();
        assert!(o.starts_with(magic) && o.len() < 30_000, "{end}");
        let (out, err, code) = t.run(&["tail", "-n", "1", "--port", &format!("in={uri}")]);
        assert_eq!((out.as_str(), err.as_str(), code), ("9000\n", "", 0));
        // the name does not matter for reading
        t.s3.put_object("bkt", "plain-name", &o);
        let uri = format!("in={}", t.uri("bkt/plain-name"));
        assert_eq!(t.run(&["wc", "-l", "--port", &uri]).0, "9000\n");
        // cut short: an error, never a short result without one
        t.s3.put_object("bkt", "plain-name", &o[..o.len() - 3]);
        let (_, err, code) = t.run(&["wc", "-l", "--port", &uri]);
        assert!(
            code == 1 && err.contains("unpacking"),
            "{end}: {code} {err}"
        );
    }
}

/// Commands about the bytes themselves get a packed object as it is.
#[test]
fn a_checksum_and_gunzip_get_the_packed_bytes() {
    let t = T::new();
    let gz = format!("in={}", t.uri("bkt/a.gz"));
    t.run(&["seq", "5", "--port", &format!("out={}", t.uri("bkt/a.gz"))]);
    std::fs::write(t.d.path().join("copy"), t.s3.object("bkt", "a.gz").unwrap()).unwrap();
    let list = t.run(&["--list"]).0;
    let sums: Vec<&str> = list.lines().filter(|n| n.ends_with("sum")).collect();
    assert!(sums.len() >= 9, "{sums:?}");
    for c in sums {
        let want = t.run(&[c, "copy"]).0;
        let got = t.run(&[c, "--port", &gz]).0;
        assert_eq!(got.split(' ').next(), want.split(' ').next(), "{c}");
    }
    let got = t.run(&["sha256sum", "--port", &gz]).0;
    assert_eq!(t.run(&["gunzip", "-c", "--port", &gz]).0, "1\n2\n3\n4\n5\n");
    // asked for, both can have the other
    let un = format!("{gz}&compress=gzip");
    let plain = t.run(&["sha256sum", "--port", &un]).0;
    assert_ne!(plain, got);
    let (out, _, _) = t.run(&["head", "-c", "2", "--port", &format!("{gz}&compress=none")]);
    assert!(out.starts_with('\u{1f}'));
}

/// Objects and files together; a missing one leaves no output object, `on_error=skip` does.
#[test]
fn several_objects_are_one_input() {
    let t = T::new();
    for (k, v) in [("1.gz", "3"), ("2.zst", "4")] {
        t.run(&[
            "seq",
            v,
            "--port",
            &format!("out={}", t.uri(&format!("bkt/{k}"))),
        ]);
    }
    std::fs::write(t.d.path().join("f"), "9\n").unwrap();
    let one = format!("in={}", t.uri("bkt/1.gz"));
    let two = format!("in={}", t.uri("bkt/2.zst"));
    let none = format!("in={}", t.uri("bkt/none"));
    let to = format!("out={}", t.uri("bkt/o"));
    let all = ["--port", &one, "--port", "in=file:f", "--port", &two];
    let (out, err, code) = t.run(&[&["cat"], &all[..]].concat());
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        ("1\n2\n3\n9\n1\n2\n3\n4\n", "", 0)
    );

    for (k, v) in [("a.jsonl", "{\"n\":1}"), ("b.jsonl", "{\"m\":5,\"n\":2}")] {
        t.s3.put_object("bkt", k, v.as_bytes());
    }
    let a = format!("in={}", t.uri("bkt/a.jsonl"));
    let b = format!("in={}", t.uri("bkt/b.jsonl"));
    let q = "SELECT source, n";
    let run = |bad: &str| {
        t.run(&[
            "from", "jsonl", "--port", &a, "--port", bad, "--port", &b, "--sql", q, "--port", &to,
        ])
    };
    let (_, err, code) = run(&none);
    assert!(code == 1 && err.contains("s3://bkt/none"), "{err}");
    assert!(t.s3.object("bkt", "o").is_none());
    let (_, err, code) = run(&format!("{none}&on_error=skip"));
    assert!(
        code == 1 && err.contains("s3://bkt/none") && err.contains("(skipped)"),
        "{err}"
    );
    assert_eq!(
        String::from_utf8(t.s3.object("bkt", "o").unwrap()).unwrap(),
        "{\"source\":\"s3://bkt/a.jsonl\",\"n\":1}\n{\"source\":\"s3://bkt/b.jsonl\",\"n\":2}\n"
    );
}

/// The command's own bytes, not its lines: no newline is added to what does not end in one.
#[test]
fn an_object_gets_the_bytes_of_the_command() {
    let t = T::new();
    let data = b"a\0b\r\n\xff\n\nno newline at the end";
    std::fs::write(t.d.path().join("f"), data).unwrap();
    let r = t.run(&["cat", "f", "--port", &format!("out={}", t.uri("bkt/f"))]);
    assert_eq!(r, (String::new(), String::new(), 0));
    assert_eq!(t.s3.object("bkt", "f").unwrap(), data);
}

#[test]
fn packed_objects_are_read_and_written() {
    let t = T::new();
    let (inp, out) = (
        format!("in={}", t.uri("bkt/a.gz")),
        format!("out={}", t.uri("bkt/a.gz")),
    );
    let r = t.run(&["run", &format!("seq 50000 | gzip -n --port '{out}'")]);
    assert_eq!(r, (String::new(), String::new(), 0));
    assert!(t.s3.object("bkt", "a.gz").unwrap().starts_with(b"\x1f\x8b"));
    let (got, err, code) = t.run(&["run", &format!("gunzip -c --port '{inp}' | tail -n 1")]);
    assert_eq!((got.as_str(), err.as_str(), code), ("50000\n", "", 0));
}

#[test]
fn csv_in_s3_becomes_jsonl_in_s3() {
    let t = T::new();
    t.s3.put_object("bkt", "in.csv", b"name,size\na,1\nb,22\n");
    let (out, err, code) = t.run(&[
        "from",
        "csv",
        "--port",
        &format!("in={}", t.uri("bkt/in.csv")),
        "--sql",
        "WHERE name = 'b'",
        "--emit",
        "jsonl",
        "--port",
        &format!("out={}", t.uri("bkt/out.jsonl")),
    ]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    assert_eq!(
        String::from_utf8(t.s3.object("bkt", "out.jsonl").unwrap()).unwrap(),
        "{\"name\":\"b\",\"size\":\"22\"}\n"
    );
}

#[test]
fn a_large_output_is_a_multipart_upload() {
    let t = T::new();
    let (_, err, code) = t.run(&[
        "seq",
        "1500000",
        "--port",
        &format!("out={}", t.uri("bkt/big")),
    ]);
    assert_eq!((err.as_str(), code), ("", 0));
    let got = t.s3.object("bkt", "big").unwrap();
    assert_eq!(got.len(), 10_888_896);
    assert!(got.ends_with(b"1499999\n1500000\n"));
    let log = t.s3.with(|s| s.log.clone());
    assert!(log.iter().any(|l| l.contains("?uploads")), "{log:?}");
}

#[test]
fn a_missing_object_is_reported_and_nothing_runs() {
    let t = T::new();
    let (out, err, code) = t.run(&["sort", "--port", &format!("in={}", t.uri("bkt/nope"))]);
    assert_eq!(out, "");
    assert_eq!(err, "sort: s3://bkt/nope: NoSuchKey: fake: NoSuchKey\n");
    assert_eq!(code, 1);
}

#[test]
fn a_wrong_secret_is_refused_by_the_store_and_never_printed() {
    let t = T::new();
    t.cred("s3t", "c4n4ry-wrong-secret-77", None);
    let (_, err, code) = t.run(&["seq", "1", "--port", &format!("out={}", t.uri("bkt/x"))]);
    assert!(err.contains("SignatureDoesNotMatch"), "{err}");
    assert!(!err.contains("c4n4ry"), "{err}");
    assert_eq!(code, 1);
    assert_eq!(t.s3.object("bkt", "x"), None);
}

#[test]
fn a_secret_bound_to_another_host_is_not_sent() {
    let t = T::new();
    t.cred("s3t", fake::SECRET_KEY, Some("s3.example.com"));
    let (_, err, code) = t.run(&["seq", "1", "--port", &format!("out={}", t.uri("bkt/x"))]);
    assert!(
        err.contains("bound to s3.example.com; not sent to 127.0.0.1"),
        "{err}"
    );
    assert_ne!(code, 0);
    assert!(t.s3.with(|s| s.log.is_empty()), "nothing reached the store");
}

#[test]
fn a_profile_names_the_store_and_the_key_comes_from_the_command_line() {
    let t = T::new();
    let dir = t.d.path().join("home/ports/s3");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("arch.yml"),
        format!(
            "kind: s3\nversion: 1\nbucket: arch-ive\nendpoint: {}\ncredential: \"@cred:s3t\"\n\
             options: {{ format: jsonl }}\n",
            t.s3.endpoint()
        ),
    )
    .unwrap();
    let (out, err, code) = t.run(&[
        "seq",
        "2",
        "--sql",
        "SELECT line",
        "--port",
        "out=@s3/arch?key=daily/1.jsonl",
    ]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    assert_eq!(
        String::from_utf8(t.s3.object("arch-ive", "daily/1.jsonl").unwrap()).unwrap(),
        "{\"line\":\"1\"}\n{\"line\":\"2\"}\n"
    );
    // keys inside a profile are refused, pointing to @cred
    std::fs::write(
        dir.join("bad.yml"),
        "kind: s3\nversion: 1\nbucket: b-1\nsecret_access_key: x\n",
    )
    .unwrap();
    let (_, err, code) = t.run(&["seq", "1", "--port", "out=@s3/bad?key=k"]);
    assert!(err.contains("does not belong in a port profile"), "{err}");
    assert_eq!(code, 2);
}

#[test]
fn explain_shows_the_object_actions() {
    let t = T::new();
    let line = format!(
        "sort --port 'in={}' --port 'out={}'",
        t.uri("bkt/a"),
        t.uri("bkt/b")
    );
    let (out, _, code) = t.run(&["explain", &line]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("s3.get (Read) host s3://bkt/a"), "{out}");
    assert!(out.contains("s3.put (Write) host s3://bkt/b"), "{out}");
}

#[test]
fn an_interrupted_upload_is_aborted_not_committed() {
    let t = T::new();
    let mut child = Command::new(GVNIX)
        .args(["yes", "--port", &format!("out={}", t.uri("bkt/cut"))])
        .current_dir(t.d.path())
        .env("GVNIX_HOME", t.d.path().join("home"))
        .spawn()
        .unwrap();
    // wait until a multipart upload exists (the fake logs a request before it answers:
    // an interrupt while the client waits for the upload id is a different case), then
    // interrupt as a terminal would
    let started = std::time::Instant::now();
    while t.s3.with(|s| s.uploads.is_empty()) {
        assert!(started.elapsed().as_secs() < 30, "no upload started");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let ok = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(ok.success());
    let st = child.wait().unwrap();
    assert_eq!(st.code(), Some(130));
    assert_eq!(
        t.s3.object("bkt", "cut"),
        None,
        "a cut-short object was committed"
    );
    t.s3.with(|s| {
        assert!(
            s.uploads.is_empty(),
            "an upload was left open: {:#?}",
            s.log
        );
        assert_eq!(s.aborted.len(), 1, "{:#?}", s.log);
    });
}

#[test]
fn a_private_ca_given_per_endpoint_is_trusted() {
    let t = T::new();
    let tls = FakeS3::start_tls().unwrap();
    std::fs::write(t.d.path().join("ca.pem"), fake::TEST_CA).unwrap();
    let uri = |k: &str, ca: bool| {
        format!(
            "s3://bkt/{k}?endpoint={}&cred=s3t{}",
            tls.https_endpoint(),
            if ca { "&ca=ca.pem" } else { "" }
        )
    };
    let (out, err, code) = t.run(&["seq", "2", "--port", &format!("out={}", uri("n", true))]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    assert_eq!(tls.object("bkt", "n").unwrap(), b"1\n2\n");
    let (out, err, code) = t.run(&["cat", "--port", &format!("in={}", uri("n", true))]);
    assert_eq!((out.as_str(), err.as_str(), code), ("1\n2\n", "", 0));
    // without it, the system's roots do not know the CA
    let (_, err, code) = t.run(&["cat", "--port", &format!("in={}", uri("n", false))]);
    assert!(
        err.starts_with("cat: s3://bkt/n: invalid peer certificate: UnknownIssuer"),
        "{err}"
    );
    assert_eq!(code, 1);
    // the file is read under policy, as explain shows
    let (out, _, _) = t.run(&["explain", &format!("cat --port 'in={}'", uri("n", true))]);
    let want = format!("s3.ca.read (Read) {}", t.d.path().join("ca.pem").display());
    assert!(out.contains(&want), "{out}");
}

/// A result from half an input never takes the place of an object that is there.
#[test]
fn a_broken_input_leaves_the_old_result() {
    let t = T::new();
    let gz = format!("out={}", t.uri("bkt/a.gz"));
    t.run(&["seq", "--format={\"n\":%g}", "9000", "--port", &gz]);
    let whole = t.s3.object("bkt", "a.gz").unwrap();
    t.s3.put_object("bkt", "a.gz", &whole[..whole.len() - 2000]);
    t.s3.put_object("bkt", "bad", b"{\"n\":1}\n{\n");
    let to = format!("out={}", t.uri("bkt/o"));
    let bad = format!("in={}", t.uri("bkt/bad"));
    let cut = format!("in={}", t.uri("bkt/a.gz"));
    for args in [
        &["from", "jsonl", "--port", &cut, "--port", &cut][..],
        &["from", "jsonl", "--port", &cut],
        &["from", "jsonl", "--port", &bad],
        &["cat", "--port", &cut],
        &[
            "cat",
            "--port",
            &cut,
            "--sql",
            "SELECT line WHERE lineno > 2",
        ],
        // the last command of a pipeline, too, which has no other error
        &["from", "jsonl", "--port", &cut, "__p__", "sort", "-r"],
    ] {
        t.s3.put_object("bkt", "o", b"old");
        let (_, err, code) = t.run(&[args, &["--port", &to]].concat());
        assert!(code == 1 && !err.is_empty(), "{args:?}");
        assert!(t.s3.object("bkt", "o").unwrap() == b"old", "{args:?}");
    }
}

/// `*` in a key: every object that fits, in the order of the keys, over several pages.
#[test]
fn a_star_stands_for_all_objects_that_fit() {
    let t = T::new();
    // more than stay open at once, and more records than are looked at first
    for i in 0..20 {
        let text: String = (0..150)
            .map(|n| format!("{{\"i\":{i},\"n\":{n}}}\n"))
            .collect();
        t.s3.put_object("bkt", &format!("l/{i:02}.jsonl"), text.as_bytes());
    }
    t.s3.put_object("bkt", "l/deep/x.jsonl", b"{\"i\":99,\"n\":1}\n");
    t.s3.put_object("bkt", "l/00.jsonl.tmp", b"no record\n");
    let all = format!("in={}", t.uri("bkt/l/*.jsonl"));
    let q = "SELECT count(*) AS n, min(i) AS a, max(i) AS b, count(DISTINCT source) AS s";
    let (out, err, code) = t.run(&["from", "jsonl", "--port", &all, "--sql", q]);
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        ("{\"n\":3000,\"a\":0,\"b\":19,\"s\":20}\n", "", 0)
    );
    let (out, _, _) = t.run(&[
        "from",
        "jsonl",
        "--port",
        &all,
        "--sql",
        "SELECT DISTINCT i",
    ]);
    let want: String = (0..20).map(|i| format!("{{\"i\":{i}}}\n")).collect();
    assert_eq!(out, want);
    // text, and deeper folders with two stars
    let deep = format!("in={}", t.uri("bkt/l/**.jsonl"));
    assert_eq!(t.run(&["wc", "-l", "--port", &deep]).0, "3001\n");

    let none = format!("in={}", t.uri("bkt/l/*.csv"));
    let (_, err, code) = t.run(&["from", "jsonl", "--port", &none]);
    assert_eq!(err, "from: s3://bkt/l/*.csv: nothing fits\n");
    assert_eq!(code, 1);
    let some = format!("{none}&on_error=skip");
    let (_, err, code) = t.run(&["wc", "-l", "--port", &some, "--port", &deep]);
    assert!(code == 1 && err.contains("nothing fits (skipped)"), "{err}");
    let (_, err, code) = t.run(&["sha256sum", "--port", &all]);
    assert!(code == 2 && err.contains("one input"), "{err}");
    let to = format!("out={}", t.uri("bkt/o*"));
    let (_, err, code) = t.run(&["seq", "2", "--port", &to]);
    assert!(code == 2 && err.contains("* is for --port in="), "{err}");
}

/// The policy is asked for every object that is found, not for the pattern only.
#[test]
fn objects_that_are_found_are_audited() {
    let t = T::new();
    t.s3.put_object("bkt", "l/a", b"1\n");
    t.s3.put_object("bkt", "l/b", b"2\n");
    let log = t.d.path().join("audit.log");
    let rules = t.d.path().join("home/policies");
    std::fs::create_dir_all(&rules).unwrap();
    std::fs::write(
        rules.join("t.policy.json"),
        format!("{{\"version\":1,\"audit\":{{\"file\":{log:?}}}}}"),
    )
    .unwrap();
    for (p, m) in [("", 0o755), ("t.policy.json", 0o644)] {
        let p = rules.join(p);
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    }
    let home = t.d.path().join("home");
    std::fs::set_permissions(home, std::fs::Permissions::from_mode(0o755)).unwrap();
    let all = format!("in={}", t.uri("bkt/l/*"));
    let got = t.run(&["cat", "--port", &all]);
    assert_eq!(got, ("1\n2\n".into(), String::new(), 0));
    let log = std::fs::read_to_string(&log).unwrap();
    for k in ["s3://bkt/l/*", "s3://bkt/l/a", "s3://bkt/l/b"] {
        assert!(log.contains(k), "{k}: {log}");
    }
}
