use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "csplit.read",
        class: ActionClass::Read,
        doc: "the input file — the operand, or the stage input when it is `-`",
    },
    ActionDef {
        name: "csplit.write",
        class: ActionClass::Write,
        doc: "each output piece, named PREFIX plus a generated suffix; attr suffix_format",
    },
    ActionDef {
        name: "csplit.delete",
        class: ActionClass::Delete,
        doc: "the pieces it created, removed when an error occurs and -k was not given",
    },
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them
/// (§5): `csplit.read` for `Path(INPUT)`, `csplit.write` for `Path(PREFIX + '*')` with the
/// suffix format as an attribute, and `csplit.delete` for the pieces it created when the
/// run will remove them on an error (that is, without `-k`).
///
/// `Action::paths`, not `Action::files`: for `csplit` the operand `-` is the stage input
/// (GNU reopens `STDIN` for it, `csplit.c:1381`), and the stage input is authorized by the
/// runner, not by a resource here (`paths` leaves `-` out, 04 §5).
pub fn actions(a: &crate::args::CsplitArgs, _: &PlanCtx) -> Vec<Action> {
    // The operand that is read, as one path: `-` is the stage input, which `paths` leaves
    // out of the grant (04 §5) — the spec card's `Path(INPUT)`.
    let inputs = vec![a.input.clone()];
    let read = Action::new("csplit.read").paths(&inputs);
    // `PREFIX + '*'` as bytes, not as a `String`: a prefix is an `OsString` (04 §2), and
    // rendering it through `to_str()` would answer `""` for a prefix the argument layer had
    // kept whole, granting `*` — every file in the directory — instead of its own bytes.
    let mut pattern = a.prefix.clone();
    pattern.push("*");
    let write = Action::new("csplit.write")
        .paths(&[pattern.clone()])
        .attr("suffix_format", suffix_format(a));
    let mut v = vec![read, write];
    // The pieces are removed only when the run keeps them on an error, i.e. without `-k`
    // (`remove_files`, `csplit.c:158`, cleared by `-k` at `csplit.c:1337`).
    if !a.keep_files {
        v.push(Action::new("csplit.delete").paths(&[pattern]));
    }
    v
}

/// How the output names will be generated, as the arguments configured it (spec card §5:
/// "attr suffix format"). The effective `sprintf` format: the `-b` value when one was
/// given, else the default `%0*d` the reference renders with `digits` (`csplit.c:937`).
/// The value is data for a policy or an audit, not a message.
pub fn suffix_format(a: &crate::args::CsplitArgs) -> String {
    match &a.suffix {
        Some(f) => String::from_utf8_lossy(f.bytes()).into_owned(),
        None => format!("%0{}d", a.digits),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::a;

    fn acts(args: &[&str]) -> Vec<Action> {
        actions(&a(args), &PlanCtx::default())
    }

    /// Spec card §5 rows 1 and 2: `csplit.read` for the input and `csplit.write` for
    /// `PREFIX + '*'`, for both are `always` rows.
    #[test]
    fn the_read_and_write_rows() {
        let v = acts(&["in.txt", "4"]);
        assert_eq!(
            v.iter().map(|x| x.name).collect::<Vec<_>>(),
            vec!["csplit.read", "csplit.write", "csplit.delete"]
        );
        assert_eq!(v[0].resources, vec![Resource::Path("in.txt".into())]);
        assert_eq!(
            v[1].resources,
            vec![Resource::Path("xx*".into())],
            "Path(PREFIX + '*') (spec card §5)"
        );
        // `-` is the stage input, so it is not a resource (04 §5: `paths` skips it)
        let v = acts(&["-", "4"]);
        assert_eq!(v[0].resources, vec![]);
    }

    /// Spec card §5 row 3: `csplit.delete` for the pieces it created, and only without
    /// `-k` (with `-k` the run never removes them).
    #[test]
    fn the_delete_row_is_absent_with_keep_files() {
        let v = acts(&["in.txt", "4"]);
        assert_eq!(v[2].name, "csplit.delete");
        assert_eq!(v[2].resources, vec![Resource::Path("xx*".into())]);
        // `-k` (keep-files): no delete action.
        let v = acts(&["-k", "in.txt", "4"]);
        assert_eq!(
            v.iter().map(|x| x.name).collect::<Vec<_>>(),
            vec!["csplit.read", "csplit.write"]
        );
    }

    /// Spec card §5 row 2's attr: the effective suffix format.
    #[test]
    fn the_suffix_format_attribute() {
        assert_eq!(
            acts(&["in.txt", "4"])[1].attrs,
            vec![("suffix_format", Value::Str("%02d".into()))]
        );
        assert_eq!(
            acts(&["-n", "5", "in.txt", "4"])[1].attrs,
            vec![("suffix_format", Value::Str("%05d".into()))]
        );
        assert_eq!(
            acts(&["-b", "%03d.txt", "in.txt", "4"])[1].attrs,
            vec![("suffix_format", Value::Str("%03d.txt".into()))]
        );
    }

    /// A prefix that is not UTF-8 is granted by its own bytes, not by `*` alone (the same
    /// finding `applets/split` carries: `to_str()` would answer `""`).
    #[test]
    fn a_prefix_that_is_not_utf8_is_granted_by_its_bytes() {
        use std::os::unix::ffi::OsStringExt;
        let raw = OsString::from_vec(b"out.\xff".to_vec());
        let args: Vec<std::ffi::OsString> = vec![
            std::ffi::OsString::from("-f"),
            raw,
            std::ffi::OsString::from("in.txt"),
            std::ffi::OsString::from("4"),
        ];
        let m = crate::args::command()
            .try_get_matches_from(
                std::iter::once(std::ffi::OsStr::new("csplit"))
                    .chain(args.iter().map(std::ffi::OsStr::new)),
            )
            .expect("args");
        let ctx = ParseCtx {
            prog: "csplit".into(),
            args,
            ..Default::default()
        };
        let a = crate::args::parse(&m, &ctx).expect("parse");
        let v = actions(&a, &PlanCtx::default());
        assert_eq!(
            v[1].resources,
            vec![Resource::Path(std::path::PathBuf::from(
                OsString::from_vec(b"out.\xff*".to_vec())
            ))],
            "the prefix's bytes plus '*', not '*' alone"
        );
    }

    /// Every action is in the manifest with a doc and a namespaced name.
    #[test]
    fn every_action_is_in_the_manifest() {
        for def in MANIFEST {
            assert!(def.name.starts_with("csplit."), "{}", def.name);
            assert!(!def.doc.trim().is_empty(), "an ActionDef needs a doc");
        }
        let v = acts(&["in.txt", "4"]);
        for act in &v {
            assert!(MANIFEST.iter().any(|d| d.name == act.name), "{}", act.name);
        }
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert_eq!(MANIFEST[1].class, ActionClass::Write);
        assert_eq!(MANIFEST[2].class, ActionClass::Delete);
    }
}
