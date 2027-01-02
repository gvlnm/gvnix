//! `unzip`: testing, writing to the output, and unpacking (`extract.c`, `process.c`).
//!
//! An archive is not trusted. What it says never makes `unzip` write outside of the folder:
//! names lose what leads out of it, the way to a member goes through real folders only
//! ([`crate::place`]), and what has the name of a member is replaced, never written through.
//! An old file is replaced when the new one is complete, and a damaged one is not left behind.

use super::data::{Budget, Fault, pour, unpacker};
use super::format::{Bad, Entry, Header, Index, Kind, Method};
use super::list::rows;
use super::text::{name as shown_name, shown, shown_lines};
use super::unpack_args::{Action, Old, Opened, UnzipArgs, command};
use super::work::{Archive, Halt, Run, Spool};
use crate::names::{Pattern, parts};
use crate::place::{Later, Lost, Place, Places, Settle, Told, Unfinished, exists};
use crate::tar::header::Stamp;
use gvnix_applet_api::fs::{LinkKind, WriteHandle};
use gvnix_applet_api::prelude::*;
use gvnix_compress::frame::CHUNK;
use gvnix_compress::opts::os_from_bytes;
use gvnix_sys::SetTime;
use std::io;

const WHO: &str = "unzip";

/// The statuses of unzip.
const WARNING: u8 = 1;
const ERROR: u8 = 2;
const DAMAGED: u8 = 3;
const NO_ARCHIVE: u8 = 9;
const NO_MEMBER: u8 = 11;
const BOMB: u8 = 12;
const DISK_FULL: u8 = 50;
const UNSUPPORTED: u8 = 81;

/// The longest target of a link.
const TARGET: u64 = 65_535;

pub fn run(a: &UnzipArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if a.help || a.about {
        let text = if a.help {
            command("").render_help().to_string()
        } else {
            "UnZip 6.00 is what this unzip is compatible with; it is part of gvnix.\n\
             Methods: stored, deflate, bzip2, lzma, zstd, xz. Encrypted members are not read.\n"
                .into()
        };
        let _ = io.out().bytes(text.as_bytes());
        return Ok(Status::OK);
    }
    // an unfinished file is removed before the end
    ctx.catch_end_signals()?;
    let mut run = Run::new(ctx, io);
    let r = archive(&mut run, a);
    Ok(run.status(r))
}

fn fatal(run: &mut Run<'_>, code: u8, text: String) -> Halt {
    run.say(WHO, text, None, None);
    Halt::Fatal(code)
}

/// Opens the archive: as named, or with `.zip` after it.
fn open(run: &mut Run<'_>, a: &UnzipArgs) -> Result<(Archive, OsString), Halt> {
    if a.is_stdin() {
        return match run.stored_input(a.max_input) {
            Ok(x) => Ok((x, a.archive.clone())),
            Err(Spool::Cancelled) => Err(Halt::Cancelled),
            Err(Spool::Large) => Err(fatal(
                run,
                DAMAGED,
                format!(
                    "the input has more than {} bytes; an archive has its index at the end, so \
                     it is stored first (--max-input=SIZE allows more)",
                    a.max_input
                ),
            )),
            Err(Spool::Read(e)) => Err(fatal(
                run,
                NO_ARCHIVE,
                format!("cannot read the input: {}", error_text(&e)),
            )),
            Err(Spool::Write(e)) => Err(fatal(
                run,
                DISK_FULL,
                format!("cannot store the input: {}", error_text(&e)),
            )),
        };
    }
    for end in ["", ".zip", ".ZIP"] {
        let mut n = a.archive.clone();
        n.push(end);
        match run.open(Path::new(&n)) {
            Ok((x, _)) => return Ok((x, n)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                let t = super::work::about(&n, &e);
                run.say(WHO, t, Some(n.as_encoded_bytes()), Some(&e));
                return Err(Halt::Fatal(NO_ARCHIVE));
            }
        }
    }
    let n = shown_name(a.archive.as_encoded_bytes());
    Err(fatal(
        run,
        NO_ARCHIVE,
        format!("cannot find or open {n}, {n}.zip or {n}.ZIP."),
    ))
}

