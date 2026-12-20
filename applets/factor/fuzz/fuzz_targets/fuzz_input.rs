#![no_main]
// G9: random stdin bytes with a fixed argument set from the spec card.
//
// Numeric operands the applet cannot finish inside the 5 s-per-unit budget are tamed
// (`../tame.rs`): a random 20+-digit composite can carry a 45+ bit factor, and then
// Pollard's rho needs seconds on *any* implementation — GNU included (measured: 2.4 s,
// 2.6 s, 6.1 s on the very shapes the round-1 deep failure found). Every other byte
// still reaches the applet untouched.
use libfuzzer_sys::fuzz_target;

#[path = "../tame.rs"]
mod tame;

fuzz_target!(|data: &[u8]| {
    let _ = gvnix_applet_api::testing::run::<applet_factor::Factor>(&[], &tame::tame(data));
});
