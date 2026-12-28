//! The server: listening, access (token or password), the routes, `--set-password`.

use crate::catalog::{self, BUILTIN_UI, Catalog};
use crate::http::{self, Chunked, ReadError, Request, Stream};
use crate::run::{self, Limits, Sink};
use crate::snippets::{Group, Output, Snippet};
use crate::{Args, Env};
use crate::{remove, snaps};
use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;

// Messages to the terminal that never kill the server: stdout or stderr may be a pipe its
// reader has closed (`gvnix serve | head -1`), where println! would panic.
macro_rules! say {
    ($($t:tt)*) => {{
        let _ = writeln!(std::io::stdout(), $($t)*);
    }};
}
macro_rules! warn {
    ($($t:tt)*) => {{
        let _ = writeln!(std::io::stderr(), $($t)*);
    }};
}
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a password login lasts.
const SESSION: Duration = Duration::from_secs(12 * 3600);
/// Failed logins per client address in a minute before it must wait.
const MAX_FAILS: usize = 5;
/// Connections served at once.
const MAX_CONNECTIONS: usize = 32;
/// Commands running at once, for every page together: each may take a whole CPU (owner
/// 2026-12-12 saw 13 `du` walks side by side).
const MAX_RUNS: usize = 4;

enum Access {
    /// Loopback: the token printed at start.
    Token(String),
    /// Another address: logins with the password give session tokens.
    Password {
        hash: String,
        sessions: Mutex<HashMap<String, Instant>>,
        fails: Mutex<HashMap<IpAddr, Vec<Instant>>>,
    },
}

struct State<'a> {
    env: &'a Env<'a>,
    exe: PathBuf,
    access: Access,
    /// Loopback: the `Host` values accepted (DNS rebinding).
    hosts: Option<Vec<String>>,
    restrict: String,
    /// The same for a run that saves a snapshot.
    restrict_saving: String,
    /// The same for a run that makes a file index, and whether one is at work.
    restrict_indexing: String,
    indexing: Mutex<()>,
    limits: Limits,
    history: Option<PathBuf>,
    history_lock: Mutex<()>,
    /// Commands running now ([`MAX_RUNS`]).
    running: Arc<AtomicUsize>,
    /// Their cancel flags by run id (`POST /api/cancel`).
    runs: Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
    /// Files of results may be deleted: only for this computer's own page, and not with an
    /// administrator's rights.
    deleting: bool,
    protected: remove::Protected,
    seen: Mutex<remove::Seen>,
    tickets: Mutex<remove::Tickets>,
    /// The snippet of the last runs, and of the tickets for their files.
    from: Mutex<std::collections::VecDeque<(String, String)>>,
}

pub fn main(a: &Args, env: &Env) -> u8 {
    crate::log::set(crate::log::Level::from_u8(a.logs));
    if a.check {
        return check(env, a.run);
    }
    if a.set_password {
        return match set_password(env) {
            Ok(msg) => {
                say!("{msg}");
                0
            }
            Err(e) => {
                warn!("gvnix: serve: {e}");
                1
            }
        };
    }
    match serve(a, env) {
        Ok(()) => 0,
        Err(e) => {
            warn!("gvnix: serve: {e}");
            1
        }
    }
}

