use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
/// `tsort` is a transform with no option that changes its output shape: it reads a stream of
/// tokens and writes one line per node, so no argument maps to a plan operation (§4.2 says
/// `opaque`) and nothing is pushed down (§4.3). The output kind is bytes, as in
/// `cat`/`echo`/`basename`/`dirname`: what `run()` produces is the name of a node and its
/// newline, and the core decides how to frame them.
pub fn describe(
    _: &crate::args::TsortArgs,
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

    /// Spec card §4.1: `line` is the only field present, for every argument vector. The
    /// output is the nodes, so nothing ever makes `lineno` present.
    #[test]
    fn only_line_is_present_whatever_the_arguments_are() {
        for a in [
            &[][..],
            &["-"][..],
            &["graph.txt"][..],
            &["--", "graph.txt"][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            let s = d(a).schema;
            assert_eq!(s.id.applet, "gvnix.text", "{a:?}");
            assert_eq!(s.present_names(), vec!["line"], "{a:?}");
        }
    }

    /// Card §4.2 and §4.3.
    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for a in &[&[][..], &["-"][..], &["graph.txt"][..], &["--", "-"][..]] {
            assert_eq!(d(a).lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(d(a).supports, Supports::default(), "{a:?}");
            assert_eq!(d(a).output, OutputKind::Bytes, "{a:?}");
        }
    }

    /// A text transform reads bytes: what it writes does not depend on the schema the
    /// previous stage announced, nor on what the consumer asks for.
    #[test]
    fn ignores_any_announced_input_schema() {
        let a = crate::args::parse(&crate::args::matches_for(&[]), &crate::args::ctx_for(&[]))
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
            assert_eq!(with_input.supports, Supports::default());
        }
    }
}
