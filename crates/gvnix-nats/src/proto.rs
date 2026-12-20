//! The NATS client protocol (text, `\r\n` lines): what the client writes, and a reader of
//! what the server sends that keeps a partial operation across a read time limit.

use std::io::{self, Read};

/// The longest control line (`MSG …`, `INFO {…}`) accepted from a server: INFO lists a
/// cluster's addresses, so it may be long; anything longer is a broken or hostile server.
const MAX_LINE: usize = 1 << 20;
/// The biggest message accepted from a server (its own `max_payload` is 1 MiB by default,
/// at most 64 MiB).
const MAX_MSG: usize = 64 << 20;

/// What the server said in INFO (the fields gvnix uses).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub tls_required: bool,
    pub tls_available: bool,
    /// Bytes; 1 MiB when INFO does not say.
    pub max_payload: u64,
    /// HPUB/HMSG (NATS 2.2+): JetStream message ids and no-responder statuses need it.
    pub headers: bool,
    pub auth_required: bool,
    pub jetstream: bool,
}

impl Default for Info {
    fn default() -> Self {
        Info {
            tls_required: false,
            tls_available: false,
            max_payload: 1 << 20,
            headers: false,
            auth_required: false,
            jetstream: false,
        }
    }
}

impl Info {
    pub fn parse(json: &[u8]) -> io::Result<Info> {
        let v: serde_json::Value = serde_json::from_slice(json)
            .map_err(|e| bad(format!("nats: the server's INFO is not JSON: {e}")))?;
        let flag = |k: &str| v.get(k).and_then(serde_json::Value::as_bool) == Some(true);
        Ok(Info {
            tls_required: flag("tls_required"),
            tls_available: flag("tls_available"),
            max_payload: v
                .get("max_payload")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(1 << 20),
            headers: flag("headers"),
            auth_required: flag("auth_required"),
            jetstream: flag("jetstream"),
        })
    }
}

/// One operation from the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Info(Info),
    /// `MSG` or (with `headers`) `HMSG`.
    Msg {
        subject: String,
        sid: u64,
        reply: Option<String>,
        /// The header block (`NATS/1.0 …\r\n…\r\n\r\n`) of an HMSG.
        headers: Option<Vec<u8>>,
        payload: Vec<u8>,
    },
    Ping,
    Pong,
    Ok,
    /// `-ERR 'text'`, the quotes removed.
    Err(String),
}

pub(crate) fn bad(m: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m)
}

/// Reads operations from a stream. Bytes read but not yet a whole operation stay in the
/// buffer, so a read that times out (`WouldBlock`, `TimedOut`) loses nothing: the next
/// call goes on where it stopped.
#[derive(Default)]
pub struct Reader {
    buf: Vec<u8>,
}

impl Reader {
    /// The next operation: from the buffer when a whole one is there, else after reading
    /// more. An end of stream is `UnexpectedEof`.
    pub fn next(&mut self, src: &mut dyn Read) -> io::Result<Op> {
        loop {
            if let Some((op, used)) = parse(&self.buf)? {
                self.buf.drain(..used);
                return Ok(op);
            }
            let mut chunk = [0u8; 64 << 10];
            let n = src.read(&mut chunk)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "nats: the server closed the connection",
                ));
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }

    /// Bytes read past the last whole operation.
    pub fn pending(&self) -> usize {
        self.buf.len()
    }
}

