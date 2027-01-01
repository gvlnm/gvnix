//! The bzip2 format around `libbz2-rs-sys` (the `bzip2` crate), with the ends of bzip2 1.0.8
//! (`bzip2.c`'s `compressStream` and `uncompressStream`).

use crate::frame::{CHUNK, Source, Stop, Target};
use bzip2::{Action, Compress, Compression, Decompress, Error, Status};
use std::io;

/// What bzip2 unpacks at a time. Of a damaged file it writes the whole steps before the damage.
const STEP: usize = 5000;

/// How unpacking ended, if not well.
#[derive(Debug)]
pub enum Fail {
    /// The input does not start like a bzip2 file.
    Magic,
    /// After the last stream there is something else. Everything before it is unpacked.
    Garbage,
    /// The input ends in the middle.
    Ends,
    /// A checksum or the data itself is wrong.
    Data,
    Read(io::Error),
    Stop(Stop),
}

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Fail {
        Fail::Read(e)
    }
}

impl From<Stop> for Fail {
    fn from(s: Stop) -> Fail {
        Fail::Stop(s)
    }
}

/// What packing did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Encoded {
    pub size: u64,
    pub packed: u64,
}

/// What unpacking did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Decoded {
    pub streams: u64,
    pub size: u64,
    /// The input is no bzip2 file and was copied (`-f`).
    pub copied: bool,
}

/// Packs `src` into one stream. `level` is the block size in 100 kB, `work` how soon a slower
/// sort takes over for repetitive data.
pub fn encode(src: &mut Source, t: &mut dyn Target, level: u8, work: u32) -> Result<Encoded, Fail> {
    let mut c = Compress::new(Compression::new(u32::from(level)), work);
    let mut out = Vec::with_capacity(CHUNK);
    loop {
        t.put(&[])?;
        let input = src.fill()?;
        let action = if input.is_empty() {
            Action::Finish
        } else {
            Action::Run
        };
        let before = c.total_in();
        // the calls are in the right order, so this cannot fail
        let s = c
            .compress_vec(input, &mut out, action)
            .map_err(|e| io::Error::other(e.to_string()))?;
        src.consume((c.total_in() - before) as usize);
        let end = s == Status::StreamEnd;
        if end || out.len() == out.capacity() {
            t.put(&out)?;
            out.clear();
        }
        if end {
            return Ok(Encoded {
                size: c.total_in(),
                packed: c.total_out(),
            });
        }
    }
}

/// Unpacks every stream of `src` into `t`. `copy`: what is no bzip2 file is copied.
pub fn decode(
    src: &mut Source,
    t: &mut dyn Target,
    small: bool,
    copy: bool,
) -> (Decoded, Result<(), Fail>) {
    let mut d = Decoded::default();
    let r = streams(src, t, small, copy, &mut d);
    (d, r)
}

fn streams(
    src: &mut Source,
    t: &mut dyn Target,
    small: bool,
    copy: bool,
    d: &mut Decoded,
) -> Result<(), Fail> {
    loop {
        // `BZh` and the block size, looked at here: what is no bzip2 file is still whole
        let mut head = [0; 4];
        for i in 0..head.len() {
            let good = match src.byte()? {
                None if !copy || d.streams > 0 || i == 0 => return Err(Fail::Ends),
                None => false,
                Some(b) => {
                    head[i] = b;
                    match i {
                        3 => (b'1'..=b'9').contains(&b),
                        _ => b == b"BZh"[i],
                    }
                }
            };
            if good {
                continue;
            }
            if d.streams > 0 {
                return Err(Fail::Garbage);
            }
            if !copy {
                return Err(Fail::Magic);
            }
            d.copied = true;
            let n = (src.total as usize).min(i + 1);
            t.put(&head[..n])?;
            d.size += n as u64;
            while !src.at_end()? {
                let b = src.fill()?;
                t.put(b)?;
                let n = b.len();
                src.consume(n);
                d.size += n as u64;
            }
            return Ok(());
        }
        d.streams += 1;
        t.put(&[])?;
        stream(src, t, small, &head, d)?;
        if src.at_end()? {
            return Ok(());
        }
    }
}

