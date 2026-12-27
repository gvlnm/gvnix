use gvnix_applet_api::prelude::*;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::args::{Interactive, RmArgs};
use crate::schema::{KIND_DIR, KIND_FILE, RM};
use crate::upstream::{clean_trailing_slashes, is_root_path, path_is_current_or_parent_directory};

// errno numbers as the pinned reference has them (asm-generic/errno.h on Linux), so that
// `error_text` prints the system's message and `ErrRecordExt::io` carries the name
// (04 §8). `applets/mkdir/src/run.rs:31-40` does the same.
const ENOENT: i32 = 2;
const EACCES: i32 = 13;
const EEXIST: i32 = 17;
const ENOTDIR: i32 = 20;
const EISDIR: i32 = 21;
const EINVAL: i32 = 22;
const ENOTEMPTY: i32 = 39;
const EROFS: i32 = 30;
const EILSEQ: i32 = 84;

/// `directory_status`' answers (`src/system.h:296-327`): the two sentinels and the
/// `0`/errno convention the C code compares against.
const DS_UNKNOWN: i32 = -2;
const DS_EMPTY: i32 = -1;
const DS_NONEMPTY: i32 = 0;

fn errno(code: i32) -> io::Error {
    io::Error::from_errno(code)
}

/// Remove the operands exactly as GNU's `rm` does: one `fts` walk per command-line
/// argument (`src/remove.c:604-648`), and an answer for every entry it comes back with.
/// The function names and the split of the work are upstream's (`remove`, `handle_dir`,
/// `remove_file`, `remove_dir`, `excise`); the messages, the order of the checks, and the
/// depth-first post-order are GNU's, because that is what the reference prints. See
/// `UPSTREAM.md`.
pub fn run(a: &RmArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let mut r = Remover::new(a, ctx, io)?;
    // src/rm.c:351-364: `-I` and `--interactive=once` ask once for the whole command
    // line, before any of it is touched, and only when recursing or when more than three
    // names were given. A negative answer ends the command with status 0
    // (`if (!yesno ()) return EXIT_SUCCESS;`) — nothing is reported, nothing is removed.
    if a.prompt_once && (a.recursive || a.operands.len() > 3) {
        let n = a.operands.len();
        let s = if n == 1 { "" } else { "s" };
        let q = if a.recursive {
            format!(
                "{}: remove {n} argument{s} recursively? ",
                crate::Rm::META.name
            )
        } else {
            format!("{}: remove {n} argument{s}? ", crate::Rm::META.name)
        };
        if !r.ask(&q) {
            return Ok(Status::OK);
        }
    }
    for op in &a.operands {
        if r.ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        r.walk_operand(Path::new(op))?;
        if r.stopped {
            // The stage's output went away, so nothing more can be reported: the work
            // stops here (04 §6, `Flow::Stop`). `NOTES.md`, known differences.
            break;
        }
        if r.cancelled {
            return Ok(Status::cancelled());
        }
    }
    Ok(r.io.status())
}

struct Remover<'a> {
    a: &'a RmArgs,
    ctx: &'a mut RunCtx,
    io: &'a mut StageIo,
    /// GNU's `x.root_dev_ino`: the `(dev, ino)` of `/`, looked up only when removing
    /// recursively while preserving `/` (src/rm.c:305-310). `None` turns the check off.
    root_dev_ino: Option<(u64, u64)>,
    /// Set once an emit returned `Flow::Stop`.
    stopped: bool,
    /// Set when `ctx.cancelled()` was seen in a long walk.
    cancelled: bool,
    /// The directories of the recursive walk that are still open, outermost first
    /// (`fts`'s chain of `FTSENT`s and their `fts_dirp`s, `lib/fts.c:885-894`).
    stack: Vec<Frame>,
}

