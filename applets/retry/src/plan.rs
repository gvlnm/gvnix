use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
/// `--plan` prints text and runs nothing; otherwise rows of `gvnix.retry@1`, every field
/// present (§4.1), rendered by `text::RetryText` (silent in wait mode, a line per state
/// change in watch mode). Opaque, no pushdown (§4.2, §4.3).
pub fn describe(
    a: &crate::args::RetryArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.plan {
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    Ok(Described::rows(crate::schema::schema(a.capture.is_some())?)
        .lowering(PlanFragment::opaque())
        .supports(Supports::default())
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::parse_args;

    fn d(args: &[&str]) -> Described {
        describe(
            &parse_args(args).unwrap(),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .unwrap()
    }

    #[test]
    fn rows_of_the_card_or_text_for_the_plan() {
        let r = d(&["true"]);
        assert_eq!(r.schema.id.applet, "gvnix.retry");
        assert_eq!(r.schema.present_names().len(), 10);
        assert_eq!(d(&["--capture", "true"]).schema.present_names().len(), 13);
        let p = d(&["--plan", "true"]);
        assert_eq!(p.schema.id.applet, "gvnix.text");
        assert!(matches!(p.output, OutputKind::Bytes));
    }
}
