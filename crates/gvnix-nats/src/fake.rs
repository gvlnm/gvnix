//! An in-process NATS server for tests (feature `fake`), clear text only: INFO, CONNECT
//! (user and password or token checked when set), PUB/HPUB recorded and delivered to
//! subscriptions (wildcards, queue groups ignored), PING/PONG both ways, `-ERR` for a
//! refused publish or subscription, JetStream streams by subject prefix (acknowledgements,
//! `Nats-Msg-Id` duplicates, `Nats-Expected-Stream`, no-responder 503s), and knobs to drop
//! connections.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// A published message as the server saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub subject: String,
    pub reply: Option<String>,
    pub headers: Vec<(String, String)>,
    pub payload: Vec<u8>,
}

/// A message a stream stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub stream: String,
    pub seq: u64,
    pub subject: String,
    pub payload: Vec<u8>,
}

struct Sub {
    conn: usize,
    sid: u64,
    filter: String,
    /// Messages left before the server ends it (`UNSUB sid max`).
    left: Option<u64>,
    w: Arc<Mutex<TcpStream>>,
}

#[derive(Default)]
pub struct State {
    pub published: Vec<Seen>,
    /// `(name, user)` of every accepted CONNECT.
    pub connects: Vec<(String, Option<String>)>,
    pub refused: usize,
    /// Required: `(user, password)`.
    pub user: Option<(String, String)>,
    /// Required: a token.
    pub token: Option<String>,
    /// INFO's `max_payload` (0: 1 MiB).
    pub max_payload: u64,
    /// INFO's `headers` is false (an old server).
    pub no_headers: bool,
    /// INFO says `tls_required` (the fake cannot speak TLS: a client that agrees fails).
    pub tls_required: bool,
    /// Subjects starting with one of these may not be published to.
    pub deny_publish: Vec<String>,
    /// Filters starting with one of these may not be subscribed to.
    pub deny_subscribe: Vec<String>,
    /// `(stream name, subject prefix)`: a publish with a reply to a matching subject is
    /// stored and acknowledged.
    pub streams: Vec<(String, String)>,
    pub stored: Vec<Stored>,
    /// Never acknowledge (a stuck stream).
    pub no_ack: bool,
    /// Close the connection, without taking it, at this PUB/HPUB counted over all
    /// connections (once; `None` again after it fired).
    pub drop_at: Option<usize>,
    /// Store this PUB/HPUB (counted as `drop_at`), then close the connection before its
    /// acknowledgement goes out (once).
    pub lose_ack_at: Option<usize>,
    pubs: usize,
    /// PONGs the clients sent (answers to [`FakeServer::ping_all`]).
    pub pongs: usize,
    subs: Vec<Sub>,
    conns: Vec<(usize, Arc<Mutex<TcpStream>>)>,
    next_conn: usize,
    /// `Nats-Msg-Id`s already stored, per stream.
    ids: Vec<(String, String, u64)>,
}

pub struct FakeServer {
    addr: SocketAddr,
    st: Arc<Mutex<State>>,
}

impl FakeServer {
    pub fn start() -> std::io::Result<Self> {
        let l = TcpListener::bind("127.0.0.1:0")?;
        let addr = l.local_addr()?;
        let st = Arc::new(Mutex::new(State::default()));
        let s2 = st.clone();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let st = s2.clone();
                std::thread::spawn(move || {
                    let _ = serve(c, &st);
                });
            }
        });
        Ok(FakeServer { addr, st })
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// `nats://127.0.0.1:PORT`
    pub fn url(&self) -> String {
        format!("nats://127.0.0.1:{}", self.addr.port())
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.st.lock().unwrap())
    }

    pub fn published(&self) -> Vec<Seen> {
        self.with(|s| s.published.clone())
    }

    pub fn stored(&self) -> Vec<Stored> {
        self.with(|s| s.stored.clone())
    }

    /// Publishes as another client would: to every matching subscription.
    pub fn publish(&self, subject: &str, payload: &[u8]) {
        deliver(&mut self.st.lock().unwrap(), subject, payload);
    }

    /// The number of live subscriptions.
    pub fn subscriptions(&self) -> usize {
        self.with(|s| s.subs.len())
    }

    /// Sends PING to every connection; their PONGs count in `pongs`.
    pub fn ping_all(&self) {
        self.with(|s| {
            for (_, w) in &s.conns {
                let _ = w.lock().unwrap().write_all(b"PING\r\n");
            }
        });
    }

    /// Closes every connection (a restart, a network cut).
    pub fn kill_all(&self) {
        self.with(|s| {
            for (_, w) in s.conns.drain(..) {
                let _ = w.lock().unwrap().shutdown(Shutdown::Both);
            }
            s.subs.clear();
        });
    }
}

