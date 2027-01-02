#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin, in a small scratch tree.
//
// An argument like `/` stores the whole file system: no run finishes, and the finding is the file
// system, not the applet. So no argument may name a path outside the tree, as in `applets/grep`
// and `applets/gzip`. Letters in front of a path (`-C/`, `-f/`, `--file=/`) count, too. The
// sandbox refuses every write outside it anyway. The tree is emptied and made again for each input:
// archives of a folder that holds the archives made before grow without end.
use libfuzzer_sys::fuzz_target;

/// No link in it leads anywhere: with `-h` and `-P` links are followed.
const ARCHIVE: &[u8] = include_bytes!("../../tests/fixtures/tar/gnu.tar");

/// The folder that `cargo xtask fuzz` makes for a run and removes after it. The variable may name
/// any folder when the target is started by hand, and that one is not ours to empty.
fn is_throwaway(d: &std::path::Path) -> bool {
    d.is_absolute()
        && d.ends_with("fuzz-tar-fuzz_args/1/2/3/4/5/cwd")
        && d.canonicalize()
            .is_ok_and(|real| real.ends_with("fuzz-tar-fuzz_args/1/2/3/4/5/cwd"))
}

/// Without the fuzz runner's scratch directory there is no tree: names are then just missing.
fn tree() {
    let Some(d) = std::env::var_os("GVNIX_TEST_CWD").map(std::path::PathBuf::from) else {
        return;
    };
    if is_throwaway(&d) {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            // what earlier inputs made; neither of the two follows a link
            let p = e.path();
            if std::fs::remove_file(&p).is_err() {
                let _ = std::fs::remove_dir_all(&p);
            }
        }
    }
    let _ = std::fs::create_dir_all(d.join("t/s"));
    let _ = std::fs::write(d.join("t/a"), "hello\n");
    let _ = std::fs::write(d.join("t/s/b"), "t/a\n-C t\n--exclude=b\n");
    let _ = std::fs::write(d.join("a"), ARCHIVE);
}

fuzz_target!(|data: &[u8]| {
    tree();
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .map(|a| {
            if a.contains('/') && !a.starts_with("t/") || a.contains("..") {
                "t"
            } else {
                a
            }
        })
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_tar::Tar>(&args, b"");
});
