//! The external merge sort: lines are gathered in a buffer of bounded size; a full buffer
//! is sorted and written to a temporary file (a run); the runs are merged, at most
//! `--batch-size` at a time, into the output. A run is held by name and opened only for
//! the merge that takes it, so the number of runs is not the number of open descriptors.
//! Memory stays within the `-S` budget (plus one read buffer per merged run), whatever the
//! input size.

use crate::cmp::Cmp;
use crate::encode::{Enc, Encoder, KeyEncoder, pick_encoder};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{AuthFs, ReadHandle, WriteHandle};
use std::cmp::Ordering;
use std::io::{self, Read, Write};

/// Why the work stopped early.
#[derive(Debug)]
pub enum Fatal {
    /// The downstream stopped reading (a gvnix pipeline): not an error.
    Stop,
    /// The reader of stdout went away (GNU dies of SIGPIPE): status 141.
    Pipe,
    /// GNU's `sort: WHAT: FILE: strerror` (`sort_die`), status 2.
    Die {
        what: &'static str,
        file: OsString,
        err: io::Error,
    },
    /// A formatted message (with an I/O error behind it, when there is one), status 2.
    Msg(String, Option<io::Error>),
    /// The output could not be written: GNU's `write failed: FILE: …` (or, when all of
    /// it fitted stdio's buffer, `fflush failed: FILE: …`), then `write error`, status 2.
    Write {
        file: OsString,
        err: io::Error,
        small: bool,
    },
    Cancelled,
}

/// The accounting cost of one line besides its bytes (its `Line` entry).
pub const LINE_COST: usize = std::mem::size_of::<Line>();

/// A line in the buffer: its bytes (without the terminator) at `pos..pos + len`, and its
/// encoding (first key, prefix; [`crate::encode`]), filled in when the buffer is sorted.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub pos: u32,
    pub len: u32,
    pub enc: Enc,
}

/// The lines read so far, each followed by its terminator in `data`.
pub struct Buf {
    pub data: Vec<u8>,
    pub lines: Vec<Line>,
    /// Start of the line being read (not yet terminated).
    partial: usize,
    budget: usize,
    /// After [`Buf::sort`]: where each sorted chunk of `lines` ends (chunks are sorted
    /// apart, on several threads, and merged as they are read: [`Cursor`]).
    chunks: Vec<usize>,
}

/// Fewer lines per thread are not worth a thread, as GNU's `SUBTHREAD_LINES_HEURISTIC`.
/// GNU uses 128 Ki lines; gvnix uses 32 Ki because a spilled buffer is re-read through
/// the chunk merge, and the extra parallel sort of the bigger chunks costs more than the
/// deeper merge does (measured on a 36 MiB `-n` sort, job 357).
pub const MIN_CHUNK_LINES: usize = 32 * 1024;

/// The largest buffer: line positions are 32-bit.
const MAX_BUF: usize = u32::MAX as usize;

impl Buf {
    pub fn new(budget: usize) -> Buf {
        Buf {
            data: Vec::new(),
            lines: Vec::new(),
            partial: 0,
            budget: budget.min(MAX_BUF),
            chunks: Vec::new(),
        }
    }

    pub fn used(&self) -> usize {
        self.data.len() + self.lines.len() * LINE_COST
    }

    /// Whether `n` more bytes and a line fit (an empty buffer always takes a line).
    pub fn fits(&self, n: usize) -> bool {
        self.lines.is_empty() || self.used() + n + LINE_COST <= self.budget
    }

    pub fn line(&self, l: &Line) -> &[u8] {
        let p = l.pos as usize;
        &self.data[p..p + l.len as usize]
    }

    /// Appends bytes of the current (unterminated) line.
    pub fn push_partial(&mut self, b: &[u8]) {
        self.data.extend_from_slice(b);
    }

    /// Ends the current line (its terminator is appended).
    pub fn end_line(&mut self, eol: u8) {
        let pos = self.partial;
        let len = self.data.len() - pos;
        self.data.push(eol);
        self.partial = self.data.len();
        self.lines.push(Line {
            pos: pos as u32,
            len: len as u32,
            enc: Enc::default(),
        });
    }

    /// Adds a whole line (the caller checked that it fits).
    pub fn push_line(&mut self, l: &[u8], eol: u8) {
        self.push_partial(l);
        self.end_line(eol);
    }

    /// Forgets the complete lines, keeping the current partial one.
    pub fn clear_lines(&mut self) {
        self.data.drain(..self.partial);
        self.partial = 0;
        self.lines.clear();
        self.chunks.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Sorts the lines: each is encoded once, then the buffer is sorted as up to
    /// `threads` chunks of at least [`MIN_CHUNK_LINES`] lines, in parallel; read it with a
    /// [`Cursor`], which merges the chunks.
    pub fn sort(&mut self, cmp: &Cmp, ctx: &RunCtx, threads: usize) {
        self.sort_chunked(cmp, ctx, threads, MIN_CHUNK_LINES);
    }

    pub fn sort_chunked(&mut self, cmp: &Cmp, ctx: &RunCtx, threads: usize, min_chunk: usize) {
        let stable = cmp.stable || cmp.unique;
        match pick_encoder(cmp) {
            Encoder::WholeLine(e) => self.sort_with(&e, false, ctx, threads, min_chunk),
            Encoder::FirstKey(e) => self.sort_with(&e, stable, ctx, threads, min_chunk),
            Encoder::Plain(e) => self.sort_with(&e, stable, ctx, threads, min_chunk),
        }
    }

    fn sort_with<E: KeyEncoder + Sync>(
        &mut self,
        e: &E,
        stable: bool,
        ctx: &RunCtx,
        threads: usize,
        min_chunk: usize,
    ) {
        let n = self.lines.len();
        let k = threads
            .min(ctx.workers())
            .min(n.div_ceil(min_chunk.max(1)))
            .max(1);
        let size = n.div_ceil(k).max(1);
        let data = &self.data;
        let get = |l: &Line| {
            let p = l.pos as usize;
            &data[p..p + l.len as usize]
        };
        let chunks: Vec<&mut [Line]> = self.lines.chunks_mut(size).collect();
        let lens = ctx.par_map(k, chunks, |ch: &mut [Line]| {
            for l in ch.iter_mut() {
                l.enc = e.encode(get(l));
            }
            let by = |a: &Line, b: &Line| e.compare(get(a), &a.enc, get(b), &b.enc);
            if stable {
                ch.sort_by(by);
            } else {
                ch.sort_unstable_by(by);
            }
            ch.len()
        });
        self.chunks = lens
            .iter()
            .scan(0, |end, l| {
                *end += l;
                Some(*end)
            })
            .collect();
    }
}

/// Reads a sorted [`Buf`] in order: its chunks merged on the fly (the smallest current
/// line first; ties go to the earlier chunk, which holds earlier input, so `-s` holds).
pub struct Cursor {
    pos: Vec<usize>,
    end: Vec<usize>,
    /// The chunks not yet read to the end, smallest current line first.
    ord: Vec<usize>,
}

impl Cursor {
    pub fn new<E: KeyEncoder>(buf: &Buf, e: &E) -> Cursor {
        let mut start = 0;
        let (mut pos, mut end) = (Vec::new(), Vec::new());
        for &c in &buf.chunks {
            pos.push(start);
            end.push(c);
            start = c;
        }
        let mut cur = Cursor {
            pos,
            end,
            ord: Vec::new(),
        };
        for c in 0..cur.pos.len() {
            if cur.pos[c] < cur.end[c] {
                cur.place(buf, e, c, 0);
            }
        }
        cur
    }

