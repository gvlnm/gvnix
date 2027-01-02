//! Output ports (04 §4): bytes, lines, and rows, to an OS stream (the text boundary) or to
//! an in-process edge (batched messages with envelopes).

use crate::Flow;
use crate::text::{RowRef, TextFormatter, TextWriter, render_row};
use gvnix_core::{Batch, FieldId, Frame, PlatformSet, Schema, Sequencer, Status, Value};
use gvnix_ports::{OutPort, SendError};
use gvnix_sys::FileMeta;
use std::io::{self, BufWriter, Write};
use std::sync::Arc;

/// Bytes per `Frame::Bytes` on an in-process edge.
const CHUNK: usize = 64 * 1024;
/// Rows per `Frame::Batch`.
const BATCH_ROWS: usize = 1024;

/// How `line()` reaches the next stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineMode {
    /// `line` + terminator as bytes (the default; preserves a missing final newline).
    Bytes,
    /// Text-schema rows `{line, lineno}` (when the consumer reads rows).
    Rows,
}

/// Reports the current offset of an output file and whether it appends.
pub type PositionProbe = Box<dyn FnMut() -> Option<(u64, bool)> + Send>;

/// A writer whose bytes become visible only when committed (api-0.125): an S3 object, later
/// other sinks with transactions. Dropping it uncommitted must abort it.
pub trait Committing: Write + Send {
    /// The stream ended well: make what was written visible.
    fn commit(&mut self) -> io::Result<()>;
    /// Abandon what was written; nothing becomes visible.
    fn abort(&mut self);
}

type Shared = std::sync::Arc<std::sync::Mutex<Box<dyn Committing>>>;

/// The `Write` side of a [`Committing`] writer shared with its [`WriterSink`].
struct CommitHalf(Shared);

impl Write for CommitHalf {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).flush()
    }
}

pub(crate) struct WriterSink {
    w: BufWriter<Box<dyn Write + Send>>,
    fmt: Option<Box<dyn TextFormatter>>,
    header_done: bool,
    /// Flush after every write (terminals, stderr).
    eager: bool,
    meta: Option<FileMeta>,
    probe: Option<PositionProbe>,
    /// The process's own stdout: a closed reader fails the stage with 141, as SIGPIPE
    /// does for GNU tools. Between stages a closed reader is not an error.
    sigpipe: bool,
    /// The OS file behind `w` (the process's stdout, `> f`), which a child process can be
    /// given to write itself ([`Output::os_file`]).
    os: Option<std::fs::File>,
    /// A [`Committing`] writer: committed or aborted by `finish`.
    commit: Option<Shared>,
}

pub(crate) struct PortSink {
    port: Box<dyn OutPort>,
    seq: Sequencer,
    buf: Vec<u8>,
    rows: Vec<Vec<Value>>,
    rows_schema: Option<Arc<Schema>>,
    /// Used when the consumer reads text (`LineMode::Bytes`): rows are rendered here, by the
    /// producer, exactly as at an OS-stream boundary.
    fmt: Option<Box<dyn TextFormatter>>,
    header_done: bool,
}

pub(crate) enum Sink {
    Writer(WriterSink),
    Port(PortSink),
    Null,
}

impl Sink {
    pub(crate) fn writer(
        w: Box<dyn Write + Send>,
        eager: bool,
        meta: Option<FileMeta>,
        probe: Option<PositionProbe>,
        sigpipe: bool,
    ) -> Sink {
        Sink::Writer(WriterSink {
            w: BufWriter::with_capacity(if eager { 8 * 1024 } else { CHUNK }, w),
            fmt: None,
            header_done: false,
            eager,
            meta,
            probe,
            sigpipe,
            os: None,
            commit: None,
        })
    }

    pub(crate) fn committing(c: Box<dyn Committing>) -> Sink {
        let shared: Shared = std::sync::Arc::new(std::sync::Mutex::new(c));
        let mut s = Sink::writer(
            Box::new(CommitHalf(shared.clone())),
            false,
            None,
            None,
            false,
        );
        if let Sink::Writer(w) = &mut s {
            w.commit = Some(shared);
        }
        s
    }

    pub(crate) fn port(port: Box<dyn OutPort>, name: &str) -> Sink {
        Sink::Port(PortSink {
            port,
            seq: Sequencer::new(gvnix_core::PortRef::new(name, 0)),
            buf: Vec::new(),
            rows: Vec::new(),
            rows_schema: None,
            fmt: None,
            header_done: false,
        })
    }
}

/// One output port.
pub struct Output {
    sink: Sink,
    mode: LineMode,
    /// The stage's row schema (from `describe`).
    schema: Arc<Schema>,
    lineno: u64,
    closed: bool,
    error: Option<io::Error>,
    /// [`OutSink::note`]
    notes: Vec<String>,
    /// `StageIo::abandon_output`
    abandoned: bool,
}

impl std::fmt::Debug for Output {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Output")
    }
}

impl PortSink {
    fn send(&mut self, f: Frame) -> Result<(), SendError> {
        for m in self.seq.wrap(f) {
            self.port.send(m)?;
        }
        Ok(())
    }

