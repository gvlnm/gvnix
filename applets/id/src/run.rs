use gvnix_applet_api::prelude::*;
use std::ffi::{OsStr, OsString};
use std::io;
use std::sync::Arc;

use crate::schema::{ID, Mode};
use crate::upstream;

/// The work: one row per subject (spec card §1, §5).
///
/// `id` reads no port, so the loop is over its operands, and every value comes from the
/// core's identity services (`RunCtx::process_ids`, `passwd_by_*`, `group_by_*`,
/// `user_groups` — api-0.46) rather than from `ctx.sys()` directly: those are the ones the
/// test hooks `GVNIX_TEST_IDS`/`GVNIX_TEST_PASSWD`/`GVNIX_TEST_GROUP` reach, which is what
/// makes a case recorded in the reference container mean the same bytes on any host
/// (docs/04 §0 row 0.46: "The `Sys` methods of the same names have defaults; applets call
/// the `RunCtx` ones"; spec card §7 pitfall 2).
///
/// The two group-list orders are `src/upstream/id.rs`, which id value goes in which field
/// is `src/schema.rs`, and how a row is printed is `src/text.rs`. A field is computed only
/// when the settled mask asks for it (04 §2.2), so `id -u` makes no name lookups at all —
/// as GNU's `print_user` makes none.
pub fn run(
    a: &crate::args::IdArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    let schema = io.out().schema().clone();
    run_with(a, ctx, io, schema)
}

fn run_with(
    a: &crate::args::IdArgs,
    ctx: &RunCtx,
    io: &mut StageIo,
    schema: Arc<Schema>,
) -> Result<Status, RunError> {
    let mut r = Run {
        a,
        ctx,
        io,
        mode: Mode::of(a),
        schema,
        ids: None,
    };
    r.run()
}

/// The ids of one subject: the current process, or a USER operand that resolved.
struct Subject<'a> {
    /// The name `getgrouplist` is asked with, and the name a group-fetch failure names
    /// (`group-list.c:67`): the operand as typed when it was a name, the name of the entry
    /// the number resolved to when it was not (`userspec.c:220-222`, `id.c:252-253`). `None`
    /// only for the current process — that is the one subject GNU asks `getgroups()` for
    /// (`id.c:388-393`, `group-list.c:62`, and upstream's comment on the same difference
    /// between `id` and `id USER`).
    name: Option<&'a str>,
    ruid: u32,
    euid: u32,
    rgid: u32,
    egid: u32,
}

struct Run<'a> {
    a: &'a crate::args::IdArgs,
    ctx: &'a RunCtx,
    io: &'a mut StageIo,
    mode: Mode,
    schema: Arc<Schema>,
    /// The process's own ids, asked at most once, and only when something needs them.
    ids: Option<ProcessIds>,
}

