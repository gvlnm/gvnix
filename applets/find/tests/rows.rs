//! The row path (G3/G4): with `GVNIX_TEST_FORCE_ROWS=1` the output sink takes rows, and
//! find's text formatter must render them as the direct-bytes path does. One test in its
//! own binary: the hook is read once per process.

use applet_find::Find;
use gvnix_applet_api::testing::run;

#[test]
fn rows_render_like_the_text_path() {
    // SAFETY: the only test of this binary, before anything reads the environment.
    unsafe { std::env::set_var("GVNIX_TEST_FORCE_ROWS", "1") };
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("find-rows-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("d/s")).unwrap();
    std::fs::write(root.join("d/s/f"), "x").unwrap();
    let d = root.join("d").to_string_lossy().into_owned();
    let cut = |b: &[u8]| String::from_utf8_lossy(b).replace(&format!("{}/", root.display()), "");
    let o = run::<Find>(&[&d, "-name", "f"], b"");
    assert_eq!((cut(&o.stdout).as_str(), o.code), ("d/s/f\n", 0));
    let o = run::<Find>(&[&d, "-type", "d", "-print0"], b"");
    assert_eq!(cut(&o.stdout), "d\0d/s\0");
    // -printf is text, rows or not
    let o = run::<Find>(&[&d, "-name", "f", "-printf", "%f!"], b"");
    assert_eq!(cut(&o.stdout), "f!");
    let _ = std::fs::remove_dir_all(&root);
}
