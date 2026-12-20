#![no_main]
// G9: `rmdir` reads no input (the card's §1: Input: None), so the fuzz bytes go where
// `rmdir` parses data: a directory **name**. Each run creates a directory whose name is the
// fuzzed bytes (with `/` and NUL replaced, so it stays one path component) and removes it,
// which is the part of the applet that has to survive any bytes: the path handling, the
// `quoteaf` text of `-v`, the trailing slash GNU strips, the `-p` parent walk and the row
// values on the structured path. The scaffold's original `&[]` target always hit the
// missing-operand usage error and reached none of it (cov 0, corp 0), so the deep run had
// nothing productive to fuzz.
use libfuzzer_sys::fuzz_target;

/// The fuzz runner's throwaway directory (`cargo xtask fuzz` sets `GVNIX_TEST_CWD`, and the
/// in-process runs resolve the relative names below against it). Without it this target does
/// nothing: a fallback to the shared temporary directory would `remove_dir_all` whatever
/// entry there a fuzzed name matches (review, 2026-12-05).
fn scratch() -> Option<std::path::PathBuf> {
    std::env::var_os("GVNIX_TEST_CWD").map(std::path::PathBuf::from)
}

fuzz_target!(|data: &[u8]| {
    let Some(dir) = scratch() else {
        return;
    };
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
    let target = dir.join(&name);
    let _ = std::fs::remove_dir_all(&target);
    // -v on the empty directory: the removing line, then the successful removal.
    if std::fs::create_dir(&target).is_ok() {
        let _ = gvnix_applet_api::testing::run::<applet_rmdir::Rmdir>(&["-v", name.as_str()], b"");
    }
    // The same bytes once more, now missing: the error record for a directory that is not
    // there.
    let _ = gvnix_applet_api::testing::run::<applet_rmdir::Rmdir>(&[name.as_str()], b"");
    // A trailing slash on a fresh directory: GNU strips it before removing.
    let _ = std::fs::create_dir(&target);
    let slash = format!("{name}/");
    let _ = gvnix_applet_api::testing::run::<applet_rmdir::Rmdir>(&[slash.as_str()], b"");
    // -p parent walk over the same bytes: a nested empty directory removed together with
    // its (now empty) parent.
    let _ = std::fs::create_dir_all(target.join("child"));
    let nested = format!("{name}/child");
    let _ = gvnix_applet_api::testing::run::<applet_rmdir::Rmdir>(&["-p", nested.as_str()], b"");
    let _ = std::fs::remove_dir_all(&target);
});
