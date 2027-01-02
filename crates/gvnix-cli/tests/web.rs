//! `--port in=http://…` (02 §7.1.5) against a small server on this computer.
#![cfg(unix)]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::{Arc, Mutex};

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

#[derive(Clone, Default)]
struct Page {
    body: Vec<u8>,
    headers: Vec<String>,
    /// The first connections end after this many bytes.
    cut: Option<(usize, usize)>,
    status: Option<&'static str>,
    /// `range` is not known here.
    no_range: bool,
}

type Seen = Arc<Mutex<Vec<(String, BTreeMap<String, String>)>>>;

struct Web {
    base: String,
    pages: Arc<Mutex<BTreeMap<String, Page>>>,
    seen: Seen,
}

fn page(body: &[u8]) -> Page {
    Page {
        body: body.to_vec(),
        ..Page::default()
    }
}

impl Web {
    fn start() -> Web {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let pages: Arc<Mutex<BTreeMap<String, Page>>> = Arc::default();
        let seen = Seen::default();
        let (p, s) = (pages.clone(), seen.clone());
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (p, s) = (p.clone(), s.clone());
                std::thread::spawn(move || answer(c, &p, &s));
            }
        });
        Web { base, pages, seen }
    }

    fn put(&self, path: &str, p: Page) -> String {
        self.pages.lock().unwrap().insert(path.into(), p);
        format!("{}{path}", self.base)
    }

    fn requests(&self, path: &str) -> Vec<BTreeMap<String, String>> {
        let all = self.seen.lock().unwrap();
        let of = all.iter().filter(|(p, _)| p == path);
        of.map(|(_, h)| h.clone()).collect()
    }
}

fn answer(mut c: std::net::TcpStream, pages: &Mutex<BTreeMap<String, Page>>, seen: &Seen) {
    let mut r = BufReader::new(c.try_clone().unwrap());
    let mut line = String::new();
    let _ = r.read_line(&mut line);
    let path = line.split(' ').nth(1).unwrap_or("").to_string();
    let mut h = BTreeMap::new();
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).unwrap_or(0) == 0 || l.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            h.insert(k.to_ascii_lowercase(), v.trim().to_string());
        }
    }
    seen.lock().unwrap().push((path.clone(), h.clone()));
    let (p, cut) = {
        let mut all = pages.lock().unwrap();
        let Some(p) = all.get_mut(&path) else {
            let _ = c.write_all(b"HTTP/1.1 404 No\r\ncontent-length: 2\r\n\r\nno");
            return;
        };
        let cut = match &mut p.cut {
            Some((n, left)) if *left > 0 => {
                *left -= 1;
                Some(*n)
            }
            _ => None,
        };
        (p.clone(), cut)
    };
    let from: usize = h
        .get("range")
        .filter(|_| !p.no_range)
        .and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse().ok())
        .unwrap_or(0);
    let body = &p.body[from..];
    let status = match (p.status, from) {
        (Some(s), _) => s,
        (None, 0) => "200 OK",
        _ => "206 Partial Content",
    };
    let mut head = format!("HTTP/1.1 {status}\r\n");
    for l in &p.headers {
        head.push_str(&format!("{l}\r\n"));
    }
    if from > 0 {
        let n = p.body.len();
        head.push_str(&format!("content-range: bytes {from}-{}/{n}\r\n", n - 1));
    }
    let chunked = p.headers.iter().any(|l| l.contains("chunked"));
    if !chunked {
        head.push_str(&format!("content-length: {}\r\n", body.len()));
    }
    let _ = c.write_all(format!("{head}\r\n").as_bytes());
    let _ = c.write_all(&body[..cut.unwrap_or(body.len()).min(body.len())]);
}

struct T {
    d: tempfile::TempDir,
    w: Web,
}

