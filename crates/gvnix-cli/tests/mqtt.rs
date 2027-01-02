//! mqtt out-ports (02 §7.1.2, a preview in release 0.1) end to end: the gvnix binary against
//! the in-process fake broker, which checks the user name and password. The password is a
//! canary that must never appear in any output.
#![cfg(target_os = "linux")]

use gvnix_mqtt::fake::{FakeBroker, Seen};
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");
const PASSWORD: &str = "mq-canary-7f3e";

struct T {
    d: tempfile::TempDir,
    b: FakeBroker,
}

impl T {
    fn new() -> T {
        let d = tempfile::tempdir().unwrap();
        let creds = d.path().join("home/creds");
        std::fs::create_dir_all(&creds).unwrap();
        std::fs::set_permissions(&creds, std::fs::Permissions::from_mode(0o700)).unwrap();
        let t = T {
            d,
            b: FakeBroker::start().unwrap(),
        };
        t.b.with(|s| s.auth = Some(("alarms".into(), PASSWORD.into())));
        t.cred("mq", PASSWORD, None);
        t
    }

    fn cred(&self, name: &str, password: &str, hosts: Option<&str>) {
        let f = self.d.path().join("home/creds").join(format!("{name}.yml"));
        let mut y = format!("username: alarms\npassword: \"{password}\"\n");
        if let Some(h) = hosts {
            y.push_str(&format!("hosts: [{h}]\n"));
        }
        std::fs::write(&f, y).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    /// `mqtt://127.0.0.1:PORT/TOPIC?cred=mq` on the fake.
    fn uri(&self, topic: &str) -> String {
        format!("{}/{topic}?cred=mq", self.b.url())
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
            !out.contains(PASSWORD) && !err.contains(PASSWORD),
            "the password leaked: {out}{err}"
        );
        (out, err, o.status.code().unwrap_or(-1))
    }

