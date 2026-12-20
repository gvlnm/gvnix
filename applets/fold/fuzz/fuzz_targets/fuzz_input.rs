#![no_main]
// G9: random stdin bytes with the spec card's argument shapes, so both engines and `-s`
// get mutated data. The first byte selects the shape; the rest is the input.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let (mode, input) = data.split_first().map_or((0, data), |(m, rest)| (*m, rest));
    let args: &[&str] = match mode % 4 {
        0 => &[], // default: 80 columns
        1 => &["-b", "-w", "7"], // bytes
        2 => &["-s", "-w", "13"], // spaces
        _ => &["-bs", "-2"], // bytes + spaces + the obsolete width
    };
    let _ = gvnix_applet_api::testing::run::<applet_fold::Fold>(args, input);
});
