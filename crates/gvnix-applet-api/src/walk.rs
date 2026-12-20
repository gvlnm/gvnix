//! The shared directory walker (api-0.108; owner 2026-12-01, docs/ideas/walker.md).
//!
//! `fs.walk(root, &opts, &mut visitor)` walks `root` (opened by its path, as typed) and
//! everything below it through directory handles: every open below the root is relative to
//! its parent's handle, nothing is reopened by path, and each opened directory must be the
//! one that was stat'ed before the open (else [`WalkError::Changed`]), and no directory is
//! entered while it is its own ancestor (else [`WalkError::Cycle`]). One handle per level
//! (the [`crate::dirfd`] cache caps them), an explicit stack (a deep tree cannot overflow
//! the thread's stack), and memory O(depth) plus one directory's listing per level.
//!
//! The applet supplies a [`Visitor`]: `enter` before a directory's children, `listed` with
//! the listing (sort, filter, emit a batch), `file` for every non-directory, `leave` after
//! the children with the parent still open, and `error` for everything that went wrong,
//! worded by the applet. `Visitor::Dir` is per-directory state that flows from a directory
//! to its parent in `leave` (du's sums, rm's "a child failed", chown's "not opened").

use std::cell::OnceCell;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::fs::{AuthFs, DirEntry, DirHandle, FileKind, FileMeta};

/// Which symbolic links the walk follows (`fts`'s physical, comfollow and logical).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Follow {
    /// `-P`: none; a link is an entry like any other.
    #[default]
    Never,
    /// `-H`: the root only, when it is a link.
    CommandLine,
    /// `-L`: every link, wherever it is.
    Always,
}

/// How a walk is done. The rules that are not options are in the module notes.
#[derive(Clone, Copy, Debug, Default)]
pub struct WalkOpts<'a> {
    pub follow: Follow,
    /// Do not descend into a directory on another device than the root's
    /// ([`WalkError::OtherDevice`] instead): `-xdev`, `du -x`, `--one-file-system`.
    pub one_device: bool,
    /// plocate's order: open every subdirectory of a directory before descending into the
    /// first (the opens happen after [`Visitor::listed`], so a filtered child is not opened).
    pub open_children_first: bool,
    /// Checked between entries: set, the walk stops ([`Control::Stop`]).
    pub cancel: Option<&'a AtomicBool>,
}

/// What the visitor wants next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Continue,
    /// From `enter`: do not read this directory; `leave` is still called for it.
    SkipChildren,
    /// End the walk now; no further calls, not even `leave` for the open directories.
    Stop,
}

/// The applet's side of a walk. Every method has a default that does nothing.
pub trait Visitor {
    /// Per-directory state, created when a directory is entered and handed to `leave`.
    type Dir: Default;

    /// A directory, before it is opened and read.
    fn enter(&mut self, _e: &Entry<'_>, _dir: &mut Self::Dir) -> Control {
        Control::Continue
    }

    /// The directory's children as listed (readdir order), before any is visited: sort,
    /// filter (a removed child is never visited, stat'ed or opened) or emit them as a batch.
    fn listed(&mut self, _dir: &Entry<'_>, _children: &mut Vec<DirEntry>, _state: &mut Self::Dir) {}

    /// A non-directory, or a directory the walk does not descend into (a link it does not
    /// follow is a non-directory here).
    fn file(&mut self, _e: &Entry<'_>, _parent: &mut Self::Dir) -> Control {
        Control::Continue
    }

    /// A directory after its children (or after a skip or a failed open), with its parent
    /// still open (`e.parent()`); `parent` is the parent's state (a throwaway for the root).
    fn leave(&mut self, _e: &Entry<'_>, _dir: Self::Dir, _parent: &mut Self::Dir) -> Control {
        Control::Continue
    }

    /// Something went wrong. `state` is the state of the directory the error belongs to:
    /// the directory itself for `Open`, `ReadDir`, `Changed` and `Cycle` (its `leave` still
    /// follows), the parent's for `Stat` and `OtherDevice`.
    fn error(&mut self, _err: WalkError<'_, '_>, _state: &mut Self::Dir) -> Control {
        Control::Continue
    }
}

/// What went wrong, with the entry it concerns.
pub enum WalkError<'e, 'w> {
    /// The directory could not be opened; it was not read.
    Open {
        entry: &'e Entry<'w>,
        err: io::Error,
    },
    /// Reading the listing failed; the entries read before the error are walked.
    ReadDir {
        entry: &'e Entry<'w>,
        err: io::Error,
    },
    /// An entry whose kind the walk needed could not be stat'ed (it may have vanished
    /// after the listing: `err.kind() == NotFound`). It is not visited.
    Stat {
        entry: &'e Entry<'w>,
        err: io::Error,
    },
    /// The directory opened is not the one stat'ed a moment before (it was replaced). Not
    /// read; GNU's tools say `ENOENT` here.
    Changed { entry: &'e Entry<'w> },
    /// The directory is one of its own ancestors (`ancestor` is that ancestor's path). Not
    /// read.
    Cycle {
        entry: &'e Entry<'w>,
        ancestor: PathBuf,
    },
    /// A directory on another device than the root's, with `one_device`. Not entered
    /// (neither `enter` nor `leave`): an applet that lists mount points does it here.
    OtherDevice { entry: &'e Entry<'w> },
}

/// A stat result kept for the entry's lifetime (an `io::Error` cannot be cloned, so the
/// error is kept by its parts and rebuilt with the same `raw_os_error`).
#[derive(Clone, Debug)]
enum Cached {
    Ok(FileMeta),
    Err(Option<i32>, io::ErrorKind, String),
}

impl Cached {
    fn of(r: io::Result<FileMeta>) -> Cached {
        match r {
            Ok(m) => Cached::Ok(m),
            Err(e) => Cached::Err(e.raw_os_error(), e.kind(), e.to_string()),
        }
    }

