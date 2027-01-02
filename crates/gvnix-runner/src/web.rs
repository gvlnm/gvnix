//! `--port in=https://…` (02 §7.1.5): a page or file of a web server as an input.
//!
//! The policy is asked for every address, also of a redirect; a credential goes only to the
//! server it was given for, and never in the clear to another computer. A connection that is
//! lost is taken up again where it ended when the server says that it is still the same file;
//! otherwise it is an error: never a file put together from two versions.

use crate::inputs::Open;
use base64::Engine as _;
use gvnix_applet_api::Authz;
use gvnix_applet_api::cred::{ExposeSecret as _, SecretString};
use gvnix_http::url::Url;
use gvnix_http::{Body, Connector, Endpoint, Response};
use gvnix_ports::HttpTarget;
use std::ffi::OsString;
use std::io::{self, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Redirects in a row.
const HOPS: usize = 10;

/// Requests for the same piece.
const TRIES: u32 = 3;

/// Times that one input is taken up again.
const RESUMES: u32 = 10;

struct Web {
    t: HttpTarget,
    /// The header `authorization`.
    login: Option<SecretString>,
    ca: Option<Vec<u8>>,
    http: Connector,
    https: Connector,
    authz: Arc<Authz>,
    command: String,
    cancel: Arc<AtomicBool>,
}

/// How to open the input; the credential and the CA file are read now.
pub(crate) fn opener(st: &crate::s3::Stage<'_>, t: &HttpTarget) -> Result<Open, String> {
    let login = match &t.cred {
        None => None,
        Some(c) => Some(login(st, t, c).map_err(|m| format!("{}: {m}", t.uri()))?),
    };
    let web = Arc::new(Web {
        login,
        ca: crate::s3::read_ca(st, &t.uri(), t.ca.as_deref())?,
        http: crate::s3::connector(st, "http"),
        https: crate::s3::connector(st, "https"),
        authz: st.authz.clone(),
        command: st.name.to_string(),
        cancel: st.cancel.clone(),
        t: t.clone(),
    });
    Ok(Arc::new(move || Ok(Box::new(Reader::open(web.clone())?))))
}

fn login(st: &crate::s3::Stage<'_>, t: &HttpTarget, cred: &str) -> Result<SecretString, String> {
    let env = |k: &str| st.env.get(&OsString::from(k)).cloned();
    let s = gvnix_applet_api::cred::lookup(
        st.authz,
        &env,
        st.secrets.profile.as_deref(),
        &format!("{} secret.read", st.name),
        &format!("@cred:{cred}"),
        Some(&t.url.host),
    )
    .map_err(|e| e.to_string())?;
    let user = s.get("username").or_else(|| s.get("user"));
    let text = match (user, s.get("password"), s.get("token")) {
        (Some(u), Some(p), _) => {
            let pair = format!("{}:{}", u.expose_secret(), p.expose_secret());
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(pair)
            )
        }
        (None, None, Some(tok)) => format!("Bearer {}", tok.expose_secret()),
        _ => {
            return Err(format!(
                "@cred:{cred} needs the fields username and password, or token"
            ));
        }
    };
    Ok(SecretString::from(text))
}

/// Where a redirect goes; never from https to http.
fn next_url(from: &Url, location: &str) -> Result<Url, String> {
    let to = from.join(location).map_err(|e| e.message)?;
    if from.https && !to.https {
        return Err(format!(
            "redirected from https to {}: refused, as others could read and change it",
            to.masked()
        ));
    }
    if to.userinfo.is_some() {
        return Err(format!(
            "redirected to {} with a login: refused",
            to.masked()
        ));
    }
    Ok(to)
}

