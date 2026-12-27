//! The walk (GNU `ftsfind.c` over fts) and the evaluation of the expression.
//!
//! Depth first, each directory read whole before its entries are visited, in `readdir`
//! order. An entry is `stat`ed only when something needs it: whether it is a directory
//! comes from `d_type` where the listing has it, so `find tree -name x` stats nothing but
//! the start points.
//!
//! 0.2.0: below a start point the walk goes by directory handle, as fts does with
//! `FTS_CWDFD`: every stat, listing, descent, link read and `-delete` is relative to the
//! open directory above the entry ([`DirHandle`]), never by the path. The kernel does not
//! resolve the whole path again for each of a million entries (find on 200 000 files:
//! 0.50 s by path, GNU 0.34 s), a directory swapped for a link mid-walk cannot lead the
//! walk outside the tree, and a path longer than `PATH_MAX` is walked. Only the start
//! points are addressed by path, as fts addresses them.

use crate::expr::*;
use crate::parse::{FindArgs, Stdout};
use crate::printf::{self, Info, LsWidths};
use crate::schema::FIND;
use gvnix_applet_api::gnu::Tz;
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{DirHandle, WriteHandle};
use std::io;

const DAY_NS: f64 = 86_400e9;
const MIN_NS: f64 = 60e9;
/// Bytes of arguments in one `-exec … {} +` command (GNU computes it from `ARG_MAX`).
const BATCH_BYTES: usize = 128 * 1024;

fn ob(s: &OsStr) -> &[u8] {
    s.as_encoded_bytes()
}

fn os(b: &[u8]) -> OsString {
    crate::platform::os_from_bytes(b)
}

/// `‘path’`, as GNU find quotes file names in messages.
pub fn qpath(p: &OsStr) -> String {
    quote_name(p, QuoteStyle::Locale)
}

/// The base name GNU matches `-name` against: the last component, trailing slashes
/// ignored (`d/` → `d`, `/` → `/`).
fn base_of(p: &[u8]) -> &[u8] {
    let mut end = p.len();
    while end > 1 && is_slash(p[end - 1]) {
        end -= 1;
    }
    let s = &p[..end];
    match s.iter().rposition(|&c| is_slash(c)) {
        Some(i) if i + 1 < s.len() => &s[i + 1..],
        _ => s,
    }
}

/// `/`, and `\` on Windows.
fn is_slash(b: u8) -> bool {
    std::path::is_separator(b.into())
}

/// A failed `stat`, kept so the message has the OS's own wording.
#[derive(Clone, Copy, Debug)]
struct Fail {
    kind: io::ErrorKind,
    raw: Option<i32>,
}

impl Fail {
    fn of(e: &io::Error) -> Fail {
        Fail {
            kind: e.kind(),
            raw: e.raw_os_error(),
        }
    }
    fn error(self) -> io::Error {
        match self.raw {
            Some(n) => io::Error::from_raw_os_error(n),
            None => io::Error::from(self.kind),
        }
    }
    fn dangling(self) -> bool {
        self.kind == io::ErrorKind::NotFound || self.is_loop()
    }
    fn is_loop(self) -> bool {
        // `ErrorKind::FilesystemLoop` is not stable to name yet
        format!("{:?}", self.kind) == "FilesystemLoop"
    }
}

type Stat = Result<FileMeta, Fail>;

struct Entry {
    path: OsString,
    /// The directory the entry was listed in, open: what its stat, link read, descent and
    /// deletion are relative to. `None` for a start point (addressed by path).
    parent: Option<Arc<DirHandle>>,
    /// Where the base name starts in `path` (for entries below a start point).
    name_at: usize,
    depth: u64,
    start: usize,
    dtype: Option<FileKind>,
    is_start: bool,
    lstat: Option<Stat>,
    stat: Option<Stat>,
    /// The error of a failed `stat` was reported (once per entry).
    reported: bool,
    target: Option<Option<Vec<u8>>>,
}

impl Entry {
    fn bytes(&self) -> &[u8] {
        ob(&self.path)
    }
    fn name(&self) -> &[u8] {
        if self.is_start {
            base_of(self.bytes())
        } else {
            &self.bytes()[self.name_at..]
        }
    }
    /// The name in its directory, for calls through [`Entry::parent`]: borrowed from the
    /// path on Unix (0.2.2: one allocation fewer per stat).
    fn leaf(&self) -> std::borrow::Cow<'_, OsStr> {
        crate::platform::os_ref(&self.bytes()[self.name_at..])
    }
}

struct Exec {
    spec: ExecSpec,
    /// `+`: the paths waiting, their size, and (for `-execdir`) their directory.
    pending: Vec<OsString>,
    bytes: usize,
    dir: Option<OsString>,
    /// `-execdir … +`: the open directory the pending names are in (0.2.0).
    at: Option<Arc<DirHandle>>,
}

struct Walker<'a> {
    a: &'a FindArgs,
    /// The expression with names, files and dates resolved.
    expr: Arc<Node>,
    ctx: &'a RunCtx,
    tz: Tz,
    now: i64,
    /// Origins of the time tests: the start of the run, and (`-daystart`) tomorrow 00:00.
    origin_now: i64,
    origin_day: i64,
    newer: Vec<i64>,
    samefile: Vec<Option<(u64, u64)>>,
    files: Vec<WriteHandle>,
    /// The first write error of each `-fprint` file (reported at the end, as GNU does
    /// when it closes the file).
    file_errs: Vec<Option<io::Error>>,
    execs: Vec<Exec>,
    rows: bool,
    term: u8,
    early: Option<EarlyFilter>,
    schema: Arc<Schema>,
    widths: LsWidths,
    prune: bool,
    quit: bool,
    stopped: bool,
    buf: Vec<u8>,
    /// `(dev, inode)` of the directories on the current path (`-L` loop check).
    ancestors: Vec<((u64, u64), OsString)>,
    /// The start point's device (`-xdev`).
    start_dev: Option<u64>,
    /// The directory of the entry last visited: GNU runs the pending `-execdir … +`
    /// commands whenever the walk moves to another directory.
    cur_dir: Option<OsString>,
}

struct View<'w, 'e, 'a> {
    e: &'e mut Entry,
    w: &'w Walker<'a>,
}

