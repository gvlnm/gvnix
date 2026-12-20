//! Spill edges (C4.8, 02 §2.4): an in-process edge whose `send` never blocks. Messages queue
//! in memory up to a byte limit; past it they are encoded to an unlinked temporary file in
//! the spill directory and read back in order. The planner puts one on every edge into a
//! multi-input stage that lies on a fan-out that joins up again (a diamond), so a reader that
//! drains one input first cannot stall the fan-out stage and deadlock the graph.
//!
//! Order is FIFO across both stores: while anything is on disk, new messages go to disk too,
//! and the reader takes memory first (everything there is older than everything on disk).
//! The file is truncated whenever the reader catches up, and it has no name, so nothing is
//! left behind if the process dies.

use crate::{InPort, OutPort, SendError};
use bytes::Bytes;
use gvnix_core::{
    Batch, Envelope, ErrRecord, Frame, Message, PortRef, Schema, SchemaRef, Status, Value,
};
use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// Where and when an edge spills.
#[derive(Clone, Debug)]
pub struct SpillConfig {
    /// Directory for the (unnamed) spill file: `ctx.tmp_dir()`.
    pub dir: PathBuf,
    /// Bytes held in memory before messages go to disk.
    pub mem_limit: usize,
}

impl SpillConfig {
    /// The default in-memory share of one spill edge.
    pub const DEFAULT_MEM: usize = 4 << 20;

    pub fn new(dir: PathBuf) -> SpillConfig {
        SpillConfig {
            dir,
            mem_limit: SpillConfig::DEFAULT_MEM,
        }
    }
}

/// What one spill edge did, for `--dry-run --stats` style reporting and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpillStats {
    /// Messages that went to disk.
    pub spilled_msgs: u64,
    /// Bytes written to the spill file in all.
    pub spilled_bytes: u64,
    /// The largest the file got.
    pub peak_file: u64,
    /// The most bytes held in memory at once.
    pub peak_mem: usize,
}

/// Bytes the encoder buffers before one write to the file.
const WRITE_CHUNK: usize = 256 << 10;
/// Bytes the reader takes from the file at once.
const READ_CHUNK: usize = 1 << 20;

struct State {
    mem: VecDeque<(Message, usize)>,
    mem_bytes: usize,
    file: Option<File>,
    /// File bytes written so far (the encoder's buffer `wbuf` comes after them).
    wpos: u64,
    /// File bytes moved into `rbuf` so far.
    rpos: u64,
    wbuf: Vec<u8>,
    rbuf: Vec<u8>,
    rstart: usize,
    /// Messages on disk (in the file, `wbuf` or `rbuf`) not yet read.
    on_disk: u64,
    /// Schemas and port names stay in memory; the file refers to them by index.
    schemas: Vec<(Arc<Schema>, SchemaRef)>,
    ports: Vec<PortRef>,
    closed: bool,
    reader_gone: bool,
    stats: SpillStats,
}

struct Shared {
    st: Mutex<State>,
    cv: Condvar,
    cfg: SpillConfig,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// A spill edge: the sending and receiving halves.
pub fn spill_pair(cfg: SpillConfig) -> (SpillOut, SpillIn) {
    let shared = Arc::new(Shared {
        st: Mutex::new(State {
            mem: VecDeque::new(),
            mem_bytes: 0,
            file: None,
            wpos: 0,
            rpos: 0,
            wbuf: Vec::new(),
            rbuf: Vec::new(),
            rstart: 0,
            on_disk: 0,
            schemas: Vec::new(),
            ports: Vec::new(),
            closed: false,
            reader_gone: false,
            stats: SpillStats::default(),
        }),
        cv: Condvar::new(),
        cfg,
    });
    (
        SpillOut {
            sh: shared.clone(),
            done: false,
        },
        SpillIn {
            sh: shared,
            schema: None,
        },
    )
}

/// Sending half of a spill edge. `send` blocks only for the disk write itself.
pub struct SpillOut {
    sh: Arc<Shared>,
    done: bool,
}

impl std::fmt::Debug for SpillOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SpillOut")
    }
}

impl SpillOut {
    pub fn stats(&self) -> SpillStats {
        self.sh.lock().stats
    }

    fn end(&mut self) {
        if !self.done {
            self.done = true;
            self.sh.lock().closed = true;
            self.sh.cv.notify_all();
        }
    }
}

