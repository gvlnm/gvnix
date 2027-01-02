//! `StageIo` (04 §4): the ports of one stage, plus operands and the multi-input helpers.

use crate::fs::AuthFs;
use crate::input::{Input, Src};
use crate::output::{LineMode, Output, Sink};
use crate::quote::{error_text, quote_path};
use crate::{Flow, RunCtx};
use gvnix_core::{ErrRecord, PlatformSet, Schema, Status};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The ports of one stage. Built by the runner (or the test harness), never by applets.
pub struct StageIo {
    applet: &'static str,
    /// The systems the applet declares; every one until the runner says.
    platforms: PlatformSet,
    early: Option<gvnix_plan::EarlyFilter>,
    inputs: Vec<Input>,
    input_names: Vec<String>,
    out: Output,
    err: Output,
    /// Routed ports (`--out_<Port>`, core only): written by the query stage.
    ports: Vec<Output>,
    /// `--err_<Port>` rules (core only): takes an error record, `true` when routed.
    err_router: Option<ErrRouter>,
    /// [`StageIo::abandon_output`]
    broken: Arc<AtomicBool>,
    status: Status,
    empty: Input,
}

/// `ErrRecord::new(…).io(&e)`: the symbolic errno (`ENOENT`, `EACCES`, …) and the numeric code
/// of an I/O error, so `--err_Perm="errno = 'EACCES'"` can route the record (02 §6, api-0.32).
pub trait ErrRecordExt {
    fn io(self, e: &io::Error) -> ErrRecord;
}

impl ErrRecordExt for ErrRecord {
    fn io(mut self, e: &io::Error) -> ErrRecord {
        self.errno = gvnix_sys::errno_name(e).map(str::to_string);
        self.code = e.raw_os_error().map(i64::from);
        self
    }
}

/// Takes an error record and returns whether a `--err_<Port>` rule took it (core only).
pub type ErrRouter = Box<dyn FnMut(&ErrRecord) -> bool + Send>;

impl std::fmt::Debug for StageIo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StageIo")
            .field("applet", &self.applet)
            .field("inputs", &self.input_names)
            .finish()
    }
}

/// What feeds one input port.
pub enum InputSource {
    Reader(Box<dyn io::Read + Send>, Option<gvnix_sys::FileMeta>),
    /// An OS file or stream the stage shares with later processes (stdin, `< f`): when
    /// the stage ends, the bytes it read but did not use are given back by seeking, if the
    /// file can seek, so the next reader of the descriptor starts there (GNU `head`).
    File(std::fs::File, Option<gvnix_sys::FileMeta>),
    Port(Box<dyn gvnix_ports::InPort>),
    Empty,
}

/// Where an output port goes. Built once per stage, so the size of the `Writer` variant
/// (it carries the target's `FileMeta`) does not matter.
#[allow(clippy::large_enum_variant)]
pub enum OutputTarget {
    /// An OS stream or file: the text boundary. `eager` flushes every write (terminals).
    Writer {
        w: Box<dyn io::Write + Send>,
        eager: bool,
        meta: Option<gvnix_sys::FileMeta>,
        /// Reports `(offset, appending)` of the file behind `w`.
        probe: Option<crate::output::PositionProbe>,
        /// The process's own stdout: EPIPE fails the stage with 141, as SIGPIPE would.
        sigpipe: bool,
    },
    /// An in-process edge. `rows`: the consumer reads rows, so `line()` sends text rows.
    Port {
        port: Box<dyn gvnix_ports::OutPort>,
        rows: bool,
    },
    Null,
    /// A writer whose bytes become visible only when committed (an S3 object, api-0.125):
    /// at the end of the stream it is committed if nothing failed and the stage was not
    /// cancelled or killed (status below 128); otherwise it is aborted.
    Committing(Box<dyn crate::output::Committing>),
}

impl OutputTarget {
    fn into_output(self, name: &str) -> Output {
        let (sink, mode) = match self {
            OutputTarget::Writer {
                w,
                eager,
                meta,
                probe,
                sigpipe,
            } => (
                Sink::writer(w, eager, meta, probe, sigpipe),
                LineMode::Bytes,
            ),
            OutputTarget::Port { port, rows } => (
                Sink::port(port, name),
                if rows {
                    LineMode::Rows
                } else {
                    LineMode::Bytes
                },
            ),
            OutputTarget::Null => (Sink::Null, LineMode::Bytes),
            OutputTarget::Committing(c) => (Sink::committing(c), LineMode::Bytes),
        };
        Output::new(sink, mode, Schema::text())
    }
}

