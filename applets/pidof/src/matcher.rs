//! Which process a `PROGRAM` operand names.
//!
//! This is killall5's `pidof()` (killall5.c:726-879) plus the state filter of its `readproc`
//! (killall5.c:596-607), over the records `gvnix-sys` read from `/proc` instead of the `PROC`
//! struct killall5 builds there. The names carry across: `prog` is the operand, `s` its last
//! component, `statname` is the name in the third field of `/proc/<pid>/stat` (here
//! [`ProcInfo::comm`]), `argv0`/`argv1` are the first two words of `/proc/<pid>/cmdline` (here
//! [`ProcInfo::args`]), and `pathname` is `/proc/<pid>/exe` (here [`ProcInfo::exe`]).
//!
//! Three of killall5's parts are left out, each with its reason here rather than in a comment:
//!
//! - The NFS round (killall5.c:777-787) is unreachable in 3.08: it is guarded by the local
//!   `int nfs = 0` at killall5.c:732, which nothing ever assigns. `-n` sets `PIDOF_NETFS`,
//!   which only calls `init_nfs()` (killall5.c:1025-1026) to fill `p->nfs` for that dead loop.
//! - `pid_read`, the libproc call that a root run's `-c` uses; gvnix refuses `-c`
//!   ([`crate::args::parse`], docs/applets/pidof.md §3).
//! - The `kernel` flag (killall5.c:592-593, `startcode == 0 && endcode == 0`) is set and never
//!   read by `pidof`, so it filters nothing.

use std::ffi::OsStr;

use gvnix_applet_api::ProcInfo;

/// killall5.c:56 `#define STATNAMELEN 15`, the size of the `statname` buffer and the length
/// the `-x` comparison uses. The kernel already cut the name in `/proc/<pid>/stat` to 15
/// bytes, which is why a long program name is only ever found through the command line.
pub const STATNAMELEN: usize = 15;

/// What the run accepts. `-s`, `-d` and `-o` act on the list the search returns, not on the
/// test itself, so they are not here.
#[derive(Clone, Copy, Debug, Default)]
pub struct Env {
    /// `-x` (`scripts_too`).
    pub scripts: bool,
    /// `-z`: keep zombies. killall5 drops them while reading `/proc`, so without it they are in
    /// none of its lists — neither `-x`'s nor `-o`'s.
    pub zombies: bool,
    /// `getuid() == 0` (killall5.c:736): a root run never name-matches a process whose
    /// executable it cannot see, which is how kernel threads stay out of a path search.
    pub root: bool,
}

/// One operand, with what `realpath` made of it.
#[derive(Clone, Copy, Debug)]
pub struct Query<'a> {
    /// the operand, byte for byte as the command line had it.
    pub prog: &'a [u8],
    /// killall5's `real_path`, when the operand started with `/` and `realpath` succeeded
    /// (killall5.c:743-746). [`crate::run`] gets it from [`gvnix_applet_api::AuthFs::canonicalize`].
    pub real: Option<&'a [u8]>,
}

/// Whether the operand names a program by its path: from `/`, or on Windows with any separator.
pub fn is_path(prog: &[u8]) -> bool {
    prog.first() == Some(&b'/')
        || crate::platform::WINDOWS_NAMES && prog.iter().any(|c| matches!(c, b'/' | b'\\'))
}

/// The last component, as killall5's `strrchr(prog, '/') + 1` and its `basename` give it.
pub fn basename(b: &[u8]) -> &[u8] {
    match b.iter().rposition(|c| *c == b'/') {
        Some(i) => &b[i + 1..],
        None => b,
    }
}

/// A command-line word, or `None` for the two cases killall5's `readarg` leaves `argv0`/`argv1`
/// as `NULL` for: no `/proc/<pid>/cmdline` (a kernel thread, a zombie), and an empty one.
fn arg(p: &ProcInfo, i: usize) -> Option<&[u8]> {
    p.args
        .get(i)
        .map(|a| OsStr::as_encoded_bytes(a.as_os_str()))
}

fn argv0base(p: &ProcInfo) -> Option<&[u8]> {
    // readproc.c:624-627 only sets the basename of a first word that is not empty.
    arg(p, 0).filter(|a| !a.is_empty()).map(basename)
}

