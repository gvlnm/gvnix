//! `--in FMT[,at=input|output]` (C4.4, owner's decisions 2026-11-14): the decode stage.
//!
//! - After `from FORMAT` (an applet whose `output_format` is set) or with an explicit
//!   `--in FMT,at=output`, its output bytes are records: the stage's `--sql` and `--out_*`
//!   run here, on the decoded fields, and the result is written in `--emit`'s format, by
//!   default the input's (`from jsonl` writes JSONL).
//! - `--in FMT` (or `at=input`): before the applet, its input is decoded; the applet reads
//!   rows if it reads rows, otherwise each record's text (a `{line}` record is its line, any
//!   other record its fields separated by tabs).
//!
//! The fields are those of the first [`INFER`] records, in the order they first appear, each
//! typed by its first non-null value. Data is never code: a record that does not decode, a
//! field that first appears later, a value that does not fit its field's type, or a field
//! name holding a control character stops the stage with the error (exit 1); nothing is
//! skipped silently. Messages quote names and never echo raw input.

use crate::inputs::{Skipped, Source, Together, named, spread};
use crate::reshape::{Made, Reshape};
use gvnix_applet_api::{Flow, Input, StageIo, TextFormatter, quote_arg};
use gvnix_core::{ErrRecord, FieldCost, FieldDef, LogicalType, Schema, SchemaId, Status, Value};
use gvnix_formats::Record;
use gvnix_plan::{Need, StageQuery};
use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::mpsc::SyncSender;

/// Records read before the field list is fixed.
pub const INFER: usize = 100;

/// Where `--in` decodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Auto,
    Input,
    Output,
}

/// `--in` parsed: `jsonl`, `jsonl,at=output`, …
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InSpec {
    pub fmt: String,
    pub at: At,
}

pub fn parse_in(v: &str) -> Result<InSpec, String> {
    let mut parts = v.split(',');
    let fmt = parts.next().unwrap_or("").to_string();
    gvnix_formats::decoder(&fmt).map_err(|e| format!("--in: {e}"))?;
    let mut at = At::Auto;
    for p in parts {
        match p.split_once('=') {
            Some(("at", "input")) => at = At::Input,
            Some(("at", "output")) => at = At::Output,
            Some(("at", other)) => {
                return Err(format!("--in: at={other}: use at=input or at=output"));
            }
            _ => {
                return Err(format!(
                    "--in: unknown option '{p}' (options: at=input|output)"
                ));
            }
        }
    }
    Ok(InSpec { fmt, at })
}

/// What a decode stage does with its records.
pub struct DecodeJob {
    pub prog: &'static str,
    /// What messages call it: `--in jsonl`, or `jsonl` after `from jsonl`.
    pub label: String,
    pub fmt: String,
    /// `at=output`: the stage's `--sql`/`--select` (compiled once the fields are known).
    pub query: Option<StageQuery>,
    /// `at=output`: the output format (`--emit`, default the input's).
    pub emit: Option<String>,
    /// The stage's clock and random generator (02 §5.2).
    pub env: gvnix_sql::Env,
    /// `--schema` (02 §13.2): the fields, declared instead of inferred.
    pub declared: Option<Arc<crate::schema_file::Declared>>,
    /// `--schema-required`: an input that no schema is for is an error.
    pub schema_required: bool,
    /// Input side (set at wiring): a message when the applet first reads from this stage.
    /// Until then nothing is read, so `cat FILE --in jsonl` neither waits on nor consumes
    /// standard input; if the applet ends without reading, the stage ends at once.
    pub gate: Option<std::sync::mpsc::Receiver<()>>,
    /// `--out_*` rules, compiled once the fields are known; their ports are opened at wiring
    /// (in this order) and get their formatters then.
    pub routes: Option<DecodeRoutes>,
    /// The records come from an output that never ends (`tail -f … --in FMT,at=output`,
    /// `AppletImpl::unbounded`): the fields are fixed by the first record (or `--schema`),
    /// and a record that does not decode or fit is an error record on `:err`, not the end
    /// of the stage (02 §13.2).
    pub follow: bool,
    /// Several `--port in=` (set at wiring), each decoded with its own fields; the stage's
    /// own input is not read then.
    pub sources: Option<(Vec<Source>, Skipped, Together)>,
}

/// The routing of a decode stage (02 §6 on decoded records).
pub struct DecodeRoutes {
    pub rules: Vec<gvnix_plan::RouteCond>,
    /// `(name, spec)` of each port, in router index order.
    pub ports: Vec<(String, gvnix_ports::PortSpec)>,
    pub policy: crate::query::PortPolicy,
}

/// [`BufRead`] over a stage input's byte chunks.
struct Chunks<'a> {
    input: &'a mut Input,
    buf: Vec<u8>,
    pos: usize,
}

impl Read for Chunks<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let avail = self.fill_buf()?;
        let n = avail.len().min(out.len());
        out[..n].copy_from_slice(&avail[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for Chunks<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.pos >= self.buf.len() {
            self.buf.clear();
            self.pos = 0;
            if let Some(c) = self.input.chunks().next_chunk() {
                self.buf.extend_from_slice(c?);
            }
        }
        Ok(&self.buf[self.pos..])
    }
    fn consume(&mut self, n: usize) {
        self.pos += n;
    }
}

/// What one read of the decoder found.
enum Step {
    Rec(Record),
    End,
    /// Reported as an error record; the stream goes on.
    Bad(String),
    /// Stops the stage.
    Fatal(String),
}

/// Formats whose decoder, after a bad record, goes on with the next line.
fn resyncs_by_line(fmt: &str) -> bool {
    matches!(fmt, "jsonl" | "ljsonl" | "csv" | "tsv")
}

