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

use gvnix_applet_api::{Flow, Input, StageIo, TextFormatter, quote_arg};
use gvnix_core::{ErrRecord, FieldCost, FieldDef, LogicalType, Schema, SchemaId, Status, Value};
use gvnix_formats::Record;
use gvnix_plan::StageQuery;
use std::io::{self, BufRead, Read};
use std::sync::Arc;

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

/// The schema of the first records: `gvnix.text@1` when they are `{line[, lineno]}` (so a
/// text applet's own rows come back as text), else `gvnix.in@1` with every name seen, typed by
/// its first non-null value (an integer field that also holds a fraction is `F64`).
pub fn infer(recs: &[Record]) -> Result<Arc<Schema>, String> {
    let mut names: Vec<String> = Vec::new();
    let mut types: Vec<Option<LogicalType>> = Vec::new();
    for r in recs {
        for (k, v) in r {
            check_name(k)?;
            let i = match names.iter().position(|n| n == k) {
                Some(i) => i,
                None => {
                    names.push(k.clone());
                    types.push(None);
                    names.len() - 1
                }
            };
            match (types[i], type_of(v)) {
                (None, t) => types[i] = t,
                (Some(LogicalType::I64 | LogicalType::U64), Some(LogicalType::F64)) => {
                    types[i] = Some(LogicalType::F64)
                }
                _ => {}
            }
        }
    }
    let text = Schema::text();
    if names.iter().any(|n| n == "line") && names.iter().all(|n| n == "line" || n == "lineno") {
        return Ok(text);
    }
    let fields = names
        .iter()
        .zip(types)
        .map(|(n, t)| {
            FieldDef::new(
                n,
                t.unwrap_or(LogicalType::StrOrBytes),
                FieldCost::Free,
                "decoded by --in",
            )
        })
        .collect();
    Ok(Arc::new(Schema::new(
        SchemaId::new("gvnix.in", "1"),
        fields,
    )))
}

/// Runs a decode stage: bytes in, records decoded, rows out (through the stage's query
/// at `at=output`).
pub fn run_decode(job: &DecodeJob, io: &mut StageIo) -> Status {
    if let Some(g) = &job.gate
        && g.recv().is_err()
    {
        // the applet never read its input (it read FILE operands): nothing to decode
        return Status::OK;
    }
    let prog = job.prog;
    let what = job.label.clone();
    let Ok(mut dec) = gvnix_formats::decoder(&job.fmt) else {
        return fail(prog, io, format!("{what}: unknown format"));
    };
    // Decode until the field list is fixed (one record when following: rows must not
    // wait for a hundred log lines).
    let infer_n = if job.follow { 1 } else { INFER };
    let mut first: Vec<Record> = Vec::new();
    let mut n_rec = 0u64;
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
                Step::Rec(rec) => {
                    n_rec += 1;
                    first.push(rec);
                }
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
    let schema = match &job.declared {
        Some(d) => d.schema.clone(),
        None => match infer(&first) {
            Ok(s) => s,
            Err(m) => return fail(prog, io, format!("{what}: {m}")),
        },
    };
    // The plan over the decoded fields, now that they are known.
    let compiled = match &job.query {
        Some(q) => match q.compile(
            &schema,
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

    let mut stopped = false;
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
    let mut feed = |rec: Record,
                    n: u64,
                    out: &mut gvnix_applet_api::Output,
                    ports: &mut [gvnix_applet_api::Output]|
     -> Result<bool, String> {
        if let Some(d) = &job.declared {
            let row = d.fit(rec).map_err(|e| format!("{what}: record {n}: {e}"))?;
            return Ok(match &mut exec {
                Some(x) => x.push(row, &mut |r| put(out, ports, r)),
                None => put(out, ports, row),
            });
        }
        for (k, _) in &rec {
            if schema.field_id(k).is_none() {
                check_name(k).map_err(|m| format!("{what}: record {n}: {m}"))?;
                let from = if job.follow {
                    "the fields of a followed input are those of its first record; \
                     --schema @NAME fixes them"
                        .to_string()
                } else {
                    format!("the fields are taken from the first {infer_n} records")
                };
                return Err(format!(
                    "{what}: record {n}: field {} first appears here ({from})",
                    quote_arg(k)
                ));
            }
        }
        let row =
            gvnix_formats::fit(&schema, rec).map_err(|e| format!("{what}: record {n}: {e}"))?;
        Ok(match &mut exec {
            Some(x) => x.push(row, &mut |r| put(out, ports, r)),
            None => put(out, ports, row),
        })
    };
    let mut error = None;
    for (i, rec) in first.into_iter().enumerate() {
        let (_, out, ports) = io.route_split(0);
        match feed(rec, i as u64 + 1, out, ports) {
            Ok(true) => {}
            Ok(false) => {
                stopped = true;
                break;
            }
            // following: the record is reported, the stream goes on
            Err(m) if job.follow => {
                let _ = io.err_record(ErrRecord::new(prog, &m));
            }
            Err(m) => {
                error = Some(m);
                break;
            }
        }
    }
    if error.is_none() && !stopped {
        error = pending;
    }
    if more && !stopped && error.is_none() {
        loop {
            // about to wait for a slow producer (`tail -F x.jsonl --in jsonl,at=output`):
            // let out what is decoded
            if pos >= buf.len() && io.input(0).would_block() {
                let (_, out, ports) = io.route_split(0);
                if out.flush() == Flow::Stop {
                    break;
                }
                for p in ports.iter_mut() {
                    let _ = p.flush();
                }
            }
            match step(&mut dec, job, io.input(0), &mut buf, &mut pos) {
                Step::Rec(rec) => {
                    n_rec += 1;
                    let (_, out, ports) = io.route_split(0);
                    match feed(rec, n_rec, out, ports) {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(m) if job.follow => {
                            let _ = io.err_record(ErrRecord::new(prog, &m));
                        }
                        Err(m) => {
                            error = Some(m);
                            break;
                        }
                    }
                }
                Step::End => break,
                Step::Bad(m) => {
                    let _ = io.err_record(ErrRecord::new(prog, &m));
                }
                Step::Fatal(m) => {
                    error = Some(m);
                    break;
                }
            }
        }
    }

    if let Some(x) = &mut exec {
        let (_, out, ports) = io.route_split(0);
        x.finish(&mut |r| put(out, ports, r));
        if let Some(e) = x.take_error() {
            return crate::query::spill_failed(prog, &e, io);
        }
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
        let job = DecodeJob {
            prog: "tail",
            label: format!("--in {fmt}"),
            fmt: fmt.into(),
            query: None,
            emit: Some("jsonl".into()),
            env: gvnix_sql::Env::new(0),
            declared: None,
            gate: None,
            routes: None,
            follow,
        };
        let st = run_decode(&job, &mut io);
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