fn serve(a: &Args, env: &Env) -> Result<(), String> {
    if gvnix_sys::elevated() && !a.allow_root {
        if a.tray {
            return Err(
                "the page does not run as administrator, because it would then have an \
                 administrator's rights. Start gvnix as an ordinary user."
                    .into(),
            );
        }
        #[cfg(windows)]
        return Err(
            "refusing to run as administrator: the page would act with an administrator's \
                    rights; start it from an ordinary window, or give --allow-root"
                .into(),
        );
        #[cfg(not(windows))]
        return Err(
            "refusing to run as root: the page would act with root's rights; \
                    run it as your own user, or give --allow-root"
                .into(),
        );
    }
    let addr: SocketAddr = a
        .address
        .to_socket_addrs()
        .map_err(|e| format!("{}: {e}", a.address))?
        .next()
        .ok_or_else(|| format!("{}: no address", a.address))?;
    let loopback = addr.ip().is_loopback();
    if cfg!(windows) && !loopback {
        return Err(format!(
            "{addr}: on Windows the page is only for this computer for now (127.0.0.1)"
        ));
    }
    let access = if loopback && !a.require_password {
        Access::Token(crate::crypto::token())
    } else {
        let hash = env.config.password_hash.clone().ok_or(
            "this needs a password (an address other than loopback, or --require-password): \
             run `gvnix serve --set-password` first",
        )?;
        crate::crypto::check_hash_form(&hash)?;
        Access::Password {
            hash,
            sessions: Mutex::new(HashMap::new()),
            fails: Mutex::new(HashMap::new()),
        }
    };
    // off this computer HTTPS always (owner 2026-12-12): serve.tls, else a self-signed
    // certificate made once; plain HTTP only with --insecure-http
    let tls = match &env.config.tls {
        Some(t) => Some(tls_config(&t.cert, &t.key)?),
        None if (!loopback || a.https) && !a.insecure_http => {
            Some(self_signed_tls(env, addr.ip())?)
        }
        None => None,
    };
    let exe = std::env::current_exe().map_err(|e| format!("cannot find gvnix itself: {e}"))?;
    let mut listener = TcpListener::bind(addr);
    // nobody types the icon's address, so any port will do
    if a.tray && addr.port() == crate::DEFAULT_PORT && listener.is_err() {
        listener = TcpListener::bind(SocketAddr::new(addr.ip(), 0));
    }
    let listener = listener.map_err(|e| format!("{addr}: {e}"))?;
    #[cfg(windows)]
    gvnix_sys::keep_from_children(std::os::windows::io::AsRawSocket::as_raw_socket(&listener))
        .map_err(|e| format!("{addr}: {e}"))?;
    let bound = listener.local_addr().unwrap_or(addr);
    let port = bound.port();
    let hosts = loopback.then(|| {
        vec![
            format!("127.0.0.1:{port}"),
            format!("localhost:{port}"),
            format!("[::1]:{port}"),
        ]
    });
    let deleting = loopback && matches!(access, Access::Token(_)) && !gvnix_sys::elevated();
    let state = State {
        env,
        exe,
        access,
        hosts,
        restrict: run::restrict_policy(env.restrict.as_deref()),
        restrict_saving: run::merged(env.restrict.as_deref(), run::SNAPSHOT_POLICY),
        restrict_indexing: run::merged(env.restrict.as_deref(), run::INDEX_POLICY),
        indexing: Mutex::new(()),
        limits: Limits::default(),
        history: env
            .gvnix_home
            .as_ref()
            .map(|h| h.join("serve").join("history.jsonl")),
        history_lock: Mutex::new(()),
        running: Arc::new(AtomicUsize::new(0)),
        runs: Mutex::new(HashMap::new()),
        deleting,
        protected: remove::Protected::new(
            env.home.as_deref().map(Path::new),
            env.gvnix_home.as_deref(),
            &env.config.protected,
        )?,
        seen: Mutex::default(),
        tickets: Mutex::default(),
        from: Mutex::default(),
    };
    #[cfg(unix)]
    let mut signals = gvnix_sys::EndSignals::catch().map_err(|e| format!("signals: {e}"))?;
    let scheme = if tls.is_some() { "https" } else { "http" };
    match &state.access {
        // the token stays out of what the icon reads
        _ if a.tray => say!("ready {scheme}://{bound}/"),
        Access::Token(t) => {
            say!("gvnix serve: open {scheme}://127.0.0.1:{port}/#token={t}");
            say!("  (this address works only on this computer; the token is new each start)");
        }
        Access::Password { .. } => {
            say!("gvnix serve: listening on {scheme}://{bound}/ (sign in with the password)");
            if !loopback {
                say!(
                    "  one password for everyone: for a closed network you trust; across others use an SSH tunnel (ssh -t -L {d}:127.0.0.1:{d} HOST gvnix serve)",
                    d = crate::DEFAULT_PORT
                );
            }
            if tls.is_none() && !loopback {
                warn!(
                    "gvnix serve: WARNING: --insecure-http: the password and every result cross the network in clear"
                );
            }
        }
    }
    if !a.tray {
        say!("  every command runs read-only; Ctrl-C stops the server");
    }
    let _ = std::io::stdout().flush();
    let open = || {
        let host = if bound.ip().is_unspecified() {
            format!("127.0.0.1:{port}")
        } else {
            bound.to_string()
        };
        let secret = match &state.access {
            Access::Token(t) => Some(t.as_str()),
            Access::Password { .. } => None,
        };
        if let Err(e) = open_page(env, &format!("{scheme}://{host}/"), secret) {
            warn!("gvnix serve: --open: {e}; open the address above in your browser");
        }
    };
    if a.open {
        open();
    }
    let active = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        if a.tray {
            scope.spawn(|| {
                for line in std::io::stdin().lines().map_while(Result::ok) {
                    if line.trim() == "open" {
                        open();
                    }
                }
                stop_commands(&state);
                std::process::exit(0)
            });
        }
        #[cfg(unix)]
        scope.spawn(|| {
            if let Ok(sig) = signals.wait() {
                stop_commands(&state);
                gvnix_sys::end_by_signal(sig)
            }
        });
        for conn in listener.incoming() {
            let Ok(tcp) = conn else { continue };
            // or a command started for one page would keep the other pages' connections open
            #[cfg(windows)]
            if gvnix_sys::keep_from_children(run::peer_fd(&tcp)).is_err() {
                continue;
            }
            if active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                let mut tcp = tcp;
                let _ = http::error(&mut tcp, 503, "too many connections");
                continue;
            }
            active.fetch_add(1, Ordering::SeqCst);
            let (state, tls, active) = (&state, tls.clone(), &active);
            scope.spawn(move || {
                handle(state, tcp, tls);
                active.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    Ok(())
}

/// The server is about to end: stops the commands that run, for 2 seconds at most.
fn stop_commands(state: &State) {
    let t = Instant::now();
    // again and again: a page may start one more command meanwhile
    while state.running.load(Ordering::SeqCst) > 0 && t.elapsed() < Duration::from_secs(2) {
        for cancel in state
            .runs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values()
        {
            cancel.store(true, Ordering::SeqCst);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `--open`: starts the system's opener on the page. A token is a secret, and another user of
/// this computer can read an opener's arguments (`ps`), so the token goes into a redirect file
/// only its owner can read, `$GVNIX_HOME/serve/open.html` (0600), and the opener gets the file.
/// Not on Windows: other users cannot read arguments there, and `.html` files may belong to an
/// editor, so the browser gets the address.
fn open_page(env: &Env, url: &str, token: Option<&str>) -> Result<(), String> {
    let target = match token {
        None => url.to_string(),
        Some(t) if cfg!(windows) => format!("{url}#token={t}"),
        Some(t) => {
            let home = env
                .gvnix_home
                .as_ref()
                .ok_or("no $GVNIX_HOME or $HOME for the page's redirect file")?;
            let dir = home.join("serve");
            gvnix_sys::create_private_dirs(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let file = dir.join("open.html");
            let _ = std::fs::remove_file(&file);
            let full = format!("{url}#token={t}");
            let mut f = new_file(&file, 0o600).map_err(|e| format!("{}: {e}", file.display()))?;
            writeln!(
                f,
                "<!doctype html><meta charset=utf-8><title>gvnix serve</title>\
                 <script>location.replace({full:?})</script>\
                 <a href=\"{full}\">open the gvnix page</a>"
            )
            .map_err(|e| format!("{}: {e}", file.display()))?;
            file.to_string_lossy().into_owned()
        }
    };
    #[cfg(windows)]
    return gvnix_sys::open_for_user(&target).map_err(|e| e.to_string());
    #[cfg(not(windows))]
    start_opener(&target)
}

/// A new file; without a bit for others (`0o600`) only its owner can read it, from the start.
pub(crate) fn new_file(p: &Path, mode: u32) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, mode);
    let f = o.open(p)?;
    // Windows has no mode to create with; the file is still empty here
    if cfg!(windows) && mode & 0o077 == 0 {
        gvnix_sys::make_private(p)?;
    }
    Ok(f)
}

#[cfg(not(windows))]
fn start_opener(target: &str) -> Result<(), String> {
    let openers: &[&str] = if cfg!(target_os = "macos") {
        &["/usr/bin/open"]
    } else {
        &["xdg-open", "wslview"]
    };
    for o in openers {
        match std::process::Command::new(o)
            .arg(target)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{o}: {e}")),
        }
    }
    Err(format!("none of {} found", openers.join(", ")))
}

/// `$GVNIX_HOME/serve/tls/{cert,key}.pem`: made on the first start off this computer, made
/// again when it has expired (a year). Prints where it is and its fingerprint, which the
/// browser's warning page lets the user compare before accepting it.
fn self_signed_tls(env: &Env, ip: std::net::IpAddr) -> Result<Arc<rustls::ServerConfig>, String> {
    let home = env
        .gvnix_home
        .as_ref()
        .ok_or("no $GVNIX_HOME or $HOME to keep the certificate in")?;
    let dir = home.join("serve").join("tls");
    let (cert_p, key_p, exp_p) = (
        dir.join("cert.pem"),
        dir.join("key.pem"),
        dir.join("expires"),
    );
    let now = crate::crypto::now();
    let valid = std::fs::read_to_string(&exp_p)
        .ok()
        .and_then(|t| t.trim().parse::<u64>().ok())
        .is_some_and(|e| e > now + 86_400)
        && cert_p.exists()
        && key_p.exists();
    if !valid {
        gvnix_sys::create_private_dirs(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let host = hostname();
        let mut dns = vec!["localhost".to_string()];
        if !host.is_empty() && host != "localhost" {
            dns.insert(0, host.clone());
        }
        let mut ips: Vec<std::net::IpAddr> = vec![
            std::net::Ipv4Addr::LOCALHOST.into(),
            std::net::Ipv6Addr::LOCALHOST.into(),
        ];
        if !ip.is_unspecified() && !ip.is_loopback() {
            ips.insert(0, ip);
        }
        let not_after = now + 365 * 86_400;
        let (cert, key) = crate::crypto::self_signed(
            &format!("gvnix serve on {host}"),
            &dns,
            &ips,
            now - 3600,
            not_after,
        )?;
        let write = |p: &Path, text: &str, mode: u32| -> Result<(), String> {
            let tmp = p.with_extension("tmp");
            let _ = std::fs::remove_file(&tmp);
            let mut f = new_file(&tmp, mode).map_err(|e| format!("{}: {e}", tmp.display()))?;
            f.write_all(text.as_bytes())
                .and_then(|()| f.sync_all())
                .map_err(|e| format!("{}: {e}", tmp.display()))?;
            std::fs::rename(&tmp, p).map_err(|e| format!("{}: {e}", p.display()))
        };
        write(&key_p, &crate::crypto::pem("PRIVATE KEY", &key), 0o600)?;
        write(&cert_p, &crate::crypto::pem("CERTIFICATE", &cert), 0o644)?;
        write(&exp_p, &format!("{not_after}\n"), 0o644)?;
        say!(
            "gvnix serve: made a self-signed certificate (a year) in {}",
            dir.display()
        );
    }
    let cert_der = {
        use rustls::pki_types::CertificateDer;
        use rustls::pki_types::pem::PemObject as _;
        CertificateDer::from_pem_file(&cert_p).map_err(|e| format!("{}: {e}", cert_p.display()))?
    };
    say!(
        "  HTTPS with a self-signed certificate: the browser warns once; before you accept,\n  \
         check its SHA-256 fingerprint is {}",
        crate::crypto::fingerprint(cert_der.as_ref())
    );
    tls_config(&cert_p, &key_p)
}

fn tls_config(cert: &Path, key: &Path) -> Result<Arc<rustls::ServerConfig>, String> {
    use rustls::pki_types::pem::PemObject as _;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert)
        .map_err(|e| format!("{}: {e}", cert.display()))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{}: {e}", cert.display()))?;
    if certs.is_empty() {
        return Err(format!("{}: no certificate", cert.display()));
    }
    let key = PrivateKeyDer::from_pem_file(key).map_err(|e| format!("{}: {e}", key.display()))?;
    // ring, as gvnix-http (no cmake or Go to build); deprecated by rustls 0.23.48 for lacking
    // post-quantum key exchange (aws-lc-rs later, with curl's TLS)
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| format!("serve.tls: {e}"))?;
    Ok(Arc::new(cfg))
}

fn handle(state: &State, tcp: TcpStream, tls: Option<Arc<rustls::ServerConfig>>) {
    let peer = tcp.peer_addr().map(|a| a.ip()).ok();
    let fd = run::peer_fd(&tcp);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(60)));
    let mut stream: Box<dyn Stream> = match tls {
        Some(cfg) => match rustls::ServerConnection::new(cfg) {
            Ok(c) => Box::new(rustls::StreamOwned::new(c, tcp)),
            Err(_) => return,
        },
        None => Box::new(tcp),
    };
    let s: &mut dyn Stream = &mut *stream;
    let req = match http::read_request(s) {
        Ok(r) => r,
        Err(ReadError::Closed) => return,
        Err(ReadError::Bad(code, msg)) => {
            let _ = http::error(s, code, msg);
            return;
        }
    };
    let _ = route(state, s, &req, peer, fd);
}

