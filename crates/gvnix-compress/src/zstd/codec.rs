//! The Zstandard format around the C library (`fileio.c`).

use super::header::{MAGIC, SKIPPABLE, header, length, skippable};
use super::{Fail, Sizes, Unpack};
use crate::frame::{CHUNK, Source, Stop, Target};
use ::zstd::zstd_safe::zstd_sys::ZSTD_EndDirective;
use ::zstd::zstd_safe::{
    self, CCtx, CParameter, DCtx, DParameter, InBuffer, OutBuffer, get_error_name,
};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

/// What the library gives out at a time.
const OUT: usize = 2 * CHUNK;

/// How to pack.
#[derive(Clone, Copy, Debug, Default)]
pub struct Settings {
    pub level: i32,
    /// Threads besides the one that reads and writes; 0: none.
    pub workers: u32,
    /// Bytes for each of them at a time; 0: as the level needs them.
    pub job: u32,
    /// Look for matches far back, in a window of two to this power.
    pub long: Option<u32>,
    pub check: bool,
    /// The header says how long the data is, if `size` is known.
    pub content_size: bool,
    /// The bytes to come.
    pub size: Option<u64>,
}

fn library(code: usize) -> Fail {
    Fail::Library(get_error_name(code))
}

/// The highest level.
pub fn max_level() -> i32 {
    zstd_safe::max_c_level()
}

fn context(s: &Settings) -> Result<CCtx<'static>, Fail> {
    let mut c = CCtx::create();
    let mut set = |p| c.set_parameter(p).map(drop).map_err(library);
    set(CParameter::CompressionLevel(s.level))?;
    set(CParameter::ChecksumFlag(s.check))?;
    set(CParameter::ContentSizeFlag(s.content_size))?;
    if let Some(log) = s.long {
        set(CParameter::EnableLongDistanceMatching(true))?;
        set(CParameter::WindowLog(log))?;
    }
    if s.workers > 0 {
        set(CParameter::NbWorkers(s.workers))?;
        if s.job > 0 {
            set(CParameter::JobSize(s.job))?;
        }
    }
    c.set_pledged_src_size(s.size).map_err(library)?;
    Ok(c)
}

/// Packs all of `input`, or with `end` what is still inside, and gives the pieces to `put`.
fn step(
    c: &mut CCtx<'_>,
    input: &[u8],
    end: bool,
    out: &mut [u8],
    put: &mut dyn FnMut(&[u8]) -> Result<(), Fail>,
) -> Result<(), Fail> {
    let op = match end {
        true => ZSTD_EndDirective::ZSTD_e_end,
        false => ZSTD_EndDirective::ZSTD_e_continue,
    };
    let mut i = InBuffer::around(input);
    loop {
        let (r, n) = {
            let mut o = OutBuffer::around(&mut *out);
            let r = c.compress_stream2(&mut o, &mut i, op);
            (r, o.pos())
        };
        put(&out[..n])?;
        let left = r.map_err(library)?;
        if if end {
            left == 0
        } else {
            i.pos() == input.len()
        } {
            return Ok(());
        }
    }
}

/// Packs `src` into one frame. `cancelled` is asked while threads work.
pub fn encode(
    src: &mut Source<'_>,
    t: &mut dyn Target,
    s: &Settings,
    cancelled: &dyn Fn() -> bool,
) -> Result<Sizes, Fail> {
    let mut c = context(s)?;
    let mut sizes = Sizes::default();
    let mut put = |b: &[u8]| {
        sizes.packed += b.len() as u64;
        t.put(b).map_err(Fail::Stop)
    };
    let mut size = 0;
    if s.workers == 0 {
        let mut out = vec![0; OUT];
        loop {
            let b = src.fill().map_err(Fail::Read)?;
            let (n, end) = (b.len(), b.is_empty());
            size += n as u64;
            fits(s, size, end)?;
            step(&mut c, b, end, &mut out, &mut put)?;
            src.consume(n);
            if end {
                break;
            }
        }
    } else {
        // The library waits for its threads, maybe for a minute, and can not be interrupted:
        // it gets a thread of its own, which is left behind when the user wants an end.
        let (to, from) = worker(c);
        loop {
            if cancelled() {
                return Err(Stop::Cancelled.into());
            }
            let b = src.fill().map_err(Fail::Read)?;
            let (n, end) = (b.len(), b.is_empty());
            size += n as u64;
            fits(s, size, end)?;
            to.send(b.to_vec()).map_err(|_| library(0))?;
            src.consume(n);
            while let Some(b) = answer(&from, cancelled)? {
                put(&b)?;
            }
            if end {
                break;
            }
        }
    }
    sizes.size = size;
    Ok(sizes)
}

