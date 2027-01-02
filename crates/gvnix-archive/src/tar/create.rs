//! `-c`, `-r` and `-u`: writing members (`create.c`, `update.c`).
//!
//! A tree is walked with open folders: a folder that is swapped for a link meanwhile does not
//! lead the walk anywhere else.

use super::args::{Mode, When};
use super::filter::{Method, Packer};
use super::header::{BLOCK, Stamp, flag};
use super::list::Shown;
use super::names::{Cuts, Pattern, colon};
use super::reader::{Fail, Format, Reader};
use super::work::{Event, Halt, Names, Raw, Run};
use super::writer::{Entry, Root, headers, pax_name};
use gvnix_applet_api::fs::{At, FileMeta, ReadHandle, WriteHandle};
use gvnix_applet_api::prelude::*;
use gvnix_compress::frame::CHUNK;
use gvnix_compress::opts::os_from_bytes;
use std::collections::HashMap;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::time::Instant;

/// Where the archive goes.
struct Sink {
    /// `None`: to the stage output.
    file: Option<WriteHandle>,
    packer: Option<Packer>,
    buf: Vec<u8>,
    /// Bytes of the archive so far, those before the new members included.
    pos: u64,
}

impl Sink {
    fn new(file: Option<WriteHandle>, m: Option<Method>, pos: u64) -> io::Result<Sink> {
        Ok(Sink {
            file,
            packer: m.map(Packer::new).transpose()?,
            buf: Vec::with_capacity(2 * CHUNK),
            pos,
        })
    }

    fn put(&mut self, run: &mut Run<'_>, b: &[u8]) -> Result<(), Halt> {
        self.pos += b.len() as u64;
        self.buf.extend_from_slice(b);
        if self.buf.len() >= CHUNK {
            self.push(run)?;
        }
        Ok(())
    }

    fn zeros(&mut self, run: &mut Run<'_>, mut n: u64) -> Result<(), Halt> {
        let z = [0; 8192];
        while n > 0 {
            let k = n.min(z.len() as u64) as usize;
            self.put(run, &z[..k])?;
            n -= k as u64;
            run.alive()?;
        }
        Ok(())
    }

    /// Writes what is in the buffer.
    fn push(&mut self, run: &mut Run<'_>) -> Result<(), Halt> {
        let Sink {
            file, packer, buf, ..
        } = self;
        let mut closed = false;
        let mut out = target(file, run.io, &mut closed);
        let r = match packer {
            Some(p) => p.write(buf, &mut out),
            None => out(buf),
        };
        drop(out);
        buf.clear();
        done(run, r, closed)
    }

    /// The end of the archive: two blocks of zeros, filled up to a record.
    fn finish(&mut self, run: &mut Run<'_>) -> Result<(), Halt> {
        let record = run.a.blocking * BLOCK as u64;
        let end = (self.pos + 2 * BLOCK as u64).next_multiple_of(record);
        self.zeros(run, end - self.pos)?;
        self.push(run)?;
        if let Some(p) = self.packer.take() {
            let mut closed = false;
            let mut out = target(&mut self.file, run.io, &mut closed);
            let r = p.finish(&mut out);
            drop(out);
            done(run, r, closed)?;
        }
        if let Some(f) = self.file.take() {
            let mut r = Ok(());
            if run.a.mode != Mode::Create {
                r = f.set_len(self.pos);
            }
            done(run, r.and_then(|()| f.close()), false)?;
        }
        Ok(())
    }
}

/// The function that writes packed bytes.
fn target<'x>(
    file: &'x mut Option<WriteHandle>,
    io: &'x mut StageIo,
    closed: &'x mut bool,
) -> impl FnMut(&[u8]) -> io::Result<()> + 'x {
    move |b: &[u8]| match file {
        Some(f) => f.write_all(b),
        None => {
            if io.out().bytes(b) == Flow::Stop {
                *closed = true;
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Ok(())
        }
    }
}

fn done(run: &mut Run<'_>, r: io::Result<()>, closed: bool) -> Result<(), Halt> {
    match r {
        Ok(()) => Ok(()),
        Err(_) if closed => Err(Halt::Closed),
        Err(e) => {
            let name = run.a.file.as_encoded_bytes();
            Err(run.fatal_io(name, "Cannot write", &e))
        }
    }
}

