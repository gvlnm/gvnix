#![no_main]
// G9: any bytes as an archive, and real archives with some bytes changed: listed, tested, its
// contents to the output, and unpacked into an empty folder of the scratch directory. What is
// next to that folder must stay as it is.
use libfuzzer_sys::fuzz_target;

const REAL: [&[u8]; 9] = [
    include_bytes!("../../tests/fixtures/zip/with.zip"),
    include_bytes!("../../tests/fixtures/zip/plain.zip"),
    include_bytes!("../../tests/fixtures/zip/methods.zip"),
    include_bytes!("../../tests/fixtures/zip/link.zip"),
    include_bytes!("../../tests/fixtures/zip/dots.zip"),
    include_bytes!("../../tests/fixtures/zip/dos.zip"),
    include_bytes!("../../tests/fixtures/zip/comment.zip"),
    include_bytes!("../../tests/fixtures/zip/front.zip"),
    include_bytes!("../../tests/fixtures/zip/twice.zip"),
];

/// The first byte picks an archive; each group of three is a place and what goes there. Places
/// from the end are as likely as from the start: the index is there.
fn archive(data: &[u8]) -> Vec<u8> {
    let Some((first, rest)) = data.split_first() else {
        return Vec::new();
    };
    let Some(real) = REAL.get(usize::from(*first)) else {
        return data.to_vec();
    };
    let mut v = real.to_vec();
    for c in rest.chunks_exact(3) {
        let at = usize::from(u16::from_le_bytes([c[0], c[1]])) % v.len();
        v[at] = c[2];
    }
    v
}

fuzz_target!(|bytes: &[u8]| {
    let data = &archive(bytes)[..];
    let run = gvnix_applet_api::testing::run::<applet_unzip::Unzip>;
    for o in ["-v", "-Z", "-t"] {
        let r = run(&[o, "--max-ratio=1000", "-"], data);
        assert!([0, 1, 2, 3, 9, 11, 12, 81].contains(&r.code), "{o}: {}", r.code);
    }
    let _ = run(&["-p", "-"], data);
    let Some(d) = std::env::var_os("GVNIX_TEST_CWD").map(std::path::PathBuf::from) else {
        return;
    };
    // a new folder for each input, below one that is checked
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let id = format!("x{}-{n}", std::process::id());
    let out = d.join(&id);
    let (beside, into) = (out.join("beside"), out.join("into"));
    let made = std::fs::create_dir(&out)
        .and_then(|()| std::fs::create_dir(&into))
        .and_then(|()| std::fs::write(&beside, "mine"));
    if made.is_err() {
        return;
    }
    let to = format!("{id}/into");
    let _ = run(&["-o", "-", "-d", &to], data);
    assert_eq!(std::fs::read(&beside).ok().as_deref(), Some(&b"mine"[..]));
    let names = std::fs::read_dir(&out).map_or(0, Iterator::count);
    assert_eq!(names, 2, "something was made outside of the folder");
    // the tree was made by this run; links in it are removed, not followed
    let _ = std::fs::remove_dir_all(&out);
});
