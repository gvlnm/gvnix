//! Secrets from a Vault or OpenBao server (02 §10.2). gvnix asks for the names in
//! `$GVNIX_HOME/vault.yml` only, reads and never writes, and keeps nothing on the disk. When the
//! server cannot be reached the secret is an error, never an older value.
//!
//! The caller connects (`net.connect`) and reads the login secret (`secret.read`), so both are
//! authorized and audited there.

mod config;

pub use config::{Config, Entry, Login};

use gvnix_http::{Stream, Trust};
use gvnix_secrets::{ExposeSecret as _, Secret, SecretRef, SecretString};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// Connects to `(scheme, host, port)` within the time.
pub type Connect<'a> = &'a dyn Fn(&str, &str, u16, Duration) -> io::Result<TcpStream>;
/// Reads a secret of the environment or the files.
pub type Local<'a> = &'a dyn Fn(&str) -> Result<Secret, String>;

/// No answer of a sane server is longer.
const MOST: u64 = 1024 * 1024;

/// A login of this process, used again until it is nearly over (`gvnix serve`, `retry --watch`).
struct Session {
    token: SecretString,
    until: Instant,
}

/// By server and login.
static SESSIONS: Mutex<BTreeMap<String, Session>> = Mutex::new(BTreeMap::new());

/// `(method, path, token, body)`.
type Ask<'a> = &'a dyn Fn(&str, &str, Option<&SecretString>, &[u8]) -> Result<Answer, String>;

/// The secret `r`, when `vault.yml` names it.
pub fn get(
    c: &Config,
    r: &SecretRef,
    connect: Connect,
    local: Local,
) -> Result<Option<Secret>, String> {
    let Some(e) = c.entry(r) else {
        return Ok(None);
    };
    read(c, e, connect, local)
        .map(Some)
        .map_err(|m| format!("secret {}: vault {}: {m}", r.resource(), c.address))
}

fn read(c: &Config, e: &Entry, connect: Connect, local: Local) -> Result<Secret, String> {
    let ask = |method: &str, path: &str, token: Option<&SecretString>, body: &[u8]| {
        request(c, connect, method, path, token, body)
    };
    let (mut token, again) = login(c, &ask, local, true)?;
    let target = e.target();
    let mut a = ask("GET", &target, token.as_ref(), b"")?;
    if a.status == 403 && again {
        // the login of before may have been taken back since
        token = login(c, &ask, local, false)?.0;
        a = ask("GET", &target, token.as_ref(), b"")?;
    }
    match a.status {
        200 => fields(e, &a),
        404 if a.json["data"]["metadata"].is_object() => {
            Err(format!("{}: its newest version is deleted", e.path))
        }
        404 => Err(format!("{}: there is no such secret", e.path)),
        403 => Err(format!(
            "{}: not allowed (the login may not read it, has ended, or there is no such mount)",
            e.path
        )),
        _ => Err(format!("{}: {}", e.path, a.refusal())),
    }
}

/// The token to send, and whether it is one from before.
fn login(
    c: &Config,
    ask: Ask,
    local: Local,
    old: bool,
) -> Result<(Option<SecretString>, bool), String> {
    let field = |s: &Secret, name: &str, f: &str| {
        if !s.allows_host(&c.server.host) {
            return Err(format!("login: secret {name} is bound to other hosts"));
        }
        s.get(f)
            .cloned()
            .ok_or_else(|| format!("login: secret {name} has no field {f}"))
    };
    let (credential, mount) = match &c.login {
        Login::Agent {} => return Ok((None, false)),
        Login::Token { credential, file } => {
            if let Some(n) = credential {
                return Ok((Some(field(&local(n)?, n, "token")?), false));
            }
            let f = file.as_deref().unwrap_or_default();
            let t = std::fs::read_to_string(f)
                .map_err(|e| format!("login: {f}: {}", gvnix_sys::error_text(&e)))?;
            let t = Zeroizing::new(t);
            return Ok((Some(SecretString::from(t.trim())), false));
        }
        Login::Approle { credential, mount } => (credential, mount),
    };
    // held while logging in: two stages of one command log in once
    let mut held = SESSIONS.lock().unwrap_or_else(|p| p.into_inner());
    let server = format!("{} {mount} {credential}", c.address);
    if let Some(s) = held.get(&server)
        && old
        && Instant::now() < s.until
    {
        return Ok((Some(s.token.clone()), true));
    }
    held.remove(&server);
    let s = local(credential)?;
    let (role, secret) = (
        field(&s, credential, "role_id")?,
        field(&s, credential, "secret_id")?,
    );
    let body = serde_json::json!({
        "role_id": role.expose_secret(), "secret_id": secret.expose_secret(),
    });
    let body = Zeroizing::new(body.to_string());
    let path = format!("auth/{}/login", config::encode(mount));
    let a = ask("POST", &path, None, body.as_bytes())?;
    let auth = &a.json["auth"];
    let Some(token) = auth["client_token"].as_str().filter(|_| a.status == 200) else {
        return Err(format!("login ({mount}): {}", a.refusal()));
    };
    let token = SecretString::from(token);
    let secs = auth["lease_duration"].as_u64().unwrap_or(0).min(86_400);
    let until = Instant::now() + Duration::from_secs(secs / 5 * 4);
    let session = Session {
        token: token.clone(),
        until,
    };
    held.insert(server, session);
    Ok((Some(token), false))
}

