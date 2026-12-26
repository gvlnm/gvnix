//! The spill backend (api-0.72, moved here for F16): an external sort that holds at most
//! [`StoreCfg::mem`] bytes of entries and puts the rest in unnamed temporary files under
//! [`StoreCfg::dir`] (removed by the OS when they are closed, even on a crash). The memory
//! backend is the same sort with no budget.
//!
//! Entries are `(key, payload)` pairs of values. In memory they are sorted with a stable
//! sort; a full buffer is written as one sorted *run*; the end merges the runs, oldest first
//! on ties, so the whole sort is stable. More than [`MAX_FANIN`] runs are merged into one
//! before more are written, which bounds the open descriptors. With a `limit` (`ORDER BY …
//! LIMIT k`), only the first `k` entries are ever kept: the buffer is cut back to `k` each
//! time it reaches `2k`, so `LIMIT 10` over a million rows holds a few dozen.

use crate::{SortCmp, StoreCfg, StoreStats};
use gvnix_core::Value;
use gvnix_core::codec::{get_values, put_values, row_mem_size};
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Seek, SeekFrom, Write};

/// Runs merged at once; past it, the runs so far are merged into one first.
pub const MAX_FANIN: usize = 64;

pub(crate) type Entry = (Vec<Value>, Vec<Value>);

/// An external, stable sort of `(key, payload)` entries.
pub(crate) struct ExtSort {
    cmp: SortCmp,
    cfg: StoreCfg,
    limit: Option<usize>,
    buf: Vec<Entry>,
    bytes: usize,
    runs: Vec<File>,
    stats: StoreStats,
}

impl ExtSort {
    pub(crate) fn new(cmp: SortCmp, cfg: StoreCfg, limit: Option<usize>) -> ExtSort {
        ExtSort {
            cmp,
            cfg,
            limit,
            buf: Vec::new(),
            bytes: 0,
            runs: Vec::new(),
            stats: StoreStats::default(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.buf.is_empty() && self.runs.is_empty()
    }

    pub(crate) fn stats(&self) -> StoreStats {
        self.stats
    }

    /// Records that a sqlite store moved its entries here (a key it could not encode).
    #[cfg_attr(
        not(any(
            target_os = "linux",
            all(any(target_os = "macos", windows), feature = "desktop")
        )),
        allow(dead_code)
    )]
    pub(crate) fn mark_fell_back(&mut self) {
        self.stats.fell_back = true;
    }

    pub(crate) fn push(&mut self, k: Vec<Value>, p: Vec<Value>) -> io::Result<()> {
        if self.limit == Some(0) {
            return Ok(());
        }
        self.bytes += row_mem_size(&k) + row_mem_size(&p) + 48;
        self.buf.push((k, p));
        self.stats.peak_mem = self.stats.peak_mem.max(self.bytes);
        if let Some(l) = self.limit
            && self.buf.len() >= (2 * l).max(64)
        {
            self.sort_buf();
            self.cut_to_limit();
        }
        if self.bytes > self.cfg.mem {
            self.spill()?;
        }
        Ok(())
    }

    fn sort_buf(&mut self) {
        let c = &self.cmp;
        // `sort_by` is stable: equal keys keep their arrival order
        self.buf.sort_by(|a, b| c.cmp(&a.0, &b.0));
    }

    fn cut_to_limit(&mut self) {
        if let Some(l) = self.limit
            && self.buf.len() > l
        {
            self.buf.truncate(l);
            self.bytes = self
                .buf
                .iter()
                .map(|(k, p)| row_mem_size(k) + row_mem_size(p) + 48)
                .sum();
        }
    }

    /// Writes the buffer as one sorted run.
    fn spill(&mut self) -> io::Result<()> {
        self.sort_buf();
        self.cut_to_limit();
        let entries = std::mem::take(&mut self.buf);
        self.bytes = 0;
        let f = self.write_run(entries.into_iter().map(Ok))?;
        self.runs.push(f);
        if self.runs.len() >= MAX_FANIN {
            // merge what is on disk into one run, so the end never opens more than
            // MAX_FANIN files at once
            let runs = std::mem::take(&mut self.runs);
            let merged = Merge::new(self.cmp.clone(), runs, Vec::new(), self.limit)?;
            let f = self.write_run(merged)?;
            self.runs.push(f);
        }
        Ok(())
    }

