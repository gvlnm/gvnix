//! The publisher: one connection, batches of messages. Core: PUBs then a PING, the PONG
//! says the server took them. JetStream (and key-value): each message's acknowledgement
//! awaited, `Nats-Msg-Id` set so a message sent again is stored once. A keeper thread
//! answers the server's PINGs while the stage is idle and, with a heartbeat, puts the last
//! value of each key again.

use crate::conn::Conn;
use crate::proto::{self, Op};
use crate::{Config, nuid, valid_subject};
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How messages are delivered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Core NATS: to the subscribers there are, at most once.
    Core,
    /// JetStream (also key-value puts): each message acknowledged by the stream that
    /// stores it; `expect_stream` must be that stream's name.
    JetStream { expect_stream: Option<String> },
}

#[derive(Clone)]
pub struct PubConfig {
    pub conn: Config,
    pub mode: Mode,
    /// Key-value: put the last value of each subject (key) again when this long passed
    /// since its last put (at most [`HEARTBEAT_MAX`] keys).
    pub heartbeat: Option<Duration>,
}

/// One message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub subject: String,
    pub payload: Vec<u8>,
}

/// The most keys a heartbeat puts again.
pub const HEARTBEAT_MAX: usize = 256;

struct State {
    conn: Option<Conn>,
    /// This connection's inbox (`_INBOX.<nuid>`), JetStream acknowledgements come to
    /// `<inbox>.<n>`.
    inbox: String,
    /// Numbers messages: the reply subject and the message id.
    next: u64,
    /// With a heartbeat: the last message of each subject and when it was put.
    last: Vec<(Message, Instant)>,
}

struct Shared {
    cfg: PubConfig,
    /// The message id's prefix: `<name>-<start time in ns>`.
    id_prefix: String,
    st: Mutex<State>,
    stop: Mutex<bool>,
    wake: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn named(&self, e: io::Error) -> io::Error {
        io::Error::new(e.kind(), format!("{}: {e}", self.cfg.conn.label))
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
    keeper: Option<JoinHandle<()>>,
}

impl Publisher {
    pub fn new(cfg: PubConfig) -> Self {
        let t0 = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        Publisher {
            sh: Arc::new(Shared {
                id_prefix: format!("{}-{t0}", cfg.conn.name),
                cfg,
                st: Mutex::new(State {
                    conn: None,
                    inbox: String::new(),
                    next: 0,
                    last: Vec::new(),
                }),
                stop: Mutex::new(false),
                wake: Condvar::new(),
            }),
            keeper: None,
        }
    }

    /// Opens the connection if there is none, and starts the keeper.
    pub fn connect(&mut self) -> io::Result<()> {
        {
            let mut st = self.sh.state();
            if st.conn.is_none() {
                open(&self.sh.cfg, &mut st).map_err(|e| self.sh.named(e))?;
            }
        }
        if self.keeper.is_none() {
            *self.sh.stop.lock().unwrap_or_else(PoisonError::into_inner) = false;
            let sh = self.sh.clone();
            self.keeper = Some(
                std::thread::Builder::new()
                    .name("gvnix-nats-keep".into())
                    .spawn(move || keep(&sh))?,
            );
        }
        Ok(())
    }

    /// The server's largest message, once connected.
    pub fn max_payload(&self) -> Option<u64> {
        self.sh.state().conn.as_ref().map(|c| c.info.max_payload)
    }

