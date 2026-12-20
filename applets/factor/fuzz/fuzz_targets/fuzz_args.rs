#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin.
//
// Numeric operands the applet cannot finish inside the 5 s-per-unit budget are tamed
// (`../tame.rs`), exactly as in `fuzz_input`: the round-1 deep failure timed out on two
// 34-digit arguments whose factorizations take GNU 2.6 s and 6.1 s. The taming runs on
// the whole buffer before the NUL split, so the vector structure is preserved.
use libfuzzer_sys::fuzz_target;

#[path = "../tame.rs"]
mod tame;

fuzz_target!(|data: &[u8]| {
    let tamed = tame::tame(data);
    let text = String::from_utf8_lossy(&tamed);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_factor::Factor>(&args, b"");
});
