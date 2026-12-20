use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always, for the groups it
/// reads. `groups` changes nothing, and its only flags are `--help`/`--version`.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "groups.read",
    class: ActionClass::Read,
    doc: "read the group list of the current process, or of each USERNAME operand",
}];

/// Card §5: `User(each USERNAME)` when operands were given, `None` for the current process.
///
/// A USERNAME operand is a *user*, not a path: `Resource::User` names it, and the operand
/// text is kept as written because that is what the databases are asked with (`src/run.rs`
/// follows GNU, which asks `getpwnam` with the operand as typed, `groups.c:113`).
pub fn actions(a: &crate::args::GroupsArgs, _: &PlanCtx) -> Vec<Action> {
    let mut act = Action::new("groups.read");
    if a.operands.is_empty() {
        act = act.resource(Resource::None);
    } else {
        for u in &a.operands {
            // An operand whose bytes are not UTF-8 cannot name an entry in either database
            // — `RunCtx::passwd_by_name` takes text (crates/gvnix-applet-api/src/ctx.rs:1182)
            // — and is still recorded, lossily, so the ask is visible to the policy.
            // lint: allow(lossy) a user name the databases cannot hold is named in the ask
            // as literally as it can be named at all
            act = act.resource(Resource::User(
                String::from_utf8_lossy(u.as_encoded_bytes()).into_owned(),
            ));
        }
    }
    vec![act]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        actions(&crate::args::parse_args(args), &PlanCtx::default())
    }

    /// G3 item 2, card §5 row 1: no operands → `groups.read` with `Resource::None`.
    #[test]
    fn the_current_process_is_one_read_of_nothing_in_particular() {
        for args in [&[][..], &["--"][..]] {
            let v = acts(args);
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "groups.read", "{args:?}");
            assert_eq!(v[0].resources, vec![Resource::None], "{args:?}");
            assert!(v[0].attrs.is_empty(), "{args:?}");
        }
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "groups.read")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Read);
        assert!(!def.doc.is_empty());
    }

    /// Card §5: `User(each USERNAME)`, in the order given, one per operand.
    #[test]
    fn each_user_operand_is_a_resource() {
        let v = acts(&["root"]);
        assert_eq!(v[0].resources, vec![Resource::User("root".into())]);
        let v = acts(&["root", "1000", "no such user"]);
        assert_eq!(
            v[0].resources,
            vec![
                Resource::User("root".into()),
                Resource::User("1000".into()),
                Resource::User("no such user".into()),
            ]
        );
        // `-` and a name that starts with a dash are operands after `--`
        let v = acts(&["--", "-", "-x"]);
        assert_eq!(
            v[0].resources,
            vec![Resource::User("-".into()), Resource::User("-x".into())],
            "a `-` operand is a user named `-`"
        );
        // a repeated operand is asked twice, as GNU asks `getpwnam` twice
        let v = acts(&["root", "root"]);
        assert_eq!(
            v[0].resources,
            vec![Resource::User("root".into()), Resource::User("root".into())]
        );
    }

    /// An operand with bytes that are not UTF-8 is still an ask, named lossily.
    #[test]
    fn an_operand_that_is_not_utf8_is_still_named() {
        use gvnix_applet_api::prelude::bstr::ByteSlice;
        let os = b"us\xffer".to_os_str().expect("os bytes").to_os_string();
        let m = crate::args::command()
            .try_get_matches_from(["groups".as_ref(), os.as_os_str()])
            .expect("clap takes any bytes as an operand");
        let a = crate::args::parse(&m, &crate::args::ctx_for(&[])).expect("parse");
        let v = actions(&a, &PlanCtx::default());
        assert_eq!(v[0].resources, vec![Resource::User("us\u{fffd}er".into())]);
    }

    #[test]
    fn every_action_name_is_in_the_manifest() {
        for args in [&[][..], &["root"][..], &["a", "b"][..]] {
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
