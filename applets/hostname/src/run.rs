use gvnix_applet_api::prelude::*;

use crate::args::{Display, Type, USAGE, version_text};

pub fn run(
    a: &crate::args::HostnameArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // A getopt fault: `hostname: <message>` on stderr, the usage text on stdout, exit
    // 255 (`case '?': usage(stdout)`, hostname.c:503-505; glibc's own message is on
    // stderr, measured: `gnu-run hostname -- -x`). The operand takes hyphen values, so
    // the core's getopt model never answers for these; `args::scan` found the fault.
    if let Some(msg) = &a.fault {
        let _ = io.err().bytes(format!("hostname: {msg}\n").as_bytes());
        let _ = io.err().flush();
        let _ = io.out().bytes(USAGE.as_bytes());
        let _ = io.out().flush();
        return Ok(Status::code(255));
    }

    // `-h`/`--help`: the usage text on stdout, exit 255 (glibc's `usage()` ends in
    // `exit(-1)`); `-V`/`--version`: the core's version text on stdout, exit 0 (§7 pitfall 4).
    match a.display {
        Some(Display::Help) => {
            let _ = io.out().bytes(USAGE.as_bytes());
            let _ = io.out().flush();
            return Ok(Status::code(255));
        }
        Some(Display::Version) => {
            let _ = io.out().bytes(version_text().as_bytes());
            let _ = io.out().flush();
            return Ok(Status::OK);
        }
        None => {}
    }

    // The name to set: from `-F FILE`, else the first operand (§3: setting is out of
    // scope, so the reference's not-root message is what a stage gets). The reference
    // reads the file first (hostname.c:510-520): a missing one is `err(1, NULL)` before
    // any clash check, unless `-b` falls back to the current name.
    enum Source {
        /// An existing `-F` file: contents unknown to a stage, never read.
        File,
        /// A name the stage knows: an operand, or `-b`'s fallback.
        Known(OsString),
    }
    let mut source: Option<Source> = None;
    if let Some(_f) = &a.file {
        if !a.file_exists && !a.boot {
            return Err(RunError::Io(std::io::Error::from_raw_os_error(
                2, /* ENOENT */
            )));
        }
        // From here on the reference's `name` is non-NULL, so a name operand clashes:
        // the whole usage on stderr, exit 255 (hostname.c:522-524 `usage(stderr)`).
        if !a.operands.is_empty() {
            let _ = io.err().bytes(USAGE.as_bytes());
            let _ = io.err().flush();
            return Ok(Status::code(255));
        }
        if !a.file_exists {
            // `-b` and a file that is not there: the current name, `localhost` when that
            // is empty or `(none)` (hostname.c:512-518).
            let cur = String::from_utf8_lossy(&current_name(ctx)?).into_owned();
            source = Some(Source::Known(OsString::from(
                if cur.is_empty() || cur == "(none)" {
                    "localhost"
                } else {
                    &cur
                },
            )));
        } else {
            source = Some(Source::File);
        }
    } else if let Some(op) = a.operands.first() {
        source = Some(Source::Known(op.clone()));
        if a.operands.len() > 1 {
            let _ = io.err().bytes(USAGE.as_bytes());
            let _ = io.err().flush();
            return Ok(Status::code(255));
        }
    }

    // Once there is a name to set — an operand, an existing `-F` file, or `-b`'s fallback
    // for a missing one — a type other than the default and NIS is a usage error in the
    // reference: the whole usage text on stderr, nothing on stdout, exit 255 (measured on
    // /usr/bin/hostname 3.23 as a normal user, review round 1: `-s newname`, `newname -s`,
    // `-f -F FILE`, `-b -s -F MISSING`, `-s ''`, …, 15 combinations, all 255). The clash
    // answers before the trim and the `check_name`, so `-s ''` is the usage text, not
    // `the specified hostname is invalid`; `-y` stays the NIS refusal, and the missing
    // `-F` ENOENT and `-V`/`-h` above still come first.
    if source.is_some() && !matches!(a.kind, Type::Default | Type::Nis) {
        let _ = io.err().bytes(USAGE.as_bytes());
        let _ = io.err().flush();
        return Ok(Status::code(255));
    }

    match source {
        Some(Source::File) => set_name(None, a.kind, ctx),
        Some(Source::Known(name)) => set_name(Some(&name), a.kind, ctx),
        None => show_name(a.kind, ctx, io),
    }
}

