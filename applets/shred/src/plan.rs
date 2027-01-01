use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `shred` is an Effect: it reads no port, and no argument maps to a plan operation
/// (§4.2 says `opaque`); nothing is pushed down (§4.3 says None), so the mask is exactly
/// §4.1 — `line` present, **always** (no flag activates or hides it). It writes no rows of
/// its own: `-v` text goes to stderr, as GNU does, and stdout stays empty, so `output` is
/// `Bytes` — the kind that means "no rows to render" (as in `sleep`, and `mkdir` without
/// `-v`). `describe()` is the same for every argument vector.
pub fn describe(
    _: &crate::args::ShredArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::with_present()?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema;

    fn d(args: &[&str]) -> Described {
        let a = crate::args::ShredArgs {
            operands: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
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

    /// Spec card §4/§4.1/§4.2/§4.3: the text schema with `line` present, an opaque
    /// lowering, no pushdown, and bytes out — whatever the arguments are.
    #[test]
    fn the_schema_lowering_and_support_are_the_cards() {
        for args in [&["f"][..], &["-v", "-z", "f"][..], &["-u", "f"][..]] {
            let x = d(args);
            assert_eq!(x.schema.id.applet, "gvnix.text", "{args:?}");
            assert_eq!(x.schema.present_names(), ["line"], "{args:?}");
            assert_eq!(x.lowering, PlanFragment::Opaque, "{args:?}");
            assert_eq!(x.supports, Supports::default(), "{args:?}");
            assert_eq!(x.output, OutputKind::Bytes, "{args:?}");
        }
    }

    /// No pushdown (spec card §4.3): a field a query names is not added to the mask; the
    /// core reports a query that reads a field the stage does not make present (04 §2.2).
    #[test]
    fn a_requested_field_does_not_widen_the_mask() {
        let a = crate::args::ShredArgs {
            operands: vec![OsString::from("f")],
            ..Default::default()
        };
        for fields in [
            None,
            Some(vec!["line".to_string()]),
            Some(vec!["lineno".to_string()]),
            Some(vec!["nope".to_string()]),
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
            assert_eq!(x.schema.present_names(), ["line"], "{fields:?}");
        }
    }

    /// `shred` reads no port: an announced input schema changes nothing.
    #[test]
    fn input_schemas_are_ignored() {
        let a = crate::args::ShredArgs {
            operands: vec![OsString::from("f")],
            ..Default::default()
        };
        for input in [vec![], vec![schema::schema()]] {
            let x = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(x.schema.present_names(), ["line"]);
        }
    }
}
