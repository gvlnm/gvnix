#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin. The bytes are tried as
// options, durations, counts and a command; a command is never started (the fuzz sandbox
// refuses it, 04 §4, and retry ends at the refusal), and `--plan` lists at most 100
// attempts, so no vector sleeps or loops.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_retry::Retry>(&args, b"");
});
