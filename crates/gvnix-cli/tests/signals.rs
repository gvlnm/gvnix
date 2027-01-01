//! api-0.85: a signal that ends gvnix reaches the external commands it started, the
//! runner's external stages and those an applet starts (`env CMD`), so none of them
//! outlives it. GNU `env` replaces itself with the command, so a signal sent to it is the
//! command's; gvnix runs the command as a child and must forward it.
//!
//! Each case sends the signal to the gvnix process alone, as `timeout`, a supervisor or
//! `kill PID` would (a terminal's Ctrl-C reaches the whole process group by itself), and
//! then reads gvnix's stdout to the end (a command still running may hold that pipe open)
//! and checks the case's process group: once gvnix is reaped, any process left in it is a
//! command that outlived gvnix (one whose output went into a pipe inside gvnix holds nothing
//! of the test's).
#![cfg(unix)]

use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

/// The forms an external command takes: inside an applet (`env`) directly and in a
/// pipeline, and as a pipeline's own external stage.
const FORMS: &[&[&str]] = &[
    &["env", "-i", "/bin/sleep", "30"],
    &["run", "env -i /bin/sleep 30"],
    &["run", "env -i /bin/sleep 30 | cat"],
    &["run", "env -i /bin/sleep 30 | env -i /bin/sleep 30"],
    &["run", "/bin/sleep 30 | cat"],
];

