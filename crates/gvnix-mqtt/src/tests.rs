use crate::fake::FakeBroker;
use crate::{Config, Message, Publisher, Qos, Will, valid_topic};
use std::sync::Arc;

fn cfg(b: &FakeBroker, qos: Qos, auth: Option<(&str, &str)>) -> Config {
    Config {
        endpoint: gvnix_s3::Endpoint {
            https: false,
            host: "127.0.0.1".into(),
            port: b.port(),
        },
        connector: Arc::new(|h: &str, p: u16| std::net::TcpStream::connect((h, p))),
        ca_pem: None,
        client_id: "gvnix-test".into(),
        username: auth.map(|a| a.0.to_string()),
        password: auth.map(|a| a.1.to_string().into()),
        qos,
        retain: false,
        name: b.url(),
        will: None,
        keepalive: 0,
    }
}

fn msgs(n: usize) -> Vec<Message> {
    (0..n)
        .map(|i| Message {
            topic: format!("alarms/h{i}"),
            payload: format!("{{\"n\":{i}}}").into_bytes(),
        })
        .collect()
}

#[test]
fn qos1_messages_are_acknowledged_and_the_session_ends_with_disconnect() {
    let b = FakeBroker::start().unwrap();
    b.with(|s| s.auth = Some(("u".into(), "p".into())));
    let mut p = Publisher::new(cfg(&b, Qos::AtLeastOnce, Some(("u", "p"))));
    p.publish(&msgs(3)).unwrap();
    p.publish(&msgs(1)).unwrap();
    drop(p);
    let seen = b.messages();
    assert_eq!(seen.len(), 4);
    assert_eq!(seen[1].topic, "alarms/h1");
    assert_eq!(seen[1].payload, b"{\"n\":1}");
    assert!(seen.iter().all(|m| m.qos == 1 && !m.dup && !m.retain));
    // one connection for both batches, ended politely
    std::thread::sleep(std::time::Duration::from_millis(50));
    b.with(|s| {
        assert_eq!(
            s.connects,
            [("gvnix-test".to_string(), Some("u".to_string()))]
        );
        assert_eq!(s.disconnects, 1);
    });
}

#[test]
fn a_wrong_password_is_named_and_never_shown() {
    let b = FakeBroker::start().unwrap();
    b.with(|s| s.auth = Some(("u".into(), "right".into())));
    let e = Publisher::new(cfg(&b, Qos::AtLeastOnce, Some(("u", "wrong-secret"))))
        .publish(&msgs(1))
        .unwrap_err()
        .to_string();
    assert_eq!(
        e,
        format!(
            "{}: the broker refused the connection: bad user name or password",
            b.url()
        )
    );
    assert!(!e.contains("wrong-secret"));
    assert!(b.messages().is_empty());
}

#[test]
fn a_dropped_connection_is_opened_again_and_the_rest_sent_with_dup() {
    let b = FakeBroker::start().unwrap();
    // the broker takes 2 of 5, then closes without acknowledging the 2nd
    b.with(|s| s.drop_after = Some(2));
    let mut p = Publisher::new(cfg(&b, Qos::AtLeastOnce, None));
    p.publish(&msgs(5)).unwrap();
    let seen = b.messages();
    let topics: Vec<&str> = seen.iter().map(|m| m.topic.as_str()).collect();
    // at least once: every message arrived; the resent ones carry DUP
    for i in 0..5 {
        assert!(
            topics.contains(&format!("alarms/h{i}").as_str()),
            "{topics:?}"
        );
    }
    assert!(seen[2..].iter().all(|m| m.dup), "{seen:?}");
    b.with(|s| assert_eq!(s.connects.len(), 2));
}

#[test]
fn a_second_failure_is_the_error() {
    let b = FakeBroker::start().unwrap();
    let mut p = Publisher::new(cfg(&b, Qos::AtLeastOnce, None));
    p.publish(&msgs(1)).unwrap();
    // the broker goes away entirely
    let mut c = cfg(&b, Qos::AtLeastOnce, None);
    c.endpoint.port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let e = Publisher::new(c).publish(&msgs(1)).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::ConnectionRefused, "{e}");
}

#[test]
fn qos0_is_sent_without_waiting() {
    let b = FakeBroker::start().unwrap();
    let mut p = Publisher::new(cfg(&b, Qos::AtMostOnce, None));
    p.publish(&msgs(2)).unwrap();
    drop(p);
    std::thread::sleep(std::time::Duration::from_millis(50));
    let seen = b.messages();
    assert_eq!(seen.len(), 2);
    assert!(seen.iter().all(|m| m.qos == 0));
}

