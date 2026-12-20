//! Row operators for compiled queries. Rows are pushed through the chain; `Sort` and
//! `Aggregate` hold rows until the input ends, `Limit` says when no more input is wanted
//! (the stage then stops reading, and upstream sees a closed edge, never an error).
//!
//! `Sort`, `Aggregate` and `Distinct` hold state, within a memory budget ([`SpillCfg`],
//! api-0.72): past it, a sort writes sorted runs to temporary files and merges them at the
//! end; an aggregate stops making groups and sorts the rows of new groups to disk, to fold
//! them group by group at the end; a distinct does the same with rows it has not seen,
//! and gives them back in their arrival order. `ORDER BY … LIMIT k` keeps `k` rows, and a
//! sort followed by its projection stores only the projected columns.

use gvnix_store::{SortCmp, Sorter, StoreCfg as SpillCfg, StoreStats as SpillStats};

use gvnix_core::Value;
use gvnix_core::codec::row_mem_size;
use gvnix_sql::func::Distinct;
use gvnix_sql::value_ops::{Key, key};
use gvnix_sql::{Accumulator, AggFn, BExpr, Env};
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::Arc;

type AggSpec = (Arc<dyn AggFn>, Vec<BExpr>, bool);

/// One operator and its state.
#[derive(Clone)]
pub(crate) enum Op {
    Filter(BExpr),
    /// The expressions, and (api-0.75) when every one is a different plain field, those
    /// fields' positions: the projection then moves the values out of the row it owns
    /// instead of cloning them (`--select path,size`).
    Project(Vec<BExpr>, Option<Vec<usize>>),
    Sort {
        keys: Vec<(BExpr, bool, bool)>,
        /// The projection that follows the sort, evaluated before a row is stored, so the
        /// buffer holds only the columns the output has (api-0.72).
        proj: Option<Vec<BExpr>>,
        /// `LIMIT n OFFSET m` right after the sort: only the first `n + m` rows are kept.
        limit: Option<usize>,
        st: Option<Box<Sorter>>,
    },
    Limit {
        n: Option<u64>,
        offset: u64,
        seen: u64,
    },
    Distinct {
        seen: HashSet<Vec<Key>>,
        bytes: usize,
        /// Rows not seen before the budget ran out, keyed by (row, arrival number).
        spill: Option<Box<Sorter>>,
        seq: u64,
    },
    Aggregate {
        keys: Vec<BExpr>,
        aggs: Vec<AggSpec>,
        /// No `GROUP BY`: one row even for an empty input.
        whole: bool,
        index: HashMap<Vec<Key>, usize>,
        groups: Vec<Group>,
        bytes: usize,
        /// Rows of groups that did not fit: (group key, every aggregate's arguments).
        spill: Option<Box<Sorter>>,
    },
}

pub(crate) struct Group {
    key: Vec<Value>,
    accs: Vec<Box<dyn Accumulator>>,
}

impl Clone for Group {
    /// Only fresh (empty) state is ever cloned: `Compiled::exec` clones the op list.
    fn clone(&self) -> Group {
        Group {
            key: self.key.clone(),
            accs: Vec::new(),
        }
    }
}

impl Op {
    pub(crate) fn filter(b: BExpr) -> Op {
        Op::Filter(b)
    }
    pub(crate) fn project(exprs: Vec<BExpr>) -> Op {
        let moves = moves_of(&exprs);
        Op::Project(exprs, moves)
    }
    pub(crate) fn sort(
        keys: Vec<(BExpr, bool, bool)>,
        proj: Option<Vec<BExpr>>,
        limit: Option<usize>,
    ) -> Op {
        Op::Sort {
            keys,
            proj,
            limit,
            st: None,
        }
    }
    pub(crate) fn limit(n: Option<u64>, offset: u64) -> Op {
        Op::Limit { n, offset, seen: 0 }
    }
    pub(crate) fn distinct() -> Op {
        Op::Distinct {
            seen: HashSet::new(),
            bytes: 0,
            spill: None,
            seq: 0,
        }
    }
    pub(crate) fn aggregate(keys: Vec<BExpr>, aggs: Vec<AggSpec>, whole: bool) -> Op {
        Op::Aggregate {
            keys,
            aggs,
            whole,
            index: HashMap::new(),
            groups: Vec::new(),
            bytes: 0,
            spill: None,
        }
    }
}

/// `Some(positions)` when every expression is a plain field and no field appears twice.
fn moves_of(exprs: &[BExpr]) -> Option<Vec<usize>> {
    let mut v = Vec::with_capacity(exprs.len());
    for e in exprs {
        match e {
            BExpr::Field(id) if !v.contains(&(*id as usize)) => v.push(*id as usize),
            _ => return None,
        }
    }
    Some(v)
}

