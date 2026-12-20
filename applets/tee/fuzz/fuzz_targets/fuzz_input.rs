#![no_main]
// G9: random stdin bytes with a fixed argument set from the spec card.
//
// Two FILE operands, so every input goes through the sink path as well — open, write,
// close, and the chunking of `run` — and not only through stdout. The worker changes into a
// scratch directory first so those files are not written into the source tree (see the note
// in fuzz_args.rs).
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

fn args() -> &'static [String] {
    static A: OnceLock<Vec<String>> = OnceLock::new();
    A.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("gvnix-fuzz-tee-in-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        std::env::set_current_dir(&dir).expect("scratch dir is writable");
        ["out1", "out2"]
            .iter()
            .map(|n| n.to_string())
            .collect()
    })
    .as_slice()
}

fuzz_target!(|data: &[u8]| {
    let a: Vec<&str> = args().iter().map(String::as_str).collect();
    let _ = gvnix_applet_api::testing::run::<applet_tee::Tee>(&a, data);
});
