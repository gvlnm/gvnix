use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `chown` is an Effect: it reads no port, no argument maps to a plan operation (§4.2
/// says `opaque`), and nothing is pushed down (§4.3 says None), so the mask is exactly
/// §4.1 — the four fields are present with `-v` or `-c` and never otherwise. Rows are
/// produced only for the files those flags report, which is also the only case `output`
/// is `Rows`; without them the stage writes nothing at all, and `Bytes` is the kind that
/// means "no rows to render" (as in `chmod` and `mkdir`).
pub fn describe(
    a: &crate::args::ChownArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let report = a.verbose || a.changes;
    Ok(Described {
        schema: crate::schema::with_present(report)?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: if report {
            OutputKind::Rows
        } else {
            OutputKind::Bytes
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// G3 item 3, spec card §4.1: the mask for the two field-activating flags.
    #[test]
    fn the_mask_is_the_activation_table() {
        const ALL: [&str; 4] = ["path", "old_owner", "new_owner", "changed"];
        assert_eq!(present(&["root", "f"]), Vec::<String>::new());
        assert_eq!(present(&["-R", "root", "d"]), Vec::<String>::new());
        assert_eq!(present(&["-f", "root", "f"]), Vec::<String>::new());
        assert_eq!(
            present(&["-h", "--dereference", "root", "f"]),
            Vec::<String>::new()
        );
        assert_eq!(present(&["--reference", "r", "f"]), Vec::<String>::new());
        assert_eq!(present(&["--from=root", "root", "f"]), Vec::<String>::new());
        assert_eq!(present(&["-v", "root", "f"]), ALL);
        assert_eq!(present(&["--verbose", "root", "f"]), ALL);
        assert_eq!(present(&["-c", "root", "f"]), ALL);
        assert_eq!(present(&["--changes", "root", "f"]), ALL);
        assert_eq!(present(&["-cvf", "-R", "root", "d"]), ALL, "combined flags");
    }

    /// Spec card §4/§4.2/§4.3: the schema itself, an opaque lowering, no pushdown.
    #[test]
    fn the_schema_lowering_and_support_are_the_cards() {
        for args in [
            &["root", "f"][..],
            &["-Rv", "1000:50", "d"][..],
            &["-c", "--reference=r", "f"][..],
        ] {
            let x = d(args);
            assert_eq!(x.schema.id.to_string(), "coreutils.chown@1", "{args:?}");
            assert_eq!(x.schema.fields.len(), 4, "{args:?}");
            assert_eq!(x.lowering, PlanFragment::Opaque, "{args:?}");
            assert_eq!(x.supports, Supports::default(), "{args:?}");
        }
        assert_eq!(d(&["-v", "root", "f"]).output, OutputKind::Rows);
        assert_eq!(d(&["-c", "root", "f"]).output, OutputKind::Rows);
        assert_eq!(d(&["root", "f"]).output, OutputKind::Bytes);
    }

    /// No pushdown (card §4.3): a field a query names does not widen the mask; the core
    /// reports a query that reads a field the stage does not make present (04 §2.2).
    #[test]
    fn a_requested_field_does_not_widen_the_mask() {
        let args = &["-R", "root", "d"];
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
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

    /// `chown` reads no port (card: `Input ports: none`), so an announced input schema
    /// changes nothing.
    #[test]
    fn input_schemas_are_ignored() {
        let args = &["-v", "root", "f"];
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        for input in [
            vec![],
            vec![Schema::text()],
            vec![crate::schema::CHOWN::schema()],
        ] {
            let x = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(x.schema.present_names().len(), 4);
        }
    }
}
