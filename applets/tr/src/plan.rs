use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `tr` is a byte transducer: it takes the text schema and gives the text schema back, with
/// `line`/`lineno` both present whenever rows are in play (§4.1), and its behaviour is not
/// expressible as plan operations — §4.2 says `opaque` and §4.3 says no pushdown, so there
/// is no flag that changes any of this. `Described::text_transform()` is that shape, with one
/// change marked below: `tr` writes a byte stream, not lines. `-d '\n'` and `a \n`-style
/// sets join and split lines freely, so `Output::bytes` is the only honest way to write it
/// and `OutputKind::Bytes` is the only honest way to describe it — as `cat` does. The core
/// still turns those bytes into text rows for `--emit jsonl`, `--sql` and `--select`.
pub fn describe(
    _: &crate::args::TrArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema(),
        output: OutputKind::Bytes, // gvnix: bytes, not rows — see the note above
        ..Described::text_transform()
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
            &[Schema::text()],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    #[test]
    fn text_schema_with_every_field_present() {
        let s = d(&["a-z", "A-Z"]).schema;
        assert_eq!(s.id.applet, "gvnix.text");
        assert_eq!(s.present_names(), vec!["line", "lineno"]);
    }

    /// G3 item 3: no flag of `tr` changes the presence mask or the lowering (spec card
    /// §4.1–§4.3): every flag combination is opaque.
    #[test]
    fn lowering_is_opaque_for_every_flag() {
        for args in [
            vec!["a", "b"],
            vec!["a-z", "A-Z"],
            vec!["-c", "a", "b"],
            vec!["-C", "a", "b"],
            vec!["-d", "0-9"],
            vec!["-s", " "],
            vec!["-t", "abc", "xy"],
            vec!["-ds", "a", "b"],
            vec!["-sc", "a-z"],
            vec!["--complement", "--delete", "x"],
        ] {
            let got = d(&args);
            assert_eq!(got.lowering, PlanFragment::Opaque, "{args:?}");
            assert_eq!(got.supports, Supports::default(), "{args:?}");
            assert_eq!(got.output, OutputKind::Bytes, "{args:?}");
            assert_eq!(
                got.schema.present_names(),
                vec!["line", "lineno"],
                "{args:?}"
            );
        }
    }

    /// The input edge's shape is not a flag: `tr` reads bytes and its `describe` never
    /// plans a row operation, so an upstream that sends rows is answered the same way
    /// (04 §2, `PlanCtx::input_rows`).
    #[test]
    fn describe_does_not_depend_on_the_input_or_the_request() {
        let a = crate::args::parse(
            &crate::args::matches_for(&["a-z", "A-Z"]),
            &crate::args::ctx_for(&["a-z", "A-Z"]),
        )
        .expect("parse");
        for rows in [true, false] {
            let ctx = PlanCtx {
                input_rows: rows,
                ..PlanCtx::default()
            };
            let got = describe(&a, &[], &Requirements::default(), &ctx).expect("describe");
            assert_eq!(got.lowering, PlanFragment::Opaque, "rows={rows}");
        }
    }
}