    #[inline]
    pub fn current<'b>(&self, buf: &'b Buf) -> Option<&'b Line> {
        self.ord.first().map(|&c| &buf.lines[self.pos[c]])
    }

    pub fn advance<E: KeyEncoder>(&mut self, buf: &Buf, e: &E) {
        if self.ord.is_empty() {
            return;
        }
        let c = self.ord.remove(0);
        self.pos[c] += 1;
        if self.pos[c] < self.end[c] {
            self.place(buf, e, c, 0);
        }
    }

    /// Inserts chunk `c` into `ord[from..]` after every chunk whose line is smaller, or
    /// equal and from an earlier chunk.
    fn place<E: KeyEncoder>(&mut self, buf: &Buf, e: &E, c: usize, from: usize) {
        if self.ord.is_empty() {
            self.ord.push(c);
            return;
        }
        let lc = &buf.lines[self.pos[c]];
        let a = buf.line(lc);
        let at = from
            + self.ord[from..].partition_point(|&d| {
                let ld = &buf.lines[self.pos[d]];
                match e.compare(buf.line(ld), &ld.enc, a, &lc.enc) {
                    Ordering::Less => true,
                    Ordering::Equal => d < c,
                    Ordering::Greater => false,
                }
            });
        self.ord.insert(at, c);
    }
}

/// Where the sorted lines go.
pub enum Dest<'a> {
    Stdout(&'a mut StageIo),
    /// `-o FILE` (opened, not yet truncated).
    File(WriteHandle, OsString),
}

/// A buffered writer of lines.
pub struct Sink<'a> {
    dest: Dest<'a>,
    buf: Vec<u8>,
    eol: u8,
    /// `--debug` annotations (stdout only).
    debug: Option<&'a Cmp>,
    /// Bytes handed to the destination so far.
    written: u64,
}

const OUT_BUF: usize = 256 * 1024;

impl<'a> Sink<'a> {
    pub fn new(dest: Dest<'a>, eol: u8, debug: Option<&'a Cmp>) -> Sink<'a> {
        Sink {
            dest,
            buf: Vec::with_capacity(OUT_BUF),
            eol,
            debug,
            written: 0,
        }
    }

    #[inline]
    pub fn line(&mut self, l: &[u8]) -> Result<(), Fatal> {
        match self.debug {
            Some(cmp) => crate::debug::annotate(cmp, l, &mut self.buf),
            None => {
                self.buf.extend_from_slice(l);
                self.buf.push(self.eol);
            }
        }
        if self.buf.len() >= OUT_BUF {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Fatal> {
        if self.buf.is_empty() {
            return Ok(());
        }
        // stdio's buffer: GNU's error shows at its first flush (one of BUFSIZ bytes)
        let small = self.written + self.buf.len() as u64 <= 4096;
        self.written += self.buf.len() as u64;
        let r = match &mut self.dest {
            Dest::Stdout(io) => {
                if io.out().bytes(&self.buf) == Flow::Stop {
                    return Err(match io.out().take_error() {
                        None => Fatal::Stop,
                        Some(e) if e.kind() == io::ErrorKind::BrokenPipe => Fatal::Pipe,
                        Some(e) => Fatal::Write {
                            file: "standard output".into(),
                            err: e,
                            small,
                        },
                    });
                }
                Ok(())
            }
            Dest::File(h, name) => h.write_all(&self.buf).map_err(|e| Fatal::Write {
                file: name.clone(),
                err: e,
                small,
            }),
        };
        self.buf.clear();
        r
    }

    /// Flushes everything.
    pub fn finish(mut self) -> Result<(), Fatal> {
        self.flush()?;
        match self.dest {
            Dest::Stdout(io) => {
                if io.out().flush() == Flow::Stop {
                    return Err(match io.out().take_error() {
                        None => Fatal::Stop,
                        Some(e) if e.kind() == io::ErrorKind::BrokenPipe => Fatal::Pipe,
                        Some(e) => Fatal::Write {
                            file: "standard output".into(),
                            err: e,
                            small: self.written <= 4096,
                        },
                    });
                }
                Ok(())
            }
            Dest::File(mut h, name) => h.flush().map_err(|e| Fatal::Write {
                file: name,
                err: e,
                small: self.written <= 4096,
            }),
        }
    }
}

/// Where `drain` puts lines: the output ([`Sink`]) or a run ([`RunWriter`]).
pub trait LineOut {
    fn line(&mut self, l: &[u8]) -> Result<(), Fatal>;
}

impl LineOut for Sink<'_> {
    fn line(&mut self, l: &[u8]) -> Result<(), Fatal> {
        Sink::line(self, l)
    }
}

/// The run format's version: the first byte of every run.
pub const RUN_VERSION: u8 = 1;

/// Encodes a run: [`RUN_VERSION`], then each record as its length (LEB128) and its bytes.
/// A run is a self-describing byte stream: any `Write` can carry it (a temporary file
/// today; a port, later), and [`RunReader`] reads it back from any `Read`.
pub struct RunWriter<W: Write> {
    w: W,
    name: OsString,
    buf: Vec<u8>,
}

impl<W: Write> RunWriter<W> {
    pub fn new(w: W, name: OsString) -> RunWriter<W> {
        let mut buf = Vec::with_capacity(OUT_BUF);
        buf.push(RUN_VERSION);
        RunWriter { w, name, buf }
    }

    fn flush_buf(&mut self) -> Result<(), Fatal> {
        self.w.write_all(&self.buf).map_err(|e| Fatal::Die {
            what: "write failed",
            file: self.name.clone(),
            err: e,
        })?;
        self.buf.clear();
        Ok(())
    }

