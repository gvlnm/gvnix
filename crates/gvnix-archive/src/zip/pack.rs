//! `zip`: adding, replacing and deleting members (`zip.c`, `zipup.c`, `fileio.c`).
//!
//! An archive is never changed in place: the new one is written beside it, without a visible
//! name of its own, and takes its place when it is complete. Whatever ends the run before that
//! leaves the old one as it was.

use super::data::{is_text, pour, unpacker};
use super::format::{
    ENCRYPTED, Entry, Index, Method, New, STREAMED, descriptor, end, extra, field, to_dos,
};
use super::pack_args::{Filter, Mode, ZipArgs, command};
use super::text::{name as shown_name, percent};
use super::unpack::{bad, fault};
use super::work::{Archive, Halt, Run};
use crate::names::{Cuts, Pattern, has_dotdot, parts};
use crate::place::{Lost, Places};
use gvnix_applet_api::fs::{AuthFs, ReadHandle, WriteHandle};
use gvnix_applet_api::prelude::*;
use gvnix_compress::frame::CHUNK;
use gvnix_compress::opts::os_from_bytes;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead as _, Read, Seek, SeekFrom, Write};

const WHO: &str = "zip error";

/// The statuses of zip.
const BAD_ARCHIVE: u8 = 3;
const BAD_TEST: u8 = 8;
const NOTHING: u8 = 12;
const NO_WRITE: u8 = 14;
const NO_CREATE: u8 = 15;
const USAGE: u8 = 16;
const NOT_READ: u8 = 18;

/// Files up to this size are packed in memory: their sizes are known before they are written.
const SMALL: usize = 1 << 20;
/// A file of this size may need large fields, whatever becomes of it while it is read.
const NEARLY_LARGE: u64 = 0xf000_0000;
const MOST: u64 = u32::MAX as u64 - 1;
/// The longest name that the format can store.
const NAME: usize = 65_535;

pub fn run(a: &ZipArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if a.help || a.about {
        let text = if a.help {
            command("").render_help().to_string()
        } else {
            "This is zip as in Zip 3.0 (July 5th 2008), by Info-ZIP; it is part of gvnix.\n\
             Methods: store, deflate, bzip2. There is no encryption.\n"
                .into()
        };
        let _ = io.out().bytes(text.as_bytes());
        return Ok(Status::OK);
    }
    // an unfinished archive is removed before the end
    ctx.catch_end_signals()?;
    let mut run = Run::new(ctx, io);
    run.aside = a.to_output();
    let r = pack(&mut run, a);
    Ok(run.status(r))
}

fn fatal(run: &mut Run<'_>, code: u8, text: String) -> Halt {
    run.say(WHO, text, None, None);
    Halt::Fatal(code)
}

fn warn(run: &mut Run<'_>, text: impl std::fmt::Display) {
    run.remark(&format!("\tzip warning: {text}"));
}

fn nothing(run: &mut Run<'_>, file: &OsStr) -> Halt {
    let n = shown_name(file.as_encoded_bytes());
    fatal(run, NOTHING, format!("Nothing to do! ({n})"))
}

/// A file that was found.
struct Found {
    /// Its name on the command line; `None`: the stage input.
    operand: Option<usize>,
    /// What is below that.
    below: Vec<u8>,
    /// As it is stored.
    name: Vec<u8>,
    meta: FileMeta,
    done: bool,
}

/// The archive before.
struct Before {
    file: Archive,
    meta: FileMeta,
    index: Index,
}

fn pack(run: &mut Run<'_>, a: &ZipArgs) -> Result<(), Halt> {
    let file = a.file();
    let mut old = if a.to_output() {
        None
    } else {
        before(run, a, &file)?
    };
    if old.is_none() && matches!(a.mode, Mode::Freshen | Mode::Delete) {
        let n = shown_name(file.as_encoded_bytes());
        warn(run, format_args!("{n} not found or empty"));
        return Err(nothing(run, &file));
    }
    let mut operands = a.names.clone();
    if a.names_from_input {
        operands.extend(listed(run)?);
    }
    let mut have: HashMap<Vec<u8>, Vec<usize>> = HashMap::new();
    if let Some(o) = &old {
        for (i, e) in o.index.iter().enumerate() {
            have.entry(e.path().into_owned()).or_default().push(i);
        }
    }
    if a.mode == Mode::Delete {
        let Some(o) = old.as_mut() else {
            return Ok(());
        };
        return delete(run, a, &file, o, &operands);
    }
    // what is newer on the disk than in the archive
    if operands.is_empty()
        && matches!(a.mode, Mode::Update | Mode::Freshen)
        && let Some(o) = &old
    {
        let all = o.index.iter().map(|e| e.path().into_owned());
        let safe = all.filter(|n| !has_dotdot(n) && !n.starts_with(b"/") && !n.contains(&0));
        operands = safe.map(|n| os_from_bytes(&n)).collect();
        let fs = run.ctx.fs();
        operands.retain(|n| fs.metadata(Path::new(n), !a.symlinks).is_ok());
        if operands.is_empty() {
            return Err(Halt::Fatal(NOTHING));
        }
    }
    let mut scan = Scan {
        a,
        operands: &operands,
        include: a.include.as_ref().map(|f| patterns(run, f)).transpose()?,
        exclude: patterns(run, &a.exclude)?,
        itself: match &old {
            Some(o) => o.meta.identity(),
            None => run.io.out().target_meta().and_then(FileMeta::identity),
        }
        .filter(|_| old.is_some() || a.to_output()),
        cuts: Cuts::default(),
        names: HashMap::new(),
        found: Vec::new(),
    };
    scan.all(run)?;
    let mut found = scan.found;
    if found.is_empty() {
        return Err(nothing(run, &file));
    }
    if a.mode != Mode::Add {
        let index = old.as_ref().map(|o| &o.index);
        found.retain(|f| {
            let at = have.get(&f.name).and_then(|v| v.last());
            match (at, index) {
                (Some(i), Some(x)) => newer(&f.meta, &x.get(*i), a.tz),
                _ => a.mode == Mode::Update,
            }
        });
        if found.is_empty() {
            // there is nothing wrong with that, so there is no message
            return Err(Halt::Fatal(run.code.max(NOTHING)));
        }
    }
    let mut w = Work::new(run, a, &file, old.as_ref())?;
    let mut new: HashMap<&[u8], usize> = HashMap::new();
    for (i, f) in found.iter().enumerate() {
        new.insert(&f.name, i);
    }
    let mut source = Source {
        a,
        operands: &operands,
        places: None,
    };
    let mut done = vec![false; found.len()];
    let mut tried = vec![false; found.len()];
    if let Some(o) = &mut old {
        w.front(run, o)?;
        for i in 0..o.index.len() {
            let e = o.index.get(i);
            let path = e.path();
            let verb = if a.mode == Mode::Freshen {
                "freshening"
            } else {
                "updating"
            };
            match new.get(&*path) {
                // of several members with one name, all are replaced by one
                Some(&f) if tried[f] && done[f] => continue,
                Some(&f) if !tried[f] => {
                    tried[f] = true;
                    done[f] = w.add(run, &mut source, &found[f], verb)?;
                    if done[f] {
                        continue;
                    }
                }
                _ => {}
            }
            w.copy(run, &mut o.file, &o.index, &e)?;
        }
    }
    for (i, f) in found.iter().enumerate() {
        if !tried[i] {
            done[i] = w.add(run, &mut source, f, "adding")?;
        }
    }
    let unread = done.iter().filter(|d| !**d).count();
    if unread == found.len() {
        if run.code == 0 {
            return Err(nothing(run, &file));
        }
        warn(run, "Not all files were readable");
        return Err(Halt::Fatal(run.code));
    }
    let comment = old.as_ref().map_or(&b""[..], |o| &o.index.comment);
    w.finish(run, comment)?;
    drop(old);
    w.replace(run)?;
    if unread > 0 {
        warn(
            run,
            format_args!("Not all files were readable: {unread} of {}", found.len()),
        );
    }
    drop(w);
    drop(new);
    if a.remove {
        for (f, d) in found.iter_mut().zip(done) {
            f.done = d;
        }
        source.remove(run, &found);
    }
    Ok(())
}