fn route(
    state: &State,
    s: &mut dyn Stream,
    req: &Request,
    peer: Option<IpAddr>,
    fd: run::PeerFd,
) -> std::io::Result<()> {
    crate::log!(
        Debug,
        "{} {} {}",
        peer.map_or("?".to_string(), |p| p.to_string()),
        req.method,
        req.path
    );
    // DNS rebinding: on loopback only the names of this computer
    if let Some(hosts) = &state.hosts {
        let ok = req
            .header("host")
            .is_some_and(|h| hosts.iter().any(|x| x.eq_ignore_ascii_case(h)));
        if !ok {
            return http::error(
                s,
                421,
                "this server answers only to 127.0.0.1, localhost and [::1]",
            );
        }
    }
    // a request from a page of another site is refused (no CORS)
    if let (Some(o), Some(h)) = (req.header("origin"), req.header("host")) {
        let same = o
            .split_once("://")
            .is_some_and(|(_, rest)| rest.eq_ignore_ascii_case(h));
        if !same {
            return http::error(s, 403, "a request from another site");
        }
    }
    let m = req.method.as_str();
    let p = req.path.as_str();
    if !p.starts_with("/api/") {
        return if m == "GET" || m == "HEAD" {
            page(s, p)
        } else {
            http::error(s, 405, "method not allowed")
        };
    }
    match (m, p) {
        ("GET", "/api/info") => http::json(
            s,
            200,
            &serde_json::json!({"mode": match state.access {
                Access::Token(_) => "token", Access::Password{..} => "password"}}),
        ),
        ("POST", "/api/login") => login(state, s, req, peer),
        _ => {
            if !authorized(state, req) {
                return http::error(s, 401, "sign in first");
            }
            match (m, p) {
                ("POST", "/api/logout") => {
                    if let (Access::Password { sessions, .. }, Some(t)) =
                        (&state.access, bearer(req))
                    {
                        sessions.lock().unwrap().remove(t);
                    }
                    http::json(s, 200, &serde_json::json!({}))
                }
                ("GET", "/api/whoami") => http::json(
                    s,
                    200,
                    &serde_json::json!({
                        "user": gvnix_sys::euid()
                            .or_else(|| gvnix_sys::sys().process_ids().ok().map(|p| p.euid))
                            .and_then(|u| gvnix_sys::sys().passwd_by_uid(u))
                            .map(|p| p.name),
                        "host": hostname(),
                        "home": state.env.home,
                        "version": env!("CARGO_PKG_VERSION"),
                    }),
                ),
                ("GET", "/api/tree") => {
                    let c = Catalog::load(state.env.gvnix_home.as_deref(), state.env.applets);
                    let counts = state
                        .history
                        .as_deref()
                        .map(catalog::counts)
                        .unwrap_or_default();
                    http::json(s, 200, &c.tree(&counts))
                }
                ("GET", "/api/snippet") => {
                    let q = query(&req.query);
                    let key = q.get("key").cloned().unwrap_or_default();
                    let c = Catalog::load(state.env.gvnix_home.as_deref(), state.env.applets);
                    match c.get(&key) {
                        Some(e) => http::json(
                            s,
                            200,
                            &serde_json::json!({"key": key, "group": e.group,
                                "snippet": Snippet { help_for: e.snippet.help_applets(), ..e.snippet.clone() },
                                "argv": e.snippet.argv,
                                "fields": describe(state, &e.snippet
                                    .fill(&BTreeMap::new(), state.env.home.as_deref())
                                    .unwrap_or_else(|_| e.snippet.argv[..1].to_vec()))}),
                        ),
                        None => http::error(s, 404, "no such snippet"),
                    }
                }
                ("GET", "/api/describe") => {
                    let q = query(&req.query);
                    let a = q.get("applet").cloned().unwrap_or_default();
                    if state.env.applets.effect(&a).is_none() {
                        return http::error(s, 404, "no such applet");
                    }
                    // an applet that needs an operand to parse (grep PATTERN) gets a stand-in;
                    // the fields do not depend on it
                    let mut d = describe(state, std::slice::from_ref(&a));
                    if d.is_null() {
                        d = describe(state, &[a.clone(), "x".into()]);
                    }
                    http::json(s, 200, &d)
                }
                ("POST", "/api/run") => run_route(state, s, req, fd, peer),
                ("POST", "/api/check") => check_route(state, s, req),
                ("POST", "/api/cancel") => {
                    // Cancel: the run stops now, whatever the connection does
                    let id = serde_json::from_slice::<serde_json::Value>(&req.body)
                        .ok()
                        .and_then(|v| v["id"].as_str().map(str::to_string))
                        .unwrap_or_default();
                    let flag = state.runs.lock().ok().and_then(|m| m.get(&id).cloned());
                    let who = peer.map_or("?".to_string(), |p| p.to_string());
                    crate::log!(
                        Info,
                        "cancel {id} from {who}: {}",
                        if flag.is_some() {
                            "stopping it"
                        } else {
                            "no such run"
                        }
                    );
                    match flag {
                        Some(f) => {
                            f.store(true, Ordering::SeqCst);
                            http::json(s, 200, &serde_json::json!({"cancelled": true}))
                        }
                        None => http::error(s, 404, "no such run (it has ended)"),
                    }
                }
                ("GET", "/api/examples") => examples_route(state, s, req),
                ("POST", "/api/snippets") => save_snippet(state, s, req),
                ("DELETE", "/api/snippets") => delete_snippet(state, s, req),
                ("GET", "/api/snapshots") => http::json(
                    s,
                    200,
                    &serde_json::json!({"snapshots": snaps::listing(None, None)}),
                ),
                ("GET", "/api/indexes") => http::json(
                    s,
                    200,
                    &serde_json::json!({"indexes": crate::indexes::listing()}),
                ),
                ("GET", "/api/activity") => {
                    let c = Catalog::load(state.env.gvnix_home.as_deref(), state.env.applets);
                    let home = state.env.gvnix_home.as_deref();
                    http::json(s, 200, &crate::activity::listing(home, &c))
                }
                ("DELETE", "/api/indexes") => {
                    let q = query(&req.query);
                    let name = q.get("name").map_or("", String::as_str);
                    match crate::indexes::delete(name) {
                        Ok(()) => {
                            log_own(state, "index", name);
                            http::json(s, 200, &serde_json::json!({}))
                        }
                        Err((code, m)) => http::error(s, code, &m),
                    }
                }
                ("POST", "/api/snapshots") => snapshots_for(state, s, req),
                ("POST", "/api/snapshots/rename") => rename_snapshot(s, req),
                ("DELETE", "/api/snapshots") => delete_snapshot(state, s, req),
                ("POST", "/api/delete/check") => check_delete(state, s, req),
                ("POST", "/api/delete") => delete_files(state, s, req),
                _ => http::error(s, 404, "no such API"),
            }
        }
    }
}

