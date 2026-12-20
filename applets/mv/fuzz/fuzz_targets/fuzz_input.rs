#![no_main]
// G9: `mv` reads no input (the card's §1: Input: None), so the fuzz bytes go where `mv`
// parses data: a **name**. Each run creates a file whose name is the fuzzed bytes (with
// `/` and NUL removed, so it stays one path component) and moves it, which is the part
// of the applet that has to survive any bytes: the path handling, the `quoteaf` text of
// `-v`, the trailing-slash and same-name comparisons, and the row values on the
// structured path.
use libfuzzer_sys::fuzz_target;

fn scratch() -> std::path::PathBuf {
    std::env::var_os("GVNIX_TEST_CWD")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

fuzz_target!(|data: &[u8]| {
    let dir = scratch();
    let _ = std::fs::create_dir_all(dir.join("u"));
    let text = String::from_utf8_lossy(data);
    let name: String = text
        .chars()
        .map(|c| if c == '/' || c == '\0' { '_' } else { c })
        .collect();
    let name = if name.is_empty() || name == "." || name == ".." {
        String::from("f")
    } else {
        name
    };
    let _ = std::fs::write(dir.join(&name), "payload");
    let _ = gvnix_applet_api::testing::run::<applet_mv::Mv>(&["-v", &name, "u/"], b"");
    // The same name with the flag that works on names, and with a destination that is
    // the name of a file rather than a directory: two different ways of getting back an
    // error record for the same bytes.
    let _ = gvnix_applet_api::testing::run::<applet_mv::Mv>(
        &["--strip-trailing-slashes", &name, "u/"],
        b"",
    );
    let _ = gvnix_applet_api::testing::run::<applet_mv::Mv>(&[&name, &name], b"");
    let _ = std::fs::remove_dir_all(dir.join("u"));
});
