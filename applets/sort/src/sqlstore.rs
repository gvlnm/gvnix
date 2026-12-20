//! The sqlite store (0.1.5, F16): with `--store sqlite` (or `GVNIX_STORE=sqlite`), the lines
//! go into a temporary SQLite database ([`gvnix_applet_api::store::ByteStore`]): bulk
//! insert into a table without an index, the index built after the load, read back in
//! index order. Each line's key is [`Cmp::encode`]'s bytes, whose order is the comparator's,
//! so the output is the spill store's, byte for byte; equal keys come back in input order.
//! A comparator with no exact encoding ([`Cmp::encodable`]: `-g -h -M -V -R`, a locale's
//! collation) keeps the spill store.

use crate::cmp::Cmp;
use crate::engine::{Fatal, SortedRun};
use crate::store::RunStore;
use gvnix_applet_api::store::{ByteReader, ByteStore};
use std::io;

fn fatal(e: io::Error) -> Fatal {
    Fatal::Msg(format!("{e}"), Some(e))
}

pub struct SqliteStore<'a> {
    store: ByteStore,
    cmp: &'a Cmp,
    key: Vec<u8>,
}

impl<'a> SqliteStore<'a> {
    pub fn new(store: ByteStore, cmp: &'a Cmp) -> SqliteStore<'a> {
        SqliteStore {
            store,
            cmp,
            key: Vec::with_capacity(64),
        }
    }
}

impl<'a> RunStore<'a> for SqliteStore<'a> {
    fn push(&mut self, line: &[u8]) -> Result<(), Fatal> {
        self.key.clear();
        self.cmp.encode(line, &mut self.key);
        self.store
            .push(self.key.clone(), line.to_vec())
            .map_err(fatal)
    }

    fn finish(mut self: Box<Self>) -> Result<Box<dyn SortedRun + 'a>, Fatal> {
        let mut r = self.store.finish().map_err(fatal)?;
        let cur = r.next().transpose().map_err(fatal)?;
        Ok(Box::new(SqliteRun { r, cur }))
    }
}

/// The lines back in key order.
struct SqliteRun {
    r: ByteReader,
    cur: Option<Vec<u8>>,
}

impl SortedRun for SqliteRun {
    fn current(&self) -> Option<&[u8]> {
        self.cur.as_deref()
    }

    fn advance(&mut self) -> Result<(), Fatal> {
        self.cur = self.r.next().transpose().map_err(fatal)?;
        Ok(())
    }
}
