//! Store backends (F16, M5.4): one interface — add `(key, payload)` entries, read them
//! back in key order — behind which a sort, a group or a distinct keeps its rows, with
//! three backends:
//!
//! - **memory**: everything in memory, sorted at the end;
//! - **spill**: a memory budget, sorted runs in unnamed temporary files past it, a stable
//!   k-way merge (api-0.72's external sort);
//! - **sqlite**: a temporary SQLite database: entries bulk-inserted into a table without
//!   an index, the index built after the load, read back in index order. Keys are
//!   compared as bytes in an order-preserving encoding ([`encode`]), so the order is
//!   gvnix's, never SQLite's; a key with no exact encoding (a NaN, a list) keeps that sort
//!   in the spill backend.
//!
//! Every backend gives the same entries in the same order (equal keys in arrival order):
//! only memory, disk and speed differ. `GVNIX_STORE=memory|spill|sqlite|auto` (and the core
//! option `--store`) chooses; `auto` is memory up to the budget, then spill. The sqlite
//! backend is Linux-only for now (its C library needs the target's toolchain); elsewhere a
//! sqlite store cannot be made and the sort stays spill.

pub mod encode;
pub mod snapshot;
mod spill;
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod sqlite;
#[cfg(not(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
)))]
#[path = "sqlite_unsupported.rs"]
mod sqlite;

use gvnix_core::Value;
use gvnix_sql::value_ops::{compare, key};
use std::cmp::Ordering;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

pub use spill::MAX_FANIN;
pub use sqlite::{ByteReader, ByteStore};

/// One `(key, payload)` entry.
pub type Entry = (Vec<Value>, Vec<Value>);

/// Which backend keeps the entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// No budget: everything in memory.
    Memory,
    /// The budget, then sorted runs on disk.
    Spill,
    /// A temporary SQLite database.
    Sqlite,
    /// Memory up to the budget, then the large-input backend (spill, F16's decision).
    Auto,
}

impl Backend {
    /// `memory`, `spill`, `sqlite`, `auto`.
    pub fn from_name(s: &str) -> Option<Backend> {
        match s {
            "memory" => Some(Backend::Memory),
            "spill" => Some(Backend::Spill),
            "sqlite" => Some(Backend::Sqlite),
            "auto" => Some(Backend::Auto),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Backend::Memory => "memory",
            Backend::Spill => "spill",
            Backend::Sqlite => "sqlite",
            Backend::Auto => "auto",
        }
    }
}

/// Where, how and with how much memory an operator keeps its entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreCfg {
    pub backend: Backend,
    /// Directory for temporary files (`TMPDIR`, else the system's).
    pub dir: PathBuf,
    /// Bytes of entries held in memory before they go to disk (spill, auto); SQLite's page
    /// cache (sqlite).
    pub mem: usize,
}

impl StoreCfg {
    /// The default budget of one buffering operator. Measured (tree-200k, `find --sql
    /// "SELECT path ORDER BY size"`): spilling cost no time down to 4 MiB (0.56 s at 4, 8
    /// and 16 MiB), while RSS follows the budget (14, 21, 33 MiB; GNU `find -printf | sort
    /// -n` 14 MiB summed). 8 MiB keeps a query within G10's 2x + 8 MiB of GNU's pipeline.
    pub const DEFAULT_MEM: usize = 8 << 20;
    /// The smallest budget accepted (a budget below it is raised to it).
    pub const MIN_MEM: usize = 64 << 10;

    /// From an environment: `GVNIX_STORE` (backend), `GVNIX_STORE_MEMORY` or its older name
    /// `GVNIX_QUERY_MEM` (bytes, or with a `K`/`M`/`G` suffix, powers of 1024), `TMPDIR`.
    /// An unparsable value is the default.
    pub fn from_env<F: Fn(&str) -> Option<std::ffi::OsString>>(get: F) -> StoreCfg {
        let backend = get("GVNIX_STORE")
            .and_then(|v| v.to_str().and_then(Backend::from_name))
            .unwrap_or(Backend::Auto);
        let mem = get("GVNIX_STORE_MEMORY")
            .or_else(|| get("GVNIX_QUERY_MEM"))
            .and_then(|v| v.to_str().and_then(parse_mem))
            .unwrap_or(Self::DEFAULT_MEM)
            .max(Self::MIN_MEM);
        let dir = get("TMPDIR")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        StoreCfg { backend, dir, mem }
    }
}

