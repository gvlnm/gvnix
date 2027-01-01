//! The listing (GNU ls.c 9.4 `main`, `gobble_file`, `extract_dirs_from_files`,
//! `print_dir`): operands are stat'ed and split into files and directories; files are
//! listed first as one group, then each directory as a group, depth first in sort order
//! with `-R`. Rows carry the fields `describe()` made present; side rows (`schema::GROUP`)
//! say where each group starts and ends, so the formatter (`text.rs`) can print GNU's text
//! from the rows alone.
//!
//! Projection pushdown: a stage that needs no metadata field does not `stat`; one that
//! needs no name does not look users or groups up.

use crate::args::{Deferred, Deref, Hidden, Indicator, LsArgs, SortBy, TimeField};
use crate::colors::{self, Look};
use crate::schema::{GROUP, LS};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{DirHandle, Prepared};
use std::cmp::Ordering;
use std::io;

/// One listed file.
#[derive(Clone, Debug)]
pub struct Entry {
    /// As listed: the operand as given, or the directory entry's name.
    pub name: OsString,
    /// The path to stat (operand, or directory + name).
    pub path: PathBuf,
    /// Boxed: an entry is moved while sorting, and most of it is this.
    pub meta: Option<Box<FileMeta>>,
    /// The kind from the directory listing when there was no `stat`.
    pub dirent_kind: Option<FileKind>,
    /// `d_ino` from the directory listing.
    pub dirent_inode: Option<u64>,
    pub target: Option<PathBuf>,
    /// The mode of a symlink's target (`linkmode`), when it was followed.
    pub link_meta: Option<Box<FileMeta>>,
    /// The file has capabilities: asked only when `LS_COLORS` has a colour for them.
    pub cap: bool,
    /// GNU would have `stat`ed it too: some colours depend on that (`mh`, with `-p`).
    pub gnu_stat: bool,
}

impl Entry {
    fn kind(&self) -> Option<FileKind> {
        self.meta.as_deref().map(|m| m.kind).or(self.dirent_kind)
    }

    /// `is_directory`: a directory (a command-line symlink to one was already followed).
    fn is_dir(&self) -> bool {
        self.kind() == Some(FileKind::Dir)
    }

    /// `is_linked_directory`, for `--group-directories-first`.
    fn is_linked_dir(&self) -> bool {
        self.is_dir()
            || self
                .link_meta
                .as_ref()
                .is_some_and(|m| m.kind == FileKind::Dir)
    }
}

/// Puts `v[idx[k]]` at position `k`, moving each entry once.
fn apply_permutation(v: &mut [Entry], mut idx: Vec<usize>) {
    for start in 0..v.len() {
        if idx[start] == start {
            continue;
        }
        // follow the cycle through `start`
        let mut cur = start;
        loop {
            let next = idx[cur];
            idx[cur] = cur;
            if next == start {
                break;
            }
            v.swap(cur, next);
            cur = next;
        }
    }
}

fn entry_name(x: &Entry) -> &[u8] {
    x.name.as_encoded_bytes()
}

/// `cmp_extension`'s key: from the last `.` (none: empty, the smallest).
fn entry_ext(x: &Entry) -> &[u8] {
    let n = entry_name(x);
    match n.iter().rposition(|&b| b == b'.') {
        Some(i) => &n[i..],
        None => b"",
    }
}

/// GNU's `get_type_indicator`, from a mode or a kind.
pub fn type_indicator(
    meta: Option<&FileMeta>,
    kind: Option<FileKind>,
    style: Indicator,
) -> &'static str {
    if style == Indicator::None {
        return "";
    }
    let kind = meta.map(|m| m.kind).or(kind);
    match kind {
        Some(FileKind::File) | None => {
            let exec = meta.and_then(|m| m.mode).is_some_and(|m| m & 0o111 != 0);
            if style == Indicator::Classify && exec {
                "*"
            } else {
                ""
            }
        }
        Some(FileKind::Dir) => "/",
        _ if style == Indicator::Slash => "",
        Some(FileKind::Symlink) => "@",
        Some(FileKind::Fifo) => "|",
        Some(FileKind::Socket) => "=",
        _ => "",
    }
}

/// `filemodestring`: the type letter and the nine permission letters (gnulib filemode.c).
pub fn mode_string(kind: FileKind, mode: u32) -> String {
    let t = match kind {
        FileKind::File => '-',
        FileKind::Dir => 'd',
        FileKind::Symlink => 'l',
        FileKind::Fifo => 'p',
        FileKind::Socket => 's',
        FileKind::Block => 'b',
        FileKind::Char => 'c',
        FileKind::Other => '?',
    };
    let bit = |m: u32, c: char| if mode & m != 0 { c } else { '-' };
    let special = |x: u32, s: u32, set: char, unset: char| match (mode & x != 0, mode & s != 0) {
        (true, true) => set,
        (false, true) => unset,
        (true, false) => 'x',
        (false, false) => '-',
    };
    [
        t,
        bit(0o400, 'r'),
        bit(0o200, 'w'),
        special(0o100, 0o4000, 's', 'S'),
        bit(0o040, 'r'),
        bit(0o020, 'w'),
        special(0o010, 0o2000, 's', 'S'),
        bit(0o004, 'r'),
        bit(0o002, 'w'),
        special(0o001, 0o1000, 't', 'T'),
    ]
    .iter()
    .collect()
}

