use crate::schema::DATE;
use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `date` is a source with its own schema: it announces `coreutils.date@1` with both
/// fields present for every argument vector — spec card §4.1 gives no flag that turns one
/// off, and `-u`, `-d`, `-r`, `-f` and the format options change the *values*, never the
/// mask.
///
/// Nothing about a date maps onto a plan operation (§4.2 `opaque`): which instant is
/// printed comes from the arguments and the clock, not from the shape of a query. Nothing
/// is pushed down (§4.3): `text` is the whole point of the applet and is computed from the
/// format it was given, so honouring `req.fields` could only drop the field a text
/// rendering needs.
///
/// `output` is `Rows` (04 §9): the stage produces rows of `coreutils.date@1`, and its own
/// `TextFormatter` (`text::DateText`) is what writes GNU's line for each of them at a text
/// boundary. The core's default row rendering (fields tab-separated) is not the text of any
/// `date` argument vector.
pub fn describe(
    _: &crate::args::DateArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: Arc::new(
            DATE::schema()
                .with_present(&["time", "text"])
                .map_err(PlanError::new)?,
        ),
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::DATE;

    fn d(args: &[&str]) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    /// Spec card §4/§4.1: the same id, the same mask and the same lowering whatever the
    /// arguments are, including the refusals and the clock forms.
    #[test]
    fn the_mask_does_not_depend_on_the_arguments() {
        for a in [
            &[][..],
            &["-u"],
            &["+%Y"],
            &["-d", "2020-01-01"],
            &["-f", "dates.txt"],
            &["-r", "a file"],
            &["-I", "seconds"],
            &["--rfc-3339=ns"],
            &["-R"],
            &["-s", "2020-01-01"],
            &["01010000"],
            &["--help"],
        ] {
            let s = d(a).schema;
            assert_eq!(s.id.to_string(), "coreutils.date@1", "{a:?}");
            assert_eq!(s.present_names(), vec!["time", "text"], "{a:?}");
            assert_eq!(s.fields.len(), 2, "{a:?}");
            assert!(
                s.is_present(DATE::TIME) && s.is_present(DATE::TEXT),
                "{a:?}"
            );
        }
    }

    /// Spec card §4.2/§4.3: opaque lowering, nothing pushed down, rows out.
    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for a in &[&[][..], &["-u", "+%s"][..], &["-f", "f"][..]] {
            let got = d(a);
            assert_eq!(got.lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(got.supports, Supports::default(), "{a:?}");
            assert_eq!(got.output, OutputKind::Rows, "{a:?}");
        }
    }

    /// A `--select` reaches us as `req.fields` and changes nothing (§4.3, no pushdown); a
    /// `date` stage has no input schema to inherit from either.
    #[test]
    fn ignores_the_request_and_any_input_schema() {
        let a = crate::args::parse(&crate::args::matches_for(&[]), &crate::args::ctx_for(&[]))
            .expect("parse");
        for fields in [
            None,
            Some(vec!["time".into()]),
            Some(vec!["text".into()]),
            Some(vec!["nope".into()]),
        ] {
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
                assert_eq!(out.schema.present_names(), vec!["time", "text"]);
            }
        }
    }
}
