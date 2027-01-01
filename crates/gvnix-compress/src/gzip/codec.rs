//! The gzip format (RFC 1952) around deflate, with the checks and the words of gzip 1.12
//! (`gzip.c`'s `get_method`, `unzip.c`, `zip.c`).

use crate::frame::{CHUNK, Source, Stop, Target};
use flate2::{Compress, Compression, Crc, Decompress, FlushCompress, FlushDecompress, Status};
use std::io;

const HEADER_CRC: u8 = 0x02;
const EXTRA_FIELD: u8 = 0x04;
const ORIG_NAME: u8 = 0x08;
const COMMENT: u8 = 0x10;
const ENCRYPTED: u8 = 0x20;
const RESERVED: u8 = 0xC0;

/// The longest stored name that is read (`MAX_PATH_LEN`).
const NAME_LIMIT: usize = 1024;

/// What the options ask of the decoder.
#[derive(Clone, Copy, Debug, Default)]
pub struct DecodeOpts {
    /// How many `-f` there were: two accept a header with unknown flags or a bad checksum.
    pub force: u8,
    /// `-f` with `-c`: what is not compressed is copied.
    pub copy_plain: bool,
    /// Keep the name stored in the first member.
    pub want_name: bool,
    /// Keep the time stored in a member.
    pub want_time: bool,
    /// Report extra fields.
    pub verbose: bool,
}

/// How the data was packed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Method {
    /// Not compressed: copied (`zcat -f`).
    Stored,
    #[default]
    Deflate,
}

