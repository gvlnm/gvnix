//! The walk (§2): the rows, in the order plocate's `scan()` adds them to its database
//! (`plocate-1.1.19/updatedb.cpp:532-770`), on the core's shared walker (04 §4, 08 §5.1).
//!
//! The order is what §2 makes the whole point of. For each directory: its entries as the file
//! system lists them, reported to the output in that order, because plocate prints `-v` from
//! inside its read loop, before the sort that only the file ever sees (`updatedb.cpp:654-655`
//! against `:656`; NOTES.md 9 keeps the two orders apart); then the same entries sorted by name,
//! every one of them stored in one pass (`:757-760`); and only then the subdirectories,
//! descended in that same name order (`:762-772`) — so the neighbours in the file are the
//! neighbours in the tree, which is what makes the byte-level compare of §6 cheap and what
//! `locate`'s output order comes from. `WalkOpts::wants_rows` (§9.1's fast path) decides whether
//! the first order is read out at all; the file's order never depends on it.
//!
//! Everything below the root is the walker's: it opens each directory from its parent's handle,
//! lists it, and descends. `open_children_first` is plocate's shape — every subdirectory of a
//! directory open before the first of them is entered — which is also what makes a directory of
//! more subdirectories than the process may open answer `EMFILE` here as it does for plocate
//! (NOTES.md 14). The applet opens one directory by path, the root, before the walk starts,
//! because that open's failure is the run's `perror(".")` and exit 1 (`run`), which a walk that
//! had already begun could not tell apart from a child's.
//!
//! The walk itself says nothing else, with one exception: a child directory that cannot be
//! opened keeps its row and loses its subtree in silence — §2's "walk as the invoking user",
//! `updatedb.cpp:701-714` — and an entry whose `lstat` failed keeps its row with null stat
//! fields; but an open that answers `EMFILE`/`ENFILE` is plocate's own refusal, its two lines,
//! its exit status, and its absent database (`refuse`).
//!
//! What a run holds is one directory's listing plus the handles of the path being descended. The
//! rows are built, reported, stored and dropped one at a time inside the callbacks, never
//! collected: a `Vec` of every entry of one directory, with a `FileMeta` and a full path each, is
//! what a directory of a million files is measured by (NOTES.md 15).

use std::path::{Path, PathBuf};

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::walk::{
    Control as Step, Entry as Node, Follow, Visitor, WalkError, WalkOpts as SharedOpts, by_name,
};

use crate::platform::SEP;
use crate::prune::Pruner;

/// Linux's `EMFILE` and `ENFILE`, named as `cp` and `mv` name their errnos. plocate's
/// `exit_on_error` (`util.h`) is the only thing in `updatedb` that looks at either.
const EMFILE: i32 = 24;
const ENFILE: i32 = 23;

/// One path of the tree: §2's row, before it becomes `Value`s.
pub struct Entry {
    /// The full path, built as plocate builds what it stores and compares with the prune lists
    /// (`path_plus_slash`, `updatedb.cpp:572`): `-U /` gives `/etc`. Only `-v` prints `//etc`
    /// for it (`:655`, `text.rs`).
    pub path: Vec<u8>,
    pub name: Vec<u8>,
    /// plocate's `path_depth()`: the number of slashes in the path.
    pub depth: u64,
    /// `d_type`, or what the fallback `stat` said.
    pub kind: Option<FileKind>,
    /// What `lstat` said. `None` when it failed: §2 keeps the row, with the stat fields
    /// null.
    pub meta: Option<FileMeta>,
    /// Where a symbolic link points, as `readlinkat` said.
    pub target: Option<Vec<u8>>,
}

/// What the walk found. Directories it could not open, and directories a prune passed over, are
/// left out in silence (§2: no message, no descent, and no account either) — with the one
/// exception of [`Walked::failed`].
///
/// The walk keeps no rows: each one is built, handed to the output or to `store`, and dropped
/// inside the callback that made it.
pub struct Walked {
    /// Whether the consumer of the rows stopped the walk before it ended; the run then writes
    /// no database at all.
    pub stopped: bool,
    /// The first `store` failure, which is the run's failure: the walk ends where it stands
    /// and no database is left behind.
    pub store_err: Option<String>,
    /// A directory open answered `EMFILE` or `ENFILE`, which is plocate's refusal: the two lines
    /// it prints are already on `:err` (`refuse`, NOTES.md 14), the run's status is 1, and no
    /// database is written.
    pub failed: bool,
}

