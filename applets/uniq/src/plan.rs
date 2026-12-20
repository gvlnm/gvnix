use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// Spec card §4.2: `opaque` — `uniq` collapses only ADJACENT lines, so it is not a `GROUP
/// BY` and must not be lowered to an aggregate. Spec card §4.3: projection pushdown is
/// declared, so a query that names `count` gets it computed without `-c`, while the
/// TEXT stays what the flags select (`text.rs` takes its mask from the arguments alone);
/// no filter pushdown, because a group's `count` is known only when the group ends.
pub fn describe(
    a: &crate::args::UniqArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    // `--help`/`--version`: glibc prints its own text from inside the option loop and
    // exits — no rows (the shape `applets/uname` uses for the same case).
    if a.display.is_some() {
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::Opaque,
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    Ok(Described::rows(crate::schema::schema(a.count, req)?)
        .lowering(PlanFragment::Opaque)
        .supports(Supports {
            projection_pushdown: true,
            // Spec card §4.3: a group's size is known only when the group ends,
            // and reading the input is the work itself: there is nothing to test
            // before it.
            filter_pushdown: FilterSupport::None,
        })
        .build())
}