impl T {
    fn new() -> T {
        let d = tempfile::tempdir().unwrap();
        let creds = d.path().join("home/creds");
        std::fs::create_dir_all(&creds).unwrap();
        std::fs::set_permissions(&creds, std::fs::Permissions::from_mode(0o700)).unwrap();
        for (n, y) in [
            ("web", "username: me\npassword: \"CANARY-pw\"\n"),
            ("tok", "token: \"CANARY-tok\"\nhosts: [127.0.0.1]\n"),
            ("far", "token: \"CANARY-far\"\nhosts: [other.test]\n"),
        ] {
            let f = creds.join(format!("{n}.yml"));
            std::fs::write(&f, y).unwrap();
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        T { d, w: Web::start() }
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(GVNIX);
        c.args(args)
            .current_dir(self.d.path())
            .env("GVNIX_HOME", self.d.path().join("home"))
            .env(
                "GVNIX_TEST_RESOLVE",
                "other.test=127.0.0.1;localhost=127.0.0.1",
            )
            .env_remove("GVNIX_PROFILE");
        c
    }

    fn run(&self, args: &[&str]) -> (String, String, i32) {
        out(&mut self.cmd(args))
    }
}

fn out(c: &mut Command) -> (String, String, i32) {
    let o = c.output().unwrap();
    let (out, err) = (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    );
    assert!(
        !err.contains("CANARY") && !out.contains("CANARY"),
        "{out}{err}"
    );
    (out, err, o.status.code().unwrap_or(-1))
}

fn records(n: usize) -> Vec<u8> {
    (0..n)
        .flat_map(|i| format!("{{\"n\":{i},\"text\":\"some words {i}\"}}\n").into_bytes())
        .collect()
}

#[test]
fn a_page_is_an_input_packed_or_not_and_beside_others() {
    let t = T::new();
    std::fs::write(t.d.path().join("a.jsonl"), "{\"n\":7}\n{\"n\":8}\n").unwrap();
    let (_, err, code) = t.run(&["gzip", "-k", "a.jsonl"]);
    assert_eq!((err.as_str(), code), ("", 0));
    let gz = std::fs::read(t.d.path().join("a.jsonl.gz")).unwrap();
    let u = t.w.put("/a.jsonl.gz?day=3&key=CANARY", page(&gz));
    let (o, e, c) = t.run(&["cat", "--port", &format!("in={u}")]);
    assert_eq!(
        (o.as_str(), e.as_str(), c),
        ("{\"n\":7}\n{\"n\":8}\n", "", 0)
    );
    // in chunks, without a length
    let mut p = page(b"8\r\n{\"n\":1}\n\r\n0\r\n\r\n");
    p.headers.push("transfer-encoding: chunked".into());
    let v = t.w.put("/chunks", p);
    let q = [
        "--sql",
        "SELECT source, sum(n) AS s GROUP BY source ORDER BY source",
    ];
    let (w, v) = (format!("in={u}#order=any"), format!("in={v}"));
    let ports = [
        "from",
        "jsonl",
        "--port",
        &w,
        "--port",
        &v,
        "--port",
        "in=file:a.jsonl",
    ];
    let (o, e, c) = t.run(&[&ports[..], &q[..]].concat());
    let b = &t.w.base;
    let want = format!(
        "{{\"source\":\"a.jsonl\",\"s\":15}}\n{{\"source\":\"{b}/a.jsonl.gz?…\",\"s\":15}}\n\
         {{\"source\":\"{b}/chunks\",\"s\":1}}\n"
    );
    assert_eq!((o, e.as_str(), c), (want, "", 0));
    let h = &t.w.requests("/chunks")[0];
    assert_eq!(h["accept-encoding"], "identity");
    assert!(!h.contains_key("authorization") && !h.contains_key("range"));
}

#[test]
fn a_page_that_is_not_there() {
    let t = T::new();
    t.w.put("/ok", page(b"{\"n\":1}\n"));
    let (no, ok) = (format!("in={}/no", t.w.base), format!("in={}/ok", t.w.base));
    let (o, e, c) = t.run(&["from", "jsonl", "--port", &ok, "--port", &no]);
    assert_eq!((o.as_str(), c), ("", 1));
    assert!(e.contains("/no: not found (status 404)"), "{e}");
    let skip = format!("{no}#on_error=skip");
    let (o, e, c) = t.run(&["from", "jsonl", "--port", &ok, "--port", &skip]);
    assert_eq!((o.as_str(), c), ("{\"n\":1}\n", 1));
    assert!(e.contains("(skipped)"), "{e}");
    let mut p = page(b"x");
    p.status = Some("503 Busy");
    let u = t.w.put("/busy", p);
    let (_, e, c) = t.run(&["cat", "--port", &format!("in={u}")]);
    assert!(
        c == 1 && e.contains("the server failed (status 503)"),
        "{e}"
    );
    assert_eq!(t.w.requests("/busy").len(), 3, "tried again");
}

#[test]
fn a_lost_connection_is_taken_up_again_only_in_the_same_file() {
    let t = T::new();
    let data = records(20_000);
    let sum = "SELECT count(*) AS n, sum(n) AS s";
    let want = "{\"n\":20000,\"s\":199990000}\n";
    let with = |path: &str, tag: &[&str], no_range: bool| {
        let mut p = page(&data);
        p.headers = tag.iter().map(ToString::to_string).collect();
        p.cut = Some((100_000, 2));
        p.no_range = no_range;
        format!("in={}", t.w.put(path, p))
    };
    for (path, tag) in [
        ("/etag", "etag: \"v1\""),
        ("/date", "last-modified: Fri, 01 Jan 2027 00:00:00 GMT"),
    ] {
        let (o, e, c) = t.run(&[
            "from",
            "jsonl",
            "--port",
            &with(path, &[tag], false),
            "--sql",
            sum,
        ]);
        assert_eq!((o.as_str(), e.as_str(), c), (want, "", 0));
        let r = t.w.requests(path);
        assert_eq!(r.len(), 3);
        assert_eq!(r[1]["range"], "bytes=100000-");
        assert_eq!(r[2]["range"], "bytes=200000-");
        assert!(tag.ends_with(&r[1]["if-range"]));
    }
    for (path, tags, no_range, why) in [
        (
            "/none",
            &[][..],
            false,
            "does not say whether it is still the same file",
        ),
        (
            "/weak",
            &["etag: W/\"v1\""][..],
            false,
            "does not say whether",
        ),
        ("/whole", &["etag: \"v1\""][..], true, "the file changed"),
    ] {
        let p = with(path, tags, no_range);
        let (o, e, c) = t.run(&["from", "jsonl", "--port", &p, "--sql", sum]);
        assert!(
            c == 1 && e.contains(why) && e.contains("after 100000 bytes"),
            "{path}: {e}"
        );
        assert!(!o.contains("20000"), "{o}");
    }
}

#[test]
fn a_login_goes_to_its_own_server_only() {
    let t = T::new();
    t.w.put("/data", page(b"ok\n"));
    let port = t.w.base.rsplit(':').next().unwrap();
    let to = |path: &str, location: String| {
        let mut p = page(b"");
        p.status = Some("302 Found");
        p.headers = vec![format!("location: {location}")];
        t.w.put(path, p)
    };
    let u = to("/here", "/data".into());
    let (o, e, c) = t.run(&["cat", "--port", &format!("in={u}#cred=web")]);
    assert_eq!((o.as_str(), e.as_str(), c), ("ok\n", "", 0));
    // "me:CANARY-pw"
    let basic = "Basic bWU6Q0FOQVJZLXB3";
    assert_eq!(t.w.requests("/data")[0]["authorization"], basic);
    let u = to("/away", format!("http://other.test:{port}/data"));
    let (o, _, c) = t.run(&["cat", "--port", &format!("in={u}#cred=tok")]);
    assert_eq!((o.as_str(), c), ("ok\n", 0));
    assert_eq!(
        t.w.requests("/away")[0]["authorization"],
        "Bearer CANARY-tok"
    );
    assert!(!t.w.requests("/data")[1].contains_key("authorization"));
    // a secret for another server, and a server that is not this computer
    let n = t.w.requests("/data").len();
    let (_, e, c) = t.run(&["cat", "--port", &format!("in={}/data#cred=far", t.w.base)]);
    assert!(c != 0 && e.contains("bound to other.test"), "{e}");
    let far = format!("in=http://other.test:{port}/data#cred=far");
    let (_, e, c) = t.run(&["cat", "--port", &far]);
    assert!(c == 2 && e.contains("in the clear"), "{e}");
    assert_eq!(t.w.requests("/data").len(), n, "nothing was sent");
    let u = to("/round", "/round".into());
    let (_, e, c) = t.run(&["cat", "--port", &format!("in={u}")]);
    assert!(c == 1 && e.contains("more than 10 redirects"), "{e}");
}

#[test]
fn the_policy_holds_for_a_redirect_and_the_log_has_no_query() {
    let t = T::new();
    t.w.put("/data", page(b"ok\n"));
    let mut p = page(b"");
    p.status = Some("302 Found");
    p.headers = vec![format!("location: {}/data?sig=CANARY", t.w.base)];
    let u = t.w.put("/go?k=CANARY", p);
    t.w.put("/data?sig=CANARY", page(b"ok\n"));
    let dir = t.d.path().join("home/policies");
    std::fs::create_dir(&dir).unwrap();
    let log = t.d.path().join("audit.log");
    let f = dir.join("t.policy.json");
    std::fs::write(
        &f,
        format!("{{\"version\":1,\"audit\":{{\"file\":{log:?}}}}}"),
    )
    .unwrap();
    for (p, m) in [
        (&dir, 0o755),
        (&f, 0o644),
        (&t.d.path().join("home"), 0o755),
    ] {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    }
    let port = format!("in={u}");
    let (o, e, c) = t.run(&["cat", "--port", &port]);
    assert_eq!((o.as_str(), e.as_str(), c), ("ok\n", "", 0));
    let log = std::fs::read_to_string(&log).unwrap();
    for w in ["http.get", "/go?…", "/data?…", "net.connect"] {
        assert!(log.contains(w), "{w}: {log}");
    }
    assert!(!log.contains("CANARY"), "{log}");
    // an address the policy does not allow, reached from one it does
    let mut c = t.cmd(&["cat", "--port", &port]);
    let (_, e, c) = out(c.env("GVNIX_TEST_POLICY", "deny-net:loopback"));
    assert!(c != 0 && e.contains("loopback"), "{e}");
}

#[test]
fn profiles_and_mistakes() {
    let t = T::new();
    t.w.put("/p?d=1", page(b"{\"n\":1}\n"));
    let dir = t.d.path().join("home/ports/http");
    std::fs::create_dir_all(&dir).unwrap();
    let prof = |text: String| std::fs::write(dir.join("p.yml"), text).unwrap();
    let head = "kind: http\nversion: 1\n";
    prof(format!(
        "{head}url: \"{}/p?d=1\"\ncredential: \"@cred:web\"\n",
        t.w.base
    ));
    let (o, e, c) = t.run(&["from", "jsonl", "--port", "in=@http/p?order=any"]);
    assert_eq!((o.as_str(), e.as_str(), c), ("{\"n\":1}\n", "", 0));
    assert!(t.w.requests("/p?d=1")[0].contains_key("authorization"));
    for (y, want) in [
        ("url: https://h/x#cred=a\n", "nothing after a #"),
        ("url: h/x\n", "needs 'url:"),
        (
            "url: https://h/x\ntoken: CANARY\n",
            "does not belong in a port profile",
        ),
        ("url: https://me:CANARY@h/x\n", "a login in the address"),
    ] {
        prof(format!("{head}{y}"));
        let (_, e, c) = t.run(&["cat", "--port", "in=@http/p"]);
        assert!(c == 2 && e.contains(want), "{y}: {e}");
    }
    let (_, e, c) = t.run(&["seq", "2", "--port", "out=https://h/x?k=CANARY"]);
    assert!(
        c == 2 && e.contains("a web address is for --port in="),
        "{e}"
    );
    let (_, e, c) = t.run(&["cat", "--port", "in=https://h/x?k=CANARY&cred=web"]);
    assert!(c == 2 && e.contains("come after a #"), "{e}");
    // nowhere else is the query shown either
    let u = "in=https://h/x?k=CANARY";
    let (o, e, c) = t.run(&["explain", "from", "jsonl", "--port", u]);
    assert!(c == 0 && o.contains("https://h/x?…"), "{o}{e}");
    let (o, _, c) = t.run(&["ports", "new", "http/fresh"]);
    assert_eq!(c, 0, "{o}");
}
