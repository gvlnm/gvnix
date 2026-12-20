use crate::args::TailArgs;
use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// §4: the text schema with both fields present always (§4.1); §4.2 says `opaque`, and
/// that is right for every form here — the last N rows of a stream is not a plan `limit`
/// (which keeps the first N), and bytes, `+N`, `-z` and several operands have no plan
/// operation at all. §4.3 declares no pushdown support.
pub fn describe(
    a: &TailArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let _ = a;
    Ok(Described {
        schema: crate::schema::schema(),
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(argv: &[&str]) -> Described {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("tail").chain(argv.iter().copied()))
            .expect("args");
        let ctx = ParseCtx {
            prog: "tail".into(),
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
        // §4.1: line and lineno are present for every argument set.
        for argv in [
            vec![],
            vec!["-n", "3"],
            vec!["-c", "4"],
            vec!["-z"],
            vec!["-v", "a", "b"],
        ] {
            let s = d(&argv).schema;
            assert_eq!(s.id.applet, "gvnix.text", "{argv:?}");
            assert_eq!(s.present_names(), vec!["line", "lineno"], "{argv:?}");
        }
    }

    #[test]
    fn every_form_is_opaque_with_no_pushdown() {
        for argv in [
            vec![],
            vec!["-n", "3"],
            vec!["-n", "+2"],
            vec!["-c", "5"],
            vec!["-z", "-n", "2"],
            vec!["--pid=1", "f"],
            vec!["--help"],
            vec!["-c", "x"],
        ] {
            let g = d(&argv);
            assert_eq!(g.lowering, PlanFragment::Opaque, "{argv:?}");
            assert_eq!(g.supports, Supports::default(), "{argv:?}");
            assert_eq!(g.output, OutputKind::Bytes, "{argv:?}");
        }
    }
}
