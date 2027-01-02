//! The `.xz` and `.lzma` formats around the `lzma-rust2` crate, with the ends of xz 5.4.5
//! (`coder.c`).

use super::args::Format;
use crate::frame::{CHUNK, Source, Stop, Target};
use lzma_rust2::{
    Action, CheckType, EncodeMode, LzmaOptions, LzmaStream, LzmaWriter, MfType, Status,
    StreamResult, XzOptions, XzStream, XzWriter, XzWriterMt,
};
use std::io::{self, Write};
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Why packing or unpacking failed.
#[derive(Debug)]
pub enum Fail {
    /// The input is of no format that is asked for.
    Format,
    /// It needs so many bytes of memory, more than the limit.
    Memory(u64),
    /// Something in a header that is not supported.
    Options,
    Data,
    /// The input ends in the middle.
    Ends,
    Read(io::Error),
    Stop(Stop),
}

impl From<Stop> for Fail {
    fn from(s: Stop) -> Fail {
        Fail::Stop(s)
    }
}

/// What went in and came out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sizes {
    pub packed: u64,
    pub size: u64,
}

/// How to pack.
#[derive(Clone, Debug)]
pub struct Settings {
    pub lzma: LzmaOptions,
    /// `.lzma` instead of `.xz`.
    pub old: bool,
    pub check: CheckType,
    /// Bytes of each block.
    pub block: Option<NonZeroU64>,
    /// So many blocks at a time, instead of one after the other.
    pub threads: Option<u32>,
}

/// The settings of a preset (`lzma_encoder_presets.c`).
pub fn preset(level: u32, extreme: bool) -> LzmaOptions {
    let mut o = LzmaOptions::with_preset(level);
    if extreme {
        o.mode = EncodeMode::Normal;
        o.mf = MfType::Bt4;
        (o.nice_len, o.depth_limit) = match level {
            3 | 5 => (192, 0),
            _ => (273, 512),
        };
    }
    o
}

impl Settings {
    /// The block size when several are packed at a time.
    pub fn block_size(&self) -> u64 {
        let dict = u64::from(self.lzma.dict_size);
        match self.block {
            Some(b) => b.get().max(dict),
            None => (3 * dict).max(1 << 20),
        }
    }

    /// The memory packing needs, in bytes.
    pub fn memory(&self) -> u64 {
        let one = u64::from(self.lzma.get_memory_usage()) * 1024;
        match self.threads {
            None => one,
            // a block being read, and for each thread one as it is and one packed
            Some(n) => u64::from(n)
                .saturating_mul(one.saturating_add(self.block_size().saturating_mul(2)))
                .saturating_add(self.block_size()),
        }
    }
}

/// A [`Target`] as a writer: what stopped it is kept.
struct Out<'a> {
    t: &'a mut dyn Target,
    stop: Option<Stop>,
    count: u64,
}

