//! kill's run: procps' `kill.c:156-164`, one `kill(2)` per pid operand, in the order the
//! shell gave them, plus the display options of [crate::args] that end `main` where they meet
//! them.
//!
//! procps calls `kill(2)` with the number straight out of `signal_name_to_number`, so a name
//! that did not resolve reaches the kernel as `-1` and comes back `Invalid argument`
//! (measured: `kill --signal bogus 1` → `(1): Invalid argument`). The pilot pins first (§2:
//! "each is pinned and signalled"): [`RunCtx::open_process`] is the only way to be sure the
//! process that answers is the one the operand named, and api-0.98/0.99's start-time check is
//! what makes a reused pid answer `gone` rather than hit a stranger. The errno of the send is
//! what procps prints, so the two checks here are in the order `kill_pid_info` makes them:
//! the pid first, then the signal number.

use std::io::ErrorKind;

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{Signalled, Want};

use crate::args::{self, Display, KillArgs, MAX_SIGNAL};
use crate::schema::{self, KILL};

pub fn run(a: &KillArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // kill.c:93-117: every display option `exit`s on the spot, and what follows it in argv is
    // never read.
    if let Some(d) = a.display.clone() {
        return show(&d, io);
    }
    // §7.6: `kill` never signals itself. Under `GVNIX_TEST_PROC` this is the fixture's `self`
    // link (api-0.83), which is what keeps a golden from naming the pid of the test process.
    let own = ctx.own_pid();
    // Job 326: `comm` joins the row only when the query named it (the mask [crate::plan]
    // settled on reaches the port); the name is then read from the pinned process, as
    // `ps`/`pgrep` do, and stays empty for a pid that is gone.
    let want_comm = io.out().schema().is_present(KILL::COMM);
    let mut failed = false;
    for pid in &a.pids {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let (result, comm) = attempt(*pid, a.signal, own, want_comm, ctx, io)?;
        failed |= result != schema::SENT;
        let mut row = io.out().row();
        row = row.set(KILL::PID, Value::U64(u64::from(*pid)));
        if want_comm {
            row = row.set(KILL::COMM, Value::Str(comm.into()));
        }
        let row = row.set(
            KILL::SIGNAL,
            Value::Str(schema::signal_text(a.signal).into()),
        );
        let row = row.set(KILL::RESULT, Value::Str(result.into()));
        if row.emit() == Flow::Stop {
            // Downstream stopped reading (G4). procps has no analogue — it dies of SIGPIPE —
            // and the signals already sent are sent: the status stays the one earned.
            return Ok(status(failed));
        }
    }
    // kill.c:163: `exitvalue` is EXIT_FAILURE as soon as one target failed, and the loop went
    // on through the rest (measured: two missing pids, two lines, exit 1).
    Ok(status(failed))
}

/// procps' `exitvalue`: 0 when every operand was signalled, 1 when any of them was not.
fn status(failed: bool) -> Status {
    if failed { Status::code(1) } else { Status::OK }
}

/// The options that print and leave: the usage block, gvnix's help, the version line, and the
/// signal names in one of three forms. All of them exit 0, `-l <unknown>` included
/// (kill.c:104-110 warns and then `exit(EXIT_SUCCESS)`).
fn show(d: &Display, io: &mut StageIo) -> Result<Status, RunError> {
    let flow = match d {
        Display::Usage => io.out().bytes(args::USAGE_TEXT.as_bytes()),
        Display::Help => io.out().bytes(args::help_text().as_bytes()),
        Display::Version => io.out().bytes(args::version_text().as_bytes()),
        Display::Signals { table: false } => io.out().bytes(args::signal_list().as_bytes()),
        Display::Signals { table: true } => io.out().bytes(args::signal_table().as_bytes()),
        Display::Convert(name) => match args::strtosig(name) {
            Some(s) => io.out().bytes(format!("{s}\n").as_bytes()),
            // kill.c:106-108: `xwarnx(_("unknown signal name %s"), sig_option)` — `xwarnx` is
            // "`prog: `" plus the text plus a newline, on stderr.
            None => io
                .err()
                .bytes(format!("kill: unknown signal name {name}\n").as_bytes()),
        },
    };
    // A downstream that stopped reading (G7) has no procps analogue — procps dies of SIGPIPE
    // here — and the status of a display run is the one it had whatever was written.
    let _ = flow;
    Ok(io.status())
}

