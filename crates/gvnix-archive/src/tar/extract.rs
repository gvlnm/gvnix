//! `-x`: unpacking (`extract.c`), with our own rules for what an archive may do.
//!
//! An archive is not trusted. Nothing it says makes `tar` write outside of the folder it
//! unpacks to:
//!
//! - Names lose a leading `/`. A member with `..` in its name is not unpacked. Both as in GNU
//!   tar.
//! - The way to a member goes through real folders only, each opened from the one before it. A
//!   symbolic link on the way is an error, whether the archive brought it or it was there. So
//!   links can be made at once, wherever they lead: nothing is ever written through one. (GNU
//!   tar follows links that were there, and makes suspicious links at the end.)
//! - What is at a member's name is removed, not written to. `--overwrite` writes into a plain
//!   file, never through a link.
//! - A hard link is made to a member's name, found by the same rules.
//!
//! With `-P` the archive is trusted, and the rules about names and about links on the way do
//! not hold.

use super::args::Old;
use super::header::Stamp;
use super::list::Shown;
use super::names::{Cuts, colon, has_dotdot, quoted, strip, transformed};
use super::reader::{Fail, Kind, Member, Piece, Reader};
use super::work::{Halt, Run, Wanted};
use gvnix_applet_api::fs::{At, FileMeta, LinkKind, Pinned, WriteHandle, makedev};
use gvnix_applet_api::prelude::*;
use gvnix_compress::frame::CHUNK;
use gvnix_compress::opts::os_from_bytes;
use gvnix_sys::SetTime;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Seek, SeekFrom, Write};
use std::rc::Rc;
use std::time::Instant;

/// Folders whose mode and time are set at the end. With more, those that the work has left
/// behind get them earlier.
const LATER: usize = 65_536;

const SET_ID: u32 = 0o6000;

/// A folder that gets its mode, owner and time when its members are in it.
struct Later {
    id: Option<(u64, u64)>,
    /// `None`: it stays.
    mode: Option<u32>,
    owner: Option<(u32, u32)>,
    mtime: Option<Stamp>,
}

/// A folder of `-C`, and the open folders on the way to the last member.
struct Base {
    path: PathBuf,
    dir: Option<Rc<DirHandle>>,
    way: Vec<(Vec<u8>, Rc<DirHandle>)>,
}

/// Where a member goes: its folder, and its name there.
struct Place {
    dir: Rc<DirHandle>,
    leaf: OsString,
}

/// Why there is no such place.
enum Lost {
    Io(io::Error),
    /// There is a symbolic link on the way.
    Link(Vec<u8>),
    /// A name that means something else on this system.
    Name,
}

impl From<io::Error> for Lost {
    fn from(e: io::Error) -> Lost {
        Lost::Io(e)
    }
}

/// What to do about something that is at the name already.
enum Next {
    /// It is gone.
    Again,
    /// The member is not unpacked; what there was to say was said.
    Leave,
    Failed(io::Error),
}

/// A file that is not complete: it goes when this is dropped.
struct Unfinished {
    place: Place,
    file: Option<WriteHandle>,
    /// It was there before (`--overwrite`).
    stays: bool,
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        // closed first: Windows does not remove an open file
        if self.file.take().is_some() && !self.stays {
            let _ = self.place.dir.remove_at(&self.place.leaf, false);
        }
    }
}

struct Extract {
    bases: Vec<Base>,
    later: BTreeMap<(usize, Vec<u8>), Later>,
    cuts: Cuts,
    users: HashMap<Vec<u8>, Option<u32>>,
    groups: HashMap<Vec<u8>, Option<u32>>,
    umask: u32,
    root: bool,
    same_owner: bool,
    same_mode: bool,
    /// Nanoseconds since 1970.
    now: i64,
    buf: Vec<u8>,
}

pub(super) fn extract(run: &mut Run<'_>, start: Instant) -> Result<(), Halt> {
    let a = run.a;
    let mut wanted = Wanted::read(run)?;
    run.aside = a.to_stdout;
    let root = gvnix_sys::euid() == Some(0);
    let mut x = Extract {
        bases: std::mem::take(&mut wanted.dirs)
            .into_iter()
            .map(|path| Base {
                path,
                dir: None,
                way: Vec::new(),
            })
            .collect(),
        later: BTreeMap::new(),
        cuts: Cuts::default(),
        users: HashMap::new(),
        groups: HashMap::new(),
        umask: run.ctx.sys().umask() & 0o777,
        root,
        same_owner: a.same_owner.unwrap_or(root),
        same_mode: a.same_mode.unwrap_or(root),
        now: run.ctx.wall_clock(),
        buf: vec![0; 2 * CHUNK],
    };
    // a folder that is not there is an error before anything is unpacked
    if wanted.any() {
        x.base(run, 0)?;
    } else {
        x.base(run, x.bases.len() - 1)?;
    }
    let count = x.bases.len();
    run.with_archive(|run, r| {
        let end = x.all(run, r, &mut wanted, count);
        // folders are finished whatever happened to the rest
        x.settle(run, None);
        end?;
        let n = run.records(r.position());
        wanted.report(run);
        run.totals("read", n, start);
        Ok(())
    })
}