struct Answer {
    status: u16,
    json: Value,
}

impl Answer {
    /// What the server gives as its reason: its text, short and on one line.
    fn refusal(&self) -> String {
        if (300..400).contains(&self.status) {
            return format!(
                "it sends us to another address ({}); put that one in vault.yml",
                self.status
            );
        }
        let all = self.json["errors"].as_array();
        let text: Vec<&str> = all
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let text: String = text
            .join("; ")
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect();
        match (self.status, text.is_empty()) {
            (503, _) => "it is sealed or not ready (503)".into(),
            (s, true) => format!("answer {s}"),
            (s, false) => format!("{text} ({s})"),
        }
    }
}

/// One request, over within twice the time that `vault.yml` gives.
fn request(
    c: &Config,
    connect: Connect,
    method: &str,
    path: &str,
    token: Option<&SecretString>,
    body: &[u8],
) -> Result<Answer, String> {
    let until = Instant::now() + c.timeout;
    let io = |e: io::Error| match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
            format!("no answer in {} s", c.timeout.as_secs())
        }
        _ => {
            let t = gvnix_sys::error_text(&e);
            let own = if t.contains("UnknownIssuer") {
                " (for a CA of your own: ca: FILE in vault.yml)"
            } else {
                ""
            };
            format!("{t}{own}")
        }
    };
    let scheme = if c.server.https { "https" } else { "http" };
    let host = &c.server.host;
    let ca = match &c.ca {
        Some(f) if c.server.https => Some(
            std::fs::read(f)
                .map_err(|e| format!("ca {}: {}", f.display(), gvnix_sys::error_text(&e)))?,
        ),
        _ => None,
    };
    let tcp = connect(scheme, host, c.server.port, c.timeout).map_err(io)?;
    tcp.set_read_timeout(Some(c.timeout)).map_err(io)?;
    tcp.set_write_timeout(Some(c.timeout)).map_err(io)?;
    let stream: Box<dyn Stream> = if c.server.https {
        let trust = ca.as_deref().map_or(Trust::System, Trust::Ca);
        gvnix_http::tls_over(tcp, host, trust).map_err(io)?
    } else {
        Box::new(tcp)
    };
    let mut headers = vec![
        ("host".to_string(), c.server.host_header(host)),
        ("x-vault-request".to_string(), "true".to_string()),
    ];
    if let Some(t) = token {
        headers.push(("x-vault-token".into(), t.expose_secret().into()));
    }
    if !body.is_empty() {
        headers.push(("content-type".into(), "application/json".into()));
    }
    let stream = Box::new(Until { stream, until });
    let answer = gvnix_http::exchange(stream, method, &format!("/v1/{path}"), &headers, body);
    let mut a = answer.map_err(io)?;
    let mut text = Zeroizing::new(Vec::new());
    (&mut a.body)
        .take(MOST + 1)
        .read_to_end(&mut text)
        .map_err(io)?;
    if text.len() as u64 > MOST {
        return Err("the answer is longer than 1 MiB".into());
    }
    let json = serde_json::from_slice(&text).unwrap_or(Value::Null);
    if a.status == 200 && !json.is_object() {
        // never the text: it may hold the value
        return Err("the answer is not JSON: is this a Vault server?".into());
    }
    Ok(Answer {
        status: a.status,
        json,
    })
}

/// A stream that ends when its time is over, also when bytes keep trickling in.
struct Until {
    stream: Box<dyn Stream>,
    until: Instant,
}

impl Until {
    fn check(&self) -> io::Result<()> {
        if Instant::now() > self.until {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }
}

impl Read for Until {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.check()?;
        self.stream.read(b)
    }
}

impl Write for Until {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.check()?;
        self.stream.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// The fields of the answer, as `vault.yml` wants them.
fn fields(e: &Entry, a: &Answer) -> Result<Secret, String> {
    let data = match e.kv {
        Some(1) => &a.json["data"],
        _ => &a.json["data"]["data"],
    };
    let Some(data) = data.as_object() else {
        return Err(format!(
            "{}: the answer has no fields (kv: 1 or 2 in vault.yml?)",
            e.path
        ));
    };
    let text = |there: &str| match data.get(there) {
        Some(Value::String(s)) => Ok(SecretString::from(s.as_str())),
        Some(v @ (Value::Number(_) | Value::Bool(_))) => Ok(SecretString::from(v.to_string())),
        Some(_) => Err(format!("{}: field {there} is not a text", e.path)),
        None => Err(format!("{}: there is no field {there}", e.path)),
    };
    let mut out = BTreeMap::new();
    match &e.fields {
        Some(names) => {
            for (here, there) in names {
                out.insert(here.clone(), text(there)?);
            }
        }
        None => {
            for there in data.keys() {
                out.insert(there.clone(), text(there)?);
            }
        }
    }
    if let Some(h) = &e.hosts {
        out.insert("hosts".into(), SecretString::from(h.join(",")));
    }
    let s = Secret {
        fields: out,
        hosts: None,
    };
    Ok(s.take_hosts())
}

#[cfg(test)]
mod tests;
