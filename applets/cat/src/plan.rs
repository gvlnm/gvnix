use gvnix_applet_api::prelude::*;

/// Output schema and plan lowering (spec card §4). Pure: no I/O. `cat` always emits bytes:
/// without flags it is a passthrough (no plan op); with flags its rendering is opaque.
pub fn describe(
    a: &crate::args::CatArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let lowering = if a.opts.can_print_fast() {
        PlanFragment::none()
    } else {
        PlanFragment::opaque()
    };
    Ok(Described {
        schema: crate::schema::schema(),
        lowering,
        supports: Supports::default(),
        output: OutputKind::Bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(args: &[&str]) -> Described {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("cat").chain(args.iter().copied()))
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
    fn lowering_is_passthrough_without_flags_and_opaque_with() {
        assert_eq!(d(&[]).lowering, PlanFragment::None);
        assert_eq!(d(&["-u"]).lowering, PlanFragment::None);
        for f in ["-n", "-b", "-s", "-v", "-E", "-T", "-A", "-e", "-t"] {
            assert_eq!(d(&[f]).lowering, PlanFragment::Opaque, "{f}");
        }
        assert_eq!(d(&["-n"]).output, OutputKind::Bytes);
        assert_eq!(d(&[]).supports, Supports::default());
    }
}
