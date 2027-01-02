//! Input ports (04 §4): one reading API over OS byte streams and in-process ports.
//!
//! An [`Input`] reads either a byte stream (stdin, a file, a child process) or the messages
//! of an in-process edge. `lines`, `chunks`, and `rows` work on both: bytes become text rows
//! (`gvnix.text@1`) when read as rows, and text rows become bytes (`line` + `\n`) when read
//! as bytes. Envelopes and `SchemaAnnounce` frames are stripped here.

use crate::text::{RowRef, render_row};
use gvnix_core::{Batch, Frame, Schema, Value};
use gvnix_ports::InPort;
use gvnix_sys::FileMeta;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Read size for byte streams.
const READ_SIZE: usize = 128 * 1024;
/// The first read of a stream: each read that fills the buffer doubles the next one, up
/// to [`READ_SIZE`]. The buffer must be zeroed before `read` writes it, so a stream that
/// ends early (a short file, `/dev/null`, `tail`'s seek to the end) zeroes 16 KiB and not
/// 128 KiB: 28 fewer page faults in G10's sub-millisecond runs. A long stream reaches full
/// reads at its fourth.
const FIRST_READ: usize = 16 * 1024;

pub(crate) enum Src {
    Reader(Box<dyn Read + Send>),
    /// A file shared beyond this stage: unused bytes are given back by seeking (`settle`).
    File(std::fs::File),
    /// A file this stage opened itself (an operand): read, and skipped by `skip_sized`, but
    /// never given back (nobody reads it after the stage).
    OwnedFile(std::fs::File),
    Port(Box<dyn InPort>),
    Empty,
}

/// What `Core::next_unit` found.
enum Unit {
    /// Buffered bytes are available through `chunk()`.
    Bytes,
    /// A batch of rows was loaded into `batch`.
    Rows,
    Eof,
}

pub(crate) struct Core {
    src: Src,
    /// Owned bytes (reads from a `Reader`, or rendered rows).
    buf: Vec<u8>,
    /// The current zero-copy `Bytes` frame, if the chunk comes from one.
    frame: Option<bytes::Bytes>,
    pos: usize,
    end: usize,
    eof: bool,
    /// Bytes read from an OS file since the last seek back (bounds `seek_back`).
    read_total: u64,
    batch: Option<Batch>,
    batch_pos: usize,
    schema: Option<Arc<Schema>>,
    meta: Option<FileMeta>,
    /// Report a `Frame::Boundary` as a soft end of input (`stop_at_boundaries`).
    stop_at_boundary: bool,
    /// Stopped at a boundary; `resume_after_boundary` continues.
    at_boundary: bool,
    /// The most the next OS read asks for ([`FIRST_READ`] up to [`READ_SIZE`]).
    read_size: usize,
    /// Ends a read that waits ([`Input::end_reads_with`]).
    cancelled: Option<Arc<AtomicBool>>,
}

impl Core {
    fn new(src: Src, meta: Option<FileMeta>) -> Core {
        let eof = matches!(src, Src::Empty);
        Core {
            src,
            buf: Vec::new(),
            frame: None,
            pos: 0,
            end: 0,
            eof,
            read_total: 0,
            batch: None,
            batch_pos: 0,
            schema: None,
            meta,
            stop_at_boundary: false,
            at_boundary: false,
            read_size: FIRST_READ,
            cancelled: None,
        }
    }

    fn current(&self) -> &[u8] {
        match &self.frame {
            Some(b) => &b[self.pos..self.end],
            None => &self.buf[self.pos..self.end],
        }
    }

    fn has_bytes(&self) -> bool {
        self.pos < self.end
    }

    /// Nothing buffered (past `used` rows of the current batch) and the next read from
    /// an in-process edge would wait.
    fn would_block(&self, used: usize) -> bool {
        if self.eof || self.at_boundary || self.has_bytes() {
            return false;
        }
        if let Some(b) = &self.batch
            && self.batch_pos + used < b.len()
        {
            return false;
        }
        match &self.src {
            Src::Port(p) => p.would_block(),
            _ => false,
        }
    }

    /// Loads the next unit of input unless buffered bytes or rows remain.
    /// `want` bounds a read from an OS stream (`next_chunk_max`); frames come whole.
    fn next_unit(&mut self, want: usize) -> io::Result<Unit> {
        loop {
            if self.has_bytes() {
                return Ok(Unit::Bytes);
            }
            if let Some(b) = &self.batch
                && self.batch_pos < b.len()
            {
                return Ok(Unit::Rows);
            }
            self.batch = None;
            if self.eof || self.at_boundary {
                return Ok(Unit::Eof);
            }
            match &mut self.src {
                Src::Empty => self.eof = true,
                Src::Reader(_) | Src::File(_) | Src::OwnedFile(_) => {
                    self.frame = None;
                    if let (Some(c), Src::File(f) | Src::OwnedFile(f)) =
                        (&self.cancelled, &self.src)
                    {
                        while !gvnix_sys::wait_readable(f, 100) {
                            if c.load(Ordering::Relaxed) {
                                return Err(io::Error::other("cancelled"));
                            }
                        }
                    }
                    let size = want.clamp(1, READ_SIZE).min(self.read_size);
                    if self.buf.len() < size {
                        self.buf.resize(size, 0);
                    }
                    let r: &mut dyn Read = match &mut self.src {
                        Src::Reader(r) => r,
                        Src::File(f) | Src::OwnedFile(f) => f,
                        _ => unreachable!(),
                    };
                    let n = loop {
                        match r.read(&mut self.buf[..size]) {
                            Ok(n) => break n,
                            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                            Err(e) => return Err(e),
                        }
                    };
                    if n == size && size == self.read_size {
                        self.read_size = (size * 2).min(READ_SIZE);
                    }
                    (self.pos, self.end) = (0, n);
                    self.read_total += n as u64;
                    if n == 0 {
                        self.eof = true;
                    }
                }
                Src::Port(p) => match p.recv()? {
                    None => self.eof = true,
                    Some(m) => match m.body {
                        Frame::Bytes(b) => {
                            (self.pos, self.end) = (0, b.len());
                            self.frame = Some(b);
                        }
                        Frame::Batch(b) => {
                            self.schema = Some(b.schema.clone());
                            self.batch = Some(b);
                            self.batch_pos = 0;
                        }
                        Frame::SchemaAnnounce(s) => self.schema = Some(s),
                        Frame::Eos(_) => self.eof = true,
                        // Error records travel on `err` ports; ignore strays on data ports.
                        Frame::Err(_) => {}
                        Frame::Boundary => {
                            if self.stop_at_boundary {
                                self.at_boundary = true;
                            }
                        }
                    },
                },
            }
        }
    }

