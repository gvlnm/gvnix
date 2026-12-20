//! `cargo xtask netdiff <applet> [--self-check]` and `cargo xtask net-record <file>`
//! (docs/03 C56.5): iproute2 and gvnix on the same network. One container of the pinned
//! image, with its own network namespace (`--network none --cap-add NET_ADMIN`: no root on
//! the host), builds a fixed network ([`SETUP`]), then runs each case of
//! `applets/<applet>/tests/netdiff.yaml` (or the core's draft `tests/netdiff/<applet>.yaml`)
//! with iproute2 and with gvnix, both under the applet's name (`exec -a`).
//!
//! A case may list `mask:` regexes: within each match, digits become `9`, so a value that
//! changes from one moment to the next (a timer, an RTT, a counter) compares by shape.
//!
//! `net-record` builds the same network and writes `gvnix_sys::net::record`'s recording of
//! it, for goldens under `GVNIX_TEST_NETLINK`.

use anyhow::{Context, Result, bail};
use std::path::Path;
use std::process::Command;

/// The network every case sees (built once, before the first case): a dummy and a veth
/// pair with fixed MACs, v4 and v6 addresses, routes in tables main and 100, a v6 route via
/// a gateway, a static neighbour; TCP v4/v6 listeners (one dual-stack, one v6-only), a UDP
/// v4 and v6 socket, a unix stream listener; an idle TCP connection and a unix connection.
pub const SETUP: &str = r#"
set -e
# service names for ss without -n (the image has no /etc/services; nsswitch: files)
printf 'ssh\t\t22/tcp\nubtest\t\t2222/tcp\nmdns\t\t5353/udp\n' > /etc/services
ip link set lo up
ip link add d0 type dummy
ip link set d0 address 02:00:00:00:00:d0 mtu 1400
ip link set d0 up
ip addr add 10.9.0.1/24 dev d0
ip addr add 10.9.0.2/24 dev d0 label d0:sec
ip addr add 2001:db8:9::1/64 dev d0 nodad
ip link add v0 address 02:00:00:00:00:a0 type veth peer name v1 address 02:00:00:00:00:a1
ip link set v0 up
ip link set v1 up
ip addr add 10.10.0.1/30 dev v0
ip addr add 10.10.0.2/30 dev v1
ip link add d1 type dummy
ip link set d1 address 02:00:00:00:00:d1
ip route add 192.0.2.0/24 via 10.9.0.254 dev d0 metric 50
ip route add 198.51.100.0/24 dev d0 table 100
ip route add blackhole 203.0.113.0/24
ip -6 route add 2001:db8:77::/48 via 2001:db8:9::fe dev d0
# routes with metrics, an expiry (as a router advertisement's) and next hops
ip route add 192.0.2.128/25 via 10.9.0.254 dev d0 mtu lock 1300 rtt 80ms initcwnd 10 congctl cubic
ip -6 route add 2001:db8:88::/48 via 2001:db8:9::fe dev d0 expires 3600 hoplimit 64 advmss 1220
ip route add 198.18.0.0/15 nexthop via 10.9.0.254 dev d0 weight 1 nexthop via 10.10.0.2 dev v0 weight 3
ip -6 route add 2001:db8:99::/48 nexthop via 2001:db8:9::fe dev d0 nexthop via fe80::ff:fe00:a1 dev v0
ip neigh add 10.9.0.7 lladdr 02:00:00:00:00:07 dev d0 nud permanent
ip neigh add 10.9.0.8 lladdr 02:00:00:00:00:08 dev d0 nud stale
socat TCP-LISTEN:2222,reuseaddr,fork EXEC:cat >/dev/null 2>&1 &
socat TCP6-LISTEN:2223,ipv6only=1,reuseaddr - </dev/null >/dev/null 2>&1 &
socat -u UDP-RECV:5353 OPEN:/dev/null >/dev/null 2>&1 &
socat -u UDP6-RECV:5354 OPEN:/dev/null >/dev/null 2>&1 &
socat UNIX-LISTEN:/tmp/u.sock,fork EXEC:cat >/dev/null 2>&1 &
sleep 0.4
(sleep 100000 | socat - TCP:127.0.0.1:2222 >/dev/null 2>&1) &
(sleep 100000 | socat - UNIX-CONNECT:/tmp/u.sock >/dev/null 2>&1) &
sleep 0.4
set +e
"#;