/// killall5's `argv1`, which is *not* `argv[1]`: `readproc` reads words until it finds one
/// that does not begin with `-` (killall5.c:629-632), so the option arguments of a command
/// line are stepped over — `/bin/sh -x /tmp/a.sh` has `/tmp/a.sh` as its `argv1`. A command
/// line whose remaining words all begin with `-`, or whose first such word is empty, leaves it
/// `NULL` (the read that reaches the end of the file writes an empty `buf`).
fn argv1(p: &ProcInfo) -> Option<&[u8]> {
    p.args
        .iter()
        .skip(1)
        .map(|a| OsStr::as_encoded_bytes(a.as_os_str()))
        .find(|a| !a.starts_with(b"-"))
        .filter(|a| !a.is_empty())
}

fn argv1base(p: &ProcInfo) -> Option<&[u8]> {
    argv1(p).map(basename)
}

/// `/proc/<pid>/exe`, killall5's `pathname`: `None` when the link cannot be read.
fn pathname(p: &ProcInfo) -> Option<&[u8]> {
    p.exe
        .as_deref()
        .map(|e| OsStr::as_encoded_bytes(e.as_os_str()))
}

/// `strncmp(a, b, STATNAMELEN)`: the first 15 bytes, and the shorter string's end counts as a
/// difference, the way a C `NUL` does.
fn same_prefix_15(a: &[u8], b: &[u8]) -> bool {
    a.iter().take(STATNAMELEN).eq(b.iter().take(STATNAMELEN))
}

/// The processes killall5 has in `plist` when it searches: `/proc` in order, minus the zombies
/// it dropped while reading (killall5.c:596-607), and in the reverse of that order, because
/// `readproc` prepends every entry (killall5.c:671-672). `gvnix_sys` hands [`RunCtx::processes`]
/// over sorted by ascending pid, so this reversal is what makes the output run from the
/// youngest process down — the order measured from sysvinit-utils 3.08 in the reference
/// container, four times, with seven, four and two matches.
///
/// [`RunCtx::processes`]: gvnix_applet_api::RunCtx::processes
pub fn scanned<'a>(procs: &'a [ProcInfo], env: &Env) -> Vec<&'a ProcInfo> {
    procs
        .iter()
        .filter(|p| env.zombies || p.state != 'Z')
        .rev()
        .collect()
}

/// killall5's `pidof(prog)`: the processes it would add to its queue, in queue order, which
/// is the order it prints them in.
pub fn search<'a>(plist: &[&'a ProcInfo], q: &Query<'_>, env: &Env) -> Vec<&'a ProcInfo> {
    if crate::platform::WINDOWS_NAMES {
        let hit = |p: &&&ProcInfo| windows_hit(p, q.prog);
        return plist.iter().filter(hit).copied().collect();
    }
    // killall5.c:749-753: the last component of the operand, and nothing at all when the
    // operand ends in `/` or is empty.
    let s = basename(q.prog);
    if s.is_empty() {
        return Vec::new();
    }

    let mut hits: Vec<&ProcInfo> = Vec::new();

    // killall5.c:760-773, the dev/ino round, only when `realpath` resolved the operand. It
    // takes the executable, or a command line that repeats the operand exactly.
    let mut foundone = false;
    if let Some(real) = q.real {
        for p in plist {
            if pathname(p) == Some(real) {
                hits.push(p);
                foundone = true;
            } else if arg(p, 0) == Some(q.prog) {
                // killall5.c:767-771: a command line that repeats the operand whole.
                hits.push(p);
                foundone = true;
            }
        }
    }

    // killall5.c:791, "if we didn't find a match based on dev/ino, try the name".
    if !foundone {
        for p in plist {
            let ok = match path_decide(p, q, env) {
                Path::Hit => true,
                Path::Miss => false,
                Path::Name => name_hit(p, q, env, s),
            };
            if ok {
                hits.push(p);
            }
        }
    }
    hits
}