    /// The next chunk of bytes (rows are rendered as text); empty at EOF.
    fn chunk(&mut self) -> io::Result<&[u8]> {
        self.chunk_max(READ_SIZE)
    }

    /// `chunk`, reading at most `want` bytes from an OS stream when the buffer is empty.
    fn chunk_max(&mut self, want: usize) -> io::Result<&[u8]> {
        loop {
            match self.next_unit(want)? {
                Unit::Bytes => return Ok(self.current()),
                Unit::Eof => return Ok(&[]),
                Unit::Rows => self.render_batch(),
            }
        }
    }

    /// Renders the rest of the loaded batch into `buf` (text mode for byte readers).
    fn render_batch(&mut self) {
        let Some(b) = self.batch.take() else { return };
        self.frame = None;
        self.buf.clear();
        for (i, row) in b.iter().enumerate() {
            if i >= self.batch_pos {
                render_row(&b.schema, row, &mut self.buf);
            }
        }
        (self.pos, self.end) = (0, self.buf.len());
        self.batch_pos = 0;
    }

    fn consume(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.end);
    }

    /// Moves an OS file back by `n` consumed bytes (clamped to what was consumed), and
    /// over the bytes read ahead but not consumed: the descriptor then sits right after the
    /// last byte used, and the next read starts there. Only a [`Src::File`] or
    /// [`Src::OwnedFile`] that can seek does this (api-0.19: GNU `tail` reads an operand
    /// backwards); anything else returns 0 and keeps its state, as a pipe loses read-ahead.
    fn seek_back(&mut self, n: u64) -> u64 {
        use std::io::{Seek, SeekFrom};
        // Only OS reads count in `read_total`: a frame or batch (in-process edge) is not
        // seekable, and its bytes must not reach the arithmetic below.
        if self.frame.is_some() || self.batch.is_some() {
            return 0;
        }
        let (Src::File(f) | Src::OwnedFile(f)) = &mut self.src else {
            return 0;
        };
        let ahead = (self.end - self.pos) as u64;
        let n = n.min(self.read_total.saturating_sub(ahead));
        if n == 0 && ahead == 0 {
            return 0;
        }
        let Ok(back) = i64::try_from(ahead + n) else {
            return 0;
        };
        if f.seek(SeekFrom::Current(-back)).is_err() {
            return 0;
        }
        self.read_total -= ahead + n;
        (self.pos, self.end, self.eof) = (0, 0, false);
        n
    }

    /// GNU `wc -c`'s `fstat` shortcut (`wc.c`, `wc()`: `usable_st_size`, then `lseek`). For a
    /// regular OS file, moves over the bytes its size accounts for without reading them and
    /// returns how many it moved over, counting what was buffered but not handed out. The
    /// two GNU cases:
    /// - the size is not a multiple of the page size: seek to `st_size`, and the input
    ///   then ends there (GNU sets `skip_read`). Nothing moves if the position is already
    ///   at or past the size; the input is then read as usual.
    /// - the size is a page multiple (a `/proc` or `/sys` file may report a whole page
    ///   whatever it holds): seek to `size - size % (st_blksize + 1)` if that is ahead,
    ///   and the rest is read as usual, so the count is still exact.
    ///
    /// Anything else (a pipe, a terminal, an in-process edge, a non-regular file) returns 0
    /// and changes nothing.
    fn skip_sized(&mut self) -> u64 {
        use std::io::{Seek, SeekFrom};
        if self.frame.is_some() || self.batch.is_some() || self.eof {
            return 0;
        }
        let f = match &mut self.src {
            Src::File(f) | Src::OwnedFile(f) => f,
            _ => return 0,
        };
        let Some((size, blk)) = gvnix_sys::sized_file(f) else {
            return 0;
        };
        let Ok(cur) = f.stream_position() else {
            return 0;
        };
        let ahead = (self.end - self.pos) as u64;
        self.pos = self.end;
        let mut moved = 0;
        if size % gvnix_sys::page_size() != 0 {
            if cur < size && f.seek(SeekFrom::Start(size)).is_ok() {
                moved = size - cur;
                self.eof = true;
            }
        } else {
            let hi = size - size % (blk + 1);
            if cur < hi && f.seek(SeekFrom::Start(hi)).is_ok() {
                moved = hi - cur;
            }
        }
        // The bytes moved over count as read: `unread` may give them back.
        self.read_total += moved;
        ahead + moved
    }

    /// At the end of the stage: a shared file is left just after the bytes the stage used.
    /// An operand's own descriptor is not: nobody reads it after the stage.
    fn settle(&mut self) {
        if matches!(self.src, Src::File(_)) {
            self.seek_back(0);
        }
    }
}