impl OutPort for SpillOut {
    fn send(&mut self, m: Message) -> Result<(), SendError> {
        if self.done {
            return Err(SendError::Closed);
        }
        let size = approx_size(&m);
        let mut st = self.sh.lock();
        if st.reader_gone {
            return Err(SendError::Closed);
        }
        if st.on_disk == 0 && (st.mem.is_empty() || st.mem_bytes + size <= self.sh.cfg.mem_limit) {
            st.mem_bytes += size;
            st.stats.peak_mem = st.stats.peak_mem.max(st.mem_bytes);
            st.mem.push_back((m, size));
        } else {
            to_disk(&mut st, &self.sh.cfg, &m).map_err(SendError::Io)?;
        }
        drop(st);
        self.sh.cv.notify_one();
        Ok(())
    }

    fn close(&mut self, _st: Status) {
        self.end();
    }

    fn reader_gone(&self) -> bool {
        self.sh.lock().reader_gone
    }
}

impl Drop for SpillOut {
    fn drop(&mut self) {
        self.end();
    }
}

/// Receiving half of a spill edge.
pub struct SpillIn {
    sh: Arc<Shared>,
    schema: Option<Arc<Schema>>,
}

impl std::fmt::Debug for SpillIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SpillIn")
    }
}

impl SpillIn {
    pub fn stats(&self) -> SpillStats {
        self.sh.lock().stats
    }
}

impl InPort for SpillIn {
    fn schema(&self) -> Option<Arc<Schema>> {
        self.schema.clone()
    }

    fn would_block(&self) -> bool {
        let st = self.sh.lock();
        st.mem.is_empty() && st.on_disk == 0 && !st.closed
    }

    fn recv(&mut self) -> io::Result<Option<Message>> {
        let mut st = self.sh.lock();
        loop {
            if let Some((m, size)) = st.mem.pop_front() {
                st.mem_bytes -= size;
                drop(st);
                return Ok(Some(self.seen(m)));
            }
            if st.on_disk > 0 {
                let m = from_disk(&mut st)?;
                drop(st);
                return Ok(Some(self.seen(m)));
            }
            if st.closed {
                return Ok(None);
            }
            st = self.sh.cv.wait(st).unwrap_or_else(|p| p.into_inner());
        }
    }
}

impl SpillIn {
    fn seen(&mut self, m: Message) -> Message {
        if let Frame::SchemaAnnounce(s) = &m.body {
            self.schema = Some(s.clone());
        }
        m
    }
}

impl Drop for SpillIn {
    fn drop(&mut self) {
        let mut st = self.sh.lock();
        st.reader_gone = true;
        st.mem.clear();
        st.mem_bytes = 0;
        st.wbuf = Vec::new();
        st.rbuf = Vec::new();
        st.file = None;
    }
}

/// Roughly the heap a message holds (enough to bound memory, not exact).
fn approx_size(m: &Message) -> usize {
    64 + match &m.body {
        Frame::Bytes(b) => b.len(),
        Frame::Batch(b) => b
            .rows
            .iter()
            .map(|r| 24 + r.iter().map(value_size).sum::<usize>())
            .sum(),
        Frame::Err(e) => 128 + e.message.len(),
        Frame::SchemaAnnounce(_) | Frame::Eos(_) | Frame::Boundary => 0,
    }
}

fn value_size(v: &Value) -> usize {
    std::mem::size_of::<Value>()
        + match v {
            Value::Str(s) => s.len(),
            Value::Bytes(b) => b.len(),
            Value::List(l) => l.iter().map(value_size).sum(),
            Value::Map(m) => m.iter().map(|(_, v)| 8 + value_size(v)).sum(),
            _ => 0,
        }
}

fn to_disk(st: &mut State, cfg: &SpillConfig, m: &Message) -> io::Result<()> {
    if st.file.is_none() {
        st.file = Some(tempfile::tempfile_in(&cfg.dir).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("spill file in {}: {e}", cfg.dir.display()),
            )
        })?);
    }
    let start = st.wbuf.len();
    st.wbuf.extend_from_slice(&[0; 4]);
    let mut body = std::mem::take(&mut st.wbuf);
    encode(st, m, &mut body);
    let len = (body.len() - start - 4) as u32;
    body[start..start + 4].copy_from_slice(&len.to_le_bytes());
    st.stats.spilled_bytes += u64::from(len) + 4;
    st.stats.spilled_msgs += 1;
    st.wbuf = body;
    st.on_disk += 1;
    if st.wbuf.len() >= WRITE_CHUNK {
        flush(st)?;
    }
    Ok(())
}