/// Windows, where killall5's rules find little: a command line starts with whatever the caller
/// wrote, paths have `\`, and case does not count. A name is the program's, with or without
/// `.exe`; an operand with a separator is its whole path.
fn windows_hit(p: &ProcInfo, prog: &[u8]) -> bool {
    let is_sep = |c: &u8| matches!(c, b'/' | b'\\');
    if prog.iter().any(is_sep) {
        let same = |a: &u8, b: &u8| a.eq_ignore_ascii_case(b) || is_sep(a) && is_sep(b);
        return pathname(p)
            .is_some_and(|e| e.len() == prog.len() && e.iter().zip(prog).all(|(a, b)| same(a, b)));
    }
    let comm = p.comm.as_bytes();
    let stem = comm
        .len()
        .checked_sub(4)
        .filter(|&n| comm[n..].eq_ignore_ascii_case(b".exe"));
    !prog.is_empty()
        && (comm.eq_ignore_ascii_case(prog)
            || stem.is_some_and(|n| comm[..n].eq_ignore_ascii_case(prog)))
}

/// What a path operand decides about one process, before the name rules (killall5.c:792-818).
enum Path {
    Hit,
    Miss,
    /// the name rules decide; killall5's `goto fallback`.
    Name,
}

fn path_decide(p: &ProcInfo, q: &Query<'_>, env: &Env) -> Path {
    if q.prog.first() != Some(&b'/') {
        return Path::Name;
    }
    let Some(pathname) = pathname(p) else {
        // killall5.c:793-797.
        return if env.root { Path::Miss } else { Path::Name };
    };
    if pathname == q.prog {
        return Path::Hit;
    }
    // killall5.c:798-812: the operand as a prefix of the executable, and what follows it has
    // to be `" (deleted)"` — which is how a binary that was removed while running is still
    // found by the path it was started from. Either way the path failed to name the
    // executable, killall5.c:800-804 and 806-811 do the same thing: `-x` falls back to the
    // name rules, and without it the process is skipped.
    if pathname.strip_prefix(q.prog) == Some(b" (deleted)".as_slice()) {
        Path::Hit
    } else if env.scripts {
        Path::Name
    } else {
        Path::Miss
    }
}

