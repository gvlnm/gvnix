//! Packing and unpacking on the way, for ports: a writer and a reader around the crates'
//! own streams. What is packed already is not packed again, and what is not packed is read
//! as it is, by the first bytes.

use gvnix_applet_api::Committing;
pub use gvnix_ports::Packing;
use gvnix_ports::Unpacking;
use std::io::{self, BufRead, Read, Write};

/// The most bytes that [`packed_as`] looks at.
const LOOK: usize = 10;
/// The memory for unpacking `.xz`: every preset needs less, a made-up header may ask for 4 GiB.
const XZ_MEMORY_KB: u32 = 256 * 1024;

/// Whether zstd is in this build (it is C: Linux always, elsewhere with `desktop`).
pub const ZSTD: bool = cfg!(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
));

/// The format that `b`, the first bytes of a stream, belong to.
pub fn packed_as(b: &[u8]) -> Option<Packing> {
    let bzip2 = |b: &[u8]| {
        b.starts_with(b"BZh")
            && b.get(3).is_some_and(|l| (b'1'..=b'9').contains(l))
            && matches!(
                b.get(4..10),
                Some([0x31, 0x41, 0x59, 0x26, 0x53, 0x59] | [0x17, 0x72, 0x45, 0x38, 0x50, 0x90])
            )
    };
    if b.starts_with(&[0x1f, 0x8b, 8]) {
        Some(Packing::Gzip)
    } else if b.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Some(Packing::Zstd)
    } else if b.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]) {
        Some(Packing::Xz)
    } else if bzip2(b) {
        Some(Packing::Bzip2)
    } else {
        None
    }
}

/// An encoder that gives its writer back at the end.
trait End<W>: Write + Send {
    fn end(self: Box<Self>) -> io::Result<W>;
}
impl<W: Write + Send> End<W> for flate2::write::GzEncoder<W> {
    fn end(self: Box<Self>) -> io::Result<W> {
        self.finish()
    }
}
impl<W: Write + Send> End<W> for bzip2::write::BzEncoder<W> {
    fn end(self: Box<Self>) -> io::Result<W> {
        self.finish()
    }
}
impl<W: Write + Send> End<W> for lzma_rust2::XzWriter<W> {
    fn end(self: Box<Self>) -> io::Result<W> {
        self.finish()
    }
}
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
impl<W: Write + Send> End<W> for zstd::stream::write::Encoder<'static, W> {
    fn end(self: Box<Self>) -> io::Result<W> {
        self.finish()
    }
}

/// An encoder with the level its command has without options.
fn encoder<W: Write + Send + 'static>(p: Packing, w: W) -> io::Result<Box<dyn End<W>>> {
    Ok(match p {
        Packing::Gzip => Box::new(flate2::write::GzEncoder::new(
            w,
            flate2::Compression::new(6),
        )),
        Packing::Bzip2 => Box::new(bzip2::write::BzEncoder::new(w, bzip2::Compression::new(9))),
        Packing::Xz => Box::new(lzma_rust2::XzWriter::new(
            w,
            lzma_rust2::XzOptions::with_preset(6),
        )?),
        #[cfg(any(
            target_os = "linux",
            all(any(target_os = "macos", windows), feature = "desktop")
        ))]
        Packing::Zstd => {
            let mut z = zstd::stream::write::Encoder::new(w, 3)?;
            z.include_checksum(true)?;
            Box::new(z)
        }
        #[cfg(not(any(
            target_os = "linux",
            all(any(target_os = "macos", windows), feature = "desktop")
        )))]
        Packing::Zstd => return Err(no_zstd()),
    })
}

#[cfg(not(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
)))]
fn no_zstd() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "zstd is not in this build of gvnix (gzip, bzip2 and xz are)",
    )
}

/// Where the packed bytes go, and when they count.
type Out = Box<dyn Committing>;