    /// Writes what is buffered and gives the writer back.
    pub fn finish(mut self) -> Result<W, Fatal> {
        self.flush_buf()?;
        self.w.flush().map_err(|e| Fatal::Die {
            what: "write failed",
            file: self.name.clone(),
            err: e,
        })?;
        Ok(self.w)
    }
}

impl<W: Write> LineOut for RunWriter<W> {
    fn line(&mut self, l: &[u8]) -> Result<(), Fatal> {
        let mut n = l.len() as u64;
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                self.buf.push(b);
                break;
            }
            self.buf.push(b | 0x80);
        }
        self.buf.extend_from_slice(l);
        if self.buf.len() >= OUT_BUF {
            self.flush_buf()?;
        }
        Ok(())
    }
}

/// Writes a sorted run's records to `w` in the run format (with `-u`, only the first of
/// each equal run when `unique`).
pub fn write_run<W: Write>(
    src: &mut dyn SortedRun,
    cmp: &Cmp,
    unique: bool,
    w: W,
    name: OsString,
    ctx: &RunCtx,
) -> Result<W, Fatal> {
    let mut out = RunWriter::new(w, name);
    drain_to(src, cmp, unique, &mut out, ctx)?;
    out.finish()
}

/// Decodes a run written by [`RunWriter`], from any `Read`.
pub struct RunReader<R> {
    r: R,
    name: OsString,
    buf: Vec<u8>,
    start: usize,
    end: usize,
    cur: Option<(usize, usize)>,
}

impl<R: Read> RunReader<R> {
    pub fn new(r: R, name: OsString) -> Result<RunReader<R>, Fatal> {
        let mut rd = RunReader {
            r,
            name,
            buf: vec![0; READ_BUF],
            start: 0,
            end: 0,
            cur: None,
        };
        if !rd.need(1)? || rd.buf[rd.start] != RUN_VERSION {
            return Err(rd.corrupt());
        }
        rd.start += 1;
        rd.advance()?;
        Ok(rd)
    }

    fn corrupt(&self) -> Fatal {
        Fatal::Die {
            what: "read failed",
            file: self.name.clone(),
            err: io::Error::new(io::ErrorKind::InvalidData, "not a sort run"),
        }
    }

    /// Makes `n` bytes available from `start`; false at the end of the stream.
    fn need(&mut self, n: usize) -> Result<bool, Fatal> {
        while self.end - self.start < n {
            if self.start > 0 {
                self.buf.copy_within(self.start..self.end, 0);
                self.end -= self.start;
                self.start = 0;
            }
            if self.buf.len() < n {
                self.buf.resize(n.max(self.buf.len() * 2), 0);
            }
            let k = loop {
                match self.r.read(&mut self.buf[self.end..]) {
                    Ok(k) => break k,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => {
                        return Err(Fatal::Die {
                            what: "read failed",
                            file: self.name.clone(),
                            err: e,
                        });
                    }
                }
            };
            if k == 0 {
                return Ok(false);
            }
            self.end += k;
        }
        Ok(true)
    }
}

impl<R: Read> SortedRun for RunReader<R> {
    fn current(&self) -> Option<&[u8]> {
        self.cur.map(|(a, b)| &self.buf[a..b])
    }

    fn advance(&mut self) -> Result<(), Fatal> {
        if let Some((_, b)) = self.cur.take() {
            self.start = b;
        }
        let mut len: u64 = 0;
        let mut shift = 0;
        loop {
            if !self.need(1)? {
                if shift == 0 {
                    return Ok(()); // the end, between records
                }
                return Err(self.corrupt());
            }
            let b = self.buf[self.start];
            self.start += 1;
            len |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
            if shift > 63 {
                return Err(self.corrupt());
            }
        }
        let n = usize::try_from(len).map_err(|_| self.corrupt())?;
        if !self.need(n)? {
            return Err(self.corrupt());
        }
        self.cur = Some((self.start, self.start + n));
        Ok(())
    }
}

/// A sorted buffer's lines, borrowed.
pub struct BufRun<'b> {
    buf: &'b Buf,
    cur: Cursor,
    enc: Encoder<'b>,
}

impl<'b> BufRun<'b> {
    pub fn new(buf: &'b Buf, cmp: &'b Cmp) -> BufRun<'b> {
        let enc = pick_encoder(cmp);
        BufRun {
            buf,
            cur: Cursor::new(buf, &enc),
            enc,
        }
    }
}

impl SortedRun for BufRun<'_> {
    fn current(&self) -> Option<&[u8]> {
        self.cur.current(self.buf).map(|l| self.buf.line(l))
    }
    fn advance(&mut self) -> Result<(), Fatal> {
        self.cur.advance(self.buf, &self.enc);
        Ok(())
    }
}

/// The temporary directories (`-T`, else `ctx.tmp_dir()`), used in turn as GNU does.
pub struct TmpDirs {
    dirs: Vec<PathBuf>,
    next: usize,
    rng: Rng,
}

/// An unnamed temporary file: written once, then read once. On Linux it never has a name
/// (`O_TMPFILE`); elsewhere its name is removed right
/// after it is created, so nothing is left behind on the normal end, an error, a cancel,
/// a panic **or a signal**: the bytes are held by the handle here, and the kernel removes
/// the file when the last descriptor closes, whatever ends the process. Holding the
/// descriptor is the price of that — which is why the runs are counted, and merged in
/// levels ([`Levels`]), instead of left in a directory by name.
pub struct TmpFile {
    /// The writer, until the run has been written; `None` afterwards.
    pub w: Option<WriteHandle>,
    /// The run's bytes, from the moment it is created. Reading starts at 0, where the
    /// writer started, so a merge can read a run another is still filling. Taken out by
    /// the merge that reads the run ([`TmpFile::reader`]); `None` afterwards.
    r: Option<ReadHandle>,
    pub name: PathBuf,
    /// The directory of the run, by its handle: only for the `Drop` below.
    fs: AuthFs,
    /// Whether the name is still in the directory. It is removed at creation, which a
    /// POSIX platform allows for an open file; where that is not allowed (Windows), the
    /// `Drop` below is what removes it — and there a signal can still leave it behind.
    named: bool,
}

impl Drop for TmpFile {
    /// The fallback of the previous paragraph: on a platform that removed the name at
    /// creation this does nothing.
    fn drop(&mut self) {
        if self.named {
            let _ = self.fs.remove_file(&self.name);
        }
    }
}

