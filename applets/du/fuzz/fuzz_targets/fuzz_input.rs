#![no_main]
// G9: random stdin bytes with the two argument sets that read them: `--files0-from=-`
// (the operand names, NUL-terminated) and `-X -` (the exclusion patterns, one per line).
//
// The tree is the one `fuzz_args` builds, in `GVNIX_TEST_CWD` — the scratch directory
// `xtask fuzz` points the stage at and removes afterwards (review round 1, REQUIRED 2; see
// that file for why it is not `temp_dir()` plus `set_current_dir`). A name read from the
// list is a path resolved against the stage's directory, so it is bounded the same way an
// argument is: `/` is mapped to `t`, which keeps every byte value reachable while nothing can
// name a path outside the tree.
use libfuzzer_sys::fuzz_target;

fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = match std::env::var_os("GVNIX_TEST_CWD") {
            Some(cwd) => std::path::PathBuf::from(cwd),
            None => std::env::temp_dir().join("gvnix-fuzz-du"),
        };
        let _ = std::fs::create_dir_all(d.join("t/sub/deep"));
        let _ = std::fs::write(d.join("t/a.txt"), "a\n");
        let _ = std::fs::write(d.join("t/sub/b"), "bb");
        let _ = std::fs::write(d.join("t/sub/deep/c"), "");
        #[cfg(unix)]
        {
            let _ = std::os::unix::fs::symlink("../a.txt", d.join("t/sub/l"));
            let _ = std::os::unix::fs::symlink("t", d.join("t/cyc"));
            let _ = std::os::unix::fs::symlink("nowhere", d.join("t/dangling"));
            let _ = std::fs::hard_link(d.join("t/a.txt"), d.join("t/hard"));
        }
    });
}

fuzz_target!(|data: &[u8]| {
    setup();
    // one of the two readers per input, so a run stays short
    let args: &[&str] = if data.first().is_some_and(|b| *b & 1 == 0) {
        &["--files0-from=-"]
    } else {
        &["-X", "-", "t"]
    };
    // a name read from the list is a path: keep it inside the tree, as `fuzz_args` does
    // with an argument
    let names: Vec<u8> = data.iter().map(|b| if *b == b'/' { b't' } else { *b }).collect();
    let _ = gvnix_applet_api::testing::run::<applet_du::Du>(args, &names);
});
