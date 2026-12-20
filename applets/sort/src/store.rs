//! Where the lines wait to be given back in comparator order (owner's decision,
//! 2026-11-14): behind [`RunStore`], so another backend (a SQLite-shard store, later) can
//! be chosen in [`pick_store`] without touching the rest. Every store gives the same
//! output; only memory, disk and speed differ.
//!
//! - [`MemStore`]: everything in one buffer, sorted at the end (inputs known to fit).
//! - [`SpillStore`]: a bounded buffer; when full it is sorted into an unnamed temporary
//!   file (a run), which stays unnamed and open until it is merged; the runs wait in
//!   levels so their number — one descriptor each — stays bounded; at the end they are
//!   k-way merged, `--batch-size` at a time.
//!
//! Test hook: `GVNIX_TEST_SORT_SPILL=1` in the stage environment picks the spill store with
//! a 4 KiB buffer (unless `-S` is larger) and spills even the last buffer, so tiny inputs
//! go through runs and the merge.

use crate::args::SortArgs;
use crate::cmp::Cmp;
use crate::engine::{self, Buf, Fatal, LINE_COST, MemSource, Merger, SortedRun, TmpDirs, TmpFile};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::store::Backend;

/// Holds lines, then gives them back in comparator order.
pub trait RunStore<'a> {
    /// Adds one line (without its terminator).
    fn push(&mut self, line: &[u8]) -> Result<(), Fatal>;
    /// All the lines pushed, in comparator order (equal lines in input order with `-s`).
    fn finish(self: Box<Self>) -> Result<Box<dyn SortedRun + 'a>, Fatal>;
}

/// Everything in memory.
pub struct MemStore<'a> {
    buf: Buf,
    cmp: &'a Cmp,
    ctx: &'a RunCtx,
    eol: u8,
    threads: usize,
}

impl<'a> RunStore<'a> for MemStore<'a> {
    fn push(&mut self, line: &[u8]) -> Result<(), Fatal> {
        self.buf.push_line(line, self.eol);
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<Box<dyn SortedRun + 'a>, Fatal> {
        self.buf.sort(self.cmp, self.ctx, self.threads);
        Ok(Box::new(MemSource::new(
            std::mem::replace(&mut self.buf, Buf::new(0)),
            self.cmp,
        )))
    }
}

/// A bounded buffer, sorted runs in temporary files, a k-way merge.
pub struct SpillStore<'a> {
    buf: Buf,
    /// The runs that wait, in levels ([`engine::Levels`]): each one holds a descriptor,
    /// and a full level is merged away at once, so their number stays bounded.
    runs: engine::Levels<TmpFile>,
    cmp: &'a Cmp,
    ctx: &'a RunCtx,
    tmp: &'a mut TmpDirs,
    eol: u8,
    nmerge: usize,
    /// Spill the last buffer too (the test hook).
    force: bool,
    threads: usize,
}

impl<'a> RunStore<'a> for SpillStore<'a> {
    fn push(&mut self, line: &[u8]) -> Result<(), Fatal> {
        if !self.buf.fits(line.len() + 1) {
            engine::spill_run(
                &mut self.buf,
                self.cmp,
                self.tmp,
                &mut self.runs,
                self.ctx,
                self.threads,
            )?;
        }
        if self.buf.data.len() + line.len() + 1 > u32::MAX as usize {
            return Err(Fatal::Msg("memory exhausted".into(), None));
        }
        self.buf.push_line(line, self.eol);
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<Box<dyn SortedRun + 'a>, Fatal> {
        if self.runs.is_empty() && !self.force {
            self.buf.sort(self.cmp, self.ctx, self.threads);
            let buf = std::mem::replace(&mut self.buf, Buf::new(0));
            return Ok(Box::new(MemSource::new(buf, self.cmp)));
        }
        if !self.buf.is_empty() {
            engine::spill_run(
                &mut self.buf,
                self.cmp,
                self.tmp,
                &mut self.runs,
                self.ctx,
                self.threads,
            )?;
        }
        // free the buffer before merging
        self.buf = Buf::new(0);
        // what the levels left is at most the bound `merge_batch` set the batch by, all
        // of it open already; the final merge takes it oldest first, `k` at a time
        let runs = self.runs.into_runs();
        let runs = engine::reduce_runs(runs, self.nmerge, self.cmp, self.tmp, self.ctx)?;
        Ok(Box::new(Merger::new(engine::readers(runs)?, self.cmp)))
    }
}