/// Opens the archive that is there.
fn before(run: &mut Run<'_>, a: &ZipArgs, file: &OsStr) -> Result<Option<Before>, Halt> {
    let told = shown_name(file.as_encoded_bytes());
    let (mut f, meta) = match run.open(Path::new(file)) {
        Ok(x) => x,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            let t = super::work::about(file, &e);
            run.say(WHO, t, Some(file.as_encoded_bytes()), Some(&e));
            return Err(Halt::Fatal(BAD_ARCHIVE));
        }
    };
    let index = match Index::read(&mut f) {
        Ok(x) => x,
        Err(b) => {
            let t = format!("{told}: {}; nothing was changed", bad(b).1);
            return Err(fatal(run, BAD_ARCHIVE, t));
        }
    };
    if index.overlaps {
        let t = format!("{told}: its members lie in each other; nothing was changed");
        return Err(fatal(run, BAD_ARCHIVE, t));
    }
    if index.before > 0 && !a.quiet {
        warn(
            run,
            format_args!("{} bytes before the archive are kept", index.before),
        );
    }
    Ok(Some(Before {
        file: f,
        meta,
        index,
    }))
}

/// The names of `-@`.
fn listed(run: &mut Run<'_>) -> Result<Vec<OsString>, Halt> {
    let r = io::BufReader::new(run.stage_input());
    lines(run, r, "the input")
}

/// The lines of a list, without their ends; empty ones are left out.
fn lines(run: &mut Run<'_>, mut r: impl io::BufRead, what: &str) -> Result<Vec<OsString>, Halt> {
    let mut v = Vec::new();
    loop {
        run.alive()?;
        let mut l = Vec::new();
        let n = match r.by_ref().take(NAME as u64 + 2).read_until(b'\n', &mut l) {
            Ok(n) => n,
            Err(_) if run.ctx.cancelled() => return Err(Halt::Cancelled),
            Err(e) => {
                let t = format!("cannot read {what}: {}", error_text(&e));
                return Err(fatal(run, NOT_READ, t));
            }
        };
        if n == 0 {
            return Ok(v);
        }
        if l.len() > NAME + 1 {
            return Err(fatal(run, USAGE, format!("a line of {what} is too long")));
        }
        if l.ends_with(b"\n") {
            l.pop();
        }
        if l.ends_with(b"\r") {
            l.pop();
        }
        if !l.is_empty() {
            v.push(os_from_bytes(&l));
        }
    }
}

fn patterns(run: &mut Run<'_>, v: &[Filter]) -> Result<Vec<Pattern>, Halt> {
    let mut all = Vec::new();
    for f in v {
        match f {
            Filter::Pattern(p) => all.push(p.clone()),
            Filter::File(f, rule) => match run.ctx.fs().open_read(Path::new(f)) {
                Ok(h) => {
                    let n = shown_name(f.as_encoded_bytes());
                    for l in lines(run, io::BufReader::new(h), &n)? {
                        all.push(Pattern {
                            text: l.as_encoded_bytes().to_vec(),
                            rule: *rule,
                        });
                    }
                }
                Err(e) => {
                    let t = super::work::about(f, &e);
                    run.say(WHO, t, Some(f.as_encoded_bytes()), Some(&e));
                    return Err(Halt::Fatal(USAGE));
                }
            },
        }
    }
    Ok(all)
}

/// Whether the file is newer than the member. Times of MS-DOS have steps of two seconds.
fn newer(m: &FileMeta, e: &Entry<'_>, tz: Tz) -> bool {
    let secs = m.mtime.unwrap_or(0).div_euclid(1_000_000_000);
    match e.about().mtime {
        Some(t) => secs > t.secs,
        None => to_dos(secs, tz) > e.dos,
    }
}

/// Finds the files.
struct Scan<'a> {
    a: &'a ZipArgs,
    operands: &'a [OsString],
    include: Option<Vec<Pattern>>,
    exclude: Vec<Pattern>,
    /// The archive.
    itself: Option<(u64, u64)>,
    cuts: Cuts,
    /// Stored names, and what was stored with them.
    names: HashMap<Vec<u8>, usize>,
    found: Vec<Found>,
}

/// A folder that is being read.
struct Open {
    dir: DirHandle,
    names: std::vec::IntoIter<OsString>,
    below: Vec<u8>,
    id: Option<(u64, u64)>,
}

