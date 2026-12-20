//! The plan (spec card §4). Pure: no I/O.
//!
//! §4.1: both fields are present for every run — there is no flag that narrows a row, so the
//! schema never narrows either (§4.2 gives no lowering: `opaque`; §4.3 no pushdown). The one
//! exception is the display options: `-h` and `-V` print bytes and no rows at all.

use crate::args::PwdxArgs;
use gvnix_applet_api::prelude::*;

pub fn describe(
    a: &PwdxArgs,
    _: &[Arc<Schema>],
    _req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.display.is_some() {
        // `-h`/`-V` print text and no rows.
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    Ok(Described::rows(crate::schema::schema())
        .lowering(PlanFragment::opaque())
        .supports(Supports::default())
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::parse_words;

    #[test]
    fn the_described_schema_is_the_two_fields() {
        let a = parse_words(&["77"]);
        let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        assert_eq!(d.schema.present_names(), ["pid", "cwd"]);
        assert_eq!(d.output, OutputKind::Rows);
    }

    #[test]
    fn help_and_version_are_bytes() {
        for w in [&["-h"][..], &["-V"][..]] {
            let a = parse_words(w);
            let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
            assert_eq!(d.output, OutputKind::Bytes, "{w:?}");
        }
    }

    #[test]
    fn the_plan_is_opaque_and_pushes_nothing_down() {
        // §4.2 `opaque`, §4.3 no support: the rows are made by reading the named processes,
        // which no part of a query can express.
        let a = parse_words(&["77", "1"]);
        let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        assert_eq!(d.schema.id.to_string(), "gvnix.pwdx@1");
        assert!(!d.supports.projection_pushdown);
        assert_eq!(d.supports.filter_pushdown, FilterSupport::None);
    }
}
