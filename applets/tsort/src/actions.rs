use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "tsort.read",
    class: ActionClass::Read,
    doc: "read the operand (or standard input) and write the ordered nodes",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them: one
/// `tsort.read` whose resource is the operand path. `Action::paths` leaves `-` out — like
/// `cat` and `head`, `tsort` reads the stage input for `-`, which the core has already
/// authorized. A `--help`/`--version` invocation opens nothing at all (glibc exits in the
/// option loop), so it asks for nothing.
pub fn actions(a: &crate::args::TsortArgs, _: &PlanCtx) -> Vec<Action> {
    match a {
        crate::args::TsortArgs::Display(_) => Vec::new(),
        crate::args::TsortArgs::Run(inv) => vec![Action::new("tsort.read").paths(&inv.operands)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// G3 item 2, card §5 row 1: `tsort.read` always, with the operand as its path.
    #[test]
    fn read_action_lists_the_operand_but_not_stdin() {
        for (args, want) in [
            (&["graph.txt"][..], vec!["graph.txt"]),
            (&["./a/b"][..], vec!["./a/b"]),
            (&["--", "graph.txt"][..], vec!["graph.txt"]),
            (&[][..], vec![]),
            (&["--"][..], vec![]),
            (&["-"][..], vec![]),
            (&["--", "-"][..], vec![]),
        ] {
            let v = acts(args);
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "tsort.read", "{args:?}");
            assert_eq!(
                v[0].resources,
                want.iter()
                    .map(|p| Resource::Path((*p).into()))
                    .collect::<Vec<_>>(),
                "{args:?}"
            );
        }
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "tsort.read")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Read);
        assert!(!def.doc.is_empty());
    }

    /// `--help`/`--version` open nothing (04 §2: glibc ends the option loop there).
    #[test]
    fn a_display_invocation_asks_for_nothing() {
        for args in [&["--help"][..], &["--version"][..], &["a", "--help"][..]] {
            assert_eq!(acts(args), Vec::new(), "{args:?}");
        }
    }

    #[test]
    fn every_action_name_is_in_the_manifest() {
        for args in [&[][..], &["-"][..], &["f"][..]] {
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
