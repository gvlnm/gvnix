use gvnix_applet_api::prelude::*;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use crate::args::{ChownArgs, Traverse};
use crate::schema::CHOWN;
use crate::text::Change;
use crate::upstream::userspec::{self, OwnerSpec, SpecError};

// errno numbers as the pinned reference has them (asm-generic/errno.h on Linux), so that
// `error_text` prints the system's message (04 §7).
const ENOENT: i32 = 2;
/// `EOPNOTSUPP`, what a system that cannot change the owner of a symbolic link answers
/// (`chown-core.c:331-337` treats that one as "not applied", not as a failure).
const EOPNOTSUPP: i32 = 95;

/// What one `chown` run asks for: the ids to set, and the *names* GNU prints beside
/// them. `None` for an id means "leave it alone" — GNU's `-1` (`chown.c:145-146`).
#[derive(Clone, Debug, Default)]
struct Target {
    uid: Option<u32>,
    gid: Option<u32>,
    user_name: Option<Vec<u8>>,
    group_name: Option<Vec<u8>>,
}

impl Target {
    /// `new_usr`/`new_grp` as `change_file_owner` builds them (`chown-core.c:503-508`):
    /// the text the user wrote when that part was a name, else the decimal id, else
    /// nothing when the request does not touch that part.
    fn new_usr(&self) -> Option<Vec<u8>> {
        self.user_name
            .clone()
            .or_else(|| self.uid.map(|u| u.to_string().into_bytes()))
    }

    fn new_grp(&self) -> Option<Vec<u8>> {
        self.group_name
            .clone()
            .or_else(|| self.gid.map(|g| g.to_string().into_bytes()))
    }

    /// The row's `new_owner`: GNU's `spec` (`chown-core.c:120-137`, `user_group_str`)
    /// byte for byte — `4` for `:4`, as GNU prints it. What the request touched is not in
    /// it: the same text is a group asked by number and an owner asked by number, and GNU
    /// tells those apart by the *request*, not by the file (`describe_change` tests `user
    /// ?` and `group ?` at `chown-core.c:176-196`), which is what `text::Parts` says.
    fn spec_text(&self) -> Option<Vec<u8>> {
        user_group_str(self.new_usr().as_deref(), self.new_grp().as_deref())
    }
}

/// `--from=CURRENT_OWNER:CURRENT_GROUP`: the ids a file must have for the request to
/// touch it (`chown.c:201-207`, `required_uid`/`required_gid`).
#[derive(Clone, Debug, Default)]
struct Filter {
    uid: Option<u32>,
    gid: Option<u32>,
}

/// `user_group_str` (`chown-core.c:120-137`), which is `chown-core.c`'s only way of
/// naming an owner: the two parts joined with `:`, each part left out when the request
/// does not touch it, and nothing at all when it touches neither.
fn user_group_str(u: Option<&[u8]>, g: Option<&[u8]>) -> Option<Vec<u8>> {
    match (u, g) {
        (Some(u), Some(g)) => Some([u, b":", g].concat()),
        (Some(u), None) => Some(u.to_vec()),
        (None, Some(g)) => Some(g.to_vec()),
        (None, None) => None,
    }
}

/// `chown`: change the owner and/or group of each FILE, walking with `-R` as GNU's
/// `chown_files`/`change_file_owner` do (`src/chown-core.c:287-530`) with the `fts`
/// flags `src/chown.c:163-241` chooses:
///
/// * a directory met while walking is changed **after** what is under it: `fts` presents
///   it first as `FTS_D`, which `change_file_owner` only checks for `--preserve-root`
///   (`chown-core.c:303-320`), and the change belongs to the `FTS_DP` visit;
/// * with `-R` and no `-H`/`-L` the links in the tree are changed *themselves*:
///   `chown.c:231-240` forces `dereference = 0`, so `-R` implies `-h` for what it walks;
/// * `-h`/`--dereference` decides that everywhere else, and `-H`/`-L` only which links
///   the walk descends into;
/// * every name is spelled from the operand as the user wrote it, because that is the
///   name `ent->fts_path` prints.
struct Walker<'a> {
    a: &'a ChownArgs,
    ctx: &'a mut RunCtx,
    io: &'a mut StageIo,
    /// The ids and names of this run: from the spec operand or from `--reference`.
    t: Target,
    /// `--from`.
    filter: Filter,
    /// The row's `new_owner`, which is the same for every file.
    spec_text: Option<Vec<u8>>,
    /// Whether the request touches the owner (`user != nullptr` in `describe_change`).
    want_user: bool,
    /// Whether the request touches the group.
    want_group: bool,
    /// `chopt.affect_symlink_referent` (`chown.c:240`).
    affect_referent: bool,
    /// How the walk treats symbolic links, after `chown.c:231-241`.
    traverse: Traverse,
    /// The `(dev, ino)` of `/`, with `-R --preserve-root` (`lib/root-dev-ino.h`).
    root: Option<(u64, u64)>,
    /// The identities of the directories the walk is inside, for the cycle rule.
    ancestors: Vec<(u64, u64)>,
    /// Set by a `walk` whose directory could not be opened (`FTS_DNR`), so that its
    /// caller does not change that directory after all.
    dnr: bool,
    /// Whether the walk may leave an entry unstatted — `chown_files`'s `FTS_NOSTAT`
    /// (`chown-core.c:546-552`).
    no_stat: bool,
    /// GNU's `ok`: false as soon as one file failed.
    ok: bool,
}