fn flush(st: &mut State) -> io::Result<()> {
    if st.wbuf.is_empty() {
        return Ok(());
    }
    // every access is under the edge's lock, so seeking the one descriptor is safe
    if let Some(mut f) = st.file.as_ref() {
        f.seek(SeekFrom::Start(st.wpos))?;
        f.write_all(&st.wbuf)?;
    }
    st.wpos += st.wbuf.len() as u64;
    st.stats.peak_file = st.stats.peak_file.max(st.wpos);
    st.wbuf.clear();
    Ok(())
}

fn from_disk(st: &mut State) -> io::Result<Message> {
    loop {
        let avail = &st.rbuf[st.rstart..];
        if avail.len() >= 4 {
            let len = u32::from_le_bytes([avail[0], avail[1], avail[2], avail[3]]) as usize;
            if avail.len() >= 4 + len {
                let body = st.rstart + 4..st.rstart + 4 + len;
                st.rstart = body.end;
                let rec = std::mem::take(&mut st.rbuf);
                let m = Dec { b: &rec[body], st }.message();
                st.rbuf = rec;
                st.on_disk -= 1;
                if st.on_disk == 0 {
                    // caught up: forget the file's contents (it keeps its descriptor)
                    st.rbuf.clear();
                    st.rstart = 0;
                    st.wbuf.clear();
                    st.wpos = 0;
                    st.rpos = 0;
                    if let Some(f) = &st.file {
                        f.set_len(0)?;
                    }
                }
                return m;
            }
        }
        // compact, then take more: from the file, or straight from the encoder's buffer
        st.rbuf.drain(..st.rstart);
        st.rstart = 0;
        if st.rpos < st.wpos {
            let n = ((st.wpos - st.rpos) as usize).min(READ_CHUNK);
            let old = st.rbuf.len();
            st.rbuf.resize(old + n, 0);
            if let Some(mut f) = st.file.as_ref() {
                f.seek(SeekFrom::Start(st.rpos))?;
                f.read_exact(&mut st.rbuf[old..])?;
            }
            st.rpos += n as u64;
        } else if !st.wbuf.is_empty() {
            // the reader is at the end of the file: these bytes need not touch the disk
            let mut w = std::mem::take(&mut st.wbuf);
            st.rbuf.extend_from_slice(&w);
            w.clear();
            st.wbuf = w;
        } else {
            return Err(io::Error::other("spill file ended early"));
        }
    }
}

// ---- encoding: little-endian, tag bytes; schemas and port names by index ----

fn put_u64(out: &mut Vec<u8>, n: u64) {
    out.extend_from_slice(&n.to_le_bytes());
}

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    put_u64(out, b.len() as u64);
    out.extend_from_slice(b);
}

fn schema_index(st: &mut State, s: &Arc<Schema>) -> u64 {
    if let Some(i) = st
        .schemas
        .iter()
        .rposition(|(a, _)| Arc::ptr_eq(a, s) || **a == **s)
    {
        return i as u64;
    }
    st.schemas.push((s.clone(), SchemaRef::of(s)));
    (st.schemas.len() - 1) as u64
}

fn encode(st: &mut State, m: &Message, out: &mut Vec<u8>) {
    let port = match st.ports.iter().position(|p| *p == m.env.port) {
        Some(i) => i,
        None => {
            st.ports.push(m.env.port.clone());
            st.ports.len() - 1
        }
    };
    put_u64(out, port as u64);
    put_u64(out, m.env.seq);
    out.extend_from_slice(&m.env.flags.to_le_bytes());
    // the envelope's schema key is recomputed from the schema it names
    match (&m.env.schema, &m.body) {
        (Some(_), Frame::Batch(b)) => {
            out.push(1);
            let i = schema_index(st, &b.schema);
            put_u64(out, i);
        }
        (Some(r), Frame::SchemaAnnounce(s)) => {
            out.push(2);
            let i = schema_index(st, s);
            st.schemas[i as usize].1 = r.clone();
            put_u64(out, i);
        }
        _ => out.push(0),
    }
    match &m.body {
        Frame::SchemaAnnounce(s) => {
            out.push(0);
            let i = schema_index(st, s);
            put_u64(out, i);
        }
        Frame::Batch(b) => {
            out.push(1);
            let i = schema_index(st, &b.schema);
            put_u64(out, i);
            put_u64(out, b.rows.len() as u64);
            for r in &b.rows {
                put_u64(out, r.len() as u64);
                for v in r {
                    put_value(out, v);
                }
            }
            match &b.sel {
                None => out.push(0),
                Some(s) => {
                    out.push(1);
                    put_u64(out, s.len() as u64);
                    for i in s.iter() {
                        out.extend_from_slice(&i.to_le_bytes());
                    }
                }
            }
        }
        Frame::Bytes(b) => {
            out.push(2);
            put_bytes(out, b);
        }
        Frame::Err(e) => {
            out.push(3);
            put_bytes(out, e.applet.as_bytes());
            put_opt_value(out, e.path.as_ref());
            put_opt_value(out, e.errno.as_deref().map(Value::from).as_ref());
            put_opt_value(out, e.code.map(Value::I64).as_ref());
            put_bytes(out, e.message.as_bytes());
            put_opt_value(out, e.lineno.map(Value::U64).as_ref());
        }
        Frame::Eos(s) => {
            out.push(4);
            out.push(s.as_u8());
        }
        Frame::Boundary => out.push(5),
    }
}

