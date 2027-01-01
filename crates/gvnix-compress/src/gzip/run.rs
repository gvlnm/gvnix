//! The work of one invocation (`gzip.c`: `treat_stdin`, `treat_file`, `treat_dir`).

use super::args::{GZIP_HELP, GzipArgs, Show};
use super::codec::{DecodeOpts, Decoded, EncodeOpts, Encoded, End, Fail, Unpack, decode, encode};
use super::list::{PACKED, ratio};
use super::{PROG, Program, names};
use crate::frame::{Attributes, Partial, Source, StageReader, Stop, Target};
use gvnix_applet_api::Output;
use gvnix_applet_api::fs::{AuthFs, ReadHandle};
use gvnix_applet_api::prelude::*;
use std::io;

const NANOS: i64 = 1_000_000_000;

pub fn run(
    p: &Program,
    a: &GzipArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    for w in &a.warnings {
        io.err().line(format!("{PROG}: {w}").as_bytes());
    }
    if let Some(s) = a.show {
        let text = match s {
            Show::Help => GZIP_HELP.to_string(),
            Show::OwnHelp => p.help.to_string(),
            Show::Version => (p.version)(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(Status::OK);
    }
    if !a.to_stdout && a.operands.iter().any(|o| o != "-") {
        // an unfinished file is removed when the user stops the command
        ctx.catch_end_signals()?;
    }
    let mut r = Run {
        a,
        ctx,
        io,
        code: 0,
    };
    let none = [OsString::from("-")];
    let operands = if a.operands.is_empty() {
        &none[..]
    } else {
        &a.operands[..]
    };
    for o in operands {
        let next = if o == "-" {
            r.stdin()
        } else {
            r.operand(Path::new(o))
        };
        if let Err(end) = next {
            return Ok(match end {
                Halt::Exit => Status::code(r.code),
                Halt::Cancelled => match r.ctx.stop_signal() {
                    Some(s) => Status::code(128 + s as u8),
                    None => Status::cancelled(),
                },
            });
        }
    }
    Ok(Status::code(r.code))
}

/// The invocation ends, before the remaining files.
enum Halt {
    /// With the status so far.
    Exit,
    Cancelled,
}

struct Run<'a> {
    a: &'a GzipArgs,
    ctx: &'a RunCtx,
    io: &'a mut StageIo,
    code: u8,
}

/// An operand, opened.
enum Opened {
    File(Box<(ReadHandle, FileMeta)>),
    Dir,
    /// A device, a pipe, a socket: not replaced by a packed file.
    Special,
}

impl<'a> Run<'a> {
    // ---- messages ----

    fn record(&mut self, path: &Path, message: String, e: Option<&io::Error>) {
        let mut r = ErrRecord::new(PROG, message).path(path);
        if let Some(e) = e {
            r.errno = gvnix_sys::errno_name(e).map(str::to_string);
            r.code = e.raw_os_error().map(i64::from);
        }
        self.io.err_record(r);
    }

    /// `gzip: NAME: text`, after an empty line if `blank`; status 1.
    fn error(&mut self, blank: bool, path: &Path, text: &str) {
        self.code = 1;
        if blank {
            self.io.err().bytes(b"\n");
        }
        self.record(path, format!("{}: {text}", path.display()), None);
    }

    /// The same with the system's reason.
    fn failed(&mut self, blank: bool, path: &Path, e: &io::Error) {
        self.code = 1;
        if blank {
            self.io.err().bytes(b"\n");
        }
        self.record(
            path,
            // perror("") prints no name
            if path.as_os_str().is_empty() {
                error_text(e)
            } else {
                format!("{}: {}", path.display(), error_text(e))
            },
            Some(e),
        );
    }

    /// Status 2 unless something failed; no text with `-q`.
    fn warn(&mut self, blank: bool, path: &Path, text: String) {
        if self.code == 0 {
            self.code = 2;
        }
        if !self.a.quiet {
            if blank {
                self.io.err().bytes(b"\n");
            }
            self.record(path, text, None);
        }
    }

    fn say(&mut self, s: &str) {
        self.io.err().bytes(s.as_bytes());
    }

    // ---- the stage input ----

    fn stdin(&mut self) -> Result<(), Halt> {
        let a = self.a;
        let stdin = Path::new("stdin");
        let terminal = if a.decompress {
            a.stdin_tty
        } else {
            a.stdout_tty
        };
        if terminal && a.force == 0 && !a.list {
            self.code = 1;
            if !a.quiet {
                let (way, de) = if a.decompress {
                    ("read from", "de")
                } else {
                    ("written to", "")
                };
                self.record(
                    stdin,
                    format!(
                        "compressed data not {way} a terminal. Use -f to force \
                         {de}compression.\nFor help, type: {PROG} -h"
                    ),
                    None,
                );
            }
            return Err(Halt::Exit);
        }
        // Only a file has a time worth storing; a pipe's would make every output different.
        let mtime = self
            .io
            .input(0)
            .meta()
            .filter(|m| m.kind == FileKind::File)
            .and_then(|m| m.mtime);

        if !a.decompress {
            let (stamp, odd) = stamp(mtime.filter(|_| !a.no_time));
            if odd {
                self.warn_stamp(stdin);
            }
            let o = EncodeOpts {
                level: a.level,
                stamp,
                name: None,
            };
            let packed = {
                let (inp, out) = self.io.split(0);
                let mut r = StageReader(inp.chunks());
                let mut out = Stdout {
                    out,
                    ctx: self.ctx,
                    discard: false,
                };
                encode(&mut Source::new(&mut r), &mut out, &o)
            };
            return match packed {
                Ok(e) => {
                    if a.verbose > 0 {
                        self.say(&format!("{}\n", saved_by(&e)));
                    }
                    Ok(())
                }
                Err(f) => self.broken(stdin, stdin, f),
            };
        }

        let o = DecodeOpts {
            copy_plain: a.force > 0 && !a.list,
            ..self.decode_opts()
        };
        let (d, packed) = {
            let (inp, out) = self.io.split(0);
            let mut r = StageReader(inp.chunks());
            let mut src = Source::new(&mut r);
            let mut out = Stdout {
                out,
                ctx: self.ctx,
                discard: a.test,
            };
            (decode(&mut src, &mut out, &o), src.total)
        };
        self.remarks(stdin, &d);
        let whole = matches!(d.end, End::Clean);
        let refused = matches!(d.end, End::Failed(Fail::Refused { .. }));
        let (d, ok) = self.ended(stdin, stdin, d)?;
        if refused {
            return Err(Halt::Exit);
        }
        if a.list && ok {
            self.row(Path::new("-"), "stdout".into(), packed, mtime, &d);
        } else if a.test && a.verbose > 0 && whole {
            self.say(" OK\n");
        }
        Ok(())
    }

    fn decode_opts(&self) -> DecodeOpts {
        let a = self.a;
        DecodeOpts {
            force: a.force,
            // `zcat -f` is `cat` for a file that is not packed
            copy_plain: a.force > 0 && a.to_stdout && !a.list,
            want_name: !a.no_name && (!a.to_stdout || a.list),
            want_time: !a.no_time,
            verbose: a.verbose > 0,
        }
    }

    fn warn_stamp(&mut self, name: &Path) {
        self.warn(
            false,
            name,
            format!(
                "{}: warning: file timestamp out of range for gzip format",
                name.display()
            ),
        );
    }

    fn remarks(&mut self, name: &Path, d: &Decoded) {
        for m in &d.forced {
            self.refused(false, name, m);
        }
        for n in &d.extra {
            self.say(&format!(
                "{PROG}: {}: extra field of {n} bytes ignored\n",
                name.display()
            ));
        }
    }

    /// Reports how decoding ended. `true`: the data is good (something after it may be not).
    fn ended(&mut self, name: &Path, out: &Path, mut d: Decoded) -> Result<(Decoded, bool), Halt> {
        let text = |t: &str| format!("{}: decompression OK, trailing {t} ignored", name.display());
        match std::mem::replace(&mut d.end, End::Clean) {
            End::Clean => Ok((d, true)),
            End::Zeros => {
                if self.a.verbose > 0 {
                    self.warn(true, name, text("zero bytes"));
                }
                Ok((d, true))
            }
            End::Garbage => {
                self.warn(true, name, text("garbage"));
                Ok((d, true))
            }
            End::Failed(f) => {
                self.broken(name, out, f)?;
                Ok((d, false))
            }
        }
    }

    fn refused(&mut self, blank: bool, name: &Path, message: &str) {
        // gzip's own words have no colon before these two
        let sep = if message.starts_with("is ") || message.starts_with("has ") {
            ""
        } else {
            ":"
        };
        self.code = 1;
        if blank {
            self.io.err().bytes(b"\n");
        }
        self.record(name, format!("{}{sep} {message}", name.display()), None);
    }

    /// A failed file: reports it, and says whether the next one is tried.
    fn broken(&mut self, name: &Path, output: &Path, f: Fail) -> Result<(), Halt> {
        match f {
            Fail::Refused { blank, message } => {
                self.refused(blank, name, &message);
                Ok(())
            }
            Fail::Mismatch(list) => {
                for m in list {
                    self.error(true, name, m);
                }
                if self.a.test { Ok(()) } else { Err(Halt::Exit) }
            }
            Fail::Broken(m) => {
                self.error(true, name, &m);
                Err(Halt::Exit)
            }
            Fail::Read(e) => {
                self.failed(true, name, &e);
                Err(Halt::Exit)
            }
            Fail::Stop(Stop::Write(e)) => {
                self.failed(true, output, &e);
                Err(Halt::Exit)
            }
            Fail::Stop(Stop::Skip) => Ok(()),
            // the core says so, if it is to be said
            Fail::Stop(Stop::Closed) => Err(Halt::Exit),
            Fail::Stop(Stop::Cancelled) => Err(Halt::Cancelled),
        }
    }

    fn row(&mut self, archive: &Path, name: PathBuf, packed: u64, mtime: Option<i64>, d: &Decoded) {
        let shown = self.io.out().schema().clone();
        let mut row = self.io.out().row();
        let time = d.stamp.map(|s| i64::from(s) * NANOS).or(mtime);
        for (id, v) in [
            (PACKED::ARCHIVE, Value::from(archive.as_os_str())),
            (PACKED::NAME, Value::from(name.as_os_str())),
            (PACKED::PACKED_SIZE, Value::U64(packed)),
            (PACKED::SIZE, Value::U64(d.size)),
            (PACKED::RATIO, Value::F64(ratio(d.size, packed, 0))),
            (PACKED::MTIME, time.map_or(Value::Null, Value::Time)),
            (PACKED::METHOD, Value::from("deflate")),
            (PACKED::MEMBERS, Value::U64(d.members)),
            (PACKED::CRC, Value::from(format!("{:08x}", d.crc))),
            (PACKED::LAST_SIZE, Value::U64(d.last_size)),
            (PACKED::OVERHEAD, Value::U64(d.overhead)),
        ] {
            if shown.is_present(id) {
                row = row.set(id, v);
            }
        }
        row.emit();
    }

    // ---- files ----

    fn operand(&mut self, path: &Path) -> Result<(), Halt> {
        let fs = self.ctx.fs();
        // The directory is held open: whatever takes its name meanwhile, the source that is
        // read, the file that is made and the source that is removed are in the same one.
        let parent = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let dir = fs.enter_dir(parent, true).ok();
        let Some(tree) = self.file(path, dir.as_ref(), false)? else {
            return Ok(());
        };
        // -r: depth first; what is in a directory is listed before anything in it is made
        let mut open = vec![tree];
        while let Some(top) = open.last_mut() {
            let Some(name) = top.names.pop() else {
                open.pop();
                continue;
            };
            let path = top.path.join(&name);
            let dir = top.dir.clone();
            if let Some(t) = self.file(&path, Some(&dir), true)? {
                open.push(t);
            }
        }
        Ok(())
    }

    /// Opens `path` the way the options want it: a link is followed only with -c or -f.
    fn open(&self, path: &Path, dir: Option<&DirHandle>) -> io::Result<Opened> {
        let at = self.ctx.fs().at(dir, path);
        let follow = self.a.to_stdout || self.a.force > 0;
        let m = at.metadata(follow)?;
        match m.kind {
            FileKind::Dir => return Ok(Opened::Dir),
            FileKind::File | FileKind::Symlink => {}
            _ if self.a.to_stdout => {}
            _ => return Ok(Opened::Special),
        }
        let h = if follow {
            at.open_read()
        } else {
            at.open_read_nofollow()
        }?;
        let m = h.metadata()?;
        Ok(match m.kind {
            FileKind::Dir => Opened::Dir,
            FileKind::File => Opened::File(Box::new((h, m))),
            _ if self.a.to_stdout => Opened::File(Box::new((h, m))),
            _ => Opened::Special,
        })
    }

    /// The source for `path`: when unpacking, also `path` with a suffix.
    fn find(&mut self, path: &Path, dir: Option<&DirHandle>) -> Option<(PathBuf, Opened)> {
        let missing = match self.open(path, dir) {
            Ok(o) => return Some((path.to_path_buf(), o)),
            Err(e) => e,
        };
        let own = self.a.suffix.as_os_str();
        let has = names::suffix_at(path.as_os_str().as_encoded_bytes(), own.as_encoded_bytes());
        if !self.a.decompress || missing.kind() != io::ErrorKind::NotFound || has.is_some() {
            self.failed(false, path, &missing);
            return None;
        }
        let others = [".gz", ".z", "-z", ".Z"].map(OsStr::new);
        for s in std::iter::once(own).chain(others.into_iter().filter(|s| *s != own)) {
            let p = names::packed(path, s);
            match self.open(&p, dir) {
                Ok(o) => return Some((p, o)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    self.failed(false, &p, &e);
                    return None;
                }
            }
        }
        self.failed(false, &names::packed(path, own), &missing);
        None
    }

    /// Why this file is not replaced (`treat_file`).
    fn protected(&self, m: &FileMeta) -> Option<String> {
        let mode = m.mode.unwrap_or(0);
        if mode & 0o4000 != 0 {
            return Some("is set-user-ID on execution - ignored".into());
        }
        if mode & 0o2000 != 0 {
            return Some("is set-group-ID on execution - ignored".into());
        }
        if self.a.force > 0 {
            return None;
        }
        if mode & 0o1000 != 0 {
            return Some("has the sticky bit set - file ignored".into());
        }
        match m.nlink {
            Some(n) if n >= 2 => Some(format!(
                "has {} other link{} -- file ignored",
                n - 1,
                if n == 2 { "" } else { "s" }
            )),
            _ => None,
        }
    }

    /// The name of the output, `None` if this file is passed over.
    fn output_name(&mut self, name: &Path) -> Option<PathBuf> {
        let a = self.a;
        if a.to_stdout && !a.test {
            return Some("stdout".into());
        }
        let bytes = name.as_os_str().as_encoded_bytes();
        let suffix = names::suffix_at(bytes, a.suffix.as_encoded_bytes());
        let tell = a.verbose > 0 || (!a.recursive && !a.quiet);
        if a.decompress {
            let out = names::unpacked(name, &a.suffix);
            if out.is_none() {
                if a.test && !a.recursive {
                    return Some(name.to_path_buf());
                }
                if tell {
                    self.warn(
                        false,
                        name,
                        format!("{}: unknown suffix -- ignored", name.display()),
                    );
                }
            }
            return out;
        }
        if let Some(at) = suffix
            && a.force == 0
        {
            if tell {
                // not an error: packing a directory twice is normal
                let s = String::from_utf8_lossy(&bytes[at..]);
                self.say(&format!(
                    "{PROG}: {} already has {s} suffix -- unchanged\n",
                    name.display()
                ));
            }
            return None;
        }
        Some(names::packed(name, &a.suffix))
    }

    /// One file. A directory comes back, opened, if it is to be entered. `inside`: -r led here.
    fn file(
        &mut self,
        path: &Path,
        dir: Option<&DirHandle>,
        inside: bool,
    ) -> Result<Option<Tree>, Halt> {
        if self.ctx.cancelled() {
            return Err(Halt::Cancelled);
        }
        let a = self.a;
        let Some((name, opened)) = self.find(path, dir) else {
            return Ok(None);
        };
        let (mut h, meta) = match opened {
            Opened::File(f) => *f,
            Opened::Dir if a.recursive => return Ok(self.enter(&name, dir, inside)),
            Opened::Dir => {
                let t = format!("{} is a directory -- ignored", name.display());
                self.warn(false, &name, t);
                return Ok(None);
            }
            Opened::Special => {
                let t = format!(
                    "{} is not a directory or a regular file - ignored",
                    name.display()
                );
                self.warn(false, &name, t);
                return Ok(None);
            }
        };
        if !a.to_stdout
            && let Some(why) = self.protected(&meta)
        {
            self.warn(false, &name, format!("{} {why}", name.display()));
            return Ok(None);
        }
        let Some(out) = self.output_name(&name) else {
            return Ok(None);
        };
        let mtime = meta.mtime.filter(|_| meta.kind == FileKind::File);
        let mut src = Source::new(&mut h);
        if a.decompress {
            self.unpack(&name, out, dir, &mut src, &meta, mtime)?;
        } else {
            self.pack(&name, out, dir, &mut src, &meta, mtime)?;
        }
        Ok(None)
    }

    fn enter(&mut self, path: &Path, dir: Option<&DirHandle>, inside: bool) -> Option<Tree> {
        let fs = self.ctx.fs();
        // Inside a tree a link to a directory is never entered, -f or not: it may lead out of
        // the tree, or around in a circle. An operand may be one.
        let d = if inside {
            fs.at(dir, path).open_dir()
        } else {
            fs.open_dir(path, self.a.to_stdout || self.a.force > 0)
        };
        let d = match d {
            Ok(d) => d,
            Err(e) => {
                self.failed(false, path, &e);
                return None;
            }
        };
        let (entries, e) = d.entries();
        if let Some(e) = e {
            self.failed(false, path, &e);
        }
        let mut names: Vec<OsString> = entries.into_iter().map(|e| e.name).collect();
        names.sort_unstable_by(|a, b| b.cmp(a));
        Some(Tree {
            path: path.to_path_buf(),
            dir: Arc::new(d),
            names,
        })
    }

    fn pack(
        &mut self,
        name: &Path,
        out: PathBuf,
        dir: Option<&DirHandle>,
        src: &mut Source,
        meta: &FileMeta,
        mtime: Option<i64>,
    ) -> Result<(), Halt> {
        let a = self.a;
        let (stamp, odd) = stamp(mtime.filter(|_| !a.no_time));
        let base = name.file_name().map(|n| n.as_encoded_bytes().to_vec());
        let o = EncodeOpts {
            level: a.level,
            stamp,
            name: base.as_deref().filter(|_| !a.no_name),
        };
        let mut partial = None;
        if !a.to_stdout {
            match self.create(&out, name, dir)? {
                Some(p) => partial = Some(p),
                None => return Ok(()),
            }
        }
        if a.verbose > 0 {
            self.say(&format!("{}:\t", name.display()));
        }
        if odd {
            self.warn_stamp(name);
        }
        let r = match &mut partial {
            Some(p) => encode(src, &mut ToFile { p, ctx: self.ctx }, &o),
            None => {
                let mut t = Stdout {
                    out: self.io.out(),
                    ctx: self.ctx,
                    discard: false,
                };
                encode(src, &mut t, &o)
            }
        };
        let e = match r {
            Ok(e) => e,
            Err(f) => {
                drop(partial);
                return self.broken(name, &out, f);
            }
        };
        if meta.kind == FileKind::File && e.size != meta.size {
            self.say(&format!(
                "{PROG}: {}: file size changed while zipping\n",
                name.display()
            ));
        }
        if let Some(p) = partial {
            self.keep(p, name, dir, meta, &Attributes::of(meta))?;
        }
        if a.verbose > 0 {
            let t = format!("{} -- {} {}\n", saved_by(&e), self.made(), out.display());
            self.say(&t);
        }
        Ok(())
    }

    fn made(&self) -> &'static str {
        if self.a.keep {
            "created"
        } else {
            "replaced with"
        }
    }

    fn unpack(
        &mut self,
        name: &Path,
        out: PathBuf,
        dir: Option<&DirHandle>,
        src: &mut Source,
        meta: &FileMeta,
        mtime: Option<i64>,
    ) -> Result<(), Halt> {
        let a = self.a;
        let o = self.decode_opts();
        let mut t = Unpacker {
            name,
            out,
            dir,
            partial: None,
            halt: None,
            run: self,
        };
        let d = decode(src, &mut t, &o);
        let Unpacker {
            mut out,
            mut partial,
            halt,
            ..
        } = t;
        if let Some(h) = halt {
            return Err(h);
        }
        let packed = src.total;
        self.remarks(name, &d);
        let (d, good) = match d.end {
            // the unfinished file goes before the message comes
            End::Failed(_) => {
                drop(partial);
                let (d, good) = self.ended(name, &out, d)?;
                partial = None;
                (d, good)
            }
            _ => self.ended(name, &out, d)?,
        };
        if !good {
            return Ok(());
        }
        if a.list {
            if let Some(n) = d.name.as_deref().and_then(|n| names::stored(&out, n)) {
                out = n;
            }
            self.row(name, out, packed, mtime, &d);
            return Ok(());
        }
        if let Some(p) = partial {
            let mut at = Attributes::of(meta);
            let stored = d.stamp.map(|s| i64::from(s) * NANOS);
            let restoring = stored.is_some() && stored != at.mtime;
            if restoring {
                at.mtime = stored;
            }
            self.keep(p, name, dir, meta, &at)?;
            if restoring && a.verbose > 1 {
                self.say(&format!("{}: timestamp restored\n", out.display()));
            }
        }
        if a.verbose > 0 {
            let t = if a.test {
                " OK\n".to_string()
            } else {
                let saved = ratio(d.last_size, packed, d.overhead);
                format!("{saved:>5.1}% -- {} {}\n", self.made(), out.display())
            };
            self.say(&t);
        }
        Ok(())
    }

    /// Creates the output, after the question when there is a file of that name. `dir` is the
    /// directory of `name`, the source.
    fn create<'d>(
        &mut self,
        out: &Path,
        name: &Path,
        dir: Option<&'d DirHandle>,
    ) -> Result<Option<Partial<'d>>, Halt>
    where
        'a: 'd,
    {
        let fs: &'a AuthFs = self.ctx.fs();
        // a suffix with a slash in it (`-S /x`) names a file somewhere else
        let dir = dir.filter(|_| out.parent() == name.parent());
        loop {
            let e = match Partial::create(fs, dir, out) {
                Ok(p) => return Ok(Some(p)),
                Err(e) => e,
            };
            if e.kind() != io::ErrorKind::AlreadyExists {
                self.failed(false, out, &e);
                return Ok(None);
            }
            if self.a.force == 0 && !self.overwrite(out) {
                return Ok(None);
            }
            if let Err(e) = fs.at(dir, out).remove_file() {
                self.failed(false, out, &e);
                return Ok(None);
            }
            if self.ctx.cancelled() {
                return Err(Halt::Cancelled);
            }
        }
    }

    /// Asks whether `out` is to be replaced. Without a terminal the answer is no.
    fn overwrite(&mut self, out: &Path) -> bool {
        let exists = format!("{} already exists;", out.display());
        if self.a.stdin_tty {
            self.say(&format!(
                "{PROG}: {exists} do you wish to overwrite (y or n)? "
            ));
            let _ = self.io.err().flush();
            let yes = {
                let mut lines = self.io.input(0).lines(b'\n');
                matches!(lines.next_line(), Some(Ok([b'y' | b'Y', ..])))
            };
            if yes {
                return true;
            }
            self.say("\tnot overwritten\n");
        }
        if self.code == 0 {
            self.code = 2;
        }
        if !self.a.stdin_tty {
            self.record(out, format!("{exists}\tnot overwritten"), None);
        }
        false
    }

    /// The output is complete: gives it its attributes, closes it, and only then removes the
    /// source.
    fn keep(
        &mut self,
        p: Partial<'_>,
        name: &Path,
        dir: Option<&DirHandle>,
        meta: &FileMeta,
        at: &Attributes,
    ) -> Result<(), Halt> {
        let out = p.path().to_path_buf();
        for e in p.take_over(at) {
            let t = format!("{}: {}", out.display(), error_text(&e));
            self.warn(false, &out, t);
        }
        if let Err(e) = p.finish(self.a.synchronous) {
            self.failed(true, &out, &e);
            return Err(Halt::Exit);
        }
        if self.a.keep {
            return Ok(());
        }
        let src = self.ctx.fs().at(dir, name);
        // Another file may have got the name since, the output itself included (-fN).
        let same = src.metadata(true).map(|m| m.identity() == meta.identity());
        let r = match same {
            Ok(true) => src.remove_file(),
            Ok(false) => {
                let t = format!("{}: replaced meanwhile -- not removed", name.display());
                self.warn(false, name, t);
                return Ok(());
            }
            Err(e) => Err(e),
        };
        if let Err(e) = r {
            let t = format!("{}: {}", name.display(), error_text(&e));
            self.warn(false, name, t);
        }
        Ok(())
    }
}

