use gvnix_applet_api::prelude::*;

/// Output schema and plan lowering (§4). `updatedb` is an Effect: it announces the full
/// schema of §4 with every field present — the schema is a database's description, not a
/// per-row decision — and lowers nothing (§4.2: `-U`, `-o`, `-v`, `-n`, `-e`, `-f`, `-B`,
/// `-l`, `-b`, `--keep`, `--plain` are all `opaque`; a bare `updatedb` is "no lowering").
/// Nothing is pushed down (§4.3: none), because the whole point of the applet is the file
/// it leaves behind, which no filter can produce more cheaply than the walk can.
///
/// The output kind is rows — one row per stored path, which is what `--sql "SELECT
/// count(*)"` counts (§4). Text prints nothing (`text::Quiet`); `-v`'s lines are raw bytes
/// the walk writes itself, in `readdir`'s order.
pub fn describe(
    _: &crate::args::UpdatedbArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema(),
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Rows,
    })
}
