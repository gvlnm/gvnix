//! `AuthFs` (04 §4): every file-system operation an applet performs, with the policy check
//! for the matching action class built in. Relative paths are resolved against `ctx.cwd()`
//! (which may differ from the process's current directory, e.g. under brush).

use crate::auth::Authz;
use gvnix_core::ActionClass;
use gvnix_sys::SetTime;
pub use gvnix_sys::{Access, CanonLinks, CanonMode, FileKind, FileMeta, FsStats, LinkKind};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// An open directory (api-0.53), from [`AuthFs::open_dir`]. Its entries are reached by
/// name relative to it (`openat`/`fstatat`/`unlinkat` on Unix) and a name that is a
/// symbolic link is never followed, so a walk that keeps one handle per level cannot be
/// redirected by a directory swapped for a link while it runs. It also reaches entries
/// whose full path is longer than `PATH_MAX`. GNU's `fts` walks this way. Every call is
/// checked against the policy as `path()/name`, with the class of the operation.
/// Windows: by path, without the guarantee against a swap.
///
/// A walk may keep any number of handles: at most [`crate::dirfd::limit`] hold an open
/// descriptor at once, and a handle whose descriptor was closed opens it again, checked by
/// `(dev, inode)`, when it is next used (api-0.66; see [`crate::dirfd`]). A tree deeper
/// than `RLIMIT_NOFILE` is walked as GNU's `fts` walks it. If the directory a handle names
/// was moved away and replaced meanwhile, the call fails with `ENOENT`.
#[derive(Debug)]
pub struct DirHandle {
    node: Arc<crate::dirfd::Node>,
    authz: Arc<Authz>,
}

impl DirHandle {
    /// Where the directory is, absolute, as the policy sees it. For messages an applet
    /// keeps its own spelling (the operand as typed, `fts_path`).
    ///
    /// api-0.68: built on demand from the root and the names (a handle no longer keeps a
    /// full path, which was O(depth²) memory in a deep walk), so it returns a `PathBuf`.
    pub fn path(&self) -> PathBuf {
        self.node.path()
    }

    fn child(&self, name: &OsStr, follow: bool) -> io::Result<DirHandle> {
        let d = self.node.with(|d| {
            if follow {
                d.open_dir_at_following(name)
            } else {
                d.open_dir_at(name)
            }
        })?;
        Ok(self.child_from(d, name, follow, false))
    }

    fn child_from(
        &self,
        d: gvnix_sys::DirFd,
        name: &OsStr,
        follow: bool,
        enter: bool,
    ) -> DirHandle {
        DirHandle {
            node: crate::dirfd::Node::new(
                d,
                crate::dirfd::Origin::Child {
                    parent: self.node.clone(),
                    name: name.to_os_string(),
                    follow,
                    enter,
                },
                false, // a child's exactness comes from its parent and `follow`
            ),
            authz: self.authz.clone(),
        }
    }

    /// Enters a subdirectory to work in it, not to list it (api-0.151): needs search
    /// permission only, as `chdir` does. [`DirHandle::entries`] may fail on the result. No
    /// class is checked here: every operation in the directory is, with its own path.
    pub fn enter_dir_at(&self, name: &OsStr, follow: bool) -> io::Result<DirHandle> {
        let d = self.node.with(|d| d.enter_dir_at(name, follow))?;
        Ok(self.child_from(d, name, follow, true))
    }

    /// Enters the directory this one is in, its `..` (api-0.156), whatever leads to it by
    /// name now. An error of kind `NotFound` when it is not the one its path says: the policy
    /// goes by the path.
    pub fn enter_parent(&self) -> io::Result<DirHandle> {
        let d = self.node.with(|d| d.enter_parent())?;
        let here = self.path();
        let up = match here.parent() {
            _ if !self.node.exact() => fs::canonicalize(here.join(".."))?,
            Some(up) => up.to_path_buf(),
            None => here,
        };
        if gvnix_sys::enter_dir(&up, false)?.stat()?.identity() != d.stat()?.identity() {
            return Err(io::Error::from_raw_os_error(ENOENT));
        }
        let origin = crate::dirfd::Origin::Root {
            path: up.clone(),
            follow: false,
            shown: up,
            enter: true,
        };
        Ok(DirHandle {
            node: crate::dirfd::Node::new(d, origin, true),
            authz: self.authz.clone(),
        })
    }

    fn check(&self, name: &OsStr, class: ActionClass) -> io::Result<()> {
        self.check_as(name, class, class != ActionClass::Delete)
    }

    /// `follows`: whether the operation goes through `name` when it is a symbolic link
    /// (reading a link's target does not; neither does Delete).
    fn check_as(&self, name: &OsStr, class: ActionClass, follows: bool) -> io::Result<()> {
        // the path is built only for a policy that can refuse (`Authz::checks_paths`)
        if !self.authz.checks_paths() {
            return Ok(());
        }
        let p = self.path().join(name);
        // api-0.69: where this handle is, is known (`Node::exact`). Unless the entry is a
        // link the operation follows (every class but Delete, as `scope_path` treats
        // it), `p` is where the operation lands, and the policy need not resolve it
        // again. Anything that is not a single plain name goes the long way.
        let single = {
            let mut c = Path::new(name).components();
            matches!(
                (c.next(), c.next()),
                (Some(std::path::Component::Normal(_)), None)
            )
        };
        let followed_link = follows
            && self
                .node
                .with(|d| d.stat_at(name, false))
                .is_ok_and(|m| m.kind == FileKind::Symlink);
        let r = if single && self.node.exact() && !followed_link {
            self.authz.check_resolved_path(&p, class)
        } else {
            self.authz.check_path(&p, class)
        };
        r.map_err(denied)?;
        // A rule may name the place through a link. By path, a name that does not exist yet is
        // compared as it was typed; so it is here, too (api-0.153).
        match self.node.path_as_given() {
            Some(q) => self.authz.check_path(&q.join(name), class).map_err(denied),
            None => Ok(()),
        }
    }

    /// Whether the file system keeps what it is told of its files (api-0.153): their owner,
    /// this system's time and one inode number. Network and FUSE file systems may not.
    pub fn is_local(&self) -> bool {
        self.node.with(|d| Ok(d.is_local())).unwrap_or(false)
    }

    /// The directory's own metadata (`fstat`).
    pub fn metadata(&self) -> io::Result<FileMeta> {
        self.node.with(|d| d.stat())
    }

    /// The entries without `.` and `..`, in the order the file system returns them, with
    /// `d_type`/`d_ino` where the platform has them, and the error that ended the
    /// listing early, if any (with the entries read before it).
    pub fn entries(&self) -> (Vec<DirEntry>, Option<io::Error>) {
        self.listing(false)
    }

    /// [`DirHandle::entries`] with `.` and `..` in the places the file system lists them
    /// (api-0.73; `ls -f`/`-U -a`).
    pub fn entries_with_dots(&self) -> (Vec<DirEntry>, Option<io::Error>) {
        self.listing(true)
    }

    fn listing(&self, dots: bool) -> (Vec<DirEntry>, Option<io::Error>) {
        let (v, e) = match self.node.with(|d| {
            Ok(if dots {
                d.entries_with_dots()
            } else {
                d.entries()
            })
        }) {
            Ok(r) => r,
            Err(e) => (Vec::new(), Some(e)),
        };
        (
            v.into_iter()
                .map(|r| DirEntry {
                    name: r.name,
                    kind: r.kind,
                    inode: r.inode,
                })
                .collect(),
            e,
        )
    }

    /// An entry's metadata; `follow == false` describes a link itself. `name` is one
    /// component (no `/`, not `.` or `..`): anything else is `EINVAL`.
    pub fn metadata_at(&self, name: &OsStr, follow: bool) -> io::Result<FileMeta> {
        self.check(name, ActionClass::Read)?;
        self.node.with(|d| d.stat_at(name, follow))
    }

    /// Makes `c`'s child start in this directory, by descriptor (api-0.74; for
    /// [`crate::RunCtx::spawn_external_at`]).
    pub(crate) fn set_child_cwd(&self, c: &mut std::process::Command) -> io::Result<()> {
        self.node.with(|d| d.set_child_cwd(c))
    }

    /// The target of the symbolic link `name` (`readlinkat`, api-0.73); `EINVAL` when it
    /// is not a link. Read is checked on the link itself.
    pub fn read_link_at(&self, name: &OsStr) -> io::Result<OsString> {
        self.check_as(name, ActionClass::Read, false)?;
        self.node.with(|d| d.read_link_at(name))
    }

    /// Enters a subdirectory. A symbolic link is refused (`ELOOP` or `ENOTDIR`), so the
    /// handle is always the directory the listing named.
    pub fn open_dir_at(&self, name: &OsStr) -> io::Result<DirHandle> {
        self.check(name, ActionClass::Read)?;
        self.child(name, false)
    }

    /// Enters a subdirectory and follows it if it is a symbolic link (api-0.56): `fts`'s
    /// `FTS_LOGICAL` (`-L`) and `FTS_COMFOLLOW` (`-H`). Only the entry itself is followed;
    /// the name is resolved relative to this handle, so a swapped parent cannot redirect
    /// it. A walk that does not follow links uses [`DirHandle::open_dir_at`]. Read is
    /// checked against the link's target, as for [`AuthFs::open_dir`].
    pub fn open_dir_at_following(&self, name: &OsStr) -> io::Result<DirHandle> {
        self.check(name, ActionClass::Read)?;
        self.child(name, true)
    }

    /// Changes an entry's owner and group (api-0.56, `chown -R`); `None` leaves that id
    /// alone. `follow == false` changes a symbolic link itself (`lchown`), and `true`
    /// changes what it points to. The name is resolved relative to the handle, so a
    /// directory swapped for a link above the entry cannot redirect the change, which
    /// [`AuthFs::set_owner`] on the joined path can. Recursive owner changers must use
    /// it. Admin is checked, as for [`AuthFs::set_owner`].
    pub fn set_owner_at(
        &self,
        name: &OsStr,
        uid: Option<u32>,
        gid: Option<u32>,
        follow: bool,
    ) -> io::Result<()> {
        self.check(name, ActionClass::Admin)?;
        self.node.with(|d| d.set_owner_at(name, uid, gid, follow))
    }

    /// Whether the effective user may read, write or execute an entry (`faccessat` with
    /// `AT_EACCESS`, api-0.87, rm's CONTRACT_REQUEST §4: GNU rm's write-protected question,
    /// for a name a walk holds, past `PATH_MAX`). The error says why not. Read is checked.
    pub fn access_at(&self, name: &OsStr, a: Access) -> io::Result<()> {
        self.check(name, ActionClass::Read)?;
        self.node.with(|d| d.access_at(name, a))
    }

    /// Creates a subdirectory (`mkdirat`; `mode` before the umask). Write is checked.
    pub fn create_dir_at(&self, name: &OsStr, mode: Mode) -> io::Result<()> {
        self.check(name, ActionClass::Write)?;
        self.node.with(|d| d.mkdir_at(name, mode))
    }

    /// Removes an entry: `unlinkat`, with `AT_REMOVEDIR` when `dir`. Delete is checked.
    pub fn remove_at(&self, name: &OsStr, dir: bool) -> io::Result<()> {
        self.check(name, ActionClass::Delete)?;
        self.node.with(|d| d.unlink_at(name, dir))
    }

    /// Sets an entry's permission bits, setuid/setgid/sticky included (api-0.55,
    /// `chmod -R`). It never goes through a symbolic link: a link is refused, with
    /// `EOPNOTSUPP` on Linux or `ELOOP` elsewhere, and is left unchanged. A tree walk that
    /// changes modes by path instead can be redirected out of the tree by a directory
    /// swapped for a link. Admin is checked, as for [`AuthFs::set_mode`].
    pub fn set_mode_at(&self, name: &OsStr, mode: Mode) -> io::Result<()> {
        self.check(name, ActionClass::Admin)?;
        self.node.with(|d| d.set_mode_at(name, mode))
    }

