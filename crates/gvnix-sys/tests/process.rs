//! M5.5 processes (docs/03 §8.5): the live source and the `GVNIX_TEST_PROC` fixture source.
#![cfg(any(target_os = "linux", target_os = "android"))]

use gvnix_sys::{ProcRef, Signalled, Want, process_source, process_source_at, signal_number};
use std::path::Path;
use std::process::Command;

#[test]
fn the_snapshot_has_this_process_with_its_fields() {
    let s = process_source().snapshot(Want::ALL).unwrap();
    let me = std::process::id();
    let p = s
        .procs
        .iter()
        .find(|p| p.pid == me)
        .expect("own pid in the snapshot");
    assert_eq!(p.ppid, std::os::unix::process::parent_id());
    assert_eq!(p.uid, unsafe_free_uid());
    assert!(p.rss > 0 && p.vsz >= p.rss, "{p:?}");
    assert!(!p.args.is_empty());
    assert_eq!(p.exe.as_deref(), std::env::current_exe().ok().as_deref());
    assert_eq!(p.cwd.as_deref(), std::env::current_dir().ok().as_deref());
    // started after boot and before now
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i64;
    let start = s.start_ns(p);
    assert!(
        start > s.boot_secs * 1_000_000_000 && start <= now,
        "{start} {now}"
    );
    assert!(s.pcpu(p) >= 0.0 && s.pmem(p) > 0.0);
    // pid order, and Want without Stat fields leaves them out
    assert!(s.procs.windows(2).all(|w| w[0].pid < w[1].pid));
    let cheap = process_source().one(me, Want::default()).unwrap().unwrap();
    assert_eq!((cheap.exe, cheap.cwd), (None, None));
    assert_eq!(process_source().one(u32::MAX - 1, Want::ALL).unwrap(), None);
}

fn unsafe_free_uid() -> u32 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|l| l.split_whitespace().next()?.parse().ok())
        .unwrap()
}

