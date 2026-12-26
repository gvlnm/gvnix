use gvnix_applet_api::fs::{At, Pinned, WriteHandle};
use gvnix_applet_api::prelude::*;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::args::{CpArgs, Dereference, NO_CLOBBER_WARNING, Update};
use crate::paths;
use crate::schema::{CP, op};

// The mode bits GNU's `copy.c` names (lib/sys-stat.h of coreutils 9.4).
const S_IRWXU: u32 = 0o0700;
const S_IWUSR: u32 = 0o0200;
const S_IRWXG: u32 = 0o0070;
const S_IRWXO: u32 = 0o0007;
const S_IWGRP: u32 = 0o0020;
const S_IWOTH: u32 = 0o0002;
const S_IRWXUGO: u32 = S_IRWXU | S_IRWXG | S_IRWXO;
const S_ISUID: u32 = 0o4000;
const S_ISGID: u32 = 0o2000;
const S_ISVTX: u32 = 0o1000;
/// `CHMOD_MODE_BITS` (lib/stat-macros.h:19).
const CHMOD_MODE_BITS: u32 = 0o7777;
/// `MODE_RW_UGO`: what `--no-preserve=mode` gives a new file (copy.c:3305).
const MODE_RW_UGO: u32 = 0o666;

// errno numbers as the pinned reference has them (asm-generic/errno.h on Linux), so the
// message carries the system's text and the record the symbolic name (04 §8).
const EPERM: i32 = 1;
const ENOENT: i32 = 2;
const EEXIST: i32 = 17;
const ENOTDIR: i32 = 20;
const EISDIR: i32 = 21;
const EINVAL: i32 = 22;
const ENODATA: i32 = 61;
const ELOOP: i32 = 40;
const ENOTSUP: i32 = 95;

/// The kernel's `PATH_MAX`, final NUL included, and the most symbolic links it follows in one
/// name. The reference hands it whole names and is stopped by both; here an entry is reached
/// from its open directory, where neither applies, so they are kept by hand: they are what
/// ends `cp -rL` on a tree with a link to a directory above it.
const PATH_MAX: usize = 4096;
const MAX_LINKS: u32 = 40;

/// The data copy's working buffer: one chunk at a time, whatever the file's size (the card
/// says `bounded_memory: true`). GNU picks `io_blksize (sb)` per file (copy.c:1549); the
/// core's own output chunk is the same size (`output.rs:CHUNK`).
const CHUNK: usize = 64 * 1024;

/// One SOURCE/DEST pair, as `do_copy` builds it.
struct Pair {
    src: PathBuf,
    dst: PathBuf,
    /// GNU's `nonexistent_dst`: `1` the destination does not exist at all, `0` unknown,
    /// `-1` it does not exist *except* possibly as a dangling symlink.
    nonexistent_dst: i8,
    /// The directories `--parents` made for this pair and the source directories they copy:
    /// `attr_list`, for `re_protect` (cp.c:302-370).
    parents: Vec<ParentDir>,
    /// The directory `dst` is in, open, when it is the target directory or below it.
    dir: Option<(PathBuf, Rc<DirHandle>)>,
    /// `dst` itself, open, when that is a directory entered already (`d/.`).
    itself: Option<Rc<DirHandle>>,
    /// Its directories could not be made (`parent_exists` is false, cp.c:753-757): there is
    /// nothing to copy into.
    refused: bool,
}

/// One entry of GNU's `struct dir_attr` (cp.c:44-48).
struct ParentDir {
    dst: PathBuf,
    meta: FileMeta,
    dir: Rc<DirHandle>,
    /// `restore_mode`: what was left out of its mode, and the mode it had before it was made
    /// accessible (cp.c:527-553).
    omitted: u32,
    restore: Option<u32>,
}

/// What gets an owner, a mode and times: the thing that was made or opened, never whatever has
/// its name by then.
#[derive(Clone, Copy)]
enum To<'x> {
    File(&'x WriteHandle),
    Held(&'x Pinned),
}

impl To<'_> {
    fn metadata(self) -> io::Result<FileMeta> {
        match self {
            To::File(w) => w.metadata(),
            To::Held(p) => p.metadata(),
        }
    }

    fn set_times(self, atime: i64, mtime: i64) -> io::Result<()> {
        match self {
            To::File(w) => w.set_times(Some(atime), Some(mtime)),
            To::Held(p) => p.set_times(Some(atime).into(), Some(mtime).into()),
        }
    }

    fn set_owner(self, uid: Option<u32>, gid: Option<u32>) -> io::Result<()> {
        match self {
            To::File(w) => w.set_owner(uid, gid),
            To::Held(p) => p.set_owner(uid, gid),
        }
    }

    fn set_mode(self, mode: u32) -> io::Result<()> {
        match self {
            To::File(w) => w.set_mode(mode),
            To::Held(p) => p.set_mode(mode),
        }
    }

    fn set_xattr(self, name: &[u8], value: &[u8]) -> io::Result<()> {
        match self {
            To::File(w) => w.set_xattr(name, value),
            To::Held(p) => p.set_xattr(name, value),
        }
    }
}

/// What a hard link is made to.
#[derive(Clone, Copy)]
enum LinkTo<'x> {
    /// `-l`: the source.
    Source(&'x Path),
    /// The copy this run made of the source with this metadata.
    Copy(&'x FileMeta),
}

/// The destination a source was copied to.
#[derive(Clone)]
struct Copied {
    name: PathBuf,
    /// The directory it is in, open; `None`: `name` is a path.
    dir: Option<Rc<DirHandle>>,
    /// Which file it is ([`Copier::made`]): the entry and, when that is a link that was there
    /// before and was written through, the file behind it. Empty when that cannot be told.
    ids: Vec<DevIno>,
}

/// The name of an earlier copy, and its directory, open.
type Earlier = (PathBuf, Option<Rc<DirHandle>>);

/// Extended attributes, name and value.
type Xattrs = Vec<(Vec<u8>, Vec<u8>)>;

/// A name, and the directory it is in when that is open.
type Named<'x> = (&'x Path, Option<&'x Rc<DirHandle>>);

/// A file's identity, `(st_dev, st_ino)`: what GNU's hash tables are keyed by.
type DevIno = (u64, u64);

/// `cp`, run the way coreutils 9.4 runs it: `do_copy` decides the pairs, `copy_internal`
/// copies one, `copy_dir` walks one directory's entries in the order the file system gives
/// them (`savedir (…, SAVEDIR_SORT_FASTREAD)` — **no sorting**, copy.c:846-851), and
/// `copy_reg` moves the bytes.
///
/// The branches of the C that belong to options outside the spec card are not here: backups
/// (`-b`, `--backup`, `-S`), `--reflink`, `--sparse`, `--attributes-only`, `-i`, `-x`,
/// `-Z`/`--context`, `--copy-contents`, `--strip-trailing-slashes`, `mv`'s `move_mode`,
/// `install`'s `install_mode`, and the ACL/xattr/security-context calls (04 §4 has none).
/// `UPSTREAM.md` lists each with the line it comes from.
struct Copier<'a> {
    a: &'a CpArgs,
    ctx: &'a mut RunCtx,
    io: &'a mut StageIo,
    /// The run's umask: what `open`/`mkdir` remove from the mode they are given.
    umask: u32,
    /// Whether the source/destination "seen" tables are in use. GNU initializes them only
    /// when two or more files are to be copied (cp.c:690-693), because the problems they
    /// detect need more than one.
    src_info: bool,
    dest_info: bool,
    /// `x->src_info`: the sources already taken from this command line, as gnulib's
    /// `x->src_info`. Its hash is `triple_hash_no_name` (by `st_ino` only) while
    /// `triple_compare` still requires `SAME_INODE && same_name`
    /// (= `same_nameat(AT_FDCWD, …)`), copy.c:2033-2050 and lib/hash-triple.c:29-45.
    /// So the *bucket* is the inode and an entry is a hit only for a name that means the
    /// same path: "a source file may be specified in many different ways. We want to
    /// warn about `cp a a d/` as well as `cp a ./a d/`" — and NOT about `cp h1 h2 out/`
    /// for two hard links (measured: both are copied, the link preserved).
    /// Indexed by identity, then by the names recorded under it.
    seen_src: HashMap<DevIno, Vec<Vec<u8>>>,
    /// `x->dest_info`: the same for the destinations already written — "will not overwrite
    /// just-created …" and "will not copy … through just-created symlink …".
    seen_dst: HashMap<Vec<u8>, DevIno>,
    /// `file_hash`: the identity of a source → the destination name it was copied to
    /// (`remember_copied`, `src_to_dest_lookup`, `forget_created`, copy.c:520-578), and which
    /// file that was once it was made ([`Copier::made`]), so that a further hard link is made
    /// to it and to no other.
    copied: HashMap<DevIno, Copied>,
    buf: Vec<u8>,
    /// `chown_privileges` (`cp_options_default`, copy.c:3444-3456: `geteuid () == ROOT_UID`):
    /// whether failing to set the owner is worth reporting.
    chown_privileges: bool,
    /// `owner_privileges`, set from the same test as `chown_privileges` (copy.c:3442, 3447).
    /// It asks whether this process may change a file's attributes without the file's mode
    /// getting in the way: for a process with the file's owner privileges the kernel skips
    /// the write-permission check `setxattr` makes, so only the others have to create a new
    /// destination with `u+w` (copy.c:1444-1453).
    owner_privileges: bool,
    /// The pinned reference's `-n` warning, printed once per run (measured).
    /// The names `copy()` keeps for the "cannot copy a directory, X, into itself, Y"
    /// message: the *top level* pair, not the entry that triggered it (copy.c:3417-3420,
    /// 2712-2716).
    top_src: Option<PathBuf>,
    top_dst: Option<PathBuf>,
    /// The target directory, entered once for the whole run, and the directory the current
    /// operand's destination is in ([`Pair::dir`]).
    target: Option<(PathBuf, Rc<DirHandle>)>,
    /// The directories below it that `--parents` made or went through, for the operands that
    /// follow: they go into the same ones, whatever has the names by then. `None`: one that was
    /// replaced as it was made; nothing goes there any more.
    parents: HashMap<PathBuf, Option<Rc<DirHandle>>>,
    base: Option<(PathBuf, Rc<DirHandle>)>,
    /// The pair's destination itself, open ([`Pair::itself`]).
    itself: Option<Rc<DirHandle>>,
    /// The directories being filled, innermost last — `copy_dir`'s recursion, as a stack
    /// (see [`Copier::walk_stack`]). Their `(dev,ino)`s are GNU's `dir_list` (`ancestors`).
    stack: Vec<DirFrame>,
    /// `*copy_into_self`, once set for this pair (copy.c:871, 2717).
    into_self: bool,
    /// `first_dir_created_per_command_line_arg` for the copy in progress (copy.c:2206,
    /// 2986, 879).
    inherited_first: bool,
}

/// One source directory being copied into one destination directory: `copy_dir`'s frame.
struct DirFrame {
    src: PathBuf,
    dst: PathBuf,
    /// The source directory's `(dev,ino)`, for the cyclic-link check (copy.c:2903-2916).
    id: Option<DevIno>,
    children: Vec<OsString>,
    idx: usize,
    /// `non_command_line_options.dereference` for the entries below here (copy.c:849-851).
    deep: Dereference,
    /// `*first_dir_created_per_command_line_arg` as this directory's `copy_dir` received it.
    first_inherited: bool,
    /// `new_first_dir_created`, published to the parent when this frame is popped.
    accum: bool,
    /// What the tail after `copy_dir` needs: `src_sb`, `new_dst`, `omitted_permissions`
    /// and `dst_mode`/`restore_dst_mode`.
    src_meta: FileMeta,
    new_dst: bool,
    omitted: u32,
    restore_dst: Option<u32>,
    /// Both directories, open: every entry is reached through them ([`Copier::from`],
    /// [`Copier::to`]), so a directory swapped for a link while the copy runs redirects
    /// nothing. GNU goes by path and loses that race. `from` is `None` when the source could
    /// not be read; then there are no entries.
    from: Option<DirHandle>,
    into: Rc<DirHandle>,
    /// How many of the directories from the operand down to here are links ([`MAX_LINKS`]).
    links: u32,
}

pub fn run(a: &CpArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // Both of these are read before the run starts: they do not change while `cp` runs.
    let chown_privileges = ctx.process_ids().map(|p| p.euid).unwrap_or(0) == 0;
    let owner_privileges = chown_privileges; // the C's one test for both (copy.c:3447)
    let umask = ctx.sys().umask();
    let mut c = Copier {
        a,
        ctx,
        io,
        umask,
        src_info: false,
        dest_info: false,
        seen_src: HashMap::new(),
        seen_dst: HashMap::new(),
        copied: HashMap::new(),
        buf: Vec::new(),
        chown_privileges,
        owner_privileges,
        top_src: None,
        top_dst: None,
        target: None,
        parents: HashMap::new(),
        base: None,
        itself: None,
        stack: Vec::new(),
        into_self: false,
        inherited_first: false,
    };
    c.go();
    Ok(c.io.status())
}

/// The diagnostics. `prog_fprintf (stderr, …)` prefixes `cp: `, which the core's error
/// record does (04 §8); the quoting differs per message and is measured against the
/// reference: `quoteaf` (shell-escape-**always**, so `'a'`, `'a b'`, `"we'ird"`) for the
/// names in most diagnostics and all of `-v`, `quote` (the `‘a b’` style) in a few of the
/// argument checks.
impl Copier<'_> {
    /// The reference's `error (0, 0, …)`: a **warning** on stderr that leaves the exit
    /// status alone — measured, `-n`'s warning and a repeated operand both leave GNU at 0.
    /// It is not an error record: a record on the error port would fail the run.
    fn warn(&mut self, msg: impl AsRef<str>) {
        let m = format!("{}: {}\n", crate::Cp::META.name, msg.as_ref());
        self.io.err().bytes(m.as_bytes());
    }

    /// GNU's `error (0, 0, …)`: the status becomes 1, this copy failed, the next one goes
    /// on being tried.
    fn say(&mut self, message: String) {
        self.io
            .err_record(ErrRecord::new(crate::Cp::META.name, message));
    }

    /// GNU's `error (0, errno, …)`: the same, with the system's text after the name, and
    /// the record carrying the errno (04 §8).
    fn fail(&mut self, message: String, path: &Path, e: &io::Error) {
        self.io.err_record(
            ErrRecord::new(
                crate::Cp::META.name,
                format!("{message}: {}", error_text(e)),
            )
            .path(path)
            .io(e),
        );
    }

    /// `record_file` (lib/file-set.c:30-55): the first entry for a name stands.
    fn record(t: &mut HashMap<Vec<u8>, DevIno>, name: &OsStr, id: DevIno) {
        t.entry(name.as_encoded_bytes().to_vec()).or_insert(id);
    }

    /// `seen_file` (lib/file-set.c:60-74): a name is a hit only with the same `dev` and
    /// `ino` it was recorded under.
    fn seen(t: &HashMap<Vec<u8>, DevIno>, name: &OsStr, id: DevIno) -> bool {
        t.get(name.as_encoded_bytes()).is_some_and(|v| *v == id)
    }

    /// `quoteaf`: always quoted, shell-escaped.
    fn q(name: &OsStr) -> String {
        quote_name(name, QuoteStyle::ShellEscapeAlways)
    }
}

// ------------------------------------------------------- argument handling (do_copy)

impl<'a> Copier<'a> {
    fn go(&mut self) {
        // cp.c:1219-1224: `-n` says it is non-portable once, before any copying.
        for _ in 0..self.a.no_clobber_warnings {
            self.warn(NO_CLOBBER_WARNING);
        }
        let (sources, single) = match self.pairs() {
            Some(p) => p,
            None => return, // a fatal argument error was reported
        };
        // cp.c:690-693: the two tables are only needed with two or more files to copy.
        let many = sources.len() >= 2;
        self.src_info = many;
        self.dest_info = many;
        if let Some(p) = single {
            self.copy_top(p);
        }
        for src in sources {
            if self.ctx.cancelled() {
                return;
            }
            let Some((target, _)) = self.target.clone() else {
                return;
            };
            let p = self.pair_under_target(&target, Path::new(src));
            self.copy_top(p);
        }
    }

    /// One pair, as `copy()` wraps `copy_internal`: the top-level names are what the
    /// "cannot copy a directory into itself" message uses (copy.c:3417-3420).
    fn copy_top(&mut self, p: Pair) {
        self.base = p.dir;
        self.itself = p.itself;
        if p.refused {
            self.io.set_failed(1);
            return;
        }
        self.top_src = Some(p.src.clone());
        self.top_dst = Some(p.dst.clone());
        self.into_self = false;
        self.inherited_first = false;
        let ok = self.copy_internal(&p.src, &p.dst, p.nonexistent_dst, self.a.dereference, true);
        if !ok {
            // `ok &= copy (…)` in do_copy: the pair failed, the run continues.
            self.io.set_failed(1);
        }
        self.walk_stack();
        if self.a.parents {
            let attrs = p.parents;
            self.re_protect(&attrs);
        }
        self.top_src = None;
        self.top_dst = None;
        self.base = None;
        self.itself = None;
    }

    /// The rest of the pair: every directory the copy of a source directory made, in
    /// `self.stack`, filled one entry at a time — `copy_dir`'s loop, with the descent
    /// turned into a stack so the depth of the source tree costs heap and not the machine
    /// stack. An entry is reached through its open directory, whatever the depth.
    fn walk_stack(&mut self) {
        while !self.stack.is_empty() {
            // "If we're copying into self, there's no point in continuing, and in fact,
            // that would even infloop." (copy.c:874-877) — and the flag is set for every
            // enclosing directory too, which is what a stack gives by construction.
            if self.into_self {
                self.pop_frame();
                continue;
            }
            let next = match self.stack.last_mut() {
                None => None,
                Some(f) if f.idx >= f.children.len() => None,
                Some(f) => {
                    let name = f.children[f.idx].clone();
                    f.idx += 1;
                    Some((
                        f.src.clone(),
                        f.dst.clone(),
                        name,
                        f.deep,
                        f.first_inherited,
                    ))
                }
            };
            let Some((src, dst, name, deep, first)) = next else {
                self.pop_frame();
                continue;
            };
            let s = self.join_under(&src, &name);
            let d = self.join_under(&dst, &name);
            self.inherited_first = first;
            if !self.copy_internal(&s, &d, 0, deep, false) {
                self.io.set_failed(1);
            }
            // `new_first_dir_created |= first_dir_created` (copy.c:879): the value the
            // child published — for a directory, what its own walk accumulated.
            if let Some(f) = self.stack.last_mut() {
                f.accum |= self.inherited_first;
            }
        }
    }

    /// A source directory whose copy has begun: its entries, and everything the end of the
    /// walk needs. The arguments are `copy_dir`'s own (`new_dst`, `omitted_permissions`,
    /// `dst_mode`/`restore_dst_mode`), which is why there are so many of them. `from`: the
    /// source directory, and whether a link led to it.
    #[allow(clippy::too_many_arguments)] // copy_dir's parameters, one per name in the C
    fn push_frame(
        &mut self,
        src: &Path,
        dst: &Path,
        src_meta: &FileMeta,
        deref: Dereference,
        new_dst: bool,
        omitted: u32,
        restore_dst: Option<u32>,
        from: io::Result<(DirHandle, bool)>,
        into: Rc<DirHandle>,
    ) {
        let above = self.stack.last().map_or(0, |f| f.links);
        // A listing cut short by an error is an error, as in `savedir`: nothing is copied from
        // it, and it is said.
        let listed = from.and_then(|(d, link)| match d.entries() {
            (v, None) => Ok((d, link, v)),
            (_, Some(e)) => Err(e),
        });
        let (from, links, children) = match listed {
            Ok((d, link, v)) => (Some(d), above + u32::from(link), Self::in_order(v)),
            Err(e) => {
                // "This diagnostic is a bit vague because savedir can fail in several
                // different ways." (copy.c:837-841)
                self.fail(
                    format!("cannot access {}", Self::q(src.as_os_str())),
                    src,
                    &e,
                );
                (None, above, Vec::new())
            }
        };
        // -H: the arguments of the command line are followed, but what the recursion finds
        // is not (copy.c:849-851).
        let deep = if deref == Dereference::CommandLine {
            Dereference::Never
        } else {
            deref
        };
        let first_inherited = self.inherited_first;
        self.stack.push(DirFrame {
            src: src.to_path_buf(),
            dst: dst.to_path_buf(),
            id: src_meta.identity(),
            children,
            idx: 0,
            deep,
            first_inherited,
            accum: false,
            src_meta: src_meta.clone(),
            new_dst,
            omitted,
            restore_dst,
            from,
            into,
            links,
        });
    }

    /// A finished directory: `copy_dir` returns, and the `copy_internal` tail after it runs.
    fn pop_frame(&mut self) {
        let f = match self.stack.pop() {
            Some(f) => f,
            None => return,
        };
        self.inherited_first = f.accum;
        let keep = &self.a.preserve;
        if !(keep.timestamps
            || keep.ownership
            || keep.mode
            || keep.explicit_no_mode
            || keep.xattr
            || f.omitted != 0
            || f.restore_dst.is_some())
        {
            return;
        }
        let xattrs = match &f.from {
            Some(d) if keep.xattr => d.xattrs().unwrap_or_default(),
            _ => Vec::new(),
        };
        match f.into.pin() {
            Ok(p) => {
                self.restore(
                    &f.dst,
                    &f.src_meta,
                    To::Held(&p),
                    xattrs,
                    &Restore {
                        new_dst: f.new_dst,
                        omitted_permissions: f.omitted,
                        restore_dst: f.restore_dst,
                        ..Restore::of(RestoreKind::Copy)
                    },
                );
            }
            Err(e) => self.fail(
                format!("cannot stat {}", Self::q(f.dst.as_os_str())),
                &f.dst,
                &e,
            ),
        }
    }

    /// `savedir (src_name_in, SAVEDIR_SORT_FASTREAD)` (copy.c:834): the entries in
    /// **inode order** — `direntry_cmp_inode` (lib/savedir.c:59-67, 69-77) is what that
    /// option means, not the raw `readdir` order. Without `d_ino` (a platform that has none)
    /// the listing order is kept.
    fn in_order(mut entries: Vec<DirEntry>) -> Vec<OsString> {
        if entries.iter().all(|e| e.inode.is_some()) {
            entries.sort_by_key(|e| e.inode.unwrap_or_default());
        }
        entries.into_iter().map(|e| e.name).collect()
    }

    // ------------------------------------------------------ names and open directories

    /// The entry `p` of the source: through the open directory being copied, else (an
    /// operand) by path.
    fn from<'x>(&'x self, p: &'x Path) -> At<'x> {
        let dir = self.stack.last().filter(|f| p.parent() == Some(&f.src));
        self.ctx.fs().at(dir.and_then(|f| f.from.as_ref()), p)
    }

    /// The same on the destination's side, where an operand's entry may be in the target
    /// directory.
    fn to<'x>(&'x self, p: &'x Path) -> At<'x> {
        self.ctx.fs().at(self.dir_of(p).map(Rc::as_ref), p)
    }

    fn src_stat(&self, src: &Path, follow: bool) -> io::Result<FileMeta> {
        if src.as_os_str().len() >= PATH_MAX {
            return Err(io::Error::from_errno(crate::platform::ENAMETOOLONG));
        }
        if self.stack.last().is_some_and(|f| f.links > MAX_LINKS) {
            return Err(io::Error::from_errno(ELOOP));
        }
        self.from(src).metadata(follow)
    }

    fn dst_stat(&self, dst: &Path, follow: bool) -> io::Result<FileMeta> {
        // the reference's name is relative to the target directory
        let above = self.target.as_ref();
        let above = above.map_or(0, |(t, _)| t.as_os_str().len() + 1);
        if dst.as_os_str().len() >= PATH_MAX + above {
            return Err(io::Error::from_errno(crate::platform::ENAMETOOLONG));
        }
        if let Some(d) = self.itself.as_ref().filter(|_| self.stack.is_empty()) {
            return d.metadata();
        }
        self.to(dst).metadata(follow)
    }

    /// The source directory, open, and whether its name is a link (followed only when the
    /// options say so).
    fn open_source(&self, src: &Path, follow: bool) -> io::Result<(DirHandle, bool)> {
        let at = self.from(src);
        match at.open_dir() {
            Ok(d) => Ok((d, false)),
            Err(e) if follow && matches!(e.errno(), Some(ELOOP) | Some(ENOTDIR)) => {
                Ok((at.open_dir_following()?, true))
            }
            Err(e) => Err(e),
        }
    }

    /// An existing destination directory, `m` when it was looked at, to be merged into.
    fn enter_existing(&self, dst: &Path, m: Option<&FileMeta>) -> io::Result<Rc<DirHandle>> {
        if let Some(d) = self.itself.as_ref().filter(|_| self.stack.is_empty()) {
            return Ok(d.clone()); // `cp -R d/. target`
        }
        let d = self.to(dst).enter_dir(false)?;
        if let Some(m) = m
            && Self::replaced(m, &d.metadata()?, &d)
        {
            return Err(io::Error::other("it was replaced while being copied"));
        }
        Ok(Rc::new(d))
    }

    /// Whether the directory `d`, now `is`, is another than the one described by `was`. A
    /// file system mounted there since (an automounter's) is not a replacement, and only a
    /// local file system is sure to keep its inode numbers.
    fn replaced(was: &FileMeta, is: &FileMeta, d: &DirHandle) -> bool {
        match (was.identity(), is.identity()) {
            (Some(a), Some(b)) => a.0 == b.0 && a.1 != b.1 && d.is_local(),
            _ => false,
        }
    }

    /// The directory open for the entry `dst`, if there is one.
    fn dir_of(&self, dst: &Path) -> Option<&Rc<DirHandle>> {
        match self.stack.last() {
            Some(f) => (dst.parent() == Some(&f.dst)).then_some(&f.into),
            None => {
                let base = self.base.as_ref();
                base.filter(|(b, _)| dst.parent() == Some(b))
                    .map(|(_, d)| d)
            }
        }
    }

