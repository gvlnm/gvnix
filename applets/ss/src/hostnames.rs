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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Ss;
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::net::IpAddr;
    use std::str::FromStr;
    use std::sync::Arc;

    /// The crate's own fixtures, by absolute path: an in-process run's cwd is the crate
    /// directory, but a hook path that does not depend on it cannot drift.
    fn fx(name: &str) -> String {
        format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    fn ctx(env: &[(&str, &str)]) -> RunCtx {
        let mut e: BTreeMap<OsString, OsString> = BTreeMap::new();
        for (k, v) in env {
            e.insert((*k).into(), (*v).into());
        }
        RunCtx::new(
            ".".into(),
            e,
            0,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
    }

    fn ip(t: &str) -> IpAddr {
        IpAddr::from_str(t).expect("an address literal")
    }

    /// `tests/fixtures/hosts`, which holds every shape a real `/etc/hosts` does.
    fn fixture() -> HostNames {
        HostNames::load(&ctx(&[("GVNIX_TEST_ETC_HOSTS", &fx("hosts"))]))
    }

    #[test]
    fn a_line_gives_its_address_the_first_name_the_line_gives() {
        let h = fixture();
        assert_eq!(h.name(ip("127.0.0.1")), Some("loop4")); // `second.name` is the second line
        assert_eq!(h.name(ip("::1")), Some("loop6"));
        assert_eq!(h.name(ip("2001:db8::1")), Some("docs.example"));
        // `%eth0` names the interface the address is scoped to; it is not part of the address.
        assert_eq!(h.name(ip("fe80::2")), Some("scoped.example"));
    }

    #[test]
    fn what_is_not_a_mapping_names_nothing() {
        let h = fixture();
        // A `!` line is a named-address query record (BIND's), not an address-to-name line.
        assert_eq!(h.name(ip("127.0.0.2")), None);
        // A line with an address and no name.
        assert_eq!(h.name(ip("192.0.2.7")), None);
        // An address no line carries.
        assert_eq!(h.name(ip("198.51.100.4")), None);
        // A comment line and a blank line are not lines at all.
        assert_eq!(h.by_addr.len(), 6);
    }

    #[test]
    fn an_ipv4_mapped_address_borrows_the_v4_names() {
        let h = fixture();
        // The recording's dual-stack sockets carry `[::ffff:127.0.0.1]`; ss resolves them
        // under the name the v4 address has.
        assert_eq!(h.name(ip("::ffff:127.0.0.1")), Some("loop4"));
        // A mapped address written out in v6 form is keyed as v6, and found that way when
        // the unmapped lookup comes up empty.
        assert_eq!(h.name(ip("::ffff:127.0.0.3")), Some("mapped4"));
        assert_eq!(h.name(ip("127.0.0.3")), None);
    }

    #[test]
    fn a_hosts_file_that_is_not_there_names_nothing() {
        let h = HostNames::load(&ctx(&[("GVNIX_TEST_ETC_HOSTS", "/nonexistent/hosts")]));
        assert_eq!(h.name(ip("127.0.0.1")), None);
        assert_eq!(h.name(ip("::1")), None);
    }

    /// A dump of `args` over the recording, with `GVNIX_TEST_ETC_HOSTS` set to `hosts`:
    /// the fixture network, so the addresses are the recording's.
    fn dump(args: &[&str], hosts: &str) -> Vec<Vec<String>> {
        let env = [
            ("GVNIX_TEST_NETLINK", fx("net.txt")),
            ("GVNIX_TEST_ETC_SERVICES", fx("services")),
            ("GVNIX_TEST_CGROUP", fx("cgroups")),
            ("GVNIX_TEST_ETC_HOSTS", hosts.to_string()),
            ("COLUMNS", "200".to_string()),
        ];
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let out = gvnix_applet_api::testing::run_env::<Ss>(args, b"", &env);
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        ); // lint: allow(lossy) a failure message
        // The fields of every data row, padding aside.
        String::from_utf8_lossy(&out.stdout) // lint: allow(lossy) the table is ASCII by construction
            .lines()
            .skip(1)
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.split_whitespace().map(String::from).collect())
            .collect()
    }

    /// `[::ffff:127.0.0.1]:2222` and `127.0.0.1:2222` both read `loop4:2222` under `-r`;
    /// `*` and `[::]` have no name to find.
    fn named(field: &str) -> String {
        for (addr, name) in [("[::ffff:127.0.0.1]", "loop4"), ("127.0.0.1", "loop4")] {
            if let Some(rest) = field.strip_prefix(addr) {
                return format!("{name}{rest}");
            }
        }
        field.to_string()
    }

    #[test]
    fn r_prints_the_name_a_hosts_file_gives_the_address() {
        let no_hosts = "/nonexistent/hosts";
        let numeric = dump(&["-t", "-a", "-n"], no_hosts);
        let resolved = dump(&["-t", "-a", "-n", "-r"], &fx("hosts"));
        assert_eq!(numeric.len(), 4);
        // The address part of a field becomes the name the hosts file gives it; the `:port`
        // and the rest of the row are what they were.
        let want: Vec<Vec<String>> = numeric
            .iter()
            .map(|r| r.iter().map(|f| named(f)).collect())
            .collect();
        assert_eq!(resolved, want);
        assert!(
            want.iter()
                .any(|r| r.iter().any(|f| f == "loop4:2222" || f == "loop4:46488")),
            "{want:?}"
        );
        assert!(
            !resolved
                .iter()
                .flatten()
                .any(|f| f.contains("127.0.0.1") || f.contains("::ffff:")),
            "{resolved:?}"
        );
    }

    #[test]
    fn an_absent_hosts_file_leaves_every_address_numeric() {
        // `-r` with the hook pointing at nothing changes nothing: `load` came back empty
        // rather than falling back to `/etc/hosts`.
        let no_hosts = "/nonexistent/hosts";
        assert_eq!(
            dump(&["-t", "-a", "-n"], no_hosts),
            dump(&["-t", "-a", "-n", "-r"], no_hosts)
        );
    }

    #[test]
    fn with_no_hook_the_hosts_of_the_host_are_read() {
        // No GVNIX_TEST_ETC_HOSTS at all: the reader opens the host's `/etc/hosts`. Which
        // names the host keeps there is not this test's business; that only the address a
        // field names can change is.
        let env = [("GVNIX_TEST_NETLINK", fx("net.txt"))];
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let table = |args: &[&str]| -> Vec<Vec<String>> {
            let out = gvnix_applet_api::testing::run_env::<Ss>(args, b"", &env);
            assert_eq!(out.code, 0);
            String::from_utf8_lossy(&out.stdout) // lint: allow(lossy) the table is ASCII by construction
                .lines()
                .skip(1)
                .filter(|l| !l.trim().is_empty())
                .map(|l| l.split_whitespace().map(String::from).collect())
                .collect()
        };
        let (n, r) = (table(&["-t", "-a", "-n"]), table(&["-t", "-a", "-n", "-r"]));
        assert_eq!(n.len(), 4);
        assert_eq!(n.len(), r.len());
        for (a, b) in n.iter().zip(&r) {
            assert_eq!(&a[..3], &b[..3], "{a:?} vs {b:?}"); // State, Recv-Q, Send-Q
            for (x, y) in a[3..].iter().zip(&b[3..]) {
                assert_eq!(x.rsplit(':').next(), y.rsplit(':').next(), "{a:?} vs {b:?}");
            }
        }
    }
}