    /// The directory's own extended attributes (api-0.152), as [`ReadHandle::xattrs`]. Not
    /// on a directory only entered ([`DirHandle::enter_dir_at`]).
    pub fn xattrs(&self) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        self.check_self(ActionClass::Read)?;
        self.node.with(|d| d.xattrs())
    }

    /// Sets one of them (api-0.152). Admin is checked, as for [`WriteHandle::set_xattr`].
    pub fn set_xattr(&self, name: &[u8], value: &[u8]) -> io::Result<()> {
        self.check_self(ActionClass::Admin)?;
        self.node.with(|d| d.set_xattr(name, value))
    }

    /// Changes the directory's own owner and group (api-0.153): the directory this handle
    /// holds, whatever has its name by now. Admin is checked. Not on a directory only entered.
    pub fn set_owner(&self, uid: Option<u32>, gid: Option<u32>) -> io::Result<()> {
        self.check_self(ActionClass::Admin)?;
        self.node.with(|d| d.set_owner(uid, gid))
    }

    /// Its own permission bits (api-0.153). Admin is checked.
    pub fn set_mode(&self, mode: Mode) -> io::Result<()> {
        self.check_self(ActionClass::Admin)?;
        self.node.with(|d| d.set_mode(mode))
    }

    /// Its own times (api-0.153). Write is checked.
    pub fn set_times(&self, atime: SetTime, mtime: SetTime) -> io::Result<()> {
        self.check_self(ActionClass::Write)?;
        self.node.with(|d| d.set_times(atime, mtime))
    }

    /// Holds the directory itself for changes: [`Pinned`] (api-0.154), also one only entered.
    /// Read is checked.
    pub fn pin(&self) -> io::Result<Pinned> {
        self.check_self(ActionClass::Read)?;
        Ok(Pinned {
            pin: self.node.with(|d| d.pin())?,
            path: self.path(),
            authz: self.authz.clone(),
        })
    }

    fn check_self(&self, class: ActionClass) -> io::Result<()> {
        if !self.authz.checks_paths() {
            return Ok(());
        }
        self.authz.check_path(&self.path(), class).map_err(denied)
    }

    // Creating, opening and renaming by handle (api-0.151). A tree copied by path can be
    // redirected by a directory swapped for a link above the entry, GNU's cp, mv and
    // install included. Copied with one handle per level it cannot.

    /// Opens an entry for reading. `follow == false` refuses a symbolic link (`ELOOP`).
    /// Read is checked.
    pub fn open_read_at(&self, name: &OsStr, follow: bool) -> io::Result<ReadHandle> {
        self.check_as(name, ActionClass::Read, follow)?;
        Ok(ReadHandle {
            f: self.node.with(|d| d.open_read_at(name, follow))?,
        })
    }

    /// Opens an entry for writing, as [`AuthFs::open_write`] does by path (its test hook
    /// included). `follow == false` refuses a symbolic link (`ELOOP`); `o.exclusive`
    /// refuses whatever is there. Without `o.mode` a new file gets `0666`. Write is
    /// checked.
    pub fn open_write_at(
        &self,
        name: &OsStr,
        o: WriteOpts,
        follow: bool,
    ) -> io::Result<WriteHandle> {
        self.check_as(name, ActionClass::Write, follow)?;
        if (o.create || o.exclusive)
            && let Some(budget) = test_file_budget()
            && (o.exclusive || self.node.with(|d| d.stat_at(name, false)).is_err())
            && !budget.take()
        {
            return Err(gvnix_sys::quota_exceeded());
        }
        let how = gvnix_sys::OpenAt {
            create: o.create,
            exclusive: o.exclusive,
            truncate: o.truncate,
            append: o.append,
            mode: o.mode.unwrap_or(0o666),
        };
        Ok(WriteHandle {
            f: self.node.with(|d| d.open_write_at(name, how, follow))?,
            path: self.path().join(name),
            authz: self.authz.clone(),
        })
    }

    /// Renames the entry `from` to `to` in the directory `dir` (which may be this one).
    /// Neither name is followed. Delete is checked on `from`, Write on `to`, as for
    /// [`AuthFs::rename`].
    pub fn rename_at(&self, from: &OsStr, dir: &DirHandle, to: &OsStr) -> io::Result<()> {
        self.check(from, ActionClass::Delete)?;
        dir.check_as(to, ActionClass::Write, false)?;
        // a descriptor of our own: two locked handles could wait for each other
        let here = self.node.with(|d| d.try_clone())?;
        dir.node.with(|d| here.rename_to(from, d, to))
    }

    /// Gives the entry `from` the further name `to` in the directory `dir` (`linkat`). A
    /// symbolic link at `from` is linked itself, not followed. Read is checked on `from`,
    /// Write on `to`, as for [`AuthFs::hard_link`].
    pub fn hard_link_at(&self, from: &OsStr, dir: &DirHandle, to: &OsStr) -> io::Result<()> {
        self.check_as(from, ActionClass::Read, false)?;
        dir.check_as(to, ActionClass::Write, false)?;
        let here = self.node.with(|d| d.try_clone())?;
        dir.node.with(|d| here.link_to(from, d, to))
    }

    /// Makes the symbolic link `name`; `target` is stored as given. Write is checked.
    pub fn symlink_at(&self, target: &Path, name: &OsStr, kind: LinkKind) -> io::Result<()> {
        self.check_as(name, ActionClass::Write, false)?;
        self.node.with(|d| d.symlink_at(target, name, kind))
    }

    /// Makes a FIFO, a socket or a device, as [`AuthFs::mknod`]. Write is checked.
    pub fn mknod_at(&self, name: &OsStr, kind: FileKind, mode: Mode, rdev: u64) -> io::Result<()> {
        self.check_as(name, ActionClass::Write, false)?;
        self.node.with(|d| d.mknod_at(name, kind, mode, rdev))
    }

    /// Sets an entry's times, as [`AuthFs::set_times_to`]; `follow == false` changes a link
    /// itself. The same class is checked.
    pub fn set_times_at(
        &self,
        name: &OsStr,
        atime: SetTime,
        mtime: SetTime,
        follow: bool,
    ) -> io::Result<()> {
        self.check_as(name, ActionClass::Write, follow)?;
        self.node
            .with(|d| d.set_times_at(name, atime, mtime, follow))
    }
}

/// One entry, reached through an open directory when there is one and by path otherwise
/// (api-0.151), from [`AuthFs::at`]. An applet that sometimes has a handle on the
/// destination's directory (`install -D`, `cp -R`) says each operation once.
#[derive(Clone, Copy, Debug)]
pub struct At<'a> {
    fs: &'a AuthFs,
    dir: Option<(&'a DirHandle, &'a OsStr)>,
    path: &'a Path,
}

/// Another user put something else at a name between two steps.
fn replaced() -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        "it was replaced while it was being made",
    )
}

/// One entry held for changes to its owner, mode and times (api-0.153), from [`At::pin`]
/// or one of the calls that make an entry and hold it. They land on the entry that was held,
/// whatever has its name by then. (Systems without `O_PATH`: the name is compared with what
/// was held before each change. Windows: by path.)
#[derive(Debug)]
pub struct Pinned {
    pin: gvnix_sys::Pin,
    path: PathBuf,
    authz: Arc<Authz>,
}

impl Pinned {
    pub fn metadata(&self) -> io::Result<FileMeta> {
        self.pin.stat()
    }

    fn check(&self, class: ActionClass) -> io::Result<()> {
        self.authz.check_path(&self.path, class).map_err(denied)
    }

    /// Admin is checked; a symbolic link's own owner is changed.
    pub fn set_owner(&self, uid: Option<u32>, gid: Option<u32>) -> io::Result<()> {
        self.check(ActionClass::Admin)?;
        self.pin.set_owner(uid, gid)
    }

    /// Admin is checked; a symbolic link is refused.
    pub fn set_mode(&self, mode: Mode) -> io::Result<()> {
        self.check(ActionClass::Admin)?;
        self.pin.set_mode(mode)
    }

    /// Write is checked.
    pub fn set_times(&self, atime: SetTime, mtime: SetTime) -> io::Result<()> {
        self.check(ActionClass::Write)?;
        self.pin.set_times(atime, mtime)
    }

    /// Gives what is held, not a directory, the further name `to` (api-0.154). Read is checked
    /// here, Write on `to`.
    pub fn hard_link_to(&self, to: &At) -> io::Result<()> {
        self.check(ActionClass::Read)?;
        match to.dir {
            Some((d, n)) => {
                d.check_as(n, ActionClass::Write, false)?;
                d.node.with(|d| self.pin.link(Some(d), Path::new(n)))
            }
            None => {
                let t = to.fs.check(to.path, ActionClass::Write)?;
                self.pin.link(None, &t)
            }
        }
    }

    /// Sets an extended attribute, never through a link (api-0.154). Admin is checked.
    pub fn set_xattr(&self, name: &[u8], value: &[u8]) -> io::Result<()> {
        self.check(ActionClass::Admin)?;
        self.pin.set_xattr(name, value)
    }

    /// `d`, opened by the name of this entry, if it is this entry.
    pub fn holds(&self, d: DirHandle) -> io::Result<DirHandle> {
        if d.metadata()?.identity() != self.metadata()?.identity() {
            return Err(replaced());
        }
        Ok(d)
    }
}

impl<'a> At<'a> {
    /// Holds the entry (a link itself) for changes: [`Pinned`]. Read is checked.
    pub fn pin(&self) -> io::Result<Pinned> {
        self.pin_as(false)
    }

    /// The same for what a link at the entry leads to (api-0.154).
    pub fn pin_following(&self) -> io::Result<Pinned> {
        self.pin_as(true)
    }

    fn pin_as(&self, follow: bool) -> io::Result<Pinned> {
        let (pin, path, authz) = match self.dir {
            Some((d, n)) => {
                d.check_as(n, ActionClass::Read, follow)?;
                let pin = d.node.with(|d| d.pin_at(n, follow))?;
                (pin, d.path().join(n), &d.authz)
            }
            None => {
                let abs = self.fs.check(self.path, ActionClass::Read)?;
                (gvnix_sys::pin(&abs, follow)?, abs, &self.fs.authz)
            }
        };
        Ok(Pinned {
            pin,
            path,
            authz: authz.clone(),
        })
    }

    /// Makes the entry with `make` and holds it. Between the two another user may have put
    /// something else at the name, so what is held must be of the `kind` made, and on a local
    /// file system born since and ours (or `owner`'s, when a second run of the same command may
    /// have given it away already). Anything else is an error of kind `NotFound`, which making
    /// an entry does not give when there is something at the name.
    fn made(
        &self,
        kind: FileKind,
        owner: Option<u32>,
        make: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<Pinned> {
        let since = gvnix_sys::file_clock();
        make()?;
        let p = self.pin()?;
        let m = p.metadata()?;
        let ours = || {
            let owner = match (m.uid, gvnix_sys::euid()) {
                (Some(a), Some(b)) => a == b || Some(a) == owner,
                _ => true,
            };
            let born = match (m.btime, since) {
                // a birth time in whole seconds is compared in seconds
                (Some(b), Some(s)) if b % 1_000_000_000 == 0 => b >= s - s % 1_000_000_000,
                (Some(b), Some(s)) => b >= s - 1_000,
                _ => true,
            };
            owner && born
        };
        if (kind != FileKind::Other && m.kind != kind) || (p.pin.is_local() && !ours()) {
            return Err(replaced());
        }
        Ok(p)
    }

    /// [`At::create_dir`], and the new directory held (api-0.153).
    pub fn create_dir_pinned(&self, mode: Mode) -> io::Result<Pinned> {
        self.made(FileKind::Dir, None, || self.create_dir(mode))
    }

    /// The same with `mode` as it is, without the umask, as GNU's `install` makes directories
    /// (its umask is 0). A default ACL and the setgid bit of the parent work as usual. `owner`:
    /// whom the directory is about to be given to. Write is checked.
    pub fn create_dir_exact(&self, mode: Mode, owner: Option<u32>) -> io::Result<Pinned> {
        let p = self.made(FileKind::Dir, owner, || self.create_dir(mode))?;
        // Not by setting the umask: it is the whole process's, and other stages make files.
        let umask = gvnix_sys::sys().umask();
        let got = p.metadata()?.mode.unwrap_or(mode);
        if mode & umask & 0o777 != 0
            && got & 0o777 == mode & !umask & 0o777
            && !p.pin.has_default_acl()
        {
            p.pin.set_mode(mode | (got & 0o7000))?;
        }
        Ok(p)
    }

    /// Whether the effective user may do `a` with the entry: [`AuthFs::access`] (api-0.153).
    pub fn access(&self, a: Access) -> bool {
        match self.dir {
            Some((d, n)) => d.access_at(n, a).is_ok(),
            None => self.fs.access(self.path, a),
        }
    }

    /// [`At::mknod`], and the new entry held (api-0.153).
    pub fn mknod_pinned(&self, kind: FileKind, mode: Mode, rdev: u64) -> io::Result<Pinned> {
        self.made(kind, None, || self.mknod(kind, mode, rdev))
    }

    /// [`At::symlink`], and the new link held (api-0.153).
    pub fn symlink_pinned(&self, target: &Path, kind: LinkKind) -> io::Result<Pinned> {
        self.made(FileKind::Symlink, None, || self.symlink(target, kind))
    }

    /// The path as given, for messages.
    pub fn path(&self) -> &'a Path {
        self.path
    }

    /// Whether operations go through the open directory.
    pub fn by_handle(&self) -> bool {
        self.dir.is_some()
    }

    pub fn metadata(&self, follow: bool) -> io::Result<FileMeta> {
        match self.dir {
            Some((d, n)) => d.metadata_at(n, follow),
            None => self.fs.metadata(self.path, follow),
        }
    }

    pub fn open_read(&self) -> io::Result<ReadHandle> {
        match self.dir {
            Some((d, n)) => d.open_read_at(n, true),
            None => self.fs.open_read(self.path),
        }
    }

    /// [`AuthFs::open_read_nofollow`] (api-0.152).
    pub fn open_read_nofollow(&self) -> io::Result<ReadHandle> {
        match self.dir {
            Some((d, n)) => d.open_read_at(n, false),
            None => self.fs.open_read_nofollow(self.path),
        }
    }

    /// Opens the entry, which was a plain file a moment ago (api-0.172): a FIFO that took its
    /// name is opened, too, without waiting for a writer. Look at [`ReadHandle::metadata`]
    /// before reading. `follow == false` refuses a symbolic link.
    pub fn open_read_ready(&self, follow: bool) -> io::Result<ReadHandle> {
        let f = match self.dir {
            Some((d, n)) => {
                d.check_as(n, ActionClass::Read, follow)?;
                d.node.with(|d| d.open_read_ready_at(n, follow))?
            }
            None => {
                let abs = self.fs.check(self.path, ActionClass::Read)?;
                gvnix_sys::open_read_ready(&abs, follow)?
            }
        };
        Ok(ReadHandle { f })
    }

