#![no_main]
// G9: whatever goes in comes back: packed with settings from the first byte, then unpacked.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((first, rest)) = data.split_first() else {
        return;
    };
    let level = format!("-{}", first % 4);
    let more: &[&str] = match first / 4 % 5 {
        0 => &[],
        1 => &["-F", "lzma"],
        2 => &["-C", "sha256", "-e"],
        3 => &["-C", "none", "--block-size", "256KiB"],
        _ => &["-T", "2"],
    };
    let run = gvnix_applet_api::testing::run::<applet_xz::Xz>;
    let packed = run(&[&[&*level], more].concat(), rest);
    assert_eq!((packed.code, packed.stderr.len()), (0, 0));
    // the harness may cap the output: then there is nothing to compare
    if std::env::var_os("GVNIX_TEST_MAX_OUTPUT_BYTES").is_none() {
        let back = run(&["-d"], &packed.stdout);
        assert!(back.code == 0 && back.stdout == rest);
    }
});