impl Extract {
    fn all(
        &mut self,
        run: &mut Run<'_>,
        r: &mut Reader<'_>,
        wanted: &mut Wanted,
        bases: usize,
    ) -> Result<(), Halt> {
        loop {
            run.alive()?;
            let m = r.next_member();
            run.notes(&mut r.notes);
            let Some(m) = m.map_err(|e| run.broken(e))? else {
                return Ok(());
            };
            let Some(base) = wanted.takes_of(m.path(), bases) else {
                continue;
            };
            self.member(run, r, &m, base)?;
        }
    }

    /// The folder of a `-C`.
    fn base(&mut self, run: &mut Run<'_>, i: usize) -> Result<Rc<DirHandle>, Halt> {
        if let Some(d) = &self.bases[i].dir {
            return Ok(d.clone());
        }
        let p = &self.bases[i].path;
        let here = Path::new(".");
        let p = if p.as_os_str().is_empty() { here } else { p };
        match run.ctx.fs().enter_dir(p, true) {
            Ok(d) => {
                let d = Rc::new(d);
                self.bases[i].dir = Some(d.clone());
                Ok(d)
            }
            Err(e) => Err(run.fatal_io(p.as_os_str().as_encoded_bytes(), "Cannot open", &e)),
        }
    }

    fn member(
        &mut self,
        run: &mut Run<'_>,
        r: &mut Reader<'_>,
        m: &Member,
        base: usize,
    ) -> Result<(), Halt> {
        let a = run.a;
        if m.kind == Kind::Volume {
            return run.show(&Shown::of(m, &m.name, &m.link, a.numeric));
        }
        // the name on the disk, and that of a hard link's target
        let (name, say) = transformed(&m.name, a.absolute, a.strip, &mut self.cuts);
        say.into_iter().for_each(|t| run.warn("", t));
        if !a.absolute && has_dotdot(&m.name) {
            // what is left of it would be somebody's guess
            run.error(format!("{}: Member name contains '..'", colon(&m.name)));
            return Ok(());
        }
        let mut link: &[u8] = &m.link;
        if m.kind == Kind::Hardlink {
            if !a.absolute {
                let (l, say) = self.cuts.safe(link, true);
                say.into_iter().for_each(|t| run.warn("", t));
                link = l;
            }
            link = strip(link, a.strip);
        }
        // all of it was cut off
        if name.is_empty() || (name == b"/" && !a.absolute) {
            return Ok(());
        }
        let shown: &[u8] = if a.show_transformed { &name } else { &m.name };
        run.show(&Shown::of(m, shown, link, a.numeric))?;
        if m.kind == Kind::Continued {
            run.error(format!(
                "{}: Cannot extract -- file is continued from another volume",
                colon(&m.name)
            ));
            return Ok(());
        }
        let data = matches!(m.kind, Kind::File | Kind::Unknown);
        if a.to_stdout {
            return if data { self.pour(run, r, m) } else { Ok(()) };
        }
        if m.kind == Kind::Unknown {
            run.warn(
                "unknown-cast",
                format!(
                    "{}: Unknown file type '{}', extracted as normal file",
                    colon(&name),
                    String::from_utf8_lossy(&super::names::shown(&[m.flag])) // lint: allow(lossy) display only
                ),
            );
        }
        let name = super::names::no_slashes(&name);
        match m.kind {
            Kind::Dir => self.folder(run, m, base, name),
            Kind::Hardlink => self.hard_link(run, base, name, link),
            Kind::Symlink => self.symlink(run, m, base, name),
            Kind::Char | Kind::Block | Kind::Fifo => self.node(run, m, base, name),
            _ => self.file(run, r, m, base, name),
        }
    }

    /// `-O`.
    fn pour(&mut self, run: &mut Run<'_>, r: &mut Reader<'_>, m: &Member) -> Result<(), Halt> {
        let whole = [Piece {
            offset: 0,
            len: m.stored,
        }];
        let map = m.map.as_deref().unwrap_or(&whole);
        let mut at = 0;
        let holes = [Piece {
            offset: m.size,
            len: 0,
        }];
        for p in map.iter().chain(&holes) {
            while at < p.offset {
                run.alive()?;
                let n = (p.offset - at).min(self.buf.len() as u64);
                self.buf[..n as usize].fill(0);
                out(run, &self.buf[..n as usize])?;
                at += n;
            }
            let end = at + p.len;
            while at < end {
                run.alive()?;
                let n = (end - at).min(self.buf.len() as u64) as usize;
                let n = match r.data(&mut self.buf[..n]) {
                    Ok(0) | Err(Fail::Ends) => {
                        // GNU tar says it for the file and for the archive
                        run.error("Unexpected EOF in archive");
                        return Err(run.broken(Fail::Ends));
                    }
                    Ok(n) => n,
                    Err(e) => return Err(run.broken(e)),
                };
                out(run, &self.buf[..n])?;
                at += n as u64;
            }
        }
        Ok(())
    }