impl Scan<'_> {
    fn all(&mut self, run: &mut Run<'_>) -> Result<(), Halt> {
        for i in 0..self.operands.len() {
            run.alive()?;
            self.operand(run, i)?;
        }
        Ok(())
    }

    fn operand(&mut self, run: &mut Run<'_>, i: usize) -> Result<(), Halt> {
        let op = &self.operands[i];
        if op == "-" && !self.a.names_from_input {
            let meta = FileMeta {
                kind: FileKind::File,
                mtime: Some(run.ctx.wall_clock()),
                mode: Some(0o600),
                ..FileMeta::default()
            };
            return self.take(run, None, Vec::new(), b"-".to_vec(), meta);
        }
        let follow = !self.a.symlinks;
        let told = shown_name(op.as_encoded_bytes());
        let at = run.ctx.fs().at(None, Path::new(op));
        let meta = match at.metadata(follow) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                warn(run, format_args!("name not matched: {told}"));
                return Ok(());
            }
            Err(e) => {
                unread(run, op.as_encoded_bytes(), &e);
                return Ok(());
            }
        };
        let dir = meta.kind == FileKind::Dir;
        self.consider(run, i, Vec::new(), meta)?;
        if !dir || !self.a.recurse {
            return Ok(());
        }
        let first = if follow {
            at.open_dir_following()
        } else {
            at.open_dir()
        };
        let mut stack = Vec::new();
        match first {
            Ok(d) => self.enter(run, &mut stack, i, d, Vec::new()),
            Err(e) => unread(run, op.as_encoded_bytes(), &e),
        }
        while let Some(o) = stack.last_mut() {
            run.alive()?;
            let Some(n) = o.names.next() else {
                stack.pop();
                continue;
            };
            let mut below = o.below.clone();
            if !below.is_empty() {
                below.push(b'/');
            }
            below.extend_from_slice(n.as_encoded_bytes());
            let meta = match o.dir.metadata_at(&n, follow) {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    let t = shown_name(&self.full(i, &below));
                    warn(run, format_args!("name not matched: {t}"));
                    continue;
                }
                Err(e) => {
                    unread(run, &self.full(i, &below), &e);
                    continue;
                }
            };
            let dir = meta.kind == FileKind::Dir;
            if dir && self.pruned(i, &below) {
                continue;
            }
            self.consider(run, i, below.clone(), meta)?;
            if !dir {
                continue;
            }
            let opened = if follow {
                o.dir.open_dir_at_following(&n)
            } else {
                o.dir.open_dir_at(&n)
            };
            match opened {
                Ok(d) => self.enter(run, &mut stack, i, d, below),
                Err(e) => unread(run, &self.full(i, &below), &e),
            }
        }
        Ok(())
    }

    /// The name as it would be typed.
    fn full(&self, i: usize, below: &[u8]) -> Vec<u8> {
        let mut v = self.operands[i].as_encoded_bytes().to_vec();
        if !below.is_empty() {
            if !v.ends_with(b"/") {
                v.push(b'/');
            }
            v.extend_from_slice(below);
        }
        if cfg!(windows) {
            v.iter_mut()
                .filter(|b| **b == b'\\')
                .for_each(|b| *b = b'/');
            if let [d, b':', rest @ ..] = &v[..]
                && d.is_ascii_alphabetic()
            {
                v = rest.to_vec();
            }
        }
        v
    }

    fn enter(
        &self,
        run: &mut Run<'_>,
        stack: &mut Vec<Open>,
        i: usize,
        dir: DirHandle,
        below: Vec<u8>,
    ) {
        let id = dir.metadata().ok().and_then(|m| m.identity());
        if id.is_some() && stack.iter().any(|o| o.id == id) {
            let t = shown_name(&self.full(i, &below));
            warn(
                run,
                format_args!("a link leads back to a folder above it: {t}"),
            );
            return;
        }
        let (names, e) = dir.entries();
        if let Some(e) = e {
            unread(run, &self.full(i, &below), &e);
        }
        // sorted, so that the same files give the same archive
        let mut names: Vec<OsString> = names.into_iter().map(|e| e.name).collect();
        names.sort_unstable();
        stack.push(Open {
            dir,
            names: names.into_iter(),
            below,
            id,
        });
    }

    /// Everything below the folder is left out: a pattern that matches it ends with a star.
    fn pruned(&self, i: usize, below: &[u8]) -> bool {
        let full = self.full(i, below);
        let mut name = parts(&full[crate::names::unsafe_prefix(&full)..]).join(&b'/');
        name.push(b'/');
        let all = |p: &&Pattern| p.rule.wildcards && p.text.ends_with(b"*");
        let star = |p: &Pattern| !p.text.ends_with(b"\\*");
        self.exclude
            .iter()
            .filter(all)
            .any(|p| star(p) && p.matches(&name))
    }

    /// Takes a file if its name is wanted.
    fn consider(
        &mut self,
        run: &mut Run<'_>,
        i: usize,
        below: Vec<u8>,
        meta: FileMeta,
    ) -> Result<(), Halt> {
        let full = self.full(i, &below);
        let told = || shown_name(&full);
        if self.itself.is_some() && meta.identity() == self.itself {
            return Ok(());
        }
        let dir = meta.kind == FileKind::Dir;
        match meta.kind {
            FileKind::File | FileKind::Dir | FileKind::Symlink => {}
            FileKind::Fifo => {
                warn(run, format_args!("ignoring FIFO (Named Pipe): {}", told()));
                return Ok(());
            }
            _ => {
                warn(run, format_args!("ignoring special file: {}", told()));
                return Ok(());
            }
        }
        if dir && (self.a.no_dirs || self.a.junk_paths) {
            return Ok(());
        }
        let (safe, say) = self.cuts.safe(&full, false);
        // a slash is cut off without a word, as in Info-ZIP
        if let Some(t) = say.filter(|_| has_dotdot(&full)) {
            warn(run, t);
        }
        let all = parts(safe);
        let all = match all.split_last() {
            Some((l, _)) if self.a.junk_paths => std::slice::from_ref(l),
            _ => &all[..],
        };
        let mut name = all.join(&b'/');
        // the folder where the command runs has no name
        if name.is_empty() {
            return Ok(());
        }
        if dir {
            name.push(b'/');
        }
        if name.len() > NAME {
            warn(run, format_args!("the name is too long: {}", told()));
            run.at_least(NOT_READ);
            return Ok(());
        }
        let hit = |v: &[Pattern]| v.iter().any(|p| p.matches(&name));
        if self.include.as_ref().is_some_and(|v| !hit(v)) || hit(&self.exclude) {
            return Ok(());
        }
        self.take(run, Some(i), below, name, meta)
    }

    fn take(
        &mut self,
        run: &mut Run<'_>,
        operand: Option<usize>,
        below: Vec<u8>,
        name: Vec<u8>,
        meta: FileMeta,
    ) -> Result<(), Halt> {
        if let Some(first) = self.names.get(&name) {
            let f = &self.found[*first];
            let text = |o: Option<usize>, b: &[u8]| o.map(|i| parts(&self.full(i, b)).join(&b'/'));
            let (x, y) = (text(f.operand, &f.below), text(operand, &below));
            if x == y || (meta.kind == FileKind::Dir && f.meta.identity() == meta.identity()) {
                return Ok(());
            }
            let t = |n: Option<Vec<u8>>| shown_name(&n.unwrap_or_default());
            warn(
                run,
                format_args!(
                    "  first full name: {}\n                      second full name: {}\n         \
                     \x20           name in zip file repeated: {}{}",
                    t(x),
                    t(y),
                    shown_name(&name),
                    if self.a.junk_paths {
                        "\n                     this may be a result of using -j"
                    } else {
                        ""
                    }
                ),
            );
            return Err(fatal(
                run,
                USAGE,
                "Invalid command arguments (cannot repeat names in zip file)".into(),
            ));
        }
        self.names.insert(name.clone(), self.found.len());
        self.found.push(Found {
            operand,
            below,
            name,
            meta,
            done: false,
        });
        Ok(())
    }
}

