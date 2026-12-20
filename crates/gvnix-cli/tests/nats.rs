//! nats ports (02 §7.1.3, a preview in release 0.1) end to end: the gvnix binary against
//! the in-process fake server (clear text, so a credential needs `tls=false`), which checks
//! the user name and password. The password is a canary that must never appear in any
//! output.
#![cfg(target_os = "linux")]

use gvnix_nats::fake::FakeServer;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");
const PASSWORD: &str = "nats-canary-41c9";

struct T {
    d: tempfile::TempDir,
    s: FakeServer,
}

impl T {
    fn new() -> T {
        let d = tempfile::tempdir().unwrap();
        let creds = d.path().join("home/creds");
        std::fs::create_dir_all(&creds).unwrap();
        std::fs::set_permissions(&creds, std::fs::Permissions::from_mode(0o700)).unwrap();
        let t = T {
            d,
            s: FakeServer::start().unwrap(),
        };
        t.s.with(|s| {
            s.user = Some(("alarms".into(), PASSWORD.into()));
            s.streams = vec![
                ("ALARMS".into(), "alarms.".into()),
                ("KV_health".into(), "$KV.health.".into()),
            ];
        });
        t.cred("n", PASSWORD);
        t
    }

    fn cred(&self, name: &str, password: &str) {
        let f = self.d.path().join("home/creds").join(format!("{name}.yml"));
        std::fs::write(&f, format!("username: alarms\npassword: \"{password}\"\n")).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    /// `nats://127.0.0.1:PORT/SUBJECT?cred=n&tls=false` on the fake.
    fn uri(&self, subject: &str) -> String {
        format!("{}/{subject}?cred=n&tls=false", self.s.url())
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(GVNIX);
        c.args(args)
            .current_dir(self.d.path())
            .env("GVNIX_HOME", self.d.path().join("home"))
            .env_remove("GVNIX_PROFILE");
        c
    }

    fn run(&self, args: &[&str]) -> (String, String, i32) {
        let o = self.cmd(args).output().unwrap();
        let (out, err) = (
            String::from_utf8_lossy(&o.stdout).into_owned(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        );
        assert!(
            !out.contains(PASSWORD) && !err.contains(PASSWORD),
            "the password leaked: {out}{err}"
        );
        (out, err, o.status.code().unwrap_or(-1))
    }

    fn seen(&self) -> Vec<(String, String)> {
        self.s
            .published()
            .into_iter()
            .map(|m| (m.subject, String::from_utf8(m.payload).unwrap()))
            .collect()
    }
}

fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

#[test]
fn text_lines_are_one_message_each() {
    let t = T::new();
    let (out, err, code) = t.run(&["seq", "3", "--port", &format!("out={}", t.uri("t.n"))]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    assert_eq!(t.seen(), pairs(&[("t.n", "1"), ("t.n", "2"), ("t.n", "3")]));
    t.s.with(|s| assert_eq!(s.connects.len(), 1));
}

#[test]
fn matching_rows_go_to_a_subject_named_by_their_fields() {
    let t = T::new();
    std::fs::write(
        t.d.path().join("disks.csv"),
        "host,mount,use_pct\nweb1,/,95\nweb1,/1,40\ndb1,/,91\n",
    )
    .unwrap();
    let (out, err, code) = t.run(&[
        "from",
        "csv",
        "disks.csv",
        "--sql",
        "WHERE CAST(use_pct AS INTEGER) > 90",
        "--port",
        &format!("out={}", t.uri("alarms.{host}.disk")),
    ]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    assert_eq!(
        t.seen(),
        pairs(&[
            (
                "alarms.web1.disk",
                r#"{"host":"web1","mount":"/","use_pct":"95"}"#
            ),
            (
                "alarms.db1.disk",
                r#"{"host":"db1","mount":"/","use_pct":"91"}"#
            ),
        ])
    );
}

#[test]
fn a_field_value_that_breaks_the_subject_fails_the_stage() {
    let t = T::new();
    std::fs::write(t.d.path().join("d.csv"), "host\nok\nbad host\n").unwrap();
    let (_, err, code) = t.run(&[
        "from",
        "csv",
        "d.csv",
        "--port",
        &format!("out={}", t.uri("a.{host}")),
    ]);
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("subject 'a.bad host' has white space or a control character"),
        "{err}"
    );
    // the batch is checked before it is sent
    assert!(t.seen().is_empty());
}

#[test]
fn a_wrong_password_is_reported_and_never_shown() {
    let t = T::new();
    t.cred("bad", "not-the-password-x9");
    let uri = format!("out={}/t?cred=bad&tls=false", t.s.url());
    let (_, err, code) = t.run(&["seq", "1", "--port", &uri]);
    assert_eq!(code, 1);
    assert_eq!(
        err.trim_end(),
        format!(
            "seq: {}: the server refused the connection: Authorization Violation",
            t.s.url()
        )
    );
    assert!(!err.contains("not-the-password-x9"));
    assert!(t.seen().is_empty());
}

#[test]
fn a_credential_is_never_sent_in_clear_text_unless_asked() {
    let t = T::new();
    let uri = format!("out={}/t?cred=n", t.s.url());
    let (_, err, code) = t.run(&["seq", "1", "--port", &uri]);
    assert_eq!(code, 1);
    assert!(err.contains("the server does not offer TLS"), "{err}");
    t.s.with(|s| assert!(s.connects.is_empty() && s.refused == 0));
}

#[test]
fn jetstream_and_key_value() {
    let t = T::new();
    let (_, err, code) = t.run(&[
        "seq",
        "2",
        "--port",
        &format!("out={}&js=true&expect_stream=ALARMS", t.uri("alarms.seq")),
    ]);
    assert_eq!((err.as_str(), code), ("", 0));
    let st: Vec<(String, String)> =
        t.s.stored()
            .into_iter()
            .map(|s| (s.subject, String::from_utf8(s.payload).unwrap()))
            .collect();
    assert_eq!(st, pairs(&[("alarms.seq", "1"), ("alarms.seq", "2")]));
    // no stream stores the subject
    let (_, err, code) = t.run(&[
        "seq",
        "1",
        "--port",
        &format!("out={}&js=true", t.uri("other.x")),
    ]);
    assert_eq!(code, 1);
    assert!(
        err.contains("no JetStream stream stores 'other.x'"),
        "{err}"
    );
    // a key-value put per row; the key from the row
    std::fs::write(t.d.path().join("h.csv"), "host,state\nweb1,ok\nweb2,bad\n").unwrap();
    let (_, err, code) = t.run(&[
        "from",
        "csv",
        "h.csv",
        "--port",
        &format!("out={}&kv=health", t.uri("{host}.web")),
    ]);
    assert_eq!((err.as_str(), code), ("", 0));
    let kv: Vec<String> =
        t.s.stored()
            .into_iter()
            .filter(|s| s.stream == "KV_health")
            .map(|s| s.subject)
            .collect();
    assert_eq!(kv, ["$KV.health.web1.web", "$KV.health.web2.web"]);
    // a key outside the key alphabet
    std::fs::write(t.d.path().join("b.csv"), "host\nweb#1\n").unwrap();
    let (_, err, code) = t.run(&[
        "from",
        "csv",
        "b.csv",
        "--port",
        &format!("out={}&kv=health", t.uri("{host}")),
    ]);
    assert_eq!(code, 1);
    assert!(err.contains("key 'web#1' has a character outside"), "{err}");
}

#[test]
fn a_subscription_is_the_first_stages_input() {
    let t = T::new();
    let mut child = t
        .cmd(&["cat", "--port", &format!("in={}&max=3", t.uri("alarms.>"))])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while t.s.subscriptions() == 0 && start.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(t.s.subscriptions(), 1);
    t.s.publish("alarms.h1", b"one");
    t.s.publish("other", b"not this");
    t.s.publish("alarms.h2.disk", b"two\n");
    t.s.publish("alarms.h3", b"three");
    t.s.publish("alarms.h4", b"past max");
    let mut out = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    let mut err = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    let st = child.wait().unwrap();
    assert_eq!(
        (out.as_str(), err.as_str(), st.code()),
        ("one\ntwo\nthree\n", "", Some(0))
    );
}

#[test]
fn an_endless_subscription_refuses_whole_input_operators() {
    let t = T::new();
    let (_, err, code) = t.run(&[
        "cat",
        "--port",
        &format!("in={}", t.uri("a.>")),
        "--sql",
        "SELECT line ORDER BY line",
    ]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("needs the whole input"), "{err}");
    // nothing ran: no connection
    t.s.with(|s| assert!(s.connects.is_empty()));
    // with max= it ends, so ORDER BY works
    let (_, err, code) = t.run(&[
        "cat",
        "--port",
        &format!("in={}&max=1&idle=1", t.uri("a.>")),
        "--sql",
        "SELECT line ORDER BY line",
    ]);
    assert_eq!((err.as_str(), code), ("", 0));
}

#[test]
fn wrong_directions_are_refused() {
    let t = T::new();
    let cases = [
        (format!("out={}", t.uri("a.*")), "has no wildcard"),
        (format!("out={}&max=3", t.uri("a")), "are for --port in="),
        (format!("in={}&js=true", t.uri("a")), "are for output ports"),
        (
            format!("in={}", t.uri("a.>.b")),
            "a wildcard inside a token",
        ),
        (
            format!("err={}", t.uri("a")),
            "takes a stage's rows, not its error records",
        ),
    ];
    for (port, why) in cases {
        let (_, err, code) = t.run(&["seq", "1", "--port", &port]);
        assert_ne!(code, 0, "{port}");
        assert!(err.contains(why), "{port}: {err}");
    }
}

#[test]
fn a_profile_and_explain() {
    let t = T::new();
    let dir = t.d.path().join("home/ports/nats");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("al.yml"),
        format!(
            "kind: nats\nversion: 1\nserver: {}\nsubject: alarms.{{host}}\ncredential: \"@cred:n\"\ntls: false\njs: true\n",
            t.s.url()
        ),
    )
    .unwrap();
    std::fs::write(t.d.path().join("d.csv"), "host\nweb1\n").unwrap();
    let (out, err, code) = t.run(&["from", "csv", "d.csv", "--port", "out=@nats/al"]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    assert_eq!(t.s.stored().len(), 1);
    let (out, _, code) = t.run(&["explain", "from csv d.csv --port out=@nats/al"]);
    assert_eq!(code, 0, "{out}");
    let want = format!("nats.publish (Write) host {}/alarms.{{host}}", t.s.url());
    assert!(out.contains(&want), "{out}");
    // quoted: the explained line is parsed as the shell would (`>` redirects)
    let (out, err, code) = t.run(&["explain", &format!("cat --port 'in={}/a.>'", t.s.url())]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("nats.subscribe (Read) host"), "{out}");
}