    fn flush_bytes(&mut self) -> Result<(), SendError> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let b = bytes::Bytes::from(std::mem::take(&mut self.buf));
        self.send(Frame::Bytes(b))
    }

    fn flush_rows(&mut self) -> Result<(), SendError> {
        if self.rows.is_empty() {
            return Ok(());
        }
        let Some(schema) = self.rows_schema.clone() else {
            return Ok(());
        };
        // the next batch starts as large as this one was: no regrowth (realloc) for a
        // stream of full batches, and no big block for one that flushes a row at a time
        let next = Vec::with_capacity(self.rows.len());
        let rows = std::mem::replace(&mut self.rows, next);
        self.send(Frame::Batch(Batch::new(schema, rows)))
    }

    fn flush(&mut self) -> Result<(), SendError> {
        self.flush_bytes()?;
        self.flush_rows()
    }
}

impl Output {
    pub(crate) fn new(sink: Sink, mode: LineMode, schema: Arc<Schema>) -> Output {
        Output {
            sink,
            mode,
            schema,
            lineno: 0,
            closed: false,
            error: None,
            notes: Vec::new(),
            abandoned: false,
        }
    }

    pub(crate) fn set_formatter(&mut self, f: Option<Box<dyn TextFormatter>>) {
        match &mut self.sink {
            Sink::Writer(w) => w.fmt = f,
            Sink::Port(p) => p.fmt = f,
            Sink::Null => {}
        }
    }

    pub(crate) fn set_schema(&mut self, s: Arc<Schema>) {
        self.schema = s;
    }

    /// Whether this output goes straight to a terminal (the runner writes a terminal
    /// eagerly, and only the process's stdout and stderr can be one).
    ///
    /// Public since api-0.78, for an applet that collects bytes itself (04 §9.1): on a
    /// terminal it hands them over after every row, as stdio line-buffers there; a batch
    /// kept until it fills would show nothing while the input waits.
    pub fn is_terminal(&self) -> bool {
        matches!(&self.sink, Sink::Writer(w) if w.eager && w.sigpipe)
    }

    pub(crate) fn set_os_file(&mut self, f: std::fs::File) {
        if let Sink::Writer(w) = &mut self.sink {
            w.os = Some(f);
        }
    }

    /// api-0.62: a duplicate of the OS file this output writes to, for a child process that
    /// writes there itself as GNU `env`'s `exec` would (a terminal stays a terminal). Only
    /// for a plain byte stream: no text formatter, and what was written so far flushed
    /// first, so the bytes stay in order. `None` for an in-process edge, an output that
    /// failed, or one the runner gave no file.
    pub(crate) fn os_file(&mut self) -> Option<std::fs::File> {
        if self.closed {
            return None;
        }
        let Sink::Writer(w) = &mut self.sink else {
            return None;
        };
        if w.fmt.is_some() {
            return None;
        }
        let f = w.os.as_ref()?.try_clone().ok()?;
        let r = w.w.flush();
        if self.io(r) == Flow::Stop {
            return None;
        }
        Some(f)
    }

    /// api-0.62 (`RunCtx::run_applet`): a nested applet takes this output over for the rest
    /// of the stage. Its rows are rendered with its own formatter, and an in-process
    /// consumer that reads rows gets them as that text: it was planned for the outer
    /// applet's text, not the nested applet's fields.
    pub(crate) fn nest(&mut self, schema: Arc<Schema>, fmt: Option<Box<dyn TextFormatter>>) {
        self.schema = schema;
        self.set_formatter(fmt);
        if self.mode == LineMode::Rows {
            self.mode = LineMode::Bytes;
        }
    }

    fn sigpipe(&self) -> bool {
        matches!(&self.sink, Sink::Writer(w) if w.sigpipe)
    }

    /// Records the outcome of a write; any failure stops the stage.
    fn io(&mut self, r: io::Result<()>) -> Flow {
        match r {
            Ok(()) => Flow::Continue,
            Err(e) => {
                self.closed = true;
                if e.kind() != io::ErrorKind::BrokenPipe || self.sigpipe() {
                    self.error = Some(e);
                }
                Flow::Stop
            }
        }
    }

    fn sent(&mut self, r: Result<(), SendError>) -> Flow {
        match r {
            Ok(()) => Flow::Continue,
            Err(SendError::Closed) => {
                self.closed = true;
                Flow::Stop
            }
            Err(SendError::Io(e)) => self.io(Err(e)),
        }
    }

    /// Byte passthrough fast path.
    pub fn bytes(&mut self, b: &[u8]) -> Flow {
        if self.closed {
            return Flow::Stop;
        }
        match &mut self.sink {
            Sink::Null => Flow::Continue,
            Sink::Writer(w) => {
                let r =
                    w.w.write_all(b)
                        .and_then(|()| if w.eager { w.w.flush() } else { Ok(()) });
                self.io(r)
            }
            Sink::Port(p) => {
                let mut r = p.flush_rows();
                if r.is_ok() {
                    if p.buf.is_empty() && b.len() >= CHUNK {
                        r = p.send(Frame::Bytes(bytes::Bytes::copy_from_slice(b)));
                    } else {
                        p.buf.extend_from_slice(b);
                        if p.buf.len() >= CHUNK {
                            r = p.flush_bytes();
                        }
                    }
                }
                self.sent(r)
            }
        }
    }

    /// A text line; `\n` is added.
    pub fn line(&mut self, l: &[u8]) -> Flow {
        self.line_with(l, b'\n')
    }