/// A file that is longer or shorter than the header is going to say cannot be packed.
fn fits(s: &Settings, size: u64, end: bool) -> Result<(), Fail> {
    match s.size {
        Some(n) if size > n || (end && size != n) => Err(Fail::Changed),
        _ => Ok(()),
    }
}

/// A piece of output; `None`: all of this input is taken.
type Answer = Result<Option<Vec<u8>>, Fail>;

fn worker(mut c: CCtx<'static>) -> (SyncSender<Vec<u8>>, Receiver<Answer>) {
    let (to, input) = sync_channel::<Vec<u8>>(1);
    let (output, from) = sync_channel::<Answer>(1);
    std::thread::spawn(move || {
        let mut out = vec![0; OUT];
        // nobody listens any more: the other side has given up
        while let Ok(b) = input.recv() {
            let r = step(
                &mut c,
                &b,
                b.is_empty(),
                &mut out,
                &mut |p| match p.is_empty() || output.send(Ok(Some(p.to_vec()))).is_ok() {
                    true => Ok(()),
                    false => Err(Fail::Stop(Stop::Cancelled)),
                },
            );
            if output.send(r.map(|()| None)).is_err() {
                return;
            }
        }
    });
    (to, from)
}

fn answer(from: &Receiver<Answer>, cancelled: &dyn Fn() -> bool) -> Answer {
    loop {
        match from.recv_timeout(Duration::from_millis(50)) {
            Ok(a) => return a,
            Err(RecvTimeoutError::Timeout) if !cancelled() => {}
            Err(RecvTimeoutError::Timeout) => return Err(Stop::Cancelled.into()),
            Err(RecvTimeoutError::Disconnected) => return Err(library(0)),
        }
    }
}

/// A decoder that has seen the first header.
pub struct Decoder {
    c: DCtx<'static>,
    limit: u64,
    copy: bool,
    /// The start of a frame, read to find out what it is.
    head: Vec<u8>,
    next: Next,
}

impl std::fmt::Debug for Decoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Decoder({:?})", self.next)
    }
}

/// What comes next in the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Frame,
    /// Something else, to be copied to the end.
    Copy,
    End,
}

impl Decoder {
    /// Reads the first header, so that what cannot be unpacked is known before anything is
    /// made.
    pub fn start(src: &mut Source<'_>, o: &Unpack) -> Result<Decoder, Fail> {
        let mut c = DCtx::create();
        // the limit is looked at here, to the byte
        let log = if cfg!(target_pointer_width = "64") {
            31
        } else {
            30
        };
        c.set_parameter(DParameter::WindowLogMax(log))
            .map_err(library)?;
        let mut d = Decoder {
            c,
            limit: o.limit,
            copy: o.copy,
            head: Vec::new(),
            next: Next::End,
        };
        d.next = d.look(src)?;
        match d.next {
            Next::End => Err(Fail::Empty),
            _ => Ok(d),
        }
    }

    /// Reads up to `n` bytes of a header; `false`: there are not so many.
    fn more(&mut self, src: &mut Source<'_>, n: usize) -> Result<bool, Fail> {
        while self.head.len() < n {
            match src.byte().map_err(Fail::Read)? {
                Some(b) => self.head.push(b),
                None => return Ok(false),
            }
        }
        Ok(true)
    }

