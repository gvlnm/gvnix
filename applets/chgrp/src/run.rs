use gvnix_applet_api::prelude::*;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use crate::args::{ChgrpArgs, Traverse};
use crate::schema::CHGRP;
use crate::text::Change;
use crate::upstream::parse_group::{self, SpecError};

// errno numbers as the pinned reference has them (asm-generic/errno.h on Linux), so that
// `error_text` prints the system's message (04 §7).
const ENOENT: i32 = 2;
/// `EOPNOTSUPP`, what a system that cannot change the owner of a symbolic link answers
/// (`chown-core.c:331-337` treats that one as "not applied", not as a failure).
const EOPNOTSUPP: i32 = 95;

/// What one `chgrp` run asks for: the gid to set, and the *name* GNU prints beside it.
/// `None` means "leave it alone" — GNU's `-1` (`chown-core.c:503-508`), which an empty
/// GROUP asks for (card §7 pitfall 6). The owner is never asked for: `uid` stays
/// `None` in every `set_owner` call, as spec card §1 says (`chgrp GROUP FILE…` is
/// `chown :GROUP FILE…`).
#[derive(Clone, Debug, Default)]
struct Target {
    gid: Option<u32>,
    group_name: Option<Vec<u8>>,
}

impl Target {
    /// `new_grp` as `change_file_owner` builds it (`chown-core.c:503-508`): GROUP
    /// exactly as the user typed it — GNU keeps `chopt.group_name` the argument, and the
    /// messages name it that way in every form (`+4`, `0001000` included, card §7
    /// pitfall 4) — and nothing when the request does not touch the group. The resolver
    /// and `--reference` always fill it when they set a gid, so a parsed decimal is
    /// never printed here.
    fn new_grp(&self) -> Option<Vec<u8>> {
        self.group_name.clone()
    }

    /// The row's `new_group`: GNU's `spec` (`chown-core.c:120-137`, `user_group_str`)
    /// byte for byte — `1000` for a number, as GNU prints it. What the request touched
    /// is not in it: an empty GROUP gives the same `None` text as a request that asked
    /// for nothing at all, and GNU tells those apart by the *request*, not by the file
    /// (`describe_change` tests `user ?` and `group ?` at `chown-core.c:176-196`), which
    /// is what `text::Parts` says.
    fn spec_text(&self) -> Option<Vec<u8>> {
        self.new_grp()
    }
}

/// `chgrp`: change the group of each FILE, walking with `-R` as GNU's
/// `chown_files`/`change_file_owner` do (`src/chown-core.c:287-530`) with the `fts`
/// flags `src/chgrp.c` chooses (the same ones `chown.c:163-241` chooses for a group
/// spec):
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
    a: &'a ChgrpArgs,
    ctx: &'a mut RunCtx,
    io: &'a mut StageIo,
    /// The gid and name of this run: from the GROUP operand or from `--reference`.
    t: Target,
    /// The row's `new_group`, which is the same for every file.
    spec_text: Option<Vec<u8>>,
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