/// `set_name`'s DEFAULT and NIS branches (hostname.c:208-249), minus `sethostname(2)`,
/// which a stage never performs (§3): not root, the reference's refusal; root, gvnix's
/// own "not supported yet". `name` is the name when it is known — an operand, or `-b`'s
/// fallback; `None` for an existing `-F` file, whose contents a stage never reads, so
/// the trim and the check have nothing to work on (NOTES.md).
fn set_name(name: Option<&OsStr>, kind: Type, ctx: &mut RunCtx) -> Result<Status, RunError> {
    if kind == Type::Nis {
        // §3: NIS is out of scope (the reference would `setdomainname(2)`).
        return Err(RunError::Other("NIS is not supported".into()));
    }
    // The whitespace trim and the RFC 1035 check run before the syscall, so they answer
    // even as root (hostname.c:216-223) — for the names the stage knows.
    if let Some(name) = name {
        // lint: allow(lossy) the lossy name feeds only the trim and the RFC 1035 check and the errors they raise; the name itself is never echoed (the set paths always answer with a fixed message)
        let lossy = name.to_string_lossy();
        let trimmed = trim_spaces(lossy.as_bytes());
        if !check_name(trimmed) {
            return Err(RunError::Other("the specified hostname is invalid".into()));
        }
    }
    let root = ctx.process_ids().map(|ids| ids.euid == 0).unwrap_or(false);
    if root {
        Err(RunError::Other(
            "setting the host name is not supported yet".into(),
        ))
    } else {
        Err(RunError::Other(
            "you must be root to change the host name".into(),
        ))
    }
}

