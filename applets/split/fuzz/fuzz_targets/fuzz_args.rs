#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin. The arguments reach the
// applet as mutated, with one exception: a chunk count is a number of files, and a huge one
// is seconds of `open`/`close`, not a hang. `args_clamp.rs` is that exception, with the
// measured reason and the tests of every spelling `-n`/`--number` can take.
use libfuzzer_sys::fuzz_target;

#[path = "args_clamp.rs"]
mod args_clamp;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    let args = args_clamp::clamp_args(&args);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let _ = gvnix_applet_api::testing::run::<applet_split::Split>(&args, b"");
});