impl Write for Out<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self.t.put(b) {
            Ok(()) => {
                self.count += b.len() as u64;
                Ok(b.len())
            }
            Err(s) => {
                self.stop = Some(s);
                Err(io::Error::other("stopped"))
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// An encoder of the crate.
trait Encoder: Write {
    fn end(self) -> io::Result<()>;
}
impl<W: Write> Encoder for LzmaWriter<W> {
    fn end(self) -> io::Result<()> {
        self.finish().map(drop)
    }
}
impl<W: Write> Encoder for XzWriter<W> {
    fn end(self) -> io::Result<()> {
        self.finish().map(drop)
    }
}
impl<W: Write> Encoder for XzWriterMt<W> {
    fn end(self) -> io::Result<()> {
        self.finish().map(drop)
    }
}

/// Packs `src` into one stream. `cancelled` is asked while the threads work.
pub fn encode(
    src: &mut Source,
    t: &mut dyn Target,
    s: &Settings,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Sizes, Fail> {
    let mut out = Out {
        t,
        stop: None,
        count: 0,
    };
    let mut o = XzOptions {
        lzma_options: s.lzma.clone(),
        check_type: s.check,
        block_size: s.block,
        filters: Vec::new(),
    };
    let flag = Arc::new(AtomicBool::new(false));
    let r = match s.threads {
        _ if s.old => {
            let w = LzmaWriter::new_use_header(&mut out, &s.lzma, None);
            feed(src, w, None)
        }
        None => feed(src, XzWriter::new(&mut out, o), None),
        Some(n) => {
            o.set_block_size(NonZeroU64::new(s.block_size()));
            let w = XzWriterMt::new(&mut out, o, n).and_then(|mut w| {
                w.set_cancellation(flag.clone())?;
                Ok(w)
            });
            // the writer waits for its threads, maybe for minutes: somebody else has to look
            // whether the user wants an end
            let over = AtomicBool::new(false);
            std::thread::scope(|scope| {
                let watch = scope.spawn(|| {
                    while !over.load(Ordering::Relaxed) {
                        if cancelled() {
                            flag.store(true, Ordering::Relaxed);
                        }
                        std::thread::park_timeout(Duration::from_millis(50));
                    }
                });
                let r = feed(src, w, Some(&flag));
                over.store(true, Ordering::Relaxed);
                watch.thread().unpark();
                r
            })
        }
    };
    match (r, out.stop) {
        (Ok(size), _) => Ok(Sizes {
            packed: out.count,
            size,
        }),
        (_, Some(s)) => Err(s.into()),
        (Err(Fail::Read(_)), None) if s.threads.is_some() && cancelled() => {
            Err(Stop::Cancelled.into())
        }
        (Err(f), None) => Err(f),
    }
}

fn feed(
    src: &mut Source,
    w: io::Result<impl Encoder>,
    flag: Option<&AtomicBool>,
) -> Result<u64, Fail> {
    let mut w = w.map_err(Fail::Read)?;
    let mut size = 0;
    let r = loop {
        let b = match src.fill() {
            Ok(b) => b,
            Err(e) => break Err(e),
        };
        if b.is_empty() {
            break Ok(());
        }
        let n = b.len();
        if let Err(e) = w.write_all(b) {
            break Err(e);
        }
        size += n as u64;
        src.consume(n);
    };
    match r {
        Ok(()) => w.end().map(|()| size).map_err(Fail::Read),
        Err(e) => {
            // the threads stop where they are
            if let Some(f) = flag {
                f.store(true, Ordering::Relaxed);
            }
            Err(Fail::Read(e))
        }
    }
}

enum Stream {
    Xz(Box<XzStream>),
    Lzma(Box<LzmaStream>),
    /// No known format: copied.
    Copy,
}

impl Stream {
    fn process(&mut self, i: &[u8], o: &mut [u8], a: Action) -> io::Result<StreamResult> {
        match self {
            Stream::Xz(s) => s.process(i, o, a),
            Stream::Lzma(s) => s.process(i, o, a),
            Stream::Copy => {
                let n = i.len().min(o.len());
                o[..n].copy_from_slice(&i[..n]);
                Ok(StreamResult {
                    bytes_consumed: n,
                    bytes_produced: n,
                    status: if i.is_empty() && a == Action::Finish {
                        Status::StreamEnd
                    } else {
                        Status::Ok
                    },
                })
            }
        }
    }

    fn memory(&self) -> Option<u32> {
        match self {
            Stream::Xz(s) => s.memory_usage(),
            Stream::Lzma(s) => s.memory_usage(),
            Stream::Copy => Some(0),
        }
    }

    fn produced(&self) -> u64 {
        match self {
            Stream::Xz(s) => s.total_out(),
            Stream::Lzma(s) => s.total_out(),
            Stream::Copy => 0,
        }
    }
}

/// How to unpack.
#[derive(Clone, Copy, Debug)]
pub struct Unpack {
    pub format: Format,
    /// In bytes.
    pub limit: Option<u64>,
    /// Only the first stream; what follows is ignored.
    pub single: bool,
    /// What is of no known format is copied.
    pub copy: bool,
}

/// A decoder that has seen the headers, the first block's included.
pub struct Decoder {
    stream: Stream,
    /// The start of the input, read to find out the format.
    head: Vec<u8>,
    single: bool,
    ended: bool,
}

impl std::fmt::Debug for Decoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Decoder(ended: {})", self.ended)
    }
}

const MAGIC: [u8; 6] = [0xfd, b'7', b'z', b'X', b'Z', 0];
/// The length of a `.lzma` header.
const OLD_HEADER: usize = 13;

/// Whether this looks like a `.lzma` header (`is_format_lzma`): the format has no magic
/// number, so only the sizes that programs write are taken.
fn looks_old(h: &[u8]) -> bool {
    let Some(h) = h.first_chunk::<OLD_HEADER>() else {
        return false;
    };
    let (lc_lp, pb) = (h[0] % 45, h[0] / 45);
    // what liblzma decodes: lc + lp at most 4
    if pb > 4 || lc_lp / 9 + lc_lp % 9 > 4 {
        return false;
    }
    let dict = u32::from_le_bytes([h[1], h[2], h[3], h[4]]);
    let round = dict.is_power_of_two() || (dict.is_multiple_of(3) && (dict / 3).is_power_of_two());
    let size = u64::from_le_bytes([h[5], h[6], h[7], h[8], h[9], h[10], h[11], h[12]]);
    (dict == u32::MAX || round) && (size == u64::MAX || size <= 1 << 38)
}

impl Decoder {
    /// Reads the headers, so that what cannot be unpacked is known before anything is made.
    pub fn start(src: &mut Source, o: &Unpack) -> Result<Decoder, Fail> {
        let mut head = Vec::new();
        while head.len() < OLD_HEADER {
            match src.byte().map_err(Fail::Read)? {
                Some(b) => head.push(b),
                None => break,
            }
            // the magic number is enough: nothing more may come for a while
            if head.len() == MAGIC.len() && head == MAGIC {
                break;
            }
        }
        let kb = o
            .limit
            .map_or(u32::MAX, |l| u32::try_from(l / 1024).unwrap_or(u32::MAX));
        let stream = if o.format != Format::Lzma && head.starts_with(&MAGIC) {
            Stream::Xz(Box::new(XzStream::new_mem_limit(!o.single, kb)))
        } else if o.format != Format::Xz && looks_old(&head) {
            Stream::Lzma(Box::new(LzmaStream::new_mem_limit(kb, None)))
        } else if o.copy {
            Stream::Copy
        } else {
            return Err(Fail::Format);
        };
        let mut d = Decoder {
            stream,
            head,
            single: o.single,
            ended: false,
        };
        while d.stream.memory().is_none() && !d.ended {
            d.step(src, &mut []).1?;
        }
        Ok(d)
    }