/// Whether `subject` matches `filter` (`*` one token, `>` the rest).
pub fn matches(filter: &str, subject: &str) -> bool {
    let f: Vec<&str> = filter.split('.').collect();
    let s: Vec<&str> = subject.split('.').collect();
    for (i, t) in f.iter().enumerate() {
        if *t == ">" {
            return s.len() > i;
        }
        match s.get(i) {
            Some(x) if *t == "*" || t == x => {}
            _ => return false,
        }
    }
    f.len() == s.len()
}

/// Sends `payload` to every subscription matching `subject`; true if there was one.
fn deliver(st: &mut State, subject: &str, payload: &[u8]) -> bool {
    deliver_h(st, subject, None, payload)
}

fn deliver_h(st: &mut State, subject: &str, headers: Option<&[u8]>, payload: &[u8]) -> bool {
    let mut any = false;
    for s in st.subs.iter_mut() {
        if !matches(&s.filter, subject) || s.left == Some(0) {
            continue;
        }
        any = true;
        let mut out = match headers {
            Some(h) => format!(
                "HMSG {subject} {} {} {}\r\n",
                s.sid,
                h.len(),
                h.len() + payload.len()
            )
            .into_bytes(),
            None => format!("MSG {subject} {} {}\r\n", s.sid, payload.len()).into_bytes(),
        };
        if let Some(h) = headers {
            out.extend_from_slice(h);
        }
        out.extend_from_slice(payload);
        out.extend_from_slice(b"\r\n");
        let _ = s.w.lock().unwrap().write_all(&out);
        if let Some(l) = &mut s.left {
            *l -= 1;
        }
    }
    st.subs.retain(|s| s.left != Some(0));
    any
}