    /// A text line with an explicit terminator (`b'\n'`, or `0` for `-z`).
    pub fn line_with(&mut self, l: &[u8], term: u8) -> Flow {
        if self.closed {
            return Flow::Stop;
        }
        self.lineno += 1;
        if self.mode == LineMode::Rows
            && let Sink::Port(p) = &mut self.sink
        {
            let text = Schema::text();
            let r = p.flush_bytes().and_then(|()| {
                if p.rows_schema
                    .as_ref()
                    .is_some_and(|s| !Arc::ptr_eq(s, &text))
                {
                    p.flush_rows()?;
                }
                p.rows_schema = Some(text);
                p.rows
                    .push(vec![Value::from_bytes(l), Value::U64(self.lineno)]);
                if p.rows.len() >= BATCH_ROWS {
                    p.flush_rows()?;
                }
                Ok(())
            });
            return self.sent(r);
        }
        if let Sink::Writer(w) = &mut self.sink {
            let eager = w.eager;
            let r =
                w.w.write_all(l)
                    .and_then(|()| w.w.write_all(&[term]))
                    .and_then(|()| if eager { w.w.flush() } else { Ok(()) });
            return self.io(r);
        }
        match self.bytes(l) {
            Flow::Continue => self.bytes(&[term]),
            Flow::Stop => Flow::Stop,
        }
    }

