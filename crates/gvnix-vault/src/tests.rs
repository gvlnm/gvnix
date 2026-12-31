use super::*;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex as M};

/// Answers the requests in turn and keeps what was asked: the request line and the token.
struct Fake {
    port: u16,
    seen: Arc<M<Vec<String>>>,
}

fn fake(answers: Vec<(u16, &'static str)>) -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let seen = Arc::new(M::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for (status, body) in answers {
            let (mut s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut first, mut token, mut len) = (String::new(), String::new(), 0);
            r.read_line(&mut first).unwrap();
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                match h.trim_end().split_once(": ") {
                    None => break,
                    Some(("x-vault-token", v)) => token = v.into(),
                    Some(("content-length", v)) => len = v.parse().unwrap(),
                    _ => {}
                }
            }
            let mut b = vec![0; len];
            r.read_exact(&mut b).unwrap();
            let line = format!(
                "{} token={token} {}",
                first.trim_end().trim_end_matches(" HTTP/1.1"),
                String::from_utf8(b).unwrap()
            );
            log.lock().unwrap().push(line.trim_end().into());
            if status == 0 {
                // says nothing, or trickles
                for _ in 0..40 {
                    std::thread::sleep(Duration::from_millis(100));
                    let _ = s.write_all(body.as_bytes());
                }
                continue;
            }
            let _ = write!(
                s,
                "HTTP/1.1 {status} X\r\nlocation: http://127.0.0.1:1/\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
        }
    });
    Fake { port, seen }
}

const LOGIN: (u16, &str) = (
    200,
    r#"{"auth":{"client_token":"tok-1","lease_duration":600}}"#,
);
const VALUE: (u16, &str) = (
    200,
    r#"{"data":{"data":{"username":"app","password":"p-7","port":5432},"metadata":{"version":1}}}"#,
);

fn config(port: u16, rest: &str) -> Config {
    let text = format!("version: 1\naddress: http://127.0.0.1:{port}\ntimeout: 1\n{rest}");
    Config::parse(&text, Path::new("/h"), None).unwrap()
}

const APPROLE: &str = "login: {kind: approle, credential: boot}\nsecrets: {db: {path: secret/apps/db}, odd: {path: secret/a b/ü}}\n";

fn ask(c: &Config, name: &str) -> Result<Option<Secret>, String> {
    let local = |n: &str| {
        let mut s = Secret::default();
        for (k, v) in [
            ("role_id", "r-1"),
            ("secret_id", "s-secret"),
            ("token", "tok-9"),
        ] {
            s.fields.insert(k.into(), SecretString::from(v));
        }
        if n == "bound" {
            s.hosts = Some(vec!["vault.example".into()]);
        }
        Ok(s)
    };
    let connect = |_: &str, h: &str, p: u16, _| TcpStream::connect((h, p));
    get(c, &SecretRef::parse(name, None).unwrap(), &connect, &local)
}

fn value(s: &Secret, f: &str) -> String {
    s.get(f).unwrap().expose_secret().to_string()
}

#[test]
fn a_secret_is_read_after_one_login() {
    let f = fake(vec![LOGIN, VALUE, VALUE]);
    let c = config(f.port, APPROLE);
    let s = ask(&c, "db").unwrap().unwrap();
    assert_eq!(
        (value(&s, "password"), value(&s, "port")),
        ("p-7".into(), "5432".into())
    );
    ask(&c, "odd").unwrap().unwrap();
    assert!(ask(&c, "typo").unwrap().is_none());
    assert_eq!(
        *f.seen.lock().unwrap(),
        [
            r#"POST /v1/auth/approle/login token= {"role_id":"r-1","secret_id":"s-secret"}"#,
            "GET /v1/secret/data/apps/db token=tok-1",
            "GET /v1/secret/data/a%20b/%C3%BC token=tok-1",
        ]
    );
}

