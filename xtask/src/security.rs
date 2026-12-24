//! `cargo xtask security <applet>|--self-check` (06 §4.4): what an applet does when another
//! user, another file system or a path swapped under its hands is involved. The cases are
//! `applets/<name>/tests/security.yaml`; they run in the pinned container under rootless
//! Podman (root there is the caller here), with no network and nothing of the host writable.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

pub fn cases_file(applet: &str) -> PathBuf {
    crate::ws::root().join(format!("applets/{applet}/tests/security.yaml"))
}

pub fn has_cases(applet: &str) -> bool {
    cases_file(applet).exists()
}

/// `show`: print every stop of the race cases. `gnu`: run the races on the GNU tool as well
/// (for information: GNU has races of its own, and they do not fail the run).
pub fn run(applet: &str, case: Option<&str>, show: bool, gnu: bool) -> Result<bool> {
    let bin = crate::ws::gvnix_bin()?;
    container(&cases_file(applet), Some(&bin), applet, case, show, gnu)
}

/// The harness against small scripts that have the bugs: each must be caught.
pub fn self_check(show: bool) -> Result<bool> {
    let f = crate::ws::root().join("tests/security/self-check.yaml");
    container(&f, None, "self-check", None, show, false)
}

fn container(
    file: &Path,
    bin: Option<&Path>,
    applet: &str,
    case: Option<&str>,
    show: bool,
    gnu: bool,
) -> Result<bool> {
    if !file.exists() {
        bail!("{} does not exist", file.display());
    }
    let me = std::env::current_exe().context("current_exe")?;
    let (mut podman, tag) = crate::exec::rootless_run()?;
    podman.args([
        "--network",
        "none",
        "--hostname",
        crate::exec::REF_HOSTNAME,
        // two file systems, so a move between them is a real one; set-user-ID works on both
        "--tmpfs",
        "/s:rw,suid,exec,mode=0755,size=256m",
        "--tmpfs",
        "/o:rw,suid,exec,mode=0755,size=256m",
        // copies of the program with special modes
        "--tmpfs",
        "/p:rw,suid,exec,mode=0755,size=2g",
        // the tracer reads the memory of a process that another user runs
        "--cap-add",
        "SYS_PTRACE",
        "-e",
        "GVNIX_SECURITY_BOX=1",
        "-v",
        &format!("{}:/xtask:ro", me.display()),
        "-v",
        &format!("{}:/cases.yaml:ro", file.display()),
    ]);
    if let Some(b) = bin {
        podman.args(["-v", &format!("{}:/gvnix:ro", b.display())]);
    }
    podman.args([&tag, "/xtask", "__security", applet]);
    if let Some(c) = case {
        podman.args(["--case", c]);
    }
    if show {
        podman.arg("--show");
    }
    if gnu {
        podman.arg("--gnu");
    }
    Ok(podman.status().context("running podman")?.success())
}
