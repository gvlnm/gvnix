#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, in a small scratch tree.
//
// `ls` walks whatever an operand names: with no operand that is `.`, and as the fuzz runner's
// cwd that is the checkout and its `target/`; an operand like `/` walks the whole file system.
// The G9 run at 8daa3b9 timed out on `-ungnSaqqsqR … /` (`fuzz/artifacts/fuzz_args/timeout-67d9aff…`),
// which is `ls -R /`: the finding is the file system, not the applet. So the walk is bounded
// to a tree of its own and no argument may name a path outside it, as `applets/du` and
// `applets/find` do.
//
// WHERE THE TREE IS. A stage started by `testing::run` resolves a relative operand against
// `GVNIX_TEST_CWD`, not against the process's current directory
// (`crates/gvnix-applet-api/src/testing.rs:241-246`, `test_cwd`), and `xtask fuzz` sets that
// variable to a scratch directory of its own, `<target>.cwd`, which it removes when the run
// ends (`xtask/src/tools.rs:129-135`). Building the tree anywhere else would walk an empty
// directory and leave the fixture behind. When `GVNIX_TEST_CWD` is unset — `cargo fuzz run
// fuzz_args` straight from the command line — there is no scratch to build in, so the fallback
// is a directory under `temp_dir()`: the target stays self-contained without a `tempfile`
// dependency, and several forked workers share it, so nobody may remove it. The real run is
// `cargo xtask fuzz ls`.
use libfuzzer_sys::fuzz_target;

fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = match std::env::var_os("GVNIX_TEST_CWD") {
            Some(cwd) => std::path::PathBuf::from(cwd),
            None => std::env::temp_dir().join("gvnix-fuzz-ls"),
        };
        // `create_dir_all` only, never removed, and every entry ignores its error: with
        // `-fork=N` several children build the same tree at once, and a name that already
        // exists is the same tree they were made with.
        let _ = std::fs::create_dir_all(d.join("t/sub/deep"));
        let _ = std::fs::write(d.join("t/a.txt"), "a\n");
        let _ = std::fs::write(d.join("t/sub/b"), "bb");
        let _ = std::fs::write(d.join("t/sub/deep/c"), "");
        // what the hidden-file, quoting and long-format paths need: a dotfile, a name with a
        // space, a link to a file above, a link to a directory (listed as a link, and with
        // `-L`/`--classify` a directory), a dangling link
        let _ = std::fs::write(d.join("t/.hidden"), "h");
        let _ = std::fs::write(d.join("t/sp ace"), "s");
        #[cfg(unix)]
        {
            let _ = std::os::unix::fs::symlink("a.txt", d.join("t/link"));
            let _ = std::os::unix::fs::symlink("nowhere", d.join("t/dangling"));
            let _ = std::os::unix::fs::symlink("sub", d.join("t/dirlink"));
        }
    });
}

fuzz_target!(|data: &[u8]| {
    setup();
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        // an argument that starts with `/` or names `..` can only be an operand or an invalid
        // value; rewriting it to `t` keeps what the parser and the listing rules reach and
        // bounds the walk to the tree above
        .map(|a| if a.starts_with('/') || a.contains("..") { "t" } else { a })
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_ls::Ls>(&args, b"");
});