fn bearer(req: &Request) -> Option<&str> {
    req.header("authorization")?
        .strip_prefix("Bearer ")
        .map(str::trim)
}

fn authorized(state: &State, req: &Request) -> bool {
    let Some(t) = bearer(req) else { return false };
    match &state.access {
        Access::Token(tok) => crate::crypto::same(t.as_bytes(), tok.as_bytes()),
        Access::Password { sessions, .. } => {
            let mut m = sessions.lock().unwrap();
            m.retain(|_, at| at.elapsed() < SESSION);
            m.keys()
                .any(|k| crate::crypto::same(k.as_bytes(), t.as_bytes()))
        }
    }
}

fn login(
    state: &State,
    s: &mut dyn Stream,
    req: &Request,
    peer: Option<IpAddr>,
) -> std::io::Result<()> {
    let Access::Password {
        hash,
        sessions,
        fails,
    } = &state.access
    else {
        return http::error(s, 400, "this server uses the token from its start-up line");
    };
    let ip = peer.unwrap_or(IpAddr::from([0, 0, 0, 0]));
    {
        let mut f = fails.lock().unwrap();
        let v = f.entry(ip).or_default();
        v.retain(|t| t.elapsed() < Duration::from_secs(60));
        if v.len() >= MAX_FAILS {
            crate::log!(Warn, "sign-in refused from {ip}: too many failed tries");
            return http::error(s, 429, "too many failed sign-ins: wait a minute");
        }
    }
    let pw = serde_json::from_slice::<serde_json::Value>(&req.body)
        .ok()
        .and_then(|v| {
            v.get("password")
                .and_then(|p| p.as_str())
                .map(str::to_string)
        })
        .unwrap_or_default();
    if !crate::crypto::verify_password(hash, &pw) {
        fails
            .lock()
            .unwrap()
            .entry(ip)
            .or_default()
            .push(Instant::now());
        crate::log!(Warn, "wrong password from {ip}");
        return http::error(s, 401, "wrong password");
    }
    let t = crate::crypto::token();
    sessions.lock().unwrap().insert(t.clone(), Instant::now());
    http::json(s, 200, &serde_json::json!({ "token": t }))
}

fn page(s: &mut dyn Stream, path: &str) -> std::io::Result<()> {
    let want = if path == "/" { "/index.html" } else { path };
    let file = BUILTIN_UI.iter().find(|(p, _)| *p == want).or_else(|| {
        // the page's own routes: everything without a file extension is the page
        (!want.rsplit('/').next().unwrap_or("").contains('.'))
            .then(|| BUILTIN_UI.iter().find(|(p, _)| *p == "/index.html"))
            .flatten()
    });
    match file {
        Some((p, bytes)) => http::respond(s, 200, content_type(p), &[], bytes),
        #[allow(clippy::const_is_empty)] // empty when ui/dist was not built
        None if BUILTIN_UI.is_empty() => http::respond(
            s,
            200,
            "text/plain; charset=utf-8",
            &[],
            b"gvnix serve: this build has no page (crates/gvnix-serve/ui/dist is empty); the API is at /api/",
        ),
        None => http::error(s, 404, "not found"),
    }
}

fn content_type(p: &str) -> &'static str {
    match p.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "json" => "application/json",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// `gvnix describe APPLET ARGS…` (the fields of this command and their docs), from a child
/// gvnix: it parses the arguments, so the fields are those this command reports.
fn describe(state: &State, argv: &[String]) -> serde_json::Value {
    std::process::Command::new(&state.exe)
        .arg("describe")
        .args(argv)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| serde_json::from_slice(&o.stdout).ok())
        .map(|d| mark_unknown_here(d, std::env::consts::OS))
        .unwrap_or(serde_json::Value::Null)
}

/// The page lists every field of a command; those that this system does not have say so first.
fn mark_unknown_here(mut d: serde_json::Value, os: &str) -> serde_json::Value {
    let system = match os {
        "macos" => "macOS",
        "windows" => "Windows",
        _ => "Linux",
    };
    let fields = d
        .pointer_mut("/schema/fields")
        .and_then(serde_json::Value::as_array_mut);
    for f in fields.into_iter().flatten() {
        let has = f["platforms"]
            .as_array()
            .is_none_or(|p| p.iter().any(|x| x == os));
        if !has {
            let doc = f["doc"].as_str().unwrap_or_default();
            f["doc"] = format!("(not on {system}) {doc}").into();
        }
    }
    d
}

struct ChunkSink<'a, 'b> {
    out: &'a mut Chunked<'b>,
    /// Where the files of the result are noted, when the page may delete some.
    files: Option<(&'a Mutex<remove::Seen>, String, remove::Lists)>,
}
impl Sink for ChunkSink<'_, '_> {
    fn send(&mut self, line: &str) -> bool {
        if let Some((seen, id, lists)) = &self.files {
            seen.lock().unwrap().event(id, *lists, line);
        }
        let mut b = Vec::with_capacity(line.len() + 1);
        b.extend_from_slice(line.as_bytes());
        b.push(b'\n');
        self.out.send(&b).is_ok()
    }
}

/// A snippet sent by the page (edited, not saved), split and checked.
fn checked_snippet(state: &State, v: &serde_json::Value) -> Result<Snippet, String> {
    let mut sn: Snippet =
        serde_json::from_value(v.clone()).map_err(|e| format!("not a snippet: {e}"))?;
    sn.prepare()?;
    sn.check(state.env.applets)?;
    Ok(sn)
}

/// `POST /api/check {snippet}`: the words the command splits into, or why it is refused.
fn check_route(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    let body: serde_json::Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(_) => return http::error(s, 400, "the body is not JSON"),
    };
    match checked_snippet(state, &body["snippet"]) {
        Ok(sn) => http::json(s, 200, &serde_json::json!({"argv": sn.argv})),
        Err(msg) => http::error(s, 400, &msg),
    }
}

