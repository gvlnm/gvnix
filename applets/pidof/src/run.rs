//! One snapshot of the process table, one search per operand, the pids in killall5's order
//! (docs/applets/pidof.md §4, §7). The text is [`crate::text::PdText`]'s.
//!
//! killall5's `main_pidof` is the shape of this file: the options and their messages first
//! (killall5.c:941-1011), `readproc` once (1029), then one pass per operand with the omits
//! and `-s` applied to its queue (1033-1080), and the exit status `first ? 1 : 0` (1085).

use std::ffi::OsStr;
use std::path::Path;

use crate::actions::{self, Operand};
use crate::args::{Display, PidofArgs};
use crate::matcher::{self, Env};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{CanonMode, Want};

pub fn run(a: &PidofArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // killall5's `nsyslog` (killall5.c:909-925) sent the illegal-`-o` notes to stderr when it
    // ran on a terminal and to the system log otherwise; `parse` decided which, and what is
    // left is to write them (docs/applets/pidof.md §7.1).
    for m in &a.messages {
        let _ = io.err().bytes(m);
    }

    if let Some(Display::Help) = a.display {
        // killall5 leaves its option loop here (`pidof_usage(); exit(0);`): no operand check,
        // no process table, and nothing else is read.
        let _ = io.out().bytes(crate::args::USAGE.as_bytes());
        return Ok(io.status());
    }

    let want = Want {
        // The executable is only ever read by a path operand's comparison (killall5.c:762,
        // 792), and reading it costs a link read per process.
        exe: a.wants_exe(),
        // killall5's `readproc` reads `stat` and `cmdline` and nothing else; so does a lean
        // read (api-0.105): pid, ppid, state, comm and args are all pidof uses.
        ..Want::LEAN
    };
    let snap = ctx.processes(want).map_err(|e| {
        if e.kind() == std::io::ErrorKind::Unsupported {
            // Spec card §6: off Linux and Android there is no process table. killall5 has no
            // such case (it is Linux-only), so the text is gvnix's own; the code is pidof's
            // one failure code, the 1 of `exit (first ? 1 : 0)`.
            RunError::Other(e.to_string())
        } else {
            RunError::Io(e)
        }
    })?;

    // killall5.c:793-797, the branch a path operand takes for a process whose `exe` link
    // cannot be read: as root it stops, as anyone else it name-matches instead. Only a path
    // operand reaches that branch (`matcher::path_decide` returns before it for a name), so the
    // `&&` keeps the `getuid`/`getgid`/`getgroups` round off a search of names — which is what
    // the G10 row (`pidof sh`) is.
    let root = a.wants_exe() && ctx.process_ids().map(|ids| ids.uid == 0).unwrap_or(false);
    let env = Env {
        scripts: a.scripts,
        zombies: a.zombies,
        root,
    };
    let plist = matcher::scanned(&snap.procs, &env);
    let operands = resolve(a, ctx);

    // killall5.c:975: `-o %PPID` is `getppid()`, read while the options are parsed.
    let parent = ctx
        .own_pid()
        .and_then(|me| snap.procs.iter().find(|p| p.pid == me))
        .map(|p| p.ppid);

    let hits = actions::pids(a, &operands, &plist, &env, parent);
    if hits.is_empty() {
        // killall5.c:1085, `exit (first ? 1 : 0)` with nothing printed.
        return Ok(Status::code(1));
    }

    let s = crate::schema::PIDOF::schema();
    let present: Vec<String> = io
        .out()
        .schema()
        .present_names()
        .iter()
        .map(|p| p.to_string())
        .collect();
    let fields: Vec<(FieldId, String)> = s
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| present.iter().any(|p| p == f.path.as_ref()))
        .map(|(k, f)| (k as FieldId, f.path.to_string()))
        .collect();
    for h in &hits {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let mut row = io.out().row();
        for (id, name) in &fields {
            let v = match name.as_str() {
                "pid" => Value::U64(u64::from(h.pid)),
                "comm" => Value::Str(h.comm.into()),
                // The operand, as its bytes. killall5 never decodes a name; a `Str` field can
                // only hold text, so a name that is not UTF-8 rides along lossily.
                "program" => Value::Str(String::from_utf8_lossy(h.program).into_owned().into()), // lint: allow(lossy)
                _ => Value::Null,
            };
            row = row.set(*id, v);
        }
        if row.emit() == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    Ok(io.status())
}

