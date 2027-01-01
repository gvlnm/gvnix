use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `to` is a Sink: it writes the rows out as a file or a byte stream and passes nothing
/// through, so no argument maps to a plan operation (§4.2 "sink") and nothing is pushed down
/// (§4.3 "projection: none") — and there is no flag that turns a field on, because the stage
/// has no rows to turn them on in (§4.1: "consumes rows; no row output"). `OutputKind::Bytes`
/// is the kind that means exactly that: nothing to render, whatever `--emit` says.
pub fn describe(
    _: &crate::args::ToArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema(),
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Bytes,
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

    fn parse_args(args: &[&str]) -> crate::args::ToArgs {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("to").chain(args.iter().copied()))
            .expect("args");
        let ctx = ParseCtx {
            prog: "to".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        crate::args::parse(&m, &ctx).expect("parse")
    }

    /// Spec card §4.1: no flag activates a field, in any format or combination.
    #[test]
    fn no_argument_widens_the_mask() {
        for args in [
            &["jsonl"][..],
            &["csv"][..],
            &["csv", "--no-header"][..],
            &["tsv", "--header"][..],
            &["msgpack", "f", "--force"][..],
            &["cbor", "-", "--compress=gzip"][..],
        ] {
            let got = d(args);
            assert_eq!(got.schema.present_names().len(), 0, "{args:?}");
        }
    }

    /// Spec card §4.2: `opaque` for every argument vector — no plan operation describes
    /// "serialize the rows into a file", and `to`'s answer is not rows.
    #[test]
    fn the_lowering_is_opaque_for_every_argument() {
        for args in [
            &["jsonl"][..],
            &["csv", "out.csv"][..],
            &["bson", "-", "--force"][..],
            &["ljsonl", "--compress=zstd"][..],
        ] {
            assert_eq!(d(args).lowering, PlanFragment::Opaque, "{args:?}");
        }
    }

    /// Spec card §4.3: no pushdown is claimed; the output is bytes, never rows.
    #[test]
    fn no_pushdown_and_no_rows_out() {
        for args in [&["jsonl"][..], &["csv"][..], &["tsv", "--no-header"][..]] {
            let got = d(args);
            assert_eq!(got.supports, Supports::default(), "{args:?}");
            assert_eq!(got.output, OutputKind::Bytes, "{args:?}");
        }
    }

    /// What the input schema is does not change the answer: `to` writes what it is given, in
    /// the format it was told, and declares the text schema either way (spec card §4).
    #[test]
    fn the_input_schema_does_not_change_the_answer() {
        let a = parse_args(&["csv"]);
        let plain = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("none");
        let typed = describe(
            &a,
            &[Schema::text()],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("typed");
        assert_eq!(plain.schema.id, typed.schema.id);
        assert_eq!(plain.lowering, typed.lowering);
        assert_eq!(plain.output, typed.output);
    }

    /// A projection request changes nothing: there are no fields to project.
    #[test]
    fn a_projection_request_is_not_answered() {
        let a = parse_args(&["csv"]);
        let req = Requirements {
            fields: Some(vec!["line".to_string()]),
            filters: Vec::new(),
            ..Default::default()
        };
        let got = describe(&a, &[], &req, &PlanCtx::default()).expect("describe");
        assert_eq!(got.schema.present_names().len(), 0);
        assert_eq!(got.supports, Supports::default());
    }
}
