use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `rm` is an Effect: it reads no port, and no argument maps to a plan operation (§4.2 says
/// `opaque`); nothing is pushed down (§4.3 says None), so the mask is exactly §4.1 —
/// `path` and `kind` are present with `-v` and never otherwise. Rows exist only for the
/// removals `-v` reports, which is also the only case `output` is `Rows`: with no `-v` the
/// stage writes nothing at all, and `Bytes` is the kind that means "no rows to render" (as
/// in `mkdir` and `sleep`).
pub fn describe(
    a: &crate::args::RmArgs,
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
    use crate::schema::RM;

    fn d(args: &[&str]) -> Described {
        describe(
            &crate::args::p(args),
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
        assert_eq!(present(&["f"]), Vec::<String>::new());
        assert_eq!(present(&["-r", "d"]), Vec::<String>::new());
        assert_eq!(present(&["-d", "e"]), Vec::<String>::new());
        assert_eq!(present(&["-f", "nope"]), Vec::<String>::new());
        assert_eq!(present(&["--one-file-system", "d"]), Vec::<String>::new());
        assert_eq!(present(&["--no-preserve-root", "/"]), Vec::<String>::new());
        assert_eq!(present(&["-v", "f"]), ["path", "kind"]);
        assert_eq!(present(&["--verbose", "f"]), ["path", "kind"]);
        assert_eq!(present(&["-rv", "d"]), ["path", "kind"]);
        assert_eq!(present(&["-vr", "d"]), ["path", "kind"]);
        assert_eq!(present(&["-rfv", "d"]), ["path", "kind"]);
    }

    /// Spec card §4/§4.2/§4.3: the schema itself, an opaque lowering, no pushdown.
    #[test]
    fn the_schema_lowering_and_support_are_the_cards() {
        for args in [
            &["f"][..],
            &["-rv", "d"][..],
            &["--no-preserve-root", "/"][..],
        ] {
            let x = d(args);
            assert_eq!(x.schema.id.to_string(), "coreutils.rm@1", "{args:?}");
            assert_eq!(x.schema.fields.len(), 2, "{args:?}");
            assert_eq!(x.lowering, PlanFragment::Opaque, "{args:?}");
            assert_eq!(x.supports, Supports::default(), "{args:?}");
        }
        assert_eq!(d(&["-v", "f"]).output, OutputKind::Rows);
        assert_eq!(d(&["f"]).output, OutputKind::Bytes);
        assert_eq!(d(&["-v", "f"]).schema.field_id("path"), Some(RM::PATH));
        assert_eq!(d(&["-v", "f"]).schema.field_id("kind"), Some(RM::KIND));
    }

    /// No pushdown (spec card §4.3): a field a query names is not added to the mask; the
    /// core reports a query that reads a field the stage does not make present (04 §2.2).
    #[test]
    fn a_requested_field_does_not_widen_the_mask() {
        let a = crate::args::p(&["-r", "d"]);
        for fields in [
            None,
            Some(vec!["path".to_string()]),
            Some(vec!["kind".to_string()]),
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
                "{fields:?} must not make a field present without -v"
            );
        }
        // with -v the mask is the same whatever is asked for
        let a = crate::args::p(&["-rv", "d"]);
        let x = describe(
            &a,
            &[],
            &Requirements {
                fields: Some(vec!["path".to_string()]),
                ..Default::default()
            },
            &PlanCtx::default(),
        )
        .expect("describe");
        assert_eq!(x.schema.present_names(), ["path", "kind"]);
    }

    /// `rm` reads no port: an announced input schema changes nothing.
    #[test]
    fn input_schemas_are_ignored() {
        for args in [&["-v", "f"][..], &["f"][..]] {
            let a = crate::args::p(args);
            for input in [vec![], vec![Schema::text()], vec![RM::schema()]] {
                let x = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                    .expect("describe");
                let want: &[&str] = if a.verbose { &["path", "kind"] } else { &[] };
                assert_eq!(x.schema.present_names(), want);
            }
        }
    }
}
