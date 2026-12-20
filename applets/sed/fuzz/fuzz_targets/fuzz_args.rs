#![no_main]
// G9: mutate argument vectors (NUL-separated) over a small input, in a scratch directory.
// sed scripts write (`w FILE`) and edit (`-i`): every `/` becomes `|` (still a valid `s`
// delimiter), so no path can leave the scratch directory.
use libfuzzer_sys::fuzz_target;

fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join("gvnix-fuzz-sed");
        let _ = std::fs::create_dir_all(&d);
        let _ = std::fs::write(d.join("f"), "hello world\nfoo bar\nbaz\n");
        std::env::set_current_dir(&d).expect("scratch dir");
    });
}

fuzz_target!(|data: &[u8]| {
    setup();
    let text = String::from_utf8_lossy(data).replace('/', "|");
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(8)
        .collect();
    // keep the scratch file there for the next run
    let _ = std::fs::write("f", "hello world\nfoo bar\nbaz\n");
    let _ = gvnix_applet_api::testing::run::<applet_sed::Sed>(&args, b"one\ntwo\nthree\n");
});