impl StageIo {
    /// The general constructor: named inputs (the first is stdin and is shareable), the
    /// data output, and the error output.
    #[doc(hidden)]
    pub fn wire(
        applet: &'static str,
        inputs: Vec<(String, InputSource)>,
        out: OutputTarget,
        err: OutputTarget,
    ) -> StageIo {
        let mut names = Vec::new();
        let mut ins = Vec::new();
        for (i, (name, src)) in inputs.into_iter().enumerate() {
            names.push(name);
            let (src, meta) = match src {
                InputSource::Reader(r, m) => (Src::Reader(r), m),
                InputSource::File(f, m) => (Src::File(f), m),
                InputSource::Port(p) => (Src::Port(p), None),
                InputSource::Empty => (Src::Empty, None),
            };
            ins.push(if i == 0 {
                Input::shared(src, meta)
            } else {
                Input::from_src(src, meta)
            });
        }
        if ins.is_empty() {
            names.push("in".into());
            ins.push(Input::shared(Src::Empty, None));
        }
        StageIo {
            applet,
            platforms: PlatformSet::ALL,
            early: None,
            inputs: ins,
            input_names: names,
            out: out.into_output("out"),
            err: err.into_output("err"),
            ports: Vec::new(),
            err_router: None,
            broken: Arc::default(),
            status: Status::OK,
            empty: Input::empty(),
        }
    }

    /// stdin → applet → stdout/stderr, as byte streams (the M0 constructor).
    #[doc(hidden)]
    pub fn new(
        input: Box<dyn io::Read + Send>,
        out: Box<dyn io::Write + Send>,
        err: Box<dyn io::Write + Send>,
    ) -> StageIo {
        StageIo::wire(
            "",
            vec![("in".into(), InputSource::Reader(input, None))],
            OutputTarget::Writer {
                w: out,
                eager: false,
                meta: None,
                probe: None,
                sigpipe: false,
            },
            OutputTarget::Writer {
                w: err,
                eager: true,
                meta: None,
                probe: None,
                sigpipe: false,
            },
        )
    }

    #[doc(hidden)]
    pub fn set_applet(&mut self, name: &'static str) {
        self.applet = name;
    }

    #[doc(hidden)]
    pub fn set_platforms(&mut self, p: PlatformSet) {
        self.platforms = p;
    }

    pub(crate) fn platforms(&self) -> PlatformSet {
        self.platforms
    }

    /// The row schema and text formatter chosen at plan time.
    #[doc(hidden)]
    pub fn configure_output(
        &mut self,
        schema: Arc<Schema>,
        fmt: Option<Box<dyn crate::TextFormatter>>,
    ) {
        self.out.set_schema(schema);
        self.out.set_formatter(fmt);
    }

    /// The OS file behind the data output (the process's stdout, `> f`), so a child process
    /// can write there itself (api-0.62, [`crate::RunCtx::spawn_external`]).
    #[doc(hidden)]
    pub fn set_out_file(&mut self, f: std::fs::File) {
        self.out.set_os_file(f);
    }

    /// A nested applet takes the data output over (api-0.62, [`crate::RunCtx::run_applet`]).
    pub(crate) fn nest_output(
        &mut self,
        applet: &'static str,
        schema: Arc<Schema>,
        fmt: Option<Box<dyn crate::TextFormatter>>,
    ) {
        self.applet = applet;
        self.out.nest(schema, fmt);
    }

    /// A routed output port (`--out_<Port>`, 02 §6) with its own schema and formatter;
    /// returns its index for [`StageIo::route_split`].
    #[doc(hidden)]
    pub fn add_port(
        &mut self,
        name: &str,
        target: OutputTarget,
        schema: Arc<Schema>,
        fmt: Option<Box<dyn crate::TextFormatter>>,
    ) -> usize {
        let mut o = target.into_output(name);
        o.set_schema(schema);
        o.set_formatter(fmt);
        self.ports.push(o);
        self.ports.len() - 1
    }

    /// A routed port's schema and formatter, set once known (the decode stage learns its
    /// fields from the data).
    #[doc(hidden)]
    pub fn configure_port(
        &mut self,
        i: usize,
        schema: Arc<Schema>,
        fmt: Option<Box<dyn crate::TextFormatter>>,
    ) {
        if let Some(o) = self.ports.get_mut(i) {
            o.set_schema(schema);
            o.set_formatter(fmt);
        }
    }

