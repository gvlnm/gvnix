//! The work of one invocation (`main.c`, `coder.c`, `file_io.c`).

use super::args::{ERRORS, Format, Limit, Mode, Show, Threads, VERBOSE, WARNINGS, XzArgs, help};
use super::codec::{Decoder, Fail, Settings, Sizes, Unpack, encode, preset};
use super::index::{Info, info};
use super::list::{checks, nice};
use super::{Program, packed, unpacked};
use crate::frame::{Attributes, Partial, Source, Stop};
use crate::packed::{PACKED, saved};
use crate::work::{Halt, NotMade, Opened, Special, Work, settle, special};
use gvnix_applet_api::prelude::*;
use std::io;
use std::num::NonZeroU64;
use std::time::Instant;

const MIB: u64 = 1 << 20;

pub fn run(
    p: &Program,
    a: &XzArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    if let Some(s) = a.show {
        let text = match s {
            Show::Help => help(p.name, false),
            Show::LongHelp => help(p.name, true),
            Show::Version => (p.version)(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(Status::OK);
    }
    if a.mode != Mode::List && !a.to_stdout {
        // an unfinished file is removed when the user stops the command
        ctx.catch_end_signals()?;
    }
    let ram = gvnix_sys::physical_memory();
    let bytes = |l: Limit| match l {
        Limit::None => None,
        Limit::Bytes(n) => Some(n),
        Limit::Percent(n) => ram.map(|r| r / 100 * u64::from(n)),
    };
    let mut r = Run {
        a,
        limit: bytes(match a.mode {
            Mode::Pack => a.limit_pack,
            _ => a.limit_unpack,
        }),
        settings: settings(a, ctx.workers()),
        w: Work {
            prog: p.name,
            ctx,
            io,
            code: 0,
        },
        warned: false,
    };
    let fits = a.mode != Mode::Pack || r.fit(ram);
    let end = match fits {
        false => Err(Halt::Exit),
        true => a.operands.iter().try_for_each(|o| r.operand(Path::new(o))),
    };
    if r.w.code == 0 && r.warned && !a.no_warn {
        r.w.code = 2;
    }
    Ok(r.w.status(end))
}

/// The settings that were asked for.
fn settings(a: &XzArgs, processors: usize) -> Settings {
    Settings {
        lzma: preset(a.level, a.extreme),
        old: a.format == Format::Lzma,
        check: a.check,
        block: NonZeroU64::new(a.block),
        threads: match a.threads {
            _ if a.format == Format::Lzma => None,
            Threads::One => None,
            Threads::Auto => Some(processors as u32),
            Threads::Blocks(n) => Some(n),
        }
        // what the crate has at most
        .map(|n| n.clamp(1, 256)),
    }
}

struct Run<'a> {
    a: &'a XzArgs,
    /// Bytes of memory for what this run does.
    limit: Option<u64>,
    settings: Settings,
    w: Work<'a>,
    warned: bool,
}

/// What came out of one input, to be told with `-v`.
struct Done {
    sizes: Sizes,
    start: Instant,
}

impl<'a> Run<'a> {
    // ---- messages ----

    /// An error, status 1.
    fn error(&mut self, path: &Path, text: String, e: Option<&io::Error>) {
        self.w.code = 1;
        if self.a.verbosity >= ERRORS {
            self.w.record(path, text, e);
        }
    }

    /// A warning, status 2 if nothing worse comes.
    fn warn(&mut self, path: &Path, text: String) {
        self.warned = true;
        if self.a.verbosity < WARNINGS {
            return;
        }
        if self.a.no_warn {
            // an error record would change the status
            self.note(&text);
        } else {
            self.w.record(path, text, None);
        }
    }

    /// A remark without a status.
    fn note(&mut self, text: &str) {
        if self.a.verbosity >= WARNINGS {
            let t = format!("{}: {text}\n", self.w.prog);
            self.w.say(&t);
        }
    }

    /// `message_mem_needed`.
    fn needed(&self, n: u64) -> String {
        let limit = match self.limit {
            None => "The limiter is disabled.".into(),
            Some(l) if l < MIB => format!("The limit is {l} B."),
            Some(l) => format!("The limit is {} MiB.", l.div_ceil(MIB)),
        };
        format!("{} MiB of memory is required. {limit}", n.div_ceil(MIB))
    }

    // ---- settings ----

    /// Makes the settings fit into the limit (`coder_set_compression_settings`); `false`: they
    /// do not.
    fn fit(&mut self, ram: Option<u64>) -> bool {
        let wanted = self.settings.threads;
        // with `-T0` and no limit, a quarter of the memory decides how many threads
        let soft = self.limit.is_none() && self.a.threads == Threads::Auto;
        let limit = match (self.limit, ram) {
            (Some(l), _) => l,
            (None, Some(r)) if soft && wanted.is_some() => r / 4,
            _ => return true,
        };
        let mib = limit.div_ceil(MIB);
        let need = self.settings.memory();
        if need <= limit {
            return true;
        }
        if let Some(n) = wanted {
            for fewer in (1..n).rev() {
                self.settings.threads = Some(fewer);
                if self.settings.memory() <= limit {
                    self.note(&format!(
                        "Reduced the number of threads from {n} to {fewer} to not exceed the \
                         memory usage limit of {mib} MiB"
                    ));
                    return true;
                }
            }
            let need = self.settings.memory();
            if soft {
                self.note(&format!(
                    "Reduced the number of threads from {n} to one. The automatic memory usage \
                     limit of {mib} MiB is still being exceeded. {} MiB of memory is required. \
                     Continuing anyway.",
                    need.div_ceil(MIB)
                ));
                return true;
            }
            if !self.a.adjust {
                return self.too_small(need);
            }
            self.settings.threads = None;
            self.note(&format!(
                "Switching to single-threaded mode to not exceed the memory usage limit of \
                 {mib} MiB"
            ));
            if self.settings.memory() <= limit {
                return true;
            }
        }
        let need = self.settings.memory();
        if !self.a.adjust {
            return self.too_small(need);
        }
        let before = self.settings.lzma.dict_size;
        let mut dict = before & !(MIB as u32 - 1);
        loop {
            if dict < MIB as u32 {
                let need = self.settings.memory();
                return self.too_small(need);
            }
            self.settings.lzma.dict_size = dict;
            if self.settings.memory() <= limit {
                break;
            }
            dict -= MIB as u32;
        }
        self.note(&format!(
            "Adjusted LZMA{} dictionary size from {} MiB to {} MiB to not exceed the memory \
             usage limit of {mib} MiB",
            if self.settings.old { 1 } else { 2 },
            before >> 20,
            dict >> 20
        ));
        true
    }

    fn too_small(&mut self, need: u64) -> bool {
        let t = format!(
            "Memory usage limit is too low for the given filter setup.\n{}: {}",
            self.w.prog,
            self.needed(need)
        );
        self.error(Path::new(""), t, None);
        false
    }

    fn how(&self) -> Unpack {
        let a = self.a;
        Unpack {
            format: a.format,
            limit: self.limit,
            single: a.single,
            copy: a.mode == Mode::Unpack && a.to_stdout && a.force,
        }
    }

    // ---- the work on one input ----

    /// Reports how the work on `name` ended; `true`: well.
    fn ended(&mut self, name: &Path, r: Result<Done, Fail>) -> Result<bool, Halt> {
        let fail = match r {
            Ok(d) => {
                if self.a.verbosity >= VERBOSE {
                    let t = format!("{}: {}\n", name.display(), summary(&d));
                    self.w.say(&t);
                }
                return Ok(true);
            }
            Err(f) => f,
        };
        let shown = name.display();
        match fail {
            Fail::Read(e) => {
                let t = format!("{shown}: Read error: {}", error_text(&e));
                self.error(name, t, Some(&e));
            }
            Fail::Stop(Stop::Cancelled) => return Err(Halt::Cancelled),
            // the core says so, if it is to be said
            Fail::Stop(Stop::Closed | Stop::Skip) => return Err(Halt::Exit),
            Fail::Stop(Stop::Write(e)) => {
                let t = format!("{shown}: Write error: {}", error_text(&e));
                self.error(name, t, Some(&e));
            }
            Fail::Memory(n) => {
                let t = format!(
                    "{shown}: Memory usage limit reached\n{}: {}",
                    self.w.prog,
                    self.needed(n)
                );
                self.error(name, t, None);
            }
            f => self.error(name, format!("{shown}: {}", reason(&f)), None),
        }
        Ok(false)
    }

    fn stdin(&mut self) -> Result<(), Halt> {
        let a = self.a;
        let name = Path::new("(stdin)");
        let what = match a.mode {
            Mode::Pack if a.stdout_tty => "Compressed data cannot be written to a terminal",
            Mode::Unpack | Mode::Test | Mode::List if a.stdin_tty => {
                "Compressed data cannot be read from a terminal"
            }
            Mode::List => "--list does not support reading from standard input",
            _ => "",
        };
        if !what.is_empty() {
            self.error(name, what.into(), None);
            return Ok(());
        }
        let start = Instant::now();
        let r = if a.mode == Mode::Pack {
            let s = self.settings.clone();
            let ctx = self.w.ctx;
            self.w
                .pipe(false, |i, t| encode(i, t, &s, &|| ctx.cancelled()))
                .0
        } else {
            let how = self.how();
            self.w
                .pipe(a.mode == Mode::Test, |i, t| {
                    let (sizes, r) = Decoder::start(i, &how)?.run(i, t);
                    r.map(|()| sizes)
                })
                .0
        };
        self.ended(name, r.map(|sizes| Done { sizes, start }))?;
        Ok(())
    }

    // ---- files ----

    fn operand(&mut self, name: &Path) -> Result<(), Halt> {
        if self.w.ctx.cancelled() {
            return Err(Halt::Cancelled);
        }
        let a = self.a;
        let shown = name.display();
        if name.as_os_str() == "-" {
            return self.stdin();
        }
        if name.as_os_str().is_empty() {
            self.error(name, "Empty filename, skipping".into(), None);
            return Ok(());
        }
        let list = a.mode == Mode::List;
        let in_place = !a.to_stdout && !list;
        let parent = self.w.parent(name);
        let dir = parent.as_ref();
        let fs = self.w.ctx.fs();
        // A link is followed when it is one now: a file that becomes one later is not.
        let link = fs
            .at(dir, name)
            .metadata(false)
            .is_ok_and(|m| m.kind == FileKind::Symlink);
        if link && !(list || a.to_stdout || a.force || a.keep) {
            self.warn(name, format!("{shown}: Is a symbolic link, skipping"));
            return Ok(());
        }
        let (mut h, meta) = match self.w.open(name, dir, link, !in_place && !list) {
            Ok(Opened::File(f)) => *f,
            Ok(Opened::Dir) => {
                self.warn(name, format!("{shown}: Is a directory, skipping"));
                return Ok(());
            }
            Ok(Opened::Special) => {
                self.warn(name, format!("{shown}: Not a regular file, skipping"));
                return Ok(());
            }
            Err(e) => {
                self.error(name, format!("{shown}: {}", error_text(&e)), Some(&e));
                return Ok(());
            }
        };
        if list {
            return self.list(name, &mut h, &meta);
        }
        if in_place
            && !a.force
            && !a.keep
            && let Some(s) = special(&meta)
        {
            let what = match s {
                Special::SetUid | Special::SetGid => "File has setuid or setgid bit set",
                Special::Sticky => "File has sticky bit set",
                Special::Links(_) => "Input file has more than one hard link",
            };
            self.warn(name, format!("{shown}: {what}, skipping"));
            return Ok(());
        }
        let mut src = Source::new(&mut h);
        // the headers first: what cannot be unpacked replaces nothing
        let decoder = match a.mode {
            Mode::Pack => None,
            _ => match Decoder::start(&mut src, &self.how()) {
                Ok(d) => Some(d),
                Err(f) => {
                    self.ended(name, Err(f))?;
                    return Ok(());
                }
            },
        };
        if !in_place {
            self.convert(name, None, &mut src, decoder)?;
            return Ok(());
        }
        let out = if decoder.is_none() {
            match packed(name, a) {
                Ok(o) => o,
                Err(s) => {
                    let t = format!(
                        "{shown}: File already has `{}' suffix, skipping",
                        s.display()
                    );
                    self.warn(name, t);
                    return Ok(());
                }
            }
        } else {
            match unpacked(name, a) {
                Some(o) => o,
                None => {
                    let t = format!("{shown}: Filename has an unknown suffix, skipping");
                    self.warn(name, t);
                    return Ok(());
                }
            }
        };
        let to = out.display();
        let mut p = match self.w.create(&out, name, dir, true, |_| a.force) {
            Ok(Some(p)) => p,
            Ok(None) => {
                self.error(&out, format!("{to}: File exists"), None);
                return Ok(());
            }
            Err(NotMade::Create(e)) => {
                self.error(&out, format!("{to}: {}", error_text(&e)), Some(&e));
                return Ok(());
            }
            Err(NotMade::Remove(e)) => {
                let t = format!("{to}: Cannot remove: {}", error_text(&e));
                self.error(&out, t, Some(&e));
                return Ok(());
            }
            Err(NotMade::Cancelled) => return Err(Halt::Cancelled),
        };
        if !self.convert(name, Some(&mut p), &mut src, decoder)? {
            return Ok(());
        }
        match settle(p, &Attributes::of(&meta), false) {
            Ok(errors) => {
                // the times do not matter to xz either
                if let Some(e) = errors.last().filter(|_| errors.len() > 1) {
                    let t = format!("{to}: Cannot set the file permissions: {}", error_text(e));
                    self.warn(&out, t);
                }
            }
            Err(e) => {
                let t = format!("{to}: Closing the file failed: {}", error_text(&e));
                self.error(&out, t, Some(&e));
                return Ok(());
            }
        }
        if a.keep {
            return Ok(());
        }
        match self.w.remove_source(name, dir, &meta) {
            Ok(true) => {}
            Ok(false) => {
                let t = format!("{shown}: File seems to have been moved, not removing");
                self.warn(name, t);
            }
            Err(e) => {
                let t = format!("{shown}: Cannot remove: {}", error_text(&e));
                self.warn(name, t);
            }
        }
        Ok(())
    }

    /// Packs, or unpacks with a `decoder`, into the file or the stage output.
    fn convert(
        &mut self,
        name: &Path,
        file: Option<&mut Partial<'_>>,
        src: &mut Source,
        decoder: Option<Decoder>,
    ) -> Result<bool, Halt> {
        let start = Instant::now();
        let ctx = self.w.ctx;
        let s = &self.settings;
        let r = self
            .w
            .with_target(file, self.a.mode == Mode::Test, |t| match decoder {
                None => encode(src, t, s, &|| ctx.cancelled()),
                Some(d) => {
                    let (sizes, r) = d.run(src, t);
                    r.map(|()| sizes)
                }
            });
        self.ended(name, r.map(|sizes| Done { sizes, start }))
    }

    fn list(
        &mut self,
        name: &Path,
        h: &mut gvnix_applet_api::fs::ReadHandle,
        meta: &FileMeta,
    ) -> Result<(), Halt> {
        let shown = name.display();
        match meta.size {
            0 => {
                self.error(name, format!("{shown}: File is empty"), None);
                return Ok(());
            }
            1..24 => {
                let t = format!("{shown}: Too small to be a valid .xz file");
                self.error(name, t, None);
                return Ok(());
            }
            _ => {}
        }
        let ctx = self.w.ctx;
        let r = info(h, meta.size, || match ctx.cancelled() {
            true => Err(Stop::Cancelled.into()),
            false => Ok(()),
        });
        match r {
            Ok(i) => self.row(name, meta, &i),
            Err(f) => {
                self.ended(name, Err(f))?;
            }
        }
        Ok(())
    }

    fn row(&mut self, archive: &Path, meta: &FileMeta, i: &Info) {
        let name = unpacked(archive, self.a).unwrap_or_else(|| archive.to_path_buf());
        let shown = self.w.io.out().schema().clone();
        let mut row = self.w.io.out().row();
        for (id, v) in [
            (PACKED::ARCHIVE, Value::from(archive.as_os_str())),
            (PACKED::NAME, Value::from(name.as_os_str())),
            (PACKED::PACKED_SIZE, Value::U64(meta.size)),
            (PACKED::SIZE, Value::U64(i.size)),
            (PACKED::RATIO, Value::F64(saved(i.size, meta.size, 0))),
            (PACKED::MTIME, meta.mtime.map_or(Value::Null, Value::Time)),
            (PACKED::METHOD, Value::from("lzma2")),
            (PACKED::MEMBERS, Value::U64(i.streams)),
            (PACKED::BLOCKS, Value::U64(i.blocks)),
            (PACKED::CHECK, Value::from(checks(i.checks))),
        ] {
            if shown.is_present(id) {
                row = row.set(id, v);
            }
        }
        row.emit();
    }
}

/// `message_strm`.
fn reason(f: &Fail) -> &'static str {
    match f {
        Fail::Format => "File format not recognized",
        Fail::Options => "Unsupported options",
        Fail::Ends => "Unexpected end of input",
        _ => "Compressed data is corrupt",
    }
}

/// The line of `-v`: sizes, ratio, and after some seconds the speed and the time.
fn summary(d: &Done) -> String {
    let Sizes { packed, size } = d.sizes;
    let ratio = packed as f64 / size as f64;
    let mut t = format!("{} / {}", nice(packed), nice(size));
    t.push_str(&if size == 0 || ratio > 9.999 {
        " > 9.999".into()
    } else {
        format!(" = {ratio:.3}")
    });
    let ms = d.start.elapsed().as_millis() as u64;
    if ms >= 3000 {
        let mut speed = size as f64 / (ms as f64 * 1.024);
        let mut unit = "KiB/s";
        for u in ["MiB/s", "GiB/s"] {
            if speed > 999.0 {
                speed /= 1024.0;
                unit = u;
            }
        }
        t.push_str(&match speed {
            s if s > 9.9 => format!(", {s:.0} {unit}"),
            s => format!(", {s:.1} {unit}"),
        });
    }
    let s = ms / 1000;
    if s > 0 {
        t.push_str(&match s / 3600 {
            0 => format!(", {}:{:02}", s / 60, s % 60),
            h => format!(", {h}:{:02}:{:02}", s / 60 % 60, s % 60),
        });
    }
    t
}
