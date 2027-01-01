use gvnix_applet_api::prelude::*;

use crate::args::CksumArgs;
use crate::schema;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// The mask is §4.1's and depends on two things: whether `-c` is in play (its rows carry a
/// verdict, not a digest), and whether the algorithm is one of the three checksums, whose
/// line has the size column (`crc`, `sysv`, `bsd`). Every other option (`-a`, `--tag`,
/// `--untagged`, `-b`/`-t`, `-l`, `--base64`, `--raw`, `-z`, `--quiet`, `--status`,
/// `--strict`, `--ignore-missing`) changes the *values* or what is printed, never which
/// fields exist: a base64 digest is still a digest, and `--status` suppresses GNU's stdout,
/// not the result of the check (`--emit jsonl` with `--status` still reports each file).
///
/// `lowering` is `opaque` (§4.2): which files get hashed, and what a list says, comes from
/// the operands' contents, which no plan operation can express. Nothing is pushed down
/// (§4.3): a checksum is the whole point of its row and is computed by reading the file, so
/// there is no field known before the expensive work that a `WHERE` could filter on.
///
/// `output` is `Rows` (04 §9): the core's `checksum::ChecksumText` is what writes GNU's line
/// for each row at a text boundary; the core's default row rendering (tab-separated fields)
/// is not the text of any argument vector of this command.
pub fn describe(
    a: &CksumArgs,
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
    use crate::schema::CKSUM;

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
            &["-a", "md5"][..],
            &["-c"][..],
            &["--untagged", "-z", "f"],
            &["-c", "--strict", "-w", "--ignore-missing", "l"],
            &["-a", "blake2b", "-l", "256", "f"],
            &["--raw", "-a", "md5", "f"],
            &["--help"],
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

    /// Spec card §4.1: `file, hash, algo` for a digest, plus `size` for the three
    /// checksums, and `file, status` with `-c`.
    #[test]
    fn the_mask_is_the_fields_of_the_mode() {
        for args in [
            &["-a", "md5", "f"][..],
            &["-a", "sha256", "--base64", "f"][..],
            &["--untagged", "-a", "sm3", "f"][..],
            &["-a", "blake2b", "-l", "256", "f"][..],
            &["-a", "md5", "-b"][..],
            &["-a", "sha256", "-z"][..],
        ] {
            assert_eq!(
                d(args).schema.present_names(),
                ["file", "hash", "algo"],
                "{args:?}"
            );
        }
        for args in [&[][..], &["-a", "crc", "f"][..], &["-a", "sysv", "f"][..]] {
            let want = ["file", "hash", "algo", "size"];
            assert_eq!(d(args).schema.present_names(), want, "{args:?}");
        }
        for args in [
            &["-c"][..],
            &["-c", "--quiet"],
            &["-c", "--status"],
            &["-c", "-w", "--strict"],
            &["-c", "--ignore-missing", "l"],
            &["-a", "md5", "-c", "l"],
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
        assert_eq!(d(&[]).schema.id, CKSUM.id);
        assert_eq!(d(&["-c"]).schema.id, CKSUM.id);
        assert_eq!(d(&["-c"]).schema.id.to_string(), "coreutils.cksum@1");
    }

    /// 04 §2.2: with a request, the mask is the intersection. A query that reads a field
    /// the mode cannot produce gets a mask without it, which is the core's plan error.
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
        assert_eq!(mask(&["-a", "md5", "f"], &["hash"]), ["file", "hash"]);
        assert_eq!(mask(&["-a", "md5", "f"], &["size"]), ["file"]);
        assert_eq!(mask(&[], &["size", "hash"]), ["file", "hash", "size"]);
        assert_eq!(mask(&[], &["status"]), ["file"]);
        assert_eq!(mask(&["-c", "l"], &["status"]), ["file", "status"]);
        assert_eq!(mask(&["-c", "l"], &["hash"]), ["file"]);
    }

    /// Every mask is a subset of the schema's fields, so `run()` can set each of them.
    #[test]
    fn the_mask_only_names_real_fields() {
        for args in [&[][..], &["-c"], &["--untagged", "-z", "f"], &["-a", "bsd"]] {
            let s = d(args).schema;
            for n in s.present_names() {
                assert!(s.field_id(n).is_some(), "{n}");
            }
        }
    }

    /// `-c --status` keeps `status`: what is suppressed is the text, not the verdict.
    #[test]
    fn status_mode_still_publishes_the_verdict() {
        assert_eq!(
            d(&["-c", "--status"]).schema.present_names(),
            ["file", "status"]
        );
    }
}