fn put_opt_value(out: &mut Vec<u8>, v: Option<&Value>) {
    match v {
        None => out.push(0),
        Some(v) => {
            out.push(1);
            put_value(out, v);
        }
    }
}

fn put_value(out: &mut Vec<u8>, v: &Value) {
    match v {
        Value::Absent => out.push(0),
        Value::Null => out.push(1),
        Value::Bool(b) => out.extend_from_slice(&[2, u8::from(*b)]),
        Value::I64(n) => {
            out.push(3);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::U64(n) => {
            out.push(4);
            put_u64(out, *n);
        }
        Value::F64(x) => {
            out.push(5);
            out.extend_from_slice(&x.to_bits().to_le_bytes());
        }
        Value::Str(s) => {
            out.push(6);
            put_bytes(out, s.as_bytes());
        }
        Value::Bytes(b) => {
            out.push(7);
            put_bytes(out, b);
        }
        Value::Time(n) => {
            out.push(8);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::Dur(n) => {
            out.push(9);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::List(l) => {
            out.push(10);
            put_u64(out, l.len() as u64);
            for x in l {
                put_value(out, x);
            }
        }
        Value::Map(m) => {
            out.push(11);
            put_u64(out, m.len() as u64);
            for (k, x) in m {
                out.extend_from_slice(&k.to_le_bytes());
                put_value(out, x);
            }
        }
    }
}

struct Dec<'a> {
    b: &'a [u8],
    st: &'a State,
}

fn corrupt() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "spill file is corrupt")
}