/// `GET /api/examples?applet=NAME`: `gvnix NAME --examples`, from a child gvnix.
fn examples_route(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    let a = query(&req.query).get("applet").cloned().unwrap_or_default();
    if state.env.applets.effect(&a).is_none() {
        return http::error(s, 404, "no such applet");
    }
    let out = std::process::Command::new(&state.exe)
        .args([a.as_str(), "--examples"])
        .env("GVNIX_NO_COLORS", "1")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    match out {
        Ok(o) if o.status.success() => http::json(
            s,
            200,
            &serde_json::json!({"applet": a, "text": String::from_utf8_lossy(&o.stdout)}),
        ),
        _ => http::error(s, 500, &format!("{a} --examples failed")),
    }
}

/// The command a request names (a snippet with values, or words): its key for the run counts,
/// its words, and how to show it. `any_snapshot`: a snippet that compares may lack the name of
/// its snapshot (it is about to be saved, or chosen).
fn command_of(
    state: &State,
    body: &serde_json::Value,
    any_snapshot: bool,
) -> Result<(String, Vec<String>, Output), (u16, String)> {
    let mut values: BTreeMap<String, serde_json::Value> = body
        .get("values")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    Ok(if let Some(sn) = body.get("snippet") {
        // a snippet changed in the page and not saved: the same checks as a saved one
        let sn = match checked_snippet(state, sn) {
            Ok(sn) => sn,
            Err(msg) => return Err((400, msg)),
        };
        blank_snapshots(&sn, &mut values, any_snapshot);
        match sn.fill(&values, state.env.home.as_deref()) {
            Ok(argv) => ("edited".to_string(), argv, sn.output),
            Err(msg) => return Err((400, msg)),
        }
    } else if let Some(key) = body.get("key").and_then(|k| k.as_str()) {
        let c = Catalog::load(state.env.gvnix_home.as_deref(), state.env.applets);
        let Some(e) = c.get(key) else {
            return Err((404, "no such snippet".into()));
        };
        blank_snapshots(&e.snippet, &mut values, any_snapshot);
        match e.snippet.fill(&values, state.env.home.as_deref()) {
            Ok(argv) => (key.to_string(), argv, e.snippet.output),
            Err(msg) => return Err((400, msg)),
        }
    } else if let Some(a) = body.get("argv").and_then(|a| a.as_array()) {
        // the free command box: one applet and its words, no shell, read-only
        let argv: Vec<String> = a
            .iter()
            .filter_map(|w| w.as_str().map(str::to_string))
            .collect();
        if argv.len() != a.len() || argv.is_empty() {
            return Err((400, "argv must be a list of words".into()));
        }
        match state.env.applets.effect(&argv[0]) {
            None => return Err((400, format!("{:?} is not a gvnix applet", argv[0]))),
            Some(true) if argv[0] == "updatedb" => {
                return Err((
                    400,
                    "use File indexes, on the left, to make an index".into(),
                ));
            }
            Some(true) => {
                return Err((
                    400,
                    format!(
                        "{} changes things: the playground runs read-only commands",
                        argv[0]
                    ),
                ));
            }
            Some(false) => {}
        }
        let output = match body.get("output").and_then(|o| o.as_str()) {
            Some("text") => Output::Text,
            _ => Output::Rows,
        };
        ("free".to_string(), argv, output)
    } else {
        return Err((400, "give a snippet key or an argv".into()));
    })
}

fn blank_snapshots(
    sn: &Snippet,
    values: &mut BTreeMap<String, serde_json::Value>,
    any_snapshot: bool,
) {
    for p in sn.params.iter().filter(|_| any_snapshot) {
        if p.ty == crate::snippets::ParamType::Snapshot {
            values.insert(p.name.clone(), "any".into());
        }
    }
}

fn no_snapshots(applet: &str) -> String {
    format!("this {applet} command's rows cannot be kept as a snapshot")
}

/// The fields of a run's rows; `None` of them known: null.
fn fields_of(state: &State, argv: &[String]) -> serde_json::Value {
    if argv[0] == "snapshot" {
        let applet = argv
            .last()
            .and_then(|id| id.split(':').nth(1)?.split('/').next())
            .unwrap_or_default();
        let d = describe(state, &[applet.to_string()]);
        return if argv[1] == "diff" {
            snaps::with_diff_fields(d)
        } else {
            d
        };
    }
    let d = describe(state, argv);
    if argv
        .iter()
        .any(|a| a.starts_with("--diff=") || a == "--diff")
    {
        snaps::with_diff_fields(d)
    } else {
        d
    }
}

/// `{"stored": ID}` shows a snapshot's rows, `{"stored": ID, "older": ID}` what changed from
/// one to the other: the command for it. Only snapshots of the list, never a path.
fn stored_command(body: &serde_json::Value) -> Result<Option<Vec<String>>, String> {
    let Some(id) = body.get("stored").and_then(|v| v.as_str()) else {
        return Ok(None);
    };
    let get = |id: &str| snaps::find(id).ok_or_else(|| format!("no snapshot {id}"));
    let new = get(id)?;
    let Some(older) = body.get("older").and_then(|v| v.as_str()) else {
        return Ok(Some(
            ["snapshot", "rows", "--", id].map(String::from).to_vec(),
        ));
    };
    let old = get(older)?;
    if old.applet != new.applet {
        return Err(format!(
            "{} and {} are different kinds of snapshots",
            older, id
        ));
    }
    let m = gvnix_runner::snapshot::read_meta_only(&new.path)?;
    Ok(Some(snaps::compare_stored(
        &new.applet,
        m.schema_applet(),
        older,
        id,
    )))
}

/// `POST /api/snapshots` with a command as for a run: whether its rows can be kept, and the
/// snapshots of that command (`same`) and of the others of its applet, newest first.
fn snapshots_for(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    let body: serde_json::Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(_) => return http::error(s, 400, "the body is not JSON"),
    };
    let argv = match command_of(state, &body, true) {
        Ok((_, argv, _)) => argv,
        Err((code, msg)) => return http::error(s, code, &msg),
    };
    let base = snaps::base(&argv);
    if snaps::Shape::of(&describe(state, &base)).is_none() {
        return http::json(s, 200, &serde_json::json!({"can": false, "snapshots": []}));
    }
    http::json(
        s,
        200,
        &serde_json::json!({"can": true, "applet": argv[0],
            "command": crate::snippets::join_command(&base),
            "snapshots": snaps::listing(Some(&argv[0]), Some(&argv))}),
    )
}

/// One of the user's own snapshots by its id, or why not.
fn own_snapshot(id: &str) -> Result<snaps::Item, (u16, &'static str)> {
    match snaps::find(id) {
        Some(i) if i.own => Ok(i),
        Some(_) => Err((403, "only your own snapshots can be changed here")),
        None => Err((404, "no such snapshot")),
    }
}

/// `POST /api/snapshots/rename {id, name}`.
fn rename_snapshot(s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let item = match own_snapshot(body["id"].as_str().unwrap_or_default()) {
        Ok(i) => i,
        Err((code, m)) => return http::error(s, code, m),
    };
    let name = match snaps::clean_name(body["name"].as_str().unwrap_or_default()) {
        Ok(n) => n,
        Err(m) => return http::error(s, 400, &m),
    };
    let to = item.path.with_file_name(format!("{name}.sqlite"));
    if to.exists() {
        return http::error(s, 409, &format!("a snapshot named {name} exists"));
    }
    match std::fs::rename(&item.path, &to) {
        Ok(()) => http::json(
            s,
            200,
            &serde_json::json!({"id": format!("u:{}/{name}", item.applet)}),
        ),
        Err(e) => http::error(s, 500, &format!("{}: {e}", item.path.display())),
    }
}