enum State {
    /// The first bytes, until it is known whether they are packed already.
    Look(Vec<u8>, Out),
    Packing(Box<dyn End<Out>>),
    AsIs(Out),
    Ended,
}

/// An output that packs what is written to it.
pub struct Packed {
    packing: Packing,
    state: State,
    /// What was written is worth keeping when the command fails: a file, not an object.
    keep: bool,
}

impl std::fmt::Debug for Packed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Packed({})", self.packing.name())
    }
}

impl Packed {
    /// `always`: also what is packed in this format already.
    pub fn new(packing: Packing, always: bool, keep: bool, out: Out) -> io::Result<Packed> {
        let state = match always {
            true => State::Packing(encoder(packing, out)?),
            false => State::Look(Vec::new(), out),
        };
        Ok(Packed {
            packing,
            state,
            keep,
        })
    }

    /// The first bytes are there (or all, if there are so few).
    fn decide(&mut self) -> io::Result<()> {
        let (head, mut out) = match std::mem::replace(&mut self.state, State::Ended) {
            State::Look(h, o) => (h, o),
            s => {
                self.state = s;
                return Ok(());
            }
        };
        if packed_as(&head) == Some(self.packing) {
            out.write_all(&head)?;
            self.state = State::AsIs(out);
        } else {
            let mut e = encoder(self.packing, out)?;
            e.write_all(&head)?;
            self.state = State::Packing(e);
        }
        Ok(())
    }

    fn end(&mut self) -> io::Result<()> {
        self.decide()?;
        match std::mem::replace(&mut self.state, State::Ended) {
            State::Packing(e) => e.end()?.commit(),
            State::AsIs(mut o) => o.commit(),
            State::Look(..) | State::Ended => Ok(()),
        }
    }
}

impl Write for Packed {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if let State::Look(head, _) = &mut self.state {
            let n = b.len().min(LOOK - head.len());
            head.extend_from_slice(&b[..n]);
            if head.len() == LOOK {
                self.decide()?;
            }
            return Ok(n);
        }
        match &mut self.state {
            State::Packing(e) => e.write(b),
            State::AsIs(o) => o.write(b),
            State::Look(..) | State::Ended => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    /// Nothing: a packed stream that is flushed often gets large.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Committing for Packed {
    fn commit(&mut self) -> io::Result<()> {
        self.end()
    }

    /// An object is dropped, which abandons it. A file keeps what was written, as after
    /// `> FILE`, and can be unpacked.
    fn abort(&mut self) {
        if self.keep {
            let _ = self.end();
        } else if let State::Look(_, mut o) | State::AsIs(mut o) =
            std::mem::replace(&mut self.state, State::Ended)
        {
            o.abort();
        }
    }
}

/// A plain writer as an output: there from the start, and kept.
pub struct Kept(pub Box<dyn Write + Send>);

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Kept")
    }
}
impl Write for Kept {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl Committing for Kept {
    fn commit(&mut self) -> io::Result<()> {
        self.0.flush()
    }
    fn abort(&mut self) {}
}

/// One stream of `p`, for archives that pack their members.
pub fn decoder<'r>(p: Packing, r: impl BufRead + 'r) -> io::Result<Box<dyn Read + 'r>> {
    Ok(match p {
        Packing::Gzip => Box::new(flate2::bufread::GzDecoder::new(r)),
        Packing::Bzip2 => Box::new(bzip2::bufread::BzDecoder::new(r)),
        Packing::Xz => Box::new(lzma_rust2::XzReader::new_mem_limit(r, false, XZ_MEMORY_KB)),
        #[cfg(any(
            target_os = "linux",
            all(any(target_os = "macos", windows), feature = "desktop")
        ))]
        Packing::Zstd => Box::new(zstd::stream::read::Decoder::with_buffer(r)?),
        #[cfg(not(any(
            target_os = "linux",
            all(any(target_os = "macos", windows), feature = "desktop")
        )))]
        Packing::Zstd => return Err(no_zstd()),
    })
}

