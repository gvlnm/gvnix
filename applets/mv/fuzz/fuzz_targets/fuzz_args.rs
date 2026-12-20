#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, over a fixture in the
// fuzz scratch directory.
//
// `mv` does what its arguments name on the real file system, so an argument that is an
// absolute path or contains `..` would move something outside the scratch — and lose it,
// because the next iteration's fixture is a different one. It is also slow in a way that
// costs the 5-second fuzz timeout: on this machine `~/.cache` is on another device than
// the root file system, so `mv / x` is a cross-device move of the whole tree below `/`
// (100k+ directories; the depth of that tree is what a recursive copy could not survive,
// which `copy_dir`/`pump_dirs` now can). The same guard, for the same reason, is in
// `applets/find/fuzz/fuzz_targets/fuzz_args.rs`.
//
// **What keeps the run safe is the sandbox, not this guard**: since api-0.52 a stage
// whose `GVNIX_TEST_CWD` is set may write, delete and change nothing outside that
// directory, and since api-0.54 the check resolves symbolic links, so a fuzzed
// argument cannot escape it (docs/CHANGELOG.md, api-0.52 and api-0.54 — the latter
// found by this review: an unconfined `ln` gate had left 6,621 junk links in `$HOME`
// and `~/.cache`, and the dangling `mv` link at the root of the shared fuzz corpus
// that broke G9 here was one of them). What the guard is for is *useful inputs*: an
// argument that names a path outside the fixture would make every iteration measure
// the same `cannot stat` or a move of the fixture root, and the fuzzer would spend
// its budget on the file system rather than on `mv`.
use libfuzzer_sys::fuzz_target;

/// The directory the stage runs in: `cargo xtask fuzz` sets `GVNIX_TEST_CWD` to a scratch
/// next to the corpus (04 §9, and `crates/gvnix-applet-api/src/testing.rs:228-234`).
fn scratch() -> std::path::PathBuf {
    std::env::var_os("GVNIX_TEST_CWD")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

/// A fixture the mutated arguments can find something to move, and the destinations to
/// move it into. Restored before every run: a move takes a source away, and after a few
/// iterations every run would measure the same `cannot stat` path.
fn fixture(dir: &std::path::Path) {
    for d in ["t/sub/deep", "u"] {
        let _ = std::fs::create_dir_all(dir.join(d));
    }
    for f in ["t/a.txt", "t/b", "t/sub/c", "t/sub/deep/d"] {
        if !dir.join(f).exists() {
            let _ = std::fs::write(dir.join(f), f);
        }
    }
    #[cfg(unix)]
    if !dir.join("t/link").exists() {
        let _ = std::os::unix::fs::symlink("a.txt", dir.join("t/link"));
    }
}

fuzz_target!(|data: &[u8]| {
    let dir = scratch();
    fixture(&dir);
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .map(|a| {
            if a.starts_with('/') || a.split('/').any(|c| c == "..") {
                "t/a.txt"
            } else {
                a
            }
        })
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_mv::Mv>(&args, b"");
});
