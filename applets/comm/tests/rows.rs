//! The row path (G3, 04 §9.1): with `GVNIX_TEST_FORCE_ROWS=1` the stage's rows are rendered
//! by `comm`'s text formatter instead of being written as bytes, and the result must be the
//! same bytes. One test in its own binary: the hook is read once per process.

use applet_comm::Comm;
use gvnix_applet_api::testing::run;

#[test]
fn rows_render_like_the_text_path() {
    // SAFETY: the only test of this binary, before anything reads the environment.
    unsafe { std::env::set_var("GVNIX_TEST_FORCE_ROWS", "1") };
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("comm-rows-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("mkdir");
    let file = |n: &str, c: &[u8]| {
        let p = root.join(n);
        std::fs::write(&p, c).expect("write");
        p.to_string_lossy().into_owned()
    };
    let (x, y, u) = (
        file("x", b"a\nb\nd\n"),
        file("y", b"b\nc\nd\n"),
        file("u", b"b\na\n"),
    );

    for (flags, want) in [
        (&[] as &[&str], "a\n\t\tb\n\tc\n\t\td\n"),
        (&["-1"][..], "\tb\nc\n\td\n"),
        (&["-12"][..], "b\nd\n"),
        (&["-3"][..], "a\n\tc\n"),
        (&["--total"][..], "a\n\t\tb\n\tc\n\t\td\n1\t1\t2\ttotal\n"),
        (&["--output-delimiter=,"][..], "a\n,,b\n,c\n,,d\n"),
        (&["--output-delimiter="][..], "a\n\0\0b\n\0c\n\0\0d\n"),
        (&["--nocheck-order"][..], "a\n\t\tb\n\tc\n\t\td\n"),
    ] {
        let mut argv: Vec<&str> = flags.to_vec();
        argv.extend([&x.as_str(), &y.as_str()]);
        let o = run::<Comm>(&argv, b"");
        assert_eq!(
            o.stdout,
            want.as_bytes(),
            "{argv:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
    // an unsorted FILE1 with `--check-order`: the run stops at the disorder
    let o = run::<Comm>(&["--check-order", &u, &y], b"");
    assert_eq!(o.stdout, b"\t\tb\n");
    assert_eq!(o.code, 1);

    let _ = std::fs::remove_dir_all(&root);
}