/// The next record. A restart of the producer's stream (`Frame::Boundary`, `tail -F`
/// reopening a rotated or truncated file) ends what the decoder was reading: it starts
/// afresh after it (a CSV header is read again), and a record cut short there is dropped
/// with an error record. When following, a record that does not decode is an error record
/// too; a line format goes on with the next line, a binary one skips to the next restart.
fn step(
    dec: &mut Box<dyn gvnix_formats::Decoder>,
    job: &DecodeJob,
    input: &mut Input,
    buf: &mut Vec<u8>,
    pos: &mut usize,
) -> Step {
    let what = &job.label;
    let fresh = || gvnix_formats::decoder(&job.fmt).expect("checked when the stage started");
    loop {
        let mut r = Chunks {
            input: &mut *input,
            buf: std::mem::take(buf),
            pos: *pos,
        };
        let res = dec.next(&mut r);
        (*buf, *pos) = (r.buf, r.pos);
        match res {
            Ok(Some(rec)) => return Step::Rec(rec),
            Ok(None) => {
                if input.resume_after_boundary() {
                    *dec = fresh();
                    continue;
                }
                return Step::End;
            }
            Err(e) => {
                if input.resume_after_boundary() {
                    *dec = fresh();
                    return Step::Bad(format!(
                        "{what}: a record cut short where the input restarted (file rotated \
                         or truncated) was dropped: {e}"
                    ));
                }
                if !job.follow {
                    return Step::Fatal(format!("{what}: {e}"));
                }
                if resyncs_by_line(&job.fmt) {
                    return Step::Bad(format!("{what}: {e}"));
                }
                // a binary format cannot find the next record: wait for the next restart
                *dec = fresh();
                buf.clear();
                *pos = 0;
                loop {
                    match input.chunks().next_chunk() {
                        Some(Ok(_)) => {}
                        Some(Err(e)) => return Step::Fatal(format!("{what}: {e}")),
                        None => break,
                    }
                }
                let _ = input.resume_after_boundary();
                return Step::Bad(format!(
                    "{what}: {e}; the records up to where the input restarts are skipped"
                ));
            }
        }
    }
}

fn fail(prog: &str, io: &mut StageIo, msg: String) -> Status {
    let _ = io.err_record(ErrRecord::new(prog, &msg));
    // what there is of the result is not the result
    io.abandon_output();
    Status::code(1)
}

/// A field name from the data: printable, so it can never smuggle terminal control
/// sequences into a message or a header.
fn check_name(n: &str) -> Result<(), String> {
    if n.is_empty() {
        return Err("a field with an empty name".into());
    }
    if n.chars().any(char::is_control) {
        return Err(format!(
            "field name ‘{}’ holds a control character",
            n.escape_default()
        ));
    }
    Ok(())
}

fn type_of(v: &Value) -> Option<LogicalType> {
    Some(match v {
        Value::Bool(_) => LogicalType::Bool,
        Value::I64(_) => LogicalType::I64,
        Value::U64(_) => LogicalType::U64,
        Value::F64(_) => LogicalType::F64,
        Value::Str(_) | Value::Bytes(_) => LogicalType::StrOrBytes,
        Value::Time(_) => LogicalType::Time,
        Value::Dur(_) => LogicalType::Dur,
        Value::List(_) => LogicalType::List,
        Value::Absent | Value::Null | Value::Map(_) => return None,
    })
}

/// The names of the records' fields in the order they first appear, each with the type of its
/// first value that is not null (an integer field that also holds a fraction is `F64`).
fn fields_of<'a>(
    recs: impl Iterator<Item = &'a Record>,
) -> Result<Vec<(String, Option<LogicalType>)>, String> {
    let mut fields: Vec<(String, Option<LogicalType>)> = Vec::new();
    for r in recs {
        for (k, v) in r {
            check_name(k)?;
            let i = match fields.iter().position(|(n, _)| n == k) {
                Some(i) => i,
                None => {
                    fields.push((k.clone(), None));
                    fields.len() - 1
                }
            };
            match (fields[i].1, type_of(v)) {
                (None, t) => fields[i].1 = t,
                (Some(LogicalType::I64 | LogicalType::U64), Some(LogicalType::F64)) => {
                    fields[i].1 = Some(LogicalType::F64)
                }
                _ => {}
            }
        }
    }
    Ok(fields)
}

/// `gvnix.text@1` for `{line[, lineno]}` (so a text applet's own rows come back as text), else
/// `gvnix.in@1`.
fn schema_of(fields: &[(String, Option<LogicalType>)]) -> Arc<Schema> {
    if fields.iter().any(|(n, _)| n == "line")
        && fields.iter().all(|(n, _)| n == "line" || n == "lineno")
    {
        return Schema::text();
    }
    plain_schema(fields)
}

/// `gvnix.in@1` with these fields.
pub(crate) fn plain_schema(fields: &[(String, Option<LogicalType>)]) -> Arc<Schema> {
    let fields = fields
        .iter()
        .map(|(n, t)| {
            FieldDef::new(
                n,
                t.unwrap_or(LogicalType::StrOrBytes),
                FieldCost::Free,
                "decoded by --in",
            )
        })
        .collect();
    Arc::new(Schema::new(SchemaId::new("gvnix.in", "1"), fields))
}

/// The schema of the first records.
pub fn infer(recs: &[Record]) -> Result<Arc<Schema>, String> {
    Ok(schema_of(&fields_of(recs.iter())?))
}

/// The column with the name of a row's input. It is there only for a query that names it.
pub const SOURCE: &str = "source";

/// The fields a stage's query names; `None` when it takes all there are. What a query does not
/// read is not compared and stops nothing (duck typing, F47).
fn read_by(job: &DecodeJob) -> Option<Vec<String>> {
    match job.query.as_ref()?.need() {
        Need::Fields(f) => Some(f),
        Need::All | Need::AllPlus(_) => None,
    }
}

/// How records become rows.
struct Fit {
    declared: Option<Arc<crate::schema_file::Declared>>,
    follow: bool,
    schema: Arc<Schema>,
    read: Option<Vec<String>>,
    infer_n: usize,
}

