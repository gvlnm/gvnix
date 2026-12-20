use gvnix_applet_api::checksum::{self, ChecksumArgs};
use gvnix_applet_api::prelude::*;

// The output schema, exactly as spec card §4 defines it: `coreutils.cksum@1`, these fields
// in this order (append-only), all of them `Free` — a checksum is what this stage computes,
// not something it looks up — and available on every platform.
//
// `hash` is the digest as printed (GNU's lowercase hex, base64 with `--base64`, or the
// decimal number of `crc`/`sysv`/`bsd`); `algo` names the algorithm, so a row says what it
// holds once the text form is not in front of the reader (`--emit jsonl`), and it carries
// the BLAKE2b length GNU puts in the tag (`blake2b-256`); `status` is check mode's verdict
// for the file; `size` is the checksums' second column, the byte count of the CRC and the
// 512- or 1024-byte block count of `sysv` and `bsd`.
//
// The four positions are the ones `checksum::fields` writes the rows into (file 0, hash 1,
// algo 2, status 3, size 4); the test below pins that they agree.
define_schema! {
    pub CKSUM = "coreutils.cksum" @ 1 {
        file   : Path [Free] "operand, or the file a checksum line names (`-` for the stage input)",
        hash   : Str  [Free] "the digest as printed: hex, base64 with --base64, or CRC/SYSV/BSD number",
        algo   : Str  [Free] "algorithm name (crc, sysv, bsd, md5, …, blake2b-256)",
        status : Str  [Free] "check mode: OK / FAILED / FAILED open or read / missing",
        size   : U64  [Free] "crc: bytes; sysv/bsd: 512- or 1024-byte blocks",
    }
}

/// §4.1's rule itself — `checksum::shown`, the family's one: `file, hash, algo`, plus `size`
/// for the three checksums whose line is `SUM SIZE NAME`, and `file, status` for `-c` — is
/// what `present` narrows below.
/// The mask `describe()` publishes: §4.1's, narrowed by what a query actually reads.
///
/// `fields` is 04 §2.2's `req.fields`: `None` means "what your arguments make present", so
/// the mask is §4.1's exactly. `Some(list)` means the caller reads those and nothing else;
/// the arguments still decide which of `hash`/`algo`/`size`/`status` *can* be there — a `-c`
/// run has no digest to hand over, and a digest run has no verdict — so the published mask
/// is the intersection, and a query that reads the other mode's field is the plan-time
/// error the core reports. `file` stays: it is the row's identity and both text renderings
/// start from it.
pub fn present(a: &ChecksumArgs, fields: Option<&[String]>) -> Vec<&'static str> {
    checksum::present(a, fields)
}

