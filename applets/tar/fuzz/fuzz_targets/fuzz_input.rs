#![no_main]
// G9: any bytes as an archive, and real archives with some bytes changed and the sums of their
// headers put right again, since a header with a wrong sum is not looked at any further: listed, its contents to the output, and unpacked into an empty
// folder of the scratch directory. What is next to that folder must stay as it is.
use libfuzzer_sys::fuzz_target;

const REAL: [&[u8]; 9] = [
    include_bytes!("../../tests/fixtures/tar/gnu.tar"),
    include_bytes!("../../tests/fixtures/tar/pax.tar"),
    include_bytes!("../../tests/fixtures/tar/ustar.tar"),
    include_bytes!("../../tests/fixtures/tar/link.tar"),
    include_bytes!("../../tests/fixtures/tar/out.tar"),
    include_bytes!("../../tests/fixtures/tar/odd.tar"),
    include_bytes!("../../tests/fixtures/tar/sparse-gnu.tar"),
    include_bytes!("../../tests/fixtures/tar/sparse-0.1.tar"),
    include_bytes!("../../tests/fixtures/tar/sparse-1.0.tar"),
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
    for b in v.chunks_exact_mut(512) {
        if b[257..262] == *b"ustar" {
            b[148..156].fill(b' ');
            let sum: u32 = b.iter().map(|x| u32::from(*x)).sum();
            b[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        }
    }
    v
}

fuzz_target!(|bytes: &[u8]| {
    let data = &archive(bytes)[..];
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