impl Fit {
    fn row(&self, mut rec: Record) -> Result<Vec<Value>, String> {
        // what nobody reads stops nothing
        if let Some(read) = &self.read {
            rec.retain(|(k, _)| read.iter().any(|r| r == k));
        }
        if let Some(d) = &self.declared {
            return d.fit(rec);
        }
        for (k, _) in &rec {
            if self.schema.field_id(k).is_none() {
                check_name(k)?;
                let from = if self.follow {
                    "the fields of a followed input are those of its first record; \
                     --schema @NAME fixes them"
                        .to_string()
                } else {
                    format!(
                        "the fields are taken from the first {} records",
                        self.infer_n
                    )
                };
                return Err(format!(
                    "field {} first appears here ({from})",
                    quote_arg(k)
                ));
            }
        }
        gvnix_formats::fit(&self.schema, rec).map_err(|e| e.to_string())
    }
}

const NO_SCHEMA: &str = "no schema is for it (--schema-required)";

/// What comes next, once the fields are known.
enum Next {
    Row(Vec<Value>),
    End,
    /// Reported as an error record; the stream goes on.
    Bad(String),
    /// Stops the stage, after what there is was written.
    Fatal(String),
    Cancelled,
}

/// Runs a decode stage: bytes in, records decoded, rows out (through the stage's query
/// at `at=output`).
pub fn run_decode(job: &mut DecodeJob, io: &mut StageIo, cancel: &dyn Fn() -> bool) -> Status {
    if let Some(g) = &job.gate
        && g.recv().is_err()
    {
        // the applet never read its input (it read FILE operands): nothing to decode
        return Status::OK;
    }
    if let Some((sources, skipped, t)) = job.sources.take() {
        return run_sources(job, io, sources, &skipped, t, cancel);
    }
    let job = &*job;
    let prog = job.prog;
    let what = job.label.clone();
    let Ok(mut dec) = gvnix_formats::decoder(&job.fmt) else {
        return fail(prog, io, format!("{what}: unknown format"));
    };
    // Decode until the field list is fixed (one record when following: rows must not
    // wait for a hundred log lines).
    let infer_n = if job.follow { 1 } else { INFER };
    let mut first: Vec<Record> = Vec::new();
    let mut more = true;
    // Bytes read past the last record of the first pass go on to the second.
    let mut buf: Vec<u8> = Vec::new();
    let mut pos = 0usize;
    // Problems that do not stop a followed stream, reported once the output is set up.
    let mut early_bad: Vec<String> = Vec::new();
    io.input(0).stop_at_boundaries();
    let decoded = {
        let mut res = Ok(());
        while first.len() < infer_n {
            match step(&mut dec, job, io.input(0), &mut buf, &mut pos) {
                Step::Rec(rec) => first.push(rec),
                Step::End => {
                    more = false;
                    break;
                }
                Step::Bad(m) => early_bad.push(m),
                Step::Fatal(m) => {
                    res = Err(m);
                    more = false;
                    break;
                }
            }
        }
        res
    };
    // A bad record among the first ones: the records before it are still written (as they
    // would be after the first INFER), then the error stops the stage.
    let mut pending = decoded.err();
    if first.is_empty()
        && let Some(m) = pending.take()
    {
        return fail(prog, io, m);
    }
    // what the reader says goes before what the input says of itself
    let declared = match (&job.declared, dec.schema()) {
        (None, Some(text)) => match crate::schema_file::on_top(text) {
            Ok(d) => Some(Arc::new(d)),
            Err(m) => return fail(prog, io, format!("{what}: {m}")),
        },
        (d, _) => d.clone(),
    };
    if job.schema_required && declared.is_none() {
        return fail(prog, io, format!("{what}: {NO_SCHEMA}"));
    }
    let schema = match &declared {
        Some(d) => d.schema.clone(),
        None => match infer(&first) {
            Ok(s) => s,
            Err(m) => return fail(prog, io, format!("{what}: {m}")),
        },
    };
    let fit = Fit {
        declared,
        follow: job.follow,
        schema: schema.clone(),
        read: read_by(job),
        infer_n,
    };
    let mut first = first.into_iter();
    let mut n_rec = 0u64;
    let mut next = |io: &mut StageIo| -> Next {
        let rec = match first.next() {
            Some(r) => r,
            None => {
                if let Some(m) = pending.take() {
                    return Next::Fatal(m);
                }
                if !more {
                    return Next::End;
                }
                // about to wait for a slow producer (`tail -F x.jsonl --in jsonl,at=output`):
                // let out what is decoded
                if pos >= buf.len() && io.input(0).would_block() {
                    let (_, out, ports) = io.route_split(0);
                    if out.flush() == Flow::Stop {
                        return Next::End;
                    }
                    for p in ports.iter_mut() {
                        let _ = p.flush();
                    }
                }
                match step(&mut dec, job, io.input(0), &mut buf, &mut pos) {
                    Step::Rec(r) => r,
                    Step::End => return Next::End,
                    Step::Bad(m) => return Next::Bad(m),
                    Step::Fatal(m) => return Next::Fatal(m),
                }
            }
        };
        n_rec += 1;
        match fit.row(rec) {
            Ok(r) => Next::Row(r),
            // following: the record is reported, the stream goes on
            Err(m) if job.follow => Next::Bad(format!("{what}: record {n_rec}: {m}")),
            Err(m) => Next::Fatal(format!("{what}: record {n_rec}: {m}")),
        }
    };
    run_rows(job, io, &schema, early_bad, &mut next)
}

