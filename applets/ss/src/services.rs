//! `/etc/services`: ss resolves a non-numeric, non-ephemeral port with `getservbyport`
//! (`resolve_service`, ss.c:1530) and a service name in a filter with `getservbyname`.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use gvnix_applet_api::RunCtx;

/// A small text file through the run's [`AuthFs`], as `cat` would read it.
pub fn read_text(ctx: &RunCtx, p: &Path) -> Option<String> {
    let mut h = ctx.fs().open_read(p).ok()?;
    let mut s = String::new();
    h.read_to_string(&mut s).ok()?;
    Some(s)
}

/// The names `/etc/services` always carries, used where no file can be read: a filter is
/// parsed before the run stage, so it has no `RunCtx` and no filesystem.
const BUILTIN: &[(&str, u16, &str)] = &[
    ("ftp", 21, "tcp"),
    ("ssh", 22, "tcp"),
    ("telnet", 23, "tcp"),
    ("smtp", 25, "tcp"),
    ("domain", 53, "udp"),
    ("domain", 53, "tcp"),
    ("http", 80, "tcp"),
    ("pop3", 110, "tcp"),
    ("sunrpc", 111, "udp"),
    ("ntp", 123, "udp"),
    ("netbios-ssn", 139, "tcp"),
    ("imap", 143, "tcp"),
    ("https", 443, "tcp"),
    ("syslog", 514, "udp"),
    ("sip", 5060, "udp"),
];

/// The file, indexed both ways: `(port, proto) -> name` for the printout, `name -> port`
/// for a `sport`/`dport` condition.
#[derive(Default)]
pub struct Services {
    by_port: HashMap<(u16, String), String>,
    by_name: HashMap<String, u16>,
}

impl Services {
    pub fn load(ctx: &RunCtx) -> Services {
        let mut v = Services::default();
        // Test hook beside `GVNIX_TEST_NETLINK`/`GVNIX_TEST_PROC` and ip's
        // `GVNIX_TEST_IPROUTE2_DIR`: `GVNIX_TEST_ETC_SERVICES=FILE` (relative to the run's
        // cwd) stands in for `/etc/services`, so a golden names the same services as the
        // recording was made with, on any host.
        let file = match ctx.env("GVNIX_TEST_ETC_SERVICES") {
            Some(v) => PathBuf::from(v),
            None => gvnix_applet_api::etc_file("services"),
        };
        let Some(text) = read_text(ctx, &file) else {
            return v;
        };
        for line in text.split('\n') {
            let Some(rest) = line
                .split('#')
                .next()
                .map(str::trim)
                .filter(|t| !t.is_empty())
            else {
                continue;
            };
            let mut it = rest.split_whitespace();
            let (Some(name), Some(pp)) = (it.next(), it.next()) else {
                continue;
            };
            if let Some((p, proto)) = pp.split_once('/')
                && let Ok(n) = p.parse::<u16>()
            {
                v.by_port
                    .entry((n, proto.to_ascii_lowercase()))
                    .or_insert_with(|| name.to_string());
                // `getservbyname(name, NULL)` answers the FIRST line that names it, any
                // protocol, so `or_insert` rather than `insert`.
                v.by_name.entry(name.to_ascii_lowercase()).or_insert(n);
            }
        }
        v
    }

    /// `getservbyport(port, proto)`: the first name on the line, as glibc answers.
    pub fn name(&self, port: u16, proto: &str) -> Option<String> {
        self.by_port
            .get(&(port, proto.to_ascii_lowercase()))
            .cloned()
    }

    /// `getservbyname(name, NULL)`, which is how ss reads a `sport`/`dport` value: any
    /// protocol. [`port_number`]'s built-in list stands in for a name no line carries.
    pub fn number(&self, name: &str) -> Option<u16> {
        self.by_name
            .get(&name.to_ascii_lowercase())
            .copied()
            .or_else(|| port_number(name))
    }
}

/// `getservbyname` for the names in [`BUILTIN`].
pub fn port_number(name: &str) -> Option<u16> {
    let n = name.to_ascii_lowercase();
    BUILTIN
        .iter()
        .find(|(nm, _, _)| *nm == n)
        .map(|(_, p, _)| *p)
}
