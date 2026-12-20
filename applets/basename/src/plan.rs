use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
/// `basename` is a source: it writes one line per NAME operand, no argument maps to a plan
/// operation (spec card §4.2 says `opaque`), and nothing is pushed down (§4.3).
pub fn describe(
    _: &crate::args::BasenameArgs,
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

    /// Spec card §4.1: `line` is the only field present, for every argument vector; no flag
    /// activates anything else.
    #[test]
    fn only_line_is_present_whatever_the_arguments_are() {
        for a in [
            &["x"][..],
            &["x", "y"][..],
            &["-a", "x", "y"][..],
            &["-s", ".h", "x.h"][..],
            &["-z", "x"][..],
            &["--multiple", "--zero", "x", "y"][..],
        ] {
            let s = d(a).schema;
            assert_eq!(s.id.applet, "gvnix.text", "{a:?}");
            assert_eq!(s.present_names(), vec!["line"], "{a:?}");
        }
    }

    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for a in &[
            &["x"][..],
            &["-a", "x", "y"][..],
            &["-s", ".h", "x"][..],
            &["-z", "x"][..],
        ] {
            assert_eq!(d(a).lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(d(a).supports, Supports::default(), "{a:?}");
            assert_eq!(d(a).output, OutputKind::Bytes, "{a:?}");
        }
    }

    /// A source stage ignores any announced input schema: the output does not depend on it.
    #[test]
    fn ignores_any_announced_input_schema() {
        let a = crate::args::parse(
            &crate::args::matches_for(&["x"]),
            &crate::args::ctx_for(&["x"]),
        )
        .expect("parse");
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
