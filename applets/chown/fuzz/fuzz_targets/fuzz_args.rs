#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, in a small scratch tree.
//
// `chown` reaches the whole host through its operands, and a `-R` walk of one of them is
// the one thing here that can run for a minute: the first input libfuzzer found to be "slow"
// was `.`, `/`, `-R`, `!` — a valid command line (the `.` spec takes GNU's
// `'.' should be ':'` warning path, `lib/userspec.c:262-285`) whose files are `/` and `!`,
// and `chown -R /` does treat `/` specially only with an explicit `--preserve-root`
// (`chown.c:157`: `bool preserve_root = false`). Both we and GNU 9.4 spend tens of seconds
// on it; nothing is wrong with either. So an absolute operand and one containing `..` are
// replaced with `t`, a name in the tree below, which is made once: a directory with a file,
// a nested directory, a symlink to a file, a dangling symlink, a link to the directory (a
// `-L` cycle), and one name with a space and a comma.
//
// An argument that starts with `/` can only be an operand or an invalid specification
// (`/x` is `invalid user`), so replacing it with a name in the tree loses nothing the
// parser can reach and keeps the walk bounded. The rewrite stays even though a run here is
// sandboxed: `Authz::confined_to` confines Write, Delete and Admin but **not** Read
// (`crates/gvnix-applet-api/src/auth.rs:13-15`), so a fuzzed `chown -R 0 /` still reads
// every directory of the host before its first `Admin` is refused — the tens of seconds
// above, inside libFuzzer's 5 s per-input limit.
//
// WHERE THE TREE IS (review round 1, FINDING 3). A stage started by `testing::run` resolves
// a relative operand against `GVNIX_TEST_CWD`, not against the process's current directory
// (`crates/gvnix-applet-api/src/testing.rs`, `test_cwd`), and `xtask fuzz` sets that variable
// to a scratch directory of its own which it removes when the run ends
// (`xtask/src/tools.rs:131-134`, `<target>.cwd`). So the tree is built **there**, and
// nothing is chdir'd to: this file used to build `/tmp/gvnix-fuzz-chown` and `set_current_dir`
// into it, which left a tree no fuzzed walk ever entered and one nobody removed. When
// `GVNIX_TEST_CWD` is unset — `cargo fuzz run fuzz_args` straight from the command line —
// there is no scratch to build in, so the fallback is a directory under
// `std::env::temp_dir()`: it keeps the target self-contained without a `tempfile` dependency
// (and several forked workers share it, so no one may remove it), and its names are then
// only reachable by an absolute operand, which the rewrite above deliberately refuses. The
// real run is `cargo xtask fuzz chown`.
use libfuzzer_sys::fuzz_target;

fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = match std::env::var_os("GVNIX_TEST_CWD") {
            Some(cwd) => std::path::PathBuf::from(cwd),
            None => std::env::temp_dir().join("gvnix-fuzz-chown"),
        };
        // Created with `create_dir_all` only, never removed: `-fork=4` runs several
        // children at once, and one of them removing the tree while another is entering
        // it is a spurious failure. The links below fail if they already exist, which is
        // the same tree they were made with.
        let _ = std::fs::create_dir_all(d.join("t/sub/deep"));
        let _ = std::fs::write(d.join("t/a.txt"), "a\n");
        let _ = std::fs::write(d.join("t/sub/b"), "bb");
        let _ = std::fs::write(d.join("t/sub/deep/c"), "");
        let _ = std::fs::write(d.join("t/w i,th.txt"), "");
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let _ = symlink("a.txt", d.join("t/link-to-file"));
            let _ = symlink("nowhere", d.join("t/dangling"));
            let _ = symlink(".", d.join("t/sub/self"));
            let _ = symlink("../a.txt", d.join("t/sub/up"));
        }
    });
}

fuzz_target!(|data: &[u8]| {
    setup();
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .map(|a| if a.starts_with('/') || a.contains("..") { "t" } else { a })
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_chown::Chown>(&args, b"");
});
