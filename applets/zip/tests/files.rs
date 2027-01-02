//! What happens to the files themselves: random trees that go into an archive and come back, the
//! exchange with Info-ZIP in both directions, archives that are changed, signals. The texts and
//! statuses are in the golden suites, other users in `security.yaml`.
#![cfg(unix)]

use gvnix_test::at_and_ts;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write as _;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// Info-ZIP's zip and unzip, when this machine has them.
fn originals() -> Option<[&'static str; 2]> {
    let says = |p: &str, text: &[u8]| {
        let o = Command::new(p).arg("-v").output().ok()?;
        o.stdout
            .windows(text.len())
            .any(|w| w == text)
            .then_some(())
    };
    says("/usr/bin/zip", b"This is Zip 3.0")?;
    says("/usr/bin/unzip", b"UnZip 6.00")?;
    Some(["/usr/bin/zip", "/usr/bin/unzip"])
}

/// xorshift: the same trees on every machine.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }

    /// `odd`: also what Info-ZIP's unzip changes or refuses.
    fn name(&mut self, odd: bool) -> OsString {
        let all: [&[u8]; 9] = [
            b"\xc3\xa9",
            b"-",
            b" ",
            b"#",
            b"\n",
            b"\\",
            b"\xff",
            b"*",
            b"\x1b[31m",
        ];
        let n = [1, 3, 20, 99, 200][self.roll(5) as usize];
        let mut v = Vec::new();
        while v.len() < n {
            match self.roll(9) {
                0 => v.extend_from_slice(all[self.roll(if odd { 9 } else { 4 }) as usize]),
                _ => v.push(b'a' + self.roll(26) as u8),
            }
        }
        OsString::from_vec(v)
    }

    /// Some of it packs well, some not at all.
    fn bytes(&mut self) -> Vec<u8> {
        let n = [0, 1, 511, 70_001, 300_000, 1_048_576, 1_048_577, 2_500_000];
        let n = n[self.roll(8) as usize];
        let most = [1, 4, 256][self.roll(3) as usize];
        (0..n).map(|_| self.roll(most) as u8).collect()
    }
}

fn set_time(p: &Path, secs: u64) {
    let t = std::time::UNIX_EPOCH + std::time::Duration::new(secs, 0);
    let f = std::fs::File::open(p).unwrap();
    f.set_times(std::fs::FileTimes::new().set_modified(t))
        .unwrap();
}