pub fn run(a: &ChgrpArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let mut w = Walker {
        a,
        ctx,
        io,
        t: Target::default(),
        spec_text: None,
        want_group: false,
        affect_referent: true,
        traverse: Traverse::Physical,
        root: None,
        ancestors: Vec::new(),
        dnr: false,
        no_stat: false,
        ok: true,
    };

    // `--reference=RFILE` (`chgrp.c:276-286`): its gid, and the name of that gid, stand
    // in for the GROUP operand. Its failure is `error (EXIT_FAILURE, errno, …)`: one
    // line, status 1, and no file is touched.
    if let Some(r) = &a.reference {
        let p = Path::new(r);
        match w.ctx.fs().metadata(p, true) {
            // "RFILE is always dereferenced" (`chgrp.c`'s own `--help`); measured with
            // a link, the target's gid is taken.
            Ok(m) => {
                let gid = m.gid.unwrap_or(u32::MAX);
                w.t = Target {
                    gid: Some(gid),
                    group_name: Some(w.gid_text(gid)),
                };
            }
            Err(e) => {
                w.record(p, "failed to get attributes of", Some(&e), true);
                return Ok(Status::code(1));
            }
        }
    } else if let Some(group) = &a.group {
        // GNU's resolver (`chgrp.c:83-93` after its option loop, card §4 and
        // `src/upstream/parse_group.rs`): a name is looked up first — a GROUP of digits
        // included — a number no group is named after goes to `chown(2)`, a leading
        // `+` is always the number, and a GROUP that is neither is one line, status 1,
        // before any file is touched (measured: `chgrp :x f` →
        // `chgrp: invalid group: ‘:x’`, exit 1).
        let resolved = {
            let db = Db(&mut *w.ctx);
            parse_group::resolve(group.as_encoded_bytes(), &db)
        };
        match resolved {
            Ok(r) => {
                w.t = Target {
                    gid: r.gid,
                    group_name: r.group_name,
                };
            }
            Err(e) => return Ok(w.spec_error(e, group)),
        }
    }
    w.spec_text = w.t.spec_text();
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
    // an entry *is*: no `-v`/`-c`, no `--preserve-root`, and the links are not being
    // dereferenced (`chown-core.c:546-552`, the same test as the `do_chown = true`
    // branch at 380-387). It is observable: with `FTS_NOSTAT` an entry whose name cannot
    // be resolved is diagnosed by the failed `chown`, not by a failed `stat` —
    // `changing group of 'd/no-x/y': Permission denied`, where asking for the ids first
    // gives `cannot access`.
    w.no_stat = !(a.verbose || a.changes || w.root.is_some() || w.affect_referent);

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
        // becomes one (measured, as for `chmod`: `chgrp -R -v 1000 d//` reports `d/`).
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
            // to `-P -R`, and `-P` cannot meet a cycle: `lib/xfts.c:54-64`).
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
    /// to compare and nothing to report — `do_chown` is simply true, and the only
    /// outcome that speaks is the failed call.
    fn change_unstat(
        &mut self,
        path: &Path,
        at: Option<(&DirHandle, &OsStr)>,
    ) -> Result<Flow, RunError> {
        // `affect_referent` is false whenever this branch is reachable (it is part of the
        // test at `chown-core.c:380-383`), so the link is what is changed. The owner is
        // left alone in every call: `uid: None`, as spec card §1 says.
        let r = match at {
            Some((h, name)) => h.set_owner_at(name, None, self.t.gid, false),
            None => self.ctx.fs().set_owner(path, None, self.t.gid, false),
        };
        if let Err(e) = r {
            self.record(path, "changing group of", Some(&e), false);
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
    /// (measured for `d/s` at mode 000 as `cannot read directory 'd/s': Permission
    /// denied`, `failed to change group of 'd/s' to 1000`, status 1).
    fn dir_unreadable(&mut self, path: &Path, e: &io::Error) -> Flow {
        self.record(path, "cannot read directory", Some(e), false);
        self.ok = false;
        self.report(path, Change::Failed)
    }

    /// The dereference, the call and the report, in `change_file_owner`'s order
    /// (`chown-core.c:367-515`), with chown's `--from` test gone (chgrp has no `--from`:
    /// every file the walk reaches is changed).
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
                    // owner it prints is whatever was on the stack. Nothing reproducible
                    // to match, so the row says nothing about the old group (NOTES.md).
                    stats = None;
                }
            }
        }

        // chown-core.c:411-417: a directory that *is* `/` is refused at any visit — the
        // `-L` route to a symbolic link to `/`, which `process` has not seen.
        if ok && entry.kind == FileKind::Dir && stats.as_ref().is_some_and(|m| self.is_root(m)) {
            return Ok(self.refuse_root(path));
        }

        // `do_chown`: chgrp's request touches the group on every file, so the call runs
        // whenever the entry could be statted (chown's `--from` filter is gone).
        let do_chown = ok;

        if do_chown {
            let r = match at {
                Some((h, name)) => h.set_owner_at(name, None, self.t.gid, self.affect_referent),
                None => self
                    .ctx
                    .fs()
                    .set_owner(path, None, self.t.gid, self.affect_referent),
            };
            if let Err(e) = r {
                if e.raw_os_error() == Some(EOPNOTSUPP) && entry.kind == FileKind::Symlink {
                    // chown-core.c:329-337: a system that cannot change a link's owner is
                    // not an error, and gets its own line.
                    symlink_changed = false;
                } else {
                    // chown-core.c:339-345: `changing group of` for chgrp's request,
                    // which never asks for the owner.
                    self.record(path, "changing group of", Some(&e), false);
                    ok = false;
                    // GNU's `ok &= change_file_owner (…)` (`chown-core.c:528`): a failed
                    // call fails the run, whether or not `-f` hid the message.
                    self.ok = false;
                }
            }
        }

        // chown-core.c:497-515: what happened, and whether `-c` reports it.
        let same_ids = stats
            .as_ref()
            .is_some_and(|m| self.t.gid.is_none() || self.t.gid == m.gid);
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
        // parts the request touches — the group for chgrp.
        let old = stats
            .as_ref()
            .map(|m| self.gid_text(m.gid.unwrap_or(0)))
            .filter(|_| self.want_group);
        Ok(self.emit(path, old, change))
    }

    /// Descend into a directory. Only an **operand** is opened by path, and it is opened
    /// through a link when the traversal follows one at the top (`FTS_LOGICAL`, or
    /// `FTS_COMFOLLOW` for a command-line argument). Everything the walk found is entered
    /// through the handle of the directory that listed it (`DirHandle::open_dir_at`,
    /// api-0.53) — with `open_dir_at_following` (api-0.56) when the traversal follows
    /// links, which below the top means `-L` and never `-H`.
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
        // so the walk cannot be sent out of the tree it entered by a directory swapped
        // for a link (`DirHandle::entries`, api-0.53; `set_owner_at` and
        // `open_dir_at`/`open_dir_at_following`, api-0.56). Only an operand, named on the
        // command line, is reached by path, because that is the one entry GNU follows a
        // link for (`FTS_COMFOLLOW`).
        let (entries, err) = h.entries();
        if let Some(e) = err {
            // `FTS_ERR` (`chown-core.c:346-350`): the name alone with its errno, quoted
            // only when it needs it (`quotef`, unlike the other lines' `quoteaf`).
            if !self.a.silent {
                let msg = format!("{}: {}", quote_path(dir), error_text(&e));
                self.io.err_record(
                    ErrRecord::new(crate::Chgrp::META.name, msg)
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
            // 396-405`).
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
    /// `chgrp -v -RL --preserve-root 1000 ld` reports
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
            crate::Chgrp::META.name,
            format!("it is dangerous to operate recursively on {q}{same}"),
        ));
        if a == Flow::Stop {
            self.ok = false;
            return Flow::Stop;
        }
        self.io.err_record(ErrRecord::new(
            crate::Chgrp::META.name,
            "use --no-preserve-root to override this failsafe".to_string(),
        ));
        self.ok = false;
        Flow::Continue
    }

    /// `chgrp: invalid group: ‘x’`, then status 1 with no Try line
    /// (`chgrp.c`'s `error (EXIT_FAILURE, 0, "invalid group: ‘%s’", quote (…))`;
    /// measured for `:x`, `nosuchgrp`, `1e3`).
    fn spec_error(&mut self, e: SpecError, spec: &OsStr) -> Status {
        let msg = format!("{}: {}", e.message(), quote_name(spec, QuoteStyle::Locale));
        self.io
            .err_record(ErrRecord::new(crate::Chgrp::META.name, msg));
        Status::code(1)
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
        let mut r = ErrRecord::new(crate::Chgrp::META.name, msg).path(path);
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
            .set(CHGRP::PATH, path.as_os_str())
            .set(
                CHGRP::OLD_GROUP,
                old.as_deref().map_or(Value::Null, Value::from),
            )
            .set(
                CHGRP::NEW_GROUP,
                self.spec_text.as_deref().map_or(Value::Null, Value::from),
            )
            .set(CHGRP::CHANGED, changed.map_or(Value::Null, Value::from))
            .emit()
    }

    /// `gid_to_name` (`chown-core.c:103-110`).
    fn gid_text(&self, gid: u32) -> Vec<u8> {
        match self.ctx.group_by_gid(gid) {
            Ok(Some(g)) => g.name.into_bytes(),
            _ => gid.to_string().into_bytes(),
        }
    }
}