/// A file could not be read.
fn unread(run: &mut Run<'_>, name: &[u8], e: &io::Error) {
    let t = format!(
        "could not open for reading: {}: {}",
        shown_name(name),
        error_text(e)
    );
    warn(run, t);
    run.at_least(NOT_READ);
}

/// Opens the files that were found.
struct Source<'a> {
    a: &'a ZipArgs,
    operands: &'a [OsString],
    /// The folder of the last name of the command line.
    places: Option<(usize, Places)>,
}

impl Source<'_> {
    /// Calls `g` with the place of a file.
    fn with<R>(
        &mut self,
        run: &Run<'_>,
        f: &Found,
        g: impl FnOnce(&gvnix_applet_api::fs::At<'_>) -> io::Result<R>,
    ) -> io::Result<R> {
        self.beside(run, f, None, g)
    }

    /// The same for another name in the folder of the file.
    fn beside<R>(
        &mut self,
        run: &Run<'_>,
        f: &Found,
        leaf: Option<&OsStr>,
        g: impl FnOnce(&gvnix_applet_api::fs::At<'_>) -> io::Result<R>,
    ) -> io::Result<R> {
        let fs = run.ctx.fs();
        let Some(i) = f.operand else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let op = Path::new(&self.operands[i]);
        if f.below.is_empty() {
            return match leaf {
                Some(l) => g(&fs.at(None, &op.with_file_name(l))),
                None => g(&fs.at(None, op)),
            };
        }
        if self.places.as_ref().is_none_or(|(o, _)| *o != i) {
            self.places = Some((i, Places::new([op.to_path_buf()], 0, false)));
        }
        let Some((_, p)) = &mut self.places else {
            return Err(io::ErrorKind::NotFound.into());
        };
        // with -y nothing below the name is reached through a link
        let place = if self.a.symlinks {
            p.find(fs, 0, &f.below, false)
        } else {
            p.trusted(fs, 0, &f.below, false)
        };
        match place {
            Ok(p) => g(&fs.at(Some(&p.dir), Path::new(leaf.unwrap_or(&p.leaf)))),
            Err(Lost::Io(e)) => Err(e),
            Err(Lost::Link(_) | Lost::Name) => Err(io::ErrorKind::NotFound.into()),
        }
    }

    /// Removes one file if it is what was stored. It gets another name first: what has the old
    /// name when it is removed may be something else by then.
    fn remove_file(&mut self, run: &Run<'_>, f: &Found, follow: bool) -> io::Result<()> {
        let same = |m: &FileMeta| (m.identity(), m.size, m.mtime);
        let changed = || io::Error::other("it has changed since it was read");
        let own = self.with(run, f, |at| {
            let own = at.metadata(false)?;
            let read = match own.kind {
                FileKind::Symlink if follow => at.metadata(true)?,
                _ => own.clone(),
            };
            if same(&read) != same(&f.meta) {
                return Err(changed());
            }
            Ok(own)
        })?;
        let aside = OsString::from(format!(".gvnix-zip-{:016x}", run.ctx.secure_u64()?));
        self.with(run, f, |at| at.rename_in_place(&aside))?;
        let removed = self.beside(run, f, Some(&aside), |at| {
            if same(&at.metadata(false)?) != same(&own) {
                return Err(changed());
            }
            at.remove_file()
        });
        let Err(e) = removed else {
            return Ok(());
        };
        // back to its name, unless that is taken again
        let old = self.with(run, f, |at| match at.metadata(false) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                Ok(at.path().file_name().map(OsStr::to_os_string))
            }
            _ => Ok(None),
        })?;
        let back = match old {
            Some(n) => self.beside(run, f, Some(&aside), |at| at.rename_in_place(&n)),
            None => Err(io::ErrorKind::AlreadyExists.into()),
        };
        Err(match back {
            Ok(()) => e,
            Err(_) => io::Error::other(format!(
                "{}; it is {} now",
                error_text(&e),
                aside.to_string_lossy() // lint: allow(lossy) the name is ASCII
            )),
        })
    }

    /// `-m`: removes what is in the archive now, and folders that are empty then.
    fn remove(&mut self, run: &mut Run<'_>, found: &[Found]) {
        let follow = !self.a.symlinks;
        let all = || found.iter().filter(|f| f.done && f.operand.is_some());
        for f in all().filter(|f| f.meta.kind != FileKind::Dir) {
            let r = self.remove_file(run, f, follow);
            if let Err(e) = r {
                let t = shown_name(&f.name);
                warn(
                    run,
                    format_args!("could not remove {t}: {}", error_text(&e)),
                );
                run.at_least(NOT_READ);
            }
        }
        // the inner ones were found later
        let dirs: Vec<&Found> = all().filter(|f| f.meta.kind == FileKind::Dir).collect();
        for f in dirs.into_iter().rev() {
            // something else may be in it
            let _ = self.with(run, f, |at| at.remove_dir());
            self.places = None;
        }
    }
}

