#![no_main]
// G9: find reads no input, so the bytes go where find parses data: a -name pattern, an
// -iregex in each dialect, and a -printf format, over a small scratch tree.
use libfuzzer_sys::fuzz_target;

fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join("gvnix-fuzz-find-in");
        let _ = std::fs::create_dir_all(d.join("t/sub"));
        let _ = std::fs::write(d.join("t/a.txt"), "a\n");
        let _ = std::fs::write(d.join("t/sub/b"), "bb");
        std::env::set_current_dir(&d).expect("scratch dir");
    });
}

fuzz_target!(|data: &[u8]| {
    setup();
    let s = String::from_utf8_lossy(data);
    let s: &str = &s;
    let _ = gvnix_applet_api::testing::run::<applet_find::Find>(&["t", "-name", s], b"");
    for t in ["emacs", "posix-basic", "posix-extended"] {
        let _ = gvnix_applet_api::testing::run::<applet_find::Find>(
            &["t", "-regextype", t, "-iregex", s],
            b"",
        );
    }
    let _ = gvnix_applet_api::testing::run::<applet_find::Find>(&["t", "-printf", s], b"");
});
