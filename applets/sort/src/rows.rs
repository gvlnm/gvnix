//! Structured input (`ls -l | sort -k size`): rows are sorted by the typed values of the
//! named fields and passed on with the same schema (spec card §4.1). Memory is bounded as
//! for text: rows are encoded into sorted runs in unnamed temporary files and merged.
//!
//! Fresh code (gvnix-only behaviour, no upstream counterpart).

use crate::args::SortArgs;
use crate::cmp::Cmp;
use crate::engine::{self, Fatal, TmpDirs, TmpFile};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{ReadHandle, render_value};
use std::cmp::Ordering;
use std::io::{self, Read, Write};

/// GNU's message for a key that is not a field position, where the input is text.
pub fn gnu_key_error(name: &str, utf8: bool) -> String {
    crate::keys::field_start_error(name.as_bytes(), utf8)
}

/// Whether this run reads text, in which case a `-k NAME` is not a field of any
/// schema: an operand or `--files0-from` names files, and a text edge renders bytes.
/// `run` asks it before it reads anything, because GNU makes this check inside its
/// option loop (`parse_field_count`, sort.c:4518), before the operand list of
/// `--files0-from` (:4663) and before any file is opened.
pub fn reads_text(a: &SortArgs, io: &mut StageIo) -> bool {
    let stdin_only = a.files0_from.is_none()
        && (a.files.is_empty() || (a.files.len() == 1 && a.files[0] == "-"));
    !stdin_only
        || !io
            .input(0)
            .schema()
            .is_some_and(|s| s.id != Schema::text().id)
}

/// The name of the first `-k` that is not a field position (for the message).
pub fn first_key_name(a: &SortArgs) -> String {
    a.keys
        .iter()
        .find_map(|k| k.field.clone())
        .unwrap_or_default()
}

/// Compares two values of a field: numbers by value, times and durations as numbers,
/// text with the key's options and the collation; unknown values after all others.
pub fn compare_values(a: &Value, b: &Value, key: &crate::keys::Key, cmp: &Cmp) -> Ordering {
    fn rank(v: &Value) -> u8 {
        match v {
            Value::Bool(_) => 0,
            Value::I64(_) | Value::U64(_) | Value::F64(_) => 1,
            Value::Time(_) => 2,
            Value::Dur(_) => 3,
            Value::Str(_) | Value::Bytes(_) => 4,
            Value::List(_) | Value::Map(_) => 5,
            Value::Absent | Value::Null => 6,
        }
    }
    let (ra, rb) = (rank(a), rank(b));
    if ra != rb {
        return ra.cmp(&rb);
    }
    match (a, b) {
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Time(x), Value::Time(y)) | (Value::Dur(x), Value::Dur(y)) => x.cmp(y),
        (Value::I64(x), Value::I64(y)) => x.cmp(y),
        (Value::U64(x), Value::U64(y)) => x.cmp(y),
        (Value::I64(x), Value::U64(y)) => i128::from(*x).cmp(&i128::from(*y)),
        (Value::U64(x), Value::I64(y)) => i128::from(*x).cmp(&i128::from(*y)),
        (x, y) if ra == 1 => as_f64(x).total_cmp(&as_f64(y)),
        (x, y) if ra == 4 => cmp.compare_key(
            x.as_bytes().unwrap_or(&[]),
            y.as_bytes().unwrap_or(&[]),
            key,
        ),
        (x, y) if ra == 5 => {
            let (mut p, mut q) = (Vec::new(), Vec::new());
            render_value(x, &mut p);
            render_value(y, &mut q);
            cmp.compare_key(&p, &q, key)
        }
        _ => Ordering::Equal,
    }
}

fn as_f64(v: &Value) -> f64 {
    match v {
        Value::I64(x) => *x as f64,
        Value::U64(x) => *x as f64,
        Value::F64(x) => *x,
        _ => 0.0,
    }
}

/// The keys as (field index, key), in order.
struct RowCmp<'c> {
    keys: Vec<(usize, &'c crate::keys::Key)>,
    cmp: &'c Cmp,
}

impl RowCmp<'_> {
    fn compare(&self, a: &[Value], b: &[Value]) -> Ordering {
        for (i, k) in &self.keys {
            let x = a.get(*i).unwrap_or(&Value::Absent);
            let y = b.get(*i).unwrap_or(&Value::Absent);
            let d = compare_values(x, y, k, self.cmp);
            if d != Ordering::Equal {
                return if k.reverse { d.reverse() } else { d };
            }
        }
        Ordering::Equal
    }
}