/// `DELETE /api/snapshots?id=u:du/before`.
fn delete_snapshot(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    let q = query(&req.query);
    match own_snapshot(q.get("id").map_or("", String::as_str)) {
        Ok(i) => match std::fs::remove_file(&i.path) {
            Ok(()) => {
                log_own(state, "snapshot", i.id.trim_start_matches("u:"));
                http::json(s, 200, &serde_json::json!({}))
            }
            Err(e) => http::error(s, 500, &format!("{}: {e}", i.path.display())),
        },
        Err((code, m)) => http::error(s, code, m),
    }
}

/// Notes that something the page itself keeps was deleted on it.
fn log_own(state: &State, what: &str, name: &str) {
    crate::activity::Deletions::open(state.env.gvnix_home.as_deref())
        .add(serde_json::json!({"how": "permanent", "what": what, "path": name, "error": null}));
}

impl State<'_> {
    fn note(&self, id: &str, key: &str) {
        let mut v = self.from.lock().unwrap();
        v.push_back((id.to_string(), key.to_string()));
        while v.len() > 100 {
            v.pop_front();
        }
    }

    fn made_by(&self, id: &str) -> Option<String> {
        let v = self.from.lock().unwrap();
        v.iter().find(|(i, _)| i == id).map(|(_, k)| k.clone())
    }
}

fn not_here(s: &mut dyn Stream) -> std::io::Result<()> {
    http::error(
        s,
        403,
        "files are deleted only from the page on this computer, without administrator rights",
    )
}

/// Commands and paths of rows start here.
fn start_dir(state: &State) -> PathBuf {
    state
        .env
        .home
        .as_deref()
        .map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// `POST /api/delete/check {run, paths}`: what would be deleted, and a ticket for it.
fn check_delete(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    #[derive(serde::Deserialize)]
    struct Body {
        run: String,
        paths: Vec<String>,
    }
    if !state.deleting {
        return not_here(s);
    }
    let Ok(b) = serde_json::from_slice::<Body>(&req.body) else {
        return http::error(s, 400, "give a run and a list of paths");
    };
    let asked = remove::asked(&state.seen.lock().unwrap(), &b.run, b.paths);
    let r = asked.map(|a| remove::check(a, &start_dir(state), &state.protected, &state.tickets));
    match r {
        Ok(v) => {
            if let (Some(t), Some(k)) = (v["ticket"].as_str(), state.made_by(&b.run)) {
                state.note(t, &k);
            }
            http::json(s, 200, &v)
        }
        Err(m) => http::error(s, 400, &m),
    }
}

/// `POST /api/delete {ticket, how: "trash" | "permanent"}`.
fn delete_files(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    if !state.deleting {
        return not_here(s);
    }
    let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    // no default here: a request that does not say it deletes nothing
    let how = body["how"].as_str().unwrap_or_default();
    let for_good = match how {
        "trash" => false,
        "permanent" => true,
        _ => return http::error(s, 400, "how: trash or permanent"),
    };
    let ticket = body["ticket"].as_str().unwrap_or_default();
    let Some(files) = remove::redeem(&mut state.tickets.lock().unwrap(), ticket) else {
        return http::error(
            s,
            409,
            "this list is too old, or used already: select again",
        );
    };
    // a line for each file as soon as it is gone, should this server stop before the last
    let mut log = crate::activity::Deletions::open(state.env.gvnix_home.as_deref());
    let key = state.made_by(ticket);
    let mut out = Vec::new();
    for f in files {
        let d = f.delete(for_good, state.env.may_delete);
        let real = d.real.to_string_lossy(); // lint: allow(lossy) shown and logged
        log.add(
            serde_json::json!({"how": how, "what": "file", "path": real, "size": d.size,
            "error": d.error, "key": key}),
        );
        out.push(serde_json::json!({"path": d.path, "size": d.size, "error": d.error}));
    }
    crate::log!(Info, "delete ({how}): {} files", out.len());
    http::json(s, 200, &serde_json::json!({"files": out}))
}

fn run_route(
    state: &State,
    s: &mut dyn Stream,
    req: &Request,
    fd: run::PeerFd,
    peer: Option<IpAddr>,
) -> std::io::Result<()> {
    let who = peer.map_or("?".to_string(), |p| p.to_string());
    let body: serde_json::Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(_) => return http::error(s, 400, "the body is not JSON"),
    };
    let stored = match stored_command(&body) {
        Ok(c) => c,
        Err(msg) => return http::error(s, 400, &msg),
    };
    let save = body.get("save").and_then(|n| n.as_str());
    let compare = body.get("compare").and_then(|n| n.as_str());
    let making = match body.get("index") {
        Some(v) => match crate::indexes::Make::of(v, state.env.home.as_deref()) {
            Ok(m) => Some(m),
            Err((code, msg)) => return http::error(s, code, &msg),
        },
        None => None,
    };
    // one at a time: each reads a disk from end to end
    let _alone = match making.as_ref().map(|_| state.indexing.try_lock()) {
        Some(Err(std::sync::TryLockError::WouldBlock)) => {
            return http::error(
                s,
                409,
                "an index is being made already: wait for it, or cancel it",
            );
        }
        l => l,
    };
    let (key, mut argv, mut output) = match stored.or(making.as_ref().map(|m| m.argv.clone())) {
        Some(argv) if making.is_some() => ("indexes".to_string(), argv, Output::Rows),
        Some(argv) => ("snapshots".to_string(), argv, Output::Rows),
        None => match command_of(state, &body, save.is_some() || compare.is_some()) {
            Ok(c) => c,
            Err((code, msg)) => return http::error(s, code, &msg),
        },
    };
    let mut policy = &state.restrict;
    let mut limits = state.limits.clone();
    if making.is_some() {
        policy = &state.restrict_indexing;
        limits.timeout = run::INDEX_TIME;
    }
    let mut saving = None;
    let mut fields = None;
    if making.is_none() && (save.is_some() || compare.is_some()) {
        let d = describe(state, &snaps::base(&argv));
        let Some(shape) = snaps::Shape::of(&d) else {
            return http::error(s, 400, &no_snapshots(&argv[0]));
        };
        output = Output::Rows;
        if let Some(name) = save {
            let name = match snaps::clean_name(name) {
                Ok(n) => n,
                Err(m) => return http::error(s, 400, &m),
            };
            let replace = body["replace"].as_bool().unwrap_or(false);
            if !replace && snaps::user_file(&argv[0], &name).is_some_and(|f| f.exists()) {
                return http::error(s, 409, &format!("a snapshot named {name} exists"));
            }
            argv = snaps::save_command(&argv, &shape, &format!("u:{name}"), replace);
            policy = &state.restrict_saving;
            saving = Some(name);
        } else if let Some(name) = compare {
            if let Err(m) = gvnix_runner::snapshot::parse_ref(name) {
                return http::error(s, 400, &m);
            }
            argv = snaps::compare_command(&argv, &shape, name);
            fields = Some(snaps::with_diff_fields(d));
        }
    }
    let cwd = state
        .env
        .home
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let Some(slot) = run::Slot::take(&state.running, MAX_RUNS) else {
        crate::log!(
            Warn,
            "run refused from {who}: {MAX_RUNS} commands running already"
        );
        return http::error(
            s,
            429,
            &format!(
                "{MAX_RUNS} commands are running already: wait for one to finish, or cancel one"
            ),
        );
    };
    let id = crate::crypto::token()[..16].to_string();
    let lists = remove::Lists::of(&argv).filter(|_| state.deleting && output == Output::Rows);
    let ctl = run::RunCtl {
        deletable: lists.map(|_| state.protected.folders()),
        slot: Some(slot),
        id: id.clone(),
        peer_fd: Some(fd),
        cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    if let Ok(mut m) = state.runs.lock() {
        m.insert(ctl.id.clone(), ctl.cancel.clone());
    }
    struct Unlist<'a>(
        &'a Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
        String,
    );
    impl Drop for Unlist<'_> {
        fn drop(&mut self) {
            if let Ok(mut m) = self.0.lock() {
                m.remove(&self.1);
            }
        }
    }
    let _unlist = Unlist(&state.runs, ctl.id.clone());
    crate::log!(
        Info,
        "run {} from {who} started: gvnix {}",
        ctl.id,
        crate::snippets::join_command(&argv)
    );
    let mut c = Chunked::start(s, "application/x-ndjson")?;
    if lists.is_some() {
        state.note(&id, &key);
    }
    let files = lists.map(|l| (&state.seen, id.clone(), l));
    let fields = fields.unwrap_or_else(|| fields_of(state, &argv));
    let t_run = Instant::now();
    let outcome = run::run(
        &state.exe,
        &argv,
        output,
        &fields,
        &cwd,
        policy,
        &limits,
        &mut ChunkSink { out: &mut c, files },
        ctl,
    );
    let _ = c.finish();
    if let Some(m) = making {
        m.ended(outcome.how == "done" && outcome.code == Some(0));
    }
    if let Some(name) = saving.filter(|_| outcome.how != "done") {
        snaps::sweep(&argv[0], &name);
    }
    crate::log!(
        Info,
        "run {} ended: {}, exit {}, {} rows, {} ms",
        id,
        outcome.how,
        outcome.code.map_or("-".to_string(), |c| c.to_string()),
        outcome.rows,
        t_run.elapsed().as_millis()
    );
    // the run counts behind "Frequently used" (no parameter values are kept)
    if let Some(h) = &state.history {
        let _g = state.history_lock.lock();
        if let Some(d) = h.parent() {
            let _ = gvnix_sys::create_private_dirs(d);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(h)
        {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let _ = writeln!(
                f,
                "{}",
                serde_json::json!({"key": key, "applet": argv[0], "time": now,
                    "rows": outcome.rows, "code": outcome.code})
            );
        }
    }
    Ok(())
}

