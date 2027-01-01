#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, in a small scratch tree. No
// argument may name a path outside it; the sandbox refuses every write there anyway. The tree
// is made again for each input, since files are replaced.
use libfuzzer_sys::fuzz_target;

/// `hello\n`, packed.
const HELLO: [u8; 42] = [
    0x42, 0x5a, 0x68, 0x39, 0x31, 0x41, 0x59, 0x26, 0x53, 0x59, 0xc1, 0xc0, 0x80, 0xe2, 0x00, 0x00,
    0x01, 0x41, 0x00, 0x00, 0x10, 0x02, 0x44, 0xa0, 0x00, 0x30, 0xcd, 0x00, 0xc3, 0x46, 0x29, 0x97,
    0x17, 0x72, 0x45, 0x38, 0x50, 0x90, 0xc1, 0xc0, 0x80, 0xe2,
];

/// Without the fuzz runner's scratch directory there is no tree: names are then just missing.
fn tree() {
    let Some(d) = std::env::var_os("GVNIX_TEST_CWD").map(std::path::PathBuf::from) else {
        return;
    };
    let _ = std::fs::create_dir_all(d.join("t"));
    let _ = std::fs::write(d.join("a"), "hello\n");
    let _ = std::fs::write(d.join("b.bz2"), HELLO);
    let _ = std::fs::write(d.join("c.bz2"), &HELLO[..20]);
    let _ = std::fs::write(d.join("f"), HELLO);
}

fuzz_target!(|data: &[u8]| {
    tree();
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .map(|a| {
            if a.starts_with('/') || a.contains("..") {
                "a"
            } else {
                a
            }
        })
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_bunzip2::Bunzip2>(&args, b"");
});