impl Info for View<'_, '_, '_> {
    fn path(&self) -> &[u8] {
        self.e.bytes()
    }
    fn name(&self) -> &[u8] {
        self.e.name()
    }
    fn start(&self) -> &[u8] {
        ob(&self.w.a.starts[self.e.start])
    }
    fn depth(&self) -> u64 {
        self.e.depth
    }
    fn meta(&mut self) -> Option<FileMeta> {
        self.w.meta(self.e).ok()
    }
    fn followed_kind(&mut self) -> Option<Result<FileKind, bool>> {
        match self.w.stat_follow(self.e) {
            Ok(m) => Some(Ok(m.kind)),
            // GNU's `N`: the target does not exist (also through a non-directory)
            Err(f)
                if matches!(
                    f.kind,
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                None
            }
            Err(f) => Some(Err(f.is_loop())),
        }
    }
    fn link_target(&mut self) -> Option<Vec<u8>> {
        self.w.link_target(self.e)
    }
    fn user(&self, uid: u32) -> Option<String> {
        self.w.user_name(uid)
    }
    fn group(&self, gid: u32) -> Option<String> {
        self.w.group_name(gid)
    }
}

impl<'a> Walker<'a> {
    /// The owner/group name (`-printf %u/%g`, `-ls`/`-fls`, `-nouser`/`-nogroup`, the
    /// `owner`/`group` columns). `RunCtx`, not `ctx.sys()`: only these answer a
    /// `GVNIX_TEST_PASSWD`/`GVNIX_TEST_GROUP` fake, which is how golden `find-ls-recent-cutoff`
    /// prints the same accounts on the host as the reference container does
    /// (`applets/stat/src/run.rs:181` reads them the same way).
    fn user_name(&self, uid: u32) -> Option<String> {
        self.ctx.passwd_by_uid(uid).ok().flatten().map(|p| p.name)
    }

    fn group_name(&self, gid: u32) -> Option<String> {
        self.ctx.group_by_gid(gid).ok().flatten().map(|g| g.name)
    }

    fn follows(&self, e: &Entry) -> bool {
        match self.a.follow {
            Follow::Never => false,
            Follow::CommandLine => e.is_start,
            Follow::Always => true,
        }
    }

    /// `stat`/`lstat` of an entry: through its directory's handle, or by path for a start
    /// point.
    fn stat_of(&self, e: &Entry, follow: bool) -> Stat {
        match &e.parent {
            Some(h) => h.metadata_at(&e.leaf(), follow),
            None => self.ctx.fs().metadata(Path::new(&e.path), follow),
        }
        .map_err(|x| Fail::of(&x))
    }

    fn lstat(&self, e: &mut Entry) -> Stat {
        if let Some(s) = &e.lstat {
            return s.clone();
        }
        let s = self.stat_of(e, false);
        e.lstat = Some(s.clone());
        s
    }

    fn stat_follow(&self, e: &mut Entry) -> Stat {
        if let Some(s) = &e.stat {
            return s.clone();
        }
        let s = self.stat_of(e, true);
        e.stat = Some(s.clone());
        s
    }

    /// Opens the directory `e` names, following a link where the walk follows them
    /// (`-L`, or `-H` for a start point).
    fn open(&self, e: &Entry) -> io::Result<DirHandle> {
        let follow = self.follows(e);
        match &e.parent {
            Some(h) if follow => h.open_dir_at_following(&e.leaf()),
            Some(h) => h.open_dir_at(&e.leaf()),
            None => self.ctx.fs().open_dir(Path::new(&e.path), follow),
        }
    }

    /// The metadata the tests see: `lstat`, or with `-L`/`-H` a `stat` where a dangling
    /// link is its own `lstat` (GNU: a broken link is a link).
    fn meta(&self, e: &mut Entry) -> Stat {
        if self.follows(e) {
            match self.stat_follow(e) {
                Err(f) if f.dangling() => self.lstat(e),
                r => r,
            }
        } else {
            self.lstat(e)
        }
    }

    /// The kind the tests see, from `d_type` when that is enough.
    fn kind(&self, e: &mut Entry) -> Option<FileKind> {
        if e.reported {
            // its `stat` failed: GNU knows no kind for it (`-type d` is false)
            return None;
        }
        if let Some(k) = e.dtype
            && k != FileKind::Other
            && (!self.follows(e) || k != FileKind::Symlink)
        {
            return Some(k);
        }
        self.meta(e).ok().map(|m| m.kind)
    }

    fn link_target(&self, e: &mut Entry) -> Option<Vec<u8>> {
        if e.target.is_none() {
            let is_link = matches!(self.lstat(e), Ok(m) if m.kind == FileKind::Symlink);
            e.target = Some(if is_link {
                match &e.parent {
                    Some(h) => h.read_link_at(&e.leaf()).ok().map(|t| ob(&t).to_vec()),
                    None => self
                        .ctx
                        .fs()
                        .read_link(Path::new(&e.path))
                        .ok()
                        .map(|t| ob(t.as_os_str()).to_vec()),
                }
            } else {
                None
            });
        }
        e.target.clone().flatten()
    }

    fn fail(&mut self, io: &mut StageIo, path: &OsStr, e: &io::Error) {
        let r = ErrRecord::new("find", format!("{}: {}", qpath(path), error_text(e)))
            .path(Path::new(path))
            .io(e);
        let _ = io.err_record(r);
    }

    fn message(&mut self, io: &mut StageIo, msg: String) {
        let _ = io.err_record(ErrRecord::new("find", msg));
    }

    /// The metadata for a test; a failure is reported once and makes the test false.
    fn need(&mut self, io: &mut StageIo, e: &mut Entry) -> Option<FileMeta> {
        match self.meta(e) {
            Ok(m) => Some(m),
            Err(f) => {
                if !e.reported {
                    e.reported = true;
                    if !(self.a.ignore_race && f.kind == io::ErrorKind::NotFound) {
                        let p = e.path.clone();
                        self.fail(io, &p, &f.error());
                    }
                }
                None
            }
        }
    }