/// Where the archive goes.
struct Sink {
    /// `None`: to the stage output.
    file: Option<WriteHandle>,
    buf: Vec<u8>,
    /// Bytes of the archive so far.
    pos: u64,
}

impl Sink {
    fn put(&mut self, run: &mut Run<'_>, b: &[u8]) -> Result<(), Halt> {
        self.pos += b.len() as u64;
        if self.buf.is_empty() && b.len() >= CHUNK {
            return self.push(run, b);
        }
        self.buf.extend_from_slice(b);
        if self.buf.len() >= CHUNK {
            self.flush(run)?;
        }
        Ok(())
    }

    fn push(&mut self, run: &mut Run<'_>, b: &[u8]) -> Result<(), Halt> {
        match &mut self.file {
            None => run.out(b),
            Some(f) => f.write_all(b).map_err(|e| no_write(run, &e)),
        }
    }

    fn flush(&mut self, run: &mut Run<'_>) -> Result<(), Halt> {
        let b = std::mem::take(&mut self.buf);
        let r = self.push(run, &b);
        self.buf = b;
        self.buf.clear();
        r
    }

    /// Writes `b` at `at`, where something else was before.
    fn patch(&mut self, run: &mut Run<'_>, at: u64, b: &[u8]) -> Result<(), Halt> {
        self.flush(run)?;
        let pos = self.pos;
        let Some(f) = &mut self.file else {
            return Ok(());
        };
        let r = f
            .seek(SeekFrom::Start(at))
            .and_then(|_| f.write_all(b))
            .and_then(|()| f.seek(SeekFrom::Start(pos)));
        r.map(drop).map_err(|e| no_write(run, &e))
    }

    /// Goes back to `at`; what was written after it is forgotten.
    fn back(&mut self, run: &mut Run<'_>, at: u64) -> Result<(), Halt> {
        self.flush(run)?;
        self.pos = at;
        let Some(f) = &mut self.file else {
            return Ok(());
        };
        let r = f.set_len(at).and_then(|()| f.seek(SeekFrom::Start(at)));
        r.map(drop).map_err(|e| no_write(run, &e))
    }
}

fn no_write(run: &mut Run<'_>, e: &io::Error) -> Halt {
    let t = format!("cannot write the archive: {}", error_text(e));
    run.say(WHO, t, None, Some(e));
    Halt::Fatal(NO_WRITE)
}

/// Something that packs into memory.
enum Packer {
    Stored,
    Deflate(flate2::write::DeflateEncoder<Vec<u8>>),
    Bzip2(bzip2::write::BzEncoder<Vec<u8>>),
}

impl Packer {
    fn new(m: Method, level: u32) -> Packer {
        match m {
            Method::Deflate => Packer::Deflate(flate2::write::DeflateEncoder::new(
                Vec::with_capacity(2 * CHUNK),
                flate2::Compression::new(level),
            )),
            Method::Bzip2 => Packer::Bzip2(bzip2::write::BzEncoder::new(
                Vec::with_capacity(2 * CHUNK),
                bzip2::Compression::new(level.clamp(1, 9)),
            )),
            _ => Packer::Stored,
        }
    }

    /// Packs `b`; what comes out of it goes to `f`. Writing to memory does not fail.
    fn pack(&mut self, b: &[u8]) -> io::Result<Vec<u8>> {
        match self {
            Packer::Stored => Ok(b.to_vec()),
            Packer::Deflate(z) => {
                z.write_all(b)?;
                Ok(std::mem::take(z.get_mut()))
            }
            Packer::Bzip2(z) => {
                z.write_all(b)?;
                Ok(std::mem::take(z.get_mut()))
            }
        }
    }

    fn finish(self) -> io::Result<Vec<u8>> {
        match self {
            Packer::Stored => Ok(Vec::new()),
            Packer::Deflate(z) => z.finish(),
            Packer::Bzip2(z) => z.finish(),
        }
    }
}

/// A file beside the archive, which is removed unless it takes its place.
struct Fresh {
    fs: AuthFs,
    path: PathBuf,
    target: PathBuf,
    /// It is no longer there.
    gone: bool,
}

impl Drop for Fresh {
    fn drop(&mut self) {
        if !self.gone {
            let _ = self.fs.remove_file(&self.path);
        }
    }
}

/// The new archive.
struct Work<'a> {
    a: &'a ZipArgs,
    // closed before it is removed: Windows does not remove an open file
    sink: Sink,
    fresh: Option<Fresh>,
    /// As named, for messages.
    told: String,
    replaces: Option<FileMeta>,
    index: Vec<u8>,
    entries: u64,
    /// Sizes of everything in it.
    size: u64,
    packed: u64,
    buf: Vec<u8>,
}

