//! The open-file limit (job 79, M5). A small `-S` means thousands of runs; a run must
//! cost no descriptor while it waits, so that `sort` succeeds under the limits GNU 9.4
//! succeeds under. Each case lowers `RLIMIT_NOFILE` (soft) for the process that runs
//! `sort` — `ulimit -Sn` in `sh -c`, the way the ported
//! `test_batch_size_above_fd_limit_is_rejected` sets its limit — and checks the output
//! byte for byte. `xtask gate` runs the tests with the limit this machine pins
//! (`.ci/machine.yaml`), so the low limit belongs here, in the test that needs it.
//!
//! The commands are run through `sh -c 'ulimit -Sn N || exit 9; exec "$@"'`, with the
//! program and its arguments as the shell's own positional parameters: no quoting, and a
//! limit the shell could not set fails the test instead of quieting it.

// `ulimit`, `/bin/sh`, and the mode bits below: this file is for a unix host.
#![cfg(unix)]

use gvnix_test::util::get_tests_binary;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The upstream fixture: 20 000 unsigned integers, one per line, no duplicates
/// (`tests/fixtures/sort/`, as `test_buffer_sizes` and `test_merge_batches` use it).
const EXT_SORT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/sort/ext_sort.txt"
);

/// `sh -c` with the limit set, then the program and its arguments as `$@` (`$0` is a
/// placeholder, so it is not part of `$@` and nothing here needs escaping).
fn sorted_under_limit(soft: u32, cwd: Option<&Path>, args: &[&str]) -> (i32, Vec<u8>, Vec<u8>) {
    let script = format!("ulimit -Sn {soft} || exit 9; exec \"$@\"");
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c")
        .arg(script)
        .arg("fd-limit")
        .arg(get_tests_binary());
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    // the applet is chosen by its first argument, as every test of the multi-call binary does
    let out = cmd
        .args(["sort"])
        .args(args)
        .output()
        .expect("run gvnix sort");
    (out.status.code().unwrap_or(-1), out.stdout, out.stderr)
}