    fn write(&mut self, io: &mut StageIo, d: &Dest, bytes: &[u8]) {
        match d {
            Dest::Stdout => {
                if io.out().bytes(bytes) == Flow::Stop {
                    self.stopped = true;
                }
            }
            Dest::Stderr => {
                let _ = io.err().bytes(bytes);
            }
            Dest::File(i) => {
                if let Some(f) = self.files.get_mut(*i)
                    && self.file_errs[*i].is_none()
                    && let Err(e) = f.write_all(bytes)
                {
                    self.file_errs[*i] = Some(e);
                }
            }
        }
    }

    /// How GNU names an output in messages.
    fn dest_name(&self, d: &Dest) -> String {
        match d {
            Dest::Stdout => quote_arg("standard output"),
            Dest::Stderr => quote_arg("standard error"),
            Dest::File(i) => qpath(&self.a.files[*i]),
        }
    }

    fn age(&self, t: i64, cmp: Cmp, n: f64, minutes: bool, daystart: bool) -> bool {
        let o = if daystart {
            self.origin_day
        } else {
            self.origin_now
        } as f64;
        let t = t as f64;
        if minutes {
            let r = o - n * MIN_NS;
            match cmp {
                Cmp::Gt => t < r,
                Cmp::Lt => t > r,
                Cmp::Eq => t > r && t <= r + MIN_NS,
            }
        } else {
            match cmp {
                Cmp::Gt => t < o - (n + 1.0) * DAY_NS,
                Cmp::Lt => t > o - n * DAY_NS - 1e9,
                Cmp::Eq => t > o - (n + 1.0) * DAY_NS && t <= o - n * DAY_NS,
            }
        }
    }

    fn test(&mut self, io: &mut StageIo, t: &Test, e: &mut Entry) -> bool {
        match t {
            Test::True => true,
            Test::False => false,
            Test::Name(g) => g.matches(e.name()),
            Test::Path(g) => g.matches(&gvnix_applet_api::slashes(e.bytes())),
            Test::Regex(r) => r.full_match(&gvnix_applet_api::slashes(e.bytes())),
            Test::LName(g) => self.link_target(e).is_some_and(|t| g.matches(&t)),
            Test::Type(set) => match self.kind(e) {
                Some(k) => set[kind_index(k)],
                None => {
                    self.need(io, e);
                    false
                }
            },
            Test::XType(set) => {
                let k = if self.follows(e) {
                    self.lstat(e).ok().map(|m| m.kind)
                } else {
                    match self.stat_follow(e) {
                        Ok(m) => Some(m.kind),
                        Err(_) => self.lstat(e).ok().map(|m| m.kind),
                    }
                };
                k.is_some_and(|k| set[kind_index(k)])
            }
            Test::Size { cmp, n, unit } => self
                .need(io, e)
                .is_some_and(|m| cmp.test_u64(m.size.div_ceil(*unit), *n)),
            Test::Empty => match self.need(io, e) {
                Some(m) if m.kind == FileKind::File => m.size == 0,
                Some(m) if m.kind == FileKind::Dir => match self.open(e) {
                    Ok(h) => match h.entries() {
                        (v, None) => v.is_empty(),
                        (_, Some(err)) => {
                            let p = e.path.clone();
                            self.fail(io, &p, &err);
                            false
                        }
                    },
                    Err(err) => {
                        let p = e.path.clone();
                        self.fail(io, &p, &err);
                        false
                    }
                },
                _ => false,
            },
            Test::Age {
                of,
                cmp,
                n,
                minutes,
                daystart,
            } => self
                .need(io, e)
                .and_then(|m| of.of(&m))
                .is_some_and(|t| self.age(t, *cmp, *n, *minutes, *daystart)),
            // days from the last status change to the last access (measured: GNU 4.9)
            Test::Used(cmp, n) => self.need(io, e).is_some_and(|m| {
                let (Some(a), Some(c)) = (m.atime, m.ctime) else {
                    return false;
                };
                let d = (a - c) as f64 / DAY_NS;
                match cmp {
                    Cmp::Gt => d > *n,
                    Cmp::Lt => d > 0.0 && d < *n,
                    Cmp::Eq => d > 0.0 && d > n - 1.0 && d <= *n,
                }
            }),
            Test::Newer { of, slot, .. } => {
                let r = self.newer[*slot];
                self.need(io, e)
                    .and_then(|m| of.of(&m))
                    .is_some_and(|t| t > r)
            }
            Test::User(w) | Test::Group(w) => {
                let id = match w {
                    Who::Id(i) => Some(*i),
                    Who::Name(_) => None,
                };
                let user = matches!(t, Test::User(_));
                self.need(io, e)
                    .is_some_and(|m| id.is_some() && if user { m.uid == id } else { m.gid == id })
            }
            Test::Uid(c, n) => self
                .need(io, e)
                .is_some_and(|m| c.test_u64(u64::from(m.uid.unwrap_or(0)), *n)),
            Test::Gid(c, n) => self
                .need(io, e)
                .is_some_and(|m| c.test_u64(u64::from(m.gid.unwrap_or(0)), *n)),
            Test::NoUser => self
                .need(io, e)
                .is_some_and(|m| self.user_name(m.uid.unwrap_or(0)).is_none()),
            Test::NoGroup => self
                .need(io, e)
                .is_some_and(|m| self.group_name(m.gid.unwrap_or(0)).is_none()),
            Test::Perm(k, file_bits, dir_bits) => self.need(io, e).is_some_and(|m| {
                let mode = m.mode.unwrap_or(0) & 0o7777;
                let bits = if m.kind == FileKind::Dir {
                    dir_bits
                } else {
                    file_bits
                };
                match k {
                    PermKind::Exact => mode == *bits,
                    PermKind::All => mode & bits == *bits,
                    PermKind::Any => *bits == 0 || mode & bits != 0,
                }
            }),
            Test::Links(c, n) => self
                .need(io, e)
                .is_some_and(|m| c.test_u64(m.nlink.unwrap_or(0), *n)),
            Test::Inum(c, n) => self
                .need(io, e)
                .is_some_and(|m| c.test_u64(m.inode.unwrap_or(0), *n)),
            Test::SameFile(_, slot) => {
                let want = self.samefile[*slot];
                self.need(io, e)
                    .is_some_and(|m| want.is_some() && m.identity() == want)
            }
            Test::Readable => self.ctx.fs().access(Path::new(&e.path), Access::Read),
            Test::Writable => self.ctx.fs().access(Path::new(&e.path), Access::Write),
            Test::Executable => self.ctx.fs().access(Path::new(&e.path), Access::Exec),
        }
    }

