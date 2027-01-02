//! The URLs `curl` accepts in 0.1: `http://` and `https://`, a host (a name, an IPv4
//! address or `[IPv6]`), an optional port, a path with its query. A URL without a scheme is
//! http (curl's guess for a bare host); the fragment is dropped, as curl does.

/// A parsed URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub https: bool,
    /// As written, without brackets for IPv6.
    pub host: String,
    pub port: u16,
    /// The request target: the path (at least `/`) and `?query`.
    pub target: String,
    /// `user[:password]` written before `@` (refused unless inline secrets are allowed).
    pub userinfo: Option<String>,
}

/// curl's exit status and message for a URL it cannot use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlError {
    pub code: u8,
    pub message: String,
}

fn rejected(why: &str) -> UrlError {
    UrlError {
        code: 3,
        message: format!("URL rejected: {why}"),
    }
}

impl Url {
    pub fn parse(s: &str) -> Result<Url, UrlError> {
        let (scheme, rest) = match s.find("://") {
            Some(i) => (&s[..i], &s[i + 3..]),
            None => ("http", s),
        };
        let https = match scheme.to_ascii_lowercase().as_str() {
            "http" => false,
            "https" => true,
            other => {
                return Err(UrlError {
                    code: 1,
                    message: format!("Protocol \"{other}\" not supported in gvnix 0.1"),
                });
            }
        };
        if s.bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
        {
            return Err(rejected("Malformed input to a URL function"));
        }
        let rest = rest.split('#').next().unwrap_or("");
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, target) = rest.split_at(end);
        let (userinfo, hostport) = match authority.rfind('@') {
            Some(i) => (Some(authority[..i].to_string()), &authority[i + 1..]),
            None => (None, authority),
        };
        let (host, port) = if let Some(h) = hostport.strip_prefix('[') {
            let close = h.find(']').ok_or_else(|| rejected("Bad IPv6 address"))?;
            let host = &h[..close];
            host.parse::<std::net::Ipv6Addr>()
                .map_err(|_| rejected("Bad IPv6 address"))?;
            (host, h[close + 1..].strip_prefix(':'))
        } else {
            match hostport.rsplit_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (hostport, None),
            }
        };
        if host.is_empty() {
            return Err(rejected("No host part in the URL"));
        }
        let port = match port {
            None | Some("") => {
                if https {
                    443
                } else {
                    80
                }
            }
            Some(p) => p.parse::<u16>().ok().filter(|&n| n > 0).ok_or_else(|| {
                rejected("Port number was not a decimal number between 0 and 65535")
            })?,
        };
        let target = match target.strip_prefix('?') {
            Some(q) => format!("/?{q}"),
            None if target.is_empty() => "/".to_string(),
            None => target.to_string(),
        };
        Ok(Url {
            https,
            host: host.to_string(),
            port,
            target,
            userinfo,
        })
    }

    /// The `Host:` header: the port only when it is not the scheme's.
    pub fn host_header(&self) -> String {
        let h = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == if self.https { 443 } else { 80 } {
            h
        } else {
            format!("{h}:{}", self.port)
        }
    }

    /// The URL as curl reports it (`%{url_effective}`), without credentials.
    pub fn display(&self) -> String {
        format!(
            "{}://{}{}",
            if self.https { "https" } else { "http" },
            self.host_header(),
            self.target
        )
    }

    /// The URL as messages, the audit log and the column `source` have it: without a login and
    /// without its query, which may hold a key (`?X-Amz-Signature=…`).
    pub fn masked(&self) -> String {
        let shown = self.display();
        match shown.split_once('?') {
            Some((path, _)) => format!("{path}?…"),
            None => shown,
        }
    }

    /// Whether the host is this computer.
    pub fn is_here(&self) -> bool {
        match self.host.parse::<std::net::IpAddr>() {
            Ok(ip) => ip.is_loopback(),
            Err(_) => self.host.eq_ignore_ascii_case("localhost"),
        }
    }

    /// `-G`: `data` appended to the query.
    pub fn with_query(&self, data: &str) -> Url {
        let mut u = self.clone();
        u.target
            .push(if u.target.contains('?') { '&' } else { '?' });
        u.target.push_str(data);
        u
    }

    /// A redirect's `Location`, absolute or relative to this URL.
    pub fn join(&self, loc: &str) -> Result<Url, UrlError> {
        if loc.contains("://") {
            return Url::parse(loc);
        }
        let mut u = self.clone();
        u.userinfo = None;
        if let Some(rest) = loc.strip_prefix("//") {
            let scheme = if self.https { "https" } else { "http" };
            return Url::parse(&format!("{scheme}://{rest}"));
        }
        let loc = loc.split('#').next().unwrap_or("");
        u.target = if loc.starts_with('/') {
            loc.to_string()
        } else if let Some(q) = loc.strip_prefix('?') {
            let path = self.target.split('?').next().unwrap_or("/");
            format!("{path}?{q}")
        } else {
            let path = self.target.split('?').next().unwrap_or("/");
            let dir = &path[..=path.rfind('/').unwrap_or(0)];
            format!("{dir}{loc}")
        };
        Ok(u)
    }

    /// `-O`: the last path segment; `None` when there is none (curl: `Remote file name has no
    /// length`).
    pub fn remote_name(&self) -> Option<&str> {
        let path = self.target.split('?').next().unwrap_or("");
        path.rsplit('/').next().filter(|s| !s.is_empty())
    }
}

