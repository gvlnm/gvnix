//! The output schema (spec card §4): `coreutils.du@1`, these ten fields in this order
//! (append-only). `blocks` is UNIX (it is `st_blocks`-based); the rest exist everywhere.
//!
//! `size` is what GNU measures with: disk usage in bytes, or the apparent size with
//! `--apparent-size`/`-b`. `apparent_size` is always the apparent one, so with those flags
//! the two are equal — the card's §4.1 activates it exactly then. `blocks` is the number
//! GNU prints in the first column: `size` in `--block-size` units, rounded up.

use gvnix_applet_api::prelude::*;

define_schema! {
    pub DU = "coreutils.du" @ 1 {
        path          : Path [Free] "path as given and listed (the -c row carries ‘total’)",
        size          : U64  [Stat] "disk usage in bytes, or apparent size with --apparent-size",
        apparent_size : U64  [Stat] "apparent size in bytes (usable st_size; 0 for directories)",
        blocks        : U64  [Stat] "the number as printed: size in --block-size units, rounded up"; platforms = UNIX,
        inodes        : U64  [Stat] "inodes counted (1 for the entry, plus its subtree)",
        depth         : U64  [Free] "levels below the operand; 0 is an operand itself",
        kind          : Str  [Stat] "file|dir",
        mtime         : Time [Stat] "the --time value of the entry, or the latest in its subtree",
        btime         : Time [Stat] "birth time of the entry itself; null where unknown",
        is_total      : Bool [Free] "true for the -c grand-total row",
    }
}

/// `kind` for a row: the card's two values. Everything that is not a directory counts as
/// `file` (GNU has no third class: symlinks, FIFOs and devices are counted like files).
pub fn kind_name(dir: bool) -> &'static str {
    if dir { "dir" } else { "file" }
}

/// Spec card §4.1: the fields the arguments activate, in schema order. `is_total` is not in
/// the card's table; it is present exactly when a `-c` row exists (field 10 of §4 is
/// "the -c row"), which is the only case where the field can say anything.
pub fn activated(
    all: bool,
    apparent: bool,
    inodes: bool,
    time: bool,
    total: bool,
) -> Vec<&'static str> {
    let mut v = vec!["path", "size", "blocks", "depth", "kind"];
    if apparent {
        v.push("apparent_size");
    }
    if inodes {
        v.push("inodes");
    }
    if time {
        v.push("mtime");
    }
    let _ = all;
    if total {
        v.push("is_total");
    }
    v.sort();
    v.dedup();
    v
}

/// The mask `describe()` publishes: §4.1's, narrowed by what the caller reads (04 §2.2).
/// `btime` is the one field no argument activates: it appears only when a downstream
/// consumer asks for it (the card's "downstream needs" row, e.g. a route condition).
pub fn present(
    args: &crate::args::DuArgs,
    fields: Option<&[String]>,
) -> Result<Vec<&'static str>, PlanError> {
    let want = activated(
        args.all,
        args.apparent_size,
        args.inodes,
        args.time.is_some(),
        args.total,
    );
    let asks = |n: &str| fields.is_none_or(|l| l.iter().any(|f| f == n));
    let mut v: Vec<&str> = want.into_iter().filter(|n| asks(n)).collect();
    // `btime` is in no argument's set: only a consumer that names it (`--out_...='btime >=
    // ...'`, `--sql 'SELECT btime'`) makes it present. A caller that reads *everything*
    // (`fields == None`) gets the argument set, not the optional field.
    if fields.is_some_and(|l| l.iter().any(|f| f == "btime")) {
        v.push("btime");
    }
    v.sort();
    v.dedup();
    Ok(v)
}

