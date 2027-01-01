use gvnix_applet_api::prelude::*;

use crate::args::Mode;
use crate::schema;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// The mask is §4.1's and depends on one thing only — whether `-c` is in play. Every other
/// option (`--tag`, `-b`/`-t`, `-z`, `--quiet`, `--status`, `--strict`,
/// `--ignore-missing`) changes the *values* or what is printed, never which fields exist:
/// a `--tag` digest is still a digest, and `--status` suppresses GNU's stdout, not the
/// result of the check (`--emit jsonl` with `--status` still reports each file).
///
/// `lowering` is `opaque` (§4.2): which files get hashed, and what a list says, comes from
/// the operands' contents, which no plan operation can express. Nothing is pushed down
/// (§4.3): the digest of a file is the whole point of its row and is computed by reading
/// the file, so there is no field known before the expensive work that a `WHERE` could
/// filter on, and `run()` must hash every named file to know whether it matches.
///
/// `output` is `Rows` (04 §9): `text::Sha512Text` is what writes GNU's line for each row at
/// a text boundary; the core's default row rendering (tab-separated fields) is not the text
/// of any argument vector of this command.
pub fn describe(
    a: &crate::args::Sha512sumArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    // `--help`/`--version` write text, not rows; describing them as a plain digest run is
    // what the core needs to plan the stage, and nothing else looks at it.
    let mode = a.mode().unwrap_or(Mode::TEXT);
    Ok(Described {
        schema: schema::schema(mode, req.fields.as_deref())?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Report, parse};
    use crate::schema::SHA512SUM;

    fn d(args: &[&str]) -> Described {
        let a = parse(&crate::args::matches_for(args), &crate::args::ctx_for(args)).expect("parse");
        describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    /// Spec card §4.2/§4.3: opaque lowering and no pushdown, whatever the arguments.
    #[test]
    fn lowering_and_supports_do_not_depend_on_the_arguments() {
        for args in [
            &[][..],
            &["-c"],
            &["--tag", "-z", "f"],
            &["-c", "--strict", "-w", "--ignore-missing", "l"],
            &["--help"],
            &["-b", "-"],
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

    /// Spec card §4.1: the digest mask, and `file, status` with `-c`.
    #[test]
    fn the_mask_is_the_fields_of_the_mode() {
        for args in [&[][..], &["-b"], &["--tag"], &["-z"], &["a", "b"]] {
            assert_eq!(
                d(args).schema.present_names(),
                ["file", "hash", "algo"],
                "{args:?}"
            );
        }
        for args in [
            &["-c"][..],
            &["-c", "--quiet"],
            &["-c", "--status"],
            &["-c", "-w", "--strict"],
            &["-c", "--ignore-missing", "l"],
        ] {
            assert_eq!(
                d(args).schema.present_names(),
                ["file", "status"],
                "{args:?}"
            );
        }
    }

    /// The schema id is the card's, in every mask.
    #[test]
    fn the_schema_id() {
        assert_eq!(d(&[]).schema.id, SHA512SUM.id);
        assert_eq!(d(&["-c"]).schema.id, SHA512SUM.id);
        assert_eq!(d(&["-c"]).schema.id.to_string(), "coreutils.sha512sum@1");
    }

    /// 04 §2.2: with a request, the mask is the intersection. A query that reads the other
    /// mode's field gets a mask without it, which is the core's plan error, not ours.
    #[test]
    fn a_request_narrows_the_mask() {
        let req = |f: &[&str]| Requirements {
            fields: Some(f.iter().map(|s| s.to_string()).collect()),
            filters: Vec::new(),
            ..Default::default()
        };
        let a = parse(&crate::args::matches_for(&[]), &crate::args::ctx_for(&[])).expect("parse");
        let got = describe(&a, &[], &req(&["hash"]), &PlanCtx::default()).expect("describe");
        assert_eq!(got.schema.present_names(), ["file", "hash"]);
        let got = describe(&a, &[], &req(&["status"]), &PlanCtx::default()).expect("describe");
        assert_eq!(got.schema.present_names(), ["file"]);

        let c = parse(
            &crate::args::matches_for(&["-c"]),
            &crate::args::ctx_for(&["-c"]),
        )
        .expect("parse");
        let got = describe(&c, &[], &req(&["status"]), &PlanCtx::default()).expect("describe");
        assert_eq!(got.schema.present_names(), ["file", "status"]);
        let got = describe(&c, &[], &req(&["hash"]), &PlanCtx::default()).expect("describe");
        assert_eq!(got.schema.present_names(), ["file"]);
    }

    /// Every mask is a subset of the schema's fields, so `run()` can set each of them.
    #[test]
    fn the_mask_only_names_real_fields() {
        for args in [&[][..], &["-c"], &["--tag", "-z"]] {
            let s = d(args).schema;
            for n in s.present_names() {
                assert!(s.field_id(n).is_some(), "{n}");
            }
        }
    }

    /// `-c --status` keeps `status`: what is suppressed is the text, not the verdict.
    #[test]
    fn status_mode_still_publishes_the_verdict() {
        let a = parse(
            &crate::args::matches_for(&["-c", "--status"]),
            &crate::args::ctx_for(&["-c", "--status"]),
        )
        .expect("parse");
        let mode = a.mode().expect("mode");
        assert!(matches!(
            mode,
            Mode::Check {
                report: Report::Status,
                ..
            }
        ));
        assert_eq!(
            d(&["-c", "--status"]).schema.present_names(),
            ["file", "status"]
        );
    }
}
