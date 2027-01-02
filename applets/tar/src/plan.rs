use gvnix_applet_api::prelude::*;
use gvnix_archive::tar;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
pub fn describe(
    a: &crate::args::TarArgs,
    _: &[Arc<Schema>],
    r: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.lists() {
        tar::describe(r)
    } else {
        Ok(gvnix_compress::program::bytes())
    }
}
