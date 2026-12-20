#![no_main]
// G9: `cp` reads no input port (card §1: Input = none), so the fuzz bytes go where `cp`
// does parse data: a **name**. Every run writes a file whose name is those bytes — `/`
// and NUL replaced, so it stays one path component — and copies it. That is the part of
// the applet that has to survive any bytes: the gnulib path cuts of `src/paths.rs`, the
// `quoteaf` text of `-v`, the same-name and same-entry comparisons, and the `src`/`dst`
// values of the rows on the structured path.
//
// The tree is the fixture `fuzz_args.rs` builds under `GVNIX_TEST_CWD` (see that file for
// why that directory, not `temp_dir()` plus `set_current_dir`, and for why every worker
// takes a directory of its own). A name made from the
// fuzz bytes is one component inside the stage's own directory, so it is bounded the way
// an argument is; an empty name, `.` and `..` are replaced because they are not names.
use libfuzzer_sys::fuzz_target;

/// Where the stage runs: the same per-process directory `fuzz_args.rs` builds its fixture in
/// — `cargo xtask fuzz` names the root, and we add our process id to it and point
/// `GVNIX_TEST_CWD` there, so two `-fork` workers never write the same tree (the measurement
/// is in `fuzz_args.rs`). A plain `cargo fuzz run` falls back to `temp_dir()`.
fn scratch() -> std::path::PathBuf {
    // Once per process, for the reason `fuzz_args.rs` gives.
    static OWN: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    OWN.get_or_init(|| {
        let root = std::env::var_os("GVNIX_TEST_CWD")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let d = root.join(format!("w{}", std::process::id()));
        unsafe { std::env::set_var("GVNIX_TEST_CWD", &d) };
        d
    })
    .clone()
}

/// The name `data` describes as one path component: `/` and NUL cannot appear in one,
/// and an empty byte string, `.` and `..` are not names.
fn component(data: &[u8]) -> String {
    let mut out: String = String::from_utf8_lossy(data)
        .chars()
        .map(|c| {
            if c == '/' || c == '\0' {
                '_'
            } else {
                c
            }
        })
        .collect();
    while out.is_empty() || out == "." || out == ".." {
        out.push('f');
    }
    out
}

fuzz_target!(|data: &[u8]| {
    let dir = scratch();
    // the fixture's directories, so the copy has somewhere to put the name
    let _ = std::fs::create_dir_all(dir.join("t"));
    let _ = std::fs::create_dir_all(dir.join("u"));
    let name = component(data);
    let src = format!("t/{name}");
    // three shapes for the same bytes: a file copied into a directory (the `-v` line
    // quotes the name), a copy onto the name itself (the same-file error), and the name
    // under `--parents` (the path the row carries)
    let _ = gvnix_applet_api::testing::run::<applet_cp::Cp>(
        &["-v", &src, "u"],
        b"",
    );
    let _ = gvnix_applet_api::testing::run::<applet_cp::Cp>(
        &["-v", "--parents", &src, "u"],
        b"",
    );
    let _ = gvnix_applet_api::testing::run::<applet_cp::Cp>(
        &[&src, &src],
        b"",
    );
});
