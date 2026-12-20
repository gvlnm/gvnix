//! What `pwdx` reads and prints (spec card §7): for every `PID…` operand, in the order the
//! command line gave them, the process's current working directory.
//!
//! The loop is procps's `main`'s second loop (pwdx.c) case by case:
//!
//! 1. `check_pid` on the operand (args.rs): a failure is `errx`'s — `pwdx: invalid process
//!    id: <operand>` on stderr, the operand's own bytes, and the run ends there (exit 1):
//!    operands *after* the bad one are never printed, and the ones before it keep their
//!    lines on stdout (measured: `pwdx 1 invalid` prints `1: …` first). The bytes go out
//!    on stderr here, not through `RunError::Other`: the operand need not be UTF-8, and
//!    the reference prints what it was given.
//! 2. The kernel's own spelling: procfs resolves only the canonical decimal name of a pid,
//!    so an operand `check_pid` took that is not exactly that — `077`, `+77`, `/proc/077`,
//!    ` 77` — names no link and is `No such process` without a process API call (measured
//!    with a live pid, in every one of those shapes).
//! 3. The `cwd` link through `RunCtx::process` (card §1: the `cwd` link `ps` already reads;
//!    never `std::fs`). A process that is not there prints `<operand>: No such process`, and
//!    one whose `cwd` cannot be read prints `<operand>: Permission denied` — each on stderr,
//!    each followed by the next operand, and the run ends 1 (pwdx.c's `readlink` failure
//!    arms, which print `strerror`'s text and go on). A zombie (`stat` says `Z`) has no
//!    `cwd` at all: its `readlink` is an ENOENT, which pwdx.c reports as ESRCH —
//!    `No such process`, not `Permission denied` (measured with a real zombie).
//! 4. A process that is there prints `<operand>: <cwd>` as one row; the text formatter
//!    (text.rs) renders it with the operand exactly as typed.
//!
//! Lines in argument order, not pid order: the card's §7.1 says "in pid order", but the
//! reference prints in argument order (measured twice, `pwdx 1 99999 77` and
//! `pwdx 99999 77 1`); the reference wins (NOTES.md, known difference 1).

use std::ffi::OsStr;

use gvnix_applet_api::Want;
use gvnix_applet_api::prelude::*;

