//! The move itself: GNU's `do_move` (`src/mv.c:167-241`) over the operand layout its
//! `main` computes (`mv.c:443-553`), with the copy machinery of `src/copy.c` reduced to
//! what `mv` needs: move mode, no backups, no SELinux, `DEREF_NEVER`.
//!
//! Every diagnostic carries the errno of the failed call (`ErrRecordExt::io`, 04 §8), and
//! every file-system call goes through `ctx.fs()`, so the run's policy is honoured for the
//! paths a recursive copy reaches as well as for the operands.

use gvnix_applet_api::WriteHandle;
use gvnix_applet_api::fs::{At, Pinned};
use gvnix_applet_api::prelude::*;
use std::collections::{HashMap, HashSet};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use crate::args::{Interactive, MvArgs};
use crate::schema::{MV, OP_COPY_REMOVE, OP_RENAME};

// errno numbers as the pinned reference has them (asm-generic/errno.h on Linux), so that
// `error_text` prints the system's message and `.io(&e)` carries the name — as in
// applets/mkdir/src/run.rs:31-36.
const EPERM: i32 = 1;
const ENOENT: i32 = 2;
const EINVAL: i32 = 22;
const EEXIST: i32 = 17;
const EXDEV: i32 = 18;
const ENODATA: i32 = 61;
const ENOTSUP: i32 = 95;
const ENOTDIR: i32 = 20;
const EISDIR: i32 = 21;
const ENOSPC: i32 = 28;
const ETXTBSY: i32 = 26;
const EMLINK: i32 = 31;
const ENOTEMPTY: i32 = 39;
const EDQUOT: i32 = 122;

/// `CHMOD_MODE_BITS` (lib/stat-macros.h:19): every bit `chmod` may change.
const CHMOD_MODE_BITS: u32 = 0o7777;
/// `S_IRWXUGO`: the permission bits, never the special ones. `copy_reg` is called with
/// `dst_mode_bits & S_IRWXUGO` (src/copy.c:3106-3108).
const S_IRWXUGO: u32 = 0o777;
/// `S_IRWXG | S_IRWXO`: what `copy_internal` omits at creation while the ownership of
/// the new file is not yet the source's (`src/copy.c:2899-2904`, `preserve_ownership`
/// of `mv.c:134`).
const OMIT_FOR_OWNER: u32 = 0o077;
/// `S_ISUID | S_ISGID | S_ISVTX`: the bits that go away from the mode of a copy whose
/// owner could not be set (`src/copy.c:1654-1656` for a file, `:3273-3275` for a
/// directory — "chown turns off set[ug]id bits for non-root, so do the chmod last",
/// `src/copy.c:3244-3246`).
const SPECIAL_BITS: u32 = 0o7000;
/// `S_IRWXU`: what a copied directory must keep for its own contents to be creatable in
/// it (`src/copy.c:2952-2974`).
const S_IRWXU: u32 = 0o700;

/// Which of the reference's two `chown` sites a caller of [`Mover::set_owner`] stands
/// for, and with it how a refused chown names the file. `SetOwner` is `set_owner`'s
/// own block (src/copy.c:957-963), which is what a file's owner (copy.c:1645-1658,
/// through the open handle) and a directory's (copy.c:3264-3277, by path) both reach,
/// and it prints `quoteaf (dst_name)`. `SymbolicLink` is the symbolic-link block's
/// inline `lchownat` (src/copy.c:3179-3189), which passes `dst_name` to `error`
/// **unquoted** — measured in the reference container as root without `CAP_CHOWN`,
/// where the three kinds print `'/x/f'`, `'/x/dir'` and `/x/l` (review round 3,
/// item 4; the unquoted form is the one the round-1 review accepted, which was
/// the reviewer's mistake).
enum ChownSite {
    SetOwner,
    SymbolicLink,
}

pub fn run(a: &MvArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let mut m = Mover::new(a, ctx, io);
    m.run()
}

/// What one move did — GNU's `copy()` return value plus its `rename_succeeded`
/// out-parameter, which tells `do_move` whether the source still has to be removed.
struct Done {
    ok: bool,
    /// The source *is* the destination now (`copy.c:2237`, `2373`, `2427`, `2776`).
    renamed: bool,
}

struct Mover<'a> {
    a: &'a MvArgs,
    ctx: &'a mut RunCtx,
    io: &'a mut StageIo,
    /// `x->dest_info` (`mv.c:532-533`, `copy.c:2025-2035`): the `(dev, ino)` of the
    /// destinations this run has created, so overwriting one of them again is refused
    /// rather than losing data. Only with a target directory and two or more sources.
    dest_info: Option<HashSet<(u64, u64)>>,
    /// `remember_copied`/`src_to_dest_lookup` (`copy.c:2101-2149`): the destination
    /// already written for a source inode, so hard links survive a copy across devices.
    /// …and which inode it was when made (`made`), so that a further hard link is given to
    /// that file and to nothing put at its name since.
    copied: HashMap<Inode, (Vec<u8>, Option<Inode>)>,
    /// The target directory the operands go into, entered once: every operand goes into this
    /// one, whatever has its name by then.
    target: Option<(PathBuf, DirHandle)>,
    /// The source directories whose contents were copied: the removal enters no other.
    copied_dirs: HashSet<Inode>,
    /// `chown_privileges` (`copy.c:3447`): `geteuid() == 0` on the systems we target.
    privileged: bool,
    /// The stage's output went away (`Flow::Stop`): stop working, as 04 §9 asks.
    stopped: bool,
    /// The directories whose contents are still being copied: GNU's recursion in
    /// `copy_dir` (`copy.c:822-880`) turned into an explicit stack, so the depth of a
    /// tree costs heap and not call stack (see `pump_dirs`).
    dirs: Vec<DirFrame>,
    /// The same for `rm` (`remove_tree`): directories whose contents are still being
    /// removed.
    rms: Vec<RmFrame>,
    /// The `(dev, ino)` the copy phase saw for the source of the move in progress,
    /// `None` when that source is not a directory. `remove_tree` compares the directory
    /// it opens there against it: between the copy and the removal another stage can
    /// replace the name with a *different* directory, and that one's files are not
    /// ours to delete (review round 1, FINDING 1).
    moved_src: Option<(u64, u64)>,
}

/// One directory of a copy, with the entries still to visit.
struct DirFrame {
    src: PathBuf,
    dst: PathBuf,
    sm: FileMeta,
    entries: Vec<OsString>,
    next: usize,
    last_file: bool,
    /// Both directories, open: every entry is reached through them ([`Mover::at`]), so a
    /// directory swapped for a link while the move runs redirects nothing. GNU goes by
    /// path and loses that race.
    from: DirHandle,
    into: DirHandle,
}

/// One directory of a removal; the directory itself is removed once its entries are
/// done, which is `rm`'s post-order (`src/remove.c`, linked into `mv` by
/// `src/local.mk:387`).
struct RmFrame {
    /// Where the directory is for the messages: the operand as typed plus the names
    /// under it, fts' `fts_path`. `DirHandle.path()` is the *canonical* location and
    /// is only what the policy is asked about, so every diagnostic and every `-v`
    /// line keeps spelling this the way the path-based version did.
    p: PathBuf,
    /// The directory itself, open (api-0.53). `None` only when it could not be
    /// opened, or was not the directory the parent described: `opendir` then holds
    /// that errno, as `fts_build` leaves the node `FTS_DNR` (`src/remove.c:545-575`
    /// still attempts the removal of such a directory, and `src/remove.c:420-431`
    /// prefers the listing's errno to the `rmdir` one when that says nothing).
    handle: Option<DirHandle>,
    entries: Vec<DirEntry>,
    next: usize,
    /// `mark_ancestor_dirs` (`src/remove.c:373-384`): something under this directory
    /// could not be removed, so the directory itself is *not* attempted — `prompt`
    /// declines it silently (`src/remove.c:206`) and nothing more is printed.
    marked: bool,
    /// The `opendir` errno of a directory whose contents could not be listed: when the
    /// `rmdir` that follows fails with a meaningless code, GNU reports that one instead
    /// (`src/remove.c:420-431`).
    opendir: Option<i32>,
    /// How this directory is removed once its entries are gone: as an entry of the
    /// frame at index `n`, by `unlinkat (n, name, AT_REMOVEDIR)` through that frame's
    /// handle, or for the source of the move itself, by path — as `rm` removes its
    /// top-level argument (`src/remove.c:391-403`).
    via: Option<(usize, OsString)>,
}

/// `(dev, inode)`.
type Inode = (u64, u64);

