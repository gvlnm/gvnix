use gvnix_applet_api::prelude::*;

use crate::args::SumArgs;

// The output schema, exactly as spec card §4 defines it: `coreutils.sum@1`, these fields
// in this order (append-only), all of them `Free` — a checksum is what this stage computes,
// not something it looks up — and available on every platform.
//
// `file` is the operand as given (`-` for the stage input named on the command line); it is
// absent for stdin read without an operand (spec card §4). `hash` is the checksum as printed
// (decimal; BSD zero-padded to 5); `algo` is `bsd` or `sysv`, so a row says what it holds once
// the text form is not in front of the reader (`--emit jsonl`); `size` is the block count,
// 1024-byte blocks for `bsd` and 512-byte blocks for `sysv` (the second column of GNU's line).
//
// The four positions are the ones `run()` writes the rows into (file 0, hash 1, algo 2,
// size 3); the test below pins that they agree.
define_schema! {
    pub SUM = "coreutils.sum" @ 1 {
        file : Path [Free] "operand, or `-` for the stage input named on the command line",
        hash : Str  [Free] "the checksum as printed (decimal; BSD zero-padded to 5)",
        algo : Str  [Free] "bsd or sysv",
        size : U64  [Free] "the block count (1024-byte for bsd, 512-byte for sysv)",
    }
}

/// §4.1's rule: `file` is present when an operand was given (it is the row's identity, and
/// the text rendering starts from it, so a projection never drops it), and `hash`, `algo`
/// and `size` always.
///
/// The mask `describe()` publishes: §4.1's, narrowed by what a query actually reads.
///
/// `fields` is 04 §2.2's `req.fields`: `None` means "what your arguments make present", so
/// the mask is §4.1's exactly. `Some(list)` means the caller reads those and nothing else;
/// `file` stays (it is the row's identity), the other three are the intersection.
pub fn present(a: &SumArgs, fields: Option<&[String]>) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = Vec::new();
    if !a.operands.is_empty() {
        names.push("file");
    }
    for n in ["hash", "algo", "size"] {
        if fields.is_none_or(|l| l.iter().any(|f| f == n)) {
            names.push(n);
        }
    }
    names
}

/// The schema with that mask (spec card §4.1).
pub fn schema(a: &SumArgs, fields: Option<&[String]>) -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        SUM.with_present(&present(a, fields))
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(operands: &[&str]) -> SumArgs {
        SumArgs {
            operands: operands.iter().map(OsString::from).collect(),
            display: None,
            sysv: false,
        }
    }

    /// Spec card §4: id, field order, types, costs, platforms, and a doc for each.
    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = SUM.clone();
        assert_eq!(s.id.applet, "coreutils.sum");
        assert_eq!(&*s.id.version, "1");
        let names: Vec<&str> = s.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(names, ["file", "hash", "algo", "size"]);
        assert_eq!((SUM::FILE, SUM::HASH, SUM::ALGO, SUM::SIZE), (0, 1, 2, 3));
        let types = [
            LogicalType::Path,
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

    /// Spec card §4.1: `file` is present when an operand was given, and never for stdin read
    /// without one; `hash`, `algo` and `size` always.
    #[test]
    fn the_mask_has_file_only_with_an_operand() {
        assert_eq!(
            present(&run(&["f"]), None),
            vec!["file", "hash", "algo", "size"]
        );
        assert_eq!(
            present(&run(&["-"]), None),
            vec!["file", "hash", "algo", "size"]
        );
        assert_eq!(present(&run(&[]), None), vec!["hash", "algo", "size"]);
        assert_eq!(
            schema(&run(&["f"]), None).expect("schema").present_names(),
            vec!["file", "hash", "algo", "size"]
        );
        assert_eq!(
            schema(&run(&[]), None).expect("schema").present_names(),
            vec!["hash", "algo", "size"]
        );
    }

    /// §4.3 declares no pushdown, but a query that names fields still reaches `describe()`
    /// (04 §2.2), and the mask is then the intersection: `file` stays, the rest are what the
    /// caller reads.
    #[test]
    fn a_projection_narrows_but_keeps_file() {
        let list = |v: &[&str]| Some(v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let f = run(&["f"]);
        for (fields, want) in [
            (None, vec!["file", "hash", "algo", "size"]),
            (list(&["size"]), vec!["file", "size"]),
            (list(&["hash", "size"]), vec!["file", "hash", "size"]),
            (list(&["algo"]), vec!["file", "algo"]),
            (list(&[]), vec!["file"]),
            // a name the schema does not have is the core's to report, not ours
            (list(&["nope"]), vec!["file"]),
        ] {
            assert_eq!(present(&f, fields.as_deref()), want, "{fields:?}");
        }
        // with no operand there is no file to keep
        let stdin = run(&[]);
        assert_eq!(present(&stdin, list(&["hash"]).as_deref()), vec!["hash"]);
    }

    /// Every mask is a subset of the schema's fields, so `run()` can set each of them.
    #[test]
    fn the_mask_only_names_real_fields() {
        for a in [run(&[]), run(&["f"]), run(&["-"])] {
            let s = schema(&a, None).expect("schema");
            for n in s.present_names() {
                assert!(s.field_id(n).is_some(), "{n}");
            }
        }
    }
}
