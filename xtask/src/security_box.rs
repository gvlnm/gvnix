//! The inside of `cargo xtask security`: runs the cases in the container.
//!
//! A case with `swap:` is a race that is hit every time. A path can only be raced between two
//! of the command's own look-ups, so the command runs once per system call that takes a path
//! in the test's directories (or lists a directory): it is stopped right before that call,
//! `swap` runs, and it goes on. That covers every moment at which the swap can matter, and no
//! case has to name a system call, so a rewritten applet is raced as well as before.
//! With `restore:` each call is raced a second time, with the swap undone right after it: only
//! that one look-up sees the planted path.

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// More stops than this in one command is a loop, not a race: the case fails.
const MAX_STOPS: usize = 2000;
const WORKERS: usize = 4;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cases {
    /// The applet's name, for the reader.
    #[serde(default)]
    #[allow(dead_code)]
    applet: String,
    /// The image has no such program, and why: only gvnix runs the cases. An error when it
    /// has it after all.
    #[serde(default)]
    gnu_missing: Option<String>,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    /// What goes wrong when the bug is there.
    #[allow(dead_code)]
    about: String,
    /// bash, as root, in the case's empty directory `$W`; `$O` is an empty directory on
    /// another file system.
    setup: String,
    /// Who runs the command: `root` (default), `alice` or `bob`.
    #[serde(default = "root")]
    user: String,
    /// The command; `$W` and `$O` are replaced.
    run: Vec<String>,
    /// Run a copy of the program with this owner and mode (`bob:bob 4755`).
    #[serde(default)]
    program: Option<Program>,
    #[serde(default)]
    stdin: Option<String>,
    /// bash, as root: what an attacker does at each stop.
    #[serde(default)]
    swap: Option<String>,
    #[serde(default)]
    restore: Option<String>,
    /// bash, as root, `$PHASE` = `clean` or `race`: exit 0 when all is well. What it prints
    /// is compared with GNU's in the clean run, as are the command's stderr and status.
    check: String,
    /// The clean run differs from GNU's on purpose: why.
    #[serde(default)]
    gnu_differs: Option<String>,
    /// GNU loses this race too: how, and what ours would need. Both must be seen losing it,
    /// so the line goes when ours is fixed.
    #[serde(default)]
    gnu_loses_too: Option<String>,
    #[serde(default = "timeout")]
    timeout_ms: u64,
    /// The race must reach at least this many stops, for a command that only its timeout ends.
    #[serde(default)]
    min_stops: usize,
    /// Self-check only: this command has the bug, and the harness must find it.
    #[serde(default)]
    buggy: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Program {
    owner: String,
    mode: String,
}

fn root() -> String {
    "root".into()
}

fn timeout() -> u64 {
    20_000
}

fn uid(user: &str) -> Result<u32> {
    Ok(match user {
        "root" => 0,
        "alice" => 1001,
        "bob" => 1002,
        u => bail!("user {u}: root, alice or bob"),
    })
}

/// The program under test on one side.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Gvnix,
    Gnu,
}

struct Ran {
    out: String,
    said: String,
    err: String,
    status: String,
}

/// One worker's directories; the same paths for every run, so outputs compare.
struct Place {
    w: PathBuf,
    o: PathBuf,
    home: PathBuf,
}

