use gvnix_applet_api::prelude::*;
use std::ffi::{OsStr, OsString};
use std::io;
use std::sync::Arc;

use crate::schema::{MAP_GID, MAP_NAME};
use crate::upstream;

/// The work: one row per subject (spec card §1, §5).
///
/// `groups` reads no port, so the loop is over its operands, and every value comes from the
/// core's identity services (`RunCtx::process_ids`, `passwd_by_name`, `group_by_gid`,
/// `user_groups` — the same ones `id` uses) rather than from `ctx.sys()` directly: those are
/// the ones the test hooks `GVNIX_TEST_IDS`/`GVNIX_TEST_PASSWD`/`GVNIX_TEST_GROUP` reach, which
/// is what makes a case recorded in the reference container mean the same bytes on any host
/// (docs/04 §0 row 0.46, spec card §6).
///
/// The reference is GNU 9.4 `src/groups.c` (133 lines) and its `src/group-list.c:31-81`
/// (`print_group_list`, the one function `groups` and `id -G` share), quoted line by line
/// below; the two group-list orders are `src/upstream/groups.rs`, which gid goes in which
/// field is `src/schema.rs`, and how a row is printed is `src/text.rs`. A field is computed
/// only when the settled mask asks for it (04 §2.2).
///
/// The one place `groups` is **not** `id`'s code: the operand look-up. GNU's `groups` calls
/// `getpwnam (argv[optind])` directly (`groups.c:113`) — no numeric form, no `+` prefix
/// (`lib/userspec.c` is `id`'s, not this program's) — so `groups 1000` looks for a user
/// *named* `1000`. Measured, and pinned by the gnu-diff rows `["1000"]`, `["+0"]`,
/// `[" 1000"]`; NOTES.md.
pub fn run(
    a: &crate::args::GroupsArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    let schema = io.out().schema().clone();
    run_with(a, ctx, io, schema)
}

fn run_with(
    a: &crate::args::GroupsArgs,
    ctx: &RunCtx,
    io: &mut StageIo,
    schema: Arc<Schema>,
) -> Result<Status, RunError> {
    let mut r = Run {
        a,
        ctx,
        io,
        schema,
        ids: None,
    };
    r.run()
}

struct Run<'a> {
    a: &'a crate::args::GroupsArgs,
    ctx: &'a RunCtx,
    io: &'a mut StageIo,
    schema: Arc<Schema>,
    /// The process's own ids, asked at most once, and only when something needs them.
    ids: Option<ProcessIds>,
}

