//! The Actions table (spec card §5) and killall5's output loop (killall5.c:1033-1080): what
//! the matches on `plist` become, once the omits and `-s` have had their say.

use std::ffi::{OsStr, OsString};

use gvnix_applet_api::prelude::*;

use crate::args::{Omit, PidofArgs};
use crate::matcher::{self, Env, Query};
use gvnix_applet_api::ProcInfo;

/// One row of the card's §5: one action, always. Like `ps` and pgrep, pidof reads the
/// system's process table, which is not a resource the policy names; the operands that are
/// paths are, because `realpath` looks them up (killall5.c:743-746).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "pidof.read",
    class: ActionClass::Read,
    doc: "read the process table and print the ids of the processes the operands name",
}];

pub fn actions(a: &PidofArgs, _: &PlanCtx) -> Vec<Action> {
    let paths: Vec<OsString> = a
        .programs
        .iter()
        .filter(|p| OsStr::as_encoded_bytes(p.as_os_str()).first() == Some(&b'/'))
        .cloned()
        .collect();
    // `files`, not `paths`: an operand named `-` is still a path to resolve, not stdin.
    vec![Action::new("pidof.read").files(&paths)]
}

/// A `PROGRAM` operand, with what `realpath` made of it (killall5.c:743-746). Both are
/// bytes: killall5 compares the operand and the executable it read from `/proc` as C
/// strings, with no character encoding in between.
#[derive(Clone, Debug)]
pub struct Operand {
    pub prog: Vec<u8>,
    /// `Some` when the operand started with `/` and was resolved; killall5's `dostat != 0`,
    /// which is what turns the executable round on (killall5.c:760).
    pub real: Option<Vec<u8>>,
}

impl Operand {
    fn query(&self) -> Query<'_> {
        Query {
            prog: &self.prog,
            real: self.real.as_deref(),
        }
    }
}

/// One printed process: the pid, and the two fields the row carries with it.
pub struct Hit<'a> {
    pub pid: u32,
    /// the name the kernel kept, for the `comm` field.
    pub comm: &'a str,
    /// the operand that matched, for the `program` field.
    pub program: &'a [u8],
}

