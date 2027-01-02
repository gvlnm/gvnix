//! What happens to the files themselves: random trees that go into an archive and come back, the
//! exchange with the original program in both directions, limits and signals. The texts and
//! statuses are in the golden suites, hostile archives and other users in `security.yaml`.
#![cfg(unix)]

use gvnix_test::at_and_ts;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write as _;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::fs::{FileTypeExt as _, MetadataExt, PermissionsExt as _, symlink};
use std::path::Path;
use std::process::{Command, Stdio};

/// The original, when this machine has it.
fn original() -> Option<&'static str> {
    let out = Command::new("/usr/bin/tar")
        .arg("--version")
        .output()
        .ok()?;
    out.stdout
        .starts_with(b"tar (GNU tar) 1.35\n")
        .then_some("/usr/bin/tar")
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

    fn name(&mut self) -> OsString {
        let odd: [&[u8]; 8] = [
            b"\n",
            b"\\",
            b"\xc3\xa9",
            b"\xff",
            b" ",
            b"*",
            b"\x1b[31m",
            b"-",
        ];
        let n = [1, 3, 20, 99, 100, 101, 155, 200][self.roll(8) as usize];
        let mut v = Vec::new();
        while v.len() < n {
            match self.roll(9) {
                0 => v.extend_from_slice(odd[self.roll(8) as usize]),
                _ => v.push(b'a' + self.roll(26) as u8),
            }
        }
        OsString::from_vec(v)
    }

    fn bytes(&mut self) -> Vec<u8> {
        let n = [0, 1, 511, 512, 513, 10_240, 70_001, 300_000][self.roll(8) as usize];
        let mut v: Vec<u8> = (0..n).map(|_| self.roll(256) as u8).collect();
        if n > 60_000 && self.roll(2) == 0 {
            v[8192..40_960].fill(0);
        }
        v
    }
}

fn set_time(p: &Path, secs: u64, nanos: u32) {
    let t = std::time::UNIX_EPOCH + std::time::Duration::new(secs, nanos);
    let f = std::fs::File::open(p).unwrap();
    f.set_times(std::fs::FileTimes::new().set_accessed(t).set_modified(t))
        .unwrap();
}