pub fn run(a: &ChownArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let mut w = Walker {
        a,
        ctx,
        io,
        t: Target::default(),
        filter: Filter::default(),
        spec_text: None,
        want_user: false,
        want_group: false,
        affect_referent: true,
        traverse: Traverse::Physical,
        root: None,
        ancestors: Vec::new(),
        dnr: false,
        no_stat: false,
        ok: true,
    };

    // `--from` is read while the options are (`chown.c:201-207`), so it comes first.
    if let Some(spec) = &a.from {
        let resolved = {
            let db = Db(&mut *w.ctx);
            userspec::parse_user_spec(spec.as_encoded_bytes(), &db)
        };
        match resolved {
            Ok(o) => {
                if o.warning {
                    w.warn_dot(spec);
                }
                w.filter = Filter {
                    uid: o.uid,
                    gid: o.gid,
                };
            }
            Err(e) => return Ok(w.spec_error(e, spec)),
        }
    }

    // `--reference=RFILE` (`chown.c:276-286`): its ids, and the names of those ids,
    // stand in for the spec operand. Its failure is `error (EXIT_FAILURE, errno, …)`:
    // one line, status 1, and no file is touched.
    if let Some(r) = &a.reference {
        let p = Path::new(r);
        match w.ctx.fs().metadata(p, true) {
            // "RFILE is always dereferenced" (`chown.c:104`, its own `--help`); measured
            // with a link, the target's ids are taken.
            Ok(m) => {
                let uid = m.uid.unwrap_or(u32::MAX);
                let gid = m.gid.unwrap_or(u32::MAX);
                w.t = Target {
                    uid: Some(uid),
                    gid: Some(gid),
                    user_name: Some(w.uid_text(uid)),
                    group_name: Some(w.gid_text(gid)),
                };
            }
            Err(e) => {
                w.record(p, "failed to get attributes of", Some(&e), true);
                return Ok(Status::code(1));
            }
        }
    } else if let Some(spec) = &a.spec {
        let resolved = {
            let db = Db(&mut *w.ctx);
            userspec::parse_user_spec(spec.as_encoded_bytes(), &db)
        };
        match resolved {
            Ok(o) => {
                if o.warning {
                    w.warn_dot(spec);
                }
                w.t = target_of(o);
                // chown.c:294-299: a named group with no owner still gets owner-shaped
                // messages, with an empty owner name.
                if w.t.user_name.is_none() && w.t.group_name.is_some() {
                    w.t.user_name = Some(Vec::new());
                }
            }
            Err(e) => return Ok(w.spec_error(e, spec)),
        }
    }
    w.spec_text = w.t.spec_text();
    w.want_user = w.t.new_usr().is_some();
    w.want_group = w.t.new_grp().is_some();

    // `chown.c:231-241`: without `-R` the traversal is `FTS_PHYSICAL` whatever `-H`/`-L`
    // said; with `-R` and no `-H`/`-L` the links are not followed either, and
    // `--dereference` was already refused by `parse()`.
    w.traverse = if a.recursive {
        a.traverse.unwrap_or(Traverse::Physical)
    } else {
        Traverse::Physical
    };
    w.affect_referent = match a.dereference {
        Some(d) => d,
        None => !(a.recursive && matches!(w.traverse, Traverse::Physical)),
    };

    // `chown_files` uses `fts`'s `FTS_NOSTAT` when nothing in the run needs to know what
    // an entry *is*: no `--from`, no `-v`/`-c`, no `--preserve-root`, and the links are
    // not being dereferenced (`chown-core.c:546-552`, the same test as the `do_chown =
    // true` branch at 380-387). It is observable: with `FTS_NOSTAT` an entry whose name
    // cannot be resolved is diagnosed by the failed `chown`, not by a failed `stat` —
    // `changing ownership of 'd/no-x/y': Permission denied`, where asking for the ids
    // first gives `cannot access` (golden `chown-err-permission` against
    // `chown -Rv`, which does ask).
    w.no_stat = !(w.filter.uid.is_some()
        || w.filter.gid.is_some()
        || a.verbose
        || a.changes
        || w.root.is_some()
        || w.affect_referent);

    // `-R --preserve-root` looks `/` up once (`chown.c:303-309`).
    if a.recursive && a.preserve_root {
        match w.ctx.fs().metadata(Path::new("/"), true) {
            Ok(m) => w.root = m.identity(),
            Err(e) => {
                w.record(
                    Path::new("/"),
                    "failed to get attributes of",
                    Some(&e),
                    true,
                );
                return Ok(Status::code(1));
            }
        }
    }

    for op in &a.files {
        if w.ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        // `fts_open` keeps the operand as spelled, except that a run of trailing slashes
        // becomes one (measured, as for `chmod`: `chown -R -v 1000 d//` reports `d/`).
        let name = fts_name(op.as_os_str());
        if op.as_encoded_bytes().is_empty() {
            // `fts_open` answers ENOENT for an empty name (gnulib `fts.c`:
            // `if ((len = strlen (p)) == 0) { errno = ENOENT; return NULL; }`), and the
            // reference reports `cannot access ’’: No such file or directory` (measured).
            let e = io::Error::from_raw_os_error(ENOENT);
            if w.stat_failed(&name, &e)? == Flow::Stop {
                break;
            }
            continue;
        }
        if w.visit_top(&name)? == Flow::Stop {
            break;
        }
    }
    if !w.ok {
        w.io.set_failed(1);
    }
    Ok(w.io.status())
}

/// The resolved spec, as `chown.c:281-285` stores it in `struct Chown_option`.
fn target_of(o: OwnerSpec) -> Target {
    Target {
        uid: o.uid,
        gid: o.gid,
        user_name: o.user_name,
        group_name: o.group_name,
    }
}

