use crate::args::{Display, PsArgs, Select, USAGE_TAIL};
use crate::text::RunState;
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::procs::{Names, process_values};
use gvnix_applet_api::{ProcInfo, Snapshot, Want};
use std::collections::HashMap;

/// `ps`: one snapshot, procps's selection, its order, one row of `proc.process@1` per
/// process. The text is `text::PsText`'s. No process selected: the header alone, exit 1
/// (procps `show_one_proc(-1)`).
pub fn run(a: &PsArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        let _ = io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }
    if let Some(e) = &a.error {
        // No rows follow, and describe answered ps's rows: mark the run failed so the text
        // formatter prints no header either (procps prints the error and the usage block).
        a.state.set(RunState {
            failed: true,
            ..RunState::default()
        });
        let _ = io
            .err()
            .bytes(format!("error: {e}\n{USAGE_TAIL}").as_bytes());
        return Ok(Status::code(1));
    }
    let present: Vec<String> = io
        .out()
        .schema()
        .present_names()
        .iter()
        .map(|s| s.to_string())
        .collect();
    let has = |n: &str| present.iter().any(|p| p == n);
    let want = Want {
        exe: has("exe"),
        cwd: has("cwd"),
        wchan: has("wchan"),
        lean: false,
    };
    let snap = ctx.processes(want).map_err(|e| {
        if e.kind() == std::io::ErrorKind::Unsupported {
            RunError::Other(e.to_string())
        } else {
            RunError::Io(e)
        }
    })?;
    let me = ctx.own_pid();
    let own_tty = me
        .and_then(|m| snap.procs.iter().find(|p| p.pid == m))
        .and_then(|p| p.tty);
    let own_euid = ctx.process_ids().map(|i| i.euid).unwrap_or(u32::MAX);
    let lists = match Lists::resolve(&a.select, ctx) {
        Ok(l) => l,
        Err(e) => {
            a.state.set(RunState {
                failed: true,
                ..RunState::default()
            });
            let _ = io
                .err()
                .bytes(format!("error: {e}\n{USAGE_TAIL}").as_bytes());
            return Ok(Status::code(1));
        }
    };
    let mut chosen: Vec<&ProcInfo> = snap
        .procs
        .iter()
        .filter(|p| wanted(p, &a.select, &lists, a.bsd, own_euid, own_tty))
        .collect();
    let mut names = NameCache::default();
    if !a.sort.is_empty() {
        sort(&mut chosen, a, &snap, ctx, &mut names);
    }
    // `-L`/`-T`/BSD `H` (0.1.4, api-0.114): each chosen process is read as its threads,
    // one row per thread in thread-id order — a thread's own `stat`/`status`, so its
    // state and CPU time are its own and its ppid/pgid/sid the group's; the row's pid is
    // the thread's id and the group pid rides beside it for the `PID` column
    // (`cols::set_row_tgid`). A process whose threads cannot be read (it ended, or the
    // platform has none) keeps its own row.
    let rows: Vec<(ProcInfo, u32)> = if a.threads {
        let mut rows = Vec::with_capacity(chosen.len());
        for p in &chosen {
            match ctx.threads(p.pid, want) {
                Ok(Some(ts)) => rows.extend(ts.into_iter().map(|t| (t, p.pid))),
                _ => rows.push(((*p).clone(), 0)),
            }
        }
        rows
    } else {
        chosen.iter().map(|p| ((*p).clone(), 0)).collect()
    };
    let schema = gvnix_applet_api::procs::PROCESS::schema();
    let ids: Vec<(FieldId, usize)> = schema
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| has(f.path.as_ref()))
        .map(|(k, _)| (k as FieldId, k))
        .collect();
    let lookups = (has("user"), has("group"), has("euser"), has("egroup"));
    let mut st = RunState {
        now_ns: ctx.now(),
        tz: a.tz,
        pid_digits: snap.pid_max.saturating_sub(1).to_string().len().max(1),
        page_size: snap.page_size,
        failed: false,
        tgid: 0,
        elapsed: 0,
    };
    // before any row, so the header — printed even when nothing is selected — reads it
    a.state.set(st.clone());
    for (p, tgid) in &rows {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let n = names.of(p, lookups, ctx);
        let values = process_values(&snap, p, &n);
        let mut row = io.out().row();
        for (id, k) in &ids {
            row = row.set(*id, values[*k].clone());
        }
        st.tgid = *tgid;
        st.elapsed = elapsed_secs(&snap, p);
        a.state.set(st.clone());
        if row.emit() == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    if chosen.is_empty() {
        return Ok(Status::code(1));
    }
    Ok(io.status())
}

