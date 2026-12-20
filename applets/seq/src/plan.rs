use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `seq` is a source: it announces `coreutils.seq@1` with both fields present for every
/// argument vector (§4.1 — no flag turns one off, and `-f`/`-w` only change how `line`
/// reads). Nothing about a sequence maps onto a plan operation (§4.2 `opaque`): its length
/// is a property of the operands, and `seq 5 1` prints nothing while `seq 1 5` prints
/// five. Nothing is pushed down (§4.3): honouring `req.fields` would change the text,
/// which is the whole point of the applet.
///
/// One thing does depend on the arguments, and must: the **type** of `n` (spec card §4,
/// "I64 when every operand is an integer"). `run()` has always emitted `Value::I64` for
/// those rows and `Value::F64` for the rest; the announced type said F64 for all of them,
/// so the planner typed the column wrong: `help seq --schema 3` showed `n F64`, and
/// `seq 3 --sql "WHERE n = 'x'"` explained a refusal about a column that holds integers.
/// `args::Invocation::n_type` is the one answer both sides use.
///
/// `output` is `Rows`: the stage produces the rows of `coreutils.seq@1`, each carrying the
/// text GNU prints for its value, and its own `TextFormatter` (`text::SeqText`, 04 §9) is
/// what puts the separator between them and ends the stream. An earlier revision of this
/// applet passed bytes through instead, because the core applied a producer's text rendering
/// only at a terminal or a non-gvnix consumer and the default row rendering (fields
/// tab-separated, one line per row) is not the text of any `seq` argument
/// vector; api-0.9 made the producer's formatter the one used at a text boundary, which is
/// what the spec card describes.
pub fn describe(
    a: &crate::args::SeqArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    // A run with no sequence to look at — `--help`, `--version`, a rejected `-f` — keeps
    // the §4 base type: those argument vectors emit no row, and `run()` reports text.
    let n_ty = match a {
        crate::args::SeqArgs::Seq(inv) => inv.n_type(),
        _ => LogicalType::F64,
    };
    Ok(Described {
        schema: crate::schema::schema(n_ty)?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::SEQ;

    fn d(args: &[&str]) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    /// Spec card §4/§4.1: the same id, the same mask and the same lowering for every
    /// argument vector — including the `-f`/`-w` forms, which change only the text of
    /// `line`. The one thing the arguments decide is the type of `n`, asserted below
    /// (`describe` answers the same question as `run`, and this reads it through
    /// `describe`).
    #[test]
    fn the_mask_and_lowering_do_not_depend_on_the_arguments() {
        for a in [
            &["5"][..],
            &["3", "7"],
            &["1", "2", "9"],
            &["-w", "8", "11"],
            &["-s", ",", "1", "3"],
            &["-f", "%.3f", "1", "3"],
            &["-f", "", "1", "3"], // the format error is reported when it runs
            &["1", "0.5", "3"],
            &["--help"],
        ] {
            let s = d(a).schema;
            assert_eq!(s.id.to_string(), "coreutils.seq@1", "{a:?}");
            assert_eq!(s.present_names(), vec!["n", "line"], "{a:?}");
            assert_eq!(s.fields.len(), 2, "{a:?}");
        }
    }

    /// Spec card §4: `describe()` announces the type `args::Invocation::n_type` answers —
    /// the table of argument vectors and what each one decides is in
    /// `args::tests::n_type_follows_the_operands_and_not_the_format`; this is the wiring, one
    /// case per arm of the decision plus the one argument vector that has no sequence.
    #[test]
    fn n_is_typed_as_the_rows_carry_it() {
        for (args, want) in [
            (&["3"][..], "I64"),
            (&["1", "0.5", "3"], "F64"),
            (&["1", "inf"], "F64"),
            (&["9223372036854775808"], "F64"),
            (&["--help"], "F64"),
        ] {
            let s = d(args).schema;
            let got = s.fields[SEQ::N as usize].ty;
            assert_eq!(
                format!("{got:?}"),
                want,
                "{args:?}: announced type of n ({got:?})"
            );
            // the rest of the schema is the §4 schema, type aside
            assert_eq!(s.id.to_string(), "coreutils.seq@1", "{args:?}");
            assert_eq!(s.present_names(), vec!["n", "line"], "{args:?}");
            assert_eq!(
                s.fields[SEQ::LINE as usize].ty,
                LogicalType::Str,
                "{args:?}"
            );
        }
    }

    /// Spec card §4.2/§4.3: opaque lowering, nothing pushed down; and rows, rendered to
    /// GNU's text by this applet's own formatter (see the note above).
    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for a in &[&["5"][..], &["1", "2", "9"][..], &["-w", "1", "9"][..]] {
            let got = d(a);
            assert_eq!(got.lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(got.supports, Supports::default(), "{a:?}");
            assert_eq!(got.output, OutputKind::Rows, "{a:?}");
        }
    }

    /// A `--select` reaches us as `req.fields` and changes nothing: `seq` computes both
    /// fields either way (no pushdown, §4.3), and a `seq` stage has no input schema to
    /// inherit anything from.
    #[test]
    fn ignores_the_request_and_any_input_schema() {
        let a = crate::args::parse(
            &crate::args::matches_for(&["5"]),
            &crate::args::ctx_for(&["5"]),
        )
        .expect("parse");
        for fields in [
            None,
            Some(vec!["n".into()]),
            Some(vec!["line".into()]),
            Some(vec!["nope".into()]),
        ] {
            for input in [vec![], vec![Schema::text()]] {
                let out = describe(
                    &a,
                    &input,
                    &Requirements {
                        fields: fields.clone(),
                        ..Default::default()
                    },
                    &PlanCtx::default(),
                )
                .expect("describe");
                assert_eq!(out.schema.present_names(), vec!["n", "line"]);
            }
        }
    }
}
