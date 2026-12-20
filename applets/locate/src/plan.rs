//! What this stage says it is (§4): `gvnix.locate@1` — or, with `-c`, the one-field count
//! row — with the attribute fields pushed into the read, and nothing else lowered.
//!
//! The `WHERE` terms are the interesting part of the plan and they are not part of the
//! command line: `locate --sql "WHERE size > 1000"` is a query over the rows this stage
//! emits, and the core hands the terms that read only the stored attributes to `run()`
//! (`StageIo::early_filter`), which sends them into the database's `WHERE`
//! (`snapshot::read_filtered`). §4's `Supports` is what makes that legal; the rows are the
//! same either way, because the query stage still applies the whole `WHERE` afterwards.
//!
//! Nothing else is lowered: `-d`, `-b`, `-i`, `-l`, `-r`, `--regex` and `-e` are all
//! `opaque` (a pattern's meaning is a byte-string question the planner cannot see into), so
//! a bare `locate src` is "no lowering".

use std::sync::Arc;

use gvnix_applet_api::prelude::*;

use crate::args::LocateArgs;
use crate::schema::{C, L};

/// §4: the fields whose every value is a column of the database, so a `WHERE` term that
/// reads only them can be answered by the file instead of by a row this stage emits.
/// `path` and `name` are stored split (and `target` as a blob), so they are filtered by the
/// query stage, not the read — `snapshot::read_filtered` skips them on its way past.
pub const PUSHED: &[&str] = &[
    "kind", "depth", "size", "mode", "uid", "gid", "mtime", "ctime", "inode", "nlink",
];

pub fn describe(
    a: &LocateArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let schema = if a.count { C::schema() } else { L::schema() };
    Ok(Described {
        schema,
        lowering: PlanFragment::opaque(),
        supports: Supports {
            // Every field is read from the file whether or not the consumer names it, so a
            // projection saves nothing here; the filter can save the whole file.
            projection_pushdown: false,
            filter_pushdown: FilterSupport::Fields(PUSHED),
        },
        output: OutputKind::Rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(argv: &[&str]) -> LocateArgs {
        let c = ParseCtx {
            prog: "locate".into(),
            args: argv.iter().skip(1).map(OsString::from).collect(),
            ..ParseCtx::default()
        };
        let m = crate::args::command()
            .try_get_matches_from(c.args.clone())
            .expect("clap accepts every word here");
        crate::args::parse(&m, &c).expect("parse")
    }

    fn described(argv: &[&str]) -> Described {
        describe(
            &args(argv),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    /// §4: the source announces the full schema, every field present, and says which fields
    /// the read can filter.
    #[test]
    fn the_default_announces_the_full_schema() {
        let d = described(&["locate", "src"]);
        assert_eq!(d.schema.id.to_string(), "gvnix.locate@1");
        assert_eq!(d.schema.fields.len(), L.fields.len());
        assert!(d.schema.present.iter().all(|p| *p), "all stored fields");
        assert_eq!(d.output, OutputKind::Rows);
        assert_eq!(
            d.supports.filter_pushdown,
            FilterSupport::Fields(&[
                "kind", "depth", "size", "mode", "uid", "gid", "mtime", "ctime", "inode", "nlink"
            ])
        );
    }

    /// §4: `-c` announces the count schema of its own name.
    #[test]
    fn count_announces_the_count_schema() {
        let d = described(&["locate", "-c", "src"]);
        assert_eq!(d.schema.id.to_string(), "gvnix.locate.count@1");
        assert_eq!(d.schema.fields.len(), 1);
        assert_eq!(&*d.schema.fields[C::COUNT as usize].path, "count");
    }

    /// §4.2: none of §2's options lower to a query-plan node; a bare run is "no lowering".
    #[test]
    fn nothing_lowers() {
        for argv in [
            &["locate", "src"][..],
            &["locate", "-b", "-i", "-l", "3", "-r", "src"][..],
            &["locate", "-d", "/a.db:/b.db", "src"][..],
            &["locate", "-c", "src"][..],
        ] {
            assert!(
                matches!(described(argv).lowering, PlanFragment::Opaque),
                "{argv:?}"
            );
        }
    }
}