impl TmpFile {
    /// The writer of a run that has not been written yet. Asking twice is a bug in the
    /// caller, and the run's name is where the write failed.
    pub fn writer(&mut self) -> Result<WriteHandle, Fatal> {
        self.w.take().ok_or_else(|| Fatal::Die {
            what: "write failed",
            file: self.name.clone().into_os_string(),
            err: io::Error::other("the run's writer was already taken"),
        })
    }

    /// The handle to read the run by — the one it was created with, never reopened by
    /// name. Taking it twice is a bug in the caller.
    pub fn reader(&mut self) -> Result<ReadHandle, Fatal> {
        self.r.take().ok_or_else(|| Fatal::Die {
            what: "open failed",
            file: self.name.clone().into_os_string(),
            err: io::Error::other("the run was already read"),
        })
    }
}

impl TmpDirs {
    pub fn new(dirs: Vec<PathBuf>) -> TmpDirs {
        TmpDirs {
            dirs,
            next: 0,
            rng: Rng::new(Rng::os_seed()),
        }
    }

    /// A new run and the writer to fill it. The run is opened for reading at once and
    /// its name is removed at once (this is the platform where an open file may be
    /// removed): the caller closes the writer when the run is written ([`write_run`
    /// returns it]), and the read handle stays with the run until a merge reads it.
    pub fn create(&mut self, ctx: &RunCtx) -> Result<TmpFile, Fatal> {
        let dir = self.dirs[self.next].clone();
        self.next = (self.next + 1) % self.dirs.len();
        let fail = |e: io::Error| {
            Fatal::Msg(
                format!(
                    "cannot create temporary file in {}",
                    quote_name(dir.as_os_str(), QuoteStyle::ShellEscapeAlways)
                ),
                Some(e),
            )
        };
        const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
        // A file that never has a name (Linux O_TMPFILE, api-0.128): no instant at which a
        // signal could leave one behind. The name below only labels the run in messages.
        let mut label = String::from("sort");
        for _ in 0..6 {
            label.push(char::from(
                CHARS[self.rng.below(CHARS.len() as u64) as usize],
            ));
        }
        match ctx.fs().create_unnamed(&dir, 0o600) {
            Ok(Some((w, r))) => {
                return Ok(TmpFile {
                    w: Some(w),
                    r: Some(r),
                    name: dir.join(label),
                    fs: ctx.fs().clone(),
                    named: false,
                });
            }
            // elsewhere: a named file whose name is removed at once (below)
            Ok(None) => {}
            Err(e) => return Err(fail(e)),
        }
        let mut last = None;
        for _ in 0..100 {
            let mut name = String::from("sort");
            for _ in 0..6 {
                name.push(char::from(
                    CHARS[self.rng.below(CHARS.len() as u64) as usize],
                ));
            }
            let p = dir.join(&name);
            let opts = WriteOpts {
                create: true,
                exclusive: true,
                mode: Some(0o600),
                ..WriteOpts::default()
            };
            match ctx.fs().open_write(&p, opts) {
                Ok(w) => match ctx.fs().open_read(&p) {
                    Ok(r) => {
                        // unnamed from here on (where the platform allows removing an
                        // open file): no name is left for a signal to leave behind
                        let named = ctx.fs().remove_file(&p).is_err();
                        return Ok(TmpFile {
                            w: Some(w),
                            r: Some(r),
                            name: p,
                            fs: ctx.fs().clone(),
                            named,
                        });
                    }
                    // the second open is the one that runs out of descriptors first: the
                    // file the first one made is removed here too, so even this failure
                    // leaves nothing behind
                    Err(e) => {
                        drop(w);
                        let _ = ctx.fs().remove_file(&p);
                        return Err(fail(e));
                    }
                },
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = Some(e),
                Err(e) => return Err(fail(e)),
            }
        }
        Err(fail(
            last.unwrap_or_else(|| io::Error::other("no unique name")),
        ))
    }
}

/// Sorts the buffer and writes it to a new temporary run, then hands that run to the
/// levels: when a level is full its runs are merged, in their order, into one of the
/// next level ([`Levels::push`]). The buffer is freed before a merge may start.
pub fn spill_run(
    buf: &mut Buf,
    cmp: &Cmp,
    tmp: &mut TmpDirs,
    runs: &mut Levels<TmpFile>,
    ctx: &RunCtx,
    threads: usize,
) -> Result<(), Fatal> {
    if ctx.cancelled() {
        return Err(Fatal::Cancelled);
    }
    buf.sort(cmp, ctx, threads);
    let mut t = tmp.create(ctx)?;
    let w = t.writer()?;
    let mut src = BufRun::new(buf, cmp);
    write_run(
        &mut src,
        cmp,
        cmp.unique,
        w,
        t.name.clone().into_os_string(),
        ctx,
    )?;
    buf.clear_lines();
    runs.push(t, &mut |batch| merge_to_tmp(batch, cmp, tmp, ctx))
}

/// One sorted input of a merge: a cursor over records in comparator order. The merge
/// knows nothing about where a run comes from: a temporary file ([`RunReader`]), a
/// buffer ([`BufRun`], [`MemSource`]), an input operand ([`Reader`], `-m`), another merge
/// ([`Merger`]) — later, another thread or machine.
pub trait SortedRun {
    /// The current line (without its terminator); `None` at the end.
    fn current(&self) -> Option<&[u8]>;
    /// Moves to the next line.
    fn advance(&mut self) -> Result<(), Fatal>;
}

/// A line reader over any `Read` (a run, or an input with `-m`): a missing final
/// terminator is supplied, as GNU's `fillbuf` does.
pub struct Reader<R> {
    r: R,
    name: OsString,
    buf: Vec<u8>,
    start: usize,
    end: usize,
    cur: Option<(usize, usize)>,
    eof: bool,
    eol: u8,
}

const READ_BUF: usize = 128 * 1024;

impl<R: Read> Reader<R> {
    pub fn new(r: R, name: OsString, eol: u8) -> Result<Reader<R>, Fatal> {
        let mut rd = Reader {
            r,
            name,
            buf: vec![0; READ_BUF],
            start: 0,
            end: 0,
            cur: None,
            eof: false,
            eol,
        };
        rd.advance()?;
        Ok(rd)
    }

    fn fill(&mut self) -> Result<usize, Fatal> {
        if self.start > 0 {
            self.buf.copy_within(self.start..self.end, 0);
            self.end -= self.start;
            self.start = 0;
        }
        if self.end == self.buf.len() {
            self.buf.resize(self.buf.len() * 2, 0);
        }
        loop {
            match self.r.read(&mut self.buf[self.end..]) {
                Ok(n) => {
                    self.end += n;
                    return Ok(n);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(Fatal::Die {
                        what: "read failed",
                        file: self.name.clone(),
                        err: e,
                    });
                }
            }
        }
    }
}