    fn eval(&mut self, io: &mut StageIo, n: &Node, e: &mut Entry) -> bool {
        // `-quit` ends the evaluation where it stands (`find -quit` prints nothing)
        if self.stopped || self.quit {
            return false;
        }
        match n {
            Node::Test(t) => self.test(io, t, e),
            Node::Act(a) => self.act(io, a, e),
            Node::Not(x) => !self.eval(io, x, e),
            Node::And(x, y) => self.eval(io, x, e) && self.eval(io, y, e),
            Node::Or(x, y) => self.eval(io, x, e) || self.eval(io, y, e),
            Node::Comma(x, y) => {
                self.eval(io, x, e);
                self.eval(io, y, e)
            }
        }
    }

    fn act(&mut self, io: &mut StageIo, a: &Act, e: &mut Entry) -> bool {
        match a {
            Act::Print(d, term) => {
                if self.rows && *d == Dest::Stdout {
                    self.emit_row(io, e);
                } else {
                    let mut b = std::mem::take(&mut self.buf);
                    b.clear();
                    b.extend_from_slice(e.bytes());
                    b.push(*term);
                    self.write(io, d, &b);
                    self.buf = b;
                }
                true
            }
            Act::Printf(d, f) => {
                if f.needs_stat && self.need(io, e).is_none() {
                    return true;
                }
                let mut out = printf::Rendered::default();
                let tz = self.tz;
                let mut overflow = 0;
                printf::render(f, &mut View { e, w: self }, &tz, &mut out, &mut overflow);
                for _ in 0..overflow {
                    let name = self.dest_name(d);
                    self.message(io, format!("{name}: Value too large for defined data type"));
                }
                for part in &out.parts {
                    match part {
                        printf::Part::Bytes(b) => self.write(io, d, b),
                        // a run as wide as `%2000000000p` asks: written in pieces
                        printf::Part::Run(c, n) => {
                            let chunk = vec![*c; 64 * 1024];
                            let mut left = *n;
                            while left > 0 && !self.stopped {
                                let k = left.min(chunk.len());
                                self.write(io, d, &chunk[..k]);
                                left -= k;
                            }
                        }
                    }
                }
                true
            }
            Act::Ls(d) => {
                let Some(m) = self.need(io, e) else {
                    return true;
                };
                let mut out = Vec::new();
                let mut widths = std::mem::take(&mut self.widths);
                let tz = self.tz;
                let now = self.now;
                printf::ls_line(
                    &mut View { e, w: self },
                    &m,
                    &mut widths,
                    now,
                    &tz,
                    &mut out,
                );
                self.widths = widths;
                self.write(io, d, &out);
                true
            }
            Act::Prune => {
                if !self.a.depth {
                    self.prune = true;
                }
                true
            }
            Act::Quit => {
                self.quit = true;
                true
            }
            Act::Delete => self.delete(io, e),
            Act::Exec(i) => self.exec(io, *i, e),
        }
    }

    fn delete(&mut self, io: &mut StageIo, e: &mut Entry) -> bool {
        if e.name() == b"." {
            // GNU leaves the start point `.` alone
            return true;
        }
        let dir = match e.dtype {
            Some(FileKind::Dir) => true,
            Some(k) if k != FileKind::Other && !e.is_start => false,
            _ => matches!(self.lstat(e), Ok(m) if m.kind == FileKind::Dir),
        };
        let r = match &e.parent {
            Some(h) => h.remove_at(&e.leaf(), dir),
            None => {
                let p = Path::new(&e.path);
                if dir {
                    self.ctx.fs().remove_dir(p)
                } else {
                    self.ctx.fs().remove_file(p)
                }
            }
        };
        match r {
            Ok(()) => true,
            Err(err) => {
                let path = e.path.clone();
                self.message(
                    io,
                    format!("cannot delete {}: {}", qpath(&path), error_text(&err)),
                );
                false
            }
        }
    }

    /// `-execdir`: the entry's directory and the `./name` argument.
    fn dir_and_arg(e: &Entry) -> (OsString, OsString) {
        let p = e.bytes();
        let mut end = p.len();
        while end > 1 && is_slash(p[end - 1]) {
            end -= 1;
        }
        let s = &p[..end];
        if s == b"/" {
            return (OsString::from("/"), OsString::from("/"));
        }
        // GNU's `base_name` keeps trailing slashes (`d/` → `./d/`)
        let (dir, base) = match s.iter().rposition(|&c| is_slash(c)) {
            Some(0) => (OsString::from("/"), &p[1..]),
            Some(i) => (os(&s[..i]), &p[i + 1..]),
            None => (OsString::from("."), p),
        };
        let mut arg = OsString::from("./");
        arg.push(os(base));
        (dir, arg)
    }

    fn exec(&mut self, io: &mut StageIo, i: usize, e: &mut Entry) -> bool {
        let dir_form = self.execs[i].spec.dir;
        let (dir, arg) = if dir_form {
            Self::dir_and_arg(e)
        } else {
            (OsString::from("."), e.path.clone())
        };
        // `-execdir` below a start point runs in the entry's directory by descriptor
        let at = if dir_form { e.parent.clone() } else { None };
        if self.execs[i].spec.batch {
            if dir_form
                && self.execs[i].dir.as_ref() != Some(&dir)
                && !self.execs[i].pending.is_empty()
            {
                self.flush_exec(io, i);
            }
            let x = &mut self.execs[i];
            x.dir = Some(dir);
            x.at = at;
            x.bytes += arg.len() + 1;
            x.pending.push(arg);
            if x.bytes >= BATCH_BYTES {
                self.flush_exec(io, i);
            }
            return true;
        }
        let argv: Vec<OsString> = self.execs[i]
            .spec
            .argv
            .iter()
            .map(|a| replace_braces(a, &arg))
            .collect();
        self.run_command(io, &dir, at.as_deref(), &argv, false)
    }

