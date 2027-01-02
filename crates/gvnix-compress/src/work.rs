//! Working through the files of an invocation: what every format does the same way, and what
//! must be done safely. The words and the statuses are each program's own.

use crate::frame::{Attributes, Partial, Source, StageReader, Stop, Target};
use gvnix_applet_api::Output;
use gvnix_applet_api::fs::{AuthFs, ReadHandle};
use gvnix_applet_api::prelude::*;
use std::io;

/// The invocation ends, before the remaining files.
#[derive(Debug)]
pub enum Halt {
    /// With the status so far.
    Exit,
    Cancelled,
}

/// One invocation: where it reads, writes and complains.
pub struct Work<'a> {
    /// The name in front of its messages.
    pub prog: &'static str,
    pub ctx: &'a RunCtx,
    pub io: &'a mut StageIo,
    /// The status so far.
    pub code: u8,
}

impl std::fmt::Debug for Work<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Work({}, {})", self.prog, self.code)
    }
}

impl<'a> Work<'a> {
    /// One error record: `PROG: message` on stderr, with its path and the system's reason.
    pub fn record(&mut self, path: &Path, message: String, e: Option<&io::Error>) {
        let mut r = ErrRecord::new(self.prog, message).path(path);
        if let Some(e) = e {
            r.errno = gvnix_sys::errno_name(e).map(str::to_string);
            r.code = e.raw_os_error().map(i64::from);
        }
        self.io.err_record(r);
    }

    /// Text for stderr that is no error record.
    pub fn say(&mut self, s: &str) {
        self.io.err().bytes(s.as_bytes());
    }

    /// The status of the whole run.
    pub fn status(&self, r: Result<(), Halt>) -> Status {
        match r {
            Ok(()) | Err(Halt::Exit) => Status::code(self.code),
            Err(Halt::Cancelled) => match self.ctx.stop_signal() {
                Some(s) => Status::code(128 + s as u8),
                None => Status::cancelled(),
            },
        }
    }

    /// The first byte of the line typed after a question; `None` at the end of the input.
    pub fn answer(&mut self) -> Option<u8> {
        let _ = self.io.err().flush();
        match self.io.input(0).lines(b'\n').next_line() {
            Some(Ok(l)) => l.first().copied(),
            _ => None,
        }
    }

    /// Runs `f` on the stage input and the stage output (or nowhere, with `discard`); also
    /// gives back how many bytes were read.
    pub fn pipe<R>(
        &mut self,
        discard: bool,
        f: impl FnOnce(&mut Source<'_>, &mut Stage<'_>) -> R,
    ) -> (R, u64) {
        let (inp, out) = self.io.split(0);
        let mut r = StageReader(inp.chunks());
        let mut src = Source::new(&mut r);
        let mut out = Stage {
            out,
            ctx: self.ctx,
            discard,
        };
        let r = f(&mut src, &mut out);
        (r, src.total)
    }

    /// Runs `f` on the new file, or on the stage output when there is none.
    pub fn with_target<R>(
        &mut self,
        file: Option<&mut Partial<'_>>,
        discard: bool,
        f: impl FnOnce(&mut dyn Target) -> R,
    ) -> R {
        match file {
            Some(p) => f(&mut ToFile { p, ctx: self.ctx }),
            None => f(&mut self.stage(discard)),
        }
    }

    /// Runs `f` on the stage input and the new file.
    pub fn feed<R>(
        &mut self,
        p: &mut Partial<'_>,
        f: impl FnOnce(&mut Source<'_>, &mut dyn Target) -> R,
    ) -> R {
        let mut r = StageReader(self.io.input(0).chunks());
        f(&mut Source::new(&mut r), &mut ToFile { p, ctx: self.ctx })
    }

    /// The stage's output, or nowhere.
    pub fn stage(&mut self, discard: bool) -> Stage<'_> {
        Stage {
            out: self.io.out(),
            ctx: self.ctx,
            discard,
        }
    }