enum CoreRef {
    Own(Box<Core>),
    Shared(Arc<Mutex<Core>>),
}

enum Guard<'a> {
    Own(&'a mut Core),
    Shared(MutexGuard<'a, Core>),
}

impl std::ops::Deref for Guard<'_> {
    type Target = Core;
    fn deref(&self) -> &Core {
        match self {
            Guard::Own(c) => c,
            Guard::Shared(g) => g,
        }
    }
}

impl std::ops::DerefMut for Guard<'_> {
    fn deref_mut(&mut self) -> &mut Core {
        match self {
            Guard::Own(c) => c,
            Guard::Shared(g) => g,
        }
    }
}

/// One input port: stdin, an operand file, or an in-process edge.
pub struct Input {
    core: CoreRef,
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Input")
    }
}

impl Input {
    pub(crate) fn from_src(src: Src, meta: Option<FileMeta>) -> Input {
        Input {
            core: CoreRef::Own(Box::new(Core::new(src, meta))),
        }
    }

    /// An input whose state can be shared (stdin: `cat - -` reads it once, then sees EOF).
    pub(crate) fn shared(src: Src, meta: Option<FileMeta>) -> Input {
        Input {
            core: CoreRef::Shared(Arc::new(Mutex::new(Core::new(src, meta)))),
        }
    }

    /// Another handle on the same shared state (an owned input is moved, not shared).
    pub(crate) fn share(&mut self) -> Input {
        match &self.core {
            CoreRef::Shared(c) => Input {
                core: CoreRef::Shared(c.clone()),
            },
            CoreRef::Own(_) => {
                let shared = Arc::new(Mutex::new(Core::new(Src::Empty, None)));
                let own = std::mem::replace(&mut self.core, CoreRef::Shared(shared.clone()));
                if let (CoreRef::Own(c), Ok(mut g)) = (own, shared.lock()) {
                    *g = *c;
                }
                Input {
                    core: CoreRef::Shared(shared),
                }
            }
        }
    }

    /// An input that is already at EOF.
    pub fn empty() -> Input {
        Input::from_src(Src::Empty, None)
    }

    fn guard(&mut self) -> Guard<'_> {
        match &mut self.core {
            CoreRef::Own(c) => Guard::Own(c),
            CoreRef::Shared(c) => Guard::Shared(c.lock().unwrap_or_else(|p| p.into_inner())),
        }
    }

    /// Metadata of the underlying file, when the input is a file or an OS stream.
    pub fn meta(&mut self) -> Option<FileMeta> {
        self.guard().meta.clone()
    }

    /// The schema announced upstream, when the input is an in-process edge carrying rows.
    ///
    /// On an in-process port whose first frame has not been read yet, this waits for it
    /// (the upstream announces its schema before its first batch) and keeps it buffered,
    /// so asking before reading is the same as asking after (api-0.27). A byte edge, an
    /// OS stream or a file has no schema: `None`, and nothing is read from them.
    pub fn schema(&mut self) -> Option<Arc<Schema>> {
        let mut c = self.guard();
        if c.schema.is_none() && matches!(c.src, Src::Port(_)) {
            // An error stays with the port: the next read reports it.
            let _ = c.next_unit(READ_SIZE);
        }
        c.schema.clone()
    }

    /// Lines without their terminator (`b'\n'`, or `0` for `-z`).
    pub fn lines(&mut self, term: u8) -> LineIter<'_> {
        LineIter {
            core: self.guard(),
            term,
            buf: Vec::new(),
            terminated: false,
        }
    }

    /// Gives back unused bytes at the end of the stage (see `Core::settle`).
    pub(crate) fn settle(&mut self) {
        self.guard().settle();
    }

    /// api-0.62: moves this input's state (source and buffered bytes) into a new input and
    /// leaves this one at its end, so a thread can read it without holding the stage's
    /// shared handle (`ExternalChild::run_with` feeds a child from it).
    pub(crate) fn detach(&mut self) -> Input {
        let mut g = self.guard();
        let core = std::mem::replace(&mut *g, Core::new(Src::Empty, None));
        Input::from_src_core(core)
    }

    fn from_src_core(core: Core) -> Input {
        Input {
            core: CoreRef::Own(Box::new(core)),
        }
    }

    /// Whether this input reads an OS file or stream (not an in-process edge).
    pub(crate) fn is_os_file(&mut self) -> bool {
        matches!(self.guard().src, Src::File(_))
    }

    /// api-0.62: a duplicate of the OS file behind this input (stdin, `< f`), for a child
    /// process that reads it itself as GNU `env`'s `exec` would (a terminal stays a
    /// terminal). Only while nothing is buffered: read-ahead on a seekable file is given
    /// back first; bytes a pipe or terminal already handed over cannot be, so then `None`
    /// (feed the child through a pipe). `None` too for an in-process edge.
    pub(crate) fn os_file(&mut self) -> Option<std::fs::File> {
        let mut g = self.guard();
        g.settle();
        if g.eof || g.has_bytes() || g.frame.is_some() || g.batch.is_some() {
            return None;
        }
        match &g.src {
            Src::File(f) => f.try_clone().ok(),
            _ => None,
        }
    }

    /// See [`crate::ctx::RunCtx::end_waiting_reads`].
    pub(crate) fn end_reads_with(&mut self, cancelled: Arc<AtomicBool>) {
        self.guard().cancelled = Some(cancelled);
    }

    /// Makes a stream boundary (`Frame::Boundary`, api-0.38: `tail -F` reopened or found
    /// truncated its file) read as an end of input, so a record decoder can drop a record
    /// split across it and start afresh; [`Input::resume_after_boundary`] then continues.
    /// Without this call boundaries are invisible, which is right for byte and line readers.
    pub fn stop_at_boundaries(&mut self) {
        self.guard().stop_at_boundary = true;
    }

    /// After an end of input: `true` if it was a boundary (the stream goes on, reading
    /// continues from here), `false` at the real end.
    pub fn resume_after_boundary(&mut self) -> bool {
        let mut c = self.guard();
        std::mem::replace(&mut c.at_boundary, false)
    }

    /// Raw bytes, chunk by chunk (rows from upstream are rendered as text).
    pub fn chunks(&mut self) -> ChunkIter<'_> {
        ChunkIter { core: self.guard() }
    }

    /// Structured rows. A byte stream reads as `gvnix.text@1` rows `{line, lineno}`.
    /// Whether the next read would wait for the producer (api-0.41): nothing is buffered
    /// and the in-process edge is empty. A stage that holds output (rows in a batch, an
    /// encoder's buffer) flushes it then, so a downstream reader sees what is done while a
    /// slow producer (`tail -f`) is quiet. `false` for OS streams and files (a read there
    /// may wait, but cannot be asked).
    pub fn would_block(&mut self) -> bool {
        self.guard().would_block(0)
    }

    pub fn rows(&mut self) -> RowIter<'_> {
        RowIter {
            core: self.guard(),
            line: Vec::new(),
            text_row: Vec::new(),
            lineno: 0,
            from_batch: false,
        }
    }
}

