//! The sqlite backend (F16): a temporary database per sort, in [`StoreCfg::dir`].
//!
//! [`ByteStore`] is the backend itself, for any caller that can turn its sort key into
//! order-preserving bytes (`sort`'s comparator, the query engine's keys): entries are
//! `(key bytes, payload bytes)`, inserted in transactions of [`BATCH`] into a table without
//! an index. At the end the index on the key bytes is built (once, over all the data, as
//! F16 found fastest), and the payloads come back in pages of [`PAGE`] by
//! `WHERE (k, rowid) > (last) ORDER BY k, rowid`: the index carries the rowid, so equal
//! keys come back in arrival order and the sort is stable, and neither SQLite nor the
//! caller holds the whole result. SQLite's page cache is the budget (`PRAGMA cache_size`).
//!
//! [`SqliteSort`] is the query engine's use of it: keys encoded by [`SortCmp::encode`],
//! payloads in the codec's encoding. A key with no exact encoding (a list in an `ORDER
//! BY`) cannot be compared as bytes: the entries stored so far are read back in arrival
//! order into a spill sorter, which takes over ([`StoreStats::fell_back`]).

use crate::spill::ExtSort;
use crate::{Backend, Entry, SortCmp, Sorted, StoreCfg, StoreStats};
use gvnix_core::Value;
use gvnix_core::codec::{get_values, put_values};
use rusqlite::{Connection, params};
use std::collections::VecDeque;
use std::io;

/// Entries per insert transaction.
const BATCH: usize = 4096;
/// Entries read back per query.
const PAGE: i64 = 4096;

fn err(e: rusqlite::Error) -> io::Error {
    io::Error::other(format!("temporary database: {e}"))
}

fn corrupt() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "temporary database is corrupt")
}

fn open(cfg: &StoreCfg) -> io::Result<(Connection, tempfile::NamedTempFile)> {
    let file = tempfile::Builder::new()
        .prefix("gvnix-store-")
        .suffix(".db")
        .tempfile_in(&cfg.dir)?;
    let conn = Connection::open(file.path()).map_err(err)?;
    let cache_kib = (cfg.mem / 1024).max(64);
    conn.execute_batch(&format!(
        "PRAGMA page_size = 65536;
         PRAGMA journal_mode = OFF;
         PRAGMA synchronous = OFF;
         PRAGMA locking_mode = EXCLUSIVE;
         PRAGMA temp_store = FILE;
         PRAGMA cache_size = -{cache_kib};
         CREATE TABLE t (k BLOB NOT NULL, v BLOB NOT NULL);"
    ))
    .map_err(err)?;
    Ok((conn, file))
}

/// A stable sort of `(key bytes, payload bytes)` entries in a temporary SQLite database:
/// payloads come back in `memcmp` order of their keys, equal keys in arrival order.
pub struct ByteStore {
    cfg: StoreCfg,
    limit: Option<u64>,
    // `conn` before `file`: the database is closed before its file is removed
    conn: Connection,
    file: tempfile::NamedTempFile,
    batch: Vec<(Vec<u8>, Vec<u8>)>,
    rows: u64,
    bytes: u64,
}