impl<'a> Remover<'a> {
    fn new(
        a: &'a RmArgs,
        ctx: &'a mut RunCtx,
        io: &'a mut StageIo,
    ) -> Result<Remover<'a>, RunError> {
        // src/rm.c:305-310: `get_root_dev_ino` failing is fatal, with its errno
        // (`error (EXIT_FAILURE, errno, "failed to get attributes of %s", quoteaf ("/"))`).
        let root_dev_ino = if a.recursive && a.preserve_root {
            // The policy is asked before the file system, so that a refusal is the auth
            // refusal (04 §4, exit 126) and not a `stat` error with the code 1 GNU would
            // answer for a `/` it cannot read.
            ctx.authorize_path(Path::new("/"), ActionClass::Read)?;
            match ctx.fs().metadata(Path::new("/"), false) {
                Ok(m) => m.identity(),
                Err(e) => {
                    return Err(RunError::Other(format!(
                        "failed to get attributes of {}: {}",
                        quote_name(Path::new("/").as_os_str(), QuoteStyle::ShellEscapeAlways),
                        error_text(&e)
                    )));
                }
            }
        } else {
            None
        };
        Ok(Remover {
            a,
            ctx,
            io,
            root_dev_ino,
            stopped: false,
            cancelled: false,
            stack: Vec::new(),
        })
    }

    // ---- one command-line argument ----------------------------------------------------

    /// Where `rm()` starts for one argument (src/remove.c:604-648): `fts` stats the name
    /// itself, and anything that is not a directory — including a name whose `stat`
    /// failed, `FTS_NS` — is excised as one. The repeated trailing slashes go first, as
    /// `fts_open` does (`lib/fts.c:469-478`), because the trimmed spelling is what every
    /// later message shows: `rm -rv d//` reports `removed directory 'd/'` (measured).
    fn walk_operand(&mut self, op: &Path) -> Result<(), RunError> {
        if op.as_os_str().is_empty() {
            // `unlink("")` is `ENOENT` in the reference, and the empty name is quoted in
            // the message (measured). `AuthFs::remove_file` would resolve the empty name
            // against the stage's cwd and answer `EISDIR` for *that* directory; the same
            // is worked around in `applets/mkdir/src/run.rs:180-186`.
            if !self.a.force {
                self.cannot_remove(op, &errno(ENOENT));
            }
            return Ok(());
        }
        let p = clean_trailing_slashes(op);
        // fts' `fts_stat` passes `AT_SYMLINK_NOFOLLOW` unless the name ends in a slash
        // (lib/fts.c:1512-1530), which is why `rm -r l` unlinks the link while
        // `rm -r l/` descends into its target (`cases.sh`'s `-rv ldir/` row, measured).
        // The argument itself is still unlinked by its own spelling: `rm -rv l/` fails
        // with `Not a directory` on the link.
        let follow = ends_with_slash(op);
        let loc = Loc::Arg {
            disp: p.to_path_buf(),
        };
        match self.meta(&loc, false) {
            // FTS_D: a directory argument.
            Ok(m) if m.kind == FileKind::Dir => self.walk_dir(&loc, &m, follow),
            // FTS_F / FTS_SL / FTS_SLNONE / FTS_DEFAULT / FTS_NS: GNU calls `unlinkat`
            // and reports *its* errno, never the stat's — which is why `rm f/` says
            // `Not a directory` (measured) with the errno of the unlink. Before it, the
            // `FTS_F`-and-friends branch of `rm_fts` asks (`src/remove.c:570-575`).
            _ => {
                let mut ds = DS_UNKNOWN;
                if self
                    .prompt(&loc, false, PromptAction::RemoveDir, &mut ds, false)?
                    .proceed()
                {
                    self.try_remove(&loc, false, None)?;
                }
                Ok(())
            }
        }
    }

    /// `rm_fts`'s `FTS_D` branch (src/remove.c:448-545) for a directory argument.
    fn walk_dir(&mut self, loc: &Loc, st: &FileMeta, follow: bool) -> Result<(), RunError> {
        // src/remove.c:449-462: neither recursive nor an empty directory with `-d` →
        // `EISDIR` (`ENOTEMPTY` with `-d` on a non-empty one) and skip the contents.
        let mut list_err: Option<i32> = None;
        if !self.a.recursive {
            let try_to_remove = match self.a.dir {
                false => false,
                true => match self.dir_status(loc) {
                    Ok(true) => true,
                    Ok(false) => false,
                    Err(e) => {
                        // An unreadable directory is still attempted, and the reason the
                        // listing failed is kept for the message (src/remove.c:421-429).
                        list_err = e.errno();
                        true
                    }
                },
            };
            if !try_to_remove {
                let e = errno(if self.a.dir { ENOTEMPTY } else { EISDIR });
                self.cannot_remove(&loc.disp(), &e);
                return Ok(());
            }
        }
        // The checks that apply only to a command-line argument (src/remove.c:464-523).
        if self.argument_checks(loc, st)? {
            return Ok(());
        }
        if !self.a.recursive {
            // `-d` on an empty (or unreadable) directory: excised here, and its contents
            // are never visited (`fts_skip_tree`, src/remove.c:529-536). The reference
            // asks twice in this branch, and in this order: the `FTS_D` visit asks whether
            // to *descend*, and an accepted empty directory is excised there so it is
            // never asked about again (src/remove.c:529-536); when the listing failed,
            // `fts` hands the same node back as `FTS_DNR` and the second visit asks
            // whether to remove it — which is where `attempt removal of inaccessible
            // directory` comes from (src/remove.c:297-299, and `test_inaccessible_dir_
            // interactive`).
            let mut ds = match list_err {
                Some(e) => e,
                None => DS_EMPTY,
            };
            let a = self.prompt(loc, true, PromptAction::DescendIntoDir, &mut ds, false)?;
            if a == Answer::Accepted && ds == DS_EMPTY {
                self.try_remove(loc, true, list_err)?;
                return Ok(());
            }
            if !a.proceed() {
                self.mark();
                return Ok(());
            }
            if self
                .prompt(loc, true, PromptAction::RemoveDir, &mut ds, false)?
                .proceed()
            {
                self.try_remove(loc, true, list_err)?;
            }
            return Ok(());
        }
        self.walk_tree(loc, st, follow)
    }

    /// `rm_fts`'s `ent->fts_level == FTS_ROOTLEVEL` block. `true` means the argument is
    /// skipped and nothing further is done with it.
    fn argument_checks(&mut self, loc: &Loc, st: &FileMeta) -> Result<bool, RunError> {
        let p = &loc.disp();
        // POSIX, and src/remove.c:470-478: a basename of `.` or `..` is diagnosed, and
        // that argument is left alone — however it was spelled (`d/..`, `/./`, `./`).
        if path_is_current_or_parent_directory(p.as_os_str().as_encoded_bytes()) {
            self.note(format_args!(
                "refusing to remove '.' or '..' directory: skipping {}",
                quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways)
            ));
            return Ok(true);
        }
        // src/remove.c:483-488 with `lib/root-dev-ino.h:33-45`: `/` is protected while
        // `--recursive` and the default `--preserve-root` are both in effect.
        if is_root_path(p, self.root_dev_ino, st.identity()) {
            let q = quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways);
            if p.as_os_str().as_encoded_bytes() == b"/" {
                // `STREQ (Dirname, "/")` picks the short form.
                self.note(format_args!(
                    "it is dangerous to operate recursively on {q}"
                ));
            } else {
                self.note(format_args!(
                    "it is dangerous to operate recursively on {q} (same as {})",
                    quote_name(Path::new("/").as_os_str(), QuoteStyle::ShellEscapeAlways)
                ));
            }
            self.note(format_args!(
                "use --no-preserve-root to override this failsafe"
            ));
            return Ok(true);
        }
        // src/remove.c:490-522: `--preserve-root=all` rejects an argument that is the
        // root of a file system, found by comparing it with its own parent.
        if self.a.preserve_all_root {
            let up = joined(p, OsStr::new(".."));
            match self.ctx.fs().metadata(&up, false) {
                Err(_) => {
                    // lines 494-501: the parent could not be stated.
                    self.note(format_args!(
                        "failed to stat {}: skipping {}",
                        quote_name(up.as_os_str(), QuoteStyle::ShellEscapeAlways),
                        quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways)
                    ));
                    return Ok(true);
                }
                Ok(u) if u.dev.is_some() && st.dev.is_some() && u.dev != st.dev => {
                    self.skip_different_device(p);
                    self.note(format_args!("and --preserve-root=all is in effect"));
                    return Ok(true);
                }
                _ => {}
            }
        }
        Ok(false)
    }

    // ---- the recursive descent, by handle ---------------------------------------------

    /// The entries of a directory being removed with `-r`, each completely dealt with
    /// before the directory itself: the depth-first post-order of `fts_read`
    /// (`src/remove.c:547-576`, `lib/fts.c:885-894`) — by handle (spec card §7 pitfall
    /// 6, api-0.53). Every frame owns the open directory it lists; entries come from
    /// `DirHandle::entries`, a subdirectory is entered with `open_dir_at`, and an entry is
    /// removed with its parent frame's `remove_at`. Nothing below the argument is resolved
    /// by path a second time, so a directory swapped for a symbolic link while the walk
    /// runs cannot redirect a later removal: `rm-review/race.sh` measures 0 of victim's
    /// 20 000 files taken, as GNU's `fts` does, where the path walk took 12 623. Names
    /// longer than `PATH_MAX` are reachable, which is what upstream's
    /// `test_rm_recursive_very_deep_hierarchy` is about. The display path stays as
    /// `fts_path`, so every message and `-v` line is spelled exactly as before.
    ///
    /// The stack is explicit, as `fts` keeps one: a tree 32 768 levels deep would run a
    /// Rust recursion out of stack.
    fn walk_tree(&mut self, loc: &Loc, st: &FileMeta, follow: bool) -> Result<(), RunError> {
        // `fts->fts_dev`: the device of the command-line argument, which
        // `--one-file-system` compares every directory with (`lib/fts.c:1022-1026`).
        let root_dev = st.dev;
        self.enter(loc, Some(st), follow)?;
        if !self.descend_prompt(self.stack.len() - 1)? {
            return Ok(());
        }
        loop {
            if self.ctx.cancelled() {
                self.cancelled = true;
                return Ok(());
            }
            if self.stopped {
                return Ok(());
            }
            // The next entry of the deepest directory being walked, if it has one.
            let next = match self.stack.last() {
                None => return Ok(()), // the walk is over
                Some(f) if f.idx >= f.entries.len() => None,
                Some(f) => {
                    let e = f.entries[f.idx].clone();
                    let up = f.me.clone();
                    let parent = self.stack.len() - 1;
                    self.stack[parent].idx += 1;
                    Some((parent, e, up))
                }
            };
            let Some((parent, e, up)) = next else {
                // Post-order: the directory itself, unless something under it already
                // failed (`mark_ancestor_dirs`, src/remove.c:375-384). `rm_fts`'s `FTS_DP`
                // case asks first (line 571) and only then excises (line 575).
                let Some(fr) = self.stack.pop() else {
                    return Ok(());
                };
                if !fr.marked {
                    let mut ds = DS_UNKNOWN;
                    let a = self.prompt(&fr.loc, true, PromptAction::RemoveDir, &mut ds, false)?;
                    if a.proceed() && !self.try_remove(&fr.loc, true, fr.list_err)? {
                        self.mark();
                    }
                }
                continue;
            };
            let loc = Loc::Entry {
                parent,
                name: e.name.clone(),
                up,
            };
            // Whether it is a directory: `d_type` from the listing when it knows
            // (FTS_NOSTAT), an `fstatat` through the parent's handle when it does not
            // (`lib/fts.c:1524-1540`, and the answer is `ent->fts_info` at
            // `src/remove.c:570`).
            let mut meta: Option<FileMeta> = None;
            let mut is_dir = e.kind == Some(FileKind::Dir);
            if e.kind.is_none() {
                match self.meta(&loc, false) {
                    Ok(m) if m.kind == FileKind::Dir => {
                        is_dir = true;
                        meta = Some(m);
                    }
                    // FTS_NS as well: the name is gone or cannot be stated, and GNU
                    // calls `unlinkat` anyway to say why.
                    _ => {}
                }
            }
            if !is_dir {
                let mut ds = DS_UNKNOWN;
                if self
                    .prompt(&loc, false, PromptAction::RemoveDir, &mut ds, false)?
                    .proceed()
                    && !self.try_remove(&loc, false, None)?
                {
                    self.mark();
                }
                continue;
            }
            // A subdirectory is stated in any case: to enter it, and for
            // `--one-file-system`.
            let m = match meta {
                Some(m) => m,
                None => match self.meta(&loc, false) {
                    Ok(m) => m,
                    Err(_) => {
                        let mut ds = DS_UNKNOWN;
                        if self
                            .prompt(&loc, false, PromptAction::RemoveDir, &mut ds, false)?
                            .proceed()
                            && !self.try_remove(&loc, false, None)?
                        {
                            self.mark();
                        }
                        continue;
                    }
                },
            };
            if self.a.one_file_system && root_dev.is_some() && m.dev.is_some() && m.dev != root_dev
            {
                // `lib/fts.c:885-894` turns such a directory into a post-order visit
                // without descending, and `src/remove.c:526-536` reports it and marks
                // its ancestors; the directory itself is not attempted. Measured with
                // a `tmpfs` under the operand: the whole subtree stays.
                self.skip_different_device(&loc.disp());
                self.mark();
                continue;
            }
            self.enter(&loc, Some(&m), false)?;
            if !self.descend_prompt(self.stack.len() - 1)? {
                continue;
            }
        }
    }

    /// The `FTS_D` tail for the frame that `enter` has just pushed (src/remove.c:525-545):
    /// ask whether to descend into that directory. `false` means the frame was dropped and
    /// the walk goes on without it — either the directory was accepted and empty, in which
    /// case it is excised here and its (empty) contents are never visited
    /// (`src/remove.c:529-536`, which is why an empty directory is asked about only once),
    /// or the answer was no / the asking failed, which marks the ancestors and skips the
    /// subtree (lines 538-542).
    fn descend_prompt(&mut self, frame: usize) -> Result<bool, RunError> {
        let l = self.stack[frame].loc.clone();
        let mut ds = DS_UNKNOWN;
        let a = self.prompt(&l, true, PromptAction::DescendIntoDir, &mut ds, false)?;
        if a == Answer::Accepted && ds == DS_EMPTY {
            self.stack.pop();
            if !self.try_remove(&l, true, None)? {
                self.mark();
            }
            return Ok(false);
        }
        if a.proceed() {
            return Ok(true);
        }
        self.stack.pop();
        self.mark();
        Ok(false)
    }

    /// Enters one directory of the walk and pushes its frame: `fts_read`'s `FTS_D` step
    /// into `fts_build` (lib/fts.c:1275-1315). A directory that cannot be opened keeps a
    /// frame with no entries and the errno to report, exactly as `fts_build` leaves the
    /// node as `FTS_DNR` with its `fts_errno`; the removal of the directory is still
    /// attempted, and `src/remove.c:421-429` prefers that errno to the `rmdir` one.
    ///
    /// The handle must describe the directory the stat described. `fts_safe_changedir`
    /// compares `fstat (dirfd)` with the entry's `st_dev`/`st_ino` before walking a
    /// directory it has just opened (lib/fts.c:2093-2104) and, if they differ, answers
    /// `ENOENT` — its comment reads "disinformation" — which reaches the application as an
    /// `FTS_DNR` with that errno. We ask the same question of every directory we enter and
    /// do not descend on a different answer: between the `lstat` and the `openat` the name
    /// may have been replaced by another directory, and taking down entries of that one is
    /// the mistake pitfall 6 is about. (`fts` itself skips the check when it opened with
    /// `O_NOFOLLOW`, as it does here; it keeps it for a logical walk and for `..`.)
    fn enter(&mut self, loc: &Loc, st: Option<&FileMeta>, follow: bool) -> Result<(), RunError> {
        let (handle, list_err) = match self.open_dir(loc, follow) {
            Err(e) => (None, e.errno()),
            Ok(h) => match (h.metadata(), st.and_then(|s| s.identity())) {
                (Ok(m), Some(want)) if m.identity() != Some(want) => (None, Some(ENOENT)),
                _ => (Some(h), None),
            },
        };
        let (entries, err) = match &handle {
            Some(h) => h.entries(),
            None => (Vec::new(), None),
        };
        let list_err = list_err.or(err.and_then(|e| e.errno()));
        self.stack.push(Frame {
            loc: loc.clone(),
            me: loc.link(),
            handle,
            entries,
            idx: 0,
            list_err,
            marked: false,
        });
        Ok(())
    }

    // ---- reaching one node -------------------------------------------------------------

    /// The `lstat` of a node: through its parent's open directory for an entry, by path
    /// for an argument (whose parent is not open, as in `fts`'s root).
    fn meta(&self, l: &Loc, follow: bool) -> io::Result<FileMeta> {
        match l {
            Loc::Arg { disp } => self.ctx.fs().metadata(disp, follow),
            Loc::Entry { parent, name, .. } => match self.stack[*parent].handle.as_ref() {
                Some(h) => h.metadata_at(name, follow),
                // Not reachable: the entry came out of that directory's listing.
                None => Err(errno(ENOENT)),
            },
        }
    }

    /// Opens a directory of the walk. Only an argument can be named with a trailing
    /// slash, so `follow` is a property of the argument, never of an entry: `open_dir_at`
    /// refuses a symbolic link (`ELOOP`/`ENOTDIR`), which is what keeps the walk inside
    /// the tree the argument named.
    fn open_dir(&self, l: &Loc, follow: bool) -> io::Result<DirHandle> {
        match l {
            Loc::Arg { disp } => self.ctx.fs().open_dir(disp, follow),
            Loc::Entry { parent, name, .. } => match self.stack[*parent].handle.as_ref() {
                Some(h) => h.open_dir_at(name),
                None => Err(errno(ENOENT)),
            },
        }
    }

    /// Where the policy is asked about for this node. An entry's path is built from the
    /// handle's own canonical path, so a symbolic link in the argument cannot make a path
    /// scope pass (spec card §7 pitfall 5).
    fn policy_path(&self, l: &Loc) -> PathBuf {
        match l {
            Loc::Arg { disp } => disp.clone(),
            Loc::Entry { parent, name, .. } => match self.stack[*parent].handle.as_ref() {
                Some(h) => h.path().join(name),
                None => l.disp(),
            },
        }
    }

    /// The removal of a node: `unlinkat` through the parent's directory for an entry, and
    /// by path for an argument (src/remove.c:391-403).
    fn remove_at(&mut self, l: &Loc, dir: bool) -> io::Result<()> {
        match l {
            Loc::Arg { disp } => {
                if dir {
                    self.ctx.fs().remove_dir(disp)
                } else {
                    self.ctx.fs().remove_file(disp)
                }
            }
            Loc::Entry { parent, name, .. } => match self.stack[*parent].handle.as_ref() {
                Some(h) => h.remove_at(name, dir),
                None => Err(errno(ENOENT)),
            },
        }
    }

    /// `directory_status` (`src/system.h:302-327`): open the directory with
    /// `O_RDONLY|O_DIRECTORY|O_NOFOLLOW|O_NONBLOCK` and read one entry. GNU's `-1`/`0`/
    /// errno becomes `Ok(true)` (empty) / `Ok(false)` (non-empty) / `Err` (cannot tell).
    /// The `.` and `..` entries never count: `readdir_ignoring_dot_and_dotdot`, and
    /// `read_dir`/`DirHandle::entries` do the same. For a directory the walk is inside,
    /// the open is relative to the parent's handle (as `fts_accpath` is).
    fn dir_status(&mut self, l: &Loc) -> Result<bool, io::Error> {
        let mut it = match l {
            Loc::Arg { disp } => self.ctx.fs().read_dir(disp)?,
            Loc::Entry { .. } => {
                let h = self.open_dir(l, false)?;
                let (v, e) = h.entries();
                if let Some(e) = e {
                    return Err(e);
                }
                return Ok(v.is_empty());
            }
        };
        match it.next() {
            None => Ok(true),
            Some(Ok(_)) => Ok(false),
            Some(Err(e)) => Err(e),
        }
    }

    /// `mark_ancestor_dirs` (src/remove.c:375-384): after a failed removal or a skip, no
    /// ancestor of that entry is attempted either — GNU reports one failure per subtree,
    /// not one per level (spec card §7 pitfall 4, upstream's `test_only_first_error_
    /// recursive`).
    fn mark(&mut self) {
        for f in self.stack.iter_mut() {
            f.marked = true;
        }
    }

    // ---- the prompts -----------------------------------------------------------------

    /// `yesno()` (`lib/yesno.c:31-63`): the question goes to stderr with no newline and
    /// the error port is flushed before the answer is read, so it is visible while the
    /// stage waits; the answer is one line of the stage's stdin (`AppletMeta.inputs`,
    /// card §2), and yes means the line starts with `y` or `Y`. EOF, an empty line and a
    /// read error all mean no, which is what `yesno` answers (`response_len <= 0` →
    /// false; without NLS the code tests `c == 'y' || c == 'Y'` on the first byte). The
    /// C builds with NLS uses `rpmatch`, whose C-locale `yesexpr` is the same first
    /// letter; the reference's own answers were measured both ways (`y`, `Y`, `Yesh`,
    /// `yes`, `x`, `` and EOF).
    fn ask(&mut self, q: &str) -> bool {
        // A failed write to the error port is the core's to report (04 §4); the C does
        // not look at `fprintf`'s result either.
        let _ = self.io.err().bytes(q.as_bytes());
        let _ = self.io.err().flush();
        {
            let inp = self.io.input(0);
            let mut it = inp.lines(b'\n');
            match it.next_line() {
                Some(Ok(l)) => matches!(l.first(), Some(b'y' | b'Y')),
                // `None` (EOF, or an empty buffer at EOF) and a read error are both "no"
                // to `yesno()`.
                _ => false,
            }
        }
    }

    /// `write_protected_non_symlink` (`src/remove.c:95-160`): 1 for a name the user may
    /// not write, 0 for a writable name or a symbolic link or for a user who can write any
    /// file at all (`can_write_any_file()`: root, or `CAP_DAC_OVERRIDE`), and -1 with the
    /// errno when that cannot be told — the `-1` is what makes `rm -i nope` answer
    /// `cannot remove` instead of asking (measured).
    ///
    /// The contract asks the question with `AuthFs::access(p, Access::Write)` (api-0.42,
    /// `crates/gvnix-applet-api/src/fs.rs:288`), which is GNU's `faccessat (…, W_OK,
    /// AT_EACCESS)` for the ids a stage runs with; for root it succeeds on every existing
    /// name, which is also what `can_write_any_file()` answers. Two differences the
    /// contract cannot express are in CONTRACT_REQUEST §4: `access` answers only yes/no,
    /// where GNU separates a failure that is not `EACCES` (`EROFS` on a read-only file
    /// system) and reports that errno instead of prompting, and it is a path call, so a
    /// name past `PATH_MAX` answers "no" where GNU asks the directory-descriptor form.
    fn write_protected(&mut self, l: &Loc, st: &mut Option<FileMeta>) -> (i32, i32) {
        match self.meta(l, false) {
            Err(e) => (-1, e.errno().unwrap_or(0)),
            Ok(m) => {
                if m.kind == FileKind::Symlink {
                    // lines 104-105: a link's own permissions are not the question.
                    return (0, 0);
                }
                *st = Some(m);
                if self.ctx.fs().access(&self.policy_path(l), Access::Write) {
                    (0, 0)
                } else {
                    (1, 0)
                }
            }
        }
    }

    /// `get_dir_status` (`src/remove.c:167-173`): ask `directory_status` once per node and
    /// keep the answer in the caller's `ds`, exactly as the C caches it in `dir_status`
    /// across the two questions for one node.
    fn get_dir_status(&mut self, l: &Loc, ds: &mut i32) -> Result<i32, RunError> {
        if *ds != DS_UNKNOWN {
            return Ok(*ds);
        }
        *ds = match self.dir_status(l) {
            Ok(true) => DS_EMPTY,
            Ok(false) => DS_NONEMPTY,
            // `directory_status` returns the errno of the `openat` or of the `readdir`
            // (src/system.h:302-327); `0` is reserved for "not empty", so a missing
            // number cannot happen here.
            Err(e) => e.errno().unwrap_or(EACCES),
        };
        Ok(*ds)
    }

    /// `prompt()` (`src/remove.c:188-324`), line for line: whether this node is asked
    /// about at all, which of the five questions is asked, and what the answer means.
    /// `rm_fts` calls it for every node `fts` returns — once with `DescendIntoDir`
    /// before a directory is entered (line 526) and once with `RemoveDir` before anything
    /// is unlinked (line 571) — so the order of the questions is the order of the walk.
    ///
    /// `ds` is the node's `dir_status` cache, `DS_UNKNOWN` to start (as `rm_fts`'
    /// `int dir_status = DS_UNKNOWN;` at line 444 is); it is filled in where the C fills
    /// it in, which is where the *answer* depends on emptiness. `marked` is
    /// `ent->fts_number`: something below this directory already failed or was declined.
    fn prompt(
        &mut self,
        l: &Loc,
        is_dir: bool,
        act: PromptAction,
        ds: &mut i32,
        marked: bool,
    ) -> Result<Answer, RunError> {
        // lines 206-207: an ancestor of what failed is not asked about.
        if marked {
            return Ok(Answer::Declined);
        }
        if self.a.interactive == Interactive::Never {
            // lines 209-210: `-f`, `--interactive=never|no|none`.
            return Ok(Answer::Proceed);
        }
        let always = self.a.interactive == Interactive::Always;
        // line 200: `dirent_type` starts as what `rm_fts` knows from `fts_info`; for the
        // rest the type is only looked for if a question may be asked.
        let mut kind = if is_dir { Some(FileKind::Dir) } else { None };
        let mut st: Option<FileMeta> = None;
        let mut wp = 0i32;
        let mut wp_errno = 0i32;
        // lines 212-219: unless `-f` set `ignore_missing_files`, and only with `-i` or a
        // terminal stdin (`x->interactive == RMI_ALWAYS || x->stdin_tty`) — which is why
        // nothing is asked of a pipe-fed stage without `-i`/`-I` (`test_prompts_no_tty`).
        if !self.a.force && (always || self.a.stdin_tty) && kind != Some(FileKind::Symlink) {
            let (v, e) = self.write_protected(l, &mut st);
            wp = v;
            wp_errno = e;
        }
        if wp == 0 && !always {
            // lines 221 and 322-323: nothing to ask about.
            return Ok(Answer::Proceed);
        }
        // lines 223-239: `DT_UNKNOWN` is resolved by an `fstatat` of the name.
        if wp >= 0 && kind.is_none() {
            match self.meta(l, false) {
                Ok(m) => {
                    kind = Some(m.kind);
                    st = Some(m);
                }
                Err(e) => {
                    // "This happens, e.g., with 'rm '''."
                    wp = -1;
                    wp_errno = e.errno().unwrap_or(0);
                }
            }
        }
        if wp >= 0 {
            if kind == Some(FileKind::Symlink) && !always {
                // lines 244-248: "using permissions doesn't make sense for symlinks".
                return Ok(Answer::Proceed);
            }
            if kind == Some(FileKind::Dir) {
                // lines 250-261: without `-r`, a directory is an `EISDIR` rather than a
                // question — unless `-d` and it is empty or unreadable, which is what
                // `get_dir_status` answers. `x->recursive` short-circuits, so with `-r`
                // the status is *not* asked for here.
                if !(self.a.recursive || (self.a.dir && self.get_dir_status(l, ds)? != DS_NONEMPTY))
                {
                    wp = -1;
                    wp_errno = if *ds <= DS_NONEMPTY { EISDIR } else { *ds };
                }
            }
        }
        let q = quote_name(l.disp().as_os_str(), QuoteStyle::ShellEscapeAlways);
        if wp < 0 {
            // lines 266-270.
            self.cannot_remove(&l.disp(), &errno(wp_errno));
            return Ok(Answer::Failed);
        }
        let prog = crate::Rm::META.name;
        let text = if kind == Some(FileKind::Dir)
            && act == PromptAction::DescendIntoDir
            && self.get_dir_status(l, ds)? == DS_NONEMPTY
        {
            // lines 273-280.
            format!(
                "{prog}: descend into {}directory {q}? ",
                if wp > 0 { "write-protected " } else { "" }
            )
        } else if *ds > 0 {
            // lines 281-300: the directory could not be read. With `-d` an inaccessible
            // one is still removable, and the question says "attempt removal of
            // inaccessible directory"; otherwise this is the `cannot remove` of the
            // listing's errno.
            if !(self.a.dir && *ds == EACCES) {
                self.cannot_remove(&l.disp(), &errno(*ds));
                return Ok(Answer::Failed);
            }
            if act == PromptAction::DescendIntoDir {
                // "it's inaccessible, so don't prompt" — the removal is asked about at the
                // node's second visit.
                return Ok(Answer::Proceed);
            }
            format!("{prog}: attempt removal of inaccessible directory {q}? ")
        } else {
            // lines 301-319: `remove [write-protected ]<type> <name>? `. The type is
            // `file_type (sbuf)` with the `stat` of the name, which the C takes through
            // its own cache; the two strings are `regular file`/`regular empty file`,
            // `directory`, `symbolic link`, `fifo`, … (`lib/c-file-type.c:28-111`).
            let m = match st.take() {
                Some(m) => m,
                None => match self.meta(l, false) {
                    Ok(m) => m,
                    Err(e) => {
                        self.cannot_remove(&l.disp(), &e);
                        return Ok(Answer::Failed);
                    }
                },
            };
            format!(
                "{prog}: remove {}{} {q}? ",
                if wp > 0 { "write-protected " } else { "" },
                file_type(&m),
            )
        };
        // line 321: `RM_USER_ACCEPTED` or `RM_USER_DECLINED`. A decline is not an error:
        // the status stays 0 (`UPDATE_STATUS`, src/remove.h:92-99, and `rm.c:368` only
        // fails on `RM_ERROR`) — measured with `-i` and `n`: nothing removed, exit 0.
        if self.ask(&text) {
            Ok(Answer::Accepted)
        } else {
            Ok(Answer::Declined)
        }
    }
    // ---- the removals and the messages ------------------------------------------------

    /// `try_remove` is upstream's `remove_file`/`remove_dir` (`src/uu/rm/src/rm.rs:833-
    /// 901`) with GNU's `excise` inside it: `unlinkat` with or without `AT_REMOVEDIR`,
    /// the `-v` line when it worked, or `cannot remove <path>: <strerror>` when it did
    /// not. `false` means it failed, which is what makes the caller mark the ancestors.
    /// `alt` is the error of that directory's failed listing.
    fn try_remove(&mut self, l: &Loc, is_dir: bool, alt: Option<i32>) -> Result<bool, RunError> {
        // Spec card §7 pitfall 5: every path the walk reaches — operand or entry — is
        // authorized before it is touched. A refusal is the policy speaking, not the file
        // system: it ends the stage, which the core reports with exit 126 (04 §4). The
        // path asked about is the handle's canonical one for an entry, so a symbolic link
        // in the argument cannot trick a path scope.
        // (0.1.1) The deep path is built only for a policy that can refuse it.
        if self.ctx.checks_paths() {
            self.ctx
                .authorize_path(&self.policy_path(l), ActionClass::Delete)?;
        }
        let r = self.remove_at(l, is_dir);
        let mut e = match r {
            Ok(()) => {
                if self.a.verbose {
                    self.announce(&l.disp(), is_dir);
                }
                return Ok(true);
            }
            Err(e) => e,
        };
        // src/remove.c:405-416: a read-only file system answers `EROFS` for `unlinkat`
        // even when the name is not there, and GNU turns that into what it means — if a
        // `stat` of the same name says `ENOENT`, that is the errno to use; otherwise
        // `EROFS` stands. It costs one `stat`, and only on a path that has just failed
        // with `EROFS`. Measured, both sides: in the reference container with the corpus
        // mounted read-only, `rm -f /corpus/gen/tree/x0` is silent with exit 0 and
        // `rm /corpus/gen/tree/x0` says `No such file or directory`, not `Read-only file
        // system`; on the host, `rm /sys/nope` says the same (sysfs), and so do we.
        if e.errno() == Some(EROFS)
            && self.meta(l, false).err().and_then(|e2| e2.errno()) == Some(ENOENT)
        {
            e = errno(ENOENT);
        }
        if self.a.force && nonexistent_file_errno(&e) {
            // src/remove.c:418-419: with `-f`, a name that is provably missing is not an
            // error and does not set the status (spec card §7 pitfall 3).
            return Ok(true);
        }
        if is_dir
            && let Some(a) = alt
            // src/remove.c:421-429: after a failed listing, an `rmdir` errno of
            // `ENOTEMPTY`/`EISDIR`/`ENOTDIR`/`EEXIST` says nothing; the listing's does.
            && matches!(
                e.errno(),
                Some(ENOTEMPTY) | Some(EISDIR) | Some(ENOTDIR) | Some(EEXIST)
            )
        {
            e = errno(a);
        }
        self.cannot_remove(&l.disp(), &e);
        Ok(false)
    }

    /// `error (0, errno, "cannot remove %s", quoteaf (…))` and then the strerror: the
    /// quoting is GNU's `quoteaf` (shell-escape-always), the record carries the errno and
    /// the code (04 §8), the status becomes 1, and the stage's output is flushed first
    /// (`StageIo::err_record`, glibc's `error()` order).
    fn cannot_remove(&mut self, p: &Path, e: &io::Error) {
        // The record carries the path, the symbolic errno and the code (04 §8), so
        // `--err_E="errno = 'ENOENT'"` can route it (golden `rm-err-route`).
        let _ = self.io.err_record(
            ErrRecord::new(
                crate::Rm::META.name,
                format!(
                    "cannot remove {}: {}",
                    quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways),
                    error_text(e)
                ),
            )
            .path(p)
            .io(e),
        );
    }

    /// src/remove.c:556-568: a directory on another device.
    fn skip_different_device(&mut self, p: &Path) {
        self.note(format_args!(
            "skipping {}, since it's on a different device",
            quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways)
        ));
    }

    /// A diagnostic with no file-system error behind it: the record leaves `errno` and
    /// `code` unset (04 §8), and `err_record` still sets the status to 1 — every one of
    /// these is an `RM_ERROR` in GNU (src/remove.c:464-523).
    fn note(&mut self, m: impl std::fmt::Display) {
        let _ = self
            .io
            .err_record(ErrRecord::new(crate::Rm::META.name, m.to_string()));
    }

    /// The `-v` line: a row of `path` and `kind`, rendered by `text::RmText` as GNU's
    /// `removed %s` / `removed directory %s` (04 §9). Without `-v` no field is present
    /// and nothing is emitted (spec card §4.1).
    fn announce(&mut self, p: &Path, is_dir: bool) {
        if !self.a.verbose {
            return;
        }
        let kind = if is_dir { KIND_DIR } else { KIND_FILE };
        let flow = self
            .io
            .out()
            .row()
            .set(RM::PATH, p.as_os_str())
            .set(RM::KIND, kind)
            .emit();
        if flow == Flow::Stop {
            self.stopped = true;
        }
    }
}

