// Shared by both fuzz targets: undo what one `mktemp` run created.
//
// `mktemp`'s effect is a file, and libFuzzer runs hundreds of thousands of iterations, so a
// target that lets every successful run leave its name behind fills a directory with
// millions of entries — the first G9 run here left 3.8 million `tmp.*` files in the host's
// `/tmp`, and a later audit found 125,000 more (review Finding 2). Removing the name after
// each run keeps the interesting part — the create — exercised with no residue. The core now
// also confines the runs to a scratch directory (`GVNIX_TEST_CWD`, api-0.49) and `xtask fuzz`
// removes that directory afterwards; the per-run removal stays, or one 600 s run fills a
// single directory.
//
// Both targets must use this file unchanged: the audit is about what they leave behind.

/// Remove the one name the run printed.
///
/// The applet prints the name and exactly one `b'\n'` (GNU's `puts`, mktemp.c:328), so
/// exactly one trailing newline is stripped and nothing else. `str::trim_ascii_end` also
/// stripped the spaces and tabs that names may end in — `--suffix=$'\t\t'`, a TEMPLATE
/// ending in ` XXX ` — and every such file stayed behind (measured: names printed as
/// `…fooX\t\t` were never removed).
pub fn after_run(stdout: &[u8]) {
    let name = match stdout.split_last() {
        Some((b'\n', rest)) => rest,
        _ => stdout,
    };
    if name.is_empty() {
        return; // the run printed nothing: it created nothing
    }
    let path = resolve(name);
    // `-d` made a directory and the default a file; both names are removed by the same call
    // sequence, and either error is fine (the other kind may exist under that name).
    let _ = std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir(&path));
}

/// Where the stage wrote: its cwd is `GVNIX_TEST_CWD` (`testing::run`, 06 §2), which is not
/// this process's cwd. A printed path that is absolute already names the file — that is what
/// the stage used — and a relative one is under the stage's cwd.
fn resolve(name: &[u8]) -> std::path::PathBuf {
    let p = bytes_to_path(name);
    if p.is_absolute() {
        return p;
    }
    let cwd = std::env::var_os("GVNIX_TEST_CWD").unwrap_or_else(|| ".".into());
    std::path::Path::new(&cwd).join(p)
}

#[cfg(unix)]
fn bytes_to_path(b: &[u8]) -> std::path::PathBuf {
    use std::os::unix::ffi::OsStrExt;
    // The name is whatever the create used, byte for byte — it may not be valid UTF-8.
    std::path::Path::new(std::ffi::OsStr::from_bytes(b)).to_path_buf()
}

#[cfg(not(unix))]
fn bytes_to_path(b: &[u8]) -> std::path::PathBuf {
    // `OsStr::as_encoded_bytes` is the inverse; a lossy conversion only ever names a file
    // that does not exist, and the removal is ignored either way.
    std::path::PathBuf::from(String::from_utf8_lossy(b).into_owned())
}
