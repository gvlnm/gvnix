#![no_main]
// G9: random stdin bytes with a fixed argument set from the spec card. retry reads no
// input; the command it would start is refused by the fuzz sandbox (04 §4), so this pins
// that a refused start ends the run (126) instead of retrying for ever.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = gvnix_applet_api::testing::run::<applet_retry::Retry>(&["--tries", "3", "true"], data);
});
