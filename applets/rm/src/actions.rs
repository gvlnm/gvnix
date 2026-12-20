use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "rm.delete",
        class: ActionClass::Delete,
        doc: "unlink each FILE operand, and with -r the entries under each directory \
              operand as the walk reaches them; attrs recursive, force",
    },
    ActionDef {
        name: "rm.delete_root",
        class: ActionClass::Admin,
        doc: "--no-preserve-root: '/' itself is no longer protected, so a recursive \
              removal may reach the root of the file system",
    },
];

/// The actions of this invocation, exactly as spec card §5 maps them: `rm.delete` for
/// every argument vector, with the operands as `Path` resources and `recursive`/`force`
/// attributes, plus `rm.delete_root` for `--no-preserve-root`.
///
/// `Action::files`, not `Action::paths`: for `rm` a `-` operand is a file called `-`, not
/// the stage input (the applet reads no port at all), so it is a resource like any other.
/// Measured: `rm -` with a file named `-` removes it; without one it is
/// `rm: cannot remove '-': No such file or directory`.
pub fn actions(a: &crate::args::RmArgs, _: &PlanCtx) -> Vec<Action> {
    let mut v = vec![
        Action::new("rm.delete")
            .files(&a.operands)
            .attr("recursive", a.recursive)
            .attr("force", a.force),
    ];
    if !a.preserve_root {
        v.push(Action::new("rm.delete_root").files(&[OsString::from("/")]));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        actions(&crate::args::p(args), &PlanCtx::default())
    }

    /// G3 item 2, spec card §5 row 1: `rm.delete` always, with the operands as paths.
    #[test]
    fn one_delete_action_always() {
        for args in [&["f"][..], &["-r", "d"][..], &["-vf", "a", "b"][..]] {
            let v = acts(args);
            assert_eq!(v[0].name, "rm.delete", "{args:?}");
            assert_eq!(
                v.len(),
                1,
                "{args:?}: no delete_root without --no-preserve-root"
            );
        }
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "rm.delete")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Delete);
        assert!(!def.doc.is_empty());
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "rm.delete_root")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Admin);
        assert!(!def.doc.is_empty());
    }

    #[test]
    fn every_operand_is_a_path_resource_in_order() {
        let v = acts(&["a", "-", "b c", "./d/e"]);
        assert_eq!(
            v[0].resources,
            vec![
                Resource::Path("a".into()),
                Resource::Path("-".into()),
                Resource::Path("b c".into()),
                Resource::Path("./d/e".into()),
            ],
            "`-` names a file called `-` for rm, so it is a resource"
        );
    }

    /// The attributes spec card §5 names; `-v`, `--one-file-system` and `-d` change what
    /// is reported or refused, not what the action is, so they are not attributes.
    #[test]
    fn recursive_and_force_are_attributes() {
        assert_eq!(
            acts(&["f"])[0].attrs,
            [
                ("recursive", Value::Bool(false)),
                ("force", Value::Bool(false))
            ],
            "the defaults are named, as mkdir names its `parents`"
        );
        assert_eq!(
            acts(&["-r", "d"])[0].attrs,
            [
                ("recursive", Value::Bool(true)),
                ("force", Value::Bool(false))
            ]
        );
        assert_eq!(
            acts(&["-f", "f"])[0].attrs,
            [
                ("recursive", Value::Bool(false)),
                ("force", Value::Bool(true))
            ]
        );
        for args in [
            &["-v", "f"][..],
            &["-d", "d"][..],
            &["--one-file-system", "d"][..],
        ] {
            assert_eq!(acts(args)[0].attrs, acts(&["f"])[0].attrs, "{args:?}");
        }
    }

    /// Spec card §5 row 2: `--no-preserve-root` adds the Admin action on `/`.
    #[test]
    fn no_preserve_root_adds_the_admin_action() {
        let v = acts(&["--no-preserve-root", "f"]);
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].name, "rm.delete_root");
        assert_eq!(v[1].resources, [Resource::Path("/".into())]);
        assert!(
            v[1].attrs.is_empty(),
            "the card gives no attributes for that row"
        );
        // with --preserve-root (the default) it is not there
        assert_eq!(acts(&["--preserve-root", "f"]).len(), 1);
        assert_eq!(acts(&["--preserve-root=all", "f"]).len(), 1);
        // and one abbreviation error is a usage error, so it never reaches actions()
        assert!(
            crate::args::err(&["--no-preserve", "f"])
                .message
                .contains("abbreviate")
        );
    }
}
