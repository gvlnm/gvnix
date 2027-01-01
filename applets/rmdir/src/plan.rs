use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `rmdir` is an Effect: it reads no port, and no argument maps to a plan operation
/// (§4.2 says `opaque`); nothing is pushed down (§4.3 says None), so the mask is exactly
/// §4.1 — `path` is present with `-v` and never otherwise. Rows are produced only for the
/// directories `-v` reports, which is also the only case `output` is `Rows`: with no `-v`
/// the stage writes nothing at all, and `Bytes` is the kind that means "no rows to render"
/// (as in `mkdir`).
pub fn describe(
    a: &crate::args::RmdirArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::with_present(a.verbose)?,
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
    use crate::schema::RMDIR;

    fn d(args: &[&str]) -> Described {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        describe(
            &a,
            &[],
            &Requirements {
                fields: None,
                filters: Vec::new(),
                ..Default::default()
            },
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    fn present(args: &[&str]) -> Vec<String> {
        d(args)
            .schema
            .present_names()
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// G3 item 3, spec card §4.1: the mask for the one field-activating flag.
    #[test]
    fn the_mask_is_the_activation_table() {
        assert_eq!(present(&["a"]), Vec::<String>::new());
        assert_eq!(present(&["-p", "a"]), Vec::<String>::new());
        assert_eq!(
            present(&["--ignore-fail-on-non-empty", "a"]),
            Vec::<String>::new()
        );
        assert_eq!(present(&["-v", "a"]), ["path"]);
        assert_eq!(present(&["--verbose", "a"]), ["path"]);
        assert_eq!(present(&["-pv", "a/b"]), ["path"]);
        assert_eq!(present(&["-vp", "a/b"]), ["path"]);
    }

    /// Spec card §4/§4.2/§4.3: the schema itself, an opaque lowering, no pushdown.
    #[test]
    fn the_schema_lowering_and_support_are_the_cards() {
        for args in [&["a"][..], &["-pv", "a/b"][..], &["-p", "x"][..]] {
            let x = d(args);
            assert_eq!(x.schema.id.to_string(), "coreutils.rmdir@1", "{args:?}");
            assert_eq!(x.schema.fields.len(), 1, "{args:?}");
            assert_eq!(x.lowering, PlanFragment::Opaque, "{args:?}");
            assert_eq!(x.supports, Supports::default(), "{args:?}");
        }
        assert_eq!(d(&["-v", "a"]).output, OutputKind::Rows);
        assert_eq!(d(&["a"]).output, OutputKind::Bytes);
        assert_eq!(d(&["-v", "a"]).schema.field_id("path"), Some(RMDIR::PATH));
    }

    /// No pushdown (spec card §4.3): a field a query names is not added to the mask; the
    /// core reports a query that reads a field the stage does not make present (04 §2.2).
    #[test]
    fn a_requested_field_does_not_widen_the_mask() {
        let m = crate::args::matches_for(&["-p", "a"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&["-p", "a"])).expect("parse");
        for fields in [
            None,
            Some(vec!["path".to_string()]),
            Some(vec!["line".to_string()]),
        ] {
            let x = describe(
                &a,
                &[],
                &Requirements {
                    fields: fields.clone(),
                    ..Default::default()
                },
                &PlanCtx::default(),
            )
            .expect("describe");
            assert!(
                x.schema.present_names().is_empty(),
                "{fields:?} must not make a field present"
            );
        }
    }

    /// `rmdir` reads no port: an announced input schema changes nothing.
    #[test]
    fn input_schemas_are_ignored() {
        let m = crate::args::matches_for(&["-v", "a"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&["-v", "a"])).expect("parse");
        for input in [vec![], vec![Schema::text()], vec![RMDIR::schema()]] {
            let x = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(x.schema.present_names(), ["path"]);
        }
    }
}
