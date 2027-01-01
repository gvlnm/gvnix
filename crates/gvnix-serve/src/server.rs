//! The server: listening, access (token or password), the routes, `--set-password`.

use crate::alone::{self, Running, Turn};
use crate::catalog::{BUILTIN_UI, Catalog};
use crate::db::Db;
use crate::http::{self, Chunked, ReadError, Request, Stream};
use crate::queue::{self, Queue};
use crate::run::{self, Limits, Sink};
use crate::settings::{self, Values};
use crate::snippets::{Output, Snippet};
use crate::{Args, Env};
use crate::{remove, snaps, terminals};

/// Kept beside the settings, not one of them.
const LAST_TERMINAL: &str = "terminal.last";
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
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::{Duration, Instant};

/// How long a password login lasts.
const SESSION: Duration = Duration::from_secs(12 * 3600);
/// Failed logins per client address in a minute before it must wait.
const MAX_FAILS: usize = 5;
/// Connections served at once.
const MAX_CONNECTIONS: usize = 32;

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
    /// Only for this computer.
    loopback: bool,
    /// `None`: plain HTTP. A setting changes it while the server runs.
    tls: RwLock<Option<Tls>>,
    /// Whether that setting counts: the page is for this computer only, and neither an option nor
    /// a certificate in config.yml has decided it.
    https_open: bool,
    /// Where it listens; the port can change while it runs.
    bound: Mutex<SocketAddr>,
    /// The address comes from the settings, not from `--address`.
    movable: bool,
    /// Where the server listens next: the loop that accepts connections takes it.
    next: Mutex<Option<TcpListener>>,
    icon: bool,
    started: u64,
    /// What the page says for as long as it is so: the port was taken.
    notice: Mutex<Option<String>>,
    restrict: String,
    /// The same for a run that saves a snapshot.
    restrict_saving: String,
    /// The same for a run that makes a file index, and whether one is at work.
    restrict_indexing: String,
    indexing: Mutex<()>,
    db: Db,
    settings: RwLock<Values>,
    /// One change at a time.
    changing: Mutex<()>,
    /// Commands running now, and those that wait for a place.
    queue: Queue,
    cpu: Arc<gvnix_sys::CpuShare>,
    /// Their cancel flags by run id (`POST /api/cancel`).
    runs: Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
    /// Files of results may be deleted: only for this computer's own page, and not with an
    /// administrator's rights.
    may_delete: bool,
    protected: RwLock<remove::Protected>,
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
    let orders = a.tray.then(orders);
    let Some((_lock, followed)) = wait_for_turn(a, env, orders.as_ref())? else {
        return Ok(());
    };
    let db = Db::open(env.gvnix_home.as_deref());
    if let Some(p) = &db.problem {
        warn!("gvnix serve: {p}");
    }
    let values = Values::new(db.settings());
    let addr: SocketAddr = if a.address_given {
        a.address
            .to_socket_addrs()
            .map_err(|e| format!("{}: {e}", a.address))?
            .next()
            .ok_or_else(|| format!("{}: no address", a.address))?
    } else {
        let port = values.int(settings::PORT) as u16;
        SocketAddr::new(std::net::Ipv4Addr::LOCALHOST.into(), port)
    };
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
    let https_open = loopback && env.config.tls.is_none() && !a.https && !a.insecure_http;
    let tls = match &env.config.tls {
        Some(t) => Some(Tls {
            config: tls_config(&t.cert, &t.key)?,
            fingerprint: None,
        }),
        None if (!loopback || a.https) && !a.insecure_http
            || https_open && values.get(settings::HTTPS) == true =>
        {
            Some(self_signed_tls(env, addr.ip())?)
        }
        None => None,
    };
    let exe = std::env::current_exe().map_err(|e| format!("cannot find gvnix itself: {e}"))?;
    let mut notice = None;
    let mut listener = match listen(addr) {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            let by = who_has(&exe, addr.port());
            let taken = format!("Port {} is used by {by}", addr.port());
            // nobody types the icon's address, so any port will do
            if !a.tray || a.address_given {
                return Err(format!(
                    "{taken}. Give another with --address PORT; the page's settings have the one \
                     that is used without it"
                ));
            }
            let l = listen(SocketAddr::new(addr.ip(), 0)).map_err(|e| format!("{addr}: {e}"))?;
            notice = Some(format!("{taken}, so this page has another for now."));
            l
        }
        Err(e) => return Err(format!("{addr}: {e}")),
    };
    let bound = listener.local_addr().unwrap_or(addr);
    let port = bound.port();
    let may_delete = loopback && matches!(access, Access::Token(_)) && !gvnix_sys::elevated();
    let state = State {
        env,
        exe,
        access,
        loopback,
        tls: RwLock::new(tls),
        https_open,
        bound: Mutex::new(bound),
        movable: !a.address_given,
        next: Mutex::new(None),
        icon: a.tray,
        started: crate::crypto::now(),
        notice: Mutex::new(notice),
        restrict: run::restrict_policy(env.restrict.as_deref()),
        restrict_saving: run::merged(env.restrict.as_deref(), run::SNAPSHOT_POLICY),
        restrict_indexing: run::merged(env.restrict.as_deref(), run::INDEX_POLICY),
        indexing: Mutex::new(()),
        queue: Queue::default(),
        cpu: Arc::new(gvnix_sys::CpuShare::new(values.int(settings::CPU) as u32)),
        runs: Mutex::new(HashMap::new()),
        may_delete,
        protected: RwLock::new(protected(env, &values.folders()).or_else(|e| {
            // of the settings: a folder that this system does not accept (config.yml is
            // the administrator's, and stops the start)
            warn!("gvnix serve: {e}");
            protected(env, &[])
        })?),
        db,
        settings: RwLock::new(values),
        changing: Mutex::new(()),
        seen: Mutex::default(),
        tickets: Mutex::default(),
        from: Mutex::default(),
    };
    state.tell();
    #[cfg(unix)]
    let mut signals = gvnix_sys::EndSignals::catch().map_err(|e| format!("signals: {e}"))?;
    let scheme = state.scheme();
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
            if scheme == "http" && !loopback {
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
    // the page of the server that ran before is open already
    if a.open && !followed {
        state.show("");
    }
    let active = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        if let Some(orders) = orders {
            let state = &state;
            scope.spawn(move || {
                loop {
                    match orders.recv() {
                        Ok(Order::Open) => state.show(""),
                        Ok(Order::Settings) => state.show("&settings"),
                        Err(_) => break,
                    }
                }
                state.end();
                std::process::exit(0)
            });
        }
        #[cfg(unix)]
        scope.spawn(|| {
            if let Ok(sig) = signals.wait() {
                state.end();
                gvnix_sys::end_by_signal(sig)
            }
        });
        loop {
            let conn = listener.accept();
            let next = state.next.lock().unwrap_or_else(|p| p.into_inner()).take();
            if let Some(l) = next {
                listener = l;
            }
            let Ok((tcp, _)) = conn else { continue };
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
            let (state, active) = (&state, &active);
            let tls = state.tls.read().unwrap().as_ref().map(|t| t.config.clone());
            scope.spawn(move || {
                handle(state, tcp, tls);
                active.fetch_sub(1, Ordering::SeqCst);
            });
        }
    })
}