    fn get(&self) -> io::Result<&FileMeta> {
        match self {
            Cached::Ok(m) => Ok(m),
            Cached::Err(Some(n), _, _) => Err(io::Error::from_raw_os_error(*n)),
            Cached::Err(None, k, m) => Err(io::Error::new(*k, m.clone())),
        }
    }
}

/// What the walk knows about one entry, kept while it is on the stack.
#[derive(Debug)]
struct Data {
    name: OsString,
    depth: usize,
    d_type: Option<FileKind>,
    lstat: OnceCell<Cached>,
    stat: OnceCell<Cached>,
}

impl Data {
    fn new(name: OsString, depth: usize, d_type: Option<FileKind>) -> Data {
        Data {
            name,
            depth,
            d_type,
            lstat: OnceCell::new(),
            stat: OnceCell::new(),
        }
    }
}

/// One entry of the walk: the root, a directory, or a file.
pub struct Entry<'w> {
    data: &'w Data,
    /// The root as typed, then the names down to (and without) this entry.
    root: &'w Path,
    names: &'w [OsString],
    parent: Option<&'w DirHandle>,
    handle: Option<&'w DirHandle>,
    fs: &'w AuthFs,
}

impl<'w> Entry<'w> {
    /// The entry's name (for the root: the operand as typed).
    pub fn name(&self) -> &OsStr {
        &self.data.name
    }

    /// 0 for the root, 1 for its children, …
    pub fn depth(&self) -> usize {
        self.data.depth
    }

    /// The operand as typed, then each name, joined with `/` (no `/` added after one that
    /// already ends the operand: `dir/` + `a` is `dir/a`, `//` + `bin` is `//bin`).
    pub fn path(&self) -> PathBuf {
        if self.data.depth == 0 {
            return self.root.to_path_buf();
        }
        let mut p = self.root.as_os_str().to_os_string();
        for n in self.names.iter().chain(std::iter::once(&self.data.name)) {
            if !p.as_encoded_bytes().ends_with(b"/") {
                p.push("/");
            }
            p.push(n);
        }
        PathBuf::from(p)
    }

    /// The type from the listing (`d_type`) when it gave one, else from `lstat`; `None`
    /// when neither is known.
    pub fn kind(&self) -> Option<FileKind> {
        self.data
            .d_type
            .or_else(|| self.lstat().ok().map(|m| m.kind))
    }

    /// The entry itself (a link is described, not followed). Cached.
    pub fn lstat(&self) -> io::Result<&FileMeta> {
        self.data
            .lstat
            .get_or_init(|| Cached::of(self.meta(false)))
            .get()
    }

    /// What a link points to (the entry itself when it is not a link). A dangling link is
    /// an error here; [`Entry::lstat`] still describes it. Cached.
    pub fn stat(&self) -> io::Result<&FileMeta> {
        self.data
            .stat
            .get_or_init(|| Cached::of(self.meta(true)))
            .get()
    }

    fn meta(&self, follow: bool) -> io::Result<FileMeta> {
        match self.parent {
            Some(p) => p.metadata_at(&self.data.name, follow),
            None => self.fs.metadata(self.root, follow),
        }
    }

    /// The target of a symbolic link (`EINVAL` when it is not one).
    pub fn read_link(&self) -> io::Result<OsString> {
        match self.parent {
            Some(p) => p.read_link_at(&self.data.name),
            None => self.fs.read_link(self.root).map(|t| t.into_os_string()),
        }
    }

    /// The directory the entry is in, for `*_at` calls (`remove_at`, `set_mode_at`, …);
    /// `None` for the root, which is addressed by its path.
    pub fn parent(&self) -> Option<&'w DirHandle> {
        self.parent
    }

    /// A directory's own handle, once it is open (in `listed`, `leave`, and the children's
    /// calls); `None` before the open, after a failed one, and for a non-directory.
    pub fn handle(&self) -> Option<&'w DirHandle> {
        self.handle
    }
}

/// [`Visitor::listed`] helper: by name, byte order (plocate, `ls -U` aside).
pub fn by_name(children: &mut [DirEntry]) {
    children.sort_unstable_by(|a, b| a.name.as_encoded_bytes().cmp(b.name.as_encoded_bytes()));
}