/// glibc's `major`/`minor` of a Linux `dev_t`.
pub fn major_minor(rdev: u64) -> (u64, u64) {
    let major = ((rdev >> 8) & 0xfff) | ((rdev >> 32) & !0xfff);
    let minor = (rdev & 0xff) | ((rdev >> 12) & !0xff);
    (major, minor)
}

/// `attach (dest, dirname, name)`: `dirname/name`, without a doubled `/` (`./a` stays
/// `./a`, as in GNU).
fn attach(dir: &Path, name: &OsStr) -> PathBuf {
    let d = dir.as_os_str().as_encoded_bytes();
    // GNU ls names a subdirectory with gnulib's file_name_concat (ls.c
    // extract_dirs_from_files), not fts: the parent's last component loses its trailing
    // slashes and one `/` joins (`d//` + `sub` = `d/sub`, job 322), while a parent that is
    // only slashes is kept whole and joined with none (`//` + `a` = `//a`, `///a`; GNU
    // `ls -R ///` prints `///bin:`).
    let n = d.iter().rposition(|&b| b != b'/').map_or(0, |i| i + 1);
    let mut v = if n == 0 { d.to_vec() } else { d[..n].to_vec() };
    v.extend_from_slice(gvnix_applet_api::joint(&v).as_bytes());
    v.extend_from_slice(name.as_encoded_bytes());
    PathBuf::from(crate::platform::os_from_bytes(v))
}

/// What this invocation must compute (GNU's `format_needs_stat`, `format_needs_type`,
/// `check_symlink_mode`, plus whatever pushdown asks for).
struct Need {
    /// `format_needs_stat` alone.
    format_stat: bool,
    /// `format_needs_stat`, or a metadata field is present: every entry is stat'ed.
    stat: bool,
    /// `format_needs_type`.
    needs_type: bool,
    /// `check_symlink_mode` (`--group-directories-first`).
    check_symlink: bool,
    /// Symlink targets: `-l`, `check_symlink_mode`, or the `target` fields.
    target: bool,
    /// A symlink target's mode: an indicator style that shows it, or `check_symlink_mode`.
    link_meta: bool,
    owner: bool,
    group: bool,
    /// The colour keys (`--color`).
    color: bool,
}

impl Need {
    fn of(a: &LsArgs, s: &Schema) -> Need {
        let p = |f: FieldId| s.is_present(f);
        // fields only a stat can fill (kind comes from the directory listing too)
        let meta_fields = [
            LS::SIZE,
            LS::BLOCKS,
            LS::MODE,
            LS::MODE_STR,
            LS::NLINK,
            LS::UID,
            LS::GID,
            LS::OWNER,
            LS::GROUP,
            LS::MTIME,
            LS::ATIME,
            LS::CTIME,
            LS::BTIME,
            LS::MAJOR,
            LS::MINOR,
        ];
        let format_needs_stat = matches!(a.sort, SortBy::Size | SortBy::Time)
            || a.format == crate::args::Format::Long
            || a.size;
        let color = p(LS::COLOR_KEY) || p(LS::TARGET_COLOR_KEY);
        let needs_type = !format_needs_stat
            && (a.recursive || a.indicator != Indicator::None || a.dirs_first || color);
        // `check_symlink_mode` (ls.c:1684-1694)
        let check_symlink = a.dirs_first
            || (color
                && a.colors
                    .links_need_stat(a.format == crate::args::Format::Long));
        Need {
            format_stat: format_needs_stat,
            stat: format_needs_stat || meta_fields.iter().any(|f| p(*f)),
            needs_type,
            check_symlink,
            target: a.format == crate::args::Format::Long
                || check_symlink
                || p(LS::TARGET)
                || p(LS::TARGET_INDICATOR)
                || p(LS::TARGET_COLOR_KEY),
            link_meta: matches!(a.indicator, Indicator::FileType | Indicator::Classify)
                || check_symlink
                || p(LS::TARGET_INDICATOR),
            owner: p(LS::OWNER),
            group: p(LS::GROUP),
            color,
        }
    }

    /// Whether a directory entry of kind `kind` (from readdir) is stat'ed: for a field, or
    /// because GNU does.
    fn stat_entry(&self, a: &LsArgs, kind: Option<FileKind>, have_inode: bool) -> bool {
        self.stat || self.gnu_stats(a, kind, have_inode)
    }