/// One stream, whose first bytes are `head`.
fn stream(
    src: &mut Source,
    t: &mut dyn Target,
    small: bool,
    head: &[u8],
    d: &mut Decoded,
) -> Result<(), Fail> {
    let mut z = Decompress::new(small);
    let mut out = vec![0; CHUNK / STEP * STEP];
    let (mut at, mut whole) = (0, 0);
    let mut head = head;
    let end = loop {
        let input = if head.is_empty() {
            match src.fill() {
                Ok(b) => b,
                Err(e) => break Err(e.into()),
            }
        } else {
            head
        };
        let none = input.is_empty();
        let (i, o) = (z.total_in(), z.total_out());
        let s = z.decompress(input, &mut out[at..whole + STEP]);
        let (i, o) = ((z.total_in() - i) as usize, (z.total_out() - o) as usize);
        if head.is_empty() {
            src.consume(i);
        } else {
            head = &head[i.min(head.len())..];
        }
        at += o;
        match s {
            Ok(Status::StreamEnd) => {
                whole = at;
                break Ok(());
            }
            Ok(_) if at == whole + STEP => whole = at,
            // no more input, and there was room for more output
            Ok(_) if none => break Err(Fail::Ends),
            Ok(_) => {}
            Err(Error::DataMagic | Error::Data | Error::Param | Error::Sequence) => {
                break Err(Fail::Data);
            }
        }
        if whole == out.len() {
            t.put(&out)?;
            d.size += whole as u64;
            (at, whole) = (0, 0);
        }
    };
    t.put(&out[..whole])?;
    d.size += whole as u64;
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem(Vec<u8>);
    impl Target for Mem {
        fn put(&mut self, b: &[u8]) -> Result<(), Stop> {
            self.0.extend_from_slice(b);
            Ok(())
        }
    }

    fn pack(data: &[u8], level: u8, work: u32) -> Vec<u8> {
        let (mut r, mut m) = (data, Mem(Vec::new()));
        let e = encode(&mut Source::new(&mut r), &mut m, level, work).unwrap();
        assert_eq!(e.size, data.len() as u64);
        assert_eq!(e.packed, m.0.len() as u64);
        m.0
    }

    fn unpack(data: &[u8], small: bool, copy: bool) -> (Vec<u8>, Decoded, Result<(), Fail>) {
        let (mut r, mut m) = (data, Mem(Vec::new()));
        let (d, e) = decode(&mut Source::new(&mut r), &mut m, small, copy);
        assert_eq!(d.size, m.0.len() as u64);
        (m.0, d, e)
    }

    fn sample(n: u32) -> Vec<u8> {
        (0..n)
            .flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes())
            .collect()
    }

    #[test]
    fn there_and_back() {
        for data in [
            vec![],
            b"hello\n".to_vec(),
            vec![b'a'; 300_000],
            sample(60_000),
        ] {
            for level in [1, 9] {
                for work in [1, 30] {
                    let p = pack(&data, level, work);
                    for small in [false, true] {
                        let (b, d, e) = unpack(&p, small, false);
                        assert!(e.is_ok() && b == data && d.streams == 1);
                    }
                }
            }
        }
    }

    #[test]
    fn ends() {
        let p = pack(b"hello\n", 9, 30);
        let two = [&p[..], &p[..]].concat();
        let (b, d, e) = unpack(&two, false, false);
        assert!(e.is_ok() && b == b"hello\nhello\n" && d.streams == 2);

        let (b, _, e) = unpack(&[&p[..], b"junk"].concat(), false, false);
        assert!(matches!(e, Err(Fail::Garbage)) && b == b"hello\n");
        // `-f` copies only what is no bzip2 file from the start
        let (b, _, e) = unpack(&[&p[..], b"junk"].concat(), false, true);
        assert!(matches!(e, Err(Fail::Garbage)) && b == b"hello\n");

        for n in 0..p.len() {
            let (b, _, e) = unpack(&p[..n], false, false);
            assert!(matches!(e, Err(Fail::Ends)) && b.is_empty(), "{n}");
        }
        for i in 0..4 {
            let mut bad = p.clone();
            bad[i] = b'x';
            assert!(matches!(unpack(&bad, false, false).2, Err(Fail::Magic)));
            let (b, d, e) = unpack(&bad, false, true);
            assert!(e.is_ok() && d.copied && b == bad, "{i}");
        }
        let mut bad = p.clone();
        bad[12] ^= 1;
        assert!(matches!(unpack(&bad, false, false).2, Err(Fail::Data)));
        for short in [&b"B"[..], b"BZ", b"BZh", b"x"] {
            let (b, _, e) = unpack(short, false, true);
            assert!(e.is_ok() && b == short);
        }
    }

    /// The whole steps before the damage are written, as by the original.
    #[test]
    fn of_damaged_data_the_start_is_kept() {
        let data = sample(60_000);
        let mut p = pack(&data, 1, 30);
        let at = p.len() * 3 / 4;
        p[at] ^= 0x10;
        let (b, _, e) = unpack(&p, false, false);
        assert!(matches!(e, Err(Fail::Data)));
        assert!(b.len() > 90_000 && b.len().is_multiple_of(STEP));
        // a block's checksum is known after the block
        assert!(data.starts_with(&b[..90_000]));
    }
}