/// One operand: pin it, then send. The return is the row's `result` (§4) and its `comm`
/// (job 326: the pinned process's name, empty when nothing was pinned); the line procps
/// prints for a failure is written here, where the reason is known.
fn attempt(
    pid: u32,
    sig: i32,
    own: Option<u32>,
    want_comm: bool,
    ctx: &RunCtx,
    io: &mut StageIo,
) -> Result<(&'static str, String), RunError> {
    let gone = |io: &mut StageIo| {
        note(io, pid, "No such process");
        (schema::GONE, String::new())
    };
    if own == Some(pid) {
        // §7.6. procps has no such rule and so no message for it; the shape is procps'
        // `(%ld)` line, the reason is the pilot's (NOTES.md).
        note(io, pid, "refusing to signal its own process");
        return Ok((schema::DENIED, String::new()));
    }
    let h = match ctx.open_process(pid, Want::default()) {
        Ok(Some(h)) => h,
        // Nothing to pin: `kill(2)` would have answered ESRCH.
        Ok(None) => return Ok(gone(io)),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(gone(io)),
        Err(e) => return Err(RunError::Io(e)),
    };
    // The name of the pinned process, only when the row carries it (job 326).
    let comm = if want_comm {
        h.info().comm.clone()
    } else {
        String::new()
    };
    // The kernel tests the signal before it touches the process (`check_kill_permission`
    // starts with `valid_signal`), and only a process that exists gets that far — measured:
    // `kill --signal bogus 1` is `Invalid argument`, `kill -0 --signal bogus 3999999` is
    // `No such process`. `gvnix-sys`'s fixture does not look at the number at all, so the
    // check lives here rather than in the errno of a send.
    if !(0..=MAX_SIGNAL).contains(&sig) {
        note(io, pid, "Invalid argument");
        return Ok((schema::FAILED, comm));
    }
    match ctx.signal(&h, sig) {
        Ok(Signalled::Sent) => Ok((schema::SENT, comm)),
        // Exited between the pin and the send: ESRCH, which is what procps prints.
        Ok(Signalled::Gone) => {
            note(io, pid, "No such process");
            Ok((schema::GONE, comm))
        }
        // The kernel's `EPERM`: procps' errno text, and §4's `denied`.
        Err(RunError::Io(e)) if e.kind() == ErrorKind::PermissionDenied => {
            note(io, pid, &error_text(&e));
            Ok((schema::DENIED, comm))
        }
        // The policy refused `Admin` on this pid (api-0.82). Per target, as pkill reads its
        // §5: the other operands are still what the user asked for.
        Err(RunError::Denied(msg)) => {
            note(io, pid, &msg);
            Ok((schema::DENIED, comm))
        }
        Err(RunError::Io(e)) if e.kind() == ErrorKind::InvalidInput => {
            note(io, pid, "Invalid argument");
            Ok((schema::FAILED, comm))
        }
        Err(RunError::Io(e)) => {
            note(io, pid, &error_text(&e));
            Ok((schema::FAILED, comm))
        }
        Err(e) => Err(e),
    }
}