/// killall5.c:743-746: `realpath` on the operands that start with `/`, and on nothing else.
/// A failure leaves `real` empty, which is killall5's `dostat` staying 0: the operand is then
/// compared to the executables as written. The core's canonicalize is the same call, and its
/// policy refusal is the same kind of failure — an operand the stage may not look at resolves
/// to nothing, as `realpath` of a path that cannot be stat'd does.
fn resolve(a: &PidofArgs, ctx: &RunCtx) -> Vec<Operand> {
    a.programs
        .iter()
        .map(|p| {
            let prog = OsStr::as_encoded_bytes(p.as_os_str()).to_vec();
            let real = if prog.first() == Some(&b'/') {
                ctx.fs()
                    .canonicalize(Path::new(p), CanonMode::Existing)
                    .ok()
                    .map(|r| r.as_os_str().as_encoded_bytes().to_vec())
            } else {
                None
            };
            Operand { prog, real }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::ProcInfo;
    use gvnix_applet_api::testing::run_env;

    /// The whole chain in process (parse, describe, run, the text formatter) over the
    /// fixture tree `tests/fixtures/proc` (its values: tests/tools/make_fixture.py).
    fn pidof(args: &[&str]) -> (String, String, i32) {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/proc");
        let out = run_env::<crate::Pidof>(
            args,
            b"",
            &[
                ("GVNIX_TEST_PROC", root),
                ("GVNIX_TEST_NOW", "2026-01-02T00:01:40Z"),
                ("GVNIX_TEST_IDS", "1000 1000 1000 1000"),
                ("TZ", "UTC"),
            ],
        );
        (
            String::from_utf8_lossy(&out.stdout).into_owned(), // lint: allow(lossy) test output
            String::from_utf8_lossy(&out.stderr).into_owned(), // lint: allow(lossy) test output
            out.code as i32,
        )
    }

    /// The pids of a run that found something, and nothing else.
    fn pids(args: &[&str]) -> Vec<String> {
        let (o, e, c) = pidof(args);
        assert_eq!((e.as_str(), c), ("", 0), "{args:?} gave {o:?} {e:?}");
        o.split([' ', '\n'])
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// `docs/applets/pidof.md` §8, the eight required cases of the card.
    #[test]
    fn the_cards_eight_cases() {
        // pidof-name: several matches, youngest first (killall5 builds its queue by
        // prepending to it, killall5.c:605-606).
        assert_eq!(pids(&["sleep"]), ["142", "80"]);
        // pidof-single
        assert_eq!(pids(&["-s", "sleep"]), ["142"]);
        // pidof-sep
        assert_eq!(pidof(&["-d", ",", "sleep"]).0, "142,80\n");
        // pidof-omit
        assert_eq!(pids(&["-o", "142", "sleep"]), ["80"]);
        // pidof-script
        assert_eq!(pids(&["-x", "backup.sh"]), ["140"]);
        // pidof-path
        assert_eq!(pids(&["/usr/bin/sleep"]), ["142", "80"]);
        // pidof-none
        assert_eq!(pidof(&["nosuchprogram"]), (String::new(), String::new(), 1));
        // pidof-quiet
        assert_eq!(pidof(&["-q", "sleep"]), (String::new(), String::new(), 0));
    }

    #[test]
    fn a_renamed_process_is_found_under_its_new_name_only() {
        // card §7.2, and measured: pid 90 is started as `/usr/lib/worker`, so `worker` finds
        // it by the last component of its first word; the fixture's pid 143 is a process that
        // rewrote its title, and `my worker pool` finds it whole.
        assert_eq!(pids(&["worker"]), ["143", "90"]);
        assert_eq!(pids(&["my worker pool"]), ["143"]);
        assert_eq!(pidof(&["--", "/usr/lib/worker"]).0, "90\n");
    }

    #[test]
    fn zombies_are_left_out_and_stopped_processes_are_not() {
        // killall5.c:594-596 skips only `Z`. pid 142 is stopped, pid 81 a zombie whose command
        // line is empty, so `-z` reaches it through its `/proc/<pid>/stat` name (852-859).
        assert_eq!(pids(&["sleep"]), ["142", "80"]);
        assert_eq!(pidof(&["-z", "sleep"]).0, "142 81 80\n");
    }

    #[test]
    fn a_deleted_binary_is_still_found_by_its_path() {
        // card §7.2, measured: killall5.c:798-812 lets the operand be a prefix of the
        // executable when what follows is exactly `" (deleted)"`.
        assert_eq!(pids(&["/tmp/gone"]), ["141"]);
        assert_eq!(pidof(&["gone"]).0, "141\n");
    }

    #[test]
    fn a_login_shell_answers_to_its_name_and_to_its_dash() {
        // pid 50 is `-bash` with the kernel name `bash` (killall5.c:864-870).
        assert_eq!(pids(&["bash"]), ["50"]);
        assert_eq!(pids(&["--", "-bash"]), ["50"]);
    }

    #[test]
    fn a_kernel_thread_has_only_its_stat_name() {
        // pid 2 has no command line and no executable (killall5.c:852-859).
        assert_eq!(pids(&["kthreadd"]), ["2"]);
        // and a path operand that is not one is treated as a name by someone who is not root
        // (killall5.c:793-797); GVNIX_TEST_IDS above is uid 1000.
        assert_eq!(pids(&["/sbin/kthreadd"]), ["2"]);
    }

    #[test]
    fn the_last_component_of_an_operand_is_a_name_too() {
        // killall5.c:749-753 computes `s = basename(prog)`; `/aaa/foo` matching `/bbb/foo` is
        // the trap its own comment warns about, and the trap is real.
        assert_eq!(pids(&["/opt/averyverylongname/bin/run"]), ["95"]);
        assert_eq!(pids(&["run"]), ["95"]);
        // the directory part of the path is not a name at all.
        assert_eq!(
            pidof(&["averyverylongname"]),
            (String::new(), String::new(), 1)
        );
    }

    #[test]
    fn omit_percent_ppid_omits_the_parent_of_this_process() {
        // killall5.c:975 (`getppid()`); the fixture's `self` is pid 50, whose parent is 1.
        assert_eq!(pids(&["init"]), ["1"]);
        assert_eq!(
            pidof(&["-o", "%PPID", "init"]),
            (String::new(), String::new(), 1)
        );
        // and the parent of the whole table omits nothing: pid 1 has no parent in the tree, so
        // `%PPID` of a process whose parent is 0 omits 0, which no process has.
        assert_eq!(pids(&["-o", "0", "init"]), ["1"]);
    }

    #[test]
    fn an_illegal_omit_value_says_nothing_without_a_terminal() {
        // killall5.c:991-995 reported it and went on; the note went to the system log here
        // (tests::parsed covers the terminal wording, args.rs).
        assert_eq!(
            pidof(&["-o", "abc", "-o", "142", "sleep"]),
            ("80\n".into(), String::new(), 0)
        );
    }

    #[test]
    fn an_unknown_option_says_nothing_without_a_terminal_either() {
        // killall5.c:954-958, then `exit (1)`.
        assert_eq!(pidof(&["-Q", "sleep"]), (String::new(), String::new(), 1));
        assert_eq!(pidof(&["--version"]), (String::new(), String::new(), 1));
        // no operand at all: killall5 finds nothing, so 1, with no message of its own.
        assert_eq!(pidof(&[]), (String::new(), String::new(), 1));
    }

    #[test]
    fn help_is_the_sysvinit_text() {
        let (o, e, c) = pidof(&["-h"]);
        assert_eq!((e.as_str(), c), ("", 0));
        assert_eq!(o, crate::args::USAGE);
    }

    #[test]
    fn percent_ppid_reads_the_parent_of_the_running_self() {
        // The real parent, not the fixture's: a `%PPID` whose number is not in the table omits
        // nothing, which is what killall5 does with any omit no process matches.
        let a = crate::args::parse_words(&["-o", "%PPID", "init"]);
        let operands = vec![Operand {
            prog: b"init".to_vec(),
            real: None,
        }];
        let env = Env::default();
        let procs = vec![ProcInfo {
            pid: 1,
            state: 'S',
            comm: "systemd".into(),
            args: vec!["/sbin/init".into()],
            ..Default::default()
        }];
        let plist = matcher::scanned(&procs, &env);
        let found = |parent: Option<u32>| {
            actions::pids(&a, &operands, &plist, &env, parent)
                .into_iter()
                .map(|h| h.pid)
                .collect::<Vec<_>>()
        };
        assert_eq!(found(None), vec![1]);
        assert_eq!(found(Some(7)), vec![1]);
        assert_eq!(found(Some(1)), Vec::<u32>::new());
    }
}
