#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin.
//
// gvnix/mktemp: the generated shape, plus one thing this applet needs that the other
// applets' targets do not: its effect is a file, so each run's name is removed afterwards
// (`mod cleanup`, shared with `fuzz_input` — see that file for why both the shared helper
// and the scratch directory exist).
use libfuzzer_sys::fuzz_target;

mod cleanup;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    let out = gvnix_applet_api::testing::run::<applet_mktemp::Mktemp>(&args, b"");
    cleanup::after_run(&out.stdout);
});
