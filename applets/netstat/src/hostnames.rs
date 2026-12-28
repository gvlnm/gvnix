//! `/etc/hosts`: with `-r` ss turns an address back into a name (`resolve_host_name` →
//! `getnameinfo`, ss.c), and glibc's resolver answers from this file before any DNS query
//! (`nsswitch.conf: hosts: files dns`). The core has no resolver API, so ss reads the file
//! itself — which is the whole answer for a name that lives in `/etc/hosts`, and a documented
//! gap for one that only a nameserver knows (NOTES.md).

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;

use gvnix_applet_api::RunCtx;

/// The file, indexed by address.
#[derive(Default)]
pub struct HostNames {
    by_addr: HashMap<IpAddr, String>,
}

impl HostNames {
    pub fn load(ctx: &RunCtx) -> HostNames {
        let mut v = HostNames::default();
        // Test hook beside `GVNIX_TEST_ETC_SERVICES`: `GVNIX_TEST_ETC_HOSTS=FILE` (relative to
        // the run's cwd) stands in for `/etc/hosts`, so a golden resolves the same names the
        // recording was made with, on any host.
        let file = match ctx.env("GVNIX_TEST_ETC_HOSTS") {
            Some(v) => PathBuf::from(v),
            None => gvnix_applet_api::etc_file("hosts"),
        };
        let Some(text) = crate::services::read_text(ctx, &file) else {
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
            let (Some(addr), Some(name)) = (it.next(), it.next()) else {
                continue;
            };
            // hosts(5): a `!` line marks a query, not a mapping. The address may carry an
            // interface for a link-local IPv6 form, which the resolver drops.
            if addr.starts_with('!') {
                continue;
            }
            let addr = addr.split('%').next().unwrap_or(addr);
            if let Ok(a) = addr.parse::<IpAddr>() {
                // getnameinfo answers the canonical name: the first on the line.
                v.by_addr.entry(a).or_insert_with(|| name.to_string());
            }
        }
        v
    }

    /// `getnameinfo`'s answer for a socket's address. A v4-mapped IPv6 socket is looked up
    /// as the IPv4 address it maps, because that is how ss's `format_host` hands it over.
    pub fn name(&self, a: IpAddr) -> Option<&str> {
        let unmapped = match a {
            IpAddr::V6(v) => v.to_ipv4_mapped().map_or(a, IpAddr::V4),
            o => o,
        };
        self.by_addr
            .get(&unmapped)
            .or_else(|| self.by_addr.get(&a))
            .map(String::as_str)
    }
}