/// GNU's thread count: `--parallel=N`, else the processors available, at most 8
/// (`DEFAULT_MAX_THREADS`); never more than the core allows ([`RunCtx::workers`],
/// `GVNIX_THREADS`). The output does not depend on it.
pub fn sort_threads(a: &SortArgs, ctx: &RunCtx) -> usize {
    a.parallel.unwrap_or(8).min(ctx.workers()).max(1)
}

/// The test hook that forces the spill path.
pub fn forced_spill(ctx: &RunCtx) -> bool {
    ctx.env("GVNIX_TEST_SORT_SPILL").is_some_and(|v| v == "1")
}

/// The size of the inputs, when all of them are regular files (`None` otherwise).
fn known_size(ctx: &RunCtx, files: &[OsString]) -> Option<u64> {
    let mut total = 0u64;
    for f in files {
        if f == "-" {
            return None;
        }
        let m = ctx.fs().metadata(Path::new(f), true).ok()?;
        if m.kind != FileKind::File {
            return None;
        }
        total = total.saturating_add(m.size);
    }
    Some(total)
}

/// How many runs this sort is expected to make, which is how deep the merge levels go
/// ([`crate::run::merge_batch`]): the input's bytes over the buffer, times four for what
/// a buffer holds besides the bytes (each line costs [`LINE_COST`] in the index, and a
/// line cannot be longer than what is left of the budget) and for a last partial buffer.
/// An unknown input (a pipe, a device) gets the worst case, which only lowers the batch.
fn expected_runs(size: Option<u64>, budget: usize) -> u64 {
    match size {
        Some(n) if budget > 0 => (n.saturating_mul(4) / budget as u64).saturating_add(16),
        _ => u64::MAX,
    }
}

/// Chooses the store: in memory when the inputs are regular files known to fit the
/// budget even as one-byte lines; otherwise the spill store (which stays in memory until
/// its buffer is full). The test hook forces spilling.
pub fn pick_store<'a>(
    a: &SortArgs,
    ctx: &'a RunCtx,
    cmp: &'a Cmp,
    tmp: &'a mut TmpDirs,
    files: &[OsString],
    budget: usize,
) -> Box<dyn RunStore<'a> + 'a> {
    let force = forced_spill(ctx);
    let threads = sort_threads(a, ctx);
    // F16 (0.1.5): `--store` / `GVNIX_STORE`
    let store = ctx.store_cfg();
    match store.backend {
        Backend::Sqlite if !force && cmp.encodable() => {
            let mut cfg = store.clone();
            if let Some(d) = a.tmp_dirs.first() {
                cfg.dir = std::path::PathBuf::from(d);
            }
            // a database that cannot be made is the spill store's problem to report too
            if let Ok(s) = gvnix_applet_api::store::ByteStore::new(cfg, None) {
                return Box::new(crate::sqlstore::SqliteStore::new(s, cmp));
            }
        }
        Backend::Memory if !force => {
            return Box::new(MemStore {
                buf: Buf::new(usize::MAX),
                cmp,
                ctx,
                eol: a.eol,
                threads,
            });
        }
        _ => {}
    }
    let size = known_size(ctx, files);
    if !force && let Some(n) = size {
        // worst case: every line is one byte plus its terminator
        let worst = n.saturating_mul(1 + LINE_COST as u64 / 2 + 1);
        if worst <= budget as u64 {
            return Box::new(MemStore {
                buf: Buf::new(usize::MAX),
                cmp,
                ctx,
                eol: a.eol,
                threads,
            });
        }
    }
    let budget = if force && a.buffer_bytes.is_none() && a.buffer_percent.is_none() {
        4096
    } else {
        budget
    };
    // the batch is chosen once, with the level count the runs this sort is expected to
    // make would need: see `crate::run::merge_batch`
    let nmerge = crate::run::merge_batch(a.nmerge, expected_runs(size, budget), ctx);
    Box::new(SpillStore {
        buf: Buf::new(budget),
        runs: engine::Levels::new(nmerge),
        cmp,
        ctx,
        tmp,
        eol: a.eol,
        nmerge,
        force,
        threads,
    })
}