type Input = Box<dyn Read + Send>;

/// An input that is unpacked.
pub struct Unpacked {
    how: Unpacking,
    /// Before the first read: reading may have to wait.
    raw: Option<Input>,
    r: Option<(Input, Option<Packing>)>,
}

impl std::fmt::Debug for Unpacked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Unpacked({:?})", self.how)
    }
}

impl Unpacked {
    pub fn new(how: Unpacking, r: Input) -> Unpacked {
        Unpacked {
            how,
            raw: Some(r),
            r: None,
        }
    }

    fn open(&self, mut r: Input) -> io::Result<(Input, Option<Packing>)> {
        let mut head = Vec::new();
        while head.len() < LOOK {
            let mut b = [0; LOOK];
            match r.read(&mut b[..LOOK - head.len()]) {
                Ok(0) => break,
                Ok(n) => head.extend_from_slice(&b[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        let found = packed_as(&head);
        let p = match self.how {
            Unpacking::Auto => found,
            Unpacking::None => None,
            Unpacking::As(p) if found == Some(p) => found,
            Unpacking::As(p) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("not in {} format", p.name()),
                ));
            }
        };
        let r = io::Cursor::new(head).chain(r);
        let r: Input = match p {
            None => Box::new(r),
            Some(Packing::Gzip) => Box::new(flate2::read::MultiGzDecoder::new(r)),
            Some(Packing::Bzip2) => Box::new(bzip2::read::MultiBzDecoder::new(r)),
            Some(Packing::Xz) => Box::new(lzma_rust2::XzReader::new_mem_limit(
                io::BufReader::with_capacity(crate::frame::CHUNK, r),
                true,
                XZ_MEMORY_KB,
            )),
            #[cfg(any(
                target_os = "linux",
                all(any(target_os = "macos", windows), feature = "desktop")
            ))]
            Some(Packing::Zstd) => Box::new(zstd::stream::read::Decoder::new(r)?),
            #[cfg(not(any(
                target_os = "linux",
                all(any(target_os = "macos", windows), feature = "desktop")
            )))]
            Some(Packing::Zstd) => return Err(no_zstd()),
        };
        Ok((r, p))
    }
}

impl Read for Unpacked {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if let Some(raw) = self.raw.take() {
            self.r = Some(self.open(raw)?);
        }
        let Some((r, p)) = &mut self.r else {
            return Ok(0);
        };
        match (r.read(b), p) {
            (Err(e), Some(p)) if e.kind() != io::ErrorKind::Interrupted => {
                // an error of the network keeps its own words
                let damaged = matches!(
                    e.kind(),
                    io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::InvalidData
                        | io::ErrorKind::InvalidInput
                        | io::ErrorKind::Other
                );
                Err(match damaged {
                    true => io::Error::new(e.kind(), format!("unpacking {}: {e}", p.name())),
                    false => e,
                })
            }
            (r, _) => r,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    const ALL: [Packing; 4] = [Packing::Gzip, Packing::Bzip2, Packing::Xz, Packing::Zstd];

    /// What was written, and whether it was committed.
    #[derive(Clone, Default)]
    struct Mem(Arc<Mutex<(Vec<u8>, Option<bool>)>>);
    impl Write for Mem {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().0.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Committing for Mem {
        fn commit(&mut self) -> io::Result<()> {
            self.0.lock().unwrap().1 = Some(true);
            Ok(())
        }
        fn abort(&mut self) {
            self.0.lock().unwrap().1 = Some(false);
        }
    }

    fn pack(p: Packing, always: bool, pieces: &[&[u8]]) -> Vec<u8> {
        let m = Mem::default();
        let mut w = Packed::new(p, always, false, Box::new(m.clone())).unwrap();
        for b in pieces {
            w.write_all(b).unwrap();
        }
        w.commit().unwrap();
        let g = m.0.lock().unwrap();
        assert_eq!(g.1, Some(true));
        g.0.clone()
    }

    struct Slow(io::Cursor<Vec<u8>>);
    impl Read for Slow {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            let n = b.len().min(7);
            self.0.read(&mut b[..n])
        }
    }

    fn unpack(how: Unpacking, data: &[u8]) -> io::Result<Vec<u8>> {
        let mut v = Vec::new();
        Unpacked::new(how, Box::new(Slow(io::Cursor::new(data.to_vec())))).read_to_end(&mut v)?;
        Ok(v)
    }

    fn sample() -> Vec<u8> {
        (0..60_000u32)
            .flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes())
            .collect()
    }

