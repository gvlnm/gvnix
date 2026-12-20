//! Plan time (spec card §4): the output schema, its presence mask, and the lowering.
//! Pure: no I/O.

use gvnix_applet_api::prelude::*;

use crate::args::PmapArgs;

/// Rows of `gvnix.pmap@1` (card §4), lowered opaquely (card §4.2) with no pushdown
/// (card §4.3): the mappings of a process are not a relation the core can fold into a
/// query, so the whole run goes to [`crate::run`] whatever follows it.
pub fn describe(
    a: &PmapArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described::rows(crate::schema::with_present(
        a.format == crate::args::Format::Extended,
    )?)
    .lowering(PlanFragment::opaque())
    .supports(Supports::default())
    .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Format;

    fn described(format: Format) -> Described {
        let a = PmapArgs {
            pids: vec![1],
            format,
            quiet: false,
            show_path: false,
            range_low: 0,
            range_high: u64::MAX,
            ignored_r: false,
            display: None,
        };
        describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    /// Card §4.1: `-x` is the one format that adds fields to the rows.
    #[test]
    fn the_presence_mask_follows_the_format() {
        let d = described(Format::Default);
        assert_eq!(
            d.schema.present_names(),
            ["pid", "address", "kbytes", "mode", "mapping"]
        );
        let x = described(Format::Extended);
        assert_eq!(
            x.schema.present_names(),
            [
                "pid", "address", "kbytes", "rss", "dirty", "mode", "mapping"
            ]
        );
        // `-d` and the custom formats keep the default mask (card §4.1 lists only these
        // two; NOTES.md says why their text does not come from these rows).
        for f in [Format::Device, Format::More, Format::Most] {
            assert_eq!(
                described(f).schema.present_names(),
                ["pid", "address", "kbytes", "mode", "mapping"],
                "{f:?}"
            );
        }
    }

    /// Card §4.2/§4.3: opaque lowering, no pushdown.
    #[test]
    fn the_lowering_is_opaque_and_pushes_nothing() {
        let d = described(Format::Default);
        assert!(!d.supports.projection_pushdown);
        assert!(matches!(d.supports.filter_pushdown, FilterSupport::None));
    }
}