    /// The source `m` is at `dst` now, in the file `file`; `new`: that was made for it.
    fn made(&mut self, m: &FileMeta, dst: &Path, file: Option<DevIno>, new: bool) {
        let Some(id) = m.identity().filter(|id| self.copied.contains_key(id)) else {
            return;
        };
        let mut ids: Vec<DevIno> = file.into_iter().collect();
        if !new {
            let entry = self.dst_stat(dst, false).ok();
            let entry = entry.filter(|m| m.kind == FileKind::Symlink);
            ids.extend(entry.and_then(|m| m.identity()));
        }
        // not where an inode number may change by itself
        if self.dir_of(dst).is_some_and(|d| !d.is_local()) {
            ids.clear();
        }
        // the record names the first copy: a later one of the same source is another file
        if let Some(c) = self.copied.get_mut(&id).filter(|c| c.name == dst) {
            c.ids = ids;
        }
    }

    /// `do_copy`'s argument handling (cp.c:615-700): decide the target directory, then
    /// build the pairs. `None` means the run is over — a fatal argument error, which in
    /// GNU is `error (EXIT_FAILURE, …)`: no further argument is looked at. The sources that go
    /// into the target directory, or the one pair without one.
    fn pairs(&mut self) -> Option<(&'a [OsString], Option<Pair>)> {
        let files: &'a [OsString] = &self.a.operands;
        // `-t`: the target directory is an option, and must be a directory.
        if let Some(t) = &self.a.target_directory {
            let t = Path::new(t);
            // GNU *opens* it (`O_PATHSEARCH | O_DIRECTORY`, lib/targetdir.c:81), which is
            // where the errno comes from, and puts every operand into what it opened.
            match self.ctx.fs().enter_dir(t, true) {
                Ok(d) => self.target = Some((t.to_path_buf(), Rc::new(d))),
                Err(e) => {
                    self.fail(
                        format!("target directory {}", Self::q(t.as_os_str())),
                        t,
                        &e,
                    );
                    return None;
                }
            }
            return Some((files, None));
        }
        // Otherwise the last operand is a candidate target directory (pitfall 3) — unless
        // `-T` said it is not one (cp.c:622-633): with `-T` the operand is never opened as
        // a directory and `new_dst` stays false, so `copy` gets `-new_dst == 0` and
        // `copy_internal` stats the destination itself. That is how `cp -T f d` finds the
        // directory and says `cannot overwrite directory`.
        let last = match files.last() {
            // `parse` leaves two operands or more here (cp.c:615-622 is the only way out);
            // with none there is nothing to copy and no argument error to report.
            Some(os) => Path::new(os),
            None => return None,
        };
        if !self.a.no_target_directory {
            match self.ctx.fs().enter_dir(last, true) {
                Ok(d) => {
                    self.target = Some((last.to_path_buf(), Rc::new(d)));
                    return Some((&files[..files.len() - 1], None));
                }
                Err(e) => {
                    if files.len() > 2 {
                        // cp.c:671-675: `error (EXIT_FAILURE, err, "target %s", quoteaf (…))`.
                        self.fail(format!("target {}", Self::q(last.as_os_str())), last, &e);
                        return None;
                    }
                }
            }
        }
        if self.a.parents {
            // cp.c:777-781: with two operands and no target directory, `--parents` has
            // nowhere to put the path.
            self.say(
                "with --parents, the destination must be a directory\n\
                 Try 'cp --help' for more information."
                    .to_string(),
            );
            return None;
        }
        let (src, dst) = (Path::new(&files[0]), Path::new(&files[1]));
        // `-new_dst` (cp.c:806): the destination may still exist as a dangling symlink, so a
        // missing one is passed as `-1`, not `1`. With `-T` there was no probe at all:
        // `new_dst` is false, and `copy_internal` stats the destination itself.
        let known_missing = !self.a.no_target_directory
            && matches!(
                self.ctx.fs().metadata(dst, true),
                Err(e) if e.errno() == Some(ENOENT)
            );
        let pair = Pair {
            src: src.to_path_buf(),
            dst: dst.to_path_buf(),
            nonexistent_dst: if known_missing { -1 } else { 0 },
            parents: Vec::new(),
            refused: false,
            dir: None,
            itself: None,
        };
        Some((&[], Some(pair)))
    }

    /// The pair for one source under a target directory: the destination is the source's
    /// last component, or its whole path with `--parents` (cp.c:703-745).
    fn pair_under_target(&mut self, target: &Path, src: &Path) -> Pair {
        let sb = src.as_os_str().as_encoded_bytes();
        if self.a.parents {
            // `arg_no_trailing_slash`, then the whole thing under the target.
            let mut s = sb.to_vec();
            paths::strip_trailing_slashes(&mut s);
            let (dst, at) = paths::file_name_concat(target.as_os_str().as_encoded_bytes(), &s);
            let dst = crate::platform::path_from_bytes(&dst);
            let mut parents = Vec::new();
            let made = self.make_dir_parents(&dst, at, &mut parents);
            let Some(dir) = made else {
                return Pair {
                    src: src.to_path_buf(),
                    dst,
                    nonexistent_dst: 0,
                    parents,
                    dir: None,
                    itself: None,
                    refused: true,
                };
            };
            let itself = match paths::basename(&s) {
                b"." => Some(dir.clone()),
                b".." => match dir.enter_parent() {
                    Ok(d) => Some(Rc::new(d)),
                    Err(e) => {
                        let m = format!("cannot access {}", Self::q(dst.as_os_str()));
                        self.fail(m, &dst, &e);
                        return Pair {
                            src: src.to_path_buf(),
                            dst,
                            nonexistent_dst: 0,
                            parents,
                            dir: None,
                            itself: None,
                            refused: true,
                        };
                    }
                },
                _ => None,
            };
            let dir = dst.parent().map(|p| (p.to_path_buf(), dir));
            return Pair {
                src: src.to_path_buf(),
                dst,
                nonexistent_dst: 0,
                parents,
                dir: dir.filter(|_| itself.is_none()),
                itself,
                refused: false,
            };
        }
        // `arg_base = last_component (arg); strip_trailing_slashes (arg_base);
        //  arg_base += STREQ (arg_base, "..")` — for `cp -R source/.. dest`, don't copy
        // into `dest/..` (cp.c:736-741) but into `dest/.`.
        let at = paths::last_component(sb);
        let mut base = sb[at..].to_vec();
        paths::strip_trailing_slashes(&mut base);
        if base == b".." {
            base.pop();
        }
        let (dst, _) = paths::file_name_concat(target.as_os_str().as_encoded_bytes(), &base);
        // with no name of its own the destination is the target directory itself
        let named = !base.is_empty() && base != b".";
        Pair {
            src: src.to_path_buf(),
            dst: crate::platform::path_from_bytes(&dst),
            nonexistent_dst: 0,
            parents: Vec::new(),
            refused: false,
            dir: self.target.clone().filter(|_| named),
            itself: self.target.clone().filter(|_| !named).map(|(_, d)| d),
        }
    }

    /// `make_dir_parents_private` (cp.c:400-595): make the directories of the source path
    /// under the target, each announced as `printf ("%s -> %s\n", src, dir)` — the two
    /// names **unquoted**, unlike every other `-v` line (measured; cp.c:520-521).
    ///
    /// `dst` is the destination name and `src_offset` the index in it where the source
    /// name begins (`arg_in_concat`). The answer is the directory `dst` goes into, reached
    /// from the target directory one name at a time.
    fn make_dir_parents(
        &mut self,
        dst: &Path,
        src_offset: usize,
        out: &mut Vec<ParentDir>,
    ) -> Option<Rc<DirHandle>> {
        let fs = self.ctx.fs().clone();
        let mut dir = self.target.as_ref()?.1.clone();
        let dbs = dst.as_os_str().as_encoded_bytes();
        let dirlen = paths::dir_len(dbs);
        // "Succeed immediately if the parent of CONST_DIR must already exist, as the target
        // directory has already been checked." (cp.c:414-417)
        if dirlen <= src_offset {
            return Some(dir);
        }
        let parent = crate::platform::path_from_bytes(&dbs[..dirlen]);
        // Two names for the same stretch of the destination path, as in the C: `src` starts
        // at the source text *with its leading slashes*, because that is the name `stat` is
        // called with (cp.c:421 `src = dir + src_offset`), and it is what the unquoted
        // `--parents` verbose line prints — `/tmp -> t/tmp` for `cp --parents /tmp/x/y t`,
        // measured. `first` is the same text with the slashes skipped (`dst_reldir`, the
        // name the destination is checked by, and where the component search starts).
        let base = src_offset;
        let mut first = src_offset;
        while dbs.get(first) == Some(&b'/') {
            first += 1; // `while (*dst_reldir == '/') dst_reldir++;` (cp.c:427)
        }
        let known = self.parents.contains_key(&parent);
        let whole = known
            || match fs.metadata(&parent, true) {
                Ok(m) if m.kind != FileKind::Dir => {
                    // cp.c:571: `error (0, 0, "%s exists but is not a directory", quoteaf (…))`
                    self.say(format!(
                        "{} exists but is not a directory",
                        Self::q(parent.as_os_str())
                    ));
                    return None;
                }
                Ok(_) => true,
                Err(_) => false,
            };
        // The loop over the slashes of the source part: truncate it at each slash and make
        // the matching directory (cp.c:440-530).
        let mut i = first;
        while let Some(k) = dbs[i..].iter().position(|b| *b == b'/') {
            let cut = i + k;
            i = cut + 1;
            while dbs[i..].first().is_some_and(|b| *b == b'/') {
                i += 1; // "given file names containing multiple adjacent slashes"
            }
            if cut == first || dbs[first..cut].is_empty() {
                continue;
            }
            let src_part = &dbs[base..cut];
            let dst_part = &dbs[..cut];
            let src_dir = crate::platform::path_from_bytes(src_part);
            let dst_dir = crate::platform::path_from_bytes(dst_part);
            let up = dir.clone();
            let at = fs.at(Some(&up), &dst_dir);
            // `.` and `..` are asked of the directory we are in: by name they would be wherever
            // that leads now
            let mut named = match paths::basename(dst_part) {
                b"." => Some(Ok(dir.clone())),
                b".." => Some(dir.enter_parent().map(Rc::new)),
                _ => None,
            };
            let entered = match &named {
                Some(_) => None,
                None => self.parents.get(&dst_dir).cloned(),
            };
            if let Some(None) = entered {
                let e = io::Error::other("it was replaced while it was being made");
                self.fail(
                    format!("cannot access {}", Self::q(dst_dir.as_os_str())),
                    &dst_dir,
                    &e,
                );
                return None;
            }
            let entered = entered.flatten();
            let there = match (&mut named, &entered) {
                (Some(Ok(_)), _) => Ok(FileKind::Dir),
                (Some(Err(e)), _) => Err(std::mem::replace(e, io::Error::from_errno(ENOENT))),
                (None, Some(d)) => d.metadata().map(|m| m.kind),
                (None, None) => at.metadata(true).map(|m| m.kind),
            };
            let there = match there {
                // all of the path was there: without this directory the next would be looked
                // for, and the file put, in the one before it
                Err(e) if whole => {
                    let m = format!("cannot access {}", Self::q(dst_dir.as_os_str()));
                    self.fail(m, &dst_dir, &e);
                    return None;
                }
                t => t,
            };
            let missing = there.is_err();
            // `stat (src, &src_st)`, and its failure message (cp.c:455-465).
            let keep = &self.a.preserve;
            let asked = missing || keep.ownership || keep.mode || keep.timestamps;
            let mut src_st = None;
            if asked && !whole {
                let st = match fs.metadata(&src_dir, true) {
                    Ok(st) if st.kind != FileKind::Dir => Err(io::Error::from_errno(ENOTDIR)),
                    st => st,
                };
                match st {
                    Ok(st) => src_st = Some(st),
                    Err(e) => {
                        let name = Self::q(src_dir.as_os_str());
                        self.fail(format!("failed to get attributes of {name}"), &src_dir, &e);
                        return None;
                    }
                }
            }
            if there.as_ref().is_ok_and(|k| *k != FileKind::Dir) {
                self.say(format!(
                    "{} exists but is not a directory",
                    Self::q(dst_dir.as_os_str())
                ));
                return None;
            }
            if !missing {
                // what is there is used as it is, a link to a directory included
                let keep = named.is_none();
                let open = || at.enter_dir(true).map(Rc::new);
                dir = match named
                    .take()
                    .unwrap_or_else(|| entered.map_or_else(open, Ok))
                {
                    Ok(d) => d,
                    Err(e) => {
                        self.fail(
                            format!("cannot access {}", Self::q(dst_dir.as_os_str())),
                            &dst_dir,
                            &e,
                        );
                        return None;
                    }
                };
                if keep {
                    self.parents.insert(dst_dir.clone(), Some(dir.clone()));
                }
            }
            if whole {
                continue;
            }
            let Some(src_st) = src_st else {
                continue;
            };
            if !missing {
                out.push(ParentDir {
                    dst: dst_dir,
                    meta: src_st,
                    dir: dir.clone(),
                    omitted: 0,
                    restore: None,
                });
                continue;
            }
            // The mode `mkdir` is asked for, and the temporary `u+rwx` it may need
            // (cp.c:495-545).
            let src_mode = src_st.mode.unwrap_or(0o777) & CHMOD_MODE_BITS;
            let omitted = src_mode
                & if self.a.preserve.ownership {
                    S_IRWXG | S_IRWXO
                } else if self.a.preserve.mode {
                    S_IWGRP | S_IWOTH
                } else {
                    0
                };
            let mkdir_mode = if self.a.preserve.explicit_no_mode {
                S_IRWXUGO
            } else {
                src_mode
            };
            let mkdir_mode = mkdir_mode & CHMOD_MODE_BITS & !omitted;
            let new = match (named, there) {
                (Some(_), Err(e)) => Err(e), // `..` is not made
                _ => at.create_dir_pinned(mkdir_mode),
            };
            let new = match new {
                Ok(p) => p,
                Err(e) => {
                    if e.errno().is_none() {
                        self.parents.insert(dst_dir.clone(), None); // made, and replaced
                    }
                    self.fail(
                        format!("cannot make directory {}", Self::q(dst_dir.as_os_str())),
                        &dst_dir,
                        &e,
                    );
                    return None;
                }
            };
            if self.announce(&src_dir, &dst_dir, op::MKDIR_PARENTS) == Flow::Stop {
                return None;
            }
            // "We need search and write permissions to the new directory": give them to the
            // owner, and remember to take them back if they were not asked for
            // (cp.c:527-553).
            let cur = match new.metadata() {
                Ok(m) => m,
                Err(e) => {
                    self.fail(
                        format!(
                            "failed to get attributes of {}",
                            Self::q(dst_dir.as_os_str())
                        ),
                        &dst_dir,
                        &e,
                    );
                    return None;
                }
            };
            let cur_mode = cur.mode.unwrap_or(0) & CHMOD_MODE_BITS;
            if cur_mode & S_IRWXU != S_IRWXU
                && let Err(e) = new.set_mode(cur_mode | S_IRWXU)
            {
                self.fail(
                    format!("setting permissions for {}", Self::q(dst_dir.as_os_str())),
                    &dst_dir,
                    &e,
                );
                return None;
            }
            dir = match at.enter_dir(false).and_then(|d| new.holds(d)) {
                Ok(d) => Rc::new(d),
                Err(e) => {
                    self.parents.insert(dst_dir.clone(), None);
                    self.fail(
                        format!("cannot access {}", Self::q(dst_dir.as_os_str())),
                        &dst_dir,
                        &e,
                    );
                    return None;
                }
            };
            self.parents.insert(dst_dir.clone(), Some(dir.clone()));
            out.push(ParentDir {
                dst: dst_dir,
                meta: src_st,
                dir: dir.clone(),
                omitted,
                restore: (cur_mode & S_IRWXU != S_IRWXU).then_some(cur_mode),
            });
        }
        Some(dir)
    }

    /// `re_protect` (cp.c:302-370): the directories `--parents` made get their times, then
    /// their owner, then their mode — the same order as every other preservation
    /// (pitfall 5).
    fn re_protect(&mut self, attrs: &[ParentDir]) {
        let keep = &self.a.preserve;
        let any = keep.timestamps || keep.ownership || keep.mode;
        // the last first: `a/b/..` is `a` again, whose own entry has the last word
        for p in attrs.iter().rev() {
            if !any && p.omitted == 0 && p.restore.is_none() {
                continue;
            }
            match p.dir.pin() {
                // `re_protect` (cp.c:300-372) adjusts times, then ownership, then the mode of
                // a directory `--parents` made, and reaches no attribute call.
                Ok(to) => {
                    let r = Restore {
                        new_dst: true,
                        omitted_permissions: p.omitted,
                        restore_dst: p.restore,
                        ..Restore::of(RestoreKind::Parents)
                    };
                    self.restore(&p.dst, &p.meta, To::Held(&to), Vec::new(), &r);
                }
                Err(e) => self.fail(
                    format!("cannot stat {}", Self::q(p.dst.as_os_str())),
                    &p.dst,
                    &e,
                ),
            }
        }
    }
}

// ------------------------------------------------ one file or directory (copy_internal)
/// `should_dereference` (copy.c:2152-2160).
fn should_dereference(d: Dereference, command_line_arg: bool) -> bool {
    match d {
        Dereference::Always => true,
        Dereference::CommandLine => command_line_arg,
        Dereference::Never | Dereference::Undefined => false,
    }
}

/// `drelname` (copy.c:2217-2218): `char const *drelname = *dst_relname ? dst_relname :
/// ".";`. This is the name the reference *looks a destination up* through — its
/// `fstatat` (copy.c:2312), `same_file_ok` (copy.c:2346), the `mkdirat`/`fstatat`/
/// `lchmodat` of a directory it makes (copy.c:2941, 2952, 2966) and the preservation tail
/// (`utimensat`, `set_owner`, `fstatat`, `lchmodat`: copy.c:3253, 3268, 3322, 3336). An
/// EMPTY destination operand is therefore the current directory for those, while the name as
/// given is what every create, unlink and rename uses — `openat (dst_dirfd, dst_relname,
/// …)` (copy.c:1291, 1456), `unlinkat`, `force_linkat`, `make_relative_symlink` — and what
/// every message quotes. That split is why `cp f ''` says `cannot create regular file '':
/// No such file or directory` (no destination lookup happens for a regular source:
/// copy.c:2316 answers from `nonexistent_dst < 0`) while `cp -r d ''` copies into the
/// current directory with status 0.
///
/// The core refuses an empty path in every `AuthFs` call
/// (`crates/gvnix-applet-api/src/fs.rs:425-431`, api-0.63), so this is the only place `''`
/// may name something, and it is the place copy.c does it.
fn drelname(dst: &Path) -> &Path {
    if dst.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dst
    }
}

