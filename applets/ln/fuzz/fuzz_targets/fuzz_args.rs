#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, in a small scratch tree.
//
// `ln` names files, so the run needs a tree of its own and no argument may name a
// path outside it — the pattern `applets/du`, `applets/find` and `applets/chown`
// set in their `fuzz_args` (05 §G9). `applets/rm`'s target does not build one,
// because a name it is given is removed rather than read.
//
// WHERE THE TREE IS. A stage started by `testing::run` works in `GVNIX_TEST_CWD`
// when that is set (`crates/gvnix-applet-api/src/testing.rs:233-246`, `test_cwd`),
// and `xtask fuzz` points it at a scratch directory of its own which it removes
// when the run ends (`xtask/src/tools.rs:134-137`, and `:171`). So the tree is
// built there: the names the arguments reach are the names it made, and nothing
// is left behind. When `GVNIX_TEST_CWD` is unset — `cargo fuzz run fuzz_args`
// straight from the command line — there is no scratch to build in, so the
// fallback is a directory under `temp_dir()`: the target stays self-contained
// without a `tempfile` dependency, and with `-fork=N` several workers share it,
// so nobody may remove it.
//
// WHY `/` AND `..` ARE REWRITTEN. Under the fuzz runner the stage is confined to
// that directory (`crates/gvnix-applet-api/src/auth.rs:13-15`: "Write, Delete and
// Admin are refused outside this directory", `Authz::confined_to` at `auth.rs:58`),
// and the check resolves `..` and symbolic links first (`auth.rs:52-56`: "Paths
// are resolved through `..` and symbolic links before the test … so links a
// fuzzed `ln` makes do not lead out"). An absolute operand or a `..` is therefore
// refused and the run says nothing about the applet — and for `-r` such a name
// is what makes the target text cross the file system. Rewriting it to `t`
// keeps the shape the parser reaches and keeps the effect inside the tree.
//
// The tree carries the shapes the applet's own branches ask about: a file, a
// directory, a symbolic link to each, a dangling link, and a second name for one
// inode (the same-entry test, `ln.c:242-271`). What it does NOT carry is a name that
// re-embeds itself (`self -> self/self`): since REVIEW.md round 1, item 2, `-r` asks
// the core's canonicalizer, which walks such a name forever — exactly as the reference
// does (NOTES.md, measured) — and G9 may not ask a run for an answer that has none.
// A previous input can also *make* such a name (`ln -s q/x q`), so the target prunes
// them before every input (`prune_unbounded`, below).
use libfuzzer_sys::fuzz_target;

/// Where the tree is: `setup` builds it there, `prune_unbounded` looks there too.
fn tree_dir() -> std::path::PathBuf {
    match std::env::var_os("GVNIX_TEST_CWD") {
        Some(cwd) => std::path::PathBuf::from(cwd),
        None => std::env::temp_dir().join("gvnix-fuzz-ln"),
    }
}

fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = tree_dir();
        // `create_dir_all` only, never removed, and every error ignored: with `-fork=N`
        // several children build the same tree at once, and a name that already exists
        // is the same tree they were made with.
        let _ = std::fs::create_dir_all(d.join("t/sub"));
        let _ = std::fs::write(d.join("t/a"), "a\n");
        let _ = std::fs::write(d.join("t/sub/b"), "b\n");
        #[cfg(unix)]
        {
            // a link to a file (`-L`, `-P`, `-n`), a link to a directory (`-n`, a hard
            // link to it), a dangling link (`-L`'s `failed to access`), and a second
            // name for one inode (the same-entry test). Deliberately NO name that
            // re-embeds itself (`self -> self/self`): `-r`'s walk of such a name is
            // `canonicalize_filename_mode (…, CAN_MISSING)`, whose cycle test compares
            // *(parent directory, remaining text)* at every step
            // (`lib/canonicalize.c:344-362`), so it leaves different text every step
            // and never ends — in the reference either (NOTES.md, measured;
            // `CONTRACT_REQUEST.md` §3 keeps the ask for a bound open). G9's 5 s per
            // input cannot ask for an answer GNU does not give; `-L` is unaffected,
            // since it asks the kernel, which bounds the follow at `MAXSYMLINKS`.
            let _ = std::os::unix::fs::symlink("a", d.join("t/l"));
            let _ = std::os::unix::fs::symlink("sub", d.join("t/dl"));
            let _ = std::os::unix::fs::symlink("nowhere", d.join("t/dangling"));
            let _ = std::fs::hard_link(d.join("t/a"), d.join("t/hard"));
        }
    });
}

/// Remove the names whose walk cannot finish, before the next input runs. The tree
/// outlives one input, so an earlier one may have left a link that re-embeds itself
/// — `q -> q/x`, made by a plain `ln -s q/x q` — and the `CAN_MISSING` walk `-r`
/// runs never reaches a fixed point on such a name (the reference does the same:
/// NOTES.md, measured 3.26 GB at 120 s). The kernel's own bound recognises them:
/// `stat` with follow stops after `MAXSYMLINKS` = 40 traversals and
/// answers `ELOOP`, and the walk of any name the kernel resolves ends,
/// because it expands at most 40 links. A dangling link (`ENOENT`) is left alone: the
/// reference answers those. A plain cycle the runs made (`a -> b`, `b -> a`) is
/// removed with them, since the kernel refuses it too; the answers it does have stay
/// pinned by `tests/golden/text.yaml:ln-sr-loop`, `ln-sr-two-link-cycle` and
/// `run.rs`'s tests. Every error is ignored: with `-fork=N` another worker may have
/// taken the name already.
fn prune_unbounded() {
    let mut stack = vec![tree_dir()];
    for _ in 0..4000 {
        if stack.is_empty() {
            break;
        }
        let next = stack.pop().unwrap();
        let rd = match std::fs::read_dir(next) {
            Ok(rd) => rd,
            Err(_) => continue,
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_symlink() {
                let unbounded = match std::fs::metadata(&p) {
                    Ok(_) => false,
                    // ELOOP: the name is a link chain the kernel will not walk
                    Err(x) => x.raw_os_error() == Some(applet_ln::platform::ELOOP),
                };
                if unbounded {
                    let _ = std::fs::remove_file(p);
                }
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            }
        }
    }
}

fuzz_target!(|data: &[u8]| {
    setup();
    prune_unbounded();
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        // an argument that starts with `/` or names `..` can only be an operand or
        // an option value; rewriting it to `t` bounds the work to the tree above
        .map(|a| if a.starts_with('/') || a.contains("..") { "t" } else { a })
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_ln::Ln>(&args, b"");
});
