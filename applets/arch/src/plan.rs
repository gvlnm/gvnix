use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `arch` is a source with the shared text schema (`gvnix.text@1`, spec card §4: no custom
/// fields, the only field ever present is `line`, §4.1 — the same shape `echo`'s suite has).
/// It reads no input and no argument of it maps to a plan operation, so the lowering is
/// `opaque` (§4.2) and nothing is pushed down (§4.3).
pub fn describe(
    _: &crate::args::ArchArgs,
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
        describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    /// Spec card §4.1: `line` is the only field present, for every argument vector.
    #[test]
    fn only_line_is_present_whatever_the_arguments_are() {
        for a in [&[][..], &["--"][..], &["--help"][..], &["--version"][..]] {
            let s = d(a).schema;
            assert_eq!(s.id.applet, "gvnix.text", "{a:?}");
            assert_eq!(s.present_names(), vec!["line"], "{a:?}");
        }
    }

    /// Spec card §4.2/§4.3: no plan operation, nothing pushed down.
    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for a in [&[][..], &["--help"][..], &["--version"][..]] {
            let x = d(a);
            assert_eq!(x.lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(x.supports, Supports::default(), "{a:?}");
            assert_eq!(x.output, OutputKind::Bytes, "{a:?}");
        }
    }

    /// `arch` is a source: an announced input schema changes nothing.
    #[test]
    fn ignores_any_announced_input_schema() {
        let m = crate::args::matches_for(&[]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&[])).expect("parse");
        for input in [
            vec![],
            vec![Schema::text()],
            vec![Schema::err()],
            vec![Schema::text(), Schema::err()],
        ] {
            let x = describe(
                &a,
                &input,
                &Requirements {
                    fields: Some(vec!["line".into()]),
                    ..Default::default()
                },
                &PlanCtx::default(),
            )
            .expect("describe");
            assert_eq!(x.schema.present_names(), vec!["line"]);
            assert_eq!(x.lowering, PlanFragment::Opaque);
        }
    }
}