/// `SAME_INODE` (lib/same-inode.h).
fn same_inode(a: &FileMeta, b: &FileMeta) -> bool {
    match (a.identity(), b.identity()) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

/// `SAME_OWNER_AND_GROUP` (copy.c:82).
fn same_owner(a: &FileMeta, b: &FileMeta) -> bool {
    a.uid == b.uid && a.gid == b.gid
}

impl Copier<'_> {
    /// `copy_internal` (copy.c:2197-3385). `deref` is this level's `x->dereference`:
    /// `copy_dir` turns `DEREF_COMMAND_LINE_ARGUMENTS` into `DEREF_NEVER` for what it
    /// finds (-H, copy.c:849-851).
    #[allow(clippy::too_many_arguments)]
    fn copy_internal(
        &mut self,
        src: &Path,
        dst: &Path,
        nonexistent_dst: i8,
        deref: Dereference,
        command_line_arg: bool,
    ) -> bool {
        let a = self.a;

        // 1. The source: `follow_fstatat`, with `AT_SYMLINK_NOFOLLOW` only for -P/-d/-a
        // (copy.c:2244-2262). Note that -H *does* follow here: only the deeper levels are
        // switched to DEREF_NEVER.
        let mut src_meta = match self.src_stat(src, deref != Dereference::Never) {
            Ok(m) => m,
            Err(e) => {
                self.fail(format!("cannot stat {}", Self::q(src.as_os_str())), src, &e);
                return false;
            }
        };
        let src_kind = src_meta.kind;

        // 2. Pitfall 1: a directory without -r (copy.c:2264-2272).
        if src_kind == FileKind::Dir && !a.recursive {
            self.say(format!(
                "-r not specified; omitting directory {}",
                Self::q(src.as_os_str())
            ));
            return false;
        }

        // 3. The same source twice on the command line (copy.c:2277-2288).
        if command_line_arg
            && self.src_info
            && let Some(id) = src_meta.identity()
        {
            let dup = match self.seen_src.get(&id) {
                // the names recorded under this inode: a hit needs `same_nameat` too
                // (lib/hash-triple.c:39-45 `triple_compare`), not the inode alone.
                Some(names) => names.iter().any(|n| {
                    let other = crate::platform::path_from_bytes(n);
                    self.same_name((&other, None), (src, None))
                }),
                None => false,
            };
            if src_kind != FileKind::Dir && dup {
                self.warn(format!(
                    "warning: source file {} specified more than once",
                    Self::q(src.as_os_str())
                ));
                return true;
            }
            self.seen_src
                .entry(id)
                .or_default()
                .push(src.as_os_str().as_encoded_bytes().to_vec());
        }

        let deref_now = should_dereference(deref, command_line_arg);
        let mut new_dst = nonexistent_dst > 0;
        let mut dst_meta: Option<FileMeta> = None;
        let mut have_dst_lstat = false;

        // 4'. `drelname`: the destination is looked up through this, created and quoted
        // through `dst` (see [`drelname`]). Every lookup below, and `same_file_ok`'s,
        // answers as the reference's does; the messages keep naming the operand as typed.
        let dst_lookup = drelname(dst);

        // 4. The destination, if it might exist (copy.c:2295-2330). A regular source is
        // followed through a symlink (the copy writes through it); anything else, and any
        // `-s`/`-l`/`--remove-destination`, is not.
        if nonexistent_dst <= 0 {
            let use_lstat = matches!(src_kind, FileKind::Dir | FileKind::Symlink)
                || (a.recursive && src_kind != FileKind::File)
                || a.symbolic_link
                || a.hard_link
                || a.unlink_dest_before_opening;
            if !use_lstat && nonexistent_dst < 0 {
                new_dst = true;
            } else {
                match self.dst_stat(dst_lookup, !use_lstat) {
                    Ok(m) => {
                        have_dst_lstat = use_lstat;
                        dst_meta = Some(m);
                    }
                    Err(e) => {
                        if e.errno() == Some(ELOOP) && a.unlink_dest_after_failed_open {
                            // "leave new_dst=false so we unlink later" (copy.c:2322)
                        } else if e.errno() != Some(ENOENT) {
                            self.fail(format!("cannot stat {}", Self::q(dst.as_os_str())), dst, &e);
                            return false;
                        } else {
                            new_dst = true;
                        }
                    }
                }
            }
        }

        // 5. An existing destination: the checks that decide whether the copy happens at
        // all (copy.c:2332-2606).
        if let Some(dm) = dst_meta.clone() {
            // 5a. Pitfall 2: the same file. Not asked when `-n`/`--update=none` will skip
            // the copy anyway (copy.c:2343-2350).
            let skipping = matches!(a.update, Update::None | Update::NoClobber);
            let mut return_now = false;
            if !skipping
                && !self.same_file_ok(src, &src_meta, dst_lookup, &dm, deref, &mut return_now)
            {
                self.say(format!(
                    "{} and {} are the same file",
                    Self::q(src.as_os_str()),
                    Self::q(dst.as_os_str())
                ));
                return false;
            }

            // 5b. `-u`: the destination is not older (copy.c:2352-2388).
            if a.update == Update::Older
                && src_kind != FileKind::Dir
                && !older(&dm, &src_meta, a.preserve.timestamps)
            {
                if let Some(id) = src_meta.identity() {
                    let earlier = self.remember_copied(dst, id);
                    if earlier.is_none() {
                        self.made(&src_meta, dst, dm.identity(), false);
                    }
                    if let Some((ef, _)) = earlier {
                        // "we currently replace DST_NAME unconditionally, even if it was a
                        // newer separate file" (copy.c:2378-2380)
                        let to = LinkTo::Copy(&src_meta);
                        if !self.create_hard_link(&ef, to, dst, true, a.verbose, deref_now) {
                            return false; // the record is the first copy's
                        }
                    }
                }
                // The destination is up to date: nothing is copied, and that is not a
                // failure (copy.c:2391-2393 — `skipped = true; goto skip`).
                return self.announce_skip(src, dst);
            }

            // 5c. `-n` / `--update=none` (copy.c:2404-2430). The pinned reference is the
            // Ubuntu build, in which `-n` *is* `--update=none`: nothing is printed (9.4's
            // own `not replacing %s` is absent — measured) and the status stays 0.
            if skipping && src_kind != FileKind::Dir {
                return self.announce_skip(src, dst);
            }
            // `cp -l s s`: the file is its own destination and linking it is a no-op that
            // succeeds (copy.c:2343-2350, 2444). A pair that was considered and needed
            // nothing is `op: "skip"`: `op` has no "no-op" (card §4).
            if return_now {
                return self.announce_skip(src, dst);
            }

            // 5d. A directory and a non-directory do not replace each other
            // (copy.c:2447-2495, pitfall 3's relatives).
            if dm.kind != FileKind::Dir {
                if src_kind == FileKind::Dir {
                    self.say(format!(
                        "cannot overwrite non-directory {} with directory {}",
                        Self::q(dst.as_os_str()),
                        Self::q(src.as_os_str())
                    ));
                    return false;
                }
                // Two sources that land on one just-created destination (copy.c:2504-2512).
                if command_line_arg
                    && self.dest_info
                    && let Some(id) = dm.identity()
                    && Self::seen(&self.seen_dst, dst.as_os_str(), id)
                {
                    self.say(format!(
                        "will not overwrite just-created {} with {}",
                        Self::q(dst.as_os_str()),
                        Self::q(src.as_os_str())
                    ));
                    return false;
                }
            }
            if src_kind != FileKind::Dir && dm.kind == FileKind::Dir {
                self.say(format!(
                    "cannot overwrite directory {} with non-directory",
                    Self::q(dst.as_os_str())
                ));
                return false;
            }

            // 5e. Unlink the destination first when that is what the options ask for
            // (copy.c:2587-2605): `--remove-destination`; a multi-linked destination while
            // preserving links; or a non-regular source with `-P`.
            if dm.kind != FileKind::Dir
                && (a.unlink_dest_before_opening
                    || (a.preserve.links && dm.nlink.unwrap_or(1) > 1)
                    || (deref == Dereference::Never && src_kind != FileKind::File))
            {
                match self.to(dst).remove_file() {
                    Ok(()) => {
                        new_dst = true;
                        if a.verbose && self.announce_removal(dst) == Flow::Stop {
                            return true;
                        }
                    }
                    Err(e) if e.errno() == Some(ENOENT) => {}
                    Err(e) => {
                        self.fail(
                            format!("cannot remove {}", Self::q(dst.as_os_str())),
                            dst,
                            &e,
                        );
                        return false;
                    }
                }
            }
        }

        // 6. Never write through a symlink this run created (copy.c:2608-2638).
        if command_line_arg && self.dest_info {
            let l = if have_dst_lstat {
                dst_meta.clone()
            } else {
                self.dst_stat(dst_lookup, false).ok()
            };
            if let Some(l) = l
                && l.kind == FileKind::Symlink
                && let Some(id) = l.identity()
                && Self::seen(&self.seen_dst, dst.as_os_str(), id)
            {
                self.say(format!(
                    "will not copy {} through just-created symlink {}",
                    Self::q(src.as_os_str()),
                    Self::q(dst.as_os_str())
                ));
                return false;
            }
        }

        // 7. `-v` announces a non-directory before the work is done; a directory is
        // announced when it is actually created (copy.c:2641-2647).
        if a.verbose && src_kind != FileKind::Dir {
            let what = if a.symbolic_link {
                op::SYMLINK
            } else if a.hard_link {
                op::LINK
            } else {
                op::COPY
            };
            if self.announce(src, dst, what) == Flow::Stop {
                return true;
            }
        }

        // 8. The `(dev,ino)` → destination records (copy.c:2662-2690). They serve two
        // purposes: preserving hard links, and noticing that this directory has already
        // been made (pitfall 6).
        let mut earlier: Option<Earlier> = None;
        if let Some(id) = src_meta.identity() {
            if a.recursive && src_kind == FileKind::Dir {
                // "Also, with --recursive, record dev/ino of each command-line directory.
                // We'll use that info to detect this problem: cp -R dir dir" (copy.c:2659-2660).
                // Recording *and* returning what was there before is the whole branch: the
                // second command-line directory is the one that gets the warning below.
                earlier = if command_line_arg {
                    self.remember_copied(dst, id)
                } else {
                    self.copied
                        .get(&id)
                        .map(|c| (c.name.clone(), c.dir.clone()))
                };
            } else if a.preserve.links
                && !a.hard_link
                && (src_meta.nlink.unwrap_or(1) > 1
                    || (command_line_arg && deref == Dereference::CommandLine)
                    || deref == Dereference::Always)
            {
                earlier = self.remember_copied(dst, id);
            }
        }

        // 9. A source already copied, or a directory already made (copy.c:2694-2756).
        let first = earlier.is_none(); // else the record is the earlier copy's, and stays
        if let Some((ef, ef_dir)) = earlier {
            let ef_at = (ef.as_path(), self.target_of(&ef).and(ef_dir.as_ref()));
            if src_kind == FileKind::Dir {
                let top_src = self.top_src.clone().unwrap_or_else(|| src.to_path_buf());
                let top_dst = self.top_dst.clone().unwrap_or_else(|| dst.to_path_buf());
                if self.same_name((src, None), ef_at) {
                    self.say(format!(
                        "cannot copy a directory, {}, into itself, {}",
                        Self::q(top_src.as_os_str()),
                        Self::q(top_dst.as_os_str())
                    ));
                    self.into_self = true;
                    return self.un_backup(&src_meta, first);
                } else if self.same_name((dst, self.target_of(dst)), ef_at) {
                    self.warn(format!(
                        "warning: source directory {} specified more than once",
                        Self::q(top_src.as_os_str())
                    ));
                    return true;
                } else if deref == Dereference::Always
                    || (command_line_arg && deref == Dereference::CommandLine)
                {
                    // a directory met twice through symlinks: nothing to say (copy.c:2732)
                } else {
                    // GNU builds the second name with `subst_suffix (dst_name, dst_relname,
                    // earlier_file)` (copy.c:2736) — the target-directory prefix of this
                    // destination, plus the name that was stored when the directory was made
                    // there first. `copied` keeps whole destination names, so the stored name
                    // is that same path already.
                    self.say(format!(
                        "will not create hard link {} to directory {}",
                        Self::q(dst.as_os_str()),
                        Self::q(ef.as_os_str())
                    ));
                    return self.un_backup(&src_meta, first);
                }
            } else {
                let to = LinkTo::Copy(&src_meta);
                if !self.create_hard_link(&ef, to, dst, true, a.verbose, deref_now) {
                    return self.un_backup(&src_meta, first);
                }
                return true;
            }
        }

        // 9'. The source directory is opened before anything is made for it, and must be the one
        // that was looked at, as `copy_reg` asks of a file: another one put at its name is not
        // copied with this one's owner and mode. What keeps it from being read is said later,
        // where the reference finds out.
        let mut source = None;
        if src_kind == FileKind::Dir {
            let mut opened = self.open_source(src, deref_now);
            if let Ok((d, link)) = &opened {
                let above = self.stack.last().map_or(0, |f| f.links);
                if *link && above >= MAX_LINKS {
                    let e = io::Error::from_errno(ELOOP);
                    self.fail(format!("cannot stat {}", Self::q(src.as_os_str())), src, &e);
                    return self.un_backup(&src_meta, first);
                }
                match d.metadata() {
                    Ok(m) if Self::replaced(&src_meta, &m, d) => {
                        self.say(format!(
                            "skipping directory {}, as it was replaced while being copied",
                            Self::q(src.as_os_str())
                        ));
                        return self.un_backup(&src_meta, first);
                    }
                    Ok(m) => src_meta = m,
                    Err(e) => opened = Err(e),
                }
            }
            source = Some(opened);
        }

        // 10. The mode the destination is created with, and the permissions left out until
        // the file is ready (copy.c:2820-2828: "so unauthorized users cannot nip in").
        let dst_mode_bits = src_meta.mode.unwrap_or(0) & CHMOD_MODE_BITS;
        let mut omitted_permissions = dst_mode_bits
            & if a.preserve.ownership {
                S_IRWXG | S_IRWXO
            } else if src_kind == FileKind::Dir {
                S_IWGRP | S_IWOTH
            } else {
                0
            };

        // 11. The copy itself, by kind.
        let mut dest_is_symlink = false;
        let mut restore_dst: Option<u32> = None;
        let mut done = false; // the "-l"/regular cases finish without the preservation tail
        // What was made, held for the tail; `None` when that has nothing to do.
        let mut held: Option<Pinned> = None;
        if let Some(source) = source {
            // A symbolic link whose target is one of the directories above this one: the
            // copy cannot go on (copy.c:2911-2916).
            if let Some(id) = src_meta.identity()
                && self.stack.iter().filter_map(|f| f.id).any(|a| a == id)
            {
                self.say(format!(
                    "cannot copy cyclic symbolic link {}",
                    Self::q(src.as_os_str())
                ));
                return self.un_backup(&src_meta, first);
            }
            let entered = if new_dst || dst_meta.as_ref().is_some_and(|m| m.kind != FileKind::Dir) {
                let mode = dst_mode_bits & !omitted_permissions;
                let made = self.to(dst_lookup).create_dir_pinned(mode);
                let new = match made {
                    Ok(p) => p,
                    Err(e) => {
                        self.fail(
                            format!("cannot create directory {}", Self::q(dst.as_os_str())),
                            dst,
                            &e,
                        );
                        return self.un_backup(&src_meta, first);
                    }
                };
                // The new directory must be enterable and writable by us while it is
                // filled; the mode is put back afterwards (copy.c:2961-2977).
                let dm = match new.metadata() {
                    Ok(m) => m,
                    Err(e) => {
                        self.fail(format!("cannot stat {}", Self::q(dst.as_os_str())), dst, &e);
                        return self.un_backup(&src_meta, first);
                    }
                };
                let cur = dm.mode.unwrap_or(0) & CHMOD_MODE_BITS;
                if cur & S_IRWXU != S_IRWXU {
                    // "We need search and write permissions to the new directory for
                    // writing the directory's contents" (copy.c:2955-2976). The mode the
                    // directory was created with is put back at the end of the copy, which
                    // is why `cp -r` of a `000` directory leaves a `000` behind (measured).
                    if let Err(e) = new.set_mode(cur | S_IRWXU) {
                        self.fail(
                            format!("setting permissions for {}", Self::q(dst.as_os_str())),
                            dst,
                            &e,
                        );
                        return self.un_backup(&src_meta, first);
                    }
                    restore_dst = Some(cur);
                }
                // Record the first directory made for this argument: that is what lets the
                // walk recognize it as an entry of the source (copy.c:2986-2991).
                if !self.inherited_first {
                    if let Some(id) = dm.identity() {
                        self.remember_copied(dst, id);
                    }
                    self.inherited_first = true;
                }
                if a.verbose && self.announce(src, dst, op::MKDIR) == Flow::Stop {
                    return true;
                }
                let entered = self.to(dst_lookup).enter_dir(false);
                entered.and_then(|d| new.holds(d)).map(Rc::new)
            } else {
                // The destination directory is already there: its contents are merged.
                omitted_permissions = 0;
                self.enter_existing(dst_lookup, dst_meta.as_ref())
            };
            let into = match entered {
                Ok(d) => d,
                Err(e) => {
                    self.fail(
                        format!("cannot access {}", Self::q(dst.as_os_str())),
                        dst,
                        &e,
                    );
                    return self.un_backup(&src_meta, first);
                }
            };
            // The walk continues in the caller's loop: a directory's contents are copied
            // before its times, owner and mode are restored, and doing that with calls
            // would put the depth of the source tree on the machine stack (which a
            // `-L` copy of a tree with a `..` link exceeds: measured).
            self.push_frame(
                src,
                dst,
                &src_meta,
                deref,
                new_dst,
                omitted_permissions,
                restore_dst,
                source,
                into,
            );
            return true;
        } else if a.symbolic_link {
            dest_is_symlink = true;
            match self.make_symlink_for_src(src, dst) {
                Ok(p) => held = p,
                Err(()) => return self.un_backup(&src_meta, first),
            }
        } else if a.hard_link {
            // `-l`: a hard link instead of a copy (copy.c:3071-3090). Linux's `link()`
            // does not follow a symbolic link source, which is what `-l -P` wants;
            // `--dereference` asks for the referent.
            done = true;
            let replace = a.unlink_dest_after_failed_open;
            let to = LinkTo::Source(src);
            if !self.create_hard_link(src, to, dst, replace, false, deref_now) {
                return self.un_backup(&src_meta, first);
            }
        } else if src_kind == FileKind::File || (!a.recursive && src_kind != FileKind::Symlink) {
            // `S_ISREG (src_mode) || (x->copy_as_regular && !S_ISLNK (src_mode))`
            // (copy.c:3102-3111) — `&& !S_ISLNK` included. `copy_as_regular` is true unless `-r` was given
            // (cp.c:1225-1226, and `--copy-contents` is out of scope), so a FIFO, socket
            // or device named on the command line is read and copied as a plain file —
            // which is why `cp fifo out` waits for a writer, exactly as the reference does.
            done = true;
            if !self.copy_reg(
                src,
                dst,
                &mut new_dst,
                &src_meta,
                dst_mode_bits & S_IRWXUGO,
                omitted_permissions,
                deref,
            ) {
                return self.un_backup(&src_meta, first);
            }
        } else if matches!(src_kind, FileKind::Symlink) {
            // Copy the link itself: its target text is the content (copy.c:3160-3200).
            dest_is_symlink = true;
            let val = match self.from(src).read_link() {
                Ok(v) => v,
                Err(e) => {
                    self.fail(
                        format!("cannot read symbolic link {}", Self::q(src.as_os_str())),
                        src,
                        &e,
                    );
                    return self.un_backup(&src_meta, first);
                }
            };
            match self.force_symlink(&val, dst, false) {
                Ok(p) => held = p,
                Err(()) => return self.un_backup(&src_meta, first),
            }
            if let Some(p) = &held
                && a.preserve.ownership
            {
                self.preserve_link_owner(dst, p, &src_meta);
            }
        } else if matches!(
            src_kind,
            FileKind::Fifo | FileKind::Socket | FileKind::Block | FileKind::Char
        ) {
            // A FIFO, socket, block or character device reached by `-r`: recreate it as the
            // same kind and copy **no** data (copy.c:3110-3132). `AuthFs::mknod` is the
            // contract's call for it (api-0.87, the answer to CONTRACT_REQUEST.md §1).
            // The mode handed to it is the source's with only the deliberately-omitted
            // permissions taken out — copy.c:3113/3128 masks `omitted_permissions`, nothing
            // else, so the file type and the `S_ISUID|S_ISGID|S_ISVTX` bits go to `mknodat`
            // too; `gvnix_sys::mknod` puts the type bits back from `kind`. A FIFO is created
            // with `mknod` and no `mkfifoat` fallback: that fallback is for BSDs, and
            // Linux's `mknod` takes `S_IFIFO` (copy.c:3113-3115 says the same).
            let mode = src_meta.mode.unwrap_or(0) & !omitted_permissions;
            // copy.c:3115 passes 0 for a FIFO and `src_sb.st_rdev` for the rest — the
            // device a node stands for, which is what makes `cp -R /dev/null d` a node for
            // the same device.
            let rdev = if src_kind == FileKind::Fifo {
                0
            } else {
                src_meta.rdev.unwrap_or(0)
            };
            let made = self.to(dst).mknod_pinned(src_kind, mode, rdev);
            if let Err(e) = made.map(|p| held = Some(p)) {
                // copy.c:3118 and 3128 name them differently, and report the call's own
                // errno: as an ordinary user a device is `EPERM`, which is what the
                // reference says for `/dev/null`.
                let what = if src_kind == FileKind::Fifo {
                    format!("cannot create fifo {}", Self::q(dst.as_os_str()))
                } else {
                    format!("cannot create special file {}", Self::q(dst.as_os_str()))
                };
                self.fail(what, dst, &e);
                return self.un_backup(&src_meta, first);
            }
            // Not `done`: like the symlink above, the times/owner/mode tail below is the
            // reference's tail for this destination (copy.c:3242-3345).
        } else {
            // `S_IFMT` said something the C has no branch for (copy.c:3199-3203). The
            // diagnostic has no errno — `error (0, 0, ...)`.
            self.say(format!(
                "{} has unknown file type",
                Self::q(src.as_os_str())
            ));
            return self.un_backup(&src_meta, first);
        }

        // 12. "Now that the destination file is very likely to exist, add its info to the
        // set" (copy.c:3217-3224) — before the early returns below, so a plain data copy
        // and a hard link are recorded too. That is what makes the second half of
        // `cp s1/a.txt s2/a.txt dst/` an error instead of a silent overwrite.
        if command_line_arg
            && self.dest_info
            && let Ok(m) = self.dst_stat(dst, false)
            && let Some(id) = m.identity()
        {
            Self::record(&mut self.seen_dst, dst.as_os_str(), id);
        }

        // 13. A hard link or a data copy is finished; the preservation tail below is not
        // for it (copy.c:3226-3234 — `return delayed_ok` — and `copy_reg` does its own).
        if done {
            return true;
        }

        // 14. Times, then owner, then mode — in that order, because `chown` clears the
        // setuid/setgid bits for a non-root caller (copy.c:3252-3345, pitfall 5).
        let Some(p) = held else {
            return true;
        };
        let made = p.metadata().ok().and_then(|m| m.identity());
        self.made(&src_meta, dst, made, true);
        // Only `-s` makes something other than a file or a directory of a source that can have
        // `user.*` attributes.
        let xattrs = if a.preserve.xattr && a.symbolic_link {
            let follow = src_kind != FileKind::Symlink;
            self.ctx.fs().xattrs(src, follow).unwrap_or_default()
        } else {
            Vec::new()
        };
        self.restore(
            dst,
            &src_meta,
            To::Held(&p),
            xattrs,
            &Restore {
                new_dst,
                dest_is_symlink,
                omitted_permissions,
                restore_dst,
                ..Restore::of(RestoreKind::Copy)
            },
        )
    }

    /// `remember_copied` (copy.c:546-557): record this source identity against `dst`, and
    /// answer with the destination it was already recorded against, if any.
    fn remember_copied(&mut self, dst: &Path, id: DevIno) -> Option<Earlier> {
        match self.copied.get(&id) {
            Some(c) => Some((c.name.clone(), c.dir.clone())),
            None => {
                let c = Copied {
                    name: dst.to_path_buf(),
                    dir: self.dir_of(dst).cloned(),
                    ids: Vec::new(),
                };
                self.copied.insert(id, c);
                None
            }
        }
    }

    /// `forget_created` (copy.c:571-578): the copy failed, so the record must go — a later
    /// entry must not be linked to a destination that was never made. `first`: this copy made
    /// it; an earlier copy's record stays.
    fn un_backup(&mut self, src_meta: &FileMeta, first: bool) -> bool {
        if let Some(id) = src_meta.identity().filter(|_| first) {
            self.copied.remove(&id);
        }
        false
    }

    /// `file_name_concat (dir, name)`: the entry `name` under `dir`.
    fn join_under(&self, dir: &Path, name: &OsStr) -> PathBuf {
        let (v, _) =
            paths::file_name_concat(dir.as_os_str().as_encoded_bytes(), name.as_encoded_bytes());
        crate::platform::path_from_bytes(&v)
    }

    /// The target directory, open, when the destination `dst` is right in it: the reference
    /// looks for `.` there, so a target given as a link counts as the directory.
    fn target_of(&self, dst: &Path) -> Option<&Rc<DirHandle>> {
        // by bytes: to `Path`, `t/s/.` is `t/s`
        let up = paths::dir_name(dst.as_os_str().as_encoded_bytes());
        let (t, d) = self.target.as_ref()?;
        let mut t = t.as_os_str().as_encoded_bytes().to_vec();
        paths::strip_trailing_slashes(&mut t);
        (up == t).then_some(d)
    }

    /// `same_nameat` (lib/same.c:69-150): the same base name, and the same parent directory by
    /// `(dev,ino)`. A name comes with its directory when that is open; else the parent is
    /// `lstat`ed, so a linked one is not followed.
    fn same_name(&self, a: Named, b: Named) -> bool {
        let bytes = |n: Named<'_>| n.0.as_os_str().as_encoded_bytes().to_vec();
        if paths::basename(&bytes(a)) != paths::basename(&bytes(b)) {
            return false;
        }
        let parent = |n: Named<'_>| match n.1 {
            Some(d) => d.metadata(),
            None => {
                let p = crate::platform::path_from_bytes(&paths::dir_name(&bytes(n)));
                self.ctx.fs().metadata(&p, false)
            }
        };
        match (parent(a), parent(b)) {
            (Ok(x), Ok(y)) => same_inode(&x, &y),
            // "Shouldn't happen" in the C, which reports and exits; here the names are not
            // known to be comparable, so they are not the same.
            _ => false,
        }
    }
}

/// `utimecmpat (dst, &dst_sb, &src_sb, options) >= 0`: is the destination up to date?
/// With `UTIMECMP_TRUNCATE_SOURCE` (what `-p -u` uses, copy.c:2357-2362) the source's
/// seconds are compared with the destination's, so a destination written with the source's
/// truncated mtime is not rewritten.
fn older(dst: &FileMeta, src: &FileMeta, truncate_source: bool) -> bool {
    let (Some(d), Some(s)) = (dst.mtime, src.mtime) else {
        return false; // no times on this platform: the copy goes ahead
    };
    let s = if truncate_source {
        s - s.rem_euclid(1_000_000_000)
    } else {
        s
    };
    d < s
}

// -------------------------------------------------- same file, links, data, preserving

/// What `restore` is called for: an ordinary copy's tail, or the directories a
/// `--parents` run made (`re_protect`, whose diagnostics say "failed to preserve …").
#[derive(Clone, Copy, PartialEq, Eq)]
enum RestoreKind {
    /// The tail of `copy_internal`: a directory, a symbolic link, a special file.
    Copy,
    /// The same, for a directory a `--parents` run made (`re_protect`), whose diagnostics
    /// say "failed to preserve …".
    Parents,
    /// The tail of `copy_reg` (copy.c:1627-1700): the same three steps, but the mode is
    /// put back from the creation mode rather than from the source's.
    Reg,
}

/// The inputs of the preservation tail, as `copy_internal`'s locals are.
struct Restore {
    new_dst: bool,
    dest_is_symlink: bool,
    omitted_permissions: u32,
    kind: RestoreKind,
    /// `restore_dst_mode`/`dst_mode` (copy.c:2966-2976): the mode a directory had before
    /// this function added the `u+rwx` it needed to fill it, or `None` if it did not.
    restore_dst: Option<u32>,
    /// `dst_mode`: the mode the creation was asked for, which `copy_reg` puts back after a
    /// chown (copy.c:1690-1700). Only used for `RestoreKind::Reg`.
    create_mode: u32,
    /// `extra_permissions` (copy.c:1246, 1449-1453): `u+w` added to a new destination's
    /// creation mode because its extended attributes are about to be set and the kernel
    /// asks the file for write permission before it lets `setxattr` through; the tail takes
    /// it back with the mode (copy.c:1686-1700). "either 0 or S_IWUSR".
    extra_permissions: u32,
}

impl Restore {
    fn of(kind: RestoreKind) -> Restore {
        Restore {
            new_dst: false,
            dest_is_symlink: false,
            omitted_permissions: 0,
            kind,
            restore_dst: None,
            create_mode: 0,
            extra_permissions: 0,
        }
    }
}

