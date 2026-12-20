#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, over a fixture tree
// built in the fuzz scratch directory.
//
// WHY A FIXTURE AT ALL. `cp` does what its arguments name on the file system, and
// `testing::run` resolves a relative operand against `GVNIX_TEST_CWD`
// (`crates/gvnix-applet-api/src/testing.rs:228-234`), which `cargo xtask fuzz` points at a
// scratch directory of its own. Without a fixture, almost every run would measure the same
// `cannot stat`, and the fuzzer would spend its budget on the file system rather than on
// `cp`. The same guard, for the same reason, is in `applets/du` and `applets/mv`.
//
// WHY NO ARGUMENT MAY LEAVE THE TREE. Since api-0.52 a stage whose `GVNIX_TEST_CWD` is set
// may not write, delete or change anything outside it (docs/CHANGELOG.md, api-0.52/§54), so
// an absolute path is refused — but a `..` in a name is still worth removing before it
// reaches the applet: the check resolves it through the file system (api-0.54) and the
// answer is a decision about the *host*, not about `cp`. Rewriting such an argument to
// `t/` keeps everything the parser and the copy engine reach.
//
// WHY THE FIXTURE IS REBUILT FOR EVERY INPUT, AND HOW GROWTH IS BOUNDED. `cp` writes
// destinations, so an input leaves files behind: `cp -R u u` makes `u/u`, `cp -r d ''`
// copies `d` into the scratch root itself (an empty destination operand is looked up as
// `.`, copy.c:2217-2218), and a name the fuzzer picks again then names a *bigger* tree
// than the one the fixture describes. Left alone, the scratch grows over a session and a
// later, ordinary input spends libFuzzer's 5 s walking a copy some earlier input made —
// which is what `timeout-dec8c66588ccb37daf1a2e40a6dcc9528843c84f` reported on CI. So
// `reset()` removes the tree and `fixture()` rebuilds it at the start of every input: what
// one input measures is what the fixture allows, never what the last hundred left behind.
//
// Growth inside a single input is bounded by the copy engine, not by this reset: a
// recursive copy into itself stops at `PATH_MAX` (the `name too long` path, which
// `src/run.rs::following_a_cyclic_link_terminates_with_a_name_too_long` pins), and the
// fixture is 14 entries, so one input can make at most a few hundred.
//
// WHY `t/cyc` LOOPS TO ITSELF AND NOT TO `t`. It was `t/cyc -> t`, a link to the tree that
// holds it. With such a link an ordinary input — `-Rlp . <x> t t u u t`, which is what
// `timeout-b45b0c3a` and nine of its neighbours in the corpus decode to — copies the tree
// into a directory inside itself, and the copy *creates* the target of the link at every
// level: the walk follows `cyc` into the copy it just made, which holds another `cyc`, and
// so on to `PATH_MAX`. That shape is the reference's, not ours alone: GNU cp 9.4 on the
// same tree makes 10 243 entries 1 026 levels deep in 2.7 s and answers `File name too
// long`; we reach the same answer, but 882 494 `readlink` and ~50 s — opening a directory
// goes through `AuthFs::open_dir`, which canonicalizes its name, so a walk `d` deep costs
// `O(d^2)` in the *core* (the same cost `NOTES.md` records for `cp -R` of a deep tree, and
// the same one `auth.rs`'s note on `check_resolved_path` is about). Depth and behaviour are
// bounded; the per-entry cost is not ours to fix here, so the depth one input may ask for
// is bounded in the harness — as `applets/split`'s target bounds the files one input may
// make. A link to itself is still the cycle the `-L` path meets (`cannot stat 't/cyc': Too
// many levels of symbolic links`, which is what both sides say), but it cannot be re-entered
// by a copy, so the walk stays inside the fixture; the walk to `PATH_MAX` keeps its own test
// in `run.rs`.
//
// WHY ONE SCRATCH PER WORKER. `-fork=N` runs several workers over the directory we are
// handed, and this target deletes that directory at the start of every input. Measured over
// CI's corpus with `-timeout=5`, same binary, same corpus, one directory:
//
// * `-fork=0`, one process: no unit starts with more than 42 entries, the slowest unit is
//   47 ms, and 90 s of the budget finds nothing.
// * `-fork=2`, one shared directory: units start with up to 1 707 entries and take up to
//   3 233 ms, and libFuzzer reports `timeout after 6 seconds` — at 97 s of the budget on
//   CI, at 160 s here — for an input that runs in 1 ms on its own. One worker is removing
//   the tree while another is building the fixture and copying in it, so `remove_dir_all`
//   answers `ENOTEMPTY` for a directory that is being filled again (its errors are ignored,
//   as they must be for a tree another process owns), and what is left is inherited by the
//   next input of *either* worker. The per-input reset only bounds a run when no one else
//   is writing the tree, so the tree each of us copies is named by our own process id.
use libfuzzer_sys::fuzz_target;