    /// One call of the decoder: how many bytes it gave, and its error.
    fn step(&mut self, src: &mut Source, out: &mut [u8]) -> (usize, Result<(), Fail>) {
        let (input, buffered) = if self.head.is_empty() {
            match src.fill() {
                Ok(b) => (b, false),
                Err(e) => return (0, Err(Fail::Read(e))),
            }
        } else {
            (&self.head[..], true)
        };
        let action = if input.is_empty() {
            Action::Finish
        } else {
            Action::Run
        };
        let before = self.stream.produced();
        let r = match self.stream.process(input, out, action) {
            Ok(r) => r,
            Err(e) => {
                // what came before the error counts
                let n = (self.stream.produced() - before) as usize;
                return (n.min(out.len()), Err(self.why(&e)));
            }
        };
        let (i, o) = (r.bytes_consumed, r.bytes_produced);
        let none = input.is_empty();
        if buffered {
            self.head.drain(..i);
        } else {
            src.consume(i);
        }
        match r.status {
            Status::StreamEnd => self.ended = true,
            // no input is left, and there was room for more output
            Status::Ok if none && o == 0 && !out.is_empty() => return (o, Err(Fail::Ends)),
            Status::Ok => {}
        }
        (o, Ok(()))
    }

    fn why(&self, e: &io::Error) -> Fail {
        match e.kind() {
            io::ErrorKind::UnexpectedEof => Fail::Ends,
            io::ErrorKind::OutOfMemory => {
                Fail::Memory(u64::from(self.stream.memory().unwrap_or(0)) * 1024)
            }
            io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput => Fail::Options,
            _ => Fail::Data,
        }
    }