/// A directory under TMPDIR, named for this test process, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let p =
            std::env::temp_dir().join(format!("gvnix-sort-fdlimit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("create the scratch directory");
        Dir(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The fixture read as numbers: `-n` on these lines (unsigned, no separator, no
/// duplicate value) is their numeric order, and this asserts that they are.
fn ext_sort_numbers() -> Vec<u64> {
    let text = std::fs::read_to_string(EXT_SORT).expect("read the fixture");
    text.lines()
        .map(|l| {
            l.trim_end_matches('\n')
                .parse::<u64>()
                .unwrap_or_else(|_| panic!("{}: not a plain unsigned integer", EXT_SORT))
        })
        .collect()
}

fn joined(mut v: Vec<u64>) -> Vec<u8> {
    v.sort_unstable();
    let mut out = Vec::new();
    for n in v {
        out.extend_from_slice(n.to_string().as_bytes());
        out.push(b'\n');
    }
    out
}

/// The mechanism every case here depends on: the process the shell execs really does
/// get the lower limit. The message is the applet's own `--batch-size` check against the
/// rlimit (GNU's `specify_nmerge`, sort.c:1344-1376), so it reports the limit the child
/// sees.
#[test]
fn the_child_sees_the_lower_limit() {
    let (code, _, err) = sorted_under_limit(27, None, &["--batch-size=31"]);
    // only the locale-independent parts of the message (`quote()` renders the value as
    // ‘31’ or '31' depending on the locale; the ported test pins both forms)
    let err = String::from_utf8_lossy(&err);
    assert_eq!(code, 2, "{}", err.trim());
    assert!(err.contains("too large"), "{err}");
    assert!(
        err.contains("maximum --batch-size argument with current rlimit is 24"),
        "{err}"
    );
}

/// `-n -S 150b` on the fixture is thousands of runs. The usual soft limit of 1024 is
/// where it used to fail (`Too many open files`, exit 2); GNU 9.4 succeeds here and, as
/// measured on the same machine, down to a limit of 16.
#[test]
fn many_runs_survive_the_usual_soft_limit() {
    let want = joined(ext_sort_numbers());
    for soft in [1024u32, 64, 32] {
        let (code, out, err) = sorted_under_limit(soft, None, &["-n", "-S", "150b", EXT_SORT]);
        assert_eq!(
            code,
            0,
            "limit {soft}: {}",
            String::from_utf8_lossy(&err).trim()
        );
        assert_eq!(out, want, "limit {soft} changed the output");
    }
}

/// The same with `-m`: 200 sorted inputs, merged in batches. The inputs of one batch are
/// open at once, and a merged batch joins the rest as a name, not as a descriptor; with
/// a limit of 32 the merge that kept its batches open ran out of descriptors before all
/// 200 inputs were merged.
#[test]
fn merging_many_inputs_survives_a_low_soft_limit() {
    let d = Dir::new("merge");
    let mut all = Vec::new();
    // 200 files of 10 ascending numbers each: every operand is sorted, as `-m` requires,
    // so `-m` and a plain sort give the same output and both are checked.
    for i in 0..200 {
        let mut chunk: Vec<u64> = (0..10).map(|j| (i * 7919 + j * 31) % 999_983).collect();
        chunk.sort_unstable();
        all.extend(chunk.iter());
        std::fs::write(
            d.path().join(format!("f{i:03}.txt")),
            chunk
                .iter()
                .map(|n| format!("{n}\n"))
                .collect::<String>()
                .into_bytes(),
        )
        .expect("write an input");
    }
    let names: Vec<String> = (0..200).map(|i| format!("f{i:03}.txt")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();

    for soft in [1024u32, 64, 32] {
        let mut args = vec!["-n", "-m"];
        args.extend(names.iter().copied());
        let (code, out, err) = sorted_under_limit(soft, Some(d.path()), &args);
        assert_eq!(
            code,
            0,
            "limit {soft}: {}",
            String::from_utf8_lossy(&err).trim()
        );
        assert_eq!(out, joined(all.clone()), "limit {soft} changed the output");
    }
}

/// A `--batch-size` the descriptors cannot open at once is used as far as they allow,
/// not refused and not attempted: each pair below is soft − 3, the largest value the
/// applet's own check against the rlimit lets through (GNU's `specify_nmerge`), and more
/// than a merge can open here — without the cap in `merge_batch` the merge dies of
/// `open failed: /tmp/sort…: Too many open files`.
#[test]
fn a_batch_size_too_large_for_the_descriptors_is_capped() {
    let want = joined(ext_sort_numbers());
    for (soft, batch) in [(32u32, "29"), (64, "61"), (96, "93")] {
        let (code, out, err) = sorted_under_limit(
            soft,
            None,
            &["-n", "-S", "150b", "--batch-size", batch, EXT_SORT],
        );
        assert_eq!(
            code,
            0,
            "limit {soft} --batch-size {batch}: {}",
            String::from_utf8_lossy(&err).trim()
        );
        assert_eq!(
            out, want,
            "limit {soft} --batch-size {batch} changed the output"
        );
    }
}

/// Nothing is left behind: every run is removed once it has been merged, and the rest
/// when the run ends. `-T` says where the runs go, so an empty directory is the proof —
/// and the failing second run proves the directory is the one that was used.
#[test]
fn a_small_buffer_leaves_no_temporary_file() {
    let d = Dir::new("left");
    let (code, out, err) = sorted_under_limit(
        64,
        None,
        &[
            "-n",
            "-S",
            "150b",
            "-T",
            &d.path().to_string_lossy(),
            EXT_SORT,
        ],
    );
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err).trim());
    assert_eq!(out, joined(ext_sort_numbers()));
    let left: Vec<String> = std::fs::read_dir(d.path())
        .expect("read the temporary directory")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert!(left.is_empty(), "left behind: {left:?}");

    // the control: with the same directory unreadable and unwritable, the same command
    // cannot run — so the empty directory above was not an unused one
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o500))
        .expect("read-only temporary directory");
    let (code, _, err) = sorted_under_limit(
        64,
        None,
        &[
            "-n",
            "-S",
            "150b",
            "-T",
            &d.path().to_string_lossy(),
            EXT_SORT,
        ],
    );
    assert_eq!(code, 2);
    assert!(
        String::from_utf8_lossy(&err).contains("cannot create temporary file in"),
        "{}",
        String::from_utf8_lossy(&err).trim()
    );
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).expect("writable");
}