    /// The parts of a name. `.` is none.
    fn parts(name: &[u8]) -> Vec<&[u8]> {
        name.split(|b| *b == b'/')
            .filter(|p| !p.is_empty() && *p != b".")
            .collect()
    }

    /// Finds the place of a member, and makes the folders on the way if `make` says so.
    fn place(
        &mut self,
        run: &mut Run<'_>,
        base: usize,
        name: &[u8],
        make: bool,
    ) -> Result<Result<Place, Lost>, Halt> {
        let top = self.base(run, base)?;
        if run.a.absolute {
            return Ok(self.trusted(run, base, name, make));
        }
        let parts = Self::parts(name);
        if cfg!(windows) && parts.iter().any(|p| !fine_on_windows(p)) {
            return Ok(Err(Lost::Name));
        }
        let Some((leaf, way)) = parts.split_last() else {
            return Ok(Ok(Place {
                dir: top,
                leaf: OsString::new(),
            }));
        };
        // `Cuts::safe` has removed them; if it ever does not, nothing is unpacked
        if parts.contains(&&b".."[..]) {
            return Ok(Err(Lost::Name));
        }
        let known = self.bases[base]
            .way
            .iter()
            .zip(way)
            .take_while(|((n, _), p)| n == *p)
            .count();
        self.bases[base].way.truncate(known);
        for i in known..way.len() {
            let up = self.bases[base]
                .way
                .last()
                .map_or_else(|| top.clone(), |(_, d)| d.clone());
            let n = os_from_bytes(way[i]);
            let here = || way[..=i].join(&b'/');
            let d = match enter(&up, &n, &here) {
                Err(Lost::Io(e)) if make && e.kind() == io::ErrorKind::NotFound => {
                    match self.make_way(run, &up, &n, &here(), base)? {
                        Ok(d) => d,
                        Err(e) => return Ok(Err(e)),
                    }
                }
                Err(e) => return Ok(Err(e)),
                Ok(d) => d,
            };
            self.bases[base].way.push((way[i].to_vec(), Rc::new(d)));
        }
        let dir = self.bases[base].way.last().map_or(top, |(_, d)| d.clone());
        Ok(Ok(Place {
            dir,
            leaf: os_from_bytes(leaf),
        }))
    }

