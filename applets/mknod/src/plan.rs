use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `mknod` is an Effect: it reads no port, and no argument maps to a plan operation
/// (§4.2 says `opaque`); nothing is pushed down (§4.3 says None), so the mask is exactly
/// §4.1 — `line` present, always, whatever the arguments. No rows are produced (§4.1:
/// "mknod prints nothing on success"), so the output kind is `Bytes`, the kind that
/// means "no rows to render" (as in `sleep` and `applets/mkfifo`).
pub fn describe(
    _: &crate::args::MknodArgs,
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

    /// G3 item 3, spec card §4.1: the mask for every argument vector — `line` present,
    /// always.
    #[test]
    fn the_mask_is_the_activation_table() {
        for args in [
            &["f", "p"][..],
            &["-m", "600", "f", "p"][..],
            &["f", "c", "1", "3"][..],
        ] {
            assert_eq!(d(args).schema.present_names(), ["line"], "{args:?}");
        }
    }

    /// Spec card §4/§4.2/§4.3: the schema itself, an opaque lowering, no pushdown.
    #[test]
    fn the_schema_lowering_and_support_are_the_cards() {
        for args in [&["f", "p"][..], &["-m", "600", "f", "c", "1", "3"][..]] {
            let x = d(args);
            assert_eq!(x.schema.id.to_string(), "gvnix.text@1", "{args:?}");
            assert_eq!(x.schema.fields.len(), 2, "{args:?}");
            assert_eq!(x.lowering, PlanFragment::Opaque, "{args:?}");
            assert_eq!(x.supports, Supports::default(), "{args:?}");
            assert_eq!(x.output, OutputKind::Bytes, "{args:?}");
        }
    }

    /// No pushdown (spec card §4.3): a field a query names is not added to the mask.
    #[test]
    fn a_requested_field_does_not_widen_the_mask() {
        let m = crate::args::matches_for(&["f", "p"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&["f", "p"])).expect("parse");
        for fields in [
            None,
            Some(vec!["line".to_string()]),
            Some(vec!["lineno".to_string()]),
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

    /// `mknod` reads no port: an announced input schema changes nothing.
    #[test]
    fn input_schemas_are_ignored() {
        let m = crate::args::matches_for(&["f", "p"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&["f", "p"])).expect("parse");
        for input in [vec![], vec![Schema::text()], vec![Schema::err()]] {
            let x = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(x.schema.present_names(), ["line"]);
        }
    }
}