/// `show_name` (hostname.c:252-392), with the resolver behind `RunCtx::net_resolve`
/// (§1): `-f`, `-d`, `-i` print the resolved name, canonical name and addresses;
/// `-A` reverse-resolves every interface address (no reverse API yet — NOTES.md);
/// `-I` reads the interfaces themselves.
fn show_name(kind: Type, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    match kind {
        Type::Default => {
            io.out().bytes(&current_name(ctx)?);
            io.out().bytes(b"\n");
        }
        Type::Short => {
            let n = current_name(ctx)?;
            let end = n.iter().position(|b| *b == b'.').unwrap_or(n.len());
            io.out().bytes(&n[..end]);
            io.out().bytes(b"\n");
        }
        Type::Dns | Type::Fqdn | Type::Ip | Type::Alias => {
            let name = current_name(ctx)?;
            let name_s = String::from_utf8_lossy(&name).into_owned();
            // glibc's `getaddrinfo(p, NULL, &hints)` (hostname.c:355-357): the errors are
            // the resolver's own (`errx(1, "%s", gai_strerror(ret))`, §7 pitfall 2).
            let addrs = match ctx.net_resolve(&name_s, 0) {
                Ok(v) => v,
                Err(e) => return Err(RunError::Other(resolve_fail_text(&e))),
            };
            match kind {
                // `res->ai_canonname` — gvnix has no canonical-name API, so the name as
                // given stands in (NOTES.md deviation).
                Type::Fqdn => {
                    io.out().bytes(name_s.as_bytes());
                    io.out().bytes(b"\n");
                }
                // `strchr(res->ai_canonname, '.')`: nothing at all when there is no dot
                // (hostname.c:381-383 prints only under `if (p != NULL)`).
                Type::Dns => {
                    if let Some(i) = name_s.bytes().position(|b| b == b'.') {
                        io.out().bytes(&name_s.as_bytes()[i + 1..]);
                        io.out().bytes(b"\n");
                    }
                }
                Type::Ip => {
                    // `getnameinfo(..., NI_NUMERICHOST)` per resolved address, a space
                    // between them and none at the end (hostname.c:359-377).
                    let mut s = String::new();
                    for (i, sa) in addrs.iter().enumerate() {
                        if i > 0 {
                            s.push(' ');
                        }
                        s.push_str(&sa.ip().to_string());
                    }
                    io.out().bytes(s.as_bytes());
                    io.out().bytes(b"\n");
                }
                // ALIAS: `gethostbyname`'s alias list; the API has none, and the reference
                // prints an empty line for a resolver without aliases (§2, NOTES.md).
                Type::Alias => {
                    io.out().bytes(b"\n");
                }
                // `kind` is one of the four the outer match matched on; the empty arm
                // stands in for the impossible one (04 §7).
                _ => {}
            }
        }
        // `-A`: every interface address reverse-resolved (`NI_NAMEREQD`, untranslatable
        // addresses skipped, hostname.c:284-315). A stage has no reverse lookup, so no
        // address ever translates and the line stays empty — what the reference prints in
        // the container (§7 pitfall 3's neighbour).
        Type::AllFqdns => {
            io.out().bytes(b"\n");
        }
        Type::AllIps => {
            // The same walk as the reference (`getifaddrs`: skip interfaces without an
            // address, the loopback and the ones that are not UP; IPv6 link-local and
            // multicast link-local addresses), with the trailing space (§7 pitfall 3)
            // and `getnameinfo(..., NI_NUMERICHOST)` per address.
            //
            // The order is glibc's `getifaddrs`, not the kernel's netlink dump: glibc
            // answers the IPv4 addresses first (in ifindex order) and the IPv6 ones
            // after (measured in the netdiff container: `10.9.0.1 10.9.0.2 10.10.0.2
            // 10.10.0.1 2001:db8:9::1`), so the walk collects the two families apart
            // and prints the v4 group before the v6 one.
            let links = ctx.links()?;
            let addrs = ctx.addrs()?;
            let mut v4: Vec<String> = Vec::new();
            let mut v6: Vec<String> = Vec::new();
            for link in &links {
                if link.flags & IFF_LOOPBACK != 0 || link.flags & IFF_UP == 0 {
                    continue;
                }
                for a in addrs.iter().filter(|a| a.ifindex == link.ifindex) {
                    if a.family != AF_INET && a.family != AF_INET6 {
                        continue;
                    }
                    if a.family == AF_INET6
                        && a.local
                            .is_some_and(|ip| is_v6_link_local(&ip) || is_v6_mc_link_local(&ip))
                    {
                        continue;
                    }
                    if let Some(ip) = a.local {
                        let s = ip.to_string();
                        if a.family == AF_INET {
                            v4.push(s);
                        } else {
                            v6.push(s);
                        }
                    }
                }
            }
            let mut s = String::new();
            for ip in v4.into_iter().chain(v6) {
                s.push_str(&ip);
                s.push(' ');
            }
            s.push('\n');
            let _ = io.out().bytes(s.as_bytes());
        }
        // §3: NIS (`-y`) is out of scope.
        Type::Nis => {
            return Err(RunError::Other("NIS is not supported".into()));
        }
    }
    let _ = io.out().flush();
    Ok(Status::OK)
}

/// `gethostname`'s nodename: `uname`'s reading (§1).
fn current_name(ctx: &mut RunCtx) -> Result<Vec<u8>, RunError> {
    Ok(ctx.uname()?.nodename)
}

/// hostname 3.23's `check_name` (hostname.c:186-206): RFC 1035 §2.3.1 — an alphanumeric
/// first and last, then alphanumeric, `-` and `.`, with no `-` beside a `.` and no `..`.
fn check_name(name: &[u8]) -> bool {
    let len = name.len();
    if len == 0 || !name[0].is_ascii_alphanumeric() || !name[len - 1].is_ascii_alphanumeric() {
        return false;
    }
    for i in 0..len {
        if !name[i].is_ascii_alphanumeric() && name[i] != b'-' && name[i] != b'.' {
            return false;
        }
        if name[i] == b'-'
            && ((i > 0 && name[i - 1] == b'.') || (i + 1 < len && name[i + 1] == b'.'))
        {
            return false;
        }
        if name[i] == b'.' && i > 0 && name[i - 1] == b'.' {
            return false;
        }
    }
    true
}