/// [`Visitor::listed`] helper: by inode, where the listing gave one (gnulib's `savedir`
/// FASTREAD order, which `cp -r` uses); entries without one keep their place at the end.
pub fn by_inode(children: &mut [DirEntry]) {
    children.sort_by_key(|c| c.inode.unwrap_or(u64::MAX));
}

/// A set of `(dev, ino)` for hard-link bookkeeping (`du` counts a file once).
#[derive(Debug, Default)]
pub struct LinkSet(std::collections::HashSet<(u64, u64)>);

impl LinkSet {
    /// `true` the first time `m`'s identity is seen; `true` always when it has none.
    pub fn first(&mut self, m: &FileMeta) -> bool {
        m.identity().is_none_or(|id| self.0.insert(id))
    }
}

/// One open directory on the stack.
struct Frame<D> {
    data: Data,
    handle: Option<DirHandle>,
    state: D,
    children: std::vec::IntoIter<DirEntry>,
    preopened: HashMap<OsString, io::Result<DirHandle>>,
    id: Option<(u64, u64)>,
}

impl AuthFs {
    /// Walks `root` with `v` (see the module notes). Returns `Control::Stop` when the
    /// visitor or the cancel flag stopped the walk, `Continue` otherwise.
    pub fn walk<V: Visitor>(&self, root: &Path, opts: &WalkOpts<'_>, v: &mut V) -> Control {
        Walk {
            fs: self,
            root,
            opts,
            names: Vec::new(),
            root_dev: None,
        }
        .run(v)
    }
}

struct Walk<'a, 'o> {
    fs: &'a AuthFs,
    root: &'a Path,
    opts: &'a WalkOpts<'o>,
    /// The names from the root down to the top frame (one per frame above the root).
    names: Vec<OsString>,
    root_dev: Option<u64>,
}