    /// Input `i`, the data output and the routed ports at once (the query stage).
    #[doc(hidden)]
    pub fn route_split(&mut self, i: usize) -> (&mut Input, &mut Output, &mut [Output]) {
        let input = match self.inputs.get_mut(i) {
            Some(x) => x,
            None => &mut self.empty,
        };
        (input, &mut self.out, &mut self.ports)
    }

    /// Ends the routed ports now (flush, `Eos`) and returns each failure with its port index,
    /// so the query stage can apply the port's `on_error` (C4.6). `finish_out` then has
    /// nothing left to do for them.
    #[doc(hidden)]
    pub fn finish_ports(&mut self, status: Status) -> Vec<(usize, io::Error)> {
        self.give_up_if_broken();
        let mut errs = Vec::new();
        for (i, p) in self.ports.iter_mut().enumerate() {
            if let Some(e) = p.finish(status) {
                errs.push((i, e));
            }
        }
        errs
    }

    /// `--err_<Port>` rules: an error record they take is not written to `err`.
    #[doc(hidden)]
    pub fn set_err_router(&mut self, r: Option<ErrRouter>) {
        self.err_router = r;
    }

    /// The `WHERE` terms pushed into this stage (`FilterSupport::Fields`), bound to its output
    /// schema; `None` when nothing was pushed. Build a row of the early fields and ask
    /// `keeps`: a row it rejects may be skipped before the expensive work (04 §2.2).
    pub fn early_filter(&self) -> Option<&gvnix_plan::EarlyFilter> {
        self.early.as_ref()
    }

    /// Set by the runner (or a test) when it pushed terms into this stage.
    #[doc(hidden)]
    pub fn set_early_filter(&mut self, f: Option<gvnix_plan::EarlyFilter>) {
        self.early = f;
    }

    // ---- inputs ----

    /// Input port `i` (0 = stdin). A port that doesn't exist reads as empty.
    pub fn input(&mut self, i: usize) -> &mut Input {
        match self.inputs.get_mut(i) {
            Some(x) => x,
            None => &mut self.empty,
        }
    }

    /// An input port by name (`left`, `right`, `in1`, …). Unknown names read as empty.
    pub fn input_named(&mut self, name: &str) -> &mut Input {
        match self.input_names.iter().position(|n| n == name) {
            Some(i) => &mut self.inputs[i],
            None => &mut self.empty,
        }
    }

    /// Input port `i` and the data output together, for applets that read input 0 and
    /// write as they go (`while let Some(l) = input.lines(b'\n').next_line() { out.line(l) }`).
    pub fn split(&mut self, i: usize) -> (&mut Input, &mut Output) {
        let input = match self.inputs.get_mut(i) {
            Some(x) => x,
            None => &mut self.empty,
        };
        (input, &mut self.out)
    }

    /// Names of the connected input ports, in order.
    pub fn input_names(&self) -> &[String] {
        &self.input_names
    }