/// The part of a decode stage after the fields are known: query, routes, output.
fn run_rows(
    job: &DecodeJob,
    io: &mut StageIo,
    schema: &Arc<Schema>,
    early_bad: Vec<String>,
    next: &mut dyn FnMut(&mut StageIo) -> Next,
) -> Status {
    let prog = job.prog;
    // The plan over the decoded fields, now that they are known.
    let compiled = match &job.query {
        Some(q) => match q.compile(
            schema,
            gvnix_sql::FunctionRegistry::builtin(),
            gvnix_core::PlatformSet::current(),
        ) {
            Ok(c) => Some(c),
            Err(e) => return fail(prog, io, e.to_string()),
        },
        None => None,
    };
    let out_schema = compiled
        .as_ref()
        .map_or(schema.clone(), |c| c.schema.clone());
    let fmt: Option<Box<dyn TextFormatter>> = match job.emit.as_deref() {
        Some(e) => match crate::exec::encoder_formatter(e, &out_schema) {
            Ok(f) => f,
            Err(m) => return fail(prog, io, m),
        },
        None => None,
    };
    io.configure_output(out_schema.clone(), fmt);
    // Routing on the decoded fields: the rules bind now, each port writes the stage's format
    // (or its own `?format=`).
    let router = match &job.routes {
        Some(r) => {
            let names: Vec<&str> = r.ports.iter().map(|(n, _)| n.as_str()).collect();
            let router = match gvnix_plan::Router::compile(
                &r.rules,
                false,
                |p| names.iter().position(|n| *n == p).unwrap_or(0),
                &out_schema,
                gvnix_sql::FunctionRegistry::builtin(),
                gvnix_core::PlatformSet::current(),
                job.env.clone(),
            ) {
                Ok(x) => x,
                Err(e) => return fail(prog, io, e.to_string()),
            };
            for (i, (pname, spec)) in r.ports.iter().enumerate() {
                let f = match spec.format.as_deref().or(job.emit.as_deref()) {
                    Some(f) => match crate::exec::encoder_formatter(f, &out_schema) {
                        Ok(f) => f,
                        Err(m) => return fail(prog, io, format!("--port {pname}: {m}")),
                    },
                    None => None,
                };
                io.configure_port(i, out_schema.clone(), f);
            }
            Some(router)
        }
        None => None,
    };
    let mut routing = match (&router, &job.routes) {
        (Some(r), Some(d)) => Some(crate::query::Routing::new(r, &d.policy)),
        _ => None,
    };
    let mut exec = compiled.as_ref().map(|c| {
        c.exec(job.env.clone())
            .with_spill(crate::query::spill_cfg())
    });
    for m in early_bad {
        let _ = io.err_record(ErrRecord::new(prog, &m));
    }

    // A key a record lacks is NULL ("computed, no value", 02 §2.1): rows have no per-row
    // absence, so JSONL in comes back with `null` for it.
    let write = |o: &mut gvnix_applet_api::Output, row: &[Value]| {
        crate::query::write_row(&out_schema, o, row)
    };
    let mut put = |out: &mut gvnix_applet_api::Output,
                   ports: &mut [gvnix_applet_api::Output],
                   row: Vec<Value>|
     -> bool {
        match &mut routing {
            Some(r) => r.send(out, ports, &row, &write),
            None => write(out, &row),
        }
    };
    let mut error = None;
    loop {
        match next(io) {
            Next::Row(row) => {
                let (_, out, ports) = io.route_split(0);
                let go = match &mut exec {
                    Some(x) => x.push(row, &mut |r| put(out, ports, r)),
                    None => put(out, ports, row),
                };
                if !go {
                    break;
                }
            }
            Next::End => break,
            Next::Bad(m) => {
                let _ = io.err_record(ErrRecord::new(prog, &m));
            }
            Next::Fatal(m) => {
                error = Some(m);
                break;
            }
            Next::Cancelled => return Status::cancelled(),
        }
    }

    if let Some(x) = &mut exec {
        let (_, out, ports) = io.route_split(0);
        x.finish(&mut |r| put(out, ports, r));
        if let Some(e) = x.take_error() {
            return crate::query::spill_failed(prog, &e, io);
        }
    }
    if error.is_some() {
        // the ports are finished before the error is told
        io.abandon_output();
    }
    let fatal = match routing {
        Some(mut r) => {
            r.finish(io);
            r.fatal
        }
        None => None,
    };
    match error {
        Some(m) => fail(prog, io, m),
        None => crate::query::routing_status(prog, fatal, io),
    }
}

/// The beginning of one of several inputs.
struct Head {
    name: String,
    plain: String,
    skip: bool,
    dec: Box<dyn gvnix_formats::Decoder>,
    /// `None`: not open now, `open` opens it again.
    r: Option<BufReader<Box<dyn Read + Send>>>,
    open: Option<crate::inputs::Open>,
    first: VecDeque<Record>,
    /// The schema it chose from those of its port.
    declared: Option<Arc<crate::schema_file::Declared>>,
    select: Option<Arc<Reshape>>,
    made: Option<Own>,
    /// What it gives: its own fields, or those of the select.
    fields: Vec<(String, Option<LogicalType>)>,
    /// Nothing comes after `first`, or this error.
    end: bool,
    failed: Option<String>,
    n: u64,
}

/// The select of one input, and the rows it is made from.
struct Own {
    made: Made,
    fit: Fit,
    /// The input's name is the last value of its rows.
    source: Option<Value>,
}

impl Own {
    fn row(&self, rec: Record) -> Result<Vec<Value>, String> {
        let mut row = self.fit.row(rec)?;
        row.extend(self.source.clone());
        Ok(self.made.row(&row))
    }
}

impl Head {
    /// Fits its select to its fields, and takes those of the result. `want`: what is read.
    fn reshape(&mut self, want: Option<&[String]>, env: &gvnix_sql::Env) -> Result<(), String> {
        let Some(s) = &self.select else {
            return Ok(());
        };
        let own = std::mem::take(&mut self.fields);
        let source = s.names().iter().any(|n| n == SOURCE) && !own.iter().any(|(n, _)| n == SOURCE);
        let made = s
            .for_input(&own, source, want, env.clone())
            .map_err(|m| format!("{}: select: {m}", self.name))?;
        // a field that comes later and is read is an error, as without a select
        let read = match want {
            None if s.star() => None,
            _ => {
                let later = want.unwrap_or_default().iter().filter(|n| s.hands_on(n));
                Some(made.reads.iter().chain(later).cloned().collect())
            }
        };
        self.fields = made.fields.clone();
        self.made = Some(Own {
            made,
            fit: Fit {
                declared: self.declared.clone(),
                follow: false,
                schema: plain_schema(&own),
                read,
                infer_n: INFER,
            },
            source: source.then(|| Value::Str(self.plain.as_str().into())),
        });
        Ok(())
    }