impl<'a> Work<'a> {
    fn new(
        run: &mut Run<'_>,
        a: &'a ZipArgs,
        file: &OsStr,
        old: Option<&Before>,
    ) -> Result<Work<'a>, Halt> {
        let told = shown_name(file.as_encoded_bytes());
        let (fresh, out) = if a.to_output() {
            (None, None)
        } else {
            match Self::create(run, Path::new(file), old.is_some()) {
                Ok((f, w)) => (Some(f), Some(w)),
                Err(e) => {
                    let t = format!("Could not create output file ({told}): {}", error_text(&e));
                    run.say(WHO, t, Some(file.as_encoded_bytes()), Some(&e));
                    return Err(Halt::Fatal(NO_CREATE));
                }
            }
        };
        Ok(Work {
            a,
            sink: Sink {
                file: out,
                buf: Vec::with_capacity(2 * CHUNK),
                pos: 0,
            },
            fresh,
            told,
            replaces: old.map(|o| o.meta.clone()),
            index: Vec::new(),
            entries: 0,
            size: 0,
            packed: 0,
            buf: vec![0; 2 * CHUNK],
        })
    }

    fn create(run: &Run<'_>, file: &Path, old: bool) -> io::Result<(Fresh, WriteHandle)> {
        let fs = run.ctx.fs();
        // through a link the file it leads to is replaced, not the link
        let target = if old {
            fs.canonicalize(file, CanonMode::Existing)?
        } else {
            file.to_path_buf()
        };
        let path = target.with_file_name(format!(".gvnix-zip-{:016x}", run.ctx.secure_u64()?));
        let w = fs.open_write(
            &path,
            WriteOpts {
                create: true,
                exclusive: true,
                mode: old.then_some(0o600),
                ..WriteOpts::default()
            },
        )?;
        Ok((
            Fresh {
                fs: fs.clone(),
                path,
                target,
                gone: false,
            },
            w,
        ))
    }

    /// What is in front of an archive stays: a program that unpacks it.
    fn front(&mut self, run: &mut Run<'_>, o: &mut Before) -> Result<(), Halt> {
        let first = o.index.iter().map(|e| e.offset).min();
        let n = first.unwrap_or(o.index.start);
        self.bytes(run, &mut o.file, 0, n)
    }

    fn bytes(&mut self, run: &mut Run<'_>, f: &mut Archive, at: u64, n: u64) -> Result<(), Halt> {
        let broken = |run: &mut Run<'_>, e: &io::Error| {
            let t = format!("cannot read the archive: {}", error_text(e));
            fatal(run, BAD_ARCHIVE, t)
        };
        let mut left = n;
        if n > 0 {
            f.seek(SeekFrom::Start(at)).map_err(|e| broken(run, &e))?;
        }
        while left > 0 {
            run.alive()?;
            let k = left.min(self.buf.len() as u64) as usize;
            f.read_exact(&mut self.buf[..k])
                .map_err(|e| broken(run, &e))?;
            self.sink.put(run, &self.buf[..k])?;
            left -= k as u64;
        }
        Ok(())
    }

    fn count(&mut self, record: &[u8], size: u64, packed: u64) {
        self.index.extend_from_slice(record);
        self.entries += 1;
        self.size = self.size.saturating_add(size);
        self.packed = self.packed.saturating_add(packed);
    }

    /// Takes a member over as it is.
    fn copy(
        &mut self,
        run: &mut Run<'_>,
        f: &mut Archive,
        x: &Index,
        e: &Entry<'_>,
    ) -> Result<(), Halt> {
        let h = x.header(f, e).and_then(|h| {
            if h.name == e.name {
                Ok(h)
            } else {
                Err("its header and the index say different names".into())
            }
        });
        let h = match h {
            Ok(h) => h,
            Err(t) => {
                let t = format!(
                    "{}: {}: {t}; nothing was changed",
                    self.told,
                    shown_name(&e.path())
                );
                return Err(fatal(run, BAD_ARCHIVE, t));
            }
        };
        let at = self.sink.pos;
        self.sink.put(run, &h.fixed)?;
        self.sink.put(run, &h.name)?;
        self.sink.put(run, &h.extra)?;
        self.bytes(run, f, h.data, e.packed)?;
        // what the header itself says about what comes after the data
        if u16::from_le_bytes([h.fixed[6], h.fixed[7]]) & STREAMED != 0 {
            let d = descriptor(e.crc, e.packed, e.size, h.large);
            self.sink.put(run, &d)?;
        }
        self.count(&e.moved(at), e.size, e.packed);
        Ok(())
    }

    /// Writes one file; whether it is in the archive now.
    fn add(
        &mut self,
        run: &mut Run<'_>,
        s: &mut Source<'_>,
        f: &Found,
        verb: &str,
    ) -> Result<bool, Halt> {
        run.alive()?;
        let follow = !self.a.symlinks;
        let mut meta = f.meta.clone();
        let mut input: Option<Content> = None;
        let mut target = Vec::new();
        match (meta.kind, f.operand) {
            (_, None) => {
                input = Some(Content::Stage(run.stage_input()));
            }
            (FileKind::File, _) => {
                let r = s.with(run, f, |at| {
                    let h = at.open_read_ready(follow)?;
                    Ok((h.metadata()?, h))
                });
                match r {
                    Ok((m, h)) if m.kind == FileKind::File => {
                        meta = m;
                        input = Some(Content::File(h));
                    }
                    Ok(_) => {
                        unread(run, &f.name, &io::Error::other("it is no file any more"));
                        return Ok(false);
                    }
                    Err(e) => {
                        unread(run, &f.name, &e);
                        return Ok(false);
                    }
                }
            }
            (FileKind::Symlink, _) => match s.with(run, f, |at| at.read_link()) {
                Ok(t) => target = t.into_os_string().into_encoded_bytes(),
                Err(e) => {
                    unread(run, &f.name, &e);
                    return Ok(false);
                }
            },
            _ => {}
        }
        if !self.a.quiet {
            let n = shown_name(&f.name);
            run.print(format!("{verb:>8}: {n}").as_bytes())?;
        }
        let mut new = self.described(f, &meta);
        let at = self.sink.pos;
        let whole = match &mut input {
            None => {
                new.method = Method::Stored;
                self.small(run, &mut new, &target)?;
                true
            }
            Some(i) => self.file(run, &mut new, i, meta.size, f)?,
        };
        if !whole {
            // what there was of it is taken back
            if !self.a.quiet {
                run.print(b"\n")?;
            }
            if self.sink.file.is_none() && self.sink.pos != at {
                return Err(fatal(run, NOT_READ, "the output has half of a file".into()));
            }
            self.sink.back(run, at)?;
            return Ok(false);
        }
        self.count(&new.record(at), new.size, new.packed);
        if !self.a.quiet {
            let what = match new.method {
                Method::Stored => "stored",
                Method::Bzip2 => "bzipped",
                _ => "deflated",
            };
            let p = percent(new.size, new.packed);
            let l = if self.a.verbose {
                format!("\t(in={}) (out={}) ({what} {p}%)\n", new.size, new.packed)
            } else {
                format!(" ({what} {p}%)\n")
            };
            run.print(l.as_bytes())?;
        }
        Ok(true)
    }

    fn described(&self, f: &Found, m: &FileMeta) -> New {
        let secs = m.mtime.unwrap_or(0).div_euclid(1_000_000_000);
        let (kind, mode) = match m.kind {
            FileKind::Dir => (0o040_000, 0o755),
            FileKind::Symlink => (0o120_000, 0o777),
            _ => (0o100_000, 0o644),
        };
        let mut more = Vec::new();
        if !self.a.plain {
            if let Ok(t) = i32::try_from(secs) {
                let mut d = vec![1];
                d.extend_from_slice(&t.to_le_bytes());
                field(&mut more, extra::TIMES, &d);
            }
            if let (Some(u), Some(g)) = (m.uid, m.gid) {
                let mut d = vec![1, 4];
                d.extend_from_slice(&u.to_le_bytes());
                d.push(4);
                d.extend_from_slice(&g.to_le_bytes());
                field(&mut more, extra::OWNER, &d);
            }
        }
        let ends = |s: &OsString| {
            let (n, s) = (&f.name, s.as_encoded_bytes());
            n.len() >= s.len() && n[n.len() - s.len()..].eq_ignore_ascii_case(s)
        };
        let plain = self.a.level == 0 || self.a.stored.iter().any(ends);
        New {
            name: f.name.clone(),
            method: if plain { Method::Stored } else { self.a.method },
            flags: 0,
            crc: 0,
            packed: 0,
            size: 0,
            mode: kind | m.mode.unwrap_or(mode) & 0o7777,
            text: false,
            dos: to_dos(secs, self.a.tz),
            extra: more,
            large: false,
        }
    }

    /// A member that is in memory.
    fn small(&mut self, run: &mut Run<'_>, new: &mut New, data: &[u8]) -> Result<(), Halt> {
        new.crc = super::format::crc(data);
        new.size = data.len() as u64;
        new.text = new.mode >> 12 == 0o10 && is_text(&data[..data.len().min(CHUNK)]);
        let mut packed = None;
        if new.method != Method::Stored && !data.is_empty() {
            let mut p = Packer::new(new.method, self.a.level);
            let v = p.pack(data).and_then(|mut v| {
                v.extend_from_slice(&p.finish()?);
                Ok(v)
            });
            packed = v.ok().filter(|v| v.len() < data.len());
        }
        if packed.is_none() {
            new.method = Method::Stored;
        }
        new.flags = self.level(new.method);
        let v = packed.as_deref().unwrap_or(data);
        new.packed = v.len() as u64;
        self.sink.put(run, &new.header())?;
        self.sink.put(run, v)
    }

    /// The bits that tell the level.
    fn level(&self, m: Method) -> u16 {
        match (m, self.a.level) {
            (Method::Deflate, 8 | 9) => 2,
            (Method::Deflate, 1 | 2) => 4,
            _ => 0,
        }
    }

    /// The contents of a file. `hint`: its size, when it has one.
    fn file(
        &mut self,
        run: &mut Run<'_>,
        new: &mut New,
        i: &mut Content,
        hint: u64,
        f: &Found,
    ) -> Result<bool, Halt> {
        let broken = |run: &mut Run<'_>, e: io::Error| {
            if run.ctx.cancelled() {
                return Err(Halt::Cancelled);
            }
            unread(run, &f.name, &e);
            Ok(false)
        };
        let mut first = Vec::new();
        if let Err(e) = i.by_ref().take(SMALL as u64 + 1).read_to_end(&mut first) {
            return broken(run, e);
        }
        if first.len() <= SMALL {
            self.small(run, new, &first)?;
            return Ok(true);
        }
        new.text = is_text(&first[..CHUNK]);
        let at = self.sink.pos;
        let seekable = self.sink.file.is_some();
        let again = matches!(i, Content::File(..));
        new.large = hint >= NEARLY_LARGE || !again;
        loop {
            new.flags = self.level(new.method) | if seekable { 0 } else { STREAMED };
            let head = new.header();
            self.sink.put(run, &head)?;
            let mut p = Packer::new(new.method, self.a.level);
            let mut crc = flate2::Crc::new();
            (new.size, new.packed) = (0, 0);
            let mut piece = std::mem::take(&mut first);
            let mut redo = None;
            loop {
                run.alive()?;
                crc.update(&piece);
                new.size += piece.len() as u64;
                let v = match p.pack(&piece) {
                    Ok(v) => v,
                    Err(e) => return broken(run, e),
                };
                new.packed += v.len() as u64;
                self.sink.put(run, &v)?;
                if !new.large && new.size.max(new.packed) > MOST {
                    redo = Some((new.method, true));
                    break;
                }
                piece.resize(2 * CHUNK, 0);
                match i.read(&mut piece) {
                    Ok(0) => break,
                    Ok(n) => piece.truncate(n),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => piece.clear(),
                    Err(e) => return broken(run, e),
                }
            }
            if redo.is_none() {
                let v = match p.finish() {
                    Ok(v) => v,
                    Err(e) => return broken(run, e),
                };
                new.packed += v.len() as u64;
                self.sink.put(run, &v)?;
                new.crc = crc.sum();
                if new.method != Method::Stored && new.packed >= new.size && seekable && again {
                    redo = Some((Method::Stored, new.large));
                }
            }
            let Some((method, large)) = redo else {
                break;
            };
            if !seekable {
                let t = format!("{} grew too much while it was read", shown_name(&f.name));
                return Err(fatal(run, NOT_READ, t));
            }
            (new.method, new.large) = (method, large);
            self.sink.back(run, at)?;
            if let Err(e) = i.rewind() {
                return broken(run, e);
            }
            first.clear();
        }
        if seekable {
            self.sink.patch(run, at, &new.header())?;
        } else {
            self.sink.put(run, &new.descriptor())?;
        }
        Ok(true)
    }

    /// Writes the index.
    fn finish(&mut self, run: &mut Run<'_>, comment: &[u8]) -> Result<(), Halt> {
        let start = self.sink.pos;
        let index = std::mem::take(&mut self.index);
        for b in index.chunks(1 << 20) {
            run.alive()?;
            self.sink.put(run, b)?;
        }
        let e = end(self.entries, start, index.len() as u64, comment);
        self.sink.put(run, &e)?;
        self.sink.flush(run)?;
        if self.a.verbose && !self.a.quiet {
            let t = format!(
                "total bytes={}, compressed={} -> {}% savings\n",
                self.size,
                self.packed,
                percent(self.size, self.packed)
            );
            run.print(t.as_bytes())?;
        }
        Ok(())
    }

    /// The new archive takes the place of the old one.
    fn replace(&mut self, run: &mut Run<'_>) -> Result<(), Halt> {
        let (Some(mut fresh), Some(w)) = (self.fresh.take(), self.sink.file.take()) else {
            return Ok(());
        };
        if let Some(m) = &self.replaces {
            // who may not give it away keeps it
            let _ = w.set_owner(m.uid, m.gid);
            if let Some(mode) = m.mode
                && let Err(e) = w.set_mode(mode & 0o777)
                && !cfg!(windows)
            {
                return Err(no_write(run, &e));
            }
        }
        // the files go after this, or the old archive does
        let sync = self.a.remove || self.replaces.is_some();
        let r = if sync { w.sync() } else { Ok(()) };
        r.and_then(|()| w.close()).map_err(|e| no_write(run, &e))?;
        if self.a.test {
            self.test(run, &fresh.path)?;
        }
        run.alive()?;
        fresh
            .fs
            .rename(&fresh.path, &fresh.target)
            .map_err(|e| no_write(run, &e))?;
        fresh.gone = true;
        Ok(())
    }

    /// `-T`: reads all of it back.
    fn test(&mut self, run: &mut Run<'_>, p: &Path) -> Result<(), Halt> {
        let wrong = |run: &mut Run<'_>, t: String| {
            fatal(
                run,
                BAD_TEST,
                format!("test of the new archive failed: {t}"),
            )
        };
        let mut f = match run.open(p) {
            Ok((f, _)) => f,
            Err(e) => return Err(wrong(run, error_text(&e))),
        };
        let x = match Index::read(&mut f) {
            Ok(x) => x,
            Err(b) => return Err(wrong(run, bad(b).1)),
        };
        for e in x.iter() {
            let name = shown_name(&e.path());
            let h = match x.header(&mut f, &e) {
                Ok(h) => h,
                Err(t) => return Err(wrong(run, format!("{name}: {t}"))),
            };
            let Some(m) = Method::of(e.method).filter(|_| e.flags & ENCRYPTED == 0) else {
                let t = format!("{name}: of this member only the header was tested");
                warn(run, t);
                continue;
            };
            let r = match unpacker(m, &mut f, h.data, e.packed, e.size) {
                Ok(r) => pour(r, e.size, e.crc, &mut self.buf, |_| run.alive())?,
                Err(e) => Err(super::data::Fault::Data(e)),
            };
            if let Err(t) = r {
                return Err(wrong(run, format!("{name}: {}", fault(&t))));
            }
        }
        if !self.a.quiet {
            let t = format!("test of {} OK\n", self.told);
            run.print(t.as_bytes())?;
        }
        Ok(())
    }
}

