//! A signal leaves nothing behind (0.1.7 review, item 2; job 95). A long external sort
//! is interrupted at a terminal more often than it is finished by its caller, and the
//! core takes the signal's default action (crates/gvnix-sys/src/children.rs:155) without
//! running any `Drop`: what the sort held in `TMPDIR` is left there unless it was already
//! unnamed. 0.1.7 kept its runs by name, so `sort -n -S 100k big.txt & kill -INT $!`
//! left 1143 files behind, and `kill -TERM` 2354; a `SIGKILL` (or the OOM killer)
//! leaves everything too. A run that is unlinked as soon as it is created leaves
//! nothing: the kernel removes the file when the last descriptor closes, and the process
//! dying closes them all.
//!
//! Each case starts the multi-call binary on a generated input of ~4 million numbers in
//! its own `TMPDIR`, waits until one of the process's own descriptors points into that
//! directory — which is how a run is found now that nothing in it is named, and it is
//! also how a run that waits as a name is found while it is being written — then sends
//! one signal and checks the exit status and the empty `TMPDIR`. Only the pid the test
//! started is ever signalled. `/proc/<pid>/fd` is Linux, so this file is Linux-only.

// `/proc/<pid>/fd`, `/bin/kill`, and the signal numbers below: Linux.
#![cfg(target_os = "linux")]

use gvnix_test::util::get_tests_binary;
use std::collections::BTreeSet;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The lines of input: 4 million values, unsorted, ~45 MB. With `-S 100k` that is
/// hundreds of runs, so a signal arrives with runs waiting.
const LINES: usize = 4_000_000;

/// `kill(2)`'s numbers, as `ExitStatusExt::signal()` reports them back.
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
const SIGKILL: i32 = 9;

/// How long to wait for the sort to open its first run. Generous: a slow machine must
/// not fail the case, and the wait ends as soon as the descriptor appears.
const WAIT_FOR_RUN: Duration = Duration::from_secs(120);

/// A test's root and its two directories: `tmp` is the child's `TMPDIR` and must end
/// empty; the input lives elsewhere, so an empty `TMPDIR` says the sort made no run stay.
/// The root, and with it both directories, is removed when the test ends — the same
/// discipline as `fd_limit`'s scratch, so no run of this suite leaves anything there.
struct Scratch {
    root: PathBuf,
    tmp: PathBuf,
    input: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Scratch {
        let root =
            std::env::temp_dir().join(format!("gvnix-sort-signal-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let tmp = root.join("tmp");
        let input = root.join("in");
        std::fs::create_dir_all(&tmp).expect("create the TMPDIR");
        std::fs::create_dir_all(&input).expect("create the input directory");
        let mut s = Scratch { root, tmp, input };
        s.write_input();
        s
    }

    /// 4 million numbers in a multiplicative order: unsorted, so every line of every run
    /// has to be compared, and plain ASCII, so `-n` answers are exact.
    fn write_input(&mut self) {
        let mut v: Vec<u8> = Vec::with_capacity(LINES * 12);
        let mut x: u64 = 0x2545_F491_4F6C_DD1D;
        let mut digits = [0u8; 10];
        for _ in 0..LINES {
            x = x
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407)
                >> 32; // 32 bits: at most 10 digits
            let mut d = 0;
            let mut y = x;
            loop {
                digits[d] = b'0' + (y % 10) as u8;
                d += 1;
                y /= 10;
                if y == 0 {
                    break;
                }
            }
            while d > 0 {
                d -= 1;
                v.push(digits[d]);
            }
            v.push(b'\n');
        }
        std::fs::write(self.input.join("big.txt"), &v).expect("write the input");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // the root, not its two directories: what the test made must go as a whole, so
        // TMPDIR ends exactly as it started.
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// What is in `dir` now, by name.
fn names(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .expect("read the temporary directory")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect()
}

/// The names the child's open descriptors point at under `dir`.
fn open_under(pid: u32, dir: &Path) -> Vec<String> {
    let mut v = Vec::new();
    let fd = format!("/proc/{pid}/fd");
    if let Ok(rd) = std::fs::read_dir(&fd) {
        for e in rd.flatten() {
            if let Ok(t) = std::fs::read_link(e.path())
                && t.starts_with(dir)
            {
                v.push(t.to_string_lossy().into_owned());
            }
        }
    }
    v
}

/// Sends one signal to this pid — only to this pid, never to a pattern.
fn signal(pid: u32, name: &str) {
    let ok = Command::new("/bin/kill")
        .arg(format!("-{name}"))
        .arg(pid.to_string())
        .status()
        .expect("run /bin/kill");
    assert!(ok.success(), "kill -{name} {pid}: {ok}");
}

/// `-n -S 100k` in its own `TMPDIR`, killed by `sig` (`-INT`, `-TERM`, `-KILL`) once it
/// has a run open: it dies of the signal (the shell would report 128 + `sig`), and its
/// `TMPDIR` is empty.
fn killed_by(sig: &str, number: i32) {
    let s = Scratch::new(&sig.to_lowercase());
    let input = s.input.join("big.txt");

    let mut child = Command::new(get_tests_binary())
        .args(["sort", "-n", "-S", "100k"])
        .arg(&input)
        // the runs go to `TMPDIR`, as they do for a user who sets it
        .env("TMPDIR", &s.tmp)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        // the sorted output goes nowhere: what is left in TMPDIR is the question
        .stdout(Stdio::from(
            std::fs::File::create(s.input.join("out.txt")).expect("open a sink for the output"),
        ))
        .spawn()
        .expect("start gvnix sort");

    // wait for the first run: a descriptor of the child pointing into the temporary
    // directory. Not the directory itself — an unnamed run has no entry to find.
    let start = Instant::now();
    let seen = loop {
        let v = open_under(child.id(), &s.tmp);
        if !v.is_empty() {
            break v;
        }
        match child.try_wait().expect("try_wait") {
            Some(st) => panic!(
                "the sort ended (status {:?}, signal {:?}) before any run was open",
                st.code(),
                st.signal()
            ),
            None => std::thread::sleep(Duration::from_millis(1)),
        }
        if start.elapsed() > WAIT_FOR_RUN {
            panic!("no run of the sort was open within {WAIT_FOR_RUN:?}");
        }
    };
    signal(child.id(), sig);

    let st = child.wait().expect("wait for the sort");
    assert_eq!(
        (st.code(), st.signal()),
        (None, Some(number)),
        "the sort did not die of {sig} (the shell would report {}): it opened {seen:?}",
        128 + number
    );

    // and nothing of it is left in the temporary directory
    let left = names(&s.tmp);
    assert!(
        left.is_empty(),
        "{sig} left {} file(s) in TMPDIR: {:?}",
        left.len(),
        left.iter().take(12).collect::<Vec<_>>()
    );
}

/// A Ctrl-C at a terminal is the common cancel of a long sort.
#[test]
fn sigint_leaves_no_run_behind() {
    killed_by("INT", SIGINT);
}

#[test]
fn sigterm_leaves_no_run_behind() {
    killed_by("TERM", SIGTERM);
}

/// Not every cancel runs a handler: a `SIGKILL` and the OOM killer leave only what the
/// kernel closes with the process.
#[test]
fn sigkill_leaves_no_run_behind() {
    killed_by("KILL", SIGKILL);
}
