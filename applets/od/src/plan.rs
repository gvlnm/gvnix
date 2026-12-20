use gvnix_applet_api::prelude::*;

/// Output schema, presence mask (spec card §4.1) and plan lowering (§4.2). Pure: no I/O.
///
/// No GNU argument of `od` maps to a plan operation, so the lowering is `opaque` (§4.2),
/// and nothing is pushed down (§4.3: "None"). The schema is the text schema until rows
/// are requested (`req.fields`), when it is `gvnix.od@1` with `offset` and `bytes`
/// ([`crate::schema`], spec card §4).
pub fn describe(
    a: &crate::args::OdArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    // `--help`/`--version`: GNU prints its own text and exits — no row, and the bytes
    // are the applet's, so they go out as text like `cat`'s do.
    if a.display.is_some() {
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    Ok(Described {
        schema: crate::schema::schema(req)?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(req: &Requirements) -> Described {
        let m = crate::args::matches_for(&["od"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&["od"])).expect("parse");
        describe(&a, &[], req, &PlanCtx::default()).expect("describe")
    }

    /// Spec card §4.2/§4.3: no plan operation, nothing pushed down, rows out.
    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for req in [
            Requirements::default(),
            Requirements {
                fields: Some(vec!["offset".to_string()]),
                ..Default::default()
            },
        ] {
            let x = d(&req);
            assert_eq!(x.lowering, PlanFragment::Opaque);
            assert_eq!(x.supports, Supports::default());
            assert_eq!(x.output, OutputKind::Rows);
        }
    }

    /// `--help`/`--version`: GNU's text, not rows.
    #[test]
    fn help_and_version_describe_as_text() {
        for args in [&["od", "--help"][..], &["od", "--version"][..]] {
            let m = crate::args::matches_for(args);
            let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
            let x =
                describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe");
            assert_eq!(x.schema.id.applet, "gvnix.text", "{args:?}");
            assert_eq!(x.output, OutputKind::Bytes, "{args:?}");
            assert_eq!(x.lowering, PlanFragment::Opaque, "{args:?}");
        }
    }

    /// `od` reads bytes, never rows: an announced input schema changes nothing.
    #[test]
    fn ignores_any_announced_input_schema() {
        let m = crate::args::matches_for(&["od"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&["od"])).expect("parse");
        for input in [vec![], vec![Schema::text()], vec![Schema::err()]] {
            let x = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(x.schema.id.applet, "gvnix.text");
        }
    }
}
