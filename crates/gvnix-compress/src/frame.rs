//! Reading and writing around a codec.

use gvnix_applet_api::fs::{AuthFs, WriteHandle};
use gvnix_applet_api::prelude::*;
use std::io::{self, Read};

/// The size of every buffer here.
pub const CHUNK: usize = 64 * 1024;

/// Why writing ended before the data did.
#[derive(Debug)]
pub enum Stop {
    /// The reader of our output is gone; the core reports it.
    Closed,
    /// The run was cancelled, or a signal asks it to end.
    Cancelled,
    /// This file is not to be written. Whoever said so has reported why.
    Skip,
    /// The output file does not take the data.
    Write(io::Error),
}

/// Where a codec writes.
pub trait Target {
    /// Writes `b`. An empty one only asks whether to go on: a codec that reads much and writes
    /// little asks with every piece it has read.
    fn put(&mut self, b: &[u8]) -> Result<(), Stop>;
}

/// Compressed or plain input, buffered, with a count of the bytes read.
pub struct Source<'a> {
    r: &'a mut dyn Read,
    buf: Vec<u8>,
    pos: usize,
    end: usize,
    eof: bool,
    /// Bytes read so far, those still in the buffer included.
    pub total: u64,
}

impl std::fmt::Debug for Source<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Source({} read)", self.total)
    }
}

impl<'a> Source<'a> {
    pub fn new(r: &'a mut dyn Read) -> Source<'a> {
        Source {
            r,
            buf: vec![0; CHUNK],
            pos: 0,
            end: 0,
            eof: false,
            total: 0,
        }
    }

    /// What is buffered, after a read if that is nothing. Empty at the end of the input.
    pub fn fill(&mut self) -> io::Result<&[u8]> {
        while self.pos == self.end && !self.eof {
            match self.r.read(&mut self.buf) {
                Ok(n) => {
                    (self.pos, self.end) = (0, n);
                    self.eof = n == 0;
                    self.total += n as u64;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(&self.buf[self.pos..self.end])
    }

    pub fn consume(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.end);
    }

    pub fn byte(&mut self) -> io::Result<Option<u8>> {
        let b = self.fill()?.first().copied();
        if b.is_some() {
            self.pos += 1;
        }
        Ok(b)
    }

    /// How many of the bytes read are still in the buffer.
    pub fn left(&self) -> usize {
        self.end - self.pos
    }

    pub fn at_end(&mut self) -> io::Result<bool> {
        Ok(self.fill()?.is_empty())
    }
}

/// The stage input as a reader.
pub struct StageReader<'a>(pub gvnix_applet_api::ChunkIter<'a>);

impl Read for StageReader<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self.0.next_chunk_max(b.len()) {
            None => Ok(0),
            Some(Err(e)) => Err(e),
            Some(Ok(c)) => {
                b[..c.len()].copy_from_slice(c);
                Ok(c.len())
            }
        }
    }
}

/// An output file that is not finished: it is removed when it is dropped before
/// [`Partial::finish`].
pub struct Partial<'a> {
    /// It was made here; a device or a pipe was not, and is not removed.
    new: bool,
    w: Option<WriteHandle>,
    fs: &'a AuthFs,
    dir: Option<&'a DirHandle>,
    path: PathBuf,
}

impl std::fmt::Debug for Partial<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Partial({})", self.path.display())
    }
}

/// What the finished file takes over from the file it was made from.
#[derive(Clone, Debug)]
pub struct Attributes {
    pub mode: Option<u32>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub atime: Option<i64>,
    pub mtime: Option<i64>,
}

impl Attributes {
    pub fn of(m: &FileMeta) -> Attributes {
        Attributes {
            // never the set-user-ID, set-group-ID and sticky bits
            mode: m.mode.map(|m| m & 0o777),
            uid: m.uid,
            gid: m.gid,
            atime: m.atime,
            mtime: m.mtime,
        }
    }
}

/// The mode when the file could not get its source's group: its own group, another one, gets
/// no more than everybody, and everybody no more than the old group had. xz does this; gzip
/// gives the other group the rights of the old one.
fn mode_for_another_group(m: u32) -> u32 {
    let both = (m >> 3) & m & 0o7;
    (m & 0o700) | (both << 3) | both
}