/// A folder whose members are being written.
struct Open {
    dir: DirHandle,
    names: std::vec::IntoIter<OsString>,
    /// With a slash at its end.
    name: Vec<u8>,
    meta: FileMeta,
    top: bool,
}

struct Create {
    sink: Sink,
    format: Format,
    /// `-C` so far.
    base: PathBuf,
    excludes: Vec<Pattern>,
    /// Files with more names, by device and inode: the name they were written with.
    links: HashMap<(u64, u64), Vec<u8>>,
    /// Files with more names than this are remembered.
    trivial: u64,
    /// The archive itself.
    archive: Option<(u64, u64)>,
    cuts: Cuts,
    users: HashMap<u32, Vec<u8>>,
    groups: HashMap<u32, Vec<u8>>,
    root: Root,
    mtime: Option<Stamp>,
    /// `--owner` and `--group`, looked up.
    owner: (Option<Vec<u8>>, Option<u32>),
    group: (Option<Vec<u8>>, Option<u32>),
    umask: u32,
    /// `-u`: what the archive has, and how old it is.
    have: HashMap<Vec<u8>, Stamp>,
    buf: Vec<u8>,
}

pub(super) fn create(run: &mut Run<'_>, start: Instant) -> Result<(), Halt> {
    let a = run.a;
    let (format, method) = (a.format, a.method);
    run.aside = a.is_stdio();
    let mtime = fixed_time(run)?;
    let (file, new) = if a.is_stdio() {
        (None, false)
    } else {
        let (f, new) = open_new(run)?;
        (Some(f), new)
    };
    let archive = match &file {
        Some(f) => f.metadata().ok(),
        None => run.io.out().target_meta().cloned(),
    };
    let sink = sink(run, file, method, 0)?;
    let r = {
        let mut c = Create::new(run, sink, format, archive, mtime);
        c.names(run)
            .and_then(|()| c.sink.finish(run))
            .map(|()| c.sink.pos)
    };
    match r {
        Ok(n) => {
            run.totals("written", n, start);
            Ok(())
        }
        Err(h) => {
            if new {
                // no unfinished archive that looks like one
                let _ = run.ctx.fs().remove_file(Path::new(&a.file));
            }
            Err(h)
        }
    }
}

fn sink(
    run: &mut Run<'_>,
    file: Option<WriteHandle>,
    m: Option<Method>,
    pos: u64,
) -> Result<Sink, Halt> {
    Sink::new(file, m, pos)
        .map_err(|e| run.fatal_io(run.a.file.as_encoded_bytes(), "Cannot pack", &e))
}

/// `--mtime`, before the archive is touched.
fn fixed_time(run: &mut Run<'_>) -> Result<Option<Stamp>, Halt> {
    let a = run.a;
    Ok(match &a.mtime {
        None => None,
        Some(When::At(t)) => {
            if let Some(text) = a.mtime_text.as_ref().filter(|_| a.verbose > 0) {
                let t = super::list::time(*t, a.tz, true);
                run.warn(
                    "",
                    format!(
                        "Option --mtime: Treating date '{}' as {t}",
                        String::from_utf8_lossy(&super::names::shown(text.as_bytes())) // lint: allow(lossy) display only
                    ),
                );
            }
            Some(*t)
        }
        Some(When::Of(f)) => match run.ctx.fs().metadata(Path::new(f), true) {
            Ok(m) => Some(m.mtime.map(Stamp::of).unwrap_or_default()),
            Err(e) => {
                run.failed(f.as_encoded_bytes(), "Cannot stat", &e);
                run.error("Date sample file not found");
                return Err(run.hint());
            }
        },
    })
}

/// Opens the archive to write it; also, whether it was made here.
fn open_new(run: &mut Run<'_>) -> Result<(WriteHandle, bool), Halt> {
    let fs = run.ctx.fs();
    let p = Path::new(&run.a.file);
    let new = WriteOpts {
        create: true,
        exclusive: true,
        ..WriteOpts::default()
    };
    let r = match fs.open_write(p, new) {
        Ok(f) => Ok((f, true)),
        Err(_) => fs.open_write(p, WriteOpts::truncate()).map(|f| (f, false)),
    };
    r.map_err(|e| run.fatal_io(run.a.file.as_encoded_bytes(), "Cannot open", &e))
}

