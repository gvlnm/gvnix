#![no_main]
// G9: whatever goes in comes back: packed with settings from the first byte, then unpacked.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((first, rest)) = data.split_first() else {
        return;
    };
    let level = ["-1", "-3", "--fast=5", "-7"][usize::from(first % 4)];
    let more: &[&str] = match first / 4 % 5 {
        0 => &[],
        1 => &["--no-check"],
        2 => &["--long=20"],
        3 => &["-T2", "-B1M"],
        _ => &["--single-thread", "--no-content-size"],
    };
    let run = gvnix_applet_api::testing::run::<applet_zstd::Zstd>;
    let packed = run(&[&[level], more].concat(), rest);
    assert_eq!((packed.code, packed.stderr.len()), (0, 0));
    // the harness may cap the output: then there is nothing to compare
    if std::env::var_os("GVNIX_TEST_MAX_OUTPUT_BYTES").is_none() {
        let back = run(&["-d"], &packed.stdout);
        assert!(back.code == 0 && back.stdout == rest);
    }
});