    #[test]
    fn there_and_back_in_every_format() {
        let big = sample();
        for p in ALL {
            for d in [&b""[..], b"a", b"a line\n", &big] {
                let z = pack(p, false, &[d]);
                assert_eq!(packed_as(&z), Some(p), "{p:?} {}", d.len());
                assert_eq!(unpack(Unpacking::Auto, &z).unwrap(), d);
                assert_eq!(unpack(Unpacking::As(p), &z).unwrap(), d);
                assert_eq!(unpack(Unpacking::None, &z).unwrap(), z);
                // two after each other, as append=true writes them
                let two = [&z[..], &z[..]].concat();
                assert_eq!(unpack(Unpacking::Auto, &two).unwrap(), [d, d].concat());
            }
        }
    }

    #[test]
    fn packed_data_is_not_packed_again() {
        for p in ALL {
            let z = pack(p, false, &[b"hello\n"]);
            let one: Vec<&[u8]> = z.chunks(1).collect();
            assert_eq!(pack(p, false, &one), z, "{p:?}");
            let twice = pack(p, true, &[&z]);
            assert_eq!(unpack(Unpacking::Auto, &twice).unwrap(), z, "{p:?}");
        }
        // another format is data like any other
        let gz = pack(Packing::Gzip, false, &[b"x"]);
        let z = pack(Packing::Zstd, false, &[&gz]);
        assert_eq!(unpack(Unpacking::Auto, &z).unwrap(), gz);
    }

    #[test]
    fn what_is_not_packed_is_read_as_it_is() {
        for d in [
            &b""[..],
            b"B",
            b"BZh9 is no bzip2 file",
            b"\x1f\x8b",
            b"{}\n",
        ] {
            assert_eq!(unpack(Unpacking::Auto, d).unwrap(), d);
            let e = unpack(Unpacking::As(Packing::Gzip), d).unwrap_err();
            assert_eq!(e.to_string(), "not in gzip format");
        }
    }

    #[test]
    fn a_cut_or_damaged_stream_is_an_error() {
        let d = sample();
        for p in ALL {
            let z = pack(p, false, &[&d]);
            for n in [z.len() - 1, z.len() - 5, z.len() / 2, 11] {
                let r = unpack(Unpacking::Auto, &z[..n]);
                assert!(r.is_err(), "{p:?} cut to {n} of {}", z.len());
            }
            let mut bad = z.clone();
            bad[z.len() / 2] ^= 0x55;
            assert!(unpack(Unpacking::Auto, &bad).is_err(), "{p:?} damaged");
            let mut tail = z;
            tail.push(b'\n');
            let _ = unpack(Unpacking::Auto, &tail); // no panic
        }
    }

    #[test]
    fn an_object_is_abandoned_and_a_file_is_kept() {
        for p in ALL {
            for keep in [false, true] {
                let m = Mem::default();
                let mut w = Packed::new(p, false, keep, Box::new(m.clone())).unwrap();
                w.write_all(b"some lines\n").unwrap();
                w.abort();
                drop(w);
                let g = m.0.lock().unwrap();
                assert_eq!(g.1 == Some(true), keep, "{p:?}");
                if keep {
                    assert_eq!(unpack(Unpacking::Auto, &g.0).unwrap(), b"some lines\n");
                }
            }
        }
    }
}
