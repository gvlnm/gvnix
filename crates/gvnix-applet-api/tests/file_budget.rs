//! api-0.97: `GVNIX_TEST_MAX_FILES` — `AuthFs::open_write` creates at most that many files
//! per process, then answers `EDQUOT`; opening an existing file is not counted. Its own
//! test binary with one test, because the budget is read once per process.
#![cfg(unix)]

use gvnix_applet_api::{RunCtx, WriteOpts};
use std::path::Path;

#[test]
fn the_file_budget_stops_creation_and_spares_existing_files() {
    // SAFETY: the only test in this binary, before any thread or `open_write` exists.
    unsafe { std::env::set_var("GVNIX_TEST_MAX_FILES", "3") };
    let t = tempfile::tempdir().unwrap();
    std::fs::write(t.path().join("old"), b"x").unwrap();
    let ctx = RunCtx::new(
        t.path().to_path_buf(),
        Default::default(),
        0,
        Default::default(),
    );
    let fs = ctx.fs();
    // an existing file, however often: not counted
    for _ in 0..5 {
        fs.open_write(Path::new("old"), WriteOpts::truncate())
            .unwrap();
    }
    for n in ["a", "b", "c"] {
        fs.open_write(Path::new(n), WriteOpts::truncate()).unwrap();
    }
    let Err(e) = fs.open_write(Path::new("d"), WriteOpts::truncate()) else {
        panic!("the fourth new file was created");
    };
    assert_eq!(e.raw_os_error(), Some(libc::EDQUOT), "{e}");
    assert!(!t.path().join("d").exists(), "refused before the open");
    // reopening what was created still works once the budget is spent
    fs.open_write(Path::new("a"), WriteOpts::append()).unwrap();
}