/// A directory being worked through.
struct Tree {
    path: PathBuf,
    dir: Arc<DirHandle>,
    /// What is left, last name first.
    names: Vec<OsString>,
}

/// The header's seconds for a time in nanoseconds. `true`: the format cannot hold it.
fn stamp(mtime: Option<i64>) -> (u32, bool) {
    match mtime.map(|t| t.div_euclid(NANOS)) {
        None => (0, false),
        Some(s) => match u32::try_from(s) {
            Ok(s) if s > 0 => (s, false),
            _ => (0, true),
        },
    }
}

fn saved_by(e: &Encoded) -> String {
    format!("{:>5.1}%", ratio(e.size, e.packed, e.overhead))
}

/// The stage's output.
struct Stdout<'s> {
    out: &'s mut Output,
    ctx: &'s RunCtx,
    /// `-t`, `-l`.
    discard: bool,
}

impl Target for Stdout<'_> {
    fn put(&mut self, b: &[u8]) -> Result<(), Stop> {
        if self.ctx.cancelled() {
            return Err(Stop::Cancelled);
        }
        if !self.discard && !b.is_empty() && self.out.bytes(b) == Flow::Stop {
            return Err(Stop::Closed);
        }
        Ok(())
    }
}

impl Unpack for Stdout<'_> {
    fn begin(&mut self, _: &Decoded) -> Result<(), Stop> {
        Ok(())
    }
}