impl Dec<'_> {
    fn take(&mut self, n: usize) -> io::Result<&[u8]> {
        if self.b.len() < n {
            return Err(corrupt());
        }
        let (h, t) = self.b.split_at(n);
        self.b = t;
        Ok(h)
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn arr<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut a = [0; N];
        a.copy_from_slice(self.take(N)?);
        Ok(a)
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.arr()?))
    }
    fn len(&mut self) -> io::Result<usize> {
        let n = self.u64()? as usize;
        // every element takes at least one byte: a bad count cannot reserve huge memory
        if n > self.b.len() {
            return Err(corrupt());
        }
        Ok(n)
    }
    fn bytes(&mut self) -> io::Result<&[u8]> {
        let n = self.len()?;
        self.take(n)
    }
    fn string(&mut self) -> io::Result<String> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| corrupt())
    }
    fn schema(&mut self) -> io::Result<&(Arc<Schema>, SchemaRef)> {
        let i = self.u64()? as usize;
        self.st.schemas.get(i).ok_or_else(corrupt)
    }

    fn message(mut self) -> io::Result<Message> {
        let port = self
            .st
            .ports
            .get(self.u64()? as usize)
            .ok_or_else(corrupt)?
            .clone();
        let seq = self.u64()?;
        let flags = u16::from_le_bytes(self.arr()?);
        let schema = match self.u8()? {
            0 => None,
            1 | 2 => Some(self.schema()?.1.clone()),
            _ => return Err(corrupt()),
        };
        let body = match self.u8()? {
            0 => Frame::SchemaAnnounce(self.schema()?.0.clone()),
            1 => {
                let s = self.schema()?.0.clone();
                let n = self.len()?;
                let mut rows = Vec::with_capacity(n);
                for _ in 0..n {
                    let k = self.len()?;
                    let mut r = Vec::with_capacity(k);
                    for _ in 0..k {
                        r.push(self.value()?);
                    }
                    rows.push(r);
                }
                let sel = match self.u8()? {
                    0 => None,
                    _ => {
                        let n = self.len()?;
                        let mut v = Vec::with_capacity(n);
                        for _ in 0..n {
                            v.push(u32::from_le_bytes(self.arr()?));
                        }
                        Some(v.into())
                    }
                };
                Frame::Batch(Batch {
                    schema: s,
                    rows,
                    sel,
                })
            }
            2 => Frame::Bytes(Bytes::copy_from_slice(self.bytes()?)),
            3 => {
                let applet = self.string()?;
                let path = self.opt_value()?;
                let errno = match self.opt_value()? {
                    Some(Value::Str(s)) => Some(s.to_string()),
                    None => None,
                    _ => return Err(corrupt()),
                };
                let code = match self.opt_value()? {
                    Some(Value::I64(n)) => Some(n),
                    None => None,
                    _ => return Err(corrupt()),
                };
                let message = self.string()?;
                let lineno = match self.opt_value()? {
                    Some(Value::U64(n)) => Some(n),
                    None => None,
                    _ => return Err(corrupt()),
                };
                Frame::Err(ErrRecord {
                    applet,
                    path,
                    errno,
                    code,
                    message,
                    lineno,
                })
            }
            4 => Frame::Eos(Status::code(self.u8()?)),
            5 => Frame::Boundary,
            _ => return Err(corrupt()),
        };
        Ok(Message {
            env: Envelope {
                port,
                schema,
                seq,
                flags,
            },
            body,
        })
    }

    fn opt_value(&mut self) -> io::Result<Option<Value>> {
        Ok(match self.u8()? {
            0 => None,
            _ => Some(self.value()?),
        })
    }

    fn value(&mut self) -> io::Result<Value> {
        Ok(match self.u8()? {
            0 => Value::Absent,
            1 => Value::Null,
            2 => Value::Bool(self.u8()? != 0),
            3 => Value::I64(i64::from_le_bytes(self.arr()?)),
            4 => Value::U64(self.u64()?),
            5 => Value::F64(f64::from_bits(self.u64()?)),
            6 => {
                let b = self.bytes()?;
                Value::Str(std::str::from_utf8(b).map_err(|_| corrupt())?.into())
            }
            7 => Value::Bytes(self.bytes()?.into()),
            8 => Value::Time(i64::from_le_bytes(self.arr()?)),
            9 => Value::Dur(i64::from_le_bytes(self.arr()?)),
            10 => {
                let n = self.len()?;
                let mut l = Vec::with_capacity(n);
                for _ in 0..n {
                    l.push(self.value()?);
                }
                Value::List(l)
            }
            11 => {
                let n = self.len()?;
                let mut m = Vec::with_capacity(n);
                for _ in 0..n {
                    let k = u32::from_le_bytes(self.arr()?);
                    m.push((k, self.value()?));
                }
                Value::Map(m)
            }
            _ => return Err(corrupt()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_core::Sequencer;

    fn cfg(dir: &std::path::Path, mem: usize) -> SpillConfig {
        SpillConfig {
            dir: dir.to_path_buf(),
            mem_limit: mem,
        }
    }

    fn rows_schema() -> Arc<Schema> {
        Schema::text()
    }

    #[test]
    fn fifo_across_memory_and_disk_with_every_frame_kind() {
        let dir = tempfile::tempdir().unwrap();
        let (mut tx, mut rx) = spill_pair(cfg(dir.path(), 300));
        let mut seq = Sequencer::new(PortRef::new("out", 0));
        let mut sent = Vec::new();
        for i in 0..200u64 {
            let body = match i % 5 {
                4 => Frame::Boundary,
                0 => Frame::Bytes(Bytes::from(format!("chunk {i}\n"))),
                1 => Frame::Batch(Batch::new(
                    rows_schema(),
                    vec![vec![Value::Str(format!("line {i}").into()), Value::U64(i)]],
                )),
                2 => Frame::Err(ErrRecord {
                    applet: "x".into(),
                    path: Some(Value::Bytes(vec![0xff, b'a'].into())),
                    errno: Some("ENOENT".into()),
                    code: Some(2),
                    message: format!("m {i}"),
                    lineno: Some(i),
                }),
                _ => Frame::Batch(Batch {
                    schema: rows_schema(),
                    rows: vec![
                        vec![
                            Value::List(vec![Value::F64(f64::NAN), Value::Null, Value::Absent]),
                            Value::Map(vec![(3, Value::Time(-5)), (9, Value::Dur(7))]),
                        ],
                        vec![Value::Bool(true), Value::I64(-1)],
                    ],
                    sel: Some(vec![1u32].into()),
                }),
            };
            for m in seq.wrap(body) {
                sent.push(m.clone());
                tx.send(m).unwrap();
            }
        }
        for m in seq.wrap(Frame::Eos(Status::code(3))) {
            sent.push(m.clone());
            tx.send(m).unwrap();
        }
        tx.close(Status::OK);
        let st = tx.stats();
        assert!(st.spilled_msgs > 150, "{st:?}");
        let mut got = Vec::new();
        while let Some(m) = rx.recv().unwrap() {
            got.push(m);
        }
        assert_eq!(got.len(), sent.len());
        for (g, s) in got.iter().zip(&sent) {
            // NaN != NaN: compare the encoding instead
            assert_eq!(format!("{g:?}"), format!("{s:?}"));
        }
        assert_eq!(rx.schema(), Some(rows_schema()));
    }

    #[test]
    fn interleaved_reads_return_to_memory_and_truncate() {
        let dir = tempfile::tempdir().unwrap();
        let (mut tx, mut rx) = spill_pair(cfg(dir.path(), 1000));
        let mut seq = Sequencer::new(PortRef::new("out", 0));
        let mut next = 0u64;
        let mut want = 0u64;
        for round in 0..20 {
            for _ in 0..(round * 7 % 50) {
                for m in seq.wrap(Frame::Bytes(Bytes::from(format!("{next:0200}")))) {
                    tx.send(m).unwrap();
                }
                next += 1;
            }
            for _ in 0..(round * 5 % 40) {
                if want == next {
                    break;
                }
                let m = rx.recv().unwrap().unwrap();
                let Frame::Bytes(b) = m.body else { panic!() };
                assert_eq!(b, format!("{want:0200}").as_bytes());
                want += 1;
            }
        }
        tx.close(Status::OK);
        while let Some(m) = rx.recv().unwrap() {
            let Frame::Bytes(b) = m.body else { panic!() };
            assert_eq!(b, format!("{want:0200}").as_bytes());
            want += 1;
        }
        assert_eq!(want, next);
        // the file has no name: the spill directory stays empty
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn reader_gone_closes_the_writer_and_send_never_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let (mut tx, rx) = spill_pair(cfg(dir.path(), 64));
        let mut seq = Sequencer::new(PortRef::new("out", 0));
        // far past any channel capacity, without a reader: nothing blocks
        for _ in 0..10_000 {
            for m in seq.wrap(Frame::Bytes(Bytes::from_static(b"0123456789"))) {
                tx.send(m).unwrap();
            }
        }
        drop(rx);
        let m = seq.wrap(Frame::Bytes(Bytes::from_static(b"x"))).remove(0);
        assert!(matches!(tx.send(m), Err(SendError::Closed)));
    }

    #[test]
    fn blocked_reader_wakes_on_send_and_on_close() {
        let dir = tempfile::tempdir().unwrap();
        let (mut tx, mut rx) = spill_pair(cfg(dir.path(), 1 << 20));
        let h = std::thread::spawn(move || {
            let mut n = 0;
            while rx.recv().unwrap().is_some() {
                n += 1;
            }
            n
        });
        let mut seq = Sequencer::new(PortRef::new("out", 0));
        for _ in 0..3 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            for m in seq.wrap(Frame::Bytes(Bytes::from_static(b"a"))) {
                tx.send(m).unwrap();
            }
        }
        drop(tx);
        assert_eq!(h.join().unwrap(), 3);
    }

    #[test]
    fn missing_spill_dir_is_an_error_not_a_hang() {
        let (mut tx, _rx) = spill_pair(cfg(std::path::Path::new("/nonexistent/gvnix"), 1));
        let mut seq = Sequencer::new(PortRef::new("out", 0));
        let mut r = Ok(());
        for _ in 0..3 {
            for m in seq.wrap(Frame::Bytes(Bytes::from_static(b"abc"))) {
                r = r.and(tx.send(m));
            }
        }
        match r {
            Err(SendError::Io(e)) => assert!(e.to_string().contains("/nonexistent/gvnix")),
            other => panic!("{other:?}"),
        }
    }
}