    /// Unpacks the rest into `t`. What comes before an error is written.
    pub fn run(mut self, src: &mut Source, t: &mut dyn Target) -> (Sizes, Result<(), Fail>) {
        let mut size = 0;
        let r = self.unpack(src, t, &mut size);
        let sizes = Sizes {
            packed: src.total - src.left() as u64 - self.head.len() as u64,
            size,
        };
        (sizes, r)
    }

    fn unpack(&mut self, src: &mut Source, t: &mut dyn Target, size: &mut u64) -> Result<(), Fail> {
        let mut out = vec![0; CHUNK];
        let mut have = 0;
        while !self.ended {
            let (n, r) = self.step(src, &mut out[have..]);
            have += n;
            if have == out.len() || r.is_err() || self.ended {
                t.put(&out[..have])?;
                *size += have as u64;
                have = 0;
            } else {
                t.put(&[])?;
            }
            r?;
        }
        // a `.lzma` file has nothing after its end; the decoder has looked a little further
        if let Stream::Lzma(s) = &self.stream
            && !self.single
            && (!s.unused_input().is_empty()
                || !self.head.is_empty()
                || !src.at_end().map_err(Fail::Read)?)
        {
            return Err(Fail::Data);
        }
        Ok(())
    }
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

    fn settings(level: u32, old: bool, threads: Option<u32>) -> Settings {
        Settings {
            lzma: preset(level, false),
            old,
            check: CheckType::Crc64,
            block: None,
            threads,
        }
    }

    fn pack(data: &[u8], s: &Settings) -> Vec<u8> {
        let (mut r, mut m) = (data, Mem(Vec::new()));
        let e = encode(&mut Source::new(&mut r), &mut m, s, &|| false).unwrap();
        assert_eq!((e.size, e.packed), (data.len() as u64, m.0.len() as u64));
        m.0
    }

    const ANY: Unpack = Unpack {
        format: Format::Auto,
        limit: None,
        single: false,
        copy: false,
    };

    fn unpack(data: &[u8], o: Unpack) -> (Vec<u8>, Result<(), Fail>) {
        let (mut r, mut m) = (data, Mem(Vec::new()));
        let mut src = Source::new(&mut r);
        let (s, e) = match Decoder::start(&mut src, &o) {
            Ok(d) => d.run(&mut src, &mut m),
            Err(f) => (Sizes::default(), Err(f)),
        };
        assert_eq!(s.size, m.0.len() as u64);
        if e.is_ok() && !o.single {
            assert_eq!(s.packed, data.len() as u64);
        }
        (m.0, e)
    }

    fn sample(n: u32) -> Vec<u8> {
        (0..n)
            .flat_map(|i| (i.wrapping_mul(2_654_435_761) >> 12).to_le_bytes())
            .collect()
    }

    #[test]
    fn there_and_back() {
        for data in [
            vec![],
            b"hello\n".to_vec(),
            vec![b'a'; 300_000],
            sample(70_000),
        ] {
            for (level, old, threads) in [
                (0, false, None),
                (6, false, None),
                (6, true, None),
                (1, false, Some(2)),
            ] {
                let p = pack(&data, &settings(level, old, threads));
                let (b, e) = unpack(&p, ANY);
                assert!(e.is_ok() && b == data, "{} {level} {old} {e:?}", data.len());
            }
        }
    }

    #[test]
    fn checks_and_blocks() {
        let data = sample(100_000);
        for check in [CheckType::None, CheckType::Crc32, CheckType::Sha256] {
            let s = Settings {
                check,
                block: NonZeroU64::new(1 << 18),
                ..settings(0, false, None)
            };
            let (b, e) = unpack(&pack(&data, &s), ANY);
            assert!(e.is_ok() && b == data);
        }
    }