/// The path and query as they can stand in a request line.
fn request_target(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            0x21..=0x7e => o.push(char::from(b)),
            b => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

fn retryable(e: &io::Error) -> bool {
    use io::ErrorKind as K;
    !matches!(
        e.kind(),
        K::NotFound | K::PermissionDenied | K::InvalidInput | K::InvalidData | K::Interrupted
    )
}

fn why(status: u16) -> String {
    let m = match status {
        401 => "it asks for a login (#cred=NAME)",
        403 => "forbidden",
        404 => "not found",
        410 => "gone",
        429 => "too many requests",
        500..=599 => "the server failed",
        _ => "no data",
    };
    format!("{m} (status {status})")
}

impl Web {
    fn told(&self, e: &io::Error) -> io::Error {
        let m = match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                format!("no answer for {} s", crate::s3::TIMEOUT.as_secs())
            }
            _ => gvnix_sys::error_text(e),
        };
        io::Error::new(e.kind(), format!("{}: {m}", self.t.uri()))
    }

    fn bad(&self, m: &str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, format!("{}: {m}", self.t.uri()))
    }

    fn send(&self, u: &Url, extra: &[(String, String)]) -> io::Result<Response> {
        let mut headers = vec![
            ("host".to_string(), u.host_header()),
            ("user-agent".to_string(), "gvnix".to_string()),
            ("accept".to_string(), "*/*".to_string()),
            // the bytes as they are stored: what a position means does not change
            ("accept-encoding".to_string(), "identity".to_string()),
        ];
        let own =
            (u.https, &u.host, u.port) == (self.t.url.https, &self.t.url.host, self.t.url.port);
        if own && let Some(l) = &self.login {
            headers.push(("authorization".to_string(), l.expose_secret().to_string()));
        }
        headers.extend_from_slice(extra);
        let ep = Endpoint {
            https: u.https,
            host: u.host.clone(),
            port: u.port,
        };
        let connector = if u.https { &self.https } else { &self.http };
        let ca = self.ca.as_deref().filter(|_| own);
        let s = gvnix_http::open(&ep, &u.host, connector, ca)?;
        gvnix_http::exchange(s, "GET", &request_target(&u.target), &headers, &[])
    }

    /// One request, and where it is sent on to.
    fn follow(&self, extra: &[(String, String)]) -> io::Result<Response> {
        let mut u = self.t.url.clone();
        for _ in 0..=HOPS {
            let r = self.send(&u, extra).map_err(|e| self.told(&e))?;
            if !matches!(r.status, 301 | 302 | 303 | 307 | 308) {
                return Ok(r);
            }
            let Some(to) = r.header("location") else {
                return Err(self.bad(&format!("a redirect to nowhere (status {})", r.status)));
            };
            u = next_url(&u, to).map_err(|m| self.bad(&m))?;
            self.authz
                .check_object(&self.command, "http.get", &u.masked())
                .map_err(|m| io::Error::new(io::ErrorKind::PermissionDenied, m))?;
        }
        Err(self.bad(&format!("more than {HOPS} redirects")))
    }

    fn get(&self, extra: &[(String, String)]) -> io::Result<Response> {
        let mut last = None;
        for n in 0..TRIES {
            if n > 0 {
                std::thread::sleep(Duration::from_millis(200 << n));
            }
            if self.cancel.load(Ordering::Relaxed) {
                return Err(self.told(&io::ErrorKind::Interrupted.into()));
            }
            match self.follow(extra) {
                Ok(r) if r.status >= 500 || r.status == 429 => {
                    last = Some(self.bad(&why(r.status)));
                }
                Ok(r) => return Ok(r),
                Err(e) if retryable(&e) => last = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(last.unwrap_or_else(|| self.bad("failed")))
    }
}

struct Reader {
    web: Arc<Web>,
    body: Body,
    at: u64,
    /// What says that it is still the same file (`ETag`, else `Last-Modified`).
    same: Option<String>,
    resumed: u32,
}

impl Reader {
    fn open(web: Arc<Web>) -> io::Result<Reader> {
        let r = web.get(&[])?;
        if !(200..300).contains(&r.status) || r.status == 206 {
            return Err(web.bad(&why(r.status)));
        }
        let etag = r.header("etag").filter(|e| !e.starts_with("W/"));
        let same = etag
            .or_else(|| r.header("last-modified"))
            .map(str::to_string);
        Ok(Reader {
            body: r.body,
            web,
            at: 0,
            same,
            resumed: 0,
        })
    }

    /// Goes on after a lost connection.
    fn resume(&mut self, e: &io::Error) -> io::Result<()> {
        let lost = |m: &str| {
            let e = self.web.told(e);
            io::Error::new(e.kind(), format!("{e} after {} bytes{m}", self.at))
        };
        let Some(same) = &self.same else {
            return Err(lost(
                "; the server does not say whether it is still the same file, so it is not taken up again",
            ));
        };
        if self.resumed >= RESUMES || !retryable(e) {
            return Err(lost(""));
        }
        let r = self.web.get(&[
            ("range".to_string(), format!("bytes={}-", self.at)),
            ("if-range".to_string(), same.clone()),
        ])?;
        let here = format!("bytes {}-", self.at);
        match r.status {
            206 if r
                .header("content-range")
                .is_some_and(|c| c.to_ascii_lowercase().starts_with(&here)) => {}
            200 => {
                return Err(lost(
                    "; the file changed, or the server cannot send the rest of it",
                ));
            }
            s => return Err(lost(&format!("; then: {}", why(s)))),
        }
        self.body = r.body;
        self.resumed += 1;
        Ok(())
    }
}

impl Read for Reader {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.body.read(b) {
                Ok(n) => {
                    self.at += n as u64;
                    return Ok(n);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => self.resume(&e)?,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirects() {
        let u = |s: &str| Url::parse(s).unwrap();
        let from = u("https://h/a?token=x");
        assert_eq!(next_url(&from, "/b").unwrap(), u("https://h/b"));
        assert_eq!(next_url(&from, "https://o/").unwrap(), u("https://o/"));
        let m = next_url(&from, "http://h/b?sig=y").unwrap_err();
        assert!(m.contains("from https to http://h/b?…: refused"), "{m}");
        assert!(
            next_url(&from, "https://u:p@h/")
                .unwrap_err()
                .contains("login")
        );
        assert!(next_url(&from, "file:///etc/passwd").is_err());
        assert!(next_url(&u("http://h/"), "https://h/").is_ok());
        assert_eq!(
            request_target("/a b\u{e9}\r\n?x=%20"),
            "/a%20b%C3%A9%0D%0A?x=%20"
        );
    }
}