/// Iterator over the lines of an [`Input`] (a lending iterator, so not `Iterator`).
pub struct LineIter<'a> {
    core: Guard<'a>,
    term: u8,
    buf: Vec<u8>,
    terminated: bool,
}

impl LineIter<'_> {
    /// The next line without its terminator, or `None` at EOF.
    pub fn next_line(&mut self) -> Option<io::Result<&[u8]>> {
        self.buf.clear();
        self.terminated = false;
        loop {
            let chunk = match self.core.chunk() {
                Ok(c) => c,
                Err(e) => return Some(Err(e)),
            };
            if chunk.is_empty() {
                return if self.buf.is_empty() {
                    None
                } else {
                    Some(Ok(&self.buf))
                };
            }
            match memchr::memchr(self.term, chunk) {
                Some(i) => {
                    self.buf.extend_from_slice(&chunk[..i]);
                    self.core.consume(i + 1);
                    self.terminated = true;
                    return Some(Ok(&self.buf));
                }
                None => {
                    let n = chunk.len();
                    self.buf.extend_from_slice(chunk);
                    self.core.consume(n);
                }
            }
        }
    }

    /// Whether the line last returned ended with the terminator (false only for a final
    /// line without one: `cat -E` prints `$` only where a newline existed).
    pub fn terminated(&self) -> bool {
        self.terminated
    }
}

/// Iterator over raw chunks of an [`Input`] (a lending iterator).
pub struct ChunkIter<'a> {
    core: Guard<'a>,
}

impl ChunkIter<'_> {
    /// The next non-empty chunk, or `None` at EOF. The chunk is consumed as it is returned
    /// (its bytes stay valid until the next call), so a new iterator never repeats it.
    pub fn next_chunk(&mut self) -> Option<io::Result<&[u8]>> {
        match self.core.chunk() {
            Ok([]) => None,
            Ok(_) => {
                let core = &mut *self.core;
                let (start, end) = (core.pos, core.end);
                core.pos = end;
                Some(Ok(match &core.frame {
                    Some(b) => &b[start..end],
                    None => &core.buf[start..end],
                }))
            }
            Err(e) => Some(Err(e)),
        }
    }

    /// [`next_chunk`](Self::next_chunk), but at most `max` bytes (at least 1), and an OS
    /// stream is read for no more than that: `head -c 4` takes exactly four bytes from a
    /// pipe and leaves the rest to the next reader, as GNU does. Bytes already buffered (or
    /// an in-process frame) are handed out up to `max`; the remainder stays for the next
    /// call. Small `max` values cost a read each — use it for the last stretch of a count.
    pub fn next_chunk_max(&mut self, max: usize) -> Option<io::Result<&[u8]>> {
        let max = max.max(1);
        match self.core.chunk_max(max) {
            Ok([]) => None,
            Ok(_) => {
                let core = &mut *self.core;
                let start = core.pos;
                let end = core.end.min(start + max);
                core.pos = end;
                Some(Ok(match &core.frame {
                    Some(b) => &b[start..end],
                    None => &core.buf[start..end],
                }))
            }
            Err(e) => Some(Err(e)),
        }
    }

    /// Gives back the last `n` bytes this input handed out (clamped to what it handed
    /// out), and returns how many it gave back. Only a seekable OS file can do this, by
    /// seeking: the stage's stdin when it is a regular file or `< f`, or (api-0.19) a
    /// regular-file operand the stage opened, which GNU `tail` reads backwards from its
    /// end (`skip_sized`, then `unread` block by block). The next read — through any
    /// iterator or handle sharing the input (`head -n 1 - -`) — starts with them. When the
    /// stage ends, a shared stdin's descriptor is left there, as GNU `head` leaves it
    /// (`{ head -n 1; cat; } < f`); an operand's descriptor is just closed. A pipe, a
    /// terminal or an in-process edge returns 0 and changes nothing: what was read is
    /// gone, as in GNU. (At the end of every stage the core also gives back what it read
    /// ahead on a shared file.)
    pub fn unread(&mut self, n: u64) -> u64 {
        self.core.seek_back(n)
    }

    /// Moves over the bytes a regular file's size accounts for without reading them, and
    /// returns how many: GNU `wc -c`'s shortcut, so a count of a 20 GB file costs a
    /// `fstat` and a `lseek`. Call it before the first chunk; afterwards read the rest as
    /// usual, which is empty when the size could be trusted and the remainder when it could
    /// not (a size that is a multiple of the page size, as `/proc` and `/sys` files report,
    /// is only trusted up to `size - size % (st_blksize + 1)`, exactly as GNU does). A
    /// pipe, a terminal, an in-process edge or a non-regular file returns 0 and changes
    /// nothing. On the stage's shared stdin (`< f`) the descriptor is left at the end, as
    /// GNU leaves it, and [`unread`](Self::unread) can give the bytes back.
    pub fn skip_sized(&mut self) -> u64 {
        self.core.skip_sized()
    }
}