/// One whole operation at the start of `b` and how many bytes it took, or `None` when
/// more bytes are needed.
fn parse(b: &[u8]) -> io::Result<Option<(Op, usize)>> {
    let Some(eol) = b.windows(2).position(|w| w == b"\r\n") else {
        if b.len() > MAX_LINE {
            return Err(bad(
                "nats: a control line from the server is too long".into()
            ));
        }
        return Ok(None);
    };
    let line = &b[..eol];
    let after = eol + 2;
    let (verb, rest) = match line.iter().position(|c| *c == b' ' || *c == b'\t') {
        Some(i) => (&line[..i], trim(&line[i + 1..])),
        None => (line, &line[line.len()..]),
    };
    let verb = verb.to_ascii_uppercase();
    let op = match verb.as_slice() {
        b"PING" => Op::Ping,
        b"PONG" => Op::Pong,
        b"+OK" => Op::Ok,
        b"-ERR" => {
            let t = String::from_utf8_lossy(rest);
            let t = t.trim();
            let t = t
                .strip_prefix('\'')
                .and_then(|t| t.strip_suffix('\''))
                .unwrap_or(t);
            Op::Err(t.to_string())
        }
        b"INFO" => Op::Info(Info::parse(rest)?),
        b"MSG" | b"HMSG" => {
            let h = verb == b"HMSG";
            let f: Vec<&[u8]> = rest
                .split(|c| *c == b' ' || *c == b'\t')
                .filter(|x| !x.is_empty())
                .collect();
            let want = if h { [4, 5] } else { [3, 4] };
            if f.len() != want[0] && f.len() != want[1] {
                return Err(bad(format!(
                    "nats: a malformed {} line from the server",
                    String::from_utf8_lossy(&verb)
                )));
            }
            let num = |x: &[u8]| -> io::Result<usize> {
                std::str::from_utf8(x)
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| bad("nats: a bad number in a MSG line".into()))
            };
            let text = |x: &[u8]| String::from_utf8_lossy(x).into_owned();
            let reply = (f.len() == want[1]).then(|| text(f[2]));
            let total = num(f[f.len() - 1])?;
            let hlen = if h { num(f[f.len() - 2])? } else { 0 };
            if total > MAX_MSG || hlen > total {
                return Err(bad("nats: a message from the server is too big".into()));
            }
            if b.len() < after + total + 2 {
                return Ok(None);
            }
            if &b[after + total..after + total + 2] != b"\r\n" {
                return Err(bad(
                    "nats: a message from the server has a bad length".into()
                ));
            }
            let body = &b[after..after + total];
            let sid = num(f[1])? as u64;
            return Ok(Some((
                Op::Msg {
                    subject: text(f[0]),
                    sid,
                    reply,
                    headers: h.then(|| body[..hlen].to_vec()),
                    payload: body[hlen..].to_vec(),
                },
                after + total + 2,
            )));
        }
        _ => {
            return Err(bad(format!(
                "nats: an unknown operation from the server: {}",
                String::from_utf8_lossy(&line[..line.len().min(40)])
            )));
        }
    };
    Ok(Some((op, after)))
}

fn trim(b: &[u8]) -> &[u8] {
    let s = b
        .iter()
        .position(|c| !c.is_ascii_whitespace())
        .unwrap_or(b.len());
    let e = b
        .iter()
        .rposition(|c| !c.is_ascii_whitespace())
        .map_or(s, |i| i + 1);
    &b[s..e]
}

/// The status of an HMSG's header block (`NATS/1.0 503` → 503), if it has one.
pub fn status(headers: &[u8]) -> Option<u16> {
    let first = headers.split(|c| *c == b'\r' || *c == b'\n').next()?;
    let rest = first.strip_prefix(b"NATS/1.0")?;
    std::str::from_utf8(rest)
        .ok()?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// CONNECT's fields.
pub struct Connect<'a> {
    pub name: &'a str,
    pub tls_required: bool,
    pub user: Option<&'a str>,
    pub pass: Option<&'a str>,
    pub token: Option<&'a str>,
    pub headers: bool,
}

/// `CONNECT {…}\r\nPING\r\n`: verbose off (no +OK per operation), pedantic off, headers
/// and no_responders when the server has headers.
pub fn connect(c: &Connect<'_>) -> Vec<u8> {
    let mut m = serde_json::Map::new();
    m.insert("verbose".into(), false.into());
    m.insert("pedantic".into(), false.into());
    m.insert("tls_required".into(), c.tls_required.into());
    m.insert("name".into(), c.name.into());
    m.insert("lang".into(), "rust-gvnix".into());
    m.insert("version".into(), env!("CARGO_PKG_VERSION").into());
    m.insert("protocol".into(), 1.into());
    m.insert("echo".into(), true.into());
    if c.headers {
        m.insert("headers".into(), true.into());
        m.insert("no_responders".into(), true.into());
    }
    if let Some(u) = c.user {
        m.insert("user".into(), u.into());
    }
    if let Some(p) = c.pass {
        m.insert("pass".into(), p.into());
    }
    if let Some(t) = c.token {
        m.insert("auth_token".into(), t.into());
    }
    let mut out = b"CONNECT ".to_vec();
    out.extend(serde_json::Value::Object(m).to_string().into_bytes());
    out.extend_from_slice(b"\r\nPING\r\n");
    out
}