    /// Publishes `msgs` and waits until the server took them (core: the PONG after them;
    /// JetStream: every acknowledgement). Every subject and size is checked before any is
    /// sent. A connection that fails on the way is opened again once and what is not
    /// confirmed is sent again; a second failure, or an error the server sent, is the
    /// error.
    pub fn publish(&mut self, msgs: &[Message]) -> io::Result<()> {
        for m in msgs {
            valid_subject(&m.subject).map_err(|w| {
                self.sh
                    .named(io::Error::new(io::ErrorKind::InvalidInput, w))
            })?;
        }
        self.connect()?;
        let sh = self.sh.clone();
        let mut st = sh.state();
        let max = st.conn.as_ref().map_or(1 << 20, |c| c.info.max_payload);
        if let Some(m) = msgs.iter().find(|m| m.payload.len() as u64 > max) {
            return Err(sh.named(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "a message to '{}' has {} bytes, over the server's max_payload ({max})",
                    m.subject.escape_debug(),
                    m.payload.len()
                ),
            )));
        }
        let r = send_all(&sh, &mut st, msgs);
        if r.is_ok() && sh.cfg.heartbeat.is_some() {
            let now = Instant::now();
            for m in msgs {
                remember(&mut st.last, m, now);
            }
        }
        r.map_err(|e| sh.named(e))
    }

    /// Stops the keeper and closes the connection. Every message was confirmed already.
    pub fn close(&mut self) {
        *self.sh.stop.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.sh.wake.notify_all();
        if let Some(t) = self.keeper.take() {
            let _ = t.join();
        }
        if let Some(c) = self.sh.state().conn.take() {
            c.close();
        }
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        self.close();
    }
}

/// Keeps the last message of `m`'s subject (at most [`HEARTBEAT_MAX`] subjects).
fn remember(last: &mut Vec<(Message, Instant)>, m: &Message, now: Instant) {
    if let Some((old, t)) = last.iter_mut().find(|(o, _)| o.subject == m.subject) {
        old.payload.clone_from(&m.payload);
        *t = now;
    } else if last.len() < HEARTBEAT_MAX {
        last.push((m.clone(), now));
    }
}

/// A new connection; for JetStream, the subscription to its inbox.
fn open(c: &PubConfig, st: &mut State) -> io::Result<()> {
    let mut conn = Conn::open(&c.conn)?;
    if matches!(c.mode, Mode::JetStream { .. }) {
        st.inbox = format!("_INBOX.{}", nuid());
        conn.write(&proto::subscribe(&format!("{}.*", st.inbox), None, 1))?;
    }
    st.conn = Some(conn);
    Ok(())
}