    /// The values of the field `n` in its first records.
    fn values(&self, n: &str) -> Vec<Result<Value, String>> {
        if let Some(own) = &self.made {
            let i = own.made.fields.iter().position(|(m, _)| m == n);
            let value = |i: usize, r: &Record| Ok(own.row(r.clone())?.swap_remove(i));
            return match i {
                Some(i) => self.first.iter().map(|r| value(i, r)).collect(),
                None => Vec::new(),
            };
        }
        let of = self.first.iter().flatten().filter(|(k, _)| k == n);
        of.map(|(k, v)| match &self.declared {
            Some(d) => d.value(k, v.clone()),
            None => Ok(v.clone()),
        })
        .collect()
    }
}

fn type_word(t: LogicalType) -> &'static str {
    use LogicalType as T;
    match t {
        T::Bool => "true or false",
        T::I64 | T::U64 => "a whole number",
        T::F64 => "a number",
        T::Time => "a time",
        T::Dur => "a duration",
        T::List => "a list",
        _ => "text",
    }
}

/// The type of a field that is `a` in the inputs before and `b` in this one; `None` when they
/// do not go together. `fits` says whether all values seen so far can be read as a type. A
/// number never turns into text.
fn common(
    a: LogicalType,
    b: LogicalType,
    fits: &dyn Fn(LogicalType) -> bool,
) -> Option<LogicalType> {
    use LogicalType as T;
    let whole = |t| matches!(t, T::I64 | T::U64);
    match (a, b) {
        _ if a == b => Some(a),
        (T::F64, x) | (x, T::F64) if whole(x) => Some(T::F64),
        _ if whole(a) && whole(b) => [T::I64, T::U64].into_iter().find(|t| fits(*t)),
        (T::StrOrBytes, x) | (x, T::StrOrBytes) if x != T::List => {
            let more = if whole(x) { T::F64 } else { x };
            [x, more].into_iter().find(|t| fits(*t))
        }
        _ => None,
    }
}

/// Puts the fields of the inputs together by name. Only those in `read` have to agree.
fn together(
    heads: &[Head],
    read: Option<&[String]>,
) -> Result<Vec<(String, Option<LogicalType>)>, String> {
    let mut all: Vec<(String, Option<LogicalType>)> = Vec::new();
    for (i, h) in heads.iter().enumerate() {
        for (n, t) in &h.fields {
            let Some((_, had)) = all.iter_mut().find(|(m, _)| m == n) else {
                all.push((n.clone(), *t));
                continue;
            };
            if read.is_some_and(|r| !r.contains(n)) {
                continue;
            }
            let (Some(a), Some(b)) = (*had, *t) else {
                *had = had.or(*t);
                continue;
            };
            let fits = |t: LogicalType| {
                let s = schema_of_one(n, t);
                heads[..=i].iter().all(|h| {
                    let mut all = h.values(n).into_iter();
                    all.all(|v| {
                        v.is_ok_and(|v| gvnix_formats::fit(&s, vec![(n.clone(), v)]).is_ok())
                    })
                })
            };
            *had = Some(common(a, b, &fits).ok_or_else(|| {
                let before = heads[..i]
                    .iter()
                    .find(|h| h.fields.iter().any(|(m, t)| m == n && t.is_some()));
                format!(
                    "field {} is {} in {} and {} in {}; a query that does not read it can take \
                     both",
                    quote_arg(n),
                    type_word(a),
                    before.map_or("another input", |h| &h.name),
                    type_word(b),
                    h.name
                )
            })?);
        }
    }
    Ok(all)
}

fn schema_of_one(n: &str, t: LogicalType) -> Schema {
    let f = FieldDef::new(n, t, FieldCost::Free, "");
    Schema::new(SchemaId::new("gvnix.in", "1"), vec![f])
}

/// Fields that a select names and none of its inputs has, as by a typing mistake. An input with
/// no records does not count.
fn unknown(heads: &[Head]) -> Vec<(String, String)> {
    let mut seen: Vec<(&Arc<Reshape>, Vec<String>)> = Vec::new();
    for h in heads.iter().filter(|h| !h.first.is_empty()) {
        let (Some(s), Some(own)) = (&h.select, &h.made) else {
            continue;
        };
        let has = |n: &String| {
            own.source.is_some() && n == SOURCE || own.fit.schema.field_id(n).is_some()
        };
        match seen.iter_mut().find(|(r, _)| Arc::ptr_eq(r, s)) {
            Some((_, left)) => left.retain(|n| !has(n)),
            None => seen.push((s, s.names().into_iter().filter(|n| !has(n)).collect())),
        }
    }
    let all = seen.into_iter();
    all.flat_map(|(s, left)| left.into_iter().map(|n| (s.text.clone(), n)))
        .collect()
}

/// Opens the decoder of an input and reads its first records.
///
/// `look`: otherwise its fields are not asked. `keep`: it stays open until its rows are read.
/// `declared`: the reader named one schema for all, which goes before its own.
fn head(s: Source, fmt: &str, look: bool, keep: bool, required: bool, declared: bool) -> Head {
    let selects = s.select.is_some() || s.schemas.iter().any(|c| c.select.is_some());
    let look = look || selects || required || s.schemas.iter().any(|c| !c.when.has.is_empty());
    let mut h = Head {
        name: s.name,
        plain: s.plain,
        skip: s.skip,
        // the name was checked when the command line was read
        dec: gvnix_formats::decoder(fmt).expect("a known format"),
        r: None,
        open: s.open,
        first: VecDeque::new(),
        declared: None,
        select: None,
        made: None,
        fields: Vec::new(),
        end: false,
        failed: None,
        n: 0,
    };
    let mut r = BufReader::with_capacity(BUF, s.r);
    while look && h.first.len() < INFER && !h.end {
        match h.dec.next(&mut r) {
            Ok(Some(r)) => h.first.push_back(r),
            Ok(None) => h.end = true,
            Err(e) => (h.end, h.failed) = (true, Some(e.to_string())),
        }
    }
    let has = |f: &str| h.first.iter().flatten().any(|(k, _)| k == f);
    let choice = crate::schema_file::choose(&s.schemas, &s.key, &has);
    h.declared = choice.and_then(|c| c.declared.clone());
    h.select = choice.and_then(|c| c.select.clone()).or(s.select);
    if h.declared.is_none()
        && !declared
        && let Some(text) = h.dec.schema()
    {
        match crate::schema_file::on_top(text) {
            Ok(d) => h.declared = Some(Arc::new(d)),
            Err(m) => {
                h.first.clear();
                (h.end, h.failed) = (true, Some(m));
            }
        }
    }
    let fields = match &h.declared {
        Some(d) => Ok(d.fields()),
        // one that failed already says why
        None if required && h.failed.is_none() => Err(NO_SCHEMA.into()),
        None => fields_of(h.first.iter()),
    };
    match fields {
        Ok(f) => h.fields = f,
        Err(m) => {
            h.first.clear();
            (h.end, h.failed) = (true, Some(m));
        }
    }
    if !h.end && (keep || h.open.is_none()) {
        h.r = Some(r);
    }
    h
}