impl<'a> Partial<'a> {
    /// Creates `path`, which must not exist: a link there is not followed. `private`: only its
    /// owner can read it.
    pub fn create(
        fs: &'a AuthFs,
        dir: Option<&'a DirHandle>,
        path: &Path,
        private: bool,
    ) -> io::Result<Partial<'a>> {
        let w = fs.at(dir, path).open_write(WriteOpts {
            create: true,
            exclusive: true,
            mode: private.then_some(0o600),
            ..WriteOpts::default()
        })?;
        Ok(Partial {
            new: true,
            w: Some(w),
            fs,
            dir,
            path: path.to_path_buf(),
        })
    }

    /// Opens the device or the pipe `path`. Nothing is cut off: when a file has taken the name
    /// meanwhile, it stays as it is, and this is an error.
    pub fn existing(
        fs: &'a AuthFs,
        dir: Option<&'a DirHandle>,
        path: &Path,
    ) -> io::Result<Partial<'a>> {
        let w = fs.at(dir, path).open_write(WriteOpts::default())?;
        if w.metadata()?.kind == FileKind::File {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        Ok(Partial {
            new: false,
            w: Some(w),
            fs,
            dir,
            path: path.to_path_buf(),
        })
    }

    /// Whether it is a file made here.
    pub fn is_new(&self) -> bool {
        self.new
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn write(&mut self, b: &[u8]) -> io::Result<()> {
        match &mut self.w {
            Some(w) => w.write_all(b),
            None => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
        }
    }

    /// Gives the file the times, group, mode and owner of its source, in this order: the mode
    /// must not open the file to a group it does not get, and only the last step gives it
    /// away. The errors are those of the times and of the mode; an owner who cannot be set
    /// is none, as in gzip.
    pub fn take_over(&self, a: &Attributes) -> Vec<io::Error> {
        let Some(w) = &self.w else {
            return Vec::new();
        };
        let mut errors = Vec::new();
        errors.extend(w.set_times(a.atime, a.mtime).err());
        let group = a.gid.is_none() || w.set_owner(None, a.gid).is_ok();
        if let Some(m) = a.mode {
            let m = if group { m } else { mode_for_another_group(m) };
            errors.extend(w.set_mode(m).err());
        }
        if a.uid.is_some() {
            let _ = w.set_owner(a.uid, None);
        }
        errors
    }

    /// Everything is written: flushes to the disk when asked, closes, and keeps the file.
    pub fn finish(mut self, sync: bool) -> io::Result<()> {
        if let Some(w) = self.w.take() {
            let r = if sync { w.sync() } else { Ok(()) }.and_then(|()| w.close());
            if let Err(e) = r {
                self.remove();
                return Err(e);
            }
        }
        Ok(())
    }

    fn remove(&self) {
        if !self.new {
            return;
        }
        let _ = self.fs.at(self.dir, &self.path).remove_file();
    }
}

impl Drop for Partial<'_> {
    fn drop(&mut self) {
        if let Some(w) = self.w.take() {
            // closed first: Windows does not remove an open file
            drop(w);
            self.remove();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Slow<'a>(&'a [u8]);
    impl Read for Slow<'_> {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            let n = self.0.len().min(3).min(b.len());
            b[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    #[test]
    fn another_group_gets_no_rights_of_the_old_one() {
        for (m, want) in [
            (0o640, 0o600),
            (0o664, 0o644),
            (0o644, 0o644),
            (0o604, 0o600),
            (0o755, 0o755),
        ] {
            assert_eq!(mode_for_another_group(m), want, "{m:o}");
        }
    }

    #[test]
    fn a_source_counts_and_ends() {
        let mut r = Slow(b"abcdefg");
        let mut s = Source::new(&mut r);
        assert_eq!(s.byte().unwrap(), Some(b'a'));
        assert_eq!(s.fill().unwrap(), b"bc");
        s.consume(2);
        assert!(!s.at_end().unwrap());
        s.consume(99);
        assert_eq!(s.byte().unwrap(), Some(b'g'));
        assert!(s.at_end().unwrap());
        assert_eq!((s.byte().unwrap(), s.total), (None, 7));
    }
}