    fn write_run(&mut self, entries: impl Iterator<Item = io::Result<Entry>>) -> io::Result<File> {
        let f = tempfile::tempfile_in(&self.cfg.dir).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!(
                    "cannot create a temporary file in {}: {}",
                    self.cfg.dir.display(),
                    gvnix_core_err_text(&e)
                ),
            )
        })?;
        let mut w = BufWriter::with_capacity(256 << 10, f);
        let mut chunk = Vec::with_capacity(64 << 10);
        for e in entries {
            let (k, p) = e?;
            put_values(&mut chunk, &k);
            put_values(&mut chunk, &p);
            if chunk.len() >= 64 << 10 {
                w.write_all(&chunk)?;
                self.stats.bytes += chunk.len() as u64;
                chunk.clear();
            }
        }
        w.write_all(&chunk)?;
        self.stats.bytes += chunk.len() as u64;
        let mut f = w.into_inner().map_err(|e| e.into_error())?;
        f.seek(SeekFrom::Start(0))?;
        self.stats.runs += 1;
        Ok(f)
    }

    /// The entries in order (at most `limit` of them). Leaves the sorter empty.
    pub(crate) fn finish(&mut self) -> io::Result<Merge> {
        self.sort_buf();
        self.cut_to_limit();
        let mem = std::mem::take(&mut self.buf);
        self.bytes = 0;
        let runs = std::mem::take(&mut self.runs);
        Merge::new(self.cmp.clone(), runs, mem, self.limit)
    }
}

/// The error text without Rust's ` (os error N)`.
fn gvnix_core_err_text(e: &io::Error) -> String {
    let s = e.to_string();
    match s.find(" (os error ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

enum Source {
    File(BufReader<File>),
    Mem(std::vec::IntoIter<Entry>),
}

impl Source {
    fn next(&mut self) -> io::Result<Option<Entry>> {
        match self {
            Source::Mem(it) => Ok(it.next()),
            Source::File(r) => {
                let Some(k) = get_values(r)? else {
                    return Ok(None);
                };
                let p = get_values(r)?.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "temporary file is corrupt")
                })?;
                Ok(Some((k, p)))
            }
        }
    }
}

struct Head {
    entry: Entry,
    src: usize,
    cmp: SortCmp,
}

impl PartialEq for Head {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Head {}
impl PartialOrd for Head {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Head {
    /// Reversed (BinaryHeap is a max-heap): the smallest key, then the oldest source, wins.
    fn cmp(&self, o: &Self) -> Ordering {
        self.cmp
            .cmp(&self.entry.0, &o.entry.0)
            .then(self.src.cmp(&o.src))
            .reverse()
    }
}

/// A k-way merge of sorted sources, oldest first on equal keys.
pub(crate) struct Merge {
    srcs: Vec<Source>,
    heap: BinaryHeap<Head>,
    left: Option<usize>,
    cmp: SortCmp,
}

impl Merge {
    fn new(
        cmp: SortCmp,
        runs: Vec<File>,
        mem: Vec<Entry>,
        limit: Option<usize>,
    ) -> io::Result<Merge> {
        let mut srcs: Vec<Source> = runs
            .into_iter()
            .map(|f| Source::File(BufReader::with_capacity(64 << 10, f)))
            .collect();
        // the buffer holds the newest entries: it is the last source
        srcs.push(Source::Mem(mem.into_iter()));
        let mut heap = BinaryHeap::with_capacity(srcs.len());
        for (i, s) in srcs.iter_mut().enumerate() {
            if let Some(entry) = s.next()? {
                heap.push(Head {
                    entry,
                    src: i,
                    cmp: cmp.clone(),
                });
            }
        }
        Ok(Merge {
            srcs,
            heap,
            left: limit,
            cmp,
        })
    }
}

impl Iterator for Merge {
    type Item = io::Result<Entry>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.left == Some(0) {
            return None;
        }
        let h = self.heap.pop()?;
        match self.srcs[h.src].next() {
            Ok(Some(entry)) => self.heap.push(Head {
                entry,
                src: h.src,
                cmp: self.cmp.clone(),
            }),
            Ok(None) => {}
            Err(e) => {
                self.heap.clear();
                return Some(Err(e));
            }
        }
        if let Some(l) = &mut self.left {
            *l -= 1;
        }
        Some(Ok(h.entry))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Backend;
    use gvnix_sql::value_ops::key;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn cfg(mem: usize) -> StoreCfg {
        StoreCfg {
            backend: Backend::Spill,
            dir: std::env::temp_dir(),
            mem,
        }
    }