/// What gets an owner, a mode and times: always the thing that was made, held open or held by
/// [`Pinned`], and never whatever has its name by then.
#[derive(Clone, Copy)]
enum To<'x> {
    File(&'x WriteHandle),
    Dir(&'x DirHandle),
    Held(&'x Pinned),
    /// The unit tests' way to an entry that is missing or that they made themselves.
    #[cfg(test)]
    Name(At<'x>),
}

impl To<'_> {
    fn set_owner(self, uid: Option<u32>, gid: Option<u32>) -> io::Result<()> {
        match self {
            To::File(w) => w.set_owner(uid, gid),
            To::Dir(d) => d.set_owner(uid, gid),
            To::Held(p) => p.set_owner(uid, gid),
            #[cfg(test)]
            To::Name(a) => a.set_owner(uid, gid, false),
        }
    }

    fn set_mode(self, mode: u32) -> io::Result<()> {
        match self {
            To::File(w) => w.set_mode(mode),
            To::Dir(d) => d.set_mode(mode),
            To::Held(p) => p.set_mode(mode),
            #[cfg(test)]
            To::Name(a) => a.set_mode(mode),
        }
    }

    fn set_times(self, sm: &FileMeta) -> io::Result<()> {
        let (a, m) = (sm.atime.into(), sm.mtime.into());
        match self {
            To::File(w) => w.set_times_to(a, m),
            To::Dir(d) => d.set_times(a, m),
            To::Held(p) => p.set_times(a, m),
            #[cfg(test)]
            To::Name(e) => e.set_times(a, m, false),
        }
    }
}

impl<'a> Mover<'a> {
    fn new(a: &'a MvArgs, ctx: &'a mut RunCtx, io: &'a mut StageIo) -> Mover<'a> {
        let privileged = ctx.process_ids().is_ok_and(|ids| ids.euid == 0);
        Mover {
            a,
            ctx,
            io,
            dest_info: None,
            copied: HashMap::new(),
            target: None,
            copied_dirs: HashSet::new(),
            privileged,
            stopped: false,
            dirs: Vec::new(),
            rms: Vec::new(),
            moved_src: None,
        }
    }

    // ---- the operand layout: mv.c:443-553 -------------------------------------------

    fn run(&mut self) -> Result<Status, RunError> {
        let mut files: Vec<OsString> = self.a.operands.clone();
        let mut target: Option<OsString> = self.a.target_directory.clone();
        // `x.rename_errno`: `None` is GNU's `-1`, "not tried yet".
        let mut pre: Option<i32> = None;

        if self.a.no_target_directory {
            // `-T`: parse() has already refused `-t` with it and a third operand
            // (mv.c:445-453); DEST is just a file here.
        } else if let Some(t) = target.clone() {
            // mv.c:455-461: `-t DIR` needs DIR to be a directory; that is a `die()`.
            if let Err(e) = self.as_dir(&t) {
                self.err(
                    &path(&t),
                    &format!("target directory {}", q(t.as_os_str())),
                    &e,
                );
                return Ok(Status::code(1));
            }
        } else {
            let n = files.len();
            if n == 2 {
                // mv.c:464-467: with exactly two operands GNU attempts the rename *here*,
                // with the names as typed — before `--strip-trailing-slashes` is applied
                // (which is why `mv --strip-trailing-slashes l/ x` reports the errno of
                // `rename("l/", "x")` under the stripped names; measured).
                pre = Some(self.no_replace_rename(&path(&files[0]), &path(&op_name(&files[1]))));
            }
            if pre.unwrap_or(-1) != 0 {
                // mv.c:468-478: if the last operand is a directory, it is a target
                // directory after all, and the rename is retried against it.
                // One look at the last operand, not two: `mv.c:468` keeps the `stat`
                // it already did and switches on its answer, and a second `stat` can
                // answer differently — the same name is being changed by another stage
                // (measured in the forked fuzz run, where it turned an `else if` into a
                // panic on `unwrap_err` of an `Ok`).
                match self.as_dir(&files[n - 1]) {
                    Ok(()) => {
                        // mv.c:468-478: the last operand is a directory after all, and
                        // the rename is retried against it.
                        target = Some(files[n - 1].clone());
                        files.truncate(n - 1);
                        pre = None;
                    }
                    Err(e) => {
                        if 2 < n {
                            // mv.c:490-495: more than two operands and the last is not a
                            // directory — `error (EXIT_FAILURE, errno, "target %s", …)`.
                            self.err(
                                &path(&files[n - 1]),
                                &format!("target {}", q(files[n - 1].as_os_str())),
                                &e,
                            );
                            return Ok(Status::code(1));
                        }
                    }
                }
            }
        }

        // mv.c:505-507: `--strip-trailing-slashes` applies to the SOURCE operands only,
        // after the probe above and not to a target directory discovered by it.
        if self.a.strip_trailing_slashes {
            for f in files.iter_mut() {
                *f = os_from_bytes(&strip_trailing_slashes(f.as_encoded_bytes()));
            }
        }

        let mut ok = true;
        if let Some(t) = target {
            // mv.c:532-533: the destination table exists only with two or more sources.
            if 2 <= files.len() {
                self.dest_info = Some(HashSet::new());
            }
            for (i, src) in files.clone().iter().enumerate() {
                if self.ctx.cancelled() {
                    return Ok(Status::cancelled());
                }
                if self.stopped {
                    break;
                }
                let last = i + 1 == files.len();
                // mv.c:540-545: `DEST = DIR/<last component of SOURCE>`, the relative
                // name with its trailing slashes removed.
                // mv.c:540-544: the base is `last_component(SOURCE)` — with its trailing
                // slashes — and `strip_trailing_slashes (dest_relname)` then cuts them
                // *inside the concatenated string*, so the destination message name has
                // none either (measured: `mv -v l/ d2/` names 'd2/l').
                let base = last_component(src.as_encoded_bytes());
                let base = strip_trailing_slashes(&base);
                let (dst, _rel) = file_name_concat(&t, &base);
                ok &= self.do_move(src, &dst, last, None)?.ok;
            }
        } else if files.len() == 2 {
            // mv.c:550-552
            ok &= self.do_move(&files[0], &files[1], true, pre)?.ok;
        }
        // GNU: `main_exit (ok ? EXIT_SUCCESS : EXIT_FAILURE)` (mv.c:555). Every failure
        // also wrote an error record, which sets the status (04 §4); `set_failed` covers
        // the paths that decided without a message (a cancelled copy). What is not a
        // failure writes none: an attribute the copy could not put on the destination
        // is a line on the error port ([`Mover::warn`]) and the move keeps exit 0, as
        // `require_preserve = false` (`mv.c:143`) makes the reference do.
        if !ok && !self.stopped {
            self.io.set_failed(1);
        }
        Ok(self.io.status())
    }

    /// GNU's `do_move` (`mv.c:167-241`): the move, then remove the source unless the
    // source became the destination by `rename`.
    fn do_move(
        &mut self,
        src: &OsString,
        dst: &OsString,
        last_file: bool,
        pre: Option<i32>,
    ) -> Result<Done, RunError> {
        let sp = path(src);
        let dp = path(&op_name(dst));
        let dm = path(dst);
        // Stale from one operand to the next: the removal of this source must be
        // compared with what *this* copy saw, not with the previous operand's.
        self.moved_src = None;
        let d = self.copy_entry(&sp, &dp, &dm, pre, last_file, true)?;
        // A directory source is still open on the frame stack: finish the whole tree
        // first — every copy is announced before any removal (`mv.c:229-241`).
        let copied = self.pump_dirs()?;
        let mut ok = d.ok && copied;
        if ok && !d.renamed {
            // mv.c:229-241: `rm` over the source — recursive and removing empty
            // directories, as `rm_option_init` sets (`mv.c:87-113`), with `x->verbose`.
            // The identity of the source the copy walked goes with it (FINDING 1
            // of the review round 1): the removal may not descend into a different
            // directory that stands at that name now.
            ok &= self.remove_tree(&sp, self.moved_src)?.ok;
        }
        Ok(Done {
            ok,
            renamed: d.renamed,
        })
    }

    // ---- `copy_internal` for mv's configuration (src/copy.c:2196-3375) -------------

    /// `dst` is the name the syscalls use; `dst_name` is the name GNU's diagnostics use. They
    /// differ only for an empty DEST operand, which `copy.c:2217` turns into `.` for the
    /// calls while the messages keep the empty name.
    fn copy_entry(
        &mut self,
        src: &Path,
        dst: &Path,
        dst_name: &Path,
        pre: Option<i32>,
        last_file: bool,
        command_line_arg: bool,
    ) -> Result<Done, RunError> {
        // copy.c:2231-2238: try the rename first — a successful rename *is* the move, and
        // then the source is never even looked at.
        let mut rn = pre;
        if rn.is_none() {
            rn = Some(self.no_replace_rename(src, dst));
        }
        let mut renamed = rn == Some(0);

        // copy.c:2240-2263: the source is examined unless the answer is already "skip".
        let skip_without_stat =
            rn == Some(EEXIST) && matches!(self.a.interactive, Interactive::No | Interactive::Skip);
        let need_src = if rn == Some(0) {
            !last_file
        } else {
            rn != Some(EEXIST) || !skip_without_stat
        };
        let src_md = if need_src {
            let name = if rn == Some(0) { dst } else { src };
            match self.lstat(name) {
                Ok(m) => m,
                Err(e) => {
                    self.err(name, &format!("cannot stat {}", q(name.as_os_str())), &e);
                    return Ok(no());
                }
            }
        } else {
            // GNU leaves `src_sb` uninitialised on this path (`copy.c:2261-2266`); the
            // result is "do not replace", which needs no answer about the source.
            FileMeta::default()
        };

        // copy.c:2294-2338: look at the destination — always with `lstat`, since mv never
        // dereferences (`x->dereference = DEREF_NEVER`, `mv.c:126`).
        let mut dst_md: Option<FileMeta> = None;
        if !renamed && !skip_without_stat {
            match self.lstat(dst) {
                Ok(m) => {
                    dst_md = Some(m);
                    rn = Some(EEXIST);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    self.err(
                        dst_name,
                        &format!("cannot stat {}", q(dst_name.as_os_str())),
                        &e,
                    );
                    return Ok(no());
                }
            }
        }

        // copy.c:2340-2521: there is an existing destination.
        if rn == Some(EEXIST) {
            // The destination's metadata was taken above unless this is the `-n` /
            // `--update=none` short cut, which decides without looking (copy.c:2296-2300).
            let dm = match dst_md {
                Some(m) => m,
                None => {
                    // `-n` or `--update=none`: GNU answers from `abandon_move` without
                    // looking at the destination at all (copy.c:2296-2300, 2407-2419).
                    // `-n` says so and fails; `--update=none` is silent and succeeds.
                    if matches!(self.a.interactive, Interactive::No | Interactive::Skip) {
                        if self.a.interactive == Interactive::No {
                            self.msg(&format!("not replacing {}", q(dst_name.as_os_str())));
                        }
                        return Ok(Done {
                            ok: self.a.interactive == Interactive::Skip,
                            renamed: true,
                        });
                    }
                    match self.lstat(dst) {
                        Ok(m) => m,
                        Err(e) => {
                            self.err(
                                dst_name,
                                &format!("cannot stat {}", q(dst_name.as_os_str())),
                                &e,
                            );
                            return Ok(no());
                        }
                    }
                }
            };
            if !skip_without_stat && !self.same_file_ok(src, &src_md, dst, &dm) {
                // copy.c:2344-2351
                self.msg(&format!(
                    "{} and {} are the same file",
                    q(src.as_os_str()),
                    q(dst_name.as_os_str())
                ));
                return Ok(no());
            }

            // copy.c:2353-2394: `--update` — an existing destination that is not older
            // than the source is left alone. Directories are never skipped this way
            // (`!S_ISDIR (src_mode)`).
            let mut skipped = false;
            let mut return_val = true;
            if self.a.update
                && src_md.kind != FileKind::Dir
                && need_src
                && dst_not_older(&dm, &src_md)
            {
                renamed = true; // so that the source is not removed
                let prev = self.remember_copied(&bytes(dst), &src_md);
                if let Some(prev) = prev {
                    // copy.c:2377-2390: the destination becomes a link to the name this
                    // inode was written under a moment ago.
                    let ok = self.create_hard_link(&prev, dst, &src_md)?;
                    return Ok(Done { ok, renamed: true });
                }
                skipped = true;
            }

            // copy.c:2407-2419 (`abandon_move`): `-n`, `--update=none`, and the
            // prompt for a destination the user cannot write (card §2's last row).
            if !skipped && self.abandon_move(dst, dst_name, &dm) {
                renamed = true;
                return_val = self.a.interactive == Interactive::Skip;
                skipped = true;
            }
            if skipped {
                if self.a.interactive == Interactive::No {
                    // copy.c:2437-2438: `-n` says so; `--update=none` does not.
                    self.msg(&format!("not replacing {}", q(dst_name.as_os_str())));
                }
                return Ok(Done {
                    ok: return_val,
                    renamed,
                });
            }

            // copy.c:2451-2515: a directory and a non-directory never replace each other.
            if dm.kind != FileKind::Dir {
                if src_md.kind == FileKind::Dir {
                    self.msg(&format!(
                        "cannot overwrite non-directory {} with directory {}",
                        q(dst_name.as_os_str()),
                        q(src.as_os_str())
                    ));
                    return Ok(no());
                }
                if command_line_arg && self.seen_dst(&dm) {
                    // copy.c:2466-2481: do not lose what this very run just put there.
                    self.msg(&format!(
                        "will not overwrite just-created {} with {}",
                        q(dst_name.as_os_str()),
                        q(src.as_os_str())
                    ));
                    return Ok(no());
                }
            }
            if src_md.kind != FileKind::Dir && dm.kind == FileKind::Dir {
                // copy.c:2489-2499. The third check of that block
                // ("cannot move directory onto non-directory", copy.c:2505-2513) is
                // unreachable here: it needs `backup_type != no_backups`, and backups are
                // out of scope (card §3).
                self.msg(&format!(
                    "cannot overwrite directory {} with non-directory",
                    q(dst_name.as_os_str())
                ));
                return Ok(no());
            }
            // Backups (card §3, out of scope) would move the destination aside here.
        }

        // copy.c:2660-2694: the source-inode → destination map. It preserves hard links
        // across a copy, and notices a directory reached under a second name.
        let earlier = if rn == Some(0) {
            None
        } else if src_md.kind == FileKind::Dir {
            if command_line_arg {
                self.remember_copied(&bytes(dst), &src_md)
            } else {
                self.lookup_copied(&src_md)
            }
        } else if src_md.nlink == Some(1) {
            self.lookup_copied(&src_md)
        } else if 1 < src_md.nlink.unwrap_or(1) {
            self.remember_copied(&bytes(dst), &src_md)
        } else {
            None
        };
        if let Some(prev) = earlier {
            if src_md.kind == FileKind::Dir {
                // copy.c:2698-2712: the same directory under two names.
                self.msg(&format!(
                    "cannot move {} to a subdirectory of itself, {}",
                    q(src.as_os_str()),
                    q(os_from_bytes(&prev).as_os_str())
                ));
                return Ok(Done {
                    ok: false,
                    renamed: true,
                });
            }
            let ok = self.create_hard_link(&prev, dst, &src_md)?;
            return Ok(Done { ok, renamed: false });
        }

        // copy.c:2755-2893: the move.
        if rn == Some(EEXIST) && !command_line_arg {
            // Something stands where this copy is about to put a file, in a directory it has
            // just made: somebody else is at work there. GNU renames over it, with the names
            // as they are by now; nothing is replaced or moved here, and no later hard link
            // of this file is made to the stranger's.
            self.forget_created(&src_md);
            self.err(
                dst,
                &format!(
                    "cannot move {} to {}",
                    q(src.as_os_str()),
                    q(dst_name.as_os_str())
                ),
                &io::Error::from_errno(EEXIST),
            );
            return Ok(no());
        }
        if rn == Some(EEXIST) {
            // copy.c:2757-2760: now the real rename, this time replacing the destination.
            rn = Some(match self.ctx.fs().rename_to(src, self.at(dst)) {
                Ok(()) => 0,
                Err(e) => raw(e.errno(), EINVAL),
            });
        }
        if rn == Some(0) {
            if self.a.verbose {
                self.emit(src, dst_name, OP_RENAME)?;
            }
            renamed = true;
            if 1 < src_md.nlink.unwrap_or(1) {
                // looked up again: a rename may give a file of an overlay a new inode
                let id = self.dst_identity(dst);
                self.made(&src_md, id);
            }
            if command_line_arg && !last_file {
                // copy.c:2779-2791: remember what this rename put in place. The source's
                // `dev`/`ino` describe the destination now — GNU says so at line 2782.
                if let Some(t) = src_md.identity()
                    && let Some(set) = self.dest_info.as_mut()
                {
                    set.insert(t);
                }
            }
            return Ok(Done { ok: true, renamed });
        }
        if rn == Some(EINVAL) {
            // copy.c:2796-2817: a directory renamed into itself.
            self.msg(&format!(
                "cannot move {} to a subdirectory of itself, {}",
                q(src.as_os_str()),
                q(dst_name.as_os_str())
            ));
            return Ok(Done {
                ok: false,
                renamed: true,
            });
        }
        if rn != Some(EXDEV) {
            // copy.c:2838-2866
            let code = rn.unwrap_or(EINVAL);
            let e = io::Error::from_errno(code);
            if matches!(
                code,
                EDQUOT | EEXIST | EISDIR | EMLINK | ENOSPC | ETXTBSY | ENOTEMPTY
            ) {
                // "The destination must be the problem. Don't mention the source."
                self.err(
                    dst_name,
                    &format!("cannot overwrite {}", q(dst_name.as_os_str())),
                    &e,
                );
            } else {
                self.err(
                    src,
                    &format!(
                        "cannot move {} to {}",
                        q(src.as_os_str()),
                        q(dst_name.as_os_str())
                    ),
                    &e,
                );
            }
            self.forget_created(&src_md);
            return Ok(no());
        }

        // EXDEV (card §6): copy, then remove the source. First the destination goes away,
        // so the copy starts from nothing (copy.c:2869-2892).
        if let Err(e) = self.unlink(dst, src_md.kind == FileKind::Dir)
            && raw(e.errno(), ENOENT) != ENOENT
        {
            self.err(
                dst,
                &format!(
                    "inter-device move failed: {} to {}; unable to remove target",
                    q(src.as_os_str()),
                    q(dst_name.as_os_str())
                ),
                &e,
            );
            self.forget_created(&src_md);
            return Ok(no());
        }
        if self.a.verbose && src_md.kind != FileKind::Dir {
            self.emit(src, dst, OP_COPY_REMOVE)?;
        }
        // From here the destination is known to be new (`new_dst = true`, copy.c:2892):
        // the unlink above removed whatever was there, which is exactly what the C code
        // does "so that a cross-device 'mv' acts as if it were really using the rename
        // syscall" (copy.c:2866-2868).
        if command_line_arg {
            // What the removal phase must find at this source (`Mover::moved_src`, see
            // `remove_tree`). Only for the operand: the nested copies are the walk's
            // business, and `remove_tree` is handed this path alone.
            self.moved_src = if src_md.kind == FileKind::Dir {
                src_md.identity()
            } else {
                None
            };
        }
        let copied = if src_md.kind == FileKind::Dir {
            self.copy_dir(src, dst, dst_name, &src_md, last_file)?
        } else {
            self.copy_one(src, dst, dst_name, &src_md)?
        };
        if !copied {
            self.forget_created(&src_md);
            return Ok(no());
        }
        if command_line_arg
            && let Some(t) = self.dst_identity(dst)
            && let Some(set) = self.dest_info.as_mut()
        {
            set.insert(t);
        }
        // `rename_succeeded` stays false: the source still has to be removed.
        Ok(Done { ok: true, renamed })
    }

    // ---- the copy of one file ------------------------------------------------------

    fn copy_one(
        &mut self,
        src: &Path,
        dst: &Path,
        dst_name: &Path,
        sm: &FileMeta,
    ) -> Result<bool, RunError> {
        match sm.kind {
            FileKind::File => self.copy_reg(src, dst, dst_name, sm),
            FileKind::Symlink => {
                // copy.c:3135-3170: the link is re-created with the same contents.
                let target = match self.at(src).read_link() {
                    Ok(t) => t,
                    Err(e) => {
                        self.err(
                            src,
                            &format!("cannot read symbolic link {}", q(src.as_os_str())),
                            &e,
                        );
                        return Ok(false);
                    }
                };
                let link = match self.at(dst).symlink_pinned(&target, LinkKind::File) {
                    Ok(l) => l,
                    Err(e) => {
                        self.err(
                            dst,
                            &format!("cannot create symbolic link {}", q(dst_name.as_os_str())),
                            &e,
                        );
                        return Ok(false);
                    }
                };
                self.made(sm, link.metadata().ok().and_then(|m| m.identity()));
                // copy.c:3175-3189 then 3248-3261: a symlink's owner and times, on the
                // link itself — `lchownat` and `utimensat` with `AT_SYMLINK_NOFOLLOW`
                // (`utimensat_flags = dest_is_symlink ? AT_SYMLINK_NOFOLLOW : 0`,
                // copy.c:3254), never through the link (the target may not exist). The
                // chown is the reference's own inline `lchownat`, not a call of
                // `set_owner`, so a refusal names the link the way copy.c:3186 does
                // (unquoted) — see [`ChownSite`].
                self.preserve_owner(dst_name, To::Held(&link), sm, ChownSite::SymbolicLink);
                self.preserve_times(dst_name, To::Held(&link), sm);
                Ok(true)
            }
            // A directory does not reach here (`copy_entry` sends it to `copy_dir`).
            _ => {
                // copy.c:3111-3133: made anew, for its owner alone until that owner is set.
                // A device needs privilege, and the system's refusal is the message.
                let mode = sm.mode.unwrap_or(0o600) & CHMOD_MODE_BITS;
                let rdev = match sm.kind {
                    FileKind::Block | FileKind::Char => sm.rdev.unwrap_or(0),
                    _ => 0,
                };
                let to = self
                    .at(dst)
                    .mknod_pinned(sm.kind, mode & !OMIT_FOR_OWNER, rdev);
                let to = match to {
                    Ok(p) => p,
                    Err(e) => {
                        let what = if sm.kind == FileKind::Fifo {
                            "fifo"
                        } else {
                            "special file"
                        };
                        let what = format!("cannot create {what} {}", q(dst_name.as_os_str()));
                        self.err(dst_name, &what, &e);
                        return Ok(false);
                    }
                };
                self.made(sm, to.metadata().ok().and_then(|m| m.identity()));
                // copy.c:3248-3295: the times, the owner, then the mode.
                let to = To::Held(&to);
                self.preserve_times(dst_name, to, sm);
                let owner_set = self.preserve_owner(dst_name, to, sm, ChownSite::SetOwner);
                if let Err(e) = to.set_mode(mode_after_owner(mode, owner_set)) {
                    self.warn(
                        &format!("preserving permissions for {}", ql(dst_name.as_os_str())),
                        &e,
                    );
                }
                Ok(true)
            }
        }
    }

    /// The bytes and then the attributes of a regular file: GNU's `copy_reg`
    /// (`copy.c:1234-1735`). The data is copied in chunks, so the move never holds the
    /// file (the card's `bounded_memory: true`).
    ///
    /// Review round 2, FINDINGS 1 and 2 (both blocking, security): every step goes
    /// through a descriptor, not a name, as `copy_reg` does — the source is opened
    /// without following a link and compared with the `lstat` that chose this branch
    /// (copy.c:1258-1283), the destination is *created* with `O_CREAT | O_EXCL` at a
    /// private mode instead of opened by path and truncated (copy.c:1450-1457), and
    /// the times, the ownership and the mode are set on the open file
    /// (copy.c:1626-1677, api-0.79's `WriteHandle`). Measured with
    /// `mv-review/dstrace.py` (an attacker keeps planting `dst -> victim`): 299 of 300
    /// runs used to overwrite `victim`, the reference none; with `mv-review/srcrace.py`
    /// (`f` and a link to `secret` exchanged in a loop): `secret` was delivered 84 of
    /// 400 runs, the reference never. Review round 3 pins the second half in place of
    /// that race with two deterministic tests of this function itself (a source that
    /// became a link, a source that became another file), which need no second file
    /// system and no thread.
    fn copy_reg(
        &mut self,
        src: &Path,
        dst: &Path,
        dst_name: &Path,
        sm: &FileMeta,
    ) -> Result<bool, RunError> {
        // copy.c:1258-1265: `open (src_name, O_RDONLY | O_NOFOLLOW)` — the flag comes
        // from `x->dereference == DEREF_NEVER` (`mv.c:126`). The message says what the
        // call was for: `cannot open %s for reading` (copy.c:1263, FINDING 5a of round
        // 2). Opening without following is what makes an `ELOOP` the answer here.
        let mut r = match self.at(src).open_read_nofollow() {
            Ok(f) => f,
            Err(e) => {
                self.err(
                    src,
                    &format!("cannot open {} for reading", q(src.as_os_str())),
                    &e,
                );
                return Ok(false);
            }
        };
        // copy.c:1267-1283: `fstat (source_desc)` and `SAME_INODE` against the
        // `lstat` that chose this branch. A name exchanged in between is not read
        // in its place; the entry fails with no errno to report (copy.c:1278-1280).
        let opened = match r.metadata() {
            Ok(m) => m,
            Err(e) => {
                self.err(src, &format!("cannot fstat {}", q(src.as_os_str())), &e);
                return Ok(false);
            }
        };
        // Where a platform gives no `dev`/`ino` for one side there is nothing to
        // compare; the reference has both on every system this copy runs on.
        let replaced = match (sm.identity(), opened.identity()) {
            (Some(a), Some(b)) => a != b,
            _ => false,
        };
        if replaced {
            self.msg(&format!(
                "skipping file {}, as it was replaced while being copied",
                q(src.as_os_str())
            ));
            return Ok(false);
        }
        // copy.c:1455-1457: `openat (dst_dirfd, dst_relname, O_WRONLY | O_CREAT |
        // O_EXCL, open_mode)`, where `open_mode = dst_mode & ~omitted_permissions`
        // (copy.c:1450-1452): `dst_mode` is the caller's `dst_mode_bits & S_IRWXUGO`
        // (copy.c:3106-3108) and `omitted_permissions` is
        // `dst_mode_bits & (x->preserve_ownership ? S_IRWXG | S_IRWXO : …)`, which
        // copy.c:2899-2904 computes with `preserve_ownership = true` (`mv.c:134`).
        // The new file belongs to its owner alone until that owner is set, and nothing
        // existing under `dst` is written through: `copy.c:2869-2892` unlinked the
        // destination first and set `new_dst`, so this is the `*new_dst` branch, and
        // `x->move_mode` skips the dangling-link retry at copy.c:1470 — an
        // `EEXIST` (the name is a link again by now) is reported as it is.
        // `u+w` on top: the extended attributes of a read-only source could not be written
        // otherwise (copy.c:1459-1463). The source's own mode goes on last.
        let create_mode = (sm.mode.unwrap_or(0o600) & S_IRWXUGO & !OMIT_FOR_OWNER) | 0o200;
        let mut w = match self.at(dst).open_write(WriteOpts {
            create: true,
            exclusive: true,
            mode: Some(create_mode),
            ..Default::default()
        }) {
            Ok(f) => f,
            Err(e) => {
                self.err(
                    dst,
                    &format!("cannot create regular file {}", q(dst_name.as_os_str())),
                    &open_diagnosis(dst_name, e),
                );
                return Ok(false);
            }
        };
        let mut buf = vec![0u8; 1 << 16];
        loop {
            if self.ctx.cancelled() {
                return Ok(false);
            }
            let n = match r.read(&mut buf) {
                Ok(n) => n,
                Err(e) => {
                    self.err(src, &format!("error reading {}", q(src.as_os_str())), &e);
                    return Ok(false);
                }
            };
            if n == 0 {
                break;
            }
            if let Err(e) = w.write_all(&buf[..n]) {
                self.err(
                    dst_name,
                    &format!("error writing {}", q(dst_name.as_os_str())),
                    &e,
                );
                return Ok(false);
            }
        }
        // copy.c:1626-1677: the times, the ownership and the mode, on the open file
        // and in that order — `fdutimensat`, `fchown`, then `copy_acl`'s `fchmod`,
        // because "chown turns off set[ug]id bits for non-root, so do the chmod last"
        // (copy.c:3244-3246 says the same for a directory). api-0.79
        // (`WriteHandle::set_times`, `set_owner`, `set_mode`) is what lets this happen
        // without resolving `dst` again, and it is where the setuid/setgid/sticky bits
        // of FINDING 3 are decided.
        if let Err(e) = w.set_times(sm.atime, sm.mtime) {
            // copy.c:1632-1640: reported, and the entry still succeeds
            // (`require_preserve` is false for mv, `mv.c:143`), so the line goes to
            // the error port as itself and not as a record — see [`Mover::warn`].
            self.warn(
                &format!("preserving times for {}", q(dst_name.as_os_str())),
                &e,
            );
        }
        // copy.c:1529-1536: `fstat (dest_desc, &sb)`, which copy.c:1645 feeds to
        // `SAME_OWNER_AND_GROUP (*src_sb, sb)`: the chown is skipped when the file
        // already has the source's owner and group.
        let dm = match w.metadata() {
            Ok(m) => m,
            Err(e) => {
                self.err(
                    dst,
                    &format!("cannot fstat {}", q(dst_name.as_os_str())),
                    &e,
                );
                return Ok(false);
            }
        };
        self.made(sm, dm.identity());
        let mut owner_set = true;
        if let (Some(uid), Some(gid)) = (sm.uid, sm.gid)
            && (Some(uid), Some(gid)) != (dm.uid, dm.gid)
        {
            owner_set = self.set_owner(dst_name, To::File(&w), uid, gid, ChownSite::SetOwner);
        }
        // through both descriptors, as GNU's `copy_attr` with them (copy.c:1660)
        let attrs = r.xattrs();
        self.copy_xattrs(attrs, |name, value| w.set_xattr(name, value));
        if let Some(m) = sm.mode {
            // The mode is `src_mode` as `set_owner` left it (copy.c:1672-1677), put on
            // by `copy_acl`. A mode the destination cannot take is **reported**: `copy_acl`
            // writes `preserving permissions for %s` itself, with `quote (dst_name)`
            // (`lib/copy-acl.c:42-61`, the line at `:54`), because `qcopy_acl` answers
            // `-1` for a failure at the destination (`lib/qcopy-acl.c:52-85`, whose
            // `chmod_or_fchmod` is `lib/set-permissions.c:760-766`, reached from
            // `set_permissions` at `:806` and `:837`) unless the errno is one `acl_errno_valid`
            // excuses as "this file system has no ACLs" (`lib/acl-errno-valid.c:29-51`:
            // `EBUSY`, `EINVAL`, `ENOSYS`, `ENOTSUP`, `EOPNOTSUPP`, and `ENOENT` on
            // Apple only — `EPERM` is reported). Only
            // `require_preserve` would fail the entry (`copy.c:1674-1676`), and `mv.c:143`
            // sets it false, so the line is printed and the copy goes on — as [`Mover::warn`]
            // says.
            if let Err(e) = w.set_mode(mode_after_owner(m & CHMOD_MODE_BITS, owner_set)) {
                self.warn(
                    &format!("preserving permissions for {}", ql(dst_name.as_os_str())),
                    &e,
                );
            }
        }
        Ok(true)
    }

    /// A directory: create it, copy its contents in the order the file system gives them,
    /// then put its attributes on it (`copy.c:2915-3026` and `copy_dir`, 822-882).
    fn copy_dir(
        &mut self,
        src: &Path,
        dst: &Path,
        dst_name: &Path,
        sm: &FileMeta,
        last_file: bool,
    ) -> Result<bool, RunError> {
        // copy.c:2944-2945: `mkdirat (dst_mode_bits & ~omitted_permissions)`; the group
        // and other bits come back once the owner is right.
        let mode = sm.mode.unwrap_or(0o777) & CHMOD_MODE_BITS;
        let new = match self.at(dst).create_dir_pinned(mode & !OMIT_FOR_OWNER) {
            Ok(d) => d,
            Err(e) => {
                self.err(
                    dst,
                    &format!("cannot create directory {}", q(dst_name.as_os_str())),
                    &e,
                );
                return Ok(false);
            }
        };
        // copy.c:2952-2974: "We need search and write permissions to the new directory
        // for writing the directory's contents. Check if these permissions are there." A
        // source directory whose own bits deny the owner a write (mode 555) or a `mkdir`
        // the umask took bits from would otherwise make its contents impossible to
        // create: the reference widens the new directory (`lchmodat (…, mode | S_IRWXU)`)
        // and puts the source's mode back once the contents are in — which is the
        // `set_mode` of `pump_dirs`. Measured (`s/t` mode 555, `mv -v s /dev/shm/x`):
        // the reference copies `s/t/f` and only the *removal* of it fails; without this,
        // our copy of it fails with EACCES instead.
        match new.metadata() {
            Ok(m) => {
                if let Some(mode) = m.mode
                    && mode & S_IRWXU != S_IRWXU
                    && let Err(e) = new.set_mode(mode | S_IRWXU)
                {
                    self.err(
                        dst,
                        &format!("setting permissions for {}", q(dst_name.as_os_str())),
                        &e,
                    );
                    return Ok(false);
                }
            }
            Err(e) => {
                self.err(dst, &format!("cannot stat {}", q(dst_name.as_os_str())), &e);
                return Ok(false);
            }
        }
        if self.a.verbose {
            // copy.c:2986-2991: a directory is announced when it is created, not as a
            // `src -> dst` pair.
            self.out(&crate::text::created_directory(&bytes(dst)))?;
        }
        // copy.c:2663-2667 (`remember_copied`) already recorded this directory when it is
        // a command-line argument; here the contents follow.
        //
        // The order is GNU's, and it is **not** the listing order: `copy_dir` calls
        // `savedir (src, SAVEDIR_SORT_FASTREAD)` (src/copy.c:834), and on Linux that
        // mode is `SAVEDIR_SORT_INODE` (lib/savedir.h:34-41) — the entries are sorted by
        // `d_ino` (lib/savedir.c:127, 153). The removal phase below (`remove_tree`) is
        // GNU's `rm`, which does not sort, so the two phases come out in different
        // orders — visible in the `-v` output, and measured against the reference.
        // Opened without following a link: a directory that was swapped for one since it was
        // looked at is not entered. A listing cut short by an error is an error too: what it
        // left out would be removed from the source without having been copied.
        let listed = self.at(src).open_dir().and_then(|d| match d.entries() {
            (_, Some(e)) => Err(e),
            (v, None) => Ok((d, v)),
        });
        let (from, listed) = match listed {
            Ok(v) => v,
            Err(e) => {
                // `copy_dir` reports the directory it cannot read (src/copy.c:835-841:
                // "cannot access %s"), and `copy_internal` then *continues* into the
                // attribute block: the mode that was widened to `S_IRWXU` to write the
                // contents goes back even though there were none to write
                // (the call at `delayed_ok`, src/copy.c:3021 — "Don't just return if this
                // fails -- otherwise, the failure to read a single file in a source
                // directory would cause the containing destination directory not to
                // have owner/perms set properly", src/copy.c:3017-3020). There is no
                // frame for this directory, so the put-back has to happen here: measured
                // `mv -v u X/` with `u` at mode 000 (review round 1, FINDING 4), where
                // the reference leaves `X/u` at 000 and we left it at the widened 700.
                self.err(src, &format!("cannot access {}", q(src.as_os_str())), &e);
                self.restore_dir_attrs(None, To::Held(&new), dst, sm);
                return Ok(false);
            }
        };
        // The directory that was described, as `copy_reg` asks of a file: another one put at
        // its name is not copied in its place, with this one's owner and mode.
        let id = from.metadata().ok().and_then(|m| m.identity());
        if id != sm.identity() {
            self.msg(&format!(
                "skipping directory {}, as it was replaced while being copied",
                q(src.as_os_str())
            ));
            self.restore_dir_attrs(None, To::Held(&new), dst, sm);
            return Ok(false);
        }
        let into = match self.at(dst).open_dir().and_then(|d| new.holds(d)) {
            Ok(d) => d,
            Err(e) => {
                self.err(
                    dst,
                    &format!("cannot access {}", q(dst_name.as_os_str())),
                    &e,
                );
                self.restore_dir_attrs(None, To::Held(&new), dst, sm);
                return Ok(false);
            }
        };
        self.copied_dirs.extend(id);
        let mut entries: Vec<(u64, usize, OsString)> = listed
            .into_iter()
            .enumerate()
            .map(|(i, e)| (e.inode.unwrap_or(0), i, e.name))
            .collect();
        entries.sort_by_key(|(ino, i, _)| (*ino, *i));
        let entries: Vec<OsString> = entries.into_iter().map(|(_, _, n)| n).collect();
        // The contents are visited by `pump_dirs`, not by recursing here: the depth of
        // the tree is the caller's business, not the call stack's. A 1 500-deep tree is
        // copied by the reference and overflowed a recursive version of this code
        // (measured: `mv /tmp/deep1500 /home/…`, GNU rc=0, ours SIGABRT); the frame
        // stack visits the entries in exactly the order the recursion did, depth-first
        // and in the same per-directory order, so the `-v` output is unchanged.
        self.dirs.push(DirFrame {
            src: src.to_path_buf(),
            dst: dst.to_path_buf(),
            sm: sm.clone(),
            entries,
            next: 0,
            last_file,
            from,
            into,
        });
        Ok(true)
    }

    /// Finish the directory copies pushed by `copy_dir`, depth-first in the order the
    /// frames were opened: each entry of the innermost open directory is copied, and a
    /// directory entry opens the frame that is finished first. When a frame has no
    /// entries left, its attributes go on — as `copy.c:3248-3261` puts them on a
    /// directory after its contents.
    fn pump_dirs(&mut self) -> Result<bool, RunError> {
        let mut ok = true;
        while let Some(f) = self.dirs.last_mut() {
            if self.ctx.cancelled() {
                self.dirs.clear();
                return Ok(false);
            }
            if self.stopped {
                self.dirs.clear();
                break;
            }
            if f.next >= f.entries.len() {
                let Some(f) = self.dirs.pop() else { break };
                self.restore_dir_attrs(Some(&f.from), To::Dir(&f.into), &f.dst, &f.sm);
                continue;
            }
            let name = f.entries[f.next].clone();
            f.next += 1;
            let (src, dst, last_file) = (f.src.clone(), f.dst.clone(), f.last_file);
            // `x->last_file` is the same for every name inside one source (copy_dir
            // passes the same `x` down), while `command_line_arg` is not.
            let csrc = join(&src, &name);
            let cdst = join(&dst, &name);
            //
            // No rename is tried for it: the top level's EXDEV is passed on. A rename would
            // act on whatever these names mean now: with a link swapped in for a directory of
            // the source, it took files out of the directory the link points to
            // (tests/security.yaml). GNU does not try one for `mv DIR NEWNAME`; for
            // `mv DIR INTO/` it does, and loses that race.
            let d = self.copy_entry(&csrc, &cdst, &cdst, Some(EXDEV), last_file, false)?;
            ok &= d.ok;
            // Nothing is removed here: GNU copies the whole tree and then calls `rm`
            // once over the source (`mv.c:229-241`), so every copy is announced before
            // any removal.
        }
        Ok(ok)
    }

    /// The source's times, ownership and mode, put back on a copied directory once
    /// its contents are in (`copy.c:3248-3345`, and for the widened mode of
    /// `copy.c:2952-2974` the `restore_dst_mode` set at 2966 and applied at
    /// 3335-3337). It runs on **every** exit from a directory the copy created — after
    /// the contents (here: when the frame is popped) and after a failed listing (in
    /// `copy_dir`) — because `copy_internal` only skips it on the paths that jump to
    /// `un_backup` (the `mkdirat`, the `fstatat` of the new directory and the widening
    /// `lchmodat` themselves failed, 2938-2974: nothing was widened, so there is nothing
    /// to put back).
    fn restore_dir_attrs(&mut self, from: Option<&DirHandle>, to: To, dst: &Path, sm: &FileMeta) {
        // A refusal of the times, the ownership or the mode is reported, and is not a failure
        // of the move (copy.c:3256-3261, 3267-3277, 3292-3294).
        self.preserve_times(dst, to, sm);
        // copy.c:3264-3277: a directory whose owner could not be set has the
        // setuid/setgid/sticky bits taken off the mode that follows (FINDING 3: the
        // reference leaves a 6777 source directory at 777 where an ordinary user moved
        // it; see `set_owner` and `mode_after_owner`). Review round 3 pins this at the
        // call site too: a directory this user owns, asked for group 0, ends at 777
        // where a directory asked for its own group keeps 1777.
        let owner_set = self.preserve_owner(dst, to, sm, ChownSite::SetOwner);
        // through the directories themselves; without them (the source could not be opened)
        // there is nothing to read the attributes from
        if let (Some(from), To::Dir(into)) = (from, to) {
            self.copy_xattrs(from.xattrs(), |name, value| into.set_xattr(name, value));
        }
        if let Some(m) = sm.mode {
            // `copy_acl` again, this time the directory's call (copy.c:3290-3295): the
            // mode is `src_mode` as `set_owner` left it, and a mode the destination
            // cannot take prints `preserving permissions for %s` with `quote
            // (dst_name)` (`lib/copy-acl.c:54`) without failing the entry.
            if let Err(e) = to.set_mode(mode_after_owner(m & CHMOD_MODE_BITS, owner_set)) {
                self.warn(
                    &format!("preserving permissions for {}", ql(dst.as_os_str())),
                    &e,
                );
            }
        }
    }

    // ---- removing the source: GNU's `rm` (src/remove.c) ----------------------------

    /// `rm` as `rm_option_init` configures it (`mv.c:87-113`): recursive, empty
    /// directories removed, never interactive, verbose like the move. A failure is
    /// reported per file and makes the move fail (`mv.c:236-240`).
    ///
    /// **By handle** (api-0.53, `DirHandle`), which is how `rm`'s own walk has been
    /// since its review round 1 (`docs/CHANGELOG.md`, api-0.53: with 20 000 files
    /// in `t/a` and `t/a` swapped for a link while `rm -rf t` ran, the path walk
    /// deleted 12,623 of `victim`'s files where GNU deleted none). Each frame owns
    /// the open directory it lists; entries come from `DirHandle::entries`; an entry
    /// the listing cannot describe is stated with `metadata_at`; a subdirectory is
    /// entered with `open_dir_at`; every entry is removed with its parent frame's
    /// `remove_at` (`unlinkat`). Nothing below the source is resolved by path a second
    /// time, so a name that is replaced while the walk runs cannot pull the removal
    /// out of the source tree. Measured with `mv-review/race.sh` (`mv t
    /// /dev/shm/…`, 20 000 files, the swap lands when a quarter of `t/a` is gone):
    /// GNU leaves `victim` complete in both of its runs and this applet, before this
    /// change, left 7,023/20,000 and 6,360/20,000; after it, all three runs report
    /// 20,000/20,000 (`PR.md`).
    ///
    /// The source directory itself is opened by path and removed by path, as `fts`
    /// does for its root (`src/remove.c:391-403`), and it is checked against the copy:
    /// the handle must name the directory whose files were just copied. `fts_safe_changedir`
    /// (lib/fts.c:2093-2104) asks the same question before descending into a directory
    /// it has just opened, comparing `fstat (dirfd)` with the `st_dev`/`st_ino` the
    /// parent described, and on a difference answers `ENOENT` — its comment reads
    /// "disinformation" — which reaches `rm` as an `FTS_DNR` with that errno, so
    /// that is what `rm_open` returns and what the removal reports (`NOTES.md`).
    ///
    /// The display paths (`RmFrame.p`), the listing order and `mark_ancestor_dirs`
    /// are unchanged, so every message and every `-v` line is spelled as before.
    fn remove_tree(&mut self, p: &Path, copied: Option<(u64, u64)>) -> Result<Done, RunError> {
        if self.ctx.cancelled() {
            return Ok(no());
        }
        let md = match self.lstat(p) {
            Ok(m) => m,
            Err(e) => {
                self.err(p, &format!("cannot remove {}", q(p.as_os_str())), &e);
                return Ok(no());
            }
        };
        if md.kind != FileKind::Dir {
            return Ok(Done {
                ok: self.remove_one(p),
                renamed: false,
            });
        }
        let (handle, opened) =
            self.rm_open(self.ctx.fs().open_dir(p, false), copied.or(md.identity()));
        // whether the inodes of the copy phase can be found again
        let steady = copied.is_some() && handle.as_ref().is_some_and(|h| h.is_local());
        let (entries, opendir) = match &handle {
            Some(h) => {
                let (v, e) = h.entries();
                (v, opened.or(e.and_then(|e2| e2.errno())))
            }
            None => (Vec::new(), opened),
        };
        self.rms.push(RmFrame {
            p: p.to_path_buf(),
            handle,
            entries,
            next: 0,
            marked: false,
            opendir,
            via: None,
        });
        // `rm`'s post-order with a frame stack instead of recursion: the depth of the
        // source tree costs heap (see `pump_dirs` for the copy side).
        let mut ok = true;
        while !self.rms.is_empty() {
            if self.ctx.cancelled() {
                self.rms.clear();
                return Ok(no());
            }
            let top = self.rms.len() - 1;
            let entry = self.rms[top].entries.get(self.rms[top].next).cloned();
            if let Some(e) = entry {
                self.rms[top].next += 1;
                let parent = self.rms[top].p.clone();
                let disp = join(&parent, &e.name);
                // Whether it is a directory: `d_type` from the listing when it has
                // one — `fts_build` skips the stat for a name it can see is not a
                // directory (lib/fts.c:1531-1544) — and an `fstatat` through the
                // parent's handle otherwise: the listing cannot say, or the entry is
                // a directory and `fts` states it anyway, "in order to get device and
                // inode numbers" (lib/fts.c:1528-1530), which is what the check before
                // descending needs. Where that stat fails (FTS_NS) the removal is
                // attempted as a file anyway, and the diagnostic names the unlink's
                // errno (`src/remove.c:545-575`).
                let stated = e.kind.is_none() || e.kind == Some(FileKind::Dir);
                let st: Option<FileMeta> = match &self.rms[top].handle {
                    Some(h) if stated => h.metadata_at(e.name.as_os_str(), false).ok(),
                    _ => None,
                };
                if e.kind == Some(FileKind::Dir)
                    || st.as_ref().is_some_and(|m| m.kind == FileKind::Dir)
                {
                    // Into the directory the listing named, by name through the
                    // parent's open descriptor — never through `disp`, which is where
                    // the name happens to mean today.
                    let opened = match &self.rms[top].handle {
                        Some(h) => h.open_dir_at(e.name.as_os_str()),
                        None => Err(io::Error::from_errno(ENOENT)),
                    };
                    // After a copy, only into a directory that was copied: one that came since,
                    // or that another stood in for meanwhile, still has the only copy.
                    let id = st.and_then(|m| m.identity());
                    let opened = match id {
                        Some(i) if steady && !self.copied_dirs.contains(&i) => {
                            Err(io::Error::from_errno(ENOENT))
                        }
                        _ => opened,
                    };
                    let (h, err) = self.rm_open(opened, id);
                    let (entries, opendir) = match &h {
                        Some(h2) => {
                            let (v, e2) = h2.entries();
                            (v, err.or(e2.and_then(|e3| e3.errno())))
                        }
                        None => (Vec::new(), err),
                    };
                    self.rms.push(RmFrame {
                        p: disp,
                        handle: h,
                        entries,
                        next: 0,
                        marked: false,
                        opendir,
                        via: Some((top, e.name.clone())),
                    });
                    continue;
                }
                let removed = match &self.rms[top].handle {
                    Some(h) => h.remove_at(e.name.as_os_str(), false),
                    None => Err(io::Error::from_errno(ENOENT)),
                };
                if !self.remove_entry(&disp, removed) {
                    // `mark_ancestor_dirs`: the directory this entry is in, and every
                    // frame still on the stack above it.
                    for a in &mut self.rms {
                        a.marked = true;
                    }
                    ok = false;
                }
                continue;
            }
            // Post-order: the directory itself, unless something under it already
            // failed (`mark_ancestor_dirs`, src/remove.c:375-384).
            let Some(f) = self.rms.pop() else { break };
            if f.marked {
                // The directory whose descendant survived is left alone, silently
                // (`src/remove.c:206`, `373-384`), and so is every ancestor of it:
                // the mark is already on the frame below.
                ok = false;
                continue;
            }
            let removed = match f.via {
                // `unlinkat` through the directory the entry is in. That frame is
                // still on the stack: a parent is popped only after its children.
                Some((parent, name)) => match &self.rms[parent].handle {
                    Some(h) => h.remove_at(name.as_os_str(), true),
                    // Not reachable: the entry came out of that directory's own
                    // listing, which needs it open. `fts` would have no node here.
                    None => Err(io::Error::from_errno(ENOENT)),
                },
                None => self.ctx.fs().remove_dir(&f.p),
            };
            match removed {
                Ok(()) => {
                    if self.a.verbose {
                        self.out(&crate::text::removed(&bytes(&f.p), true))?;
                    }
                }
                Err(e) => {
                    // `src/remove.c:420-431`: an unreadable directory answers
                    // ENOTEMPTY/EISDIR/ENOTDIR/EEXIST, which says nothing; use the
                    // errno of the listing that failed instead.
                    let code = match (f.opendir, e.errno()) {
                        (Some(o), n @ Some(ENOTEMPTY | EISDIR | ENOTDIR | EEXIST)) => {
                            let _ = n;
                            o
                        }
                        (_, n) => raw(n, EINVAL),
                    };
                    let e = io::Error::from_errno(code);
                    self.err(&f.p, &format!("cannot remove {}", q(f.p.as_os_str())), &e);
                    for a in &mut self.rms {
                        a.marked = true;
                    }
                    ok = false;
                }
            }
        }
        Ok(Done { ok, renamed: false })
    }

    /// The handle for one directory of the removal, and the errno to report when there
    /// is none: the failure of the `openat`, or the `ENOENT` that `fts_safe_changedir`
    /// answers when the directory it opened is **not** the one that was described
    /// (lib/fts.c:2039-2098: it compares `p->fts_statp->st_dev/st_ino` with
    /// `fstat (newfd)` and, on a difference, `__set_errno (ENOENT); /* disinformation
    /// */` — the caller turns that into an `FTS_DNR` and `rm` reports it, `src/remove
    ///.c:420-431`). `fts` itself only makes that comparison for a logical walk, for
    /// `..`, or where `O_NOFOLLOW` is missing (the comment at lib/fts.c:2079-2085);
    /// `open_dir_at` never follows a link at all, so the *link* case needs no check,
    /// and what is compared here is the identity of the directory as it was described
    /// just above: the reference would walk into a directory that was swapped in
    /// after that description and empty it. That is stated in NOTES.md.
    ///
    /// For the source of the move, `want` is the identity the **copy** phase saw
    /// (`Mover::moved_src`): the files that have already been copied are those of
    /// *that* directory, and a different one standing at the same name now is not
    /// this move's to empty out. Where no identity is known — the stat above failed,
    /// or a platform whose handles are paths — the walk keeps the description it has
    /// and the comparison is not made.
    fn rm_open(
        &self,
        opened: io::Result<DirHandle>,
        want: Option<(u64, u64)>,
    ) -> (Option<DirHandle>, Option<i32>) {
        let h = match opened {
            Ok(h) => h,
            Err(e) => return (None, e.errno()),
        };
        match (h.metadata(), want) {
            (Err(e), _) => (None, e.errno()),
            (Ok(m), Some(need)) if m.identity() != Some(need) => (None, Some(ENOENT)),
            (Ok(_), _) => (Some(h), None),
        }
    }

    /// One entry removed, by the display path in the messages: `rm`'s wording when
    /// the `unlinkat` fails, its `-v` line when it does not.
    fn remove_entry(&mut self, p: &Path, removed: io::Result<()>) -> bool {
        match removed {
            Ok(()) => {
                if self.a.verbose {
                    let r = self.out(&crate::text::removed(&bytes(p), false));
                    if r.is_err() {
                        return false;
                    }
                }
                true
            }
            Err(e) => {
                self.err(p, &format!("cannot remove {}", q(p.as_os_str())), &e);
                false
            }
        }
    }

    /// The source of the move when it is not a directory: one `unlink`, by path, as
    /// `rm` does for its top-level argument (`src/remove.c:391-403`).
    fn remove_one(&mut self, p: &Path) -> bool {
        self.remove_entry(p, self.ctx.fs().remove_file(p))
    }

    // ---- small shared pieces -------------------------------------------------------

    /// The entry `p`: through the open directory it is in while a tree is copied, or the
    /// target directory, else (an operand) by path. The innermost frame is the directory whose entries are being
    /// copied, or, once a frame is finished, the one that holds the finished directory.
    fn at<'x>(&'x self, p: &'x Path) -> At<'x> {
        let dir = self.dirs.last().and_then(|f| {
            let parent = p.parent()?;
            if parent == f.dst {
                Some(&f.into)
            } else if parent == f.src {
                Some(&f.from)
            } else {
                None
            }
        });
        let dir = dir.or_else(|| {
            let (t, d) = self.target.as_ref()?;
            (p.parent() == Some(t)).then_some(d)
        });
        self.ctx.fs().at(dir, p)
    }

    /// `lstat`. An empty pathname is answered here, not by the file system: `AuthFs`
    /// normalises `""` to the working directory (`absolutize`, gvnix-sys/src/lib.rs:431),
    /// where the kernel answers `ENOENT` — and that is what GNU reports (measured:
    /// `mv "" x` → `cannot stat '': No such file or directory`).
    fn lstat(&self, p: &Path) -> io::Result<FileMeta> {
        self.stat2(p, false)
    }

    fn stat2(&self, p: &Path, follow: bool) -> io::Result<FileMeta> {
        if p.as_os_str().as_encoded_bytes().is_empty() {
            return Err(io::Error::from_errno(ENOENT));
        }
        self.at(p).metadata(follow)
    }

    /// `target_directory_operand` (lib/targetdir.c:60-115) as it behaves on Linux:
    /// `open (O_PATH | O_DIRECTORY)`, which does not need read permission on the
    /// directory itself. A name that is not a directory answers `ENOTDIR`. The directory is
    /// kept: the operands go into it by handle (`target`). One that this user may not enter
    /// is used by path, where each operand is refused with its own message.
    fn as_dir(&mut self, p: &OsString) -> io::Result<()> {
        match self.stat2(&path(p), true) {
            Ok(m) if m.kind == FileKind::Dir => {}
            Ok(_) => return Err(io::Error::from_errno(ENOTDIR)),
            Err(e) => return Err(e),
        }
        match self.ctx.fs().enter_dir(&path(p), true) {
            Ok(d) => self.target = Some((path(p), d)),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {}
            Err(e) => return Err(e),
        }
        Ok(())
    }

    /// `renameatu (…, RENAME_NOREPLACE)`: the rename happens only when the destination is
    /// not there, and `EEXIST` is the answer when it is. The core offers plain
    /// `rename(2)` (04 §4), so both names are looked up first, in the order `rename`
    /// resolves them — the source, then the destination — and the rename is done only
    /// when the destination is absent. The two differ only under a race.
    fn no_replace_rename(&mut self, src: &Path, dst: &Path) -> i32 {
        // `rename("", x)` in C fails with ENOENT from the path lookup; Rust's `rename`
        // goes through `renameat2`, which answers EINVAL for an empty name.
        if src.as_os_str().as_encoded_bytes().is_empty() {
            return ENOENT;
        }
        if let Err(e) = self.lstat(src) {
            // A source that cannot be looked up is reported for that reason even with
            // `-n`, where the rest of the answer is decided without a `stat` (measured:
            // `mv -n missing /tmp/x` → `cannot stat 'missing': No such file or
            // directory`).
            return raw(e.errno(), ENOENT);
        }
        match self.lstat(dst) {
            Ok(_) => EEXIST,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                match self.ctx.fs().rename_to(src, self.at(dst)) {
                    Ok(()) => 0,
                    Err(e) => raw(e.errno(), EINVAL),
                }
            }
            // `b/` with `b` a file, a name under a non-directory: the errno of the failed
            // lookup is the one GNU's rename would have reported (measured:
            // `mv -v a b/` → `cannot stat 'b/': Not a directory`).
            Err(e) => raw(e.errno(), ENOTDIR),
        }
    }

    fn unlink(&mut self, p: &Path, is_dir: bool) -> io::Result<()> {
        if is_dir {
            self.at(p).remove_dir()
        } else {
            self.at(p).remove_file()
        }
    }

    fn dst_identity(&self, p: &Path) -> Option<(u64, u64)> {
        self.lstat(p).ok()?.identity()
    }

    fn seen_dst(&self, dm: &FileMeta) -> bool {
        match (&self.dest_info, dm.identity()) {
            (Some(set), Some(t)) => set.contains(&t),
            _ => false,
        }
    }

    /// `remember_copied` (`copy.c:2101-2120`): record this source inode under its
    /// destination, and answer the destination it was recorded under before, if any.
    fn remember_copied(&mut self, dst: &[u8], m: &FileMeta) -> Option<Vec<u8>> {
        let t = m.identity()?;
        // under a second name it is still the same file
        let id = self.copied.get(&t).and_then(|(_, id)| *id);
        self.copied.insert(t, (dst.to_vec(), id)).map(|(n, _)| n)
    }

    /// The file made for the source `m`, once it is there.
    fn made(&mut self, m: &FileMeta, copy: Option<(u64, u64)>) {
        // not where an inode number may change by itself
        let copy = copy.filter(|_| {
            let at = self.dirs.last().map(|f| &f.into);
            at.or(self.target.as_ref().map(|(_, d)| d))
                .is_none_or(|d| d.is_local())
        });
        if let Some(c) = m.identity().and_then(|t| self.copied.get_mut(&t)) {
            c.1 = copy;
        }
    }

    fn lookup_copied(&self, m: &FileMeta) -> Option<Vec<u8>> {
        self.copied.get(&m.identity()?).map(|(n, _)| n.clone())
    }

    fn forget_created(&mut self, m: &FileMeta) {
        if let Some(t) = m.identity() {
            self.copied.remove(&t);
        }
    }

    /// Gives the copy `other`, made earlier in this run for the source `sm`, the further name
    /// `dst`. In the tree being copied, `other` is reached from the innermost open directory
    /// above it, one real directory at a time. The new name must then be the file that was
    /// copied: a name on the way may be another user's by now (the copy of an earlier
    /// operand is reached by path), and what it leads to is not left at `dst`.
    fn link_to_copy(&self, other: &Path, dst: &Path, sm: &FileMeta) -> io::Result<()> {
        let invalid = || io::Error::from_errno(EINVAL);
        let (name, to) = match (other.file_name(), dst.file_name()) {
            (Some(n), Some(t)) => (n, t),
            _ => return Err(invalid()),
        };
        let by_path = |p: &Path| {
            let dir = p.parent().filter(|d| !d.as_os_str().is_empty());
            self.ctx.fs().enter_dir(dir.unwrap_or(Path::new(".")), true)
        };
        let above = self.dirs.iter().rev().find_map(|f| {
            let rest = other.parent()?.strip_prefix(&f.dst).ok()?;
            Some((&f.into, rest))
        });
        let above = above.or_else(|| {
            let (t, d) = self.target.as_ref()?;
            Some((d, other.parent()?.strip_prefix(t).ok()?))
        });
        let entered;
        let dir = match above {
            Some((top, rest)) => {
                let mut held: Option<DirHandle> = None;
                for c in rest.iter() {
                    held = Some(held.as_ref().unwrap_or(top).enter_dir_at(c, false)?);
                }
                match held {
                    Some(d) => {
                        entered = d;
                        &entered
                    }
                    None => top,
                }
            }
            None => {
                entered = by_path(other)?;
                &entered
            }
        };
        let operand;
        let into = match (self.dirs.last(), &self.target) {
            (Some(f), _) => &f.into,
            (None, Some((t, d))) if dst.parent() == Some(t) => d,
            _ => {
                operand = by_path(dst)?;
                &operand
            }
        };
        let copy = sm
            .identity()
            .and_then(|t| self.copied.get(&t))
            .and_then(|(_, id)| *id);
        // asked before anything is changed, and again of the new name
        if copy.is_some() && dir.metadata_at(name, false)?.identity() != copy {
            return Err(io::Error::from_errno(ENOENT));
        }
        dir.hard_link_at(name, into, to)?;
        if copy.is_some() && into.metadata_at(to, false)?.identity() != copy {
            into.remove_at(to, false)?;
            return Err(io::Error::from_errno(ENOENT));
        }
        Ok(())
    }

    /// `create_hard_link` (`copy.c:2131-2175`): link the destination to the name this
    /// inode already has there; an existing destination is removed first, and with `-v`
    /// GNU says so.
    fn create_hard_link(
        &mut self,
        prev: &[u8],
        dst: &Path,
        sm: &FileMeta,
    ) -> Result<bool, RunError> {
        let other = path_of_bytes(prev);
        match self.link_to_copy(&other, dst, sm) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if let Err(e) = self.unlink(dst, false)
                    && e.kind() != io::ErrorKind::NotFound
                {
                    self.err(dst, &format!("cannot remove {}", q(dst.as_os_str())), &e);
                    return Ok(false);
                }
                if self.a.verbose {
                    // copy.c:2172-2173
                    self.out(&crate::text::removed(&bytes(dst), false))?;
                }
                match self.link_to_copy(&other, dst, sm) {
                    Ok(()) => Ok(true),
                    Err(e) => {
                        self.err(
                            dst,
                            &format!(
                                "cannot create hard link {} to {}",
                                q(dst.as_os_str()),
                                q(other.as_os_str())
                            ),
                            &e,
                        );
                        Ok(false)
                    }
                }
            }
            Err(e) => {
                self.err(
                    dst,
                    &format!(
                        "cannot create hard link {} to {}",
                        q(dst.as_os_str()),
                        q(other.as_os_str())
                    ),
                    &e,
                );
                Ok(false)
            }
        }
    }

    /// `abandon_move` (`copy.c:2061-2076`): must this move **not** happen, given that
    /// the destination exists? `-n` (`I_ALWAYS_NO`) and `--update=none`
    /// (`I_ALWAYS_SKIP`) answer yes without asking anything; that path was already
    /// taken above without an `lstat` of the destination where it could be
    /// (copy.c:2296-2300). The rest of the function is the question `mv` asks **on
    /// its own**, with no option at all: a destination the user cannot write, on a
    /// terminal (`x->interactive == I_UNSPECIFIED && x->stdin_tty && !
    /// writable_destination`, copy.c:2070-2074).
    ///
    /// That half is in scope: card §2's last row, added with api-0.79, says §3
    /// excludes `-i` itself, not this prompt (review round 2, FINDING 4). Measured
    /// against the reference with stdin a pty (`mv-review/prompts.py`): GNU answers
    /// `mv: replace 'ro', overriding mode 0444 (r--r--r--)? `, and to `n` it leaves
    /// `ro` and exits 1; this applet replaced it silently with exit 0.
    ///
    /// The `I_ASK_USER` half of the reference's test cannot be reached here: `parse`
    /// refuses `-i`/`--interactive` (card §3).
    fn abandon_move(&mut self, dst: &Path, dst_name: &Path, dm: &FileMeta) -> bool {
        if matches!(self.a.interactive, Interactive::No | Interactive::Skip) {
            return true;
        }
        if self.a.interactive != Interactive::Unspecified || !self.a.stdin_tty {
            return false;
        }
        if self.writable_destination(dst, dm) {
            // The name can be written: `mv` without `-i` says nothing and replaces it.
            return false;
        }
        // copy.c:2075: ask, and `yesno()` answers.
        !self.overwrite_ok(dst_name, dst, dm)
    }

    /// `writable_destination` (copy.c:1979-1985): a **symbolic link** counts as writable
    /// whatever its own mode says (`S_ISLNK (mode)`: what would be written is the link
    /// entry, not what it points at); a user who can write any file at all
    /// (`can_write_any_file()`: root) answers yes; otherwise `faccessat (…, W_OK,
    /// AT_EACCESS)`, which is what [`AuthFs::access`] gives for the ids a stage runs
    /// with (`crates/gvnix-applet-api/src/fs.rs:416`, api-0.42). `applets/rm/src/run.rs
    /// :600-622` (`write_protected`) is the same shape, and the two gaps that
    /// `access` cannot express — `EROFS` reported instead of a prompt, and a name past
    /// `PATH_MAX` — are that applet's CONTRACT_REQUEST §4, not something this applet
    /// can answer.
    fn writable_destination(&self, dst: &Path, dm: &FileMeta) -> bool {
        dm.kind == FileKind::Symlink || self.privileged || self.at(dst).access(Access::Write)
    }

    /// `overwrite_ok` (copy.c:1987-2013): the question, then [`ask`]. For a move —
    /// `x->move_mode` is true (`mv.c:131`) — the unwritable form is
    /// `%s: replace %s, overriding mode %04lo (%s)? `, with the mode printed by GNU's
    /// `strmode` (copy.c:1994-1996) and its file-type column dropped (`&perms[1]`,
    /// copy.c:2004);
    /// the `%s: overwrite %s? ` form belongs to `-i` and is unreachable here, kept
    /// because this function is the reference's.
    fn overwrite_ok(&mut self, dst_name: &Path, dst: &Path, dm: &FileMeta) -> bool {
        let prog = crate::Mv::META.name;
        let text = if self.writable_destination(dst, dm) {
            format!(
                "{prog}: overwrite {nm}? ",
                prog = prog,
                nm = q(dst_name.as_os_str()),
            )
        } else {
            let m = dm.mode.unwrap_or(0) & CHMOD_MODE_BITS;
            format!(
                "{prog}: replace {nm}, overriding mode {mo:04o} ({ps})? ",
                prog = prog,
                nm = q(dst_name.as_os_str()),
                mo = m,
                ps = strmode(m),
            )
        };
        self.ask(&text)
    }

    /// `yesno()` (`lib/yesno.c:31-63`): the question goes to the error port with no
    /// newline, and the port is flushed so it is visible while the stage waits; the
    /// answer is one line of the stage's stdin (`AppletMeta.inputs`, card §2's `in`),
    /// and yes is a line starting with `y` or `Y`. EOF, an empty line and a read error
    /// all mean no (`response_len <= 0`). `applets/rm/src/run.rs:594-613` reads it
    /// this way.
    fn ask(&mut self, question: &str) -> bool {
        // A failed write to the error port is the core's to report (04 §4); the C does
        // not look at `fprintf`'s result either.
        let _ = self.io.err().bytes(question.as_bytes());
        let _ = self.io.err().flush();
        {
            let inp = self.io.input(0);
            let mut it = inp.lines(b'\n');
            match it.next_line() {
                Some(Ok(l)) => matches!(l.first(), Some(b'y') | Some(b'Y')),
                // EOF, or an empty buffer at EOF, and a read error
                _ => false,
            }
        }
    }

    /// `same_file_ok` (`copy.c:1738-1977`) in mv's configuration: `DEREF_NEVER`, no
    /// backups, no `--link`/`--symbolic-link`. True means "these are different files,
    /// go on"; false means the caller reports `… and … are the same file`.
    fn same_file_ok(&self, src: &Path, sm: &FileMeta, dst: &Path, dm: &FileMeta) -> bool {
        let same = same_identity(sm, dm);
        if sm.kind == FileKind::Symlink && dm.kind == FileKind::Symlink {
            // copy.c:1767-1792: two symlinks under distinct names are fine — unless they
            // are two *names for one symlink entry* (`ln -s f s; ln s h`), which a rename
            // would collapse; and the same name is a rename onto itself. Measured with the
            // reference: `mv s h` answers `s and h are the same file`.
            if same_name(src.as_os_str(), dst.as_os_str()) || same {
                return false;
            }
            return true;
        }
        if dm.kind == FileKind::Symlink {
            // copy.c:1880-1885: in move mode the destination link is removed by the
            // rename, so this is fine (measured: `mv a dl` with `dl -> nowhere`).
            return true;
        }
        if same && 1 < dm.nlink.unwrap_or(1) && !same_name(src.as_os_str(), dst.as_os_str()) {
            // copy.c:1887-1893: distinct hard links to one inode — mv would lose data.
            return false;
        }
        if sm.kind != FileKind::Symlink && dm.kind != FileKind::Symlink {
            return !same;
        }
        // copy.c:1925-1944: moving a symlink onto a hard-linked destination is allowed
        // unless the destination is the link's own referent.
        if sm.kind == FileKind::Symlink
            && 1 < dm.nlink.unwrap_or(1)
            && let Ok(t) = self.ctx.fs().canonicalize(src, CanonMode::Existing)
        {
            return !same_name(t.as_os_str(), dst.as_os_str());
        }
        // copy.c:1946-1965: compare what both names refer to with the links followed.
        match (self.followed(src, sm), self.followed(dst, dm)) {
            (Some(a), Some(b)) => a != b,
            _ => true,
        }
    }

    fn followed(&self, p: &Path, m: &FileMeta) -> Option<(u64, u64)> {
        if m.kind != FileKind::Symlink {
            return m.identity();
        }
        self.at(p).metadata(true).ok()?.identity()
    }

    // ---- attributes ---------------------------------------------------------------

    /// The source's `user.*` attributes on the copy, after the owner and before the mode
    /// (copy.c:3279-3283). `mv` has
    /// `preserve_xattr` without `require_preserve_xattr` (mv.c:140-143): a file system without
    /// attributes is silent, any other refusal is said, and the move succeeds either way.
    fn copy_xattrs(
        &mut self,
        attrs: io::Result<Vec<(Vec<u8>, Vec<u8>)>>,
        set: impl Fn(&[u8], &[u8]) -> io::Result<()>,
    ) {
        let Ok(attrs) = attrs else {
            return;
        };
        for (name, value) in attrs {
            if !name.starts_with(b"user.") {
                continue;
            }
            if let Err(e) = set(&name, &value) {
                if matches!(e.errno(), Some(ENOTSUP | ENODATA)) {
                    return;
                }
                let n = q(&os_from_bytes(&name));
                self.warn(&format!("setting attribute {n} for {n}"), &e);
            }
        }
    }

    fn preserve_times(&mut self, dst_name: &Path, to: To, sm: &FileMeta) {
        // copy.c:3248-3261: the source's atime and mtime, a link's own for a link. A refusal
        // is reported as a line and does not fail the entry.
        if let Err(e) = to.set_times(sm) {
            self.warn(
                &format!("preserving times for {}", q(dst_name.as_os_str())),
                &e,
            );
        }
    }

    /// The source's ownership, and with it the answer for the mode that follows.
    fn preserve_owner(&mut self, dst_name: &Path, to: To, sm: &FileMeta, site: ChownSite) -> bool {
        // `preserve_ownership = true` (`mv.c:134`), so the source's ids are always
        // asked for.
        let (Some(uid), Some(gid)) = (sm.uid, sm.gid) else {
            return true;
        };
        self.set_owner(dst_name, to, uid, gid, site)
    }

    /// `set_owner` (`copy.c:896-966`) in the one form both paths need: the chown of
    /// a destination, and whether it worked. The call is made on what is held, where the
    /// reference goes by name for all but a file (copy.c:943-955). A refusal with `EPERM` or
    /// `EINVAL` is retried with the group alone and that attempt ignored, as `set_owner`
    /// does (copy.c:934-941 for the handle, 947-954 for the path) while keeping the
    /// first errno for the judgement that follows. `false` is GNU's `0`: the ownership
    /// is left as the system made it and the special bits of the mode that follows are
    /// dropped (copy.c:1645-1658 for a file, copy.c:3264-3277 for a directory —
    /// FINDING 3 of review round 2, measured by `mv-review/setuid.sh`: the reference
    /// leaves a root-owned 4755/2755/6755 file at 755/755/755 for a mover who is not
    /// root, while this applet kept the setuid bit and made the file setuid *them*). That
    /// half is now pinned without a second user as well: a refusal needs only a group
    /// this process may not give a file to (group 0 for an ordinary user), which the
    /// tests of review round 3 make at both call sites. GNU's `-1` — fail the entry —
    /// needs `require_preserve`, which `mv.c:143` sets false, so it is not reachable
    /// here. `site` selects which of the reference's two messages a caller stands
    /// for, and with it whether the name is quoted (see [`ChownSite`]).
    fn set_owner(&mut self, dst_name: &Path, to: To, uid: u32, gid: u32, site: ChownSite) -> bool {
        let e = match to.set_owner(Some(uid), Some(gid)) {
            Ok(()) => return true,
            Err(e) => e,
        };
        if matches!(e.errno(), Some(EPERM) | Some(EINVAL)) {
            let _ = to.set_owner(None, Some(gid));
        }
        if !self.chown_failure_ok(&e) {
            // The block exists twice in the reference and the two copies differ
            // exactly where this line puts a name: `set_owner`'s own (copy.c:957-963)
            // prints `quoteaf (dst_name)`, which is the form a file's and a directory's
            // refusal take, while the symbolic-link block (copy.c:3185-3186) passes
            // `dst_name` raw. Measured with `docker run --rm --cap-drop CHOWN` on the
            // reference image (item 4 of review round 3): GNU answers
            // `failed to preserve ownership for '/x/f'` and `'/x/dir'` for a file and a
            // directory, and `failed to preserve ownership for /x/l` for a link; quote
            // where it quotes, keep the raw name where it keeps one.
            let name = match site {
                ChownSite::SetOwner => q(dst_name.as_os_str()),
                ChownSite::SymbolicLink => String::from_utf8_lossy(&bytes(dst_name)).into_owned(), // lint: allow(lossy) copy.c:3186 prints the raw name
            };
            self.warn(
                &format!("failed to preserve ownership for {name}", name = name),
                &e,
            );
        }
        false
    }

    /// `chown_failure_ok` (`copy.c:3456-3464`): whether a failed chown may be ignored
    /// — `EPERM` or `EINVAL` for a process without chown privileges (`x->chown_privileges
    /// ` is `geteuid () == ROOT_UID` at copy.c:3447, which is [`Mover::privileged`
    /// here]). GNU takes the thread's `errno`; here the error the chown returned is
    /// the parameter. Every chown this applet makes is judged here, once.
    fn chown_failure_ok(&self, e: &io::Error) -> bool {
        matches!(e.errno(), Some(EPERM) | Some(EINVAL)) && !self.privileged
    }

    // ---- output -------------------------------------------------------------------

    /// One `-v` move announcement: a row of the card's schema, rendered by
    /// `text::MvText` wherever rows become text (04 §9). On the text path the same bytes
    /// are written directly (04 §9.1) — one implementation, `MvText::line`.
    fn emit(&mut self, src: &Path, dst: &Path, op: &str) -> Result<(), RunError> {
        if self.io.out().renders_text() {
            let b = crate::text::MvText::line(&bytes(src), &bytes(dst), op);
            if self.io.out().bytes(&b) == Flow::Stop {
                self.stopped = true;
            }
            return Ok(());
        }
        let flow = self
            .io
            .out()
            .row()
            .set(MV::SRC, value(src))
            .set(MV::DST, value(dst))
            .set(MV::OP, Value::from(op))
            .emit();
        if flow == Flow::Stop {
            self.stopped = true;
        }
        Ok(())
    }

    /// A `-v` line that is not a row of the schema — `created directory`, `removed …`.
    /// See `text.rs` and NOTES.md.
    fn out(&mut self, b: &[u8]) -> Result<(), RunError> {
        if self.io.out().bytes(b) == Flow::Stop {
            self.stopped = true;
        }
        Ok(())
    }

    /// `<prog>: <message>: <strerror>` with the errno and code on the record (04 §8).
    fn err(&mut self, p: &Path, message: &str, e: &io::Error) {
        let m = format!("{message}: {}", error_text(e));
        self.io
            .err_record(ErrRecord::new(crate::Mv::META.name, &m).path(p).io(e));
    }

    /// One of the three attributes the copy could not put on the destination: GNU's
    /// `error (0, errno, …)` for `preserving times for` (copy.c:1632-1640 and
    /// copy.c:3256-3261), `failed to preserve ownership for` (copy.c:957-963, and
    /// the symbolic link's own at copy.c:3185-3186) and `preserving permissions for`
    /// (`lib/copy-acl.c:52-54`, reached from copy.c:1672-1677 and copy.c:3290-3295).
    /// None of the three fails the entry —
    /// `require_preserve` is false for mv (`mv.c:143`) — so the reference prints the
    /// line, moves the file, and `mv.c:555` exits 0.
    ///
    /// The line therefore goes to the error port directly, and **not** as an
    /// `ErrRecord`: a record sets the stage status to 1 by contract
    /// (`crates/gvnix-applet-api/src/stage.rs:393-413`), and before 0.1.1 the move exited 1
    /// where the reference exits 0. `applets/ls/src/run.rs:784`, `applets/du/src/run.rs:1059-1063`
    /// and `applets/sha256sum/src/run.rs:494-500` (`warning`) write such lines the same
    /// way. The output port is flushed first because glibc's `error()` does — the reason
    /// [`StageIo::err_record`] flushes it too — so the line follows the `-v` output that
    /// came before it. Every other diagnostic of a move stays a record: those all belong
    /// to an entry that does fail.
    fn warn(&mut self, message: &str, e: &io::Error) {
        let _ = self.io.out().flush();
        let _ = self.io.err().line(
            format!(
                "{prog}: {message}: {why}",
                prog = crate::Mv::META.name,
                message = message,
                why = error_text(e),
            )
            .as_bytes(),
        );
        let _ = self.io.err().flush();
    }

    /// A diagnostic with no I/O error behind it — GNU's `error (0, 0, …)`.
    fn msg(&mut self, message: &str) {
        self.io
            .err_record(ErrRecord::new(crate::Mv::META.name, message));
    }
}

