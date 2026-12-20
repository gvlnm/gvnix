use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `unlink` is an Effect: it reads no port, and no argument maps to a plan operation
/// (§4.2 says `opaque`); nothing is pushed down (§4.3 says None). The mask is exactly
/// §4.1 — `line` present, always — and no rows are produced (§4.1: "No rows are
/// produced"), so the output kind is `Bytes`, the kind that means "no rows to render"
/// (as in `rm` without `-v`, `mkdir` and `sleep`).
pub fn describe(
    _: &crate::args::UnlinkArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema()?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G3 item 3, spec card §4: the text schema, the opaque lowering and no pushdown,
    /// for every argument vector (`unlink` has no argument that changes any of them).
    #[test]
    fn the_description_is_the_spec_card_tables() {
        let d = describe(
            &crate::args::p(&["f"]),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe");
        assert_eq!(d.schema.id.to_string(), "gvnix.text@1");
        assert_eq!(d.schema.present_names(), ["line"], "spec card §4.1");
        assert!(matches!(d.lowering, PlanFragment::Opaque));
        assert!(!d.supports.projection_pushdown);
        assert_eq!(d.output, OutputKind::Bytes, "no rows are ever produced");
    }
}
