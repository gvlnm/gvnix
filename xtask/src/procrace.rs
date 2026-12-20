//! `cargo xtask proc-race [--tries N]` (docs/03 C55.6): the pkill race test in the pinned
//! container. Each container has its own pid namespace; with `CAP_SYS_ADMIN` and AppArmor
//! off for it, the test bind-mounts `/proc/sys/kernel/ns_last_pid` (that file only, the rest
//! of `/proc/sys` stays read-only) writable, so it can hand a freed pid to the next child.

use anyhow::{Context, Result, bail};
use std::path::PathBuf;

/// Builds `crates/gvnix-sys/tests/proc_race.rs` and returns its executable.
fn build() -> Result<PathBuf> {
    let out = crate::ws::cargo()
        .args([
            "test",
            "-p",
            "gvnix-sys",
            "--test",
            "proc_race",
            "--no-run",
            "--message-format=json-render-diagnostics",
        ])
        .output()?;
    if !out.status.success() {
        bail!(
            "building the race test failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    for l in String::from_utf8_lossy(&out.stdout).lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(l) else {
            continue;
        };
        if v["target"]["name"] == "proc_race"
            && let Some(e) = v["executable"].as_str()
        {
            return Ok(PathBuf::from(e));
        }
    }
    bail!("cargo did not report the proc_race test executable")
}

pub fn run(tries: usize) -> Result<bool> {
    let exe = build()?;
    // rootless Podman (owner, 2026-12-02: no root anywhere): SYS_ADMIN for the ns_last_pid
    // mount is a capability of container root, which there is the caller on the host
    let (mut podman, tag) = crate::exec::rootless_run()?;
    let script = "f=/proc/sys/kernel/ns_last_pid; mount --bind $f $f && \
                  mount -o remount,bind,rw $f && \
                  exec /race --ignored --test-threads 1 --nocapture";
    let st = podman
        .args([
            "--network",
            "none",
            "--cap-add",
            "SYS_ADMIN",
            "--security-opt",
            "apparmor=unconfined",
            "-e",
            &format!("GVNIX_RACE_N={tries}"),
            "-v",
            &format!("{}:/race:ro", exe.display()),
            &tag,
            "bash",
            "-c",
            script,
        ])
        .status()
        .context("running docker")?;
    Ok(st.success())
}