    /// Opens the entry, a directory, for a walk (api-0.152); a link is refused.
    pub fn open_dir(&self) -> io::Result<DirHandle> {
        match self.dir {
            Some((d, n)) => d.open_dir_at(n),
            None => self.fs.open_dir(self.path, false),
        }
    }

    /// [`At::open_dir`] through a link at the entry (api-0.154).
    pub fn open_dir_following(&self) -> io::Result<DirHandle> {
        match self.dir {
            Some((d, n)) => d.open_dir_at_following(n),
            None => self.fs.open_dir(self.path, true),
        }
    }

    /// Gives the entry the further name `to` (api-0.154): [`AuthFs::hard_link`], with either
    /// end by handle or by path. `follow`: a link here is followed, not named itself. Read is
    /// checked here, Write on `to`.
    pub fn hard_link_to(&self, to: &At, follow: bool) -> io::Result<()> {
        let from_abs;
        let from_dir;
        let (dir, from) = match self.dir {
            Some((d, n)) => {
                d.check_as(n, ActionClass::Read, follow)?;
                // a descriptor of our own: two locked handles could wait for each other
                from_dir = d.node.with(|d| d.try_clone())?;
                (Some(&from_dir), Path::new(n))
            }
            None => {
                from_abs = self.fs.check(self.path, ActionClass::Read)?;
                (None, from_abs.as_path())
            }
        };
        match to.dir {
            Some((d, n)) => {
                d.check_as(n, ActionClass::Write, false)?;
                d.node
                    .with(|d| gvnix_sys::link(dir, from, Some(d), Path::new(n), follow))
            }
            None => {
                let t = to.fs.check(to.path, ActionClass::Write)?;
                gvnix_sys::link(dir, from, None, &t, follow)
            }
        }
    }

    /// The target of the entry, a symbolic link (api-0.152).
    pub fn read_link(&self) -> io::Result<PathBuf> {
        match self.dir {
            Some((d, n)) => d.read_link_at(n).map(PathBuf::from),
            None => self.fs.read_link(self.path),
        }
    }

    /// Makes the entry a symbolic link; `target` is stored as given (api-0.152).
    pub fn symlink(&self, target: &Path, kind: LinkKind) -> io::Result<()> {
        match self.dir {
            Some((d, n)) => d.symlink_at(target, n, kind),
            None => self.fs.symlink(target, self.path, kind),
        }
    }

    /// Makes the entry a FIFO, a socket or a device (api-0.152): [`AuthFs::mknod`].
    pub fn mknod(&self, kind: FileKind, mode: Mode, rdev: u64) -> io::Result<()> {
        match self.dir {
            Some((d, n)) => d.mknod_at(n, kind, mode, rdev),
            None => self.fs.mknod(self.path, kind, mode, rdev),
        }
    }

    /// Removes the entry, an empty directory (api-0.152).
    pub fn remove_dir(&self) -> io::Result<()> {
        match self.dir {
            Some((d, n)) => d.remove_at(n, true),
            None => self.fs.remove_dir(self.path),
        }
    }

    /// [`AuthFs::open_write`]: a link at the entry itself is followed unless `o.exclusive`.
    pub fn open_write(&self, o: WriteOpts) -> io::Result<WriteHandle> {
        match self.dir {
            Some((d, n)) => d.open_write_at(n, o, !o.exclusive),
            None => self.fs.open_write(self.path, o),
        }
    }

    /// Makes the entry a directory; `mode` before the umask.
    pub fn create_dir(&self, mode: Mode) -> io::Result<()> {
        match self.dir {
            Some((d, n)) => d.create_dir_at(n, mode),
            None => self.fs.create_dir(self.path, Some(mode), false),
        }
    }

    /// Enters the entry, a directory: [`DirHandle::enter_dir_at`].
    pub fn enter_dir(&self, follow: bool) -> io::Result<DirHandle> {
        match self.dir {
            Some((d, n)) => d.enter_dir_at(n, follow),
            None => self.fs.enter_dir(self.path, follow),
        }
    }

    pub fn remove_file(&self) -> io::Result<()> {
        match self.dir {
            Some((d, n)) => d.remove_at(n, false),
            None => self.fs.remove_file(self.path),
        }
    }

    /// Renames the entry to `name` in its own directory (a backup).
    pub fn rename_in_place(&self, name: &OsStr) -> io::Result<()> {
        match self.dir {
            Some((d, n)) => d.rename_at(n, d, name),
            None => self.fs.rename(self.path, &self.path.with_file_name(name)),
        }
    }

    /// Never through a link: [`DirHandle::set_mode_at`].
    pub fn set_mode(&self, mode: Mode) -> io::Result<()> {
        match self.dir {
            Some((d, n)) => d.set_mode_at(n, mode),
            None => self.fs.set_mode(self.path, mode, false),
        }
    }

    pub fn set_owner(&self, uid: Option<u32>, gid: Option<u32>, follow: bool) -> io::Result<()> {
        match self.dir {
            Some((d, n)) => d.set_owner_at(n, uid, gid, follow),
            None => self.fs.set_owner(self.path, uid, gid, follow),
        }
    }

    pub fn set_times(&self, atime: SetTime, mtime: SetTime, follow: bool) -> io::Result<()> {
        match self.dir {
            Some((d, n)) => d.set_times_at(n, atime, mtime, follow),
            None => self.fs.set_times_to(self.path, atime, mtime, follow),
        }
    }
}

/// Permission bits (`0o755`) plus setuid/setgid/sticky.
pub type Mode = u32;

/// How [`AuthFs::open_write`] opens a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriteOpts {
    pub create: bool,
    pub append: bool,
    pub truncate: bool,
    /// Fail if the file exists (`O_EXCL`).
    pub exclusive: bool,
    /// Mode for a newly created file (subject to the umask).
    pub mode: Option<Mode>,
}

impl WriteOpts {
    /// `>`: create or truncate.
    pub fn truncate() -> WriteOpts {
        WriteOpts {
            create: true,
            truncate: true,
            ..WriteOpts::default()
        }
    }

    /// `>>`: create or append.
    pub fn append() -> WriteOpts {
        WriteOpts {
            create: true,
            append: true,
            ..WriteOpts::default()
        }
    }
}

/// A file opened for reading.
#[derive(Debug)]
pub struct ReadHandle {
    f: File,
}

impl ReadHandle {
    pub fn metadata(&self) -> io::Result<FileMeta> {
        gvnix_sys::sys().file_metadata(&self.f)
    }

    /// The open file's extended attributes (api-0.150): as [`AuthFs::xattrs`], of the file
    /// this handle reads and not of whatever has its name by now.
    pub fn xattrs(&self) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        gvnix_sys::file_xattrs(&self.f)
    }

    pub(crate) fn into_file(self) -> File {
        self.f
    }
}

impl Read for ReadHandle {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.f.read(b)
    }
}

/// For formats with their index at the end (api-0.170, `xz -l`). A pipe answers `ESPIPE`.
impl io::Seek for ReadHandle {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        self.f.seek(to)
    }
}

/// A file opened only to flush it (api-0.123, `sync FILE`): see [`AuthFs::open_for_sync`].
#[derive(Debug)]
pub struct SyncHandle {
    f: File,
}

impl SyncHandle {
    /// `fsync`: the file's data and metadata.
    pub fn sync_all(&self) -> io::Result<()> {
        self.f.sync_all()
    }

    /// `fdatasync`: the data, and only the metadata needed to read it (`sync -d`).
    pub fn sync_data(&self) -> io::Result<()> {
        self.f.sync_data()
    }

    /// `syncfs`: the whole file system that holds the file (`sync -f`).
    pub fn sync_file_system(&self) -> io::Result<()> {
        gvnix_sys::sync_file_system(&self.f)
    }
}

/// Packs a major and a minor number into a device number (`makedev()`, api-0.123, mknod):
/// the `rdev` of [`AuthFs::mknod`]. `None` where the platform has no device numbers or a
/// number does not fit.
pub fn makedev(major: u64, minor: u64) -> Option<u64> {
    gvnix_sys::makedev(major, minor)
}

/// Flushes every file system's cached writes (`sync(2)`, api-0.123, `sync` with no
/// operand). Not a path operation: the applet's action says it.
pub fn sync_all_filesystems() {
    gvnix_sys::sync_all_filesystems()
}

/// A file opened for writing.
#[derive(Debug)]
pub struct WriteHandle {
    f: File,
    /// Where it was opened, for the policy ([`WriteHandle::set_mode`] is an Admin action).
    path: PathBuf,
    authz: Arc<Authz>,
}

impl WriteHandle {
    /// Closes the file and reports `close(2)`'s answer (api-0.87, mktemp's
    /// CONTRACT_REQUEST §1): a delayed write error (NFS, a quota) can surface only there.
    /// Dropping the handle closes it too and ignores that answer.
    pub fn close(self) -> io::Result<()> {
        gvnix_sys::close_file(self.f)
    }

    pub fn metadata(&self) -> io::Result<FileMeta> {
        gvnix_sys::sys().file_metadata(&self.f)
    }

    pub fn sync(&self) -> io::Result<()> {
        self.f.sync_all()
    }

    pub fn set_len(&self, n: u64) -> io::Result<()> {
        self.f.set_len(n)
    }

    fn check(&self, class: ActionClass) -> io::Result<()> {
        self.authz.check_path(&self.path, class).map_err(denied)
    }

    /// `fchmod` of the open file (api-0.79; Admin on the path it was opened by): whatever
    /// stands at the name by now, the file this handle wrote is the one that changes.
    pub fn set_mode(&self, m: Mode) -> io::Result<()> {
        self.check(ActionClass::Admin)?;
        gvnix_sys::set_file_mode(&self.f, m)
    }

    /// `fchown` of the open file (api-0.79; Admin); `None` leaves an id unchanged.
    pub fn set_owner(&self, uid: Option<u32>, gid: Option<u32>) -> io::Result<()> {
        self.check(ActionClass::Admin)?;
        gvnix_sys::set_file_owner(&self.f, uid, gid)
    }

    /// `fsetxattr` on the open file (api-0.150; Admin, as [`AuthFs::set_xattr`]).
    pub fn set_xattr(&self, name: &[u8], value: &[u8]) -> io::Result<()> {
        self.check(ActionClass::Admin)?;
        gvnix_sys::set_file_xattr(&self.f, name, value)
    }

    /// `futimens` of the open file (api-0.79; Write), ns since the epoch; `None` leaves a
    /// time unchanged.
    pub fn set_times(&self, atime: Option<i64>, mtime: Option<i64>) -> io::Result<()> {
        self.check(ActionClass::Write)?;
        gvnix_sys::set_file_times(&self.f, atime, mtime)
    }

    /// [`WriteHandle::set_times`] with "now" as a choice for either time (api-0.91):
    /// [`SetTime::Now`] is the system's clock (`UTIME_NOW`), which needs only write
    /// permission when both times are now.
    pub fn set_times_to(&self, atime: SetTime, mtime: SetTime) -> io::Result<()> {
        self.check(ActionClass::Write)?;
        gvnix_sys::set_file_times_to(&self.f, atime, mtime)
    }
}

/// Writing a file with holes (api-0.172): `tar` goes to where the next data is.
impl io::Seek for WriteHandle {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        self.f.seek(pos)
    }
}

impl Write for WriteHandle {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.f.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.f.flush()
    }
}

/// One directory entry (unsorted; `.` and `..` only from [`AuthFs::read_dir_all`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub name: OsString,
    /// From the directory listing when the platform provides it (no extra `stat`).
    pub kind: Option<FileKind>,
    /// `d_ino` from the listing, where the platform has one (only from `read_dir_all`).
    pub inode: Option<u64>,
}

/// Iterator over a directory (04 §4: entries as `OsString`, no sorting).
pub struct DirIter {
    inner: Inner,
}

#[cfg_attr(windows, allow(clippy::large_enum_variant))] // one per open directory
enum Inner {
    Std(fs::ReadDir),
    Raw(Box<dyn Iterator<Item = io::Result<gvnix_sys::RawDirEntry>>>),
}

impl std::fmt::Debug for DirIter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DirIter")
    }
}

impl Iterator for DirIter {
    type Item = io::Result<DirEntry>;

    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.inner {
            Inner::Raw(it) => Some(it.next()?.map(|e| DirEntry {
                name: e.name,
                kind: e.kind,
                inode: e.inode,
            })),
            Inner::Std(it) => {
                let e = match it.next()? {
                    Ok(e) => e,
                    Err(e) => return Some(Err(e)),
                };
                let kind = e.file_type().ok().map(|t| {
                    if t.is_symlink() {
                        FileKind::Symlink
                    } else if t.is_dir() {
                        FileKind::Dir
                    } else if t.is_file() {
                        FileKind::File
                    } else {
                        FileKind::Other
                    }
                });
                Some(Ok(DirEntry {
                    name: e.file_name(),
                    kind,
                    inode: None,
                }))
            }
        }
    }
}

/// File-system operations with authorization built in.
#[derive(Clone)]
pub struct AuthFs {
    cwd: PathBuf,
    authz: Arc<Authz>,
}