impl Walk<'_, '_> {
    fn cancelled(&self) -> bool {
        self.opts.cancel.is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// Whether the walk follows the entry at `depth` when it is a link.
    fn follows(&self, depth: usize) -> bool {
        match self.opts.follow {
            Follow::Never => false,
            Follow::CommandLine => depth == 0,
            Follow::Always => true,
        }
    }

    fn run<V: Visitor>(mut self, v: &mut V) -> Control {
        let data = Data::new(self.root.as_os_str().to_os_string(), 0, None);
        let follow = self.follows(0);
        let mut scratch = V::Dir::default();
        // the root's kind, as the walk will treat it
        let kind = {
            let e = self.entry(&data, None, None);
            let m = if follow { e.stat() } else { e.lstat() };
            match m {
                Ok(m) => m.kind,
                Err(err) => {
                    return stop(v.error(WalkError::Stat { entry: &e, err }, &mut scratch));
                }
            }
        };
        if kind != FileKind::Dir {
            let e = self.entry(&data, None, None);
            return stop(v.file(&e, &mut scratch));
        }
        let mut stack: Vec<Frame<V::Dir>> = Vec::new();
        if self.descend(v, data, None, None, &mut stack, &mut scratch) == Control::Stop {
            return Control::Stop;
        }
        self.drive(v, &mut stack, &mut scratch)
    }

    fn entry<'e>(
        &'e self,
        data: &'e Data,
        parent: Option<&'e DirHandle>,
        handle: Option<&'e DirHandle>,
    ) -> Entry<'e> {
        let n = data.depth.saturating_sub(1).min(self.names.len());
        Entry {
            data,
            root: self.root,
            names: &self.names[..n],
            parent,
            handle,
            fs: self.fs,
        }
    }

    /// `enter`, open, check, list and push one directory. `parent_state` receives the
    /// directory's `leave` when it is not pushed (skipped, failed).
    fn descend<V: Visitor>(
        &mut self,
        v: &mut V,
        data: Data,
        parent: Option<&DirHandle>,
        preopened: Option<io::Result<DirHandle>>,
        stack: &mut Vec<Frame<V::Dir>>,
        parent_state: &mut V::Dir,
    ) -> Control {
        let depth = data.depth;
        let follow = self.follows(depth);
        let mut state = V::Dir::default();
        // `enter`, before the open
        let c = {
            let e = self.entry(&data, parent, None);
            v.enter(&e, &mut state)
        };
        match c {
            Control::Stop => return Control::Stop,
            Control::SkipChildren => {
                let e = self.entry(&data, parent, None);
                return v.leave(&e, state, parent_state);
            }
            Control::Continue => {}
        }
        // the open: by path for the root, through the parent below it
        let opened = match preopened {
            Some(r) => r,
            None => match parent {
                Some(p) if follow => p.open_dir_at_following(&data.name),
                Some(p) => p.open_dir_at(&data.name),
                None => self.fs.open_dir(self.root, follow),
            },
        };
        let handle = match opened {
            Ok(h) => h,
            Err(err) => {
                let e = self.entry(&data, parent, None);
                if v.error(WalkError::Open { entry: &e, err }, &mut state) == Control::Stop {
                    return Control::Stop;
                }
                return v.leave(&e, state, parent_state);
            }
        };
        // the identity check: the directory opened is the one stat'ed (always on)
        let id = handle.metadata().ok().and_then(|m| m.identity());
        let seen = {
            let e = self.entry(&data, parent, None);
            let m = if follow { e.stat() } else { e.lstat() };
            m.ok().and_then(FileMeta::identity)
        };
        if id.is_none() || seen.is_none() || id != seen {
            let e = self.entry(&data, parent, None);
            if v.error(WalkError::Changed { entry: &e }, &mut state) == Control::Stop {
                return Control::Stop;
            }
            return v.leave(&e, state, parent_state);
        }
        if depth == 0 {
            self.root_dev = handle.metadata().ok().and_then(|m| m.dev);
        }
        // a cycle: this directory is one of its ancestors (always checked: a `-L` walk
        // through a link to `..`, or a bind mount of a parent, would never end)
        if let Some(k) = stack.iter().position(|f| f.id == id) {
            let ancestor = {
                let f = &stack[k];
                let a = self.entry(&f.data, None, None);
                // the ancestor's names are a prefix of the current ones
                let mut p = a.root.as_os_str().to_os_string();
                for n in &self.names[..k] {
                    if !p.as_encoded_bytes().ends_with(b"/") {
                        p.push("/");
                    }
                    p.push(n);
                }
                PathBuf::from(p)
            };
            let e = self.entry(&data, parent, None);
            if v.error(
                WalkError::Cycle {
                    entry: &e,
                    ancestor,
                },
                &mut state,
            ) == Control::Stop
            {
                return Control::Stop;
            }
            return v.leave(&e, state, parent_state);
        }
        // the listing
        let (mut children, err) = handle.entries();
        {
            let e = self.entry(&data, parent, Some(&handle));
            if let Some(err) = err
                && v.error(WalkError::ReadDir { entry: &e, err }, &mut state) == Control::Stop
            {
                return Control::Stop;
            }
            v.listed(&e, &mut children, &mut state);
        }
        let mut preopened = HashMap::new();
        if self.opts.open_children_first {
            let follow_children = self.follows(depth + 1);
            for c in &children {
                let dir = match c.kind {
                    Some(FileKind::Dir) => true,
                    Some(FileKind::Symlink) => follow_children,
                    Some(_) => false,
                    None => handle
                        .metadata_at(&c.name, follow_children)
                        .is_ok_and(|m| m.kind == FileKind::Dir),
                };
                if dir {
                    let r = if follow_children {
                        handle.open_dir_at_following(&c.name)
                    } else {
                        handle.open_dir_at(&c.name)
                    };
                    preopened.insert(c.name.clone(), r);
                }
            }
        }
        if depth > 0 {
            self.names.push(data.name.clone());
        }
        stack.push(Frame {
            data,
            handle: Some(handle),
            state,
            children: children.into_iter(),
            preopened,
            id,
        });
        Control::Continue
    }

    /// Runs the stack until it is empty.
    fn drive<V: Visitor>(
        &mut self,
        v: &mut V,
        stack: &mut Vec<Frame<V::Dir>>,
        scratch: &mut V::Dir,
    ) -> Control {
        while let Some(top) = stack.last_mut() {
            if self.cancelled() {
                return Control::Stop;
            }
            let Some(child) = top.children.next() else {
                // every child done: `leave`, with the parent still open
                let f = stack.pop().expect("a frame");
                if f.data.depth > 0 {
                    self.names.pop();
                }
                let c = match stack.last_mut() {
                    Some(p) => {
                        let e = self.entry(&f.data, p.handle.as_ref(), f.handle.as_ref());
                        v.leave(&e, f.state, &mut p.state)
                    }
                    None => {
                        let e = self.entry(&f.data, None, f.handle.as_ref());
                        v.leave(&e, f.state, scratch)
                    }
                };
                if c == Control::Stop {
                    return Control::Stop;
                }
                continue;
            };
            let depth = top.data.depth + 1;
            let data = Data::new(child.name, depth, child.kind);
            let follow = self.follows(depth);
            // the kind the walk acts on: a link is a directory only when followed, and a
            // dangling link followed is still a link (its lstat)
            let kind = {
                let e = self.entry(&data, top.handle.as_ref(), None);
                match (data.d_type, follow) {
                    (Some(k), _) if k != FileKind::Symlink => Ok(k),
                    (Some(k), false) => Ok(k),
                    (_, true) => match e.stat() {
                        Ok(m) => Ok(m.kind),
                        Err(_) => e.lstat().map(|m| m.kind),
                    },
                    (None, false) => e.lstat().map(|m| m.kind),
                }
            };
            let kind = match kind {
                Ok(k) => k,
                Err(err) => {
                    let e = self.entry(&data, top.handle.as_ref(), None);
                    if v.error(WalkError::Stat { entry: &e, err }, &mut top.state) == Control::Stop
                    {
                        return Control::Stop;
                    }
                    continue;
                }
            };
            if kind != FileKind::Dir {
                let e = self.entry(&data, top.handle.as_ref(), None);
                if v.file(&e, &mut top.state) == Control::Stop {
                    return Control::Stop;
                }
                continue;
            }
            // another device
            if self.opts.one_device {
                let dev = {
                    let e = self.entry(&data, top.handle.as_ref(), None);
                    let m = if follow { e.stat() } else { e.lstat() };
                    m.ok().and_then(|m| m.dev)
                };
                if dev.is_some() && dev != self.root_dev {
                    let e = self.entry(&data, top.handle.as_ref(), None);
                    if v.error(WalkError::OtherDevice { entry: &e }, &mut top.state)
                        == Control::Stop
                    {
                        return Control::Stop;
                    }
                    continue;
                }
            }
            let pre = top.preopened.remove(&data.name);
            // the parent stays on the stack; borrow its handle and state apart
            let k = stack.len() - 1;
            let parent_handle = stack[k].handle.take();
            let mut parent_state = std::mem::take(&mut stack[k].state);
            let c = self.descend(
                v,
                data,
                parent_handle.as_ref(),
                pre,
                stack,
                &mut parent_state,
            );
            // put the parent's handle and state back (it is now below the new frame, or
            // the top again when the child was not pushed)
            stack[k].handle = parent_handle;
            stack[k].state = parent_state;
            if c == Control::Stop {
                return Control::Stop;
            }
        }
        Control::Continue
    }
}