/// A new file.
struct ToFile<'s, 'f> {
    p: &'s mut Partial<'f>,
    ctx: &'s RunCtx,
}

impl Target for ToFile<'_, '_> {
    fn put(&mut self, b: &[u8]) -> Result<(), Stop> {
        if self.ctx.cancelled() {
            return Err(Stop::Cancelled);
        }
        self.p.write(b).map_err(Stop::Write)
    }
}

/// Where a file is unpacked to. Its name may be in the header, so the file is made then.
struct Unpacker<'s, 'a, 'd> {
    run: &'s mut Run<'a>,
    name: &'s Path,
    out: PathBuf,
    dir: Option<&'d DirHandle>,
    partial: Option<Partial<'d>>,
    halt: Option<Halt>,
}

impl<'a: 'd, 'd> Unpack for Unpacker<'_, 'a, 'd> {
    fn begin(&mut self, d: &Decoded) -> Result<(), Stop> {
        let a = self.run.a;
        if !a.to_stdout {
            if let Some(n) = &d.name {
                match names::stored(&self.out, n) {
                    Some(p) => self.out = p,
                    None => {
                        self.run
                            .error(false, self.name, "the stored name is not a file name");
                        return Err(Stop::Skip);
                    }
                }
            }
            match self.run.create(&self.out, self.name, self.dir) {
                Ok(Some(p)) => self.partial = Some(p),
                Ok(None) => return Err(Stop::Skip),
                Err(h) => {
                    self.halt = Some(h);
                    return Err(Stop::Cancelled);
                }
            }
        }
        if a.verbose > 0 && !a.list {
            self.run.say(&format!("{}:\t", self.name.display()));
        }
        Ok(())
    }
}

impl Target for Unpacker<'_, '_, '_> {
    fn put(&mut self, b: &[u8]) -> Result<(), Stop> {
        match &mut self.partial {
            Some(p) => ToFile {
                p,
                ctx: self.run.ctx,
            }
            .put(b),
            None => Stdout {
                out: self.run.io.out(),
                ctx: self.run.ctx,
                discard: self.run.a.test,
            }
            .put(b),
        }
    }
}
