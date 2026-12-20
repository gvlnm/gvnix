use gvnix_applet_api::prelude::*;

use crate::args::Mode;

// The output schema, exactly as spec card §4 defines it: `coreutils.sha224sum@1`, these
// fields in this order (append-only), all of them `Free` — a digest is what this stage
// computes, not something it looks up — and available on every platform.
//
// `hash` is the lowercase hex digest GNU prints; `algo` names the algorithm, so a row says
// what it holds once the text form is not in front of the reader (`--emit jsonl`);
// `status` is check mode's verdict for the file, which is the other thing this applet can
// tell about a name.
define_schema! {
    pub SHA224SUM = "coreutils.sha224sum" @ 1 {
        file   : Path [Free] "operand, or the file a checksum line names (`-` for the stage input)",
        hash   : Str  [Free] "hex digest",
        algo   : Str  [Free] "sha224",
        status : Str  [Free] "check mode: OK / FAILED / FAILED open or read / missing",
    }
}

/// The digest of every row, and the name every row is about: `describe()` publishes both
/// whatever the arguments are (spec card §4.1 — `file` is in each of its two rows).
const ALWAYS: [&str; 1] = ["file"];

/// The fields the arguments make present on their own (spec card §4.1: `file, hash, algo`
/// for a digest run, `file, status` for `-c`).
pub fn shown(mode: Mode) -> Vec<&'static str> {
    if mode.is_check() {
        vec!["status"]
    } else {
        vec!["hash", "algo"]
    }
}

/// The mask `describe()` publishes: §4.1's, narrowed by what a query actually reads.
///
/// `fields` is 04 §2.2's `req.fields`: `None` means "what your arguments make present", so
/// the mask is §4.1's exactly. `Some(list)` means the caller reads those and nothing else;
/// the arguments still decide which of `hash`/`algo`/`status` *can* be there — a `-c` run
/// has no digest to hand over, and a digest run has no verdict — so the published mask is
/// the intersection, and a query that reads the other mode's field is the plan-time error
/// the core reports (`sha224sum-sql-wrong-mode`). `file` stays: it is the row's identity
/// and both text renderings start from it.
pub fn present(mode: Mode, fields: Option<&[String]>) -> Vec<&'static str> {
    let mut names: Vec<&str> = ALWAYS.to_vec();
    names.extend(
        shown(mode)
            .into_iter()
            .filter(|n| fields.is_none_or(|l| l.iter().any(|f| f == *n))),
    );
    names
}

/// The schema with that mask (spec card §4.1).
pub fn schema(mode: Mode, fields: Option<&[String]>) -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        SHA224SUM
            .with_present(&present(mode, fields))
            .map_err(PlanError::new)?,
    ))
}

// `sha224`, the value of `algo` (spec card §4, field 3), is the core's
// `checksum::Algo::Sha224.name()` since api-0.110; the field positions here are the ones
// `checksum::fields` relies on (file 0, hash 1, algo 2, status 3), which the test below
// checks.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Report;

    /// Spec card §4: id, field order, types, costs, platforms, and a doc for each.
    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = SHA224SUM.clone();
        assert_eq!(s.id.applet, "coreutils.sha224sum");
        assert_eq!(&*s.id.version, "1");
        let names: Vec<&str> = s.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(names, ["file", "hash", "algo", "status"]);
        assert_eq!(
            (
                SHA224SUM::FILE,
                SHA224SUM::HASH,
                SHA224SUM::ALGO,
                SHA224SUM::STATUS
            ),
            (0, 1, 2, 3)
        );
        let types = [
            LogicalType::Path,
            LogicalType::Str,
            LogicalType::Str,
            LogicalType::Str,
        ];
        for (f, ty) in s.fields.iter().zip(types) {
            assert_eq!(f.ty, ty, "{}", f.path);
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert_eq!(f.platforms, PlatformSet::ALL, "{}", f.path);
            assert!(!f.doc.is_empty(), "{}", f.path);
        }
    }

    /// Spec card §4.1: a digest run makes `file, hash, algo` present; `-c` makes
    /// `file, status` present.
    #[test]
    fn the_mask_follows_the_mode() {
        assert_eq!(present(Mode::TEXT, None), ["file", "hash", "algo"]);
        assert_eq!(present(Mode::CHECK, None), ["file", "status"]);
        for (mode, want) in [
            (Mode::TEXT, vec!["file", "hash", "algo"]),
            (Mode::CHECK, vec!["file", "status"]),
            (
                Mode::Compute {
                    tagged: true,
                    binary: true,
                    zero: true,
                },
                vec!["file", "hash", "algo"],
            ),
            (
                Mode::Check {
                    ignore_missing: true,
                    strict: true,
                    report: Report::Status,
                },
                vec!["file", "status"],
            ),
        ] {
            assert_eq!(present(mode, None), want, "{mode:?}");
            assert_eq!(schema(mode, None).expect("schema").present_names(), want);
        }
    }

    /// §4.3 declares no pushdown, but a query that names fields still reaches `describe()`
    /// (04 §2.2), and the mask is then the intersection: what the mode can produce that the
    /// caller reads. The other mode's field is never added by the caller asking for it —
    /// that is the plan error the core reports.
    #[test]
    fn a_projection_narrows_but_never_switches_mode() {
        let list = |v: &[&str]| Some(v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        for (mode, fields, want) in [
            (Mode::TEXT, None, vec!["file", "hash", "algo"]),
            (Mode::TEXT, list(&["hash"]), vec!["file", "hash"]),
            (
                Mode::TEXT,
                list(&["algo", "hash"]),
                vec!["file", "hash", "algo"],
            ),
            (Mode::TEXT, list(&["status"]), vec!["file"]),
            (Mode::TEXT, list(&[]), vec!["file"]),
            (Mode::CHECK, None, vec!["file", "status"]),
            (Mode::CHECK, list(&["file"]), vec!["file"]),
            (Mode::CHECK, list(&["hash", "algo"]), vec!["file"]),
            (Mode::CHECK, list(&["status"]), vec!["file", "status"]),
            // a name the schema does not have is the core's to report, not ours
            (Mode::TEXT, list(&["nope"]), vec!["file"]),
        ] {
            assert_eq!(
                present(mode, fields.as_deref()),
                want,
                "{mode:?} {fields:?}"
            );
        }
    }
}