/// The group database for the resolver: the core's `RunCtx` call (api-0.46) rather than
/// the `Sys` one, because it honours the `GVNIX_TEST_GROUP` hook, which is what makes
/// recorded output the same on every host (04 §0, row 0.46; 04 §4 `group_by_name`).
struct Db<'a>(&'a mut RunCtx);

impl parse_group::Db for Db<'_> {
    fn group_by_name(&self, name: &str) -> Option<u32> {
        self.0.group_by_name(name).ok().flatten().map(|g| g.gid)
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
    /// `000` directory that has a restricted one under it is still walked.
    struct Scratch(PathBuf);

    impl std::ops::Deref for Scratch {
        type Target = std::path::Path;
        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    fn dir(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("gvnix-chgrp-unit-{}-{name}", process::id()));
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
                eprintln!("chgrp: test: remove {}: {e}", self.0.display());
            }
        }
    }

    fn run(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Chgrp>(args, b"")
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

    /// The applet end to end on our own group: nothing is printed without `-v`, and the
    /// gid does not change because it is already what was asked for.
    #[test]
    fn changes_our_own_file_and_says_nothing() {
        let d = dir("self");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let before = owner_of(&f);
        let group = before.1.to_string();
        let o = run(&[&group, f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, b"");
        assert_eq!(owner_of(&f), before);
    }

    /// `-v` for a file that is already what was asked for, and for one that does not
    /// exist: the diagnostic for the missing file, then the two report lines, and the
    /// reference's shape for a file it could not stat (no `from` part).
    #[test]
    fn verbose_and_a_missing_file() {
        let d = dir("verbose");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let (_, gid) = owner_of(&f);
        let group = gid.to_string();
        let o = run(&[
            "-v",
            &group,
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
                "failed to change group of '{}' to {group}\n",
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
                "chgrp: cannot access '{}': No such file or directory\n",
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
        let (_, gid) = owner_of(&d);
        let group = gid.to_string();
        let o = run(&["-Rv", &group, d.join("t").to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        let text = out(&o);
        let lines: Vec<&str> = text.lines().collect();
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
    /// against the reference for a `000` directory.
    #[test]
    fn a_directory_that_cannot_be_read_is_not_changed() {
        let d = dir("dnr");
        std::fs::create_dir_all(d.join("t/sub/deep")).expect("mkdir");
        std::fs::write(d.join("t/sub/deep/x"), b"").expect("write");
        std::fs::set_permissions(d.join("t/sub/deep"), std::fs::Permissions::from_mode(0o000))
            .expect("chmod");
        std::fs::set_permissions(d.join("t/sub"), std::fs::Permissions::from_mode(0o000))
            .expect("chmod");
        let (_, gid) = owner_of(&d);
        let group = gid.to_string();
        let o = run(&["-Rv", &group, d.join("t").to_str().expect("utf-8")]);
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
                "failed to change group of '{}' to {group}",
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
        let (_, gid) = owner_of(&d);
        let group = gid.to_string();
        let o = run(&["-Rv", &group, d.join("t").to_str().expect("utf-8")]);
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

    /// The `FTS_NOSTAT` route: with no `-v`/`-c`, no `--preserve-root` and no
    /// dereferencing, the reference never asks what an entry is, so a name that cannot
    /// be resolved is reported by the failed `chown` and not by a failed `stat`.
    #[test]
    fn an_unstat_walk_reports_the_call_not_the_stat() {
        let d = dir("nostat");
        std::fs::create_dir_all(d.join("t/no-x")).expect("mkdir");
        std::fs::write(d.join("t/no-x/y"), b"").expect("write");
        std::fs::set_permissions(d.join("t/no-x"), std::fs::Permissions::from_mode(0o600))
            .expect("chmod");
        let (_, gid) = owner_of(&d);
        let group = gid.to_string();
        let t = d.join("t");
        let args = ["-R", &group, t.to_str().expect("utf-8")];
        let o = run(&args);
        assert_eq!(o.code, 1, "{}", err(&o));
        assert_eq!(
            err(&o),
            format!(
                "chgrp: changing group of '{}': Permission denied\n",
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
        let (_, gid) = owner_of(&d);
        let group = gid.to_string();
        let o = run(&["-Rv", &group, d.join("t").to_str().expect("utf-8")]);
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

    /// The same race the chown walk is built against: `t/moved` holds N files, and while
    /// `chgrp -Rv <our gid> t` runs another thread renames it to `held` and puts a link
    /// `t/moved -> ../victim` in its place. A walk that changes entries by path resolves
    /// the names after the swap through that link, into a directory that holds none of
    /// them; a walk that changes them through the handle of the directory it entered
    /// stays in that directory.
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
        let (_, gid) = owner_of(&d);
        let group = gid.to_string();
        let o = run(&["-Rv", &group, d.join("t").to_str().expect("utf-8")]);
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

    /// A GROUP that is neither a name nor a number stops the run before any file: one
    /// line, status 1, no Try line, and nothing changed (measured for `:x` and
    /// `nosuchgrp`, card §7 pitfalls 1 and 7).
    #[test]
    fn a_bad_group_changes_nothing() {
        let d = dir("badgroup");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let before = owner_of(&f);
        for (group, want) in [
            ("nogrpxyz", "invalid group: ‘nogrpxyz’"),
            (":x", "invalid group: ‘:x’"),
            ("1e3", "invalid group: ‘1e3’"),
            ("0x10", "invalid group: ‘0x10’"),
            ("4294967296", "invalid group: ‘4294967296’"),
            (
                "18446744073709551615",
                "invalid group: ‘18446744073709551615’",
            ),
        ] {
            let o = run(&[group, f.to_str().expect("utf-8")]);
            assert_eq!(o.code, 1, "{group}");
            assert_eq!(o.stdout, b"", "{group}");
            assert_eq!(err(&o), format!("chgrp: {want}\n"), "{group}");
        }
        assert_eq!(owner_of(&f), before, "nothing changed");
    }

    /// Card §7 pitfall 4: the report names GROUP exactly as typed, not the parsed
    /// number — GNU keeps `chopt.group_name` the argument, so `chgrp -v +0 f` says
    /// `… to +0` and `chgrp -c 0001000 f` would say `… to 0001000`. Visible in the
    /// `from … to …` form of a failed change (asking gid 0 unprivileged is EPERM),
    /// which is where the request text itself is printed. One assertion per form:
    /// `0`, `+0` and leading zeros each print what was typed.
    #[test]
    fn a_numeric_group_is_printed_as_typed() {
        let d = dir("numeric");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        for (spec, want) in [("0", "0\n"), ("+0", "+0\n"), ("0000000", "0000000\n")] {
            let o = run(&["-v", spec, f.to_str().expect("utf-8")]);
            assert_eq!(o.code, 1, "{spec}: {}", err(&o));
            let line = out(&o);
            let rest = line
                .strip_prefix(&format!(
                    "failed to change group of '{}' from ",
                    f.display()
                ))
                .unwrap_or_else(|| panic!("the failed-change line: {line}"));
            let (old, new) = rest
                .rsplit_once(" to ")
                .unwrap_or_else(|| panic!("the failed-change line: {line}"));
            assert_eq!(
                new, want,
                "{spec}: the request text is the operand as typed, not the parsed number: {line}"
            );
            assert!(
                !old.is_empty(),
                "{spec}: the file's own group is named first: {line}"
            );
        }
    }

    /// `--reference` of a missing file: one line with the errno, status 1, no file
    /// touched (`chgrp.c`'s `error (EXIT_FAILURE, errno, …)`; card §7 pitfall 8).
    #[test]
    fn a_missing_reference_file_is_fatal() {
        let d = dir("ref");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let o = run(&["--reference", "nope", f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            "chgrp: failed to get attributes of 'nope': No such file or directory\n"
        );
        assert_eq!(o.stdout, b"");
    }

    /// `--reference` names the group by the name of the gid it read (`chgrp.c:276-286`
    /// uses `gid_to_name`, which never returns null).
    #[test]
    fn reference_names_the_group() {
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
            .strip_prefix(&format!("group of '{}' retained as ", f.display()))
            .unwrap_or_else(|| panic!("{line}"));
        // `gid_to_name` of the gid the reference read: the database's name where there is
        // one, else the number (the host may or may not have a group database; measured
        // on this host it names the gid).
        let name = rest.strip_suffix('\n').expect("one line");
        assert!(
            !name.is_empty(),
            "`gid_to_name` never returns null, so the name is always there: {line}"
        );
        let (_, gid) = owner_of(&f);
        assert_eq!(
            owner_of(&f),
            (owner_of(&f).0, gid),
            "the file's group is what the reference asked for: {line}"
        );
    }

    /// `-R --dereference` with no `-H`/`-L`: GNU's own line, no Try, status 1, and no
    /// file is touched (`chown.c:231-241`; measured).
    #[test]
    fn dereference_with_recursive_is_refused() {
        let d = dir("rderef");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let o = run(&["-R", "--dereference", "1000", f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            "chgrp: -R --dereference requires either -H or -L\n"
        );
        assert_eq!(o.stdout, b"");
    }

    /// `-R --preserve-root` refuses `/` with its two lines (`chown.c:303-309`,
    /// `lib/root-dev-ino.h`; card §7 pitfall 10).
    #[test]
    fn preserve_root_refuses_the_root() {
        let o = run(&["-R", "--preserve-root", "1000", "/"]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            "chgrp: it is dangerous to operate recursively on '/'\n\
             chgrp: use --no-preserve-root to override this failsafe\n"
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
                "chgrp: it is dangerous to operate recursively on '{}' (same as '/')\n\
                 chgrp: use --no-preserve-root to override this failsafe\n",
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
        let (_, gid) = owner_of(&l);
        let group = gid.to_string();
        let o = run(&[
            "-v",
            "-R",
            "--preserve-root",
            &group,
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
            lines[0].starts_with(&format!("group of '{}' retained as", l.display())),
            "{lines:?}"
        );
    }

    /// `-f` hides the diagnostics, not the `-v` lines, and not the exit status
    /// (measured: `chgrp -v -f 0 f` prints only its report line, card §7 pitfall 3).
    #[test]
    fn silent_keeps_the_verbose_lines() {
        let d = dir("silent");
        let o = run(&["-vf", "0", d.join("nope").to_str().expect("utf-8")]);
        assert_eq!(o.code, 1);
        assert_eq!(err(&o), "", "no diagnostic");
        assert_eq!(
            out(&o),
            format!(
                "failed to change group of '{}' to 0\n",
                d.join("nope").display()
            )
        );
    }

    /// `-c` says nothing about a file it did not change, and nothing about one whose
    /// `chown` failed (`changed` is false for both; measured).
    #[test]
    fn changes_only_reports_a_real_change() {
        let d = dir("changes");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let (_, gid) = owner_of(&f);
        let group = gid.to_string();
        let o = run(&["-c", &group, f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, b"", "no change, so nothing to report");
        let o = run(&["-c", "0", f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 1);
        assert_eq!(o.stdout, b"");
        assert!(err(&o).contains("changing group of"), "{}", err(&o));
    }

    /// A dangling symbolic link: with the default (follow), the dereference fails and
    /// the file is reported as a failure with no ids of its own; with `-h` the link
    /// itself is changed and reported normally (measured, card §7 pitfall 3's twin).
    #[test]
    fn a_dangling_link_follows_or_not() {
        let d = dir("dangling");
        let l = d.join("l");
        std::os::unix::fs::symlink(d.join("nowhere"), &l).expect("symlink");
        let (_, gid) = owner_of(&l);
        let group = gid.to_string();
        let o = run(&["-v", &group, l.to_str().expect("utf-8")]);
        assert_eq!(o.code, 1, "{}", err(&o));
        assert!(
            err(&o).contains(&format!(
                "cannot dereference '{}': No such file or directory",
                l.display()
            )),
            "{}",
            err(&o)
        );
        assert!(
            out(&o).starts_with("failed to change group of"),
            "{}",
            out(&o)
        );
        let o = run(&["-v", "-h", &group, l.to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(
            out(&o).contains(&format!("'{l}'", l = l.display())),
            "{}",
            out(&o)
        );
    }

    /// `chgrp '' f` asks for nothing: no error, and `-v` says so in the form with no
    /// group named at all (card §7 pitfall 6, measured).
    #[test]
    fn an_empty_group_asks_for_nothing() {
        let d = dir("nothing");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        let before = owner_of(&f);
        let o = run(&["", f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, b"", "nothing is asked for, so nothing is printed");
        assert_eq!(owner_of(&f), before, "the file is left alone");
        let o = run(&["-v", "", f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(
            out(&o),
            format!("ownership of '{}' retained\n", f.display()),
            "the ownership wording, not the group one (measured)"
        );
        assert_eq!(owner_of(&f), before, "the file is left alone");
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

    /// `Target::spec_text`: the row's `new_group` for every form of the request —
    /// GROUP as typed and nothing else (card §7 pitfall 4: `+4` prints `+4`,
    /// `0001000` prints `0001000`; the resolver and `--reference` always fill
    /// `group_name`). Which part was asked for is the request's, not the row's
    /// (`text::parts_of_request`).
    #[test]
    fn the_spec_text_of_every_form() {
        let t = |gid: Option<u32>, gn: Option<&str>| Target {
            gid,
            group_name: gn.map(|s| s.as_bytes().to_vec()),
        };
        let s = |t: Target| {
            t.spec_text()
                .map(|d| String::from_utf8(d).expect("utf-8"))
                .unwrap_or_default()
        };
        assert_eq!(
            s(t(Some(113), Some("docker"))),
            "docker",
            "the name as written"
        );
        assert_eq!(s(t(Some(4), Some("+4"))), "+4", "the `+` stays");
        assert_eq!(
            s(t(Some(1000), Some("0001000"))),
            "0001000",
            "the zeros stay"
        );
        // a request that touches nothing carries no text at all
        assert_eq!(
            t(None, None).spec_text(),
            None,
            "`chgrp ''` asks for nothing"
        );
    }
}