    /// A row of the stage's schema: `.set(F, v)…emit()`.
    pub fn row(&mut self) -> RowBuilder<'_> {
        let n = self.schema.fields.len();
        // `resize_with`, not `vec![Value::Absent; n]`: that clones a `Value` per slot,
        // 12 % of `find --select path,size`'s user time on 200 000 files (api-0.75)
        let mut vals = Vec::with_capacity(n);
        vals.resize_with(n, || Value::Absent);
        RowBuilder { vals, out: self }
    }

    /// Emits a whole row of this output's schema as it is: one value per field, in
    /// schema order, `Value::Absent` where a field is not present and something else
    /// where it is (api-0.75). For a stage that already holds its rows in that shape (the
    /// query stage), it saves building each row again with [`Output::row`]. A row of
    /// another width is a bug (checked in debug builds).
    #[doc(hidden)]
    pub fn emit_values(&mut self, values: Vec<Value>) -> Flow {
        debug_assert_eq!(values.len(), self.schema.fields.len());
        self.emit_row(values)
    }

    /// A side row: a row of another schema that carries structure the stage's text
    /// formatter needs, not data (`ls`'s directory groups: a group starts, even an empty
    /// one). It travels in order with the data rows; the formatter sees it like any row
    /// and tells it by `RowRef::schema()`. `--sql`/`--select` never filter, count or
    /// project side rows: they pass through when the result keeps this stage's schema (its
    /// formatter renders the result) and are dropped otherwise.
    pub fn side_row(&mut self, schema: &Arc<Schema>, values: Vec<Value>) -> Flow {
        self.emit_row_as(schema.clone(), values)
    }

    fn emit_row(&mut self, row: Vec<Value>) -> Flow {
        let schema = self.schema.clone();
        self.emit_row_as(schema, row)
    }

    fn emit_row_as(&mut self, schema: Arc<Schema>, row: Vec<Value>) -> Flow {
        if self.closed {
            return Flow::Stop;
        }
        match &mut self.sink {
            Sink::Null => Flow::Continue,
            Sink::Writer(w) => {
                let r = (|| {
                    if let Some(f) = &mut w.fmt {
                        let mut tw = TextWriter::new(&mut w.w);
                        if !w.header_done {
                            w.header_done = true;
                            f.header(&mut tw)?;
                        }
                        f.row(&RowRef::new(&schema, &row), &mut tw)?;
                    } else {
                        let mut buf = Vec::new();
                        render_row(&schema, &row, &mut buf);
                        w.w.write_all(&buf)?;
                    }
                    if w.eager { w.w.flush() } else { Ok(()) }
                })();
                self.io(r)
            }
            // The consumer reads text: render here with this applet's formatter, as at an
            // OS-stream boundary, so `gvnix seq -s, 1 3 | cat` is GNU's text, not tab-separated
            // fields.
            Sink::Port(p) if self.mode == LineMode::Bytes => {
                let r = (|| {
                    p.flush_rows()?;
                    let mut buf = std::mem::take(&mut p.buf);
                    if let Some(f) = &mut p.fmt {
                        let mut tw = TextWriter::new(&mut buf);
                        if !p.header_done {
                            p.header_done = true;
                            f.header(&mut tw).map_err(SendError::Io)?;
                        }
                        f.row(&RowRef::new(&schema, &row), &mut tw)
                            .map_err(SendError::Io)?;
                    } else {
                        render_row(&schema, &row, &mut buf);
                    }
                    p.buf = buf;
                    if p.buf.len() >= CHUNK {
                        p.flush_bytes()?;
                    }
                    Ok(())
                })();
                self.sent(r)
            }
            Sink::Port(p) => {
                let r = p.flush_bytes().and_then(|()| {
                    if p.rows_schema
                        .as_ref()
                        .is_some_and(|s| !Arc::ptr_eq(s, &schema))
                    {
                        p.flush_rows()?;
                    }
                    p.rows_schema = Some(schema);
                    p.rows.push(row);
                    if p.rows.len() >= BATCH_ROWS {
                        p.flush_rows()?;
                    }
                    Ok(())
                });
                self.sent(r)
            }
        }
    }

    /// Metadata of the file this output writes to, when it is an OS file or stream
    /// (`cat`: "input file is output file").
    pub fn target_meta(&self) -> Option<&FileMeta> {
        match &self.sink {
            Sink::Writer(w) => w.meta.as_ref(),
            _ => None,
        }
    }

    /// `(offset, appending)` of the output file after flushing, when the output is a file
    /// the platform can report on (`cat`: "input file is output file").
    pub fn target_position(&mut self) -> Option<(u64, bool)> {
        if self.flush() == Flow::Stop {
            return None;
        }
        match &mut self.sink {
            Sink::Writer(w) => w.probe.as_mut().and_then(|p| p()),
            _ => None,
        }
    }

    /// Whether this output's rows end up as text rendered by **this applet's own**
    /// `TextFormatter`: a terminal, a file, a non-gvnix program, or a native stage that reads
    /// text. Only then may an applet write the formatter's bytes directly with `bytes()` as a
    /// fast path, and only bytes identical to what its formatter would produce for the rows
    /// it skips (04 §9.1). Decide once, before the first write. `false` when the consumer
    /// reads rows.
    ///
    /// Test hook: `GVNIX_TEST_FORCE_ROWS=1` makes this `false` everywhere, so G4/G7 can run
    /// every case through the row path as well and require identical bytes.
    pub fn renders_text(&self) -> bool {
        if force_rows() {
            return false;
        }
        match &self.sink {
            Sink::Writer(_) | Sink::Null => true,
            Sink::Port(_) => self.mode == LineMode::Bytes,
        }
    }

    /// The schema this output's rows use, with the presence mask `describe()` settled on
    /// after pushdown. An applet with `projection_pushdown` computes exactly the present
    /// fields (`schema().is_present(F)`), which may be fewer than its arguments alone
    /// would make present.
    pub fn schema(&self) -> &Arc<Schema> {
        &self.schema
    }

    /// Whether downstream closed (further writes return `Flow::Stop`).
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Checks, without writing and without blocking, whether the reader went away: a
    /// downstream gvnix stage that stopped reading, or a closed pipe or hung-up terminal on
    /// the process's stdout (GNU `iopoll`). `tail -f` calls it while it waits for data, so
    /// `tail -f log | head -1` ends after the first line even if the log stays quiet. Once
    /// it answers `true` the output is closed (`is_closed()`, writes return `Flow::Stop`);
    /// a gone gvnix reader is never an error (04 §4); on the process's own stdout the stage
    /// ends with 141, as a failed write there would. Files never report a gone reader.
    pub fn reader_gone(&mut self) -> bool {
        if self.closed {
            return true;
        }
        let gone = match &self.sink {
            Sink::Null => false,
            Sink::Writer(w) => {
                w.sigpipe && gvnix_sys::sys().stream_reader_gone(gvnix_sys::Stream::Stdout)
            }
            Sink::Port(p) => p.port.reader_gone(),
        };
        if gone {
            self.closed = true;
            // the process's stdout: the same end as a failed write there, 141 (GNU's
            // `die_pipe` after iopoll)
            if matches!(&self.sink, Sink::Writer(_)) {
                self.error = Some(io::Error::from(io::ErrorKind::BrokenPipe));
            }
        }
        gone
    }

    /// Takes the write error this output stopped on, so the core reports nothing for it.
    ///
    /// When a write fails, the output closes (`Flow::Stop`) and keeps the error; after
    /// `run()` returns, the core reports it as `<applet>: write error: <strerror>` (status 1),
    /// or as status 141 for `EPIPE` on an OS pipe (GNU's SIGPIPE death). An applet whose
    /// flags decide what a failed write means (`tee -p`, `--output-error`) takes the error
    /// here, right after the `Flow::Stop`, and answers it itself. `None` means either no
    /// failure, or a downstream gvnix stage stopped reading (`is_closed()` is then true),
    /// which is never an error (04 §4).
    pub fn take_error(&mut self) -> Option<io::Error> {
        self.error.take()
    }

    /// Marks a restart of this output's byte stream (api-0.38): `tail -F` calls it when it
    /// reopens a rotated file or finds its file truncated, before writing the new bytes. A
    /// downstream record decoder (`--in msgpack`) then drops a record split across the
    /// restart, with an error record, and re-syncs; text readers see nothing. Buffered
    /// bytes are flushed first. On an OS stream or file it only flushes.
    pub fn boundary(&mut self) -> Flow {
        if self.closed {
            return Flow::Stop;
        }
        match &mut self.sink {
            Sink::Port(p) => {
                let r = p.flush().and_then(|()| p.send(Frame::Boundary));
                self.sent(r)
            }
            _ => self.flush(),
        }
    }

    /// Flushes buffered output (e.g. before a long pause such as `tail -f`).
    pub fn flush(&mut self) -> Flow {
        if self.closed {
            return Flow::Stop;
        }
        match &mut self.sink {
            Sink::Null => Flow::Continue,
            Sink::Writer(w) => {
                let r = w.w.flush();
                self.io(r)
            }
            Sink::Port(p) => {
                let r = p.flush();
                self.sent(r)
            }
        }
    }

    /// Something a person should know about this output, which is right but not what they may expect.
    /// The core writes `<prog>: note: TEXT` to stderr after the output, when that is a terminal or
    /// `GVNIX_NOTES` is `on`, and the applet succeeds (api-0.162).
    pub fn note(&mut self, text: impl Into<String>) {
        self.notes.push(text.into());
    }

    pub(crate) fn abandon(&mut self) {
        self.abandoned = true;
    }

    pub(crate) fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// `not known on windows: tty, state`: the fields that the table just written has a column
    /// for and this system does not have. `None` when there are none, or no table was written.
    pub(crate) fn unknown_here(&self) -> Option<String> {
        let Sink::Writer(w) = &self.sink else {
            return None;
        };
        let f = w.fmt.as_ref().filter(|_| w.header_done)?;
        unknown_on(PlatformSet::current(), &self.schema, &f.shown_fields())
    }

    /// Ends the stream: footer, flush, `Eos(status)`. Returns a write error to report.
    pub(crate) fn finish(&mut self, status: Status) -> Option<io::Error> {
        if !self.closed {
            match &mut self.sink {
                Sink::Null => {}
                Sink::Writer(w) => {
                    let r = (|| {
                        if let Some(f) = &mut w.fmt {
                            if !w.header_done && f.header_without_rows() {
                                w.header_done = true;
                                f.header(&mut TextWriter::new(&mut w.w))?;
                            }
                            if w.header_done {
                                f.footer(&mut TextWriter::new(&mut w.w))?;
                            }
                        }
                        w.w.flush()
                    })();
                    if let Err(e) = r
                        && (e.kind() != io::ErrorKind::BrokenPipe || w.sigpipe)
                    {
                        self.error = Some(e);
                    }
                    if let Some(c) = w.commit.take() {
                        let mut c = c.lock().unwrap_or_else(|e| e.into_inner());
                        if self.error.is_none() && !self.abandoned && status.as_u8() < 128 {
                            if let Err(e) = c.commit() {
                                c.abort();
                                self.error = Some(e);
                            }
                        } else {
                            c.abort();
                            if self.abandoned && status.as_u8() == 0 {
                                // a later stage of the pipeline does not know of it
                                self.error = Some(io::Error::other(
                                    "not written, because the input was not complete",
                                ));
                            }
                        }
                    }
                }
                Sink::Port(p) => {
                    let mut footer = Ok(());
                    // the header without rows only where the consumer reads text: a port
                    // carrying rows (to `--sql`, a route) must get no bytes
                    let text = self.mode == LineMode::Bytes;
                    if let Some(f) = &mut p.fmt
                        && (p.header_done || (text && f.header_without_rows()))
                    {
                        let mut buf = std::mem::take(&mut p.buf);
                        if !p.header_done {
                            p.header_done = true;
                            footer = f.header(&mut TextWriter::new(&mut buf));
                        }
                        if footer.is_ok() {
                            footer = f.footer(&mut TextWriter::new(&mut buf));
                        }
                        p.buf = buf;
                    }
                    // A reader that is gone is not an error here (a pipe's SIGPIPE); a
                    // network port that fails on the last batch is (an MQTT publish).
                    match footer.map_err(SendError::Io).and_then(|()| {
                        p.flush()?;
                        p.send(Frame::Eos(status))
                    }) {
                        Ok(()) | Err(SendError::Closed) => {}
                        Err(SendError::Io(e)) => self.error = Some(e),
                    }
                    p.port.close(status);
                }
            }
            self.closed = true;
        } else if let Sink::Port(p) = &mut self.sink {
            p.port.close(status);
        }
        self.error.take()
    }
}

