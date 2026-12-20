#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin.
//
// The words reach the applet exactly as fuzzed — flags, their abbreviations,
// `--output-error=…` values, and file names. One set-up step matters for that: `tee`
// *creates* the FILE it is given, and `cargo fuzz run` starts in this applet's directory,
// so the words would leave thousands of files named after fuzzing bytes in the source tree
// (three seconds of fuzzing made 21 000 of them). The worker therefore changes into a
// scratch directory under the temp dir first; with `-fork=<workers>` (what `xtask fuzz`
// passes) every worker is its own process, so nothing else sees the change.
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

fn scratch() -> &'static std::path::Path {
    static S: OnceLock<std::path::PathBuf> = OnceLock::new();
    S.get_or_init(|| {
        let p = std::env::temp_dir().join(format!("gvnix-fuzz-tee-{}", std::process::id()));
        std::fs::create_dir_all(&p).expect("scratch dir");
        p
    })
    .as_path()
}

fuzz_target!(|data: &[u8]| {
    static MOVED: OnceLock<()> = OnceLock::new();
    MOVED.get_or_init(|| {
        std::env::set_current_dir(scratch()).expect("scratch dir is writable");
    });
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_tee::Tee>(&args, b"");
});