    #[test]
    fn ends() {
        let x = pack(b"hello\n", &settings(6, false, None));
        let l = pack(b"hello\n", &settings(6, true, None));
        // streams, and zeros between them
        let (b, e) = unpack(&[&x[..], &[0; 8], &x, &[0; 4]].concat(), ANY);
        assert!(e.is_ok() && b == b"hello\nhello\n", "{e:?}");
        for tail in [&b"junk"[..], &[0; 3], &[0, 0, 0, 1]] {
            let (b, e) = unpack(&[&x[..], tail].concat(), ANY);
            assert!(
                matches!(e, Err(Fail::Data | Fail::Ends)) && b == b"hello\n",
                "{e:?}"
            );
            let (b, e) = unpack(&[&l[..], tail].concat(), ANY);
            assert!(matches!(e, Err(Fail::Data)) && b == b"hello\n", "{e:?}");
            let one = Unpack {
                single: true,
                ..ANY
            };
            for p in [&x, &l] {
                let (b, e) = unpack(&[&p[..], tail].concat(), one);
                assert!(e.is_ok() && b == b"hello\n", "{e:?}");
            }
        }
        for n in 0..x.len() {
            let e = unpack(&x[..n], ANY).1;
            match n {
                0..6 => assert!(matches!(e, Err(Fail::Format)), "{n} {e:?}"),
                _ => assert!(matches!(e, Err(Fail::Ends)), "{n} {e:?}"),
            }
        }
        for n in 0..l.len() {
            let e = unpack(&l[..n], ANY).1;
            match n {
                0..13 => assert!(matches!(e, Err(Fail::Format)), "{n} {e:?}"),
                _ => assert!(matches!(e, Err(Fail::Ends)), "{n} {e:?}"),
            }
        }
        // every byte counts
        for i in 0..x.len() {
            let mut bad = x.clone();
            bad[i] ^= 1;
            assert!(unpack(&bad, ANY).1.is_err(), "{i}");
        }
    }

    #[test]
    fn formats() {
        let x = pack(b"hello\n", &settings(6, false, None));
        let l = pack(b"hello\n", &settings(6, true, None));
        let only = |format| Unpack { format, ..ANY };
        assert!(matches!(
            unpack(&x, only(Format::Lzma)).1,
            Err(Fail::Format)
        ));
        assert!(matches!(unpack(&l, only(Format::Xz)).1, Err(Fail::Format)));
        assert!(unpack(&x, only(Format::Xz)).1.is_ok());
        assert!(unpack(&l, only(Format::Lzma)).1.is_ok());
        let copy = Unpack { copy: true, ..ANY };
        for data in [&b""[..], b"x", b"plain text, longer than a header\n"] {
            let (b, e) = unpack(data, copy);
            assert!(e.is_ok() && b == data);
        }
        assert_eq!(unpack(&x, copy).0, b"hello\n");
    }

    #[test]
    fn the_memory_limit() {
        for old in [false, true] {
            let p = pack(b"hello\n", &settings(6, old, None));
            let with = |limit| Unpack {
                limit: Some(limit),
                ..ANY
            };
            let Err(Fail::Memory(n)) = unpack(&p, with(1 << 20)).1 else {
                panic!("no limit");
            };
            assert!((8 << 20..9 << 20).contains(&n), "{n}");
            assert!(unpack(&p, with(n)).1.is_ok());
            assert!(unpack(&p, with(n - 1)).1.is_err());
        }
    }

    #[test]
    fn what_looks_like_lzma() {
        let h = |p: u8, d: u32, s: u64| [&[p][..], &d.to_le_bytes(), &s.to_le_bytes()].concat();
        assert!(looks_old(&h(93, 1 << 23, u64::MAX)));
        assert!(looks_old(&h(93, 3 << 20, 5)));
        assert!(looks_old(&h(93, u32::MAX, 1 << 38)));
        assert!(!looks_old(&h(93, 0, 5)));
        assert!(!looks_old(&h(93, 5 << 20, 5)));
        assert!(!looks_old(&h(93, 1 << 20, (1 << 38) + 1)));
        assert!(!looks_old(&h(225, 1 << 20, 5)));
        assert!(!looks_old(&h(8, 1 << 20, 5)));
        assert!(!looks_old(&h(93, 1 << 20, 5)[..12]));
    }
}
