//! The work of one invocation (`bzip2.c`: `compress`, `uncompress`, `testf`).

use super::args::{Bzip2Args, Mode, Show};
use super::codec::{Encoded, Fail, decode, encode};
use super::{Program, packed, suffix, unpacked, usage_hint};
use crate::frame::{Attributes, Partial, Source, Stop};
use crate::work::{Halt, NotMade, Opened, Work, settle};
use gvnix_applet_api::prelude::*;
use std::io;

const RECOVER: &str = "\
You can use the `bzip2recover' program to attempt to recover
data from undamaged sections of corrupted files.

";

pub fn run(
    p: &Program,
    a: &Bzip2Args,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    if let Some(s) = a.show {
        let text = match s {
            Show::Help => usage_hint(p.name),
            Show::Version => (p.version)(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(Status::OK);
    }
    for w in &a.warnings {
        io.err().line(format!("{}: {w}", p.name).as_bytes());
    }
    if a.mode != Mode::Test && !a.to_stdout && !a.operands.is_empty() {
        // an unfinished file is removed when the user stops the command
        ctx.catch_end_signals()?;
    }
    let width = a.operands.iter().map(|o| o.len()).max().unwrap_or(0);
    let mut r = Run {
        a,
        w: Work {
            prog: p.name,
            ctx,
            io,
            code: 0,
        },
        width: width.max(7),
        left: a.operands.len(),
        damaged: false,
    };
    let end = if a.operands.is_empty() {
        r.stdin()
    } else {
        a.operands.iter().try_for_each(|o| {
            r.left -= 1;
            r.operand(Path::new(o))
        })
    };
    if end.is_ok() && r.damaged && a.mode == Mode::Test && !a.quiet {
        r.w.say(&format!("\n{RECOVER}"));
    }
    Ok(r.w.status(end))
}

struct Run<'a> {
    a: &'a Bzip2Args,
    w: Work<'a>,
    /// The longest name: `-v` lines up what follows the names.
    width: usize,
    /// Operands not looked at yet.
    left: usize,
    /// A tested file is damaged.
    damaged: bool,
}

/// Where the data goes, as the messages have it.
enum Output<'d> {
    /// `(stdout)`; also when there is none.
    Stage,
    File(Partial<'d>),
}

impl<'a> Run<'a> {
    // ---- messages ----

    fn fail(&mut self, code: u8) {
        self.w.code = self.w.code.max(code);
    }

    /// One line about a file; status 1.
    fn error(&mut self, path: &Path, text: String, e: Option<&io::Error>) {
        self.fail(1);
        self.w.record(path, text, e);
    }

    /// The same for what `-q` keeps quiet.
    fn noted(&mut self, path: &Path, text: String) {
        self.fail(1);
        if !self.a.quiet {
            self.w.record(path, text, None);
        }
    }

    /// `-v`: the name, before what became of it.
    fn announce(&mut self, name: &str) {
        if self.a.verbose {
            let w = self.width + 1;
            self.w.say(&format!("  {:<w$} ", format!("{name}:")));
        }
    }

    /// The end of everything (`cleanUpAndFail`): `text`, the two names, what was done.
    fn bail(&mut self, code: u8, text: &str, name: &Path, out: Output, advice: bool) -> Halt {
        let a = self.a;
        let prog = self.w.prog;
        self.fail(code);
        let shown = match &out {
            Output::Stage => "(stdout)".to_string(),
            Output::File(p) => p.path().display().to_string(),
        };
        self.w.io.err().bytes(b"\n");
        let mut t = text.to_string();
        if !a.quiet {
            t.push_str(&format!(
                "\n\tInput file = {}, output file = {shown}",
                name.display()
            ));
        }
        self.w.record(name, t, None);
        let mut t = String::new();
        if advice {
            t.push_str(&format!(
                "\nIt is possible that the compressed file(s) have become corrupted.\n\
                 You can use the -tvv option to test integrity of such files.\n\n{RECOVER}"
            ));
        }
        if matches!(out, Output::File(_)) {
            t.push_str(&format!(
                "{prog}: Deleting output file {shown}, if it exists.\n"
            ));
        }
        drop(out);
        if self.left > 0 {
            t.push_str(&format!(
                "{prog}: WARNING: some files have not been processed:\n\
                 {prog}:    {} specified on command line, {} not processed yet.\n\n",
                a.operands.len(),
                self.left
            ));
        }
        if !a.quiet {
            self.w.say(&t);
        }
        Halt::Exit
    }

    fn io_error(&mut self, name: &Path, out: Output, e: &io::Error) -> Halt {
        let t = format!(
            "I/O or other error, bailing out.  Possible reason follows.\n{}: {}",
            self.w.prog,
            error_text(e)
        );
        self.bail(1, &t, name, out, false)
    }

    fn stopped(&mut self, name: &Path, out: Output, s: Stop) -> Halt {
        match s {
            Stop::Write(e) => self.io_error(name, out, &e),
            Stop::Cancelled => Halt::Cancelled,
            // the core says so, if it is to be said
            Stop::Closed | Stop::Skip => Halt::Exit,
        }
    }

    // ---- the work on one input ----

    fn stdin(&mut self) -> Result<(), Halt> {
        let a = self.a;
        let name = Path::new("(stdin)");
        let (terminal, what) = match a.mode {
            Mode::Pack => (a.stdout_tty, "write compressed data to"),
            _ => (a.stdin_tty, "read compressed data from"),
        };
        if terminal {
            self.terminal(name, what);
            return Ok(());
        }
        self.announce("(stdin)");
        match a.mode {
            Mode::Pack => {
                let (r, _) = self.w.pipe(false, |s, t| encode(s, t, a.level, a.work));
                self.packed(name, Output::Stage, r)?;
            }
            mode => {
                let test = mode == Mode::Test;
                let copy = a.force && !test;
                let ((_, r), _) = self.w.pipe(test, |s, t| decode(s, t, a.small, copy));
                self.unpacked(name, Output::Stage, r)?;
            }
        }
        Ok(())
    }

    fn terminal(&mut self, name: &Path, what: &str) {
        let n = self.w.prog;
        self.error(
            name,
            format!("I won't {what} a terminal.\n{n}: For help, type: `{n} --help'."),
            None,
        );
    }

    /// Reports how packing went; gives the output back when it is good.
    fn packed<'d>(
        &mut self,
        name: &Path,
        out: Output<'d>,
        r: Result<Encoded, Fail>,
    ) -> Result<Output<'d>, Halt> {
        match r {
            Ok(e) => {
                if self.a.verbose {
                    self.w.say(&saved(&e));
                }
                Ok(out)
            }
            Err(Fail::Read(e)) => Err(self.io_error(name, out, &e)),
            Err(Fail::Stop(s)) => Err(self.stopped(name, out, s)),
            Err(_) => Ok(out), // only unpacking fails in other ways
        }
    }

    /// Reports how unpacking or testing went; `None`: the output is not good, and gone.
    fn unpacked<'d>(
        &mut self,
        name: &Path,
        out: Output<'d>,
        r: Result<(), Fail>,
    ) -> Result<Option<Output<'d>>, Halt> {
        let a = self.a;
        let shown = name.display();
        let test = a.mode == Mode::Test;
        let fail = match r {
            Ok(()) => {
                if a.verbose {
                    self.w.say(if test { "ok\n" } else { "done\n" });
                }
                return Ok(Some(out));
            }
            Err(f) => f,
        };
        match (fail, test) {
            (Fail::Read(e), _) => Err(self.io_error(name, out, &e)),
            (Fail::Stop(s), _) => Err(self.stopped(name, out, s)),
            (Fail::Garbage, _) => {
                let t = "trailing garbage after EOF ignored";
                let prog = self.w.prog;
                // no error, so no error record: the status stays
                match (a.quiet, test) {
                    (true, _) => {}
                    (_, true) if a.verbose => self.w.say(&format!("{t}\n")),
                    (_, true) => self.w.say(&format!("{prog}: {shown}: {t}\n")),
                    (_, false) => self.w.say(&format!("\n{prog}: {shown}: {t}\n")),
                }
                if a.verbose {
                    self.w.say(if test { "ok\n" } else { "done\n" });
                }
                Ok(Some(out))
            }
            (f, true) => {
                let t = match f {
                    Fail::Data => "data integrity (CRC) error in data",
                    Fail::Ends => "file ends unexpectedly",
                    _ => "bad magic number (file not created by bzip2)",
                };
                self.damaged = true;
                self.fail(2);
                if a.verbose {
                    self.w.say(&format!("{t}\n"));
                } else {
                    self.w.record(name, format!("{shown}: {t}"), None);
                }
                Ok(None)
            }
            (Fail::Magic, _) => {
                drop(out);
                self.fail(2);
                if a.verbose {
                    self.w.say("not a bzip2 file.\n");
                } else {
                    self.w
                        .record(name, format!("{shown} is not a bzip2 file."), None);
                }
                Ok(None)
            }
            (Fail::Data, _) => {
                let t = "Data integrity error when decompressing.";
                Err(self.bail(2, t, name, out, true))
            }
            (Fail::Ends, _) => {
                let t = "Compressed file ends unexpectedly;\n\tperhaps it is corrupted?";
                if a.quiet {
                    self.fail(2);
                    return Err(Halt::Exit);
                }
                Err(self.bail(2, t, name, out, true))
            }
        }
    }

    // ---- files ----

    fn operand(&mut self, name: &Path) -> Result<(), Halt> {
        if self.w.ctx.cancelled() {
            return Err(Halt::Cancelled);
        }
        let a = self.a;
        let shown = name.display();
        let in_place = a.mode != Mode::Test && !a.to_stdout;
        let parent = self.w.parent(name);
        let dir = parent.as_ref();
        let fs = self.w.ctx.fs();
        // A link is followed when it is one now: a file that becomes one later is not.
        let link = fs
            .at(dir, name)
            .metadata(false)
            .is_ok_and(|m| m.kind == FileKind::Symlink);
        let opened = match self.w.open(name, dir, link, !in_place) {
            Ok(o) => o,
            Err(e) => {
                let file = if a.mode == Mode::Test { "" } else { "file " };
                let t = format!("Can't open input {file}{shown}: {}.", error_text(&e));
                self.error(name, t, Some(&e));
                return Ok(());
            }
        };
        if a.mode == Mode::Pack
            && let Some((s, _)) = suffix(name)
        {
            self.noted(name, format!("Input file {shown} already has {s} suffix."));
            return Ok(());
        }
        let (mut h, meta) = match opened {
            Opened::Dir => {
                self.error(name, format!("Input file {shown} is a directory."), None);
                return Ok(());
            }
            Opened::File(f) if !in_place || !link || a.force => *f,
            Opened::File(_) | Opened::Special => {
                self.noted(name, format!("Input file {shown} is not a normal file."));
                return Ok(());
            }
        };
        let mut src = Source::new(&mut h);
        if !in_place {
            if a.mode == Mode::Pack && a.stdout_tty {
                self.terminal(name, "write compressed data to");
                return Ok(());
            }
            self.announce(&shown.to_string());
            self.convert(name, Output::Stage, &mut src)?;
            return Ok(());
        }

        let out = match a.mode {
            Mode::Pack => packed(name),
            _ => {
                let (out, known) = unpacked(name);
                if !known && !a.quiet {
                    let t = format!(
                        "{}: Can't guess original name for {shown} -- using {}\n",
                        self.w.prog,
                        out.display()
                    );
                    self.w.say(&t);
                }
                out
            }
        };
        if !a.force {
            if fs.at(dir, &out).metadata(false).is_ok() {
                self.exists(&out);
                return Ok(());
            }
            if let Some(n) = meta.nlink.filter(|n| *n > 1).map(|n| n - 1) {
                let s = if n > 1 { "s" } else { "" };
                let t = format!("Input file {shown} has {n} other link{s}.");
                self.error(name, t, None);
                return Ok(());
            }
        }
        let p = match self.w.create(&out, name, dir, true, |_| a.force) {
            Ok(Some(p)) => p,
            Ok(None) => {
                self.exists(&out);
                return Ok(());
            }
            Err(NotMade::Create(e) | NotMade::Remove(e)) => {
                let t = format!(
                    "Can't create output file {}: {}.",
                    out.display(),
                    error_text(&e)
                );
                self.error(&out, t, Some(&e));
                return Ok(());
            }
            Err(NotMade::Cancelled) => return Err(Halt::Cancelled),
        };
        self.announce(&shown.to_string());
        let Some(Output::File(p)) = self.convert(name, Output::File(p), &mut src)? else {
            return Ok(());
        };
        // its owner and mode not being kept is no error, as in bzip2; the times neither
        if let Err(e) = settle(p, &Attributes::of(&meta), false) {
            return Err(self.io_error(name, Output::Stage, &e));
        }
        if a.keep {
            return Ok(());
        }
        match self.w.remove_source(name, dir, &meta) {
            Ok(true) => {}
            Ok(false) => {
                let t = format!("Input file {shown} was replaced meanwhile: not removed.");
                self.error(name, t, None);
            }
            Err(e) => return Err(self.io_error(name, Output::Stage, &e)),
        }
        Ok(())
    }

    fn exists(&mut self, out: &Path) {
        let t = format!("Output file {} already exists.", out.display());
        self.error(out, t, None);
    }

    fn convert<'d>(
        &mut self,
        name: &Path,
        mut out: Output<'d>,
        src: &mut Source,
    ) -> Result<Option<Output<'d>>, Halt> {
        let a = self.a;
        let test = a.mode == Mode::Test;
        let file = match &mut out {
            Output::File(p) => Some(p),
            Output::Stage => None,
        };
        if a.mode == Mode::Pack {
            let r = self
                .w
                .with_target(file, false, |t| encode(src, t, a.level, a.work));
            return self.packed(name, out, r).map(Some);
        }
        let copy = a.force && !test;
        let (_, r) = self
            .w
            .with_target(file, test, |t| decode(src, t, a.small, copy));
        self.unpacked(name, out, r)
    }
}

/// The numbers of `-v`.
fn saved(e: &Encoded) -> String {
    if e.size == 0 {
        return " no data compressed.\n".into();
    }
    let (i, o) = (e.size as f64, e.packed as f64);
    format!(
        "{:6.3}:1, {:6.3} bits/byte, {:5.2}% saved, {} in, {} out.\n",
        i / o,
        8.0 * o / i,
        100.0 * (1.0 - o / i),
        e.size,
        e.packed
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_of_v() {
        let t = saved(&Encoded {
            size: 6,
            packed: 42,
        });
        assert_eq!(
            t,
            " 0.143:1, 56.000 bits/byte, -600.00% saved, 6 in, 42 out.\n"
        );
        assert_eq!(saved(&Encoded::default()), " no data compressed.\n");
    }
}