impl Walker<'_> {
    /// One operand, as `fts_open` and the first `fts_read` give it: statted through a
    /// link when the traversal follows (`FTS_LOGICAL`, or `FTS_COMFOLLOW` for a
    /// command-line argument), and by `lstat` otherwise.
    fn visit_top(&mut self, path: &Path) -> Result<Flow, RunError> {
        let follow = matches!(self.traverse, Traverse::Logical | Traverse::Comfollow);
        match self.stat_as(path, follow) {
            Err(e) => self.stat_failed(path, &e),
            // An operand: reached by path, as `fts_open` names it. Everything the walk
            // finds later is reached through a handle (`at`, below).
            Ok(m) => self.process(path, &m, None),
        }
    }

    /// What `fts_stat` reports for a name: when the traversal follows links, a name whose
    /// `stat` fails but whose `lstat` gives a symbolic link is the link itself
    /// (`FTS_SLNONE`); anything else is a failed stat (`FTS_NS`).
    fn stat_as(&self, p: &Path, follow: bool) -> io::Result<FileMeta> {
        if !follow {
            return self.ctx.fs().metadata(p, false);
        }
        match self.ctx.fs().metadata(p, true) {
            Ok(m) => Ok(m),
            Err(e) => match self.ctx.fs().metadata(p, false) {
                Ok(l) if l.kind == FileKind::Symlink => Ok(l),
                _ => Err(e),
            },
        }
    }

    /// The same through the handle of the directory the entry is in (`statx` on the
    /// descriptor, no path resolution above it).
    fn stat_at(&self, h: &DirHandle, name: &OsStr, follow: bool) -> io::Result<FileMeta> {
        if !follow {
            return h.metadata_at(name, false);
        }
        match h.metadata_at(name, true) {
            Ok(m) => Ok(m),
            Err(e) => match h.metadata_at(name, false) {
                Ok(l) if l.kind == FileKind::Symlink => Ok(l),
                _ => Err(e),
            },
        }
    }

    /// One entry. For a directory with `-R`, the walk comes first and the change after
    /// it — the `FTS_D`/`FTS_DP` pair (`chown-core.c:303-321`).
    ///
    /// `at` says how this entry is reached, exactly as `change_file_owner` does: an entry
    /// the *walk* found is handled through the descriptor of the directory that listed it
    /// (`Some((h, name))` — `lchownat (fts->fts_cwd_fd, file, …)`, `chown-core.c:421-423`,
    /// and its `chownat` twin at 445-455), and `path` is only the spelling `fts_path`
    /// prints. `None` is an operand named on the command line, the one entry reached by
    /// path, which is also the one `FTS_COMFOLLOW` (`-H`) follows a link for.
    fn process(
        &mut self,
        path: &Path,
        entry: &FileMeta,
        at: Option<(&DirHandle, &OsStr)>,
    ) -> Result<Flow, RunError> {
        if entry.kind == FileKind::Dir && self.a.recursive {
            // `FTS_D`: only the `--preserve-root` test runs at this visit.
            if self.is_root(entry) {
                return Ok(self.refuse_root(path));
            }
            // A directory that repeats one already on the path is `FTS_DC`:
            // `chown-core.c:359-365` neither descends nor warns (a cycle warning belongs
            // to `-P -R`, and `-P` cannot meet a cycle: `lib/xfts.c:54-64`). Measured:
            // with `a/b/c/up -> ..`, `chown -v -R -L 1000 a` names `a/b/c/up` once, as
            // the directory its stat describes, and goes no further.
            let cycle = entry
                .identity()
                .is_some_and(|id| self.ancestors.contains(&id));
            if !cycle {
                // `dnr` belongs to this one directory: what a nested walk did must not
                // answer for it.
                let outer = std::mem::take(&mut self.dnr);
                let flow = self.walk(path, entry, at)?;
                let dnr = std::mem::replace(&mut self.dnr, outer);
                if flow == Flow::Stop {
                    return Ok(Flow::Stop);
                }
                if dnr {
                    // The directory could not be opened: `FTS_DNR` takes the place of the
                    // post-order visit (`chown-core.c:321-324, 352-357`), so this entry
                    // is never changed.
                    return Ok(Flow::Continue);
                }
            }
        }
        self.change_file(path, entry, at)
    }

    /// The `FTS_NOSTAT` branch of `change_file_owner` (`chown-core.c:380-387`): no ids
    /// to compare, no `--from` to answer, and nothing to report — `do_chown` is simply
    /// true, and the only outcome that speaks is the failed call.
    fn change_unstat(
        &mut self,
        path: &Path,
        at: Option<(&DirHandle, &OsStr)>,
    ) -> Result<Flow, RunError> {
        // `affect_referent` is false whenever this branch is reachable (it is part of the
        // test at `chown-core.c:380-383`), so the link is what is changed.
        let r = match at {
            Some((h, name)) => h.set_owner_at(name, self.t.uid, self.t.gid, false),
            None => self.ctx.fs().set_owner(path, self.t.uid, self.t.gid, false),
        };
        if let Err(e) = r {
            let what = if self.t.uid.is_some() {
                "changing ownership of"
            } else {
                "changing group of"
            };
            self.record(path, what, Some(&e), false);
            self.ok = false;
        }
        Ok(Flow::Continue)
    }

    /// `FTS_NS` (`chown-core.c:326-344`): the entry's own stat failed. This and
    /// `FTS_DNR` are the two `CH_FAILED` lines with no ids to name.
    fn stat_failed(&mut self, path: &Path, e: &io::Error) -> Result<Flow, RunError> {
        self.record(path, "cannot access", Some(e), false);
        self.ok = false;
        Ok(self.report(path, Change::Failed))
    }

    /// `FTS_DNR` (`chown-core.c:352-357`): a directory the walk could not read. It is
    /// never changed at all — the reference's `ok` is false before the call would run
    /// (measured for `d/s` at mode 000: `cannot read directory 'd/s': Permission
    /// denied`, `failed to change ownership of 'd/s' to 1000`, status 1).
    fn dir_unreadable(&mut self, path: &Path, e: &io::Error) -> Flow {
        self.record(path, "cannot read directory", Some(e), false);
        self.ok = false;
        self.report(path, Change::Failed)
    }

    /// The dereference, the `--from` test, the call and the report, in
    /// `change_file_owner`'s order (`chown-core.c:367-515`).
    fn change_file(
        &mut self,
        path: &Path,
        entry: &FileMeta,
        at: Option<(&DirHandle, &OsStr)>,
    ) -> Result<Flow, RunError> {
        let mut ok = true;
        let mut symlink_changed = true;
        // `file_stats`: the ids the reference compares and reports. `None` is its
        // `nullptr`, which is what makes a `failed to change … to …` line without a
        // `from` part.
        let mut stats: Option<FileMeta> = Some(entry.clone());

        // chown-core.c:396-410: when the request affects a link's referent, the entry is
        // statted again *through* the link, and a failure is its own message.
        if self.affect_referent && entry.kind == FileKind::Symlink {
            let deref = match at {
                // `fstatat (fts->fts_cwd_fd, file, …, 0)` (`chown-core.c:399`).
                Some((h, name)) => h.metadata_at(name, true),
                None => self.ctx.fs().metadata(path, true),
            };
            match deref {
                Ok(m) => stats = Some(m),
                Err(e) => {
                    self.record(path, "cannot dereference", Some(&e), false);
                    ok = false;
                    // The reference reads an uninitialized `struct stat` here, so the
                    // owner it prints is whatever was on the stack: measured as `root`
                    // twice and as `254960640` once. Nothing reproducible to match, so
                    // the row says nothing about the old owner (NOTES.md).
                    stats = None;
                }
            }
        }

        // chown-core.c:411-417: a directory that *is* `/` is refused at any visit — the
        // `-L` route to a symbolic link to `/`, which `process` has not seen.
        if ok && entry.kind == FileKind::Dir && stats.as_ref().is_some_and(|m| self.is_root(m)) {
            return Ok(self.refuse_root(path));
        }

        // chown-core.c:425-431: `do_chown` answers to `--from`.
        let matches_filter = stats.as_ref().is_some_and(|m| {
            (self.filter.uid.is_none() || self.filter.uid == m.uid)
                && (self.filter.gid.is_none() || self.filter.gid == m.gid)
        });
        let do_chown = ok && matches_filter;

        if do_chown {
            let r = match at {
                Some((h, name)) => {
                    h.set_owner_at(name, self.t.uid, self.t.gid, self.affect_referent)
                }
                None => self
                    .ctx
                    .fs()
                    .set_owner(path, self.t.uid, self.t.gid, self.affect_referent),
            };
            if let Err(e) = r {
                if e.raw_os_error() == Some(EOPNOTSUPP) && entry.kind == FileKind::Symlink {
                    // chown-core.c:329-337: a system that cannot change a link's owner is
                    // not an error, and gets its own line.
                    symlink_changed = false;
                } else {
                    // chown-core.c:339-345: `changing ownership of` when an owner was
                    // asked for, `changing group of` otherwise — the test is the id, not
                    // the name.
                    let what = if self.t.uid.is_some() {
                        "changing ownership of"
                    } else {
                        "changing group of"
                    };
                    self.record(path, what, Some(&e), false);
                    ok = false;
                    // GNU's `ok &= change_file_owner (…)` (`chown-core.c:528`): a failed
                    // call fails the run, whether or not `-f` hid the message.
                    self.ok = false;
                }
            }
        }

        // chown-core.c:497-515: what happened, and whether `-c` reports it.
        let same_ids = stats.as_ref().is_some_and(|m| {
            (self.t.uid.is_none() || self.t.uid == m.uid)
                && (self.t.gid.is_none() || self.t.gid == m.gid)
        });
        let changed = do_chown && ok && symlink_changed && !same_ids;
        let change = if !ok {
            Change::Failed
        } else if !symlink_changed {
            Change::NotApplied
        } else if !changed {
            Change::NoChangeRequested
        } else {
            Change::Succeeded
        };
        if !(self.a.verbose || (self.a.changes && changed)) {
            return Ok(Flow::Continue);
        }
        // `old_spec` (`chown-core.c:168-170`): the file's own ids, named, but only the
        // parts the request touches.
        let old = stats.as_ref().and_then(|m| {
            let un = self.uid_text(m.uid.unwrap_or(0));
            let gn = self.gid_text(m.gid.unwrap_or(0));
            user_group_str(
                self.want_user.then_some(un.as_slice()),
                self.want_group.then_some(gn.as_slice()),
            )
        });
        Ok(self.emit(path, old, change))
    }

    /// Descend into a directory. Only an **operand** is opened by path, and it is opened
    /// through a link when the traversal follows one at the top (`FTS_LOGICAL`, or
    /// `FTS_COMFOLLOW` for a command-line argument). Everything the walk found is entered
    /// through the handle of the directory that listed it (`DirHandle::open_dir_at`,
    /// api-0.53) — with `open_dir_at_following` (api-0.56) when the traversal follows
    /// links, which below the top means `-L` and never `-H`. Measured: `chown -RHv 1000
    /// d d/ld` walks `d/ld` twice, once as an operand and once as a name inside `d`,
    /// where it is only a link.
    fn walk(
        &mut self,
        dir: &Path,
        entry: &FileMeta,
        at: Option<(&DirHandle, &OsStr)>,
    ) -> Result<Flow, RunError> {
        let opened = match at {
            // The name is one component resolved against the held descriptor, so no
            // component above it is re-resolved and a renamed parent cannot move the
            // walk: `fts` opens a subdirectory with `openat (dir_fd, name, …)`.
            Some((h, name)) => {
                if matches!(self.traverse, Traverse::Logical) {
                    h.open_dir_at_following(name)
                } else {
                    h.open_dir_at(name)
                }
            }
            None => {
                let follow = matches!(self.traverse, Traverse::Logical | Traverse::Comfollow);
                self.ctx.fs().open_dir(dir, follow)
            }
        };
        let h = match opened {
            Ok(h) => h,
            Err(e) => {
                self.dnr = true;
                return Ok(self.dir_unreadable(dir, &e));
            }
        };
        let id = entry
            .identity()
            .or_else(|| h.metadata().ok().and_then(|m| m.identity()));
        if let Some(id) = id {
            self.ancestors.push(id);
        }
        let flow = self.walk_handle(&h, dir);
        if id.is_some() {
            self.ancestors.pop();
        }
        flow
    }

    fn walk_handle(&mut self, h: &DirHandle, dir: &Path) -> Result<Flow, RunError> {
        // The listing, every entry's stat, the dereferencing stat and the change itself
        // all go through this handle: a name is resolved relative to the open descriptor,
        // so the walk cannot be sent out of the tree it entered by a directory swapped for
        // a link (`DirHandle::entries`, api-0.53; `set_owner_at` and
        // `open_dir_at`/`open_dir_at_following`, api-0.56 — CONTRACT_REQUEST.md 1). Only
        // an operand, named on the command line, is reached by path, because that is the
        // one entry GNU follows a link for (`FTS_COMFOLLOW`). Measured with the review's
        // `chown-review/race.sh` (20,000 files in `t/a`, `t/a` swapped for a link to
        // `victim/` a quarter of the way through `chown -R :adm t`): a walk that changed
        // by path gave 6,403 and 5,710 of the victim's files group `adm` and exit 1,
        // where GNU changed none and exited 0; by handle, no file of `victim/` is touched
        // (PR.md, this tip).
        let (entries, err) = h.entries();
        if let Some(e) = err {
            // `FTS_ERR` (`chown-core.c:346-350`): the name alone with its errno, quoted
            // only when it needs it (`quotef`, unlike the other lines' `quoteaf`).
            if !self.a.silent {
                let msg = format!("{}: {}", quote_path(dir), error_text(&e));
                self.io.err_record(
                    ErrRecord::new(crate::Chown::META.name, msg)
                        .path(dir)
                        .io(&e),
                );
            }
            self.ok = false;
        }
        for en in entries {
            if self.ctx.cancelled() {
                return Ok(Flow::Stop);
            }
            let name = en.name;
            let full = dir.join(&name);
            // `d_type` says what the entry is without a `stat`; `None` is the file
            // system not knowing, which is the case `fts` stats for.
            let known_not_dir = matches!(en.kind, Some(k) if k != FileKind::Dir);
            if self.no_stat && known_not_dir {
                // `fts` did not stat this entry, so nothing here may either. A directory
                // is still stat'd: the walk needs it to descend (`fts.c`'s short stat for
                // `DT_DIR` even under `FTS_NOSTAT`).
                if self.change_unstat(&full, Some((h, name.as_os_str())))? == Flow::Stop {
                    return Ok(Flow::Stop);
                }
                continue;
            }
            // Inside a tree only `-L` follows a link (`FTS_LOGICAL`), and for a link
            // whose target is not there `fts` reports the link itself, not a failed stat
            // (`FTS_SLNONE`) — which is why `-RL` on a dangling link says `cannot
            // dereference`, the same message the operand route gives (`chown-core.c:
            // 396-405`; measured against the reference on the `tree` corpus).
            let follow = matches!(self.traverse, Traverse::Logical);
            match self.stat_at(h, &name, follow) {
                Err(e) => {
                    if self.stat_failed(&full, &e)? == Flow::Stop {
                        return Ok(Flow::Stop);
                    }
                }
                Ok(m) => {
                    if self.is_root(&m) && m.kind == FileKind::Dir {
                        // `ROOT_DEV_INO_CHECK` at the `FTS_D` visit: this directory is
                        // `/`, so neither it nor anything under it is touched.
                        if self.refuse_root(&full) == Flow::Stop {
                            return Ok(Flow::Stop);
                        }
                        continue;
                    }
                    if self.process(&full, &m, Some((h, name.as_os_str())))? == Flow::Stop {
                        return Ok(Flow::Stop);
                    }
                }
            }
        }
        Ok(Flow::Continue)
    }

    /// Whether this entry is `/` (`ROOT_DEV_INO_CHECK`, `lib/root-dev-ino.h:30-31`), by
    /// `(dev, ino)` so that a bind mount of `/` cannot slip past `--preserve-root`.
    fn is_root(&self, m: &FileMeta) -> bool {
        self.root.is_some() && m.identity().is_some() && self.root == m.identity()
    }

    /// `ROOT_DEV_INO_WARN` (`lib/root-dev-ino.h:33-45`): two lines, no descent, and the
    /// run fails. Only a name spelled exactly `/` is printed plain; any other spelling
    /// says what it is the same as (measured: with `ld -> /`,
    /// `chown -v -RL --preserve-root 1000 ld` reports
    /// `it is dangerous to operate recursively on 'ld' (same as '/')`).
    fn refuse_root(&mut self, path: &Path) -> Flow {
        let q = quote_name(path.as_os_str(), QuoteStyle::ShellEscapeAlways);
        let same = if path.as_os_str() == "/" {
            String::new()
        } else {
            format!(
                " (same as {})",
                quote_name(OsStr::new("/"), QuoteStyle::ShellEscapeAlways)
            )
        };
        let a = self.io.err_record(ErrRecord::new(
            crate::Chown::META.name,
            format!("it is dangerous to operate recursively on {q}{same}"),
        ));
        if a == Flow::Stop {
            self.ok = false;
            return Flow::Stop;
        }
        self.io.err_record(ErrRecord::new(
            crate::Chown::META.name,
            "use --no-preserve-root to override this failsafe".to_string(),
        ));
        self.ok = false;
        Flow::Continue
    }

    /// `chown: invalid user: ‘x’`, `invalid group`, `invalid spec`, then status 1 with
    /// no Try line (`chown.c:282-283` and 201-207:
    /// `error (EXIT_FAILURE, 0, "%s: %s", e, quote (…))`).
    fn spec_error(&mut self, e: SpecError, spec: &OsStr) -> Status {
        let msg = format!("{}: {}", e.message(), quote_name(spec, QuoteStyle::Locale));
        self.io
            .err_record(ErrRecord::new(crate::Chown::META.name, msg));
        Status::code(1)
    }

    /// `chown: warning: '.' should be ':': ‘x’`, and the run goes on, and stays a
    /// success: `error (0, 0, …)` with `warn` set (`chown.c:206`, `282`,
    /// `userspec.c:279`). Not `err_record`, whose status would be 1: a warning fails
    /// nothing. The err port is the plain-line route `ls` and `find` use for the same
    /// kind of message (04 §4, `StageIo::err`).
    fn warn_dot(&mut self, spec: &OsStr) {
        let msg = format!(
            "chown: warning: '.' should be ':': {}",
            quote_name(spec, QuoteStyle::Locale)
        );
        let _ = self.io.err().line(msg.as_bytes());
    }

    /// `error (0, errno, _("<what> %s"), quoteaf (…))`, or the same without an errno;
    /// silent under `-f`, but the run still fails. A `fatal` one is printed whatever
    /// `-f` says (`chown.c:278`, `error (EXIT_FAILURE, errno, …)`).
    fn record(&mut self, path: &Path, what: &str, e: Option<&io::Error>, fatal: bool) -> Flow {
        if self.a.silent && !fatal {
            return Flow::Continue;
        }
        let name = quote_name(path.as_os_str(), QuoteStyle::ShellEscapeAlways);
        let msg = match e {
            Some(x) => format!("{what} {name}: {}", error_text(x)),
            // `error (0, 0, …)`: no errno to print.
            None => format!("{what} {name}"),
        };
        let mut r = ErrRecord::new(crate::Chown::META.name, msg).path(path);
        if let Some(x) = e {
            r = r.io(x);
        }
        self.io.err_record(r)
    }

    /// One `-v` row for an entry that was never statted, and so has no ids to name.
    fn report(&mut self, path: &Path, change: Change) -> Flow {
        if !self.a.verbose {
            return Flow::Continue;
        }
        self.emit(path, None, change)
    }

    /// One row for `-v`/`-c`, in the shape `src/schema.rs` documents.
    fn emit(&mut self, path: &Path, old: Option<Vec<u8>>, change: Change) -> Flow {
        let changed = match change {
            Change::Succeeded => Some(true),
            Change::Failed => None,
            Change::NoChangeRequested | Change::NotApplied => Some(false),
        };
        self.io
            .out()
            .row()
            .set(CHOWN::PATH, path.as_os_str())
            .set(
                CHOWN::OLD_OWNER,
                old.as_deref().map_or(Value::Null, Value::from),
            )
            .set(
                CHOWN::NEW_OWNER,
                self.spec_text.as_deref().map_or(Value::Null, Value::from),
            )
            .set(CHOWN::CHANGED, changed.map_or(Value::Null, Value::from))
            .emit()
    }

    /// `uid_to_name` (`chown-core.c:115-121`): the name of a uid, or its number.
    fn uid_text(&self, uid: u32) -> Vec<u8> {
        match self.ctx.passwd_by_uid(uid) {
            Ok(Some(p)) => p.name.into_bytes(),
            _ => uid.to_string().into_bytes(),
        }
    }

    /// `gid_to_name` (`chown-core.c:103-110`).
    fn gid_text(&self, gid: u32) -> Vec<u8> {
        match self.ctx.group_by_gid(gid) {
            Ok(Some(g)) => g.name.into_bytes(),
            _ => gid.to_string().into_bytes(),
        }
    }
}