/// What a walk is asked to do besides list the tree.
pub struct WalkOpts {
    /// Whether anyone reads the rows at all (§9.1: with `text::Quiet` rendering nothing, a
    /// consumer that renders our own text needs no rows, and none are built).
    pub wants_rows: bool,
    /// Entries to leave out of the walk entirely, as (the directory the run's own database is
    /// being staged in, the prefix of that staging file's name) — `db::staged`. plocate's
    /// builder file is `O_TMPFILE` (`database-builder.cpp:482-497`) and so has no directory
    /// entry for `readdir` to meet; gvnix's writer makes a real name next to its target, and a
    /// run whose `-o` lies inside the tree it indexes must not index, print, or store its own
    /// in-flight file (`run`, NOTES.md 12).
    pub skip_in: Option<(Vec<u8>, Vec<u8>)>,
}

/// plocate's `path_plus_slash + e.name` (`updatedb.cpp:572`): no second slash after the root
/// `/`, nor on Windows after `C:\`.
pub fn joined(path: &[u8], name: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(path.len() + 1 + name.len());
    out.extend_from_slice(path);
    if out.last() != Some(&SEP) {
        out.push(SEP);
    }
    out.extend_from_slice(name);
    out
}

/// plocate's `path_depth()`.
pub fn depth_of(path: &[u8]) -> u64 {
    path.iter().filter(|&&c| c == SEP).count() as u64
}

fn path_of(bytes: &[u8]) -> PathBuf {
    PathBuf::from(crate::platform::os_from_bytes(bytes))
}

/// Walk `root` (the bytes `realpath` left, so the concatenation above is right) and return the
/// rows in plocate's order. The root itself is not one of them: `scan()` stores the entries of
/// the directories it lists, never the directory it was called for, and `Visitor::listed` hands
/// over children only.
pub fn walk(
    ctx: &RunCtx,
    io: &mut StageIo,
    root: &[u8],
    prune: &Pruner,
    opts: &WalkOpts,
    store: &mut dyn FnMut(&Entry) -> Result<(), String>,
) -> Result<Walked, RunError> {
    // The root's own open, and the one place §4 lets this applet name a path: `main`'s
    // `opendir_noatime` of the root (`updatedb.cpp:822-826`), whose failure is the run's
    // `perror(".")` with `exit(1)` (`run`). It is also where the root's device comes from, which
    // is what plocate compares a child's device against before it asks a filesystem type
    // (`updatedb.cpp:730-745`).
    let top = ctx.fs().open_dir(&path_of(root), false)?;
    let root_dev = top.metadata().ok().and_then(|m| m.dev).unwrap_or(u64::MAX);
    // The walker opens the root again for itself, and every open below it is by handle from
    // there on; this handle was only ever the question above.
    drop(top);
    let mut v = Walk {
        ctx,
        io,
        prune,
        opts,
        store,
        root: root.to_vec(),
        root_dev,
        // The directories open at this moment, outermost first: what `scan()` passed as
        // arguments, and the only paths this file builds.
        frames: Vec::new(),
        stopped: false,
        store_err: None,
        failed: false,
    };
    ctx.walk(
        &path_of(root),
        SharedOpts {
            follow: Follow::Never,
            // plocate's order, and plocate's descriptor pressure (NOTES.md 14).
            open_children_first: true,
            ..Default::default()
        },
        &mut v,
    );
    Ok(Walked {
        stopped: v.stopped,
        store_err: v.store_err,
        failed: v.failed,
    })
}

/// One directory of the walk: the path plocate would have scanned it under, and the device its
/// children are compared with. The walker keeps the handles; this keeps `scan()`'s arguments.
struct Frame {
    path: Vec<u8>,
    dev: u64,
}

