//! `manifest()`/`actions()` — spec card §5. One action: reading the operands and their
//! subtrees. `--files0-from=F` names its operands at run time, so `F` is the path the
//! invocation is granted and each name is checked as it is read (04 §5, "runtime-discovered
//! paths").

use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "du.read",
    class: ActionClass::Read,
    doc: "read the operands (`.` without any), recursively; each directory and each name from --files0-from is checked as it is read",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::DuArgs, _: &PlanCtx) -> Vec<Action> {
    let mut paths: Vec<OsString> = if a.operands.is_empty() && a.files0_from.is_none() {
        // `du.c:739,1032`: the current directory is the one operand when none is given
        vec![OsString::from(".")]
    } else {
        a.operands.clone()
    };
    let mut act = Action::new("du.read").attr("recursive", true);
    if let Some(f) = &a.files0_from
        && f != "-"
    {
        // the list itself is read too; its contents are authorized as they are walked
        paths.push(f.clone());
    }
    act = act.paths(&paths);
    vec![act]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(argv: &[&str]) -> Vec<Action> {
        let m = crate::args::matches_for(argv);
        let a = crate::args::parse(&m, &crate::args::ctx_for(argv)).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    fn names(v: &[Action]) -> Vec<&str> {
        v.iter().map(|a| a.name).collect()
    }

    /// §5 row 1: always `du.read`, `Path(each operand)`, `attr recursive`.
    #[test]
    fn one_read_action_with_the_operands_as_its_scope() {
        let a = acts(&["a", "b"]);
        assert_eq!(names(&a), ["du.read"]);
        assert_eq!(
            a[0].resources,
            [Resource::Path("a".into()), Resource::Path("b".into())]
        );
        assert_eq!(a[0].attrs, [("recursive", Value::Bool(true))]);
    }

    /// No operand is `.`: the walk starts in the working directory.
    #[test]
    fn no_operand_is_the_current_directory() {
        let a = acts(&[]);
        assert_eq!(a[0].resources, [Resource::Path(".".into())]);
    }

    /// The flags do not change the action: none of them touches anything but reading.
    #[test]
    fn no_flag_adds_or_removes_an_action() {
        for argv in [
            &["-a"][..],
            &["-c"][..],
            &["-l"][..],
            &["-x"][..],
            &["-L"][..],
            &["--inodes"][..],
            &["-t", "1K"][..],
            &["--exclude", "x"][..],
            &["-X", "pats"][..],
            &["-a", "-h", "-s"][..],
        ] {
            let a = acts(argv);
            assert_eq!(names(&a), ["du.read"], "{argv:?}");
            assert_eq!(a[0].attrs, [("recursive", Value::Bool(true))], "{argv:?}");
        }
    }

    /// `--files0-from=F` puts F in the scope; the names it holds are checked as they are
    /// read, so they are not (and cannot be) listed here.
    #[test]
    fn files0_from_grants_its_list_file() {
        let a = acts(&["--files0-from=list"]);
        assert_eq!(a[0].resources, [Resource::Path("list".into())]);
        let a = acts(&["--files0-from=-"]);
        assert!(a[0].resources.is_empty());
    }

    #[test]
    fn every_action_is_in_the_manifest() {
        for argv in [&[] as &[&str], &["a", "b"], &["--files0-from=l"]] {
            for act in acts(argv) {
                assert!(
                    MANIFEST.iter().any(|d| d.name == act.name),
                    "{} is not in the manifest",
                    act.name
                );
            }
        }
        for d in MANIFEST {
            assert!(d.name.starts_with("du."));
            assert!(!d.doc.is_empty());
        }
    }
}