/// What is wrong with an archive, and the status.
pub(super) fn bad(b: Bad) -> (u8, String) {
    match b {
        Bad::NotZip => (
            NO_ARCHIVE,
            "not a zip archive, or its end is missing: there is no end record".into(),
        ),
        Bad::Split => (
            DAMAGED,
            "one part of an archive in several parts, which gvnix does not read".into(),
        ),
        Bad::Large(t) => (DAMAGED, t),
        Bad::Damaged(t) => (DAMAGED, format!("damaged archive: {t}")),
        Bad::Read(e) => (DAMAGED, format!("cannot read: {}", error_text(&e))),
    }
}

/// Which members are wanted.
struct Wanted<'a> {
    members: Vec<(&'a Pattern, bool)>,
    exclude: Vec<(&'a Pattern, bool)>,
}

impl Wanted<'_> {
    fn of(a: &UnzipArgs) -> Wanted<'_> {
        Wanted {
            members: a.members.iter().map(|p| (p, false)).collect(),
            exclude: a.exclude.iter().map(|p| (p, false)).collect(),
        }
    }

    fn takes(&mut self, name: &[u8]) -> bool {
        // every pattern that matches was of use
        let any = |v: &mut Vec<(&Pattern, bool)>| {
            let mut hit = false;
            for (p, used) in v {
                if p.matches(name) {
                    (*used, hit) = (true, true);
                }
            }
            hit
        };
        (self.members.is_empty() || any(&mut self.members)) && !any(&mut self.exclude)
    }

    fn report(&self, run: &mut Run<'_>) {
        for (p, _) in self.members.iter().filter(|m| !m.1) {
            let n = shown_name(&p.text);
            run.remark(&format!("caution: filename not matched:  {n}"));
            if run.code <= WARNING {
                run.code = NO_MEMBER;
            }
        }
        for (p, _) in self.exclude.iter().filter(|m| !m.1) {
            let n = shown_name(&p.text);
            run.remark(&format!("caution: excluded filename not matched:  {n}"));
        }
    }
}

fn archive(run: &mut Run<'_>, a: &UnzipArgs) -> Result<(), Halt> {
    let (mut file, name) = open(run, a)?;
    let told = shown_name(name.as_encoded_bytes());
    let x = match Index::read(&mut file) {
        Ok(x) => x,
        Err(b) => {
            let (code, t) = bad(b);
            return Err(fatal(run, code, format!("{told}: {t}")));
        }
    };
    let _ = a.opened.set(Opened {
        name: name.clone(),
        comment: x.comment.clone(),
        size: x.len,
        members: x.len() as u64,
    });
    let heading = matches!(a.action, Action::Extract | Action::Test | Action::Screen);
    if (heading && a.quiet == 0) || a.action == Action::Comment {
        run.print(format!("Archive:  {told}\n").as_bytes())?;
        if !x.comment.is_empty() {
            let mut c = shown_lines(&x.comment);
            c.push(b'\n');
            run.print(&c)?;
        }
    }
    if a.action == Action::Comment {
        return Ok(());
    }
    if x.before > 0 {
        run.remark(&format!(
            "warning [{told}]:  {} extra bytes at beginning or within zipfile\n  (attempting to \
             process anyway)",
            x.before
        ));
        run.at_least(WARNING);
    }
    if x.is_empty() {
        // the text of a list says so itself
        if !matches!(a.action, Action::Info(_)) {
            run.remark(&format!("warning [{told}]:  zipfile is empty"));
        }
        run.at_least(WARNING);
        return Ok(());
    }
    if x.overlaps {
        let t = "members that lie in each other (possible zip bomb)";
        if !a.lists() {
            return Err(fatal(
                run,
                BOMB,
                format!("{told}: invalid zip file with {t}"),
            ));
        }
        run.remark(&format!("warning [{told}]:  {t}"));
        run.at_least(WARNING);
    }
    let mut wanted = Wanted::of(a);
    if a.lists() {
        let n = rows(run, a, &name, &x, |e| wanted.takes(&e.path()))?;
        if n == 0 && run.code <= WARNING {
            run.code = NO_MEMBER;
        }
        return Ok(());
    }
    let mut u = Unpack {
        a,
        budget: Budget {
            ratio: a.max_ratio,
            archive: x.len,
            used: 0,
        },
        old: a.old,
        places: Places::new(
            [a.dir.as_ref().map(PathBuf::from).unwrap_or_default()],
            run.ctx.sys().umask(),
            gvnix_sys::euid() == Some(0),
        ),
        buf: vec![0; 2 * CHUNK],
        file,
        skipped: 0,
    };
    if a.extracts() {
        u.folder(run)?;
    }
    // what was wrong with the archive is not wrong with its members
    let before = std::mem::take(&mut run.code);
    let mut n = 0_u64;
    let r = (|| {
        for e in x.iter() {
            run.alive()?;
            if wanted.takes(&e.path()) {
                n += 1;
                u.member(run, &x, &e)?;
            }
        }
        Ok(())
    })();
    u.settle(run, None);
    r?;
    wanted.report(run);
    if a.action == Action::Test {
        u.summary(run, &told, n)?;
    }
    run.at_least(before);
    if n == 0 && run.code <= WARNING {
        run.code = NO_MEMBER;
    }
    Ok(())
}