/// Waits until `pid` has finished exec'ing into `comm`. glibc's posix_spawn lets the parent
/// go on once the child gives up the old address space, which comes just before the kernel
/// renames it; under load a snapshot can still show the test thread's name
/// (CI 30846bd: `a_signal_goes_t`).
fn wait_for_exec(pid: u32, comm: &str) {
    let path = format!("/proc/{pid}/comm");
    for _ in 0..500 {
        if std::fs::read_to_string(&path).is_ok_and(|c| c.trim_end() == comm) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("{pid} never became {comm}");
}

#[test]
fn a_signal_goes_through_the_pinned_process_only() {
    let src = process_source();
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    wait_for_exec(child.id(), "sleep");
    let snap = src
        .one(child.id(), Want::default())
        .unwrap()
        .unwrap()
        .reference();
    let h = src.open(child.id(), Want::default()).unwrap().unwrap();
    assert!(h.is(&snap));
    assert!(!h.is(&ProcRef {
        start_ticks: snap.start_ticks + 1,
        ..snap
    }));
    assert_eq!(h.info().comm, "sleep");
    assert_eq!(src.signal(&h, 0).unwrap(), Signalled::Sent);
    assert_eq!(
        src.signal(&h, signal_number("TERM").unwrap()).unwrap(),
        Signalled::Sent
    );
    let st = child.wait().unwrap();
    assert_eq!(std::os::unix::process::ExitStatusExt::signal(&st), Some(15));
    // reaped: the handle still names the dead process, never whatever has the pid now
    assert_eq!(src.signal(&h, 0).unwrap(), Signalled::Gone);
    assert_eq!(src.signal(&h, 9).unwrap(), Signalled::Gone);
}

#[test]
fn handles_to_reaped_processes_are_never_signalled() {
    let src = process_source();
    for _ in 0..300 {
        let mut c = Command::new("true").spawn().unwrap();
        let h = src.open(c.id(), Want::default()).unwrap();
        c.wait().unwrap();
        if let Some(h) = h {
            assert_eq!(src.signal(&h, 15).unwrap(), Signalled::Gone);
        }
    }
}

#[test]
fn signal_names_and_numbers() {
    assert_eq!(signal_number("TERM"), Some(15));
    assert_eq!(signal_number("sigkill"), Some(9));
    assert_eq!(signal_number("SIGHUP"), Some(1));
    assert_eq!(signal_number("0"), Some(0));
    assert_eq!(signal_number("15"), Some(15));
    assert_eq!(signal_number("BOGUS"), None);
    assert_eq!(signal_number("99"), None);
    assert_eq!(gvnix_sys::signal_name(9), Some("KILL"));
}

/// A fixture tree from this process's own files: `<root>/<pid>/{stat,status,cmdline}`,
/// plus a directory that vanished (no `stat`) and the system files.
fn fixture(root: &Path) -> u32 {
    let me = std::process::id();
    let d = root.join(me.to_string());
    std::fs::create_dir_all(&d).unwrap();
    for f in ["stat", "status", "cmdline"] {
        std::fs::copy(format!("/proc/self/{f}"), d.join(f)).unwrap();
    }
    std::os::unix::fs::symlink("/bin/fixture-exe", d.join("exe")).unwrap();
    std::fs::create_dir_all(root.join("4000000")).unwrap(); // vanished: nothing in it
    std::fs::write(root.join("stat"), "cpu 1 2 3 4\nbtime 1700000000\n").unwrap();
    std::fs::write(root.join("uptime"), "1000.00 4000.00\n").unwrap();
    std::fs::write(root.join("meminfo"), "MemTotal:       16384000 kB\n").unwrap();
    me
}

#[test]
fn a_fixture_tree_is_read_and_its_signals_are_logged() {
    let t = tempfile::tempdir().unwrap();
    let me = fixture(t.path());
    let src = process_source_at(t.path());
    let s = src.snapshot(Want::ALL).unwrap();
    assert_eq!(s.procs.len(), 1, "the vanished directory is skipped");
    let p = &s.procs[0];
    assert_eq!(p.pid, me);
    assert_eq!(p.exe.as_deref(), Some(Path::new("/bin/fixture-exe")));
    assert_eq!(p.cwd, None, "no cwd link: not readable");
    assert_eq!(
        (s.ticks, s.boot_secs, s.uptime),
        (100, 1_700_000_000, 1000.0)
    );
    assert_eq!(s.mem_total, 16_384_000 * 1024);
    assert_eq!(
        s.start_ns(p),
        1_700_000_000_000_000_000 + p.start_ticks as i64 * 10_000_000
    );
    let r = p.reference();
    let h = src.open(me, Want::default()).unwrap().unwrap();
    assert!(h.is(&r));
    assert_eq!(src.signal(&h, 15).unwrap(), Signalled::Sent);
    assert!(src.open(4_000_001, Want::default()).unwrap().is_none());
    // the directory goes away after the open: gone, nothing logged
    std::fs::rename(t.path().join(me.to_string()), t.path().join("old")).unwrap();
    assert_eq!(src.signal(&h, 9).unwrap(), Signalled::Gone);
    let log = std::fs::read_to_string(t.path().join("signals")).unwrap();
    assert_eq!(log, format!("{me} {} 15\n", r.start_ticks));
}

/// api-0.105: `Want::LEAN` reads `stat` and `cmdline` only (no `status`, no system files),
/// and a command line keeps a word that is not UTF-8 (it was read as empty before); a
/// `stat` longer than one read is read whole.
#[test]
fn a_lean_read_skips_status_and_the_system_files() {
    use std::os::unix::ffi::OsStrExt;
    let t = tempfile::tempdir().unwrap();
    let me = fixture(t.path());
    let d = t.path().join(me.to_string());
    // the copies keep /proc's mode (0444): replace them
    std::fs::remove_file(d.join("cmdline")).unwrap();
    std::fs::write(d.join("cmdline"), b"prog\0caf\xe9\0\0last\0").unwrap();
    let full = process_source_at(t.path()).snapshot(Want::ALL).unwrap();
    // no status and no system files: a lean read does not need them
    std::fs::remove_file(d.join("status")).unwrap();
    for f in ["stat", "uptime", "meminfo"] {
        std::fs::remove_file(t.path().join(f)).unwrap();
    }
    let s = process_source_at(t.path()).snapshot(Want::LEAN).unwrap();
    assert_eq!(
        (s.boot_secs, s.uptime, s.mem_total, s.pid_max),
        (0, 0.0, 0, 0)
    );
    let (p, f) = (&s.procs[0], &full.procs[0]);
    assert_eq!(
        (p.pid, p.ppid, p.state, &p.comm),
        (f.pid, f.ppid, f.state, &f.comm)
    );
    assert_eq!((p.uid, p.euid, p.gid, p.egid, p.locked), (0, 0, 0, 0, 0));
    let words: Vec<&[u8]> = p.args.iter().map(|a| a.as_bytes()).collect();
    assert_eq!(words, [&b"prog"[..], b"caf\xe9", b"last"]);
    assert_eq!(f.args, p.args, "the full read keeps the same words");
    // without lean, a missing system file is still an error
    assert!(
        process_source_at(t.path())
            .snapshot(Want::default())
            .is_err()
    );
    // a stat file longer than one 4 KiB read (a fixture's padding) is read whole
    let mut long = std::fs::read(d.join("stat")).unwrap();
    let tail = long.split_off(long.len() - 1);
    long.extend(std::iter::repeat_n(b' ', 5000));
    long.extend(tail);
    std::fs::remove_file(d.join("stat")).unwrap();
    std::fs::write(d.join("stat"), &long).unwrap();
    let again = process_source_at(t.path()).snapshot(Want::LEAN).unwrap();
    assert_eq!(again.procs[0].pid, me);
}

/// `reused/<pid>/` (api-0.98, 0.99): the snapshot sees the first process, the pin the one
/// that took its pid, and a signal through that pin reaches the new one, as a pidfd's would.
#[test]
fn a_fixture_pid_reused_before_the_pin_is_gone() {
    let t = tempfile::tempdir().unwrap();
    let me = fixture(t.path());
    let d = t.path().join(me.to_string());
    let r2 = t.path().join("reused").join(me.to_string());
    std::fs::create_dir_all(&r2).unwrap();
    for f in ["status", "cmdline"] {
        std::fs::copy(d.join(f), r2.join(f)).unwrap();
    }
    // the same pid, a later start time (field 22) and another name
    let stat = std::fs::read_to_string(d.join("stat")).unwrap();
    let close = stat.rfind(')').unwrap();
    let mut rest: Vec<String> = stat[close + 2..]
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let start: u64 = rest[19].parse().unwrap();
    rest[19] = (start + 500).to_string();
    std::fs::write(
        r2.join("stat"),
        format!("{me} (other) {}\n", rest.join(" ")),
    )
    .unwrap();

    let src = process_source_at(t.path());
    let s = src.snapshot(Want::default()).unwrap();
    assert_eq!(s.procs.len(), 1, "reused/ is not a process of the snapshot");
    let r = s.procs[0].reference();
    assert_eq!(r.start_ticks, start);
    let h = src.open(me, Want::default()).unwrap().unwrap();
    assert!(!h.is(&r), "the pin names the process that took the pid");
    assert_eq!(h.info().comm, "other");
    assert_eq!(h.info().start_ticks, start + 500);
    assert_eq!(src.signal(&h, 0).unwrap(), Signalled::Sent);
    let log = std::fs::read_to_string(t.path().join("signals")).unwrap();
    assert_eq!(
        log,
        format!("{me} {} 0\n", start + 500),
        "the new process, not the old"
    );
    // the new process exits after the pin (reused/<pid> goes): gone, nothing more logged
    std::fs::rename(&r2, t.path().join("exited")).unwrap();
    assert_eq!(src.signal(&h, 15).unwrap(), Signalled::Gone);
    assert_eq!(
        std::fs::read_to_string(t.path().join("signals")).unwrap(),
        log
    );
    std::fs::rename(t.path().join("exited"), &r2).unwrap();
    // without reused/<pid> the same tree pins and signals the snapshot's process
    std::fs::remove_dir_all(&r2).unwrap();
    let h = src.open(me, Want::default()).unwrap().unwrap();
    assert!(h.is(&r));
    assert_eq!(src.signal(&h, 15).unwrap(), Signalled::Sent);
}

/// api-0.131: `/proc` files and directories, from a fixture and from the system.
#[test]
fn proc_files_read_to_the_end_and_stay_under_proc() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("sys/kernel")).unwrap();
    std::fs::write(d.path().join("meminfo"), "MemTotal: 100 kB\n").unwrap();
    std::fs::write(d.path().join("sys/kernel/hostname"), "fixture\n").unwrap();
    // larger than one page: read to the end, not to the first short read
    let big: String = (0..2000).map(|i| format!("{i:08x}-maps-line\n")).collect();
    std::fs::create_dir_all(d.path().join("7")).unwrap();
    std::fs::write(d.path().join("7/maps"), &big).unwrap();
    let src = gvnix_sys::process_source_at(d.path());
    assert_eq!(
        src.read_file(Path::new("meminfo")).unwrap(),
        b"MemTotal: 100 kB\n"
    );
    assert_eq!(src.read_file(Path::new("7/maps")).unwrap(), big.as_bytes());
    let names: Vec<_> = src.list_dir(Path::new("sys")).unwrap();
    assert_eq!(names, vec![("kernel".into(), true)]);
    assert_eq!(
        src.list_dir(Path::new("")).unwrap().len(),
        3,
        "7, meminfo, sys and nothing else"
    );
    for bad in ["../etc/passwd", "/etc/passwd", "sys/../../x"] {
        let e = src.read_file(Path::new(bad)).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput, "{bad}");
    }
    assert_eq!(
        src.read_file(Path::new("nope")).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    if cfg!(target_os = "linux") {
        let sys = gvnix_sys::process_source();
        let up = String::from_utf8(sys.read_file(Path::new("uptime")).unwrap()).unwrap();
        assert!(up.split_whitespace().count() == 2, "{up}");
        let own = format!("{}/smaps", std::process::id());
        assert!(
            sys.read_file(Path::new(&own)).unwrap().len() > 4096,
            "many pages"
        );
        assert!(
            sys.list_dir(Path::new("sys"))
                .unwrap()
                .iter()
                .any(|(n, d)| n == "kernel" && *d)
        );
    }
}

/// sysctl review round 1: `/proc/sys/dev/cdrom/info` answers the read after a short first read
/// with end-of-file, so a 32-byte probe read gave only `CD-ROM information, Id: cdrom.c`. The
/// whole file must come back as one large read gives it (skipped where the file is absent).
#[cfg(target_os = "linux")]
#[test]
fn a_proc_sys_file_is_read_whole() {
    use std::io::Read;
    let p = std::path::Path::new("/proc/sys/dev/cdrom/info");
    if !p.exists() {
        return;
    }
    let mut want = vec![0u8; 1 << 16];
    let n = std::fs::File::open(p).unwrap().read(&mut want).unwrap();
    want.truncate(n);
    let got = gvnix_sys::process_source()
        .read_file(std::path::Path::new("sys/dev/cdrom/info"))
        .unwrap();
    assert!(got.len() > 32, "{got:?}");
    assert_eq!(got, want);
}
