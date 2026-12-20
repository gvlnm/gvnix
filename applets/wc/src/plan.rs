use crate::upstream::wc::TotalWhen;
use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `wc` produces one row per input it read, plus a total row when the arguments ask for one,
/// with exactly the counts the flags selected (§4.1). It computes nothing of its input and
/// passes nothing through, so the only pushdown the spec card asks for (§4.3) is skipping
/// the *work* behind a count nobody downstream needs: the mask is §4.1's narrowed by what
/// the caller reads (`req.fields`, 04 §2.2), and `run()` reads the mask that reaches its
/// output port (`Output::schema()`, api-0.21) — see `crate::schema`.
///
/// What the text of a row shows is the flags' either way. A caller that reads text reads
/// every column the flags print, so its projection cannot drop one; a caller that reads rows
/// and projects gets the projected values rendered by the core, not our columns.
pub fn describe(
    a: &crate::args::WcArgs,
    _input: &[Arc<Schema>],
    req: &Requirements,
    ctx: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema(&a.show, req.fields.as_deref())?,
        lowering: lowering(a, ctx),
        supports: Supports {
            projection_pushdown: true,
            // Predicate pushdown (04 §2.2, api-0.28): `file` is known before the work behind
            // it — for every argument vector. Operands are named by argv; a `--files0-from`
            // list yields its names one at a time, each known before that input is opened,
            // which is the same moment `run()` would report an open failure for it. So no
            // vector declares `None`, and the reason there is none is that `wc`'s expensive
            // work per row begins at the open, and a name is never first known after it.
            //
            // `is_total` is *not* declared, though a row's total-ness is known just as early:
            // a term that reads only it (`WHERE is_total`) would be pushed, and the rows it
            // rejects are exactly the ones the total is computed from — 04 §2.2's first rule
            // would then answer "skip nothing" every time. Leaving it out keeps such a term
            // with the query stage, which is where it changes nothing.
            //
            // The stat behind the *column width* is not skipped either (run.rs): GNU computes
            // it from every operand before reading any, and `--sql` cases that keep this
            // schema are rendered by our own formatter, so a width that ignored the skipped
            // operands would change their text. 04 §2.2's second rule.
            filter_pushdown: FilterSupport::Fields(&["file"]),
        },
        output: OutputKind::Rows,
    })
}