/// Why decoding failed.
#[derive(Debug)]
pub enum Fail {
    /// This is not something to unpack: the file is left alone and the next one is tried.
    /// `blank`: an empty line goes before the message.
    Refused {
        blank: bool,
        message: String,
    },
    /// The data is broken: gzip ends here, without looking at the other files.
    Broken(String),
    /// The data is unpacked and is not what was packed. Ends gzip, except with `-t`.
    Mismatch(Vec<&'static str>),
    /// The input cannot be read.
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

/// How the input ended.
#[derive(Debug)]
pub enum End {
    Clean,
    /// After the last member there were only zero bytes (a tape block).
    Zeros,
    /// After the last member there was something else.
    Garbage,
    Failed(Fail),
}

/// What was found.
#[derive(Debug)]
pub struct Decoded {
    pub end: End,
    /// Members unpacked.
    pub members: u64,
    /// The unpacked size of all of them.
    pub size: u64,
    /// That of the last one, which is the size gzip prints.
    pub last_size: u64,
    /// The header and trailer of the member, when there is only one; else 0, as gzip counts.
    pub overhead: u64,
    /// The last member's checksum, as stored.
    pub crc: u32,
    /// The last stored time that is not 0, if wanted.
    pub stamp: Option<u32>,
    /// The name stored in the first member, without directories, if wanted.
    pub name: Option<Vec<u8>>,
    pub method: Method,
    /// Extra fields that were ignored, by size.
    pub extra: Vec<u16>,
    /// What `-ff` accepted although it is an error (status 1).
    pub forced: Vec<String>,
}

/// A target that learns the first header before the first byte.
pub trait Unpack: Target {
    fn begin(&mut self, d: &Decoded) -> Result<(), Stop>;
}

/// Unpacks every member of `src` into `t`.
pub fn decode(src: &mut Source, t: &mut dyn Unpack, o: &DecodeOpts) -> Decoded {
    let mut d = Decoded {
        end: End::Clean,
        members: 0,
        size: 0,
        last_size: 0,
        overhead: 0,
        crc: 0,
        stamp: None,
        name: None,
        method: Method::Deflate,
        extra: Vec::new(),
        forced: Vec::new(),
    };
    d.end = match members(src, t, o, &mut d) {
        Ok(e) => e,
        Err(f) => End::Failed(f),
    };
    d
}

enum Head {
    Member,
    /// Copy these bytes and what follows.
    Plain(Vec<u8>),
    End(End),
}

/// The header being read: bytes counted, and their checksum.
struct HeadReader<'s, 'r> {
    src: &'s mut Source<'r>,
    n: u64,
    crc: Crc,
}

impl HeadReader<'_, '_> {
    fn maybe(&mut self) -> Result<Option<u8>, Fail> {
        let b = self.src.byte()?;
        if let Some(b) = b {
            self.n += 1;
            self.crc.update(&[b]);
        }
        Ok(b)
    }

    fn byte(&mut self) -> Result<u8, Fail> {
        self.maybe()?.ok_or_else(early_end)
    }

    fn u16(&mut self) -> Result<u16, Fail> {
        Ok(u16::from_le_bytes([self.byte()?, self.byte()?]))
    }

    /// Reads up to a zero byte; keeps what was before it if `keep`.
    fn string(&mut self, keep: bool) -> Result<Vec<u8>, Fail> {
        let mut v = Vec::new();
        loop {
            match self.byte()? {
                0 => return Ok(v),
                _ if keep && v.len() >= NAME_LIMIT => {
                    return Err(Fail::Broken(
                        "corrupted input -- file name too large".into(),
                    ));
                }
                b if keep => v.push(b),
                _ => {}
            }
        }
    }
}

fn early_end() -> Fail {
    Fail::Broken("unexpected end of file".into())
}

fn refused(message: String) -> Fail {
    Fail::Refused {
        blank: false,
        message,
    }
}

fn members(
    src: &mut Source,
    t: &mut dyn Unpack,
    o: &DecodeOpts,
    d: &mut Decoded,
) -> Result<End, Fail> {
    let mut first = true;
    loop {
        d.overhead = 0;
        match header(src, o, d, first)? {
            Head::End(e) => return Ok(e),
            Head::Plain(start) => {
                if first {
                    d.method = Method::Stored;
                    t.begin(d)?;
                }
                copy(src, t, &start, d)?;
                return Ok(End::Clean);
            }
            Head::Member => {}
        }
        if first {
            t.begin(d)?;
        }
        first = false;
        member(src, t, d)?;
        if src.at_end()? {
            return Ok(End::Clean);
        }
    }
}

fn header(src: &mut Source, o: &DecodeOpts, d: &mut Decoded, first: bool) -> Result<Head, Fail> {
    let mut h = HeadReader {
        src,
        n: 0,
        crc: Crc::new(),
    };
    let (m0, m1);
    if o.copy_plain {
        m0 = h.maybe()?;
        m1 = h.maybe()?;
    } else {
        m0 = Some(h.byte()?);
        m1 = if m0 == Some(0) {
            h.maybe()?
        } else {
            Some(h.byte()?)
        };
    }
    match (m0, m1) {
        (Some(0x1f), Some(0x8b | 0x9e)) => {}
        // The other formats gzip unpacks, all long out of use but the first.
        (Some(0x1f), Some(0x9d)) => return Err(other("compress (.Z)")),
        (Some(0x1f), Some(0x1e)) => return Err(other("pack (.z)")),
        (Some(0x1f), Some(0xa0)) => return Err(other("compress -H (.Z)")),
        (Some(b'P'), Some(b'K')) if first && h.src.fill()?.starts_with(&[3, 4]) => {
            return Err(other("zip"));
        }
        _ if o.copy_plain => return Ok(Head::Plain(m0.into_iter().chain(m1).collect())),
        _ if first => {
            return Err(Fail::Refused {
                blank: true,
                message: "not in gzip format".into(),
            });
        }
        (Some(0), mut b) => {
            while b == Some(0) {
                b = h.src.byte()?;
            }
            return Ok(Head::End(if b.is_none() {
                End::Zeros
            } else {
                End::Garbage
            }));
        }
        _ => return Ok(Head::End(End::Garbage)),
    }

    let method = h.byte()?;
    if method != 8 {
        return Err(refused(format!("unknown method {method} -- not supported")));
    }
    let flags = h.byte()?;
    if flags & ENCRYPTED != 0 {
        return Err(refused("is encrypted -- not supported".into()));
    }
    if flags & RESERVED != 0 {
        let m = format!("has flags 0x{flags:x} -- not supported");
        if o.force <= 1 {
            return Err(refused(m));
        }
        d.forced.push(m);
    }
    let stamp = u32::from_le_bytes([h.byte()?, h.byte()?, h.byte()?, h.byte()?]);
    if stamp != 0 && o.want_time {
        d.stamp = Some(stamp);
    }
    // extra flags, operating system
    h.byte()?;
    h.byte()?;
    if flags & EXTRA_FIELD != 0 {
        let len = h.u16()?;
        for _ in 0..len {
            h.byte()?;
        }
        if o.verbose {
            d.extra.push(len);
        }
    }
    if flags & ORIG_NAME != 0 {
        let keep = first && o.want_name;
        let name = h.string(keep)?;
        if keep {
            let cut = name.iter().rposition(|&b| is_separator(b));
            d.name = Some(name[cut.map_or(0, |i| i + 1)..].to_vec());
        }
    }
    if flags & COMMENT != 0 {
        h.string(false)?;
    }
    if flags & HEADER_CRC != 0 {
        let want = h.crc.sum() & 0xffff;
        let got = u32::from(h.u16()?);
        if got != want {
            let m = format!("header checksum 0x{got:04x} != computed checksum 0x{want:04x}");
            if o.force <= 1 {
                return Err(refused(m));
            }
            d.forced.push(m);
        }
    }
    if first {
        d.overhead = h.n + 8;
    }
    Ok(Head::Member)
}

fn is_separator(b: u8) -> bool {
    b == b'/' || (cfg!(windows) && (b == b'\\' || b == b':'))
}

fn other(what: &str) -> Fail {
    Fail::Refused {
        blank: true,
        message: format!("{what} format -- not supported by gvnix yet"),
    }
}

fn member(src: &mut Source, t: &mut dyn Unpack, d: &mut Decoded) -> Result<(), Fail> {
    let mut z = Decompress::new(false);
    let mut out = vec![0; CHUNK];
    let mut crc = Crc::new();
    d.last_size = 0;
    loop {
        let input = src.fill()?;
        let ended = input.is_empty();
        let (i, o) = (z.total_in(), z.total_out());
        let st = z
            .decompress(input, &mut out, FlushDecompress::None)
            .map_err(|_| violated())?;
        let used = (z.total_in() - i) as usize;
        let got = (z.total_out() - o) as usize;
        src.consume(used);
        crc.update(&out[..got]);
        d.last_size += got as u64;
        d.size += got as u64;
        t.put(&out[..got])?;
        match st {
            Status::StreamEnd => break,
            _ if used == 0 && got == 0 => {
                return Err(if ended { early_end() } else { violated() });
            }
            _ => {}
        }
    }
    let mut trailer = [0u8; 8];
    for b in &mut trailer {
        *b = src.byte()?.ok_or_else(early_end)?;
    }
    let [a, b, c, e, f, g, h, i] = trailer;
    d.crc = u32::from_le_bytes([a, b, c, e]);
    let mut wrong = Vec::new();
    if d.crc != crc.sum() {
        wrong.push("invalid compressed data--crc error");
    }
    if u32::from_le_bytes([f, g, h, i]) != d.last_size as u32 {
        wrong.push("invalid compressed data--length error");
    }
    if !wrong.is_empty() {
        return Err(Fail::Mismatch(wrong));
    }
    d.members += 1;
    Ok(())
}

fn violated() -> Fail {
    Fail::Broken("invalid compressed data--format violated".into())
}

fn copy(src: &mut Source, t: &mut dyn Unpack, start: &[u8], d: &mut Decoded) -> Result<(), Fail> {
    t.put(start)?;
    d.last_size = start.len() as u64;
    loop {
        let b = src.fill()?;
        let n = b.len();
        if n == 0 {
            break;
        }
        t.put(b)?;
        src.consume(n);
        d.last_size += n as u64;
    }
    d.size += d.last_size;
    Ok(())
}

/// What a packed file says of its source.
#[derive(Clone, Copy, Debug)]
pub struct EncodeOpts<'a> {
    /// 1 (fast) to 9 (small).
    pub level: u8,
    /// Seconds since 1970; 0 for none.
    pub stamp: u32,
    /// The name to store, without directories.
    pub name: Option<&'a [u8]>,
}

/// What was packed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Encoded {
    pub size: u64,
    pub packed: u64,
    /// Header and trailer.
    pub overhead: u64,
}

