#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin.
//
// The arguments are data, and some of them are paths. A fuzz target must not read or
// walk outside a scratch tree (`ls -R /` timed out G9 for ls), so a name that is
// absolute or reaches upward is replaced with one that is neither — the same rule
// applets/du/fuzz/fuzz_targets/fuzz_args.rs states. `grep` only reads, and the fuzz
// sandbox (api-0.52) confines writes; the walk of `/` is what would hang.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let args: Vec<String> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .map(|a| {
            if a.starts_with('/') || a.contains("..") {
                "f".to_string()
            } else {
                a.to_string()
            }
        })
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let _ = gvnix_applet_api::testing::run::<applet_grep::Grep>(&args, b"");
});