/// Waits until every `/bin/sleep` of the case runs (as a pipeline's own stage it is gvnix's
/// `sleep`, a thread): a disk that is being flushed (the tests
/// of `sync` may run beside these) can hold up the start of a program for seconds, and a
/// signal before that tests nothing. After 20 s the case goes on and is judged as it is.
#[cfg(target_os = "linux")]
fn wait_until_started(args: &[&str], pgid: libc::pid_t) {
    let want = args.join(" ").matches("env -i /bin/sleep").count();
    let end = Instant::now() + Duration::from_secs(20);
    // `/proc/PID/stat`: pid (comm) state ppid pgrp …
    let is_sleep = |e: std::fs::DirEntry| {
        let stat = std::fs::read_to_string(e.path().join("stat")).ok()?;
        let (head, rest) = stat.rsplit_once(") ")?;
        let group = rest.split(' ').nth(2)?.parse::<libc::pid_t>().ok()?;
        (head.ends_with("(sleep") && group == pgid).then_some(())
    };
    while Instant::now() < end {
        let n = std::fs::read_dir("/proc")
            .map(|d| d.filter_map(|e| is_sleep(e.ok()?)).count())
            .unwrap_or(0);
        let own = || {
            std::fs::read_dir(format!("/proc/{pgid}/task")).is_ok_and(|d| {
                d.flatten().any(|t| {
                    std::fs::read_to_string(t.path().join("comm")).is_ok_and(|c| c == "u sleep\n")
                })
            })
        };
        if (want > 0 && n >= want) || (want == 0 && own()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
#[cfg(not(target_os = "linux"))]
fn wait_until_started(_: &[&str], _: libc::pid_t) {}

/// Runs `gvnix ARGS`, sends `sig` 300 ms after its commands have started, and returns (how gvnix ended, ms until its
/// stdout closed, whether a process of the case was still alive 200 ms after that).
/// Whatever the case leaves behind is killed with its process group.
fn signalled(args: &[&str], sig: libc::c_int) -> (std::process::ExitStatus, u128, bool) {
    let mut child = Command::new(GVNIX)
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    let mut out = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
    });
    wait_until_started(args, child.id() as libc::pid_t);
    std::thread::sleep(Duration::from_millis(300));
    let t0 = Instant::now();
    // SAFETY: a signal to the child this test started.
    unsafe { libc::kill(child.id() as libc::pid_t, sig) };
    let st = child.wait().unwrap();
    let end = t0 + Duration::from_secs(10);
    while !reader.is_finished() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    let ms = t0.elapsed().as_millis();
    let pgid = child.id() as libc::pid_t;
    // a command being killed may take a moment to go
    let gone_by = Instant::now() + Duration::from_millis(200);
    // SAFETY: signal 0 to the group this test created only asks whether a member lives.
    let mut left = unsafe { libc::killpg(pgid, 0) } == 0;
    while left && Instant::now() < gone_by {
        std::thread::sleep(Duration::from_millis(5));
        // SAFETY: as above.
        left = unsafe { libc::killpg(pgid, 0) } == 0;
    }
    // SAFETY: the group this test created for the case.
    unsafe { libc::killpg(pgid, libc::SIGKILL) };
    let _ = reader.join();
    (st, ms, left)
}

fn check(sig: libc::c_int, want: impl Fn(&std::process::ExitStatus) -> bool) {
    let mut bad = Vec::new();
    for f in FORMS {
        let (st, ms, left) = signalled(f, sig);
        if ms > 1500 || left || !want(&st) {
            bad.push(format!(
                "gvnix {f:?}: {st:?}, output open for {ms} ms, a process left: {left}"
            ));
        }
    }
    assert!(bad.is_empty(), "signal {sig}:\n{}", bad.join("\n"));
}

/// SIGINT: a pipeline is cancelled (130); a single stage ends by the signal, as GNU `env`
/// does when the command it became is interrupted.
#[test]
fn sigint_reaches_every_external_command() {
    check(libc::SIGINT, |st| {
        st.code() == Some(130) || st.signal() == Some(libc::SIGINT)
    });
}

/// SIGTERM and SIGHUP end gvnix by the signal, as before, and its commands with it.
#[test]
fn sigterm_reaches_every_external_command() {
    check(libc::SIGTERM, |st| st.signal() == Some(libc::SIGTERM));
}

#[test]
fn sighup_reaches_every_external_command() {
    check(libc::SIGHUP, |st| st.signal() == Some(libc::SIGHUP));
}

/// Each stage's thread is named `u <applet>` (owner, 2026-12-02), so `ps -L` and
/// `/proc/<pid>/task/*/comm` tell a gvnix stage from the system's command of the same name.
#[cfg(target_os = "linux")]
#[test]
fn stage_threads_are_named_gvnix_applet() {
    let mut child = std::process::Command::new(GVNIX)
        .args(["run", "seq 1 1000000000 | grep 7 | sort"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let task = format!("/proc/{}/task", child.id());
    let want = ["u seq", "u grep", "u sort"];
    let mut names = Vec::new();
    // up to 20 s: see `wait_until_started`
    for _ in 0..1000 {
        names = std::fs::read_dir(&task)
            .map(|rd| {
                rd.filter_map(|e| std::fs::read_to_string(e.ok()?.path().join("comm")).ok())
                    .map(|s| s.trim_end().to_string())
                    .collect()
            })
            .unwrap_or_default();
        if want.iter().all(|w| names.iter().any(|n| n == w)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
    for w in want {
        assert!(names.iter().any(|n| n == w), "{w} not among {names:?}");
    }
}

/// `gvnix sh` started with SIGINT ignored (a `&` job of a non-interactive bash) keeps it
/// ignored, as POSIX and bash do; started normally, SIGINT ends it. Before 2026-12-03 the
/// first case depended on timing: ignored until the forwarding handler was installed,
/// handled after.
#[test]
fn sh_keeps_a_sigint_ignored_on_entry() {
    let start = |ignore: bool| {
        let mut c = Command::new(GVNIX);
        c.args(["sh", "-c", "while :; do seq 1 3 | cat > /dev/null; done"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // SAFETY: setsid and signal are async-signal-safe; nothing else runs in the child.
        unsafe {
            c.pre_exec(move || {
                libc::setsid();
                if ignore {
                    libc::signal(libc::SIGINT, libc::SIG_IGN);
                }
                Ok(())
            });
        }
        c.spawn().unwrap()
    };
    for ignore in [true, false] {
        let mut child = start(ignore);
        let pid = child.id() as libc::pid_t;
        std::thread::sleep(Duration::from_millis(300));
        // SAFETY: kill(2) on our own child.
        unsafe { libc::kill(pid, libc::SIGINT) };
        let t = Instant::now();
        let mut ended = None;
        while t.elapsed() < Duration::from_secs(2) {
            if let Some(s) = child.try_wait().unwrap() {
                ended = Some(s);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: kill(2) on our own child's process group (it called setsid).
        unsafe { libc::kill(-pid, libc::SIGKILL) };
        let _ = child.wait();
        if ignore {
            assert!(
                ended.is_none(),
                "SIGINT ignored on entry must stay ignored: {ended:?}"
            );
        } else {
            let s = ended.expect("SIGINT must end a shell that did not ignore it");
            assert_eq!(s.signal(), Some(libc::SIGINT), "{s:?}");
        }
    }
}

/// A TERM or HUP sent to a script while it waits for a command ends the script there, as
/// bash: no later command runs, the status is 128 + N, and the command it was running does
/// not outlive it. Before 2026-12-06 the shell spent ~300 ms forwarding the signal in rounds
/// while the script went on: `/bin/sleep 2; echo a1; …` printed every later line and ended 0
/// (the brush audit, docs/07 B8).
#[test]
fn sh_stops_the_script_at_a_term_or_hup() {
    for sig in [libc::SIGTERM, libc::SIGHUP] {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("ran");
        let script = format!(
            "/bin/sleep 3; echo a1; /bin/sleep 1; echo a2; for i in 1 2 3; do /bin/sleep 0.2; echo l$i; done; : > '{}'",
            marker.display()
        );
        let mut child = Command::new(GVNIX)
            .args(["sh", "-c", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id() as libc::pid_t;
        // the first /bin/sleep is running
        let t = Instant::now();
        let mut kid = None;
        while kid.is_none() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
            kid = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children"))
                .ok()
                .and_then(|s| {
                    s.split_whitespace()
                        .next()
                        .and_then(|p| p.parse::<i32>().ok())
                });
        }
        let kid = kid.expect("the script's first command started");
        // SAFETY: kill(2) on our own child.
        unsafe { libc::kill(pid, sig) };
        let status = child.wait().unwrap();
        let mut out = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(
            status.signal(),
            Some(sig),
            "ended by the signal: {status:?}"
        );
        assert_eq!(out, "", "no later command ran");
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!marker.exists(), "the script did not go on");
        // SAFETY: kill(2) with signal 0 only checks that the process exists.
        let alive = unsafe { libc::kill(kid, 0) } == 0
            && std::fs::read_to_string(format!("/proc/{kid}/stat"))
                .map(|s| {
                    !s.rsplit(')')
                        .next()
                        .unwrap_or("")
                        .trim_start()
                        .starts_with('Z')
                })
                .unwrap_or(false);
        assert!(!alive, "the running command {kid} was ended too");
    }
}
