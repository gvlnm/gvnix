use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `tee` copies bytes: its output is the input, unchanged, and the FILEs are extra sinks
/// (§4.2 "Identity; files are extra sinks"), so no plan operation is lowered whatever the
/// flags. The schema is the text schema, which is what a copy of a byte stream *is*: the
/// pass-through of §4.1 runs through `InputKind::Either` being read as text (04 §9 — only
/// a stage whose input is `InputKind::Rows` is given rows), so the bytes tee emits are the
/// text rendering of anything upstream. See NOTES.md, open question 1.
pub fn describe(
    _: &crate::args::TeeArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema(),
        lowering: PlanFragment::none(),
        supports: Supports::default(),
        output: OutputKind::Bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(args: &[&str]) -> Described {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("tee").chain(args.iter().copied()))
            .expect("args");
        let a = crate::args::parse(&m, &ParseCtx::default()).expect("parse");
        describe(
            &a,
            &[Schema::text()],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    #[test]
    fn text_schema_with_every_field_present() {
        let s = d(&[]).schema;
        assert_eq!(s.id.applet, "gvnix.text");
        assert_eq!(s.present_names(), vec!["line", "lineno"]);
    }

    #[test]
    fn the_lowering_is_identity_for_every_flag() {
        // files are sinks, not plan operations (spec card §4.2)
        for args in [
            vec![],
            vec!["-a"],
            vec!["-i"],
            vec!["-p"],
            vec!["--output-error=exit"],
            vec!["--output-error=warn-nopipe"],
            vec!["a", "b"],
        ] {
            assert_eq!(d(&args).lowering, PlanFragment::None, "{args:?}");
            assert_eq!(d(&args).output, OutputKind::Bytes, "{args:?}");
        }
    }

    #[test]
    fn no_pushdown_is_claimed() {
        // §4.3 "pass-through": tee implements no projection or filter of its own; the core
        // does those around the copy.
        assert_eq!(d(&["-a"]).supports, Supports::default());
    }

    #[test]
    fn describe_does_not_need_an_input_schema() {
        let m = crate::args::command()
            .try_get_matches_from(["tee"])
            .expect("args");
        let a = crate::args::parse(&m, &ParseCtx::default()).expect("parse");
        let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe with no input port");
        assert_eq!(d.schema.id.applet, "gvnix.text");
        // and with a structured input schema: the copy is still a byte-for-byte copy of the
        // text the core renders for those rows (04 §9).
        let d = describe(
            &a,
            &[Schema::text()],
            &Requirements {
                fields: Some(vec!["line".into()]),
                filters: vec![],
                ..Default::default()
            },
            &PlanCtx::default(),
        )
        .expect("describe with a projection request");
        assert_eq!(d.schema.present_names(), vec!["line", "lineno"]);
    }
}