impl<R: Read> SortedRun for Reader<R> {
    fn current(&self) -> Option<&[u8]> {
        self.cur.map(|(a, b)| &self.buf[a..b])
    }

    fn advance(&mut self) -> Result<(), Fatal> {
        if let Some((_, b)) = self.cur.take() {
            self.start = (b + 1).min(self.end);
        }
        let mut scanned = self.start;
        loop {
            if let Some(i) = memchr::memchr(self.eol, &self.buf[scanned..self.end]) {
                let e = scanned + i;
                self.cur = Some((self.start, e));
                return Ok(());
            }
            if self.eof {
                if self.start < self.end {
                    // a final line without a terminator
                    self.cur = Some((self.start, self.end));
                    self.start = self.end;
                }
                return Ok(());
            }
            let seen = self.end - self.start;
            if self.fill()? == 0 {
                self.eof = true;
            }
            // `fill` moved the unread bytes to the front: skip what was searched already
            scanned = self.start + seen;
        }
    }
}

/// GNU's `mergefps` as a source: the smallest current line of its inputs; ties go to the
/// earlier input. The order table is kept by binary insertion as in GNU, so even unsorted
/// inputs (`-m`) merge exactly as there. (`-u` is applied by [`drain`].)
pub struct Merger<'a> {
    srcs: Vec<Box<dyn SortedRun + 'a>>,
    /// The encoding of each input's current line.
    encs: Vec<Enc>,
    /// The inputs not yet exhausted, in their original order.
    alive: Vec<usize>,
    /// Indexes into `alive`, smallest current line first.
    ord: Vec<usize>,
    enc: Encoder<'a>,
}

impl<'a> Merger<'a> {
    pub fn new(srcs: Vec<Box<dyn SortedRun + 'a>>, cmp: &'a Cmp) -> Merger<'a> {
        let enc = pick_encoder(cmp);
        let encs: Vec<Enc> = srcs
            .iter()
            .map(|s| s.current().map(|l| enc.encode(l)).unwrap_or_default())
            .collect();
        let alive: Vec<usize> = (0..srcs.len())
            .filter(|&i| srcs[i].current().is_some())
            .collect();
        let mut ord: Vec<usize> = (0..alive.len()).collect();
        // stable bubble setup, as GNU does
        let mut i = 1;
        while i < ord.len() {
            let (x, y) = (alive[ord[i - 1]], alive[ord[i]]);
            let a = srcs[x].current().unwrap_or(&[]);
            let b = srcs[y].current().unwrap_or(&[]);
            if enc.compare(a, &encs[x], b, &encs[y]) == Ordering::Greater {
                ord.swap(i - 1, i);
                i = 0;
            }
            i += 1;
        }
        Merger {
            srcs,
            encs,
            alive,
            ord,
            enc,
        }
    }
}

impl SortedRun for Merger<'_> {
    fn current(&self) -> Option<&[u8]> {
        let o0 = *self.ord.first()?;
        self.srcs[self.alive[o0]].current()
    }

    fn advance(&mut self) -> Result<(), Fatal> {
        let Some(&o0) = self.ord.first() else {
            return Ok(());
        };
        let (srcs, alive, ord) = (&mut self.srcs, &mut self.alive, &mut self.ord);
        let s0 = alive[o0];
        srcs[s0].advance()?;
        let Some(line) = srcs[s0].current() else {
            // this input is done: drop it, renumbering as GNU does
            alive.remove(o0);
            ord.remove(0);
            for o in ord.iter_mut() {
                if *o > o0 {
                    *o -= 1;
                }
            }
            return Ok(());
        };
        self.encs[s0] = self.enc.encode(line);
        let e0 = self.encs[s0];
        // push the new line back until a larger one (ties: the lower input first)
        let (mut lo, mut hi) = (1usize, ord.len());
        let mut probe = lo;
        while lo < hi {
            let sp = alive[ord[probe]];
            let a = srcs[s0].current().unwrap_or(&[]);
            let b = srcs[sp].current().unwrap_or(&[]);
            let c = self.enc.compare(a, &e0, b, &self.encs[sp]);
            if c == Ordering::Less || (c == Ordering::Equal && o0 < ord[probe]) {
                hi = probe;
            } else {
                lo = probe + 1;
            }
            probe = (lo + hi) / 2;
        }
        let smaller = lo - 1;
        ord.copy_within(1..=smaller, 0);
        ord[smaller] = o0;
        Ok(())
    }
}

/// Writes every line of `src`; with `-u` only the first of each run of equal lines.
pub fn drain(
    src: &mut dyn SortedRun,
    cmp: &Cmp,
    out: &mut Sink<'_>,
    ctx: &RunCtx,
) -> Result<(), Fatal> {
    drain_to(src, cmp, cmp.unique, out, ctx)
}

/// [`drain`] into any [`LineOut`]; `unique` as `-u`.
pub fn drain_to(
    src: &mut dyn SortedRun,
    cmp: &Cmp,
    unique: bool,
    out: &mut dyn LineOut,
    ctx: &RunCtx,
) -> Result<(), Fatal> {
    let mut prev: Option<Vec<u8>> = None;
    let mut count = 0u64;
    while let Some(l) = src.current() {
        if unique {
            let dup = prev
                .as_deref()
                .is_some_and(|p| cmp.compare(p, l) == Ordering::Equal);
            if !dup {
                out.line(l)?;
                let p = prev.get_or_insert_with(Vec::new);
                p.clear();
                p.extend_from_slice(l);
            }
        } else {
            out.line(l)?;
        }
        src.advance()?;
        count += 1;
        if count % 65536 == 0 && ctx.cancelled() {
            return Err(Fatal::Cancelled);
        }
    }
    Ok(())
}

/// The sorted lines of a buffer, as a source.
pub struct MemSource<'a> {
    buf: Buf,
    cur: Cursor,
    enc: Encoder<'a>,
}

impl<'a> MemSource<'a> {
    /// `buf` must have been sorted with `cmp`.
    pub fn new(buf: Buf, cmp: &'a Cmp) -> MemSource<'a> {
        let enc = pick_encoder(cmp);
        MemSource {
            cur: Cursor::new(&buf, &enc),
            buf,
            enc,
        }
    }
}

impl SortedRun for MemSource<'_> {
    fn current(&self) -> Option<&[u8]> {
        self.cur.current(&self.buf).map(|l| self.buf.line(l))
    }
    fn advance(&mut self) -> Result<(), Fatal> {
        self.cur.advance(&self.buf, &self.enc);
        Ok(())
    }
}