/// Spec card §4.2. This stage *is* a `count(*)` of its input for exactly one argument
/// vector: lines is the only count selected, the stage input is the only input (no operand,
/// no `--files0-from`, so one input and no per-input rows to keep it from being a fold), no
/// total row is added (`--total=always`/`only` add one regardless of what was read), and the
/// edge carries rows (`PlanCtx::input_rows`). Anything else, `opaque`.
///
/// The fragment describes the stage for the planner; it changes no output. `count(*)` names
/// no field, so `PlanFragment::reads_fields()` is false for it (api-0.25) and the run keeps
/// reading the producer's *text*, which is what GNU counts: `ls -R d | wc -l` counts the
/// headers and the blank lines too, and a structured producer renders its rows as that text
/// for a consumer that reads text (04 §9).
fn lowering(a: &crate::args::WcArgs, ctx: &PlanCtx) -> PlanFragment {
    let only_lines = a.show.lines && a.show.number_enabled() == 1;
    let one_stage_input = a.operands.is_empty() && a.files0_from.is_none();
    let no_total_row = !matches!(a.total, TotalWhen::Always | TotalWhen::Only);
    if only_lines && one_stage_input && no_total_row && ctx.input_rows {
        PlanFragment::aggregate_count()
    } else {
        PlanFragment::opaque()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(argv: &[&str], req: Requirements) -> Described {
        d_ctx(argv, req, &PlanCtx::default())
    }

    /// The same over an edge that carries rows (api-0.24's `PlanCtx::input_rows`), which is
    /// the "structured upstream" of spec card §4.2.
    fn d_rows(argv: &[&str], req: Requirements) -> Described {
        d_ctx(
            argv,
            req,
            &PlanCtx {
                input_rows: true,
                ..Default::default()
            },
        )
    }

    fn d_ctx(argv: &[&str], req: Requirements, ctx: &PlanCtx) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
            .expect("parse");
        describe(&a, &[], &req, ctx).expect("describe")
    }

    #[test]
    fn rows_of_the_wc_schema_for_every_flag_set() {
        for argv in [
            &[][..],
            &["-c"][..],
            &["-lw"][..],
            &["-lwmcL"][..],
            &["-L"][..],
        ] {
            let got = d(argv, Requirements::default());
            assert_eq!(got.output, OutputKind::Rows, "{argv:?}");
            assert_eq!(got.schema.id.applet, "coreutils.wc", "{argv:?}");
        }
    }

    /// §4.2, every condition both ways: the lowering is `aggregate_count()` for the one
    /// argument vector that is a `count(*)` of the stage input, and `opaque` for each way of
    /// breaking one of its four conditions.
    #[test]
    fn the_lowering_is_a_count_of_the_input_for_exactly_the_one_input_line_count() {
        let count = || PlanFragment::aggregate_count();
        let opaque = || PlanFragment::opaque();
        for (argv, want) in [
            // what §4.2 asks for, and the `--total` values that add no row
            (&["-l"][..], count()),
            (&["-l", "--total=never"][..], count()),
            (&["-l", "--total=auto"][..], count()),
            // another count selected: the stage does more than count the input
            (&["-l", "-w"][..], opaque()),
            (&["-l", "-c"][..], opaque()),
            (&["-lwmcL"][..], opaque()),
            // no flag: lines, words *and* bytes (GNU's default)
            (&[][..], opaque()),
            // a count that is not lines
            (&["-w"][..], opaque()),
            (&["-c"][..], opaque()),
            // more than one input: a row per operand, not one fold
            (&["-l", "a.txt"][..], opaque()),
            (&["-l", "-"][..], opaque()),
            (&["-l", "--files0-from=list"][..], opaque()),
            // a total row whatever was read
            (&["-l", "--total=always"][..], opaque()),
            (&["-l", "--total=only"][..], opaque()),
        ] {
            assert_eq!(
                d_rows(argv, Requirements::default()).lowering,
                want,
                "{argv:?}"
            );
        }
        // …and every argument vector is `opaque` when the edge carries bytes, because then
        // the stage is reading text and no plan operation describes it.
        for argv in [
            &["-l"][..],
            &["-l", "--total=never"][..],
            &["-lwmcL"][..],
            &["-l", "a.txt"][..],
        ] {
            assert_eq!(
                d(argv, Requirements::default()).lowering,
                PlanFragment::Opaque,
                "{argv:?} on a text edge"
            );
        }
    }

    /// The mask is §4.1's narrowed by the caller's projection (§4.3). Every shape of
    /// `req.fields`, and the two ways a request differs from the flags: asking for less, and
    /// asking for a count the flags never selected.
    #[test]
    fn the_mask_is_the_flags_narrowed_by_what_the_caller_reads() {
        let list = |v: &[&str]| Some(v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        for (args, fields, want) in [
            // no requirements, and the "rendered text reads everything" form: §4.1's mask
            (
                &["-lw"][..],
                None,
                vec!["file", "lines", "words", "is_total"],
            ),
            (
                &["-lw"][..],
                list(&["lines", "words", "bytes", "file", "is_total"]),
                vec!["file", "lines", "words", "is_total"],
            ),
            // projected: the counts both sides ask for, and nothing else
            (
                &["-lwc"][..],
                list(&["bytes", "words"]),
                vec!["file", "words", "bytes", "is_total"],
            ),
            (&[][..], list(&["lines"]), vec!["file", "lines", "is_total"]),
            // a count the flags did not select is not presented because it is asked for;
            // the core answers that query at plan time, and the wording is its
            (&["-l"][..], list(&["words"]), vec!["file", "is_total"]),
            // an empty list still carries the two fields that say which row this is
            (&["-lwc"][..], list(&[]), vec!["file", "is_total"]),
        ] {
            let got = d(
                args,
                Requirements {
                    fields,
                    ..Default::default()
                },
            );
            assert_eq!(got.schema.present_names(), want, "{args:?}");
            assert!(
                got.supports.projection_pushdown,
                "§4.3: the mask is narrowed, so say so ({args:?})"
            );
            assert_eq!(got.output, OutputKind::Rows, "{args:?}");
        }
    }

    /// A projection cannot change the columns of the text: the mask only drops counts,
    /// and a caller that reads text reads every column the flags print. The text cases in
    /// `tests/golden/text.yaml` are the observable half of this; `--sql` cases that keep
    /// the schema (`WHERE`/`ORDER BY`/`LIMIT`) ask for it through `Need::AllPlus`, which is
    /// why they leave the mask as §4.1's.
    #[test]
    fn a_query_that_keeps_the_schema_leaves_the_mask_as_the_flags_make_it() {
        for args in [&["-lw"][..], &["-lwc"][..], &[][..]] {
            let flags = d(args, Requirements::default());
            // what the runner builds for `--sql "WHERE lines > 1"`: the stage's own presence
            // plus the field the predicate names
            let mut all = flags
                .schema
                .present_names()
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>();
            all.push("lines".to_string());
            let kept = d(
                args,
                Requirements {
                    fields: Some(all),
                    ..Default::default()
                },
            );
            assert_eq!(
                kept.schema.present_names(),
                flags.schema.present_names(),
                "{args:?}"
            );
        }
    }

    /// 04 §2.2 (api-0.28): the name of an input is known before it is opened, so `file` is
    /// an early field for every argument vector — operands, `-`, a list from a file, a list
    /// from the stage input, the input no operand names — and with every `--total` mode,
    /// including the ones whose total row makes the run skip nothing at runtime (run.rs).
    /// `is_total` stays out of the list, and a pushed term is not a reason to change the
    /// mask or the lowering: `describe` stays pure.
    #[test]
    fn file_is_the_early_field_for_every_argument_vector() {
        let pushdown = |argv: &[&str]| {
            describe(
                &crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
                    .expect("parse"),
                &[],
                &Requirements::default(),
                &PlanCtx::default(),
            )
            .expect("describe")
            .supports
            .filter_pushdown
        };
        for argv in [
            &[][..],
            &["-l"][..],
            &["a.txt"][..],
            &["a.txt", "b.txt"][..],
            &["-"][..],
            &["--files0-from=list"][..],
            &["--files0-from=-"][..],
            &["--total=always"][..],
            &["--total=only"][..],
            &["--total=never", "a.txt", "b.txt"][..],
        ] {
            assert_eq!(pushdown(argv), FilterSupport::Fields(&["file"]), "{argv:?}");
        }
    }

    /// Being told the terms the core pushed changes nothing about the answer: the mask, the
    /// lowering and the support stay as they were (`Requirements::filters` is informational,
    /// 04 §2.2), and the run is what applies them.
    #[test]
    fn a_pushed_term_does_not_change_what_describe_answers() {
        for argv in [
            &["-l", "a.txt", "b.txt"][..],
            &["a.txt"][..],
            &["--files0-from=list"][..],
        ] {
            let a =
                crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
                    .expect("parse");
            let plain =
                describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe");
            let told = describe(
                &a,
                &[],
                &Requirements {
                    filters: vec!["file = 'a.txt'".to_string()],
                    ..Default::default()
                },
                &PlanCtx::default(),
            )
            .expect("describe");
            assert_eq!(
                told.schema.present_names(),
                plain.schema.present_names(),
                "{argv:?}"
            );
            assert_eq!(told.lowering, plain.lowering, "{argv:?}");
            assert_eq!(
                told.supports.filter_pushdown,
                plain.supports.filter_pushdown
            );
            assert_eq!(told.output, plain.output, "{argv:?}");
        }
    }

    /// The input schema changes nothing: `wc` reads bytes, and rows reach it as text.
    #[test]
    fn the_input_schema_does_not_change_the_answer() {
        for input in [
            vec![],
            vec![Schema::text()],
            vec![crate::schema::WC.clone()],
        ] {
            let a = crate::args::parse(
                &crate::args::matches_for(&["-l"]),
                &crate::args::ctx_for(&["-l"]),
            )
            .expect("parse");
            let got = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(got.schema.present_names(), ["file", "lines", "is_total"]);
        }
    }
}