/// `-r` and `-u`.
pub(super) fn append(run: &mut Run<'_>, start: Instant) -> Result<(), Halt> {
    let a = run.a;
    let name = a.file.as_encoded_bytes();
    let fs = run.ctx.fs();
    let p = Path::new(&a.file);
    let mtime = fixed_time(run)?;
    let none = matches!(fs.metadata(p, true), Err(e) if e.kind() == io::ErrorKind::NotFound);
    let mut format = a.format;
    let mut have = HashMap::new();
    let mut at = 0;
    if !none {
        let mut raw = run.open_archive()?;
        if !matches!(raw, Raw::File { end: Some(_), .. }) {
            return Err(run.fatal(format!("{}: not a file that can be added to", colon(name))));
        }
        let (f, pos) = scan(run, &mut raw, &mut have)?;
        format = f.unwrap_or(format);
        at = pos;
    }
    let opts = WriteOpts {
        create: none,
        exclusive: none,
        ..WriteOpts::default()
    };
    let mut file = fs
        .open_write(p, opts)
        .map_err(|e| run.fatal_io(name, "Cannot open", &e))?;
    let meta = file.metadata().ok();
    file.seek(SeekFrom::Start(at))
        .map_err(|e| run.fatal_io(name, "Cannot seek", &e))?;
    let s = sink(run, Some(file), None, at)?;
    let mut c = Create::new(run, s, format, meta, mtime);
    c.have = have;
    let r = c.names(run).and_then(|()| c.sink.finish(run));
    if let Err(h) = r {
        // what was there before is an archive again
        if let Some(mut f) = c.sink.file.take() {
            let end = f
                .set_len(at)
                .and_then(|()| f.seek(SeekFrom::Start(at)))
                .and_then(|_| f.write_all(&[0; 2 * BLOCK]));
            if let Err(e) = end {
                run.failed(name, "Cannot write", &e);
            }
        }
        return Err(h);
    }
    run.totals("written", c.sink.pos - at, start);
    Ok(())
}

/// Reads the archive to its end: the format of its last member and where the end is.
fn scan(
    run: &mut Run<'_>,
    raw: &mut Raw,
    have: &mut HashMap<Vec<u8>, Stamp>,
) -> Result<(Option<Format>, u64), Halt> {
    let mut b = [0; BLOCK];
    let mut n = 0;
    while n < BLOCK {
        match raw.read(&mut b[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) => return Err(run.broken(Fail::Read(e))),
        }
    }
    if let Raw::File { f, at, .. } = raw {
        *at = 0;
        f.seek(SeekFrom::Start(0))
            .map_err(|e| run.broken(Fail::Read(e)))?;
    }
    if b.get(257..262) != Some(b"ustar") && !matches!(Method::of_magic(&b[..n]), Ok(None)) {
        return Err(run.fatal("Cannot update compressed archives"));
    }
    let mut cuts = Cuts::default();
    let mut r = Reader::new(raw);
    let mut format = None;
    if n == 0 {
        return Ok((None, 0));
    }
    loop {
        run.alive()?;
        let m = r.next_member();
        run.notes(&mut r.notes);
        let Some(m) = m.map_err(|e| run.broken(e))? else {
            break;
        };
        format = Some(m.format);
        if run.a.mode == Mode::Update {
            let (n, _) = if run.a.absolute {
                (m.path(), None)
            } else {
                cuts.safe(m.path(), false)
            };
            have.insert(n.to_vec(), m.mtime);
        }
    }
    if format.is_none() && run.code != 0 {
        // it is something else: nothing of it is written over
        return Err(run.fatal(format!(
            "{}: not a tar archive; nothing was added",
            colon(run.a.file.as_encoded_bytes())
        )));
    }
    let end = r.finish.unwrap_or_else(|| r.position());
    Ok((format, end))
}