/// `PUB subject [reply] n\r\npayload\r\n`
pub fn publish(out: &mut Vec<u8>, subject: &str, reply: Option<&str>, payload: &[u8]) {
    out.extend_from_slice(b"PUB ");
    out.extend_from_slice(subject.as_bytes());
    if let Some(r) = reply {
        out.push(b' ');
        out.extend_from_slice(r.as_bytes());
    }
    out.extend_from_slice(format!(" {}\r\n", payload.len()).as_bytes());
    out.extend_from_slice(payload);
    out.extend_from_slice(b"\r\n");
}

/// `HPUB subject [reply] hlen total\r\nNATS/1.0\r\nK: V\r\n…\r\npayload\r\n`
pub fn hpublish(
    out: &mut Vec<u8>,
    subject: &str,
    reply: Option<&str>,
    headers: &[(&str, &str)],
    payload: &[u8],
) {
    let mut h = b"NATS/1.0\r\n".to_vec();
    for (k, v) in headers {
        h.extend_from_slice(k.as_bytes());
        h.extend_from_slice(b": ");
        h.extend_from_slice(v.as_bytes());
        h.extend_from_slice(b"\r\n");
    }
    h.extend_from_slice(b"\r\n");
    out.extend_from_slice(b"HPUB ");
    out.extend_from_slice(subject.as_bytes());
    if let Some(r) = reply {
        out.push(b' ');
        out.extend_from_slice(r.as_bytes());
    }
    out.extend_from_slice(format!(" {} {}\r\n", h.len(), h.len() + payload.len()).as_bytes());
    out.extend_from_slice(&h);
    out.extend_from_slice(payload);
    out.extend_from_slice(b"\r\n");
}

/// `SUB subject [queue] sid\r\n`
pub fn subscribe(subject: &str, queue: Option<&str>, sid: u64) -> Vec<u8> {
    match queue {
        Some(q) => format!("SUB {subject} {q} {sid}\r\n"),
        None => format!("SUB {subject} {sid}\r\n"),
    }
    .into_bytes()
}

/// `UNSUB sid [max]\r\n`: with `max`, the server ends the subscription by itself after
/// that many messages in all.
pub fn unsubscribe(sid: u64, max: Option<u64>) -> Vec<u8> {
    match max {
        Some(m) => format!("UNSUB {sid} {m}\r\n"),
        None => format!("UNSUB {sid}\r\n"),
    }
    .into_bytes()
}

pub const PING: &[u8] = b"PING\r\n";
pub const PONG: &[u8] = b"PONG\r\n";

#[cfg(test)]
mod tests {
    use super::*;

    fn all(mut b: &[u8]) -> Vec<Op> {
        let mut r = Reader::default();
        let mut out = Vec::new();
        while let Ok(op) = r.next(&mut b) {
            out.push(op);
        }
        out
    }