/// killall5.c:821-876, the name rules. `s` is the last component of the operand.
fn name_hit(p: &ProcInfo, q: &Query<'_>, env: &Env, s: &[u8]) -> bool {
    let argv0 = arg(p, 0);
    let argv1 = argv1(p);
    // killall5.c:749-752 keeps `s` inside `prog`, so the two differ exactly when the operand
    // is a path; the comparisons against `s` are then the basename ones.
    let path_operand = s.len() != q.prog.len();

    // killall5.c:835-839: the command line's first word, whole or by its last component.
    if argv0 == Some(q.prog) || (path_operand && argv0 == Some(s)) || argv0base(p) == Some(q.prog) {
        return true;
    }

    // killall5.c:841-850, `-x`: a shell running a script. The gate is killall5's own, and it
    // is what makes the flag mean what it says: a script started by its path
    // (`/tmp/backup.sh`, shebang and all) is exec'd by the kernel as the interpreter, so its
    // command line is `/bin/sh /tmp/backup.sh` while the name the kernel kept is `backup.sh`
    // — `statname` equals `argv1base`, and the pid is found under the script's name. A shell
    // *typed* as `sh /tmp/backup.sh` keeps the name `sh`, fails the gate, and is not found.
    // Measured both ways (docs/applets/pidof.md §7.2).
    if let Some(argv1base) = argv1base(p)
        && env.scripts
        && same_prefix_15(p.comm.as_bytes(), argv1base)
        && (argv1 == Some(q.prog) || (path_operand && argv1 == Some(s)) || argv1base == q.prog)
    {
        return true;
    }

    // killall5.c:852-859: the name from `/proc/<pid>/stat`, for the processes whose command
    // line carries no name of its own — no first word at all (a kernel thread), an empty one,
    // or one with a space in it, which is what `setproctitle` leaves behind.
    if s.len() <= STATNAMELEN
        && match argv0 {
            None => true,
            Some(a) => a.is_empty() || a.contains(&b' '),
        }
        && p.comm.as_bytes() == s
    {
        return true;
    }

    // killall5.c:864-870: a login shell, which the kernel names `bash` while its command line
    // says `-bash`, and which has no second word.
    if s.len() <= STATNAMELEN
        && argv1.is_none()
        && argv0.is_some_and(|a| a.first() == Some(&b'-'))
        && p.comm.as_bytes() == s
    {
        return true;
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::path::PathBuf;

    /// A process as `gvnix-sys` would hand it over.
    fn p(pid: u32, state: char, comm: &str, args: &[&str], exe: Option<&str>) -> ProcInfo {
        ProcInfo {
            pid,
            state,
            comm: comm.into(),
            args: args.iter().map(OsString::from).collect(),
            exe: exe.map(PathBuf::from),
            ..Default::default()
        }
    }

    /// The pids for one operand, in print order, over processes in snapshot order.
    fn hits(procs: &[ProcInfo], prog: &str, real: Option<&str>, env: Env) -> Vec<u32> {
        let scan = scanned(procs, &env);
        search(
            &scan,
            &Query {
                prog: prog.as_bytes(),
                real: real.map(str::as_bytes),
            },
            &env,
        )
        .into_iter()
        .map(|p| p.pid)
        .collect()
    }

    #[test]
    fn on_windows_the_programs_name_or_path_counts() {
        let exe = r"C:\Windows\explorer.exe";
        let e = p(
            8,
            'S',
            "explorer.exe",
            &[r"C:\WINDOWS\Explorer.EXE"],
            Some(exe),
        );
        for y in [
            "explorer.exe",
            "Explorer",
            "EXPLORER.EXE",
            exe,
            "c:/windows/Explorer.exe",
        ] {
            assert!(windows_hit(&e, y.as_bytes()), "{y}");
        }
        for n in [
            "",
            "explore",
            "explorer.",
            ".exe",
            r"C:\explorer.exe",
            "/explorer.exe",
        ] {
            assert!(!windows_hit(&e, n.as_bytes()), "{n}");
        }
        let system = p(4, 'S', "System", &[], None);
        assert!(windows_hit(&system, b"system"));
        assert!(!windows_hit(&system, b"\\system"));
    }

    const NONE: Env = Env {
        scripts: false,
        zombies: false,
        root: false,
    };

    /// `sleep 600`, a `sleep` started as something else, and a kernel thread.
    fn procs() -> Vec<ProcInfo> {
        vec![
            p(7, 'S', "sleep", &["sleep", "600"], Some("/usr/bin/sleep")),
            p(9, 'S', "sleep", &["worker-one"], Some("/usr/bin/sleep")),
            p(2, 'S', "kthreadd", &[], None),
        ]
    }

    #[test]
    fn order_is_the_reverse_of_the_scan() {
        // docs/applets/pidof.md §7.2: the youngest pid first.
        assert_eq!(hits(&procs(), "sleep", None, NONE), vec![7]);
        let mut more = procs();
        more.push(p(11, 'S', "sleep", &["sleep", "3"], Some("/usr/bin/sleep")));
        more.push(p(13, 'S', "sleep", &["sleep", "4"], Some("/usr/bin/sleep")));
        assert_eq!(hits(&more, "sleep", None, NONE), vec![13, 11, 7]);
    }

    #[test]
    fn zombies_are_out_of_the_list_unless_z() {
        let ps = vec![p(9, 'Z', "sleep", &[], Some("/usr/bin/sleep"))];
        assert_eq!(hits(&ps, "sleep", None, NONE), Vec::<u32>::new());
        assert_eq!(
            hits(
                &ps,
                "sleep",
                None,
                Env {
                    zombies: true,
                    ..NONE
                }
            ),
            vec![9]
        );
        // a stopped or I/O-waiting process is not a zombie, and stays in (killall5.c:596
        // filters `Z` alone, with a TODO about `D`); measured against the reference too.
        for state in ['T', 't', 'D', 'I', 'R', 'S'] {
            let ps = vec![p(9, state, "sleep", &["sleep"], None)];
            assert_eq!(hits(&ps, "sleep", None, NONE), vec![9], "{state}");
        }
    }

    #[test]
    fn the_first_word_is_a_name_of_its_own() {
        // `exec -a worker-one sleep`: found as `worker-one`, and not as `sleep`, because the
        // stat name is only consulted when the command line has no name in it.
        assert_eq!(hits(&procs(), "worker-one", None, NONE), vec![9]);
        assert_eq!(hits(&procs(), "sleep", None, NONE), vec![7]);
        assert_eq!(hits(&procs(), "kthreadd", None, NONE), vec![2]);
        // a whole word with a space in it is one operand, and the stat name explains the
        // process behind a setproctitle title.
        let titled = vec![p(9, 'S', "agent", &["agent: worker pool"], None)];
        assert_eq!(hits(&titled, "agent", None, NONE), vec![9]);
        assert_eq!(hits(&titled, "agent: worker pool", None, NONE), vec![9]);
        assert_eq!(hits(&titled, "worker", None, NONE), Vec::<u32>::new());
        // an operand with a path in it is compared whole or by its last component.
        let one = vec![p(
            9,
            'S',
            "run",
            &["/usr/lib/worker"],
            Some("/usr/lib/worker"),
        )];
        assert_eq!(hits(&one, "/usr/lib/worker", None, NONE), vec![9]);
        assert_eq!(hits(&one, "worker", None, NONE), vec![9]);
        assert_eq!(hits(&one, "lib/worker", None, NONE), Vec::<u32>::new());
    }

    #[test]
    fn a_login_shell_answers_to_dash_or_not() {
        let b = vec![p(9, 'S', "bash", &["-bash"], Some("/usr/bin/bash"))];
        // the operand is the name the kernel kept, and the second clause covers it.
        assert_eq!(hits(&b, "bash", None, NONE), vec![9]);
        // docs/applets/pidof.md §7.2: `-bash` needs `--` to reach it as an operand, and then
        // the first word matches whole.
        assert_eq!(hits(&b, "-bash", None, NONE), vec![9]);
        assert_eq!(hits(&b, "sh", None, NONE), Vec::<u32>::new());
        // with a second word it is no longer the login-shell shape, and `-bash` is not a name
        // the rules can reach: killall5.c:864-870 wants no second word, and the last
        // component of `-bash` still has the dash in it. A real `bash -c` is found because its
        // first word has no dash at all.
        let c = vec![p(
            9,
            'S',
            "bash",
            &["-bash", "-c", "true"],
            Some("/usr/bin/bash"),
        )];
        assert_eq!(hits(&c, "bash", None, NONE), Vec::<u32>::new());
        let d = vec![p(
            9,
            'S',
            "bash",
            &["bash", "-c", "true"],
            Some("/usr/bin/bash"),
        )];
        assert_eq!(hits(&d, "bash", None, NONE), vec![9]);
    }

    #[test]
    fn long_names_are_found_by_the_command_line_only() {
        // Measured in the reference container: a binary `/tmp/a-very-long-program-name` has
        // the 15-byte name `a-very-long-pro` in `/proc/<pid>/comm` and the whole path as its
        // first word, and `pidof a-very-long-program-name` finds it (killall5.c:839 compares
        // `argv0base` to the operand with no length gate) while the 15-byte truncation the
        // kernel kept finds nothing — the only comparisons against `statname` are gated on
        // `strlen(s) <= STATNAMELEN` *and* on a command line that carries no name (a kernel
        // thread, an empty first word, a `setproctitle` title with a space), or on a login
        // shell (killall5.c:852-870).
        let long = "a-very-long-program-name";
        let ps = vec![p(
            9,
            'S',
            "a-very-long-pro",
            &["/tmp/a-very-long-program-name", "10000"],
            Some("/tmp/a-very-long-program-name"),
        )];
        assert_eq!(hits(&ps, long, None, NONE), vec![9]);
        for n in ["a-very-long-progr", "a-very-long-progra", "a-very-long-pro"] {
            assert_eq!(hits(&ps, n, None, NONE), Vec::<u32>::new(), "{n}");
        }
        // renamed with `exec -a` instead, the whole name is the first word and is found whole;
        // the kernel's 15 bytes of it are not (measured the same pair).
        let re = vec![p(9, 'S', "bash", &[long, "10001"], Some("/usr/bin/sleep"))];
        assert_eq!(hits(&re, long, None, NONE), vec![9]);
        assert_eq!(
            hits(&re, "a-very-long-progr", None, NONE),
            Vec::<u32>::new()
        );
    }

    #[test]
    fn the_second_word_skips_the_option_arguments() {
        // killall5.c:629-632 reads words until one does not start with `-`, so the script of
        // `sh -x /tmp/a.sh` is its `argv1` — and the `-x` rule can reach it. A literal
        // `argv[1]` here would be `-x` and the process would be invisible under `a.sh`.
        let ps = vec![p(
            9,
            'S',
            "a.sh",
            &["/bin/sh", "-x", "/tmp/a.sh"],
            Some("/usr/bin/dash"),
        )];
        assert_eq!(hits(&ps, "a.sh", None, NONE), Vec::<u32>::new());
        assert_eq!(
            hits(
                &ps,
                "a.sh",
                None,
                Env {
                    scripts: true,
                    ..NONE
                }
            ),
            vec![9]
        );
        // words that all begin with `-` leave no second word at all, which is what the login
        // shell rule asks for (`bash -l` is found as `bash` by its first word anyway).
        assert_eq!(argv1(&ps[0]), Some(&b"/tmp/a.sh"[..]));
        let only = vec![p(9, 'S', "bash", &["bash", "-l"], Some("/usr/bin/bash"))];
        assert_eq!(argv1(&only[0]), None);
        assert_eq!(hits(&only, "bash", None, NONE), vec![9]);
    }

    #[test]
    fn path_operands_go_by_the_executable() {
        let ps = procs();
        // resolved: the dev/ino round takes the executable, and the name rules never run.
        assert_eq!(
            hits(&ps, "/usr/bin/sleep", Some("/usr/bin/sleep"), NONE),
            vec![9, 7]
        );
        // a resolved path that only some of them have.
        assert_eq!(
            hits(&ps, "/usr/bin/busybox", Some("/bin/busybox"), NONE),
            Vec::<u32>::new()
        );
        // not resolved (`realpath` failed, so `dostat` is 0): the name rules compare the
        // executable against the operand itself.
        assert_eq!(hits(&ps, "/usr/bin/sleep", None, NONE), vec![9, 7]);
        // a kernel thread has no executable: root stops there, someone else name-matches it,
        // and `sleep` is not its name either way (killall5.c:793-797).
        assert_eq!(
            hits(&ps, "/sbin/kthreadd", None, Env { root: true, ..NONE }),
            Vec::<u32>::new()
        );
        // someone else falls through, and there the last component of the operand is the name
        // of the process with no command line (killall5.c:852-859).
        assert_eq!(hits(&ps, "/sbin/kthreadd", None, NONE), vec![2]);
        // the basename of a path operand is not a name for the executable's owner: killall5
        // warns against `/aaa/foo` matching `/bbb/foo`, and here the first word is a path.
        let other = vec![p(9, 'S', "foo", &["/bbb/foo"], Some("/bbb/foo"))];
        assert_eq!(
            hits(&other, "/aaa/foo", Some("/aaa/foo"), NONE),
            Vec::<u32>::new()
        );
    }

    #[test]
    fn a_deleted_binary_keeps_its_path() {
        // measured: after `rm /tmp/gone`, `/usr/bin/pidof /tmp/gone` still answers with it.
        let ps = vec![p(
            9,
            'S',
            "gone",
            &["/tmp/gone"],
            Some("/tmp/gone (deleted)"),
        )];
        assert_eq!(hits(&ps, "/tmp/gone", None, NONE), vec![9]);
        assert_eq!(hits(&ps, "/tmp/gone", Some("/tmp/other"), NONE), vec![9]);
        // the suffix has to be exactly `" (deleted)"`.
        assert_eq!(hits(&ps, "/tmp/g", None, NONE), Vec::<u32>::new());
        // and the operand is not a name just because the path was: the first word still counts.
        assert_eq!(hits(&ps, "gone", None, NONE), vec![9]);
    }

    #[test]
    fn x_falls_back_to_the_names_when_a_path_operand_misses() {
        // killall5.c:800-811: a path operand that is neither the executable nor the executable
        // with `" (deleted)"` on the end still gets the name rules when `-x` is on. Without
        // it, the process is skipped without ever being named: `/aaa/run` names a process
        // whose first word is `/aaa/run` but whose executable is `/aaa/runner`.
        let ps = vec![p(9, 'S', "run", &["/aaa/run"], Some("/aaa/runner"))];
        assert_eq!(hits(&ps, "/aaa/run", None, NONE), Vec::<u32>::new());
        assert_eq!(
            hits(
                &ps,
                "/aaa/run",
                None,
                Env {
                    scripts: true,
                    ..NONE
                }
            ),
            vec![9]
        );
        // The two are only ever told apart by `-x` when the operand resolved to nothing: a
        // resolved path operand takes the dev/ino round, which also reads the first word
        // (killall5.c:767-771) and answers for this process on its own.
        assert_eq!(hits(&ps, "/aaa/run", Some("/aaa/run"), NONE), vec![9]);
    }

    #[test]
    fn x_adds_the_shell_running_a_script() {
        // `/bin/sh /tmp/backup.sh`: the kernel named the process after the script.
        let sh = p(
            9,
            'S',
            "backup.sh",
            &["/bin/sh", "/tmp/backup.sh"],
            Some("/usr/bin/dash"),
        );
        // `/bin/sh /tmp/x`: the kernel named it after the shell.
        let x = p(11, 'S', "sh", &["/bin/sh", "/tmp/x"], Some("/usr/bin/dash"));
        let ps = vec![sh, x];
        assert_eq!(hits(&ps, "backup.sh", None, NONE), Vec::<u32>::new());
        assert_eq!(
            hits(
                &ps,
                "backup.sh",
                None,
                Env {
                    scripts: true,
                    ..NONE
                }
            ),
            vec![9]
        );
        // `-x` does not help a name the process was never called.
        assert_eq!(hits(&ps, "x", None, NONE), Vec::<u32>::new());
        assert_eq!(
            hits(
                &ps,
                "x",
                None,
                Env {
                    scripts: true,
                    ..NONE
                }
            ),
            Vec::<u32>::new()
        );
        // a path operand reaches the `-x` rules only through the gate at killall5.c:800-811,
        // and then the second word is compared whole: measured, `-x /tmp/backup.sh` finds the
        // runner and plain `/tmp/backup.sh` does not.
        assert_eq!(hits(&ps, "/tmp/backup.sh", None, NONE), Vec::<u32>::new());
        assert_eq!(
            hits(
                &ps,
                "/tmp/backup.sh",
                None,
                Env {
                    scripts: true,
                    ..NONE
                }
            ),
            vec![9]
        );
        // the interpreter itself is found by its own name, both runners at once.
        assert_eq!(hits(&ps, "sh", None, NONE), vec![11, 9]);
        assert_eq!(
            hits(
                &ps,
                "sh",
                None,
                Env {
                    scripts: true,
                    ..NONE
                }
            ),
            vec![11, 9]
        );
        // a script called `sleep`, run by a shell: only `-x` reaches it, because the command
        // line says `sh` and the stat name is only consulted without `-x` for the processes
        // whose command line carries no name (killall5.c:841-859).
        let s = vec![p(
            13,
            'S',
            "sleep",
            &["/bin/sh", "/tmp/sleep"],
            Some("/usr/bin/dash"),
        )];
        assert_eq!(hits(&s, "sleep", None, NONE), Vec::<u32>::new());
        assert_eq!(
            hits(
                &s,
                "sleep",
                None,
                Env {
                    scripts: true,
                    ..NONE
                }
            ),
            vec![13]
        );
        assert_eq!(hits(&s, "sh", None, NONE), vec![13]);
    }

    #[test]
    fn empty_and_trailing_slash_operands_match_nothing() {
        // killall5.c:753, `if (! *s) return NULL;`.
        assert_eq!(hits(&procs(), "", None, NONE), Vec::<u32>::new());
        assert_eq!(hits(&procs(), "/usr/bin/", None, NONE), Vec::<u32>::new());
        assert_eq!(hits(&procs(), "/", None, NONE), Vec::<u32>::new());
    }

    #[test]
    fn basenames_are_the_last_component() {
        assert_eq!(basename(b"sleep"), b"sleep");
        assert_eq!(basename(b"/usr/bin/sleep"), b"sleep");
        assert_eq!(basename(b"bin/sleep"), b"sleep");
        assert_eq!(basename(b"sleep/"), b"");
        assert_eq!(basename(b"/"), b"");
        assert_eq!(basename(b""), b"");
    }

    #[test]
    fn the_x_gate_compares_fifteen_bytes() {
        assert!(same_prefix_15(b"backup.sh", b"backup.sh"));
        assert!(same_prefix_15(
            b"averyverylongname", // 17 bytes
            b"averyverylongna"    // the kernel's 15
        ));
        assert!(!same_prefix_15(b"abc", b"abcd"));
        assert!(!same_prefix_15(b"abc", b"abd"));
    }
}
