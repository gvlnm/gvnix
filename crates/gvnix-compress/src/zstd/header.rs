//! What the frames of a file say about themselves, without unpacking anything
//! (`FIO_analyzeFrames`; RFC 8878 §3.1).

use super::Fail;
use std::io::{self, BufReader, Read, Seek, SeekFrom};

pub(super) const MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];
/// The length of a skippable frame's header.
pub(super) const SKIPPABLE: usize = 8;

/// Whether these four bytes start a frame that is not data.
pub(super) fn skippable(m: &[u8]) -> bool {
    matches!(m, [0x50..=0x5f, 0x2a, 0x4d, 0x18, ..])
}

pub(super) fn le(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |n, b| n << 8 | u64::from(*b))
}

/// The header of a data frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Header {
    /// Its length, with the magic number.
    pub len: usize,
    pub window: u64,
    /// The bytes of the unpacked frame, when it says so.
    pub content: Option<u64>,
    pub check: bool,
}

/// How long the header is that starts with these five bytes.
pub(super) fn length(d: u8) -> usize {
    let single = d & 0x20 != 0;
    let content = match d >> 6 {
        0 => usize::from(single),
        n => 1 << n,
    };
    5 + usize::from(!single) + [0, 1, 2, 4][usize::from(d & 3)] + content
}

/// Reads a header: [`length`] bytes.
pub(super) fn header(b: &[u8]) -> Header {
    let d = b[4];
    let single = d & 0x20 != 0;
    let len = length(d);
    let window = (!single).then(|| {
        let (exp, more) = (b[5] >> 3, u64::from(b[5] & 7));
        let base = 1u64 << (10 + exp);
        base + base / 8 * more
    });
    let dict = [0, 1, 2, 4][usize::from(d & 3)];
    let content = match &b[5 + usize::from(!single) + dict..len] {
        [] => None,
        // two bytes start where one ends
        n @ [_, _] => Some(le(n) + 256),
        n => Some(le(n)),
    };
    Header {
        len,
        window: window.or(content).unwrap_or(0),
        content,
        check: d & 4 != 0,
    }
}

/// What is known of a file without unpacking it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Info {
    /// Frames of data.
    pub frames: u64,
    /// Frames of something else.
    pub skips: u64,
    /// The unpacked bytes, if every frame says how many.
    pub size: Option<u64>,
    /// Some frame has a checksum.
    pub check: bool,
}

/// Goes from frame to frame and from block to block. `go_on` is asked now and then.
/// [`Fail::Format`]: not zstd's. [`Fail::Ends`]: shorter than it says.
pub fn info(
    r: &mut (impl Read + Seek),
    len: u64,
    mut go_on: impl FnMut() -> Result<(), Fail>,
) -> Result<Info, Fail> {
    let mut r = BufReader::new(r);
    let mut i = Info {
        size: Some(0),
        ..Info::default()
    };
    let mut at = 0u64;
    let mut steps = 0u32;
    let mut read = |r: &mut BufReader<_>, at: &mut u64, b: &mut [u8]| {
        steps = steps.wrapping_add(1);
        if steps.is_multiple_of(1024) {
            go_on()?;
        }
        *at += b.len() as u64;
        r.read_exact(b).map_err(|e| match e.kind() {
            io::ErrorKind::UnexpectedEof => Fail::Ends,
            _ => Fail::Read(e),
        })
    };
    let skip = |r: &mut BufReader<_>, at: &mut u64, n: u64| {
        *at += n;
        if *at > len {
            return Err(Fail::Ends);
        }
        r.seek_relative(n as i64).map_err(Fail::Read)
    };
    r.seek(SeekFrom::Start(0)).map_err(Fail::Read)?;
    while at < len || at == 0 {
        let mut b = [0; 18];
        let first = at == 0;
        read(&mut r, &mut at, &mut b[..5]).map_err(|e| match e {
            Fail::Ends if first => Fail::Format,
            e => e,
        })?;
        if skippable(&b) {
            read(&mut r, &mut at, &mut b[5..SKIPPABLE])?;
            skip(&mut r, &mut at, le(&b[4..SKIPPABLE]))?;
            i.skips += 1;
            continue;
        }
        if !b.starts_with(&MAGIC) {
            return Err(Fail::Format);
        }
        let n = length(b[4]);
        read(&mut r, &mut at, &mut b[5..n])?;
        let h = header(&b);
        i.size = i.size.zip(h.content).and_then(|(a, b)| a.checked_add(b));
        loop {
            let mut b = [0; 3];
            read(&mut r, &mut at, &mut b)?;
            let b = le(&b);
            let n = match b >> 1 & 3 {
                1 => 1,
                3 => return Err(Fail::Library("unsupported block type")),
                _ => b >> 3,
            };
            skip(&mut r, &mut at, n)?;
            if b & 1 == 1 {
                break;
            }
        }
        if h.check {
            i.check = true;
            skip(&mut r, &mut at, 4)?;
        }
        i.frames += 1;
    }
    Ok(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "hello\n", with its size and a checksum, as zstd 1.5.5 writes it.
    const HELLO: [u8; 19] = [
        0x28, 0xb5, 0x2f, 0xfd, 0x24, 0x06, 0x31, 0, 0, b'h', b'e', b'l', b'l', b'o', b'\n', 0xd4,
        0x3f, 0x0f, 0xb2,
    ];

    fn read(b: &[u8]) -> Result<Info, Fail> {
        info(&mut io::Cursor::new(b), b.len() as u64, || Ok(()))
    }

    #[test]
    fn headers() {
        // a window of 2 MiB, no size
        let h = header(&[0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x58]);
        assert_eq!(
            (h.len, h.window, h.content, h.check),
            (6, 2 << 20, None, true)
        );
        let h = header(&HELLO);
        assert_eq!((h.len, h.window, h.content), (6, 6, Some(6)));
        // a dictionary's number, and a size of two bytes
        let h = header(&[0x28, 0xb5, 0x2f, 0xfd, 0x61, 9, 0, 1]);
        assert_eq!(
            (h.len, h.window, h.content, h.check),
            (8, 512, Some(512), false)
        );
    }

    #[test]
    fn several_frames() {
        let i = read(&HELLO).unwrap();
        assert_eq!((i.frames, i.skips, i.size, i.check), (1, 0, Some(6), true));
        let skip = [0x5a, 0x2a, 0x4d, 0x18, 3, 0, 0, 0, 1, 2, 3];
        let i = read(&[&skip[..], &HELLO, &HELLO].concat()).unwrap();
        assert_eq!((i.frames, i.skips, i.size), (2, 1, Some(12)));
    }

    #[test]
    fn broken_files() {
        assert!(matches!(read(b""), Err(Fail::Format)));
        assert!(matches!(read(b"hello"), Err(Fail::Format)));
        for n in 5..HELLO.len() {
            assert!(matches!(read(&HELLO[..n]), Err(Fail::Ends)), "{n}");
        }
        for tail in [&b"x"[..], b"longer junk"] {
            assert!(read(&[&HELLO[..], tail].concat()).is_err());
        }
        let far = [0x50, 0x2a, 0x4d, 0x18, 0xff, 0xff, 0xff, 0xff];
        assert!(matches!(read(&far), Err(Fail::Ends)));
    }
}