// ---- path and name helpers, mirroring gnulib -----------------------------------------

/// GNU's `strmode` of a mode without its file-type column: the nine permission
/// characters `ls -l` prints, which `overwrite_ok` embeds as `&perms[1]`
/// (copy.c:1994-1996 and 2004). `s`/`S` for a setuid bit with and without the owner's
/// execute, `t`/`T` for a sticky bit; the same port as
/// `applets/chmod/src/upstream/chmod.rs:28-62` (`display_permissions_unix`), which
/// upstream builds from the same uutils function.
fn strmode(mode: u32) -> String {
    let mut out = String::new();
    for (r, w, x, special, on, bare) in [
        (0o400, 0o200, 0o100, 0o4000, "s", "S"),
        (0o040, 0o020, 0o010, 0o2000, "s", "S"),
        (0o004, 0o002, 0o001, 0o1000, "t", "T"),
    ] {
        out += if mode & r != 0 { "r" } else { "-" };
        out += if mode & w != 0 { "w" } else { "-" };
        out += if mode & x != 0 {
            if mode & special != 0 { on } else { "x" }
        } else if mode & special != 0 {
            bare
        } else {
            "-"
        };
    }
    out
}

/// `copy.c:1491-1495`: "Improve quality of diagnostic when a nonexistent dst_name
/// ends in a slash and open fails with errno == EISDIR." A trailing slash asks for a
/// directory component, and when the name before it is not one, `Is a directory` is
/// not the truth: GNU answers `Not a directory` (FINDING 5b of review round 2,
/// `mv f X/nope/` across devices, case 16 of `mv-review/xerr.sh`).
fn open_diagnosis(dst_name: &Path, e: io::Error) -> io::Error {
    let b = bytes(dst_name);
    if e.errno() == Some(EISDIR) && !b.is_empty() && b.last().is_some_and(|&b| is_slash(b)) {
        return io::Error::from_errno(ENOTDIR);
    }
    e
}

