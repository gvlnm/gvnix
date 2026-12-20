#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let mut args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    // G9 (review round 1): a fuzzed `-s` without `-c` never ends — it repeats forever,
    // and a huge `-s` sleeps for an hour between two reports. Bound every run here:
    // a 1 ms interval and a 2-report count, appended last so they win over any fuzzed
    // -s/-c (both options assign on every occurrence, so the last word counts); a
    // dangling fuzzed option swallows one of these words and exits on its parse error.
    args.extend(["-s", "0.001", "--count=2"]);
    let _ = gvnix_applet_api::testing::run::<applet_free::Free>(&args, b"");
});