    /// Makes a folder that no member has asked for.
    fn make_way(
        &mut self,
        run: &mut Run<'_>,
        up: &DirHandle,
        n: &OsStr,
        name: &[u8],
        base: usize,
    ) -> Result<Result<DirHandle, Lost>, Halt> {
        let want = 0o777 & !self.umask;
        let p = match run
            .ctx
            .fs()
            .at(Some(up), Path::new(n))
            .create_dir_pinned(0o777)
        {
            Ok(p) => p,
            // somebody else was faster
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                return Ok(enter(up, n, &|| name.to_vec()));
            }
            Err(e) => return Ok(Err(e.into())),
        };
        if run.a.verbose > 1 {
            let l = run.lines.made(name, want);
            run.print(&l)?;
        }
        // with a umask that takes the own rights away, too, they come back at the end
        if !self.root && want & 0o700 != 0o700 {
            let r = p.set_mode(want | 0o700).and_then(|()| p.metadata());
            match r {
                Ok(m) => self.remember(
                    run,
                    (base, name.to_vec()),
                    Later {
                        id: m.identity(),
                        mode: Some(want),
                        owner: None,
                        mtime: None,
                    },
                ),
                Err(e) => return Ok(Err(e.into())),
            }
        }
        Ok(up
            .enter_dir_at(n, false)
            .and_then(|d| p.holds(d))
            .map_err(Lost::Io))
    }

    /// The place of a member with `-P`: links and `..` lead where they lead.
    fn trusted(
        &mut self,
        run: &mut Run<'_>,
        base: usize,
        name: &[u8],
        make: bool,
    ) -> Result<Place, Lost> {
        let fs = run.ctx.fs();
        let cut = memchr::memrchr(b'/', name);
        let (way, leaf) = match cut {
            Some(0) => (&b"/"[..], &name[1..]),
            Some(i) => (&name[..i], &name[i + 1..]),
            None => (&b"."[..], name),
        };
        let (way, leaf) = match leaf {
            b"" | b"." | b".." => (name, &b""[..]),
            l => (way, l),
        };
        let b = &mut self.bases[base];
        if let [(n, d)] = &b.way[..]
            && n == way
        {
            return Ok(Place {
                dir: d.clone(),
                leaf: os_from_bytes(leaf),
            });
        }
        let path = b.path.join(os_from_bytes(way));
        let d = match fs.enter_dir(&path, true) {
            Err(e) if make && e.kind() == io::ErrorKind::NotFound => {
                fs.create_dir(&path, None, true)?;
                fs.enter_dir(&path, true)?
            }
            r => r?,
        };
        let d = Rc::new(d);
        b.way = vec![(way.to_vec(), d.clone())];
        Ok(Place {
            dir: d,
            leaf: os_from_bytes(leaf),
        })
    }

    /// Says why there is no place.
    fn lost(&self, run: &mut Run<'_>, name: &[u8], what: &str, e: Lost) {
        match e {
            Lost::Io(e) => run.failed(name, what, &e),
            Lost::Link(l) => run.error(format!(
                "{}: {what}: {} is a symbolic link, and gvnix does not unpack through links \
                 (with -P it does)",
                colon(name),
                quoted(&l)
            )),
            Lost::Name => run.error(format!(
                "{}: {what}: the name cannot be used here",
                colon(name)
            )),
        }
    }

    /// Something has the name of the member already (`maybe_recoverable`).
    fn occupied(
        &mut self,
        run: &mut Run<'_>,
        m: Option<&Member>,
        base: usize,
        name: &[u8],
        p: &Place,
        e: io::Error,
    ) -> Next {
        if e.kind() != io::ErrorKind::AlreadyExists {
            return Next::Failed(e);
        }
        if p.leaf.is_empty() {
            return Next::Failed(e);
        }
        let at = run.ctx.fs().at(Some(&p.dir), Path::new(&p.leaf));
        let there = match at.metadata(false) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Next::Again,
            Err(e) => return Next::Failed(e),
        };
        match run.a.old {
            Old::Keep => return Next::Failed(e),
            Old::Skip => {
                skipping(run, name);
                return Next::Leave;
            }
            Old::Newer => {
                let mine = there.mtime.map(Stamp::of).unwrap_or_default();
                let its = m.map(|m| m.mtime).unwrap_or_default();
                if (mine.secs, mine.nanos) >= (its.secs, its.nanos) {
                    run.warn(
                        "ignore-newer",
                        format!("Current {} is newer or same age", quoted(name)),
                    );
                    return Next::Leave;
                }
            }
            Old::Replace | Old::Overwrite | Old::Unlink => {}
        }
        let dir = there.kind == FileKind::Dir;
        let gone = if dir {
            at.remove_dir()
        } else {
            at.remove_file()
        };
        match gone {
            Ok(()) => {
                if dir {
                    self.later.remove(&(base, Self::parts(name).join(&b'/')));
                    // the way to the last member may have led through it
                    self.bases.iter_mut().for_each(|b| b.way.clear());
                }
                Next::Again
            }
            // a folder with something in it stays
            Err(_) if dir => Next::Failed(e),
            Err(e) => Next::Failed(e),
        }
    }

    fn check_time(&self, run: &mut Run<'_>, name: &[u8], t: Stamp) {
        let text = || super::list::time(t, run.a.tz, true);
        if t.secs < 0 {
            let s = format!("{}: implausibly old time stamp {}", colon(name), text());
            run.warn("timestamp", s);
            return;
        }
        let ahead = i128::from(t.secs) * 1_000_000_000 + i128::from(t.nanos) - i128::from(self.now);
        if ahead > 0 {
            // the clock may have gone on since the start
            let now = run.ctx.wall_clock();
            let ahead = ahead + i128::from(self.now) - i128::from(now);
            if ahead > 0 {
                let secs = Stamp {
                    secs: (ahead / 1_000_000_000) as i64,
                    nanos: (ahead % 1_000_000_000) as u32,
                };
                let s = format!(
                    "{}: time stamp {} is {} s in the future",
                    colon(name),
                    text(),
                    super::writer::decimal(secs)
                );
                run.warn("timestamp", s);
            }
        }
    }

    /// Who gets a member, if owners are taken over: the names count more than the numbers.
    fn owner(&mut self, run: &Run<'_>, m: &Member) -> Option<(u32, u32)> {
        if !self.same_owner {
            return None;
        }
        let (mut uid, mut gid) = (None, None);
        if !run.a.numeric {
            if !m.uname.is_empty() {
                uid = *self.users.entry(m.uname.clone()).or_insert_with(|| {
                    let n = std::str::from_utf8(&m.uname).ok()?;
                    Some(run.ctx.passwd_by_name(n).ok()??.uid)
                });
            }
            if !m.gname.is_empty() {
                gid = *self.groups.entry(m.gname.clone()).or_insert_with(|| {
                    let n = std::str::from_utf8(&m.gname).ok()?;
                    Some(run.ctx.group_by_name(n).ok()??.gid)
                });
            }
        }
        Some((
            uid.or_else(|| u32::try_from(m.uid).ok())?,
            gid.or_else(|| u32::try_from(m.gid).ok())?,
        ))
    }

    /// The mode a member gets. `owned`: it has the owner of the archive.
    fn mode(&self, run: &Run<'_>, m: &Member, owned: bool) -> u32 {
        if !self.same_mode {
            return m.mode & 0o777 & !self.umask;
        }
        // Set-ID bits give the rights of the owner. When that is not the one in the archive,
        // they stay only if -p was asked for.
        if owned || (run.a.same_mode == Some(true) && !self.root) {
            m.mode & 0o7777
        } else {
            m.mode & 0o7777 & !SET_ID
        }
    }

    fn file(
        &mut self,
        run: &mut Run<'_>,
        r: &mut Reader<'_>,
        m: &Member,
        base: usize,
        name: &[u8],
    ) -> Result<(), Halt> {
        let place = match self.place(run, base, name, true)? {
            Ok(p) => p,
            Err(e) => {
                self.lost(run, name, "Cannot open", e);
                return Ok(());
            }
        };
        let fs = run.ctx.fs();
        let mut stays = false;
        let opened = if place.leaf.is_empty() {
            Err(io::ErrorKind::AlreadyExists.into())
        } else {
            loop {
                let at = fs.at(Some(&place.dir), Path::new(&place.leaf));
                let old = match run.a.old {
                    Old::Overwrite | Old::Unlink => at.metadata(false).ok(),
                    _ => None,
                };
                if run.a.old == Old::Overwrite
                    && old.as_ref().is_some_and(|m| m.kind == FileKind::File)
                {
                    let o = WriteOpts::default();
                    match place.dir.open_write_at(&place.leaf, o, false) {
                        // a pipe or a device may have taken the name
                        Ok(w) if w.metadata().is_ok_and(|m| m.kind == FileKind::File) => {
                            stays = true;
                            break w.set_len(0).map(|()| w);
                        }
                        Ok(_) => {}
                        Err(e) => break Err(e),
                    }
                }
                let new = WriteOpts {
                    create: true,
                    exclusive: true,
                    // nobody else reads it before it is complete
                    mode: Some(0o600),
                    ..WriteOpts::default()
                };
                let first = if run.a.old == Old::Unlink && old.is_some() {
                    Err(io::ErrorKind::AlreadyExists.into())
                } else {
                    at.open_write(new)
                };
                match first {
                    Ok(w) => break Ok(w),
                    Err(e) => match self.occupied(run, Some(m), base, name, &place, exists(e)) {
                        Next::Again => run.alive()?,
                        Next::Leave => return Ok(()),
                        Next::Failed(e) => break Err(e),
                    },
                }
            }
        };
        let file = match opened {
            Ok(f) => f,
            Err(e) => {
                run.failed(name, "Cannot open", &e);
                return Ok(());
            }
        };
        let mut u = Unfinished {
            place,
            file: Some(file),
            stays,
        };
        let Some(f) = u.file.as_mut() else {
            return Ok(());
        };
        match self.fill(run, r, m, f)? {
            Ok(()) => {}
            Err(e) => {
                run.failed(name, "Cannot write", &e);
                return Ok(());
            }
        }
        // the owner first: giving a file away takes its set-ID bits
        let mut owned = false;
        if let Some((uid, gid)) = self.owner(run, m) {
            match f.set_owner(Some(uid), Some(gid)) {
                Ok(()) => owned = true,
                Err(e) => no_owner(run, name, uid, gid, &e),
            }
        }
        let mode = self.mode(run, m, owned);
        if (mode != 0o600 || stays || owned)
            && let Err(e) = f.set_mode(mode)
            && !cfg!(windows)
        {
            run.failed(name, &cannot_mode(mode), &e);
        }
        if !run.a.touch {
            match f.set_times_to(SetTime::Keep, at_time(m.mtime)) {
                Ok(()) => self.check_time(run, name, m.mtime),
                Err(e) => run.failed(name, "Cannot utime", &e),
            }
        }
        if let Some(f) = u.file.take()
            && let Err(e) = f.close()
        {
            run.failed(name, "Cannot close", &e);
        }
        Ok(())
    }

    /// Writes the data of a member; the holes of a file stay holes.
    fn fill(
        &mut self,
        run: &mut Run<'_>,
        r: &mut Reader<'_>,
        m: &Member,
        f: &mut WriteHandle,
    ) -> Result<io::Result<()>, Halt> {
        let whole = [Piece {
            offset: 0,
            len: m.stored,
        }];
        let map = m.map.as_deref().unwrap_or(&whole);
        for p in map {
            if p.offset != 0
                && let Err(e) = f.seek(SeekFrom::Start(p.offset))
            {
                return Ok(Err(e));
            }
            let mut left = p.len;
            while left > 0 {
                run.alive()?;
                let n = left.min(self.buf.len() as u64) as usize;
                let n = match r.data(&mut self.buf[..n]) {
                    Ok(0) | Err(Fail::Ends) => {
                        // GNU tar says it for the file and for the archive
                        run.error("Unexpected EOF in archive");
                        return Err(run.broken(Fail::Ends));
                    }
                    Ok(n) => n,
                    Err(e) => return Err(run.broken(e)),
                };
                if let Err(e) = f.write_all(&self.buf[..n]) {
                    return Ok(Err(e));
                }
                left -= n as u64;
            }
        }
        Ok(if m.map.is_some() {
            f.set_len(m.size)
        } else {
            Ok(())
        })
    }

    fn folder(
        &mut self,
        run: &mut Run<'_>,
        m: &Member,
        base: usize,
        name: &[u8],
    ) -> Result<(), Halt> {
        let place = match self.place(run, base, name, true)? {
            Ok(p) => p,
            Err(e) => {
                self.lost(run, name, "Cannot mkdir", e);
                return Ok(());
            }
        };
        let replace = matches!(run.a.old, Old::Replace | Old::Overwrite | Old::Unlink);
        let meta = if place.leaf.is_empty() {
            // the folder itself
            if !replace {
                return Ok(());
            }
            place.dir.metadata()
        } else {
            loop {
                let at = run.ctx.fs().at(Some(&place.dir), Path::new(&place.leaf));
                // the own rights are needed to put something in it
                let first = m.mode & 0o777 & !self.umask;
                let first = if self.root { first } else { first | 0o700 };
                // private while it has the wrong owner
                let mask = if self.same_owner { 0o700 } else { 0o777 };
                let made = at.create_dir_pinned(first & mask);
                match made.and_then(|p| p.metadata()) {
                    Ok(m) => break Ok(m),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                        match at.metadata(false) {
                            Ok(m) if m.kind == FileKind::Dir => {
                                if !replace {
                                    if run.a.old == Old::Skip {
                                        skipping(run, name);
                                    }
                                    return Ok(());
                                }
                                break Ok(m);
                            }
                            _ => {}
                        }
                        match self.occupied(run, Some(m), base, name, &place, e) {
                            Next::Again => run.alive()?,
                            Next::Leave => return Ok(()),
                            Next::Failed(e) => break Err(e),
                        }
                    }
                    Err(e) => break Err(e),
                }
            }
        };
        let meta: FileMeta = match meta {
            Ok(m) => m,
            Err(e) => {
                run.failed(name, "Cannot mkdir", &e);
                return Ok(());
            }
        };
        let now = meta.mode.unwrap_or(0) & 0o7777;
        if !self.root && now & 0o700 != 0o700 && !place.leaf.is_empty() {
            // its own rights come back at the end
            let at = run.ctx.fs().at(Some(&place.dir), Path::new(&place.leaf));
            let _ = at.set_mode(now | 0o700);
        }
        let owner = self.owner(run, m);
        let key = (base, self.key(run, name));
        let later = Later {
            id: meta.identity(),
            mode: Some(self.mode(run, m, owner.is_some())),
            owner,
            mtime: (!run.a.touch).then_some(m.mtime),
        };
        self.remember(run, key, later);
        Ok(())
    }

    fn key(&self, run: &Run<'_>, name: &[u8]) -> Vec<u8> {
        if run.a.absolute {
            name.to_vec()
        } else {
            Self::parts(name).join(&b'/')
        }
    }

    fn remember(&mut self, run: &mut Run<'_>, key: (usize, Vec<u8>), l: Later) {
        if self.later.len() >= LATER {
            self.settle(run, Some(&key));
        }
        self.later.insert(key, l);
    }

    /// Gives folders their mode, owner and time, the inner ones first. With `but`, those on
    /// the way to it have to wait.
    fn settle(&mut self, run: &mut Run<'_>, but: Option<&(usize, Vec<u8>)>) {
        let mut wait = BTreeMap::new();
        for (k, l) in std::mem::take(&mut self.later).into_iter().rev() {
            let on_the_way = but.is_some_and(|(b, n)| {
                *b == k.0
                    && n.starts_with(&k.1)
                    && (k.1.is_empty() || n.len() == k.1.len() || n[k.1.len()] == b'/')
            });
            if on_the_way {
                wait.insert(k, l);
                continue;
            }
            self.finish_folder(run, k.0, &k.1, &l);
        }
        self.later = wait;
    }

    fn finish_folder(&mut self, run: &mut Run<'_>, base: usize, name: &[u8], l: &Later) {
        let told: &[u8] = if name.is_empty() { b"." } else { name };
        let fs = run.ctx.fs();
        let found = match self.place(run, base, name, false) {
            // the folder of -C itself, which may be reached through links
            Ok(Ok(p)) if p.leaf.is_empty() => {
                let p = self.bases[base].path.join(os_from_bytes(name));
                let here = Path::new(".");
                let p = if p.as_os_str().is_empty() { here } else { &p };
                fs.at(None, p).pin_following().ok()
            }
            Ok(Ok(p)) => fs.at(Some(&p.dir), Path::new(&p.leaf)).pin().ok(),
            Ok(Err(_)) => None,
            // it was told
            Err(_) => return,
        };
        let same = |d: &Pinned| {
            d.metadata()
                .is_ok_and(|m| m.kind == FileKind::Dir && m.identity() == l.id)
        };
        let Some(d) = found.filter(same) else {
            run.error(format!(
                "{}: Directory renamed before its status could be extracted",
                colon(told)
            ));
            return;
        };
        if let Some(t) = l.mtime {
            match d.set_times(SetTime::Keep, at_time(t)) {
                Ok(()) => self.check_time(run, told, t),
                Err(e) => run.failed(told, "Cannot utime", &e),
            }
        }
        let mut lost = false;
        if let Some((uid, gid)) = l.owner
            && let Err(e) = d.set_owner(Some(uid), Some(gid))
        {
            lost = true;
            no_owner(run, told, uid, gid, &e);
        }
        if let Some(mode) = l.mode {
            let mut mode = if lost { mode & !SET_ID } else { mode };
            // without -p the set-group-ID bit that the folder took from the one above stays
            if !self.same_mode
                && let Ok(m) = d.metadata()
            {
                mode |= m.mode.unwrap_or(0) & 0o7000;
            }
            if let Err(e) = d.set_mode(mode)
                && !cfg!(windows)
            {
                run.failed(told, &cannot_mode(mode), &e);
            }
        }
    }

    fn hard_link(
        &mut self,
        run: &mut Run<'_>,
        base: usize,
        name: &[u8],
        link: &[u8],
    ) -> Result<(), Halt> {
        let what = format!("Cannot hard link to {}", quoted(link));
        let from = match self.place(run, base, super::names::no_slashes(link), false)? {
            Ok(p) => p,
            Err(e) => {
                self.lost(run, name, &what, e);
                return Ok(());
            }
        };
        let place = match self.place(run, base, name, true)? {
            Ok(p) => p,
            Err(e) => {
                self.lost(run, name, &what, e);
                return Ok(());
            }
        };
        if from.leaf.is_empty() || place.leaf.is_empty() {
            run.failed(name, &what, &io::ErrorKind::PermissionDenied.into());
            return Ok(());
        }
        loop {
            let fs = run.ctx.fs();
            let a = fs.at(Some(&from.dir), Path::new(&from.leaf));
            let b = fs.at(Some(&place.dir), Path::new(&place.leaf));
            let e = match a.hard_link_to(&b, false) {
                Ok(()) => return Ok(()),
                Err(e) => e,
            };
            if e.kind() == io::ErrorKind::AlreadyExists
                && let (Ok(x), Ok(y)) = (a.metadata(false), b.metadata(false))
                && x.identity().is_some()
                && x.identity() == y.identity()
            {
                return Ok(());
            }
            match self.occupied(run, None, base, name, &place, e) {
                Next::Again => run.alive()?,
                Next::Leave => return Ok(()),
                Next::Failed(e) => {
                    run.failed(name, &what, &e);
                    return Ok(());
                }
            }
        }
    }

    fn symlink(
        &mut self,
        run: &mut Run<'_>,
        m: &Member,
        base: usize,
        name: &[u8],
    ) -> Result<(), Halt> {
        let what = format!("Cannot create symlink to {}", quoted(&m.link));
        let target = PathBuf::from(os_from_bytes(&m.link));
        self.special(run, m, base, name, &what, |at| {
            at.symlink_pinned(&target, LinkKind::File)
        })
    }

    fn node(
        &mut self,
        run: &mut Run<'_>,
        m: &Member,
        base: usize,
        name: &[u8],
    ) -> Result<(), Halt> {
        let (kind, what) = match m.kind {
            Kind::Char => (FileKind::Char, "Cannot mknod"),
            Kind::Block => (FileKind::Block, "Cannot mknod"),
            _ => (FileKind::Fifo, "Cannot mkfifo"),
        };
        let dev = match kind {
            FileKind::Fifo => Some(0),
            _ => makedev(m.device.0, m.device.1),
        };
        let Some(dev) = dev else {
            run.failed(name, what, &io::ErrorKind::InvalidInput.into());
            return Ok(());
        };
        self.special(run, m, base, name, what, |at| {
            at.mknod_pinned(kind, 0o600, dev)
        })
    }

    /// Makes something without data, and sets what it gets.
    fn special(
        &mut self,
        run: &mut Run<'_>,
        m: &Member,
        base: usize,
        name: &[u8],
        what: &str,
        make: impl Fn(&At<'_>) -> io::Result<Pinned>,
    ) -> Result<(), Halt> {
        let place = match self.place(run, base, name, true)? {
            Ok(p) => p,
            Err(e) => {
                self.lost(run, name, what, e);
                return Ok(());
            }
        };
        let made = loop {
            if place.leaf.is_empty() {
                break Err(io::ErrorKind::AlreadyExists.into());
            }
            let at = run.ctx.fs().at(Some(&place.dir), Path::new(&place.leaf));
            match make(&at) {
                Ok(p) => break Ok(p),
                Err(e) => match self.occupied(run, Some(m), base, name, &place, e) {
                    Next::Again => run.alive()?,
                    Next::Leave => return Ok(()),
                    Next::Failed(e) => break Err(e),
                },
            }
        };
        let p = match made {
            Ok(p) => p,
            Err(e) => {
                run.failed(name, what, &e);
                return Ok(());
            }
        };
        let link = m.kind == Kind::Symlink;
        let mut owned = false;
        if let Some((uid, gid)) = self.owner(run, m) {
            match p.set_owner(Some(uid), Some(gid)) {
                Ok(()) => owned = true,
                Err(e) if link && e.kind() == io::ErrorKind::Unsupported => {}
                Err(e) => no_owner(run, name, uid, gid, &e),
            }
        }
        if !link {
            let mode = self.mode(run, m, owned);
            if let Err(e) = p.set_mode(mode) {
                run.failed(name, &cannot_mode(mode), &e);
            }
        }
        if !run.a.touch {
            match p.set_times(SetTime::Keep, at_time(m.mtime)) {
                Ok(()) => self.check_time(run, name, m.mtime),
                Err(e) if link && e.kind() == io::ErrorKind::Unsupported => {}
                Err(e) => run.failed(name, "Cannot utime", &e),
            }
        }
        Ok(())
    }
}