/// What the operators share while rows go through: the query's environment, the budget,
/// and the first I/O error (a full disk while spilling).
struct Cx<'a> {
    env: &'a Env,
    cfg: &'a SpillCfg,
    err: &'a mut Option<io::Error>,
}

impl Cx<'_> {
    /// Keeps the first error; `false` tells the caller to stop.
    fn ok(&mut self, r: io::Result<()>) -> bool {
        match r {
            Ok(()) => true,
            Err(e) => {
                if self.err.is_none() {
                    *self.err = Some(e);
                }
                false
            }
        }
    }
}

/// Pushes rows through operators. `sink` returns `false` when it wants no more rows.
pub struct Exec {
    ops: Vec<Op>,
    env: Env,
    cfg: SpillCfg,
    err: Option<io::Error>,
    done: bool,
}

impl std::fmt::Debug for Exec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Exec")
            .field("ops", &self.ops.len())
            .finish()
    }
}

impl Exec {
    pub(crate) fn new(ops: Vec<Op>, env: Env) -> Exec {
        Exec {
            ops,
            env,
            cfg: SpillCfg::default(),
            err: None,
            done: false,
        }
    }

    /// The memory budget and the directory for temporary files (api-0.72).
    pub fn with_spill(mut self, cfg: SpillCfg) -> Exec {
        self.cfg = cfg;
        self
    }

    /// Feeds one input row. Returns `false` when no more input is wanted (a `LIMIT` was
    /// reached, or an error: see [`Exec::take_error`]).
    pub fn push(&mut self, row: Vec<Value>, sink: &mut dyn FnMut(Vec<Value>) -> bool) -> bool {
        if self.done {
            return false;
        }
        let mut cx = Cx {
            env: &self.env,
            cfg: &self.cfg,
            err: &mut self.err,
        };
        let more = feed(&mut self.ops, row, &mut cx, sink);
        if !more {
            self.done = true;
        }
        more
    }

    /// The input ended: flushes sorts and aggregates.
    pub fn finish(&mut self, sink: &mut dyn FnMut(Vec<Value>) -> bool) {
        if self.err.is_some() {
            return;
        }
        let mut cx = Cx {
            env: &self.env,
            cfg: &self.cfg,
            err: &mut self.err,
        };
        finish(&mut self.ops, &mut cx, sink);
    }

    /// The I/O error that stopped the query (writing or reading a temporary file), if one
    /// did. The caller reports it; the rows already given out stand.
    pub fn take_error(&mut self) -> Option<io::Error> {
        self.err.take()
    }

    /// Whether a `Limit` has been reached (the rest of the input is not needed).
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// What the buffering operators wrote to disk, summed (tests, `--stats`).
    pub fn spill_stats(&self) -> SpillStats {
        let mut t = SpillStats::default();
        for op in &self.ops {
            let st = match op {
                Op::Sort { st, .. } => st.as_ref(),
                Op::Distinct { spill, .. } | Op::Aggregate { spill, .. } => spill.as_ref(),
                _ => None,
            };
            if let Some(s) = st {
                let s = s.stats();
                t.runs += s.runs;
                t.bytes += s.bytes;
                t.peak_mem = t.peak_mem.max(s.peak_mem);
            }
        }
        t
    }

    /// Whether rows pushed so far are held back until `finish` (a sort with a non-empty
    /// buffer, an aggregate, a distinct that spilled). A caller that interleaves rows of its
    /// own with the output (the query stage's side rows) must hold those back too, to keep
    /// them in order.
    pub fn holds(&self) -> bool {
        self.ops.iter().any(|op| match op {
            Op::Sort { st, .. } => st.as_ref().is_some_and(|s| !s.is_empty()),
            Op::Aggregate { groups, spill, .. } => {
                !groups.is_empty() || spill.as_ref().is_some_and(|s| !s.is_empty())
            }
            Op::Distinct { spill, .. } => spill.as_ref().is_some_and(|s| !s.is_empty()),
            _ => false,
        })
    }
}

