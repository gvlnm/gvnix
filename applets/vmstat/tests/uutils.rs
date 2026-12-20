//! Upstream tests ported from uutils (08 §4 step 9.2). `cargo xtask upstream vmstat --tests`
//! lists them; port each one for an in-scope flag here under its upstream name, and list the
//! rest under "Excluded upstream tests" in UPSTREAM.md. Run with `cargo xtask uutils-tests vmstat`.

#![allow(unused_imports)]
use gvnix_test::util::TestScenario;
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};

// ---- the upstream CLI suite (vendor/uutils-procps/tests/by-util/test_vmstat.rs), ported
// one test per upstream name. Every one of them runs against the real /proc, as upstream's
// do: the shapes they check (exit status, the first line, one substring) are the ones a
// live host and the reference container print the same, and the numbers themselves are the
// fixture goldens' business.

#[test]
fn test_simple() {
    new_ucmd!().succeeds();
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails().code_is(1);
}

#[test]
fn test_conflict_arg() {
    new_ucmd!().args(&["-s", "-m"]).fails().code_is(1);
}

#[test]
fn test_invalid_number() {
    // `-1` never reaches the operand parse: glibc getopt faults on it as an invalid
    // option (there is no 0 or 1 in the option string), and `0` is procps's
    // `delay must be positive integer` (vmstat.c:836-837). Both exit 1.
    new_ucmd!().arg("-1").fails().code_is(1);
    new_ucmd!().arg("0").fails().code_is(1);
}

#[test]
fn test_unit() {
    new_ucmd!().args(&["-S", "M"]).succeeds();
}

#[test]
#[cfg(target_os = "linux")]
fn test_invalid_unit() {
    new_ucmd!().args(&["-S", "x"]).fails().code_is(1);
}

#[test]
#[cfg(target_os = "linux")]
fn test_header() {
    let result = new_ucmd!().succeeds();
    assert!(result.stdout_str().starts_with("procs"));
}

#[test]
#[cfg(target_os = "linux")]
fn test_wide_mode() {
    let result = new_ucmd!().arg("-w").succeeds();
    assert!(result.stdout_str().starts_with("--procs--"));
}

#[test]
#[cfg(target_os = "linux")]
fn test_no_first() {
    // `-y` skips the since-boot first report and runs the loop once more (vmstat.c:448:
    // `else num_updates++`), so it sleeps one delay before its single report: the run
    // takes at least a second, as upstream's does.
    let time = std::time::Instant::now();
    new_ucmd!().arg("-y").succeeds();
    assert!(time.elapsed() >= std::time::Duration::from_secs(1));
}

#[test]
#[cfg(target_os = "linux")]
fn test_active() {
    let result = new_ucmd!().arg("-a").succeeds();
    assert!(
        result
            .stdout_str()
            .lines()
            .nth(1)
            .unwrap()
            .contains("active")
    );
}

#[test]
#[cfg(target_os = "linux")]
fn test_timestamp() {
    let result = new_ucmd!().arg("-t").succeeds();
    assert!(
        result
            .stdout_str()
            .lines()
            .next()
            .unwrap()
            .contains("timestamp")
    );
}

#[test]
#[cfg(target_os = "linux")]
fn test_stats() {
    new_ucmd!().arg("-s").succeeds();
}

#[test]
#[cfg(target_os = "linux")]
fn test_disk() {
    new_ucmd!().arg("-d").succeeds();
}

#[test]
#[cfg(target_os = "linux")]
fn test_disk_sum() {
    new_ucmd!()
        .arg("-D")
        .succeeds()
        .stdout_contains("inprogress IO");
}