/// `set_name`'s whitespace trim (`isspace` on the bytes around the name).
fn trim_spaces(name: &[u8]) -> &[u8] {
    let is_space = |b: u8| b == b' ' || (0x09..=0x0d).contains(&b);
    let mut start = 0;
    while start < name.len() && is_space(name[start]) {
        start += 1;
    }
    let mut end = name.len();
    while end > start && is_space(name[end - 1]) {
        end -= 1;
    }
    &name[start..end]
}

/// The resolver's own error text behind `net_resolve`'s wrap (§7 pitfall 2: the
/// reference prints `gai_strerror(ret)` alone). `net_resolve` gives
/// `could not resolve host: NAME (failed to lookup address information: <gai text>)`
/// on a real lookup failure and `could not resolve host: NAME` under
/// `GVNIX_TEST_RESOLVE`.
fn resolve_fail_text(e: &std::io::Error) -> String {
    const PRE: &str = "could not resolve host: ";
    let s = e.to_string();
    match s.strip_prefix(PRE) {
        Some(rest) => match rest.rsplit_once(" (") {
            // a real lookup failure wraps the resolver's text in the parenthesis
            Some((_, tail)) if tail.ends_with(")") => gai_prefix(tail.trim_end_matches(')')),
            // the hook's miss: `getaddrinfo` would answer `EAI_NONAME`, as when the
            // name is in no hosts file (NOTES.md)
            _ => "Name or service not known".to_string(),
        },
        None => gai_prefix(&s),
    }
}

/// std's resolver error minus its prefix: `failed to lookup address information: Name
/// or service not known` → glibc's `gai_strerror` text (as `ping` does it).
fn gai_prefix(s: &str) -> String {
    const P: &str = "failed to lookup address information: ";
    s.strip_prefix(P).unwrap_or(s).to_string()
}

/// `IN6_IS_ADDR_LINKLOCAL`: fe80::/10.
fn is_v6_link_local(ip: &std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V6(v6) => {
            let s = v6.octets();
            s[0] == 0xfe && s[1] & 0xc0 == 0x80
        }
        _ => false,
    }
}

/// `IN6_IS_ADDR_MC_LINKLOCAL`: ff02::/16.
fn is_v6_mc_link_local(ip: &std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V6(v6) => {
            let s = v6.octets();
            s[0] == 0xff && s[1] == 0x02
        }
        _ => false,
    }
}

// `getifaddrs(3)`'s constants (net/if.h), as `gvnix_sys::net::LinkInfo::flags` holds them.
/// `IFF_UP`/`IFF_LOOPBACK` (linux/if.h): `IFF_UP` is `0x1` — `0x100` is `IFF_MULTICAST`.
const IFF_UP: u32 = 0x1;
const IFF_LOOPBACK: u32 = 0x8;
const AF_INET: u8 = 2;
const AF_INET6: u8 = 10;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_name_follows_rfc_1035() {
        assert!(check_name(b"host"));
        assert!(check_name(b"a-b.c-d.example"));
        assert!(check_name(b"1host")); // isalnum: a digit counts
        assert!(!check_name(b""));
        assert!(!check_name(b"-host"));
        assert!(!check_name(b"host-"));
        assert!(!check_name(b"ho.st-")); // a `-` beside a `.`
        assert!(!check_name(b"host-.example"));
        assert!(!check_name(b"ho..st"));
        assert!(!check_name(b"host example"));
        assert!(!check_name(b"host_name"));
    }

    #[test]
    fn trim_spaces_trims_isspace_bytes() {
        assert_eq!(trim_spaces(b"  host \t\n"), b"host");
        assert_eq!(trim_spaces(b"\r\n\x0b"), b"");
        assert_eq!(trim_spaces(b"host"), b"host");
    }

    #[test]
    fn the_resolver_text_loses_the_wrapper() {
        let e = std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "could not resolve host: gvnix-ref (failed to lookup address information: Temporary failure in name resolution)",
        );
        assert_eq!(
            resolve_fail_text(&e),
            "Temporary failure in name resolution"
        );
        let hook = std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "could not resolve host: gvnix-ref",
        );
        assert_eq!(
            resolve_fail_text(&hook),
            "Name or service not known",
            "the hook's miss answers as `EAI_NONAME` would"
        );
        let bare = std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "failed to lookup address information: Name or service not known",
        );
        assert_eq!(
            resolve_fail_text(&bare),
            "Name or service not known",
            "a bare std error, as `ping` sees it"
        );
    }
}
/// The `-I` walk against the recorded interfaces (the same recording `ip` replays): the
/// loopback and the DOWN interface drop out, the IPv6 link-locals drop out, every other
/// address prints with a trailing space (hostname.c:274-330).
#[cfg(test)]
mod netlink_tests {
    #[test]
    fn all_ips_from_the_recorded_interfaces() {
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/hostname/net.txt"
        );
        let out = gvnix_applet_api::testing::run_env::<crate::Hostname>(
            &["-I"],
            b"",
            &[("GVNIX_TEST_NETLINK", fixture)],
        );
        assert_eq!(out.code, 0);
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "10.9.0.1 10.9.0.2 10.10.0.2 10.10.0.1 2001:db8:9::1 \n",
            "glibc's getifaddrs answers the v4 group before the v6 one"
        );
    }
}

