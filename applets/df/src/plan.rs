//! Output schema, presence mask and plan lowering (spec card §4.1–§4.3). Pure: no I/O.

use crate::args::{Column, DfArgs};
use crate::schema::DF;
use gvnix_applet_api::prelude::*;

/// The field a column shows (spec card §4.1's activation table is this map, in the
/// order `field_list` built).
pub fn column_field(c: Column) -> &'static str {
    match c {
        Column::Source => "source",
        Column::Fstype => "fstype",
        Column::Size => "size",
        Column::Used => "used",
        Column::Avail => "avail",
        Column::Pct => "use_pct",
        Column::Itotal => "itotal",
        Column::Iused => "iused",
        Column::Iavail => "iavail",
        Column::IusePct => "iuse_pct",
        Column::File => "file",
        Column::Target => "target",
    }
}

/// The fields the arguments activate (spec card §4.1).
pub fn activated(a: &DfArgs) -> Vec<&'static str> {
    a.columns.iter().map(|c| column_field(*c)).collect()
}

/// `-t`/`-x` → `fstype IN (…)` / `NOT IN (…)` (spec card §4.2).
///
/// `PlanFragment` builds a filter on one value (`filter_eq`) or a regex, not a list, so an
/// `IN`/`NOT IN` of several types is not expressible: `CONTRACT_REQUEST.md` §1 asks for
/// `filter_in`/`filter_not_in`, and those cases lower to `Opaque` until it exists.
pub fn lowering(a: &DfArgs) -> PlanFragment {
    if a.types.len() == 1 && a.exclude_types.is_empty() {
        let t = String::from_utf8_lossy(&a.types[0]).into_owned(); // lint: allow(lossy) a mount type name is what the kernel wrote in mountinfo: ASCII
        return PlanFragment::filter_eq("fstype", t);
    }
    if a.types.is_empty() && !a.exclude_types.is_empty() {
        // A plain exclusion: `fstype NOT IN (…)`.
        return PlanFragment::opaque();
    }
    if a.types.is_empty() && a.exclude_types.is_empty() {
        return PlanFragment::none();
    }
    PlanFragment::opaque()
}

/// The field names of this schema, as `&'static str` for a pushdown answer.
const FIELDS: &[&str] = &[
    "source", "fstype", "size", "used", "avail", "use_pct", "itotal", "iused", "iavail",
    "iuse_pct", "target", "file",
];

fn known(name: &str) -> Option<&'static str> {
    FIELDS.iter().copied().find(|f| *f == name)
}

pub fn describe(
    a: &DfArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let present: Vec<&'static str> = match &req.fields {
        // what the arguments activate (the formatter renders exactly that)
        None => activated(a),
        // pushdown: exactly what downstream reads; names this schema lacks are the core's
        Some(fields) => fields.iter().filter_map(|f| known(f)).collect(),
    };
    let schema = DF.with_present(&present).map_err(PlanError::new)?;
    Ok(Described::rows(Arc::new(schema))
        .lowering(lowering(a))
        .supports(Supports {
            projection_pushdown: true,
            // Every field of a row comes from the same `statfs`: nothing about a file
            // system is known before its usage is read. `-t`/`-x` are this stage's own
            // selection, not a pushed-down `WHERE`.
            filter_pushdown: FilterSupport::None,
        })
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(argv: &[&str]) -> DfArgs {
        crate::args::parsed(argv, &[]).expect("parses")
    }

    fn present(argv: &[&str], req: Option<&[&str]>) -> Vec<String> {
        let r = Requirements {
            fields: req.map(|v| v.iter().map(|s| s.to_string()).collect()),
            ..Default::default()
        };
        describe(&a(argv), &[], &r, &PlanCtx::default())
            .unwrap()
            .schema
            .present_names()
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    /// The schema's own order: `with_present` sets a mask, it does not reorder. The
    /// *display* order is `DfArgs::columns`, which `text.rs` reads.
    const ALL: [&str; 12] = [
        "source", "fstype", "size", "used", "avail", "use_pct", "itotal", "iused", "iavail",
        "iuse_pct", "target", "file",
    ];

    #[test]
    fn the_activation_table_of_the_spec_card_s_4_1() {
        assert_eq!(present(&[], None), DEF);
        assert_eq!(
            present(&["-T"], None),
            [
                "source", "fstype", "size", "used", "avail", "use_pct", "target"
            ]
        );
        // -i replaces the block fields with the inode ones (df.c:1700-1710 `header_mode`).
        assert_eq!(
            present(&["-i"], None),
            ["source", "itotal", "iused", "iavail", "iuse_pct", "target"]
        );
        // `--output` is exactly the list.
        assert_eq!(
            present(&["--output=source,pcent"], None),
            ["source", "use_pct"]
        );
        assert_eq!(present(&["--output"], None), ALL);
        // `-a`, `-l`, `--total`, `-h`, `-H`, `-B`, `-k`, `-P`, `-t`, `-x` change rows and
        // units, not fields.
        for argv in [
            vec!["-a"],
            vec!["-l"],
            vec!["--total"],
            vec!["-h"],
            vec!["-H"],
            vec!["-B", "1M"],
            vec!["-k"],
            vec!["-P"],
            vec!["-t", "ext4"],
            vec!["-x", "nfs"],
            vec!["f"],
        ] {
            assert_eq!(present(&argv, None), DEF, "{argv:?}");
        }
    }

    const DEF: [&str; 6] = ["source", "size", "used", "avail", "use_pct", "target"];

    #[test]
    fn projection_pushdown_answers_with_exactly_what_is_read() {
        assert_eq!(
            present(&["-T"], Some(&["target", "source"])),
            ["source", "target"]
        );
        // A name this schema does not have is not an answer here: the core reports it.
        assert_eq!(present(&[], Some(&["nope"])), Vec::<String>::new());
        // Pushdown asks for what it wants: a field the arguments did not put in the table
        // is still computed (the row is built from the schema, not from `columns`), which is
        // what `df -i --select size,source` shows.
        assert_eq!(
            present(&["-i"], Some(&["size", "source"])),
            ["source", "size"]
        );
    }

    #[test]
    fn one_type_pushes_down_as_one_equality() {
        let d = describe(
            &a(&["-t", "ext4"]),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .unwrap();
        assert_eq!(
            d.lowering,
            PlanFragment::filter_eq("fstype", "ext4".to_string())
        );
        assert!(d.supports.projection_pushdown);
        assert_eq!(d.supports.filter_pushdown, FilterSupport::None);
    }

    #[test]
    fn what_does_not_lower_is_opaque() {
        let l = |argv: &[&str]| lowering(&a(argv));
        assert_eq!(l(&[]), PlanFragment::none());
        assert_eq!(l(&["-x", "nfs"]), PlanFragment::opaque());
        assert_eq!(l(&["-t", "a", "-t", "b"]), PlanFragment::opaque());
        assert_eq!(l(&["-t", "a", "-x", "b"]), PlanFragment::opaque());
        // A type with bytes that are not text still lowers: the mount table is bytes.
        let d = describe(
            &a(&["-t", "\u{e9}"]),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .unwrap();
        assert!(format!("{:?}", d.lowering).contains("fstype"));
    }

    #[test]
    fn the_described_schema_declares_projection_but_no_filter_pushdown() {
        let d = describe(&a(&[]), &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        assert!(d.supports.projection_pushdown);
        assert_eq!(d.supports.filter_pushdown, FilterSupport::None);
        assert_eq!(d.schema.id, DF.id);
    }
}
