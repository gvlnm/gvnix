use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
/// `sleep` is an `Effect`: it announces the text schema with no field present (§4.1), no
/// argument maps to a plan operation (§4.2 says `opaque`), and nothing is pushed down
/// (§4.3). The output kind is bytes, as in the source applets — `run()` writes nothing at
/// all, and `Bytes` is the kind that means "no rows to render"; `describe()` is the same
/// for every argument vector, because the only thing the arguments choose is how long the
/// delay is.
pub fn describe(
    _: &crate::args::SleepArgs,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn d(args: &[&str]) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        describe(
            &a,
            &[Schema::text()],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    /// Spec card §4.1: no field is present for any argument vector — there is no output.
    #[test]
    fn no_field_is_present_whatever_the_arguments_are() {
        for a in [
            &["0"][..],
            &["0.01"][..],
            &["1h", "2m", "3s"][..],
            &["inf"][..],
            &["--", "-0"][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            let s = d(a).schema;
            assert_eq!(s.id.applet, "gvnix.text", "{a:?}");
            assert!(s.present_names().is_empty(), "{a:?}");
        }
    }

    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for a in &[&["0"][..], &["0.5"][..], &["1h", "2m"][..], &["inf"][..]] {
            assert_eq!(d(a).lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(d(a).supports, Supports::default(), "{a:?}");
            assert_eq!(d(a).output, OutputKind::Bytes, "{a:?}");
        }
    }

    /// A stage with no input ports ignores any announced input schema, and a `--select`
    /// cannot ask for a field this applet does not compute: the answer stays empty.
    #[test]
    fn ignores_any_announced_input_schema_or_request() {
        let a = crate::args::parse(
            &crate::args::matches_for(&["1"]),
            &crate::args::ctx_for(&["1"]),
        )
        .expect("parse");
        for input in [
            vec![],
            vec![Schema::text()],
            vec![Schema::err()],
            vec![Schema::text(), Schema::err()],
        ] {
            for fields in [
                None,
                Some(vec!["line".into()]),
                Some(vec!["line".into(), "lineno".into()]),
            ] {
                let out = describe(
                    &a,
                    &input,
                    &Requirements {
                        fields: fields.clone(),
                        ..Default::default()
                    },
                    &PlanCtx::default(),
                )
                .expect("describe");
                assert!(out.schema.present_names().is_empty());
                assert_eq!(out.lowering, PlanFragment::Opaque);
            }
        }
    }
}
