#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, in a small scratch tree.
//
// With `-r` an argument like `/` walks the whole file system: no run finishes, and the finding
// is the file system, not the applet. So no argument may name a path outside the tree, as in
// `applets/grep` and `applets/du`. The sandbox refuses every write outside it anyway. The tree
// is made again for each input, since files are replaced.
use libfuzzer_sys::fuzz_target;

/// `hello\n`, packed.
const HELLO: [u8; 26] = [
    0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0xe7, 2, 0, 0x20, 0x30, 0x3a,
    0x36, 6, 0, 0, 0,
];

/// Without the fuzz runner's scratch directory there is no tree: names are then just missing.
fn tree() {
    let Some(d) = std::env::var_os("GVNIX_TEST_CWD").map(std::path::PathBuf::from) else {
        return;
    };
    let _ = std::fs::create_dir_all(d.join("t/s"));
    let _ = std::fs::write(d.join("t/a"), "hello\n");
    let _ = std::fs::write(d.join("t/b.gz"), HELLO);
    let _ = std::fs::write(d.join("t/s/c.gz"), &HELLO[..20]);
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
                "t"
            } else {
                a
            }
        })
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_gunzip::Gunzip>(&args, b"");
});
