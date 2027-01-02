//! The data of members: unpacking, with limits, and packing.

use super::format::{Method, ReadSeek};
use gvnix_compress::frame::CHUNK;
use gvnix_compress::stream::{Packing, decoder};
use std::io::{self, BufReader, Read, SeekFrom};

/// The memory for unpacking LZMA; a made-up header may ask for 4 GiB.
const LZMA_MEMORY_KB: u32 = 256 * 1024;

/// A decoder for `packed` bytes of data. `size`: what comes out, as the index says.
pub fn unpacker<'r>(
    m: Method,
    r: &'r mut dyn ReadSeek,
    at: u64,
    packed: u64,
    size: u64,
) -> io::Result<Box<dyn Read + 'r>> {
    r.seek(SeekFrom::Start(at))?;
    let mut r = BufReader::with_capacity(CHUNK, r.take(packed));
    Ok(match m {
        Method::Stored => Box::new(r),
        Method::Deflate => Box::new(flate2::bufread::DeflateDecoder::new(r)),
        Method::Bzip2 => Box::new(bzip2::bufread::BzDecoder::new(r)),
        Method::Lzma => {
            // version of the program, size of the properties, properties
            let mut h = [0; 9];
            r.read_exact(&mut h)?;
            let dict = u32::from_le_bytes([h[5], h[6], h[7], h[8]]);
            let need = lzma_rust2::lzma_get_memory_usage_by_props(dict, h[4])?;
            if h[2..4] != [5, 0] || need > LZMA_MEMORY_KB {
                return Err(io::Error::other(
                    "its LZMA header is not one that gvnix takes",
                ));
            }
            Box::new(lzma_rust2::LzmaReader::new_with_props(
                r, size, h[4], dict, None,
            )?)
        }
        Method::Zstd | Method::Xz => decoder(
            if m == Method::Xz {
                Packing::Xz
            } else {
                Packing::Zstd
            },
            r,
        )?,
    })
}

/// Why the data of a member is not what it should be.
#[derive(Debug)]
pub enum Fault {
    /// The checksum it has, and the one it should have.
    Crc(u32, u32),
    /// More or less than the index says.
    Size,
    /// It cannot be unpacked, or not be read.
    Data(io::Error),
}

/// How much a whole archive may unpack to.
///
/// Packed data that lies in each other is refused before; without that, DEFLATE reaches about
/// 1000 times its size, the other methods far more. So small archives may do what they want,
/// and large results have to be in proportion.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    /// Times the size of the archive; 0: no limit.
    pub ratio: u64,
    pub archive: u64,
    pub used: u64,
}

/// Below this nothing is a bomb.
pub const HARMLESS: u64 = 1 << 30;

impl Budget {
    pub fn take(&mut self, n: u64) -> bool {
        self.used = self.used.saturating_add(n);
        self.ratio == 0 || self.used <= HARMLESS || self.used / self.ratio <= self.archive
    }
}

/// Reads the data of a member to its end; gives what is unpacked to `f`.
pub fn pour<E>(
    mut r: impl Read,
    size: u64,
    crc: u32,
    buf: &mut [u8],
    mut f: impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<Result<(), Fault>, E> {
    let mut c = flate2::Crc::new();
    let mut n = 0;
    loop {
        let k = match r.read(buf) {
            Ok(0) => break,
            Ok(k) => k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Ok(Err(Fault::Data(e))),
        };
        n += k as u64;
        // never more than the index says
        if n > size {
            return Ok(Err(Fault::Size));
        }
        c.update(&buf[..k]);
        f(&buf[..k])?;
    }
    Ok(if n != size {
        Err(Fault::Size)
    } else if c.sum() != crc {
        Err(Fault::Crc(c.sum(), crc))
    } else {
        Ok(())
    })
}

/// Whether `b`, the start of a file, looks like text (Info-ZIP's rule): no control characters
/// but those of texts, and at least one character.
pub fn is_text(b: &[u8]) -> bool {
    let mut some = false;
    for c in b {
        match c {
            0..=6 | 14..=25 | 28..=31 => return false,
            9 | 10 | 13 | 32..=255 => some = true,
            _ => {}
        }
    }
    some
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_is_checked() {
        let crc = super::super::format::crc(b"hello");
        let run = |d: &[u8], size, crc| {
            let mut v = Vec::new();
            let r = pour(d, size, crc, &mut [0; 2], |b| {
                v.extend_from_slice(b);
                Ok::<(), ()>(())
            });
            (r.unwrap(), v.len())
        };
        assert!(matches!(run(b"hello", 5, crc), (Ok(()), 5)));
        assert!(matches!(run(b"hello", 5, 1), (Err(Fault::Crc(_, 1)), 5)));
        assert!(matches!(run(b"hello", 3, crc), (Err(Fault::Size), 2)));
        assert!(matches!(run(b"hello", 9, crc), (Err(Fault::Size), 5)));
    }

    #[test]
    fn a_bomb_runs_out_of_budget() {
        let mut b = Budget {
            ratio: 200,
            archive: 10 << 20,
            used: 0,
        };
        assert!(b.take(HARMLESS));
        assert!(b.take(900 << 20));
        assert!(!b.take(200 << 20));
        b.ratio = 0;
        assert!(b.take(1 << 50));
    }

    #[test]
    fn texts() {
        assert!(is_text("a\nä".as_bytes()));
        assert!(!is_text(b""));
        assert!(!is_text(b"a\0"));
    }
}