impl std::fmt::Debug for AuthFs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthFs").field("cwd", &self.cwd).finish()
    }
}

/// `ENOENT` (2 on Linux, macOS and the BSDs; `ERROR_FILE_NOT_FOUND` is 2 on Windows too).
const ENOENT: i32 = 2;

fn denied(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, msg)
}

impl AuthFs {
    pub(crate) fn new(cwd: PathBuf, authz: Arc<Authz>) -> AuthFs {
        AuthFs { cwd, authz }
    }

    /// The same directory under another authorization view (`RunCtx::fork`, api-0.148).
    pub(crate) fn with_authz(&self, authz: Arc<Authz>) -> AuthFs {
        AuthFs {
            cwd: self.cwd.clone(),
            authz,
        }
    }

    /// `p` resolved against the stage's working directory.
    pub fn resolve(&self, p: &Path) -> PathBuf {
        gvnix_sys::absolutize(&self.cwd, p)
    }

    pub(crate) fn check(&self, p: &Path, class: ActionClass) -> io::Result<PathBuf> {
        // api-0.63 (sha256sum's CONTRACT_REQUEST §1): an empty name is `ENOENT`, as
        // `open("")`, `stat("")` and `fopen("")` answer. Resolved, it would be the stage's
        // directory (`cwd.join("")`), and `cat ''` said `Is a directory`.
        if p.as_os_str().is_empty() {
            return Err(io::Error::from_raw_os_error(ENOENT));
        }
        let abs = self.resolve(p);
        self.authz.check_path(&abs, class).map_err(denied)?;
        Ok(abs)
    }

    pub fn metadata(&self, p: &Path, follow: bool) -> io::Result<FileMeta> {
        let abs = self.check(p, ActionClass::Read)?;
        gvnix_sys::sys().metadata(&abs, follow)
    }

    /// Whether the real user may read, write or execute `p` (`access(2)`, as
    /// `find -readable`). A path the policy does not let this stage read is `false`.
    pub fn access(&self, p: &Path, a: Access) -> bool {
        self.check_access(p, a).is_ok()
    }

    /// [`AuthFs::access`] with what it failed with (api-0.87, rm's CONTRACT_REQUEST §4):
    /// `EACCES` is "not allowed", anything else (`EROFS`, `ENOENT`, `ELOOP`) is the
    /// answer GNU reports instead of asking. A path the policy refuses is that refusal.
    pub fn check_access(&self, p: &Path, a: Access) -> io::Result<()> {
        let abs = self.check(p, ActionClass::Read)?;
        gvnix_sys::sys().access(&abs, a)
    }

    /// Creates a FIFO, character or block device, or socket at `p` (`mknod`, api-0.87,
    /// mv's CONTRACT_REQUEST §1: a copy across devices reproduces what the source is).
    /// `mode` is the permission bits (before the umask); `rdev` the device it stands for,
    /// 0 for a FIFO or socket. Another `kind` is `InvalidInput`. Write is checked.
    pub fn mknod(&self, p: &Path, kind: FileKind, mode: Mode, rdev: u64) -> io::Result<()> {
        let abs = self.check(p, ActionClass::Write)?;
        gvnix_sys::mknod(&abs, kind, mode, rdev)
    }

    /// Opens `p` only to flush it (api-0.123, `sync FILE`): read-only and non-blocking, as
    /// GNU's sync (a FIFO does not wait for a writer), write-only when reading is refused.
    /// Checked as Read: flushing changes no content.
    pub fn open_for_sync(&self, p: &Path) -> io::Result<SyncHandle> {
        let abs = self.check(p, ActionClass::Read)?;
        Ok(SyncHandle {
            f: gvnix_sys::open_for_sync(&abs)?,
        })
    }

    pub fn open_read(&self, p: &Path) -> io::Result<ReadHandle> {
        let abs = self.check(p, ActionClass::Read)?;
        Ok(ReadHandle {
            f: File::open(abs)?,
        })
    }

    /// [`AuthFs::open_read`] that refuses a symbolic link as the last component
    /// (`O_NOFOLLOW`, api-0.79). For a file already seen with `lstat`: compare
    /// [`ReadHandle::metadata`]'s identity with that answer, as GNU's `copy_reg` does, so a
    /// name replaced in between is not read in its place.
    pub fn open_read_nofollow(&self, p: &Path) -> io::Result<ReadHandle> {
        let abs = self.check(p, ActionClass::Read)?;
        Ok(ReadHandle {
            f: gvnix_sys::open_read_nofollow(&abs)?,
        })
    }

    /// Test hook (api-0.97): with `GVNIX_TEST_MAX_FILES=<n>` in the process environment, an
    /// open that would *create* a file once `n` have been created by this process fails
    /// with `EDQUOT` ("Disk quota exceeded", as a real quota would), so an argument that
    /// names an endless number of files (`split -n 18446744073709551615`) ends with a
    /// diagnostic instead of running until the edge suite's timeout, as stdout's 1 MiB cut
    /// ends an endless stream. Opening an existing file is never counted.
    pub fn open_write(&self, p: &Path, o: WriteOpts) -> io::Result<WriteHandle> {
        let abs = self.check(p, ActionClass::Write)?;
        if (o.create || o.exclusive)
            && let Some(budget) = test_file_budget()
            && (o.exclusive || fs::symlink_metadata(&abs).is_err())
            && !budget.take()
        {
            return Err(gvnix_sys::quota_exceeded());
        }
        let mut oo = OpenOptions::new();
        oo.write(true)
            .append(o.append)
            .truncate(o.truncate && !o.append);
        if o.exclusive {
            oo.create_new(true);
        } else {
            oo.create(o.create);
        }
        Ok(WriteHandle {
            f: gvnix_sys::open_write(&abs, &oo, o.mode)?,
            path: abs,
            authz: self.authz.clone(),
        })
    }

    /// A temporary file in `dir` that never has a name (api-0.128, sort's runs): nothing is
    /// left behind by any end of the process, a signal included. The writer and an
    /// independent reader of the same bytes. `Ok(None)` where the platform or the file
    /// system cannot (then make a named file with [`AuthFs::open_write`] and remove its
    /// name). Authorized as creating a file in `dir` (Write); counted by the
    /// `GVNIX_TEST_MAX_FILES` budget as [`AuthFs::open_write`] counts a created file.
    pub fn create_unnamed(
        &self,
        dir: &Path,
        mode: Mode,
    ) -> io::Result<Option<(WriteHandle, ReadHandle)>> {
        let abs = self.check(dir, ActionClass::Write)?;
        if let Some(budget) = test_file_budget()
            && !budget.take()
        {
            return Err(gvnix_sys::quota_exceeded());
        }
        Ok(gvnix_sys::open_tmpfile(&abs, mode)?.map(|(w, r)| {
            (
                WriteHandle {
                    f: w,
                    path: abs,
                    authz: self.authz.clone(),
                },
                ReadHandle { f: r },
            )
        }))
    }

    pub fn create_dir(&self, p: &Path, mode: Option<Mode>, parents: bool) -> io::Result<()> {
        let abs = self.check(p, ActionClass::Write)?;
        if !parents {
            return gvnix_sys::create_dir_mode(&abs, mode);
        }
        let mut cur = PathBuf::new();
        for c in abs.components() {
            cur.push(c);
            if cur.is_dir() {
                continue;
            }
            match gvnix_sys::create_dir_mode(&cur, mode) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && cur.is_dir() => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// The entry `path`, through `dir` when that is its directory's open handle
    /// (api-0.151). By path all the same when `path` does not end in a plain name (`d/`,
    /// `..`): what the slash means is the kernel's to say.
    pub fn at<'a>(&'a self, dir: Option<&'a DirHandle>, path: &'a Path) -> At<'a> {
        let plain = |n: &&OsStr| {
            let (p, n) = (path.as_os_str().as_encoded_bytes(), n.as_encoded_bytes());
            p.ends_with(n)
        };
        At {
            fs: self,
            dir: dir.and_then(|d| Some((d, path.file_name().filter(plain)?))),
            path,
        }
    }

    /// Opens directory `p` for a walk by handle (api-0.53): see [`DirHandle`]. Read is
    /// checked on `p`. `follow == false` refuses a symbolic link as the last component
    /// (`rm -r link` must not enter it); `true` follows it (`rm -r link/`).
    pub fn open_dir(&self, p: &Path, follow: bool) -> io::Result<DirHandle> {
        let abs = self.check(p, ActionClass::Read)?;
        let d = gvnix_sys::open_dir(&abs, follow)?;
        let h = self.root_handle(d, abs, follow, false);
        self.authz
            .check_path(&h.path(), ActionClass::Read)
            .map_err(denied)?;
        Ok(h)
    }

    /// [`DirHandle::enter_dir_at`] by path: a directory to work in, not to list
    /// (api-0.151). No class is checked here: every operation in it is.
    pub fn enter_dir(&self, p: &Path, follow: bool) -> io::Result<DirHandle> {
        if p.as_os_str().is_empty() {
            return Err(io::Error::from_raw_os_error(ENOENT)); // as `check`
        }
        let abs = self.resolve(p);
        let d = gvnix_sys::enter_dir(&abs, follow)?;
        Ok(self.root_handle(d, abs, follow, true))
    }

    fn root_handle(
        &self,
        d: gvnix_sys::DirFd,
        abs: PathBuf,
        follow: bool,
        enter: bool,
    ) -> DirHandle {
        // The policy compares where the directory really is: a link in the operand (`l/`,
        // or `a/l/b`, which the kernel resolves) must not make a path scope pass.
        // `l/` and `l/.` go through the link even when links are not to be followed
        let follow_name = follow
            || !abs.file_name().is_some_and(|n| {
                let p = abs.as_os_str().as_encoded_bytes();
                p.ends_with(n.as_encoded_bytes())
            });
        let resolved = match (follow_name, abs.parent(), abs.file_name()) {
            (false, Some(dir), Some(name)) => fs::canonicalize(dir).map(|d| d.join(name)),
            _ => fs::canonicalize(&abs),
        };
        // exact only when canonicalized: then nothing below needs resolving again
        let exact = resolved.is_ok();
        let origin = crate::dirfd::Origin::Root {
            shown: resolved.unwrap_or_else(|_| abs.clone()),
            path: abs,
            follow,
            enter,
        };
        DirHandle {
            node: crate::dirfd::Node::new(d, origin, exact),
            authz: self.authz.clone(),
        }
    }

    pub fn remove_file(&self, p: &Path) -> io::Result<()> {
        fs::remove_file(self.check(p, ActionClass::Delete)?)
    }

    pub fn remove_dir(&self, p: &Path) -> io::Result<()> {
        fs::remove_dir(self.check(p, ActionClass::Delete)?)
    }