    fn seen(&self) -> Vec<(String, String)> {
        self.b
            .messages()
            .into_iter()
            .map(|Seen { topic, payload, .. }| (topic, String::from_utf8(payload).unwrap()))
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
    let (out, err, code) = t.run(&["seq", "3", "--port", &format!("out={}", t.uri("t/n"))]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    assert_eq!(t.seen(), pairs(&[("t/n", "1"), ("t/n", "2"), ("t/n", "3")]));
    let m = t.b.messages();
    assert!(m.iter().all(|m| m.qos == 1 && !m.retain && !m.dup));
    t.b.with(|s| assert_eq!(s.connects.len(), 1));
}

#[test]
fn matching_rows_go_to_a_topic_named_by_their_fields() {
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
        &format!("out={}", t.uri("alarms/{host}/disk")),
    ]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    assert_eq!(
        t.seen(),
        pairs(&[
            (
                "alarms/web1/disk",
                r#"{"host":"web1","mount":"/","use_pct":"95"}"#
            ),
            (
                "alarms/db1/disk",
                r#"{"host":"db1","mount":"/","use_pct":"91"}"#
            ),
        ])
    );
}

#[test]
fn a_template_payload_and_qos0_retain() {
    let t = T::new();
    std::fs::write(t.d.path().join("d.csv"), "host,use_pct\nweb1,95\n").unwrap();
    let uri = format!(
        "out={}&qos=0&retain=true&format=fmt:{{host}} at {{use_pct}}%",
        t.uri("a/{host}")
    );
    let (out, err, code) = t.run(&["from", "csv", "d.csv", "--port", &uri]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    // QoS 0 is not acknowledged: the broker may still be reading when gvnix exits
    for _ in 0..100 {
        if !t.b.messages().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(t.seen(), pairs(&[("a/web1", "web1 at 95%")]));
    let m = &t.b.messages()[0];
    assert_eq!((m.qos, m.retain), (0, true));
}

#[test]
fn a_field_value_that_would_be_a_wildcard_fails_the_stage() {
    let t = T::new();
    std::fs::write(t.d.path().join("d.csv"), "host\nok\nbad+\n").unwrap();
    let (_, err, code) = t.run(&[
        "from",
        "csv",
        "d.csv",
        "--port",
        &format!("out={}", t.uri("a/{host}")),
    ]);
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("topic 'a/bad+' has a wildcard (+ or #)"),
        "{err}"
    );
    // the batch is checked before it is sent: nothing reached a wildcard topic
    assert!(t.seen().iter().all(|(t, _)| !t.contains('+')));
}

#[test]
fn a_wrong_password_is_reported_and_never_shown() {
    let t = T::new();
    t.cred("bad", "not-the-password-x9", None);
    let uri = format!("out={}/t?cred=bad", t.b.url());
    let (_, err, code) = t.run(&["seq", "1", "--port", &uri]);
    assert_eq!(code, 1);
    assert_eq!(
        err.trim_end(),
        format!(
            "seq: --port out: write error: {}: the broker refused the connection: bad user name \
             or password",
            t.b.url()
        )
    );
    assert!(!err.contains("not-the-password-x9"));
    assert!(t.seen().is_empty());
}

#[test]
fn a_credential_bound_to_another_host_is_not_sent() {
    let t = T::new();
    t.cred("elsewhere", PASSWORD, Some("mq.example.com"));
    let uri = format!("out={}/t?cred=elsewhere", t.b.url());
    let (_, err, code) = t.run(&["seq", "1", "--port", &uri]);
    assert_eq!(code, 1);
    assert!(
        err.contains("bound to mq.example.com; not sent to 127.0.0.1"),
        "{err}"
    );
    t.b.with(|s| assert!(s.connects.is_empty() && s.refused == 0));
}

#[test]
fn a_dropped_connection_is_resumed_once() {
    let t = T::new();
    t.b.with(|s| s.drop_after = Some(2));
    let (_, err, code) = t.run(&["seq", "4", "--port", &format!("out={}", t.uri("t"))]);
    assert_eq!((err.as_str(), code), ("", 0));
    let got: Vec<String> = t.seen().into_iter().map(|(_, p)| p).collect();
    for n in ["1", "2", "3", "4"] {
        assert!(got.contains(&n.to_string()), "{got:?}");
    }
    t.b.with(|s| assert_eq!(s.connects.len(), 2));
}

#[test]
fn a_profile_and_explain() {
    let t = T::new();
    let dir = t.d.path().join("home/ports/mqtt");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("al.yml"),
        format!(
            "kind: mqtt\nversion: 1\nbroker: {}\ntopic: alarms/{{host}}\ncredential: \"@cred:mq\"\n",
            t.b.url()
        ),
    )
    .unwrap();
    std::fs::write(t.d.path().join("d.csv"), "host\nweb1\n").unwrap();
    let (out, err, code) = t.run(&["from", "csv", "d.csv", "--port", "out=@mqtt/al"]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    assert_eq!(t.seen(), pairs(&[("alarms/web1", r#"{"host":"web1"}"#)]));
    let (out, _, code) = t.run(&["explain", "from csv d.csv --port out=@mqtt/al"]);
    assert_eq!(code, 0, "{out}");
    let want = format!("mqtt.publish (Write) host {}/alarms/{{host}}", t.b.url());
    assert!(out.contains(&want), "{out}");
}

#[test]
fn error_ports_and_inputs_are_refused() {
    let t = T::new();
    let (_, err, code) = t.run(&["seq", "1", "--port", &format!("err={}", t.uri("t"))]);
    assert_eq!(code, 2);
    assert!(
        err.contains("an MQTT port takes a stage's rows, not its error records"),
        "{err}"
    );
    let (_, err, code) = t.run(&["cat", "--port", &format!("in={}", t.uri("t"))]);
    assert_eq!(code, 2);
    assert!(
        err.contains("--port in: takes a file, an s3:// object"),
        "{err}"
    );
}

impl T {
    /// `gvnix retry --every 200ms true` publishing its state changes to `health/web-1` with
    /// a will (api-0.135, F34), started in the background.
    fn watcher(&self) -> std::process::Child {
        let uri = format!(
            "out={}&retain=true&keepalive=5&format=jsonl&will=%7B%22state%22%3A%22unknown%22%7D",
            self.uri("health/web-1")
        );
        Command::new(GVNIX)
            .args(["retry", "--every", "200ms", "--port", &uri, "true"])
            .current_dir(self.d.path())
            .env("GVNIX_HOME", self.d.path().join("home"))
            .env_remove("GVNIX_PROFILE")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn wait_for(&self, what: &str, n: usize) {
        let t0 = std::time::Instant::now();
        while self.b.messages().len() < n {
            assert!(t0.elapsed().as_secs() < 10, "timed out waiting for {what}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

#[test]
fn a_watcher_killed_hard_leaves_its_will() {
    let t = T::new();
    let mut w = t.watcher();
    t.wait_for("the healthy row", 1);
    t.b.with(|s| {
        assert_eq!(s.keepalives, [5]);
        let will = s.wills[0].clone().expect("a will");
        assert_eq!(
            (will.topic.as_str(), will.payload.as_slice(), will.retain),
            ("health/web-1", br#"{"state":"unknown"}"#.as_slice(), true)
        );
    });
    // SIGKILL: no goodbye, so the broker publishes the will
    w.kill().unwrap();
    w.wait().unwrap();
    t.wait_for("the will", 2);
    let got = t.seen();
    assert!(got[0].1.contains(r#""state":"healthy""#), "{got:?}");
    assert_eq!(
        got[1],
        ("health/web-1".into(), r#"{"state":"unknown"}"#.into())
    );
}

#[test]
fn a_will_needs_a_fixed_topic() {
    let t = T::new();
    std::fs::write(t.d.path().join("d.csv"), "host\nweb1\n").unwrap();
    let uri = format!("out={}&will=gone", t.uri("a/{host}"));
    let (_, err, code) = t.run(&["from", "csv", "d.csv", "--port", &uri]);
    assert_ne!(code, 0);
    assert!(
        err.contains("will= needs a topic without {field}s"),
        "{err}"
    );
}

#[test]
fn a_watcher_stopped_politely_leaves_no_will() {
    let t = T::new();
    let w = t.watcher();
    t.wait_for("the healthy row", 1);
    let pid = w.id().to_string();
    let st = Command::new("kill").args(["-TERM", &pid]).status().unwrap();
    assert!(st.success());
    let o = w.wait_with_output().unwrap();
    assert_eq!(
        o.status.code(),
        Some(143),
        "{:?} {}",
        o.status,
        String::from_utf8_lossy(&o.stderr)
    );
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(
        t.seen().iter().all(|(_, p)| !p.contains("unknown")),
        "{:?}",
        t.seen()
    );
    // the last word is the watcher's own: retained, it replaces "healthy" for new readers
    let last = t.seen().last().cloned().unwrap();
    assert!(last.1.contains("\"state\":\"stopped\""), "{last:?}");
    assert!(last.1.contains("SIGTERM"), "{last:?}");
    t.b.with(|s| assert_eq!(s.disconnects, 1));
}
