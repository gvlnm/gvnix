//! `cargo xtask scratch-check` (owner 2026-12-05; a `ci-full` step): gvnix works with no
//! distribution under it.
//!
//! 1. **gvnix-distro**: the image `tools/image/build-distro.sh` makes from the static release
//!    binary (applet links, `/tmp`, passwd/group, CA bundle, no zoneinfo), run in rootless
//!    Podman as the app user (1000): names, time zones from the compiled-in data, temporary
//!    files, `/proc` readers, the network applets on loopback and `localhost` from
//!    `/etc/hosts`, an applet by its link name.
//! 2. **bare**: a root holding nothing but `/gvnix` (Podman adds only `/proc`, `/dev`, `/sys`
//!    and its `/etc/hosts`-style files), with no network: what must work without any file.
//!
//! Each case states its exit code and a piece of its output. A case that fails prints the
//! command and what came back.

use crate::ws;
use anyhow::{Context, Result, bail};

/// `(argv, env, stdin, exit code, text the output must contain)`.
type Case = (
    &'static [&'static str],
    &'static [&'static str],
    &'static str,
    i32,
    &'static str,
);

const TAG: &str = "localhost/gvnix-distro:ci";

/// In gvnix-distro, as `--user 1000:1000`.
const DISTRO: &[Case] = &[
    (&["cat", "/etc/os-release"], &[], "", 0, "gvnix-distro"),
    (&["gvnix", "--list"], &[], "", 0, "sha256sum"),
    (&["sort"], &[], "b\na\n", 0, "a\nb\n"),
    (
        &["sha256sum"],
        &[],
        "abc",
        0,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    ),
    (&["whoami"], &[], "", 0, "app"),
    (&["id"], &[], "", 0, "uid=1000(app) gid=1000(app)"),
    (&["ls", "-ld", "/etc"], &[], "", 0, "root root"),
    (&["stat", "-c", "%U %a", "/home/app"], &[], "", 0, "app 755"),
    (&["stat", "-c", "%a", "/tmp"], &[], "", 0, "1777"),
    (&["mktemp"], &[], "", 0, "/tmp/tmp."),
    (
        &["date", "-d", "@0", "+%H:%M %Z"],
        &["TZ=Asia/Kolkata"],
        "",
        0,
        "05:30 IST",
    ),
    (
        &["date", "-d", "@1700000000", "+%H %Z"],
        &["TZ=America/New_York"],
        "",
        0,
        "17 EST",
    ),
    (&["date", "-d", "@0", "+%H %Z"], &[], "", 0, "00 UTC"),
    (&["ps", "-o", "pid,user,comm"], &[], "", 0, "app"),
    (&["df", "/"], &[], "", 0, "Mounted on"),
    (&["nproc"], &[], "", 0, ""),
    (&["ip", "addr"], &[], "", 0, "lo:"),
    (&["ss", "-tan"], &[], "", 0, "State"),
    (
        &["ping", "-c", "1", "-W", "2", "localhost"],
        &[],
        "",
        0,
        "1 received",
    ),
    (
        &["find", "/usr/bin", "-name", "cat"],
        &[],
        "",
        0,
        "/usr/bin/cat",
    ),
    (&["/bin/echo", "via", "link"], &[], "", 0, "via link"),
    (
        &["ls", "/etc/ssl/certs/ca-certificates.crt"],
        &[],
        "",
        0,
        "ca-certificates.crt",
    ),
    (&["false"], &[], "", 1, ""),
];

/// In a root with only `/gvnix`, no network.
const BARE: &[Case] = &[
    (&["/gvnix", "echo", "hi"], &[], "", 0, "hi"),
    (&["/gvnix", "sort", "-r"], &[], "a\nb\n", 0, "b\na\n"),
    (&["/gvnix", "wc", "-l"], &[], "1\n2\n", 0, "2"),
    (&["/gvnix", "sha512sum"], &[], "", 0, "cf83e1357eefb8bd"),
    (
        &["/gvnix", "date", "-d", "@0", "+%H %Z"],
        &["TZ=Asia/Tokyo"],
        "",
        0,
        "09 JST",
    ),
    (&["/gvnix", "ls", "-l", "/gvnix"], &[], "", 0, "/gvnix"),
    (
        &["/gvnix", "find", "/", "-maxdepth", "1", "-name", "gvnix"],
        &[],
        "",
        0,
        "/gvnix",
    ),
    (&["/gvnix", "ps"], &[], "", 0, "PID"),
    (&["/gvnix", "id", "-u"], &[], "", 0, "1000"),
    (
        &["/gvnix", "mktemp", "-p", "/dev/shm"],
        &[],
        "",
        0,
        "/dev/shm/tmp.",
    ),
    // no /tmp: the error names it, as GNU's does
    (&["/gvnix", "mktemp"], &[], "", 1, "/tmp/tmp.XXXXXXXXXX"),
];

pub fn scratch_check() -> Result<bool> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        println!("scratch-check: Linux x86_64 only (the static image); skipped");
        return Ok(true);
    }
    crate::exec::podman_pause_ok();
    let bin = ws::gvnix_bin_release()?;
    let out = ws::target_dir().join("xtask/scratch");
    let mut c = std::process::Command::new(ws::root().join("tools/image/build-distro.sh"));
    c.arg("--bin").arg(&bin).arg("--out").arg(&out);
    c.args(["--tag", TAG, "--no-save"]);
    crate::exec::podman_env(&mut c);
    let st = c.status().context("tools/image/build-distro.sh")?;
    if !st.success() {
        bail!("build-distro.sh failed ({st})");
    }
    let bare = out.join("bare-root");
    let _ = std::fs::remove_dir_all(&bare);
    std::fs::create_dir_all(&bare)?;
    std::fs::copy(&bin, bare.join("gvnix"))?;
    let mut ok = true;
    let mut n = 0;
    for case in DISTRO {
        n += 1;
        ok &= run_case("distro", case, |c| {
            c.args([
                "--user",
                "1000:1000",
                "--sysctl",
                "net.ipv4.ping_group_range=0 1000",
                TAG,
            ]);
        })?;
    }
    for case in BARE {
        n += 1;
        ok &= run_case("bare", case, |c| {
            c.args(["--user", "1000:1000", "--network", "none", "--rootfs"])
                .arg(&bare);
        })?;
    }
    let _ = std::fs::remove_dir_all(&bare);
    println!(
        "scratch-check: {n} cases, {}",
        if ok { "all pass" } else { "FAILURES above" }
    );
    Ok(ok)
}

fn run_case(
    what: &str,
    (argv, env, stdin, code, want): &Case,
    target: impl FnOnce(&mut std::process::Command),
) -> Result<bool> {
    use std::io::Write;
    let mut c = crate::exec::podman_cmd();
    c.args(["run", "--rm", "-i"]);
    for e in *env {
        c.args(["-e", e]);
    }
    target(&mut c);
    c.args(*argv);
    c.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = c.spawn().context("podman")?;
    if let Some(mut i) = child.stdin.take() {
        i.write_all(stdin.as_bytes())?;
    }
    let o = child.wait_with_output()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    let got = o.status.code().unwrap_or(-1);
    if got == *code && text.contains(want) {
        return Ok(true);
    }
    println!(
        "   {what}: {} {}: exit {got} (want {code}), output {:?} (want it to contain {want:?})",
        env.join(" "),
        argv.join(" "),
        text.chars().take(300).collect::<String>()
    );
    Ok(false)
}