    /// Runs one command; `true` when it exited 0.
    fn run_command(
        &mut self,
        io: &mut StageIo,
        dir: &OsStr,
        at: Option<&DirHandle>,
        argv: &[OsString],
        batch: bool,
    ) -> bool {
        let spawned = match at {
            Some(h) => self
                .ctx
                .spawn_external_at(h, &argv[0], &argv[1..], &EnvDelta::default()),
            None => self.ctx.spawn_external_in(
                Path::new(dir),
                &argv[0],
                &argv[1..],
                &EnvDelta::default(),
            ),
        };
        let child = match spawned {
            Ok(c) => c,
            Err(RunError::Io(err)) => {
                // GNU's child reports the failed exec and exits 127: as any other failing
                // command, that is find's status for `-exec … +` (0.2.5; it stayed 0) and
                // only false for `-exec … ;`
                let a0 = argv[0].clone();
                let line = format!("find: {}: {}", qpath(&a0), error_text(&err));
                let _ = io.out().flush();
                let _ = io.err().line(line.as_bytes());
                if batch {
                    io.set_failed(1);
                }
                return false;
            }
            Err(other) => {
                self.message(io, other.to_string());
                return false;
            }
        };
        match child.pipe_out(io.out(), self.ctx) {
            Ok(ChildExit::Code(0)) => true,
            Ok(ChildExit::Code(_)) => {
                if batch {
                    io.set_failed(1);
                }
                false
            }
            Ok(ChildExit::Signal(s)) => {
                let a0 = argv[0].clone();
                let msg = format!("{} terminated by signal {s}", qpath(&a0));
                if batch {
                    self.message(io, msg);
                } else {
                    // `-exec … ;` is only false: the status stays
                    let _ = io.out().flush();
                    let _ = io.err().line(format!("find: {msg}").as_bytes());
                }
                false
            }
            Err(err) => {
                self.message(io, err.to_string());
                false
            }
        }
    }

    fn flush_exec(&mut self, io: &mut StageIo, i: usize) {
        let x = &mut self.execs[i];
        if x.pending.is_empty() {
            return;
        }
        let paths = std::mem::take(&mut x.pending);
        x.bytes = 0;
        let dir = x.dir.clone().unwrap_or_else(|| OsString::from("."));
        let at = x.at.take();
        let mut argv: Vec<OsString> = Vec::new();
        for a in &x.spec.argv {
            if ob(a) == b"{}" {
                argv.extend(paths.iter().cloned());
            } else {
                argv.push(a.clone());
            }
        }
        self.run_command(io, &dir, at.as_deref(), &argv, true);
    }

    fn emit_row(&mut self, io: &mut StageIo, e: &mut Entry) {
        if io.out().renders_text() {
            let mut b = std::mem::take(&mut self.buf);
            b.clear();
            b.extend_from_slice(e.bytes());
            b.push(self.term);
            self.write(io, &Dest::Stdout, &b);
            self.buf = b;
            return;
        }
        let s = self.schema.clone();
        let p = |f: FieldId| s.is_present(f);
        let stat_fields = [
            FIND::SIZE,
            FIND::MODE,
            FIND::UID,
            FIND::GID,
            FIND::OWNER,
            FIND::GROUP,
            FIND::MTIME,
            FIND::ATIME,
            FIND::CTIME,
            FIND::BTIME,
            FIND::INODE,
            FIND::NLINK,
        ];
        let kind = if p(FIND::KIND) { self.kind(e) } else { None };
        let needs_meta = stat_fields.iter().any(|&f| p(f)) || (p(FIND::KIND) && kind.is_none());
        let m = if needs_meta { self.need(io, e) } else { None };
        let target = if p(FIND::TARGET) {
            self.link_target(e)
        } else {
            None
        };
        let opt_u = |v: Option<u64>| v.map_or(Value::Null, Value::U64);
        let time = |v: Option<i64>| v.map_or(Value::Null, Value::Time);
        let m = m.as_ref();
        let uid = m.and_then(|m| m.uid);
        let gid = m.and_then(|m| m.gid);
        let mut b = io.out().row();
        if p(FIND::PATH) {
            b = b.set(FIND::PATH, e.path.as_os_str());
        }
        if p(FIND::NAME) {
            b = b.set(FIND::NAME, os(e.name()).as_os_str());
        }
        if p(FIND::DEPTH) {
            b = b.set(FIND::DEPTH, Value::U64(e.depth));
        }
        if p(FIND::KIND) {
            b = b.set(
                FIND::KIND,
                kind.map_or(Value::Null, |k| Value::from(k.name())),
            );
        }
        if p(FIND::SIZE) {
            b = b.set(FIND::SIZE, opt_u(m.map(|m| m.size)));
        }
        if p(FIND::MODE) {
            b = b.set(
                FIND::MODE,
                opt_u(m.and_then(|m| m.mode).map(|x| u64::from(x & 0o7777))),
            );
        }
        if p(FIND::UID) {
            b = b.set(FIND::UID, opt_u(uid.map(u64::from)));
        }
        if p(FIND::GID) {
            b = b.set(FIND::GID, opt_u(gid.map(u64::from)));
        }
        if p(FIND::OWNER) {
            let n = uid.and_then(|u| self.user_name(u));
            b = b.set(FIND::OWNER, n.map_or(Value::Null, Value::from));
        }
        if p(FIND::GROUP) {
            let n = gid.and_then(|g| self.group_name(g));
            b = b.set(FIND::GROUP, n.map_or(Value::Null, Value::from));
        }
        if p(FIND::MTIME) {
            b = b.set(FIND::MTIME, time(m.and_then(|m| m.mtime)));
        }
        if p(FIND::ATIME) {
            b = b.set(FIND::ATIME, time(m.and_then(|m| m.atime)));
        }
        if p(FIND::CTIME) {
            b = b.set(FIND::CTIME, time(m.and_then(|m| m.ctime)));
        }
        if p(FIND::BTIME) {
            b = b.set(FIND::BTIME, time(m.and_then(|m| m.btime)));
        }
        if p(FIND::INODE) {
            b = b.set(FIND::INODE, opt_u(m.and_then(|m| m.inode)));
        }
        if p(FIND::NLINK) {
            b = b.set(FIND::NLINK, opt_u(m.and_then(|m| m.nlink)));
        }
        if p(FIND::TARGET) {
            b = b.set(
                FIND::TARGET,
                target.map_or(Value::Null, |t| Value::from(os(&t).as_os_str())),
            );
        }
        if b.emit() == Flow::Stop {
            self.stopped = true;
        }
    }

