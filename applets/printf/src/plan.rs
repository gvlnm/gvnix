use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
/// Nothing of `printf` maps to a plan operation — its operands are data, not paths, and it
/// reads nothing — so the lowering is `opaque` (§4.2) and there is no pushdown (§4.3).
/// The output is bytes, not rows: `%c` and the escapes can produce any byte at all.
pub fn describe(
    _: &crate::args::PrintfArgs,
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
