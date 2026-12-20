use crate::fake::FakeServer;
use crate::*;
use secrecy::SecretString;
use std::io::Read;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn cfg(f: &FakeServer) -> Config {
    Config {
        host: "127.0.0.1".into(),
        port: f.port(),
        connector: Arc::new(|h: &str, p: u16| TcpStream::connect((h, p))),
        tls: Tls::Auto,
        ca_pem: None,
        name: "gvnix-test".into(),
        auth: Auth::None,
        timeout: Duration::from_secs(5),
        needs_headers: false,
        label: f.url(),
    }
}

fn core(f: &FakeServer) -> Publisher {
    Publisher::new(PubConfig {
        conn: cfg(f),
        mode: Mode::Core,
        heartbeat: None,
    })
}

fn js(f: &FakeServer, expect: Option<&str>, hb: Option<Duration>) -> Publisher {
    let mut c = cfg(f);
    c.needs_headers = true;
    Publisher::new(PubConfig {
        conn: c,
        mode: Mode::JetStream {
            expect_stream: expect.map(str::to_string),
        },
        heartbeat: hb,
    })
}

fn m(s: &str, p: &str) -> Message {
    Message {
        subject: s.into(),
        payload: p.as_bytes().to_vec(),
    }
}

fn wait_for(mut f: impl FnMut() -> bool) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(10) {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn core_publish_is_taken_by_the_server_before_it_returns() {
    let f = FakeServer::start().unwrap();
    let mut p = core(&f);
    p.publish(&[
        m("alarms.h1.disk", "{\"use\":91}"),
        m("alarms.h2.disk", "x"),
    ])
    .unwrap();
    // no waiting: the PONG came after both
    let got = f.published();
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].subject, "alarms.h1.disk");
    assert_eq!(got[1].payload, b"x");
    assert_eq!(
        f.with(|s| s.connects.clone()),
        [("gvnix-test".into(), None)]
    );
}

#[test]
fn bad_subjects_and_sizes_fail_before_anything_is_sent() {
    let f = FakeServer::start().unwrap();
    f.with(|s| s.max_payload = 4);
    let mut p = core(&f);
    for s in ["", "a..b", ".a", "a.", "a.*", "a.>", "a b", "a\tb"] {
        let e = p.publish(&[m("ok", "1"), m(s, "1")]).unwrap_err();
        assert!(e.to_string().contains("subject"), "{s:?}: {e}");
    }
    let e = p.publish(&[m("ok", "1"), m("big", "12345")]).unwrap_err();
    assert!(e.to_string().contains("max_payload (4)"), "{e}");
    assert!(f.published().is_empty());
}

#[test]
fn a_permission_violation_fails_with_the_servers_words() {
    let f = FakeServer::start().unwrap();
    f.with(|s| s.deny_publish = vec!["secret.".into()]);
    let mut p = core(&f);
    let e = p
        .publish(&[m("ok.a", "1"), m("secret.x", "2")])
        .unwrap_err();
    let t = e.to_string();
    assert!(t.starts_with(&f.url()), "{t}");
    assert!(
        t.contains("Permissions Violation for Publish to \"secret.x\""),
        "{t}"
    );
}

#[test]
fn a_refused_login_names_the_reason_and_never_the_password() {
    let f = FakeServer::start().unwrap();
    f.with(|s| s.user = Some(("u".into(), "right".into())));
    let mut c = cfg(&f);
    c.auth = Auth::User {
        user: "u".into(),
        pass: SecretString::from("wrong-pass-123"),
    };
    let mut p = Publisher::new(PubConfig {
        conn: c.clone(),
        mode: Mode::Core,
        heartbeat: None,
    });
    let e = p.publish(&[m("a", "1")]).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(e.to_string().contains("Authorization Violation"), "{e}");
    assert!(!e.to_string().contains("wrong-pass"), "{e}");
    c.auth = Auth::User {
        user: "u".into(),
        pass: SecretString::from("right"),
    };
    let mut p = Publisher::new(PubConfig {
        conn: c,
        mode: Mode::Core,
        heartbeat: None,
    });
    p.publish(&[m("a", "1")]).unwrap();
    // a token
    let f = FakeServer::start().unwrap();
    f.with(|s| s.token = Some("tok".into()));
    let mut c = cfg(&f);
    c.auth = Auth::Token(SecretString::from("tok"));
    let mut p = Publisher::new(PubConfig {
        conn: c,
        mode: Mode::Core,
        heartbeat: None,
    });
    p.publish(&[m("a", "1")]).unwrap();
}

