//! Snapshot files (01 M5.7): `gvnix_store::snapshot` (the sqlite rows `--snapshot` writes,
//! `updatedb` builds and `--diff`/`locate` read; keys, the differ, the two places), plus the
//! filtered read an applet uses (api-0.111).

pub use gvnix_store::snapshot::*;

use gvnix_core::{LogicalType, Schema};
use gvnix_plan::{EarlyFilter, SqlKind};
use std::path::Path;

/// How a field of `schema` is filtered in a snapshot file: its plain column and kind, or
/// `None` (a path or bytes field: stored split or as blobs, it is filtered by the query
/// stage, not the file).
fn column(schema: &Schema, id: gvnix_core::FieldId) -> Option<(String, SqlKind)> {
    let f = schema.fields.get(id as usize)?;
    let kind = match f.ty {
        LogicalType::Bool
        | LogicalType::I64
        | LogicalType::U64
        | LogicalType::F64
        | LogicalType::Mode
        | LogicalType::Time
        | LogicalType::Dur => SqlKind::Num,
        LogicalType::Str => SqlKind::Text,
        _ => return None,
    };
    Some((format!("\"{}\"", f.path.replace('"', "\"\"")), kind))
}

/// [`read`] with the stage's early filter sent into the file (api-0.111; owner 2026-12-02):
/// the terms on plain stored fields become the read's `WHERE`, which the attribute indexes
/// serve (`indexed_for`). Never stricter than the query, which still applies the whole
/// `WHERE` after: so the result is the same rows, read faster. An applet declares the
/// fields in `Supports::filter_pushdown` and calls this with `io.early_filter()`.
pub fn read_filtered(
    path: &Path,
    schema: &Schema,
    filter: Option<&EarlyFilter>,
) -> Result<Stored, String> {
    let pushed = filter.and_then(|f| f.to_sql(&|id| column(schema, id)));
    read_where(path, pushed.as_ref())
}

/// [`read_filtered`], streamed (api-0.116): the file's meta and fields to `start`, then its
/// rows one by one to `each`; either returns `ControlFlow::Break(())` to stop. Memory stays at
/// one row (plus the file's directory table), whatever the file's size: what `locate` over a
/// large database needs (`read_filtered` holds every row).
pub fn read_filtered_each(
    path: &Path,
    schema: &Schema,
    filter: Option<&EarlyFilter>,
    start: &mut dyn FnMut(&Header) -> std::ops::ControlFlow<()>,
    each: &mut dyn FnMut(Vec<Cell>) -> std::ops::ControlFlow<()>,
) -> Result<Header, String> {
    let pushed = filter.and_then(|f| f.to_sql(&|id| column(schema, id)));
    read_each(path, pushed.as_ref(), start, each)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use gvnix_core::{FieldCost, FieldDef, PlatformSet, SchemaId, Value};
    use gvnix_plan::StageQuery;
    use gvnix_sql::{Env, FunctionRegistry};
    use std::sync::Arc;

    fn schema() -> Arc<Schema> {
        let f = |n: &str, ty| FieldDef::new(n, ty, FieldCost::Free, "");
        Arc::new(Schema::new(
            SchemaId::new("gvnix.locate", "1"),
            vec![
                f("path", LogicalType::Path),
                f("kind", LogicalType::Str),
                f("size", LogicalType::U64),
                f("mtime", LogicalType::Time),
                f("uid", LogicalType::U64),
                f("mode", LogicalType::Mode),
            ],
        ))
    }

    fn early(sql: &str, s: &Arc<Schema>) -> Option<EarlyFilter> {
        let q = StageQuery::parse(&[sql.to_string()], &[]).unwrap();
        let names: Vec<&str> = s.fields.iter().map(|f| &*f.path).collect();
        EarlyFilter::compile(
            &q.early_terms(&names),
            s,
            FunctionRegistry::builtin(),
            PlatformSet::current(),
            Env::new(1_700_000_000_000_000_000),
        )
    }

    /// The property that makes pushdown safe: for every filter, the rows read with it
    /// include every row the whole filter keeps (the store's tests check the indexes).
    #[test]
    fn a_pushed_read_keeps_every_row_the_query_keeps() {
        let s = schema();
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("updatedb/w.sqlite");
        let meta = Meta {
            applet: "updatedb".into(),
            schema: "gvnix.locate@1".into(),
            key: vec!["path".into()],
            ..Default::default()
        };
        let mut w = Writer::create(&p, meta, &stored_fields(&s)).unwrap();
        let kinds = ["file", "dir", "symlink"];
        let mut rows = Vec::new();
        for i in 0..300u64 {
            let r = vec![
                Value::Str(format!("/d{}/f{i}", i % 7).into()),
                Value::Str(kinds[(i % 3) as usize].into()),
                if i % 11 == 0 {
                    Value::Null
                } else {
                    Value::U64(i * 37 % 1000)
                },
                Value::Time(1_700_000_000_000_000_000 - (i as i64) * 3_600_000_000_000),
                Value::U64(i % 4),
                Value::U64(if i % 5 == 0 { 0o4755 } else { 0o644 }),
            ];
            w.add(&r).unwrap();
            rows.push(r);
        }
        w.finish().unwrap();
        let filters = [
            "WHERE size > 500",
            "WHERE size > 500 AND uid = 1",
            "WHERE mtime > now() - 2d",
            "WHERE kind = 'dir' OR size < 50",
            "WHERE NOT (size > 100)",
            "WHERE uid IN (0, 2) AND size IS NOT NULL",
            "WHERE uid NOT IN (0, 2)",
            "WHERE size > 100 AND path LIKE '/d3/%'",
            "WHERE NOT (size > 100 AND path LIKE '/d3/%')",
            "WHERE mode = 2541",
            "WHERE size IS NULL",
        ];
        for sql in filters {
            let f = early(sql, &s).unwrap();
            let got = read_filtered(&p, &s, Some(&f)).unwrap().rows;
            let want: Vec<Vec<Cell>> = rows
                .iter()
                .filter(|r| {
                    let mut row = f.row();
                    for (i, v) in r.iter().enumerate() {
                        row = row.set(i as u32, v.clone());
                    }
                    f.keeps(&row)
                })
                .map(|r| stored_cells(r))
                .collect();
            for w in &want {
                assert!(got.contains(w), "{sql}: a kept row was not read: {w:?}");
            }
            assert!(got.len() <= rows.len());
        }
        // a pushed term really narrows the read
        let f = early("WHERE size > 900", &s).unwrap();
        let n = read_filtered(&p, &s, Some(&f)).unwrap().rows.len();
        assert!(n > 0 && n < 50, "{n}");
        // no filter: everything
        assert_eq!(read_filtered(&p, &s, None).unwrap().rows.len(), 300);
    }

    /// The cells `read` gives back for a row of `schema()` (all fields stored).
    fn stored_cells(r: &[Value]) -> Vec<Cell> {
        r.iter().map(Cell::of).collect()
    }
}