    fn asc() -> SortCmp {
        SortCmp::Order(Arc::from(vec![(false, false)]))
    }

    /// A pseudo-random order, many duplicate keys: checks stability across runs.
    fn input(n: u64) -> Vec<(u64, u64)> {
        let mut x = 0x2545_f491_4f6c_dd1du64;
        (0..n)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x % 997, i)
            })
            .collect()
    }

    fn run(n: u64, mem: usize, limit: Option<usize>) -> (Vec<(u64, u64)>, StoreStats) {
        let mut s = ExtSort::new(asc(), cfg(mem), limit);
        for (k, i) in input(n) {
            s.push(vec![Value::U64(k)], vec![Value::U64(i)]).unwrap();
        }
        let stats = s.stats();
        let out = s
            .finish()
            .unwrap()
            .map(|e| {
                let (k, p) = e.unwrap();
                match (&k[0], &p[0]) {
                    (Value::U64(k), Value::U64(i)) => (*k, *i),
                    _ => panic!(),
                }
            })
            .collect();
        (out, stats)
    }

    fn expected(n: u64, limit: Option<usize>) -> Vec<(u64, u64)> {
        let mut v = input(n);
        v.sort_by_key(|(k, _)| *k); // stable
        if let Some(l) = limit {
            v.truncate(l);
        }
        v
    }

    #[test]
    fn a_sort_that_spills_is_the_same_stable_sort() {
        let (mem, st) = run(20_000, 1 << 30, None);
        assert_eq!(st.runs, 0);
        assert_eq!(mem, expected(20_000, None));
        // a budget far below the input: many runs, and more than MAX_FANIN of them
        let (out, st) = run(20_000, StoreCfg::MIN_MEM / 4, None);
        assert!(st.runs as usize > MAX_FANIN, "{st:?}");
        assert_eq!(out, expected(20_000, None));
    }

    #[test]
    fn a_limit_keeps_only_the_first_entries() {
        let (out, st) = run(100_000, 1 << 30, Some(10));
        assert_eq!(out, expected(100_000, Some(10)));
        assert_eq!(st.runs, 0);
        assert!(st.peak_mem < 64 * 1024, "{st:?}");
        // a limit larger than the budget holds: spills, and still the first `l`
        let (out, _) = run(30_000, StoreCfg::MIN_MEM / 4, Some(5_000));
        assert_eq!(out, expected(30_000, Some(5_000)));
        let (out, _) = run(1000, 1 << 30, Some(0));
        assert!(out.is_empty());
    }

    #[test]
    fn group_keys_sort_in_key_order() {
        let mut s = ExtSort::new(SortCmp::Keys, cfg(StoreCfg::MIN_MEM / 8), None);
        for i in 0..5000u64 {
            let k = if i % 3 == 0 {
                Value::Null
            } else {
                Value::Str(format!("k{}", i % 50).into())
            };
            s.push(vec![k], vec![Value::U64(i)]).unwrap();
        }
        let keys: Vec<Vec<Value>> = s.finish().unwrap().map(|e| e.unwrap().0).collect();
        assert_eq!(keys.len(), 5000);
        assert!(keys.windows(2).all(|w| key(&w[0][0]) <= key(&w[1][0])));
    }

    #[test]
    fn the_budget_comes_from_the_environment() {
        let get = |m: &'static str| {
            move |k: &str| match k {
                "GVNIX_QUERY_MEM" => Some(m.into()),
                "TMPDIR" => Some("/x".into()),
                _ => None,
            }
        };
        assert_eq!(StoreCfg::from_env(get("8M")).mem, 8 << 20);
        assert_eq!(StoreCfg::from_env(get("2g")).mem, 2 << 30);
        assert_eq!(StoreCfg::from_env(get("100000")).mem, 100_000);
        assert_eq!(StoreCfg::from_env(get("1")).mem, StoreCfg::MIN_MEM);
        assert_eq!(StoreCfg::from_env(get("lots")).mem, StoreCfg::DEFAULT_MEM);
        assert_eq!(StoreCfg::from_env(get("8M")).dir, PathBuf::from("/x"));
    }
}
