#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, in a small scratch tree.
//
// `uniq` reads its operands as files, and a fuzzed operand can name anything: `/` (the
// whole file system), `../..` (out of the tree), a path that does not exist. The stage's
// own cwd is already bounded — `testing::run` resolves a relative operand against
// `GVNIX_TEST_CWD` (`crates/gvnix-applet-api/src/testing.rs`, `test_cwd`) and `xtask fuzz`
// points that at a scratch directory of its own, `<target>.cwd`, which it removes when the
// run ends (`xtask/src/tools.rs`, `pass_dirs`/the scratch it hands the target) — but the
// tree has to exist for an operand to read anything, and no argument may name a path
// outside it, as `applets/du`, `applets/find` and `applets/chown` do.
//
// When `GVNIX_TEST_CWD` is unset (`cargo fuzz run fuzz_args` straight from the command
// line) there is no scratch to build in, so the fallback is a directory under
// `temp_dir()`: the target stays self-contained without a `tempfile` dependency, and with
// `-fork=N` several workers share it, so nobody may remove it. The real run is
// `cargo xtask fuzz uniq`.
use libfuzzer_sys::fuzz_target;

fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = match std::env::var_os("GVNIX_TEST_CWD") {
            Some(cwd) => std::path::PathBuf::from(cwd),
            None => std::env::temp_dir().join("gvnix-fuzz-uniq"),
        };
        // `create_dir_all` only, never removed, and every write ignores its error: with
        // `-fork=N` several children build the same tree at once, and the same bytes are
        // the same tree they were made with.
        let _ = std::fs::create_dir_all(d.join("t/sub"));
        // duplicates, an unterminated last line, NUL bytes, an empty file, and a file
        // whose lines differ only in case: the shapes the comparison is about
        let _ = std::fs::write(d.join("t/a.txt"), "a\na\nb\na\n");
        let _ = std::fs::write(d.join("t/b.txt"), "A\na\n\0\0\n");
        let _ = std::fs::write(d.join("t/nl.txt"), "x\nx");
        let _ = std::fs::write(d.join("t/empty"), "");
        let _ = std::fs::write(d.join("t/sub/c.txt"), "a b c\na b d\n");
        // a second name for the same content, so `-` and a path meet in one run
        let _ = std::fs::write(d.join("t/out"), "");
    });
}

fuzz_target!(|data: &[u8]| {
    setup();
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        // an argument that starts with `/` or names `..` can only be an operand or an
        // invalid value; rewriting it to `t` (a directory: the reference's read error)
        // keeps what the parser reaches and bounds the run to the tree above
        .map(|a| if a.starts_with('/') || a.contains("..") { "t" } else { a })
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_uniq::Uniq>(&args, b"");
});
