//! The descriptor budget behind [`crate::fs::DirHandle`] (api-0.66).
//!
//! A walk keeps one handle per level, and before api-0.66 each held its descriptor until
//! dropped: a tree deeper than `RLIMIT_NOFILE` failed with `EMFILE` (`ulimit -n 64` and
//! 1500 levels: `du -s` and `chmod -R` stopped where GNU finished). GNU's `fts` keeps only
//! a few descriptors and climbs back with `..`, checking `(dev, inode)` each time
//! (gnulib `fts.c`, `fts_safe_changedir`). This does the same, below every walker:
//!
//! * At most [`limit`] directory descriptors are open. When a handle opens one past it,
//!   the least recently used other handle closes its descriptor and keeps the
//!   directory's `(dev, inode)`, read by `fstat` just before the close.
//! * A handle whose descriptor was closed opens it again on its next use, from its parent
//!   handle by the same name (with the same rule about links) or, for a handle opened
//!   by path, by that path. The result must have the recorded identity. Otherwise the call
//!   fails with `ENOENT`, as `fts` does when the directory it climbs back to is not the
//!   one it left.
//! * When a handle is dropped and its parent's descriptor was closed, the parent is
//!   opened again through `..` from the handle's own descriptor (same identity check):
//!   one `openat` per level on the way up, as in `fts`.
//!
//! Paths play no part in this, so a walk stays safe against a directory swapped for a
//! link and is not limited by `PATH_MAX`. Platforms whose handles are paths
//! (`unsupported.rs`) hold no descriptors and are never limited.

use gvnix_sys::DirFd;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

/// How a node finds its directory again after its descriptor was closed.
#[derive(Debug)]
pub(crate) enum Origin {
    /// Opened by path ([`crate::fs::AuthFs::open_dir`]): `path` as opened (for a
    /// reopen), `shown` the canonical location the policy sees ([`Node::path`]).
    Root {
        path: PathBuf,
        follow: bool,
        shown: PathBuf,
        /// Opened to work in, not to list (`enter_dir`): search permission is enough.
        enter: bool,
    },
    /// Opened by name from a parent handle (`open_dir_at`, or `_following`).
    Child {
        parent: Arc<Node>,
        name: OsString,
        follow: bool,
        enter: bool,
    },
    /// Only while the node is being dropped: its parent was taken out to be released
    /// without recursion (see `Drop`).
    Detached,
}

#[derive(Debug)]
struct Slot {
    fd: Option<DirFd>,
    /// `(dev, inode)`, recorded when the budget closed `fd`.
    id: Option<(u64, u64)>,
}