/// `GVNIX_TEST_FORCE_ROWS`, read once per process.
fn force_rows() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var_os("GVNIX_TEST_FORCE_ROWS").is_some_and(|v| v == "1"))
}

/// Builds one row: set every field in `schema.present`, then `emit()`.
pub struct RowBuilder<'a> {
    out: &'a mut Output,
    vals: Vec<Value>,
}

impl std::fmt::Debug for RowBuilder<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RowBuilder")
    }
}

impl RowBuilder<'_> {
    /// Sets field `id`. Setting a field that is not present is a bug (checked in debug
    /// builds); a value that genuinely doesn't exist for this row is `Value::Null`.
    pub fn set(mut self, id: FieldId, v: impl Into<Value>) -> Self {
        let i = id as usize;
        if i < self.vals.len() && self.out.schema.is_present(id) {
            self.vals[i] = v.into();
        } else {
            debug_assert!(
                false,
                "field {id} of {} is not present (or out of range)",
                self.out.schema.id
            );
        }
        self
    }

    pub fn emit(self) -> Flow {
        debug_assert!(
            self.vals
                .iter()
                .zip(&self.out.schema.present)
                .all(|(v, p)| !*p || !v.is_absent()),
            "every present field of {} must be set (use Value::Null for no value)",
            self.out.schema.id
        );
        self.out.emit_row(self.vals)
    }
}

