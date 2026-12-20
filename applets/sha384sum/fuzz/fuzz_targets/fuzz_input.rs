#![no_main]
// G9: random stdin bytes with a fixed argument set from the spec card.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = gvnix_applet_api::testing::run::<applet_sha384sum::Sha384sum>(&[], data);
});