fn plant(dir: &Path, d: &mut Dice, depth: u32, odd: bool) {
    std::fs::create_dir_all(dir).unwrap();
    for _ in 0..1 + d.roll(5) {
        let p = dir.join(d.name(odd));
        if std::fs::symlink_metadata(&p).is_ok() {
            continue;
        }
        match d.roll(7) {
            0..=1 if depth > 0 => {
                plant(&p, d, depth - 1, odd);
                continue;
            }
            2 => {
                symlink(d.name(odd), &p).unwrap();
                continue;
            }
            _ => std::fs::write(&p, d.bytes()).unwrap(),
        }
        set_time(&p, 400_000_000 + d.roll(1_500_000_000));
        let mode = [0o644, 0o600, 0o755, 0o400, 0o666, 0o711][d.roll(6) as usize];
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    set_time(dir, 400_000_000 + d.roll(1_500_000_000));
    let mode = [0o755, 0o700, 0o777][d.roll(3) as usize];
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// All there is to compare about a tree.
fn seen(top: &Path) -> BTreeMap<Vec<u8>, String> {
    let mut out = BTreeMap::new();
    let mut todo = vec![top.to_path_buf()];
    while let Some(p) = todo.pop() {
        let m = std::fs::symlink_metadata(&p).unwrap();
        let name = p.strip_prefix(top).unwrap().as_os_str().as_bytes().to_vec();
        let what = if m.is_symlink() {
            // not every program sets the times of links
            format!("link {:?}", std::fs::read_link(&p).unwrap())
        } else if m.is_dir() {
            todo.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
            format!("dir {:o} {}", m.mode(), m.mtime())
        } else {
            let b = std::fs::read(&p).unwrap();
            let sum = b.iter().fold(7u64, |h, x| {
                (h ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3)
            });
            format!("file {:o} {} {} {sum:x}", m.mode(), m.mtime(), b.len())
        };
        out.insert(name, what);
    }
    out
}

/// Runs a program without a umask: the modes of the archive are to be seen.
fn run(program: &[&str], dir: &Path, args: &[&str]) -> Output {
    let out = Command::new("/bin/sh")
        .args(["-c", "umask 0; exec \"$@\"", "sh"])
        .args(program)
        .args(args)
        .current_dir(dir)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{program:?} {args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn ours() -> [[&'static str; 2]; 2] {
    let b = gvnix_test::util::get_tests_binary();
    [[b, "zip"], [b, "unzip"]]
}

/// Trees through an archive: ours to ours with any names and, with Info-ZIP here, both ways
/// between the two.
#[test]
fn random_trees_go_in_and_come_back() {
    let [zip, unzip] = ours();
    let theirs = originals().map(|[z, u]| [[z], [u]]);
    for seed in 1..=16u64 {
        let (at, _ts) = at_and_ts!();
        let odd = theirs.is_none() || seed % 2 == 0;
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        plant(&at.plus("t"), &mut dice, 3, odd);
        let want = seen(&at.plus("t"));
        let top = at.plus(".");
        let mut makers: Vec<&[&str]> = vec![&zip];
        let mut takers: Vec<&[&str]> = vec![&unzip];
        if let Some([z, u]) = &theirs
            && !odd
        {
            makers.push(z);
            takers.push(u);
        }
        for (i, maker) in makers.iter().enumerate() {
            let archive = format!("{i}.zip");
            let level = ["-1", "-6", "-9", "-0"][(seed % 4) as usize];
            run(maker, &top, &["-qry", level, &archive, "t"]);
            for (j, taker) in takers.iter().enumerate() {
                let to = format!("out-{i}{j}");
                run(taker, &top, &["-tqq", &archive]);
                run(taker, &top, &["-qq", &archive, "-d", &to]);
                let got = seen(&at.plus(format!("{to}/t")));
                assert!(got == want, "seed {seed} {i} {j}:\n{want:#?}\n{got:#?}");
            }
        }
    }
}

/// What goes to a pipe has its sizes after the data.
#[test]
fn streamed_archives_are_read_by_others() {
    let Some([_, theirs]) = originals() else {
        return;
    };
    let [[bin, _], _] = ours();
    let (at, _ts) = at_and_ts!();
    let mut dice = Dice(99);
    let big: Vec<u8> = (0..3_000_000).map(|_| dice.roll(16) as u8).collect();
    at.write_bytes("big", &big);
    at.write("small", "small\n");
    for method in ["store", "deflate", "bzip2"] {
        let line = format!("'{bin}' zip -qZ {method} - big small | cat >a.zip");
        run(&["/bin/sh"], &at.plus("."), &["-c", &line]);
        run(&[theirs], &at.plus("."), &["-tqq", "a.zip"]);
        let o = run(&[theirs], &at.plus("."), &["-p", "a.zip", "big"]);
        assert!(o.stdout == big, "{method}");
        // a member that was streamed is taken over into a file, and into another
        run(&[bin, "zip"], &at.plus("."), &["-q", "a.zip", "small"]);
        run(&[bin, "zip"], &at.plus("."), &["-qd", "a.zip", "small"]);
        run(&[theirs], &at.plus("."), &["-tqq", "a.zip"]);
        let o = run(&[theirs], &at.plus("."), &["-p", "a.zip"]);
        assert!(o.stdout == big, "{method}, taken over");
    }
}

#[test]
fn the_same_files_give_the_same_archive() {
    let (at, ts) = at_and_ts!();
    plant(&at.plus("t"), &mut Dice(5), 2, true);
    ts.ucmd().args(&["-qr", "a.zip", "t"]).succeeds();
    ts.ucmd().args(&["-qr", "b.zip", "t"]).succeeds();
    assert!(at.read_bytes("a.zip") == at.read_bytes("b.zip"));
}

/// What is not replaced is not touched, a program in front and a comment neither.
#[test]
fn other_members_stay_byte_for_byte() {
    let (at, ts) = at_and_ts!();
    at.write("a", "first\n");
    at.write_bytes("b", &[b'b'; 5000]);
    at.write("c", "third\n");
    ts.ucmd().args(&["-q", "x.zip", "a", "b", "c"]).succeeds();
    let old = at.read_bytes("x.zip");
    at.write("a", "longer than before\n");
    ts.ucmd().args(&["-q", "x.zip", "a"]).succeeds();
    let new = at.read_bytes("x.zip");
    let b = |v: &[u8]| {
        let at = v
            .windows(5)
            .position(|w| w == b"PK\x03\x04\x0a" || w == b"PK\x03\x04\x14");
        let next = |from: usize| {
            from + 1
                + v[from + 1..]
                    .windows(4)
                    .position(|w| w == b"PK\x03\x04")
                    .unwrap()
        };
        let second = next(at.unwrap());
        v[second..next(second)].to_vec()
    };
    assert!(b(&old) == b(&new) && old != new);

    let front = include_bytes!("../../unzip/tests/fixtures/zip/front.zip");
    at.write_bytes("f.zip", front);
    ts.ucmd().args(&["-q", "f.zip", "c"]).succeeds();
    let f = at.read_bytes("f.zip");
    assert!(f.starts_with(b"#!/bin/sh\nexit\nPK\x03\x04"));
    let comment = include_bytes!("../../unzip/tests/fixtures/zip/comment.zip");
    at.write_bytes("c.zip", comment);
    ts.ucmd().args(&["-q", "c.zip", "c"]).succeeds();
    assert!(at.read_bytes("c.zip").ends_with(b" and\nmore"));
}

/// A member whose header has another name than the index: whoever reads the result would have
/// to choose, and its size may not fit any more. (Found by fuzzing.)
#[test]
fn a_header_with_another_name_is_not_taken_over() {
    let (at, ts) = at_and_ts!();
    at.write("new", "new\n");
    let front = include_bytes!("../../unzip/tests/fixtures/zip/front.zip");
    // the length of the name, and the name itself
    for (place, to) in [(41, 0), (45, b'b')] {
        let mut v = front.to_vec();
        assert!(v[place] == 1 || v[place] == b'a');
        v[place] = to;
        at.write_bytes("x.zip", &v);
        let r = ts.ucmd().args(&["-q", "x.zip", "new"]).fails_with_code(3);
        r.stderr_contains("different names");
        assert!(at.read_bytes("x.zip") == v);
    }
}

/// The archive that is there keeps its rights, and a link to it stays a link.
#[test]
fn an_archive_that_is_changed_stays_itself() {
    let (at, ts) = at_and_ts!();
    at.write("a", "1\n");
    at.mkdir("real");
    ts.ucmd().args(&["-q", "real/x.zip", "a"]).succeeds();
    at.set_mode("real/x.zip", 0o640);
    at.symlink_file("real/x.zip", "l.zip");
    at.write("b", "2\n");
    ts.ucmd().args(&["-q", "l.zip", "b"]).succeeds();
    assert!(at.is_symlink("l.zip"));
    assert_eq!(at.metadata("real/x.zip").mode() & 0o7777, 0o640);
    let left = std::fs::read_dir(at.plus("real")).unwrap().count();
    assert_eq!(left, 1, "a file stays beside the archive");
}

/// A name that is there once more in the archive, and files that are too many for one.
#[test]
fn members_with_one_name_are_replaced_by_one() {
    let (at, ts) = at_and_ts!();
    let twice = include_bytes!("../../unzip/tests/fixtures/zip/twice.zip");
    at.write_bytes("x.zip", twice);
    at.write("a", "new\n");
    ts.ucmd()
        .args(&["x.zip", "a"])
        .succeeds()
        .stdout_is("updating: a (stored 0%)\n");
    let [_, unzip] = ours();
    let o = run(&unzip, &at.plus("."), &["-p", "x.zip"]);
    assert_eq!(o.stdout, b"new\n");
}

/// `-m` removes nothing that is not in the archive.
#[test]
fn files_stay_when_something_fails() {
    let (at, ts) = at_and_ts!();
    at.write("a", "1\n");
    at.write("p", "secret\n");
    at.set_mode("p", 0);
    at.write("x.zip", "no archive\n");
    ts.ucmd().args(&["-m", "x.zip", "a"]).fails_with_code(3);
    assert!(at.file_exists("a"));
    if std::fs::File::open(at.plus("p")).is_err() {
        ts.ucmd()
            .args(&["-m", "y.zip", "a", "p"])
            .fails_with_code(18);
        assert!(!at.file_exists("a") && at.metadata("p").len() == 7);
    }
    at.mkdir("ro");
    at.write("b", "2\n");
    at.set_mode("ro", 0o555);
    if std::fs::write(at.plus("ro/t"), "").is_err() {
        ts.ucmd().args(&["-m", "ro/x.zip", "b"]).fails_with_code(15);
        assert!(at.file_exists("b"));
    }
    at.set_mode("ro", 0o755);
}

/// SIGINT, SIGTERM and SIGHUP: the old archive is there as it was, and nothing beside it.
#[test]
fn a_signal_leaves_the_old_archive() {
    let (at, ts) = at_and_ts!();
    at.write("a", "1\n");
    at.mkdir("d");
    ts.ucmd().args(&["-q", "d/x.zip", "a"]).succeeds();
    let old = at.read_bytes("d/x.zip");
    for (name, n) in [("-INT", 2), ("-TERM", 15), ("-HUP", 1)] {
        for archive in ["d/x.zip", "d/new.zip"] {
            let mut c = Command::new(gvnix_test::util::get_tests_binary())
                .args(["zip", "-q", archive, "-"])
                .current_dir(at.plus("."))
                .stdin(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut pipe = c.stdin.take().unwrap();
            // the pipe stays open: the archive is never complete
            pipe.write_all(&vec![b'x'; 3 << 20]).unwrap();
            let t = std::time::Instant::now();
            while std::fs::read_dir(at.plus("d")).unwrap().count() < 2 {
                assert!(t.elapsed().as_secs() < 30, "the archive was not started");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let st = Command::new("/bin/kill")
                .args([name, &c.id().to_string()])
                .status()
                .unwrap();
            assert!(st.success());
            assert_eq!(c.wait().unwrap().code(), Some(128 + n), "{name}");
            drop(pipe);
            assert!(at.read_bytes("d/x.zip") == old, "{name}");
            let left = std::fs::read_dir(at.plus("d")).unwrap().count();
            assert_eq!(left, 1, "{name}: something stays beside the archive");
        }
    }
}

/// More than 65535 members need the large index.
#[test]
fn many_members() {
    let (at, ts) = at_and_ts!();
    at.mkdir("d");
    for i in 0..70_000 {
        std::fs::File::create(at.plus(format!("d/{i}"))).unwrap();
    }
    ts.ucmd().args(&["-qrX", "a.zip", "d"]).succeeds();
    let [_, unzip] = ours();
    let o = run(&unzip, &at.plus("."), &["-Zt", "a.zip"]);
    assert!(o.stdout.starts_with(b"70001 files, 0 bytes"));
    if let Some([_, theirs]) = originals() {
        let o = run(&[theirs], &at.plus("."), &["-Zt", "a.zip"]);
        assert!(o.stdout.starts_with(b"70001 files, 0 bytes"));
    }
}

/// A file of more than 4 GiB, which packs to almost nothing.
#[test]
fn a_large_file() {
    let (at, ts) = at_and_ts!();
    let f = std::fs::File::create(at.plus("big")).unwrap();
    f.set_len((4 << 30) + 7).unwrap();
    at.write("after", "2\n");
    ts.ucmd().args(&["-q1", "a.zip", "big", "after"]).succeeds();
    let [_, unzip] = ours();
    let mut all: Vec<&[&str]> = vec![&unzip];
    let theirs = originals().map(|[_, u]| [u]);
    if let Some(u) = &theirs {
        all.push(u);
    }
    for u in all {
        let o = run(u, &at.plus("."), &["-Z", "a.zip", "big"]);
        let text = String::from_utf8_lossy(&o.stdout).into_owned();
        assert!(text.contains(" 4294967303 "), "{text}");
        let o = run(u, &at.plus("."), &["-p", "a.zip", "after"]);
        assert_eq!(o.stdout, b"2\n");
    }
}
