//! What `-l` tells about a `.xz` file, from its indexes alone: nothing is unpacked
//! (liblzma's `file_info.c`).

use super::codec::Fail;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};

/// A file's numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub streams: u64,
    pub blocks: u64,
    /// Bytes when unpacked.
    pub size: u64,
    /// One bit for each kind of check in it.
    pub checks: u16,
}

/// The length of a stream's header, and of its footer.
const ENDS: u64 = 12;
const VLI_MAX: u64 = u64::MAX / 2;

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Fail {
        match e.kind() {
            // the file became shorter meanwhile
            io::ErrorKind::UnexpectedEof => Fail::Ends,
            _ => Fail::Read(e),
        }
    }
}

fn crc(b: &[u8]) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(b);
    c.sum()
}

fn le32(b: &[u8]) -> u32 {
    b.iter().rev().fold(0, |n, &b| n << 8 | u32::from(b))
}

/// The two bytes of the flags: the kind of check.
fn check(flags: &[u8]) -> Result<u8, Fail> {
    match flags {
        [0, c @ 0..16] => Ok(*c),
        _ => Err(Fail::Options),
    }
}

/// Reads a file of `len` bytes backwards, one stream after the other. `go_on` is asked for
/// each stream: a file can have very many empty ones.
pub fn info(
    r: &mut (impl Read + Seek),
    len: u64,
    mut go_on: impl FnMut() -> Result<(), Fail>,
) -> Result<Info, Fail> {
    let mut r = BufReader::new(r);
    let mut ends = [0; ENDS as usize];
    r.seek(SeekFrom::Start(0))?;
    r.read_exact(&mut ends)?;
    header(&ends)?;

    let mut i = Info::default();
    let mut end = len;
    let mut tail = [0; 4096];
    while end > 0 {
        go_on()?;
        // zeros after a stream, four at a time
        let mut zeros = 0;
        loop {
            let n = end.min(tail.len() as u64);
            let b = &mut tail[..n as usize];
            r.seek(SeekFrom::Start(end - n))?;
            r.read_exact(b)?;
            let z = b.iter().rev().take_while(|b| **b == 0).count() as u64;
            (zeros, end) = (zeros + z, end - z);
            if z < n || end == 0 {
                break;
            }
            go_on()?;
        }
        if zeros % 4 != 0 || end < 2 * ENDS {
            return Err(Fail::Data);
        }
        r.seek(SeekFrom::Start(end - ENDS))?;
        r.read_exact(&mut ends)?;
        if ends[10..] != *b"YZ" || le32(&ends[..4]) != crc(&ends[4..10]) {
            return Err(Fail::Data);
        }
        let kind = check(&ends[8..10])?;
        let index = (u64::from(le32(&ends[4..8])) + 1) * 4;
        let at = end
            .checked_sub(ENDS + index)
            .filter(|a| *a >= ENDS)
            .ok_or(Fail::Data)?;
        r.seek(SeekFrom::Start(at))?;
        let (blocks, packed, size) = read_index(&mut r, index)?;
        let start = at.checked_sub(packed + ENDS).ok_or(Fail::Data)?;
        r.seek(SeekFrom::Start(start))?;
        r.read_exact(&mut ends)?;
        if header(&ends).map_err(|e| match e {
            Fail::Format => Fail::Data,
            e => e,
        })? != kind
        {
            return Err(Fail::Data);
        }
        i.streams += 1;
        i.blocks += blocks;
        i.size = add(i.size, size)?;
        i.checks |= 1 << kind;
        end = start;
    }
    Ok(i)
}

fn add(a: u64, b: u64) -> Result<u64, Fail> {
    a.checked_add(b).filter(|n| *n <= VLI_MAX).ok_or(Fail::Data)
}

/// A stream's header: its kind of check.
fn header(h: &[u8; ENDS as usize]) -> Result<u8, Fail> {
    if !h.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]) {
        return Err(Fail::Format);
    }
    if le32(&h[8..]) != crc(&h[6..8]) {
        return Err(Fail::Data);
    }
    check(&h[6..8])
}

/// The bytes of an index, with their checksum.
struct Index<'a, R> {
    r: &'a mut R,
    left: u64,
    crc: flate2::Crc,
}