#[test]
fn a_dropped_connection_is_opened_again_once() {
    let f = FakeServer::start().unwrap();
    f.with(|s| s.drop_at = Some(2));
    let mut p = core(&f);
    p.publish(&[m("a", "1"), m("b", "2"), m("c", "3")]).unwrap();
    let subs: Vec<String> = f.published().into_iter().map(|s| s.subject).collect();
    // the first connection took "a"; the second all three again
    assert_eq!(subs, ["a", "a", "b", "c"]);
    assert_eq!(f.with(|s| s.connects.len()), 2);
}

#[test]
fn tls_rules() {
    // a credential (Required) and a server without TLS: refused before CONNECT
    let f = FakeServer::start().unwrap();
    let mut c = cfg(&f);
    c.tls = Tls::Required;
    let mut p = Publisher::new(PubConfig {
        conn: c,
        mode: Mode::Core,
        heartbeat: None,
    });
    let e = p.publish(&[m("a", "1")]).unwrap_err();
    assert!(e.to_string().contains("does not offer TLS"), "{e}");
    assert!(f.with(|s| s.connects.is_empty()));
    // tls=false and a server that requires it
    let f = FakeServer::start().unwrap();
    f.with(|s| s.tls_required = true);
    let mut c = cfg(&f);
    c.tls = Tls::Off;
    let mut p = Publisher::new(PubConfig {
        conn: c,
        mode: Mode::Core,
        heartbeat: None,
    });
    let e = p.publish(&[m("a", "1")]).unwrap_err();
    assert!(e.to_string().contains("requires TLS"), "{e}");
}

#[test]
fn jetstream_needs_headers() {
    let f = FakeServer::start().unwrap();
    f.with(|s| s.no_headers = true);
    let e = js(&f, None, None).publish(&[m("a", "1")]).unwrap_err();
    assert!(e.to_string().contains("NATS 2.2"), "{e}");
}

#[test]
fn jetstream_publish_waits_for_every_acknowledgement() {
    let f = FakeServer::start().unwrap();
    f.with(|s| s.streams = vec![("ALARMS".into(), "alarms.".into())]);
    let mut p = js(&f, Some("ALARMS"), None);
    p.publish(&[m("alarms.a", "1"), m("alarms.b", "2")])
        .unwrap();
    let st = f.stored();
    assert_eq!(st.len(), 2);
    assert_eq!((st[1].seq, st[1].subject.as_str()), (2, "alarms.b"));
    let seen = f.published();
    let id = |i: usize| {
        seen[i]
            .headers
            .iter()
            .find(|(k, _)| k == "Nats-Msg-Id")
            .unwrap()
            .1
            .clone()
    };
    assert!(
        id(0).starts_with("gvnix-test-") && id(0) != id(1),
        "{seen:?}"
    );
    // a wrong stream name: the server's description
    let mut p = js(&f, Some("OTHER"), None);
    let e = p.publish(&[m("alarms.c", "3")]).unwrap_err();
    assert!(
        e.to_string()
            .contains("expected stream does not match (10060)"),
        "{e}"
    );
    // no stream: no responders
    let mut p = js(&f, None, None);
    let e = p.publish(&[m("nowhere.x", "1")]).unwrap_err();
    assert!(
        e.to_string()
            .contains("no JetStream stream stores 'nowhere.x'"),
        "{e}"
    );
    let e = p.publish(&[m("$KV.nobucket.k", "1")]).unwrap_err();
    assert!(
        e.to_string().contains("does the key-value bucket exist?"),
        "{e}"
    );
}

#[test]
fn jetstream_resend_after_a_drop_is_stored_once() {
    let f = FakeServer::start().unwrap();
    f.with(|s| {
        s.streams = vec![("ALARMS".into(), "alarms.".into())];
        s.lose_ack_at = Some(2);
    });
    let mut p = js(&f, None, None);
    p.publish(&[m("alarms.a", "1"), m("alarms.b", "2"), m("alarms.c", "3")])
        .unwrap();
    // "b" was stored but its acknowledgement lost: sent again with its id, a duplicate
    let st: Vec<String> = f.stored().into_iter().map(|s| s.subject).collect();
    assert_eq!(st, ["alarms.a", "alarms.b", "alarms.c"]);
    let subs: Vec<String> = f.published().into_iter().map(|s| s.subject).collect();
    assert_eq!(subs, ["alarms.a", "alarms.b", "alarms.b", "alarms.c"]);
}

