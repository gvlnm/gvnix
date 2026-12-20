use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `nl`'s text is the text schema with both fields present for every row (§4.1) and its
/// numbering is not expressible as plan operations (§4.2 `opaque`), so this is exactly
/// `Described::text_transform()`; §4.3 declares no pushdown support.
pub fn describe(
    _: &crate::args::NlArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema(),
        ..Described::text_transform()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(args: &[&str]) -> Described {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("nl").chain(args.iter().copied()))
            .expect("args");
        let a = crate::args::parse(&m, &ParseCtx::default()).expect("parse");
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
        for args in [
            vec![],
            vec!["-ba"],
            vec!["-bn"],
            vec!["-bp^x"],
            vec!["-ha", "-fa"],
            vec!["-n", "rz", "-w", "3", "-s", ":"],
            vec!["-l", "2", "-i", "5", "-v", "10", "-p", "-d", "ab"],
        ] {
            let s = d(&args).schema;
            assert_eq!(s.id.applet, "gvnix.text", "{args:?}");
            assert_eq!(s.present_names(), vec!["line", "lineno"], "{args:?}");
        }
    }

    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for args in [vec![], vec!["-n", "ln"], vec!["-p"], vec!["-ba"]] {
            let got = d(&args);
            assert_eq!(got.lowering, PlanFragment::Opaque, "{args:?}");
            assert_eq!(got.supports, Supports::default(), "{args:?}");
            assert_eq!(got.output, OutputKind::Rows, "{args:?}");
        }
    }
}
