//! Output schema and plan (docs/applets/pidof.md §4). Pure: no I/O.

use crate::args::PidofArgs;
use gvnix_applet_api::prelude::*;

/// The rows are `proc.pidof@1` with all three fields present (§4.1). §4.2 gives no plan
/// lowering and §4.3 no pushdown, so the plan is opaque and the schema never narrows: what a
/// run matches is decided by the operands, not by what a query names.
pub fn describe(
    a: &PidofArgs,
    _: &[Arc<Schema>],
    _req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.display.is_some() {
        // `-h` prints text and no rows.
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    Ok(Described::rows(crate::schema::schema()?)
        .lowering(PlanFragment::opaque())
        .supports(Supports::default())
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::parse_words;

    #[test]
    fn the_described_schema_is_the_three_fields() {
        let a = parse_words(&["sleep"]);
        let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        assert_eq!(d.schema.present_names(), ["pid", "comm", "program"]);
        assert_eq!(d.output, OutputKind::Rows);
    }

    #[test]
    fn help_is_bytes() {
        let a = parse_words(&["-h"]);
        let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        assert_eq!(d.output, OutputKind::Bytes);
    }

    #[test]
    fn a_query_naming_a_field_that_is_not_there_is_a_plan_error() {
        // `--select nope` reaches `with_present`, which is where an unknown field fails. The
        // card's §4.1 has no activation to widen: the three fields are always all present.
        let s = crate::schema::PIDOF::schema();
        assert!(s.with_present(&["pid", "nope"]).is_err());
        assert_eq!(
            s.with_present(&["program", "pid"]).unwrap().present_names(),
            ["pid", "program"]
        );
    }
}
