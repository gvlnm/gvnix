use gvnix_applet_api::prelude::*;

/// Output schema, presence mask and plan lowering (spec card section 4), exactly as the
/// card says: `touch` is an Effect, so it announces the text schema with **no** field
/// present (section 4.1: "always: no output"), no argument maps to a plan operation
/// (section 4.2 says `opaque`), and nothing is pushed down (section 4.3: none). `run()`
/// writes nothing at all, so the output kind is bytes: the kind that means "no rows to
/// render" (as in `sleep`, and in `chmod` without `-v`/`-c`). The description does not
/// depend on the arguments: what they choose is which files are touched and with which
/// times, never which fields exist.
pub fn describe(
    _: &crate::args::TouchArgs,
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
