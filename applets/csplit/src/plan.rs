use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `csplit` announces `coreutils.csplit@1` with both fields present for every argument
/// vector (§4.1): one row per piece, whether or not a consumer asked for rows. Nothing
/// about a split maps onto a plan operation (§4.2 `opaque`): where the pieces fall is a
/// property of the input's content, which no plan can know. Nothing is pushed down (§4.3):
/// honouring `req.fields` would change which pieces are computed, and every piece's size
/// is printed.
///
/// `output` is `Rows`: the stage produces the rows of `coreutils.csplit@1`, each carrying
/// the piece's name and size, and its own `TextFormatter` (`text::CsplitText`, 04 §9) is
/// what puts GNU's byte counts on standard output, one per line.
pub fn describe(
    a: &crate::args::CsplitArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    // A run with nothing to split — `--help`, `--version` — emits no row; the schema is
    // still the §4 one.
    let _ = a;
    Ok(Described {
        schema: crate::schema::schema()?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::a;

    fn d(args: &[&str]) -> Described {
        let a = a(args);
        describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    /// Spec card §4/§4.1/§4.2/§4.3: the same id, the same mask, the same opaque lowering
    /// and no pushdown, for every argument vector.
    #[test]
    fn the_schema_and_lowering_do_not_depend_on_the_arguments() {
        for args in [
            &["s", "4"][..],
            &["s", "/1/", "/5/"][..],
            &["-z", "s", "/1/"][..],
            &["-s", "s", "2"][..],
            &["--help"][..],
        ] {
            let got = d(args);
            let s = &got.schema;
            assert_eq!(s.id.to_string(), "coreutils.csplit@1", "{args:?}");
            assert_eq!(s.present_names(), vec!["file", "bytes"], "{args:?}");
            assert_eq!(s.fields.len(), 2, "{args:?}");
            assert_eq!(got.lowering, PlanFragment::Opaque, "{args:?}");
            assert_eq!(got.supports, Supports::default(), "{args:?}");
            assert_eq!(got.output, OutputKind::Rows, "{args:?}");
        }
    }

    /// A `--select` reaches us as `req.fields` and changes nothing (§4.3: no pushdown).
    #[test]
    fn ignores_the_request_and_any_input_schema() {
        let a = a(&["s", "4"]);
        for fields in [
            None,
            Some(vec!["file".into()]),
            Some(vec!["bytes".into()]),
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
                assert_eq!(out.schema.present_names(), vec!["file", "bytes"]);
            }
        }
    }
}