/// Review round 1 (job 267): a display option together with a name to set is a usage
/// error in the reference — the whole usage text on stderr, nothing on stdout, exit 255
/// (measured on /usr/bin/hostname 3.23 as a normal user, 15 combinations, all 255).
#[cfg(test)]
mod clash_tests {
    use super::*;

    #[test]
    fn a_type_with_a_name_to_set_is_the_usage_text() {
        let cases: Vec<Vec<&str>> = vec![
            vec!["-s", "newname"],
            vec!["newname", "-s"],
            vec!["-f", "newname"],
            vec!["-s", ""],
            vec!["-s", "--", "-x"],
            vec!["-b", "-s", "newname"],
            vec!["-I", "newname"],
        ];
        for args in cases {
            let out = gvnix_applet_api::testing::run::<crate::Hostname>(&args, b"");
            assert_eq!(out.code, 255, "{args:?}");
            assert_eq!(out.stderr.as_slice(), USAGE.as_bytes(), "{args:?}");
            assert!(out.stdout.is_empty(), "{args:?}");
        }
    }

    #[test]
    fn a_type_with_an_existing_file_is_the_usage_text() {
        let dir = std::env::temp_dir().join("gvnix-hostname-clash-test-1");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("good.txt");
        std::fs::write(&f, b"goodname\n").unwrap();
        let path = f.to_str().unwrap().to_string();
        for args in [
            vec!["-f", "-F", path.as_str()],
            vec!["-F", path.as_str(), "-s"],
            vec!["-I", "-F", path.as_str()],
        ] {
            let out = gvnix_applet_api::testing::run::<crate::Hostname>(&args, b"");
            assert_eq!(out.code, 255, "{args:?}");
            assert_eq!(out.stderr.as_slice(), USAGE.as_bytes(), "{args:?}");
            assert!(out.stdout.is_empty(), "{args:?}");
        }
        let _ = std::fs::remove_file(&f);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn the_file_read_first_and_version_wins_stay_first() {
        // unchanged: a missing `-F` file without `-b` is ENOENT before any clash
        let out = gvnix_applet_api::testing::run::<crate::Hostname>(
            &["-f", "-F", "gvnix-nosuch-hostname-clash-file.txt"],
            b"",
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "hostname: No such file or directory\n"
        );
        // `-V`/`-h` with a name still win
        let out = gvnix_applet_api::testing::run::<crate::Hostname>(&["-V", "newname"], b"");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout.as_slice(), version_text().as_bytes());
        let out = gvnix_applet_api::testing::run::<crate::Hostname>(&["-h", "newname"], b"");
        assert_eq!(out.code, 255);
        assert_eq!(out.stdout.as_slice(), USAGE.as_bytes());
        // `-y` with a name stays the NIS refusal: NIS is not a display option for the clash
        let dir = std::env::temp_dir().join("gvnix-hostname-clash-test-2");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("good.txt");
        std::fs::write(&f, b"goodname\n").unwrap();
        let path = f.to_str().unwrap().to_string();
        let out =
            gvnix_applet_api::testing::run::<crate::Hostname>(&["-y", "-F", path.as_str()], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "hostname: NIS is not supported\n"
        );
        let _ = std::fs::remove_file(&f);
        let _ = std::fs::remove_dir(&dir);
    }
}

