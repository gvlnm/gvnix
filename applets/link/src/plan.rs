//! Output schema, presence mask and plan lowering (spec card §4.1–§4.3). Pure: no I/O.
//!
//! `link` is an Effect with no rows (spec card §4: "No rows are produced"): the text
//! schema is always there with `line` present, but nothing is ever emitted, so the output
//! kind is `Bytes` — the kind that means "no rows to render" (as in `mkdir` without `-v`).
//! The lowering is `opaque` (§4.2): making a link is not expressible as a plan operation,
//! and nothing is pushed down (§4.3 says None).

use crate::args::LinkArgs;
use gvnix_applet_api::prelude::*;

/// The fields always present (spec card §4.1): `line` of the text schema.
pub fn activated() -> Vec<&'static str> {
    vec!["line"]
}

/// `opaque` (spec card §4.2).
pub fn lowering() -> PlanFragment {
    PlanFragment::opaque()
}

pub fn describe(
    _: &LinkArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let schema = Arc::new(
        crate::schema::schema()
            .with_present(&activated())
            .map_err(PlanError::new)?,
    );
    Ok(Described {
        schema,
        lowering: lowering(),
        supports: Supports::default(),
        output: OutputKind::Bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d() -> Described {
        let a = crate::args::parse(
            &crate::args::matches_for(&["a", "b"]),
            &crate::args::ctx_for(&["a", "b"]),
        )
        .expect("parse");
        describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    /// G3 item 3, spec card §4.1: `line` is always present, whatever the arguments — the
    /// arguments cannot change the mask because the command has no flags to read.
    #[test]
    fn the_mask_is_the_card_s() {
        let s = d();
        assert_eq!(s.schema.present_names(), ["line"]);
        assert_eq!(s.schema.id.to_string(), "gvnix.text@1");
    }

    /// Spec card §4.2/§4.3: an opaque fragment, no pushdown, and no rows ever.
    #[test]
    fn the_plan_fragment_is_opaque_and_nothing_is_pushed_down() {
        let s = d();
        assert_eq!(s.lowering, PlanFragment::opaque());
        assert!(!s.supports.projection_pushdown);
        assert_eq!(s.supports.filter_pushdown, FilterSupport::None);
        assert_eq!(s.output, OutputKind::Bytes);
    }
}