/// Reduce runs by merging batches of at most `nmerge` of them until at most `nmerge`
/// remain — GNU's pass structure (`merge`, sort.c:3890-3960): full batches of `nmerge`
/// into a new run each, then one short merge if otherwise the last batch would have more
/// slots than runs to fill them with. Which runs go together is decided here; merging one
/// batch is `merge`'s business, so nothing is opened for a run that is not being merged.
///
/// This is the *last* step, over the runs [`Levels`] left behind (oldest first): they are
/// all open already, and a merge takes a batch of them and writes one new run, so the
/// count only falls.
pub fn reduce_batches<T>(
    mut runs: Vec<T>,
    nmerge: usize,
    merge: &mut dyn FnMut(Vec<T>) -> Result<T, Fatal>,
) -> Result<Vec<T>, Fatal> {
    while runs.len() > nmerge {
        let nfiles = runs.len();
        let mut out_runs: Vec<T> = Vec::new();
        let mut rest: std::collections::VecDeque<T> = runs.into_iter().collect();
        let mut in_count = 0;
        while nmerge <= nfiles - in_count {
            let batch: Vec<T> = rest.drain(..nmerge).collect();
            out_runs.push(merge(batch)?);
            in_count += nmerge;
        }
        let remainder = nfiles - in_count;
        let cheap_slots = nmerge - out_runs.len() % nmerge;
        if cheap_slots < remainder {
            let nshort = remainder - cheap_slots + 1;
            let batch: Vec<T> = rest.drain(..nshort).collect();
            out_runs.push(merge(batch)?);
        }
        out_runs.extend(rest);
        runs = out_runs;
    }
    Ok(runs)
}

/// Merge the runs into at most `nmerge` of them, `merge_to_tmp` at a time; the caller
/// reads what it gets back through the handles they already hold.
pub fn reduce_runs(
    runs: Vec<TmpFile>,
    nmerge: usize,
    cmp: &Cmp,
    tmp: &mut TmpDirs,
    ctx: &RunCtx,
) -> Result<Vec<TmpFile>, Fatal> {
    reduce_batches(runs, nmerge, &mut |batch| {
        merge_to_tmp(batch, cmp, tmp, ctx)
    })
}

fn merge_to_tmp(
    batch: Vec<TmpFile>,
    cmp: &Cmp,
    tmp: &mut TmpDirs,
    ctx: &RunCtx,
) -> Result<TmpFile, Fatal> {
    let mut t = tmp.create(ctx)?;
    let w = t.writer()?;
    let mut m = Merger::new(readers(batch)?, cmp);
    write_run(
        &mut m,
        cmp,
        cmp.unique,
        w,
        t.name.clone().into_os_string(),
        ctx,
    )?;
    Ok(t)
}

/// The runs of a merge, as sources: each one is read through the handle it has had since
/// it was created, and the handle is closed when this merge ends.
pub fn readers(runs: Vec<TmpFile>) -> Result<Vec<Box<dyn SortedRun + 'static>>, Fatal> {
    let mut v: Vec<Box<dyn SortedRun>> = Vec::with_capacity(runs.len());
    for mut t in runs {
        // the name stays with the run: `Drop` is the fallback that removes it where the
        // platform could not remove an open file, so it must not be moved out of here
        let name = t.name.clone().into_os_string();
        v.push(Box::new(RunReader::new(t.reader()?, name)?));
    }
    Ok(v)
}

/// The runs that wait between one spill and the next: held in levels, like a binary
/// counter in base `k`. Level `i` holds at most `k-1` runs; when the `k`-th arrives, all
/// `k` of them are merged, **in their order**, into one run of level `i+1` — which may
/// fill that level in turn, and so on upwards.
///
/// A run costs a descriptor from the moment it is created, because it is unnamed from
/// then ([`TmpFile`]); so what has to fit the process's limit is their *number*, and
/// this shape bounds it by [`runs_open_bound`] however many runs the sort makes — a few
/// dozen where keeping them by name meant one per run and a signal left them all behind.
///
/// Merging consecutive runs only is what keeps the output exactly as it was: without
/// `-s` the comparator's last resort is the whole line, so two lines that compare equal
/// are the same bytes and no grouping can tell them apart; with `-s` a merge gives the
/// earlier run's lines first, and the earlier run always holds the earlier input.
pub struct Levels<T> {
    k: usize,
    levels: Vec<Vec<T>>,
}

impl<T> Levels<T> {
    /// Batches of at most `k` runs: `--batch-size`, as [`crate::run::merge_batch`]
    /// lets the descriptors be. Never below 2, so a push always makes progress.
    pub fn new(k: usize) -> Levels<T> {
        Levels {
            k: k.max(2),
            levels: Vec::new(),
        }
    }

    /// The runs waiting to be merged: each one of them is open, so this is the count
    /// [`runs_open_bound`] bounds and the batch cap pays for.
    pub fn holding(&self) -> usize {
        self.levels.iter().map(|l| l.len()).sum()
    }

    /// Nothing has been pushed: a sort that never needed a run.
    pub fn is_empty(&self) -> bool {
        self.holding() == 0
    }

    /// Adds a run. A level that has just become full is merged away at once, upwards,
    /// so no level ever waits with `k` runs in it. `merge` takes the runs of one level,
    /// in their order, and gives back their run.
    pub fn push(
        &mut self,
        t: T,
        merge: &mut dyn FnMut(Vec<T>) -> Result<T, Fatal>,
    ) -> Result<(), Fatal> {
        let mut fill = Some(t);
        let mut level = 0;
        while let Some(t) = fill.take() {
            if level == self.levels.len() {
                self.levels.push(Vec::with_capacity(self.k));
            }
            self.levels[level].push(t);
            if self.levels[level].len() < self.k {
                return Ok(());
            }
            let batch = std::mem::take(&mut self.levels[level]);
            fill = Some(merge(batch)?);
            level += 1;
        }
        Ok(())
    }

    /// The runs that wait, oldest first: the top level down, each level in its own
    /// order. A level's runs are older than every run of a lower one — a level is fed by
    /// merges of runs pushed before the lower level's leftovers — so this is input
    /// order, and the caller merges it in batches with [`reduce_batches`].
    pub fn into_runs(self) -> Vec<T> {
        let mut out = Vec::new();
        for level in self.levels.into_iter().rev() {
            out.extend(level);
        }
        out
    }
}

