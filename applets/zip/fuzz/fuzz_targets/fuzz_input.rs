#![no_main]
// G9: the bytes as an archive that something is added to and deleted from. Either it is refused
// and stays as it was, or the result can be read from beginning to end.
use libfuzzer_sys::fuzz_target;

const REAL: [&[u8]; 4] = [
    include_bytes!("../../../unzip/tests/fixtures/zip/with.zip"),
    include_bytes!("../../../unzip/tests/fixtures/zip/plain.zip"),
    include_bytes!("../../../unzip/tests/fixtures/zip/front.zip"),
    include_bytes!("../../../unzip/tests/fixtures/zip/twice.zip"),
];

/// The first byte picks an archive; each group of three is a place and what goes there.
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
    let run = gvnix_applet_api::testing::run::<applet_zip::Zip>;
    // the bytes as a member, too
    let r = run(&["-q", "-", "-"], bytes);
    assert_eq!(r.code, 0);
    let Some(d) = std::env::var_os("GVNIX_TEST_CWD").map(std::path::PathBuf::from) else {
        return;
    };
    // several of these run in the same folder at once
    let id = std::process::id();
    let (zip, file) = (format!("x{id}.zip"), format!("new{id}"));
    let (a, new) = (d.join(&zip), d.join(&file));
    if std::fs::write(&a, data).is_err() || std::fs::write(&new, "new\n").is_err() {
        return;
    }
    for args in [&["-q", &zip, &file][..], &["-qd", &zip, &file]] {
        let before = std::fs::read(&a).ok();
        let r = run(args, b"");
        let after = std::fs::read(&a).ok();
        if r.code != 0 {
            assert!(before == after, "{args:?}: refused, and changed");
            break;
        }
        // its own result is an archive that it can go on with
        let again = run(&["-q", &zip, &file], b"");
        assert_eq!(again.code, 0, "{args:?}");
        let _ = std::fs::write(&a, after.unwrap_or_default());
    }
    let _ = (std::fs::remove_file(&a), std::fs::remove_file(&new));
});
