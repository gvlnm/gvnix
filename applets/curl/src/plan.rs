use gvnix_applet_api::prelude::*;

/// Output schema and plan lowering (spec card §4). Pure: no I/O. The output is the response
/// body, bytes as received (`OutputKind::Bytes`); nothing maps to a plan operation.
pub fn describe(
    _: &crate::args::CurlArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema(),
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Bytes,
    })
}
