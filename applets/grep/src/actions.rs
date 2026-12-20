//! `manifest()`/`actions()` — spec card §5. One action: reading the operands and the
//! `-f` files. The card's two rows are the same action with and without the `recursive`
//! attribute, so `manifest()` lists it once (§5: "Every action returned by `actions()`
//! must appear in `manifest()`").

use crate::args::GrepArgs;
use crate::args::PatSrc;
use gvnix_applet_api::prelude::*;

/// The one action of the spec card's Actions table.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "grep.read",
    class: ActionClass::Read,
    doc: "read each operand and each -f FILE; write the selected lines to the stage output",
}];

/// The actions of this invocation, exactly as the table maps them: `grep.read` with a
/// `Path` resource for every operand and every `-f` file; with `-r`/`-R` the same
/// action carries `attr recursive`, and the names the walk finds are authorized
/// individually by the walk itself (`AuthFs::open_dir`, `DirHandle::entries`).
pub fn actions(a: &GrepArgs, _: &PlanCtx) -> Vec<Action> {
    let mut paths: Vec<OsString> = a.operands.clone();
    for p in &a.pats {
        match p {
            PatSrc::Inline(_) => {}
            PatSrc::File(f) => paths.push(f.clone()),
        }
    }
    let base = Action::new("grep.read");
    let act = if a.recursive {
        base.attr("recursive", true)
    } else {
        base
    };
    // `Action::paths` skips `-`: that name is the stage input, not a path grant.
    vec![act.paths(&paths)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(argv: &[&str]) -> Vec<Action> {
        let m = crate::args::matches_for(argv);
        let a = crate::args::parse(&m, &crate::args::ctx_for(argv)).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// §5 row 1 ("always"): the operands and the `-f` files are the scope.
    #[test]
    fn one_read_action_with_the_operands_as_its_scope() {
        let a = acts(&["ab", "f1", "f2"]);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].name, "grep.read");
        assert_eq!(
            a[0].resources,
            [Resource::Path("f1".into()), Resource::Path("f2".into()),],
        );
        assert!(a[0].attrs.is_empty(), "not recursive");
    }

    #[test]
    fn a_pattern_file_is_in_the_scope_too() {
        let a = acts(&["-f", "pats.txt", "-e", "x", "f1"]);
        assert_eq!(
            a[0].resources,
            [
                Resource::Path("f1".into()),
                Resource::Path("pats.txt".into())
            ],
        );
    }

    #[test]
    fn no_operands_still_asks_only_for_the_stage_input() {
        let a = acts(&["ab"]);
        assert_eq!(a[0].resources, []);
    }

    #[test]
    fn the_stage_input_dash_is_not_a_path() {
        let a = acts(&["ab", "-"]);
        assert_eq!(a[0].resources, []);
    }

    /// §5 row 2 (`-r`/`-R`): the same action, `attr recursive`; the sub-paths the walk
    /// discovers go through the file-service checks of `DirHandle`, not through argv.
    #[test]
    fn recursion_adds_the_attribute_not_a_second_action() {
        for argv in [
            &["-r", "ab", "d"][..],
            &["-R", "ab", "d"][..],
            &["--recursive", "ab", "d"][..],
        ] {
            let a = acts(argv);
            assert_eq!(a[0].name, "grep.read");
            assert_eq!(a[0].attrs, [("recursive", Value::Bool(true))], "{argv:?}");
            assert_eq!(a[0].resources, [Resource::Path("d".into())]);
        }
    }

    #[test]
    fn every_action_name_is_in_the_manifest() {
        for a in acts(&["-r", "x", "d"]) {
            assert!(MANIFEST.iter().any(|d| d.name == a.name), "{}", a.name);
        }
        for d in MANIFEST {
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }
}
