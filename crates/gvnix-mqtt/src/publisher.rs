//! The publisher: one connection, batches of messages, at-least-once at QoS 1. With a
//! keepalive, a pinger thread keeps an idle connection open, notices a dead one, opens it
//! again and sends the last retained message of each topic once more (api-0.135, F34).

use crate::packet;
use gvnix_s3::http::{self, Stream};
use gvnix_s3::{Connector, Endpoint};
use secrecy::{ExposeSecret, SecretString};
use std::io::{self, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Delivery guarantee.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Qos {
    /// Fire and forget.
    AtMostOnce = 0,
    /// Acknowledged (PUBACK); sent again after a reconnect, so possibly twice.
    AtLeastOnce = 1,
}

/// A last will: published by the broker to `topic`, with the publisher's QoS and retain
/// flag, when the connection is lost without a DISCONNECT.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Will {
    pub topic: String,
    pub payload: Vec<u8>,
}

/// Where and how to publish.
#[derive(Clone)]
pub struct Config {
    /// `https: true` is TLS (`mqtts://`).
    pub endpoint: Endpoint,
    pub connector: Connector,
    /// PEM certificates trusted for this broker instead of the system's roots.
    pub ca_pem: Option<Vec<u8>>,
    pub client_id: String,
    pub username: Option<String>,
    pub password: Option<SecretString>,
    pub qos: Qos,
    pub retain: bool,
    /// What a message names its broker as (`mqtt://host:port`), for errors.
    pub name: String,
    pub will: Option<Will>,
    /// Seconds; 0 is off (no pings, no read time limit). Otherwise the broker drops a
    /// connection silent for 1.5 × keepalive, and an answer that takes longer than
    /// keepalive is a dead connection.
    pub keepalive: u16,
}

/// One message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub topic: String,
    pub payload: Vec<u8>,
}

/// Whether `t` may be published to: not empty, no wildcard (`+`, `#`), no NUL, at most
/// 65535 bytes (MQTT 3.1.1 §4.7).
pub fn valid_topic(t: &str) -> Result<(), String> {
    let why = if t.is_empty() {
        "is empty"
    } else if t.contains(['+', '#']) {
        "has a wildcard (+ or #)"
    } else if t.contains('\0') {
        "has a NUL"
    } else if t.len() > 65535 {
        "is over 65535 bytes"
    } else {
        return Ok(());
    };
    Err(format!("topic '{}' {why}", t.escape_debug()))
}

/// The most topics whose last retained message is remembered for a resend.
const RETAINED_MAX: usize = 256;

struct State {
    conn: Option<Box<dyn Stream>>,
    next_id: u16,
    last_write: Instant,
    /// The last message per topic, when `retain`: sent again after the pinger reconnects,
    /// so the broker's retained state (or a will that fired) becomes the current one.
    retained: Vec<Message>,
}

struct Shared {
    cfg: Config,
    st: Mutex<State>,
    stop: Mutex<bool>,
    wake: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn named(&self, e: io::Error) -> io::Error {
        io::Error::new(e.kind(), format!("{}: {e}", self.cfg.name))
    }

    /// Waits up to `d`; true when the publisher is closing.
    fn sleep(&self, d: Duration) -> bool {
        let g = self.stop.lock().unwrap_or_else(PoisonError::into_inner);
        let (g, _) = self
            .wake
            .wait_timeout_while(g, d, |stop| !*stop)
            .unwrap_or_else(PoisonError::into_inner);
        *g
    }
}

pub struct Publisher {
    sh: Arc<Shared>,
    pinger: Option<JoinHandle<()>>,
}

impl Publisher {
    pub fn new(cfg: Config) -> Self {
        Publisher {
            sh: Arc::new(Shared {
                cfg,
                st: Mutex::new(State {
                    conn: None,
                    next_id: 0,
                    last_write: Instant::now(),
                    retained: Vec::new(),
                }),
                stop: Mutex::new(false),
                wake: Condvar::new(),
            }),
            pinger: None,
        }
    }

    /// Opens the connection (CONNECT, CONNACK) if there is none, and starts the pinger
    /// when there is a keepalive.
    pub fn connect(&mut self) -> io::Result<()> {
        {
            let mut st = self.sh.state();
            if st.conn.is_none() {
                st.conn = Some(open(&self.sh.cfg).map_err(|e| self.sh.named(e))?);
                st.last_write = Instant::now();
            }
        }
        if self.sh.cfg.keepalive > 0 && self.pinger.is_none() {
            *self.sh.stop.lock().unwrap_or_else(PoisonError::into_inner) = false;
            let sh = self.sh.clone();
            self.pinger = Some(
                std::thread::Builder::new()
                    .name("gvnix-mqtt-ping".into())
                    .spawn(move || ping_loop(&sh))?,
            );
        }
        Ok(())
    }