#[derive(serde::Deserialize)]
struct Cases {
    /// Masks for every case (a value that changes between two runs anywhere in the
    /// output, such as a route's expiry), added to each case's own.
    #[serde(default)]
    mask: Vec<String>,
    cases: Vec<Case>,
}

#[derive(serde::Deserialize)]
struct Case {
    id: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    mask: Vec<String>,
    /// The structured oracle (01 M5.6, `ip` only): `ip -j ARGS`'s objects against
    /// `gvnix ip ARGS --emit jsonl`'s rows, field for field.
    #[serde(default)]
    oracle: Option<Vec<String>>,
    /// api-0.137: a version case (procdiff's `version`, [`crate::procdiff::version_only`]).
    #[serde(default)]
    version: bool,
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Masks the digits inside each match of `masks`.
fn normalize(out: &str, masks: &[regex::Regex]) -> Vec<String> {
    out.lines()
        .map(|l| {
            let mut l = l.to_string();
            for re in masks {
                l = re
                    .replace_all(&l, |c: &regex::Captures| {
                        c[0].chars()
                            .map(|ch| if ch.is_ascii_digit() { '9' } else { ch })
                            .collect::<String>()
                    })
                    .into_owned();
            }
            l
        })
        .collect()
}

/// Whether `applet` has its own network differential (`tests/netdiff.yaml`).
pub fn has_matrix(applet: &str) -> bool {
    crate::ws::root()
        .join(format!("applets/{applet}/tests/netdiff.yaml"))
        .exists()
}

/// A container with a network namespace of its own that it may configure: rootless Podman
/// (owner, 2026-12-02: no root anywhere; NET_ADMIN is a capability of container root, which
/// in rootless Podman is the caller on the host). Returns the command and the image tag.
fn docker() -> Result<(Command, String)> {
    let (mut d, tag) = crate::exec::rootless_run()?;
    d.args([
        "--network",
        "none",
        "--cap-add",
        "NET_ADMIN",
        // iputils' ping is a file with cap_net_raw: exec needs it in the bounding set (in this
        // container's user namespace only; gvnix's ping uses an unprivileged ICMP socket)
        "--cap-add",
        "NET_RAW",
        "-e",
        "COLUMNS=200",
    ]);
    // no duplicate address detection: a link-local address is not `tentative` for a moment
    // after its link comes up, so two runs a moment apart print the same flags
    d.args([
        "--sysctl",
        "net.ipv6.conf.all.accept_dad=0",
        "--sysctl",
        "net.ipv6.conf.default.accept_dad=0",
        // `ping` (M6): unprivileged ICMP sockets for the container's root group, the only
        // range valid inside the user namespace; iputils' ping and gvnix's both may then ping
        "--sysctl",
        "net.ipv4.ping_group_range=0 0",
    ]);
    Ok((d, tag))
}

pub fn run(applet: &str, self_check: bool) -> Result<bool> {
    let mut file = crate::ws::root().join(format!("applets/{applet}/tests/netdiff.yaml"));
    if !file.exists() {
        file = crate::ws::root().join(format!("tests/netdiff/{applet}.yaml"));
    }
    let text =
        std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    let cases: Cases = serde_norway::from_str(&text)?;
    // (the image is rootless Podman's: `docker()`)
    let gvnix = if self_check {
        None
    } else {
        Some(crate::ws::gvnix_bin()?)
    };
    let mut script = String::from(SETUP);
    for c in &cases.cases {
        if let Some(o) = &c.oracle {
            if gvnix.is_none() {
                continue;
            }
            let args: Vec<String> = o.iter().map(|a| quote(a)).collect();
            let args = args.join(" ");
            script.push_str(&format!(
                "echo '<<<gnu {id}'; /usr/bin/{applet} -j {args} 2>&1; echo '>>>'; echo '<<<gvnix {id}'; bash -c {cmd} 2>&1; echo '>>>'\n",
                id = c.id,
                cmd = quote(&format!("exec -a {applet} /gvnix {args} --emit jsonl")),
            ));
            continue;
        }
        let args: Vec<String> = c.args.iter().map(|a| quote(a)).collect();
        let args = args.join(" ");
        let theirs = format!("exec -a {applet} /usr/bin/{applet} {args}");
        let ours = match gvnix {
            Some(_) => format!("exec -a {applet} /gvnix {args}"),
            None => theirs.clone(),
        };
        let (theirs, ours) = if c.version {
            (
                crate::procdiff::version_only(&theirs),
                crate::procdiff::version_only(&ours),
            )
        } else {
            (theirs, ours)
        };
        for (side, cmd) in [("gnu", &theirs), ("gvnix", &ours)] {
            script.push_str(&format!(
                "echo '<<<{side} {id}'; bash -c {cmd} 2>&1; echo \"rc=$?\"; echo '>>>'\n",
                id = c.id,
                cmd = quote(cmd),
            ));
        }
    }
    let (mut d, tag) = docker()?;
    if let Some(b) = &gvnix {
        d.args(["-v", &format!("{}:/gvnix:ro", b.display())]);
    }
    let out = d
        .args([&tag, "bash", "-c", &script])
        .output()
        .context("running docker")?;
    if !out.status.success() {
        bail!(
            "netdiff container failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut blocks = std::collections::HashMap::new();
    let mut cur: Option<String> = None;
    let mut buf = String::new();
    for l in text.lines() {
        if let Some(h) = l.strip_prefix("<<<") {
            cur = Some(h.to_string());
            buf.clear();
        } else if l == ">>>" {
            if let Some(k) = cur.take() {
                blocks.insert(k, std::mem::take(&mut buf));
            }
        } else if cur.is_some() {
            buf.push_str(l);
            buf.push('\n');
        }
    }
    if std::env::var_os("NETDIFF_SHOW").is_some() {
        println!("{text}");
    }
    let mut differ = 0;
    let mut ran = 0;
    for c in &cases.cases {
        if c.oracle.is_some() {
            if gvnix.is_none() {
                continue;
            }
            ran += 1;
            let g = blocks.get(&format!("gnu {}", c.id)).map_or("", |s| s);
            let u = blocks.get(&format!("gvnix {}", c.id)).map_or("", |s| s);
            let problems = oracle(g, u);
            if problems.is_empty() {
                println!("  same {} (oracle)", c.id);
            } else {
                differ += 1;
                println!(
                    "  DIFF {} (oracle: {})",
                    c.id,
                    c.oracle.as_ref().unwrap().join(" ")
                );
                for l in problems.iter().take(12) {
                    println!("    {l}");
                }
            }
            continue;
        }
        ran += 1;
        let masks = cases
            .mask
            .iter()
            .chain(c.mask.iter())
            .map(|m| regex::Regex::new(m).with_context(|| format!("case {}: mask {m}", c.id)))
            .collect::<Result<Vec<_>>>()?;
        let raw = blocks.get(&format!("gnu {}", c.id)).map_or("", |s| s);
        // iproute2 itself must have run: a harness mistake must not pass as "same"
        if raw.is_empty() || raw.contains("rc=126") || raw.contains("rc=127") {
            bail!(
                "netdiff {applet}: case {} did not run iproute2:\n{raw}",
                c.id
            );
        }
        let g = normalize(raw, &masks);
        let u = normalize(
            blocks.get(&format!("gvnix {}", c.id)).map_or("", |s| s),
            &masks,
        );
        if g != u {
            differ += 1;
            println!("  DIFF {} ({})", c.id, c.args.join(" "));
            for l in diff_lines(&g, &u).iter().take(12) {
                println!("    {l}");
            }
        } else {
            println!("  same {}", c.id);
        }
    }
    println!(
        "netdiff {applet}{}: {} cases, {differ} different",
        if self_check { " (self-check)" } else { "" },
        ran
    );
    Ok(differ == 0)
}

/// ip -j's key for a gvnix field, where they differ.
fn gvnix_key(k: &str) -> &str {
    match k {
        "valid_life_time" => "valid_lft",
        "preferred_life_time" => "preferred_lft",
        k => k,
    }
}

/// The oracle's comparison: `ip -j`'s objects (an address object's `addr_info` entries,
/// each with its link's `ifindex` and `ifname`) against the rows, in order. Every key ip
/// prints must be a gvnix field with the same value; nested objects (`linkinfo`, `stats64`)
/// and lists of objects (`metrics`, `nexthops`) are text-only details and skipped; an address flag (`"nodad": true`) must be in the
/// row's `flags` list.
pub fn oracle(ip_json: &str, gvnix_jsonl: &str) -> Vec<String> {
    use serde_json::Value as V;
    let mut out = Vec::new();
    let ip: V = match serde_json::from_str(ip_json.trim()) {
        Ok(v) => v,
        Err(e) => return vec![format!("ip -j is not JSON ({e}): {:.80}", ip_json)],
    };
    let mut want: Vec<serde_json::Map<String, V>> = Vec::new();
    for o in ip.as_array().into_iter().flatten() {
        let Some(m) = o.as_object() else { continue };
        if let Some(V::Array(addrs)) = m.get("addr_info") {
            for a in addrs {
                if let Some(am) = a.as_object() {
                    let mut e = am.clone();
                    for k in ["ifindex", "ifname"] {
                        if let Some(v) = m.get(k) {
                            e.insert(k.into(), v.clone());
                        }
                    }
                    want.push(e);
                }
            }
        } else {
            want.push(m.clone());
        }
    }
    let rows: Vec<V> = gvnix_jsonl
        .lines()
        .filter(|l| l.starts_with('{'))
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    if rows.len() != want.len() {
        out.push(format!(
            "{} objects from ip -j, {} rows from gvnix",
            want.len(),
            rows.len()
        ));
    }
    for (k, (w, r)) in want.iter().zip(&rows).enumerate() {
        for (key, val) in w {
            // nested objects (`linkinfo`, `stats64`) and lists of objects (`metrics`,
            // `nexthops`) are details the rows keep as text items: not compared here
            if val.is_object()
                || val
                    .as_array()
                    .is_some_and(|a| a.iter().any(|x| x.is_object()))
            {
                continue;
            }
            let uk = gvnix_key(key);
            match (val, r.get(uk)) {
                (V::Bool(true), None) => {
                    let in_flags = r
                        .get("flags")
                        .and_then(|f| f.as_array())
                        .is_some_and(|f| f.iter().any(|x| x.as_str() == Some(key.as_str())));
                    if !in_flags {
                        out.push(format!(
                            "object {k}: {key}: true in ip, not in the row's flags"
                        ));
                    }
                }
                (v, Some(rv)) if v == rv => {}
                // an expiry counts down between the two runs
                (V::Number(a), Some(V::Number(b)))
                    if key == "expires"
                        && a.as_i64()
                            .zip(b.as_i64())
                            .is_some_and(|(a, b)| (a - b).abs() <= 2) => {}
                (v, rv) => out.push(format!(
                    "object {k}: {key}: ip {v}, gvnix {}",
                    rv.map_or("absent".into(), |x| x.to_string())
                )),
            }
        }
    }
    out
}

/// `cargo xtask net-record FILE [--expect APPLET --cases CASES --out OUTDIR]`: the fixture network's
/// recording (all requests, every detail), for `GVNIX_TEST_NETLINK` goldens. With
/// `--expect`, the same container run also runs iproute2's APPLET for every line
/// `ID|ARGS…` of CASES (blank lines and `#` skipped) and writes OUTDIR/ID.out, .err and .rc:
/// the expected output in exactly the recorded network (socket inodes and ports change
/// from one run of the fixture to the next, so a recording and its expectations must come
/// from one run).
pub fn record(out: &Path, expect: Option<(&str, &Path, &Path)>) -> Result<()> {
    // (the image is rootless Podman's: `docker()`)
    let mut c = crate::ws::cargo();
    c.args([
        "build",
        "--quiet",
        "--release",
        "-p",
        "gvnix-sys",
        "--example",
        "net_record",
    ]);
    if !c.status()?.success() {
        bail!("building the net_record example failed");
    }
    let bin = crate::ws::target_dir().join("release/examples/net_record");
    let mut script = format!("{SETUP}\n/net_record > /out/recording.txt\n");
    let outdir = tempfile::tempdir()?;
    let (mut d, tag) = docker()?;
    d.args(["-v", &format!("{}:/net_record:ro", bin.display())]);
    d.args(["-v", &format!("{}:/out", outdir.path().display())]);
    if let Some((applet, cases, _)) = expect {
        let text = std::fs::read_to_string(cases)
            .with_context(|| format!("reading {}", cases.display()))?;
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let Some((id, args)) = line.split_once('|') else {
                bail!("{}: not `ID|ARGS`: {line}", cases.display());
            };
            if id.is_empty()
                || !id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                bail!("{}: bad case id `{id}`", cases.display());
            }
            let argv: Vec<String> = args.split_whitespace().map(quote).collect();
            script.push_str(&format!(
                "/usr/bin/{applet} {} > /out/{id}.out 2> /out/{id}.err; echo $? > /out/{id}.rc\n",
                argv.join(" ")
            ));
        }
    }
    // the container runs as root: hand the files back to the caller
    #[cfg(unix)]
    script.push_str(&format!("chown -R {}:{} /out\n", nix_uid(), nix_gid()));
    let o = d
        .args([&tag, "bash", "-c", &script])
        .output()
        .context("running docker")?;
    if !o.status.success() {
        bail!(
            "net-record container failed: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
    std::fs::copy(outdir.path().join("recording.txt"), out)
        .with_context(|| format!("writing {}", out.display()))?;
    let n = std::fs::read_to_string(out)?.lines().count();
    println!("net-record: {} ({n} lines)", out.display());
    if let Some((_, _, dir)) = expect {
        std::fs::create_dir_all(dir)?;
        let mut k = 0;
        for e in std::fs::read_dir(outdir.path())? {
            let p = e?.path();
            if p.file_name().is_some_and(|f| f != "recording.txt") {
                std::fs::copy(&p, dir.join(p.file_name().unwrap_or_default()))?;
                k += 1;
            }
        }
        println!(
            "net-record: {} expected outputs in {}",
            k / 3,
            dir.display()
        );
    }
    Ok(())
}

#[cfg(unix)]
fn nix_uid() -> u32 {
    // SAFETY: getuid cannot fail
    unsafe { libc::getuid() }
}
#[cfg(unix)]
fn nix_gid() -> u32 {
    // SAFETY: getgid cannot fail
    unsafe { libc::getgid() }
}

fn diff_lines(a: &[String], b: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..a.len().max(b.len()) {
        match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) if x == y => {}
            (x, y) => {
                if let Some(x) = x {
                    out.push(format!("- {x}"));
                }
                if let Some(y) = y {
                    out.push(format!("+ {y}"));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oracle_flattens_addresses_and_reads_flags_from_the_list() {
        let ip = r#"[{"ifindex":2,"ifname":"d0","addr_info":[{"family":"inet","local":"10.9.0.1","prefixlen":24,"nodad":true,"valid_life_time":4294967295}]}]"#;
        let good = r#"{"ifindex":2,"ifname":"d0","family":"inet","local":"10.9.0.1","prefixlen":24,"flags":["nodad"],"valid_lft":4294967295}"#;
        assert_eq!(oracle(ip, good), Vec::<String>::new());
        let bad = good.replace("10.9.0.1", "10.9.0.9");
        assert_eq!(oracle(ip, &bad).len(), 1);
        let noflag = good.replace(r#"["nodad"]"#, "[]");
        assert!(oracle(ip, &noflag)[0].contains("nodad"));
        assert!(oracle(ip, "").iter().any(|l| l.contains("1 objects")));
    }

    #[test]
    fn masks_compare_volatile_values_by_shape() {
        let m = [regex::Regex::new(r"timer:\([^)]*\)").unwrap()];
        let a = normalize("tcp ESTAB 0 0 timer:(keepalive,119min,0) ino:5\n", &m);
        let b = normalize("tcp ESTAB 0 0 timer:(keepalive,118min,0) ino:5\n", &m);
        assert_eq!(a, b);
        // outside the mask a digit still counts, and a wider value still differs
        let c = normalize("tcp ESTAB 0 0 timer:(keepalive,119min,0) ino:6\n", &m);
        assert_ne!(a, c);
        let d = normalize("tcp ESTAB 0 0 timer:(keepalive,1199min,0) ino:5\n", &m);
        assert_ne!(a, d);
    }
}