fn unknown_on(here: PlatformSet, schema: &Schema, shown: &[&str]) -> Option<String> {
    let mut names: Vec<&str> = Vec::new();
    for n in shown {
        let f = schema.fields.iter().find(|f| &*f.path == *n);
        if f.is_some_and(|f| !f.platforms.contains(here)) && !names.contains(n) {
            names.push(n);
        }
    }
    let system = here.names().join(", ");
    (!names.is_empty()).then(|| format!("not known on {system}: {}", names.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_ports::{InPort, InProc};
    use std::sync::Mutex;

    #[derive(Clone, Default)]
    struct Mem(Arc<Mutex<Vec<u8>>>);
    impl Write for Mem {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct Failing(io::ErrorKind);
    impl Write for Failing {
        fn write(&mut self, _b: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(self.0))
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::from(self.0))
        }
    }

    fn writer_out(m: &Mem) -> Output {
        Output::new(
            Sink::writer(Box::new(m.clone()), false, None, None, false),
            LineMode::Bytes,
            Schema::text(),
        )
    }

    #[test]
    fn the_note_names_only_shown_fields_that_the_system_lacks() {
        let s = crate::procs::PROCESS::schema();
        let shown = ["pid", "tty", "wchan", "tty", "no-such-field"];
        let on = |p| unknown_on(p, &s, &shown);
        assert_eq!(on(PlatformSet::LINUX), None);
        assert_eq!(on(PlatformSet::MACOS).unwrap(), "not known on macos: wchan");
        assert_eq!(
            on(PlatformSet::WINDOWS).unwrap(),
            "not known on windows: tty, wchan"
        );
        assert_eq!(unknown_on(PlatformSet::WINDOWS, &s, &["pid"]), None);
    }

    #[test]
    fn only_an_eager_os_stream_is_a_terminal() {
        let m = Mem::default();
        let out = |eager, sigpipe| {
            Output::new(
                Sink::writer(Box::new(m.clone()), eager, None, None, sigpipe),
                LineMode::Bytes,
                Schema::text(),
            )
        };
        assert!(out(true, true).is_terminal());
        assert!(!out(false, true).is_terminal(), "a file or a pipe");
        assert!(!out(true, false).is_terminal(), "an eager port");
    }

    #[test]
    fn take_error_hands_a_write_error_to_the_applet() {
        struct Full;
        impl io::Write for Full {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::from_raw_os_error(28))
            }
            fn flush(&mut self) -> io::Result<()> {
                Err(io::Error::from_raw_os_error(28))
            }
        }
        let mut o = Output::new(
            Sink::writer(Box::new(Full), true, None, None, false),
            LineMode::Bytes,
            Schema::text(),
        );
        assert_eq!(o.bytes(b"x"), Flow::Stop);
        assert!(o.is_closed());
        assert_eq!(o.take_error().and_then(|e| e.raw_os_error()), Some(28));
        assert!(o.take_error().is_none());
        assert!(
            o.finish(Status::OK).is_none(),
            "taken: the core reports nothing"
        );
    }

    #[test]
    fn writer_bytes_and_lines() {
        let m = Mem::default();
        let mut o = writer_out(&m);
        assert_eq!(o.bytes(b"ab"), Flow::Continue);
        assert_eq!(o.line(b"c"), Flow::Continue);
        assert_eq!(o.line_with(b"d", 0), Flow::Continue);
        assert!(o.finish(Status::OK).is_none());
        assert_eq!(*m.0.lock().unwrap(), b"abc\nd\0");
    }

    #[test]
    fn rows_without_formatter_render_as_text() {
        let m = Mem::default();
        let mut o = writer_out(&m);
        let f = o.row().set(0, "x").set(1, 1u64).emit();
        assert_eq!(f, Flow::Continue);
        o.finish(Status::OK);
        assert_eq!(*m.0.lock().unwrap(), b"x\n");
    }

    struct Fmt;
    impl TextFormatter for Fmt {
        fn header(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
            w.write_all(b"H\n")
        }
        fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
            writeln!(w, "{:?}", r.get(1))
        }
        fn footer(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
            w.write_all(b"F\n")
        }
    }

    #[test]
    fn formatter_gets_header_rows_footer() {
        let m = Mem::default();
        let mut o = writer_out(&m);
        o.set_formatter(Some(Box::new(Fmt)));
        o.row().set(0, "a").set(1, 7u64).emit();
        o.finish(Status::OK);
        assert_eq!(*m.0.lock().unwrap(), b"H\nU64(7)\nF\n");
    }

    /// api-0.84: a formatter can ask for its header when no row comes (procps `ps`).
    #[test]
    fn a_header_without_rows_only_when_asked() {
        struct Empty(bool);
        impl TextFormatter for Empty {
            fn header(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
                w.write_all(b"H\n")
            }
            fn row(&mut self, _: &RowRef<'_>, _: &mut TextWriter<'_>) -> io::Result<()> {
                Ok(())
            }
            fn footer(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
                w.write_all(b"F\n")
            }
            fn header_without_rows(&self) -> bool {
                self.0
            }
        }
        for (ask, want) in [(true, &b"H\nF\n"[..]), (false, &b""[..])] {
            let m = Mem::default();
            let mut o = writer_out(&m);
            o.set_formatter(Some(Box::new(Empty(ask))));
            o.finish(Status::OK);
            assert_eq!(*m.0.lock().unwrap(), want, "{ask}");
        }
        // with a row, the header comes once, as always
        let m = Mem::default();
        let mut o = writer_out(&m);
        o.set_formatter(Some(Box::new(Empty(true))));
        o.row().set(0, "a").set(1, 7u64).emit();
        o.finish(Status::OK);
        assert_eq!(*m.0.lock().unwrap(), b"H\nF\n");
    }

    #[test]
    fn broken_pipe_stops_quietly_other_errors_are_reported() {
        let mut o = Output::new(
            Sink::writer(
                Box::new(Failing(io::ErrorKind::BrokenPipe)),
                true,
                None,
                None,
                false,
            ),
            LineMode::Bytes,
            Schema::text(),
        );
        assert_eq!(o.bytes(b"x"), Flow::Stop);
        assert_eq!(o.bytes(b"y"), Flow::Stop);
        assert!(o.finish(Status::OK).is_none());

        let mut o = Output::new(
            Sink::writer(
                Box::new(Failing(io::ErrorKind::StorageFull)),
                true,
                None,
                None,
                false,
            ),
            LineMode::Bytes,
            Schema::text(),
        );
        assert_eq!(o.bytes(b"x"), Flow::Stop);
        assert_eq!(
            o.finish(Status::OK).map(|e| e.kind()),
            Some(io::ErrorKind::StorageFull)
        );
    }

    fn drain(rx: &mut impl InPort) -> Vec<Frame> {
        let mut v = Vec::new();
        while let Some(m) = rx.recv().unwrap() {
            v.push(m.body);
        }
        v
    }

    /// api-0.38: a dropped in-process reader is seen without writing, and is no error.
    #[test]
    fn reader_gone_sees_a_dropped_port_reader() {
        let (tx, rx) = InProc::pair(4);
        let mut o = Output::new(
            Sink::port(Box::new(tx), "out"),
            LineMode::Bytes,
            Schema::text(),
        );
        assert!(!o.reader_gone());
        drop(rx);
        assert!(o.reader_gone());
        assert!(o.is_closed());
        assert_eq!(o.bytes(b"x"), Flow::Stop);
        assert!(
            o.take_error().is_none(),
            "a gone gvnix reader is not an error"
        );
        let mut m = Output::new(
            Sink::writer(Box::new(Mem::default()), false, None, None, false),
            LineMode::Bytes,
            Schema::text(),
        );
        assert!(!m.reader_gone(), "a file or buffer never loses its reader");
    }

    #[test]
    fn port_batches_bytes_and_sends_eos() {
        let (tx, mut rx) = InProc::pair(64);
        let mut o = Output::new(
            Sink::port(Box::new(tx), "out"),
            LineMode::Bytes,
            Schema::text(),
        );
        for _ in 0..3 {
            o.bytes(b"abc");
        }
        o.finish(Status::code(3));
        let frames = drain(&mut rx);
        assert_eq!(
            frames,
            vec![
                Frame::Bytes(bytes::Bytes::from_static(b"abcabcabc")),
                Frame::Eos(Status::code(3))
            ]
        );
    }

    struct Csv;
    impl TextFormatter for Csv {
        fn header(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
            w.write_all(b"[")
        }
        fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
            let mut b = Vec::new();
            crate::render_value(r.get(0), &mut b);
            b.push(b',');
            w.write_all(&b)
        }
        fn footer(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
            w.write_all(b"]\n")
        }
    }

    fn bytes_of(frames: &[Frame]) -> Vec<u8> {
        let mut v = Vec::new();
        for f in frames {
            match f {
                Frame::Bytes(b) => v.extend_from_slice(b),
                Frame::Batch(_) => panic!("a text consumer must not receive rows"),
                _ => {}
            }
        }
        v
    }

    #[test]
    fn rows_to_a_text_consumer_render_with_the_producers_formatter() {
        let (tx, mut rx) = InProc::pair(64);
        let mut o = Output::new(
            Sink::port(Box::new(tx), "out"),
            LineMode::Bytes,
            Schema::text(),
        );
        o.set_formatter(Some(Box::new(Csv)));
        for i in 1..=3u64 {
            o.row().set(0, i.to_string()).set(1, i).emit();
        }
        o.finish(Status::OK);
        let frames = drain(&mut rx);
        assert_eq!(bytes_of(&frames), b"[1,2,3,]\n");
        assert_eq!(frames.last(), Some(&Frame::Eos(Status::OK)));
    }

    #[test]
    fn rows_to_a_text_consumer_without_a_formatter_use_the_default_rendering() {
        let (tx, mut rx) = InProc::pair(64);
        let mut o = Output::new(
            Sink::port(Box::new(tx), "out"),
            LineMode::Bytes,
            Schema::text(),
        );
        o.line(b"a");
        o.row().set(0, "b").set(1, 7u64).emit();
        o.finish(Status::OK);
        let mut want = b"a\n".to_vec();
        render_row(
            &Schema::text(),
            &[Value::from("b"), Value::U64(7)],
            &mut want,
        );
        assert_eq!(bytes_of(&drain(&mut rx)), want);
    }

    #[test]
    fn rows_to_a_rows_consumer_stay_rows_even_with_a_formatter() {
        let (tx, mut rx) = InProc::pair(64);
        let mut o = Output::new(
            Sink::port(Box::new(tx), "out"),
            LineMode::Rows,
            Schema::text(),
        );
        o.set_formatter(Some(Box::new(Csv)));
        o.row().set(0, "x").set(1, 1u64).emit();
        o.finish(Status::OK);
        let frames = drain(&mut rx);
        assert!(frames.iter().any(|f| matches!(f, Frame::Batch(_))));
        assert!(!frames.iter().any(|f| matches!(f, Frame::Bytes(_))));
    }

    #[test]
    fn renders_text_is_true_only_where_the_formatter_would_render() {
        let w = Output::new(
            Sink::writer(Box::new(Mem::default()), false, None, None, false),
            LineMode::Bytes,
            Schema::text(),
        );
        assert!(w.renders_text());
        let (tx, _rx) = InProc::pair(4);
        let text_port = Output::new(
            Sink::port(Box::new(tx), "out"),
            LineMode::Bytes,
            Schema::text(),
        );
        assert!(text_port.renders_text());
        let (tx, _rx) = InProc::pair(4);
        let rows_port = Output::new(
            Sink::port(Box::new(tx), "out"),
            LineMode::Rows,
            Schema::text(),
        );
        assert!(!rows_port.renders_text());
    }

    #[test]
    fn port_rows_mode_batches_text_rows() {
        let (tx, mut rx) = InProc::pair(64);
        let mut o = Output::new(
            Sink::port(Box::new(tx), "out"),
            LineMode::Rows,
            Schema::text(),
        );
        for i in 0..(BATCH_ROWS + 1) {
            o.line(i.to_string().as_bytes());
        }
        o.finish(Status::OK);
        let frames = drain(&mut rx);
        assert!(matches!(frames[0], Frame::SchemaAnnounce(_)));
        let sizes: Vec<usize> = frames
            .iter()
            .filter_map(|f| match f {
                Frame::Batch(b) => Some(b.len()),
                _ => None,
            })
            .collect();
        assert_eq!(sizes, vec![BATCH_ROWS, 1]);
        let Frame::Batch(b) = &frames[1] else {
            panic!()
        };
        assert_eq!(b.rows[1], vec![Value::from("1"), Value::U64(2)]);
        assert_eq!(frames.last(), Some(&Frame::Eos(Status::OK)));
    }

    #[test]
    fn closed_reader_stops_the_writer() {
        let (tx, rx) = InProc::pair(1);
        drop(rx);
        let mut o = Output::new(
            Sink::port(Box::new(tx), "out"),
            LineMode::Bytes,
            Schema::text(),
        );
        assert_eq!(o.bytes(&vec![0u8; CHUNK]), Flow::Stop);
        assert!(o.is_closed());
        assert!(o.finish(Status::OK).is_none());
    }

    /// Records what happened to a committing writer (api-0.125).
    #[derive(Clone, Default)]
    struct Txn(
        std::sync::Arc<std::sync::Mutex<(Vec<u8>, Vec<&'static str>)>>,
        bool,
        bool,
    );
    impl Write for Txn {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            if self.2 {
                return Err(io::Error::other("store down"));
            }
            self.0.lock().unwrap().0.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Committing for Txn {
        fn commit(&mut self) -> io::Result<()> {
            self.0.lock().unwrap().1.push("commit");
            if self.1 {
                return Err(io::Error::other("complete refused"));
            }
            Ok(())
        }
        fn abort(&mut self) {
            self.0.lock().unwrap().1.push("abort");
        }
    }
    impl Drop for Txn {
        fn drop(&mut self) {
            // the writer's last handle (the test keeps the other) dropped undecided
            let mut g = self.0.lock().unwrap();
            if std::sync::Arc::strong_count(&self.0) == 2 && g.1.is_empty() {
                g.1.push("dropped");
            }
        }
    }

    fn txn_out(t: &Txn) -> Output {
        Output::new(
            Sink::committing(Box::new(t.clone())),
            LineMode::Bytes,
            Schema::text(),
        )
    }

    fn events(t: &Txn) -> Vec<&'static str> {
        t.0.lock().unwrap().1.clone()
    }

    #[test]
    fn a_committing_writer_commits_at_a_good_end_and_aborts_otherwise() {
        for (status, want) in [
            (Status::OK, "commit"),
            (Status::code(1), "commit"),
            (Status::cancelled(), "abort"),
            (Status::code(137), "abort"),
        ] {
            let t = Txn::default();
            let mut o = txn_out(&t);
            assert_eq!(o.line(b"row"), Flow::Continue);
            assert!(t.0.lock().unwrap().0.is_empty(), "buffered until the end");
            assert!(o.finish(status).is_none());
            assert_eq!(events(&t), vec![want], "{status:?}");
            if want == "commit" {
                assert_eq!(t.0.lock().unwrap().0, b"row\n");
            }
            drop(o);
            assert_eq!(events(&t), vec![want], "finish decided once");
        }
    }

    #[test]
    fn a_failed_commit_is_the_stage_s_error_and_aborts() {
        let t = Txn(Default::default(), true, false);
        let mut o = txn_out(&t);
        o.line(b"row");
        let e = o.finish(Status::OK).expect("an error");
        assert_eq!(e.to_string(), "complete refused");
        assert_eq!(events(&t), vec!["commit", "abort"]);
    }

    #[test]
    fn a_write_error_aborts() {
        let t = Txn(Default::default(), false, true);
        let mut o = txn_out(&t);
        o.bytes(&vec![b'x'; CHUNK * 2]);
        let _ = o.finish(Status::OK);
        drop(o);
        let ev = events(&t);
        assert!(!ev.contains(&"commit"), "{ev:?}");
        assert!(ev.contains(&"abort") || ev.contains(&"dropped"), "{ev:?}");
    }
}