// ---- a compact encoding of rows for the runs ----

fn put_len(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&(n as u64).to_le_bytes());
}

fn encode_value(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Absent => out.push(0),
        Value::Null => out.push(1),
        Value::Bool(b) => out.extend_from_slice(&[2, u8::from(*b)]),
        Value::I64(x) => {
            out.push(3);
            out.extend_from_slice(&x.to_le_bytes());
        }
        Value::U64(x) => {
            out.push(4);
            out.extend_from_slice(&x.to_le_bytes());
        }
        Value::F64(x) => {
            out.push(5);
            out.extend_from_slice(&x.to_bits().to_le_bytes());
        }
        Value::Str(s) => {
            out.push(6);
            put_len(out, s.len());
            out.extend_from_slice(s.as_bytes());
        }
        Value::Bytes(b) => {
            out.push(7);
            put_len(out, b.len());
            out.extend_from_slice(b);
        }
        Value::Time(x) => {
            out.push(8);
            out.extend_from_slice(&x.to_le_bytes());
        }
        Value::Dur(x) => {
            out.push(9);
            out.extend_from_slice(&x.to_le_bytes());
        }
        Value::List(l) => {
            out.push(10);
            put_len(out, l.len());
            for x in l {
                encode_value(x, out);
            }
        }
        Value::Map(m) => {
            out.push(11);
            put_len(out, m.len());
            for (id, x) in m {
                out.extend_from_slice(&u64::from(*id).to_le_bytes());
                encode_value(x, out);
            }
        }
    }
}

struct Dec<'d> {
    b: &'d [u8],
    i: usize,
}

impl Dec<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.i..self.i.checked_add(n)?)?;
        self.i += n;
        Some(s)
    }
    fn u64(&mut self) -> Option<u64> {
        let s = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(s);
        Some(u64::from_le_bytes(a))
    }
    fn value(&mut self) -> Option<Value> {
        let tag = *self.take(1)?.first()?;
        Some(match tag {
            0 => Value::Absent,
            1 => Value::Null,
            2 => Value::Bool(self.take(1)?[0] != 0),
            3 => Value::I64(self.u64()? as i64),
            4 => Value::U64(self.u64()?),
            5 => Value::F64(f64::from_bits(self.u64()?)),
            6 => {
                let n = usize::try_from(self.u64()?).ok()?;
                Value::Str(std::str::from_utf8(self.take(n)?).ok()?.into())
            }
            7 => {
                let n = usize::try_from(self.u64()?).ok()?;
                Value::Bytes(self.take(n)?.into())
            }
            8 => Value::Time(self.u64()? as i64),
            9 => Value::Dur(self.u64()? as i64),
            10 => {
                let n = usize::try_from(self.u64()?).ok()?;
                let mut l = Vec::new();
                for _ in 0..n {
                    l.push(self.value()?);
                }
                Value::List(l)
            }
            11 => {
                let n = usize::try_from(self.u64()?).ok()?;
                let mut m = Vec::new();
                for _ in 0..n {
                    let id = FieldId::try_from(self.u64()?).ok()?;
                    m.push((id, self.value()?));
                }
                Value::Map(m)
            }
            _ => return None,
        })
    }
}

fn encode_row(r: &[Value], out: &mut Vec<u8>) {
    let start = out.len();
    out.extend_from_slice(&[0; 8]);
    put_len(out, r.len());
    for v in r {
        encode_value(v, out);
    }
    let n = (out.len() - start - 8) as u64;
    out[start..start + 8].copy_from_slice(&n.to_le_bytes());
}

/// The approximate memory a row takes.
fn row_cost(r: &[Value]) -> usize {
    fn cost(v: &Value) -> usize {
        24 + match v {
            Value::Str(s) => s.len(),
            Value::Bytes(b) => b.len(),
            Value::List(l) => l.iter().map(cost).sum(),
            Value::Map(m) => m.iter().map(|(_, x)| 8 + cost(x)).sum(),
            _ => 0,
        }
    }
    24 + r.iter().map(cost).sum::<usize>()
}