/// A tree of a few levels below `dir`, of every kind of file that an ordinary user can make.
fn plant(dir: &Path, d: &mut Dice, depth: u32, files: &mut Vec<std::path::PathBuf>) {
    std::fs::create_dir_all(dir).unwrap();
    for _ in 0..1 + d.roll(5) {
        let p = dir.join(d.name());
        if std::fs::symlink_metadata(&p).is_ok() {
            continue;
        }
        match d.roll(9) {
            0..=1 if depth > 0 => {
                plant(&p, d, depth - 1, files);
                continue;
            }
            2 => {
                symlink(d.name(), &p).unwrap();
                continue;
            }
            3 if !files.is_empty() => {
                let old = &files[d.roll(files.len() as u64) as usize];
                std::fs::hard_link(old, &p).unwrap();
                continue;
            }
            4 => {
                let st = Command::new("mkfifo").arg("--").arg(&p).status().unwrap();
                assert!(st.success());
                continue;
            }
            _ => std::fs::write(&p, d.bytes()).unwrap(),
        }
        set_time(&p, d.roll(1_700_000_000), d.roll(1_000_000_000) as u32);
        let mode = [0o644, 0o600, 0o755, 0o400, 0o666, 0o711][d.roll(6) as usize];
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        files.push(p);
    }
    set_time(dir, d.roll(1_700_000_000), d.roll(1_000_000_000) as u32);
    let mode = [0o755, 0o700, 0o777][d.roll(3) as usize];
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// All there is to compare about a tree: by name the mode, time, contents and which of the other
/// names are the same file.
fn seen(top: &Path, nanos: bool) -> BTreeMap<Vec<u8>, String> {
    let mut out = BTreeMap::new();
    let mut first: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
    let mut todo = vec![top.to_path_buf()];
    let mut all = Vec::new();
    while let Some(p) = todo.pop() {
        let m = std::fs::symlink_metadata(&p).unwrap();
        if m.is_dir() {
            todo.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
        }
        all.push((p, m));
    }
    all.sort_by(|a, b| a.0.cmp(&b.0));
    for (p, m) in all {
        let name = p.strip_prefix(top).unwrap().as_os_str().as_bytes().to_vec();
        let same = first.entry(m.ino()).or_insert_with(|| name.clone()).clone();
        let what = if m.is_dir() {
            "dir".to_string()
        } else if m.is_symlink() {
            format!("link {:?}", std::fs::read_link(&p).unwrap())
        } else if m.file_type().is_fifo() {
            "fifo".to_string()
        } else {
            let b = std::fs::read(&p).unwrap();
            let sum = b.iter().fold(7u64, |h, x| {
                (h ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3)
            });
            format!("file {} {sum:x}", b.len())
        };
        let ns = if nanos { m.mtime_nsec() } else { 0 };
        let line = format!("{what} {:o} {}.{ns} {same:?}", m.mode(), m.mtime());
        out.insert(name, line);
    }
    out
}

fn run(program: &[&str], dir: &Path, args: &[&str]) {
    let mut c = Command::new(program[0]);
    c.args(&program[1..]).args(args).current_dir(dir);
    let out = c.env("LC_ALL", "C.UTF-8").output().unwrap();
    assert!(
        out.status.success(),
        "{program:?} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Trees through an archive: ours to ours and, with the original here, both ways between the
/// two. The same tree must give the same archive, too.
#[test]
fn random_trees_go_in_and_come_back() {
    let ours = [gvnix_test::util::get_tests_binary(), "tar"];
    let theirs = original().map(|t| [t]);
    for seed in 1..=12u64 {
        let (at, _ts) = at_and_ts!();
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        plant(&at.plus("t"), &mut dice, 3, &mut Vec::new());
        // not through the names of our own making: access times are in pax archives
        let top = at.plus(".");
        for format in ["gnu", "pax"] {
            let want = seen(&at.plus("t"), format == "pax");
            let f = format!("--format={format}");
            let mut programs: Vec<&[&str]> = vec![&ours];
            if let Some(t) = &theirs {
                programs.push(t);
            }
            for (i, maker) in programs.iter().enumerate() {
                let archive = format!("{format}{i}.tar");
                let make = ["-cf", &archive, "--sort=name", &f, "-C", "t", "."];
                // reading moves the access times: the second run sees what the third does
                run(maker, &top, &make);
                run(maker, &top, &make);
                for (j, taker) in programs.iter().enumerate() {
                    let to = format!("out-{format}{i}{j}");
                    at.mkdir(&to);
                    run(taker, &top, &["-xpf", &archive, "-C", &to]);
                    let got = seen(&at.plus(&to), format == "pax");
                    assert!(
                        got == want,
                        "seed {seed} {format} {i} {j}:\n{want:#?}\n{got:#?}"
                    );
                }
            }
            if theirs.is_some() {
                let (a, b) = (
                    at.read_bytes(&format!("{format}0.tar")),
                    at.read_bytes(&format!("{format}1.tar")),
                );
                assert!(a == b, "seed {seed}: two {format} archives");
            }
        }
    }
}

#[test]
fn files_with_holes_of_the_original() {
    let Some(tar) = original() else { return };
    let (at, ts) = at_and_ts!();
    let f = std::fs::File::create(at.plus("h")).unwrap();
    for i in 0..40u64 {
        use std::os::unix::fs::FileExt as _;
        f.write_all_at(format!("piece {i}").as_bytes(), i * 300_000)
            .unwrap();
    }
    f.set_len(20_000_000).unwrap();
    drop(f);
    let want = at.read_bytes("h");
    for (i, o) in [
        "--format=gnu",
        "--sparse-version=0.0",
        "--sparse-version=0.1",
        "--sparse-version=1.0",
    ]
    .iter()
    .enumerate()
    {
        let mut args = vec!["-cSf", "a.tar", o, "h"];
        if i > 0 {
            args.push("--format=pax");
        }
        run(&[tar], &at.plus("."), &args);
        let to = format!("o{i}");
        at.mkdir(&to);
        ts.ucmd().args(&["-xf", "a.tar", "-C", &to]).succeeds();
        assert!(at.read_bytes(&format!("{to}/h")) == want, "{o}");
        let m = at.metadata(&format!("{to}/h"));
        assert!(m.blocks() * 512 < 5_000_000, "{o}: the holes are filled");
        ts.ucmd()
            .args(&["-xOf", "a.tar"])
            .succeeds()
            .stdout_is_bytes(&want);
    }
}

/// One plain header, with what the sum needs.
fn header(name: &[u8], size: &[u8], flag: u8, link: &[u8]) -> Vec<u8> {
    let mut h = vec![0u8; 512];
    h[..name.len()].copy_from_slice(name);
    h[100..108].copy_from_slice(b"0000644\0");
    h[108..116].copy_from_slice(b"0000000\0");
    h[116..124].copy_from_slice(b"0000000\0");
    h[124..124 + size.len()].copy_from_slice(size);
    h[136..148].copy_from_slice(b"07346545000\0");
    h[156] = flag;
    h[157..157 + link.len()].copy_from_slice(link);
    h[257..265].copy_from_slice(b"ustar\x0000");
    h[148..156].fill(b' ');
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    h
}

/// Sizes that a header only claims: nothing is set aside for them.
#[test]
fn claimed_sizes_take_no_memory() {
    let (at, _ts) = at_and_ts!();
    for (flag, size) in [
        (b'L', "77777777777\0"),
        (b'K', "77777777777\0"),
        (b'x', "77777777777\0"),
        (b'g', "77777777777\0"),
        (b'0', "77777777777\0"),
        (b'L', "00100000001\0"),
        (b'x', "77777777777\0"),
    ] {
        let mut a = header(b"f", size.as_bytes(), flag, b"");
        a.extend_from_slice(&[b'x'; 2048]);
        at.write_bytes("a.tar", &a);
        for mode in ["-tf", "-xf"] {
            let r = Command::new("/bin/sh")
                .args(["-c", "ulimit -v 2000000; exec \"$0\" tar \"$1\" a.tar"])
                .arg(gvnix_test::util::get_tests_binary())
                .arg(mode)
                .current_dir(at.plus("."))
                .output()
                .unwrap();
            assert_eq!(r.status.code(), Some(2), "{} {mode}", flag as char);
        }
        assert!(!at.file_exists("f"), "an unfinished file stays");
    }
}

/// CVE-2025-62518: the size in the pax header counts, or a second archive in the data of the
/// file is taken for members.
#[test]
fn members_do_not_hide_in_a_file() {
    let (at, ts) = at_and_ts!();
    let mut inner = header(b"hidden", b"00000000000\0", b'0', b"");
    inner.extend_from_slice(&[0; 1024]);
    let record = format!("13 size={}\n", inner.len());
    let record = record.replace("13", &record.len().to_string());
    let mut a = header(
        b"PaxHeaders/f",
        format!("{:011o}\0", record.len()).as_bytes(),
        b'x',
        b"",
    );
    a.extend_from_slice(record.as_bytes());
    a.resize(1024, 0);
    a.extend_from_slice(&header(b"f", b"00000000000\0", b'0', b""));
    a.extend_from_slice(&inner);
    a.extend_from_slice(&header(b"last", b"00000000000\0", b'0', b""));
    a.extend_from_slice(&[0; 1024]);
    at.write_bytes("a.tar", &a);
    ts.ucmd()
        .args(&["-tf", "a.tar"])
        .succeeds()
        .stdout_is("f\nlast\n");
    ts.ucmd().args(&["-xf", "a.tar"]).succeeds().no_output();
    assert!(!at.file_exists("hidden") && at.read_bytes("f") == inner);
}

/// Folders without the right to write, which is taken away only at the end.
#[test]
fn read_only_folders_and_times() {
    let (at, ts) = at_and_ts!();
    at.mkdir("d");
    at.mkdir("d/e");
    at.write("d/e/f", "x\n");
    for (p, secs) in [("d/e/f", 1_000_000_000), ("d/e", 1_100_000_000), ("d", 9)] {
        set_time(&at.plus(p), secs, 0);
    }
    at.set_mode("d/e", 0o555);
    at.set_mode("d", 0o555);
    ts.ucmd().args(&["-cf", "a.tar", "d"]).succeeds();
    at.mkdir("o");
    ts.ucmd()
        .args(&["-xf", "a.tar", "-C", "o"])
        .succeeds()
        .no_output();
    for (p, secs, mode) in [
        ("o/d/e/f", 1_000_000_000, 0o644),
        ("o/d/e", 1_100_000_000, 0o555),
        ("o/d", 9, 0o555),
    ] {
        let m = at.metadata(p);
        assert_eq!((m.mtime(), m.mode() & 0o777 & mode), (secs, mode), "{p}");
    }
    for p in ["d", "d/e", "o/d", "o/d/e"] {
        at.set_mode(p, 0o755);
    }
}

/// An error while storing, and an archive that was there.
#[test]
fn an_archive_is_kept_when_adding_fails() {
    let (at, ts) = at_and_ts!();
    at.write("a", "1\n");
    ts.ucmd().args(&["-cf", "a.tar", "a"]).succeeds();
    let old = at.read_bytes("a.tar");
    ts.ucmd().args(&["-rf", "a.tar", "nope"]).fails_with_code(2);
    ts.ucmd()
        .args(&["-tf", "a.tar"])
        .succeeds()
        .stdout_is("a\n");
    assert!(at.read_bytes("a.tar")[..1024] == old[..1024]);
}

/// SIGINT, SIGTERM and SIGHUP: no half of a file, no half of an archive.
#[test]
fn a_signal_leaves_nothing_unfinished() {
    let (at, _ts) = at_and_ts!(); // `_ts` holds the directory
    at.mkdir("in");
    // the archive comes through a pipe that stays open: the file is never complete
    let mut start = header(b"big", b"77777777777\0", b'0', b"");
    start.extend_from_slice(&[b'x'; 100_000]);
    for (name, n) in [("-INT", 2), ("-TERM", 15), ("-HUP", 1)] {
        let mut c = Command::new(gvnix_test::util::get_tests_binary())
            .args(["tar", "-xf", "-", "-C", "in"])
            .current_dir(at.plus("."))
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut pipe = c.stdin.take().unwrap();
        pipe.write_all(&start).unwrap();
        wait_for(&at.plus("in/big"));
        // the archive says 0644, which is for a complete file
        assert_eq!(at.metadata("in/big").mode() & 0o7777, 0o600);
        kill(name, c.id());
        // the pipe is still open and nothing comes
        assert_eq!(c.wait().unwrap().code(), Some(128 + n), "{name}");
        drop(pipe);
        assert!(!at.file_exists("in/big"), "{name}");
    }
    let big = std::fs::File::create(at.plus("big")).unwrap();
    big.set_len(200 << 30).unwrap();
    for (name, n) in [("-INT", 2), ("-TERM", 15)] {
        // packed, so that the disk does not fill
        let mut c = Command::new(gvnix_test::util::get_tests_binary())
            .args(["tar", "-czf", "a.tar.gz", "big"])
            .current_dir(at.plus("."))
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        wait_for(&at.plus("a.tar.gz"));
        kill(name, c.id());
        assert_eq!(c.wait().unwrap().code(), Some(128 + n), "{name}");
        assert!(!at.file_exists("a.tar.gz"), "{name}");
    }
}

fn wait_for(p: &Path) {
    let t = std::time::Instant::now();
    while !p.exists() {
        assert!(t.elapsed().as_secs() < 30, "{p:?} was not started");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn kill(signal: &str, pid: u32) {
    let st = Command::new("/bin/kill")
        .args([signal, &pid.to_string()])
        .status()
        .unwrap();
    assert!(st.success());
}

/// Two lists of one archive can be compared: the rows have a key.
#[test]
fn what_changed_between_two_archives() {
    let (at, ts) = at_and_ts!();
    at.write("a", "1\n");
    at.write("b", "1\n");
    let list = |args: &[&str]| {
        let mut c = ts.ucmd();
        c.env("GVNIX_HOME", at.plus("home")).args(&["-tf", "x.tar"]);
        c.args(args).succeeds().stdout_str().to_string()
    };
    ts.ucmd().args(&["-cf", "x.tar", "a", "b"]).succeeds();
    assert_eq!(list(&["--snapshot", "before"]), "a\nb\n");
    at.write("b", "longer\n");
    ts.ucmd().args(&["-cf", "x.tar", "a", "b"]).succeeds();
    let sql = "SELECT change, key, old, new WHERE field = 'size'";
    let got = list(&["--diff", "before", "--sql", sql]);
    assert!(
        got.contains('b') && got.ends_with("\t2\t7\n") && got.lines().count() == 1,
        "{got}"
    );
}
