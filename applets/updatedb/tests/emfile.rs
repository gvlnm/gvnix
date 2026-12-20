//! One directory with more subdirectories than the process may open file descriptors: the one
//! answer in §2's walk that is not silence. plocate's is a `perror` of the child's own path, a
//! hint naming the doubled soft limit, exit status 1, and no database (`updatedb.cpp:678-748`,
//! `util.h`'s `exit_on_error`; NOTES.md 14 keeps the measurement this file's expectations are
//! written against).
//!
//! This is a test of its own rather than a golden case because two things have to be true of one
//! process at once, and the golden harness can arrange neither. The kernel's soft
//! `RLIMIT_NOFILE` has to be low enough that a fixture of a few hundred directories exceeds it —
//! `xtask/src/golden.rs`'s `Case` has no such field and denies unknown ones. And the walk has to
//! be allowed to *want* every one of those descriptors: the applet API budgets the descriptors an
//! applet may hold at a quarter of the soft limit (`gvnix_applet_api::dirfd`), closing and
//! reopening as it descends, so left to itself a walk under a low limit does not run out and
//! refuses nothing. `GVNIX_TEST_DIR_FDS` lifts that ceiling above the limit, which is also what
//! puts the walk into plocate's shape of one descriptor per open subdirectory. The second test
//! here is the other half of that claim: the same tree under the same limit, with the budget left
//! at its own, loses no subtree.
//!
//! Both are set by `/bin/sh`, which lowers its own limit and then `exec`s the binary in its
//! place, so the limit and the process measured are the same one. An applet's tests have no
//! `libc` to call `setrlimit` with, and a limit lowered in the test process would be lowered for
//! every other test in the binary too.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The fixture: subdirectories of one directory, more of them than `LIMIT` allows open.
const CHILDREN: usize = 200;

/// The soft `RLIMIT_NOFILE` the refusing run is given. Far below `CHILDREN`, and well above the
/// dozen or so descriptors the binary holds before it walks, so what runs out is the walk.
const LIMIT: u64 = 64;

/// The descriptor budget of the refusing run, above `LIMIT`: the walk may hold every
/// subdirectory open at once, as plocate's does.
const BUDGET: &str = "256";

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "gvnix-updatedb-emfile-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&d).unwrap();
    d
}

/// `tree/` with `CHILDREN` subdirectories, and nothing else.
fn tree(d: &Path) -> PathBuf {
    let t = d.join("tree");
    fs::create_dir_all(&t).unwrap();
    for i in 0..CHILDREN {
        fs::create_dir_all(t.join(format!("d{i:03}"))).unwrap();
    }
    t
}

/// The process's own `Max open files` limits, soft then hard; `None` where `/proc/self/limits`
/// cannot answer, which is also where the hint cannot be numbered.
fn limits() -> Option<(u64, u64)> {
    let s = fs::read_to_string("/proc/self/limits").ok()?;
    let line = s.lines().find(|l| l.starts_with("Max open files"))?;
    let mut words = line.split_whitespace();
    let soft = words.nth(3)?.parse().ok()?;
    let hard = words.next()?.parse().ok()?;
    Some((soft, hard))
}