impl ByteStore {
    /// A new store in `cfg.dir`; `limit` keeps only the first `limit` payloads.
    pub fn new(cfg: StoreCfg, limit: Option<usize>) -> io::Result<ByteStore> {
        let (conn, file) = open(&cfg)?;
        Ok(ByteStore {
            cfg,
            limit: limit.map(|l| l as u64),
            conn,
            file,
            batch: Vec::with_capacity(BATCH),
            rows: 0,
            bytes: 0,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.rows == 0 && self.batch.is_empty()
    }

    /// Entries stored so far.
    pub fn len(&self) -> u64 {
        self.rows + self.batch.len() as u64
    }

    /// The database's size after [`ByteStore::finish`].
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn push(&mut self, key: Vec<u8>, payload: Vec<u8>) -> io::Result<()> {
        if self.limit == Some(0) {
            return Ok(());
        }
        self.batch.push((key, payload));
        if self.batch.len() >= BATCH {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.batch.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction().map_err(err)?;
        {
            let mut ins = tx
                .prepare_cached("INSERT INTO t (k, v) VALUES (?1, ?2)")
                .map_err(err)?;
            for (k, v) in &self.batch {
                ins.execute(params![k, v]).map_err(err)?;
            }
        }
        tx.commit().map_err(err)?;
        self.rows += self.batch.len() as u64;
        self.batch.clear();
        Ok(())
    }

    /// Every payload stored so far, in arrival order (for a caller that has to move its
    /// entries elsewhere).
    pub fn drain_in_arrival_order(
        &mut self,
        mut f: impl FnMut(Vec<u8>) -> io::Result<()>,
    ) -> io::Result<()> {
        self.flush()?;
        let mut q = self
            .conn
            .prepare("SELECT v FROM t ORDER BY rowid")
            .map_err(err)?;
        let mut rows = q.query([]).map_err(err)?;
        while let Some(r) = rows.next().map_err(err)? {
            f(r.get(0).map_err(err)?)?;
        }
        Ok(())
    }

    /// The payloads in key order (at most `limit`). The store is spent afterwards: the
    /// reader takes its database.
    pub fn finish(&mut self) -> io::Result<ByteReader> {
        self.flush()?;
        // the index once, over all the data: F16's "indexes created after loading"
        self.conn
            .execute_batch("CREATE INDEX i ON t (k);")
            .map_err(err)?;
        self.bytes = std::fs::metadata(self.file.path()).map_or(0, |m| m.len());
        let (conn, file) = open(&self.cfg)?;
        let conn = std::mem::replace(&mut self.conn, conn);
        let file = std::mem::replace(&mut self.file, file);
        self.rows = 0;
        Ok(ByteReader {
            conn,
            _file: file,
            last: None,
            buf: VecDeque::new(),
            left: self.limit,
            done: false,
        })
    }
}

/// The payloads of a [`ByteStore`] in key order, a page at a time.
pub struct ByteReader {
    conn: Connection,
    _file: tempfile::NamedTempFile,
    /// The `(key bytes, rowid)` of the last payload given: the next page starts after it.
    last: Option<(Vec<u8>, i64)>,
    buf: VecDeque<Vec<u8>>,
    left: Option<u64>,
    done: bool,
}

impl ByteReader {
    fn page(&mut self) -> io::Result<()> {
        let mut out: Vec<(Vec<u8>, i64, Vec<u8>)> = Vec::new();
        {
            let mut q;
            let mut rows = match &self.last {
                None => {
                    q = self
                        .conn
                        .prepare_cached("SELECT k, rowid, v FROM t ORDER BY k, rowid LIMIT ?1")
                        .map_err(err)?;
                    q.query(params![PAGE]).map_err(err)?
                }
                Some((k, id)) => {
                    q = self
                        .conn
                        .prepare_cached(
                            "SELECT k, rowid, v FROM t WHERE (k, rowid) > (?2, ?3) \
                             ORDER BY k, rowid LIMIT ?1",
                        )
                        .map_err(err)?;
                    q.query(params![PAGE, k, id]).map_err(err)?
                }
            };
            while let Some(r) = rows.next().map_err(err)? {
                out.push((
                    r.get(0).map_err(err)?,
                    r.get(1).map_err(err)?,
                    r.get(2).map_err(err)?,
                ));
            }
        }
        if (out.len() as i64) < PAGE {
            self.done = true;
        }
        if let Some((k, id, _)) = out.last() {
            self.last = Some((k.clone(), *id));
        }
        self.buf.extend(out.into_iter().map(|(_, _, v)| v));
        Ok(())
    }
}

impl Iterator for ByteReader {
    type Item = io::Result<Vec<u8>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.left == Some(0) {
            return None;
        }
        if self.buf.is_empty()
            && !self.done
            && let Err(e) = self.page()
        {
            self.done = true;
            return Some(Err(e));
        }
        let v = self.buf.pop_front()?;
        if let Some(l) = &mut self.left {
            *l -= 1;
        }
        Some(Ok(v))
    }
}

/// The query engine's sqlite sort: [`SortCmp`]-encoded keys over a [`ByteStore`].
pub(crate) struct SqliteSort {
    cmp: SortCmp,
    cfg: StoreCfg,
    limit: Option<usize>,
    store: ByteStore,
    stats: StoreStats,
}

impl SqliteSort {
    pub(crate) fn new(cmp: SortCmp, cfg: StoreCfg, limit: Option<usize>) -> io::Result<SqliteSort> {
        let store = ByteStore::new(cfg.clone(), limit)?;
        Ok(SqliteSort {
            cmp,
            cfg,
            limit,
            store,
            stats: StoreStats::default(),
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.store.is_empty()
    }

    pub(crate) fn stats(&self) -> StoreStats {
        StoreStats {
            sqlite_rows: self.store.len(),
            bytes: self.store.bytes(),
            ..self.stats
        }
    }

    /// Stores one entry; `Some(spill)` when its key has no exact encoding and the sort
    /// moved to a spill sorter (which then holds everything, this entry included).
    pub(crate) fn push(&mut self, k: Vec<Value>, p: Vec<Value>) -> io::Result<Option<ExtSort>> {
        let mut kb = Vec::with_capacity(32);
        if !self.cmp.encode(&k, &mut kb) {
            return self.fall_back(k, p).map(Some);
        }
        let mut v = Vec::with_capacity(64);
        put_values(&mut v, &k);
        put_values(&mut v, &p);
        self.store.push(kb, v)?;
        Ok(None)
    }

    /// Everything stored so far, in arrival order, into a spill sorter, then `k, p`.
    fn fall_back(&mut self, k: Vec<Value>, p: Vec<Value>) -> io::Result<ExtSort> {
        let cfg = StoreCfg {
            backend: Backend::Spill,
            ..self.cfg.clone()
        };
        let mut ext = ExtSort::new(self.cmp.clone(), cfg, self.limit);
        self.store.drain_in_arrival_order(|v| {
            let (ek, ep) = decode(&v)?;
            ext.push(ek, ep)
        })?;
        ext.push(k, p)?;
        ext.mark_fell_back();
        Ok(ext)
    }

    pub(crate) fn finish(&mut self) -> io::Result<Sorted> {
        let rows = self.store.len();
        let r = self.store.finish()?;
        self.stats.sqlite_rows = rows;
        Ok(Box::new(r.map(|v| v.and_then(|v| decode(&v)))))
    }
}

fn decode(v: &[u8]) -> io::Result<Entry> {
    let mut r = v;
    let k = get_values(&mut r)?.ok_or_else(corrupt)?;
    let p = get_values(&mut r)?.ok_or_else(corrupt)?;
    Ok((k, p))
}
