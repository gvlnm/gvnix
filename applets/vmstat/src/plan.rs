use gvnix_applet_api::prelude::*;

use crate::args::Mode;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// The default report describes `gvnix.vmstat@1` rows; everything else (`-h`, `-V`, and the
/// text-only `-f -m -s -d -D -p` modes of the card §4) keeps `Schema::text()` and the run
/// writes its own bytes, like `pidof`'s help.
pub fn describe(
    a: &crate::args::VmstatArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.display.is_some() || a.mode != Mode::Report {
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    let schema = crate::schema::schema(a.active, a.timestamp)?;
    Ok(Described::rows(schema)
        .lowering(PlanFragment::opaque())
        .supports(Supports::default())
        .build())
}