/// What the icon asks for.
enum Order {
    Open,
    Settings,
}

/// The icon's lines on stdin; the end of them is the end of the channel.
fn orders() -> mpsc::Receiver<Order> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            let o = match line.trim() {
                "open" => Order::Open,
                "settings" => Order::Settings,
                _ => continue,
            };
            if tx.send(o).is_err() {
                break;
            }
        }
    });
    rx
}

/// Waits until no other server of this user runs: at once, or, for the icon, when the other
/// ends; meanwhile the icon opens that one's page. `None`: there is nothing left to do. With
/// the lock comes whether another ran before.
fn wait_for_turn(
    a: &Args,
    env: &Env,
    orders: Option<&mpsc::Receiver<Order>>,
) -> Result<Option<(alone::Lock, bool)>, String> {
    let mut followed = false;
    let mut tries = 0;
    loop {
        let (home, r) = match (alone::take(env.gvnix_home.as_deref()), &env.gvnix_home) {
            (Turn::Ours(l), _) => return Ok(Some((l, followed))),
            (Turn::Theirs, Some(h)) => (h, alone::running(h)),
            (Turn::Theirs, None) => unreachable!("no folder, no lock"),
        };
        let Some(r) = r else {
            tries += 1;
            // it may have ended just now
            if tries < 3 {
                continue;
            }
            return Err(format!(
                "another gvnix server is starting or ending (it has {}): try again",
                home.join("serve").join("server.lock").display()
            ));
        };
        tries = 0;
        let show = |what: &str| {
            if let Err(e) = open_page(env, &r.url, r.token.as_deref(), what) {
                warn!("gvnix serve: {e}");
            }
        };
        let Some(orders) = orders else {
            if !r.answers() {
                return Err(format!(
                    "a gvnix server runs already (process {}), but it does not answer. End it, and \
                     start again",
                    r.pid
                ));
            }
            let by = if r.icon { ", started by the icon" } else { "" };
            if a.open {
                show("");
                say!(
                    "gvnix serve: runs already (process {}{by}): its page opens",
                    r.pid
                );
                return Ok(None);
            }
            let key = r.token.map_or(String::new(), |t| format!("#token={t}"));
            return Err(format!(
                "it runs already (process {}{by}): open {}{key}",
                r.pid, r.url
            ));
        };
        if !followed {
            followed = true;
            say!("ready {}", r.url);
            if a.open {
                show("");
            }
        }
        match orders.recv_timeout(Duration::from_millis(500)) {
            Ok(Order::Open) => show(""),
            Ok(Order::Settings) => show("&settings"),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
        }
    }
}