/// What the work on one input sends.
enum Part {
    /// Rows after each other in one piece, and how many: memory that one thread takes and
    /// another gives back is slow, so it is not one piece for each row.
    Rows(Vec<Value>, usize),
    /// It failed here, and is to be passed over (`true`) or not.
    Failed(String, bool),
}

/// The inputs whose first records are looked at for fields: with more, a field that only the
/// others have is an error if it is read.
const LOOKED_AT: usize = 200;

const BUF: usize = 64 * 1024;

/// Rows that are sent at once.
const ROWS: usize = 256;

/// The rows of one input. `column`: where its name goes.
fn rows_of(mut h: Head, fmt: &str, fit: &Fit, column: Option<usize>, to: &SyncSender<Part>) {
    if h.r.is_none() && !h.end {
        // from its start again, without what was read of it
        h.first.clear();
        h.dec = gvnix_formats::decoder(fmt).expect("a known format");
        match h.open.as_ref().map(|o| o()) {
            Some(Ok(r)) => h.r = Some(BufReader::with_capacity(BUF, r)),
            Some(Err(e)) => (h.end, h.failed) = (true, Some(e.to_string())),
            None => h.end = true,
        }
    }
    let name: Value = Value::Str(h.plain.as_str().into());
    let width = fit.schema.fields.len();
    // its rows have their own fields: where these go, and as what
    let own = (h.declared.is_some() || h.made.is_some()).then(|| {
        let place = |(n, _): &(String, _)| {
            let i = fit.schema.field_id(n)? as usize;
            Some((i, fit.schema.fields[i].ty))
        };
        h.fields.iter().map(place).collect::<Vec<_>>()
    });
    let (made, declared) = (h.made.take(), h.declared.clone());
    let row_of = |mut rec: Record| {
        let Some(places) = &own else {
            return fit.row(rec);
        };
        let values = match (&made, &declared) {
            (Some(own), _) => own.row(rec)?,
            (None, Some(d)) => {
                if let Some(read) = &fit.read {
                    rec.retain(|(k, _)| read.iter().any(|r| r == k));
                }
                d.fit(rec)?
            }
            (None, None) => return fit.row(rec),
        };
        let mut row = vec![Value::Absent; width];
        for (v, place) in values.into_iter().zip(places) {
            if let Some((i, ty)) = place {
                row[*i] = gvnix_formats::coerce(*ty, v)?;
            }
        }
        Ok(row)
    };
    let (mut rows, mut count) = (Vec::with_capacity(ROWS * width), 0);
    let m = loop {
        let rec = match h.first.pop_front() {
            Some(r) => r,
            None if h.end => break h.failed,
            None => match h.r.as_mut().map_or(Ok(None), |r| h.dec.next(r)) {
                Ok(Some(r)) => r,
                Ok(None) => break None,
                Err(e) => break Some(e.to_string()),
            },
        };
        h.n += 1;
        match row_of(rec) {
            Ok(mut row) => {
                if let Some(i) = column {
                    row[i] = name.clone();
                }
                rows.append(&mut row);
                count += 1;
            }
            Err(m) => break Some(format!("record {}: {m}", h.n)),
        }
        if count == ROWS {
            let full = std::mem::replace(&mut rows, Vec::with_capacity(ROWS * width));
            if to
                .send(Part::Rows(full, std::mem::take(&mut count)))
                .is_err()
            {
                return;
            }
        }
    };
    if count > 0 && to.send(Part::Rows(rows, count)).is_err() {
        return;
    }
    if let Some(m) = m {
        let _ = to.send(Part::Failed(named(&h.name, &m), h.skip));
    }
}