    /// `gobble_file`'s decision.
    fn gnu_stats(&self, a: &LsArgs, kind: Option<FileKind>, have_inode: bool) -> bool {
        let link_or_unknown = matches!(kind, Some(FileKind::Symlink) | None);
        self.format_stat
            // sticky and other-writable directories have colours of their own
            || (self.color && kind == Some(FileKind::Dir) && a.colors.dirs_need_stat())
            || ((a.inode || self.needs_type)
                && link_or_unknown
                && (a.deref == Deref::Always
                    || self.check_symlink
                    || (self.color && a.colors.as_referent)))
            // no inode from this platform's directory listing: stat for it
            || (a.inode && !have_inode)
            || (self.needs_type
                && (kind.is_none()
                    || (kind == Some(FileKind::File)
                        && (a.indicator == Indicator::Classify
                            || (self.color && a.colors.files_need_stat())))))
    }
}

struct Lister<'a> {
    a: &'a LsArgs,
    ctx: &'a RunCtx,
    need: Need,
    schema: Arc<Schema>,
    /// The `WHERE` terms on `name`/`path` pushed into this stage (plan.rs): tested after
    /// `readdir`, before `stat`.
    early: Option<EarlyFilter>,
    /// The order of names (`strcoll` in GNU): byte order in C/C.UTF-8, else the locale's
    /// (02 §11.1). `-v` alone keeps `strcmp` for its tie-break, as GNU's `cmp_version`.
    coll: Collation,
    status: u8,
    now: i64,
    /// `(dev, inode)` of the directories being listed (`-R` loop detection).
    active: Vec<(u64, u64)>,
    /// One value per distinct small string a row repeats (0.1.8): kinds, indicators,
    /// mode strings, owner and group names. A row clones an `Arc` instead of allocating
    /// each again (`ls -lR` on 200 000 entries made ~8 allocations a row for these).
    interned: std::cell::RefCell<Interned>,
}

#[derive(Default)]
struct Interned {
    strs: std::collections::HashMap<&'static str, Value>,
    modes: std::collections::HashMap<(&'static str, u32), Value>,
    owners: std::collections::HashMap<u32, Value>,
    groups: std::collections::HashMap<u32, Value>,
}

fn quoteaf(p: &Path) -> String {
    quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways)
}

