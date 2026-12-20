#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, in a small scratch tree.
// find's arguments can delete and run commands: those primaries, absolute paths and `..`
// are replaced before the run, so the fuzzer only reads its own tree.
use libfuzzer_sys::fuzz_target;

fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join("gvnix-fuzz-find");
        let _ = std::fs::create_dir_all(d.join("t/sub/deep"));
        let _ = std::fs::write(d.join("t/a.txt"), "a\n");
        let _ = std::fs::write(d.join("t/sub/b"), "bb");
        let _ = std::fs::write(d.join("t/sub/deep/c"), "");
        #[cfg(unix)]
        let _ = std::os::unix::fs::symlink("../a.txt", d.join("t/sub/l"));
        std::env::set_current_dir(&d).expect("scratch dir");
    });
}

const UNSAFE: &[&str] = &[
    "-delete", "-exec", "-execdir", "-ok", "-okdir", "-fprint", "-fprint0", "-fprintf", "-fls",
];

fuzz_target!(|data: &[u8]| {
    setup();
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .map(|a| {
            if UNSAFE.contains(&a) || a.starts_with('/') || a.contains("..") {
                "-print"
            } else {
                a
            }
        })
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_find::Find>(&args, b"");
});
