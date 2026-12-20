//! A subscription read as bytes: each message's payload, then a newline unless it ends
//! in one. It ends after `max` messages, `idle` without one, `run_for` in all, or when
//! `cancel` is set. A dropped connection is opened again (1 s, doubling, up to 30 s) and
//! the subscription made again; core NATS keeps nothing for a client that is away.

use crate::conn::{Conn, timed_out};
use crate::proto::{self, Op};
use crate::{Config, valid_filter, valid_queue};
use std::io::{self, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct SubConfig {
    pub conn: Config,
    /// May hold wildcards (`*` tokens, a last `>`).
    pub subject: String,
    /// A queue group: each message goes to one member.
    pub queue: Option<String>,
    pub max: Option<u64>,
    pub idle: Option<Duration>,
    pub run_for: Option<Duration>,
    pub cancel: Arc<AtomicBool>,
}

impl SubConfig {
    /// Whether the subscription ends by itself.
    pub fn bounded(&self) -> bool {
        self.max.is_some() || self.idle.is_some() || self.run_for.is_some()
    }
}

/// How often a waiting read looks at the bounds and the cancellation.
const TICK: Duration = Duration::from_millis(200);
const SID: u64 = 1;

pub struct Subscriber {
    cfg: SubConfig,
    conn: Option<Conn>,
    out: Vec<u8>,
    pos: usize,
    got: u64,
    start: Instant,
    last: Instant,
    done: bool,
    /// A connection was made once: later failures are waited out, the first is the error.
    ever: bool,
    backoff: Duration,
    retry_at: Option<Instant>,
}

impl Subscriber {
    /// Checks the subject and queue group and subscribes (so a wrong server, credential
    /// or permission fails the stage at once).
    pub fn new(cfg: SubConfig) -> io::Result<Subscriber> {
        let name = |e: String| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{}: {e}", cfg.conn.label),
            )
        };
        valid_filter(&cfg.subject).map_err(name)?;
        if let Some(q) = &cfg.queue {
            valid_queue(q).map_err(name)?;
        }
        let now = Instant::now();
        let mut s = Subscriber {
            cfg,
            conn: None,
            out: Vec::new(),
            pos: 0,
            got: 0,
            start: now,
            last: now,
            done: false,
            ever: false,
            backoff: Duration::from_secs(1),
            retry_at: None,
        };
        s.open().map_err(|e| s.named(e))?;
        Ok(s)
    }

    fn named(&self, e: io::Error) -> io::Error {
        io::Error::new(e.kind(), format!("{}: {e}", self.cfg.conn.label))
    }

    /// A connection with the subscription (and, with `max`, the server told to end it
    /// after the messages still wanted); the PONG confirms it, an -ERR refuses it.
    fn open(&mut self) -> io::Result<()> {
        let mut c = Conn::open(&self.cfg.conn)?;
        let mut out = proto::subscribe(&self.cfg.subject, self.cfg.queue.as_deref(), SID);
        if let Some(m) = self.cfg.max {
            out.extend(proto::unsubscribe(
                SID,
                Some(m.saturating_sub(self.got).max(1)),
            ));
        }
        out.extend_from_slice(proto::PING);
        c.write(&out)?;
        loop {
            match c.next(None)? {
                Op::Pong => break,
                Op::Err(e) => {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("the server: {e}"),
                    ));
                }
                Op::Msg {
                    sid: SID, payload, ..
                } => self.push(payload),
                _ => {}
            }
        }
        self.conn = Some(c);
        self.ever = true;
        self.backoff = Duration::from_secs(1);
        Ok(())
    }

    fn push(&mut self, mut p: Vec<u8>) {
        if self.cfg.max.is_some_and(|m| self.got >= m) {
            return;
        }
        if p.last() != Some(&b'\n') {
            p.push(b'\n');
        }
        self.out.extend_from_slice(&p);
        self.got += 1;
        self.last = Instant::now();
    }

    fn should_end(&self) -> bool {
        self.cfg.cancel.load(Ordering::Relaxed)
            || self.cfg.max.is_some_and(|m| self.got >= m)
            || self.cfg.run_for.is_some_and(|d| self.start.elapsed() >= d)
            || self.cfg.idle.is_some_and(|d| self.last.elapsed() >= d)
    }

    fn end(&mut self) {
        self.done = true;
        if let Some(mut c) = self.conn.take() {
            let _ = c.write(&proto::unsubscribe(SID, None));
            c.close();
        }
    }

    /// The time left before a bound ends the subscription, at most [`TICK`].
    fn wait(&self) -> Duration {
        let mut w = TICK;
        if let Some(d) = self.cfg.run_for {
            w = w.min(d.saturating_sub(self.start.elapsed()));
        }
        if let Some(d) = self.cfg.idle {
            w = w.min(d.saturating_sub(self.last.elapsed()));
        }
        w.max(Duration::from_millis(1))
    }

    fn step(&mut self) -> io::Result<()> {
        if self.conn.is_none() {
            if let Some(t) = self.retry_at {
                let now = Instant::now();
                if now < t {
                    std::thread::sleep((t - now).min(self.wait()));
                    return Ok(());
                }
            }
            if let Err(e) = self.open() {
                if !self.ever || e.kind() == io::ErrorKind::PermissionDenied {
                    return Err(self.named(e));
                }
                self.retry_at = Some(Instant::now() + self.backoff);
                self.backoff = (self.backoff * 2).min(Duration::from_secs(30));
            }
            return Ok(());
        }
        let w = self.wait();
        let c = self.conn.as_mut().expect("connected");
        match c.next(Some(w)) {
            Ok(Op::Msg {
                sid: SID, payload, ..
            }) => self.push(payload),
            Ok(Op::Err(e)) if e.to_ascii_lowercase().contains("permission") => {
                return Err(self.named(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("the server: {e}"),
                )));
            }
            Ok(Op::Err(_)) => {
                // a slow consumer, a stale connection: the server closes it; open again
                Conn::drop_from(&mut self.conn);
            }
            Ok(_) => {}
            Err(e) if timed_out(&e) => {}
            Err(_) => {
                Conn::drop_from(&mut self.conn);
                self.retry_at = Some(Instant::now() + self.backoff);
                self.backoff = (self.backoff * 2).min(Duration::from_secs(30));
            }
        }
        Ok(())
    }
}

impl Read for Subscriber {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.pos < self.out.len() {
                let n = buf.len().min(self.out.len() - self.pos);
                buf[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            self.out.clear();
            self.pos = 0;
            if self.done {
                return Ok(0);
            }
            if self.should_end() {
                self.end();
                return Ok(0);
            }
            self.step()?;
        }
    }
}

impl Drop for Subscriber {
    fn drop(&mut self) {
        if let Some(c) = self.conn.take() {
            c.close();
        }
    }
}
