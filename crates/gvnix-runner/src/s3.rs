//! s3 ports (02 §7.1, a preview in release 0.1): the runner opens them. Credentials come
//! from `@cred:NAME` (the stage's secrets chain, `secret.read` authorized, bound to the
//! endpoint's host); every connection is a `net.connect` of the stage, authorized and audited
//! per resolved address. An output is committed at a good end of the stream and aborted
//! otherwise (`OutputTarget::Committing`).

use gvnix_applet_api::{Authz, Committing, SecretOpts};
use gvnix_ports::S3Target;
use gvnix_s3::cred_fields;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::sync::Arc;
use std::time::Duration;

/// What opening an S3 port needs from its stage.
pub(crate) struct Stage<'a> {
    pub authz: &'a Arc<Authz>,
    pub env: &'a BTreeMap<OsString, OsString>,
    /// The stage's program name (audit: `<name> net.connect`, `<name> secret.read`).
    pub name: &'a str,
    pub secrets: &'a SecretOpts,
    /// The run's cancellation (SIGINT, a failed stage): an upload is aborted, not committed.
    pub cancel: &'a Arc<std::sync::atomic::AtomicBool>,
    /// The session's working directory (a relative `ca=` path).
    pub cwd: &'a std::path::Path,
}

/// Where a `ca=` path points: `~/` is `$HOME`, a relative path is under `cwd`.
pub(crate) fn ca_path(
    env: &BTreeMap<OsString, OsString>,
    cwd: &std::path::Path,
    p: &str,
) -> std::path::PathBuf {
    if let Some(rest) = p.strip_prefix("~/")
        && let Some(h) = gvnix_sys::user_home(&|k| env.get(&OsString::from(k)).cloned())
    {
        return std::path::PathBuf::from(h).join(rest);
    }
    gvnix_sys::absolutize(cwd, std::path::Path::new(p))
}

/// A connection or a read/write of one request (also how long a cancelled run waits for an
/// upload to be aborted).
pub(crate) const TIMEOUT: Duration = Duration::from_secs(30);

/// Connections for a network port: each one the stage's `net.connect` (authorized and
/// audited per resolved address), with [`TIMEOUT`] for the connect and for every read and
/// write (a silent server fails the stage instead of hanging it).
pub(crate) fn connector(st: &Stage<'_>, scheme: &'static str) -> gvnix_s3::Connector {
    let authz = st.authz.clone();
    let env = st.env.clone();
    let command = format!("{} net.connect", st.name);
    Arc::new(move |h: &str, port: u16| {
        let lookup_env = |k: &str| env.get(&OsString::from(k)).cloned();
        let s = gvnix_applet_api::net::connect(
            &authz,
            &lookup_env,
            &command,
            gvnix_applet_api::net::Dest {
                scheme,
                host: h,
                port,
                via_proxy: false,
            },
            Some(TIMEOUT),
        )?
        .stream;
        s.set_read_timeout(Some(TIMEOUT))?;
        s.set_write_timeout(Some(TIMEOUT))?;
        Ok(s)
    })
}

/// The bytes of a `ca=` file (authorized with the plan as `<scheme>.ca.read`).
pub(crate) fn read_ca(
    st: &Stage<'_>,
    uri: &str,
    ca: Option<&str>,
) -> Result<Option<Vec<u8>>, String> {
    let Some(p) = ca else { return Ok(None) };
    let path = ca_path(st.env, st.cwd, p);
    std::fs::read(&path).map(Some).map_err(|e| {
        format!(
            "{uri}: ca={}: {}",
            path.display(),
            gvnix_sys::error_text(&e)
        )
    })
}

/// The client for a target: endpoint, region, addressing style, credentials, connector.
pub(crate) fn client(st: &Stage<'_>, t: &S3Target) -> Result<gvnix_s3::Client, String> {
    let region = t.region.clone().unwrap_or_else(|| "us-east-1".to_string());
    let (endpoint, default_path_style) = match &t.endpoint {
        Some(e) => (gvnix_s3::Endpoint::parse(e)?, true),
        None => (
            gvnix_s3::Endpoint {
                https: true,
                host: format!("s3.{region}.amazonaws.com"),
                port: 443,
            },
            false,
        ),
    };
    // a bucket name with dots does not match the store's wildcard certificate
    let path_style =
        t.path_style.unwrap_or(default_path_style) || (endpoint.https && t.bucket.contains('.'));
    let Some(cred) = &t.cred else {
        return Err(format!(
            "{}: no credential (cred=NAME, or credential: \"@cred:NAME\" in the profile; \
             fields access_key_id, secret_access_key[, session_token])",
            t.uri()
        ));
    };
    let env = st.env.clone();
    let lookup_env = |k: &str| env.get(&OsString::from(k)).cloned();
    let host = endpoint.host.trim_start_matches('[').trim_end_matches(']');
    let secret = gvnix_applet_api::cred::lookup(
        st.authz,
        &lookup_env,
        st.secrets.profile.as_deref(),
        &format!("{} secret.read", st.name),
        &format!("@cred:{cred}"),
        Some(host),
    )
    .map_err(|e| format!("{}: {e}", t.uri()))?;
    let credentials = cred_fields(|f| secret.get(f).cloned(), &format!("@cred:{cred}"))
        .map_err(|m| format!("{}: {m}", t.uri()))?;
    let scheme = if endpoint.https { "https" } else { "http" };
    let connector = connector(st, scheme);
    let ca_pem = read_ca(st, &t.uri(), t.ca.as_deref())?;
    let mut cfg = gvnix_s3::Config::aws(&region, credentials, connector);
    cfg.ca_pem = ca_pem;
    cfg.endpoint = endpoint;
    cfg.path_style = path_style;
    Ok(gvnix_s3::Client::new(cfg))
}

/// An object being written, as an output the core commits or aborts.
struct Upload(gvnix_s3::ObjectWriter, Arc<std::sync::atomic::AtomicBool>);

impl io::Write for Upload {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Committing for Upload {
    fn commit(&mut self) -> io::Result<()> {
        // A cancelled run's stages end "normally" downstream of the one that was stopped
        // (a routing stage sees its input end): the object would be cut short, so it is
        // abandoned. Silent, as the interrupted command itself is.
        if self.1.load(std::sync::atomic::Ordering::Relaxed) {
            self.0.abort();
            return Ok(());
        }
        self.0.finish()
    }
    fn abort(&mut self) {
        self.0.abort();
    }
}

/// Starts writing the target object; nothing is visible before the commit.
pub(crate) fn writer(st: &Stage<'_>, t: &S3Target) -> Result<Box<dyn Committing>, String> {
    let c = client(st, t)?;
    Ok(Box::new(Upload(
        c.put(&t.bucket, &t.key, None),
        st.cancel.clone(),
    )))
}

/// Opens the target object for reading (the first request is made here, so a missing
/// object or a refused credential is reported before the stage starts).
pub(crate) fn reader(st: &Stage<'_>, t: &S3Target) -> Result<Box<dyn io::Read + Send>, String> {
    let c = client(st, t)?;
    let r = c.get(&t.bucket, &t.key).map_err(|e| e.to_string())?;
    Ok(Box::new(r))
}