    /// Evaluates the expression for one entry, unless a pushed `WHERE` already rejects its
    /// row and nothing else could come of evaluating it.
    fn visit(&mut self, io: &mut StageIo, e: &mut Entry) {
        if e.depth < self.a.mindepth {
            return;
        }
        if let Some(f) = &self.early
            && !self.a.side_effects
            && !f.keeps(
                &f.row()
                    .set(FIND::PATH, e.path.as_os_str())
                    .set(FIND::NAME, os(e.name()).as_os_str())
                    .set(FIND::DEPTH, Value::U64(e.depth)),
            )
        {
            return;
        }
        if self.execs.iter().any(|x| x.spec.dir && x.spec.batch) {
            let (dir, _) = Self::dir_and_arg(e);
            if self.cur_dir.as_ref() != Some(&dir) {
                for i in 0..self.execs.len() {
                    if self.execs[i].spec.dir {
                        self.flush_exec(io, i);
                    }
                }
                self.cur_dir = Some(dir);
            }
        }
        let expr = self.expr.clone();
        self.eval(io, &expr, e);
    }

    /// Whether to descend into `e` (`Some(identity)`), checking `-maxdepth`, `-xdev` and,
    /// with `-L`, file system loops.
    fn descend(&mut self, e: &mut Entry) -> Option<Option<(u64, u64)>> {
        if e.reported || self.a.maxdepth.is_some_and(|m| e.depth >= m) {
            return None;
        }
        if self.kind(e) != Some(FileKind::Dir) {
            return None;
        }
        if !self.a.xdev && self.a.follow == Follow::Never {
            return Some(None);
        }
        let m = self.meta(e).ok()?;
        if self.a.xdev && m.dev.is_some() && m.dev != self.start_dev {
            return None;
        }
        Some(m.identity())
    }

    /// With `-L`: whether `e` is a directory already on the current path (reported).
    fn loops(&mut self, io: &mut StageIo, e: &mut Entry) -> bool {
        if self.a.follow == Follow::Never || self.kind(e) != Some(FileKind::Dir) {
            return false;
        }
        let Some(id) = self.meta(e).ok().and_then(|m| m.identity()) else {
            return false;
        };
        let Some((_, anc)) = self.ancestors.iter().find(|(a, _)| *a == id) else {
            return false;
        };
        let anc = anc.clone();
        let p = e.path.clone();
        self.message(
            io,
            format!(
                "File system loop detected; {} is part of the same file system loop as {}.",
                qpath(&p),
                qpath(&anc)
            ),
        );
        true
    }

    /// Opens the directory `e` and lists it: the handle its children are reached through,
    /// and their names and `d_type`s. A listing cut short by an error keeps what it read.
    #[allow(clippy::type_complexity)]
    fn read_children(
        &mut self,
        io: &mut StageIo,
        e: &Entry,
    ) -> Option<(Arc<DirHandle>, Vec<(OsString, Option<FileKind>)>)> {
        let h = match self.open(e) {
            Ok(h) => h,
            Err(err) => {
                let p = e.path.clone();
                self.fail(io, &p, &err);
                return None;
            }
        };
        let (entries, err) = h.entries();
        if let Some(err) = err {
            let p = e.path.clone();
            self.fail(io, &p, &err);
        }
        let v = entries.into_iter().map(|d| (d.name, d.kind)).collect();
        Some((Arc::new(h), v))
    }

    fn child(parent: &Entry, h: &Arc<DirHandle>, name: OsString, kind: Option<FileKind>) -> Entry {
        let pb = parent.bytes();
        let mut path = OsString::with_capacity(pb.len() + name.len() + 1);
        path.push(&parent.path);
        path.push(gvnix_applet_api::joint(pb));
        let name_at = path.len();
        path.push(&name);
        Entry {
            path,
            parent: Some(h.clone()),
            name_at,
            depth: parent.depth + 1,
            start: parent.start,
            dtype: kind,
            is_start: false,
            lstat: None,
            stat: None,
            reported: false,
            target: None,
        }
    }

    fn walk_start(&mut self, io: &mut StageIo, si: usize) {
        let p = self.a.starts[si].clone();
        let mut e = Entry {
            path: p.clone(),
            parent: None,
            name_at: 0,
            depth: 0,
            start: si,
            dtype: None,
            is_start: true,
            lstat: None,
            stat: None,
            reported: false,
            target: None,
        };
        if ob(&p).is_empty() {
            self.fail(io, &p, &io::Error::from_raw_os_error(2));
            return;
        }
        match self.meta(&mut e) {
            Ok(m) => self.start_dev = m.dev,
            Err(f) => {
                self.fail(io, &p, &f.error());
                return;
            }
        }
        self.ancestors.clear();
        struct Frame {
            dir: Entry,
            h: Arc<DirHandle>,
            children: std::vec::IntoIter<(OsString, Option<FileKind>)>,
            pushed: bool,
        }
        let mut stack: Vec<Frame> = Vec::new();
        let mut next = Some(e);
        loop {
            if self.ctx.cancelled() {
                self.stopped = true;
            }
            if self.stopped || self.quit {
                break;
            }
            if let Some(mut e) = next.take() {
                // a directory that loops back (`-L`) is reported, not visited (fts FTS_DC)
                if !e.is_start && self.loops(io, &mut e) {
                    continue;
                }
                // fts stats every directory before handing it out (at -maxdepth too): a
                // failure is reported first, and the entry is visited but not entered
                if !e.is_start && e.dtype.is_none_or(|k| k == FileKind::Dir) {
                    let _ = self.need(io, &mut e);
                }
                self.prune = false;
                if !self.a.depth {
                    self.visit(io, &mut e);
                    if self.quit || self.stopped {
                        break;
                    }
                }
                if !self.prune
                    && let Some(ident) = self.descend(&mut e)
                    && let Some((h, children)) = self.read_children(io, &e)
                {
                    if let Some(id) = ident {
                        self.ancestors.push((id, e.path.clone()));
                    }
                    stack.push(Frame {
                        dir: e,
                        h,
                        children: children.into_iter(),
                        pushed: ident.is_some(),
                    });
                } else if self.a.depth {
                    self.visit(io, &mut e);
                }
                continue;
            }
            let Some(top) = stack.last_mut() else { break };
            if let Some((name, kind)) = top.children.next() {
                next = Some(Self::child(&top.dir, &top.h, name, kind));
            } else if let Some(mut f) = stack.pop() {
                if f.pushed {
                    self.ancestors.pop();
                }
                if self.a.depth {
                    self.visit(io, &mut f.dir);
                }
            }
        }
    }
}

