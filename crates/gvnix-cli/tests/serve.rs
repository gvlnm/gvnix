//! `gvnix serve` (docs/ideas/web-local.md, "The 0.1 playground"): the server started for real
//! on an ephemeral loopback port, spoken to over plain TCP.
//!
//! On Windows these are built with `--features desktop` and run on another computer, so the
//! program is the one in `GVNIX_TEST_EXE`.
#![cfg(any(target_os = "linux", all(windows, feature = "desktop")))]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

fn gvnix() -> Command {
    let exe = std::env::var_os("GVNIX_TEST_EXE");
    Command::new(exe.unwrap_or_else(|| env!("CARGO_BIN_EXE_gvnix").into()))
}

/// Whether the test runs as administrator, in the words of Windows' own `whoami`.
fn administrator() -> bool {
    static A: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(windows)
        && *A.get_or_init(|| {
            let o = Command::new("whoami").arg("/groups").output().unwrap();
            let o = String::from_utf8_lossy(&o.stdout).into_owned();
            o.contains("S-1-16-12288") || o.contains("S-1-16-16384")
        })
}

/// The server; an ordinary user must need no permission.
fn serve(args: &[&str]) -> Command {
    let mut c = gvnix();
    c.arg("serve").args(args);
    if administrator() {
        c.arg("--allow-root");
    }
    c
}

struct Server {
    child: Child,
    port: u16,
    token: String,
    _dir: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start() -> Server {
    start_with(&[], None)
}

/// With more in the environment, and a config.yml.
fn start_with(env: &[(&str, &str)], config: Option<&str>) -> Server {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("home/docs")).unwrap();
    std::fs::write(d.path().join("home/docs/a.txt"), "hello TODO\n").unwrap();
    std::fs::write(d.path().join("home/keep"), "keep\n").unwrap();
    if let Some(c) = config {
        std::fs::create_dir(d.path().join("gv")).unwrap();
        std::fs::write(d.path().join("gv/config.yml"), c).unwrap();
    }
    let mut child = serve(&["--address", "127.0.0.1:0"])
        .env("HOME", d.path().join("home"))
        .env("GVNIX_HOME", d.path().join("gv"))
        .env_remove("GVNIX_RESTRICT_POLICY")
        .env_remove("XDG_DATA_HOME")
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    // gvnix serve: open http://127.0.0.1:PORT/#token=HEX
    let url = line.trim().rsplit(' ').next().unwrap().to_string();
    let rest = url.strip_prefix("http://127.0.0.1:").expect(&line);
    let (port, token) = rest.split_once("/#token=").unwrap();
    Server {
        child,
        port: port.parse().unwrap(),
        token: token.to_string(),
        _dir: d,
    }
}

impl Server {
    /// One request; (status, body). `auth`: send the token.
    fn req(&self, method: &str, path: &str, body: &str, auth: bool, extra: &str) -> (u16, String) {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let a = if auth {
            format!("Authorization: Bearer {}\r\n", self.token)
        } else {
            String::new()
        };
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{a}{extra}Content-Length: {}\r\n\r\n{body}",
            self.port,
            body.len()
        )
        .unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).unwrap();
        let out = String::from_utf8_lossy(&out).into_owned();
        let status = out[9..12].parse().unwrap();
        let body = out
            .split_once("\r\n\r\n")
            .map(|x| x.1)
            .unwrap_or("")
            .to_string();
        (status, body)
    }
}

/// The body of a chunked response, joined.
fn dechunk(b: &str) -> String {
    let mut out = String::new();
    let mut rest = b;
    while let Some((len, after)) = rest.split_once("\r\n") {
        let n = usize::from_str_radix(len.trim(), 16).unwrap_or(0);
        if n == 0 {
            break;
        }
        out.push_str(&after[..n]);
        rest = &after[n + 2..];
    }
    out
}

