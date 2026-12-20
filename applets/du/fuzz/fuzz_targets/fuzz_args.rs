#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, in a small scratch tree.
//
// `du` with no operand, or with `.`, walks the working directory — as the fuzz runner's cwd
// that is the checkout and its `target/`, and an argument like `/` walks the whole file
// system: no run finishes, and the finding is the file system, not the applet. So the walk is
// bounded to a tree of its own and no argument may name a path outside it, as `applets/find`
// and `applets/chown` do.
//
// WHERE THE TREE IS (review round 1, REQUIRED 2). A stage started by `testing::run` resolves
// a relative operand against `GVNIX_TEST_CWD`, not against the process's current directory
// (`crates/gvnix-applet-api/src/testing.rs:241-246`, `test_cwd`), and `xtask fuzz` sets that
// variable to a scratch directory of its own, `<target>.cwd`, which it removes when the run
// ends (`xtask/src/tools.rs:129-135`). This file used to build `temp_dir()/gvnix-fuzz-du` and
// `set_current_dir` into it, so the 60 s of G9 walked an *empty* directory — never `t/`, its
// links, or its cycle — and left a tree in /tmp that nothing removed. The tree is built where
// the stage will look. When `GVNIX_TEST_CWD` is unset — `cargo fuzz run fuzz_args` straight
// from the command line — there is no scratch to build in, so the fallback is a directory
// under `temp_dir()`: the target stays self-contained without a `tempfile` dependency, and
// several forked workers share it, so nobody may remove it. The real run is `cargo xtask
// fuzz du`; the measured before/after of this change is in PR.md.
use libfuzzer_sys::fuzz_target;

fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = match std::env::var_os("GVNIX_TEST_CWD") {
            Some(cwd) => std::path::PathBuf::from(cwd),
            None => std::env::temp_dir().join("gvnix-fuzz-du"),
        };
        // `create_dir_all` only, never removed, and every entry ignores its error: with
        // `-fork=4` several children build the same tree at once, and a name that already
        // exists is the same tree they were made with.
        let _ = std::fs::create_dir_all(d.join("t/sub/deep"));
        let _ = std::fs::write(d.join("t/a.txt"), "a\n");
        let _ = std::fs::write(d.join("t/sub/b"), "bb");
        let _ = std::fs::write(d.join("t/sub/deep/c"), "");
        let _ = std::fs::write(d.join("t/pats"), "*.txt\nsub\n");
        let _ = std::fs::write(d.join("t/list"), "t\0t/sub\0\0");
        #[cfg(unix)]
        {
            // a link to a file above, a link to the directory itself (the `-L` cycle), a
            // dangling link, a link to `..` (out of the tree, refused by `-P`'s cycle check),
            // and a second name for one inode
            let _ = std::os::unix::fs::symlink("../a.txt", d.join("t/sub/l"));
            let _ = std::os::unix::fs::symlink("t", d.join("t/cyc"));
            let _ = std::os::unix::fs::symlink("nowhere", d.join("t/dangling"));
            let _ = std::os::unix::fs::symlink("..", d.join("t/sub/up"));
            let _ = std::fs::hard_link(d.join("t/a.txt"), d.join("t/hard"));
        }
    });
}

fuzz_target!(|data: &[u8]| {
    setup();
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        // an argument that starts with `/` or names `..` can only be an operand or an
        // invalid value; rewriting it to `t` keeps what the parser reaches and bounds the
        // walk to the tree above
        .map(|a| if a.starts_with('/') || a.contains("..") { "t" } else { a })
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_du::Du>(&args, b"");
});