/// The mode a copy is given (`copy.c:1672-1677`, `copy.c:3290-3295`): `src_mode`, with
/// `S_ISUID | S_ISGID | S_ISVTX` taken off when `set_owner` answered 0 (copy.c:1654-1656
/// and 3273-3275). Pure, so the decision is testable on its own — and, since review
/// round 3, testable where it is used: a refused chown needs no second user, only a
/// group this process may not give a file to. `mv-review/setuid.sh` is the case with
/// another user's file, which is what makes it run in the reference container
/// (review round 2, FINDING 3).
fn mode_after_owner(mode: u32, owner_set: bool) -> u32 {
    if owner_set {
        return mode;
    }
    mode & !SPECIAL_BITS
}

/// The destination of a move. `copy.c:2217` uses `.` for the syscalls when the operand
/// is empty, while the messages keep the empty name (measured: `mv a ""` answers
/// `cannot overwrite directory '' with non-directory`).
fn op_name(dst: &OsString) -> OsString {
    if dst.as_encoded_bytes().is_empty() {
        OsString::from(".")
    } else {
        dst.clone()
    }
}

fn path(s: &OsString) -> PathBuf {
    PathBuf::from(s)
}

fn path_of_bytes(b: &[u8]) -> PathBuf {
    crate::platform::path_from_bytes(b)
}