struct Walk<'a> {
    ctx: &'a RunCtx,
    io: &'a mut StageIo,
    prune: &'a Pruner,
    opts: &'a WalkOpts,
    /// The database: each row as the walk finishes with it. plocate's `DatabaseBuilder::add`.
    store: &'a mut dyn FnMut(&Entry) -> Result<(), String>,
    /// The bytes `realpath` left: plocate's `-U` value, and the prefix of every row.
    root: Vec<u8>,
    root_dev: u64,
    frames: Vec<Frame>,
    /// The consumer of the rows stopped mid-walk (`| head -n 1`): the run then ends where it
    /// stands, and writes no file (`run`).
    stopped: bool,
    store_err: Option<String>,
    /// A directory open answered `EMFILE`/`ENFILE`, said already (`refuse`).
    failed: bool,
}

impl Walk<'_> {
    /// Whether the walk has been told to end. `Visitor::listed` answers with nothing, so every
    /// callback that can answer checks this, and `listed` empties the listing it is handed.
    fn done(&self) -> bool {
        self.stopped || self.store_err.is_some() || self.failed
    }

    /// §2's row for one entry of the listing, or `None` for an entry to leave out of the walk
    /// entirely. `dir` is the directory's own handle, so the `lstat` and the link read are both
    /// `*_at` calls beside the entry, never a path (`updatedb.cpp:637-649`).
    fn row(&self, dir: &DirHandle, dirpath: &[u8], depth: u64, e: &DirEntry) -> Option<Entry> {
        let name = e.name.as_encoded_bytes();
        if let Some((d, prefix)) = &self.opts.skip_in
            && dirpath == d.as_slice()
            && name.starts_with(prefix.as_slice())
        {
            // Not a row, not a line of `-v`, not a stored path, not a directory to enter: this
            // is the database this very run is writing.
            return None;
        }
        let meta = dir.metadata_at(&crate::platform::os_ref(name), false).ok();
        // `d_type` when the listing gave one; the `lstat` when it did not.
        let kind = e.kind.or_else(|| meta.as_ref().map(|m| m.kind));
        let target = if kind == Some(FileKind::Symlink) {
            dir.read_link_at(&crate::platform::os_ref(name))
                .ok()
                .map(|t| t.as_encoded_bytes().to_vec())
        } else {
            None
        };
        Some(Entry {
            path: joined(dirpath, name),
            name: name.to_vec(),
            depth,
            kind,
            meta,
            target,
        })
    }

    /// plocate's `exit_on_error` of a directory open (`util.h`): `perror` of the path whose open
    /// failed — that path alone, with no program name in front of it — then the hint naming the
    /// doubled soft limit, then `exit(EXIT_FAILURE)`.
    fn refuse(&mut self, path: &[u8], err: &std::io::Error) {
        let mut out: Vec<u8> = Vec::with_capacity(path.len() + 96);
        out.extend_from_slice(path);
        out.extend_from_slice(b": ");
        out.extend_from_slice(error_text(err).as_bytes());
        out.push(b'\n');
        if let Some(n) = soft_fd_limit(self.ctx) {
            hint(&mut out, n);
        }
        self.io.err().bytes(&out);
        self.failed = true;
    }
}

/// plocate's second line, backtick left open exactly as `updatedb.cpp:709` prints it. `n` is the
/// soft limit as the process found it, and the number suggested is twice it.
fn hint(out: &mut Vec<u8>, n: u64) {
    out.extend_from_slice(
        format!(
            "Hint: Try `ulimit -n {} or similar (current limit is {n}).\n",
            n * 2
        )
        .as_bytes(),
    );
}

