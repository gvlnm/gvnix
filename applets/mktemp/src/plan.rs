use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `mktemp` is an Effect: it reads no port, and no argument maps to a plan operation
/// (§4.2 says `opaque`) or can be pushed down (§4.3 says None) — the one line it writes is
/// a name it makes up, so a query can only look at what it printed. The mask is exactly
/// §4.1: `line`, for every argument vector; `-d`, `-u`, `-q`, `-p`, `-t` and `--suffix`
/// change what is created and what the line says, not which fields exist.
///
/// `output` is `Bytes`, as in `echo` and `tr`: the applet writes one line of text. The
/// core still turns that text into `gvnix.text` rows for `--emit`, `--select` and `--sql`,
/// honouring the mask above — which is why the row is `{line}` and not `{line,lineno}`.
pub fn describe(
    _: &crate::args::MktempArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema()?,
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

    /// G3 item 3, spec card §4.1: the same mask for every argument vector.
    #[test]
    fn the_mask_is_the_activation_table() {
        for args in [
            &[][..],
            &["-d"][..],
            &["-u"][..],
            &["-q"][..],
            &["-t", "a.XXXX"][..],
            &["-p", "."][..],
            &["--tmpdir"][..],
            &["--suffix=.txt", "fXXX"][..],
            &["-duq", "fXXX"][..],
        ] {
            let s = d(args).schema;
            assert_eq!(s.id.to_string(), "gvnix.text@1", "{args:?}");
            assert_eq!(s.present_names(), vec!["line"], "{args:?}");
        }
    }

    /// Spec card §4.2/§4.3: opaque, no pushdown, one output kind.
    #[test]
    fn the_lowering_and_support_are_the_cards() {
        for args in [&[][..], &["-d", "fXXX"][..], &["-u"][..]] {
            let x = d(args);
            assert_eq!(x.lowering, PlanFragment::Opaque, "{args:?}");
            assert_eq!(x.supports, Supports::default(), "{args:?}");
            assert_eq!(x.output, OutputKind::Bytes, "{args:?}");
        }
    }

    /// A requested field does not widen the mask (no pushdown, card §4.3); the core
    /// reports a query that reads a field the stage does not make present (04 §2.2).
    #[test]
    fn a_requested_field_does_not_widen_the_mask() {
        let m = crate::args::matches_for(&[]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&[])).expect("parse");
        for fields in [
            None,
            Some(vec!["line".to_string()]),
            Some(vec!["lineno".to_string()]),
            Some(vec!["path".to_string()]),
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
            assert_eq!(x.schema.present_names(), vec!["line"], "{fields:?}");
        }
    }

    /// `mktemp` reads no port: an announced input schema changes nothing.
    #[test]
    fn input_schemas_are_ignored() {
        let m = crate::args::matches_for(&["-d"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&["-d"])).expect("parse");
        for input in [vec![], vec![Schema::text()], vec![Schema::err()]] {
            let x = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(x.schema.present_names(), vec!["line"]);
        }
    }
}