/// The lists with names resolved to ids.
struct Lists {
    euids: Vec<u32>,
    ruids: Vec<u32>,
}

impl Lists {
    fn resolve(s: &Select, ctx: &RunCtx) -> Result<Lists, String> {
        let ids = |l: &[String]| -> Result<Vec<u32>, String> {
            l.iter()
                .map(|u| {
                    if let Ok(n) = u.parse::<u32>() {
                        return Ok(n);
                    }
                    match ctx.passwd_by_name(u) {
                        Ok(Some(p)) => Ok(p.uid),
                        _ => Err("user name does not exist".to_string()),
                    }
                })
                .collect()
        };
        Ok(Lists {
            euids: ids(&s.euids)?,
            ruids: ids(&s.ruids)?,
        })
    }
}

/// procps `want_this_proc` (`select.c`).
fn wanted(
    p: &ProcInfo,
    s: &Select,
    l: &Lists,
    bsd: bool,
    own_euid: u32,
    own_tty: Option<(u32, u32)>,
) -> bool {
    if s.all {
        return true;
    }
    let simple = s.bsd_a || s.bsd_x;
    if (simple || !s.has_list()) && table_accept(p, s, bsd, own_euid, own_tty) {
        return true;
    }
    listed(p, s, l)
}

/// procps `table_accept` with `select_bits` from `select_bits_setup` (Linux: BSD `g` on).
fn table_accept(
    p: &ProcInfo,
    s: &Select,
    bsd: bool,
    own_euid: u32,
    own_tty: Option<(u32, u32)>,
) -> bool {
    let bits: u32 = if !(s.bsd_a || s.bsd_x || bsd) {
        0xaa00 // the standard selection: our euid on our terminal
    } else {
        match (s.bsd_a, s.bsd_x) {
            (false, false) => 0x0a0a,
            (true, false) => 0x0f0f,
            (false, true) => 0xaaaa,
            (true, true) => 0xffff,
        }
    };
    let index = u32::from(p.euid == own_euid)
        | (u32::from(p.sid == p.pid) << 1)
        | (u32::from(p.tty.is_none()) << 2)
        | (u32::from(p.tty == own_tty) << 3);
    bits & (1 << index) != 0
}

fn listed(p: &ProcInfo, s: &Select, l: &Lists) -> bool {
    s.pids.contains(&p.pid)
        || s.ppids.contains(&p.ppid)
        || l.euids.contains(&p.euid)
        || l.ruids.contains(&p.uid)
        || s.comms.iter().any(|c| {
            (p.comm.len() == 15 && c.len() >= 15 && c.as_bytes()[..15] == *p.comm.as_bytes())
                || c.chars().take(63).eq(p.comm.chars().take(63))
        })
}

/// procps sorts by the keys in order; numbers as numbers, text as text.
fn sort(
    chosen: &mut [&ProcInfo],
    a: &PsArgs,
    snap: &Snapshot,
    ctx: &RunCtx,
    names: &mut NameCache,
) {
    let schema = gvnix_applet_api::procs::PROCESS::schema();
    let idx = |n: &str| schema.fields.iter().position(|f| f.path.as_ref() == n);
    let lookups = (true, true, true, true);
    let keyed: Vec<Vec<Value>> = chosen
        .iter()
        .map(|p| process_values(snap, p, &names.of(p, lookups, ctx)))
        .collect();
    let mut order: Vec<usize> = (0..chosen.len()).collect();
    order.sort_by(|&x, &y| {
        for k in &a.sort {
            let Some(f) = k.col.fields.first().and_then(|n| idx(n)) else {
                continue;
            };
            let o = cmp_values(&keyed[x][f], &keyed[y][f]);
            let o = if k.desc { o.reverse() } else { o };
            if o != std::cmp::Ordering::Equal {
                return o;
            }
        }
        std::cmp::Ordering::Equal
    });
    let sorted: Vec<&ProcInfo> = order.iter().map(|&k| chosen[k]).collect();
    chosen.copy_from_slice(&sorted);
}

