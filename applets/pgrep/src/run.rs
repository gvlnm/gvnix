//! `pgrep`: one snapshot, the shared matcher, one row of `proc.process@1` per match in pid
//! order (docs/applets/pgrep.md §4, §7). The text is [`text::PgText`]'s.
//!
//! Nothing is printed and the exit status is 1 when no process matches (procps `main`'s
//! `return !num;`, pgrep.c:1197) — with `-c` the count `0` is printed first.

use std::collections::HashMap;

use crate::args::{Display, PgrepArgs};
use crate::matcher::{self, Matcher, OwnIds};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::procs::{Names, process_values};
use gvnix_applet_api::{ProcInfo, Want};

pub fn run(a: &PgrepArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        // procps prints these from inside its option loop and exits 0 there (pgrep.c:
        // 971-974, 1082-1084): no criteria check, no snapshot, no pattern.
        let text = match d {
            Display::Help => crate::args::USAGE_TEXT.to_string(),
            Display::Version => crate::args::version_text(),
        };
        let _ = io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }
    if let Some(msg) = &a.signal_error {
        // An unknown `--signal` value: pgrep.c:922-924 writes the message with a plain
        // `fprintf`, not `xerrx`, so it carries no `pgrep: ` prefix, and no newline of its
        // own — the one the reference output shows is USAGE_HEADER's leading one. `usage
        // ('?')` then writes the usage to stderr and exits `EXIT_USAGE` (2). The core
        // renders a `UsageError` as `pgrep: <message>` plus the hint (04 §5), which would
        // add a prefix pgrep does not have, so the text is printed here and nothing else of
        // the run happens — no criteria check, no pattern, no process table (review 0.1.1,
        // finding 4; `gvnix pgrep --signal BOGUS x`, measured against procps-ng 4.0.4).
        let _ = io
            .err()
            .bytes(format!("{msg}{}", crate::args::USAGE_TEXT).as_bytes());
        return Ok(Status::code(2));
    }
    let present: Vec<String> = io
        .out()
        .schema()
        .present_names()
        .iter()
        .map(|s| s.to_string())
        .collect();
    let has = |n: &str| present.iter().any(|p| p == n);
    // `exe`, `cwd` and `wchan` cost a link read each, so they are asked for only when the
    // query names them (02 §2.4 rule 4, projection pushdown) — as applets/ps/src/run.rs does
    // it. pgrep's own columns never name them, so a plain `pgrep foo` still reads nothing
    // but the process table (review 0.1.1, finding 1).
    let want = Want {
        exe: has("exe"),
        cwd: has("cwd"),
        wchan: has("wchan"),
        lean: false,
    };
    let snap = ctx.processes(want).map_err(|e| {
        if e.kind() == std::io::ErrorKind::Unsupported {
            // spec card §6: no process table is pgrep's `EXIT_FATAL` (3), which the core
            // reports as `pgrep: <message>`.
            RunError::Other(e.to_string())
        } else {
            RunError::Io(e)
        }
    })?;
    let own = ctx.own_pid();
    // `-g 0` and `-s 0` mean our own group and session (pgrep.c:419, 431).
    let own_ids = own
        .and_then(|me| snap.procs.iter().find(|p| p.pid == me))
        .map(|p| OwnIds {
            pgid: i64::from(p.pgid),
            sid: i64::from(p.sid),
        });
    // procps resolves the account names in its option loop, in `conv_uid`/`conv_gid`; a
    // name it cannot find is its message and `exit (EXIT_USAGE)` from `split_list`
    // (pgrep.c:386-390, 403-407, 283) — measured: `pgrep: invalid user name: nosuchuser`,
    // no usage text, status 2.
    let sel = match matcher::resolve(&a.query, own_ids, &mut |kind, word| match kind {
        matcher::NameKind::Group => ctx
            .group_by_name(word)
            .ok()
            .flatten()
            .map(|g| i64::from(g.gid)),
        _ => ctx
            .passwd_by_name(word)
            .ok()
            .flatten()
            .map(|u| i64::from(u.uid)),
    }) {
        Ok(s) => s,
        Err(msg) => {
            let _ = io.err().bytes(format!("pgrep: {msg}\n").as_bytes());
            return Ok(Status::code(2));
        }
    };
    // The pattern was compiled once already, in `parse()`, to get the error ordering right
    // (pgrep.c:1109 before 686); that value is dropped with the parse, so compile it again
    // here. `Err` is unreachable: the same pattern compiled there.
    let re = a
        .query
        .compile()
        .map_err(|e| RunError::Other(format!("regex error: {e}")))?;
    let m = Matcher::new(a.query.clone(), Some(re), sel);
    let refs: Vec<&ProcInfo> = snap.procs.iter().collect();
    let rows = m.rows(&refs, own);

    // pgrep.c:808-812, at the end of `select_procs` and so before any output: a plain
    // pattern longer than the kernel's 15-byte name can only match the whole command line.
    if rows.is_empty() && a.query.warns_long_pattern() {
        let _ = io
            .err()
            .bytes(format!("pgrep: {}\n", matcher::Query::LONG_NAME_WARNING).as_bytes());
    }

    let schema = gvnix_applet_api::procs::PROCESS::schema();
    let ids: Vec<(FieldId, usize)> = schema
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| has(f.path.as_ref()))
        .map(|(k, _)| (k as FieldId, k))
        .collect();
    let lookups = (has("user"), has("group"), has("euser"), has("egroup"));
    let mut names = NameCache::default();
    for p in &rows {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let n = names.of(p, lookups, ctx);
        let values = process_values(&snap, p, &n);
        let mut row = io.out().row();
        for (id, k) in &ids {
            row = row.set(*id, values[*k].clone());
        }
        if row.emit() == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    if rows.is_empty() {
        return Ok(Status::code(1));
    }
    Ok(io.status())
}

