use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `nproc` is a source: it writes one row, no argument maps to a plan operation (spec card
/// §4.2 says `opaque` — `--all` and `--ignore=N` select *which* count is printed, and there
/// is no row to filter or project away), and nothing is pushed down (§4.3): `line` is the
/// only field and the count is the whole output. The output kind is bytes, as in
/// `cat`/`echo`/`basename`/`dirname`: what `run()` produces is the row text plus its
/// terminator, and the core decides how to frame it.
pub fn describe(
    _: &crate::args::NprocArgs,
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
    /// activates anything else (`--all` and `--ignore=N` change the number, not the schema).
    #[test]
    fn only_line_is_present_whatever_the_arguments_are() {
        for a in [
            &[][..],
            &["--all"][..],
            &["--ignore=1"][..],
            &["--all", "--ignore=999"][..],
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
        for a in [
            &[][..],
            &["--all"][..],
            &["--ignore=2"][..],
            &["--all", "--ignore=2"][..],
        ] {
            assert_eq!(d(a).lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(d(a).supports, Supports::default(), "{a:?}");
            assert_eq!(d(a).output, OutputKind::Bytes, "{a:?}");
        }
    }

    /// A query naming the field changes nothing: it is the only one there is.
    #[test]
    fn a_named_field_is_still_the_only_one() {
        let a = crate::args::parse(&crate::args::matches_for(&[]), &crate::args::ctx_for(&[]))
            .expect("parse");
        for fields in [vec!["line"], vec!["line", "lineno"], vec!["nope"]] {
            let got = describe(
                &a,
                &[Schema::text()],
                &Requirements {
                    fields: Some(fields.iter().map(|f| f.to_string()).collect()),
                    ..Default::default()
                },
                &PlanCtx::default(),
            )
            .expect("describe");
            assert_eq!(got.schema.present_names(), vec!["line"], "{fields:?}");
        }
    }

    /// `nproc` is a source: an announced input schema changes nothing.
    #[test]
    fn ignores_any_announced_input_schema() {
        let a = crate::args::parse(
            &crate::args::matches_for(&["--all"]),
            &crate::args::ctx_for(&["--all"]),
        )
        .expect("parse");
        for input in [
            vec![],
            vec![Schema::text()],
            vec![Schema::err()],
            vec![Schema::text(), Schema::err()],
        ] {
            let with_input = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(with_input.schema.present_names(), vec!["line"]);
            assert_eq!(with_input.lowering, PlanFragment::Opaque);
        }
    }
}
