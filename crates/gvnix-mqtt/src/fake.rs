//! An in-process MQTT broker for tests (feature `fake`): accepts CONNECT (checking the
//! user name and password when set), records every PUBLISH, acknowledges QoS 1, answers
//! PINGREQ, and can drop a connection to test the reconnect. A connection lost without a
//! DISCONNECT publishes the client's will into `messages`, as a broker does.

use crate::packet;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// A published message as the broker saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub topic: String,
    pub payload: Vec<u8>,
    pub qos: u8,
    pub retain: bool,
    pub dup: bool,
}

#[derive(Default)]
pub struct State {
    pub messages: Vec<Seen>,
    /// `(client id, user name)` of every accepted CONNECT.
    pub connects: Vec<(String, Option<String>)>,
    pub refused: usize,
    pub disconnects: usize,
    /// Required credentials; `None`: anonymous is fine.
    pub auth: Option<(String, String)>,
    /// Close the connection without acknowledging, after this many PUBLISH packets in
    /// total (once; reset to `None` when it fired).
    pub drop_after: Option<usize>,
    /// Close the connection instead of answering this PINGREQ (counted over all
    /// connections; once).
    pub drop_on_ping: Option<usize>,
    pub pings: usize,
    /// The keepalive of every accepted CONNECT.
    pub keepalives: Vec<u16>,
    /// The will of every accepted CONNECT (`None`: none).
    pub wills: Vec<Option<Seen>>,
}

pub struct FakeBroker {
    addr: SocketAddr,
    st: Arc<Mutex<State>>,
}

impl FakeBroker {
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
        Ok(FakeBroker { addr, st })
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// `mqtt://127.0.0.1:PORT`
    pub fn url(&self) -> String {
        format!("mqtt://127.0.0.1:{}", self.addr.port())
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.st.lock().unwrap())
    }

    pub fn messages(&self) -> Vec<Seen> {
        self.with(|s| s.messages.clone())
    }
}

fn str_at(b: &[u8], at: &mut usize) -> Option<Vec<u8>> {
    let n = usize::from(u16::from_be_bytes([*b.get(*at)?, *b.get(*at + 1)?]));
    let v = b.get(*at + 2..*at + 2 + n)?.to_vec();
    *at += 2 + n;
    Some(v)
}

fn serve(mut c: TcpStream, st: &Mutex<State>) -> std::io::Result<()> {
    let (first, body) = packet::read(&mut c as &mut dyn Read, 1 << 20)?;
    if first >> 4 != packet::CONNECT {
        return Ok(());
    }
    // protocol name, level, flags, keepalive, then the payload
    let mut at = 0;
    let name = str_at(&body, &mut at).unwrap_or_default();
    let (level, flags) = (
        body.get(at).copied(),
        body.get(at + 1).copied().unwrap_or(0),
    );
    let keepalive = u16::from_be_bytes([
        body.get(at + 2).copied().unwrap_or(0),
        body.get(at + 3).copied().unwrap_or(0),
    ]);
    at += 4;
    let id = String::from_utf8_lossy(&str_at(&body, &mut at).unwrap_or_default()).into_owned();
    let will = if flags & 0x04 != 0 {
        let topic =
            String::from_utf8_lossy(&str_at(&body, &mut at).unwrap_or_default()).into_owned();
        let payload = str_at(&body, &mut at).unwrap_or_default();
        Some(Seen {
            topic,
            payload,
            qos: (flags >> 3) & 3,
            retain: flags & 0x20 != 0,
            dup: false,
        })
    } else {
        None
    };
    let user = (flags & 0x80 != 0)
        .then(|| str_at(&body, &mut at))
        .flatten()
        .map(|u| String::from_utf8_lossy(&u).into_owned());
    let pass = (flags & 0x40 != 0)
        .then(|| str_at(&body, &mut at))
        .flatten()
        .map(|p| String::from_utf8_lossy(&p).into_owned());
    let code = if name != b"MQTT" || level != Some(4) {
        1
    } else {
        let s = st.lock().unwrap();
        match &s.auth {
            Some((u, p)) if user.as_deref() != Some(u) || pass.as_deref() != Some(p) => 4,
            _ => 0,
        }
    };
    c.write_all(&packet::connack(code))?;
    if code != 0 {
        st.lock().unwrap().refused += 1;
        return Ok(());
    }
    {
        let mut s = st.lock().unwrap();
        s.connects.push((id, user));
        s.keepalives.push(keepalive);
        s.wills.push(will.clone());
    }
    // a connection lost without DISCONNECT: the broker publishes the will
    let lost = |st: &Mutex<State>| {
        if let Some(w) = &will {
            st.lock().unwrap().messages.push(w.clone());
        }
    };
    loop {
        let (first, body) = match packet::read(&mut c as &mut dyn Read, 1 << 24) {
            Ok(p) => p,
            Err(_) => {
                lost(st);
                return Ok(());
            }
        };
        match first >> 4 {
            packet::PUBLISH => {
                let qos = (first >> 1) & 3;
                let mut at = 0;
                let topic = String::from_utf8_lossy(&str_at(&body, &mut at).unwrap_or_default())
                    .into_owned();
                let pid = if qos > 0 {
                    let p = u16::from_be_bytes([body[at], body[at + 1]]);
                    at += 2;
                    Some(p)
                } else {
                    None
                };
                let drop_now = {
                    let mut s = st.lock().unwrap();
                    s.messages.push(Seen {
                        topic,
                        payload: body[at..].to_vec(),
                        qos,
                        retain: first & 1 != 0,
                        dup: first & 8 != 0,
                    });
                    match s.drop_after {
                        Some(n) if s.messages.len() >= n => {
                            s.drop_after = None;
                            true
                        }
                        _ => false,
                    }
                };
                if drop_now {
                    let _ = c.shutdown(std::net::Shutdown::Both);
                    lost(st);
                    return Ok(());
                }
                if let Some(p) = pid {
                    c.write_all(&packet::puback(p))?;
                }
            }
            packet::PINGREQ => {
                let drop_now = {
                    let mut s = st.lock().unwrap();
                    s.pings += 1;
                    match s.drop_on_ping {
                        Some(n) if s.pings >= n => {
                            s.drop_on_ping = None;
                            true
                        }
                        _ => false,
                    }
                };
                if drop_now {
                    let _ = c.shutdown(std::net::Shutdown::Both);
                    lost(st);
                    return Ok(());
                }
                c.write_all(&[packet::PINGRESP << 4, 0])?;
            }
            packet::DISCONNECT => {
                st.lock().unwrap().disconnects += 1;
                return Ok(());
            }
            _ => {
                lost(st);
                return Ok(());
            }
        }
    }
}