/// Packs `src` as one member.
pub fn encode(src: &mut Source, t: &mut dyn Target, o: &EncodeOpts) -> Result<Encoded, Fail> {
    let [a, b, c, e] = o.stamp.to_le_bytes();
    let extra_flags = match o.level {
        1 => 4,
        9 => 2,
        _ => 0,
    };
    let flags = if o.name.is_some() { ORIG_NAME } else { 0 };
    // the last byte is the system: 3, Unix
    let mut head = vec![0x1f, 0x8b, 8, flags, a, b, c, e, extra_flags, 3];
    if let Some(n) = o.name {
        head.extend_from_slice(n);
        head.push(0);
    }
    t.put(&head)?;

    let mut z = Compress::new(Compression::new(u32::from(o.level.clamp(1, 9))), false);
    let mut out = vec![0; CHUNK];
    let mut crc = Crc::new();
    loop {
        let input = src.fill()?;
        let flush = if input.is_empty() {
            FlushCompress::Finish
        } else {
            FlushCompress::None
        };
        let (i, n) = (z.total_in(), z.total_out());
        let st = z
            .compress(input, &mut out, flush)
            .map_err(|e| Fail::Read(io::Error::other(e)))?;
        let used = (z.total_in() - i) as usize;
        let got = (z.total_out() - n) as usize;
        crc.update(&input[..used]);
        src.consume(used);
        t.put(&out[..got])?;
        if matches!(st, Status::StreamEnd) {
            break;
        }
    }
    let size = z.total_in();
    let mut trailer = crc.sum().to_le_bytes().to_vec();
    trailer.extend_from_slice(&(size as u32).to_le_bytes());
    t.put(&trailer)?;
    let overhead = (head.len() + trailer.len()) as u64;
    Ok(Encoded {
        size,
        packed: z.total_out() + overhead,
        overhead,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Mem(Vec<u8>);
    impl Target for Mem {
        fn put(&mut self, b: &[u8]) -> Result<(), Stop> {
            self.0.extend_from_slice(b);
            Ok(())
        }
    }
    impl Unpack for Mem {
        fn begin(&mut self, _: &Decoded) -> Result<(), Stop> {
            Ok(())
        }
    }

    fn pack(data: &[u8], level: u8, name: Option<&[u8]>) -> Vec<u8> {
        let mut r = data;
        let mut m = Mem::default();
        let e = encode(
            &mut Source::new(&mut r),
            &mut m,
            &EncodeOpts {
                level,
                stamp: 7,
                name,
            },
        )
        .expect("encode");
        assert_eq!((e.size, e.packed), (data.len() as u64, m.0.len() as u64));
        m.0
    }

    fn unpack(mut data: &[u8], o: DecodeOpts) -> (Decoded, Vec<u8>) {
        let mut m = Mem::default();
        let d = decode(&mut Source::new(&mut data), &mut m, &o);
        (d, m.0)
    }

    fn message(d: &Decoded) -> String {
        match &d.end {
            End::Failed(Fail::Refused { message, .. } | Fail::Broken(message)) => message.clone(),
            End::Failed(Fail::Mismatch(v)) => v.join("; "),
            e => format!("{e:?}"),
        }
    }

    #[test]
    fn both_ways_at_every_level() {
        let mut data: Vec<u8> = (0..200_000u32)
            .flat_map(|i| (i / 7).to_le_bytes())
            .collect();
        for level in 1..=9 {
            let p = pack(&data, level, None);
            let (d, out) = unpack(&p, DecodeOpts::default());
            assert!(matches!(d.end, End::Clean), "{d:?}");
            assert!(out == data, "level {level}");
            assert_eq!((d.members, d.size, d.overhead), (1, data.len() as u64, 18));
        }
        data.clear();
        assert_eq!(unpack(&pack(&data, 6, None), DecodeOpts::default()).1, b"");
    }

    #[test]
    fn members_follow_each_other() {
        let mut p = pack(b"one", 6, Some(b"dir/first"));
        p.extend(pack(b"two22", 6, Some(b"second")));
        let o = DecodeOpts {
            want_name: true,
            want_time: true,
            ..DecodeOpts::default()
        };
        let (d, out) = unpack(&p, o);
        assert_eq!(out, b"onetwo22");
        assert_eq!((d.members, d.size, d.last_size, d.overhead), (2, 8, 5, 0));
        assert_eq!(d.name.as_deref(), Some(&b"first"[..]));
        assert_eq!(d.stamp, Some(7));
    }

    #[test]
    fn what_follows_the_last_member() {
        for (tail, zeros) in [
            (&b"\0\0\0"[..], true),
            (b"\0", true),
            (b"\0\0x", false),
            (b"xy", false),
        ] {
            let mut p = pack(b"a", 6, None);
            p.extend_from_slice(tail);
            let (d, out) = unpack(&p, DecodeOpts::default());
            assert_eq!(out, b"a");
            assert_eq!(matches!(d.end, End::Zeros), zeros, "{tail:?} {:?}", d.end);
            assert_eq!(matches!(d.end, End::Garbage), !zeros, "{tail:?}");
            let plain = DecodeOpts {
                copy_plain: true,
                ..DecodeOpts::default()
            };
            assert_eq!(unpack(&p, plain).1, [b"a", tail].concat());
        }
    }

    #[test]
    fn broken_input() {
        let p = pack(b"hello hello hello", 6, None);
        for cut in 0..p.len() {
            let (d, _) = unpack(&p[..cut], DecodeOpts::default());
            assert_eq!(message(&d), "unexpected end of file", "{cut}");
        }
        let bad = |i: usize, v: u8| {
            let mut q = p.clone();
            q[i] = v;
            message(&unpack(&q, DecodeOpts::default()).0)
        };
        let n = p.len();
        assert_eq!(bad(0, b'x'), "not in gzip format");
        assert_eq!(bad(2, 7), "unknown method 7 -- not supported");
        assert_eq!(bad(3, 0x20), "is encrypted -- not supported");
        assert_eq!(bad(3, 0x40), "has flags 0x40 -- not supported");
        assert_eq!(bad(10, 0xff), "invalid compressed data--format violated");
        assert_eq!(bad(n - 8, !p[n - 8]), "invalid compressed data--crc error");
        assert_eq!(bad(n - 1, 9), "invalid compressed data--length error");
        assert_eq!(
            message(&unpack(b"\x1f\x9dabc", DecodeOpts::default()).0),
            "compress (.Z) format -- not supported by gvnix yet"
        );
        assert_eq!(
            message(&unpack(b"", DecodeOpts::default()).0),
            "unexpected end of file"
        );
    }

    #[test]
    fn every_header_field() {
        let p = pack(b"data", 6, None);
        // extra field, name, comment, header checksum
        let mut head = vec![0x1f, 0x8b, 8, 0x1e, 0, 0, 0, 0, 0, 3, 2, 0, b'x', b'y'];
        head.extend_from_slice(b"../n\0note\0");
        let mut c = Crc::new();
        c.update(&head);
        let sum = (c.sum() as u16).to_le_bytes();
        let o = DecodeOpts {
            want_name: true,
            verbose: true,
            ..DecodeOpts::default()
        };
        let good = [&head[..], &sum, &p[10..]].concat();
        let (d, out) = unpack(&good, o);
        assert!(matches!(d.end, End::Clean), "{d:?}");
        assert_eq!(out, b"data");
        assert_eq!(
            (d.name.as_deref(), &d.extra[..]),
            (Some(&b"n"[..]), &[2][..])
        );
        let wrong = [&head[..], &[sum[0], !sum[1]], &p[10..]].concat();
        assert!(message(&unpack(&wrong, o).0).starts_with("header checksum 0x"));
        let forced = DecodeOpts { force: 2, ..o };
        assert_eq!(unpack(&wrong, forced).1, b"data");
        // a name that never ends
        let mut long = vec![0x1f, 0x8b, 8, 8, 0, 0, 0, 0, 0, 3];
        long.resize(5000, b'n');
        assert_eq!(
            message(&unpack(&long, o).0),
            "corrupted input -- file name too large"
        );
    }
}
