#![no_main]
// G9: any bytes as an archive: listed, its contents to the output, and unpacked into an empty
// folder of the scratch directory. What is next to that folder must stay as it is.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let run = gvnix_applet_api::testing::run::<applet_tar::Tar>;
    let list = run(&["-tv"], data);
    assert!(list.code == 0 || list.code == 2, "{}", list.code);
    let _ = run(&["-xO"], data);
    let Some(d) = std::env::var_os("GVNIX_TEST_CWD").map(std::path::PathBuf::from) else {
        return;
    };
    // a new folder for each input, below one that is checked
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let out = d.join(format!("x{n}"));
    let (beside, into) = (out.join("beside"), out.join("into"));
    let made = std::fs::create_dir(&out)
        .and_then(|()| std::fs::create_dir(&into))
        .and_then(|()| std::fs::write(&beside, "mine"));
    if made.is_err() {
        return;
    }
    let to = format!("x{n}/into");
    let _ = run(&["-x", "-C", &to], data);
    assert_eq!(std::fs::read(&beside).ok().as_deref(), Some(&b"mine"[..]));
    let names = std::fs::read_dir(&out).map_or(0, Iterator::count);
    assert_eq!(names, 2, "something was made outside of the folder");
    // the tree was made by this run; links in it are removed, not followed
    let _ = std::fs::remove_dir_all(&out);
});
