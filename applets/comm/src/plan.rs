use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `comm` compares two inputs and emits one row per line it printed: the line and the column
/// it belongs to (spec card §4). Nothing is passed through and nothing is computed from a
/// field, so §4.2's lowering is `opaque` and §4.3's pushdown support is none: there is no
/// work of ours that a `WHERE` could make cheaper, because the comparison of the two inputs
/// is the whole run and a row's column is known only once the inputs have been read in
/// order.
pub fn describe(
    _: &crate::args::CommArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema()?,
        lowering: PlanFragment::Opaque,
        supports: Supports::default(),
        output: OutputKind::Rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(argv: &[&str], req: Requirements) -> Described {
        let (m, ctx) = crate::args::matches_for(argv);
        let a = crate::args::parse(&m, &ctx).expect("parse");
        describe(&a, &[], &req, &PlanCtx::default()).expect("describe")
    }

    /// Spec card §4/§4.1: the two fields, always present, whatever the arguments.
    #[test]
    fn the_mask_is_the_same_for_every_argument_vector() {
        for argv in [
            vec!["a", "b"],
            vec!["-1", "a", "b"],
            vec!["-2", "-3", "a", "b"],
            vec!["--total", "-z", "a", "b"],
            vec!["--output-delimiter=;", "--check-order", "a", "b"],
        ] {
            let got = d(&argv, Requirements::default());
            assert_eq!(got.schema.present_names(), ["line", "column"], "{argv:?}");
            assert_eq!(got.output, OutputKind::Rows, "{argv:?}");
        }
    }

    /// Spec card §4.2: `opaque`, and §4.3: no pushdown.
    #[test]
    fn the_lowering_is_opaque_and_nothing_is_pushed_down() {
        let got = d(&["a", "b"], Requirements::default());
        assert_eq!(got.lowering, PlanFragment::Opaque);
        assert_eq!(
            got.supports,
            Supports {
                projection_pushdown: false,
                filter_pushdown: FilterSupport::None,
            }
        );
    }

    /// A caller that names fields changes nothing here: the card's activation table says both
    /// fields are always present, and with no pushdown declared the core runs the projection
    /// after this stage.
    #[test]
    fn a_named_field_list_does_not_narrow_the_mask() {
        let req = Requirements {
            fields: Some(vec!["line".to_string()]),
            filters: vec![],
            ..Default::default()
        };
        let got = d(&["a", "b"], req);
        assert_eq!(got.schema.present_names(), ["line", "column"]);
    }

    /// An over-filtered request still yields the card's mask; the core reports a query that
    /// reads a field the stage does not compute.
    #[test]
    fn an_unknown_requested_field_is_not_ours_to_report() {
        let req = Requirements {
            fields: Some(vec!["nope".to_string()]),
            filters: vec![],
            ..Default::default()
        };
        let got = d(&["a", "b"], req);
        assert_eq!(got.schema.present_names(), ["line", "column"]);
    }

    /// The stage reads text or rows: `InputKind::Either`, and `describe` does not look at the
    /// upstream schemas at all, so a row producer is answered exactly like a text one.
    #[test]
    fn an_upstream_schema_changes_nothing() {
        let (m, ctx) = crate::args::matches_for(&["a", "b"]);
        let a = crate::args::parse(&m, &ctx).expect("parse");
        let own = crate::schema::schema().expect("schema");
        let d =
            describe(&a, &[own], &Requirements::default(), &PlanCtx::default()).expect("describe");
        assert_eq!(d.schema.present_names(), ["line", "column"]);
    }
}
