//! The client against the in-process fake S3.

use crate::fake::{self, FakeS3};
use crate::{Client, Config, Connector, Credentials, Endpoint};
use secrecy::SecretString;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

fn creds(secret: &str) -> Credentials {
    Credentials {
        access_key_id: fake::ACCESS_KEY.into(),
        secret_access_key: SecretString::from(secret.to_string()),
        session_token: None,
    }
}

/// A client for the fake; `seen` records every (host, port) the connector was asked for.
fn client(f: &FakeS3, path_style: bool) -> (Client, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s2 = seen.clone();
    let addr = f.addr;
    let connector: Connector = Arc::new(move |host: &str, port: u16| {
        s2.lock().unwrap().push(format!("{host}:{port}"));
        std::net::TcpStream::connect(addr)
    });
    let cfg = Config {
        endpoint: Endpoint::parse(&f.endpoint()).unwrap(),
        region: fake::REGION.into(),
        path_style,
        credentials: creds(fake::SECRET_KEY),
        connector,
        part_size: crate::client::MIN_PART,
        tries: 3,
        ca_pem: None,
    };
    (Client::new(cfg), seen)
}

fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 251) as u8).collect()
}

#[test]
fn get_reads_the_object_and_connects_only_through_the_connector() {
    let f = FakeS3::start().unwrap();
    f.put_object("b", "dir/a b+é.txt", b"hello\n");
    for path_style in [true, false] {
        let (c, seen) = client(&f, path_style);
        let mut out = String::new();
        c.get("b", "dir/a b+é.txt")
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(out, "hello\n");
        let port = f.addr.port();
        let want = if path_style {
            format!("127.0.0.1:{port}")
        } else {
            format!("b.127.0.0.1:{port}")
        };
        assert_eq!(*seen.lock().unwrap(), vec![want]);
    }
}

