//! One connection: TCP through the caller's connector, the server's INFO, TLS when it or
//! the settings ask for it, CONNECT and the first PING/PONG. Reads answer the server's
//! PINGs and take its later INFOs; a read may be given a time limit.

use crate::proto::{self, Info, Op};
use crate::{Auth, Config, Tls};
use gvnix_http::{Stream, Trust};
use secrecy::ExposeSecret;
use std::io::{self, Write};
use std::net::TcpStream;
use std::time::Duration;

pub(crate) struct Conn {
    s: Box<dyn Stream>,
    /// The same socket (a duplicate), for read time limits and non-blocking polls.
    tcp: TcpStream,
    rd: proto::Reader,
    pub info: Info,
    /// The settings' time limit, for reads not given their own.
    limit: Duration,
}

/// Whether `e` means "no bytes within the time limit" rather than a broken connection.
pub(crate) fn timed_out(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

impl Conn {
    pub fn open(c: &Config) -> io::Result<Conn> {
        let tcp = (c.connector)(&c.host, c.port)?;
        let _ = tcp.set_nodelay(true);
        tcp.set_read_timeout(Some(c.timeout))?;
        tcp.set_write_timeout(Some(c.timeout))?;
        // INFO comes in clear text, before any TLS
        let mut rd = proto::Reader::default();
        let mut plain = tcp.try_clone()?;
        let info = match rd.next(&mut plain) {
            Ok(Op::Info(i)) => i,
            Ok(_) => {
                return Err(proto::bad(
                    "nats: the server did not start with INFO".into(),
                ));
            }
            Err(e) if timed_out(&e) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "nats: no INFO from the server (is it a NATS server?)",
                ));
            }
            Err(e) => return Err(e),
        };
        if rd.pending() > 0 {
            return Err(proto::bad(
                "nats: the server sent more than INFO before CONNECT".into(),
            ));
        }
        let tls = match c.tls {
            Tls::Off if info.tls_required => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "the server requires TLS (and tls=false was given)",
                ));
            }
            Tls::Off => false,
            Tls::Auto => info.tls_required,
            Tls::Required if !info.tls_required && !info.tls_available => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "the server does not offer TLS, which a credential, ca= or tls=true needs \
                     (tls=false sends the credential in clear text)",
                ));
            }
            Tls::Required => true,
        };
        let s: Box<dyn Stream> = if tls {
            let trust = c.ca_pem.as_deref().map_or(Trust::System, Trust::Ca);
            gvnix_http::tls_over(tcp.try_clone()?, &c.host, trust)?
        } else {
            Box::new(tcp.try_clone()?)
        };
        let mut conn = Conn {
            s,
            tcp,
            rd: proto::Reader::default(),
            info,
            limit: c.timeout,
        };
        if c.needs_headers && !conn.info.headers {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the server has no message headers (NATS 2.2 or later is needed for JetStream \
                 and key-value ports)",
            ));
        }
        let (user, pass, token) = match &c.auth {
            Auth::None => (None, None, None),
            Auth::User { user, pass } => (Some(user.as_str()), Some(pass.expose_secret()), None),
            Auth::Token(t) => (None, None, Some(t.expose_secret())),
        };
        let pkt = proto::connect(&proto::Connect {
            name: &c.name,
            tls_required: tls,
            user,
            pass,
            token,
            headers: conn.info.headers,
        });
        // with TLS the handshake happens on this first write: its failures say so
        conn.write(&pkt).map_err(|e| {
            if tls && !timed_out(&e) {
                io::Error::new(e.kind(), format!("TLS: {e}"))
            } else {
                e
            }
        })?;
        // the first PONG says CONNECT was accepted; an -ERR says why not
        loop {
            match conn.next(None) {
                Ok(Op::Pong) => return Ok(conn),
                Ok(Op::Err(e)) => {
                    let kind = if e.to_ascii_lowercase().contains("authorization") {
                        io::ErrorKind::PermissionDenied
                    } else {
                        io::ErrorKind::ConnectionRefused
                    };
                    return Err(io::Error::new(
                        kind,
                        format!("the server refused the connection: {e}"),
                    ));
                }
                Ok(_) => {}
                Err(e) if timed_out(&e) => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "nats: the server did not answer CONNECT",
                    ));
                }
                Err(e) if tls && e.kind() == io::ErrorKind::InvalidData => {
                    return Err(io::Error::new(e.kind(), format!("TLS: {e}")));
                }
                Err(e) => return Err(e),
            }
        }
    }

    pub fn write(&mut self, b: &[u8]) -> io::Result<()> {
        self.s.write_all(b)?;
        self.s.flush()
    }

    /// The next operation other than PING (answered here) and INFO (taken here), waiting
    /// at most `limit` per read (`None`: the settings' time limit).
    pub fn next(&mut self, limit: Option<Duration>) -> io::Result<Op> {
        let l = limit.unwrap_or(self.limit).max(Duration::from_millis(1));
        self.tcp.set_read_timeout(Some(l))?;
        loop {
            match self.rd.next(&mut self.s) {
                Ok(Op::Ping) => self.write(proto::PONG)?,
                Ok(Op::Info(i)) => self.info = i,
                other => return other,
            }
        }
    }

    /// Takes whatever the server sent meanwhile without waiting (PINGs answered), and
    /// returns the operations that matter (errors, messages). An end of stream or a broken
    /// connection is the error.
    pub fn poll(&mut self) -> io::Result<Vec<Op>> {
        self.tcp.set_nonblocking(true)?;
        let mut out = Vec::new();
        let r = loop {
            match self.next(None) {
                Ok(Op::Pong | Op::Ok) => {}
                Ok(op) => out.push(op),
                Err(e) if timed_out(&e) => break Ok(()),
                Err(e) => break Err(e),
            }
        };
        self.tcp.set_nonblocking(false)?;
        r.map(|()| out)
    }

    /// Closes the connection in `slot`, if there is one.
    pub fn drop_from(slot: &mut Option<Conn>) {
        if let Some(c) = slot.take() {
            c.close();
        }
    }

    /// Closes the socket (both ways): a polite end needs no message in NATS.
    pub fn close(self) {
        let _ = self.tcp.shutdown(std::net::Shutdown::Both);
    }
}