fn cmp_values(a: &Value, b: &Value) -> std::cmp::Ordering {
    use std::cmp::Ordering::Equal;
    match (a, b) {
        (Value::U64(x), Value::U64(y)) => x.cmp(y),
        (Value::I64(x), Value::I64(y))
        | (Value::Time(x), Value::Time(y))
        | (Value::Dur(x), Value::Dur(y)) => x.cmp(y),
        (Value::F64(x), Value::F64(y)) => x.partial_cmp(y).unwrap_or(Equal),
        (Value::Str(x), Value::Str(y)) => x.cmp(y),
        _ => Equal,
    }
}

/// User and group names, looked up once each (Lookup fields: only those present).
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

/// procps's `TIME_ELAPSED` (`library/pids.c`): `boot_tics = uptime × hertz` (an unsigned
/// integer), then `(boot_tics - start_time) / hertz` as a double, which `pr_etime` and
/// `pr_etimes` truncate. A process that started after the uptime was read is 0 here (procps's
/// unsigned subtraction wraps there).
pub(crate) fn elapsed_secs(snap: &Snapshot, p: &ProcInfo) -> u64 {
    let hz = snap.ticks.max(1);
    let boot_tics = (snap.uptime * hz as f64) as u64;
    if boot_tics <= p.start_ticks {
        return 0;
    }
    ((boot_tics - p.start_ticks) as f64 / hz as f64) as u64
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::run_env;

    /// The whole chain in process (parse, describe, run, the text formatter) over the
    /// fixture tree `tests/fixtures/proc` (its values: tests/tools/make_fixture.py).
    /// `ps` over the fixture, with extra environment for one case (a zone).
    fn ps(args: &[&str]) -> (String, String, i32) {
        ps_env(args, &[])
    }

    fn ps_env(args: &[&str], extra: &[(&str, &str)]) -> (String, String, i32) {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/proc");
        ps_env_at(root, args, extra)
    }

    fn ps_env_at(root: &str, args: &[&str], extra: &[(&str, &str)]) -> (String, String, i32) {
        let pw = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/passwd");
        let gr = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/group");
        let mut env: Vec<(&str, &str)> = vec![
            ("GVNIX_TEST_PROC", root),
            ("GVNIX_TEST_NOW", "2026-01-02T00:01:40Z"),
            ("GVNIX_TEST_PASSWD", pw),
            ("GVNIX_TEST_GROUP", gr),
            ("GVNIX_TEST_IDS", "1000 1000 1000 1000"),
            ("TZ", "UTC"),
        ];
        env.extend_from_slice(extra);
        let out = run_env::<crate::Ps>(args, b"", &env);
        (
            String::from_utf8_lossy(&out.stdout).into_owned(), // lint: allow(lossy) test output
            String::from_utf8_lossy(&out.stderr).into_owned(), // lint: allow(lossy) test output
            out.code as i32,
        )
    }

    /// The threads fixture (0.1.4): one process, pid 7, three threads (tests/fixtures/proct);
    /// the fixture is root's, so the ids differ from the shared fixture's.
    fn ps_proct(args: &[&str]) -> (String, String, i32) {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/proct");
        ps_env_at(root, args, &[("GVNIX_TEST_IDS", "0 0 0 0")])
    }

    fn lines(args: &[&str]) -> Vec<String> {
        let (o, e, c) = ps(args);
        assert_eq!((e.as_str(), c), ("", 0), "{args:?}");
        o.lines().map(str::to_string).collect()
    }

    #[test]
    fn the_default_selection_is_our_euid_on_our_terminal() {
        assert_eq!(
            lines(&[]),
            [
                "    PID TTY          TIME CMD",
                "     50 pts/0    00:00:01 bash",
                "     80 pts/0    00:00:00 sleep",
                "     81 pts/0    00:00:00 sleep",
                "     95 pts/0    00:00:06 averyverylongna",
            ]
        );
    }

    #[test]
    fn bsd_selections() {
        let pids = |args: &[&str]| -> Vec<String> {
            lines(args)
                .iter()
                .skip(1)
                .map(|l| l.split_whitespace().next().unwrap().to_string())
                .collect()
        };
        // x: ours, with or without a terminal; a: everyone's with one; ax: all
        assert_eq!(pids(&["x"]), ["50", "80", "81", "95"]);
        assert_eq!(pids(&["a"]), ["50", "80", "81", "95"]);
        assert_eq!(pids(&["ax"]).len(), 8);
        assert_eq!(pids(&["-e"]).len(), 8);
        // BSD without a or x: ours with a terminal
        assert_eq!(pids(&["u"]).len(), 4);
    }

    /// 0.1.6: the fixture's uptime is 86500.00 s at 100 Hz (boot_tics 8650000); pid 1
    /// started at tick 100, pid 95 at 8645000: 86499 s and 50 s, procps's two etime forms.
    #[test]
    fn etime_and_etimes_count_from_the_uptime() {
        let l = lines(&["-p", "1,95", "-o", "pid,etime,etimes"]);
        assert_eq!(l[0], "    PID     ELAPSED ELAPSED");
        assert_eq!(l[1], "      1  1-00:01:39   86499");
        assert_eq!(l[2], "     95       00:50      50");
    }

    /// procps truncates twice: the uptime to ticks, then the elapsed seconds; a process that
    /// started after the uptime was read is 0 (procps's unsigned subtraction wraps).
    #[test]
    fn elapsed_truncates_the_ticks_and_the_seconds() {
        let snap = super::Snapshot {
            ticks: 100,
            uptime: 100.009,
            ..Default::default()
        };
        let at = |start_ticks| {
            let p = super::ProcInfo {
                start_ticks,
                ..Default::default()
            };
            super::elapsed_secs(&snap, &p)
        };
        // boot_tics 10000 (not 10001): 9999 ticks = 99.99 s → 99
        assert_eq!(at(1), 99);
        assert_eq!(at(0), 100);
        assert_eq!(at(10_000), 0);
        assert_eq!(at(20_000), 0);
    }

    #[test]
    fn lists_are_ored() {
        let pids = |args: &[&str]| -> Vec<String> {
            lines(args)
                .iter()
                .skip(1)
                .map(|l| l.split_whitespace().next().unwrap().to_string())
                .collect()
        };
        assert_eq!(pids(&["-p", "1", "--ppid", "50"]), ["1", "80", "81", "95"]);
        assert_eq!(pids(&["-u", "root"]), ["1", "2", "90"]);
        assert_eq!(pids(&["-U", "1001"]), ["120"]);
        assert_eq!(pids(&["-C", "sleep"]), ["80", "81"]);
        // a 15-byte name matches a longer one by its first 15 bytes
        assert_eq!(pids(&["-C", "averyverylongname"]), ["95"]);
        assert_eq!(pids(&["1", "50"]), ["1", "50"]);
    }

    #[test]
    fn every_column_formats() {
        let all = "pid,ppid,pgid,pgrp,sid,sess,tpgid,tname,tty,tt,uid,euid,ruid,gid,egid,rgid,\
                   uid_hack,user,euser,uname,ruser,group,egroup,rgroup,c,pcpu,%cpu,pmem,%mem,\
                   vsz,vsize,rss,rssize,rsz,sz,psr,nlwp,thcount,stime,start_time,bsdstart,\
                   time,cputime,bsdtime,stat,s,state,f,flag,flags,pri,opri,priority,ni,nice,\
                   addr_1,addr,wchan,exe,comm,ucmd,ucomm,args";
        let l = lines(&["-p", "90", "-o", all]);
        assert_eq!(l.len(), 2);
        let w: Vec<&str> = l[1].split_whitespace().collect();
        // pid … sid
        assert_eq!(&w[..6], ["90", "1", "90", "90", "90", "90"]);
        assert!(l[1].contains(" S<Lsl ") && l[1].contains("/usr/lib/worker --threads 4"));
        assert!(l[1].contains(" 06:30 ") || l[1].contains("00:06:30"));
        // the real-time worker: NI is -, PRI 39-(-51)=90 and 60+(-51)=9
        let h: Vec<&str> = l[0].split_whitespace().collect();
        let col = |name: &str| w[h.iter().position(|x| *x == name).unwrap()];
        assert_eq!(col("NI"), "-");
        assert_eq!(col("RSS"), "256000");
        assert_eq!(col("SZ"), "125000");
        assert_eq!(col("%MEM"), "1.5");
        assert_eq!(col("C"), "0");
        assert_eq!(col("F"), "1");
        assert_eq!(col("PSR"), "5");
        assert_eq!(col("NLWP"), "4");
        assert_eq!(col("EXE"), "-");
    }

    #[test]
    fn times_today_and_before() {
        // the in-process harness pins the clock at 2026-01-01T00:00:00Z (testing::run_env),
        // the fixture's boot: pid 1 started that second (today), pid 95 the next day
        let l = lines(&["-p", "1,95", "-o", "pid,stime,bsdstart,time,bsdtime"]);
        let w = |k: usize| l[k].split_whitespace().collect::<Vec<_>>();
        assert_eq!(w(1), ["1", "00:00", "00:00", "00:00:13", "0:13"]);
        assert_eq!(w(2), ["95", "Jan02", "00:00", "00:00:06", "0:06"]);
    }

    /// A zone name in `TZ` is a zone: the same fixture seen from New York and from Kolkata,
    /// through the pinned `vendor/tzdata` every golden and differential run has. Reading `TZ`
    /// as the pilot did (`Tz::parse`, fixed offsets only) answered UTC for both names.
    ///
    /// The in-process harness pins the clock at 2026-01-01T00:00:00Z. In New York that is
    /// 2025-12-31 19:00 EST: pid 1, started at the fixture's boot, is on that same local day
    /// and shows its local clock; pid 95 (2026-01-02T00:00:50Z, 2026-01-01 19:00:50 EST)
    /// falls in another local *year*, so `pr_stime`'s `%Y` form prints where the same
    /// instants read as UTC gave `Jan02`. Kolkata (+0530, no DST) puts the fixture's boot
    /// past local midnight for pid 95 and moves every clock by half an hour.
    #[test]
    fn a_zone_name_in_tz_is_a_zone() {
        let tzdir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tzdata/2026f");
        let cols = &["-p", "1,95", "-o", "pid,stime,bsdstart,lstart,start"];
        for (zone, want) in [
            (
                "America/New_York",
                [
                    "    PID STIME  START                  STARTED  STARTED",
                    "      1 19:00  19:00 Wed Dec 31 19:00:01 2025 19:00:01",
                    "     95  2026  19:00 Thu Jan  1 19:00:50 2026 19:00:50",
                ],
            ),
            (
                "Asia/Kolkata",
                [
                    "    PID STIME  START                  STARTED  STARTED",
                    "      1 05:30  05:30 Thu Jan  1 05:30:01 2026 05:30:01",
                    "     95 Jan02  05:30 Fri Jan  2 05:30:50 2026 05:30:50",
                ],
            ),
        ] {
            let (o, e, c) = ps_env(cols, &[("TZ", zone), ("TZDIR", tzdir)]);
            assert_eq!((e.as_str(), c), ("", 0), "{zone}");
            assert_eq!(o.lines().collect::<Vec<_>>(), want.to_vec(), "{zone}");
        }
    }

    #[test]
    fn kernel_threads_and_zombies() {
        let l = lines(&["-p", "2,81", "-o", "pid,args,comm"]);
        assert!(l[1].contains("[kthreadd]"), "{l:?}");
        assert!(l[2].contains("[sleep] <defunct>"), "{l:?}");
    }

    /// `-L`/`-T`/BSD `H` (0.1.4): one row per thread, each read as a process is
    /// (api-0.114): its own state and CPU time, the group's ids. The fixture is
    /// tests/fixtures/proct: pid 7 with threads 7 (`gvnix`), 9 (`u sleep`) and 10 (`u cat`).
    #[test]
    fn threads_are_one_row_each() {
        let (o, e, c) = ps_proct(&["-eL"]);
        assert_eq!((e.as_str(), c), ("", 0), "{:?}", "-eL");
        let l: Vec<&str> = o.lines().collect();
        assert_eq!(l.len(), 4, "{o}");
        assert_eq!(l[1], "      7       7 ?        00:00:00 gvnix");
        assert_eq!(l[2], "      7       9 ?        00:00:01 u sleep");
        assert_eq!(l[3], "      7      10 ?        00:00:00 u cat");
        // `-T`: the SPID column instead of LWP
        let (o, _, _) = ps_proct(&["-eT"]);
        assert!(
            o.starts_with("    PID    SPID TTY          TIME CMD\n"),
            "{o}"
        );
        // BSD `H`: the BSD format's own columns, one row per thread; STAT carries the
        // thread's own state, `s` (session leader) and `l` (more than one thread)
        let (o, _, _) = ps_proct(&["xH"]);
        let l: Vec<&str> = o.lines().collect();
        assert_eq!(l.len(), 4, "{o}");
        assert_eq!(l[1], "      7 ?        Ssl    0:00 /gvnix sleep __p__ cat");
        assert_eq!(l[3], "      7 ?        Rl     0:00 /gvnix sleep __p__ cat");
    }

    /// `-eLf`: the command column is the process's command line on every thread row
    /// (threads share the mm, so a thread's own `cmdline` is the process's argv).
    #[test]
    fn the_full_thread_format_shows_the_processes_command_line() {
        let (o, _, c) = ps_proct(&["-eLf"]);
        assert_eq!(c, 0);
        let l: Vec<&str> = o.lines().collect();
        assert_eq!(
            l[0],
            "UID          PID    PPID     LWP  C NLWP STIME TTY          TIME CMD"
        );
        assert_eq!(
            l[1],
            "root           7       1       7  0    3 00:00 ?        00:00:00 /gvnix sleep __p__ cat"
        );
        // every row's TIME is the thread's own (thread 9 ran one second)
        assert!(l[2].starts_with("root           7       1       9"), "{o}");
        assert!(l[2].ends_with("00:00:01 /gvnix sleep __p__ cat"), "{o}");
    }

    /// `nlwp` without `-L` (0.1.4): one row per process, its thread count.
    #[test]
    fn nlwp_without_l_names_the_process() {
        let (o, _, c) = ps_proct(&["-eo", "pid,nlwp,comm"]);
        assert_eq!(c, 0);
        assert_eq!(o, "    PID NLWP COMMAND\n      7    3 gvnix\n");
    }

    #[test]
    fn sorting_and_names() {
        let l = lines(&["-eo", "pid,user,rss", "--sort", "-rss"]);
        assert_eq!(l[1].split_whitespace().next(), Some("90"));
        let l = lines(&["-eo", "pid,user", "--sort", "user,-pid"]);
        // 1001 has no name: its number sorts as text, before root
        assert_eq!(l[1].split_whitespace().collect::<Vec<_>>(), ["120", "1001"]);
        assert_eq!(l[2].split_whitespace().next(), Some("90"));
    }

    #[test]
    fn nothing_selected_prints_the_header_and_fails() {
        assert_eq!(
            ps(&["-p", "4000"]),
            ("    PID TTY          TIME CMD\n".into(), String::new(), 1)
        );
        assert_eq!(
            ps(&["-p", "4000", "--no-headers"]),
            (String::new(), String::new(), 1)
        );
    }

    #[test]
    fn errors_are_procps_text_with_no_header() {
        let (o, e, c) = ps(&["-u", "nosuchuserzz"]);
        assert_eq!((o.as_str(), c), ("", 1));
        assert!(
            e.starts_with("error: user name does not exist\n\nUsage:\n ps [options]\n"),
            "{e}"
        );
        let (o, e, c) = ps(&["-Q"]);
        assert_eq!((o.as_str(), c), ("", 1));
        assert!(e.starts_with("error: unsupported SysV option\n"), "{e}");
    }

    #[test]
    fn help_and_version() {
        let (o, _, c) = ps(&["--help"]);
        assert!(o.contains("Usage:") && c == 0);
        let (o, _, c) = ps(&["-V"]);
        assert!(o.starts_with("ps from gvnix (procps-ng compatible) 4.0.4\n") && c == 0);
    }

    #[test]
    fn columns_cut_the_last_column() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/proc");
        let out = run_env::<crate::Ps>(
            &["-p", "95", "-o", "pid,args"],
            b"",
            &[("GVNIX_TEST_PROC", root), ("COLUMNS", "20"), ("TZ", "UTC")],
        );
        let t = String::from_utf8_lossy(&out.stdout).into_owned(); // lint: allow(lossy) test output
        assert_eq!(t, "    PID COMMAND\n     95 /opt/averyve\n");
    }
}