fn parse_headers(h: &[u8]) -> Vec<(String, String)> {
    String::from_utf8_lossy(h)
        .split("\r\n")
        .skip(1)
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

fn serve(c: TcpStream, st: &Arc<Mutex<State>>) -> std::io::Result<()> {
    let w = Arc::new(Mutex::new(c.try_clone()?));
    let id = {
        let mut s = st.lock().unwrap();
        s.next_conn += 1;
        let id = s.next_conn;
        s.conns.push((id, w.clone()));
        id
    };
    let r = session(c, st, &w, id);
    let mut s = st.lock().unwrap();
    s.conns.retain(|(i, _)| *i != id);
    s.subs.retain(|x| x.conn != id);
    r
}

fn session(
    c: TcpStream,
    st: &Arc<Mutex<State>>,
    w: &Arc<Mutex<TcpStream>>,
    id: usize,
) -> std::io::Result<()> {
    let send = |b: &[u8]| w.lock().unwrap().write_all(b);
    let close = || {
        let _ = w.lock().unwrap().shutdown(Shutdown::Both);
    };
    let info = {
        let s = st.lock().unwrap();
        serde_json::json!({
            "server_id": "FAKE", "version": "2.11.0", "proto": 1,
            "headers": !s.no_headers,
            "max_payload": if s.max_payload == 0 { 1 << 20 } else { s.max_payload },
            "auth_required": s.user.is_some() || s.token.is_some(),
            "tls_required": s.tls_required, "jetstream": true,
        })
    };
    send(format!("INFO {info}\r\n").as_bytes())?;
    let mut r = BufReader::new(c);
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let l = line.trim_end_matches(['\r', '\n']);
        let (verb, rest) = l.split_once(' ').unwrap_or((l, ""));
        let f: Vec<&str> = rest.split_whitespace().collect();
        match verb.to_ascii_uppercase().as_str() {
            "CONNECT" => {
                let v: serde_json::Value = serde_json::from_str(rest).unwrap_or_default();
                let mut s = st.lock().unwrap();
                let user = v.get("user").and_then(|x| x.as_str()).map(str::to_string);
                let pass = v.get("pass").and_then(|x| x.as_str());
                let token = v.get("auth_token").and_then(|x| x.as_str());
                let ok = match (&s.user, &s.token) {
                    (Some((u, p)), _) => user.as_deref() == Some(u) && pass == Some(p),
                    (None, Some(t)) => token == Some(t),
                    (None, None) => true,
                };
                if !ok {
                    s.refused += 1;
                    drop(s);
                    send(b"-ERR 'Authorization Violation'\r\n")?;
                    close();
                    return Ok(());
                }
                let name = v
                    .get("name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                s.connects.push((name, user));
            }
            "PING" => send(b"PONG\r\n")?,
            "PONG" => st.lock().unwrap().pongs += 1,
            "PUB" | "HPUB" => {
                let h = verb.eq_ignore_ascii_case("HPUB");
                let n = |x: &str| x.parse::<usize>().unwrap_or(0);
                let (subject, reply, hlen, total) = match (h, f.len()) {
                    (false, 2) => (f[0], None, 0, n(f[1])),
                    (false, 3) => (f[0], Some(f[1]), 0, n(f[2])),
                    (true, 3) => (f[0], None, n(f[1]), n(f[2])),
                    (true, 4) => (f[0], Some(f[1]), n(f[2]), n(f[3])),
                    _ => {
                        send(b"-ERR 'Unknown Protocol Operation'\r\n")?;
                        close();
                        return Ok(());
                    }
                };
                let mut body = vec![0; total + 2];
                r.read_exact(&mut body)?;
                body.truncate(total);
                let mut s = st.lock().unwrap();
                s.pubs += 1;
                if s.drop_at == Some(s.pubs) {
                    s.drop_at = None;
                    drop(s);
                    close();
                    return Ok(());
                }
                let max = if s.max_payload == 0 {
                    1 << 20
                } else {
                    s.max_payload
                };
                if (total - hlen) as u64 > max {
                    drop(s);
                    send(b"-ERR 'Maximum Payload Violation'\r\n")?;
                    close();
                    return Ok(());
                }
                if s.deny_publish
                    .iter()
                    .any(|p| subject.starts_with(p.as_str()))
                {
                    drop(s);
                    send(
                        format!("-ERR 'Permissions Violation for Publish to \"{subject}\"'\r\n")
                            .as_bytes(),
                    )?;
                    continue;
                }
                let headers = parse_headers(&body[..hlen]);
                let payload = body[hlen..].to_vec();
                s.published.push(Seen {
                    subject: subject.to_string(),
                    reply: reply.map(str::to_string),
                    headers: headers.clone(),
                    payload: payload.clone(),
                });
                let heard = deliver(&mut s, subject, &payload);
                let Some(reply) = reply else { continue };
                let stream = s
                    .streams
                    .iter()
                    .find(|(_, p)| subject.starts_with(p.as_str()))
                    .map(|(n, _)| n.clone());
                let Some(stream) = stream else {
                    if !heard {
                        // no responders
                        deliver_h(&mut s, reply, Some(b"NATS/1.0 503\r\n\r\n"), b"");
                    }
                    continue;
                };
                if s.no_ack {
                    continue;
                }
                let hv = |k: &str| headers.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone());
                let ack = if hv("Nats-Expected-Stream").is_some_and(|e| e != stream) {
                    serde_json::json!({"error": {"code": 400, "err_code": 10060,
                        "description": "expected stream does not match"}})
                } else if let Some(seq) = hv("Nats-Msg-Id").and_then(|m| {
                    s.ids
                        .iter()
                        .find(|(st, i, _)| *st == stream && *i == m)
                        .map(|x| x.2)
                }) {
                    serde_json::json!({"stream": stream, "seq": seq, "duplicate": true})
                } else {
                    let seq = s.stored.iter().filter(|x| x.stream == stream).count() as u64 + 1;
                    s.stored.push(Stored {
                        stream: stream.clone(),
                        seq,
                        subject: subject.to_string(),
                        payload,
                    });
                    if let Some(m) = hv("Nats-Msg-Id") {
                        s.ids.push((stream.clone(), m, seq));
                    }
                    serde_json::json!({"stream": stream, "seq": seq})
                };
                if s.lose_ack_at.is_some() && s.lose_ack_at == Some(s.pubs) {
                    s.lose_ack_at = None;
                    drop(s);
                    close();
                    return Ok(());
                }
                deliver(&mut s, reply, ack.to_string().as_bytes());
            }
            "SUB" => {
                let (filter, sid) = match f.len() {
                    2 => (f[0], f[1]),
                    3 => (f[0], f[2]),
                    _ => continue,
                };
                let mut s = st.lock().unwrap();
                if s.deny_subscribe
                    .iter()
                    .any(|p| filter.starts_with(p.as_str()))
                {
                    drop(s);
                    send(
                        format!(
                            "-ERR 'Permissions Violation for Subscription to \"{filter}\"'\r\n"
                        )
                        .as_bytes(),
                    )?;
                    continue;
                }
                s.subs.push(Sub {
                    conn: id,
                    sid: sid.parse().unwrap_or(0),
                    filter: filter.to_string(),
                    left: None,
                    w: w.clone(),
                });
            }
            "UNSUB" => {
                let sid: u64 = f.first().and_then(|x| x.parse().ok()).unwrap_or(0);
                let max: Option<u64> = f.get(1).and_then(|x| x.parse().ok());
                let mut s = st.lock().unwrap();
                match max {
                    Some(m) => s
                        .subs
                        .iter_mut()
                        .filter(|x| x.conn == id && x.sid == sid)
                        .for_each(|x| x.left = Some(m)),
                    None => s.subs.retain(|x| !(x.conn == id && x.sid == sid)),
                }
            }
            _ => {
                send(b"-ERR 'Unknown Protocol Operation'\r\n")?;
                close();
                return Ok(());
            }
        }
    }
}
