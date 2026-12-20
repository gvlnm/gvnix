use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "factor.compute",
    class: ActionClass::Read,
    doc: "factor each NUMBER operand, or the whitespace-separated tokens of standard input",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// always the one action. Its resources are none in either case — the operands are numbers,
/// not paths, and the standard input the card names ("Stdin when no NUMBER is given") is the
/// stage input, which the core has already authorized (04 §5: an applet never claims stdin
/// as a resource; `cat`, `wc` and `seq` do the same). With operands, the card's "else None"
/// is the same absence: nothing is read or opened but the numbers themselves.
pub fn actions(a: &crate::args::FactorArgs, _: &PlanCtx) -> Vec<Action> {
    match a {
        // `--help`/`--version` print and stop: they read and write nothing, but the action
        // is still the one the table maps (as in `seq`).
        crate::args::FactorArgs::Display(_) => vec![Action::new("factor.compute")],
        crate::args::FactorArgs::Run(_) => vec![Action::new("factor.compute")],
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

    /// Spec card §5, the only row: always `factor.compute`, whatever the arguments are.
    #[test]
    fn the_one_action_whatever_the_arguments_are() {
        for a in [
            &[][..],
            &["12"][..],
            &["12", "1", "0", "2", "97"],
            &["-h", "360"],
            &["8", "-h"],
            &["--help"],
            &["--version"],
        ] {
            let got = acts(a);
            assert_eq!(got.len(), 1, "{a:?}");
            assert_eq!(got[0].name, "factor.compute", "{a:?}");
            assert!(MANIFEST.iter().any(|d| d.name == got[0].name), "{a:?}");
        }
    }

    /// The operands are numbers, not paths: the action must not claim any resource, or the
    /// policy would be asked about files `factor` never touches.
    #[test]
    fn no_action_has_a_resource() {
        for a in [&["12", "13"][..], &[] as &[&str]] {
            let got = acts(a);
            assert!(got[0].resources.is_empty(), "{a:?}: {:?}", got[0].resources);
        }
    }

    #[test]
    fn manifest_matches_the_table() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "factor.compute");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.is_empty());
    }
}
