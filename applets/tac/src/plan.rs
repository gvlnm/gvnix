//! Lowering to a plan fragment (§4.2, §4.3 of the card).

use gvnix_applet_api::prelude::*;

use crate::args::TacArgs;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `opaque` (§4.2), no pushdown (§4.3), rows out: the shape of a text transform that
/// rewrites its records into an order the input does not have. Only the schema differs
/// from [`Described::text_transform`], in that `lineno` is not present (§4.1). No
/// argument changes any of it: `-b` and `-s` choose which bytes separate records, not
/// which fields exist.
pub fn describe(
    a: &TacArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let _ = a;
    Ok(Described {
        schema: crate::schema::schema()?,
        ..Described::text_transform()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn described(argv: &[&str]) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
            .expect("parses");
        describe(
            &a,
            &[Schema::text()],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describes")
    }

    #[test]
    fn schema_is_text_with_only_line_present() {
        // §4.1: `line` is present for every argument vector, `lineno` for none.
        for argv in [
            &[][..],
            &["-b"][..],
            &["-s", ","][..],
            &["-b", "-s", ""][..],
            &["a.txt"][..],
        ] {
            let s = described(argv).schema;
            assert_eq!(s.id.applet, "gvnix.text", "{argv:?}");
            assert_eq!(s.present_names(), vec!["line"], "{argv:?}");
        }
    }

    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        // §4.2 and §4.3.
        for argv in [
            &[][..],
            &["-b"][..],
            &["-s", ","][..],
            &["-b", "-s", ","][..],
            &["a"][..],
        ] {
            let d = described(argv);
            assert_eq!(d.lowering, PlanFragment::Opaque, "{argv:?}");
            assert_eq!(d.supports, Supports::default(), "{argv:?}");
            assert_eq!(d.output, OutputKind::Rows, "{argv:?}");
        }
    }

    /// A reversed stream carries no input numbering, so a consumer cannot ask this
    /// stage for fields it does not have: the schema is the same whatever is required.
    #[test]
    fn requirements_do_not_activate_fields() {
        let a =
            crate::args::parse(&crate::args::matches_for(&[]), &crate::args::ctx_for(&[])).unwrap();
        for req in [
            Requirements::default(),
            Requirements {
                fields: Some(vec!["lineno".into(), "line".into()]),
                ..Default::default()
            },
        ] {
            let d = describe(&a, &[Schema::text()], &req, &PlanCtx::default()).expect("describes");
            assert_eq!(d.schema.present_names(), vec!["line"], "{req:?}");
        }
    }
}
