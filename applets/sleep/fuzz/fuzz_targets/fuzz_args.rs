#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin.
use libfuzzer_sys::fuzz_target;

// `sleep` is the applet whose effect is time, so a vector that names a long interval would
// really take that long and libFuzzer would report a 5 s timeout (05 G9). The target keeps
// the two things separate: the *arguments* are fuzzed without any restriction and are run
// through the applet's own argument path first (`applet_sleep::Sleep::planned_interval`, which is
// the core's option check, clap, and `parse()`), and only the *wait* is bounded — a vector
// asking for more than 10 ms is run with its operands replaced by a 1 µs interval, so `run`
// and the status handling still execute. See CONTRACT_REQUEST.md for the core-side cap that
// would let the original vector through unchanged; until then this is the honest middle
// ground, and it is recorded in NOTES.md and PR.md.
const MAX_SLEEP: std::time::Duration = std::time::Duration::from_millis(10);

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text.split('\0').filter(|a| !a.is_empty()).take(16).collect();
    if applet_sleep::Sleep::planned_interval(&args).is_some_and(|d| d > MAX_SLEEP) {
        let small = vec!["0.000001"; args.len().max(1)];
        let _ = gvnix_applet_api::testing::run::<applet_sleep::Sleep>(&small, b"");
        return;
    }
    let _ = gvnix_applet_api::testing::run::<applet_sleep::Sleep>(&args, b"");
});