    /// One line from each named input per step (`paste`). Never drains one input before
    /// reading the others.
    pub fn lockstep(&mut self, names: &[&str], term: u8) -> Lockstep<'_> {
        let idx = names
            .iter()
            .map(|n| self.input_names.iter().position(|x| x == n))
            .collect();
        Lockstep {
            io: self,
            idx,
            term,
            done: Vec::new(),
        }
    }

    /// The next line from any input, round-robin (merge/union).
    pub fn select(&mut self, term: u8) -> Select<'_> {
        let n = self.inputs.len();
        Select {
            io: self,
            next: 0,
            done: vec![false; n],
            term,
        }
    }

    /// Opens `files` in order (`-` = stdin; no operands = `-`), lazily, authorizing each
    /// path. Errors come back per operand, for `soft_error`.
    pub fn open_operands(&mut self, ctx: &RunCtx, files: &[OsString]) -> Operands {
        let names = if files.is_empty() {
            vec![OsString::from("-")]
        } else {
            files.to_vec()
        };
        Operands {
            names: names.into_iter(),
            fs: ctx.fs().clone(),
            stdin: self.inputs[0].share(),
            dash_is_stdin: true,
            no_operands: files.is_empty(),
        }
    }

    /// [`open_operands`](Self::open_operands) for tools that `fopen` every operand
    /// (util-linux): `-` is a file name like any other. No operands still reads the stage
    /// input (`Operand::is_stdin`).
    pub fn open_files(&mut self, ctx: &RunCtx, files: &[OsString]) -> Operands {
        let mut ops = self.open_operands(ctx, files);
        ops.dash_is_stdin = false;
        ops
    }

    // ---- outputs ----

    /// The default data port.
    pub fn out(&mut self) -> &mut Output {
        &mut self.out
    }

    /// The error port as text (GNU diagnostics that aren't about a file).
    pub fn err(&mut self) -> &mut Output {
        &mut self.err
    }

    /// A structured error → `:err` (rendered `<applet>: <message>` in text mode); the stage
    /// status becomes 1.
    pub fn err_record(&mut self, e: ErrRecord) -> Flow {
        self.set_failed(1);
        // glibc's `error()` flushes stdout first, so a diagnostic follows the output that
        // came before it (`head f dir f`). A failed flush is reported at the end.
        let _ = self.out.flush();
        if let Some(r) = &mut self.err_router
            && r(&e)
        {
            return Flow::Continue;
        }
        // The message becomes the line in place (the text of `ErrRecord::render`): a name
        // may be a list line of any length (sha256sum's CONTRACT_REQUEST §2).
        let ErrRecord {
            applet,
            message: mut line,
            ..
        } = e;
        line.reserve_exact(applet.len() + 2);
        line.insert_str(0, ": ");
        line.insert_str(0, &applet);
        let _ = self.err.line(line.as_bytes());
        let _ = self.err.flush();
        Flow::Continue
    }

    /// GNU-style `<applet>: <path>: <strerror>`, status 1; processing continues.
    pub fn soft_error(&mut self, path: &Path, e: &io::Error) -> Flow {
        // One copy of the name: the quoted text grows into the message, and the record
        // keeps the path only for a router (the text line does not use it).
        let text = error_text(e);
        let mut message = quote_path(path);
        message.reserve_exact(self.applet.len() + text.len() + 4);
        message.push_str(": ");
        message.push_str(&text);
        let mut r = ErrRecord::new(self.applet, message);
        if self.err_router.is_some() {
            r = r.path(path);
        }
        r.errno = gvnix_sys::errno_name(e).map(str::to_string);
        r.code = e.raw_os_error().map(i64::from);
        self.err_record(r)
    }

    /// Records a non-fatal failure: the final status becomes `code` unless already failed.
    pub fn set_failed(&mut self, code: u8) {
        if self.status.is_ok() {
            self.status = Status::code(code);
        }
    }

    /// The status accumulated from soft errors (`Status::OK` if none).
    pub fn status(&self) -> Status {
        self.status
    }

    /// Ends both outputs (flush, `Eos`). Returns a write error on `out` to report.
    #[doc(hidden)]
    pub fn finish(&mut self, status: Status) -> Option<io::Error> {
        let e = self.finish_out(status);
        self.finish_err(status);
        e
    }

    /// Ends the data output only (the error output stays open to report a write error).
    /// The stage's input broke, so its result is not that of the whole input (api-0.171): an
    /// output that becomes visible only at the end ([`Committing`](crate::Committing)) is given
    /// up, also with an exit status below 128, here and in the later stages of the pipeline.
    /// Others keep what was written.
    pub fn abandon_output(&mut self) {
        self.broken.store(true, Ordering::Relaxed);
    }

    /// The flag of [`StageIo::abandon_output`] that the stages of a pipeline share.
    #[doc(hidden)]
    pub fn share_broken(&mut self, flag: Arc<AtomicBool>) {
        self.broken = flag;
    }

    fn give_up_if_broken(&mut self) {
        if self.broken.load(Ordering::Relaxed) {
            self.out.abandon();
            self.ports.iter_mut().for_each(Output::abandon);
        }
    }

    #[doc(hidden)]
    pub fn finish_out(&mut self, status: Status) -> Option<io::Error> {
        self.give_up_if_broken();
        for i in &mut self.inputs {
            i.settle();
        }
        let mut first = self.out.finish(status);
        for p in &mut self.ports {
            if let Some(e) = p.finish(status) {
                first.get_or_insert(e);
            }
        }
        // the router owns its sinks: dropping it flushes and closes them
        self.err_router = None;
        first
    }

    #[doc(hidden)]
    pub fn finish_err(&mut self, status: Status) {
        let _ = self.err.finish(status);
    }

    #[doc(hidden)]
    pub fn flush(&mut self) -> io::Result<()> {
        let _ = self.out.flush();
        let _ = self.err.flush();
        Ok(())
    }
}