    /// Creates `out`. When there is something of that name, `replace` says whether it goes.
    /// `Ok(None)`: it stays. `dir` is the directory of `name`, the source. `private`: nobody
    /// else can read it until it has the mode of its source.
    pub fn create<'d>(
        &mut self,
        out: &Path,
        name: &Path,
        dir: Option<&'d DirHandle>,
        private: bool,
        mut replace: impl FnMut(&mut Self) -> bool,
    ) -> Result<Option<Partial<'d>>, NotMade>
    where
        'a: 'd,
    {
        let fs: &'a AuthFs = self.ctx.fs();
        // a suffix with a slash in it (`-S /x`) names a file somewhere else
        let dir = dir.filter(|_| out.parent() == name.parent());
        loop {
            let e = match Partial::create(fs, dir, out, private) {
                Ok(p) => return Ok(Some(p)),
                Err(e) => e,
            };
            if e.kind() != io::ErrorKind::AlreadyExists {
                return Err(NotMade::Create(e));
            }
            if !replace(self) {
                return Ok(None);
            }
            fs.at(dir, out).remove_file().map_err(NotMade::Remove)?;
            if self.ctx.cancelled() {
                return Err(NotMade::Cancelled);
            }
        }
    }

    /// Opens an operand. A link is followed only with `follow`; what is neither a file nor a
    /// directory is opened only with `special`.
    pub fn open(
        &self,
        path: &Path,
        dir: Option<&DirHandle>,
        follow: bool,
        special: bool,
    ) -> io::Result<Opened> {
        let at = self.ctx.fs().at(dir, path);
        let m = at.metadata(follow)?;
        match m.kind {
            FileKind::Dir => return Ok(Opened::Dir),
            FileKind::File | FileKind::Symlink => {}
            _ if special => {}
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
            _ if special => Opened::File(Box::new((h, m))),
            _ => Opened::Special,
        })
    }

    /// The directory of an operand, held open: whatever takes its name meanwhile, the source
    /// that is read, the file that is made and the source that is removed are in the same one.
    pub fn parent(&self, path: &Path) -> Option<DirHandle> {
        let p = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        self.ctx.fs().enter_dir(p, true).ok()
    }

    /// Opens a directory for [`Work::walk`]. `inside`: it was found in a tree, where a link to
    /// a directory is never entered: it may lead out of the tree, or around in a circle.
    pub fn tree(
        &self,
        path: &Path,
        dir: Option<&DirHandle>,
        inside: bool,
        follow: bool,
    ) -> io::Result<(Tree, Option<io::Error>)> {
        let fs = self.ctx.fs();
        let d = if inside {
            fs.at(dir, path).open_dir()
        } else {
            fs.open_dir(path, follow)
        }?;
        let (entries, e) = d.entries();
        let mut names: Vec<OsString> = entries.into_iter().map(|e| e.name).collect();
        names.sort_unstable_by(|a, b| b.cmp(a));
        let t = Tree {
            path: path.to_path_buf(),
            dir: Arc::new(d),
            names,
        };
        Ok((t, e))
    }

    /// Removes the source of a finished output, if it still is the file that was read: another
    /// one may have got its name since, the output itself included. `Ok(false)`: it is not.
    pub fn remove_source(
        &self,
        name: &Path,
        dir: Option<&DirHandle>,
        meta: &FileMeta,
    ) -> io::Result<bool> {
        let src = self.ctx.fs().at(dir, name);
        if src.metadata(true)?.identity() != meta.identity() {
            return Ok(false);
        }
        src.remove_file().map(|()| true)
    }
}

/// Calls `file` for everything in `first`, depth first and in the order of the names; what is
/// in a directory is listed before anything in it is made. `file` gives back a directory that
/// is to be entered.
pub fn walk(
    first: Tree,
    mut file: impl FnMut(&Path, &DirHandle) -> Result<Option<Tree>, Halt>,
) -> Result<(), Halt> {
    let mut open = vec![first];
    while let Some(top) = open.last_mut() {
        let Some(name) = top.names.pop() else {
            open.pop();
            continue;
        };
        let path = top.path.join(&name);
        let dir = top.dir.clone();
        if let Some(t) = file(&path, &dir)? {
            open.push(t);
        }
    }
    Ok(())
}

/// Why there is no output file.
#[derive(Debug)]
pub enum NotMade {
    Create(io::Error),
    /// The file of that name cannot be removed.
    Remove(io::Error),
    Cancelled,
}

/// An operand, opened.
#[derive(Debug)]
pub enum Opened {
    File(Box<(ReadHandle, FileMeta)>),
    Dir,
    /// A device, a pipe, a socket.
    Special,
}

/// A directory being worked through.
#[derive(Debug)]
pub struct Tree {
    path: PathBuf,
    dir: Arc<DirHandle>,
    /// What is left, last name first.
    names: Vec<OsString>,
}

/// Why this file is not replaced by another one: a set-ID bit, other names. The sticky bit
/// counts for gzip and xz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    SetUid,
    SetGid,
    Sticky,
    /// Its other names.
    Links(u64),
}

/// What is special about a file, the most important first.
pub fn special(m: &FileMeta) -> Option<Special> {
    let mode = m.mode.unwrap_or(0);
    match m.nlink {
        _ if mode & 0o4000 != 0 => Some(Special::SetUid),
        _ if mode & 0o2000 != 0 => Some(Special::SetGid),
        _ if mode & 0o1000 != 0 => Some(Special::Sticky),
        Some(n) if n >= 2 => Some(Special::Links(n - 1)),
        _ => None,
    }
}

/// The stage's output.
pub struct Stage<'s> {
    pub out: &'s mut Output,
    pub ctx: &'s RunCtx,
    /// The data is only checked.
    pub discard: bool,
}

impl std::fmt::Debug for Stage<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Stage(discard: {})", self.discard)
    }
}

impl Target for Stage<'_> {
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

/// A new file.
#[derive(Debug)]
pub struct ToFile<'s, 'f> {
    pub p: &'s mut Partial<'f>,
    pub ctx: &'s RunCtx,
}

impl Target for ToFile<'_, '_> {
    fn put(&mut self, b: &[u8]) -> Result<(), Stop> {
        if self.ctx.cancelled() {
            return Err(Stop::Cancelled);
        }
        self.p.write(b).map_err(Stop::Write)
    }
}

/// The output is complete: gives it its attributes and closes it. The errors of the
/// attributes come back; they do not matter to every program.
pub fn settle(p: Partial<'_>, at: &Attributes, sync: bool) -> io::Result<Vec<io::Error>> {
    let errors = p.take_over(at);
    p.finish(sync)?;
    Ok(errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_protects_a_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a");
        std::fs::write(&p, "x").unwrap();
        let m = |mode: u32, nlink: u64| FileMeta {
            mode: Some(mode),
            nlink: Some(nlink),
            ..gvnix_sys::sys().metadata(&p, true).unwrap()
        };
        for (mode, n, want) in [
            (0o644, 1, None),
            (0o4755, 3, Some(Special::SetUid)),
            (0o6755, 1, Some(Special::SetUid)),
            (0o2755, 1, Some(Special::SetGid)),
            (0o1644, 2, Some(Special::Sticky)),
            (0o644, 3, Some(Special::Links(2))),
        ] {
            assert_eq!(special(&m(mode, n)), want, "{mode:o} {n}");
        }
    }
}