fn feed(
    ops: &mut [Op],
    row: Vec<Value>,
    cx: &mut Cx<'_>,
    sink: &mut dyn FnMut(Vec<Value>) -> bool,
) -> bool {
    let Some((op, rest)) = ops.split_first_mut() else {
        return sink(row);
    };
    match op {
        Op::Filter(b) => {
            if b.test(&row, cx.env) {
                feed(rest, row, cx, sink)
            } else {
                true
            }
        }
        Op::Project(exprs, moves) => {
            let out = match moves {
                Some(ids) => {
                    let mut row = row;
                    ids.iter()
                        .map(|&i| row.get_mut(i).map(std::mem::take).unwrap_or(Value::Absent))
                        .collect()
                }
                None => exprs.iter().map(|e| e.eval(&row, cx.env)).collect(),
            };
            feed(rest, out, cx, sink)
        }
        Op::Sort {
            keys,
            proj,
            limit,
            st,
        } => {
            let k: Vec<Value> = keys.iter().map(|(e, ..)| e.eval(&row, cx.env)).collect();
            let p = match proj {
                Some(exprs) => exprs.iter().map(|e| e.eval(&row, cx.env)).collect(),
                None => row,
            };
            let s = st.get_or_insert_with(|| {
                let flags: Vec<(bool, bool)> = keys.iter().map(|(_, d, n)| (*d, *n)).collect();
                Box::new(Sorter::new(
                    SortCmp::Order(Arc::from(flags)),
                    cx.cfg.clone(),
                    *limit,
                ))
            });
            let r = s.push(k, p);
            cx.ok(r)
        }
        Op::Limit { n, offset, seen } => {
            *seen += 1;
            if *seen <= *offset {
                return true;
            }
            let taken = *seen - *offset;
            if n.is_some_and(|n| taken > n) {
                return false;
            }
            let more = feed(rest, row, cx, sink);
            more && n.is_none_or(|n| taken < n)
        }
        Op::Distinct {
            seen,
            bytes,
            spill,
            seq,
        } => {
            *seq += 1;
            let k: Vec<Key> = row.iter().map(key).collect();
            if seen.contains(&k) {
                return true;
            }
            if spill.is_none() && *bytes <= cx.cfg.mem {
                *bytes += row_mem_size(&row) * 2 + 64;
                seen.insert(k);
                return feed(rest, row, cx, sink);
            }
            // over budget: a row not seen so far waits on disk, with its arrival number
            let s = spill
                .get_or_insert_with(|| Box::new(Sorter::new(SortCmp::Keys, cx.cfg.clone(), None)));
            let mut kv = row;
            kv.push(Value::U64(*seq));
            let r = s.push(kv, Vec::new());
            cx.ok(r)
        }
        Op::Aggregate {
            keys,
            aggs,
            index,
            groups,
            bytes,
            spill,
            ..
        } => {
            let kv: Vec<Value> = keys.iter().map(|e| e.eval(&row, cx.env)).collect();
            let k: Vec<Key> = kv.iter().map(key).collect();
            let g = match index.get(&k) {
                Some(&i) => i,
                None if spill.is_none() && *bytes <= cx.cfg.mem => {
                    *bytes += row_mem_size(&kv) * 2 + 96 * (aggs.len() + 1);
                    groups.push(Group {
                        key: kv,
                        accs: new_accs(aggs),
                    });
                    index.insert(k, groups.len() - 1);
                    groups.len() - 1
                }
                None => {
                    // a new group past the budget: its rows go to disk, folded at the end
                    let args: Vec<Value> = aggs
                        .iter()
                        .flat_map(|(_, a, _)| a.iter().map(|e| e.eval(&row, cx.env)))
                        .collect();
                    let s = spill.get_or_insert_with(|| {
                        Box::new(Sorter::new(SortCmp::Keys, cx.cfg.clone(), None))
                    });
                    let r = s.push(kv, args);
                    return cx.ok(r);
                }
            };
            for ((_, args, _), acc) in aggs.iter().zip(groups[g].accs.iter_mut()) {
                let vals: Vec<Value> = args.iter().map(|a| a.eval(&row, cx.env)).collect();
                acc.add(&vals);
            }
            true
        }
    }
}

fn new_accs(aggs: &[AggSpec]) -> Vec<Box<dyn Accumulator>> {
    aggs.iter()
        .map(|(f, _, distinct)| {
            let a = f.start();
            if *distinct {
                Box::new(Distinct::new(a)) as Box<dyn Accumulator>
            } else {
                a
            }
        })
        .collect()
}