impl Lister<'_> {
    fn interned_str(&self, s: &'static str) -> Value {
        self.interned
            .borrow_mut()
            .strs
            .entry(s)
            .or_insert_with(|| Value::from(s))
            .clone()
    }

    fn fail(&mut self, io: &mut StageIo, serious: bool, path: &Path, what: &str, e: &io::Error) {
        // with its errno, so `--err_Perm="errno = 'EACCES'"` can route it (02 §6)
        let r = ErrRecord::new("ls", format!("{what} {}: {}", quoteaf(path), error_text(e)))
            .path(path)
            .io(e);
        let _ = io.err_record(r);
        self.status = self.status.max(if serious { 2 } else { 1 });
    }

    fn stat(&self, p: &Path, follow: bool) -> io::Result<FileMeta> {
        self.ctx.fs().metadata(p, follow)
    }

    /// `gobble_file` for a command-line operand: `None` when it cannot be accessed.
    fn operand(&mut self, io: &mut StageIo, op: &OsStr) -> Option<Entry> {
        let path = PathBuf::from(op);
        let r = match self.a.deref {
            Deref::Always => self.stat(&path, true),
            Deref::CommandLine => self.stat(&path, true),
            Deref::CommandLineSymlinkToDir => match self.stat(&path, true) {
                Ok(m) if m.kind == FileKind::Dir => Ok(m),
                Ok(_) => self.stat(&path, false),
                Err(e) if e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(40) => {
                    self.stat(&path, false)
                }
                Err(e) => Err(e),
            },
            Deref::Never => self.stat(&path, false),
        };
        match r {
            Ok(m) => Some(self.finish_entry(op.to_os_string(), path, Some(m), None, false, None)),
            Err(e) => {
                self.fail(io, true, &path, "cannot access", &e);
                None
            }
        }
    }

    /// The symlink target and the target's metadata, when needed. `at`: the directory
    /// the entry was listed in, which the link is read and followed through (ls 0.1.7);
    /// `None` for an operand, addressed by its path.
    fn finish_entry(
        &self,
        name: OsString,
        path: PathBuf,
        meta: Option<FileMeta>,
        dirent_kind: Option<FileKind>,
        stat_failed: bool,
        at: Option<&DirHandle>,
    ) -> Entry {
        let mut e = Entry {
            name,
            path,
            meta: meta.map(Box::new),
            dirent_kind,
            dirent_inode: None,
            target: None,
            link_meta: None,
            cap: false,
            gnu_stat: true,
        };
        if self.need.color
            && self.a.colors.is_colored(colors::CAP)
            && e.meta.as_deref().is_some_and(|m| m.kind == FileKind::File)
        {
            // GNU's `cap_get_file`: of what the name stands for
            e.cap = self
                .ctx
                .fs()
                .xattrs(&e.path, true)
                .is_ok_and(|x| x.iter().any(|(n, _)| n == b"security.capability"));
        }
        if !stat_failed && e.kind() == Some(FileKind::Symlink) {
            if self.need.target {
                e.target = match at {
                    Some(h) => h.read_link_at(&e.name).ok().map(PathBuf::from),
                    None => self.ctx.fs().read_link(&e.path).ok(),
                };
            }
            if self.need.link_meta && (e.target.is_some() || !self.need.target) {
                e.link_meta = match at {
                    Some(h) => h.metadata_at(&e.name, true),
                    None => self.stat(&e.path, true),
                }
                .ok()
                .map(Box::new);
            }
        }
        e
    }

    /// The entries of directory `dir`, unsorted; errors are reported and skipped. Each is
    /// stat'ed through `h`, the open directory, by name (ls 0.1.7): no path is resolved
    /// again per entry. `h` stays open until the entries are stat'ed, as GNU's DIR is
    /// (`ls -l /proc/self/fd` lists the directory's own descriptor).
    fn read_entries(&mut self, io: &mut StageIo, dir: &Path, h: &DirHandle) -> Vec<Entry> {
        let mut out = Vec::new();
        // `-a` lists `.` and `..` where readdir puts them (`-f` shows that order)
        let (listed, err) = if self.a.hidden == Hidden::All {
            h.entries_with_dots()
        } else {
            h.entries()
        };
        for d in listed {
            let n = d.name.as_encoded_bytes();
            let dots = n == b"." || n == b"..";
            let skip = match self.a.hidden {
                Hidden::All => false,
                Hidden::AlmostAll => dots,
                Hidden::Default => n.first() == Some(&b'.'),
            };
            if !skip {
                out.push((d.name, d.kind, d.inode));
            }
        }
        if let Some(e) = err {
            self.fail(io, false, dir, "reading directory", &e);
        }
        let mut entries = Vec::with_capacity(out.len());
        for (name, kind, inode) in out {
            if self.ctx.cancelled() {
                break;
            }
            let path = attach(dir, &name);
            // the query would drop it whatever its metadata: no `stat`, and no error
            // about one (04 §2.2)
            if let Some(f) = &self.early
                && !f.keeps(
                    &f.row()
                        .set(LS::NAME, name.as_os_str())
                        .set(LS::PATH, path.as_os_str()),
                )
            {
                continue;
            }
            let follow = self.a.deref == Deref::Always;
            let mut failed = false;
            let meta = if self.need.stat_entry(self.a, kind, inode.is_some()) {
                let n = name.as_encoded_bytes();
                let r = if n == b"." || n == b".." {
                    // `-a`'s dot entries: one component, but not a name a handle takes
                    self.stat(&path, follow)
                } else {
                    h.metadata_at(&name, follow)
                };
                match r {
                    Ok(m) => Some(m),
                    // reported, then listed with `?` fields (a dangling symlink with -L)
                    Err(e) => {
                        // GNU's `attach` leaves the directory `.` out (`-R` headers do not)
                        let shown = if dir == Path::new(".") {
                            Path::new(&name)
                        } else {
                            &path
                        };
                        self.fail(io, false, shown, "cannot access", &e);
                        failed = true;
                        None
                    }
                }
            } else {
                None
            };
            let dotted = matches!(name.as_encoded_bytes(), b"." | b"..");
            let at = (!dotted).then_some(h);
            let mut e = self.finish_entry(name, path, meta, kind, failed, at);
            // a failed stat shows `?` even for the inode readdir gave (GNU)
            e.dirent_inode = if failed { None } else { inode };
            e.gnu_stat = self.need.gnu_stats(self.a, kind, inode.is_some());
            entries.push(e);
        }
        entries
    }

    fn sort(&self, v: &mut [Entry]) {
        let a = self.a;
        if a.sort == SortBy::None {
            return;
        }
        let name = entry_name;
        let coll = |x: &[u8], y: &[u8]| self.coll.compare(x, y);
        let time = |x: &Entry| -> Option<i64> {
            let m = x.meta.as_deref()?;
            match a.time {
                TimeField::Mtime => m.mtime,
                TimeField::Atime => m.atime,
                TimeField::Ctime => m.ctime,
                TimeField::Btime => m.btime,
            }
        };
        let base = |x: &Entry, y: &Entry| -> Ordering {
            match a.sort {
                SortBy::Name | SortBy::None => coll(name(x), name(y)),
                SortBy::Size => {
                    let s = |e: &Entry| e.meta.as_deref().map_or(0, |m| m.size);
                    s(y).cmp(&s(x)).then_with(|| coll(name(x), name(y)))
                }
                SortBy::Time => time(y)
                    .unwrap_or(i64::MIN)
                    .cmp(&time(x).unwrap_or(i64::MIN))
                    .then_with(|| coll(name(x), name(y))),
                SortBy::Extension => {
                    coll(entry_ext(x), entry_ext(y)).then_with(|| coll(name(x), name(y)))
                }
                // filevercmp, then strcmp (GNU cmp_version)
                SortBy::Version => crate::upstream::version_cmp::version_cmp(name(x), name(y))
                    .then_with(|| name(x).cmp(name(y))),
            }
        };
        // a permutation is sorted, not the entries (stable, as GNU's mpsort). By name, each
        // name is made ready for the collator once, not at every comparison (0.1.8)
        let mut idx: Vec<usize> = (0..v.len()).collect();
        if a.sort == SortBy::Name {
            let keys: Vec<Prepared<'_>> = v.iter().map(|e| self.coll.prepare(name(e))).collect();
            idx.sort_by(|&i, &j| {
                if a.dirs_first {
                    let d = v[j].is_linked_dir().cmp(&v[i].is_linked_dir());
                    if d != Ordering::Equal {
                        return d;
                    }
                }
                let o = self.coll.compare_prepared(&keys[i], &keys[j]);
                if a.reverse { o.reverse() } else { o }
            });
            drop(keys);
            apply_permutation(v, idx);
            return;
        }
        idx.sort_by(|&i, &j| {
            let (x, y) = (&v[i], &v[j]);
            if a.dirs_first {
                let d = y.is_linked_dir().cmp(&x.is_linked_dir());
                if d != Ordering::Equal {
                    return d;
                }
            }
            if a.reverse { base(y, x) } else { base(x, y) }
        });
        apply_permutation(v, idx);
    }

    /// GNU refreshes its clock when a file's time is after it (`print_long_format`:
    /// `gettime (&current_time)`), so a file made while `ls` runs is still recent.
    fn refresh_now(&mut self, entries: &[Entry]) {
        let field = |m: &FileMeta| match self.a.time {
            TimeField::Mtime => m.mtime,
            TimeField::Atime => m.atime,
            TimeField::Ctime => m.ctime,
            TimeField::Btime => m.btime,
        };
        if entries
            .iter()
            .filter_map(|e| e.meta.as_deref().and_then(field))
            .any(|t| t > self.now)
        {
            // `ctx.now()` is the stage's start; a pinned clock (GVNIX_TEST_NOW) stays pinned
            if self.ctx.env("GVNIX_TEST_NOW").is_none() {
                self.now = self.ctx.sys().now_ns().max(self.now);
            }
        }
    }

    fn side(
        &self,
        io: &mut StageIo,
        event: &str,
        dir: Option<&Path>,
        header: bool,
        more: bool,
    ) -> Flow {
        let vals = vec![
            Value::from(event),
            dir.map_or(Value::Null, |d| Value::from(d.as_os_str())),
            Value::Bool(header),
            Value::Bool(more),
            Value::Time(self.now),
        ];
        io.out().side_row(&GROUP, vals)
    }

    /// The owner name for `uid`, as a row carries it: looked up only when the owner column
    /// is present (`need.owner`), and `Value::Null` when there is no such name. The names
    /// of one run are interned, so `run` can ask again for an operand it will not emit
    /// (`args::Deferred`).
    fn owner_value(&self, uid: Option<u32>) -> Value {
        match uid {
            Some(u) if self.need.owner => {
                let mut i = self.interned.borrow_mut();
                i.owners
                    .entry(u)
                    .or_insert_with(|| self.ctx.sys().user_name(u).map_or(Value::Null, Value::from))
                    .clone()
            }
            _ => Value::Null,
        }
    }

    /// The group name for `gid`, as `owner_value` is for owners.
    fn group_value(&self, gid: Option<u32>) -> Value {
        match gid {
            Some(g) if self.need.group => {
                let mut i = self.interned.borrow_mut();
                i.groups
                    .entry(g)
                    .or_insert_with(|| {
                        self.ctx
                            .sys()
                            .group_name(g)
                            .map_or(Value::Null, Value::from)
                    })
                    .clone()
            }
            _ => Value::Null,
        }
    }

    fn emit(&self, io: &mut StageIo, e: &Entry, dir: &Value) -> Flow {
        let s = self.schema.clone();
        let p = |f: FieldId| s.is_present(f);
        let mut b = io.out().row();
        if p(LS::NAME) {
            b = b.set(LS::NAME, e.name.as_os_str());
        }
        if p(LS::PATH) {
            b = b.set(LS::PATH, e.path.as_os_str());
        }
        if p(LS::DIR) {
            // one shared value per listing (an `Arc` clone)
            b = b.set(LS::DIR, dir.clone());
        }
        let m = e.meta.as_deref();
        let opt_u = |v: Option<u64>| v.map_or(Value::Null, Value::U64);
        let time = |v: Option<i64>| v.map_or(Value::Null, Value::Time);
        if p(LS::KIND) {
            b = b.set(
                LS::KIND,
                e.kind()
                    .map_or(Value::Null, |k| self.interned_str(k.name())),
            );
        }
        if p(LS::SIZE) {
            b = b.set(LS::SIZE, opt_u(m.map(|m| m.size)));
        }
        if p(LS::BLOCKS) {
            // 1K blocks, rounded up (GNU -s: human_readable (st_blocks, 512, 1024))
            b = b.set(
                LS::BLOCKS,
                opt_u(m.and_then(|m| m.blocks).map(|n| n.div_ceil(2))),
            );
        }
        if p(LS::MODE) {
            b = b.set(
                LS::MODE,
                opt_u(m.and_then(|m| m.mode).map(|x| u64::from(x & 0o7777))),
            );
        }
        if p(LS::MODE_STR) {
            b = b.set(
                LS::MODE_STR,
                m.map_or(Value::Null, |m| {
                    let mode = m.mode.unwrap_or(0);
                    self.interned
                        .borrow_mut()
                        .modes
                        .entry((m.kind.name(), mode))
                        .or_insert_with(|| Value::from(mode_string(m.kind, mode)))
                        .clone()
                }),
            );
        }
        if p(LS::NLINK) {
            b = b.set(LS::NLINK, opt_u(m.and_then(|m| m.nlink)));
        }
        let uid = m.and_then(|m| m.uid);
        let gid = m.and_then(|m| m.gid);
        if p(LS::UID) {
            b = b.set(LS::UID, opt_u(uid.map(u64::from)));
        }
        if p(LS::GID) {
            b = b.set(LS::GID, opt_u(gid.map(u64::from)));
        }
        if p(LS::OWNER) {
            b = b.set(LS::OWNER, self.owner_value(uid));
        }
        if p(LS::GROUP) {
            b = b.set(LS::GROUP, self.group_value(gid));
        }
        if p(LS::INODE) {
            b = b.set(LS::INODE, opt_u(m.and_then(|m| m.inode).or(e.dirent_inode)));
        }
        if p(LS::MTIME) {
            b = b.set(LS::MTIME, time(m.and_then(|m| m.mtime)));
        }
        if p(LS::ATIME) {
            b = b.set(LS::ATIME, time(m.and_then(|m| m.atime)));
        }
        if p(LS::CTIME) {
            b = b.set(LS::CTIME, time(m.and_then(|m| m.ctime)));
        }
        if p(LS::BTIME) {
            b = b.set(LS::BTIME, time(m.and_then(|m| m.btime)));
        }
        if p(LS::TARGET) {
            b = b.set(
                LS::TARGET,
                e.target
                    .as_ref()
                    .map_or(Value::Null, |t| Value::from(t.as_os_str())),
            );
        }
        if p(LS::INDICATOR) {
            b = b.set(
                LS::INDICATOR,
                self.interned_str(type_indicator(m, e.kind(), self.a.indicator)),
            );
        }
        let dev = m
            .filter(|m| matches!(m.kind, FileKind::Block | FileKind::Char))
            .and_then(|m| m.rdev)
            .map(major_minor);
        if p(LS::MAJOR) {
            b = b.set(LS::MAJOR, opt_u(dev.map(|d| d.0)));
        }
        if p(LS::MINOR) {
            b = b.set(LS::MINOR, opt_u(dev.map(|d| d.1)));
        }
        if p(LS::TARGET_INDICATOR) {
            let ti = match (&e.target, &e.link_meta) {
                (Some(_), Some(lm)) => type_indicator(Some(&**lm), None, self.a.indicator),
                _ => "",
            };
            b = b.set(LS::TARGET_INDICATOR, self.interned_str(ti));
        }
        if self.need.color {
            let look = Look {
                meta: m.filter(|_| e.gnu_stat),
                kind: e.dirent_kind,
                // `linkok`: only with the link's text
                link: e.link_meta.as_deref().filter(|_| e.target.is_some()),
                cap: e.cap,
            };
            let key = |t: bool| self.interned_str(colors::NAMES[self.a.colors.key(look, t)]);
            if p(LS::COLOR_KEY) {
                b = b.set(LS::COLOR_KEY, key(false));
            }
            if p(LS::TARGET_COLOR_KEY) {
                let t = e.target.as_ref().map_or(Value::Null, |_| key(true));
                b = b.set(LS::TARGET_COLOR_KEY, t);
            }
        }
        b.emit()
    }

    /// `print_dir`: one directory's group, then (with `-R`) its subdirectories. `opened`
    /// is the directory, open: by path for an operand, through its parent's handle below
    /// one (ls 0.1.7).
    fn list_dir(
        &mut self,
        io: &mut StageIo,
        dir: &Path,
        opened: io::Result<DirHandle>,
        command_line: bool,
        header: bool,
    ) -> Result<(), ()> {
        let h = match opened {
            Ok(h) => h,
            Err(e) => {
                self.fail(io, command_line, dir, "cannot open directory", &e);
                return Ok(());
            }
        };
        // GNU checks the loop after opendir, on `fstat (dirfd (dirp))`
        if self.a.recursive
            && let Ok(m) = h.metadata()
            && let Some(id) = m.identity()
        {
            if self.active.contains(&id) {
                let r = ErrRecord::new(
                    "ls",
                    format!(
                        "{}: not listing already-listed directory",
                        quote_name(dir.as_os_str(), QuoteStyle::ShellEscape)
                    ),
                );
                let _ = io.err_record(r);
                self.status = self.status.max(2);
                return Ok(());
            }
            self.active.push(id);
        }
        let mut entries = self.read_entries(io, dir, &h);
        if self.side(io, "start", Some(dir), header, false) == Flow::Stop {
            return Err(());
        }
        self.sort(&mut entries);
        let dir_value = Value::from(dir.as_os_str());
        for e in &entries {
            if self.emit(io, e, &dir_value) == Flow::Stop {
                return Err(());
            }
        }
        self.refresh_now(&entries);
        if self.side(io, "end", Some(dir), header, false) == Flow::Stop {
            return Err(());
        }
        if self.a.recursive {
            for e in &entries {
                let n = e.name.as_encoded_bytes();
                if e.is_dir() && n != b"." && n != b".." {
                    let sub = if self.a.deref == Deref::Always {
                        h.open_dir_at_following(&e.name)
                    } else {
                        h.open_dir_at(&e.name)
                    };
                    self.list_dir(io, &e.path, sub, false, true)?;
                }
            }
            self.active.pop();
        }
        Ok(())
    }
}

