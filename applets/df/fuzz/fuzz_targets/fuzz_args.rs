#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, against a small scratch
// tree and the machine's own mount table.
//
// `df`'s arguments are paths: an operand is stat'ed, canonicalized and measured with one
// `statfs` per row, and with no operand at all the file systems listed are the entries of
// the mount table (`RunCtx::mounts`, spec card §6), never a walk. Nothing here can grow
// with the size of a tree, so the reason to bound the paths is the one docs/05 G9 gives:
// a fuzz target must not read outside its scratch tree. As in `applets/du` and
// `applets/find`, the tree is built where the stage looks, under `GVNIX_TEST_CWD` (a
// stage started by `testing::run` resolves a relative operand against that directory:
// `crates/gvnix-applet-api/src/testing.rs:233-266` (`test_cwd`), which `xtask fuzz`
// points at a scratch directory of its own and removes afterwards (`xtask/src/tools.rs:
// 129-140`), and an argument that starts with
// `/` or names `..` is rewritten to `t`, so no argument can name a path above the tree.
// When `GVNIX_TEST_CWD` is unset — `cargo fuzz run fuzz_args` straight from the command
// line — the fallback is a directory under `temp_dir()`; several forked workers build
// the same tree, and nobody may remove it. The real run is `cargo xtask fuzz df`; the
// tree is never removed, and no test of the applet writes into it.
use libfuzzer_sys::fuzz_target;

fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = match std::env::var_os("GVNIX_TEST_CWD") {
            Some(cwd) => std::path::PathBuf::from(cwd),
            None => std::env::temp_dir().join("gvnix-fuzz-df"),
        };
        // `create_dir_all` only, never removed, and every entry ignores its error: with
        // `-fork=w` several children build the same tree at once, and a name that already
        // exists is the tree they were made with.
        let _ = std::fs::create_dir_all(d.join("t/sub/deep"));
        let _ = std::fs::write(d.join("t/a.txt"), "a\n");
        let _ = std::fs::write(d.join("t/sub/b"), "bb");
        let _ = std::fs::write(d.join("t/sub/deep/c"), "");
        // a name with a space, a symlink to a file above the tree, and a dangling
        // link: the three operand shapes that make `get_point`/`get_device` answer
        // differently
        let _ = std::fs::write(d.join("t/b b.txt"), "b\n");
        #[cfg(unix)]
        {
            let _ = std::os::unix::fs::symlink("../a.txt", d.join("t/sub/l"));
            let _ = std::os::unix::fs::symlink("nowhere", d.join("t/dangling"));
        }
    });
}

fuzz_target!(|data: &[u8]| {
    setup();
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        // an argument that starts with `/` or names `..` can only be an operand or an
        // invalid value; rewriting it to `t` keeps what the parser reaches and bounds
        // the reads to the tree above
        .map(|a| if a.starts_with('/') || a.contains("..") { "t" } else { a })
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_df::Df>(&args, b"");
});