fn user_dir(state: &State) -> Result<PathBuf, String> {
    state
        .env
        .gvnix_home
        .as_ref()
        .map(|h| h.join("snippets"))
        .ok_or_else(|| "no $GVNIX_HOME or $HOME to keep snippets in".into())
}

fn save_snippet(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    #[derive(serde::Deserialize)]
    struct Save {
        snippet: Snippet,
        #[serde(default)]
        replace: bool,
    }
    let mut save: Save = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(e) => return http::error(s, 400, &format!("not a snippet: {e}")),
    };
    if let Err(e) = save.snippet.prepare() {
        return http::error(s, 400, &e);
    }
    if let Err(e) = save.snippet.check(state.env.applets) {
        return http::error(s, 400, &e);
    }
    let dir = match user_dir(state) {
        Ok(d) => d,
        Err(e) => return http::error(s, 500, &e),
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return http::error(s, 500, &format!("{}: {e}", dir.display()));
    }
    let f = dir.join(format!("{}.snippet.yml", save.snippet.id));
    if f.exists() && !save.replace {
        return http::error(s, 409, "a snippet with this id exists");
    }
    let text = save.snippet.to_yaml();
    match std::fs::write(&f, text) {
        Ok(()) => http::json(
            s,
            200,
            &serde_json::json!({"key": format!("user:{}", save.snippet.id)}),
        ),
        Err(e) => http::error(s, 500, &format!("{}: {e}", f.display())),
    }
}

fn delete_snippet(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    let q = query(&req.query);
    let key = q.get("key").cloned().unwrap_or_default();
    let c = Catalog::load(state.env.gvnix_home.as_deref(), state.env.applets);
    match c.get(&key) {
        Some(e) if e.group == Group::User => match &e.file {
            Some(f) => match std::fs::remove_file(f) {
                Ok(()) => {
                    log_own(state, "snippet", &e.snippet.title);
                    http::json(s, 200, &serde_json::json!({}))
                }
                Err(err) => http::error(s, 500, &format!("{}: {err}", f.display())),
            },
            None => http::error(s, 404, "no file"),
        },
        Some(_) => http::error(s, 403, "only your own snippets can be deleted"),
        None => http::error(s, 404, "no such snippet"),
    }
}

/// `a=1&b=x%20y` as a map (percent-decoded, `+` as a space).
fn query(q: &str) -> HashMap<String, String> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (pct(k), pct(v))
        })
        .collect()
}