/// The schema with that mask (spec card §4.1).
pub fn schema(a: &ChecksumArgs, fields: Option<&[String]>) -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        CKSUM
            .with_present(&present(a, fields))
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::checksum::{Algo, Encoding, Mode};

    fn run(algo: Algo, mode: Mode) -> ChecksumArgs {
        ChecksumArgs::Run {
            operands: vec![OsString::from("f")],
            mode,
            algo,
            algo_given: true,
            length_given: false,
            encoding: Encoding::Hex,
        }
    }

    /// Spec card §4: id, field order, types, costs, platforms, and a doc for each.
    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = CKSUM.clone();
        assert_eq!(s.id.applet, "coreutils.cksum");
        assert_eq!(&*s.id.version, "1");
        let names: Vec<&str> = s.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(names, ["file", "hash", "algo", "status", "size"]);
        assert_eq!(
            (
                CKSUM::FILE,
                CKSUM::HASH,
                CKSUM::ALGO,
                CKSUM::STATUS,
                CKSUM::SIZE
            ),
            (0, 1, 2, 3, 4)
        );
        // the positions `checksum::run` writes the row into
        assert_eq!(
            (
                checksum::fields::FILE,
                checksum::fields::HASH,
                checksum::fields::ALGO,
                checksum::fields::STATUS,
                checksum::fields::SIZE,
            ),
            (
                CKSUM::FILE,
                CKSUM::HASH,
                CKSUM::ALGO,
                CKSUM::STATUS,
                CKSUM::SIZE
            )
        );
        let types = [
            LogicalType::Path,
            LogicalType::Str,
            LogicalType::Str,
            LogicalType::Str,
            LogicalType::U64,
        ];
        for (f, ty) in s.fields.iter().zip(types) {
            assert_eq!(f.ty, ty, "{}", f.path);
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert_eq!(f.platforms, PlatformSet::ALL, "{}", f.path);
            assert!(!f.doc.is_empty(), "{}", f.path);
        }
    }

    /// Spec card §4.1, with the `size` column the three checksums print: a digest run
    /// makes `file, hash, algo` present; a `crc`/`sysv`/`bsd` run adds `size`; `-c` makes
    /// `file, status` present.
    #[test]
    fn the_mask_follows_the_mode_and_the_algorithm() {
        let compute = Mode::TEXT;
        for algo in [
            Algo::Crc,
            Algo::Sysv,
            Algo::Bsd,
            Algo::Md5,
            Algo::Sha256,
            Algo::Sm3,
            Algo::Blake2b { bits: 256 },
        ] {
            let a = run(algo, compute);
            let want: Vec<&str> = if algo.is_checksum() {
                vec!["file", "hash", "algo", "size"]
            } else {
                vec!["file", "hash", "algo"]
            };
            assert_eq!(present(&a, None), want, "{algo:?}");
            assert_eq!(schema(&a, None).expect("schema").present_names(), want);
        }
        for (algo, report) in [
            (Algo::Md5, checksum::CheckReport::Normal),
            (Algo::Crc, checksum::CheckReport::Normal),
            (Algo::Md5, checksum::CheckReport::Status),
        ] {
            let a = run(
                algo,
                Mode::Check {
                    ignore_missing: false,
                    strict: false,
                    report,
                },
            );
            // `-c` has no digest and no size to hand over, whatever was checked with.
            assert_eq!(
                present(&a, None),
                vec!["file", "status"],
                "{algo:?} {report:?}"
            );
        }
    }

    /// `--help`/`--version` have no mode; the mask is the digest one, which is what the
    /// core needs to plan the stage (they write bytes, not rows).
    #[test]
    fn display_gets_the_digest_mask() {
        assert_eq!(
            present(&ChecksumArgs::Display(checksum::Display::Help), None),
            vec!["file", "hash", "algo"]
        );
    }

    /// §4.3 declares no pushdown, but a query that names fields still reaches `describe()`
    /// (04 §2.2), and the mask is then the intersection: what the arguments can produce that
    /// the caller reads. The other mode's field is never added by the caller asking for it —
    /// that is the plan error the core reports.
    #[test]
    fn a_projection_narrows_but_never_switches_mode() {
        let list = |v: &[&str]| Some(v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let crc = run(Algo::Crc, Mode::TEXT);
        let md5 = run(Algo::Md5, Mode::TEXT);
        let check = run(
            Algo::Md5,
            Mode::Check {
                ignore_missing: false,
                strict: false,
                report: checksum::CheckReport::Normal,
            },
        );
        for (a, fields, want) in [
            (&crc, None, vec!["file", "hash", "algo", "size"]),
            (&crc, list(&["size"]), vec!["file", "size"]),
            (&crc, list(&["hash", "size"]), vec!["file", "hash", "size"]),
            (&crc, list(&["algo"]), vec!["file", "algo"]),
            (&md5, list(&["size"]), vec!["file"]),
            (&md5, None, vec!["file", "hash", "algo"]),
            (&crc, list(&[]), vec!["file"]),
            (&check, None, vec!["file", "status"]),
            (&check, list(&["file"]), vec!["file"]),
            (&check, list(&["hash", "algo", "size"]), vec!["file"]),
            (&check, list(&["status"]), vec!["file", "status"]),
            // a name the schema does not have is the core's to report, not ours
            (&md5, list(&["nope"]), vec!["file"]),
        ] {
            assert_eq!(present(a, fields.as_deref()), want, "{fields:?}");
        }
    }
}
