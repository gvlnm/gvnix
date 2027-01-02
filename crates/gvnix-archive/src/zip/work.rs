//! What `zip` and `unzip` share: messages and the status, and the archive as a file that can
//! be read at any place.

use super::format::ReadSeek;
use super::text::name;
use gvnix_applet_api::fs::{AuthFs, ReadHandle, WriteHandle};
use gvnix_applet_api::prelude::*;
use gvnix_compress::frame::{CHUNK, StageReader};
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};

/// An input up to this size stays in memory.
const IN_MEMORY: usize = 8 << 20;

/// The invocation ends here.
#[derive(Debug)]
pub(super) enum Halt {
    /// An error was told; the status.
    Fatal(u8),
    /// Nobody reads the output.
    Closed,
    Cancelled,
}

/// One invocation.
pub(super) struct Run<'a> {
    pub ctx: &'a RunCtx,
    pub io: &'a mut StageIo,
    /// The status so far: the highest counts.
    pub code: u8,
    /// Messages on the way go to standard error: the output has something else.
    pub aside: bool,
}

impl<'a> Run<'a> {
    pub fn new(ctx: &'a RunCtx, io: &'a mut StageIo) -> Run<'a> {
        Run {
            ctx,
            io,
            code: 0,
            aside: false,
        }
    }

    pub fn at_least(&mut self, code: u8) {
        self.code = self.code.max(code);
    }

    /// An error record: `who: text`.
    pub fn say(
        &mut self,
        who: &'static str,
        text: String,
        path: Option<&[u8]>,
        e: Option<&io::Error>,
    ) {
        let _ = self.io.out().flush();
        let mut r = ErrRecord::new(who, text);
        if let Some(p) = path {
            r = r.path(Path::new(&gvnix_compress::opts::os_from_bytes(p)));
        }
        if let Some(e) = e {
            r.errno = gvnix_sys::errno_name(e).map(str::to_string);
            r.code = e.raw_os_error().map(i64::from);
        }
        self.io.err_record(r);
    }

    /// A line on standard error that sets no status by itself.
    pub fn remark(&mut self, text: &str) {
        let _ = self.io.out().flush();
        let _ = self.io.err().line(text.as_bytes());
        let _ = self.io.err().flush();
    }

    /// Part of the output for people.
    pub fn print(&mut self, b: &[u8]) -> Result<(), Halt> {
        if self.aside {
            let _ = self.io.err().bytes(b);
            return Ok(());
        }
        self.out(b)
    }

    pub fn out(&mut self, b: &[u8]) -> Result<(), Halt> {
        match self.io.out().bytes(b) {
            Flow::Stop => Err(Halt::Closed),
            _ => Ok(()),
        }
    }

    pub fn alive(&self) -> Result<(), Halt> {
        if self.ctx.cancelled() {
            return Err(Halt::Cancelled);
        }
        Ok(())
    }

    /// The status of the whole run.
    pub fn status(&mut self, r: Result<(), Halt>) -> Status {
        match r {
            Ok(()) | Err(Halt::Closed) => Status::code(self.code),
            Err(Halt::Fatal(c)) => Status::code(c.max(self.code)),
            Err(Halt::Cancelled) => match self.ctx.stop_signal() {
                Some(s) => Status::code(128 + s as u8),
                None => Status::cancelled(),
            },
        }
    }

    /// The stage input, for reading it once.
    pub fn stage_input(&mut self) -> Stage {
        let mut i = std::mem::replace(self.io.input(0), Input::empty());
        self.ctx.end_waiting_reads(&mut i);
        Stage(i)
    }

    /// The stage input as an archive: its index is at the end, so it is stored first. What is
    /// small stays in memory, the rest goes to a temporary file without a name.
    pub fn stored_input(&mut self, limit: u64) -> Result<Archive, Spool> {
        let mut r = self.stage_input();
        let mut v = Vec::new();
        let mut buf = vec![0; CHUNK];
        let mut file: Option<Temp> = None;
        let mut n = 0_u64;
        loop {
            if self.ctx.cancelled() {
                return Err(Spool::Cancelled);
            }
            let k = match r.read(&mut buf) {
                Ok(0) => break,
                Ok(k) => k,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) if self.ctx.cancelled() => return Err(Spool::Cancelled),
                Err(e) => return Err(Spool::Read(e)),
            };
            n += k as u64;
            if n > limit {
                return Err(Spool::Large);
            }
            if file.is_none() && v.len() + k > IN_MEMORY {
                let mut t = Temp::new(self.ctx).map_err(Spool::Write)?;
                t.w.write_all(&v).map_err(Spool::Write)?;
                v = Vec::new();
                file = Some(t);
            }
            match &mut file {
                Some(t) => t.w.write_all(&buf[..k]).map_err(Spool::Write)?,
                None => v.extend_from_slice(&buf[..k]),
            }
        }
        Ok(match file {
            Some(t) => Archive::Temp(t),
            None => Archive::Memory(Cursor::new(v)),
        })
    }

    /// Opens an archive that is a file.
    pub fn open(&self, p: &Path) -> io::Result<(Archive, FileMeta)> {
        let f = self.ctx.fs().open_read(p)?;
        let m = f.metadata()?;
        match m.kind {
            FileKind::File => Ok((Archive::File(f), m)),
            FileKind::Dir => Err(io::ErrorKind::IsADirectory.into()),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a file; an archive from a pipe is read with - as its name",
            )),
        }
    }
}

/// Why an input could not be stored.
pub(super) enum Spool {
    Large,
    Read(io::Error),
    Write(io::Error),
    Cancelled,
}

pub(super) struct Stage(Input);

impl Read for Stage {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        StageReader(self.0.chunks()).read(b)
    }
}

/// A temporary file. Where the system has none without a name, it is removed at the end.
pub(super) struct Temp {
    w: WriteHandle,
    r: ReadHandle,
    named: Option<(AuthFs, PathBuf)>,
}

impl Temp {
    fn new(ctx: &RunCtx) -> io::Result<Temp> {
        let fs = ctx.fs();
        if let Some((w, r)) = fs.create_unnamed(ctx.tmp_dir(), 0o600)? {
            return Ok(Temp { w, r, named: None });
        }
        let p = ctx
            .tmp_dir()
            .join(format!("gvnix-unzip-{:016x}", ctx.secure_u64()?));
        let w = fs.open_write(
            &p,
            WriteOpts {
                create: true,
                exclusive: true,
                mode: Some(0o600),
                ..WriteOpts::default()
            },
        )?;
        let r = fs.open_read(&p)?;
        Ok(Temp {
            w,
            r,
            named: Some((fs.clone(), p)),
        })
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if let Some((fs, p)) = &self.named {
            let _ = fs.remove_file(p);
        }
    }
}

/// An archive that can be read at any place.
pub(super) enum Archive {
    File(ReadHandle),
    Memory(Cursor<Vec<u8>>),
    Temp(Temp),
}

impl Archive {
    fn inner(&mut self) -> &mut dyn ReadSeek {
        match self {
            Archive::File(f) => f,
            Archive::Memory(c) => c,
            Archive::Temp(t) => &mut t.r,
        }
    }
}

impl Read for Archive {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.inner().read(b)
    }
}

impl Seek for Archive {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
        self.inner().seek(p)
    }
}

/// `NAME: reason` for messages.
pub(super) fn about(p: &OsStr, e: &io::Error) -> String {
    format!("{}: {}", name(p.as_encoded_bytes()), error_text(e))
}
