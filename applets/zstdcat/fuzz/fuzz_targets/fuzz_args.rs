#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, in a small scratch tree. No
// argument may name a path outside it; the sandbox refuses every write there anyway. The tree
// is made again for each input, since files are replaced.
use libfuzzer_sys::fuzz_target;

/// `hello\n`, packed.
const HELLO: [u8; 19] = [
    0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x58, 0x31, 0x00, 0x00, 0x68, 0x65, 0x6c, 0x6c, 0x6f, 0x0a, 0x53,
    0x88, 0xbd, 0x91,
];

/// Without the fuzz runner's scratch directory there is no tree: names are then just missing.
fn tree() {
    let Some(d) = std::env::var_os("GVNIX_TEST_CWD").map(std::path::PathBuf::from) else {
        return;
    };
    let _ = std::fs::create_dir_all(d.join("t"));
    let _ = std::fs::write(d.join("a"), "hello\n");
    let _ = std::fs::write(d.join("b.zst"), HELLO);
    let _ = std::fs::write(d.join("c.zst"), &HELLO[..12]);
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
            if a.starts_with('/') || a.contains("=/") || a.contains("..") {
                "a"
            } else if a.starts_with("--th") || (a.starts_with('-') && a.contains('T')) {
                // a buffer for each of 200 threads is more than the fuzzer allows
                "-T2"
            } else if a.starts_with("--ul") || a.starts_with("--lo") {
                // the same for a window of 2 GiB
                "--long=20"
            } else {
                a
            }
        })
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_zstdcat::Zstdcat>(&args, b"");
});
