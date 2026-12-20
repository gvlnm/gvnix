//! C4.8 acceptance: `tee` to two branches into a `join` that drains one input first passes
//! 256 MiB per branch with bounded memory and no deadlock. Alone in its test binary, so the
//! peak RSS is this test's.

mod support;
use std::time::Duration;
use support::*;

fn hwm_kib() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    s.lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        .unwrap()
}

#[test]
fn diamond_256mib_bounded_rss() {
    let dir = tempfile::tempdir().unwrap();
    let chunks = (256 << 20) / CHUNK;
    let before = hwm_kib();
    let seen = run(
        &spill_plan(dir.path()),
        chunks,
        JoinMode::DrainLeftFirst,
        Duration::from_secs(300),
    )
    .expect("deadlock");
    let n = chunks * (CHUNK / LINE);
    assert_eq!(seen, Seen { left: n, right: n });
    let grew = hwm_kib().saturating_sub(before);
    // 256 MiB went through the right branch while join read only the left: it sat on disk.
    // Memory: two 16-message bounded edges (~2 MiB), 4 MiB per spill edge, write/read
    // buffers, thread stacks (measured: ~6 MiB).
    eprintln!("peak RSS grew by {grew} KiB");
    assert!(grew < 24 << 10, "peak RSS grew by {grew} KiB");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