/// The user and group databases for the owner-spec parser: the core's `RunCtx` calls
/// (api-0.46) rather than the `Sys` ones, because they honour the `GVNIX_TEST_PASSWD`
/// and `GVNIX_TEST_GROUP` hooks, which is what makes recorded output the same on every
/// host (04 §0, row 0.46; 04 §4 `passwd_by_name`, `group_by_name`, `group_by_gid`).
struct Db<'a>(&'a mut RunCtx);

impl userspec::Db for Db<'_> {
    fn user_by_name(&self, name: &str) -> Option<(u32, u32)> {
        self.0
            .passwd_by_name(name)
            .ok()
            .flatten()
            .map(|p| (p.uid, p.gid))
    }

    fn group_by_name(&self, name: &str) -> Option<u32> {
        self.0.group_by_name(name).ok().flatten().map(|g| g.gid)
    }

    fn group_name(&self, gid: u32) -> Option<Vec<u8>> {
        self.0
            .group_by_gid(gid)
            .ok()
            .flatten()
            .map(|g| g.name.into_bytes())
    }
}

/// The name `fts` gives an operand: as spelled, with a run of trailing slashes cut to
/// one (POSIX leaves a leading double slash to the implementation, and the reference
/// prints `//var` for it).
fn fts_name(op: &OsStr) -> PathBuf {
    let b = op.as_encoded_bytes();
    if b == b"//" {
        return PathBuf::from(op);
    }
    let mut end = b.len();
    while end > 0 && b[end - 1] == b'/' {
        end -= 1;
    }
    if end == b.len() {
        return PathBuf::from(op); // no trailing slash: as spelled
    }
    if end == 0 {
        return PathBuf::from("/"); // all slashes: the reference keeps one
    }
    crate::platform::path_from_bytes(&b[..end + 1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::process;

    /// A scratch tree, removed when the test ends. It holds a `000` directory, so the
    /// guard takes the read and search bits back before removing (as `applets/chmod`'s
    /// does, for the same reason) — and it does that **before** listing a directory, so a
    /// `000` directory that has a restricted one under it is still walked: read first and
    /// the outer one's contents are never seen, its `000` subdirectory is never widened,
    /// and `remove_dir_all` fails there. One such tree was left in `/tmp` by the gate.
    struct Scratch(PathBuf);

    impl std::ops::Deref for Scratch {
        type Target = std::path::Path;
        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    fn dir(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("gvnix-chown-unit-{}-{name}", process::id()));
        if d.exists() {
            let _ = std::fs::remove_dir_all(&d);
        }
        std::fs::create_dir_all(&d).expect("scratch dir");
        Scratch(d)
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let mut walk = vec![self.0.clone()];
            while let Some(p) = walk.pop() {
                // Widen first, then read: a `000` directory cannot be listed, and its
                // subtree would go unseen — and unremoved.
                let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
                if let Ok(rd) = std::fs::read_dir(&p) {
                    for e in rd.flatten() {
                        let c = e.path();
                        if std::fs::symlink_metadata(&c).is_ok_and(|m| m.is_dir()) {
                            walk.push(c);
                        }
                    }
                }
            }
            if let Err(e) = std::fs::remove_dir_all(&self.0) {
                eprintln!("chown: test: remove {}: {e}", self.0.display());
            }
        }
    }

    fn run(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Chown>(args, b"")
    }

    fn owner_of(p: &Path) -> (u32, u32) {
        let m = std::fs::symlink_metadata(p).expect("stat");
        (m.uid(), m.gid())
    }

    fn out(o: &gvnix_applet_api::testing::RunOutput) -> String {
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    fn err(o: &gvnix_applet_api::testing::RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    /// The applet end to end on our own ids: nothing is printed without `-v`, and the
    /// ids do not change because they are already what was asked for.
    #[test]
    fn changes_our_own_file_and_says_nothing() {
        let d = dir("self");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let (uid, gid) = owner_of(&f);
        let spec = format!("{uid}:{gid}");
        let o = run(&[&spec, f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, b"");
        assert_eq!(owner_of(&f), (uid, gid));
    }

    /// `-v` for a file that is already what was asked for, and for one that does not
    /// exist: the diagnostic for the missing file, then the two report lines, and the
    /// reference's shape for a file it could not stat (no `from` part).
    #[test]
    fn verbose_and_a_missing_file() {
        let d = dir("verbose");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let (uid, gid) = owner_of(&f);
        let spec = format!("{uid}:{gid}");
        let o = run(&[
            "-v",
            &spec,
            f.to_str().expect("utf-8"),
            d.join("nope").to_str().expect("utf-8"),
        ]);
        assert_eq!(o.code, 1, "{}", err(&o));
        let lines = out(&o);
        assert!(
            lines.contains(&format!("'{}' retained as", f.display())),
            "{lines}"
        );
        assert!(
            lines.contains(&format!(
                "failed to change ownership of '{}' to {spec}\n",
                d.join("nope").display()
            )),
            "a file with no ids of its own gets the short form: {lines}"
        );
        assert!(
            lines.matches('\n').count() == 2,
            "exactly the two report lines: {lines}"
        );
        assert_eq!(
            err(&o),
            format!(
                "chown: cannot access '{}': No such file or directory\n",
                d.join("nope").display()
            )
        );
    }

    /// `-R` changes a directory **after** what is under it (`FTS_D` then `FTS_DP`),
    /// which is the order the reference's `-Rv` output has and `chmod -Rv` does not.
    #[test]
    fn recursive_reports_contents_before_the_directory() {
        let d = dir("walk");
        std::fs::create_dir_all(d.join("t/s")).expect("mkdir");
        std::fs::write(d.join("t/f"), b"").expect("write");
        std::fs::write(d.join("t/s/g"), b"").expect("write");
        let (uid, gid) = owner_of(&d);
        let spec = format!("{uid}:{gid}");
        let o = run(&["-Rv", &spec, d.join("t").to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        let text = out(&o);
        let lines: Vec<&str> = text.lines().collect();
        for want in [d.join("t/s/g"), d.join("t/s"), d.join("t/f"), d.join("t")] {
            let _ = want;
        }
        // the exact order the reference prints: contents first, the directory last
        let expect = [d.join("t/s/g"), d.join("t/s"), d.join("t/f"), d.join("t")];
        for (i, want) in expect.iter().enumerate() {
            assert!(
                lines[i].contains(&format!("'{}'", want.display())),
                "line {i} should name {}: {lines:?}",
                want.display()
            );
        }
        assert_eq!(lines.len(), 4, "t, t/f, t/s, t/s/g: {lines:?}");
    }

    /// A directory the walk cannot read is never changed and fails the run: measured
    /// against the reference for a `000` directory. The `000` directory holds a directory
    /// of its own, itself `000` and not empty — the case the removal guard has to widen
    /// before it can list (FINDING 4). Nothing below the unreadable directory is reachable,
    /// so the walk and the report say the same thing either way.
    #[test]
    fn a_directory_that_cannot_be_read_is_not_changed() {
        let d = dir("dnr");
        std::fs::create_dir_all(d.join("t/sub/deep")).expect("mkdir");
        std::fs::write(d.join("t/sub/deep/x"), b"").expect("write");
        std::fs::set_permissions(d.join("t/sub/deep"), std::fs::Permissions::from_mode(0o000))
            .expect("chmod");
        std::fs::set_permissions(d.join("t/sub"), std::fs::Permissions::from_mode(0o000))
            .expect("chmod");
        let (uid, gid) = owner_of(&d);
        let spec = format!("{uid}:{gid}");
        let o = run(&["-Rv", &spec, d.join("t").to_str().expect("utf-8")]);
        assert_eq!(o.code, 1, "{}", err(&o));
        assert!(
            err(&o).contains(&format!(
                "cannot read directory '{}': Permission denied",
                d.join("t/sub").display()
            )),
            "{}",
            err(&o)
        );
        assert!(
            out(&o).contains(&format!(
                "failed to change ownership of '{}' to {spec}",
                d.join("t/sub").display()
            )),
            "the CH_FAILED line, with no ids to name: {}",
            out(&o)
        );
    }

    /// A directory that may be read but not searched: the entries are listed and each of
    /// their stats fails, exactly as the reference names them (`cannot access 'd/nr/x'`,
    /// measured), and the directory itself is still changed afterwards.
    #[test]
    fn a_directory_that_may_not_be_searched_names_its_entries() {
        let d = dir("no-x");
        std::fs::create_dir_all(d.join("t/nr")).expect("mkdir");
        std::fs::write(d.join("t/nr/x"), b"").expect("write");
        std::fs::set_permissions(d.join("t/nr"), std::fs::Permissions::from_mode(0o444))
            .expect("chmod");
        let (uid, gid) = owner_of(&d);
        let spec = format!("{uid}:{gid}");
        let o = run(&["-Rv", &spec, d.join("t").to_str().expect("utf-8")]);
        assert_eq!(o.code, 1, "{}", err(&o));
        assert!(
            err(&o).contains(&format!(
                "cannot access '{}': Permission denied",
                d.join("t/nr/x").display()
            )),
            "{}",
            err(&o)
        );
        assert!(
            out(&o).contains(&format!("'{}' retained", d.join("t/nr").display())),
            "the directory itself is still reached: {}",
            out(&o)
        );
    }

    /// The `FTS_NOSTAT` route: with no `-v`/`-c`, no `--from`, no `--preserve-root` and
    /// no dereferencing, the reference never asks what an entry is, so a name that cannot
    /// be resolved is reported by the failed `chown` and not by a failed `stat`. Measured
    /// against the reference for a `0600` directory inside the tree: plain `-R` says
    /// `changing ownership of 'd/no-x/y'`, and `-Rv` says `cannot access`.
    #[test]
    fn an_unstat_walk_reports_the_call_not_the_stat() {
        let d = dir("nostat");
        std::fs::create_dir_all(d.join("t/no-x")).expect("mkdir");
        std::fs::write(d.join("t/no-x/y"), b"").expect("write");
        std::fs::set_permissions(d.join("t/no-x"), std::fs::Permissions::from_mode(0o600))
            .expect("chmod");
        let (uid, gid) = owner_of(&d);
        let spec = format!("{uid}:{gid}");
        let t = d.join("t");
        let args = ["-R", &spec, t.to_str().expect("utf-8")];
        let o = run(&args);
        assert_eq!(o.code, 1, "{}", err(&o));
        assert_eq!(
            err(&o),
            format!(
                "chown: changing ownership of '{}': Permission denied\n",
                d.join("t/no-x/y").display()
            ),
            "no stat is asked for, so no `cannot access`"
        );
        // with `-v` the same tree does ask, and says so differently
        let mut v = vec!["-Rv"];
        v.extend(args[1..].iter());
        let o = run(&v);
        assert_eq!(o.code, 1, "{}", err(&o));
        assert!(
            err(&o).contains(&format!(
                "cannot access '{}': Permission denied",
                d.join("t/no-x/y").display()
            )),
            "{}",
            err(&o)
        );
    }

    /// A symbolic link inside a `-R` tree is changed itself, because `-R` with no
    /// `-H`/`-L` forces `dereference = 0` (`chown.c:231-240`); its target is not
    /// mentioned at all.
    #[test]
    fn a_walk_changes_the_links_themselves() {
        let d = dir("links");
        std::fs::create_dir(d.join("t")).expect("dir");
        std::fs::write(d.join("out"), b"").expect("write");
        std::os::unix::fs::symlink(d.join("out"), d.join("t/l")).expect("symlink");
        let (uid, gid) = owner_of(&d);
        let spec = format!("{uid}:{gid}");
        let o = run(&["-Rv", &spec, d.join("t").to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        let text = out(&o);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "the link and the directory: {lines:?}");
        assert!(
            lines
                .iter()
                .any(|l| l.contains(&format!("'{}'", d.join("t/l").display()))),
            "the link is reported under its own name: {lines:?}"
        );
        assert!(
            !lines
                .iter()
                .any(|l| l.contains(&format!("'{}'", d.join("out").display()))),
            "and not through its target: {lines:?}"
        );
    }

    /// Whether some thread of this process is holding `p` open. The walk runs here, so the
    /// descriptor its `DirHandle` holds is one of ours, and this is the only way to see
    /// the moment it has the directory.
    fn fd_open_for(p: &std::path::Path) -> bool {
        std::fs::read_dir("/proc/self/fd").is_ok_and(|rd| {
            rd.flatten()
                .any(|e| std::fs::read_link(e.path()).is_ok_and(|t| t == *p))
        })
    }

    /// FINDING 1, at the size of a unit test rather than of the review's
    /// `chown-review/race.sh`: `t/moved` holds N files, and while `chown -Rv <our ids> t`
    /// runs another thread renames it to `held` and puts a link `t/moved -> ../victim` in
    /// its place. A walk that changes entries by path resolves the names after the swap
    /// through that link, into a directory that holds none of them: measured at the
    /// previous tip every entry after the swap answers `changing ownership of
    /// 't/moved/f…': No such file or directory` and the run exits 1 — at the review's size
    /// (20,000 files, a group change `victim` does have) 6,403 and 5,710 of `victim`'s
    /// files took group `adm`, where GNU changed none. A walk that changes them through the
    /// handle of the directory it entered stays in that directory: all N entries of `held`
    /// are reached and named, then that directory and the operand, and the run succeeds.
    ///
    /// The swap is placed on the walk's own descriptor: the thread waits until `/proc/self
    /// /fd` shows `t/moved` open, so it lands while the walk is inside the directory. Like
    /// `race.sh` this is not a strict interleaving test — if the walk were fast enough to
    /// finish first, nothing is asked of the swap — but it cannot fail while the change is
    /// by handle, and it does fail when `process` is handed `None` for a walked entry.
    #[test]
    fn a_directory_swapped_for_a_link_mid_walk_stays_in_the_tree() {
        const N: usize = 4000;
        let d = dir("swap-race");
        // The path the walk opens, as the kernel spells it: `/proc/self/fd` gives the
        // resolved path of an open descriptor.
        let root = std::fs::canonicalize(&*d).expect("canonical");
        let moved = root.join("t/moved");
        let held = root.join("held");
        let victim = root.join("victim");
        std::fs::create_dir_all(&moved).expect("t/moved");
        std::fs::create_dir(&victim).expect("victim");
        for i in 0..N {
            std::fs::write(moved.join(format!("f{i:05}")), b"").expect("file");
        }
        let (want, moved2, held2, victim2) = (moved.clone(), moved.clone(), held, victim);
        let swap = std::thread::spawn(move || {
            for _ in 0..50_000 {
                if fd_open_for(&want) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_micros(20));
            }
            if !fd_open_for(&want) {
                return false; // the walk finished before the swap could be placed
            }
            std::fs::rename(&moved2, &held2).is_ok()
                && std::os::unix::fs::symlink(&victim2, &moved2).is_ok()
        });
        let (uid, gid) = owner_of(&d);
        let spec = format!("{uid}:{gid}");
        let o = run(&["-Rv", &spec, d.join("t").to_str().expect("utf-8")]);
        let swapped = swap.join().expect("the swap thread");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(
            err(&o),
            "",
            "no name the walk reached is missing{}",
            if swapped {
                ""
            } else {
                " (the swap missed its window; the walk was never redirected)"
            }
        );
        let text = out(&o);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines.len(),
            N + 2,
            "every entry of the directory the walk entered, that directory, and the operand"
        );
        for i in [0, N / 2, N - 1] {
            let name = d.join("t/moved").join(format!("f{i:05}"));
            assert!(
                lines
                    .iter()
                    .any(|l| l.contains(&format!("'{}'", name.display()))),
                "the walk went on naming the entries of the directory it entered: {}",
                name.display()
            );
        }
    }

    /// `--from` answers file by file: a file whose ids do not match is left alone, and
    /// `-v` says `retained` for it with no diagnostic (measured:
    /// `chown -v --from=0 1000 f` → `ownership of 'f' retained as ubuntu`).
    #[test]
    fn a_file_that_does_not_match_from_is_left_alone() {
        let d = dir("from");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let (uid, gid) = owner_of(&f);
        let spec = format!("{uid}:{gid}");
        let o = run(&["-v", "--from=0", &spec, f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(
            out(&o).contains(&format!("'{}' retained", f.display())),
            "{}",
            out(&o)
        );
        assert_eq!(err(&o), "", "no diagnostic for a file that did not match");
    }

    /// A spec that is neither a name nor an id stops the run before any file: one line,
    /// status 1, no Try line, and nothing changed.
    #[test]
    fn a_bad_spec_changes_nothing() {
        let d = dir("baduser");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        for (spec, want) in [
            ("nouser", "invalid user: ‘nouser’"),
            (":nogroup-xyz", "invalid group: ‘:nogroup-xyz’"),
            // GNU reports the first attempt, the whole-spec user look-up
            // (`userspec.c:262-263, 285`); upstream's `parse_spec` says `invalid group`.
            ("..", "invalid user: ‘..’"),
            ("::", "invalid group: ‘::’"),
            ("1000:", "invalid spec: ‘1000:’"),
        ] {
            let o = run(&[spec, f.to_str().expect("utf-8")]);
            assert_eq!(o.code, 1, "{spec}");
            assert_eq!(o.stdout, b"", "{spec}");
            assert_eq!(err(&o), format!("chown: {want}\n"), "{spec}");
        }
    }

    /// `--reference` of a missing file: one line with the errno, status 1, no file
    /// touched (`chown.c:278-280`).
    #[test]
    fn a_missing_reference_file_is_fatal() {
        let d = dir("ref");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let o = run(&["--reference", "nope", f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            "chown: failed to get attributes of 'nope': No such file or directory\n"
        );
        assert_eq!(o.stdout, b"");
    }

    /// `--reference` names both parts, by the names of the ids it read (upstream takes
    /// them apart instead, `perms.rs:111-141`; `chown.c:282-283` uses `uid_to_name` and
    /// `gid_to_name`).
    #[test]
    fn reference_names_both_parts() {
        let d = dir("refform");
        let r = d.join("r");
        let f = d.join("f");
        std::fs::write(&r, b"").expect("write");
        std::fs::write(&f, b"").expect("write");
        let o = run(&[
            "-v",
            "--reference",
            r.to_str().expect("utf-8"),
            f.to_str().expect("utf-8"),
        ]);
        assert_eq!(o.code, 0, "{}", err(&o));
        let line = out(&o);
        assert_eq!(line.lines().count(), 1, "{line}");
        let rest = line
            .strip_prefix(&format!("ownership of '{}' retained as ", f.display()))
            .unwrap_or_else(|| panic!("{line}"));
        assert!(
            rest.contains(':') && !rest.starts_with(':') && !rest.ends_with(':'),
            "an `OWNER:GROUP` pair, both named: {rest}"
        );
        assert_eq!(
            line,
            format!("ownership of '{}' retained as {rest}", f.display()),
            "a reference of a file that is ours asks for what it already has"
        );
    }

    /// `-R --dereference` with no `-H`/`-L`: GNU's own line, no Try, status 1, and no
    /// file is touched (`chown.c:231-241`).
    #[test]
    fn dereference_with_recursive_is_refused() {
        let d = dir("rderef");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let o = run(&["-R", "--dereference", "1000", f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            "chown: -R --dereference requires either -H or -L\n"
        );
        assert_eq!(o.stdout, b"");
    }

    /// `-R --preserve-root` refuses `/` with its two lines (`chown.c:303-309`,
    /// `lib/root-dev-ino.h`).
    #[test]
    fn preserve_root_refuses_the_root() {
        let o = run(&["-R", "--preserve-root", "1000", "/"]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            "chown: it is dangerous to operate recursively on '/'\n\
             chown: use --no-preserve-root to override this failsafe\n"
        );
        assert_eq!(o.stdout, b"");
    }

    /// A link to `/` reached with `-L` is refused as the same directory, named as the
    /// operand spelled it (`lib/root-dev-ino.h:39-42`).
    #[test]
    fn a_link_to_the_root_reached_by_traverse_is_refused() {
        let d = dir("rootlink");
        std::os::unix::fs::symlink("/", d.join("ld")).expect("symlink");
        let o = run(&[
            "-v",
            "-R",
            "-L",
            "--preserve-root",
            "1000",
            d.join("ld").to_str().expect("utf-8"),
        ]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            format!(
                "chown: it is dangerous to operate recursively on '{}' (same as '/')\n\
                 chown: use --no-preserve-root to override this failsafe\n",
                d.join("ld").display()
            )
        );
    }

    /// With `-P` (the `-R` default) a symbolic link to `/` is a link: it is changed
    /// itself and not descended into, so `--preserve-root` says nothing (measured).
    #[test]
    fn a_link_to_the_root_without_traverse_is_a_link() {
        let d = dir("rootlink2");
        let l = d.join("ld");
        std::os::unix::fs::symlink("/", &l).expect("symlink");
        let (uid, gid) = owner_of(&l);
        let spec = format!("{uid}:{gid}");
        let o = run(&[
            "-v",
            "-R",
            "--preserve-root",
            &spec,
            l.to_str().expect("utf-8"),
        ]);
        assert_eq!(o.code, 0, "{}", err(&o));
        let text = out(&o);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines.len(),
            1,
            "only the link itself, not '/' or its contents: {lines:?}"
        );
        assert!(
            lines[0].starts_with(&format!("ownership of '{}' retained as", l.display())),
            "{lines:?}"
        );
    }

    /// `-f` hides the diagnostics, not the `-v` lines, and not the exit status
    /// (measured: `chown -v -f 0 f` prints only its report line).
    #[test]
    fn silent_keeps_the_verbose_lines() {
        let d = dir("silent");
        let o = run(&["-vf", "0", d.join("nope").to_str().expect("utf-8")]);
        assert_eq!(o.code, 1);
        assert_eq!(err(&o), "", "no diagnostic");
        assert_eq!(
            out(&o),
            format!(
                "failed to change ownership of '{}' to 0\n",
                d.join("nope").display()
            )
        );
    }

    /// `-c` says nothing about a file it did not change, and nothing about one whose
    /// `chown` failed (`changed` is false for both; measured: `chown -v -c 0 f` prints
    /// only the diagnostic).
    #[test]
    fn changes_only_reports_a_real_change() {
        let d = dir("changes");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let (uid, gid) = owner_of(&f);
        let spec = format!("{uid}:{gid}");
        let o = run(&["-c", &spec, f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, b"", "no change, so nothing to report");
        let o = run(&["-c", "0", f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 1);
        assert_eq!(o.stdout, b"");
        assert_eq!(
            err(&o),
            format!(
                "chown: changing ownership of '{}': Operation not permitted\n",
                f.display()
            )
        );
    }

    /// A dangling symbolic link: with the default (follow), the dereference fails and
    /// the file is reported as a failure with no ids of its own; with `-h` the link
    /// itself is changed and reported normally.
    #[test]
    fn a_dangling_link_follows_or_not() {
        let d = dir("dangling");
        let l = d.join("l");
        std::os::unix::fs::symlink(d.join("nowhere"), &l).expect("symlink");
        let (uid, _) = owner_of(&l);
        let o = run(&["-v", &uid.to_string(), l.to_str().expect("utf-8")]);
        assert_eq!(o.code, 1, "{}", err(&o));
        assert!(
            err(&o).contains(&format!(
                "cannot dereference '{}': No such file or directory",
                l.display()
            )),
            "{}",
            err(&o)
        );
        assert_eq!(
            out(&o),
            format!(
                "failed to change ownership of '{l}' to {uid}\n",
                l = l.display()
            )
        );
        let o = run(&["-v", "-h", &uid.to_string(), l.to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(
            out(&o).contains(&format!("'{l}'", l = l.display())),
            "{}",
            out(&o)
        );
    }

    /// `chown : f` and `chown . f` ask for nothing: no error, and `-v` says so in the
    /// form with no owner named at all (measured).
    #[test]
    fn a_spec_that_asks_for_nothing() {
        let d = dir("nothing");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let o = run(&["-v", ":", f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(
            out(&o),
            format!("ownership of '{}' retained\n", f.display())
        );
        let o = run(&["-v", ".", f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(
            err(&o),
            "chown: warning: '.' should be ':': ‘.’\n",
            "the dot fallback is a warning, and the run goes on"
        );
        assert_eq!(
            out(&o),
            format!("ownership of '{}' retained\n", f.display())
        );
    }

    /// `fts_name`: the trailing-slash rule of the reference.
    #[test]
    fn fts_names_operands() {
        let n = |s: &str| fts_name(OsStr::new(s)).to_str().map(str::to_string);
        assert_eq!(n("d"), Some("d".to_string()));
        assert_eq!(n("d/"), Some("d/".to_string()));
        assert_eq!(n("d//"), Some("d/".to_string()));
        assert_eq!(n("./d//"), Some("./d/".to_string()));
        assert_eq!(n("//"), Some("//".to_string()));
        assert_eq!(n("///"), Some("/".to_string()));
        assert_eq!(n("/"), Some("/".to_string()));
        assert_eq!(n(""), Some(String::new()));
    }

    /// `Target::spec_text`: the row's `new_owner` for every form of the request — GNU's
    /// `spec` and nothing else, so a group asked by number is the bare number it prints
    /// (`chown-core.c:120-137`). Which part was asked for is the request's, not the row's
    /// (`text::parts_of_request`).
    #[test]
    fn the_spec_text_of_every_form() {
        let t = |uid: Option<u32>, gid: Option<u32>, un: Option<&str>, gn: Option<&str>| Target {
            uid,
            gid,
            user_name: un.map(|s| s.as_bytes().to_vec()),
            group_name: gn.map(|s| s.as_bytes().to_vec()),
        };
        let s = |t: Target| {
            t.spec_text()
                .map(|d| String::from_utf8(d).expect("utf-8"))
                .unwrap_or_default()
        };
        assert_eq!(s(t(Some(1000), None, None, None)), "1000");
        assert_eq!(s(t(Some(1000), None, Some("alice"), None)), "alice");
        assert_eq!(s(t(Some(1000), Some(50), None, None)), "1000:50");
        assert_eq!(
            s(t(Some(1000), Some(50), Some("alice"), Some("staff"))),
            "alice:staff"
        );
        assert_eq!(s(t(Some(0), Some(113), Some(""), Some("staff"))), ":staff");
        assert_eq!(s(t(None, Some(113), None, None)), "113", "as GNU prints it");
        // a request that touches neither part carries no text at all
        assert_eq!(
            t(None, None, None, None).spec_text(),
            None,
            "`chown :` asks for nothing"
        );
        // `chown root:` takes the login group, so both parts are named
        assert_eq!(
            s(t(Some(0), Some(0), Some("root"), Some("root"))),
            "root:root"
        );
        // the two requests whose text is the same string, and whose lines are not: this is
        // exactly why `text::parts_of_request` reads the arguments and not the row
        assert_eq!(
            s(t(Some(4), None, None, None)),
            s(t(None, Some(4), None, None))
        );
    }
}
