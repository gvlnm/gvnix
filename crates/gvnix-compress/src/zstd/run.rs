//! The work of one invocation (`fileio.c`).

use super::args::{ERRORS, Mode, Out, RESULTS, Show, ZstdArgs, help, usage};
use super::codec::{Decoder, Settings, encode};
use super::header::{Info, info};
use super::{Fail, Program, Sizes, Unpack, human, packed, unpacked};
use crate::frame::{Attributes, Partial, Source, Stop};
use crate::packed::{PACKED, saved};
use crate::work::{Halt, NotMade, Opened, Tree, Work, settle, walk};
use gvnix_applet_api::fs::ReadHandle;
use gvnix_applet_api::prelude::*;
use std::io;

const STDIN: &str = "/*stdin*\\";
const STDOUT: &str = "/*stdout*\\";
/// What `--exclude-compressed` leaves alone.
const PACKED_ALREADY: [&str; 9] = [
    ".zst", ".tzst", ".gz", ".tgz", ".lzma", ".xz", ".txz", ".lz4", ".tlz4",
];

pub fn run(
    p: &Program,
    a: &ZstdArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    if let Some(s) = a.show {
        let text = match s {
            Show::Short => usage(p.name),
            Show::Help => help(p.name),
            Show::Version => (p.version)(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(Status::OK);
    }
    for w in &a.warnings {
        io.err().line(w.as_bytes());
    }
    if matches!(a.mode, Mode::Pack | Mode::Unpack) && a.out != Out::Stdout {
        // an unfinished file is removed when the user stops the command
        ctx.catch_end_signals()?;
    }
    let settings = Settings {
        level: a.level,
        workers: match a.workers {
            0 => ctx.workers() as u32,
            n => n,
        }
        // one thread is the one that reads and writes
        .min(200)
        .saturating_sub(u32::from(a.workers == 1)),
        job: a.job,
        long: a.long,
        check: a.check,
        content_size: a.content_size,
        size: None,
    };
    let mut r = Run {
        a,
        settings,
        w: Work {
            // the name of most of its messages, whatever name was typed
            prog: "zstd",
            ctx,
            io,
            code: 0,
        },
        single: false,
        done: 0,
        total: Sizes::default(),
    };
    let end = r.all();
    Ok(r.w.status(end))
}

struct Run<'a> {
    a: &'a ZstdArgs,
    settings: Settings,
    w: Work<'a>,
    /// There is one file: its result is told, and no sum.
    single: bool,
    done: u64,
    total: Sizes,
}

/// What is done with one source.
enum To<'t, 'f> {
    /// A new file, next to it or the one of `-o`.
    File(PathBuf),
    /// The stage's output, or nowhere.
    Stage,
    /// The output all of them go to.
    Shared(&'t mut Partial<'f>),
}

impl<'a> Run<'a> {
    // ---- messages ----

    /// An error: the line starts with the program's name.
    fn error(&mut self, path: &Path, text: String, e: Option<&io::Error>) {
        self.w.code = self.w.code.max(1);
        if self.a.verbosity >= ERRORS {
            self.w.record(path, text, e);
        }
    }

    /// An error without the name in front.
    fn bare(&mut self, text: &str) {
        self.w.code = self.w.code.max(1);
        if self.a.verbosity >= ERRORS {
            self.w.say(&format!("{text}\n"));
        }
    }

    /// `end`: the original has a space at the end of this line for an operand.
    fn link(&mut self, name: &Path, end: &str) {
        if self.a.links {
            let t = format!("Warning : {} is a symbolic link, ignoring", name.display());
            self.w.say(&format!("{t}{end}\n"));
        }
    }

    // ---- all operands ----

    fn all(&mut self) -> Result<(), Halt> {
        let a = self.a;
        let mut names: Vec<&OsString> = a.operands.iter().collect();
        if a.mode == Mode::List && (names.is_empty() || names.iter().any(|n| *n == "-")) {
            let t = "--list does not support reading from standard input ";
            self.error(Path::new(""), t.into(), None);
            if names.is_empty() {
                self.bare("No files given ");
            }
            return Ok(());
        }
        if !a.follow {
            let fs = self.w.ctx.fs();
            let mut skipped = Vec::new();
            names.retain(|n| {
                let link = **n != "-"
                    && fs
                        .metadata(Path::new(n), false)
                        .is_ok_and(|m| m.kind == FileKind::Symlink);
                if link {
                    skipped.push(*n);
                }
                !link
            });
            for n in skipped {
                self.link(Path::new(n), " ");
            }
            if names.is_empty() {
                self.w.code = 1;
                return Ok(());
            }
        }
        let stdin = names.iter().any(|n| *n == "-");
        if stdin && !a.follow {
            let what = match a.out {
                _ if a.stdin_tty => "stdin is a console, aborting",
                Out::Stdout if a.stdout_tty && a.mode == Mode::Pack => {
                    "stdout is a console, aborting"
                }
                _ => "",
            };
            if !what.is_empty() {
                self.bare(what);
                return Ok(());
            }
        }
        self.single = names.len() == 1
            && !(a.recursive
                && self
                    .w
                    .ctx
                    .fs()
                    .metadata(Path::new(names[0]), true)
                    .is_ok_and(|m| m.kind == FileKind::Dir));
        match &a.out {
            Out::File(f) if matches!(a.mode, Mode::Pack | Mode::Unpack) && !self.single => {
                let out = Path::new(f);
                if !self.warn_about_one(out, stdin) {
                    return Ok(());
                }
                let Some(mut p) = self.create(out, out, None, false, stdin)? else {
                    if a.mode == Mode::Unpack {
                        let t = format!("error 19 : cannot open {} ", out.display());
                        self.error(out, t, None);
                        self.w.code = 19;
                    }
                    return Ok(());
                };
                for n in names {
                    self.operand(Path::new(n), Some(&mut p), stdin)?;
                }
                if let Err(e) = p.finish(false) {
                    self.cannot(out, &e);
                }
            }
            _ => {
                for n in names {
                    self.operand(Path::new(n), None, stdin)?;
                }
            }
        }
        self.sum();
        Ok(())
    }

    /// `FIO_multiFilesConcatWarning`; `false`: not to be done.
    fn warn_about_one(&mut self, out: &Path, stdin: bool) -> bool {
        let a = self.a;
        if a.verbosity >= RESULTS {
            self.w.say(&format!(
                "zstd: WARNING: all input files will be processed and concatenated into a single \
                 output file: {} \nThe concatenated output CANNOT regenerate original file names \
                 nor directory structure. \n",
                out.display()
            ));
            if a.remove {
                self.w
                    .say("Since it's a destructive operation, input files will not be removed. \n");
            }
        }
        if a.force {
            return true;
        }
        if a.verbosity <= ERRORS {
            self.bare(
                "Concatenating multiple processed inputs into a single output loses file \
                 metadata. ",
            );
            self.bare("Aborting. ");
            return false;
        }
        let ok = confirm(&mut self.w, "Proceed? (y/n): ", "Aborting...", stdin);
        if !ok {
            self.w.code = 1;
        }
        ok
    }

    /// The line after several files.
    fn sum(&mut self) {
        let a = self.a;
        if self.single || self.done == 0 || a.verbosity < RESULTS || a.mode == Mode::List {
            return;
        }
        let n = self.done;
        let Sizes { packed, size, .. } = self.total;
        let t = if a.mode == Mode::Pack {
            let all = a.verbosity > 3;
            let ((i, iu), (o, ou)) = (human(size, all), human(packed, all));
            let percent = match size {
                0 => String::new(),
                _ => format!("{:.2}% ", packed as f64 / size as f64 * 100.0),
            };
            format!("{n:>3} files compressed : {percent}({i:>6}{iu:>4} => {o:>6}{ou:>4})\n")
        } else {
            format!("{n} files decompressed : {size:>6} bytes total \n")
        };
        self.w.say(&t);
    }

    // ---- outputs ----

    /// Opens the output `out` of the source `name`; `private`: nobody else reads it before it
    /// is finished. `None`: there is none, and it was said why.
    fn create<'d>(
        &mut self,
        out: &Path,
        name: &Path,
        dir: Option<&'d DirHandle>,
        private: bool,
        stdin: bool,
    ) -> Result<Option<Partial<'d>>, Halt>
    where
        'a: 'd,
    {
        let a = self.a;
        let to = out.display();
        let fs = self.w.ctx.fs();
        let beside = dir.filter(|_| out.parent() == name.parent());
        // a device or a pipe is written to as it is
        let kind = fs.at(beside, out).metadata(true).ok().map(|m| m.kind);
        if kind.is_some_and(|k| !matches!(k, FileKind::File | FileKind::Dir)) {
            return match Partial::existing(fs, beside, out) {
                Ok(p) => Ok(Some(p)),
                Err(e) => {
                    self.cannot(out, &e);
                    Ok(None)
                }
            };
        }
        if kind == Some(FileKind::Dir) {
            self.error(out, format!("{to}: Is a directory"), None);
            return Ok(None);
        }
        let replace = |w: &mut Work<'a>| {
            if a.force {
                return true;
            }
            if a.verbosity <= ERRORS {
                let t = format!("{to} already exists; not overwritten  ");
                if a.verbosity == ERRORS {
                    w.record(out, t, None);
                }
                return false;
            }
            w.say(&format!("zstd: {to} already exists; "));
            confirm(w, "overwrite (y/n) ? ", "Not overwritten  \n", stdin)
        };
        match self.w.create(out, name, dir, private, replace) {
            Ok(Some(p)) => Ok(Some(p)),
            Ok(None) => {
                self.w.code = self.w.code.max(1);
                Ok(None)
            }
            Err(NotMade::Create(e) | NotMade::Remove(e)) => {
                self.cannot(out, &e);
                Ok(None)
            }
            Err(NotMade::Cancelled) => Err(Halt::Cancelled),
        }
    }

    fn cannot(&mut self, path: &Path, e: &io::Error) {
        let t = format!("{}: {}", path.display(), error_text(e));
        self.error(path, t, Some(e));
    }

    // ---- one source ----

    fn operand(
        &mut self,
        name: &Path,
        mut shared: Option<&mut Partial<'_>>,
        stdin: bool,
    ) -> Result<(), Halt> {
        if name.as_os_str() == "-" {
            return self.stdin(shared);
        }
        let parent = self.w.parent(name);
        let dir = parent.as_ref();
        if let Some(t) = self.file(name, dir, false, shared.as_deref_mut(), stdin)? {
            walk(t, |n, d| {
                self.file(n, Some(d), true, shared.as_deref_mut(), stdin)
            })?;
        }
        Ok(())
    }

    fn stdin(&mut self, shared: Option<&mut Partial<'_>>) -> Result<(), Halt> {
        let a = self.a;
        let name = Path::new(STDIN);
        // both ends of the stage at once
        if shared.is_none() && (a.mode == Mode::Test || !matches!(a.out, Out::File(_))) {
            let s = self.settings;
            let how = self.how(&To::Stage);
            let ctx = self.w.ctx;
            let r = self
                .w
                .pipe(a.mode == Mode::Test, |i, t| match a.mode {
                    Mode::Pack => encode(i, t, &s, &|| ctx.cancelled()),
                    _ => {
                        let (sizes, r) = Decoder::start(i, &how)?.run(i, t);
                        r.map(|()| sizes)
                    }
                })
                .0;
            self.ended(name, STDOUT, r)?;
            return Ok(());
        }
        if let Some(p) = shared {
            self.stdin_to(p, STDOUT)?;
            return Ok(());
        }
        let Out::File(f) = &a.out else {
            return Ok(());
        };
        let out = Path::new(f);
        let Some(mut p) = self.create(out, name, None, false, true)? else {
            return Ok(());
        };
        if self.stdin_to(&mut p, &out.display().to_string())?
            && let Err(e) = p.finish(false)
        {
            self.cannot(out, &e);
        }
        Ok(())
    }

    /// Standard input, into a file; `true`: that went well.
    fn stdin_to(&mut self, p: &mut Partial<'_>, out: &str) -> Result<bool, Halt> {
        let pack = self.a.mode == Mode::Pack;
        let (s, ctx) = (self.settings, self.w.ctx);
        let how = self.how(&To::Shared(p));
        let r = self.w.feed(p, |i, t| {
            if pack {
                return encode(i, t, &s, &|| ctx.cancelled());
            }
            let (sizes, r) = Decoder::start(i, &how)?.run(i, t);
            r.map(|()| sizes)
        });
        self.ended(Path::new(STDIN), out, r)
    }

    fn how(&self, to: &To<'_, '_>) -> Unpack {
        let a = self.a;
        let stdout = matches!(to, To::Stage) && a.mode == Mode::Unpack;
        Unpack {
            limit: a.memory,
            copy: a.pass.unwrap_or(a.force && stdout),
        }
    }

    /// Works on one file; gives back a directory that is to be entered.
    fn file(
        &mut self,
        name: &Path,
        dir: Option<&DirHandle>,
        inside: bool,
        shared: Option<&mut Partial<'_>>,
        stdin: bool,
    ) -> Result<Option<Tree>, Halt> {
        if self.w.ctx.cancelled() {
            return Err(Halt::Cancelled);
        }
        let a = self.a;
        let shown = name.display();
        let fs = self.w.ctx.fs();
        // A link is followed when it is one now: a file that becomes one later is not.
        let link = fs
            .at(dir, name)
            .metadata(false)
            .is_ok_and(|m| m.kind == FileKind::Symlink);
        if link && !a.follow {
            self.link(name, if inside { "" } else { " " });
            return Ok(None);
        }
        // the name of the output comes first, whatever the source is
        if a.mode == Mode::Unpack
            && a.out == Out::Beside
            && shared.is_none()
            && unpacked(name).is_none()
            && !(a.recursive
                && fs
                    .at(dir, name)
                    .metadata(a.follow)
                    .is_ok_and(|m| m.kind == FileKind::Dir))
        {
            let t = format!(
                "{shown}: unknown suffix (.zst/.tzst expected). Can't derive the output file \
                 name. Specify it with -o dstFileName. Ignoring."
            );
            self.error(name, t, None);
            return Ok(None);
        }
        let list = a.mode == Mode::List;
        // pipes are read, other devices with -f
        let special = !list
            && (a.follow
                || fs
                    .at(dir, name)
                    .metadata(false)
                    .is_ok_and(|m| m.kind == FileKind::Fifo));
        let (mut h, meta) = match self.w.open(name, dir, link, special) {
            Ok(Opened::File(f)) => *f,
            Ok(Opened::Dir) if a.recursive => {
                return Ok(match self.w.tree(name, dir, inside, a.follow) {
                    Ok((t, e)) => {
                        if let Some(e) = e {
                            self.cannot(name, &e);
                        }
                        Some(t)
                    }
                    Err(e) => {
                        self.cannot(name, &e);
                        None
                    }
                });
            }
            Ok(Opened::Dir | Opened::Special) if list => {
                self.bare(&format!("Error : {shown} is not a file "));
                return Ok(None);
            }
            Ok(Opened::Dir) => {
                self.error(name, format!("{shown} is a directory -- ignored "), None);
                return Ok(None);
            }
            Ok(Opened::Special) => {
                let t = format!("{shown} is not a regular file -- ignored ");
                self.error(name, t, None);
                return Ok(None);
            }
            Err(e) if list && e.kind() == io::ErrorKind::NotFound => {
                self.bare(&format!("Error : {shown} is not a file "));
                return Ok(None);
            }
            Err(e) if fs.at(dir, name).metadata(link).is_err() => {
                let t = format!("can't stat {shown} : {} -- ignored ", error_text(&e));
                self.error(name, t, Some(&e));
                return Ok(None);
            }
            Err(e) => {
                let t = format!("{shown}: {} ", error_text(&e));
                self.error(name, t, Some(&e));
                return Ok(None);
            }
        };
        if list {
            self.list(name, &mut h, &meta)?;
            return Ok(None);
        }
        let pack = a.mode == Mode::Pack;
        let bytes = name.as_os_str().as_encoded_bytes();
        if pack
            && a.exclude
            && PACKED_ALREADY
                .iter()
                .any(|s| bytes.len() > s.len() && bytes.ends_with(s.as_bytes()))
        {
            // counts as done, as in the original
            self.done += 1;
            return Ok(None);
        }
        let to = match (shared, &a.out) {
            (Some(p), _) => To::Shared(p),
            (None, _) if a.mode == Mode::Test => To::Stage,
            (None, Out::Stdout) => To::Stage,
            (None, Out::File(f)) => To::File(f.into()),
            (None, Out::Beside) if pack => To::File(packed(name)),
            (None, Out::Beside) => To::File(unpacked(name).unwrap_or_default()),
        };
        self.convert(name, dir, &mut h, &meta, to, stdin)?;
        Ok(None)
    }

    fn convert(
        &mut self,
        name: &Path,
        dir: Option<&DirHandle>,
        h: &mut ReadHandle,
        meta: &FileMeta,
        to: To<'_, '_>,
        stdin: bool,
    ) -> Result<(), Halt> {
        let a = self.a;
        let shown = name.display();
        let regular = meta.kind == FileKind::File;
        let mut src = Source::new(h);
        // the first header first: what cannot be unpacked replaces nothing
        let decoder = match a.mode {
            Mode::Pack => None,
            _ => match Decoder::start(&mut src, &self.how(&to)) {
                Ok(d) => Some(d),
                Err(f) => {
                    self.ended(name, "", Err(f))?;
                    return Ok(());
                }
            },
        };
        let mut s = self.settings;
        s.size = regular.then_some(meta.size);
        let ctx = self.w.ctx;
        let work = |w: &mut Work<'a>, file: Option<&mut Partial<'_>>| {
            w.with_target(file, a.mode == Mode::Test, |t| match decoder {
                None => encode(&mut src, t, &s, &|| ctx.cancelled()),
                Some(d) => {
                    let (sizes, r) = d.run(&mut src, t);
                    r.map(|()| sizes)
                }
            })
        };
        let out = match to {
            To::Stage => {
                let r = work(&mut self.w, None);
                self.ended(name, STDOUT, r)?;
                return Ok(());
            }
            To::Shared(p) => {
                let out = p.path().display().to_string();
                let r = work(&mut self.w, Some(p));
                self.ended(name, &out, r)?;
                return Ok(());
            }
            To::File(f) => f,
        };
        let fs = self.w.ctx.fs();
        let beside = dir.filter(|_| out.parent() == name.parent());
        if fs
            .at(beside, &out)
            .metadata(true)
            .is_ok_and(|m| m.kind == FileKind::File && m.identity() == meta.identity())
        {
            let t = "Refusing to open an output file which will overwrite the input file ";
            self.error(name, t.into(), None);
            return Ok(());
        }
        let Some(mut p) = self.create(&out, name, dir, regular, stdin)? else {
            return Ok(());
        };
        let r = work(&mut self.w, Some(&mut p));
        let shown_out = out.display().to_string();
        if !self.ended(name, &shown_out, r)? {
            return Ok(());
        }
        // the mode and the times not being kept is no error, as in the original
        let r = match regular && p.is_new() {
            true => settle(p, &Attributes::of(meta), false).map(drop),
            false => p.finish(false),
        };
        if let Err(e) = r {
            self.done -= 1;
            self.cannot(&out, &e);
            return Ok(());
        }
        if !a.remove || !regular {
            return Ok(());
        }
        match self.w.remove_source(name, dir, meta) {
            Ok(true) => {}
            Ok(false) => {
                let t = format!("{shown} was replaced meanwhile: not removed");
                self.error(name, t, None);
            }
            Err(e) => self.cannot(name, &e),
        }
        Ok(())
    }

    /// Reports how the work on `name` ended; `true`: well.
    fn ended(&mut self, name: &Path, out: &str, r: Result<Sizes, Fail>) -> Result<bool, Halt> {
        let a = self.a;
        let shown = name.display().to_string();
        let fail = match r {
            Ok(s) => {
                self.done += 1;
                self.total.packed += s.packed;
                self.total.size += s.size;
                if a.verbosity >= RESULTS && !s.copied && (self.single || a.verbosity > RESULTS) {
                    let t = match a.mode {
                        Mode::Pack => result(&shown, out, s, a.verbosity > 3),
                        _ => format!("{shown:<20}: {} bytes \n", s.size),
                    };
                    self.w.say(&t);
                }
                return Ok(true);
            }
            Err(f) => f,
        };
        // the library's errors have the end of a long name
        let n = shown.chars().count().saturating_sub(20);
        let short: String = shown.chars().skip(n).collect();
        match fail {
            Fail::Read(e) => {
                let t = format!("{shown}: Read error : {}", error_text(&e));
                self.error(name, t, Some(&e));
            }
            Fail::Stop(Stop::Cancelled) => return Err(Halt::Cancelled),
            // the core says so, if it is to be said
            Fail::Stop(Stop::Closed | Stop::Skip) => return Err(Halt::Exit),
            Fail::Stop(Stop::Write(e)) => {
                let t = format!("{out}: Write error : {}", error_text(&e));
                self.error(name, t, Some(&e));
                // the disk is full: for one output there is no use in going on
                if matches!(a.out, Out::File(_)) {
                    return Err(Halt::Exit);
                }
            }
            Fail::Empty => self.error(name, format!("{shown}: unexpected end of file "), None),
            Fail::Short => self.error(name, format!("{shown}: unknown header "), None),
            Fail::Format => self.error(name, format!("{shown}: unsupported format "), None),
            Fail::Foreign(f) => {
                let t =
                    format!("{shown}: {f} file cannot be uncompressed by gvnix's zstd -- ignored ");
                self.error(name, t, None);
            }
            Fail::Changed => {
                let t = format!("{shown}: Read error : the file changed while it was read");
                self.error(name, t, None);
            }
            Fail::Ends => self.bare(&format!("{short} : Read error (39) : premature end ")),
            Fail::Library(why) if a.mode == Mode::Pack => {
                self.error(name, format!("error 11 : {why} "), None);
            }
            Fail::Library(why) => {
                self.bare(&format!("{short} : Decoding error (36) : {why} "));
            }
            Fail::Window(n) => {
                let limit = a.memory;
                let log = 64 - (n - 1).leading_zeros();
                self.bare(&format!(
                    "{short} : Decoding error (36) : Frame requires too much memory for decoding \n\
                     {short} : Window size larger than maximum : {n} > {limit} "
                ));
                self.bare(&match log {
                    ..=31 => format!(
                        "{short} : Use --long={log} or --memory={}MB ",
                        n.div_ceil(1 << 20)
                    ),
                    _ => format!(
                        "{short} : Window log larger than ZSTD_WINDOWLOG_MAX=31; not supported "
                    ),
                });
            }
        }
        Ok(false)
    }

    // ---- lists ----

    fn list(&mut self, name: &Path, h: &mut ReadHandle, meta: &FileMeta) -> Result<(), Halt> {
        let shown = name.display();
        let ctx = self.w.ctx;
        let r = info(h, meta.size, || match ctx.cancelled() {
            true => Err(Stop::Cancelled.into()),
            false => Ok(()),
        });
        match r {
            Ok(i) => self.row(name, meta, &i),
            Err(Fail::Stop(_)) => return Err(Halt::Cancelled),
            Err(Fail::Read(e)) => self.cannot(name, &e),
            Err(f) => {
                let t = match f {
                    Fail::Format => format!("File \"{shown}\" not compressed by zstd "),
                    Fail::Ends => format!("File \"{shown}\" is truncated "),
                    _ => format!("Error while parsing \"{shown}\" "),
                };
                self.error(name, t, None);
            }
        }
        Ok(())
    }

    fn row(&mut self, archive: &Path, meta: &FileMeta, i: &Info) {
        let name = unpacked(archive).unwrap_or_else(|| archive.to_path_buf());
        let shown = self.w.io.out().schema().clone();
        let mut row = self.w.io.out().row();
        let or_null = |v: Option<Value>| v.unwrap_or(Value::Null);
        let ratio = i.size.map(|s| Value::F64(saved(s, meta.size, 0)));
        for (id, v) in [
            (PACKED::ARCHIVE, Value::from(archive.as_os_str())),
            (PACKED::NAME, Value::from(name.as_os_str())),
            (PACKED::PACKED_SIZE, Value::U64(meta.size)),
            (PACKED::SIZE, or_null(i.size.map(Value::U64))),
            (PACKED::RATIO, or_null(ratio)),
            (PACKED::MTIME, or_null(meta.mtime.map(Value::Time))),
            (PACKED::METHOD, Value::from("zstd")),
            (PACKED::MEMBERS, Value::U64(i.frames)),
            (PACKED::SKIPS, Value::U64(i.skips)),
            (
                PACKED::CHECK,
                Value::from(if i.check { "XXH64" } else { "None" }),
            ),
        ] {
            if shown.is_present(id) {
                row = row.set(id, v);
            }
        }
        row.emit();
    }
}

