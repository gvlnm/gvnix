use gvnix_applet_api::prelude::*;

/// The two rows of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "chgrp.set_group",
        class: ActionClass::Admin,
        doc: "set the group of each FILE operand, and of everything under it with -R; \
              the gid and the recursion are the action's attributes",
    },
    ActionDef {
        name: "chgrp.read_reference",
        class: ActionClass::Read,
        doc: "with --reference=RFILE, stat RFILE to take its group",
    },
];

/// The actions of this invocation, exactly as spec card §5 maps them: one
/// `chgrp.set_group` (Admin) on every operand, with the gid and `-R` as attributes, plus
/// a `chgrp.read_reference` (Read) on RFILE when `--reference=RFILE` was given.
///
/// `Action::files`, not `Action::paths`: for `chgrp` a `-` operand is a file called `-`
/// (`chgrp 1000 -` changes it), not the stage input, so it is a resource like any other.
///
/// The `gid` attribute carries the group the *arguments* spell as a number
/// (`chgrp 1000 f`) — that spelling, which is known without the user database, and not
/// necessarily the gid the run will set: a GROUP of digits is a name first
/// (card §7 pitfall 4, corrected 2026-12-06), so the run may resolve it to another
/// group's gid. `actions()` cannot tell which: it is pure and `PlanCtx` (ctx.rs:60-70)
/// reaches no user database, and neither does `--reference=RFILE`, whose gid comes from
/// a `stat`. The request itself is in the audit trail as the operand list; the gid the
/// run resolved is the `new_group` of every `-v` row.
pub fn actions(a: &crate::args::ChgrpArgs, _: &PlanCtx) -> Vec<Action> {
    let mut act = Action::new("chgrp.set_group").files(&a.files);
    if let Some(gid) = a.numeric_gid {
        act = act.attr("gid", gid);
    }
    if a.recursive {
        act = act.attr("recursive", true);
    }
    let mut v = vec![act];
    if let Some(r) = &a.reference {
        v.push(Action::new("chgrp.read_reference").files(std::slice::from_ref(r)));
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

    /// G3 item 2, card §5: `chgrp.set_group` always, with every operand as a path.
    #[test]
    fn set_group_is_always_first() {
        for args in [
            &["root", "f"][..],
            &["-v", "root", "f"][..],
            &["-c", "-f", "root", "f"][..],
            &["--reference=r", "f"][..],
            &["-h", "root", "l"][..],
            &["-R", "-H", "root", "d"][..],
            &["-R", "-L", "--preserve-root", "root", "d"][..],
            &["", "f"][..],
        ] {
            let v = acts(args);
            assert!(!v.is_empty(), "{args:?}");
            assert_eq!(v[0].name, "chgrp.set_group", "{args:?}");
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
            "`-` is a file named `-` for chgrp"
        );
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "chgrp.set_group")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Admin);
        assert!(!def.doc.is_empty());
    }

    /// Card §5 row 2: `--reference=RFILE` adds the Read action on RFILE.
    #[test]
    fn reference_adds_the_read_action() {
        let v = acts(&["--reference=r", "f", "g"]);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name, "chgrp.set_group");
        assert_eq!(v[1].name, "chgrp.read_reference");
        assert_eq!(v[1].resources, vec![Resource::Path("r".into())]);
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "chgrp.read_reference")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Read);
        assert!(!def.doc.is_empty());
        // and without `--reference` there is no second action
        assert_eq!(acts(&["root", "f"]).len(), 1);
        assert_eq!(acts(&["-R", "1000", "d"]).len(), 1);
    }

    /// Card §5: the gid the arguments spell, and `-R`, are the action's attributes.
    #[test]
    fn the_attributes_are_the_gid_and_the_recursion() {
        assert_eq!(acts(&["root", "f"])[0].attrs, []);
        assert_eq!(
            acts(&["1000", "f"])[0].attrs,
            [("gid", Value::from(1000u32))]
        );
        assert_eq!(
            acts(&["-R", "root", "d"])[0].attrs,
            [("recursive", Value::Bool(true))]
        );
        assert_eq!(
            acts(&["-R", "1000", "d"])[0].attrs,
            [
                ("gid", Value::from(1000u32)),
                ("recursive", Value::Bool(true))
            ]
        );
        // a name, an empty group and `--reference` resolve to ids only at run time
        assert_eq!(
            acts(&["-R", "root", "d", "e"])[0].attrs,
            [("recursive", Value::Bool(true))]
        );
        assert_eq!(acts(&["", "f"])[0].attrs, []);
        assert_eq!(acts(&["--reference=r", "f"])[0].attrs, []);
    }

    #[test]
    fn every_action_name_is_in_the_manifest() {
        for args in [
            &["root", "f"][..],
            &["-R", "1000", "d"][..],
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
