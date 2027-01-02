//! What happens to the files themselves: modes, times, links, signals, and the exchange with
//! the original program in both directions. The texts and statuses are in the golden suites.
#![cfg(unix)]

use gvnix_test::at_and_ts;
use std::os::unix::fs::{MetadataExt, symlink};
use std::process::{Command, Stdio};

/// Bytes that do not pack to nothing and not to more.
fn sample(n: usize) -> Vec<u8> {
    let mut x = 0x2545_f491_4f6c_dd1du64;
    (0..n)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            if i % 3 == 0 {
                b'a' + (x % 7) as u8
            } else {
                b'.'
            }
        })
        .collect()
}

/// The original, when this machine has it.
fn original() -> Option<&'static str> {
    let out = Command::new("/usr/bin/zstd")
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = [out.stdout, out.stderr].concat();
    String::from_utf8_lossy(&text)
        .contains("Zstandard CLI")
        .then_some("/usr/bin/zstd")
}

fn set_times(path: &std::path::Path, secs: u64) {
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_times(std::fs::FileTimes::new().set_accessed(t).set_modified(t))
        .unwrap();
}

#[test]
fn mode_and_times_go_over_and_come_back() {
    let (at, ts) = at_and_ts!();
    at.write("a", "hello\n");
    at.set_mode("a", 0o640);
    set_times(&at.plus("a"), 1_500_000_000);
    ts.ucmd().args(&["-q", "--rm", "a"]).succeeds().no_output();
    assert!(!at.file_exists("a"));
    let m = at.metadata("a.zst");
    assert_eq!((m.mode() & 0o7777, m.mtime()), (0o640, 1_500_000_000));
    ts.ucmd()
        .args(&["-q", "--rm", "-d", "a.zst"])
        .succeeds()
        .no_output();
    assert!(!at.file_exists("a.zst"));
    let m = at.metadata("a");
    assert_eq!((m.mode() & 0o7777, m.mtime()), (0o640, 1_500_000_000));
    assert_eq!(at.read("a"), "hello\n");
}

#[test]
fn a_read_only_file_is_packed_and_stays_read_only() {
    let (at, ts) = at_and_ts!();
    at.write("a", "hello\n");
    at.set_mode("a", 0o444);
    ts.ucmd().args(&["-q", "--rm", "a"]).succeeds();
    assert_eq!(at.metadata("a.zst").mode() & 0o7777, 0o444);
}

/// The new file never has such a bit.
#[test]
fn set_id_bits_do_not_go_over() {
    let (at, ts) = at_and_ts!();
    at.write("a", "hello\n");
    at.set_mode("a", 0o4755);
    ts.ucmd().args(&["-q", "a"]).succeeds();
    assert_eq!(at.metadata("a.zst").mode() & 0o7777, 0o755);
}

#[test]
fn a_link_at_the_output_is_never_written_through() {
    let (at, ts) = at_and_ts!();
    at.write("a", "hello\n");
    at.write("victim", "mine\n");
    symlink("victim", at.plus("a.zst")).unwrap();
    ts.ucmd().args(&["-q", "--rm", "a"]).fails_with_code(1);
    assert!(at.file_exists("a"));
    ts.ucmd().args(&["-q", "--rm", "-f", "a"]).succeeds();
    assert_eq!(at.read("victim"), "mine\n");
    assert!(at.symlink_metadata("a.zst").is_file());
}

#[test]
fn force_follows_a_link_and_removes_the_link_alone() {
    let (at, ts) = at_and_ts!();
    at.write("a", "hello\n");
    symlink("a", at.plus("l")).unwrap();
    ts.ucmd().args(&["-q", "--rm", "-f", "l"]).succeeds();
    assert!(std::fs::symlink_metadata(at.plus("l")).is_err());
    assert_eq!(at.read("a"), "hello\n");
    ts.ucmd()
        .args(&["-dc", "l.zst"])
        .succeeds()
        .stdout_is("hello\n");
}

#[test]
fn a_damaged_file_leaves_no_output_and_keeps_the_source() {
    let (at, ts) = at_and_ts!();
    at.write_bytes("a", &sample(300_000));
    ts.ucmd().args(&["-q", "--rm", "a"]).succeeds();
    let whole = at.read_bytes("a.zst");
    for cut in [1, 5, 9, 100, whole.len() / 2, whole.len() - 1] {
        at.write_bytes("a.zst", &whole[..cut]);
        ts.ucmd()
            .args(&["-q", "--rm", "-d", "a.zst"])
            .fails_with_code(1);
        assert!(!at.file_exists("a"), "{cut}");
        assert!(at.file_exists("a.zst"), "{cut}");
    }
    // a whole first member, a damaged second one
    at.write_bytes("a.zst", &[&whole[..], &whole[..1000]].concat());
    ts.ucmd()
        .args(&["-q", "--rm", "-d", "a.zst"])
        .fails_with_code(1);
    assert!(!at.file_exists("a") && at.file_exists("a.zst"));
}