fn bytes(p: &Path) -> Vec<u8> {
    p.as_os_str().as_encoded_bytes().to_vec()
}

fn value(p: &Path) -> Value {
    Value::from_bytes(p.as_os_str().as_encoded_bytes())
}

fn raw(v: Option<i32>, or: i32) -> i32 {
    v.unwrap_or(or)
}

fn no() -> Done {
    Done {
        ok: false,
        renamed: false,
    }
}

/// GNU's `quoteaf`: every file name in a diagnostic and in the `-v` output.
fn q(p: &OsStr) -> String {
    quote_name(p, QuoteStyle::ShellEscapeAlways)
}

/// GNU's `quote()`, which is **not** `quoteaf()`: one diagnostic of the copy spells a
/// name that way, the mode the destination could not take — `copy_acl` writes it with
/// `quote (dst_name)` (`lib/copy-acl.c:54`). `QuoteStyle::Locale` is the core's port
/// of that style (`crates/gvnix-applet-api/src/quote.rs:19-21` and `:39`; `quote_arg`
/// at `:52-56` uses it for arguments): `‘x’` in a UTF-8 locale, `'x'` in the C one,
/// and unquoted where the shell needs nothing — where `q` always quotes and answers
/// `$'…'` for a control byte.
fn ql(p: &OsStr) -> String {
    quote_name(p, QuoteStyle::Locale)
}

/// An `OsString` from raw path bytes (the encoding question lives in `platform/`, 04 §6).
fn os_from_bytes(b: &[u8]) -> OsString {
    path_of_bytes(b).into_os_string()
}

