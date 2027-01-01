#![no_main]
// G9: whatever goes in comes back: packed with a block size from the first byte, then unpacked.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((first, rest)) = data.split_first() else {
        return;
    };
    let level = format!("-{}", 1 + first % 9);
    let run = gvnix_applet_api::testing::run::<applet_bzip2::Bzip2>;
    let packed = run(&[&level], rest);
    assert_eq!((packed.code, packed.stderr.len()), (0, 0));
    // the harness may cap the output: then there is nothing to compare
    if std::env::var_os("GVNIX_TEST_MAX_OUTPUT_BYTES").is_none() {
        let back = run(&["-d"], &packed.stdout);
        assert!(back.code == 0 && back.stdout == rest);
    }
});