    pub fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let f = self.check(from, ActionClass::Delete)?;
        let t = self.check(to, ActionClass::Write)?;
        gvnix_sys::rename(&f, &t)
    }

    /// [`AuthFs::rename`] of a path to an entry that may be in an open directory (api-0.153).
    pub fn rename_to(&self, from: &Path, to: At) -> io::Result<()> {
        let Some((d, n)) = to.dir else {
            return self.rename(from, to.path);
        };
        let f = self.check(from, ActionClass::Delete)?;
        d.check_as(n, ActionClass::Write, false)?;
        d.node.with(|d| gvnix_sys::rename_into(&f, d, n))
    }

    pub fn hard_link(&self, src: &Path, dst: &Path) -> io::Result<()> {
        let s = self.check(src, ActionClass::Read)?;
        let d = self.check(dst, ActionClass::Write)?;
        fs::hard_link(s, d)
    }

    /// `target` is stored as given (it is not resolved).
    pub fn symlink(&self, target: &Path, link: &Path, kind: LinkKind) -> io::Result<()> {
        let l = self.check(link, ActionClass::Write)?;
        gvnix_sys::symlink(target, &l, kind)
    }

    pub fn read_link(&self, p: &Path) -> io::Result<PathBuf> {
        fs::read_link(self.check(p, ActionClass::Read)?)
    }

    pub fn read_dir(&self, p: &Path) -> io::Result<DirIter> {
        Ok(DirIter {
            inner: Inner::Std(fs::read_dir(self.check(p, ActionClass::Read)?)?),
        })
    }

    /// Every entry, `.` and `..` included, in the order the file system returns them
    /// (`readdir`), with `d_type` and `d_ino` where the platform has them (`ls -f`, `-i`).
    pub fn read_dir_all(&self, p: &Path) -> io::Result<DirIter> {
        Ok(DirIter {
            inner: Inner::Raw(gvnix_sys::read_dir_raw(&self.check(p, ActionClass::Read)?)?),
        })
    }

    /// Times in ns since the epoch; `None` leaves that time unchanged.
    pub fn set_times(
        &self,
        p: &Path,
        atime: Option<i64>,
        mtime: Option<i64>,
        follow: bool,
    ) -> io::Result<()> {
        gvnix_sys::set_times(&self.check(p, ActionClass::Write)?, atime, mtime, follow)
    }

    /// [`AuthFs::set_times`] with "now" as a choice for either time (api-0.91, touch's
    /// review). GNU `touch f` asks the system for "now" (`futimens(fd, NULL)`), which
    /// works on a file the caller may write but does not own; an explicit instant, even
    /// the current one, is `EPERM` there. `ctx.now()` stays the clock for what the applet
    /// computes (`-d '+1 day'`); [`SetTime::Now`] is for "now" as it is written.
    pub fn set_times_to(
        &self,
        p: &Path,
        atime: SetTime,
        mtime: SetTime,
        follow: bool,
    ) -> io::Result<()> {
        gvnix_sys::set_times_to(&self.check(p, ActionClass::Write)?, atime, mtime, follow)
    }

    pub fn set_mode(&self, p: &Path, m: Mode, follow: bool) -> io::Result<()> {
        gvnix_sys::set_mode(&self.check(p, ActionClass::Admin)?, m, follow)
    }

    pub fn set_owner(
        &self,
        p: &Path,
        uid: Option<u32>,
        gid: Option<u32>,
        follow: bool,
    ) -> io::Result<()> {
        gvnix_sys::set_owner(&self.check(p, ActionClass::Admin)?, uid, gid, follow)
    }

    /// The extended attributes of `p` that the caller may read, `(name, value)` in the
    /// file system's order (api-0.90, cp's CONTRACT_REQUEST §2: `--preserve=xattr`).
    /// `follow: false` reads a symbolic link's own. `ENOTSUP` where the file system or the
    /// platform has none (Windows: `Unsupported`). Read is checked.
    pub fn xattrs(&self, p: &Path, follow: bool) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        gvnix_sys::xattrs(&self.check(p, ActionClass::Read)?, follow)
    }

    /// Sets extended attribute `name` of `p` to `value`, creating or replacing it
    /// (api-0.90). A `security.*` or `trusted.*` name usually needs privilege (`EPERM`),
    /// as for GNU `cp -a`, which reports nothing for those unless `--preserve=xattr` was
    /// given. Admin is checked, as for [`AuthFs::set_mode`].
    pub fn set_xattr(&self, p: &Path, name: &[u8], value: &[u8], follow: bool) -> io::Result<()> {
        gvnix_sys::set_xattr(&self.check(p, ActionClass::Admin)?, name, value, follow)
    }

    /// GNU's `canonicalize_filename_mode` with links followed (`readlink -f/-e/-m`,
    /// `realpath`): [`AuthFs::canonicalize_links`] with [`CanonLinks::Follow`].
    pub fn canonicalize(&self, p: &Path, mode: CanonMode) -> io::Result<PathBuf> {
        self.canonicalize_links(p, mode, CanonLinks::Follow)
    }

    /// GNU's `canonicalize_filename_mode` (gnulib `canonicalize.c`, api-0.47): the absolute
    /// form of `p` with GNU's answers and errnos (a trailing `/`, `/.` or `/..` needs a
    /// directory, a cycle is `ELOOP`, `""` is `ENOENT`). `p` is checked as a read.
    pub fn canonicalize_links(
        &self,
        p: &Path,
        mode: CanonMode,
        links: CanonLinks,
    ) -> io::Result<PathBuf> {
        if !p.as_os_str().is_empty() {
            self.check(p, ActionClass::Read)?;
        }
        gvnix_sys::canonicalize(&self.cwd, p, mode, links)
    }

    pub fn statfs(&self, p: &Path) -> io::Result<FsStats> {
        gvnix_sys::statfs(&self.check(p, ActionClass::Read)?)
    }
}

/// The `GVNIX_TEST_MAX_FILES` budget of [`AuthFs::open_write`] (api-0.97): read once per
/// process; unset, empty, 0 or invalid = no budget.
struct FileBudget {
    max: u64,
    used: std::sync::atomic::AtomicU64,
}

impl FileBudget {
    /// Takes one file from the budget; `false` once it is spent.
    fn take(&self) -> bool {
        use std::sync::atomic::Ordering;
        self.used
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |u| {
                (u < self.max).then_some(u + 1)
            })
            .is_ok()
    }
}

