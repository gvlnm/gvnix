use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
/// `pwd` writes one generated line (spec card §4: Kind `Source`, Input none), and no
/// argument of it maps to a plan operation — `-L`/`-P` only choose which name of the
/// same directory is printed — so the lowering is `opaque` (§4.2) and nothing is
/// pushed down (§4.3). The presence mask is the schema's (`line` only, §4.1): no
/// flag activates `lineno`, which would number a stream that does not exist.
pub fn describe(
    _: &crate::args::PwdArgs,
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

    /// Spec card §4.1: `line` is the only field present, for every argument vector;
    /// no flag (`-L`, `-P`, the operands, `--help`) activates anything else.
    #[test]
    fn only_line_is_present_whatever_the_arguments_are() {
        for a in [
            &[][..],
            &["-L"][..],
            &["-P"][..],
            &["-L", "-P"][..],
            &["x"][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            let s = d(a).schema;
            assert_eq!(s.id.applet, "gvnix.text", "{a:?}");
            assert_eq!(s.present_names(), vec!["line"], "{a:?}");
        }
    }

    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for a in [&[][..], &["-L"][..], &["-P", "x"][..]] {
            assert_eq!(d(a).lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(d(a).supports, Supports::default(), "{a:?}");
        }
    }

    /// `pwd` has no input port (card header): an upstream schema changes nothing.
    #[test]
    fn an_upstream_schema_is_ignored() {
        for a in [&[][..], &["-L"][..]] {
            let m = crate::args::matches_for(a);
            let args = crate::args::parse(&m, &crate::args::ctx_for(a)).expect("parse");
            let with_input = describe(
                &args,
                &[Schema::text()],
                &Requirements::default(),
                &PlanCtx::default(),
            )
            .expect("describe");
            assert_eq!(with_input.schema.present_names(), vec!["line"]);
            assert_eq!(with_input.lowering, PlanFragment::Opaque);
        }
    }
}