/// Opens a folder in `up`, never through a link. `here`: its name, for the message.
fn enter(up: &DirHandle, n: &OsStr, here: &dyn Fn() -> Vec<u8>) -> Result<DirHandle, Lost> {
    up.enter_dir_at(n, false)
        .map_err(|e| match up.metadata_at(n, false) {
            Ok(m) if m.kind == FileKind::Symlink => Lost::Link(here()),
            _ => Lost::Io(e),
        })
}

/// `--skip-old-files -v`.
fn skipping(run: &mut Run<'_>, name: &[u8]) {
    if run.a.verbose > 0 {
        run.warn(
            "existing-file",
            format!("{}: skipping existing file", colon(name)),
        );
    }
}

/// Creating a file where a folder is gives another error than on the other systems.
fn exists(e: io::Error) -> io::Error {
    match e.kind() {
        io::ErrorKind::IsADirectory => io::ErrorKind::AlreadyExists.into(),
        _ => e,
    }
}

fn at_time(t: Stamp) -> SetTime {
    SetTime::At {
        secs: t.secs,
        nanos: t.nanos,
    }
}

fn no_owner(run: &mut Run<'_>, name: &[u8], uid: u32, gid: u32, e: &io::Error) {
    let what = format!("Cannot change ownership to uid {uid}, gid {gid}");
    run.failed(name, &what, e);
}