fn test_file_budget() -> Option<&'static FileBudget> {
    static B: std::sync::OnceLock<Option<FileBudget>> = std::sync::OnceLock::new();
    B.get_or_init(|| {
        std::env::var("GVNIX_TEST_MAX_FILES")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|n| *n > 0)
            .map(|max| FileBudget {
                max,
                used: std::sync::atomic::AtomicU64::new(0),
            })
    })
    .as_ref()
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    #[test]
    fn an_unnamed_file_leaves_nothing_in_its_directory_and_reads_while_written() {
        use std::io::{Read, Write};
        let d = tempfile::tempdir().unwrap();
        let fs = AuthFs::new(d.path().to_path_buf(), Arc::new(Authz::allow_all()));
        let Some((mut w, mut r)) = fs.create_unnamed(d.path(), 0o600).unwrap() else {
            return; // a file system without O_TMPFILE: the caller's fallback
        };
        // never a name: the directory is empty from the start
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
        w.write_all(b"run 1\n").unwrap();
        w.flush().unwrap();
        // the reader has its own offset: it reads from 0 while the writer is still open
        let mut got = String::new();
        r.read_to_string(&mut got).unwrap();
        assert_eq!(got, "run 1\n");
        drop((w, r));
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    use super::*;

    fn afs(dir: &Path, deny: bool) -> AuthFs {
        let authz = if deny {
            Authz::deny_all()
        } else {
            Authz::allow_all()
        };
        AuthFs::new(dir.to_path_buf(), Arc::new(authz))
    }

    #[test]
    fn relative_paths_resolve_against_cwd() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a"), b"hi").unwrap();
        let fs = afs(d.path(), false);
        let mut s = String::new();
        fs.open_read(Path::new("a"))
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        assert_eq!(s, "hi");
        assert_eq!(fs.metadata(Path::new("a"), true).unwrap().size, 2);
    }

    /// api-0.63: an empty name is ENOENT everywhere, not the stage's directory.
    #[test]
    fn an_empty_name_is_enoent() {
        let d = tempfile::tempdir().unwrap();
        let fs = afs(d.path(), false);
        let e = Path::new("");
        assert_eq!(fs.open_read(e).unwrap_err().raw_os_error(), Some(ENOENT));
        assert_eq!(
            fs.metadata(e, true).unwrap_err().raw_os_error(),
            Some(ENOENT)
        );
        assert!(!fs.access(e, Access::Read));
        let w = fs.open_write(e, WriteOpts::default());
        assert_eq!(w.unwrap_err().raw_os_error(), Some(ENOENT));
    }

    #[cfg(unix)]
    #[test]
    fn an_open_file_is_changed_whatever_its_name_is_now() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
        let d = tempfile::tempdir().unwrap();
        let (fs, at) = (afs(d.path(), false), |n: &str| d.path().join(n));
        std::fs::write(at("victim"), b"V").unwrap();
        std::fs::set_permissions(at("victim"), PermissionsExt::from_mode(0o600)).unwrap();
        let before = std::fs::metadata(at("victim")).unwrap();
        let new = WriteOpts {
            create: true,
            exclusive: true,
            mode: Some(0o600),
            ..WriteOpts::default()
        };
        let h = fs.open_write(Path::new("o"), new).unwrap();
        std::fs::rename(at("o"), at("moved")).unwrap();
        symlink("victim", at("o")).unwrap();
        h.set_mode(0o751).unwrap();
        h.set_times(Some(1_500_000_000_000_000_007), None).unwrap();
        h.set_owner(None, None).unwrap();
        let (m, v) = (
            std::fs::metadata(at("moved")).unwrap(),
            std::fs::metadata(at("victim")).unwrap(),
        );
        assert_eq!(m.mode() & 0o7777, 0o751);
        assert_eq!((m.atime(), m.atime_nsec()), (1_500_000_000, 7));
        assert_eq!(v.mode() & 0o7777, 0o600);
        assert_eq!(
            (v.atime(), v.mtime_nsec()),
            (before.atime(), before.mtime_nsec())
        );
        // the planted link is not opened either way
        assert!(fs.open_write(Path::new("o"), new).is_err());
        assert!(fs.open_read_nofollow(Path::new("o")).is_err());
        let r = fs.open_read_nofollow(Path::new("victim")).unwrap();
        assert_eq!(r.metadata().unwrap().size, 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_denied_policy_refuses_the_handle_calls() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("f"), b"x").unwrap();
        let f = std::fs::File::open(d.path().join("f")).unwrap();
        let h = WriteHandle {
            f,
            path: d.path().join("f"),
            authz: Arc::new(Authz::deny_all()),
        };
        for r in [
            h.set_mode(0o777),
            h.set_owner(Some(0), None),
            h.set_times(Some(0), None),
        ] {
            assert_eq!(r.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        }
        let fs = afs(d.path(), true);
        let e = fs.open_read_nofollow(Path::new("f")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn write_create_append_exclusive() {
        let d = tempfile::tempdir().unwrap();
        let fs = afs(d.path(), false);
        fs.open_write(Path::new("o"), WriteOpts::truncate())
            .unwrap()
            .write_all(b"1")
            .unwrap();
        fs.open_write(Path::new("o"), WriteOpts::append())
            .unwrap()
            .write_all(b"2")
            .unwrap();
        assert_eq!(std::fs::read(d.path().join("o")).unwrap(), b"12");
        let excl = WriteOpts {
            exclusive: true,
            ..WriteOpts::truncate()
        };
        assert_eq!(
            fs.open_write(Path::new("o"), excl).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
    }

    #[test]
    fn dirs_links_rename_remove() {
        let d = tempfile::tempdir().unwrap();
        let fs = afs(d.path(), false);
        fs.create_dir(Path::new("x/y/z"), None, true).unwrap();
        fs.create_dir(Path::new("x/y/z"), None, true).unwrap();
        assert!(fs.create_dir(Path::new("x"), None, false).is_err());
        fs.symlink(Path::new("x"), Path::new("l"), LinkKind::Dir)
            .unwrap();
        assert_eq!(fs.read_link(Path::new("l")).unwrap(), PathBuf::from("x"));
        let mut names: Vec<_> = fs
            .read_dir(Path::new("."))
            .unwrap()
            .map(|e| e.unwrap().name)
            .collect();
        names.sort();
        assert_eq!(names, vec![OsString::from("l"), OsString::from("x")]);
        fs.rename(Path::new("l"), Path::new("m")).unwrap();
        fs.remove_file(Path::new("m")).unwrap();
        fs.remove_dir(Path::new("x/y/z")).unwrap();
        assert!(!d.path().join("x/y/z").exists());
    }

    #[test]
    fn canonicalize_modes() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        let fs = afs(&root, false);
        std::fs::create_dir(root.join("a")).unwrap();
        fs.symlink(Path::new("a"), Path::new("la"), LinkKind::Dir)
            .unwrap();
        assert_eq!(
            fs.canonicalize(Path::new("la"), CanonMode::Existing)
                .unwrap(),
            root.join("a")
        );
        assert_eq!(
            fs.canonicalize(Path::new("la/new"), CanonMode::AllButLast)
                .unwrap(),
            root.join("a/new")
        );
        assert!(
            fs.canonicalize(Path::new("no/new"), CanonMode::AllButLast)
                .is_err()
        );
        assert_eq!(
            fs.canonicalize(Path::new("no/../x/y"), CanonMode::Missing)
                .unwrap(),
            root.join("x/y")
        );
        assert!(
            fs.canonicalize(Path::new("la/new"), CanonMode::Existing)
                .is_err()
        );
    }

    #[test]
    fn policy_is_checked_before_touching_disk() {
        let d = tempfile::tempdir().unwrap();
        let fs = afs(d.path(), true);
        let e = fs
            .open_write(Path::new("o"), WriteOpts::truncate())
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        assert!(e.to_string().contains("denied by policy"));
        assert!(!d.path().join("o").exists(), "nothing was created");
    }

    /// The attack rm's review demonstrated, made deterministic: a directory swapped for a
    /// link after the walk entered it. Removal through the handle stays in the directory
    /// that was entered, and the link's target is untouched.
    #[cfg(unix)]
    #[test]
    fn a_handle_is_not_redirected_by_a_swapped_directory() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::create_dir_all(p.join("t/a")).unwrap();
        std::fs::create_dir(p.join("victim")).unwrap();
        for n in ["f1", "f2"] {
            std::fs::write(p.join("t/a").join(n), b"x").unwrap();
            std::fs::write(p.join("victim").join(n), b"keep").unwrap();
        }
        let fs = afs(p, false);
        let t = fs.open_dir(Path::new("t"), false).unwrap();
        let a = t.open_dir_at(OsStr::new("a")).unwrap();
        let (names, err) = a.entries();
        assert!(err.is_none());
        assert_eq!(names.len(), 2);
        // the swap
        std::fs::rename(p.join("t/a"), p.join("held")).unwrap();
        std::os::unix::fs::symlink("../victim", p.join("t/a")).unwrap();
        for e in &names {
            a.remove_at(&e.name, false).unwrap();
        }
        assert_eq!(std::fs::read_dir(p.join("held")).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(p.join("victim")).unwrap().count(), 2);
        // and the link itself is never entered
        let e = t.open_dir_at(OsStr::new("a")).unwrap_err();
        assert!(
            matches!(
                e.raw_os_error(),
                Some(40) | Some(20) /* ELOOP, ENOTDIR on Linux */ | Some(62) /* ELOOP on macOS */
            ),
            "{e}"
        );
        assert_eq!(
            t.metadata_at(OsStr::new("a"), false).unwrap().kind,
            FileKind::Symlink
        );
        assert!(fs.open_dir(Path::new("t/a"), false).is_err());
        assert!(fs.open_dir(Path::new("t/a"), true).is_ok());
    }

    /// Names are single components: a handle cannot be used to reach outside itself.
    #[test]
    fn a_handle_takes_single_names_only() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("x")).unwrap();
        let h = afs(d.path(), false).open_dir(Path::new("."), true).unwrap();
        for bad in ["", ".", "..", "x/y", "../x"] {
            assert!(h.metadata_at(OsStr::new(bad), false).is_err(), "{bad:?}");
            assert!(h.remove_at(OsStr::new(bad), true).is_err(), "{bad:?}");
            assert!(h.open_dir_at(OsStr::new(bad)).is_err(), "{bad:?}");
        }
        assert!(d.path().join("x").is_dir());
    }

    /// Deeper than PATH_MAX: built and taken down by handle, which a path cannot do.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_handle_walk_goes_deeper_than_path_max() {
        let d = tempfile::tempdir().unwrap();
        let fs = afs(d.path(), false);
        let name = OsStr::new("level-directory-0123456789");
        let levels = 5000 / name.len() + 10;
        let mut stack = vec![fs.open_dir(Path::new("."), true).unwrap()];
        for _ in 0..levels {
            let top = stack.last().unwrap();
            top.create_dir_at(name, 0o700).unwrap();
            let next = top.open_dir_at(name).unwrap();
            stack.push(next);
        }
        assert!(stack.last().unwrap().path().as_os_str().len() > 4096);
        while stack.len() > 1 {
            stack.pop();
            stack.last().unwrap().remove_at(name, true).unwrap();
        }
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    /// api-0.151: every call that makes something lands in the directory that was opened,
    /// although its name is a link to another one by now.
    #[cfg(unix)]
    #[test]
    fn creating_by_handle_is_not_redirected_by_a_swapped_directory() {
        use std::io::{Read, Write};
        let t = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(t.path()).unwrap();
        for d in ["d", "victim"] {
            fs::create_dir(root.join(d)).unwrap();
        }
        fs::write(root.join("d/old"), "old").unwrap();
        fs::write(root.join("victim/old"), "theirs").unwrap();
        let fs_ = AuthFs::new(root.clone(), Arc::new(Authz::allow_all()));
        let d = fs_.open_dir(Path::new("d"), false).unwrap();
        fs::rename(root.join("d"), root.join("aside")).unwrap();
        std::os::unix::fs::symlink("victim", root.join("d")).unwrap();

        let new = WriteOpts {
            create: true,
            exclusive: true,
            mode: Some(0o600),
            ..WriteOpts::default()
        };
        let n = |s: &'static str| OsStr::new(s);
        let mut w = d.open_write_at(n("new"), new, false).unwrap();
        w.write_all(b"ours").unwrap();
        w.close().unwrap();
        let mut got = String::new();
        d.open_read_at(n("old"), false)
            .unwrap()
            .read_to_string(&mut got)
            .unwrap();
        assert_eq!(got, "old");
        d.symlink_at(Path::new("nowhere"), n("link"), LinkKind::File)
            .unwrap();
        d.mknod_at(n("fifo"), FileKind::Fifo, 0o600, 0).unwrap();
        d.hard_link_at(n("new"), &d, n("name2")).unwrap();
        d.rename_at(n("old"), &d, n("renamed")).unwrap();
        let at = SetTime::At { secs: 7, nanos: 9 };
        d.set_times_at(n("link"), at, at, false).unwrap();
        d.create_dir_at(n("sub"), 0o700).unwrap();
        let sub = d.open_dir_at(n("sub")).unwrap();
        d.rename_at(n("fifo"), &sub, n("fifo")).unwrap();

        let list = |p: &str| {
            let mut v: Vec<_> = fs::read_dir(root.join(p))
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            v.sort();
            v
        };
        assert_eq!(list("victim"), ["old"]);
        assert_eq!(fs::read(root.join("victim/old")).unwrap(), b"theirs");
        assert_eq!(list("aside"), ["link", "name2", "new", "renamed", "sub"]);
        assert_eq!(list("aside/sub"), ["fifo"]);
        let link = d.metadata_at(n("link"), false).unwrap();
        assert_eq!(link.kind, FileKind::Symlink);
        assert_eq!(link.mtime, Some(7_000_000_009));
        let mode = d.metadata_at(n("new"), false).unwrap().mode.unwrap();
        assert_eq!(mode & 0o777, 0o600);
    }

    /// api-0.151: a link at the name itself is refused unless the caller follows it, and an
    /// exclusive create refuses it always.
    #[cfg(unix)]
    #[test]
    fn a_link_at_the_name_is_followed_only_when_asked() {
        use std::io::Write;
        let t = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(t.path()).unwrap();
        fs::write(root.join("target"), "x").unwrap();
        std::os::unix::fs::symlink("target", root.join("l")).unwrap();
        let fs_ = AuthFs::new(root.clone(), Arc::new(Authz::allow_all()));
        let d = fs_.open_dir(Path::new("."), true).unwrap();
        let l = OsStr::new("l");
        assert!(d.open_read_at(l, false).is_err());
        assert!(d.open_read_at(l, true).is_ok());
        assert!(d.open_write_at(l, WriteOpts::truncate(), false).is_err());
        let excl = WriteOpts {
            exclusive: true,
            ..WriteOpts::default()
        };
        let e = d.open_write_at(l, excl, true).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(root.join("target")).unwrap(), b"x");
        d.open_write_at(l, WriteOpts::append(), true)
            .unwrap()
            .write_all(b"y")
            .unwrap();
        assert_eq!(fs::read(root.join("target")).unwrap(), b"xy");
        // one name only
        for bad in ["", ".", "..", "a/b"] {
            let e = d.open_read_at(OsStr::new(bad), true).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{bad:?}");
        }
    }

    /// api-0.151: a directory without read permission can be entered and worked in; a link is
    /// entered only when followed; and a scope holds for what is done inside.
    #[cfg(unix)]
    #[test]
    fn a_directory_is_entered_without_read_permission() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(t.path()).unwrap();
        fs::create_dir_all(root.join("d/sub")).unwrap();
        fs::create_dir(root.join("out")).unwrap();
        std::os::unix::fs::symlink("d", root.join("l")).unwrap();
        for d in ["d/sub", "d"] {
            fs::set_permissions(root.join(d), fs::Permissions::from_mode(0o300)).unwrap();
        }
        let fs_ = AuthFs::new(root.clone(), Arc::new(Authz::allow_all()));
        assert!(fs_.enter_dir(Path::new("l"), false).is_err());
        assert!(fs_.enter_dir(Path::new("l"), true).is_ok());
        let d = fs_.enter_dir(Path::new("d"), false).unwrap();
        let sub = d.enter_dir_at(OsStr::new("sub"), false).unwrap();
        sub.create_dir_at(OsStr::new("made"), 0o700).unwrap();
        assert!(root.join("d/sub/made").is_dir());
        // `..` is where the directory is, also when it was reached through a link
        std::os::unix::fs::symlink("d/sub", root.join("ls")).unwrap();
        let same = |h: DirHandle, p: &str| {
            assert_eq!(h.path(), root.join(p));
            let m = fs_.metadata(&root.join(p), true).unwrap();
            assert_eq!(h.metadata().unwrap().identity(), m.identity());
        };
        same(sub.enter_parent().unwrap(), "d");
        let top = fs_.enter_dir(Path::new("."), true).unwrap();
        let ls = top.enter_dir_at(OsStr::new("ls"), true).unwrap();
        same(ls.enter_parent().unwrap(), "d");
        let slash = fs_.enter_dir(Path::new("/"), true).unwrap();
        assert_eq!(slash.enter_parent().unwrap().path(), Path::new("/"));
        // and an error when something else has its place
        fs::rename(root.join("d/sub"), root.join("out/sub")).unwrap();
        let e = sub.enter_parent().unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        fs::rename(root.join("out/sub"), root.join("d/sub")).unwrap();
        let scoped = AuthFs::new(root.clone(), Arc::new(scoped_to(&root.join("d"))));
        let out = scoped.enter_dir(Path::new("out"), false).unwrap();
        let e = out.create_dir_at(OsStr::new("no"), 0o700).unwrap_err();
        assert!(e.to_string().contains("denied by policy"), "{e}");
        assert!(!root.join("out/no").exists());
        // the temporary directory's own cleanup lists it
        for d in ["d", "d/sub"] {
            fs::set_permissions(root.join(d), fs::Permissions::from_mode(0o700)).unwrap();
        }
    }

    /// api-0.152: what a tree walk needs of `at`, with a handle and without.
    #[cfg(unix)]
    #[test]
    fn at_walks_links_and_directories_both_ways() {
        let t = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(t.path()).unwrap();
        fs::create_dir_all(root.join("d/sub")).unwrap();
        let fs_ = AuthFs::new(root.clone(), Arc::new(Authz::allow_all()));
        let d = fs_.open_dir(Path::new("d"), false).unwrap();
        for h in [None, Some(&d)] {
            let (l, sub) = (Path::new("d/l"), Path::new("d/sub"));
            fs_.at(h, l)
                .symlink(Path::new("sub"), LinkKind::File)
                .unwrap();
            assert_eq!(fs_.at(h, l).read_link().unwrap(), Path::new("sub"));
            assert!(fs_.at(h, l).open_dir().is_err());
            assert!(fs_.at(h, l).open_read_nofollow().is_err());
            fs_.at(h, l).remove_file().unwrap();
            let fifo = fs_.at(h, Path::new("d/p"));
            fifo.mknod(FileKind::Fifo, 0o600, 0).unwrap();
            assert_eq!(fifo.metadata(false).unwrap().kind, FileKind::Fifo);
            fifo.remove_file().unwrap();
            let s = fs_.at(h, sub).open_dir().unwrap();
            match s.set_xattr(b"user.a", b"1") {
                Ok(()) => assert!(
                    s.xattrs()
                        .unwrap()
                        .contains(&(b"user.a".to_vec(), b"1".to_vec()))
                ),
                // a file system without them
                Err(e) => assert_eq!(e.kind(), io::ErrorKind::Unsupported, "{e}"),
            }
            fs_.at(h, sub).remove_dir().unwrap();
            fs_.at(h, sub).create_dir(0o755).unwrap();
        }
    }

    /// api-0.151: `at` gives the same answers with a handle and without, and only the one
    /// with a handle still means the same directory after a swap.
    #[cfg(unix)]
    #[test]
    fn at_goes_through_the_handle_only_when_it_has_one() {
        use std::io::Write;
        let t = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(t.path()).unwrap();
        for d in ["d", "victim"] {
            fs::create_dir(root.join(d)).unwrap();
        }
        let fs_ = AuthFs::new(root.clone(), Arc::new(Authz::allow_all()));
        let d = fs_.open_dir(Path::new("d"), false).unwrap();
        for (h, name) in [(None, "x"), (Some(&d), "y")] {
            let p = Path::new("d").join(name);
            let e = fs_.at(h, &p);
            assert_eq!(e.by_handle(), h.is_some());
            let excl = WriteOpts {
                exclusive: true,
                ..WriteOpts::default()
            };
            e.open_write(excl).unwrap().write_all(b"1").unwrap();
            assert_eq!(e.metadata(false).unwrap().size, 1);
            e.set_mode(0o640).unwrap();
            let at = SetTime::At { secs: 5, nanos: 0 };
            e.set_times(at, at, false).unwrap();
            let m = e.metadata(false).unwrap();
            assert_eq!(m.mode.unwrap() & 0o7777, 0o640);
            assert_eq!(m.mtime, Some(5_000_000_000));
            e.rename_in_place(OsStr::new("bak")).unwrap();
            assert!(e.metadata(false).is_err());
            assert!(root.join("d/bak").exists());
        }
        // a trailing slash and `..` are the kernel's to resolve
        for p in ["d/", "d/..", "d/bak/"] {
            assert!(!fs_.at(Some(&d), Path::new(p)).by_handle(), "{p}");
        }
        fs::rename(root.join("d"), root.join("aside")).unwrap();
        std::os::unix::fs::symlink("victim", root.join("d")).unwrap();
        let p = Path::new("d/z");
        drop(fs_.at(Some(&d), p).open_write(WriteOpts::truncate()));
        assert!(root.join("aside/z").exists() && !root.join("victim/z").exists());
    }

    /// api-0.153: what is held gets the changes, not what has its name by then; and an entry
    /// that was there before is not taken for the one just made.
    #[cfg(unix)]
    #[test]
    fn a_held_entry_gets_the_changes() {
        use std::os::unix::fs::MetadataExt;
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(t.path()).unwrap();
        let fs_ = AuthFs::new(root.clone(), Arc::new(Authz::allow_all()));
        let mode = |p: &str| fs::symlink_metadata(root.join(p)).unwrap().mode() & 0o7777;
        fs::create_dir(root.join("secret")).unwrap();
        fs::set_permissions(root.join("secret"), fs::Permissions::from_mode(0o700)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));

        let d = fs_.open_dir(Path::new("."), false).unwrap();
        for dir in [None, Some(&d)] {
            let at = fs_.at(dir, Path::new("new"));
            let p = at.create_dir_pinned(0o750).unwrap();
            let h = p.holds(at.open_dir().unwrap()).unwrap();
            fs::rename(root.join("new"), root.join("aside")).unwrap();
            fs::rename(root.join("secret"), root.join("new")).unwrap();
            assert!(p.holds(at.open_dir().unwrap()).is_err());
            // Linux holds the entry; elsewhere the change is refused
            let r = p.set_mode(0o711);
            assert_eq!(r.is_ok(), cfg!(target_os = "linux"));
            if r.is_ok() {
                assert_eq!(mode("aside"), 0o711);
                let at = SetTime::At { secs: 7, nanos: 0 };
                p.set_times(at, at).unwrap();
                p.set_owner(None, None).unwrap();
                assert_eq!(fs::metadata(root.join("aside")).unwrap().mtime(), 7);
            }
            h.set_mode(0o755).unwrap();
            h.set_times(SetTime::Now, SetTime::Now).unwrap();
            assert_eq!((mode("aside"), mode("new")), (0o755, 0o700));

            // `secret` is ours too, but it was not made just now
            #[cfg(target_os = "linux")]
            if fs::metadata(root.join("new")).unwrap().created().is_ok() {
                let old = fs_.at(dir, Path::new("new"));
                assert!(old.made(FileKind::Dir, None, || Ok(())).is_err());
                assert!(old.made(FileKind::Fifo, None, || Ok(())).is_err());
            }
            fs::rename(root.join("new"), root.join("secret")).unwrap();
            fs::remove_dir(root.join("aside")).unwrap();

            let l = fs_.at(dir, Path::new("l"));
            let p = l
                .symlink_pinned(Path::new("secret"), LinkKind::File)
                .unwrap();
            assert!(p.set_mode(0o777).is_err());
            assert_eq!(mode("secret"), 0o700);
            l.remove_file().unwrap();
            let f = fs_.at(dir, Path::new("f"));
            let p = f.mknod_pinned(FileKind::Fifo, 0o600, 0).unwrap();
            p.set_mode(0o640).unwrap();
            assert_eq!(mode("f"), 0o640);
            f.remove_file().unwrap();
        }
    }

    /// api-0.154: a directory held from its own handle, also one only entered; a further name
    /// for what is held, whatever has its name by then; links with either end by handle.
    #[cfg(unix)]
    #[test]
    fn what_is_held_is_linked_and_changed() {
        use std::os::unix::fs::{MetadataExt, symlink};
        let t = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(t.path()).unwrap();
        let fs_ = AuthFs::new(root.clone(), Arc::new(Authz::allow_all()));
        fs::create_dir(root.join("d")).unwrap();
        let handles = [
            fs_.open_dir(Path::new("d"), false).unwrap(),
            fs_.enter_dir(Path::new("d"), false).unwrap(),
        ];
        fs::rename(root.join("d"), root.join("aside")).unwrap();
        fs::create_dir(root.join("d")).unwrap();
        for (h, mode) in handles.iter().zip([0o710, 0o701]) {
            h.pin().unwrap().set_mode(mode).unwrap();
            let got = fs::metadata(root.join("aside")).unwrap().mode();
            assert_eq!(got & 0o777, mode);
        }
        #[cfg(target_os = "linux")]
        {
            let p = handles[1].pin().unwrap();
            match p.set_xattr(b"user.t", b"v") {
                Ok(()) => {
                    let of = |n| fs_.xattrs(Path::new(n), false).unwrap().len();
                    assert_eq!((of("aside"), of("d")), (1, 0));
                }
                Err(e) => assert_eq!(e.raw_os_error(), Some(95), "{e}"), // a tmpfs without them
            }
        }

        let ino = |n: &str| fs::symlink_metadata(root.join(n)).unwrap().ino();
        let name = |n: &'static str| Path::new(n);
        let into = &handles[0];
        fs::write(root.join("f"), b"f").unwrap();
        symlink("f", root.join("l")).unwrap();
        for (dir, prefix) in [(None, ""), (Some(into), "aside/")] {
            for (from, to) in [("f", "f2"), ("l", "l2")] {
                let held = fs_.at(None, name(from)).pin().unwrap();
                let was = ino(from);
                #[cfg(target_os = "linux")]
                {
                    // another file has the name when the link is made
                    fs::rename(root.join(from), root.join("kept")).unwrap();
                    fs::write(root.join(from), b"other").unwrap();
                }
                held.hard_link_to(&fs_.at(dir, name(to))).unwrap();
                assert_eq!(ino(&format!("{prefix}{to}")), was, "{prefix}{to}");
                let again = held.hard_link_to(&fs_.at(dir, name(to))).unwrap_err();
                assert_eq!(again.kind(), io::ErrorKind::AlreadyExists);
                #[cfg(target_os = "linux")]
                fs::rename(root.join("kept"), root.join(from)).unwrap();
            }
            // by name: a link itself, or what it leads to
            let l = fs_.at(None, name("l"));
            l.hard_link_to(&fs_.at(dir, name("l3")), false).unwrap();
            l.hard_link_to(&fs_.at(dir, name("f3")), true).unwrap();
            assert_eq!(ino(&format!("{prefix}l3")), ino("l"));
            assert_eq!(ino(&format!("{prefix}f3")), ino("f"));
        }
        // and from a directory's entry to a path
        let from = fs_.at(Some(into), name("f3"));
        from.hard_link_to(&fs_.at(None, name("f4")), false).unwrap();
        assert_eq!(ino("f4"), ino("f"));

        symlink("aside", root.join("ld")).unwrap();
        let ld = fs_.at(None, name("ld"));
        assert!(ld.open_dir().is_err());
        assert_eq!(
            ld.open_dir_following().unwrap().metadata().unwrap().inode,
            Some(ino("aside"))
        );
        assert_eq!(
            fs_.enter_dir(Path::new(""), true).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    /// `l/` goes through the link `l` even when links are not to be followed: what is below is
    /// where the link leads, for the policy too.
    #[cfg(unix)]
    #[test]
    fn a_scope_holds_below_a_link_named_with_a_slash() {
        let t = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(t.path()).unwrap();
        for d in ["in", "out"] {
            fs::create_dir(root.join(d)).unwrap();
            fs::write(root.join(d).join("f"), d).unwrap();
        }
        std::os::unix::fs::symlink("../out", root.join("in/l")).unwrap();
        let scoped = AuthFs::new(root.clone(), Arc::new(scoped_to(&root.join("in"))));
        for p in ["in/l/", "in/l/."] {
            let d = scoped.enter_dir(Path::new(p), false).unwrap();
            let e = d.open_read_at(OsStr::new("f"), false).unwrap_err();
            assert!(e.to_string().contains("denied by policy"), "{p}: {e}");
        }
    }

    /// An authority whose paths are limited to `dir`.
    #[cfg(unix)]
    fn scoped_to(dir: &Path) -> Authz {
        use gvnix_auth::{Constraints, Grant, Hooks, Mode, Principal};
        Authz::new(
            Hooks::pilot(Mode::Off),
            Grant {
                principal: Principal::anonymous(),
                constraints: Constraints {
                    path_scope: Some(vec![dir.to_path_buf()]),
                    ..Default::default()
                },
            },
        )
    }

    /// api-0.151: under a path scope the new calls reach nothing outside it, through a
    /// followed link included, and a denied call changes nothing.
    #[cfg(unix)]
    #[test]
    fn a_scope_holds_for_creating_by_handle() {
        let t = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(t.path()).unwrap();
        for d in ["in", "out"] {
            fs::create_dir(root.join(d)).unwrap();
            fs::write(root.join(d).join("f"), d).unwrap();
        }
        std::os::unix::fs::symlink("../out/f", root.join("in/l")).unwrap();
        let open = AuthFs::new(root.clone(), Arc::new(Authz::allow_all()));
        let scoped = AuthFs::new(root.clone(), Arc::new(scoped_to(&root.join("in"))));
        let din = scoped.open_dir(Path::new("in"), false).unwrap();
        let out = {
            // a handle outside, with the scope's policy: opened before the scope applied
            let o = open.open_dir(Path::new("out"), false).unwrap();
            DirHandle {
                node: o.node.clone(),
                authz: din.authz.clone(),
            }
        };
        let (f, g, l) = (OsStr::new("f"), OsStr::new("g"), OsStr::new("l"));
        let denied = |r: io::Result<()>| {
            let e = r.unwrap_err();
            assert!(e.to_string().contains("denied by policy"), "{e}");
        };
        denied(out.open_read_at(f, false).map(drop));
        denied(out.open_write_at(f, WriteOpts::truncate(), false).map(drop));
        denied(din.open_read_at(l, true).map(drop));
        denied(din.open_write_at(l, WriteOpts::truncate(), true).map(drop));
        denied(din.rename_at(f, &out, g));
        denied(out.rename_at(f, &din, g));
        denied(din.hard_link_at(f, &out, g));
        denied(out.hard_link_at(f, &din, g));
        denied(out.symlink_at(Path::new("x"), g, LinkKind::File));
        denied(out.mknod_at(g, FileKind::Fifo, 0o600, 0));
        denied(out.set_times_at(f, SetTime::Now, SetTime::Now, false));
        assert_eq!(fs::read(root.join("out/f")).unwrap(), b"out");
        assert!(!root.join("out/g").exists() && !root.join("in/g").exists());
        din.rename_at(f, &din, g).unwrap();
        assert!(din.open_read_at(g, false).is_ok());
    }

    /// api-0.69: under a path scope, a walk by handle compares its own known location
    /// and resolves only a link it follows. Before, every entry went through
    /// `scope_path`, which past `PATH_MAX` tried `canonicalize` once per level.
    #[cfg(unix)]
    #[test]
    fn a_scoped_walk_by_handle_resolves_only_the_links_it_follows() {
        use gvnix_auth::{Constraints, Grant, Hooks, Mode, Principal};
        let t = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(t.path()).unwrap();
        std::fs::create_dir_all(root.join("in/sub")).unwrap();
        std::fs::create_dir(root.join("out")).unwrap();
        std::os::unix::fs::symlink("../out", root.join("in/esc")).unwrap();
        std::os::unix::fs::symlink("sub", root.join("in/l2")).unwrap();
        let scoped = Authz::new(
            Hooks::pilot(Mode::Off),
            Grant {
                principal: Principal::anonymous(),
                constraints: Constraints {
                    path_scope: Some(vec![root.join("in")]),
                    ..Default::default()
                },
            },
        );
        let fs = AuthFs::new(root.clone(), Arc::new(scoped));
        let top = fs.open_dir(Path::new("in"), false).unwrap();

        // a deep scoped walk: create, enter, stat; 900 checks
        let before = crate::dirfd::scope_resolutions();
        let mut h = fs.open_dir(Path::new("in/sub"), false).unwrap();
        for level in 0..300 {
            h.create_dir_at(OsStr::new("d"), 0o755)
                .unwrap_or_else(|e| panic!("mkdir at {level}: {e}"));
            h.metadata_at(OsStr::new("d"), false).unwrap();
            h = h.open_dir_at(OsStr::new("d")).unwrap();
        }
        let used = crate::dirfd::scope_resolutions() - before;
        // other tests resolve paths in parallel, so the bound is loose: the old way
        // took at least one per check, 900
        assert!(used < 300, "{used} resolutions for 900 checks");

        // a link the operation follows is still resolved: out of scope is refused
        let e = top.open_dir_at_following(OsStr::new("esc")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        assert!(top.metadata_at(OsStr::new("esc"), true).is_err());
        // a link inside the scope is followed, and below it every check resolves again
        // (that handle is not exact: its path names the link)
        let via = top.open_dir_at_following(OsStr::new("l2")).unwrap();
        assert!(via.metadata_at(OsStr::new("d"), false).is_ok());
        // Delete never follows: the link itself is in scope and may go
        top.remove_at(OsStr::new("esc"), false).unwrap();
        assert!(!root.join("in/esc").exists() && root.join("out").is_dir());
        // anything that is not one plain name takes the long way, and `..` is refused
        assert!(top.metadata_at(OsStr::new(".."), false).is_err());
    }

    #[test]
    fn a_handle_obeys_the_policy() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("x")).unwrap();
        assert!(afs(d.path(), true).open_dir(Path::new("."), true).is_err());
        let h = afs(d.path(), false).open_dir(Path::new("."), true).unwrap();
        let denied = DirHandle {
            node: crate::dirfd::Node::new(
                gvnix_sys::open_dir(d.path(), true).unwrap(),
                crate::dirfd::Origin::Root {
                    path: d.path().to_path_buf(),
                    follow: true,
                    enter: false,
                    shown: h.path(),
                },
                true,
            ),
            authz: Arc::new(Authz::deny_all()),
        };
        let e = denied.remove_at(OsStr::new("x"), true).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        assert!(d.path().join("x").is_dir());
        let e = denied.set_mode_at(OsStr::new("x"), 0o700).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        let e = denied
            .set_owner_at(OsStr::new("x"), None, None, false)
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        let e = denied.open_dir_at_following(OsStr::new("x")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    }

    /// chown's review (api-0.56): `chown -R :adm t` changed groups by path, and a swap of
    /// `t/a` for a link gave about 6,000 of a victim's 20,000 files the new group.
    /// Through the handle, the change lands in the directory that was entered; with
    /// `follow == false` a link inside it is changed itself, not its target.
    #[cfg(unix)]
    #[test]
    fn an_owner_set_through_a_handle_is_not_redirected() {
        use std::os::unix::fs::MetadataExt;
        let gid_of = |p: &Path| std::fs::symlink_metadata(p).unwrap().gid();
        // a group this user may give its files other than the primary one, if any
        let primary = gid_of(Path::new("."));
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::create_dir_all(p.join("t/a")).unwrap();
        std::fs::create_dir(p.join("victim")).unwrap();
        for dir in ["t/a", "victim"] {
            std::fs::write(p.join(dir).join("f1"), b"x").unwrap();
        }
        let base = gid_of(&p.join("victim/f1"));
        let other = gvnix_sys::sys()
            .process_ids()
            .map(|ids| ids.groups)
            .unwrap_or_default()
            .into_iter()
            .find(|&g| g != base && g != primary);
        std::os::unix::fs::symlink(p.join("victim/f1"), p.join("t/a/lnk")).unwrap();
        let fs = afs(p, false);
        let a = fs
            .open_dir(Path::new("t"), false)
            .unwrap()
            .open_dir_at(OsStr::new("a"))
            .unwrap();
        std::fs::rename(p.join("t/a"), p.join("held")).unwrap();
        std::os::unix::fs::symlink("../victim", p.join("t/a")).unwrap();
        // the no-op change always succeeds on one's own file
        a.set_owner_at(OsStr::new("f1"), None, None, false).unwrap();
        assert!(
            a.set_owner_at(OsStr::new("../victim/f1"), None, None, false)
                .is_err()
        );
        let Some(g) = other else { return };
        a.set_owner_at(OsStr::new("f1"), None, Some(g), false)
            .unwrap();
        assert_eq!(gid_of(&p.join("held/f1")), g);
        assert_eq!(gid_of(&p.join("victim/f1")), base, "the victim changed");
        a.set_owner_at(OsStr::new("lnk"), None, Some(g), false)
            .unwrap();
        assert_eq!(gid_of(&p.join("held/lnk")), g, "the link itself");
        assert_eq!(
            gid_of(&p.join("victim/f1")),
            base,
            "the link's target changed"
        );
        a.set_owner_at(OsStr::new("lnk"), None, Some(g), true)
            .unwrap();
        assert_eq!(gid_of(&p.join("victim/f1")), g, "follow changes the target");
    }

    /// `open_dir_at_following` enters a link that is the entry, relative to the handle.
    #[cfg(unix)]
    #[test]
    fn a_link_is_entered_only_when_asked() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::create_dir_all(p.join("t/real")).unwrap();
        std::fs::write(p.join("t/real/x"), b"").unwrap();
        std::os::unix::fs::symlink("real", p.join("t/ln")).unwrap();
        let t = afs(p, false).open_dir(Path::new("t"), false).unwrap();
        assert!(t.open_dir_at(OsStr::new("ln")).is_err());
        let ln = t.open_dir_at_following(OsStr::new("ln")).unwrap();
        assert_eq!(ln.path(), p.join("t/ln"));
        let names: Vec<_> = ln.entries().0.into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec![OsString::from("x")]);
        assert!(t.open_dir_at_following(OsStr::new("real/..")).is_err());
    }

    /// chmod's review (api-0.55): `chmod -R` changed modes by path, and a swap gave 8,362
    /// of a victim's 20,000 files mode 777. Through the handle, a mode lands in the
    /// directory that was entered, and a link is never followed.
    #[cfg(unix)]
    #[test]
    fn a_mode_set_through_a_handle_is_not_redirected() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::symlink_metadata(p).unwrap().permissions().mode() & 0o7777;
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::create_dir_all(p.join("t/a")).unwrap();
        std::fs::create_dir(p.join("victim")).unwrap();
        for n in ["f1", "f2"] {
            for dir in ["t/a", "victim"] {
                let f = p.join(dir).join(n);
                std::fs::write(&f, b"x").unwrap();
                std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
            }
        }
        std::os::unix::fs::symlink("../../victim/f1", p.join("t/a/lnk")).unwrap();
        let fs = afs(p, false);
        let a = fs
            .open_dir(Path::new("t"), false)
            .unwrap()
            .open_dir_at(OsStr::new("a"))
            .unwrap();
        // the swap, after the walk entered `a`
        std::fs::rename(p.join("t/a"), p.join("held")).unwrap();
        std::os::unix::fs::symlink("../victim", p.join("t/a")).unwrap();
        for n in ["f1", "f2"] {
            a.set_mode_at(OsStr::new(n), 0o4777).unwrap();
            assert_eq!(mode(&p.join("held").join(n)), 0o4777, "{n}");
            assert_eq!(
                mode(&p.join("victim").join(n)),
                0o600,
                "{n}: the victim changed"
            );
        }
        // a link inside the tree is refused, and its target is left alone
        assert!(a.set_mode_at(OsStr::new("lnk"), 0o777).is_err());
        assert_eq!(mode(&p.join("victim/f1")), 0o600);
        assert!(a.set_mode_at(OsStr::new("../victim/f2"), 0o777).is_err());
    }

    /// GNU's `fts` lists a directory that may be read but not searched, and then fails
    /// on each entry's stat (chmod's CONTRACT_REQUEST §3). `entries` reads the held
    /// descriptor, so it lists it too, and every call starts at the first entry.
    #[cfg(unix)]
    #[test]
    fn a_directory_that_cannot_be_searched_is_still_listed() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("rw-only");
        std::fs::create_dir(&p).unwrap();
        std::fs::write(p.join("y"), b"").unwrap();
        let h = afs(d.path(), false).open_dir(&p, false).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        let (v, e) = h.entries();
        let again = h.entries();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(e.is_none(), "{e:?}");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, OsString::from("y"));
        assert_eq!(
            again.0.len(),
            1,
            "a second listing starts at the first entry"
        );
    }

    /// api-0.123 (mknod, sync): a device number packed and unpacked; a file opened to
    /// flush it, through the policy.
    #[cfg(unix)]
    #[test]
    fn makedev_and_open_for_sync() {
        let d = makedev(1, 3).unwrap();
        assert_eq!(
            (gvnix_sys::dev_major(d), gvnix_sys::dev_minor(d)),
            (Some(1), Some(3))
        );
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("f"), b"x").unwrap();
        let h = afs(t.path(), false).open_for_sync(Path::new("f")).unwrap();
        h.sync_all().unwrap();
        h.sync_data().unwrap();
        h.sync_file_system().unwrap();
        assert!(
            afs(t.path(), true).open_for_sync(Path::new("f")).is_err(),
            "denied"
        );
        assert_eq!(
            afs(t.path(), false)
                .open_for_sync(Path::new(""))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        sync_all_filesystems();
    }

    /// api-0.87 (mv's CONTRACT_REQUEST §1): a FIFO made at a path, checked as Write.
    #[cfg(unix)]
    #[test]
    fn mknod_makes_a_fifo_and_refuses_other_kinds() {
        let d = tempfile::tempdir().unwrap();
        let fs = afs(d.path(), false);
        fs.mknod(Path::new("p"), FileKind::Fifo, 0o640, 0).unwrap();
        let m = fs.metadata(Path::new("p"), false).unwrap();
        assert_eq!(m.kind, FileKind::Fifo);
        // the bits asked for, less the process umask: never more than asked
        assert_eq!(m.mode.unwrap() & 0o777 & !0o640, 0);
        let e = fs
            .mknod(Path::new("q"), FileKind::File, 0o644, 0)
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        assert!(
            afs(d.path(), true)
                .mknod(Path::new("r"), FileKind::Fifo, 0o644, 0)
                .is_err()
        );
        assert!(!d.path().join("r").exists());
    }

    /// api-0.91 (touch's review): each time can be kept, set to the system's "now", or set
    /// to an instant, by path and through an open handle.
    #[cfg(unix)]
    #[test]
    fn set_times_to_keeps_sets_now_or_an_instant() {
        use std::os::unix::fs::MetadataExt;
        let d = tempfile::tempdir().unwrap();
        let fs = afs(d.path(), false);
        let f = Path::new("f");
        std::fs::write(d.path().join("f"), b"x").unwrap();
        let old = 1_000_000_000_000_000_123i64;
        fs.set_times(f, Some(old), Some(old), true).unwrap();
        let t0 = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let ns = |m: &std::fs::Metadata| {
            (
                m.atime() * 1_000_000_000 + m.atime_nsec(),
                m.mtime() * 1_000_000_000 + m.mtime_nsec(),
            )
        };
        fs.set_times_to(f, SetTime::Now, SetTime::Keep, true)
            .unwrap();
        let m = std::fs::metadata(d.path().join("f")).unwrap();
        assert!(m.atime() >= t0 - 1, "atime is the clock's");
        assert_eq!(ns(&m).1, old, "mtime kept");
        fs.set_times_to(f, SetTime::at_nanos(5), SetTime::Now, true)
            .unwrap();
        let m = std::fs::metadata(d.path().join("f")).unwrap();
        assert_eq!(ns(&m).0, 5);
        assert!(m.mtime() >= t0 - 1);
        let h = fs.open_write(Path::new("f"), WriteOpts::default()).unwrap();
        h.set_times_to(SetTime::Keep, SetTime::at_nanos(old))
            .unwrap();
        assert_eq!(
            ns(&std::fs::metadata(d.path().join("f")).unwrap()),
            (5, old)
        );
        assert!(
            afs(d.path(), true)
                .set_times_to(f, SetTime::Now, SetTime::Now, true)
                .is_err()
        );
        assert_eq!(SetTime::from(None), SetTime::Keep);
        assert_eq!(SetTime::from(Some(3)), SetTime::At { secs: 0, nanos: 3 });
        assert_eq!(
            SetTime::at_nanos(-1),
            SetTime::At {
                secs: -1,
                nanos: 999_999_999
            }
        );
        // past i64 nanoseconds (year 2262): year 5138, as `touch -d @99999999999`
        fs.set_times_to(
            f,
            SetTime::Keep,
            SetTime::At {
                secs: 99_999_999_999,
                nanos: 0,
            },
            true,
        )
        .unwrap();
        let m = std::fs::metadata(d.path().join("f")).unwrap();
        assert!(
            m.mtime() > 10_000_000_000,
            "far, or clamped by the file system: {}",
            m.mtime()
        );
    }

    /// api-0.90 (cp's CONTRACT_REQUEST §2): extended attributes read back as set, through
    /// a link when it is followed; a sandbox that allows nothing refuses the set.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn xattrs_read_back_what_was_set() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("f"), b"x").unwrap();
        std::os::unix::fs::symlink("f", d.path().join("l")).unwrap();
        let fs = afs(d.path(), false);
        let f = Path::new("f");
        match fs.set_xattr(f, b"user.gvnix", b"v\0w", true) {
            Err(e) if e.raw_os_error() == Some(libc::ENOTSUP) => {
                eprintln!("skipped: {} has no user xattrs", d.path().display());
                return;
            }
            r => r.unwrap(),
        }
        fs.set_xattr(f, b"user.two", b"", true).unwrap();
        let mut got = fs.xattrs(f, true).unwrap();
        got.retain(|(n, _)| n.starts_with(b"user."));
        got.sort();
        assert_eq!(
            got,
            vec![
                (b"user.gvnix".to_vec(), b"v\0w".to_vec()),
                (b"user.two".to_vec(), Vec::new()),
            ],
            "a value with a NUL and an empty one come back as they went in"
        );
        // replaced, not added
        fs.set_xattr(f, b"user.two", b"2", true).unwrap();
        let through = fs.xattrs(Path::new("l"), true).unwrap();
        assert!(
            through.contains(&(b"user.two".to_vec(), b"2".to_vec())),
            "followed: f's"
        );
        let own = fs.xattrs(Path::new("l"), false).unwrap();
        assert!(
            !own.iter().any(|(n, _)| n.starts_with(b"user.")),
            "the link's own: none"
        );
        assert!(fs.set_xattr(f, b"bad\0name", b"", true).is_err());
        assert!(
            afs(d.path(), true)
                .set_xattr(f, b"user.x", b"", true)
                .is_err()
        );
    }

    /// api-0.87 (rm's CONTRACT_REQUEST §4): access with the reason it failed.
    #[cfg(unix)]
    #[test]
    fn access_says_why_not() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("f"), b"x").unwrap();
        let fs = afs(d.path(), false);
        assert!(fs.check_access(Path::new("f"), Access::Read).is_ok());
        let e = fs
            .check_access(Path::new("nope"), Access::Write)
            .unwrap_err();
        assert_eq!(e.raw_os_error(), Some(libc::ENOENT));
        assert!(!fs.access(Path::new("nope"), Access::Write));
        let h = fs.open_dir(Path::new("."), true).unwrap();
        assert!(h.access_at(OsStr::new("f"), Access::Read).is_ok());
        let e = h.access_at(OsStr::new("nope"), Access::Read).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(libc::ENOENT));
    }

    /// api-0.87 (mktemp's CONTRACT_REQUEST §1): an explicit close reports its answer.
    #[test]
    fn a_write_handle_closes_with_its_answer() {
        let d = tempfile::tempdir().unwrap();
        let fs = afs(d.path(), false);
        let mut h = fs
            .open_write(Path::new("w"), WriteOpts::truncate())
            .unwrap();
        h.write_all(b"data").unwrap();
        h.close().unwrap();
        assert_eq!(std::fs::read(d.path().join("w")).unwrap(), b"data");
    }
}