/// The process's soft `RLIMIT_NOFILE`, for the hint. A number only where `/proc/self/limits`
/// holds one: an infinite limit reads `unlimited` there, and plocate's infinity branch prints a
/// hint no harness run reaches (NOTES.md 14). `sort`'s `fd_room` reads the same file for the
/// same reason; applets have no `getrlimit` of their own.
fn soft_fd_limit(ctx: &RunCtx) -> Option<u64> {
    use std::io::Read;
    let mut s = String::new();
    let mut h = ctx.fs().open_read(Path::new("/proc/self/limits")).ok()?;
    h.read_to_string(&mut s).ok()?;
    s.lines()
        .find(|l| l.starts_with("Max open files"))?
        .split_whitespace()
        .nth(3)?
        .parse::<u64>()
        .ok()
}

impl Visitor for Walk<'_> {
    /// Nothing of the applet's goes in the walker's per-directory state: `frames` is the stack
    /// `scan()`'s arguments were, and the walker promises `leave` for a skipped or unopenable
    /// directory too, which is where it is popped.
    type Dir = ();

    /// `scan()`'s opening lines, before the listing: the path list and the bind mounts pass a
    /// whole subtree over, and so does a filesystem type — which plocate only ever asks about a
    /// directory on a different device from its parent, and whose answer it gets from the open it
    /// has already done. Here the device comes from the entry's `lstat`, so a pruned directory is
    /// not opened at all.
    fn enter(&mut self, e: &Node<'_>, _dir: &mut Self::Dir) -> Step {
        if self.done() {
            return Step::Stop;
        }
        let path = match self.frames.last() {
            None => self.root.clone(),
            Some(f) => joined(&f.path, e.name().as_encoded_bytes()),
        };
        let dev = if e.depth() == 0 {
            self.root_dev
        } else {
            e.lstat().ok().and_then(|m| m.dev).unwrap_or(u64::MAX)
        };
        let parent_dev = self.frames.last().map(|f| f.dev).unwrap_or(u64::MAX);
        self.frames.push(Frame { path, dev });
        let here = self.frames.last().map(|f| f.path.as_slice()).unwrap_or(&[]);
        if self.prune.path(here) || self.prune.bind_mount(here) {
            // `updatedb.cpp:536-551`: the subtree is passed over, the directory's own entry
            // already stored by its parent.
            return Step::SkipChildren;
        }
        if e.depth() > 0 && dev != parent_dev && self.prune.filesystem(here) {
            // `updatedb.cpp:730-745`, which asks the same question one callback later, at the
            // open, from the `fstat` of the handle it has just got.
            return Step::SkipChildren;
        }
        Step::Continue
    }

    /// The directory's listing, in the file system's order: `-v`'s lines from the front, the
    /// file's rows from the sorted copy, and out of `children` everything the walk is not to
    /// open — a child removed here is never opened, never entered.
    fn listed(&mut self, dir: &Node<'_>, children: &mut Vec<DirEntry>, _state: &mut Self::Dir) {
        if self.done() {
            children.clear();
            return;
        }
        let Some(here) = self.frames.last().map(|f| f.path.clone()) else {
            children.clear();
            return;
        };
        // the slashes of an entry's own path (`-U /`: 1, though `/` itself has one)
        let depth = depth_of(&joined(&here, b""));
        // The handle is open here by the walker's promise; a directory that failed to open never
        // reaches `listed` at all, and its rows would have been its parent's business.
        let Some(handle) = dir.handle() else {
            children.clear();
            return;
        };
        // The report first, in `readdir`'s own order: plocate prints from inside its read loop
        // (`updatedb.cpp:654-655`), before the sort at `:656` that only the file ever sees, and
        // this stream is the only text this applet has. `text::Verbose` puts a line on it per
        // row.
        if self.opts.wants_rows {
            for c in children.iter() {
                let Some(r) = self.row(handle, &here, depth, c) else {
                    continue;
                };
                if self.io.out().emit_values(crate::db::values(&r)) == Flow::Stop {
                    self.stopped = true;
                    children.clear();
                    return;
                }
            }
        }
        // The file's order is a different matter, and plocate's is: every entry of the directory
        // sorted by name added in one pass (`updatedb.cpp:757-760`), and only then the
        // subdirectories descended in that same order (`:762-772`). Comparing the names directly,
        // rather than by a cloned key, is the difference between one allocation per directory and
        // one per entry; and each row is built, stored and dropped on its own, so nothing here
        // holds the `FileMeta` of an entry it has not stored yet, and what the listing costs is
        // its names (NOTES.md 15).
        by_name(children);
        let mut descend: Vec<DirEntry> = Vec::new();
        for c in children.iter() {
            let Some(r) = self.row(handle, &here, depth, c) else {
                continue;
            };
            // Which children to open and go into, decided before the entries are put in the file,
            // as plocate decides it (`updatedb.cpp:683-748`): a name prune is a directory's
            // affair and a directory's only (`:684-698`). The path, bind and filesystem prunes
            // were answered in `enter`, where the walker decides what to open at all.
            if r.kind == Some(FileKind::Dir) && !self.prune.name(&r.name) {
                descend.push(c.clone());
            }
            if let Err(m) = (self.store)(&r) {
                self.store_err = Some(m);
                children.clear();
                return;
            }
        }
        *children = descend;
    }

    /// Every row of a listing was reported by `listed`; a link, and a directory the walk does not
    /// enter, is no more than that. What is left here is to notice a stop, which `listed` cannot
    /// answer with.
    fn file(&mut self, _e: &Node<'_>, _parent: &mut Self::Dir) -> Step {
        if self.done() {
            Step::Stop
        } else {
            Step::Continue
        }
    }

    fn leave(&mut self, _e: &Node<'_>, _dir: Self::Dir, _parent: &mut Self::Dir) -> Step {
        self.frames.pop();
        if self.done() {
            Step::Stop
        } else {
            Step::Continue
        }
    }

    fn error(&mut self, err: WalkError<'_, '_>, _state: &mut Self::Dir) -> Step {
        let WalkError::Open { entry, err } = err else {
            // A listing that ended early, an entry that vanished between the listing and the
            // `lstat`, a directory replaced under the walk, a link loop: 0.1.0's answers, which
            // §2 and the locatediff rows pin, are to keep what was read and say nothing.
            return Step::Continue;
        };
        if entry.depth() == 0 {
            // The root, which `walk` opened by path first and refused there if it could; reached
            // only if the root went unreadable or away in between. plocate's answer to that one is
            // `perror(".")` and no hint at all (`updatedb.cpp:822-826`).
            self.io
                .err()
                .bytes(format!(".: {}\n", error_text(&err)).as_bytes());
            self.failed = true;
            return Step::Stop;
        }
        if matches!(err.raw_os_error(), Some(EMFILE) | Some(ENFILE)) {
            // The path plocate would have perrored: the directory whose open failed, as this walk
            // built it and as its row holds it. The frame is the child's own: `enter` pushed it
            // before the open, and `leave` will pop it.
            let path = self
                .frames
                .last()
                .map(|f| f.path.clone())
                .unwrap_or_default();
            self.refuse(&path, &err);
            return Step::Stop;
        }
        // Every other answer is 0.1.0's silence: the entry keeps its row, the subtree is dropped,
        // and the run carries on (`updatedb.cpp:701-714`).
        Step::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_concatenated_the_way_plocate_does() {
        let sep = |s: &str| {
            s.replace('/', std::str::from_utf8(&[SEP]).unwrap())
                .into_bytes()
        };
        assert_eq!(joined(&sep("/work/t"), b"a"), sep("/work/t/a"));
        // stored without a second slash (`updatedb.cpp:572`); `-v` prints one (`text.rs`)
        assert_eq!(joined(&sep("/"), b"etc"), sep("/etc"));
        assert_eq!(depth_of(&sep("/work/t/a")), 3);
        assert_eq!(depth_of(&sep("/etc")), 1);
    }

    /// plocate's hint, byte for byte, backtick left open as `updatedb.cpp:709` prints it and the
    /// number doubled (NOTES.md 14, measured against the pinned image).
    #[test]
    fn the_hint_names_the_doubled_soft_limit() {
        let mut v = Vec::new();
        hint(&mut v, 32);
        assert_eq!(
            String::from_utf8(v).unwrap(),
            "Hint: Try `ulimit -n 64 or similar (current limit is 32).\n"
        );
    }
}
