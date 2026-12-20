//! Output schema, presence mask (spec card §4.1) and plan lowering (§4.2). Pure: no I/O.
//!
//! §4.3 asks for no pushdown at all: this stage *is* the filter. The mask is §4.1's, and
//! the only lowering the card asks for is the one that says "this stage keeps the rows
//! whose `line` field matches": `PlanFragment::filter_regex("line", translated)`, exactly
//! as `sed -n '/re/p'` does (`applets/sed/src/plan.rs`).

use crate::args::GrepArgs;
use crate::args::ListMode;
use crate::args::PatSrc;
use gvnix_applet_api::prelude::*;

pub fn describe(
    a: &GrepArgs,
    input: &[Arc<Schema>],
    req: &Requirements,
    ctx: &PlanCtx,
) -> Result<Described, PlanError> {
    // §4.3: no pushdown, so neither the upstream schemas nor `req` change the answer;
    // the rows of a text edge reach `run` as bytes either way (04 §9).
    let _ = input;
    let _ = req;
    Ok(Described {
        schema: crate::schema::schema(a)?,
        lowering: lowering(a, ctx),
        supports: Supports::default(),
        output: OutputKind::Rows,
    })
}

/// §4.2: "A single `-e`/positional pattern with no context, `-c`, `-l`, `-L`, `-o`, or
/// `-m` options, on structured or text input" → the filter; everything else → `opaque`.
///
/// Two further conditions come from the API rather than the card. The edge must carry
/// rows (`PlanCtx.input_rows`, api-0.18: "describe() can no longer plan a row operation
/// that run() would then get bytes for"), and the flags that change which lines or which
/// matches the stage selects are left out of it: `-w`/`-x` match a wrapped pattern
/// (pitfall 6), `-z` splits lines at NULs, `-i` folds case by the run's codeset, `-q`
/// prints nothing. `-v` is the card's "with `NOT`" half, which no `PlanFragment`
/// helper expresses (`filter_regex` sets `negated: false`,
/// `crates/gvnix-plan/src/fragment.rs:83-90`) — CONTRACT_REQUEST.md asks for it.
fn lowering(a: &GrepArgs, ctx: &PlanCtx) -> PlanFragment {
    if !ctx.input_rows {
        return PlanFragment::opaque();
    }
    let plain = !a.invert
        && !a.word
        && !a.line_match
        && !a.ignore_case
        && !a.null_data
        && !a.quiet
        && !a.count
        && !a.only_matching
        && a.max_count.is_none()
        && a.list == ListMode::No
        && a.ctx_before.is_none()
        && a.ctx_after.is_none()
        && a.ctx_default.is_none();
    let one_pattern = a.error.is_none()
        && a.rx.len() == 1
        && a.pats.len() == 1
        && match a.pats[0] {
            PatSrc::Inline(_) => true,
            PatSrc::File(_) => false,
        };
    if plain && one_pattern {
        return PlanFragment::filter_regex("line", a.rx[0].translated());
    }
    PlanFragment::opaque()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(argv: &[&str], rows: bool) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
            .expect("parse");
        describe(
            &a,
            &[],
            &Requirements::default(),
            &PlanCtx {
                input_rows: rows,
                ..Default::default()
            },
        )
        .expect("describe")
    }

    #[test]
    fn rows_of_the_grep_schema_and_no_pushdown() {
        for argv in [
            &["x"][..],
            &["-c", "x"][..],
            &["-l", "x"][..],
            &["-n", "x"][..],
            &["-w", "x"][..],
        ] {
            let got = d(argv, false);
            assert_eq!(got.output, OutputKind::Rows, "{argv:?}");
            assert_eq!(got.schema.id.applet, "gvnix.grep", "{argv:?}");
            assert_eq!(
                got.supports,
                Supports::default(),
                "§4.3: no pushdown ({argv:?})"
            );
        }
    }

    #[test]
    fn the_mask_is_what_the_flags_make_it() {
        assert_eq!(
            d(&["x"], false).schema.present_names(),
            ["file", "line", "kind"]
        );
        assert_eq!(
            d(&["-n", "-b", "-o", "x"], false).schema.present_names(),
            ["file", "lineno", "byte_offset", "line", "match", "kind"],
        );
        assert_eq!(
            d(&["-c", "x"], false).schema.present_names(),
            ["file", "count"]
        );
        assert_eq!(d(&["-l", "x"], false).schema.present_names(), ["file"]);
    }

    #[test]
    fn only_a_plain_single_pattern_filters() {
        let is_filter =
            |argv: &[&str]| -> bool { matches!(d(argv, true).lowering, PlanFragment::Filter(_)) };
        assert!(is_filter(&["ab"]), "the operand pattern");
        assert!(is_filter(&["-e", "ab"]), "one -e");
        assert!(is_filter(&["-E", "(a|b)"]), "ERE");
        assert!(is_filter(&["-F", "a.b"]), "fixed strings");
        assert!(is_filter(&["-G", "a{2}"]), "BRE with an interval");
        for argv in [
            &["-v", "x"][..],
            &["-w", "x"][..],
            &["-x", "x"][..],
            &["-i", "x"][..],
            &["-z", "x"][..],
            &["-q", "x"][..],
            &["-c", "x"][..],
            &["-l", "x"][..],
            &["-L", "x"][..],
            &["-o", "x"][..],
            &["-m", "2", "x"][..],
            &["-A", "1", "x"][..],
            &["-B", "1", "x"][..],
            &["-C", "1", "x"][..],
            &["-e", "x", "-e", "y"][..],
            &["-f", "pf"][..],
            &["-e", "[", "x"][..],
        ] {
            assert!(!is_filter(argv), "{argv:?} must be opaque");
        }
    }

    #[test]
    fn nothing_filters_on_a_text_edge() {
        for argv in [&["x"][..], &["-E", "a|b"][..]] {
            assert_eq!(d(argv, false).lowering, PlanFragment::Opaque, "{argv:?}");
        }
    }

    #[test]
    fn the_filter_names_the_translated_pattern() {
        let argv = &["-E", "b(c|d)"];
        let a = crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
            .expect("parse");
        assert_eq!(
            d(argv, true).lowering,
            PlanFragment::filter_regex("line", a.rx[0].translated()),
        );
    }
}