struct Unpack<'a> {
    a: &'a UnzipArgs,
    file: Archive,
    places: Places,
    budget: Budget,
    /// Changes with the answers.
    old: Old,
    buf: Vec<u8>,
    /// Members of a kind that is not supported.
    skipped: u64,
}

/// What to do with a file that is there.
enum Answer {
    Replace,
    Leave,
    Rename(Vec<u8>),
}

/// Where the data of a member goes.
enum To<'w> {
    Nowhere,
    Output,
    File(&'w mut WriteHandle),
    Memory(&'w mut Vec<u8>),
}

/// Why it did not get there.
enum Stopped {
    Halt(Halt),
    Write(io::Error),
}

impl Unpack<'_> {
    /// Opens the folder of `-d`; the last part of its name is made.
    fn folder(&mut self, run: &mut Run<'_>) -> Result<(), Halt> {
        let fs = run.ctx.fs();
        let r = match self.places.base(fs, 0) {
            Err(e) if e.kind() == io::ErrorKind::NotFound && self.a.dir.is_some() => fs
                .create_dir(self.places.path(0), None, false)
                .and_then(|()| self.places.base(fs, 0)),
            r => r,
        };
        match r {
            Ok(_) => Ok(()),
            Err(e) => {
                let p = self.places.path(0).as_os_str().to_os_string();
                let t = format!(
                    "cannot create extraction directory: {}",
                    super::work::about(&p, &e)
                );
                run.say(WHO, t, Some(p.as_encoded_bytes()), Some(&e));
                Err(Halt::Fatal(ERROR))
            }
        }
    }

    /// `text` after the name, as Info-ZIP prints it.
    fn line(verb: &str, name: &str, text: &str) -> String {
        format!("{verb:>11}: {name:<22}  {text}\n")
    }

    fn error(&self, run: &mut Run<'_>, name: &[u8], text: impl std::fmt::Display) {
        let t = format!("{}: {text}", shown_name(name));
        run.say(WHO, t, Some(name), None);
        run.at_least(ERROR);
    }

    fn failed(
        &self,
        run: &mut Run<'_>,
        name: &[u8],
        what: &str,
        e: &io::Error,
    ) -> Result<(), Halt> {
        let t = format!("{}: {what}: {}", shown_name(name), error_text(e));
        run.say(WHO, t, Some(name), Some(e));
        run.at_least(ERROR);
        if e.kind() == io::ErrorKind::StorageFull {
            // the next one does not fit, either
            return Err(Halt::Fatal(DISK_FULL));
        }
        Ok(())
    }

    fn member(&mut self, run: &mut Run<'_>, x: &Index, e: &Entry<'_>) -> Result<(), Halt> {
        let path = e.path();
        let kind = e.kind();
        let a = self.a;
        if kind == Kind::Dir {
            return match a.action {
                Action::Extract => self.make_folder(run, e, &path),
                Action::Test if a.quiet == 0 => {
                    let t = Self::line("testing", &shown_name(&path), " OK");
                    run.print(t.as_bytes())
                }
                _ => Ok(()),
            };
        }
        let why = if e.encrypted() {
            Some("encrypted, which gvnix does not read".to_string())
        } else {
            Method::of(e.method).is_none().then(|| {
                let m = super::text::method_name(e.method);
                format!("packed with method {m}, which gvnix does not read")
            })
        };
        let (Some(method), None) = (Method::of(e.method), &why) else {
            let t = Self::line("skipping", &shown_name(&path), &why.unwrap_or_default());
            run.remark(t.trim_end());
            run.at_least(UNSUPPORTED);
            self.skipped += 1;
            return Ok(());
        };
        let h = match x.header(&mut self.file, e) {
            Ok(h) => h,
            Err(t) => {
                self.error(run, &path, format_args!("damaged member: {t}"));
                return Ok(());
            }
        };
        if h.name != e.name {
            run.remark(&format!(
                "{}:  mismatching \"local\" filename ({}),\n         continuing with \"central\" \
                 filename version",
                shown_name(&path),
                shown_name(&h.name)
            ));
            run.at_least(WARNING);
        }
        match a.action {
            Action::Extract => self.extract(run, e, &h, method, &path),
            Action::Pipe => {
                let r = self.data(run, e, &h, method, To::Output);
                self.told(run, &path, r)
            }
            Action::Screen => {
                if a.quiet == 0 {
                    run.out(Self::line(verb(method), &shown_name(&path), "").as_bytes())?;
                }
                let r = self.data(run, e, &h, method, To::Output);
                self.told(run, &path, r)?;
                if a.quiet == 0 {
                    run.out(b"\n")?;
                }
                Ok(())
            }
            _ => self.test(run, e, &h, method, &path),
        }
    }

    fn test(
        &mut self,
        run: &mut Run<'_>,
        e: &Entry<'_>,
        h: &Header,
        m: Method,
        path: &[u8],
    ) -> Result<(), Halt> {
        let text = match self.data(run, e, h, m, To::Nowhere) {
            Err(Stopped::Halt(h)) => return Err(h),
            // nothing is written
            Err(Stopped::Write(e)) => error_text(&e),
            Ok(Ok(())) => " OK".into(),
            Ok(Err(f)) => {
                run.at_least(ERROR);
                format!(" {}", fault(&f))
            }
        };
        // errors are printed in any case
        if self.a.quiet == 0 || text != " OK" {
            run.print(Self::line("testing", &shown_name(path), &text).as_bytes())?;
        }
        Ok(())
    }

    fn summary(&mut self, run: &mut Run<'_>, archive: &str, n: u64) -> Result<(), Halt> {
        if self.a.quiet > 1 {
            return Ok(());
        }
        let tested = n - self.skipped;
        let s = |n: u64| if n == 1 { "" } else { "s" };
        let mut t = if tested == 0 && (run.code == 0 || self.skipped > 0) {
            format!("Caution:  zero files tested in {archive}.\n")
        } else if run.code == WARNING {
            format!("At least one warning-error was detected in {archive}.\n")
        } else if run.code != 0 && run.code != UNSUPPORTED {
            format!("At least one error was detected in {archive}.\n")
        } else if self.a.members.is_empty() && self.a.exclude.is_empty() && self.skipped == 0 {
            format!("No errors detected in compressed data of {archive}.\n")
        } else {
            format!(
                "No errors detected in {archive} for the {tested} file{} tested.\n",
                s(tested)
            )
        };
        if self.skipped > 0 {
            t.push_str(&format!(
                "{} file{} skipped because of unsupported compression or encoding.\n",
                self.skipped,
                s(self.skipped)
            ));
        }
        run.print(t.as_bytes())
    }

    /// Reads a member to its end.
    fn data(
        &mut self,
        run: &mut Run<'_>,
        e: &Entry<'_>,
        h: &Header,
        m: Method,
        mut to: To<'_>,
    ) -> Result<Result<(), Fault>, Stopped> {
        let r = match unpacker(m, &mut self.file, h.data, e.packed, e.size) {
            Ok(r) => r,
            Err(e) => return Ok(Err(Fault::Data(e))),
        };
        let budget = &mut self.budget;
        pour(r, e.size, e.crc, &mut self.buf, |b| {
            run.alive().map_err(Stopped::Halt)?;
            if !budget.take(b.len() as u64) {
                let t = format!(
                    "the contents are more than {} times as large as the archive (possible zip \
                     bomb); --max-ratio=N allows more",
                    budget.ratio
                );
                return Err(Stopped::Halt(fatal(run, BOMB, t)));
            }
            match &mut to {
                To::Nowhere => Ok(()),
                To::Output => run.out(b).map_err(Stopped::Halt),
                To::File(f) => f.write_all(b).map_err(Stopped::Write),
                To::Memory(v) => {
                    v.extend_from_slice(b);
                    Ok(())
                }
            }
        })
    }

    /// Says how reading a member ended.
    fn told(
        &self,
        run: &mut Run<'_>,
        path: &[u8],
        r: Result<Result<(), Fault>, Stopped>,
    ) -> Result<(), Halt> {
        match r {
            Ok(Ok(())) => Ok(()),
            Ok(Err(f)) => {
                self.error(run, path, fault(&f));
                Ok(())
            }
            Err(Stopped::Halt(h)) => Err(h),
            Err(Stopped::Write(e)) => self.failed(run, path, "cannot write", &e),
        }
    }

    /// The name on the disk, below the folder; `None`: there is none, and it was told.
    fn place_name(&self, run: &mut Run<'_>, path: &[u8]) -> Option<Vec<u8>> {
        let all = parts(path);
        let told = shown_name(path);
        if path.starts_with(b"/") {
            run.remark(&format!(
                "warning:  stripped absolute path spec from {told}"
            ));
            run.at_least(WARNING);
        }
        let mut v: Vec<&[u8]> = all.iter().filter(|p| **p != b"..").copied().collect();
        if v.len() < all.len() {
            run.remark(&format!(
                "warning:  skipped \"../\" path component(s) in {told}"
            ));
            run.at_least(WARNING);
        }
        if self.a.junk_paths {
            v.drain(..v.len().saturating_sub(1));
        }
        if v.is_empty() || path.contains(&0) {
            if !path.ends_with(b"/") {
                self.error(run, path, "there is no such name here");
            }
            return None;
        }
        Some(v.join(&b'/'))
    }

    /// The name for people: with the folder of `-d`.
    fn full(&self, name: &[u8]) -> Vec<u8> {
        let mut v = match &self.a.dir {
            Some(d) => d.as_encoded_bytes().to_vec(),
            None => return name.to_vec(),
        };
        if !v.ends_with(b"/") {
            v.push(b'/');
        }
        v.extend_from_slice(name);
        v
    }

    fn lost(&self, run: &mut Run<'_>, full: &[u8], e: Lost) -> Result<(), Halt> {
        match e {
            Lost::Io(e) if e.kind() == io::ErrorKind::NotADirectory => {
                self.error(
                    run,
                    full,
                    "cannot unpack: a file has the name of a folder on the way",
                );
                Ok(())
            }
            Lost::Io(e) => self.failed(run, full, "cannot unpack", &e),
            Lost::Link(l) => {
                let t = format!(
                    "cannot unpack: {} is a symbolic link, and gvnix does not unpack through links",
                    shown_name(&l)
                );
                self.error(run, full, t);
                Ok(())
            }
            Lost::Name => {
                self.error(run, full, "cannot unpack: the name cannot be used here");
                Ok(())
            }
        }
    }

    fn mode(&self, e: &Entry<'_>) -> u32 {
        let all = if self.a.special_modes { 0o7777 } else { 0o777 };
        e.mode(false) & all & !self.places.umask
    }

    fn make_folder(&mut self, run: &mut Run<'_>, e: &Entry<'_>, path: &[u8]) -> Result<(), Halt> {
        // without folders, or only what is there already
        if self.a.junk_paths || self.a.freshen {
            return Ok(());
        }
        let Some(name) = self.place_name(run, path) else {
            return Ok(());
        };
        let full = self.full(&name);
        let fs = run.ctx.fs();
        self.make_room(run, &name);
        let place = match self.places.find(fs, 0, &name, true) {
            Ok(p) => p,
            Err(e) => return self.lost(run, &full, e),
        };
        let at = fs.at(Some(&place.dir), Path::new(&place.leaf));
        let mode = self.mode(e);
        // the own rights are needed to put something in it
        let made = at
            .create_dir_pinned((mode | 0o700) & 0o777)
            .and_then(|p| p.metadata());
        let meta = match made {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if at.metadata(false).is_ok_and(|m| m.kind == FileKind::Dir) {
                    return Ok(());
                }
                self.error(
                    run,
                    &full,
                    "cannot make a folder: something else has the name",
                );
                return Ok(());
            }
            Err(e) => return self.failed(run, &full, "cannot make a folder", &e),
        };
        if self.a.quiet == 0 {
            run.print(format!("   creating: {}/\n", shown_name(&full)).as_bytes())?;
        }
        let later = Later {
            id: meta.identity(),
            mode: Some(mode),
            owner: e.about().owner.filter(|_| self.a.owners),
            mtime: e
                .mtime(self.a.tz)
                .filter(|_| self.a.no_times == 0)
                .map(|t| (t.secs, t.nanos)),
        };
        self.places.remember((0, name), later);
        Ok(())
    }

    fn make_room(&mut self, run: &mut Run<'_>, name: &[u8]) {
        if self.places.full() {
            self.settle(run, Some(&(0, name.to_vec())));
        }
    }

    fn settle(&mut self, run: &mut Run<'_>, but: Option<&(usize, Vec<u8>)>) {
        let how = Settle {
            trusted: false,
            keep_special: true,
        };
        let fs = run.ctx.fs();
        let mut tell = |name: &[u8], t: Told| {
            let n = shown_name(name);
            let text = match t {
                Told::Timed(_) => return,
                Told::Gone => format!("{n}: the folder was moved before it was complete"),
                Told::Time(e) => format!("{n}: cannot set the time: {}", error_text(&e)),
                Told::Owner(_, _, e) => format!("{n}: cannot set the owner: {}", error_text(&e)),
                Told::Mode(_, e) => format!("{n}: cannot set the mode: {}", error_text(&e)),
            };
            run.remark(&format!("warning:  {text}"));
            run.at_least(WARNING);
        };
        self.places.settle(fs, but, how, &mut tell);
    }

    /// What is there already: `Ok(None)`: nothing.
    fn there(&mut self, run: &mut Run<'_>, p: &Place) -> io::Result<Option<FileMeta>> {
        let at = run.ctx.fs().at(Some(&p.dir), Path::new(&p.leaf));
        match at.metadata(false) {
            Ok(m) => Ok(Some(m)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Whether the member is newer than the file.
    fn newer(&self, e: &Entry<'_>, h: &Header, m: &FileMeta) -> bool {
        let Some(mine) = m.mtime.map(Stamp::of) else {
            return true;
        };
        if let Some(t) = h.about(e).mtime {
            return t.secs > mine.secs;
        }
        // in steps of two seconds, rounded up when they were packed
        e.mtime(self.a.tz)
            .is_none_or(|t| t.secs > mine.secs + (mine.secs & 1))
    }

    /// `replace x? [y]es, …`
    fn ask(&mut self, run: &mut Run<'_>, full: &[u8]) -> Answer {
        match self.old {
            Old::Keep => return Answer::Leave,
            Old::Replace => return Answer::Replace,
            Old::Ask => {}
        }
        let line = |run: &mut Run<'_>, q: &str| {
            let _ = run.io.out().flush();
            let _ = run.io.err().bytes(q.as_bytes());
            let _ = run.io.err().flush();
            match run.io.input(0).lines(b'\n').next_line() {
                Some(Ok(l)) if l.len() < 4096 => Some(l.to_vec()),
                _ => None,
            }
        };
        let n = shown_name(full);
        loop {
            let q = format!("replace {n}? [y]es, [n]o, [A]ll, [N]one, [r]ename: ");
            let Some(l) = line(run, &q) else {
                let _ = run
                    .io
                    .err()
                    .bytes(b" NULL\n(EOF or read error, treating as \"[N]one\" ...)\n");
                self.old = Old::Keep;
                // nobody was there to answer
                run.at_least(WARNING);
                return Answer::Leave;
            };
            match l.first() {
                Some(b'y' | b'Y') => return Answer::Replace,
                Some(b'n') => return Answer::Leave,
                Some(b'A') => {
                    self.old = Old::Replace;
                    return Answer::Replace;
                }
                Some(b'N') => {
                    self.old = Old::Keep;
                    return Answer::Leave;
                }
                Some(b'r' | b'R') => match line(run, "new name: ") {
                    Some(l) if !l.is_empty() => return Answer::Rename(l),
                    _ => {}
                },
                _ => {
                    let t = format!("error:  invalid response [{}]", shown_name(&l));
                    run.remark(&t);
                }
            }
        }
    }

    /// Unpacks a file or a link.
    fn extract(
        &mut self,
        run: &mut Run<'_>,
        e: &Entry<'_>,
        h: &Header,
        m: Method,
        path: &[u8],
    ) -> Result<(), Halt> {
        let Some(mut name) = self.place_name(run, path) else {
            return Ok(());
        };
        let fs = run.ctx.fs();
        self.make_room(run, &name);
        let mut asked = false;
        let (place, full, replaces) = loop {
            let full = self.full(&name);
            let place = match self.places.find(fs, 0, &name, !self.a.freshen) {
                Ok(p) => p,
                // not there: nothing to freshen
                Err(Lost::Io(e)) if self.a.freshen && e.kind() == io::ErrorKind::NotFound => {
                    return Ok(());
                }
                Err(e) => return self.lost(run, &full, e),
            };
            let old = match self.there(run, &place) {
                Ok(o) => o,
                Err(e) => return self.failed(run, &full, "cannot unpack", &e),
            };
            let Some(old) = old else {
                if self.a.freshen && !asked {
                    return Ok(());
                }
                break (place, full, false);
            };
            if self.a.newer && !asked && !self.newer(e, h, &old) {
                return Ok(());
            }
            if old.kind == FileKind::Dir {
                self.error(run, &full, "cannot unpack: a folder has the name");
                return Ok(());
            }
            match self.ask(run, &full) {
                Answer::Leave => return Ok(()),
                Answer::Replace => break (place, full, true),
                Answer::Rename(n) => match self.place_name(run, &n) {
                    Some(n) => name = n,
                    None => return Ok(()),
                },
            }
            asked = true;
        };
        // what is there stays until the new one is complete
        let Place { dir, leaf } = place;
        let first = if replaces {
            match run.ctx.secure_u64() {
                Ok(n) => OsString::from(format!(".gvnix-unzip-{n:016x}")),
                Err(e) => return self.failed(run, &full, "cannot unpack", &e),
            }
        } else {
            leaf.clone()
        };
        let place = Place {
            dir: dir.clone(),
            leaf: first.clone(),
        };
        let link = e.kind() == Kind::Symlink;
        let done = if link {
            self.link(run, e, h, m, place, &full)?
        } else {
            self.file(run, e, h, m, place, &full)?
        };
        if !done || !replaces {
            return Ok(());
        }
        let at = fs.at(Some(&dir), Path::new(&first));
        if let Err(e) = at.rename_in_place(&leaf) {
            let _ = at.remove_file();
            return self.failed(run, &full, "cannot replace the old file", &e);
        }
        Ok(())
    }

    /// Writes a file at `place`; whether it is complete.
    fn file(
        &mut self,
        run: &mut Run<'_>,
        e: &Entry<'_>,
        h: &Header,
        m: Method,
        place: Place,
        full: &[u8],
    ) -> Result<bool, Halt> {
        let new = WriteOpts {
            create: true,
            exclusive: true,
            // nobody else reads it before it is complete
            mode: Some(0o600),
            ..WriteOpts::default()
        };
        let opened = (run.ctx.fs())
            .at(Some(&place.dir), Path::new(&place.leaf))
            .open_write(new);
        let file = match opened {
            Ok(f) => f,
            Err(e) => {
                self.failed(run, full, "cannot create", &exists(e))?;
                return Ok(false);
            }
        };
        let mut u = Unfinished {
            place,
            file: Some(file),
            stays: false,
        };
        let Some(f) = u.file.as_mut() else {
            return Ok(false);
        };
        if self.a.quiet == 0 {
            run.print(Self::line(verb(m), &shown_name(full), "").as_bytes())?;
        }
        match self.data(run, e, h, m, To::File(f)) {
            Ok(Ok(())) => {}
            r => {
                self.told(run, full, r)?;
                return Ok(false);
            }
        }
        let about = h.about(e);
        let warn = |run: &mut Run<'_>, what: &str, e: &io::Error| {
            let n = shown_name(full);
            run.remark(&format!(
                "warning:  {n}: cannot set the {what}: {}",
                error_text(e)
            ));
            run.at_least(WARNING);
        };
        // the owner first: giving a file away takes its set-ID bits
        if let Some((uid, gid)) = about.owner.filter(|_| self.a.owners)
            && let Err(e) = f.set_owner(Some(uid), Some(gid))
        {
            warn(run, "owner", &e);
        }
        if let Err(e) = f.set_mode(self.mode(e))
            && !cfg!(windows)
        {
            warn(run, "mode", &e);
        }
        let time = about.mtime.or_else(|| e.mtime(self.a.tz));
        if let Some(t) = time.filter(|_| self.a.no_times < 2)
            && let Err(e) = f.set_times_to(SetTime::Keep, at_time(t))
        {
            warn(run, "time", &e);
        }
        if let Some(f) = u.file.take()
            && let Err(e) = f.close()
        {
            let _ = u.place.dir.remove_at(&u.place.leaf, false);
            self.failed(run, full, "cannot write", &e)?;
            return Ok(false);
        }
        Ok(true)
    }

    fn link(
        &mut self,
        run: &mut Run<'_>,
        e: &Entry<'_>,
        h: &Header,
        m: Method,
        place: Place,
        full: &[u8],
    ) -> Result<bool, Halt> {
        if e.size == 0 || e.size > TARGET {
            self.error(run, full, "damaged member: a link that leads nowhere");
            return Ok(false);
        }
        let mut target = Vec::new();
        match self.data(run, e, h, m, To::Memory(&mut target)) {
            Ok(Ok(())) if !target.contains(&0) => {}
            Ok(Ok(())) => {
                self.error(run, full, "damaged member: a link that leads nowhere");
                return Ok(false);
            }
            r => {
                self.told(run, full, r)?;
                return Ok(false);
            }
        }
        if self.a.quiet == 0 {
            let mut l = format!("    linking: {:<22}  -> ", shown_name(full)).into_bytes();
            l.extend_from_slice(&shown(&target));
            l.extend_from_slice(b" \n");
            run.print(&l)?;
        }
        let at = run.ctx.fs().at(Some(&place.dir), Path::new(&place.leaf));
        let to = PathBuf::from(os_from_bytes(&target));
        match at.symlink_pinned(&to, LinkKind::File) {
            Ok(p) => {
                let time = h.about(e).mtime.or_else(|| e.mtime(self.a.tz));
                if let Some(t) = time.filter(|_| self.a.no_times < 2) {
                    // not every system can
                    let _ = p.set_times(SetTime::Keep, at_time(t));
                }
                Ok(true)
            }
            Err(e) => {
                self.failed(run, full, "cannot make a link", &e)?;
                Ok(false)
            }
        }
    }
}

fn at_time(t: Stamp) -> SetTime {
    SetTime::At {
        secs: t.secs,
        nanos: t.nanos,
    }
}

fn verb(m: Method) -> &'static str {
    match m {
        Method::Deflate => "inflating",
        Method::Bzip2 => "bunzipping",
        _ => "extracting",
    }
}

/// What is wrong with the data of a member.
pub(super) fn fault(f: &Fault) -> String {
    match f {
        Fault::Crc(is, want) => format!("bad CRC {is:08x}  (should be {want:08x})"),
        Fault::Size => "damaged member: its size is not what the index says".into(),
        Fault::Data(e) => format!("damaged member: {e}"),
    }
}