/// The nodename through the `GVNIX_TEST_UNAME` hook: plain and `-s` (the dot cuts the
/// short name, hostname.c:266-270), and the resolved reads with the resolver hook.
#[cfg(test)]
mod hook_tests {
    #[test]
    fn plain_and_short_from_the_hook() {
        let out = gvnix_applet_api::testing::run_env::<crate::Hostname>(
            &[],
            b"",
            &[(
                "GVNIX_TEST_UNAME",
                "Linux host.example.org 6.1.0 #1 SMP x86_64",
            )],
        );
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout.as_slice(), b"host.example.org\n");

        let out = gvnix_applet_api::testing::run_env::<crate::Hostname>(
            &["-s"],
            b"",
            &[(
                "GVNIX_TEST_UNAME",
                "Linux host.example.org 6.1.0 #1 SMP x86_64",
            )],
        );
        assert_eq!(out.stdout.as_slice(), b"host\n");

        // no dot at all: the short name is the whole name
        let out = gvnix_applet_api::testing::run_env::<crate::Hostname>(
            &["-s"],
            b"",
            &[("GVNIX_TEST_UNAME", "Linux host 6.1.0 #1 SMP x86_64")],
        );
        assert_eq!(out.stdout.as_slice(), b"host\n");
    }

    #[test]
    fn fqdn_and_dns_from_the_resolver_hook() {
        let env = [
            (
                "GVNIX_TEST_UNAME",
                "Linux host.example.org 6.1.0 #1 SMP x86_64",
            ),
            ("GVNIX_TEST_RESOLVE", "host.example.org=10.0.0.1,10.0.0.2"),
        ];
        let out = gvnix_applet_api::testing::run_env::<crate::Hostname>(&["-f"], b"", &env);
        assert_eq!(out.stdout.as_slice(), b"host.example.org\n");

        let out = gvnix_applet_api::testing::run_env::<crate::Hostname>(&["-d"], b"", &env);
        assert_eq!(out.stdout.as_slice(), b"example.org\n");

        let out = gvnix_applet_api::testing::run_env::<crate::Hostname>(&["-i"], b"", &env);
        assert_eq!(out.stdout.as_slice(), b"10.0.0.1 10.0.0.2\n");

        // a name without a dot: `-d` prints nothing at all (hostname.c:381-383)
        let env2 = [
            ("GVNIX_TEST_UNAME", "Linux host 6.1.0 #1 SMP x86_64"),
            ("GVNIX_TEST_RESOLVE", "host=10.0.0.1"),
        ];
        let out = gvnix_applet_api::testing::run_env::<crate::Hostname>(&["-d"], b"", &env2);
        assert_eq!(out.stdout.as_slice(), b"");

        // the resolver missing the name: §7 pitfall 2's message, exit 1. The hook maps
        // names, so a miss is any name it does not know.
        let out = gvnix_applet_api::testing::run_env::<crate::Hostname>(
            &["-f"],
            b"",
            &[
                ("GVNIX_TEST_UNAME", "Linux host 6.1.0 #1 SMP x86_64"),
                ("GVNIX_TEST_RESOLVE", "other.example=10.0.0.1"),
            ],
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "hostname: Name or service not known\n"
        );
    }

    #[test]
    fn the_root_branch_is_gvnixs_own_text() {
        // euid 0: the stage never sets a name (§3), so it says so in its own words
        let out = gvnix_applet_api::testing::run_env::<crate::Hostname>(
            &["newname"],
            b"",
            &[("GVNIX_TEST_IDS", "0 0 0 0")],
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "hostname: setting the host name is not supported yet\n"
        );
    }
}