/// An error the server reported: not worth another connection.
fn server(m: String) -> io::Error {
    io::Error::other(m)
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

fn send_all(sh: &Shared, st: &mut State, msgs: &[Message]) -> io::Result<()> {
    let ids: Vec<u64> = msgs
        .iter()
        .map(|_| {
            st.next += 1;
            st.next
        })
        .collect();
    let mut done = vec![false; msgs.len()];
    match attempt(sh, st, msgs, &ids, &mut done) {
        Ok(()) => Ok(()),
        Err(e) if !retryable(&e) => {
            Conn::drop_from(&mut st.conn);
            Err(e)
        }
        Err(_) => {
            // the connection dropped (or stopped answering): once more, what is not confirmed
            Conn::drop_from(&mut st.conn);
            attempt(sh, st, msgs, &ids, &mut done).inspect_err(|_| {
                Conn::drop_from(&mut st.conn);
            })
        }
    }
}

fn attempt(
    sh: &Shared,
    st: &mut State,
    msgs: &[Message],
    ids: &[u64],
    done: &mut [bool],
) -> io::Result<()> {
    if st.conn.is_none() {
        open(&sh.cfg, st)?;
    }
    let js = match &sh.cfg.mode {
        Mode::Core => None,
        Mode::JetStream { expect_stream } => Some(expect_stream.as_deref()),
    };
    let inbox = st.inbox.clone();
    let conn = st.conn.as_mut().expect("connected");
    let mut out = Vec::new();
    for (i, m) in msgs.iter().enumerate() {
        if done[i] {
            continue;
        }
        match js {
            None => proto::publish(&mut out, &m.subject, None, &m.payload),
            Some(expect) => {
                let id = format!("{}-{}", sh.id_prefix, ids[i]);
                let reply = format!("{inbox}.{}", ids[i]);
                let mut h = vec![("Nats-Msg-Id", id.as_str())];
                if let Some(s) = expect {
                    h.push(("Nats-Expected-Stream", s));
                }
                proto::hpublish(&mut out, &m.subject, Some(&reply), &h, &m.payload);
            }
        }
        if out.len() >= 64 << 10 {
            conn.write(&out)?;
            out.clear();
        }
    }
    out.extend_from_slice(proto::PING);
    conn.write(&out)?;
    let mut left = if js.is_some() {
        done.iter().filter(|d| !**d).count()
    } else {
        0
    };
    let mut pong = false;
    while left > 0 || !pong {
        match conn.next(None)? {
            Op::Pong => {
                pong = true;
                if js.is_none() {
                    done.iter_mut().for_each(|d| *d = true);
                }
            }
            Op::Err(e) => return Err(server(format!("the server: {e}"))),
            Op::Msg {
                subject,
                sid: 1,
                headers,
                payload,
                ..
            } if js.is_some() => {
                let Some(n) = subject
                    .strip_prefix(inbox.as_str())
                    .and_then(|r| r.strip_prefix('.'))
                    .and_then(|r| r.parse::<u64>().ok())
                else {
                    continue;
                };
                let Some(i) = ids.iter().position(|x| *x == n).filter(|i| !done[*i]) else {
                    continue;
                };
                if let Some(h) = &headers
                    && proto::status(h) == Some(503)
                {
                    return Err(server(format!(
                        "no JetStream stream stores '{}'{}",
                        msgs[i].subject.escape_debug(),
                        if msgs[i].subject.starts_with("$KV.") {
                            " (does the key-value bucket exist?)"
                        } else {
                            ""
                        }
                    )));
                }
                ack(&payload, &msgs[i].subject)?;
                done[i] = true;
                left -= 1;
            }
            _ => {}
        }
    }
    Ok(())
}

/// A JetStream acknowledgement: `{"stream":…,"seq":…}`, or `{"error":{…}}`.
fn ack(payload: &[u8], subject: &str) -> io::Result<()> {
    let v: serde_json::Value = serde_json::from_slice(payload).map_err(|_| {
        server(format!(
            "'{}': the answer is not a JetStream acknowledgement",
            subject.escape_debug()
        ))
    })?;
    if let Some(e) = v.get("error") {
        let d = e
            .get("description")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("an error");
        let code = e
            .get("err_code")
            .or_else(|| e.get("code"))
            .and_then(serde_json::Value::as_u64)
            .map_or(String::new(), |c| format!(" ({c})"));
        return Err(server(format!(
            "'{}': JetStream refused it: {d}{code}",
            subject.escape_debug()
        )));
    }
    if v.get("stream").is_none() {
        return Err(server(format!(
            "'{}': the answer is not a JetStream acknowledgement",
            subject.escape_debug()
        )));
    }
    Ok(())
}

/// The keeper: takes what the server sends while the stage is idle (its PINGs answered,
/// so a quiet stage keeps its connection) and, with a heartbeat, puts every key whose last
/// put is a heartbeat old again. A connection found dead is dropped; the heartbeat opens a
/// new one (1 s, doubling, up to the heartbeat, between tries), a publish opens one too.
fn keep(sh: &Shared) {
    let hb = sh.cfg.heartbeat;
    let tick = if hb.is_some() {
        Duration::from_millis(500)
    } else {
        Duration::from_secs(5)
    };
    let mut wait = tick;
    let mut backoff = Duration::from_secs(1);
    loop {
        if sh.sleep(wait) {
            return;
        }
        wait = tick;
        let mut st = sh.state();
        if let Some(c) = st.conn.as_mut()
            && c.poll().is_err()
        {
            Conn::drop_from(&mut st.conn);
        }
        let Some(hb) = hb else { continue };
        let due: Vec<Message> = st
            .last
            .iter()
            .filter(|(_, t)| t.elapsed() >= hb)
            .map(|(m, _)| m.clone())
            .collect();
        if due.is_empty() {
            continue;
        }
        match send_all(sh, &mut st, &due) {
            Ok(()) => {
                backoff = Duration::from_secs(1);
                let now = Instant::now();
                for m in &due {
                    remember(&mut st.last, m, now);
                }
            }
            Err(_) => {
                wait = backoff;
                backoff = (backoff * 2).min(hb.max(Duration::from_secs(1)));
            }
        }
    }
}