/// The run descriptors a [`Levels`] holds open at its worst: the `k` runs of the level
/// being merged, and up to `k-1` waiting in each of the other levels —
/// `(k-1) × levels + k`, the number `crate::run::merge_batch` fits in the descriptors
/// that are free.
pub fn runs_open_bound(k: usize, levels: usize) -> usize {
    k.saturating_mul(levels + 1) - levels
}

/// The levels a cascade of batches of `k` reaches for `runs` runs: the runs themselves
/// are level 0, and a level above it exists only once more than `k^level` runs have been
/// made. Over-estimating only lowers `k`; under-estimating would let [`runs_open_bound`]
/// understate the open runs.
pub fn levels_for(k: usize, runs: u64) -> usize {
    let mut levels = 1usize;
    let mut made = 1u64;
    while made < runs {
        levels += 1;
        made = made.saturating_mul(k as u64);
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_splits_lines_and_supplies_the_last_terminator() {
        let data: &[u8] = b"a\nbb\n\nccc";
        let mut r = Reader::new(data, "x".into(), b'\n').unwrap();
        let mut got = Vec::new();
        while let Some(l) = r.current() {
            got.push(l.to_vec());
            r.advance().unwrap();
        }
        assert_eq!(
            got,
            [b"a".to_vec(), b"bb".to_vec(), b"".to_vec(), b"ccc".to_vec()]
        );
    }

    #[test]
    fn reader_handles_lines_longer_than_its_buffer() {
        let mut data = vec![b'x'; READ_BUF * 3 + 7];
        data.push(b'\n');
        data.extend_from_slice(b"y\n");
        let mut r = Reader::new(&data[..], "x".into(), b'\n').unwrap();
        assert_eq!(r.current().unwrap().len(), READ_BUF * 3 + 7);
        r.advance().unwrap();
        assert_eq!(r.current().unwrap(), b"y");
        r.advance().unwrap();
        assert!(r.current().is_none());
    }

    #[test]
    fn runs_round_trip() {
        let mut b = Buf::new(1 << 20);
        for l in [
            &b"b"[..],
            b"",
            b"a\nwith newline",
            &[0u8, 255][..],
            &vec![b'x'; 300][..],
        ] {
            b.push_line(l, b'\n');
        }
        let a = crate::args::tests::p(&[]).unwrap();
        let cmp = Cmp::new(&a, Collation::bytes(), false, crate::cmp::Numeric::C, None);
        let ctx = RunCtx::new(
            PathBuf::from("."),
            Default::default(),
            0,
            Default::default(),
        );
        let ctx0 = RunCtx::new(
            PathBuf::from("."),
            Default::default(),
            0,
            Default::default(),
        );
        b.sort(&cmp, &ctx0, 1);
        let mut src = BufRun::new(&b, &cmp);
        let bytes = write_run(&mut src, &cmp, false, Vec::new(), "t".into(), &ctx).unwrap();
        assert_eq!(bytes[0], RUN_VERSION);
        let mut r = RunReader::new(&bytes[..], "t".into()).unwrap();
        let mut got = Vec::new();
        while let Some(l) = r.current() {
            got.push(l.to_vec());
            r.advance().unwrap();
        }
        assert_eq!(got.len(), 5);
        assert_eq!(got[2], b"a\nwith newline");
        assert_eq!(got[4].len(), 300);
        assert!(RunReader::new(&b"\x09"[..], "t".into()).is_err());
        assert!(
            RunReader::new(&b"\x01\x05ab"[..], "t".into()).is_err(),
            "truncated"
        );
    }

    #[test]
    fn chunked_parallel_sort_gives_the_one_thread_order() {
        let rng = Rng::new(7);
        let alpha = b"ab \t:1";
        let lines: Vec<Vec<u8>> = (0..3000)
            .map(|_| {
                let n = (rng.next_u64() % 9) as usize;
                (0..n)
                    .map(|_| alpha[(rng.next_u64() % alpha.len() as u64) as usize])
                    .collect()
            })
            .collect();
        let ctx = RunCtx::new(
            PathBuf::from("."),
            [("GVNIX_THREADS".into(), "4".into())].into(),
            0,
            Default::default(),
        );
        for argv in [
            &[][..],
            &["-r"],
            &["-s", "-k2,2"],
            &["-t", ":", "-k2,2", "-k1,1"],
            &["-s", "-k1,1n"],
            &["-u", "-k2,2"],
        ] {
            let a = crate::args::tests::p(argv).unwrap();
            let cmp = Cmp::new(&a, Collation::bytes(), false, crate::cmp::Numeric::C, None);
            let read = |threads: usize, min: usize| {
                let mut b = Buf::new(usize::MAX);
                for l in &lines {
                    b.push_line(l, b'\n');
                }
                b.sort_chunked(&cmp, &ctx, threads, min);
                let mut r = BufRun::new(&b, &cmp);
                let mut got = Vec::new();
                while let Some(l) = r.current() {
                    got.push(l.to_vec());
                    r.advance().unwrap();
                }
                (got, b.chunks.len())
            };
            let (one, n1) = read(1, 1);
            let (many, n4) = read(4, 100);
            assert_eq!((n1, n4), (1, 4));
            assert_eq!(one.len(), lines.len());
            assert_eq!(one, many, "{argv:?}");
            // the reference: a stable sort by the comparator
            let mut want = lines.clone();
            want.sort_by(|x, y| cmp.compare(x, y));
            if cmp.stable || cmp.unique {
                assert_eq!(one, want, "{argv:?}");
            }
        }
    }

    #[test]
    fn buffer_accounting() {
        let mut b = Buf::new(64);
        assert!(b.fits(1000), "an empty buffer takes any line");
        b.push_line(b"aaaa", b'\n');
        assert!(!b.fits(64));
        assert_eq!(b.used(), 5 + LINE_COST);
        b.clear_lines();
        assert!(b.is_empty());
    }

    /// Removed on Drop, like `struct Scratch` in `rows.rs`/`run.rs` (the gate notes a
    /// test that leaves entries in TMPDIR).
    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch_dir(name: &str) -> (std::path::PathBuf, Scratch) {
        let d = std::env::temp_dir().join(format!("gvnix-sort-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("mkdir");
        (d.clone(), Scratch(d))
    }

    /// What the cleanup and the count depend on: a run is unnamed **before a byte of it
    /// is written**, its bytes stay readable through the handle it was created with, and
    /// nothing is in the directory — not while runs wait, not after one has been read,
    /// not after a run no merge took is dropped. A process ends by a signal with its
    /// descriptors open, and the kernel removes what they hold: that is the whole
    /// difference with keeping runs by name.
    #[test]
    fn a_run_is_unnamed_from_the_start_and_reads_through_its_handle() {
        let (dir, _keep) = scratch_dir("engine");
        let listed = |d: &std::path::Path| -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(d)
                .expect("read the temporary directory")
                .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        };
        let ctx = RunCtx::new(
            std::path::PathBuf::from("."),
            Default::default(),
            0,
            Default::default(),
        );
        let a = crate::args::tests::p(&[]).unwrap();
        let cmp = Cmp::new(&a, Collation::bytes(), false, crate::cmp::Numeric::C, None);
        let mut tmp = TmpDirs::new(vec![dir.clone()]);
        let mut runs: Vec<TmpFile> = Vec::new();
        for i in 0..3u8 {
            let mut t = tmp.create(&ctx).expect("create a run");
            assert!(
                !t.named,
                "here the name is removed at creation, so there is nothing for `Drop`"
            );
            assert!(
                listed(&dir).is_empty(),
                "the name is gone before the run is written: {:?}",
                listed(&dir)
            );
            let w = t.w.take().expect("the writer, until it is written");
            let mut b = Buf::new(1 << 16);
            b.push_line(&[b'0' + i], b'\n');
            b.sort(&cmp, &ctx, 1);
            let mut src = BufRun::new(&b, &cmp);
            write_run(
                &mut src,
                &cmp,
                false,
                w,
                t.name.clone().into_os_string(),
                &ctx,
            )
            .expect("write the run");
            runs.push(t);
            assert!(
                listed(&dir).is_empty(),
                "a written run is still unnamed: {:?}",
                listed(&dir)
            );
        }
        // the bytes of an unnamed run are there to read, from the handle it was created
        // with: closing the writer does not hide them, and reading does not remove more
        let mut t = runs.remove(0);
        let name = t.name.clone().into_os_string();
        let mut src =
            RunReader::new(t.reader().unwrap(), name).expect("read the run by its handle");
        let mut got = Vec::new();
        while let Some(l) = src.current() {
            got.push(l.to_vec());
            src.advance().expect("advance");
        }
        assert_eq!(got, [b"0".to_vec()], "the unnamed run still reads");
        assert!(listed(&dir).is_empty(), "left behind: {:?}", listed(&dir));
        drop(runs); // the runs no merge ever took
        assert!(listed(&dir).is_empty(), "left behind: {:?}", listed(&dir));
    }

    /// The two rules the merge structure is built on: runs are merged only in the order
    /// they were made, and their number stays under the bound the batch cap is set by.
    #[test]
    fn levels_merge_consecutive_runs_and_stay_under_the_bound() {
        for k in [2usize, 3, 4, 16] {
            for pushed in [0u64, 1, 2, 3, 7, 16, 40, 100] {
                // a "run" is the list of the runs that went into it, so everything
                // asserted below is about the runs that were really pushed
                let mut levels = Levels::new(k);
                let mut peak = 0usize;
                for i in 0..pushed {
                    levels
                        .push(vec![i], &mut |batch: Vec<Vec<u64>>| {
                            assert!(batch.len() <= k, "a batch of more than {k} runs");
                            let v: Vec<u64> = batch.into_iter().flatten().collect();
                            let mut sorted = v.clone();
                            sorted.sort_unstable();
                            assert_eq!(v, sorted, "a batch is merged in its order");
                            assert_eq!(
                                v.len(),
                                (v[v.len() - 1] - v[0] + 1) as usize,
                                "a batch is consecutive: {v:?}"
                            );
                            Ok(v)
                        })
                        .expect("push");
                    peak = peak.max(levels.holding());
                }
                let depth = levels.levels.len();
                assert!(
                    peak <= runs_open_bound(k, depth),
                    "k={k}: {peak} runs open, the bound allows {} over {depth} levels",
                    runs_open_bound(k, depth),
                );
                // what is left to merge is exactly the runs that were made, in their
                // order, and each group of them is a consecutive range: a final merge
                // over these, `k` at a time, sees the same order as any other grouping
                let rest = levels.into_runs();
                let flat: Vec<u64> = rest.iter().flatten().copied().collect();
                assert_eq!(
                    flat,
                    (0..pushed).collect::<Vec<u64>>(),
                    "k={k}, pushed={pushed}: the runs that wait"
                );
                for g in &rest {
                    assert_eq!(
                        g.len(),
                        (g[g.len() - 1] - g[0] + 1) as usize,
                        "a waiting run is a consecutive range"
                    );
                }
            }
        }
    }

    /// What the levels cost in **merge work**, which is what the 1 GiB row of G10
    /// measures. A level is merged the moment it fills, which a sort that merged only at
    /// the end (`reduce_batches` over all the runs, 0.1.6's shape, GNU's shape) would not
    /// have to do. That may never amount to more than the one pass a run count of exactly
    /// `k` costs — measured, `-S 1500k --batch-size 7` on 6 150 000 bytes: 8 temporary
    /// files and 12 316 672 bytes to storage here, 7 and 6 164 480 on 0.1.6, and no
    /// difference at all from `k+1` runs up (see `PR.md`, "what this is not, and what it
    /// costs"). A `k` that merges early, or a level that merges before it is full, breaks
    /// this on the first row it runs.
    #[test]
    fn levels_add_at_most_one_merge_to_the_final_batching() {
        // The merges the final batching alone costs for `n` runs of batch `k`.
        let alone = |n: usize, k: usize| -> usize {
            let mut m = 0usize;
            reduce_batches(vec![(); n], k, &mut |b: Vec<()>| {
                assert!(!b.is_empty(), "a batch is never empty");
                m += 1;
                Ok(())
            })
            .expect("reduce");
            m
        };
        for k in [2usize, 3, 4, 5, 8, 16] {
            let mut worst = 0usize;
            for n in 1..=400usize {
                let mut levels = Levels::new(k);
                let mut cascade = 0usize;
                for _ in 0..n {
                    levels
                        .push((), &mut |b: Vec<()>| {
                            assert_eq!(b.len(), k, "a level merges only when it is full");
                            cascade += 1;
                            Ok(())
                        })
                        .expect("push");
                }
                // ... and what waits is merged as the sort's last step does it
                let total = cascade + alone(levels.into_runs().len(), k);
                assert!(
                    cascade <= n / (k - 1),
                    "k={k}, n={n}: {cascade} cascade merges is more than one per {} runs",
                    k - 1,
                );
                worst = worst.max(total.saturating_sub(alone(n, k)));
            }
            assert!(
                worst <= 1,
                "k={k}: the levels cost {worst} merges more than merging at the end alone",
            );
        }
    }
}