    /// Publishes `msgs` and, at QoS 1, waits until the broker acknowledged every one. A
    /// connection that fails on the way is opened again once and what is not acknowledged
    /// is sent again (DUP); a second failure is the error.
    pub fn publish(&mut self, msgs: &[Message]) -> io::Result<()> {
        for m in msgs {
            valid_topic(&m.topic).map_err(|w| {
                self.sh
                    .named(io::Error::new(io::ErrorKind::InvalidInput, w))
            })?;
        }
        self.connect()
            .map_err(|e| io::Error::new(e.kind(), strip(&e, &self.sh.cfg.name)))
            .map_err(|e| self.sh.named(e))?;
        let sh = self.sh.clone();
        let mut st = sh.state();
        let r = send_all(&sh.cfg, &mut st, msgs);
        if r.is_ok() && sh.cfg.retain {
            for m in msgs {
                remember(&mut st.retained, m);
            }
        }
        r.map_err(|e| sh.named(e))
    }

    /// Ends the session politely (DISCONNECT), so the broker discards the will. Errors do
    /// not matter here: every message was acknowledged already, or was QoS 0.
    pub fn disconnect(&mut self) {
        *self.sh.stop.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.sh.wake.notify_all();
        if let Some(t) = self.pinger.take() {
            let _ = t.join();
        }
        if let Some(mut s) = self.sh.state().conn.take() {
            let _ = s.write_all(&packet::disconnect());
            let _ = s.flush();
        }
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// Keeps the last message of `m`'s topic (at most [`RETAINED_MAX`] topics).
fn remember(retained: &mut Vec<Message>, m: &Message) {
    if let Some(old) = retained.iter_mut().find(|o| o.topic == m.topic) {
        old.payload.clone_from(&m.payload);
    } else if retained.len() < RETAINED_MAX {
        retained.push(m.clone());
    }
}

/// A new connection: TCP (with a read time limit of `keepalive`), TLS for mqtts, CONNECT
/// with the will, CONNACK checked.
fn open(c: &Config) -> io::Result<Box<dyn Stream>> {
    let connector: Connector = if c.keepalive > 0 {
        let inner = c.connector.clone();
        let limit = Some(Duration::from_secs(c.keepalive.into()));
        Arc::new(move |h: &str, p: u16| {
            let t = inner(h, p)?;
            t.set_read_timeout(limit)?;
            Ok(t)
        })
    } else {
        c.connector.clone()
    };
    let mut s = http::open(
        &c.endpoint,
        &c.endpoint.host,
        &connector,
        c.ca_pem.as_deref(),
    )?;
    let will = c.will.as_ref().map(|w| packet::WillPacket {
        topic: &w.topic,
        payload: &w.payload,
        qos: c.qos as u8,
        retain: c.retain,
    });
    let pkt = packet::connect(
        &c.client_id,
        will,
        c.username.as_deref(),
        c.password.as_ref().map(|p| p.expose_secret().as_bytes()),
        c.keepalive,
    );
    s.write_all(&pkt)?;
    s.flush()?;
    let (first, body) = packet::read(&mut s, 64)?;
    if first >> 4 != packet::CONNACK || body.len() != 2 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "mqtt: the broker did not answer CONNECT with CONNACK",
        ));
    }
    if body[1] != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "the broker refused the connection: {}",
                packet::connack_text(body[1])
            ),
        ));
    }
    Ok(s)
}

fn next_id(st: &mut State) -> u16 {
    st.next_id = st.next_id.checked_add(1).unwrap_or(1);
    st.next_id
}

/// Sends `msgs` on the state's connection (opening one if there is none) and, at QoS 1,
/// waits for their PUBACKs; a dropped connection is opened again once (DUP).
fn send_all(c: &Config, st: &mut State, msgs: &[Message]) -> io::Result<()> {
    let ids: Vec<u16> = match c.qos {
        Qos::AtMostOnce => vec![0; msgs.len()],
        Qos::AtLeastOnce => (0..msgs.len()).map(|_| next_id(st)).collect(),
    };
    let mut acked = vec![false; msgs.len()];
    match attempt(c, st, msgs, &ids, &mut acked, false) {
        Ok(()) => Ok(()),
        Err(e) if c.qos == Qos::AtMostOnce || !retryable(&e) => {
            st.conn = None;
            Err(e)
        }
        Err(_) => {
            // the connection dropped (an idle one closed by the broker or a NAT): once more
            st.conn = None;
            attempt(c, st, msgs, &ids, &mut acked, true).inspect_err(|_| st.conn = None)
        }
    }
}