/// Where a redirect goes; never from https to http.
pub fn next_url(from: &Url, location: &str) -> Result<Url, String> {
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
pub fn request_target(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            0x21..=0x7e => o.push(char::from(b)),
            b => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts() {
        let u = Url::parse("https://api.example:8443/v1/x?q=1#frag").unwrap();
        assert_eq!(
            (u.https, u.host.as_str(), u.port, u.target.as_str()),
            (true, "api.example", 8443, "/v1/x?q=1")
        );
        let u = Url::parse("example.org").unwrap();
        assert_eq!((u.https, u.port, u.target.as_str()), (false, 80, "/"));
        assert_eq!(u.display(), "http://example.org/");
        let u = Url::parse("http://[::1]:9/a").unwrap();
        assert_eq!(
            (u.host.as_str(), u.host_header()),
            ("::1", "[::1]:9".to_string())
        );
        let u = Url::parse("http://u:p@h/").unwrap();
        assert_eq!(u.userinfo.as_deref(), Some("u:p"));
        assert_eq!(u.display(), "http://h/");
        assert_eq!(Url::parse("http://h?x").unwrap().target, "/?x");
        let u = Url::parse("https://u:p@h/a?key=secret").unwrap();
        assert_eq!(u.masked(), "https://h/a?…");
        assert!(!u.is_here() && !Url::parse("http://127.evil.test/").unwrap().is_here());
        assert!(Url::parse("http://LocalHost:1/").unwrap().is_here());
        assert!(Url::parse("http://[::1]/").unwrap().is_here());
    }

    #[test]
    fn curls_rejections() {
        let e = Url::parse("http://exa mple/").unwrap_err();
        assert_eq!(
            (e.code, e.message.as_str()),
            (3, "URL rejected: Malformed input to a URL function")
        );
        let e = Url::parse("http://").unwrap_err();
        assert_eq!(
            (e.code, e.message.as_str()),
            (3, "URL rejected: No host part in the URL")
        );
        assert_eq!(Url::parse("ftp2://x/").unwrap_err().code, 1);
        assert_eq!(Url::parse("http://h:99999/").unwrap_err().code, 3);
    }

    #[test]
    fn redirects_resolve() {
        let u = Url::parse("http://h:8/a/b?q").unwrap();
        assert_eq!(u.join("/x").unwrap().display(), "http://h:8/x");
        assert_eq!(u.join("c").unwrap().display(), "http://h:8/a/c");
        assert_eq!(u.join("?z").unwrap().display(), "http://h:8/a/b?z");
        assert_eq!(u.join("https://o/").unwrap().display(), "https://o/");
        assert_eq!(u.join("//o/p").unwrap().display(), "http://o/p");
        assert_eq!(u.with_query("r=2").target, "/a/b?q&r=2");
        assert_eq!(u.remote_name(), Some("b"));
        assert_eq!(Url::parse("http://h/").unwrap().remote_name(), None);
    }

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
