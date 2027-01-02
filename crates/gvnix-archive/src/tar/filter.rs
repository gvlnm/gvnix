//! The compression around an archive. A codec pushes and pulls by itself, as the archive does,
//! so it works on a thread of its own, a few pieces ahead. The files stay with the caller: the
//! codec asks for packed bytes and gets them, so nothing but bytes crosses over.

use super::reader::Pull;
use gvnix_compress::frame::{CHUNK, Source, Stop, Target};
use gvnix_compress::{bzip2, gzip, xz, zstd};
use std::io::{self, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::thread::JoinHandle;

/// Pieces between the two threads.
const AHEAD: usize = 4;
/// The most memory for unpacking `.xz` and `.zst`: what an archive asks for is not trusted.
const XZ_LIMIT: u64 = 1 << 30;
const ZSTD_LIMIT: u64 = 128 << 20;

/// How an archive is packed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Gzip,
    Bzip2,
    Xz,
    Zstd,
}

impl Method {
    /// By the ending of the archive's name (`-a`).
    pub fn of_name(name: &[u8]) -> Result<Option<Method>, &'static str> {
        let is = |l: &[&str]| l.iter().any(|s| name.ends_with(s.as_bytes()));
        Ok(Some(match () {
            () if is(&[".gz", ".tgz", ".taz"]) => Method::Gzip,
            () if is(&[".bz2", ".tbz", ".tbz2", ".tz2"]) => Method::Bzip2,
            () if is(&[".xz", ".txz"]) => Method::Xz,
            () if is(&[".zst", ".tzst"]) => Method::Zstd,
            () if is(&[".lz"]) => return Err("lzip"),
            () if is(&[".lzma", ".tlz"]) => return Err("lzma"),
            () if is(&[".lzo"]) => return Err("lzop"),
            () if is(&[".Z", ".taZ"]) => return Err("compress"),
            () => return Ok(None),
        }))
    }

    /// By the first bytes of the archive. An error is a format gvnix does not unpack.
    pub fn of_magic(b: &[u8]) -> Result<Option<Method>, &'static str> {
        Ok(Some(match b {
            [0x1f, 0x8b, ..] => Method::Gzip,
            [b'B', b'Z', b'h', b'1'..=b'9', 0x31 | 0x17, ..] => Method::Bzip2,
            [0xfd, b'7', b'z', b'X', b'Z', 0, ..] => Method::Xz,
            [0x28, 0xb5, 0x2f, 0xfd, ..] => Method::Zstd,
            [0x1f, 0x9d, ..] => return Err("compress"),
            [b'L', b'Z', b'I', b'P', ..] => return Err("lzip"),
            [0x89, b'L', b'Z', b'O', ..] => return Err("lzop"),
            [0x5d, 0, 0, ..] => return Err("lzma"),
            _ => return Ok(None),
        }))
    }

    pub fn name(self) -> &'static str {
        match self {
            Method::Gzip => "gzip",
            Method::Bzip2 => "bzip2",
            Method::Xz => "xz",
            Method::Zstd => "zstd",
        }
    }
}

/// From the codec to the archive.
enum Msg {
    /// It wants more packed bytes.
    Ask,
    Data(Vec<u8>),
    Done(Result<(), String>),
}

/// The codec's side of the pieces it reads.
struct Given {
    from: Receiver<Vec<u8>>,
    ask: Option<SyncSender<Msg>>,
    piece: Vec<u8>,
    at: usize,
}