impl Default for StoreCfg {
    fn default() -> Self {
        StoreCfg {
            backend: Backend::Auto,
            dir: std::env::temp_dir(),
            mem: Self::DEFAULT_MEM,
        }
    }
}

fn parse_mem(s: &str) -> Option<usize> {
    let s = s.trim();
    let (num, mul) = match s.chars().last()? {
        'k' | 'K' => (&s[..s.len() - 1], 1usize << 10),
        'm' | 'M' => (&s[..s.len() - 1], 1 << 20),
        'g' | 'G' => (&s[..s.len() - 1], 1 << 30),
        _ => (s, 1),
    };
    num.parse::<usize>().ok()?.checked_mul(mul)
}

/// How two entries' keys compare.
#[derive(Clone, Debug)]
pub enum SortCmp {
    /// `ORDER BY`: per key, (descending, nulls first) — the query's own order.
    Order(Arc<[(bool, bool)]>),
    /// Group and duplicate keys: value by value in [`key`] order (the order GROUP BY and
    /// DISTINCT compare equality in), then shorter first.
    Keys,
}

impl SortCmp {
    pub fn cmp(&self, a: &[Value], b: &[Value]) -> Ordering {
        match self {
            SortCmp::Order(f) => order_flags(a, b, f),
            SortCmp::Keys => {
                for (x, y) in a.iter().zip(b) {
                    let o = key(x).cmp(&key(y));
                    if o != Ordering::Equal {
                        return o;
                    }
                }
                a.len().cmp(&b.len())
            }
        }
    }

    /// The key's bytes in this order ([`encode`]); `false` when it has none.
    pub fn encode(&self, k: &[Value], out: &mut Vec<u8>) -> bool {
        match self {
            SortCmp::Order(f) => encode::encode_order(k, f, out).is_some(),
            SortCmp::Keys => {
                encode::encode_keys(k, out);
                true
            }
        }
    }
}