pub fn run(
    a: &crate::args::PwdxArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        // procps exits inside its option loop (pwdx.c's `case 'h'`/`case 'V'`): the usage or
        // the version line on stdout, exit 0, and no operand is ever read.
        let text = match d {
            crate::args::Display::Help => crate::args::USAGE_TEXT.to_string(),
            crate::args::Display::Version => crate::args::version_text(),
        };
        let _ = io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }
    // procps reads only the `/proc/<pid>/cwd` link: no `stat`, no `status`, no `cmdline`.
    // `Want { lean: true, ..Want::default() }` asks for the same minimum plus the cwd link.
    let want = Want {
        exe: false,
        cwd: true,
        wchan: false,
        lean: true,
    };
    // The field ids, from the stage's schema so the row builder cannot reject a field.
    let s = io.out().schema();
    let present = s
        .present_names()
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>();
    let fields: Vec<(FieldId, String)> = s
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| present.iter().any(|p| p == f.path.as_ref()))
        .map(|(k, f)| (k as FieldId, f.path.to_string()))
        .collect();
    for op in &a.operands {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let typed = OsStr::as_encoded_bytes(op.as_os_str()).to_vec();
        // 1. `check_pid_argument`, where procps checks it: in the operand loop, one operand
        //    at a time, `errx` ending the run at the first failure.
        let pid = match crate::args::check_pid(op.as_os_str()) {
            None => {
                // procps's `errx`: `pwdx: invalid process id: <operand>` on stderr with
                // the operand's own bytes, and the run ends where the operand is met.
                // Written here as bytes rather than as a `RunError::Other`: the operand
                // need not be UTF-8, and the reference prints what it was given (G12
                // round 1, measured: `pwdx $'\xff'` prints the `\xff`, not U+FFFD).
                let mut msg =
                    Vec::with_capacity(b"pwdx: invalid process id: ".len() + typed.len() + 1);
                msg.extend_from_slice(b"pwdx: invalid process id: ");
                msg.extend_from_slice(&typed);
                msg.push(b'\n');
                let _ = io.err().bytes(&msg);
                io.set_failed(1);
                return Ok(io.status());
            }
            Some(p) => p,
        };
        // 2./3. The `cwd` link, only for an operand that names the kernel's own spelling
        //     of a pid (`resolvable_pid`, the one rule `text.rs` uses too): procfs resolves
        //     only the canonical decimal name — no leading zero, no sign, no white space —
        //     so an operand `strtol` took under any other name has no link to read
        //     (measured with a live pid: `0P`, `+P`, `/proc/0P`, `' P'` are all `No such
        //     process`). The process API is never asked: the link simply does not exist.
        //     A pid past `u32::MAX` names no process the API can open; it is the same
        //     `No such process` a vanished pid gets (its `readlink` is an `ENOENT`).
        let found = match crate::args::resolvable_pid(op.as_os_str()) {
            Some(p) if p <= u32::MAX as u64 => ctx.process(p as u32, want),
            _ => Ok(None),
        };
        match found {
            Ok(None) => {
                let _ = io.err().bytes(
                    format!("{}: No such process\n", String::from_utf8_lossy(&typed)).as_bytes(),
                ); // lint: allow(lossy) the operand is echoed as the reference echoes it
                io.set_failed(1);
                continue;
            }
            Ok(Some(info)) => match info.cwd {
                Some(cwd) => {
                    // 4. The row: the pid and the directory. The operand itself rides along
                    //    in the formatter, which prints it as typed.
                    let mut row = io.out().row();
                    for (id, name) in &fields {
                        let v = match name.as_str() {
                            "pid" => Value::U64(pid),
                            "cwd" => Value::from_bytes(cwd.as_os_str().as_encoded_bytes()),
                            _ => Value::Null,
                        };
                        row = row.set(*id, v);
                    }
                    if row.emit() == Flow::Stop {
                        return Ok(Status::OK);
                    }
                }
                // procps's `readlink` arm. A zombie has no `cwd` link at all: its
                // `readlink` is an `ENOENT`, which pwdx.c reports as `ESRCH` —
                // `No such process`, not the denial below (measured with a real zombie,
                // G12 round 1). For the living, the readable case is `EACCES`: another
                // user's process (card §7.3), whose `cwd` the kernel does not show.
                None => {
                    let text = if info.state == 'Z' {
                        "No such process"
                    } else {
                        "Permission denied"
                    };
                    let _ = io
                        .err()
                        .bytes(format!("{}: {text}\n", String::from_utf8_lossy(&typed)).as_bytes()); // lint: allow(lossy) the operand is echoed as the reference echoes it
                    io.set_failed(1);
                }
            },
            Err(e) => {
                // card §6: Linux only; elsewhere `Unsupported` with the message the core
                // prints as `pwdx: <message>`, exit 1.
                if e.kind() == std::io::ErrorKind::Unsupported {
                    return Err(RunError::Other(e.to_string()));
                }
                return Err(RunError::Io(e));
            }
        }
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::run_env;

    /// The whole chain in process (parse, describe, run, the text formatter) over the
    /// fixture tree `tests/fixtures/proc`.
    fn pwdx(args: &[&str]) -> (String, String, i32) {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/proc");
        let out = run_env::<crate::Pwdx>(args, b"", &[("GVNIX_TEST_PROC", root), ("TZ", "UTC")]);
        (
            String::from_utf8_lossy(&out.stdout).into_owned(), // lint: allow(lossy) test output
            String::from_utf8_lossy(&out.stderr).into_owned(), // lint: allow(lossy) test output
            out.code as i32,
        )
    }

    /// The same over `OsString` operands: an operand that is not UTF-8 cannot come
    /// through `run_env`'s `&str` arguments, and `pwdx` echoes such an operand's bytes.
    /// The raw stderr bytes, so the test compares them byte for byte.
    fn pwdx_os(args: &[std::ffi::OsString]) -> (Vec<u8>, Vec<u8>, u8) {
        use std::ffi::OsString;
        use std::io::Write;
        use std::sync::{Arc, Mutex};

        #[derive(Clone, Default)]
        struct Sink(Arc<Mutex<Vec<u8>>>);
        impl Write for Sink {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0
                    .lock()
                    .map_err(|_| std::io::Error::other("poisoned"))?
                    .extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/proc");
        let mut env = std::collections::BTreeMap::new();
        env.insert(OsString::from("GVNIX_TEST_PROC"), OsString::from(root));
        let out = Sink::default();
        let err = Sink::default();
        let applet = gvnix_applet_api::Registration::new::<crate::Pwdx>().applet();
        let mut argv = vec![OsString::from("pwdx")];
        argv.extend(args.iter().cloned());
        let mut ctx = gvnix_applet_api::RunCtx::new(
            std::env::current_dir().unwrap(),
            env,
            1_767_225_600_000_000_000,
            Default::default(),
        );
        let mut io = gvnix_applet_api::StageIo::new(
            Box::new(std::io::empty()),
            Box::new(out.clone()),
            Box::new(err.clone()),
        );
        let code = applet.main(argv, &mut ctx, &mut io);
        let take = |s: Sink| s.0.lock().map(|v| v.clone()).unwrap_or_default();
        (take(out), take(err), code)
    }

    /// docs/applets/pwdx.md §7, the three pitfalls.
    #[test]
    fn the_cards_three_pitfalls() {
        // pitfall 1, on the fixture: found lines in argument order, the missing pid's line
        // on stderr when reached, and exit 1. (The card says "in pid order"; the reference
        // prints in argument order — NOTES.md, known difference 1.)
        assert_eq!(
            pwdx(&["77", "1", "99999"]),
            (
                "77: /srv/build\n1: /\n".to_string(),
                "99999: No such process\n".to_string(),
                1
            )
        );
        // pitfall 2: `self` is not a pid
        let (o, e, c) = pwdx(&["self"]);
        assert_eq!(o, "");
        assert!(e.ends_with("invalid process id: self\n"), "{e:?}");
        assert_eq!(c, 1);
        // pitfall 3: a process whose cwd cannot be read (the fixture's pid 500 has no
        // `cwd` link, as another user's process does not)
        assert_eq!(
            pwdx(&["500"]),
            (String::new(), "500: Permission denied\n".to_string(), 1)
        );
    }

    #[test]
    fn the_operand_is_echoed_as_typed_and_the_order_is_its_own() {
        // the `/proc/` prefix, duplicates: the operand is written back as typed (the prefix
        // on), one line per occurrence, in argument order (measured on the reference). Only
        // the kernel's own spelling of the pid resolves — see the next test for `077` and
        // the other spellings `strtol` takes but procfs does not.
        assert_eq!(
            pwdx(&["/proc/1", "77", "1", "1"]),
            (
                "/proc/1: /\n77: /srv/build\n1: /\n1: /\n".to_string(),
                String::new(),
                0
            )
        );
    }

    #[test]
    fn only_the_kernels_own_spelling_of_a_pid_resolves() {
        // `check_pid` takes what glibc's `strtol` takes, but procfs resolves only the
        // canonical decimal name — no leading zero, no sign, no white space — so `077`,
        // `+77`, `/proc/077` and ` 77` name no link and the reference answers
        // `<operand>: No such process` on stderr, exit 1 (measured on the host with a
        // live pid, in every one of these shapes); no process API is asked.
        assert_eq!(
            pwdx(&["077", "+77", "/proc/077", " 77"]),
            (
                String::new(),
                "077: No such process\n+77: No such process\n/proc/077: No such process\n 77: No such process\n"
                    .to_string(),
                1
            )
        );
        // and the canonical spellings still resolve, prefixed or not
        assert_eq!(
            pwdx(&["77", "/proc/77"]),
            (
                "77: /srv/build\n/proc/77: /srv/build\n".to_string(),
                String::new(),
                0
            )
        );
    }

    #[test]
    fn a_zombie_has_no_cwd_and_says_no_such_process() {
        // the fixture's pid 600: `stat` says `Z` and there is no `cwd` link, the shape a
        // zombie has (measured with a real one). The reference's `readlink` of a zombie's
        // `cwd` is an ENOENT, which pwdx.c reports as ESRCH: `No such process`, not the
        // `Permission denied` an unreadable cwd of a living process gets.
        assert_eq!(
            pwdx(&["600"]),
            (String::new(), "600: No such process\n".to_string(), 1)
        );
    }

    #[test]
    fn an_invalid_operand_ends_the_run_where_it_is_met() {
        // pwdx.c checks each operand in the loop: the lines before it stay, the run ends at
        // the bad one, and the operands after it are never read (measured, card §7.2).
        let (o, e, c) = pwdx(&["77", "self", "1"]);
        assert_eq!(o, "77: /srv/build\n");
        assert!(e.ends_with("invalid process id: self\n"), "{e:?}");
        assert_eq!(c, 1);
        // and the very first operand being bad leaves nothing on stdout
        let (o, e, c) = pwdx(&["self", "77"]);
        assert_eq!(o, "");
        assert!(e.ends_with("invalid process id: self\n"), "{e:?}");
        assert_eq!(c, 1);
    }

    #[test]
    fn the_mixed_pitfall_1_is_one_line_per_stream_in_argument_order() {
        // the whole §7.1 shape, with a denied pid in the middle of it
        assert_eq!(
            pwdx(&["500", "77", "99999", "1"]),
            (
                "77: /srv/build\n1: /\n".to_string(),
                "500: Permission denied\n99999: No such process\n".to_string(),
                1
            )
        );
    }

    #[test]
    fn the_help_and_version_options_print_their_text() {
        let (o, e, c) = pwdx(&["-h"]);
        assert_eq!(
            (o.as_str(), e.as_str(), c),
            (crate::args::USAGE_TEXT, "", 0)
        );
        let (o, e, c) = pwdx(&["-V"]);
        assert_eq!(
            (o.as_str(), e.as_str(), c),
            (crate::args::version_text().as_str(), "", 0)
        );
        // no operand at all: the usage on stderr and exit 1, nothing on stdout
        let (o, e, c) = pwdx(&[]);
        assert_eq!((o.as_str(), c), ("", 1));
        assert!(e.ends_with("pwdx(1).\n"), "{e:?}");
    }

    #[test]
    fn an_invalid_operand_prints_its_own_bytes() {
        // procps' `errx` prints the operand's own bytes: `pwdx $'\xff'` is
        // `pwdx: invalid process id: \xff` on stderr, exit 1, not a lossy U+FFFD
        // (measured on the reference with a non-UTF-8 operand).
        use std::os::unix::ffi::OsStringExt;
        let bad = std::ffi::OsString::from_vec(vec![0xff]);
        let (o, e, c) = pwdx_os(std::slice::from_ref(&bad));
        assert!(o.is_empty(), "{}", String::from_utf8_lossy(&o));
        assert_eq!(e, b"pwdx: invalid process id: \xff\n".to_vec());
        assert_eq!(c, 1);
        // and the run ends at the bad operand, as `errx` does: the line before it stays
        let (o, e, c) = pwdx_os(&[std::ffi::OsString::from("77"), bad]);
        assert_eq!(o, b"77: /srv/build\n".to_vec());
        assert_eq!(e, b"pwdx: invalid process id: \xff\n".to_vec());
        assert_eq!(c, 1);
    }

    #[test]
    fn a_pid_past_u32_max_names_no_process() {
        // a `long` the API cannot open is the same `No such process` a vanished pid is
        // (its `readlink` would be an `ENOENT`), not an invalid operand (measured: the
        // reference answers `No such process` for `9223372036854775807`).
        assert_eq!(
            pwdx(&["4294967296"]),
            (
                String::new(),
                "4294967296: No such process\n".to_string(),
                1
            )
        );
    }

    #[test]
    fn a_refused_spelling_binds_no_row_to_the_next_operand() {
        // G12 round 2: an operand refused for its spelling names no pid for the formatter
        // either, so it never takes the row of another spelling of the same pid (measured
        // on the reference: `pwdx 077 77` prints `77: <cwd>`, not `077: <cwd>`).
        assert_eq!(
            pwdx(&["077", "77"]),
            (
                "77: /srv/build\n".to_string(),
                "077: No such process\n".to_string(),
                1
            )
        );
        assert_eq!(
            pwdx(&["77", "+77", "/proc/77"]),
            (
                "77: /srv/build\n/proc/77: /srv/build\n".to_string(),
                "+77: No such process\n".to_string(),
                1
            )
        );
    }

    #[test]
    fn the_rows_bind_to_their_operands_even_with_errors_between() {
        // the formatter pairing, over the fixture: 500 is denied and 99999 is not there, and
        // neither makes a row, so the two rows that remain take the operands that name them —
        // in pid order and with the operand's own spelling, not by position.
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/proc");
        let out = run_env::<crate::Pwdx>(
            &["500", "77", "99999", "1"],
            b"",
            &[("GVNIX_TEST_PROC", root), ("TZ", "UTC")],
        );
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"77: /srv/build\n1: /\n".to_vec());
        assert_eq!(
            out.stderr,
            b"500: Permission denied\n99999: No such process\n".to_vec()
        );
        // `/proc/77` names pid 77 and is bound to its own row, printed as typed
        let out = run_env::<crate::Pwdx>(
            &["/proc/77"],
            b"",
            &[("GVNIX_TEST_PROC", root), ("TZ", "UTC")],
        );
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"/proc/77: /srv/build\n".to_vec());
    }
}