/// The account names of the `Lookup` fields a query asked for, once per id. pgrep's own
/// output never needs them; `--select`/`--sql` over these rows can.
#[derive(Default)]
struct NameCache {
    users: HashMap<u32, Option<String>>,
    groups: HashMap<u32, Option<String>>,
}

impl NameCache {
    fn user(&mut self, id: u32, ctx: &RunCtx) -> Option<String> {
        self.users
            .entry(id)
            .or_insert_with(|| ctx.passwd_by_uid(id).ok().flatten().map(|p| p.name))
            .clone()
    }

    fn group(&mut self, id: u32, ctx: &RunCtx) -> Option<String> {
        self.groups
            .entry(id)
            .or_insert_with(|| ctx.group_by_gid(id).ok().flatten().map(|g| g.name))
            .clone()
    }

    fn of(
        &mut self,
        p: &ProcInfo,
        (u, g, eu, eg): (bool, bool, bool, bool),
        ctx: &RunCtx,
    ) -> Names {
        Names {
            user: u.then(|| self.user(p.uid, ctx)),
            group: g.then(|| self.group(p.gid, ctx)),
            euser: eu.then(|| self.user(p.euid, ctx)),
            egroup: eg.then(|| self.group(p.egid, ctx)),
        }
    }
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::run_env;