impl Run<'_> {
    fn present(&self, id: FieldId) -> bool {
        self.schema.is_present(id)
    }

    fn group_name(&self, gid: u32) -> Option<String> {
        self.ctx.group_by_gid(gid).ok().flatten().map(|g| g.name)
    }

    /// The process's ids, asked once. A failure is fatal in GNU before anything is printed
    /// (`groups.c:95-108`); the word it names is the first of the three calls it would
    /// have made — `getuid` (`groups.c:96`), which is also the one whose failure stops the
    /// run, so the record says `cannot get real UID` whichever call the platform failed.
    fn process_ids(&mut self) -> Option<ProcessIds> {
        if let Some(p) = &self.ids {
            return Some(p.clone());
        }
        match self.ctx.process_ids() {
            Ok(p) => {
                self.ids = Some(p.clone());
                Some(p)
            }
            Err(e) => {
                // `error (EXIT_FAILURE, errno, "cannot get real UID")` (`groups.c:97-98`):
                // the message names the errno, and the record carries it as well (04 §8)
                self.io.err_record(
                    ErrRecord::new(
                        crate::Groups::META.name,
                        format!("cannot get real UID: {}", error_text(&e)),
                    )
                    .io(&e),
                );
                None
            }
        }
    }

    /// The group list `xgetgroups (username, primary, &groups)` would answer
    /// (`group-list.c:57`): `getgrouplist` for a USERNAME operand, this process's
    /// `getgroups()` with `primary` first for the current process.
    ///
    /// `primary` is the subject's login group at both places that ask: `egid` for the
    /// process (`groups.c:105` passes the process's `egid`), and the user's `pw_gid` for
    /// an operand — which is also `rgid`/`egid` there (`groups.c:118-119`).
    ///
    /// `Err` is GNU's `n_groups < 0` (the errno is GNU's `errno` at `group-list.c:59`);
    /// `Ok(None)` from the core is the platform without `getgrouplist`, which `mgetgroups`
    /// answers with the one id it was given (`lib/mgetgroups.c:129-136`).
    fn xgetgroups(&mut self, name: Option<&str>, primary: u32) -> Result<Vec<u32>, io::Error> {
        match name {
            Some(n) => match self.ctx.user_groups(n, primary) {
                Ok(Some(v)) => Ok(v),
                Ok(None) => Ok(vec![primary]),
                Err(e) => Err(e),
            },
            None => match self.process_ids() {
                Some(p) => Ok(upstream::mget_groups(primary, &p.groups)),
                // `process_ids` has already said so, and `run` stopped on it before any
                // group was printed; the placeholder error is never reported
                None => Err(io::Error::other("process ids unavailable")),
            },
        }
    }

    /// `failed to get groups for user %s` / `for the current process`
    /// (`group-list.c:59-70`), with the errno — `error (0, errno, …)` prints `strerror`
    /// after the message, and the record carries it as well (04 §8).
    fn groups_error(&mut self, name: Option<&str>, e: &io::Error) {
        let msg = match name {
            Some(n) => format!(
                "failed to get groups for user {}",
                quote_name(OsStr::new(n), QuoteStyle::Locale)
            ),
            None => "failed to get groups for the current process".to_string(),
        };
        self.io.err_record(
            ErrRecord::new(
                crate::Groups::META.name,
                format!("{msg}: {}", error_text(e)),
            )
            .io(e),
        );
    }

    /// `groups: %s: no such user` (`groups.c:114`): the operand quoted as the locale
    /// quotes it, and `error (0, 0, …)` — no errno, so no `: …` follows. The next operand
    /// is still processed (`groups.c:116`: `continue`).
    fn no_such_user(&mut self, spec: &OsStr) {
        self.io.err_record(ErrRecord::new(
            crate::Groups::META.name,
            format!("{}: no such user", quote_name(spec, QuoteStyle::Locale)),
        ));
    }

    /// One id as the list carries it: the name, or `null` (`Value::Null` in the row) when
    /// the group database has none. The complaint GNU makes while printing the number
    /// (`print_group`, `group-list.c:96-104`: `cannot find name for group ID …`,
    /// `error (0, 0, …)` — no errno) is made here, in print order.
    fn named(&mut self, g: u32) -> (u32, Option<String>) {
        let n = self.group_name(g);
        if n.is_none() {
            self.io.err_record(ErrRecord::new(
                crate::Groups::META.name,
                format!("cannot find name for group ID {g}"),
            ));
        }
        (g, n)
    }

    /// The list this row carries, in `print_group_list`'s order, with a name for each id
    /// (the card's §4 "list of {gid, name}").
    ///
    /// The order is GNU's, diagnostics included (`group-list.c:42-77`): the real gid, then
    /// the effective one when it differs — each printed, and complained for when nameless,
    /// **before** `xgetgroups` is asked — then the list without those two. On an
    /// `xgetgroups` failure GNU has already printed the head: the head stays, its
    /// complaints come first, then the failure, and the rest of the list never arrives.
    fn group_list(
        &mut self,
        name: Option<&str>,
        rgid: u32,
        egid: u32,
    ) -> Vec<(u32, Option<String>)> {
        match self.xgetgroups(name, egid) {
            Ok(ids) => upstream::sort_real_gid_first(rgid, egid, &ids)
                .into_iter()
                .map(|g| self.named(g))
                .collect(),
            Err(e) => {
                // the head GNU prints whatever the ask answers (`group-list.c:42-48`)
                let head = upstream::sort_real_gid_first(rgid, egid, &[]);
                let out: Vec<(u32, Option<String>)> =
                    head.into_iter().map(|g| self.named(g)).collect();
                self.groups_error(name, &e);
                out
            }
        }
    }

    fn run(&mut self) -> Result<Status, RunError> {
        if self.ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        // 04 §2.2, and the G12 note of 0.1.0: the group list and every look-up behind it
        // run only when the settled mask carries `groups`. `groups --select user` on a
        // process with a nameless gid asks nothing of the databases — no complaint, no
        // exit 1 — and the row carries the `user` field alone.
        let want_groups = self.present(crate::schema::GROUPS::GROUPS);
        if self.a.operands.is_empty() {
            if !want_groups {
                // nothing to ask: the row is the fields the mask carries, and nothing
                // else — not even the process's ids, which only the list needs.
                if self.emit(None, &[])? == Flow::Stop {
                    return Ok(Status::OK);
                }
                return Ok(self.io.status());
            }
            // `groups.c:95-108`: the current process, no `user :` prefix. A process whose
            // ids cannot be read prints nothing and exits 1.
            let p = match self.process_ids() {
                Some(p) => p,
                None => return Ok(Status::code(1)),
            };
            let groups = self.group_list(None, p.gid, p.egid);
            if self.emit(None, &groups)? == Flow::Stop {
                return Ok(Status::OK);
            }
            return Ok(self.io.status());
        }
        // the operands are copied so the row can be written while they are being walked
        let users: Vec<OsString> = self.a.operands.clone();
        for spec in &users {
            if self.ctx.cancelled() {
                return Ok(Status::cancelled());
            }
            // `groups.c:113`: `getpwnam (argv[optind])` — the operand as typed. A database
            // that cannot be read answers null here too, and GNU's message is the same.
            let typed = std::str::from_utf8(spec.as_encoded_bytes()).ok();
            let pwd = typed.and_then(|n| self.ctx.passwd_by_name(n).ok().flatten());
            let Some(pwd) = pwd else {
                self.no_such_user(spec.as_os_str());
                continue;
            };
            // `groups.c:118-119`: `ruid = pwd->pw_uid; rgid = egid = pwd->pw_gid`.
            // `group-list.c:40-44` looks the user up by that uid once more (`getpwuid`);
            // the same entry cannot stop answering right after `getpwnam` found it, so
            // there is nothing to mirror there (NOTES.md), and `primary` is `pw_gid`.
            // The list itself runs only when the settled mask carries `groups` (04 §2.2,
            // the G12 note of 0.1.0): without it the row is the `user` field alone.
            let groups = if want_groups {
                self.group_list(typed, pwd.gid, pwd.gid)
            } else {
                Vec::new()
            };
            if self.emit(Some(spec.as_os_str()), &groups)? == Flow::Stop {
                return Ok(Status::OK);
            }
        }
        Ok(self.io.status())
    }

    /// The row for one subject: the fields the mask asks for, and only then their values.
    /// `prefix` is the operand the line starts with (`groups.c:120`: `printf ("%s : ",
    /// argv[optind])`), `None` for the current process, whose line has no prefix.
    fn emit(
        &mut self,
        prefix: Option<&OsStr>,
        groups: &[(u32, Option<String>)],
    ) -> Result<Flow, RunError> {
        let want_user = self.present(crate::schema::GROUPS::USER);
        let want_groups = self.present(crate::schema::GROUPS::GROUPS);
        let mut b = self.io.out().row();
        if want_user {
            // the operand as typed: the bytes GNU's `%s` would print
            b = b.set(
                crate::schema::GROUPS::USER,
                prefix.map_or(Value::Null, |s| Value::from_bytes(s.as_encoded_bytes())),
            );
        }
        if want_groups {
            b = b.set(
                crate::schema::GROUPS::GROUPS,
                Value::List(
                    groups
                        .iter()
                        .map(|(g, name)| {
                            Value::Map(vec![
                                (MAP_GID, Value::U64(u64::from(*g))),
                                (
                                    MAP_NAME,
                                    match name {
                                        Some(n) => Value::from(n.as_str()),
                                        None => Value::Null,
                                    },
                                ),
                            ])
                        })
                        .collect(),
                ),
            );
        }
        Ok(b.emit())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The databases every in-process case here uses: the same pair as the applet's
    /// fixtures, small enough to pin by hand. The golden cases that cover this behaviour
    /// set the same hooks (spec card §6).
    const NAMES: &str = "root:x:0:0:root:/root:/bin/bash\n\
                         ubuntu:x:1000:100:Ubuntu:/home/ubuntu:/bin/bash\n\
                         alice:x:1001:100:Alice:/home/alice:/bin/sh\n";
    const GROUPS: &str = "root:x:0:\ndialout:x:200:\nusers:x:100:ubuntu,alice\n\
                          sudo:x:27:ubuntu\nadm:x:4:ubuntu,alice\nubuntu:x:1000:\n";

    /// The fixture databases of the in-process cases, in a directory that goes away with the
    /// test. This is the `Scratch` guard `applets/id/src/run.rs` established: an assertion
    /// that trips unwinds, and `Drop` still removes the tree. The name keeps the pid, so two
    /// runs cannot collide, and the test's own name, because cargo runs them in parallel
    /// threads.
    struct DbDir(PathBuf);

    impl DbDir {
        fn new() -> DbDir {
            let name = std::thread::current()
                .name()
                .unwrap_or("main")
                .replace([':', '/'], "_");
            let d = std::env::temp_dir()
                .join(format!("gvnix-groups-unit-{}-{name}", std::process::id()));
            // a run that was killed rather than unwound left one behind
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).expect("dir");
            std::fs::write(d.join("passwd"), NAMES).expect("passwd");
            std::fs::write(d.join("group"), GROUPS).expect("group");
            DbDir(d)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        /// The stage environment of a case: the fakes, by absolute path (`RunCtx::cwd` is the
        /// process's own here, unlike in a golden case, where it is the case directory).
        fn env(&self, ids: &str) -> Vec<(String, String)> {
            let d = self.path();
            vec![
                ("GVNIX_TEST_IDS".into(), ids.into()),
                (
                    "GVNIX_TEST_PASSWD".into(),
                    d.join("passwd").display().to_string(),
                ),
                (
                    "GVNIX_TEST_GROUP".into(),
                    d.join("group").display().to_string(),
                ),
            ]
        }
    }

    impl Drop for DbDir {
        fn drop(&mut self) {
            if let Err(e) = std::fs::remove_dir_all(&self.0) {
                eprintln!("groups: test: remove {}: {e}", self.0.display());
            }
        }
    }

    fn e(args: &[&str], ids: &str) -> gvnix_applet_api::testing::RunOutput {
        let db = DbDir::new();
        let ev = db.env(ids);
        let refs: Vec<(&str, &str)> = ev.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        gvnix_applet_api::testing::run_env::<crate::Groups>(args, b"", &refs)
    }

    fn so(args: &[&str], ids: &str) -> String {
        let out = e(args, ids);
        assert_eq!(
            out.code,
            0,
            "{args:?} stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stderr.is_empty(), "{args:?} stderr: {:?}", out.stderr);
        String::from_utf8(out.stdout).expect("utf-8")
    }

    /// `(code, stdout, stderr)` as text.
    fn err(args: &[&str], ids: &str) -> (u8, String, String) {
        let o = e(args, ids);
        (
            o.code,
            String::from_utf8_lossy(&o.stdout).into_owned(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        )
    }

    /// Spec card §7 pitfall 1: no operand, the names on one line, space-separated, with
    /// the process's own group list (`groups.c:95-108`).
    #[test]
    fn the_current_process() {
        // the container's shape: ubuntu 1000:1000, no supplementary groups
        assert_eq!(so(&[], "1000 1000 1000 1000"), "ubuntu\n");
        // a supplementary list follows the effective gid, without repeats
        assert_eq!(so(&[], "1000 1000 100 100 27,4"), "users sudo adm\n");
        // the kernel's list already holds the effective gid: no repeat
        assert_eq!(so(&[], "1000 1000 100 100 100,27,4"), "users sudo adm\n");
        // `--` leaves no operands
        assert_eq!(so(&["--"], "1000 1000 100 100 27,4"), "users sudo adm\n");
        // a gid with no name prints the number, and the complaint goes to the error port
        // (spec card §7 pitfall 4, `group-list.c:96-104`)
        let (code, out, e) = err(&[], "1000 1000 998 998 997,27");
        assert_eq!(code, 1);
        assert_eq!(out, "998 997 sudo\n");
        assert_eq!(
            e,
            "groups: cannot find name for group ID 998\ngroups: cannot find name for group ID 997\n"
        );
    }

    /// Spec card §7 pitfall 2: with operands, one line each, `user :`, in the order given.
    #[test]
    fn user_operands() {
        // the login group first, then the group file's order (`getgrouplist`)
        assert_eq!(so(&["root"], "1000 1000 100 100"), "root : root\n");
        assert_eq!(
            so(&["ubuntu"], "1000 1000 100 100"),
            "ubuntu : users sudo adm\n"
        );
        assert_eq!(
            so(&["ubuntu", "alice"], "1000 1000 100 100"),
            "ubuntu : users sudo adm\nalice : users adm\n"
        );
        // the operand is printed as typed, and its list is the user's, never this process's
        assert_eq!(so(&["root"], "1000 1000 100 100 27,4"), "root : root\n");
        // a repeated operand is two lines
        assert_eq!(
            so(&["root", "root"], "1000 1000 100 100"),
            "root : root\nroot : root\n"
        );
        // `-` is a user named `-`, not the stage input
        let (code, out, _) = err(&["--", "-"], "1000 1000 100 100");
        assert_eq!((code, out), (1, String::new()));
    }

    /// GNU's `groups` has no numeric operand form (`groups.c:113` is `getpwnam`): the
    /// number is a name like any other, and none of these databases has one.
    #[test]
    fn numbers_are_names_here() {
        for args in [
            vec!["1000"],
            vec!["+0"],
            vec![" 1000"],
            vec!["0x10"],
            vec!["18446744073709551616"],
            vec!["4294967295"],
        ] {
            let (code, out, e) = err(&args, "1000 1000 100 100");
            assert_eq!(code, 1, "{args:?}");
            assert!(out.is_empty(), "{args:?}");
            assert_eq!(
                e,
                format!("groups: ‘{}’: no such user\n", args[0]),
                "{args:?}"
            );
        }
        // a user whose *name* is a number is found as a name
        // (upstream's `test_id_digital_username` shape, applied to `groups`)
        let db = DbDir::new();
        std::fs::write(db.path().join("passwd"), "200:x:200:200::/root:/bin/sh\n").unwrap();
        std::fs::write(db.path().join("group"), "200:x:200:\n").unwrap();
        let ev = db.env("1000 1000 1000 1000");
        let refs: Vec<(&str, &str)> = ev.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let out = gvnix_applet_api::testing::run_env::<crate::Groups>(&["200"], b"", &refs);
        assert_eq!(out.code, 0);
        assert_eq!(String::from_utf8_lossy(&out.stdout), "200 : 200\n");
    }

    /// Spec card §7 pitfall 3: the unknown user, in the reference's words (curly quotes in
    /// the locale the cases run in), exit 1, and the other operands still printed.
    #[test]
    fn no_such_user() {
        let (code, out, e) = err(&["nosuchuser"], "1000 1000 100 100");
        assert_eq!(code, 1);
        assert!(out.is_empty());
        assert_eq!(e, "groups: ‘nosuchuser’: no such user\n");
        // the run goes on after a bad operand, in the order given (`groups.c:116`)
        let (code, out, e) = err(
            &["nosuch-xyz", "root", "nosuch-abc", "ubuntu"],
            "1000 1000 100 100",
        );
        assert_eq!(code, 1);
        assert_eq!(out, "root : root\nubuntu : users sudo adm\n");
        assert_eq!(
            e,
            "groups: ‘nosuch-xyz’: no such user\ngroups: ‘nosuch-abc’: no such user\n"
        );
        // an empty operand is quoted like any other (`groups.c:113-116`)
        let (code, _, e) = err(&[""], "1000 1000 100 100");
        assert_eq!(code, 1);
        assert_eq!(e, "groups: ‘’: no such user\n");
    }

    /// A group database the hooks name but that is not there: the names are gone (the
    /// numbers stand), and `getgrouplist` of a named user is the one failure it reports
    /// (`group-list.c:59-70`).
    #[test]
    fn a_missing_fake_database() {
        let run = |args: &[&str]| {
            let db = DbDir::new();
            let ev: Vec<(String, String)> = vec![
                ("GVNIX_TEST_IDS".into(), "1000 1000 100 100".into()),
                (
                    "GVNIX_TEST_PASSWD".into(),
                    db.path().join("passwd").display().to_string(),
                ),
                (
                    "GVNIX_TEST_GROUP".into(),
                    db.path().join("not-there").display().to_string(),
                ),
            ];
            let refs: Vec<(&str, &str)> =
                ev.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            gvnix_applet_api::testing::run_env::<crate::Groups>(args, b"", &refs)
        };
        // the numbers stand, and this process's group list needs no group file
        let out = run(&[]);
        assert_eq!(out.code, 1, "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "100\n");
        let e = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            e.starts_with("groups: cannot find name for group ID 100\n"),
            "{e}"
        );
        // `getgrouplist` cannot be answered: the head GNU had printed stays, and its
        // complaint for the nameless 100 comes before the failure (`group-list.c:42-70`)
        let out = run(&["ubuntu"]);
        assert_eq!(out.code, 1);
        assert_eq!(String::from_utf8_lossy(&out.stdout), "ubuntu : 100\n");
        let e = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            e.starts_with(
                "groups: cannot find name for group ID 100\n\
                 groups: failed to get groups for user ‘ubuntu’: "
            ),
            "{e}"
        );
    }

    /// A malformed `GVNIX_TEST_IDS` is an error, never the real system (docs/04 §0 row
    /// 0.46). The reference's word names the first call it makes (`groups.c:96-98`).
    #[test]
    fn an_unanswerable_process_has_no_ids() {
        let out = gvnix_applet_api::testing::run_env::<crate::Groups>(
            &[],
            b"",
            &[("GVNIX_TEST_IDS", "1000 1000 100")],
        );
        assert_eq!(out.code, 1);
        assert!(out.stdout.is_empty());
        let e = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(e.starts_with("groups: cannot get real UID: "), "{e}");
    }

    /// What a row carries, per the mask of the arguments (spec card §4.1). The G6 goldens
    /// check the same values through `--emit jsonl`; here they are the `(field, value)`
    /// list the stage hands the port, which is what `--select` and `--sql` see.
    #[test]
    fn the_rows_and_the_mask() {
        // no operand: `groups` only, the list in the printed order
        assert_eq!(
            values(&[], "1000 1000 100 100 27,4"),
            vec![(
                crate::schema::GROUPS::GROUPS,
                Value::List(vec![
                    group(100, Some("users")),
                    group(27, Some("sudo")),
                    group(4, Some("adm")),
                ])
            )]
        );
        // with operands: `user` is the operand as typed, then the list
        let db = DbDir::new();
        let ev = db.env("1000 1000 100 100");
        let ctx = RunCtx::new(
            db.path().to_path_buf(),
            ev.into_iter()
                .map(|(k, v)| (OsString::from(k), OsString::from(v)))
                .collect(),
            0,
            Default::default(),
        );
        let a = crate::args::parse_args(&["ubuntu"]);
        let d = crate::plan::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe");
        let mut sink = StageIo::new(
            Box::new(std::io::empty()),
            Box::new(std::io::sink()),
            Box::new(std::io::sink()),
        );
        let mut r = Run {
            a: &a,
            ctx: &ctx,
            io: &mut sink,
            schema: d.schema,
            ids: None,
        };
        let groups = r.group_list(Some("ubuntu"), 100, 100);
        assert_eq!(
            groups,
            vec![
                (100, Some("users".to_string())),
                (27, Some("sudo".to_string())),
                (4, Some("adm".to_string())),
            ]
        );
    }

    /// The G12 note of 0.1.0: when the settled mask leaves `groups` out, nothing is
    /// looked up — a process whose gids have no name gets no `cannot find name` and no
    /// exit 1, and `groups --select user` ends with the `user` field alone (docs/04
    /// §2.2). The runner narrows the mask to a query's field list (`src/plan.rs`);
    /// this drives `run` with exactly that shape.
    #[test]
    fn a_mask_without_groups_looks_nothing_up() {
        // the same fixtures under the full mask: the complaint and exit 1 are there
        // (`the_current_process` above pins them)
        let (code, _, e) = err(&[], "1000 1000 998 998 997,27");
        assert_eq!(code, 1);
        assert!(e.contains("cannot find name for group ID 998"), "{e}");

        for args in [&[][..], &["root"][..]] {
            let db = DbDir::new();
            let ev = db.env("1000 1000 998 998 997,27");
            let stage_env: std::collections::BTreeMap<OsString, OsString> = ev
                .into_iter()
                .map(|(k, v)| (OsString::from(k), OsString::from(v)))
                .collect();
            let ctx = RunCtx::new(db.path().to_path_buf(), stage_env, 0, Default::default());
            let a = crate::args::parse_args(args);
            // what the core settles for `groups --select user …`: the query's field list
            let d = crate::plan::describe(
                &a,
                &[],
                &Requirements {
                    fields: Some(vec!["user".to_string()]),
                    filters: Vec::new(),
                    ..Default::default()
                },
                &PlanCtx::default(),
            )
            .expect("describe");
            assert_eq!(d.schema.present_names(), ["user"], "{args:?}");

            let out = Mem::default();
            let e = Mem::default();
            let mut io = StageIo::new(
                Box::new(std::io::empty()),
                Box::new(out.clone()),
                Box::new(e.clone()),
            );
            io.set_applet(crate::Groups::META.name);
            io.configure_output(
                d.schema.clone(),
                <crate::Groups as AppletImpl>::text_formatter(&a, &d.schema),
            );
            let mut r = Run {
                a: &a,
                ctx: &ctx,
                io: &mut io,
                schema: d.schema,
                ids: None,
            };
            let st = r.run().expect("run");
            let e_text = String::from_utf8_lossy(&e.0.lock().unwrap().clone()).into_owned();
            assert!(e_text.is_empty(), "{args:?}: {e_text}");
            assert_eq!(st.as_u8(), 0, "{args:?}");
        }
    }

    /// An error-port sink that keeps what it is written, so a test can assert the port
    /// stayed silent (`a_mask_without_groups_looks_nothing_up`).
    #[derive(Clone, Default)]
    struct Mem(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Mem {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A `groups` element as the row carries it (`src/schema.rs`).
    fn group(gid: u32, name: Option<&str>) -> Value {
        Value::Map(vec![
            (MAP_GID, Value::U64(u64::from(gid))),
            (
                MAP_NAME,
                match name {
                    Some(n) => Value::from(n),
                    None => Value::Null,
                },
            ),
        ])
    }

    /// The fields and values the stage would hand the port for these arguments.
    fn values(args: &[&str], ids: &str) -> Vec<(FieldId, Value)> {
        let db = DbDir::new();
        let ev = db.env(ids);
        let stage_env: std::collections::BTreeMap<OsString, OsString> = ev
            .into_iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect();
        let ctx = RunCtx::new(db.path().to_path_buf(), stage_env, 0, Default::default());
        let a = crate::args::parse_args(args);
        let d = crate::plan::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe");
        let mut sink = StageIo::new(
            Box::new(std::io::empty()),
            Box::new(std::io::sink()),
            Box::new(std::io::sink()),
        );
        let mut r = Run {
            a: &a,
            ctx: &ctx,
            io: &mut sink,
            schema: d.schema,
            ids: None,
        };
        let p = ctx.process_ids().expect("the fakes answer");
        let groups = r.group_list(None, p.gid, p.egid);
        let mut out: Vec<(FieldId, Value)> = Vec::new();
        if r.present(crate::schema::GROUPS::GROUPS) {
            out.push((
                crate::schema::GROUPS::GROUPS,
                Value::List(
                    groups
                        .iter()
                        .map(|(g, name)| group(*g, name.as_deref()))
                        .collect(),
                ),
            ));
        }
        out
    }
}
