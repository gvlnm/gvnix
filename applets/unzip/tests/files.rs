//! Limits, archives that claim what is not so, and signals. Trees that go into an archive and come
//! back are in `applets/zip/tests/files.rs`, the texts and statuses in the golden suites, links and
//! other users in `security.yaml`.
#![cfg(unix)]

use gvnix_test::at_and_ts;
use std::io::Write as _;
use std::os::unix::fs::MetadataExt as _;
use std::process::{Command, Stdio};

/// One stored or deflated member, byte by byte.
struct Member<'a> {
    name: &'a [u8],
    method: u16,
    crc: u32,
    size: u32,
    data: &'a [u8],
}

fn archive(members: &[Member<'_>]) -> Vec<u8> {
    let (mut v, mut index) = (Vec::new(), Vec::new());
    for m in members {
        let at = v.len() as u32;
        let mut middle = Vec::new();
        middle.extend_from_slice(&20u16.to_le_bytes());
        middle.extend_from_slice(&0u16.to_le_bytes());
        middle.extend_from_slice(&m.method.to_le_bytes());
        middle.extend_from_slice(&[0, 0, 0x21, 0x50]);
        middle.extend_from_slice(&m.crc.to_le_bytes());
        middle.extend_from_slice(&(m.data.len() as u32).to_le_bytes());
        middle.extend_from_slice(&m.size.to_le_bytes());
        middle.extend_from_slice(&(m.name.len() as u16).to_le_bytes());
        middle.extend_from_slice(&[0; 2]);
        v.extend_from_slice(b"PK\x03\x04");
        v.extend_from_slice(&middle);
        v.extend_from_slice(m.name);
        v.extend_from_slice(m.data);
        index.extend_from_slice(b"PK\x01\x02\x14\x03");
        index.extend_from_slice(&middle);
        index.extend_from_slice(&[0; 6]);
        index.extend_from_slice(&(0o100_644u32 << 16).to_le_bytes());
        index.extend_from_slice(&at.to_le_bytes());
        index.extend_from_slice(m.name);
    }
    let (start, n) = (v.len() as u32, members.len() as u16);
    v.extend_from_slice(&index);
    v.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    v.extend_from_slice(&n.to_le_bytes());
    v.extend_from_slice(&n.to_le_bytes());
    v.extend_from_slice(&(index.len() as u32).to_le_bytes());
    v.extend_from_slice(&start.to_le_bytes());
    v.extend_from_slice(&[0; 2]);
    v
}

fn kill(signal: &str, pid: u32) {
    let st = Command::new("/bin/kill")
        .args([signal, &pid.to_string()])
        .status()
        .unwrap();
    assert!(st.success());
}

/// Sizes that an archive only claims: nothing is set aside for them, and no more comes out.
#[test]
fn claimed_sizes_take_no_memory() {
    let (at, _ts) = at_and_ts!();
    let a = archive(&[
        Member {
            name: b"stored",
            method: 0,
            crc: 0,
            size: 0xffff_fff0,
            data: b"x",
        },
        // deflate: a block of 5 stored bytes, where the index says 2
        Member {
            name: b"more",
            method: 8,
            crc: 0,
            size: 2,
            data: b"\x01\x05\0\xfa\xffhello",
        },
        Member {
            name: b"broken",
            method: 8,
            crc: 0,
            size: 0xffff_fff0,
            data: b"\xff\xff\xff",
        },
    ]);
    at.write_bytes("a.zip", &a);
    for args in ["-l", "-t", "-o"] {
        let r = Command::new("/bin/sh")
            .args(["-c", "ulimit -v 2000000; exec \"$0\" unzip \"$1\" a.zip"])
            .arg(gvnix_test::util::get_tests_binary())
            .arg(args)
            .current_dir(at.plus("."))
            .output()
            .unwrap();
        let want = if args == "-l" { 0 } else { 2 };
        assert_eq!(r.status.code(), Some(want), "{args}");
    }
    for f in ["stored", "more", "broken"] {
        assert!(!at.file_exists(f), "the damaged {f} stays");
    }
}

/// An archive whose contents are more than 200 times as large, and more than 1 GiB.
#[test]
fn a_bomb_is_stopped() {
    let (at, ts) = at_and_ts!();
    let f = std::fs::File::create(at.plus("zeros")).unwrap();
    f.set_len(1100 << 20).unwrap();
    drop(f);
    let bin = gvnix_test::util::get_tests_binary();
    let st = Command::new(bin)
        .args(["zip", "-qm", "b.zip", "zeros"])
        .current_dir(at.plus("."))
        .status()
        .unwrap();
    assert!(st.success() && !at.file_exists("zeros"));
    ts.ucmd()
        .arg("b.zip")
        .fails_with_code(12)
        .stderr_contains("--max-ratio=N allows more");
    assert!(!at.file_exists("zeros"), "the unfinished file stays");
    ts.ucmd()
        .args(&["-tq", "--max-ratio=2000", "b.zip"])
        .succeeds();
    ts.ucmd()
        .args(&["-tq", "--max-ratio=0", "b.zip"])
        .succeeds();
    // what is small is never refused for its ratio
    ts.ucmd().args(&["-l", "b.zip"]).succeeds();
}

/// An input larger than what stays in memory, and one that is too large.
#[test]
fn an_archive_from_a_pipe() {
    let (at, ts) = at_and_ts!();
    let data: Vec<u8> = (0..12_000_000u32).map(|i| (i % 251) as u8).collect();
    let mut crc = 0xffff_ffffu32;
    for b in &data {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
        }
    }
    let a = archive(&[Member {
        name: b"f",
        method: 0,
        crc: !crc,
        size: data.len() as u32,
        data: &data,
    }]);
    at.mkdir("tmp");
    let run = |args: &[&str]| {
        let mut c = ts.ucmd();
        c.env("TMPDIR", at.plus("tmp")).args(args);
        c.pipe_in(a.clone()).ignore_stdin_write_error().run()
    };
    let r = run(&["-p", "-"]);
    assert!(r.code() == 0 && r.stdout() == &data[..]);
    assert_eq!(run(&["-p", "-", "--max-input=10M"]).code(), 3);
    let left = std::fs::read_dir(at.plus("tmp")).unwrap().count();
    assert_eq!(left, 0, "the stored input stays");
}