    /// The whole chain in process (parse, describe, run, the text formatter) over the
    /// fixture tree `tests/fixtures/proc` (its values: tests/tools/make_fixture.py). The
    /// fixture is the one `ps` documents: eight processes, fixed ids, start times and
    /// accounts, so every expectation here is exact.
    fn pgrep(args: &[&str]) -> (String, String, i32) {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/proc");
        let pw = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/passwd");
        let gr = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/group");
        let out = run_env::<crate::Pgrep>(
            args,
            b"",
            &[
                ("GVNIX_TEST_PROC", root),
                ("GVNIX_TEST_NOW", "2026-01-02T00:01:40Z"),
                ("GVNIX_TEST_PASSWD", pw),
                ("GVNIX_TEST_GROUP", gr),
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

    /// The pids pgrep listed, and nothing else.
    fn pids(args: &[&str]) -> Vec<String> {
        let (o, e, c) = pgrep(args);
        assert_eq!((e.as_str(), c), ("", 0), "{args:?}");
        o.split_whitespace().map(str::to_string).collect()
    }

    /// Nothing matched: stdout is empty and the status is 1 (procps' `return !num;`,
    /// pgrep.c:1197). The answer is stderr, which is empty except for the long-name
    /// warning (pgrep.c:808-812).
    fn none(args: &[&str]) -> String {
        let (o, e, c) = pgrep(args);
        assert_eq!((o.as_str(), c), ("", 1), "{args:?}");
        e
    }

    #[test]
    fn a_name_pattern_lists_the_pids_in_order() {
        // `sleep` is a substring of the kernel names `sleep` (80) and the zombie 81, and of
        // nothing else in the fixture.
        assert_eq!(pids(&["sleep"]), ["80", "81"]);
        let (o, e, c) = pgrep(&["nosuchprocess"]);
        assert_eq!((o.as_str(), e.as_str(), c), ("", "", 1));
    }

    #[test]
    fn the_rows_are_the_pid_alone_by_default() {
        let (o, _, _) = pgrep(&["agent"]);
        assert_eq!(o, "120\n");
    }

    #[test]
    fn list_name_and_list_full_add_the_name_after_the_pid() {
        let (o, _, _) = pgrep(&["-l", "slee"]);
        assert_eq!(o, "80 sleep\n81 sleep\n");
        let (o, _, _) = pgrep(&["-a", "worker"]);
        assert_eq!(o, "90 /usr/lib/worker --threads 4\n");
        // a process with no command line is bracketed, as procps' CMDLINE is, and a
        // zombie's with ` <defunct>` (escape_command, library/escape.c:130-157)
        let (o, _, _) = pgrep(&["-a", "-f", r"\[kthreadd\]"]);
        assert_eq!(o, "2 [kthreadd]\n");
        let (o, _, _) = pgrep(&["-a", "-x", "sleep"]);
        assert_eq!(o, "80 sleep 600\n81 [sleep] <defunct>\n");
    }

    #[test]
    fn list_full_wins_over_list_name_in_either_order() {
        // review 0.1.1, finding 2: procps keeps `-l` and `-a` in two variables but chooses
        // the printed string with `if (opt_longlong)` alone (pgrep.c:745-749), so the
        // command line is printed whichever order they came in. Measured with
        // `cargo xtask gnu-run pgrep -- -l -a -f .` and `-- -a -l -f .`.
        for flags in [&["-l", "-a"][..], &["-a", "-l"][..]] {
            let (o, _, _) = pgrep(&[flags, &["slee"]].concat());
            assert_eq!(o, "80 sleep 600\n81 [sleep] <defunct>\n", "{flags:?}");
        }
    }

    #[test]
    fn full_matches_the_command_line_and_a_name_only_the_name() {
        assert_eq!(pids(&["-f", "sleep 600"]), ["80"]);
        assert_eq!(pids(&["-f", "threads"]), ["90"]);
        // `/opt/averyverylongname/bin/run` is not in the kernel name, which is 15 bytes;
        // the warning that goes with that pattern is the long-name test's.
        let _ = none(&["averyverylongname"]);
        assert_eq!(pids(&["-f", "averyverylongname"]), ["95"]);
    }

    #[test]
    fn a_newline_in_an_argument_prints_as_a_space_and_a_tab_as_a_question() {
        // review 0.1.1, finding 3: the newline is a space by the time procps has read the
        // file (readproc.c:1089), the tab is a control character and escapes to `?`
        // (escape.c). The fixture's 95 carries both (tests/tools/make_fixture.py).
        let (o, _, _) = pgrep(&["-a", "avery"]);
        assert_eq!(
            o,
            "95 /opt/averyverylongname/bin/run --with arguments that?need escaping two lines\n"
        );
    }

    #[test]
    fn exact_needs_the_whole_name() {
        assert_eq!(pids(&["-x", "sleep"]), ["80", "81"]);
        assert_eq!(none(&["-x", "slee"]), "");
        assert_eq!(pids(&["-fx", "/usr/lib/worker --threads 4"]), ["90"]);
    }

    #[test]
    fn ignore_case_and_the_delimiter_and_inverse() {
        assert_eq!(pids(&["-i", "SLEEP"]), ["80", "81"]);
        let (o, _, _) = pgrep(&["-d", ",", "slee"]);
        assert_eq!(o, "80,81\n");
        // `-v` keeps everything but the matches, in pid order; the fixture's 50 is the
        // process pgrep is (tests/fixtures/proc/self), so it is never listed.
        assert_eq!(
            pids(&["-v", "sleep", "-d", " "]),
            ["1", "2", "90", "95", "120"]
        );
    }

    #[test]
    fn count_prints_the_number_of_matches() {
        for (args, want) in [
            (&["-c", "sleep"][..], "2\n"),
            (&["-c", "nosuch"][..], "0\n"),
        ] {
            let (o, _, _) = pgrep(args);
            assert_eq!(o, want, "{args:?}");
        }
        let (o, e, c) = pgrep(&["-c", "nosuch"]);
        assert_eq!((o.as_str(), e.as_str(), c), ("0\n", "", 1));
        // `-c` with `-n` counts the one it kept
        let (o, _, c) = pgrep(&["-c", "-n", "sleep"]);
        assert_eq!((o.as_str(), c), ("1\n", 0));
    }

    #[test]
    fn newest_and_oldest_take_one_process() {
        // 81 started at 700100 ticks, 80 at 700000
        assert_eq!(pids(&["-n", "sleep"]), ["81"]);
        assert_eq!(pids(&["-o", "sleep"]), ["80"]);
    }

    #[test]
    fn the_selection_criteria_narrow_the_set() {
        // parents: 50's children are 80, 81 and 95
        assert_eq!(pids(&["-P", "50"]), ["80", "81", "95"]);
        // process groups and sessions: 50, 80, 81 and 95 share session 50; group 50 is
        // only 50 itself, which is the process pgrep is (fixtures/proc/self)
        assert_eq!(pids(&["-g", "80"]), ["80"]);
        assert_eq!(pids(&["-s", "50"]), ["80", "81", "95"]);
        assert_eq!(pids(&["-s", "1"]), ["1"]);
        // accounts, by name and by number (tests/fixtures/passwd and …/group)
        assert_eq!(pids(&["-u", "root"]), ["1", "2", "90"]);
        assert_eq!(pids(&["-U", "1001"]), ["120"]);
        assert_eq!(pids(&["-U", "ubuntu"]), ["80", "81", "95"]);
        assert_eq!(pids(&["-G", "root"]), ["1", "2", "90"]);
        // a terminal is named as procps names it: 34816 is pts/0, no terminal is `?`
        assert_eq!(pids(&["-t", "pts/0"]), ["80", "81", "95"]);
        assert_eq!(pids(&["-t", "?"]), ["1", "2", "90", "120"]);
        // the lists are ored within an option and anded across options
        assert_eq!(pids(&["-P", "1,50"]), ["80", "81", "90", "95", "120"]);
        assert_eq!(pids(&["-P", "50", "-x", "sleep"]), ["80", "81"]);
    }

    #[test]
    fn an_unknown_account_is_procps_message_and_exit_two() {
        // `conv_uid`'s `xwarnx` and `split_list`'s `exit (EXIT_USAGE)` (pgrep.c:386-390,
        // 283): the line, status 2, and no usage text. Measured with
        // `cargo xtask gnu-run pgrep -- -u nosuchuser x`.
        let (o, e, c) = pgrep(&["-u", "nosuchuser", "sh"]);
        assert_eq!(
            (o.as_str(), e.as_str(), c),
            ("", "pgrep: invalid user name: nosuchuser\n", 2)
        );
        let (_, e, c) = pgrep(&["-G", "nosuchgroup", "sh"]);
        assert_eq!(
            (e.as_str(), c),
            ("pgrep: invalid group name: nosuchgroup\n", 2)
        );
    }

    #[test]
    fn an_unknown_signal_is_the_message_and_the_usage_with_no_prefix() {
        // review 0.1.1, finding 4. Unlike the account names above, pgrep writes this one
        // with a plain `fprintf` (pgrep.c:922), so it carries no `pgrep: `; `usage ('?')`
        // follows it on stderr and exits 2. Measured with
        // `cargo xtask gnu-run pgrep -- --signal BOGUS x`.
        let (o, e, c) = pgrep(&["--signal", "BOGUS", "x"]);
        assert_eq!((o.as_str(), c), ("", 2));
        assert!(
            e.starts_with("Unknown signal \"BOGUS\".\nUsage:\n pgrep [options] <pattern>\n"),
            "{e}"
        );
        assert!(!e.contains("pgrep: "), "{e}");
        assert!(e.ends_with("For more details see pgrep(1).\n"), "{e}");
        // Nothing after `--signal` is read, and no pattern is matched. Where the core's own
        // option check fails later (`-Q`), api-0.80 puts the applet's error first, and the
        // core prefixes it: the message is procps', the `pgrep: ` is the core's, and
        // CONTRACT_REQUEST.md asks for a usage error it prints raw.
        let (_, e, c) = pgrep(&["--signal", "BOGUS", "-Q"]);
        assert_eq!(
            (c, e.starts_with("pgrep: Unknown signal \"BOGUS\".\n")),
            (2, true)
        );
    }

    #[test]
    fn a_long_name_pattern_is_procps_warning() {
        let (o, e, c) = pgrep(&["averyverylongname"]);
        assert_eq!((o.as_str(), c), ("", 1));
        assert_eq!(
            e.lines().next().unwrap(),
            "pgrep: pattern that searches for process name longer than 15 characters will result in zero matches"
        );
        assert_eq!(
            e.lines().nth(1).unwrap(),
            "Try `pgrep -f' option to match against the complete command line."
        );
        // with `-f`, or with a regex metacharacter, procps says nothing (is_long_match)
        let (_, e, _) = pgrep(&["-f", "averyverylongname"]);
        assert_eq!(e, "");
        let (_, e, c) = pgrep(&["[a]veryverylongname"]);
        assert_eq!((e.as_str(), c), ("", 1));
    }

    #[test]
    fn no_criteria_and_a_bad_option_are_the_usage_text_exit_two() {
        for args in [&["-c"][..], &[]] {
            let (o, e, c) = pgrep(args);
            assert_eq!((o.as_str(), c), ("", 2), "{args:?}");
            assert_eq!(
                e,
                "pgrep: no matching criteria specified\nTry `pgrep --help' for more information.\n",
                "{args:?}"
            );
        }
        // glibc's line for the unknown short option, then procps' whole usage (its
        // `case '?'`: `usage (opt)`, pgrep.c:1085-1087). No "Try" line: `usage_hint`
        // stands in place of it (04 api-0.44).
        let (o, e, c) = pgrep(&["-Q"]);
        assert_eq!((o.as_str(), c), ("", 2), "stderr: {e}");
        assert_eq!(
            e,
            format!("pgrep: invalid option -- 'Q'\n{}", crate::args::USAGE_TEXT)
        );
    }

    #[test]
    fn help_and_version_print_to_stdout_and_exit_zero() {
        let (o, e, c) = pgrep(&["--help"]);
        assert_eq!((e.as_str(), c), ("", 0));
        assert_eq!(o, crate::args::USAGE_TEXT);
        let (o, e, c) = pgrep(&["-V"]);
        assert_eq!((e.as_str(), c), ("", 0));
        assert!(
            o.starts_with("pgrep from gvnix (procps-ng compatible) 4.0.4\n"),
            "{o}"
        );
    }

    #[test]
    fn a_bad_pattern_is_the_regex_message() {
        let (o, e, c) = pgrep(&["["]);
        // xerrx (EXIT_USAGE, "regex error: %s") (pgrep.c:609-611): the line, exit 2, and
        // no usage text after it.
        assert_eq!((o.as_str(), c), ("", 2), "stderr: {e}");
        assert!(e.starts_with("pgrep: regex error: "));
        assert!(!e.contains("Usage:"), "{e}");
    }

    #[test]
    fn an_empty_pattern_matches_every_process() {
        // every process in the fixture but 50, which is the one pgrep is
        assert_eq!(pids(&[""]).len(), 7);
        // `pgrep -x ""` compiles `^()$`: no name is empty, so nothing matches
        assert_eq!(none(&["-x", ""]), "");
    }

    #[test]
    fn self_is_never_listed() {
        // The fixture's `self` is 50 (its `bash`), so pgrep leaves it out of every list:
        // spec card §7.2, pgrep.c:692-693. The live-table case (`pgrep pgrep`) is the
        // procdiff differential's (applets/pgrep/tests/procdiff.yaml, case `self`).
        assert_eq!(none(&["bash"]), "");
        assert!(!pids(&[""]).contains(&"50".to_string()));
        assert_eq!(none(&["-g", "50"]), "");
    }
}