/// Iterator over structured rows of an [`Input`] (a lending iterator).
pub struct RowIter<'a> {
    core: Guard<'a>,
    line: Vec<u8>,
    text_row: Vec<Value>,
    lineno: u64,
    from_batch: bool,
}

impl RowIter<'_> {
    /// [`Input::would_block`] for the row after the current one.
    pub fn would_block(&self) -> bool {
        self.core.would_block(usize::from(self.from_batch))
    }

    /// The next row, or `None` at EOF.
    pub fn next_row(&mut self) -> Option<io::Result<RowRef<'_>>> {
        if self.from_batch {
            self.core.batch_pos += 1;
            self.from_batch = false;
        }
        match self.core.next_unit(READ_SIZE) {
            Err(e) => Some(Err(e)),
            Ok(Unit::Eof) => None,
            Ok(Unit::Rows) => {
                self.from_batch = true;
                let core = &*self.core;
                let b = core.batch.as_ref()?;
                let idx = match &b.sel {
                    Some(sel) => *sel.get(core.batch_pos)? as usize,
                    None => core.batch_pos,
                };
                Some(Ok(RowRef::new(&b.schema, b.rows.get(idx)?)))
            }
            Ok(Unit::Bytes) => {
                // A byte stream: split one line and present it as a text row.
                self.line.clear();
                loop {
                    let chunk = match self.core.chunk() {
                        Ok(c) => c,
                        Err(e) => return Some(Err(e)),
                    };
                    if chunk.is_empty() {
                        break;
                    }
                    if let Some(i) = memchr::memchr(b'\n', chunk) {
                        self.line.extend_from_slice(&chunk[..i]);
                        self.core.consume(i + 1);
                        break;
                    }
                    let n = chunk.len();
                    self.line.extend_from_slice(chunk);
                    self.core.consume(n);
                }
                self.lineno += 1;
                self.text_row = vec![Value::from_bytes(&self.line), Value::U64(self.lineno)];
                Some(Ok(RowRef::new(text_schema(), &self.text_row)))
            }
        }
    }
}

impl RowIter<'_> {
    /// The values of the row [`RowIter::next_row`] just returned, taken (api-0.75): moved
    /// out of their batch rather than cloned (a selection vector, which may share rows,
    /// clones), or the text row of a byte stream. Call it once, after `next_row` gave a row
    /// and before the next call; the row is gone from the input afterwards.
    pub fn take_current(&mut self) -> Vec<Value> {
        if !self.from_batch {
            return std::mem::take(&mut self.text_row);
        }
        let core = &mut *self.core;
        let pos = core.batch_pos;
        let Some(b) = core.batch.as_mut() else {
            return Vec::new();
        };
        match &b.sel {
            Some(sel) => sel
                .get(pos)
                .and_then(|&i| b.rows.get(i as usize))
                .cloned()
                .unwrap_or_default(),
            None => b.rows.get_mut(pos).map(std::mem::take).unwrap_or_default(),
        }
    }
}

