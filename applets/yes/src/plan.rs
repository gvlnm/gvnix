use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `yes` is a source: `gvnix.text@1` with only `line` present for every argument vector
/// (§4.1 — no flag turns a field off; the operands only change the line's words). Nothing
/// about a repeated line maps onto a plan operation (§4.2 `opaque`): what it would push
/// down, the number of lines, is not a property of the arguments at all — `yes` has no end.
/// Nothing is pushed down (§4.3).
///
/// `output` is `Bytes`, like `echo`'s: what `yes` produces is a byte stream whose lines all
/// happen to be the same one, and `run()` hands over blocks of it (spec card pitfall 6). A
/// row-reading consumer (`--emit jsonl`, `--sql`) gets those bytes decoded into rows by the
/// core, which is what keeps `GVNIX_TEST_FORCE_ROWS` a no-op here rather than a second path
/// to keep equal (04 §9.1: the applet chooses; there is nothing here to choose between).
pub fn describe(
    _: &crate::args::YesArgs,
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

    fn d(a: &[&str]) -> Described {
        let args = crate::args::YesArgs::parse_of(a);
        describe(&args, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    /// Spec card §4/§4.1/§4.2: the same schema, mask, lowering and output kind for every
    /// argument vector, including the two that print no line at all.
    #[test]
    fn describes_the_same_source_for_every_invocation() {
        for a in [
            &[][..],
            &["a", "b"][..],
            &[""][..],
            &["--", "-n"][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            let s = d(a);
            assert_eq!(s.schema.id.applet, "gvnix.text", "{a:?}");
            assert_eq!(s.schema.present_names(), vec!["line"], "{a:?}");
            assert_eq!(s.lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(s.supports, Supports::default(), "{a:?}");
            assert_eq!(s.output, OutputKind::Bytes, "{a:?}");
        }
    }

    /// A source: an announced input schema changes nothing (§4.3, no pushdown).
    #[test]
    fn ignores_any_announced_input_schema() {
        let a = crate::args::YesArgs::parse_of(&["x"]);
        for input in [
            vec![],
            vec![Schema::text()],
            vec![Schema::text(), Schema::err()],
        ] {
            let s = describe(
                &a,
                &input,
                &Requirements {
                    fields: Some(vec!["line".into()]),
                    ..Default::default()
                },
                &PlanCtx::default(),
            )
            .expect("describe");
            assert_eq!(s.schema.present_names(), vec!["line"]);
            assert_eq!(s.lowering, PlanFragment::Opaque);
        }
    }
}