/// One directory of the walk: the open directory itself, its remaining entries, and the
/// marks `fts` carries.
#[derive(Debug)]
struct Frame {
    /// Where this directory lives: an argument, or an entry of the frame below it. Its
    /// `disp` is `fts_path`: the name every message and `-v` line uses.
    loc: Loc,
    /// `loc`'s link in the display chain: the `up` of every entry listed here.
    me: Rc<Disp>,
    /// The open directory: every entry of `entries` is stated, entered and removed through
    /// it (api-0.53). `None` when it could not be opened, or when it turned out not to be
    /// the directory the `lstat` described — then `entries` is empty and `list_err` says
    /// why, as `FTS_DNR` does.
    handle: Option<DirHandle>,
    entries: Vec<DirEntry>,
    idx: usize,
    /// The `errno` of a failed listing (`FTS_DNR`'s `fts_errno`), if any. The number and
    /// not the `io::Error`, because that is what GNU substitutes (`src/remove.c:425-429`) and
    /// because `io::Error` is not `Clone`.
    list_err: Option<i32>,
    /// `fts_number`: something under here failed, so this directory is not attempted.
    marked: bool,
}

/// Where one node of the walk is, and the name its messages carry.
#[derive(Clone, Debug)]
enum Loc {
    /// A command-line argument: reached by path, because its parent directory is not open
    /// — as `fts`'s root is, with `fts_cwd_fd == AT_FDCWD`.
    Arg { disp: PathBuf },
    /// A directory entry: reached through the open frame that lists it. `parent` is that
    /// frame's index in `Remover::stack`; it stays valid while the entry is being dealt
    /// with, because the stack is unwound innermost-first.
    Entry {
        parent: usize,
        name: OsString,
        /// The display path of the frame that lists it.
        up: Rc<Disp>,
    },
}