fn listen(addr: SocketAddr) -> std::io::Result<TcpListener> {
    let l = TcpListener::bind(addr)?;
    #[cfg(windows)]
    gvnix_sys::keep_from_children(std::os::windows::io::AsRawSocket::as_raw_socket(&l))?;
    Ok(l)
}

/// The program that listens on a port of this computer, as `ss` finds it.
fn who_has(exe: &Path, port: u16) -> String {
    let find = || -> Option<String> {
        let sql =
            format!("SELECT program, pid WHERE local_port = {port} AND program <> '' LIMIT 1");
        let o = std::process::Command::new(exe)
            .args(["ss", "-ltnp", "--emit", "jsonl", "--sql", &sql])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).ok()?;
        Some(format!("{} (process {})", v["program"].as_str()?, v["pid"]))
    };
    find().unwrap_or_else(|| "another program, perhaps another user's".into())
}

fn protected(env: &Env, mine: &[String]) -> Result<remove::Protected, String> {
    remove::Protected::new(
        env.home.as_deref().map(Path::new),
        env.gvnix_home.as_deref(),
        &env.config.protected,
        mine,
    )
}

/// The server is about to end: stops the commands that run, for 2 seconds at most.
fn stop_commands(state: &State) {
    let t = Instant::now();
    // again and again: a page may start one more command meanwhile
    while state.queue.running() > 0 && t.elapsed() < Duration::from_secs(2) {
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

/// Starts the system's opener on the page, or (`&settings`) on a part of it. A token is a secret, and another user of
/// this computer can read an opener's arguments (`ps`), so the token goes into a redirect file
/// only its owner can read, `$GVNIX_HOME/serve/open.html` (0600), and the opener gets the file.
/// Not on Windows: other users cannot read arguments there, and `.html` files may belong to an
/// editor, so the browser gets the address.
fn open_page(env: &Env, url: &str, token: Option<&str>, what: &str) -> Result<(), String> {
    let target = match token {
        None => format!("{url}#{what}"),
        Some(t) if cfg!(windows) => format!("{url}#token={t}{what}"),
        Some(t) => {
            let home = env
                .gvnix_home
                .as_ref()
                .ok_or("no $GVNIX_HOME or $HOME for the page's redirect file")?;
            let dir = home.join("serve");
            gvnix_sys::create_private_dirs(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let file = dir.join("open.html");
            let _ = std::fs::remove_file(&file);
            let full = format!("{url}#token={t}{what}");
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
fn self_signed_tls(env: &Env, ip: std::net::IpAddr) -> Result<Tls, String> {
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
    let fingerprint = crate::crypto::fingerprint(cert_der.as_ref());
    say!(
        "  HTTPS with a self-signed certificate: the browser warns; before you accept,\n  \
         check its SHA-256 fingerprint is {fingerprint}"
    );
    Ok(Tls {
        config: tls_config(&cert_p, &key_p)?,
        fingerprint: Some(fingerprint),
    })
}

/// What HTTPS needs.
struct Tls {
    config: Arc<rustls::ServerConfig>,
    /// Of gvnix's own certificate, which no browser knows.
    fingerprint: Option<String>,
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
    let port = tcp.local_addr().map_or(0, |a| a.port());
    let fd = run::peer_fd(&tcp);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(60)));
    let tls = tls.filter(|_| !(state.loopback && plain(&tcp)));
    let redirect = tls.is_none() && state.scheme() == "https";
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
    let _ = if redirect {
        to_https(s, &req, port)
    } else {
        route(state, s, &req, peer, fd, port)
    };
}

/// Whether the browser speaks plain HTTP: a TLS connection begins with byte 22.
fn plain(tcp: &TcpStream) -> bool {
    let mut b = [0];
    matches!(tcp.peek(&mut b), Ok(1) if b[0] != 22)
}

/// The answer to a bookmark or a window from the time before HTTPS was turned on. The browser
/// takes the page's key along by itself: it is behind the `#`, which is never sent.
fn to_https(s: &mut dyn Stream, req: &Request, port: u16) -> std::io::Result<()> {
    let host = req.header("host").filter(|h| this_computer(h, port));
    match host {
        Some(h) if req.method == "GET" && !req.path.starts_with("/api/") => http::respond(
            s,
            307,
            "text/plain",
            &[("Location", format!("https://{h}/"))],
            b"This page is at https:// now.\n",
        ),
        _ => http::error(s, 421, "this server uses https now: open its page again"),
    }
}

fn this_computer(host: &str, port: u16) -> bool {
    ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .any(|x| host.eq_ignore_ascii_case(&format!("{x}:{port}")))
}

fn route(
    state: &State,
    s: &mut dyn Stream,
    req: &Request,
    peer: Option<IpAddr>,
    fd: run::PeerFd,
    port: u16,
) -> std::io::Result<()> {
    crate::log!(
        Debug,
        "{} {} {}",
        peer.map_or("?".to_string(), |p| p.to_string()),
        req.method,
        req.path
    );
    // DNS rebinding: on loopback only the names of this computer
    if state.loopback && !req.header("host").is_some_and(|h| this_computer(h, port)) {
        return http::error(
            s,
            421,
            "this server answers only to 127.0.0.1, localhost and [::1]",
        );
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
                        // null: not chosen, so the browser's own counts
                        "theme": state.changed(settings::THEME),
                        "port_notice": *state.notice.lock().unwrap(),
                        "problem": state.db.problem,
                    }),
                ),
                ("GET", "/api/tree") => {
                    let c = state.catalog();
                    let (runs, priorities) = (state.db.counts(), state.db.priorities());
                    let mut t = c.tree(&runs, &priorities);
                    if state.terminals() && terminals::any() {
                        let n = |m: Option<&i64>| m.copied().unwrap_or(0);
                        terminals::add_to(
                            &mut t,
                            runs.get(terminals::KEY).copied().unwrap_or(0),
                            n(priorities.get(terminals::KEY)),
                        );
                    }
                    http::json(s, 200, &t)
                }
                ("GET", "/api/snippet") => {
                    let q = query(&req.query);
                    let key = q.get("key").cloned().unwrap_or_default();
                    let c = state.catalog();
                    match c.get(&key) {
                        Some(e) => http::json(
                            s,
                            200,
                            &serde_json::json!({"key": key, "group": e.group, "own": e.own(), "file": e.file,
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
                ("POST", "/api/filter/read") => filter_route(state, s, req, false),
                ("POST", "/api/filter/write") => filter_route(state, s, req, true),
                ("POST", "/api/cancel") => {
                    // Cancel: the run stops now, whatever the connection does
                    let id = serde_json::from_slice::<serde_json::Value>(&req.body)
                        .ok()
                        .and_then(|v| v["id"].as_str().map(str::to_string))
                        .unwrap_or_default();
                    if state.queue.leave(&id) {
                        return http::json(s, 200, &serde_json::json!({"cancelled": true}));
                    }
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
                ("GET" | "POST", "/api/terminals") if !state.terminals() => http::error(
                    s,
                    403,
                    "a terminal opens only from the page on this computer, without administrator \
                     rights, and when Settings allow it",
                ),
                ("GET", "/api/terminals") => {
                    let last = state.db.settings().remove(LAST_TERMINAL);
                    http::json(s, 200, &terminals::listing(last.as_ref()))
                }
                ("POST", "/api/terminals") => {
                    let v: serde_json::Value =
                        serde_json::from_slice(&req.body).unwrap_or_default();
                    let serve = state.env.gvnix_home.as_ref().map(|h| h.join("serve"));
                    let home = state.env.home.as_deref().map(Path::new);
                    let may = state.env.may_start;
                    match terminals::open(&v, &state.exe, home, serve.as_deref(), &may) {
                        Ok(()) => {
                            let kept = serde_json::json!({"terminal": v["terminal"],
                                "shell": v["shell"], "dir": v["dir"]});
                            let _ = state.db.set(LAST_TERMINAL, Some(&kept));
                            state.db.add_run(terminals::KEY, "sh", 0, Some(0));
                            http::json(s, 200, &serde_json::json!({"opened": true}))
                        }
                        Err((code, e)) => http::error(s, code, &e),
                    }
                }
                ("PUT", "/api/priority") => {
                    let v: serde_json::Value =
                        serde_json::from_slice(&req.body).unwrap_or_default();
                    let key = v["key"].as_str().unwrap_or_default();
                    match v["priority"].as_i64() {
                        Some(p @ -1..=1)
                            if key == terminals::KEY || state.catalog().get(key).is_some() =>
                        {
                            done(s, state.db.set_priority(key, p))
                        }
                        Some(-1..=1) => http::error(s, 404, "no such question"),
                        _ => http::error(s, 400, "the priority is 1, 0 or -1"),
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
                    let c = state.catalog();
                    http::json(s, 200, &crate::activity::listing(&state.db, &c))
                }
                ("GET", "/api/settings") => http::json(s, 200, &settings_page(state)),
                ("POST", "/api/settings") => change_setting(state, s, req),
                ("POST", "/api/certificate") => certificate(state, s),
                ("GET", "/api/stored") => http::json(
                    s,
                    200,
                    &crate::stored::listing(state.env.gvnix_home.as_deref()),
                ),
                ("DELETE", "/api/stored") => tidy(state, s, req),
                // several people may share a password: their tabs stay in their browsers
                ("GET" | "PUT", "/api/tabs") if matches!(state.access, Access::Password { .. }) => {
                    http::error(s, 404, "kept in the browser")
                }
                ("GET", "/api/tabs") => http::json(s, 200, &state.db.tabs()),
                ("PUT", "/api/tabs") => match serde_json::from_slice(&req.body) {
                    Ok(v) => done(s, state.db.set_tabs(&v)),
                    Err(_) => http::error(s, 400, "the body is not JSON"),
                },
                ("GET", "/api/snippets/versions") => versions(state, s, req),
                ("POST", "/api/snippets/restore") => restore_snippet(state, s, req),
                ("GET", "/api/snippets/text") => {
                    let q = query(&req.query);
                    let c = state.catalog();
                    match c.get(q.get("key").map_or("", String::as_str)) {
                        Some(e) => http::json(
                            s,
                            200,
                            &serde_json::json!({"text": e.snippet.to_yaml(),
                                "name": format!("{}.snippet.yml", e.snippet.id)}),
                        ),
                        None => http::error(s, 404, "no such snippet"),
                    }
                }
                ("POST", "/api/snippets/import") => import_snippet(state, s, req),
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
        .args(["describe", "--unavailable"])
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

/// `POST /api/filter/read` with a command as for a run: its filter for the builder, or why it
/// cannot be opened. `POST /api/filter/write` with a `filter` too: the command that has it.
/// Neither runs the command.
fn filter_route(
    state: &State,
    s: &mut dyn Stream,
    req: &Request,
    write: bool,
) -> std::io::Result<()> {
    use crate::filter;
    let body: serde_json::Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(_) => return http::error(s, 400, "the body is not JSON"),
    };
    let snippet = match body.get("snippet") {
        None => None,
        Some(v) => match checked_snippet(state, v) {
            Ok(sn) => Some(sn),
            Err(msg) => return http::error(s, 400, &msg),
        },
    };
    // the fields depend on the command; a value that is not typed yet does not matter
    let filled = match command_of(state, &body, true) {
        Ok((_, argv, _)) => argv,
        Err((_, _)) if snippet.is_some() => Vec::new(),
        Err((code, msg)) => return http::error(s, code, &msg),
    };
    let argv = match &snippet {
        Some(sn) => sn.argv.clone(),
        None => filled.clone(),
    };
    let params = snippet.as_ref().map(|sn| sn.params.as_slice());
    let no = |why: &str| serde_json::json!({"can": false, "why": why});
    if matches!(argv[0].as_str(), "sql" | "sh" | "snapshot") {
        return http::json(s, 200, &no("it is not one command with rows"));
    }
    let mut described = serde_json::Value::Null;
    for a in [
        filled,
        argv[..1].to_vec(),
        vec![argv[0].clone(), "x".into()],
    ] {
        if described.is_null() && !a.is_empty() {
            described = fields_of(state, &a);
        }
    }
    let fields = filter::fields(&described, std::env::consts::OS);
    if described["output"] != "Rows" || fields.is_empty() {
        return http::json(s, 200, &no("its result has no fields"));
    }
    if !write {
        return match filter::read(&argv, params, &fields) {
            Ok(r) => http::json(
                s,
                200,
                &serde_json::json!({"can": true, "filter": r.filter, "sql": r.sql,
                    "fields": r.fields, "sorts": r.sorts}),
            ),
            Err(why) => http::json(s, 200, &no(&why)),
        };
    }
    let new: filter::Filter = match serde_json::from_value(body["filter"].clone()) {
        Ok(f) => f,
        Err(e) => return http::error(s, 400, &format!("not a filter: {e}")),
    };
    match filter::write(&argv, params, &fields, &new) {
        Ok(w) => {
            // an untouched filter leaves the command as the person typed it
            let command = match &snippet {
                Some(sn) if w.argv == argv => sn.command.clone(),
                _ => crate::snippets::join_command(&w.argv),
            };
            http::json(
                s,
                200,
                &serde_json::json!({"command": command, "sql": w.sql,
                    "count": crate::snippets::join_command(&w.count), "count_argv": w.count}),
            )
        }
        Err(wrong) => http::json(s, 200, &serde_json::json!({"wrong": wrong})),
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
        let c = state.catalog();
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
    state
        .db
        .add_deleted(&serde_json::json!({"how": "permanent", "what": what, "path": name}));
}

impl State<'_> {
    fn scheme(&self) -> &'static str {
        match *self.tls.read().unwrap() {
            Some(_) => "https",
            None => "http",
        }
    }

    /// The page's address for a browser on this computer.
    fn url(&self) -> String {
        let mut a = *self.bound.lock().unwrap();
        if a.ip().is_unspecified() {
            a.set_ip(std::net::Ipv4Addr::LOCALHOST.into());
        }
        format!("{}://{a}/", self.scheme())
    }

    fn token(&self) -> Option<&str> {
        match &self.access {
            Access::Token(t) => Some(t),
            Access::Password { .. } => None,
        }
    }

    /// Opens the page in the browser, or a part of it.
    fn show(&self, what: &str) {
        let url = self.url();
        if let Err(e) = open_page(self.env, &url, self.token(), what) {
            warn!("gvnix serve: --open: {e}; open the address above in your browser");
        }
    }

    /// Says where the page is, for a second start.
    fn tell(&self) {
        let Some(home) = &self.env.gvnix_home else {
            return;
        };
        let me = Running {
            pid: std::process::id(),
            url: self.url(),
            token: self.token().map(str::to_string),
            icon: self.icon,
            started: self.started,
            version: env!("CARGO_PKG_VERSION").into(),
        };
        if let Err(e) = alone::tell(home, &me) {
            crate::log!(Info, "server.json: {e}");
        }
    }

    /// Before this process ends.
    fn end(&self) {
        stop_commands(self);
        if let Some(home) = &self.env.gvnix_home {
            alone::forget(home);
        }
    }

    fn catalog(&self) -> Catalog {
        let home = self.env.gvnix_home.as_deref();
        Catalog::load(home, &self.db.snippets(), self.env.applets)
    }

    fn changed(&self, key: &str) -> Option<serde_json::Value> {
        let v = self.settings.read().unwrap();
        v.is_changed(key).then(|| v.get(key))
    }

    fn limits(&self) -> Limits {
        let v = self.settings.read().unwrap();
        Limits {
            timeout: Duration::from_secs(60 * v.int(settings::MINUTES)),
            max_rows: v.int(settings::ROWS) as usize,
            // threads that the share would only stop
            threads: match v.int(settings::CPU) as usize {
                100.. => None,
                p => Some((gvnix_sys::cpu_counts().0 * p / 100).max(1)),
            },
            ..Limits::default()
        }
    }

    /// Programs start only for the person at this computer: who may delete may do this.
    fn terminals(&self) -> bool {
        self.may_delete && self.settings.read().unwrap().get(settings::TERMINAL) == true
    }

    fn deleting(&self) -> bool {
        self.may_delete && self.settings.read().unwrap().get(settings::DELETE) == true
    }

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
    if !state.deleting() {
        return not_here(s);
    }
    let Ok(b) = serde_json::from_slice::<Body>(&req.body) else {
        return http::error(s, 400, "give a run and a list of paths");
    };
    let asked = remove::asked(&state.seen.lock().unwrap(), &b.run, b.paths);
    let r = asked.map(|a| {
        remove::check(
            a,
            &start_dir(state),
            &state.protected.read().unwrap(),
            &state.tickets,
        )
    });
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
    if !state.deleting() {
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
    let key = state.made_by(ticket);
    let mut out = Vec::new();
    for f in files {
        let d = f.delete(for_good, state.env.may_delete);
        let real = d.real.to_string_lossy(); // lint: allow(lossy) shown and logged
        state.db.add_deleted(
            &serde_json::json!({"how": how, "what": "file", "path": real, "size": d.size,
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
    let mut limits = state.limits();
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
    let (places, most) = {
        let v = state.settings.read().unwrap();
        (v.int(settings::RUNS), v.int(settings::WAITING))
    };
    let ticket = body["ticket"].as_str();
    let slot = match state.queue.ask(ticket, places as usize, most as usize) {
        queue::Turn::Now(slot) => slot,
        queue::Turn::Later(ticket, before) => {
            let q = serde_json::json!({"queued": {"ticket": ticket, "before": before}});
            return http::json(s, 202, &q);
        }
        queue::Turn::Full(n) => {
            crate::log!(Warn, "run refused from {who}: {n} wait already");
            return http::error(
                s,
                429,
                &format!(
                    "{places} questions are running and {n} wait already: wait for one to \
                     finish, or cancel one. Settings, Limits has these numbers."
                ),
            );
        }
    };
    let id = crate::crypto::token()[..16].to_string();
    let lists = remove::Lists::of(&argv).filter(|_| state.deleting() && output == Output::Rows);
    let fields = fields.unwrap_or_else(|| fields_of(state, &argv));
    let ctl = run::RunCtl {
        kinds: run::kinds_select(&argv, &fields).filter(|_| output == Output::Rows),
        deletable: lists.map(|_| state.protected.read().unwrap().folders()),
        slot: Some(slot),
        cpu: Some(state.cpu.clone()),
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
    state
        .db
        .add_run(&key, &argv[0], outcome.rows as usize, outcome.code);
    Ok(())
}

fn done(s: &mut dyn Stream, r: Result<(), String>) -> std::io::Result<()> {
    match r {
        Ok(()) => http::json(s, 200, &serde_json::json!({})),
        Err(e) => http::error(s, 500, &e),
    }
}

/// Keeps a snippet as the user's own.
fn keep_snippet(
    state: &State,
    s: &mut dyn Stream,
    mut snippet: Snippet,
    replace: bool,
) -> std::io::Result<()> {
    if let Err(e) = snippet.prepare() {
        return http::error(s, 400, &e);
    }
    if let Err(e) = snippet.check(state.env.applets) {
        return http::error(s, 400, &e);
    }
    let key = format!("user:{}", snippet.id);
    match state.catalog().get(&key) {
        Some(crate::catalog::Entry { file: Some(f), .. }) => {
            let m = format!(
                "a snippet file has this id: change {} itself, or choose another name",
                f.display()
            );
            return http::error(s, 403, &m);
        }
        Some(_) if !replace => return http::error(s, 409, "a snippet with this id exists"),
        _ => {}
    }
    match state.db.save_snippet(&snippet.id, &snippet.to_yaml()) {
        Ok(()) => http::json(s, 200, &serde_json::json!({"key": key})),
        Err(e) => http::error(s, 500, &e),
    }
}

/// `POST /api/snippets {snippet, replace}`.
fn save_snippet(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    #[derive(serde::Deserialize)]
    struct Save {
        snippet: Snippet,
        #[serde(default)]
        replace: bool,
    }
    match serde_json::from_slice::<Save>(&req.body) {
        Ok(v) => keep_snippet(state, s, v.snippet, v.replace),
        Err(e) => http::error(s, 400, &format!("not a snippet: {e}")),
    }
}

/// `POST /api/snippets/import {text, replace}`: a snippet file, as text.
fn import_snippet(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    match Snippet::parse(body["text"].as_str().unwrap_or_default()) {
        Ok(sn) => keep_snippet(state, s, sn, body["replace"] == true),
        Err(e) => http::error(s, 400, &format!("not a snippet file: {e}")),
    }
}

fn delete_snippet(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    let q = query(&req.query);
    let key = q.get("key").cloned().unwrap_or_default();
    match state.catalog().get(&key) {
        Some(e) if e.own() => match state.db.delete_snippet(&e.snippet.id) {
            Ok(()) => {
                state.db.add_deleted(&serde_json::json!({"how": "permanent",
                    "what": "snippet", "path": e.snippet.title, "key": key}));
                http::json(s, 200, &serde_json::json!({}))
            }
            Err(e) => http::error(s, 500, &e),
        },
        Some(crate::catalog::Entry { file: Some(f), .. }) => {
            let m = format!("this snippet is a file: delete {} itself", f.display());
            http::error(s, 403, &m)
        }
        Some(_) => http::error(s, 403, "only your own snippets can be deleted"),
        None => http::error(s, 404, "no such snippet"),
    }
}

fn own_id(key: &str) -> &str {
    key.strip_prefix("user:").unwrap_or_default()
}

/// `GET /api/snippets/versions?key=user:my.x`: what the snippet was, newest first.
fn versions(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    let q = query(&req.query);
    let list: Vec<serde_json::Value> = state
        .db
        .versions(own_id(q.get("key").map_or("", String::as_str)))
        .into_iter()
        .filter(|v| !v.gone)
        .filter_map(|v| {
            let sn = Snippet::parse(&v.yaml).ok()?;
            Some(
                serde_json::json!({"version": v.version, "saved": v.saved, "title": sn.title,
                "command": sn.command}),
            )
        })
        .collect();
    http::json(s, 200, &serde_json::json!({"versions": list}))
}

/// `POST /api/snippets/restore {key, version}`: an earlier version becomes the newest; without
/// a version the last one, of a snippet that was deleted.
fn restore_snippet(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let list = state
        .db
        .versions(own_id(body["key"].as_str().unwrap_or_default()));
    let wanted = body["version"].as_i64();
    let v = list.iter().find(|v| wanted.is_none_or(|w| v.version == w));
    match v.map(|v| Snippet::parse(&v.yaml)) {
        Some(Ok(sn)) => keep_snippet(state, s, sn, wanted.is_some()),
        Some(Err(e)) => http::error(s, 400, &e),
        None => http::error(s, 404, "no such version"),
    }
}

/// `GET /api/settings`: the tree, and what is known of the server and its protected folders.
fn settings_page(state: &State) -> serde_json::Value {
    let mut v = state.settings.read().unwrap().tree();
    let bound = *state.bound.lock().unwrap();
    v["server"] = serde_json::json!({"address": format!("{}://{bound}/", state.scheme()),
        "port": bound.port(), "movable": state.movable, "started": state.started,
        "https": state.scheme() == "https", "https_open": state.https_open,
        "fingerprint": state.tls.read().unwrap().as_ref().and_then(|t| t.fingerprint.clone()),
        "pid": std::process::id(), "icon": state.icon, "version": env!("CARGO_PKG_VERSION")});
    v["protected"] = state.protected.read().unwrap().reasons();
    v["may_delete"] = state.may_delete.into();
    v
}

/// `POST /api/certificate`: makes gvnix's own certificate when there is none yet, and gives its
/// fingerprint, so that a person has seen it before the browser's warning.
fn certificate(state: &State, s: &mut dyn Stream) -> std::io::Result<()> {
    let _one = state.changing.lock().unwrap_or_else(|p| p.into_inner());
    let ip = state.bound.lock().unwrap().ip();
    match self_signed_tls(state.env, ip) {
        Ok(t) => http::json(s, 200, &serde_json::json!({"fingerprint": t.fingerprint})),
        Err(e) => http::error(s, 500, &e),
    }
}

/// `POST /api/settings {key, value}`; `null` is the default again.
fn change_setting(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let key = body["key"].as_str().unwrap_or_default();
    let Some(def) = settings::get(key) else {
        return http::error(s, 404, "no such setting");
    };
    let asked = body.get("value").filter(|v| !v.is_null());
    let value = match asked.map(|v| def.check(v)).transpose() {
        Ok(v) => v.filter(|v| !def.is_default(v)),
        Err(e) => return http::error(s, 400, &e),
    };
    let _one = state.changing.lock().unwrap_or_else(|p| p.into_inner());
    let mut changed = state.db.settings();
    match &value {
        Some(v) => changed.insert(key.to_string(), v.clone()),
        None => changed.remove(key),
    };
    let new = Values::new(changed);
    // what can go wrong comes before anything is kept
    let mut folders = None;
    if key == settings::PROTECTED {
        folders = match protected(state.env, &new.folders()) {
            Ok(p) => Some(p),
            Err(e) => return http::error(s, 400, &e),
        };
    }
    let mut moves = None;
    let old = *state.bound.lock().unwrap();
    if key == settings::PORT && state.movable && new.int(settings::PORT) as u16 != old.port() {
        let to = SocketAddr::new(old.ip(), new.int(settings::PORT) as u16);
        moves = match listen(to) {
            Ok(l) => Some((l, to)),
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                let by = who_has(&state.exe, to.port());
                return http::error(s, 409, &format!("port {} is used by {by}", to.port()));
            }
            Err(e) => return http::error(s, 409, &format!("port {}: {e}", to.port())),
        };
    }
    let https = new.get(settings::HTTPS) == true;
    let secures =
        key == settings::HTTPS && state.https_open && https != (state.scheme() == "https");
    let tls = match (secures && https)
        .then(|| self_signed_tls(state.env, old.ip()))
        .transpose()
    {
        Ok(t) => t,
        Err(e) => return http::error(s, 500, &e),
    };
    if let Err(e) = state.db.set(key, value.as_ref()) {
        return http::error(s, 500, &e);
    }
    *state.settings.write().unwrap() = new;
    if let Some(p) = folders {
        *state.protected.write().unwrap() = p;
    }
    if key == settings::CPU {
        let v = state.settings.read().unwrap();
        state.cpu.set(v.int(settings::CPU) as u32);
    }
    if key == settings::PORT {
        *state.notice.lock().unwrap() = None;
    }
    let later =
        key == settings::PORT && !state.movable || key == settings::HTTPS && !state.https_open;
    let mut answer = serde_json::json!({"later": later});
    if secures {
        *state.tls.write().unwrap() = tls;
        state.tell();
        answer["goto"] = format!("{}://{old}/", state.scheme()).into();
        return http::json(s, 200, &answer);
    }
    let Some((l, to)) = moves else {
        return http::json(s, 200, &answer);
    };
    answer["goto"] = format!("{}://{to}/", state.scheme()).into();
    *state.bound.lock().unwrap() = to;
    *state.next.lock().unwrap_or_else(|p| p.into_inner()) = Some(l);
    state.tell();
    let r = http::json(s, 200, &answer);
    // the loop that accepts connections looks at `next` after each one
    let _ = TcpStream::connect_timeout(&old, Duration::from_secs(2));
    r
}

/// `DELETE /api/stored?what=unfinished` (what is left of indexes and snapshots that were cut
/// off) or `=questions` (the log of them).
fn tidy(state: &State, s: &mut dyn Stream, req: &Request) -> std::io::Result<()> {
    let q = query(&req.query);
    match (q.get("what").map(String::as_str), &state.env.gvnix_home) {
        (Some("questions"), _) => done(s, state.db.forget_runs()),
        (Some("unfinished"), Some(h)) => match crate::stored::delete_unfinished(h) {
            Ok(gone) => {
                state.db.add_deleted(&serde_json::json!({"how": "permanent",
                    "what": "unfinished", "size": gone["bytes"],
                    "path": format!("snapshots and indexes ({})", gone["files"])}));
                http::json(s, 200, &gone)
            }
            Err(e) => http::error(s, 500, &e),
        },
        _ => http::error(s, 400, "what: unfinished or questions"),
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
    let home = env.gvnix_home.as_deref();
    let own = home.map(Db::snippets_in).unwrap_or_default();
    let c = Catalog::load(home, &own, env.applets);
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
                kinds: None,
                slot: None,
                cpu: None,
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