#[test]
fn wildcards_and_empty_topics_are_refused_before_anything_is_sent() {
    for (t, why) in [
        ("", "is empty"),
        ("a/+/b", "wildcard"),
        ("a/#", "wildcard"),
        ("a\0b", "NUL"),
    ] {
        assert!(valid_topic(t).unwrap_err().contains(why), "{t:?}");
    }
    assert!(valid_topic("alarms/web1/disk").is_ok());
    let b = FakeBroker::start().unwrap();
    let mut m = msgs(2);
    m[1].topic = "alarms/+".into();
    let e = Publisher::new(cfg(&b, Qos::AtLeastOnce, None))
        .publish(&m)
        .unwrap_err();
    assert!(
        e.to_string().contains("topic 'alarms/+' has a wildcard"),
        "{e}"
    );
    assert!(b.messages().is_empty());
}

#[test]
fn packet_lengths_use_the_variable_length_encoding() {
    let p = crate::packet::publish("t", &[b'x'; 200], 0, false, false, 0);
    // 2 + 1 (topic) + 200 = 203 = 0xCB 0x01
    assert_eq!(&p[..3], &[0x30, 0xCB, 0x01]);
    let (first, body) = crate::packet::read(&mut &p[..], 1 << 20).unwrap();
    assert_eq!(first, 0x30);
    assert_eq!(body.len(), 203);
}

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let t = std::time::Instant::now();
    while !ok() {
        assert!(
            t.elapsed() < std::time::Duration::from_secs(10),
            "timed out: {what}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn health(b: &FakeBroker, keepalive: u16) -> Config {
    Config {
        retain: true,
        will: Some(Will {
            topic: "health/web-1".into(),
            payload: b"{\"state\":\"unknown\"}".to_vec(),
        }),
        keepalive,
        ..cfg(b, Qos::AtLeastOnce, None)
    }
}

fn state(s: &str) -> Message {
    Message {
        topic: "health/web-1".into(),
        payload: format!("{{\"state\":\"{s}\"}}").into_bytes(),
    }
}

#[test]
fn connect_carries_the_will_and_the_keepalive() {
    let b = FakeBroker::start().unwrap();
    let mut p = Publisher::new(health(&b, 30));
    p.publish(&[state("healthy")]).unwrap();
    b.with(|s| {
        assert_eq!(s.keepalives, [30]);
        let w = s.wills[0].clone().expect("a will");
        assert_eq!(w.topic, "health/web-1");
        assert_eq!(w.payload, b"{\"state\":\"unknown\"}");
        assert!(w.retain && w.qos == 1);
    });
    drop(p);
    // a polite end: the broker discards the will
    std::thread::sleep(std::time::Duration::from_millis(100));
    let seen = b.messages();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].payload, b"{\"state\":\"healthy\"}");
}

#[test]
fn an_idle_connection_is_kept_open_by_pings() {
    let b = FakeBroker::start().unwrap();
    let mut p = Publisher::new(health(&b, 1));
    p.publish(&[state("healthy")]).unwrap();
    wait_until("two pings", || b.with(|s| s.pings >= 2));
    b.with(|s| assert_eq!(s.connects.len(), 1, "one connection"));
    drop(p);
}

#[test]
fn after_a_lost_connection_the_current_state_replaces_the_will() {
    let b = FakeBroker::start().unwrap();
    b.with(|s| s.drop_on_ping = Some(1));
    let mut p = Publisher::new(health(&b, 1));
    p.publish(&[state("healthy")]).unwrap();
    // the broker drops the connection at the first ping and publishes the will; the
    // pinger connects again and sends the last retained state once more
    wait_until("the state sent again", || b.messages().len() >= 3);
    let seen: Vec<String> = b
        .messages()
        .iter()
        .map(|m| String::from_utf8_lossy(&m.payload).into_owned())
        .collect();
    assert_eq!(
        seen[..3],
        [
            "{\"state\":\"healthy\"}",
            "{\"state\":\"unknown\"}",
            "{\"state\":\"healthy\"}"
        ]
    );
    assert!(b.messages()[2].retain);
    b.with(|s| assert_eq!(s.connects.len(), 2));
    drop(p);
}

#[test]
fn without_a_keepalive_there_is_no_pinger() {
    let b = FakeBroker::start().unwrap();
    let mut p = Publisher::new(cfg(&b, Qos::AtLeastOnce, None));
    p.publish(&msgs(1)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(700));
    b.with(|s| {
        assert_eq!(s.pings, 0);
        assert_eq!(s.keepalives, [0]);
        assert_eq!(s.wills, [None]);
    });
}