/// Order of two sort-key tuples: unknown values first or last as each key says; known
/// values that don't compare (mixed kinds of an `Any` field) by kind, so the order is total.
/// `flags` is (descending, nulls first) per key.
pub fn order_flags(a: &[Value], b: &[Value], flags: &[(bool, bool)]) -> Ordering {
    for (i, (desc, nulls_first)) in flags.iter().enumerate() {
        let (x, y) = (&a[i], &b[i]);
        let o = match (x.is_unknown(), y.is_unknown()) {
            (true, true) => Ordering::Equal,
            (true, false) => {
                if *nulls_first {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            }
            (false, true) => {
                if *nulls_first {
                    Ordering::Greater
                } else {
                    Ordering::Less
                }
            }
            (false, false) => {
                let o = match (is_nan(x), is_nan(y)) {
                    // F16: NaN after every number, equal to itself (as PostgreSQL orders
                    // it). Before, NaN fell back to the key order, which put it above every
                    // integer but below a negative float: not transitive, so no two sort
                    // algorithms agreed on a column holding one.
                    (true, true) => Ordering::Equal,
                    (true, false) if is_number(y) => Ordering::Greater,
                    (false, true) if is_number(x) => Ordering::Less,
                    _ => compare(x, y).unwrap_or_else(|| key(x).cmp(&key(y))),
                };
                if *desc { o.reverse() } else { o }
            }
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    Ordering::Equal
}

fn is_nan(v: &Value) -> bool {
    matches!(v, Value::F64(f) if f.is_nan())
}

fn is_number(v: &Value) -> bool {
    matches!(v, Value::I64(_) | Value::U64(_) | Value::F64(_))
}

/// What one store did, for tests and `--stats`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreStats {
    /// Runs written to disk (spill).
    pub runs: u64,
    /// Bytes written to temporary files (spill runs; sqlite: the database's size).
    pub bytes: u64,
    /// The most bytes of entries held in memory at once (spill, memory).
    pub peak_mem: usize,
    /// Entries inserted into a SQLite database.
    pub sqlite_rows: u64,
    /// A sqlite store gave up on a key it could not encode and moved to spill.
    pub fell_back: bool,
}

impl StoreStats {
    /// Adds `o` into `self` (several operators' stats).
    pub fn add(&mut self, o: StoreStats) {
        self.runs += o.runs;
        self.bytes += o.bytes;
        self.peak_mem = self.peak_mem.max(o.peak_mem);
        self.sqlite_rows += o.sqlite_rows;
        self.fell_back |= o.fell_back;
    }
}

/// The entries in key order, from whichever backend kept them.
pub type Sorted = Box<dyn Iterator<Item = io::Result<Entry>>>;

/// A stable sort of `(key, payload)` entries in one of the backends; `limit` keeps only the
/// first `limit` entries (`ORDER BY … LIMIT`).
pub struct Sorter(Inner);

enum Inner {
    Spill(spill::ExtSort),
    Sqlite(Box<sqlite::SqliteSort>),
}

impl Sorter {
    pub fn new(cmp: SortCmp, cfg: StoreCfg, limit: Option<usize>) -> Sorter {
        match cfg.backend {
            Backend::Sqlite => match sqlite::SqliteSort::new(cmp.clone(), cfg.clone(), limit) {
                Ok(s) => Sorter(Inner::Sqlite(Box::new(s))),
                // a database that cannot be made (no room in `dir`) is reported when
                // entries arrive: the spill store makes the same files there
                Err(_) => Sorter(Inner::Spill(spill::ExtSort::new(cmp, cfg, limit))),
            },
            Backend::Memory => {
                let cfg = StoreCfg {
                    mem: usize::MAX,
                    ..cfg
                };
                Sorter(Inner::Spill(spill::ExtSort::new(cmp, cfg, limit)))
            }
            Backend::Spill | Backend::Auto => {
                Sorter(Inner::Spill(spill::ExtSort::new(cmp, cfg, limit)))
            }
        }
    }

    pub fn push(&mut self, k: Vec<Value>, p: Vec<Value>) -> io::Result<()> {
        match &mut self.0 {
            Inner::Spill(s) => s.push(k, p),
            Inner::Sqlite(s) => {
                if let Some(back) = s.push(k, p)? {
                    // a key with no exact encoding: everything so far moved to spill
                    self.0 = Inner::Spill(back);
                }
                Ok(())
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        match &self.0 {
            Inner::Spill(s) => s.is_empty(),
            Inner::Sqlite(s) => s.is_empty(),
        }
    }

    pub fn stats(&self) -> StoreStats {
        match &self.0 {
            Inner::Spill(s) => s.stats(),
            Inner::Sqlite(s) => s.stats(),
        }
    }

    /// The entries in order (at most `limit`). Leaves the sorter empty.
    pub fn finish(&mut self) -> io::Result<Sorted> {
        match &mut self.0 {
            Inner::Spill(s) => Ok(Box::new(s.finish()?)),
            Inner::Sqlite(s) => s.finish(),
        }
    }
}

impl Clone for Sorter {
    /// Only fresh state is ever cloned (a compiled query clones its operators): an empty
    /// spill sorter, replaced when the operator first stores something.
    fn clone(&self) -> Sorter {
        Sorter::new(SortCmp::Keys, StoreCfg::default(), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(backend: Backend, mem: usize) -> StoreCfg {
        StoreCfg {
            backend,
            dir: std::env::temp_dir(),
            mem,
        }
    }

    /// Mixed keys: ints, floats, text, NULLs, with many ties (stability shows).
    fn input(n: u64) -> Vec<Entry> {
        let mut x = 0x2545_f491_4f6c_dd1du64;
        (0..n)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let k = match x % 6 {
                    0 => Value::Null,
                    1 => Value::I64((x % 50) as i64 - 25),
                    2 => Value::F64((x % 40) as f64 / 4.0 - 5.0),
                    3 => Value::U64(x % 30),
                    4 => Value::Str(format!("s{}", x % 20).into()),
                    _ => Value::Bytes(vec![b's', (x % 7) as u8].into()),
                };
                (vec![k, Value::U64(x % 3)], vec![Value::U64(i)])
            })
            .collect()
    }

    fn run(
        c: &SortCmp,
        cfg: StoreCfg,
        limit: Option<usize>,
        input: &[Entry],
    ) -> (Vec<Entry>, StoreStats) {
        let mut s = Sorter::new(c.clone(), cfg, limit);
        for (k, p) in input {
            s.push(k.clone(), p.clone()).unwrap();
        }
        let st = s.stats();
        let out: Vec<Entry> = s.finish().unwrap().map(Result::unwrap).collect();
        (out, st)
    }

    #[cfg(any(
        target_os = "linux",
        all(any(target_os = "macos", windows), feature = "desktop")
    ))]
    #[test]
    fn every_backend_gives_the_same_entries_in_the_same_order() {
        let data = input(20_000);
        for c in [
            SortCmp::Order(Arc::from(vec![(false, false), (true, true)])),
            SortCmp::Order(Arc::from(vec![(true, false), (false, false)])),
            SortCmp::Keys,
        ] {
            for limit in [None, Some(37)] {
                let (want, _) = run(&c, cfg(Backend::Memory, 0), limit, &data);
                for b in [Backend::Spill, Backend::Auto, Backend::Sqlite] {
                    let (got, st) = run(&c, cfg(b, StoreCfg::MIN_MEM), limit, &data);
                    assert_eq!(got, want, "{b:?} {c:?} {limit:?}");
                    if b == Backend::Sqlite {
                        assert!(st.sqlite_rows > 0 && !st.fell_back, "{st:?}");
                    }
                }
            }
        }
    }

    #[cfg(any(
        target_os = "linux",
        all(any(target_os = "macos", windows), feature = "desktop")
    ))]
    #[test]
    fn a_key_sqlite_cannot_encode_moves_the_sort_to_spill() {
        let mut data = input(9000);
        // a list has no byte encoding for ORDER BY but a total order (a NaN has neither:
        // the engine's own order around it is not transitive, so no two algorithms agree)
        data.insert(
            5000,
            (
                vec![Value::List(vec![Value::I64(1)]), Value::U64(0)],
                vec![Value::U64(999_999)],
            ),
        );
        let c = SortCmp::Order(Arc::from(vec![(false, false), (false, false)]));
        let (want, _) = run(&c, cfg(Backend::Memory, 0), None, &data);
        let (got, st) = run(&c, cfg(Backend::Sqlite, StoreCfg::MIN_MEM), None, &data);
        assert!(st.fell_back, "{st:?}");
        assert_eq!(got, want);
    }

    #[test]
    fn the_backend_comes_from_the_environment() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.into())
        };
        assert_eq!(StoreCfg::from_env(env(&[])).backend, Backend::Auto);
        assert_eq!(
            StoreCfg::from_env(env(&[("GVNIX_STORE", "sqlite")])).backend,
            Backend::Sqlite
        );
        assert_eq!(
            StoreCfg::from_env(env(&[("GVNIX_STORE", "bogus")])).backend,
            Backend::Auto
        );
        let c = StoreCfg::from_env(env(&[
            ("GVNIX_STORE_MEMORY", "1M"),
            ("GVNIX_QUERY_MEM", "9M"),
        ]));
        assert_eq!(
            c.mem,
            1 << 20,
            "GVNIX_STORE_MEMORY wins over the older name"
        );
        for b in [
            Backend::Memory,
            Backend::Spill,
            Backend::Sqlite,
            Backend::Auto,
        ] {
            assert_eq!(Backend::from_name(b.name()), Some(b));
        }
    }
}
