//! `gvnix serve` (docs/ideas/web-local.md, "The 0.1 playground", owner 2026-12-12): a page
//! for people who do not use a terminal. Snippets (one read-only command with a form of
//! typed parameters) in a tree, the parameters above, the result as a table below.
//!
//! - Loopback (default `127.0.0.1:8090`): a random token, printed once in the URL.
//! - Another address: a password (`serve.password_hash` in config.yml, written by
//!   `--set-password`) and HTTPS: `serve.tls`, else a self-signed certificate made once in
//!   `$GVNIX_HOME/serve/tls` (owner 2026-12-12); plain HTTP only with `--insecure-http`.
//! - Refuses to run as root unless `--allow-root`.
//! - Every command runs as a child gvnix under a read-only policy ([`run::READ_ONLY_POLICY`]).

pub mod snippets;

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod activity;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod alone;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod catalog;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
pub mod crypto;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod db;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod filter;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod http;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod indexes;
/// A build without the server fills snippets (its tests do), but has no indexes.
#[cfg(not(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
)))]
mod indexes {
    pub fn argument(_name: Option<&str>) -> Result<String, String> {
        Err("this gvnix has no file indexes".into())
    }
}
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
pub mod log;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod queue;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod remove;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod run;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod server;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod settings;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod snaps;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod stored;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod terminals;

pub use snippets::Applets;

pub const USAGE: &str = "\
usage: gvnix serve [--address HOST[:PORT]] [--require-password] [--https] [--logs LEVEL] [--open] [--tray] [--allow-root] [--insecure-http]
       gvnix serve --set-password
       gvnix serve --check [--run]

The playground page: snippets of read-only commands with a form, results as a table.
There is one server for each user; when it runs already, --open opens its page.
  --address HOST[:PORT]  where to listen (default 127.0.0.1 and the port in the page's
                         settings, 8090 unless changed; PORT alone: 127.0.0.1:PORT).
                         Another address than loopback needs a password (--set-password)
                         and TLS (serve.tls in config.yml)
  --logs LEVEL           what the server does, on stderr: error, warn (the default),
                         info (every run's start and end, cancels), debug (every request)
  --open                 open the page in your browser (xdg-open or wslview on Linux,
                         open on macOS, the default browser on Windows); the address is
                         printed as well
  --tray                 for gvnix's icon, which starts the server: the first line out is
                         `ready ADDRESS`, the line `open` on stdin opens the page, `settings`
                         opens its settings, and the end of stdin stops the server and its
                         commands. When its port is taken it uses a free one, and while
                         another server of this user runs it opens the page of that one
  --https                HTTPS on loopback too (off this computer it always is, with
                         serve.tls or a self-signed certificate made in
                         $GVNIX_HOME/serve/tls)
  --require-password     sign in with the password even on loopback (a computer shared by
                         several people)
  --allow-root           run even as root (refused by default)
  --insecure-http        another address without TLS: the password crosses the network
                         in clear (warned on every start)
  --set-password         ask for the password and write its hash to config.yml
  --check                check every snippet (built in, yours, signed public) and say what
                         is wrong; with --run, also run each with its default values
";

#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    pub address: String,
    /// `--address` was given: the port in the settings does not count.
    pub address_given: bool,
    pub allow_root: bool,
    pub insecure_http: bool,
    pub set_password: bool,
    pub check: bool,
    pub run: bool,
    pub require_password: bool,
    pub https: bool,
    /// `--logs LEVEL`: 0 error, 1 warn (default), 2 info, 3 debug.
    pub logs: u8,
    /// `--open`: open the page in the browser after the server listens.
    pub open: bool,
    /// Started by the icon: see `--tray` in [`USAGE`].
    pub tray: bool,
}

pub const DEFAULT_PORT: u16 = 8090;

fn log_level(s: &str) -> Result<u8, String> {
    match s {
        "error" => Ok(0),
        "warn" => Ok(1),
        "info" => Ok(2),
        "debug" => Ok(3),
        _ => Err(format!("--logs {s:?}: one of error, warn, info, debug")),
    }
}

pub fn parse_args(args: &[String]) -> Result<Option<Args>, String> {
    let mut a = Args {
        address: format!("127.0.0.1:{DEFAULT_PORT}"),
        address_given: false,
        allow_root: false,
        insecure_http: false,
        set_password: false,
        check: false,
        run: false,
        require_password: false,
        https: false,
        logs: 1,
        open: false,
        tray: false,
    };
    let mut it = args.iter();
    while let Some(w) = it.next() {
        match w.as_str() {
            "--help" | "-h" => return Ok(None),
            "--allow-root" => a.allow_root = true,
            "--insecure-http" => a.insecure_http = true,
            "--set-password" => a.set_password = true,
            "--check" => a.check = true,
            "--require-password" => a.require_password = true,
            "--https" => a.https = true,
            "--open" => a.open = true,
            "--tray" => a.tray = true,
            "--logs" => {
                a.logs = log_level(it.next().ok_or("option '--logs' requires an argument")?)?;
            }
            s if s.starts_with("--logs=") => a.logs = log_level(&s["--logs=".len()..])?,
            "--run" => a.run = true,
            "--address" => {
                a.address = it
                    .next()
                    .ok_or("option '--address' requires an argument")?
                    .clone();
            }
            s if s.starts_with("--address=") => a.address = s["--address=".len()..].to_string(),
            s => return Err(format!("unrecognized argument '{s}'")),
        }
    }
    if a.run && !a.check {
        return Err("--run goes with --check".into());
    }
    a.address = normalize_address(&a.address)?;
    a.address_given = args.iter().any(|w| w.starts_with("--address"));
    Ok(Some(a))
}