/// Reads encoded rows back from a run. Buffered (0.1.3): a record is two reads (its
/// length, its body), which unbuffered were two system calls per row, 28% of
/// `find | sort -k size` on 200 000 files.
struct RunRows {
    r: io::BufReader<ReadHandle>,
    cur: Option<Vec<Value>>,
    name: PathBuf,
}

impl RunRows {
    fn next(&mut self) -> Result<(), Fatal> {
        let bad = |name: &Path, e: io::Error| Fatal::Die {
            what: "read failed",
            file: name.as_os_str().to_os_string(),
            err: e,
        };
        let mut len = [0u8; 8];
        let mut got = 0;
        while got < 8 {
            match self.r.read(&mut len[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(bad(&self.name, e)),
            }
        }
        if got == 0 {
            self.cur = None;
            return Ok(());
        }
        let corrupt = || io::Error::new(io::ErrorKind::InvalidData, "corrupt temporary file");
        if got < 8 {
            return Err(bad(&self.name, corrupt()));
        }
        let n = usize::try_from(u64::from_le_bytes(len)).map_err(|_| bad(&self.name, corrupt()))?;
        let mut body = vec![0u8; n];
        self.r
            .read_exact(&mut body)
            .map_err(|e| bad(&self.name, e))?;
        let mut d = Dec { b: &body, i: 0 };
        let count = d.u64().ok_or_else(|| bad(&self.name, corrupt()))?;
        let mut row = Vec::with_capacity(usize::try_from(count).unwrap_or(0).min(1024));
        for _ in 0..count {
            row.push(d.value().ok_or_else(|| bad(&self.name, corrupt()))?);
        }
        self.cur = Some(row);
        Ok(())
    }
}

fn spill(
    rows: &mut Vec<Vec<Value>>,
    rc: &RowCmp<'_>,
    unique: bool,
    tmp: &mut TmpDirs,
    runs: &mut engine::Levels<TmpFile>,
    ctx: &RunCtx,
) -> Result<(), Fatal> {
    rows.sort_by(|a, b| rc.compare(a, b));
    let mut t = tmp.create(ctx)?;
    let mut w = t.writer()?;
    let mut buf = Vec::with_capacity(256 * 1024);
    let mut prev: Option<usize> = None;
    for (i, r) in rows.iter().enumerate() {
        if unique
            && let Some(p) = prev
            && rc.compare(&rows[p], r) == Ordering::Equal
        {
            continue;
        }
        prev = Some(i);
        encode_row(r, &mut buf);
        if buf.len() >= 256 * 1024 {
            w.write_all(&buf).map_err(|e| Fatal::Die {
                what: "write failed",
                file: t.name.clone().into_os_string(),
                err: e,
            })?;
            buf.clear();
        }
    }
    w.write_all(&buf).map_err(|e| Fatal::Die {
        what: "write failed",
        file: t.name.clone().into_os_string(),
        err: e,
    })?;
    drop(w);
    rows.clear();
    runs.push(t, &mut |batch| merge_runs(batch, rc, tmp, ctx))
}

/// Emits one row with the fields the output schema makes present.
fn emit(io: &mut StageIo, map: &[(FieldId, usize)], r: &[Value]) -> Flow {
    let mut b = io.out().row();
    for (out_id, in_i) in map {
        b = b.set(*out_id, r.get(*in_i).cloned().unwrap_or(Value::Null));
    }
    b.emit()
}

/// The rows mode's buffer without `-S` (bytes of `row_cost`). Measured on tree-200k
/// (`find --select path,size | sort -k size`): 49 MiB RSS at the text default (32 MiB), the
/// same wall time at 8 MiB.
pub const ROWS_DEFAULT_BUDGET: u64 = 8 << 20;

pub fn run_rows(a: &SortArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, Fatal> {
    let loc = crate::run::locale(ctx);
    if reads_text(a, io) {
        return Err(Fatal::Msg(
            gnu_key_error(&first_key_name(a), loc.utf8),
            None,
        ));
    }
    // The rows' schema is the one `describe` was given (the output keeps it); rows of any
    // other schema are the producer's side rows (`ls`'s headers and totals), which have no
    // place in a sorted stream and are dropped.
    let schema = io.out().schema().clone();
    let cmp = Cmp::from_args(a, |k| crate::run::env_string(ctx, k), None);
    let mut keys = Vec::new();
    for k in &a.keys {
        let Some(name) = &k.field else {
            return Err(Fatal::Msg(
                "a field position (-k N) cannot be combined with field names on rows".into(),
                None,
            ));
        };
        let Some(id) = schema.field_id(name) else {
            return Err(Fatal::Msg(
                format!("unknown field {}", quote_arg(name)),
                None,
            ));
        };
        keys.push((id as usize, k));
    }
    let rc = RowCmp { keys, cmp: &cmp };
    let map: Vec<(FieldId, usize)> = schema
        .present_names()
        .iter()
        .filter_map(|n| schema.field_id(n).map(|i| (i, i as usize)))
        .collect();

    let force = crate::store::forced_spill(ctx);
    let budget = if force {
        4096
    } else {
        let b = if a.buffer_bytes.is_none() && a.buffer_percent.is_none() {
            // rows cost more memory than lines (each value its own slot): without -S, the
            // query engine's default budget (api-0.72), which keeps `find | sort -k size`
            // within G10's bound of GNU's `find -printf | sort -n`
            ROWS_DEFAULT_BUDGET
        } else {
            crate::run::budget(a, ctx)
        };
        usize::try_from(b).unwrap_or(usize::MAX)
    };
    let tmp_dirs: Vec<PathBuf> = if a.tmp_dirs.is_empty() {
        vec![ctx.tmp_dir().to_path_buf()]
    } else {
        a.tmp_dirs.iter().map(PathBuf::from).collect()
    };
    let mut tmp = TmpDirs::new(tmp_dirs);
    // the rows of the input's schema, owned
    let mut pending: Vec<Vec<Value>> = Vec::new();
    let mut input_done = false;
    let mut next = |io: &mut StageIo| -> Result<Option<Vec<Value>>, Fatal> {
        if let Some(r) = pending.pop() {
            return Ok(Some(r));
        }
        if input_done {
            return Ok(None);
        }
        let input = io.input(0);
        let mut it = input.rows();
        // a batch at a time: the row iterator borrows the input
        for _ in 0..1024 {
            match it.next_row() {
                None => {
                    input_done = true;
                    break;
                }
                Some(Err(e)) => {
                    return Err(Fatal::Die {
                        what: "read failed",
                        file: "-".into(),
                        err: e,
                    });
                }
                Some(Ok(r)) => {
                    if r.schema().id == schema.id {
                        pending.push(r.values().to_vec());
                    }
                }
            }
        }
        pending.reverse();
        Ok(pending.pop())
    };
    let cell = std::cell::RefCell::new(io);
    let sorted = {
        let mut src = || next(&mut cell.borrow_mut());
        let mut sink = |r: Vec<Value>| -> Result<(), Fatal> {
            if emit(&mut cell.borrow_mut(), &map, &r) == Flow::Stop {
                return Err(Fatal::Stop);
            }
            Ok(())
        };
        sort_rows(
            &mut src, &rc, a.unique, budget, force, a.nmerge, &mut tmp, ctx, &mut sink,
        )
    };
    let io = cell.into_inner();
    sorted?;
    Ok(io.status())
}

/// Sorts rows from `next` into `out`: in memory up to `budget`, beyond it in sorted runs
/// (encoded in temporary files) merged k ways, earlier runs first on ties; with
/// `unique`, the first row of each equal run. `force` spills even the last buffer. The
/// runs are unnamed and open from the moment they are made and they wait in levels
/// ([`engine::Levels`]), `nmerge` of a full level at a time, so their number — a
/// descriptor each — is bounded instead of one per run; what is left is merged into the
/// output by [`engine::reduce_batches`] first, oldest first.
#[allow(clippy::too_many_arguments)]
fn sort_rows(
    next: &mut dyn FnMut() -> Result<Option<Vec<Value>>, Fatal>,
    rc: &RowCmp<'_>,
    unique: bool,
    budget: usize,
    force: bool,
    nmerge: usize,
    tmp: &mut TmpDirs,
    ctx: &RunCtx,
    out: &mut dyn FnMut(Vec<Value>) -> Result<(), Fatal>,
) -> Result<(), Fatal> {
    // the batch is what the open-file limit allows for the levels the runs wait in; how
    // many runs a pipeline makes is not known ahead, so the worst case is used and the
    // batch is only ever smaller than it could be
    let k = crate::run::merge_batch(nmerge, u64::MAX, ctx);
    let mut runs = engine::Levels::new(k);
    let mut rows: Vec<Vec<Value>> = Vec::new();
    let mut used = 0usize;
    let mut n = 0u64;
    while let Some(v) = next()? {
        let c = row_cost(&v);
        if !rows.is_empty() && used + c > budget {
            spill(&mut rows, rc, unique, tmp, &mut runs, ctx)?;
            used = 0;
        }
        used += c;
        rows.push(v);
        n += 1;
        if n % 4096 == 0 && ctx.cancelled() {
            return Err(Fatal::Cancelled);
        }
    }
    let mut prev: Option<Vec<Value>> = None;
    let mut put = |r: Vec<Value>| -> Result<(), Fatal> {
        if unique {
            if prev
                .as_ref()
                .is_some_and(|p| rc.compare(p, &r) == Ordering::Equal)
            {
                return Ok(());
            }
            prev = Some(r.clone());
        }
        out(r)
    };
    if runs.is_empty() && !force {
        rows.sort_by(|x, y| rc.compare(x, y));
        for r in rows {
            put(r)?;
        }
        return Ok(());
    }
    if !rows.is_empty() {
        spill(&mut rows, rc, unique, tmp, &mut runs, ctx)?;
    }
    // what the levels left, oldest first: merge `nmerge` of them at a time into new runs
    // until few enough remain to be merged into the output at once. Every run of them is
    // open already, so this only lowers the count.
    let mut merge = |batch: Vec<TmpFile>| merge_runs(batch, rc, tmp, ctx);
    let runs = engine::reduce_batches(runs.into_runs(), k, &mut merge)?;
    let mut srcs = open_runs(runs)?;
    merge_rows(&mut srcs, rc, ctx, put)
}

/// The runs of a merge, as sources: each one is read through the handle it has had since
/// it was made, with one small buffer per run, not their rows.
fn open_runs(runs: Vec<TmpFile>) -> Result<Vec<RunRows>, Fatal> {
    let mut srcs = Vec::with_capacity(runs.len());
    for mut t in runs {
        let r = t.reader()?; // the name is gone; the handle is the bytes
        let name = t.name.clone(); // it stays with the run: see `engine::readers`
        let mut s = RunRows {
            r: io::BufReader::with_capacity(64 << 10, r),
            cur: None,
            name,
        };
        s.next()?;
        srcs.push(s);
    }
    Ok(srcs)
}

/// The k-way merge: the smallest current row first, ties to the earlier run (which holds
/// earlier input, so `-s` holds); every row to `put`.
fn merge_rows(
    srcs: &mut [RunRows],
    rc: &RowCmp<'_>,
    ctx: &RunCtx,
    mut put: impl FnMut(Vec<Value>) -> Result<(), Fatal>,
) -> Result<(), Fatal> {
    let mut count = 0u64;
    loop {
        let mut best: Option<usize> = None;
        for (i, s) in srcs.iter().enumerate() {
            let Some(c) = &s.cur else { continue };
            match best {
                None => best = Some(i),
                Some(b) => {
                    if let Some(bc) = &srcs[b].cur
                        && rc.compare(c, bc) == Ordering::Less
                    {
                        best = Some(i);
                    }
                }
            }
        }
        let Some(b) = best else { break };
        let r = srcs[b].cur.take().unwrap_or_default();
        srcs[b].next()?;
        put(r)?;
        count += 1;
        if count % 4096 == 0 && ctx.cancelled() {
            return Err(Fatal::Cancelled);
        }
    }
    Ok(())
}

/// Merges a batch of runs into a new run. `unique` is not applied here: rows equal to a
/// neighbour are adjacent in the final merge as well, and that is where `put` drops them.
fn merge_runs(
    batch: Vec<TmpFile>,
    rc: &RowCmp<'_>,
    tmp: &mut TmpDirs,
    ctx: &RunCtx,
) -> Result<TmpFile, Fatal> {
    let mut t = tmp.create(ctx)?;
    let mut w = t.writer()?;
    let mut srcs = open_runs(batch)?;
    let mut buf = Vec::with_capacity(256 * 1024);
    let bad = |e: io::Error| Fatal::Die {
        what: "write failed",
        file: t.name.clone().into_os_string(),
        err: e,
    };
    merge_rows(&mut srcs, rc, ctx, |r| {
        encode_row(&r, &mut buf);
        if buf.len() >= 256 * 1024 {
            w.write_all(&buf).map_err(bad)?;
            buf.clear();
        }
        Ok(())
    })?;
    w.write_all(&buf).map_err(bad)?;
    drop(w);
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_trip() {
        let row = vec![
            Value::Absent,
            Value::Null,
            Value::Bool(true),
            Value::I64(-5),
            Value::U64(7),
            Value::F64(1.5),
            Value::Str("x".into()),
            Value::Bytes(vec![0xff, 0].into()),
            Value::Time(-3),
            Value::Dur(9),
            Value::List(vec![Value::U64(1), Value::Null]),
            Value::Map(vec![(2, Value::Str("m".into()))]),
        ];
        let mut b = Vec::new();
        encode_row(&row, &mut b);
        let mut d = Dec { b: &b[8..], i: 0 };
        let n = d.u64().unwrap();
        let back: Vec<Value> = (0..n).map(|_| d.value().unwrap()).collect();
        assert_eq!(back, row);
        assert!(row_cost(&row) > 0);
    }

    /// A test's scratch directory, removed when the test ends (the gate reports what
    /// tests leave in TMPDIR — same shape as `struct Scratch` in applets/rm/src/run.rs).
    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A fresh directory for one test's files, returned with its guard.
    fn scratch_dir(name: &str) -> (std::path::PathBuf, Scratch) {
        let d = std::env::temp_dir().join(format!("gvnix-sort-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("mkdir");
        (d.clone(), Scratch(d))
    }

    #[test]
    fn sorts_rows_in_memory_and_through_runs() {
        let a = crate::args::tests::p(&["-k", "size"]).unwrap();
        let c = Cmp::new(&a, Collation::bytes(), false, crate::cmp::Numeric::C, None);
        let rc = RowCmp {
            keys: vec![(1, &a.keys[0])],
            cmp: &c,
        };
        // the runs of this test go into its own directory, removed on Drop
        let (dir, _keep) = scratch_dir("rows");
        let ctx = RunCtx::new(dir.clone(), Default::default(), 0, Default::default());
        let input: Vec<Vec<Value>> = (0..500u64)
            .map(|i| {
                vec![
                    Value::Str(format!("r{i}").into()),
                    Value::U64((i * 7919) % 97),
                ]
            })
            .collect();
        for (budget, force, unique) in [
            (usize::MAX, false, false),
            (2000, false, false),
            (usize::MAX, true, false),
            (2000, false, true),
            (usize::MAX, false, true),
        ] {
            let mut it = input.clone().into_iter();
            let mut next = || Ok(it.next());
            let mut got: Vec<Vec<Value>> = Vec::new();
            let mut out = |r: Vec<Value>| {
                got.push(r);
                Ok(())
            };
            let mut tmp = TmpDirs::new(vec![dir.clone()]);
            // a batch of 2: with more rows than that in a 0 budget, the runs are merged
            // through further runs, which is what the output must not depend on
            sort_rows(
                &mut next, &rc, unique, budget, force, 2, &mut tmp, &ctx, &mut out,
            )
            .unwrap();
            let mut want = input.clone();
            want.sort_by(|x, y| rc.compare(x, y));
            if unique {
                want.dedup_by(|x, y| rc.compare(x, y) == Ordering::Equal);
            }
            assert_eq!(got, want, "budget {budget} force {force} unique {unique}");
        }
    }

    #[test]
    fn typed_order() {
        let a = crate::args::tests::p(&["-k", "size"]).unwrap();
        let c = Cmp::new(&a, Collation::bytes(), false, crate::cmp::Numeric::C, None);
        let k = &a.keys[0];
        let lt = |x: Value, y: Value| assert_eq!(compare_values(&x, &y, k, &c), Ordering::Less);
        lt(Value::U64(9), Value::U64(10));
        lt(Value::I64(-1), Value::U64(0));
        lt(Value::F64(0.5), Value::U64(1));
        lt(Value::Str("a".into()), Value::Str("b".into()));
        lt(Value::U64(1), Value::Null);
        lt(Value::Time(1), Value::Time(2));
        lt(Value::Bool(false), Value::Bool(true));
        assert_eq!(
            gnu_key_error("size", true),
            "invalid number at field start: invalid count at start of ‘size’"
        );
    }
}