/// `UTIL_requireUserConfirmation`.
fn confirm(w: &mut Work<'_>, question: &str, no: &str, stdin: bool) -> bool {
    if stdin {
        w.say("stdin is an input - not proceeding.\n");
        return false;
    }
    w.say(question);
    if matches!(w.answer(), Some(b'y' | b'Y')) {
        return true;
    }
    w.say(&format!("{no} \n"));
    false
}

/// The line about a packed file.
fn result(name: &str, out: &str, s: Sizes, all: bool) -> String {
    let ((i, iu), (o, ou)) = (human(s.size, all), human(s.packed, all));
    let percent = match s.size {
        0 => "  ".into(),
        n => format!("{:6.2}%   ", s.packed as f64 / n as f64 * 100.0),
    };
    format!("{name:<20} :{percent}({i:>6}{iu} => {o:>6}{ou}, {out}) \n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_result_of_one_file() {
        let s = |packed, size| Sizes {
            packed,
            size,
            ..Sizes::default()
        };
        assert_eq!(
            result("a", "a.zst", s(19, 6), false),
            "a                    :316.67%   (     6 B =>     19 B, a.zst) \n"
        );
        assert_eq!(
            result("a", "a.zst", s(13, 0), false),
            "a                    :  (     0 B =>     13 B, a.zst) \n"
        );
    }
}