fn attempt(
    c: &Config,
    st: &mut State,
    msgs: &[Message],
    ids: &[u16],
    acked: &mut [bool],
    dup: bool,
) -> io::Result<()> {
    if st.conn.is_none() {
        st.conn = Some(open(c).map_err(|e| io::Error::new(e.kind(), strip(&e, &c.name)))?);
    }
    st.last_write = Instant::now();
    let s = st.conn.as_mut().expect("connected");
    let mut out = Vec::new();
    for (i, m) in msgs.iter().enumerate() {
        if acked[i] {
            continue;
        }
        out.extend(packet::publish(
            &m.topic,
            &m.payload,
            c.qos as u8,
            c.retain,
            dup,
            ids[i],
        ));
        if out.len() >= 64 << 10 {
            s.write_all(&out)?;
            out.clear();
        }
    }
    s.write_all(&out)?;
    s.flush()?;
    if c.qos == Qos::AtMostOnce {
        return Ok(());
    }
    let mut left = acked.iter().filter(|a| !**a).count();
    while left > 0 {
        let (first, body) = packet::read(s, 64)?;
        match first >> 4 {
            packet::PUBACK if body.len() == 2 => {
                let id = u16::from_be_bytes([body[0], body[1]]);
                if let Some(i) = ids.iter().position(|&x| x == id)
                    && !acked[i]
                {
                    acked[i] = true;
                    left -= 1;
                }
            }
            packet::PINGRESP => {}
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("mqtt: unexpected packet type {other} while waiting for PUBACK"),
                ));
            }
        }
    }
    Ok(())
}

/// PINGREQ, then the PINGRESP (within the read time limit).
fn ping(s: &mut Box<dyn Stream>) -> io::Result<()> {
    s.write_all(&packet::pingreq())?;
    s.flush()?;
    let (first, _) = packet::read(s, 64)?;
    if first >> 4 == packet::PINGRESP {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "mqtt: no PINGRESP",
        ))
    }
}

/// The pinger: every keepalive/2 it pings a connection that has been idle that long. A
/// connection found dead is opened again (1 s, doubling, at most the keepalive, between
/// tries) and the last retained message of each topic is sent once more: a will the broker
/// published meanwhile is replaced by the current state.
fn ping_loop(sh: &Shared) {
    let ka = Duration::from_secs(sh.cfg.keepalive.into());
    let tick = (ka / 2).max(Duration::from_millis(500));
    let mut wait = tick;
    let mut backoff = Duration::from_secs(1);
    loop {
        if sh.sleep(wait) {
            return;
        }
        wait = tick;
        {
            let mut st = sh.state();
            let idle = st.last_write.elapsed() >= tick;
            if let Some(s) = st.conn.as_mut() {
                if !idle {
                    continue;
                }
                if ping(s).is_ok() {
                    st.last_write = Instant::now();
                    continue;
                }
                st.conn = None;
            }
        }
        // dead (or closed by a failed publish): connect again outside the lock, so a
        // publish is not held up by a slow connect
        match open(&sh.cfg) {
            Ok(s) => {
                backoff = Duration::from_secs(1);
                let mut st = sh.state();
                if *sh.stop.lock().unwrap_or_else(PoisonError::into_inner) {
                    return;
                }
                if st.conn.is_none() {
                    st.conn = Some(s);
                    st.last_write = Instant::now();
                    let again = st.retained.clone();
                    if !again.is_empty() && send_all(&sh.cfg, &mut st, &again).is_err() {
                        st.conn = None;
                    }
                }
            }
            Err(_) => {
                wait = backoff;
                backoff = (backoff * 2).min(ka.max(Duration::from_secs(1)));
            }
        }
    }
}

/// Errors of a connection that went away (or stopped answering), worth one more
/// connection.
fn retryable(e: &io::Error) -> bool {
    use io::ErrorKind::*;
    matches!(
        e.kind(),
        UnexpectedEof
            | BrokenPipe
            | ConnectionReset
            | ConnectionAborted
            | NotConnected
            | TimedOut
            | WouldBlock
    )
}

/// The message without the broker's name (connect() adds it; the caller adds it again).
fn strip(e: &io::Error, name: &str) -> String {
    let t = e.to_string();
    t.strip_prefix(&format!("{name}: "))
        .map(str::to_string)
        .unwrap_or(t)
}