impl Run<'_> {
    fn present(&self, id: FieldId) -> bool {
        self.schema.is_present(id)
    }

    /// The name of a user id, as `getpwuid` answers it. A database that cannot be read is
    /// as uninformative as a failed look-up — GNU tests only for the null pointer
    /// (`id.c:337-344`) — and prints no errno for either.
    fn user_name(&self, uid: u32) -> Option<String> {
        self.ctx.passwd_by_uid(uid).ok().flatten().map(|p| p.name)
    }

    fn group_name(&self, gid: u32) -> Option<String> {
        self.ctx.group_by_gid(gid).ok().flatten().map(|g| g.name)
    }

    /// The process's ids, asked once. A failure is fatal in GNU, naming the first of the
    /// four calls it would have made for these flags (`id.c:270-299`); nothing is printed.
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
                // which of `geteuid`/`getuid`/`getegid`/`getgid` GNU reaches first, from
                // the conditions of `id.c:270, 279, 288` for these flags
                let which = match (self.mode, self.a.real) {
                    (Mode::User, false) | (Mode::Full, _) => "effective UID",
                    (Mode::User, true) => "real UID",
                    (Mode::Group, _) => "effective GID",
                    // `-G` asks for the real uid first and never for the effective one
                    (Mode::GroupList, _) => "real UID",
                };
                // `error (EXIT_FAILURE, errno, "cannot get … UID")`: the message names the
                // errno, and the record carries it as well (04 §8)
                self.io.err_record(
                    ErrRecord::new(
                        crate::Id::META.name,
                        format!("cannot get {which}: {}", error_text(&e)),
                    )
                    .io(&e),
                );
                None
            }
        }
    }

    /// The group list `xgetgroups (username, primary, &groups)` would answer (`id.c:393`,
    /// `group-list.c:62`): `getgrouplist` for a USER operand, this process's `getgroups()`
    /// with `primary` first for the current process.
    ///
    /// `primary` is the subject's `egid` at both places that ask: for a USER operand that
    /// resolved, its login group *is* `egid` (`id.c:254-255` sets both from `pw_gid`).
    ///
    /// `Err` is GNU's `n_groups < 0`; `Ok(None)` from the core is the platform without
    /// `getgrouplist`, which `mgetgroups` answers with the one id it was given
    /// (`lib/mgetgroups.c:129-136`).
    fn xgetgroups(&mut self, name: Option<&str>, primary: u32) -> Result<Vec<u32>, ()> {
        match name {
            Some(n) => match self.ctx.user_groups(n, primary) {
                Ok(Some(v)) => Ok(v),
                Ok(None) => Ok(vec![primary]),
                Err(e) => {
                    self.groups_error(name, &e);
                    Err(())
                }
            },
            None => match self.process_ids() {
                Some(p) => Ok(upstream::mget_groups(primary, &p.groups)),
                // `process_ids` has already said so; GNU would have stopped here
                None => Err(()),
            },
        }
    }

    /// `failed to get groups for user %s` / `for the current process` (`id.c:396-400`,
    /// `group-list.c:66-73`), with the errno — `error (0, errno, …)` prints `strerror`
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
            ErrRecord::new(crate::Id::META.name, format!("{msg}: {}", error_text(e))).io(e),
        );
    }

    /// The list this row carries, in the order of the format in use, with a name for each
    /// id (the card's §4 "list of {gid, name}"). A group with no name is `null` here, and
    /// `-n` is what makes GNU say so (`id.c:336-344`, `group-list.c:107-124`).
    fn group_list(&mut self, s: &Subject<'_>) -> Vec<(u32, Option<String>)> {
        let ids = match self.mode {
            // `print_group_list`: the real gid, the effective one when it differs, then
            // the list without those two (`group-list.c:49-83`). A failure comes after the
            // first has been printed, so the list is the head alone (`:63-75`).
            Mode::GroupList => {
                let rest = self.xgetgroups(s.name, s.egid).unwrap_or_default();
                upstream::sort_real_gid_first(s.rgid, s.egid, &rest)
            }
            // `print_full_info`: `xgetgroups` as it comes (`id.c:393-416`). On a failure
            // the ids already printed stay and the groups part is dropped (`:394-403).
            // `-u`/`-g` print no list at all; a query that names the field is answered
            // with this same list, which is the only order these arguments imply.
            _ => self.xgetgroups(s.name, s.egid).unwrap_or_default(),
        };
        ids.into_iter().map(|g| (g, self.group_name(g))).collect()
    }

    fn run(&mut self) -> Result<Status, RunError> {
        if self.ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        if self.a.users.is_empty() {
            let p = match self.process_ids() {
                Some(p) => p,
                None => return Ok(Status::code(1)),
            };
            let s = Subject {
                name: None,
                ruid: p.uid,
                euid: p.euid,
                rgid: p.gid,
                egid: p.egid,
            };
            if self.emit(&s)? == Flow::Stop {
                return Ok(Status::OK);
            }
            return Ok(self.io.status());
        }
        // the operands are copied so the row can be written while they are being walked
        let users: Vec<OsString> = self.a.users.clone();
        for spec in &users {
            if self.ctx.cancelled() {
                return Ok(Status::cancelled());
            }
            let r = match upstream::parse_user_spec(spec.as_os_str(), &Db { ctx: self.ctx }) {
                Ok(r) => r,
                Err(upstream::SpecError::NotFound) => {
                    self.no_such_user(spec.as_os_str(), None);
                    continue;
                }
                Err(upstream::SpecError::Range) => {
                    let e = io::Error::from_raw_os_error(crate::platform::ERANGE);
                    self.no_such_user(spec.as_os_str(), Some(&e));
                    continue;
                }
            };
            let s = Subject {
                name: Some(r.name.as_str()),
                ruid: r.uid,
                euid: r.uid,
                rgid: r.gid,
                egid: r.gid,
            };
            if self.emit(&s)? == Flow::Stop {
                return Ok(Status::OK);
            }
        }
        Ok(self.io.status())
    }

    /// `id.c:245-247`: `%s: no such user`, the operand quoted as the locale quotes it, and
    /// `error (0, errno, …)` — the errno `userspec.c` left behind, which for an operand
    /// that is simply not a user is none at all, and for digits too wide for `unsigned
    /// long` is `ERANGE` (`xstrtol.c:113-118`).
    fn no_such_user(&mut self, spec: &OsStr, errno: Option<&io::Error>) {
        let msg = format!("{}: no such user", quote_name(spec, QuoteStyle::Locale));
        let msg = match errno {
            Some(e) => format!("{msg}: {}", error_text(e)),
            None => msg,
        };
        let r = ErrRecord::new(crate::Id::META.name, msg);
        self.io.err_record(match errno {
            Some(e) => r.io(e),
            None => r,
        });
    }

    /// The row for one subject: the fields the mask asks for, and only then their values.
    fn emit(&mut self, s: &Subject<'_>) -> Result<Flow, RunError> {
        // the values first, then the row: the lookups report to the error port, and the
        // row builder holds the output port while it lives
        let values = self.row_values(s);
        let mut b = self.io.out().row();
        for (id, v) in values {
            b = b.set(id, v);
        }
        Ok(b.emit())
    }

    /// Which id each field carries (`src/schema.rs`'s table, GNU's `id.c:358-382, 431,
    /// 439`): the default format prints the real ids and names the effective ones beside
    /// them; `-u`/`-g` print the effective ids unless `-r` asks otherwise. Nothing is looked
    /// up for a field the settled mask does not ask for — `id -u` asks no name question at
    /// all, as GNU's `print_user` does not.
    fn row_values(&mut self, s: &Subject<'_>) -> Vec<(FieldId, Value)> {
        let real = self.a.real || self.mode == Mode::Full;
        let uid = if real { s.ruid } else { s.euid };
        let gid = if real { s.rgid } else { s.egid };

        let user = self
            .present(ID::USER)
            .then(|| self.user_name(uid))
            .flatten();
        let group = self
            .present(ID::GROUP)
            .then(|| self.group_name(gid))
            .flatten();
        let euid_user = self
            .present(ID::EUID_USER)
            .then(|| self.user_name(s.euid))
            .flatten();
        let egid_group = self
            .present(ID::EGID_GROUP)
            .then(|| self.group_name(s.egid))
            .flatten();
        let groups = if self.present(ID::GROUPS) {
            self.group_list(s)
        } else {
            Vec::new()
        };

        // The complaints about a name `-n` cannot find belong to this row and come before
        // its text: GNU looks the name up, says so, and only then writes the number it
        // falls back to (`print_user`, `id.c:336-348`; `print_group`,
        // `group-list.c:107-127`). The default format never makes one — it prints the bare
        // number without a word (`id.c:359-366`).
        if self.a.name {
            if self.present(ID::USER) && user.is_none() {
                self.io.err_record(ErrRecord::new(
                    crate::Id::META.name,
                    format!("cannot find name for user ID {uid}"),
                ));
            }
            if self.present(ID::GROUP) && group.is_none() && self.mode != Mode::GroupList {
                self.io.err_record(ErrRecord::new(
                    crate::Id::META.name,
                    format!("cannot find name for group ID {gid}"),
                ));
            }
            if self.mode == Mode::GroupList {
                for g in groups.iter().filter(|(_, n)| n.is_none()).map(|(g, _)| *g) {
                    self.io.err_record(ErrRecord::new(
                        crate::Id::META.name,
                        format!("cannot find name for group ID {g}"),
                    ));
                }
            }
        }

        let mut out: Vec<(FieldId, Value)> = Vec::new();
        let mut put = |id: FieldId, v: Value| out.push((id, v));
        if self.present(ID::UID) {
            put(ID::UID, Value::U64(u64::from(uid)));
        }
        if self.present(ID::USER) {
            put(ID::USER, name_value(user.as_deref()));
        }
        if self.present(ID::GID) {
            put(ID::GID, Value::U64(u64::from(gid)));
        }
        // `group` is set whenever the row asks for it, including with `-G`, whose own text
        // prints no standalone group name: a query may name the field (`--select '"group"'`
        // with `-G`), the mask is widened by the request (04 §2.2), and the core requires
        // every present field of the schema to be set
        // (`crates/gvnix-applet-api/src/output.rs:580`). The value is the name of the same id
        // the `gid` field carries, which is what `-g` would print.
        if self.present(ID::GROUP) {
            put(ID::GROUP, name_value(group.as_deref()));
        }
        if self.present(ID::GROUPS) {
            put(
                ID::GROUPS,
                Value::List(
                    groups
                        .iter()
                        .map(|(g, name)| {
                            Value::Map(vec![
                                (ID::GID, Value::U64(u64::from(*g))),
                                (ID::GROUP, name_value(name.as_deref())),
                            ])
                        })
                        .collect(),
                ),
            );
        }
        if self.present(ID::EUID) {
            put(ID::EUID, Value::U64(u64::from(s.euid)));
        }
        if self.present(ID::EGID) {
            put(ID::EGID, Value::U64(u64::from(s.egid)));
        }
        if self.present(ID::EUID_USER) {
            put(ID::EUID_USER, name_value(euid_user.as_deref()));
        }
        if self.present(ID::EGID_GROUP) {
            put(ID::EGID_GROUP, name_value(egid_group.as_deref()));
        }
        out
    }
}
/// A name, or `null` when the database has none: 04 §4 asks for `Value::Null` for a field
/// that genuinely has no value, and the formatter then prints the number, as GNU does.
fn name_value(name: Option<&str>) -> Value {
    match name {
        Some(n) => Value::from(n),
        None => Value::Null,
    }
}