fn pct(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match u8::from_str_radix(&s[i + 1..i + 3], 16) {
                Ok(x) => {
                    out.push(x);
                    i += 3;
                    continue;
                }
                Err(_) => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hostname() -> String {
    #[cfg(unix)]
    return nix::unistd::gethostname()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    #[cfg(windows)]
    return gvnix_sys::host_name().unwrap_or_default();
}

/// `--set-password`: asks twice (no echo on a terminal), writes the hash to
/// `$GVNIX_HOME/config.yml` under `serve:`.
fn set_password(env: &Env) -> Result<String, String> {
    let home = env
        .gvnix_home
        .clone()
        .ok_or("no $GVNIX_HOME or $HOME to write config.yml in")?;
    let pw = read_password("New password for gvnix serve: ")?;
    if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        let again = read_password("Again: ")?;
        if again != pw {
            return Err("the two passwords differ; nothing written".into());
        }
    }
    if pw.chars().count() < 8 {
        return Err("use at least 8 characters; nothing written".into());
    }
    let hash = crate::crypto::hash_password(&pw);
    let file = home.join("config.yml");
    let old = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let new = with_password_hash(&old, &hash)?;
    // the result must still be a valid config.yml
    let tmp = home.join(".config.yml.serve-tmp");
    gvnix_sys::create_private_dirs(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    {
        let _ = std::fs::remove_file(&tmp);
        let mut f = new_file(&tmp, 0o600).map_err(|e| format!("{}: {e}", tmp.display()))?;
        f.write_all(new.as_bytes())
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
    }
    let check_dir = tempdir_with(&new)?;
    let checked = gvnix_runner::config::load(std::slice::from_ref(&check_dir));
    let _ = std::fs::remove_dir_all(&check_dir);
    if let Err(e) = checked {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!(
            "config.yml would not be valid ({e}); nothing written"
        ));
    }
    std::fs::rename(&tmp, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut msg = format!("password hash written to {}", file.display());
    if let Some(f) = &env.config_file
        && f != &file
    {
        msg.push_str(&format!(
            "\nnote: {} is the config.yml in effect here (found first); add the serve: lines there too",
            f.display()
        ));
    }
    Ok(msg)
}

fn tempdir_with(text: &str) -> Result<PathBuf, String> {
    let d = std::env::temp_dir().join(format!("gvnix-serve-check-{}", crate::crypto::token()));
    std::fs::create_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    std::fs::write(d.join("config.yml"), text).map_err(|e| format!("{}: {e}", d.display()))?;
    Ok(d)
}

/// The config text with `serve.password_hash` set: an existing line replaced, else added
/// under `serve:`, else a `serve:` block appended.
fn with_password_hash(old: &str, hash: &str) -> Result<String, String> {
    let lines: Vec<&str> = old.lines().collect();
    let serve = lines.iter().position(|l| l.trim_end() == "serve:");
    if serve.is_none() && lines.iter().any(|l| l.starts_with("serve:")) {
        return Err(
            "config.yml writes serve: on one line; add `password_hash: \"...\"` by hand".into(),
        );
    }
    let entry = |indent: &str| format!("{indent}password_hash: \"{hash}\"");
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    match serve {
        None => {
            out.push("serve:".into());
            out.push(entry("  "));
        }
        Some(i) => {
            let block_end = (i + 1..lines.len())
                .find(|&j| {
                    let l = lines[j];
                    !l.trim().is_empty() && !l.starts_with(' ') && !l.starts_with('\t')
                })
                .unwrap_or(lines.len());
            let indent: String = lines[i + 1..block_end]
                .iter()
                .find(|l| !l.trim().is_empty())
                .map(|l| l.chars().take_while(|c| *c == ' ').collect())
                .unwrap_or_else(|| "  ".into());
            match (i + 1..block_end).find(|&j| lines[j].trim_start().starts_with("password_hash:"))
            {
                Some(j) => out[j] = entry(&indent),
                None => out.insert(i + 1, entry(&indent)),
            }
        }
    }
    Ok(out.join("\n") + "\n")
}

fn read_password(prompt: &str) -> Result<String, String> {
    use std::io::{BufRead as _, IsTerminal as _};
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        let mut l = String::new();
        stdin.lock().read_line(&mut l).map_err(|e| e.to_string())?;
        return Ok(l.trim_end_matches(['\n', '\r']).to_string());
    }
    let mut l = String::new();
    let r = {
        let _quiet = Quiet::start().map_err(|e| e.to_string())?;
        eprint!("{prompt}");
        stdin.lock().read_line(&mut l)
    };
    warn!();
    r.map_err(|e| e.to_string())?;
    Ok(l.trim_end_matches(['\n', '\r']).to_string())
}

#[cfg(windows)]
use gvnix_sys::NoEcho as Quiet;

/// The terminal shows nothing of what is typed while this lives.
#[cfg(unix)]
struct Quiet(nix::sys::termios::Termios);

#[cfg(unix)]
impl Quiet {
    fn start() -> std::io::Result<Self> {
        use nix::sys::termios::{LocalFlags, SetArg, tcgetattr, tcsetattr};
        let fd = std::io::stdin();
        let old = tcgetattr(&fd)?;
        let mut quiet = old.clone();
        quiet.local_flags.remove(LocalFlags::ECHO);
        tcsetattr(&fd, SetArg::TCSANOW, &quiet)?;
        Ok(Quiet(old))
    }
}

#[cfg(unix)]
impl Drop for Quiet {
    fn drop(&mut self) {
        use nix::sys::termios::{SetArg, tcsetattr};
        let _ = tcsetattr(std::io::stdin(), SetArg::TCSANOW, &self.0);
    }
}

/// `--check [--run]`: every snippet loaded and checked; with `--run`, each run once with its
/// defaults (read-only, 120 s each). Exit 1 when a snippet does not load or a run fails
/// (exit status above 1, or the time limit); 1 is "nothing found" for grep and locate, and
/// "some folders could not be read" for find and du, but not when it ends a run with no rows
/// and an error message (a usage error).
fn check(env: &Env, run_too: bool) -> u8 {
    let c = Catalog::load(env.gvnix_home.as_deref(), env.applets);
    let mut bad = c.problems.len();
    for p in &c.problems {
        say!("PROBLEM {p}");
    }
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            warn!("gvnix: serve: cannot find gvnix itself: {e}");
            return 1;
        }
    };
    let restrict = run::restrict_policy(env.restrict.as_deref());
    let limits = Limits {
        timeout: Duration::from_secs(120),
        ..Limits::default()
    };
    let cwd = env
        .home
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    for e in &c.entries {
        let key = e.key();
        let argv = match e.snippet.fill(&BTreeMap::new(), env.home.as_deref()) {
            Ok(a) => a,
            Err(msg) => {
                say!("NEEDS {key}: {msg} (no default; not run)");
                continue;
            }
        };
        if !run_too {
            say!("OK {key}: {}", crate::snippets::join_command(&argv));
            continue;
        }
        struct Last(String);
        impl Sink for Last {
            fn send(&mut self, line: &str) -> bool {
                if line.starts_with("{\"code\"") || line.contains("\"type\":\"end\"") {
                    self.0 = line.to_string();
                }
                true
            }
        }
        let mut last = Last(String::new());
        run::run(
            &exe,
            &argv,
            e.snippet.output,
            &serde_json::Value::Null,
            &cwd,
            &restrict,
            &limits,
            &mut last,
            run::RunCtl {
                deletable: None,
                slot: None,
                id: key.clone(),
                peer_fd: None,
                cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            },
        );
        let v: serde_json::Value = serde_json::from_str(&last.0).unwrap_or_default();
        let code = v["code"].as_i64();
        let timed_out = v["timed_out"].as_bool().unwrap_or(false);
        // a command stopped at the row limit worked: it only had more to say
        let at_limit = v["stopped"] == "limit";
        let first_err = v["stderr"]
            .as_str()
            .unwrap_or("")
            .lines()
            .next()
            .unwrap_or("")
            .to_string();
        // 1 with no rows and a message is a usage error (`--select` naming a field the
        // applet does not compute), not "nothing found", which says nothing
        let usage_error = code == Some(1) && v["rows"].as_u64() == Some(0) && !first_err.is_empty();
        let ok = !timed_out && (at_limit || matches!(code, Some(0 | 1))) && !usage_error;
        if !ok {
            bad += 1;
        }
        say!(
            "{} {key}: code {} rows {} {} ms{}{}{}",
            if ok { "OK" } else { "FAIL" },
            code.map_or("-".into(), |c| c.to_string()),
            v["rows"],
            v["ms"],
            if timed_out { " TIMED OUT" } else { "" },
            if at_limit {
                " (stopped at the row limit)"
            } else {
                ""
            },
            if first_err.is_empty() {
                String::new()
            } else {
                format!(" | {first_err}")
            }
        );
    }
    if c.other_platform > 0 {
        say!(
            "{} snippet(s) for other systems not shown here",
            c.other_platform
        );
    }
    say!("{} snippets, {bad} problem(s)", c.entries.len());
    u8::from(bad > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_the_system_lacks_say_so() {
        let d = serde_json::json!({"schema": {"fields": [
            {"name": "pid", "doc": "id", "platforms": ["linux", "windows"]},
            {"name": "tty", "doc": "terminal", "platforms": ["linux", "macos"]}]}});
        let m = mark_unknown_here(d.clone(), "windows");
        assert_eq!(m["schema"]["fields"][0]["doc"], "id");
        assert_eq!(m["schema"]["fields"][1]["doc"], "(not on Windows) terminal");
        assert_eq!(mark_unknown_here(d.clone(), "linux"), d);
    }

    #[test]
    fn password_hash_lines() {
        assert_eq!(
            with_password_hash("", "H").unwrap(),
            "serve:\n  password_hash: \"H\"\n"
        );
        assert_eq!(
            with_password_hash("pipefail: true\n", "H").unwrap(),
            "pipefail: true\nserve:\n  password_hash: \"H\"\n"
        );
        assert_eq!(
            with_password_hash("serve:\n    tls: {cert: c, key: k}\nother: 1\n", "H").unwrap(),
            "serve:\n    password_hash: \"H\"\n    tls: {cert: c, key: k}\nother: 1\n"
        );
        assert_eq!(
            with_password_hash("serve:\n  password_hash: \"OLD\"\n", "H").unwrap(),
            "serve:\n  password_hash: \"H\"\n"
        );
        assert!(with_password_hash("serve: {password_hash: x}\n", "H").is_err());
    }

    #[test]
    fn queries() {
        let q = query("key=system%3Adisk.usage&x=a+b&bad=%zz");
        assert_eq!(q["key"], "system:disk.usage");
        assert_eq!(q["x"], "a b");
        assert_eq!(q["bad"], "%zz");
    }
}
