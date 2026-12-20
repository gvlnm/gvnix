use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "head.read",
    class: ActionClass::Read,
    doc: "read each operand (or standard input) and write its first part",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// one `head.read` whose resources are the operand paths. `Action::paths` leaves `-` out —
/// like `cat`, `head` reads the stage input for `-`, which the core has already authorized.
pub fn actions(a: &crate::args::HeadArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("head.read").paths(&a.operands)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(argv: &[&str]) -> Vec<Action> {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("head").chain(argv.iter().copied()))
            .expect("args");
        let ctx = ParseCtx {
            prog: "head".into(),
            args: argv.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        let a = crate::args::parse(&m, &ctx).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    // spec card §5, the one row of the table
    #[test]
    fn read_action_lists_operands_but_not_stdin() {
        let a = acts(&["-n", "2", "f1", "-", "g 2"]);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].name, "head.read");
        assert_eq!(
            a[0].resources,
            vec![Resource::Path("f1".into()), Resource::Path("g 2".into()),]
        );
        assert!(MANIFEST.iter().any(|d| d.name == a[0].name));
    }

    #[test]
    fn stdin_only_has_no_path_resource() {
        for argv in [vec![], vec!["-"], vec!["-c", "-3", "-"]] {
            let a = acts(&argv);
            assert_eq!(a.len(), 1, "{argv:?}");
            assert_eq!(a[0].resources, vec![], "{argv:?}");
        }
    }

    #[test]
    fn flags_never_change_the_actions() {
        for argv in [
            vec!["-q"],
            vec!["-v", "f"],
            vec!["-z"],
            vec!["-5"],
            vec!["--help"],
            vec!["-c", "x"],
        ] {
            let a = acts(&argv);
            assert_eq!(a.len(), 1, "{argv:?}");
            assert_eq!(a[0].name, "head.read", "{argv:?}");
        }
    }
}