/// kill.c:161: `error(0, errno, "(%ld)", pid)` — `kill: (99999): No such process`, with the
/// errno's text where procps has one and the pilot's own reason where it does not.
fn note(io: &mut StageIo, pid: u32, why: &str) {
    let _ = io.err().bytes(format!("kill: ({pid}): {why}\n").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testenv::run;

    /// §7.5: the list on two lines, and the table of seven a row.
    #[test]
    fn the_signal_list_and_the_table() {
        let f = run(&["-l"]);
        assert_eq!((f.code, f.stderr.as_str()), (0, ""));
        let lines: Vec<&str> = f.stdout.lines().collect();
        assert_eq!(lines.len(), 2, "§7.5: two lines, got {:?}", f.stdout);
        assert_eq!(
            lines[0],
            "HUP INT QUIT ILL TRAP ABRT BUS FPE KILL USR1 SEGV USR2 PIPE ALRM TERM STKFLT"
        );
        assert_eq!(
            lines[1],
            "CHLD CONT STOP TSTP TTIN TTOU URG XCPU XFSZ VTALRM PROF WINCH POLL PWR SYS"
        );
        let t = run(&["-L"]).stdout;
        let rows: Vec<&str> = t.lines().collect();
        assert_eq!(rows.len(), 5, "{t}");
        assert_eq!(
            rows[0],
            " 1 HUP      2 INT      3 QUIT     4 ILL      5 TRAP     6 ABRT     7 BUS"
        );
        // 31 signals in rows of seven, and the short last row keeps its padding to the column
        assert_eq!(rows[4], "29 POLL    30 PWR     31 SYS     ");
    }

    /// §7.5 and §2: `-l` converts one name or number, every spelling of the value.
    #[test]
    fn list_converts_one_of_either_kind() {
        for (args, want) in [
            (vec!["-l", "9"], "KILL\n"),
            (vec!["-l", "KILL"], "9\n"),
            (vec!["-l", "kill"], "9\n"),
            (vec!["-l", "sigkill"], "9\n"),
            (vec!["-l", "1"], "HUP\n"),
            (vec!["-l", "0"], "unknown"),
            (vec!["-l", "32"], "unknown"),
            (vec!["-l", "RTMIN"], "unknown"),
            (vec!["-l9"], "KILL\n"),
            (vec!["-l=9"], "KILL\n"),
            (vec!["--list", "9"], "KILL\n"),
            (vec!["--list=9"], "KILL\n"),
            (vec!["--lis", "9"], "KILL\n"),
        ] {
            let f = run(&args);
            assert_eq!(f.code, 0, "{args:?}: {}", f.stderr);
            if want == "unknown" {
                assert_eq!(f.stdout, "", "{args:?}");
                assert_eq!(f.stderr, format!("kill: unknown signal name {}\n", args[1]));
            } else {
                assert_eq!(f.stdout, want, "{args:?}");
            }
        }
    }

    /// The whole list again when the next word is an option: `argv[optind][0] != '-'`
    /// (kill.c:93-98), and `-l` after an operand still sees the word after it.
    #[test]
    fn the_optional_value_of_list_is_the_next_word_only_if_it_is_not_an_option() {
        assert_eq!(run(&["-l", "-9"]).stdout.lines().count(), 2);
        assert_eq!(run(&["-l", "--", "9"]).stdout.lines().count(), 2);
        assert_eq!(run(&["x", "-l", "9"]).stdout, "KILL\n");
        assert_eq!(run(&["x", "-l"]).stdout.lines().count(), 2);
        // `-l` exits there, so the operand is never parsed as a pid (§8 kill-list)
        let f = run(&["x", "-l"]);
        assert_eq!((f.code, f.stderr.as_str()), (0, ""));
    }

    #[test]
    fn help_version_and_the_usage_block() {
        let v = run(&["-V"]);
        assert_eq!((v.code, v.stdout), (0, args::version_text()));
        let h = run(&["-h"]);
        assert_eq!((h.code, h.stdout.as_str()), (0, args::USAGE_TEXT));
        // gvnix's help for `--help`: the card's spellings, which procps' block has not got
        // (`-<signal>` where §2 writes `-SIGNAL`); NOTES.md.
        let help = run(&["--help"]);
        assert_eq!(help.code, 0);
        for flag in [
            "-SIGNAL",
            "-s",
            "--signal",
            "-l",
            "--list",
            "-L",
            "--table",
            "-q",
            "--queue",
            "-h",
            "--help",
            "-V",
            "--version",
        ] {
            assert!(
                help.stdout.contains(flag),
                "{flag} missing from:\n{}",
                help.stdout
            );
        }
        // no argument at all: the usage block on stderr, exit 1 (kill.c:76)
        let n = run(&[]);
        assert_eq!((n.code, n.stdout.as_str()), (1, ""));
        assert_eq!(n.stderr, args::USAGE_TEXT);
    }

    #[test]
    fn the_default_signal_is_term_and_reaches_the_pid() {
        let f = run(&["80"]);
        assert_eq!((f.code, f.stderr.as_str(), f.stdout.as_str()), (0, "", ""));
        assert_eq!(f.signals(), vec!["80 700000 15"]);
        // the rows are the goldens' to check (`--emit` is the runner's option, not the
        // adapter's): here, that nothing at all came on stdout is the procps half
    }

    /// §2: the signal by number, by name, in either option, attached or separate.
    #[test]
    fn every_spelling_of_the_signal() {
        for (args, want) in [
            (vec!["-9", "80"], "9"),
            (vec!["-KILL", "80"], "9"),
            (vec!["-sigkill", "80"], "9"),
            (vec!["-s", "KILL", "80"], "9"),
            (vec!["-sKILL", "80"], "9"),
            (vec!["--signal", "kill", "80"], "9"),
            (vec!["--signal=9", "80"], "9"),
            (vec!["-HUP", "80"], "1"),
            (vec!["-1", "80"], "1"),
            (vec!["-TERM", "80"], "15"),
            (vec!["-s", "RTMIN", "80"], "34"),
            (vec!["-s", "IO", "80"], "29"),
            (vec!["-s", "CLD", "80"], "17"),
            (vec!["-s", "IOT", "80"], "6"),
        ] {
            let f = run(&args);
            assert_eq!((f.code, f.stderr.as_str()), (0, ""), "{args:?}");
            assert_eq!(f.signals(), vec![format!("80 700000 {want}")], "{args:?}");
        }
    }

    /// §2: `-0` asks whether the process could be signalled and sends nothing.
    #[test]
    fn minus_zero_checks() {
        let f = run(&["-0", "80"]);
        assert_eq!(f.code, 0);
        assert_eq!(f.signals(), vec!["80 700000 0"]);
    }

    /// Job 326: with `comm` on the port's mask, a `-0` check on a live child of our own
    /// fills the column with its name; the guard kills the child on every path, and `-0`
    /// signals nothing. `sleep 300`'s `/proc/<pid>/comm` is `sleep`.
    #[test]
    fn the_comm_column_is_the_pinned_processes_name() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("300")
            .spawn()
            .expect("spawn /bin/sleep 300");
        let pid = child.id();
        // Until the child execs, its `comm` is the fork's (this test thread's); wait for
        // `sleep` to name itself, bounded.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let c = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
            if c.trim() == "sleep" || std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        struct Buf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut io = StageIo::new(
            Box::new(std::io::empty()),
            Box::new(Buf(buf.clone())),
            Box::new(std::io::sink()),
        );
        // What the core puts on the port for `--select pid,comm` (describe settled the mask).
        io.configure_output(crate::schema::row(true).unwrap(), None);
        let mut ctx = RunCtx::new(
            ".".into(),
            Default::default(),
            0,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        );
        let a = crate::args::parse_words(&["-0", &pid.to_string()]);
        let st = super::run(&a, &mut ctx, &mut io).expect("run");
        drop(io); // rows leave in batches; the drop flushes them
        // The child is ours alone: reap it however the assert above went.
        let _ = child.kill();
        let _ = child.wait();
        let out = String::from_utf8_lossy(&buf.lock().unwrap()).into_owned();
        assert_eq!(st.as_u8(), 0);
        // pid, comm, signal, result — tab-separated, the row with no formatter
        assert!(
            out.contains(&format!("{pid}\tsleep\t0\tsent")),
            "the row of -0 {pid}: {out:?}"
        );
    }

    /// §8 kill-missing, §7.2: the line, exit 1, and the other operands still done.
    #[test]
    fn a_missing_pid_is_reported_and_the_loop_goes_on() {
        let f = run(&["-0", "3999999", "80"]);
        assert_eq!(f.stderr, "kill: (3999999): No such process\n");
        assert_eq!(f.code, 1);
        assert_eq!(f.signals(), vec!["80 700000 0"]);
        // both orders, and two of them: procps prints one line each, in order (kill.c:156)
        assert_eq!(
            run(&["-9", "3999999", "3999998"]).stderr,
            "kill: (3999999): No such process\nkill: (3999998): No such process\n"
        );
    }

    #[test]
    fn the_operands_are_done_in_the_order_given() {
        let f = run(&["-0", "120", "80", "90"]);
        assert_eq!(f.code, 0);
        assert_eq!(
            f.signals(),
            vec!["120 912000 0", "80 700000 0", "90 990000 0"]
        );
    }

    /// api-0.98/0.99: `<dir>/reused/<pid>` is the process that took the pid in the meantime.
    /// `kill` has no earlier snapshot to compare the pin with — the operand is a number, not a
    /// match — so it signals whoever holds the pid now, and the start time in the log is the
    /// proof of which one that was. `pkill` can answer `gone` for the same fixture
    /// (docs/applets/pkill.md §8); `kill` cannot, and the row says `sent`.
    #[test]
    fn a_pid_is_pinned_as_its_current_occupant() {
        let f = run(&["-0", "90"]);
        assert_eq!(
            f.signals(),
            vec!["90 990000 0"],
            "the `cat`, not the `worker`"
        );
        assert_eq!(f.code, 0);
        assert_eq!(f.stderr, "");
    }

    /// §7.6: never its own process — the fixture's `self` link is pid 50.
    #[test]
    fn kill_never_signals_itself() {
        let f = run(&["-TERM", "50"]);
        assert_eq!(f.signals(), Vec::<String>::new());
        assert_eq!(f.code, 1);
        assert_eq!(f.stderr, "kill: (50): refusing to signal its own process\n");
    }

    /// kill.c:116 leaves `signo` at -1 for a name that does not resolve, so the kernel's
    /// answer is the message (§: `kill --signal bogus 1` → `(1): Invalid argument`).
    #[test]
    fn an_unresolved_signal_is_the_kernels_answer() {
        let f = run(&["--signal", "bogus", "80"]);
        assert_eq!(f.stderr, "kill: (80): Invalid argument\n");
        assert_eq!(f.code, 1);
        assert_eq!(f.signals(), Vec::<String>::new());
        // a signal number over the range Linux allows is the same answer (measured `-65`)
        assert_eq!(run(&["-65", "80"]).stderr, "kill: (80): Invalid argument\n");
        // and a pid that is not there is answered first, in both cases (measured)
        assert_eq!(
            run(&["--signal", "bogus", "3999999"]).stderr,
            "kill: (3999999): No such process\n"
        );
    }

    // A policy refusal (`GVNIX_TEST_POLICY=deny`, 05 G8.5) is the runner's, not this
    // harness's: `gvnix_applet_api::testing` builds a `RunCtx` with the default allow-everything
    // authoriser, so `deny` belongs to `tests/golden/errors.yaml`, which runs through the
    // runner (`kill-denied` there). The `DENIED` result and its note line are the same code.

    #[test]
    fn the_refused_targets_and_queue_never_reach_the_log() {
        for args in [
            vec!["-TERM", "-1"],
            vec!["-TERM", "-9"],
            vec!["-TERM", "--", "-1"],
            vec!["-TERM", "--", "-9"],
            vec!["-TERM", "0"],
            vec!["-0", "-1"],
            vec!["-TERM", "-q", "5", "80"],
            vec!["-TERM", "--queue=5", "80"],
        ] {
            let f = run(&args);
            assert_eq!(f.code, 1, "{args:?}");
            assert_eq!(f.signals(), Vec::<String>::new(), "{args:?}");
            assert!(
                f.stderr.contains("not supported by gvnix yet"),
                "{args:?}: {}",
                f.stderr
            );
        }
    }

    /// §7.3 and §7.4: the bad option and the missing pid, with procps' usage block after.
    #[test]
    fn usage_errors_carry_the_procs_usage_block() {
        for (args, first) in [
            (vec!["-B", "1"], "kill: invalid argument B\n"),
            (
                vec!["-0", "-BOGUS", "3999999"],
                "kill: invalid argument B\n",
            ),
            (vec!["-s"], "kill: invalid argument s\n"),
            (vec!["--table=x"], "kill: invalid argument L\n"),
        ] {
            let f = run(&args);
            assert_eq!(f.code, 1, "{args:?}");
            assert_eq!(f.stderr, format!("{first}{}", args::USAGE_TEXT), "{args:?}");
        }
    }

    /// §7 of the playbook: a pid that is not a number, and one that is not a `long`.
    #[test]
    fn a_pid_that_is_not_a_number() {
        for (arg, tail) in [
            ("x", ""),
            ("abc", ""),
            ("-", ""),
            ("99999999999999999999", ": Numerical result out of range"),
        ] {
            let f = run(&["-0", arg]);
            assert_eq!(f.code, 1, "{arg}");
            assert_eq!(
                f.stderr,
                format!("kill: failed to parse argument: '{arg}'{tail}\n")
            );
        }
    }
}
