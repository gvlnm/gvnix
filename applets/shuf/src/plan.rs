//! Output schema, field activation, and plan lowering (spec card §4). Pure: no I/O.

use gvnix_applet_api::prelude::*;

pub fn describe(
    a: &crate::args::ShufArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    // §4.1: the mask the arguments activate. No pushdown is declared (§4.3), so the
    // request in `req.fields` changes nothing here: `--select line` is applied by the
    // core after this stage, from the rows this stage emits.
    let present = crate::schema::activated(a);
    let schema = crate::schema::SHUF
        .with_present(&present)
        .map_err(PlanError::new)?;
    // §4.2: `opaque`. A random order is no plan operation, and `-n K` is not `limit K`
    // of the input: which K lines survive is the shuffle's choice, so lowering it to a
    // Limit would let the stage before it stop early and answer a different question
    // (`seq 100 | shuf -n 2` must see all 100 lines).
    Ok(Described::rows(Arc::new(schema))
        .lowering(PlanFragment::opaque())
        .supports(Supports::default())
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::SHUF;

    fn d(argv: &[&str]) -> Described {
        let a = crate::args::tests::p(argv);
        describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    /// §4.1: the mask for each argument form — `-i` adds `n`, nothing else does.
    #[test]
    fn the_mask_follows_the_arguments() {
        assert_eq!(d(&[]).schema.present_names(), vec!["line", "index"]);
        assert_eq!(
            d(&["-e", "a", "b", "c"]).schema.present_names(),
            vec!["line", "index"]
        );
        assert_eq!(
            d(&["-r", "-n", "4", "f"]).schema.present_names(),
            vec!["line", "index"]
        );
        for argv in [
            &["-i", "1-9"][..],
            &["-i", "5-4"][..],
            &["-r", "-i", "1-3"][..],
            &["-i", "1-9", "-n", "2"][..],
        ] {
            assert_eq!(
                d(argv).schema.present_names(),
                vec!["line", "n", "index"],
                "{argv:?}"
            );
        }
    }

    /// §4/§4.2/§4.3: the id and field list never move; the lowering is opaque; nothing
    /// is pushed down; the stage produces rows (rendered to GNU's text by `text.rs`).
    #[test]
    fn schema_identity_lowering_and_supports() {
        for argv in [&[][..], &["-i", "1-9"][..], &["-z", "-e", "a"][..]] {
            let s = d(argv).schema;
            assert_eq!(s.id.to_string(), "coreutils.shuf@1", "{argv:?}");
            // The field list is the schema's and never moves with the arguments (§4).
            assert_eq!(s.fields.len(), SHUF.fields.len(), "{argv:?}");
            let got = d(argv);
            assert_eq!(got.lowering, PlanFragment::Opaque, "{argv:?}");
            assert_eq!(got.supports, Supports::default(), "{argv:?}");
            assert_eq!(got.output, OutputKind::Rows, "{argv:?}");
        }
    }

    /// A `--select` reaches us only as `req.fields`; with no pushdown declared the mask
    // is the arguments' (§4.1) either way, and an input schema is inherited by no one:
    // shuf permutes, it does not pass rows through.
    #[test]
    fn ignores_the_request_and_the_input_schema() {
        let a = crate::args::tests::p(&["-i", "1-9"]);
        for fields in [None, Some(vec!["line".into()]), Some(vec!["nope".into()])] {
            for input in [vec![], vec![Schema::text()]] {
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
                assert_eq!(out.schema.present_names(), vec!["line", "n", "index"]);
            }
        }
    }
}
