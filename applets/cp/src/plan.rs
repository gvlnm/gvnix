use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `cp` is an Effect: it reads no port, and no argument maps to a plan operation (§4.2 says
/// `opaque`); nothing is pushed down (§4.3 says None), so the mask is exactly §4.1 — the
/// three fields are present with `-v` and never otherwise. Rows are emitted for the files
/// `-v` reports, which is also the only case `output` is `Rows`: with no `-v` the stage
/// writes nothing at all, and `Bytes` is the kind that means "no rows to render" (as in
/// `mkdir` and `sleep`).
pub fn describe(
    a: &crate::args::CpArgs,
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

    fn d(args: &[&str]) -> Described {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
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
        for args in [
            &["s", "d"][..],
            &["-r", "s", "d"][..],
            &["-a", "s", "d"][..],
            &["-p", "s", "d"][..],
            &["-l", "s", "d"][..],
            &["--parents", "s", "d"][..],
        ] {
            assert_eq!(present(args), Vec::<String>::new(), "{args:?}");
        }
        for args in [
            &["-v", "s", "d"][..],
            &["--verbose", "s", "d"][..],
            &["-av", "s", "d"][..],
        ] {
            assert_eq!(present(args), ["src", "dst", "op"], "{args:?}");
        }
    }

    /// Spec card §4/§4.2/§4.3: the schema itself, an opaque lowering, no pushdown.
    #[test]
    fn the_schema_lowering_and_support_are_the_cards() {
        for args in [
            &["s", "d"][..],
            &["-av", "s", "d"][..],
            &["-rP", "s", "d"][..],
        ] {
            let x = d(args);
            assert_eq!(x.schema.id.to_string(), "coreutils.cp@1", "{args:?}");
            assert_eq!(x.schema.fields.len(), 3, "{args:?}");
            assert_eq!(x.lowering, PlanFragment::Opaque, "{args:?}");
            assert_eq!(x.supports, Supports::default(), "{args:?}");
        }
        assert_eq!(d(&["-v", "s", "d"]).output, OutputKind::Rows);
        assert_eq!(d(&["s", "d"]).output, OutputKind::Bytes);
        use crate::schema::CP;
        assert_eq!(d(&["-v", "s", "d"]).schema.field_id("op"), Some(CP::OP));
    }

    /// No pushdown (spec card §4.3): a field a query names is not added to the mask.
    #[test]
    fn a_requested_field_does_not_widen_the_mask() {
        let m = crate::args::matches_for(&["s", "d"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&["s", "d"])).expect("parse");
        for fields in [
            None,
            Some(vec!["src".to_string()]),
            Some(vec!["op".to_string()]),
        ] {
            let x = describe(
                &a,
                &[],
                &Requirements {
                    fields: fields.clone(),
                    filters: Vec::new(),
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

    /// `cp` reads no port: an announced input schema changes nothing.
    #[test]
    fn input_schemas_are_ignored() {
        let m = crate::args::matches_for(&["-v", "s", "d"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&["-v", "s", "d"])).expect("parse");
        for input in [
            vec![],
            vec![Schema::text()],
            vec![crate::schema::CP::schema()],
        ] {
            let x = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(x.schema.present_names(), ["src", "dst", "op"]);
        }
    }
}