/// `updatedb -U <tree> -o <out>` (plus `-v` when asked) in a process whose soft limit is
/// `limit` (`None` for the limit the test process already has) and whose descriptor budget is
/// `budget` (`None` for the API's own).
fn updatedb(
    tree: &Path,
    out: &Path,
    limit: Option<u64>,
    budget: Option<&str>,
    verbose: bool,
) -> (i32, String, String) {
    let bin = gvnix_test::util::get_tests_binary();
    let mut script = String::new();
    if let Some(n) = limit {
        script.push_str(&format!("ulimit -n {n} || exit 99\n"));
    }
    // `exec`, so the shell's limit is the applet's and the status reported is the applet's.
    script.push_str(&format!(
        "exec '{bin}' updatedb{} -U '{}' -o '{}'\n",
        if verbose { " -v" } else { "" },
        tree.display(),
        out.display()
    ));
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(&script);
    match budget {
        Some(b) => {
            cmd.env("GVNIX_TEST_DIR_FDS", b);
        }
        None => {
            cmd.env_remove("GVNIX_TEST_DIR_FDS");
        }
    }
    let out = cmd.output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// plocate's refusal, on a tree whose only unusual thing is how many directories are in it.
#[test]
fn a_directory_whose_opens_run_out_of_descriptors_ends_the_run() {
    let (_, hard) = match limits() {
        Some(l) => l,
        // No `/proc/self/limits`: nothing to lower, and nothing to name in the hint.
        None => return,
    };
    if hard < LIMIT {
        // A machine that will not let us lower the limit this far; not this test's business.
        eprintln!("hard limit {hard} below {LIMIT}, skipping");
        return;
    }
    let d = dir("refuse");
    let t = tree(&d);
    let out = d.join("out.db");
    let (code, stdout, stderr) = updatedb(&t, &out, Some(LIMIT), Some(BUDGET), false);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(code, 1, "plocate's status; stderr was {stderr:?}");
    assert_eq!(lines.len(), 2, "plocate's two lines, got {stderr:?}");
    assert_eq!(
        stdout, "",
        "the run is refused before it reports anything: {stdout:?}"
    );
    // The first line is `perror` of the directory whose open failed: the child's own path, with
    // no program name in front of it. Which child it is depends on `readdir`, so the name is
    // only pinned as one of the fixture's.
    let failed = lines[0]
        .strip_prefix(&format!("{}/", t.display()))
        .and_then(|r| r.strip_suffix(": Too many open files"))
        .unwrap_or_else(|| panic!("not a perror of a child of the tree: {:?}", lines[0]));
    assert!(
        failed.starts_with("d0") && failed.len() == 4,
        "the run stopped at {failed:?}, which is not one of the fixture's directories"
    );
    // The second is the hint: the limit the process was given, and twice it, with plocate's
    // backtick left open (`updatedb.cpp:709`).
    assert_eq!(
        lines[1],
        format!(
            "Hint: Try `ulimit -n {} or similar (current limit is {LIMIT}).",
            LIMIT * 2
        )
    );
    // And no database: the run stops before the writer is finished, and no temporary either —
    // the writer was opened before the walk, so `out.db.tmp-<pid>` was the live name when the
    // walk stopped, and `snapshot::Writer`'s `Drop` is what takes it away (§2: a failed run
    // leaves no file).
    assert!(
        !out.exists(),
        "a refused run leaves no database at {}",
        out.display()
    );
    let litter: Vec<String> = fs::read_dir(out.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("out.db"))
        .collect();
    assert!(
        litter.is_empty(),
        "a refused run litters the output directory with {litter:?}"
    );
    drop(fs::remove_dir_all(&d));
}

/// The other half of NOTES.md 14: with its own descriptor budget, the same walk under the same
/// limit does not run out, so it neither refuses the run nor loses the subtree — the budget is
/// why gvnix meets `EMFILE` later than plocate does, not earlier.
#[test]
fn a_low_limit_does_not_cost_a_subdirectory_of_the_walk() {
    if limits().is_none() {
        return;
    }
    let d = dir("budget");
    let t = tree(&d);
    let out = d.join("out.db");
    let (code, stdout, stderr) = updatedb(&t, &out, Some(LIMIT), None, true);
    assert_eq!(
        code, 0,
        "the budget keeps the walk inside the limit; stderr was {stderr:?}"
    );
    assert_eq!(stderr, "", "nothing to say: {stderr:?}");
    assert_eq!(
        stdout.lines().count(),
        CHILDREN,
        "every subdirectory is a row, and each is empty"
    );
    assert!(out.exists(), "the database was written after all");
    drop(fs::remove_dir_all(&d));
}

/// The same tree with the limit it likes: the refusal above is the limit's doing, and nothing
/// else about the fixture.
#[test]
fn the_same_tree_under_no_lowered_limit_is_written() {
    let d = dir("plain");
    let t = tree(&d);
    let out = d.join("out.db");
    let (code, _stdout, stderr) = updatedb(&t, &out, None, Some(BUDGET), false);
    assert_eq!(
        code, 0,
        "no lowered limit, no refusal; stderr was {stderr:?}"
    );
    assert!(out.exists(), "the database was written");
    drop(fs::remove_dir_all(&d));
}