/// The schema with that mask.
pub fn schema(
    args: &crate::args::DuArgs,
    fields: Option<&[String]>,
) -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        DU.with_present(&present(args, fields)?)
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = DU.clone();
        assert_eq!(s.id.applet, "coreutils.du");
        assert_eq!(&*s.id.version, "1");
        let names: Vec<&str> = s.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(
            names,
            [
                "path",
                "size",
                "apparent_size",
                "blocks",
                "inodes",
                "depth",
                "kind",
                "mtime",
                "btime",
                "is_total"
            ]
        );
        assert_eq!(
            (
                DU::PATH,
                DU::SIZE,
                DU::APPARENT_SIZE,
                DU::BLOCKS,
                DU::INODES,
                DU::DEPTH,
                DU::KIND,
                DU::MTIME,
                DU::BTIME,
                DU::IS_TOTAL
            ),
            (0, 1, 2, 3, 4, 5, 6, 7, 8, 9)
        );
        let types = [
            LogicalType::Path,
            LogicalType::U64,
            LogicalType::U64,
            LogicalType::U64,
            LogicalType::U64,
            LogicalType::U64,
            LogicalType::Str,
            LogicalType::Time,
            LogicalType::Time,
            LogicalType::Bool,
        ];
        let costs = [
            FieldCost::Free,
            FieldCost::Stat,
            FieldCost::Stat,
            FieldCost::Stat,
            FieldCost::Stat,
            FieldCost::Free,
            FieldCost::Stat,
            FieldCost::Stat,
            FieldCost::Stat,
            FieldCost::Free,
        ];
        let plats = [
            PlatformSet::ALL,
            PlatformSet::ALL,
            PlatformSet::ALL,
            PlatformSet::UNIX,
            PlatformSet::ALL,
            PlatformSet::ALL,
            PlatformSet::ALL,
            PlatformSet::ALL,
            PlatformSet::ALL,
            PlatformSet::ALL,
        ];
        for (f, ((ty, cost), p)) in s.fields.iter().zip(types.into_iter().zip(costs).zip(plats)) {
            assert_eq!(f.ty, ty, "{}", f.path);
            assert_eq!(f.cost, cost, "{}", f.path);
            assert_eq!(f.platforms, p, "{}", f.path);
            assert!(!f.doc.is_empty(), "{}", f.path);
        }
    }

    fn args_for(argv: &[&str]) -> crate::args::DuArgs {
        let m = crate::args::command().get_matches_from(argv);
        crate::args::parse(&m, &crate::args::ctx_for(argv)).expect("parse")
    }

    #[test]
    fn the_default_mask_is_the_card_s_first_row() {
        let a = args_for(&["du"]);
        let s = schema(&a, None).expect("schema");
        assert_eq!(
            s.present_names(),
            ["path", "size", "blocks", "depth", "kind"]
        );
    }

    #[test]
    fn each_flag_activates_its_own_field() {
        for (argv, want) in [
            (
                &["du", "--apparent-size"][..],
                &["path", "size", "apparent_size", "blocks", "depth", "kind"][..],
            ),
            (
                &["du", "-b"][..],
                &["path", "size", "apparent_size", "blocks", "depth", "kind"][..],
            ),
            (
                &["du", "--inodes"][..],
                &["path", "size", "blocks", "inodes", "depth", "kind"][..],
            ),
            (
                &["du", "--time"][..],
                &["path", "size", "blocks", "depth", "kind", "mtime"][..],
            ),
            (
                &["du", "-c"][..],
                &["path", "size", "blocks", "depth", "kind", "is_total"][..],
            ),
            (
                &["du", "-a", "-l", "-x"][..],
                &["path", "size", "blocks", "depth", "kind"][..],
            ),
        ] {
            let a = args_for(argv);
            let s = schema(&a, None).expect("schema");
            assert_eq!(s.present_names(), want, "{argv:?}");
        }
    }

    /// §4.3: projection pushdown narrows the mask; `path`, `depth` and `kind` stay only if
    /// asked for, and `btime` appears only because the caller reads it (§4.1).
    #[test]
    fn a_projection_keeps_the_intersection_and_btime_only_when_asked() {
        let list = |v: &[&str]| Some(v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let a = args_for(&["du", "--inodes"]);
        for (fields, want) in [
            (list(&["size"]), vec!["size"]),
            (
                list(&["path", "size", "depth"]),
                vec!["path", "size", "depth"],
            ),
            // `inodes` is activated by --inodes but not read: dropped
            (list(&["size", "path"]), vec!["path", "size"]),
            // a field no argument activates, asked for by the caller: `btime` is computed
            // from the same stat, so it is presented
            (list(&["size", "btime"]), vec!["size", "btime"]),
            // asking for a field the arguments cannot provide changes nothing
            (list(&["mtime"]), vec![]),
            (list(&[]), vec![]),
        ] {
            let s = schema(&a, fields.as_deref()).expect("schema");
            assert_eq!(s.present_names(), want, "{fields:?}");
        }
    }
}