/// What a member is read from.
enum Content {
    File(ReadHandle),
    Stage(super::work::Stage),
}

impl Content {
    fn rewind(&mut self) -> io::Result<()> {
        match self {
            Content::File(f) => f.seek(SeekFrom::Start(0)).map(drop),
            Content::Stage(_) => Err(io::ErrorKind::NotSeekable.into()),
        }
    }
}

impl Read for Content {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Content::File(f) => f.read(b),
            Content::Stage(s) => s.read(b),
        }
    }
}

/// `-d`.
fn delete(
    run: &mut Run<'_>,
    a: &ZipArgs,
    file: &OsStr,
    o: &mut Before,
    names: &[OsString],
) -> Result<(), Halt> {
    let rule = crate::names::Rule {
        wildcards: a.wildcards,
        anchored: true,
        ignore_case: false,
        match_slash: true,
        below: false,
    };
    let given: Vec<Pattern> = names
        .iter()
        .map(|n| Pattern {
            text: n.as_encoded_bytes().to_vec(),
            rule,
        })
        .collect();
    let include = a.include.as_ref().map(|f| patterns(run, f)).transpose()?;
    let exclude = patterns(run, &a.exclude)?;
    let mut used = vec![false; given.len()];
    let mut gone = HashSet::new();
    for (i, e) in o.index.iter().enumerate() {
        let path = e.path();
        let mut hit = false;
        for (p, u) in given.iter().zip(&mut used) {
            if p.matches(&path) {
                (*u, hit) = (true, true);
            }
        }
        let any = |v: &[Pattern]| v.iter().any(|p| p.matches(&path));
        if hit && include.as_deref().is_none_or(any) && !any(&exclude) {
            gone.insert(i);
        }
    }
    for (p, _) in given.iter().zip(&used).filter(|(_, u)| !**u) {
        warn(
            run,
            format_args!("name not matched: {}", shown_name(&p.text)),
        );
    }
    if gone.is_empty() {
        return Err(nothing(run, file));
    }
    let mut w = Work::new(run, a, file, Some(o))?;
    w.front(run, o)?;
    for i in 0..o.index.len() {
        let e = o.index.get(i);
        if gone.contains(&i) {
            if !a.quiet {
                let l = format!("deleting: {}\n", shown_name(&e.path()));
                run.print(l.as_bytes())?;
            }
        } else {
            w.copy(run, &mut o.file, &o.index, &e)?;
        }
    }
    if w.entries == 0 {
        warn(run, "zip file empty");
    }
    w.finish(run, &o.index.comment)?;
    w.replace(run)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packers_give_everything_back() {
        let data: Vec<u8> = (0..300_000_u32)
            .flat_map(|i| (i / 7).to_le_bytes())
            .collect();
        for (m, level) in [
            (Method::Deflate, 1),
            (Method::Deflate, 9),
            (Method::Bzip2, 9),
            (Method::Stored, 6),
        ] {
            let mut p = Packer::new(m, level);
            let mut v = Vec::new();
            for b in data.chunks(70_000) {
                v.extend(p.pack(b).unwrap());
            }
            v.extend(p.finish().unwrap());
            let n = v.len() as u64;
            let mut r = io::Cursor::new(v);
            let mut back = Vec::new();
            unpacker(m, &mut r, 0, n, data.len() as u64)
                .unwrap()
                .read_to_end(&mut back)
                .unwrap();
            assert!(back == data, "{m:?}");
        }
    }
}