    /// Finds out what comes next.
    fn look(&mut self, src: &mut Source<'_>) -> Result<Next, Fail> {
        self.head.clear();
        if !self.more(src, 4)? {
            return match self.head.len() {
                0 => Ok(Next::End),
                _ if self.copy => Ok(Next::Copy),
                _ => Err(Fail::Short),
            };
        }
        match self.head[..] {
            _ if skippable(&self.head) => {
                if !self.more(src, SKIPPABLE)? {
                    return Err(Fail::Ends);
                }
            }
            _ if self.head == MAGIC => {
                if !self.more(src, 5)? || !self.more(src, length(self.head[4]))? {
                    return Err(Fail::Ends);
                }
                let h = header(&self.head);
                // a reserved bit: the library has its own word for that
                if h.window > self.limit && self.head[4] & 8 == 0 {
                    return Err(Fail::Window(h.window));
                }
            }
            [0x1f, 0x8b, ..] => return Err(Fail::Foreign("gzip")),
            [0xfd, 0x37, ..] | [0x5d, 0, ..] => return Err(Fail::Foreign("xz/lzma")),
            [0x04, 0x22, 0x4d, 0x18] => return Err(Fail::Foreign("lz4")),
            _ if self.copy => return Ok(Next::Copy),
            _ => return Err(Fail::Format),
        }
        Ok(Next::Frame)
    }

    /// Unpacks the rest into `t`. What comes before an error is written.
    pub fn run(mut self, src: &mut Source<'_>, t: &mut dyn Target) -> (Sizes, Result<(), Fail>) {
        let mut size = 0;
        let r = self.unpack(src, &mut |b: &[u8]| {
            t.put(b)?;
            size += b.len() as u64;
            Ok(())
        });
        let packed = src.total - src.left() as u64;
        let copied = self.next == Next::Copy;
        if copied {
            size = 0;
        }
        (
            Sizes {
                packed,
                size,
                copied,
            },
            r,
        )
    }

    fn unpack(
        &mut self,
        src: &mut Source<'_>,
        put: &mut dyn FnMut(&[u8]) -> Result<(), Fail>,
    ) -> Result<(), Fail> {
        let mut out = vec![0; OUT];
        loop {
            match self.next {
                Next::End => return Ok(()),
                Next::Frame => self.frame(src, &mut out, put)?,
                Next::Copy => {
                    put(&self.head)?;
                    loop {
                        let b = src.fill().map_err(Fail::Read)?;
                        if b.is_empty() {
                            return Ok(());
                        }
                        put(b)?;
                        let n = b.len();
                        src.consume(n);
                    }
                }
            }
            self.next = self.look(src)?;
        }
    }