impl Create {
    fn new(
        run: &mut Run<'_>,
        sink: Sink,
        format: Format,
        archive: Option<FileMeta>,
        mtime: Option<Stamp>,
    ) -> Create {
        let a = run.a;
        let owner = (
            a.owner.name.as_ref().map(|n| n.as_bytes().to_vec()),
            a.owner.id.or_else(|| {
                let n = a.owner.name.as_ref()?;
                Some(run.ctx.passwd_by_name(n).ok()??.uid)
            }),
        );
        let group = (
            a.group.name.as_ref().map(|n| n.as_bytes().to_vec()),
            a.group.id.or_else(|| {
                let n = a.group.name.as_ref()?;
                Some(run.ctx.group_by_name(n).ok()??.gid)
            }),
        );
        let mut c = Create {
            sink,
            format,
            base: PathBuf::new(),
            excludes: Vec::new(),
            links: HashMap::new(),
            trivial: 0,
            archive: archive
                .filter(|m| m.kind == FileKind::File)
                .and_then(|m| m.identity()),
            cuts: Cuts::default(),
            users: HashMap::new(),
            groups: HashMap::new(),
            root: Root::default(),
            mtime,
            owner,
            group,
            umask: run.ctx.sys().umask(),
            have: HashMap::new(),
            buf: vec![0; 2 * CHUNK],
        };
        if !a.numeric {
            c.root = Root {
                uname: c.user(run, 0),
                gname: c.group(run, 0),
            };
        }
        c
    }

    fn user(&mut self, run: &Run<'_>, id: u32) -> Vec<u8> {
        let find = || Some(run.ctx.passwd_by_uid(id).ok()??.name.into_bytes());
        self.users
            .entry(id)
            .or_insert_with(|| find().unwrap_or_default())
            .clone()
    }

    fn group(&mut self, run: &Run<'_>, id: u32) -> Vec<u8> {
        let find = || Some(run.ctx.group_by_gid(id).ok()??.name.into_bytes());
        self.groups
            .entry(id)
            .or_insert_with(|| find().unwrap_or_default())
            .clone()
    }

    /// Everything that was named.
    fn names(&mut self, run: &mut Run<'_>) -> Result<(), Halt> {
        let mut names = Names::new(run.a);
        self.trivial = u64::from(!names.many && !run.a.dereference);
        while let Some(e) = names.next(run)? {
            match e {
                Event::Excludes(v) => self.excludes.extend(v),
                Event::Chdir(d) => {
                    self.base.push(&d);
                    // a folder that is not there is an error even without a name after it
                    if let Err(e) = run.ctx.fs().enter_dir(&self.base, true) {
                        return Err(run.fatal_io(d.as_encoded_bytes(), "Cannot open", &e));
                    }
                }
                Event::Name(p) => {
                    if !self.excluded(&p.text) {
                        self.tree(run, &p.text, p.rule.below)?;
                    }
                }
            }
        }
        names.report_late(run);
        Ok(())
    }

    fn excluded(&self, name: &[u8]) -> bool {
        self.excludes.iter().any(|p| p.matches(name))
    }

    /// A name of the command line, and all that is below it.
    fn tree(&mut self, run: &mut Run<'_>, name: &[u8], below: bool) -> Result<(), Halt> {
        let path = self.base.join(os_from_bytes(name));
        let mut stack: Vec<Open> = Vec::new();
        stack.extend(self.member(run, None, &path, name.to_vec(), below, None)?);
        while let Some(d) = stack.last_mut() {
            run.alive()?;
            let Some(n) = d.names.next() else {
                if let Some(d) = stack.pop() {
                    match d.dir.metadata() {
                        Ok(m) => self.compare(run, &d.name, &d.meta, &m),
                        Err(e) => self.gone(run, &d.name, d.top, "Cannot stat", &e),
                    }
                }
                continue;
            };
            let mut full = d.name.clone();
            full.extend_from_slice(n.as_encoded_bytes());
            if self.excluded(&full) {
                continue;
            }
            let dev = d.meta.dev;
            let next = self.member(run, Some(&d.dir), Path::new(&n), full, below, dev)?;
            stack.extend(next);
        }
        Ok(())
    }