#[test]
fn a_login_that_was_taken_back_is_made_again_once() {
    let no = (403, r#"{"errors":["permission denied"]}"#);
    let f = fake(vec![LOGIN, VALUE, no, LOGIN, VALUE, no, LOGIN, no]);
    let c = config(f.port, APPROLE);
    ask(&c, "db").unwrap();
    ask(&c, "db").unwrap();
    let e = ask(&c, "db").unwrap_err();
    assert!(e.contains("not allowed"), "{e}");
    assert_eq!(f.seen.lock().unwrap().len(), 8);
}

/// What a real OpenBao 2.7.4 answers (2026-12-31), and servers that misbehave. No message holds
/// a value or the login.
#[test]
fn every_failure_says_what_is_wrong() {
    let deleted = r#"{"data":{"data":null,"metadata":{"deletion_time":"2026-12-31T08:17:58Z"}}}"#;
    for (answers, want) in [
        (
            vec![(400, r#"{"errors":["invalid role or secret ID"]}"#)],
            "login (approle): invalid role or secret ID (400)",
        ),
        (
            vec![(200, r#"{"auth":null}"#)],
            "login (approle): answer 200",
        ),
        (
            vec![LOGIN, (404, r#"{"errors":[]}"#)],
            "secret/apps/db: there is no such secret",
        ),
        (
            vec![LOGIN, (404, deleted)],
            "secret/apps/db: its newest version is deleted",
        ),
        (
            vec![
                LOGIN,
                (
                    403,
                    r#"{"errors":["1 error occurred:\n\t* permission denied\n\n"]}"#,
                ),
            ],
            "not allowed",
        ),
        (
            vec![LOGIN, (503, r#"{"errors":["Vault is sealed"]}"#)],
            "sealed or not ready",
        ),
        (vec![(307, "")], "another address (307)"),
        (vec![LOGIN, (200, "password=p-7")], "not JSON"),
        (
            vec![LOGIN, (200, r#"{"data":{"password":"p-7"}}"#)],
            "kv: 1 or 2",
        ),
        (
            vec![LOGIN, (200, r#"{"data":{"data":{"password":["p-7"]}}}"#)],
            "field password is not a text",
        ),
        (vec![(0, "")], "no answer in 1 s"),
        (vec![(0, "x")], "no answer in 1 s"),
    ] {
        let f = fake(answers);
        let t = Instant::now();
        let e = ask(&config(f.port, APPROLE), "db").unwrap_err();
        let head = format!("secret db: vault http://127.0.0.1:{}: ", f.port);
        assert!(e.starts_with(&head) && e.contains(want), "{want}: {e}");
        assert!(
            !["p-7", "s-secret", "tok-1"].iter().any(|s| e.contains(s)),
            "{e}"
        );
        assert!(
            t.elapsed() < Duration::from_secs(3),
            "{want}: {:?}",
            t.elapsed()
        );
    }
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let e = ask(&config(closed, APPROLE), "db").unwrap_err();
    assert!(e.contains("onnection refused"), "{e}");
}

#[test]
fn other_logins_fields_and_version_1() {
    let f = fake(vec![VALUE, (200, r#"{"data":{"a":"1","b":"2"}}"#), VALUE]);
    let c = config(
        f.port,
        "login: {kind: token, credential: t}\nsecrets:\n  db: {path: secret/db, fields: {user: username}, hosts: [db.example]}\n  \
         old: {path: team/kv/x/y, mount: team/kv, kv: 1}\n  gone: {path: secret/db, fields: {user: nosuch}}\n",
    );
    let s = ask(&c, "db").unwrap().unwrap();
    assert_eq!((s.fields.len(), value(&s, "user")), (1, "app".into()));
    assert!(s.allows_host("db.example") && !s.allows_host("evil.example"));
    assert_eq!(value(&ask(&c, "old").unwrap().unwrap(), "b"), "2");
    assert!(ask(&c, "gone").unwrap_err().contains("no field nosuch"));
    assert_eq!(f.seen.lock().unwrap()[1], "GET /v1/team/kv/x/y token=tok-9");

    let f = fake(vec![VALUE]);
    let c = config(
        f.port,
        "login: {kind: agent}\nsecrets: {db: {path: secret/db}}\n",
    );
    ask(&c, "db").unwrap();
    assert_eq!(f.seen.lock().unwrap()[0], "GET /v1/secret/data/db token=");

    // a login bound to another host is not sent
    let c = config(
        1,
        "login: {kind: approle, credential: bound}\nsecrets: {db: {path: secret/db}}\n",
    );
    assert!(ask(&c, "db").unwrap_err().contains("bound to other hosts"));
}

#[test]
fn a_wrong_vault_yml_is_refused() {
    let p = |t: &str| Config::parse(t, Path::new("/h"), Some(Path::new("/u")));
    let ok = "version: 1\naddress: https://v:8200\nca: ~/ca.pem\nlogin: {kind: token, file: tok}\nsecrets: {db: {path: s/db}, db.prod: {path: s/prod}}\n";
    let c = p(ok).unwrap();
    assert_eq!(c.ca.as_deref(), Some(Path::new("/u/ca.pem")));
    assert!(
        matches!(&c.login, Login::Token { file: Some(f), .. } if Path::new(f) == Path::new("/h/tok"))
    );
    let at = |profile| {
        let r = SecretRef::parse("db", profile).unwrap();
        c.entry(&r).unwrap().path.clone()
    };
    assert_eq!(
        (at(None), at(Some("prod")), at(Some("test"))),
        ("s/db".into(), "s/prod".into(), "s/db".into())
    );
    for (from, to, want) in [
        ("https://v", "http://v", "only https"),
        ("version: 1", "version: 2", "version 2"),
        ("s/prod", "s/../sys/x", "not a path"),
        ("s/prod", "alone", "MOUNT/NAME"),
        ("{path: s/db}", "{path: s/db, password: x}", "unknown field"),
        ("{path: s/db}", "{path: s/db, kv: 3}", "kv 3"),
        (
            "{kind: token, file: tok}",
            "{kind: agent}",
            "on this computer",
        ),
        (
            "{kind: token, file: tok}",
            "{kind: token}",
            "needs credential",
        ),
        (
            "{kind: token, file: tok}",
            "{kind: magic}",
            "unknown variant",
        ),
    ] {
        let e = p(&ok.replace(from, to)).unwrap_err();
        assert!(e.contains(want), "{want}: {e}");
    }
}

#[cfg(unix)]
#[test]
fn a_file_that_others_can_write_is_refused() {
    use std::os::unix::fs::PermissionsExt as _;
    let d = tempfile::tempdir().unwrap();
    assert!(Config::load(d.path(), None).unwrap().is_none());
    let f = d.path().join("vault.yml");
    std::fs::write(
        &f,
        "version: 1\naddress: https://v\nlogin: {kind: token, file: t}\n",
    )
    .unwrap();
    let mode = |m| std::fs::set_permissions(&f, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o664);
    assert!(
        Config::load(d.path(), None)
            .unwrap_err()
            .contains("chmod 600")
    );
    mode(0o644);
    assert!(Config::load(d.path(), None).unwrap().is_some());
}