    #[test]
    fn server_operations_parse() {
        let ops = all(
            b"INFO {\"max_payload\":1024,\"headers\":true,\"tls_required\":true}\r\nPING\r\npong\r\n+OK\r\n\
              -ERR 'Permissions Violation for Publish to \"x\"'\r\nMSG a.b 1 5\r\nhello\r\n\
              MSG a.b 2 _INBOX.x.3 0\r\n\r\nHMSG _INBOX.x.4 1 16 16\r\nNATS/1.0 503\r\n\r\n\r\n",
        );
        assert_eq!(ops.len(), 8, "{ops:?}");
        let Op::Info(i) = &ops[0] else { panic!() };
        assert!(i.headers && i.tls_required && i.max_payload == 1024);
        assert_eq!(ops[1], Op::Ping);
        assert_eq!(ops[2], Op::Pong);
        assert_eq!(ops[3], Op::Ok);
        assert_eq!(
            ops[4],
            Op::Err("Permissions Violation for Publish to \"x\"".into())
        );
        let Op::Msg {
            subject,
            sid,
            reply,
            payload,
            headers,
        } = &ops[5]
        else {
            panic!()
        };
        assert_eq!(
            (subject.as_str(), *sid, reply, payload.as_slice()),
            ("a.b", 1, &None, &b"hello"[..])
        );
        assert!(headers.is_none());
        let Op::Msg { reply, payload, .. } = &ops[6] else {
            panic!()
        };
        assert_eq!((reply.as_deref(), payload.len()), (Some("_INBOX.x.3"), 0));
        let Op::Msg {
            headers: Some(h),
            payload,
            ..
        } = &ops[7]
        else {
            panic!()
        };
        assert_eq!((status(h), payload.len()), (Some(503), 0));
    }

    #[test]
    fn a_partial_operation_waits_for_its_bytes() {
        // the reader is handed the stream in pieces, as after read time limits
        let mut r = Reader::default();
        let whole = b"MSG s 1 10\r\n0123456789\r\nPING\r\n";
        let mut got = Vec::new();
        for piece in whole.chunks(3) {
            let mut p: &[u8] = piece;
            loop {
                match r.next(&mut p) {
                    Ok(op) => got.push(op),
                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
                    Err(e) => panic!("{e}"),
                }
            }
        }
        assert_eq!(got.len(), 2);
        assert_eq!(got[1], Op::Ping);
        assert_eq!(r.pending(), 0);
    }

    #[test]
    fn hostile_lengths_are_refused() {
        let mut r = Reader::default();
        let mut b: &[u8] = b"MSG s 1 999999999999\r\n";
        assert!(r.next(&mut b).is_err());
        let mut r = Reader::default();
        let mut b: &[u8] = b"MSG s 1 3\r\nabcdef\r\n";
        assert!(r.next(&mut b).is_err());
        let mut r = Reader::default();
        let mut b: &[u8] = b"HMSG s 1 9 3\r\nabc\r\n";
        assert!(r.next(&mut b).is_err());
    }

    #[test]
    fn client_operations_encode() {
        let mut o = Vec::new();
        publish(&mut o, "a.b", None, b"hi");
        publish(&mut o, "a.b", Some("_INBOX.z.1"), b"");
        assert_eq!(o, b"PUB a.b 2\r\nhi\r\nPUB a.b _INBOX.z.1 0\r\n\r\n");
        let mut o = Vec::new();
        hpublish(&mut o, "s", Some("r"), &[("Nats-Msg-Id", "x-1")], b"abc");
        let h = "NATS/1.0\r\nNats-Msg-Id: x-1\r\n\r\n";
        assert_eq!(
            String::from_utf8(o).unwrap(),
            format!("HPUB s r {} {}\r\n{h}abc\r\n", h.len(), h.len() + 3)
        );
        assert_eq!(subscribe("a.>", Some("g"), 7), b"SUB a.> g 7\r\n");
        assert_eq!(unsubscribe(7, Some(3)), b"UNSUB 7 3\r\n");
        let c = connect(&Connect {
            name: "n",
            tls_required: true,
            user: Some("u\"q"),
            pass: Some("p"),
            token: None,
            headers: true,
        });
        let t = String::from_utf8(c).unwrap();
        assert!(
            t.starts_with("CONNECT {") && t.ends_with("}\r\nPING\r\n"),
            "{t}"
        );
        let v: serde_json::Value = serde_json::from_str(
            t.trim_start_matches("CONNECT ")
                .split("\r\n")
                .next()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(v["user"], "u\"q");
        assert_eq!(v["no_responders"], true);
        assert_eq!(v["verbose"], false);
    }
}