impl Loc {
    /// The `fts_path` spelling: what the records, the `-v` rows and the prompts show.
    /// Built when asked for (0.1.1): a walk keeps one name per level in `Disp`, not a
    /// full path per frame, which was O(depth²) memory (1.1 GB at 32 Ki levels).
    fn disp(&self) -> PathBuf {
        match self {
            Loc::Arg { disp } => disp.clone(),
            Loc::Entry { name, up, .. } => joined(&up.path(), name),
        }
    }

    /// This node's own link in the display chain, for the frame it becomes.
    fn link(&self) -> Rc<Disp> {
        Rc::new(match self {
            Loc::Arg { disp } => Disp {
                up: None,
                part: disp.as_os_str().to_os_string(),
            },
            Loc::Entry { name, up, .. } => Disp {
                up: Some(up.clone()),
                part: name.clone(),
            },
        })
    }
}

/// `fts_path` as a chain (0.1.1): the argument, then one name per level. `path()` is
/// what the walk used to store in every frame.
#[derive(Debug)]
struct Disp {
    up: Option<Rc<Disp>>,
    part: OsString,
}

impl Disp {
    fn path(&self) -> PathBuf {
        let mut parts: Vec<&OsStr> = Vec::new();
        let mut d = Some(self);
        while let Some(x) = d {
            parts.push(&x.part);
            d = x.up.as_deref();
        }
        let mut p = OsString::with_capacity(parts.iter().map(|x| x.len() + 1).sum());
        for x in parts.iter().rev() {
            append(&mut p, x);
        }
        p.into()
    }
}

impl Drop for Disp {
    /// Releases the chain in a loop: 32 Ki nested drops would run out of stack.
    fn drop(&mut self) {
        let mut next = self.up.take();
        while let Some(d) = next {
            next = match Rc::try_unwrap(d) {
                Ok(mut d) => d.up.take(),
                Err(_) => None,
            };
        }
    }
}

/// Whether an argument ends in a separator: fts follows a symbolic link only then
/// (`lib/fts.c:1512-1530`), and `open_dir` is asked to do the same.
fn ends_with_slash(p: &Path) -> bool {
    p.as_os_str()
        .as_encoded_bytes()
        .last()
        .is_some_and(|c| std::path::is_separator((*c).into()))
}

/// `enum Prompt_action` (`src/remove.c:38-42`): the prompt for a directory is asked
/// twice, first whether to descend into it and then whether to remove it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptAction {
    DescendIntoDir,
    RemoveDir,
}

/// What `prompt()` answers (the `RM_*` of `src/remove.h:78-86`, as far as this caller
/// can see them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    /// No question was asked, and none was needed: go on (`RM_OK`).
    Proceed,
    /// The user was asked and said yes (`RM_USER_ACCEPTED`).
    Accepted,
    /// The user said no, or the node is the ancestor of something that failed
    /// (`RM_USER_DECLINED`). Not an error: the status stays 0.
    Declined,
    /// `cannot remove …` was reported (`RM_ERROR`).
    Failed,
}

impl Answer {
    /// `VALID_STATUS (s)` as `rm_fts` uses it: go on for `RM_OK` and
    /// `RM_USER_ACCEPTED` (src/remove.c:538, :573).
    fn proceed(self) -> bool {
        matches!(self, Answer::Proceed | Answer::Accepted)
    }
}

/// `c_file_type` (`lib/c-file-type.c:28-111`), the wording of the
/// `remove write-protected regular file 'x'? ` question. The objects that need
/// `S_TYPEIS*` (message queues, doors, ports, …) do not occur on a Linux file system, and
/// everything else in that table is one of the kinds `FileKind` has. The rule for
/// `regular file` versus `regular empty file` is line 39-40 (`st_size == 0`).
fn file_type(m: &FileMeta) -> &'static str {
    match m.kind {
        FileKind::File => {
            if m.size == 0 {
                "regular empty file"
            } else {
                "regular file"
            }
        }
        FileKind::Dir => "directory",
        FileKind::Symlink => "symbolic link",
        FileKind::Fifo => "fifo",
        FileKind::Socket => "socket",
        FileKind::Block => "block special file",
        FileKind::Char => "character special file",
        FileKind::Other => "weird file",
    }
}

/// The path of an entry under `parent`, spelled the way `fts` spells it: `d/` + `f` is
/// `d/f`, never `d//f` (`lib/fts.c:1009-1011` drops the parent's trailing separators
/// before appending the name).
fn joined(parent: &Path, name: &OsStr) -> PathBuf {
    let mut p = parent.as_os_str().to_os_string();
    append(&mut p, name);
    p.into()
}

fn append(p: &mut OsString, name: &OsStr) {
    if !p.is_empty() {
        p.push(gvnix_applet_api::joint(p.as_encoded_bytes()));
    }
    p.push(name);
}

