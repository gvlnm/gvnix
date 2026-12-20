use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `false` writes bytes (the `--help`/`--version` text, or nothing at all) and no argument of
/// it maps to a plan operation, so the lowering is `opaque` (§4.2); no pushdown (§4.3). The
/// description is the same as `true`'s in every respect: the difference between the two
/// applets is the exit status, which is not part of a description.
pub fn describe(
    _: &crate::args::FalseArgs,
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
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        describe(
            &a,
            &[Schema::text()],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    /// Spec card §4.1: `line` is the only field present, for every argument vector; neither
    /// `--help` nor `--version` activates anything else.
    #[test]
    fn only_line_is_present_whatever_the_arguments_are() {
        for a in [
            &[][..],
            &["a"][..],
            &["a", "--bogus", "-x"][..],
            &["--help"][..],
            &["--version"][..],
            &["--help", "--bogus"][..],
            &["--vers"][..],
        ] {
            let s = d(a).schema;
            assert_eq!(s.id.applet, "gvnix.text", "{a:?}");
            assert_eq!(s.present_names(), vec!["line"], "{a:?}");
        }
    }

    /// Spec card §4.2/§4.3: `opaque` lowering, nothing pushed down.
    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for a in [&[][..], &["--help"][..], &["--version"][..], &["-x"][..]] {
            assert_eq!(d(a).lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(d(a).supports, Supports::default(), "{a:?}");
            assert_eq!(d(a).output, OutputKind::Bytes, "{a:?}");
        }
    }

    /// `false` is a source with no input port (spec card header): an announced input schema
    /// changes nothing about the description.
    #[test]
    fn ignores_any_announced_input_schema() {
        let m = crate::args::matches_for(&["a"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&["a"])).expect("parse");
        for input in [
            vec![],
            vec![Schema::text()],
            vec![Schema::err()],
            vec![Schema::text(), Schema::err()],
        ] {
            let with_input = describe(
                &a,
                &input,
                &Requirements {
                    fields: Some(vec!["line".into()]),
                    ..Default::default()
                },
                &PlanCtx::default(),
            )
            .expect("describe");
            assert_eq!(with_input.schema.present_names(), vec!["line"]);
            assert_eq!(with_input.lowering, PlanFragment::Opaque);
        }
    }
}