#[test]
fn a_directory_that_cannot_be_written_changes_nothing() {
    let (at, ts) = at_and_ts!();
    at.mkdir("d");
    at.write("d/a", "hello\n");
    at.set_mode("d", 0o500);
    if std::fs::write(at.plus("d/probe"), b"").is_ok() {
        return; // root: every directory can be written
    }
    ts.ucmd()
        .args(&["-q", "--rm", "d/a"])
        .fails_with_code(1)
        .stderr_is("zstd: d/a.zst: Permission denied\n");
    assert_eq!(at.read("d/a"), "hello\n");
    at.set_mode("d", 0o700);
}

/// SIGINT, SIGTERM and SIGHUP while the output is written: it is removed, the source stays.
#[test]
fn a_signal_leaves_nothing_behind() {
    let (at, _ts) = at_and_ts!(); // `_ts` holds the directory
    // endless enough: a sparse file that takes minutes to pack
    let big = std::fs::File::create(at.plus("big")).unwrap();
    big.set_len(200 << 30).unwrap();
    for (name, n, threads) in [("-INT", 2, "-T1"), ("-TERM", 15, "-T2"), ("-HUP", 1, "-T1")] {
        let mut c = Command::new(gvnix_test::util::get_tests_binary())
            .args(["zstd", "-9", threads, "big"])
            .current_dir(at.plus("."))
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let t = std::time::Instant::now();
        while !at.file_exists("big.zst") {
            assert!(t.elapsed().as_secs() < 30, "no output was started");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let pid = c.id().to_string();
        assert!(
            Command::new("/bin/kill")
                .args([name, &pid])
                .status()
                .unwrap()
                .success()
        );
        let st = c.wait().unwrap();
        assert_eq!(st.code(), Some(128 + n), "{name}");
        assert!(
            !at.file_exists("big.zst") && at.file_exists("big"),
            "{name}"
        );
    }
}

#[test]
fn ours_is_unpacked_by_the_original() {
    let Some(zstd) = original() else { return };
    let (at, ts) = at_and_ts!();
    for n in [0, 1, 70_000, 1_000_000] {
        let data = sample(n);
        for level in ["-1", "-3", "-19", "-T2"] {
            at.write_bytes("a", &data);
            ts.ucmd().args(&[level, "-q", "--rm", "a"]).succeeds();
            let st = Command::new(zstd)
                .args(["-q", "--rm", "-d", "a.zst"])
                .current_dir(at.plus("."))
                .status()
                .unwrap();
            assert!(st.success(), "{n} {level}");
            assert!(at.read_bytes("a") == data, "{n} {level}");
        }
    }
}

#[test]
fn the_original_s_is_unpacked_by_ours() {
    let Some(zstd) = original() else { return };
    let (at, ts) = at_and_ts!();
    for n in [0, 1, 70_000, 1_000_000] {
        let data = sample(n);
        for level in ["-1", "-3", "-19", "-T2"] {
            at.write_bytes("a", &data);
            let st = Command::new(zstd)
                .args([level, "-q", "--rm", "a"])
                .current_dir(at.plus("."))
                .status()
                .unwrap();
            assert!(st.success());
            ts.ucmd()
                .args(&["-q", "--rm", "-d", "a.zst"])
                .succeeds()
                .no_output();
            assert!(at.read_bytes("a") == data, "{n} {level}");
        }
    }
}

/// Nobody typed a wish to lose them.
#[test]
fn the_sources_stay() {
    let (at, ts) = at_and_ts!();
    at.write("a", "hello\n");
    ts.ucmd().args(&["-q", "a"]).succeeds().no_output();
    at.write("b", "old\n");
    ts.ucmd().args(&["-q", "a", "-o", "b"]).fails_with_code(1);
    assert_eq!(at.read("b"), "old\n");
    ts.ucmd().args(&["-qf", "a", "-o", "b"]).succeeds();
    ts.ucmd().args(&["-q", "--rm", "-c", "a"]).succeeds();
    // several into one: that loses their names, so they stay
    ts.ucmd()
        .args(&["-qf", "--rm", "a", "b", "-o", "c"])
        .succeeds();
    assert!(at.file_exists("a") && at.file_exists("a.zst") && at.file_exists("b"));
}

/// The mode of an output that has no one source is the usual one.
#[test]
fn an_output_of_standard_input_has_the_usual_mode() {
    let (at, ts) = at_and_ts!();
    at.write("plain", "");
    ts.ucmd()
        .args(&["-q", "-o", "a.zst"])
        .pipe_in("hello\n")
        .succeeds();
    assert_eq!(at.metadata("a.zst").mode(), at.metadata("plain").mode());
}

/// A pipe is written to, and is still there after an error.
#[test]
fn a_pipe_as_the_output_stays() {
    let (at, ts) = at_and_ts!();
    at.write("a.zst", "plain text");
    at.mkfifo("p");
    let p = at.plus("p");
    let reader = std::thread::spawn(move || std::fs::read(p).unwrap());
    at.write("b", "hello\n");
    ts.ucmd().args(&["-qf", "b", "-o", "p"]).succeeds();
    let got = reader.join().unwrap();
    assert_eq!(&got[..4], [0x28, 0xb5, 0x2f, 0xfd]);
    ts.ucmd()
        .args(&["-qf", "-d", "a.zst", "-o", "p"])
        .fails_with_code(1);
    assert!(!at.is_symlink("p") && std::fs::symlink_metadata(at.plus("p")).is_ok());
}