/// The user databases, for `src/upstream/userspec.rs`.
struct Db<'a> {
    ctx: &'a RunCtx,
}

impl upstream::Db for Db<'_> {
    fn by_name(&self, name: &str) -> Option<upstream::Pass> {
        self.ctx.passwd_by_name(name).ok().flatten().map(pass)
    }

    fn by_uid(&self, uid: u32) -> Option<upstream::Pass> {
        self.ctx.passwd_by_uid(uid).ok().flatten().map(pass)
    }
}

/// The core's `Passwd` as the parser uses it (`struct passwd` in `id.c`'s reading).
fn pass(p: Passwd) -> upstream::Pass {
    upstream::Pass {
        name: p.name,
        uid: p.uid,
        gid: p.gid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The databases every in-process case here uses. The same two files, with the same
    /// names, are the `files:` of the golden cases that cover this behaviour.
    const NAMES: &str = "root:x:0:0:root:/root:/bin/bash\n\
                         ubuntu:x:1000:100:Ubuntu:/home/ubuntu:/bin/bash\n\
                         alice:x:1001:100:Alice:/home/alice:/bin/sh\n";
    const GROUPS: &str = "root:x:0:\ndialout:x:200:\nusers:x:100:ubuntu,alice\n\
                          sudo:x:27:ubuntu\nadm:x:4:ubuntu,alice\n";

    /// The fixture databases of the in-process cases, in a directory that goes away with the
    /// test. This is the `Scratch` guard `applets/chmod/src/run.rs:555-587` established: an
    /// assertion that trips unwinds, and `Drop` still removes the tree, so
    /// `cargo test -p applet-id` leaves nothing in `/tmp`. The name keeps the pid, so two runs
    /// cannot collide, and the test's own name, because cargo runs them in parallel threads.
    struct DbDir(PathBuf);

    impl DbDir {
        fn new() -> DbDir {
            let name = std::thread::current()
                .name()
                .unwrap_or("main")
                .replace([':', '/'], "_");
            let d =
                std::env::temp_dir().join(format!("gvnix-id-unit-{}-{name}", std::process::id()));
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
                eprintln!("id: test: remove {}: {e}", self.0.display());
            }
        }
    }

    fn e(args: &[&str], ids: &str) -> gvnix_applet_api::testing::RunOutput {
        let db = DbDir::new();
        let ev = db.env(ids);
        let refs: Vec<(&str, &str)> = ev.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        gvnix_applet_api::testing::run_env::<crate::Id>(args, b"", &refs)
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
    /// `(code, stdout, stderr)` of a run, as text.
    fn err(args: &[&str], ids: &str) -> (u8, String, String) {
        let o = e(args, ids);
        (
            o.code,
            String::from_utf8_lossy(&o.stdout).into_owned(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        )
    }

    const SELF: &str = "1000 1000 100 100 27,4";

    /// Spec card §7 pitfall 1: the default format, byte for byte as the reference writes
    /// it, including the euid/egid only when they differ and each with its own name
    /// (`id.c:368-382`).
    #[test]
    fn the_default_format() {
        assert_eq!(
            so(&[], SELF),
            "uid=1000(ubuntu) gid=100(users) groups=100(users),27(sudo),4(adm)\n"
        );
        // an euid/egid that differ are shown, and head the group list: the list is
        // `getgroups()` with the *effective* gid first (`id.c:388-393`)
        assert_eq!(
            so(&[], "1000 0 100 0 27,4"),
            "uid=1000(ubuntu) gid=100(users) euid=0(root) egid=0(root) \
             groups=0(root),27(sudo),4(adm)\n"
        );
        // an id with no name is printed as the number, and nothing is said about it
        assert_eq!(
            so(&[], "1234 1234 999 999"),
            "uid=1234 gid=999 groups=999\n"
        );
        // `-a` is ignored, and `--` leaves no operands
        assert_eq!(so(&["-a"], SELF), so(&[], SELF));
        assert_eq!(so(&["--"], SELF), so(&[], SELF));
        // one operand and no flags is the same format for that user
        assert_eq!(
            so(&["root"], SELF),
            "uid=0(root) gid=0(root) groups=0(root)\n"
        );
    }

    /// `-u`, `-g`, `-G`, each with `-n`, `-r` and `-z`, and the two group orders: the
    /// default format heads with the effective gid, `-G` with the real one.
    #[test]
    fn the_single_value_formats() {
        assert_eq!(so(&["-u"], SELF), "1000\n");
        assert_eq!(so(&["-g"], SELF), "100\n");
        assert_eq!(so(&["-un"], SELF), "ubuntu\n");
        assert_eq!(so(&["-gn"], SELF), "users\n");
        assert_eq!(so(&["-G"], SELF), "100 27 4\n");
        assert_eq!(so(&["-Gn"], SELF), "users sudo adm\n");
        assert_eq!(
            so(&["-G", "-r"], SELF),
            "100 27 4\n",
            "`-r` does not change `-G`"
        );
        assert_eq!(so(&["-z", "-u"], SELF), "1000\u{0}");
        assert_eq!(so(&["-Gz"], SELF), "100\u{0}27\u{0}4\u{0}");
        // a real gid that is not in the supplementary list is still first for `-G`, and
        // the effective one still heads the default list
        assert_eq!(
            so(&["-G"], "1000 1000 100 200 27,100"),
            "100 200 27\n",
            "real gid, effective gid, then the list without those two (`group-list.c:49-83`)"
        );
        assert_eq!(
            so(&[], "1000 1000 100 200 27,100"),
            "uid=1000(ubuntu) gid=100(users) egid=200(dialout) \
             groups=200(dialout),27(sudo),100(users)\n"
        );
    }

    /// A USER operand takes its ids from the user database, and its group list from
    /// `getgrouplist` — unless the operand was a number, which takes this process's
    /// `getgroups()` instead (`id.c:388-393`, `group-list.c:62`).
    #[test]
    fn user_operands() {
        // a named user: the login group first, then the group file's order
        assert_eq!(
            so(&["ubuntu"], "1000 1000 100 100 4,27"),
            "uid=1000(ubuntu) gid=100(users) groups=100(users),27(sudo),4(adm)\n",
            "a named user's list does not come from this process"
        );
        // the same user as a number: `id.c:252-253` puts the entry's name in `pw_name`,
        // so the list is `getgrouplist` for that user either way, not this process's
        assert_eq!(
            so(&["1000"], "1000 1000 100 100 4,27"),
            "uid=1000(ubuntu) gid=100(users) groups=100(users),27(sudo),4(adm)\n"
        );
        // `-G` for a named user: its login group first, then the file order
        assert_eq!(so(&["-G", "alice"], SELF), "100 4\n");
        assert_eq!(so(&["-Gn", "alice"], SELF), "users adm\n");
        assert_eq!(so(&["-un", "alice"], SELF), "alice\n");
        assert_eq!(so(&["-g", "alice"], SELF), "100\n");
        // a numeric operand is the ids of that user, never of this process
        assert_eq!(so(&["-u", "1001"], SELF), "1001\n");
        assert_eq!(
            so(&["1001"], "42 42 42 42 42"),
            "uid=1001(alice) gid=100(users) groups=100(users),4(adm)\n",
            "a numeric operand's list is the resolved user's, not this process's"
        );
        // several operands: one record each, in the order given
        assert_eq!(
            so(&["root", "alice"], SELF),
            "uid=0(root) gid=0(root) groups=0(root)\n\
             uid=1001(alice) gid=100(users) groups=100(users),4(adm)\n"
        );
        // `-Gz` with several users ends each record with two NULs (`id.c:451-455`), and
        // with one user, one
        assert_eq!(
            so(&["-Gz", "root", "alice"], SELF),
            "0\u{0}\u{0}100\u{0}4\u{0}\u{0}"
        );
        assert_eq!(so(&["-Gz", "root"], SELF), "0\u{0}");
        // `-z` with `-u` is one NUL-terminated value each
        assert_eq!(so(&["-zu", "root", "alice"], SELF), "0\u{0}1001\u{0}");
    }

    /// The answers for a USER operand that is not one (`id.c:245-247`): the reference's
    /// message, status 1, and the next operand still processed.
    #[test]
    fn no_such_user() {
        for args in [
            vec!["nouser-xyz"],
            vec!["-u", "nouser-xyz"],
            vec!["-G", "100000"],
            vec!["0x10"],
            vec!["root:wheel"],
            vec!["4294967295"],
            vec!["1000 "],
        ] {
            let (code, out, e) = err(&args, SELF);
            assert_eq!(code, 1, "{args:?}");
            assert!(out.is_empty(), "{args:?}");
            assert_eq!(
                e,
                format!("id: ‘{}’: no such user\n", args.last().expect("operand")),
                "{args:?}"
            );
        }
        // digits too wide for `unsigned long`: `strtoul` leaves ERANGE and the reference
        // prints it (measured)
        let (code, out, e) = err(&["18446744073709551616"], SELF);
        assert_eq!(code, 1);
        assert!(out.is_empty());
        assert_eq!(
            e,
            "id: ‘18446744073709551616’: no such user: Numerical result out of range\n"
        );
        // the run goes on after a bad operand, in the order given
        let (code, out, e) = err(&["nouser-xyz", "root"], SELF);
        assert_eq!((code, e.as_str()), (1, "id: ‘nouser-xyz’: no such user\n"));
        assert_eq!(out, "uid=0(root) gid=0(root) groups=0(root)\n");
        let (code, out, e) = err(&["root", "nouser-xyz", "alice"], SELF);
        assert_eq!((code, e.as_str()), (1, "id: ‘nouser-xyz’: no such user\n"));
        assert_eq!(
            out,
            "uid=0(root) gid=0(root) groups=0(root)\n\
             uid=1001(alice) gid=100(users) groups=100(users),4(adm)\n"
        );
    }

    /// `-n` on an id the database has no name for: the number is printed, the run says so
    /// once per id, and the status is 1 (`id.c:338-343`, `group-list.c:110-123`).
    #[test]
    fn a_name_that_is_not_there() {
        let ids = "1234 1234 998 998 997,27";
        let (code, out, e) = err(&["-un"], ids);
        assert_eq!(code, 1);
        assert_eq!(out, "1234\n");
        assert_eq!(e, "id: cannot find name for user ID 1234\n");
        let (code, out, e) = err(&["-gn"], ids);
        assert_eq!(code, 1);
        assert_eq!(out, "998\n");
        assert_eq!(e, "id: cannot find name for group ID 998\n");
        let (code, out, e) = err(&["-Gn"], ids);
        assert_eq!(code, 1);
        assert_eq!(out, "998 997 sudo\n");
        assert_eq!(
            e,
            "id: cannot find name for group ID 998\nid: cannot find name for group ID 997\n"
        );
        // without `-n` nothing is looked up and nothing is said
        assert_eq!(err(&["-u"], ids), (0, "1234\n".into(), String::new()));
        // and the default format says nothing either (spec card §7 pitfall 1)
        assert_eq!(
            err(&[], ids),
            (
                0,
                "uid=1234 gid=998 groups=998,997,27(sudo)\n".into(),
                String::new()
            )
        );
    }

    /// Card §3 and the three combination errors: nothing is written, and the status is 1
    /// (`id.c:191-205`, and `UsageError::unsupported` for `-Z`).
    #[test]
    fn refusals_change_nothing() {
        for args in [
            vec!["-Z"],
            vec!["--context"],
            vec!["-n"],
            vec!["-r"],
            vec!["-z"],
            vec!["-ug"],
            vec!["-n", "root"],
        ] {
            let (code, out, e) = err(&args, SELF);
            assert_eq!(code, 1, "{args:?}");
            assert!(out.is_empty(), "{args:?}");
            assert!(!e.is_empty(), "{args:?}");
        }
    }

    /// A database the hooks name but that is not there: no names anywhere (`getpwuid` and
    /// `getgrgid` answer null, and the reference prints the numbers), and the
    /// `getgrouplist` of a named user is the one failure it reports (`id.c:396-400`).
    #[test]
    fn a_missing_fake_database() {
        let run = |args: &[&str]| {
            let db = DbDir::new();
            let ev: Vec<(String, String)> = vec![
                ("GVNIX_TEST_IDS".into(), SELF.into()),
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
            gvnix_applet_api::testing::run_env::<crate::Id>(args, b"", &refs)
        };
        // the numbers stand, and this process's group list needs no group file
        let out = run(&[]);
        assert_eq!(out.code, 0, "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "uid=1000(ubuntu) gid=100 groups=100,27,4\n"
        );
        // `getgrouplist` cannot be answered: the row is printed without the groups part
        let out = run(&["ubuntu"]);
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "uid=1000(ubuntu) gid=100\n"
        );
        let e = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            e.starts_with("id: failed to get groups for user ‘ubuntu’: "),
            "{e}"
        );
        // and `-G` keeps the head it had already printed
        let out = run(&["-G", "ubuntu"]);
        assert_eq!(out.code, 1);
        assert_eq!(String::from_utf8_lossy(&out.stdout), "100\n");
    }

    /// A malformed `GVNIX_TEST_IDS` is an error, never the real system (docs/04 §0 row
    /// 0.46). The reference's word for a failed `geteuid`/`getuid` names the call it makes
    /// first for these flags and stops (`id.c:270-299`).
    #[test]
    fn an_unanswerable_process_has_no_ids() {
        for (args, want) in [
            (vec![], "cannot get effective UID"),
            (vec!["-u"], "cannot get effective UID"),
            (vec!["-ur"], "cannot get real UID"),
            (vec!["-g"], "cannot get effective GID"),
            (vec!["-G"], "cannot get real UID"),
        ] {
            let out = gvnix_applet_api::testing::run_env::<crate::Id>(
                &args,
                b"",
                &[("GVNIX_TEST_IDS", "1000 1000 100")],
            );
            assert_eq!(out.code, 1, "{args:?}");
            assert!(out.stdout.is_empty(), "{args:?}");
            let e = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(e.starts_with(&format!("id: {want}: ")), "{args:?}: {e}");
        }
    }

    /// What a row carries, per the mask of the arguments (spec card §4.1). The G6 goldens
    /// check the same values through `--emit jsonl`; here they are the `(field, value)`
    /// list the stage hands the port, which is what `--select` and `--sql` see.
    #[test]
    fn the_rows_and_the_mask() {
        assert_eq!(values(&["-u"], SELF), vec![(ID::UID, Value::U64(1000))]);
        assert_eq!(
            values(&["-un"], SELF),
            vec![
                (ID::UID, Value::U64(1000)),
                (ID::USER, Value::from("ubuntu")),
            ]
        );
        assert_eq!(values(&["-g"], SELF), vec![(ID::GID, Value::U64(100))]);
        assert_eq!(
            values(&["-G"], SELF),
            vec![(
                ID::GROUPS,
                Value::List(vec![
                    group(100, Some("users")),
                    group(27, Some("sudo")),
                    group(4, Some("adm")),
                ])
            )]
        );
        // the default format: every field, and each effective id named for itself
        let full = values(&[], SELF);
        assert_eq!(full.len(), 9);
        let got: Vec<(FieldId, Value)> = full.clone();
        assert!(got.contains(&(ID::UID, Value::U64(1000))));
        assert!(got.contains(&(ID::EUID, Value::U64(1000))));
        assert!(got.contains(&(ID::USER, Value::from("ubuntu"))));
        assert!(got.contains(&(ID::EUID_USER, Value::from("ubuntu"))));
        assert!(got.contains(&(ID::GROUP, Value::from("users"))));
        assert!(got.contains(&(ID::EGID_GROUP, Value::from("users"))));
        // an id with no name carries null; the text prints the number
        assert_eq!(
            values(&["-un"], "1234 1234 998 998"),
            vec![(ID::UID, Value::U64(1234)), (ID::USER, Value::Null)]
        );
        // `-r` changes which id the same field carries, never which fields
        assert_eq!(
            values(&["-u", "-r"], "1000 2000 100 100"),
            vec![(ID::UID, Value::U64(1000))]
        );
        assert_eq!(
            values(&["-u"], "1000 2000 100 100"),
            vec![(ID::UID, Value::U64(2000))]
        );
        assert_eq!(
            values(&["-g", "-r"], "1000 1000 100 200"),
            vec![(ID::GID, Value::U64(100))]
        );
        assert_eq!(
            values(&["-g"], "1000 1000 100 200"),
            vec![(ID::GID, Value::U64(200))]
        );
        // a query widens the mask to the field it reads (04 §2.2)
        let mut got = values_req(&["-u"], SELF, &["euid"]);
        got.sort_by_key(|(id, _)| *id);
        assert_eq!(
            got,
            vec![(ID::UID, Value::U64(1000)), (ID::EUID, Value::U64(1000))]
        );
        // …including a field `-G`'s own text never prints. Every present field of the schema
        // must be set (`crates/gvnix-applet-api/src/output.rs:580`), so the row carries the
        // group of the id `-g` would report, and the `groups` elements of such a row are
        // keyed by the names of those fields in the text formats (api-0.57).
        let mut got = values_req(&["-G"], SELF, &["gid", "group"]);
        got.sort_by_key(|(id, _)| *id);
        assert_eq!(
            got,
            vec![
                (ID::GID, Value::U64(100)),
                (ID::GROUP, Value::from("users")),
                (
                    ID::GROUPS,
                    Value::List(vec![
                        group(100, Some("users")),
                        group(27, Some("sudo")),
                        group(4, Some("adm")),
                    ])
                ),
            ]
        );
    }

    /// A `groups` element as the row carries it (`src/schema.rs`).
    fn group(gid: u32, name: Option<&str>) -> Value {
        Value::Map(vec![
            (ID::GID, Value::U64(u64::from(gid))),
            (ID::GROUP, name_value(name)),
        ])
    }

    /// The fields and values the stage would hand the port for these arguments.
    fn values(args: &[&str], ids: &str) -> Vec<(FieldId, Value)> {
        values_req(args, ids, &[])
    }

    fn values_req(args: &[&str], ids: &str, req: &[&str]) -> Vec<(FieldId, Value)> {
        let a = crate::args::parse_args(args);
        let d = crate::plan::describe(
            &a,
            &[],
            &Requirements {
                fields: (!req.is_empty()).then(|| req.iter().map(|s| s.to_string()).collect()),
                filters: Vec::new(),
                ..Default::default()
            },
            &PlanCtx::default(),
        )
        .expect("describe");
        let db = DbDir::new();
        let ev = db.env(ids);
        let stage_env: std::collections::BTreeMap<OsString, OsString> = ev
            .into_iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect();
        let ctx = RunCtx::new(".".into(), stage_env, 0, Default::default());
        let mut sink = StageIo::new(
            Box::new(std::io::empty()),
            Box::new(std::io::sink()),
            Box::new(std::io::sink()),
        );
        let mut r = Run {
            a: &a,
            ctx: &ctx,
            io: &mut sink,
            mode: Mode::of(&a),
            schema: d.schema,
            ids: None,
        };
        // the subject of the current process, exactly as `run` builds it
        let p = ctx.process_ids().expect("the fakes answer");
        r.row_values(&Subject {
            name: None,
            ruid: p.uid,
            euid: p.euid,
            rgid: p.gid,
            egid: p.egid,
        })
    }
}
