//! gvnix NATS client for nats ports (02 §7.1.3, release 0.1 preview).
//!
//! The client protocol (INFO, CONNECT, PUB, HPUB, SUB, UNSUB, MSG, HMSG, PING/PONG both
//! ways, -ERR), synchronous, enough for gvnix's ports:
//! - [`Publisher`]: core publish (a batch, then PING; the PONG says the server took it),
//!   JetStream publish (every message acknowledged by its stream, `Nats-Msg-Id` so a
//!   message sent again after a reconnect is stored once), key-value puts (a JetStream
//!   publish to `$KV.BUCKET.KEY`) with a heartbeat that puts the last values again;
//! - [`Subscriber`]: a subscription read as bytes (each message a line), ending after a
//!   number of messages, an idle time, a total time or a cancellation.
//!
//! Every connection is made by the caller's connector (`gvnix_http::Connector`), so gvnix's
//! `net.connect` policy and audit see each one; only the server named is used (the cluster
//! addresses INFO advertises are ignored). TLS as gvnix-http's (rustls, Linux only in 0.1,
//! a per-server CA), switched on after INFO as NATS does.

mod conn;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod proto;
mod publisher;
mod subscriber;

pub use publisher::{Message, Mode, PubConfig, Publisher};
pub use subscriber::{SubConfig, Subscriber};

use secrecy::SecretString;
use std::time::Duration;

/// When the connection uses TLS (the server says in INFO whether it requires it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tls {
    /// When the server requires it.
    Auto,
    /// Always; a server that does not offer it is refused (a credential, `ca=`, `tls=true`).
    Required,
    /// Never (`tls=false`); a server that requires it is refused.
    Off,
}

/// How the client logs in.
#[derive(Clone)]
pub enum Auth {
    None,
    User { user: String, pass: SecretString },
    Token(SecretString),
}

/// Where and how to connect.
#[derive(Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub connector: gvnix_http::Connector,
    pub tls: Tls,
    /// PEM certificates trusted for this server instead of the system's roots.
    pub ca_pem: Option<Vec<u8>>,
    /// The connection's name (the server's monitoring shows it).
    pub name: String,
    pub auth: Auth,
    /// How long an answer may take (INFO, PONG, an acknowledgement) before the connection
    /// counts as dead.
    pub timeout: Duration,
    /// JetStream or key-value: the server must have headers (NATS 2.2+).
    pub needs_headers: bool,
    /// What messages name the server as (`nats://host:port`).
    pub label: String,
}

fn invalid(what: &str, s: &str, why: &str) -> String {
    format!("{what} '{}' {why}", s.escape_debug())
}

/// Whether `s` may be published to: not empty, no empty token, no wildcard character
/// (`*`, `>`), no white space or control character, at most 4000 bytes.
pub fn valid_subject(s: &str) -> Result<(), String> {
    let why = if s.is_empty() {
        "is empty"
    } else if s.contains(['*', '>']) {
        "has a wildcard (* or >)"
    } else if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        "has white space or a control character"
    } else if s.split('.').any(str::is_empty) {
        "has an empty token (a leading, trailing or double dot)"
    } else if s.len() > 4000 {
        "is over 4000 bytes"
    } else {
        return Ok(());
    };
    Err(invalid("subject", s, why))
}

/// Whether `s` may be subscribed to: as [`valid_subject`], but a token may be the wildcard
/// `*`, and the last one `>`.
pub fn valid_filter(s: &str) -> Result<(), String> {
    let toks: Vec<&str> = s.split('.').collect();
    let why = if s.is_empty() {
        "is empty"
    } else if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        "has white space or a control character"
    } else if toks.iter().any(|t| t.is_empty()) {
        "has an empty token (a leading, trailing or double dot)"
    } else if toks.iter().enumerate().any(|(i, t)| {
        (t.contains('>') && (*t != ">" || i + 1 != toks.len())) || (t.contains('*') && *t != "*")
    }) {
        "has a wildcard inside a token (* is a whole token, > the whole last one)"
    } else if s.len() > 4000 {
        "is over 4000 bytes"
    } else {
        return Ok(());
    };
    Err(invalid("subject", s, why))
}

/// A key-value bucket's name: `[a-zA-Z0-9_-]+`.
pub fn valid_bucket(b: &str) -> Result<(), String> {
    if !b.is_empty()
        && b.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        Ok(())
    } else {
        Err(invalid("bucket", b, "is not [a-zA-Z0-9_-]+"))
    }
}

/// A key-value key: `[-/_=.a-zA-Z0-9]+`, no leading or trailing dot, no empty token, not
/// `_kv…` (reserved).
pub fn valid_key(k: &str) -> Result<(), String> {
    let why = if k.is_empty() {
        "is empty"
    } else if !k
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-/_=.".contains(c))
    {
        "has a character outside [-/_=.a-zA-Z0-9]"
    } else if k.split('.').any(str::is_empty) {
        "has an empty token (a leading, trailing or double dot)"
    } else if k.starts_with("_kv") {
        "starts with _kv (reserved)"
    } else {
        return Ok(());
    };
    Err(invalid("key", k, why))
}

/// A queue group's name: one token, no wildcard.
pub fn valid_queue(q: &str) -> Result<(), String> {
    if !q.is_empty()
        && !q.contains(['*', '>'])
        && !q.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        Ok(())
    } else {
        Err(invalid(
            "queue group",
            q,
            "is empty or has a wildcard or white space",
        ))
    }
}

/// A short random token (an inbox's), from the system's random source; the time and
/// process id when there is none.
pub(crate) fn nuid() -> String {
    use std::io::Read;
    let mut b = [0u8; 12];
    let ok = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .is_ok();
    if !ok {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        b.copy_from_slice(&(t ^ u128::from(std::process::id()) << 64).to_le_bytes()[..12]);
    }
    const A: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    b.iter()
        .map(|x| A[usize::from(*x) % A.len()] as char)
        .collect()
}

#[cfg(test)]
mod tests;