    fn frame(
        &mut self,
        src: &mut Source<'_>,
        out: &mut [u8],
        put: &mut dyn FnMut(&[u8]) -> Result<(), Fail>,
    ) -> Result<(), Fail> {
        let mut head = &self.head[..];
        let mut full = false;
        loop {
            let b = match head {
                [] => src.fill().map_err(Fail::Read)?,
                h => h,
            };
            if b.is_empty() && !full {
                return Err(Fail::Ends);
            }
            let mut i = InBuffer::around(b);
            let (r, n) = {
                let mut o = OutBuffer::around(&mut *out);
                let r = self.c.decompress_stream(&mut o, &mut i);
                (r, o.pos())
            };
            let used = i.pos();
            full = n == out.len();
            match head {
                [] => src.consume(used),
                h => head = &h[used..],
            }
            put(&out[..n])?;
            if r.map_err(library)? == 0 {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    struct Mem(Vec<u8>);
    impl Target for Mem {
        fn put(&mut self, b: &[u8]) -> Result<(), Stop> {
            self.0.extend_from_slice(b);
            Ok(())
        }
    }

    fn settings(level: i32) -> Settings {
        Settings {
            level,
            check: true,
            content_size: true,
            ..Settings::default()
        }
    }

    fn pack(data: &[u8], s: &Settings) -> Vec<u8> {
        let (mut r, mut m) = (data, Mem(Vec::new()));
        let e = encode(&mut Source::new(&mut r), &mut m, s, &|| false).unwrap();
        assert_eq!((e.size, e.packed), (data.len() as u64, m.0.len() as u64));
        m.0
    }

    fn unpack(data: &[u8], limit: u64, copy: bool) -> (Vec<u8>, Result<(), Fail>) {
        let (mut r, mut m) = (data, Mem(Vec::new()));
        let mut src = Source::new(&mut r);
        let o = Unpack { limit, copy };
        let e = match Decoder::start(&mut src, &o) {
            Ok(d) => {
                let (s, e) = d.run(&mut src, &mut m);
                let size = if s.copied { 0 } else { m.0.len() as u64 };
                assert_eq!(s.size, size);
                e
            }
            Err(f) => Err(f),
        };
        (m.0, e)
    }

    fn sample(n: u32) -> Vec<u8> {
        (0..n)
            .flat_map(|i| (i.wrapping_mul(2_654_435_761) >> 12).to_le_bytes())
            .collect()
    }

    const ANY: u64 = 1 << 27;

    #[test]
    fn there_and_back() {
        for data in [
            vec![],
            b"hello\n".to_vec(),
            vec![b'a'; 300_000],
            sample(300_000),
        ] {
            for s in [
                settings(-5),
                settings(3),
                settings(12),
                Settings {
                    workers: 2,
                    job: 1 << 20,
                    ..settings(3)
                },
                Settings {
                    long: Some(27),
                    ..settings(3)
                },
                Settings {
                    size: Some(data.len() as u64),
                    ..settings(3)
                },
            ] {
                let p = pack(&data, &s);
                let (u, r) = unpack(&p, ANY, false);
                assert!(r.is_ok() && u == data, "{s:?}: {r:?}");
            }
        }
    }

    #[test]
    fn a_file_that_changes() {
        for (n, workers) in [(5, 0), (7, 0), (7, 1), (0, 0)] {
            let s = Settings {
                size: Some(n),
                workers,
                ..settings(3)
            };
            let mut r = &b"hello\n"[..];
            let e = encode(&mut Source::new(&mut r), &mut Mem(vec![]), &s, &|| false);
            assert!(matches!(e, Err(Fail::Changed)), "{n}: {e:?}");
        }
    }

    #[test]
    fn several_frames_and_others() {
        let a = pack(b"hello\n", &settings(3));
        let skip = [0x50, 0x2a, 0x4d, 0x18, 3, 0, 0, 0, 1, 2, 3];
        let (u, r) = unpack(&[&a[..], &skip, &a].concat(), ANY, false);
        assert!(r.is_ok() && u == b"hello\nhello\n");
        let (u, r) = unpack(&[&a[..], b"plain"].concat(), ANY, true);
        assert!(r.is_ok() && u == b"hello\nplain");
        let (u, r) = unpack(&[&a[..], b"plain"].concat(), ANY, false);
        assert!(matches!(r, Err(Fail::Format)) && u == b"hello\n");
        let (u, r) = unpack(b"pl", ANY, true);
        assert!(r.is_ok() && u == b"pl");
        for (b, want) in [
            (&b""[..], "Empty"),
            (b"pl", "Short"),
            (b"plain", "Format"),
            (&[0x1f, 0x8b, 8, 0], "Foreign(\"gzip\")"),
            (&skip[..6], "Ends"),
            (&skip[..10], "Ends"),
        ] {
            let e = unpack(b, ANY, false).1.unwrap_err();
            assert_eq!(format!("{e:?}"), want);
        }
    }

    #[test]
    fn broken_data() {
        let data = sample(20_000);
        let p = pack(&data, &settings(3));
        for n in 1..40 {
            let (u, r) = unpack(&p[..p.len() * n / 40], ANY, false);
            assert!(r.is_err() && data.starts_with(&u), "{n}");
        }
        for i in (4..p.len()).step_by(97) {
            let mut bad = p.clone();
            bad[i] ^= 4;
            let (_, r) = unpack(&bad, ANY, false);
            assert!(r.is_err(), "{i}");
        }
    }

    #[test]
    fn a_window_over_the_limit() {
        let p = pack(&sample(3000), &settings(3));
        let (_, r) = unpack(&p, 1 << 10, false);
        assert!(matches!(r, Err(Fail::Window(2_097_152))), "{r:?}");
    }

    #[test]
    fn threads_are_left_when_the_user_wants_an_end() {
        struct Endless;
        impl std::io::Read for Endless {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                for (i, b) in b.iter_mut().enumerate() {
                    *b = ((i * i) >> 7) as u8;
                }
                Ok(b.len())
            }
        }
        // by then the threads have more than they can do
        let (start, end) = (Instant::now(), Duration::from_millis(1500));
        let s = Settings {
            workers: 2,
            ..settings(19)
        };
        let r = encode(
            &mut Source::new(&mut Endless),
            &mut Mem(Vec::new()),
            &s,
            &|| start.elapsed() > end,
        );
        assert!(matches!(r, Err(Fail::Stop(Stop::Cancelled))), "{r:?}");
        assert!(start.elapsed() < end * 2);
    }
}