fn finish(ops: &mut [Op], cx: &mut Cx<'_>, sink: &mut dyn FnMut(Vec<Value>) -> bool) {
    let Some((op, rest)) = ops.split_first_mut() else {
        return;
    };
    match op {
        Op::Sort { st: Some(s), .. } => match s.finish() {
            Ok(merge) => {
                for e in merge {
                    match e {
                        Ok((_, row)) => {
                            if !feed(rest, row, cx, sink) {
                                break;
                            }
                        }
                        Err(e) => {
                            cx.ok(Err(e));
                            return;
                        }
                    }
                }
            }
            Err(e) => {
                cx.ok(Err(e));
                return;
            }
        },
        Op::Distinct { spill, .. } => {
            if let Some(s) = spill
                && !finish_distinct(s, rest, cx, sink)
            {
                return;
            }
        }
        Op::Aggregate {
            aggs,
            whole,
            groups,
            index,
            spill,
            ..
        } => {
            if groups.is_empty() && *whole && spill.is_none() {
                groups.push(Group {
                    key: vec![],
                    accs: new_accs(aggs),
                });
            }
            index.clear();
            let mut more = true;
            for mut g in std::mem::take(groups) {
                let mut row = g.key;
                row.extend(g.accs.iter_mut().map(|a| a.finish()));
                if !feed(rest, row, cx, sink) {
                    more = false;
                    break;
                }
            }
            if more
                && let Some(s) = spill
                && !finish_spilled_groups(s, aggs, rest, cx, sink)
            {
                return;
            }
        }
        _ => {}
    }
    if cx.err.is_none() {
        finish(rest, cx, sink);
    }
}

/// A group being folded from disk: its key values, its key, its accumulators.
type SpilledGroup = (Vec<Value>, Vec<Key>, Vec<Box<dyn Accumulator>>);

/// The groups that went to disk, in group-key order: each one's rows are folded through
/// fresh accumulators as the merge reaches them. Returns `false` on an error.
fn finish_spilled_groups(
    s: &mut Sorter,
    aggs: &[AggSpec],
    rest: &mut [Op],
    cx: &mut Cx<'_>,
    sink: &mut dyn FnMut(Vec<Value>) -> bool,
) -> bool {
    let merge = match s.finish() {
        Ok(m) => m,
        Err(e) => return cx.ok(Err(e)),
    };
    let widths: Vec<usize> = aggs.iter().map(|(_, a, _)| a.len()).collect();
    let mut cur: Option<SpilledGroup> = None;
    let emit = |g: SpilledGroup,
                rest: &mut [Op],
                cx: &mut Cx<'_>,
                sink: &mut dyn FnMut(Vec<Value>) -> bool| {
        let (mut row, _, mut accs) = g;
        row.extend(accs.iter_mut().map(|a| a.finish()));
        feed(rest, row, cx, sink)
    };
    for e in merge {
        let (kv, args) = match e {
            Ok(x) => x,
            Err(e) => return cx.ok(Err(e)),
        };
        let k: Vec<Key> = kv.iter().map(key).collect();
        if cur.as_ref().is_some_and(|(_, ck, _)| *ck != k) {
            let g = cur.take().unwrap_or_else(|| unreachable!());
            if !emit(g, rest, cx, sink) {
                return true;
            }
        }
        let g = cur.get_or_insert_with(|| (kv, k, new_accs(aggs)));
        let mut at = 0;
        for (acc, w) in g.2.iter_mut().zip(&widths) {
            acc.add(&args[at..at + w]);
            at += w;
        }
    }
    if let Some(g) = cur {
        emit(g, rest, cx, sink);
    }
    true
}

/// The rows a distinct put on disk: sorted by (row, arrival), the first of each kept, then
/// sorted back into arrival order — they all arrived after every row already given out.
fn finish_distinct(
    s: &mut Sorter,
    rest: &mut [Op],
    cx: &mut Cx<'_>,
    sink: &mut dyn FnMut(Vec<Value>) -> bool,
) -> bool {
    let merge = match s.finish() {
        Ok(m) => m,
        Err(e) => return cx.ok(Err(e)),
    };
    let mut back = Sorter::new(
        SortCmp::Order(Arc::from(vec![(false, false)])),
        cx.cfg.clone(),
        None,
    );
    let mut last: Option<Vec<Key>> = None;
    for e in merge {
        let (mut kv, _) = match e {
            Ok(x) => x,
            Err(e) => return cx.ok(Err(e)),
        };
        let seq = kv.pop().unwrap_or(Value::U64(0));
        let k: Vec<Key> = kv.iter().map(key).collect();
        if last.as_ref() == Some(&k) {
            continue;
        }
        last = Some(k);
        if !cx.ok(back.push(vec![seq], kv)) {
            return false;
        }
    }
    let merge = match back.finish() {
        Ok(m) => m,
        Err(e) => return cx.ok(Err(e)),
    };
    for e in merge {
        match e {
            Ok((_, row)) => {
                if !feed(rest, row, cx, sink) {
                    return true;
                }
            }
            Err(e) => return cx.ok(Err(e)),
        }
    }
    true
}