fn same_identity(a: &FileMeta, b: &FileMeta) -> bool {
    match (a.identity(), b.identity()) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

/// gnulib's `same_nameat` (lib/same-name.c): do these two names spell the same directory
/// entry? Lexically — `./` and repeated slashes are ignored, `..` is a name like any
/// other, and no link is followed.
fn same_name(a: &OsStr, b: &OsStr) -> bool {
    fn parts(s: &OsStr) -> Vec<&[u8]> {
        s.as_encoded_bytes()
            .split(|&c| is_slash(c))
            .filter(|p| !p.is_empty() && *p != b".")
            .collect()
    }
    parts(a) == parts(b)
}

/// `ISSLASH`: `/`, and `\` on Windows.
fn is_slash(b: u8) -> bool {
    std::path::is_separator(b.into())
}

/// `last_component` (lib/basename-lgpl.c:29-50): the start of the last name, *with* its
/// trailing slashes.
fn last_component(b: &[u8]) -> Vec<u8> {
    let mut start = 0;
    while start < b.len() && is_slash(b[start]) {
        start += 1;
    }
    let mut base = start;
    let mut last_was_slash = false;
    for (i, &c) in b.iter().enumerate().skip(start) {
        if is_slash(c) {
            last_was_slash = true;
        } else if last_was_slash {
            base = i;
            last_was_slash = false;
        }
    }
    b[base..].to_vec()
}

/// `base_len` (lib/basename-lgpl.c:52-69): a name's length without its trailing
/// slashes; a run of slashes is the root, length 1.
fn base_len(b: &[u8]) -> usize {
    let mut len = b.len();
    while 1 < len && is_slash(b[len - 1]) {
        len -= 1;
    }
    len
}

/// `strip_trailing_slashes` (lib/stripslash.c:31-45): cut the trailing slashes off the
/// last component; `"///"` becomes `"/"`, `"a/b/"` becomes `"a/b"`.
fn strip_trailing_slashes(b: &[u8]) -> Vec<u8> {
    let last = last_component(b);
    // the offset of the last component within `b`; `last_component` returns "" for a
    // file system root, which is kept as `/` ("we need to turn \"///\" into \"/\"").
    let base = if last.is_empty() {
        0
    } else {
        b.len() - last.len()
    };
    let lim = base + base_len(&b[base..]);
    b[..lim].to_vec()
}

/// `file_name_concat` (lib/filenamecat-lgpl.c:48-90): DIR without its trailing slashes,
/// then `/` when needed, then BASE. An empty DIR yields BASE; a DIR that is a root and a
/// BASE that starts with `/` are separated by `./`.
fn file_name_concat(dir: &OsString, base: &[u8]) -> (OsString, Vec<u8>) {
    let d = dir.as_encoded_bytes();
    // `dirbase = last_component (dir); dirlen = dirbase - dir + base_len (dirbase)`:
    // DIR with its trailing slashes cut, and a run of slashes kept as it stands.
    let last = last_component(d);
    let dirlen = (d.len() - last.len()) + base_len(&last);
    let mut out = Vec::with_capacity(dirlen + 1 + base.len());
    out.extend_from_slice(&d[..dirlen]);
    let base_slash = base.first().is_some_and(|&b| is_slash(b));
    if 0 < base_len(&last) && !out.last().is_some_and(|&b| is_slash(b)) && !base_slash {
        out.extend_from_slice(gvnix_applet_api::joint(&out).as_bytes());
    } else if base_len(&last) == 0 && base_slash {
        // `DIR` is a file system root and `BASE` starts with a slash: a `.` between them
        // (lib/filenamecat-lgpl.c:61-69).
        out.push(b'.');
    }
    let rel_start = out.len();
    out.extend_from_slice(base);
    let rel = strip_trailing_slashes(&out[rel_start..]).to_vec();
    (os_from_bytes(&out), rel)
}

/// DIR/NAME, for the recursive walk.
fn join(dir: &Path, name: &OsStr) -> PathBuf {
    let mut b = bytes(dir);
    if !b.is_empty() {
        b.extend_from_slice(gvnix_applet_api::joint(&b).as_bytes());
    }
    b.extend_from_slice(name.as_encoded_bytes());
    path_of_bytes(&b)
}

/// `utimecmpat (dst, &dst_sb, &src_sb, options) >= 0` — the destination is not older
/// than the source, so `--update` leaves it alone (`copy.c:2353-2372`). Times equal
/// count as "not older" (the reference does nothing for `mv -u` between two files made
/// in the same second; measured).
/// `UTIMECMP_TRUNCATE_SOURCE` applies when the two are on different devices
/// (`copy.c:2358-2363`): the source's time is then compared at the destination's
/// resolution.
fn dst_not_older(dm: &FileMeta, sm: &FileMeta) -> bool {
    let (Some(d), Some(s)) = (dm.mtime, sm.mtime) else {
        return false; // nothing to compare: go on and replace, as the C code's `0 <=` would
    };
    let gran = if dm.dev == sm.dev {
        1
    } else if d % 1_000_000_000 == 0 {
        1_000_000_000
    } else {
        1
    };
    let s = s - s.rem_euclid(gran);
    s <= d
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::{run, run_env};
    use std::os::unix::fs::PermissionsExt;

    /// A scratch directory of our own, with absolute paths, so the test does not care
    /// what the process working directory is (as in `applets/mkdir/src/lib.rs:110`).
    /// Named with the process id so a parallel test process cannot collide with it.
    ///
    /// It is a **guard**, not a name: `Drop` takes the tree down, so a test that fails
    /// half way leaves nothing behind. The mv review round 1 counted 413
    /// `/tmp/gvnix-mv-unit-*` directories left by 26 runs of these tests, because `dir`
    /// only ever created the directory, and 74 `/dev/shm/gvnix-mv-unit-*` from the
    /// cross-device helper below. `chmod -R u+rwx` comes first because these tests make
    /// directories `000`, `555` and `750`, which `remove_dir_all` cannot walk — 21 of
    /// the 95 `/dev/shm/gvnix-mv-test-*` directories the ported suite left behind were
    /// exactly that shape, and their `Drop` ignored the failure. A failed removal is
    /// printed, never dropped silently: a leftover has to show up in the log.
    struct Scratch(PathBuf);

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
            chmod_rwx(&self.0);
            if let Err(e) = std::fs::remove_dir_all(&self.0) {
                eprintln!("mv test: left {} behind: {e}", self.0.display());
            }
        }
    }

    /// `chmod -R u+rwx`, parent first, so an unreadable directory is opened up before
    /// anything below it is visited (the shape `applets/rm/src/run.rs:1148-1166` uses).
    /// Only **directories** are changed: `set_permissions` follows a symbolic link, so
    /// chmodding one would change the mode of a file outside the scratch — this test
    /// suite makes links to `/dev/shm` and to its own tree (`ln -s "$x" X` is one of
    /// the ported fixtures), and a plain file's mode never stops `remove_dir_all`
    /// (review round 2, not-blocking item).
    fn chmod_rwx(d: &Path) {
        let mut stack = vec![d.to_path_buf()];
        while let Some(p) = stack.pop() {
            let _ = std::fs::set_permissions(&p, PermissionsExt::from_mode(0o700));
            if let Ok(rd) = std::fs::read_dir(&p) {
                for e in rd.flatten() {
                    let q = e.path();
                    if e.file_type().is_ok_and(|t| t.is_dir()) {
                        stack.push(q);
                    }
                }
            }
        }
    }

    fn dir(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("gvnix-mv-unit-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        std::fs::set_permissions(&d, PermissionsExt::from_mode(0o700)).expect("chmod scratch");
        Scratch(d)
    }

    fn s(p: impl AsRef<Path>) -> String {
        p.as_ref().to_str().expect("utf-8 path").to_string()
    }

    fn touch(d: impl AsRef<Path>, name: &str, content: &str) -> PathBuf {
        let p = d.as_ref().join(name);
        if let Some(par) = p.parent() {
            std::fs::create_dir_all(par).expect("parent");
        }
        std::fs::write(&p, content).expect("write");
        p
    }

    fn mkdir(d: impl AsRef<Path>, name: &str) -> PathBuf {
        let p = d.as_ref().join(name);
        std::fs::create_dir_all(&p).expect("mkdir");
        p
    }

    fn text(b: &[u8]) -> String {
        String::from_utf8_lossy(b).into_owned()
    }

    fn err_of(code: u8, stderr: &[u8]) -> String {
        format!("exit {code}: {}", text(stderr))
    }

    /// The plain rename: the file is at the destination and gone from the source, and
    /// nothing is printed.
    #[test]
    fn renaming_a_file_moves_it() {
        let d = dir("rename");
        let a = touch(&d, "a", "one\n");
        let b = d.join("b");
        let o = run::<crate::Mv>(&[&s(&a), &s(&b)], b"");
        assert_eq!(o.code, 0, "{}", err_of(o.code, &o.stderr));
        assert_eq!(o.stdout, b"");
        assert!(!a.exists(), "the source is gone");
        assert_eq!(std::fs::read(&b).expect("dest"), b"one\n");
    }

    /// `-v` on the text path and on the rows path print the same bytes (04 §9.1, G4's
    /// `[rows path]` pass).
    #[test]
    fn the_verbose_line_is_the_same_on_both_paths() {
        for force_rows in [false, true] {
            let d = dir("verbose");
            let a = touch(&d, "a", "one\n");
            let dst = mkdir(&d, "d");
            let (ap, dp) = (s(&a), s(&dst));
            let args = [ap.as_str(), dp.as_str(), "-v"];
            let o = if force_rows {
                run_env::<crate::Mv>(&args, b"", &[("GVNIX_TEST_FORCE_ROWS", "1")])
            } else {
                run::<crate::Mv>(&args, b"")
            };
            assert_eq!(o.code, 0, "{}", err_of(o.code, &o.stderr));
            assert_eq!(
                text(&o.stdout),
                format!("renamed '{}' -> '{}/a'\n", s(&a), s(&dst)),
                "force_rows = {force_rows}"
            );
            assert!(dst.join("a").is_file());
        }
    }

    /// `-t DIR`, `-T`, and several sources in one run.
    #[test]
    fn target_directory_and_no_target_directory() {
        let d = dir("t-T");
        let a = touch(&d, "a", "one\n");
        let b = touch(&d, "b", "two\n");
        let dst = mkdir(&d, "dst");
        let o = run::<crate::Mv>(&["-t", &s(&dst), &s(&a), &s(&b)], b"");
        assert_eq!(o.code, 0, "{}", err_of(o.code, &o.stderr));
        assert_eq!(std::fs::read(dst.join("a")).expect("a"), b"one\n");
        assert_eq!(std::fs::read(dst.join("b")).expect("b"), b"two\n");

        // `-T` refuses a directory destination
        let c = touch(&d, "c", "three\n");
        let o = run::<crate::Mv>(&["-vT", &s(&c), &s(&dst)], b"");
        assert_eq!(o.code, 1);
        assert_eq!(
            text(&o.stderr),
            format!(
                "mv: cannot overwrite directory '{}' with non-directory\n",
                s(&dst)
            )
        );
        assert!(c.exists(), "nothing moved");
    }

    /// `-n` leaves the destination alone and says so; `--update=none` is silent and
    /// succeeds.
    #[test]
    fn no_clobber_and_update_none() {
        for (flag, want_code, want_err) in [("-n", 1, "not replacing"), ("--update=none", 0, "")] {
            let d = dir("skip");
            let a = touch(&d, "a", "new\n");
            let dst = mkdir(&d, "d");
            let kept = touch(&d, "d/a", "old\n");
            let o = run::<crate::Mv>(&[flag, "-v", &s(&a), &s(&dst)], b"");
            assert_eq!(o.code, want_code, "{flag}");
            assert_eq!(o.stdout, b"", "{flag}");
            let e = text(&o.stderr);
            assert_eq!(
                e.starts_with(&format!("mv: {want_err}")),
                !want_err.is_empty(),
                "{e}"
            );
            assert!(a.exists(), "{flag}: the source stays");
            assert_eq!(std::fs::read(&kept).expect("kept"), b"old\n", "{flag}");
        }
    }

    /// `-u` compares modification times: an older destination is replaced, a newer one is
    /// not, and nothing is printed for the skip.
    #[test]
    fn update_compares_times() {
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(946_684_800);
        let new = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_577_836_800);
        for (src_time, dst_time, moved) in [(old, new, false), (new, old, true)] {
            let d = dir("update");
            let a = touch(&d, "a", "src\n");
            let dst = mkdir(&d, "d");
            let da = touch(&d, "d/a", "dst\n");
            set_mtime(&a, src_time);
            set_mtime(&da, dst_time);
            let o = run::<crate::Mv>(&["-u", "-v", &s(&a), &s(&dst)], b"");
            assert_eq!(o.code, 0, "{}", err_of(o.code, &o.stderr));
            assert_eq!(
                (a.exists(), da.is_file()),
                (!moved, true),
                "moved = {moved}"
            );
            if moved {
                assert_eq!(std::fs::read(&da).expect("replaced"), b"src\n");
            } else {
                assert_eq!(std::fs::read(&da).expect("kept"), b"dst\n");
                assert_eq!(o.stdout, b"");
            }
        }
    }

    fn set_mtime(p: &Path, t: std::time::SystemTime) {
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(p)
            .expect("open for times");
        f.set_times(std::fs::FileTimes::new().set_modified(t))
            .expect("utimensat");
    }

    /// Card §7 pitfall 1, and the "same file" detection of two spellings of one name.
    #[test]
    fn moving_a_directory_into_itself_is_an_error() {
        let d = dir("into-self");
        let x = mkdir(&d, "x");
        let o = run::<crate::Mv>(&[&s(&x), &format!("{}/new", s(&x))], b"");
        assert_eq!(o.code, 1);
        assert_eq!(
            text(&o.stderr),
            format!(
                "mv: cannot move '{}' to a subdirectory of itself, '{}/new'\n",
                s(&x),
                s(&x)
            )
        );
        assert!(x.is_dir());
    }

    #[test]
    fn the_same_name_twice_is_not_a_move() {
        let d = dir("same");
        let a = touch(&d, "a", "one\n");
        let o = run::<crate::Mv>(&[&s(&a), &s(&a)], b"");
        assert_eq!(o.code, 1);
        assert_eq!(
            text(&o.stderr),
            format!("mv: '{}' and '{}' are the same file\n", s(&a), s(&a))
        );
        assert!(a.exists());
        // two hard links to one inode are refused as well (copy.c:1887-1893)
        let b = d.join("b");
        std::fs::hard_link(&a, &b).expect("hard link");
        let o = run::<crate::Mv>(&[&s(&a), &s(&b)], b"");
        assert_eq!(o.code, 1);
        assert_eq!(
            text(&o.stderr),
            format!("mv: '{}' and '{}' are the same file\n", s(&a), s(&b))
        );
    }

    /// A missing source is named as written, and a run of several sources reports each
    /// one and still does the others (GNU's per-operand loop).
    #[test]
    fn errors_are_per_operand() {
        let d = dir("per-operand");
        let dst = mkdir(&d, "d");
        let ok = touch(&d, "ok", "x\n");
        let o = run::<crate::Mv>(&["-v", &s(d.join("nope")), &s(&ok), "--", &s(&dst)], b"");
        assert_eq!(o.code, 1);
        assert_eq!(
            text(&o.stderr),
            format!(
                "mv: cannot stat '{}': No such file or directory\n",
                s(d.join("nope"))
            )
        );
        assert_eq!(
            text(&o.stdout),
            format!("renamed '{a}' -> '{b}/ok'\n", a = s(&ok), b = s(&dst))
        );
        // an empty operand: the kernel answers ENOENT, and so do we
        let o = run::<crate::Mv>(&["", "x"], b"");
        assert_eq!(o.code, 1);
        assert!(text(&o.stderr).contains("cannot stat '': No such file or directory"));
    }

    /// A destination directory that cannot be written: the rename fails with EACCES and
    /// the message names both names, as GNU's does.
    #[test]
    fn a_destination_directory_that_is_not_writable() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let d = dir("ro-dest");
            let f = touch(&d, "f", "one\n");
            let dst = mkdir(&d, "d");
            std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o555)).expect("chmod");
            let o = run::<crate::Mv>(&["-v", &s(&f), &s(&dst)], b"");
            assert_eq!(o.code, 1);
            assert_eq!(
                text(&o.stderr),
                format!(
                    "mv: cannot move '{}' to '{}/f': Permission denied\n",
                    s(&f),
                    s(&dst)
                )
            );
            std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o755)).ok();
        }
    }

    /// Two hard links of one inode: moved together they are renamed and stay one inode;
    /// as source and destination of one move they are the same file (copy.c:1885-1893).
    /// Measured against the reference: `mv -v -t d a/f a/g` renames both with `rc=0`,
    /// `mv -v a/f a/g` says "are the same file".
    #[test]
    fn two_hard_links_of_one_inode() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let d = dir("hardlink");
            let a = touch(&d, "f", "one\n");
            let b = d.join("g");
            std::fs::hard_link(&a, &b).expect("hard link");
            let dst = mkdir(&d, "d");
            let o = run::<crate::Mv>(&["-v", "-t", &s(&dst), &s(&a), &s(&b)], b"");
            assert_eq!(o.code, 0, "{}", err_of(o.code, &o.stderr));
            assert_eq!(
                text(&o.stdout),
                format!(
                    "renamed '{a}' -> '{d}/f'\nrenamed '{b}' -> '{d}/g'\n",
                    a = s(&a),
                    b = s(&b),
                    d = s(&dst)
                )
            );
            let (x, y) = (dst.join("f"), dst.join("g"));
            assert_eq!(
                std::fs::metadata(&x).expect("x").ino(),
                std::fs::metadata(&y).expect("y").ino(),
                "still one inode"
            );
            assert_eq!(
                std::fs::metadata(&x).expect("x").nlink(),
                2,
                "still two links"
            );
            assert!(!a.exists() && !b.exists(), "both names moved");

            // the same inode as the source and the destination of one move is refused
            let d = dir("hardlink2");
            let a = touch(&d, "f", "one\n");
            let b = d.join("g");
            std::fs::hard_link(&a, &b).expect("hard link");
            let o = run::<crate::Mv>(&["-v", &s(&a), &s(&b)], b"");
            assert_eq!(o.code, 1);
            assert_eq!(
                text(&o.stderr),
                format!(
                    "mv: '{a}' and '{b}' are the same file\n",
                    a = s(&a),
                    b = s(&b)
                )
            );
            assert!(a.exists() && b.exists(), "nothing moved");
        }
    }

    /// `--strip-trailing-slashes` moves the symlink itself, where the unstripped name
    /// reaches the directory it stands for (card §7 pitfall 3).
    #[test]
    fn a_trailing_slash_on_a_symlink_source() {
        #[cfg(unix)]
        {
            let d = dir("slash-link");
            let dd = mkdir(&d, "dd");
            std::fs::write(dd.join("f"), b"one\n").expect("write");
            let l = d.join("l");
            std::os::unix::fs::symlink("dd", &l).expect("symlink");
            let dst = mkdir(&d, "dst");
            let o = run::<crate::Mv>(&["-v", &format!("{}/", s(&l)), &s(&dst)], b"");
            assert_eq!(o.code, 1);
            assert!(
                text(&o.stderr).starts_with(&format!(
                    "mv: cannot move '{l}/' to '{dst}/l': ",
                    l = s(&l),
                    dst = s(&dst)
                )),
                "{}",
                text(&o.stderr)
            );
            // with the flag the link itself is moved, and it is still a link
            let o = run::<crate::Mv>(
                &[
                    "--strip-trailing-slashes",
                    "-v",
                    &format!("{}/", s(&l)),
                    &s(&dst),
                ],
                b"",
            );
            assert_eq!(o.code, 0, "{}", err_of(o.code, &o.stderr));
            assert_eq!(
                text(&o.stdout),
                format!("renamed '{l}' -> '{dst}/l'\n", l = s(&l), dst = s(&dst))
            );
            assert_eq!(
                std::fs::read_link(dst.join("l")).expect("still a link"),
                PathBuf::from("dd")
            );
        }
    }

    /// The card's §6 requirement, end to end: on a second device the source is **copied**
    /// with its mode and times and only then removed. Skipped where there is no second
    /// device (the same way upstream's cross-partition tests are guarded).
    #[test]
    fn cross_device_copy_keeps_mode_and_times_then_removes_the_source() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let Some(other) = other_fs() else {
                eprintln!("skip: no second file system here");
                return;
            };
            let d = dir("exdev");
            let a = touch(&d, "a", "payload\n");
            std::fs::set_permissions(&a, std::os::unix::fs::PermissionsExt::from_mode(0o604))
                .expect("chmod");
            let t = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(981_173_106);
            set_mtime(&a, t);
            let dest = other.join("a");
            let o = run::<crate::Mv>(&["-v", &s(&a), &s(&dest)], b"");
            assert_eq!(o.code, 0, "{}", err_of(o.code, &o.stderr));
            assert_eq!(
                text(&o.stdout),
                format!(
                    "copied '{a}' -> '{dest}'\nremoved '{a}'\n",
                    a = s(&a),
                    dest = s(&dest)
                )
            );
            assert!(!a.exists(), "the source was removed after the copy");
            let md = std::fs::metadata(&dest).expect("dest meta");
            assert_eq!(md.mode() & 0o7777, 0o604, "the mode is preserved");
            assert_eq!(md.mtime(), 981_173_106, "the mtime is preserved");
            assert_eq!(std::fs::read(&dest).expect("content"), b"payload\n");
        }
    }

    /// A directory moved to another device: the tree is created and copied, then the
    // source is removed depth-first, exactly in the order GNU's `rm` prints.
    #[test]
    fn cross_device_directory_copy_announces_like_gnu() {
        #[cfg(unix)]
        {
            let Some(other) = other_fs() else {
                eprintln!("skip: no second file system here");
                return;
            };
            let d = dir("exdev-dir");
            mkdir(&d, "s/sub/deep");
            touch(&d, "s/f", "one\n");
            touch(&d, "s/sub/g", "two\n");
            let dest = s(other.join("s"));
            let src = s(d.join("s"));
            let o = run::<crate::Mv>(&["-v", &src, &dest], b"");
            assert_eq!(o.code, 0, "{}", err_of(o.code, &o.stderr));
            assert_eq!(o.stderr, b"");
            // The shape of GNU's `-v` output for a copied tree (measured against the
            // reference in the container, `mv -v s /tmp/x`): every directory is announced by
            // `created directory` with its own name, every file by `copied 'src' -> 'dst'`,
            // and **all** of that comes before any `removed` line, because `mv` copies the
            // whole tree and only then calls `rm` over the source. Which entry comes first
            // within a directory is the file system's business (savedir sorts by `d_ino`), so
            // the lines are checked as a set, and the two phases by their order.
            let out = text(&o.stdout);
            let lines: Vec<&str> = out.lines().collect();
            let first_remove = lines
                .iter()
                .position(|l| l.starts_with("removed"))
                .expect("a removal line");
            assert!(
                lines[first_remove..]
                    .iter()
                    .all(|l| l.starts_with("removed")),
                "a copy line after a removal: {out}"
            );
            assert!(
                lines[..first_remove]
                    .iter()
                    .all(|l| l.starts_with("created directory") || l.starts_with("copied"))
            );
            for want in [
                format!("created directory '{dest}'"),
                format!("created directory '{dest}/sub'"),
                format!("created directory '{dest}/sub/deep'"),
                format!("copied '{src}/f' -> '{dest}/f'"),
                format!("copied '{src}/sub/g' -> '{dest}/sub/g'"),
                format!("removed '{src}/f'"),
                format!("removed directory '{src}/sub/deep'"),
                format!("removed directory '{src}/sub'"),
                format!("removed directory '{src}'"),
            ] {
                assert!(
                    lines.contains(&want.as_str()),
                    "missing {want:?} in:\n{out}"
                );
            }
            assert!(!d.join("s").exists(), "the source tree is gone");
            assert_eq!(std::fs::read(other.join("s/sub/g")).expect("g"), b"two\n");
        }
    }

    /// A second device for the two tests above: `/dev/shm` when it really is another one.
    /// A copied directory has to be writable by us while its contents are being
    /// written, and a source that cannot be removed leaves its parent directories
    /// alone — both are GNU's (`copy.c:2950-2972`, `src/remove.c:373-384`, 206), and
    /// both are measured here against a source directory `t` with mode 555. The whole
    /// output, error text and exit code included, is what the reference prints for the
    /// same fixture (`mv -v s /dev/shm/probe/`).
    #[test]
    fn an_unwritable_source_directory_is_left_where_it_is() {
        let Some(other) = other_fs() else {
            eprintln!("skip: no second file system here");
            return;
        };
        let d = dir("ro-dir");
        std::fs::create_dir_all(d.join("s/t")).expect("s/t");
        std::fs::write(d.join("s/t/f"), "in a read-only directory\n").expect("f");
        std::fs::write(d.join("s/g"), "g\n").expect("g");
        std::fs::set_permissions(
            d.join("s/t"),
            std::os::unix::fs::PermissionsExt::from_mode(0o555),
        )
        .expect("chmod 555");
        let src = s(d.join("s"));
        let dest = s(other.join("s"));
        let o = run::<crate::Mv>(&["-v", &src, &dest], b"");
        // No `chmod` back: the source keeps its 555 directory and the destination
        // gets one from the copy, and taking both trees down is what the `Scratch`
        // guards do (their `chmod_rwx` runs first, which is exactly what the
        // `/dev/shm/gvnix-mv-test-*` leftovers of the ported suite needed).
        assert_eq!(
            o.code,
            1,
            "stdout {} stderr {}",
            text(&o.stdout),
            text(&o.stderr)
        );
        // Every line the reference prints for this fixture is required, and in GNU's
        // two phases: all `created directory`/`copied` lines before any `removed` line
        // (`mv.c:229-241` runs `rm` once the copy has returned). The order *between* the
        // siblings `s/t` and `s/g` is not asserted, and cannot be: the copy walks a
        // directory in `d_ino` order (`copy.c:834`, `lib/savedir.h:34-41`), and which
        // of the two names gets the lower inode depends on what the file system had
        // free at the moment — measured on this host, with an untouched `/tmp` the
        // directory comes first (`t` = 137248004 < `g` = 137248006), while with the
        // other tests' scratch trees removed by their guards `g` comes first. The
        // reference sorts by the same number, so it answers whichever way the file
        // system goes; pinning it would pin `/tmp`, not `mv`. Same reasoning as the
        // set-and-phase check in `cross_device_directory_copy_announces_like_gnu`.
        let out = text(&o.stdout);
        let lines: Vec<&str> = out.lines().collect();
        for want in [
            format!("created directory '{dest}'"),
            format!("created directory '{dest}/t'"),
            format!("copied '{src}/t/f' -> '{dest}/t/f'"),
            format!("copied '{src}/g' -> '{dest}/g'"),
            format!("removed '{src}/g'"),
        ] {
            assert!(
                lines.contains(&want.as_str()),
                "missing {want:?} in:\n{out}"
            );
        }
        assert_eq!(lines.len(), 5, "an extra line: {out}");
        let first_remove = lines
            .iter()
            .position(|l| l.starts_with("removed"))
            .expect("a removal line");
        assert!(
            lines[first_remove..]
                .iter()
                .all(|l| l.starts_with("removed")),
            "a copy line after a removal: {out}"
        );
        assert!(
            lines[..first_remove]
                .iter()
                .all(|l| l.starts_with("created directory") || l.starts_with("copied")),
            "a removal before the copies: {out}"
        );
        assert_eq!(
            text(&o.stderr),
            format!("mv: cannot remove '{src}/t/f': Permission denied\n")
        );
        // the copy went through (the new directory was widened while it was filled),
        // and the source tree is exactly as it was
        assert_eq!(
            std::fs::read(other.join("s/t/f")).expect("copied"),
            b"in a read-only directory\n"
        );
        assert!(d.join("s/t/f").exists(), "the source file is still there");
        assert!(
            d.join("s/t").is_dir(),
            "… and so is its parent: no `rmdir` was attempted for a directory whose contents survived, and none was printed for it (the two `ENOTEMPTY` lines the reference does not print are not ours either)"
        );
        let md = std::fs::metadata(other.join("s/t")).expect("dest dir");
        assert_eq!(
            std::os::unix::fs::MetadataExt::mode(&md) & 0o7777,
            0o555,
            "the widened mode is put back when the contents are in"
        );
    }

    /// A source directory the owner cannot even read (mode 000) is copied to another
    /// device and **keeps mode 000 at the destination**. The copy widens it to
    /// `mode | S_IRWXU` while its contents are written (`copy.c:2950-2972`) and the
    /// put-back runs on every exit from the directory, including the one where the
    /// listing failed: `copy_internal` does not return from `copy_dir`'s failure, it
    /// keeps going to the attribute block (`delayed_ok`, `copy.c:3246`, and the comment
    /// at 3236-3245 says why). Review round 1, FINDING 4: we left `X/u` at 700.
    /// Measured side by side on this host (`/usr/bin/mv`, 9.4 — `mv -v u X/`, `u` mode
    /// 000 holding `q`): the two print the same two lines and exit 1; the
    /// reference's `X/u` is mode 0, and so is ours now.
    #[test]
    fn an_unreadable_source_directory_keeps_its_mode() {
        let Some(other) = other_fs() else {
            eprintln!("skip: no second file system here");
            return;
        };
        let d = dir("mode-000");
        let u = d.join("u");
        std::fs::create_dir(&u).expect("u");
        let _ = std::fs::write(u.join("q"), "q\n");
        std::fs::set_permissions(&u, PermissionsExt::from_mode(0o000)).expect("chmod 000");
        let src = s(&u);
        let dest = s(other.join("u"));
        let o = run::<crate::Mv>(&["-v", &src, &dest], b"");
        assert_eq!(
            o.code,
            1,
            "stdout {} stderr {}",
            text(&o.stdout),
            text(&o.stderr)
        );
        assert_eq!(
            text(&o.stdout),
            format!("created directory '{dest}'\n", dest = dest),
            "the copy is announced, the listing is not",
        );
        assert_eq!(
            text(&o.stderr),
            format!("mv: cannot access '{src}': Permission denied\n", src = src),
        );
        let md = std::fs::metadata(other.join("u")).expect("the destination directory");
        assert_eq!(
            std::os::unix::fs::MetadataExt::mode(&md) & 0o7777,
            0o000,
            "the widened mode is put back even though no content could be listed",
        );
        assert!(
            &u.exists(),
            "the source is left, as the reference leaves it"
        );
    }

    /// A tree 1 500 directories deep, moved to another device: the copy walks it and
    /// the removal walks it back, without recursing. The reference does this
    /// `openat`-relative (`copy.c:2917`, `remove.c`), and a recursive version of our
    /// copy aborted with a stack overflow on the same tree (measured: GNU rc=0, ours
    /// SIGABRT), so the frame stacks in `pump_dirs`/`remove_tree` are pinned here.
    #[test]
    fn a_deep_tree_is_copied_and_removed_without_recursing() {
        let Some(other) = other_fs() else {
            eprintln!("skip: no second file system here");
            return;
        };
        let d = dir("deep");
        // 1 500 levels of `d`, then one file at the bottom: 2 characters a level, so
        // the absolute path stays inside `PATH_MAX` (which is a separate limit — the
        // reference goes past it with relative descriptors, we cannot: NOTES.md).
        let depth = 1500;
        let mut p = d.join("s");
        std::fs::create_dir_all(&p).expect("top");
        for _ in 0..depth {
            p = p.join("d");
            std::fs::create_dir(&p).expect("level");
        }
        std::fs::write(p.join("leaf"), "at the bottom\n").expect("leaf");
        let src = s(d.join("s"));
        let dest = s(other.join("s"));
        let o = run::<crate::Mv>(&["-v", &src, &dest], b"");
        assert_eq!(o.code, 0, "{}", err_of(o.code, &o.stderr));
        assert_eq!(o.stderr, b"");
        let mut at = other.join("s");
        for _ in 0..depth {
            at = at.join("d");
        }
        assert_eq!(
            std::fs::read(at.join("leaf")).expect("the leaf arrived"),
            b"at the bottom\n"
        );
        assert!(!d.join("s").exists(), "the source tree is gone");
        let out = text(&o.stdout);
        assert_eq!(out.matches("created directory").count(), depth + 1);
        assert_eq!(out.matches("removed directory").count(), depth + 1);
    }

    /// The removal phase may not be redirected out of the source tree: `t/a` is renamed
    /// away and a link `t/a -> ../victim` is put in its place while `a`'s files are
    /// being removed, and a walk that resolves the names by path goes through that
    /// link and empties `victim`. The reference cannot: its `rm` holds the directory
    /// open and unlinks through the descriptor (`lib/fts.c`), which is what
    /// `DirHandle` gives this (review round 1, FINDING 1). The same shape at a
    /// distance is what `mv-review/race.sh` measures — 20 000 files, three runs,
    /// every one of them leaving `victim` complete (`PR.md` shows the output);
    /// before the change the numbers were 7,023/20,000 and 6,360/20,000.
    ///
    /// Not a strict interleaving test — the swap can land outside the window, and then
    /// nothing is asked of it — but every interleaving leaves `victim` complete: either
    /// the walk holds `a` open, or `open_dir_at` refuses the link.
    #[test]
    fn a_source_directory_swapped_for_a_link_mid_removal_stays_in_the_tree() {
        let Some(other) = other_fs() else {
            eprintln!("skip: no second file system here");
            return;
        };
        const N: usize = 4000;
        let d = dir("swap-race");
        let a = d.join("t/a");
        let held = d.join("held");
        let victim = d.join("victim");
        std::fs::create_dir_all(&a).expect("t/a");
        std::fs::create_dir(&victim).expect("victim");
        for i in 0..N {
            std::fs::write(a.join(format!("f{i:05}")), b"x").expect("file");
            std::fs::write(victim.join(format!("f{i:05}")), b"x").expect("file");
        }
        // The swap, once a quarter of `t/a` is gone.
        let (a2, held2) = (a.clone(), held.clone());
        let swap = std::thread::spawn(move || {
            loop {
                let left = std::fs::read_dir(&a2).map(|r| r.count()).unwrap_or(0);
                if left == 0 {
                    return false; // the walk finished before the swap could be placed
                }
                if left <= N * 3 / 4 {
                    if std::fs::rename(&a2, &held2).is_err() {
                        return false;
                    }
                    return std::os::unix::fs::symlink("../victim", &a2).is_ok();
                }
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        });
        let src = s(d.join("t"));
        let dest = s(other.join("t"));
        let o = run::<crate::Mv>(&["-v", &src, &dest], b"");
        let swapped = swap.join().expect("the swap thread");
        assert_eq!(
            std::fs::read_dir(&victim).map(|r| r.count()).unwrap_or(0),
            N,
            "nothing of the link's target was taken{}",
            if swapped {
                ""
            } else {
                " (the swap missed its window; the walk was never redirected)"
            }
        );
        if swapped {
            assert_eq!(
                std::fs::read_dir(&held).map(|r| r.count()).unwrap_or(0),
                0,
                "the directory the walk entered is the one it emptied"
            );
            // Measured against the reference on the same fixture (`target/scratch
            // /swap.sh`): both print one line and leave `t` holding the link, because
            // the name `t/a` cannot be `rmdir`'d while it is a link.
            assert_eq!(o.code, 1);
            let want = format!("cannot remove '{}': Not a directory", s(d.join("t/a")));
            assert!(
                text(&o.stderr).contains(want.as_str()),
                "stderr {} stdout {}",
                text(&o.stderr),
                text(&o.stdout)
            );
            assert!(
                d.join("t").is_dir(),
                "the source root is left, silently: its child survived"
            );
        }
    }

    /// Review round 2, FINDING 1 (blocking, security), in the shape of
    /// `mv-review/dstrace.py`: an attacker keeps putting a symbolic link `dst -> victim`
    /// at the destination name, which the move unlinked before it copies
    /// (`copy.c:2869-2892`). The destination is **created** —
    /// `openat (…, O_WRONLY | O_CREAT | O_EXCL, …)` at copy.c:1455-1457 — so no
    /// file is ever opened through that link: the entry fails with `EEXIST`, reported
    /// as `cannot create regular file '…': File exists` because `x->move_mode` skips
    /// the dangling-symlink retry of copy.c:1460-1489. Measured on this host: the
    /// reference loses nothing of `victim` in 300 runs; the code of review round 1
    /// overwrote it 299 times (`PR.md` shows both lines).
    ///
    /// Not a strict interleaving test — the plant can land outside the window, and
    /// then nothing is asked of it — but `victim` is intact in every interleaving.
    #[test]
    fn a_link_planted_at_the_destination_is_never_written_through() {
        let Some(other) = other_fs() else {
            eprintln!("skip: no second file system here");
            return;
        };
        use std::os::unix::fs::MetadataExt;
        let d = dir("dst-plant");
        let vic = touch(&other, "victim", "VICTIM");
        std::fs::set_permissions(&vic, PermissionsExt::from_mode(0o600)).expect("chmod victim");
        // Big enough that the plant lands while the bytes are moving.
        let big = "M".repeat(4 << 20);
        let src = touch(&d, "f", &big);
        let dst = other.join("dst");
        let (vic2, dst2) = (vic.clone(), dst.clone());
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let plant = std::thread::spawn(move || {
            let mut planted = 0;
            while !stop2.load(Ordering::Relaxed) {
                if std::os::unix::fs::symlink(&vic2, &dst2).is_ok() {
                    planted += 1;
                }
            }
            planted
        });
        let (a, b) = (s(&src), s(&dst));
        let _ = run::<crate::Mv>(&["-f", &a, &b], b"");
        stop.store(true, Ordering::Relaxed);
        let planted = plant.join().expect("the planter thread");
        assert_eq!(
            std::fs::read(&vic).expect("victim still readable"),
            b"VICTIM",
            "the copy wrote through the planted link ({planted} plants)",
        );
        assert_eq!(
            std::fs::metadata(&vic).expect("victim meta").mode() & 0o7777,
            0o600,
            "its mode was not touched either",
        );
    }

    /// Review round 3, FINDING 2's test (blocking, security). Round 2 pinned this
    /// half of `copy_reg` with a thread that exchanged `f` and a link to `secret`
    /// while the copy ran; the review found that test **cannot fail** — with
    /// `open_read_nofollow` replaced by `open_read` *and* the identity comparison
    /// removed, it passed 20 of 20 runs — and that on correct code it failed 1 of 20
    /// (a *relative* link moved to another directory dangles, and it asserted that it
    /// does not). Both halves of the reference's check are pinned here instead, on
    /// `copy_reg` itself: `O_RDONLY | O_NOFOLLOW` (copy.c:1258-1260), which answers
    /// `ELOOP` for a link and reports it through the open's own message (copy.c:1263),
    /// and `SAME_INODE` against the `lstat` that chose the branch (copy.c:1274-1283).
    /// No thread, no timing, and no second file system — `copy_reg` needs none — and
    /// each case has its own `Scratch`. Round 2's threaded test is removed by this
    /// round; PR.md names it.
    #[test]
    fn a_source_replaced_by_a_symlink_is_not_read_through_it() {
        let d = dir("src-is-a-link");
        let secret = touch(&d, "secret", "SECRET");
        let f = touch(&d, "f", "F\n");
        let dst = d.join("dst");
        let mut st = stage(&d, &f, &dst);
        let mut m = mover(&mut st);
        // The metadata of the regular file, as `copy_entry` hands it down.
        let sm = m.lstat(&f).expect("the lstat of a regular file");
        assert_eq!(
            sm.kind,
            FileKind::File,
            "a regular file: copy_reg's own branch"
        );
        // Then the name is a link to another file, before the copy opens it.
        std::fs::remove_file(&f).expect("unlink f");
        std::os::unix::fs::symlink(&secret, &f).expect("link f -> secret");
        let done = m
            .copy_reg(&f, &dst, &dst, &sm)
            .expect("the entry fails with a diagnostic, not a raise");
        drop(m);
        assert!(!done, "the entry fails, as copy.c:1261-1265 returns false");
        // The message names the call that failed, with the kernel's errno: opening
        // without following answers `ELOOP` for a link.
        let err = port(&st.errbuf);
        let want = format!(
            "cannot open '{f}' for reading: Too many levels of symbolic links",
            f = s(&f),
        );
        assert!(err.contains(want.as_str()), "stderr {}", err);
        assert_eq!(port(&st.outbuf), "", "nothing is written on stdout");
        assert!(!dst.exists(), "nothing was created at the destination");
        assert_eq!(
            std::fs::read(&secret).expect("the link's target"),
            b"SECRET",
            "…and nothing was read through it either",
        );
    }

    /// Review round 3, FINDING 2's other half (blocking, security): the name is
    /// replaced by a *different regular file*, which `O_NOFOLLOW` cannot catch and
    /// `SAME_INODE` does (copy.c:1274-1283). The reference answers `skipping file %s,
    /// as it was replaced while being copied` with **no** errno (copy.c:1278-1280) and
    /// the entry fails; nothing is written at the destination. `rename` stands in for
    /// the swap so the inode cannot be the one just described: a second `write` to the
    /// same name may reuse it, and then there would be nothing to compare.
    #[test]
    fn a_source_replaced_by_another_file_is_not_read_in_its_place() {
        let d = dir("src-is-new");
        let f = touch(&d, "f", "FIRST\n");
        let repl = touch(&d, "replacement", "SECOND\n");
        let dst = d.join("dst");
        let mut st = stage(&d, &f, &dst);
        let mut m = mover(&mut st);
        let sm = m.lstat(&f).expect("the lstat of a regular file");
        std::fs::rename(&repl, &f).expect("rename replacement -> f");
        let done = m
            .copy_reg(&f, &dst, &dst, &sm)
            .expect("the entry fails with a diagnostic, not a raise");
        drop(m);
        assert!(!done, "the entry fails");
        assert_eq!(port(&st.outbuf), "", "nothing is written on stdout");
        // One line, and no errno after it: this is `error (0, 0, …)`.
        assert_eq!(
            port(&st.errbuf),
            format!(
                "mv: skipping file '{f}', as it was replaced while being copied\n",
                f = s(&f),
            ),
            "exactly the reference's line, and nothing else",
        );
        assert!(!dst.exists(), "nothing was created at the destination");
        assert_eq!(
            std::fs::read(&f).expect("the file that is there"),
            b"SECOND\n",
            "the replacement is left where it is",
        );
    }

    /// Whether this process may give a file to group 0. An ordinary user may not
    /// (`chown` answers `EPERM` for anyone who is neither root nor a member of that
    /// group), and that refusal is what makes FINDING 3 testable without another
    /// user's file (review round 3). Asked by doing it, on a file of our own inside a
    /// `Scratch`, rather than by the uid: what matters is what the syscall answers,
    /// and a container started without `CAP_CHOWN` is exactly the case the uid gets
    /// wrong. The probe file is made in the **caller's** `Scratch`: these tests run in
    /// parallel threads, and a probe directory of one name is what made one of them
    /// race another away.
    fn may_chown_to_group0(d: impl AsRef<Path>) -> bool {
        let f = touch(&d, "chown-probe", "x");
        let ctx = ctx_at(d);
        ctx.fs().set_owner(&f, None, Some(0), false).is_ok()
    }

    /// Review round 3, FINDING 3 (blocking, security) at the call site in `copy_reg`
    /// (copy.c:1645-1658): a source described as group 0 with mode `2755`, copied by
    /// a user who may not give a file to group 0. The `fchown` through the open
    /// destination is refused, `chown_failure_ok` says a non-privileged mover may
    /// ignore that (and so prints nothing — see item 4 of this round, which is
    /// about the *other* answer), `set_owner` returns GNU's `0`, and the mode that
    /// follows has the special bit off: `755`, which is what `mv-review/setuid.sh`
    /// measures for a root-owned `2755` file in the reference container. With
    /// `mode_after_owner` removed from `copy_reg` this ends at `2755` and fails.
    #[test]
    fn a_refused_group_ownership_takes_the_setgid_bit_off_the_copy() {
        let d = dir("reg-setgid-refused");
        let src = touch(&d, "f", "DATA\n");
        let dst = d.join("dst");
        let mut st = stage(&d, &src, &dst);
        let mut m = mover(&mut st);
        let sm = m.lstat(&src).expect("the source's own metadata");
        if may_chown_to_group0(&d) {
            eprintln!("skip: this process may chown to group 0");
            return;
        }
        let asked = FileMeta {
            gid: Some(0),
            mode: Some(0o2755),
            ..sm
        };
        let done = m
            .copy_reg(&src, &dst, &dst, &asked)
            .expect("a refused chown is reported by the copy, not raised");
        assert!(
            done,
            "the copy itself succeeds: this is GNU's `0`, not its `-1`"
        );
        use std::os::unix::fs::MetadataExt;
        assert_eq!(
            std::fs::metadata(&dst).expect("the copy's mode").mode() & 0o7777,
            0o755,
            "the special bit follows the owner that was not set",
        );
    }

    /// The kept half of the pair above: with the group left as ours, `copy.c:1645`'s
    /// `SAME_OWNER_AND_GROUP` skips the chown altogether — that is what the `dm`
    /// comparison in `copy_reg` stands for — `set_owner` is never asked, and `2755`
    /// is preserved. Without this second case a blanket `mode & !SPECIAL_BITS` in
    /// `copy_reg` would pass too.
    #[test]
    fn the_copy_keeps_the_setgid_bit_when_no_chown_is_asked_for() {
        let d = dir("reg-setgid-kept");
        let src = touch(&d, "f", "DATA\n");
        let dst = d.join("dst");
        let mut st = stage(&d, &src, &dst);
        let mut m = mover(&mut st);
        let sm = m.lstat(&src).expect("the source's own metadata");
        let asked = FileMeta {
            mode: Some(0o2755),
            ..sm
        };
        let done = m
            .copy_reg(&src, &dst, &dst, &asked)
            .expect("a copy that is asked nothing about ownership succeeds");
        assert!(done, "the copy succeeds");
        use std::os::unix::fs::MetadataExt;
        assert_eq!(
            std::fs::metadata(&dst).expect("the copy's mode").mode() & 0o7777,
            0o2755,
            "the setgid bit stays with the file when its owner is ours",
        );
    }

    /// Another directory at the name of the one that was looked at is not copied in its
    /// place, and the directory made for the copy still gets the mode it was to have.
    #[test]
    fn a_replaced_source_directory_is_skipped() {
        let d = dir("dir-replaced");
        let (src, other) = (mkdir(&d, "src"), mkdir(&d, "other"));
        touch(&src, "theirs", "x");
        let dst = d.join("dst");
        let mut st = stage(&d, &src, &dst);
        let mut m = mover(&mut st);
        let sm = FileMeta {
            mode: Some(0o40500),
            ..m.lstat(&other).expect("the other directory's metadata")
        };
        assert!(!m.copy_dir(&src, &dst, &dst, &sm, true).expect("reported"));
        assert!(m.dirs.is_empty() && m.copied_dirs.is_empty());
        drop(m);
        assert_eq!(
            port(&st.errbuf),
            format!(
                "mv: skipping directory '{}', as it was replaced while being copied\n",
                s(&src)
            )
        );
        use std::os::unix::fs::MetadataExt;
        let made = std::fs::metadata(&dst).expect("the new directory");
        assert_eq!(made.mode() & 0o7777, 0o500);
        assert!(!dst.join("theirs").exists());
    }

    /// A further name is given to the file that was copied and to no other: when another file
    /// has the copy's name, the link is taken back.
    #[test]
    fn a_hard_link_to_another_file_is_taken_back() {
        let d = dir("link-replaced");
        let src = touch(&d, "src", "ours");
        let (copy, dst) = (touch(&d, "copy", "ours"), d.join("dst"));
        let mut st = stage(&d, &src, &dst);
        let mut m = mover(&mut st);
        let sm = m.lstat(&src).expect("the source's metadata");
        let id = m.dst_identity(&copy);
        m.remember_copied(&bytes(&copy), &sm);
        m.made(&sm, id);
        m.link_to_copy(&copy, &dst, &sm).expect("the copy itself");
        assert_eq!(m.dst_identity(&dst), id);
        std::fs::remove_file(&dst).expect("the link");
        std::fs::rename(&copy, d.join("aside")).expect("rename");
        touch(&d, "copy", "theirs");
        let e = m.link_to_copy(&copy, &dst, &sm).expect_err("another file");
        assert_eq!(e.errno(), Some(ENOENT));
        assert!(!dst.exists() && copy.exists());
    }

    /// After a copy, the removal enters only the directories that were copied: a file in any
    /// other is the only one there is.
    #[test]
    fn a_directory_that_was_not_copied_is_not_emptied() {
        let d = dir("rm-uncopied");
        let src = mkdir(&d, "src");
        let (seen, new) = (mkdir(&src, "seen"), mkdir(&src, "new"));
        touch(&seen, "f", "x");
        touch(&new, "only", "x");
        let mut st = stage(&d, &src, &src);
        let mut m = mover(&mut st);
        let top = m.dst_identity(&src);
        let ids = [top, m.dst_identity(&seen)];
        m.copied_dirs.extend(ids.into_iter().flatten());
        assert!(!m.remove_tree(&src, top).expect("reported").ok);
        drop(m);
        assert!(!seen.exists() && new.join("only").exists());
        assert_eq!(
            port(&st.errbuf),
            format!(
                "mv: cannot remove '{}': No such file or directory\n",
                s(&new)
            )
        );
    }

    /// Review round 3, FINDING 3 at the other call site, `restore_dir_attrs`
    /// (copy.c:3264-3277): a directory this user owns, asked for group 0 and mode
    /// `1777` — the reference leaves such a directory at `777`, which is the last
    /// line of `mv-review/setuid.sh`. Here the chown is the one by path
    /// (`lchownat`, copy.c:943-955), not through a handle. Only the setgid and the
    /// sticky bit are used, never `setuid`, whose clearing would depend on the
    /// file system, and everything is inside a `Scratch`.
    #[test]
    fn a_refused_group_ownership_takes_the_sticky_bit_off_a_directory() {
        let d = dir("dir-sticky-refused");
        let dd = mkdir(&d, "dd");
        touch(&dd, "in", "x");
        let mut st = stage(&d, &dd, &dd);
        let mut m = mover(&mut st);
        let sm = m.lstat(&dd).expect("the directory's own metadata");
        if may_chown_to_group0(&d) {
            eprintln!("skip: this process may chown to group 0");
            return;
        }
        let asked = FileMeta {
            gid: Some(0),
            mode: Some(0o1777),
            ..sm
        };
        let fs = m.ctx.fs().clone();
        m.restore_dir_attrs(None, To::Name(fs.at(None, &dd)), &dd, &asked);
        use std::os::unix::fs::MetadataExt;
        assert_eq!(
            std::fs::metadata(&dd)
                .expect("the mode left on the directory")
                .mode()
                & 0o7777,
            0o777,
            "a refused chown takes the sticky bit off, as copy.c:3273-3275 does",
        );
    }

    /// …and its kept half: the same directory asked for the group it already has is
    /// set to `1777` — the chown to our own ids succeeds, `set_owner` answers GNU's
    /// `1`, and the sticky bit stays. Deleting the call in `restore_dir_attrs`
    /// still passes the case above only when the chown is refused, so this is what
    /// pins the other half there.
    #[test]
    fn a_directory_keeps_the_sticky_bit_when_its_owner_is_ours() {
        let d = dir("dir-sticky-kept");
        let dd = mkdir(&d, "dd");
        let mut st = stage(&d, &dd, &dd);
        let mut m = mover(&mut st);
        let sm = m.lstat(&dd).expect("the directory's own metadata");
        let asked = FileMeta {
            mode: Some(0o1777),
            ..sm
        };
        let fs = m.ctx.fs().clone();
        m.restore_dir_attrs(None, To::Name(fs.at(None, &dd)), &dd, &asked);
        use std::os::unix::fs::MetadataExt;
        assert_eq!(
            std::fs::metadata(&dd)
                .expect("the mode left on the directory")
                .mode()
                & 0o7777,
            0o1777,
            "the sticky bit is the directory's own, kept",
        );
    }

    /// 0.1.1. An attribute the copy cannot put on the destination is a **line
    /// on the error port**, not a failure of the move: the reference answers `preserving
    /// times for %s` (copy.c:1632-1640, 3256-3261), `failed to preserve ownership for %s`
    /// (copy.c:957-963) and — for a mode, which this applet never printed — `preserving
    /// permissions for %s` (`lib/copy-acl.c:52-54`), and exits 0 because `require_preserve`
    /// is false (`mv.c:143`) so none of the three reaches `return false`.
    ///
    /// That is testable without another user's file only where the attributes are asked
    /// **by path** — `restore_dir_attrs` (`crates/gvnix-applet-api/src/fs.rs:587` for the
    /// times, `:591` for the mode, `:601` for the ownership): an ordinary process is never
    /// refused the times, the mode or the ownership of a file it owns, so the name the
    /// attributes are asked of is simply not there, which is what happens when another
    /// stage removes a directory the copy is walking. `ENOENT` is one of the answers the
    /// reference *reports* (`lib/acl-errno-valid.c:29-51` excuses only `EBUSY`, `EINVAL`,
    /// `ENOSYS`, `ENOTSUP`, `EOPNOTSUPP`, and `ENOENT` on Apple). The handle form inside
    /// `copy_reg` has no such trigger here; fault injection with strace covers it.
    #[test]
    fn a_destination_that_is_not_there_answers_the_three_attribute_lines() {
        use gvnix_applet_api::locale::{Codeset, CodesetScope};
        let d = dir("attr-lines");
        let src = mkdir(&d, "src");
        touch(&src, "in", "x");
        let gone = d.join("X/sub");
        let name = s(&gone);
        // (the codeset of the run, the name as `quoteaf` writes it, as `quote` does)
        for (cs, af, lo) in [
            (Codeset::Utf8, format!("'{name}'"), format!("‘{name}’")),
            (
                Codeset::SingleByte,
                format!("'{name}'"),
                format!("'{name}'"),
            ),
        ] {
            let _scope = CodesetScope::set(cs);
            let mut st = stage(&d, &src, &src);
            let mut m = mover(&mut st);
            // The metadata of the source as `copy_entry` hands it over: real ids,
            // real times, so all three calls are asked for something.
            let sm = m.lstat(&src).expect("a real directory's metadata");
            let fs = m.ctx.fs().clone();
            m.restore_dir_attrs(None, To::Name(fs.at(None, &gone)), &gone, &sm);
            drop(m);
            assert_eq!(
                port(&st.errbuf),
                format!(
                    concat!(
                        "mv: preserving times for {af}: No such file or directory\n",
                        "mv: failed to preserve ownership for {af}: No such file or directory\n",
                        "mv: preserving permissions for {lo}: No such file or directory\n",
                    ),
                    af = af,
                    lo = lo,
                ),
                "{cs:?}: a line is missing, or the mode's name is not quote()-quoted",
            );
            assert_eq!(port(&st.outbuf), "", "nothing on the output port");
            // And the stage is **not** failed: `io.status()` is what `run` returns
            // (src/run.rs:274-276), so this is the exit status.
            assert_eq!(
                st.io.status().as_u8(),
                0,
                "{cs:?}: the reference's exit status is 0 for all three (mv.c:555)",
            );
        }
    }

    /// Review round 2, FINDING 3 (blocking, security): `set_owner` answering 0 — the
    /// owner could not be set — takes `S_ISUID | S_ISGID | S_ISVTX` off the mode the
    /// copy then puts on (`copy.c:1645-1658` for a file, `copy.c:3264-3277` for a
    /// directory), because "chown turns off set[ug]id bits for non-root, so do the
    /// chmod last" (copy.c:3244-3246). A setuid file of another user moved by you
    /// across devices would otherwise become setuid **you**: in the reference container
    /// `mv-review/setuid.sh` gets `755 755 755` and `777` for a `6777` directory, where
    /// this applet answered `4755 2755 6755` and `6777`. The decision is a pure
    /// function, so it is pinned here without any file at all; the two call sites that
    /// consult it are pinned by `a_refused_group_ownership_takes_the_setgid_bit_off`
    /// and `a_refused_group_ownership_takes_the_sticky_bit_off_a_directory`.
    #[test]
    fn the_special_bits_follow_the_owner_being_set() {
        // The owner is set: the mode is the source's, every special bit kept.
        for m in [0o4755, 0o2755, 0o6755, 0o1777, 0o6777, 0o0755, 0o7777] {
            assert_eq!(
                mode_after_owner(m, true),
                m,
                "an owner that was set keeps {m:o}",
            );
        }
        // It was not: the permission bits stay exactly as they were, the special ones
        // go.
        for (m, want) in [
            (0o4755, 0o0755),
            (0o2755, 0o0755),
            (0o6755, 0o0755),
            (0o1777, 0o0777),
            (0o6777, 0o0777),
            (0o4111, 0o0111),
            (0o0755, 0o0755),
            (0o7777, 0o0777),
        ] {
            assert_eq!(mode_after_owner(m, false), want, "{m:o} without an owner");
        }
    }

    /// A stage whose `ParseCtx` says its stdin **is** a terminal, with `answers` as that
    /// stdin. The only way to reach the `x->stdin_tty` half of `abandon_move`
    /// (copy.c:2070-2074) in a test: `Adapter::main` and `testing::run` ask the
    /// process's own stdin (crates/gvnix-applet-api/src/registry.rs:295), which a
    /// `cargo test` pipe is not. The same shape as
    /// `applets/rm/src/run.rs:1243-1266` (`in_dir_tty`), whose own comment says why.
    fn in_dir_tty(args: &[&str], answers: &[u8], d: impl AsRef<Path>) -> (u8, String, String) {
        let d = d.as_ref().to_path_buf();
        let mut ctx = ctx_at(&d);
        let argv: Vec<OsString> = std::iter::once(os_from_bytes(b"mv"))
            .chain(args.iter().map(|a| os_from_bytes(a.as_bytes())))
            .collect();
        let m = crate::args::command()
            .try_get_matches_from(&argv)
            .expect("clap accepts the arguments");
        let p = ParseCtx {
            prog: "mv".into(),
            args: args.iter().map(|a| os_from_bytes(a.as_bytes())).collect(),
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
        let st = crate::Mv::run(&a, &mut ctx, &mut io).expect("run");
        drop(io);
        let take =
            |b: &Buf| String::from_utf8_lossy(&b.0.lock().expect("not poisoned")).into_owned();
        (st.as_u8(), take(&o), take(&e))
    }

    /// A context whose working directory is `d`, as the dispatcher builds one;
    /// `testing::run` calls the same constructor with `"."` (as in
    /// `applets/rm/src/run.rs:1270-1280`). The fixed `now` is the one the test harness
    /// uses, so a run never depends on the clock.
    fn ctx_at(d: impl AsRef<Path>) -> RunCtx {
        RunCtx::new(
            d.as_ref().to_path_buf(),
            Default::default(),
            1_767_225_600_000_000_000,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
    }

    /// A shared byte sink, like the one `gvnix_applet_api::testing` builds: a stage's
    /// output must be `'static`, so a local `Vec` cannot be borrowed into it.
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

    /// What a stage's error port holds (the same read `in_dir_tty` does of its own
    /// buffers).
    fn port(b: &Buf) -> String {
        String::from_utf8_lossy(&b.0.lock().expect("not poisoned")).into_owned()
    }

    /// A stage a test may call **one function of** instead of running a whole move: the
    /// three things `run` is given — the parsed `MvArgs` (as `in_dir_tty` builds one),
    /// a `RunCtx` whose working directory is `d`, and a `StageIo` on the two buffers
    /// above — held together so the `Mover` that borrows them can be made in the
    /// caller's scope and the ports read after it is dropped. Used by the tests of
    /// review round 3, which pin `copy_reg` and `restore_dir_attrs` in place: neither
    /// needs a second file system, and neither is reached by a rename on one device.
    struct Stage {
        a: MvArgs,
        ctx: RunCtx,
        io: StageIo,
        outbuf: Buf,
        errbuf: Buf,
    }

    /// `d` is the working directory; `src` and `dst` are only what makes the operands
    /// well-formed (`-f`, two names: `parse` accepts it and the functions the tests
    /// call read nothing of `self.a`).
    fn stage(d: &Path, src: &Path, dst: &Path) -> Stage {
        let enc = |p: &Path| os_from_bytes(&bytes(p));
        let argv: Vec<OsString> = [
            os_from_bytes(b"mv"),
            os_from_bytes(b"-f"),
            enc(src),
            enc(dst),
        ]
        .to_vec();
        let m = crate::args::command()
            .try_get_matches_from(&argv)
            .expect("clap accepts them");
        let p = ParseCtx {
            prog: "mv".into(),
            args: argv[1..].to_vec(),
            cwd: d.to_path_buf(),
            stdin_tty: false,
            ..Default::default()
        };
        let a = crate::args::parse(&m, &p).expect("parse");
        let ctx = ctx_at(d);
        let outbuf = Buf::default();
        let errbuf = Buf::default();
        let io = StageIo::new(
            Box::new(io::Cursor::new(b"")),
            Box::new(outbuf.clone()),
            Box::new(errbuf.clone()),
        );
        Stage {
            a,
            ctx,
            io,
            outbuf,
            errbuf,
        }
    }

    /// The `Mover` these arguments would run with — the whole of `run` itself
    /// (src/run.rs:66-68). `copy_reg` and `restore_dir_attrs` are then called
    /// directly, with the `FileMeta` of the source as `copy_entry` would hand one
    /// over, except where a test deliberately asks for another group or mode.
    fn mover<'s>(s: &'s mut Stage) -> Mover<'s> {
        Mover::new(&s.a, &mut s.ctx, &mut s.io)
    }

    /// Review round 2, FINDING 4 (blocking, data loss): `mv a ro` where `ro` is mode
    /// 0444 and stdin is a terminal. The reference asks
    /// `mv: replace 'ro', overriding mode 0444 (r--r--r--)? ` and, answered `n`, keeps
    /// `ro` and exits 1; this applet replaced it silently with exit 0.
    /// `mv-review/prompts.py` runs every one of its 180 cases twice over, with stdin a
    /// pty and with a pipe; after this change its 540 runs differ only in `--help`.
    ///
    /// Upstream owns two tests of exactly this, and neither is an `-i` test:
    /// `test_mv_prompt_unwriteable_file_when_using_tty`
    /// (`vendor/uutils-coreutils/tests/by-util/test_mv.rs:3086-3104`: no option at all,
    /// a destination at mode 000, a simulated pty) and
    /// `test_mv_force_no_prompt_unwriteable_file` (`:3106-3124`). A stage cannot be
    /// handed a pty by this harness (`Adapter::main` and `testing::run` ask the process's
    /// own stdin, `crates/gvnix-applet-api/src/registry.rs:295`), so their
    /// intent is ported through `ParseCtx::stdin_tty`, which is what
    /// `applets/rm/src/run.rs:1243-1266` does for the same half of its
    /// own `prompt`.
    #[test]
    fn an_unwritable_destination_is_asked_about_on_a_terminal() {
        let d = dir("tty-prompt");
        let src = touch(&d, "a", "new\n");
        let ro = touch(&d, "ro", "old\n");
        std::fs::set_permissions(&ro, PermissionsExt::from_mode(0o444)).expect("chmod");
        let (sp, rp) = (s(&src), s(&ro));

        // Answered `n`: the question was asked, the destination kept, the move failed.
        let (code, out, err) = in_dir_tty(&[sp.as_str(), rp.as_str()], b"n\n", &d);
        assert_eq!(code, 1, "an answer of no is a failed move");
        assert_eq!(out, "", "nothing on stdout");
        assert_eq!(
            err,
            format!(
                "mv: replace '{rp}', overriding mode 0444 (r--r--r--)? ",
                rp = rp
            ),
            "GNU's question, its `strmode` of the mode (copy.c:1994-1996, 2004)",
        );
        assert_eq!(std::fs::read(&ro).expect("kept"), b"old\n");
        assert!(src.exists(), "the source is still there");

        // Answered `y`: the move goes on, as if nothing had been asked.
        let (code, _out, err) = in_dir_tty(&[sp.as_str(), rp.as_str()], b"y\n", &d);
        assert_eq!(code, 0, "{}", err);
        assert!(!src.exists(), "the source moved");
        assert_eq!(std::fs::read(&ro).expect("replaced"), b"new\n");

        // `-f` on the same terminal: nothing is asked (upstream's second test).
        let second = touch(&d, "b", "two\n");
        let (code, _out, err) = in_dir_tty(&["-f", s(&second).as_str(), rp.as_str()], b"n\n", &d);
        assert_eq!(code, 0, "{}", err);
        assert_eq!(err, "", "with -f the question is never asked");

        // Not a terminal: silently replaced, which is what `prompts.py` measures with a
        // pipe, and the shape `xerr.sh` runs too.
        let third = touch(&d, "c", "three\n");
        let o = run::<crate::Mv>(&[&s(&third), &rp], b"n\n");
        assert_eq!(o.code, 0, "{}", err_of(o.code, &o.stderr));
        assert_eq!(o.stderr, b"", "no prompt when stdin is not a terminal");
    }

    /// FINDING 5a of review round 2: the diagnostic names the operation —
    /// `cannot open %s for reading` (copy.c:1263) — where it printed only
    /// `cannot open %s`. A file the user cannot read is opened only on the copy path:
    /// a same-device move is a `rename`, which asks nothing of the file. Both shapes
    /// are therefore cross-device — the file alone, and inside a tree — and are cases
    /// 1 and 4 of `mv-review/xerr.sh` (35 cases, 0 differ after this round). The golden
    /// harness cannot hold either: no golden case may name a path outside its own
    /// directory (tests/golden/text.yaml's header, "a cross-device move could not be
    /// recorded and replayed"), which is why the pin is here and in `xerr.sh`.
    #[test]
    fn an_unreadable_file_says_the_open_it_fails() {
        let Some(other) = other_fs() else {
            eprintln!("skip: no second file system here");
            return;
        };
        let d = dir("unreadable");
        let f = touch(&d, "none", "N");
        std::fs::set_permissions(&f, PermissionsExt::from_mode(0o000)).expect("chmod");
        if std::fs::File::open(&f).is_ok() {
            // A stage that may read anything (root) never reaches the refusal.
            return;
        }
        let o = run::<crate::Mv>(&["-v", &s(&f), &s(&other)], b"");
        assert_eq!(o.code, 1, "{}", err_of(o.code, &o.stderr));
        let want = format!(
            "cannot open '{f}' for reading: Permission denied",
            f = s(&f),
        );
        assert!(
            text(&o.stderr).contains(want.as_str()),
            "stderr {}",
            text(&o.stderr)
        );

        // The same file one directory down, in a tree that is partly copyable.
        let deep = mkdir(&d, "tree/in");
        let g = touch(&deep, "none", "k");
        std::fs::set_permissions(&g, PermissionsExt::from_mode(0o000)).expect("chmod");
        touch(&deep, "ok", "g");
        let tree = d.join("tree");
        let o = run::<crate::Mv>(&["-v", &s(&tree), &s(&other)], b"");
        assert_eq!(o.code, 1, "{}", err_of(o.code, &o.stderr));
        let want = format!(
            "cannot open '{g}' for reading: Permission denied",
            g = s(&g),
        );
        assert!(
            text(&o.stderr).contains(want.as_str()),
            "stderr {}",
            text(&o.stderr)
        );
    }

    /// A second file system for the cross-device tests: a directory in `/dev/shm`,
    /// used only when it really is another device. Where there is none, the answer is
    /// `None` and those tests skip — the same guard upstream's cross-partition tests use
    /// (`tests/by-util/test_mv.rs` puts its fixtures on a `tempfile` only when
    /// `/dev/shm` is not there).
    fn other_fs() -> Option<Scratch> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let base = Path::new("/dev/shm");
        if !base.is_dir() {
            return None;
        }
        let p = base.join(format!(
            "gvnix-mv-unit-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("a directory in /dev/shm");
        std::fs::set_permissions(&p, PermissionsExt::from_mode(0o700)).expect("chmod scratch");
        // The guard from here on: a copied tree in `/dev/shm` holds a mode-555 directory
        // (this is what the ported suite's 21 undeleted `/dev/shm/gvnix-mv-test-*` had),
        // and the caller's assertions may fail before it is cleanable.
        let sc = Scratch(p);
        let here = std::env::temp_dir();
        // `st_dev` on UNIX, and the only way to know. Where the platform does not
        // report one, no second file system is known and the caller skips; dropping
        // `sc` on that way out is what removes the directory.
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let dev = |q: &Path| std::fs::metadata(q).ok().map(|m| m.dev());
            if dev(sc.as_ref()) != dev(&here) {
                return Some(sc);
            }
        }
        let _ = here;
        None
    }

    /// A path that is not there under a name that is not a directory, and a destination
    /// that is empty: both are the kernel's answer, reported the way GNU reports it.
    #[test]
    fn the_destination_shapes_that_cannot_work() {
        let d = dir("bad-dest");
        let a = touch(&d, "a", "one\n");
        let f = touch(&d, "f", "x\n");
        let o = run::<crate::Mv>(&["-v", &s(&a), &format!("{}/", s(&f))], b"");
        assert_eq!(o.code, 1);
        assert_eq!(
            text(&o.stderr),
            format!("mv: cannot stat '{f}/': Not a directory\n", f = s(&f))
        );
        // an empty destination name means the working directory for the syscalls, and
        // stays empty in the message (copy.c:2217)
        let o = run::<crate::Mv>(&["-v", &s(&a), ""], b"");
        assert_eq!(o.code, 1);
        assert!(
            text(&o.stderr).contains("cannot overwrite directory '' with non-directory"),
            "{}",
            text(&o.stderr)
        );
    }

    // ---- the name helpers gnulib provides (tested directly, G3 item 4) -------------

    #[test]
    fn the_name_helpers_are_gnus() {
        let b = |s: &str| s.as_bytes().to_vec();
        assert_eq!(last_component(&b("a/b/c")), b("c"));
        assert_eq!(last_component(&b("a/b/")), b("b/"));
        assert_eq!(last_component(&b("///")), Vec::<u8>::new());
        assert_eq!(base_len(&b("b//")), 1);
        assert_eq!(strip_trailing_slashes(&b("a/b//")), b("a/b"));
        assert_eq!(strip_trailing_slashes(&b("///")), b("/"));
        assert_eq!(strip_trailing_slashes(&b("a")), b("a"));
        // file_name_concat: the trailing slashes of the directory are cut, a root keeps
        // its slash, an empty directory contributes nothing
        let cat = |d: &str, base: &[u8]| file_name_concat(&OsString::from(d), base).0;
        assert_eq!(cat("d", &b("x")), OsString::from("d/x"));
        assert_eq!(cat("d//", &b("x")), OsString::from("d/x"));
        assert_eq!(cat("/", &b("x")), OsString::from("/x"));
        assert_eq!(cat("//", &b("x")), OsString::from("//x"));
        assert_eq!(cat("", &b("x")), OsString::from("x"));
        assert_eq!(cat(".", &b("x")), OsString::from("./x"));
        // same_name: `./` and repeated slashes are ignored, `..` is a name
        assert!(same_name(OsStr::new("a/./b"), OsStr::new("a//b")));
        assert!(!same_name(OsStr::new("a/b"), OsStr::new("a/../b")));
        assert!(same_name(OsStr::new("a"), OsStr::new("./a")));
    }

    #[test]
    fn the_update_comparison_uses_times() {
        let mk = |mtime: i64, dev: u64| FileMeta {
            mtime: Some(mtime),
            dev: Some(dev),
            ..Default::default()
        };
        // the destination is newer or equal → `--update` leaves it alone
        assert!(dst_not_older(&mk(2000, 1), &mk(1000, 1)));
        assert!(dst_not_older(&mk(1000, 1), &mk(1000, 1)));
        assert!(!dst_not_older(&mk(1000, 1), &mk(2000, 1)));
        // across devices the source is compared at the destination's resolution
        assert!(dst_not_older(&mk(1000, 1), &mk(1000, 2)));
        let dst = mk(1_000_000_000, 1); // whole seconds
        let src = mk(1_000_999_999, 2); // same second, finer
        assert!(dst_not_older(&dst, &src));
    }
}