/// A sort that dies of the limit leaves nothing behind. Which limit that starts being is
/// not assumed: the command needs the core's own few descriptors on top of the merge's,
/// and how many that is, and so which open is the one that fails, depends on how the test
/// launches it — from a shell under a shell here the sort works at 11 and fails at 10 in a
/// merge; in CI it failed at another open at the same limit. So every limit in the list is
/// tried, and at the first limit where it fails the error is a
/// `…: Too many open files` with status 2 and `-T DIR` is empty. A run that was written
/// is removed whether a merge took it or the process gave up. GNU reaches a soft limit of
/// six for this command; the limits where it no longer works here are within a few of
/// that, and what is between them is the core's own descriptors, not one per run.
#[test]
fn a_sort_that_dies_of_the_limit_leaves_nothing_behind() {
    let mut died: Vec<u32> = Vec::new();
    for soft in [1024u32, 512, 256, 128, 64, 32, 24, 16, 12, 10, 8, 6, 5] {
        let d = Dir::new(&format!("die-{soft}"));
        let (code, _, err) = sorted_under_limit(
            soft,
            None,
            &[
                "-n",
                "-S",
                "150b",
                "-T",
                &d.path().to_string_lossy(),
                EXT_SORT,
            ],
        );
        if code == 0 {
            continue;
        }
        died.push(soft);
        let err = String::from_utf8_lossy(&err);
        assert_eq!(code, 2, "limit {soft}: {err}");
        assert!(err.contains("Too many open files"), "limit {soft}: {err}");
        let left: Vec<String> = std::fs::read_dir(d.path())
            .expect("read the temporary directory")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        assert!(left.is_empty(), "limit {soft}, left behind: {left:?}");
        break; // the first limit that bites is the one worth reading: below it every
        // open fails, and which one loses says nothing about the runs
    }
    assert!(
        !died.is_empty(),
        "the sort survived every limit down to 5: the low limit never reached it"
    );
}

/// What the design is about, measured: while the sort runs, the runs it holds open are
/// the levels' bound, not one per run. Both counts are read from `/proc/<pid>/fd` while
/// the sort works — every descriptor, and the ones that point into the temporary
/// directory (an unnamed run is still named there, as the target of its descriptor) — so
/// a sample missed is a peak under the bound, and the case can only fail on an
/// implementation that lets the runs pile up.
#[cfg(target_os = "linux")]
#[test]
fn the_open_runs_stay_in_levels() {
    let d = Dir::new("peak");
    let in_dir = Dir::new("peak-in");
    // 20 000 lines with a 512-byte buffer: 1112 runs on this tree, merged 16 at a time.
    // The input is in another directory: `-T` names the one that must end up empty.
    let input = in_dir.path().join("in.txt");
    let numbers: Vec<u64> = ext_sort_numbers();
    std::fs::write(
        &input,
        numbers
            .iter()
            .map(|n| format!("{n}\n"))
            .collect::<String>()
            .into_bytes(),
    )
    .expect("write the input");

    let mut cmd = Command::new(get_tests_binary());
    cmd.args(["sort", "-n", "-S", "512b", "-T"])
        .arg(d.path())
        .arg(&input);
    let mut child = cmd.spawn().expect("start gvnix sort");
    let fds = format!("/proc/{}/fd", child.id());
    let tmp = d.path().to_path_buf();
    let mut peak = 0;
    let mut peak_runs = 0;
    loop {
        if let Ok(rd) = std::fs::read_dir(&fds) {
            let links: Vec<std::path::PathBuf> = rd
                .filter_map(|e| e.ok())
                .filter_map(|e| std::fs::read_link(e.path()).ok())
                .collect();
            peak = peak.max(links.len());
            peak_runs = peak_runs.max(links.iter().filter(|t| t.starts_with(&tmp)).count());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                assert!(status.success(), "sort failed");
                break;
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(1)),
            Err(e) => panic!("waiting: {e}"),
        }
    }
    // A run is one descriptor from the moment it is made, so the count is what is
    // bounded: held in levels, the runs open at once are at most `(nmerge-1) × levels +
    // nmerge` (engine::runs_open_bound), `levels` being how deep a cascade of batches of
    // 16 goes. This input makes 1112 runs — at most one per line, so at most 20 000, and
    // 20 000 runs reach 5 levels at a batch of 16: (16-1)×5 + 16 = 91. Measured on this
    // tree: 36 run descriptors, 45 all told, over 3 levels; one per run would be 1112.
    // (0.1.7's peak was its batch alone because its runs waited as names and cost
    // nothing — and a signal left 1143 of those names behind.)
    assert!(
        peak_runs > 0,
        "the sort opened no run under {}: the case proves nothing",
        d.path().display()
    );
    assert!(
        peak_runs <= 91,
        "{peak_runs} run descriptors were open at once; the bound at a batch of 16 over \
         the 5 levels 20 000 runs can reach is (16-1)*5+16 = 91"
    );
    assert!(
        peak <= 100,
        "{peak} descriptors were open at once; the runs and the core's own few must stay \
         under the bound, not one per run"
    );
    assert!(
        std::fs::read_dir(d.path()).is_ok_and(|r| r.count() == 0),
        "a run was left in the temporary directory"
    );
}