    /// A file could not be read.
    fn gone(&self, run: &mut Run<'_>, name: &[u8], top: bool, what: &str, e: &io::Error) {
        if !top && e.kind() == io::ErrorKind::NotFound {
            run.differs(
                "file-removed",
                format!("{}: File removed before we read it", colon(name)),
            );
        } else if run.a.ignore_failed_read {
            let t = format!("{}: Warning: {what}: {}", colon(name), error_text(e));
            run.warn("failed-read", t);
        } else {
            run.failed(name, what, e);
        }
    }

    /// Whether the file is still as its header says.
    fn compare(&self, run: &mut Run<'_>, name: &[u8], a: &FileMeta, b: &FileMeta) {
        let same = (a.uid, a.gid, a.mode, a.mtime) == (b.uid, b.gid, b.mode, b.mtime)
            && (a.kind == FileKind::Dir || a.size == b.size);
        if !same {
            run.differs(
                "file-changed",
                format!("{}: file changed as we read it", colon(name)),
            );
        }
    }

    /// Writes one member. A folder whose members come next is given back.
    fn member(
        &mut self,
        run: &mut Run<'_>,
        dir: Option<&DirHandle>,
        path: &Path,
        name: Vec<u8>,
        below: bool,
        dev: Option<u64>,
    ) -> Result<Option<Open>, Halt> {
        let a = run.a;
        let top = dir.is_none();
        let at: At<'_> = run.ctx.fs().at(dir, path);
        let stored = if a.absolute {
            name.clone()
        } else {
            let (n, say) = self.cuts.safe(&name, false);
            let n = n.to_vec();
            say.into_iter().for_each(|t| run.warn("", t));
            n
        };
        let mut meta = match at.metadata(a.dereference) {
            Ok(m) => m,
            Err(e) => {
                self.gone(run, &name, top, "Cannot stat", &e);
                return Ok(None);
            }
        };
        let mut handle = None;
        // an empty file that everybody may read is not opened
        let empty = meta.size == 0 && meta.mode.is_some_and(|m| m & 0o444 == 0o444);
        if meta.kind == FileKind::File && !empty {
            // what took its name meanwhile, a pipe, too, is stored as what it is
            let h = at.open_read_ready(a.dereference);
            match h.and_then(|h| Ok((h.metadata()?, h))) {
                Ok((m, h)) => {
                    handle = Some(h).filter(|_| m.kind == FileKind::File);
                    meta = m;
                }
                Err(e) => {
                    self.gone(run, &name, top, "Cannot open", &e);
                    return Ok(None);
                }
            }
        }
        if self.archive.is_some() && meta.identity() == self.archive {
            run.warn(
                "ignore-archive",
                format!(
                    "{}: archive cannot contain itself; not dumped",
                    colon(&name)
                ),
            );
            return Ok(None);
        }
        let is_dir = meta.kind == FileKind::Dir;
        let old = self.have.get(&stored);
        if let Some(t) = old {
            let mine = meta.mtime.map(Stamp::of).unwrap_or_default();
            let fine = self.format == Format::Pax;
            let key = |t: Stamp| (t.secs, if fine { t.nanos } else { 0 });
            if !is_dir && key(mine) <= key(*t) {
                return Ok(None);
            }
        }
        let known = is_dir && old.is_some();
        let links = meta.nlink.unwrap_or(1);
        let id = meta.identity().filter(|_| !is_dir && links > self.trivial);
        if let Some(first) = id.and_then(|id| self.links.get(&id)).cloned() {
            let mut entry = self.entry(run, &meta, (name, stored), first, flag::LINK);
            self.head(run, &mut entry)?;
            return Ok(None);
        }
        let remember = |me: &mut Create, run: &mut Run<'_>, e: &Entry| {
            if let Some(id) = id.filter(|_| !a.hard_dereference) {
                // the stored name; what there is to say about it was said
                let (n, say) = match a.absolute {
                    true => (&e.original[..], None),
                    false => me.cuts.safe(&e.original, true),
                };
                let n = n.to_vec();
                say.into_iter().for_each(|t| run.warn("", t));
                me.links.insert(id, n);
            }
        };
        match meta.kind {
            FileKind::File => {
                let mut e = self.entry(run, &meta, (name, stored), Vec::new(), flag::FILE);
                if !self.head(run, &mut e)? {
                    return Ok(None);
                }
                let whole = match &mut handle {
                    Some(h) => self.data(run, h, &e)?,
                    None => true,
                };
                remember(self, run, &e);
                if let Some(h) = handle.filter(|_| whole) {
                    match h.metadata() {
                        Ok(m) => self.compare(run, &e.original, &meta, &m),
                        Err(x) => self.gone(run, &e.original, top, "Cannot stat", &x),
                    }
                }
                Ok(None)
            }
            FileKind::Symlink => {
                let target = match at.read_link() {
                    Ok(t) => t.into_os_string().into_encoded_bytes(),
                    Err(e) => {
                        self.gone(run, &name, top, "Cannot readlink", &e);
                        return Ok(None);
                    }
                };
                let mut e = self.entry(run, &meta, (name, stored), target, flag::SYMLINK);
                if self.head(run, &mut e)? {
                    remember(self, run, &e);
                }
                Ok(None)
            }
            FileKind::Char | FileKind::Block | FileKind::Fifo => {
                let f = match meta.kind {
                    FileKind::Char => flag::CHAR,
                    FileKind::Block => flag::BLOCK,
                    _ => flag::FIFO,
                };
                let mut e = self.entry(run, &meta, (name, stored), Vec::new(), f);
                self.head(run, &mut e)?;
                Ok(None)
            }
            FileKind::Dir => {
                let opened = if a.dereference {
                    at.open_dir_following()
                } else {
                    at.open_dir()
                };
                let listed = opened.and_then(|d| {
                    let m = d.metadata()?;
                    let (names, e) = d.entries();
                    match e {
                        Some(e) if names.is_empty() => Err(e),
                        e => Ok((d, m, names, e)),
                    }
                });
                let mut slashed = super::names::no_slashes(&name).to_vec();
                if !slashed.ends_with(b"/") {
                    slashed.push(b'/');
                }
                let (d, m, names, e) = match listed {
                    Ok(x) => x,
                    Err(e) => {
                        self.gone(run, &name, top, "Cannot open", &e);
                        return Ok(None);
                    }
                };
                if let Some(e) = e {
                    self.gone(run, &slashed, top, "Cannot read", &e);
                }
                if !known {
                    let mut e =
                        self.entry(run, &m, (slashed.clone(), stored), Vec::new(), flag::DIR);
                    if !self.head(run, &mut e)? {
                        return Ok(None);
                    }
                }
                if !below {
                    return Ok(None);
                }
                if a.one_file_system && !top && dev != m.dev {
                    if a.verbose > 0 {
                        let t = format!(
                            "{}: file is on a different filesystem; not dumped",
                            colon(&slashed)
                        );
                        run.warn("xdev", t);
                    }
                    return Ok(None);
                }
                let mut names: Vec<OsString> = names.into_iter().map(|e| e.name).collect();
                if a.sort {
                    names.sort_unstable();
                }
                Ok(Some(Open {
                    dir: d,
                    names: names.into_iter(),
                    name: slashed,
                    meta: m,
                    top,
                }))
            }
            FileKind::Socket => {
                run.warn("file-ignored", format!("{}: socket ignored", colon(&name)));
                Ok(None)
            }
            FileKind::Other => {
                run.error(format!("{}: Unknown file type; file ignored", colon(&name)));
                Ok(None)
            }
        }
    }

    /// The member as it is stored.
    fn entry(
        &mut self,
        run: &mut Run<'_>,
        m: &FileMeta,
        (original, mut name): (Vec<u8>, Vec<u8>),
        link: Vec<u8>,
        typ: u8,
    ) -> Entry {
        let a = run.a;
        if typ == flag::DIR && !name.ends_with(b"/") {
            name.push(b'/');
        }
        let uid = self.owner.1.or(m.uid).unwrap_or(0);
        let gid = self.group.1.or(m.gid).unwrap_or(0);
        let (mut uname, mut gname) = (Vec::new(), Vec::new());
        if !a.numeric {
            uname = match &self.owner.0 {
                Some(n) => n.clone(),
                None => self.user(run, uid),
            };
            gname = match &self.group.0 {
                Some(n) => n.clone(),
                None => self.group(run, gid),
            };
        }
        let stamp = |t: Option<i64>| t.map(Stamp::of).unwrap_or_default();
        let own_time = stamp(m.mtime);
        let mut mtime = own_time;
        if let Some(t) = self.mtime {
            let later = (mtime.secs, mtime.nanos) > (t.secs, t.nanos);
            if !a.clamp || later {
                mtime = t;
            }
        }
        let plain = if m.kind == FileKind::Dir {
            0o755
        } else {
            0o644
        };
        let mut mode = m.mode.unwrap_or(plain);
        if let Some(c) = &a.change_mode {
            let base = if m.kind == FileKind::Dir {
                mode & 0o7777 | 0o040000
            } else {
                mode & 0o7777
            };
            // it was read before
            mode = parse_gnu_mode(c, base, self.umask).unwrap_or(mode);
        }
        let device = m.rdev.map_or((0, 0), |d| {
            (
                gvnix_sys::dev_major(d).unwrap_or(0),
                gvnix_sys::dev_minor(d).unwrap_or(0),
            )
        });
        Entry {
            name,
            original,
            link,
            flag: typ,
            mode: mode & 0o7777,
            uid: uid.into(),
            gid: gid.into(),
            uname,
            gname,
            size: if typ == flag::FILE { m.size } else { 0 },
            mtime,
            atime: stamp(m.atime),
            ctime: stamp(m.ctime),
            device,
            pax: (Vec::new(), 0),
            own_time,
        }
    }

    /// The line of `-v`.
    fn show(&self, run: &mut Run<'_>, e: &Entry) -> Result<(), Halt> {
        let who = |n: &[u8], id: i64| {
            if n.is_empty() {
                id.to_string()
            } else {
                super::names::owner(n)
            }
        };
        run.show(&Shown {
            name: if run.a.show_transformed {
                &e.name
            } else {
                &e.original
            },
            link: &e.link,
            flag: e.flag,
            dir: e.flag == flag::DIR,
            mode: e.mode,
            user: who(&e.uname, e.uid),
            group: who(&e.gname, e.gid),
            size: e.size,
            device: e.device,
            mtime: e.own_time,
        })
    }

    /// Writes the header. False: the format cannot hold the member, which was told.
    fn head(&mut self, run: &mut Run<'_>, e: &mut Entry) -> Result<bool, Halt> {
        // the other formats have to say first whether they can hold it
        if self.format == Format::Pax {
            self.show(run, e)?;
            let (n, say) = pax_name(&e.original, run.a.absolute, &mut self.cuts);
            say.into_iter().for_each(|t| run.warn("", t));
            e.pax = (n, self.mtime.unwrap_or(e.mtime).secs);
        }
        let h = match headers(e, self.format, &self.root) {
            Ok(h) => h,
            Err(t) => {
                run.error(t);
                return Ok(false);
            }
        };
        if self.format != Format::Pax {
            self.show(run, e)?;
        }
        self.sink.put(run, &h)?;
        Ok(true)
    }

    /// The data of a file: as many bytes as its header says. False: there were fewer.
    fn data(&mut self, run: &mut Run<'_>, h: &mut ReadHandle, e: &Entry) -> Result<bool, Halt> {
        let mut left = e.size;
        let mut buf = std::mem::take(&mut self.buf);
        let mut whole = true;
        while left > 0 {
            run.alive()?;
            let n = left.min(buf.len() as u64) as usize;
            match h.read(&mut buf[..n]) {
                Ok(0) => {
                    let t = format!(
                        "{}: File shrank by {left} byte{}; padding with zeros",
                        colon(&e.original),
                        if left == 1 { "" } else { "s" }
                    );
                    run.differs("file-shrank", t);
                    whole = false;
                    break;
                }
                Ok(n) => {
                    self.sink.put(run, &buf[..n])?;
                    left -= n as u64;
                }
                Err(x) if x.kind() == io::ErrorKind::Interrupted => {}
                Err(x) => {
                    let what = format!("Read error at byte {}", e.size - left);
                    self.gone(run, &e.original, true, &what, &x);
                    whole = false;
                    break;
                }
            }
        }
        self.buf = buf;
        let fill = e.size.next_multiple_of(BLOCK as u64) - e.size;
        self.sink.zeros(run, left + fill)?;
        Ok(whole)
    }
}
