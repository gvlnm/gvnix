#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, in a small scratch tree.
//
// The scaffold's target ran raw operands on the host, and the deep stage found what that
// implies: both of its timeouts contain `/` — `-hhhhhhhR 8 /` is `chgrp -R 8 /`, a full
// walk of the host (`/proc` alone takes tens of seconds, and nothing in it is wrong). So
// this target is chown's (`applets/chown/fuzz/fuzz_targets/fuzz_args.rs`): an absolute
// operand and one containing `..` are replaced with `t`, a name in the tree below, which
// is made once. The reasoning is chown's and holds here unchanged:
//
//   * an argument starting with `/` can only be an operand or an invalid group spec
//     (`/x` is `invalid group`), so replacing it loses nothing the parser can reach;
//   * the rewrite stays even in a sandboxed run because `Authz::confined_to` confines
//     Write, Delete and Admin but **not** Read (`crates/gvnix-applet-api/src/auth.rs`),
//     so a fuzzed `chgrp -R 8 /` still reads every directory of the host before its
//     first `Admin` is refused — inside libFuzzer's per-input limit.
//
// WHERE THE TREE IS (chown's review round 1, finding 3): a stage started by `testing::run`
// resolves a relative operand against `GVNIX_TEST_CWD`, not the process's cwd, and
// `xtask fuzz` sets that variable to a scratch directory of its own (`<target>.cwd`). So
// the tree is built **there**; when the variable is unset (`cargo fuzz run fuzz_args` by
// hand) the fallback is a directory under `std::env::temp_dir()` that no one removes,
// since forked workers share it. The real run is `cargo xtask fuzz chgrp`.
use libfuzzer_sys::fuzz_target;

fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = match std::env::var_os("GVNIX_TEST_CWD") {
            Some(cwd) => std::path::PathBuf::from(cwd),
            None => std::env::temp_dir().join("gvnix-fuzz-chgrp"),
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
        .map(|a| {
            if a.starts_with('/') || a.contains("..") {
                "t"
            } else {
                a
            }
        })
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_chgrp::Chgrp>(&args, b"");
});