/// `HOST:PORT` from `HOST`, `PORT`, `:PORT`, `HOST:PORT` or `[V6]:PORT`.
pub fn normalize_address(s: &str) -> Result<String, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("an empty --address".into());
    }
    if let Ok(p) = s.parse::<u16>() {
        return Ok(format!("127.0.0.1:{p}"));
    }
    if let Some(p) = s.strip_prefix(':').filter(|p| !p.contains(':')) {
        let p: u16 = p.parse().map_err(|_| format!("bad port in {s:?}"))?;
        return Ok(format!("127.0.0.1:{p}"));
    }
    if s.starts_with('[') {
        return Ok(if s.contains("]:") {
            s.to_string()
        } else {
            format!("{s}:{DEFAULT_PORT}")
        });
    }
    match s.rsplit_once(':') {
        // a bare IPv6 address has several colons
        Some((h, p)) if !h.contains(':') => {
            p.parse::<u16>().map_err(|_| format!("bad port in {s:?}"))?;
            Ok(s.to_string())
        }
        Some(_) => Ok(format!("[{s}]:{DEFAULT_PORT}")),
        None => Ok(format!("{s}:{DEFAULT_PORT}")),
    }
}

/// What the server needs from the rest of gvnix.
pub struct Env<'a> {
    pub config: &'a gvnix_runner::config::ServeConfig,
    /// The config.yml found (for `--set-password`), and where to write one when there is none.
    pub config_file: Option<std::path::PathBuf>,
    pub gvnix_home: Option<std::path::PathBuf>,
    pub home: Option<String>,
    /// `GVNIX_RESTRICT_POLICY` as the server found it (merged into every run's).
    pub restrict: Option<String>,
    pub applets: &'a (dyn Applets + Sync),
    /// The policies' word on deleting a file (`gvnix.serve.delete`), noted in the audit logs.
    pub may_delete: &'a (dyn Fn(&std::path::Path) -> Result<(), String> + Sync),
    /// The same for a terminal that the page opens, and the shell in it (`gvnix.serve.terminal`).
    pub may_start: &'a (dyn Fn(&std::path::Path) -> Result<(), String> + Sync),
}

/// `gvnix serve ARGS`; the exit status.
pub fn main(args: &[String], env: &Env) -> u8 {
    let a = match parse_args(args) {
        Ok(Some(a)) => a,
        Ok(None) => {
            print!("{USAGE}");
            return 0;
        }
        Err(e) => {
            eprintln!("gvnix: serve: {e}\n{USAGE}");
            return 2;
        }
    };
    #[cfg(any(
        target_os = "linux",
        all(any(target_os = "macos", windows), feature = "desktop")
    ))]
    {
        server::main(&a, env)
    }
    #[cfg(not(any(
        target_os = "linux",
        all(any(target_os = "macos", windows), feature = "desktop")
    )))]
    {
        let _ = (a, env);
        eprintln!(
            "gvnix: serve: not in this build (Linux has it; for macOS and Windows build gvnix with --features desktop)"
        );
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for (i, o) in [
            ("8091", "127.0.0.1:8091"),
            (":8091", "127.0.0.1:8091"),
            ("0.0.0.0", "0.0.0.0:8090"),
            ("0.0.0.0:9000", "0.0.0.0:9000"),
            ("myhost", "myhost:8090"),
            ("[::1]", "[::1]:8090"),
            ("[::]:9000", "[::]:9000"),
            ("::1", "[::1]:8090"),
        ] {
            assert_eq!(normalize_address(i).unwrap(), o, "{i}");
        }
        assert!(normalize_address("host:x").is_err());
    }

    #[test]
    fn args() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let a = parse_args(&s(&["--address", "0.0.0.0", "--allow-root"]))
            .unwrap()
            .unwrap();
        assert_eq!(a.address, "0.0.0.0:8090");
        assert!(a.allow_root && !a.insecure_http);
        assert_eq!(
            parse_args(&s(&[])).unwrap().unwrap().address,
            "127.0.0.1:8090"
        );
        assert!(parse_args(&s(&["--nope"])).is_err());
        assert!(parse_args(&s(&["--help"])).unwrap().is_none());
    }

    #[test]
    fn logs_levels() {
        let p = |v: &[&str]| parse_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(p(&[]).unwrap().unwrap().logs, 1, "warn by default");
        assert_eq!(p(&["--logs", "info"]).unwrap().unwrap().logs, 2);
        assert_eq!(p(&["--logs=debug"]).unwrap().unwrap().logs, 3);
        assert_eq!(p(&["--logs", "error"]).unwrap().unwrap().logs, 0);
        assert!(p(&["--logs", "loud"]).unwrap_err().contains("one of error"));
        assert!(p(&["--logs"]).is_err());
        assert!(!p(&[]).unwrap().unwrap().open);
        assert!(p(&["--open"]).unwrap().unwrap().open);
    }
}