fn stop(c: Control) -> Control {
    if c == Control::Stop {
        Control::Stop
    } else {
        Control::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Authz;
    use std::sync::Arc;

    fn fs_at(d: &Path) -> AuthFs {
        AuthFs::new(d.to_path_buf(), Arc::new(Authz::allow_all()))
    }

    /// `d/{a/{x, y}, b, c/}` with a file in `c`.
    fn tree() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        std::fs::create_dir_all(d.join("r/a")).unwrap();
        std::fs::create_dir_all(d.join("r/c")).unwrap();
        std::fs::write(d.join("r/a/x"), b"x").unwrap();
        std::fs::write(d.join("r/a/y"), b"yy").unwrap();
        std::fs::write(d.join("r/b"), b"bbb").unwrap();
        std::fs::write(d.join("r/c/z"), b"zzzz").unwrap();
        t
    }

    /// Records every call, in order, with the entry's path relative to the walk.
    #[derive(Default)]
    struct Log {
        ev: Vec<String>,
        skip: Option<&'static str>,
        stop_at: Option<&'static str>,
    }

    impl Visitor for Log {
        type Dir = u64; // the bytes of the files below (du's sum)
        fn enter(&mut self, e: &Entry<'_>, _: &mut u64) -> Control {
            self.ev.push(format!("enter {}", e.path().display()));
            if self.skip.is_some_and(|s| e.name() == s) {
                return Control::SkipChildren;
            }
            Control::Continue
        }
        fn listed(&mut self, _: &Entry<'_>, c: &mut Vec<DirEntry>, _: &mut u64) {
            by_name(c);
        }
        fn file(&mut self, e: &Entry<'_>, parent: &mut u64) -> Control {
            self.ev.push(format!("file {}", e.path().display()));
            *parent += e.lstat().map_or(0, |m| m.size);
            if self.stop_at.is_some_and(|s| e.name() == s) {
                return Control::Stop;
            }
            Control::Continue
        }
        fn leave(&mut self, e: &Entry<'_>, dir: u64, parent: &mut u64) -> Control {
            self.ev.push(format!("leave {} {dir}", e.path().display()));
            *parent += dir;
            Control::Continue
        }
        fn error(&mut self, err: WalkError<'_, '_>, _: &mut u64) -> Control {
            self.ev.push(match err {
                WalkError::Open { entry, .. } => format!("open-error {}", entry.path().display()),
                WalkError::ReadDir { entry, .. } => format!("readdir {}", entry.path().display()),
                WalkError::Stat { entry, .. } => format!("stat {}", entry.path().display()),
                WalkError::Changed { entry } => format!("changed {}", entry.path().display()),
                WalkError::Cycle { entry, ancestor } => {
                    format!("cycle {} {}", entry.path().display(), ancestor.display())
                }
                WalkError::OtherDevice { entry } => format!("device {}", entry.path().display()),
            });
            Control::Continue
        }
    }

    fn walk(d: &Path, root: &str, opts: WalkOpts<'_>, log: &mut Log) -> Control {
        fs_at(d).walk(Path::new(root), &opts, log)
    }

    #[test]
    fn pre_and_post_order_with_state_flowing_up() {
        let t = tree();
        let mut l = Log::default();
        assert_eq!(
            walk(t.path(), "r", WalkOpts::default(), &mut l),
            Control::Continue
        );
        assert_eq!(
            l.ev,
            [
                "enter r",
                "enter r/a",
                "file r/a/x",
                "file r/a/y",
                "leave r/a 3",
                "file r/b",
                "enter r/c",
                "file r/c/z",
                "leave r/c 4",
                "leave r 10",
            ]
        );
    }

    #[test]
    fn skip_children_still_leaves_and_stop_ends_everything() {
        let t = tree();
        let mut l = Log {
            skip: Some("a"),
            ..Default::default()
        };
        walk(t.path(), "r", WalkOpts::default(), &mut l);
        assert!(l.ev.contains(&"leave r/a 0".to_string()), "{:?}", l.ev);
        assert!(!l.ev.iter().any(|e| e.contains("r/a/x")));
        let mut l = Log {
            stop_at: Some("x"),
            ..Default::default()
        };
        assert_eq!(
            walk(t.path(), "r", WalkOpts::default(), &mut l),
            Control::Stop
        );
        assert_eq!(l.ev.last().unwrap(), "file r/a/x");
    }

    #[test]
    fn paths_keep_the_operand_as_typed() {
        let t = tree();
        let mut l = Log::default();
        walk(t.path(), "r/", WalkOpts::default(), &mut l);
        assert_eq!(&l.ev[..2], ["enter r/", "enter r/a"]);
        let mut l = Log::default();
        walk(t.path(), "./r", WalkOpts::default(), &mut l);
        assert_eq!(l.ev[2], "file ./r/a/x");
    }

    #[cfg(unix)]
    #[test]
    fn links_are_followed_only_as_asked_and_cycles_are_caught() {
        let t = tree();
        let d = t.path();
        std::os::unix::fs::symlink("../c", d.join("r/a/toc")).unwrap();
        std::os::unix::fs::symlink("..", d.join("r/c/up")).unwrap();
        std::os::unix::fs::symlink("nowhere", d.join("r/dangling")).unwrap();
        // -P: links are files
        let mut l = Log::default();
        walk(d, "r", WalkOpts::default(), &mut l);
        assert!(l.ev.contains(&"file r/a/toc".into()) && l.ev.contains(&"file r/c/up".into()));
        // -L with cycle detection: a/toc is c (entered), c/up is r (a cycle)
        let mut l = Log::default();
        let o = WalkOpts {
            follow: Follow::Always,
            ..Default::default()
        };
        walk(d, "r", o, &mut l);
        assert!(l.ev.contains(&"enter r/a/toc".into()), "{:?}", l.ev);
        assert!(l.ev.contains(&"cycle r/c/up r".into()), "{:?}", l.ev);
        assert!(
            l.ev.contains(&"file r/dangling".into()),
            "a dangling link is a file"
        );
        // -H: the root only
        std::os::unix::fs::symlink("r", d.join("lr")).unwrap();
        let mut l = Log::default();
        let o = WalkOpts {
            follow: Follow::CommandLine,
            ..Default::default()
        };
        walk(d, "lr", o, &mut l);
        assert_eq!(l.ev[0], "enter lr");
        assert!(l.ev.contains(&"file lr/a/toc".into()));
        let mut l = Log::default();
        walk(d, "lr", WalkOpts::default(), &mut l);
        assert_eq!(l.ev, ["file lr"], "-P does not follow the root either");
    }

    /// The identity check: a directory swapped between the stat and the open is not read.
    #[test]
    fn a_directory_replaced_before_its_open_is_changed() {
        struct Swap(Log, PathBuf);
        impl Visitor for Swap {
            type Dir = u64;
            fn enter(&mut self, e: &Entry<'_>, s: &mut u64) -> Control {
                if e.name() == "a" {
                    let _ = e.lstat(); // what the walk will compare with
                    std::fs::rename(self.1.join("r/a"), self.1.join("r/a-old")).unwrap();
                    std::fs::create_dir(self.1.join("r/a")).unwrap();
                }
                self.0.enter(e, s)
            }
            fn listed(&mut self, d: &Entry<'_>, c: &mut Vec<DirEntry>, s: &mut u64) {
                self.0.listed(d, c, s)
            }
            fn file(&mut self, e: &Entry<'_>, p: &mut u64) -> Control {
                self.0.file(e, p)
            }
            fn leave(&mut self, e: &Entry<'_>, d: u64, p: &mut u64) -> Control {
                self.0.leave(e, d, p)
            }
            fn error(&mut self, err: WalkError<'_, '_>, s: &mut u64) -> Control {
                self.0.error(err, s)
            }
        }
        let t = tree();
        let mut s = Swap(Log::default(), t.path().to_path_buf());
        fs_at(t.path()).walk(Path::new("r"), &WalkOpts::default(), &mut s);
        assert!(s.0.ev.contains(&"changed r/a".into()), "{:?}", s.0.ev);
        assert!(!s.0.ev.iter().any(|e| e.contains("r/a/")), "{:?}", s.0.ev);
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_directory_is_an_open_error_and_still_left() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe_free_euid() == 0 {
            return; // root opens anything
        }
        let t = tree();
        std::fs::set_permissions(t.path().join("r/a"), std::fs::Permissions::from_mode(0o0))
            .unwrap();
        let mut l = Log::default();
        walk(t.path(), "r", WalkOpts::default(), &mut l);
        std::fs::set_permissions(t.path().join("r/a"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        assert!(l.ev.contains(&"open-error r/a".into()), "{:?}", l.ev);
        assert!(l.ev.contains(&"leave r/a 0".into()), "{:?}", l.ev);
        assert!(l.ev.contains(&"file r/b".into()), "the walk goes on");
    }

    #[cfg(unix)]
    fn unsafe_free_euid() -> u32 {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("Uid:"))?
                    .split_whitespace()
                    .nth(1)?
                    .parse()
                    .ok()
            })
            .unwrap_or(0)
    }

    #[test]
    fn open_children_first_and_cancel() {
        let t = tree();
        let mut a = Log::default();
        walk(t.path(), "r", WalkOpts::default(), &mut a);
        let mut b = Log::default();
        let o = WalkOpts {
            open_children_first: true,
            ..Default::default()
        };
        walk(t.path(), "r", o, &mut b);
        assert_eq!(a.ev, b.ev, "the same walk, only the opens are earlier");
        let flag = AtomicBool::new(true);
        let mut c = Log::default();
        let o = WalkOpts {
            cancel: Some(&flag),
            ..Default::default()
        };
        assert_eq!(walk(t.path(), "r", o, &mut c), Control::Stop);
        assert_eq!(c.ev, ["enter r"]);
    }

    #[test]
    fn a_file_root_and_a_missing_root() {
        let t = tree();
        let mut l = Log::default();
        walk(t.path(), "r/b", WalkOpts::default(), &mut l);
        assert_eq!(l.ev, ["file r/b"]);
        let mut l = Log::default();
        walk(t.path(), "nope", WalkOpts::default(), &mut l);
        assert_eq!(l.ev, ["stat nope"]);
    }

    /// The explicit stack: a 1500-level tree (3000-byte path) on a test thread's small
    /// stack, every level entered and left once.
    #[test]
    fn a_deep_tree_is_walked_without_recursion() {
        let t = tempfile::tempdir().unwrap();
        let mut p = t.path().join("r");
        std::fs::create_dir(&p).unwrap();
        for _ in 0..1500 {
            p.push("d");
            std::fs::create_dir(&p).unwrap();
        }
        std::fs::write(p.join("leaf"), b"1").unwrap();
        #[derive(Default)]
        struct Count(usize, usize, usize);
        impl Visitor for Count {
            type Dir = ();
            fn enter(&mut self, _: &Entry<'_>, _: &mut ()) -> Control {
                self.0 += 1;
                Control::Continue
            }
            fn leave(&mut self, e: &Entry<'_>, _: (), _: &mut ()) -> Control {
                self.1 += 1;
                self.2 = self.2.max(e.depth());
                Control::Continue
            }
        }
        let mut c = Count::default();
        fs_at(t.path()).walk(Path::new("r"), &WalkOpts::default(), &mut c);
        assert_eq!((c.0, c.1, c.2), (1501, 1501, 1500));
    }

    /// A stat failure skips that entry only: its siblings and the parent's `leave` follow.
    /// `listed` deletes `r/a/x` and clears its listed type, so the walker has to stat it
    /// (a file system without `d_type`, or one that vanished between readdir and stat).
    #[test]
    fn a_stat_error_skips_only_that_entry() {
        struct Vanish(Log, PathBuf);
        impl Visitor for Vanish {
            type Dir = u64;
            fn enter(&mut self, e: &Entry<'_>, s: &mut u64) -> Control {
                self.0.enter(e, s)
            }
            fn listed(&mut self, d: &Entry<'_>, c: &mut Vec<DirEntry>, s: &mut u64) {
                self.0.listed(d, c, s);
                if d.name() == "a" {
                    std::fs::remove_file(self.1.join("r/a/x")).unwrap();
                    for e in c.iter_mut().filter(|e| e.name == "x") {
                        e.kind = None;
                    }
                }
            }
            fn file(&mut self, e: &Entry<'_>, p: &mut u64) -> Control {
                self.0.file(e, p)
            }
            fn leave(&mut self, e: &Entry<'_>, d: u64, p: &mut u64) -> Control {
                self.0.leave(e, d, p)
            }
            fn error(&mut self, err: WalkError<'_, '_>, s: &mut u64) -> Control {
                if let WalkError::Stat { err, .. } = &err {
                    assert_eq!(err.kind(), io::ErrorKind::NotFound);
                }
                self.0.error(err, s)
            }
        }
        let t = tree();
        let mut v = Vanish(Log::default(), t.path().to_path_buf());
        assert_eq!(
            fs_at(t.path()).walk(Path::new("r"), &WalkOpts::default(), &mut v),
            Control::Continue
        );
        assert_eq!(
            v.0.ev,
            [
                "enter r",
                "enter r/a",
                "stat r/a/x",
                "file r/a/y",
                "leave r/a 2",
                "file r/b",
                "enter r/c",
                "file r/c/z",
                "leave r/c 4",
                "leave r 9",
            ]
        );
    }

    #[test]
    fn link_set_counts_an_identity_once() {
        let t = tree();
        let m = std::fs::metadata(t.path().join("r/b")).unwrap();
        let _ = m;
        let fs = fs_at(t.path());
        let meta = fs.metadata(Path::new("r/b"), false).unwrap();
        let mut s = LinkSet::default();
        assert!(s.first(&meta));
        assert!(!s.first(&meta));
    }
}