/// killall5.c:1033-1080. The operands in the order they were given, and within one operand
/// the pids in the order the search added them to its queue.
///
/// `parent` is the pid `-o %PPID` omits, which killall5 takes as `getppid()` while it parses
/// its options (killall5.c:975). `None` leaves that omit out: no pid of the snapshot is
/// thereby omitted, which is what a parent outside the (unreadable) process table means.
pub fn pids<'a>(
    a: &PidofArgs,
    operands: &'a [Operand],
    plist: &[&'a ProcInfo],
    env: &Env,
    parent: Option<u32>,
) -> Vec<Hit<'a>> {
    let mut omitted: Vec<u32> = Vec::new();
    for o in &a.omit {
        match o {
            Omit::Pid(p) => omitted.push(*p),
            Omit::Parent => omitted.extend(parent),
        }
    }

    let mut hits = Vec::new();
    for op in operands {
        // killall5.c:1044-1052: the omits are tested on the queue, after the match, and
        // `first = 0` (killall5.c:1063, the "something was found" flag that decides the exit
        // status) only after them — so a run whose every match is omitted prints nothing and
        // exits 1 (measured, docs/applets/pidof.md §7.1).
        let mut single = false;
        for p in matcher::search(plist, &op.query(), env) {
            if omitted.contains(&p.pid) {
                continue;
            }
            // killall5.c:1053-1058: `-s` keeps the first pid of each operand, not of the run.
            if a.single {
                if single {
                    continue;
                }
                single = true;
            }
            hits.push(Hit {
                pid: p.pid,
                comm: &p.comm,
                program: &op.prog,
            });
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::path::Path;

    fn p(pid: u32, comm: &str, args: &[&str]) -> ProcInfo {
        ProcInfo {
            pid,
            state: 'S',
            comm: comm.into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        }
    }

    fn parsed(w: &[&str]) -> PidofArgs {
        crate::args::parse_words(w)
    }

    /// Snapshot order; `scanned` turns it into killall5's `plist`.
    fn procs() -> Vec<ProcInfo> {
        vec![
            p(7, "sleep", &["sleep", "600"]),
            p(9, "sleep", &["sleep", "3"]),
            p(14, "sleep", &["sleep", "4"]),
        ]
    }

    fn run(w: &[&str], procs: &[ProcInfo]) -> Vec<u32> {
        let a = parsed(w);
        let env = Env {
            scripts: a.scripts,
            zombies: a.zombies,
            root: false,
        };
        let operands: Vec<Operand> = a
            .programs
            .iter()
            .map(|p| Operand {
                prog: OsStr::as_encoded_bytes(p.as_os_str()).to_vec(),
                real: None,
            })
            .collect();
        let plist = matcher::scanned(procs, &env);
        pids(&a, &operands, &plist, &env, None)
            .into_iter()
            .map(|h| h.pid)
            .collect()
    }

    #[test]
    fn several_matches_come_out_youngest_first() {
        // docs/applets/pidof.md §7.4, measured in the reference container.
        assert_eq!(run(&["sleep"], &procs()), vec![14, 9, 7]);
    }

    #[test]
    fn s_keeps_one_pid_per_operand() {
        assert_eq!(run(&["-s", "sleep"], &procs()), vec![14]);
        // per operand, not per run: two operands, two pids.
        assert_eq!(run(&["-s", "sleep", "sleep"], &procs()), vec![14, 14]);
    }

    #[test]
    fn omit_takes_the_pid_out_and_a_single_shot_moves_on() {
        assert_eq!(run(&["-o", "9", "sleep"], &procs()), vec![14, 7]);
        assert_eq!(run(&["-o", "9,14", "sleep"], &procs()), vec![7]);
        assert_eq!(run(&["-s", "-o", "14", "sleep"], &procs()), vec![9]);
        // repeated `-o`, and every match omitted (killall5.c:1063: nothing is found, so 1).
        assert_eq!(
            run(&["-o", "7", "-o", "9", "-o", "14", "sleep"], &procs()),
            Vec::<u32>::new()
        );
        // an illegal value was dropped at parse time (with the tty message) and omits nothing.
        assert_eq!(run(&["-o", "abc", "sleep"], &procs()), vec![14, 9, 7]);
    }

    #[test]
    fn ppid_omits_the_parent() {
        let a = parsed(&["-o", "%PPID", "sleep"]);
        let env = Env::default();
        let operands = vec![Operand {
            prog: b"sleep".to_vec(),
            real: None,
        }];
        let ps = procs();
        let plist = matcher::scanned(&ps, &env);
        let without = pids(&a, &operands, &plist, &env, None)
            .into_iter()
            .map(|h| h.pid)
            .collect::<Vec<_>>();
        assert_eq!(without, vec![14, 9, 7]);
        let with = pids(&a, &operands, &plist, &env, Some(9))
            .into_iter()
            .map(|h| h.pid)
            .collect::<Vec<_>>();
        assert_eq!(with, vec![14, 7]);
    }

    #[test]
    fn a_row_carries_the_name_and_the_operand_that_matched() {
        let a = parsed(&["sleep", "worker"]);
        let env = Env::default();
        let operands = vec![
            Operand {
                prog: b"sleep".to_vec(),
                real: None,
            },
            Operand {
                prog: b"worker".to_vec(),
                real: None,
            },
        ];
        let ps = vec![p(7, "sleep", &["sleep"]), p(9, "worker", &["worker"])];
        let plist = matcher::scanned(&ps, &env);
        let hits = pids(&a, &operands, &plist, &env, None);
        let seen: Vec<(u32, &str, &[u8])> =
            hits.iter().map(|h| (h.pid, h.comm, h.program)).collect();
        // the operands in their order; within one, youngest first.
        assert_eq!(
            seen,
            vec![(7, "sleep", &b"sleep"[..]), (9, "worker", &b"worker"[..])]
        );
    }

    #[test]
    fn only_path_operands_are_resources() {
        let a = PidofArgs {
            programs: vec![
                OsString::from("/usr/bin/sleep"),
                OsString::from("sleep"),
                OsString::from("-"),
            ],
            ..Default::default()
        };
        let acts = actions(&a, &PlanCtx::default());
        assert_eq!(acts.len(), 1);
        assert_eq!(acts[0].name, "pidof.read");
        let paths: Vec<&Path> = acts[0]
            .resources
            .iter()
            .filter_map(|r| match r {
                Resource::Path(p) => Some(p.as_path()),
                _ => None,
            })
            .collect();
        assert_eq!(paths, [Path::new("/usr/bin/sleep")]);
    }
}
