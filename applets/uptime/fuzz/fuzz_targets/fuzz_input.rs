#![no_main]
// G9: fuzz the bytes `uptime` actually parses — /proc/uptime, /proc/loadavg and the utmp
// file (review S3: the old target fuzzed stdin, which uptime never reads). The input is
// split at NULs into the three files, written into the runner's scratch directory
// (`GVNIX_TEST_CWD`, removed after the run), and pointed at with `GVNIX_TEST_PROC` /
// `GVNIX_TEST_UTMP`; the default line then parses all three. Outside the runner (a local
// `cargo fuzz run`) the files go to a `gvnix-fuzz-proc` directory under the working one.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let dir = scratch_dir();
    // Split at NULs into at most three chunks: uptime, loadavg, utmp.
    let mut chunks = data.splitn(3, |b| *b == 0);
    let (up, load, utmp) = (
        chunks.next().unwrap_or(b""),
        chunks.next().unwrap_or(b""),
        chunks.next().unwrap_or(b""),
    );
    if std::fs::write(dir.join("uptime"), up).is_ok()
        && std::fs::write(dir.join("loadavg"), load).is_ok()
        && std::fs::write(dir.join("utmp"), utmp).is_ok()
    {
        let dir_str = dir.to_string_lossy();
        let utmp_file = format!("{dir_str}/utmp");
        let _ = gvnix_applet_api::testing::run_env::<applet_uptime::Uptime>(
            &[],
            b"",
            &[
                ("GVNIX_TEST_PROC", dir_str.as_ref()),
                ("GVNIX_TEST_UTMP", &utmp_file),
                ("TZ", "UTC"),
            ],
        );
    }
});

fn scratch_dir() -> std::path::PathBuf {
    use std::sync::OnceLock;
    static DIR: OnceLock<std::path::PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let base = std::env::var_os("GVNIX_TEST_CWD")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| ".".into());
        let dir = base.join("gvnix-fuzz-proc");
        let _ = std::fs::create_dir_all(&dir);
        dir
    })
    .clone()
}