fn text_schema() -> &'static Arc<Schema> {
    static S: std::sync::OnceLock<Arc<Schema>> = std::sync::OnceLock::new();
    S.get_or_init(Schema::text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_core::{PortRef, Sequencer, Status};
    use gvnix_ports::{InProc, OutPort};

    fn reader(b: &[u8]) -> Input {
        Input::from_src(Src::Reader(Box::new(io::Cursor::new(b.to_vec()))), None)
    }

    fn lines(i: &mut Input) -> Vec<(Vec<u8>, bool)> {
        let mut it = i.lines(b'\n');
        let mut v = Vec::new();
        while let Some(l) = it.next_line() {
            let l = l.unwrap().to_vec();
            v.push((l, it.terminated()));
        }
        v
    }

    fn port(frames: Vec<Frame>) -> Input {
        let (mut tx, rx) = InProc::pair(64);
        let mut seq = Sequencer::new(PortRef::new("out", 0));
        for f in frames {
            for m in seq.wrap(f) {
                tx.send(m).unwrap();
            }
        }
        for m in seq.wrap(Frame::Eos(Status::OK)) {
            tx.send(m).unwrap();
        }
        tx.close(Status::OK);
        Input::from_src(Src::Port(Box::new(rx)), None)
    }

    fn text_batch(lines: &[&str]) -> Frame {
        Frame::Batch(Batch::new(
            Schema::text(),
            lines
                .iter()
                .enumerate()
                .map(|(i, l)| vec![Value::from(*l), Value::U64(i as u64 + 1)])
                .collect(),
        ))
    }

    fn file(b: &[u8]) -> (std::fs::File, std::fs::File) {
        use std::io::{Seek, Write};
        let mut f = tempfile::tempfile().unwrap();
        f.write_all(b).unwrap();
        f.rewind().unwrap();
        let probe = f.try_clone().unwrap();
        (f, probe)
    }

    fn rest(mut probe: std::fs::File) -> String {
        let mut s = String::new();
        probe.read_to_string(&mut s).unwrap();
        s
    }

    #[test]
    fn unread_hands_bytes_to_the_next_reader_of_a_shared_file() {
        let (f, probe) = file(b"l1\nl2\nl3\n");
        let mut a = Input::shared(Src::File(f), None);
        let mut b = a.share();
        {
            let mut it = a.chunks();
            assert_eq!(it.next_chunk().unwrap().unwrap(), b"l1\nl2\nl3\n");
            assert_eq!(it.unread(6), 6);
            assert_eq!(it.unread(99), 3, "clamped to what was handed out");
            assert_eq!(it.next_chunk().unwrap().unwrap(), b"l1\nl2\nl3\n");
            assert_eq!(it.unread(6), 6);
        }
        assert_eq!(
            lines(&mut b),
            vec![(b"l2".to_vec(), true), (b"l3".to_vec(), true)]
        );
        a.settle();
        assert_eq!(rest(probe), "");
    }

    #[test]
    fn skip_sized_moves_over_a_regular_file_without_reading_it() {
        // 10 bytes: not a page multiple, so the size is trusted and the input ends there.
        let (f, probe) = file(b"0123456789");
        let mut i = Input::shared(Src::File(f), None);
        {
            let mut it = i.chunks();
            assert_eq!(it.next_chunk_max(3).unwrap().unwrap(), b"012");
            assert_eq!(it.skip_sized(), 7, "from the position, not from 0");
            assert!(it.next_chunk().is_none());
            assert_eq!(it.skip_sized(), 0, "nothing left");
        }
        i.settle();
        assert_eq!(
            rest(probe),
            "",
            "`{{ wc -c; cat; }} < f`: the descriptor is left at the end"
        );
        // An operand the stage opened itself, with read-ahead buffered: that counts too.
        let (f, _) = file(b"abcdef");
        let mut i = Input::from_src(Src::OwnedFile(f), None);
        let mut it = i.chunks();
        assert_eq!(it.next_chunk_max(1).unwrap().unwrap(), b"a");
        assert_eq!(it.skip_sized(), 5);
        assert!(it.next_chunk().is_none());
    }

    #[test]
    fn skip_sized_trusts_a_page_multiple_only_up_to_a_block_and_reads_the_rest() {
        // GNU: a size that is a page multiple may be a /proc or /sys file's guess, so it seeks
        // to `size - size % (blksize + 1)` and reads the rest.
        let page = gvnix_sys::page_size() as usize;
        let data: Vec<u8> = (0..page * 2).map(|i| (i % 251) as u8).collect();
        let (f, _) = file(&data);
        let (_, blk) = gvnix_sys::sized_file(&f).unwrap();
        let hi = (data.len() as u64) - (data.len() as u64) % (blk + 1);
        let mut i = Input::shared(Src::File(f), None);
        let mut it = i.chunks();
        assert_eq!(it.skip_sized(), hi);
        let mut n = 0;
        while let Some(c) = it.next_chunk() {
            n += c.unwrap().len();
        }
        assert_eq!(hi + n as u64, data.len() as u64, "the count is still exact");
    }

    #[test]
    fn skip_sized_does_nothing_where_the_size_says_nothing() {
        let mut i = reader(b"abc");
        assert_eq!(i.chunks().skip_sized(), 0);
        assert_eq!(i.chunks().next_chunk().unwrap().unwrap(), b"abc");
        let mut i = port(vec![Frame::Bytes(bytes::Bytes::from_static(b"abc"))]);
        assert_eq!(i.chunks().skip_sized(), 0);
        assert_eq!(i.chunks().next_chunk().unwrap().unwrap(), b"abc");
    }

    #[test]
    fn unread_across_chunks_and_after_eof() {
        let big: Vec<u8> = (0..READ_SIZE * 2 + 10)
            .map(|i| b'a' + (i % 26) as u8)
            .collect();
        let (f, probe) = file(&big);
        let mut i = Input::shared(Src::File(f), None);
        {
            let mut it = i.chunks();
            let mut n = 0;
            while let Some(c) = it.next_chunk() {
                n += c.unwrap().len();
            }
            assert_eq!(n, big.len());
            assert_eq!(it.unread(READ_SIZE as u64 + 5), READ_SIZE as u64 + 5);
        }
        i.settle();
        assert_eq!(rest(probe).as_bytes(), &big[READ_SIZE + 5..]);
    }

    #[cfg(unix)]
    #[test]
    fn next_chunk_max_reads_no_more_than_asked_from_a_pipe() {
        use std::io::Write;
        let (r, mut w) = io::pipe().unwrap();
        w.write_all(b"abcdef").unwrap();
        drop(w);
        let mut i = Input::shared(Src::Reader(Box::new(r)), None);
        let mut j = i.share();
        {
            let mut it = i.chunks();
            assert_eq!(it.next_chunk_max(2).unwrap().unwrap(), b"ab");
            assert_eq!(it.next_chunk_max(0).unwrap().unwrap(), b"c");
        }
        let mut it = j.chunks();
        assert_eq!(it.next_chunk().unwrap().unwrap(), b"def");
        assert!(it.next_chunk_max(5).is_none());
    }

    /// A stream starts with a 16 KiB read and doubles each read that fills its buffer,
    /// up to 128 KiB; a short read does not grow it. Every byte arrives, in order.
    #[test]
    fn reads_start_small_and_grow_to_the_read_size() {
        struct Sizes(Arc<Mutex<Vec<usize>>>, Vec<u8>, usize);
        impl Read for Sizes {
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                self.0.lock().unwrap().push(b.len());
                // a short read once, after the 32 KiB one
                let cap = if self.0.lock().unwrap().len() == 3 {
                    100
                } else {
                    b.len()
                };
                let n = cap.min(self.1.len() - self.2);
                b[..n].copy_from_slice(&self.1[self.2..self.2 + n]);
                self.2 += n;
                Ok(n)
            }
        }
        let data: Vec<u8> = (0..READ_SIZE * 3).map(|i| (i % 251) as u8).collect();
        let sizes = Arc::new(Mutex::new(Vec::new()));
        let src = Sizes(sizes.clone(), data.clone(), 0);
        let mut i = Input::shared(Src::Reader(Box::new(src)), None);
        let mut got = Vec::new();
        let mut it = i.chunks();
        while let Some(c) = it.next_chunk() {
            got.extend_from_slice(c.unwrap());
        }
        assert_eq!(got, data);
        let k = 1024;
        let s = sizes.lock().unwrap().clone();
        assert_eq!(&s[..6], &[16 * k, 32 * k, 64 * k, 64 * k, 128 * k, 128 * k]);
        assert!(s.iter().all(|&n| n <= READ_SIZE));
    }

    #[test]
    fn next_chunk_max_splits_a_buffered_chunk() {
        let mut i = reader(b"abcdef");
        let mut it = i.chunks();
        assert_eq!(it.next_chunk().unwrap().unwrap(), b"abcdef");
        let mut i = reader(b"abcdef");
        let mut it = i.chunks();
        assert_eq!(it.next_chunk_max(4).unwrap().unwrap(), b"abcd");
        assert_eq!(it.next_chunk_max(4).unwrap().unwrap(), b"ef");
        assert!(it.next_chunk_max(4).is_none());
    }

    #[test]
    fn unread_and_settle_ignore_in_process_frames() {
        // A stage that stops in the middle of a frame (`seq … | head -c 3 | cat` in `gvnix run`)
        let mut i = port(vec![Frame::Bytes(bytes::Bytes::from_static(b"abcdef"))]);
        {
            let mut it = i.chunks();
            assert_eq!(it.next_chunk_max(3).unwrap().unwrap(), b"abc");
            assert_eq!(it.unread(2), 0);
        }
        i.settle();
        assert_eq!(i.chunks().next_chunk().unwrap().unwrap(), b"def");
    }

    #[test]
    fn unread_walks_an_operand_backwards_and_settle_leaves_it() {
        // api-0.19: GNU `tail` on a file operand — move to the end by its size, then give
        // back block by block and read each block again.
        use std::io::{Seek, SeekFrom};
        let (f, mut probe) = file(b"l1\nl2\nl3\n");
        let mut i = Input::from_src(Src::OwnedFile(f), None);
        {
            let mut it = i.chunks();
            assert_eq!(it.skip_sized(), 9);
            assert_eq!(it.unread(3), 3);
            assert_eq!(it.next_chunk().unwrap().unwrap(), b"l3\n");
            assert_eq!(it.unread(6), 6, "the block just read, and one more line");
            assert_eq!(it.next_chunk_max(3).unwrap().unwrap(), b"l2\n");
            assert_eq!(it.unread(99), 6, "clamped to the start of the file");
            assert_eq!(it.next_chunk().unwrap().unwrap(), b"l1\nl2\nl3\n");
        }
        // `settle` does not seek an operand's descriptor back over read-ahead (nobody reads
        // it afterwards); a shared file would be left after "l1\n".
        probe.seek(SeekFrom::Start(0)).unwrap();
        let mut i = Input::from_src(Src::OwnedFile(probe.try_clone().unwrap()), None);
        assert_eq!(i.lines(b'\n').next_line().unwrap().unwrap(), b"l1");
        i.settle();
        assert_eq!(probe.stream_position().unwrap(), 9);
    }

    #[test]
    fn unread_does_nothing_where_it_cannot_seek() {
        let mut i = reader(b"abc");
        let mut it = i.chunks();
        assert_eq!(it.next_chunk().unwrap().unwrap(), b"abc");
        assert_eq!(it.unread(2), 0);
        assert!(it.next_chunk().is_none());
    }

    #[test]
    fn settle_leaves_a_shared_file_after_the_bytes_used() {
        let (f, probe) = file(b"l1\nl2\nl3\n");
        let mut i = Input::shared(Src::File(f), None);
        assert_eq!(i.lines(b'\n').next_line().unwrap().unwrap(), b"l1");
        i.settle();
        assert_eq!(rest(probe), "l2\nl3\n");
    }

    #[cfg(unix)]
    #[test]
    fn settle_ignores_what_cannot_seek() {
        use std::io::Write;
        let (r, mut w) = io::pipe().unwrap();
        w.write_all(b"a\nb\n").unwrap();
        drop(w);
        let f = std::fs::File::from(std::os::fd::OwnedFd::from(r));
        let mut i = Input::shared(Src::File(f), None);
        assert_eq!(i.lines(b'\n').next_line().unwrap().unwrap(), b"a");
        i.settle(); // ESPIPE: the read-ahead stays in the core
        assert_eq!(lines(&mut i), vec![(b"b".to_vec(), true)]);
    }

    #[test]
    fn lines_track_the_final_terminator() {
        let mut i = reader(b"a\nb\n\nc");
        assert_eq!(
            lines(&mut i),
            vec![
                (b"a".to_vec(), true),
                (b"b".to_vec(), true),
                (vec![], true),
                (b"c".to_vec(), false)
            ]
        );
        assert!(lines(&mut reader(b"")).is_empty());
    }

    #[test]
    fn lines_with_nul_terminator() {
        let mut i = reader(b"a\0b\nc\0");
        let mut it = i.lines(0);
        assert_eq!(it.next_line().unwrap().unwrap(), b"a");
        assert_eq!(it.next_line().unwrap().unwrap(), b"b\nc");
        assert!(it.next_line().is_none());
    }

    #[test]
    fn lines_longer_than_a_read() {
        let long = vec![b'x'; READ_SIZE * 3 + 7];
        let mut data = long.clone();
        data.push(b'\n');
        let got = lines(&mut reader(&data));
        assert_eq!(got, vec![(long, true)]);
    }

    #[test]
    fn chunks_cover_everything() {
        let data: Vec<u8> = (0..(READ_SIZE * 2 + 5)).map(|i| i as u8).collect();
        let mut i = reader(&data);
        let mut got = Vec::new();
        let mut it = i.chunks();
        while let Some(c) = it.next_chunk() {
            got.extend_from_slice(c.unwrap());
        }
        assert_eq!(got, data);
    }

    #[test]
    fn port_bytes_and_rows_read_as_bytes() {
        let mut i = port(vec![
            Frame::Bytes(bytes::Bytes::from_static(b"x\ny")),
            text_batch(&["r1", "r2"]),
        ]);
        let got: Vec<Vec<u8>> = lines(&mut i).into_iter().map(|(l, _)| l).collect();
        assert_eq!(got, vec![b"x".to_vec(), b"yr1".to_vec(), b"r2".to_vec()]);
    }

    #[test]
    fn bytes_read_as_text_rows() {
        let mut i = reader(b"a\n\xff\n");
        let mut it = i.rows();
        let r = it.next_row().unwrap().unwrap();
        assert_eq!(r.get_named("line"), Some(&Value::from("a")));
        assert_eq!(r.get_named("lineno"), Some(&Value::U64(1)));
        let r = it.next_row().unwrap().unwrap();
        assert_eq!(r.get(0).as_bytes(), Some(&b"\xff"[..]));
        assert!(it.next_row().is_none());
    }

    #[test]
    fn port_rows_read_as_rows_with_selection() {
        let Frame::Batch(mut b) = text_batch(&["a", "b", "c"]) else {
            unreachable!()
        };
        b.sel = Some(Arc::from(&[2u32, 0][..]));
        let mut i = port(vec![Frame::Batch(b), text_batch(&["d"])]);
        let mut it = i.rows();
        let mut got = Vec::new();
        while let Some(r) = it.next_row() {
            got.push(r.unwrap().get(0).clone());
        }
        assert_eq!(
            got,
            vec![Value::from("c"), Value::from("a"), Value::from("d")]
        );
        drop(it);
        assert_eq!(i.schema().unwrap().id.applet, "gvnix.text");
    }

    #[test]
    fn schema_before_the_first_read_waits_for_the_announce() {
        let mut i = port(vec![text_batch(&["a", "b"])]);
        assert_eq!(i.schema().unwrap().id.applet, "gvnix.text");
        // the batch it loaded is still there
        let mut it = i.rows();
        assert_eq!(it.next_row().unwrap().unwrap().get(0), &Value::from("a"));
        assert_eq!(it.next_row().unwrap().unwrap().get(0), &Value::from("b"));
        assert!(it.next_row().is_none());
        // a byte edge has none, and its bytes are not lost
        let mut b = port(vec![Frame::Bytes(bytes::Bytes::from_static(b"x\n"))]);
        assert!(b.schema().is_none());
        assert_eq!(lines(&mut b), vec![(b"x".to_vec(), true)]);
    }

    #[test]
    fn shared_stdin_is_read_once() {
        let mut stdin = Input::shared(
            Src::Reader(Box::new(io::Cursor::new(b"1\n2\n".to_vec()))),
            None,
        );
        let mut a = stdin.share();
        assert_eq!(lines(&mut a).len(), 2);
        let mut b = stdin.share();
        assert!(lines(&mut b).is_empty(), "second use sees EOF");
    }

    #[test]
    fn share_of_an_owned_input_moves_its_state() {
        let mut i = reader(b"q\n");
        let mut s = i.share();
        assert_eq!(lines(&mut s).len(), 1);
        assert!(lines(&mut i).is_empty());
    }
}