impl Copier<'_> {
    /// `same_file_ok` (copy.c:1739-1960), without the backup and `mv` branches. `true`
    /// means the copy may go ahead; `return_now` says it need not be attempted at all
    /// (`--link` onto the same file), which the caller reports as success.
    fn same_file_ok(
        &self,
        src: &Path,
        src_meta: &FileMeta,
        dst: &Path,
        dst_meta: &FileMeta,
        deref: Dereference,
        return_now: &mut bool,
    ) -> bool {
        let same = same_inode(src_meta, dst_meta);
        if same && self.a.hard_link {
            *return_now = true;
            return true;
        }
        // The two "links" are what `lstat` sees; the two "files" are what `stat` sees.
        let (src_link, dst_link) = if deref == Dereference::Never {
            // Both are symlinks: the copy is fine unless they are the *same name*, which
            // would write a link into itself (copy.c:1773-1795).
            if src_meta.kind == FileKind::Symlink && dst_meta.kind == FileKind::Symlink {
                let sn = self.same_name((src, None), (dst, self.target_of(dst)));
                if !sn && same {
                    *return_now = true;
                }
                return !sn;
            }
            (src_meta.clone(), dst_meta.clone())
        } else {
            if !same {
                return true;
            }
            let ls = self.src_stat(src, false);
            let ld = self.dst_stat(dst, false);
            match (ls, ld) {
                (Ok(ls), Ok(ld)) => {
                    // Two distinct symlinks to the same file are fine when the destination
                    // is unlinked first (copy.c:1813-1818).
                    if ls.kind == FileKind::Symlink
                        && ld.kind == FileKind::Symlink
                        && self.a.unlink_dest_before_opening
                    {
                        return true;
                    }
                    (ls, ld)
                }
                _ => return true, // "if either stat fails, we cannot say" (copy.c:1804)
            }
        };

        // `unlink_dest_before_opening` (`--remove-destination`) makes a symlink destination
        // go away first, so it is not a data-loss risk (copy.c:1910-1922).
        if self.a.unlink_dest_before_opening {
            if dst_link.kind == FileKind::Symlink {
                return true;
            }
            if same_inode(&src_link, &dst_link)
                && dst_link.nlink.unwrap_or(1) > 1
                && !self.same_name((src, None), (dst, self.target_of(dst)))
            {
                return true;
            }
        }

        // Neither is a symlink: an error only if they are the same file (copy.c:1925-1936).
        if src_link.kind != FileKind::Symlink && dst_link.kind != FileKind::Symlink {
            if !same_inode(&src_link, &dst_link) {
                return true;
            }
            if self.a.hard_link {
                *return_now = true;
                return true;
            }
        }

        // A destination link is made anew (copy.c:1946-1948).
        if self.a.symbolic_link && dst_link.kind == FileKind::Symlink {
            return true;
        }
        // With `-P`, `-d` or `-a` the two are what `lstat` sees so far: what counts is what
        // they lead to (copy.c:1950-1975).
        if deref == Dereference::Never {
            let end = |m: &FileMeta, full: &dyn Fn() -> io::Result<FileMeta>| match m.kind {
                FileKind::Symlink => full().ok(),
                _ => Some(m.clone()),
            };
            let ts = end(&src_link, &|| self.src_stat(src, true));
            let td = end(&dst_link, &|| self.dst_stat(dst, true));
            match (ts, td) {
                (Some(s), Some(d)) if same_inode(&s, &d) => {}
                _ => return true,
            }
            if self.a.hard_link {
                *return_now = dst_link.kind != FileKind::Symlink;
                return true;
            }
        }
        false
    }

    /// `create_hard_link` (copy.c:2122-2146) over `force_linkat` (src/force-link.c:95-125):
    /// link; on `EEXIST` with `replace`, make the link under a temporary name and rename it
    /// into place, which is reported as `removed %s`.
    #[allow(clippy::too_many_arguments)]
    fn create_hard_link(
        &mut self,
        src_name: &Path,
        to: LinkTo,
        dst: &Path,
        replace: bool,
        verbose: bool,
        dereference: bool,
    ) -> bool {
        let link = |c: &Self, dst: &Path| match to {
            LinkTo::Source(src) => c.from(src).hard_link_to(&c.to(dst), dereference),
            LinkTo::Copy(m) => c.link_to_copy(m, dst, dereference),
        };
        let mut existed = false;
        let mut err = link(self, dst).err();
        if let Some(e) = &err
            && e.errno() == Some(EEXIST)
            && replace
        {
            err = self.replace(dst, |beside| link(self, beside)).err();
            existed = err.is_none();
        }
        if let Some(e) = err {
            // `error (0, err, _("cannot create hard link %s to %s"), quoteaf_n (0, dst),
            //  quoteaf_n (1, src))` — the destination first, whatever the caller passed.
            self.fail(
                format!(
                    "cannot create hard link {} to {}",
                    Self::q(dst.as_os_str()),
                    Self::q(src_name.as_os_str())
                ),
                dst,
                &e,
            );
            return false;
        }
        // `create_hard_link` prints nothing on success: the pair line was already written
        // by `emit_verbose` in the caller, or there is none (`-u`). Only the replacement of
        // an existing destination is reported (copy.c:2143).
        if existed && verbose {
            let _ = self.announce_removal(dst);
        }
        true
    }

    /// Gives the copy this run made of the source `m` the further name `to`. It must be the file
    /// that was copied, and it is that file which gets the name, whatever is at its own by then.
    /// `follow`: when it was written through a link, the file behind it, else the link.
    fn link_to_copy(&self, m: &FileMeta, to: &Path, follow: bool) -> io::Result<()> {
        let gone = || io::Error::from_errno(ENOENT);
        let copy = m.identity().and_then(|t| self.copied.get(&t));
        let copy = copy.ok_or_else(gone)?;
        let from = self.ctx.fs().at(copy.dir.as_deref(), &copy.name);
        let to = self.to(to);
        if copy.ids.is_empty() {
            return from.hard_link_to(&to, follow);
        }
        let held = match follow {
            true => from.pin_following()?,
            false => from.pin()?,
        };
        match held.metadata()?.identity() {
            Some(id) if copy.ids.contains(&id) => held.hard_link_to(&to),
            _ => Err(gone()),
        }
    }

    /// Makes `dst` anew by `make`, which gets a name beside it, and puts it in the place of
    /// what is there in one step, as force-link.c does: what is there stays when this fails.
    fn replace(&self, dst: &Path, make: impl Fn(&Path) -> io::Result<()>) -> io::Result<()> {
        let Some(name) = dst.file_name() else {
            return Err(io::Error::from_errno(EEXIST));
        };
        for _ in 0..100 {
            let n = self.ctx.rng().next_u64();
            let beside = dst.with_file_name(format!("Cu{:08x}", n >> 32));
            match make(&beside) {
                Ok(()) => {}
                Err(e) if e.errno() == Some(EEXIST) => continue,
                Err(e) => return Err(e),
            }
            let renamed = self.to(&beside).rename_in_place(name);
            // two names of one file: the rename has nothing to do, and leaves both
            let _ = self.to(&beside).remove_file();
            return renamed;
        }
        Err(io::Error::from_errno(EEXIST))
    }

    /// `-s`: a symbolic link whose target is the source name as it was given.
    ///
    /// `copy_internal`'s `-s` branch (copy.c:3040-3080). A *relative* source name can only
    /// be stored in a destination in the current directory: GNU stats the destination's
    /// parent and compares it with `.` (`cp -s ../x t/y` cannot make `t/y -> ../x`, which
    /// would name something else).
    fn make_symlink_for_src(&mut self, src: &Path, dst: &Path) -> Result<Option<Pinned>, ()> {
        let sb = src.as_os_str().as_encoded_bytes();
        if !matches!(sb.first(), Some(b'/')) {
            let parent = crate::platform::path_from_bytes(&paths::dir_name(
                dst.as_os_str().as_encoded_bytes(),
            ));
            let here = parent.as_os_str().as_encoded_bytes() == b"."
                || match (
                    self.ctx.fs().metadata(Path::new("."), true),
                    self.ctx.fs().metadata(&parent, true),
                ) {
                    (Ok(dot), Ok(p)) => same_inode(&dot, &p),
                    // "If either stat call fails, it's ok not to report the failure and say
                    // dst_name is in the current directory." (copy.c:3051-3054)
                    _ => true,
                };
            if !here {
                // `error (0, 0, _("%s: can make relative symbolic links only in current
                // directory"), quotef (dst_name))` — `quotef`, which is the C's own quoting:
                // the name raw when it needs none (measured: `cp -rs d u` says
                // `u/d/f.txt: can make …`, with no quotes; `q` here would add them).
                self.say(format!(
                    "{}: can make relative symbolic links only in current directory",
                    quote_name(dst.as_os_str(), QuoteStyle::ShellEscape)
                ));
                return Err(());
            }
        }
        self.force_symlink(src, dst, true)
    }

    /// `force_symlinkat` (src/force-link.c:150-180): make the link; with `-f` and an
    /// existing destination, replace it, which is reported as `removed %s`. The new link is
    /// held when something of it is still to be set or remembered.
    fn force_symlink(
        &mut self,
        target: &Path,
        dst: &Path,
        say_to: bool,
    ) -> Result<Option<Pinned>, ()> {
        let fs = self.ctx.fs().clone();
        // The kind only matters on Windows, where a symlink must say what it points at.
        let kind = match crate::platform::LINKS_HAVE_A_KIND.then(|| fs.metadata(target, true)) {
            Some(Ok(m)) if m.kind == FileKind::Dir => LinkKind::Dir,
            _ => LinkKind::File,
        };
        let keep = &self.a.preserve;
        let hold = keep.timestamps || keep.ownership || keep.xattr || keep.links;
        let make = |c: &Self| match c.to(dst) {
            at if hold => at.symlink_pinned(target, kind).map(Some),
            at => at.symlink(target, kind).map(|()| None),
        };
        let mut existed = false;
        let mut made = make(self);
        if let Err(e) = &made
            && e.errno() == Some(EEXIST)
            && self.a.unlink_dest_after_failed_open
        {
            match self.to(dst).remove_file() {
                Ok(()) => {
                    existed = true;
                    made = make(self);
                }
                Err(e2) => made = Err(e2),
            }
        }
        match made {
            Ok(p) => {
                if existed && self.a.verbose {
                    let _ = self.announce_removal(dst);
                }
                Ok(p)
            }
            Err(e) => {
                // only `-s` says what it is to lead to (copy.c:3075, 3183)
                let mut m = format!("cannot create symbolic link {}", Self::q(dst.as_os_str()));
                if say_to {
                    m += &format!(" to {}", Self::q(target.as_os_str()));
                }
                self.fail(m, dst, &e);
                Err(())
            }
        }
    }

    /// The owner of a symbolic link just copied, on the link itself (`lchownat`,
    /// copy.c:3190-3210). The message is the C's, which passes `dst_name` to `%s` **with
    /// no quoting at all** — unlike every other diagnostic here.
    fn preserve_link_owner(&mut self, dst: &Path, link: &Pinned, src_meta: &FileMeta) {
        let (Some(uid), Some(gid)) = (src_meta.uid, src_meta.gid) else {
            return;
        };
        if let Err(e) = link.set_owner(Some(uid), Some(gid)) {
            let eperm = matches!(e.errno(), Some(EPERM) | Some(EINVAL));
            if !eperm || self.chown_privileges {
                self.fail(
                    format!(
                        "failed to preserve ownership for {}",
                        quote_name(dst.as_os_str(), QuoteStyle::Literal)
                    ),
                    dst,
                    &e,
                );
            }
        }
    }

    /// `copy_reg` (copy.c:1235) without `--reflink`, `--sparse`, `--attributes-only` or
    /// xattrs: open the source, open or create the destination with the mode the options
    /// ask for, move the bytes in chunks, then preserve. A special file does not come here:
    /// `copy_internal` recreates it with `mknod` (the `else` branch above). The rest of the
    /// arguments are the C's, and `src_sb`/`dst_mode`/`omitted_permissions` are what its
    /// preservation tail takes.
    #[allow(clippy::too_many_arguments)] // the C's parameters, one per name
    fn copy_reg(
        &mut self,
        src: &Path,
        dst: &Path,
        new_dst: &mut bool,
        src_meta: &FileMeta,
        dst_mode: u32,
        mut omitted_permissions: u32,
        deref: Dereference,
    ) -> bool {
        // copy.c:1258-1261: `O_NOFOLLOW` with `x->dereference == DEREF_NEVER`
        let opened = match deref {
            Dereference::Never => self.from(src).open_read_nofollow(),
            _ => self.from(src).open_read(),
        };
        let mut src_h = match opened {
            Ok(h) => h,
            Err(e) => {
                self.fail(
                    format!("cannot open {} for reading", Self::q(src.as_os_str())),
                    src,
                    &e,
                );
                return false;
            }
        };
        {
            let h = &src_h;
            // The source must still be the file that was stat'ed (copy.c:1266-1283).
            let opened = match h.metadata() {
                Ok(m) => m,
                Err(e) => {
                    self.fail(
                        format!("cannot fstat {}", Self::q(src.as_os_str())),
                        src,
                        &e,
                    );
                    return false;
                }
            };
            if !same_inode(src_meta, &opened) {
                self.say(format!(
                    "skipping file {}, as it was replaced while being copied",
                    Self::q(src.as_os_str())
                ));
                return false;
            }
        }

        // The destination: write through an existing file, or create a new one
        // (copy.c:1287-1345, 1447-1508). The two opens are the C's two opens, and the
        // errno that ends up in the diagnostic is the one the *last* attempt failed with.
        let mut dest_err: Option<io::Error> = None;
        let mut dst_h = None;
        if !*new_dst {
            let opened = self.to(dst).open_write(WriteOpts {
                create: false,
                append: false,
                truncate: true,
                exclusive: false,
                mode: None,
            });
            match opened {
                Ok(h) => dst_h = Some(h),
                Err(e) => {
                    let mut code = e.errno();
                    if code != Some(ENOENT) && self.a.unlink_dest_after_failed_open {
                        // `-f`: "if an existing destination file cannot be opened, remove
                        // it and try again" (copy.c:1310-1325).
                        let removed = self.to(dst).remove_file();
                        match removed {
                            Ok(()) => {
                                if self.a.verbose {
                                    let _ = self.announce_removal(dst);
                                }
                                code = Some(ENOENT);
                            }
                            Err(e2) if e2.errno() != Some(ENOENT) => {
                                self.fail(
                                    format!("cannot remove {}", Self::q(dst.as_os_str())),
                                    dst,
                                    &e2,
                                );
                                return false;
                            }
                            Err(_) => {}
                        }
                    }
                    if code == Some(ENOENT) {
                        // "Tell caller that the destination file is created." (copy.c:1341)
                        *new_dst = true;
                    } else {
                        // `cp x ro` onto a file that cannot be opened for writing: that is
                        // the whole error (measured: one line, `cannot create regular
                        // file`, with the open's own errno).
                        dest_err = Some(e);
                    }
                }
            }
        }
        // "To allow copying xattrs on read-only files, create with u+w. This satisfies an
        // inode permission check done by xattr_permission in fs/xattr.c of the GNU/Linux
        // kernel." (copy.c:1444-1448) A process with the file's owner privileges is asked
        // nothing, so only the others need the extra bit; it is what the destination will
        // have to give back at the end of the copy.
        let mut extra_permissions = if self.a.preserve.xattr && !self.owner_privileges {
            S_IWUSR & !dst_mode
        } else {
            0
        };
        if dst_h.is_none() && *new_dst {
            // Create it, with the source's mode less what was deliberately omitted and plus
            // what the attributes need (copy.c:1449-1456). `O_EXCL` is what finds a
            // dangling destination symlink before writing through it (copy.c:1468-1487).
            let opts = WriteOpts {
                create: true,
                append: false,
                truncate: true,
                exclusive: true,
                mode: Some((dst_mode & !omitted_permissions) | extra_permissions),
            };
            let opened = self.to(dst).open_write(opts);
            match opened {
                Ok(h) => dst_h = Some(h),
                Err(e) => {
                    let dangling = e.errno() == Some(EEXIST)
                        && self
                            .dst_stat(dst, false)
                            .is_ok_and(|m| m.kind == FileKind::Symlink);
                    if dangling {
                        self.say(format!(
                            "not writing through dangling symlink {}",
                            Self::q(dst.as_os_str())
                        ));
                        return false;
                    }
                    dest_err = Some(e);
                }
            }
        }
        let mut w = match dst_h {
            Some(h) => h,
            None => {
                let e = dest_err.unwrap_or_else(|| io::Error::from_errno(ENOENT));
                // "Improve quality of diagnostic when a nonexistent dst_name ends in a
                // slash and open fails with EISDIR" (copy.c:1492-1497).
                let e = if e.errno() == Some(EISDIR)
                    && dst.as_os_str().as_encoded_bytes().last() == Some(&b'/')
                {
                    io::Error::from_errno(ENOTDIR)
                } else {
                    e
                };
                self.fail(
                    format!("cannot create regular file {}", Self::q(dst.as_os_str())),
                    dst,
                    &e,
                );
                return false;
            }
        };
        let _ = dest_err;

        // A new destination is now known to be one (copy.c:1341: `*new_dst = true` when the
        // plain open said ENOENT).
        if !*new_dst {
            // The `else` of `if (*new_dst)` (copy.c:1497-1500) zeroes `omitted_permissions`
            // and `extra_permissions`: a destination that was already there had nothing left
            // out while it was filled, so the mode tail below has nothing to put back. That
            // is the whole of `cp --preserve=ownership s/a t/a` with `s/a` 640 and `t/a` 644,
            // which GNU answers by leaving `t/a` at 644 (measured): the only mode change GNU
            // makes to an existing destination is the restrictive temporary mode inside
            // `set_owner` (copy.c:909-925), and it tries that only when the mode is
            // preserved too (`x->preserve_mode || x->move_mode || x->set_mode`), and only
            // when the owners differ (copy.c:1644).
            omitted_permissions = 0;
            extra_permissions = 0;
        }

        // "If extra permissions needed for copy_xattr didn't happen (e.g., due to umask)
        // chmod to add them temporarily; if that fails give up with extra permissions,
        // letting copy_attr fail later" (copy.c:1536-1545). In the C this reads the mode
        // from the `fstat (dest_desc, &sb)` that also feeds `io_blksize` (copy.c:1528-1536);
        // the copy here has one buffer size for every file (`CHUNK` above), so the stat is
        // asked for only when the extra bit is what it is for.
        if extra_permissions != 0 {
            match w.metadata() {
                Ok(m) => {
                    let cur = m.mode.unwrap_or(0) & CHMOD_MODE_BITS;
                    let temporary = cur | extra_permissions;
                    if temporary != cur && w.set_mode(temporary).is_err() {
                        extra_permissions = 0;
                    }
                }
                Err(e) => {
                    self.fail(
                        format!("cannot fstat {}", Self::q(dst.as_os_str())),
                        dst,
                        &e,
                    );
                    return false;
                }
            }
        }

        // The bytes, in chunks of `CHUNK` (copy.c:1546-1610, whose buffer is
        // `io_blksize`-sized and whose hole detection is `--sparse`, out of scope).
        {
            let r = &mut src_h;
            if self.buf.len() < CHUNK {
                self.buf = vec![0u8; CHUNK];
            }
            loop {
                if self.ctx.cancelled() {
                    return false;
                }
                let n = match r.read(&mut self.buf) {
                    Ok(n) => n,
                    Err(e) => {
                        self.fail(format!("read error {}", Self::q(src.as_os_str())), src, &e);
                        return false;
                    }
                };
                if n == 0 {
                    break;
                }
                if let Err(e) = w.write_all(&self.buf[..n]) {
                    self.fail(format!("write error {}", Self::q(dst.as_os_str())), dst, &e);
                    return false;
                }
            }
        }
        let made = w.metadata().ok().and_then(|m| m.identity());
        self.made(src_meta, dst, made, *new_dst);

        // Everything that follows is on the two open files, as in the C (copy.c:1626-1700).
        let xattrs = if self.a.preserve.xattr {
            src_h.xattrs().unwrap_or_default()
        } else {
            Vec::new()
        };
        let r = Restore {
            new_dst: *new_dst,
            omitted_permissions,
            create_mode: dst_mode & S_IRWXUGO,
            extra_permissions,
            ..Restore::of(RestoreKind::Reg)
        };
        let ok = self.restore(dst, src_meta, To::File(&w), xattrs, &r);
        // copy.c:1718-1722: what a file system could not store may be said only now
        if let Err(e) = w.close() {
            self.fail(
                format!("failed to close {}", Self::q(dst.as_os_str())),
                dst,
                &e,
            );
            return false;
        }
        ok
    }

    /// The preservation tail, shared by `copy_reg` (copy.c:1627-1700) and `copy_internal`
    /// (copy.c:3252-3345) — the two are the same code in the C too, one on descriptors and
    /// one on names; here both are on what was made. Order: times, then owner, then mode
    /// (pitfall 5).
    fn restore(
        &mut self,
        dst: &Path,
        src_meta: &FileMeta,
        to: To,
        xattrs: Xattrs,
        r: &Restore,
    ) -> bool {
        let keep = &self.a.preserve;
        // `re_protect` reports and goes on
        let require = keep.require && r.kind != RestoreKind::Parents;
        let mut ok = true;
        // The C's calls that take `dst_name` and not `drelname (dst_name)` (see [`drelname`])
        // fail for an empty one, and so do these.
        let named = match dst.as_os_str().is_empty() {
            true => Err(io::Error::from_errno(ENOENT)),
            false => Ok(()),
        };
        // `src_mode` loses the special bits if setting the owner failed, before the mode is
        // set (copy.c:3275) — see the comment on the chown block below.
        let mut src_mode = src_meta.mode.unwrap_or(0);
        // Times. A symbolic link just made is not followed (copy.c:3252-3275).
        if keep.timestamps
            && let (Some(at), Some(mt)) = (src_meta.atime, src_meta.mtime)
            && let Err(e) = to.set_times(at, mt)
        {
            self.fail(
                format!(
                    "{} {}",
                    match r.kind {
                        RestoreKind::Copy | RestoreKind::Reg => "preserving times for",
                        RestoreKind::Parents => "failed to preserve times for",
                    },
                    Self::q(dst.as_os_str())
                ),
                dst,
                &e,
            );
            if require {
                return false;
            }
            ok = false;
        }

        // Owner and group — not for a destination that is a symbolic link just made: GNU
        // does that where it copies the link, on the link itself (copy.c:3190-3210), and
        // never through one (copy.c:3264-3280).
        if keep.ownership
            && !r.dest_is_symlink
            && (!r.new_dst || !to.metadata().is_ok_and(|d| same_owner(src_meta, &d)))
            && let (Some(uid), Some(gid)) = (src_meta.uid, src_meta.gid)
        {
            match to.set_owner(Some(uid), Some(gid)) {
                Ok(()) => {}
                Err(e) => {
                    let eperm = matches!(e.errno(), Some(EPERM) | Some(EINVAL));
                    // `set_owner` (copy.c:944-963): try the group alone, then decide
                    // whether the failure is worth reporting.
                    let _ = to.set_owner(None, Some(gid));
                    if !eperm || self.chown_privileges {
                        self.fail(
                            format!(
                                "failed to preserve ownership for {}",
                                Self::q(dst.as_os_str())
                            ),
                            dst,
                            &e,
                        );
                        if require {
                            return false;
                        }
                        ok = false;
                    }
                    // A chown that failed has taken the special bits off; do not put
                    // them back (copy.c:3275, and copy.c:1653 in `copy_reg`). `re_protect`
                    // does (cp.c:340-355): a `/tmp` below the target stays 1777.
                    if r.kind != RestoreKind::Parents {
                        src_mode &= !(S_ISUID | S_ISGID | S_ISVTX);
                    }
                }
            }
        }

        // Extended attributes, after the owner and before the mode: "Set xattrs after
        // ownership as changing owners will clear capabilities" (copy.c:3279-3283, and the
        // same order inside `copy_reg`, copy.c:1643-1672).
        if keep.xattr
            && r.kind != RestoreKind::Parents
            && !self.copy_attr(dst, to, xattrs)
            && keep.xattr_require
        {
            // `return_val = false` (copy.c:1665-1667), not a return: `set_author` and the
            // mode below still run, which is why a refused attribute copy still leaves the
            // destination with the mode it was asked for — measured, a 444 source copied to
            // a file system with no attributes ends `444 /dev/shm/m1` with exit 1.
            ok = false;
        }

        // Nothing past this point may follow a symbolic link: chmod and chown would change
        // the file it points at, and the mode of a link is meaningless (copy.c:3288: "The
        // operations beyond this point may dereference a symlink").
        if r.dest_is_symlink {
            return ok;
        }

        // The mode. `copy_acl` is what GNU does here (ACLs and the mode bits together);
        // with no ACL call in the contract this is the mode bits alone, which is what the
        // reference's non-ACL files end with. Unlike the calls above, this one is on the
        // destination *name* (`copy_acl (src_name, -1, dst_name, -1, src_mode)`,
        // copy.c:3300 → lib/copy-file.c's `set_file_acl` → `lchmodat (AT_FDCWD, dst, …)`),
        // and its failure is reported by lib/copy-acl.c:54 with **`quote`**, not `quoteaf`:
        // measured, `cp -a d ''` says `preserving permissions for ‘’: No such file or
        // directory` — the locale quotes of an empty name, and the ENOENT of `chmod ("")`.
        if keep.mode {
            if let Err(e) = named.and_then(|()| to.set_mode(src_mode & CHMOD_MODE_BITS)) {
                self.fail(
                    format!(
                        "preserving permissions for {}",
                        quote_name(dst.as_os_str(), QuoteStyle::Locale)
                    ),
                    dst,
                    &e,
                );
                if require {
                    return false;
                }
                ok = false;
            }
        } else if keep.explicit_no_mode && r.new_dst && r.kind != RestoreKind::Parents {
            // `--no-preserve=mode` (or `--no-preserve=all`): a new destination takes the
            // default permissions, not the source's masked by the umask (copy.c:3303-3310).
            let dflt = if src_meta.kind == FileKind::Dir || src_meta.kind == FileKind::Socket {
                S_IRWXUGO
            } else {
                MODE_RW_UGO
            };
            // `set_acl (dst_name, -1, x->mode)` (copy.c:3303-3310): the name, not the
            // lookup name, and only the permission bits: `qset_acl` sets the special bits
            // "to those from MODE **if any are set**" (lib/qset-acl.c:29-36, the
            // `early_chmod` test at lib/set-permissions.c:796), so a default mode leaves a
            // new directory's sticky bit where its `mkdir` put it — measured, `cp -a
            // --no-preserve=mode s/empty td` with `s/empty` 1777 gives 1755. A new *file*
            // is created without the special bits (copy.c:3107 passes `dst_mode_bits &
            // S_IRWXUGO`), so for one this is still plain 0666 & ~umask.
            if let Err(e) = named.and_then(|()| Self::set_perm_bits(to, dflt & !self.umask)) {
                self.fail(
                    format!("setting permissions for {}", Self::q(dst.as_os_str())),
                    dst,
                    &e,
                );
                return false;
            }
        } else if r.kind == RestoreKind::Reg && (r.omitted_permissions | r.extra_permissions) != 0 {
            // `copy_reg`: after a chown, or after the `u+w` an attribute copy needed, the
            // file gets the mode its creation was asked for, less the umask
            // (copy.c:1686-1700). What the umask would have removed anyway is not asked for.
            let want = r.create_mode & !self.umask;
            let left_out = r.omitted_permissions & !self.umask;
            // `fchmod_or_lchmod (dest_desc, dst_dirfd, dst_relname, …)` (copy.c:1686-1700):
            // the destination relative name.
            if (left_out | r.extra_permissions) != 0
                && let Err(e) = to.set_mode(want)
            {
                self.fail(
                    format!("preserving permissions for {}", Self::q(dst.as_os_str())),
                    dst,
                    &e,
                );
                if require {
                    return false;
                }
                ok = false;
            }
        } else if r.omitted_permissions != 0 || r.restore_dst.is_some() {
            // Put back what was left out while the file was being filled — but only what
            // the umask would not have removed anyway — and undo the temporary `u+rwx` of a
            // directory (copy.c:3311-3345).
            let omitted = r.omitted_permissions & !self.umask;
            let mut restore = r.restore_dst;
            if omitted != 0 && restore.is_none() && r.new_dst {
                let cur = match to.metadata() {
                    Ok(m) => m,
                    Err(e) => {
                        self.fail(format!("cannot stat {}", Self::q(dst.as_os_str())), dst, &e);
                        return false;
                    }
                };
                let cur_mode = cur.mode.unwrap_or(0) & CHMOD_MODE_BITS;
                if omitted & !cur_mode != 0 {
                    restore = Some(cur_mode);
                }
            }
            if let Some(before) = restore
                && let Err(e) = to.set_mode(before | omitted)
            {
                self.fail(
                    format!("preserving permissions for {}", Self::q(dst.as_os_str())),
                    dst,
                    &e,
                );
                if require {
                    return false;
                }
                ok = false;
            }
        }
        ok
    }

    /// `set_acl (name, -1, mode)` as far as the mode bits go (lib/set-acl.c:26-41,
    /// lib/qset-acl.c:29-36): the permission bits become `mode`, and the special bits
    /// (`S_ISUID`, `S_ISGID`, `S_ISVTX`) become those of `mode` **only if `mode` has any**
    /// — `set-permissions.c:796`'s `early_chmod` is the branch that sends a mode with
    /// special bits to `chmod`, and without them the file's own stay. A contract `set_mode`
    /// is a plain `chmod`, which would clear them, so they are read back and put into the
    /// mode asked for. `mode` here never has special bits (both callers mask them off), so
    /// this is a straight "leave the special bits alone".
    fn set_perm_bits(to: To, mode: u32) -> io::Result<()> {
        let special = match to.metadata() {
            Ok(m) => m.mode.unwrap_or(0) & (S_ISUID | S_ISGID | S_ISVTX),
            Err(_) => 0,
        };
        to.set_mode(mode | special)
    }

    // ------------------------------------------------------- attributes (copy_attr)

    /// `copy_attr` (copy.c:765-796) with the contract's two calls (api-0.90, the answer to
    /// CONTRACT_REQUEST.md §2): read the source's extended attributes and set each one on the
    /// destination, in the order the file system lists them.
    ///
    /// Only `user.*` names cross. The reference calls libcopyattr's `attr_copy_file`, and
    /// measured, that takes the `user.*` names of a source and leaves every other name it
    /// was listed: a source with `system.posix_acl_access` and two `user.*` names ends with
    /// the two `user.*` names only. So a POSIX ACL moves with `-p`/`-a`'s `copy_acl` (which
    /// the contract has no call for — NOTES.md), never with `--preserve=xattr`. The names are
    /// read and set without following a link, which is what that same call does: copying a
    /// symbolic link whose *target* has `user.t` copies nothing and says nothing (Linux
    /// allows no `user.*` on a link), and a link whose target loops back to itself is not an
    /// error. For a file copied by descriptor (`copy_reg`) the two are the same file.
    ///
    /// What a failure costs is the C's `all_errors`/`some_errors` choice: `copy_attr`
    /// (copy.c:765-796) hands libcopyattr an `error_context` whose callback is
    /// `copy_attr_allerror` (copy.c:725-738, prints every message it is given) under
    /// `--preserve=xattr` (`require_preserve_xattr`, cp.c:942-943), `copy_attr_error`
    /// (copy.c:708-723, prints every message except one whose errno is
    /// `errno_unsupported`: `ENOTSUP` or `ENODATA`, copy.c:700-703) under `--preserve=all`
    /// (cp.c:954), and **no context at all** under `-a` (`reduce_diagnostics`, cp.c:1022) —
    /// nothing is printed there, and the copy stands.
    ///
    /// libcopyattr answers a file system that has no attributes at all (`ENOTSUP`/`ENODATA`
    /// from the `set`) with one message naming the **destination** — `setting attributes for
    /// %s` — and gives up on the file; every other errno is a per-name message, `setting
    /// attribute %s for %s`, and the remaining names are still tried. Both quote their names
    /// through the context's `quote`, which is `quoteaf` (copy.c:740-746).
    ///
    /// `x->data_copy_required` is true for every command this applet accepts
    /// (`--attributes-only` is refused, card §3), so it is missing from the first test. The
    /// wording and the outcomes are the reference's, both measured in the reference container
    /// (GNU coreutils 9.4, `LC_ALL=C.UTF-8`):
    ///
    /// * a destination whose attribute area is full (ext4 with 4 KiB blocks refuses the 149th
    ///   `user.` name with `ENOSPC`) —
    ///   `cp: setting attribute 'user.t' for 'user.t': No space left on device` and the same
    ///   line for the second name, exit 1 under `--preserve=xattr`, exit 0 with those two
    ///   lines under `--preserve=all`, silent under `-a`; in all three cases the destination
    ///   keeps the data that was written;
    /// * a destination on a file system with no attribute support (`/dev/shm` of that
    ///   container: tmpfs without `user_xattr`) —
    ///   `cp: setting attributes for '/dev/shm/x2': Operation not supported`, **one** line for
    ///   a source holding three attributes, exit 1 under `--preserve=xattr` (and under
    ///   `-a --preserve=xattr`), silent under `--preserve=all` and under `-a`.
    fn copy_attr(&mut self, dst: &Path, to: To, attrs: Xattrs) -> bool {
        let all_errors = self.a.preserve.xattr_require;
        let some_errors = !all_errors && !self.a.archive;
        let mut ok = true;
        for (name, value) in attrs {
            if !name.starts_with(b"user.") {
                continue;
            }
            if let Err(e) = to.set_xattr(&name, &value) {
                ok = false;
                if matches!(e.errno(), Some(ENOTSUP) | Some(ENODATA)) {
                    // No attributes here at all: the destination's name once, and the rest of
                    // the names are not tried. `copy_attr_error` filters this errno out, so
                    // only `--preserve=xattr` (a context of `copy_attr_allerror`) says it.
                    if all_errors {
                        self.fail(
                            format!("setting attributes for {}", Self::q(dst.as_os_str())),
                            dst,
                            &e,
                        );
                    }
                    return false;
                }
                // `-a` has no context: nothing is printed for any other failure either.
                if !all_errors && !some_errors {
                    continue;
                }
                // The attribute name twice, as libcopyattr prints it, and quoted always
                // (`quoteaf`) — measured in the reference container under `C` and `C.utf8`.
                // A name is bytes, not an `OsStr` and not a path, so it is quoted through
                // `platform::name_from_bytes` (04 §6): that is `OsStr::from_bytes` where
                // attributes exist and a never-called conversion where they do not.
                let name = Self::q(crate::platform::name_from_bytes(&name));
                let message = format!("setting attribute {name} for {name}");
                if all_errors {
                    self.fail(message, dst, &e);
                } else {
                    // `--preserve=all`: the same line, and the copy still stands (measured:
                    // exit 0 with the line). An `ErrRecord` means the run failed (04 §8), so
                    // a diagnostic that leaves the status alone goes to the text port, as the
                    // two "specified more than once" warnings above do, with the system's text
                    // part of the message.
                    self.warn(format!("{message}: {}", error_text(&e)));
                }
            }
        }
        ok
    }

    // --------------------------------------------------------------- -v rows (04 §9)

    /// One `-v` row: the pair, and which operation it reports. `text::CpText` renders the
    /// bytes; without `-v` the schema has no field present and nothing is emitted.
    fn announce(&mut self, src: &Path, dst: &Path, what: &'static str) -> Flow {
        if !self.a.verbose {
            return Flow::Continue;
        }
        self.io
            .out()
            .row()
            .set(CP::SRC, src.as_os_str())
            .set(CP::DST, dst.as_os_str())
            .set(CP::OP, what)
            .emit()
    }

    /// A pair that `-n`, `--update=none` or an up-to-date `-u` refused to copy. The
    /// reference prints **nothing** for it, so a text run emits no row at all (`text.rs`
    /// would have to render an empty line); a structured run emits the row with `op:
    /// "skip"`, which is what card §4 lists that value for: the query can see the pair that
    /// was considered and left alone.
    fn announce_skip(&mut self, src: &Path, dst: &Path) -> bool {
        if self.a.verbose && !self.io.out().renders_text() {
            self.io
                .out()
                .row()
                .set(CP::SRC, src.as_os_str())
                .set(CP::DST, dst.as_os_str())
                .set(CP::OP, op::SKIP)
                .emit();
        }
        true
    }

    /// `removed %s` (copy.c:2600, copy.c:1315, force-link.c's `-1` answer): a destination
    /// this run unlinked. It names no source, so `src` is left unset.
    fn announce_removal(&mut self, dst: &Path) -> Flow {
        if !self.a.verbose {
            return Flow::Continue;
        }
        self.io
            .out()
            .row()
            // `src` has no value in that line, and a present field must be set: the
            // contract's answer is `Value::Null` (`output.rs:580`).
            .set(CP::SRC, Value::Null)
            .set(CP::DST, dst.as_os_str())
            .set(CP::OP, op::REMOVED)
            .emit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::{RunOutput, run};
    use std::fs;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};

    /// One in-process run. What is asserted here is behaviour the pinned reference was
    /// measured doing — `tests/golden/` records GNU's own bytes for the same arguments and
    /// `tests/gnu-diff.yaml` runs 70 argument rows × 9 corpus items against it. What these
    /// tests add is the part no text comparison can see: the mode, the times, the inode,
    /// the link, and what was *not* created.
    ///
    /// A token starting with `@` is a path under the test's own directory; every other token
    /// is passed through, so flags are written as they are. (`@` is a legal first character
    /// of a file name; it is only a marker inside this module.)
    fn r(d: &Path, args: &[&str]) -> RunOutput {
        // One run at a time, because a run asks for the process umask by setting it: the
        // comment on `crate::TEST_RUNS` has the measurement.
        let _one_run_at_a_time = crate::TEST_RUNS.lock().unwrap_or_else(|e| e.into_inner());
        r_locked(d, args)
    }

    /// The same run, for a test that already holds `crate::TEST_RUNS` — which is what makes it
    /// the one to call around a stopwatch: the wait behind another test's run is not part of
    /// what such a test is measuring.
    fn r_locked(d: &Path, args: &[&str]) -> RunOutput {
        let v: Vec<String> = args.iter().map(|a| argv(d, a)).collect();
        let v: Vec<&str> = v.iter().map(String::as_str).collect();
        run::<crate::Cp>(&v, b"")
    }

    fn argv(d: &Path, a: &str) -> String {
        match a.strip_prefix('@') {
            Some(rest) => abs(d, rest),
            None => a.to_owned(),
        }
    }

    fn abs(d: &Path, name: &str) -> String {
        d.join(name).to_str().expect("utf-8 path").to_owned()
    }

    /// A directory of our own for one test: the operands are absolute, so a run does not
    /// care what the process working directory is, and the name keeps parallel tests apart.
    // A scratch tree is removed when the test ends, so the gate's TMPDIR note stays
    // empty (`xtask` asks that the applet is not named there — the shape
    // `applets/rm/src/run.rs:1128-1148` uses with its `Scratch`).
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
            chmod_all(&self.0, 0o700); // a mode-000 directory must be opened to be removed
            let _ = remove_tree(&self.0);
        }
    }

    fn dir(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("gvnix-cp-unit-{name}"));
        if remove_tree(&d).is_err() {
            // A previous run left a directory that cannot be entered (a mode-000 one is
            // what a test of `cp -r` over such a directory is *for*): open it, then try
            // again.
            chmod_all(&d, 0o700);
            let _ = remove_tree(&d);
        }
        fs::create_dir_all(&d).expect("scratch dir");
        Scratch(d)
    }

    /// Every directory under `d`, one at a time. Recursive would keep the parent's
    /// descriptor open over every child — one per *level* of the tree — see
    /// [`remove_tree`] for what that costs here.
    fn chmod_all(d: &Path, mode: u32) {
        let mut dirs = vec![d.to_path_buf()];
        while let Some(p) = dirs.pop() {
            let Ok(rd) = fs::read_dir(&p) else { continue };
            for e in rd.flatten() {
                if !is_dir_entry(&e) {
                    continue;
                }
                let p = e.path();
                let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o700));
                let _ = fs::set_permissions(&p, fs::Permissions::from_mode(mode));
                dirs.push(p);
            }
        }
    }

    /// `d` and everything under it, gone, with one directory open at a time.
    ///
    /// `fs::remove_dir_all` recurses with the parent's directory handle open while its
    /// children are removed, so it holds a descriptor per level. The scratch trees of this
    /// module are deep on purpose — `cp -rL` over a link cycle leaves a destination ~1600
    /// levels deep, and `a_tree_500_levels_deep…` makes 500 — and the tests here run in one
    /// process several at a time: measured over a whole run of this module with
    /// `ls /proc/self/fd | wc -l`, the peak was 1630 descriptors, and on a runner whose
    /// `RLIMIT_NOFILE` is a container default (1024) another test's run is the one that
    /// fails — job 61's G3: `the_walk_follows_inode_order`,
    /// `cp: cannot open '…/s/z.txt' for reading: Too many open files`.
    fn remove_tree(d: &Path) -> io::Result<()> {
        enum Job {
            Enter(PathBuf),
            /// `d`'s children are pushed after this, so it is reached only once they are gone.
            Leave(PathBuf),
        }
        let mut stack = vec![Job::Enter(d.to_path_buf())];
        let mut failed: Option<io::Error> = None;
        while let Some(job) = stack.pop() {
            let p = match job {
                Job::Leave(p) => {
                    keep(&mut failed, fs::remove_dir(&p));
                    continue;
                }
                Job::Enter(p) => p,
            };
            // One handle, for this one directory; it is dropped before the next is read.
            let rd = match fs::read_dir(&p) {
                Ok(rd) => rd,
                Err(e) => {
                    keep(&mut failed, Err(e));
                    continue;
                }
            };
            stack.push(Job::Leave(p.clone()));
            for e in rd.flatten() {
                let child = e.path();
                if is_dir_entry(&e) {
                    stack.push(Job::Enter(child));
                } else {
                    keep(&mut failed, fs::remove_file(&child));
                }
            }
        }
        match failed {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// Keep the first error of a step of [`remove_tree`]. "It is not there" is not one: the
    /// tree is being taken away, and an entry another process removed first is gone.
    fn keep(failed: &mut Option<io::Error>, step: io::Result<()>) {
        let Err(e) = step else { return };
        if e.kind() != io::ErrorKind::NotFound {
            failed.get_or_insert(e);
        }
    }

    /// Whether a listed entry is a directory *itself* — a symbolic link to one is not, as
    /// `chmod_all` and `remove_tree` must not follow out of the tree.
    fn is_dir_entry(e: &fs::DirEntry) -> bool {
        match e.file_type() {
            Ok(t) => t.is_dir(),
            // A platform whose listing carries no type: ask, without following the link.
            Err(_) => fs::symlink_metadata(e.path())
                .map(|m| m.is_dir())
                .unwrap_or(false),
        }
    }

    /// The descriptors of this process that point at or under `d` (`/proc/self/fd`):
    /// what a walk of a tree under `d` would hold. 0 where there is no `procfs`.
    fn open_fds_under(d: &Path) -> usize {
        let Ok(rd) = fs::read_dir("/proc/self/fd") else {
            return 0;
        };
        let want = d.as_os_str().as_encoded_bytes();
        rd.flatten()
            .filter(|e| {
                std::fs::read_link(e.path())
                    .map(|t| t.as_os_str().as_encoded_bytes().starts_with(want))
                    .unwrap_or(false)
            })
            .count()
    }

    fn write(d: &Path, name: &str, bytes: &[u8]) {
        let path = d.join(name);
        fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        fs::write(&path, bytes).expect("write");
    }

    fn md(d: &Path, name: &str) -> fs::Metadata {
        fs::symlink_metadata(d.join(name)).unwrap_or_else(|e| panic!("stat {name}: {e}"))
    }

    fn got(d: &Path, name: &str) -> Vec<u8> {
        fs::read(d.join(name)).unwrap_or_else(|e| panic!("reading {name}: {e}"))
    }

    fn mode(d: &Path, name: &str) -> u32 {
        md(d, name).permissions().mode()
    }

    fn ino(d: &Path, name: &str) -> u64 {
        md(d, name).ino()
    }

    fn nlink(d: &Path, name: &str) -> u64 {
        md(d, name).nlink()
    }

    fn is_symlink(d: &Path, name: &str) -> bool {
        md(d, name).file_type().is_symlink()
    }

    fn mtime(d: &Path, name: &str) -> i64 {
        md(d, name).mtime()
    }

    fn exists(d: &Path, name: &str) -> bool {
        fs::symlink_metadata(d.join(name)).is_ok()
    }

    /// Every name under `d`, relative to it, sorted: what a run left behind.
    fn tree(d: &Path) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut stack: Vec<(PathBuf, String)> = Vec::new();
        if let Ok(rd) = fs::read_dir(d) {
            for e in rd.flatten() {
                stack.push((e.path(), e.file_name().to_string_lossy().into_owned()));
            }
        }
        while let Some((p, rel)) = stack.pop() {
            out.push(rel.clone());
            if let Ok(rd) = fs::read_dir(&p) {
                for e in rd.flatten() {
                    stack.push((
                        e.path(),
                        format!("{rel}/{}", e.file_name().to_string_lossy()),
                    ));
                }
            }
        }
        out.sort();
        out
    }

    fn link_target(d: &Path, name: &str) -> String {
        fs::read_link(d.join(name))
            .expect("readlink")
            .to_string_lossy()
            .into_owned()
    }

    /// The whole failure, for an assertion message.
    fn report(o: &RunOutput) -> String {
        format!(
            "code {} stdout {:?} stderr {:?}",
            o.code,
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    }

    fn err(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    fn out(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    // ------------------------------------------------------------------ one pair of names

    #[test]
    fn a_plain_copy_makes_an_identical_file() {
        let d = dir("plain");
        write(&d, "a.txt", b"hello\n");
        let o = r(&d, &["@a.txt", "@b.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(o.stdout, b"", "without -v nothing is printed");
        assert_eq!(o.stderr, b"");
        assert_eq!(got(&d, "b.txt"), b"hello\n");
    }

    /// The card says `bounded_memory: true`: `copy_reg` moves one `CHUNK` at a time, so a
    /// file several chunks long has to come out whole and in order. (The RSS half of that
    /// contract is measured live in `tests/golden/pipeline.yaml`, `cp-bounded-mem`.)
    #[test]
    fn a_file_larger_than_the_chunk_comes_out_whole() {
        let d = dir("chunky");
        let mut data: Vec<u8> = Vec::new();
        for i in 0..(3 * CHUNK + 17) {
            data.push((i % 251) as u8);
        }
        write(&d, "big", &data);
        let o = r(&d, &["@big", "@copy"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(got(&d, "copy"), data);
    }

    #[test]
    fn verbose_reports_the_pair_quoted() {
        let d = dir("verbose");
        write(&d, "a.txt", b"A\n");
        let o = r(&d, &["-v", "@a.txt", "@b.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(
            out(&o),
            format!("'{}' -> '{}'\n", abs(&d, "a.txt"), abs(&d, "b.txt"))
        );
        assert_eq!(o.stderr, b"");
    }

    /// `quoteaf` is shell-escape-**always**: a name with a single quote goes in double
    /// quotes, a newline is escaped, a space only needs the single quotes. The bytes are the
    /// reference's, recorded as `cp-odd-names` in `tests/golden/text.yaml`.
    #[test]
    fn verbose_quotes_names_the_way_quoteaf_does() {
        let d = dir("quoteaf");
        write(&d, "we'ird", b"x\n");
        write(&d, "nl\nname", b"x\n");
        write(&d, "sp ace", b"x\n");
        // The name is in the path, so the quoting applies to the whole operand: a name with
        // a single quote makes the *entire* path a double-quoted string; a control character
        // is cut out of the single quotes as `$'\n'`; a space only needs the quotes.
        let a = abs(&d, "we'ird");
        let nl = abs(&d, "nl\nname");
        let (nl_head, nl_tail) = nl.split_once('\n').expect("the name has a newline");
        for (name, want) in [
            ("we'ird", format!("\"{a}\"")),
            ("nl\nname", format!("'{nl_head}'$'\\n''{nl_tail}'")),
            ("sp ace", format!("'{}'", abs(&d, "sp ace"))),
        ] {
            let src = d.join(name).to_str().expect("utf-8").to_owned();
            let o = r(&d, &["-v", src.as_str(), "@out"]);
            assert_eq!(o.code, 0, "{name}: {}", report(&o));
            assert_eq!(
                out(&o),
                format!(
                    "{} -> '{}'
",
                    want,
                    abs(&d, "out")
                ),
                "{name} is not quoted as the reference quotes it"
            );
        }
    }

    #[test]
    fn a_trailing_slash_on_the_destination_names_the_directory() {
        let d = dir("slash");
        write(&d, "a.txt", b"A\n");
        fs::create_dir(d.join("out")).expect("mkdir");
        let o = r(&d, &["-v", "@a.txt", "@out/"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(
            out(&o),
            format!("'{}' -> '{}'\n", abs(&d, "a.txt"), abs(&d, "out/a.txt"))
        );
        assert_eq!(got(&d, "out/a.txt"), b"A\n");
    }

    #[test]
    fn a_file_into_a_directory_takes_its_name() {
        let d = dir("intodir");
        write(&d, "a.txt", b"A\n");
        fs::create_dir(d.join("dir")).expect("mkdir");
        let o = r(&d, &["-v", "@a.txt", "@dir"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(
            out(&o),
            format!("'{}' -> '{}'\n", abs(&d, "a.txt"), abs(&d, "dir/a.txt"))
        );
        assert_eq!(got(&d, "dir/a.txt"), b"A\n");
    }

    /// `-t` is the destination, whatever the number of operands.
    #[test]
    fn target_directory_puts_every_source_under_it() {
        let d = dir("target");
        write(&d, "a.txt", b"A\n");
        write(&d, "b.txt", b"B\n");
        fs::create_dir(d.join("dir")).expect("mkdir");
        let o = r(&d, &["-t", "@dir", "@a.txt", "@b.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(got(&d, "dir/a.txt"), b"A\n");
        assert_eq!(got(&d, "dir/b.txt"), b"B\n");
    }

    /// `-T` says the destination is a file even with one source — and `-t` with `-T` is an
    /// argument error that does not even print the "Try" line (cp.c:1043-1047, measured).
    #[test]
    fn no_target_directory_treats_the_destination_as_a_file() {
        let d = dir("notdefile");
        write(&d, "a.txt", b"A\n");
        fs::create_dir(d.join("dir")).expect("mkdir");
        let o = r(&d, &["-T", "@a.txt", "@dir"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: cannot overwrite directory '{}' with non-directory\n",
                abs(&d, "dir")
            )
        );
        let o = r(&d, &["-t", "@dir", "-T", "@a.txt"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            "cp: cannot combine --target-directory (-t) and --no-target-directory (-T)\n"
        );
        assert!(!exists(&d, "dir/a.txt"), "nothing was copied");
    }

    #[test]
    fn a_missing_source_is_reported_with_the_errno() {
        let d = dir("missing");
        let o = r(&d, &["-v", "@nope", "@out"]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            format!(
                "cp: cannot stat '{}': No such file or directory\n",
                abs(&d, "nope")
            )
        );
        assert!(!exists(&d, "out"), "no destination is made");
    }

    #[test]
    fn an_unreadable_source_fails_on_the_open() {
        let d = dir("unreadable");
        write(&d, "secret", b"S\n");
        fs::set_permissions(d.join("secret"), fs::Permissions::from_mode(0o000)).expect("chmod");
        let o = r(&d, &["-v", "@secret", "@out"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: cannot open '{}' for reading: Permission denied\n",
                abs(&d, "secret")
            )
        );
    }

    #[test]
    fn a_directory_without_r_is_omitted() {
        let d = dir("nodir");
        write(&d, "s/f", b"F\n");
        let o = r(&d, &["-v", "@s", "@out"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: -r not specified; omitting directory '{}'\n",
                abs(&d, "s")
            )
        );
        assert!(!exists(&d, "out"));
    }

    #[test]
    fn the_same_file_named_twice_is_an_error() {
        let d = dir("same");
        write(&d, "a.txt", b"A\n");
        let o = r(&d, &["-v", "@a.txt", "@a.txt"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: '{}' and '{}' are the same file\n",
                abs(&d, "a.txt"),
                abs(&d, "a.txt")
            )
        );
        assert_eq!(got(&d, "a.txt"), b"A\n", "the file is left alone");
    }

    /// `same_file_ok` catches the same file named two ways by comparing the parent's inode
    /// with the basename (copy.c's `same_nameat`), so no `stat` of the destination is needed.
    #[test]
    fn the_same_file_under_two_names_is_an_error() {
        let d = dir("same2");
        write(&d, "a.txt", b"A\n");
        let o = r(&d, &["-v", "@a.txt", "@./a.txt"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert!(err(&o).contains("are the same file"), "{}", report(&o));
    }

    // ---------------------------------------------------------------------- the walk

    /// `copy_dir` lists a directory with `savedir (…, SAVEDIR_SORT_FASTREAD)`, which in
    /// coreutils 9.4 sorts the entries by `d_ino` (`lib/savedir.c:120-170`). The order is a
    /// property of the source tree, so the expectation is computed from the inode numbers
    /// this fixture happens to have — and the test says what the walk must agree with.
    #[test]
    fn the_walk_follows_inode_order() {
        let d = dir("order");
        for n in ["z.txt", "m.txt", "a.txt"] {
            write(&d, &format!("s/{n}"), b"x\n");
        }
        let mut names: Vec<(u64, String)> = ["z.txt", "m.txt", "a.txt"]
            .iter()
            .map(|n| (ino(&d, &format!("s/{n}")), (*n).to_owned()))
            .collect();
        names.sort();
        let want: String = names
            .iter()
            .map(|(_, n)| {
                format!(
                    "'{}' -> '{}'\n",
                    abs(&d, &format!("s/{n}")),
                    abs(&d, &format!("dst/{n}"))
                )
            })
            .collect();
        // The same names in the same creation order in the destination: only the order of
        // the *source* listing is at issue.
        let o = r(&d, &["-rv", "@s", "@dst"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        let said = out(&o);
        let made = abs(&d, "dst");
        let got: Vec<&str> = said
            .lines()
            .filter(|l| !l.ends_with(&format!(" -> '{made}'")))
            .collect();
        let want_lines: Vec<&str> = want.lines().collect();
        assert_eq!(got, want_lines, "the walk is not in inode order");
    }

    #[test]
    fn r_reproduces_a_tree_and_gives_every_directory_its_own_mode() {
        let d = dir("tree");
        write(&d, "s/f.txt", b"F\n");
        write(&d, "s/sub/g.txt", b"G\n");
        fs::create_dir(d.join("probe")).expect("mkdir");
        fs::set_permissions(d.join("s/sub"), fs::Permissions::from_mode(0o0500)).expect("chmod");
        let o = r(&d, &["-r", "@s", "@dst"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(got(&d, "dst/f.txt"), b"F\n");
        assert_eq!(got(&d, "dst/sub/g.txt"), b"G\n");
        // The mode of a directory being filled is raised to `u+rwx` and put back afterwards
        // (copy.c:1050-1075); if the restore were missing, `g.txt` would be there but the
        // mode would be 0700.
        // Without `-p` a directory is created with the source's bits less the `umask`
        // (copy.c's `make_dir`), so the reference point is what *this* run made of a `0777`
        // directory — not a value the test computes from its own process mask.
        fs::set_permissions(d.join("probe"), fs::Permissions::from_mode(0o777)).expect("chmod");
        let o = r(&d, &["-r", "-t", "@dst", "@probe"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        let base = mode(&d, "dst/probe") & 0o7777;
        assert_eq!(mode(&d, "dst/sub") & 0o7777, base & 0o0500);
        assert_eq!(mode(&d, "dst") & 0o7777, base & (mode(&d, "s") & 0o7777));
    }

    /// `cp -r s dst` with `dst` there makes `dst/s`; the merge form is `cp -r s/. dst`.
    #[test]
    fn r_merges_into_an_existing_directory() {
        let d = dir("merge");
        write(&d, "s/new.txt", b"N\n");
        write(&d, "dst/old.txt", b"O\n");
        let o = r(&d, &["-r", "@s/.", "@dst"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(got(&d, "dst/new.txt"), b"N\n");
        assert_eq!(
            got(&d, "dst/old.txt"),
            b"O\n",
            "what was there is left alone"
        );
    }

    #[test]
    fn an_unreadable_directory_inside_the_tree_is_reported() {
        let d = dir("nolist");
        write(&d, "s/nolist/f", b"F\n");
        fs::set_permissions(d.join("s/nolist"), fs::Permissions::from_mode(0o000)).expect("chmod");
        let o = r(&d, &["-r", "@s", "@dst"]);
        // So that the next run of this test can remove the scratch directory again.
        fs::set_permissions(d.join("s/nolist"), fs::Permissions::from_mode(0o700)).ok();
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: cannot access '{}': Permission denied\n",
                abs(&d, "s/nolist")
            )
        );
        assert!(
            exists(&d, "dst/nolist"),
            "the directory itself is still made"
        );
    }

    /// A tree whose `..` link is a symlink: with the default (`-P` under `-r`) the link is
    /// copied as a link, and the walk does not follow it.
    #[test]
    fn a_dot_dot_link_inside_a_tree_is_copied_as_a_link() {
        let d = dir("dotdot");
        write(&d, "x/d/q.txt", b"Q\n");
        std::os::unix::fs::symlink("..", d.join("x/up")).expect("symlink");
        let o = r(&d, &["-r", "@x", "@y"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(link_target(&d, "y/up"), "..");
        assert_eq!(got(&d, "y/d/q.txt"), b"Q\n");
    }

    /// `-L` *does* follow it, and the copy of `x` would be infinite: the reference stops at
    /// the destination's name getting too long, and so does the walk — with an explicit
    /// stack, not with machine recursion. What this pins is the stop and its errno, not the
    /// depth it stops at: getting there costs the walk a look at every prefix of the name it
    /// built, which is NOTES.md "Known differences" 5. Nothing in `tests/gnu-diff.yaml`
    /// compares that, and no row is added for it: a row that got its length from `PATH_MAX`
    /// alone would compare a limit of the file system, not a decision of the copy. The
    /// 500-level fixture in `a_tree_500_levels_deep_is_copied_without_recursion` is the
    /// other half of the same point: the stack, not the machine, holds the depth.
    #[test]
    fn following_a_cyclic_link_terminates_with_a_name_too_long() {
        let d = dir("cycle");
        write(&d, "x/d/q.txt", b"Q\n");
        std::os::unix::fs::symlink("..", d.join("x/up")).expect("symlink");
        let o = r(&d, &["-rL", "@x", "@y"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert!(
            err(&o).contains("File name too long"),
            "not a name-too-long failure: {}",
            report(&o)
        );
    }

    /// A deep tree, copied and then removed: neither the walk nor the scratch teardown may
    /// hold a descriptor per level (see [`remove_tree`]). The open
    /// directories of a walk share a budget, set low here; a descriptor per level, or for
    /// every few levels, goes past it.
    #[test]
    fn a_deep_fixture_holds_no_descriptor_per_level() {
        const LEVELS: usize = 1200;
        let d = dir("deepfd");
        // One child per directory, one letter per level: the point is the depth, and the
        // names stay well inside `PATH_MAX`.
        let mut path = String::from("s");
        for _ in 0..LEVELS {
            path.push_str("/a");
            fs::create_dir_all(d.join(&path)).expect("mkdir");
        }
        write(&d, &format!("{path}/leaf"), b"L\n");
        let under = path.split_once('/').expect("the tree has levels").1;

        // Sample the descriptors pointing into this fixture while the run and the teardown
        // go on; the peak is what a per-level walk shows.
        let (stop, sampler) = {
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let d = d.to_path_buf();
            let t = {
                let stop = stop.clone();
                std::thread::spawn(move || {
                    let mut peak = 0;
                    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                        peak = peak.max(open_fds_under(&d));
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    peak
                })
            };
            (stop, t)
        };
        let o = {
            // the budget is the whole process's
            let _one_run_at_a_time = crate::TEST_RUNS.lock().unwrap_or_else(|e| e.into_inner());
            let was = gvnix_applet_api::dirfd::set_limit(16);
            let o = r_locked(&d, &["-r", "@s", "@dst"]);
            gvnix_applet_api::dirfd::set_limit(was);
            o
        };
        let code = o.code;
        let made = exists(&d, &format!("dst/{under}/leaf"));
        chmod_all(&d, 0o700);
        let removed = remove_tree(&d);
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let peak = sampler.join().unwrap_or(0);

        assert_eq!(code, 0, "the {LEVELS}-level copy did not finish");
        assert!(made, "the {LEVELS}-level tree was not copied");
        assert!(removed.is_ok(), "the {LEVELS}-level tree was not removed");
        // the budget set above, and what the copy of one entry adds to it
        assert!(
            peak <= 32,
            "a walk of a {LEVELS}-level tree held {peak} descriptors into it: one per level"
        );
        assert!(!exists(&d, "s"), "the copy left the source tree");
    }

    #[test]
    fn a_tree_500_levels_deep_is_copied_without_recursion() {
        let d = dir("deep");
        let mut path = String::from("s");
        for i in 0..500 {
            path.push_str(&format!("/e{i}"));
            fs::create_dir_all(d.join(&path)).expect("mkdir");
        }
        write(&d, &format!("{path}/leaf"), b"L\n");
        let o = r(&d, &["-r", "@s", "@dst"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        // The source's last component becomes `dst`, so the copied leaf is under it.
        let under = path.split_once('/').expect("the tree has levels").1;
        assert_eq!(got(&d, &format!("dst/{under}/leaf")), b"L\n");
    }

    #[test]
    fn a_dot_source_copies_its_contents_not_itself() {
        let d = dir("dot");
        write(&d, "s/a.txt", b"A\n");
        fs::create_dir(d.join("dst")).expect("mkdir");
        let o = r(&d, &["-r", "@s/.", "@dst"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(got(&d, "dst/a.txt"), b"A\n");
        let entries: Vec<String> = fs::read_dir(d.join("dst"))
            .expect("read_dir")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["a.txt".to_string()], "only the contents");
    }

    // ------------------------------------------------------------------- links and modes

    /// `-l`: the destination is the same inode, not a copy of it.
    #[test]
    fn link_makes_the_same_inode() {
        let d = dir("hardlink");
        write(&d, "a.txt", b"A\n");
        let o = r(&d, &["-v", "-l", "@a.txt", "@h.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(ino(&d, "a.txt"), ino(&d, "h.txt"));
        assert_eq!(nlink(&d, "a.txt"), 2);
    }

    /// `-s`: the destination is a link *to the name that was given*, not to a resolved one.
    #[test]
    fn symbolic_makes_a_link_to_the_operand() {
        let d = dir("sym");
        write(&d, "a.txt", b"A\n");
        let o = r(&d, &["-v", "-s", "@a.txt", "@l.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert!(is_symlink(&d, "l.txt"));
        assert_eq!(link_target(&d, "l.txt"), abs(&d, "a.txt"));
        assert_eq!(got(&d, "l.txt"), b"A\n", "and it resolves");
    }

    #[test]
    fn p_copies_a_link_as_a_link_and_keeps_its_target() {
        let d = dir("plink");
        write(&d, "target.txt", b"T\n");
        std::os::unix::fs::symlink("target.txt", d.join("link")).expect("symlink");
        let o = r(&d, &["-v", "-P", "@link", "@out"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert!(is_symlink(&d, "out"));
        assert_eq!(
            link_target(&d, "out"),
            "target.txt",
            "the target is copied verbatim"
        );
    }

    /// Without `-P` (the default when not recursing) a symbolic link source is *followed*,
    /// and the destination is a regular file: `cp-deref-symlink` in the golden suite.
    #[test]
    fn a_link_is_followed_unless_told_otherwise() {
        let d = dir("deref");
        write(&d, "target.txt", b"T\n");
        std::os::unix::fs::symlink("target.txt", d.join("link")).expect("symlink");
        let o = r(&d, &["-v", "@link", "@out"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert!(!is_symlink(&d, "out"));
        assert_eq!(got(&d, "out"), b"T\n");
    }

    #[test]
    fn a_dangling_link_is_copied_as_a_link_or_fails_when_followed() {
        let d = dir("dangle");
        std::os::unix::fs::symlink("nowhere", d.join("link")).expect("symlink");
        let o = r(&d, &["-P", "@link", "@out"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(link_target(&d, "out"), "nowhere");
        let o = r(&d, &["-L", "@link", "@out2"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert!(
            err(&o).contains("No such file or directory"),
            "{}",
            report(&o)
        );
        assert!(!exists(&d, "out2"));
    }

    #[test]
    fn p_keeps_the_mode_and_the_times() {
        let d = dir("preserve");
        write(&d, "a.txt", b"A\n");
        let at = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_551_675_967);
        let f = fs::OpenOptions::new()
            .write(true)
            .open(d.join("a.txt"))
            .expect("open");
        f.set_times(fs::FileTimes::new().set_modified(at))
            .expect("set mtime");
        fs::set_permissions(d.join("a.txt"), fs::Permissions::from_mode(0o0640)).expect("chmod");
        let o = r(&d, &["-p", "@a.txt", "@b.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(mode(&d, "b.txt") & 0o7777, 0o0640);
        assert_eq!(mtime(&d, "b.txt"), 1_551_675_967);
    }

    /// Without `-p` the mode is the source's masked by `umask` through the creation, and an
    /// existing destination keeps what it had (measured; `cp-overwrite-mode`).
    #[test]
    fn a_plain_copy_does_not_change_the_destination_mode() {
        let d = dir("mode");
        write(&d, "src.txt", b"S\n");
        write(&d, "dst.txt", b"D\n");
        fs::set_permissions(d.join("src.txt"), fs::Permissions::from_mode(0o0666)).expect("chmod");
        fs::set_permissions(d.join("dst.txt"), fs::Permissions::from_mode(0o0600)).expect("chmod");
        let o = r(&d, &["@src.txt", "@dst.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(mode(&d, "dst.txt") & 0o7777, 0o0600);
        assert_eq!(got(&d, "dst.txt"), b"S\n");
    }

    /// A new file gets the source's bits less the process `umask` — measured on the
    /// reference: a `0600` source copied plainly stays `0600`, where the default creation
    /// would be `0644`. The mask itself is not something a test may assume (the applet reads
    /// it by setting it for a moment — `crate::TEST_RUNS` keeps that to one run at a time),
    /// so the reference point is what the *same run* made of an unrestricted source.
    #[test]
    fn a_new_file_gets_the_source_mode_less_the_umask() {
        let d = dir("umask");
        write(&d, "wide.txt", b"W\n");
        write(&d, "narrow.txt", b"N\n");
        fs::set_permissions(d.join("wide.txt"), fs::Permissions::from_mode(0o0777)).expect("chmod");
        fs::set_permissions(d.join("narrow.txt"), fs::Permissions::from_mode(0o0600))
            .expect("chmod");
        fs::create_dir(d.join("dst")).expect("mkdir");
        let o = r(&d, &["-t", "@dst", "@wide.txt", "@narrow.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        let base = mode(&d, "dst/wide.txt") & 0o7777;
        assert_eq!(mode(&d, "dst/narrow.txt") & 0o7777, base & 0o0600);
    }

    /// `--no-preserve=mode` with `-a`: the same creation rule, not the source's mode.
    /// `--no-preserve=mode` with `-a`: the source's bits are not carried at all, so two
    /// sources with different modes end up identical (measured on the reference: a `0600`
    /// source becomes `0644`, the default). Same run, so no assumption about the mask.
    #[test]
    fn no_preserve_mode_creates_with_the_default() {
        let d = dir("nomode");
        write(&d, "wide.txt", b"W\n");
        write(&d, "narrow.txt", b"N\n");
        fs::set_permissions(d.join("wide.txt"), fs::Permissions::from_mode(0o0777)).expect("chmod");
        fs::set_permissions(d.join("narrow.txt"), fs::Permissions::from_mode(0o0600))
            .expect("chmod");
        fs::create_dir(d.join("dst")).expect("mkdir");
        let o = r(
            &d,
            &[
                "-a",
                "--no-preserve=mode",
                "-t",
                "@dst",
                "@wide.txt",
                "@narrow.txt",
            ],
        );
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(
            mode(&d, "dst/narrow.txt") & 0o7777,
            mode(&d, "dst/wide.txt") & 0o7777
        );
    }

    /// Preserving the *ownership* of an existing destination does not touch its mode: the
    /// `else` of `if (*new_dst)` (copy.c:1497-1500) zeroes `omitted_permissions`, and
    /// `set_owner` is not even called when the owner already matches (copy.c:1644). Measured
    /// on the reference: from a `0640` source to a `0644` destination with
    /// `--preserve=ownership`, the destination stays `0644`.
    #[test]
    fn preserving_ownership_does_not_change_an_existing_destination_mode() {
        let d = dir("ownmode");
        write(&d, "s.txt", b"S\n");
        write(&d, "t.txt", b"T\n");
        fs::set_permissions(d.join("s.txt"), fs::Permissions::from_mode(0o0640)).expect("chmod");
        fs::set_permissions(d.join("t.txt"), fs::Permissions::from_mode(0o0644)).expect("chmod");
        let o = r(&d, &["--preserve=ownership", "@s.txt", "@t.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(mode(&d, "t.txt") & 0o7777, 0o0644);
        assert_eq!(got(&d, "t.txt"), b"S\n");
    }

    /// The same with `-a --no-preserve=mode`, from a source whose mode the destination never
    /// had (measured: a `4755` source onto a `0644` destination leaves `0644`) — with
    /// `*new_dst` false, none of `copy_reg`'s mode branches runs.
    #[test]
    fn no_preserve_mode_leaves_an_existing_destinations_mode_alone() {
        let d = dir("ownmode2");
        write(&d, "s.txt", b"S\n");
        write(&d, "t.txt", b"T\n");
        fs::set_permissions(d.join("s.txt"), fs::Permissions::from_mode(0o4755)).expect("chmod");
        fs::set_permissions(d.join("t.txt"), fs::Permissions::from_mode(0o0644)).expect("chmod");
        let o = r(&d, &["-a", "--no-preserve=mode", "@s.txt", "@t.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(mode(&d, "t.txt") & 0o7777, 0o0644);
    }

    /// `--no-preserve=mode` asks for the *default permissions*, which carry no file type
    /// bits, and `set_acl` sets the special bits only "if any are set" in the mode it is
    /// given (lib/qset-acl.c:29-36; the `early_chmod` test at lib/set-permissions.c:796 is
    /// that branch). A new directory therefore keeps the sticky bit its `mkdir` was handed
    /// the source's `CHMOD_MODE_BITS` for (copy.c:2944). Measured on the reference with a
    /// `1777` source: the new directory is `1755`, not `0755`. The permission bits are
    /// compared with what a plain recursive copy of the same directory made, so the test
    /// assumes nothing about the process `umask`.
    #[test]
    fn no_preserve_mode_keeps_a_new_directorys_sticky_bit() {
        let d = dir("sticky");
        for n in ["stk", "plain"] {
            fs::create_dir_all(d.join(format!("s/{n}"))).expect("mkdir");
        }
        fs::set_permissions(d.join("s/stk"), fs::Permissions::from_mode(0o1777)).expect("chmod");
        fs::set_permissions(d.join("s/plain"), fs::Permissions::from_mode(0o0777)).expect("chmod");
        fs::create_dir(d.join("td")).expect("mkdir td");
        let o = r(&d, &["-a", "--no-preserve=mode", "@s/stk", "@td/stk"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        let o = r(&d, &["-a", "--no-preserve=mode", "@s/plain", "@td/plain"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        // The same option on the same mode without the sticky bit is the reference point,
        // so the mask of this run cancels out of the comparison.
        let base = mode(&d, "td/plain") & 0o7777;
        assert_eq!(base & 0o1000, 0, "the fixture: {base:o}");
        let m = mode(&d, "td/stk") & 0o7777;
        assert_eq!(
            m,
            base | 0o1000,
            "the sticky bit was dropped: {m:o} vs {base:o}"
        );
    }

    // ------------------------------------------------------ extended attributes (card §4)

    /// Put an attribute on a fixture. The copy reaches attributes through `AuthFs` (the
    /// contract's, api-0.90); a unit test has no handle on the `Ctx` of its own run, so the
    /// fixture builds its own with the constructor the in-process harness uses,
    /// [`RunCtx::new`], under its allow-all grant. The fixture and the copy then ask the
    /// same call, which is what a fixture for attributes wants. Names and values are bytes
    /// — an attribute name is not a path, and only the path is an `OsStr` (04 §6). Every
    /// path handed here is absolute, as `dir()` makes them.
    fn xattr_fs() -> gvnix_applet_api::AuthFs {
        RunCtx::new(
            std::env::current_dir().unwrap_or_else(|e| panic!("current_dir: {e}")),
            Default::default(),
            0,
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
        .fs()
        .clone()
    }

    fn setxa(p: &Path, name: &[u8], value: &[u8]) {
        xattr_fs()
            .set_xattr(p, name, value, true)
            .unwrap_or_else(|e| panic!("setxattr {} on {}: {e}", hex(name), p.display()));
    }

    /// The attributes a fixture holds, as the copy sees them: names and values in bytes,
    /// sorted, so a test says what crossed and what did not.
    fn xas(d: &Path, name: &str) -> Vec<(Vec<u8>, Vec<u8>)> {
        let p = d.join(name);
        let mut v = xattr_fs()
            .xattrs(&p, true)
            .unwrap_or_else(|e| panic!("listxattr {}: {e}", p.display()));
        v.sort();
        v
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    /// Can a file here hold a `user.` attribute at all? Asked, not assumed (12 §2 rule 5).
    /// Every test of this group builds its fixture out of one, and a file system under
    /// TMPDIR without `user_xattr` — tmpfs is what `/tmp` is on some containers — cannot
    /// provide it: the test says so and stops, as upstream's `test skipped:` branches do
    /// when its `setfattr` fails.
    fn holds_attrs(d: &Path) -> bool {
        let p = d.join("xattr-probe");
        if fs::write(&p, b"p\n").is_err() {
            return false;
        }
        let ok = xattr_fs().set_xattr(&p, b"user.probe", b"x", true).is_ok();
        let _ = fs::remove_file(&p);
        ok
    }

    /// The largest value for which this file system gives a fresh file **two** `user.`
    /// attributes with twelve-byte names — asked, not assumed (12 §2 rule 5). The test below
    /// needs a source that holds two, and a destination that refuses a third of the same
    /// footprint. `None` when it holds no attribute at all.
    fn two_attribute_size(d: &Path) -> Option<usize> {
        let holds = |n: usize| -> bool {
            // A fresh file for every question: an answer must not depend on what the last
            // one left behind.
            let p = d.join(format!("probe{n}"));
            if fs::write(&p, b"p\n").is_err() {
                return false;
            }
            let value = vec![b'x'; n];
            let ok = xattr_fs()
                .set_xattr(&p, b"user.probe01", &value, true)
                .is_ok()
                && xattr_fs()
                    .set_xattr(&p, b"user.probe02", &value, true)
                    .is_ok();
            let _ = fs::remove_file(&p);
            ok
        };
        if !holds(1) {
            return None;
        }
        // 65535 is the kernel's `XATTR_SIZE_MAX` less one; ext4 with 4 KiB blocks answers
        // 2027 for two attributes of this footprint, 4040 for one.
        let (mut lo, mut hi) = (1, 65536usize);
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if holds(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Some(lo)
    }

    /// Attributes and their values are opaque bytes, and the byte strings cross unchanged —
    /// a name that is not valid UTF-8, a value holding a NUL. What asks for them is
    /// `--preserve=xattr`, `--preserve=all` and `-a` (which implies it, cp.c:1012-1023);
    /// `-p` and `--preserve=<list>` without `xattr` do not (measured: the destination of
    /// `cp -p` holds no attribute), and neither does a plain copy.
    #[test]
    fn an_attribute_crosses_with_the_three_flags_that_ask_for_it() {
        let d = dir("xattrcross");
        if !holds_attrs(&d) {
            println!("skipped: this file system holds no user. attribute");
            return;
        }
        write(&d, "s.txt", b"data\n");
        setxa(&d.join("s.txt"), b"user.t", b"yes");
        setxa(&d.join("s.txt"), b"user.bin", b"b\0inary");
        setxa(&d.join("s.txt"), b"user.\xffnod", b"n");
        let want = vec![
            (b"user.bin".to_vec(), b"b\0inary".to_vec()),
            (b"user.t".to_vec(), b"yes".to_vec()),
            (b"user.\xffnod".to_vec(), b"n".to_vec()),
        ];
        assert_eq!(xas(&d, "s.txt"), want, "the fixture");

        // A plain copy: nothing (measured).
        let o = r(&d, &["@s.txt", "@p0.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(got(&d, "p0.txt"), b"data\n");
        assert_eq!(
            xas(&d, "p0.txt"),
            vec![],
            "a plain copy carries no attribute"
        );

        for (n, (flag, copies)) in [
            ("--preserve=xattr", true),
            ("--preserve=all", true),
            ("-a", true),
            ("-p", false),
            ("--preserve=mode", false),
            ("--preserve=timestamps", false),
        ]
        .into_iter()
        .enumerate()
        {
            let dst = format!("d{n}.txt");
            let o = r(&d, &[flag, "@s.txt", &format!("@{dst}")]);
            assert_eq!(o.code, 0, "{flag}: {}", report(&o));
            assert_eq!(err(&o), "", "{flag}: said something");
            assert_eq!(got(&d, &dst), b"data\n", "{flag}: the data");
            if copies {
                assert_eq!(xas(&d, &dst), want, "{flag}: the attributes");
            } else {
                assert_eq!(xas(&d, &dst), vec![], "{flag}: asked for no attribute");
            }
        }
    }

    /// A destination that has no room for another attribute: the reference names the
    /// attribute twice and answers `No space left on device`, once per name, and goes on to
    /// try the rest; the exit status is what `--preserve=xattr`/`--preserve=all`/`-a` make of
    /// a failed preservation (copy.c:765-796, copy.c:708-738). Measured in the reference
    /// container, onto a destination whose attribute area is full: exit 1 with one line per
    /// name, exit 0 with the same lines, and silent — the data copied in every case. The name
    /// that is not valid UTF-8 is quoted the way the reference quotes it, which is the
    /// `quoteaf` of its bytes.
    #[test]
    fn an_attribute_that_does_not_fit_says_so_the_three_ways() {
        const ENOSPC: i32 = 28; // Linux's number, as the port's own consts use
        let d = dir("xattrfull");
        write(&d, "s.txt", b"x\n");
        write(&d, "d.txt", b"old\n");
        write(&d, "probe", b"p\n");
        // What one attribute of this footprint costs here, and then a destination that will
        // take no more of them: the fixture asks the file system (12 §2 rule 5). The two
        // names the copy is asked to carry have the same length and the same value size, so
        // what the destination refused for the fixture's own it refuses for them — the
        // reference's `ENOSPC`, whatever the block size turns out to be.
        let size = match two_attribute_size(&d) {
            Some(n) => n,
            None => {
                println!("skipped: this file system holds no user. attribute at all");
                return;
            }
        };
        let mut filled = 0;
        let value = vec![b'y'; size];
        loop {
            let name = format!("user.fill.{filled:02}");
            match xattr_fs().set_xattr(&d.join("d.txt"), name.as_bytes(), &value, true) {
                Ok(()) => filled += 1,
                Err(e) if e.errno() == Some(ENOSPC) => break,
                Err(e) => {
                    println!(
                        "skipped: this file system refused its {}th attribute with {}",
                        filled + 1,
                        e.errno().unwrap_or(0)
                    );
                    return;
                }
            }
            if filled > 64 {
                println!(
                    "skipped: this file system's attribute area is not bounded at {size} bytes"
                );
                return;
            }
        }
        assert!(
            filled > 0,
            "the fixture: a destination that holds no attribute"
        );
        // Two names of that footprint, one of them not valid UTF-8; both are refused, and the
        // copy is asked to carry them in one run (the reference tries the rest after a
        // failure, which is why there are two lines).
        setxa(&d.join("s.txt"), b"user.huge.01", &value);
        setxa(&d.join("s.txt"), b"user.\xffhuge.1", &value);
        // One line per name that did not fit — the set of them is what is fixed, not the
        // order the file system lists the names in, so both sides are sorted.
        let want = [
            "cp: setting attribute 'user.'$'\\377''huge.1' for 'user.'$'\\377''huge.1': No space left on device",
            "cp: setting attribute 'user.huge.01' for 'user.huge.01': No space left on device",
        ];
        let said = |o: &RunOutput| {
            let text = err(o);
            let mut v: Vec<String> = text.lines().map(str::to_owned).collect();
            v.sort();
            v
        };
        let o = r(&d, &["--preserve=xattr", "@s.txt", "@d.txt"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(said(&o), want, "--preserve=xattr");
        assert_eq!(got(&d, "d.txt"), b"x\n", "the data was written first");

        let o = r(&d, &["--preserve=all", "@s.txt", "@d.txt"]);
        assert_eq!(
            o.code,
            0,
            "--preserve=all leaves the copy standing: {}",
            report(&o)
        );
        assert_eq!(said(&o), want, "--preserve=all");

        let o = r(&d, &["-a", "@s.txt", "@d.txt"]);
        assert_eq!(o.code, 0, "-a says nothing: {}", report(&o));
        assert_eq!(
            err(&o),
            "",
            "-a reports nothing at all (copy_attr gets no context)"
        );
        assert_eq!(got(&d, "d.txt"), b"x\n");

        // What did not fit is not there, in any of the three: the destination keeps the
        // attributes it was filled with and gains none of the source's.
        let names: Vec<String> = xas(&d, "d.txt")
            .iter()
            .map(|(n, _)| String::from_utf8_lossy(n).into_owned())
            .collect();
        assert!(
            names.iter().all(|n| !n.contains("huge")),
            "the two that did not fit crossed: {names:?}"
        );
        assert_eq!(
            names.len(),
            filled,
            "the fixture's own attributes are untouched"
        );
    }

    /// A file system that has no attributes at all answers `ENOTSUP`, and the reference
    /// treats that as a different failure: one line naming the **destination** — `setting
    /// attributes for %s`, not the attribute name — and no further name is tried
    /// (libcopyattr through copy.c:765-796; `errno_unsupported` is `ENOTSUP`/`ENODATA`,
    /// copy.c:700-703). Measured in the reference container, whose `/dev/shm` is a tmpfs
    /// without `user_xattr`: one line for a source holding three attributes, exit 1 with
    /// `--preserve=xattr`, silent with `--preserve=all` and with `-a`.
    #[test]
    fn a_file_system_with_no_attributes_names_the_destination_once() {
        let d = dir("xattrnotsup");
        if !holds_attrs(&d) {
            println!("skipped: this file system holds no user. attribute");
            return;
        }
        write(&d, "s.txt", b"data\n");
        for (n, v) in [(b"user.a", b"1"), (b"user.b", b"2"), (b"user.c", b"3")] {
            setxa(&d.join("s.txt"), n, v);
        }
        // A second file system is the point of the test, so this fixture is not under
        // TMPDIR; it is its own directory, and `Scratch` removes it again.
        let Some(other) = no_xattr_fs("xattrnotsup") else {
            println!("skipped: no file system here without attribute support");
            return;
        };
        let _keep = Scratch(other.clone());
        let to = other.join("t.txt");
        let to = to.to_str().expect("utf-8 path").to_owned();

        let o = r(&d, &["--preserve=xattr", "@s.txt", &to]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!("cp: setting attributes for '{to}': Operation not supported\n")
        );
        assert_eq!(
            std::fs::read(&to).unwrap_or_default(),
            b"data\n",
            "the data crossed"
        );
        assert_eq!(xas(&d, "s.txt").len(), 3, "the source keeps its own");

        for flag in ["--preserve=all", "-a"] {
            let o = r(&d, &[flag, "@s.txt", &to]);
            assert_eq!(o.code, 0, "{flag}: {}", report(&o));
            assert_eq!(
                err(&o),
                "",
                "{flag}: an unsupported file system is not reported"
            );
            assert_eq!(std::fs::read(&to).unwrap_or_default(), b"data\n");
        }
    }

    /// A source nobody may write still has attributes, and putting them on a new destination
    /// needs that destination writable: the reference gives the new file `u+w` for the length
    /// of the copy and takes it back with the mode — "To allow copying xattrs on read-only
    /// files, create with u+w. This satisfies an inode permission check done by
    /// xattr_permission in fs/xattr.c of the GNU/Linux kernel" (copy.c:1444-1453), and the
    /// tail that takes it back is copy.c:1686-1700. Measured with GNU 9.4 on both file
    /// systems below: a `444` source leaves a `444` destination — holding the attribute on a
    /// file system that takes one, and holding only the data with exit 1 on one that does
    /// not, because a refused attribute copy sets `return_val = false` and the mode tail
    /// still runs (copy.c:1660-1700).
    #[test]
    fn a_read_only_source_is_given_the_write_bit_only_while_it_is_filled() {
        let d = dir("xattrro");
        if !holds_attrs(&d) {
            println!("skipped: this file system holds no user. attribute");
            return;
        }
        write(&d, "s.txt", b"data\n");
        setxa(&d.join("s.txt"), b"user.t", b"v");
        fs::set_permissions(d.join("s.txt"), fs::Permissions::from_mode(0o444)).expect("chmod 444");
        // What the mode of a new copy of this source is without any attribute asked for —
        // the reference's own answer, and measured the same `444` as below. Asking for the
        // attributes may not change it, whatever the process' umask is.
        let o = r(&d, &["@s.txt", "@plain.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        let want_mode = mode(&d, "plain.txt") & 0o777;

        let o = r(&d, &["--preserve=xattr", "@s.txt", "@t.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(err(&o), "", "a read-only source is not an error");
        assert_eq!(got(&d, "t.txt"), b"data\n");
        assert_eq!(
            mode(&d, "t.txt") & 0o777,
            want_mode,
            "the extra bit is taken back"
        );
        assert_eq!(xas(&d, "t.txt"), xas(&d, "s.txt"), "the attribute crossed");

        // A file system that takes no attributes: the copy fails, and still the data stays
        // and the mode is put back.
        let Some(other) = no_xattr_fs("xattrro") else {
            println!("skipped: no file system here without attribute support");
            return;
        };
        let _keep = Scratch(other.clone());
        let to = other.join("t.txt");
        let to = to.to_str().expect("utf-8 path").to_owned();
        let o = r(&d, &["--preserve=xattr", "@s.txt", &to]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!("cp: setting attributes for '{to}': Operation not supported\n")
        );
        assert_eq!(std::fs::read(&to).unwrap_or_default(), b"data\n");
        assert_eq!(
            fs::metadata(&to).unwrap().permissions().mode() & 0o777,
            want_mode,
            "a refused attribute copy leaves the mode as asked for"
        );
    }

    /// A file system that holds no attributes: `/dev/shm` is tmpfs on every Linux host, and
    /// the one the reference container mounts (`tests/docker/Dockerfile.gnu`) has no
    /// `user_xattr` — that is where the `ENOTSUP` above was measured. Where attributes can
    /// be set there is no such file system to copy to, and the caller says so.
    fn no_xattr_fs(name: &str) -> Option<PathBuf> {
        let d = Path::new("/dev/shm").join(format!("gvnix-cp-unit-{name}"));
        let _ = remove_tree(&d);
        fs::create_dir(&d).ok()?;
        fs::write(d.join("probe"), b"p\n").ok()?;
        match xattr_fs().set_xattr(&d.join("probe"), b"user.probe", b"x", true) {
            Err(e) if e.errno() == Some(ENOTSUP) => Some(d),
            Err(e) => {
                println!(
                    "skipped: /dev/shm refused user.probe with {}",
                    e.errno().unwrap_or(0)
                );
                let _ = remove_tree(&d);
                None
            }
            Ok(()) => {
                let _ = remove_tree(&d);
                None
            }
        }
    }

    // ---------------------------------------------------------------- the refused pairs

    #[test]
    fn n_leaves_the_destination_alone_and_warns_once() {
        let d = dir("noclobber");
        write(&d, "new.txt", b"NEW\n");
        write(&d, "old.txt", b"OLD\n");
        write(&d, "other.txt", b"x\n");
        let o = r(&d, &["-v", "-n", "@new.txt", "@old.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(
            got(&d, "old.txt"),
            b"OLD\n",
            "the destination is left alone"
        );
        assert_eq!(
            out(&o),
            "",
            "the reference prints no `-v` line for a refused pair"
        );
        assert_eq!(
            err(&o),
            "cp: warning: behavior of -n is non-portable and may change in future; \
             use --update=none instead\n",
            "the warning is printed once per run"
        );
        // With a target directory and two refused pairs it is still one warning.
        fs::create_dir(d.join("dir")).expect("mkdir");
        fs::copy(d.join("old.txt"), d.join("dir/other.txt")).expect("second destination");
        let o = r(&d, &["-v", "-n", "@new.txt", "@other.txt", "@dir"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(got(&d, "dir/other.txt"), b"OLD\n");
        assert_eq!(
            err(&o),
            "cp: warning: behavior of -n is non-portable and may change in future; \
             use --update=none instead\n"
        );
    }

    /// Round-2 review finding 1: `--no-clobber` is the same option as `-n` (cp.c:1069-1071
    /// is one `case 'n'` both spellings reach), so it must leave the destination's bytes
    /// alone and print the warning. Before the replay's `no-clobber` arm, every form here
    /// overwrote the destination and said nothing — data lost in silence. Measured for all
    /// four against the reference (goldens `cp-no-clobber`, `cp-no-clob`,
    /// `cp-a-no-clobber`, `cp-no-clobber-u`).
    #[test]
    fn no_clobber_leaves_the_destination_alone_in_every_spelling() {
        let d = dir("noclobber-long");
        for opts in [
            vec!["--no-clobber"],
            vec!["--no-clob"],          // glibc's unique prefix of the same name
            vec!["-a", "--no-clobber"], // `-a` first: it does not undo the no-clobber
            vec!["--no-clobber", "-u"], // and `-n` still wins over `-u`
        ] {
            write(&d, "new.txt", b"NEW\n");
            write(&d, "old.txt", b"OLD\n");
            let mut argv: Vec<&str> = vec!["-v"];
            argv.extend(opts.iter().copied());
            argv.extend(["@new.txt", "@old.txt"].iter());
            let o = r(&d, &argv);
            assert_eq!(o.code, 0, "{opts:?}: {}", report(&o));
            assert_eq!(
                got(&d, "old.txt"),
                b"OLD\n",
                "{opts:?}: the destination keeps its content"
            );
            assert_eq!(out(&o), "", "{opts:?}: a refused pair prints no `-v` line");
            assert_eq!(
                err(&o),
                "cp: warning: behavior of -n is non-portable and may change in future; \
                 use --update=none instead\n",
                "{opts:?}: the warning the loop prints"
            );
        }
    }

    #[test]
    fn u_copies_only_a_destination_that_is_older() {
        let d = dir("update");
        write(&d, "new.txt", b"NEW\n");
        write(&d, "old.txt", b"OLD\n");
        let t = |name: &str, secs: u64| {
            let f = fs::OpenOptions::new()
                .write(true)
                .open(d.join(name))
                .expect("open");
            f.set_times(fs::FileTimes::new().set_modified(
                std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs),
            ))
            .expect("set mtime");
        };
        t("new.txt", 2000);
        t("old.txt", 1000);
        let o = r(&d, &["-v", "-u", "@new.txt", "@old.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(got(&d, "old.txt"), b"NEW\n");
        assert_eq!(
            out(&o),
            format!("'{}' -> '{}'\n", abs(&d, "new.txt"), abs(&d, "old.txt"))
        );
        // The same run the other way round: the destination is newer, nothing happens.
        t("new.txt", 900);
        let o = r(&d, &["-v", "-u", "@new.txt", "@old.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(out(&o), "");
        assert_eq!(got(&d, "old.txt"), b"NEW\n");
    }

    #[test]
    fn remove_destination_unlinks_first_and_says_so() {
        let d = dir("removedst");
        write(&d, "src.txt", b"NEW\n");
        write(&d, "dst.txt", b"OLD\n");
        fs::set_permissions(d.join("dst.txt"), fs::Permissions::from_mode(0o0444)).expect("chmod");
        let o = r(&d, &["-v", "--remove-destination", "@src.txt", "@dst.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(
            out(&o),
            format!(
                "removed '{}'\n'{}' -> '{}'\n",
                abs(&d, "dst.txt"),
                abs(&d, "src.txt"),
                abs(&d, "dst.txt")
            )
        );
        assert_eq!(got(&d, "dst.txt"), b"NEW\n");
    }

    /// copy.c:2504-2512: two command-line sources whose destination names collide. The
    /// second one is refused, and the file the first made stands.
    #[test]
    fn two_sources_naming_the_same_name_do_not_overwrite_a_just_created_file() {
        let d = dir("twice");
        write(&d, "s1/a.txt", b"ONE\n");
        write(&d, "s2/a.txt", b"TWO\n");
        fs::create_dir(d.join("dst")).expect("mkdir");
        let o = r(&d, &["-v", "@s1/a.txt", "@s2/a.txt", "@dst"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: will not overwrite just-created '{}' with '{}'\n",
                abs(&d, "dst/a.txt"),
                abs(&d, "s2/a.txt")
            )
        );
        assert_eq!(got(&d, "dst/a.txt"), b"ONE\n");
    }

    #[test]
    fn a_repeated_source_is_a_warning_not_a_failure() {
        let d = dir("repeat");
        write(&d, "a.txt", b"A\n");
        fs::create_dir(d.join("dst")).expect("mkdir");
        let o = r(&d, &["-v", "@a.txt", "@a.txt", "@dst"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: warning: source file '{}' specified more than once\n",
                abs(&d, "a.txt")
            )
        );
        assert_eq!(got(&d, "dst/a.txt"), b"A\n");
    }

    /// The same file named two ways: `src_info` is keyed by `(dev,ino)` only
    /// (`triple_hash_no_name`, copy.c:2033-2050 — "a source file may be specified in
    /// many different ways. We want to warn about `cp a a d/` as well as `cp a ./a d/`"),
    /// so the second spelling is the warning, not a second copy: the reference says
    /// `specified more than once` and exits 0, and does NOT reach the "will not
    /// overwrite just-created" path. Measured against the reference, and
    /// `test_cp_duplicate_files_normalized_path` in the ported suite.
    #[test]
    fn the_same_source_under_another_name_is_the_warning_too() {
        let d = dir("repeatrel");
        write(&d, "a.txt", b"A\n");
        fs::create_dir(d.join("dst")).expect("mkdir");
        // the same file, spelled two ways: an extra `.` component in an absolute name
        let o = r(&d, &["@a.txt", "@./a.txt", "@dst"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: warning: source file '{}' specified more than once\n",
                abs(&d, "./a.txt")
            ),
            "{}",
            report(&o)
        );
        assert_eq!(got(&d, "dst/a.txt"), b"A\n");
    }

    /// With `-P`, `-d` or `-a` the same-file check compares what `lstat` sees of the two
    /// *names*, so a symbolic link and the file it happens to point at are not one file
    /// (the same distinction `src_info`'s comment at copy.c:2039-2045 makes).
    /// Measured against the reference: `cp -dl foo symlink` (with `symlink -> foo`) fails
    /// at the link with `cannot create hard link 'symlink' to 'foo': File exists`, and
    /// `cp -f --no-dereference file-link copy` copies the link and succeeds.
    #[test]
    fn a_link_is_not_the_file_it_points_at() {
        let d = dir("notsame");
        write(&d, "foo", b"abcd");
        std::os::unix::fs::symlink("foo", d.join("symlink")).expect("symlink");
        let o = r(&d, &["-dl", "@foo", "@symlink"]);
        assert_eq!(
            err(&o),
            format!(
                "cp: cannot create hard link '{}' to '{}': File exists\n",
                abs(&d, "symlink"),
                abs(&d, "foo")
            ),
            "{}",
            report(&o)
        );
        assert_eq!(o.code, 1, "{}", report(&o));
        // the link itself is still a link, and `foo` is untouched
        assert!(is_symlink(&d, "symlink"), "{}", report(&o));
        assert_eq!(got(&d, "foo"), b"abcd");

        let d2 = dir("notsame2");
        write(&d2, "file", b"F\n");
        write(&d2, "copy", b"C\n");
        std::os::unix::fs::symlink("file", d2.join("file-link")).expect("symlink");
        let o2 = r(&d2, &["-f", "--no-dereference", "@file-link", "@copy"]);
        assert_eq!(o2.code, 0, "{}", report(&o2));
        assert!(is_symlink(&d2, "copy"), "{}", report(&o2));
        assert_eq!(link_target(&d2, "copy"), "file");
    }

    // --------------------------------------------- the checks that keep a copy from being
    // a silent destruction of what was there

    #[test]
    fn a_directory_does_not_overwrite_a_file() {
        let d = dir("doverf");
        write(&d, "s/f", b"F\n");
        write(&d, "t.txt", b"T\n");
        let o = r(&d, &["-rv", "@s", "@t.txt"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: cannot overwrite non-directory '{}' with directory '{}'\n",
                abs(&d, "t.txt"),
                abs(&d, "s")
            )
        );
        assert_eq!(got(&d, "t.txt"), b"T\n");
    }

    /// `same_file_ok` follows the destination's name: a link to the source *is* the source.
    #[test]
    fn a_destination_that_resolves_to_the_source_is_the_same_file() {
        let d = dir("samevia");
        write(&d, "a.txt", b"A\n");
        std::os::unix::fs::symlink("a.txt", d.join("l.txt")).expect("symlink");
        let o = r(&d, &["-v", "@a.txt", "@l.txt"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: '{}' and '{}' are the same file\n",
                abs(&d, "a.txt"),
                abs(&d, "l.txt")
            )
        );
    }

    /// Two command-line sources that are hard links of one file: `--preserve=links` (which
    /// `-a` implies) reproduces the relationship at the destination instead of copying twice
    /// (copy.c:2682-2691, `remember_copied`).
    #[test]
    fn preserve_links_reproduces_a_hard_link_pair() {
        let d = dir("preservelinks");
        write(&d, "h1", b"H\n");
        std::fs::hard_link(d.join("h1"), d.join("h2")).expect("hard link");
        fs::create_dir(d.join("out")).expect("mkdir");
        let o = r(&d, &["-av", "@h1", "@h2", "@out"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(ino(&d, "out/h1"), ino(&d, "out/h2"), "the two are one file");
        assert_eq!(nlink(&d, "out/h1"), 2);
        // Without the preservation they are two separate copies.
        fs::create_dir(d.join("out2")).expect("mkdir");
        let o = r(&d, &["-rv", "--no-preserve=links", "@h1", "@h2", "@out2"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_ne!(ino(&d, "out2/h1"), ino(&d, "out2/h2"));
    }

    /// The destination's name is what the errors are reported against: a path under a
    /// non-directory, and a destination that cannot be written through.
    #[test]
    fn the_destination_open_errors_name_the_errno() {
        let d = dir("denom");
        write(&d, "a.txt", b"A\n");
        write(&d, "f.txt", b"F\n");
        let o = r(&d, &["-v", "@a.txt", "@f.txt/b"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: cannot stat '{}': Not a directory\n",
                abs(&d, "f.txt/b")
            )
        );

        write(&d, "ro.txt", b"OLD\n");
        fs::set_permissions(d.join("ro.txt"), fs::Permissions::from_mode(0o0444)).expect("chmod");
        let o = r(&d, &["-v", "@a.txt", "@ro.txt"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        // The pair is announced first — the reference does, and the golden case
        // `cp-err-permission` shows the same order for a source that cannot be opened.
        assert_eq!(
            out(&o),
            format!("'{}' -> '{}'\n", abs(&d, "a.txt"), abs(&d, "ro.txt"))
        );
        assert_eq!(
            err(&o),
            format!(
                "cp: cannot create regular file '{}': Permission denied\n",
                abs(&d, "ro.txt")
            )
        );
        assert_eq!(got(&d, "ro.txt"), b"OLD\n", "the file is still there");
    }

    /// `-f` (and `--remove-destination`) unlinks first, which is how a destination that
    /// cannot be written through is replaced at all.
    #[test]
    fn force_unlinks_a_destination_that_cannot_be_written_through() {
        let d = dir("forced");
        write(&d, "a.txt", b"A\n");
        write(&d, "ro.txt", b"OLD\n");
        fs::set_permissions(d.join("ro.txt"), fs::Permissions::from_mode(0o0444)).expect("chmod");
        let o = r(&d, &["-v", "-f", "@a.txt", "@ro.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        // `-f` is `unlink_dest_after_failed_open`: the pair is announced, the open fails,
        // the unlink reports `removed`, and the second open works. `--remove-destination`
        // unlinks *before* the open, and there the two lines come out the other way round —
        // `cp-remove-destination` in `tests/golden/text.yaml` pins that one.
        assert_eq!(
            out(&o),
            format!(
                "'{}' -> '{}'\nremoved '{}'\n",
                abs(&d, "a.txt"),
                abs(&d, "ro.txt"),
                abs(&d, "ro.txt")
            )
        );
        assert_eq!(got(&d, "ro.txt"), b"A\n");
        // …and `-l`/`-s` replace an existing destination the same way (force-link's
        // unlink-and-retry, copy.c's `create_hard_link`/`force_symlink`).
        write(&d, "used.txt", b"U\n");
        let o = r(&d, &["-l", "-f", "@a.txt", "@used.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(ino(&d, "used.txt"), ino(&d, "a.txt"));
        // The link made there *is* the source now, so asking again is the same-file case
        // (measured); a fresh name is needed to see `-s` replace one.
        let o = r(&d, &["-s", "-f", "@a.txt", "@used.txt"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert!(err(&o).contains("are the same file"), "{}", report(&o));
        let o = r(&d, &["-s", "-f", "@a.txt", "@used2.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(link_target(&d, "used2.txt"), abs(&d, "a.txt"));
    }

    /// `-p` on a symbolic link: the link's owner is set on the link, not through it
    /// (`preserve_link_owner`; `set_owner`/`chmod` through a link would change the target).
    #[test]
    fn p_on_a_link_keeps_the_link_a_link() {
        let d = dir("plinkowner");
        write(&d, "target.txt", b"T\n");
        std::os::unix::fs::symlink("target.txt", d.join("link")).expect("symlink");
        let o = r(&d, &["-pP", "@link", "@out"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(link_target(&d, "out"), "target.txt");
        assert_eq!(
            got(&d, "target.txt"),
            b"T\n",
            "the target was not written through"
        );
    }

    /// `-d` is `--no-dereference --link-directories`, not `-r`: a directory operand is
    /// still omitted.
    #[test]
    fn d_is_not_recursion() {
        let d = dir("justd");
        write(&d, "s/f", b"F\n");
        let o = r(&d, &["-vd", "@s", "@out"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: -r not specified; omitting directory '{}'\n",
                abs(&d, "s")
            )
        );
    }

    // ------------------------------------------------------------------ --parents, specials

    #[test]
    fn parents_rebuilds_the_source_path_under_the_target() {
        let d = dir("parents");
        write(&d, "s/d/g.txt", b"G\n");
        fs::create_dir(d.join("t")).expect("mkdir");
        let o = r(&d, &["--parents", "-v", "@s/d/g.txt", "@t"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        // The source is an absolute name, so `--parents` strips the leading `/` and rebuilds
        // the whole path under the target — and the directories it made are printed
        // **unquoted**, with the source text *including* its leading slash: `/tmp -> …/t/tmp`
        // for `cp --parents /tmp/x/y t`, measured. (The relative form, `s -> t/s`, is the
        // `cp-parents` case of `tests/golden/text.yaml`.)
        let src = abs(&d, "s/d/g.txt");
        let t = abs(&d, "t");
        let comps: Vec<&str> = src.split('/').filter(|c| !c.is_empty()).collect();
        let mut acc = String::new();
        let mut dirs: Vec<String> = Vec::new();
        for (i, c) in comps.iter().enumerate() {
            acc.push('/');
            acc.push_str(c);
            if i + 1 == comps.len() {
                continue; // the file itself is the copy, not a directory that was made
            }
            dirs.push(format!("{acc} -> {t}/{}", acc.trim_start_matches('/')));
        }
        let stripped = src.trim_start_matches('/');
        assert_eq!(got(&d, &format!("t/{stripped}")), b"G\n");
    }

    /// `restore_mode` (cp.c:527-553): what `--parents` made accessible to fill it gets the mode
    /// back that it had, without any option too. Measured: 500 ends as 500.
    #[test]
    fn parents_get_their_mode_back() {
        let d = dir("parentsmode");
        write(&d, "s/f", b"F\n");
        fs::set_permissions(d.join("s"), fs::Permissions::from_mode(0o500)).expect("chmod");
        fs::create_dir(d.join("t")).expect("mkdir");
        let o = r(&d, &["--parents", "@s/f", "@t"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        let under = format!("t/{}", abs(&d, "s").trim_start_matches('/'));
        assert_eq!(mode(&d, &under) & 0o7777, 0o500);
    }

    /// cp.c:753-757: a source whose directories could not be made is not copied.
    #[test]
    fn parents_that_cannot_be_made_end_the_operand() {
        let d = dir("parentsno");
        write(&d, "s/f", b"F\n");
        let first = abs(&d, "s").trim_start_matches('/').to_string();
        let first = first.split('/').next().expect("a name").to_string();
        write(&d, &format!("t/{first}"), b"in the way\n");
        let o = r(&d, &["--parents", "@s/f", "@t"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert!(err(&o).contains("exists but is not a directory"));
        assert_eq!(err(&o).trim_end().lines().count(), 1, "{}", report(&o));
    }

    /// The first name's destination is a link that was there: it is written through, and the
    /// second name is one more of the link (`-a`) or of the file behind it. Measured.
    #[test]
    fn a_second_name_of_a_file_written_through_a_link() {
        for (opt, same) in [("-a", "t/f"), ("--preserve=links", "o")] {
            let d = dir("throughlink");
            write(&d, "s/f", b"new\n");
            fs::hard_link(d.join("s/f"), d.join("s/g")).expect("link");
            write(&d, "o", b"old\n");
            write(&d, "t/g", b"old\n");
            std::os::unix::fs::symlink("../o", d.join("t/f")).expect("symlink");
            let o = r(&d, &[opt, "@s/f", "@s/g", "@t"]);
            assert_eq!(o.code, 0, "{opt} {}", report(&o));
            assert_eq!(got(&d, "o"), b"new\n");
            assert_eq!(got(&d, "t/g"), b"new\n");
            assert_eq!(ino(&d, "t/g"), ino(&d, same), "{opt}");
            assert_eq!(fs::read_dir(d.join("t")).expect("t").count(), 2);
        }
    }

    /// `-u` leaves the first name's newer destination, below a link that was there, and its
    /// second name becomes one of it.
    #[test]
    fn a_second_name_of_a_file_that_was_up_to_date() {
        let d = dir("uptodate");
        write(&d, "a/f", b"old\n");
        fs::create_dir(d.join("b")).expect("mkdir");
        fs::hard_link(d.join("a/f"), d.join("b/g")).expect("link");
        let below = |n: &str| format!("t/{}/{n}", abs(&d, "").trim_matches('/'));
        write(&d, "r/f", b"newer\n");
        fs::create_dir_all(d.join(below("b"))).expect("mkdir");
        std::os::unix::fs::symlink(d.join("r"), d.join(below("a"))).expect("symlink");
        let then = std::time::SystemTime::now() + std::time::Duration::from_secs(99);
        let r_f = fs::File::options().write(true).open(d.join("r/f"));
        r_f.and_then(|f| f.set_modified(then)).expect("touch");
        let o = r(&d, &["-au", "--parents", "@a/f", "@b/g", "@t"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(ino(&d, &below("b/g")), ino(&d, "r/f"));
    }

    /// force-link.c: the new link is made beside the old destination and renamed over it, so
    /// that one stays when it cannot be made.
    #[test]
    fn a_link_that_cannot_be_made_leaves_the_destination() {
        let d = dir("linkfails");
        write(&d, "f", b"new\n");
        write(&d, "t/f", b"old\n");
        let o = r(&d, &["-lf", "@f", "@t"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(ino(&d, "t/f"), ino(&d, "f"));
        assert_eq!(fs::read_dir(d.join("t")).expect("t").count(), 1);
        fs::remove_file(d.join("t/f")).expect("rm");
        write(&d, "t/f", b"old\n");
        fs::set_permissions(d.join("t"), fs::Permissions::from_mode(0o500)).expect("chmod");
        let o = r(&d, &["-lf", "@f", "@t"]);
        chmod_all(&d, 0o700);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(got(&d, "t/f"), b"old\n");
    }

    /// The target is entered, not listed: search and write permission are enough.
    #[test]
    fn a_target_directory_need_not_be_readable() {
        let d = dir("target300");
        write(&d, "f", b"F\n");
        write(&d, "s/g", b"G\n");
        fs::create_dir_all(d.join("t/s")).expect("mkdir");
        for t in ["t/s", "t"] {
            fs::set_permissions(d.join(t), fs::Permissions::from_mode(0o300)).expect("chmod");
        }
        let o = r(&d, &["-r", "@f", "@s", "@t"]);
        chmod_all(&d, 0o700);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(got(&d, "t/f"), b"F\n");
        assert_eq!(got(&d, "t/s/g"), b"G\n");
    }

    /// The kernel's 40 links in one name, counted by hand where no whole name is looked up (one
    /// for each directory: a link to a link counts once).
    #[test]
    fn a_long_chain_of_links_ends_after_forty() {
        let d = dir("chain");
        for i in 0..45 {
            fs::create_dir_all(d.join(format!("s/{i}"))).expect("mkdir");
            let to = format!("../{}", i + 1);
            std::os::unix::fs::symlink(to, d.join(format!("s/{i}/n"))).expect("symlink");
        }
        write(&d, "s/45/end", b"E\n");
        let o = r(&d, &["-rL", "@s/0", "@t"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert!(err(&o).contains("Too many levels of symbolic links"));
        assert!(exists(&d, &format!("t{}", "/n".repeat(40))));
        assert!(!exists(&d, &format!("t{}", "/n".repeat(41))));
    }

    /// The card's `op` includes `skip`: a pair that was considered and left alone makes no
    /// text at all, which is what the reference prints for it. (The structured half of the
    /// rule — the row with `op: "skip"` — is `cp-jsonl-skipped` in `tests/golden/`,
    /// because the in-process harness gets no `--emit`.)
    #[test]
    fn a_refused_pair_makes_no_text() {
        let d = dir("skiprow");
        write(&d, "a.txt", b"NEW\n");
        write(&d, "b.txt", b"OLD\n");
        for flags in [["-v", "-n"], ["-v", "--update=none"], ["-v", "-u"]] {
            let mut args: Vec<&str> = flags.to_vec();
            args.extend(["@a.txt", "@b.txt"]);
            let o = r(&d, &args);
            assert_eq!(o.code, 0, "{}: {}", flags.join(" "), report(&o));
            assert_eq!(
                o.stdout,
                b"",
                "{}: GNU prints nothing for a refused pair",
                flags.join(" ")
            );
        }
        assert_eq!(got(&d, "b.txt"), b"OLD\n");
    }

    /// A FIFO and a socket reached by `-r`: the reference recreates each as the same kind
    /// and reads nothing (copy.c:3110-3132); `AuthFs::mknod` (api-0.87, the answer to
    /// CONTRACT_REQUEST.md §1) is the same call. Under `-a` the mode tail then puts the
    /// source's mode on exactly, so the assertion does not depend on the umask.
    #[test]
    fn a_special_file_under_r_is_recreated_as_the_same_kind() {
        use gvnix_test::nix::sys::stat::{Mode, SFlag, mknod};
        use std::os::unix::fs::FileTypeExt;
        let d = dir("specials");
        let m = Mode::S_IRUSR | Mode::S_IWUSR | Mode::S_IRGRP | Mode::S_IROTH; // 0644
        fs::create_dir(d.join("s")).expect("mkdir s");
        for (n, flag) in [("fifo", SFlag::S_IFIFO), ("sock", SFlag::S_IFSOCK)] {
            mknod(d.join(format!("s/{n}")).as_path(), flag, m, 0)
                .unwrap_or_else(|e| panic!("mknod {n}: {e}"));
        }
        write(&d, "s/reg", b"R\n");
        let o = r(&d, &["-a", "-r", "@s", "@dst"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        let f = md(&d, "dst/fifo");
        assert!(f.file_type().is_fifo(), "not a FIFO: {f:?}");
        assert_eq!(f.permissions().mode() & 0o7777, 0o644, "mode");
        assert_eq!(f.len(), 0, "a FIFO is not read or written");
        let s = md(&d, "dst/sock");
        assert!(s.file_type().is_socket(), "not a socket: {s:?}");
        assert_eq!(s.permissions().mode() & 0o7777, 0o644, "mode");
        assert_eq!(got(&d, "dst/reg"), b"R\n", "the plain file beside them");
        // A FIFO with a special bit: `mknodat` is given the source's `st_mode` with only
        // the omitted permissions removed, and `-a`'s mode tail repeats it.
        fs::set_permissions(d.join("s/fifo"), fs::Permissions::from_mode(0o1755)).expect("chmod");
        fs::create_dir(d.join("dst2")).expect("mkdir dst2");
        let o = r(&d, &["-a", "-r", "@s/fifo", "@dst2/f"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(mode(&d, "dst2/f") & 0o7777, 0o1755, "the sticky bit");
        assert!(md(&d, "dst2/f").file_type().is_fifo());
    }

    /// A device node: the `mknodat` the reference makes is refused as an ordinary user, and
    /// what comes out is its own words and exit status — measured in the container, and
    /// recorded in CONTRACT_REQUEST.md §1: `cannot create special file 'null2': Operation not
    /// permitted`, rc 1. As root the call succeeds, which is the other ported case.
    #[test]
    fn a_device_node_under_r_gives_the_reference_mknod_failure() {
        if gvnix_test::nix::unistd::getuid().is_root() {
            println!("skipped: creating a device node as root succeeds");
            return;
        }
        let d = dir("devnull");
        fs::create_dir(d.join("td")).expect("mkdir td");
        let o = r(&d, &["-R", "/dev/null", "@td/null"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: cannot create special file '{}': Operation not permitted\n",
                abs(&d, "td/null")
            )
        );
        assert!(!d.join("td/null").exists(), "nothing was created");
    }

    /// Without `-r` the source is copied as a regular file whatever it is
    /// (`copy_as_regular`, copy.c:3102-3111), so `/dev/null` is read — and an empty
    /// destination is right, on both sides.
    #[test]
    fn a_device_without_r_is_read_as_a_regular_file() {
        let d = dir("devnull2");
        let o = r(&d, &["/dev/null", "@null2"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert!(md(&d, "null2").file_type().is_file());
        assert_eq!(md(&d, "null2").len(), 0);
    }

    #[test]
    fn copying_a_directory_into_itself_stops_and_says_so() {
        let d = dir("intoitself");
        write(&d, "s/f", b"F\n");
        let o = r(&d, &["-r", "@s", "@s/in"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert_eq!(
            err(&o),
            format!(
                "cp: cannot copy a directory, '{}', into itself, '{}'\n",
                abs(&d, "s"),
                abs(&d, "s/in")
            )
        );
        // Whether the destination already holds `f` when the error is reported depends
        // on the order the source directory's entries come back — the freshly created
        // `in` is listed where its inode lands, the same order dependence the reference
        // has (`savedir` reads the raw directory). The message and the exit status are
        // stable, so this pins those; the partial copy is left to the fs.
    }

    /// G9: the libFuzzer input CI reported as
    /// `timeout-dec8c66588ccb37daf1a2e40a6dcc9528843c84f`, Base64
    /// `Ji1SAAAA4gAALVIAAADiAHUAAAAAI3JSAAAkAHUAAAAA`, passed 5 s of the fuzz budget.
    /// The vector its target builds from those bytes is the one below: `&-R`, `\xe2`,
    /// `-R`, `\xe2`, `u`, `#rR`, `$`, `u` (the target drops the empty operands the NULs
    /// make and rewrites names that would leave the tree; `u` is the fixture's directory,
    /// absolute here because an in-process run takes its working directory from the
    /// process). On a fresh fixture it runs in milliseconds and makes only what GNU makes
    /// of the same arguments — `u/u` and the one file in it. What made it slow was the
    /// *shared* scratch: an empty operand read as the current directory (the core fixed
    /// that in api-0.63; the destination position is copy.c:2217-2218's `drelname`, see
    /// [`drelname`]), so each such input copied the tree it was walking into itself, and
    /// a later input paid for it. `fuzz/fuzz_targets/fuzz_args.rs` now rebuilds the
    /// fixture per input; this pins the other half — the vector itself does bounded work
    /// and creates nothing outside the two names.
    #[test]
    fn the_fuzz_input_that_timed_out_copies_only_what_gnu_does() {
        let d = dir("fuzz-timeout-input");
        // the fixture of `fuzz/fuzz_targets/fuzz_args.rs`, in brief
        for f in ["t/a.txt", "t/b.txt", "t/sub/c", "t/sub/deep/d", "u/uu.txt"] {
            write(&d, f, b"x");
        }
        let before = tree(&d);
        let args = ["&-R", "\u{e2}", "-R", "\u{e2}", "@u", "#rR", "$", "@u"];
        // the stopwatch runs with the run lock held: the bound below is about this copy, not
        // about how long this thread waited behind the runs of the other tests
        let _one_run_at_a_time = crate::TEST_RUNS.lock().unwrap_or_else(|e| e.into_inner());
        let t0 = std::time::Instant::now();
        let o = r_locked(&d, &args);
        let ms = t0.elapsed().as_millis();
        assert!(
            ms < 1000,
            "the vector took {ms} ms: a copy is growing inside itself"
        );
        assert_eq!(o.code, 1, "{}", report(&o));
        // Which of `u/u` and `u/u/uu.txt` the reference leaves behind depends on the order
        // the entries of `u` come back in (see `copying_a_directory_into_itself_stops_and_
        // says_so`), so what is pinned here is the bound, not the list: nothing outside the
        // target's own subtree, and no chain deeper than the one level GNU reaches.
        let made: Vec<String> = tree(&d)
            .into_iter()
            .filter(|n| !before.contains(n))
            .collect();
        for m in &made {
            assert!(
                m.starts_with("u/u"),
                "the run created {m} outside the target"
            );
            assert!(m.matches('/').count() <= 2, "the copy grew into {m}");
        }
    }

    /// G9, deep stage of review round 2: the libFuzzer input CI reported as
    /// `timeout-4eb3f85c02874397753d2379c4decc591c1578a7` at `18579106` — 33 bytes, the
    /// vector its target builds from them is the one below (`-Rlp`, `.1`, `u`, `+\u{2}`, `uu`,
    /// `.`, `t`, `t`; the names are absolute here because an in-process run takes its working
    /// directory from the process, and `@.` names the fixture itself, as `.` names the scratch
    /// there). The first three pairs name nothing; the last two turn the walk back on itself,
    /// and both sides answer with the two `into itself` lines below and exit 1 — that shape is
    /// the golden case `cp-R-dot-into-own-subdir`.
    ///
    /// The other half is why CI saw 5 s at all. On its own the vector runs in milliseconds and
    /// makes only what the fixture allows, and running it again over what the first left makes
    /// the same entries again — so the unit was slow because of the tree it *found*, and the
    /// only way one input finds a tree is the inputs before it. `fuzz/fuzz_targets/fuzz_args.rs`
    /// explains what two `-fork` workers sharing one scratch directory measures (a unit starts
    /// with up to 1 707 entries and takes 3 233 ms there, against 42 entries and 47 ms with one
    /// directory per worker) and names each worker its own. What this pins is the invariant
    /// such a reset needs: the vector, run twice over the same tree, stays inside the
    /// destination and does not grow it.
    #[test]
    fn the_second_fuzz_timeout_input_does_bounded_work() {
        let d = dir("fuzz-timeout-input-2");
        // the fixture of `fuzz/fuzz_targets/fuzz_args.rs`, in brief
        for f in ["t/a.txt", "t/b.txt", "t/sub/c", "t/sub/deep/d", "u/uu.txt"] {
            write(&d, f, b"x");
        }
        let args = ["-Rlp", "@.1", "@u", "+\u{2}", "@uu", "@.", "@t", "@t"];
        // Which entries the refused self-copies leave behind is the order the directory answers
        // in — the dependence `copying_a_directory_into_itself_stops_and_says_so` records. Over
        // 20 fresh fixtures and two runs each, the widest answer measured was 39 entries and 9
        // levels. What is pinned, then, is the bound and where the copy may reach, not the
        // list; and that the tree stays that small when a second run meets what the first left
        // — which is what makes rebuilding the scratch per input bound a unit.
        let _one_run_at_a_time = crate::TEST_RUNS.lock().unwrap_or_else(|e| e.into_inner());
        for run in 1..=2 {
            let before = tree(&d);
            let t0 = std::time::Instant::now();
            let o = r_locked(&d, &args);
            let ms = t0.elapsed().as_millis();
            assert!(ms < 1000, "run {run} of the vector took {ms} ms");
            assert_eq!(o.code, 1, "{}", report(&o));
            // the two self-copies, named as GNU names them; the `cannot stat` lines for the
            // names that are not there answer in the order the operands were given and are not
            // what this test is for
            for e in [
                format!(
                    "cp: cannot copy a directory, '{}', into itself, '{}'\n",
                    abs(&d, "."),
                    abs(&d, "t/.")
                ),
                format!(
                    "cp: cannot copy a directory, '{}', into itself, '{}'\n",
                    abs(&d, "t"),
                    abs(&d, "t/t")
                ),
            ] {
                assert!(err(&o).contains(e.as_str()), "run {run} said:\n{}", err(&o));
            }
            let after = tree(&d);
            for m in after.iter().filter(|n| !before.contains(n)) {
                assert!(
                    m.starts_with("t/"),
                    "run {run} created {m} outside the destination"
                );
                assert!(m.matches('/').count() < 20, "run {run} grew into {m}");
            }
            assert!(
                after.len() < 500,
                "run {run} left {} entries: the copy is growing inside itself",
                after.len()
            );
        }
    }

    /// docs/etc/cve1.md CVE-2026-35357: uutils `cp` created the destination wide (the
    /// default creation mode) and tightened it afterwards, so a copy of a `0600` source
    /// was readable — and writable — in between. The outcome: the new destination carries
    /// no bit the `0600` source does not have. The wide-then-tighten *window* is a race
    /// and needs the syscall harness (docs/etc/cve1.md step 2); what a user can see is
    /// the mode the file lands with, and that is what this pins. The comparison against
    /// the same run's wide copy keeps the umask an assumption of
    /// `a_new_file_gets_the_source_mode_less_the_umask`.
    #[test]
    fn cve_2026_35357_a_new_destination_of_a_0600_source_is_never_wider() {
        let d = dir("cve-35357");
        write(&d, "wide.txt", b"W\n");
        write(&d, "narrow.txt", b"N\n");
        fs::set_permissions(d.join("wide.txt"), fs::Permissions::from_mode(0o0777)).expect("chmod");
        fs::set_permissions(d.join("narrow.txt"), fs::Permissions::from_mode(0o0600))
            .expect("chmod");
        fs::create_dir(d.join("dst")).expect("mkdir");
        let o = r(&d, &["-t", "@dst", "@wide.txt", "@narrow.txt"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        let wide = mode(&d, "dst/wide.txt") & 0o7777;
        let narrow = mode(&d, "dst/narrow.txt") & 0o7777;
        assert_eq!(
            narrow,
            wide & 0o0600,
            "not the source's bits less the umask"
        );
        assert_eq!(
            narrow & !0o0600 & 0o7777,
            0,
            "wider than the 0600 source: {:04o}",
            narrow
        );
    }

    /// docs/etc/cve1.md CVE-2026-35358: uutils `cp -R` read the FIFOs it met in the tree,
    /// and a FIFO with no writer blocked the copy forever. The reference recreates the
    /// FIFO without opening it (the `mknodat` of CONTRACT_REQUEST.md §1); here the copy
    /// is under a stopwatch — a read would hang the run, which is the bug's shape — and
    /// the destination holds a FIFO of the same kind beside the tree's plain file.
    #[test]
    fn cve_2026_35358_a_fifo_in_a_copied_tree_is_recreated_and_not_read() {
        use gvnix_test::nix::sys::stat::{Mode, SFlag, mknod};
        use std::os::unix::fs::FileTypeExt;
        let d = dir("cve-35358");
        write(&d, "s/top.txt", b"T\n");
        fs::create_dir(d.join("s/sub")).expect("mkdir s/sub");
        mknod(
            d.join("s/sub/pipe").as_path(),
            SFlag::S_IFIFO,
            Mode::S_IRUSR | Mode::S_IWUSR,
            0,
        )
        .unwrap_or_else(|e| panic!("mknod fifo: {e}"));
        // The stopwatch runs with the run lock held, as the fuzz-bound tests do: the
        // bound is about this copy, not about waiting behind the other tests' runs.
        let _one_run_at_a_time = crate::TEST_RUNS.lock().unwrap_or_else(|e| e.into_inner());
        let t0 = std::time::Instant::now();
        let o = r_locked(&d, &["-R", "@s", "@dst"]);
        let ms = t0.elapsed().as_millis();
        assert!(ms < 5000, "the copy took {ms} ms: it read the FIFO");
        assert_eq!(o.code, 0, "{}", report(&o));
        let f = md(&d, "dst/sub/pipe");
        assert!(f.file_type().is_fifo(), "not a FIFO: {f:?}");
        assert_eq!(f.len(), 0, "a FIFO is not read or written");
        assert_eq!(got(&d, "dst/top.txt"), b"T\n", "the plain file beside it");
    }

    /// Hard-linked sources, of which `-u` finds some already there: the next that is up to date
    /// is linked to the first of them, though another copy was made in between.
    #[test]
    fn update_links_to_the_first_copy_and_not_the_last() {
        for opts in ["-u", "-ru"] {
            let d = dir("u-links");
            write(&d, "s/a", b"A\n");
            for n in ["b", "c"] {
                fs::hard_link(d.join("s/a"), d.join("s").join(n)).expect("hard link");
            }
            let o = r(&d, &["-r", "@s", "@t"]);
            assert_eq!(o.code, 0, "{}", report(&o));
            fs::remove_file(d.join("t/b")).expect("rm");
            let o = r(&d, &[opts, "@s/a", "@s/b", "@s/c", "@t"]);
            assert_eq!(o.code, 0, "{}", report(&o));
            assert_eq!(got(&d, "t/b"), b"A\n");
            assert_eq!(ino(&d, "t/a"), ino(&d, "t/c"));
        }
    }

    /// A file recorded under a name it could not be given is not taken for copied when that
    /// name comes again: here `t/s/c` is the directory's, so the link fails and says so.
    #[test]
    fn a_link_to_a_copy_that_is_gone_is_an_error() {
        let d = dir("link-gone");
        write(&d, "s/f", b"A\n");
        fs::create_dir(d.join("t")).expect("mkdir");
        let args = ["-RL", "--preserve=links", "--remove-destination"];
        let o = r(&d, &[&args[..], &["@s/.", "@s/f", "@t"]].concat());
        assert_eq!(o.code, 1, "{}", report(&o));
        assert!(
            err(&o).contains("cannot create hard link"),
            "{}",
            report(&o)
        );
    }

    /// `-u` does not undo `--update=none`.
    #[test]
    fn update_none_wins_over_a_later_u() {
        let d = dir("none-u");
        write(&d, "s", b"new\n");
        write(&d, "d", b"old\n");
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let f = fs::File::options().write(true).open(d.join("d"));
        f.and_then(|f| f.set_modified(old)).expect("touch");
        for args in [["--update=none", "-u"], ["-u", "--update=none"]] {
            let o = r(&d, &[args[0], args[1], "@s", "@d"]);
            assert_eq!(o.code, 0, "{}", report(&o));
            assert_eq!(got(&d, "d"), b"old\n", "{args:?}");
        }
    }

    /// The target is a link to the source: the copy stops before it fills itself.
    #[test]
    fn a_directory_is_not_copied_into_itself_through_a_link() {
        let d = dir("self-link");
        write(&d, "s/a", b"A\n");
        std::os::unix::fs::symlink("s", d.join("t")).expect("symlink");
        for opts in ["-r", "-rL"] {
            let o = r(&d, &[opts, "@s", "@t"]);
            assert_eq!(o.code, 1, "{}", report(&o));
            let m = format!(
                "cp: cannot copy a directory, '{}', into itself, '{}'\n",
                abs(&d, "s"),
                abs(&d, "t/s")
            );
            assert_eq!(err(&o), m);
            assert!(!d.join("s/s/s/s").exists());
            remove_tree(&d.join("s/s")).expect("rm");
        }
    }

    /// A failed second copy of a directory does not make the first one forgotten.
    #[test]
    fn a_refused_copy_keeps_the_record_of_the_first() {
        let d = dir("record-kept");
        write(&d, "s/d/a", b"A\n");
        fs::hard_link(d.join("s/d/a"), d.join("s/d/b")).expect("hard link");
        fs::create_dir(d.join("t")).expect("mkdir");
        let o = r(&d, &["-a", "@s/d", "@s", "@s/d", "@t"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        let m = format!(
            "cp: will not create hard link '{}' to directory '{}'\n\
             cp: warning: source directory '{}' specified more than once\n",
            abs(&d, "t/s/d"),
            abs(&d, "t/d"),
            abs(&d, "s/d")
        );
        assert_eq!(err(&o), m);
    }

    /// With `-R` a FIFO takes the place of a link, whether that leads anywhere or not.
    #[test]
    fn a_fifo_replaces_a_link() {
        use gvnix_test::nix::sys::stat::{Mode, SFlag, mknod};
        use std::os::unix::fs::FileTypeExt;
        let d = dir("fifo-link");
        fs::create_dir(d.join("t")).expect("mkdir");
        let mode = Mode::S_IRUSR | Mode::S_IWUSR;
        mknod(d.join("p").as_path(), SFlag::S_IFIFO, mode, 0).expect("mknod");
        std::os::unix::fs::symlink("nope", d.join("t/p")).expect("symlink");
        let o = r(&d, &["-R", "@p", "@t"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert!(md(&d, "t/p").file_type().is_fifo());
    }

    /// A link to the source, at the destination: the same words as for a file.
    #[test]
    fn a_link_to_the_source_directory_is_the_same_file() {
        let d = dir("same-dir");
        write(&d, "s/a", b"A\n");
        std::os::unix::fs::symlink("s", d.join("l")).expect("symlink");
        let o = r(&d, &["-rT", "-P", "@s", "@l"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert!(err(&o).contains("are the same file"), "{}", report(&o));
        // and linking a file to the link that leads to it leaves it as it is
        std::os::unix::fs::symlink("s/a", d.join("m")).expect("symlink");
        let o = r(&d, &["-dl", "@m", "@s/a"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(got(&d, "s/a"), b"A\n");
    }

    /// `--parents` with `.` and `..` in the source: the files land where the path leads.
    #[test]
    fn parents_with_dots_in_the_source() {
        let d = dir("parents-dots");
        write(&d, "a/f", b"A\n");
        write(&d, "b/g", b"B\n");
        fs::create_dir(d.join("a/x")).expect("mkdir");
        fs::create_dir(d.join("t")).expect("mkdir");
        let top = abs(&d, "t") + &abs(&d, "");
        let top = Path::new(&top);
        for (src, made) in [
            ("@a/x/../../b/./g", "b/g"),
            ("@a/x/..", "a/f"),
            ("@b/.", "b/g"),
        ] {
            let o = r(&d, &["-R", "--parents", src, "@t"]);
            assert_eq!(o.code, 0, "{}", report(&o));
            assert!(top.join(made).is_file(), "{src}");
        }
    }

    /// `.` in one operand changes nothing for the next: `t/a` is a link, and `a/..` is where
    /// that leads, not the target.
    #[test]
    fn parents_through_a_link_and_back() {
        let d = dir("parents-link");
        write(&d, "a/f", b"A\n");
        write(&d, "b/g", b"NEW\n");
        let top = abs(&d, "t") + &abs(&d, "");
        let top = Path::new(&top);
        for made in ["b", "real/in", "real/b"] {
            fs::create_dir_all(top.join(made)).expect("mkdir");
        }
        fs::write(top.join("b/g"), b"KEEP\n").expect("write");
        std::os::unix::fs::symlink("real/in", top.join("a")).expect("symlink");
        let o = r(&d, &["--parents", "@a/./f", "@a/../b/g", "@t"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert_eq!(fs::read(top.join("b/g")).expect("read"), b"KEEP\n");
        assert_eq!(fs::read(top.join("real/b/g")).expect("read"), b"NEW\n");
    }

    /// `d/.` twice with `--parents` is the same directory twice.
    #[test]
    fn parents_with_a_dot_twice_is_a_warning() {
        let d = dir("parents-dot-twice");
        write(&d, "s/f", b"A\n");
        fs::create_dir_all(abs(&d, "t") + &abs(&d, "s")).expect("mkdir");
        let o = r(&d, &["-r", "--parents", "@s/.", "@s/.", "@t"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        assert!(
            err(&o).contains("specified more than once"),
            "{}",
            report(&o)
        );
    }

    /// `a/b/..` is `a`, and `a`'s own mode is the one that counts.
    #[test]
    fn parents_gives_a_directory_its_own_mode_last() {
        let d = dir("parents-mode");
        write(&d, "s/f", b"A\n");
        fs::create_dir_all(d.join("real/in")).expect("mkdir");
        fs::create_dir(d.join("t")).expect("mkdir");
        std::os::unix::fs::symlink("../real/in", d.join("s/l")).expect("symlink");
        fs::write(d.join("real/f"), b"R\n").expect("write");
        for (n, m) in [("s", 0o700), ("real", 0o755)] {
            fs::set_permissions(d.join(n), fs::Permissions::from_mode(m)).expect("chmod");
        }
        let o = r(&d, &["-p", "--parents", "@s/l/../f", "@t"]);
        assert_eq!(o.code, 0, "{}", report(&o));
        let made = abs(&d, "t") + &abs(&d, "s");
        let mode = fs::metadata(made).expect("stat").mode() & 0o777;
        assert_eq!(mode, 0o700, "{mode:o}");
    }

    /// The target is a link to the source's directory: a link that cannot be made is an error.
    #[test]
    fn a_hard_link_onto_itself_through_the_target_is_reported() {
        let d = dir("link-onto-itself");
        write(&d, "o", b"O\n");
        write(&d, "t2/f", b"F\n");
        fs::hard_link(d.join("t2/f"), d.join("t2/g")).expect("hard link");
        fs::create_dir(d.join("s")).expect("mkdir");
        std::os::unix::fs::symlink("../o", d.join("s/f")).expect("symlink");
        std::os::unix::fs::symlink("s", d.join("t")).expect("symlink");
        let o = r(&d, &["-l", "--remove-destination", "@s/f", "@t"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert!(
            err(&o).contains("cannot create hard link"),
            "{}",
            report(&o)
        );
        // a link to another name of the destination: refused, as GNU does
        std::os::unix::fs::symlink("../t2/g", d.join("s/f")).expect("symlink");
        let o = r(&d, &["--remove-destination", "@s/f", "@t2"]);
        assert_eq!(o.code, 1, "{}", report(&o));
        assert!(err(&o).contains("are the same file"), "{}", report(&o));
    }
}