/// The output stopped: a closed pipe is 141 (SIGPIPE), any other write error is GNU's
/// `ls: write error: …` with `LS_FAILURE` (2); a downstream gvnix stage that closed is OK.
fn stopped(io: &mut StageIo) -> Status {
    match io.out().take_error() {
        None => Status::OK,
        Some(e) if e.kind() == io::ErrorKind::BrokenPipe => Status::code(141),
        Some(e) => {
            let _ = io.err_record(ErrRecord::new(
                "ls",
                format!("write error: {}", error_text(&e)),
            ));
            Status::code(2)
        }
    }
}

pub fn run(a: &LsArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    for w in &a.warnings {
        let _ = io.err().line(format!("ls: {w}").as_bytes());
    }
    let st = run_inner(a, ctx, io)?;
    if io.out().is_closed() {
        let s = stopped(io);
        return Ok(if s == Status::OK { st } else { s });
    }
    // every group has ended, so everything is rendered: flush to see a write error now
    if io.out().flush() == Flow::Stop {
        let s = stopped(io);
        if s != Status::OK {
            return Ok(s);
        }
    }
    Ok(st)
}

fn run_inner(a: &LsArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let schema = io.out().schema().clone();
    let mut l = Lister {
        a,
        ctx,
        need: Need::of(a, &schema),
        schema,
        early: io.early_filter().cloned(),
        coll: Collation::from_ctx(ctx),
        status: 0,
        now: ctx.now(),
        active: Vec::new(),
        interned: Default::default(),
    };
    let operands: Vec<OsString> = if a.operands.is_empty() {
        vec![OsString::from(".")]
    } else {
        a.operands.clone()
    };
    let n_files = a.operands.len();
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for op in &operands {
        if l.ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        if let Some(e) = l.operand(io, op) {
            if e.is_dir() && !a.directory {
                dirs.push(e);
            } else {
                files.push(e);
            }
        }
    }
    l.sort(&mut files);
    l.sort(&mut dirs);
    // GNU: print_dir_name is false only for one directory and nothing else shown
    let header = a.recursive || !(files.is_empty() && n_files <= 1 && dirs.len() == 1);
    if !files.is_empty() {
        // GNU's file group is wide for *every* command-line operand: `gobble_file` widens
        // each column it pads for each one (ls.c:3615-3685), and `extract_dirs_from_files`
        // (ls.c:3741) then moves the operands that are directories out of the group to list
        // them later without undoing it. Only `clear_files` (ls.c:3255-3269) resets the
        // widths, and it runs per directory listing (ls.c:3026), never before the file group
        // — so the text formatter needs what those operands contribute before it renders
        // this group, and reads it from the invocation (`args::Gobbled`, filled here while
        // every operand is already stat'ed). Nothing is contributed when there is no file
        // group: a listing of directory operands only is unaffected.
        for d in &dirs {
            if let Some(m) = d.meta.as_deref() {
                let name = |v: Value| v.as_str().map(|x| x.to_string());
                a.gobbled.add(Deferred {
                    meta: m.clone(),
                    owner: name(l.owner_value(m.uid)),
                    group: name(l.group_value(m.gid)),
                });
            }
        }
        if l.side(io, "start", None, false, false) == Flow::Stop {
            return Ok(Status::OK);
        }
        let none = Value::from("");
        for e in &files {
            if l.emit(io, e, &none) == Flow::Stop {
                return Ok(Status::OK);
            }
        }
        l.refresh_now(&files);
        if l.side(io, "end", None, false, !dirs.is_empty()) == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    for d in &dirs {
        if l.ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let path = d.path.clone();
        // an operand that is a directory was stat'ed following links (operand())
        let opened = l.ctx.fs().open_dir(&path, true);
        if l.list_dir(io, &path, opened, true, header).is_err() {
            return Ok(Status::OK);
        }
    }
    Ok(Status::code(l.status))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_strings() {
        assert_eq!(mode_string(FileKind::File, 0o644), "-rw-r--r--");
        assert_eq!(mode_string(FileKind::Dir, 0o755), "drwxr-xr-x");
        assert_eq!(mode_string(FileKind::File, 0o4755), "-rwsr-xr-x");
        assert_eq!(mode_string(FileKind::File, 0o4644), "-rwSr--r--");
        assert_eq!(mode_string(FileKind::Dir, 0o1777), "drwxrwxrwt");
        assert_eq!(mode_string(FileKind::Dir, 0o1776), "drwxrwxrwT");
        assert_eq!(mode_string(FileKind::File, 0o2750), "-rwxr-s---");
        assert_eq!(mode_string(FileKind::Symlink, 0o777), "lrwxrwxrwx");
        assert_eq!(mode_string(FileKind::Char, 0o666), "crw-rw-rw-");
    }

    #[test]
    fn devices() {
        // /dev/null is 1:3, /dev/sda1 8:1, a large minor: 259:65536
        assert_eq!(major_minor(0x103), (1, 3));
        assert_eq!(major_minor(0x801), (8, 1));
        let big = (259u64 << 8) | ((65536u64 & !0xff) << 12);
        assert_eq!(major_minor(big), (259, 65536));
    }

    #[test]
    fn indicators() {
        let f = |kind, mode| FileMeta {
            kind,
            mode: Some(mode),
            ..Default::default()
        };
        assert_eq!(
            type_indicator(Some(&f(FileKind::File, 0o755)), None, Indicator::Classify),
            "*"
        );
        assert_eq!(
            type_indicator(Some(&f(FileKind::File, 0o755)), None, Indicator::FileType),
            ""
        );
        assert_eq!(
            type_indicator(Some(&f(FileKind::Dir, 0o755)), None, Indicator::Slash),
            "/"
        );
        assert_eq!(
            type_indicator(Some(&f(FileKind::Symlink, 0o777)), None, Indicator::Slash),
            ""
        );
        assert_eq!(
            type_indicator(
                Some(&f(FileKind::Symlink, 0o777)),
                None,
                Indicator::Classify
            ),
            "@"
        );
        assert_eq!(
            type_indicator(Some(&f(FileKind::Fifo, 0o644)), None, Indicator::Classify),
            "|"
        );
        assert_eq!(
            type_indicator(Some(&f(FileKind::Socket, 0o644)), None, Indicator::FileType),
            "="
        );
        assert_eq!(
            type_indicator(None, Some(FileKind::Dir), Indicator::Classify),
            "/"
        );
        assert_eq!(type_indicator(None, None, Indicator::None), "");
    }

    #[test]
    fn attaching_names() {
        assert_eq!(
            attach(Path::new("."), OsStr::new("a")),
            PathBuf::from("./a")
        );
        assert_eq!(
            attach(Path::new("d/"), OsStr::new("a")),
            PathBuf::from("d/a")
        );
        assert_eq!(attach(Path::new("/"), OsStr::new("a")), PathBuf::from("/a"));
        assert_eq!(
            attach(Path::new("d"), OsStr::new("a")),
            PathBuf::from("d/a")
        );
        // job 322: two or more trailing slashes are trimmed to one (gnulib fts NAPPEND)
        assert_eq!(
            attach(Path::new("d//"), OsStr::new("sub")),
            PathBuf::from("d/sub")
        );
        assert_eq!(
            attach(Path::new("d///"), OsStr::new("sub")),
            PathBuf::from("d/sub")
        );
        assert_eq!(
            attach(Path::new("./d//"), OsStr::new("sub")),
            PathBuf::from("./d/sub")
        );
        // a parent of only slashes is kept whole (file_name_concat): GNU `ls -R //`
        // prints `//boot:`, `ls -R ///` `///boot:`
        assert_eq!(attach(Path::new("/"), OsStr::new("a")), PathBuf::from("/a"));
        assert_eq!(
            attach(Path::new("//"), OsStr::new("a")),
            PathBuf::from("//a")
        );
        assert_eq!(
            attach(Path::new("///"), OsStr::new("a")),
            PathBuf::from("///a")
        );
    }
}
