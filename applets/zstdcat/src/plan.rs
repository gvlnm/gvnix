use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
pub fn describe(
    a: &crate::args::ZstdcatArgs,
    _: &[Arc<Schema>],
    r: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    gvnix_compress::zstd::describe(a, r)
}