impl<R: BufRead> Index<'_, R> {
    fn byte(&mut self) -> Result<u8, Fail> {
        self.left = self.left.checked_sub(1).ok_or(Fail::Data)?;
        let mut b = [0];
        self.r.read_exact(&mut b)?;
        self.crc.update(&b);
        Ok(b[0])
    }

    fn number(&mut self) -> Result<u64, Fail> {
        let mut n = 0;
        for i in 0..9 {
            let b = self.byte()?;
            n |= u64::from(b & 0x7f) << (7 * i);
            if b & 0x80 == 0 {
                return match b {
                    0 if i > 0 => Err(Fail::Data),
                    _ => Ok(n),
                };
            }
        }
        Err(Fail::Data)
    }
}

/// An index of `len` bytes: the blocks, their packed bytes, their unpacked ones.
fn read_index(r: &mut impl BufRead, len: u64) -> Result<(u64, u64, u64), Fail> {
    let mut x = Index {
        r,
        left: len - 4,
        crc: flate2::Crc::new(),
    };
    if x.byte()? != 0 {
        return Err(Fail::Data);
    }
    let blocks = x.number()?;
    let (mut packed, mut size) = (0, 0);
    // a wrong count ends with the bytes of the index
    for _ in 0..blocks {
        let n = x.number()?;
        if n < 5 {
            return Err(Fail::Data);
        }
        packed = add(packed, n.next_multiple_of(4))?;
        size = add(size, x.number()?)?;
    }
    if x.left > 3 {
        return Err(Fail::Data);
    }
    while x.left > 0 {
        if x.byte()? != 0 {
            return Err(Fail::Data);
        }
    }
    let mut sum = [0; 4];
    x.r.read_exact(&mut sum)?;
    if le32(&sum) != x.crc.sum() {
        return Err(Fail::Data);
    }
    Ok((blocks, packed, size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{Source, Stop, Target};
    use crate::xz::codec::{Settings, encode, preset};
    use lzma_rust2::CheckType;
    use std::num::NonZeroU64;

    struct Mem(Vec<u8>);
    impl Target for Mem {
        fn put(&mut self, b: &[u8]) -> Result<(), Stop> {
            self.0.extend_from_slice(b);
            Ok(())
        }
    }

    fn pack(data: &[u8], check: CheckType, block: u64) -> Vec<u8> {
        let (mut r, mut m) = (data, Mem(Vec::new()));
        let s = Settings {
            lzma: preset(0, false),
            old: false,
            check,
            block: NonZeroU64::new(block),
            threads: None,
        };
        encode(&mut Source::new(&mut r), &mut m, &s, &|| false).unwrap();
        m.0
    }

    fn read(b: &[u8]) -> Result<Info, Fail> {
        info(&mut io::Cursor::new(b), b.len() as u64, || Ok(()))
    }

    #[test]
    fn the_numbers_of_a_file() {
        let a = pack(&[b'x'; 600_000], CheckType::Crc64, 1 << 18);
        let b = pack(b"hello\n", CheckType::None, 0);
        let e = pack(b"", CheckType::Sha256, 0);
        let i = read(&a).unwrap();
        assert_eq!((i.streams, i.blocks, i.size, i.checks), (1, 3, 600_000, 16));
        assert_eq!(read(&e).unwrap().blocks, 0);
        let all = [&a[..], &[0; 40], &b, &e, &[0; 4]].concat();
        let i = read(&all).unwrap();
        assert_eq!((i.streams, i.blocks, i.size), (3, 4, 600_006));
        assert_eq!(i.checks, 1 << 4 | 1 | 1 << 10);
    }

    #[test]
    fn broken_files() {
        let f = [
            pack(b"hello\n", CheckType::Crc64, 0),
            pack(b"x", CheckType::Crc32, 0),
        ]
        .concat();
        for n in 0..f.len() {
            let r = read(&f[..n]);
            // the first stream is a file of its own
            assert!(r.is_err() || n == 64, "{n}: {r:?}");
        }
        for i in 0..64 {
            let mut bad = f.clone();
            bad[i] ^= 1;
            let r = read(&bad);
            // the block itself is not read
            assert!(r.is_err() || (12..44).contains(&i), "{i}: {r:?}");
        }
        assert!(matches!(read(&[0; 64]), Err(Fail::Format)));
        assert!(matches!(read(&[&f[..], &[0; 3]].concat()), Err(Fail::Data)));
        assert!(matches!(read(&[&f[..], b"junk"].concat()), Err(Fail::Data)));
    }
}
