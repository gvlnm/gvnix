use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5). `wc` reads its operands — and, with
/// `--files0-from=F`, the list file F as well, which is a path the policy must see: its
/// names are only as trustworthy as the file that carries them.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "wc.read",
    class: ActionClass::Read,
    doc: "read each operand (or standard input, or the files named in --files0-from) and count it",
}];

/// The actions of this invocation, as the spec card's Actions table maps them: one
/// `wc.read`. Its resources are the operand paths (`Action::paths` leaves `-` out — `wc`
/// reads the stage input for `-`, which the core has already authorized), plus the list
/// file when `--files0-from` names one.
///
/// The names *inside* a list are not resources here: they are not known until the list is
/// read, which happens in `run`, where each of them is opened through `ctx.fs()` and so is
/// authorized one at a time. Spec card §5 lists the list file for exactly that reason.
pub fn actions(a: &crate::args::WcArgs, _: &PlanCtx) -> Vec<Action> {
    let mut act = Action::new("wc.read").paths(&a.operands);
    if let Some(f) = &a.files0_from {
        // `-` is the stage input, which needs no path resource.
        if f != "-" {
            act = act.resource(Resource::Path(PathBuf::from(f)));
        }
    }
    vec![act]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(argv: &[&str]) -> Vec<Action> {
        let a = crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
            .expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// Spec card §5, the one row of its table: always `wc.read`, whatever the arguments.
    #[test]
    fn the_one_action_whatever_the_arguments_are() {
        for argv in [
            vec![],
            vec!["-l"],
            vec!["a", "b"],
            vec!["--files0-from=list"],
            vec!["--files0-from=-"],
            vec!["--total=only"],
            vec!["--help"],
        ] {
            let a = acts(&argv);
            assert_eq!(a.len(), 1, "{argv:?}");
            assert_eq!(a[0].name, "wc.read", "{argv:?}");
            assert!(MANIFEST.iter().any(|d| d.name == a[0].name));
        }
    }

    #[test]
    fn the_read_action_lists_the_operands_but_not_stdin() {
        let a = acts(&["f1", "-", "g 2"]);
        assert_eq!(
            a[0].resources,
            vec![Resource::Path("f1".into()), Resource::Path("g 2".into()),],
            "{:?}",
            a[0]
        );
    }

    #[test]
    fn stdin_only_has_no_path_resource() {
        for argv in [vec![], vec!["-"], vec!["-l", "-"]] {
            let a = acts(&argv);
            assert_eq!(a[0].resources, vec![], "{argv:?}");
        }
    }

    /// `--files0-from=F` reads F, so the policy is asked about F. A list of `-` is the
    /// stage input, which the core has already authorized.
    #[test]
    fn the_files0_from_list_is_a_resource_too() {
        let a = acts(&["--files0-from=list"]);
        assert_eq!(a[0].resources, vec![Resource::Path("list".into())]);
        let a = acts(&["--files0-from", "dir/list"]);
        assert_eq!(a[0].resources, vec![Resource::Path("dir/list".into())]);
        for argv in [vec!["--files0-from=-"], vec!["--files0-from", "-"]] {
            let a = acts(&argv);
            assert_eq!(a[0].resources, vec![], "{argv:?}");
        }
    }

    /// The count flags do not change what is read.
    #[test]
    fn flags_never_change_the_actions() {
        for argv in [
            vec!["-c"],
            vec!["-m", "f"],
            vec!["-L"],
            vec!["--total=always", "f"],
            vec!["-lwmcL", "f"],
        ] {
            let a = acts(&argv);
            assert_eq!(a.len(), 1, "{argv:?}");
            assert_eq!(a[0].name, "wc.read", "{argv:?}");
        }
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in MANIFEST {
            assert!(d.name.starts_with("wc."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }
}