fn cannot_mode(mode: u32) -> String {
    let mut s = String::new();
    for (i, c) in "rwxrwxrwx".chars().enumerate() {
        s.push(if mode >> (8 - i) & 1 != 0 { c } else { '-' });
    }
    format!("Cannot change mode to {s}")
}

fn out(run: &mut Run<'_>, b: &[u8]) -> Result<(), Halt> {
    if run.io.out().bytes(b) == Flow::Stop {
        return Err(Halt::Closed);
    }
    Ok(())
}

/// Whether a part of a name is only a name on Windows: no drive, no stream, no device, none of
/// the characters that separate, and no end that Windows cuts off.
fn fine_on_windows(p: &[u8]) -> bool {
    if p.iter()
        .any(|b| *b < 32 || matches!(b, b'\\' | b':' | b'<' | b'>' | b'"' | b'|' | b'?' | b'*'))
        || matches!(p.last(), Some(b'.' | b' '))
    {
        return false;
    }
    let stem = p.split(|b| *b == b'.').next().unwrap_or(p);
    let stem = stem.trim_ascii_end().to_ascii_uppercase();
    let numbered = |n: &[u8]| {
        stem.strip_prefix(n)
            .is_some_and(|r| matches!(r, [b'0'..=b'9'] | [0xc2, 0xb9 | 0xb2 | 0xb3]))
    };
    !(matches!(
        &stem[..],
        b"CON" | b"PRN" | b"AUX" | b"NUL" | b"CONIN$" | b"CONOUT$"
    ) || numbered(b"COM")
        || numbered(b"LPT"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_on_windows() {
        for n in [
            "a", "a.b", "con1", "COMx", "com", "nulls", "ä", ".hidden", "a b",
        ] {
            assert!(fine_on_windows(n.as_bytes()), "{n}");
        }
        for n in [
            "C:", "a:b", "a\\b", "nul", "NUL.txt", "com1", "LPT9.x", "a.", "a ", "aux .c", "COM¹",
            "a\n",
        ] {
            assert!(!fine_on_windows(n.as_bytes()), "{n}");
        }
    }

    #[test]
    fn parts_of_a_name() {
        assert_eq!(Extract::parts(b"./a//b/./c/"), [b"a", b"b", b"c"]);
        assert!(Extract::parts(b"./.").is_empty());
    }

    #[test]
    fn modes_in_messages() {
        assert_eq!(cannot_mode(0o4755), "Cannot change mode to rwxr-xr-x");
    }
}
