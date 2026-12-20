use crate::args::{IpArgs, Mode};
use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// The object's rows (`net.link@1`, …), all fields present; `ip -V` is text.
pub fn describe(
    a: &IpArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    match a.mode {
        Mode::Version => Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        }),
        Mode::Show(obj) => Ok(Described::rows(crate::schema::schema(obj))
            .lowering(PlanFragment::opaque())
            .build()),
    }
}