/// `nonexistent_file_errno` (src/remove.c:329-354): the errnos that prove a name is not
/// there, so `-f` ignores them. `ELOOP` and `ENAMETOOLONG` are deliberately not among
/// them, as the C comment says.
fn nonexistent_file_errno(e: &io::Error) -> bool {
    matches!(
        e.errno(),
        Some(EILSEQ) | Some(EINVAL) | Some(ENOENT) | Some(ENOTDIR)
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gvnix_applet_api::{Authz, Registration};
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A scratch tree of our own, named with the process id like
    /// `applets/mkdir/src/run.rs:1043-1049`: another test process must not be removing
    /// these names while they are being checked. It is a guard: `Drop` takes the tree
    /// down, so a failing test does not leave one behind (rm's review round 1 found 21
    /// of these sets in `/tmp`). `chmod -R u+rwx` first, because the tests make
    /// directories `0o000`, `0o300` and `0o500`, which `remove_dir_all` cannot walk.
    pub(crate) struct Scratch(PathBuf);

    impl AsRef<Path> for Scratch {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            chmod_r(&self.0);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// `chmod -R u+rwx`, parent first, so that an unreadable directory is opened up
    /// before anything below it is visited.
    fn chmod_r(d: &Path) {
        let mut stack = vec![d.to_path_buf()];
        while let Some(p) = stack.pop() {
            let _ = std::fs::set_permissions(&p, PermissionsExt::from_mode(0o700));
            if let Ok(rd) = std::fs::read_dir(&p) {
                for e in rd.flatten() {
                    let q = e.path();
                    if e.file_type().is_ok_and(|t| t.is_dir()) {
                        stack.push(q);
                    } else {
                        let _ = std::fs::set_permissions(&q, PermissionsExt::from_mode(0o700));
                    }
                }
            }
        }
    }

    pub(crate) fn dir(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("gvnix-rm-run-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        std::fs::set_permissions(&d, PermissionsExt::from_mode(0o700)).expect("chmod scratch");
        Scratch(d)
    }

    /// The applet as the dispatcher runs it, in a working directory of our own and with
    /// arguments that are bytes: `testing::run` takes `&str` arguments and runs in the
    /// process's own directory (api-0.6), and half of what `rm` has to get right is about
    /// names it cannot carry (`-`, a name that is not UTF-8, a name under a directory
    /// that is not the process's).
    fn run_with(args: &[&OsStr], ctx: &mut RunCtx) -> (u8, Vec<u8>, Vec<u8>) {
        run_answering(args, b"", ctx)
    }

    /// The same with `answers` on the stage's stdin: the prompts of `-i`, `-I` and
    /// `--interactive` read one line per question from there (card §2, GNU's `yesno()`).
    fn run_answering(args: &[&OsStr], answers: &[u8], ctx: &mut RunCtx) -> (u8, Vec<u8>, Vec<u8>) {
        let (o, e) = (Buf::default(), Buf::default());
        let mut io = StageIo::new(
            Box::new(io::Cursor::new(answers.to_vec())),
            Box::new(o.clone()),
            Box::new(e.clone()),
        );
        let mut argv: Vec<OsString> = vec![OsString::from("rm")];
        argv.extend(args.iter().map(|a| a.to_os_string()));
        let code = Registration::new::<crate::Rm>()
            .applet()
            .main(argv, ctx, &mut io);
        drop(io);
        (
            code,
            o.0.lock().expect("not poisoned").clone(),
            e.0.lock().expect("not poisoned").clone(),
        )
    }

    /// [`run_with`] in the directory `d`, with the default policy.
    fn in_dir(args: &[&OsStr], d: impl AsRef<Path>) -> (u8, String, String) {
        let mut ctx = ctx_at(d);
        let (c, o, e) = run_with(args, &mut ctx);
        (
            c,
            String::from_utf8_lossy(&o).into_owned(),
            String::from_utf8_lossy(&e).into_owned(),
        )
    }

    /// [`run_answering`] in the directory `d`.
    fn in_dir_answering(
        args: &[&OsStr],
        answers: &[u8],
        d: impl AsRef<Path>,
    ) -> (u8, String, String) {
        let mut ctx = ctx_at(d);
        let (c, o, e) = run_answering(args, answers, &mut ctx);
        (
            c,
            String::from_utf8_lossy(&o).into_owned(),
            String::from_utf8_lossy(&e).into_owned(),
        )
    }

    /// The stage with a `ParseCtx` whose stdin *is* a terminal — the only way to reach
    /// the `x->stdin_tty` half of `prompt` (src/remove.c:213-214) in a test, because
    /// `Adapter::main` asks the process's own stdin
    /// (`crates/gvnix-applet-api/src/registry.rs:283`).
    fn in_dir_tty(args: &[&OsStr], answers: &[u8], d: impl AsRef<Path>) -> (u8, String, String) {
        let d = d.as_ref().to_path_buf();
        let mut ctx = ctx_at(&d);
        let mut argv: Vec<OsString> = vec![OsStr::new("rm").to_os_string()];
        argv.extend(args.iter().map(|a| a.to_os_string()));
        let m = crate::args::command()
            .try_get_matches_from(&argv)
            .expect("clap accepts the arguments");
        let p = ParseCtx {
            prog: "rm".into(),
            args: args.iter().map(|a| a.to_os_string()).collect(),
            cwd: d,
            stdin_tty: true,
            ..Default::default()
        };
        let a = crate::args::parse(&m, &p).expect("parse");
        let (o, e) = (Buf::default(), Buf::default());
        let mut io = StageIo::new(
            Box::new(io::Cursor::new(answers.to_vec())),
            Box::new(o.clone()),
            Box::new(e.clone()),
        );
        let st = run(&a, &mut ctx, &mut io).expect("run");
        drop(io);
        let take =
            |b: &Buf| String::from_utf8_lossy(&b.0.lock().expect("not poisoned")).into_owned();
        (st.as_u8(), take(&o), take(&e))
    }

    /// A context whose working directory is `d`, the way the dispatcher builds one;
    /// `testing::run` calls the same constructor with `"."`.
    fn ctx_at(d: impl AsRef<Path>) -> RunCtx {
        RunCtx::new(
            d.as_ref().to_path_buf(),
            Default::default(),
            1_767_225_600_000_000_000,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
    }

    /// A shared byte sink, like the one `gvnix_applet_api::testing` builds (a stage's
    /// output must be `'static`, so a local `Vec` cannot be borrowed into it).
    #[derive(Clone, Default)]
    struct Buf(Arc<std::sync::Mutex<Vec<u8>>>);

    impl io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("not poisoned").extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn s(p: &Path) -> String {
        p.to_str().expect("utf-8 test path").to_owned()
    }

    /// The whole point of the applet, end to end: a file goes, and its absence is an
    /// error unless `-f` (spec card §7 pitfall 3).
    #[test]
    fn a_file_is_removed_and_its_absence_is_an_error() {
        let d = dir("file");
        let f = d.join("f");
        std::fs::write(&f, b"x").expect("write");
        let (c, o, e) = in_dir(&[OsStr::new(&s(&f)[..])], &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!(o, "");
        assert!(!f.exists());
        let (c, _, e) = in_dir(&[OsStr::new(&s(&f)[..])], &d);
        assert_eq!(c, 1);
        assert_eq!(
            e,
            format!(
                "rm: cannot remove '{}': No such file or directory\n",
                f.display()
            )
        );
        let (c, o, e) = in_dir(&[OsStr::new("-f"), OsStr::new(&s(&f)[..])], &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!(o, "");
        assert_eq!(e, "");
    }

    /// Spec card §7 pitfalls 1-2: `/` and `.`/`..` are refused, with GNU's words, and the
    /// name in the message is the argument as fts would spell it (repeated trailing
    /// slashes collapsed, `lib/fts.c:469-478`).
    #[test]
    fn root_and_dot_are_refused() {
        let (c, _, e) = in_dir(&[OsStr::new("-r"), OsStr::new("/")], dir("root"));
        assert_eq!(c, 1);
        assert_eq!(
            e,
            "rm: it is dangerous to operate recursively on '/'\n\
             rm: use --no-preserve-root to override this failsafe\n"
        );
        // `//` is the root too, and GNU names it as one (lib/root-dev-ino.h:39-42).
        let (_, _, e) = in_dir(&[OsStr::new("-r"), OsStr::new("//")], dir("root2"));
        assert_eq!(
            e,
            "rm: it is dangerous to operate recursively on '//' (same as '/')\n\
             rm: use --no-preserve-root to override this failsafe\n"
        );
        let d = dir("dots");
        std::fs::create_dir(d.join("d")).expect("d");
        for (given, shown) in [
            (".", "."),
            ("..", ".."),
            ("./", "./"),
            ("..//", "../"),
            ("d/..", "d/.."),
            ("/./", "/./"),
        ] {
            let (c, _, e) = in_dir(&[OsStr::new("-r"), OsStr::new(given)], &d);
            assert_eq!(c, 1, "{given}");
            assert_eq!(
                e,
                format!("rm: refusing to remove '.' or '..' directory: skipping '{shown}'\n"),
                "{given}"
            );
        }
        // a name that merely contains dots is an ordinary file
        std::fs::write(d.join("..."), b"1").expect("write");
        let (c, _, e) = in_dir(&[OsStr::new("...")], &d);
        assert_eq!(c, 0, "{e}");
        assert!(!d.join("...").exists());
    }

    /// The names in `d`, in the order `readdir` returns them.
    fn readdir_names(d: &std::path::Path) -> Vec<String> {
        std::fs::read_dir(d)
            .expect("readdir")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// A tree comes down depth-first, and `-v` reports every removal in that order.
    #[test]
    fn a_tree_comes_down_in_the_walks_order() {
        let d = dir("tree");
        let t = d.join("t");
        std::fs::create_dir_all(t.join("e")).expect("tree");
        std::fs::write(t.join("f"), b"1").expect("write");
        std::fs::write(t.join("e/g"), b"2").expect("write");
        // siblings come in `readdir` order: on ext4 a per-file-system name hash, so the
        // expectation is built from the directory itself (CI's TMPDIR moved disks
        // 2026-12-05 and the order with it)
        let mut want = Vec::new();
        for n in readdir_names(&t) {
            match n.as_str() {
                "f" => want.push(format!("removed '{t}/f'", t = t.display())),
                "e" => {
                    want.push(format!("removed '{t}/e/g'", t = t.display()));
                    want.push(format!("removed directory '{t}/e'", t = t.display()));
                }
                other => panic!("{other}"),
            }
        }
        want.push(format!("removed directory '{t}'", t = t.display()));
        let (c, o, e) = in_dir(&[OsStr::new("-rv"), OsStr::new(&s(&t)[..])], &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!(
            o.lines().collect::<Vec<_>>(),
            want,
            "the order of the walk: entries first, then their directory"
        );
        assert!(!t.exists(), "the whole tree is gone");
    }

    /// The spelling an argument arrived in is the spelling every message uses, after the
    /// trailing-slash trim: `rm -rv d//` reports `removed directory 'd/'` (measured), and
    /// the entries under it are named `d/x`, never `d//x`.
    #[test]
    fn an_arguments_own_spelling_is_kept() {
        let d = dir("spelling");
        let t = d.join("t");
        std::fs::create_dir_all(&t).expect("t");
        std::fs::write(t.join("f"), b"1").expect("write");
        let given = format!("{t}/", t = t.display());
        let (c, o, _) = in_dir(&[OsStr::new("-rv"), OsStr::new(&given[..])], &d);
        assert_eq!(c, 0);
        assert_eq!(
            o.lines().collect::<Vec<_>>(),
            [
                format!("removed '{t}/f'", t = t.display()),
                format!("removed directory '{t}/'", t = t.display()),
            ]
        );
        // `d///` trims to `d/` (`lib/fts.c:475-478`, "do map /// to /")
        std::fs::create_dir_all(&t).expect("t");
        std::fs::write(t.join("f"), b"1").expect("write");
        let given = format!("{t}///", t = t.display());
        let (c, o, _) = in_dir(&[OsStr::new("-rv"), OsStr::new(&given[..])], &d);
        assert_eq!(c, 0);
        assert!(
            o.ends_with(&format!("removed directory '{t}/'\n", t = t.display())),
            "{o}"
        );
    }

    /// Spec card §7 pitfall 4: a failure is reported and the next operand is still dealt
    /// with; the ancestor of what could not be removed is not attempted (the reference
    /// reports one error per subtree, not one per level).
    #[test]
    fn a_failed_child_stops_its_parents_but_not_the_walk() {
        let d = dir("eacces");
        // ro/ is readable but not writable: what is under it cannot be unlinked.
        let ro = d.join("ro");
        std::fs::create_dir_all(ro.join("i")).expect("ro/i");
        let f = d.join("f");
        std::fs::write(&f, b"x").expect("write");
        std::fs::set_permissions(&ro, PermissionsExt::from_mode(0o500)).expect("chmod");
        let (c, _, e) = in_dir(
            &[
                OsStr::new("-r"),
                OsStr::new(&s(&ro)[..]),
                OsStr::new(&s(&f)[..]),
            ],
            &d,
        );
        std::fs::set_permissions(&ro, PermissionsExt::from_mode(0o700)).expect("chmod back");
        assert_eq!(c, 1);
        assert_eq!(
            e,
            format!(
                "rm: cannot remove '{}': Permission denied\n",
                ro.join("i").display()
            ),
            "only the failed child is reported, not its parent"
        );
        assert!(ro.exists(), "the unwritable tree stands");
        assert!(!f.exists(), "the other operand went");
    }

    /// A directory that cannot be listed is still attempted, and the message carries the
    /// listing's errno rather than `ENOTEMPTY` (src/remove.c:421-429).
    #[test]
    fn an_unreadable_directory_names_the_listing_error() {
        let d = dir("dnr");
        let nx = d.join("nx");
        std::fs::create_dir_all(nx.join("x")).expect("nx/x");
        std::fs::set_permissions(&nx, PermissionsExt::from_mode(0o300)).expect("chmod");
        let name = s(&nx);
        for flags in [&["-r"][..], &["-d"][..]] {
            let mut args: Vec<&OsStr> = flags.iter().map(OsStr::new).collect();
            args.push(OsStr::new(&name[..]));
            let (c, _, e) = in_dir(&args, &d);
            assert_eq!(c, 1, "{flags:?}");
            assert_eq!(
                e,
                format!("rm: cannot remove '{name}': Permission denied\n"),
                "{flags:?}"
            );
        }
        std::fs::set_permissions(&nx, PermissionsExt::from_mode(0o700)).expect("chmod back");
    }

    /// `-d` alone: an empty directory goes, a non-empty one is `ENOTEMPTY`, a file is
    /// still just a file; `-rd` is the whole tree.
    #[test]
    fn dir_removes_only_empty_directories() {
        let d = dir("d-flag");
        let e = d.join("e");
        let ne = d.join("ne");
        std::fs::create_dir(&e).expect("e");
        std::fs::create_dir_all(ne.join("x")).expect("ne/x");
        let f = d.join("f");
        std::fs::write(&f, b"1").expect("write");
        let (c, o, e2) = in_dir(
            &[OsStr::new("-v"), OsStr::new("-d"), OsStr::new(&s(&e)[..])],
            &d,
        );
        assert_eq!(c, 0, "{e2}");
        assert_eq!(o, format!("removed directory '{}'\n", e.display()));
        let (c, _, e2) = in_dir(&[OsStr::new("-d"), OsStr::new(&s(&ne)[..])], &d);
        assert_eq!(c, 1);
        assert_eq!(
            e2,
            format!(
                "rm: cannot remove '{}': Directory not empty\n",
                ne.display()
            )
        );
        let (c, _, e2) = in_dir(&[OsStr::new("-d"), OsStr::new(&s(&f)[..])], &d);
        assert_eq!(c, 0, "{e2}");
        let (c, _, e2) = in_dir(&[OsStr::new("-rd"), OsStr::new(&s(&ne)[..])], &d);
        assert_eq!(c, 0, "{e2}");
        assert!(!ne.exists());
    }

    /// Without `-r` or `-d`, a directory is `EISDIR` — and `-f` does not change that.
    #[test]
    fn a_directory_without_r_is_eisdir() {
        let d = dir("eisdir");
        let e = d.join("e");
        std::fs::create_dir(&e).expect("mkdir");
        let ep = s(&e);
        for flags in [&[ep.as_str()][..], &["-f", &ep[..]], &["-v", &ep[..]]] {
            let args: Vec<&OsStr> = flags.iter().map(OsStr::new).collect();
            let (c, _, e2) = in_dir(&args, &d);
            assert_eq!(c, 1, "{flags:?}");
            assert_eq!(
                e2,
                format!("rm: cannot remove '{}': Is a directory\n", e.display()),
                "{flags:?}"
            );
        }
        // the trailing slash stays in the message (measured: `rm d/`)
        let e2 = d.join("e2");
        std::fs::create_dir(&e2).expect("mkdir");
        let given = format!("{}/", e2.display());
        let (_, _, e3) = in_dir(&[OsStr::new(&given[..])], &d);
        assert_eq!(e3, format!("rm: cannot remove '{given}': Is a directory\n"));
        // `/` with `-d` is `ENOTEMPTY`, not the `/` warning (measured)
        let (_, _, e4) = in_dir(&[OsStr::new("-d"), OsStr::new("/")], &d);
        assert_eq!(e4, "rm: cannot remove '/': Directory not empty\n");
    }

    /// A symbolic link is unlinked as itself and never entered (FTS_PHYSICAL), and `-v`
    /// calls it `removed`, not `removed directory`.
    #[test]
    fn a_symlink_is_unlinked_not_entered() {
        let d = dir("symlink");
        let t = d.join("t");
        std::fs::create_dir(&t).expect("t");
        std::fs::write(t.join("f"), b"1").expect("write");
        let l = d.join("l");
        symlink(&t, &l).expect("symlink");
        let (c, o, e) = in_dir(&[OsStr::new("-v"), OsStr::new(&s(&l)[..])], &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!(o, format!("removed '{}'\n", l.display()));
        assert!(t.is_dir(), "the target is untouched");
        // `-r` does not follow it either, so a link to a parent cannot loop for ever.
        let l2 = d.join("l2");
        symlink(&t, &l2).expect("symlink");
        let (c, _, e) = in_dir(&[OsStr::new("-rv"), OsStr::new(&s(&l2)[..])], &d);
        assert_eq!(c, 0, "{e}");
        assert!(t.is_dir());
        // a trailing slash does follow it, and then the unlink of the link itself is
        // `ENOTDIR` (measured: `rm -rv lndir/`)
        let l3 = d.join("l3");
        symlink(&t, &l3).expect("symlink");
        let given = format!("{l3}/", l3 = l3.display());
        let (c, _, e) = in_dir(&[OsStr::new("-r"), OsStr::new(&given[..])], &d);
        assert_eq!(c, 1);
        assert_eq!(e, format!("rm: cannot remove '{given}': Not a directory\n"));
        assert!(t.is_dir());
    }

    /// A dangling symbolic link is removed like any other name.
    #[test]
    fn a_dangling_link_is_removed() {
        let d = dir("dangling");
        let dang = d.join("dang");
        symlink("nowhere", &dang).expect("symlink");
        let (c, _, e) = in_dir(&[OsStr::new(&s(&dang)[..])], &d);
        assert_eq!(c, 0, "{e}");
        assert!(!dang.exists());
    }

    /// `rm ""` reaches `unlink("")`, which is `ENOENT`, and the empty name is quoted
    /// (measured); `-f` makes it nothing at all.
    #[test]
    fn an_empty_operand_is_enoent_and_quoted() {
        let d = dir("empty-operand");
        let (c, _, e) = in_dir(&[OsStr::new("")], &d);
        assert_eq!(c, 1);
        assert_eq!(e, "rm: cannot remove '': No such file or directory\n");
        let (c, _, e) = in_dir(&[OsStr::new("-f"), OsStr::new("")], &d);
        assert_eq!(c, 0, "{e}");
    }

    /// `rm -` is a file called `-`, not the stage input (spec card §5 notes).
    #[test]
    fn a_dash_operand_is_a_file() {
        let d = dir("dash");
        std::fs::write(d.join("-"), b"1").expect("write");
        let (c, _, e) = in_dir(&[OsStr::new("-")], &d);
        assert_eq!(c, 0, "{e}");
        assert!(!d.join("-").exists());
        let (c, _, e) = in_dir(&[OsStr::new("-")], &d);
        assert_eq!(c, 1);
        assert_eq!(e, "rm: cannot remove '-': No such file or directory\n");
    }

    /// GNU's quoting of unusual names in the `-v` line: `quoteaf` is shell-escape-always,
    /// so a plain name is still quoted, `"…"` when it holds a `'`, `$'…'` for control
    /// bytes, and an invalid UTF-8 byte appears as its octal escape.
    #[test]
    fn unusual_names_are_quoted_as_gnus() {
        let d = dir("quoting");
        for (name, want) in [
            ("a b", "removed 'P/a b'"),
            ("we'ird", "removed \"P/we'ird\""),
            ("nl\nname", "removed 'P/nl'$'\\n''name'"),
            ("$tab", "removed 'P/$tab'"),
        ] {
            let p = d.join(name);
            std::fs::write(&p, b"1").expect("write");
            let raw = p.as_os_str().to_os_string();
            let (c, o, e) = in_dir(&[OsStr::new("-v"), OsStr::new(&raw)], &d);
            assert_eq!(c, 0, "{name:?}: {e}");
            let want = want.replace('P', &d.display().to_string());
            assert_eq!(o, format!("{want}\n"), "{name:?}");
            assert!(!p.exists());
        }
    }

    /// A name that is not valid UTF-8 is removed, and its `-v` line carries the bytes in
    /// GNU's octal-escape form (measured: `removed 'bad'$'\377''name'`).
    #[test]
    fn a_non_utf8_name_is_removed() {
        use gvnix_applet_api::prelude::bstr::ByteSlice;
        let d = dir("nonutf8");
        let raw: OsString = b"bad\xffname".to_os_str().expect("os name").to_os_string();
        let p = d.join(&raw);
        std::fs::write(&p, b"1").expect("write");
        // the argument is the name as it was given, relative to the stage's cwd, and its
        // invalid byte is quoted the way GNU quotes it (`'bad'$'\377''name'`)
        let want = format!(
            "removed {}\n",
            quote_name(raw.as_os_str(), QuoteStyle::ShellEscapeAlways)
        );
        let (c, o, e) = in_dir(&[OsStr::new("-v"), OsStr::new(&raw)], &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!(String::from_utf8_lossy(&o.into_bytes()), want, "{want:?}");
        assert!(!p.exists());
    }

    /// `-f` over several names: what can be removed is removed, and the status stays 0.
    #[test]
    fn force_over_several_names_reports_nothing() {
        let d = dir("force");
        for n in ["a", "b"] {
            std::fs::write(d.join(n), b"1").expect("write");
        }
        let (c, _, e) = in_dir(
            &[
                OsStr::new("-f"),
                OsStr::new(&s(&d.join("a"))[..]),
                OsStr::new(&s(&d.join("nope"))[..]),
                OsStr::new(&s(&d.join("b"))[..]),
            ],
            &d,
        );
        assert_eq!(c, 0, "{e}");
        assert!(!d.join("a").exists() && !d.join("b").exists());
        assert_eq!(e, "");
    }

    /// `-r` of a name that is a file is a plain removal: no descent, and the `removed`
    /// form of the line (upstream's `remove_dir_recursive` base case).
    #[test]
    fn recursive_of_a_file_is_a_plain_removal() {
        let d = dir("rfile");
        let f = d.join("f");
        std::fs::write(&f, b"1").expect("write");
        let (c, o, e) = in_dir(
            &[OsStr::new("-r"), OsStr::new("-v"), OsStr::new(&s(&f)[..])],
            &d,
        );
        assert_eq!(c, 0, "{e}");
        assert_eq!(o, format!("removed '{}'\n", f.display()));
    }

    /// `--one-file-system` with everything on one device walks to the end; the other
    /// half — a directory on a second device — is the golden case `rm-one-file-system`,
    /// which needs a mount the harness can make and a test process cannot.
    #[test]
    fn one_file_system_keeps_to_the_arguments_device() {
        let d = dir("xdev");
        let t = d.join("t");
        std::fs::create_dir_all(t.join("e")).expect("tree");
        std::fs::write(t.join("f"), b"1").expect("write");
        let (c, _, e) = in_dir(
            &[
                OsStr::new("-r"),
                OsStr::new("--one-file-system"),
                OsStr::new(&s(&t)[..]),
            ],
            &d,
        );
        assert_eq!(c, 0, "{e}");
        assert!(!t.exists(), "one device is walked to the end");
    }

    /// Spec card §7 pitfall 5: the walk asks about every path it reaches, an operand or a
    /// directory entry under one, and a refusal ends the stage with the auth code instead
    /// of being reported as a file-system error (04 §4).
    #[test]
    fn a_policy_that_denies_paths_stops_the_walk() {
        let d = dir("auth");
        let t = d.join("t");
        std::fs::create_dir_all(t.join("e")).expect("tree");
        // The check the walk makes for each sub-path, asked directly: a name that is not
        // an operand of any action still goes through `authorize_path`.
        let mut ctx = ctx_at(&d).with_authz(Arc::new(Authz::deny_all()));
        let e = ctx
            .authorize_path(&t.join("e"), ActionClass::Delete)
            .expect_err("the sub-path is denied");
        assert!(matches!(e, RunError::Denied(_)), "{e}");
        assert!(
            ctx.fs().remove_dir(&t.join("e")).is_err(),
            "and AuthFs asks too, so nothing is removed without an answer"
        );
        // The walk itself, with every path denied: the refusal ends it, with 126, and
        // nothing under the operand is removed.
        let (c, _, eb) = run_with(&[OsStr::new("-r"), OsStr::new("t")], &mut ctx);
        let e = String::from_utf8_lossy(&eb).into_owned();
        assert_eq!(c, 126, "{e}");
        assert!(e.contains("denied by policy"), "{e}");
        assert!(t.join("e").is_dir(), "a denied walk removes nothing");
    }

    /// A chain 1 500 levels deep — the deepest one a path can name, since `PATH_MAX`
    /// is 4096 and every level adds two characters. An implementation that follows a
    /// tree with Rust recursion runs out of stack well before this (upstream's own
    /// `test_rm_recursive_very_deep_hierarchy` exists because it did at ~20 000);
    /// `walk_tree` keeps its own stack, as `fts` does. Deeper than a name can reach the
    /// walk still goes, because it no longer spells a path out per entry: the ported
    /// `test_rm_recursive_very_deep_hierarchy` takes 32 768 levels down.
    #[test]
    fn a_chain_deeper_than_a_stack_frame_still_comes_down() {
        let d = dir("deep");
        let mut p = d.join("deep");
        for _ in 0..1500 {
            p.push("a");
        }
        std::fs::create_dir_all(&p).expect("1500 levels");
        std::fs::write(p.join("leaf"), b"x").expect("leaf");
        let (c, _, e) = in_dir(&[OsStr::new("-r"), OsStr::new("deep")], &d);
        assert_eq!(c, 0, "{e}");
        assert!(!d.join("deep").exists(), "the whole chain is gone");
    }

    /// Spec card §7 pitfall 6, at the scale the review measured: `t/a` holds `N` files
    /// and `victim/` the same names; while `rm -rf t` runs, a second thread renames `t/a`
    /// aside and puts a symbolic link `t/a -> ../victim` in its place. A walk that names
    /// every entry by path goes through that link and empties the wrong tree — the
    /// review's `rm-review/race.sh` measured 12 623 of victim's 20 000 files taken, where
    /// GNU took none. A walk by handle stays in the directory it entered: `held/` is
    /// emptied and `victim/` is complete. Measured with the same race, the reference does
    /// exactly that and answers `cannot remove 't': Directory not empty` with status 1,
    /// because the link that stands where `t/a` was cannot be `rmdir`'d; so does this.
    ///
    /// Not a strict interleaving test — the swap can land outside the window, and then
    /// nothing is asked of it. Whether it landed used to be inferred from the exit code,
    /// which conflated two outcomes; it is now observed, not inferred: the link's own
    /// inode must be standing where `t/a` was, and a run in which the gap swallowed the
    /// operand is recorded as neither landed nor missed, with nothing asserted about it.
    /// The CI failure of 2026-12-10 (staging 2a9d284c, `left: 1455 / right: 0`) is now
    /// traced, and it was not the gap: in the gap the walk still drains `held` through its
    /// open descriptor, so the gap leaves `held` empty. `1455` left with no error about
    /// them is the directory-descriptor budget closing the walk's descriptor for `a`
    /// mid-walk under descriptor pressure, after which the walk reopened `a` by name from
    /// its parent — by then the link — and `openat(parent, "a", O_NOFOLLOW|O_DIRECTORY)`
    /// answered `ENOTDIR`, a name `-f` treats as proven missing, so it skipped the rest
    /// silently. GNU's `fts` keeps working on the directory it entered and never strands
    /// them (measured 25 of 25: `held` empty, status 1); this walk empties `held` the same
    /// way while it holds its descriptor (50 of 50 here), and `rm -rf t` owes nothing to
    /// `held` once `held` is no longer under `t`. The landed verdict is unchanged and
    /// still hard: `held` emptied, `victim` complete, status 1. `swap_race_is_decided`
    /// runs the same race repeatedly and fails when the verdict never comes, so a change
    /// that stops the swap from ever landing cannot pass vacuously either.
    #[test]
    fn a_directory_swapped_for_a_link_mid_walk_stays_in_the_tree() {
        let (landed, _missed, gap, c, held_left, victim_left) = swap_race_once(4000, 200);
        if gap {
            // The operand vanished under the walk: nothing is promised either way.
            return;
        }
        assert_eq!(
            victim_left,
            4000,
            "nothing of the link's target was taken{}",
            if landed {
                ""
            } else {
                " (the swap missed its window; the walk was never redirected)"
            }
        );
        if landed {
            assert_eq!(
                held_left, 0,
                "the directory the walk entered is the one it emptied ({} files left)",
                held_left
            );
            assert_eq!(
                c, 1,
                "as the reference: the link left in `t` is not removable"
            );
        }
    }

    /// The swap race once, with the outcome *observed*. Returns
    /// `(landed, missed, gap, exit_code, held_left, victim_left)`:
    ///
    /// - `landed`: the walk ran while `t/a` was the symlink — proved after the fact by
    ///   the link's own inode being where `t/a` is and not `victim`;
    /// - `missed`: the walk was over (or too far) before the swap could be placed —
    ///   `t` is gone, `t/a` was never replaced;
    /// - `gap`: neither — the rename of `t/a` was visible while the symlink was not yet
    ///   in place, and the walk took `t` down through the gap. Then `held` may still
    ///   hold its files and the exit code is the race's, not rm's promise; this case is
    ///   reported, never asserted about.
    ///
    /// The thread now reports the rename and the symlink separately, and names the file
    /// it put in place, so the test can tell a landed swap from a vanishing operand.
    fn swap_race_once(n: usize, poll_us: u64) -> (bool, bool, bool, u8, usize, usize) {
        // A scratch of its own per run: tests of this crate run in threads of one
        // process, and the shared `dir()` name would have the runs collide on it.
        static RUN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let d = dir(&format!(
            "swap-race-{}",
            RUN.fetch_add(1, Ordering::Relaxed)
        ));
        let a = d.join("t/a");
        let held = d.join("held");
        let victim = d.join("victim");
        std::fs::create_dir_all(&a).expect("t/a");
        std::fs::create_dir(&victim).expect("victim");
        for i in 0..n {
            std::fs::write(a.join(format!("f{i:05}")), b"x").expect("file");
            std::fs::write(victim.join(format!("f{i:05}")), b"x").expect("file");
        }
        // What the swap thread did, and the inode of the link it made: the test reads
        // these after the walk, so the verdict is about what the file system holds.
        let renamed = Arc::new(AtomicBool::new(false));
        let linked = Arc::new(AtomicBool::new(false));
        let link_ino = Arc::new(Mutex::new(None::<u64>));
        let (a2, held2, victim2) = (a.clone(), held.clone(), victim.clone());
        let (r2, l2, i2) = (renamed.clone(), linked.clone(), link_ino.clone());
        let swap = std::thread::spawn(move || {
            loop {
                let left = std::fs::read_dir(&a2).map(|r| r.count()).unwrap_or(0);
                if left == 0 {
                    return; // the walk finished before the swap could be placed
                }
                if left <= n * 3 / 4 {
                    if std::fs::rename(&a2, &held2).is_ok() {
                        r2.store(true, Ordering::Relaxed);
                        if symlink(&victim2, &a2).is_ok() {
                            if let Ok(m) = std::fs::symlink_metadata(&a2) {
                                use std::os::unix::fs::MetadataExt;
                                *i2.lock().expect("not poisoned") = Some(m.ino());
                            }
                            l2.store(true, Ordering::Relaxed);
                        }
                    }
                    return;
                }
                std::thread::sleep(std::time::Duration::from_micros(poll_us));
            }
        });
        let (c, _, _) = in_dir(&[OsStr::new("-rf"), OsStr::new("t")], &d);
        swap.join().expect("the swap thread");
        let renamed = renamed.load(Ordering::Relaxed);
        let linked = linked.load(Ordering::Relaxed);
        // The verdict: the link is standing where `t/a` was, checked by its own inode.
        let want_ino = *link_ino.lock().expect("not poisoned");
        let landed = linked
            && want_ino.is_some()
            && std::fs::symlink_metadata(d.join("t/a"))
                .ok()
                .is_some_and(|m| m.ino() == want_ino.unwrap());
        let gap = renamed && !landed;
        let missed = !renamed && !d.join("t/a").exists() && d.join("t").exists();
        (
            landed,
            missed,
            gap,
            c,
            std::fs::read_dir(&held).map(|r| r.count()).unwrap_or(0),
            std::fs::read_dir(&victim).map(|r| r.count()).unwrap_or(0),
        )
    }

    /// The same race, twenty times: a run counts as decided when the swap verifiably
    /// landed or verifiably missed. The point is that the verdict comes — a walk (or a
    /// test) that stops redirecting the swap would pass `a_directory_swapped…` above on
    /// every `gap` or `missed` run, and this one fails instead. A `gap` run does not count
    /// against the test: it is a name vanishing under a running `rm -rf`, a race the
    /// reference also loses (measured: GNU exits 0 with `held` still holding its files).
    #[test]
    fn swap_race_is_decided() {
        let mut landed = 0;
        let mut missed = 0;
        let mut gap = 0;
        for _ in 0..20 {
            let (l, m, g, ..) = swap_race_once(500, 100);
            match (l, m, g) {
                (true, ..) => landed += 1,
                (.., true) => missed += 1,
                _ => gap += 1,
            }
        }
        assert!(
            landed + missed >= 10,
            "the race must be decided most of the time: {landed} landed, {missed} missed, \
             {gap} gap runs (name vanished mid-walk)"
        );
        if landed == 0 {
            panic!(
                "the swap never landed in 20 runs ({missed} missed, {gap} gap): the race no \
                 longer tests anything"
            );
        }
    }

    /// `joined` is fts' spelling: a parent's trailing separator is not doubled.
    #[test]
    fn child_paths_are_spelled_like_ftss() {
        assert_eq!(
            joined(Path::new("d"), OsStr::new("f")),
            PathBuf::from("d/f")
        );
        assert_eq!(
            joined(Path::new("d/"), OsStr::new("f")),
            PathBuf::from("d/f"),
            "`rm -rv d/` reports d/f, never d//f (measured)"
        );
        assert_eq!(
            joined(Path::new("//"), OsStr::new("f")),
            PathBuf::from("//f")
        );
        assert_eq!(joined(Path::new(""), OsStr::new("f")), PathBuf::from("f"));
    }

    /// `nonexistent_file_errno` is GNU's list and only that list (src/remove.c:329-354).
    #[test]
    fn which_errnos_prove_a_name_is_missing() {
        for c in [ENOENT, ENOTDIR, EINVAL, EILSEQ] {
            assert!(nonexistent_file_errno(&errno(c)), "{c}");
        }
        // EACCES (13), ELOOP (26), ENAMETOOLONG (36), EISDIR, ENOTEMPTY, EEXIST: not.
        for c in [13, 26, 36, EISDIR, ENOTEMPTY, EEXIST] {
            assert!(!nonexistent_file_errno(&errno(c)), "{c}");
        }
    }

    /// `--no-preserve-root` is the Admin action on `/`; the refusal of `rm -r /` is the
    /// golden case `rm-root` and the unit test above.
    #[test]
    fn no_preserve_root_asks_about_the_root() {
        let a = crate::args::p(&["--no-preserve-root", "/"]);
        assert!(!a.preserve_root);
        let acts = crate::Rm::actions(&a, &PlanCtx::default());
        assert_eq!(acts[1].name, "rm.delete_root");
    }

    // ---- the prompts (card §2, §7 pitfall 7) -------------------------------------------
    //
    // The texts and their order are the reference's: every one of them is recorded from
    // it in the golden cases `rm-i-yes`, `rm-i-no`, `rm-I-many`, `rm-ri-descend`,
    // `rm-i-write-protected`, `rm-id-inaccessible`, `rm-i-descend-write-protected` and
    // pinned again here, in-process, so a change to the walk cannot silently change a
    // question. `src/remove.c:188-324` is the code being followed.

    /// `-i`: the question goes to stderr with no newline, and only a yes removes. A "no"
    /// is not an error (src/remove.h:92-99, src/rm.c:368): the status stays 0. EOF is a
    /// "no" (`lib/yesno.c:41-42`), and `Yesh` is a yes (the first letter, line 57).
    #[test]
    fn a_prompt_asks_on_stderr_and_the_answer_decides() {
        let d = dir("prompt-i");
        let f = d.join("f");
        std::fs::write(&f, b"x").expect("write");
        let name = s(&f);
        let args = [OsStr::new("-i"), OsStr::new(&name[..])];

        let (c, o, e) = in_dir_answering(&args, b"y\n", &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!(
            o, "",
            "the prompt is not a row: it is a question, not a removal"
        );
        assert_eq!(e, format!("rm: remove regular file '{name}'? "));
        assert!(!f.exists(), "yes removes");

        std::fs::write(&f, b"x").expect("write again");
        let (c, _, e) = in_dir_answering(&args, b"n\n", &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!(e, format!("rm: remove regular file '{name}'? "));
        assert!(f.exists(), "no leaves it");

        std::fs::write(&f, b"x").expect("write again");
        let (c, _, e) = in_dir_answering(&args, b"", &d);
        assert_eq!(c, 0, "{e}");
        assert!(f.exists(), "EOF means no, as yesno() does");

        let (c, _, _) = in_dir_answering(&args, b"Yesh\n", &d);
        assert_eq!(c, 0, "{c}");
        assert!(
            !f.exists(),
            "one letter decides, and the rest of the line is dropped"
        );
    }

    /// Without `-i`/`-I`, only a *terminal* stdin makes rm ask about a write-protected
    /// file (src/remove.c:212-221), and `-f` silences that again. Measured with a real
    /// pty (`script -qec "/usr/bin/rm ro" /dev/null`): `remove write-protected regular
    /// file 'ro'? `. The non-terminal half is the ported `test_prompts_no_tty`.
    #[test]
    fn a_write_protected_file_is_asked_about_only_on_a_terminal() {
        let d = dir("prompt-tty");
        let ro = d.join("ro");
        let write_ro = || {
            let _ = std::fs::set_permissions(&ro, PermissionsExt::from_mode(0o644));
            std::fs::write(&ro, b"r").expect("write");
            std::fs::set_permissions(&ro, PermissionsExt::from_mode(0o444)).expect("chmod");
        };
        let args = [OsStr::new("ro")];

        // A pipe: nothing is asked, and the file goes.
        write_ro();
        let (c, o, e) = in_dir_answering(&args, b"y\n", &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!((o.as_str(), e.as_str()), ("", ""), "no question, no answer");
        assert!(!ro.exists());

        // A terminal: the question, and the answer comes from the stage's stdin.
        write_ro();
        let (c, o, e) = in_dir_tty(&args, b"y\n", &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!(o, "");
        assert_eq!(e, "rm: remove write-protected regular file 'ro'? ");
        assert!(!ro.exists(), "yes");

        write_ro();
        let (c, _, e) = in_dir_tty(&args, b"n\n", &d);
        assert_eq!(c, 0, "{e}");
        assert!(ro.exists(), "no");

        // `-f` sets `interactive = RMI_NEVER` (src/rm.c:236), so even a terminal is
        // silent — and the write-protected test is not even made.
        write_ro();
        let (c, _, e) = in_dir_tty(&[OsStr::new("-f"), OsStr::new("ro")], b"", &d);
        assert_eq!(c, 0, "{e}");
        assert!(!ro.exists());

        // A symbolic link is never write-protected (src/remove.c:104-105): the ported
        // `test_symlink_to_readonly_no_prompt` expects no question for a link to a
        // read-only file, on a terminal or anywhere else.
        let target = d.join("t");
        let link = d.join("l");
        std::fs::write(&target, b"x").expect("write");
        std::fs::set_permissions(&target, PermissionsExt::from_mode(0o444)).expect("chmod");
        // (the target's own bit is what the test sets; a link to it must not be asked
        // about, whatever that bit is)
        symlink(&target, &link).expect("symlink");
        let (c, _, e) = in_dir_tty(&[OsStr::new("l")], b"", &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!(
            e, "",
            "the link's own permissions are the only ones that could matter"
        );
        assert!(!link.exists() && target.exists());
    }

    /// `-I` and `--interactive=once` ask one question for the whole command line, and
    /// only when there are more than three names or `-r` is set (src/rm.c:351-364). A
    /// "no" ends the command with status 0 and touches nothing.
    #[test]
    fn once_asks_one_question_for_the_whole_command_line() {
        let d = dir("prompt-once");
        for n in ["a", "b", "c", "d"] {
            std::fs::write(d.join(n), b"1").expect("write");
        }
        let names: Vec<OsString> = ["a", "b", "c", "d"]
            .iter()
            .map(|n| OsString::from(*n))
            .collect();
        let mut args: Vec<&OsStr> = vec![OsStr::new("-I")];
        args.extend(names.iter().map(OsStr::new));
        let (c, _, e) = in_dir_answering(&args, b"n\ny\ny\ny\ny\n", &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!(e, "rm: remove 4 arguments? ", "one question, not four");
        assert!(
            ["a", "b", "c", "d"].iter().all(|n| d.join(n).exists()),
            "a no touches nothing"
        );

        let (c, _, e) = in_dir_answering(&args, b"y\n", &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!(e, "rm: remove 4 arguments? ");
        assert!(["a", "b", "c", "d"].iter().all(|n| !d.join(n).exists()));

        // Three names: no question at all (src/rm.c:351 tests `3 < n_files`).
        for n in ["a", "b", "c"] {
            std::fs::write(d.join(n), b"1").expect("write");
        }
        let mut three: Vec<&OsStr> = vec![OsStr::new("-I")];
        three.extend(["a", "b", "c"].iter().map(|n| OsStr::new(*n)));
        let (c, _, e) = in_dir_answering(&three, b"", &d);
        assert_eq!(c, 0, "{e}");
        assert_eq!(e, "");
        assert!(["a", "b", "c"].iter().all(|n| !d.join(n).exists()));

        // With `-r` the question comes whatever the number of names, and says so
        // (`remove 1 argument recursively? `, measured and upstream's
        // test_interactive_once_recursive_prompt).
        std::fs::create_dir(d.join("t")).expect("t");
        let (c, _, e) = in_dir_answering(
            &[OsStr::new("-I"), OsStr::new("-r"), OsStr::new("t")],
            b"y\n",
            &d,
        );
        assert_eq!(c, 0, "{e}");
        assert_eq!(e, "rm: remove 1 argument recursively? ");
        assert!(!d.join("t").exists());
    }

    /// The order of the questions in a recursive `-i` run is the order of the walk:
    /// descend into the directory, then its entries, then the directory itself
    /// (src/remove.c:526 and :571). An empty directory is asked about once: the descent
    /// question for it is already a "remove" question, and a yes removes it there
    /// (lines 529-536) — the reference's behaviour, recorded in golden `rm-ri-descend`.
    #[test]
    fn the_questions_of_a_recursive_run_come_in_walk_order() {
        let d = dir("prompt-tree");
        let t = d.join("t");
        std::fs::create_dir_all(t.join("e")).expect("tree");
        std::fs::create_dir(t.join("ed")).expect("empty dir");
        std::fs::write(t.join("f"), b"1").expect("write");
        std::fs::write(t.join("e/g"), b"2").expect("write");
        let q = |n: &str| format!("rm: {n}");
        // siblings in `readdir` order (a per-file-system hash on ext4): from the directory
        let mut want = vec![q("descend into directory 't'? ")];
        for n in readdir_names(&t) {
            match n.as_str() {
                "f" => want.push(q("remove regular file 't/f'? ")),
                "e" => {
                    want.push(q("descend into directory 't/e'? "));
                    want.push(q("remove regular file 't/e/g'? "));
                    want.push(q("remove directory 't/e'? "));
                }
                "ed" => want.push(q("remove directory 't/ed'? ")),
                other => panic!("{other}"),
            }
        }
        want.push(q("remove directory 't'? "));
        let (c, o, e) = in_dir_answering(
            &[OsStr::new("-ri"), OsStr::new("t")],
            b"y\ny\ny\ny\ny\ny\ny\n",
            &d,
        );
        assert_eq!(c, 0, "{e}");
        assert_eq!(o, "");
        assert_eq!(
            e,
            want.join(""),
            "one question per node, in the walk's order"
        );
        assert!(!t.exists(), "every answer was yes");
    }

    /// A declined entry does not stop the walk, and the ancestors of a *failed* removal
    /// are not asked about at all (`ent->fts_number`, src/remove.c:206-207).
    #[test]
    fn a_declined_removal_leaves_its_parent_to_be_asked_about() {
        let d = dir("prompt-decline");
        let t = d.join("t");
        std::fs::create_dir(&t).expect("t");
        std::fs::write(t.join("f"), b"1").expect("write");
        // `n` for the file, `y` for the directory: the rmdir cannot succeed, and that is
        // the one error the reference reports (measured: `cannot remove 't': Directory
        // not empty`, status 1).
        let (c, _, e) = in_dir_answering(&[OsStr::new("-ri"), OsStr::new("t")], b"y\nn\ny\n", &d);
        assert_eq!(c, 1);
        assert_eq!(
            e,
            "rm: descend into directory 't'? rm: remove regular file 't/f'? \
             rm: remove directory 't'? rm: cannot remove 't': Directory not empty\n"
        );
        assert!(t.is_dir() && t.join("f").exists());
    }

    /// `-f` after `-i` un-asks; `-i` after `-f` asks (src/rm.c:235-251, measured, and
    /// upstream's `test_force_prompts_order`). `--interactive=never` asks nothing and does
    /// not ignore a missing name that `-i` had already un-ignored (lines 268-271).
    #[test]
    fn the_last_of_the_prompting_options_decides() {
        let d = dir("prompt-order");
        std::fs::write(d.join("f"), b"x").expect("write");
        let (c, o, e) = in_dir_answering(
            &[OsStr::new("-i"), OsStr::new("-f"), OsStr::new("f")],
            b"",
            &d,
        );
        assert_eq!(c, 0, "{e}");
        assert_eq!(
            (o.as_str(), e.as_str()),
            ("", ""),
            "-f came last: nothing is asked"
        );
        assert!(!d.join("f").exists());

        std::fs::write(d.join("f"), b"x").expect("write again");
        let (c, _, e) = in_dir_answering(
            &[OsStr::new("-f"), OsStr::new("-i"), OsStr::new("f")],
            b"y\n",
            &d,
        );
        assert_eq!(c, 0, "{e}");
        assert_eq!(e, "rm: remove regular file 'f'? ", "-i came last: it asks");
        assert!(!d.join("f").exists());

        let (c, _, e) = in_dir_answering(
            &[
                OsStr::new("--interactive=never"),
                OsStr::new("-v"),
                OsStr::new("f"),
            ],
            b"",
            &d,
        );
        assert_eq!(c, 1, "{e}");
        assert_eq!(
            e, "rm: cannot remove 'f': No such file or directory\n",
            "--interactive=never asks nothing, and it is not `-f`"
        );
    }
}