impl Read for Given {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.at == self.piece.len() {
            // no sender any more: the end of the data
            self.piece = self.from.recv().unwrap_or_default();
            self.at = 0;
            if let Some(a) = &self.ask
                && !self.piece.is_empty()
            {
                let _ = a.send(Msg::Ask);
            }
        }
        let n = b.len().min(self.piece.len() - self.at);
        b[..n].copy_from_slice(&self.piece[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// The codec's side of what it writes. Nobody takes it any more: the codec stops.
enum Taken {
    Few(SyncSender<Msg>),
    All(Sender<Msg>, Arc<AtomicBool>),
}

impl Target for Taken {
    fn put(&mut self, b: &[u8]) -> Result<(), Stop> {
        if let Taken::All(_, gone) = self
            && gone.load(Ordering::Relaxed)
        {
            return Err(Stop::Closed);
        }
        for piece in b.chunks(CHUNK) {
            let m = Msg::Data(piece.to_vec());
            let sent = match self {
                Taken::Few(s) => s.send(m),
                Taken::All(s, _) => s.send(m),
            };
            sent.map_err(|_| Stop::Closed)?;
        }
        Ok(())
    }
}

impl gzip::Unpack for Taken {
    fn begin(&mut self, _: &gzip::Decoded) -> Result<(), Stop> {
        Ok(())
    }
}

fn unpack(m: Method, src: &mut Source<'_>, t: &mut Taken) -> Result<(), String> {
    let name = m.name();
    let not = || format!("not in {name} format");
    let ends = || format!("{name}: unexpected end of the data");
    let damaged = || format!("{name}: the data is damaged");
    match m {
        Method::Gzip => match gzip::decode(src, t, &gzip::DecodeOpts::default()).end {
            gzip::End::Failed(f) => match f {
                gzip::Fail::Stop(_) => Ok(()),
                gzip::Fail::Read(e) => Err(e.to_string()),
                gzip::Fail::Refused { message, .. } | gzip::Fail::Broken(message) => {
                    Err(format!("{name}: {message}"))
                }
                gzip::Fail::Mismatch(what) => Err(format!("{name}: {}", what.join(", "))),
            },
            // zeros or other bytes after the last member
            _ => Ok(()),
        },
        Method::Bzip2 => match bzip2::decode(src, t, false, false).1 {
            Ok(()) | Err(bzip2::Fail::Garbage | bzip2::Fail::Stop(_)) => Ok(()),
            Err(bzip2::Fail::Magic) => Err(not()),
            Err(bzip2::Fail::Ends) => Err(ends()),
            Err(bzip2::Fail::Data) => Err(damaged()),
            Err(bzip2::Fail::Read(e)) => Err(e.to_string()),
        },
        Method::Xz => {
            let o = xz::Unpack {
                format: xz::Format::Auto,
                limit: Some(XZ_LIMIT),
                single: false,
                copy: false,
            };
            match xz::Decoder::start(src, &o).and_then(|d| d.run(src, t).1) {
                Ok(()) | Err(xz::Fail::Stop(_)) => Ok(()),
                Err(xz::Fail::Format) => Err(not()),
                Err(xz::Fail::Memory(n)) => Err(format!(
                    "xz: unpacking needs {} MiB of memory, more than the limit of {}",
                    n >> 20,
                    XZ_LIMIT >> 20
                )),
                Err(xz::Fail::Options) => Err("xz: it has options that are not supported".into()),
                Err(xz::Fail::Data) => Err(damaged()),
                Err(xz::Fail::Ends) => Err(ends()),
                Err(xz::Fail::Read(e)) => Err(e.to_string()),
            }
        }
        Method::Zstd => {
            let o = zstd::Unpack {
                limit: ZSTD_LIMIT,
                copy: false,
            };
            match zstd::Decoder::start(src, &o).and_then(|d| d.run(src, t).1) {
                Ok(()) | Err(zstd::Fail::Stop(_)) => Ok(()),
                Err(zstd::Fail::Empty | zstd::Fail::Ends | zstd::Fail::Short) => Err(ends()),
                Err(zstd::Fail::Format | zstd::Fail::Foreign(_)) => Err(not()),
                Err(zstd::Fail::Window(n)) => Err(format!(
                    "zstd: unpacking needs a window of {} MiB, more than the limit of {}",
                    n >> 20,
                    ZSTD_LIMIT >> 20
                )),
                Err(zstd::Fail::Library(t)) => Err(format!("zstd: {t}")),
                Err(zstd::Fail::Changed) => Err(damaged()),
                Err(zstd::Fail::Read(e)) => Err(e.to_string()),
            }
        }
    }
}

fn pack(m: Method, src: &mut Source<'_>, t: &mut Taken, gone: &AtomicBool) -> Result<(), String> {
    match m {
        Method::Gzip => {
            let o = gzip::EncodeOpts {
                level: 6,
                stamp: 0,
                name: None,
            };
            gzip::encode(src, t, &o)
                .map(drop)
                .map_err(|e| format!("gzip: {e:?}"))
        }
        Method::Bzip2 => bzip2::encode(src, t, 9, 30)
            .map(drop)
            .map_err(|e| format!("bzip2: {e:?}")),
        Method::Xz => {
            let s = xz::Settings {
                lzma: xz::preset(6, false),
                old: false,
                check: xz::CheckType::Crc64,
                block: None,
                threads: None,
            };
            xz::encode(src, t, &s, &|| gone.load(Ordering::Relaxed))
                .map(drop)
                .map_err(|e| format!("xz: {e:?}"))
        }
        Method::Zstd => {
            let s = zstd::Settings {
                level: 3,
                check: true,
                content_size: true,
                ..zstd::Settings::default()
            };
            zstd::encode(src, t, &s, &|| gone.load(Ordering::Relaxed))
                .map(drop)
                .map_err(|e| format!("zstd: {e:?}"))
        }
    }
}

/// A packed archive, unpacked while it is read.
pub struct Unpacked<'a> {
    raw: &'a mut dyn Pull,
    /// `None` once the packed bytes have ended.
    give: Option<Sender<Vec<u8>>>,
    from: Option<Receiver<Msg>>,
    piece: Vec<u8>,
    at: usize,
    done: bool,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Unpacked<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unpacked")
    }
}

impl<'a> Unpacked<'a> {
    pub fn new(m: Method, raw: &'a mut dyn Pull) -> io::Result<Unpacked<'a>> {
        let (give, packed) = channel();
        let (to, from) = sync_channel(AHEAD);
        let thread = std::thread::Builder::new()
            .name(format!("tar-{}", m.name()))
            .spawn(move || {
                let _ = to.send(Msg::Ask);
                let mut r = Given {
                    from: packed,
                    ask: Some(to.clone()),
                    piece: Vec::new(),
                    at: 0,
                };
                let end = unpack(m, &mut Source::new(&mut r), &mut Taken::Few(to.clone()));
                let _ = to.send(Msg::Done(end));
            })?;
        Ok(Unpacked {
            raw,
            give: Some(give),
            from: Some(from),
            piece: Vec::new(),
            at: 0,
            done: false,
            thread: Some(thread),
        })
    }

    fn feed(&mut self) -> io::Result<()> {
        let Some(give) = &self.give else {
            return Ok(());
        };
        let mut b = vec![0; CHUNK];
        let n = loop {
            match self.raw.pull(&mut b) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                r => break r?,
            }
        };
        b.truncate(n);
        if n == 0 || give.send(b).is_err() {
            self.give = None;
        }
        Ok(())
    }
}

impl Pull for Unpacked<'_> {
    fn pull(&mut self, b: &mut [u8]) -> io::Result<usize> {
        while self.at == self.piece.len() && !self.done {
            match self.from.as_ref().and_then(|f| f.recv().ok()) {
                Some(Msg::Ask) => self.feed()?,
                Some(Msg::Data(v)) => (self.piece, self.at) = (v, 0),
                Some(Msg::Done(r)) => {
                    self.done = true;
                    r.map_err(io::Error::other)?;
                }
                None => {
                    self.done = true;
                    return Err(io::Error::other("unpacking stopped"));
                }
            }
        }
        let n = b.len().min(self.piece.len() - self.at);
        b[..n].copy_from_slice(&self.piece[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl Drop for Unpacked<'_> {
    fn drop(&mut self) {
        // both ends go first, so the codec finds nobody and stops
        (self.give, self.from) = (None, None);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Packs an archive while it is written.
pub struct Packer {
    give: Option<SyncSender<Vec<u8>>>,
    from: Receiver<Msg>,
    gone: Arc<AtomicBool>,
    piece: Vec<u8>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Packer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Packer")
    }
}

impl Packer {
    pub fn new(m: Method) -> io::Result<Packer> {
        let (give, plain) = sync_channel(AHEAD);
        // not limited: the codec must not wait for the caller, who may be waiting for it. What
        // is in it is no more than what was packed since the caller last looked.
        let (to, from) = channel();
        let gone = Arc::new(AtomicBool::new(false));
        let flag = gone.clone();
        let thread = std::thread::Builder::new()
            .name(format!("tar-{}", m.name()))
            .spawn(move || {
                let mut r = Given {
                    from: plain,
                    ask: None,
                    piece: Vec::new(),
                    at: 0,
                };
                let mut t = Taken::All(to.clone(), flag.clone());
                let end = pack(m, &mut Source::new(&mut r), &mut t, &flag);
                let _ = to.send(Msg::Done(end));
            })?;
        Ok(Packer {
            give: Some(give),
            from,
            gone,
            piece: Vec::with_capacity(CHUNK),
            thread: Some(thread),
        })
    }

    /// Takes bytes of the archive; `out` gets what is packed by now.
    pub fn write(
        &mut self,
        mut b: &[u8],
        out: &mut dyn FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        while !b.is_empty() {
            let n = b.len().min(CHUNK - self.piece.len());
            self.piece.extend_from_slice(&b[..n]);
            b = &b[n..];
            if self.piece.len() == CHUNK {
                let p = std::mem::replace(&mut self.piece, Vec::with_capacity(CHUNK));
                // without a taker it has ended, and says why below
                let _ = self.give.as_ref().map(|g| g.send(p));
                while let Ok(m) = self.from.try_recv() {
                    take(m, out)?;
                }
            }
        }
        Ok(())
    }

    /// The archive is complete.
    pub fn finish(mut self, out: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
        let p = std::mem::take(&mut self.piece);
        if !p.is_empty() {
            let _ = self.give.as_ref().map(|g| g.send(p));
        }
        self.give = None;
        loop {
            match self.from.recv() {
                Ok(m) => {
                    if take(m, out)? {
                        return Ok(());
                    }
                }
                Err(_) => return Err(io::Error::other("packing stopped")),
            }
        }
    }
}

/// True: that was all.
fn take(m: Msg, out: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<bool> {
    match m {
        Msg::Ask => Ok(false),
        Msg::Data(v) => out(&v).map(|()| false),
        Msg::Done(r) => r.map(|()| true).map_err(io::Error::other),
    }
}

impl Drop for Packer {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::Relaxed);
        self.give = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Method; 4] = [Method::Gzip, Method::Bzip2, Method::Xz, Method::Zstd];

    fn packed(m: Method, b: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |p: &[u8]| {
            out.extend_from_slice(p);
            Ok(())
        };
        let mut p = Packer::new(m).unwrap();
        for c in b.chunks(1000) {
            p.write(c, &mut put).unwrap();
        }
        p.finish(&mut put).unwrap();
        out
    }

    fn read(m: Method, mut b: &[u8]) -> io::Result<Vec<u8>> {
        let mut u = Unpacked::new(m, &mut b)?;
        let mut v = Vec::new();
        let mut c = vec![0; 7000];
        loop {
            match u.pull(&mut c)? {
                0 => return Ok(v),
                n => v.extend_from_slice(&c[..n]),
            }
        }
    }

    fn text() -> Vec<u8> {
        (0..150_000u32)
            .flat_map(|i| i.wrapping_mul(i).to_le_bytes())
            .collect()
    }

    #[test]
    fn there_and_back() {
        for m in ALL {
            for b in [&b""[..], b"x", &text()] {
                let p = packed(m, b);
                assert_eq!(Method::of_magic(&p), Ok(Some(m)));
                assert!(read(m, &p).unwrap() == b, "{m:?} {}", b.len());
            }
        }
    }

    #[test]
    fn broken_data_is_an_error() {
        for m in ALL {
            let p = packed(m, &text());
            assert!(read(m, &p[..p.len() / 2]).is_err(), "{m:?}");
            assert!(read(m, b"no such data at all").is_err(), "{m:?}");
        }
    }

    #[test]
    fn leaving_early_ends_the_thread() {
        for m in ALL {
            let p = packed(m, &text());
            let mut src = &p[..];
            let mut u = Unpacked::new(m, &mut src).unwrap();
            assert!(u.pull(&mut [0; 10]).unwrap() > 0);
            drop(u);
            let mut w = Packer::new(m).unwrap();
            w.write(&text(), &mut |_| Ok(())).unwrap();
            drop(w);
            let mut w = Packer::new(m).unwrap();
            let mut full = |_: &[u8]| Err(io::Error::other("full"));
            let _ = w.write(&text(), &mut full);
            assert!(w.finish(&mut full).is_err());
        }
    }

    #[test]
    fn methods_by_name() {
        assert_eq!(Method::of_name(b"a.tar.gz"), Ok(Some(Method::Gzip)));
        assert_eq!(Method::of_name(b"a.tzst"), Ok(Some(Method::Zstd)));
        assert_eq!(Method::of_name(b"a.tar"), Ok(None));
        assert_eq!(Method::of_name(b"a.tar.lz"), Err("lzip"));
    }
}