#[test]
fn errors_name_the_object_and_the_s3_code() {
    let f = FakeS3::start().unwrap();
    let (c, _) = client(&f, true);
    let e = c.get("b", "nope").err().unwrap();
    assert_eq!(e.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(e.to_string(), "s3://b/nope: NoSuchKey: fake: NoSuchKey");
    // a wrong secret: the fake's signature check refuses it
    f.put_object("b", "k", b"x");
    let (mut c2, _) = client(&f, true);
    let mut cfg = c2.config().clone();
    cfg.credentials = creds("wrong");
    c2 = Client::new(cfg);
    let e = c2.get("b", "k").err().unwrap();
    assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(e.to_string().contains("SignatureDoesNotMatch"), "{e}");
}

#[test]
fn a_dropped_get_is_resumed_from_its_offset() {
    let f = FakeS3::start().unwrap();
    let d = data(3 << 20);
    f.put_object("b", "big", &d);
    f.with(|s| s.faults.cut_get_after = Some(1 << 20));
    let (c, _) = client(&f, true);
    let mut out = Vec::new();
    c.get("b", "big").unwrap().read_to_end(&mut out).unwrap();
    assert_eq!(out.len(), d.len());
    assert!(out == d);
    let log = f.with(|s| s.log.clone());
    assert_eq!(log.len(), 2, "{log:?}");
}

#[test]
fn an_object_changed_while_read_is_an_error() {
    let f = FakeS3::start().unwrap();
    f.put_object("b", "big", &data(2 << 20));
    f.with(|s| {
        s.faults.cut_get_after = Some(4096);
        s.faults.replace_after_cut = Some(b"other".to_vec());
    });
    let (c, _) = client(&f, true);
    let mut out = Vec::new();
    let e = c
        .get("b", "big")
        .unwrap()
        .read_to_end(&mut out)
        .unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(
        e.to_string(),
        "s3://b/big: the object changed while it was read"
    );
}

#[test]
fn a_small_object_is_one_put_and_visible_only_after_finish() {
    let f = FakeS3::start().unwrap();
    let (c, _) = client(&f, true);
    let mut w = c.put("b", "small", Some("text/plain"));
    w.write_all(b"row 1\n").unwrap();
    w.flush().unwrap();
    assert_eq!(f.object("b", "small"), None, "flush must not commit");
    w.finish().unwrap();
    assert_eq!(f.object("b", "small").unwrap(), b"row 1\n");
    assert_eq!(f.with(|s| s.log.len()), 1);
}

#[test]
fn a_large_object_is_a_multipart_upload_with_a_retried_part() {
    let f = FakeS3::start().unwrap();
    f.with(|s| s.faults.fail_parts = 1);
    let (c, _) = client(&f, true);
    let d = data(12 << 20);
    let mut w = c.put("b", "large", None);
    for ch in d.chunks(100_000) {
        w.write_all(ch).unwrap();
    }
    assert_eq!(f.object("b", "large"), None);
    w.finish().unwrap();
    assert!(f.object("b", "large").unwrap() == d);
    let log = f.with(|s| s.log.clone());
    // create, part 1 (500), part 1, part 2, last part 3, complete
    assert_eq!(log.len(), 6, "{log:?}");
    assert!(log[0].starts_with("POST /b/large?uploads"), "{log:?}");
    assert!(log[5].starts_with("POST /b/large?uploadId="), "{log:?}");
}

#[test]
fn an_unfinished_upload_is_aborted_when_dropped() {
    let f = FakeS3::start().unwrap();
    let (c, _) = client(&f, true);
    {
        let mut w = c.put("b", "partial", None);
        w.write_all(&data(6 << 20)).unwrap();
        // the stage failed: the writer is dropped without finish
    }
    assert_eq!(f.object("b", "partial"), None);
    f.with(|s| {
        assert_eq!(s.aborted.len(), 1);
        assert!(s.uploads.is_empty());
    });
}

#[test]
fn a_complete_answered_with_an_error_document_fails_and_aborts() {
    let f = FakeS3::start().unwrap();
    let (mut c, _) = client(&f, true);
    let mut cfg = c.config().clone();
    cfg.tries = 1;
    c = Client::new(cfg);
    f.with(|s| s.faults.complete_error = true);
    let mut w = c.put("b", "x", None);
    w.write_all(&data(6 << 20)).unwrap();
    let e = w.finish().unwrap_err();
    assert!(e.to_string().contains("InternalError"), "{e}");
    assert_eq!(f.object("b", "x"), None);
    assert_eq!(f.with(|s| s.aborted.len()), 1);
}

#[test]
fn credentials_debug_hides_the_secret() {
    let s = format!("{:?}", creds("sekrit-value"));
    assert!(!s.contains("sekrit"), "{s}");
}

#[cfg(target_os = "linux")]
fn tls_client(f: &FakeS3, ca: Option<&[u8]>) -> Client {
    let (c, _) = client(f, true);
    let mut cfg = c.config().clone();
    cfg.endpoint = Endpoint::parse(&f.https_endpoint()).unwrap();
    cfg.ca_pem = ca.map(<[u8]>::to_vec);
    cfg.tries = 1;
    Client::new(cfg)
}

#[cfg(target_os = "linux")]
#[test]
fn a_private_ca_is_trusted_for_its_endpoint_only() {
    let f = FakeS3::start_tls().unwrap();
    f.put_object("b", "k", b"over tls\n");
    let mut out = String::new();
    tls_client(&f, Some(fake::TEST_CA))
        .get("b", "k")
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert_eq!(out, "over tls\n");
    let mut w = tls_client(&f, Some(fake::TEST_CA)).put("b", "up", None);
    w.write_all(b"x").unwrap();
    w.finish().unwrap();
    assert_eq!(f.object("b", "up").unwrap(), b"x");
    // the system's roots do not know the test CA
    let e = tls_client(&f, None).get("b", "k").err().unwrap();
    assert!(e.to_string().contains("UnknownIssuer"), "{e}");
    // a CA file without a certificate is refused, not "trust nothing silently"
    let e = tls_client(&f, Some(b"not a pem\n"))
        .get("b", "k")
        .err()
        .unwrap();
    assert!(e.to_string().contains("no PEM certificate"), "{e}");
}

#[test]
fn a_listing_has_all_pages() {
    let s = FakeS3::start().unwrap();
    let names = [
        "l/a b+c%.gz",
        "l/1",
        "l/2",
        "l/3",
        "l/4&<x>",
        "l/5",
        "l/6",
        "m/1",
    ];
    for n in names {
        s.put_object("bkt", n, b"data");
    }
    let mut want: Vec<&str> = names[..7].to_vec();
    want.sort_unstable();
    for path_style in [true, false] {
        let (c, _) = client(&s, path_style);
        let mut got = Vec::new();
        c.list("bkt", "l/", &mut |o| {
            assert_eq!(o.size, Some(4));
            assert!(o.etag.is_some());
            got.push(o.key);
            true
        })
        .unwrap();
        assert_eq!(got, want);
    }
    let (c, _) = client(&s, true);
    let mut n = 0;
    c.list("bkt", "", &mut |_| {
        n += 1;
        n < 2
    })
    .unwrap();
    assert_eq!(n, 2);
}