/// docs/08 §5.1's template, compiled (never run) so the guide cannot drift from the API.
#[cfg(test)]
#[allow(dead_code, unused_variables)]
mod guide_template {
    use crate::prelude::*;
    // not in the prelude (find has its own `Follow`): import the walker by name
    use crate::walk::{Control, Entry, Follow, LinkSet, Visitor, WalkError, WalkOpts};

    struct Walker<'a> {
        ctx: &'a RunCtx,
        io: &'a mut StageIo,
        a: &'a Args,
        failed: bool,   // exit status 1 at the end (or your tool's code)
        links: LinkSet, // only if the tool counts hard links once (du)
    }

    #[derive(Default)]
    struct DirState {/* e.g. total: u64, child_failed: bool, not_opened: bool */}

    impl Walker<'_> {
        /// One diagnostic, GNU's exact text, on :err (the record prints as `prog: msg`).
        fn report(&mut self, path: &Path, msg: String, err: Option<&std::io::Error>) {
            let mut r = ErrRecord::new("TOOL", msg).path(path);
            if let Some(e) = err {
                r = r.io(e);
            }
            let _ = self.io.err_record(r);
            self.failed = true;
        }
    }

    impl Visitor for Walker<'_> {
        type Dir = DirState;

        fn enter(&mut self, e: &Entry<'_>, _dir: &mut DirState) -> Control {
            if self.a.max_depth.is_some_and(|m| e.depth() >= m) {
                return Control::SkipChildren;
            }
            Control::Continue
        }

        fn listed(&mut self, _dir: &Entry<'_>, children: &mut Vec<DirEntry>, _s: &mut DirState) {
            children.retain(|c| !self.a.excluded(&c.name)); // by name: no stat needed
        }

        fn file(&mut self, e: &Entry<'_>, parent: &mut DirState) -> Control {
            let m = match e.lstat() {
                // only if you need more than e.kind()
                Ok(m) => m,
                Err(err) => {
                    self.report(
                        &e.path(),
                        format!(
                            "cannot access {}: {}",
                            quote_path(&e.path()),
                            error_text(&err)
                        ),
                        Some(&err),
                    );
                    return Control::Continue; // skip this entry only
                }
            };
            // … the work, through e.parent() for any *_at call …
            if self.io.out().emit_values(vec![/* … */]) == Flow::Stop {
                return Control::Stop; // the consumer closed: end the walk
            }
            let _ = (m, parent);
            Control::Continue
        }

        fn leave(&mut self, e: &Entry<'_>, dir: DirState, parent: &mut DirState) -> Control {
            // post-order work here (e.parent() is still open); then fold dir into parent
            let _ = (e, dir, parent);
            Control::Continue
        }

        fn error(&mut self, err: WalkError<'_, '_>, state: &mut DirState) -> Control {
            match err {
                WalkError::Open { entry, err } => {
                    // state is the directory's own: remember it was not read
                    self.report(
                        &entry.path(),
                        format!(
                            "cannot read directory {}: {}",
                            quote_path(&entry.path()),
                            error_text(&err)
                        ),
                        Some(&err),
                    );
                }
                WalkError::ReadDir { entry, err } => {
                    self.report(
                        &entry.path(),
                        format!("{}: {}", quote_path(&entry.path()), error_text(&err)),
                        Some(&err),
                    );
                }
                WalkError::Stat { entry, err } => {
                    // vanished between the listing and the stat: GNU's tools are silent for
                    // some (find -ignore_readdir_race); measure yours
                    self.report(
                        &entry.path(),
                        format!(
                            "cannot access {}: {}",
                            quote_path(&entry.path()),
                            error_text(&err)
                        ),
                        Some(&err),
                    );
                }
                WalkError::Changed { entry } => {
                    let err = std::io::Error::from(std::io::ErrorKind::NotFound);
                    self.report(
                        &entry.path(),
                        format!(
                            "cannot read directory {}: {}",
                            quote_path(&entry.path()),
                            error_text(&err)
                        ),
                        Some(&err),
                    );
                }
                WalkError::Cycle { entry, ancestor } => {
                    // the tool's own words (table below), or nothing (chown -R is silent)
                    let _ = (entry, ancestor);
                }
                WalkError::OtherDevice { entry } => {
                    // -xdev / -x: usually silent; rm --one-file-system prints "skipping …"
                    let _ = entry;
                }
            }
            let _ = state;
            Control::Continue
        }
    }

    /// The guide's Args, stubbed.
    struct Args {
        max_depth: Option<usize>,
        follow: Follow,
        xdev: bool,
        operands: Vec<String>,
    }
    impl Args {
        fn excluded(&self, _: &OsStr) -> bool {
            false
        }
    }
    #[allow(dead_code)]
    fn run(ctx: &RunCtx, io: &mut StageIo, a: &Args) -> Result<Status, RunError> {
        let opts = WalkOpts {
            follow: a.follow, /* Never | CommandLine | Always */
            one_device: a.xdev,
            ..Default::default()
        };
        let mut w = Walker {
            ctx,
            io,
            a,
            failed: false,
            links: LinkSet::default(),
        };
        for op in &a.operands {
            if ctx.walk(Path::new(op), opts, &mut w) == Control::Stop {
                break; // closed output or cancelled
            }
        }
        Ok(if w.failed {
            Status::code(1)
        } else {
            Status::OK
        })
    }
}