#[test]
fn a_stuck_stream_is_a_dead_connection_then_the_error() {
    let f = FakeServer::start().unwrap();
    f.with(|s| {
        s.streams = vec![("ALARMS".into(), "alarms.".into())];
        s.no_ack = true;
    });
    let mut c = cfg(&f);
    c.needs_headers = true;
    c.timeout = Duration::from_millis(300);
    let mut p = Publisher::new(PubConfig {
        conn: c,
        mode: Mode::JetStream {
            expect_stream: None,
        },
        heartbeat: None,
    });
    let t = Instant::now();
    let e = p.publish(&[m("alarms.a", "1")]).unwrap_err();
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    assert!(
        matches!(
            e.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ),
        "{e:?}"
    );
    assert_eq!(f.with(|s| s.connects.len()), 2);
}

#[test]
fn the_keeper_answers_the_servers_pings_while_idle() {
    let f = FakeServer::start().unwrap();
    let mut p = core(&f);
    p.publish(&[m("a", "1")]).unwrap();
    f.ping_all();
    // the keeper polls every 5 s without a heartbeat
    assert!(wait_for(|| f.with(|s| s.pongs) >= 1));
    p.publish(&[m("b", "2")]).unwrap();
    assert_eq!(f.with(|s| s.connects.len()), 1);
}

#[test]
fn a_heartbeat_puts_the_last_value_of_each_key_again() {
    let f = FakeServer::start().unwrap();
    f.with(|s| s.streams = vec![("KV_health".into(), "$KV.health.".into())]);
    let mut p = js(&f, None, Some(Duration::from_millis(600)));
    p.publish(&[
        m("$KV.health.h1", "bad"),
        m("$KV.health.h1", "good"),
        m("$KV.health.h2", "ok"),
    ])
    .unwrap();
    assert!(wait_for(|| f.stored().len() >= 5));
    let st = f.stored();
    let again: Vec<(String, Vec<u8>)> = st[3..]
        .iter()
        .map(|s| (s.subject.clone(), s.payload.clone()))
        .collect();
    assert!(
        again.contains(&("$KV.health.h1".into(), b"good".to_vec())),
        "{again:?}"
    );
    assert!(
        again.contains(&("$KV.health.h2".into(), b"ok".to_vec())),
        "{again:?}"
    );
    assert!(!again.iter().any(|(_, p)| p == b"bad"));
    p.close();
    let n = f.stored().len();
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(f.stored().len(), n, "no heartbeat after close");
}

fn sub(
    f: &FakeServer,
    subject: &str,
    tweak: impl FnOnce(&mut SubConfig),
) -> std::io::Result<Subscriber> {
    let mut c = SubConfig {
        conn: cfg(f),
        subject: subject.into(),
        queue: None,
        max: None,
        idle: None,
        run_for: None,
        cancel: Arc::new(AtomicBool::new(false)),
    };
    tweak(&mut c);
    Subscriber::new(c)
}

#[test]
fn a_subscription_reads_messages_as_lines_up_to_max() {
    let f = FakeServer::start().unwrap();
    let mut s = sub(&f, "alarms.>", |c| c.max = Some(3)).unwrap();
    f.publish("alarms.h1.disk", b"{\"a\":1}");
    f.publish("other", b"no");
    f.publish("alarms.h2", b"two\n");
    f.publish("alarms.h3", b"");
    f.publish("alarms.h4", b"past max");
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    assert_eq!(out, "{\"a\":1}\ntwo\n\n");
}

#[test]
fn a_subscription_ends_when_idle_or_cancelled() {
    let f = FakeServer::start().unwrap();
    let mut s = sub(&f, "a.*", |c| c.idle = Some(Duration::from_millis(300))).unwrap();
    f.publish("a.b", b"1");
    let t = Instant::now();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    assert_eq!(out, "1\n");
    assert!(t.elapsed() < Duration::from_secs(3));
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    let mut s = sub(&f, "a.*", |c| c.cancel = c2).unwrap();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    assert_eq!(out, "");
    assert!(wait_for(|| f.subscriptions() == 0));
}

#[test]
fn a_subscription_comes_back_after_the_server_drops_it() {
    let f = FakeServer::start().unwrap();
    let mut s = sub(&f, "x", |c| c.max = Some(2)).unwrap();
    f.publish("x", b"1");
    let mut b = [0u8; 2];
    s.read_exact(&mut b).unwrap();
    f.kill_all();
    assert!(wait_for(|| f.subscriptions() == 0));
    // the subscriber notices on its next read, waits 1 s, connects and subscribes again
    let h = std::thread::spawn(move || {
        let mut out = String::new();
        s.read_to_string(&mut out).map(|_| out)
    });
    assert!(wait_for(|| f.subscriptions() == 1));
    f.publish("x", b"2");
    assert_eq!(h.join().unwrap().unwrap(), "2\n");
    assert_eq!(f.with(|s| s.connects.len()), 2);
}

