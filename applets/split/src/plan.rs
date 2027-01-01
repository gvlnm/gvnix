use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `split` is a Sink: it writes its pieces to files and passes nothing through, so no
/// argument maps to a plan operation (§4.2 says `opaque`) and nothing is pushed down
/// (§4.3 says None) — the mask is exactly §4.1: `line` is present with `--verbose`
/// (the `creating file 'xaa'` diagnostics) and never otherwise. Rows exist only for those
/// diagnostics, which is also the only case `output` is `Rows`; with no `--verbose` the
/// stage writes nothing at all, and `Bytes` is the kind that means "no rows to render"
/// (as in `mkdir`, `sleep`).
pub fn describe(
    a: &crate::args::SplitArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema(a.verbose)?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: if a.verbose {
            OutputKind::Rows
        } else {
            OutputKind::Bytes
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plan of an accepted argument vector: the option layer's answer, then `describe`.
    fn d(args: &[&str]) -> Described {
        describe(
            &parse_args(args),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    fn parse_args(args: &[&str]) -> crate::args::SplitArgs {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("split").chain(args.iter().copied()))
            .expect("args");
        let ctx = ParseCtx {
            prog: "split".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        crate::args::parse(&m, &ctx).expect("parse")
    }

    /// G3 item 3, spec card §4.1: the presence mask for the one field-activating flag.
    #[test]
    fn the_mask_is_the_activation_table() {
        assert_eq!(d(&[]).schema.present_names().len(), 0);
        assert_eq!(d(&["--verbose"]).schema.present_names(), vec!["line"]);
        // the long form and the combination with other flags are the same
        assert_eq!(
            d(&["-l", "2", "--verbose"]).schema.present_names(),
            vec!["line"]
        );
    }

    /// Spec card §4.2: `opaque` for every argument vector — a sink's pieces are files,
    /// and no plan operation describes "split the input into N files".
    #[test]
    fn the_lowering_is_opaque_for_every_flag() {
        for args in [
            &[][..],
            &["-l", "2"][..],
            &["-b", "10"][..],
            &["-C", "10"][..],
            &["-n", "3"][..],
            &["-n", "l/3"][..],
            &["-n", "r/3"][..],
            &["-e", "-n", "10"][..],
            &["--verbose"][..],
            &["-a", "1", "-d"][..],
            &["in.txt", "pre"][..],
        ] {
            assert_eq!(d(args).lowering, PlanFragment::Opaque, "{args:?}");
        }
    }

    /// Spec card §4.3: no pushdown is claimed.
    #[test]
    fn no_pushdown_is_claimed() {
        for args in [&[], &["--verbose"][..], &["-n", "5"][..]] {
            let got = d(args);
            assert_eq!(got.supports, Supports::default(), "{args:?}");
        }
    }

    /// The stage produces rows only for `--verbose`; otherwise it writes nothing to the
    /// output port at all.
    #[test]
    fn the_output_kind_follows_verbose() {
        assert_eq!(d(&[]).output, OutputKind::Bytes);
        assert_eq!(d(&["--verbose"]).output, OutputKind::Rows);
    }

    /// A structured or text upstream changes nothing: `split` reads bytes (spec card §4).
    #[test]
    fn the_input_schema_does_not_change_the_answer() {
        // A structured or text upstream changes nothing: `split` reads bytes (spec card §4).
        let a = parse_args(&["--verbose"]);
        let plain =
            describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe");
        let typed = describe(
            &a,
            &[Schema::text()],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe");
        assert_eq!(plain.schema.present_names(), vec!["line"]);
        assert_eq!(typed.schema.present_names(), plain.schema.present_names());
        assert_eq!(typed.lowering, plain.lowering);
    }

    #[test]
    fn a_projection_request_does_not_widen_the_mask() {
        let a = parse_args(&[]);
        let req = Requirements {
            fields: Some(vec!["line".to_string()]),
            filters: Vec::new(),
            ..Default::default()
        };
        let got = describe(&a, &[], &req, &PlanCtx::default()).expect("describe");
        assert_eq!(got.schema.present_names().len(), 0);
    }
}