/// Several inputs as one stream of rows. Each is read, unpacked and decoded by a thread,
/// several at the same time.
fn run_sources(
    job: &DecodeJob,
    io: &mut StageIo,
    sources: Vec<Source>,
    skipped: &Skipped,
    how: Together,
    cancel: &dyn Fn() -> bool,
) -> Status {
    let (prog, what) = (job.prog, &job.label);
    let fmt = job.fmt.clone();
    let in_order = Together { any: false, ..how };
    let keep = sources.len() <= crate::inputs::ALL_OPEN;
    let numbered: Vec<(usize, Source)> = sources.into_iter().enumerate().collect();
    let declared = job.declared.is_some();
    let required = job.schema_required;
    let begin = spread(numbered, in_order, move |(i, s), to| {
        let look = i < LOOKED_AT && (keep || !declared);
        let _ = to.send(head(s, &fmt, look, keep, required, declared));
    });
    let mut heads = Vec::new();
    match begin {
        Err(e) => return fail(prog, io, format!("{what}: {e}")),
        Ok(all) => {
            for h in all {
                if cancel() {
                    return Status::cancelled();
                }
                if h.first.is_empty()
                    && !h.skip
                    && let Some(m) = &h.failed
                {
                    // nothing was written yet
                    return fail(prog, io, format!("{what}: {}", named(&h.name, m)));
                }
                heads.push(h);
            }
        }
    }
    let mut read = read_by(job);
    let mut column = None;
    for h in &mut heads {
        if let Err(m) = h.reshape(read.as_deref(), &job.env) {
            return fail(prog, io, format!("{what}: {m}"));
        }
    }
    for (select, field) in unknown(&heads) {
        let _ = io.err().line(
            format!(
                "{prog}: note: {what}: no input of select '{select}' has the field {}: NULL there",
                quote_arg(&field)
            )
            .as_bytes(),
        );
    }
    let schema = match &job.declared {
        Some(d) => d.schema.clone(),
        None => {
            let mut all = match together(&heads, read.as_deref()) {
                Ok(a) => a,
                Err(m) => return fail(prog, io, format!("{what}: {m}")),
            };
            let asked = |f: &str| read.as_ref().is_some_and(|r| r.iter().any(|x| x == f));
            // a field of that name in the data is the data's
            if asked(SOURCE) && !all.iter().any(|(n, _)| n == SOURCE) {
                column = Some(all.len());
                all.push((SOURCE.into(), Some(LogicalType::StrOrBytes)));
            }
            for (n, _) in all.iter().filter(|(n, _)| asked(n) && n != SOURCE) {
                let without: Vec<&str> = heads
                    .iter()
                    // what a schema says is no surprise
                    .filter(|h| !h.first.is_empty() && h.declared.is_none())
                    .filter(|h| !h.fields.iter().any(|(m, _)| m == n))
                    .map(|h| h.name.as_str())
                    .collect();
                if let Some(one) = without.first() {
                    let more = match without.len() {
                        1 => String::new(),
                        k => format!(" and {} more", k - 1),
                    };
                    let _ = io.err().line(
                        format!(
                            "{prog}: note: {what}: field {} is not in the first records of \
                             {one}{more}: NULL there",
                            quote_arg(n)
                        )
                        .as_bytes(),
                    );
                }
            }
            schema_of(&all)
        }
    };
    if column.is_some()
        && let Some(r) = &mut read
    {
        // a later field of that name is not the column
        r.retain(|n| n != SOURCE);
    }
    let fit = Fit {
        declared: job.declared.clone(),
        follow: job.follow,
        schema: schema.clone(),
        read,
        infer_n: INFER,
    };
    let fmt = job.fmt.clone();
    let mut parts = match spread(heads, how, move |h, to| rows_of(h, &fmt, &fit, column, to)) {
        Ok(p) => p,
        Err(e) => return fail(prog, io, format!("{what}: {e}")),
    };
    let width = schema.fields.len();
    let (mut rows, mut count) = (Vec::new().into_iter(), 0);
    let mut next = |_: &mut StageIo| -> Next {
        loop {
            if count > 0 {
                count -= 1;
                return Next::Row(rows.by_ref().take(width).collect());
            }
            if cancel() {
                return Next::Cancelled;
            }
            match parts.next() {
                None => return Next::End,
                Some(Part::Rows(r, n)) => (rows, count) = (r.into_iter(), n),
                Some(Part::Failed(m, true)) => {
                    skipped.add(format!("{what}: {m} (the rest of it is skipped)"));
                }
                Some(Part::Failed(m, false)) => return Next::Fatal(format!("{what}: {m}")),
            }
        }
    };
    run_rows(job, io, &schema, Vec::new(), &mut next)
}

/// The applet's end of an input-side decode edge: its first read opens the gate
/// ([`DecodeJob::gate`]).
pub struct Gated {
    pub inner: Box<dyn gvnix_ports::InPort>,
    pub start: Option<std::sync::mpsc::Sender<()>>,
}