/// uutils `picker.rs::stats_user_ticks_use_raw_user`, ported black-box: the
/// "non-nice user cpu ticks" line of `vmstat -s` is the raw `user` field of /proc/stat,
/// not `user - nice`. Both sides agree on this because procps maps `TIC_USER` to the
/// `user` field directly (`library/stat.c:200`) and prints it under that name
/// (`src/vmstat.c:886`); the loop keeps upstream's second point, where `user < nice`,
/// which a subtraction would turn negative and a raw read never is.
///
/// Upstream calls `get_stats_from` on a hand-built `ProcData`; the port builds the same
/// tree on disk — this applet's fixture tree with its `stat` line replaced — and reads the
/// two tick lines out of `-s`'s output, which is the same assertion one layer up.
#[test]
fn stats_user_ticks_use_raw_user() {
    let mut dirs = Vec::new();
    for (user, nice) in [(100, 20), (10, 20)] {
        // The applet's own fixture tree (tests/fixtures/proc), copied into a unique
        // directory so the two points do not share state, with `stat`'s cpu line replaced.
        let dir = std::env::temp_dir().join(format!("gvnix-vmstat-uutils-{user}-{nice}"));
        dirs.push(dir.clone());
        let proc = dir.join("proc");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&proc).expect("create the fixture directory");
        for name in ["meminfo", "uptime", "diskstats", "slabinfo", "vmstat"] {
            std::fs::copy(format!("tests/fixtures/proc/{name}"), proc.join(name))
                .expect("copy the fixture file");
        }
        std::fs::write(
            proc.join("stat"),
            format!(
                "cpu  {user} {nice} 0 0 0 0 0 0 0 0\ncpu0 0 0 0 0 0 0 0 0 0 0\n\
                 intr 0\nctxt 0\nbtime 1700000000\nprocesses 0\nprocs_running 0\n\
                 procs_blocked 0\n"
            ),
        )
        .expect("write the fixture stat");

        let out = new_ucmd!()
            .env("GVNIX_TEST_PROC", &proc)
            .env("GVNIX_TEST_NOW", "2026-01-01T00:00:00Z")
            .args(&["-s"])
            .run();
        assert_eq!(
            out.exit_status().code(),
            Some(0),
            "vmstat -s failed: {}",
            out.stderr_str()
        );
        let stdout = String::from_utf8_lossy(out.stdout()); // lint: allow(lossy) test output
        // The lines are procps's `%13lld <label>` (vmstat.c:886-887): 13-wide right-aligned
        // number, one space, the label.
        let tick = |label: &str| -> u64 {
            let line = stdout
                .lines()
                .find(|l| l.ends_with(label))
                .unwrap_or_else(|| panic!("no {label:?} line in\n{stdout}"));
            line.split_whitespace()
                .next()
                .expect("the number comes first")
                .parse()
                .expect("the ticks number")
        };
        assert_eq!(tick("non-nice user cpu ticks"), user);
        // The leading space keeps this off the `non-nice` line, which ends with the same
        // words but a hyphen before them.
        assert_eq!(tick(" nice user cpu ticks"), nice);
        // The subtraction upstream's test rules out would have shown 80 and -10.
        assert_ne!(tick("non-nice user cpu ticks"), user.saturating_sub(nice));
    }
    for dir in dirs {
        let _ = std::fs::remove_dir_all(dir);
    }
}

// Not an upstream test: the regression for the docs/05 §G9 clamp. The reference hangs on
// both shapes (`vmstat 2147483647` prints one report and is killed at 10 s, `[exit 124]`;
// `vmstat 1 2147483647` is the same loop), and the generated edge suite kills gvnix the
// same way unless the run is bounded. gvnix clamps every loop to MAX_UPDATES = 100
// reports (src/run.rs, NOTES.md); `-n` keeps the repeated headers out, so the line count
// is the bound plus the two header lines every report run prints. `GVNIX_TEST_MAX_SLEEP=0`
// drops the delays — ctx reads that hook from the process env, so it must be set on the
// command, not inherited. The bound must also keep the fuzz target inside libFuzzer's
// `-timeout=5` with `GVNIX_TEST_MAX_SLEEP=10` (deep round 2: `vmstat 4000` at the old
// bound of 500 was 5 s of capped sleep alone), so the `4000` shapes are pinned here too.
#[test]
fn test_huge_operands_are_clamped() {
    let proc = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/proc");
    for args in [
        vec!["-n", "2147483647"],
        vec!["-n", "1", "2147483647"],
        // the fuzz artifacts' shapes: a bare count and `delay count`
        vec!["-n", "4000"],
        vec!["-n", "1", "4000"],
    ] {
        let result = new_ucmd!()
            .env("GVNIX_TEST_MAX_SLEEP", "0")
            .env("GVNIX_TEST_PROC", proc)
            .args(&args)
            .succeeds();
        assert_eq!(result.stdout_str().lines().count(), 102);
    }
    // A finite count below the bound is untouched: `1 2` still prints exactly two
    // reports (plus the same two header lines).
    let result = new_ucmd!()
        .env("GVNIX_TEST_MAX_SLEEP", "0")
        .env("GVNIX_TEST_PROC", proc)
        .args(&["-n", "1", "2"])
        .succeeds();
    assert_eq!(result.stdout_str().lines().count(), 4);
}
