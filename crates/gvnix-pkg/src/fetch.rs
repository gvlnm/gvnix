//! Where packages come from: the files of a release at an address, or in a folder.

use crate::format::VERSION;
use gvnix_applet_api::RunCtx;
use gvnix_http::url::{Url, next_url, request_target};
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::Duration;

/// The release files of this gvnix's own tag: fixed addresses, no search.
pub const RELEASES: &str = "https://github.com/gvlnm/gvnix/releases/download/v{version}/";

const TIMEOUT: Duration = Duration::from_secs(30);
const HOPS: usize = 10;
const TRIES: u32 = 3;

#[derive(Clone, Debug)]
pub enum Source {
    Web(String),
    Folder(PathBuf),
}

impl Source {
    /// `https://…` or `http://…`, or a folder; `{version}` in it is this gvnix's version.
    pub fn parse(s: &str) -> Result<Source, String> {
        let s = s.replace("{version}", VERSION);
        if !s.contains("://") {
            if s.is_empty() {
                return Err("an empty address".into());
            }
            return Ok(Source::Folder(s.into()));
        }
        let u = Url::parse(&s).map_err(|e| format!("{s}: {}", e.message))?;
        if u.userinfo.is_some() || u.target.contains('?') {
            return Err(format!(
                "{}: an address without a login and without `?`",
                u.masked()
            ));
        }
        Ok(Source::Web(format!(
            "{}/",
            u.display().trim_end_matches('/')
        )))
    }

    /// The address of a file, for messages and the record.
    pub fn shown(&self, name: &str) -> String {
        match self {
            Source::Web(base) => format!("{base}{name}"),
            Source::Folder(d) => d.join(name).display().to_string(),
        }
    }

    /// The file `name`.
    pub fn open(&self, ctx: &RunCtx, name: &str) -> Result<Box<dyn Read>, String> {
        let shown = self.shown(name);
        let told = |e: io::Error| format!("{shown}: {}", gvnix_sys::error_text(&e));
        match self {
            Source::Folder(d) => Ok(Box::new(ctx.fs().open_read(&d.join(name)).map_err(told)?)),
            Source::Web(_) => get(ctx, &shown).map_err(told),
        }
    }

    /// The whole file, which may have at most `most` bytes.
    pub fn text(&self, ctx: &RunCtx, name: &str, most: u64) -> Result<Vec<u8>, String> {
        let shown = self.shown(name);
        let mut v = Vec::new();
        self.open(ctx, name)?
            .take(most + 1)
            .read_to_end(&mut v)
            .map_err(|e| format!("{shown}: {}", gvnix_sys::error_text(&e)))?;
        if v.len() as u64 > most {
            return Err(format!("{shown}: larger than {most} bytes"));
        }
        Ok(v)
    }
}

fn get(ctx: &RunCtx, address: &str) -> io::Result<Box<dyn Read>> {
    let mut last = io::Error::other("failed");
    for n in 0..TRIES {
        if n > 0 {
            std::thread::sleep(Duration::from_millis(200 << n));
        }
        if ctx.cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        match get_once(ctx, address) {
            Ok(r) => return Ok(r),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::PermissionDenied
                        | io::ErrorKind::NotFound
                        | io::ErrorKind::InvalidInput
                        | io::ErrorKind::Unsupported
                ) =>
            {
                return Err(e);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn get_once(ctx: &RunCtx, address: &str) -> io::Result<Box<dyn Read>> {
    let invalid = |m: String| io::Error::new(io::ErrorKind::InvalidInput, m);
    let mut u = Url::parse(address).map_err(|e| invalid(e.message))?;
    for _ in 0..=HOPS {
        let scheme = if u.https { "https" } else { "http" };
        let tcp = ctx
            .net_connect(scheme, &u.host, u.port, false, Some(TIMEOUT))?
            .stream;
        tcp.set_read_timeout(Some(TIMEOUT))?;
        tcp.set_write_timeout(Some(TIMEOUT))?;
        let s: Box<dyn gvnix_http::Stream> = if u.https {
            gvnix_http::tls_over(tcp, &u.host, gvnix_http::Trust::System)?
        } else {
            Box::new(tcp)
        };
        let headers = [
            ("host", u.host_header()),
            ("user-agent", "gvnix".to_string()),
            ("accept", "*/*".to_string()),
            ("accept-encoding", "identity".to_string()),
        ]
        .map(|(k, v)| (k.to_string(), v));
        let r = gvnix_http::exchange(s, "GET", &request_target(&u.target), &headers, &[])?;
        match r.status {
            200 => return Ok(Box::new(r.body)),
            301 | 302 | 303 | 307 | 308 => {
                let to = r
                    .header("location")
                    .ok_or_else(|| invalid("a redirect to nowhere".into()))?;
                u = next_url(&u, to).map_err(invalid)?;
            }
            404 | 410 => {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("not there (status {})", r.status),
                ));
            }
            n => return Err(io::Error::other(format!("no data (status {n})"))),
        }
    }
    Err(invalid(format!("more than {HOPS} redirects")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let web = |s: &str| match Source::parse(s) {
            Ok(Source::Web(b)) => b,
            o => panic!("{s}: {o:?}"),
        };
        assert_eq!(
            web(RELEASES),
            format!("https://github.com/gvlnm/gvnix/releases/download/v{VERSION}/")
        );
        assert_eq!(web("http://h:8/x"), "http://h:8/x/");
        assert!(matches!(Source::parse("/srv/p"), Ok(Source::Folder(_))));
        for bad in ["", "ftp://h/", "https://u:p@h/", "https://h/?a"] {
            assert!(Source::parse(bad).is_err(), "{bad}");
        }
    }
}
