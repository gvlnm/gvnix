use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "rmdir.delete",
    class: ActionClass::Delete,
    doc: "remove each DIRECTORY operand, and with -p each of its parents too; attrs parents",
}];

/// The actions of this invocation, exactly as spec card §5 maps them: `rmdir.delete` for
/// every argument vector, `Path(each operand; with -p, each parent too)`, and the `parents`
/// attribute.
///
/// `Action::files`, not `Action::paths`: for `rmdir` a `-` operand is a directory called
/// `-`, not the stage input, so it is a resource like any other (the applet reads no port
/// at all). The parents are the operand's own text walked up with `Path::parent` — never
/// resolved, so a symlink is not followed while listing what will be removed (spec card
/// §7 pitfall 8) — which is exactly the set `run.rs` removes.
pub fn actions(a: &crate::args::RmdirArgs, _: &PlanCtx) -> Vec<Action> {
    let act = Action::new("rmdir.delete")
        .files(&resource_paths(a))
        .attr("parents", a.parents);
    vec![act]
}

/// Every path the invocation will try to remove, in order: each operand, and with `-p`
/// each of its parents (`a/b/c` → `a/b/c`, `a/b`, `a`), walked up with `Path::parent`
/// (never resolved, spec card §7 pitfall 8). This is the set `run::run` removes.
fn resource_paths(a: &crate::args::RmdirArgs) -> Vec<OsString> {
    let mut v = Vec::new();
    for op in &a.operands {
        v.push(op.clone());
        if a.parents {
            let mut path = PathBuf::from(op);
            while let Some(p) = path.parent() {
                if p.as_os_str().is_empty() {
                    break;
                }
                v.push(p.as_os_str().to_os_string());
                path = p.to_path_buf();
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// G3 item 2, spec card §5 row 1: `rmdir.delete` always, with the operands as paths.
    #[test]
    fn one_action_always() {
        for args in [&["a"][..], &["-v", "a"][..], &["-p", "a/b"][..]] {
            let v = acts(args);
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "rmdir.delete");
        }
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "rmdir.delete")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Delete);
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
            "`-` names a directory called `-` for rmdir, so it is a resource"
        );
        assert_eq!(acts(&["a"])[0].resources.len(), 1);
    }

    /// Spec card §5: with `-p`, each parent is a resource too, in walk order.
    #[test]
    fn parents_are_resources_with_p() {
        let v = acts(&["-p", "a/b/c"]);
        assert_eq!(
            v[0].resources,
            vec![
                Resource::Path("a/b/c".into()),
                Resource::Path("a/b".into()),
                Resource::Path("a".into()),
            ],
            "the operand then its parents, top of the chain last"
        );
        // a trailing slash is the operand's own text: `a/b/` then `a` (spec card §7.7)
        let v = acts(&["-p", "a/b/"]);
        assert_eq!(
            v[0].resources,
            vec![Resource::Path("a/b/".into()), Resource::Path("a".into())]
        );
        // several operands: each with its own parents
        let v = acts(&["-p", "x/y", "z"]);
        assert_eq!(
            v[0].resources,
            vec![
                Resource::Path("x/y".into()),
                Resource::Path("x".into()),
                Resource::Path("z".into()),
            ]
        );
        // without -p the parents are not resources
        assert_eq!(acts(&["a/b"])[0].resources.len(), 1);
    }

    /// The attribute spec card §5 names; `-v` and `--ignore-fail-on-non-empty` change what
    /// is reported or refused, not what the action is, so they are not attributes.
    #[test]
    fn parents_is_the_attribute() {
        assert_eq!(
            acts(&["a"])[0].attrs,
            vec![("parents", Value::Bool(false))],
            "the default is named, as mkdir names its `parents`"
        );
        assert_eq!(
            acts(&["-p", "a"])[0].attrs,
            vec![("parents", Value::Bool(true))]
        );
        for args in [&["-v", "a"][..], &["--ignore-fail-on-non-empty", "a"][..]] {
            assert_eq!(acts(args)[0].attrs, acts(&["a"])[0].attrs, "{args:?}");
        }
    }
}
