use gvnix_applet_api::prelude::*;
use gvnix_archive::zip;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
pub fn describe(
    a: &crate::args::UnzipArgs,
    _: &[Arc<Schema>],
    r: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.lists() {
        zip::describe(r)
    } else {
        Ok(gvnix_compress::program::bytes())
    }
}
