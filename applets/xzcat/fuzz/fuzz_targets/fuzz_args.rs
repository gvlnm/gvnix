#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, in a small scratch tree. No
// argument may name a path outside it; the sandbox refuses every write there anyway. The tree
// is made again for each input, since files are replaced.
use libfuzzer_sys::fuzz_target;

/// `hello\n`, packed.
const HELLO: [u8; 64] = [0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00, 0x00, 0x04, 0xe6, 0xd6, 0xb4, 0x46, 0x02, 0x00, 0x21, 0x01, 0x0c, 0x00, 0x00, 0x00, 0x8f, 0x98, 0x41, 0x9c, 0x01, 0x00, 0x05, 0x68, 0x65, 0x6c, 0x6c, 0x6f, 0x0a, 0x00, 0x00, 0x00, 0xa5, 0x60, 0x97, 0xf1, 0x94, 0xf6, 0xfd, 0xe0, 0x00, 0x01, 0x1e, 0x06, 0xc1, 0x2f, 0xa4, 0x1d, 0x1f, 0xb6, 0xf3, 0x7d, 0x01, 0x00, 0x00, 0x00, 0x00, 0x04, 0x59, 0x5a];

/// Without the fuzz runner's scratch directory there is no tree: names are then just missing.
fn tree() {
    let Some(d) = std::env::var_os("GVNIX_TEST_CWD").map(std::path::PathBuf::from) else {
        return;
    };
    let _ = std::fs::create_dir_all(d.join("t"));
    let _ = std::fs::write(d.join("a"), "hello\n");
    let _ = std::fs::write(d.join("b.xz"), HELLO);
    let _ = std::fs::write(d.join("c.xz"), &HELLO[..20]);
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
    let _ = gvnix_applet_api::testing::run::<applet_xzcat::Xzcat>(&args, b"");
});