#[test]
fn a_refused_subscription_fails_at_once() {
    let f = FakeServer::start().unwrap();
    f.with(|s| s.deny_subscribe = vec!["secret".into()]);
    let e = sub(&f, "secret.>", |_| {}).err().unwrap();
    assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(
        e.to_string()
            .contains("Permissions Violation for Subscription"),
        "{e}"
    );
    for bad in ["a.>.b", "a*", "a..b", "", "a b"] {
        assert!(sub(&f, bad, |_| {}).is_err(), "{bad:?}");
    }
    assert!(sub(&f, "ok", |c| c.queue = Some("g*".into())).is_err());
}

#[test]
fn validators() {
    assert!(valid_key("h1.web").is_ok());
    assert!(valid_key("a/b_c=d-e").is_ok());
    for k in ["", ".a", "a.", "a..b", "a b", "_kvx", "a*"] {
        assert!(valid_key(k).is_err(), "{k:?}");
    }
    assert!(valid_bucket("health_1-x").is_ok());
    assert!(valid_bucket("a.b").is_err());
    assert!(valid_filter("a.*.c").is_ok() && valid_filter(">").is_ok());
    assert!(fake::matches("a.>", "a.b.c") && !fake::matches("a.>", "a"));
    assert!(fake::matches("a.*.c", "a.b.c") && !fake::matches("a.*", "a.b.c"));
    assert_eq!(nuid().len(), 12);
}

/// Against a real server (tools/nats): `GVNIX_NATS_REAL=host:port GVNIX_NATS_CA=ca.pem
/// GVNIX_NATS_CRED=creds.yml cargo test -p gvnix-nats real_server -- --ignored`. Needs the
/// stream ALARMS on `alarms.>` and the bucket `health`.
#[test]
#[ignore = "needs a real nats-server"]
fn real_server() {
    let hp = std::env::var("GVNIX_NATS_REAL").unwrap();
    let (host, port) = hp.rsplit_once(':').unwrap();
    let cred = std::fs::read_to_string(std::env::var("GVNIX_NATS_CRED").unwrap()).unwrap();
    let field = |k: &str| {
        cred.lines()
            .find_map(|l| l.strip_prefix(&format!("{k}:")))
            .map(|v| v.trim().trim_matches('"').trim_matches('\'').to_string())
            .unwrap()
    };
    let c = Config {
        host: host.into(),
        port: port.parse().unwrap(),
        connector: Arc::new(|h: &str, p: u16| TcpStream::connect((h, p))),
        tls: Tls::Required,
        ca_pem: Some(std::fs::read(std::env::var("GVNIX_NATS_CA").unwrap()).unwrap()),
        name: "gvnix-real-test".into(),
        auth: Auth::User {
            user: field("username"),
            pass: SecretString::from(field("password")),
        },
        timeout: Duration::from_secs(5),
        needs_headers: true,
        label: format!("nats://{hp}"),
    };
    let mut s = Subscriber::new(SubConfig {
        conn: c.clone(),
        subject: "gvnixtest.>".into(),
        queue: None,
        max: Some(2),
        idle: Some(Duration::from_secs(5)),
        run_for: None,
        cancel: Arc::new(AtomicBool::new(false)),
    })
    .unwrap();
    let mut p = Publisher::new(PubConfig {
        conn: c.clone(),
        mode: Mode::Core,
        heartbeat: None,
    });
    p.publish(&[m("gvnixtest.a", "one"), m("gvnixtest.b", "two")])
        .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    assert_eq!(out, "one\ntwo\n");
    let mut p = Publisher::new(PubConfig {
        conn: c.clone(),
        mode: Mode::JetStream {
            expect_stream: Some("ALARMS".into()),
        },
        heartbeat: None,
    });
    p.publish(&[m("alarms.gvnixtest", "{\"x\":1}")]).unwrap();
    p.publish(&[m("$KV.health.gvnixtest", "{\"state\":\"ok\"}")])
        .unwrap_err();
    let mut p = Publisher::new(PubConfig {
        conn: c.clone(),
        mode: Mode::JetStream {
            expect_stream: None,
        },
        heartbeat: None,
    });
    p.publish(&[m("$KV.health.gvnixtest", "{\"state\":\"ok\"}")])
        .unwrap();
    let e = p.publish(&[m("nostream.gvnixtest", "1")]).unwrap_err();
    assert!(e.to_string().contains("no JetStream stream"), "{e}");
    eprintln!("real server: all ok");
}