impl gvnix_ports::InPort for Gated {
    fn schema(&self) -> Option<Arc<Schema>> {
        self.inner.schema()
    }
    fn recv(&mut self) -> io::Result<Option<gvnix_core::Message>> {
        if let Some(s) = self.start.take() {
            let _ = s.send(());
        }
        self.inner.recv()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_that_go_together() {
        use LogicalType as T;
        let yes = |_| true;
        let no = |_| false;
        assert_eq!(common(T::I64, T::F64, &no), Some(T::F64));
        assert_eq!(common(T::Bool, T::Bool, &no), Some(T::Bool));
        // text turns into a number if all of it is one, and a number never into text
        assert_eq!(common(T::StrOrBytes, T::I64, &yes), Some(T::I64));
        assert_eq!(
            common(T::I64, T::StrOrBytes, &|t| t == T::F64),
            Some(T::F64)
        );
        assert_eq!(common(T::I64, T::StrOrBytes, &no), None);
        assert_eq!(common(T::List, T::StrOrBytes, &yes), None);
        assert_eq!(common(T::Bool, T::I64, &yes), None);
    }
    use gvnix_core::Frame;

    #[test]
    fn in_values_parse() {
        assert_eq!(
            parse_in("jsonl").unwrap(),
            InSpec {
                fmt: "jsonl".into(),
                at: At::Auto
            }
        );
        assert_eq!(parse_in("csv,at=input").unwrap().at, At::Input);
        assert_eq!(parse_in("jsonl,at=output").unwrap().at, At::Output);
        assert!(
            parse_in("yaml")
                .unwrap_err()
                .contains("unknown input format 'yaml'")
        );
        assert!(parse_in("jsonl,at=middle").is_err());
        assert!(
            parse_in("jsonl,x=1")
                .unwrap_err()
                .contains("unknown option 'x=1'")
        );
    }

    fn rec(kv: &[(&str, Value)]) -> Record {
        kv.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    #[test]
    fn inference_names_types_and_text() {
        let s = infer(&[
            rec(&[("ts", Value::I64(1)), ("level", Value::Null)]),
            rec(&[
                ("ts", Value::F64(1.5)),
                ("level", Value::Str("E".into())),
                ("msg", Value::Str("m".into())),
            ]),
        ])
        .unwrap();
        assert_eq!(s.present_names(), ["ts", "level", "msg"]);
        assert_eq!(s.fields[0].ty, LogicalType::F64);
        assert_eq!(s.fields[1].ty, LogicalType::StrOrBytes);
        let t = infer(&[rec(&[
            ("line", Value::Str("a".into())),
            ("lineno", Value::I64(1)),
        ])])
        .unwrap();
        assert_eq!(t.id, Schema::text().id);
    }

    #[test]
    fn control_characters_in_names_are_refused() {
        let e = infer(&[rec(&[("a\u{1b}[31m", Value::I64(1))])]).unwrap_err();
        assert!(e.contains("control character"), "{e}");
        assert!(
            !e.contains('\u{1b}'),
            "the escape itself is never echoed: {e:?}"
        );
        assert!(infer(&[rec(&[("", Value::I64(1))])]).is_err());
    }

    // ---- api-0.38: following and stream restarts ----

    #[derive(Clone, Default)]
    struct Buf(Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Buf {
        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
        }
    }

    /// Runs a decode stage over these frames; returns (rows as JSONL, error lines, status).
    fn decode_frames(fmt: &str, follow: bool, frames: Vec<Frame>) -> (String, String, Status) {
        use gvnix_applet_api::{InputSource, OutputTarget};
        use gvnix_ports::OutPort;
        let (mut tx, rx) = gvnix_ports::InProc::pair(64);
        let mut seq = gvnix_core::Sequencer::new(gvnix_core::PortRef::new("out", 0));
        for f in frames {
            for m in seq.wrap(f) {
                tx.send(m).unwrap();
            }
        }
        for m in seq.wrap(Frame::Eos(Status::OK)) {
            tx.send(m).unwrap();
        }
        tx.close(Status::OK);
        let (out, err) = (Buf::default(), Buf::default());
        let w = |b: &Buf| OutputTarget::Writer {
            w: Box::new(b.clone()),
            eager: false,
            meta: None,
            probe: None,
            sigpipe: false,
        };
        let mut io = StageIo::wire(
            "tail",
            vec![("in".into(), InputSource::Port(Box::new(rx)))],
            w(&out),
            w(&err),
        );
        let mut job = DecodeJob {
            sources: None,
            prog: "tail",
            label: format!("--in {fmt}"),
            fmt: fmt.into(),
            query: None,
            emit: Some("jsonl".into()),
            env: gvnix_sql::Env::new(0),
            declared: None,
            schema_required: false,
            gate: None,
            routes: None,
            follow,
        };
        let st = run_decode(&mut job, &mut io, &|| false);
        let st = Status::worst(io.status(), st);
        let _ = io.finish_out(st);
        drop(io);
        (out.text(), err.text(), st)
    }

    fn bytes(b: &[u8]) -> Frame {
        Frame::Bytes(bytes::Bytes::copy_from_slice(b))
    }

    #[test]
    fn following_jsonl_reports_bad_lines_and_resyncs_at_a_restart() {
        let (out, err, st) = decode_frames(
            "jsonl",
            true,
            vec![
                bytes(b"{\"a\":1}\n{\"a\":"),
                Frame::Boundary,
                bytes(b"{\"a\":3}\nnot json\n{\"a\":4}\n"),
            ],
        );
        assert_eq!(out, "{\"a\":1}\n{\"a\":3}\n{\"a\":4}\n");
        let lines: Vec<&str> = err.lines().collect();
        assert_eq!(lines.len(), 2, "{err}");
        assert!(
            lines[0].contains("cut short where the input restarted"),
            "{err}"
        );
        assert!(lines[1].starts_with("tail: --in jsonl: line "), "{err}");
        assert_eq!(st, Status::code(1));
    }

    #[test]
    fn following_fixes_the_fields_from_the_first_record() {
        let (out, err, _) = decode_frames(
            "jsonl",
            true,
            vec![bytes(b"{\"a\":1}\n{\"a\":2,\"b\":5}\n{\"a\":3}\n")],
        );
        assert_eq!(out, "{\"a\":1}\n{\"a\":3}\n");
        assert!(
            err.contains("field ‘b’ first appears here (the fields of a followed input are those of its first record"),
            "{err}"
        );
    }

    #[test]
    fn without_following_a_bad_line_still_stops_the_stage() {
        let (out, err, st) = decode_frames(
            "jsonl",
            false,
            vec![bytes(b"{\"a\":1}\nnot json\n{\"a\":3}\n")],
        );
        assert_eq!(out, "{\"a\":1}\n");
        assert_eq!(err.lines().count(), 1, "{err}");
        assert_eq!(st, Status::code(1));
        // a restart is honoured in any case: the cut record is dropped, the rest decoded
        let (out, err, _) = decode_frames(
            "jsonl",
            false,
            vec![
                bytes(b"{\"a\":1}\n{\"a"),
                Frame::Boundary,
                bytes(b"{\"a\":2}\n"),
            ],
        );
        assert_eq!(out, "{\"a\":1}\n{\"a\":2}\n");
        assert!(err.contains("cut short"), "{err}");
    }

    #[test]
    fn following_msgpack_skips_to_the_next_restart_after_a_bad_record() {
        // {"a":1}, then a byte that starts no msgpack value, then garbage; after the restart
        // a clean {"a":2}
        let (out, err, _) = decode_frames(
            "msgpack",
            true,
            vec![
                bytes(&[0x81, 0xa1, b'a', 0x01, 0xc1, 0x81, 0xa1]),
                bytes(&[b'a', 0x07]),
                Frame::Boundary,
                bytes(&[0x81, 0xa1, b'a', 0x02]),
            ],
        );
        assert_eq!(out, "{\"a\":1}\n{\"a\":2}\n");
        assert_eq!(err.lines().count(), 1, "{err}");
        assert!(err.contains("skipped"), "{err}");
    }

    #[test]
    fn a_restart_between_whole_records_is_silent_and_csv_reads_its_new_header() {
        let (out, err, st) = decode_frames(
            "csv",
            false,
            vec![bytes(b"a,b\n1,2\n"), Frame::Boundary, bytes(b"a,b\n3,4\n")],
        );
        // CSV fields are text
        assert_eq!(
            out, "{\"a\":\"1\",\"b\":\"2\"}\n{\"a\":\"3\",\"b\":\"4\"}\n",
            "{err}"
        );
        assert_eq!((err.as_str(), st), ("", Status::OK));
    }
}