/// An operand that could not be opened.
#[derive(Debug)]
pub struct OperandError {
    path: PathBuf,
    err: io::Error,
}

impl OperandError {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn io(&self) -> &io::Error {
        &self.err
    }
}

/// The operands of a stage, opened one at a time. `-` reads the stage's input 0.
pub struct Operands {
    names: std::vec::IntoIter<OsString>,
    fs: AuthFs,
    stdin: Input,
    /// `false` for [`StageIo::open_files`]: `-` is opened as a path.
    dash_is_stdin: bool,
    /// No operands were given: the one name (`-`) is the stage input in either mode.
    no_operands: bool,
}

impl std::fmt::Debug for Operands {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Operands")
    }
}

/// One opened operand.
#[derive(Debug)]
pub struct Operand {
    /// The operand as given (`-` for stdin).
    pub name: OsString,
    pub input: Input,
    stdin: bool,
}

impl Operand {
    pub fn path(&self) -> &Path {
        Path::new(&self.name)
    }
    /// This operand is the stage input (`-` with `open_operands`, or no operands at all).
    pub fn is_stdin(&self) -> bool {
        self.stdin
    }
}

impl Iterator for Operands {
    type Item = Result<Operand, OperandError>;

    fn next(&mut self) -> Option<Self::Item> {
        let name = self.names.next()?;
        if name == "-" && (self.dash_is_stdin || self.no_operands) {
            return Some(Ok(Operand {
                name,
                input: self.stdin.share(),
                stdin: true,
            }));
        }
        let path = PathBuf::from(&name);
        Some(match self.fs.open_read(&path) {
            Ok(h) => {
                let meta = h.metadata().ok();
                Ok(Operand {
                    name,
                    input: Input::from_src(Src::OwnedFile(h.into_file()), meta),
                    stdin: false,
                })
            }
            Err(err) => Err(OperandError { path, err }),
        })
    }
}

/// See [`StageIo::lockstep`].
pub struct Lockstep<'a> {
    io: &'a mut StageIo,
    idx: Vec<Option<usize>>,
    term: u8,
    done: Vec<bool>,
}

impl std::fmt::Debug for Lockstep<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Lockstep")
    }
}

impl Lockstep<'_> {
    /// One line from each input (`None` where that input has ended); `None` when all ended.
    pub fn next_step(&mut self) -> Option<io::Result<Vec<Option<Vec<u8>>>>> {
        if self.done.is_empty() {
            self.done = vec![false; self.idx.len()];
        }
        let mut row = Vec::with_capacity(self.idx.len());
        for (k, i) in self.idx.iter().enumerate() {
            let line = match (i, self.done[k]) {
                (Some(i), false) => {
                    let mut it = self.io.inputs[*i].lines(self.term);
                    match it.next_line() {
                        Some(Ok(l)) => Some(l.to_vec()),
                        Some(Err(e)) => return Some(Err(e)),
                        None => None,
                    }
                }
                _ => None,
            };
            if line.is_none() {
                self.done[k] = true;
            }
            row.push(line);
        }
        if row.iter().all(Option::is_none) {
            None
        } else {
            Some(Ok(row))
        }
    }
}

/// See [`StageIo::select`].
pub struct Select<'a> {
    io: &'a mut StageIo,
    next: usize,
    done: Vec<bool>,
    term: u8,
}

impl std::fmt::Debug for Select<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Select")
    }
}

impl Select<'_> {
    /// `(input index, line)` from the inputs in turn, skipping ended ones.
    pub fn next_item(&mut self) -> Option<io::Result<(usize, Vec<u8>)>> {
        let n = self.done.len();
        for _ in 0..n {
            let i = self.next;
            self.next = (self.next + 1) % n.max(1);
            if self.done[i] {
                continue;
            }
            let mut it = self.io.inputs[i].lines(self.term);
            match it.next_line() {
                Some(Ok(l)) => return Some(Ok((i, l.to_vec()))),
                Some(Err(e)) => return Some(Err(e)),
                None => self.done[i] = true,
            }
        }
        None
    }
}
