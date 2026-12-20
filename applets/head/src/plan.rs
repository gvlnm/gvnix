use crate::args::HeadArgs;
use crate::upstream::Mode;
use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// §4: the text schema, both fields always present (§4.1); `-n N` with a plain count and a
/// single input is exactly a `limit(N)` on the row stream (§4.2), and everything else —
/// bytes, the all-but-last forms, `-z`, several operands — is `opaque`. §4.3 declares no
/// pushdown support.
pub fn describe(
    a: &HeadArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let lowering = match (a.mode, a.operands.len()) {
        // §4.2 "`-n N` (N ≥ 0, single input, no `-`)". "single input" is at most one
        // operand: with none the input is stdin, and a per-file limit is not the same thing
        // as a limit on the stream. `-z` counts NUL-delimited records, which is not a line
        // of the row stream, so it stays opaque. `Display`/`error` never reach a plan.
        (Mode::FirstLines(n), 0..=1) if a.display.is_none() && a.error.is_none() && !a.zero => {
            PlanFragment::limit(n)
        }
        _ => PlanFragment::opaque(),
    };
    Ok(Described {
        schema: crate::schema::schema(),
        lowering,
        supports: Supports::default(),
        output: OutputKind::Bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(argv: &[&str]) -> Described {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("head").chain(argv.iter().copied()))
            .expect("args");
        let ctx = ParseCtx {
            prog: "head".into(),
            args: argv.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        let a = crate::args::parse(&m, &ctx).expect("parse");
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
        for argv in [vec![], vec!["-n", "3"], vec!["-c", "-3", "f"]] {
            let s = d(&argv).schema;
            assert_eq!(s.id.applet, "gvnix.text", "{argv:?}");
            assert_eq!(s.present_names(), vec!["line", "lineno"], "{argv:?}");
        }
    }

    #[test]
    fn a_plain_line_count_lowers_to_a_limit() {
        assert_eq!(
            d(&[]).lowering,
            PlanFragment::limit(10),
            "the default count"
        );
        assert_eq!(d(&["-n", "3"]).lowering, PlanFragment::limit(3));
        assert_eq!(d(&["-5"]).lowering, PlanFragment::limit(5));
        assert_eq!(d(&["--lines=0"]).lowering, PlanFragment::limit(0));
        assert_eq!(d(&["-n", "3", "f"]).lowering, PlanFragment::limit(3));
        // a suffixed count is still a count of rows
        assert_eq!(d(&["-n", "1K"]).lowering, PlanFragment::limit(1024));
    }

    #[test]
    fn everything_else_is_opaque() {
        for argv in [
            vec!["-n", "-2"],
            vec!["-c", "5"],
            vec!["-c", "-5"],
            vec!["-z", "-n", "2"],
            vec!["-n", "2", "a", "b"],
            vec!["-1c"],
            vec!["--help"],
            vec!["-c", "x"],
        ] {
            assert_eq!(d(&argv).lowering, PlanFragment::Opaque, "{argv:?}");
        }
    }

    #[test]
    fn bytes_output_and_no_pushdown() {
        for argv in [vec![], vec!["-n", "3"], vec!["-c", "3"]] {
            let g = d(&argv);
            assert_eq!(g.output, OutputKind::Bytes, "{argv:?}");
            assert_eq!(g.supports, Supports::default(), "{argv:?}");
        }
    }
}