/// One open directory, shared by its handle and by the origins of its children.
#[derive(Debug)]
pub(crate) struct Node {
    slot: Mutex<Slot>,
    origin: Origin,
    used: AtomicU64,
    /// The child opened from this node most recently: a closed node first climbs back
    /// to itself through that child's `..`, which is how a walk returns to it.
    child: Mutex<Weak<Node>>,
    /// [`Node::path`] is where the directory really is (api-0.69): the root was
    /// canonicalized when it was opened, and no level was entered by following a link.
    exact: bool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

static CLOCK: AtomicU64 = AtomicU64::new(0);
static OPEN: Mutex<Vec<Weak<Node>>> = Mutex::new(Vec::new());
/// Descriptors opened again by the budget (tests: a walk must not climb back in O(depth²)).
static REOPENS: AtomicU64 = AtomicU64::new(0);
/// 0 = not set: [`limit`] computes it.
static LIMIT: AtomicUsize = AtomicUsize::new(0);

/// How many directory descriptors the handles may hold at once: a quarter of the soft
/// `RLIMIT_NOFILE`, at least 8 and at most 256 (`fts` itself keeps 4). `GVNIX_TEST_DIR_FDS`
/// sets it for tests. Paths handles (non-Unix) are never limited.
pub fn limit() -> usize {
    let n = LIMIT.load(Ordering::Relaxed);
    if n != 0 {
        return n;
    }
    static COMPUTED: OnceLock<usize> = OnceLock::new();
    *COMPUTED.get_or_init(|| {
        if let Some(n) = std::env::var("GVNIX_TEST_DIR_FDS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| *n > 0)
        {
            return n;
        }
        if !cfg!(unix) {
            return usize::MAX;
        }
        match gvnix_sys::open_files_limit() {
            Some(n) => usize::try_from(n / 4).unwrap_or(usize::MAX).clamp(8, 256),
            None => 256,
        }
    })
}

/// Tests: replace the limit (0 restores the computed one). Returns the previous setting.
#[doc(hidden)]
pub fn set_limit(n: usize) -> usize {
    LIMIT.swap(n, Ordering::Relaxed)
}

/// How many descriptors the budget has opened again since the process started.
#[doc(hidden)]
pub fn reopen_count() -> u64 {
    REOPENS.load(Ordering::Relaxed)
}

/// How many times a policy check resolved a path through the file system (api-0.69,
/// tests: a scoped walk by handle resolves only links it follows, not every entry).
#[doc(hidden)]
pub fn scope_resolutions() -> u64 {
    crate::auth::scope_resolutions()
}

/// How many directory descriptors the handles hold now (tests and diagnostics).
#[doc(hidden)]
pub fn open_count() -> usize {
    let mut open = lock(&OPEN);
    open.retain(|w| w.strong_count() > 0);
    open.len()
}

fn not_the_same() -> io::Error {
    #[cfg(unix)]
    {
        io::Error::from_raw_os_error(2) // ENOENT, as fts_safe_changedir
    }
    #[cfg(not(unix))]
    {
        io::Error::from(io::ErrorKind::NotFound)
    }
}

fn check_identity(d: &DirFd, id: Option<(u64, u64)>) -> io::Result<()> {
    match id {
        Some(id) if d.stat()?.identity() != Some(id) => Err(not_the_same()),
        _ => Ok(()),
    }
}

impl Node {
    /// A node for a descriptor just opened (and counted against the budget).
    pub(crate) fn new(fd: DirFd, origin: Origin, root_exact: bool) -> Arc<Node> {
        let exact = match &origin {
            Origin::Child { parent, follow, .. } => parent.exact && !*follow,
            _ => root_exact,
        };
        let n = Arc::new(Node {
            slot: Mutex::new(Slot {
                fd: Some(fd),
                id: None,
            }),
            origin,
            used: AtomicU64::new(CLOCK.fetch_add(1, Ordering::Relaxed) + 1),
            child: Mutex::new(Weak::new()),
            exact,
        });
        if let Origin::Child { parent, .. } = &n.origin {
            *lock(&parent.child) = Arc::downgrade(&n);
        }
        opened(&n);
        n
    }

    /// Runs `f` on the descriptor, opening it again first if the budget closed it.
    pub(crate) fn with<T>(
        self: &Arc<Self>,
        f: impl FnOnce(&DirFd) -> io::Result<T>,
    ) -> io::Result<T> {
        let mut s = lock(&self.slot);
        self.touch();
        if s.fd.is_none() {
            let d = self.reopen(s.id)?;
            s.fd = Some(d);
            opened(self); // cannot pick `self`: its slot is locked here
        }
        match s.fd.as_ref() {
            Some(d) => f(d),
            None => Err(not_the_same()),
        }
    }

    fn touch(&self) {
        self.used
            .store(CLOCK.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
    }

    /// This node's directory again, `id` checked. Iterative: a run of closed ancestors
    /// (32 Ki levels in rm's deepest test) must not recurse. Their slots are locked
    /// child before parent, the same order as everywhere else. The descent opens one
    /// level from the one above and lets that one go, so it holds at most two
    /// descriptors of its own, and the ancestors stay closed (each keeps its identity).
    fn reopen(&self, id: Option<(u64, u64)>) -> io::Result<DirFd> {
        // A walk returns to a directory from the child it just finished (`rm` removes the
        // child from here before dropping it): `..` of that child, if it is open, is one
        // `openat`. Only `try_lock` on the child: the order everywhere else is child
        // before parent.
        let hint = lock(&self.child).upgrade();
        if let Some(c) = hint.as_ref()
            && let Ok(cs) = c.slot.try_lock()
            && let Some(cd) = cs.fd.as_ref()
            && let Ok(up) = cd.open_parent()
            && check_identity(&up, id).is_ok()
        {
            REOPENS.fetch_add(1, Ordering::Relaxed);
            return Ok(up);
        }
        drop(hint);
        // the closed ancestors, nearest first, up to one that is open or a root
        let mut ups: Vec<(&Node, MutexGuard<'_, Slot>)> = Vec::new();
        let mut cur: &Node = self;
        while let Origin::Child { parent, .. } = &cur.origin {
            let g = lock(&parent.slot);
            let open = g.fd.is_some();
            ups.push((parent, g));
            if open {
                break;
            }
            cur = parent;
        }
        // where the descent starts: an open ancestor, or a root opened by its path
        // (the last entry is that start; the levels to open are the ones below it)
        let mut held: Option<DirFd> = None;
        let below = ups.len().saturating_sub(1);
        if let Some((top, g)) = ups.last()
            && g.fd.is_none()
        {
            held = Some(top.open_from(None, g.id)?);
        }
        for k in (0..below).rev() {
            let (node, g) = &ups[k];
            let next = {
                let base = held
                    .as_ref()
                    .or_else(|| ups.get(k + 1).and_then(|(_, pg)| pg.fd.as_ref()));
                node.open_from(base, g.id)?
            };
            held = Some(next);
        }
        let base = held
            .as_ref()
            .or_else(|| ups.first().and_then(|(_, g)| g.fd.as_ref()));
        self.open_from(base, id)
    }

    /// Opens this node's directory from its parent's descriptor `base` (a root: by its
    /// path, `base` unused), and checks it is the one recorded.
    fn open_from(&self, base: Option<&DirFd>, id: Option<(u64, u64)>) -> io::Result<DirFd> {
        REOPENS.fetch_add(1, Ordering::Relaxed);
        let d = match &self.origin {
            Origin::Root {
                path,
                follow,
                enter,
                ..
            } => match enter {
                true => gvnix_sys::enter_dir(path, *follow)?,
                false => gvnix_sys::open_dir(path, *follow)?,
            },
            Origin::Child {
                name,
                follow,
                enter,
                ..
            } => match base {
                Some(p) if *enter => p.enter_dir_at(name, *follow)?,
                Some(p) if *follow => p.open_dir_at_following(name)?,
                Some(p) => p.open_dir_at(name)?,
                None => return Err(not_the_same()),
            },
            Origin::Detached => return Err(not_the_same()),
        };
        check_identity(&d, id)?;
        Ok(d)
    }

    /// Climbing back (`fts`'s `..`): if the budget closed the parent's descriptor and
    /// someone still uses the parent, open it from ours while we have it. Only
    /// `try_lock`: a drop must never wait on a slot (see `opened`). When the parent is
    /// busy, its next use opens it from its own origin instead.
    fn climb_back(&mut self) {
        let Origin::Child { parent, .. } = &self.origin else {
            return;
        };
        if Arc::strong_count(parent) < 2 {
            return; // the parent goes too
        }
        let mine = self.slot.get_mut().unwrap_or_else(|e| e.into_inner());
        let Some(d) = mine.fd.as_ref() else { return };
        let Ok(mut ps) = parent.slot.try_lock() else {
            return;
        };
        if ps.fd.is_some() {
            return;
        }
        if let Ok(up) = d.open_parent()
            && check_identity(&up, ps.id).is_ok()
        {
            ps.fd = Some(up);
            parent.touch();
            opened(parent); // `parent` is skipped as a victim: its slot is locked here
        }
    }

    /// The directory's location as the policy sees it: the root's canonical path, then
    /// the names (api-0.68). Built on demand, so a deep walk holds O(depth) names, not
    /// a full path per level.
    pub(crate) fn path(&self) -> PathBuf {
        self.path_from(false)
    }

    /// The same under the root as it was given, when a link in it makes that another
    /// spelling.
    pub(crate) fn path_as_given(&self) -> Option<PathBuf> {
        let mut n = self;
        while let Origin::Child { parent, .. } = &n.origin {
            n = parent;
        }
        match &n.origin {
            Origin::Root { path, shown, .. } if path != shown => Some(self.path_from(true)),
            _ => None,
        }
    }

    fn path_from(&self, given: bool) -> PathBuf {
        let mut names: Vec<&std::ffi::OsStr> = Vec::new();
        let mut n: &Node = self;
        loop {
            match &n.origin {
                Origin::Child { parent, name, .. } => {
                    names.push(name);
                    n = parent;
                }
                Origin::Root { shown, path, .. } => {
                    let shown = if given { path } else { shown };
                    let mut p = PathBuf::with_capacity(
                        shown.as_os_str().len() + names.iter().map(|x| x.len() + 1).sum::<usize>(),
                    );
                    p.push(shown);
                    for x in names.iter().rev() {
                        p.push(x);
                    }
                    return p;
                }
                Origin::Detached => return PathBuf::new(),
            }
        }
    }

    pub(crate) fn exact(&self) -> bool {
        self.exact
    }

    fn take_parent(&mut self) -> Option<Arc<Node>> {
        match std::mem::replace(&mut self.origin, Origin::Detached) {
            Origin::Child { parent, .. } => Some(parent),
            _ => None,
        }
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        self.climb_back();
        // Release the chain of parents in a loop: dropping the last `Arc` of a parent
        // inside this drop would run its drop inside ours, once per level (rm's test of
        // 32 Ki levels overflowed the stack that way).
        let mut next = self.take_parent();
        while let Some(p) = next {
            next = match Arc::try_unwrap(p) {
                Ok(mut node) => {
                    node.climb_back();
                    node.take_parent()
                    // `node` drops here with no parent left to release
                }
                Err(_) => None, // still used elsewhere: released when that use ends
            };
        }
    }
}

/// Counts `n`'s new descriptor and, past the limit, closes the least recently used other
/// one. Lock rules, which keep this free of deadlocks: it never waits on a slot (a node
/// whose slot is locked is in use and is skipped), and no `Arc<Node>` is dropped while
/// `OPEN` is held (a drop runs `Node::drop`, which may come back here).
fn opened(n: &Arc<Node>) {
    let max = limit();
    let mut hold: Vec<Arc<Node>> = Vec::new();
    {
        let mut open = lock(&OPEN);
        open.retain(|w| w.strong_count() > 0);
        open.push(Arc::downgrade(n));
        if open.len() > max {
            hold = open.iter().filter_map(Weak::upgrade).collect();
        }
        while open.len() > max {
            let mut best: Option<(usize, u64)> = None;
            for (i, w) in open.iter().enumerate() {
                let Some(o) = w.upgrade() else { continue }; // `hold` keeps it alive
                if Arc::ptr_eq(&o, n) {
                    continue;
                }
                let t = o.used.load(Ordering::Relaxed);
                if best.is_none_or(|(_, bt)| t < bt) {
                    best = Some((i, t));
                }
            }
            let Some((i, _)) = best else { break };
            let victim = open.swap_remove(i);
            let Some(o) = victim.upgrade() else { continue };
            let Ok(mut s) = o.slot.try_lock() else {
                // in use on another thread right now: stay over the limit until next time
                open.push(victim);
                break;
            };
            let Some(d) = s.fd.as_ref() else { continue };
            // without an identity a reopen could not be checked: keep that one open
            match d.stat().ok().and_then(|m| m.identity()) {
                Some(id) => {
                    s.id = Some(id);
                    s.fd = None; // closes it
                }
                None => {
                    drop(s);
                    open.push(victim);
                    break;
                }
            }
        }
    }
    drop(hold);
}