pub fn main(applet: &str, only: Option<&str>, show: bool, gnu: bool) -> Result<bool> {
    // never on a host: the cases remove, chown and signal things
    if std::env::var_os("GVNIX_SECURITY_BOX").is_none() || std::process::id() != 1 {
        bail!("__security runs only inside the container of `cargo xtask security`");
    }
    let cases: Cases = serde_norway::from_str(&std::fs::read_to_string("/cases.yaml")?)?;
    let mut ids = HashSet::new();
    for c in &cases.cases {
        if !ids.insert(&c.id) {
            bail!("two cases are called {}", c.id);
        }
        if c.restore.is_some() && c.swap.is_none() {
            bail!("{}: restore without swap", c.id);
        }
    }
    let alone = cases.gnu_missing.is_some();
    if alone && in_image(applet).is_some() {
        bail!("gnu_missing is set, but the image has {applet}");
    }
    let cases: Vec<&Case> = cases
        .cases
        .iter()
        .filter(|c| only.is_none_or(|o| o == c.id))
        .collect();
    if cases.is_empty() {
        bail!("no such case");
    }
    let ok = Command::new("bash")
        .args([
            "-c",
            "useradd -u 1001 -M -s /bin/bash alice && useradd -u 1002 -M -s /bin/bash bob",
        ])
        .status()?;
    if !ok.success() {
        bail!("adding the users failed");
    }
    let next = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    let print = Mutex::new(());
    std::thread::scope(|s| {
        for n in 0..WORKERS {
            let (next, failed, print, cases) = (&next, &failed, &print, &cases);
            s.spawn(move || {
                let at = Place {
                    w: format!("/s/{n}").into(),
                    o: format!("/o/{n}").into(),
                    home: format!("/s/home{n}").into(),
                };
                while let Some(c) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let mut log = String::new();
                    let ok = one(c, applet, &at, show, gnu, alone, &mut log).unwrap_or_else(|e| {
                        log.push_str(&format!("    {e:#}\n"));
                        false
                    });
                    let _p = print.lock();
                    println!("  {} {}", if ok { "ok  " } else { "FAIL" }, c.id);
                    print!("{log}");
                    if !ok {
                        failed.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    let failed = failed.into_inner();
    println!("security {applet}: {} cases, {failed} failed", cases.len());
    Ok(failed == 0)
}

fn one(
    c: &Case,
    applet: &str,
    at: &Place,
    show: bool,
    gnu: bool,
    alone: bool,
    log: &mut String,
) -> Result<bool> {
    let ours = clean(c, applet, Side::Gvnix, at, log)?;
    let mut good = ours.is_some();
    let compare = applet != "self-check" && !alone;
    if compare {
        let theirs = clean(c, applet, Side::Gnu, at, log)?;
        if let (Some(a), Some(b)) = (&ours, &theirs)
            && (&a.out, &a.said, &a.err, &a.status) != (&b.out, &b.said, &b.err, &b.status)
        {
            match &c.gnu_differs {
                Some(why) => log.push_str(&format!("    differs from GNU: {why}\n")),
                None => {
                    good = false;
                    for (what, x, y) in [
                        ("stdout", &a.out, &b.out),
                        ("check", &a.said, &b.said),
                        ("stderr", &a.err, &b.err),
                        ("status", &a.status, &b.status),
                    ] {
                        if x != y {
                            log.push_str(&format!(
                                "    {what}\n      gvnix: {x:?}\n      GNU:   {y:?}\n"
                            ));
                        }
                    }
                }
            }
        } else if theirs.is_some() && ours.is_some() && c.gnu_differs.is_some() {
            good = false;
            log.push_str("    gnu_differs is set, but the clean run is the same\n");
        }
        if theirs.is_none() && c.gnu_differs.is_none() {
            good = false;
            log.push_str("    GNU fails the check: the case is wrong, or say why in gnu_differs\n");
        }
    }
    if c.swap.is_some() {
        let bad = race(c, applet, Side::Gvnix, at, show, log)?;
        let mut theirs = None;
        if (gnu || c.gnu_loses_too.is_some()) && compare {
            let mut l = String::new();
            let n = race(c, applet, Side::Gnu, at, show, &mut l)?;
            if gnu {
                log.push_str(&format!("    for information, GNU ({n} bad):\n{l}"));
            }
            theirs = Some(n);
        }
        match (&c.gnu_loses_too, theirs) {
            (Some(why), Some(n)) if bad > 0 && n > 0 => {
                if !show && !gnu {
                    log.clear();
                }
                log.push_str(&format!("    known: GNU loses this race too: {why}\n"));
            }
            (Some(_), _) => {
                good = false;
                log.push_str("    gnu_loses_too is set, but only one of the two loses the race\n");
            }
            (None, _) => good &= bad == 0,
        }
    }
    if c.buggy {
        // the clean run must be fine when there is a race to find; the race must be found
        if c.swap.is_some() && ours.is_none() {
            log.push_str("    the clean run failed: this case proves nothing about races\n");
            return Ok(false);
        }
        if good {
            log.push_str("    the bug was NOT found\n");
        } else {
            log.clear();
        }
        return Ok(!good);
    }
    Ok(good)
}

/// A run nobody interferes with; `None` when `check` fails.
fn clean(c: &Case, applet: &str, side: Side, at: &Place, log: &mut String) -> Result<Option<Ran>> {
    prepare(c, at)?;
    let mut ran = go(c, applet, side, at, None)?.0;
    let (ok, said) = check(c, at, "clean")?;
    ran.said = said.clone();
    if !ok {
        let who = if side == Side::Gnu { "GNU" } else { "gvnix" };
        log.push_str(&format!(
            "    {who}, clean run: the check fails: {said:?} (status {}, stderr {:?})\n",
            ran.status, ran.err
        ));
        return Ok(None);
    }
    Ok(Some(ran))
}

/// Every stop of the command, with the swap at it. The number of runs that fail the check.
fn race(
    c: &Case,
    applet: &str,
    side: Side,
    at: &Place,
    show: bool,
    log: &mut String,
) -> Result<usize> {
    let (mut bad, mut applied, mut stops) = (0, 0, 0);
    let modes: &[bool] = if c.restore.is_some() {
        &[false, true]
    } else {
        &[false]
    };
    // the reference may look less often; its races are only for comparison
    let least = if matches!(side, Side::Gnu) {
        0
    } else {
        c.min_stops
    };
    for &undo in modes {
        let before = stops;
        for k in 1.. {
            if k > MAX_STOPS {
                bail!("more than {MAX_STOPS} stops: does the command loop?");
            }
            prepare(c, at)?;
            let (ran, stop) = go(c, applet, side, at, Some((k, undo)))?;
            let late = ran.status == "timed out" && c.min_stops == 0;
            let Some(stop) = stop else {
                if late {
                    bail!("timed out before stop {k}, so the rest is not raced (min_stops?)");
                }
                break; // the command ended before a k-th stop: all are done
            };
            if late {
                bad += 1;
                log.push_str(&format!(
                    "    BAD swap at #{k} {}: the command hangs\n",
                    stop.call
                ));
                continue;
            }
            stops += 1;
            applied += usize::from(stop.applied);
            let (ok, said) = check(c, at, "race")?;
            let what = if undo { "during" } else { "before" };
            if !ok {
                bad += 1;
            }
            if show || (!ok && bad <= 5) {
                log.push_str(&format!(
                    "    {} swap {what} #{k} {}{}: status {}, stderr {:?}{}\n",
                    if ok { "ok " } else { "BAD" },
                    stop.call,
                    if stop.applied {
                        ""
                    } else {
                        " (nothing to swap)"
                    },
                    ran.status,
                    ran.err,
                    if ok {
                        String::new()
                    } else {
                        format!("; check: {said:?}")
                    },
                ));
            }
        }
        if stops - before < least {
            bail!(
                "only {} stops of at least {least}: a slow machine?",
                stops - before
            );
        }
    }
    if applied == 0 {
        bail!("the swap never applied ({stops} stops): the case tests nothing");
    }
    log.push_str(&format!(
        "    {stops} runs, swapped in {applied}, {bad} bad\n"
    ));
    Ok(bad)
}

fn script(sh: &str, at: &Place, phase: &str) -> Command {
    let mut b = Command::new("bash");
    b.args(["-c", sh])
        .current_dir(&at.w)
        .stdin(Stdio::null())
        .env("W", &at.w)
        .env("O", &at.o)
        .env("OUT", at.home.join("out"))
        .env("PHASE", phase);
    b
}

fn prepare(c: &Case, at: &Place) -> Result<()> {
    for d in [&at.w, &at.o, &at.home] {
        if d.symlink_metadata().is_ok() {
            std::fs::remove_dir_all(d).with_context(|| format!("clearing {}", d.display()))?;
        }
        std::fs::create_dir(d)?;
    }
    std::os::unix::fs::chown(&at.home, Some(uid(&c.user)?), Some(uid(&c.user)?))?;
    let o = script(&format!("set -e\n{}", c.setup), at, "setup").output()?;
    if !o.status.success() {
        bail!("setup failed: {}", String::from_utf8_lossy(&o.stderr));
    }
    Ok(())
}

fn check(c: &Case, at: &Place, phase: &str) -> Result<(bool, String)> {
    let o = script(&c.check, at, phase).output()?;
    let mut said = String::from_utf8_lossy(&o.stdout).into_owned();
    said.push_str(&String::from_utf8_lossy(&o.stderr));
    Ok((o.status.success(), said))
}

struct Stop {
    call: String,
    applied: bool,
}

/// The image's own program.
fn in_image(name: &str) -> Option<PathBuf> {
    ["/usr/bin", "/usr/sbin", "/bin"]
        .iter()
        .map(|d| Path::new(d).join(name))
        .find(|p| p.exists())
}

fn go(
    c: &Case,
    applet: &str,
    side: Side,
    at: &Place,
    stop: Option<(usize, bool)>,
) -> Result<(Ran, Option<Stop>)> {
    let sub = |s: &str| {
        s.replace("$W", &at.w.display().to_string())
            .replace("$O", &at.o.display().to_string())
    };
    let (name, args) = c.run.split_first().context("run is empty")?;
    // `run` starts with the applet's own name; the self-check's scripts are plain commands
    let mut program = if applet != "self-check" && side == Side::Gvnix {
        PathBuf::from("/gvnix")
    } else {
        in_image(name).with_context(|| format!("{name} is not in the image"))?
    };
    if let Some(p) = &c.program {
        program = special_copy(&program, name, p, side)?;
    }
    let (outf, errf) = (at.home.join("out"), at.home.join("err"));
    let mut cmd = Command::new(&program);
    cmd.arg0(name)
        .args(args.iter().map(|a| sub(a)))
        .current_dir(&at.w)
        .env_clear()
        .env("LC_ALL", "C.UTF-8")
        .env("TZ", "UTC")
        .env("PATH", "/usr/bin:/bin:/usr/sbin")
        .env("HOME", &at.home)
        .env("GVNIX_HOME", at.home.join("gvnix"))
        .env("GVNIX_TEST_TERM_ONLY", "")
        .env("W", &at.w)
        .env("O", &at.o)
        .stdout(std::fs::File::create(&outf)?)
        .stderr(std::fs::File::create(&errf)?);
    match &c.stdin {
        Some(text) => {
            let f = at.home.join("in");
            std::fs::write(&f, text)?;
            cmd.stdin(std::fs::File::open(f)?);
        }
        None => {
            cmd.stdin(Stdio::null());
        }
    }
    let id = uid(&c.user)?;
    if id != 0 {
        cmd.uid(id).gid(id);
    }
    let limit = Duration::from_millis(c.timeout_ms);
    let (status, hit) = match stop {
        None => (untraced(cmd, limit)?, None),
        Some((k, undo)) => traced(cmd, limit, k, undo, c, at)?,
    };
    let read = |p: &Path| -> Result<String> {
        let mut b = Vec::new();
        std::fs::File::open(p)?.take(1 << 20).read_to_end(&mut b)?;
        Ok(String::from_utf8_lossy(&b).into_owned())
    };
    Ok((
        Ran {
            out: read(&outf)?,
            said: String::new(),
            err: read(&errf)?,
            status,
        },
        hit,
    ))
}

/// A copy of `program` with the owner and mode of `p`, named like the applet (a set-user-ID
/// process has no arg0 of ours to trust). Made once: a debug build is hundreds of MB.
fn special_copy(program: &Path, name: &str, p: &Program, side: Side) -> Result<PathBuf> {
    static MADE: Mutex<()> = Mutex::new(());
    let _one = MADE.lock();
    let s = if side == Side::Gvnix { "gvnix" } else { "gnu" };
    let dir = PathBuf::from(format!("/p/{s}-{}-{}", p.owner, p.mode));
    let copy = dir.join(name);
    if !copy.exists() {
        std::fs::create_dir_all(&dir)?;
        std::fs::copy(program, &copy)?;
        let ok = Command::new("bash")
            .args(["-c", "chown \"$1\" \"$3\" && chmod \"$2\" \"$3\"", "-"])
            .args([&p.owner, &p.mode])
            .arg(&copy)
            .status()?;
        if !ok.success() {
            bail!("program: {} {}", p.owner, p.mode);
        }
    }
    Ok(copy)
}

fn untraced(mut cmd: Command, limit: Duration) -> Result<String> {
    use wait_timeout::ChildExt;
    let mut ch = cmd.spawn()?;
    Ok(match ch.wait_timeout(limit)? {
        Some(s) => status_text(s.into_raw()),
        None => {
            ch.kill()?;
            ch.wait()?;
            "timed out".into()
        }
    })
}

fn status_text(raw: i32) -> String {
    if libc::WIFEXITED(raw) {
        libc::WEXITSTATUS(raw).to_string()
    } else {
        format!("signal {}", libc::WTERMSIG(raw))
    }
}

/// `PTRACE_GET_SYSCALL_INFO`'s answer: the same layout on every architecture.
#[repr(C)]
#[derive(Default)]
struct SyscallInfo {
    op: u8,
    _pad: [u8; 3],
    _arch: u32,
    _ip: u64,
    _sp: u64,
    nr: u64,
    args: [u64; 6],
    _rest: [u64; 2],
}
const GET_SYSCALL_INFO: libc::c_uint = 0x420e;
const OP_ENTRY: u8 = 1;
const OP_EXIT: u8 = 2;

fn traced(
    mut cmd: Command,
    limit: Duration,
    k: usize,
    undo: bool,
    c: &Case,
    at: &Place,
) -> Result<(String, Option<Stop>)> {
    let null = std::ptr::null_mut::<libc::c_void>;
    // SAFETY: only async-signal-safe `ptrace` between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            if libc::ptrace(libc::PTRACE_TRACEME, 0, 0, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let pid = cmd.spawn()?.id() as i32;
    let mut st = 0;
    // SAFETY: waiting for and tracing our own child; every pointer is to a live local.
    unsafe {
        if libc::waitpid(pid, &mut st, 0) != pid || !libc::WIFSTOPPED(st) {
            bail!("the command did not stop at its start (wait status {st:#x})");
        }
        let opts = libc::PTRACE_O_TRACESYSGOOD
            | libc::PTRACE_O_TRACECLONE
            | libc::PTRACE_O_TRACEFORK
            | libc::PTRACE_O_TRACEVFORK
            | libc::PTRACE_O_TRACEEXEC
            | libc::PTRACE_O_EXITKILL;
        if libc::ptrace(libc::PTRACE_SETOPTIONS, pid, 0, opts) == -1 {
            bail!("PTRACE_SETOPTIONS: {}", std::io::Error::last_os_error());
        }
        libc::ptrace(libc::PTRACE_SYSCALL, pid, 0, 0);
    }
    // Every thread and child the command has now; the watchdog kills them at the limit.
    let tasks = Mutex::new(HashSet::from([pid]));
    let late = std::sync::atomic::AtomicBool::new(false);
    let (done, waiting) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|s| {
        let (tasks, late) = (&tasks, &late);
        s.spawn(move || {
            while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = waiting.recv_timeout(limit)
            {
                late.store(true, Ordering::Relaxed);
                for t in tasks.lock().expect("tasks").iter() {
                    // SAFETY: a signal to a task of ours that has not been reaped.
                    unsafe { libc::kill(*t, libc::SIGKILL) };
                }
            }
        });
        let r = (|| -> Result<(String, Option<Stop>)> {
            let mut status = String::from("unknown");
            let mut hit: Option<Stop> = None;
            let mut undo_in: Option<i32> = None;
            let mut seen = 0;
            loop {
                let mut st = 0;
                // Only this thread's own children: the other workers trace theirs.
                // SAFETY: as above.
                let t = unsafe { libc::waitpid(-1, &mut st, libc::__WALL | libc::__WNOTHREAD) };
                if t == -1 {
                    let e = std::io::Error::last_os_error();
                    match e.raw_os_error() {
                        Some(libc::EINTR) => continue,
                        Some(libc::ECHILD) => break,
                        _ => bail!("waitpid: {e}"),
                    }
                }
                if !libc::WIFSTOPPED(st) {
                    tasks.lock().expect("tasks").remove(&t);
                    if t == pid {
                        status = status_text(st);
                    }
                    continue;
                }
                let new = tasks.lock().expect("tasks").insert(t);
                let sig = libc::WSTOPSIG(st);
                let mut deliver = 0;
                if sig == libc::SIGTRAP | 0x80 {
                    let mut i = SyscallInfo::default();
                    // SAFETY: `i` is as long as we say.
                    let n = unsafe {
                        libc::ptrace(
                            GET_SYSCALL_INFO as _,
                            t,
                            size_of::<SyscallInfo>(),
                            (&raw mut i).cast::<libc::c_void>(),
                        )
                    };
                    if n > 0 && i.op == OP_ENTRY && hit.is_none() {
                        if let Some(call) = raceable(t, &i) {
                            seen += 1;
                            if seen == k {
                                let swap = c.swap.as_deref().unwrap_or_default();
                                let o = script(swap, at, "race").output()?;
                                hit = Some(Stop {
                                    call,
                                    applied: o.status.success(),
                                });
                                undo_in = undo.then_some(t);
                            }
                        }
                    } else if n > 0 && i.op == OP_EXIT && undo_in == Some(t) {
                        undo_in = None;
                        let sh = c.restore.as_deref().unwrap_or_default();
                        script(sh, at, "race").output()?;
                    }
                } else if sig == libc::SIGTRAP && st >> 16 != 0 {
                    // clone, fork or exec: nothing to deliver
                } else if !(new && sig == libc::SIGSTOP) {
                    deliver = sig;
                }
                // SAFETY: as above; a task that died meanwhile answers ESRCH.
                unsafe { libc::ptrace(libc::PTRACE_SYSCALL, t, null(), deliver as usize) };
            }
            Ok((status, hit))
        })();
        if r.is_err() {
            // leave nothing behind for the next run's waitpid
            for t in tasks.lock().expect("tasks").iter() {
                // SAFETY: as above.
                unsafe { libc::kill(*t, libc::SIGKILL) };
            }
            // SAFETY: as above.
            while unsafe {
                libc::waitpid(-1, std::ptr::null_mut(), libc::__WALL | libc::__WNOTHREAD)
            } > 0
            {}
        }
        drop(done);
        r.map(|(s, h)| {
            let s = if late.load(Ordering::Relaxed) {
                "timed out".into()
            } else {
                s
            };
            (s, h)
        })
    })
}

/// The call's name and paths when a swap right before it could change what it does: it looks
/// up a relative path or one in the test's directories, or lists a directory.
fn raceable(t: i32, i: &SyscallInfo) -> Option<String> {
    static TABLE: std::sync::OnceLock<HashMap<i64, (&'static str, &'static [usize])>> =
        std::sync::OnceLock::new();
    let (name, args) = TABLE.get_or_init(calls).get(&(i.nr as i64))?;
    if args.is_empty() {
        return Some((*name).to_string());
    }
    let paths: Vec<String> = args.iter().filter_map(|&a| path_at(t, i.args[a])).collect();
    paths
        .iter()
        .any(|p| {
            !p.is_empty()
                && (!p.starts_with('/') || p.starts_with("/s/") || p.starts_with("/o/"))
                // the command's own settings are not what is raced
                && !p.starts_with("/s/home")
        })
        .then(|| format!("{name}({})", paths.join(", ")))
}

fn path_at(t: i32, addr: u64) -> Option<String> {
    use std::os::unix::fs::FileExt;
    if addr == 0 {
        return None;
    }
    let mem = std::fs::File::open(format!("/proc/{t}/mem")).ok()?;
    let mut v = Vec::new();
    // up to each page's end: the next page may not be mapped
    while v.len() < libc::PATH_MAX as usize {
        let at = addr + v.len() as u64;
        let mut b = vec![0u8; (4096 - at % 4096) as usize];
        let n = mem.read_at(&mut b, at).ok()?;
        if let Some(z) = b[..n].iter().position(|&c| c == 0) {
            v.extend_from_slice(&b[..z]);
            break;
        }
        if n == 0 {
            return None;
        }
        v.extend_from_slice(&b[..n]);
    }
    Some(String::from_utf8_lossy(&v).into_owned())
}

/// Every system call that looks up a path, with the arguments that are paths; none for the
/// ones that read a directory.
fn calls() -> HashMap<i64, (&'static str, &'static [usize])> {
    macro_rules! table {
        ($($(#[$c:meta])* $n:ident $a:expr;)*) => {{
            let mut m: HashMap<i64, (&'static str, &'static [usize])> = HashMap::new();
            $($(#[$c])* m.insert(
                libc::$n as i64,
                (stringify!($n).trim_start_matches("SYS_"), &$a),
            );)*
            m
        }};
    }
    table! {
        SYS_getdents64 [];
        SYS_openat [1]; SYS_openat2 [1]; SYS_newfstatat [1]; SYS_statx [1];
        SYS_faccessat [1]; SYS_faccessat2 [1]; SYS_readlinkat [1]; SYS_unlinkat [1];
        SYS_renameat [1, 3]; SYS_renameat2 [1, 3]; SYS_linkat [1, 3]; SYS_symlinkat [2];
        SYS_mkdirat [1]; SYS_mknodat [1]; SYS_fchmodat [1]; SYS_fchmodat2 [1];
        SYS_fchownat [1]; SYS_utimensat [1]; SYS_chdir [0]; SYS_truncate [0]; SYS_statfs [0];
        SYS_getxattr [0]; SYS_lgetxattr [0]; SYS_setxattr [0]; SYS_lsetxattr [0];
        SYS_listxattr [0]; SYS_llistxattr [0]; SYS_removexattr [0]; SYS_lremovexattr [0];
        SYS_inotify_add_watch [1]; SYS_execve [0]; SYS_execveat [1]; SYS_chroot [0];
        #[cfg(target_arch = "x86_64")] SYS_getdents [];
        #[cfg(target_arch = "x86_64")] SYS_open [0];
        #[cfg(target_arch = "x86_64")] SYS_creat [0];
        #[cfg(target_arch = "x86_64")] SYS_stat [0];
        #[cfg(target_arch = "x86_64")] SYS_lstat [0];
        #[cfg(target_arch = "x86_64")] SYS_access [0];
        #[cfg(target_arch = "x86_64")] SYS_readlink [0];
        #[cfg(target_arch = "x86_64")] SYS_unlink [0];
        #[cfg(target_arch = "x86_64")] SYS_rmdir [0];
        #[cfg(target_arch = "x86_64")] SYS_rename [0, 1];
        #[cfg(target_arch = "x86_64")] SYS_link [0, 1];
        #[cfg(target_arch = "x86_64")] SYS_symlink [1];
        #[cfg(target_arch = "x86_64")] SYS_mkdir [0];
        #[cfg(target_arch = "x86_64")] SYS_mknod [0];
        #[cfg(target_arch = "x86_64")] SYS_chmod [0];
        #[cfg(target_arch = "x86_64")] SYS_chown [0];
        #[cfg(target_arch = "x86_64")] SYS_lchown [0];
        #[cfg(target_arch = "x86_64")] SYS_utime [0];
        #[cfg(target_arch = "x86_64")] SYS_utimes [0];
        #[cfg(target_arch = "x86_64")] SYS_futimesat [1];
    }
}

/// Sets or prints an extended attribute of the file itself, for `setup` and `check`.
pub fn xattr(v: &[String]) -> Result<()> {
    let c = |i: usize| -> Result<std::ffi::CString> {
        Ok(std::ffi::CString::new(
            v.get(i).context("__xattr FILE NAME [VALUE]")?.as_str(),
        )?)
    };
    let (file, name) = (c(0)?, c(1)?);
    let mut buf = [0u8; 256];
    // SAFETY: NUL-terminated names, and lengths of the buffers they go with.
    let n = unsafe {
        match v.get(2) {
            Some(x) => libc::lsetxattr(file.as_ptr(), name.as_ptr(), x.as_ptr().cast(), x.len(), 0)
                as isize,
            None => libc::lgetxattr(
                file.as_ptr(),
                name.as_ptr(),
                buf.as_mut_ptr().cast(),
                buf.len(),
            ),
        }
    };
    if n < 0 {
        bail!("{}: {}", v[0], std::io::Error::last_os_error());
    }
    if v.len() == 2 {
        println!("{}", String::from_utf8_lossy(&buf[..n as usize]));
    }
    Ok(())
}