#[test]
fn the_playground_serves_read_only_commands_to_the_token_holder() {
    let s = start();
    // no token, a wrong one, another site's Host or Origin: refused
    assert_eq!(s.req("GET", "/api/tree", "", false, "").0, 401);
    let (code, body) = s.req("GET", "/api/info", "", false, "");
    assert_eq!((code, body.as_str()), (200, r#"{"mode":"token"}"#));
    let mut s2 = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    write!(
        s2,
        "GET /api/tree HTTP/1.1\r\nHost: evil.example:{}\r\nAuthorization: Bearer {}\r\n\r\n",
        s.port, s.token
    )
    .unwrap();
    let mut o = String::new();
    s2.read_to_string(&mut o).unwrap();
    assert!(o.starts_with("HTTP/1.1 421"), "{o}");
    assert_eq!(
        s.req(
            "POST",
            "/api/run",
            "{}",
            true,
            "Origin: http://evil.example\r\n"
        )
        .0,
        403
    );

    // the tree has the built-in snippets
    let (code, tree) = s.req("GET", "/api/tree", "", true, "");
    assert_eq!(code, 200, "{tree}");
    assert!(tree.contains("system:files.biggest"), "{tree}");

    // a snippet runs and streams rows; the values are checked
    let (code, body) = s.req(
        "POST",
        "/api/run",
        r#"{"key":"system:text.search-in-files","values":{"pattern":"TODO","path":"~/docs"}}"#,
        true,
        "",
    );
    let events = dechunk(&body);
    assert_eq!(code, 200, "{body}");
    assert!(events.contains("hello TODO"), "{events}");
    assert!(
        events.contains(r#""type":"end""#) && events.contains(r#""code":0"#),
        "{events}"
    );
    let (code, body) = s.req(
        "POST",
        "/api/run",
        r#"{"key":"system:files.biggest","values":{"limit":"5 OR 1"}}"#,
        true,
        "",
    );
    assert_eq!(code, 400, "{body}");

    // nothing changes: an Effect applet is refused, a reading applet's writes too
    let (code, body) = s.req("POST", "/api/run", r#"{"argv":["rm","keep"]}"#, true, "");
    assert_eq!(code, 400, "{body}");
    let (_, body) = s.req(
        "POST",
        "/api/run",
        r#"{"argv":["find",".","-name","keep","-delete"]}"#,
        true,
        "",
    );
    let events = dechunk(&body);
    assert!(events.contains("permission denied by policy"), "{events}");
    assert!(s._dir.path().join("home/keep").exists());
}

/// The page's icons need each file's kind: it comes beside the rows, which stay as the command
/// typed gives them.
#[test]
fn the_kinds_of_files_come_beside_the_rows() {
    let s = start();
    let home = s._dir.path().join("home");
    std::fs::create_dir_all(home.join("k/photos.zip")).unwrap();
    let run = |argv: serde_json::Value| -> Vec<serde_json::Value> {
        let body = serde_json::json!({ "argv": argv }).to_string();
        let (code, b) = s.req("POST", "/api/run", &body, true, "");
        assert_eq!(code, 200, "{b}");
        let lines: Vec<serde_json::Value> = dechunk(&b)
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines[0]["argv"], argv, "the command as it was typed");
        lines
    };
    let rows = |v: &[serde_json::Value]| v.iter().find(|e| e["type"] == "rows").unwrap().clone();
    let r = rows(&run(serde_json::json!(["find", "k", "-name", "*.zip"])));
    assert_eq!(
        r["rows"],
        serde_json::json!([{"path": "k/photos.zip", "name": "photos.zip"}])
    );
    assert_eq!(r["kinds"], serde_json::json!(["dir"]));
    let r = rows(&run(serde_json::json!(["ls", "k"])));
    assert_eq!(r["rows"][0].get("kind"), None, "{r}");
    assert_eq!(r["kinds"], serde_json::json!(["dir"]));
    let own = ["find", "k", "-name", "*.zip", "--select", "path"];
    let r = rows(&run(serde_json::json!(own)));
    assert_eq!(r["rows"], serde_json::json!([{"path": "k/photos.zip"}]));
    assert_eq!(r.get("kinds"), None, "{r}");
}

/// File indexes made on the page (owner 2026-12-28): what `locate` searches, in the user's own
/// place, and still nothing else is written.
#[test]
fn a_file_index_is_made_searched_updated_and_deleted() {
    let s = start();
    let home = s._dir.path().join("home");
    let post = |body: serde_json::Value| {
        let (code, b) = s.req("POST", "/api/run", &body.to_string(), true, "");
        (code, if code == 200 { dechunk(&b) } else { b })
    };
    let find =
        |v: serde_json::Value| post(serde_json::json!({"key": "system:locate.name", "values": v}));
    let (code, b) = find(serde_json::json!({"pattern": "needle"}));
    assert!(code == 400 && b.contains("no file index yet"), "{b}");

    std::fs::create_dir_all(home.join("a b")).unwrap();
    std::fs::write(home.join("a b/needle-1"), "x").unwrap();
    let index = |name: &str, replace: bool| serde_json::json!({"index": {"folder": "~/a b", "name": name, "description": "my \"things\"", "replace": replace}});
    let (code, b) = post(index("things", false));
    assert!(code == 200 && b.contains(r#""code":0"#), "{b}");
    assert!(b.contains(r#""kind":"file""#), "{b}");
    assert!(s._dir.path().join("gv/locate/things.sqlite").is_file());
    let list = || {
        let b = s.req("GET", "/api/indexes", "", true, "").1;
        serde_json::from_str::<serde_json::Value>(&b).unwrap()["indexes"].clone()
    };
    let l = list();
    assert_eq!(l[0]["name"], "things");
    assert_eq!(l[0]["description"], "my \"things\"");
    assert_eq!(l[0]["rows"], 1);
    assert!(l[0]["folder"].as_str().unwrap().ends_with("a b"), "{l}");

    // chosen, or the newest
    for v in [
        serde_json::json!({"pattern": "needle"}),
        serde_json::json!({"pattern": "needle", "index": "things"}),
    ] {
        let (_, b) = find(v);
        assert!(b.contains(r#""code":0"#), "{b}");
        // the path as any program takes it
        let file = std::fs::canonicalize(home.join("a b/needle-1")).unwrap();
        let file = file.to_str().unwrap().trim_start_matches(r"\\?\");
        assert!(
            b.contains(&serde_json::json!(file).to_string()),
            "{file}: {b}"
        );
    }
    assert_eq!(
        find(serde_json::json!({"pattern": "x", "index": "../things"})).0,
        400
    );
    assert_eq!(
        find(serde_json::json!({"pattern": "x", "index": "other"})).0,
        400
    );

    // updated only when it is said; two of them are compared as snapshots are
    std::fs::write(home.join("a b/needle-2"), "x").unwrap();
    assert_eq!(post(index("things", false)).0, 409);
    assert!(post(index("later", false)).1.contains(r#""code":0"#));
    let (_, b) = post(serde_json::json!({"stored": "u:locate/later", "older": "u:locate/things"}));
    assert!(b.contains("needle-2") && !b.contains("needle-1"), "{b}");
    assert!(post(index("things", true)).1.contains(r#""code":0"#));
    let (_, b) = find(serde_json::json!({"pattern": "needle-2", "index": "things"}));
    assert!(b.contains("needle-2"), "{b}");

    // a typed one, a path for a name, and a folder that is not there
    let (code, b) = post(serde_json::json!({"argv": ["updatedb", "-U", "/", "-o", "x"]}));
    assert!(code == 400 && b.contains("File indexes"), "{b}");
    for n in ["../x", "", "2026-W01"] {
        assert_eq!(post(index(n, false)).0, 400, "{n}");
    }
    let none = serde_json::json!({"index": {"folder": "~/none", "name": "n"}});
    assert_eq!(post(none).0, 400);

    let del = |n: &str| {
        s.req("DELETE", &format!("/api/indexes?name={n}"), "", true, "")
            .0
    };
    assert_eq!(
        (del("things"), del("things"), del("../later")),
        (200, 404, 404)
    );
    assert_eq!(s.req("GET", "/api/indexes", "", false, "").0, 401);
    assert_eq!(list().as_array().map(Vec::len), Some(1));

    // both are in the page's own log, with their category
    let b = s.req("GET", "/api/activity", "", true, "").1;
    let a: serde_json::Value = serde_json::from_str(&b).unwrap();
    assert_eq!(a["deleted"].as_array().map(Vec::len), Some(1), "{a}");
    assert_eq!(a["deleted"][0]["path"], "things");
    assert_eq!(a["deleted"][0]["category"], "locate");
    assert!(a["runs"].as_array().is_some_and(|v| v.len() > 4), "{a}");
    assert_eq!(a["runs"][0]["title"], "Find files by name (fast index)");
    assert_eq!(a["runs"][0]["category"], "locate");
    assert!(!b.contains("needle"), "typed values are not kept: {b}");
    assert_eq!(s.req("GET", "/api/activity", "", false, "").0, 401);
}

/// Snapshots on the page (owner 2026-12-28): saved under a name, offered, compared; and still
/// nothing else is written.
#[test]
fn a_snapshot_is_saved_offered_and_compared() {
    let s = start();
    let home = s._dir.path().join("home");
    let post = |path: &str, body: &str| {
        let (code, b) = s.req("POST", path, body, true, "");
        (
            code,
            if path == "/api/run" && code == 200 {
                dechunk(&b)
            } else {
                b
            },
        )
    };
    let q = r#""key":"system:changes.folder-grew","values":{"path":"~/docs"}"#;
    let (code, b) = post("/api/snapshots", &format!("{{{q}}}"));
    assert!(code == 200 && b.contains(r#""can":true"#), "{b}");
    let (code, b) = post("/api/run", &format!(r#"{{{q},"save":"before it"}}"#));
    assert!(code == 200 && b.contains(r#""code":0"#), "{b}");
    let file = s._dir.path().join("gv/snapshots/du/before-it.sqlite");
    assert!(file.is_file());
    // a second one of that name only when it is said
    assert_eq!(
        post("/api/run", &format!(r#"{{{q},"save":"before it"}}"#)).0,
        409
    );
    let (code, b) = post(
        "/api/run",
        &format!(r#"{{{q},"save":"before it","replace":true}}"#),
    );
    assert!(code == 200 && b.contains(r#""code":0"#), "{b}");
    for bad in ["../x", "s:x", "a/b", ""] {
        let r = post("/api/run", &format!(r#"{{{q},"save":"{bad}"}}"#));
        assert_eq!(r.0, 400, "{bad}: {}", r.1);
    }

    std::fs::create_dir(home.join("docs/new")).unwrap();
    std::fs::write(home.join("docs/new/f"), vec![b'x'; 300_000]).unwrap();
    let (_, b) = post("/api/snapshots", &format!("{{{q}}}"));
    assert!(
        b.contains(r#""name":"u:before-it""#) && b.contains(r#""same":true"#),
        "{b}"
    );
    let (_, b) = post("/api/snapshots", r#"{"argv":["du","/"]}"#);
    assert!(b.contains(r#""same":false"#), "{b}");
    let grew = |b: &str| {
        b.lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .flat_map(|v| v["rows"].as_array().cloned().unwrap_or_default())
            .find(|r| {
                r["path"]
                    .as_str()
                    .is_some_and(|p| std::path::Path::new(p).ends_with("docs/new"))
            })
            .map(|r| (r["change"].clone(), r["grew"].as_i64().unwrap()))
    };
    // the ready question, and any du with "compare": an added folder has its size
    let since = q.replace("~/docs\"", "~/docs\",\"since\":\"u:before-it\"");
    for body in [
        format!("{{{since}}}"),
        r#"{"argv":["du","--sql","LIMIT 0","docs"],"compare":"u:before-it"}"#.to_string(),
    ] {
        let body = body.replace(r#""docs"]"#, &format!("{:?}]", home.join("docs")));
        let (code, b) = post("/api/run", &body);
        assert_eq!(code, 200, "{b}");
        let (change, size) = grew(&b).unwrap_or_else(|| panic!("{b}"));
        assert!(change == "added" && size >= 300_000, "{b}");
    }

    // two stored ones
    post("/api/run", &format!(r#"{{{q},"save":"after"}}"#));
    let (_, b) = post(
        "/api/run",
        r#"{"stored":"u:du/after","older":"u:du/before-it"}"#,
    );
    assert!(grew(&b).is_some_and(|(_, n)| n >= 300_000), "{b}");
    let (_, b) = post("/api/run", r#"{"stored":"u:du/after"}"#);
    assert!(
        b.contains(if cfg!(windows) { "\\\\new\"" } else { "/new\"" }) && b.contains(r#""code":0"#),
        "{b}"
    );
    assert_eq!(post("/api/run", r#"{"stored":"/etc/passwd"}"#).0, 400);

    // rename and delete, only what is in the list
    let (code, b) = post(
        "/api/snapshots/rename",
        r#"{"id":"u:du/after","name":"later on"}"#,
    );
    assert_eq!((code, b.as_str()), (200, r#"{"id":"u:du/later-on"}"#));
    assert_eq!(
        post(
            "/api/snapshots/rename",
            r#"{"id":"u:du/later-on","name":"before-it"}"#
        )
        .0,
        409
    );
    let del = |id: &str| {
        s.req("DELETE", &format!("/api/snapshots?id={id}"), "", true, "")
            .0
    };
    assert_eq!(
        (
            del("u:du/later-on"),
            del("u:du/../../x"),
            del("u:du/later-on")
        ),
        (200, 404, 404)
    );
    assert_eq!(s.req("GET", "/api/snapshots", "", false, "").0, 401);

    // a typed --snapshot is refused as before, and a save allows no other write
    let (_, b) = post("/api/run", r#"{"argv":["du","--snapshot","typed"]}"#);
    assert!(b.contains("permission denied by policy"), "{b}");
    let (code, b) = post(
        "/api/run",
        r#"{"argv":["find",".","-name","keep","-fprint","made"],"save":"x"}"#,
    );
    assert!(
        code == 400 || b.contains("permission denied by policy"),
        "{b}"
    );
    assert!(home.join("keep").exists() && !home.join("made").exists());
}

const STARTUP: &str = "AppData/Roaming/Microsoft/Windows/Start Menu/Programs/Startup";

#[test]
fn every_built_in_snippet_loads_and_runs() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("home/docs")).unwrap();
    std::fs::write(d.path().join("home/docs/a.txt"), "hello TODO\n").unwrap();
    // what the defaults name (`tail ~/.bashrc`, `locate report`) and an index of this home
    // only: since 2026-12-13 a run that ends 1 with no rows and a message fails the check
    std::fs::write(d.path().join("home/.bashrc"), "export EDITOR=vi\n").unwrap();
    std::fs::write(d.path().join("home/docs/report-2026.txt"), "Q4\n").unwrap();
    // the folders that the defaults name on Linux, macOS and Windows
    for dir in [
        "Downloads",
        ".cache",
        "Library/Caches",
        "AppData/Local",
        ".gvnix",
        "AppData/Local/gvnix",
        STARTUP,
    ] {
        std::fs::create_dir_all(d.path().join("home").join(dir)).unwrap();
    }
    let st = gvnix()
        .arg("updatedb")
        .arg("-U")
        .arg(d.path().join("home"))
        .env("HOME", d.path().join("home"))
        .env("GVNIX_HOME", d.path().join("gv"))
        .status()
        .unwrap();
    assert!(st.success());
    let o = gvnix()
        .args(["serve", "--check", "--run"])
        .env("HOME", d.path().join("home"))
        .env("GVNIX_HOME", d.path().join("gv"))
        .env_remove("GVNIX_RESTRICT_POLICY")
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "{out}");
    assert!(out.contains(", 0 problem(s)"), "{out}");
}

/// `--require-password` on loopback: the password mode of an off-host server, testable here.
#[test]
fn a_password_gives_a_session_token_and_wrong_ones_are_limited() {
    let d = tempfile::tempdir().unwrap();
    let gv = d.path().join("gv");
    let mut set = gvnix()
        .args(["serve", "--set-password"])
        .env("GVNIX_HOME", &gv)
        .env("HOME", d.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    set.stdin
        .take()
        .unwrap()
        .write_all(b"long-enough-pw\n")
        .unwrap();
    assert!(set.wait().unwrap().success());
    let cfg = std::fs::read_to_string(gv.join("config.yml")).unwrap();
    assert!(
        cfg.contains("password_hash: \"pbkdf2-sha256$") && !cfg.contains("long-enough-pw"),
        "{cfg}"
    );

    let mut child = serve(&["--address", "127.0.0.1:0", "--require-password"])
        .env("GVNIX_HOME", &gv)
        .env("HOME", d.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    // gvnix serve: listening on http://127.0.0.1:PORT/ (sign in with the password)
    let port: u16 = line
        .split("127.0.0.1:")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .and_then(|p| p.parse().ok())
        .unwrap_or_else(|| panic!("{line}"));
    let mut s = Server {
        child,
        port,
        token: String::new(),
        _dir: d,
    };
    assert_eq!(
        s.req("GET", "/api/info", "", false, "").1,
        r#"{"mode":"password"}"#
    );
    assert_eq!(
        s.req("POST", "/api/login", r#"{"password":"nope"}"#, false, "")
            .0,
        401
    );
    let (code, body) = s.req(
        "POST",
        "/api/login",
        r#"{"password":"long-enough-pw"}"#,
        false,
        "",
    );
    assert_eq!(code, 200, "{body}");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    s.token = v["token"].as_str().unwrap().to_string();
    assert_eq!(s.req("GET", "/api/tree", "", true, "").0, 200);
    // after the sign-out the token no longer works
    assert_eq!(s.req("POST", "/api/logout", "", true, "").0, 200);
    assert_eq!(s.req("GET", "/api/tree", "", true, "").0, 401);
    // five wrong passwords a minute, then a wait, even for the right one
    for _ in 0..4 {
        assert_eq!(
            s.req("POST", "/api/login", r#"{"password":"x"}"#, false, "")
                .0,
            401
        );
    }
    assert_eq!(
        s.req(
            "POST",
            "/api/login",
            r#"{"password":"long-enough-pw"}"#,
            false,
            ""
        )
        .0,
        429
    );
}

/// `--https` (and every address off this computer): a self-signed certificate made once in
/// `$GVNIX_HOME/serve/tls`, its fingerprint printed; a client that trusts it gets the page.
#[test]
fn https_with_a_self_signed_certificate() {
    use rustls::pki_types::pem::PemObject as _;
    use rustls::pki_types::{CertificateDer, ServerName};
    let d = tempfile::tempdir().unwrap();
    let gv = d.path().join("gv");
    let start = || {
        let mut child = serve(&["--address", "127.0.0.1:0", "--https"])
            .env("GVNIX_HOME", &gv)
            .env("HOME", d.path())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut text = String::new();
        let mut port = 0u16;
        for _ in 0..6 {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            text.push_str(&line);
            if let Some(r) = line.split("https://127.0.0.1:").nth(1) {
                port = r.split('/').next().unwrap().parse().unwrap();
                break;
            }
        }
        assert!(port != 0, "{text}");
        (child, port, text)
    };
    let (mut child, port, first) = start();
    assert!(first.contains("made a self-signed certificate"), "{first}");
    let cert_pem = gv.join("serve/tls/cert.pem");
    let key = gv.join("serve/tls/key.pem");
    #[cfg(unix)]
    {
        let md = std::fs::metadata(&key).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::mode(&md.permissions());
        assert_eq!(mode & 0o777, 0o600);
    }
    // Windows: the access list is gvnix-sys's test
    assert!(key.is_file());
    let cert = CertificateDer::from_pem_file(&cert_pem).unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert).unwrap();
    #[allow(deprecated)]
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let cfg = std::sync::Arc::new(
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );
    let get = |port: u16| {
        let conn = rustls::ClientConnection::new(
            cfg.clone(),
            ServerName::try_from("127.0.0.1").unwrap().to_owned(),
        )
        .unwrap();
        let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut tls = rustls::StreamOwned::new(conn, tcp);
        write!(
            tls,
            "GET /api/info HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut resp = String::new();
        let _ = tls.read_to_string(&mut resp);
        resp
    };
    let resp = get(port);
    assert!(resp.starts_with("HTTP/1.1 200"), "{resp}");
    assert!(resp.contains(r#"{"mode":"token"}"#), "{resp}");
    // `gvnix curl` refuses a certificate that nobody vouches for, unless told otherwise
    let url = format!("https://127.0.0.1:{port}/api/info");
    let curl = |opts: &[&str]| {
        let exe = std::env::var_os("GVNIX_TEST_EXE");
        let o = Command::new(exe.unwrap_or_else(|| env!("CARGO_BIN_EXE_gvnix").into()))
            .args(["curl", "-sS", "-m", "20"])
            .args(opts)
            .arg(&url)
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (o.status.code(), text(&o.stdout), text(&o.stderr))
    };
    let (code, out, err) = curl(&[]);
    assert_eq!((code, out.as_str()), (Some(60), ""), "{err}");
    for opts in [&["-k"][..], &["--cacert", cert_pem.to_str().unwrap()]] {
        let (code, out, err) = curl(opts);
        assert_eq!(code, Some(0), "{opts:?}: {err}");
        assert!(out.contains("token"), "{opts:?}: {out}");
    }
    // plain HTTP to the HTTPS port gets nothing useful
    let mut plain = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let _ = write!(plain, "GET /api/info HTTP/1.1\r\nHost: x\r\n\r\n");
    let mut junk = Vec::new();
    let _ = plain.read_to_end(&mut junk);
    assert!(!String::from_utf8_lossy(&junk).contains("mode"));
    let _ = child.kill();
    let _ = child.wait();
    // the next start keeps the same certificate (the browser's acceptance stays good)
    let before = std::fs::read(&cert_pem).unwrap();
    let (mut child, port, second) = start();
    assert!(!second.contains("made a self-signed"), "{second}");
    assert_eq!(std::fs::read(&cert_pem).unwrap(), before);
    assert!(get(port).starts_with("HTTP/1.1 200"));
    let _ = child.kill();
    let _ = child.wait();
}

/// The setting for HTTPS counts at once and at the next start, and windows and bookmarks of the
/// old address find the page. Without the page's key nobody changes it.
#[test]
fn https_is_a_setting() {
    let mut s = start();
    let gv = s._dir.path().join("gv");
    let on = r#"{"key":"server.https","value":true}"#;
    assert_eq!(s.req("POST", "/api/settings", on, false, "").0, 401);
    assert_eq!(s.req("POST", "/api/certificate", "{}", false, "").0, 401);
    assert!(!gv.join("serve/tls").exists());
    // the fingerprint is known before the browser asks
    let (code, body) = s.req("POST", "/api/certificate", "{}", true, "");
    assert_eq!(code, 200, "{body}");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let finger = v["fingerprint"].as_str().unwrap().to_string();
    assert_eq!(finger.len(), 95, "{finger}");
    let (_, page) = s.req("GET", "/api/settings", "", true, "");
    assert!(page.contains(r#""https":false"#), "{page}");

    let (code, body) = s.req("POST", "/api/settings", on, true, "");
    assert_eq!(code, 200, "{body}");
    let to = format!("https://127.0.0.1:{}/", s.port);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["goto"], to.as_str());
    let cert = gv.join("serve/tls/cert.pem");
    let curl = |url: &str, key: &str, data: Option<&str>| {
        let exe = std::env::var_os("GVNIX_TEST_EXE");
        let mut c = Command::new(exe.unwrap_or_else(|| env!("CARGO_BIN_EXE_gvnix").into()));
        c.args([
            "curl",
            "-sS",
            "-m",
            "20",
            "--cacert",
            cert.to_str().unwrap(),
        ]);
        c.args([
            "--allow-inline-secrets",
            "-H",
            &format!("Authorization: Bearer {key}"),
        ]);
        if let Some(d) = data {
            c.args(["-d", d]);
        }
        let o = c.arg(url).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let page = curl(&format!("{to}api/settings"), &s.token, None);
    assert!(
        page.contains(&finger) && page.contains(r#""https":true"#),
        "{page}"
    );
    // a second start and the icon learn the new address
    let known = std::fs::read_to_string(gv.join("serve/server.json")).unwrap();
    assert!(known.contains(&to), "{known}");

    // plain HTTP: the page is sent on, and nothing else is answered
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    write!(c, "GET / HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", s.port).unwrap();
    let mut out = String::new();
    c.read_to_string(&mut out).unwrap();
    assert!(out.starts_with("HTTP/1.1 307"), "{out}");
    assert!(out.contains(&format!("\r\nLocation: {to}\r\n")), "{out}");
    let (code, body) = s.req("GET", "/api/settings", "", true, "");
    assert!(code == 421 && !body.contains("branches"), "{code} {body}");
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    write!(c, "GET / HTTP/1.1\r\nHost: evil.example:{}\r\n\r\n", s.port).unwrap();
    let mut out = String::new();
    c.read_to_string(&mut out).unwrap();
    assert!(out.starts_with("HTTP/1.1 421"), "{out}");

    // the next start has it too
    let _ = s.child.kill();
    let _ = s.child.wait();
    let again = |opts: &[&str]| {
        let mut child = serve(&["--address", "127.0.0.1:0"])
            .args(opts)
            .env("HOME", s._dir.path().join("home"))
            .env("GVNIX_HOME", &gv)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let url = BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok)
            .find_map(|l| l.strip_prefix("gvnix serve: open ").map(str::to_string));
        (child, url.unwrap())
    };
    let (mut child, url) = again(&[]);
    let (base, key) = url.split_once("#token=").unwrap();
    assert!(base.starts_with("https://"), "{url}");
    // off again
    let off = r#"{"key":"server.https","value":null}"#;
    let body = curl(&format!("{base}api/settings"), key, Some(off));
    let plain = base.replacen("https", "http", 1);
    assert!(body.contains(&plain), "{body}");
    assert!(curl(&format!("{plain}api/info"), key, None).contains("token"));
    // an option decides over the setting, which is only kept then
    let _ = curl(&format!("{plain}api/settings"), key, Some(on));
    let _ = child.kill();
    let _ = child.wait();
    let (mut child, url) = again(&["--insecure-http"]);
    let (base, key) = url.split_once("#token=").unwrap();
    assert!(base.starts_with("http://"), "{url}");
    let body = curl(&format!("{base}api/settings"), key, Some(off));
    assert!(
        body.contains(r#""later":true"#) && !body.contains("goto"),
        "{body}"
    );
    let _ = child.kill();
    let _ = child.wait();
}

/// The page's edit box: a changed command is checked as you type and runs unsaved, under
/// the same rules as a saved snippet; the examples of the `help_for` applets.
#[test]
fn an_edited_command_is_checked_and_runs_unsaved() {
    let s = start();
    let (code, body) = s.req(
        "GET",
        "/api/snippet?key=system:text.search-in-files",
        "",
        true,
        "",
    );
    assert_eq!(code, 200, "{body}");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["snippet"]["help_for"], serde_json::json!(["grep"]));
    let mut sn = v["snippet"].clone();
    // the edit: -c counts per file instead of listing lines
    sn["command"] = "grep -rIc -- {pattern} {path}".into();
    let body = serde_json::json!({"snippet": sn}).to_string();
    let (code, out) = s.req("POST", "/api/check", &body, true, "");
    assert_eq!(code, 200, "{out}");
    assert!(out.contains(r#""-rIc""#), "{out}");
    let run = serde_json::json!({"snippet": sn, "values": {"pattern": "TODO", "path": "docs"}});
    let (code, out) = s.req("POST", "/api/run", &run.to_string(), true, "");
    assert_eq!(code, 200, "{out}");
    let out = dechunk(&out);
    assert!(
        out.contains(if cfg!(windows) {
            r#"{"file":".\\docs\\a.txt","count":1}"#
        } else {
            r#"{"file":"./docs/a.txt","count":1}"#
        }),
        "{out}"
    );
    assert!(
        out.contains(r#""fields":{"#),
        "the start event carries the fields: {out}"
    );
    let (code, out) = s.req("GET", "/api/describe?applet=grep", "", true, "");
    assert_eq!(code, 200);
    assert!(out.contains(r#""fields""#), "{out}");
    // what a saved snippet may not do, an edited one may not either
    for (cmd, why) in [
        ("rm -rf {path}", "changes things"),
        ("grep x | sh", "one command only"),
        ("grep -r {pattern} $HOME", "one command only"),
        ("grep 'x", "not closed"),
    ] {
        sn["command"] = cmd.into();
        let body = serde_json::json!({"snippet": sn}).to_string();
        let (code, out) = s.req("POST", "/api/check", &body, true, "");
        assert_eq!(code, 400, "{cmd}: {out}");
        assert!(out.contains(why), "{cmd}: {out}");
        let run = serde_json::json!({"snippet": sn, "values": {"pattern": "TODO"}});
        assert_eq!(
            s.req("POST", "/api/run", &run.to_string(), true, "").0,
            400,
            "{cmd}"
        );
    }
    let (code, out) = s.req("GET", "/api/examples?applet=grep", "", true, "");
    assert_eq!(code, 200);
    assert!(out.contains("gvnix grep"), "{out}");
    assert_eq!(
        s.req("GET", "/api/examples?applet=nope", "", true, "").0,
        404
    );
    assert_eq!(
        s.req("GET", "/api/examples?applet=grep", "", false, "").0,
        401
    );
}

/// Nobody reads the server's output (`gvnix serve | head -1`, a closed terminal): its lines
/// meet a closed pipe and it serves all the same. CI 7a2c1cc8: println! panicked there, the
/// server died, and the tests that had read their one line saw "connection reset".
#[test]
fn a_closed_stdout_does_not_stop_the_server() {
    let d = tempfile::tempdir().unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut child = serve(&["--address", &format!("127.0.0.1:{port}")])
        .env("HOME", d.path())
        .env("GVNIX_HOME", d.path().join("gv"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // close both before the server writes a word
    drop(child.stdout.take());
    drop(child.stderr.take());
    let mut answered = false;
    for _ in 0..100 {
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = write!(
                s,
                "GET /api/info HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
            );
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
            answered = out.contains(r#"{"mode":"token"}"#);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let alive = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    let _ = child.wait();
    assert!(alive && answered, "alive {alive}, answered {answered}");
}

/// The children of a process (its gvnix commands), by gvnix's own `ps`.
#[cfg(windows)]
fn children(pid: u32) -> Vec<u32> {
    let sql = format!("SELECT pid WHERE ppid = {pid}");
    let o = gvnix().args(["ps", "-e", "--sql", &sql]).output().unwrap();
    assert!(o.status.success(), "{o:?}");
    let t = String::from_utf8_lossy(&o.stdout);
    t.split_whitespace().map(|p| p.parse().unwrap()).collect()
}

/// The children of a process (its gvnix commands), from /proc.
#[cfg(not(windows))]
fn children(pid: u32) -> Vec<u32> {
    let mut v = Vec::new();
    if let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) {
        for t in tasks.flatten() {
            if let Ok(c) = std::fs::read_to_string(t.path().join("children")) {
                v.extend(c.split_whitespace().filter_map(|x| x.parse::<u32>().ok()));
            }
        }
    }
    v
}

/// A command that prints nothing until its end (`du … ORDER BY size`): when the page goes
/// away, it is stopped at once, not when it finally writes (owner 2026-12-12: 13 `du` walks
/// side by side). And at most 3 commands run at once; the others wait
/// for their turn, without a connection of their own.
#[test]
fn a_silent_command_stops_when_the_page_goes_and_three_run_at_most() {
    let s = start();
    let server = s.child.id();
    // tail -n 0 -f: reads only, prints nothing, never ends
    let body = r#"{"argv":["tail","-n","0","-f","keep"],"output":"text"}"#;
    let open = || {
        let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        write!(
            c,
            "POST /api/run HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
            s.port,
            s.token,
            body.len()
        )
        .unwrap();
        // wait for the start event: the command runs
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        while !String::from_utf8_lossy(&got).contains("\"start\"") {
            let n = c.read(&mut buf).unwrap();
            assert!(n > 0, "{}", String::from_utf8_lossy(&got));
            got.extend_from_slice(&buf[..n]);
        }
        c
    };
    let wait_children = |want: usize| {
        for _ in 0..50 {
            if children(server).len() == want {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        false
    };
    // a connection that was open when the command started ends when its answer does
    let mut early = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let first = open();
    assert!(wait_children(1), "one command: {:?}", children(server));
    write!(
        early,
        "GET /api/info HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
        s.port
    )
    .unwrap();
    early
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let mut answer = String::new();
    early
        .read_to_string(&mut answer)
        .expect("the connection ends");
    assert!(answer.contains("token"), "{answer}");
    drop(first);
    assert!(
        wait_children(0),
        "the page went; the command still runs: {:?}",
        children(server)
    );
    // three at once, the fourth and fifth wait, a sixth is refused
    let set = |key: &str, value: i64| {
        let r = post_json(
            &s,
            "/api/settings",
            serde_json::json!({"key": key, "value": value}),
        );
        assert_eq!(r.0, 200, "{}", r.1);
    };
    set("limits.waiting", 2);
    let echo = |ticket: Option<&str>| {
        let mut b: serde_json::Value = serde_json::from_str(ECHO).unwrap();
        b["ticket"] = ticket.into();
        s.req("POST", "/api/run", &b.to_string(), true, "")
    };
    let waits = |(code, out): (u16, String)| {
        assert_eq!(code, 202, "{out}");
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        let q = &v["queued"];
        (
            q["ticket"].as_str().unwrap().to_string(),
            q["before"].as_u64().unwrap(),
        )
    };
    let three: Vec<_> = (0..3).map(|_| open()).collect();
    assert!(wait_children(3), "{:?}", children(server));
    let (a, n) = waits(echo(None));
    assert_eq!(n, 0);
    let (b, n) = waits(echo(None));
    assert_eq!(n, 1);
    let (code, out) = echo(None);
    assert_eq!(code, 429, "{out}");
    assert!(out.contains("2 wait already"), "{out}");
    // Cancel takes one out of the queue; nothing of those that wait has started
    let gone = post_json(&s, "/api/cancel", serde_json::json!({"id": a}));
    assert_eq!(gone.0, 200, "{}", gone.1);
    assert_eq!(waits(echo(Some(&b))), (b.clone(), 0));
    assert_eq!(children(server).len(), 3);
    // a fourth place counts at once
    set("limits.runs", 4);
    assert_eq!(echo(Some(&b)).0, 200);
    drop(three);
    assert!(wait_children(0), "{:?}", children(server));
    assert_eq!(echo(None).0, 200);
}

const ECHO: &str = r#"{"argv":["echo","hi"],"output":"text"}"#;

/// Cancel stops a run through `POST /api/cancel`, even while its connection stays open (a
/// tunnel or a proxy that keeps it): SIGKILL at once, and the end says `cancelled`.
#[test]
fn cancel_stops_a_run_whose_connection_stays_open() {
    let s = start();
    let server = s.child.id();
    let body = r#"{"argv":["tail","-n","0","-f","keep"],"output":"text"}"#;
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    write!(
        c,
        "POST /api/run HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
        s.port,
        s.token,
        body.len()
    )
    .unwrap();
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    while !String::from_utf8_lossy(&got).contains("\"start\"") {
        let n = c.read(&mut buf).unwrap();
        assert!(n > 0);
        got.extend_from_slice(&buf[..n]);
    }
    let text = String::from_utf8_lossy(&got).into_owned();
    let start: serde_json::Value = text
        .lines()
        .find(|l| l.contains(r#""type":"start""#))
        .and_then(|l| serde_json::from_str(l).ok())
        .unwrap_or_else(|| panic!("no start event: {text}"));
    let id = start["id"].as_str().expect("the run's id").to_string();
    // the start event goes out just before the child starts
    for _ in 0..50 {
        if children(server).len() == 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(children(server).len(), 1);
    let t0 = std::time::Instant::now();
    let (code, out) = s.req(
        "POST",
        "/api/cancel",
        &format!(r#"{{"id":"{id}"}}"#),
        true,
        "",
    );
    assert_eq!(code, 200, "{out}");
    // the connection is still open, and the run has ended: its end event says why
    let mut rest = String::new();
    c.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let _ = c.read_to_string(&mut rest);
    assert!(rest.contains(r#""stopped":"cancelled""#), "{rest}");
    assert!(
        t0.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        t0.elapsed()
    );
    assert!(children(server).is_empty(), "{:?}", children(server));
    // an ended or unknown run: 404; without the token: 401
    assert_eq!(
        s.req(
            "POST",
            "/api/cancel",
            &format!(r#"{{"id":"{id}"}}"#),
            true,
            ""
        )
        .0,
        404
    );
    assert_eq!(
        s.req("POST", "/api/cancel", r#"{"id":"x"}"#, false, "").0,
        401
    );
}

/// Waits at most 10 s for the end.
fn ends(c: &mut Child) -> Option<std::process::ExitStatus> {
    for _ in 0..200 {
        if let Some(s) = c.try_wait().unwrap() {
            return Some(s);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let _ = c.kill();
    let _ = c.wait();
    None
}

/// `kill` and `docker stop`: a handler must be there, because process 1 of a container gets no
/// signal without one; and no command outlives the server.
#[cfg(target_os = "linux")]
#[test]
fn a_stop_signal_ends_the_server_and_its_commands() {
    use std::os::unix::process::ExitStatusExt as _;
    for (sig, name) in [(15, "TERM"), (2, "INT"), (1, "HUP")] {
        let mut s = start();
        let pid = s.child.id();
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
        let caught = status.split_once("SigCgt:").unwrap().1;
        let caught = u64::from_str_radix(caught.lines().next().unwrap().trim(), 16).unwrap();
        assert!(caught >> (sig - 1) & 1 == 1, "SIG{name}: no handler");
        // prints nothing and never ends
        let body = r#"{"argv":["tail","-n","0","-f","keep"],"output":"text"}"#;
        let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        write!(
            c,
            "POST /api/run HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
            s.port,
            s.token,
            body.len()
        )
        .unwrap();
        let command = (0..100)
            .find_map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                children(pid).pop()
            })
            .expect("the command runs");
        let k = gvnix()
            .args(["kill", "-s", name, &pid.to_string()])
            .status();
        assert!(k.unwrap().success());
        let end = ends(&mut s.child).expect("the server goes on");
        assert_eq!(end.signal(), Some(sig), "{end:?}");
        let left = std::fs::read_to_string(format!("/proc/{command}/cmdline"));
        assert!(
            !left.is_ok_and(|l| l.contains("tail")),
            "SIG{name}: the command still runs"
        );
    }
}

/// `--tray`, for the icon: the address without the token, and the end of stdin is the end of
/// the server.
#[test]
fn the_icon_gets_no_token_and_its_end_ends_the_server() {
    let d = tempfile::tempdir().unwrap();
    let mut child = serve(&["--tray", "--address", "127.0.0.1:0"])
        .env("GVNIX_HOME", d.path().join("gv"))
        .env_remove("GVNIX_RESTRICT_POLICY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let port = line.trim_end().strip_prefix("ready http://127.0.0.1:");
    let port = port.and_then(|p| p.strip_suffix('/')).expect(&line);
    TcpStream::connect(("127.0.0.1", port.parse().unwrap())).expect("it listens");
    drop(child.stdin.take());
    let end = ends(&mut child).expect("the server goes on without the icon");
    assert!(end.success(), "{end:?}");
    let mut rest = String::new();
    out.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "", "nothing else is said");
}

/// The icon's `open` line opens the page, and a command that runs ends with the server.
/// Linux: the test puts its own opener in the way, which it cannot on Windows.
#[cfg(target_os = "linux")]
#[test]
fn the_icon_opens_the_page_and_leaves_no_command_behind() {
    use std::os::unix::fs::PermissionsExt as _;
    let d = tempfile::tempdir().unwrap();
    let opened = d.path().join("opened");
    let opener = d.path().join("xdg-open");
    let script = format!(
        "#!/bin/sh\n/bin/cat \"$1\" > {0}.tmp && /bin/mv {0}.tmp {0}\n",
        opened.display()
    );
    std::fs::write(&opener, script).unwrap();
    std::fs::set_permissions(&opener, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(d.path().join("keep"), "").unwrap();
    let mut child = serve(&["--tray", "--address", "127.0.0.1:0"])
        .env("GVNIX_HOME", d.path().join("gv"))
        .env("HOME", d.path())
        .env("PATH", d.path())
        .env_remove("GVNIX_RESTRICT_POLICY")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut icon = child.stdin.take().unwrap();
    icon.write_all(b"open\n").unwrap();
    let page = (0..100)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            std::fs::read_to_string(&opened).ok()
        })
        .expect("the page opens");
    let rest = page.split_once("http://127.0.0.1:").expect(&page).1;
    let (port, rest) = rest.split_once("/#token=").unwrap();
    let token = rest.split_once('"').unwrap().0;
    let mut c = TcpStream::connect(("127.0.0.1", port.parse().unwrap())).unwrap();
    let body = r#"{"argv":["tail","-n","0","-f","keep"],"output":"text"}"#;
    write!(
        c,
        "POST /api/run HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    while !String::from_utf8_lossy(&got).contains("\"start\"") {
        let n = c.read(&mut buf).unwrap();
        assert!(n > 0, "{}", String::from_utf8_lossy(&got));
        got.extend_from_slice(&buf[..n]);
    }
    // "start" is told just before the command is there
    let command = (0..50)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            children(child.id()).pop()
        })
        .expect("the command runs");
    drop(icon);
    assert!(ends(&mut child).expect("the server ends").success());
    let left = std::fs::read_to_string(format!("/proc/{}/cmdline", command));
    assert!(
        !left.is_ok_and(|l| l.contains("tail")),
        "the command still runs"
    );
}

/// Killed, not asked to end: Windows then ends the commands too (they are in its job).
#[cfg(windows)]
#[test]
fn a_killed_server_leaves_no_command_behind() {
    let mut s = start();
    let body = r#"{"argv":["tail","-n","0","-f","keep"],"output":"text"}"#;
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    write!(
        c,
        "POST /api/run HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
        s.port,
        s.token,
        body.len()
    )
    .unwrap();
    let server = s.child.id();
    let wait = |want: usize| {
        (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            children(server).len() == want
        })
    };
    assert!(wait(1), "the command runs");
    s.child.kill().unwrap();
    s.child.wait().unwrap();
    assert!(wait(0), "still there: {:?}", children(server));
}

/// Killed while its command is stopped, because that had used up its share of the processors:
/// nobody could tell it to go on, so the system must end it.
#[cfg(unix)]
#[test]
fn a_killed_server_leaves_no_stopped_command() {
    let mut s = start();
    let r = post_json(
        &s,
        "/api/settings",
        serde_json::json!({"key": "limits.cpu", "value": 10}),
    );
    assert_eq!(r.0, 200, "{}", r.1);
    // never ends
    let body = r#"{"argv":["tail","-n","0","-f","keep"],"output":"text"}"#;
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    write!(
        c,
        "POST /api/run HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
        s.port,
        s.token,
        body.len()
    )
    .unwrap();
    let command = (0..100)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            children(s.child.id()).pop()
        })
        .expect("the command runs");
    let state = || {
        let o = gvnix()
            .args(["ps", "-o", "stat=", "-p", &command.to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    };
    let until = |f: &dyn Fn(&str) -> bool| {
        (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            f(&state())
        })
    };
    // as the server does it
    let stop = gvnix()
        .args(["kill", "-s", "STOP", &command.to_string()])
        .status();
    assert!(stop.unwrap().success());
    assert!(until(&|s| s.starts_with('T')), "{}", state());
    s.child.kill().unwrap();
    s.child.wait().unwrap();
    assert!(
        until(&|s| s.is_empty() || s.starts_with('Z')),
        "{}",
        state()
    );
}

/// The id of a run of `find`, and the paths it listed.
fn listed(s: &Server, argv: &[&str]) -> (String, Vec<String>) {
    let body = serde_json::json!({ "argv": argv }).to_string();
    let (code, b) = s.req("POST", "/api/run", &body, true, "");
    assert_eq!(code, 200, "{b}");
    let v: Vec<serde_json::Value> = dechunk(&b)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let paths = v
        .iter()
        .flat_map(|e| e["rows"].as_array().cloned().unwrap_or_default())
        .filter_map(|r| r["path"].as_str().map(String::from))
        .collect();
    (v[0]["id"].as_str().unwrap().to_string(), paths)
}

fn post_json(s: &Server, path: &str, body: serde_json::Value) -> (u16, serde_json::Value) {
    let (code, b) = s.req("POST", path, &body.to_string(), true, "");
    (code, serde_json::from_str(&b).unwrap_or_default())
}

/// Files of a result are deleted when the person selects them (owner 2026-12-28), and nothing
/// else is.
#[test]
fn selected_files_are_deleted_and_no_others() {
    let s = start_with(&[], Some("serve: {protected: [~/tax]}\n"));
    let home = s._dir.path().join("home");
    for d in ["tax", "big"] {
        std::fs::create_dir(home.join(d)).unwrap();
    }
    for f in ["big/a", "big/b", "big/c", "big/changed", "tax/t"] {
        std::fs::write(home.join(f), f).unwrap();
    }
    let dir = home.to_str().unwrap();
    let find = ["find", dir, "-type", "f", "--select", "path,size,mtime"];
    let (run, paths) = listed(&s, &find);
    let at = |end: &str| {
        let is = |p: &&String| std::path::Path::new(p).ends_with(end);
        paths.iter().find(is).unwrap().clone()
    };
    let check = |paths: serde_json::Value| {
        post_json(
            &s,
            "/api/delete/check",
            serde_json::json!({"run": run, "paths": paths}),
        )
    };
    std::fs::write(home.join("big/changed"), "longer now").unwrap();
    let all = ["big/a", "big/b", "big/changed", "tax/t"].map(at);
    let (code, c) = check(serde_json::json!(all));
    assert_eq!(code, 200, "{c}");
    let refused = |i: usize| c["files"][i]["refused"].as_str().unwrap_or("").to_string();
    assert_eq!((refused(0), refused(1)), (String::new(), String::new()));
    assert_eq!(c["files"][0]["size"], 5);
    assert!(refused(2).contains("has changed"), "{c}");
    assert!(refused(3).contains("config.yml protects"), "{c}");
    // looking deletes nothing; a body without `how`, or a made-up ticket, neither
    let ticket = c["ticket"].clone();
    let delete = |t: &serde_json::Value, how: &str| {
        post_json(
            &s,
            "/api/delete",
            serde_json::json!({"ticket": t, "how": how}),
        )
    };
    assert_eq!(delete(&ticket, "").0, 400);
    assert_eq!(delete(&serde_json::json!("x"), "permanent").0, 409);
    assert!(home.join("big/a").exists());
    // b becomes another file after the question: it stays
    std::fs::remove_file(home.join("big/b")).unwrap();
    std::fs::write(home.join("big/b"), "another").unwrap();
    let (code, r) = delete(&ticket, "permanent");
    assert_eq!(code, 200, "{r}");
    assert!(r["files"][0]["error"].is_null(), "{r}");
    assert!(
        r["files"][1]["error"]
            .as_str()
            .unwrap()
            .contains("has changed"),
        "{r}"
    );
    assert_eq!(
        r["files"].as_array().unwrap().len(),
        2,
        "the refused ones are not in it"
    );
    assert!(!home.join("big/a").exists());
    for f in ["big/b", "big/c", "big/changed", "tax/t", "keep"] {
        assert!(home.join(f).exists(), "{f}");
    }
    assert_eq!(
        delete(&ticket, "permanent").0,
        409,
        "a ticket is for one use"
    );

    // to the Trash
    let (_, c) = check(serde_json::json!([at("big/c")]));
    assert_eq!(c["files"][0]["no_trash"], serde_json::Value::Null, "{c}");
    let (_, r) = delete(&c["ticket"], "trash");
    assert!(
        r["files"][0]["error"].is_null() && !home.join("big/c").exists(),
        "{r}"
    );
    if cfg!(target_os = "linux") {
        let t = home.join(".local/share/Trash");
        assert_eq!(std::fs::read_to_string(t.join("files/c")).unwrap(), "big/c");
        let note = std::fs::read_to_string(t.join("info/c.trashinfo")).unwrap();
        assert!(
            note.starts_with("[Trash Info]\nPath=/")
                && note.contains("/home/big/c\nDeletionDate=2"),
            "{note}"
        );
    }

    // paths that the run did not list, a run that is not known, a folder
    assert_eq!(check(serde_json::json!(["/etc/passwd"])).0, 400);
    assert_eq!(check(serde_json::json!([home.join("big")])).0, 400);
    assert_eq!(check(serde_json::json!([])).0, 400);
    let other = serde_json::json!({"run": "x", "paths": [at("keep")]});
    assert_eq!(post_json(&s, "/api/delete/check", other).0, 400);
    for p in ["/api/delete", "/api/delete/check"] {
        assert_eq!(s.req("POST", p, "{}", false, "").0, 401);
    }
    // what was done is noted, with what was not
    let (_, log) = s.req("GET", "/api/activity", "", true, "");
    let log: serde_json::Value = serde_json::from_str(&log).unwrap();
    assert_eq!(log["deleted"].as_array().unwrap().len(), 3, "{log}");
    // switched off in the settings, nothing is
    let off = serde_json::json!({"key": "delete.allow", "value": false});
    assert_eq!(post_json(&s, "/api/settings", off).0, 200);
    let more = serde_json::json!({"run": run, "paths": [at("keep")]});
    assert_eq!(post_json(&s, "/api/delete/check", more.clone()).0, 403);
    // and with a folder of the settings, not in that one
    for (key, value) in [
        ("delete.allow", serde_json::Value::Null),
        ("delete.protected", serde_json::json!(["~/"])),
    ] {
        let set = serde_json::json!({"key": key, "value": value});
        assert_eq!(post_json(&s, "/api/settings", set).0, 200, "{key}");
    }
    let (_, c) = post_json(&s, "/api/delete/check", more);
    let why = c["files"][0]["refused"].as_str().unwrap_or_default();
    assert!(why.contains("your settings protect"), "{c}");
    // and commands still delete nothing
    let (_, b) = s.req(
        "POST",
        "/api/run",
        r#"{"argv":["find",".","-name","keep","-delete"]}"#,
        true,
        "",
    );
    assert!(
        b.contains("permission denied by policy") && home.join("keep").exists(),
        "{b}"
    );
}

/// A policy can turn it off.
#[test]
fn a_policy_forbids_deleting_from_the_page() {
    let policy = r#"{"version":1,"deny":[{"actions":["gvnix.serve.delete"]}]}"#;
    let s = start_with(&[("GVNIX_RESTRICT_POLICY", policy)], None);
    let home = s._dir.path().join("home");
    let (run, paths) = listed(
        &s,
        &[
            "find",
            home.to_str().unwrap(),
            "-type",
            "f",
            "-name",
            "keep",
        ],
    );
    for how in ["trash", "permanent"] {
        let body = serde_json::json!({"run": run, "paths": paths});
        let (_, c) = post_json(&s, "/api/delete/check", body);
        let (_, r) = post_json(
            &s,
            "/api/delete",
            serde_json::json!({"ticket": c["ticket"], "how": how}),
        );
        assert!(
            r["files"][0]["error"]
                .as_str()
                .unwrap()
                .contains("by policy"),
            "{r}"
        );
        assert!(home.join("keep").exists());
    }
}

fn get_json(s: &Server, path: &str) -> serde_json::Value {
    let (code, b) = s.req("GET", path, "", true, "");
    assert_eq!(code, 200, "{path}: {b}");
    serde_json::from_str(&b).unwrap()
}

/// The page opens a terminal that is there, and nothing else (owner 2026-12-28).
#[cfg(target_os = "linux")]
#[test]
fn a_terminal_opens_with_a_chosen_shell_and_folder() {
    use std::os::unix::fs::PermissionsExt as _;
    let bin = tempfile::tempdir().unwrap();
    let said = bin.path().join("said");
    for (name, end) in [("xterm", 0), ("kitty", 3)] {
        let p = bin.path().join(name);
        let text = format!(
            "#!/bin/sh\nfor a in \"$PWD\" \"$@\"; do echo \"$a\"; done > {0}.new\n/bin/mv {0}.new {0}\nexit {end}\n",
            said.display()
        );
        std::fs::write(&p, text).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = bin.path().to_str().unwrap();
    let s = start_with(&[("PATH", path), ("DISPLAY", ":77")], None);
    let home = s._dir.path().join("home");
    std::fs::create_dir(home.join("my docs")).unwrap();
    let l = get_json(&s, "/api/terminals");
    let names: Vec<_> = l["terminals"].as_array().unwrap().iter().collect();
    assert_eq!(names, ["kitty", "xterm"]);
    let open = |terminal: &str, shell: &str, dir: &str| {
        let _ = std::fs::remove_file(&said);
        let b = serde_json::json!({"terminal": terminal, "shell": shell, "dir": dir});
        let r = post_json(&s, "/api/terminals", b);
        (r.0, r.1["error"].as_str().unwrap_or_default().to_string())
    };
    let heard = || std::fs::read_to_string(&said).unwrap();
    assert_eq!(open("xterm", "gvnix", "~/my docs"), (200, String::new()));
    let docs = home.join("my docs");
    let lines: Vec<String> = heard().lines().map(String::from).collect();
    assert_eq!(
        (&lines[0], &lines[1], &lines[3]),
        (&docs.display().to_string(), &"-e".into(), &"sh".into())
    );
    assert!(
        lines[2].starts_with('/') && lines[2].contains("gvnix"),
        "{lines:?}"
    );
    assert_eq!(open("xterm", "own", ""), (200, String::new()));
    assert_eq!(heard(), format!("{}\n", home.display()));
    // the last choice is offered again, and the item counts as asked
    assert_eq!(get_json(&s, "/api/terminals")["last"]["shell"], "own");
    let tree = get_json(&s, "/api/tree").to_string();
    assert!(tree.contains(r#""key":"page:terminal""#), "{tree}");
    let log = get_json(&s, "/api/activity");
    assert_eq!(log["runs"][0]["title"], "Open a terminal", "{log}");
    // a terminal that fails says so; what is not in the list is not started
    assert!(open("kitty", "own", "").1.contains("does not start"));
    assert_eq!(open("/bin/sh", "own", "").0, 400);
    assert_eq!(open("Konsole", "own", "").0, 400);
    assert_eq!(open("xterm", "sh -c id", "").0, 400);
    assert_eq!(open("xterm", "own", "/no/such").0, 400);
    assert_eq!(open("xterm", "own", "-e").0, 400);
    assert!(!said.exists());
    let off = serde_json::json!({"key": "terminal.allow", "value": false});
    assert_eq!(post_json(&s, "/api/settings", off).0, 200);
    assert_eq!(open("xterm", "own", "").0, 403);
    assert!(
        !get_json(&s, "/api/tree")
            .to_string()
            .contains("page:terminal")
    );
    // an administrator's rule against starting programs counts here too
    let policy = r#"{"version":1,"deny":[{"class":"exec"}]}"#;
    let s = start_with(
        &[
            ("PATH", path),
            ("DISPLAY", ":77"),
            ("GVNIX_RESTRICT_POLICY", policy),
        ],
        None,
    );
    let b = serde_json::json!({"terminal": "xterm", "shell": "own", "dir": ""});
    let r = post_json(&s, "/api/terminals", b);
    assert_eq!(r.0, 403, "{}", r.1);
    assert!(!said.exists());
}

/// `gvnix serve ARGS` in the folder of a server that runs.
fn second(s: &Server, args: &[&str]) -> Command {
    let mut c = serve(args);
    c.env("HOME", s._dir.path().join("home"))
        .env("GVNIX_HOME", s._dir.path().join("gv"))
        .env_remove("GVNIX_RESTRICT_POLICY");
    c
}

/// Settings are checked, kept and found again; the port changes while the server runs.
#[test]
fn settings_are_kept_and_the_port_moves() {
    let s = start();
    let set = |key: &str, value: serde_json::Value| {
        post_json(
            &s,
            "/api/settings",
            serde_json::json!({"key": key, "value": value}),
        )
    };
    let row = |key: &str| {
        let v = get_json(&s, "/api/settings");
        let all = v["settings"].as_array().unwrap().clone();
        all.into_iter().find(|x| x["key"] == key).unwrap()
    };
    assert_eq!(row("limits.rows")["value"], 10_000);
    assert_eq!(set("limits.rows", 100.into()).0, 200);
    let r = row("limits.rows");
    assert_eq!((&r["value"], &r["changed"]), (&100.into(), &true.into()));
    let (_, b) = s.req(
        "POST",
        "/api/run",
        r#"{"argv":["seq","500"],"output":"text"}"#,
        true,
        "",
    );
    assert!(b.contains(r#""truncated":true"#), "{b}");
    assert_eq!(set("limits.rows", serde_json::Value::Null).0, 200);
    assert_eq!(row("limits.rows")["changed"], false);
    assert_eq!(set("limits.rows", 1.into()).0, 400);
    assert_eq!(set("delete.protected", serde_json::json!(["tax"])).0, 400);
    assert_eq!(set("no.such", 1.into()).0, 404);
    assert_eq!(s.req("GET", "/api/settings", "", false, "").0, 401);
    // this one was started with --address: the port is for the next start
    let (code, r) = set("server.port", 23_456.into());
    assert_eq!((code, &r["later"]), (200, &true.into()), "{r}");
    assert_eq!(
        get_json(&s, "/api/whoami")["theme"],
        serde_json::Value::Null
    );

    // without --address the server is on the port of the settings
    let free = || {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let (one, two) = (free(), free());
    assert_eq!(set("server.port", one.into()).0, 200);
    let mut s = s;
    let _ = s.child.kill();
    let _ = s.child.wait();
    let mut child = second(&s, &[])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let (address, token) = line.trim().split_once("#token=").expect(&line);
    assert!(
        address.ends_with(&format!("http://127.0.0.1:{one}/")),
        "{line}"
    );
    let mut s = Server {
        child,
        port: one,
        token: token.to_string(),
        _dir: std::mem::replace(&mut s._dir, tempfile::tempdir().unwrap()),
    };
    // a port that is taken changes nothing
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = other.local_addr().unwrap().port();
    let body = serde_json::json!({"key": "server.port", "value": taken});
    let (code, r) = post_json(&s, "/api/settings", body);
    assert_eq!(code, 409, "{r}");
    assert!(r["error"].as_str().unwrap().contains("is used by"), "{r}");
    if cfg!(target_os = "linux") {
        let me = format!("(process {})", std::process::id());
        assert!(r["error"].as_str().unwrap().contains(&me), "{r}");
    }
    let body = serde_json::json!({"key": "server.port", "value": two});
    let (code, r) = post_json(&s, "/api/settings", body);
    assert_eq!(
        (code, r["goto"].as_str()),
        (200, Some(&*format!("http://127.0.0.1:{two}/")))
    );
    s.port = two;
    assert_eq!(get_json(&s, "/api/settings")["server"]["port"], two);
    // the first port is free for others, and only the new one is a name of this server
    std::net::TcpListener::bind(("127.0.0.1", one)).expect("the old port is free");
    let mut c = TcpStream::connect(("127.0.0.1", two)).unwrap();
    write!(c, "GET /api/info HTTP/1.1\r\nHost: 127.0.0.1:{one}\r\n\r\n").unwrap();
    let mut out = String::new();
    c.read_to_string(&mut out).unwrap();
    assert!(out.starts_with("HTTP/1.1 421"), "{out}");
}

/// One server for each user: another start says where it is, or opens its page.
#[test]
fn a_second_start_finds_the_first() {
    let mut s = start();
    let o = second(&s, &[]).output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(o.status.code(), Some(1), "{err}");
    let page = format!("http://127.0.0.1:{}/#token={}", s.port, s.token);
    assert!(err.contains(&page) && err.contains("runs already"), "{err}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let f = s._dir.path().join("gv/serve/server.json");
        let m = std::fs::metadata(f).unwrap().permissions().mode();
        assert_eq!(m & 0o777, 0o600);
    }
    // the icon goes on beside it, and is the server when the first has ended
    let mut icon = second(&s, &["--tray", "--address", "127.0.0.1:0"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(icon.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), format!("ready http://127.0.0.1:{}/", s.port));
    let _ = s.child.kill();
    let _ = s.child.wait();
    line.clear();
    out.read_line(&mut line).unwrap();
    let own = line.trim().strip_prefix("ready http://127.0.0.1:");
    let own: u16 = own.unwrap().trim_end_matches('/').parse().unwrap();
    assert_ne!(own, s.port);
    TcpStream::connect(("127.0.0.1", own)).expect("it listens itself now");
    drop(icon.stdin.take());
    assert!(ends(&mut icon).expect("it ends with the icon").success());
    assert!(!s._dir.path().join("gv/serve/server.json").exists());
}

/// The icon's port is taken: it uses another, and the page says so.
#[test]
fn the_icon_says_who_has_its_port() {
    let s = start();
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = other.local_addr().unwrap().port();
    let body = serde_json::json!({"key": "server.port", "value": taken});
    assert_eq!(post_json(&s, "/api/settings", body).0, 200);
    let mut s = s;
    let _ = s.child.kill();
    let _ = s.child.wait();
    let o = second(&s, &[]).output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(
        !o.status.success() && err.contains(&format!("Port {taken} is used by")),
        "{err}"
    );
    let mut icon = second(&s, &["--tray"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(icon.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port = line
        .trim()
        .strip_prefix("ready http://127.0.0.1:")
        .expect(&line);
    let me = std::fs::read(s._dir.path().join("gv/serve/server.json")).unwrap();
    let me: serde_json::Value = serde_json::from_slice(&me).unwrap();
    let s2 = Server {
        child: icon,
        port: port.trim_end_matches('/').parse().unwrap(),
        token: me["token"].as_str().unwrap().into(),
        _dir: std::mem::replace(&mut s._dir, tempfile::tempdir().unwrap()),
    };
    assert_ne!(s2.port, taken);
    let w = get_json(&s2, "/api/whoami");
    let says = w["port_notice"].as_str().unwrap_or_default();
    assert!(
        says.starts_with(&format!("Port {taken} is used by ")),
        "{w}"
    );
}

/// Snippets saved on the page: versions, deletion and return, files in and out; tabs.
#[test]
fn own_snippets_have_versions_and_files_stay_files() {
    let s = start();
    let snippet = |id: &str, title: &str| {
        serde_json::json!({"version": 1, "id": id, "title": title, "category": "disk",
            "command": "df", "params": [], "output": "rows"})
    };
    let save = |v: serde_json::Value, replace: bool| {
        post_json(
            &s,
            "/api/snippets",
            serde_json::json!({"snippet": v, "replace": replace}),
        )
    };
    assert_eq!(save(snippet("my.df", "One"), false).0, 200);
    assert_eq!(save(snippet("my.df", "Two"), false).0, 409);
    assert_eq!(save(snippet("my.df", "Two"), true).0, 200);
    let title = || get_json(&s, "/api/snippet?key=user:my.df")["snippet"]["title"].clone();
    assert_eq!(title(), "Two");
    let v = get_json(&s, "/api/snippets/versions?key=user:my.df");
    assert_eq!(v["versions"].as_array().unwrap().len(), 2, "{v}");
    let back = |v: serde_json::Value| post_json(&s, "/api/snippets/restore", v).0;
    assert_eq!(
        back(serde_json::json!({"key": "user:my.df", "version": 1})),
        200
    );
    assert_eq!(title(), "One");
    let text = get_json(&s, "/api/snippets/text?key=user:my.df");
    assert_eq!(text["name"], "my.df.snippet.yml");
    let gone = |key: &str| {
        s.req("DELETE", &format!("/api/snippets?key={key}"), "", true, "")
            .0
    };
    assert_eq!(gone("user:my.df"), 200);
    assert_eq!(
        s.req("GET", "/api/snippet?key=user:my.df", "", true, "").0,
        404
    );
    assert_eq!(back(serde_json::json!({"key": "user:my.df"})), 200);
    assert_eq!(title(), "One");
    assert_eq!(gone("user:my.df"), 200);
    let import = |t: &serde_json::Value| {
        post_json(&s, "/api/snippets/import", serde_json::json!({"text": t})).0
    };
    assert_eq!(import(&text["text"]), 200);
    assert_eq!(import(&"rm -rf".into()), 400);
    assert_eq!(title(), "One");

    // a team's file is read, and the page changes nothing in it
    let f = s._dir.path().join("gv/snippets/team.df.snippet.yml");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, snippet("team.df", "Team").to_string()).unwrap();
    let t = get_json(&s, "/api/snippet?key=user:team.df");
    assert_eq!(
        (&t["own"], t["snippet"]["title"].as_str()),
        (&false.into(), Some("Team"))
    );
    assert_eq!(save(snippet("team.df", "Mine"), true).0, 403);
    assert_eq!(gone("user:team.df"), 403);
    assert!(f.exists());

    // the tabs are the same in another browser
    let tabs = r#"{"tabs":[{"id":"a"}],"active":"a"}"#;
    assert_eq!(s.req("PUT", "/api/tabs", tabs, true, "").0, 200);
    assert_eq!(get_json(&s, "/api/tabs")["active"], "a");
}

/// The filter builder: every built-in question opens or says why, an untouched filter leaves
/// the command as it is, and a changed one runs.
#[test]
fn filters_are_read_and_written() {
    let s = start();
    let tree = get_json(&s, "/api/tree");
    let (mut opened, mut kept, mut not) = (0, Vec::new(), Vec::new());
    let mut keys = std::collections::BTreeSet::new();
    for g in tree["groups"].as_array().unwrap() {
        for c in g["categories"].as_array().unwrap() {
            for i in c["items"].as_array().unwrap() {
                keys.insert(i["key"].as_str().unwrap().to_string());
            }
        }
    }
    // "Open a terminal" is a page, not a question
    keys.retain(|k| !k.starts_with("page:"));
    assert!(keys.len() > 50, "{keys:?}");
    for k in &keys {
        let info = get_json(&s, &format!("/api/snippet?key={}", k.replace(':', "%3A")));
        let sn = &info["snippet"];
        let (code, r) = post_json(&s, "/api/filter/read", serde_json::json!({"snippet": sn}));
        assert_eq!(code, 200, "{k}: {r}");
        if r["can"] == false {
            not.push(format!("{k}: {}", r["why"]));
            continue;
        }
        opened += 1;
        if r["filter"].to_string().contains(r#""kind":"sql""#) {
            kept.push(format!("{k}: {}", r["sql"]));
        }
        let (code, w) = post_json(
            &s,
            "/api/filter/write",
            serde_json::json!({"snippet": sn, "filter": r["filter"]}),
        );
        assert_eq!((code, &w["command"]), (200, &sn["command"]), "{k}: {w}");
        // and with one condition more it is still a command
        let mut f = r["filter"].clone();
        let field = r["fields"][0]["name"].clone();
        f["root"] = serde_json::json!({"kind": "group", "join": "all", "items": [f["root"],
            {"kind": "cond", "field": field, "op": "has_value"}]});
        let (_, w) = post_json(
            &s,
            "/api/filter/write",
            serde_json::json!({"snippet": sn, "filter": f}),
        );
        assert!(
            w["command"]
                .as_str()
                .is_some_and(|c| c.contains("IS NOT NULL")),
            "{k}: {w}"
        );
    }
    eprintln!("opened {opened}\nwith kept parts: {kept:#?}\nnot opened: {not:#?}");
    assert!(opened >= keys.len() * 3 / 4, "{not:#?}");

    // a typed command, its rows and their number
    let dir = tempfile::tempdir().unwrap();
    for n in ["report 1.txt", "Report_2.txt", "note.txt"] {
        std::fs::write(dir.path().join(n), "x").unwrap();
    }
    let argv = serde_json::json!(["find", dir.path().to_str().unwrap(), "-type", "f"]);
    let filter = serde_json::json!({
        "root": {"kind": "group", "join": "all", "items": [
            {"kind": "cond", "field": "name", "op": "contains", "any_case": true, "values": [{"text": "report"}]},
            {"kind": "group", "join": "none", "unknown": true, "items": [
                {"kind": "cond", "field": "name", "op": "contains", "values": [{"text": "_"}]}]}]},
        "sort": [{"by": {"field": "name", "desc": false}}],
        "limit": {"number": "5"}});
    let (_, w) = post_json(
        &s,
        "/api/filter/write",
        serde_json::json!({"argv": argv, "filter": filter}),
    );
    let run = |line: &serde_json::Value| {
        let out = gvnix()
            .args(gvnix_serve::snippets::split_command(line.as_str().unwrap()).unwrap())
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap() + &String::from_utf8_lossy(&out.stderr)
    };
    assert!(
        run(&w["command"]).trim_end().ends_with("report 1.txt"),
        "{w}"
    );
    assert_eq!(run(&w["count"]).trim(), "1", "{w}");
    let mut bad = filter;
    bad["root"]["items"][0]["values"] = serde_json::json!([{"text": ""}]);
    let (_, w) = post_json(
        &s,
        "/api/filter/write",
        serde_json::json!({"argv": argv, "filter": bad}),
    );
    assert_eq!(w["wrong"]["code"], "empty", "{w}");
    assert_eq!(w["wrong"]["at"], serde_json::json!([0]), "{w}");
    // commands that change things are refused here too
    let (code, _) = post_json(
        &s,
        "/api/filter/read",
        serde_json::json!({"argv": ["rm", "x"]}),
    );
    assert_eq!(code, 400);
}

/// Every choice of the filter builder, on every field of the commands with many of them, is SQL
/// that the command itself takes: alone, and all together.
#[test]
fn every_choice_of_a_filter_runs() {
    use serde_json::{Value, json};
    let s = start();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a b.txt"), "x\ny\n").unwrap();
    let d = dir.path().to_str().unwrap();
    let mut commands = vec![
        json!(["find", d]),
        json!(["ls", d]),
        json!(["du", "-a", d]),
        json!(["df"]),
        json!(["ps", "-e"]),
        json!(["du", "--time", "--inodes", d]),
        json!(["stat", d]),
        json!(["wc", dir.path().join("a b.txt").to_str().unwrap()]),
    ];
    if cfg!(target_os = "linux") {
        commands.push(json!(["ss", "-tuan"]));
        commands.push(json!(["free"]));
    }
    let mut tried = 0;
    for argv in commands {
        let (_, r) = post_json(&s, "/api/filter/read", json!({"argv": argv}));
        assert_eq!(r["can"], true, "{argv}: {r}");
        let mut all = Vec::new();
        for f in r["fields"].as_array().unwrap() {
            let texts = [
                "contains",
                "not_contains",
                "starts",
                "not_starts",
                "ends",
                "not_ends",
                "is",
                "is_not",
                "one_of",
                "not_one_of",
                "matches",
                "not_matches",
            ];
            let order = ["more", "at_least", "less", "at_most", "between"];
            let number = |n: &str| json!({"number": n});
            let mut choices: Vec<(&str, Value)> =
                vec![("has_value", json!([])), ("has_none", json!([]))];
            match f["kind"].as_str().unwrap() {
                k @ ("text" | "list") => {
                    let list = ["is", "is_not", "one_of", "not_one_of"];
                    for op in texts.iter().filter(|o| k == "text" || !list.contains(o)) {
                        choices.push((op, json!([{"text": "it's 5%_!"}])));
                    }
                }
                "time" => {
                    for op in ["in_last", "not_in_last"] {
                        choices.push((op, json!([number("7d")])));
                    }
                    let t = |t: &str| json!({"time": t});
                    let (a, b) = (
                        t("2025-12-01 00:00+05:30"),
                        t("2025-12-24 23:59:59.999999999-08:00"),
                    );
                    choices.push(("since", json!([a])));
                    choices.push(("before", json!([a])));
                    choices.push(("between", json!([a, b])));
                }
                "yes_no" => choices.extend([("yes", json!([])), ("no", json!([]))]),
                k => {
                    let (a, b) = match k {
                        "duration" => ("90m", "2d"),
                        "real" => ("-2.5", "99.9"),
                        _ => ("0", "100M"),
                    };
                    let more: &[&str] = match k {
                        "duration" => &[],
                        "real" => &["is", "is_not"],
                        _ => &["is", "is_not", "one_of", "not_one_of"],
                    };
                    for op in order.iter().chain(more) {
                        let two = matches!(*op, "between" | "one_of" | "not_one_of");
                        let v = if two {
                            json!([number(a), number(b)])
                        } else {
                            json!([number(a)])
                        };
                        choices.push((op, v));
                    }
                }
            }
            for (op, values) in choices {
                all.push(
                    json!({"kind": "cond", "field": f["name"], "op": op, "values": values,
                    "any_case": tried % 2 == 0, "unknown": tried % 3 == 0}),
                );
                tried += 1;
            }
        }
        for join in ["any", "all", "none"] {
            let filter = json!({"root": {"kind": "group", "join": join, "items": all},
                "sort": [], "limit": null});
            let (_, w) = post_json(
                &s,
                "/api/filter/write",
                json!({"argv": argv, "filter": filter}),
            );
            assert!(
                w["wrong"].is_null(),
                "{argv} {join}: {} is {}",
                w["wrong"],
                all[w["wrong"]["at"][0].as_u64().unwrap_or(0) as usize]
            );
            for line in [&w["command"], &w["count"]] {
                let line = line.as_str().unwrap();
                let out = gvnix()
                    .args(gvnix_serve::snippets::split_command(line).unwrap())
                    .output()
                    .unwrap();
                let err = String::from_utf8_lossy(&out.stderr);
                // 1: a file system or a process that cannot be read
                assert!(
                    matches!(out.status.code(), Some(0 | 1))
                        && !err.contains("SQL")
                        && !err.contains("--sql"),
                    "{line}\n{:?} {err}",
                    out.status
                );
                if !err.is_empty() {
                    eprintln!("{argv} {join}: {err}");
                }
            }
        }
    }
    eprintln!("{tried} choices");
    assert!(tried > 500);
}