/// SIGINT, SIGTERM and SIGHUP: no half of a file.
#[test]
fn a_signal_leaves_nothing_unfinished() {
    let (at, _ts) = at_and_ts!(); // `_ts` holds the directory
    let f = std::fs::File::create(at.plus("big")).unwrap();
    f.set_len(20 << 30).unwrap();
    drop(f);
    let bin = gvnix_test::util::get_tests_binary();
    let st = Command::new(bin)
        .args(["zip", "-q1m", "a.zip", "big"])
        .current_dir(at.plus("."))
        .status()
        .unwrap();
    assert!(st.success());
    for (name, n) in [("-INT", 2), ("-TERM", 15), ("-HUP", 1)] {
        let mut c = Command::new("/bin/sh")
            // no more than this on the disk, whatever happens
            .args(["-c", "ulimit -f 4000000; exec \"$0\" unzip a.zip -d in"])
            .arg(bin)
            .current_dir(at.plus("."))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let t = std::time::Instant::now();
        while !at.plus("in/big").exists() {
            assert!(t.elapsed().as_secs() < 30, "the file was not started");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // the archive says 0664, which is for a complete file
        assert_eq!(at.metadata("in/big").mode() & 0o7777, 0o600);
        kill(name, c.id());
        assert_eq!(c.wait().unwrap().code(), Some(128 + n), "{name}");
        assert!(!at.file_exists("in/big"), "{name}");
    }
    // while the input is still coming
    let mut c = Command::new(bin)
        .args(["unzip", "-l", "-"])
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut pipe = c.stdin.take().unwrap();
    pipe.write_all(b"PK\x03\x04").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    kill("-TERM", c.id());
    assert_eq!(c.wait().unwrap().code(), Some(143));
    drop(pipe);
}

/// Two lists of one archive can be compared: the rows have a key.
#[test]
fn what_changed_between_two_archives() {
    let (at, ts) = at_and_ts!();
    let bin = gvnix_test::util::get_tests_binary();
    let pack = || {
        let st = Command::new(bin)
            .args(["zip", "-q", "x.zip", "a", "b"])
            .current_dir(at.plus("."))
            .status()
            .unwrap();
        assert!(st.success());
    };
    let list = |args: &[&str]| {
        let mut c = ts.ucmd();
        c.env("GVNIX_HOME", at.plus("home")).args(&["-Z1", "x.zip"]);
        c.args(args).succeeds().stdout_str().to_string()
    };
    at.write("a", "1\n");
    at.write("b", "1\n");
    pack();
    assert_eq!(list(&["--snapshot", "before"]), "a\nb\n");
    at.write("b", "longer\n");
    pack();
    let sql = "SELECT change, key, old, new WHERE field = 'size'";
    let got = list(&["--diff", "before", "--sql", sql]);
    assert!(
        got.contains('b') && got.ends_with("\t2\t7\n") && got.lines().count() == 1,
        "{got}"
    );
}

/// Windows takes some names for something else.
#[test]
fn names_of_other_systems_are_plain_here() {
    let (at, ts) = at_and_ts!();
    at.write_bytes("w.zip", include_bytes!("fixtures/zip/windows.zip"));
    ts.ucmd().args(&["-q", "w.zip", "-d", "o"]).run();
    let mut names: Vec<String> = std::fs::read_dir(at.plus("o"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["C:", "COM1.txt", "NUL", "a.", "a:b", "host", "ok"]);
}