/// Every `{}` in `a` replaced by `path` (GNU replaces it inside words too).
fn replace_braces(a: &OsStr, path: &OsStr) -> OsString {
    let ab = ob(a);
    if !ab.windows(2).any(|w| w == b"{}") {
        return a.to_os_string();
    }
    let mut out = OsString::new();
    let mut i = 0;
    let mut last = 0;
    while i + 1 < ab.len() {
        if &ab[i..i + 2] == b"{}" {
            out.push(os(&ab[last..i]));
            out.push(path);
            i += 2;
            last = i;
        } else {
            i += 1;
        }
    }
    out.push(os(&ab[last..]));
    out
}

/// Resolves `-user NAME`/`-group NAME` in place; the first unknown name is the error.
fn resolve_names(n: &mut Node, ctx: &RunCtx, bad: &mut Option<String>) {
    match n {
        Node::Not(a) => resolve_names(a, ctx, bad),
        Node::And(a, b) | Node::Or(a, b) | Node::Comma(a, b) => {
            resolve_names(a, ctx, bad);
            resolve_names(b, ctx, bad);
        }
        Node::Test(t @ (Test::User(Who::Name(_)) | Test::Group(Who::Name(_)))) => {
            let user = matches!(t, Test::User(_));
            let (Test::User(Who::Name(s)) | Test::Group(Who::Name(s))) = t else {
                return;
            };
            let numeric = || {
                s.bytes()
                    .all(|c| c.is_ascii_digit())
                    .then(|| s.parse::<u32>().ok())
                    .flatten()
            };
            let id = if user {
                ctx.sys().user_id(s)
            } else {
                ctx.sys().group_id(s)
            }
            .or_else(numeric);
            match id {
                Some(i) => {
                    *t = if user {
                        Test::User(Who::Id(i))
                    } else {
                        Test::Group(Who::Id(i))
                    }
                }
                None if bad.is_none() => {
                    *bad = Some(if user {
                        format!("{} is not the name of a known user", quote_arg(s))
                    } else {
                        format!("{} is not the name of an existing group", quote_arg(s))
                    });
                }
                None => {}
            }
        }
        _ => {}
    }
}

