//! The sqlite backend where it is not built (every target but Linux, for now): a store
//! cannot be made, so `Sorter` and `sort` keep their entries in the spill backend.

use crate::spill::ExtSort;
use crate::{SortCmp, Sorted, StoreCfg, StoreStats};
use gvnix_core::Value;
use std::io;

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "the sqlite store is not built for this platform",
    )
}

/// See the Linux build: a stable sort of `(key bytes, payload bytes)` in SQLite.
pub struct ByteStore(());

impl ByteStore {
    pub fn new(_cfg: StoreCfg, _limit: Option<usize>) -> io::Result<ByteStore> {
        Err(unsupported())
    }
    pub fn is_empty(&self) -> bool {
        true
    }
    pub fn len(&self) -> u64 {
        0
    }
    pub fn bytes(&self) -> u64 {
        0
    }
    pub fn push(&mut self, _key: Vec<u8>, _payload: Vec<u8>) -> io::Result<()> {
        Err(unsupported())
    }
    pub fn finish(&mut self) -> io::Result<ByteReader> {
        Err(unsupported())
    }
}

/// See the Linux build.
pub struct ByteReader(());

impl Iterator for ByteReader {
    type Item = io::Result<Vec<u8>>;
    fn next(&mut self) -> Option<Self::Item> {
        None
    }
}

pub(crate) struct SqliteSort(());

impl SqliteSort {
    pub(crate) fn new(
        _cmp: SortCmp,
        _cfg: StoreCfg,
        _limit: Option<usize>,
    ) -> io::Result<SqliteSort> {
        Err(unsupported())
    }
    pub(crate) fn is_empty(&self) -> bool {
        true
    }
    pub(crate) fn stats(&self) -> StoreStats {
        StoreStats::default()
    }
    pub(crate) fn push(&mut self, _k: Vec<Value>, _p: Vec<Value>) -> io::Result<Option<ExtSort>> {
        Err(unsupported())
    }
    pub(crate) fn finish(&mut self) -> io::Result<Sorted> {
        Err(unsupported())
    }
}
