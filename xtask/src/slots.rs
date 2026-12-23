//! CPU slots of the development job queue: the heavy commands (`gate`, `ci-full`, `bench`, `fuzz`) run in a
//! slot of their host's pool, pinned to its CPUs, with build jobs to match — so two gates
//! and a merge check share one host with other heavy work without skewing each other's G10 numbers.
//!
//! The command re-runs itself under `ubox-q slot run <pool> -- …` (from `GVNIX_DEV_DIR`,
//! else this tree), which waits
//! for a free slot, pins the process tree (`taskset`), sets `UBOX_SLOT_HELD`,
//! `UBOX_SLOT_CPUS` and `CARGO_BUILD_JOBS`, renews the slot and frees it at the end. Nested
//! xtask runs see `UBOX_SLOT_HELD` and stay in their parent's slot. Pool: `UBOX_SLOT_POOL`,
//! else `gate` for Qwen (`UBOX_AGENT=qwen`) and `claude` otherwise; the CI runner sets it per
//! branch. No agentq, no token, no pool, or `GVNIX_SLOT_OFF=1`: the command runs as before
//! (`UBOX_SLOT_REQUIRED=1`, set by CI as its own user: no token is an error).

use anyhow::Result;
use std::path::PathBuf;
use std::process::Command;

use crate::ws;

/// Commands that take a slot.
pub const HEAVY: &[&str] = &["gate", "ci-full", "bench", "fuzz"];

fn token_file() -> PathBuf {
    std::env::var_os("AGENTQ_TOKEN_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/agentq/token")
        })
}

/// Runs `xtask <cmd> <args>` inside a slot and returns its exit code, or `None` when the
/// command should run here directly (already in a slot, slots off or unavailable).
pub fn run_in_slot(cmd: &str, args: &[String]) -> Result<Option<i32>> {
    if !cfg!(target_os = "linux")
        || std::env::var_os("UBOX_SLOT_HELD").is_some()
        || std::env::var("GVNIX_SLOT_OFF").is_ok_and(|v| v == "1")
    {
        return Ok(None);
    }
    let gvnix_q = ws::dev_dir()
        .unwrap_or_else(|| ws::root().to_path_buf())
        .join("tools/agents/ubox-q");
    if !gvnix_q.exists() || !token_file().exists() {
        // CI as its own user (docs/11-hosts.md) must not run unpinned: G10 would drift.
        if std::env::var("UBOX_SLOT_REQUIRED").is_ok_and(|v| v == "1") {
            anyhow::bail!(
                "UBOX_SLOT_REQUIRED=1 but no agentq token at {} (or no {})",
                token_file().display(),
                gvnix_q.display()
            );
        }
        return Ok(None);
    }
    let pool = std::env::var("UBOX_SLOT_POOL")
        .unwrap_or_else(|_| if ws::is_qwen() { "gate" } else { "claude" }.to_string());
    let who = std::env::var("UBOX_AGENT")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "xtask".into());
    let holder = std::env::var("UBOX_SLOT_HOLDER")
        .unwrap_or_else(|_| format!("{who}:xtask-{}", std::process::id()));
    let purpose = format!("xtask {cmd} {}", args.join(" "));
    let exe = std::env::current_exe()?;
    let st = Command::new(&gvnix_q)
        .args([
            "slot",
            "run",
            &pool,
            "--holder",
            &holder,
            "--purpose",
            purpose.trim(),
            "--",
        ])
        .arg(exe)
        .arg(cmd)
        .args(args)
        .current_dir(ws::root())
        .status()?;
    Ok(Some(st.code().unwrap_or(1)))
}

/// `docker run` as the caller (`--user uid:gid`, never root), pinned to the slot's CPUs when the process holds one (a container is
/// started by dockerd, so it does not inherit the caller's affinity).
pub fn docker_run() -> Command {
    let mut c = Command::new("docker");
    c.arg("run");
    // Never root (owner, 2026-12-02): every container runs as the caller.
    c.args(["--user", &crate::platform::uid_gid()]);
    // The pinned zone files, where glibc looks by default and where `TZDIR` (base_env) points,
    // so `TZ=America/New_York` means the same data on both sides of a comparison.
    let tz = crate::exec::tzdata_dir();
    c.arg("-v")
        .arg(format!("{}:/usr/share/zoneinfo:ro", tz.display()));
    c.arg("-v").arg(format!("{0}:{0}:ro", tz.display()));
    if let Ok(cpus) = std::env::var("UBOX_SLOT_CPUS")
        && !cpus.is_empty()
    {
        c.arg(format!("--cpuset-cpus={cpus}"));
    }
    c
}