pub fn run(a: &FindArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let tz = a.tz;
    let now = ctx.now();
    if let Some((word, pred)) = &a.misplaced {
        let mut msg = format!(
            "paths must precede expression: `{}'",
            word.to_string_lossy() // lint: allow(lossy) message
        );
        if let Some(p) = pred
            && ctx.fs().metadata(Path::new(word), false).is_ok()
        {
            msg.push_str(&format!(
                "\nfind: possible unquoted pattern after predicate `{p}'?"
            ));
        }
        let _ = io.err_record(ErrRecord::new("find", msg));
        return Ok(Status::code(1));
    }
    for w in &a.warnings {
        let _ = io.err().line(&[&b"find: "[..], w].concat());
    }
    // GNU refuses -execdir when PATH has `.`, an empty entry or a relative directory
    // (an unset PATH is not checked)
    if a.execs.iter().any(|x| x.dir)
        && let Some(path) = ctx.env("PATH")
    {
        for entry in ob(path).split(|&c| c == b':') {
            if entry.is_empty() || entry == b"." {
                let _ = io.err_record(ErrRecord::new(
                    "find",
                    "The current directory is included in the PATH environment variable, which is insecure in combination with the -execdir action of find.  Please remove the current directory from your $PATH (that is, remove \".\", doubled colons, or leading or trailing colons)",
                ));
                return Ok(Status::code(1));
            }
            if !entry.starts_with(b"/") {
                let _ = io.err_record(ErrRecord::new(
                    "find",
                    format!(
                        "The relative path {} is included in the PATH environment variable, which is insecure in combination with the -execdir action of find.  Please remove that entry from $PATH",
                        qpath(&os(entry))
                    ),
                ));
                return Ok(Status::code(1));
            }
        }
    }
    let fatal = |io: &mut StageIo, msg: String| {
        let _ = io.err_record(ErrRecord::new("find", msg));
        Ok(Status::code(1))
    };
    let fatal_io = |io: &mut StageIo, p: &OsStr, e: &io::Error| {
        let r = ErrRecord::new("find", format!("{}: {}", qpath(p), error_text(e)))
            .path(Path::new(p))
            .io(e);
        let _ = io.err_record(r);
        Ok(Status::code(1))
    };
    // what GNU resolves while parsing: names, reference files and dates, output files
    let mut expr = a.expr.clone();
    let mut bad = None;
    resolve_names(&mut expr, ctx, &mut bad);
    if let Some(m) = bad {
        return fatal(io, m);
    }
    let follow_refs = a.follow != Follow::Never;
    let mut newer = Vec::new();
    for r in &a.newer {
        newer.push(match r {
            NewerRef::Date(d) => match gvnix_applet_api::gnu::parse_gnu_date_zoned(
                d,
                gvnix_applet_api::gnu::Timestamp::from_nanos(now),
                tz,
            )
            .and_then(|t| {
                t.to_nanos()
                    .ok_or(gvnix_applet_api::gnu::GnuParseError::Overflow)
            }) {
                Ok(t) => t,
                Err(gvnix_applet_api::gnu::GnuParseError::Unsupported) => {
                    return fatal(
                        io,
                        format!(
                            "{}: this form of date is not supported by gvnix yet (month and weekday names, M/D/Y)",
                            quote_arg(d)
                        ),
                    );
                }
                Err(_) => {
                    return fatal(
                        io,
                        format!(
                            "I cannot figure out how to interpret {} as a date or time",
                            quote_arg(d)
                        ),
                    );
                }
            },
            NewerRef::File(f, of) => match ctx.fs().metadata(Path::new(f), follow_refs) {
                Ok(m) => match of.of(&m) {
                    Some(t) => t,
                    None => {
                        return fatal(
                            io,
                            "This system does not provide a way to find the birth time of a file."
                                .into(),
                        );
                    }
                },
                Err(err) => return fatal_io(io, f, &err),
            },
        });
    }
    let mut samefile = Vec::new();
    for f in &a.samefiles {
        match ctx.fs().metadata(Path::new(f), follow_refs) {
            Ok(m) => samefile.push(m.identity()),
            Err(err) => return fatal_io(io, f, &err),
        }
    }
    let mut files = Vec::new();
    for f in &a.files {
        match ctx.fs().open_write(Path::new(f), WriteOpts::truncate()) {
            Ok(h) => files.push(h),
            Err(err) => return fatal_io(io, f, &err),
        }
    }
    // GNU's `-daystart` origin, from findutils 4.9.0: `find/util.c:1025-1027` sets
    // `cur_day_start` to `start_time - DAYSECS`, and `parse_daystart`
    // (`find/parser.c:851-871`, called by the flag) adds `DAYSECS` back, zeroes `tv_nsec`
    // and subtracts `localtime(now)`'s `tm_hour*3600 + tm_min*60 + tm_sec`. That is an
    // offset subtraction, and the offset is the one `localtime` answers for *`now`*: not
    // the file's, and not the one in effect at the midnight it names. `localtime` is also
    // all it knows about the zone: it never looks for a midnight, so the day of a change is
    // 23 or 25 hours long and a day whose clock jumps at 00:00 has no local midnight at all
    // — findutils answers with an instant either way, because it subtracts a time of day.
    // `(secs + off).div_euclid(86_400) * 86_400 - off` with `off = tz.offset_at(secs)` is
    // the same instant (`secs` minus its local time of day); `offset_at` is the core's glibc
    // 2.39 port, `crates/gvnix-applet-api/src/gnu/tz.rs:246`, and it is asked for `now`
    // alone. A single fixed offset for every instant is what was
    // wrong: it puts the start of today out by an hour on either side of a change, and by
    // nothing at all in a zone that never changes. Goldens `find-daystart-tz-new-york` (a
    // winter day, an hour off UTC), `find-daystart-tz-change` (the day of a change, where
    // the day's start follows the flag of `now`) and `find-daystart-tz-midnight-gap`
    // (Santiago, a day that starts inside a gap) pin the three against the reference; the
    // last two name their own clock with `GVNIX_TEST_NOW`.
    let ns = 1_000_000_000i64;
    let secs = now.div_euclid(ns);
    let off = i64::from(tz.offset_at(secs));
    let midnight = (secs + off).div_euclid(86_400).saturating_mul(86_400) - off;
    let mut w = Walker {
        a,
        expr: Arc::new(expr),
        ctx,
        tz,
        now,
        origin_now: now,
        origin_day: midnight.saturating_add(86_400).saturating_mul(ns),
        newer,
        samefile,
        file_errs: files.iter().map(|_| None).collect(),
        files,
        execs: a
            .execs
            .iter()
            .map(|s| Exec {
                spec: s.clone(),
                pending: Vec::new(),
                bytes: 0,
                dir: None,
                at: None,
            })
            .collect(),
        rows: matches!(a.stdout, Stdout::Rows(_)),
        term: match a.stdout {
            Stdout::Rows(t) => t,
            _ => b'\n',
        },
        early: io.early_filter().cloned(),
        schema: io.out().schema().clone(),
        widths: LsWidths::default(),
        prune: false,
        quit: false,
        stopped: false,
        buf: Vec::new(),
        ancestors: Vec::new(),
        start_dev: None,
        cur_dir: None,
    };
    for si in 0..a.starts.len() {
        if w.quit || w.stopped {
            break;
        }
        w.walk_start(io, si);
    }
    for i in 0..w.execs.len() {
        w.flush_exec(io, i);
    }
    for i in 0..w.files.len() {
        let r = w.files[i].flush();
        let err = w.file_errs[i].take().or(r.err());
        if let Some(e) = err {
            let p = a.files[i].clone();
            w.fail(io, &p, &e);
        }
    }
    // GNU (close_stdout): "‘standard output’: <error>", then "write error"; the core's
    // own report is taken so it is not printed a second time
    let _ = io.out().flush();
    if let Some(e) = io.out().take_error()
        && e.kind() != io::ErrorKind::BrokenPipe
    {
        let msg = format!("{}: {}", quote_arg("standard output"), error_text(&e));
        let _ = io.err_record(ErrRecord::new("find", msg));
        let _ = io.err_record(ErrRecord::new("find", "write error"));
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_names() {
        assert_eq!(base_of(b"d/"), b"d");
        assert_eq!(base_of(b"/"), b"/");
        assert_eq!(base_of(b"./a"), b"a");
        assert_eq!(base_of(b"."), b".");
        assert_eq!(base_of(b"a//"), b"a");
    }

    #[test]
    fn braces() {
        assert_eq!(
            replace_braces(OsStr::new("x{}y{}"), OsStr::new("P")),
            OsString::from("xPyP")
        );
        assert_eq!(replace_braces(OsStr::new("{"), OsStr::new("P")), "{");
    }

    #[test]
    fn execdir_split() {
        let e = |p: &str, start: bool| Entry {
            path: p.into(),
            parent: None,
            name_at: p.rfind('/').map_or(0, |i| i + 1),
            depth: 0,
            start: 0,
            dtype: None,
            is_start: start,
            lstat: None,
            stat: None,
            reported: false,
            target: None,
        };
        let d = |p: &str, s: bool| Walker::dir_and_arg(&e(p, s));
        assert_eq!(d("d", true), (".".into(), "./d".into()));
        assert_eq!(d("d/f", false), ("d".into(), "./f".into()));
        assert_eq!(d("/x", false), ("/".into(), "./x".into()));
        assert_eq!(d("d/", true), (".".into(), "./d/".into()));
    }
}
