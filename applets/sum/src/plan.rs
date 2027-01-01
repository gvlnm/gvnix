use gvnix_applet_api::prelude::*;

use crate::args::SumArgs;
use crate::schema;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// The mask is §4.1's and depends on one thing: whether an operand was given. `file` is
/// present then (and absent for stdin read without one); `hash`, `algo` and `size` always.
/// `-r`/`-s` choose an algorithm, which changes the *values* of the row, never which fields
/// exist.
///
/// `lowering` is `opaque` (§4.2): which files get summed, and the checksum of each, comes
/// from the operands' contents, which no plan operation can express. Nothing is pushed down
/// (§4.3): a checksum is the whole point of its row and is computed by reading the file, so
/// there is no field known before the expensive work that a `WHERE` could filter on.
///
/// `output` is `Rows` (04 §9): the applet's `SumText` is what writes GNU's line for each row
/// at a text boundary; the core's default row rendering (tab-separated fields) is not the
/// text of any argument vector of this command.
pub fn describe(
    a: &SumArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: schema::schema(a, req.fields.as_deref())?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::SUM;

    fn d(args: &[&str]) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    /// Spec card §4.2/§4.3: opaque lowering and no pushdown, whatever the arguments.
    #[test]
    fn lowering_and_supports_do_not_depend_on_the_arguments() {
        for args in [
            &[][..],
            &["-s"][..],
            &["-r", "f"][..],
            &["--help"],
            &["--version"],
        ] {
            let got = d(args);
            assert_eq!(got.lowering, PlanFragment::opaque(), "{args:?}");
            assert_eq!(got.supports, Supports::default(), "{args:?}");
            assert!(!got.supports.projection_pushdown, "{args:?}");
            assert_eq!(
                got.supports.filter_pushdown,
                FilterSupport::None,
                "{args:?}"
            );
            assert!(matches!(got.output, OutputKind::Rows), "{args:?}");
        }
    }

    /// Spec card §4.1: `file, hash, algo, size` with an operand, `hash, algo, size` for the
    /// stage input without one.
    #[test]
    fn the_mask_has_file_only_with_an_operand() {
        for args in [&["-s", "f"][..], &["-r", "a", "b"][..], &["-"][..]] {
            assert_eq!(
                d(args).schema.present_names(),
                ["file", "hash", "algo", "size"],
                "{args:?}"
            );
        }
        for args in [&[][..], &["--help"], &["--version"]] {
            assert_eq!(
                d(args).schema.present_names(),
                ["hash", "algo", "size"],
                "{args:?}"
            );
        }
    }

    /// The schema id is the card's, in every mask.
    #[test]
    fn the_schema_id() {
        assert_eq!(d(&[]).schema.id, SUM.id);
        assert_eq!(d(&["f"]).schema.id, SUM.id);
        assert_eq!(d(&["f"]).schema.id.to_string(), "coreutils.sum@1");
    }

    /// 04 §2.2: with a request, the mask is the intersection. `file` stays; a field the
    /// stage always has is dropped only by not being asked for.
    #[test]
    fn a_request_narrows_the_mask() {
        let req = |f: &[&str]| Requirements {
            fields: Some(f.iter().map(|s| s.to_string()).collect()),
            filters: Vec::new(),
            ..Default::default()
        };
        let mask = |args: &[&str], f: &[&str]| {
            let a =
                crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
                    .expect("parse");
            let got = describe(&a, &[], &req(f), &PlanCtx::default()).expect("describe");
            got.schema
                .present_names()
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(mask(&["f"], &["hash"]), ["file", "hash"]);
        assert_eq!(mask(&["f"], &["size", "hash"]), ["file", "hash", "size"]);
        assert_eq!(mask(&["f"], &["algo"]), ["file", "algo"]);
        assert_eq!(mask(&[], &["hash"]), ["hash"]);
    }

    /// Every mask is a subset of the schema's fields, so `run()` can set each of them.
    #[test]
    fn the_mask_only_names_real_fields() {
        for args in [&[][..], &["-s", "f"][..], &["-r", "a", "b"][..]] {
            let s = d(args).schema;
            for n in s.present_names() {
                assert!(s.field_id(n).is_some(), "{n}");
            }
        }
    }
}