/// The tree **this process** copies in: the scratch `cargo xtask fuzz` points us at, with a
/// component for our process id, and `GVNIX_TEST_CWD` is set to the same path so the stage
/// resolves its operands there too. `cargo fuzz run` straight from the command line has no
/// scratch, so the root falls back to `temp_dir()`.
fn scratch() -> std::path::PathBuf {
    // Once per process: `reset` and `fixture` both ask, and the second call must not add a
    // component to the path the first put in the environment. (It did, when this was written
    // naively: the scratch of every unit was a directory deeper than the last, and the walk
    // paid for it — 44 units in 110 s went past the 1 GiB ceiling libFuzzer is given.)
    static OWN: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    OWN.get_or_init(|| {
        let root = std::env::var_os("GVNIX_TEST_CWD")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let d = root.join(format!("w{}", std::process::id()));
        // A fork worker is single-threaded here and nothing in the process reads the
        // environment concurrently, which is what makes this `set_var` sound. The parent's
        // value names the shared directory; every worker repoints itself at its own before
        // its first run.
        unsafe { std::env::set_var("GVNIX_TEST_CWD", &d) };
        d
    })
    .clone()
}

/// The entries the fixture makes, so `reset` knows what to take away and a test can see
/// what a run added. `t/no` is the unreadable one; it is opened before it is removed.
const DIRS: &[&str] = &["t/sub/deep", "u", "t/no"];
const FILES: &[(&str, &str)] = &[
    ("t/a.txt", "a\n"),
    ("t/b.txt", ""),
    ("t/sub/c", "cc"),
    ("t/sub/deep/d", ""),
];

/// Open every directory of the scratch again, so a `remove_dir_all` of the unreadable one
/// (`t/no`, mode 0300) can go through. Depth first: a directory must be openable before
/// its entries can be unlinked.
#[cfg(unix)]
fn open_again(d: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(rd) = std::fs::read_dir(d) else {
        let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
        return;
    };
    for e in rd.flatten() {
        if e.path().is_dir() {
            open_again(&e.path());
        }
        let _ = std::fs::set_permissions(e.path(), std::fs::Permissions::from_mode(0o700));
    }
}

/// Take the whole scratch away, so an input cannot inherit the copies of the inputs before
/// it. Errors are ignored: a name that is already gone is the outcome we want, and a
/// directory we cannot enter is opened by `open_again` first — the entries are ours alone
/// now, see the note on [`scratch`].
fn reset() {
    let d = scratch();
    #[cfg(unix)]
    open_again(&d);
    let _ = std::fs::remove_dir_all(&d);
}

/// The sources to copy, a directory to copy a tree into, links for the dereference flags, a
/// FIFO for the special-file path, and an unreadable entry for the error path. Every
/// creation is idempotent, and this process is the only one that builds them.
fn fixture() {
    let d = scratch();
    for dir in DIRS {
        let _ = std::fs::create_dir_all(d.join(dir));
    }
    for (f, body) in FILES {
        let _ = std::fs::write(d.join(f), body);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs;
        use std::os::unix::fs::PermissionsExt;
        // a link to a file above, a link to itself (the cycle the `-L` path meets; bounded,
        // see the note above), a dangling link, and a second name for one inode
        let _ = fs::symlink("../a.txt", d.join("t/sub/l"));
        let _ = fs::symlink("cyc", d.join("t/cyc"));
        let _ = fs::symlink("nowhere", d.join("t/dangling"));
        let _ = std::fs::hard_link(d.join("t/a.txt"), d.join("t/hard"));
        // a directory the walk cannot enter: the `cannot access` diagnostic
        let _ = std::fs::set_permissions(d.join("t/no"), std::fs::Permissions::from_mode(0o300));
    }
}

fuzz_target!(|data: &[u8]| {
    reset();
    fixture();
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        // an argument that starts with `/` or names `..` can only be an operand or an
        // invalid value; rewriting it keeps what the parser reaches and bounds the copy
        // to the tree above
        // A long argument only makes the parse slower; a name that leaves the tree makes
        // a `-R` copy reach the whole filesystem, which reads as a hang (05 §G9 asks for
        // the *behaviour*, not for a 5 s budget spent on one unit).
        .map(|a| {
            if a.starts_with('/') || a.split('/').any(|c| c == "..") {
                "t/a.txt"
            } else {
                a
            }
        })
        .map(|a| if a.len() > 32 { "t/a.txt" } else { a })
        .take(8)
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_cp::Cp>(&args, b"");
});
