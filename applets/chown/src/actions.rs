use gvnix_applet_api::prelude::*;

/// The one row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "chown.set_owner",
    class: ActionClass::Admin,
    doc: "set the owner and/or group of each FILE operand, and of everything under it \
          with -R; the ids and the recursion are the action's attributes",
}];

/// The actions of this invocation, exactly as spec card §5 maps them: one
/// `chown.set_owner` (Admin) on every operand, with the ids and `-R` as attributes.
///
/// `Action::files`, not `Action::paths`: for `chown` a `-` operand is a file called `-`
/// (`chown 1000 -` changes it), not the stage input, so it is a resource like any other.
///
/// The `uid`/`gid` attributes carry an id the *arguments* give, which is a number
/// spelled in the spec (`chown 1000 f`, `chown :50 f`, `chown 1000:50 f`). A name is not
/// resolved here: `actions()` is pure and `PlanCtx` (ctx.rs:60-70) reaches no user
/// database, and neither does `--reference=RFILE`, whose ids come from a `stat`. The
/// request itself is in the audit trail as the operand list; the resolved ids are the
/// `new_owner` of every `-v` row.
pub fn actions(a: &crate::args::ChownArgs, _: &PlanCtx) -> Vec<Action> {
    let mut act = Action::new("chown.set_owner").files(&a.files);
    if let Some(uid) = a.numeric_ids.0 {
        act = act.attr("uid", uid);
    }
    if let Some(gid) = a.numeric_ids.1 {
        act = act.attr("gid", gid);
    }
    if a.recursive {
        act = act.attr("recursive", true);
    }
    vec![act]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// G3 item 2, card §5: `chown.set_owner` always, with every operand as a path.
    #[test]
    fn set_owner_is_always_the_only_action() {
        for args in [
            &["root", "f"][..],
            &[":staff", "f"][..],
            &["-v", "root", "f"][..],
            &["-c", "-f", "root", "f"][..],
            &["--reference=r", "f"][..],
            &["--from=root", "root", "f"][..],
            &["-h", "root", "l"][..],
            &["-R", "-H", "root", "d"][..],
            &["-R", "-L", "--preserve-root", "root", "d"][..],
        ] {
            let v = acts(args);
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "chown.set_owner", "{args:?}");
        }
        let v = acts(&["root", "a", "-", "b c", "./d/e"]);
        assert_eq!(
            v[0].resources,
            vec![
                Resource::Path("a".into()),
                Resource::Path("-".into()),
                Resource::Path("b c".into()),
                Resource::Path("./d/e".into()),
            ],
            "`-` is a file named `-` for chown"
        );
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "chown.set_owner")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Admin);
        assert!(!def.doc.is_empty());
    }

    /// Card §5: the ids the arguments spell, and `-R`, are the action's attributes.
    #[test]
    fn the_attributes_are_the_ids_and_the_recursion() {
        assert_eq!(acts(&["root", "f"])[0].attrs, []);
        assert_eq!(
            acts(&["1000", "f"])[0].attrs,
            [("uid", Value::from(1000u32))]
        );
        assert_eq!(
            acts(&["1000:50", "f"])[0].attrs,
            [("uid", Value::from(1000u32)), ("gid", Value::from(50u32))]
        );
        assert_eq!(acts(&[":50", "f"])[0].attrs, [("gid", Value::from(50u32))]);
        assert_eq!(
            acts(&["-R", "root", "d"])[0].attrs,
            [("recursive", Value::Bool(true))]
        );
        assert_eq!(
            acts(&["-R", "1000:50", "d"])[0].attrs,
            [
                ("uid", Value::from(1000u32)),
                ("gid", Value::from(50u32)),
                ("recursive", Value::Bool(true))
            ]
        );
        // a name and `--reference` resolve to ids only at run time
        assert_eq!(
            acts(&["-R", "root:staff", "d"])[0].attrs,
            [("recursive", Value::Bool(true))]
        );
        assert_eq!(acts(&["--reference=r", "f"])[0].attrs, []);
    }

    #[test]
    fn every_action_name_is_in_the_manifest() {
        for args in [
            &["root", "f"][..],
            &["-R", "1000:50", "d"][..],
            &["--reference=r", "f"][..],
        ] {
            for act in acts(args) {
                assert!(
                    MANIFEST.iter().any(|d| d.name == act.name),
                    "{} not in the manifest",
                    act.name
                );
            }
        }
    }
}
